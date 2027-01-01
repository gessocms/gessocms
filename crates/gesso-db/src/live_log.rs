//! What changed of the published items and pages, of the files that they show and
//! of the old addresses that lead to them, see migrations 0137, 0142, 0144,
//! 0145, 0147, 0148 and 0150.
//!
//! Something that was made of them is kept with the [`Seen`] from before it was
//! made. It says later what to look at again, and whether this is still the
//! same database.

use crate::DbError;
use sqlx::{FromRow, SqliteConnection, SqliteExecutor};

/// The last row of the log that somebody knew.
#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct Seen {
    pub seq: i64,
    pub mark: String,
}

impl Seen {
    /// As one word.
    #[must_use]
    pub fn text(&self) -> String {
        format!("{}-{}", self.seq, self.mark)
    }

    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let (seq, mark) = text.trim().split_once('-')?;
        Some(Self {
            seq: seq.parse().ok()?,
            mark: mark.to_owned(),
        })
    }
}

/// The newest row.
pub async fn last(db: impl SqliteExecutor<'_>) -> Result<Seen, DbError> {
    let last = sqlx::query_as("SELECT seq, mark FROM live_log ORDER BY seq DESC LIMIT 1");
    Ok(last.fetch_one(db).await?)
}

/// Whether the database still knows this row, so that it is the one from then
/// and says all that changed since.
pub async fn knows(db: impl SqliteExecutor<'_>, seen: &Seen) -> Result<bool, DbError> {
    let known = "SELECT EXISTS (SELECT 1 FROM live_log WHERE seq = ? AND mark = ?)";
    let known = sqlx::query_scalar(known).bind(seen.seq).bind(&seen.mark);
    Ok(known.fetch_one(db).await?)
}

/// The kinds of rows that say what changed. Any other one says: everything.
const KINDS: [&str; 6] = ["item", "page", "file", "copies", "address", "same"];

/// A row behind the one that somebody knew.
#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct Change {
    /// One of [`KINDS`].
    pub kind: String,
    pub id: String,
    /// The date by which lists had the item. `None` when it was not online.
    pub was: Option<i64>,
}

/// What changed since `seen`, the oldest first, or `None` when the log does not
/// say all of it.
pub async fn since(
    conn: &mut SqliteConnection,
    seen: &Seen,
) -> Result<Option<Vec<Change>>, DbError> {
    if !knows(&mut *conn, seen).await? {
        return Ok(None);
    }
    let new = sqlx::query_as("SELECT kind, id, was FROM live_log WHERE seq > ? ORDER BY seq");
    let new: Vec<Change> = new.bind(seen.seq).fetch_all(conn).await?;
    let known = new.iter().all(|c| KINDS.contains(&c.kind.as_str()));
    Ok(known.then_some(new))
}

/// Whoever goes by the log looks at everything the next time. For a change that
/// the database does not see.
pub async fn look_at_all(db: impl SqliteExecutor<'_>) -> Result<(), DbError> {
    sqlx::query("INSERT INTO live_log (kind) VALUES ('all')")
        .execute(db)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_row_is_known_until_everything_changed() {
        let pool = crate::test_pool().await;
        let first = last(&pool).await.unwrap();
        assert_eq!(Seen::parse(&first.text()), Some(first.clone()));
        assert!(knows(&pool, &first).await.unwrap());
        let other = Seen {
            mark: "of another database".into(),
            ..first.clone()
        };
        assert!(!knows(&pool, &other).await.unwrap());

        let log = |id: usize| {
            sqlx::query("INSERT INTO live_log (kind, id) VALUES ('item', ?)").bind(id.to_string())
        };
        log(0).execute(&pool).await.unwrap();
        assert!(knows(&pool, &first).await.unwrap());
        let mut conn = pool.acquire().await.unwrap();
        let new = since(&mut conn, &first).await.unwrap().unwrap();
        assert_eq!((new.len(), &*new[0].kind, &*new[0].id), (1, "item", "0"));
        assert_eq!(since(&mut conn, &other).await.unwrap(), None);
        // Of a kind that this version does not know.
        let other = "INSERT INTO live_log (kind, id) VALUES ('later', 'x')";
        sqlx::query(other).execute(&mut *conn).await.unwrap();
        assert_eq!(since(&mut conn, &first).await.unwrap(), None);
        drop(conn);
        for id in 2..501 {
            log(id).execute(&pool).await.unwrap();
        }
        let rows = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM live_log");
        assert_eq!(rows.fetch_one(&pool).await.unwrap(), 500);
        assert!(!knows(&pool, &first).await.unwrap());

        let before = last(&pool).await.unwrap();
        look_at_all(&pool).await.unwrap();
        let rows = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM live_log");
        assert_eq!(rows.fetch_one(&pool).await.unwrap(), 1);
        assert!(!knows(&pool, &before).await.unwrap());
    }
    /// What changed at a file is one row that names it, also when more goes with
    /// it. What visitors never see is none.
    #[tokio::test]
    async fn a_row_says_which_file_changed() {
        let pool = crate::test_pool().await;
        let [film, words, unused] = ["a", "b", "c"].map(|one| one.repeat(64));
        for id in [&film, &words, &unused] {
            let made = "INSERT INTO media (id, kind, mime, ext, bytes, width, height,
                                           original_name, created_at)
                 VALUES (?, 'image', 'image/jpeg', 'jpg', 1, 1, 1, 'x.jpg', 0)";
            sqlx::query(made).bind(id).execute(&pool).await.unwrap();
            for width in [480, 960] {
                let size = "INSERT INTO media_variants VALUES (?, ?, 1, 1)";
                let size = sqlx::query(size).bind(id).bind(width);
                size.execute(&pool).await.unwrap();
            }
        }
        let captions = "INSERT INTO media_captions (video_id, media_id, language, label)
             VALUES (?, ?, 'en', 'English')";
        let described = "UPDATE media SET alt = 'Garden' WHERE id = ?";
        let named = "UPDATE media SET original_name = 'y.jpg' WHERE id = ?";
        let gone = "DELETE FROM media WHERE id = ?";
        let same = "UPDATE media SET alt = alt, uploaded_by = NULL WHERE id = ?";
        let size = "DELETE FROM media_variants WHERE media_id = ? AND width = 480";
        let larger = "UPDATE media SET width = 2 WHERE id = ?";
        for (sql, args, rows) in [
            (described, vec![&film], Some(vec![("file", &film)])),
            (named, vec![&film], Some(vec![("file", &film)])),
            (same, vec![&film], Some(vec![])),
            (captions, vec![&film, &words], Some(vec![("copies", &film)])),
            // The film loses its captions with them.
            (
                gone,
                vec![&words],
                Some(vec![("copies", &film), ("copies", &words)]),
            ),
            (size, vec![&film], Some(vec![("copies", &film)])),
            (gone, vec![&unused], Some(vec![("copies", &unused)])),
            (larger, vec![&film], None),
        ] {
            let before = last(&pool).await.unwrap();
            let mut query = sqlx::query(sql);
            for arg in args {
                query = query.bind(arg);
            }
            query.execute(&pool).await.unwrap();
            let mut conn = pool.acquire().await.unwrap();
            let new = since(&mut conn, &before).await.unwrap();
            let mut new: Option<Vec<_>> =
                new.map(|new| new.into_iter().map(|c| (c.kind, c.id)).collect());
            new.iter_mut().for_each(|new| new.sort());
            let rows = rows.map(|rows| {
                let rows = rows.into_iter();
                let rows = rows.map(|(kind, id)| (kind.to_owned(), id.clone()));
                rows.collect::<Vec<_>>()
            });
            assert_eq!(new, rows, "{sql}");
        }
    }

    #[tokio::test]
    async fn a_row_says_which_old_address_changed() {
        let pool = crate::test_pool().await;
        let site = gesso_core::content::Site {
            id: gesso_core::content::new_id(),
            name: "S".into(),
            domain: "s.test".into(),
            settings: Default::default(),
            created_at: 0,
        };
        let site = crate::sites::create(&pool, site).await.unwrap().id;
        let made = "INSERT INTO redirects (id, site_id, source, target_kind, target_id, created_at)
             VALUES (?, ?, ?, 'page', 'p', 0)";
        let made = |source: &'static str| {
            sqlx::query(made)
                .bind(gesso_core::content::new_id())
                .bind(site.clone())
                .bind(source)
        };
        let changed = |sql: &'static str| sqlx::query(sql);
        for (query, named) in [
            (made("one"), vec!["one"]),
            (made("two"), vec!["two"]),
            (
                changed("UPDATE redirects SET target_id = 'q' WHERE source = 'one'"),
                vec!["one"],
            ),
            (
                changed("UPDATE redirects SET source = 'three' WHERE source = 'one'"),
                vec!["one", "three"],
            ),
            (changed("DELETE FROM redirects"), vec!["three", "two"]),
        ] {
            let before = last(&pool).await.unwrap();
            query.execute(&pool).await.unwrap();
            let mut conn = pool.acquire().await.unwrap();
            let new = since(&mut conn, &before).await.unwrap().unwrap();
            assert!(new.iter().all(|change| change.kind == "address"));
            let mut ids: Vec<&str> = new.iter().map(|change| &*change.id).collect();
            ids.sort_unstable();
            assert_eq!(ids, named);
        }
    }

    /// A collection shows on many pages. Its place in the list of the editor does
    /// not, and what is stored again as it was is no change.
    #[tokio::test]
    async fn a_change_of_a_collection_says_look_at_everything() {
        let pool = crate::test_pool().await;
        for (sql, is_new) in [
            (
                "INSERT INTO sites (id, name, domain, created_at) VALUES ('s', 'S', '', 0)",
                false,
            ),
            (
                "INSERT INTO collections (id, site_id, name, slug, route)
                 VALUES ('c', 's', 'Posts', 'posts', 'blog')",
                true,
            ),
            (
                "INSERT INTO fields (id, collection_id, name, key, type)
                 VALUES ('f', 'c', 'Title', 'title', 'text')",
                true,
            ),
            ("UPDATE collections SET route = 'blog', position = 7", false),
            ("UPDATE collections SET route = NULL", true),
            ("UPDATE collections SET title_field = 'title'", true),
            (
                "UPDATE collections SET settings_json = '{\"feed\":false}'",
                true,
            ),
            ("UPDATE fields SET type = 'text', help = ''", false),
            ("UPDATE fields SET type = 'long_text'", true),
            ("DELETE FROM fields", true),
            ("DELETE FROM collections", true),
        ] {
            let before = last(&pool).await.unwrap();
            sqlx::query(sql).execute(&pool).await.unwrap();
            assert_eq!(knows(&pool, &before).await.unwrap(), !is_new, "{sql}");
        }
    }

    /// The others keep their order. What nobody sees online is in no list.
    #[tokio::test]
    async fn a_row_says_which_item_has_another_place() {
        let pool = crate::test_pool().await;
        let item = |id: &str, online: &str| {
            format!(
                "INSERT INTO items (id, collection_id, slug, data_json, created_at, updated_at,
                                    published_slug, published_at, first_published_at,
                                    published_data_json, published_seo_json)
                 VALUES ('{id}', 'c', '{id}', '{{}}', 0, 0, {online})"
            )
        };
        let [one, two, draft] = [
            item("a", "'a', 9, 7, '{}', '{}'"),
            item("b", "'b', 9, 8, '{}', '{}'"),
            item("d", "NULL, NULL, NULL, NULL, NULL"),
        ];
        for sql in [
            "INSERT INTO sites (id, name, domain, created_at) VALUES ('s', 'S', '', 0)",
            "INSERT INTO collections (id, site_id, name, slug, route)
             VALUES ('c', 's', 'Posts', 'posts', 'blog'), ('e', 's', 'Events', 'events', NULL)",
            &*one,
            &*two,
            &*draft,
        ] {
            let sql = sqlx::AssertSqlSafe(sql.to_owned());
            sqlx::query(sql).execute(&pool).await.unwrap();
        }
        let (a, b) = (("a", Some(7)), ("b", Some(8)));
        for (sql, moved) in [
            (
                "UPDATE items SET position = 5 WHERE id = 'a'",
                Some(vec![a]),
            ),
            ("UPDATE items SET position = 5", Some(vec![b])),
            ("UPDATE items SET position = position", Some(vec![])),
            ("UPDATE items SET position = 6", Some(vec![a, b])),
            ("UPDATE items SET position = 7 WHERE id = 'd'", Some(vec![])),
            (
                "UPDATE items SET collection_id = 'e' WHERE id = 'd'",
                Some(vec![]),
            ),
            ("UPDATE items SET collection_id = 'e' WHERE id = 'a'", None),
        ] {
            let before = last(&pool).await.unwrap();
            sqlx::query(sql).execute(&pool).await.unwrap();
            let mut conn = pool.acquire().await.unwrap();
            let new = since(&mut conn, &before).await.unwrap();
            let moved = moved.map(|moved| {
                let moved = moved.into_iter();
                let moved = moved.map(|(id, was)| Change {
                    kind: "item".into(),
                    id: id.into(),
                    was,
                });
                moved.collect::<Vec<_>>()
            });
            assert_eq!(new, moved, "{sql}");
        }
    }

    /// Which pages say the same in other languages is on the pages of all of them.
    /// Most translations begin as drafts, and those change nothing.
    #[tokio::test]
    async fn a_translation_counts_once_it_is_online() {
        let pool = crate::test_pool().await;
        let page = |id: &str, live: bool| {
            let live = match live {
                true => format!("'{id}', 1, 't', '{{}}', '{{}}'"),
                false => "NULL, NULL, NULL, NULL, NULL".to_owned(),
            };
            format!(
                "INSERT INTO pages (id, site_id, slug, title, tree_json, updated_at, published_slug,
                                    published_at, published_title, published_tree_json, published_seo_json)
                 VALUES ('{id}', 's', '{id}', 't', '{{}}', 0, {live})"
            )
        };
        let link = |id: &str, lang: &str| {
            format!(
                "INSERT INTO translations (target_id, target_kind, site_id, group_id, lang)
                 VALUES ('{id}', 'page', 's', 'a', '{lang}')"
            )
        };
        for (sql, is_new) in [
            (
                "INSERT INTO sites (id, name, domain, created_at) VALUES ('s', 'S', '', 0)".into(),
                None,
            ),
            (page("a", true), None),
            (page("b", true), None),
            (page("c", false), None),
            (link("c", "pt"), Some(false)),
            (
                "UPDATE translations SET lang = 'es' WHERE target_id = 'c'".into(),
                Some(false),
            ),
            (link("a", "en"), Some(true)),
            (link("b", "fr"), Some(true)),
            (
                "UPDATE translations SET seen_json = '{\"a\":1}'".into(),
                Some(false),
            ),
            (
                "UPDATE translations SET lang = lang, group_id = group_id".into(),
                Some(false),
            ),
            (
                "UPDATE translations SET lang = 'de' WHERE target_id = 'b'".into(),
                Some(true),
            ),
            (
                "DELETE FROM translations WHERE target_id = 'c'".into(),
                Some(false),
            ),
            (
                "DELETE FROM translations WHERE target_id = 'b'".into(),
                Some(true),
            ),
        ] {
            let before = last(&pool).await.unwrap();
            sqlx::query(sqlx::AssertSqlSafe(sql.clone()))
                .execute(&pool)
                .await
                .unwrap();
            if let Some(is_new) = is_new {
                let mut conn = pool.acquire().await.unwrap();
                let new = since(&mut conn, &before).await.unwrap().unwrap();
                let kinds: Vec<&str> = new.iter().map(|change| &*change.kind).collect();
                let all: &[&str] = if is_new { &["same"] } else { &[] };
                assert_eq!(kinds, all, "{sql}");
            }
        }
    }

    /// Whoever made something before an update goes on from there, and visitors do
    /// not wait for a new build.
    #[tokio::test]
    async fn an_update_keeps_the_rows_that_somebody_knew() {
        const LAST: i64 = 142;
        let steps = concat!(env!("CARGO_MANIFEST_DIR"), "/migrations");
        let steps = || sqlx::migrate::Migrator::new(std::path::Path::new(steps));
        let database = crate::Database::Url("sqlite::memory:".into());
        let pool = crate::open::open(&database, true).await.unwrap();
        let mut old = steps().await.unwrap();
        let before = old.iter().filter(|step| step.version < LAST);
        old.migrations = before.cloned().collect::<Vec<_>>().into();
        old.run(&pool).await.unwrap();
        for (kind, id, was) in [("item", "i", Some(7)), ("page", "p", None)] {
            sqlx::query("INSERT INTO live_log (kind, id, was) VALUES (?, ?, ?)")
                .bind(kind)
                .bind(id)
                .bind(was)
                .execute(&pool)
                .await
                .unwrap();
        }
        type Rows = Vec<(i64, String, String, Option<i64>, String)>;
        let rows = || async {
            let rows = "SELECT seq, kind, id, was, mark FROM live_log ORDER BY seq";
            let rows = sqlx::query_as(rows).fetch_all(&pool).await;
            rows.unwrap() as Rows
        };
        let triggers = || async {
            let named = "SELECT name FROM sqlite_schema WHERE type = 'trigger'
                 AND sql LIKE '%live_log%' ORDER BY name";
            let named = sqlx::query_scalar(named).fetch_all(&pool).await;
            named.unwrap() as Vec<String>
        };
        let (kept, mut named) = (rows().await, triggers().await);
        assert_eq!(kept.len(), 3);
        let first = Seen {
            seq: kept[0].0,
            mark: kept[0].4.clone(),
        };

        steps().await.unwrap().run(&pool).await.unwrap();
        assert_eq!(rows().await, kept);
        let new = ["collections", "fields"].map(|table| {
            let of = |what| format!("{table}_log_{what}");
            ["made", "changed", "gone"].map(of)
        });
        named.extend(new.into_iter().flatten());
        named.extend(["items_log_elsewhere", "media_log_described"].map(String::from));
        named.extend(["made", "changed", "gone"].map(|what| format!("translations_log_{what}")));
        named.sort();
        assert_eq!(triggers().await, named);
        let mut conn = pool.acquire().await.unwrap();
        let new = since(&mut conn, &first).await.unwrap().unwrap();
        assert_eq!((new.len(), new[0].was), (2, Some(7)));
        drop(conn);
        // The numbers go on, and the table still keeps itself short.
        look_at_all(&pool).await.unwrap();
        let now = rows().await;
        assert_eq!((now.len(), now[0].0), (1, kept[2].0 + 1));
    }
}
