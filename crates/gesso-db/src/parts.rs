//! Shared parts: sections that several pages show. A part is a row of `pages`
//! with an own draft, history and live version, and without an address. See
//! [`gesso_core::parts`] for how a page refers to one.

use crate::published::{PublishedPage, PublishedRow};
use crate::standing::{page_changed, standing_columns, standing_joins, Standing};
use crate::translations::{language_of, Spoken};
use crate::usage::{self, Usage};
use crate::{pages, DbError, Right};
use futures_util::TryStreamExt;
use gesso_core::changes::{merge_extras_into_tree, part_tree};
use gesso_core::content::{new_id, part_slug, Node, Page};
use gesso_core::parts::{self, Nesting, Parts, Refused, MAX_NESTED};
use serde_json::{Map, Value};
use sqlx::SqliteConnection;
use std::collections::{BTreeMap, BTreeSet, HashMap};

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
           AND p.id NOT IN (SELECT target_id FROM translations WHERE original_id IS NOT NULL)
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
/// A part of another site or one that is gone cannot be added, and none can come
/// to stand in itself. What is stored already may stay.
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
    for id in added {
        match look_up(conn, &page.site_id, &id).await? {
            Some(part) if !part.trashed => {}
            gone => return Err(refused(missing(gone.as_ref()))),
        }
    }
    if page.is_part() {
        check_nesting(conn, page).await?;
    }
    Ok(())
}

/// Whether parts still come to an end with this version of one of them. What is
/// online counts beside the drafts: either can be what visitors get next.
async fn check_nesting(conn: &mut SqliteConnection, page: &Page) -> Result<(), DbError> {
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT id, tree_json, seo_json FROM pages
           WHERE site_id = ?1 AND page_kind = 'part' AND instr(seo_json, '\"part\"') > 0
         UNION ALL SELECT id, published_tree_json, published_seo_json FROM pages
           WHERE site_id = ?1 AND page_kind = 'part' AND published_at IS NOT NULL
             AND instr(published_seo_json, '\"part\"') > 0",
    )
    .bind(&page.site_id)
    .fetch_all(&mut *conn)
    .await?;
    let mut nesting = Nesting::new();
    for (id, tree, seo) in rows {
        let inside = parts::used(&serde_json::from_str(&tree)?, &serde_json::from_str(&seo)?);
        nesting.entry(id).or_default().extend(inside);
    }
    let own = parts::used(&page.tree, &page.seo);
    nesting.entry(page.id.clone()).or_default().extend(own);
    match parts::check_nesting(&nesting, &page.id) {
        Ok(()) => Ok(()),
        Err(Refused::TooDeep) => Err(refused(format!(
            "Shared parts can stand in each other {MAX_NESTED} deep, and this would be one more."
        ))),
        Err(Refused::Circle(id)) if id == page.id => {
            Err(refused("A shared part cannot stand in itself.".into()))
        }
        Err(Refused::Circle(id)) => {
            let title = look_up(conn, &page.site_id, &id).await?;
            let title = title.map_or_else(String::new, |part| part.title);
            Err(refused(format!(
                "“{title}” shows “{}” already, so it cannot stand in it.",
                page.title
            )))
        }
    }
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
pub(crate) async fn check_live(conn: &mut SqliteConnection, page: &Page) -> Result<(), DbError> {
    let site = &page.site_id;
    let used = parts::used(&page.tree, &page.seo);
    if page.is_part() && !used.is_empty() {
        check_nesting(conn, page).await?;
    }
    check_size(conn, page).await?;
    for id in used {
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

/// Whether visitors would get everything of this page once it is online, and of
/// the pages that show it if it is a part. A few small parts in each other can
/// make a page larger than one can be, and the rest of it would be missing.
pub async fn check_size(conn: &mut SqliteConnection, page: &Page) -> Result<(), DbError> {
    let used = parts::used(&page.tree, &page.seo);
    if !used.is_empty() {
        let all = load_in(conn, &page.site_id, used, Version::Next).await?;
        let tree = serde_json::to_value(&page.tree)?;
        if let Some(most) = parts::too_large(&tree, &page.seo, &all) {
            return Err(too_large(conn, &page.site_id, &page.title, most).await?);
        }
    }
    if page.is_part() {
        check_places(conn, page).await?;
    }
    Ok(())
}

/// [`check_size`] for the public pages that get this version of a part. One that
/// was too large before does not keep the part from being published.
async fn check_places(conn: &mut SqliteConnection, part: &Page) -> Result<(), DbError> {
    let site = &part.site_id;
    let live: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM pages WHERE site_id = ? AND page_kind = 'part' AND published_at IS NOT NULL",
    )
    .bind(site)
    .fetch_all(&mut *conn)
    .await?;
    let before = load_in(conn, site, live.into_iter().collect(), Version::Live).await?;
    let mut after = before.clone();
    let tree = part_tree(&serde_json::to_value(&part.tree)?, &part.seo);
    after.insert(part.id.clone(), tree);
    let (was, is) = (
        parts::size_of(&part.id, &before),
        parts::size_of(&part.id, &after),
    );
    if is.0 <= was.0 && is.1 <= was.1 {
        return Ok(());
    }
    // The part, and those that it stands in.
    let mut shows = BTreeSet::from([part.id.clone()]);
    for _ in 1..MAX_NESTED {
        for (id, tree) in &after {
            let mut inside = BTreeSet::new();
            parts::used_in(tree, &mut inside);
            if !inside.is_disjoint(&shows) {
                shows.insert(id.clone());
            }
        }
    }
    let mut found = None;
    {
        let mut pages = sqlx::query_as::<_, (String, String, String)>(
            "SELECT published_title, published_tree_json, published_seo_json FROM pages
             WHERE site_id = ? AND page_kind <> 'part' AND published_at IS NOT NULL
               AND deleted_at IS NULL AND instr(published_seo_json, '\"part\"') > 0",
        )
        .bind(site)
        .fetch(&mut *conn);
        while let Some((title, tree, seo)) = pages.try_next().await? {
            if !shows.iter().any(|id| seo.contains(id.as_str())) {
                continue;
            }
            let (tree, seo) = (serde_json::from_str(&tree)?, serde_json::from_str(&seo)?);
            if let Some(most) = parts::too_large(&tree, &seo, &after) {
                if parts::too_large(&tree, &seo, &before).is_none() {
                    found = Some((title, most));
                    break;
                }
            }
        }
    }
    match found {
        Some((title, most)) => Err(too_large(conn, site, &title, most).await?),
        None => Ok(()),
    }
}

async fn too_large(
    conn: &mut SqliteConnection,
    site: &str,
    title: &str,
    (part, times): (String, usize),
) -> Result<DbError, DbError> {
    let part = look_up(conn, site, &part).await?;
    let part = part.map_or_else(String::new, |part| part.title);
    Ok(refused(format!(
        "“{title}” is larger than a page can be, with everything that its shared parts put on it. Most of it comes from “{part}” ({times}×). Take some of it out first."
    )))
}

/// Where a part stands itself, in drafts and on the site.
pub async fn uses(conn: &mut SqliteConnection, site: &str, id: &str) -> Result<Usage, DbError> {
    usage::find(conn, usage::Target::Part { site, id }).await
}

/// [`uses`], and everything that shows it through another part.
pub async fn reach(conn: &mut SqliteConnection, site: &str, id: &str) -> Result<Usage, DbError> {
    let mut all = uses(conn, site, id).await?;
    let mut at = 0;
    while let Some(place) = all.places.get(at).cloned() {
        at += 1;
        if place.kind != "part" {
            continue;
        }
        for mut outer in uses(conn, site, &place.id).await?.places {
            outer.live &= place.live;
            outer.trashed |= place.trashed;
            let same = |known: &&mut usage::Place| {
                (known.kind, &known.id, &known.title) == (outer.kind, &outer.id, &outer.title)
            };
            match all.places.iter_mut().find(same) {
                Some(known) => {
                    known.live |= outer.live;
                    known.draft |= outer.draft;
                    known.trashed &= outer.trashed;
                }
                None if outer.id != id => all.places.push(outer),
                None => {}
            }
        }
    }
    Ok(all)
}

/// Every part that visitors need for this draft, those in other parts included.
pub async fn needed_in(
    conn: &mut SqliteConnection,
    page: &Page,
) -> Result<BTreeSet<String>, DbError> {
    let used = parts::used(&page.tree, &page.seo);
    if used.is_empty() {
        return Ok(used);
    }
    let all = load_in(conn, &page.site_id, used, Version::Next).await?;
    Ok(all.into_keys().collect())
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

/// What stands for these parts in the language `lang`. One that is not online
/// there yet does not, except among drafts.
async fn in_language(
    conn: &mut SqliteConnection,
    lang: &str,
    ids: &BTreeSet<String>,
    version: Version,
) -> Result<HashMap<String, String>, DbError> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT o.target_id, t.target_id FROM json_each(?1) v
         CROSS JOIN translations t ON t.target_id = v.value
         CROSS JOIN translations o ON o.group_id = t.group_id AND o.lang = ?2
         CROSS JOIN pages p ON p.id = o.target_id
         WHERE o.target_id <> t.target_id AND p.deleted_at IS NULL
           AND (?3 OR p.published_at IS NOT NULL)",
    )
    .bind(serde_json::to_string(ids)?)
    .bind(lang)
    .bind(version == Version::Draft)
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().collect())
}

/// [`load_for`] in the main language.
pub async fn load_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    ids: BTreeSet<String>,
    version: Version,
) -> Result<Parts, DbError> {
    load_for(conn, site_id, None, ids, version).await
}

/// The parts with these ids, and those that stand in them. With a language,
/// the version in that language stands under the id of the one that was asked
/// for.
pub async fn load_for(
    conn: &mut SqliteConnection,
    site_id: &str,
    lang: Option<&str>,
    ids: BTreeSet<String>,
    version: Version,
) -> Result<Parts, DbError> {
    let mut out = Parts::new();
    let mut next = ids;
    while !next.is_empty() {
        let mut stands_for = match lang {
            Some(lang) => in_language(conn, lang, &next, version).await?,
            None => HashMap::new(),
        };
        for (same, id) in &stands_for {
            next.remove(id);
            next.insert(same.clone());
        }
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
            let tree = part_tree(&serde_json::from_str(&tree)?, &seo);
            parts::used_in(&tree, &mut inner);
            out.insert(stands_for.remove(&id).unwrap_or(id), tree);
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
    for row in rows {
        let Some(page) = read(row)? else { continue };
        let mut own = BTreeSet::new();
        parts::used_in(&merge_extras_into_tree(&page.tree, &page.seo), &mut own);
        if !own.is_empty() {
            found.push((row, page, own));
        }
    }
    if found.is_empty() {
        return Ok(());
    }
    let spoken = Spoken::load_in(conn, site_id).await?;
    let lang_of = |page: &PublishedPage| {
        let spoken = spoken.as_ref();
        spoken.map(|spoken| spoken.of(&page.id, &page.slug).to_owned())
    };
    let mut by: BTreeMap<Option<String>, Vec<_>> = BTreeMap::new();
    for one in found {
        by.entry(lang_of(&one.1)).or_default().push(one);
    }
    for (lang, found) in by {
        let ids = found.iter().flat_map(|(.., own)| own.iter().cloned());
        let parts = load_for(conn, site_id, lang.as_deref(), ids.collect(), version).await?;
        for (row, page, _) in found {
            row.tree_json = serde_json::to_string(&parts::expand(&page.tree, &page.seo, &parts))?;
        }
    }
    Ok(())
}

/// A tree that has its properties in place, with its parts, for the page with
/// this id and slug.
pub async fn placed(
    conn: &mut SqliteConnection,
    site_id: &str,
    (id, slug): (&str, &str),
    tree: &Value,
    version: Version,
) -> Result<Value, DbError> {
    let mut ids = BTreeSet::new();
    parts::used_in(tree, &mut ids);
    if ids.is_empty() {
        return Ok(tree.clone());
    }
    let lang = language_of(conn, site_id, id, slug).await?;
    let parts = load_for(conn, site_id, lang.as_deref(), ids, version).await?;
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
        let lang = language_of(conn, &page.site_id, &page.id, &page.slug).await?;
        let parts = load_for(conn, &page.site_id, lang.as_deref(), ids, version).await?;
        page.tree = parts::expand(&page.tree, &page.seo, &parts);
    }
    Ok(())
}
