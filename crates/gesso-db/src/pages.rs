//! Page aggregate. The layout tree is stored as JSON.

use crate::own_roles::Within;
use crate::pending::{self, Text};
use crate::revisions::{self, Author};
use crate::rights::{Because, Right};
use crate::standing::{self, Standing};
use crate::translations;
use crate::{
    addons, addresses, clamp_limit, meant, menus, now_ms, own_roles, parse_object, parts,
    redirects, versions, DbError,
};
use gesso_core::content::{template_slug, validate_path, Page, PageSummary, Target};
use gesso_core::reach::Reach;
use serde_json::{json, Value};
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

/// Store a page whoever asks: for tests and setup only. Request handlers use
/// [`create_in`].
pub async fn create(pool: &SqlitePool, page: Page) -> Result<Page, DbError> {
    let mut conn = crate::turn(pool).await?;
    create_in(&mut conn, page, Right::Allowed(Because::Setup)).await
}

pub async fn create_in(
    conn: &mut SqliteConnection,
    mut page: Page,
    right: Right<'_>,
) -> Result<Page, DbError> {
    page.validate()?;
    right.check_new(&page)?;
    parts::check_in(conn, &page, None).await?;
    addons::check_in(conn, &page, None).await?;
    if page.has_address() {
        addresses::check_in(conn, &page.site_id, &page.slug, None).await?;
        meant::given_away_in(conn, &page.site_id, &page.slug, None).await?;
    }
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
    pending::made_in(conn, &Target::page(&page.id), Vec::new()).await?;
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
        WHERE site_id = ? AND deleted_at IS NULL AND page_kind = 'page'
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
          AND deleted_at IS NULL AND page_kind = 'page'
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
                WHERE site_id = ? AND deleted_at IS NULL AND page_kind = 'page'
                  AND (slug, id) > (?, ?)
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
                WHERE deleted_at IS NULL AND page_kind = 'page' AND (slug, id) > (?, ?)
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

/// The same list for somebody who works on a part of the site: their own pages,
/// and the others as visitors see them. `searched`: with the titles that search
/// engines get. After a page of the same address comes the next id.
pub async fn list_seen(
    conn: &mut SqliteConnection,
    site_id: &str,
    after: (&str, &str),
    limit: i64,
    reach: &Reach,
    searched: bool,
) -> Result<Vec<PageSummary>, DbError> {
    let inside = reach.pages("p");
    let title = match searched {
        true => {
            "coalesce(nullif(json_extract(iif(own, seo_json, published_seo_json), '$.title'), ''),
                      iif(own, title, published_title), '')"
        }
        false => "iif(own, title, coalesce(published_title, ''))",
    };
    let rows: Vec<(String, String, String, String, i64)> =
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "WITH own AS (SELECT p.*, {inside} AS own FROM pages p
                 WHERE p.site_id = ?1 AND p.deleted_at IS NULL AND p.page_kind = 'page'),
              seen AS (SELECT id, site_id, iif(own, slug, coalesce(published_slug, '')) AS slug,
                  {title} AS title, updated_at FROM own WHERE own OR published_at IS NOT NULL)
             SELECT * FROM seen WHERE (slug, id) > (?2, ?3) ORDER BY slug, id LIMIT ?4"
        )))
        .bind(site_id)
        .bind(after.0)
        .bind(after.1)
        .bind(limit)
        .fetch_all(conn)
        .await?;
    let page = |(id, site_id, slug, title, updated_at)| PageSummary {
        id,
        site_id,
        slug,
        title,
        updated_at,
    };
    Ok(rows.into_iter().map(page).collect())
}

/// Longest search for a page, in bytes.
const MAX_SEARCH: usize = 256;

/// Everything that somebody sees of the pages, in the order of the addresses.
async fn all_seen(
    conn: &mut SqliteConnection,
    site_id: &str,
    reach: &Reach,
) -> Result<Vec<PageSummary>, DbError> {
    // SQLite takes a limit below zero for none.
    list_seen(conn, site_id, ("", ""), -1, reach, false).await
}

/// The pages with all words of `text` in their title or address: those that
/// start with it first, and of these the shortest title. And whether there are
/// more than `limit`. Compared here, because `lower()` of SQLite knows only the
/// letters of ASCII.
pub async fn find_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    text: &str,
    limit: usize,
    reach: &Reach,
) -> Result<(Vec<PageSummary>, bool), DbError> {
    if text.len() > MAX_SEARCH {
        return Err(DbError::Refused {
            field: "q",
            message: "This search is too long.".into(),
        });
    }
    let text = text.trim().to_lowercase();
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut found = Vec::new();
    for page in all_seen(conn, site_id, reach).await? {
        let title = page.title.to_lowercase();
        let address = format!("/{}", page.slug.to_lowercase());
        // As the editor looks through a list that it has.
        let whole = format!("{title} {address}");
        if words.iter().all(|word| whole.contains(word)) {
            let starts = title.starts_with(&text)
                || address.starts_with(&text)
                || address[1..].starts_with(&text);
            found.push(((!starts, title.chars().count()), page));
        }
    }
    // Pages of the same rank stay in the order of their addresses.
    found.sort_by_key(|(rank, _)| *rank);
    let more = found.len() > limit;
    let best = found.into_iter().take(limit).map(|(_, page)| page);
    Ok((best.collect(), more))
}

/// The page at the address `slug`, and one more if that has the same title, so
/// that whoever names the page can tell them apart. Nothing without such a page.
pub async fn at_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    slug: &str,
    reach: &Reach,
) -> Result<Vec<PageSummary>, DbError> {
    let mut all = all_seen(conn, site_id, reach).await?;
    let Some(at) = all.iter().position(|page| page.slug == slug) else {
        return Ok(Vec::new());
    };
    let page = all.remove(at);
    let name = |page: &PageSummary| page.title.trim().to_lowercase();
    let wanted = name(&page);
    let same = all.into_iter().find(|other| name(other) == wanted);
    Ok(std::iter::once(page).chain(same).collect())
}

/// Store the page that lays out one item of a collection, and make it the
/// template when the collection has none. It has no address of its own.
pub async fn create_template_in(
    conn: &mut SqliteConnection,
    collection_id: &str,
    page: Page,
    right: Right<'_>,
) -> Result<Page, DbError> {
    let page = copy_template_in(conn, collection_id, page, right).await?;
    sqlx::query(
        "UPDATE collections SET template_page_id = ? WHERE id = ? AND template_page_id IS NULL",
    )
    .bind(&page.id)
    .bind(collection_id)
    .execute(conn)
    .await?;
    Ok(page)
}

/// Store a template that says in another language what one of the collection
/// says. It lays out the items in that language once it is published.
pub async fn copy_template_in(
    conn: &mut SqliteConnection,
    collection_id: &str,
    mut page: Page,
    right: Right<'_>,
) -> Result<Page, DbError> {
    page.slug = template_slug(&page.id);
    let page = create_in(conn, page, right).await?;
    sqlx::query("UPDATE pages SET page_kind = 'item_template', collection_id = ? WHERE id = ?")
        .bind(collection_id)
        .bind(&page.id)
        .execute(conn)
        .await?;
    Ok(page)
}

/// Whether this is a `page`, a `part` or an `item_template`, and of which
/// collection.
pub async fn kind_in(
    conn: &mut SqliteConnection,
    id: &str,
) -> Result<(String, Option<String>), DbError> {
    let row = sqlx::query_as("SELECT page_kind, collection_id FROM pages WHERE id = ?")
        .bind(id)
        .fetch_optional(conn)
        .await?;
    row.ok_or(DbError::NotFound)
}

/// A template with the collection it belongs to.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, sqlx::FromRow)]
pub struct Template {
    pub id: String,
    pub collection_id: String,
    pub title: String,
    pub updated_at: i64,
    pub published_at: Option<i64>,
    /// What visitors see of it, and what waits.
    #[sqlx(skip)]
    pub standing: Standing,
}

/// Templates of one collection, or of the whole site, that are not in the trash.
pub async fn templates_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    collection_id: Option<&str>,
) -> Result<Vec<Template>, DbError> {
    let mut found: Vec<Template> = sqlx::query_as(
        "SELECT id, collection_id, title, updated_at, published_at FROM pages
         WHERE site_id = ?1 AND page_kind = 'item_template' AND deleted_at IS NULL
           AND (?2 IS NULL OR collection_id = ?2)
           AND id NOT IN (SELECT target_id FROM translations WHERE original_id IS NOT NULL)
         ORDER BY title COLLATE NOCASE, id",
    )
    .bind(site_id)
    .bind(collection_id)
    .fetch_all(&mut *conn)
    .await?;
    for template in &mut found {
        let target = Target::page(&template.id);
        template.standing = standing::of(conn, &target).await?.unwrap_or_default();
    }
    Ok(found)
}

/// A draft as the editor loads it. One read, so the tree, its revision and the
/// publish state always belong together.
#[derive(Debug, Clone)]
pub struct Draft {
    pub page: Page,
    pub revision: i64,
    pub published_at: Option<i64>,
    /// Whose items it lays out, for an item template.
    pub collection_id: Option<String>,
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
               revision AS "revision!", published_at, collection_id
        FROM pages
        WHERE id = ? AND deleted_at IS NULL
        "#,
        id
    )
    .fetch_optional(&mut *conn)
    .await?;
    row.map(|r| {
        Ok(Draft {
            collection_id: r.collection_id,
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
    let right = Right::Allowed(Because::Setup);
    let saved = update_by(&mut tx, page, &Author::default(), right).await?;
    tx.commit().await?;
    Ok(saved)
}

/// Replace the whole draft and record who did it. `page` must have been read
/// on `conn` in the same transaction.
pub async fn update_by(
    conn: &mut SqliteConnection,
    page: &Page,
    by: &Author<'_>,
    right: Right<'_>,
) -> Result<Page, DbError> {
    let before = get_in_site(conn, &page.site_id, &page.id)
        .await?
        .ok_or(DbError::NotFound)?;
    let named = (&before.title, &before.slug) == (&page.title, &page.slug);
    if !named || (&before.tree, &before.seo) != (&page.tree, &page.seo) {
        let (times, target) = ((before.updated_at, now_ms()), Target::page(&page.id));
        versions::hourly_in(conn, &target, times, || snapshot(&before)).await?;
    }
    write_in(conn, before, page, by, right).await
}

/// Content of a saved version.
pub(crate) fn snapshot(p: &Page) -> Value {
    json!({ "title": p.title, "slug": p.slug, "tree": p.tree, "seo": p.seo })
}

async fn write_in(
    conn: &mut SqliteConnection,
    before: Page,
    page: &Page,
    by: &Author<'_>,
    right: Right<'_>,
) -> Result<Page, DbError> {
    page.validate()?;
    right.check_in(conn, &before, page).await?;
    parts::check_in(conn, page, Some(&before)).await?;
    addons::check_in(conn, page, Some(&before)).await?;
    let target = Target::page(&page.id);
    if page.slug != before.slug && page.has_address() {
        own_roles::may_address_in(conn, by.user, &page.slug).await?;
        addresses::check_in(conn, &page.site_id, &page.slug, Some(&target)).await?;
        meant::given_away_in(conn, &page.site_id, &page.slug, Some(&target)).await?;
        translations::check_move_in(conn, &page.site_id, &page.id, &page.slug).await?;
    }
    let from = revisions::current_in(conn, &target).await?;
    let updated_at = now_ms();
    let (tree_json, seo_json) = match live_text(conn, page).await? {
        Some(live) => live,
        None => (
            serde_json::to_string(&page.tree)?,
            serde_json::to_string(&page.seo)?,
        ),
    };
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

/// The blocks and settings that visitors see, as they are stored, when `page`
/// says the same. Written again letter by letter, they compare equal in SQL.
async fn live_text(
    conn: &mut SqliteConnection,
    page: &Page,
) -> Result<Option<(String, String)>, DbError> {
    let live: Option<(String, String)> = sqlx::query_as(
        "SELECT published_tree_json, published_seo_json FROM pages
         WHERE id = ? AND published_at IS NOT NULL",
    )
    .bind(&page.id)
    .fetch_optional(conn)
    .await?;
    let Some(live) = live else { return Ok(None) };
    let (tree, seo) = (
        serde_json::from_str(&live.0)?,
        serde_json::from_str(&live.1)?,
    );
    let same = gesso_core::changes::same_page(&page.id, (&tree, &seo), (&page.tree, &page.seo));
    Ok(same.then_some(live))
}

/// Spell what visitors see like the draft, when both say the same.
pub(crate) async fn respell_in(conn: &mut SqliteConnection, page: &Page) -> Result<(), DbError> {
    if live_text(conn, page).await?.is_some() {
        sqlx::query(
            "UPDATE pages SET published_tree_json = tree_json, published_seo_json = seo_json
             WHERE id = ?",
        )
        .bind(&page.id)
        .execute(conn)
        .await?;
    }
    Ok(())
}

/// [`update_by`] for a page that is still being brought in from somewhere else:
/// the time of its last change there stays.
pub async fn complete_in(
    conn: &mut SqliteConnection,
    page: &Page,
    by: &Author<'_>,
    right: Right<'_>,
) -> Result<(), DbError> {
    let before = get_in_site(conn, &page.site_id, &page.id)
        .await?
        .ok_or(DbError::NotFound)?;
    write_in(conn, before, page, by, right).await?;
    // Never older than what visitors see, or its changes would not be noticed.
    sqlx::query("UPDATE pages SET updated_at = max(?, coalesce(published_at, 0)) WHERE id = ?")
        .bind(page.updated_at)
        .bind(&page.id)
        .execute(conn)
        .await?;
    Ok(())
}

async fn sign(
    conn: &mut SqliteConnection,
    from: i64,
    before: &Page,
    after: &Page,
    by: &Author<'_>,
) -> Result<(), DbError> {
    let target = Target::page(&after.id);
    if before.has_address() && after.has_address() && before.slug != after.slug {
        menus::follow_in(conn, &after.site_id, &before.slug, Some(&after.slug)).await?;
    }
    let before = (from, Text::of_page(before));
    revisions::sign_in(conn, &target, before, &Text::of_page(after), by).await
}

/// [`rename_in`] whoever asks: for tests and setup only.
pub async fn rename(
    pool: &SqlitePool,
    id: &str,
    title: Option<&str>,
    slug: Option<&str>,
    by: &Author<'_>,
) -> Result<Page, DbError> {
    let mut tx = crate::begin_immediate(pool).await?;
    let right = Right::Allowed(Because::Setup);
    let (_, after) = rename_in(&mut tx, id, title, slug, by, right).await?;
    tx.commit().await?;
    Ok(after)
}

/// Change the name and address only. The layout is never read into the write,
/// so a rename cannot undo an edit that lands at the same moment. Returns the
/// page before and after.
pub async fn rename_in(
    conn: &mut SqliteConnection,
    id: &str,
    title: Option<&str>,
    slug: Option<&str>,
    by: &Author<'_>,
    right: Right<'_>,
) -> Result<(Page, Page), DbError> {
    let before = get_in(conn, id).await?.ok_or(DbError::NotFound)?;
    let from = revisions::current_in(conn, &Target::page(id)).await?;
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
    right.check_in(conn, &before, &after).await?;
    if after.slug != before.slug {
        if !before.has_address() || !after.has_address() {
            let what = if before.is_part() {
                "A shared part"
            } else {
                "A template"
            };
            return Err(DbError::Refused {
                field: "slug",
                message: format!("{what} has no address of its own."),
            });
        }
        own_roles::may_address_in(conn, by.user, &after.slug).await?;
        let own = Target::page(id);
        addresses::check_in(conn, &after.site_id, &after.slug, Some(&own)).await?;
        meant::given_away_in(conn, &after.site_id, &after.slug, Some(&own)).await?;
        translations::check_move_in(conn, &after.site_id, id, &after.slug).await?;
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
    let mut conn = crate::turn(pool).await?;
    purge_in(&mut conn, id).await
}

pub async fn purge_in(conn: &mut SqliteConnection, id: &str) -> Result<(), DbError> {
    let was: Option<(String, String)> =
        sqlx::query_as("SELECT site_id, slug FROM pages WHERE id = ? AND page_kind = 'page'")
            .bind(id)
            .fetch_optional(&mut *conn)
            .await?;
    let old = redirects::sources_of(conn, &Target::page(id)).await?;
    let res = sqlx::query!(
        "DELETE FROM pages WHERE id = ? AND deleted_at IS NOT NULL",
        id
    )
    .execute(&mut *conn)
    .await?;
    if res.rows_affected() == 0 {
        return Err(DbError::NotFound);
    }
    if let Some((site, slug)) = was {
        for path in old.iter().chain([&slug]) {
            menus::follow_in(conn, &site, path, None).await?;
        }
    }
    Ok(())
}

pub async fn delete(pool: &SqlitePool, id: &str) -> Result<(), DbError> {
    let mut conn = crate::turn(pool).await?;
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
    let used: Option<(String, bool)> = sqlx::query_as(
        "SELECT name, route IS NOT NULL FROM collections WHERE template_page_id = ?",
    )
    .bind(id)
    .fetch_optional(&mut *conn)
    .await?;
    if let Some((name, true)) = used {
        return Err(DbError::Refused {
            field: "template",
            message: format!(
                "The items of \"{name}\" are shown with this. Choose another template there first."
            ),
        });
    }
    parts::check_unused(conn, id).await?;
    sqlx::query("UPDATE collections SET template_page_id = NULL WHERE template_page_id = ?")
        .bind(id)
        .execute(&mut *conn)
        .await?;
    crate::published::keep_address_in(conn, &Target::page(id)).await?;
    crate::webhooks::call_off_all_in(conn, &Target::page(id)).await?;
    crate::pending::unpublished_in(conn, &Target::page(id)).await?;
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
    let cancelled = crate::schedules::cancel_in(conn, &Target::page(id)).await?;
    Ok((page, cancelled))
}

pub async fn restore(pool: &SqlitePool, id: &str) -> Result<Page, DbError> {
    let mut conn = crate::turn(pool).await?;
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
         WHERE id = ? AND published_at IS NOT NULL AND deleted_at IS NULL
           AND page_kind = 'page'",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?)
}

/// Id, title and slug of the published pages besides `id`: what can become the
/// front page in its place.
pub async fn other_live(
    pool: &SqlitePool,
    site_id: &str,
    id: &str,
) -> Result<Vec<(String, String, String)>, DbError> {
    Ok(sqlx::query_as(
        "SELECT id, published_title, published_slug FROM pages
         WHERE site_id = ? AND id <> ? AND published_at IS NOT NULL AND deleted_at IS NULL
           AND page_kind = 'page'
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
         WHERE site_id = ? AND published_at IS NOT NULL AND deleted_at IS NULL
           AND page_kind = 'page'",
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
         WHERE id = ? AND published_at IS NOT NULL AND deleted_at IS NULL
           AND page_kind = 'page'",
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
        let free = match earlier_path_in(conn, &site_id, holder).await? {
            Some(earlier) => earlier,
            None => addresses::free_path_in(conn, &site_id, "home").await?,
        };
        redirects::claim_in(conn, &site_id, &free).await?;
        readdress(conn, holder, &free, by).await?;
    }
    sqlx::query("UPDATE pages SET published_slug = '' WHERE id = ?")
        .bind(id)
        .execute(&mut *conn)
        .await?;
    readdress(conn, id, "", by).await?;
    if !live.is_empty() {
        redirects::add_in(conn, &site_id, &live, &Target::page(id)).await?;
    }
    redirects::claim_in(conn, &site_id, "").await?;
    Ok(())
}

/// The front page of a site, and whether visitors get it.
pub async fn front_in(
    conn: &mut SqliteConnection,
    site_id: &str,
) -> Result<Option<(String, bool)>, DbError> {
    Ok(sqlx::query_as(
        "SELECT id, published_slug IS '' AS live FROM pages
         WHERE site_id = ? AND page_kind = 'page' AND deleted_at IS NULL
           AND (slug = '' OR published_slug = '')
         ORDER BY live DESC LIMIT 1",
    )
    .bind(site_id)
    .fetch_optional(conn)
    .await?)
}

/// Give a page the front of its site back, after the one that took it with
/// [`make_home_in`] is gone. False when the page or the place is not there.
pub async fn return_home_in(
    conn: &mut SqliteConnection,
    id: &str,
    by: &Author<'_>,
) -> Result<bool, DbError> {
    let Some(page) = get_in(conn, id).await? else {
        return Ok(false);
    };
    if front_in(conn, &page.site_id).await?.is_some() {
        return Ok(false);
    }
    sqlx::query("UPDATE pages SET published_slug = '' WHERE id = ? AND published_at IS NOT NULL")
        .bind(id)
        .execute(&mut *conn)
        .await?;
    readdress(conn, id, "", by).await?;
    redirects::claim_in(conn, &page.site_id, "").await?;
    Ok(true)
}

/// Give a page that is, or becomes, the front page the address `slug`, and
/// sign the draft revision this makes.
async fn readdress(
    conn: &mut SqliteConnection,
    id: &str,
    slug: &str,
    by: &Author<'_>,
) -> Result<(), DbError> {
    let from = revisions::current_in(conn, &Target::page(id)).await;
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
async fn earlier_path_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    id: &str,
) -> Result<Option<String>, DbError> {
    let page = Target::page(id);
    for old in redirects::sources_of(conn, &page).await? {
        let plain = validate_path(&old, false).is_ok();
        if plain
            && addresses::in_the_way(conn, site_id, &old, Some(&page))
                .await?
                .is_none()
        {
            return Ok(Some(old));
        }
    }
    Ok(None)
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
    use gesso_core::reach::Place;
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
        assert!(matches!(err, DbError::Address(_)));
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
            .map(|h| format!("{} > {}", h.source, h.to.as_deref().unwrap_or("?")))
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

    #[tokio::test]
    async fn a_page_is_found_by_its_words_or_at_its_address() {
        let pool = test_pool().await;
        let site = seed_site(&pool).await;
        let mut ids = std::collections::HashMap::new();
        for (slug, title) in [
            ("", "Home"),
            ("a-team", "Our team and what is about it"),
            ("about", "About us"),
            ("about-boats", "ABOUT US "),
            ("cafe", "Café-Élan"),
            ("city", "Санкт-Петербург"),
            ("east", "Süd-Östliche Gegend"),
            ("istanbul", "İstanbul"),
            ("mueller", "Müller"),
            ("mueller-2", "MÜLLER"),
            ("network", "ВКонтакте"),
            ("sale", "100 chairs"),
            ("sale-now", "100% wool"),
            ("snake", "One_two"),
            ("text", "Text: über"),
            ("trash", "About the trash"),
            ("ueber", "Über uns und mehr"),
        ] {
            let mut page = sample_page(site.id.clone(), slug, sample_tree());
            page.title = title.into();
            ids.insert(slug, create(&pool, page).await.unwrap().id);
        }
        sqlx::query("UPDATE pages SET deleted_at = 1 WHERE slug = 'trash'")
            .execute(&pool)
            .await
            .unwrap();
        // Another part of the site is seen as visitors see it.
        sqlx::query(
            "UPDATE pages SET published_at = 1, published_slug = 'old', published_title = 'Old name',
                 published_tree_json = tree_json, published_seo_json = seo_json
             WHERE slug = 'about-boats'",
        )
        .execute(&pool)
        .await
        .unwrap();
        let all = Reach::Everywhere;
        let part = Reach::only(vec![Place::Page {
            id: ids["ueber"].clone(),
        }]);
        let mut conn = pool.acquire().await.unwrap();
        for (reach, text, limit, wanted, more) in [
            (
                &all,
                "about",
                50,
                &["about", "about-boats", "a-team"][..],
                false,
            ),
            (&all, "about", 3, &["about", "about-boats", "a-team"], false),
            (&all, "about", 1, &["about"], true),
            (&all, " US  about ", 50, &["about", "about-boats"], false),
            (&all, "/about", 50, &["about", "about-boats"], false),
            (&all, "home /", 50, &[""], false),
            (&all, "100%", 50, &["sale-now"], false),
            (&all, "one_two", 50, &["snake"], false),
            (&all, "one two", 50, &["snake"], false),
            (&all, "one-two", 50, &[], false),
            (&all, "café-Élan", 50, &["cafe"], false),
            (&all, "CAFÉ-élan", 50, &["cafe"], false),
            (&all, "Санкт-Петербург", 50, &["city"], false),
            (&all, "вконтакте", 50, &["network"], false),
            (&all, "Süd-Östliche", 50, &["east"], false),
            (&all, "İstanbul", 50, &["istanbul"], false),
            (&all, "über", 50, &["ueber", "text"], false),
            (&part, "o", 50, &["old"], false),
            (&part, "uns", 50, &["ueber"], false),
            (&part, "about", 50, &[], false),
        ] {
            let found = find_in(&mut conn, &site.id, text, limit, reach).await;
            let (pages, rest) = found.unwrap();
            let slugs: Vec<_> = pages.into_iter().map(|p| p.slug).collect();
            assert_eq!(
                (&slugs[..], rest),
                (
                    &wanted.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>()[..],
                    more
                ),
                "{text}"
            );
        }
        assert!(find_in(&mut conn, &site.id, &"a".repeat(300), 50, &all)
            .await
            .is_err());
        for (reach, slug, wanted) in [
            (&all, "", &[""][..]),
            (&all, "about", &["about", "about-boats"]),
            (&all, "about-boats", &["about-boats", "about"]),
            (&all, "mueller-2", &["mueller-2", "mueller"]),
            (&all, "trash", &[]),
            (&all, "about/", &[]),
            (&part, "old", &["old"]),
            (&part, "about", &[]),
        ] {
            let found = at_in(&mut conn, &site.id, slug, reach).await.unwrap();
            let slugs: Vec<_> = found.into_iter().map(|p| p.slug).collect();
            assert_eq!(slugs, wanted, "at {slug}");
        }
    }
}
