//! Shared parts: sections that several pages show. A part is a row of `pages`
//! with an own draft, history and live version, and without an address. See
//! [`gesso_core::parts`] for how a page refers to one.

use crate::published::{PublishedPage, PublishedRow};
use crate::standing::{page_changed, standing_columns, standing_joins, Standing};
use crate::usage::{self, Usage};
use crate::{pages, DbError, Right};
use gesso_core::changes::merge_extras_into_tree;
use gesso_core::content::{new_id, part_slug, Node, Page};
use gesso_core::parts::{self, Parts};
use serde_json::{Map, Value};
use sqlx::SqliteConnection;
use std::collections::BTreeSet;

/// Parts one site can have.
pub const MAX_PARTS: i64 = 200;

/// Which version of a part to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Version {
    /// What visitors get.
    Live,
    /// The live one, and the draft of a part that was never published: a page
    /// can only be published together with it.
    Next,
    /// What the editor works on.
    Draft,
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Summary {
    pub id: String,
    pub title: String,
    pub revision: i64,
    pub updated_at: i64,
    pub published_at: Option<i64>,
    /// Like that of a page.
    #[sqlx(flatten)]
    pub standing: Standing,
}

/// Every part of a site that is not in the trash, by name.
pub async fn list_in(conn: &mut SqliteConnection, site_id: &str) -> Result<Vec<Summary>, DbError> {
    Ok(sqlx::query_as(concat!(
        "SELECT p.id, p.title, p.revision, p.updated_at, p.published_at, ",
        standing_columns!("p", page_changed!()),
        " FROM pages p",
        standing_joins!("p"),
        "WHERE p.site_id = ? AND p.page_kind = 'part' AND p.deleted_at IS NULL
         ORDER BY p.title COLLATE NOCASE, p.id",
    ))
    .bind(site_id)
    .fetch_all(conn)
    .await?)
}

/// Store a new part as a draft.
pub async fn create_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    title: &str,
    tree: Node,
    seo: Map<String, Value>,
    right: Right<'_>,
) -> Result<Page, DbError> {
    let id = new_id();
    let page = Page {
        slug: part_slug(&id),
        id,
        site_id: site_id.to_owned(),
        title: title.to_owned(),
        tree,
        seo,
        updated_at: 0,
    };
    store_in(conn, page, right).await
}

/// [`create_in`] for a part that has its id already.
pub async fn store_in(
    conn: &mut SqliteConnection,
    page: Page,
    right: Right<'_>,
) -> Result<Page, DbError> {
    let have: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pages WHERE site_id = ? AND page_kind = 'part' AND deleted_at IS NULL",
    )
    .bind(&page.site_id)
    .fetch_one(&mut *conn)
    .await?;
    if have >= MAX_PARTS {
        return Err(refused(format!(
            "A site can have {MAX_PARTS} shared parts."
        )));
    }
    let page = pages::create_in(conn, page, right).await?;
    sqlx::query("UPDATE pages SET page_kind = 'part' WHERE id = ?")
        .bind(&page.id)
        .execute(conn)
        .await?;
    Ok(page)
}

fn refused(message: String) -> DbError {
    DbError::Refused {
        field: "part",
        message,
    }
}

/// Whether a draft may hold the parts it holds: `before` is what is stored now.
/// A part of another site or one that is gone cannot be added, and none can go
/// into a part. What is stored already may stay.
pub(crate) async fn check_in(
    conn: &mut SqliteConnection,
    page: &Page,
    before: Option<&Page>,
) -> Result<(), DbError> {
    let mut added = parts::used(&page.tree, &page.seo);
    if added.is_empty() {
        return Ok(());
    }
    if let Some(before) = before {
        for old in parts::used(&before.tree, &before.seo) {
            added.remove(&old);
        }
    }
    if added.is_empty() {
        return Ok(());
    }
    if page.is_part() {
        return Err(refused(
            "A shared part cannot stand inside another one.".into(),
        ));
    }
    for id in added {
        match look_up(conn, &page.site_id, &id).await? {
            Some(part) if !part.trashed => {}
            gone => return Err(refused(missing(gone.as_ref()))),
        }
    }
    Ok(())
}

/// A part that a page refers to.
#[derive(sqlx::FromRow)]
struct Found {
    title: String,
    trashed: bool,
    live: bool,
}

async fn look_up(
    conn: &mut SqliteConnection,
    site: &str,
    id: &str,
) -> Result<Option<Found>, DbError> {
    Ok(sqlx::query_as(
        "SELECT title, deleted_at IS NOT NULL AS trashed, published_at IS NOT NULL AS live
         FROM pages WHERE id = ? AND site_id = ? AND page_kind = 'part'",
    )
    .bind(id)
    .bind(site)
    .fetch_optional(conn)
    .await?)
}

fn missing(part: Option<&Found>) -> String {
    match part {
        Some(part) => format!(
            "The shared part “{}” is in the trash. Bring it back first.",
            part.title
        ),
        None => "This shared part does not exist any more.".into(),
    }
}

/// Whether visitors would find every part of a version that is about to go
/// online again. They could not say what is missing.
pub(crate) async fn check_live(
    conn: &mut SqliteConnection,
    site: &str,
    tree: &Node,
    seo: &Map<String, Value>,
) -> Result<(), DbError> {
    for id in parts::used(tree, seo) {
        match look_up(conn, site, &id).await? {
            Some(part) if part.live && !part.trashed => {}
            Some(part) if !part.trashed => {
                return Err(refused(format!(
                    "The old version shows the shared part “{}”, which is not online. Publish it first.",
                    part.title
                )));
            }
            gone => return Err(refused(missing(gone.as_ref()))),
        }
    }
    Ok(())
}

/// Where a part stands, in drafts and on the site.
pub async fn uses(conn: &mut SqliteConnection, site: &str, id: &str) -> Result<Usage, DbError> {
    usage::find(conn, usage::Target::Part { site, id }).await
}

/// A part that something shows cannot be deleted: it would leave a gap.
pub(crate) async fn check_unused(conn: &mut SqliteConnection, id: &str) -> Result<(), DbError> {
    let site: Option<String> =
        sqlx::query_scalar("SELECT site_id FROM pages WHERE id = ? AND page_kind = 'part'")
            .bind(id)
            .fetch_optional(&mut *conn)
            .await?;
    let Some(site) = site else {
        return Ok(());
    };
    let used = uses(conn, &site, id).await?;
    if used.is_empty() {
        return Ok(());
    }
    Err(refused(format!(
        "This part is still used in {}. Remove it there first, or use it there as a normal section.",
        used.summary()
    )))
}

/// The parts with these ids, and those that stand in them.
pub async fn load_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    ids: BTreeSet<String>,
    version: Version,
) -> Result<Parts, DbError> {
    let mut out = Parts::new();
    let mut next = ids;
    while !next.is_empty() {
        let list = serde_json::to_string(&next)?;
        let rows: Vec<Stored> = sqlx::query_as(
            "SELECT id, published_tree_json, published_seo_json, tree_json, seo_json FROM pages
             WHERE id IN (SELECT value FROM json_each(?)) AND site_id = ? AND page_kind = 'part'
               AND deleted_at IS NULL",
        )
        .bind(list)
        .bind(site_id)
        .fetch_all(&mut *conn)
        .await?;
        let mut inner = BTreeSet::new();
        for (id, live_tree, live_seo, tree, seo) in rows {
            let live = live_tree.zip(live_seo);
            let shown = match version {
                Version::Live => live,
                Version::Next => live.or(Some((tree, seo))),
                Version::Draft => Some((tree, seo)),
            };
            let Some((tree, seo)) = shown else { continue };
            let seo: Map<String, Value> = serde_json::from_str(&seo)?;
            let tree = merge_extras_into_tree(&serde_json::from_str(&tree)?, &seo);
            parts::used_in(&tree, &mut inner);
            out.insert(id, tree);
        }
        next = inner
            .into_iter()
            .filter(|id| !out.contains_key(id))
            .collect();
    }
    Ok(out)
}

/// Tree and SEO settings of the live version, if there is one, and of the draft.
type Stored = (String, Option<String>, Option<String>, String, String);

fn read(row: &PublishedRow) -> Result<Option<PublishedPage>, DbError> {
    if !parts::mentions(&row.seo_json) {
        return Ok(None);
    }
    row.parse().map(Some)
}

/// Put the parts in their places in every row that has some. Everything after
/// this, from the hash of a page to the pictures it needs, sees the whole page.
pub async fn place_in<'r>(
    conn: &mut SqliteConnection,
    site_id: &str,
    rows: impl Iterator<Item = &'r mut PublishedRow>,
    version: Version,
) -> Result<(), DbError> {
    let mut found = Vec::new();
    let mut ids = BTreeSet::new();
    for row in rows {
        let Some(page) = read(row)? else { continue };
        let mut own = BTreeSet::new();
        parts::used_in(&merge_extras_into_tree(&page.tree, &page.seo), &mut own);
        if !own.is_empty() {
            ids.extend(own);
            found.push((row, page));
        }
    }
    if found.is_empty() {
        return Ok(());
    }
    let parts = load_in(conn, site_id, ids, version).await?;
    for (row, page) in found {
        row.tree_json = serde_json::to_string(&parts::expand(&page.tree, &page.seo, &parts))?;
    }
    Ok(())
}

/// A tree that has its properties in place, with its parts.
pub async fn placed(
    conn: &mut SqliteConnection,
    site_id: &str,
    tree: &Value,
    version: Version,
) -> Result<Value, DbError> {
    let mut ids = BTreeSet::new();
    parts::used_in(tree, &mut ids);
    if ids.is_empty() {
        return Ok(tree.clone());
    }
    let parts = load_in(conn, site_id, ids, version).await?;
    Ok(parts::expand(tree, &Map::new(), &parts))
}

/// [`place_in`] for one page.
pub async fn place_one(
    conn: &mut SqliteConnection,
    page: &mut PublishedPage,
    version: Version,
) -> Result<(), DbError> {
    let mut ids = BTreeSet::new();
    let tree = merge_extras_into_tree(&page.tree, &page.seo);
    parts::used_in(&tree, &mut ids);
    if !ids.is_empty() {
        let parts = load_in(conn, &page.site_id, ids, version).await?;
        page.tree = parts::expand(&page.tree, &page.seo, &parts);
    }
    Ok(())
}
