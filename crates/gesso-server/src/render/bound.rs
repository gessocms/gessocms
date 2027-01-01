//! `/api/editor/pages/{id}/bound`: what the nodes of a page show from the items
//! of its collections, by node id. For an item template it is shown for one
//! real item, which may be a draft.
//!
//! The canvas draws a node itself and takes only its text, address or image
//! from here, so that it shows what the published page will. Blocks such as a
//! form or an icon come from here whole.

use super::canvas::as_published;
use super::MediaSource;
use crate::auth::Part;
use crate::http::wire::{Res, Wire, WireBody};
use crate::http::{ApiError, AppState, Turn};
use crate::publish::draft::broken;
use crate::publish::media::MediaFiles;
use crate::publish::stock::{compares_names, linked, pointing, Desk, Library, Stock};
use axum::extract::{Path, Query, State};
use axum::routing::get;
use axum::{Json, Router};
use gesso_core::content::binding::Source;
use gesso_core::content::{
    address, extreme, validate_id, validate_media_id, value, Binding, Collection, Extreme, Field,
    FieldType, Item, Schema, Shape,
};
use gesso_core::reach::Reach;
use gesso_core::zone::Zone;
use gesso_db::glance::{self, Linked, Stretch, Version, Which};
use gesso_db::published::{self, PublishedItem};
use gesso_db::translations::{self, Twins};
use gesso_db::{bindings, items, parts, DbError};
use gesso_render::{
    page_links, sanitize_rich_text, At, Bound, CollectionItem, Crumb, Current, Drawing, FileAsset,
    Gaps, ImageAsset, PageLinks, Partly, Question, RenderNode, RenderNodeKind, RenderPage,
    Resolver, Special, Tongue, View,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sqlx::SqliteConnection;
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::{Arc, Mutex};

/// It only reads, also with POST, so whoever may look at drafts may ask.
pub(crate) fn router() -> Router<AppState> {
    Router::new().route("/pages/{id}/bound", get(stored).post(unsaved))
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Ask {
    /// The item a template shows. Without it, the first one of a list.
    #[serde(default)]
    item: Option<String>,
    /// Page of the list that is spread over pages.
    #[serde(default)]
    page: Option<u32>,
    /// Give that item much longer values, very short ones, or only those it
    /// must have, to see whether the design holds.
    #[serde(default)]
    values: Option<Extreme>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Unsaved {
    /// The tree on the canvas, in the shape `GET /pages/{id}` gives it.
    tree: Value,
    #[serde(default)]
    item: Option<String>,
    #[serde(default)]
    page: Option<u32>,
    #[serde(default)]
    values: Option<Extreme>,
}

impl WireBody for Unsaved {
    // A page tree and room for the names around it.
    const MAX_BYTES: usize = 2 * gesso_core::content::MAX_PAGE_BYTES;

    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

/// Node id → what it shows.
type Nodes = BTreeMap<String, View>;
/// Node id → the HTML of a block that the canvas does not draw itself, without
/// the classes of its style. Those with nothing to show are not here.
pub(super) type Drawn = BTreeMap<String, String>;

#[derive(Serialize)]
struct Shown {
    /// What a template is shown for. `null` on other pages, and while the
    /// collection has no items.
    item: Option<Sample>,
    /// Nodes without a binding are not here, and neither are nodes of a
    /// template without an item.
    nodes: Nodes,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    drawn: Drawn,
    /// Node id → why its binding shows nothing, for example because the field
    /// was deleted.
    problems: BTreeMap<String, String>,
    /// The links below the list that is spread over pages, when there are any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pager: Option<Pager>,
    /// Collections with nothing on the site yet. Their drafts stand in for it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    drafts: Vec<String>,
    /// What one item of a collection is called, by the slug of the collection.
    names: BTreeMap<String, String>,
}

#[derive(Serialize)]
struct Pager {
    /// Node id of the list.
    node: String,
    /// As published.
    html: String,
}

#[derive(Serialize)]
struct Sample {
    id: String,
    title: String,
    slug: String,
    /// Its address once it is published, `null` for a collection without pages.
    path: Option<String>,
    /// Visitors can see it now.
    live: bool,
}

async fn stored(
    State(state): State<AppState>,
    Part(reach): Part,
    _turn: Turn,
    Path(id): Path<String>,
    Query(ask): Query<Ask>,
) -> Res<Json<Shown>> {
    show(&state, &reach, &id, None, ask).await
}

async fn unsaved(
    State(state): State<AppState>,
    Part(reach): Part,
    _turn: Turn,
    Path(id): Path<String>,
    Wire(body): Wire<Unsaved>,
) -> Res<Json<Shown>> {
    let Unsaved {
        tree,
        item,
        page,
        values,
    } = body;
    let ask = Ask { item, page, values };
    show(&state, &reach, &id, Some(tree), ask).await
}

async fn show(
    state: &AppState,
    reach: &Reach,
    id: &str,
    tree: Option<Value>,
    ask: Ask,
) -> Res<Json<Shown>> {
    validate_id(id).map_err(|_| ApiError::bad_request("invalid id"))?;
    let page = gesso_db::pages::get(&state.pool, id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let tree = match tree {
        Some(tree) => tree,
        None => super::tree_with_props(&as_published(&page)?),
    };
    let schema = published::site_schema(&state.pool, &page.site_id).await?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    // What is on the screen is one thing, what can be mended on it another: the
    // blocks of a shared part are mended in the part.
    let own_tree = tree;
    let tree = parts::placed(
        &mut conn,
        &page.site_id,
        (&page.id, &page.slug),
        &own_tree,
        parts::Version::Draft,
    )
    .await?;
    let path = translations::place_of(&mut conn, &page.site_id, &page.id, &page.slug).await?;
    let template = bindings::template_of(&mut conn, id).await?;
    let template = schema
        .iter()
        .find(|s| Some(&s.collection.slug) == template.as_ref());
    let sample = match (template, ask.item.as_deref()) {
        (Some(shape), chosen) => sample(&mut conn, reach, &shape.collection, &path, chosen).await?,
        (None, Some(_)) => {
            return Err(ApiError::bad_request("This page does not lay out items.").into());
        }
        (None, None) => None,
    };
    let current = template.zip(sample);
    let site = (page.site_id.as_str(), &*schema);
    let shelf = Shelf::fill(&mut conn, site, reach, &[&tree], current, ask.values).await?;
    let mut shelf = shelf.speaking(&mut conn, &page.site_id, &path).await?;
    drop(conn);
    let around = (page.site_id.as_str(), path.as_str());
    let done = shelf
        .show(state, &[&tree], ask.values, ask.page, around)
        .await?;
    let (nodes, drawn) = done.shown.into_iter().next().unwrap_or_default();
    let path = done.item.as_ref().and_then(|item| item.path.as_deref());
    let path = path.map_or(page.slug.as_str(), |path| path.trim_matches('/'));
    let links = |view| pager(&shelf.lang, path, view);
    let pager = nodes.values().find_map(links);
    let own = template.map(|s| s.collection.slug.as_str());
    let problems = problems(&own_tree, &schema, own);
    Ok(Json(Shown {
        item: done.item,
        nodes,
        drawn,
        problems,
        pager,
        drafts: shelf.drafts,
        names: (schema.iter().map(|shape| &shape.collection))
            .map(|c| (c.slug.clone(), c.singular().to_owned()))
            .collect(),
    }))
}

fn pager(lang: &str, slug: &str, view: &View) -> Option<Pager> {
    let View::List {
        paging: Some(paging),
        ..
    } = view
    else {
        return None;
    };
    let links = PageLinks {
        node: paging.node.clone(),
        page: paging.page,
        pages: paging.pages,
        from_oldest: paging.from_oldest,
    };
    let html = page_links(lang, slug, &links);
    (!html.is_empty()).then_some(Pager {
        node: links.node,
        html,
    })
}

/// What the header, the footer and other trees around the page at `slug` show.
pub(super) async fn around(
    state: &AppState,
    site_id: &str,
    slug: &str,
    reach: &Reach,
    trees: &[&Value],
) -> Result<Vec<(Nodes, Drawn)>, ApiError> {
    let schema = published::site_schema(&state.pool, site_id).await?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let shelf = Shelf::fill(&mut conn, (site_id, &schema), reach, trees, None, None).await?;
    let mut shelf = shelf.speaking(&mut conn, site_id, slug).await?;
    drop(conn);
    let done = shelf.show(state, trees, None, None, (site_id, slug));
    Ok(done.await?.shown)
}

/// Whether the server writes the HTML of this block, also for the canvas.
pub(super) fn is_drawn(kind: RenderNodeKind) -> bool {
    matches!(
        kind,
        RenderNodeKind::Icon
            | RenderNodeKind::Video
            | RenderNodeKind::Form
            | RenderNodeKind::Logo
            | RenderNodeKind::Menu
            | RenderNodeKind::Code
            | RenderNodeKind::Audio
            | RenderNodeKind::Breadcrumbs
            | RenderNodeKind::Contents
            | RenderNodeKind::Search
            | RenderNodeKind::Modes
            | RenderNodeKind::Languages
            | RenderNodeKind::Addon
    )
}

/// The blocks of `tree` that the server draws, without what is inside them.
fn drawn_in(tree: &mut RenderNode, out: &mut Vec<RenderNode>) {
    if is_drawn(tree.kind) {
        out.push(std::mem::replace(
            tree,
            RenderNode::new("", RenderNodeKind::Unknown),
        ));
        return;
    }
    for child in &mut tree.children {
        drawn_in(child, out);
    }
}

fn has(tree: &RenderNode, kind: RenderNodeKind) -> bool {
    tree.kind == kind || tree.children.iter().any(|c| has(c, kind))
}

/// The pages above `page` as people see them in the editor, and its own title
/// unless it is known. `limited`: as visitors see them.
async fn find_way(
    state: &AppState,
    site_id: &str,
    limited: bool,
    page: &mut RenderPage,
) -> Result<(), DbError> {
    let above = page.slug.match_indices('/').map(|(at, _)| &page.slug[..at]);
    let paths: Vec<&str> = above.chain([page.slug.as_str()]).collect();
    let found: Vec<(String, String)> = sqlx::query_as(
        "SELECT slug, iif(?3, coalesce(published_title, title), title) FROM pages
         WHERE site_id = ?1 AND slug IN (SELECT value FROM json_each(?2))
           AND (NOT ?3 OR published_at IS NOT NULL) ORDER BY length(slug)",
    )
    .bind(site_id)
    .bind(serde_json::to_string(&paths)?)
    .bind(limited)
    .fetch_all(&state.pool)
    .await?;
    for (slug, title) in found {
        if slug != page.slug {
            page.crumbs.push(Crumb { title, slug });
        } else if page.title.is_empty() {
            page.title = title;
        }
    }
    Ok(())
}

/// A collection that is read, and those of its live items that are shown; its
/// drafts while it has none.
type Read<'s> = (&'s Shape, Vec<PublishedItem>);

/// How often every item of the collection is looked at to answer something.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Looks {
    Never,
    /// Once, unless a filter finds enough before.
    Perhaps,
    /// Only at those that point at the item around the list.
    Pointing,
    Once,
    Twice,
}

impl Looks {
    fn of(shape: &Shape, question: &Question) -> Self {
        let read = &question.read;
        let list = &read.list;
        let sort = match list.sort.is_empty() {
            true => &shape.collection.settings.sort,
            false => &list.sort,
        };
        // An index has the items by date.
        let by_date = match sort.as_slice() {
            [] => true,
            [key] => key.field == "$published_at",
            _ => false,
        };
        let current = question.current.as_deref();
        let points = current.is_some() && pointing(&list.filter).is_some();
        // An index has those too, where nothing else decides.
        let linked = question.folder.is_none() && linked(shape, list, current).is_some();
        let filters = !list.filter.is_empty() && !points;
        match (list.near, by_date) {
            (true, false) if filters => Self::Twice,
            (true, true) if !filters => Self::Never,
            (true, _) => Self::Once,
            (false, true) if linked => Self::Never,
            (false, _) if points => Self::Pointing,
            (false, false) => Self::Once,
            (false, true) if !filters => Self::Never,
            (false, true) if read.enough().is_some() => Self::Perhaps,
            (false, true) => Self::Once,
        }
    }
}

/// How many of the `all` items of a collection a list looks at for sure, when
/// it is answered by itself.
async fn load_of(
    (stock, library): (&Stock, &Library),
    shape: &Shape,
    question: &Question,
    tongue: Option<&Tongue>,
    all: usize,
) -> Result<usize, DbError> {
    match Looks::of(shape, question) {
        Looks::Never | Looks::Perhaps => return Ok(0),
        Looks::Pointing => {}
        Looks::Once => return Ok(all),
        Looks::Twice => return Ok(2 * all),
    }
    let to = question.current.as_deref().unwrap_or_default();
    let key = pointing(&question.read.list.filter).unwrap_or_default();
    // SQLite looks for the id in the short values of all, which is quicker.
    let mut load = all / 8;
    // In another language they can name it as it is called there.
    let here = tongue.and_then(|tongue| tongue.twin(to)).unwrap_or(to);
    let twins = tongue.iter().flat_map(|tongue| tongue.twins.iter());
    let twins = twins.filter(|(_, same)| *same == here).map(|(id, _)| &**id);
    for to in twins.chain([here]) {
        let linked = Linked { key, to };
        load += stock
            .live(library, &shape.collection.id, Some(linked), None)
            .await?;
    }
    Ok(load)
}

/// While other lists may need all items as well, they look at this part of them
/// together before all are read.
const PART: usize = 16;

/// Every live item in the place of those that are known.
async fn read_all(
    library: &Library,
    (shape, items): &mut Read<'_>,
    keys: &BTreeSet<String>,
) -> Result<(), DbError> {
    items.clear();
    let mut add = |item| {
        items.push(item);
        true
    };
    let keep = |key: &str| keys.contains(key);
    let mut conn = library.conn().await?;
    published::look_through(&mut conn, &shape.collection.id, &keep, &mut add).await
}

/// The collections that some trees read.
struct Shelf<'s> {
    items: Vec<Read<'s>>,
    /// What a list shows is asked here, as for the published page.
    stock: Stock,
    /// Items that have what the one of the template lacks.
    lenders: Vec<PublishedItem>,
    /// Fields that the trees read.
    keys: BTreeSet<String>,
    /// Those of them that a list is filtered by.
    filters: BTreeSet<String>,
    /// Slugs of the collections that show drafts here.
    drafts: Vec<String>,
    current: Option<(&'s Shape, (PublishedItem, bool))>,
    lang: String,
    /// On a site with several languages.
    tongue: Option<Tongue>,
    /// The items whose groups are in `tongue`. `None` when all of them are.
    learned: Option<BTreeSet<String>>,
    zone: Zone,
    /// For somebody who works on a part of the site.
    limited: bool,
}

struct Done {
    /// One for each tree.
    shown: Vec<(Nodes, Drawn)>,
    item: Option<Sample>,
}

impl<'s> Shelf<'s> {
    async fn fill(
        conn: &mut SqliteConnection,
        (site_id, schema): (&str, &'s [Shape]),
        reach: &Reach,
        trees: &[&Value],
        current: Option<(&'s Shape, (PublishedItem, bool))>,
        values: Option<Extreme>,
    ) -> Result<Self, ApiError> {
        let mut wanted = Vec::new();
        for tree in trees {
            super::listed_collections(tree, &mut wanted);
        }
        let own = current.as_ref().map(|(s, _)| s.collection.slug.as_str());
        let reached = super::reached(schema, wanted.iter().map(String::as_str).chain(own));
        let mut keys = super::read_keys(trees.iter().copied());
        for shape in schema {
            // For the names of items, and the order of lists without their own.
            let sort = shape.collection.settings.sort.iter();
            let sort = sort.filter_map(|key| Source::parse(&key.field)?.key());
            keys.extend(sort.map(str::to_owned));
            keys.extend(shape.collection.title_field.clone());
        }
        let keep = |key: &str| keys.contains(key);
        let any = Stretch {
            oldest: false,
            after: None,
            skip: 0,
            most: 1,
        };
        let mut stock = Stock {
            version: Version::Live,
            own: Vec::new(),
            asked: HashSet::new(),
            known: Partly::default(),
            counted: Mutex::default(),
            naming: Mutex::default(),
            orders: Mutex::default(),
        };
        let mut read = Vec::new();
        let mut drafts = Vec::new();
        for shape in schema {
            if reached.contains(shape.collection.slug.as_str()) {
                let (id, slug) = (&shape.collection.id, &shape.collection.slug);
                let live = glance::dates(conn, id, Version::Live, None, any).await?;
                let mut items = Vec::new();
                if live.is_empty() {
                    items = published::stand_ins_with(conn, id, &keep).await?;
                    items.retain(|item| reach.has_item(&item.id, id));
                    if !items.is_empty() {
                        drafts.push(slug.clone());
                    }
                    // A list of others is filtered by them too.
                    let own = items.iter().map(|item| (id.clone(), item.clone()));
                    stock.own.extend(own);
                    stock.known.whole.insert(slug.clone());
                }
                read.push((shape, items));
            }
        }
        // Long values are borrowed from others where the item has none.
        let mut lenders = Vec::new();
        if let (Some((shape, (item, _))), Some(Extreme::Long)) = (&current, values) {
            let lacks = |data: &Map<String, Value>, field: &Field| {
                let value = data.get(&field.key);
                value.is_none_or(|value| value::is_empty(field.field_type, value))
            };
            let own = shape.fields.iter().filter(|field| keep(&field.key));
            let mut open: Vec<&Field> = own.filter(|field| lacks(&item.data, field)).collect();
            if !open.is_empty() {
                let mut more = |other: PublishedItem| {
                    let before = open.len();
                    open.retain(|field| lacks(&other.data, field));
                    if open.len() < before {
                        lenders.push(other);
                    }
                    !open.is_empty()
                };
                published::look_through(conn, &shape.collection.id, &keep, &mut more).await?;
            }
        }
        let site = gesso_db::sites::get_in(conn, site_id).await?;
        let site = site.as_ref();
        let lang = site.map_or_else(String::new, crate::publish::language);
        let zone = site.map_or_else(Zone::default, gesso_core::content::Site::time_zone);
        Ok(Self {
            items: read,
            stock,
            lenders,
            keys,
            filters: super::filter_keys(trees.iter().copied()),
            drafts,
            current,
            lang,
            tongue: None,
            learned: None,
            zone,
            limited: reach.is_limited(),
        })
    }

    /// Show it as the page at `path` does, in its language.
    async fn speaking(
        mut self,
        conn: &mut SqliteConnection,
        site_id: &str,
        path: &str,
    ) -> Result<Self, ApiError> {
        let languages = translations::languages_in(conn, site_id).await?;
        if languages.several() {
            let lang = languages.at(path).to_owned();
            self.tongue = Some(Tongue {
                folder: languages.folder(&lang).unwrap_or_default(),
                twins: Arc::default(),
                lang: lang.clone(),
            });
            self.lang = lang;
            self.learned = Some(BTreeSet::new());
            // Lists of drafts are made here, by what they refer to.
            let mut own = Vec::new();
            for (shape, items) in &self.items {
                for item in items {
                    let links = value::references(&shape.fields, &item.data);
                    own.extend(links.into_iter().map(|link| link.id.to_owned()));
                    own.push(item.id.clone());
                }
            }
            own.extend(self.current.iter().map(|(_, (item, _))| item.id.clone()));
            self.learn(conn, site_id, own.iter().map(String::as_str))
                .await?;
            #[cfg(test)]
            if crate::publish::voices::KNOWS_ALL.get() {
                self.learn_all(conn, site_id).await?;
            }
        }
        Ok(self)
    }

    /// Find out what these items are in the language of the page. A site can have
    /// thousands of others.
    async fn learn(
        &mut self,
        conn: &mut SqliteConnection,
        site_id: &str,
        ids: impl Iterator<Item = &str>,
    ) -> Result<(), DbError> {
        let (Some(tongue), Some(learned)) = (&mut self.tongue, &mut self.learned) else {
            return Ok(());
        };
        let ids: BTreeSet<&str> = ids.filter(|id| learned.insert((*id).to_owned())).collect();
        let found = Twins::some_in(conn, site_id, &ids).await?;
        if let Some(found) = found.into_maps().remove(&tongue.lang) {
            Arc::make_mut(&mut tongue.twins).extend(found);
        }
        Ok(())
    }

    async fn learn_all(
        &mut self,
        conn: &mut SqliteConnection,
        site_id: &str,
    ) -> Result<(), DbError> {
        if let (Some(tongue), Some(_)) = (&mut self.tongue, self.learned.take()) {
            let mut all = Twins::load_in(conn, site_id).await?.into_maps();
            tongue.twins = Arc::new(all.remove(&tongue.lang).unwrap_or_default());
        }
        Ok(())
    }

    /// The item of the template with other values in it.
    fn stretched(&self, how: Option<Extreme>) -> Option<(&'s Shape, PublishedItem, bool)> {
        let (shape, (item, live)) = self.current.as_ref()?;
        let mut item = item.clone();
        if let Some(how) = how {
            let own = |s: &&Read<'_>| s.0.collection.id == shape.collection.id;
            let others = self.items.iter().find(own).map_or(&[][..], |s| &s.1);
            let others = others.iter().chain(&self.lenders);
            let others: Vec<_> = others.map(|item| &item.data).collect();
            let title = shape.collection.title_field.as_deref();
            item.data = extreme(&shape.fields, title, &item.data, &others, how);
        }
        Some((shape, item, *live))
    }

    /// Read items by id, and those that lists ask for. `current` is the item of
    /// the template.
    async fn read(
        &mut self,
        (library, site_id): (&Library, &str),
        missing: Gaps,
        current: Option<Current<'_>>,
        media: &Later,
    ) -> Result<(), ApiError> {
        let mut ids = missing.items;
        if !missing.lists.is_empty() {
            let schema: Vec<Shape> = self.items.iter().map(|(s, _)| (*s).clone()).collect();
            let mut conn = library.conn().await?;
            if (missing.lists.iter()).any(|question| compares_names(&schema, question)) {
                self.learn_all(&mut conn, site_id).await?;
            }
            let around = missing.lists.iter();
            let around = around.filter_map(|question| question.current.as_deref());
            self.learn(&mut conn, site_id, around).await?;
            drop(conn);
            let desk = Desk {
                library,
                schema: &schema,
                reached: &schema.iter().map(|s| s.collection.slug.clone()).collect(),
                lang: &self.lang,
                zone: &self.zone,
                tongue: &|_| self.tongue.clone(),
            };
            // What is next to it is next to where visitors have it, and an item
            // in another language is not in the list.
            let tongue = self.tongue.as_ref();
            let live = current.and_then(|own| {
                let here = |s: &&Read<'_>| s.0.collection.slug == own.collection;
                let (shape, items) = self.items.iter().find(here)?;
                let live = items.iter().find(|item| item.id == own.item.id)?;
                let is_here = tongue.is_none_or(|tongue| {
                    let twin = tongue.twin(&live.id);
                    let original = shape.collection.route.is_none() && !live.slug.contains('/');
                    let stands = original && !items.iter().any(|item| Some(&*item.id) == twin);
                    tongue.has(&live.slug) || stands
                });
                is_here.then(|| (own.collection, super::item(shape, live, media)))
            });
            let looks = |question: &Question| {
                let of = |s: &&Shape| s.collection.slug == question.read.collection;
                let shape = schema.iter().find(of);
                shape.map_or(Looks::Never, |shape| Looks::of(shape, question))
            };
            // Those that may end early come before those that cannot.
            let mut lists = missing.lists;
            lists.sort_by_key(looks);
            let mut left = BTreeMap::new();
            let mut has_all = false;
            let mut open = lists.into_iter();
            while let Some(question) = open.next() {
                let (list, slug) = (&question.read.list, &question.read.collection);
                let here = |s: &&mut Read<'_>| s.0.collection.slug == *slug;
                let place = self.items.iter_mut().find(here);
                let Some(place) = place.filter(|_| !self.stock.known.whole.contains(slug)) else {
                    continue;
                };
                // What several lists would go through is read once.
                let own =
                    |next: &&Question| next.read.collection == *slug && looks(next) > Looks::Never;
                let rest: Vec<&Question> = open.as_slice().iter().filter(own).collect();
                let (mut none, mut all) = (0, usize::MAX);
                let most = match looks(&question) {
                    Looks::Never => &mut all,
                    Looks::Twice => &mut none,
                    _ if rest.is_empty() => &mut all,
                    Looks::Perhaps => match left.entry(slug.clone()) {
                        Entry::Occupied(left) => left.into_mut(),
                        Entry::Vacant(left) => {
                            let id = &place.0.collection.id;
                            let count = self.stock.live(library, id, None, None).await;
                            left.insert(count? / PART + 1)
                        }
                    },
                    Looks::Pointing | Looks::Once => {
                        let stock = (&self.stock, library);
                        let count = self
                            .stock
                            .live(library, &place.0.collection.id, None, None)
                            .await?;
                        let mut load = 0;
                        for next in rest.into_iter().chain([&question]) {
                            load += load_of(stock, place.0, next, tongue, count).await?;
                        }
                        // A look at short values is less work than reading all.
                        match load > count + count / 4 {
                            true => &mut none,
                            false => &mut all,
                        }
                    }
                };
                let around = match list.near && list.filter.is_empty() {
                    true => live.as_ref().map(|(slug, item)| (*slug, item)),
                    false => current.map(|own| (own.collection, own.item)),
                };
                let answer = match *most {
                    0 => None,
                    _ => {
                        let answer = self.stock.answer_among(&desk, &question, around, most);
                        answer.await.map_err(broken)?
                    }
                };
                let Some(answer) = answer else {
                    read_all(library, place, &self.keys).await?;
                    has_all = true;
                    self.stock.known.whole.insert(slug.clone());
                    continue;
                };
                ids.extend(answer.ids.iter().cloned());
                self.stock.known.answers.push((question, answer));
            }
            // Where something has no page, an original is left out for its translation.
            if has_all {
                let mut conn = library.conn().await?;
                self.learn_all(&mut conn, site_id).await?;
            }
        }
        let ids = ids.into_iter();
        let ids: Vec<String> = ids
            .filter(|id| self.stock.asked.insert(id.clone()))
            .collect();
        if ids.is_empty() {
            return Ok(());
        }
        let mut conn = library.conn().await?;
        self.learn(&mut conn, site_id, ids.iter().map(String::as_str))
            .await?;
        let keep = |key: &str| self.keys.contains(key);
        let found = glance::look(&mut conn, Version::Live, Which::Ids(&ids), None, &keep).await?;
        for (collection, item) in found {
            let own = |s: &&mut Read<'_>| s.0.collection.id == collection;
            let whole = &self.stock.known.whole;
            let place = self.items.iter_mut().find(own);
            if let Some((_, items)) = place.filter(|s| !whole.contains(&s.0.collection.slug)) {
                items.push(item);
            }
        }
        Ok(())
    }

    async fn show(
        &mut self,
        state: &AppState,
        trees: &[&Value],
        values: Option<Extreme>,
        page: Option<u32>,
        (site_id, slug): (&str, &str),
    ) -> Result<Done, ApiError> {
        let current = self.stretched(values);
        // People still know the item by the title it really has.
        let title = self.current.as_ref().map(|(shape, (item, _))| {
            let key = shape.collection.title_field.as_deref();
            value::item_title(key, &item.data, &item.slug)
        });
        let mut files = Vec::new();
        let is_file = |ty| ty == FieldType::File;
        if let Some((shape, item, _)) = &current {
            let item = std::slice::from_ref(item);
            super::media_field_values(&shape.fields, item, is_file, &mut files);
        }
        let mut media = Later {
            files: MediaFiles::load(&state.pool, &state.media_dir, &[], &files).await?,
            looked: files.into_iter().collect(),
        };
        let mut forms = Vec::new();
        for tree in trees {
            super::forms(tree, &mut forms);
        }
        let forms = forms.into_iter().collect();
        media.files.forms = {
            let folder = self.tongue.as_ref().map_or("", |tongue| &tongue.folder);
            crate::forms::embedded(&state.pool, site_id, (&self.lang, folder), forms).await?
        };
        let current: Option<(&Shape, CollectionItem, bool)> =
            current.map(|(shape, item, live)| (shape, super::item(shape, &item, &media), live));
        let at = At {
            item: current.as_ref().map(|(shape, item, _)| Current {
                collection: &shape.collection.slug,
                item,
            }),
            page: page.unwrap_or(1),
        };
        let mut roots = Vec::with_capacity(trees.len());
        for tree in trees {
            let root = super::node(tree, &media, 0, &mut super::MAX_NODES.clone());
            roots.push(root.ok_or_else(|| ApiError::bad_request("invalid tree"))?);
        }
        let library = Library {
            pool: state.pool.clone(),
            dir: Some(state.media_dir.clone()),
        };
        let mut missing = Gaps::default();
        if let Some((_, item, _)) = &current {
            let twin = self
                .tongue
                .as_ref()
                .and_then(|tongue| tongue.twin(&item.id));
            missing.items.extend(twin.map(str::to_owned));
            missing.items.insert(item.id.clone());
        }
        // Put together, and read what is shown as long as something is missing.
        let (mut nodes, whole) = loop {
            self.read((&library, site_id), missing, at.item, &media)
                .await?;
            let (mut files, mut pictures) = (Vec::new(), Vec::new());
            for (shape, items) in &self.items {
                super::media_field_values(&shape.fields, items, is_file, &mut files);
                // Without its picture an item is not in a list of those that
                // have one.
                let own = shape.fields.iter();
                let own = own.filter(|field| self.filters.contains(&field.key));
                let own: Vec<Field> = own.cloned().collect();
                let is_picture = |ty| matches!(ty, FieldType::Image | FieldType::Gallery);
                super::media_field_values(&own, items, is_picture, &mut pictures);
            }
            files.retain(|id| media.looked.insert(id.clone()));
            if !files.is_empty() {
                let files = MediaFiles::load(&state.pool, &state.media_dir, &[], &files).await?;
                media.files.extend(files);
            }
            pictures.retain(|id| media.looked.insert(id.clone()));
            let library = media.files.find(&state.pool, &state.media_dir, &pictures);
            library.await?;
            let collections: Vec<_> = (self.items.iter())
                .map(|(shape, items)| super::collection(shape, items, &media))
                .collect();
            let resolver = Resolver::new(&collections, &self.lang).in_zone(&self.zone);
            let resolver = resolver.partly(&self.stock.known);
            let resolver = match &self.tongue {
                Some(tongue) => resolver.speaking(tongue.clone()),
                None => resolver,
            };
            let mut nodes = Vec::with_capacity(trees.len());
            // With their values in place, for a list of the headings.
            let mut whole = Vec::with_capacity(trees.len());
            for root in &roots {
                nodes.push(resolver.view(root, at));
                let lists = has(root, RenderNodeKind::Contents);
                let filled = lists.then(|| resolver.resolve(root, at)).transpose();
                let filled = filled.map_err(|_| ApiError::bad_request("invalid tree"))?;
                whole.push(filled.map(|filled| filled.tree));
            }
            missing = resolver.gaps();
            missing.items.retain(|id| !self.stock.asked.contains(id));
            if missing.items.is_empty() && missing.lists.is_empty() {
                break (nodes, whole);
            }
        };
        let mut blocks = Vec::with_capacity(trees.len());
        for root in &mut roots {
            let mut drawn = Vec::new();
            drawn_in(root, &mut drawn);
            blocks.push(drawn);
        }

        let mut asked: Vec<&mut RenderNode> = blocks.iter_mut().flatten().collect();
        if asked
            .iter()
            .any(|block| block.kind == RenderNodeKind::Addon)
        {
            let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
            let item = current.as_ref().map(|(_, item, _)| item);
            crate::locations::fill_in(&mut conn, (site_id, &self.lang), item, &mut asked).await?;
        }

        // Only now is it known which few images are on the page.
        let mut srcs = BTreeSet::new();
        for nodes in &mut nodes {
            each(nodes, &mut |bound| {
                let text = bound.text_images.values();
                srcs.extend(bound.image.iter().chain(text).map(|i| i.src.clone()));
            });
        }
        for block in blocks.iter_mut().flatten() {
            srcs.extend(files_of(block).map(|image| image.src.clone()));
        }
        let ids: Vec<String> = srcs
            .iter()
            .filter_map(|s| later(s))
            .map(str::to_owned)
            .collect();
        let media = MediaFiles::load(&state.pool, &state.media_dir, &srcs, &ids).await?;
        for nodes in &mut nodes {
            each(nodes, &mut |bound| finish(bound, &media));
        }
        let mut drawn = vec![Drawn::new(); trees.len()];
        if blocks.iter().any(|blocks| !blocks.is_empty()) {
            let site = super::canvas::site_of(state, site_id, slug).await?;
            let runtime = crate::extensions::runtime_for_site(&state.pool, site_id).await?;
            let own = current
                .as_ref()
                .map(|(shape, item, _)| shape.collection.path_of(&item.slug));
            let slug = own.flatten().unwrap_or_else(|| slug.to_owned());
            let mut around = RenderPage::new("", slug, title.clone().unwrap_or_default(), {
                RenderNode::new("", RenderNodeKind::Unknown)
            });
            let ways = |b: &RenderNode| b.kind == RenderNodeKind::Breadcrumbs;
            if blocks.iter().flatten().any(ways) {
                find_way(state, site_id, self.limited, &mut around).await?;
            }
            for ((blocks, drawn), whole) in blocks.iter_mut().zip(&mut drawn).zip(whole) {
                around.tree = whole.unwrap_or_else(|| around.tree.clone());
                let drawing = Drawing::new(&site, &around, &runtime);
                for block in blocks {
                    for image in files_of(block) {
                        if let Some(found) = media.resolve(&image.src) {
                            let alt = std::mem::take(&mut image.alt);
                            *image = found;
                            if !alt.is_empty() {
                                image.alt = alt;
                            }
                        } else if media.deleted(&image.src) {
                            image.src.clear();
                        }
                    }
                    let html = drawing.block(block);
                    if !html.is_empty() {
                        drawn.insert(std::mem::take(&mut block.id), html);
                    }
                }
            }
        }
        let shown = nodes.into_iter().zip(drawn).collect();
        let item = current.map(|(shape, item, live)| Sample {
            path: shape
                .collection
                .path_of(&item.slug)
                .map(|path| address::url_path(&path)),
            id: item.id,
            title: title.unwrap_or_default(),
            slug: item.slug,
            live,
        });
        Ok(Done { shown, item })
    }
}

/// Why bindings of `tree` show nothing, by node id. `own` is the collection
/// whose items the page lays out.
pub(crate) fn problems(
    tree: &Value,
    schema: &[Shape],
    own: Option<&str>,
) -> BTreeMap<String, String> {
    let check = Check {
        schema: Schema {
            collections: schema.to_vec(),
        },
        pages: (schema.iter())
            .filter(|s| s.collection.route.is_some())
            .map(|s| s.collection.slug.as_str())
            .collect(),
        template: own,
    };
    let mut out = BTreeMap::new();
    check.look(tree, &[], 0, &mut out);
    out
}

struct Check<'s> {
    schema: Schema,
    pages: BTreeSet<&'s str>,
    template: Option<&'s str>,
}

impl Check<'_> {
    /// `around` has the collections whose items are repeated around `n`, the
    /// nearest last.
    fn look(&self, n: &Value, around: &[&str], depth: usize, out: &mut BTreeMap<String, String>) {
        if depth >= super::MAX_DEPTH {
            return;
        }
        let list = super::list_binding(n);
        let binding = list.clone().or_else(|| super::binding(n));
        let kind = n.get("kind").and_then(Value::as_str).unwrap_or_default();
        if let (Some(binding), Some(id)) = (&binding, n.get("id").and_then(Value::as_str)) {
            let why = self.schema.check(kind, binding, self.template).err();
            let place = || match list {
                Some(_) => self.list_place(binding, around),
                None => self.place(kind, binding, around),
            };
            if let Some(why) = why.or_else(place) {
                out.insert(id.to_owned(), why);
            }
        }
        let mut inner = around.to_vec();
        if let Some(list) = &list {
            inner.push(&list.collection);
            inner.extend(self.target(list));
        }
        for child in super::children(n) {
            self.look(child, &inner, depth + 1, out);
        }
    }

    /// The collection that the repeated field of a list points into.
    fn target(&self, list: &Binding) -> Option<&str> {
        let shape = self.schema.get(&list.collection)?;
        shape.field(list.field.as_deref()?)?.refers_to()
    }

    fn name<'n>(&'n self, slug: &'n str) -> &'n str {
        self.schema
            .get(slug)
            .map_or(slug, |s| s.collection.name.as_str())
    }

    /// What is wrong with where a list is. The names in its binding are right.
    fn list_place(&self, list: &Binding, around: &[&str]) -> Option<String> {
        let nested = list.field.is_none() && !around.is_empty();
        nested.then(|| "A list of posts cannot be inside another list, so it is left out.".into())
    }

    /// The same for a node that shows a value.
    fn place(&self, kind: &str, binding: &Binding, around: &[&str]) -> Option<String> {
        let own = binding.collection.as_str();
        let Some(nearest) = around.last().copied().or(self.template) else {
            return Some(format!(
                "This is connected to \"{}\" but is in no list of it, so there is nothing to show. Move it into a list, or disconnect it.",
                self.name(own)
            ));
        };
        if !around.contains(&own) && self.template != Some(own) {
            // It then reads the item around it, which can have such a field.
            let there = Binding {
                collection: nearest.to_owned(),
                ..binding.clone()
            };
            return self
                .schema
                .check(kind, &there, self.template)
                .err()
                .map(|_| {
                    format!(
                        "This is connected to \"{}\", but the item around it is from \"{}\".",
                        self.name(own),
                        self.name(nearest)
                    )
                });
        }
        let address = binding.prop("href").or(binding.field.as_deref());
        let page = self.pages.contains(own) || self.template == Some(own);
        (address == Some("$url") && !page).then(|| {
            format!(
                "The items of \"{}\" have no pages, so there is no address. Give the content type an address first.",
                self.name(own)
            )
        })
    }
}

/// The draft of the item a template is shown for, and whether it is online.
pub(crate) async fn sample(
    conn: &mut SqliteConnection,
    reach: &Reach,
    collection: &Collection,
    path: &str,
    chosen: Option<&str>,
) -> Result<Option<(PublishedItem, bool)>, ApiError> {
    let id = match chosen {
        Some(id) => {
            validate_id(id).map_err(|_| ApiError::bad_request("invalid item"))?;
            if !reach.has_item(id, &collection.id) {
                return Err(ApiError::outside());
            }
            id.to_owned()
        }
        None => match items::sample_in(conn, &collection.id, path).await? {
            Some(id) if reach.has_item(&id, &collection.id) => id,
            _ => return Ok(None),
        },
    };
    let item: Item = items::get_in(conn, &id)
        .await?
        .filter(|item| item.collection_id == collection.id)
        .ok_or_else(ApiError::not_found)?;
    let author = match &item.created_by {
        Some(user) => gesso_db::users::shown_name_in(conn, user).await?,
        None => None,
    };
    let live = item.live.is_some();
    let first = item.chosen_date().or(item.first_published_at);
    let draft = PublishedItem {
        id: item.id,
        slug: item.slug,
        data: item.data,
        seo: item.seo,
        updated_at: item.updated_at,
        published_at: first.unwrap_or(item.updated_at),
        position: item.position,
        author,
    };
    Ok(Some((draft, live)))
}

/// The files that a block shows.
fn files_of(block: &mut RenderNode) -> impl Iterator<Item = &mut ImageAsset> {
    let (film, shown) = match &mut block.special {
        Some(Special::Film(film)) => (Some(&mut **film), None),
        Some(Special::Addon(given)) => (None, Some(given.images.values_mut())),
        _ => (None, None),
    };
    let shown = shown.into_iter().flatten();
    block.image.iter_mut().chain(film).chain(shown)
}

const LATER: &str = "/media/";

/// Stands for the media library until it is known which images are shown: a
/// collection can have thousands, and each costs several looks at the disk.
struct Later {
    files: MediaFiles,
    /// Ids that `files` was asked for.
    looked: HashSet<String>,
}

impl MediaSource for Later {
    fn resolve(&self, src: &str) -> Option<ImageAsset> {
        if self.looked.contains(src) && self.files.resolve(src).is_none() {
            return None;
        }
        let src = match validate_media_id(src) {
            Ok(()) => format!("{LATER}{src}"),
            Err(_) => src.to_owned(),
        };
        Some(ImageAsset::new(src, ""))
    }

    fn file(&self, id: &str) -> Option<FileAsset> {
        self.files.file(id)
    }

    fn form(&self, id: &str) -> Option<String> {
        self.files.form(id)
    }
}

/// The media id in an address made by [`Later`].
fn later(src: &str) -> Option<&str> {
    src.strip_prefix(LATER)
        .filter(|id| validate_media_id(id).is_ok())
}

fn each(nodes: &mut Nodes, work: &mut dyn FnMut(&mut Bound)) {
    for view in nodes.values_mut() {
        match view {
            View::Node(bound) => work(bound),
            View::List { rows, .. } => rows.iter_mut().for_each(|row| each(row, work)),
        }
    }
}

fn finish(bound: &mut Bound, media: &MediaFiles) {
    let find = |image: &ImageAsset| match later(&image.src) {
        Some(id) => media.resolve(id),
        None => Some(media.resolve(&image.src).unwrap_or_else(|| image.clone())),
    };
    if let Some(image) = &bound.image {
        let alt = Some(image.alt.clone()).filter(|alt| !alt.is_empty());
        let found = find(image).map(|found| ImageAsset {
            alt: alt.unwrap_or(found.alt),
            ..found
        });
        bound.hidden |= found.is_none();
        bound.image = found;
    }
    if let Some(href) = bound.href.as_deref().and_then(later) {
        bound.href = media.resolve(href).map(|image| image.src);
    }
    if bound.rich {
        if let Some(html) = &mut bound.text {
            *html = sanitize_rich_text(html);
        }
    }
    bound.text_images.clear();
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::publish::draft::preview_as;
    use crate::publish::voices::KNOWS_ALL;
    use gesso_core::content::Target;

    /// What the page, or a template with this item, shows with only the translations
    /// that it asks for, in the editor and as a preview. It is the same as with all.
    pub(crate) async fn is_the_same(state: &AppState, id: &str, item: Option<&str>, step: &str) {
        for page in [None, Some(2)] {
            let mut shown = Vec::new();
            for all in [false, true] {
                KNOWS_ALL.set(all);
                let ask = Ask {
                    item: item.map(str::to_owned),
                    page,
                    values: None,
                };
                let got = show(state, &Reach::Everywhere, id, None, ask).await;
                let Json(got) = got.unwrap_or_else(|_| panic!("{step}: {id} {item:?}"));
                shown.push(serde_json::to_value(got).unwrap());
            }
            KNOWS_ALL.set(false);
            assert_eq!(shown[0], shown[1], "{step}: {id} {item:?} {page:?}");
        }
        let target = match item {
            Some(item) => Target::item(item),
            None => Target::page(id),
        };
        let mut seen = Vec::new();
        for all in [false, true] {
            KNOWS_ALL.set(all);
            let got = preview_as(state, &target, "Acme".into(), |html| html).await;
            seen.push(got.map(|(_, html)| html.0).ok());
        }
        KNOWS_ALL.set(false);
        assert_eq!(seen[0], seen[1], "{step}: preview of {id} {item:?}");
        assert!(seen[0].is_some() || item.is_some(), "{step}: {id}");
    }
}
