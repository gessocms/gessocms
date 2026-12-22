//! Media library rows: one per uploaded file, plus its resized variants.
//!
//! The row id is the SHA-256 hex of the uploaded bytes; the files themselves
//! live on disk and are managed by the server.

use crate::{map_db_err, now_ms, DbError};
use sqlx::{SqliteConnection, SqlitePool};
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Media {
    pub id: String,
    pub mime: String,
    pub ext: String,
    pub bytes: i64,
    pub width: i64,
    pub height: i64,
    pub original_name: String,
    pub alt: String,
    pub uploaded_by: Option<String>,
    pub created_at: i64,
    pub variants: Vec<Variant>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Variant {
    pub width: i64,
    pub height: i64,
    pub bytes: i64,
}

/// What to store for a new upload.
#[derive(Debug, Clone)]
pub struct NewMedia<'a> {
    pub id: &'a str,
    pub mime: &'a str,
    pub ext: &'a str,
    pub bytes: i64,
    pub width: i64,
    pub height: i64,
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

/// Insert a row and its variants. Returns whether it was new: an existing id
/// is left untouched (same bytes, same files).
pub async fn insert_in(conn: &mut SqliteConnection, new: &NewMedia<'_>) -> Result<bool, DbError> {
    let now = now_ms();
    let done = sqlx::query!(
        "INSERT INTO media (id, mime, ext, bytes, width, height, original_name, alt, uploaded_by, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(id) DO NOTHING",
        new.id,
        new.mime,
        new.ext,
        new.bytes,
        new.width,
        new.height,
        new.original_name,
        new.alt,
        new.uploaded_by,
        now
    )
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
    let row = sqlx::query!(
        r#"SELECT id AS "id!", mime, ext, bytes, width, height, original_name, alt, uploaded_by, created_at
           FROM media WHERE id = ?"#,
        id
    )
    .fetch_optional(pool)
    .await?;
    let Some(r) = row else { return Ok(None) };
    let variants = variants_of(pool, &r.id).await?;
    Ok(Some(Media {
        id: r.id,
        mime: r.mime,
        ext: r.ext,
        bytes: r.bytes,
        width: r.width,
        height: r.height,
        original_name: r.original_name,
        alt: r.alt,
        uploaded_by: r.uploaded_by,
        created_at: r.created_at,
        variants,
    }))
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
        .execute(pool)
        .await?;
    Ok(())
}

/// The rows for `ids` that exist, keyed by id: two queries however many ids.
pub async fn get_many(pool: &SqlitePool, ids: &[&str]) -> Result<HashMap<String, Media>, DbError> {
    #[derive(sqlx::FromRow)]
    struct Row {
        id: String,
        mime: String,
        ext: String,
        bytes: i64,
        width: i64,
        height: i64,
        original_name: String,
        alt: String,
        uploaded_by: Option<String>,
        created_at: i64,
    }
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let ids = serde_json::to_string(ids)?;
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT id,mime,ext,bytes,width,height,original_name,alt,uploaded_by,created_at
         FROM media WHERE id IN (SELECT value FROM json_each(?))",
    )
    .bind(&ids)
    .fetch_all(pool)
    .await?;
    let variants: Vec<(String, i64, i64, i64)> = sqlx::query_as(
        "SELECT media_id,width,height,bytes FROM media_variants
         WHERE media_id IN (SELECT value FROM json_each(?)) ORDER BY media_id,width",
    )
    .bind(&ids)
    .fetch_all(pool)
    .await?;
    let mut out: HashMap<String, Media> = rows
        .into_iter()
        .map(|r| {
            let media = Media {
                id: r.id.clone(),
                mime: r.mime,
                ext: r.ext,
                bytes: r.bytes,
                width: r.width,
                height: r.height,
                original_name: r.original_name,
                alt: r.alt,
                uploaded_by: r.uploaded_by,
                created_at: r.created_at,
                variants: Vec::new(),
            };
            (r.id, media)
        })
        .collect();
    for (id, width, height, bytes) in variants {
        if let Some(media) = out.get_mut(&id) {
            media.variants.push(Variant {
                width,
                height,
                bytes,
            });
        }
    }
    Ok(out)
}

async fn variants_of(pool: &SqlitePool, id: &str) -> Result<Vec<Variant>, DbError> {
    let rows = sqlx::query!(
        "SELECT width, height, bytes FROM media_variants WHERE media_id = ? ORDER BY width",
        id
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|v| Variant {
            width: v.width,
            height: v.height,
            bytes: v.bytes,
        })
        .collect())
}

/// Newest first, `limit` rows (clamped) after `after`.
pub async fn list(
    pool: &SqlitePool,
    limit: i64,
    after: Option<&Cursor>,
) -> Result<Vec<Media>, DbError> {
    search(pool, limit, after, "", "").await
}

/// Filter before applying the cursor and page size. Search text is literal.
pub async fn search(
    pool: &SqlitePool,
    limit: i64,
    after: Option<&Cursor>,
    query: &str,
    mime: &str,
) -> Result<Vec<Media>, DbError> {
    search_filtered(pool, limit, after, query, mime, false).await
}

pub async fn search_filtered(
    pool: &SqlitePool,
    limit: i64,
    after: Option<&Cursor>,
    query: &str,
    mime: &str,
    unused: bool,
) -> Result<Vec<Media>, DbError> {
    #[derive(sqlx::FromRow)]
    struct Row {
        id: String,
        mime: String,
        ext: String,
        bytes: i64,
        width: i64,
        height: i64,
        original_name: String,
        alt: String,
        uploaded_by: Option<String>,
        created_at: i64,
    }
    let limit = crate::clamp_limit(limit);
    let (at, id) = after.map_or((i64::MAX, ""), |c| (c.created_at, c.id.as_str()));
    let rows = if unused {
        sqlx::query_as::<_, Row>(
            r#"
            WITH documents(body) AS (
                SELECT tree_json FROM pages
                UNION ALL SELECT seo_json FROM pages
                UNION ALL SELECT published_tree_json FROM pages WHERE published_at IS NOT NULL
                UNION ALL SELECT published_seo_json FROM pages WHERE published_at IS NOT NULL
                UNION ALL SELECT data_json FROM items
                UNION ALL SELECT seo_json FROM items
                UNION ALL SELECT published_data_json FROM items WHERE published_at IS NOT NULL
                UNION ALL SELECT published_seo_json FROM items WHERE published_at IS NOT NULL
                UNION ALL SELECT options_json FROM fields
                UNION ALL SELECT settings_json FROM sites
                UNION ALL SELECT document FROM site_appearance
            ),
            refs(atom) AS MATERIALIZED (
                SELECT DISTINCT j.atom FROM documents, json_tree(body) j
                WHERE j.type = 'text' AND (j.atom LIKE '/media/%' OR length(j.atom) = 64)
            ),
            articles(html) AS MATERIALIZED (
                SELECT j.atom FROM documents, json_tree(body) j
                WHERE j.type = 'text' AND j.atom LIKE '%<%/media/%'
            )
            SELECT id,mime,ext,bytes,width,height,original_name,alt,uploaded_by,created_at
            FROM media m WHERE (created_at,id)<(?,?) AND (?='' OR mime=?)
            AND (?='' OR instr(lower(original_name),lower(?))>0 OR instr(lower(alt),lower(?))>0)
            AND m.id NOT IN refs
            AND '/media/' || m.id || '.' || m.ext NOT IN refs
            AND NOT EXISTS (
                SELECT 1 FROM media_variants v WHERE v.media_id = m.id
                AND '/media/' || m.id || '-' || v.width || '.' || m.ext IN refs
            )
            AND NOT EXISTS (SELECT 1 FROM articles WHERE instr(html, '/media/' || m.id) > 0)
            ORDER BY created_at DESC,id DESC LIMIT ?
            "#,
        )
        .bind(at)
        .bind(id)
        .bind(mime)
        .bind(mime)
        .bind(query)
        .bind(query)
        .bind(query)
        .bind(limit)
        .fetch_all(pool)
        .await?
    } else if query.is_empty() && mime.is_empty() {
        sqlx::query_as!(Row,
        r#"SELECT id AS "id!", mime, ext, bytes, width, height, original_name, alt, uploaded_by, created_at
           FROM media
           WHERE created_at < ?1 OR (created_at = ?1 AND id < ?2)
           ORDER BY created_at DESC, id DESC
           LIMIT ?3"#,
        at,
        id,
        limit
    )
    .fetch_all(pool)
    .await?
    } else {
        sqlx::query_as::<_, Row>(
            "SELECT id,mime,ext,bytes,width,height,original_name,alt,uploaded_by,created_at
        FROM media WHERE (created_at,id)<(?,?) AND (?='' OR mime=?)
        AND (?='' OR instr(lower(original_name),lower(?))>0 OR instr(lower(alt),lower(?))>0)
        ORDER BY created_at DESC,id DESC LIMIT ?",
        )
        .bind(at)
        .bind(id)
        .bind(mime)
        .bind(mime)
        .bind(query)
        .bind(query)
        .bind(query)
        .bind(limit)
        .fetch_all(pool)
        .await?
    };
    // One query for the whole page, grouped by media id.
    let ids = serde_json::to_string(&rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>())?;
    let found = sqlx::query!(
        r#"SELECT media_id AS "media_id!", width, height, bytes FROM media_variants
           WHERE media_id IN (SELECT value FROM json_each(?)) ORDER BY media_id, width"#,
        ids
    )
    .fetch_all(pool)
    .await?;
    let mut by_media: HashMap<String, Vec<Variant>> = HashMap::new();
    for v in found {
        by_media.entry(v.media_id).or_default().push(Variant {
            width: v.width,
            height: v.height,
            bytes: v.bytes,
        });
    }
    Ok(rows
        .into_iter()
        .map(|r| Media {
            variants: by_media.remove(&r.id).unwrap_or_default(),
            id: r.id,
            mime: r.mime,
            ext: r.ext,
            bytes: r.bytes,
            width: r.width,
            height: r.height,
            original_name: r.original_name,
            alt: r.alt,
            uploaded_by: r.uploaded_by,
            created_at: r.created_at,
        })
        .collect())
}

/// Remove a row (variants cascade) and return what it was, so the caller can
/// delete the files. `None` when the id is unknown.
pub async fn delete(pool: &SqlitePool, id: &str) -> Result<Option<Media>, DbError> {
    let Some(media) = get(pool, id).await? else {
        return Ok(None);
    };
    let done = sqlx::query!("DELETE FROM media WHERE id = ?", id)
        .execute(pool)
        .await?;
    Ok((done.rows_affected() == 1).then_some(media))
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
            mime: "image/png",
            ext: "png",
            bytes: 10,
            width: 2000,
            height: 1000,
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
        assert!(delete(&pool, &x).await.unwrap().is_some());
        assert!(get(&pool, &x).await.unwrap().is_none());
        assert!(delete(&pool, &x).await.unwrap().is_none());
        let (left,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM media_variants")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(left, 0);
    }
}
