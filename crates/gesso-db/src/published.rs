//! Published content: the only reads the public API and `gesso publish` use.
//!
//! Every query here is scoped to rows with a published snapshot
//! (`published_at IS NOT NULL`) and reads only the snapshot. Drafts never leave
//! this module. Item templates are not pages: only [`template_rows`] has them.
//!
//! Item listing with filters is the one dynamic query. Its SQL text is built
//! only from static fragments chosen by enums; every caller value is a bound
//! parameter, and so is the JSON path of a field unless an index can have it,
//! see `field_indexes`. Field keys and ids are validated again here as defence
//! in depth.

use crate::addresses::{self, Look};
use crate::changes::SaveError;
use crate::pending::Who;
use crate::revisions::{self, Clash};
use crate::schedules::{Again, Plan};
use crate::stop::Watch;
use crate::targets::{self, Doc};
use crate::translations::Spoken;
use crate::versions::{self, Went};
use crate::{
    approvals, begin_immediate, brand, collections, drafts, field_indexes, items, map_db_err,
    meant, menus, now_ms, pages, parse_object, parse_some, parts, pending, redirects, schedules,
    standing, DbError, MAX_PAGE_BYTES,
};
use futures_util::stream::BoxStream;
use futures_util::TryStreamExt;
use gesso_core::content::address::Source;
use gesso_core::content::value::Problem;
use gesso_core::content::{
    validate_field_key, validate_id, Collection, Field, FieldType, FilterOp, Item, Page, Shape,
    Target, TargetKind, ValidationError,
};
use serde_json::{json, Map, Value};
use sqlx::{QueryBuilder, Sqlite, SqliteConnection, SqliteExecutor, SqlitePool};
use std::collections::{HashMap, HashSet};

/// Hard cap on one page of public results.
pub const MAX_PAGE_SIZE: i64 = 100;
/// Most filters one list query may carry.
pub const MAX_FILTERS: usize = 8;
/// Most of them that look at the items of another collection. Each goes through
/// that collection once.
pub const MAX_RELATED: usize = 3;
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
    let target = Target::page(page_id);
    publish_in(&mut tx, &target, Approval::Required, None).await?;
    let page = page_in(&mut tx, page_id).await?.ok_or(DbError::NotFound)?;
    schedules::cancel_in(&mut tx, &target).await?;
    tx.commit().await?;
    Ok(page)
}

/// Publish an item and end its schedule.
pub async fn publish_item(pool: &SqlitePool, item_id: &str) -> Result<Item, DbError> {
    let mut tx = begin_immediate(pool).await?;
    let target = Target::item(item_id);
    publish_in(&mut tx, &target, Approval::Required, None).await?;
    let item = items::get_in(&mut tx, item_id).await?;
    let item = item.ok_or(DbError::NotFound)?;
    schedules::cancel_in(&mut tx, &target).await?;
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
        by: head.name,
        by_user: head.user,
        ..Clash::default()
    }))
}

/// Whether a publish has to satisfy the approval rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Approval {
    Required,
    /// An owner skipped the rules. The caller records who and why.
    Bypassed,
}

/// Make the current draft the live version, without touching schedules. Keeps
/// what visitors saw until now and what they see from now on, with everybody
/// whose changes went along. Returns the version that is live.
pub async fn publish_in(
    conn: &mut SqliteConnection,
    target: &Target,
    approval: Approval,
    by: Option<&str>,
) -> Result<String, DbError> {
    let authors = pending::authors_in(conn, target).await?;
    publish_by_in(conn, target, approval, by, authors).await
}

/// [`publish_in`] for a draft whose authors are known.
async fn publish_by_in(
    conn: &mut SqliteConnection,
    target: &Target,
    approval: Approval,
    by: Option<&str>,
    authors: Vec<Who>,
) -> Result<String, DbError> {
    let info = targets::info_in(conn, target)
        .await?
        .ok_or(DbError::NotFound)?;
    let before = versions::keep_live_in(conn, &info.site_id, target, Went::default()).await?;
    match target.kind {
        TargetKind::Page => match publish_page_in(conn, &target.id, approval).await {
            Err(DbError::Brand(brand::Lock::Values)) => {
                // The database knows that there is a name, but not whose.
                let page = pages::get_in(conn, &target.id).await?;
                let page = page.ok_or(DbError::NotFound)?;
                let lock = brand::names_in_page(conn, &page).await?;
                return Err(DbError::Brand(lock.unwrap_or(brand::Lock::Values)));
            }
            done => drop(done?),
        },
        TargetKind::Item => drop(publish_item_in(conn, &target.id, approval).await?),
    }
    went_live(conn, &info.site_id, target, before, authors, by).await
}

/// Keep what is live since a moment ago, instead of the version `before`.
async fn went_live(
    conn: &mut SqliteConnection,
    site_id: &str,
    target: &Target,
    before: Option<String>,
    authors: Vec<Who>,
    by: Option<&str>,
) -> Result<String, DbError> {
    if target.kind == TargetKind::Page {
        crate::locations::went_live_in(conn, &target.id).await?;
    }
    let went = Went {
        by,
        authors,
        now: true,
    };
    let now = versions::keep_live_in(conn, site_id, target, went)
        .await?
        .ok_or(DbError::NotFound)?;
    if before.as_ref() != Some(&now) {
        versions::replaces_in(conn, &now, before.as_deref()).await?;
    }
    Ok(now)
}

/// Put a plan online: the text that was planned, also when the draft has moved
/// on. The draft keeps what it says then, and so does its review.
pub async fn publish_plan_in(
    conn: &mut SqliteConnection,
    target: &Target,
    plan: &Plan,
) -> Result<String, DbError> {
    let by = plan.actor.as_deref();
    let approval = match plan.bypass {
        true => Approval::Bypassed,
        false => Approval::Required,
    };
    let info = targets::info_in(conn, target)
        .await?
        .filter(|info| !info.deleted)
        .ok_or(DbError::NotFound)?;
    let older = plan
        .snapshot
        .as_ref()
        .filter(|_| plan.revision != Some(info.revision));
    let Some(snapshot) = older else {
        // Those that the planner was told of.
        return match plan.authors.clone() {
            Some(authors) => publish_by_in(conn, target, approval, by, authors).await,
            None => publish_in(conn, target, approval, by).await,
        };
    };
    let agreed = plan.bypass || plan.approved;
    if !agreed && approvals::binds(conn, target, &info.site_id).await? {
        return Err(DbError::ApprovalRequired);
    }
    let before = versions::keep_live_in(conn, &info.site_id, target, Went::default()).await?;
    let now = now_ms();
    show_in(conn, target, &info, snapshot.clone(), now).await?;
    // Whether a draft waits is only looked at when it is not older than what
    // is online.
    let held = approvals::hold_in(conn, target).await?;
    sqlx::query(match target.kind {
        TargetKind::Page => "UPDATE pages SET updated_at = max(updated_at, ?) WHERE id = ?",
        TargetKind::Item => "UPDATE items SET updated_at = max(updated_at, ?) WHERE id = ?",
    })
    .bind(now)
    .bind(&target.id)
    .execute(&mut *conn)
    .await?;
    approvals::keep_in(conn, target, held).await?;
    if standing::settled_in(conn, target).await? {
        pending::settle_in(conn, target).await?;
    }
    let authors = plan.authors.clone().unwrap_or_default();
    went_live(conn, &info.site_id, target, before, authors, by).await
}

/// What putting an old version back did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PutBack {
    /// The version that left the site.
    pub left: String,
    /// The one that is live again.
    pub now: String,
    /// What became of the plan that ended when `left` went online.
    pub plan: Option<Again>,
}

/// Make the version live that was public before the last publish. The draft
/// stays as it is, and so does its review. A plan that this publish ended is
/// there again. Fails with [`DbError::NoEarlier`] when the page was not online
/// right before, and with [`DbError::Address`] when something else answers at
/// its address now.
pub async fn put_back_in(
    conn: &mut SqliteConnection,
    target: &Target,
    by: Option<&str>,
) -> Result<PutBack, DbError> {
    let info = targets::info_in(conn, target)
        .await?
        .filter(|info| !info.deleted)
        .ok_or(DbError::NotFound)?;
    if !info.published {
        return Err(DbError::NotPublic);
    }
    let left = versions::keep_live_in(conn, &info.site_id, target, Went::default())
        .await?
        .ok_or(DbError::NotPublic)?;
    let leaves = versions::published_as_in(conn, &left).await?;
    let old = match leaves.as_ref().and_then(|v| v.replaced.as_deref()) {
        Some(id) => versions::published_as_in(conn, id).await?,
        None => None,
    };
    let (Some(leaves), Some(old)) = (leaves, old) else {
        return Err(DbError::NoEarlier);
    };
    exchange_in(conn, target, &info, leaves, old, by).await
}

/// Make `version` live instead of what is there now, also when others went
/// online in between. The same rules as [`put_back_in`].
pub async fn bring_back_in(
    conn: &mut SqliteConnection,
    target: &Target,
    version: &str,
    by: Option<&str>,
) -> Result<PutBack, DbError> {
    let info = targets::info_in(conn, target)
        .await?
        .filter(|info| !info.deleted)
        .ok_or(DbError::NotFound)?;
    let left = versions::keep_live_in(conn, &info.site_id, target, Went::default())
        .await?
        .ok_or(DbError::NotPublic)?;
    let leaves = versions::published_as_in(conn, &left).await?;
    let old = versions::published_as_in(conn, version).await?;
    let (Some(leaves), Some(old)) = (leaves, old) else {
        return Err(DbError::NoEarlier);
    };
    exchange_in(conn, target, &info, leaves, old, by).await
}

async fn exchange_in(
    conn: &mut SqliteConnection,
    target: &Target,
    info: &targets::Info,
    leaves: versions::Published,
    old: versions::Published,
    by: Option<&str>,
) -> Result<PutBack, DbError> {
    let (site, left) = (&info.site_id, leaves.id.clone());
    let snapshot = serde_json::from_str(&old.snapshot_json)?;
    let at = old.live_at.unwrap_or(old.created_at);
    show_in(conn, target, info, snapshot, at).await?;
    let authors = pending::parse(old.authors_json.as_deref())?;
    let now = went_live(conn, site, target, Some(left.clone()), authors, by).await?;
    // Whoever publishes the draft next takes these changes along again.
    if !standing::settled_in(conn, target).await? {
        let authors = pending::parse(leaves.authors_json.as_deref())?;
        pending::reopen_in(conn, target, authors).await?;
    }
    let plan = schedules::plan_again_in(conn, target, &left, now_ms()).await?;
    Ok(PutBack { left, now, plan })
}

/// The version that visitors see now. None when it is not online.
pub async fn live_version_in(
    conn: &mut SqliteConnection,
    target: &Target,
) -> Result<Option<String>, DbError> {
    let info = targets::info_in(conn, target)
        .await?
        .ok_or(DbError::NotFound)?;
    versions::keep_live_in(conn, &info.site_id, target, Went::default()).await
}

/// Whether visitors see the same with one version as with the other.
pub async fn shows_the_same_in(
    conn: &mut SqliteConnection,
    one: &str,
    other: &str,
) -> Result<bool, DbError> {
    if one == other {
        return Ok(true);
    }
    let one = versions::published_as_in(conn, one).await?;
    let other = versions::published_as_in(conn, other).await?;
    let (Some(one), Some(other)) = (one, other) else {
        return Ok(false);
    };
    let read = |text: &str| serde_json::from_str::<Value>(text);
    Ok(read(&one.snapshot_json)? == read(&other.snapshot_json)?)
}

/// Make `version` live again that somebody took off the site. The draft stays
/// as it is.
pub async fn show_again_in(
    conn: &mut SqliteConnection,
    target: &Target,
    version: &str,
    by: Option<&str>,
) -> Result<String, DbError> {
    let info = targets::info_in(conn, target)
        .await?
        .filter(|info| !info.deleted)
        .ok_or(DbError::NotFound)?;
    let old = versions::published_as_in(conn, version)
        .await?
        .ok_or(DbError::NoEarlier)?;
    let snapshot = serde_json::from_str(&old.snapshot_json)?;
    let at = old.live_at.unwrap_or(old.created_at);
    show_in(conn, target, &info, snapshot, at).await?;
    let authors = pending::parse(old.authors_json.as_deref())?;
    went_live(conn, &info.site_id, target, None, authors, by).await
}

/// Show visitors `snapshot`, the content of a version, as public since `at`.
/// Everything that publishing a draft checks is checked. The draft stays.
async fn show_in(
    conn: &mut SqliteConnection,
    target: &Target,
    info: &targets::Info,
    snapshot: Value,
    at: i64,
) -> Result<(), DbError> {
    let site = &info.site_id;
    let Value::Object(mut snapshot) = snapshot else {
        return Err(DbError::NotAnObject("snapshot_json"));
    };
    let mut take = |key: &str| snapshot.remove(key).unwrap_or_default();
    let (slug, seo) = (take("slug"), take("seo"));
    let slug = slug.as_str().unwrap_or(&info.slug).to_owned();
    let seo = match seo {
        Value::Object(seo) => seo,
        _ => Map::new(),
    };
    match target.kind {
        TargetKind::Page => {
            let title = take("title");
            let title = title.as_str().unwrap_or(&info.title).to_owned();
            let is_page = gesso_core::content::is_address(&info.slug);
            if is_page {
                page_ready(conn, target, site, &slug, &seo).await?;
            }
            // Through the page's own type, so that the text is written the same
            // way as that of a draft.
            let tree: gesso_core::content::Node = serde_json::from_value(take("tree"))?;
            let again = Page {
                id: target.id.clone(),
                site_id: site.clone(),
                slug: info.slug.clone(),
                title,
                tree,
                seo,
                updated_at: at,
            };
            parts::check_live(conn, &again).await?;
            let Page {
                title, tree, seo, ..
            } = again;
            let tree = serde_json::to_string(&tree)?;
            let was = items::live_path_in(conn, target).await?;
            sqlx::query(
                "UPDATE pages SET published_slug = ?, published_title = ?,
                     published_tree_json = ?, published_seo_json = ?, published_at = ?
                 WHERE id = ?",
            )
            .bind(&slug)
            .bind(title)
            .bind(tree)
            .bind(serde_json::to_string(&seo)?)
            .bind(at)
            .bind(&target.id)
            .execute(&mut *conn)
            .await?;
            // The draft may say the same, spelled differently.
            if let Some(Doc::Page(page)) = Doc::get_in(conn, target).await? {
                pages::respell_in(conn, &page).await?;
            }
            if is_page {
                moved(conn, site, target, was, slug).await?;
            }
        }
        TargetKind::Item => {
            let id = info.collection_id.as_deref().unwrap_or_default();
            let collection = collections::get_in(conn, id)
                .await?
                .ok_or(DbError::NotFound)?;
            // A field may be gone or of another type since then.
            let mut doc = Doc::get_in(conn, target).await?.ok_or(DbError::NotFound)?;
            let data = json!({ "slug": slug, "data": take("data"), "seo": seo });
            doc.load_in(conn, data).await?;
            let Doc::Item { mut item, .. } = doc else {
                return Err(DbError::NotFound);
            };
            item.slug.clone_from(&slug);
            let draft = items::get_in(conn, &target.id).await?;
            let draft = draft.ok_or(DbError::NotFound)?;
            brand::home::check_shown_in(conn, &draft, &item).await?;
            item_ready(conn, &collection, &item).await?;
            let was = items::live_path_in(conn, target).await?;
            sqlx::query(
                "UPDATE items SET published_slug = ?1, published_data_json = ?2,
                     published_seo_json = ?3, published_at = ?4,
                     first_published_at = coalesce(?5, first_published_at, ?4)
                 WHERE id = ?6",
            )
            .bind(&slug)
            .bind(serde_json::to_string(&item.data)?)
            .bind(serde_json::to_string(&item.seo)?)
            .bind(at)
            .bind(item.chosen_date())
            .bind(&target.id)
            .execute(&mut *conn)
            .await?;
            if let Some(path) = collection.path_of(&slug) {
                moved(conn, site, target, was, path).await?;
            }
        }
    }
    Ok(())
}

/// Visitors find `target` at `path` now, and were sent to `was` before.
async fn moved(
    conn: &mut SqliteConnection,
    site_id: &str,
    target: &Target,
    was: Option<String>,
    path: String,
) -> Result<(), DbError> {
    let is_back = was.is_none();
    if let Some(from) = was.filter(|from| *from != path) {
        redirects::add_in(conn, site_id, &from, target).await?;
        menus::follow_in(conn, site_id, &from, Some(&path)).await?;
    }
    meant::arrives_in(conn, site_id, target, &path, is_back).await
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
    if kind == "part" || gesso_core::parts::mentions(&seo) {
        let page = pages::get_in(conn, page_id).await?;
        parts::check_size(conn, &page.ok_or(DbError::NotFound)?).await?;
    }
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
        moved(conn, &site_id, &target, was, page.slug.clone()).await?;
    }
    let approved = approval == Approval::Required;
    approvals::published(conn, &target, &site_id, approved).await?;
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
    crate::brand::check_ready(conn, doc).await?;
    match doc {
        Doc::Page(page) => {
            parts::check_size(conn, page).await?;
            if !page.has_address() {
                return Ok(());
            }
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
    let site = put_item_live(conn, &item, now, now).await?;
    let approved = approval == Approval::Required;
    approvals::published(conn, &target, &site, approved).await?;
    items::get_in(conn, item_id).await?.ok_or(DbError::NotFound)
}

/// The items of a site that went online by a version whose pages tell more about
/// themselves, although their day is an older one.
pub async fn tell_more(pool: &SqlitePool, site: &str) -> Result<HashSet<String>, DbError> {
    let ids: Vec<String> = sqlx::query_scalar(
        "SELECT i.id FROM collections c JOIN items i ON i.collection_id = c.id
         WHERE c.site_id = ? AND i.tells_more = 1",
    )
    .bind(site)
    .fetch_all(pool)
    .await?;
    Ok(ids.into_iter().collect())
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
    let site = put_item_live(conn, &item, changed.max(first), first).await?;
    approvals::published(conn, &target, &site, true).await
}

/// Check the stored draft of `item` and take it live. `first` counts only when
/// it was never live before. A date that somebody chose goes before both.
/// Returns the site.
pub(crate) async fn put_item_live(
    conn: &mut SqliteConnection,
    item: &Item,
    at: i64,
    first: i64,
) -> Result<String, DbError> {
    let target = Target::item(&item.id);
    let collection = collections::get_in(conn, &item.collection_id)
        .await?
        .ok_or(DbError::NotFound)?;
    if item.planned_date().is_some() {
        let message = "This day is still to come. Schedule it instead.";
        let problem = Problem::new("$seo.published_at", "too_early", message);
        return Err(DbError::Validation(ValidationError::Item(vec![problem])));
    }
    item_ready(conn, &collection, item).await?;
    sqlx::query(
        "UPDATE items SET published_slug = slug, published_data_json = data_json,
             published_seo_json = seo_json, published_at = ?1,
             first_published_at = coalesce(?4, first_published_at, ?2),
             tells_more = ?1 <= (SELECT s.tells_since FROM sites s
                 JOIN collections c ON c.site_id = s.id WHERE c.id = items.collection_id)
         WHERE id = ?3 AND deleted_at IS NULL",
    )
    .bind(at)
    .bind(first)
    .bind(&item.id)
    .bind(item.chosen_date())
    .execute(&mut *conn)
    .await?;
    if let Some(path) = collection.path_of(&item.slug) {
        let was = item.live.as_ref();
        let was = was.and_then(|live| collection.path_of(&live.slug));
        moved(conn, &collection.site_id, &target, was, path).await?;
    }
    Ok(collection.site_id)
}

/// Remove the published snapshot. The draft is untouched.
pub async fn unpublish_page(pool: &SqlitePool, page_id: &str) -> Result<(), DbError> {
    let mut tx = begin_immediate(pool).await?;
    unpublish_in(&mut tx, &Target::page(page_id)).await?;
    tx.commit().await?;
    Ok(())
}

/// Remember what visitors see of a page or an item and where, before it leaves
/// the site.
/// It has no effect until it is back: at another address, the old one leads
/// there. Unless something took its place, see [`crate::meant`].
pub(crate) async fn keep_address_in(
    conn: &mut SqliteConnection,
    target: &Target,
) -> Result<(), DbError> {
    let site: Option<String> = sqlx::query_scalar(
        "SELECT site_id FROM pages WHERE id = ?1 UNION ALL
         SELECT c.site_id FROM items i JOIN collections c ON c.id = i.collection_id
         WHERE i.id = ?1",
    )
    .bind(&target.id)
    .fetch_optional(&mut *conn)
    .await?;
    let Some(site) = site else { return Ok(()) };
    versions::keep_live_in(conn, &site, target, Went::default()).await?;
    let path = items::live_path_in(conn, target).await?;
    match path.filter(|path| !path.is_empty()) {
        Some(path) => {
            redirects::add_in(conn, &site, &path, target).await?;
            meant::leaves_in(conn, &site, target).await
        }
        None => Ok(()),
    }
}

/// Take a page or an item off the site. Returns the schedule this cancelled,
/// so that the person who set it can be told.
pub async fn unpublish_in(
    conn: &mut SqliteConnection,
    target: &Target,
) -> Result<Option<schedules::Cancelled>, DbError> {
    keep_address_in(conn, target).await?;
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
    pending::unpublished_in(conn, target).await?;
    crate::webhooks::call_off_all_in(conn, target).await?;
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

/// Whether anybody has published a page or an item on any site. The samples of
/// starters from before 0044 do not count: they are marked as published with a
/// date from before they were made.
pub async fn any(pool: &SqlitePool) -> Result<bool, DbError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT EXISTS(SELECT 1 FROM pages WHERE published_at IS NOT NULL
               AND deleted_at IS NULL AND page_kind = 'page')
           OR EXISTS(SELECT 1 FROM items WHERE published_at >= created_at
               AND deleted_at IS NULL) AS "any!: bool""#
    )
    .fetch_one(pool)
    .await?)
}

/// Collections of a site that visitors see something of: those with an item
/// that is live.
pub async fn filled_in(
    conn: &mut SqliteConnection,
    site_id: &str,
) -> Result<HashSet<String>, DbError> {
    let ids: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM collections c WHERE site_id = ? AND EXISTS
             (SELECT 1 FROM items WHERE collection_id = c.id AND published_at IS NOT NULL)",
    )
    .bind(site_id)
    .fetch_all(conn)
    .await?;
    Ok(ids.into_iter().collect())
}

/// Every published page of a site with its shared parts in place, ordered by
/// slug, for `gesso publish`.
pub async fn list_rows(pool: &SqlitePool, site_id: &str) -> Result<Vec<PublishedRow>, DbError> {
    let mut conn = pool.acquire().await?;
    let mut rows = sqlx::query_as!(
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
    .fetch_all(&mut *conn)
    .await?;
    parts::place_in(&mut conn, site_id, rows.iter_mut(), parts::Version::Live).await?;
    Ok(rows)
}

/// [`list_rows`] with only the pages that have these ids.
pub async fn rows_of(
    pool: &SqlitePool,
    site_id: &str,
    ids: &[&String],
) -> Result<Vec<PublishedRow>, DbError> {
    let mut conn = pool.acquire().await?;
    let rows: Vec<(String, String, String, String, String, i64)> = sqlx::query_as(
        "SELECT p.id, p.published_slug, p.published_title, p.published_tree_json,
                p.published_seo_json, p.published_at
         FROM json_each(?) v CROSS JOIN pages p ON p.id = v.value
         WHERE p.site_id = ? AND p.page_kind = 'page' AND p.published_at IS NOT NULL
           AND p.deleted_at IS NULL",
    )
    .bind(serde_json::to_string(ids)?)
    .bind(site_id)
    .fetch_all(&mut *conn)
    .await?;
    let rows = rows.into_iter();
    let rows = rows.map(
        |(id, slug, title, tree_json, seo_json, published_at)| PublishedRow {
            id,
            site_id: site_id.to_owned(),
            slug,
            title,
            tree_json,
            seo_json,
            published_at,
        },
    );
    let mut rows: Vec<PublishedRow> = rows.collect();
    parts::place_in(&mut conn, site_id, rows.iter_mut(), parts::Version::Live).await?;
    Ok(rows)
}

/// Paths of the published pages of this site that list old addresses, in the order
/// of [`list_rows`], and those addresses as they are stored.
pub async fn aliases_by_page(
    pool: &SqlitePool,
    site_id: &str,
) -> Result<Vec<(String, Option<String>)>, DbError> {
    let sql = "SELECT published_slug, published_seo_json -> '$.gesso_redirects' FROM pages
         WHERE site_id = ? AND page_kind = 'page' AND published_at IS NOT NULL
           AND deleted_at IS NULL
           AND (instr(seo_json, '\"gesso_redirects\"') > 0
                OR instr(published_seo_json, '\"gesso_redirects\"') > 0)
         ORDER BY published_slug, id";
    let all = sqlx::query_as(sql).bind(site_id).fetch_all(pool).await;
    Ok(all?)
}

/// The old addresses that published pages of this site list themselves.
pub async fn own_aliases(pool: &SqlitePool, site_id: &str) -> Result<Vec<String>, DbError> {
    // By the index of migration 0011 and later, which has few pages in it.
    let sql = "SELECT a.value FROM pages p
         CROSS JOIN json_each(p.published_seo_json, '$.gesso_redirects') a
         WHERE p.site_id = ? AND p.published_at IS NOT NULL
           AND (instr(p.seo_json, '\"gesso_redirects\"') > 0
                OR instr(p.published_seo_json, '\"gesso_redirects\"') > 0)";
    let all = sqlx::query_scalar(sql).bind(site_id).fetch_all(pool).await;
    Ok(all?)
}

/// One published page by its published slug (`""` is the home page), with its
/// shared parts in place.
pub async fn page_by_slug(
    pool: &SqlitePool,
    site_id: &str,
    slug: &str,
) -> Result<Option<PublishedPage>, DbError> {
    let mut conn = pool.acquire().await?;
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
    .fetch_optional(&mut *conn)
    .await?;
    let mut page = row.map(to_published).transpose()?;
    if let Some(page) = &mut page {
        parts::place_one(&mut conn, page, parts::Version::Live).await?;
    }
    Ok(page)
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

/// How many pages of a site are published.
pub async fn count_pages(pool: &SqlitePool, site_id: &str) -> Result<i64, DbError> {
    let count = sqlx::query_scalar(
        "SELECT count(*) FROM pages WHERE site_id = ? AND page_kind = 'page'
         AND published_at IS NOT NULL AND deleted_at IS NULL",
    );
    Ok(count.bind(site_id).fetch_one(pool).await?)
}

/// Which pages of a site are in one language: those in its folder, or for the
/// main one, those in the folder of no other.
#[derive(Debug, Clone, Copy)]
pub enum PagesIn<'a> {
    Folder(&'a str),
    None(&'a [String]),
}

fn push_pages(qb: &mut QueryBuilder<Sqlite>, site_id: &str, only: PagesIn<'_>) {
    qb.push(
        " FROM pages WHERE page_kind = 'page' AND published_at IS NOT NULL
          AND deleted_at IS NULL AND site_id = ",
    )
    .push_bind(site_id);
    let (not, folders): (&str, Vec<&str>) = match only {
        PagesIn::Folder(folder) => ("", vec![folder]),
        PagesIn::None(all) => ("NOT ", all.iter().map(String::as_str).collect()),
    };
    for folder in folders {
        qb.push(" AND ")
            .push(not)
            .push("(published_slug = ")
            .push_bind(folder.to_owned());
        qb.push(" OR published_slug > ")
            .push_bind(format!("{folder}/"));
        qb.push(" AND published_slug < ")
            .push_bind(format!("{folder}0"))
            .push(")");
    }
}

/// [`list_page_summaries`] of the pages in one language.
pub async fn list_page_summaries_in(
    pool: &SqlitePool,
    site_id: &str,
    only: PagesIn<'_>,
    after_slug: Option<&str>,
    limit: i64,
) -> Result<Vec<PublishedPageSummary>, DbError> {
    let mut qb =
        QueryBuilder::new("SELECT published_slug AS slug, published_title AS title, published_at");
    push_pages(&mut qb, site_id, only);
    if let Some(after) = after_slug {
        qb.push(" AND published_slug > ").push_bind(after);
    }
    qb.push(" ORDER BY published_slug LIMIT ")
        .push_bind(limit.clamp(1, MAX_PAGE_SIZE + 1));
    let rows: Vec<(String, String, i64)> = qb.build_query_as().fetch_all(pool).await?;
    Ok(rows
        .into_iter()
        .map(|(slug, title, published_at)| PublishedPageSummary {
            slug,
            title,
            published_at,
        })
        .collect())
}

/// [`count_pages`] of the pages in one language.
pub async fn count_pages_in(
    pool: &SqlitePool,
    site_id: &str,
    only: PagesIn<'_>,
) -> Result<i64, DbError> {
    let mut qb = QueryBuilder::new("SELECT count(*)");
    push_pages(&mut qb, site_id, only);
    Ok(qb.build_query_scalar().fetch_one(pool).await?)
}

/// The ids of the pages that are online at these addresses, with these.
pub async fn page_ids_at(
    conn: &mut SqliteConnection,
    site_id: &str,
    slugs: &[&str],
) -> Result<Vec<(String, String)>, DbError> {
    Ok(sqlx::query_as(
        "SELECT p.published_slug, p.id FROM json_each(?2) v
         CROSS JOIN pages p ON p.site_id = ?1 AND p.published_slug = v.value
         WHERE p.page_kind = 'page' AND p.published_at IS NOT NULL AND p.deleted_at IS NULL",
    )
    .bind(site_id)
    .bind(serde_json::to_string(slugs)?)
    .fetch_all(conn)
    .await?)
}

/// Who a template is for: the id of its collection, and behind a slash the
/// folder of its language when that is not the main one.
#[must_use]
pub fn design_key(collection: &str, folder: Option<&str>) -> String {
    match folder {
        Some(folder) => format!("{collection}/{folder}"),
        None => collection.to_owned(),
    }
}

/// The id of each template that a collection uses, and its [`design_key`].
/// Without `drafts` a translation counts once it is online.
pub(crate) async fn designs_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    drafts: bool,
) -> Result<Vec<(String, String)>, DbError> {
    let mut out: Vec<(String, String)> = sqlx::query_as(
        "SELECT template_page_id, id FROM collections
         WHERE site_id = ? AND template_page_id IS NOT NULL",
    )
    .bind(site_id)
    .fetch_all(&mut *conn)
    .await?;
    let Some(spoken) = Spoken::load_in(conn, site_id).await? else {
        return Ok(out);
    };
    let more: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT o.target_id, c.id, o.lang FROM collections c
         JOIN translations t ON t.target_id = c.template_page_id
         JOIN translations o ON o.group_id = t.group_id AND o.target_id <> t.target_id
         JOIN pages p ON p.id = o.target_id
         WHERE c.site_id = ?1 AND p.deleted_at IS NULL AND (?2 OR p.published_at IS NOT NULL)",
    )
    .bind(site_id)
    .bind(drafts)
    .fetch_all(conn)
    .await?;
    out.extend(more.into_iter().filter_map(|(page, collection, lang)| {
        let folder = spoken.folder(&lang)?;
        Some((page, design_key(&collection, Some(&folder))))
    }));
    Ok(out)
}

/// The published template of every collection that has one, by [`design_key`].
pub async fn template_rows(
    pool: &SqlitePool,
    site_id: &str,
) -> Result<Vec<(String, PublishedRow)>, DbError> {
    let mut conn = pool.acquire().await?;
    let designs = designs_in(&mut conn, site_id, false).await?;
    let rows: Vec<TemplateRow> = sqlx::query_as(
        "SELECT v.value ->> 1 AS collection, p.id, p.site_id, p.published_slug, p.published_title,
                p.published_tree_json, p.published_seo_json, p.published_at
         FROM json_each(?) v CROSS JOIN pages p ON p.id = v.value ->> 0
         WHERE p.published_at IS NOT NULL AND p.deleted_at IS NULL
         ORDER BY 1",
    )
    .bind(serde_json::to_string(&designs)?)
    .fetch_all(&mut *conn)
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
    let mut rows: Vec<(String, PublishedRow)> = each.collect();
    let each = rows.iter_mut().map(|(_, row)| row);
    parts::place_in(&mut conn, site_id, each, parts::Version::Live).await?;
    Ok(rows)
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
    site_schema_in(&mut *pool.acquire().await?, site_id).await
}

/// [`site_schema`] as an open transaction sees it.
pub async fn site_schema_in(
    conn: &mut SqliteConnection,
    site_id: &str,
) -> Result<Vec<Shape>, DbError> {
    let mut shapes: Vec<Shape> = collections::list_in(conn, site_id)
        .await?
        .into_iter()
        .map(|collection| Shape {
            collection,
            fields: Vec::new(),
        })
        .collect();
    shapes.sort_by(|a, b| a.collection.slug.cmp(&b.collection.slug));
    for field in collections::list_site_fields_in(conn, site_id).await? {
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
        live_items!(where "i.published_at IS NOT NULL AND i.collection_id = " $rest)
    };
    (where $($rest:literal)+) => {
        concat!(live_items!(from "items i"), live_items!(author), " WHERE ", $($rest),+)
    };
    (from $from:literal) => {
        concat!(
            "SELECT i.id, i.collection_id, i.published_slug, i.published_data_json,
                    i.published_seo_json,
                    i.published_at, i.first_published_at, i.position,
                    coalesce(u.display_name, u.name) AS author
             FROM ",
            $from
        )
    };
    (author) => {
        " LEFT JOIN users u ON u.id = i.created_by"
    };
}
pub(crate) use live_items;

/// The live version of an item as stored. A site can have thousands, so the
/// caller parses them where it does not hold up anything else.
#[derive(Debug, sqlx::FromRow)]
pub struct LiveRow {
    id: String,
    published_slug: String,
    published_data_json: String,
    published_seo_json: String,
    published_at: i64,
    first_published_at: i64,
    position: i64,
    author: Option<String>,
}

impl LiveRow {
    pub fn parse(&self) -> Result<PublishedItem, DbError> {
        Ok(PublishedItem {
            id: self.id.clone(),
            slug: self.published_slug.clone(),
            data: parse_object(&self.published_data_json, "published_data_json")?,
            seo: parse_object(&self.published_seo_json, "published_seo_json")?,
            updated_at: self.published_at,
            published_at: self.first_published_at,
            position: self.position,
            author: self.author.clone(),
        })
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    /// The JSON of its fields.
    pub(crate) fn data(&self) -> &str {
        &self.published_data_json
    }

    /// The item with these fields, and nothing for search engines.
    pub(crate) fn with(self, data: Map<String, Value>) -> PublishedItem {
        PublishedItem {
            id: self.id,
            slug: self.published_slug,
            data,
            seo: Map::new(),
            updated_at: self.published_at,
            published_at: self.first_published_at,
            position: self.position,
            author: self.author,
        }
    }
}

/// All published items of one collection, ordered by slug. Used to expand
/// collection-list nodes at publish time (one query per referenced
/// collection, never per item).
pub async fn all_items(
    conn: &mut SqliteConnection,
    collection_id: &str,
) -> Result<Vec<PublishedItem>, DbError> {
    let mut rows = all_rows(conn, collection_id);
    let mut out = Vec::new();
    while let Some(row) = rows.try_next().await? {
        out.push(row.parse()?);
    }
    Ok(out)
}

/// [`all_items`] one after the other, with only the fields that `keep` wants,
/// as long as `more` says so.
pub async fn look_through(
    conn: &mut SqliteConnection,
    collection_id: &str,
    keep: &(dyn Fn(&str) -> bool + Sync),
    more: &mut (dyn FnMut(PublishedItem) -> bool + Send),
) -> Result<(), DbError> {
    let mut rows = all_rows(conn, collection_id);
    while let Some(row) = rows.try_next().await? {
        let data = parse_some(row.data(), "published_data_json", &|key| keep(key))?;
        if !more(row.with(data)) {
            break;
        }
    }
    Ok(())
}

/// [`stand_ins`] with only the fields that `keep` wants. The rest of a row is
/// gone before the next one is read, so what is in memory depends on what is
/// asked for and not on how much people have written.
pub async fn stand_ins_with(
    conn: &mut SqliteConnection,
    collection_id: &str,
    keep: &(dyn Fn(&str) -> bool + Sync),
) -> Result<Vec<PublishedItem>, DbError> {
    let mut rows = stand_ins(conn, collection_id);
    let mut out = Vec::new();
    while let Some(row) = rows.try_next().await? {
        let data = parse_some(row.data(), "published_data_json", &|key| keep(key))?;
        out.push(row.with(data));
    }
    Ok(out)
}

/// [`all_items`] one after the other, before they are parsed.
pub fn all_rows<'c>(
    conn: &'c mut SqliteConnection,
    collection_id: &'c str,
) -> BoxStream<'c, Result<LiveRow, sqlx::Error>> {
    sqlx::query_as(live_items!("? ORDER BY i.published_slug"))
        .bind(collection_id)
        .fetch(conn)
}

/// Drafts in the place of live items, by slug: the newest ones, with the date
/// they would have. For the editor, so that the design of a list can be seen
/// while nothing of its collection is online. Visitors never get them.
pub fn stand_ins<'c>(
    conn: &'c mut SqliteConnection,
    collection_id: &'c str,
) -> BoxStream<'c, Result<LiveRow, sqlx::Error>> {
    sqlx::query_as(concat!(
        drafts::draft_items!(from "items i LEFT JOIN users u ON u.id = i.created_by"),
        " WHERE i.id IN (SELECT id FROM items WHERE collection_id = ? AND deleted_at IS NULL
                         ORDER BY updated_at DESC LIMIT 500)
          ORDER BY i.slug"
    ))
    .bind(collection_id)
    .fetch(conn)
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
    row.map(|row| row.parse()).transpose()
}

/// The live items with these ids that belong to `collection_id`, by id. `None`
/// when their content is longer than the bytes that are `left`.
pub async fn items_by_id(
    db: impl SqliteExecutor<'_>,
    collection_id: &str,
    ids: &[&str],
    left: &mut usize,
) -> Result<Option<HashMap<String, PublishedItem>>, DbError> {
    let mut rows = sqlx::query_as::<_, LiveRow>(live_items!(
        // The plus: by id. SQLite would go through the whole collection.
        where "i.published_at IS NOT NULL AND +i.collection_id = ?
               AND i.id IN (SELECT value FROM json_each(?))"
    ))
    .bind(collection_id)
    .bind(serde_json::to_string(ids)?)
    .fetch(db);
    let mut out = HashMap::new();
    while let Some(row) = rows.try_next().await? {
        let Some(rest) = left.checked_sub(row.published_data_json.len()) else {
            return Ok(None);
        };
        *left = rest;
        out.insert(row.id.clone(), row.parse()?);
    }
    Ok(Some(out))
}

/// A typed filter operand, also the value a cursor stands at.
#[derive(Debug, Clone, PartialEq)]
pub enum FilterValue {
    Text(String),
    Number(f64),
    Bool(bool),
}

/// What a public list is filtered or ordered by.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum ItemKey<'a> {
    #[default]
    Slug,
    /// When this version went live.
    UpdatedAt,
    /// When the item first went live.
    PublishedAt,
    /// Order by hand.
    Position,
    Field(&'a Field),
}

/// Most characters of a text that count when items are ordered by it. A cursor
/// carries them.
pub const SORT_CHARS: usize = 80;

impl ItemKey<'_> {
    /// Always there, so it has no place for "nothing".
    fn is_column(self) -> bool {
        !matches!(self, Self::Field(_))
    }

    /// What tells items with an equal value apart.
    pub fn unique(self, item: &PublishedItem) -> &str {
        match self {
            Self::Slug => &item.slug,
            _ => &item.id,
        }
    }

    /// The value of a live item, or `None` when the field is not filled in. The
    /// same as [`push_key`] reads in SQL.
    pub fn of(self, item: &PublishedItem) -> Option<FilterValue> {
        let field = match self {
            Self::Slug => return Some(FilterValue::Text(item.slug.clone())),
            Self::UpdatedAt => return Some(FilterValue::Number(item.updated_at as f64)),
            Self::PublishedAt => return Some(FilterValue::Number(item.published_at as f64)),
            Self::Position => return Some(FilterValue::Number(item.position as f64)),
            Self::Field(field) => field,
        };
        match item.data.get(&field.key)? {
            Value::String(s) if s.is_empty() => None,
            Value::String(s) => Some(FilterValue::Text(s.chars().take(SORT_CHARS).collect())),
            Value::Bool(b) => Some(FilterValue::Bool(*b)),
            Value::Number(n) => n.as_f64().map(FilterValue::Number),
            _ => None,
        }
    }
}

/// `key OP value`. Callers check the operand against the type of the field.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemFilter<'a> {
    pub key: ItemKey<'a>,
    pub op: FilterOp,
    /// `None` for the operators that take no value.
    pub value: Option<FilterValue>,
    /// The filter is about an item that this field refers to.
    pub through: Option<Through<'a>>,
}

/// The way to the item behind a reference.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Through<'a> {
    pub field: &'a Field,
    /// Of the items it refers to. Whoever asks checks that they may be read.
    pub collection_id: &'a str,
}

/// Order of a list. Items without a value come last both ways. Of equal ones
/// the one that was made last counts as the greatest.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ItemSort<'a> {
    pub key: ItemKey<'a>,
    pub desc: bool,
}

/// Position after which a page starts: the last row of the previous page.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemCursor {
    /// What [`ItemKey::of`] says of that row.
    pub value: Option<FilterValue>,
    /// What [`ItemKey::unique`] says of it.
    pub last: String,
}

/// One page of published items.
#[derive(Debug, Clone, Default)]
pub struct ItemQuery<'a> {
    /// All of these hold.
    pub filters: Vec<ItemFilter<'a>>,
    /// And all of at least one of these groups, if there are any.
    pub any: Vec<Vec<ItemFilter<'a>>>,
    pub sort: ItemSort<'a>,
    pub after: Option<ItemCursor>,
    /// Only those in the language with this folder, which is empty for the
    /// main one.
    pub folder: Option<&'a str>,
    /// Most rows on the page, `1..=MAX_PAGE_SIZE`.
    pub limit: i64,
    /// Whether to say how many items match in all.
    pub count: bool,
}

impl ItemQuery<'_> {
    /// The first field that an index would help to filter by.
    pub fn helped_by(&self) -> Option<&Field> {
        let mut own = self.filters.iter().filter(|f| f.through.is_none());
        own.find_map(|filter| {
            let text = match filter.value.as_ref()? {
                FilterValue::Text(text) => Some(text.as_str()),
                _ => None,
            };
            match filter.key {
                ItemKey::Field(field) if field_indexes::fits(field, filter.op, text) => Some(field),
                _ => None,
            }
        })
    }

    /// It may look at the short values of every live item.
    pub fn looks_at_all(&self) -> bool {
        !self.filters.is_empty() || !self.any.is_empty() || !self.sort.key.is_column()
    }
}

#[derive(Debug, Default)]
pub struct ItemPage {
    pub items: Vec<PublishedItem>,
    /// There are others after these. A page of very long items ends before its
    /// limit.
    pub more: bool,
    /// On all pages. Always there when the question had to look at all items.
    pub total: Option<i64>,
}

/// Published items of one collection matching `query`.
pub async fn list_items(
    pool: &SqlitePool,
    collection_id: &str,
    query: &ItemQuery<'_>,
) -> Result<ItemPage, DbError> {
    let mut tx = pool.begin().await?;
    let watch = Watch::over(&mut tx).await?;
    let mut page = ItemPage::default();
    let mut list = if query.looks_at_all() {
        // Which ones comes first, then only these are read whole.
        let found: Vec<(i64, Option<String>)> = matching_query(collection_id, query)?
            .build_query_as()
            .fetch_all(&mut *tx)
            .await
            .map_err(map_db_err)?;
        page.total = found.first().map(|(total, _)| *total);
        let ids: Vec<String> = found.into_iter().filter_map(|(_, id)| id).collect();
        let mut list = QueryBuilder::new(live_items!(from "json_each("));
        list.push_bind(serde_json::to_string(&ids)?)
            .push(") v CROSS JOIN items i ON i.id = v.value")
            .push(live_items!(author));
        list
    } else {
        if query.count {
            let mut count = count_query(collection_id, query.folder);
            page.total = Some(count.build_query_scalar().fetch_one(&mut *tx).await?);
        }
        build_list_query(collection_id, query)?
    };
    let mut bytes = 0;
    {
        let mut rows = list.build_query_as::<LiveRow>().fetch(&mut *tx);
        while let Some(row) = rows.try_next().await.map_err(map_db_err)? {
            if page.items.len() as i64 == query.limit.clamp(1, MAX_PAGE_SIZE)
                || bytes > MAX_PAGE_BYTES
            {
                page.more = true;
                break;
            }
            bytes += row.published_data_json.len();
            page.items.push(row.parse()?);
        }
    }
    watch.done(&mut tx).await?;
    Ok(page)
}

fn json_path(field: &Field) -> Result<String, DbError> {
    validate_field_key(&field.key)?;
    Ok(format!("$.\"{}\"", field.key))
}

/// The JSON that has `field` of the row `l` of `live_items`: its short values,
/// or the item itself where this one is too long to be among them.
fn push_doc(qb: &mut QueryBuilder<Sqlite>, field: &Field) -> Result<(), DbError> {
    qb.push("iif(json_type(l.short_json, ")
        .push_bind(json_path(field)?)
        .push(
            ") = 'object', (SELECT published_data_json FROM items WHERE id = l.item_id),
              l.short_json)",
        );
    Ok(())
}

/// The value of `key` in the row `l` of `live_items`. The path of a field is
/// bound, not interpolated.
fn push_key(qb: &mut QueryBuilder<Sqlite>, key: ItemKey<'_>) -> Result<(), DbError> {
    let sql = match key {
        ItemKey::Slug => "l.slug",
        ItemKey::UpdatedAt => "l.published_at",
        ItemKey::PublishedAt => "l.first_published_at",
        ItemKey::Position => "l.position",
        ItemKey::Field(field) => {
            qb.push("json_extract(");
            push_doc(qb, field)?;
            qb.push(", ").push_bind(json_path(field)?);
            ")"
        }
    };
    qb.push(sql);
    Ok(())
}

/// Whether the order of `key` is one of texts, so that capitals do not count.
fn by_text(key: ItemKey<'_>) -> bool {
    matches!(key, ItemKey::Field(f) if !matches!(f.field_type, FieldType::Number | FieldType::Bool))
}

fn push_value(qb: &mut QueryBuilder<Sqlite>, value: &FilterValue) {
    match value {
        FilterValue::Text(s) => qb.push_bind(s.clone()),
        FilterValue::Number(n) => qb.push_bind(*n),
        // JSON true/false extract as 1/0.
        FilterValue::Bool(b) => qb.push_bind(i64::from(*b)),
    };
}

/// Static SQL for `<lhs> OP ?`. Never built from input.
fn compare_sql(op: FilterOp) -> &'static str {
    match op {
        FilterOp::Ne => " IS NOT ",
        FilterOp::Lt => " < ",
        FilterOp::Lte => " <= ",
        FilterOp::Gt => " > ",
        FilterOp::Gte => " >= ",
        _ => " = ",
    }
}

fn push_filters(qb: &mut QueryBuilder<Sqlite>, query: &ItemQuery<'_>) -> Result<(), DbError> {
    let all = || query.filters.iter().chain(query.any.iter().flatten());
    let related = all().filter(|filter| filter.through.is_some()).count();
    if all().count() > MAX_FILTERS || related > MAX_RELATED || query.any.len() > MAX_FILTERS {
        return Err(DbError::Validation(ValidationError::TooLong("filters")));
    }
    for filter in &query.filters {
        qb.push(" AND ");
        push_filter(qb, filter)?;
    }
    for (at, group) in query.any.iter().enumerate() {
        qb.push(if at == 0 { " AND ((" } else { ") OR (" });
        if group.is_empty() {
            return Err(DbError::Validation(ValidationError::ItemData(
                "a group needs a filter",
            )));
        }
        for (at, filter) in group.iter().enumerate() {
            qb.push(if at == 0 { "" } else { " AND " });
            push_filter(qb, filter)?;
        }
    }
    qb.push(if query.any.is_empty() { "" } else { "))" });
    Ok(())
}

/// The filter is about the item itself, or about one behind a reference. Those
/// that match there are found once, before the items are gone through.
fn push_filter(qb: &mut QueryBuilder<Sqlite>, filter: &ItemFilter<'_>) -> Result<(), DbError> {
    let Some(Through {
        field,
        collection_id,
    }) = filter.through
    else {
        return push_own(qb, filter);
    };
    let several = holds_list(field);
    qb.push(if several {
        "EXISTS (SELECT 1 FROM json_each("
    } else {
        "json_extract("
    });
    push_doc(qb, field)?;
    qb.push(", ").push_bind(json_path(field)?).push(")");
    qb.push(if several { " e WHERE e.value" } else { "" });
    // Written out, since the index of a field is for one collection.
    validate_id(collection_id)?;
    qb.push(" IN (SELECT l.item_id FROM live_items l WHERE l.collection_id = '")
        .push(collection_id)
        .push("' AND ");
    push_own(qb, filter)?;
    qb.push(if several { "))" } else { ")" });
    Ok(())
}

/// The pattern of texts that have `part` in them, for `LIKE … ESCAPE '\'`.
/// Capitals from A to Z do not count there. Asking `instr(lower(…))` finds the
/// same, but makes a new text of every item: threads that get memory and give it
/// back all the time slow each other down to half.
fn containing(part: &str) -> String {
    let mut pattern = String::from("%");
    for c in part.chars() {
        if matches!(c, '%' | '_' | '\\') {
            pattern.push('\\');
        }
        pattern.push(c);
    }
    pattern + "%"
}

fn holds_list(field: &Field) -> bool {
    match field.field_type {
        FieldType::Select => field.options.multiple,
        ty => matches!(
            ty,
            FieldType::MultiRef | FieldType::Gallery | FieldType::Repeater
        ),
    }
}

fn push_own(qb: &mut QueryBuilder<Sqlite>, filter: &ItemFilter<'_>) -> Result<(), DbError> {
    let several = match filter.key {
        ItemKey::Field(field) if holds_list(field) => Some(field),
        _ => None,
    };
    let Some(value) = filter.value.as_ref().filter(|_| filter.op.takes_value()) else {
        if filter.op.takes_value() {
            return Err(DbError::Validation(ValidationError::ItemData(
                "this filter needs a value",
            )));
        }
        // An empty list has no first entry, and an empty text is nothing too.
        let empty = filter.op == FilterOp::Empty;
        qb.push(if empty { "NOT EXISTS (" } else { "EXISTS (" });
        let ItemKey::Field(field) = filter.key else {
            return Err(DbError::Validation(ValidationError::ItemData(
                "this value is never empty",
            )));
        };
        qb.push("SELECT 1 FROM json_each(");
        push_doc(qb, field)?;
        qb.push(", ")
            .push_bind(json_path(field)?)
            .push(") e WHERE e.value IS NOT NULL AND e.value <> '')");
        return Ok(());
    };
    if matches!(value, FilterValue::Text(s) if s.len() > MAX_FILTER_VALUE_LEN) {
        return Err(DbError::Validation(ValidationError::TooLong("filter")));
    }
    if let Some(field) = several {
        // One row for each entry, so "is" finds a tag among several.
        let not = filter.op == FilterOp::Ne;
        qb.push(if not { "NOT EXISTS (" } else { "EXISTS (" });
        qb.push("SELECT 1 FROM json_each(");
        push_doc(qb, field)?;
        qb.push(", ")
            .push_bind(json_path(field)?)
            .push(") e WHERE e.value = ");
        push_value(qb, value);
        qb.push(")");
        return Ok(());
    }
    if filter.op == FilterOp::Contains {
        let FilterValue::Text(part) = value else {
            return Err(DbError::Validation(ValidationError::ItemData(
                "contains needs text",
            )));
        };
        push_key(qb, filter.key)?;
        qb.push(" LIKE ")
            .push_bind(containing(part))
            .push(" ESCAPE '\\'");
        return Ok(());
    }
    if let (ItemKey::Field(field), text) = (
        filter.key,
        match value {
            FilterValue::Text(text) => Some(text.as_str()),
            _ => None,
        },
    ) {
        if field_indexes::fits(field, filter.op, text) {
            qb.push(field_indexes::value(field, "l.")?);
            qb.push(compare_sql(filter.op));
            push_value(qb, value);
            return Ok(());
        }
    }
    // A day stands for all of it.
    let day = matches!(filter.key, ItemKey::Field(f) if f.field_type == FieldType::DateTime)
        && matches!(value, FilterValue::Text(s) if s.len() == 10);
    qb.push(if day { "substr(" } else { "" });
    push_key(qb, filter.key)?;
    qb.push(if day { ", 1, 10)" } else { "" });
    qb.push(compare_sql(filter.op));
    push_value(qb, value);
    Ok(())
}

/// Only what is in the language with this folder. See [`ItemQuery::folder`].
fn push_folder(qb: &mut QueryBuilder<Sqlite>, slug: &str, folder: Option<&str>) {
    match folder {
        None => {}
        Some("") => {
            qb.push(" AND instr(").push(slug).push(", '/') = 0");
        }
        // `0` comes right after `/`.
        Some(folder) => {
            qb.push(" AND ")
                .push(slug)
                .push(" > ")
                .push_bind(format!("{folder}/"));
            qb.push(" AND ")
                .push(slug)
                .push(" < ")
                .push_bind(format!("{folder}0"));
        }
    }
}

/// How many live items there are.
fn count_query(collection_id: &str, folder: Option<&str>) -> QueryBuilder<Sqlite> {
    let mut count = QueryBuilder::new("SELECT count(*) FROM items i ");
    // The language is in the address. SQLite would take an index without it,
    // and read every item.
    if folder.is_some() {
        count.push("INDEXED BY items_published_slug_idx ");
    }
    count.push("WHERE i.published_at IS NOT NULL AND i.collection_id = ");
    count.push_bind(collection_id.to_owned());
    push_folder(&mut count, "i.published_slug", folder);
    count
}

/// Live items in an order that an index has.
fn build_list_query(
    collection_id: &str,
    query: &ItemQuery<'_>,
) -> Result<QueryBuilder<Sqlite>, DbError> {
    let (key, unique) = match query.sort.key {
        ItemKey::Slug => ("i.published_slug", "i.published_slug"),
        ItemKey::UpdatedAt => ("i.published_at", "i.id"),
        ItemKey::PublishedAt => ("i.first_published_at", "i.id"),
        _ => ("i.position", "i.id"),
    };
    let mut qb = QueryBuilder::<Sqlite>::new(live_items!(""));
    qb.push_bind(collection_id);
    push_folder(&mut qb, "i.published_slug", query.folder);
    push_page(&mut qb, query, key, unique)?;
    Ok(qb)
}

/// How many live items match, and the ids of a page of them: one row without
/// an id when there is none. It goes through all of them once.
fn matching_query(
    collection_id: &str,
    query: &ItemQuery<'_>,
) -> Result<QueryBuilder<Sqlite>, DbError> {
    let key = query.sort.key;
    let text = by_text(key);
    let mut qb =
        QueryBuilder::<Sqlite>::new("WITH hits AS MATERIALIZED (SELECT l.item_id, l.slug, ");
    qb.push(if text { "nullif(substr(" } else { "" });
    push_key(&mut qb, key)?;
    if text {
        qb.push(", 1, ").push(SORT_CHARS).push("), '')");
    }
    // Written out, since the index of a field is for one collection.
    validate_id(collection_id)?;
    qb.push(" AS key FROM live_items l WHERE l.collection_id = '")
        .push(collection_id)
        .push("'");
    push_folder(&mut qb, "l.slug", query.folder);
    push_filters(&mut qb, query)?;
    qb.push(
        ") SELECT n.total, h.item_id FROM (SELECT count(*) AS total FROM hits) n
           LEFT JOIN hits h ON 1",
    );
    let (key, unique) = match key {
        ItemKey::Slug => ("h.slug", "h.slug"),
        _ if text => ("h.key COLLATE NOCASE", "h.item_id"),
        _ => ("h.key", "h.item_id"),
    };
    push_page(&mut qb, query, key, unique)?;
    Ok(qb)
}

/// How SQLite would find what matches.
#[cfg(test)]
pub(crate) async fn plan_of(
    pool: &SqlitePool,
    collection_id: &str,
    query: &ItemQuery<'_>,
) -> Result<String, DbError> {
    let ask = matching_query(collection_id, query)?;
    let sql = format!("EXPLAIN QUERY PLAN {}", ask.sql().as_str());
    let steps: Vec<(i64, i64, i64, String)> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .fetch_all(pool)
        .await?;
    Ok(steps.into_iter().map(|step| step.3 + "\n").collect())
}

/// The end of a list: what comes after the cursor, by `key` and then by
/// `unique`, which are SQL for the two.
fn push_page(
    qb: &mut QueryBuilder<Sqlite>,
    query: &ItemQuery<'_>,
    key: &str,
    unique: &str,
) -> Result<(), DbError> {
    let (beyond, dir) = if query.sort.desc {
        (" < ", " DESC")
    } else {
        (" > ", " ASC")
    };
    let by_slug = query.sort.key == ItemKey::Slug;
    let filled = query.sort.key.is_column();
    if let Some(after) = &query.after {
        match &after.value {
            _ if by_slug => gesso_core::languages::validate_item_slug(&after.last)?,
            Some(value) => {
                qb.push(" AND (");
                if !filled {
                    qb.push(key).push(" IS NULL OR ");
                }
                qb.push(key).push(beyond);
                push_value(qb, value);
                qb.push(" OR (").push(key).push(" = ");
                push_value(qb, value);
            }
            None => {
                qb.push(" AND ((").push(key).push(" IS NULL");
            }
        }
        qb.push(" AND ").push(unique).push(beyond);
        qb.push_bind(after.last.clone());
        qb.push(if by_slug { "" } else { "))" });
    }
    qb.push(" ORDER BY ");
    if !by_slug {
        if !filled {
            qb.push(key).push(" IS NULL, ");
        }
        qb.push(key).push(dir).push(", ");
    }
    qb.push(unique).push(dir).push(" LIMIT ");
    // One more tells whether there is a next page.
    qb.push_bind(query.limit.clamp(1, MAX_PAGE_SIZE) + 1);
    Ok(())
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

    #[tokio::test]
    async fn containing_finds_the_very_characters() {
        let pool = test_pool().await;
        let texts = [
            "",
            "a",
            "A",
            "%",
            "_",
            "\\",
            "100% Wool",
            "100 wool",
            "snake_case",
            "snakeXcase",
            "C:\\new",
            "C:new",
            "\\%",
            "É",
            "é",
            "Straße",
            "it's \"so\"",
            "日本語",
            "a%b_c\\d",
        ];
        for text in texts {
            for part in texts {
                let sql = "SELECT instr(lower(?1), lower(?2)) > 0, ?1 LIKE ?3 ESCAPE '\\'";
                let (exactly, found): (bool, bool) = sqlx::query_as(sql)
                    .bind(text)
                    .bind(part)
                    .bind(containing(part))
                    .fetch_one(&pool)
                    .await
                    .unwrap();
                assert_eq!(found, exactly, "{part:?} in {text:?}");
            }
        }
    }

    fn slugs(items: &[PublishedItem]) -> Vec<&str> {
        items.iter().map(|i| i.slug.as_str()).collect()
    }

    fn keyed(key: &str, field_type: FieldType) -> Field {
        Field {
            id: new_id(),
            key: key.into(),
            name: key.into(),
            field_type,
            ..Field::default()
        }
    }

    fn filter(field: &Field, op: FilterOp, value: FilterValue) -> ItemFilter<'_> {
        ItemFilter {
            key: ItemKey::Field(field),
            op,
            value: Some(value),
            through: None,
        }
    }

    fn text(s: &str) -> FilterValue {
        FilterValue::Text(s.into())
    }

    fn after(slug: &str) -> ItemCursor {
        ItemCursor {
            value: Some(text(slug)),
            last: slug.into(),
        }
    }

    #[tokio::test]
    async fn drafts_are_never_listed() {
        let pool = test_pool().await;
        let (_, c) = seed(&pool).await;
        let rank = keyed("rank", FieldType::Number);
        item(&pool, &c, "a", 1, ItemStatus::Published).await;
        item(&pool, &c, "b", 2, ItemStatus::Draft).await;
        item(&pool, &c, "c", 3, ItemStatus::Published).await;
        let q = ItemQuery {
            limit: 50,
            ..ItemQuery::default()
        };
        assert_eq!(
            slugs(&list_items(&pool, &c.id, &q).await.unwrap().items),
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
            after: Some(after("a")),
            filters: vec![filter(&rank, FilterOp::Eq, FilterValue::Number(2.0))],
            limit: 50,
            ..ItemQuery::default()
        };
        assert!(list_items(&pool, &c.id, &q).await.unwrap().items.is_empty());
    }

    #[tokio::test]
    async fn a_language_is_counted_without_reading_the_items() {
        let pool = test_pool().await;
        let (site, posts) = seed(&pool).await;
        let notes = Collection {
            id: new_id(),
            slug: "notes".into(),
            ..posts.clone()
        };
        let notes = collections::create(&pool, notes).await.unwrap();
        assert_eq!(notes.site_id, site.id);
        for (of, slug, status) in [
            (&posts, "a", ItemStatus::Published),
            (&posts, "de", ItemStatus::Published),
            (&posts, "de-luxe", ItemStatus::Published),
            (&posts, "de/a", ItemStatus::Published),
            (&posts, "de/b", ItemStatus::Published),
            (&posts, "pt-br/a", ItemStatus::Published),
            (&posts, "de/draft", ItemStatus::Draft),
            (&posts, "draft", ItemStatus::Draft),
            (&notes, "de/a", ItemStatus::Published),
            (&notes, "b", ItemStatus::Published),
        ] {
            let plain = slug.replace('/', "-in-");
            item(&pool, &posts, &plain, 1, status).await;
            let sql =
                "UPDATE items SET slug = ?1, published_slug = iif(published_at IS NULL, NULL, ?1),
                           collection_id = ?2 WHERE collection_id = ?3 AND slug = ?4";
            let placed = sqlx::query(sql).bind(slug).bind(&of.id);
            let placed = placed.bind(&posts.id).bind(plain);
            placed.execute(&pool).await.unwrap();
        }
        // Only the draft is called something else now.
        let renamed = "UPDATE items SET slug = 'fr/a' WHERE slug = 'a'";
        sqlx::query(renamed).execute(&pool).await.unwrap();
        for (folder, total) in [
            (None, 6),
            (Some(""), 3),
            (Some("de"), 2),
            (Some("pt-br"), 1),
            (Some("fr"), 0),
        ] {
            let query = ItemQuery {
                folder,
                count: true,
                limit: 50,
                ..ItemQuery::default()
            };
            let page = list_items(&pool, &posts.id, &query).await.unwrap();
            assert_eq!(page.total, Some(total), "{folder:?}");
            assert_eq!(page.items.len() as i64, total, "{folder:?}");
        }
        for folder in ["", "de"] {
            let count = count_query(&posts.id, Some(folder));
            let sql = format!("EXPLAIN QUERY PLAN {}", count.sql().as_str());
            let plan: Vec<(i64, i64, i64, String)> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
                .fetch_all(&pool)
                .await
                .unwrap();
            let by = "INDEX items_published_slug_idx (collection_id=?";
            assert!(plan.len() == 1 && plan[0].3.contains(by), "{plan:?}");
        }
    }

    #[tokio::test]
    async fn filters_sort_and_keyset_pages() {
        let pool = test_pool().await;
        let (_, c) = seed(&pool).await;
        for (i, s) in ["a", "b", "c", "d", "e"].iter().enumerate() {
            item(&pool, &c, s, i as i64, ItemStatus::Published).await;
        }
        let rank = keyed("rank", FieldType::Number);
        let title = keyed("title", FieldType::Text);
        let live = keyed("live", FieldType::Bool);
        let q = ItemQuery {
            folder: None,
            filters: vec![filter(&rank, FilterOp::Gte, FilterValue::Number(2.0))],
            any: Vec::new(),
            sort: ItemSort {
                desc: true,
                ..ItemSort::default()
            },
            after: None,
            limit: 2,
            count: true,
        };
        let page = list_items(&pool, &c.id, &q).await.unwrap().items;
        assert_eq!(slugs(&page), ["e", "d"]);
        let q2 = ItemQuery {
            after: Some(after("d")),
            ..q.clone()
        };
        assert_eq!(
            slugs(&list_items(&pool, &c.id, &q2).await.unwrap().items),
            ["c"]
        );

        let q = ItemQuery {
            filters: vec![
                filter(&title, FilterOp::Contains, text("POST B")),
                filter(&live, FilterOp::Eq, FilterValue::Bool(false)),
            ],
            limit: 10,
            ..ItemQuery::default()
        };
        assert_eq!(
            slugs(&list_items(&pool, &c.id, &q).await.unwrap().items),
            ["b"]
        );
    }

    #[tokio::test]
    async fn filter_values_and_keys_are_not_sql() {
        let pool = test_pool().await;
        let (_, c) = seed(&pool).await;
        item(&pool, &c, "a", 1, ItemStatus::Published).await;
        item(&pool, &c, "b", 2, ItemStatus::Draft).await;
        let title = keyed("title", FieldType::Text);
        let forged = keyed("title\") OR 1=1 --", FieldType::Text);
        let q = ItemQuery {
            filters: vec![filter(
                &title,
                FilterOp::Eq,
                text("x' OR status = 'draft' --"),
            )],
            limit: 10,
            ..ItemQuery::default()
        };
        assert!(list_items(&pool, &c.id, &q).await.unwrap().items.is_empty());
        let q = ItemQuery {
            filters: vec![filter(&forged, FilterOp::Eq, text("x"))],
            limit: 10,
            ..ItemQuery::default()
        };
        assert!(matches!(
            list_items(&pool, &c.id, &q).await,
            Err(DbError::Validation(_))
        ));
        let q = ItemQuery {
            after: Some(after("' OR 1=1")),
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
        let (items, _) = items::list(&pool, &c.id, None, None, 10).await.unwrap();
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
        let keys = [
            (ItemKey::Slug, "items_published_slug_idx"),
            (ItemKey::UpdatedAt, "items_published_at_idx"),
            (ItemKey::PublishedAt, "items_first_published_idx"),
        ];
        for ((key, want), desc) in keys.into_iter().flat_map(|k| [(k, false), (k, true)]) {
            for value in [None, Some(5.0)] {
                let after = value.map(|value| ItemCursor {
                    value: Some(FilterValue::Number(value)),
                    last: "b".into(),
                });
                let q = ItemQuery {
                    sort: ItemSort { key, desc },
                    after: after.clone(),
                    limit: 101,
                    ..ItemQuery::default()
                };
                let sql = build_list_query(&c.id, &q).unwrap().into_string();
                let explain = format!("EXPLAIN QUERY PLAN {sql}");
                // The builder's own SQL (static fragments only), prefixed.
                let mut query = sqlx::query(sqlx::AssertSqlSafe(explain)).bind(&c.id);
                if let Some(value) = value {
                    if key != ItemKey::Slug {
                        query = query.bind(value).bind(value);
                    }
                    query = query.bind("b");
                }
                let rows = query.bind(101_i64).fetch_all(&pool).await.unwrap();
                let plan: Vec<String> = rows
                    .iter()
                    .map(|r| r.try_get::<String, _>("detail").unwrap())
                    .collect();
                let plan = plan.join(" | ");
                assert!(plan.contains(want), "{key:?} {after:?}: {plan}");
                assert!(!plan.contains("TEMP B-TREE"), "{key:?} {after:?}: {plan}");
            }
        }
    }

    #[tokio::test]
    async fn every_field_filters_sorts_and_pages() {
        let pool = test_pool().await;
        let (_, c) = seed(&pool).await;
        let several = |key: &str, ty, options: Value| Field {
            options: serde_json::from_value(options).unwrap(),
            ..keyed(key, ty)
        };
        let choices = json!({ "multiple": true, "options": [{ "value": "a" }, { "value": "b" }] });
        let tags = several("tags", FieldType::Select, choices);
        let day = keyed("day", FieldType::DateTime);
        for (i, field) in [&tags, &day].into_iter().enumerate() {
            let field = Field {
                collection_id: c.id.clone(),
                position: 10 + i as i64,
                ..field.clone()
            };
            create_field(&pool, field).await.unwrap();
        }
        for (slug, data) in [
            (
                "a",
                json!({ "title": "banana", "rank": 2, "tags": ["a", "b"], "live": true }),
            ),
            ("b", json!({ "title": "Apple", "rank": 10, "tags": ["b"] })),
            (
                "c",
                json!({ "rank": 2.5, "day": "2026-03-01T22:00:00Z", "tags": [] }),
            ),
            (
                "d",
                json!({ "title": "apple", "day": "2026-03-02T08:00:00Z" }),
            ),
            (
                "e",
                json!({ "title": "Cherry", "rank": 2, "day": "2026-03-02T21:00:00Z" }),
            ),
        ] {
            let item = Item {
                // Two have the same title, and the id decides between them. Of
                // two that are made in the same millisecond, either is first.
                id: format!("01{:0>24}", slug.to_uppercase()),
                collection_id: c.id.clone(),
                slug: slug.into(),
                data: data.as_object().unwrap().clone(),
                status: ItemStatus::Published,
                ..Item::default()
            };
            items::create(&pool, item).await.unwrap();
        }
        let (rank, title) = (
            keyed("rank", FieldType::Number),
            keyed("title", FieldType::Text),
        );
        for (field, op, value, wanted) in [
            (&tags, FilterOp::Eq, Some(text("b")), "ab"),
            (&tags, FilterOp::Ne, Some(text("a")), "bcde"),
            (&tags, FilterOp::Empty, None, "cde"),
            (&title, FilterOp::NotEmpty, None, "abde"),
            (&title, FilterOp::Empty, None, "c"),
            (&rank, FilterOp::Gt, Some(FilterValue::Number(2.0)), "bc"),
            (&day, FilterOp::Eq, Some(text("2026-03-02")), "de"),
            (&day, FilterOp::Lte, Some(text("2026-03-01")), "c"),
            (&day, FilterOp::Gt, Some(text("2026-03-02T08:00:00Z")), "e"),
        ] {
            let filters = vec![ItemFilter {
                key: ItemKey::Field(field),
                op,
                value,
                through: None,
            }];
            let q = ItemQuery {
                filters,
                limit: 10,
                ..ItemQuery::default()
            };
            let ItemPage {
                items: found,
                total,
                ..
            } = list_items(&pool, &c.id, &q).await.unwrap();
            assert_eq!(slugs(&found).concat(), wanted, "{} {op:?}", field.key);
            assert_eq!(total, Some(wanted.len() as i64));
        }

        // Nothing comes last both ways, and no page skips or repeats an item.
        for (field, desc, wanted) in [
            (&title, false, "bdaec"),
            (&title, true, "eadbc"),
            (&rank, false, "aecbd"),
            (&rank, true, "bcead"),
            (&day, false, "cdeab"),
        ] {
            for limit in [1, 2, 3] {
                let sort = ItemSort {
                    key: ItemKey::Field(field),
                    desc,
                };
                let mut q = ItemQuery {
                    sort,
                    limit,
                    ..ItemQuery::default()
                };
                let mut seen = String::new();
                loop {
                    let page = list_items(&pool, &c.id, &q).await.unwrap().items;
                    let Some(last) = page.last() else { break };
                    seen.push_str(&slugs(&page).concat());
                    q.after = Some(ItemCursor {
                        value: sort.key.of(last),
                        last: sort.key.unique(last).to_owned(),
                    });
                }
                assert_eq!(seen, wanted, "{} {limit}", field.key);
            }
        }
    }

    /// One of several groups, and fields of what an item refers to.
    #[tokio::test]
    async fn groups_and_related_items() {
        let pool = test_pool().await;
        let (site, posts) = seed(&pool).await;
        let people = Collection {
            id: new_id(),
            slug: "people".into(),
            name: "People".into(),
            ..posts.clone()
        };
        assert_eq!(people.site_id, site.id);
        let people = collections::create(&pool, people).await.unwrap();
        let refers = |key, ty| {
            let mut field = keyed(key, ty);
            field.options.collection = Some("people".into());
            field
        };
        let (title, city) = (
            keyed("title", FieldType::Text),
            keyed("city", FieldType::Text),
        );
        let age = keyed("age", FieldType::Number);
        let author = refers("author", FieldType::Reference);
        let guests = refers("guests", FieldType::MultiRef);
        for (of, field) in [
            (&people, &city),
            (&people, &age),
            (&posts, &author),
            (&posts, &guests),
        ] {
            let field = Field {
                collection_id: of.id.clone(),
                position: 10,
                ..field.clone()
            };
            create_field(&pool, field).await.unwrap();
        }
        let make = |c: &str, slug: &str, data: Value, status| {
            let item = Item {
                id: new_id(),
                collection_id: c.to_owned(),
                slug: slug.into(),
                data: data.as_object().unwrap().clone(),
                status,
                ..Item::default()
            };
            items::create(&pool, item)
        };
        let add = |c: &str, slug: &str, data| make(c, slug, data, ItemStatus::Published);
        let ana = add(&people.id, "ana", json!({ "city": "Recife", "age": 30 }));
        let ana = ana.await.unwrap().id;
        let bob = add(&people.id, "bob", json!({ "city": "Berlin", "age": 50 }));
        let bob = bob.await.unwrap().id;
        // Not online, so nobody finds out what is in there.
        let eve = json!({ "city": "Recife", "age": 60 });
        let eve = make(&people.id, "eve", eve, ItemStatus::Draft);
        let eve = eve.await.unwrap().id;
        for (slug, data) in [
            (
                "a",
                json!({ "title": "One", "author": ana, "guests": [bob] }),
            ),
            (
                "b",
                json!({ "title": "Two", "author": bob, "guests": [ana, bob] }),
            ),
            ("c", json!({ "title": "Three", "guests": [] })),
            ("d", json!({ "title": "Four", "author": eve })),
        ] {
            add(&posts.id, slug, data).await.unwrap();
        }
        let own = |value| ItemFilter {
            key: ItemKey::Field(&title),
            op: FilterOp::Eq,
            value: Some(text(value)),
            through: None,
        };
        let of = |way, key, op, value| ItemFilter {
            key: ItemKey::Field(key),
            op,
            value: Some(value),
            through: Some(Through {
                field: way,
                collection_id: &people.id,
            }),
        };
        let recife = |way| of(way, &city, FilterOp::Eq, text("Recife"));
        let old = |way| of(way, &age, FilterOp::Gt, FilterValue::Number(40.0));
        for (filters, any, wanted) in [
            (vec![recife(&author)], vec![], "a"),
            (vec![recife(&guests)], vec![], "b"),
            (vec![old(&guests)], vec![], "ab"),
            // Nobody there is not somebody else.
            (
                vec![of(&author, &city, FilterOp::Ne, text("Recife"))],
                vec![],
                "b",
            ),
            (vec![], vec![vec![own("Two")], vec![own("Three")]], "bc"),
            (
                vec![],
                vec![vec![own("Two"), own("Three")], vec![own("Four")]],
                "d",
            ),
            (
                vec![old(&guests)],
                vec![vec![own("Three")], vec![recife(&author)]],
                "a",
            ),
            (vec![own("One")], vec![vec![own("Two")]], ""),
        ] {
            let q = ItemQuery {
                filters,
                any,
                limit: 10,
                ..ItemQuery::default()
            };
            let found = list_items(&pool, &posts.id, &q).await.unwrap();
            assert_eq!(slugs(&found.items).concat(), wanted, "{q:?}");
            assert_eq!(found.total, Some(wanted.len() as i64));
            // Who matches there is asked once and not again for every item.
            let plan = plan_of(&pool, &posts.id, &q).await.unwrap();
            let again = plan.lines().filter(|l| l.contains("CORRELATED LIST"));
            assert_eq!(again.count(), 0, "{plan}");
            let related = q.filters.iter().chain(q.any.iter().flatten());
            let related = related.filter(|f| f.through.is_some()).count();
            assert_eq!(plan.matches("LIST SUBQUERY").count(), related, "{plan}");
        }

        let refused = |filters, any| {
            let q = ItemQuery {
                filters,
                any,
                limit: 10,
                ..ItemQuery::default()
            };
            matching_query(&posts.id, &q).is_err()
        };
        let four: Vec<_> = (0..4).map(|_| recife(&author)).collect();
        assert!(refused(four[..2].to_vec(), vec![four[..2].to_vec()]));
        assert!(!refused(four[..1].to_vec(), vec![four[..2].to_vec()]));
        let own: Vec<_> = (0..5).map(|_| own("One")).collect();
        assert!(refused(own.clone(), vec![own[..4].to_vec()]));
        assert!(!refused(own.clone(), vec![own[..3].to_vec()]));
        assert!(refused(vec![], vec![vec![]]));
    }

    /// Rows of `live_items` that say something else than the items.
    async fn astray(pool: &SqlitePool) -> i64 {
        let sql = "SELECT (SELECT count(*) FROM (SELECT * FROM live_items
                                                 EXCEPT SELECT * FROM live_items_now))
                        + (SELECT count(*) FROM (SELECT * FROM live_items_now
                                                 EXCEPT SELECT * FROM live_items))";
        sqlx::query_scalar(sql).fetch_one(pool).await.unwrap()
    }

    /// What is too long for the short values is found all the same, and what
    /// people do with items reaches the short values.
    #[tokio::test]
    async fn a_question_looks_at_short_values_and_misses_no_long_one() {
        let pool = test_pool().await;
        let (_, c) = seed(&pool).await;
        let title = keyed("title", FieldType::Text);
        let mut ids = Vec::new();
        for (i, long) in [1_usize, 300, 390, 399, 400, 401, 3000].iter().enumerate() {
            let words = format!("{}END", "é".repeat(*long));
            let item = Item {
                id: new_id(),
                collection_id: c.id.clone(),
                slug: format!("s{i}"),
                data: Map::from_iter([("title".to_owned(), json!(words))]),
                status: ItemStatus::Published,
                ..Item::default()
            };
            ids.push(items::create(&pool, item).await.unwrap().id);
        }
        let ask = |op, value: &str, desc| ItemQuery {
            filters: vec![ItemFilter {
                key: ItemKey::Field(&title),
                op,
                value: op.takes_value().then(|| text(value)),
                through: None,
            }],
            sort: ItemSort {
                key: ItemKey::Field(&title),
                desc,
            },
            limit: 10,
            ..ItemQuery::default()
        };
        for q in [
            ask(FilterOp::Contains, "end", false),
            ask(FilterOp::NotEmpty, "", true),
            ask(FilterOp::Gt, "a", false),
        ] {
            let found = list_items(&pool, &c.id, &q).await.unwrap();
            assert_eq!(
                (found.items.len(), found.total),
                (ids.len(), Some(7)),
                "{q:?}"
            );
        }
        assert_eq!(astray(&pool).await, 0);

        // It is the short values that answer: nothing reads all the long ones.
        let end = ask(FilterOp::Contains, "end", false);
        sqlx::query("UPDATE live_items SET short_json = '{\"title\":\"?\"}' WHERE slug < 's3'")
            .execute(&pool)
            .await
            .unwrap();
        let found = list_items(&pool, &c.id, &end).await.unwrap();
        // They begin with the same letters, so their order is that of the ids.
        let mut found = slugs(&found.items);
        found.sort_unstable();
        assert_eq!(found.concat(), "s3s4s5s6");

        let mut tx = crate::begin_immediate(&pool).await.unwrap();
        for (n, id) in ids[..3].iter().enumerate() {
            let mut item = items::get_in(&mut tx, id).await.unwrap().unwrap();
            item.data
                .insert("title".into(), json!(format!("Other {n}")));
            let by = crate::revisions::Author::default();
            items::update_by(&mut tx, &item, &by).await.unwrap();
            publish_item_in(&mut tx, id, Approval::Required)
                .await
                .unwrap();
        }
        unpublish_in(&mut tx, &Target::item(&ids[3])).await.unwrap();
        items::trash_in(&mut tx, &ids[4]).await.unwrap();
        items::delete_in(&mut tx, &ids[5]).await.unwrap();
        let first = [ids[6].clone(), ids[0].clone()];
        items::order_in(&mut tx, &c.id, &first, None).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(astray(&pool).await, 0);
        let found = list_items(&pool, &c.id, &ask(FilterOp::NotEmpty, "", false)).await;
        assert_eq!(slugs(&found.unwrap().items).concat(), "s0s1s2s6");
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
