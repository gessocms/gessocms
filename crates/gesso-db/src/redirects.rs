//! Old addresses of pages and items.
//!
//! A row names what it leads to, not where: it follows the page or item to
//! every later address, and has no effect while that is not published. One that
//! leads to a feed follows its collection in the same way. The rows of what is
//! in the trash stay for its return, and whoever wants such an address has it.

use crate::{map_db_err, now_ms, DbError};
use gesso_core::content::{new_id, validate_id, Target, TargetKind};
use gesso_core::languages::item_path;
use sqlx::{SqliteConnection, SqlitePool};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Redirect {
    pub id: String,
    pub site_id: String,
    /// A `gesso_core::content::address::Source` as text.
    pub source: String,
    /// `None` when it leads to a file, such as a feed.
    pub target: Option<Target>,
    /// Path of the live page, item or feed without the outer slashes. `None`
    /// while it is not published, or its collection has no pages.
    pub to: Option<String>,
    pub created_at: i64,
}

#[derive(sqlx::FromRow)]
struct Row {
    id: String,
    site_id: String,
    source: String,
    target_kind: Option<String>,
    target_id: Option<String>,
    to: Option<String>,
    created_at: i64,
}

fn to_redirect(row: Row) -> Result<Redirect, DbError> {
    let target = match (row.target_kind, row.target_id) {
        (Some(kind), Some(id)) => Some(Target {
            kind: kind.parse::<TargetKind>()?,
            id,
        }),
        _ => None,
    };
    Ok(Redirect {
        id: row.id,
        site_id: row.site_id,
        source: row.source,
        target,
        to: row.to,
        created_at: row.created_at,
    })
}

macro_rules! select {
    ($rest:literal) => {
        select!(where "r.site_id = ? ", $rest)
    };
    (where $($rest:literal),+) => {
        concat!(
            "SELECT r.id, r.site_id, r.source, r.target_kind, r.target_id, r.created_at,
                coalesce(iif(r.collection_id IS NULL, r.to_path, f.route || '/' || r.to_path),
                    CASE WHEN p.page_kind = 'page' THEN p.published_slug END,
                    ",
            crate::item_path!("c.route", "i.published_slug"),
            ") AS \"to\"
             FROM redirects r
             LEFT JOIN pages p ON r.target_kind = 'page' AND p.id = r.target_id
                AND p.deleted_at IS NULL
             LEFT JOIN items i ON r.target_kind = 'item' AND i.id = r.target_id
                AND i.deleted_at IS NULL
             LEFT JOIN collections c ON c.id = i.collection_id
             LEFT JOIN collections f ON f.id = r.collection_id
             WHERE ",
            $($rest),+
        )
    };
}

/// `source` leads to `target` from now on.
pub async fn add(
    pool: &SqlitePool,
    site_id: &str,
    source: &str,
    target: &Target,
) -> Result<(), DbError> {
    let mut conn = crate::turn(pool).await?;
    add_in(&mut conn, site_id, source, target).await
}

pub async fn add_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    source: &str,
    target: &Target,
) -> Result<(), DbError> {
    validate_id(site_id)?;
    validate_id(&target.id)?;
    sqlx::query(
        "INSERT INTO redirects (id, site_id, source, target_kind, target_id, created_at)
         VALUES (?, ?, ?, ?, ?, ?)
         ON CONFLICT(site_id, source) DO UPDATE SET target_kind = excluded.target_kind,
             target_id = excluded.target_id, to_path = NULL, collection_id = NULL,
             created_at = excluded.created_at",
    )
    .bind(new_id())
    .bind(site_id)
    .bind(source)
    .bind(target.kind.as_str())
    .bind(&target.id)
    .bind(now_ms())
    .execute(conn)
    .await
    .map_err(map_db_err)?;
    Ok(())
}

/// Files that a collection publishes below its route.
const FEEDS: [&str; 2] = ["feed.xml", "feed.json"];

/// `source` leads to the feed at `path` from now on, wherever its collection
/// moves. Returns `false` when no collection of the site is there.
pub async fn add_feed_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    source: &str,
    path: &str,
) -> Result<bool, DbError> {
    let Some((route, file)) = path.rsplit_once('/').filter(|(_, f)| FEEDS.contains(f)) else {
        return Ok(false);
    };
    let done = sqlx::query(
        "INSERT INTO redirects (id, site_id, source, collection_id, to_path, created_at)
         SELECT ?, site_id, ?, id, ?, ? FROM collections WHERE site_id = ? AND route = ?
         ON CONFLICT(site_id, source) DO UPDATE SET target_kind = NULL, target_id = NULL,
             collection_id = excluded.collection_id, to_path = excluded.to_path,
             created_at = excluded.created_at",
    )
    .bind(new_id())
    .bind(source)
    .bind(file)
    .bind(now_ms())
    .bind(site_id)
    .bind(route)
    .execute(conn)
    .await
    .map_err(map_db_err)?;
    Ok(done.rows_affected() == 1)
}

/// Take away the redirect from `source`, if it still leads to a feed that the
/// import `job` brought.
pub async fn delete_feed_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    source: &str,
    job: &str,
) -> Result<(), DbError> {
    sqlx::query(
        "DELETE FROM redirects WHERE site_id = ? AND source = ? AND collection_id IN
             (SELECT target_id FROM import_entries WHERE job_id = ? AND step = 'collection')",
    )
    .bind(site_id)
    .bind(source)
    .bind(job)
    .execute(conn)
    .await?;
    Ok(())
}

/// The feed of a collection was at `from` and is at `to` now.
pub(crate) async fn move_feed_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    from: Option<&str>,
    to: Option<&str>,
) -> Result<(), DbError> {
    for file in FEEDS {
        if let Some(route) = from {
            let old = format!("{route}/{file}");
            add_feed_in(conn, site_id, &old, &old).await?;
        }
        if let Some(route) = to {
            claim_in(conn, site_id, &format!("{route}/{file}")).await?;
        }
    }
    Ok(())
}

/// Something lives at `path` now, so a redirect from there is over.
pub async fn claim(pool: &SqlitePool, site_id: &str, path: &str) -> Result<(), DbError> {
    let mut conn = crate::turn(pool).await?;
    claim_in(&mut conn, site_id, path).await
}

pub async fn claim_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    path: &str,
) -> Result<(), DbError> {
    sqlx::query("DELETE FROM redirects WHERE site_id = ? AND source = ?")
        .bind(site_id)
        .bind(path)
        .execute(conn)
        .await?;
    Ok(())
}

/// [`claim_in`] for every live item of a collection, with their addresses
/// below `route`.
pub(crate) async fn claim_items_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    collection_id: &str,
    route: &str,
) -> Result<(), DbError> {
    sqlx::query(concat!(
        "DELETE FROM redirects WHERE site_id = ?1 AND source IN
             (SELECT ",
        crate::item_path!("?2", "published_slug"),
        " FROM items WHERE collection_id = ?3 AND published_at IS NOT NULL)",
    ))
    .bind(site_id)
    .bind(route)
    .bind(collection_id)
    .execute(conn)
    .await?;
    Ok(())
}

/// [`add_in`] for every live item of a collection, from its address below
/// `route`.
pub(crate) async fn add_items_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    collection_id: &str,
    route: &str,
) -> Result<(), DbError> {
    let live: Vec<(String, String)> = sqlx::query_as(
        "SELECT id, published_slug FROM items WHERE collection_id = ? AND published_at IS NOT NULL",
    )
    .bind(collection_id)
    .fetch_all(&mut *conn)
    .await?;
    let now = now_ms();
    for part in live.chunks(500) {
        let rows = part
            .iter()
            .map(|(id, slug)| [new_id(), item_path(route, slug), id.clone()]);
        let rows: Vec<[String; 3]> = rows.collect();
        sqlx::query(
            "INSERT INTO redirects (id, site_id, source, target_kind, target_id, created_at)
             SELECT value ->> 0, ?1, value ->> 1, 'item', value ->> 2, ?2 FROM json_each(?3) WHERE 1
             ON CONFLICT(site_id, source) DO UPDATE SET target_kind = excluded.target_kind,
                 target_id = excluded.target_id, to_path = NULL, collection_id = NULL,
             created_at = excluded.created_at",
        )
        .bind(site_id)
        .bind(now)
        .bind(serde_json::to_string(&rows)?)
        .execute(&mut *conn)
        .await
        .map_err(map_db_err)?;
    }
    Ok(())
}

/// Take away the redirect from `source`, if it still leads to `target_id`.
pub async fn delete_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    source: &str,
    target_id: &str,
) -> Result<bool, DbError> {
    let done =
        sqlx::query("DELETE FROM redirects WHERE site_id = ? AND source = ? AND target_id = ?")
            .bind(site_id)
            .bind(source)
            .bind(target_id)
            .execute(conn)
            .await?;
    Ok(done.rows_affected() == 1)
}

/// Addresses of a site that lead to this page or item.
pub async fn to_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    target_id: &str,
) -> Result<Vec<String>, DbError> {
    let sql = "SELECT source FROM redirects WHERE site_id = ? AND target_id = ? ORDER BY source";
    let sources = sqlx::query_scalar(sql).bind(site_id).bind(target_id);
    Ok(sources.fetch_all(conn).await?)
}

/// Addresses this page or item had before, latest first.
pub(crate) async fn sources_of(
    conn: &mut SqliteConnection,
    target: &Target,
) -> Result<Vec<String>, DbError> {
    let sql = "SELECT source FROM redirects WHERE target_id = ? ORDER BY created_at DESC, id DESC";
    let sources = sqlx::query_scalar(sql).bind(&target.id);
    Ok(sources.fetch_all(conn).await?)
}

pub async fn get(
    pool: &SqlitePool,
    site_id: &str,
    source: &str,
) -> Result<Option<Redirect>, DbError> {
    let row: Option<Row> = sqlx::query_as(select!("AND r.source = ?"))
        .bind(site_id)
        .bind(source)
        .fetch_optional(pool)
        .await?;
    row.map(to_redirect).transpose()
}

/// Those of a site with one of these sources.
pub(crate) async fn from_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    sources: &str,
) -> Result<Vec<Redirect>, DbError> {
    let rows: Vec<Row> =
        sqlx::query_as(select!("AND r.source IN (SELECT value FROM json_each(?))"))
            .bind(site_id)
            .bind(sources)
            .fetch_all(conn)
            .await?;
    rows.into_iter().map(to_redirect).collect()
}

/// The next `limit` redirects of a site after the id `after`, by id, and how
/// many it has in all.
pub async fn part_of_site_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    after: &str,
    limit: i64,
) -> Result<(Vec<Redirect>, i64), DbError> {
    let count = sqlx::query_scalar("SELECT count(*) FROM redirects WHERE site_id = ?");
    let total = count.bind(site_id).fetch_one(&mut *conn).await?;
    // First which ones, then where only these lead. The plus: by the site.
    // Going by the ids would read those of all other sites.
    let rows: Vec<Row> = sqlx::query_as(select!(
        where "r.id IN (SELECT id FROM redirects WHERE site_id = ? AND +id > ? ORDER BY +id LIMIT ?)
               ORDER BY r.id"
    ))
    .bind(site_id)
    .bind(after)
    .bind(limit)
    .fetch_all(conn)
    .await?;
    let rows: Result<_, _> = rows.into_iter().map(to_redirect).collect();
    Ok((rows?, total))
}

pub async fn list_for_site(pool: &SqlitePool, site_id: &str) -> Result<Vec<Redirect>, DbError> {
    list_for_site_in(&mut *pool.acquire().await?, site_id).await
}

pub async fn list_for_site_in(
    conn: &mut SqliteConnection,
    site_id: &str,
) -> Result<Vec<Redirect>, DbError> {
    let rows: Vec<Row> = sqlx::query_as(select!("ORDER BY r.source"))
        .bind(site_id)
        .fetch_all(conn)
        .await?;
    rows.into_iter().map(to_redirect).collect()
}

/// Where an old address leads, as it is stored.
#[derive(Debug, sqlx::FromRow)]
pub struct Stored {
    pub source: String,
    /// Id of a page or an item.
    pub target_id: Option<String>,
    /// The path, when it leads to none of those.
    pub path: Option<String>,
}

/// Every old address of a site by its source, for somebody who knows where the pages
/// and items are. [`list_for_site`] looks each of them up.
pub async fn all_stored(pool: &SqlitePool, site_id: &str) -> Result<Vec<Stored>, DbError> {
    let all = sqlx::query_as(
        "SELECT r.source, r.target_id,
                iif(r.collection_id IS NULL, r.to_path, f.route || '/' || r.to_path) AS path
         FROM redirects r LEFT JOIN collections f ON f.id = r.collection_id
         WHERE r.site_id = ? ORDER BY r.source",
    );
    Ok(all.bind(site_id).fetch_all(pool).await?)
}

/// The addresses that redirects of a site lead from and that can have to do with
/// the page at `path`, without looking at capitals: above it, below it, or in a
/// folder that has another spelling. There are some more among them.
pub async fn sources_around(
    pool: &SqlitePool,
    site_id: &str,
    path: &str,
) -> Result<Vec<String>, DbError> {
    let folder = path.split('/').next().unwrap_or_default();
    let above = path.match_indices('/').map(|(at, _)| &path[..at]);
    let above: Vec<String> = above.chain([path, ""]).map(str::to_lowercase).collect();
    // By the indexes of migration 0139. Behind a path come `/` and what is below
    // it, or `?`, and `0` and `@` are the next letters after those.
    let all = sqlx::query_scalar(
        "SELECT r.source FROM json_each(?2) v CROSS JOIN redirects r
             ON r.site_id = ?1 AND lower(r.source) = v.value
         UNION SELECT r.source FROM json_each(?2) v CROSS JOIN redirects r
             ON r.site_id = ?1 AND lower(r.source) >= v.value || '?' AND lower(r.source) < v.value || '@'
         UNION SELECT source FROM redirects
         WHERE site_id = ?1 AND lower(source) >= ?3 || '/' AND lower(source) < ?3 || '0'
         UNION SELECT source FROM redirects
         WHERE site_id = ?1 AND lower(source) >= lower(?4) AND lower(source) < lower(?4) || '0'
           AND substr(source, 1, length(?4)) <> ?4
         UNION SELECT source FROM redirects WHERE site_id = ?1 AND source GLOB '*[^ -~]*'",
    );
    let all = all.bind(site_id).bind(serde_json::to_string(&above)?);
    let all = all.bind(path.to_lowercase()).bind(folder);
    Ok(all.fetch_all(pool).await?)
}

/// Whether a redirect leads to the item or page with this id, or to `path`.
pub async fn lead_to(
    pool: &SqlitePool,
    site_id: &str,
    id: &str,
    path: &str,
) -> Result<bool, DbError> {
    let any = "SELECT EXISTS (SELECT 1 FROM redirects
         WHERE site_id = ? AND (target_id = ? OR trim(to_path, '/') = ?))";
    let any = sqlx::query_scalar(any).bind(site_id).bind(id).bind(path);
    Ok(any.fetch_one(pool).await?)
}

/// The first redirects of a site, and how many there are. An import can bring
/// thousands.
pub async fn first_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    limit: i64,
) -> Result<(Vec<Redirect>, i64), DbError> {
    let rows: Vec<Row> = sqlx::query_as(select!("ORDER BY r.source LIMIT ?"))
        .bind(site_id)
        .bind(limit)
        .fetch_all(&mut *conn)
        .await?;
    let all = sqlx::query_scalar("SELECT count(*) FROM redirects WHERE site_id = ?")
        .bind(site_id)
        .fetch_one(conn)
        .await?;
    let rows = rows.into_iter().map(to_redirect);
    Ok((rows.collect::<Result<_, _>>()?, all))
}

/// The live path that `source` leads to, or `None`.
pub async fn resolve(
    pool: &SqlitePool,
    site_id: &str,
    source: &str,
) -> Result<Option<String>, DbError> {
    let hop = get(pool, site_id, source).await?;
    Ok(hop.and_then(|h| h.to).filter(|to| to != source))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{pages, published, sites, test_pool};
    use gesso_core::content::{Page, Site};
    use serde_json::Map;

    async fn site(pool: &SqlitePool) -> Site {
        let site = Site {
            id: new_id(),
            name: "Acme".into(),
            domain: "acme.test".into(),
            settings: Map::new(),
            created_at: 0,
        };
        sites::create(pool, site).await.unwrap()
    }

    async fn page(pool: &SqlitePool, site: &Site, slug: &str) -> Page {
        let page = Page {
            id: new_id(),
            site_id: site.id.clone(),
            slug: slug.into(),
            title: slug.into(),
            tree: pages::sample_tree(),
            seo: Map::new(),
            updated_at: 0,
        };
        let page = pages::create(pool, page).await.unwrap();
        published::publish_page(pool, &page.id).await.unwrap();
        page
    }

    async fn rename(pool: &SqlitePool, page: &Page, slug: &str) {
        let by = Default::default();
        pages::rename(pool, &page.id, None, Some(slug), &by)
            .await
            .unwrap();
        published::publish_page(pool, &page.id).await.unwrap();
    }

    #[tokio::test]
    async fn old_addresses_follow_every_rename() {
        let pool = test_pool().await;
        let site = site(&pool).await;
        let about = page(&pool, &site, "about").await;
        rename(&pool, &about, "team").await;
        rename(&pool, &about, "company/crew").await;
        let to = |source: &'static str| resolve(&pool, &site.id, source);
        assert_eq!(to("about").await.unwrap().as_deref(), Some("company/crew"));
        assert_eq!(to("team").await.unwrap().as_deref(), Some("company/crew"));
        assert_eq!(to("company/crew").await.unwrap(), None);

        // Back to the first name: that is no longer an old address.
        rename(&pool, &about, "about").await;
        assert_eq!(to("about").await.unwrap(), None);
        assert_eq!(to("team").await.unwrap().as_deref(), Some("about"));

        // While the page is offline its old addresses lead nowhere.
        published::unpublish_page(&pool, &about.id).await.unwrap();
        assert_eq!(to("team").await.unwrap(), None);
        published::publish_page(&pool, &about.id).await.unwrap();
        assert_eq!(to("team").await.unwrap().as_deref(), Some("about"));
    }

    /// Off the site, renamed, and back: links to the first address still work.
    #[tokio::test]
    async fn an_address_that_was_public_leads_to_the_next_one() {
        let pool = test_pool().await;
        let site = site(&pool).await;
        let to = |source: &'static str| resolve(&pool, &site.id, source);
        let about = page(&pool, &site, "about").await;
        published::unpublish_page(&pool, &about.id).await.unwrap();
        assert_eq!(to("about").await.unwrap(), None);
        rename(&pool, &about, "team").await;
        assert_eq!(to("about").await.unwrap().as_deref(), Some("team"));
        // The same through the trash.
        pages::trash(&pool, &about.id).await.unwrap();
        pages::restore(&pool, &about.id).await.unwrap();
        rename(&pool, &about, "crew").await;
        assert_eq!(to("team").await.unwrap().as_deref(), Some("crew"));
        assert_eq!(to("about").await.unwrap().as_deref(), Some("crew"));

        // Back at the same address, nothing is left of it.
        published::unpublish_page(&pool, &about.id).await.unwrap();
        published::publish_page(&pool, &about.id).await.unwrap();
        assert!(get(&pool, &site.id, "crew").await.unwrap().is_none());
    }

    #[tokio::test]
    async fn a_new_page_takes_over_an_old_address() {
        let pool = test_pool().await;
        let site = site(&pool).await;
        let about = page(&pool, &site, "about").await;
        rename(&pool, &about, "team").await;
        page(&pool, &site, "about").await;
        assert!(get(&pool, &site.id, "about").await.unwrap().is_none());
    }

    /// Publish as the server does, which keeps what is live as a version.
    async fn kept(pool: &SqlitePool, site: &Site, target: &Target) {
        let mut tx = crate::begin_immediate(pool).await.unwrap();
        let went = crate::versions::Went::default;
        crate::versions::keep_live_in(&mut tx, &site.id, target, went())
            .await
            .unwrap();
        tx.commit().await.unwrap();
    }

    /// Whoever has the address of a page that is offline is followed until that
    /// page is back, and only what led to it before goes back to it.
    #[tokio::test]
    async fn a_page_that_took_an_address_stands_in_for_the_one_that_left() {
        let pool = test_pool().await;
        let site = site(&pool).await;
        let to = |source: &'static str| resolve(&pool, &site.id, source);
        let old = page(&pool, &site, "first").await;
        for slug in ["prices", "prices-old"] {
            rename(&pool, &old, slug).await;
            kept(&pool, &site, &Target::page(&old.id)).await;
        }
        let new = page(&pool, &site, "prices").await;
        kept(&pool, &site, &Target::page(&new.id)).await;
        assert_eq!(to("first").await.unwrap().as_deref(), Some("prices-old"));
        published::unpublish_page(&pool, &old.id).await.unwrap();
        for source in ["first", "prices-old"] {
            assert_eq!(to(source).await.unwrap().as_deref(), Some("prices"));
        }
        // Another address of the new page is its own.
        rename(&pool, &new, "costs").await;
        published::publish_page(&pool, &old.id).await.unwrap();
        assert_eq!(to("prices-old").await.unwrap(), None);
        assert_eq!(to("prices").await.unwrap().as_deref(), Some("costs"));

        // The other way round: offline first, then somebody takes the address.
        published::unpublish_page(&pool, &new.id).await.unwrap();
        let by = Default::default();
        pages::rename(&pool, &new.id, None, Some("later"), &by)
            .await
            .unwrap();
        assert_eq!(to("prices").await.unwrap(), None);
        let last = page(&pool, &site, "costs").await;
        assert_eq!(to("prices").await.unwrap().as_deref(), Some("costs"));
        pages::trash(&pool, &last.id).await.unwrap();
        assert_eq!(to("prices").await.unwrap(), None);
    }

    #[tokio::test]
    async fn redirects_go_with_the_page_and_stay_on_their_site() {
        let pool = test_pool().await;
        let (a, b) = (site(&pool).await, {
            let other = Site {
                id: new_id(),
                domain: "other.test".into(),
                ..site(&pool).await
            };
            sites::create(&pool, other).await.unwrap()
        });
        let about = page(&pool, &a, "about").await;
        add(
            &pool,
            &a.id,
            "2024/03/My_Post.html",
            &Target::page(&about.id),
        )
        .await
        .unwrap();
        assert_eq!(list_for_site(&pool, &a.id).await.unwrap().len(), 1);
        assert!(list_for_site(&pool, &b.id).await.unwrap().is_empty());
        pages::trash(&pool, &about.id).await.unwrap();
        let kept = list_for_site(&pool, &a.id).await.unwrap();
        assert_eq!(kept.len(), 2, "the last address and the one before");
        assert!(kept.iter().all(|r| r.to.is_none()));
        let mut conn = pool.acquire().await.unwrap();
        pages::purge_in(&mut conn, &about.id).await.unwrap();
        drop(conn);
        assert!(list_for_site(&pool, &a.id).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_part_has_what_the_whole_list_has_there() {
        let pool = test_pool().await;
        let site = site(&pool).await;
        let (about, prices) = (
            page(&pool, &site, "about").await,
            page(&pool, &site, "prices").await,
        );
        published::unpublish_page(&pool, &prices.id).await.unwrap();
        let more = "INSERT INTO sites (id, domain, name, created_at)
                    VALUES ('other', 'other.test', 'Other', 0)";
        sqlx::query(more).execute(&pool).await.unwrap();
        // The ids are in another order than the addresses, and those of the
        // other site stand between them. Some lead nowhere now, or to a path.
        let mut conn = pool.acquire().await.unwrap();
        for i in 0..23 {
            let id = format!("{:02}", (i * 7) % 23);
            let kind = (i % 5 > 0).then_some("page");
            let to =
                [None, Some(&about.id), Some(&prices.id)][if i % 5 > 0 { 1 + i % 2 } else { 0 }];
            let path = (i % 5 == 0).then_some("some/path");
            for (of, id) in [(site.id.as_str(), id.clone()), ("other", format!("{id}-"))] {
                sqlx::query(
                    "INSERT INTO redirects (id, site_id, source, target_kind, target_id, to_path, created_at)
                     VALUES (?, ?, ?, ?, ?, ?, ?)",
                )
                .bind(id)
                .bind(of)
                .bind(format!("old-{i:02}"))
                .bind(kind)
                .bind(to)
                .bind(path)
                .bind(i64::try_from(i).unwrap())
                .execute(&mut *conn)
                .await
                .unwrap();
            }
        }
        let text = |all: &[Redirect]| format!("{all:?}");
        let mut all = list_for_site_in(&mut conn, &site.id).await.unwrap();
        all.sort_by(|a, b| a.id.cmp(&b.id));
        assert!(all.len() >= 23);
        assert!(all.iter().any(|one| one.to.is_none()));
        // Also from an id that is gone, or that never was one.
        let from = all.iter().map(|one| one.id.as_str());
        for after in from.chain(["", "05-", "0", "zzz", "ü"]) {
            for limit in [1, 2, 10, 101] {
                let rest = all.iter().filter(|one| one.id.as_str() > after);
                let rest: Vec<Redirect> = rest.take(limit as usize).cloned().collect();
                let part = part_of_site_in(&mut conn, &site.id, after, limit);
                let (part, total) = part.await.unwrap();
                assert_eq!(text(&part), text(&rest), "{limit} after {after:?}");
                assert_eq!(total, all.len() as i64);
            }
        }
        let none = part_of_site_in(&mut conn, "nobody", "", 10).await.unwrap();
        assert_eq!((none.0.len(), none.1), (0, 0));
    }

    #[tokio::test]
    async fn only_addresses_near_a_page_are_looked_at() {
        let pool = test_pool().await;
        let site = site(&pool).await;
        let all = [
            "blog/one",
            "blog/ONE/index.html",
            "blog/one/more",
            "blog/one?page=2",
            "Blog/other",
            "BLOG",
            "blog",
            "caf\u{e9}",
        ];
        let others = [
            "blog/on",
            "blog/ones",
            "blog/two",
            "blogs/one",
            "one",
            "p/blog/one",
        ];
        for source in all.iter().chain(&others) {
            let add =
                "INSERT INTO redirects (id, site_id, source, target_kind, target_id, created_at)
                 VALUES (?, ?, ?, 'item', 'x', 0)";
            let add = sqlx::query(add).bind(new_id()).bind(&site.id).bind(source);
            add.execute(&pool).await.unwrap();
        }
        let mut found = sources_around(&pool, &site.id, "blog/one").await.unwrap();
        found.sort_unstable();
        let mut all = all.map(str::to_owned);
        all.sort_unstable();
        assert_eq!(found, all);
        let leads = async |id, path| lead_to(&pool, &site.id, id, path).await.unwrap();
        assert!(leads("x", "blog/one").await);
        assert!(!leads("y", "blog/one").await);
    }
}
