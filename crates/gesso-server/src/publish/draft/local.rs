//! What a layout of the locations says that some of them have no value for, and
//! what locations wrote in parts of it that a new version takes away.

use super::{Finding, Level};
use crate::http::wire::Res;
use crate::locations::Clocks;
use gesso_core::content::value::item_title;
use gesso_core::content::{address, Collection, Page};
use gesso_core::local::{is_blank, is_on, Act, Parts, PARTS};
use gesso_core::places::{names, Spot};
use gesso_db::locations::{self, Change, Entry, Setup};
use gesso_db::published::PublishedRow;
use gesso_db::targets::Doc;
use gesso_db::{addresses, collections, parts, DbError};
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

/// `Shop 1, Shop 2, Shop 3, …`. Beside it stands how many there are, so that
/// the sentence around it is the same in every language.
fn some_of(titles: &[String]) -> String {
    let shown: Vec<&str> = titles.iter().take(3).map(String::as_str).collect();
    let more = if titles.len() > shown.len() {
        ", …"
    } else {
        ""
    };
    format!("{}{more}", shown.join(", "))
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
            let mut out = taken_pages(conn, &collection, item).await?;
            out.extend(bare(&item.data));
            let mut lacks = Look::at(&live).named;
            lacks.retain(|name, _| known(name) && is_blank(item.data.get(name)));
            let one = |name: &String| {
                let message = format!(
                    "The page has a text with {{{name}}}, and this location has no value for it. The line is left out."
                );
                Finding::new(Level::Warn, "local_value", TITLE, message).fields(vec![name.clone()])
            };
            out.extend(lacks.keys().map(one));
            Ok(out)
        }
        Doc::Item { item, .. } => Ok(price_of_many(conn, site, &id, item, &title_of).await?),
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
                let mut out: Vec<Finding> = named.map(one).collect();
                out.extend(page_of_location(conn, &collection, page, &title_of).await?);
                return Ok(out);
            }
            let mut all = locations::entries_in(conn, &id).await?;
            all.retain(|entry| entry.live);
            let mut out = Vec::new();
            for (name, on) in named {
                let lack = all.iter().filter(|entry| is_blank(entry.data.get(name)));
                let lack: Vec<String> = lack.map(title_of).collect();
                if !lack.is_empty() {
                    let (n, some) = (lack.len(), some_of(&lack));
                    let message = format!("Locations without a value for {{{name}}}: {n} ({some}). The line is left out there.");
                    let found = Finding::new(Level::Warn, "local_value", TITLE, message);
                    out.push(found.nodes(nodes(on)));
                }
            }
            if is_layout {
                let live = published(conn, site, &page.id).await?;
                if let Some(live) = live {
                    out.extend(taken_away(&live, &now, &all, &title_of));
                    let changes = running_in(conn, site).await?;
                    out.extend(hides_changes(&live, &now, &changes));
                }
                let few = locations::trying_in(conn, &page.id).await?;
                let few = all.iter().filter(|entry| few.contains(&entry.id));
                let few: Vec<String> = few.map(title_of).collect();
                if !few.is_empty() {
                    let (n, some) = (few.len(), some_of(&few));
                    let message = format!("Locations that try an earlier draft of this layout: {n} ({some}). Their trial ends, and they get this version like all the others.");
                    out.push(Finding::new(Level::Note, "local_trial", TITLE, message));
                }
            }
            Ok(out)
        }
    }
}

const TITLE: &str = "Locations";

/// A change for many, for a link to it.
#[derive(serde::Serialize)]
pub(super) struct Many {
    id: String,
    title: String,
}

impl Many {
    fn of(change: &Change) -> Self {
        Self {
            id: change.id.clone(),
            title: change.title.clone(),
        }
    }
}

/// Changes for many that count now or begin later.
async fn running_in(conn: &mut SqliteConnection, site: &str) -> Res<Vec<Change>> {
    if !locations::on_in(conn, site).await? {
        return Ok(Vec::new());
    }
    let zone = gesso_db::sites::zone_in(conn, site).await?;
    // A day later it is over on every clock.
    let clock = zone.local_ms(gesso_db::now_ms() - 26 * 3_600_000);
    let mut all = locations::changes_in(conn, site, false).await?;
    all.retain(|change| change.ends.as_ref().is_none_or(|ends| *ends > clock));
    Ok(all)
}

/// Sections and words of head office for many that this version of the layout
/// has no place for any more. They would stay in the list as if they counted.
fn hides_changes(live: &Value, now: &Look, changes: &[Change]) -> Option<Finding> {
    let gone: BTreeSet<String> = Look::at(live).blocks;
    let gone: BTreeSet<&String> = gone.difference(&now.blocks).collect();
    let hides = |change: &&Change| match &change.act {
        Act::Section { section } => gone.contains(&section.at),
        _ => false,
    };
    let hidden: Vec<&Change> = changes.iter().filter(hides).collect();
    if hidden.is_empty() {
        return None;
    }
    let titles: Vec<String> = hidden.iter().map(|change| change.title.clone()).collect();
    let (n, some) = (titles.len(), some_of(&titles));
    let message = format!("Changes for many that stand in a place that this version no longer has: {n} ({some}). They are kept, but visitors do not see them.");
    let mut out = Finding::new(Level::Warn, "local_changes", TITLE, message);
    out.changes = hidden.into_iter().map(Many::of).collect();
    Some(out)
}

/// Whoever changes the price of a service hears where it does not count.
async fn price_of_many(
    conn: &mut SqliteConnection,
    site: &str,
    of: &str,
    item: &gesso_core::content::Item,
    title_of: &(dyn Fn(&Entry) -> String + Sync),
) -> Res<Vec<Finding>> {
    let lists = locations::lists_in(conn, site).await?;
    if !lists
        .iter()
        .any(|list| list.collection == item.collection_id)
    {
        return Ok(Vec::new());
    }
    let price = |data: &Map<String, Value>| data.get("price").cloned().unwrap_or_default();
    let online = item.live.as_ref().map(|live| price(&live.data));
    let new = price(&item.data);
    if online.is_none_or(|online| online == new) {
        return Ok(Vec::new());
    }
    let main = locations::main_id_in(conn, &item.id).await?;
    let mut changes = running_in(conn, site).await?;
    changes.retain(|change| matches!(&change.act, Act::Price { entry, .. } if *entry == main));
    if changes.is_empty() {
        return Ok(Vec::new());
    }
    let setup = locations::setup_in(conn, site).await?.unwrap_or_default();
    let all = locations::entries_in(conn, of).await?;
    let mut clocks = Clocks::of(conn, site).await?;
    let mut out = Vec::new();
    for change in &changes {
        let Act::Price { price: other, .. } = &change.act else {
            continue;
        };
        if new.as_str() == Some(other) {
            continue;
        }
        let mut names = Vec::new();
        for entry in all.iter().filter(|entry| entry.live) {
            if keeps_price(&setup, change, entry, &main, clocks.at(entry)) {
                names.push(title_of(entry));
            }
        }
        if !names.is_empty() {
            let (n, some) = (names.len(), some_of(&names));
            let message = format!("Locations that keep the price {other} of the change “{}”: {n} ({some}). Take that change back to use this price there.", change.title);
            let mut found = Finding::new(Level::Warn, "local_price", TITLE, message);
            found.fields = vec!["price".to_owned()];
            found.changes = vec![Many::of(change)];
            out.push(found);
        }
    }
    Ok(out)
}

/// Whether the price of `item` at this location comes from `change`, now or
/// once it has begun.
fn keeps_price(setup: &Setup, change: &Change, entry: &Entry, item: &str, clock: &str) -> bool {
    let spot = Spot::of(&entry.id, &entry.data);
    let few = change.few.as_ref();
    change.at.has(&spot)
        && few.is_none_or(|few| few.contains(&entry.id))
        && is_on(clock, None, change.ends.as_deref())
        && setup.offers(&spot, item, clock.get(..10).unwrap_or_default())
}

/// Pictures that a location put on its pages without saying what they show.
fn bare(data: &Map<String, Value>) -> Option<Finding> {
    let parts = Parts::of(data);
    let own = parts.pages.iter().flat_map(|page| &page.sections);
    let mut sections = parts.added.iter().chain(own);
    let lacks = |src: &str, alt: &str| !src.is_empty() && alt.trim().is_empty();
    let is_bare = sections.any(|section| lacks(&section.src, &section.alt))
        || (parts.own.values()).any(|own| {
            let says = |key| own.get(key).map_or("", String::as_str);
            lacks(says("src"), says("alt"))
        });
    let message = "Pictures in the sections of this location have no description. People who cannot see them miss what they show. Pictures that only decorate need none.";
    is_bare.then(|| {
        Finding::new(
            Level::Warn,
            "alt",
            "Describe the picture",
            message.to_owned(),
        )
        .fields(vec![PARTS.to_owned()])
    })
}

/// Pages of this location at whose address something of head office is.
async fn taken_pages(
    conn: &mut SqliteConnection,
    of: &Collection,
    item: &gesso_core::content::Item,
) -> Res<Vec<Finding>> {
    let Some(above) = of.path_of(&item.slug) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for page in Parts::of(&item.data).pages {
        let path = format!("{above}/{}", page.slug);
        let taken = addresses::in_the_way(conn, &of.site_id, &path, None).await?;
        let taken = taken.filter(|taken| !taken.trashed && taken.kind != "redirect");
        if let Some(taken) = taken {
            let (own, path) = (&page.title, address::url_path(&path));
            let message = format!("The page “{own}” of this location is not shown: “{}” has the address {path}. Give it another one.", taken.title);
            out.push(Finding::new(Level::Warn, "local_address", TITLE, message));
        }
    }
    Ok(out)
}

/// A page of a location that this page of head office takes the address of.
async fn page_of_location(
    conn: &mut SqliteConnection,
    of: &Collection,
    page: &Page,
    title_of: &(dyn Fn(&Entry) -> String + Sync),
) -> Res<Option<Finding>> {
    let below = of.route.as_deref().and_then(|route| {
        let rest = page.slug.strip_prefix(route)?.strip_prefix('/')?;
        rest.rsplit_once('/')
    });
    let Some((place, own)) = below else {
        return Ok(None);
    };
    let all = locations::entries_in(conn, &of.id).await?;
    let owner = all
        .iter()
        .find(|entry| entry.slug == place)
        .filter(|entry| {
            let pages = Parts::of(&entry.data).pages;
            pages.iter().any(|page| page.slug == own)
        });
    Ok(owner.map(|owner| {
        let message = format!(
            "“{}” has a page of its own at this address. Visitors get this page instead of it.",
            title_of(owner)
        );
        Finding::new(Level::Warn, "local_address", TITLE, message)
    }))
}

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
        let (n, some) = (added.len(), some_of(&added));
        let message = format!("Locations with something in a place that this version no longer has: {n} ({some}). It is kept, but visitors do not see it.");
        out.push(Finding::new(Level::Warn, "local_added", TITLE, message));
    }
    if !own.is_empty() {
        let (n, some) = (own.len(), some_of(&own));
        let message = format!("Locations with their own words in a part that this version no longer has: {n} ({some}). They are kept, but visitors do not see them.");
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
