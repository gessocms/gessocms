//! A site as it is read for a build: its settings, its published pages and
//! items, and how each page of the new site is put together from them.

use super::media::MediaFiles;
use super::texts::Texts;
use super::{origin, parallel, redirects, PublishError};
use crate::forms::page::{Frame, FILE as FORM_PAGE};
use crate::render::{self, LongText, MediaSource, Subject, Template};
use gesso_core::content::address::Source as Address;
use gesso_core::content::{is_address, OnSite, Shape};
use gesso_db::published::{self, LiveRow, PublishedItem, PublishedRow};
use gesso_db::{approvals, drafts, DbError};
use gesso_render::{
    fallback_home, not_found, not_found_site, own_page, render_page_with, site_files, At,
    CollectionItem, Crumb, Current, ExtensionRuntime, Feed, FeedEntry, FeedLink, PageLinks,
    PageMeta, Reads, RenderNode, RenderNodeKind, RenderOptions, RenderPage, RenderSite, Resolver,
    FEED_ENTRIES,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeSet, HashMap, HashSet};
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
        Ok(uses)
    }

    /// What `media` has for them, to notice when it changes.
    fn found(&self, media: &MediaFiles) -> Vec<String> {
        let images = self.images.iter();
        let images = images.flat_map(|src| [src.clone(), media.describe(src)]);
        let forms = self.forms.iter();
        images
            .chain(forms.filter_map(|id| media.form(id)))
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

    /// Another page of the site of a draft. Only its addresses are looked at.
    pub(super) fn beside(row: PublishedRow) -> Result<Self, PublishError> {
        let seo: Map<String, Value> = serde_json::from_str(&row.seo_json).map_err(DbError::from)?;
        Ok(Self {
            hash: String::new(),
            uses: Uses {
                aliases: redirects::aliases(&row.slug, &seo)?,
                ..Uses::default()
            },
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

/// The addresses of a site that are read whole. A request that puts it together
/// more than once reads them once.
pub(super) struct Known {
    /// Path of the page of every item, and whether visitors can open it.
    pub items: Vec<(String, bool)>,
    moved: Vec<gesso_db::redirects::Redirect>,
}

impl Known {
    pub(super) async fn load(pool: &sqlx::SqlitePool, site: &str) -> Result<Self, DbError> {
        Ok(Self {
            items: gesso_db::addresses::item_paths(pool, site).await?,
            moved: gesso_db::redirects::list_for_site(pool, site).await?,
        })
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
    /// Read when it is not at hand.
    pub known: Option<&'a Known>,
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
    opts: RenderOptions,
    extensions: ExtensionRuntime,
    appearance: crate::appearance::Appearance,
    globals: (Vec<Value>, Vec<Value>),
    pub media: MediaFiles,
    redirects: redirects::Map,
    pub schema: Vec<Shape>,
    loaded: Vec<Loaded>,
    pub texts: Texts,
    /// Slugs of the collections whose drafts stand in for live items.
    pub drafts_of: Vec<String>,
    /// Slugs of drafts that the menu leaves out.
    pub menu_drafts: Vec<String>,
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
        let mut shared_uses = Uses::default();
        for tree in globals.0.iter().chain(&globals.1) {
            render::image_srcs(tree, &mut shared_uses.images);
            render::forms(tree, &mut shared_uses.forms);
            render::listed_collections(tree, &mut shared_uses.collections);
        }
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
        let mut conn = pool.acquire().await.map_err(DbError::from)?;
        for (at, shape) in schema.iter().enumerate() {
            if reached.contains(shape.collection.slug.as_str()) {
                let id = &shape.collection.id;
                let shape = Arc::new(shape.clone());
                let mut items;
                let rows = match ask.all_drafts {
                    true => drafts::item_rows(&mut conn, id),
                    false => published::all_rows(&mut conn, id),
                };
                (items, read) = items_of(rows, &shape, read).await?;
                if items.is_empty() && ask.stand_ins {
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
            let of = |(at, _): &&mut (usize, _)| schema[*at].collection.id == collection;
            let Some((at, items)) = listed.iter_mut().find(of) else {
                continue;
            };
            let shape = &schema[*at];
            read.media_ids.extend(media_of(shape, &item, &[]));
            new_paths.extend(shape.collection.path_of(&item.slug));
            items.retain(|(old, _): &Stored| old.id != item.id);
            let at = items.partition_point(|(i, _)| i.slug < item.slug);
            items.insert(at, (item, Vec::new()));
        }
        let Reading { texts, media_ids } = read;
        let media_ids: Vec<String> = media_ids.into_iter().collect();
        let srcs: BTreeSet<&String> = all.iter().flat_map(|u| &u.images).collect();
        let mut media = match ask.media_dir {
            Some(dir) => MediaFiles::load(pool, dir, srcs, &media_ids).await?,
            None => MediaFiles::default(),
        };
        let forms = all.iter().flat_map(|u| &u.forms).cloned().collect();
        let lang = origin::language(&found);
        media.forms = crate::forms::embedded(pool, &site_id, &lang, forms).await?;
        let head = crate::site::head(pool, &site_id, &appearance, ask.media_dir).await?;
        if let Some((font, dir)) = head.font.as_ref().zip(ask.media_dir) {
            media.add(dir, crate::site::font_names(font, dir)?);
        }
        let read;
        let known = match ask.known {
            Some(known) => known,
            None => {
                read = Known::load(pool, &site_id).await?;
                &read
            }
        };
        let old_paths = rows
            .iter()
            .map(|r| (r.row.slug.as_str(), r.uses.aliases.as_slice()));
        let mut paths: HashSet<&str> = rows.iter().map(|r| r.row.slug.as_str()).collect();
        paths.extend(
            known
                .items
                .iter()
                .filter(|(_, live)| *live || ask.all_drafts)
                .map(|(p, _)| &**p),
        );
        paths.extend(new_paths.iter().map(String::as_str));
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
        let feed_files: Vec<String> = feeds.iter().flat_map(FeedLink::files).collect();
        paths.extend(feed_files.iter().map(String::as_str));
        let redirects = redirects::resolve(old_paths, &known.moved, &paths)?;
        let hidden = known
            .items
            .iter()
            .filter(|(_, live)| !live)
            .map(|(p, _)| &**p);
        // So does an old address of something that is not public any more.
        let hidden = hidden.chain(known.moved.iter().map(|hop| hop.source.as_str()));
        let offline = offline(pool, &site_id, hidden, &paths, &redirects).await?;
        let menu_drafts = appearance.hidden_links(&offline);
        let titles = rows
            .iter()
            .map(|r| (r.row.slug.clone(), r.row.title.clone()))
            .collect();
        let extensions = crate::extensions::runtime_for_site(pool, &site_id).await?;
        let made: Vec<(String, String, gesso_db::published::PublishedPage)> = templates
            .iter()
            .map(|(id, row)| {
                let mut parts = row.uses.found(&media);
                parts.push(row.hash.clone());
                let key = hash(parts.iter().map(String::as_bytes));
                Ok((id.clone(), key, row.row.parse()?))
            })
            .collect::<Result<_, DbError>>()?;
        let templates = made
            .into_iter()
            .map(|(id, key, page)| (id, (key, Template::of(&page, &media))))
            .collect();
        let mut site = Self {
            id: site_id,
            trade: super::whole::Trade::of(found.starter()),
            render: RenderSite {
                feeds,
                search: origin::searchable(&found),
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
                shell: appearance.shell(&offline),
            },
            opts: if ask.pretty {
                RenderOptions::pretty()
            } else {
                RenderOptions::default()
            },
            extensions,
            appearance,
            globals,
            media,
            redirects,
            schema,
            loaded: Vec::new(),
            texts,
            drafts_of,
            menu_drafts,
            templates,
            titles,
            shared: String::new(),
        };
        site.fingerprint(&shared_uses)?;
        super::blocking(move || {
            for (at, items) in listed {
                let shape = &site.schema[at];
                let mut made = Vec::with_capacity(items.len());
                let mut seo = Vec::with_capacity(items.len());
                for (mut item, texts) in items {
                    seo.push(std::mem::take(&mut item.seo));
                    made.push(render::item_with(shape, &item, texts, &site.media));
                }
                site.render.collections.push(gesso_render::Collection {
                    slug: shape.collection.slug.clone(),
                    sort: shape.collection.settings.sort.clone(),
                    items: made,
                });
                site.loaded.push(Loaded { shape: at, seo });
            }
            Ok(site)
        })
        .await
    }

    /// Without a menu, a header and a footer, to show a piece of a page.
    pub(super) fn without_shell(mut self) -> Self {
        let shell = &mut self.render.shell;
        shell.menu.clear();
        shell.header = None;
        shell.footer = None;
        self.globals = <_>::default();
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
        let found = globals.found(&self.media).into_iter();
        parts.extend(found.map(String::into_bytes));
        self.shared = hash(parts.iter().map(Vec::as_slice));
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
            let key = self.shape_key(shape);
            let crumbs = self.crumbs_key(&self.crumbs(&format!("{route}/x")));
            let pairs: Vec<_> = collection.items.iter().zip(&loaded.seo).collect();
            let items = parallel(&pairs, |(item, seo)| {
                let seo_json = Value::Object((*seo).clone()).to_string();
                Source {
                    path: format!("{route}/{}", item.slug),
                    key: hash([
                        self.shared.as_bytes(),
                        key.as_bytes(),
                        crumbs.as_bytes(),
                        &hashes.of(&item.id),
                        seo_json.as_bytes(),
                    ]),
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
        let template = self.templates.get(&shape.collection.id);
        Subject {
            schema: &self.schema,
            shape,
            item,
            seo,
            template: template.map(|(_, template)| template),
        }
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

    /// Whether an old address leads somewhere.
    pub(super) fn forwards(&self, path: &str) -> bool {
        Address::parse(path).is_ok_and(|source| self.redirects.contains_key(&source))
    }

    /// What a browser may do with a draft of `page`.
    pub(super) fn preview_policy(&self, page: &RenderPage) -> String {
        let pages = [PageMeta::of(&self.render, page)];
        gesso_render::SitePolicy::for_site(&self.render, &pages, &self.extensions).preview()
    }

    fn page_key(&self, row: &Row) -> String {
        let mut parts = vec![self.shared.clone(), row.hash.clone()];
        parts.extend(row.uses.found(&self.media));
        parts.push(self.crumbs_key(&self.crumbs(&row.row.slug)));
        hash(parts.iter().map(String::as_bytes))
    }

    /// What an item page takes from its collection and its template.
    fn shape_key(&self, shape: &Shape) -> String {
        if let Some((key, _)) = self.templates.get(&shape.collection.id) {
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
        let front = Crumb {
            title: self.render.name.clone(),
            slug: String::new(),
        };
        let above = path.match_indices('/').filter_map(|(at, _)| {
            let slug = &path[..at];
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
        let mut page = match what {
            What::Page(row) => render::page(&row.row.parse()?, &self.media),
            What::Item(subject) => subject.page(path.to_owned(), resolver),
        };
        page.crumbs = self.crumbs(path);
        self.decorate(&mut page);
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

    fn decorate(&self, page: &mut RenderPage) {
        let shell = &self.render.shell;
        self.appearance
            .decorate(page, &self.globals, shell, &self.media);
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
        resolver: &Resolver<'_>,
    ) -> Result<RenderPage, PublishError> {
        self.decorate(&mut page);
        let font = page.tree.style.props.entry("font-family".into());
        font.or_insert_with(|| "system-ui".into());
        Ok(fill(page, At::default(), resolver)?.page)
    }

    pub(super) fn html(&self, page: &RenderPage) -> Result<String, PublishError> {
        Ok(render_page_with(&self.render, page, &self.opts, &self.extensions)?.html)
    }

    /// Files besides pages and media: 404, the page around forms, sitemap,
    /// robots, feeds, search, redirects, the security policy, and a front page
    /// when no page is the home page.
    pub(super) fn other_files(
        &self,
        pages: &[PageMeta],
        resolver: &Resolver<'_>,
    ) -> Result<Vec<(String, Vec<u8>)>, PublishError> {
        let mut files = site_files(&self.render, pages, &self.extensions)?;
        for feed in self.feeds(resolver) {
            files.extend(feed.files(&self.render));
        }
        let missing = self.dress(not_found(&self.render), resolver)?;
        let site = not_found_site(&self.render);
        let none = ExtensionRuntime::empty();
        let missing = render_page_with(&site, &missing, &self.opts, &none)?;
        files.push(("404.html".into(), missing.html));
        let form = self.dress(own_page(), resolver)?;
        let form = Frame::of(&self.id, &self.render, &form)?;
        files.push((
            FORM_PAGE.into(),
            serde_json::to_string(&form).map_err(DbError::from)?,
        ));
        let live = pages.iter().map(|p| p.slug.as_str()).collect();
        let moved = redirects::files(&self.redirects, &live);
        let home_moved = moved.iter().any(|(rel, _)| rel == "index.html");
        files.extend(moved);
        if !home_moved {
            if let Some(home) = fallback_home(&self.render, pages) {
                let home = self.dress(home, resolver)?;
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

    fn feeds(&self, resolver: &Resolver<'_>) -> Vec<Feed> {
        let loaded = self.loaded.iter().zip(&self.render.collections);
        let fed = loaded.filter_map(|(loaded, items)| {
            let shape = &self.schema[loaded.shape];
            let link = feed_link(shape, &self.render.name)?;
            let is_shown = self.render.feeds.iter().any(|f| f.route == link.route);
            if !is_shown {
                return None;
            }
            let mut entries: Vec<_> = items.items.iter().zip(&loaded.seo).collect();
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

/// Paths that visitors cannot open: drafts, pages in the trash, and those of
/// `others` that nothing public answers at. `/` always
/// answers, with a list of the pages when there is no home page.
async fn offline<'a>(
    pool: &sqlx::SqlitePool,
    site_id: &str,
    others: impl Iterator<Item = &'a str>,
    live: &HashSet<&str>,
    redirects: &redirects::Map,
) -> Result<HashSet<String>, PublishError> {
    let mut conn = pool.acquire().await.map_err(DbError::from)?;
    let moved: HashSet<String> = redirects.keys().map(Address::text).collect();
    let pages = gesso_db::pages::slugs_in(&mut conn, site_id).await?;
    let pages = pages.into_iter().filter(|slug| is_address(slug));
    Ok(pages
        .chain(others.map(str::to_owned))
        .filter(|slug| !slug.is_empty() && !moved.contains(slug) && !live.contains(&**slug))
        .collect())
}
