//! Making a site, and putting it online in an order that visitors do not notice.
//!
//! A new folder is swapped in as a whole. The site that is online is changed file
//! by file, and only where the content of a file differs, because whoever sends
//! the site to another host sends those files. Whoever publishes waits for the
//! first step only:
//!
//! 1. New pages and the files they need, so that nothing links to a page that is
//!    not there. Then the pages whose own content was changed, the home page, the
//!    pages with lists at their newest end, feeds and the sitemap. Then pages that
//!    were taken offline go.
//! 2. All other pages that follow from it, such as every page after a change of
//!    the design. Pages with the old design still find their files and numbered
//!    pages. What only they need goes last.
//!
//! A small publish does all of it in the first step. In the second one, somebody
//! else's change goes first: this build ends after a few pages, and the next one,
//! which has that change too, does the rest.
//!
//! When the program is killed, some files are new and others are not. Each is
//! whole, and the next build finds what is left by comparing the folder with the
//! cache.

use super::build::{Asked, Beside, BuildId, Cache, Other, PageEntry, Whole};
use super::lookup::{Named, Said};
use super::media;
use super::out_dir::{self, Stamp, Survey};
use super::precompress::{self, Plain};
use super::site::{hash, Hashes, Site, Source, Uses, What};
use super::store::name_as;
use super::voices::Resolvers;
use super::{parallel, PublishError, PublishReport};
use crate::site::{Info, INFO};
use gesso_render::{page_path, sitemap_entry, PageMeta, Reads, Resolver};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// More pages than this are made in a second step.
const AT_ONCE: usize = if cfg!(test) { 6 } else { 512 };
/// Pages made between two looks at whether somebody else is waiting.
const PART: usize = if cfg!(test) { 4 } else { 128 };
/// As often as builds stopped for somebody in a row, so often the next one makes twice
/// as many parts before it stops, up to this often. Each has to look at the whole site
/// again, and would do little else.
const LONGER: u32 = 3;
/// Pages with lists that go first. A list in the footer is on every page.
const LISTS_FIRST: usize = 64;

/// How a build that others wait for tells them.
#[derive(Default)]
pub(super) struct Steps {
    /// Nobody touched the folder since this program wrote it.
    pub trusted: bool,
    /// Try a small publish first, although nobody looked at the folder since the
    /// program started. If it comes to nothing, every file is looked at.
    pub early: bool,
    /// Where the build before this one stopped for it.
    pub resume: Option<Left>,
    /// Told when the first step is online and there is a second one.
    pub online: Option<Box<dyn FnOnce(PublishReport) + Send>>,
    /// Whether somebody waits for another change.
    pub newer: Option<Box<dyn Fn() -> bool + Send>>,
}

pub(super) struct Build<'a> {
    pub site: &'a Site,
    pub resolvers: &'a Resolvers<'a>,
    pub sources: Vec<Source<'a>>,
    /// Old addresses, and those that this publish takes away.
    pub moved: super::redirects::Map,
    pub hashes: Hashes<'a>,
    pub root: &'a Path,
    /// Where the cache goes, if there is one.
    pub cache: Option<&'a Path>,
    pub max_bytes: Option<u64>,
    /// The new site replaces the folder as a whole.
    pub swap: bool,
    /// The last change that is in it.
    pub seen: String,
}

/// How a build ended.
pub(super) struct Done {
    pub report: PublishReport,
    /// Only a few pages were looked at, see [`super::short`].
    pub small: bool,
    /// It stopped for a newer request, and the next build goes on from here.
    pub left: Option<Left>,
}

/// What a build knew that stopped for a newer request.
#[derive(Default)]
pub(super) struct Left {
    pub cache: Cache,
    /// What it found in the folder and has not put right yet.
    pub survey: Survey,
    /// See [`Now::over`].
    pub over: HashMap<String, String>,
    /// Builds that stopped one after the other.
    pub stops: u32,
}

/// The folder that new files are written to first. Removed when dropped.
pub(super) struct Staging {
    pub dir: PathBuf,
    pub room: Room,
}

impl Staging {
    pub(super) fn write(&self, rel: &str, bytes: &[u8]) -> Result<Stamp, PublishError> {
        let to = self.dir.join(rel);
        let written = match out_dir::write_new(&to, bytes) {
            Err(PublishError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {
                let folder = rel.rsplit_once('/').map_or("", |(folder, _)| folder);
                out_dir::make_dirs(&self.dir, folder)?;
                out_dir::write_new(&to, bytes)
            }
            written => written,
        };
        written?;
        Ok(out_dir::stamp_of_new(&to)?)
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        if self.dir.exists() {
            out_dir::discard(&self.dir);
        }
    }
}

/// What the new files may still take.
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

/// How far a build has come.
pub(super) struct Now {
    /// What the folder holds.
    pub cache: Cache,
    /// For each source and each of its pages in the folder: a build would make
    /// the same.
    pub known: Vec<Vec<bool>>,
    pub survey: Survey,
    pub staging: Staging,
    /// What the search boxes find the new pages by.
    pub said: Said,
    pub rendered: usize,
    /// A file changed.
    pub touched: bool,
    /// New files that took the place of others, by their names in small letters.
    pub over: HashMap<String, String>,
    /// Files that are online and get their compressed copies with the next ones.
    pub bare: Vec<String>,
    /// See [`Left::stops`].
    pub stops: u32,
}

/// When new files get their compressed copies.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Copies {
    /// They go online together.
    Now,
    /// With the next files, as somebody waits for these. Until then visitors get
    /// them as they are.
    Next,
}

/// A file in the staging folder.
pub(super) struct Fresh {
    pub rel: String,
    pub bytes: u64,
    /// The site has nothing with this name yet.
    pub new: bool,
}

/// Work for the second step.
enum Later {
    /// The first page of a source, which says how many there are, and the others.
    All(usize),
    One(usize, u32),
}

impl Build<'_> {
    /// `left` is from the build before this one, or only the cache of the folder.
    pub(super) fn run(&self, left: Left, steps: Steps) -> Result<Done, PublishError> {
        let Left {
            mut cache,
            survey: found,
            over,
            stops,
        } = left;
        let survey = match self.swap || steps.trusted {
            true => found,
            false => out_dir::survey(self.root, &cache.files())?,
        };
        let known = parallel(&self.sources, |source| self.known(source, &cache, &survey));
        let dirty: usize = known.iter().map(|k| missing(k)).sum();
        let calm = dirty == 0
            && survey.bad.is_empty()
            && survey.strays.is_empty()
            && known.iter().map(Vec::len).sum::<usize>() == cache.pages.len()
            && !self.swap
            && !out_dir::is_unfinished(self.root);
        if calm && self.site.media.same(&cache.media) {
            let others = self.others(&cache)?;
            if let Some(lookup) = self.lookup_as_it_is(&cache) {
                let (build, files) = self.build_id(&cache, &others, &lookup);
                if build == cache.build {
                    if let Some(path) = self.cache {
                        self.note_outside(&mut cache, &others);
                        cache.note(path);
                    }
                    let report = report(cache.pages.len(), 0, false, files);
                    return Ok(Done {
                        report,
                        small: false,
                        left: None,
                    });
                }
            }
        }
        let staging = Staging {
            dir: out_dir::stage(self.root)?,
            room: Room {
                max: self.max_bytes,
                ..Room::default()
            },
        };
        self.make(
            Now {
                cache,
                known,
                survey,
                staging,
                said: Said::new(self.root),
                rendered: 0,
                touched: false,
                over,
                bare: Vec::new(),
                stops,
            },
            dirty,
            steps,
        )
    }

    /// Which pages of a source a build would make again exactly as they are.
    /// Empty when it has none in the folder.
    fn known(&self, source: &Source<'_>, before: &Cache, survey: &Survey) -> Vec<bool> {
        let Some(first) = before.pages.get(&source.path) else {
            return Vec::new();
        };
        (1..=first.pages.max(1))
            .map(|n| {
                let entry = before.pages.get(&page_path(&source.path, n));
                entry.is_some_and(|entry| self.still(source, entry, survey))
            })
            .collect()
    }

    /// Whether a build would make this page of a source again as it is.
    pub(super) fn still(&self, source: &Source<'_>, entry: &PageEntry, survey: &Survey) -> bool {
        let current = source.what.current();
        let base = self.resolvers.at(&source.path);
        let seen = |resolver: &Resolver<'_>| self.hashes.digest(&entry.reads, current, resolver);
        entry.key == source.key
            && (entry.alone || !self.site.is_alone())
            && (survey.bad.is_empty() || !survey.bad.contains(&page_file(&entry.meta.slug)))
            && entry.got == {
                let got = self.site.seen(&source.what, base, false, seen);
                self.site.with_links(got, &entry.reads.links, &source.path)
            }
    }

    fn make(&self, mut now: Now, dirty: usize, steps: Steps) -> Result<Done, PublishError> {
        let now = &mut now;
        // The size of a site is known only when all of it is there.
        let small = self.swap || self.max_bytes.is_some() || dirty <= AT_ONCE;
        let changed = 0..self.sources.len();
        let changed = changed.filter(|at| !now.known[*at].first().is_some_and(|same| *same));
        let mut lists = 0;
        let (first, wait): (Vec<usize>, Vec<usize>) =
            changed.partition(|at| small || self.is_first(*at, &now.cache, &mut lists));
        let first: Vec<(usize, u32)> = first.into_iter().map(|at| (at, 1)).collect();
        let mut fresh = self.render(now, &first)?;

        let waits: HashSet<usize> = wait.iter().copied().collect();
        let (mut more, mut later) = (Vec::new(), Vec::new());
        for at in 0..self.sources.len() {
            if waits.contains(&at) {
                continue;
            }
            for (page, first) in self.rest(now, at) {
                match small || first {
                    true => more.push((at, page)),
                    false => later.push(Later::One(at, page)),
                }
            }
        }
        later.extend(wait.into_iter().map(Later::All));
        fresh.extend(self.render(now, &more)?);

        let there = |name: &str| !self.swap && !now.survey.bad.contains(&format!("media/{name}"));
        let (media, new) = self
            .site
            .media
            .place(&now.cache.media, there, &now.staging)?;
        let new = new.into_iter().map(|name| Fresh {
            bytes: media[&name].len(),
            rel: format!("media/{name}"),
            new: true,
        });
        let mut files: Vec<Fresh> = new.collect();
        // The old ones are needed until the last page is new.
        now.cache.media.extend(media.clone());

        let others = self.others(&now.cache)?;
        let both = self.for_both(&others)?;
        let to_write = others.iter().map(|other| match &both {
            Some(both) if both.rel == other.rel => both,
            _ => other,
        });
        files.extend(self.write_others(now, to_write)?);
        // Whoever gets a page needs the policy that fits it.
        files.sort_by_key(|file| file.rel != INFO);
        files.extend(fresh);
        self.apply(now, files, Copies::Now)?;

        if later.is_empty() {
            return self.finish(now, &media, &others);
        }
        drop(others);
        self.take_offline(now)?;
        if let Some(online) = steps.online {
            let pages = now.cache.pages.len();
            online(report(pages, now.rendered, true, Vec::new()));
        }
        // One part at least, or a large change would never end while people publish
        // all the time.
        let least = 1 << now.stops.min(LONGER);
        for (nth, part) in later.chunks(PART).enumerate() {
            if nth >= least && steps.newer.as_ref().is_some_and(|newer| newer()) {
                let cache = std::mem::take(&mut now.cache);
                let report = report(cache.pages.len(), now.rendered, true, Vec::new());
                return Ok(Done {
                    report,
                    small: false,
                    left: Some(Left {
                        cache,
                        survey: std::mem::take(&mut now.survey),
                        over: std::mem::take(&mut now.over),
                        stops: now.stops + 1,
                    }),
                });
            }
            let first = part.iter().filter_map(|work| match work {
                Later::All(at) => Some((*at, 1)),
                Later::One(..) => None,
            });
            let first: Vec<(usize, u32)> = first.collect();
            let mut fresh = self.render(now, &first)?;
            let mut more = Vec::new();
            for work in part {
                match work {
                    Later::All(at) => {
                        more.extend(self.rest(now, *at).into_iter().map(|(page, _)| (*at, page)));
                    }
                    Later::One(at, page) => more.push((*at, *page)),
                }
            }
            fresh.extend(self.render(now, &more)?);
            self.apply(now, fresh, Copies::Now)?;
        }
        let others = self.others(&now.cache)?;
        self.finish(now, &media, &others)
    }

    /// Whether visitors look for a change on the first page of this source, or
    /// others will lead them there.
    fn is_first(&self, at: usize, before: &Cache, lists: &mut usize) -> bool {
        let source = &self.sources[at];
        let Some(entry) = before.pages.get(&source.path) else {
            return true;
        };
        if source.path.is_empty() || (!entry.row.is_empty() && entry.row != self.own(source)) {
            return true;
        }
        if !matches!(source.what, What::Page(_)) || entry.reads.lists.is_empty() {
            return false;
        }
        *lists += 1;
        *lists <= LISTS_FIRST
    }

    /// Changes with what is stored for this source alone.
    fn own(&self, source: &Source<'_>) -> String {
        match &source.what {
            What::Page(row) => row.hash.clone(),
            What::Item(subject) => {
                let own = self.hashes.of(&subject.item.id);
                own[..8].iter().map(|b| format!("{b:02x}")).collect()
            }
            What::There(..) | What::Own(..) => String::new(),
        }
    }

    /// The pages after the first of a source that have to be made, and whether
    /// they go first: those that are new, and the two next to the first, where a
    /// new entry pushes the others.
    pub(super) fn rest(&self, now: &Now, at: usize) -> Vec<(u32, bool)> {
        let path = &self.sources[at].path;
        let last = now.cache.pages.get(path).map_or(1, |first| first.pages);
        let known = &now.known[at];
        let made = (2..=last).filter(|n| !known.get(*n as usize - 1).is_some_and(|same| *same));
        made.map(|n| {
            let new = !now.cache.pages.contains_key(&page_path(path, n));
            (n, new || n + 2 > last)
        })
        .collect()
    }

    /// Make pages, and write those that differ from what the folder has.
    pub(super) fn render(
        &self,
        now: &mut Now,
        pages: &[(usize, u32)],
    ) -> Result<Vec<Fresh>, PublishError> {
        let made = parallel(pages, |(at, page)| self.page(now, *at, *page));
        let mut fresh = Vec::new();
        now.rendered += pages.len();
        for page in made {
            let (entry, file) = page?;
            now.cache.pages.insert(entry.meta.slug.clone(), entry);
            fresh.extend(file);
        }
        Ok(fresh)
    }

    fn page(
        &self,
        now: &Now,
        at: usize,
        number: u32,
    ) -> Result<(PageEntry, Option<Fresh>), PublishError> {
        let source = &self.sources[at];
        let path = page_path(&source.path, number);
        let rel = page_file(&path);
        let resolver = self.resolvers.at(&source.path);
        let mut filled = self
            .site
            .page(&source.what, &source.path, number, resolver)?;
        self.site.lead(&mut filled, &source.path);
        let html = self.site.html(&filled.page)?;
        let hash = hash([html.as_bytes()]);
        let before = now.cache.pages.get(&path);
        let same = before.filter(|b| b.html == hash && !now.survey.bad.contains(&rel));
        let (stamp, file) = match same {
            Some(same) => (same.stamp, None),
            None => {
                now.staging.room.take(html.len() as u64)?;
                let stamp = now.staging.write(&rel, html.as_bytes())?;
                let bytes = html.len() as u64;
                let new = before.is_none();
                (stamp, Some(Fresh { rel, bytes, new }))
            }
        };
        let uses = match &source.what {
            What::Page(row) => row.uses.clone(),
            _ => Default::default(),
        };
        let current = source.what.current();
        let digest = |resolver: &Resolver<'_>| self.hashes.digest(&filled.reads, current, resolver);
        let got = self.site.seen(&source.what, resolver, false, digest);
        let got = self.site.with_links(got, &filled.reads.links, &source.path);
        let (meta, words) = PageMeta::with_words(&self.site.render, &filled.page);
        if let Some(words) = words {
            now.said.keep(&path, words)?;
        }
        let beside = self.beside(source, number, &filled.reads, &meta);
        let entry = PageEntry {
            row: self.own(source),
            uses,
            key: source.key.clone(),
            got,
            reads: filled.reads,
            pages: filled.pages,
            meta,
            html: hash,
            stamp,
            alone: self.site.is_alone(),
            beside: Some(Box::new(beside)),
        };
        Ok((entry, file))
    }

    /// By what the next publish finds this page.
    fn beside(&self, source: &Source<'_>, nr: u32, reads: &Reads, meta: &PageMeta) -> Beside {
        let current = source.what.current();
        let resolver = self.resolvers.at(&source.path);
        let voice = self.site.voices.at(&source.path);
        let folder = voice.map_or("", |voice| &voice.folder);
        let mut shows: BTreeSet<&str> = reads.items.iter().map(String::as_str).collect();
        let names = reads.names.iter().flat_map(|id| {
            let both = [Some(id.as_str()), resolver.twin(id)];
            both.into_iter().flatten()
        });
        let names = names.map(|id| name_as(id, self.hashes.name_of(id)));
        let names: BTreeSet<String> = names.collect();
        let mut asks = Vec::with_capacity(reads.lists.len());
        for list in &reads.lists {
            let seen = resolver.shown(list, current);
            shows.extend(seen.items.iter().map(|item| item.id.as_str()));
            let around = current.map(|c| (c.collection, &*c.item.id));
            asks.push(Asked::of(folder, list, around, &seen));
        }
        let mut title = None;
        let (owner, place) = match &source.what {
            What::Page(row) => {
                title = Some(row.row.title.clone());
                (&row.row.id, "")
            }
            What::Item(own) | What::There(own, _) | What::Own(own, _) => {
                (&own.item.id, &*own.shape.collection.id)
            }
        };
        Beside {
            first: source.path.clone(),
            nr,
            owner: owner.clone(),
            title,
            place: place.to_owned(),
            map: sitemap_entry(&self.site.render.base_url, meta),
            shows: (shows.into_iter().map(str::to_owned).chain(names)).collect(),
            asks,
        }
    }

    /// The pages of `cache` in the order of the sources, first pages first.
    pub(super) fn in_order<'k>(&'k self, cache: &'k Cache) -> impl Iterator<Item = &'k PageEntry> {
        let first = self.sources.iter();
        let first = first.filter_map(|source| cache.pages.get(&source.path));
        let more = self.sources.iter().flat_map(|source| {
            let last = cache.pages.get(&source.path).map_or(1, |first| first.pages);
            (2..=last).filter_map(|n| cache.pages.get(&page_path(&source.path, n)))
        });
        first.chain(more)
    }

    fn others(&self, cache: &Cache) -> Result<Vec<Other>, PublishError> {
        let metas: Vec<PageMeta> = self.in_order(cache).map(|p| p.meta.clone()).collect();
        self.site.other_files(&metas, self.resolvers, &self.moved)
    }

    /// What to remember of the site as a whole.
    fn whole(&self, cache: &Cache, others: &[Other]) -> Whole {
        let named = others.iter().filter(|other| other.named);
        let mut named: Vec<String> = named.map(|other| other.rel.clone()).collect();
        named.sort_unstable();
        Whole {
            seen: self.seen.clone(),
            outside: self.site.outside(),
            downloads: self.site.media.download_rules(),
            named,
            missing: self.site.media.absent.iter().cloned().collect(),
            moved: hash_pairs(
                self.site
                    .redirects
                    .iter()
                    .map(|(from, to)| (from.text(), to)),
            ),
            brings: hash_pairs(self.site.brings_in_order()),
            ties: hash_ties(&self.site.voices.ties()),
            pages: cache.pages.len(),
            uses: Uses {
                images: Vec::new(),
                ..self.site.uses.clone()
            },
            plain: self.site.is_alone() && self.site.is_plain(),
        }
    }

    /// What `cache` has besides pages and files, as this site has it.
    fn note_outside(&self, cache: &mut Cache, others: &[Other]) {
        cache.whole = self.whole(cache, others);
        cache.brings.clone_from(&self.site.brings);
        let moved = self.site.redirects.iter();
        cache.moved = moved.map(|(from, to)| (from.text(), to.clone())).collect();
        cache.ties = self.site.voices.ties().into_iter().collect();
    }

    /// The note for the server that fits the pages of now and of before.
    pub(super) fn for_both(&self, others: &[Other]) -> Result<Option<Other>, PublishError> {
        if self.swap {
            return Ok(None);
        }
        let Some(new) = others.iter().find(|other| other.rel == INFO) else {
            return Ok(None);
        };
        let old = match fs::read(self.root.join(INFO)) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            old => old?,
        };
        let both = Info::for_both(&old, &new.body);
        Ok(both.map(|body| Other::new(INFO.to_owned(), body)))
    }

    pub(super) fn write_others<'o>(
        &self,
        now: &mut Now,
        others: impl Iterator<Item = &'o Other>,
    ) -> Result<Vec<Fresh>, PublishError> {
        let changed: Vec<(&Other, bool)> = others
            .filter_map(|other| {
                let before = now.cache.others.get(&other.rel);
                let same = before.is_some_and(|(hash, _)| *hash == other.hash)
                    && !now.survey.bad.contains(&other.rel);
                (!same).then_some((other, before.is_none()))
            })
            .collect();
        let written = parallel(&changed, |(other, _)| {
            now.staging.room.take(other.body.len() as u64)?;
            now.staging.write(&other.rel, &other.body)
        });
        let mut fresh = Vec::with_capacity(changed.len());
        for ((other, new), stamp) in changed.into_iter().zip(written) {
            let value = (other.hash.clone(), stamp?);
            now.cache.others.insert(other.rel.clone(), value);
            fresh.push(Fresh {
                rel: other.rel.clone(),
                bytes: other.body.len() as u64,
                new,
            });
        }
        Ok(fresh)
    }

    /// Give new files their compressed copies and put all in place.
    pub(super) fn apply(
        &self,
        now: &mut Now,
        files: Vec<Fresh>,
        copies: Copies,
    ) -> Result<(), PublishError> {
        let written: HashSet<&str> = files.iter().map(|file| file.rel.as_str()).collect();
        let mut plain: Vec<Plain> = files
            .iter()
            .map(|file| Plain {
                rel: file.rel.clone(),
                bytes: file.bytes,
                from: now.staging.dir.clone(),
            })
            .collect();
        // Copies that somebody damaged, of files that are as they were.
        let packed = &mut now.cache.packed;
        let bad: Vec<String> = now.survey.bad.iter().cloned().collect();
        let bad = bad.iter().filter(|rel| packed.contains_key(*rel));
        let bad: HashSet<&str> = bad
            .filter_map(|rel| Some(rel.rsplit_once('.')?.0))
            .collect();
        let bare = std::mem::take(&mut now.bare);
        let bad = bad.into_iter().chain(bare.iter().map(String::as_str));
        let bad = bad.filter(|rel| !written.contains(rel));
        let bad: BTreeSet<String> = bad.map(str::to_owned).collect();
        for rel in &bad {
            // Of a file that is not published any more there is nothing.
            if let Ok(there) = fs::symlink_metadata(self.root.join(rel)) {
                plain.push(Plain {
                    rel: rel.clone(),
                    bytes: there.len(),
                    from: self.root.to_owned(),
                });
            }
        }
        for rel in plain.iter().flat_map(|file| precompress::names(&file.rel)) {
            packed.remove(&rel);
            now.survey.bad.remove(&rel);
        }
        let new = match copies {
            Copies::Now => precompress::place(&plain, &now.staging)?,
            Copies::Next => {
                now.bare.extend(plain.iter().map(|file| file.rel.clone()));
                Default::default()
            }
        };
        self.site.texts.check()?;
        if let Some(max) = self.max_bytes.filter(|_| !self.swap) {
            let mut wanted = self.wanted(&now.cache);
            wanted.extend(now.cache.packed.keys().cloned());
            let mut there = now.cache.files();
            there.retain(|rel, _| wanted.contains(rel));
            let all = there.values().chain(new.values());
            let taken = all.map(|stamp| stamp.len()).sum::<u64>()
                + fs::metadata(self.root.join(out_dir::MANIFEST))?.len();
            if taken > max {
                return Err(PublishError::TooLarge(max));
            }
        }
        for file in &files {
            now.survey.bad.remove(&file.rel);
        }
        if plain.is_empty() {
            return Ok(());
        }
        now.touched = true;
        if !self.swap {
            let paths = files.iter().map(|file| &file.rel).chain(new.keys());
            let mut paths: Vec<PathBuf> = paths.map(|rel| now.staging.dir.join(rel)).collect();
            // The mark has to last as long as the first file that is put in place.
            out_dir::begin(self.root)?;
            paths.extend(self.root.parent().filter(|_| cfg!(unix)).map(Into::into));
            out_dir::sync(&now.staging.dir, &paths)?;
            for file in files.iter().filter(|file| file.new) {
                if out_dir::respell(self.root, &file.rel)? {
                    let copies = precompress::names(&file.rel);
                    for rel in copies.chain([file.rel.clone()]) {
                        if rel != file.rel {
                            out_dir::take_out(self.root, &rel)?;
                        }
                        now.over.insert(rel.to_lowercase(), rel);
                    }
                }
            }
            let (info, files): (Vec<&Fresh>, _) = files.iter().partition(|file| file.rel == INFO);
            let (first, then): (Vec<&Fresh>, Vec<_>) = files.into_iter().partition(|file| file.new);
            for files in [info, first, then] {
                for done in parallel(&files, |file| {
                    let copies = precompress::names(&file.rel);
                    out_dir::put(&now.staging.dir, self.root, &file.rel, copies)
                }) {
                    done?;
                }
            }
            for rel in &bad {
                out_dir::put_copies(&now.staging.dir, self.root, precompress::names(rel))?;
            }
        }
        now.cache.packed.extend(new);
        Ok(())
    }

    /// The addresses that the pages in the folder have on the new site. While
    /// some are missing, `old` keeps the numbered ones that others may lead to.
    fn addresses(&self, cache: &Cache, old: Option<&[Vec<bool>]>) -> HashSet<String> {
        let mut all = HashSet::with_capacity(cache.pages.len());
        for (at, source) in self.sources.iter().enumerate() {
            let last = cache.pages.get(&source.path).map_or(1, |first| first.pages);
            let old = old.map_or(0, |known| known[at].len());
            let last = last.max(u32::try_from(old).unwrap_or(u32::MAX));
            all.extend((1..=last).map(|n| page_path(&source.path, n)));
        }
        all
    }

    /// Every file that belongs to `cache` but for the compressed copies.
    fn wanted(&self, cache: &Cache) -> HashSet<String> {
        let mut all: HashSet<String> = self.addresses(cache, None);
        all.retain(|path| cache.pages.contains_key(path));
        let mut all: HashSet<String> = all.iter().map(|path| page_file(path)).collect();
        all.extend(cache.media.keys().map(|name| format!("media/{name}")));
        all.extend(cache.others.keys().cloned());
        all
    }

    /// Remove the pages that nothing on the new site has.
    fn take_offline(&self, now: &mut Now) -> Result<(), PublishError> {
        let live = self.addresses(&now.cache, Some(&now.known));
        let gone = drop_pages(&mut now.cache, &live);
        self.remove(now, gone)
    }

    /// Whether the disk has a new file where it is asked for this old one, whose
    /// name differs in capitals only.
    fn is_new_one(&self, over: &HashMap<String, String>, old: &str) -> bool {
        over.get(&old.to_lowercase())
            .is_some_and(|new| new != old && out_dir::is_one_file(self.root, new, old))
    }

    /// Remove files, unless something else has the name now.
    pub(super) fn remove(&self, now: &mut Now, files: Vec<String>) -> Result<(), PublishError> {
        let others = &now.cache.others;
        let files: Vec<String> = files
            .into_iter()
            .filter(|rel| !others.contains_key(rel))
            .collect();
        if files.is_empty() || self.swap {
            return Ok(());
        }
        now.touched = true;
        out_dir::begin(self.root)?;
        let mut all = Vec::with_capacity(files.len());
        for rel in files {
            all.extend(
                precompress::names(&rel).filter(|rel| now.cache.packed.remove(rel).is_some()),
            );
            all.push(rel);
        }
        all.retain(|rel| !self.is_new_one(&now.over, rel));
        for done in parallel(&all, |rel| out_dir::take_out(self.root, rel)) {
            done?;
        }
        Ok(())
    }

    /// Every page is there. Bring the rest in line, and say what the site is.
    fn finish(
        &self,
        now: &mut Now,
        media: &media::Copies,
        others: &[Other],
    ) -> Result<Done, PublishError> {
        let mut files = self.write_others(now, others.iter())?;
        let (fresh, lookup) = self.write_lookup(now)?;
        files.extend(fresh);
        // A list goes after the files that it names.
        files.sort_by_key(|file| file.rel.ends_with(gesso_render::LOOKUP_FILE));
        self.apply(now, files, Copies::Now)?;
        let live = self.addresses(&now.cache, None);
        let mut gone = drop_pages(&mut now.cache, &live);
        let old = std::mem::replace(&mut now.cache.media, media.clone());
        let old = old.into_keys().filter(|name| !media.contains_key(name));
        gone.extend(old.map(|name| format!("media/{name}")));
        let kept = others.iter().map(|other| other.rel.as_str());
        let kept = kept.chain(lookup.iter().map(|(rel, _)| rel.as_str()));
        let kept: HashSet<&str> = kept.collect();
        now.cache.others.retain(|rel, _| {
            let keep = kept.contains(rel);
            let page = rel.strip_suffix("index.html");
            let page = page.map(|path| path.trim_end_matches('/'));
            if !keep && !page.is_some_and(|path| live.contains(path)) {
                gone.push(rel.to_owned());
            }
            keep
        });
        self.remove(now, gone)?;
        if !now.survey.strays.is_empty() {
            let mut wanted = self.wanted(&now.cache);
            wanted.extend(now.cache.packed.keys().cloned());
            for rel in now
                .survey
                .strays
                .iter()
                .filter(|rel| !wanted.contains(*rel) && !self.is_new_one(&now.over, rel))
            {
                out_dir::take_out(self.root, rel)?;
            }
        }

        let (build, files) = self.build_id(&now.cache, others, &lookup);
        // After a power cut the folder can say another one than the cache.
        let is_said = |build: &String| out_dir::live_build(self.root).as_ref() == Some(build);
        let changed = now.touched || build != now.cache.build || !is_said(&build);
        if changed {
            out_dir::write_manifest(&now.staging.dir, &build)?;
            let staged = now.staging.dir.join(out_dir::MANIFEST);
            now.staging.room.take(fs::metadata(&staged)?.len())?;
            if self.swap {
                let listed = files.iter().chain(now.cache.packed.keys());
                let listed = listed.map(|rel| now.staging.dir.join(rel));
                let written: Vec<PathBuf> = listed.chain([staged]).collect();
                out_dir::sync(&now.staging.dir, &written)?;
                out_dir::commit(self.root, &now.staging.dir)?;
            } else {
                self.put_manifest(now, &staged)?;
            }
        }
        now.cache.build = build;
        if let Some(path) = self.cache {
            self.note_outside(&mut now.cache, others);
            now.cache.save(path);
        }
        out_dir::end(self.root)?;
        Ok(Done {
            report: report(now.cache.pages.len(), now.rendered, changed, files),
            small: false,
            left: None,
        })
    }

    /// The folder is the site that this says.
    pub(super) fn put_manifest(&self, now: &Now, staged: &PathBuf) -> Result<(), PublishError> {
        out_dir::sync(&now.staging.dir, std::slice::from_ref(staged))?;
        Ok(fs::rename(staged, self.root.join(out_dir::MANIFEST))?)
    }

    /// Hash of every path and its content, and the sorted file list without the
    /// files only Gesso reads.
    fn build_id(&self, cache: &Cache, others: &[Other], lookup: &[Named]) -> (String, Vec<String>) {
        let pages = self.in_order(cache);
        let pages = pages.map(|p| (page_file(&p.meta.slug), p.html.as_str().into()));
        let mut all: Vec<(String, std::borrow::Cow<'_, str>)> = pages.collect();
        all.extend(media::listing(&cache.media).map(|(rel, len)| (rel, len.to_string().into())));
        let others = others.iter();
        all.extend(others.map(|o| (o.rel.clone(), o.hash.as_str().into())));
        all.extend(
            lookup
                .iter()
                .map(|(rel, hash)| (rel.clone(), hash.as_str().into())),
        );
        all.sort_unstable();
        // The words of two languages can be the same file.
        all.dedup();
        let mut id = BuildId::default();
        for (rel, content) in &all {
            id.add(rel, content);
        }
        let id = id.text();
        let files = all.into_iter().map(|(rel, _)| rel);
        (id, files.filter(|rel| !rel.starts_with('.')).collect())
    }
}

/// How many pages of a source have to be made, as far as that is known.
fn missing(known: &[bool]) -> usize {
    match known {
        [] => 1,
        known => known.iter().filter(|same| !**same).count(),
    }
}

/// Forget the pages that are not `live`, and return their files.
fn drop_pages(cache: &mut Cache, live: &HashSet<String>) -> Vec<String> {
    let mut gone = Vec::new();
    cache.pages.retain(|path, _| {
        let keep = live.contains(path);
        if !keep {
            gone.push(page_file(path));
        }
        keep
    });
    gone
}

pub(super) fn hash_pairs<'a>(pairs: impl Iterator<Item = (String, &'a String)>) -> String {
    let mut own = blake3::Hasher::new();
    for (one, other) in pairs {
        for text in [&one, other] {
            own.update(&(text.len() as u64).to_le_bytes());
            own.update(text.as_bytes());
        }
    }
    own.finalize().to_hex().to_string()
}

/// [`Whole::ties`].
pub(super) fn hash_ties(ties: &BTreeMap<String, String>) -> String {
    match ties.is_empty() {
        true => String::new(),
        false => hash_pairs(ties.iter().map(|(group, said)| (group.clone(), said))),
    }
}

pub(super) fn report(
    pages: usize,
    rendered: usize,
    changed: bool,
    files: Vec<String>,
) -> PublishReport {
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

/// Whether the folder holds exactly what the last publish wrote there. True when
/// a publish has begun since, which looks for itself.
pub(super) async fn intact(root: &Path, cache: &Path) -> Result<bool, PublishError> {
    let before = Cache::load(Some(cache), root).await;
    if before.build.is_empty() {
        return Ok(true);
    }
    let root = root.to_path_buf();
    super::blocking(move || {
        let survey = out_dir::survey(&root, &before.files())?;
        let same = survey.bad.is_empty() && survey.strays.is_empty();
        Ok(same
            || out_dir::live_build(&root).as_ref() != Some(&before.build)
            || out_dir::is_unfinished(&root))
    })
    .await
}
