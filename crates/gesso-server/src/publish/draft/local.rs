//! What a layout of the locations says that some of them have no value for, and
//! what locations wrote in parts of it that a new version takes away.

use super::{Finding, Level};
use crate::http::wire::Res;
use gesso_core::content::value::item_title;
use gesso_core::content::Page;
use gesso_core::local::{is_blank, Parts, PARTS};
use gesso_core::places::names;
use gesso_db::locations::{self, Entry};
use gesso_db::published::PublishedRow;
use gesso_db::targets::Doc;
use gesso_db::{collections, parts, DbError};
use serde_json::{Map, Value};
use sqlx::SqliteConnection;
use std::collections::{BTreeMap, BTreeSet};

/// What texts of a page name, with their blocks, and what is open there.
#[derive(Default)]
struct Look {
    named: BTreeMap<String, BTreeSet<String>>,
    blocks: BTreeSet<String>,
}

impl Look {
    fn at(node: &Value) -> Self {
        let mut out = Self::default();
        out.look(node);
        out
    }

    fn look(&mut self, node: &Value) {
        let id = node.get("id").and_then(Value::as_str).unwrap_or_default();
        self.blocks.insert(id.to_owned());
        if node.get("kind").and_then(Value::as_str) != Some("code") {
            for key in ["text", "label", "href", "alt"] {
                let own = node.get("text").filter(|_| key == "text");
                let text = own.or_else(|| node.get("props")?.get(key));
                for name in text.and_then(Value::as_str).into_iter().flat_map(names) {
                    let on = self.named.entry(name.to_owned()).or_default();
                    on.insert(id.to_owned());
                }
            }
        }
        let children = node.get("children").and_then(Value::as_array);
        for child in children.into_iter().flatten() {
            self.look(child);
        }
    }
}

/// `Shop 1, Shop 2, Shop 3 and 4 more`.
fn some_of(titles: &[String]) -> String {
    let shown = titles.iter().take(3).map(String::as_str);
    let shown: Vec<&str> = shown.collect();
    match titles.len().saturating_sub(shown.len()) {
        0 => shown.join(", "),
        more => format!("{} and {more} more", shown.join(", ")),
    }
}

/// `one` with one location, `many` with several.
fn count(titles: &[String], one: &str, many: &str) -> String {
    match titles.len() {
        1 => format!("1 location {one}"),
        n => format!("{n} locations {many}"),
    }
}

fn nodes(ids: &BTreeSet<String>) -> Vec<String> {
    ids.iter().filter(|id| !id.is_empty()).cloned().collect()
}

pub(super) async fn look(conn: &mut SqliteConnection, doc: &Doc) -> Res<Vec<Finding>> {
    let site = match doc {
        Doc::Page(page) => &page.site_id,
        Doc::Item { site_id, .. } => site_id,
    };
    let Some((id, _)) = locations::site_in(conn, site).await? else {
        return Ok(Vec::new());
    };
    let Some(collection) = collections::get_in(conn, &id).await? else {
        return Ok(Vec::new());
    };
    let title_field = collection.title_field.as_deref();
    let fields = collections::list_fields_on(conn, &id).await?;
    let known = |name: &str| name != PARTS && fields.iter().any(|field| field.key == name);
    let title_of = |entry: &Entry| item_title(title_field, &entry.data, &entry.slug);
    match doc {
        Doc::Item { item, .. } if item.collection_id == id => {
            let Some(layout) = &collection.template_page_id else {
                return Ok(Vec::new());
            };
            let Some(live) = published(conn, site, layout).await? else {
                return Ok(Vec::new());
            };
            let mut lacks = Look::at(&live).named;
            lacks.retain(|name, _| known(name) && is_blank(item.data.get(name)));
            let one = |name: &String| {
                let message = format!(
                    "The page has a text with {{{name}}}, and this location has no value for it. The line is left out."
                );
                Finding::new(Level::Warn, "local_value", TITLE, message).fields(vec![name.clone()])
            };
            Ok(lacks.keys().map(one).collect())
        }
        Doc::Item { .. } => Ok(Vec::new()),
        Doc::Page(page) => {
            let now = tree_of(conn, page).await?;
            let now = Look::at(&now);
            let lists = locations::lists_in(conn, site).await?;
            let mut lays = collection.template_page_id.as_ref() == Some(&page.id);
            let is_layout = lays;
            for list in lists.iter().filter(|list| list.own_pages) {
                let of = collections::get_in(conn, &list.collection).await?;
                lays |= of.is_some_and(|of| of.template_page_id.as_ref() == Some(&page.id));
            }
            let named = now.named.iter().filter(|(name, _)| known(name));
            if !lays {
                let one = |(name, on): (&String, &BTreeSet<String>)| {
                    let message = format!(
                        "{{{name}}} is a value of a location, and this page belongs to none. The line is left out."
                    );
                    Finding::new(Level::Warn, "local_value", TITLE, message).nodes(nodes(on))
                };
                return Ok(named.map(one).collect());
            }
            let mut all = locations::entries_in(conn, &id).await?;
            all.retain(|entry| entry.live);
            let mut out = Vec::new();
            for (name, on) in named {
                let lack = all.iter().filter(|entry| is_blank(entry.data.get(name)));
                let lack: Vec<String> = lack.map(title_of).collect();
                if !lack.is_empty() {
                    let who = count(&lack, "has no value", "have no value");
                    let some = some_of(&lack);
                    let message =
                        format!("{who} for {{{name}}}: {some}. The line is left out there.");
                    let found = Finding::new(Level::Warn, "local_value", TITLE, message);
                    out.push(found.nodes(nodes(on)));
                }
            }
            if is_layout {
                let live = published(conn, site, &page.id).await?;
                if let Some(live) = live {
                    out.extend(taken_away(&live, &now, &all, &title_of));
                }
            }
            Ok(out)
        }
    }
}

const TITLE: &str = "Locations";

/// What locations have in places and free parts that visitors see now and that
/// this version no longer has.
fn taken_away(
    live: &Value,
    now: &Look,
    all: &[Entry],
    title_of: &dyn Fn(&Entry) -> String,
) -> Vec<Finding> {
    let gone: BTreeSet<String> = Look::at(live).blocks;
    let gone: BTreeSet<&String> = gone.difference(&now.blocks).collect();
    let (mut added, mut own) = (Vec::new(), Vec::new());
    for entry in all.iter().filter(|_| !gone.is_empty()) {
        let parts = Parts::of(&entry.data);
        if parts.added.iter().any(|section| gone.contains(&section.at)) {
            added.push(title_of(entry));
        }
        if parts.own.keys().any(|block| gone.contains(block)) {
            own.push(title_of(entry));
        }
    }
    let mut out = Vec::new();
    if !added.is_empty() {
        let who = count(&added, "has", "have");
        let some = some_of(&added);
        let message = format!("{who} something in a place that this version no longer has: {some}. It is kept, but visitors do not see it.");
        out.push(Finding::new(Level::Warn, "local_added", TITLE, message));
    }
    if !own.is_empty() {
        let who = count(&own, "has its own words", "have their own words");
        let some = some_of(&own);
        let message = format!("{who} in a part that this version no longer has: {some}. They are kept, but visitors do not see them.");
        out.push(Finding::new(Level::Warn, "local_own", TITLE, message));
    }
    out
}

/// A draft with its shared parts.
async fn tree_of(conn: &mut SqliteConnection, page: &Page) -> Res<Value> {
    let mut row = super::as_row(page)?;
    parts::place_in(
        conn,
        &page.site_id,
        std::iter::once(&mut row),
        parts::Version::Next,
    )
    .await?;
    with_settings(&row)
}

/// What a block says beside its text is stored apart from the tree.
fn with_settings(row: &PublishedRow) -> Res<Value> {
    let tree: Value = serde_json::from_str(&row.tree_json).map_err(DbError::from)?;
    let seo: Map<String, Value> = serde_json::from_str(&row.seo_json).map_err(DbError::from)?;
    Ok(gesso_core::changes::merge_extras_into_tree(&tree, &seo))
}

/// What visitors have, with its shared parts.
pub(crate) async fn published(
    conn: &mut SqliteConnection,
    site: &str,
    page: &str,
) -> Res<Option<Value>> {
    let row: Option<(String, String, String)> = sqlx::query_as(
        "SELECT title, published_tree_json, coalesce(published_seo_json, '{}') FROM pages
         WHERE id = ? AND deleted_at IS NULL AND published_tree_json IS NOT NULL",
    )
    .bind(page)
    .fetch_optional(&mut *conn)
    .await
    .map_err(DbError::from)?;
    let Some((title, tree_json, seo_json)) = row else {
        return Ok(None);
    };
    let mut row = PublishedRow {
        id: page.to_owned(),
        site_id: site.to_owned(),
        slug: String::new(),
        title,
        tree_json,
        seo_json,
        published_at: 0,
    };
    parts::place_in(conn, site, std::iter::once(&mut row), parts::Version::Live).await?;
    Ok(Some(with_settings(&row)?))
}
