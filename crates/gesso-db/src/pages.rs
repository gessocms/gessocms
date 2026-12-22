//! Page aggregate. The layout tree is stored as JSON.

use crate::revisions::{self, Author};
use crate::{clamp_limit, now_ms, parse_object, DbError};
use gesso_core::content::{Page, PageSummary};
use sqlx::{SqliteConnection, SqlitePool};

struct PageRow {
    id: String,
    site_id: String,
    slug: String,
    title: String,
    tree_json: String,
    seo_json: String,
    updated_at: i64,
}

fn to_page(row: PageRow) -> Result<Page, DbError> {
    Ok(Page {
        id: row.id,
        site_id: row.site_id,
        slug: row.slug,
        title: row.title,
        tree: serde_json::from_str(&row.tree_json)?,
        seo: parse_object(&row.seo_json, "seo_json")?,
        updated_at: row.updated_at,
    })
}

pub async fn create(pool: &SqlitePool, page: Page) -> Result<Page, DbError> {
    let mut conn = pool.acquire().await?;
    create_in(&mut conn, page).await
}

pub async fn create_in(conn: &mut SqliteConnection, mut page: Page) -> Result<Page, DbError> {
    page.validate()?;
    if page.updated_at == 0 {
        page.updated_at = now_ms();
    }
    let tree_json = serde_json::to_string(&page.tree)?;
    let seo_json = serde_json::to_string(&page.seo)?;
    sqlx::query!(
        r#"
        INSERT INTO pages (id, site_id, slug, title, tree_json, seo_json, updated_at)
        VALUES (?, ?, ?, ?, ?, ?, ?)
        "#,
        page.id,
        page.site_id,
        page.slug,
        page.title,
        tree_json,
        seo_json,
        page.updated_at
    )
    .execute(&mut *conn)
    .await?;
    Ok(page)
}

pub async fn slugs_in(conn: &mut SqliteConnection, site_id: &str) -> Result<Vec<String>, DbError> {
    let rows = sqlx::query_scalar!(
        r#"SELECT slug AS "slug!" FROM pages WHERE site_id = ?"#,
        site_id
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows)
}

pub async fn get(pool: &SqlitePool, id: &str) -> Result<Option<Page>, DbError> {
    let mut conn = pool.acquire().await?;
    get_in(&mut conn, id).await
}

pub async fn get_in(conn: &mut SqliteConnection, id: &str) -> Result<Option<Page>, DbError> {
    let row = sqlx::query_as!(
        PageRow,
        r#"
        SELECT id AS "id!", site_id AS "site_id!", slug AS "slug!", title AS "title!",
               tree_json AS "tree_json!", seo_json AS "seo_json!", updated_at AS "updated_at!"
        FROM pages
        WHERE id = ? AND deleted_at IS NULL
        "#,
        id
    )
    .fetch_optional(&mut *conn)
    .await?;
    row.map(to_page).transpose()
}

/// Page `id` belonging to `site_id`, or `None` if missing or on another site.
pub async fn get_in_site(
    conn: &mut SqliteConnection,
    site_id: &str,
    id: &str,
) -> Result<Option<Page>, DbError> {
    let row = sqlx::query_as!(
        PageRow,
        r#"
        SELECT id AS "id!", site_id AS "site_id!", slug AS "slug!", title AS "title!",
               tree_json AS "tree_json!", seo_json AS "seo_json!", updated_at AS "updated_at!"
        FROM pages
        WHERE id = ? AND site_id = ? AND deleted_at IS NULL
        "#,
        id,
        site_id
    )
    .fetch_optional(&mut *conn)
    .await?;
    row.map(to_page).transpose()
}

pub async fn list(pool: &SqlitePool, site_id: &str) -> Result<Vec<Page>, DbError> {
    let rows = sqlx::query_as!(
        PageRow,
        r#"
        SELECT id AS "id!", site_id AS "site_id!", slug AS "slug!", title AS "title!",
               tree_json AS "tree_json!", seo_json AS "seo_json!", updated_at AS "updated_at!"
        FROM pages
        WHERE site_id = ? AND deleted_at IS NULL
        ORDER BY slug ASC, id ASC
        "#,
        site_id
    )
    .fetch_all(pool)
    .await?;
    rows.into_iter().map(to_page).collect()
}

pub async fn list_summaries(
    pool: &SqlitePool,
    site_id: &str,
    after_slug: Option<&str>,
    limit: i64,
) -> Result<Vec<PageSummary>, DbError> {
    let limit = clamp_limit(limit);
    let rows = sqlx::query_as!(
        PageSummary,
        r#"
        SELECT id AS "id!", site_id AS "site_id!", slug AS "slug!", title AS "title!",
               updated_at AS "updated_at!"
        FROM pages
        WHERE site_id = ?
          AND deleted_at IS NULL
          AND (? IS NULL OR slug > ?)
        ORDER BY slug ASC, id ASC
        LIMIT ?
        "#,
        site_id,
        after_slug,
        after_slug,
        limit
    )
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// All pages across sites in one query. Keyset is `(slug, id)` so the same
/// slug on different sites is not skipped.
pub async fn list_all_summaries(
    pool: &SqlitePool,
    site_id: Option<&str>,
    after_slug: Option<&str>,
    after_id: Option<&str>,
    limit: i64,
) -> Result<Vec<PageSummary>, DbError> {
    // Allow 201 so callers can fetch `limit + 1` (max 200) to detect a next page.
    let limit = if limit <= 0 { 50 } else { limit.min(201) };
    // ("", "") sorts before every row, so no cursor needs no extra branch.
    let after_slug = after_slug.unwrap_or("");
    let after_id = after_id.unwrap_or("");
    // Separate queries so each one can seek an index instead of scanning pages.
    let rows = match site_id {
        Some(site_id) => {
            sqlx::query_as!(
                PageSummary,
                r#"
                SELECT id AS "id!", site_id AS "site_id!", slug AS "slug!", title AS "title!",
                       updated_at AS "updated_at!"
                FROM pages
                WHERE site_id = ? AND deleted_at IS NULL AND (slug, id) > (?, ?)
                ORDER BY slug ASC, id ASC
                LIMIT ?
                "#,
                site_id,
                after_slug,
                after_id,
                limit
            )
            .fetch_all(pool)
            .await?
        }
        None => {
            sqlx::query_as!(
                PageSummary,
                r#"
                SELECT id AS "id!", site_id AS "site_id!", slug AS "slug!", title AS "title!",
                       updated_at AS "updated_at!"
                FROM pages
                WHERE deleted_at IS NULL AND (slug, id) > (?, ?)
                ORDER BY slug ASC, id ASC
                LIMIT ?
                "#,
                after_slug,
                after_id,
                limit
            )
            .fetch_all(pool)
            .await?
        }
    };
    Ok(rows)
}

/// A draft as the editor loads it. One read, so the tree, its revision and the
/// publish state always belong together.
#[derive(Debug, Clone)]
pub struct Draft {
    pub page: Page,
    pub revision: i64,
    pub published_at: Option<i64>,
}

pub async fn draft(pool: &SqlitePool, id: &str) -> Result<Option<Draft>, DbError> {
    let mut conn = pool.acquire().await?;
    draft_in(&mut conn, id).await
}

pub async fn draft_in(conn: &mut SqliteConnection, id: &str) -> Result<Option<Draft>, DbError> {
    let row = sqlx::query!(
        r#"
        SELECT id AS "id!", site_id AS "site_id!", slug AS "slug!", title AS "title!",
               tree_json AS "tree_json!", seo_json AS "seo_json!", updated_at AS "updated_at!",
               revision AS "revision!", published_at
        FROM pages
        WHERE id = ? AND deleted_at IS NULL
        "#,
        id
    )
    .fetch_optional(&mut *conn)
    .await?;
    row.map(|r| {
        Ok(Draft {
            revision: r.revision,
            published_at: r.published_at,
            page: to_page(PageRow {
                id: r.id,
                site_id: r.site_id,
                slug: r.slug,
                title: r.title,
                tree_json: r.tree_json,
                seo_json: r.seo_json,
                updated_at: r.updated_at,
            })?,
        })
    })
    .transpose()
}

/// Replace the whole draft in its own transaction. `page` was read before that
/// transaction, so this can write an old tree over a newer one: for tests and
/// setup only. Request handlers use [`rename`], or read and [`update_by`]
/// inside one transaction.
pub async fn update(pool: &SqlitePool, page: &Page) -> Result<Page, DbError> {
    let mut tx = crate::begin_immediate(pool).await?;
    let saved = update_in(&mut tx, page).await?;
    tx.commit().await?;
    Ok(saved)
}

/// [`update_by`] with no known author.
pub async fn update_in(conn: &mut SqliteConnection, page: &Page) -> Result<Page, DbError> {
    update_by(conn, page, &Author::default()).await
}

/// Replace the whole draft and record who did it. `page` must have been read
/// on `conn` in the same transaction.
pub async fn update_by(
    conn: &mut SqliteConnection,
    page: &Page,
    by: &Author<'_>,
) -> Result<Page, DbError> {
    page.validate()?;
    let before = get_in_site(conn, &page.site_id, &page.id)
        .await?
        .ok_or(DbError::NotFound)?;
    let from = revisions::current_in(conn, &page.id).await?;
    let updated_at = now_ms();
    let tree_json = serde_json::to_string(&page.tree)?;
    let seo_json = serde_json::to_string(&page.seo)?;
    sqlx::query!(
        r#"
        UPDATE pages
        SET slug = ?, title = ?, tree_json = ?, seo_json = ?, updated_at = ?
        WHERE id = ? AND site_id = ? AND deleted_at IS NULL
        "#,
        page.slug,
        page.title,
        tree_json,
        seo_json,
        updated_at,
        page.id,
        page.site_id
    )
    .execute(&mut *conn)
    .await?;
    let saved = Page {
        updated_at,
        ..page.clone()
    };
    sign(conn, from, &before, &saved, by).await?;
    Ok(saved)
}

/// Record who wrote and what they touched, if the write changed anything.
/// Whoever wrote cannot approve this draft.
async fn sign(
    conn: &mut SqliteConnection,
    from: i64,
    before: &Page,
    after: &Page,
    by: &Author<'_>,
) -> Result<(), DbError> {
    let revision = revisions::current_in(conn, &after.id).await?;
    if revision == from {
        return Ok(());
    }
    if let Some(user) = by.user {
        crate::approvals::note_editor(conn, &after.id, user).await?;
    }
    revisions::sign_in(conn, revision, before, after, by).await
}

/// Change the name and address only. The layout is never read into the write,
/// so a rename cannot undo an edit that lands at the same moment.
pub async fn rename(
    pool: &SqlitePool,
    id: &str,
    title: Option<&str>,
    slug: Option<&str>,
    by: &Author<'_>,
) -> Result<Page, DbError> {
    let mut tx = crate::begin_immediate(pool).await?;
    let (_, after) = rename_in(&mut tx, id, title, slug, by).await?;
    tx.commit().await?;
    Ok(after)
}

/// [`rename`] in the caller's transaction. Returns the page before and after.
pub async fn rename_in(
    conn: &mut SqliteConnection,
    id: &str,
    title: Option<&str>,
    slug: Option<&str>,
    by: &Author<'_>,
) -> Result<(Page, Page), DbError> {
    let before = get_in(conn, id).await?.ok_or(DbError::NotFound)?;
    let from = revisions::current_in(conn, id).await?;
    let mut after = before.clone();
    if let Some(title) = title {
        after.title = title.to_owned();
    }
    if let Some(slug) = slug {
        after.slug = slug.to_owned();
    }
    after.validate()?;
    if (&after.title, &after.slug) == (&before.title, &before.slug) {
        return Ok((before, after));
    }
    after.updated_at = now_ms();
    sqlx::query!(
        "UPDATE pages SET slug = ?, title = ?, updated_at = ? WHERE id = ? AND deleted_at IS NULL",
        after.slug,
        after.title,
        after.updated_at,
        id
    )
    .execute(&mut *conn)
    .await?;
    sign(conn, from, &before, &after, by).await?;
    Ok((before, after))
}

/// Permanently remove a trashed page. Live pages 404 so trash is the only door.
pub async fn purge(pool: &SqlitePool, id: &str) -> Result<(), DbError> {
    let mut conn = pool.acquire().await?;
    purge_in(&mut conn, id).await
}

pub async fn purge_in(conn: &mut SqliteConnection, id: &str) -> Result<(), DbError> {
    let res = sqlx::query!(
        "DELETE FROM pages WHERE id = ? AND deleted_at IS NOT NULL",
        id
    )
    .execute(conn)
    .await?;
    if res.rows_affected() == 0 {
        Err(DbError::NotFound)
    } else {
        Ok(())
    }
}

pub async fn delete(pool: &SqlitePool, id: &str) -> Result<(), DbError> {
    let mut conn = pool.acquire().await?;
    delete_in(&mut conn, id).await
}

pub async fn delete_in(conn: &mut SqliteConnection, id: &str) -> Result<(), DbError> {
    let res = sqlx::query!("DELETE FROM pages WHERE id = ?", id)
        .execute(&mut *conn)
        .await?;
    if res.rows_affected() == 0 {
        Err(DbError::NotFound)
    } else {
        Ok(())
    }
}

/// Move a live page to trash and clear its published snapshot.
pub async fn trash(pool: &SqlitePool, id: &str) -> Result<Page, DbError> {
    let mut tx = crate::begin_immediate(pool).await?;
    let (page, _) = trash_in(&mut tx, id).await?;
    tx.commit().await?;
    Ok(page)
}

/// [`trash`] in the caller's transaction. Returns the schedule this cancelled,
/// so that the person who set it can be told.
pub async fn trash_in(
    conn: &mut SqliteConnection,
    id: &str,
) -> Result<(Page, Option<crate::schedules::Cancelled>), DbError> {
    let now = now_ms();
    let row = sqlx::query_as!(
        PageRow,
        r#"
        UPDATE pages
        SET deleted_at = ?,
            published_slug = NULL, published_title = NULL, published_tree_json = NULL,
            published_seo_json = NULL, published_at = NULL
        WHERE id = ? AND deleted_at IS NULL
        RETURNING id AS "id!", site_id AS "site_id!", slug AS "slug!", title AS "title!",
                  tree_json AS "tree_json!", seo_json AS "seo_json!", updated_at AS "updated_at!"
        "#,
        now,
        id
    )
    .fetch_optional(&mut *conn)
    .await?;
    let page = to_page(row.ok_or(DbError::NotFound)?)?;
    let cancelled = crate::schedules::cancel_in(conn, id).await?;
    Ok((page, cancelled))
}

pub async fn restore(pool: &SqlitePool, id: &str) -> Result<Page, DbError> {
    let mut conn = pool.acquire().await?;
    restore_in(&mut conn, id).await
}

pub async fn restore_in(conn: &mut SqliteConnection, id: &str) -> Result<Page, DbError> {
    let row = sqlx::query_as!(
        PageRow,
        r#"
        UPDATE pages
        SET deleted_at = NULL
        WHERE id = ? AND deleted_at IS NOT NULL
        RETURNING id AS "id!", site_id AS "site_id!", slug AS "slug!", title AS "title!",
                  tree_json AS "tree_json!", seo_json AS "seo_json!", updated_at AS "updated_at!"
        "#,
        id
    )
    .fetch_optional(conn)
    .await?;
    to_page(row.ok_or(DbError::NotFound)?)
}

/// The site of a published page and the slug visitors find it under.
pub async fn live_slug(pool: &SqlitePool, id: &str) -> Result<Option<(String, String)>, DbError> {
    Ok(sqlx::query_as(
        "SELECT site_id, published_slug FROM pages
         WHERE id = ? AND published_at IS NOT NULL AND deleted_at IS NULL",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?)
}

/// Id and title of the published pages besides `id`: what can become the
/// front page in its place.
pub async fn other_live(
    pool: &SqlitePool,
    site_id: &str,
    id: &str,
) -> Result<Vec<(String, String)>, DbError> {
    Ok(sqlx::query_as(
        "SELECT id, published_title FROM pages
         WHERE site_id = ? AND id <> ? AND published_at IS NOT NULL AND deleted_at IS NULL
         ORDER BY published_title COLLATE NOCASE, id LIMIT 200",
    )
    .bind(site_id)
    .bind(id)
    .fetch_all(pool)
    .await?)
}

/// Title of the front page, as visitors see it, and how many pages are live.
pub async fn front(pool: &SqlitePool, site_id: &str) -> Result<(Option<String>, i64), DbError> {
    Ok(sqlx::query_as(
        "SELECT max(CASE WHEN published_slug = '' THEN published_title END), count(*) FROM pages
         WHERE site_id = ? AND published_at IS NOT NULL AND deleted_at IS NULL",
    )
    .bind(site_id)
    .fetch_one(pool)
    .await?)
}

/// Move a published page to the front page (`""`), in its draft and its
/// published version. The page that was there goes back to the address it had
/// before, or gets a free one, and its old addresses keep leading to it.
/// Content is not touched, so this never publishes an unfinished draft.
///
/// [`DbError::NotFound`] when the page is not published.
pub async fn make_home(pool: &SqlitePool, id: &str, by: &Author<'_>) -> Result<(), DbError> {
    let mut tx = crate::begin_immediate(pool).await?;
    make_home_in(&mut tx, id, by).await?;
    tx.commit().await?;
    Ok(())
}

/// [`make_home`] in the caller's transaction.
pub async fn make_home_in(
    conn: &mut SqliteConnection,
    id: &str,
    by: &Author<'_>,
) -> Result<(), DbError> {
    let (site_id, slug, live): (String, String, String) = sqlx::query_as(
        "SELECT site_id, slug, published_slug FROM pages
         WHERE id = ? AND published_at IS NOT NULL AND deleted_at IS NULL",
    )
    .bind(id)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(DbError::NotFound)?;
    if slug.is_empty() && live.is_empty() {
        return Ok(());
    }
    // The front page of the draft and of the live site can be two pages.
    let holders: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM pages
         WHERE site_id = ? AND id <> ? AND (slug = '' OR published_slug = '')",
    )
    .bind(&site_id)
    .bind(id)
    .fetch_all(&mut *conn)
    .await?;
    for holder in &holders {
        let free = match earlier_slug_in(conn, &site_id, holder).await? {
            Some(earlier) => earlier,
            None => free_slug_in(conn, &site_id, "home").await?,
        };
        sqlx::query("UPDATE page_redirects SET to_slug = ? WHERE page_id = ? AND to_slug = ''")
            .bind(&free)
            .bind(holder)
            .execute(&mut *conn)
            .await?;
        crate::redirects::claim_slug_in(conn, &site_id, &free).await?;
        readdress(conn, holder, &free, by).await?;
    }
    sqlx::query("UPDATE pages SET published_slug = '' WHERE id = ?")
        .bind(id)
        .execute(&mut *conn)
        .await?;
    readdress(conn, id, "", by).await?;
    crate::redirects::upsert_in(conn, &site_id, &live, "", id).await?;
    crate::redirects::claim_slug_in(conn, &site_id, "").await?;
    Ok(())
}

/// Give a page that is, or becomes, the front page the address `slug`, and
/// sign the draft revision this makes.
async fn readdress(
    conn: &mut SqliteConnection,
    id: &str,
    slug: &str,
    by: &Author<'_>,
) -> Result<(), DbError> {
    let from = revisions::current_in(conn, id).await;
    let before = get_in(conn, id).await?;
    sqlx::query(
        "UPDATE pages SET slug = iif(slug = '' OR ?1 = '', ?1, slug),
             published_slug = iif(published_slug = '', ?1, published_slug)
         WHERE id = ?2",
    )
    .bind(slug)
    .bind(id)
    .execute(&mut *conn)
    .await?;
    // A page in the trash moves too, but has no draft anybody is editing.
    if let (Some(before), Ok(from)) = (before, from) {
        let after = get_in(conn, id).await?.ok_or(DbError::NotFound)?;
        sign(conn, from, &before, &after, by).await?;
    }
    Ok(())
}

/// The last address this page had before it became the front page, unless
/// something else uses it by now.
async fn earlier_slug_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    id: &str,
) -> Result<Option<String>, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT r.from_slug FROM page_redirects r
         WHERE r.page_id = ?2 AND r.to_slug = '' AND r.from_slug <> ''
           AND NOT EXISTS (SELECT 1 FROM pages p WHERE p.site_id = ?1 AND p.id <> ?2
                           AND (p.slug = r.from_slug OR p.published_slug = r.from_slug))
           AND NOT EXISTS (SELECT 1 FROM pages p, json_each(p.published_seo_json, '$.gesso_redirects') a
                           WHERE p.site_id = ?1 AND a.value = r.from_slug)
         ORDER BY r.created_at DESC, r.id DESC LIMIT 1",
    )
    .bind(site_id)
    .bind(id)
    .fetch_optional(conn)
    .await?)
}

/// `base`, or `base-2` and so on: an address no page of the site uses, not
/// even as an old address.
async fn free_slug_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    base: &str,
) -> Result<String, DbError> {
    let mut n = 1;
    loop {
        let slug = match n {
            1 => base.to_owned(),
            n => format!("{base}-{n}"),
        };
        let taken: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM pages WHERE site_id = ?1
                           AND (slug = ?2 OR published_slug = ?2))
                 OR EXISTS(SELECT 1 FROM page_redirects WHERE site_id = ?1 AND from_slug = ?2)
                 OR EXISTS(SELECT 1 FROM pages p, json_each(p.published_seo_json, '$.gesso_redirects') a
                           WHERE p.site_id = ?1 AND a.value = ?2)",
        )
        .bind(site_id)
        .bind(&slug)
        .fetch_one(&mut *conn)
        .await?;
        if !taken {
            return Ok(slug);
        }
        n += 1;
    }
}

pub async fn list_trashed(pool: &SqlitePool, site_id: &str) -> Result<Vec<PageSummary>, DbError> {
    let rows = sqlx::query_as!(
        PageSummary,
        r#"
        SELECT id AS "id!", site_id AS "site_id!", slug AS "slug!", title AS "title!",
               updated_at AS "updated_at!"
        FROM pages
        WHERE site_id = ? AND deleted_at IS NOT NULL
        ORDER BY deleted_at DESC, id ASC
        "#,
        site_id
    )
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// Pages whose draft or published tree/seo mention `needle` (a media id).
/// Includes trashed pages so restoring one cannot point at a deleted file.
pub async fn referencing(pool: &SqlitePool, needle: &str) -> Result<Vec<PageSummary>, DbError> {
    let rows = sqlx::query_as!(
        PageSummary,
        r#"
        SELECT id AS "id!", site_id AS "site_id!", slug AS "slug!", title AS "title!",
               updated_at AS "updated_at!"
        FROM pages
        WHERE instr(tree_json, ?) > 0
          OR instr(seo_json, ?) > 0
          OR instr(ifnull(published_tree_json, ''), ?) > 0
          OR instr(ifnull(published_seo_json, ''), ?) > 0
        ORDER BY slug ASC, id ASC
        "#,
        needle,
        needle,
        needle,
        needle
    )
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// Pages whose draft or published tree binds `collection` (a collection slug).
/// Includes trashed pages so restoring one cannot point at a deleted collection.
pub async fn referencing_collection(
    pool: &SqlitePool,
    site_id: &str,
    slug: &str,
) -> Result<Vec<PageSummary>, DbError> {
    let rows = sqlx::query_as!(
        PageSummary,
        r#"
        SELECT id AS "id!", site_id AS "site_id!", slug AS "slug!", title AS "title!",
               updated_at AS "updated_at!"
        FROM pages
        WHERE site_id = ?
          AND (
            EXISTS (
              SELECT 1 FROM json_tree(tree_json)
              WHERE key = 'collection' AND atom = ?
            )
            OR EXISTS (
              SELECT 1 FROM json_tree(ifnull(published_tree_json, '{}'))
              WHERE key = 'collection' AND atom = ?
            )
          )
        ORDER BY slug ASC, id ASC
        "#,
        site_id,
        slug,
        slug
    )
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// Shared by tests in other repository modules.
#[cfg(test)]
pub(crate) fn sample_tree() -> gesso_core::content::Node {
    use gesso_core::content::{new_id, Node};
    use serde_json::{json, Map};
    let mut style = Map::new();
    style.insert("padding".into(), json!("16px"));
    Node {
        id: new_id(),
        kind: "root".into(),
        style,
        text: None,
        binding: None,
        children: vec![Node {
            id: new_id(),
            kind: "heading".into(),
            style: Map::new(),
            text: Some("Hello".into()),
            binding: None,
            children: vec![],
        }],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sites;
    use crate::test_pool;
    use gesso_core::content::{new_id, Node, Site};
    use serde_json::Map;

    async fn seed_site(pool: &SqlitePool) -> Site {
        sites::create(
            pool,
            Site {
                id: new_id(),
                name: "Acme".into(),
                domain: "acme.test".into(),
                settings: Map::new(),
                created_at: 0,
            },
        )
        .await
        .unwrap()
    }

    fn sample_page(site_id: String, slug: &str, tree: Node) -> Page {
        Page {
            id: new_id(),
            site_id,
            slug: slug.into(),
            title: "Home".into(),
            tree,
            seo: Map::new(),
            updated_at: 0,
        }
    }

    #[tokio::test]
    async fn page_crud_and_tree_round_trip() {
        let pool = test_pool().await;
        let site = seed_site(&pool).await;
        let tree = sample_tree();
        let created = create(&pool, sample_page(site.id.clone(), "", tree.clone()))
            .await
            .unwrap();
        let got = get(&pool, &created.id).await.unwrap().unwrap();
        assert_eq!(got.tree, tree);
        assert_eq!(got.slug, "");
        assert_eq!(got.title, "Home");

        let mut updated = got.clone();
        updated.title = "Welcome".into();
        updated.slug = "home".into();
        updated.tree.children[0].text = Some("Hi".into());
        let saved = update(&pool, &updated).await.unwrap();
        assert_eq!(saved.title, "Welcome");
        assert_eq!(saved.tree.children[0].text.as_deref(), Some("Hi"));
        assert!(saved.updated_at >= created.updated_at);

        assert_eq!(list(&pool, &site.id).await.unwrap().len(), 1);
        assert_eq!(
            list_summaries(&pool, &site.id, None, 50)
                .await
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            list_all_summaries(&pool, None, None, None, 50)
                .await
                .unwrap()
                .len(),
            1
        );
        delete(&pool, &created.id).await.unwrap();
        assert!(get(&pool, &created.id).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn page_rejects_bad_slug_and_duplicate_node_ids() {
        let pool = test_pool().await;
        let site = seed_site(&pool).await;
        let mut page = sample_page(site.id.clone(), "Nope", sample_tree());
        assert!(create(&pool, page.clone()).await.is_err());

        let dup = new_id();
        page.slug = "ok".into();
        page.tree = Node {
            id: dup.clone(),
            kind: "root".into(),
            style: Map::new(),
            text: None,
            binding: None,
            children: vec![Node {
                id: dup,
                kind: "text".into(),
                style: Map::new(),
                text: None,
                binding: None,
                children: vec![],
            }],
        };
        assert!(create(&pool, page).await.is_err());
    }

    #[tokio::test]
    async fn page_slug_is_unique_per_site() {
        let pool = test_pool().await;
        let site = seed_site(&pool).await;
        create(&pool, sample_page(site.id.clone(), "about", sample_tree()))
            .await
            .unwrap();
        let err = create(&pool, sample_page(site.id, "about", sample_tree()))
            .await
            .unwrap_err();
        assert!(matches!(err, DbError::Conflict));
    }

    #[tokio::test]
    async fn list_all_summaries_keyset_keeps_duplicate_slugs() {
        let pool = test_pool().await;
        let mut ids = Vec::new();
        for _ in 0..3 {
            let site = seed_site(&pool).await;
            let page = create(&pool, sample_page(site.id.clone(), "about", sample_tree()))
                .await
                .unwrap();
            ids.push(page.id);
        }
        ids.sort();
        let first = list_all_summaries(&pool, None, None, None, 2)
            .await
            .unwrap();
        assert_eq!(first.len(), 2);
        let last = &first[1];
        let rest = list_all_summaries(&pool, None, Some(&last.slug), Some(&last.id), 2)
            .await
            .unwrap();
        assert_eq!(
            rest.len(),
            1,
            "same slug on another site must not be skipped"
        );
        let mut got: Vec<_> = first.into_iter().chain(rest).map(|p| p.id).collect();
        got.sort();
        assert_eq!(got, ids);
    }

    #[tokio::test]
    async fn trash_hides_from_live_lists_and_restore_returns_it() {
        let pool = test_pool().await;
        let site = seed_site(&pool).await;
        let page = create(&pool, sample_page(site.id.clone(), "about", sample_tree()))
            .await
            .unwrap();
        trash(&pool, &page.id).await.unwrap();
        assert!(get(&pool, &page.id).await.unwrap().is_none());
        assert!(list(&pool, &site.id).await.unwrap().is_empty());
        assert_eq!(list_trashed(&pool, &site.id).await.unwrap().len(), 1);
        let needle = page.tree.children[0].text.clone().unwrap();
        assert_eq!(referencing(&pool, &needle).await.unwrap().len(), 1);
        restore(&pool, &page.id).await.unwrap();
        assert!(get(&pool, &page.id).await.unwrap().is_some());
        assert!(list_trashed(&pool, &site.id).await.unwrap().is_empty());
        purge(&pool, &page.id).await.unwrap_err();
        trash(&pool, &page.id).await.unwrap();
        purge(&pool, &page.id).await.unwrap();
        assert!(get(&pool, &page.id).await.unwrap().is_none());
        assert!(list_trashed(&pool, &site.id).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn another_page_can_take_over_the_front_page() {
        let pool = test_pool().await;
        let site = seed_site(&pool).await;
        let mut old = create(&pool, sample_page(site.id.clone(), "start", sample_tree()))
            .await
            .unwrap();
        crate::published::publish_page(&pool, &old.id)
            .await
            .unwrap();
        old.slug = String::new();
        update(&pool, &old).await.unwrap();
        crate::published::publish_page(&pool, &old.id)
            .await
            .unwrap();
        let new = create(
            &pool,
            sample_page(site.id.clone(), "welcome", sample_tree()),
        )
        .await
        .unwrap();
        create(&pool, sample_page(site.id.clone(), "home", sample_tree()))
            .await
            .unwrap();
        assert!(matches!(
            make_home(&pool, &new.id, &Author::default()).await,
            Err(DbError::NotFound)
        ));
        crate::published::publish_page(&pool, &new.id)
            .await
            .unwrap();

        make_home(&pool, &new.id, &Author::default()).await.unwrap();
        make_home(&pool, &new.id, &Author::default()).await.unwrap();

        let live = crate::published::list_rows(&pool, &site.id).await.unwrap();
        let live: Vec<_> = live.iter().map(|p| (p.slug.as_str(), &p.id)).collect();
        assert_eq!(live, [("", &new.id), ("start", &old.id)]);
        assert_eq!(get(&pool, &new.id).await.unwrap().unwrap().slug, "");
        assert_eq!(get(&pool, &old.id).await.unwrap().unwrap().slug, "start");
        assert_eq!(hops(&pool, &site.id).await, ["welcome > "]);

        // And back again: each page has the address it started with.
        make_home(&pool, &old.id, &Author::default()).await.unwrap();
        assert_eq!(get(&pool, &old.id).await.unwrap().unwrap().slug, "");
        assert_eq!(get(&pool, &new.id).await.unwrap().unwrap().slug, "welcome");
        assert_eq!(hops(&pool, &site.id).await, ["start > "]);
    }

    async fn hops(pool: &SqlitePool, site: &str) -> Vec<String> {
        crate::redirects::list_for_site(pool, site)
            .await
            .unwrap()
            .iter()
            .map(|h| format!("{} > {}", h.from_slug, h.to_slug))
            .collect()
    }

    #[tokio::test]
    async fn a_former_front_page_does_not_take_an_address_from_another_page() {
        let pool = test_pool().await;
        let site = seed_site(&pool).await;
        let mut ids = Vec::new();
        for slug in ["", "start"] {
            let page = create(&pool, sample_page(site.id.clone(), slug, sample_tree()))
                .await
                .unwrap();
            crate::published::publish_page(&pool, &page.id)
                .await
                .unwrap();
            ids.push(page.id);
        }
        let by = Author::default();
        // A front page from the start never had another address.
        make_home(&pool, &ids[1], &by).await.unwrap();
        assert_eq!(get(&pool, &ids[0]).await.unwrap().unwrap().slug, "home");

        // Somebody drafts a page where "start" was.
        create(&pool, sample_page(site.id.clone(), "start", sample_tree()))
            .await
            .unwrap();
        make_home(&pool, &ids[0], &by).await.unwrap();
        assert_eq!(get(&pool, &ids[1]).await.unwrap().unwrap().slug, "home-2");
    }

    #[tokio::test]
    async fn referencing_finds_a_media_id_in_the_tree() {
        let pool = test_pool().await;
        let site = seed_site(&pool).await;
        let hash = "a".repeat(64);
        let mut tree = sample_tree();
        tree.children[0].text = Some(format!("/media/{hash}.png"));
        let page = create(&pool, sample_page(site.id, "photo", tree))
            .await
            .unwrap();
        let hits = referencing(&pool, &hash).await.unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, page.id);
    }

    #[tokio::test]
    async fn referencing_includes_trashed_pages() {
        let pool = test_pool().await;
        let site = seed_site(&pool).await;
        let hash = "b".repeat(64);
        let mut tree = sample_tree();
        tree.children[0].text = Some(format!("/media/{hash}.png"));
        let page = create(&pool, sample_page(site.id, "photo", tree))
            .await
            .unwrap();
        trash(&pool, &page.id).await.unwrap();
        let hits = referencing(&pool, &hash).await.unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, page.id);
        purge(&pool, &page.id).await.unwrap();
        assert!(referencing(&pool, &hash).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn referencing_collection_includes_trashed_pages() {
        let pool = test_pool().await;
        let site = seed_site(&pool).await;
        let mut tree = sample_tree();
        tree.children[0].binding = Some(gesso_core::content::Binding {
            collection: "posts".into(),
            field: Some("title".into()),
            ..Default::default()
        });
        let page = create(&pool, sample_page(site.id.clone(), "blog", tree))
            .await
            .unwrap();
        assert_eq!(
            referencing_collection(&pool, &site.id, "posts")
                .await
                .unwrap()
                .len(),
            1
        );
        trash(&pool, &page.id).await.unwrap();
        let hits = referencing_collection(&pool, &site.id, "posts")
            .await
            .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, page.id);
        assert!(referencing_collection(&pool, &site.id, "other")
            .await
            .unwrap()
            .is_empty());
        purge(&pool, &page.id).await.unwrap();
        assert!(referencing_collection(&pool, &site.id, "posts")
            .await
            .unwrap()
            .is_empty());
    }

    #[tokio::test]
    async fn deleting_a_site_cascades_pages() {
        let pool = test_pool().await;
        let site = seed_site(&pool).await;
        let page = create(&pool, sample_page(site.id.clone(), "x", sample_tree()))
            .await
            .unwrap();
        sites::delete(&pool, &site.id).await.unwrap();
        assert!(get(&pool, &page.id).await.unwrap().is_none());
    }

    /// Measurement: page through every page the way the editor does.
    #[tokio::test]
    #[ignore = "measurement: run with --ignored --nocapture"]
    async fn list_all_summaries_timing() {
        let path = std::env::temp_dir().join(format!("gesso-list-{}.db", new_id()));
        let pool = crate::connect(&format!("sqlite://{}", path.display()))
            .await
            .unwrap();
        let site = seed_site(&pool).await;
        let mut tree = sample_tree();
        tree.children[0].text = Some("x".repeat(20_000));
        for i in 0..3000 {
            let mut t = tree.clone();
            t.id = new_id();
            t.children[0].id = new_id();
            create(&pool, sample_page(site.id.clone(), &format!("p{i:05}"), t))
                .await
                .unwrap();
        }
        for site_id in [None, Some(site.id.as_str())] {
            let start = std::time::Instant::now();
            let (mut after, mut seen) = (None::<(String, String)>, 0);
            loop {
                let rows = list_all_summaries(
                    &pool,
                    site_id,
                    after.as_ref().map(|a| a.0.as_str()),
                    after.as_ref().map(|a| a.1.as_str()),
                    200,
                )
                .await
                .unwrap();
                seen += rows.len();
                match rows.last() {
                    Some(p) if rows.len() == 200 => after = Some((p.slug.clone(), p.id.clone())),
                    _ => break,
                }
            }
            assert_eq!(seen, 3000);
            println!("site filter {:?}: {:?}", site_id.is_some(), start.elapsed());
        }
        pool.close().await;
        for ext in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{ext}", path.display()));
        }
    }
}
