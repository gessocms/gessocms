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
//! feeds, redirects, host rules) is cheap and always rebuilt.
//! The result is byte for byte what a full build would write, because a page
//! is only reused when nothing it is made from differs.

use super::media::{self, Copies};
use super::out_dir::{self, Stamp};
use super::precompress::{self, Packed, Plain};
use super::site::{hash, Ask, Hashes, Row, Site, Source, Uses, What};
use super::{parallel, PublishError, PublishReport, PublishRequest};
use gesso_db::published::{self, PublishedRow};
use gesso_render::{page_path, PageMeta, Reads, Resolver};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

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
        draft: None,
    };
    let site = Site::load(pool, found, &rows, &templates, ask).await?;
    super::blocking(move || {
        let _lock = lock;
        let resolver = Resolver::new(&site.render.collections, &site.render.lang);
        let hashes = Hashes::of_site(&site);
        let build = Build {
            incremental: req.incremental,
            site: &site,
            resolver: &resolver,
            sources: site.sources(&rows, &hashes),
            hashes,
            root: &root,
            before: &cache,
        };
        let (cache, report) = build.run()?;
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
}

struct Build<'a> {
    incremental: bool,
    site: &'a Site,
    resolver: &'a Resolver<'a>,
    sources: Vec<Source<'a>>,
    hashes: Hashes<'a>,
    root: &'a Path,
    before: &'a Cache,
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
        let still = |entry: &&PageEntry| {
            entry.key == source.key
                && entry.got == self.hashes.digest(&entry.reads, current, self.resolver)
        };
        (1..=first.pages.max(1))
            .map(|n| {
                let entry = self.before.pages.get(&page_path(&source.path, n));
                entry.filter(still)
            })
            .collect()
    }

    fn stage(&self, known: &[Known<'_>]) -> Result<Staging, PublishError> {
        if !self.incremental {
            return Ok(Staging {
                dir: out_dir::stage(self.root)?,
                kept: HashSet::new(),
            });
        }
        let entries = known.iter().flatten().flatten();
        let pages = entries.map(|entry| (page_file(&entry.meta.slug), entry.stamp));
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
        if !same_media || !same_pages() || !same_packed() {
            return Ok(None);
        }
        let metas: Vec<PageMeta> = entries.iter().map(|p| p.meta.clone()).collect();
        let others = self.others(&metas)?;
        let pages = entries.iter().map(|p| (page_file(&p.meta.slug), &p.html));
        let (build, files) = build_id(pages, &self.before.media, &others);
        let same = build == self.before.build
            && others
                .iter()
                .all(|o| fs::read(self.root.join(&o.rel)).is_ok_and(|b| b == o.body));
        Ok(same.then_some(files))
    }

    fn others(&self, metas: &[PageMeta]) -> Result<Vec<Other>, PublishError> {
        let files = self.site.other_files(metas, self.resolver)?;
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
                return Ok(Placed {
                    entry: entry.clone(),
                    written: None,
                });
            }
        }
        let filled = self
            .site
            .page(&source.what, &source.path, number, self.resolver)?;
        let html = self.site.html(&filled.page)?;
        out_dir::write_new(&dest, html.as_bytes())?;
        let stamp = Stamp::of(&dest)
            .ok_or_else(|| std::io::Error::other(format!("{rel} disappeared while publishing")))?;
        let (row, uses) = match &source.what {
            What::Page(row) => (row.hash.clone(), row.uses.clone()),
            What::Item(_) => Default::default(),
        };
        let current = source.what.current();
        Ok(Placed {
            entry: PageEntry {
                row,
                uses,
                key: source.key.clone(),
                got: self.hashes.digest(&filled.reads, current, self.resolver),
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
