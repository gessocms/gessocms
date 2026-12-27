//! Building a site: which pages have to be rendered, and putting the new site
//! together in a staging folder.
//!
//! Every page has a key: a hash of its stored row, or of its item and the
//! template, and of everything outside it that every binding shares (site
//! settings, appearance, extensions, the images it uses, and the gesso binary
//! itself). What its bindings read is kept too: which items were looked up, and
//! which part of which list was shown. A page whose key, readings and published
//! file are all unchanged since the last publish is taken over from the live
//! site; all others are rendered. So an edit to an item renders its own page and
//! the pages that show it, and nothing else. The rest of the site (sitemap,
//! feeds, redirects, host rules) is cheap to make and always made again, but only
//! written where it differs: a site can have thousands of old addresses.
//! The result is byte for byte what a full build would write, because a page
//! is only reused when nothing it is made from differs.

use super::media::{self, Copies};
use super::out_dir::{self, Stamp};
use super::precompress::{self, Packed, Plain};
use super::site::{hash, Ask, Hashes, Row, Site, Source, Uses, What};
use super::voices::Resolvers;
use super::{parallel, PublishError, PublishReport, PublishRequest};
use gesso_core::content::address::Source as Address;
use gesso_db::published::{self, PublishedRow};
use gesso_render::Resolver;
use gesso_render::{page_path, PageMeta, Reads};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// One page of the last publish.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct PageEntry {
    /// Hash of the stored row; `uses` holds for exactly this row. Both are
    /// empty for the page of an item.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    row: String,
    #[serde(default)]
    uses: Uses,
    /// [`Source::key`].
    key: String,
    /// What its bindings read, and a hash of what they got.
    reads: Reads,
    got: String,
    /// How many pages its list takes. They have entries of their own.
    pages: u32,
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
    /// Hash of each file that is neither a page nor media, and what it looks like.
    #[serde(default)]
    others: HashMap<String, (String, Stamp)>,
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
    let templates = published::template_rows(pool, &site_id).await?;

    let cache_file = req
        .incremental
        .then(|| out_dir::cache_file(&root))
        .transpose()?;
    let (live, cached) = (root.clone(), cache_file.clone());
    let (cache, rows, templates) = super::blocking(move || {
        let cache = Cache::load(cached.as_deref(), &live);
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
    let report = super::blocking(move || {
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
        let build = Build {
            incremental: req.incremental,
            site: &site,
            resolvers: &resolvers,
            sources,
            moved,
            hashes,
            root: &root,
            before: &cache,
            max_bytes: req.max_bytes,
        };
        let (cache, report) = build.run()?;
        if let (Some(cache), Some(path)) = (cache, &cache_file) {
            cache.save(path);
        }
        Ok(PublishReport {
            site_id,
            out: root,
            news: changers.news(),
            gone: gone.into_iter().map(|(path, id, _)| (path, id)).collect(),
            due,
            ..report
        })
    })
    .await?;
    Ok(report)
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

/// The folder the new site is put together in.
pub(super) struct Staging {
    pub dir: PathBuf,
    /// Files already in place: links to the live site.
    pub kept: HashSet<String>,
    pub room: Room,
}

/// What a site may still take, linked files included: the live site has them.
#[derive(Default)]
pub(super) struct Room {
    max: Option<u64>,
    taken: AtomicU64,
}

impl Room {
    pub(super) fn take(&self, bytes: u64) -> Result<(), PublishError> {
        let Some(max) = self.max else {
            return Ok(());
        };
        let before = self.taken.fetch_add(bytes, Ordering::Relaxed);
        match before.saturating_add(bytes) <= max {
            true => Ok(()),
            false => Err(PublishError::TooLarge(max)),
        }
    }
}

struct Build<'a> {
    incremental: bool,
    site: &'a Site,
    resolvers: &'a Resolvers<'a>,
    sources: Vec<Source<'a>>,
    /// Old addresses, and those that this publish takes away.
    moved: super::redirects::Map,
    hashes: Hashes<'a>,
    root: &'a Path,
    before: &'a Cache,
    max_bytes: Option<u64>,
}

/// Where a page of the new site comes from.
struct Placed {
    entry: PageEntry,
    /// The new file, or `None` when the published one was linked.
    written: Option<PathBuf>,
}

/// The entries of one source that a build would reproduce, by page number
/// from 1. `None` for a page that has to be rendered again.
type Known<'a> = Vec<Option<&'a PageEntry>>;

impl<'a> Build<'a> {
    /// Returns the report, and the cache to save when anything was written.
    fn run(&self) -> Result<(Option<Cache>, PublishReport), PublishError> {
        let known = parallel(&self.sources, |source| self.known(source));
        let same_input = known.iter().map(Vec::len).sum::<usize>() == self.before.pages.len()
            && known.iter().all(|k| !k.is_empty())
            && known.iter().flatten().all(Option::is_some);
        if same_input {
            let entries = in_order(&known);
            if let Some(files) = self.already_live(&entries)? {
                return Ok((None, report(entries.len(), 0, false, files)));
            }
        }
        let staging = self.stage(&known)?;
        match self.write(&known, &staging) {
            Ok((cache, rendered, files)) => {
                // A page published again without edits gives the same files. With
                // the same input, the live folder itself was damaged and repaired.
                let changed = same_input || cache.build != self.before.build;
                let report = report(cache.pages.len(), rendered, changed, files);
                Ok((Some(cache), report))
            }
            Err(e) => {
                out_dir::discard(&staging.dir);
                Err(e)
            }
        }
    }

    fn known(&self, source: &Source<'_>) -> Known<'a> {
        let Some(first) = self.before.pages.get(&source.path) else {
            return Vec::new();
        };
        let current = source.what.current();
        let base = self.resolvers.at(&source.path);
        let digest = |entry: &PageEntry| {
            let seen =
                |resolver: &Resolver<'_>| self.hashes.digest(&entry.reads, current, resolver);
            let got = self.site.seen(&source.what, base, false, seen);
            self.site.with_links(got, &entry.reads.links, &source.path)
        };
        let still = |entry: &&PageEntry| entry.key == source.key && entry.got == digest(entry);
        (1..=first.pages.max(1))
            .map(|n| {
                let entry = self.before.pages.get(&page_path(&source.path, n));
                entry.filter(still)
            })
            .collect()
    }

    fn stage(&self, known: &[Known<'_>]) -> Result<Staging, PublishError> {
        let room = Room {
            max: self.max_bytes,
            ..Room::default()
        };
        if !self.incremental {
            return Ok(Staging {
                dir: out_dir::stage(self.root)?,
                kept: HashSet::new(),
                room,
            });
        }
        let entries = known.iter().flatten().flatten();
        let pages = entries.map(|entry| (page_file(&entry.meta.slug), entry.stamp));
        let media = self.site.media.reusable(&self.before.media);
        // Whether they still hold the same is known later. Most of them do.
        let others = self.before.others.iter();
        let others = others.map(|(rel, (_, stamp))| (rel.clone(), *stamp));
        let mut reuse: HashMap<String, Stamp> = pages.chain(media).chain(others).collect();
        let packed: Vec<(String, Stamp)> = reuse
            .keys()
            .flat_map(|rel| precompress::names(rel))
            .filter_map(|rel| self.before.packed.get(&rel).map(|stamp| (rel, *stamp)))
            .collect();
        reuse.extend(packed);
        // Each source gets a page there, or there is no new site.
        let folders = self.sources.iter().map(|source| source.path.as_str());
        let folders = folders.filter(|path| !path.is_empty()).collect();
        let (dir, kept) = out_dir::stage_spare(self.root, &reuse, &folders)?;
        Ok(Staging { dir, kept, room })
    }

    /// The file list of the live site if a build would reproduce it exactly.
    /// `entries` are all of its pages.
    fn already_live(&self, entries: &[&PageEntry]) -> Result<Option<Vec<String>>, PublishError> {
        if self.before.build.is_empty() {
            return Ok(None);
        }
        let same_media = self.site.media.unchanged(self.root, &self.before.media);
        let same_pages = || {
            parallel(entries, |p| {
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
        let same_others = || {
            let others: Vec<_> = self.before.others.iter().collect();
            parallel(&others, |(rel, (_, stamp))| {
                Stamp::of(&self.root.join(rel)) == Some(*stamp)
            })
            .into_iter()
            .all(|same| same)
        };
        if !same_media || !same_pages() || !same_packed() || !same_others() {
            return Ok(None);
        }
        let metas: Vec<PageMeta> = entries.iter().map(|p| p.meta.clone()).collect();
        let others = self.others(&metas)?;
        let pages = entries.iter().map(|p| (page_file(&p.meta.slug), &p.html));
        let (build, files) = build_id(pages, &self.before.media, &others);
        Ok((build == self.before.build).then_some(files))
    }

    fn others(&self, metas: &[PageMeta]) -> Result<Vec<Other>, PublishError> {
        let files = self.site.other_files(metas, self.resolvers, &self.moved)?;
        let files = files.into_iter().map(|(rel, body)| Other::new(rel, body));
        Ok(files.collect())
    }

    fn write(
        &self,
        known: &[Known<'_>],
        staging: &Staging,
    ) -> Result<(Cache, usize, Vec<String>), PublishError> {
        let dir = staging.dir.as_path();
        let place = |source: usize, page: u32| {
            let known = known[source].get(page as usize - 1).copied().flatten();
            self.place(&self.sources[source], page, known, staging)
        };
        // How many pages a list takes is known once its first one is there.
        let first: Vec<usize> = (0..self.sources.len()).collect();
        let first = parallel(&first, |&source| place(source, 1));
        let mut placed: Vec<Placed> = first.into_iter().collect::<Result<_, _>>()?;
        let more = placed.iter().enumerate();
        let more = more.flat_map(|(at, p)| (2..=p.entry.pages).map(move |page| (at, page)));
        let more: Vec<(usize, u32)> = more.collect();
        for page in parallel(&more, |&(source, page)| place(source, page)) {
            placed.push(page?);
        }
        let (media, mut written) = self
            .site
            .media
            .place(self.root, &self.before.media, staging)?;
        let metas: Vec<PageMeta> = placed.iter().map(|p| p.entry.meta.clone()).collect();
        let others = self.others(&metas)?;
        let mut stamps = HashMap::with_capacity(others.len());
        for (other, done) in others
            .iter()
            .zip(parallel(&others, |other| self.place_other(other, staging)))
        {
            let (stamp, new) = done?;
            stamps.insert(other.rel.clone(), (other.hash.clone(), stamp));
            written.extend(new);
        }
        let plain = self.plain(&placed, &media, &others);
        let (packed, new) = precompress::place(&plain, self.root, &self.before.packed, staging)?;
        written.extend(new);
        let used = plain.iter().map(|file| file.rel.as_str());
        let used: HashSet<&str> = used.chain(packed.keys().map(String::as_str)).collect();
        for rel in &staging.kept {
            if !used.contains(rel.as_str()) {
                out_dir::take_out(dir, rel)?;
            }
        }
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
        self.site.texts.check()?;
        out_dir::write_manifest(dir, &build, &listed)?;
        let manifest = dir.join(out_dir::MANIFEST);
        staging.room.take(fs::metadata(&manifest)?.len())?;
        written.push(manifest);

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
                others: stamps,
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
                bytes: p.entry.stamp.len(),
                same: before
                    .pages
                    .get(slug)
                    .is_some_and(|b| b.html == p.entry.html),
            }
        });
        let media = media.iter().map(|(name, copied)| Plain {
            rel: format!("media/{name}"),
            bytes: copied.len(),
            same: before.media.get(name) == Some(copied),
        });
        let others = others.iter().map(|o| Plain {
            rel: o.rel.clone(),
            bytes: o.body.len() as u64,
            same: (before.others.get(&o.rel)).is_some_and(|(hash, _)| *hash == o.hash),
        });
        pages.chain(media).chain(others).collect()
    }

    /// Link the published file if it holds the same, else write it. Returns the
    /// new file, if there is one.
    fn place_other(
        &self,
        other: &Other,
        staging: &Staging,
    ) -> Result<(Stamp, Option<PathBuf>), PublishError> {
        staging.room.take(other.body.len() as u64)?;
        let kept = staging.kept.contains(&other.rel);
        let dest = staging.dir.join(&other.rel);
        if !kept {
            if let Some((folder, _)) = other.rel.rsplit_once('/') {
                out_dir::make_dirs(&staging.dir, folder)?;
            }
        }
        let before = self.before.others.get(&other.rel);
        if let Some((_, stamp)) = before.filter(|(hash, _)| *hash == other.hash) {
            if kept || out_dir::reuse(&self.root.join(&other.rel), *stamp, &dest) {
                return Ok((*stamp, None));
            }
        }
        // Never write through a link to the live file.
        if kept {
            fs::remove_file(&dest)?;
        }
        out_dir::write_new(&dest, &other.body)?;
        Ok((out_dir::stamp_of_new(&dest)?, Some(dest)))
    }

    /// Link the published page if nothing it is made from changed, else render it.
    fn place(
        &self,
        source: &Source<'_>,
        number: u32,
        known: Option<&PageEntry>,
        staging: &Staging,
    ) -> Result<Placed, PublishError> {
        let path = page_path(&source.path, number);
        let rel = page_file(&path);
        let kept = staging.kept.contains(&rel);
        let dest = staging.dir.join(&rel);
        if !path.is_empty() && !kept {
            out_dir::make_dirs(&staging.dir, &path)?;
        }
        if let Some(entry) = known {
            if kept || out_dir::reuse(&self.root.join(&rel), entry.stamp, &dest) {
                staging.room.take(entry.stamp.len())?;
                return Ok(Placed {
                    entry: entry.clone(),
                    written: None,
                });
            }
        }
        let resolver = self.resolvers.at(&source.path);
        let mut filled = self
            .site
            .page(&source.what, &source.path, number, resolver)?;
        self.site.lead(&mut filled, &source.path);
        let html = self.site.html(&filled.page)?;
        staging.room.take(html.len() as u64)?;
        // Something else had this address before, such as a redirect.
        if kept {
            fs::remove_file(&dest)?;
        }
        out_dir::write_new(&dest, html.as_bytes())?;
        let stamp = out_dir::stamp_of_new(&dest)?;
        let (row, uses) = match &source.what {
            What::Page(row) => (row.hash.clone(), row.uses.clone()),
            _ => Default::default(),
        };
        let current = source.what.current();
        let digest = |resolver: &Resolver<'_>| self.hashes.digest(&filled.reads, current, resolver);
        let got = self.site.seen(&source.what, resolver, false, digest);
        let got = self.site.with_links(got, &filled.reads.links, &source.path);
        Ok(Placed {
            entry: PageEntry {
                row,
                uses,
                key: source.key.clone(),
                got,
                reads: filled.reads,
                pages: filled.pages,
                meta: PageMeta::of(&self.site.render, &filled.page),
                html: hash([html.as_bytes()]),
                stamp,
            },
            written: Some(dest),
        })
    }
}

/// First pages in the order of the sources, then the later ones: the order in
/// which a build places them.
fn in_order<'k>(known: &[Known<'k>]) -> Vec<&'k PageEntry> {
    let first = known.iter().filter_map(|k| k.first().copied().flatten());
    let more = known
        .iter()
        .flat_map(|k| k.iter().skip(1).copied().flatten());
    first.chain(more).collect()
}

fn report(pages: usize, rendered: usize, changed: bool, files: Vec<String>) -> PublishReport {
    PublishReport {
        site_id: String::new(),
        out: PathBuf::new(),
        pages,
        rendered,
        changed,
        files,
        news: Vec::new(),
        gone: Vec::new(),
        due: None,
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
