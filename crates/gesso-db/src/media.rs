//! Media library rows: one per uploaded file, plus the resized variants of an
//! image and the captions of a video.
//!
//! The row id is the SHA-256 hex of the uploaded bytes; the files themselves
//! live on disk and are managed by the server.

use crate::{map_db_err, now_ms, DbError};
use sqlx::{SqliteConnection, SqlitePool};
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Media {
    pub id: String,
    /// `image`, `video`, `audio` or `document`.
    pub kind: String,
    pub mime: String,
    pub ext: String,
    pub bytes: i64,
    /// 0 when nothing can be seen or the size is not known.
    pub width: i64,
    pub height: i64,
    /// Of audio and video, when the file says.
    pub duration_ms: Option<i64>,
    pub original_name: String,
    pub alt: String,
    pub uploaded_by: Option<String>,
    pub created_at: i64,
    #[sqlx(skip)]
    pub variants: Vec<Variant>,
    /// Of a video.
    #[sqlx(skip)]
    pub captions: Vec<Caption>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Variant {
    pub width: i64,
    pub height: i64,
    pub bytes: i64,
}

/// Captions of a video in one language.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Caption {
    /// The WebVTT file in the library.
    pub media_id: String,
    /// A language tag such as `en` or `pt-BR`.
    pub language: String,
    pub label: String,
    /// Shown without being asked for. At most one is.
    pub is_default: bool,
}

/// What to store for a new upload.
#[derive(Debug, Clone)]
pub struct NewMedia<'a> {
    pub id: &'a str,
    pub kind: &'a str,
    pub mime: &'a str,
    pub ext: &'a str,
    pub bytes: i64,
    pub width: i64,
    pub height: i64,
    pub duration_ms: Option<i64>,
    pub original_name: &'a str,
    pub alt: &'a str,
    pub uploaded_by: Option<&'a str>,
    pub variants: &'a [Variant],
}

/// Keyset position for [`list`]: the last row of the previous page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cursor {
    pub created_at: i64,
    pub id: String,
}

macro_rules! columns {
    () => {
        "id, kind, mime, ext, bytes, width, height, duration_ms, original_name, alt, uploaded_by, created_at"
    };
}

/// Insert a row and its variants. Returns whether it was new: an existing id
/// is left untouched (same bytes, same files).
pub async fn insert_in(conn: &mut SqliteConnection, new: &NewMedia<'_>) -> Result<bool, DbError> {
    let done = sqlx::query(concat!(
        "INSERT INTO media (",
        columns!(),
        ") VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) ON CONFLICT(id) DO NOTHING"
    ))
    .bind(new.id)
    .bind(new.kind)
    .bind(new.mime)
    .bind(new.ext)
    .bind(new.bytes)
    .bind(new.width)
    .bind(new.height)
    .bind(new.duration_ms)
    .bind(new.original_name)
    .bind(new.alt)
    .bind(new.uploaded_by)
    .bind(now_ms())
    .execute(&mut *conn)
    .await
    .map_err(map_db_err)?;
    let created = done.rows_affected() == 1;
    if created {
        for v in new.variants {
            sqlx::query!(
                "INSERT INTO media_variants (media_id, width, height, bytes) VALUES (?, ?, ?, ?)",
                new.id,
                v.width,
                v.height,
                v.bytes
            )
            .execute(&mut *conn)
            .await
            .map_err(map_db_err)?;
        }
    }
    Ok(created)
}

/// Insert a row and its variants in one transaction. Returns the stored row
/// and whether it was new: an existing id is left untouched (same bytes, same
/// files), which makes uploads idempotent even when two race.
pub async fn insert(pool: &SqlitePool, new: &NewMedia<'_>) -> Result<(Media, bool), DbError> {
    let mut tx = crate::begin_immediate(pool).await?;
    let created = insert_in(&mut tx, new).await?;
    tx.commit().await?;
    let media = get(pool, new.id).await?.ok_or(DbError::NotFound)?;
    Ok((media, created))
}

pub async fn get(pool: &SqlitePool, id: &str) -> Result<Option<Media>, DbError> {
    let mut conn = pool.acquire().await?;
    get_in(&mut conn, id).await
}

pub async fn get_in(conn: &mut SqliteConnection, id: &str) -> Result<Option<Media>, DbError> {
    let row: Option<Media> =
        sqlx::query_as(concat!("SELECT ", columns!(), " FROM media WHERE id = ?"))
            .bind(id)
            .fetch_optional(&mut *conn)
            .await?;
    let mut rows: Vec<Media> = row.into_iter().collect();
    attach(conn, &mut rows).await?;
    Ok(rows.pop())
}

/// An image still waiting for its WebP versions.
pub async fn next_without_webp(pool: &SqlitePool) -> Result<Option<String>, DbError> {
    Ok(
        sqlx::query_scalar("SELECT media_id FROM media_without_webp LIMIT 1")
            .fetch_optional(pool)
            .await?,
    )
}

pub async fn webp_done(pool: &SqlitePool, id: &str) -> Result<(), DbError> {
    sqlx::query("DELETE FROM media_without_webp WHERE media_id = ?")
        .bind(id)
        .execute(&mut *crate::turn(pool).await?)
        .await?;
    Ok(())
}

/// The rows for `ids` that exist, keyed by id: a fixed number of queries
/// however many ids.
pub async fn get_many(pool: &SqlitePool, ids: &[&str]) -> Result<HashMap<String, Media>, DbError> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let mut conn = pool.acquire().await?;
    let mut rows: Vec<Media> = sqlx::query_as(concat!(
        "SELECT ",
        columns!(),
        " FROM media WHERE id IN (SELECT value FROM json_each(?))"
    ))
    .bind(serde_json::to_string(ids)?)
    .fetch_all(&mut *conn)
    .await?;
    attach(&mut conn, &mut rows).await?;
    Ok(rows.into_iter().map(|m| (m.id.clone(), m)).collect())
}

/// Those of `ids` that the library has, each with the ending of its file.
pub async fn endings(pool: &SqlitePool, ids: &[String]) -> Result<Vec<(String, String)>, DbError> {
    let sql = "SELECT id, ext FROM media WHERE id IN (SELECT value FROM json_each(?))";
    let found = sqlx::query_as(sql).bind(serde_json::to_string(ids)?);
    Ok(found.fetch_all(pool).await?)
}

/// Fill in the variants and captions of `rows`, with one query for each.
async fn attach(conn: &mut SqliteConnection, rows: &mut [Media]) -> Result<(), DbError> {
    #[derive(sqlx::FromRow)]
    struct Of {
        video_id: String,
        #[sqlx(flatten)]
        caption: Caption,
    }
    let ids = |kind: &str| {
        let of_kind = rows.iter().filter(|m| m.kind == kind);
        of_kind.map(|m| m.id.as_str()).collect::<Vec<_>>()
    };
    let images = ids("image");
    let videos = ids("video");
    let mut variants: HashMap<String, Vec<Variant>> = HashMap::new();
    if !images.is_empty() {
        let images = serde_json::to_string(&images)?;
        let found = sqlx::query!(
            r#"SELECT media_id AS "media_id!", width, height, bytes FROM media_variants
               WHERE media_id IN (SELECT value FROM json_each(?)) ORDER BY media_id, width"#,
            images
        )
        .fetch_all(&mut *conn)
        .await?;
        for v in found {
            variants.entry(v.media_id).or_default().push(Variant {
                width: v.width,
                height: v.height,
                bytes: v.bytes,
            });
        }
    }
    let mut captions: HashMap<String, Vec<Caption>> = HashMap::new();
    if !videos.is_empty() {
        let found: Vec<Of> = sqlx::query_as(
            "SELECT video_id, media_id, language, label, is_default FROM media_captions
             WHERE video_id IN (SELECT value FROM json_each(?)) ORDER BY video_id, position",
        )
        .bind(serde_json::to_string(&videos)?)
        .fetch_all(conn)
        .await?;
        for row in found {
            captions.entry(row.video_id).or_default().push(row.caption);
        }
    }
    for row in rows {
        row.variants = variants.remove(&row.id).unwrap_or_default();
        row.captions = captions.remove(&row.id).unwrap_or_default();
    }
    Ok(())
}

/// Which files [`search`] returns. Empty fields do not filter.
#[derive(Debug, Default, Clone, Copy)]
pub struct Filter<'a> {
    /// Literal text in the name or the description.
    pub text: &'a str,
    pub kind: &'a str,
    pub mime: &'a str,
    /// Only files that nothing uses.
    pub unused: bool,
}

/// Newest first, `limit` rows (clamped) after `after`.
pub async fn list(
    pool: &SqlitePool,
    limit: i64,
    after: Option<&Cursor>,
) -> Result<Vec<Media>, DbError> {
    search(pool, limit, after, Filter::default()).await
}

/// Filter before applying the cursor and page size.
pub async fn search(
    pool: &SqlitePool,
    limit: i64,
    after: Option<&Cursor>,
    filter: Filter<'_>,
) -> Result<Vec<Media>, DbError> {
    let (at, id) = after.map_or((i64::MAX, ""), |c| (c.created_at, c.id.as_str()));
    let mut conn = pool.acquire().await?;
    let used = if filter.unused {
        serde_json::to_string(&crate::usage::media_in_use(&mut conn).await?)?
    } else {
        "[]".into()
    };
    let mut rows: Vec<Media> = sqlx::query_as(concat!(
        "SELECT ",
        columns!(),
        " FROM media WHERE (created_at, id) < (?1, ?2)
          AND (?3 = '' OR kind = ?3) AND (?4 = '' OR mime = ?4)
          AND (?5 = '' OR instr(lower(original_name), lower(?5)) > 0 OR instr(lower(alt), lower(?5)) > 0)
          AND id NOT IN (SELECT value FROM json_each(?6))
          ORDER BY created_at DESC, id DESC LIMIT ?7"
    ))
    .bind(at)
    .bind(id)
    .bind(filter.kind)
    .bind(filter.mime)
    .bind(filter.text)
    .bind(used)
    .bind(crate::clamp_limit(limit))
    .fetch_all(&mut *conn)
    .await?;
    attach(&mut conn, &mut rows).await?;
    Ok(rows)
}

/// How many files there are of each kind.
pub async fn counts(pool: &SqlitePool) -> Result<HashMap<String, i64>, DbError> {
    let rows: Vec<(String, i64)> = sqlx::query_as("SELECT kind, COUNT(*) FROM media GROUP BY kind")
        .fetch_all(pool)
        .await?;
    Ok(rows.into_iter().collect())
}

/// Change the description of a file. [`DbError::NotFound`] for an unknown id.
pub async fn set_alt_in(conn: &mut SqliteConnection, id: &str, alt: &str) -> Result<(), DbError> {
    let done = sqlx::query("UPDATE media SET alt = ? WHERE id = ?")
        .bind(alt)
        .bind(id)
        .execute(conn)
        .await?;
    if done.rows_affected() == 0 {
        return Err(DbError::NotFound);
    }
    Ok(())
}

/// Change the name a file is shown and downloaded with.
pub async fn set_name_in(conn: &mut SqliteConnection, id: &str, name: &str) -> Result<(), DbError> {
    let done = sqlx::query("UPDATE media SET original_name = ? WHERE id = ?")
        .bind(name)
        .bind(id)
        .execute(conn)
        .await?;
    if done.rows_affected() == 0 {
        return Err(DbError::NotFound);
    }
    Ok(())
}

/// Give a video exactly these captions, in this order.
pub async fn set_captions_in(
    conn: &mut SqliteConnection,
    video: &str,
    captions: &[Caption],
) -> Result<(), DbError> {
    sqlx::query("DELETE FROM media_captions WHERE video_id = ?")
        .bind(video)
        .execute(&mut *conn)
        .await?;
    for (position, c) in captions.iter().enumerate() {
        sqlx::query(
            "INSERT INTO media_captions (video_id, media_id, language, label, is_default, position)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(video)
        .bind(&c.media_id)
        .bind(&c.language)
        .bind(&c.label)
        .bind(c.is_default)
        .bind(i64::try_from(position).unwrap_or(i64::MAX))
        .execute(&mut *conn)
        .await
        .map_err(map_db_err)?;
    }
    Ok(())
}

/// The videos that show a file as their captions, by id and name.
pub async fn captioned_by(
    conn: &mut SqliteConnection,
    file: &str,
) -> Result<Vec<(String, String)>, DbError> {
    Ok(sqlx::query_as(
        "SELECT DISTINCT m.id, m.original_name FROM media_captions c
         JOIN media m ON m.id = c.video_id WHERE c.media_id = ? ORDER BY m.original_name, m.id",
    )
    .bind(file)
    .fetch_all(conn)
    .await?)
}

/// Remove a row (variants and captions cascade). False when the id is unknown.
pub async fn delete_in(conn: &mut SqliteConnection, id: &str) -> Result<bool, DbError> {
    let done = sqlx::query!("DELETE FROM media WHERE id = ?", id)
        .execute(conn)
        .await?;
    Ok(done.rows_affected() == 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u8) -> String {
        format!("{n:02x}").repeat(32)
    }

    fn new<'a>(id: &'a str, variants: &'a [Variant]) -> NewMedia<'a> {
        NewMedia {
            id,
            kind: "image",
            mime: "image/png",
            ext: "png",
            bytes: 10,
            width: 2000,
            height: 1000,
            duration_ms: None,
            original_name: "a.png",
            alt: "alt",
            uploaded_by: None,
            variants,
        }
    }

    #[tokio::test]
    async fn insert_is_idempotent_and_keeps_variants() {
        let pool = crate::test_pool().await;
        let vs = [Variant {
            width: 480,
            height: 240,
            bytes: 5,
        }];
        let a = id(1);
        let (m, created) = insert(&pool, &new(&a, &vs)).await.unwrap();
        assert!(created);
        assert_eq!(m.variants, vs);
        let (again, created) = insert(&pool, &new(&a, &[])).await.unwrap();
        assert!(!created);
        assert_eq!(again.id, m.id);
        assert_eq!(again.variants.len(), 1, "second insert must not touch rows");
    }

    #[tokio::test]
    async fn list_attaches_each_rows_variants_ordered_by_width() {
        let pool = crate::test_pool().await;
        let v = |w| Variant {
            width: w,
            height: w / 2,
            bytes: w,
        };
        let (a, b, c) = (id(1), id(2), id(3));
        // Variants given out of order; one row has none.
        insert(&pool, &new(&a, &[v(960), v(480), v(1600)]))
            .await
            .unwrap();
        insert(&pool, &new(&b, &[])).await.unwrap();
        insert(&pool, &new(&c, &[v(480)])).await.unwrap();
        let rows = list(&pool, 50, None).await.unwrap();
        assert_eq!(rows.len(), 3);
        let of = |id: &str| rows.iter().find(|m| m.id == id).unwrap();
        let widths = |m: &Media| m.variants.iter().map(|v| v.width).collect::<Vec<_>>();
        assert_eq!(widths(of(&a)), [480, 960, 1600]);
        assert!(of(&b).variants.is_empty());
        assert_eq!(widths(of(&c)), [480]);
        for m in &rows {
            assert_eq!(*m, get(&pool, &m.id).await.unwrap().unwrap(), "same as get");
        }
        assert!(list(
            &pool,
            50,
            Some(&Cursor {
                created_at: 0,
                id: String::new()
            })
        )
        .await
        .unwrap()
        .is_empty());
    }

    #[tokio::test]
    async fn list_pages_newest_first_and_delete_cascades() {
        let pool = crate::test_pool().await;
        for n in 1..=5u8 {
            let i = id(n);
            insert(&pool, &new(&i, &[])).await.unwrap();
        }
        let first = list(&pool, 2, None).await.unwrap();
        assert_eq!(first.len(), 2);
        let last = first.last().unwrap();
        let cursor = Cursor {
            created_at: last.created_at,
            id: last.id.clone(),
        };
        let rest = list(&pool, 50, Some(&cursor)).await.unwrap();
        assert_eq!(rest.len(), 3);
        let mut all: Vec<_> = first.iter().chain(&rest).map(|m| m.id.clone()).collect();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), 5, "pages must not overlap or skip rows");

        let vs = [Variant {
            width: 480,
            height: 240,
            bytes: 5,
        }];
        let x = id(9);
        insert(&pool, &new(&x, &vs)).await.unwrap();
        let mut conn = pool.acquire().await.unwrap();
        assert!(delete_in(&mut conn, &x).await.unwrap());
        assert!(!delete_in(&mut conn, &x).await.unwrap());
        drop(conn);
        assert!(get(&pool, &x).await.unwrap().is_none());
        let (left,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM media_variants")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(left, 0);
    }

    /// Rows from before other files were taken keep all they had.
    #[tokio::test]
    async fn the_library_survives_the_new_kinds() {
        let memory = crate::Database::Url("sqlite::memory:".into());
        let pool = crate::open::open(&memory, true).await.unwrap();
        let mut before = sqlx::migrate!("./migrations");
        before.migrations = before
            .iter()
            .filter(|migration| migration.version < 38)
            .cloned()
            .collect();
        before.run(&pool).await.unwrap();
        let photo = id(7);
        sqlx::query(
            "INSERT INTO media (id, mime, ext, bytes, width, height, original_name, alt, created_at)
             VALUES (?, 'image/jpeg', 'jpg', 9, 960, 480, 'a.jpg', 'A boat', 5)",
        )
        .bind(&photo)
        .execute(&pool)
        .await
        .unwrap();
        for sql in [
            "INSERT INTO media_variants VALUES (?, 480, 240, 4)",
            "INSERT INTO media_without_webp VALUES (?)",
        ] {
            sqlx::query(sql).bind(&photo).execute(&pool).await.unwrap();
        }
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        let kept = get(&pool, &photo).await.unwrap().unwrap();
        assert_eq!((kept.kind.as_str(), kept.alt.as_str()), ("image", "A boat"));
        assert_eq!(kept.created_at, 5);
        assert_eq!(kept.variants.len(), 1);
        assert_eq!(next_without_webp(&pool).await.unwrap(), Some(photo.clone()));
        let broken: Vec<(String,)> =
            sqlx::query_as("SELECT \"table\" FROM pragma_foreign_key_check")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert!(broken.is_empty(), "{broken:?}");
        // The children still go with their file.
        let mut conn = pool.acquire().await.unwrap();
        assert!(delete_in(&mut conn, &photo).await.unwrap());
        let left: i64 = sqlx::query_scalar(
            "SELECT (SELECT COUNT(*) FROM media_variants) + (SELECT COUNT(*) FROM media_without_webp)",
        )
        .fetch_one(&mut *conn)
        .await
        .unwrap();
        assert_eq!(left, 0);
    }

    #[tokio::test]
    async fn captions_belong_to_a_video_and_go_with_either_file() {
        let pool = crate::test_pool().await;
        let (video, english, german) = (id(1), id(2), id(3));
        for (id, kind, ext) in [
            (&video, "video", "mp4"),
            (&english, "document", "vtt"),
            (&german, "document", "vtt"),
        ] {
            let row = NewMedia {
                kind,
                ext,
                duration_ms: Some(1500),
                ..new(id, &[])
            };
            insert(&pool, &row).await.unwrap();
        }
        let caption = |media_id: &str, language: &str, is_default| Caption {
            media_id: media_id.into(),
            language: language.into(),
            label: language.to_uppercase(),
            is_default,
        };
        let both = [caption(&german, "de", true), caption(&english, "en", false)];
        let mut tx = pool.begin().await.unwrap();
        set_captions_in(&mut tx, &video, &both).await.unwrap();
        tx.commit().await.unwrap();
        let row = get(&pool, &video).await.unwrap().unwrap();
        assert_eq!(row.captions, both, "in the given order");
        assert_eq!(row.duration_ms, Some(1500));
        let listed = list(&pool, 50, None).await.unwrap();
        assert!(listed.iter().any(|m| m.captions == both));

        let mut conn = pool.acquire().await.unwrap();
        let used = captioned_by(&mut conn, &german).await.unwrap();
        assert_eq!(used, [(video.clone(), "a.png".to_owned())]);
        delete_in(&mut conn, &german).await.unwrap();
        let row = get_in(&mut conn, &video).await.unwrap().unwrap();
        assert_eq!(row.captions, both[1..]);
        delete_in(&mut conn, &video).await.unwrap();
        assert!(captioned_by(&mut conn, &english).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn files_can_be_listed_and_counted_by_kind() {
        let pool = crate::test_pool().await;
        for (n, kind) in [(1, "image"), (2, "document"), (3, "document"), (4, "audio")] {
            let id = id(n);
            insert(
                &pool,
                &NewMedia {
                    kind,
                    ..new(&id, &[])
                },
            )
            .await
            .unwrap();
        }
        let of = |kind| Filter {
            kind,
            ..Filter::default()
        };
        let found = search(&pool, 50, None, of("document")).await.unwrap();
        assert_eq!(found.len(), 2);
        assert!(search(&pool, 50, None, of("video"))
            .await
            .unwrap()
            .is_empty());
        assert_eq!(search(&pool, 50, None, of("")).await.unwrap().len(), 4);
        let counted = counts(&pool).await.unwrap();
        assert_eq!(counted.get("document"), Some(&2));
        assert_eq!(counted.get("video"), None);
    }
}
