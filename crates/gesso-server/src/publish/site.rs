//! A site as it is read for a build: its settings, its published pages and
//! items, and how each page of the new site is put together from them. A single
//! page is put together the same way, from only what it shows.

use super::media::MediaFiles;
use super::nearby::Nearby;
use super::stock::{Desk, Library, Stock};
use super::texts::Texts;
use super::voices::{In, Resolvers, Voices};
use super::{origin, parallel, redirects, PublishError};
use crate::addons::hooks::{About, Changers};
use crate::forms::page::{file as form_page, Frame};
use crate::render::{self, LongText, MediaSource, Subject, Template};
use gesso_core::content::address::Source as Address;
use gesso_core::content::{is_address, OnSite, Shape};
use gesso_db::glance::{self, Stretch, Version};
use gesso_db::published::{self, LiveRow, PublishedItem, PublishedRow};
use gesso_db::{approvals, drafts, DbError};
use gesso_render::addon::Blocks;
use gesso_render::{
    fallback_home, not_found, not_found_site, own_page, render_page_with, site_files, Answer, At,
    CollectionItem, Crumb, Current, ExtensionRuntime, Feed, FeedEntry, FeedLink, Gaps, PageLinks,
    PageMeta, Partly, Reads, RenderNode, RenderNodeKind, RenderOptions, RenderPage, RenderSite,
    Resolver, FEED_ENTRIES,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use tokio_stream::{Stream, StreamExt};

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
}

/// An item as it is read, and its rich text.
type Stored = (PublishedItem, Vec<LongText>);

/// Items of one collection, next to `RenderSite::collections`.
struct Loaded {
    /// Place in `Site::schema`.
    shape: usize,
    /// The search settings of each item.
    seo: Vec<Map<String, Value>>,
}

/// Everything read from the database for one build.
pub(super) struct Site {
    id: String,
    /// The trade that its starter was chosen for.
    pub trade: super::whole::Trade,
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
    loaded: Vec<Loaded>,
    pub texts: Texts,
    /// Slugs of the collections whose drafts stand in for live items.
    pub drafts_of: Vec<String>,
    /// Slugs of drafts that the menu leaves out.
    pub menu_drafts: Vec<String>,
    /// The addresses around a single page.
    pub near: Option<Nearby>,
    /// The items around it that were not read at once.
    stock: Option<Stock>,
    library: Library,
    /// By id of the collection: a key of everything a template brings along,
    /// and the template.
    templates: HashMap<String, (String, Template)>,
    /// Path of every published page, and its title.
    titles: HashMap<String, String>,
    /// Hash of what every page shares.
    shared: String,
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
}

impl<'a> What<'a> {
    /// The item that bindings outside a list read.
    pub(super) fn current(&self) -> Option<Current<'a>> {
        match self {
            Self::Page(_) => None,
            Self::Item(subject) => Some(Current {
                collection: &subject.shape.collection.slug,
                item: subject.item,
            }),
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
}

impl Site {
    pub(super) async fn load(
        pool: &sqlx::SqlitePool,
        found: gesso_core::content::Site,
        rows: &[Row],
        templates: &[(String, Row)],
        mut ask: Ask<'_>,
    ) -> Result<Self, PublishError> {
        let site_id = found.id.clone();
        let appearance = match ask.all_drafts {
            true => crate::appearance::load_drafts(pool, &site_id).await?,
            false => crate::appearance::load(pool, &site_id).await?,
        };
        let globals = appearance.globals();
        let mut conn = pool.acquire().await.map_err(DbError::from)?;
        let version = match ask.all_drafts {
            true => gesso_db::parts::Version::Draft,
            false => gesso_db::parts::Version::Live,
        };
        let here = ask
            .near
            .as_ref()
            .map(|near| near.here().unwrap_or_default());
        let mut voices = Voices::load(&mut conn, &found, &appearance, version, here).await?;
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
            Some(only) => only.iter().copied().chain([&shared_uses]).collect(),
            None => rows
                .iter()
                .chain(templates.iter().map(|(_, row)| row))
                .map(|row| &row.uses)
                .chain([&shared_uses])
                .collect(),
        };
        let schema = published::site_schema(pool, &site_id).await?;
        let mut wanted: BTreeSet<&str> = all
            .iter()
            .flat_map(|u| u.collections.iter().map(String::as_str))
            .collect();
        if ask.only.is_none() {
            let paged = schema.iter().filter(|s| s.collection.route.is_some());
            wanted.extend(paged.map(|s| s.collection.slug.as_str()));
        }
        let reached = render::reached(&schema, wanted.iter().copied());
        let mut listed = Vec::new();
        let mut drafts_of = Vec::new();
        // Published items put the images of their fields on the page too.
        let mut read = Reading {
            texts: Texts::new(ask.out),
            media_ids: BTreeSet::new(),
        };
        let mut stock = ask.near.is_some().then(|| Stock {
            version: match ask.all_drafts {
                true => Version::Draft,
                false => Version::Live,
            },
            own: Vec::new(),
            asked: HashSet::new(),
            known: Partly::default(),
        });
        let mut conn = pool.acquire().await.map_err(DbError::from)?;
        for (at, shape) in schema.iter().enumerate() {
            if reached.contains(shape.collection.slug.as_str()) {
                let id = &shape.collection.id;
                let shape = Arc::new(shape.clone());
                let mut items = Vec::new();
                let nothing = match &mut stock {
                    Some(stock) => {
                        // Drafts can stand in for all of it, which are not many.
                        let any = Stretch {
                            oldest: false,
                            after: None,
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
                    None => {
                        let rows = match ask.all_drafts {
                            true => drafts::item_rows(&mut conn, id),
                            false => published::all_rows(&mut conn, id),
                        };
                        (items, read) = items_of(rows, &shape, read).await?;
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
        let Reading { texts, media_ids } = read;
        let media_ids: Vec<String> = media_ids.into_iter().collect();
        let srcs: BTreeSet<&String> = all.iter().flat_map(|u| &u.images).collect();
        let library = Library {
            pool: pool.clone(),
            dir: ask.media_dir.map(Path::to_path_buf),
        };
        let mut media = library.files(srcs, &media_ids).await?;
        let forms: BTreeSet<String> = all.iter().flat_map(|u| &u.forms).cloned().collect();
        let lang = origin::language(&found);
        voices.read_forms(pool, &site_id, &forms).await?;
        media.forms = crate::forms::embedded(pool, &site_id, (&lang, ""), forms).await?;
        let head = crate::site::head(pool, &site_id, &appearance, ask.media_dir).await?;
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
        let (redirects, titles, offline): (_, HashMap<String, String>, HashSet<String>) =
            match &mut ask.near {
                Some(near) => {
                    near.add(new_paths.into_iter().chain(feed_files));
                    let mut conn = pool.acquire().await.map_err(DbError::from)?;
                    near.look(&mut conn, leads_to()).await?;
                    let offline = leads_to().filter(|path| near.offline(path));
                    let offline = offline.map(str::to_owned).collect();
                    (redirects::Map::new(), HashMap::new(), offline)
                }
                None => {
                    let paths = [new_paths, feed_files].concat();
                    let found =
                        Addresses::load(pool, &site_id, rows, &paths, ask.all_drafts).await?;
                    let titles = rows
                        .iter()
                        .map(|r| (r.row.slug.clone(), r.row.title.clone()));
                    (found.redirects, titles.collect(), found.offline)
                }
            };
        let voice_feeds = more;
        let hidden = appearance.leads_to().filter(|path| offline.contains(*path));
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
        let mut shell = appearance.shell(&offline);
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
        let mut site = Self {
            id: site_id,
            voices,
            trade: super::whole::Trade::of(found.starter(), &found.id),
            render: RenderSite {
                feeds,
                // A search box needs it, whatever the settings say.
                search: origin::searchable(&found) || all.iter().any(|uses| uses.search),
                base_url,
                lang,
                zone: found.time_zone(),
                name: found.name,
                pages: Vec::new(),
                collections: Vec::new(),
                favicon: appearance.favicon(),
                webfont_href: appearance.webfont_href(),
                webfont_family: appearance.webfont_family(),
                head_html: appearance.head_html(),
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
            texts,
            drafts_of,
            menu_drafts,
            near: ask.near,
            stock,
            library,
            templates,
            titles,
            shared: String::new(),
        };
        site.voices
            .dress(&site.render, &site.appearance, &offline, &|folder| {
                let own = voice_feeds
                    .iter()
                    .filter(|link| link.route.split('/').next() == Some(folder));
                own.cloned().collect()
            });
        if site.stock.is_none() {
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
                let filled = super::parallel_by(1, &all, |shown| {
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
                return Ok((self, filled));
            }
        }
    }

    /// Read items by id, and those that lists ask for.
    async fn read(mut self, missing: Gaps) -> Result<Self, PublishError> {
        let Some(mut stock) = self.stock.take() else {
            return Ok(self);
        };
        let mut ids = missing.items;
        if !missing.lists.is_empty() {
            let reached = self.render.collections.iter().map(|c| c.slug.clone());
            let desk = Desk {
                library: &self.library,
                schema: &self.schema,
                reached: &reached.collect(),
                lang: &self.render.lang,
                zone: &self.render.zone,
                voices: &self.voices,
            };
            for question in missing.lists {
                let current = question.current.as_ref().and_then(|id| self.find(id));
                let current = current.map(|c| (c.shape.collection.slug.as_str(), c.item));
                let answer: Answer = stock.answer(&desk, &question, current).await?;
                ids.extend(answer.ids.iter().cloned());
                stock.known.answers.push((question, answer));
            }
        }
        let ids: Vec<String> = ids
            .into_iter()
            .filter(|id| stock.asked.insert(id.clone()))
            .collect();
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
        let media_ids: Vec<String> = read.media_ids.into_iter().collect();
        if !media_ids.is_empty() {
            self.media.extend(self.library.files([], &media_ids).await?);
        }
        for (at, items) in made {
            self.add(at, items);
        }
        Ok(self)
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
        let mut out: Vec<Source<'s>> = parallel(rows, |row| Source {
            path: row.row.slug.clone(),
            key: self.page_key(row),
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
                let key = hash(parts);
                Source {
                    path,
                    key,
                    what: What::Item(self.subject(shape, item, seo)),
                }
            });
            // Publishing refuses an address that is taken, so this only
            // happens when the database was edited by hand.
            let free = |s: &Source<'_>| !self.titles.contains_key(&s.path);
            out.extend(items.into_iter().filter(free));
        }
        out
    }

    /// `item` need not be one of the published ones.
    pub(super) fn subject<'s>(
        &'s self,
        shape: &'s Shape,
        item: &'s CollectionItem,
        seo: &'s Map<String, Value>,
    ) -> Subject<'s> {
        let template = self.template(&shape.collection.id, &item.slug);
        Subject {
            schema: &self.schema,
            shape,
            item,
            seo,
            template: template.map(|(_, template)| template),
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

    /// Whether the items of this collection have a published template.
    pub(super) fn has_template(&self, collection_id: &str) -> bool {
        self.templates.contains_key(collection_id)
    }

    /// What a browser may do with a draft of `page`.
    pub(super) fn preview_policy(&self, page: &RenderPage) -> String {
        let pages = [PageMeta::of(&self.render, page)];
        gesso_render::SitePolicy::for_site(&self.render, &pages, &self.extensions).preview()
    }

    fn page_key(&self, row: &Row) -> String {
        let shared = self.shared_at(&row.row.slug).to_owned();
        let mut parts = vec![shared, row.hash.clone()];
        parts.extend(self.same_key(&row.row.id, &row.row.slug));
        parts.extend(row.uses.found(&self.media, &self.extensions.blocks));
        parts.push(self.crumbs_key(&self.crumbs(&row.row.slug)));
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
        let media = In {
            files: &self.media,
            voice: self.voices.at(path),
        };
        let (mut page, id) = match what {
            What::Page(row) => (render::page(&row.row.parse()?, &media), &row.row.id),
            What::Item(subject) => (subject.page(path.to_owned(), resolver), &subject.item.id),
        };
        page.alternates = self.voices.alternates(id, path);
        page.crumbs = self.crumbs(path);
        self.decorate(&mut page, path);
        let at = At {
            item: what.current(),
            page: number,
        };
        let mut filled = fill(page, at, resolver)?;
        if let What::Item(subject) = what {
            let ids = subject.author_ids().iter().cloned();
            filled.reads.items.extend(ids);
        }
        Ok(filled)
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
        let font = page.tree.style.props.entry("font-family".into());
        font.or_insert_with(|| "system-ui".into());
        Ok(fill(page, At::default(), resolver)?.page)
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

    /// Files besides pages and media: 404, the page around forms, sitemap,
    /// robots, feeds, search, redirects, the security policy, and a front page
    /// when no page is the home page.
    pub(super) fn other_files(
        &self,
        pages: &[PageMeta],
        resolvers: &Resolvers<'_>,
    ) -> Result<Vec<(String, Vec<u8>)>, PublishError> {
        let resolver = &resolvers.main;
        let mut files = site_files(&self.render, pages, &self.extensions)?;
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
        let live = pages.iter().map(|p| p.slug.as_str()).collect();
        let moved = redirects::files(&self.redirects, &live);
        let home_moved = moved.iter().any(|(rel, _)| rel == "index.html");
        files.extend(moved);
        if !home_moved {
            if let Some(home) = fallback_home(&self.render, pages) {
                let home = self.dress(home, "", resolver)?;
                files.push(("index.html".into(), self.html(&home)?));
            }
        }
        let host = crate::site::host_files(&self.render, pages, &self.extensions);
        let host = host.map_err(DbError::from)?;
        let downloads = self.media.download_rules();
        let host = host.into_iter().map(|(rel, mut body)| {
            if rel == crate::site::HEADERS {
                body.extend_from_slice(downloads.as_bytes());
            }
            (rel, body)
        });
        let text = files.into_iter().map(|(rel, s)| (rel, s.into_bytes()));
        Ok(text.chain(host).collect())
    }

    fn feeds(&self, folder: &str, render: &RenderSite, resolver: &Resolver<'_>) -> Vec<Feed> {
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

/// The paths above `path`, from the shortest on.
fn above(path: &str) -> impl Iterator<Item = &str> {
    path.match_indices('/').map(|(at, _)| &path[..at])
}

/// The feed of a collection whose settings ask for one.
fn feed_link(shape: &Shape, site: &str) -> Option<FeedLink> {
    let c = &shape.collection;
    c.feed_route().map(|route| FeedLink {
        title: format!("{site} - {}", c.name),
        route: route.to_owned(),
    })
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
        });
    }
    let done = resolver.resolve(&page.tree, at)?;
    page.tree = done.tree;
    let pages = done.paging.as_ref().map_or(1, |p| p.pages);
    page.paging = done.paging.map(|p| PageLinks {
        node: p.node,
        page: p.page,
        pages: p.pages,
    });
    Ok(Filled {
        page,
        reads: done.reads,
        pages,
        cut: done.cut,
        left_out: done.left_out,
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

/// Hash of what each published item shows, by its id.
pub(super) struct Hashes<'a>(HashMap<&'a str, [u8; 32]>);

impl<'a> Hashes<'a> {
    pub(super) fn of_site(site: &'a Site) -> Self {
        let items: Vec<&CollectionItem> = site
            .render
            .collections
            .iter()
            .flat_map(|c| &c.items)
            .collect();
        let hashes = parallel(&items, |item| (item.id.as_str(), item_hash(item)));
        Self(hashes.into_iter().collect())
    }

    fn of(&self, id: &str) -> [u8; 32] {
        self.0.get(id).copied().unwrap_or_default()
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
        for list in &reads.lists {
            let (shown, total) = resolver.shown(list, current);
            h.update(&(total as u64).to_le_bytes());
            h.update(&(shown.len() as u64).to_le_bytes());
            for item in shown {
                h.update(&self.of(&item.id));
            }
        }
        h.finalize().to_hex().to_string()
    }
}

/// Without the position: it decides about the order of a list, which counts
/// by itself, and moving one item renumbers others.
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
                so_far.media_ids.extend(media);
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
}

impl Addresses {
    /// `rows` are the live pages, and `more` are other paths that answer.
    /// [`Nearby`] says the same of a few of them.
    async fn load(
        pool: &sqlx::SqlitePool,
        site_id: &str,
        rows: &[Row],
        more: &[String],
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
        Ok(Self {
            offline: offline.collect(),
            redirects,
        })
    }
}
