//! A site as it is read for a build: its settings, its published pages and
//! items, and how each page of the new site is put together from them. A single
//! page is put together the same way, from only what it shows.

use super::build::Other;
use super::locals::{self, Belongs, Is, Locals};
use super::media::{Downloads, MediaFiles};
use super::nearby::Nearby;
use super::stock::{compares_names, Desk, Library, Stock};
use super::store::Listed;
use super::texts::Texts;
use super::voices::{In, Resolvers, Voice, Voices};
use super::{origin, parallel, redirects, PublishError};
use crate::addons::hooks::{About, Changers};
use crate::forms::page::{file as form_page, Frame};
use crate::render::{self, LongText, MediaSource, Subject, Template};
use gesso_core::content::address::Source as Address;
use gesso_core::content::value::references;
use gesso_core::content::{is_address, OnSite, Shape};
use gesso_db::glance::{self, Date, Linked, Speaks, Stretch, Version};
use gesso_db::locations::{Change, Setup};
use gesso_db::published::{self, LiveRow, PublishedItem, PublishedRow};
use gesso_db::{approvals, drafts, DbError};
use gesso_render::addon::Blocks;
use gesso_render::local;
use gesso_render::{
    fallback_home, not_found, not_found_site, own_page, render_page_with, site_files, Answer, At,
    CollectionItem, Crumb, Current, ExtensionRuntime, Feed, FeedEntry, FeedLink, Gaps, ImageAsset,
    ImageVariant, PageLinks, PageMeta, Partly, Question, Reads, RenderNode, RenderNodeKind,
    RenderOptions, RenderPage, RenderSite, Resolver, FEED_ENTRIES,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use tokio_stream::{Stream, StreamExt};

static NO_SEO: LazyLock<Map<String, Value>> = LazyLock::new(Map::new);

/// Items that are in memory in two shapes at once while they are read.
const PART: usize = 256;

/// What a page refers to, read from its tree and SEO settings.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct Uses {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub collections: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forms: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    /// Visitors can search there.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub search: bool,
    /// Blocks of add-ons, by their names.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub addons: Vec<String>,
}

impl Uses {
    pub(super) fn of(row: &PublishedRow) -> Result<Self, PublishError> {
        let page = row.parse()?;
        let tree = render::tree_with_props(&page);
        let mut uses = Self {
            aliases: redirects::aliases(&page.slug, &page.seo)?,
            ..Self::default()
        };
        render::listed_collections(&tree, &mut uses.collections);
        render::image_srcs(&tree, &mut uses.images);
        render::forms(&tree, &mut uses.forms);
        uses.search = render::searches(&tree);
        render::addon_blocks(&tree, &mut uses.addons);
        Ok(uses)
    }

    /// What these use together, each once.
    pub(super) fn all<'a>(all: impl Iterator<Item = &'a Self>) -> Self {
        let mut out = Self::default();
        for uses in all {
            out.collections.extend(uses.collections.iter().cloned());
            out.images.extend(uses.images.iter().cloned());
            out.forms.extend(uses.forms.iter().cloned());
            out.addons.extend(uses.addons.iter().cloned());
            out.search |= uses.search;
        }
        for words in [
            &mut out.collections,
            &mut out.images,
            &mut out.forms,
            &mut out.addons,
        ] {
            words.sort_unstable();
            words.dedup();
        }
        out
    }

    /// Whether all that matters to the site as a whole is among `others` too. Files
    /// and old addresses are for the caller to look at.
    pub(super) fn is_within(&self, others: &Self) -> bool {
        let all = |own: &[String], others: &[String]| own.iter().all(|one| others.contains(one));
        all(&self.collections, &others.collections)
            && all(&self.forms, &others.forms)
            && all(&self.addons, &others.addons)
            && (!self.search || others.search)
    }

    /// What `media` and the add-ons have for them, to notice when it changes.
    fn found(&self, media: &MediaFiles, blocks: &Blocks) -> Vec<String> {
        let images = self.images.iter();
        let images = images.flat_map(|src| [src.clone(), media.describe(src)]);
        let forms = self.forms.iter();
        images
            .chain(forms.filter_map(|id| media.form(id)))
            .chain(self.addons.iter().map(|name| {
                let key = blocks.get(name).map_or("", |block| &block.key);
                format!("{name} {key}")
            }))
            .collect()
    }
}

/// A published page or template as stored.
#[derive(Clone)]
pub(super) struct Row {
    pub row: PublishedRow,
    /// Hash of all of it.
    pub hash: String,
    pub uses: Uses,
}

impl Row {
    pub(super) fn new(row: PublishedRow) -> Result<Self, PublishError> {
        Ok(Self {
            hash: Self::hash_of(&row),
            uses: Uses::of(&row)?,
            row,
        })
    }

    pub(super) fn hash_of(row: &PublishedRow) -> String {
        hash([
            row.id.as_bytes(),
            row.slug.as_bytes(),
            row.title.as_bytes(),
            &row.published_at.to_le_bytes(),
            row.seo_json.as_bytes(),
            row.tree_json.as_bytes(),
        ])
    }
}

/// Length-prefixed parts, so no two different inputs hash alike.
pub(super) fn hash<'a>(parts: impl IntoIterator<Item = &'a [u8]>) -> String {
    let mut h = blake3::Hasher::new();
    for part in parts {
        h.update(&(part.len() as u64).to_le_bytes());
        h.update(part);
    }
    h.finalize().to_hex().to_string()
}

/// How a site is read.
pub(super) struct Ask<'a> {
    pub base_url: Option<&'a str>,
    /// Public address when neither `base_url` nor the site's settings have one.
    pub default_url: Option<&'a str>,
    pub pretty: bool,
    pub media_dir: Option<&'a Path>,
    /// Only what these show, for a single page. Otherwise everything.
    pub only: Option<&'a [&'a Uses]>,
    /// Items as they would be once published, with the id of their collection.
    pub drafts: Vec<(String, PublishedItem)>,
    /// Show the drafts of a collection while nothing of it is online, like the
    /// canvas. Never for visitors.
    pub stand_ins: bool,
    /// Every draft in the place of what is live. Never for visitors.
    pub all_drafts: bool,
    /// Next to this folder, long texts can wait on the disk.
    pub out: Option<&'a Path>,
    /// For a single page: the addresses around it. The items are read when
    /// [`Site::fill`] asks for them. Without it, everything is read at once.
    pub near: Option<Nearby>,
    /// With `near`, but as a build has it, for [`super::short`]: what is made
    /// from it goes online. It has what all pages use, and `rows` can be empty.
    pub part: Option<&'a Uses>,
    /// What nobody made yet, in the place of what is there.
    pub instead: Instead,
}

/// What a page is shown with instead of what the site has, before somebody makes
/// a change.
#[derive(Default)]
pub(crate) struct Instead {
    pub look: Option<crate::appearance::Appearance>,
    /// Everything about the locations.
    pub setup: Option<Setup>,
    /// One more change for many locations.
    pub change: Option<Change>,
}

/// An item as it is read, and its rich text.
type Stored = (PublishedItem, Vec<LongText>);

/// Items of one collection, next to `RenderSite::collections`.
pub(super) struct Loaded {
    /// Place in `Site::schema`.
    pub shape: usize,
    /// The search settings of each item.
    seo: Vec<Map<String, Value>>,
}

/// What a site began with, and the opening hours that it gave since.
struct Begun {
    starter: Option<String>,
    hours: Vec<String>,
}

/// Everything read from the database for one build.
pub(super) struct Site {
    id: String,
    begun: Begun,
    pub render: RenderSite,
    /// Its other languages.
    pub voices: Voices,
    opts: RenderOptions,
    extensions: ExtensionRuntime,
    /// Programs of add-ons that change pages. Nearly no site has any.
    pub changers: Arc<Changers>,
    appearance: crate::appearance::Appearance,
    globals: (Vec<Value>, Vec<Value>),
    pub media: MediaFiles,
    pub redirects: redirects::Map,
    pub schema: Vec<Shape>,
    pub(super) loaded: Vec<Loaded>,
    /// What it knows of its locations. Nearly no site has any.
    pub locals: Option<Locals>,
    pub texts: Texts,
    /// Slugs of the collections whose drafts stand in for live items.
    pub drafts_of: Vec<String>,
    /// Slugs of drafts that the menu leaves out.
    pub menu_drafts: Vec<String>,
    /// The addresses around a single page.
    pub near: Option<Nearby>,
    /// The items around it that were not read at once.
    pub(super) stock: Option<Stock>,
    pub(super) library: Library,
    /// By id of the collection: a key of everything a template brings along,
    /// and the template.
    templates: HashMap<String, (String, Template)>,
    /// Keys of the templates where visitors can look for a location.
    finders: HashSet<String>,
    finds_everywhere: bool,
    /// Path of every published page, and its title. With [`Site::leads`] only of
    /// those that somebody asked for.
    pub(super) titles: HashMap<String, String>,
    /// Hash of what every page shares.
    shared: String,
    /// Pages that went online after this moment tell more, see migration 0115.
    tells_since: i64,
    /// Items with an older day than that, and online since.
    tell_more: HashSet<String>,
    /// The business behind the site, from its own details that visitors can read.
    about: Option<Value>,
    /// Files of the library that items ask for, by the id of the item. Not kept
    /// for a preview.
    pub brings: HashMap<String, Vec<String>>,
    /// What all pages use together.
    pub uses: Uses,
    /// Where old addresses lead, looked up as links ask for them. Without it,
    /// `redirects` has all.
    pub leads: Option<Leads>,
}

/// See [`Site::leads`].
#[derive(Default)]
pub(super) struct Leads {
    pub known: HashMap<String, Option<String>>,
    pub asked: Mutex<BTreeSet<String>>,
}

/// What the finders on all pages show, by their language and what the page is about:
/// the same on thousands of pages, and it takes a look at every location.
#[derive(Default)]
struct Finders(Mutex<HashMap<FinderOf, Arc<str>>>);

/// The folder of the language, and the id of the entry.
type FinderOf = (Option<String>, Option<String>);

impl Finders {
    /// [`Site::finder_key`].
    fn key(&self, site: &Site, folder: Option<&str>, about: Option<&str>) -> Arc<str> {
        let known = || self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let of = (folder.map(str::to_owned), about.map(str::to_owned));
        if let Some(key) = known().get(&of) {
            return key.clone();
        }
        // Not while the others wait: each about something else has its own.
        let key: Arc<str> = site.finder_key(folder, about).into();
        known().insert(of, key.clone());
        key
    }
}

/// Something with a page of its own on the new site.
pub(super) struct Source<'a> {
    /// Path of its first page.
    pub path: String,
    /// Changes with everything the page is made from, except what its
    /// bindings read.
    pub key: String,
    pub what: What<'a>,
}

pub(super) enum What<'a> {
    Page(&'a Row),
    Item(Subject<'a>),
    /// The page about an entry at one location.
    There(Subject<'a>, &'a CollectionItem),
    /// A page that a location wrote.
    Own(Subject<'a>, &'a gesso_core::local::OwnPage),
}

impl<'a> What<'a> {
    /// The item that bindings outside a list read.
    pub(super) fn current(&self) -> Option<Current<'a>> {
        match self {
            Self::Page(_) => None,
            Self::Item(subject) | Self::There(subject, _) | Self::Own(subject, _) => {
                Some(Current {
                    collection: &subject.shape.collection.slug,
                    item: subject.item,
                })
            }
        }
    }
}

/// A page to put together.
#[derive(Clone)]
pub(super) struct Shown {
    pub what: Which,
    pub path: String,
    /// Of the list that is spread over pages.
    pub number: u32,
}

#[derive(Clone)]
pub(super) enum Which {
    Page(Arc<Row>),
    /// By id.
    Item(String),
}

/// A page ready to be written.
pub(super) struct Filled {
    pub page: RenderPage,
    pub reads: Reads,
    /// How many pages its list takes.
    pub pages: u32,
    pub cut: Vec<gesso_render::CutOff>,
    /// Nodes that would make the page too large.
    pub left_out: Vec<String>,
    /// Values that its location does not have, and where a text needs one.
    pub missing: BTreeSet<gesso_render::local::Missing>,
}

impl Site {
    /// The trade that its starter was chosen for. Only the checks ask: it takes
    /// every text of every starter, in all their languages.
    pub fn trade(&self) -> super::whole::Trade {
        let trade = super::whole::Trade::of(self.begun.starter.as_deref(), &self.id);
        let given = self.begun.hours.iter();
        given.fold(trade, |trade, hours| trade.open_at(hours))
    }

    pub(super) async fn load(
        pool: &sqlx::SqlitePool,
        found: gesso_core::content::Site,
        rows: &[Row],
        templates: &[(String, Row)],
        mut ask: Ask<'_>,
    ) -> Result<Self, PublishError> {
        let site_id = found.id.clone();
        let appearance = match (ask.instead.look.take(), ask.all_drafts) {
            (Some(look), _) => look,
            (None, true) => crate::appearance::load_drafts(pool, &site_id).await?,
            (None, false) => crate::appearance::load(pool, &site_id).await?,
        };
        let globals = appearance.globals();
        let mut conn = pool.acquire().await.map_err(DbError::from)?;
        let version = match ask.all_drafts {
            true => gesso_db::parts::Version::Draft,
            false => gesso_db::parts::Version::Live,
        };
        let near = ask.near.as_ref().filter(|_| ask.part.is_none());
        let here = near.map(|near| near.here().unwrap_or_default());
        let mut locals = Locals::load(&mut conn, &site_id, &mut ask.instead).await?;
        let mut voices = match near.is_some() && locals.is_none() {
            true => Voices::near(&mut conn, &found, &appearance, version, here).await?,
            false => Voices::load(&mut conn, &found, &appearance, version, here).await?,
        };
        drop(conn);
        let mut shared_uses = Uses::default();
        let spoken = voices.all.iter();
        let spoken = spoken.flat_map(|voice| voice.globals.0.iter().chain(&voice.globals.1));
        for tree in globals.0.iter().chain(&globals.1).chain(spoken) {
            render::image_srcs(tree, &mut shared_uses.images);
            render::addon_blocks(tree, &mut shared_uses.addons);
            render::forms(tree, &mut shared_uses.forms);
            render::listed_collections(tree, &mut shared_uses.collections);
            shared_uses.search |= render::searches(tree);
        }
        shared_uses.images.extend(appearance.pictures());
        let all: Vec<&Uses> = match ask.only {
            Some(only) => only
                .iter()
                .copied()
                .chain([&shared_uses])
                .collect::<Vec<_>>(),
            None => rows
                .iter()
                .chain(templates.iter().map(|(_, row)| row))
                .map(|row| &row.uses)
                .chain(ask.part)
                .chain([&shared_uses])
                .collect(),
        };
        let tried = locals.as_ref().and_then(Locals::trial_uses).cloned();
        let all: Vec<&Uses> = all.into_iter().chain(&tried).collect();
        let schema = published::site_schema(pool, &site_id).await?;
        let tells_since = sqlx::query_scalar("SELECT tells_since FROM sites WHERE id = ?")
            .bind(&site_id)
            .fetch_one(pool)
            .await
            .map_err(DbError::from)?;
        // On a site from after the update all of them do.
        let tell_more = match tells_since > 0 {
            true => published::tell_more(pool, &site_id).await?,
            false => HashSet::new(),
        };
        let about = match locals.is_none() && (ask.near.is_none() || ask.part.is_some()) {
            true => crate::start::business(pool, &site_id, found.starter()).await?,
            false => None,
        };
        let mut wanted: BTreeSet<&str> = all
            .iter()
            .flat_map(|u| u.collections.iter().map(String::as_str))
            .collect();
        if ask.only.is_none() {
            let paged = schema.iter().filter(|s| s.collection.route.is_some());
            wanted.extend(paged.map(|s| s.collection.slug.as_str()));
        }
        if let Some(locals) = &locals {
            let own = schema.iter().filter(|s| locals.needs(&s.collection.id));
            wanted.extend(own.map(|s| s.collection.slug.as_str()));
        }
        let reached = render::reached(&schema, wanted.iter().copied());
        let mut listed = Vec::new();
        let mut drafts_of = Vec::new();
        // Published items put the images of their fields on the page too.
        let mut read = Reading {
            texts: Texts::new(ask.out),
            media_ids: BTreeSet::new(),
            brings: HashMap::new(),
        };
        let mut stock = ask.near.is_some().then(|| Stock {
            version: match ask.all_drafts {
                true => Version::Draft,
                false => Version::Live,
            },
            own: Vec::new(),
            asked: HashSet::new(),
            known: Partly::default(),
            counted: Mutex::default(),
            naming: Mutex::default(),
            orders: Mutex::default(),
        });
        let mut conn = pool.acquire().await.map_err(DbError::from)?;
        for (at, shape) in schema.iter().enumerate() {
            if reached.contains(shape.collection.slug.as_str()) {
                let id = &shape.collection.id;
                let shape = Arc::new(shape.clone());
                let mut items = Vec::new();
                // Which location offers what is asked about all of them.
                let whole = locals.as_ref().is_some_and(|locals| locals.needs(id));
                let nothing = match &mut stock {
                    Some(stock) if !whole => {
                        // Drafts can stand in for all of it, which are not many.
                        let any = Stretch {
                            oldest: false,
                            after: None,
                            skip: 0,
                            most: 1,
                        };
                        let nothing = ask.stand_ins
                            && glance::dates(&mut conn, id, stock.version, None, any)
                                .await?
                                .is_empty();
                        let whole = nothing.then(|| shape.collection.slug.clone());
                        stock.known.whole.extend(whole);
                        nothing
                    }
                    _ => {
                        let rows = match ask.all_drafts {
                            true => drafts::item_rows(&mut conn, id),
                            false => published::all_rows(&mut conn, id),
                        };
                        (items, read) = items_of(rows, &shape, read).await?;
                        if let Some(stock) = &mut stock {
                            let ids = items.iter().map(|(item, _)| item.id.clone());
                            stock.asked.extend(ids);
                            stock.known.whole.insert(shape.collection.slug.clone());
                        }
                        items.is_empty()
                    }
                };
                if nothing && ask.stand_ins {
                    let drafts = published::stand_ins(&mut conn, id);
                    (items, read) = items_of(drafts, &shape, read).await?;
                    if !items.is_empty() {
                        drafts_of.push(shape.collection.slug.clone());
                    }
                }
                listed.push((at, items));
            }
        }
        if voices.several() && ask.near.is_some() {
            let mut own: Vec<&str> = ask.drafts.iter().map(|(_, item)| &*item.id).collect();
            // Lists of the drafts that stand in are made here, by what they refer to.
            for (at, items) in &listed {
                for (item, _) in items {
                    let links = references(&schema[*at].fields, &item.data);
                    own.extend(links.into_iter().map(|link| link.id));
                    own.push(&item.id);
                }
            }
            voices.learn(&mut conn, None, own).await?;
        }
        // Where changes need approval, a collection can be set up without. So
        // its name and its feed wait for the first item that is approved.
        let waits = !ask.all_drafts && approvals::required(&mut conn, &site_id).await?;
        let mut filled = match waits {
            true => Some(published::filled_in(&mut conn, &site_id).await?),
            false => None,
        };
        if let Some(filled) = &mut filled {
            filled.extend(ask.drafts.iter().map(|(collection, _)| collection.clone()));
        }
        drop(conn);
        let mut new_paths = Vec::new();
        for (collection, item) in std::mem::take(&mut ask.drafts) {
            let own = schema.iter().find(|s| s.collection.id == collection);
            new_paths.extend(own.and_then(|s| s.collection.path_of(&item.slug)));
            let of = |(at, _): &&mut (usize, _)| schema[*at].collection.id == collection;
            let Some((at, items)) = listed.iter_mut().find(of) else {
                continue;
            };
            let shape = &schema[*at];
            read.media_ids.extend(media_of(shape, &item, &[]));
            if let Some(stock) = &mut stock {
                stock.asked.insert(item.id.clone());
                stock.own.push((collection, item.clone()));
            }
            items.retain(|(old, _): &Stored| old.id != item.id);
            let at = items.partition_point(|(i, _)| i.slug < item.slug);
            items.insert(at, (item, Vec::new()));
        }
        let mut own_srcs = Vec::new();
        if let Some(locals) = &mut locals {
            let place = listed.iter_mut().find(|(at, _)| locals.has(&schema[*at]));
            if let Some((at, items)) = place {
                let shape = &schema[*at];
                let zone = found.time_zone();
                let all = items.iter_mut().map(|(item, _)| item);
                own_srcs = locals.read(shape, all, &voices, &zone);
                for (at, items) in &mut listed {
                    if !locals.lists(&schema[*at]) {
                        continue;
                    }
                    let all = items.iter_mut().map(|(item, _)| item);
                    locals.price_everywhere(all, &voices, &zone);
                }
            }
            let place = listed.iter().find(|(at, _)| locals.has(&schema[*at]));
            if let Some((at, items)) = place {
                for (item, texts) in items {
                    read.media_ids.extend(media_of(&schema[*at], item, texts));
                }
            }
        }
        let Reading {
            texts,
            media_ids,
            brings,
        } = read;
        let media_ids: Vec<String> = media_ids.into_iter().collect();
        let srcs = all.iter().flat_map(|u| &u.images).chain(&own_srcs);
        let srcs: BTreeSet<&String> = srcs.collect();
        let uses = Uses::all(all.iter().copied());
        let library = Library {
            pool: pool.clone(),
            dir: ask.media_dir.map(Path::to_path_buf),
        };
        let mut media = library.files(srcs, &media_ids).await?;
        let forms: BTreeSet<String> = all.iter().flat_map(|u| &u.forms).cloned().collect();
        let lang = origin::language(&found);
        voices.read_forms(pool, &site_id, &forms).await?;
        media.forms = crate::forms::embedded(pool, &site_id, (&lang, ""), forms).await?;
        let mut head = crate::site::head(pool, &site_id, &appearance, ask.media_dir).await?;
        if locals.as_ref().is_some_and(Locals::is_on) {
            head.finder = crate::site::finder_src();
        }
        if let Some((font, dir)) = head.font.as_ref().zip(ask.media_dir) {
            media.add(dir, crate::site::font_names(font, dir)?);
        }
        let base_url = origin::public_url(&found, ask.base_url, ask.default_url);
        let feeds: Vec<FeedLink> = match base_url.is_empty() {
            true => Vec::new(),
            false => {
                let is_shown = |s: &&Shape| {
                    let filled = filled.as_ref();
                    filled.is_none_or(|filled| filled.contains(&s.collection.id))
                };
                let shown = schema.iter().filter(is_shown);
                shown.filter_map(|s| feed_link(s, &found.name)).collect()
            }
        };
        let spoken = match voices.all.is_empty() || feeds.is_empty() {
            true => BTreeSet::new(),
            false => {
                let folders: Vec<&str> = voices.all.iter().map(|v| v.folder.as_str()).collect();
                let mut conn = pool.acquire().await.map_err(DbError::from)?;
                gesso_db::translations::filled_in(&mut conn, &site_id, &folders).await?
            }
        };
        let feeds_in = |folder: &str| -> Vec<FeedLink> {
            let own = schema
                .iter()
                .filter(|s| spoken.contains(&(s.collection.id.clone(), folder.to_owned())));
            let own = own.filter_map(|s| feed_link(s, &found.name));
            let own = own.filter(|link| feeds.iter().any(|main| main.route == link.route));
            own.map(|link| FeedLink {
                route: format!("{folder}/{}", link.route),
                ..link
            })
            .collect()
        };
        let more = voices.all.iter().flat_map(|voice| feeds_in(&voice.folder));
        let more: Vec<FeedLink> = more.collect();
        let feed_files: Vec<String> = (feeds.iter().chain(&more))
            .flat_map(FeedLink::files)
            .collect();
        let others = voices.lead_to(&appearance);
        let leads_to = || {
            appearance
                .leads_to()
                .chain(others.iter().map(String::as_str))
        };
        type Words = HashMap<String, String>;
        let (redirects, titles, offline, led): (_, Words, HashSet<String>, Words) = match &mut ask
            .near
        {
            Some(near) => {
                near.add(new_paths.into_iter().chain(feed_files));
                let mut conn = pool.acquire().await.map_err(DbError::from)?;
                near.look(&mut conn, leads_to()).await?;
                let offline = leads_to().filter(|path| near.offline(path));
                let offline = offline.map(str::to_owned).collect();
                let led = leads_to().filter_map(|path| Some((path, near.led(path)?)));
                let led = led.map(|(path, to)| (path.to_owned(), to.to_owned()));
                (redirects::Map::new(), Words::new(), offline, led.collect())
            }
            None => {
                let paths = [new_paths, feed_files].concat();
                let menu = leads_to().collect();
                let found =
                    Addresses::load(pool, &site_id, rows, &paths, &menu, ask.all_drafts).await?;
                let titles = rows
                    .iter()
                    .map(|r| (r.row.slug.clone(), r.row.title.clone()));
                (found.redirects, titles.collect(), found.offline, found.led)
            }
        };
        let menus = leads_to().chain(led.values().map(String::as_str));
        let menus: Vec<String> = menus.map(str::to_owned).collect();
        let mut conn = pool.acquire().await.map_err(DbError::from)?;
        voices.learn(&mut conn, menus, None).await?;
        drop(conn);
        let shown = appearance.follow(&led, |_| false);
        let voice_feeds = more;
        let hidden = shown.leads_to().filter(|path| offline.contains(*path));
        let menu_drafts = hidden.map(str::to_owned).collect();
        let extensions = crate::extensions::runtime_for_site(pool, &site_id).await?;
        let changers = Arc::new(Changers::load(pool, &site_id).await?);
        let made: Vec<(String, String, gesso_db::published::PublishedPage)> = templates
            .iter()
            .map(|(id, row)| {
                let mut parts = row.uses.found(&media, &extensions.blocks);
                parts.push(row.hash.clone());
                let key = hash(parts.iter().map(String::as_bytes));
                Ok((id.clone(), key, row.row.parse()?))
            })
            .collect::<Result<_, DbError>>()?;
        if let Some(locals) = &mut locals {
            if let Some((_, row)) = &locals.trial {
                let key = locals::trial_key(row, row.uses.found(&media, &extensions.blocks));
                locals.template = Some((key, Template::of(&row.row.parse()?, &media)));
            }
        }
        let finds = |uses: &Uses| uses.addons.iter().any(|name| name == local::FINDER);
        let finders = templates.iter().filter(|(_, row)| finds(&row.uses));
        let finders = finders.map(|(key, _)| key.clone()).collect();
        let mut shell = shown.shell(&offline);
        let logo = shell.header.as_mut().and_then(|h| h.logo.as_mut());
        if let Some((logo, found)) =
            logo.and_then(|logo| media.resolve(&logo.src).map(|f| (logo, f)))
        {
            *logo = found;
        }
        let templates = made
            .into_iter()
            .map(|(id, key, page)| (id, (key, Template::of(&page, &media))))
            .collect();
        let languages = voices.listed(&|folder| match &ask.near {
            Some(near) => near.opens(folder) == Some(true),
            None => titles.contains_key(folder),
        });
        let mut conn = pool.acquire().await.map_err(DbError::from)?;
        let begun = Begun {
            starter: found.starter().map(str::to_owned),
            hours: crate::start::given_hours(&mut conn, &site_id).await?,
        };
        drop(conn);
        let mut site = Self {
            id: site_id,
            voices,
            begun,
            render: RenderSite {
                feeds,
                search: origin::searchable(&found),
                lookup: all.iter().any(|uses| uses.search),
                base_url,
                lang,
                zone: found.time_zone(),
                name: found.name,
                pages: Vec::new(),
                collections: Vec::new(),
                favicon: appearance
                    .favicon()
                    .map(|src| media.resolve(&src).map_or(src, tab_icon)),
                webfont_href: appearance.webfont_href(),
                webfont_family: appearance.webfont_family(),
                head_html: appearance.head_html(),
                code: appearance.code(),
                head,
                shell,
                languages,
                folder: String::new(),
                mirrored: false,
            },
            opts: if ask.pretty {
                RenderOptions::pretty()
            } else {
                RenderOptions::default()
            },
            extensions,
            changers,
            appearance,
            globals,
            media,
            redirects,
            schema,
            loaded: Vec::new(),
            locals,
            finders,
            finds_everywhere: finds(&shared_uses),
            texts,
            drafts_of,
            menu_drafts,
            near: ask.near.filter(|_| ask.part.is_none()),
            stock,
            library,
            templates,
            titles,
            shared: String::new(),
            tells_since,
            tell_more,
            about,
            brings,
            uses,
            leads: ask.part.map(|_| Leads::default()),
        };
        site.voices.dress(
            &site.render,
            &site.appearance,
            (&offline, &led),
            &|folder| {
                let own = voice_feeds
                    .iter()
                    .filter(|link| link.route.split('/').next() == Some(folder));
                own.cloned().collect()
            },
        );
        if site.stock.is_none() || ask.part.is_some() {
            site.fingerprint(&shared_uses)?;
        }
        super::blocking(move || {
            for (place, (shape, items)) in listed.into_iter().enumerate() {
                let collection = &site.schema[shape].collection;
                site.render.collections.push(gesso_render::Collection {
                    slug: collection.slug.clone(),
                    sort: collection.settings.sort.clone(),
                    items: Vec::with_capacity(items.len()),
                });
                let seo = Vec::with_capacity(items.len());
                site.loaded.push(Loaded { shape, seo });
                site.add(place, items);
            }
            site.settle();
            Ok(site)
        })
        .await
    }

    /// Finds the items of this site.
    pub(super) fn resolvers(&self) -> Resolvers<'_> {
        let render = &self.render;
        let resolver = Resolver::new(&render.collections, &render.lang).in_zone(&render.zone);
        let resolver = match &self.stock {
            Some(stock) => resolver.partly(&stock.known),
            None => resolver,
        };
        Resolvers::new(resolver, &self.voices)
    }

    /// Put these pages together, and read what they show as long as something is
    /// missing. `more` are ids of items that somebody asks about besides. There
    /// is nothing for an item that is not there.
    pub(super) async fn fill(
        mut self,
        shown: Vec<Shown>,
        more: Vec<String>,
    ) -> Result<(Self, Vec<Option<Filled>>), PublishError> {
        if let Some(near) = &mut self.near {
            let above: Vec<&str> = (shown.iter())
                .flat_map(|shown| above(&shown.path))
                .collect();
            let mut conn = self.library.pool.acquire().await.map_err(DbError::from)?;
            near.look(&mut conn, above.iter().copied()).await?;
            let titles = above.into_iter();
            let titles = titles.filter_map(|path| Some((path.to_owned(), near.title(path)?)));
            self.titles.extend(titles);
            let pages = shown.iter().filter_map(|shown| match &shown.what {
                Which::Page(row) => Some(&*row.row.id),
                Which::Item(_) => None,
            });
            self.voices.learn(&mut conn, None, pages).await?;
        }
        let mut missing = Gaps {
            items: more.into_iter().collect(),
            ..Gaps::default()
        };
        missing
            .items
            .extend(shown.iter().filter_map(|s| match &s.what {
                Which::Item(id) => Some(id.clone()),
                Which::Page(_) => None,
            }));
        let shown = Arc::new(shown);
        loop {
            self = self.read(missing).await?;
            let all = shown.clone();
            let filled;
            (self, filled, missing) = super::blocking(move || {
                let resolvers = self.resolvers();
                let filled = super::parallel_each(&all, |shown| {
                    let what = match &shown.what {
                        Which::Page(row) => Some(What::Page(row)),
                        Which::Item(id) => self.find(id).map(What::Item),
                    };
                    what.map(|what| {
                        self.page(&what, &shown.path, shown.number, resolvers.at(&shown.path))
                    })
                    .transpose()
                });
                let filled: Vec<Option<Filled>> = filled.into_iter().collect::<Result<_, _>>()?;
                let mut gaps = Gaps::default();
                for resolver in resolvers.all() {
                    let found = resolver.gaps();
                    gaps.items.extend(found.items);
                    gaps.lists.extend(found.lists);
                }
                drop(resolvers);
                Ok((self, filled, gaps))
            })
            .await?;
            if let Some(stock) = &self.stock {
                missing.items.retain(|id| !stock.asked.contains(id));
            }
            if missing.items.is_empty() && missing.lists.is_empty() {
                let mut filled = filled;
                self.lead_near(&shown, &mut filled).await?;
                return Ok((self, filled));
            }
        }
    }

    /// [`Self::lead`] for single pages: looks up where their links lead.
    async fn lead_near(
        &mut self,
        shown: &[Shown],
        filled: &mut [Option<Filled>],
    ) -> Result<(), PublishError> {
        let Some(mut near) = self.near.take() else {
            return Ok(());
        };
        let pages = filled.iter_mut().flatten();
        let paths: Vec<String> = pages
            .flat_map(|filled| Self::paths_in(&mut filled.page))
            .collect();
        let mut conn = self.library.pool.acquire().await.map_err(DbError::from)?;
        near.look(&mut conn, paths.iter().map(String::as_str))
            .await?;
        let led = paths.iter().filter_map(|path| near.led(path));
        let led: Vec<String> = led.map(str::to_owned).collect();
        self.voices
            .learn(&mut conn, paths.into_iter().chain(led), None)
            .await?;
        self.near = Some(near);
        for (shown, filled) in shown.iter().zip(filled) {
            if let Some(filled) = filled {
                self.lead(filled, &shown.path);
            }
        }
        Ok(())
    }

    /// Read items by id, and those that lists ask for.
    pub(super) async fn read(mut self, missing: Gaps) -> Result<Self, PublishError> {
        let Some(mut stock) = self.stock.take() else {
            return Ok(self);
        };
        let mut ids = missing.items;
        let answers = self.ask(&stock, &missing.lists).await?;
        for (question, answer) in missing.lists.into_iter().zip(answers) {
            ids.extend(answer.ids.iter().cloned());
            stock.known.answers.push((question, answer));
        }
        let ids: Vec<String> = ids
            .into_iter()
            .filter(|id| stock.asked.insert(id.clone()))
            .collect();
        let known = ids.iter().map(String::as_str);
        self.voices
            .learn(&mut *self.library.conn().await?, None, known)
            .await?;
        let found = match ids.is_empty() {
            true => Vec::new(),
            false => glance::rows(&mut *self.library.conn().await?, stock.version, &ids).await?,
        };
        self.stock = Some(stock);
        let mut rows: HashMap<String, Vec<LiveRow>> = HashMap::new();
        for found in found {
            rows.entry(found.collection_id).or_default().push(found.row);
        }
        let mut read = Reading {
            texts: std::mem::replace(&mut self.texts, Texts::new(None)),
            media_ids: BTreeSet::new(),
            brings: std::mem::take(&mut self.brings),
        };
        let mut made = Vec::new();
        for (at, loaded) in self.loaded.iter().enumerate() {
            let shape = &self.schema[loaded.shape];
            if let Some(rows) = rows.remove(&shape.collection.id) {
                let shape = Arc::new(shape.clone());
                let rows = tokio_stream::iter(rows.into_iter().map(Ok));
                let items;
                (items, read) = items_of(rows, &shape, read).await?;
                made.push((at, items));
            }
        }
        self.texts = read.texts;
        self.brings = read.brings;
        let media_ids: Vec<String> = read.media_ids.into_iter().collect();
        if !media_ids.is_empty() {
            self.media.extend(self.library.files([], &media_ids).await?);
        }
        for (at, items) in made {
            self.add(at, items);
        }
        self.settle();
        Ok(self)
    }

    /// What these pages of lists have now. Their items are not read for that.
    async fn ask(
        &mut self,
        stock: &Stock,
        lists: &[Question],
    ) -> Result<Vec<Answer>, PublishError> {
        let mut conn = self.library.conn().await?;
        if (lists.iter()).any(|question| compares_names(&self.schema, question)) {
            self.voices.learn_all(&mut conn).await?;
        }
        let around = (lists.iter()).filter_map(|question| question.current.as_deref());
        self.voices.learn(&mut conn, None, around).await?;
        drop(conn);
        let reached = self.render.collections.iter().map(|c| c.slug.clone());
        let desk = Desk {
            library: &self.library,
            schema: &self.schema,
            reached: &reached.collect(),
            lang: &self.render.lang,
            zone: &self.render.zone,
            tongue: &|folder| self.voices.tongue(folder),
        };
        stock.prepare(&desk, lists).await?;
        let mut out = Vec::with_capacity(lists.len());
        for question in lists {
            let current = question.current.as_ref().and_then(|id| self.find(id));
            let current = current.map(|c| (c.shape.collection.slug.as_str(), c.item));
            out.push(stock.answer(&desk, question, current).await?);
        }
        Ok(out)
    }

    /// The same for lists that no page is made with yet.
    pub(super) async fn answers(
        &mut self,
        lists: &[Question],
    ) -> Result<Vec<Answer>, PublishError> {
        let Some(stock) = self.stock.take() else {
            return Ok(vec![Answer::default(); lists.len()]);
        };
        let answers = self.ask(&stock, lists).await;
        self.stock = Some(stock);
        answers
    }

    /// Items of the collection at this place, with what the library has for
    /// them.
    fn add(&mut self, at: usize, items: Vec<Stored>) {
        let shape = &self.schema[self.loaded[at].shape];
        for (mut item, texts) in items {
            self.loaded[at].seo.push(std::mem::take(&mut item.seo));
            let item = render::item_with(shape, &item, texts, &self.media);
            self.render.collections[at].items.push(item);
        }
    }

    fn settle(&mut self) {
        if let Some(mut locals) = self.locals.take() {
            let all = self.loaded.iter().zip(&self.render.collections);
            let all: Vec<_> = all
                .map(|(loaded, items)| (&self.schema[loaded.shape], items.items.as_slice()))
                .collect();
            locals.settle(&all, &self.voices, !self.media.forms.is_empty());
            self.locals = Some(locals);
        }
    }

    /// Without a menu, a header and a footer, to show a piece of a page.
    pub(super) fn without_shell(mut self) -> Self {
        let shell = &mut self.render.shell;
        shell.menu.clear();
        shell.header = None;
        shell.footer = None;
        self.globals = <_>::default();
        for voice in &mut self.voices.all {
            voice.render.shell = self.render.shell.clone();
            voice.globals = <_>::default();
        }
        self
    }

    /// Hash what every page shares, without the collections.
    fn fingerprint(&mut self, globals: &Uses) -> Result<(), PublishError> {
        let json = |v: Result<Vec<u8>, serde_json::Error>| v.map_err(DbError::from);
        let mut parts = vec![
            binary_stamp().into_bytes(),
            json(serde_json::to_vec(&self.render))?,
            json(serde_json::to_vec(&self.appearance))?,
            json(serde_json::to_vec(&self.globals))?,
            format!("{:?}", self.opts).into_bytes(),
            format!("{:?}", self.extensions).into_bytes(),
        ];
        let found = globals
            .found(&self.media, &self.extensions.blocks)
            .into_iter();
        parts.extend(found.map(String::into_bytes));
        parts.extend(self.changers.key().map(String::into_bytes));
        self.shared = hash(parts.iter().map(Vec::as_slice));
        for voice in &mut self.voices.all {
            let forms: BTreeMap<_, _> = voice.forms.iter().collect();
            let own = [
                self.shared.clone().into_bytes(),
                json(serde_json::to_vec(&voice.render))?,
                json(serde_json::to_vec(&voice.globals))?,
                json(serde_json::to_vec(&forms))?,
            ];
            voice.shared = hash(own.iter().map(Vec::as_slice));
        }
        Ok(())
    }

    /// Everything that gets a page, pages first.
    pub(super) fn sources<'s>(&'s self, rows: &'s [Row], hashes: &Hashes<'s>) -> Vec<Source<'s>> {
        let finders = Finders::default();
        // Keys without the list of all locations, where that is part of one.
        let mut alone: HashMap<&'s str, String> = HashMap::new();
        let mut out: Vec<Source<'s>> = parallel(rows, |row| Source {
            path: row.row.slug.clone(),
            key: self.page_key(row, &finders),
            what: What::Page(row),
        });
        for (loaded, collection) in self.loaded.iter().zip(&self.render.collections) {
            let shape = &self.schema[loaded.shape];
            let Some(route) = &shape.collection.route else {
                continue;
            };
            // Of the main language, and of each of the others.
            let of = |folder: &str| {
                let slug = match folder {
                    "" => "x".to_owned(),
                    folder => format!("{folder}/x"),
                };
                let crumbs = self.crumbs(&gesso_core::languages::item_path(route, &slug));
                let key = [self.shape_key(shape, &slug), self.crumbs_key(&crumbs)];
                (self.shared_at(&slug).to_owned(), key)
            };
            let main = of("");
            let others = self.voices.all.iter();
            let others: HashMap<&str, _> = others
                .map(|voice| (voice.folder.as_str(), of(&voice.folder)))
                .collect();
            let pairs: Vec<_> = collection.items.iter().zip(&loaded.seo).collect();
            let items = parallel(&pairs, |(item, seo)| {
                let seo_json = Value::Object((*seo).clone()).to_string();
                let path = gesso_core::languages::item_path(route, &item.slug);
                let folder = gesso_core::languages::split(&item.slug).0;
                let own = folder.and_then(|folder| others.get(folder));
                let (shared, [key, crumbs]) = own.unwrap_or(&main);
                let same = self.same_key(&item.id, &path);
                let own_hash = hashes.of(&item.id);
                let mut parts = vec![
                    shared.as_bytes(),
                    key.as_bytes(),
                    crumbs.as_bytes(),
                    &own_hash,
                    seo_json.as_bytes(),
                ];
                parts.extend(same.as_deref().map(str::as_bytes));
                let place = self.place_key(item);
                parts.extend(place.as_ref().map(|key| key.as_slice()));
                let finder = self.finder_of(shape, item, &finders);
                let bare = finder.is_some().then(|| hash(parts.iter().copied()));
                parts.extend(finder.as_deref().map(str::as_bytes));
                let key = hash(parts);
                let source = Source {
                    path,
                    key,
                    what: What::Item(self.subject(shape, item, seo)),
                };
                (source, bare)
            });
            let items = items.into_iter().map(|(source, bare)| {
                if let (What::Item(subject), Some(bare)) = (&source.what, bare) {
                    alone.insert(subject.item.id.as_str(), bare);
                }
                source
            });
            let mut items: Vec<Source<'s>> = items.collect();
            // By slug, those of another language stand among the others. A small
            // publish knows only the paths, and has to come to the same order.
            items.sort_by(|a, b| a.path.cmp(&b.path));
            // Publishing refuses an address that is taken, so this only
            // happens when the database was edited by hand.
            let free = |s: &Source<'_>| !self.titles.contains_key(&s.path);
            out.extend(items.into_iter().filter(free));
        }
        self.add_below(&mut out, &alone);
        out
    }

    /// Add the pages below those of the locations. A finder there shows only
    /// the location itself, so they are made again for its own values and not
    /// for those of all the others: `alone` has the keys without them.
    fn add_below<'s>(&'s self, out: &mut Vec<Source<'s>>, alone: &HashMap<&'s str, String>) {
        let below = self.below();
        if below.is_empty() {
            return;
        }
        let keys: HashMap<&str, &str> = out
            .iter()
            .filter_map(|source| match &source.what {
                What::Item(subject) => Some((subject.item.id.as_str(), source.key.as_str())),
                _ => None,
            })
            .collect();
        let made = parallel(&below, |below| {
            let subject = |(at, n): (usize, usize)| {
                let shape = &self.schema[self.loaded[at].shape];
                let item = &self.render.collections[at].items[n];
                self.subject(shape, item, &self.loaded[at].seo[n])
            };
            let place = subject(below.place);
            let key_of = |id: &str| {
                let bare = alone.get(id).map(String::as_str);
                let key = bare.or_else(|| keys.get(id).copied());
                key.unwrap_or_default().as_bytes()
            };
            let (what, more) = match below.is {
                Is::Entry(at, n) => {
                    let entry = subject((at, n));
                    let more = key_of(&entry.item.id);
                    (What::There(entry, place.item), more)
                }
                Is::Own(page) => (What::Own(place, page), &b"own"[..]),
            };
            Source {
                path: below.path.clone(),
                key: hash([key_of(&place.item.id), more]),
                what,
            }
        });
        let taken: HashSet<&str> = out.iter().map(|source| source.path.as_str()).collect();
        let free = made.into_iter();
        let free: Vec<_> = free.filter(|s| !taken.contains(s.path.as_str())).collect();
        out.extend(free);
    }

    /// Changes with what a finder on the page of this item shows.
    fn finder_of(
        &self,
        shape: &Shape,
        item: &CollectionItem,
        finders: &Finders,
    ) -> Option<Arc<str>> {
        if self.finders.is_empty() && !self.finds_everywhere {
            return None;
        }
        let id = &shape.collection.id;
        let mut own = self.finders.iter();
        if !self.finds_everywhere && !own.any(|key| key.split('/').next() == Some(id)) {
            return None;
        }
        let what = What::Item(self.subject(shape, item, &NO_SEO));
        let belongs = self.belongs(&what);
        // It shows itself there, which is in its key.
        if belongs.place.is_some() {
            return None;
        }
        let about = belongs.about();
        let folder = gesso_core::languages::split(&item.slug).0;
        Some(finders.key(self, folder, about))
    }

    /// `item` need not be one of the published ones.
    pub(super) fn subject<'s>(
        &'s self,
        shape: &'s Shape,
        item: &'s CollectionItem,
        seo: &'s Map<String, Value>,
    ) -> Subject<'s> {
        let tried = self.locals.as_ref().and_then(|l| l.template_of(&item.id));
        let template = || self.template(&shape.collection.id, &item.slug);
        Subject {
            schema: &self.schema,
            shape,
            item,
            seo,
            template: tried.or_else(|| template().map(|(_, template)| template)),
        }
    }

    /// The template for an item with this slug, in its language if there is one.
    fn template(&self, collection: &str, slug: &str) -> Option<&(String, Template)> {
        let own = self.voices.of_item(slug).and_then(|voice| {
            let key = published::design_key(collection, Some(&voice.folder));
            self.templates.get(&key)
        });
        own.or_else(|| self.templates.get(collection))
    }

    fn shared_at(&self, path: &str) -> &str {
        let own = self.voices.at(path);
        own.map_or(&self.shared, |voice| &voice.shared)
    }

    /// Changes when the page gets or loses another language.
    fn same_key(&self, id: &str, path: &str) -> Option<String> {
        let all = self.voices.alternates(id, path);
        let all = all.iter().map(|a| format!("{} {}", a.lang, a.slug));
        let all: Vec<String> = all.collect();
        (!all.is_empty()).then(|| all.join("\n"))
    }

    /// The item called `id`, if its collection was read.
    pub(super) fn find(&self, id: &str) -> Option<Subject<'_>> {
        let mut loaded = self.loaded.iter().zip(&self.render.collections);
        loaded.find_map(|(loaded, collection)| {
            let at = collection.items.iter().position(|item| item.id == id)?;
            let shape = &self.schema[loaded.shape];
            Some(self.subject(shape, &collection.items[at], &loaded.seo[at]))
        })
    }

    /// [`Hashes::name_of`].
    pub(super) fn name_of(&self, id: &str) -> String {
        let own = self.find(id);
        own.map_or_else(String::new, |own| name_hash(own.item))
    }

    /// Whether the items of this collection have a published template.
    pub(super) fn has_template(&self, collection_id: &str) -> bool {
        self.templates.contains_key(collection_id)
    }

    /// What a browser may do with a draft of `page`.
    pub(super) fn preview_policy(&self, page: &RenderPage) -> String {
        let pages = [PageMeta::of(&self.render, page)];
        gesso_render::SitePolicy::for_site(&self.render, &pages, &self.extensions).preview()
    }

    /// The front page, or that of a language.
    pub(super) fn is_front(&self, path: &str) -> bool {
        path.is_empty() || self.voices.all.iter().any(|voice| voice.folder == path)
    }

    fn page_key(&self, row: &Row, finders: &Finders) -> String {
        let shared = self.shared_at(&row.row.slug).to_owned();
        let mut parts = vec![shared, row.hash.clone()];
        let about = self.about.as_ref().filter(|_| self.is_front(&row.row.slug));
        parts.extend(about.map(Value::to_string));
        parts.extend(self.same_key(&row.row.id, &row.row.slug));
        parts.extend(row.uses.found(&self.media, &self.extensions.blocks));
        parts.push(self.crumbs_key(&self.crumbs(&row.row.slug)));
        let finds = row.uses.addons.iter().any(|name| name == local::FINDER);
        if self.locals.is_some() && (finds || self.finds_everywhere) {
            let voice = self.voices.at(&row.row.slug);
            let folder = voice.map(|voice| voice.folder.as_str());
            parts.push(finders.key(self, folder, None).to_string());
        }
        hash(parts.iter().map(String::as_bytes))
    }

    /// What an item page takes from its collection and its template.
    fn shape_key(&self, shape: &Shape, slug: &str) -> String {
        if let Some((key, _)) = self.template(&shape.collection.id, slug) {
            let face = shape.face(OnSite::Items).unwrap_or_default();
            return hash([key.as_bytes(), face.as_bytes()]);
        }
        // The built-in layout also asks whether what a field refers to has pages.
        let mut parts = vec![shape.face(OnSite::BuiltIn).unwrap_or_default()];
        for slug in shape.fields.iter().filter_map(|f| f.refers_to()) {
            let target = self.schema.iter().find(|s| s.collection.slug == slug);
            let pages = target.is_some_and(|s| s.collection.route.is_some());
            parts.push(format!("{slug} {pages}"));
        }
        hash(parts.iter().map(String::as_bytes))
    }

    /// The published pages above `path`, the front page first.
    fn crumbs(&self, path: &str) -> Vec<Crumb> {
        if path.is_empty() {
            return Vec::new();
        }
        let render = self.voices.render(path, &self.render);
        let home = render.home();
        let home = home.trim_matches('/');
        let front = Crumb {
            title: self.render.name.clone(),
            slug: home.to_owned(),
        };
        let above = above(path).filter(|slug| *slug != home);
        let above = above.filter_map(|slug| {
            Some(Crumb {
                title: self.titles.get(slug)?.clone(),
                slug: slug.to_owned(),
            })
        });
        [front].into_iter().chain(above).collect()
    }

    /// What is above a page of the location `place`.
    fn crumbs_below(&self, place: &CollectionItem) -> Vec<Crumb> {
        let path = place.url.as_deref().unwrap_or_default().trim_matches('/');
        let own = Crumb {
            title: place.title.clone(),
            slug: path.to_owned(),
        };
        self.crumbs(path).into_iter().chain([own]).collect()
    }

    /// The page about an entry at a location, in the other languages that have
    /// both.
    fn alternates_there(
        &self,
        subject: &Subject<'_>,
        place: &CollectionItem,
        path: &str,
    ) -> Vec<gesso_render::Alternate> {
        let places = self.voices.alternates(&place.id, "");
        let entries = self.voices.alternates(&subject.item.id, "");
        let own = self.voices.render(path, &self.render).lang.as_str();
        let last = |path: &str| path.rsplit('/').next().unwrap_or_default().to_owned();
        let list = path.rsplit('/').nth(1).unwrap_or_default();
        let there = places.into_iter().filter_map(|mut place| {
            let entry = entries.iter().find(|entry| entry.lang == place.lang)?;
            place.slug = match place.lang == own {
                true => path.to_owned(),
                false => format!("{}/{list}/{}", place.slug, last(&entry.slug)),
            };
            Some(place)
        });
        let there: Vec<_> = there.collect();
        if there.len() < 2 {
            Vec::new()
        } else {
            there
        }
    }

    fn crumbs_key(&self, crumbs: &[Crumb]) -> String {
        let parts = crumbs.iter().flat_map(|c| [&c.title, &c.slug]);
        hash(parts.map(String::as_bytes))
    }

    /// Page `number` of `what` at `path`, with everything in place.
    pub(super) fn page(
        &self,
        what: &What<'_>,
        path: &str,
        number: u32,
        resolver: &Resolver<'_>,
    ) -> Result<Filled, PublishError> {
        self.seen(what, resolver, true, |resolver| {
            self.page_with(what, path, number, resolver)
        })
    }

    fn page_with(
        &self,
        what: &What<'_>,
        path: &str,
        number: u32,
        resolver: &Resolver<'_>,
    ) -> Result<Filled, PublishError> {
        let belongs = self.belongs(what);
        let media = In {
            files: &self.media,
            voice: self.voices.at(path),
        };
        let (mut page, id) = match what {
            What::Page(row) => (render::page(&row.row.parse()?, &media), &row.row.id),
            What::Item(subject) => (subject.page(path.to_owned(), resolver), &subject.item.id),
            What::There(subject, place) => {
                let own = resolver.item(&subject.item.id);
                let subject = Subject {
                    item: own.map_or(subject.item, |own| own.item),
                    ..*subject
                };
                let mut page = subject.page(path.to_owned(), resolver);
                page.title = format!("{} - {}", page.title, place.title);
                (page, &subject.item.id)
            }
            What::Own(subject, own) => {
                let page = own_page_of(subject.item, own, path, &self.media);
                (page, &subject.item.id)
            }
        };
        page.tells = self.near.is_some()
            || match what {
                What::Page(row) => row.row.published_at > self.tells_since,
                What::Item(subject) | What::There(subject, _) | What::Own(subject, _) => {
                    subject.item.updated_at
                        > gesso_core::content::value::utc_from_ms(self.tells_since)
                        || self.tell_more.contains(&subject.item.id)
                }
            };
        if let What::Item(subject) = what {
            if page.tells {
                subject.once(&mut page.tree);
            }
        }
        if page.tells && self.is_front(path) {
            page.about.clone_from(&self.about);
        }
        page.alternates = match what {
            What::Page(_) | What::Item(_) => self.voices.alternates(id, path),
            What::There(subject, place) => self.alternates_there(subject, place, path),
            What::Own(..) => Vec::new(),
        };
        page.crumbs = match belongs.place.filter(|_| !matches!(what, What::Item(_))) {
            Some((_, place)) => self.crumbs_below(place),
            None => self.crumbs(path),
        };
        if let (What::Item(_), Some((place, item))) = (what, belongs.place) {
            let on = self.locals.as_ref().is_some_and(Locals::is_on);
            if let Some(info) = page.item.as_mut().filter(|_| on) {
                let priced = self.priced(place, item);
                let today = place.clock.get(..10).unwrap_or_default();
                info.place = Some(local::about(item, &priced, today));
            }
        }
        self.decorate(&mut page, path);
        self.fit(&mut page, belongs, path);
        let current = what.current().map(|current| Current {
            item: resolver
                .item(&current.item.id)
                .map_or(current.item, |own| own.item),
            ..current
        });
        let at = At {
            item: current,
            page: number,
        };
        let mut filled = fill(page, at, resolver)?;
        filled.missing = self.fill_values(&mut filled.page, belongs);
        if let What::Item(subject) = what {
            for id in subject.author_ids() {
                if !filled.reads.names.contains(id) {
                    filled.reads.names.push(id.clone());
                }
            }
        }
        Ok(filled)
    }

    /// Where a link to `path` leads on a page of `voice`: links are made for a
    /// page or an item, so they follow it to its address of today and, on a
    /// page in another language, to its translation once that is online.
    fn led<'s>(&'s self, path: &str, voice: Option<&'s Voice>) -> Option<&'s str> {
        let moved = match (&self.near, &self.leads) {
            (Some(near), _) => near.led(path),
            (None, Some(leads)) => match leads.known.get(path) {
                Some(to) => to.as_deref(),
                None => {
                    let asked = leads.asked.lock();
                    let mut asked = asked.unwrap_or_else(PoisonError::into_inner);
                    asked.insert(path.to_owned());
                    None
                }
            },
            (None, None) => {
                let source = Address::parse(path).ok();
                source.and_then(|source| self.redirects.get(&source).map(String::as_str))
            }
        };
        let same = |path| Some(voice?.same.find(path)?.0);
        let same = same(path).or_else(|| same(moved?));
        same.or(moved).filter(|to| *to != path)
    }

    /// Paths of this site that `page` links to, sorted.
    fn paths_in(page: &mut RenderPage) -> Vec<String> {
        let mut paths = BTreeSet::new();
        page.tree.relink(&mut |href| {
            paths.extend(on_site(href).map(|(path, _)| path.to_owned()));
            None
        });
        paths.into_iter().collect()
    }

    /// Lead the links of a page to where the pages are now. `path` says in
    /// which language it is.
    pub(super) fn lead(&self, filled: &mut Filled, path: &str) {
        filled.reads.links = Self::paths_in(&mut filled.page);
        let voice = self.voices.at(path);
        let led = |path: &String| self.led(path, voice).is_some();
        if !filled.reads.links.iter().any(led) {
            return;
        }
        filled.page.tree.relink(&mut |href| {
            let (path, behind) = on_site(href)?;
            let to = self.led(path, voice)?;
            Some(gesso_core::content::address::url_path(to) + behind)
        });
    }

    /// `got`, and where `links` lead on the page at `path`. The same as `got`
    /// while each leads where it says.
    pub(super) fn with_links(&self, got: String, links: &[String], path: &str) -> String {
        let voice = self.voices.at(path);
        let led = links.iter().filter_map(|link| {
            let to = self.led(link, voice)?;
            Some(format!("{link} {to}"))
        });
        let led: Vec<String> = led.collect();
        match led.is_empty() {
            true => got,
            false => hash([got.as_bytes(), led.join("\n").as_bytes()]),
        }
    }

    /// `path` says in which language it is.
    fn decorate(&self, page: &mut RenderPage, path: &str) {
        let shell = &self.voices.render(path, &self.render).shell;
        let voice = self.voices.at(path);
        let globals = voice.map_or(&self.globals, |voice| &voice.globals);
        let media = In {
            files: &self.media,
            voice,
        };
        self.appearance.decorate(page, globals, shell, &media);
        if page.tree.id == "site-root" {
            // The page itself goes on at other addresses, not what is around it.
            let around =
                (page.tree.children.iter_mut()).filter(|c| c.kind != RenderNodeKind::Content);
            around.for_each(one_page);
        }
    }

    /// Put a page that Gesso wrote itself into the look of the site.
    fn dress(
        &self,
        mut page: RenderPage,
        path: &str,
        resolver: &Resolver<'_>,
    ) -> Result<RenderPage, PublishError> {
        self.decorate(&mut page, path);
        self.fit(&mut page, Belongs::default(), path);
        let font = page.tree.style.props.entry("font-family".into());
        font.or_insert_with(|| "system-ui".into());
        let mut filled = fill(page, At::default(), resolver)?;
        self.lead(&mut filled, path);
        let mut page = filled.page;
        self.fill_values(&mut page, Belongs::default());
        Ok(page)
    }

    pub(super) fn html(&self, page: &RenderPage) -> Result<String, PublishError> {
        let site = self.voices.render(&page.slug, &self.render);
        let html = render_page_with(site, page, &self.opts, &self.extensions)?.html;
        let about = About {
            path: &page.slug,
            title: &page.title,
            lang: &site.lang,
        };
        Ok(self.changers.change(html, about))
    }

    /// Whether every page sees the items as all pages in its language do: no
    /// location. A program that changes pages is not in the way. It gets one page
    /// and its settings and nothing else, and what it is counts as something that
    /// all pages have.
    pub(super) fn is_alone(&self) -> bool {
        self.locals.is_none()
    }

    /// The folders of the languages, first that of the main one, which is empty.
    pub(super) fn folders(&self) -> impl Iterator<Item = &str> {
        let more = self.voices.all.iter().map(|voice| voice.folder.as_str());
        std::iter::once("").chain(more)
    }

    /// The path of an item below this route in each language.
    fn paths_below<'a>(&'a self, route: &'a str) -> impl Iterator<Item = (String, String)> + 'a {
        let slugs = self.folders().map(|folder| match folder {
            "" => "x".to_owned(),
            folder => format!("{folder}/x"),
        });
        slugs.map(move |slug| {
            let path = gesso_core::languages::item_path(route, &slug);
            (slug, path)
        })
    }

    /// Whether the site has a front page. Without one, a file is made from all
    /// pages that stands in for it.
    pub(super) fn is_plain(&self) -> bool {
        self.titles.contains_key("")
    }

    /// The names of the files that list all pages, besides the sitemap.
    pub(super) fn list_names(&self) -> Vec<String> {
        gesso_render::list_names(&self.render, &self.extensions)
    }

    /// Those files, out of the first page of each source. They are in the order of
    /// [`Self::sources`] then: pages first, and the items of one collection after
    /// those of the other, by path.
    pub(super) fn list_files(&self, mut pages: Vec<Listed>) -> Vec<Other> {
        // No two collections have the same route, so what is above an item says
        // which one it is of.
        let mut above: HashMap<String, usize> = HashMap::new();
        for (nth, loaded) in self.loaded.iter().enumerate() {
            if let Some(route) = &self.schema[loaded.shape].collection.route {
                let paths = self.paths_below(route).map(|(_, path)| path);
                above.extend(paths.filter_map(|path| Some((folder_of(&path)?.to_owned(), nth))));
            }
        }
        let place = |page: &Listed| match page.is_item {
            true => folder_of(&page.meta.slug)
                .and_then(|own| above.get(own))
                .copied(),
            false => None,
        };
        pages.sort_by_cached_key(|page| (page.is_item, place(page), page.meta.slug.clone()));
        let pages: Vec<PageMeta> = pages.into_iter().map(|page| page.meta).collect();
        let files = gesso_render::list_files(&self.render, &pages, &self.extensions);
        let files = files.into_iter();
        files
            .map(|(rel, text)| Other::new(rel, text.into_bytes()))
            .collect()
    }

    /// Changes with whatever is outside of the items and of the pages. It asks
    /// for the titles in [`Self::above_all`].
    pub(super) fn outside(&self) -> String {
        let mut parts = vec![
            self.shared.clone(),
            format!("{:?}", self.schema),
            self.tells_since.to_string(),
        ];
        parts.extend(self.voices.all.iter().map(|voice| voice.shared.clone()));
        parts.extend(self.about.as_ref().map(Value::to_string));
        parts.extend(self.uses.forms.iter().map(|id| {
            let form = self.media.form(id);
            format!("{id} {}", form.unwrap_or_default())
        }));
        for shape in &self.schema {
            if let Some(route) = &shape.collection.route {
                for (slug, path) in self.paths_below(route) {
                    parts.push(self.shape_key(shape, &slug));
                    parts.push(self.crumbs_key(&self.crumbs(&path)));
                }
            }
        }
        hash(parts.iter().map(String::as_bytes))
    }

    /// [`Stock::live`].
    pub(super) async fn live(
        &self,
        id: &str,
        linked: Option<Linked<'_>>,
        speaks: Option<Speaks<'_>>,
    ) -> Result<usize, DbError> {
        match &self.stock {
            Some(stock) => stock.live(&self.library, id, linked, speaks).await,
            None => Ok(0),
        }
    }

    /// [`Stock::naming`].
    pub(super) async fn naming(
        &self,
        shape: &Shape,
        linked: Linked<'_>,
        tongue: &gesso_render::Tongue,
    ) -> Result<Arc<[Date]>, DbError> {
        match &self.stock {
            Some(stock) => stock.naming(&self.library, shape, linked, tongue).await,
            None => Ok(Arc::default()),
        }
    }

    /// The front page and the pages above all items.
    pub(super) fn above_all(&self) -> BTreeSet<String> {
        let routes = (self.schema.iter()).filter_map(|shape| shape.collection.route.as_ref());
        let paths = routes.flat_map(|route| self.paths_below(route));
        let paths: Vec<String> = paths.map(|(_, path)| path).collect();
        let above = paths.iter().flat_map(|path| above(path));
        above.chain([""]).map(str::to_owned).collect()
    }

    pub(super) fn brings_in_order(&self) -> impl Iterator<Item = (String, &String)> {
        let all: BTreeMap<_, _> = self.brings.iter().collect();
        let all = all.into_iter();
        all.flat_map(|(item, media)| media.iter().map(move |id| (item.clone(), id)))
    }

    /// Files besides pages and media: 404, the page around forms, sitemap,
    /// robots, feeds, search, redirects, the security policy, and a front page
    /// when no page is the home page.
    pub(super) fn other_files(
        &self,
        pages: &[PageMeta],
        resolvers: &Resolvers<'_>,
        moved: &redirects::Map,
    ) -> Result<Vec<Other>, PublishError> {
        let resolver = &resolvers.main;
        let mut files = site_files(&self.render, pages, &self.extensions)?;
        let live = pages.iter().map(|p| p.slug.as_str()).collect();
        let moved = redirects::files(moved, &live);
        let home_moved = moved.iter().any(|(rel, _)| rel == "index.html");
        files.extend(moved);
        if !home_moved {
            if let Some(home) = fallback_home(&self.render, pages) {
                let home = self.dress(home, "", resolver)?;
                files.push(("index.html".into(), self.html(&home)?));
            }
        }
        if pages.iter().any(|page| page.outside.finds.is_some()) {
            let all = self.finder_file();
            files.extend(all.map(|all| (local::FINDER_FILE.to_owned(), all)));
        }
        let files = files.into_iter();
        let files = files.map(|(rel, text)| Other::new(rel, text.into_bytes()));
        let around = self.around(resolvers)?;
        let host = self.host(pages, &self.media.downloads())?;
        Ok(files.chain(around).chain(host).collect())
    }

    /// The feeds, the page for an address that nothing has, and the page around
    /// forms.
    pub(super) fn around(&self, resolvers: &Resolvers<'_>) -> Result<Vec<Other>, PublishError> {
        let mut files = Vec::new();
        let others = self
            .voices
            .all
            .iter()
            .map(|voice| (&*voice.folder, &voice.render));
        let mut none = ExtensionRuntime::empty();
        none.blocks = self.extensions.blocks.clone();
        for (folder, render) in std::iter::once(("", &self.render)).chain(others) {
            let resolver = resolvers.at(folder);
            for feed in self.feeds(folder, render, resolver) {
                files.extend(feed.files(render));
            }
            let missing = self.dress(not_found(render), folder, resolver)?;
            let site = not_found_site(render);
            let missing = render_page_with(&site, &missing, &self.opts, &none)?;
            let name = match folder {
                "" => "404.html".to_owned(),
                folder => format!("{folder}/404.html"),
            };
            files.push((name, missing.html));
            let form = self.dress(own_page(), folder, resolver)?;
            let form = Frame::of(&self.id, render, &form, &none)?;
            files.push((
                form_page(folder),
                serde_json::to_string(&form).map_err(DbError::from)?,
            ));
        }
        let files = files.into_iter();
        Ok(files
            .map(|(rel, text)| Other::named(rel, text.into_bytes()))
            .collect())
    }

    /// What the server and other hosts are told. Of `pages` only counts what they
    /// need from elsewhere.
    pub(super) fn host(
        &self,
        pages: &[PageMeta],
        downloads: &Downloads,
    ) -> Result<Vec<Other>, PublishError> {
        let host = crate::site::host_files(&self.render, pages, &self.extensions);
        let host = host.map_err(DbError::from)?;
        let host = host.into_iter().map(|(rel, mut body)| {
            if rel == crate::site::HEADERS {
                body.extend_from_slice(downloads.rules().as_bytes());
            }
            Other::named(rel, body)
        });
        Ok(host.collect())
    }

    pub(super) fn feeds(
        &self,
        folder: &str,
        render: &RenderSite,
        resolver: &Resolver<'_>,
    ) -> Vec<Feed> {
        let loaded = self.loaded.iter().zip(&self.render.collections);
        let fed = loaded.filter_map(|(loaded, items)| {
            let shape = &self.schema[loaded.shape];
            let mut link = feed_link(shape, &self.render.name)?;
            if !folder.is_empty() {
                link.route = format!("{folder}/{}", link.route);
            }
            let is_shown = render.feeds.iter().any(|f| f.route == link.route);
            if !is_shown {
                return None;
            }
            let entries = items.items.iter().zip(&loaded.seo);
            let entries = entries.filter(|(item, _)| {
                self.voices
                    .of_item(&item.slug)
                    .map_or("", |voice| &voice.folder)
                    == folder
            });
            let mut entries: Vec<_> = entries.collect();
            entries.sort_by(|(a, _), (b, _)| b.newer(a));
            let entries = entries.into_iter().filter_map(|(item, seo)| {
                self.feed_entry(self.subject(shape, item, seo), resolver)
            });
            let page = self.titles.get_key_value(&link.route);
            Some(Feed {
                title: link.title,
                description: shape.collection.description.clone(),
                page: page.map(|(path, _)| path.clone()).unwrap_or_default(),
                route: link.route,
                entries: entries.take(FEED_ENTRIES).collect(),
            })
        });
        fed.collect()
    }

    /// How many of these items the feed at this route may name. They are all in its
    /// language.
    pub(super) fn fed(&self, route: &str, ids: &HashSet<&str>) -> usize {
        let loaded = self.loaded.iter().zip(&self.render.collections);
        let own = loaded.filter_map(|(loaded, items)| {
            let shape = &self.schema[loaded.shape];
            let is_own = shape.collection.route.as_deref() == Some(route);
            is_own.then(|| (shape, items.items.iter().zip(&loaded.seo)))
        });
        own.flat_map(|(shape, items)| items.map(move |(item, seo)| (shape, item, seo)))
            .filter(|(_, item, _)| ids.contains(item.id.as_str()))
            .filter(|(shape, item, seo)| {
                let subject = self.subject(shape, item, seo);
                !subject.seo(&self.render.zone).noindex
            })
            .count()
    }

    /// `None` for an item that asks not to be found.
    fn feed_entry(&self, subject: Subject<'_>, resolver: &Resolver<'_>) -> Option<FeedEntry> {
        let seo = subject.seo(&self.render.zone);
        if seo.noindex {
            return None;
        }
        let collection = &subject.shape.collection;
        let text = collection.settings.feed_full.then(|| subject.full_text());
        Some(FeedEntry {
            path: collection.path_of(&subject.item.slug)?,
            title: subject.item.title.clone(),
            published_at: subject.item.published_at.clone(),
            updated_at: subject.item.updated_at.clone(),
            authors: subject.authors(resolver),
            summary: subject.summary(&seo),
            text: text.flatten(),
            image: Subject::picture(&seo),
        })
    }
}

/// The path of a link to this site, and what stands behind it.
fn on_site(href: &str) -> Option<(&str, &str)> {
    let path = crate::appearance::page_slug(href)?;
    let at = href.find(['#', '?']).unwrap_or(href.len());
    let is_file = path.starts_with('/') || path.starts_with("media/");
    (!is_file).then_some((path, &href[at..]))
}

/// The paths above `path`, from the shortest on.
pub(super) fn above(path: &str) -> impl Iterator<Item = &str> {
    path.match_indices('/').map(|(at, _)| &path[..at])
}

/// The address of the picture in the browser tab. A few pixels of it are shown,
/// so the smallest copy stands for a large one, in its own format: not every
/// browser takes WebP there.
fn tab_icon(icon: ImageAsset) -> String {
    // Search engines ask for this many pixels on each side.
    const LEAST: u64 = 48;
    let (width, height) = icon.width.zip(icon.height).unwrap_or_default();
    let enough = |v: &&ImageVariant| {
        // One that is only a little smaller is blurred, and often a larger file.
        let half = v.width <= width / 2;
        let own = u64::from(v.width);
        let high = own * u64::from(height) / u64::from(width.max(1));
        half && !v.is_webp() && own.min(high) >= LEAST
    };
    let copies = icon.variants.iter().filter(enough);
    let smallest = copies.min_by_key(|v| v.width).filter(|v| !v.heavier);
    smallest.map_or(icon.src.clone(), |v| v.src.clone())
}

/// The feed of a collection whose settings ask for one.
fn feed_link(shape: &Shape, site: &str) -> Option<FeedLink> {
    let c = &shape.collection;
    c.feed_route().map(|route| FeedLink {
        title: format!("{site} - {}", c.name),
        route: route.to_owned(),
    })
}

/// A page that a location wrote: its name, and its sections in the styles of
/// the site.
fn own_page_of(
    place: &CollectionItem,
    own: &gesso_core::local::OwnPage,
    path: &str,
    media: &MediaFiles,
) -> RenderPage {
    let picture = |src: &str| {
        let found = crate::render::MediaSource::resolve(media, src);
        found.unwrap_or_else(|| gesso_render::ImageAsset::new(src, ""))
    };
    let id = format!("{}-{}", place.id, own.slug);
    let mut title = RenderNode::new(format!("{id}-title"), RenderNodeKind::Heading);
    title.look = Some("heading".into());
    title.level = Some(1);
    title.text = Some(own.title.clone());
    title.style.set("margin", "0".into());
    let mut top = RenderNode::new(format!("{id}-top"), RenderNodeKind::Section);
    let room = "var(--site-space-xxl) var(--site-gutter) var(--site-space-m)";
    top.style.set("padding", room.into());
    top.children = vec![title];
    let mut tree = RenderNode::new(format!("{id}-root"), RenderNodeKind::Section);
    let sections = own.sections.iter().filter(|section| section.says());
    let sections = sections.map(|section| local::section_node(section, &picture));
    tree.children = std::iter::once(top).chain(sections).collect();
    let title = format!("{} - {}", own.title, place.title);
    let mut page = RenderPage::new(id, path.to_owned(), title, tree);
    page.updated_at = Some(place.updated_at.clone());
    page
}

/// Fill in the bindings of a page.
fn fill(mut page: RenderPage, at: At<'_>, resolver: &Resolver<'_>) -> Result<Filled, PublishError> {
    if !page.tree.is_bound() {
        return Ok(Filled {
            page,
            reads: Reads::default(),
            pages: 1,
            cut: Vec::new(),
            left_out: Vec::new(),
            missing: BTreeSet::new(),
        });
    }
    let done = resolver.resolve(&page.tree, at)?;
    page.tree = done.tree;
    let pages = done.paging.as_ref().map_or(1, |p| p.pages);
    page.paging = done.paging.map(|p| PageLinks {
        node: p.node,
        page: p.page,
        pages: p.pages,
        from_oldest: p.from_oldest,
    });
    Ok(Filled {
        page,
        reads: done.reads,
        pages,
        cut: done.cut,
        left_out: done.left_out,
        missing: BTreeSet::new(),
    })
}

/// Show only the first page of the lists in `node`.
fn one_page(node: &mut RenderNode) {
    if let Some(list) = node.binding.as_mut().and_then(|b| b.list.as_mut()) {
        if let Some(per_page) = list.per_page.take() {
            list.limit = Some(list.limit.map_or(per_page, |limit| limit.min(per_page)));
        }
    }
    node.children.iter_mut().for_each(one_page);
}

/// Hash of what each published item shows, by its id, and of what others call it by.
pub(super) struct Hashes<'a>(HashMap<&'a str, ([u8; 32], String)>);

impl<'a> Hashes<'a> {
    pub(super) fn of_site(site: &'a Site) -> Self {
        let items: Vec<&CollectionItem> = site
            .render
            .collections
            .iter()
            .flat_map(|c| &c.items)
            .collect();
        let hashes = parallel(&items, |item| {
            (item.id.as_str(), (item_hash(item), name_hash(item)))
        });
        Self(hashes.into_iter().collect())
    }

    pub(super) fn of(&self, id: &str) -> [u8; 32] {
        self.0.get(id).map(|(all, _)| *all).unwrap_or_default()
    }

    /// Of the title, the slug and the address. Empty for what is not there.
    pub(super) fn name_of(&self, id: &str) -> &str {
        self.0.get(id).map_or("", |(_, name)| name)
    }

    /// Changes when one of `reads` gives something else than before.
    pub(super) fn digest(
        &self,
        reads: &Reads,
        current: Option<Current<'_>>,
        resolver: &Resolver<'_>,
    ) -> String {
        let mut h = blake3::Hasher::new();
        for id in &reads.items {
            h.update(&self.of(id));
            if let Some(twin) = resolver.twin(id) {
                h.update(&self.of(twin));
            }
        }
        for id in &reads.names {
            for id in [Some(id.as_str()), resolver.twin(id)].into_iter().flatten() {
                h.update(self.name_of(id).as_bytes()).update(b" ");
            }
        }
        for list in &reads.lists {
            let seen = resolver.shown(list, current);
            for number in seen.about.into_iter().chain([seen.items.len()]) {
                h.update(&(number as u64).to_le_bytes());
            }
            for item in seen.items {
                h.update(&self.of(&item.id));
            }
        }
        h.finalize().to_hex().to_string()
    }
}

/// What the page of another item, or a list, says of it with `Reads::names`.
fn name_hash(item: &CollectionItem) -> String {
    let url = item.url.as_deref();
    let parts = [&*item.slug, &*item.title, url.unwrap_or_default()];
    let mut all = hash(parts.iter().map(|part| part.as_bytes()));
    all.truncate(32);
    all
}

/// What `path` is below.
fn folder_of(path: &str) -> Option<&str> {
    path.rsplit_once('/').map(|(folder, _)| folder)
}

/// Without the position: it decides about the order of a list, which counts
/// by itself, and moving one item can give others a new one.
fn item_hash(item: &CollectionItem) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    let shown = (
        &item.id,
        &item.slug,
        &item.title,
        &item.url,
        &item.published_at,
        &item.updated_at,
        &item.author,
        &item.data,
    );
    // Hashing cannot fail, and the values are plain data.
    if serde_json::to_writer(&mut h, &shown).is_err() {
        h.update(&gesso_db::now_ms().to_le_bytes());
    }
    h.finalize().into()
}

/// Changes with the gesso binary: another version may render differently.
fn binary_stamp() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|exe| super::out_dir::Stamp::of(&exe.canonicalize().ok()?))
        .map_or_else(
            // Unknown binary: never equal to what an earlier process saved.
            || format!("{}-{}", std::process::id(), gesso_db::now_ms()),
            |stamp| format!("{stamp:?}"),
        )
}

/// What is gathered while the items of all collections are read.
struct Reading {
    texts: Texts,
    media_ids: BTreeSet<String>,
    /// See [`Site::brings`].
    brings: HashMap<String, Vec<String>>,
}

/// The items in some rows, read a part at a time.
async fn items_of(
    mut rows: impl Stream<Item = Result<LiveRow, sqlx::Error>> + Unpin,
    shape: &Arc<Shape>,
    mut so_far: Reading,
) -> Result<(Vec<Stored>, Reading), PublishError> {
    let mut items = Vec::new();
    loop {
        let mut part = Vec::new();
        while part.len() < PART {
            let Some(row) = rows.next().await else { break };
            part.push(row.map_err(DbError::from)?);
        }
        if part.is_empty() {
            return Ok((items, so_far));
        }
        let shape = shape.clone();
        (items, so_far) = super::blocking(move || {
            let read = parallel(&part, |row| {
                let mut item = row.parse()?;
                let texts = render::take_texts(&shape, &mut item);
                Ok::<_, DbError>((media_of(&shape, &item, &texts), item, texts))
            });
            for read in read {
                let (media, item, mut texts) = read?;
                if !media.is_empty() {
                    so_far.media_ids.extend(media.iter().cloned());
                    so_far.brings.insert(item.id.clone(), media);
                }
                for text in &mut texts {
                    text.html = so_far.texts.keep(std::mem::take(&mut text.html))?;
                }
                items.push((item, texts));
            }
            Ok((items, so_far))
        })
        .await?;
    }
}

/// Ids of the library files that an item brings along.
fn media_of(shape: &Shape, item: &PublishedItem, texts: &[LongText]) -> Vec<String> {
    let mut out = Vec::new();
    render::image_field_values(&shape.fields, std::slice::from_ref(item), &mut out);
    let in_text = texts.iter().flat_map(LongText::media_ids);
    out.extend(in_text.map(str::to_owned));
    out
}

/// Every address of a site, for a build.
struct Addresses {
    redirects: redirects::Map,
    /// Paths that visitors cannot open: drafts, pages in the trash, and old
    /// addresses of what is not public any more. `/` always answers, with a list
    /// of the pages when there is no home page.
    offline: HashSet<String>,
    /// Where an entry of the menu leads that says the former address of a page
    /// or item.
    led: HashMap<String, String>,
}

impl Addresses {
    /// `rows` are the live pages, and `more` are other paths that answer.
    /// [`Nearby`] says the same of a few of them.
    async fn load(
        pool: &sqlx::SqlitePool,
        site_id: &str,
        rows: &[Row],
        more: &[String],
        menu: &HashSet<&str>,
        all_drafts: bool,
    ) -> Result<Self, PublishError> {
        let items = gesso_db::addresses::item_paths(pool, site_id).await?;
        let moved = gesso_db::redirects::list_for_site(pool, site_id).await?;
        let mut live: HashSet<&str> = rows.iter().map(|r| r.row.slug.as_str()).collect();
        let answers = items.iter().filter(|(_, live)| *live || all_drafts);
        live.extend(answers.map(|(path, _)| &**path));
        live.extend(more.iter().map(String::as_str));
        let old = (rows.iter()).map(|r| (r.row.slug.as_str(), r.uses.aliases.as_slice()));
        let redirects = redirects::resolve(old, &moved, &live)?;
        let mut conn = pool.acquire().await.map_err(DbError::from)?;
        let pages = gesso_db::pages::slugs_in(&mut conn, site_id).await?;
        let pages = pages.into_iter().filter(|slug| is_address(slug));
        let hidden = items.iter().filter(|(_, live)| !live).map(|(path, _)| path);
        let others = hidden.chain(moved.iter().map(|hop| &hop.source)).cloned();
        let forwards: HashSet<String> = redirects.keys().map(Address::text).collect();
        let offline = pages
            .chain(others)
            .filter(|path| !path.is_empty() && !forwards.contains(path) && !live.contains(&**path));
        let led = moved.iter().filter(|hop| {
            let from = hop.source.as_str();
            menu.contains(from) && !live.contains(from)
        });
        let led = led.filter_map(|hop| {
            let to = hop.to.as_deref().filter(|to| live.contains(to))?;
            Some((hop.source.clone(), to.to_owned()))
        });
        Ok(Self {
            offline: offline.collect(),
            led: led.collect(),
            redirects,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tab_gets_a_small_copy_of_a_large_picture() {
        let icon = |ext: &str, (width, height): (u32, u32)| {
            let mut icon = ImageAsset::new(format!("/media/a.{ext}"), "").with_size(width, height);
            for size in [480, 960, 1600].into_iter().filter(|size| *size < width) {
                icon = icon.with_variant(format!("/media/a-{size}.{ext}"), size);
                let webp = ImageVariant::webp(format!("/media/a-{size}.webp"), size);
                icon.variants.push(webp);
            }
            tab_icon(icon)
        };
        assert_eq!(icon("png", (2000, 2000)), "/media/a-480.png");
        assert_eq!(icon("jpg", (1200, 600)), "/media/a-480.jpg");
        assert_eq!(icon("webp", (960, 960)), "/media/a-480.webp");
        // The usual size of an icon: a copy of 480 would be a larger file.
        assert_eq!(icon("png", (512, 512)), "/media/a.png");
        assert_eq!(icon("png", (959, 959)), "/media/a.png");
        assert_eq!(icon("png", (32, 32)), "/media/a.png");
        // Long and flat ones stay high enough for search engines.
        assert_eq!(icon("png", (3000, 200)), "/media/a-960.png");
        assert_eq!(icon("png", (4000, 40)), "/media/a.png");
        // Few colors and sharp edges: the copy is a larger file.
        let mut sharp = ImageAsset::new("/media/a.png", "").with_size(1024, 1024);
        let copy = ImageVariant::raster("/media/a-480.png", 480);
        sharp.variants.push(copy.heavier(true));
        assert_eq!(tab_icon(sharp), "/media/a.png");
        // Drawings, icon files and moving pictures have no copies, and the
        // size is not always known.
        let bare = |src: &str| tab_icon(ImageAsset::new(src, ""));
        assert_eq!(bare("/media/a.svg"), "/media/a.svg");
        assert_eq!(bare("/media/a.ico"), "/media/a.ico");
        let unknown = ImageAsset::new("/media/a.png", "").with_variant("/media/a-480.png", 480);
        assert_eq!(tab_icon(unknown), "/media/a.png");
        let moving = ImageAsset::new("/media/a.gif", "").with_size(2000, 2000);
        assert_eq!(tab_icon(moving), "/media/a.gif");
    }
}
