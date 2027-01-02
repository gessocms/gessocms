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
//!
//! Most publishes do not come this far: [`super::short`] makes a few changes
//! without a look at the rest, and leaves to this module what it is not sure of.

use super::lookup::Rooms;
use super::media::{Copies, Downloads};
use super::out_dir::{self, Stamp};
use super::short::{Short, Tried, Way};
use super::site::{hash, Ask, Hashes, Instead, Row, Site, Uses};
use super::steps::{page_file, Build, Done, Left, Steps};
use super::store::{Store, Table};
use super::{parallel, PublishError, PublishReport, PublishRequest};
use gesso_core::content::address::Source as Address;
use gesso_core::content::binding::CURRENT;
use gesso_db::live_log::Seen;
use gesso_db::published::{self, PublishedRow};
use gesso_render::{ListRead, PageMeta, Reads, Seen as Listed};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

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
    /// What the store has beside it is all of it: when it was made, the site was
    /// one without locations, whose pages see the items in their own way.
    #[serde(default)]
    pub alone: bool,
    /// By what a small publish finds it. Only of a page that this build made.
    #[serde(skip)]
    pub beside: Option<Box<Beside>>,
}

/// What [`Store`] keeps beside a page.
#[derive(Debug, Clone)]
pub(super) struct Beside {
    /// Path of its first page, and which one it is.
    pub first: String,
    pub nr: u32,
    /// Id of the page or item.
    pub owner: String,
    /// The title of a page.
    pub title: Option<String>,
    /// Id of the collection. Empty for a page.
    pub place: String,
    /// What the sitemap says of it.
    pub map: Option<String>,
    /// Ids of all items that are on it. Of those that it only names it is
    /// [`super::store::name_as`].
    pub shows: Vec<String>,
    pub asks: Vec<Asked>,
}

/// A list on a page, and which items it had. What is in them counts by
/// [`Beside::shows`].
#[derive(Debug, Clone)]
pub(super) struct Asked {
    pub id: i64,
    pub collection: String,
    /// Of the language of the page: a list shows other items in each. Empty for the
    /// main one.
    pub folder: String,
    /// The same list on other pages, and around other items.
    pub family: i64,
    pub page: u32,
    /// Id of the item around it, when that decides what it has.
    pub current: Option<String>,
    /// The [`ListRead`] of the family, for its first page.
    pub read: String,
    pub got: String,
}

impl Asked {
    /// `around` is the slug of its collection and the id of the item around the
    /// list.
    pub(super) fn of(
        folder: &str,
        read: &ListRead,
        around: Option<(&str, &str)>,
        seen: &Listed<'_>,
    ) -> Self {
        let first = ListRead {
            page: 1,
            ..read.clone()
        };
        // Plain data, which can always be written.
        let text = serde_json::to_string(&first).unwrap_or_default();
        // Next to an item of another collection it is where the list starts.
        let compares = read
            .list
            .filter
            .iter()
            .any(|f| f.value.as_str() == Some(CURRENT));
        let (slug, id) = around.unzip();
        let current = id.filter(|_| compares || (read.list.near && slug == Some(&read.collection)));
        let family = [text.as_bytes(), folder.as_bytes()];
        let family = number(family.into_iter().filter(|part| !part.is_empty()));
        let own = Self::id(family, read.page, current);
        let got = Self::got(seen.about, seen.items.iter().map(|item| &*item.id));
        Self {
            id: own,
            collection: read.collection.clone(),
            folder: folder.to_owned(),
            family,
            page: read.page,
            current: current.map(str::to_owned),
            read: text,
            got,
        }
    }

    /// What tells two answers apart: [`gesso_render::Seen::about`] and the items.
    pub(super) fn got<'i>(about: [usize; 2], ids: impl Iterator<Item = &'i str>) -> String {
        let about = about.map(|n| (n as u64).to_le_bytes());
        hash((about.iter().map(|n| &n[..])).chain(ids.map(|id| id.as_bytes())))
    }

    pub(super) fn id(family: i64, page: u32, current: Option<&str>) -> i64 {
        let own = [&family.to_le_bytes()[..], &page.to_le_bytes()];
        number(own.into_iter().chain(current.map(str::as_bytes)))
    }
}

/// A hash that SQLite takes as a key, never negative.
fn number<'a>(parts: impl IntoIterator<Item = &'a [u8]>) -> i64 {
    let text = hash(parts);
    let own = text
        .get(..15)
        .and_then(|own| i64::from_str_radix(own, 16).ok());
    own.unwrap_or_default()
}

/// What is remembered of a whole site besides its pages and files. A small
/// publish ([`super::short`]) stands on it: as long as `outside` is the same,
/// only the pages that show a changed item can be different.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct Whole {
    /// The last change that is in it, see `gesso_db::live_log`.
    pub seen: String,
    /// [`Site::outside`].
    pub outside: String,
    /// The versions before kept something else, and then nothing is known here.
    #[serde(default)]
    pub documents: Downloads,
    /// The files besides pages and media that every publish makes again.
    pub named: Vec<String>,
    /// Files that items ask for and the library does not have.
    pub missing: Vec<String>,
    /// Hashes of [`Cache::moved`] and [`Cache::brings`].
    pub moved: String,
    pub brings: String,
    /// The same of [`Cache::ties`]. Empty when there are none.
    #[serde(default)]
    pub ties: String,
    pub pages: usize,
    /// What all pages use together, but the files.
    #[serde(default)]
    pub uses: Uses,
    /// A small publish can say what every file of this site is.
    pub plain: bool,
}

/// Remembered from the last publish, in a [`Store`]. Only trusted while the live
/// site still carries the same build id, or a publish was cut off, after which
/// every file is looked at. So a lost or stale one costs a full build and nothing
/// else.
#[derive(Default)]
pub(super) struct Cache {
    pub build: String,
    pub pages: Table<PageEntry>,
    pub media: Copies,
    /// Hash of each file that is neither a page nor media, and what it looks like.
    pub others: Table<(String, Stamp)>,
    /// Compressed copies.
    pub packed: Table<Stamp>,
    /// Of the search boxes. Their files are among the others.
    pub lookup: Rooms,
    pub whole: Whole,
    /// Files of the library that items ask for, by the id of the item.
    pub brings: HashMap<String, Vec<String>>,
    /// Old addresses, and where they lead.
    pub moved: Vec<(String, String)>,
    /// `Voices::ties`.
    pub ties: Vec<(String, String)>,
    /// The rest of it is in the file already.
    pub stored: bool,
    /// Only what a small publish asked for.
    pub part: bool,
}

/// A file besides pages and media.
pub(super) struct Other {
    pub rel: String,
    pub body: Vec<u8>,
    pub hash: String,
    /// See [`Whole::named`].
    pub named: bool,
}

impl Other {
    pub(super) fn new(rel: String, body: Vec<u8>) -> Self {
        let hash = hash([body.as_slice()]);
        Self {
            rel,
            body,
            hash,
            named: false,
        }
    }

    pub(super) fn named(rel: String, body: Vec<u8>) -> Self {
        Self {
            named: true,
            ..Self::new(rel, body)
        }
    }
}

/// Says which files a site has and what is in them, whatever their order: a sum,
/// so that a small publish takes away what was and adds what is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct BuildId([u64; 4]);

impl BuildId {
    fn each(rel: &str, content: &str) -> [u64; 4] {
        let mut own = blake3::Hasher::new();
        for part in [rel, content] {
            own.update(&(part.len() as u64).to_le_bytes());
            own.update(part.as_bytes());
        }
        let own = own.finalize();
        let mut out = [0; 4];
        for (to, from) in out.iter_mut().zip(own.as_bytes().as_chunks::<8>().0) {
            *to = u64::from_le_bytes(*from);
        }
        out
    }

    pub(super) fn add(&mut self, rel: &str, content: &str) {
        for (sum, own) in self.0.iter_mut().zip(Self::each(rel, content)) {
            *sum = sum.wrapping_add(own);
        }
    }

    /// Also the files of `other`.
    pub(super) fn join(&mut self, other: Self) {
        for (sum, other) in self.0.iter_mut().zip(other.0) {
            *sum = sum.wrapping_add(other);
        }
    }

    /// Put the files of `new` in the place of those of `old`.
    pub(super) fn swap(&mut self, old: Self, new: Self) {
        for ((sum, old), new) in self.0.iter_mut().zip(old.0).zip(new.0) {
            *sum = sum.wrapping_sub(old).wrapping_add(new);
        }
    }

    pub(super) fn text(self) -> String {
        self.0.map(|part| format!("{part:016x}")).concat()
    }

    pub(super) fn parse(text: &str) -> Option<Self> {
        let mut out = Self::default();
        for (nr, part) in out.0.iter_mut().enumerate() {
            *part = u64::from_str_radix(text.get(nr * 16..nr * 16 + 16)?, 16).ok()?;
        }
        (text.len() == 64).then_some(out)
    }
}

impl Cache {
    pub(super) async fn load(path: Option<&Path>, root: &Path) -> Self {
        match path {
            Some(path) => Store::load(path, root).await.unwrap_or_default(),
            None => Self::default(),
        }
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

    /// What the files in it add to the build.
    pub(super) fn sum(&self) -> BuildId {
        let mut sum = BuildId::default();
        for (path, page) in self.pages.iter() {
            sum.add(&page_file(path), &page.html);
        }
        for (rel, len) in super::media::listing(&self.media) {
            sum.add(&rel, &len.to_string());
        }
        for (rel, (hash, _)) in self.others.iter() {
            sum.add(rel, hash);
        }
        sum
    }

    /// Losing the cache is harmless, so failures are only logged. Not on a thread
    /// that runs other tasks.
    pub(super) fn save(&self, path: &Path) {
        let saved = tokio::runtime::Handle::current().block_on(Store::save(path, self));
        if let Err(e) = saved {
            not_saved(path, &e);
        }
    }

    /// Only what the site was compared with is different.
    pub(super) fn note(&self, path: &Path) {
        let noted = tokio::runtime::Handle::current().block_on(Store::note(path, self));
        if let Err(e) = noted {
            not_saved(path, &e);
        }
    }
}

fn not_saved(path: &Path, error: &PublishError) {
    tracing::warn!(%error, "could not save the publish cache");
    forget_broken(path, error);
}

/// A broken store would be in the way of every publish. Without one the next
/// build makes everything, and another store. Nothing in it is of value.
fn forget_broken(path: &Path, error: &PublishError) {
    if !matches!(error, PublishError::Store(_)) {
        return;
    }
    if let Err(error) = Store::remove(path) {
        tracing::warn!(%error, "could not remove the publish cache");
    }
}

/// How often a small publish begins again because somebody published meanwhile.
const SMALL_TRIES: usize = 3;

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
    let templates = published::template_rows(pool, &site_id).await?;
    let templates = super::blocking(move || {
        let templates = templates.into_iter();
        let templates = templates.map(|(collection, row)| Ok((collection, Row::new(row)?)));
        templates.collect::<Result<Vec<_>, PublishError>>()
    });
    let templates = templates.await?;
    let lock = Arc::new(lock);

    let cache_file = req
        .incremental
        .then(|| out_dir::cache_file(&root))
        .transpose()?;
    let resume = steps.resume.take();
    if resume.is_none() && out_dir::is_unfinished(&root) {
        steps.trusted = false;
        steps.early = false;
    }
    let small = steps.trusted || steps.early;
    let small = small && resume.is_none() && req.max_bytes.is_none();
    if let Some(file) = cache_file.as_deref().filter(|_| small) {
        let mut seen = seen.clone();
        for _ in 0..SMALL_TRIES {
            let Some(short) = Box::pin(Short::open(file, &root, pool)).await? else {
                break;
            };
            let way = Way {
                pool,
                found: &found,
                root: &root,
                base_url: req.base_url,
                default_url: req.default_url,
                media_dir: req.media_dir.as_deref(),
                pretty: req.pretty,
                seen: &seen,
                lock: lock.clone(),
            };
            // On the heap, or every publish has room for it on its stack.
            match Box::pin(short.publish(way, &templates, &mut steps)).await {
                Ok(Tried::Done(report)) => {
                    note_seen(&root, &seen, None);
                    return Ok(Done {
                        report,
                        small: true,
                        left: None,
                    });
                }
                // Another site or template is not a small change, so what was read of
                // them above still holds when it comes to one.
                Ok(Tried::Meanwhile) => seen = gesso_db::live_log::last(pool).await?,
                Ok(Tried::Whole) => break,
                // It goes by a file that is only there to save time.
                Err(error) => {
                    tracing::warn!(%error, "a small publish did not work, building the whole site");
                    forget_broken(file, &error);
                    steps.trusted = false;
                    break;
                }
            }
        }
    }
    let rows = published::list_rows(pool, &site_id).await?;
    if let Some(bad) = rows.iter().find(|p| !super::is_publishable_slug(&p.slug)) {
        return Err(PublishError::Slug(bad.slug.clone()));
    }
    let left = match resume {
        Some(left) => left,
        None => Left {
            cache: Cache::load(cache_file.as_deref(), &root).await,
            ..Left::default()
        },
    };
    let (left, rows) = super::blocking(move || {
        let rows = scan(rows, &left.cache.pages)?;
        Ok((left, rows))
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
        part: None,
        instead: Instead::default(),
    };
    let site = Box::pin(Site::load(pool, found, &rows, &templates, ask)).await?;
    let note = seen.text();
    super::blocking(move || {
        let _lock = lock;
        let resolvers = site.resolvers();
        let hashes = Hashes::of_site(&site);
        let sources = site.sources(&rows, &hashes);
        let live = sources.iter().map(|source| source.path.as_str()).collect();
        let before = left.cache.pages.keys().map(String::as_str);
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
            swap: left.cache.build.is_empty(),
            site: &site,
            resolvers: &resolvers,
            sources,
            moved,
            hashes,
            root: &root,
            cache: cache_file.as_deref(),
            max_bytes: req.max_bytes,
            seen: note,
        };
        let mut done = build.run(left, steps)?;
        if cache_file.is_some() && done.left.is_none() {
            note_seen(&root, &seen, due);
        }
        let full = told.lock().unwrap_or_else(|e| e.into_inner()).take();
        done.report = match full {
            Some(full) => full.with(done.report),
            None => about(done.report),
        };
        // Known only now that the pages are made.
        done.report.news = site.changers.news();
        Ok(done)
    })
    .await
}

fn note_seen(root: &Path, seen: &Seen, due: Option<i64>) {
    if let Err(error) = out_dir::write_seen(root, Some(seen), due) {
        tracing::warn!(%error, "could not note what the published site has");
    }
}

/// Hash every row, and read what a page uses unless the last publish already
/// did so for the same row.
fn scan(
    rows: Vec<PublishedRow>,
    pages: &HashMap<String, PageEntry>,
) -> Result<Vec<Row>, PublishError> {
    let read = parallel(&rows, |row| {
        let hash = Row::hash_of(row);
        let known = pages.get(&row.slug).filter(|p| p.row == hash);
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
