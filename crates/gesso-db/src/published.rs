//! Published content: the only reads the public API and `gesso publish` use.
//!
//! Every query here is scoped to rows with a published snapshot
//! (`published_at IS NOT NULL`) and reads only the snapshot. Drafts never leave
//! this module. Item templates are not pages: only [`template_rows`] has them.
//!
//! Item listing with filters is the one dynamic query. Its SQL text is built
//! only from static fragments chosen by enums; every caller value, including
//! the JSON path of the filtered field, is a bound parameter. Field keys are
//! validated again here as defence in depth.

use crate::addresses::{self, Look};
use crate::changes::SaveError;
use crate::revisions::{self, Clash};
use crate::targets::Doc;
use crate::{
    approvals, begin_immediate, collections, items, map_db_err, now_ms, parse_object, redirects,
    schedules, DbError,
};
use gesso_core::content::address::Source;
use gesso_core::content::{
    validate_field_key, validate_slug, Collection, Item, Shape, Target, TargetKind, ValidationError,
};
use serde_json::{Map, Value};
use sqlx::{QueryBuilder, Sqlite, SqliteConnection, SqlitePool};

/// Hard cap on one page of public results.
pub const MAX_PAGE_SIZE: i64 = 100;
/// Most filters one list query may carry.
pub const MAX_FILTERS: usize = 8;
/// Most bytes in one filter value.
pub const MAX_FILTER_VALUE_LEN: usize = 256;

/// A page's published snapshot.
#[derive(Debug, Clone, PartialEq)]
pub struct PublishedPage {
    pub id: String,
    pub site_id: String,
    pub slug: String,
    pub title: String,
    /// Layout tree as stored (a JSON object). Kept raw so editor props
    /// (`props`, `content`) and core fields (`text`, `binding`) both reach
    /// the renderer.
    pub tree: Value,
    pub seo: Map<String, Value>,
    pub published_at: i64,
}

/// Listing row without the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublishedPageSummary {
    pub slug: String,
    pub title: String,
    pub published_at: i64,
}

/// The live version of an item.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PublishedItem {
    pub id: String,
    pub slug: String,
    pub data: Map<String, Value>,
    pub seo: Map<String, Value>,
    /// When this version went live.
    pub updated_at: i64,
    /// When the item first went live.
    pub published_at: i64,
    /// Order by hand, lowest first.
    pub position: i64,
    /// Name of the person who made the item.
    pub author: Option<String>,
}

/// A published page as stored. Publishing compares this text to find the pages
/// that changed, and parses only those.
#[derive(Debug, Clone)]
pub struct PublishedRow {
    pub id: String,
    pub site_id: String,
    pub slug: String,
    pub title: String,
    pub tree_json: String,
    pub seo_json: String,
    pub published_at: i64,
}

impl PublishedRow {
    pub fn parse(&self) -> Result<PublishedPage, DbError> {
        to_published(self.clone())
    }
}

fn to_published(row: PublishedRow) -> Result<PublishedPage, DbError> {
    Ok(PublishedPage {
        id: row.id,
        site_id: row.site_id,
        slug: row.slug,
        title: row.title,
        tree: match serde_json::from_str(&row.tree_json)? {
            tree @ Value::Object(_) => tree,
            _ => return Err(DbError::NotAnObject("published_tree_json")),
        },
        seo: parse_object(&row.seo_json, "published_seo_json")?,
        published_at: row.published_at,
    })
}

/// Publish a page and end its schedule.
pub async fn publish_page(pool: &SqlitePool, page_id: &str) -> Result<PublishedPage, DbError> {
    let mut tx = begin_immediate(pool).await?;
    let page = publish_page_in(&mut tx, page_id, Approval::Required).await?;
    schedules::cancel_in(&mut tx, &Target::page(page_id)).await?;
    tx.commit().await?;
    Ok(page)
}

/// Publish an item and end its schedule.
pub async fn publish_item(pool: &SqlitePool, item_id: &str) -> Result<Item, DbError> {
    let mut tx = begin_immediate(pool).await?;
    let item = publish_item_in(&mut tx, item_id, Approval::Required).await?;
    schedules::cancel_in(&mut tx, &Target::item(item_id)).await?;
    tx.commit().await?;
    Ok(item)
}

/// Refuse to go on unless the draft is still at `seen`: nothing goes live that
/// the person who pressed Publish has not had on screen.
pub async fn check_seen(
    conn: &mut SqliteConnection,
    target: &Target,
    seen: i64,
) -> Result<(), SaveError> {
    let head = revisions::head_in(conn, target).await?;
    if head.revision == seen {
        return Ok(());
    }
    Err(SaveError::Clash(Clash {
        overlaps: Vec::new(),
        by: head.name,
        by_user: head.user,
    }))
}

/// Whether a publish has to satisfy the approval rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Approval {
    Required,
    /// An owner skipped the rules. The caller records who and why.
    Bypassed,
}

/// Make the current draft the live version, without touching schedules.
pub async fn publish_in(
    conn: &mut SqliteConnection,
    target: &Target,
    approval: Approval,
) -> Result<(), DbError> {
    match target.kind {
        TargetKind::Page => publish_page_in(conn, &target.id, approval).await.map(drop),
        TargetKind::Item => publish_item_in(conn, &target.id, approval).await.map(drop),
    }
}

/// Copy slug, title, tree and seo of the draft in one `UPDATE`. Fails with
/// [`DbError::Address`] if something live already answers at one of its
/// addresses.
pub async fn publish_page_in(
    conn: &mut SqliteConnection,
    page_id: &str,
    approval: Approval,
) -> Result<PublishedPage, DbError> {
    let target = Target::page(page_id);
    if approval == Approval::Required {
        approvals::check(conn, &target).await?;
    }
    let (site_id, slug, seo, was, kind): (String, String, String, Option<String>, String) =
        sqlx::query_as(
            "SELECT site_id, slug, seo_json, published_slug, page_kind FROM pages
             WHERE id = ? AND deleted_at IS NULL",
        )
        .bind(page_id)
        .fetch_optional(&mut *conn)
        .await?
        .ok_or(DbError::NotFound)?;
    let is_page = kind == "page";
    if is_page {
        // Checked again here: what was free when the draft was written may
        // have gone live since.
        page_ready(
            conn,
            &target,
            &site_id,
            &slug,
            &parse_object(&seo, "seo_json")?,
        )
        .await?;
    }
    let now = now_ms();
    let row = sqlx::query_as!(
        PublishedRow,
        r#"
        UPDATE pages
        SET published_slug = slug, published_title = title,
            published_tree_json = tree_json, published_seo_json = seo_json,
            published_at = ?
        WHERE id = ? AND deleted_at IS NULL
        RETURNING id AS "id!", site_id AS "site_id!", published_slug AS "slug!",
                  published_title AS "title!", published_tree_json AS "tree_json!",
                  published_seo_json AS "seo_json!", published_at AS "published_at!"
        "#,
        now,
        page_id
    )
    .fetch_optional(&mut *conn)
    .await?;
    let page = to_published(row.ok_or(DbError::NotFound)?)?;
    if is_page {
        if let Some(from) = was.filter(|from| *from != page.slug) {
            redirects::add_in(conn, &site_id, &from, &target).await?;
        }
        redirects::claim_in(conn, &site_id, &page.slug).await?;
    }
    approvals::settle(conn, &target).await?;
    Ok(page)
}

/// Whether everything this page asks for is free on the live site.
async fn page_ready(
    conn: &mut SqliteConnection,
    target: &Target,
    site_id: &str,
    slug: &str,
    seo: &Map<String, Value>,
) -> Result<(), DbError> {
    let way = addresses::look(conn, site_id, slug, Some(target), Look::Live).await?;
    addresses::free(way)?;
    let mut seen = vec![slug.to_owned()];
    let old = seo.get("gesso_redirects").and_then(Value::as_array);
    for alias in old.into_iter().flatten() {
        let Some(Ok(source)) = alias.as_str().map(Source::parse) else {
            continue;
        };
        if seen.contains(&source.text()) {
            return Err(DbError::Conflict);
        }
        let way = addresses::look_source(conn, site_id, &source, target, Look::Live).await?;
        addresses::free(way)?;
        seen.push(source.text());
    }
    Ok(())
}

/// Whether an item meets every rule of its collection and its address is free.
async fn item_ready(
    conn: &mut SqliteConnection,
    collection: &Collection,
    item: &Item,
) -> Result<(), DbError> {
    let problems = items::problems_in(conn, item).await?;
    if !problems.is_empty() {
        return Err(DbError::Validation(ValidationError::Item(problems)));
    }
    let Some(path) = collection.path_of(&item.slug) else {
        return Ok(());
    };
    let own = Target::item(&item.id);
    let way = addresses::look(conn, &collection.site_id, &path, Some(&own), Look::Live).await?;
    addresses::free(way)
}

/// What would stop this draft from going live now, as the error publishing it
/// would give.
pub async fn check_ready(conn: &mut SqliteConnection, doc: &Doc) -> Result<(), DbError> {
    match doc {
        Doc::Page(page) if page.is_template() => Ok(()),
        Doc::Page(page) => {
            page_ready(conn, &doc.target(), &page.site_id, &page.slug, &page.seo).await
        }
        Doc::Item { item, .. } => {
            let collection = collections::get_in(conn, &item.collection_id)
                .await?
                .ok_or(DbError::NotFound)?;
            item_ready(conn, &collection, item).await
        }
    }
}

/// Make the draft of an item its live version. Fails with
/// [`ValidationError::Item`] and every problem at once when it breaks a rule
/// of its collection.
pub async fn publish_item_in(
    conn: &mut SqliteConnection,
    item_id: &str,
    approval: Approval,
) -> Result<Item, DbError> {
    let target = Target::item(item_id);
    if approval == Approval::Required {
        approvals::check(conn, &target).await?;
    }
    let item = items::get_in(conn, item_id)
        .await?
        .ok_or(DbError::NotFound)?;
    let now = now_ms();
    put_item_live(conn, &item, now, now).await?;
    approvals::settle(conn, &target).await?;
    items::get_in(conn, item_id).await?.ok_or(DbError::NotFound)
}

/// [`publish_item_in`] for content that was public somewhere else before: it
/// keeps when that began, and when it was last changed there.
pub async fn publish_item_since(
    conn: &mut SqliteConnection,
    item_id: &str,
    first: i64,
    changed: i64,
) -> Result<(), DbError> {
    let target = Target::item(item_id);
    approvals::check(conn, &target).await?;
    let item = items::get_in(conn, item_id)
        .await?
        .ok_or(DbError::NotFound)?;
    put_item_live(conn, &item, changed.max(first), first).await?;
    approvals::settle(conn, &target).await
}

/// Check the stored draft of `item` and take it live. `first` counts only when
/// it was never live before.
pub(crate) async fn put_item_live(
    conn: &mut SqliteConnection,
    item: &Item,
    at: i64,
    first: i64,
) -> Result<(), DbError> {
    let target = Target::item(&item.id);
    let collection = collections::get_in(conn, &item.collection_id)
        .await?
        .ok_or(DbError::NotFound)?;
    item_ready(conn, &collection, item).await?;
    sqlx::query(
        "UPDATE items SET published_slug = slug, published_data_json = data_json,
             published_seo_json = seo_json, published_at = ?1,
             first_published_at = coalesce(first_published_at, ?2)
         WHERE id = ?3 AND deleted_at IS NULL",
    )
    .bind(at)
    .bind(first)
    .bind(&item.id)
    .execute(&mut *conn)
    .await?;
    let old = item.live.as_ref().filter(|live| live.slug != item.slug);
    if let Some(from) = old.and_then(|live| collection.path_of(&live.slug)) {
        redirects::add_in(conn, &collection.site_id, &from, &target).await?;
    }
    if let Some(path) = collection.path_of(&item.slug) {
        redirects::claim_in(conn, &collection.site_id, &path).await?;
    }
    Ok(())
}

/// Remove the published snapshot. The draft is untouched.
pub async fn unpublish_page(pool: &SqlitePool, page_id: &str) -> Result<(), DbError> {
    let mut tx = begin_immediate(pool).await?;
    unpublish_in(&mut tx, &Target::page(page_id)).await?;
    tx.commit().await?;
    Ok(())
}

/// Take a page or an item off the site. Returns the schedule this cancelled,
/// so that the person who set it can be told.
pub async fn unpublish_in(
    conn: &mut SqliteConnection,
    target: &Target,
) -> Result<Option<schedules::Cancelled>, DbError> {
    let done = sqlx::query(match target.kind {
        TargetKind::Page => {
            "UPDATE pages
             SET published_slug = NULL, published_title = NULL, published_tree_json = NULL,
                 published_seo_json = NULL, published_at = NULL
             WHERE id = ?"
        }
        TargetKind::Item => {
            "UPDATE items
             SET published_slug = NULL, published_data_json = NULL, published_seo_json = NULL,
                 published_at = NULL
             WHERE id = ?"
        }
    })
    .bind(&target.id)
    .execute(&mut *conn)
    .await?;
    if done.rows_affected() == 0 {
        return Err(DbError::NotFound);
    }
    schedules::cancel_in(conn, target).await
}

/// When this page was published, or `None` if it is missing or still a draft.
pub async fn page_published_at(pool: &SqlitePool, page_id: &str) -> Result<Option<i64>, DbError> {
    let row = sqlx::query!(
        r#"SELECT published_at FROM pages WHERE id = ? AND deleted_at IS NULL"#,
        page_id
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.and_then(|r| r.published_at))
}

/// Live published slug for this page, if it has a snapshot.
pub async fn page_published_slug(
    pool: &SqlitePool,
    page_id: &str,
) -> Result<Option<String>, DbError> {
    let row = sqlx::query!(
        r#"SELECT published_slug FROM pages WHERE id = ? AND deleted_at IS NULL"#,
        page_id
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.and_then(|r| r.published_slug))
}

/// Whether any page of any site is published.
pub async fn any(pool: &SqlitePool) -> Result<bool, DbError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT EXISTS(SELECT 1 FROM pages WHERE published_at IS NOT NULL
               AND deleted_at IS NULL AND page_kind = 'page') AS "any!: bool""#
    )
    .fetch_one(pool)
    .await?)
}

/// Every published page of a site, ordered by slug, for `gesso publish`.
pub async fn list_rows(pool: &SqlitePool, site_id: &str) -> Result<Vec<PublishedRow>, DbError> {
    Ok(sqlx::query_as!(
        PublishedRow,
        r#"
        SELECT id AS "id!", site_id AS "site_id!", published_slug AS "slug!",
               published_title AS "title!", published_tree_json AS "tree_json!",
               published_seo_json AS "seo_json!", published_at AS "published_at!"
        FROM pages
        WHERE site_id = ? AND page_kind = 'page' AND published_at IS NOT NULL
          AND deleted_at IS NULL
        ORDER BY published_slug ASC, id ASC
        "#,
        site_id
    )
    .fetch_all(pool)
    .await?)
}

/// One published page by its published slug (`""` is the home page).
pub async fn page_by_slug(
    pool: &SqlitePool,
    site_id: &str,
    slug: &str,
) -> Result<Option<PublishedPage>, DbError> {
    let row = sqlx::query_as!(
        PublishedRow,
        r#"
        SELECT id AS "id!", site_id AS "site_id!", published_slug AS "slug!",
               published_title AS "title!", published_tree_json AS "tree_json!",
               published_seo_json AS "seo_json!", published_at AS "published_at!"
        FROM pages
        WHERE site_id = ? AND published_slug = ? AND page_kind = 'page' AND published_at IS NOT NULL
          AND deleted_at IS NULL
        "#,
        site_id,
        slug
    )
    .fetch_optional(pool)
    .await?;
    row.map(to_published).transpose()
}

/// The published version of one page, whatever its address is.
pub async fn page_in(
    conn: &mut SqliteConnection,
    id: &str,
) -> Result<Option<PublishedPage>, DbError> {
    let row: Option<(String, String, String, String, String, i64)> = sqlx::query_as(
        "SELECT site_id, published_slug, published_title, published_tree_json, published_seo_json, published_at
         FROM pages WHERE id = ? AND published_at IS NOT NULL AND deleted_at IS NULL",
    )
    .bind(id)
    .fetch_optional(conn)
    .await?;
    row.map(
        |(site_id, slug, title, tree_json, seo_json, published_at)| {
            to_published(PublishedRow {
                id: id.to_owned(),
                site_id,
                slug,
                title,
                tree_json,
                seo_json,
                published_at,
            })
        },
    )
    .transpose()
}

/// Published pages after `after_slug`, ordered by slug. `limit` is capped at
/// [`MAX_PAGE_SIZE`]; ask for one more than you show to detect a next page.
pub async fn list_page_summaries(
    pool: &SqlitePool,
    site_id: &str,
    after_slug: Option<&str>,
    limit: i64,
) -> Result<Vec<PublishedPageSummary>, DbError> {
    let limit = limit.clamp(1, MAX_PAGE_SIZE + 1);
    // Separate queries keep `published_slug > ?` sargable, so a cursor seeks
    // the index instead of reading every earlier page. The home page's slug is
    // "", so the first page cannot use a "" cursor.
    let rows = match after_slug {
        Some(after_slug) => {
            sqlx::query_as!(
                PublishedPageSummary,
                r#"
                SELECT published_slug AS "slug!", published_title AS "title!",
                       published_at AS "published_at!"
                FROM pages
                WHERE site_id = ? AND page_kind = 'page' AND published_at IS NOT NULL
          AND deleted_at IS NULL AND published_slug > ?
                ORDER BY published_slug ASC
                LIMIT ?
                "#,
                site_id,
                after_slug,
                limit
            )
            .fetch_all(pool)
            .await?
        }
        None => {
            sqlx::query_as!(
                PublishedPageSummary,
                r#"
                SELECT published_slug AS "slug!", published_title AS "title!",
                       published_at AS "published_at!"
                FROM pages
                WHERE site_id = ? AND page_kind = 'page' AND published_at IS NOT NULL
          AND deleted_at IS NULL
                ORDER BY published_slug ASC
                LIMIT ?
                "#,
                site_id,
                limit
            )
            .fetch_all(pool)
            .await?
        }
    };
    Ok(rows)
}

/// The published template of every collection that has one, with the id of the
/// collection.
pub async fn template_rows(
    pool: &SqlitePool,
    site_id: &str,
) -> Result<Vec<(String, PublishedRow)>, DbError> {
    let rows: Vec<TemplateRow> = sqlx::query_as(
        "SELECT c.id AS collection, p.id, p.site_id, p.published_slug, p.published_title,
                p.published_tree_json, p.published_seo_json, p.published_at
         FROM collections c JOIN pages p ON p.id = c.template_page_id
         WHERE c.site_id = ? AND p.published_at IS NOT NULL AND p.deleted_at IS NULL
         ORDER BY c.id",
    )
    .bind(site_id)
    .fetch_all(pool)
    .await?;
    let each = rows.into_iter().map(|r| {
        let row = PublishedRow {
            id: r.id,
            site_id: r.site_id,
            slug: r.published_slug,
            title: r.published_title,
            tree_json: r.published_tree_json,
            seo_json: r.published_seo_json,
            published_at: r.published_at,
        };
        (r.collection, row)
    });
    Ok(each.collect())
}

#[derive(sqlx::FromRow)]
struct TemplateRow {
    collection: String,
    id: String,
    site_id: String,
    published_slug: String,
    published_title: String,
    published_tree_json: String,
    published_seo_json: String,
    published_at: i64,
}

/// Collections of a site with their fields, ordered by collection slug and
/// field position.
pub async fn site_schema(pool: &SqlitePool, site_id: &str) -> Result<Vec<Shape>, DbError> {
    let mut conn = pool.acquire().await?;
    let mut shapes: Vec<Shape> = collections::list_in(&mut conn, site_id)
        .await?
        .into_iter()
        .map(|collection| Shape {
            collection,
            fields: Vec::new(),
        })
        .collect();
    shapes.sort_by(|a, b| a.collection.slug.cmp(&b.collection.slug));
    for field in collections::list_site_fields_in(&mut conn, site_id).await? {
        let of = |s: &&mut Shape| s.collection.id == field.collection_id;
        if let Some(shape) = shapes.iter_mut().find(of) {
            shape.fields.push(field);
        }
    }
    Ok(shapes)
}

/// [`site_schema`] without the collections whose settings keep them out of the
/// public API.
pub async fn public_schema(pool: &SqlitePool, site_id: &str) -> Result<Vec<Shape>, DbError> {
    let mut shapes = site_schema(pool, site_id).await?;
    shapes.retain(|shape| shape.collection.settings.public_api);
    Ok(shapes)
}

macro_rules! live_items {
    ($rest:literal) => {
        concat!(
            "SELECT i.id, i.published_slug, i.published_data_json, i.published_seo_json,
                    i.published_at, i.first_published_at, i.position,
                    coalesce(u.display_name, u.name) AS author
             FROM items i LEFT JOIN users u ON u.id = i.created_by
             WHERE i.published_at IS NOT NULL AND i.collection_id = ",
            $rest
        )
    };
}

#[derive(sqlx::FromRow)]
struct LiveRow {
    id: String,
    published_slug: String,
    published_data_json: String,
    published_seo_json: String,
    published_at: i64,
    first_published_at: i64,
    position: i64,
    author: Option<String>,
}

fn to_live(row: LiveRow) -> Result<PublishedItem, DbError> {
    Ok(PublishedItem {
        id: row.id,
        slug: row.published_slug,
        data: parse_object(&row.published_data_json, "published_data_json")?,
        seo: parse_object(&row.published_seo_json, "published_seo_json")?,
        updated_at: row.published_at,
        published_at: row.first_published_at,
        position: row.position,
        author: row.author,
    })
}

/// All published items of one collection, ordered by slug. Used to expand
/// collection-list nodes at publish time (one query per referenced
/// collection, never per item).
pub async fn all_items(
    conn: &mut SqliteConnection,
    collection_id: &str,
) -> Result<Vec<PublishedItem>, DbError> {
    let rows: Vec<LiveRow> = sqlx::query_as(live_items!("? ORDER BY i.published_slug"))
        .bind(collection_id)
        .fetch_all(conn)
        .await?;
    rows.into_iter().map(to_live).collect()
}

/// One published item by slug.
pub async fn item_by_slug(
    pool: &SqlitePool,
    collection_id: &str,
    slug: &str,
) -> Result<Option<PublishedItem>, DbError> {
    let row: Option<LiveRow> = sqlx::query_as(live_items!("? AND i.published_slug = ?"))
        .bind(collection_id)
        .bind(slug)
        .fetch_optional(pool)
        .await?;
    row.map(to_live).transpose()
}

/// Whether visitors can open pages of the items of this collection.
pub async fn has_item_pages(
    conn: &mut SqliteConnection,
    collection: &Collection,
) -> Result<bool, DbError> {
    if collection.route.is_none() {
        return Ok(false);
    }
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM pages WHERE id = ? AND published_at IS NOT NULL)",
    )
    .bind(&collection.template_page_id)
    .fetch_one(conn)
    .await?)
}

/// Comparison in an item filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterOp {
    Eq,
    Ne,
    Lt,
    Lte,
    Gt,
    Gte,
    /// Case-insensitive substring (text fields only).
    Contains,
}

impl FilterOp {
    /// Static SQL for `<lhs> OP ?`. Never built from input.
    fn sql(self) -> &'static str {
        match self {
            Self::Eq => " = ",
            Self::Ne => " IS NOT ",
            Self::Lt => " < ",
            Self::Lte => " <= ",
            Self::Gt => " > ",
            Self::Gte => " >= ",
            Self::Contains => "",
        }
    }
}

/// A typed filter operand.
#[derive(Debug, Clone, PartialEq)]
pub enum FilterValue {
    Text(String),
    Number(f64),
    Bool(bool),
}

/// `data[field] OP value`. Callers check `field` against the collection schema.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemFilter {
    pub field: String,
    pub op: FilterOp,
    pub value: FilterValue,
}

/// Sort orders. Keyset pagination uses the same columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ItemSort {
    #[default]
    SlugAsc,
    SlugDesc,
    UpdatedAsc,
    UpdatedDesc,
}

/// Position after which a page starts: the last row of the previous page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemCursor {
    pub slug: String,
    pub updated_at: i64,
}

/// One page of published items.
#[derive(Debug, Clone, Default)]
pub struct ItemQuery {
    pub filters: Vec<ItemFilter>,
    pub sort: ItemSort,
    pub after: Option<ItemCursor>,
    /// Rows to fetch, clamped to `1..=MAX_PAGE_SIZE + 1` (the extra row tells
    /// the caller whether there is a next page).
    pub limit: i64,
}

/// Published items of one collection matching `query`.
pub async fn list_items(
    pool: &SqlitePool,
    collection_id: &str,
    query: &ItemQuery,
) -> Result<Vec<PublishedItem>, DbError> {
    let mut qb = build_list_query(collection_id, query)?;
    let rows: Vec<LiveRow> = qb
        .build_query_as()
        .fetch_all(pool)
        .await
        .map_err(map_db_err)?;
    rows.into_iter().map(to_live).collect()
}

fn build_list_query(
    collection_id: &str,
    query: &ItemQuery,
) -> Result<QueryBuilder<Sqlite>, DbError> {
    if query.filters.len() > MAX_FILTERS {
        return Err(DbError::Validation(ValidationError::TooLong("filters")));
    }
    let mut qb = QueryBuilder::<Sqlite>::new(live_items!(""));
    qb.push_bind(collection_id);
    for f in &query.filters {
        validate_field_key(&f.field)?;
        if let FilterValue::Text(s) = &f.value {
            if s.len() > MAX_FILTER_VALUE_LEN {
                return Err(DbError::Validation(ValidationError::TooLong("filter")));
            }
        }
        // Path is bound, not interpolated: `$."key"`.
        let path = format!("$.\"{}\"", f.field);
        qb.push(" AND ");
        if f.op == FilterOp::Contains {
            let FilterValue::Text(needle) = &f.value else {
                return Err(DbError::Validation(ValidationError::ItemData(
                    "contains needs text",
                )));
            };
            qb.push("instr(lower(json_extract(i.published_data_json, ");
            qb.push_bind(path);
            qb.push(")), lower(");
            qb.push_bind(needle.as_str());
            qb.push(")) > 0");
            continue;
        }
        qb.push("json_extract(i.published_data_json, ");
        qb.push_bind(path);
        qb.push(")");
        qb.push(f.op.sql());
        match &f.value {
            FilterValue::Text(s) => qb.push_bind(s.as_str()),
            FilterValue::Number(n) => qb.push_bind(*n),
            // JSON true/false extract as 1/0.
            FilterValue::Bool(b) => qb.push_bind(i64::from(*b)),
        };
    }
    if let Some(after) = &query.after {
        validate_slug(&after.slug, false)?;
        match query.sort {
            ItemSort::SlugAsc => {
                qb.push(" AND i.published_slug > ")
                    .push_bind(after.slug.as_str());
            }
            ItemSort::SlugDesc => {
                qb.push(" AND i.published_slug < ")
                    .push_bind(after.slug.as_str());
            }
            ItemSort::UpdatedAsc => {
                qb.push(" AND (i.published_at > ")
                    .push_bind(after.updated_at)
                    .push(" OR (i.published_at = ")
                    .push_bind(after.updated_at)
                    .push(" AND i.published_slug > ")
                    .push_bind(after.slug.as_str())
                    .push("))");
            }
            ItemSort::UpdatedDesc => {
                qb.push(" AND (i.published_at < ")
                    .push_bind(after.updated_at)
                    .push(" OR (i.published_at = ")
                    .push_bind(after.updated_at)
                    .push(" AND i.published_slug < ")
                    .push_bind(after.slug.as_str())
                    .push("))");
            }
        }
    }
    qb.push(match query.sort {
        ItemSort::SlugAsc => " ORDER BY i.published_slug ASC",
        ItemSort::SlugDesc => " ORDER BY i.published_slug DESC",
        ItemSort::UpdatedAsc => " ORDER BY i.published_at ASC, i.published_slug ASC",
        ItemSort::UpdatedDesc => " ORDER BY i.published_at DESC, i.published_slug DESC",
    });
    qb.push(" LIMIT ")
        .push_bind(query.limit.clamp(1, MAX_PAGE_SIZE + 1));
    Ok(qb)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collections::{self, create_field};
    use crate::pages::{self, sample_tree};
    use crate::{items, sites, test_pool};
    use gesso_core::content::{new_id, Field, FieldType, ItemStatus, Page, Site};
    use serde_json::json;
    use sqlx::Row;

    async fn seed(pool: &SqlitePool) -> (Site, Collection) {
        let site = sites::create(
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
        .unwrap();
        let c = collections::create(
            pool,
            Collection {
                id: new_id(),
                site_id: site.id.clone(),
                name: "Posts".into(),
                slug: "posts".into(),
                ..Collection::default()
            },
        )
        .await
        .unwrap();
        for (i, (key, ty)) in [
            ("title", FieldType::Text),
            ("rank", FieldType::Number),
            ("live", FieldType::Bool),
        ]
        .into_iter()
        .enumerate()
        {
            create_field(
                pool,
                Field {
                    id: new_id(),
                    collection_id: c.id.clone(),
                    name: key.into(),
                    key: key.into(),
                    field_type: ty,
                    required: false,
                    position: i as i64,
                    ..Field::default()
                },
            )
            .await
            .unwrap();
        }
        (site, c)
    }

    async fn item(pool: &SqlitePool, c: &Collection, slug: &str, rank: i64, status: ItemStatus) {
        let mut data = Map::new();
        data.insert("title".into(), json!(format!("Post {slug}")));
        data.insert("rank".into(), json!(rank));
        data.insert("live".into(), json!(rank % 2 == 0));
        items::create(
            pool,
            Item {
                id: new_id(),
                collection_id: c.id.clone(),
                slug: slug.into(),
                data,
                status,
                updated_at: 0,
                ..Item::default()
            },
        )
        .await
        .unwrap();
    }

    fn slugs(items: &[PublishedItem]) -> Vec<&str> {
        items.iter().map(|i| i.slug.as_str()).collect()
    }

    #[tokio::test]
    async fn drafts_are_never_listed() {
        let pool = test_pool().await;
        let (_, c) = seed(&pool).await;
        item(&pool, &c, "a", 1, ItemStatus::Published).await;
        item(&pool, &c, "b", 2, ItemStatus::Draft).await;
        item(&pool, &c, "c", 3, ItemStatus::Published).await;
        let q = ItemQuery {
            limit: 50,
            ..ItemQuery::default()
        };
        assert_eq!(
            slugs(&list_items(&pool, &c.id, &q).await.unwrap()),
            ["a", "c"]
        );
        let mut conn = pool.acquire().await.unwrap();
        assert_eq!(
            slugs(&all_items(&mut conn, &c.id).await.unwrap()),
            ["a", "c"]
        );
        drop(conn);
        assert!(item_by_slug(&pool, &c.id, "b").await.unwrap().is_none());
        // A cursor or filter that points straight at the draft still skips it.
        let q = ItemQuery {
            after: Some(ItemCursor {
                slug: "a".into(),
                updated_at: 0,
            }),
            filters: vec![ItemFilter {
                field: "rank".into(),
                op: FilterOp::Eq,
                value: FilterValue::Number(2.0),
            }],
            limit: 50,
            ..ItemQuery::default()
        };
        assert!(list_items(&pool, &c.id, &q).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn filters_sort_and_keyset_pages() {
        let pool = test_pool().await;
        let (_, c) = seed(&pool).await;
        for (i, s) in ["a", "b", "c", "d", "e"].iter().enumerate() {
            item(&pool, &c, s, i as i64, ItemStatus::Published).await;
        }
        let q = ItemQuery {
            filters: vec![ItemFilter {
                field: "rank".into(),
                op: FilterOp::Gte,
                value: FilterValue::Number(2.0),
            }],
            sort: ItemSort::SlugDesc,
            after: None,
            limit: 2,
        };
        let page = list_items(&pool, &c.id, &q).await.unwrap();
        assert_eq!(slugs(&page), ["e", "d"]);
        let q2 = ItemQuery {
            after: Some(ItemCursor {
                slug: "d".into(),
                updated_at: page[1].updated_at,
            }),
            ..q.clone()
        };
        assert_eq!(slugs(&list_items(&pool, &c.id, &q2).await.unwrap()), ["c"]);

        let q = ItemQuery {
            filters: vec![
                ItemFilter {
                    field: "title".into(),
                    op: FilterOp::Contains,
                    value: FilterValue::Text("POST B".into()),
                },
                ItemFilter {
                    field: "live".into(),
                    op: FilterOp::Eq,
                    value: FilterValue::Bool(false),
                },
            ],
            limit: 10,
            ..ItemQuery::default()
        };
        assert_eq!(slugs(&list_items(&pool, &c.id, &q).await.unwrap()), ["b"]);
    }

    #[tokio::test]
    async fn filter_values_and_keys_are_not_sql() {
        let pool = test_pool().await;
        let (_, c) = seed(&pool).await;
        item(&pool, &c, "a", 1, ItemStatus::Published).await;
        item(&pool, &c, "b", 2, ItemStatus::Draft).await;
        let q = ItemQuery {
            filters: vec![ItemFilter {
                field: "title".into(),
                op: FilterOp::Eq,
                value: FilterValue::Text("x' OR status = 'draft' --".into()),
            }],
            limit: 10,
            ..ItemQuery::default()
        };
        assert!(list_items(&pool, &c.id, &q).await.unwrap().is_empty());
        let q = ItemQuery {
            filters: vec![ItemFilter {
                field: "title\") OR 1=1 --".into(),
                op: FilterOp::Eq,
                value: FilterValue::Text("x".into()),
            }],
            limit: 10,
            ..ItemQuery::default()
        };
        assert!(matches!(
            list_items(&pool, &c.id, &q).await,
            Err(DbError::Validation(_))
        ));
        let q = ItemQuery {
            after: Some(ItemCursor {
                slug: "' OR 1=1".into(),
                updated_at: 0,
            }),
            limit: 10,
            ..ItemQuery::default()
        };
        assert!(list_items(&pool, &c.id, &q).await.is_err());
    }

    #[tokio::test]
    async fn what_was_public_elsewhere_keeps_its_dates() {
        let pool = test_pool().await;
        let (site, c) = seed(&pool).await;
        for slug in ["old", "undated", "waits"] {
            item(&pool, &c, slug, 1, ItemStatus::Draft).await;
        }
        let items = items::list(&pool, &c.id, None, None, 10).await.unwrap();
        let id = |slug: &str| items.iter().find(|i| i.slug == slug).unwrap().id.clone();
        let mut conn = pool.acquire().await.unwrap();
        publish_item_since(&mut conn, &id("old"), 1_000, 5_000)
            .await
            .unwrap();
        // Never changed before it was published.
        publish_item_since(&mut conn, &id("undated"), 1_000, 500)
            .await
            .unwrap();
        let live = all_items(&mut conn, &c.id).await.unwrap();
        let dates: Vec<(&str, i64, i64)> = live
            .iter()
            .map(|i| (i.slug.as_str(), i.published_at, i.updated_at))
            .collect();
        assert_eq!(dates, [("old", 1_000, 5_000), ("undated", 1_000, 1_000)]);
        sqlx::query(
            "INSERT INTO site_policies (site_id, require_approval, updated_at) VALUES (?, 1, 0)",
        )
        .bind(&site.id)
        .execute(&mut *conn)
        .await
        .unwrap();
        assert!(matches!(
            publish_item_since(&mut conn, &id("waits"), 1, 1).await,
            Err(DbError::ApprovalRequired)
        ));
    }

    #[tokio::test]
    async fn publishing_snapshots_the_draft() {
        let pool = test_pool().await;
        let (site, _) = seed(&pool).await;
        let page = pages::create(
            &pool,
            Page {
                id: new_id(),
                site_id: site.id.clone(),
                slug: "about".into(),
                title: "About".into(),
                tree: sample_tree(),
                seo: Map::new(),
                updated_at: 0,
            },
        )
        .await
        .unwrap();
        assert!(list_rows(&pool, &site.id).await.unwrap().is_empty());
        publish_page(&pool, &page.id).await.unwrap();

        let mut draft = page.clone();
        draft.title = "Secret draft title".into();
        draft.slug = "renamed".into();
        pages::update(&pool, &draft).await.unwrap();

        let live = page_by_slug(&pool, &site.id, "about")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(live.title, "About");
        assert!(page_by_slug(&pool, &site.id, "renamed")
            .await
            .unwrap()
            .is_none());
        let summaries = list_page_summaries(&pool, &site.id, None, 10)
            .await
            .unwrap();
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].title, "About");

        unpublish_page(&pool, &page.id).await.unwrap();
        assert!(list_rows(&pool, &site.id).await.unwrap().is_empty());
        assert!(matches!(
            unpublish_page(&pool, &new_id()).await,
            Err(DbError::NotFound)
        ));
    }

    #[tokio::test]
    async fn published_slugs_stay_unique() {
        let pool = test_pool().await;
        let (site, _) = seed(&pool).await;
        let mk = |slug: &str| Page {
            id: new_id(),
            site_id: site.id.clone(),
            slug: slug.into(),
            title: "T".into(),
            tree: sample_tree(),
            seo: Map::new(),
            updated_at: 0,
        };
        let a = pages::create(&pool, mk("about")).await.unwrap();
        publish_page(&pool, &a.id).await.unwrap();
        let mut moved = a.clone();
        moved.slug = "old".into();
        pages::update(&pool, &moved).await.unwrap();
        // The live page keeps its address until the rename is published.
        let err = pages::create(&pool, mk("about")).await.unwrap_err();
        assert_eq!(
            err.to_string(),
            "/about/ is already the address of the page \"T\"."
        );
        publish_page(&pool, &a.id).await.unwrap();
        pages::create(&pool, mk("about")).await.unwrap();
    }

    #[tokio::test]
    async fn every_sort_order_is_served_by_an_index() {
        let pool = test_pool().await;
        let (_, c) = seed(&pool).await;
        for (i, s) in ["a", "b", "c"].iter().enumerate() {
            item(&pool, &c, s, i as i64, ItemStatus::Published).await;
        }
        for sort in [
            ItemSort::SlugAsc,
            ItemSort::SlugDesc,
            ItemSort::UpdatedAsc,
            ItemSort::UpdatedDesc,
        ] {
            for after in [
                None,
                Some(ItemCursor {
                    slug: "b".into(),
                    updated_at: 5,
                }),
            ] {
                let q = ItemQuery {
                    sort,
                    after: after.clone(),
                    limit: 101,
                    ..ItemQuery::default()
                };
                let sql = build_list_query(&c.id, &q).unwrap().into_string();
                let explain = format!("EXPLAIN QUERY PLAN {sql}");
                // The builder's own SQL (static fragments only), prefixed.
                let mut query = sqlx::query(sqlx::AssertSqlSafe(explain)).bind(&c.id);
                if let Some(a) = &after {
                    if matches!(sort, ItemSort::UpdatedAsc | ItemSort::UpdatedDesc) {
                        query = query.bind(a.updated_at).bind(a.updated_at);
                    }
                    query = query.bind(&a.slug);
                }
                let rows = query.bind(101_i64).fetch_all(&pool).await.unwrap();
                let plan: Vec<String> = rows
                    .iter()
                    .map(|r| r.try_get::<String, _>("detail").unwrap())
                    .collect();
                let plan = plan.join(" | ");
                let want = match sort {
                    ItemSort::SlugAsc | ItemSort::SlugDesc => "items_published_slug_idx",
                    _ => "items_published_at_idx",
                };
                assert!(plan.contains(want), "{sort:?} {after:?}: {plan}");
                assert!(!plan.contains("TEMP B-TREE"), "{sort:?} {after:?}: {plan}");
            }
        }
    }

    #[tokio::test]
    async fn schema_lists_collections_with_fields_in_order() {
        let pool = test_pool().await;
        let (site, _) = seed(&pool).await;
        collections::create(
            &pool,
            Collection {
                id: new_id(),
                site_id: site.id.clone(),
                name: "Empty".into(),
                slug: "empty".into(),
                ..Collection::default()
            },
        )
        .await
        .unwrap();
        let schema = site_schema(&pool, &site.id).await.unwrap();
        assert_eq!(schema.len(), 2);
        assert_eq!(schema[0].collection.slug, "empty");
        assert!(schema[0].fields.is_empty());
        let keys: Vec<_> = schema[1].fields.iter().map(|f| f.key.as_str()).collect();
        assert_eq!(keys, ["title", "rank", "live"]);
    }
}
