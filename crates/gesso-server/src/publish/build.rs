//! Building a site: which pages have to be rendered, and what is remembered of
//! them. How they get online is in [`super::steps`].
//!
//! Every page has a key: a hash of its stored row, or of its item and the
//! template, and of everything outside it that every binding shares (site
//! settings, appearance, extensions, the images it uses, and the gesso binary
//! itself). What its bindings read is kept too: which items were looked up, and
//! which part of which list was shown. A page whose key, readings and published
//! file are all unchanged since the last publish stays as it is; all others are
//! rendered. So an edit to an item renders its own page and
//! the pages that show it, and nothing else. The rest of the site (sitemap,
//! feeds, redirects, host rules) is cheap to make and always made again, but only
//! written where it differs: a site can have thousands of old addresses.
//! The result is byte for byte what a full build would write, because a page
//! is only reused when nothing it is made from differs.

use super::lookup::Rooms;
use super::media::Copies;
use super::out_dir::{self, Stamp};
use super::precompress::Packed;
use super::site::{hash, Ask, Hashes, Row, Site, Uses};
use super::steps::{page_file, Build, Done, Steps};
use super::{parallel, PublishError, PublishReport, PublishRequest};
use gesso_core::content::address::Source as Address;
use gesso_db::published::{self, PublishedRow};
use gesso_render::{PageMeta, Reads};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::Path;

/// One page of the last publish.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct PageEntry {
    /// Changes with what is stored for this page alone, see [`Build`]. `uses`
    /// holds for exactly this row, and is empty for the page of an item.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub row: String,
    #[serde(default)]
    pub uses: Uses,
    /// [`Source::key`].
    pub key: String,
    /// What its bindings read, and a hash of what they got.
    pub reads: Reads,
    pub got: String,
    /// How many pages its list takes. They have entries of their own.
    pub pages: u32,
    pub meta: PageMeta,
    /// Hash of the rendered HTML.
    pub html: String,
    pub stamp: Stamp,
}

/// Remembered from the last publish. Only trusted while the live site still
/// carries the same build id, or a publish was cut off, after which every file is
/// looked at. So a lost or stale cache costs a full build and nothing else.
#[derive(Default, Serialize, Deserialize)]
pub(super) struct Cache {
    pub build: String,
    pub pages: HashMap<String, PageEntry>,
    pub media: Copies,
    /// Hash of each file that is neither a page nor media, and what it looks like.
    #[serde(default)]
    pub others: HashMap<String, (String, Stamp)>,
    #[serde(default)]
    pub packed: Packed,
    /// Of the search boxes. Their files are among the others.
    #[serde(default)]
    pub lookup: Rooms,
}

/// A file besides pages and media.
pub(super) struct Other {
    pub rel: String,
    pub body: Vec<u8>,
    pub hash: String,
}

impl Other {
    pub(super) fn new(rel: String, body: Vec<u8>) -> Self {
        let hash = hash([body.as_slice()]);
        Self { rel, body, hash }
    }
}

impl Cache {
    pub(super) fn load(path: Option<&Path>, root: &Path) -> Self {
        path.and_then(|p| fs::read(p).ok())
            .and_then(|body| serde_json::from_slice::<Self>(&body).ok())
            .filter(|cache| {
                out_dir::live_build(root)
                    .is_some_and(|live| live == cache.build || out_dir::is_unfinished(root))
            })
            .unwrap_or_default()
    }

    /// Every file it describes, and what each looks like.
    pub(super) fn files(&self) -> HashMap<String, Stamp> {
        let pages = self.pages.iter();
        let pages = pages.map(|(path, page)| (page_file(path), page.stamp));
        let media = self.media.iter();
        let media = media.map(|(name, copied)| (format!("media/{name}"), copied.stamp()));
        let others = self.others.iter();
        let others = others.map(|(rel, (_, stamp))| (rel.clone(), *stamp));
        let packed = self.packed.iter().map(|(rel, stamp)| (rel.clone(), *stamp));
        pages.chain(media).chain(others).chain(packed).collect()
    }

    /// Losing the cache is harmless, so failures are only logged.
    pub(super) fn save(&self, path: &Path) {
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

/// Render and write a site. See the module docs of [`super`] for the guarantees.
pub async fn publish_site(
    pool: &sqlx::SqlitePool,
    req: PublishRequest<'_>,
) -> Result<PublishReport, PublishError> {
    let done = publish_in_steps(pool, req, Steps::default()).await?;
    Ok(done.report)
}

/// [`publish_site`] for somebody who waits for the first step only.
pub(super) async fn publish_in_steps(
    pool: &sqlx::SqlitePool,
    req: PublishRequest<'_>,
    mut steps: Steps,
) -> Result<Done, PublishError> {
    // Check the destination before reading anything.
    let root = out_dir::plan(req.out, &req.protected)?;
    // Held until the new site is swapped in (moved into the blocking task).
    let lock = out_dir::lock(&root)?;
    // Before anything else is read: what is stored from here on is news to the
    // next publish.
    let seen = gesso_db::live_log::last(pool).await?;
    let found = super::resolve_site(pool, req.site).await?;
    let site_id = found.id.clone();
    let rows = published::list_rows(pool, &site_id).await?;
    if let Some(bad) = rows.iter().find(|p| !super::is_publishable_slug(&p.slug)) {
        return Err(PublishError::Slug(bad.slug.clone()));
    }
    let templates = published::template_rows(pool, &site_id).await?;

    let cache_file = req
        .incremental
        .then(|| out_dir::cache_file(&root))
        .transpose()?;
    let (live, cached) = (root.clone(), cache_file.clone());
    let resume = steps.resume.take();
    if resume.is_none() && out_dir::is_unfinished(&root) {
        steps.trusted = false;
    }
    let (cache, rows, templates) = super::blocking(move || {
        let cache = resume.unwrap_or_else(|| Cache::load(cached.as_deref(), &live));
        let rows = scan(rows, &cache)?;
        let templates = templates
            .into_iter()
            .map(|(collection, row)| Ok((collection, Row::new(row)?)));
        let templates: Result<Vec<_>, PublishError> = templates.collect();
        Ok((cache, rows, templates?))
    })
    .await?;
    let ask = Ask {
        base_url: req.base_url,
        default_url: req.default_url,
        pretty: req.pretty,
        media_dir: req.media_dir.as_deref(),
        only: None,
        drafts: Vec::new(),
        stand_ins: false,
        all_drafts: false,
        out: Some(&root),
        near: None,
        change: None,
    };
    let site = Site::load(pool, found, &rows, &templates, ask).await?;
    let changers = site.changers.clone();
    super::blocking(move || {
        let _lock = lock;
        let resolvers = site.resolvers();
        let hashes = Hashes::of_site(&site);
        let sources = site.sources(&rows, &hashes);
        let live = sources.iter().map(|source| source.path.as_str()).collect();
        let before = cache.pages.keys().map(String::as_str);
        let gone = site.gone(before, &live);
        let mut moved = site.redirects.clone();
        for (path, _, to) in &gone {
            if let Some(source) = Address::of(path, None) {
                moved.entry(source).or_insert_with(|| to.clone());
            }
        }
        drop(live);
        let due = site.locals.as_ref().and_then(super::locals::Locals::due);
        let about = |report: PublishReport| PublishReport {
            site_id: site_id.clone(),
            out: root.clone(),
            due,
            ..report
        };
        let full = PublishReport {
            news: changers.news(),
            gone: gone.into_iter().map(|(path, id, _)| (path, id)).collect(),
            ..about(PublishReport::default())
        };
        // Told once: at the first step if there are two, else at the end.
        let told = std::sync::Arc::new(std::sync::Mutex::new(Some(full)));
        if let Some(online) = steps.online.take() {
            let told = told.clone();
            steps.online = Some(Box::new(move |report| {
                let full = told.lock().unwrap_or_else(|e| e.into_inner()).take();
                online(full.unwrap_or_default().with(report));
            }));
        }
        let build = Build {
            swap: cache.build.is_empty(),
            site: &site,
            resolvers: &resolvers,
            sources,
            moved,
            hashes,
            root: &root,
            cache: cache_file.as_deref(),
            max_bytes: req.max_bytes,
        };
        let mut done = build.run(cache, steps)?;
        if cache_file.is_some() && done.left.is_none() {
            if let Err(error) = out_dir::write_seen(&root, Some(&seen)) {
                tracing::warn!(%error, "could not note what the published site has");
            }
        }
        let full = told.lock().unwrap_or_else(|e| e.into_inner()).take();
        done.report = match full {
            Some(full) => full.with(done.report),
            None => about(done.report),
        };
        Ok(done)
    })
    .await
}

/// Hash every row, and read what a page uses unless the last publish already
/// did so for the same row.
fn scan(rows: Vec<PublishedRow>, cache: &Cache) -> Result<Vec<Row>, PublishError> {
    let read = parallel(&rows, |row| {
        let hash = Row::hash_of(row);
        let known = cache.pages.get(&row.slug).filter(|p| p.row == hash);
        let uses = match known {
            Some(page) => page.uses.clone(),
            None => Uses::of(row)?,
        };
        Ok::<_, PublishError>((hash, uses))
    });
    rows.into_iter()
        .zip(read)
        .map(|(row, read)| read.map(|(hash, uses)| Row { row, hash, uses }))
        .collect()
}
