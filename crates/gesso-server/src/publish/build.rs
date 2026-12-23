//! Building a site: which pages have to be rendered, and putting the new site
//! together in a staging folder.
//!
//! Every page has a key: a hash of its stored row and of everything outside
//! the page that shows up in its HTML (site settings, appearance, extensions,
//! the collections it lists, the images it uses, and the gesso binary itself).
//! A page whose key and published file are both unchanged since the last
//! publish is taken over from the live site; all others are rendered. The
//! rest of the site (sitemap, feeds, redirects, host rules) is cheap and
//! always rebuilt.
//! The result is byte for byte what a full build would write, because a page
//! is only reused when nothing it is made from differs.

use super::media::{self, Copies, MediaFiles};
use super::out_dir::{self, Stamp};
use super::precompress::{self, Packed, Plain};
use super::{origin, parallel, redirects, PublishError, PublishReport, PublishRequest};
use crate::forms::page::{Frame, FILE as FORM_PAGE};
use crate::render;
use gesso_core::content::address::Source;
use gesso_core::content::{is_template_slug, Shape};
use gesso_db::published::{self, PublishedItem, PublishedRow};
use gesso_render::{
    fallback_home, not_found, not_found_site, own_page, render_page_with, site_files, At,
    ExtensionRuntime, PageMeta, RenderOptions, RenderPage, RenderSite, Resolver,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

/// What a page refers to, read from its tree and SEO settings.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Uses {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    collections: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    images: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    aliases: Vec<String>,
}

/// One page of the last publish.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct PageEntry {
    /// Hash of the stored row; `uses` holds for exactly this row.
    row: String,
    uses: Uses,
    key: String,
    meta: PageMeta,
    /// Hash of the rendered HTML.
    html: String,
    stamp: Stamp,
}

/// Remembered from the last publish. Only trusted while the live site still
/// carries the same build id, so a lost or stale cache costs a full build and
/// nothing else.
#[derive(Default, Serialize, Deserialize)]
struct Cache {
    build: String,
    pages: HashMap<String, PageEntry>,
    media: Copies,
    /// Hash of each file that is neither a page nor media.
    #[serde(default)]
    others: HashMap<String, String>,
    #[serde(default)]
    packed: Packed,
}

/// A file besides pages and media.
struct Other {
    rel: String,
    body: Vec<u8>,
    hash: String,
}

impl Other {
    fn new(rel: String, body: Vec<u8>) -> Self {
        let hash = hash([body.as_slice()]);
        Self { rel, body, hash }
    }
}

impl Cache {
    fn load(path: Option<&Path>, root: &Path) -> Self {
        path.and_then(|p| fs::read(p).ok())
            .and_then(|body| serde_json::from_slice::<Self>(&body).ok())
            .filter(|cache| out_dir::live_build(root).as_deref() == Some(&cache.build))
            .unwrap_or_default()
    }

    /// Losing the cache is harmless, so failures are only logged.
    fn save(&self, path: &Path) {
        let tmp = path.with_extension("tmp");
        let saved = serde_json::to_vec(self)
            .map_err(std::io::Error::from)
            .and_then(|body| fs::write(&tmp, body))
            .and_then(|()| fs::rename(&tmp, path));
        if let Err(e) = saved {
            tracing::warn!(error = %e, "could not save the publish cache");
        }
    }
}

/// Length-prefixed parts, so no two different inputs hash alike.
fn hash<'a>(parts: impl IntoIterator<Item = &'a [u8]>) -> String {
    let mut h = blake3::Hasher::new();
    for part in parts {
        h.update(&(part.len() as u64).to_le_bytes());
        h.update(part);
    }
    h.finalize().to_hex().to_string()
}

fn row_hash(row: &PublishedRow) -> String {
    hash([
        row.id.as_bytes(),
        row.slug.as_bytes(),
        row.title.as_bytes(),
        &row.published_at.to_le_bytes(),
        row.seo_json.as_bytes(),
        row.tree_json.as_bytes(),
    ])
}

/// Changes with the gesso binary: another version may render differently.
fn binary_stamp() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|exe| Stamp::of(&exe.canonicalize().ok()?))
        .map_or_else(
            // Unknown binary: never equal to what an earlier process saved.
            || format!("{}-{}", std::process::id(), gesso_db::now_ms()),
            |stamp| format!("{stamp:?}"),
        )
}

fn uses_of(row: &PublishedRow) -> Result<Uses, PublishError> {
    let page = row.parse()?;
    let tree = render::tree_with_props(&page);
    let mut uses = Uses {
        aliases: redirects::aliases(&page.slug, &page.seo)?,
        ..Uses::default()
    };
    render::listed_collections(&tree, &mut uses.collections);
    render::image_srcs(&tree, &mut uses.images);
    Ok(uses)
}

/// Everything read from the database for one build.
struct Site {
    id: String,
    render: RenderSite,
    opts: RenderOptions,
    extensions: ExtensionRuntime,
    appearance: crate::appearance::Appearance,
    globals: (Vec<serde_json::Value>, Vec<serde_json::Value>),
    media: MediaFiles,
    redirects: redirects::Map,
    /// Hash of what every page shares.
    shared: String,
    /// Hash of each listed collection and of all it refers to, by slug.
    collections: HashMap<String, String>,
}

impl Site {
    /// Hash what every page shares, including what the header and footer use.
    fn fingerprint(&mut self, schema: &[Shape], globals: &Uses) -> Result<(), PublishError> {
        let json = |v: Result<Vec<u8>, serde_json::Error>| v.map_err(gesso_db::DbError::from);
        let mut own = BTreeMap::new();
        for c in &self.render.collections {
            let hash = hash([json(serde_json::to_vec(c))?.as_slice()]);
            own.insert(c.slug.as_str(), hash);
        }
        for slug in own.keys() {
            let reached = render::reached(schema, [*slug]);
            let parts = reached.iter().filter_map(|slug| own.get(slug));
            let hash = hash(parts.map(String::as_bytes));
            self.collections.insert((*slug).to_owned(), hash);
        }
        let settings = RenderSite {
            collections: Vec::new(),
            ..self.render.clone()
        };
        self.shared = hash([
            binary_stamp().as_bytes(),
            &json(serde_json::to_vec(&settings))?,
            &json(serde_json::to_vec(&self.appearance))?,
            format!("{:?}", self.opts).as_bytes(),
            format!("{:?}", self.extensions).as_bytes(),
        ]);
        self.shared = self.key("", globals);
        Ok(())
    }

    fn key(&self, row: &str, uses: &Uses) -> String {
        let mut parts = vec![self.shared.clone(), row.to_owned()];
        for slug in &uses.collections {
            parts.push(slug.clone());
            parts.push(self.collections.get(slug).cloned().unwrap_or_default());
        }
        for src in &uses.images {
            parts.push(src.clone());
            parts.push(self.media.describe(src));
        }
        hash(parts.iter().map(String::as_bytes))
    }

    fn page(
        &self,
        row: &PublishedRow,
        resolver: &Resolver<'_>,
    ) -> Result<RenderPage, PublishError> {
        let mut page = render::page(&row.parse()?, &self.media);
        self.decorate(&mut page);
        fill(&mut page, resolver)?;
        Ok(page)
    }

    fn decorate(&self, page: &mut RenderPage) {
        let shell = &self.render.shell;
        self.appearance
            .decorate(page, &self.globals, shell, &self.media);
    }

    /// Put a page that Gesso wrote itself into the look of the site.
    fn dress(&self, page: &mut RenderPage) {
        self.decorate(page);
        let font = page.tree.style.props.entry("font-family".into());
        font.or_insert_with(|| "system-ui".into());
    }

    fn html(&self, page: &RenderPage) -> Result<String, PublishError> {
        Ok(render_page_with(&self.render, page, &self.opts, &self.extensions)?.html)
    }

    /// Files besides pages and media: 404, the page around forms, sitemap,
    /// robots, feeds, redirects, the security policy, and a front page when no
    /// page is the home page.
    fn other_files(
        &self,
        pages: &[PageMeta],
        resolver: &Resolver<'_>,
    ) -> Result<Vec<Other>, PublishError> {
        let mut files = site_files(&self.render, pages, &self.extensions)?;
        let mut missing = not_found(&self.render);
        self.dress(&mut missing);
        fill(&mut missing, resolver)?;
        let site = not_found_site(&self.render);
        let none = ExtensionRuntime::empty();
        let missing = render_page_with(&site, &missing, &self.opts, &none)?;
        files.push(("404.html".into(), missing.html));
        let mut form = own_page();
        self.dress(&mut form);
        fill(&mut form, resolver)?;
        let form = Frame::of(&self.id, &self.render, &form)?;
        let form = serde_json::to_string(&form).map_err(gesso_db::DbError::from)?;
        files.push((FORM_PAGE.into(), form));
        let live = pages.iter().map(|p| p.slug.as_str()).collect();
        let moved = redirects::files(&self.redirects, &live);
        let home_moved = moved.iter().any(|(rel, _)| rel == "index.html");
        files.extend(moved);
        if !home_moved {
            if let Some(mut home) = fallback_home(&self.render, pages) {
                self.dress(&mut home);
                fill(&mut home, resolver)?;
                files.push(("index.html".into(), self.html(&home)?));
            }
        }
        let host = crate::site::host_files(&self.render, pages, &self.extensions);
        let text = files
            .into_iter()
            .map(|(rel, text)| Other::new(rel, text.into_bytes()));
        Ok(text
            .chain(
                host.map_err(gesso_db::DbError::from)?
                    .into_iter()
                    .map(|(rel, body)| Other::new(rel, body)),
            )
            .collect())
    }
}

/// Put items into the lists of a page.
fn fill(page: &mut RenderPage, resolver: &Resolver<'_>) -> Result<(), PublishError> {
    if page.tree.is_bound() {
        page.tree = resolver.resolve(&page.tree, At::default())?.tree;
    }
    Ok(())
}

struct Row {
    row: PublishedRow,
    hash: String,
    uses: Uses,
}

/// Render and write a site. See the module docs of [`super`] for the guarantees.
pub async fn publish_site(
    pool: &sqlx::SqlitePool,
    req: PublishRequest<'_>,
) -> Result<PublishReport, PublishError> {
    // Check the destination before reading anything.
    let root = out_dir::plan(req.out, &req.protected)?;
    // Held until the new site is swapped in (moved into the blocking task).
    let lock = out_dir::lock(&root)?;
    let found = super::resolve_site(pool, req.site).await?;
    let site_id = found.id.clone();
    let rows = published::list_rows(pool, &site_id).await?;
    if let Some(bad) = rows.iter().find(|p| !super::is_publishable_slug(&p.slug)) {
        return Err(PublishError::Slug(bad.slug.clone()));
    }

    let cache_file = req
        .incremental
        .then(|| out_dir::cache_file(&root))
        .transpose()?;
    let (live, cached) = (root.clone(), cache_file.clone());
    let (cache, rows) = blocking(move || {
        let cache = Cache::load(cached.as_deref(), &live);
        let rows = scan(rows, &cache)?;
        Ok((cache, rows))
    })
    .await?;

    let appearance = crate::appearance::load(pool, &site_id).await?;
    let globals = appearance.globals();
    let mut shared_uses = Uses::default();
    for tree in globals.0.iter().chain(&globals.1) {
        render::image_srcs(tree, &mut shared_uses.images);
        render::listed_collections(tree, &mut shared_uses.collections);
    }
    let all_uses = || rows.iter().map(|r| &r.uses).chain([&shared_uses]);
    let wanted: BTreeSet<&str> = all_uses()
        .flat_map(|u| u.collections.iter().map(String::as_str))
        .collect();
    let schema = if wanted.is_empty() {
        Vec::new()
    } else {
        published::site_schema(pool, &site_id).await?
    };
    let listed = listed_items(pool, &schema, &wanted).await?;
    // Published items of listed collections put the images in their image
    // fields on the page too.
    let mut media_ids = Vec::new();
    for list in &listed {
        render::image_field_values(&list.shape.fields, &list.items, &mut media_ids);
    }
    let srcs: BTreeSet<&String> = all_uses().flat_map(|u| &u.images).collect();
    let mut media = match &req.media_dir {
        Some(dir) => MediaFiles::load(pool, dir, srcs, &media_ids).await?,
        None => MediaFiles::default(),
    };
    let head = crate::site::head(pool, &site_id, &appearance, req.media_dir.as_deref()).await?;
    if let Some((font, dir)) = head.font.as_ref().zip(req.media_dir.as_deref()) {
        media.add(dir, crate::site::font_names(font, dir)?);
    }
    let hops = gesso_db::redirects::list_for_site(pool, &site_id).await?;
    let old_paths = rows
        .iter()
        .map(|r| (r.row.slug.as_str(), r.uses.aliases.as_slice()));
    let paths = rows.iter().map(|r| r.row.slug.as_str()).collect();
    let redirects = redirects::resolve(old_paths, &hops, &paths)?;
    let offline = offline(pool, &site_id, &rows, &redirects).await?;

    let mut site = Site {
        id: site_id.clone(),
        render: RenderSite {
            base_url: origin::public_url(&found, req.base_url, req.default_url),
            lang: origin::language(&found),
            name: found.name,
            pages: Vec::new(),
            collections: listed
                .iter()
                .map(|l| render::collection(l.shape, &l.items, l.pages, &media))
                .collect(),
            favicon: appearance.favicon(),
            webfont_href: appearance.webfont_href(),
            webfont_family: appearance.webfont_family(),
            head_html: appearance.head_html(),
            head,
            shell: appearance.shell(&offline),
        },
        opts: if req.pretty {
            RenderOptions::pretty()
        } else {
            RenderOptions::default()
        },
        extensions: crate::extensions::runtime_for_site(pool, &site_id).await?,
        appearance,
        globals,
        media,
        redirects,
        shared: String::new(),
        collections: HashMap::new(),
    };
    blocking(move || {
        let _lock = lock;
        site.fingerprint(&schema, &shared_uses)?;
        let build = Build {
            incremental: req.incremental,
            site: &site,
            resolver: &Resolver::new(&site.render.collections, &site.render.lang),
            root: &root,
            before: &cache,
        };
        let (cache, report) = build.run(&rows)?;
        if let (Some(cache), Some(path)) = (cache, &cache_file) {
            cache.save(path);
        }
        Ok(PublishReport {
            site_id,
            out: root,
            ..report
        })
    })
    .await
}

/// Slugs of pages that visitors cannot open: drafts, and pages in the trash.
/// `/` always answers, with a list of the pages when there is no home page.
async fn offline(
    pool: &sqlx::SqlitePool,
    site_id: &str,
    published: &[Row],
    redirects: &redirects::Map,
) -> Result<HashSet<String>, PublishError> {
    let mut conn = pool.acquire().await.map_err(gesso_db::DbError::from)?;
    let moved: HashSet<String> = redirects.keys().map(Source::text).collect();
    let mut slugs: HashSet<String> = gesso_db::pages::slugs_in(&mut conn, site_id)
        .await?
        .into_iter()
        .filter(|slug| !slug.is_empty() && !is_template_slug(slug) && !moved.contains(slug))
        .collect();
    for page in published {
        slugs.remove(&page.row.slug);
    }
    Ok(slugs)
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, PublishError> + Send + 'static,
) -> Result<T, PublishError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| std::io::Error::other(format!("publish task failed: {e}")))?
}

/// Hash every row, and read what a page uses unless the last publish already
/// did so for the same row.
fn scan(rows: Vec<PublishedRow>, cache: &Cache) -> Result<Vec<Row>, PublishError> {
    let read = parallel(&rows, |row| {
        let hash = row_hash(row);
        let known = cache.pages.get(&row.slug).filter(|p| p.row == hash);
        let uses = match known {
            Some(page) => page.uses.clone(),
            None => uses_of(row)?,
        };
        Ok::<_, PublishError>((hash, uses))
    });
    rows.into_iter()
        .zip(read)
        .map(|(row, read)| read.map(|(hash, uses)| Row { row, hash, uses }))
        .collect()
}

struct Listed<'a> {
    shape: &'a Shape,
    /// Each item has a page of its own.
    pages: bool,
    items: Vec<PublishedItem>,
}

/// All published items of the collections in `wanted`, and of those they
/// refer to.
async fn listed_items<'a>(
    pool: &sqlx::SqlitePool,
    schema: &'a [Shape],
    wanted: &BTreeSet<&str>,
) -> Result<Vec<Listed<'a>>, PublishError> {
    let mut listed = Vec::new();
    let reached = render::reached(schema, wanted.iter().copied());
    let mut conn = pool.acquire().await.map_err(gesso_db::DbError::from)?;
    for shape in schema {
        if reached.contains(shape.collection.slug.as_str()) {
            listed.push(Listed {
                shape,
                pages: published::has_item_pages(&mut conn, &shape.collection).await?,
                items: published::all_items(&mut conn, &shape.collection.id).await?,
            });
        }
    }
    Ok(listed)
}

/// The folder the new site is put together in.
pub(super) struct Staging {
    pub dir: PathBuf,
    /// Files already in place: links to the live site.
    pub kept: HashSet<String>,
}

struct Build<'a> {
    incremental: bool,
    site: &'a Site,
    resolver: &'a Resolver<'a>,
    root: &'a Path,
    before: &'a Cache,
}

/// Where a page of the new site comes from.
struct Placed {
    entry: PageEntry,
    /// The new file, or `None` when the published one was linked.
    written: Option<PathBuf>,
}

impl Build<'_> {
    /// Returns the report, and the cache to save when anything was written.
    fn run(&self, rows: &[Row]) -> Result<(Option<Cache>, PublishReport), PublishError> {
        let keys = parallel(rows, |r| self.site.key(&r.hash, &r.uses));
        if let Some(files) = self.already_live(rows, &keys)? {
            return Ok((None, report(rows.len(), 0, false, files)));
        }
        let staging = self.stage(rows, &keys)?;
        match self.write(rows, &keys, &staging) {
            Ok((cache, rendered, files)) => {
                // A page published again without edits gives the same files. With
                // the same input, the live folder itself was damaged and repaired.
                let same_input = self.before.pages.len() == rows.len()
                    && rows.iter().zip(&keys).all(|(row, key)| {
                        let before = self.before.pages.get(&row.row.slug);
                        before.is_some_and(|p| p.key == *key)
                    });
                let changed = same_input || cache.build != self.before.build;
                Ok((Some(cache), report(rows.len(), rendered, changed, files)))
            }
            Err(e) => {
                out_dir::discard(&staging.dir);
                Err(e)
            }
        }
    }

    fn stage(&self, rows: &[Row], keys: &[String]) -> Result<Staging, PublishError> {
        if !self.incremental {
            return Ok(Staging {
                dir: out_dir::stage(self.root)?,
                kept: HashSet::new(),
            });
        }
        let pages = rows.iter().zip(keys).filter_map(|(row, key)| {
            let entry = self.before.pages.get(&row.row.slug)?;
            (entry.key == *key).then(|| (page_file(&row.row.slug), entry.stamp))
        });
        let media = self.site.media.reusable(&self.before.media);
        let mut reuse: HashMap<String, Stamp> = pages.chain(media).collect();
        let packed: Vec<(String, Stamp)> = reuse
            .keys()
            .flat_map(|rel| precompress::names(rel))
            .filter_map(|rel| self.before.packed.get(&rel).map(|stamp| (rel, *stamp)))
            .collect();
        reuse.extend(packed);
        let (dir, kept) = out_dir::stage_spare(self.root, &reuse)?;
        Ok(Staging { dir, kept })
    }

    /// The file list of the live site if a build would reproduce it exactly.
    fn already_live(
        &self,
        rows: &[Row],
        keys: &[String],
    ) -> Result<Option<Vec<String>>, PublishError> {
        let before = &self.before.pages;
        if self.before.build.is_empty() || before.len() != rows.len() {
            return Ok(None);
        }
        let mut entries = Vec::with_capacity(rows.len());
        for (row, key) in rows.iter().zip(keys) {
            match before.get(&row.row.slug).filter(|p| p.key == *key) {
                Some(entry) => entries.push(entry),
                None => return Ok(None),
            }
        }
        let same_media = self.site.media.unchanged(self.root, &self.before.media);
        let same_pages = || {
            parallel(&entries, |p| {
                Stamp::of(&self.root.join(page_file(&p.meta.slug))) == Some(p.stamp)
            })
            .into_iter()
            .all(|same| same)
        };
        let same_packed = || {
            let packed: Vec<_> = self.before.packed.iter().collect();
            parallel(&packed, |(rel, stamp)| {
                Stamp::of(&self.root.join(rel)) == Some(**stamp)
            })
            .into_iter()
            .all(|same| same)
        };
        if !same_media || !same_pages() || !same_packed() {
            return Ok(None);
        }
        let metas: Vec<PageMeta> = entries.iter().map(|p| p.meta.clone()).collect();
        let others = self.site.other_files(&metas, self.resolver)?;
        let pages = entries.iter().map(|p| (page_file(&p.meta.slug), &p.html));
        let (build, files) = build_id(pages, &self.before.media, &others);
        let same = build == self.before.build
            && others
                .iter()
                .all(|o| fs::read(self.root.join(&o.rel)).is_ok_and(|b| b == o.body));
        Ok(same.then_some(files))
    }

    fn write(
        &self,
        rows: &[Row],
        keys: &[String],
        staging: &Staging,
    ) -> Result<(Cache, usize, Vec<String>), PublishError> {
        let dir = staging.dir.as_path();
        let jobs: Vec<(&Row, &String)> = rows.iter().zip(keys).collect();
        let placed: Vec<Placed> = parallel(&jobs, |(row, key)| self.place(row, key, staging))
            .into_iter()
            .collect::<Result<_, _>>()?;
        let (media, mut written) = self
            .site
            .media
            .place(self.root, &self.before.media, staging)?;
        let metas: Vec<PageMeta> = placed.iter().map(|p| p.entry.meta.clone()).collect();
        let others = self.site.other_files(&metas, self.resolver)?;
        for other in &others {
            let dest = dir.join(&other.rel);
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent)?;
            }
            out_dir::write_new(&dest, &other.body)?;
            written.push(dest);
        }
        let plain = self.plain(&placed, &media, &others);
        let (packed, new) = precompress::place(&plain, self.root, &self.before.packed, staging)?;
        written.extend(new);
        let pages = placed
            .iter()
            .map(|p| (page_file(&p.entry.meta.slug), &p.entry.html));
        let (build, files) = build_id(pages, &media, &others);
        let mut listed: Vec<&str> = files
            .iter()
            .chain(packed.keys())
            .map(String::as_str)
            .collect();
        listed.sort_unstable();
        out_dir::write_manifest(dir, &build, &listed)?;
        written.push(dir.join(out_dir::MANIFEST));

        let pages_before = written.len();
        let mut pages = HashMap::with_capacity(placed.len());
        for p in placed {
            written.extend(p.written);
            pages.insert(p.entry.meta.slug.clone(), p.entry);
        }
        let rendered = written.len() - pages_before;
        out_dir::sync(dir, &written)?;
        out_dir::commit(self.root, dir)?;
        Ok((
            Cache {
                build,
                pages,
                media,
                others: others.into_iter().map(|o| (o.rel, o.hash)).collect(),
                packed,
            },
            rendered,
            files,
        ))
    }

    /// Every file of the new site, and whether the last publish had the same.
    fn plain(&self, pages: &[Placed], media: &Copies, others: &[Other]) -> Vec<Plain> {
        let before = self.before;
        let pages = pages.iter().map(|p| {
            let slug = &p.entry.meta.slug;
            Plain {
                rel: page_file(slug),
                same: before
                    .pages
                    .get(slug)
                    .is_some_and(|b| b.html == p.entry.html),
            }
        });
        let media = media.iter().map(|(name, copied)| Plain {
            rel: format!("media/{name}"),
            same: before.media.get(name) == Some(copied),
        });
        let others = others.iter().map(|o| Plain {
            rel: o.rel.clone(),
            same: before.others.get(&o.rel) == Some(&o.hash),
        });
        pages.chain(media).chain(others).collect()
    }

    /// Link the published page if nothing it is made from changed, else render it.
    fn place(&self, row: &Row, key: &str, staging: &Staging) -> Result<Placed, PublishError> {
        let slug = &row.row.slug;
        let rel = page_file(slug);
        let kept = staging.kept.contains(&rel);
        let dest = staging.dir.join(&rel);
        if !slug.is_empty() && !kept {
            out_dir::make_dirs(&staging.dir, slug)?;
        }
        if let Some(entry) = self.before.pages.get(slug).filter(|p| p.key == key) {
            if kept || out_dir::reuse(&self.root.join(&rel), entry.stamp, &dest) {
                return Ok(Placed {
                    entry: entry.clone(),
                    written: None,
                });
            }
        }
        let page = self.site.page(&row.row, self.resolver)?;
        let html = self.site.html(&page)?;
        out_dir::write_new(&dest, html.as_bytes())?;
        let stamp = Stamp::of(&dest)
            .ok_or_else(|| std::io::Error::other(format!("{rel} disappeared while publishing")))?;
        Ok(Placed {
            entry: PageEntry {
                row: row.hash.clone(),
                uses: row.uses.clone(),
                key: key.to_owned(),
                meta: PageMeta::of(&self.site.render, &page),
                html: hash([html.as_bytes()]),
                stamp,
            },
            written: Some(dest),
        })
    }
}

fn report(pages: usize, rendered: usize, changed: bool, files: Vec<String>) -> PublishReport {
    PublishReport {
        site_id: String::new(),
        out: PathBuf::new(),
        pages,
        rendered,
        changed,
        files,
    }
}

pub(super) fn page_file(slug: &str) -> String {
    if slug.is_empty() {
        "index.html".into()
    } else {
        format!("{slug}/index.html")
    }
}

/// Hash of every path and its content, and the sorted file list without the
/// files only Gesso reads.
fn build_id<'a>(
    pages: impl Iterator<Item = (String, &'a String)>,
    media: &Copies,
    others: &[Other],
) -> (String, Vec<String>) {
    let mut all: Vec<(String, String)> = pages.map(|(rel, html)| (rel, html.clone())).collect();
    all.extend(media::listing(media).map(|(rel, len)| (rel, len.to_string())));
    all.extend(others.iter().map(|o| (o.rel.clone(), o.hash.clone())));
    all.sort();
    let id = hash(
        all.iter()
            .flat_map(|(rel, content)| [rel.as_bytes(), content.as_bytes()]),
    );
    let files = all.into_iter().map(|(rel, _)| rel);
    (id, files.filter(|rel| !rel.starts_with('.')).collect())
}
