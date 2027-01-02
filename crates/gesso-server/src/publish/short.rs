//! A publish of a few changes, without reading the rest of the site.
//!
//! The database says what changed since the last publish (`gesso_db::live_log`),
//! and the [`Store`] which pages show it. Those pages are put together from only
//! what is on them, like a preview, and are made and put online by the same code
//! as in a build of everything ([`super::steps`]), in the same order.
//!
//! It is right as long as nothing else can be different, and it looks before it
//! begins: that settings, design, templates and collections are those of the last
//! publish ([`Whole::outside`]), and that nobody touched the folder. A page that
//! comes, goes, moves or has another title can change the trail of those below it,
//! and menus, which are on every page. A list is asked
//! again when a change can matter to it. A file of the library with another alt text
//! or name is a change of the items and pages that show it. When an item comes, goes
//! or moves and an old address has to do with that, all old addresses are read and
//! compared with those of the last publish, and the pages with a link to one that
//! leads elsewhere now are looked at. On a site with several languages the same goes
//! for the groups of what is the same in each: when one of them differs, so can the
//! pages of all in it and the links to them. Whatever is not certain is left to the build of
//! everything, which finds the same. Nothing is written before that is decided.

use super::build::{Asked, BuildId, Cache, Other, PageEntry, Whole};
use super::lookup::{self, Kept};
use super::nearby::Nearby;
use super::out_dir::{self, PublishLock, Survey};
use super::precompress;
use super::redirects;
use super::site::{above, Ask, Hashes, Instead, Row, Site, Uses, What};
use super::steps::{hash_ties, page_file, report, Build, Copies, Now, Room, Staging, Steps};
use super::stock::linked;
use super::store::{hash_in, Known, Store, Table};
use super::voices::{Resolvers, Tie};
use super::{blocking, PublishError, PublishReport};
use crate::render::Subject;
use gesso_core::content::address::Source as Address;
use gesso_core::content::binding::{Source, CURRENT};
use gesso_core::content::{Dir, Filter, FilterOp, Shape, MAX_LIST_ITEMS};
use gesso_db::glance::{self, Date, Speaks, Stretch, Version};
use gesso_db::live_log::{self, Seen};
use gesso_db::{published, translations, DbError};
use gesso_render::{
    lookup_list, page_path, room_of, sitemap_files_of, sitemap_names, sitemap_of, FieldValue, Gaps,
    ListRead, PageMeta, Room as Files, Tongue, FEED_ENTRIES, LOOKUP_FILE, MAX_URLS,
};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError};

/// With more changes than this the whole site is looked at. The editor sends as many
/// at once when somebody picks all of a long list.
pub(super) const MOST_CHANGES: usize = 200;
/// Pages that are looked at. Each changed item can be on those of several around it.
const MOST_PAGES: usize = 1600;
/// As many are made on every site. More than that only when they are few of all: with
/// a part of the whole site like this the first ones are online as soon when all of it
/// is looked at, and the others follow after the answer.
const FEW_PAGES: usize = 160;
const PART: usize = 16;
/// Pages of one list that have something else now. All of them are made before the
/// answer, but when the whole site is looked at the first ones are online before the
/// others.
const MOST_MOVED: usize = if cfg!(test) { 160 } else { 800 };
/// Lists of one kind that are asked again. One that has to put its items in order for
/// that counts once, with all its pages.
const MOST_ASKED: usize = 64;
/// Pages of such a list. Each is only compared with what it had.
const MOST_COMPARED: usize = 20_000;
/// The same around an item on a site with several languages. For each of them all
/// items of the collection are looked through, or all that point at the one around.
const MOST_AROUND: usize = 16;
/// Those before and after an item by their dates, which an index has.
const MOST_NEAR: usize = 2000;
/// Lists by date of what points at an item, in all languages together: a few for each
/// post, by its author and its tags. An index has them, and only the pages around a
/// change are asked for. With more of them the whole site is looked at as quickly.
const MOST_LED: usize = 320;
const MOST_FEEDS: usize = 8;
/// In all languages together.
const MOST_SPOKEN_FEEDS: usize = 32;
/// On a site with more pages the sitemap and what else names all of them follows
/// after the answer. On others it goes online together with the pages.
const LARGE: usize = if cfg!(test) { 24 } else { 2000 };

/// What a small publish goes by.
pub(super) struct Short {
    store: Store,
    build: String,
    whole: Whole,
    /// By id of the item: the dates by which lists had it, `None` for a time when
    /// it was not online.
    changed: BTreeMap<String, Vec<Option<i64>>>,
    /// Ids of pages that are not of items.
    edited: BTreeSet<String>,
    /// The title that the changed pages have by now, by their paths. `None` where one
    /// was before.
    titles: BTreeMap<String, Option<String>>,
    /// Files of the library that these had on them and do not have now.
    dropped: BTreeSet<String>,
    /// Paths of pages with a file on them that is described in another way.
    described: Vec<String>,
    /// Old addresses can lead elsewhere now, or be in the way of a page.
    addresses: bool,
    /// Where they lead then.
    moved: Option<Moved>,
    /// Groups that are the same in several languages and that the site says something
    /// else of now, or nothing.
    ties: BTreeMap<String, Option<String>>,
    /// The same of the changed items in other languages.
    mates: Mates,
    /// How many items a page of a list has, of the list with the fewest.
    fewest: u32,
}

/// By the id of an item: the folder of its language, and ids of the same in the
/// others, now or before.
type Mates = HashMap<String, (String, BTreeSet<String>)>;

/// The old addresses of the site, when they are not those of the last publish.
struct Moved {
    now: redirects::Map,
    /// Those that lead elsewhere now, or nowhere.
    other: BTreeMap<String, Option<String>>,
    /// Files that can stand in for the ones from before.
    before: HashSet<String>,
}

/// What came of it.
pub(super) enum Tried {
    Done(PublishReport),
    /// Something else was published while this looked. Nothing is written yet.
    Meanwhile,
    /// The whole site has to be looked at after all.
    Whole,
}

/// Where and how to publish.
pub(super) struct Way<'a> {
    pub pool: &'a sqlx::SqlitePool,
    pub found: &'a gesso_core::content::Site,
    pub root: &'a Path,
    pub base_url: Option<&'a str>,
    pub default_url: Option<&'a str>,
    pub media_dir: Option<&'a Path>,
    pub pretty: bool,
    pub seen: &'a Seen,
    pub lock: Arc<PublishLock>,
}

const SITEMAP: &str = "sitemap.xml";

/// What [`Short::make`] makes.
struct Plan {
    /// Ids of the collections with pages, in the order of the sitemap.
    places: Vec<String>,
    /// By the path of the first page.
    looks: BTreeMap<String, Look>,
    /// What the folder has of all these pages.
    before: HashMap<String, PageEntry>,
    /// Paths of the pages of items that go.
    gone: Vec<String>,
    /// The files around the pages, as they are now.
    around: Vec<Other>,
    /// Names of copies of the library that nothing shows any more.
    lost: Vec<String>,
}

/// What is different of the pages that are not of items.
#[derive(Default)]
struct Edits {
    /// Those that are online.
    rows: Vec<Row>,
    /// Where they are, and the pages with one of them in their trail.
    paths: BTreeSet<String>,
    /// Where one was, with its further pages.
    gone: BTreeSet<String>,
    /// Ids of those that have an address since now, by that address.
    new: BTreeMap<String, String>,
}

/// How a change of an item can matter to a list.
enum Kind {
    /// By the date of the item. `stream`: spread over pages that are counted from
    /// the oldest.
    Dates {
        stream: bool,
    },
    /// By the item around the list, which this field names. `dates`: in the
    /// order of their dates, and spread over pages counted from the oldest.
    Pointing {
        key: String,
        dates: bool,
    },
    /// The item around it is left out, and nothing else of it counts. With the items
    /// that have to be there for that to matter, as a list.
    Besides(Box<ListRead>),
    Other,
}

/// What has to be looked at of one source.
#[derive(Clone, Default)]
struct Look {
    /// Which of its pages.
    numbers: BTreeSet<u32>,
    /// How many it has now, 0 for a new one.
    pages: u32,
    /// Id of its item, or of itself for a page that is not of one.
    owner: String,
    is_item: bool,
}

/// [`Site::read`]. A site is large, so it stays on the heap.
async fn more(site: Box<Site>, missing: Gaps) -> Result<Box<Site>, PublishError> {
    Ok(Box::new(Box::pin(site.read(missing)).await?))
}

fn no<T>(why: &'static str) -> Result<Option<T>, PublishError> {
    tracing::debug!(why, "looking at the whole site");
    Ok(None)
}

impl Short {
    /// `None` when the whole site has to be looked at.
    pub(super) async fn open(
        file: &Path,
        root: &Path,
        pool: &sqlx::SqlitePool,
    ) -> Result<Option<Self>, PublishError> {
        if out_dir::is_unfinished(root) {
            return no("the folder is not finished");
        }
        let Some(store) = Store::open(file).await else {
            return no("there is nothing to go by");
        };
        let mut short = Self {
            store,
            build: String::new(),
            whole: Whole::default(),
            changed: BTreeMap::new(),
            edited: BTreeSet::new(),
            titles: BTreeMap::new(),
            dropped: BTreeSet::new(),
            described: Vec::new(),
            addresses: false,
            moved: None,
            ties: BTreeMap::new(),
            mates: Mates::new(),
            fewest: 1,
        };
        // The file follows from the site, so a damaged one is not an error.
        match short.read(root, pool).await {
            Ok(true) => Ok(Some(short)),
            Ok(false) => {
                short.store.close().await;
                no("too much changed, or the store is of another site")
            }
            Err(error) => {
                tracing::debug!(%error, "could not read the store");
                short.store.close().await;
                Ok(None)
            }
        }
    }

    async fn read(&mut self, root: &Path, pool: &sqlx::SqlitePool) -> Result<bool, PublishError> {
        self.build = self.store.build().await?;
        self.whole = self.store.whole().await?;
        if !self.whole.plain || out_dir::live_build(root).as_ref() != Some(&self.build) {
            return Ok(false);
        }
        let Some(seen) = Seen::parse(&self.whole.seen) else {
            return Ok(false);
        };
        let mut conn = pool.acquire().await.map_err(DbError::from)?;
        let Some(new) = live_log::since(&mut conn, &seen).await? else {
            return Ok(false);
        };
        let (mut described, mut copies) = (BTreeSet::new(), BTreeSet::new());
        for change in new {
            match change.kind.as_str() {
                "item" => self.changed.entry(change.id).or_default().push(change.was),
                "page" => drop(self.edited.insert(change.id)),
                "file" => drop(described.insert(change.id)),
                "copies" => drop(copies.insert(change.id)),
                "address" => self.addresses = true,
                // [`Self::tied`] finds out what.
                "same" => {}
                _ => return Ok(false),
            }
        }
        // The site can have other files then. One that it does not have, or only
        // since now, comes with what shows it.
        if !copies.is_empty() && self.store.has_file(&copies).await? {
            return Ok(false);
        }
        if !described.is_empty() {
            // As if somebody had published them again as they are.
            for item in self.store.bringing(&described, MOST_CHANGES + 1).await? {
                self.changed.entry(item).or_default();
            }
            self.described = self.store.using(&described, MOST_PAGES + 1).await?;
        }
        Ok(self.changed.len() + self.edited.len() <= MOST_CHANGES)
    }

    pub(super) async fn close(self) {
        self.store.close().await;
    }

    pub(super) async fn publish(
        mut self,
        way: Way<'_>,
        templates: &[(String, Row)],
        steps: &mut Steps,
    ) -> Result<Tried, PublishError> {
        let plan = Box::pin(self.plan(&way, templates)).await;
        // The plan was read in many steps. Is something published between two of them,
        // then one page can have it and the next one not, and nobody would know later
        // which. From here on nothing is read from the database.
        if matches!(plan, Ok(Some(_))) && live_log::last(way.pool).await? != *way.seen {
            tracing::debug!("something was published meanwhile, looking again");
            self.close().await;
            return Ok(Tried::Meanwhile);
        }
        match plan {
            Ok(Some((site, rows, plan))) => {
                let root = way.root.to_path_buf();
                let (lock, seen) = (way.lock.clone(), way.seen.text());
                let about = PublishReport {
                    site_id: way.found.id.clone(),
                    out: root.clone(),
                    ..PublishReport::default()
                };
                let online = steps.online.take();
                let (done, online) = blocking(move || {
                    let _lock = lock;
                    let mut online = online;
                    let mut done =
                        self.make(&site, &rows, plan, (&root, seen), &about, &mut online);
                    if let Ok(Some(report)) = &mut done {
                        report.news = site.changers.news();
                    }
                    tokio::runtime::Handle::current().block_on(self.close());
                    Ok((done, online))
                })
                .await?;
                // Somebody waits for it, also when this comes to nothing.
                steps.online = online;
                Ok(done?.map_or(Tried::Whole, Tried::Done))
            }
            other => {
                self.close().await;
                other.map(|_| Tried::Whole)
            }
        }
    }

    /// Find the pages that can be different, and read what is on them.
    async fn plan(
        &mut self,
        way: &Way<'_>,
        templates: &[(String, Row)],
    ) -> Result<Option<(Box<Site>, Arc<Vec<Row>>, Plan)>, PublishError> {
        let Some(edits) = self.edits(way, templates).await? else {
            return no("a page is a template, or has something that no other has");
        };
        let (mut rows, mut paths) = (edits.rows, edits.paths);
        let uses = self.whole.uses.clone();
        let ask = Ask {
            base_url: way.base_url,
            default_url: way.default_url,
            pretty: way.pretty,
            media_dir: way.media_dir,
            only: None,
            drafts: Vec::new(),
            stand_ins: false,
            all_drafts: false,
            out: Some(way.root),
            near: Some(Nearby::new(&way.found.id, false, None)),
            part: Some(&uses),
            instead: Instead::default(),
        };
        let site = Site::load(way.pool, way.found.clone(), &rows, templates, ask);
        let mut site = Box::new(Box::pin(site).await?);
        let titles = self.titles_of(&site.above_all()).await?;
        site.titles.extend(titles);
        if self.titles.keys().any(|path| site.is_front(path)) {
            return no("a front page comes, goes or has another title");
        }
        if !site.is_alone() || !site.is_plain() || site.outside() != self.whole.outside {
            return no("something changed that every page has");
        }
        if self.store.mapped().await? + self.changed.len() + edits.new.len() > MAX_URLS {
            return no("the sitemap is in several parts");
        }
        let spoken = site.voices.all.iter().map(|voice| voice.render.feeds.len());
        let spoken = spoken.sum::<usize>() + site.render.feeds.len();
        if site.render.feeds.len() > MOST_FEEDS
            || spoken > MOST_SPOKEN_FEEDS
            || self.library_changed(way.pool).await?
        {
            return no("many feeds, or a missing file is there");
        }
        let Some(tied) = Box::pin(self.tied(way, &site)).await? else {
            return no("the same in another language can be on many pages");
        };
        paths.extend(tied.paths);
        let mut missing = Gaps {
            items: self.changed.keys().chain(&tied.items).cloned().collect(),
            ..Gaps::default()
        };
        let mates = self.mates.values().flat_map(|(_, mates)| mates);
        missing.items.extend(mates.cloned());
        let mut site = more(site, missing).await?;
        // As if somebody had published them again as they are.
        for id in &tied.items {
            if site.find(id).is_some() {
                self.changed.entry(id.clone()).or_default();
            }
        }
        if self.changed.len() + self.edited.len() > MOST_CHANGES {
            return no("many are the same in another language now");
        }
        let changed: BTreeSet<String> = self.changed.keys().cloned().collect();

        // Where the changed items are and were.
        let ids: Vec<&String> = changed.iter().collect();
        let own = self.store.there_of(&ids).await?;
        let mut looks: BTreeMap<String, Look> = BTreeMap::new();
        let mut places: HashMap<String, Vec<Date>> = HashMap::new();
        let mut gone: BTreeSet<String> = edits.gone;
        for (path, id) in edits.new {
            let look = looks.entry(path).or_default();
            look.owner = id;
            look.numbers.insert(1);
        }
        // The folders of the languages where each has a page, or had one.
        let mut homes: HashMap<String, BTreeSet<String>> = HashMap::new();
        for (id, was) in &self.changed {
            let now = site.find(id);
            let collection = now.as_ref().map(|now| &now.shape.collection);
            let new = collection.and_then(|own| own.path_of(&now.as_ref()?.item.slug));
            let old = own.iter().find(|page| page.owner == *id && page.nr == 1);
            let stays = old.is_some_and(|old| Some(&old.first) == new.as_ref());
            let home = old.map(|old| &old.first).into_iter().chain(&new);
            let home = home.map(|path| site.voices.at(path));
            let home = home.map(|voice| voice.map_or("", |voice| &voice.folder).to_owned());
            homes.insert(id.clone(), home.collect());
            if let Some(old) = old.filter(|_| !stays) {
                self.addresses = self.addresses
                    || self.store.is_led_to(&[&old.first]).await?
                    || behind(way, id, &old.first).await?;
                let pages = own.iter().filter(|page| page.owner == *id);
                gone.extend(pages.map(|page| page_path(&page.first, page.nr)));
            }
            if let Some(new) = &new {
                let look = looks.entry(new.clone()).or_default();
                look.owner.clone_from(id);
                look.is_item = true;
                if stays {
                    let pages = own.iter().filter(|page| page.first == *new);
                    look.numbers.extend(pages.map(|page| page.nr));
                } else {
                    if !self.store.there(&[new]).await?.is_empty() {
                        return no("something else has the address of a new page");
                    }
                    self.addresses = self.addresses || in_the_way(way, id, new).await?;
                    look.numbers.insert(1);
                }
            }
            let date = now.map(|now| now.item.published_ms);
            let dates: BTreeSet<Option<i64>> = was.iter().copied().chain([date]).collect();
            if dates.len() > 1 || tied.items.contains(id) {
                // Where an item has no page of its own, the original stands in lists
                // until the same is there in their language.
                let mates = self.mates.get(id).into_iter().flat_map(|(_, mates)| mates);
                for id in mates.chain([id]) {
                    let own = site.find(id);
                    let own = own.filter(|own| own.shape.collection.route.is_none());
                    let Some(own) = own.filter(|_| site.voices.several()) else {
                        continue;
                    };
                    let slug = own.shape.collection.slug.clone();
                    places.entry(slug).or_default().push(Date {
                        date: own.item.published_ms,
                        id: id.clone(),
                    });
                }
            }
            if dates.len() > 1 {
                // An item that went does not say where it was listed.
                let slugs = match site.find(id) {
                    Some(now) => vec![now.shape.collection.slug.clone()],
                    None => site
                        .render
                        .collections
                        .iter()
                        .map(|c| c.slug.clone())
                        .collect(),
                };
                for slug in slugs {
                    let dates = dates.iter().flatten().map(|date| Date {
                        date: *date,
                        id: id.clone(),
                    });
                    places.entry(slug).or_default().extend(dates);
                }
            }
        }
        let Some(lost) = self.lost(way, &site).await? else {
            return no("a film with captions goes, or a file that is not there");
        };

        // The pages that show them, and those with a list that has others now.
        paths.extend(self.store.showing(&ids, MOST_PAGES).await?);
        let names = ids.iter().map(|id| (*id, site.name_of(id)));
        let names: Vec<(&String, String)> = names.collect();
        paths.extend(self.store.naming(&names, MOST_PAGES + 1).await?);
        // A page names the original and shows the one in its language. Those that have
        // the name of that one already do not say another one now.
        let mut named: BTreeMap<(&str, bool), BTreeSet<&String>> = BTreeMap::new();
        for (id, (folder, mates)) in &self.mates {
            let is_same =
                !tied.items.contains(id) && self.store.is_named(id, &site.name_of(id)).await?;
            named.entry((folder, !is_same)).or_default().extend(mates);
        }
        let folders: Vec<&str> = site.folders().skip(1).collect();
        for ((folder, names), mates) in named {
            let mates: Vec<&String> = mates.into_iter().collect();
            let found = (self.store).showing_in(folder, &folders, &mates, names, MOST_PAGES + 1);
            paths.extend(found.await?);
        }
        paths.extend(std::mem::take(&mut self.described));
        let Some((after, asked)) = self.asked(site, &homes, &places, &tied.items).await? else {
            return no("many lists can be different");
        };
        site = after;
        paths.extend(self.store.asking(&asked).await?);
        // Before those that go are left out: of too many the store names only some.
        if paths.len() > most_of(self.whole.pages) {
            return no("many pages can be different");
        }
        // All old addresses are read for this, so it comes after what is quick to say no.
        if self.addresses {
            let Some(moved) = self.compare(way, &site, &gone, &looks).await? else {
                return no("two old addresses are the same");
            };
            let other: Vec<&String> = moved.other.keys().collect();
            paths.extend(self.store.linking(&other, MOST_PAGES + 1).await?);
            if paths.len() > most_of(self.whole.pages) {
                return no("many pages have a link to an old address");
            }
            self.moved = Some(moved);
        }
        paths.retain(|path| !gone.contains(path));
        let paths: Vec<&String> = paths.iter().collect();
        for page in self.store.there(&paths).await? {
            let look = looks.entry(page.first).or_default();
            look.numbers.insert(page.nr);
            look.owner = page.owner;
            look.is_item = page.title.is_none();
        }
        // An item that only has a link, or shows another one, is on no list by now.
        let items = looks.values().filter(|look| look.is_item);
        let items = items.map(|look| &look.owner);
        let items: BTreeSet<String> = items
            .filter(|id| site.find(id).is_none())
            .cloned()
            .collect();
        if !items.is_empty() {
            let missing = Gaps {
                items,
                ..Gaps::default()
            };
            site = more(site, missing).await?;
        }
        // Of the first page is known how many there are, and the last ones can go: no
        // more than the items had that went.
        let went = self.changed.keys().filter(|id| site.find(id).is_none());
        let went = u32::try_from(went.count()).unwrap_or(u32::MAX);
        let went = went.div_ceil(self.fewest).max(1);
        let mut wanted: BTreeSet<String> = BTreeSet::new();
        let firsts: Vec<&String> = looks.keys().collect();
        let firsts = self.store.entries(&firsts).await?;
        for (first, look) in &mut looks {
            look.pages = firsts.get(first).map_or(0, |entry| entry.pages);
            wanted.insert(first.clone());
            let last = look.pages.max(1);
            let last = last.saturating_sub(went - 1).max(1)..=last;
            wanted.extend(last.map(|nr| page_path(first, nr)));
            wanted.extend(look.numbers.iter().map(|nr| page_path(first, *nr)));
        }
        wanted.extend(gone.iter().cloned());
        let wanted: Vec<&String> = wanted.iter().collect();
        let before = self.store.entries(&wanted).await?;
        // The other pages with something of that, and the names above all of them.
        let there: HashSet<&String> = rows.iter().map(|row| &row.row.id).collect();
        let more = looks.values().filter(|look| !look.is_item);
        let more = more.map(|look| &look.owner);
        let more: Vec<&String> = more.filter(|id| !there.contains(id)).collect();
        let more = published::rows_of(way.pool, &way.found.id, &more).await?;
        let more: Vec<Row> = more.into_iter().map(Row::new).collect::<Result<_, _>>()?;
        let srcs = more.iter().flat_map(|row| &row.uses.images);
        site.media.extend(site.library.files(srcs, &[]).await?);
        rows.extend(more);
        let above = looks.keys().flat_map(|path| above(path));
        let above = self.titles_of(&above.map(str::to_owned).collect()).await?;
        site.titles.extend(above);
        let (looks, rows, before) = (Arc::new(looks), Arc::new(rows), Arc::new(before));
        let Some((site, around)) = self.fill(site, &looks, &rows, &before).await? else {
            return no("a page is of nothing that is there");
        };
        let before = Arc::try_unwrap(before).unwrap_or_else(|before| (*before).clone());
        let looks = Arc::try_unwrap(looks).unwrap_or_else(|looks| (*looks).clone());
        let places = site.loaded.iter();
        let places = places.map(|own| site.schema[own.shape].collection.id.clone());
        let plan = Plan {
            places: std::iter::once(String::new()).chain(places).collect(),
            looks,
            before,
            gone: gone.into_iter().collect(),
            around,
            lost,
        };
        Ok(Some((site, rows, plan)))
    }

    /// The changed pages, and where they are and were. `None` when that can matter to
    /// the whole site.
    async fn edits(
        &mut self,
        way: &Way<'_>,
        templates: &[(String, Row)],
    ) -> Result<Option<Edits>, PublishError> {
        let mut edits = Edits::default();
        if self.edited.is_empty() {
            return Ok(Some(edits));
        }
        let ids: Vec<&String> = self.edited.iter().collect();
        let rows = published::rows_of(way.pool, &way.found.id, &ids).await?;
        edits.rows = rows.into_iter().map(Row::new).collect::<Result<_, _>>()?;
        let there = self.store.there_of(&ids).await?;
        let firsts: Vec<&String> = there.iter().map(|page| &page.first).collect();
        let entries = self.store.entries(&firsts).await?;
        // What they use together, before and now.
        let (mut had, mut has) = (Uses::default(), Uses::default());
        // Those that came, went or have another title, and all that have a new address.
        let mut named: BTreeSet<&String> = BTreeSet::new();
        for id in &ids {
            let old = there.iter().find(|page| page.owner == **id && page.nr == 1);
            let new = edits.rows.iter().find(|row| row.row.id == **id);
            // A template and a shared part are on other pages.
            if old.is_none() && new.is_none() {
                return Ok(None);
            }
            let before = old.and_then(|old| entries.get(&old.first));
            if old.is_some() && before.is_none() {
                return Ok(None);
            }
            let aliases = |uses: Option<&Uses>| uses.map(|uses| uses.aliases.clone());
            let uses = [before.map(|page| &page.uses), new.map(|row| &row.uses)];
            let [was, is] = uses.map(|uses| aliases(uses).unwrap_or_default());
            self.addresses |= was != is;
            had = Uses::all([&had].into_iter().chain(uses[0]));
            has = Uses::all([&has].into_iter().chain(uses[1]));
            let stays = old.map(|old| &old.first) == new.map(|new| &new.row.slug);
            let own = there.iter().filter(|page| page.owner == **id);
            let own = own.map(|page| page_path(&page.first, page.nr));
            if stays {
                edits.paths.extend(own);
                if old.and_then(|old| old.title.as_ref()) != new.map(|new| &new.row.title) {
                    named.extend(old.map(|old| &old.first));
                }
                continue;
            }
            if let Some(old) = old {
                self.addresses = self.addresses
                    || self.store.is_led_to(&[&old.first]).await?
                    || behind(way, id, &old.first).await?;
                edits.gone.extend(own);
                named.insert(&old.first);
            }
            if let Some(new) = new {
                let path = &new.row.slug;
                if !self.store.there(&[path]).await?.is_empty() {
                    return Ok(None);
                }
                self.addresses = self.addresses || in_the_way(way, id, path).await?;
                edits.new.insert(path.clone(), (*id).clone());
                named.insert(path);
            }
        }
        if !has.is_within(&self.whole.uses) {
            return Ok(None);
        }
        if !had.is_within(&has) {
            // Something that is only on pages that go is nowhere then.
            let others = self.store.uses_but(&ids).await?;
            let others = others
                .iter()
                .chain(templates.iter().map(|(_, row)| &row.uses));
            if !had.is_within(&Uses::all(others.chain([&has]))) {
                return Ok(None);
            }
        }
        let now: HashSet<&String> = has.images.iter().collect();
        let dropped = had.images.iter().filter(|src| !now.contains(src));
        let dropped = dropped.filter_map(|src| hash_in(src));
        self.dropped = dropped.map(str::to_owned).collect();
        let below = self.store.below(&named, MOST_PAGES + 1).await?;
        edits.paths.extend(below);
        let titles = named.iter().map(|path| ((*path).clone(), None));
        self.titles = titles.collect();
        let titles = edits.rows.iter();
        let titles = titles.map(|row| (row.row.slug.clone(), Some(row.row.title.clone())));
        let titles = titles.filter(|(path, _)| named.contains(path));
        self.titles.extend(titles.collect::<Vec<_>>());
        Ok(Some(edits))
    }

    /// The titles of those of these paths where a page is.
    async fn titles_of(
        &mut self,
        paths: &BTreeSet<String>,
    ) -> Result<Vec<(String, String)>, PublishError> {
        let mut titles = self.store.titles(paths).await?;
        titles.retain(|(path, _)| !self.titles.contains_key(path));
        let new = self.titles.iter().filter(|(path, _)| paths.contains(*path));
        titles.extend(new.filter_map(|(path, title)| Some((path.clone(), title.clone()?))));
        Ok(titles)
    }

    /// What is different of the groups that are the same in several languages, and the
    /// changed items in the other ones. `None` when that can matter to many pages.
    async fn tied(&mut self, way: &Way<'_>, site: &Site) -> Result<Option<Tied>, PublishError> {
        let mut tied = Tied::default();
        let voices = &site.voices;
        if !voices.several() {
            return Ok(Some(tied));
        }
        let mut now = voices.ties();
        let mut groups: Vec<Tie> = Vec::new();
        if hash_ties(&now) != self.whole.ties {
            for (group, said) in self.store.all_ties().await? {
                match now.remove(&group) {
                    Some(new) if new == said => {}
                    new => drop(self.ties.insert(group, new)),
                }
            }
            // Those that the store does not have.
            self.ties
                .extend(now.into_iter().map(|(group, new)| (group, Some(new))));
            if self.ties.len() > MOST_CHANGES {
                return Ok(None);
            }
            let names: Vec<&String> = self.ties.keys().collect();
            let before = self.store.ties_of(&names).await?;
            let read = |said: Option<&String>| match said {
                Some(said) => serde_json::from_str::<Tie>(said).map_err(DbError::from),
                None => Ok(Tie::default()),
            };
            let mut links: BTreeSet<String> = BTreeSet::new();
            let mut owners: BTreeSet<String> = BTreeSet::new();
            for (group, new) in &self.ties {
                let (old, new) = (read(before.get(group))?, read(new.as_ref())?);
                let ids = old.ids.iter().chain(&new.ids).map(|(_, id)| id.clone());
                owners.extend(ids.clone());
                if old.ids != new.ids {
                    tied.items.extend(ids);
                }
                let (was, is) = (voices.leads(&old), voices.leads(&new));
                let other = was.symmetric_difference(&is);
                links.extend(other.map(|(_, from, _)| from.clone()));
                groups.extend([old, new]);
            }
            let parts: Vec<&str> = tied.items.iter().map(String::as_str).collect();
            let mut conn = way.pool.acquire().await.map_err(DbError::from)?;
            // Which one a page has on it depends on its language.
            if translations::is_any_live_part_in(&mut conn, &parts).await? {
                return Ok(None);
            }
            drop(conn);
            // They name all of the others.
            let owners: Vec<&String> = owners.iter().collect();
            let pages = self.store.there_of(&owners).await?;
            let pages = pages.iter().map(|page| page_path(&page.first, page.nr));
            tied.paths.extend(pages);
            // A link to one of them, or to an old address of it, can lead to another.
            let all: Vec<&String> = links.iter().collect();
            let old = self.store.leading(&all).await?;
            let mut sources: Vec<String> = Vec::new();
            for link in &links {
                let Ok(source) = Address::parse(link) else {
                    return Ok(None);
                };
                sources.push(source.text());
            }
            sources.extend(old);
            let sources: Vec<&String> = sources.iter().collect();
            let found = self.store.linking(&sources, MOST_PAGES + 1).await?;
            tied.paths.extend(found);
        }

        let wanted: BTreeSet<String> = self.changed.keys().chain(&tied.items).cloned().collect();
        let mut mates = Mates::new();
        let mut add = |all: &[(&String, &String)]| {
            for (lang, id) in all.iter().filter(|(_, id)| wanted.contains(*id)) {
                let own = || (voices.folder_of(lang), BTreeSet::new());
                let (_, mates) = mates.entry((*id).clone()).or_insert_with(own);
                let others = all.iter().filter(|(_, other)| other != id);
                mates.extend(others.map(|(_, other)| (*other).clone()));
            }
        };
        for group in voices.groups_of(&wanted) {
            add(&group
                .iter()
                .map(|(_, lang, id)| (lang, id))
                .collect::<Vec<_>>());
        }
        for tie in &groups {
            add(&tie
                .ids
                .iter()
                .map(|(lang, id)| (lang, id))
                .collect::<Vec<_>>());
        }
        self.mates = mates;
        Ok(Some(tied))
    }

    /// `ids`, and the same in other languages.
    fn with_mates<'i>(&self, ids: impl IntoIterator<Item = &'i String>) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for id in ids {
            let mates = self.mates.get(id).into_iter().flat_map(|(_, mates)| mates);
            out.extend(mates.cloned());
            out.insert(id.clone());
        }
        out
    }

    /// A file is there that somebody asks for and the site does not have.
    async fn library_changed(&self, pool: &sqlx::SqlitePool) -> Result<bool, DbError> {
        if self.whole.missing.is_empty() {
            return Ok(false);
        }
        let there = "SELECT EXISTS (SELECT 1 FROM media
             WHERE id IN (SELECT value FROM json_each(?)))";
        let there = sqlx::query_scalar(there).bind(serde_json::to_string(&self.whole.missing)?);
        Ok(there.fetch_one(pool).await?)
    }

    /// Copies of files that were on the site only for what is different now. `None`
    /// when that is not known, as of a film with captions.
    async fn lost(
        &mut self,
        way: &Way<'_>,
        site: &Site,
    ) -> Result<Option<Vec<String>>, PublishError> {
        let now: HashSet<&String> = (self.changed.keys())
            .filter_map(|id| site.brings.get(id))
            .flatten()
            .collect();
        let ids: Vec<&String> = self.changed.keys().collect();
        let mut lost = self.store.brought_only_by(&ids).await?;
        let dropped: Vec<&String> = self.dropped.iter().collect();
        lost.extend(self.store.brought_by_none_but(&ids, &dropped).await?);
        lost.sort_unstable();
        lost.dedup();
        lost.retain(|id| !now.contains(id));
        if lost.is_empty() {
            return Ok(Some(lost));
        }
        // What the changed pages have on them now is among the files of `site`.
        let edited: Vec<&String> = self.edited.iter().collect();
        let placed = self.store.placed(&lost, &edited).await?;
        lost.retain(|id| !placed.contains(id));
        // A film with captions brings files that are not its own, and they can be on a
        // page too.
        let alone = "SELECT count(*) FROM media m
             WHERE id IN (SELECT value FROM json_each(?))
               AND NOT EXISTS (SELECT 1 FROM media_captions WHERE m.id IN (video_id, media_id))";
        let alone = sqlx::query_scalar::<_, i64>(alone)
            .bind(serde_json::to_string(&lost).map_err(DbError::from)?)
            .fetch_one(way.pool);
        let alone = alone.await.map_err(DbError::from)?;
        if usize::try_from(alone) != Ok(lost.len()) {
            return Ok(None);
        }
        let mut names = self.store.copies_of(&lost).await?;
        // The design has them too, or a template.
        let others = site.media.names();
        names.retain(|name| !others.contains(name.as_str()));
        Ok(Some(names))
    }

    /// Read all old addresses, and compare them with those of the last publish.
    /// `None` when they contradict each other.
    async fn compare(
        &mut self,
        way: &Way<'_>,
        site: &Site,
        gone: &BTreeSet<String>,
        looks: &BTreeMap<String, Look>,
    ) -> Result<Option<Moved>, PublishError> {
        let mut live = self.store.addresses().await?;
        live.retain(|_, path| !gone.contains(path));
        let now = looks.iter();
        live.extend(now.map(|(path, look)| (look.owner.clone(), path.clone())));
        let more = site.voices.all.iter().flat_map(|voice| &voice.render.feeds);
        let feeds = site.render.feeds.iter().chain(more);
        let feeds = feeds.flat_map(gesso_render::FeedLink::files).collect();
        let now = match redirects::load(way.pool, &way.found.id, live, feeds).await {
            Err(PublishError::Redirect(_)) => return Ok(None),
            now => now?,
        };
        let mut was = self.store.all_moved().await?;
        let before = was.keys();
        let before = before.filter_map(|from| redirects::page_at(&redirects::source_of(from)?));
        let before = before.chain([redirects::RULES, redirects::QUERIES].map(str::to_owned));
        let before = before.collect();
        let mut other = BTreeMap::new();
        for (from, to) in &now {
            let from = from.text();
            if was.remove(&from).as_ref() != Some(to) {
                other.insert(from, Some(to.clone()));
            }
        }
        other.extend(was.into_keys().map(|from| (from, None)));
        Ok(Some(Moved { now, other, before }))
    }

    /// Ask the lists again that a change can matter to. Returns those that have
    /// something else now, or `None` when there are too many.
    async fn asked(
        &mut self,
        mut site: Box<Site>,
        changed: &HashMap<String, BTreeSet<String>>,
        places: &HashMap<String, Vec<Date>>,
        tied: &BTreeSet<String>,
    ) -> Result<Option<(Box<Site>, Vec<i64>)>, PublishError> {
        if changed.is_empty() {
            return Ok(Some((site, Vec::new())));
        }
        // Of an item that went nobody says any more what it was.
        let slugs: Vec<(Option<String>, &BTreeSet<String>)> = (changed.iter())
            .map(|(id, homes)| {
                let now = site.find(id);
                (now.map(|now| now.shape.collection.slug.clone()), homes)
            })
            .collect();
        let touched = |slug: &str| {
            let mut slugs = slugs.iter();
            slugs.any(|(own, _)| own.as_deref().is_none_or(|own| own == slug))
        };
        // Items with a page of their own are in the lists of their language only.
        let is_home = |slug: &str, folder: &String| {
            slugs.iter().any(|(own, homes)| {
                own.as_deref().is_none_or(|own| own == slug)
                    && (homes.is_empty() || homes.contains(folder))
            })
        };
        let mut all: Vec<Question> = Vec::new();
        let mut apart = Vec::new();
        let mut led: Vec<Led> = Vec::new();
        // First pages of lists that have the same items as before.
        let mut same_lists: HashSet<i64> = HashSet::new();
        let families = self.store.families().await?;
        let fewest = families
            .iter()
            .filter_map(|(_, _, read)| read.list.per_page);
        self.fewest = fewest.min().unwrap_or(1).max(1);
        for (family, folder, read) in families {
            let Some(shape) = (site.schema.iter()).find(|s| s.collection.slug == read.collection)
            else {
                continue;
            };
            let refers = refers(shape, &read);
            let around = refers.iter().any(|slug| touched(slug));
            if !touched(&read.collection) && !around {
                continue;
            }
            let has_pages = shape.collection.route.is_some();
            if has_pages && !around && !is_home(&read.collection, &folder) {
                continue;
            }
            let nothing = Vec::new();
            let places = places.get(&read.collection).unwrap_or(&nothing);
            let tongue = site.voices.tongue(&folder);
            let speaks = speaks(tongue.as_ref(), shape);
            let known = match kind(shape, &read) {
                // The dates decide, and no date is different.
                Kind::Dates { .. } if places.is_empty() => continue,
                Kind::Dates { .. } if read.list.near => {
                    let most = read.list.limit.unwrap_or(MAX_LIST_ITEMS) as usize;
                    if 2 * most * places.len() > MOST_NEAR {
                        return Ok(None);
                    }
                    let mut around: BTreeSet<String> = BTreeSet::new();
                    let mut conn = site.library.conn().await?;
                    for (place, oldest) in places.iter().flat_map(|p| [(p, true), (p, false)]) {
                        let stretch = Stretch {
                            oldest,
                            after: Some(place),
                            skip: 0,
                            most,
                        };
                        let id = &shape.collection.id;
                        let next = glance::dates(&mut conn, id, Version::Live, speaks, stretch);
                        around.extend(next.await?.into_iter().map(|date| date.id));
                    }
                    let known = self.store.questions(family, &around).await?;
                    all.extend(
                        (known.into_iter()).map(|known| (folder.clone(), read.clone(), known)),
                    );
                    continue;
                }
                Kind::Dates { stream: true } if !read.numbered => {
                    let numbers = numbers(&site, shape, &read, (None, speaks), places);
                    let Some(numbers) = numbers.await? else {
                        return Ok(None);
                    };
                    let ids: Vec<i64> = (numbers.into_iter())
                        .map(|page| Asked::id(family, page, None))
                        .collect();
                    self.store.questions_by_id(&ids).await?
                }
                // Only the items that it points at, and those that it did.
                Kind::Pointing { key, dates } if !around => {
                    let mut to: BTreeMap<String, Vec<Date>> = BTreeMap::new();
                    let mut stays: BTreeSet<String> = BTreeSet::new();
                    for (id, was) in &self.changed {
                        if dates && has_pages && tongue.is_some() && !tied.contains(id) {
                            if changed
                                .get(id)
                                .is_some_and(|own| !own.is_empty() && !own.contains(&folder))
                            {
                                continue;
                            }
                            if let Some(lists) =
                                stays_in(&mut self.store, &site, (family, &key), (id, was)).await?
                            {
                                stays.extend(lists);
                                continue;
                            }
                        }
                        let same = self.with_mates([id]);
                        let mut all = self
                            .store
                            .currents_showing(family, &same, MOST_LED + 1)
                            .await?;
                        let is_listed =
                            |own: &Subject<'_>| own.shape.collection.slug == read.collection;
                        for id in &same {
                            let now = site.find(id).filter(is_listed);
                            match now.as_ref().and_then(|own| own.item.data.get(&key)) {
                                Some(FieldValue::Ref(id)) => all.push(id.clone()),
                                Some(FieldValue::Refs(ids)) => all.extend(ids.iter().cloned()),
                                _ => {}
                            }
                        }
                        let now = site.find(id).filter(is_listed);
                        let now = now.map(|own| own.item.published_ms);
                        let places = was.iter().flatten().copied().chain(now);
                        let places: BTreeSet<i64> = places.collect();
                        let places: Vec<Date> = (places.into_iter())
                            .map(|date| Date {
                                date,
                                id: id.clone(),
                            })
                            .collect();
                        for current in all {
                            to.entry(current).or_default().extend(places.clone());
                        }
                    }
                    if tongue.is_some() {
                        // The page of the same author in another language has it too.
                        let mut places = to;
                        let mut to: BTreeSet<String> = places.keys().cloned().collect();
                        for group in site.voices.groups_of(&to) {
                            let ids = group.iter().map(|(_, _, id)| id);
                            let here: Vec<Date> = (ids.clone())
                                .filter_map(|id| places.get(id))
                                .flatten()
                                .cloned()
                                .collect();
                            places.extend(ids.map(|id| (id.clone(), here.clone())));
                        }
                        to.extend(places.keys().cloned());
                        let mut known = self.store.questions(family, &to).await?;
                        if dates && has_pages {
                            // Of these only the pages where a changed item is or was.
                            let asked = known.drain(..).filter_map(|known| known.current);
                            let asked: BTreeSet<String> = asked.collect();
                            if led.len() + asked.len() > MOST_LED {
                                return Ok(None);
                            }
                            led.extend(asked.into_iter().map(|to| Led {
                                family,
                                folder: folder.clone(),
                                read: read.clone(),
                                places: places.remove(&to).unwrap_or_default(),
                                to,
                            }));
                        }
                        if too_many(&known, MOST_AROUND) {
                            return Ok(None);
                        }
                        let stays = stays.iter().filter(|id| !to.contains(*id));
                        let first: Vec<i64> =
                            stays.map(|id| Asked::id(family, 1, Some(id))).collect();
                        let first = self.store.questions_by_id(&first).await?;
                        same_lists.extend(first.iter().map(|known| known.id));
                        known.into_iter().chain(first).collect()
                    } else if !dates {
                        let to: BTreeSet<String> = to.into_keys().collect();
                        self.store.questions(family, &to).await?
                    } else if led.len() + to.len() > MOST_LED {
                        return Ok(None);
                    } else {
                        led.extend(to.into_iter().map(|(to, places)| Led {
                            family,
                            folder: folder.clone(),
                            read: read.clone(),
                            to,
                            places,
                        }));
                        continue;
                    }
                }
                Kind::Besides(first) => {
                    apart.push((family, folder, read, *first));
                    continue;
                }
                _ => self.store.all_questions(family, MOST_COMPARED + 1).await?,
            };
            if too_many(&known, MOST_ASKED) {
                return Ok(None);
            }
            let known = known.into_iter();
            all.extend(known.map(|known| (folder.clone(), read.clone(), known)));
        }
        let mut others;
        (site, others) = self.different(site, all).await?;
        for (family, folder, read, first) in apart {
            let found;
            (site, found) = self.beside(site, family, (folder, read), first).await?;
            let Some(found) = found else {
                return Ok(None);
            };
            others.extend(found);
        }
        let is_other = |id| same_lists.contains(id);
        if others.len() > MOST_MOVED || others.iter().any(is_other) {
            return Ok(None);
        }

        // Of a long list first only the pages where the changed items are or
        // would be. Only when one of them came or went, the others can differ.
        let mut near = Vec::new();
        for (at, own) in led.iter().enumerate() {
            let numbers = own.near(&site).await?;
            near.extend(numbers.into_iter().map(|page| (at, page)));
        }
        let ids: Vec<i64> = near.iter().map(|(at, page)| led[*at].id(*page)).collect();
        let by: HashMap<i64, usize> = ids
            .iter()
            .copied()
            .zip(near)
            .map(|(id, (at, _))| (id, at))
            .collect();
        let known = self.store.questions_by_id(&ids).await?;
        let known = known
            .into_iter()
            .map(|known| (by[&known.id], known))
            .map(|(at, known)| (led[at].folder.clone(), led[at].read.clone(), known));
        let known = known.collect();
        let found;
        (site, found) = self.different(site, known).await?;
        let moved: BTreeSet<usize> = found.iter().map(|id| by[id]).collect();
        let mut rest: Vec<Question> = Vec::new();
        for own in moved.into_iter().map(|at| &led[at]) {
            let Some(shape) = own.shape(&site) else {
                continue;
            };
            let tongue = site.voices.tongue(&own.folder);
            let speaks = speaks(tongue.as_ref(), shape);
            let to = (Some(&*own.to), speaks);
            let numbers = numbers(&site, shape, &own.read, to, &own.places);
            let Some(numbers) = numbers.await? else {
                return Ok(None);
            };
            let ids: Vec<i64> = numbers.into_iter().map(|page| own.id(page)).collect();
            let known = self.store.questions_by_id(&ids).await?;
            let known = known.into_iter();
            rest.extend(known.map(|known| (own.folder.clone(), own.read.clone(), known)));
            if rest.len() > MOST_PAGES {
                return Ok(None);
            }
        }
        others.extend(found);
        let found;
        (site, found) = self.different(site, rest).await?;
        others.extend(found);
        Ok(Some((site, others)))
    }

    /// Those lists of a family that leave out the item around them and have something
    /// else now. Around every item that is not one of `first` they are the same, so one
    /// of those speaks for all that had the same before. `None` when it is too many.
    async fn beside(
        &mut self,
        site: Box<Site>,
        family: i64,
        (folder, read): (String, ListRead),
        first: ListRead,
    ) -> Result<(Box<Site>, Option<Vec<i64>>), PublishError> {
        let (mut site, first) = self.first(site, folder.clone(), first).await?;
        let asks = |known: Vec<Known>| {
            let known = known.into_iter();
            known.map(|known| (folder.clone(), read.clone(), known))
        };
        // Who is changed has a new page anyway, or none.
        let changed: Vec<&String> = self.changed.keys().collect();
        let (mut known, one) = self.store.questions_apart(family, &first, &changed).await?;
        if too_many(&known, MOST_ASKED) {
            return Ok((site, None));
        }
        let speaks = one.as_ref().map(|one| one.id);
        known.extend(one);
        let found;
        (site, found) = self.different(site, asks(known).collect()).await?;
        if speaks.is_none_or(|id| !found.contains(&id)) {
            return Ok((site, Some(found)));
        }
        let known = (self.store).all_questions(family, MOST_COMPARED + 1);
        let known = known.await?;
        if too_many(&known, MOST_ASKED) {
            return Ok((site, None));
        }
        let (site, found) = self.different(site, asks(known).collect()).await?;
        Ok((site, Some(found)))
    }

    /// Ids of the items in a list that does not look at what is around it.
    async fn first(
        &mut self,
        site: Box<Site>,
        folder: String,
        read: ListRead,
    ) -> Result<(Box<Site>, Vec<String>), PublishError> {
        let (mut site, found) = self
            .settled(site, move |_, resolvers| {
                let resolver = resolvers.at(&folder);
                if let Some(question) = resolver.question(&read, None) {
                    return Ok(Err(question));
                }
                let items = resolver.shown(&read, None).items;
                Ok(Ok(items.iter().map(|item| item.id.clone()).collect()))
            })
            .await?;
        let ids = match found {
            Ok(ids) => ids,
            Err(question) => {
                let mut answers = site.answers(&[question]).await?;
                answers.pop().map(|answer| answer.ids).unwrap_or_default()
            }
        };
        Ok((site, ids))
    }

    /// Those of these questions that have another answer now.
    async fn different(
        &mut self,
        mut site: Box<Site>,
        all: Vec<Question>,
    ) -> Result<(Box<Site>, Vec<i64>), PublishError> {
        if all.is_empty() {
            return Ok((site, Vec::new()));
        }
        let all = Arc::new(all);
        let questions = all.clone();
        let found;
        (site, found) = self
            .settled(site, move |_, resolvers| {
                let each = questions.iter().map(|(folder, read, known)| {
                    let resolver = resolvers.at(folder);
                    let around = known.current.as_ref().map(|id| resolver.item(id));
                    // The page around it goes as well.
                    let around = match around {
                        Some(None) => return Found::Got(known.got.clone()),
                        around => around.flatten(),
                    };
                    let read = ListRead {
                        page: known.page,
                        ..read.clone()
                    };
                    if let Some(question) = resolver.question(&read, around) {
                        return Found::Asks(question);
                    }
                    let seen = resolver.shown(&read, around);
                    let around = around.map(|c| (c.collection, &*c.item.id));
                    Found::Got(Asked::of(folder, &read, around, &seen).got)
                });
                Ok(each.collect::<Vec<Found>>())
            })
            .await?;
        // Which items a page has is known without what they say, and most pages
        // have the same as before.
        let asks = found.iter().filter_map(|found| match found {
            Found::Asks(question) => Some(question.clone()),
            Found::Got(_) => None,
        });
        let asks: Vec<_> = asks.collect();
        let mut there = site.answers(&asks).await?.into_iter();
        let mut answers = Vec::with_capacity(all.len());
        for (found, (_, read, known)) in found.into_iter().zip(all.iter()) {
            let answer = match found {
                Found::Got(got) => {
                    answers.push(got);
                    continue;
                }
                Found::Asks(_) => there.next().unwrap_or_default(),
            };
            let own = |s: &&Shape| s.collection.slug == read.collection;
            let sort = site.schema.iter().find(own);
            let sort = sort.map_or(&[][..], |s| &s.collection.settings.sort);
            let read = ListRead {
                page: known.page,
                ..read.clone()
            };
            let about = read.about(answer.total, sort);
            answers.push(Asked::got(about, answer.ids.iter().map(String::as_str)));
        }
        let others = all.iter().zip(answers);
        let others = others.filter(|((_, _, known), got)| known.got != *got);
        let others = others.map(|((_, _, known), _)| known.id).collect();
        Ok((site, others))
    }

    /// Do `work` until nothing is missing for it.
    async fn settled<T: Send + 'static>(
        &mut self,
        mut site: Box<Site>,
        work: impl Fn(&Site, &Resolvers<'_>) -> Result<T, PublishError> + Send + Sync + 'static,
    ) -> Result<(Box<Site>, T), PublishError> {
        let work = Arc::new(work);
        loop {
            let work = work.clone();
            let (done, gaps, links);
            (site, done, gaps, links) = blocking(move || {
                let resolvers = site.resolvers();
                let done = work(&site, &resolvers)?;
                let mut gaps = Gaps::default();
                for resolver in resolvers.all() {
                    let found = resolver.gaps();
                    gaps.items.extend(found.items);
                    gaps.lists.extend(found.lists);
                }
                drop(resolvers);
                let links = site.leads.as_ref().map(|leads| {
                    let mut asked = leads.asked.lock().unwrap_or_else(PoisonError::into_inner);
                    std::mem::take(&mut *asked)
                });
                Ok((site, done, gaps, links.unwrap_or_default()))
            })
            .await?;
            let mut gaps = gaps;
            if let Some(stock) = &site.stock {
                gaps.items.retain(|id| !stock.asked.contains(id));
            }
            if gaps.items.is_empty() && gaps.lists.is_empty() && links.is_empty() {
                return Ok((site, done));
            }
            if !links.is_empty() {
                let found = self.led(&links).await?;
                if let Some(leads) = &mut site.leads {
                    leads.known.extend(found);
                }
            }
            if !gaps.items.is_empty() || !gaps.lists.is_empty() {
                site = more(site, gaps).await?;
            }
        }
    }

    /// Make the rooms of the search box again that the changed pages are in, or were.
    /// `found` is what those pages were found by. `None` when all rooms are to be made.
    fn rooms(
        &mut self,
        build: &Build<'_>,
        now: &mut Now,
        found: &HashMap<String, String>,
        gone: &HashSet<&String>,
        places: &[String],
        old: &mut BuildId,
    ) -> Result<Option<Rooms>, PublishError> {
        let wait = tokio::runtime::Handle::current();
        // Whether somebody finds it now, by the path.
        let mut changed: BTreeMap<String, bool> = BTreeMap::new();
        for (path, page) in now.cache.pages.iter() {
            let key = lookup::key(&page.meta).filter(|_| !gone.contains(path));
            if key.as_ref() != found.get(path) {
                changed.insert(path.clone(), key.is_some());
            }
        }
        if changed.is_empty() {
            return Ok(Some(Rooms::default()));
        }
        let folder_of = |path: &str| {
            let language = build.site.render.language_at(path);
            language.map_or("", |language| &*language.folder)
        };
        let sizes = wait.block_on(self.store.room_sizes())?;
        let mut before: BTreeMap<&str, BTreeMap<usize, Kept>> = BTreeMap::new();
        for folder in build.site.folders() {
            let here = changed.iter();
            let here = here.filter(|(path, _)| folder_of(path) == folder);
            let here: Vec<(&String, bool)> = here.map(|(path, is)| (path, *is)).collect();
            if here.is_empty() {
                continue;
            }
            let own = sizes.iter().filter(|(own, _, _)| own == folder);
            let own: Vec<i64> = own.map(|(_, _, pages)| *pages).collect();
            let went = here.iter().filter(|(path, _)| found.contains_key(*path));
            let came = here.iter().filter(|(_, is_there)| *is_there);
            let pages = own.iter().sum::<i64>() as usize + came.count() - went.count();
            let many = own.len();
            if gesso_render::rooms(pages) != many {
                return Ok(None);
            }
            let numbers = here.iter().map(|(path, _)| room_of(path, many)).collect();
            let kept = wait.block_on(self.store.rooms(folder, &numbers))?;
            if kept.len() != numbers.len() {
                return Ok(None);
            }
            before.insert(folder, kept);
        }
        let mut all: BTreeMap<String, Vec<Files>> = wait.block_on(self.store.room_files())?;

        // Pages come first, and then the collections one after the other.
        let mut paths: BTreeMap<(&str, usize), Vec<String>> = BTreeMap::new();
        for (folder, kept) in &before {
            for (nr, kept) in kept {
                let same = kept.pages.iter().map(|(path, _)| path);
                let same = same.filter(|path| !changed.contains_key(*path)).cloned();
                paths.insert((folder, *nr), same.collect());
            }
        }
        for path in changed.iter().filter(|(_, is_there)| **is_there) {
            let folder = folder_of(path.0);
            let many = all.get(folder).map_or(1, Vec::len);
            paths
                .entry((folder, room_of(path.0, many)))
                .or_default()
                .push(path.0.clone());
        }
        let there: BTreeSet<String> = paths.values().flatten().cloned().collect();
        let titles = wait.block_on(self.store.titles(&there))?;
        let mut is_page: HashSet<String> = titles.into_iter().map(|(path, _)| path).collect();
        for (path, page) in now.cache.pages.iter() {
            if let Some(beside) = &page.beside {
                match beside.title.is_some() {
                    true => drop(is_page.insert(path.clone())),
                    false => drop(is_page.remove(path)),
                }
            }
        }
        let routes = build.site.schema.iter().filter_map(|shape| {
            let nr = places.iter().position(|id| *id == shape.collection.id)?;
            Some((shape.collection.route.as_deref()?, nr))
        });
        let routes: HashMap<&str, usize> = routes.collect();
        let place = |path: &str| {
            let route = path.rsplit_once('/').map_or("", |(route, _)| route);
            let route = match folder_of(path) {
                "" => route,
                folder => route[folder.len().min(route.len())..].trim_start_matches('/'),
            };
            let of_item = routes.get(route).filter(|_| !is_page.contains(path));
            of_item.copied().unwrap_or_default()
        };
        for paths in paths.values_mut() {
            paths.sort_by_cached_key(|path| (place(path), path.clone()));
        }
        let others = there
            .iter()
            .filter(|path| !now.cache.pages.contains_key(*path));
        let others: Vec<&String> = others.collect();
        let others = wait.block_on(self.store.entries(&others))?;

        let old_ones = before.values().flat_map(BTreeMap::values);
        let mut known: Vec<String> = old_ones.flat_map(|kept| kept.files.files()).collect();
        let lists = before.keys().map(|folder| lookup::list_of(folder));
        known.extend(lists);
        wait.block_on(know(&mut self.store, &known, now, old))?;
        let mut metas: BTreeMap<&str, BTreeMap<usize, Vec<&PageMeta>>> = BTreeMap::new();
        for ((folder, nr), paths) in &paths {
            let own = paths.iter();
            let own = own.map(|path| now.cache.pages.get(path).or_else(|| others.get(path)));
            let Some(own) = own.map(|page| Some(&page?.meta)).collect() else {
                return Ok(None);
            };
            metas.entry(folder).or_default().insert(*nr, own);
        }
        let mut rooms = Rooms::default();
        let mut lists: BTreeSet<String> = BTreeSet::new();
        for (folder, before) in &before {
            let Some(made) = build.change_rooms(now, before, &metas[folder])? else {
                return Ok(None);
            };
            let Some(all) = all.get_mut(*folder) else {
                return Ok(None);
            };
            for (nr, kept, files) in made {
                all[nr] = kept.files.clone();
                rooms.files.extend(files);
                rooms.kept.push(((*folder).to_owned(), nr, kept));
            }
            let list = lookup_list(&all.iter().collect::<Vec<_>>());
            let list = Other::new(lookup::list_of(folder), list.into_bytes());
            lists.insert(list.rel.clone());
            rooms.files.push(list);
        }
        // The same words in two languages are one file, and it can be there already.
        let new = rooms.files.iter().map(|file| file.rel.clone());
        let new = new.filter(|rel| !now.cache.others.contains_key(rel));
        let new: BTreeSet<String> = new.collect();
        let new: Vec<String> = new.into_iter().collect();
        wait.block_on(know(&mut self.store, &new, now, old))?;
        let still = all.values().flatten().flat_map(Files::files);
        let still: HashSet<String> = still.chain(lists).collect();
        known.retain(|rel| !still.contains(rel));
        known.sort_unstable();
        known.dedup();
        rooms.away = known;
        let mut seen: HashSet<String> = HashSet::new();
        rooms.files.retain(|file| seen.insert(file.rel.clone()));
        Ok(Some(rooms))
    }

    /// Whether an old address has its file where a further page of a list comes or
    /// goes. Nobody claims those addresses, so an import can have brought one.
    async fn numbered_meet_old(
        &mut self,
        now: &Now,
        gone: &[String],
        before: &HashSet<String>,
    ) -> Result<bool, PublishError> {
        let new = now.cache.pages.iter();
        let new = new.filter(|(path, page)| {
            let own = page.beside.as_ref();
            own.is_some_and(|own| own.nr > 1) && !before.contains(*path)
        });
        let paths = new.map(|(path, _)| path).chain(gone);
        let sources = paths.flat_map(|path| [path.clone(), page_file(path)]);
        let sources: Vec<String> = sources.collect();
        Ok(!self.store.moved(&sources).await?.is_empty())
    }

    /// Where these links lead: as the last publish had it, or when an old address
    /// came or went since, as it is now.
    async fn led(
        &mut self,
        links: &BTreeSet<String>,
    ) -> Result<Vec<(String, Option<String>)>, PublishError> {
        if let Some(moved) = &self.moved {
            let to = |link: &String| moved.now.get(&Address::parse(link).ok()?).cloned();
            return Ok(links.iter().map(|link| (link.clone(), to(link))).collect());
        }
        let source = |link: &String| Address::parse(link).ok().map(|source| source.text());
        let sources: Vec<String> = links.iter().filter_map(source).collect();
        let moved = self.store.moved(&sources).await?;
        let to = |link: &String| moved.get(&source(link)?).cloned();
        Ok(links.iter().map(|link| (link.clone(), to(link))).collect())
    }

    /// Read what is on the pages and in the files around them, and make those
    /// files. `None` when one of the pages is of nothing.
    async fn fill(
        &mut self,
        mut site: Box<Site>,
        looks: &Arc<BTreeMap<String, Look>>,
        rows: &Arc<Vec<Row>>,
        before: &Arc<HashMap<String, PageEntry>>,
    ) -> Result<Option<(Box<Site>, Vec<Other>)>, PublishError> {
        let main = site.render.feeds.iter().map(|link| ("", &link.route));
        let others = site.voices.all.iter().flat_map(|voice| {
            let feeds = voice.render.feeds.iter();
            feeds.map(move |link| (voice.folder.as_str(), &link.route))
        });
        let feeds = main.chain(others).map(|(folder, route)| {
            let own = route.strip_prefix(folder).unwrap_or(route);
            let own = own.trim_start_matches('/').to_owned();
            (folder.to_owned(), own)
        });
        let feeds: Vec<(String, String)> = feeds.collect();
        for (folder, route) in feeds {
            let own = |s: &&Shape| s.collection.route.as_ref() == Some(&route);
            let Some(shape) = site.schema.iter().find(own) else {
                return Ok(None);
            };
            let id = shape.collection.id.clone();
            let tongue = site.voices.tongue(&folder);
            let shape = shape.clone();
            // Some of the newest can ask not to be found. How many entries the
            // feed has says nothing: older posts are there for other reasons.
            let mut newest = FEED_ENTRIES;
            loop {
                let stretch = Stretch {
                    oldest: false,
                    after: None,
                    skip: 0,
                    most: newest,
                };
                let mut conn = site.library.conn().await?;
                let speaks = speaks(tongue.as_ref(), &shape);
                let dates = glance::dates(&mut conn, &id, Version::Live, speaks, stretch).await?;
                drop(conn);
                let items: BTreeSet<String> = dates.into_iter().map(|date| date.id).collect();
                let gaps = Gaps {
                    items: items.clone(),
                    ..Gaps::default()
                };
                site = more(site, gaps).await?;
                let ids = items.iter().map(String::as_str).collect();
                if items.len() < newest || site.fed(&route, &ids) >= FEED_ENTRIES {
                    break;
                }
                newest *= 4;
            }
        }
        let (looks, rows, before) = (looks.clone(), rows.clone(), before.clone());
        let (site, made) = self
            .settled(site, move |site, resolvers| {
                let looks: Vec<_> = looks.iter().collect();
                let there = super::parallel_each(&looks, |(first, look)| {
                    let row = rows.iter().find(|row| row.row.id == look.owner);
                    site.look_at(first, look, row, &before, resolvers)
                });
                for there in there {
                    if !there? {
                        return Ok(None);
                    }
                }
                Ok(Some(site.around(resolvers)?))
            })
            .await?;
        Ok(made.map(|around| (site, around)))
    }

    /// Write the pages to the store, and make the sitemap, or one for each language,
    /// and the other files that list all pages. What they say of the pages that did
    /// not change is there. `Self::make` commits.
    async fn note_pages(
        &mut self,
        now: &Now,
        site: &Site,
        places: &[String],
    ) -> Result<Vec<Other>, PublishError> {
        self.store.begin().await?;
        self.store.write_pages(&now.cache).await?;
        let maps = if site.render.base_url.is_empty() {
            Vec::new()
        } else if site.voices.several() {
            sitemap_files_of(&site.render, &self.store.mapped_pages(places).await?)
        } else {
            let entries = self.store.sitemap(places).await?;
            vec![(SITEMAP.to_owned(), sitemap_of(&entries))]
        };
        let maps = maps.into_iter();
        let maps = maps.map(|(rel, map)| Other::new(rel, map.into_bytes()));
        let mut maps: Vec<Other> = maps.collect();
        if !site.list_names().is_empty() {
            maps.extend(site.list_files(self.store.listed().await?));
        }
        Ok(maps)
    }

    /// Make the pages and put them online. `None` when it is not certain after
    /// all; nothing has been written then.
    fn make(
        &mut self,
        site: &Site,
        rows: &[Row],
        plan: Plan,
        (root, seen): (&Path, String),
        about: &PublishReport,
        online: &mut Option<Box<dyn FnOnce(PublishReport) + Send>>,
    ) -> Result<Option<PublishReport>, PublishError> {
        let wait = tokio::runtime::Handle::current();
        let Some(mut id) = BuildId::parse(&self.build) else {
            return no("the build was made by another version");
        };
        let resolvers = site.resolvers();
        let hashes = Hashes::of_site(site);
        let mut sources = site.sources(rows, &hashes);
        sources.retain(|source| plan.looks.contains_key(&source.path));
        if sources.len() != plan.looks.len() {
            return no("a page is not one of the site");
        }
        let build = Build {
            site,
            resolvers: &resolvers,
            sources,
            moved: redirects::Map::new(),
            hashes,
            root,
            cache: None,
            max_bytes: None,
            swap: false,
            seen: seen.clone(),
        };

        let mut others = plan.around;
        let folders: Vec<&str> = site.folders().skip(1).collect();
        let outside = wait.block_on(self.store.outside(plan.before.keys(), &folders))?;
        let mut names: Vec<String> = self.whole.named.clone();
        names.push(SITEMAP.to_owned());
        names.extend(sitemap_names(&site.render));
        let lists = site.list_names();
        names.extend(lists.iter().cloned());
        names.extend(others.iter().map(|other| other.rel.clone()));
        let mut media: Vec<&str> = site.media.names().into_iter().collect();
        media.extend(plan.lost.iter().map(String::as_str));
        let pages = plan.before.keys().map(|path| page_file(path));
        let lost = plan.lost.iter().map(|name| format!("media/{name}"));
        let copies: Vec<String> = (pages.chain(names.iter().cloned()).chain(lost.clone()))
            .flat_map(|rel| precompress::names(&rel).collect::<Vec<_>>())
            .collect();
        let cache = Cache {
            build: self.build.clone(),
            media: wait.block_on(self.store.media(&media))?,
            others: Table::stored(wait.block_on(self.store.others(&names))?),
            packed: Table::stored(wait.block_on(self.store.packed(&copies))?),
            pages: Table::stored(plan.before),
            stored: true,
            part: true,
            ..Cache::default()
        };
        let mut old = cache.sum();
        let before: HashSet<String> = cache.pages.keys().cloned().collect();
        let found = cache.pages.iter().filter(|_| site.render.lookup);
        let found = found.map(|(path, page)| Some((path.clone(), lookup::key(&page.meta)?)));
        let found: HashMap<String, String> = found.flatten().collect();
        let nothing = Survey::default();
        let known = build.sources.iter().map(|source| {
            let look = &plan.looks[&source.path];
            let still = |nr: u32| {
                let entry = cache.pages.get(&page_path(&source.path, nr));
                !look.numbers.contains(&nr)
                    || entry.is_some_and(|entry| build.still(source, entry, &nothing))
            };
            (1..=look.pages).map(still).collect()
        });
        let known: Vec<Vec<bool>> = known.collect();
        let mut now = Now {
            known,
            cache,
            survey: nothing,
            staging: Staging {
                dir: out_dir::stage(root)?,
                room: Room::default(),
            },
            said: super::lookup::Said::new(root),
            rendered: 0,
            touched: false,
            over: Default::default(),
            bare: Vec::new(),
            stops: 0,
        };
        let now = &mut now;

        let all = 0..build.sources.len();
        let first = all
            .clone()
            .filter(|at| now.known[*at].first() != Some(&true));
        let first: Vec<(usize, u32)> = first.map(|at| (at, 1)).collect();
        let mut fresh = build.render(now, &first)?;
        let mut more = Vec::new();
        let mut gone: Vec<String> = plan.gone;
        for at in all {
            more.extend(build.rest(now, at).into_iter().map(|(nr, _)| (at, nr)));
            let path = &build.sources[at].path;
            let last = now.cache.pages.get(path).map_or(1, |first| first.pages);
            gone.extend((last + 1..=plan.looks[path].pages).map(|nr| page_path(path, nr)));
        }
        fresh.extend(build.render(now, &more)?);
        if gone.iter().any(|path| !now.cache.pages.contains_key(path)) {
            return no("a list is much shorter");
        }
        let asked = |leads: &super::site::Leads| {
            let asked = leads.asked.lock().unwrap_or_else(PoisonError::into_inner);
            !asked.is_empty()
        };
        // Something that was asked for and is not there is offline.
        let is_known = |id: &String| {
            let stock = site.stock.as_ref();
            stock.is_some_and(|stock| stock.asked.contains(id))
        };
        let mut gaps = resolvers.all().map(gesso_render::Resolver::gaps);
        if gaps.any(|gaps| !gaps.items.iter().all(is_known) || !gaps.lists.is_empty())
            || site.leads.as_ref().is_some_and(asked)
        {
            return no("something was missing on a page");
        }

        let is_gone: HashSet<&String> = gone.iter().collect();
        let live = now
            .cache
            .pages
            .iter()
            .filter(|(path, _)| !is_gone.contains(path));
        let outside = live
            .map(|(path, page)| (path.clone(), page.meta.outside.clone()))
            .chain(outside);
        // Of the address counts only the language.
        let metas: Vec<PageMeta> = outside
            .map(|(slug, outside)| PageMeta {
                slug,
                outside,
                ..PageMeta::default()
            })
            .collect();
        let Some(documents) = self.whole.documents.after(&site.media, &plan.lost) else {
            return no("many documents went, and there are others");
        };
        others.extend(site.host(&metas, &documents)?);
        let mut named: Vec<String> = others.iter().map(|other| other.rel.clone()).collect();
        named.sort_unstable();
        if named != self.whole.named {
            return no("a file comes or goes with a page");
        }
        let mut leavers = Vec::new();
        if let Some(moved) = &self.moved {
            let Some((more, gone)) =
                wait.block_on(stand_ins(&mut self.store, moved, &is_gone, now, &mut old))?
            else {
                return no("a page has the name of an old address, but for its capitals");
            };
            others.extend(more);
            leavers = gone;
        } else if wait.block_on(self.numbered_meet_old(now, &gone, &before))? {
            return no("a list has a page more or less where an old address is");
        }
        let mut rooms = Rooms::default();
        if site.render.lookup {
            let changed = self.rooms(&build, now, &found, &is_gone, &plan.places, &mut old);
            let Some(changed) = changed? else {
                return no("the files of the search box are to be made again");
            };
            rooms = changed;
        }
        let there: HashSet<String> = now.cache.media.keys().cloned().collect();
        let (media, new) =
            (site.media).place(&now.cache.media, |name| there.contains(name), &now.staging)?;

        // From here on the folder is written to, in the order of a build of
        // everything.
        let new = new.into_iter().map(|name| super::steps::Fresh {
            bytes: media[&name].len(),
            rel: format!("media/{name}"),
            new: true,
        });
        let mut files: Vec<_> = new.collect();
        now.cache.media.extend(media.clone());
        let both = build.for_both(&others)?;
        let to_write = others.iter().map(|other| match &both {
            Some(both) if both.rel == other.rel => both,
            _ => other,
        });
        files.extend(build.write_others(now, to_write)?);
        files.extend(build.write_others(now, rooms.files.iter())?);
        // The list goes after the files that it names.
        files.sort_by_key(|file| match &*file.rel {
            crate::site::INFO => 0,
            rel if rel.ends_with(LOOKUP_FILE) => 2,
            _ => 1,
        });
        files.extend(fresh);
        for path in &gone {
            now.cache.pages.remove(path);
        }
        let grown = build.sources.iter().map(|source| {
            let pages = (now.cache.pages)
                .get(&source.path)
                .map_or(0, |first| first.pages);
            pages.saturating_sub(plan.looks[&source.path].pages) as usize
        });
        let grown: usize = grown.sum();
        let pages = (self.whole.pages + grown).saturating_sub(gone.len());
        // What lists say of a page in their words goes together with the page.
        let follow = pages > LARGE && (gone.is_empty() || lists.is_empty());
        let mut maps = Vec::new();
        if !follow {
            maps = wait.block_on(self.note_pages(now, site, &plan.places))?;
            files.extend(build.write_others(now, maps.iter())?);
        }
        build.apply(now, files, Copies::Next)?;
        // A page can be there instead by now.
        for rel in &leavers {
            now.cache.others.remove(rel);
        }
        let taken: HashSet<String> = now.cache.pages.keys().map(|path| page_file(path)).collect();
        leavers.retain(|rel| !taken.contains(rel));
        for name in &plan.lost {
            now.cache.media.remove(name);
        }
        for rel in &rooms.away {
            now.cache.others.remove(rel);
        }
        let mut away: Vec<String> = gone.iter().map(|path| page_file(path)).collect();
        away.extend(leavers.into_iter().chain(lost).chain(rooms.away));
        build.remove(now, away)?;

        // What follows is the sitemap of a large site and what else lists its pages,
        // the policy without what the old pages needed, the compressed copies, and
        // what the next publish goes by.
        if now.touched {
            if let Some(online) = online.take() {
                let first = report(pages, now.rendered, true, Vec::new());
                online(about.clone().with(first));
            }
        }
        if follow {
            maps = wait.block_on(self.note_pages(now, site, &plan.places))?;
        }
        // That of a language comes with its first page and goes with its last one.
        let mut old_maps: Vec<String> = sitemap_names(&site.render).collect();
        old_maps.retain(|rel| {
            now.cache.others.contains_key(rel) && maps.iter().all(|map| map.rel != *rel)
        });
        others.extend(maps);
        let files = build.write_others(now, others.iter())?;
        build.apply(now, files, Copies::Now)?;
        for rel in &old_maps {
            now.cache.others.remove(rel);
        }
        build.remove(now, old_maps)?;

        id.swap(old, now.cache.sum());
        let id = id.text();
        let changed = now.touched || id != self.build;
        if changed {
            out_dir::write_manifest(&now.staging.dir, &id)?;
            let staged: PathBuf = now.staging.dir.join(out_dir::MANIFEST);
            build.put_manifest(now, &staged)?;
        }
        let mut missing: BTreeSet<String> = self.whole.missing.iter().cloned().collect();
        missing.extend(site.media.absent.iter().cloned());
        let moved = self.moved.take();
        let whole = Whole {
            seen,
            moved: match &moved {
                Some(moved) => {
                    let pairs = moved.now.iter().map(|(from, to)| (from.text(), to));
                    super::steps::hash_pairs(pairs)
                }
                None => self.whole.moved.clone(),
            },
            missing: missing.into_iter().collect(),
            ties: hash_ties(&site.voices.ties()),
            pages,
            documents,
            // Not a hash of all of them any more.
            brings: String::new(),
            ..self.whole.clone()
        };
        let noted = wait.block_on(async {
            let ids: Vec<&String> = self.changed.keys().collect();
            self.store.write_brings(&site.brings, &ids).await?;
            self.store.write_files(&now.cache).await?;
            self.store.drop_copies(&plan.lost).await?;
            self.store.write_rooms(&rooms.kept).await?;
            self.store.write_ties(&self.ties).await?;
            if let Some(moved) = &moved {
                self.store.write_moved(&moved.other).await?;
            }
            self.store.finish(&id, &whole).await
        });
        if let Err(error) = noted {
            tracing::warn!(%error, "could not save the publish cache");
        }
        out_dir::end(root)?;
        let done = report(pages, now.rendered, changed, Vec::new());
        Ok(Some(about.clone().with(done)))
    }
}

/// What changes in the files of the search box.
#[derive(Default)]
struct Rooms {
    files: Vec<Other>,
    away: Vec<String>,
    /// With the folder of its language, and its number there.
    kept: Vec<(String, usize, Kept)>,
}

/// The files that stand in for old addresses, as far as they are new or different,
/// and the names of those that go. What the folder has of both is in `now` then, and
/// added to `old`. `None` when a disk can take one of them for something else.
async fn stand_ins(
    store: &mut Store,
    moved: &Moved,
    gone: &HashSet<&String>,
    now: &mut Now,
    old: &mut BuildId,
) -> Result<Option<(Vec<Other>, Vec<String>)>, PublishError> {
    let mut live = store.paths().await?;
    live.extend(now.cache.pages.keys().cloned());
    live.retain(|path| !gone.contains(path));
    let live = live.iter().map(String::as_str).collect();
    let there = store.all_others().await?;
    // A page says where the address leads, and nothing else. Two addresses can have
    // the same file, and then the other one can have it now.
    let others = moved.other.keys();
    let others = others.filter_map(|from| redirects::page_at(&redirects::source_of(from)?));
    let others: HashSet<String> = others.collect();
    let files = redirects::files_but(&moved.now, &live, |rel| {
        there.contains_key(rel) && !others.contains(rel)
    });
    let mut names: HashSet<String> = HashSet::new();
    let mut new = Vec::new();
    for (rel, text) in files {
        names.insert(rel.clone());
        let file = text.map(|text| Other::new(rel, text.into_bytes()));
        new.extend(file.filter(|file| there.get(&file.rel) != Some(&file.hash)));
    }
    let old_ones = moved.before.iter();
    let away = old_ones.filter(|rel| there.contains_key(*rel) && !names.contains(*rel));
    let away: Vec<String> = away.cloned().collect();
    let known: Vec<String> = new.iter().map(|file| file.rel.clone()).collect();
    let known: Vec<String> = known.into_iter().chain(away.iter().cloned()).collect();
    let mut moving = known
        .iter()
        .filter(|rel| !there.contains_key(*rel) || !names.contains(*rel));
    if moving.any(|rel| rel.bytes().any(|b| b.is_ascii_uppercase())) {
        return Ok(None);
    }
    know(store, &known, now, old).await?;
    Ok(Some((new, away)))
}

/// Tell `now` what the folder has of these files, and add them to `old`.
async fn know(
    store: &mut Store,
    names: &[String],
    now: &mut Now,
    old: &mut BuildId,
) -> Result<(), PublishError> {
    let own = Cache {
        others: Table::stored(store.others(names).await?),
        ..Cache::default()
    };
    old.join(own.sum());
    now.cache.others.know(own.others.take());
    let copies: Vec<String> = (names.iter())
        .flat_map(|rel| precompress::names(rel).collect::<Vec<_>>())
        .collect();
    now.cache.packed.know(store.packed(&copies).await?);
    Ok(())
}

impl Site {
    /// Put pages of one source together, and look where their links lead. False
    /// when nothing is there for them.
    fn look_at(
        &self,
        first: &str,
        look: &Look,
        row: Option<&Row>,
        before: &HashMap<String, PageEntry>,
        resolvers: &Resolvers<'_>,
    ) -> Result<bool, PublishError> {
        let what = match look.is_item {
            true => self.find(&look.owner).map(What::Item),
            false => row.map(What::Page),
        };
        let Some(what) = what else {
            return Ok(false);
        };
        let resolver = resolvers.at(first);
        let mut numbers = look.numbers.clone();
        while let Some(number) = numbers.pop_first() {
            let mut filled = self.page(&what, first, number, resolver)?;
            self.lead(&mut filled, first);
            if let Some(before) = before.get(&page_path(first, number)) {
                self.with_links(String::new(), &before.reads.links, first);
            }
            if number == 1 {
                let pages = filled.pages;
                if pages > look.pages + 2 + MOST_ASKED as u32 {
                    return Ok(false);
                }
                numbers.extend(look.pages.max(1) + 1..=pages);
            }
        }
        Ok(true)
    }
}

/// What [`Short::tied`] finds.
#[derive(Default)]
struct Tied {
    /// Pages that can lead to another one now.
    paths: BTreeSet<String>,
    /// Ids of all in a group that has others now.
    items: BTreeSet<String>,
}

/// A list that is asked again, with the folder of its language.
type Question = (String, ListRead, Known);

/// What is known of a [`Question`] at first.
enum Found {
    /// [`Asked::got`].
    Got(String),
    /// What the database has to say.
    Asks(gesso_render::Question),
}

/// Whether too much is to be looked at for these pages of one list. `around`: of how
/// many items at most, when it is another list around each.
fn too_many(known: &[Known], around: usize) -> bool {
    let currents = known.iter().filter_map(|known| known.current.as_deref());
    let currents: HashSet<&str> = currents.collect();
    currents.len() > around || known.len() > MOST_COMPARED
}

/// Which items a list of this collection shows in this language.
fn speaks<'t>(tongue: Option<&'t Tongue>, shape: &Shape) -> Option<Speaks<'t>> {
    tongue.map(|tongue| Speaks {
        lang: &tongue.lang,
        folder: &tongue.folder,
        falls_back: shape.collection.route.is_none(),
    })
}

/// A list of what points at an item, over pages by their dates.
struct Led {
    family: i64,
    /// Of its language, empty for the main one.
    folder: String,
    read: ListRead,
    /// Id of that item.
    to: String,
    /// Where the changed items are among them, or were.
    places: Vec<Date>,
}

impl Led {
    fn id(&self, page: u32) -> i64 {
        Asked::id(self.family, page, Some(&self.to))
    }

    fn shape<'s>(&self, site: &'s Site) -> Option<&'s Shape> {
        let mut all = site.schema.iter();
        all.find(|shape| shape.collection.slug == self.read.collection)
    }

    /// The first page, and those around these places.
    async fn near(&self, site: &Site) -> Result<BTreeSet<u32>, PublishError> {
        let mut out = BTreeSet::from([1]);
        let linked = |shape| linked(shape, &self.read.list, Some(&self.to));
        let Some((shape, linked)) = self.shape(site).and_then(|s| Some((s, linked(s)?))) else {
            return Ok(out);
        };
        let id = &shape.collection.id;
        let naming = match site.voices.tongue(&self.folder) {
            Some(tongue) => Some(site.naming(shape, linked, &tongue).await?),
            None => None,
        };
        let total = match &naming {
            Some(dates) => dates.len(),
            None => site.live(id, Some(linked), None).await?,
        };
        let mut conn = site.library.conn().await?;
        let per_page = self.read.list.per_page.unwrap_or(1).max(1) as usize;
        for place in &self.places {
            let newer = match &naming {
                Some(dates) => dates.partition_point(|date| date > place),
                None => glance::newer_linked(&mut conn, id, linked, place).await?,
            };
            // The second page has the oldest ones. Whether the item itself is
            // among them makes a difference of one.
            let older = total.saturating_sub(newer) / per_page;
            let page = u32::try_from(older).unwrap_or(u32::MAX - 3);
            out.extend(page.max(1)..=page + 3);
        }
        Ok(out)
    }
}

/// The items whose list of what points at them has this changed one, on a site with
/// several languages. `None` when it came to one of them, left one, or has another
/// date, and so another place there.
async fn stays_in(
    store: &mut Store,
    site: &Site,
    (family, key): (i64, &str),
    (id, was): (&String, &[Option<i64>]),
) -> Result<Option<Vec<String>>, PublishError> {
    let Some(now) = site.find(id) else {
        return Ok(None);
    };
    let date = Some(now.item.published_ms);
    if was.is_empty() || was.iter().any(|was| *was != date) {
        return Ok(None);
    }
    let main = |id| site.voices.main_id(id);
    let to: BTreeSet<&str> = match now.item.data.get(key) {
        Some(FieldValue::Ref(id)) => BTreeSet::from([main(id)]),
        Some(FieldValue::Refs(ids)) => ids.iter().map(|id| main(id)).collect(),
        _ => BTreeSet::new(),
    };
    let own = BTreeSet::from([id.clone()]);
    let lists = store.currents_showing(family, &own, MOST_LED + 1).await?;
    let before: BTreeSet<&str> = lists.iter().map(|id| main(id)).collect();
    Ok((before == to).then_some(lists))
}

fn kind(shape: &Shape, read: &ListRead) -> Kind {
    let list = &read.list;
    let sort = match list.sort.is_empty() {
        true => &shape.collection.settings.sort,
        false => &list.sort,
    };
    let is_date = |field: &str| field == "$published_at";
    let by_date = sort.len() < 2 && sort.iter().all(|key| is_date(&key.field));
    let newest = sort.iter().all(|key| key.dir == Dir::Desc);
    let stream = by_date && newest && list.per_page.is_some() && list.limit.is_none();
    if by_date && list.filter.is_empty() {
        return Kind::Dates { stream };
    }
    if let Some(all) = besides(read) {
        return Kind::Besides(Box::new(all));
    }
    // What is before its first item is on no page.
    if list.offset.unwrap_or(0) > 0 {
        return Kind::Other;
    }
    let points = list.filter.iter().find_map(|filter| {
        let own = filter.value.as_str() == Some(CURRENT)
            && matches!(filter.op, FilterOp::Eq | FilterOp::Contains);
        match Source::parse(&filter.field) {
            Some(Source::Field(key)) if own && !list.near => Some(key.to_owned()),
            _ => None,
        }
    });
    let dates = stream && !read.numbered && linked(shape, list, Some("")).is_some();
    points.map_or(Kind::Other, |key| Kind::Pointing { key, dates })
}

/// Pages that are made before the answer, on a site with so many.
pub(super) fn most_of(pages: usize) -> usize {
    (pages / PART).clamp(FEW_PAGES, MOST_PAGES)
}

/// For a list of some items that leaves out the one around it: all items up to the
/// last one that it shows when it has nothing to leave out. Next to an item that is
/// not among those it is always the same.
fn besides(read: &ListRead) -> Option<ListRead> {
    let most = read.enough().filter(|_| !read.list.near)?;
    let is_current = |filter: &Filter| filter.value.as_str() == Some(CURRENT);
    let (own, filter): (Vec<Filter>, Vec<Filter>) =
        read.list.filter.iter().cloned().partition(is_current);
    let leaves_out = |filter: &Filter| filter.field == "$slug" && filter.op == FilterOp::Ne;
    if own.is_empty() || !own.iter().all(leaves_out) {
        return None;
    }
    let mut all = read.clone();
    all.list.filter = filter;
    all.list.offset = None;
    all.list.limit = u32::try_from(most).ok();
    all.list.limit.map(|_| all)
}

/// Slugs of other collections whose items decide what is in a list.
fn refers(shape: &Shape, read: &ListRead) -> Vec<String> {
    let sort = read.list.sort.iter().chain(&shape.collection.settings.sort);
    let fields = sort.map(|key| &key.field);
    // Whether an item points at another one does not depend on what that says.
    let filters = read.list.filter.iter();
    let filters = filters.filter(|filter| filter.value.as_str() != Some(CURRENT));
    let fields = fields.chain(filters.map(|filter| &filter.field));
    let fields = fields.filter_map(|raw| shape.field(Source::parse(raw)?.key()?));
    let slugs = fields.filter_map(|field| field.refers_to());
    slugs.map(str::to_owned).collect()
}

/// Which pages of a list that is counted from its oldest end can be different
/// when something came or went at `places`: those with something as new as that,
/// and the last ones, which know that others follow. `None` when it is too many.
async fn numbers(
    site: &Site,
    shape: &Shape,
    read: &ListRead,
    (to, speaks): (Option<&str>, Option<Speaks<'_>>),
    places: &[Date],
) -> Result<Option<BTreeSet<u32>>, PublishError> {
    let id = &shape.collection.id;
    let per_page = read.list.per_page.unwrap_or(1).max(1) as usize;
    let offset = read.list.offset.unwrap_or(0) as usize;
    let most = offset + per_page * MOST_MOVED;
    let linked = linked(shape, &read.list, to);
    let tongue = speaks.and_then(|speaks| site.voices.tongue(speaks.folder));
    let naming = match (linked, &tongue) {
        (Some(linked), Some(tongue)) => Some(site.naming(shape, linked, tongue).await?),
        _ => None,
    };
    let total = match &naming {
        Some(dates) => dates.len(),
        None => site.live(id, linked, speaks).await?,
    };
    let mut conn = site.library.conn().await?;
    // Most changes are near the newest.
    let mut newer = 0;
    for some in [offset + per_page * MOST_ASKED, most] {
        let stretch = Stretch {
            oldest: false,
            after: None,
            skip: 0,
            most: some,
        };
        let dates = match (&naming, linked) {
            (Some(dates), _) => dates.iter().take(some).cloned().collect(),
            (None, Some(_)) => glance::dates_linked(&mut conn, id, linked, stretch).await?,
            (None, None) => glance::dates(&mut conn, id, Version::Live, speaks, stretch).await?,
        };
        let before = places
            .iter()
            .map(|place| dates.partition_point(|date| date >= place));
        newer = before.max().unwrap_or_default();
        if newer < some {
            break;
        }
    }
    if newer == most {
        return Ok(None);
    }
    let last = total.saturating_sub(offset).div_ceil(per_page).max(1);
    let last = u32::try_from(last).unwrap_or(u32::MAX);
    let mut out = BTreeSet::from([1]);
    for page in (2..=last).rev() {
        let own = ListRead {
            page,
            ..read.clone()
        };
        let (window, _) = own.window(total, &shape.collection.settings.sort);
        if window.start > newer && page + 3 < last {
            break;
        }
        out.insert(page);
    }
    Ok((out.len() <= MOST_MOVED).then_some(out))
}

/// Whether an old address has to do with a page that comes to `path`: it leads to
/// it, is hidden by it, or its file would be in the same place.
async fn in_the_way(way: &Way<'_>, id: &str, path: &str) -> Result<bool, DbError> {
    let is_led = gesso_db::redirects::lead_to(way.pool, &way.found.id, id, path).await?;
    Ok(is_led || !around(way, path).await?.is_empty())
}

/// Whether an old address was hidden by the page at `path`, or has its file near
/// it. That of the item `id` itself, which was there, leads nowhere now.
async fn behind(way: &Way<'_>, id: &str, path: &str) -> Result<bool, DbError> {
    let mut conn = way.pool.acquire().await?;
    let own = gesso_db::redirects::to_in(&mut conn, &way.found.id, id).await?;
    drop(conn);
    let is_own = |source: &String| source == path && own.contains(source);
    Ok(!around(way, path).await?.iter().all(is_own))
}

/// The old addresses at `path`, below it or above it, however they are written.
async fn around(way: &Way<'_>, path: &str) -> Result<Vec<String>, DbError> {
    let own = path.to_lowercase();
    let near = |source: Address| {
        let there = source.path().to_lowercase();
        let hidden = source.hides().unwrap_or_default().to_lowercase();
        let below = |one: &str, other: &str| {
            let rest = one.strip_prefix(other);
            rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        };
        let folder = |path: &str| path.split('/').next().unwrap_or_default().to_owned();
        let (one, other) = (folder(source.path()), folder(path));
        own == hidden
            || below(&own, &there)
            || below(&there, &own)
            || (one != other && one.to_lowercase() == other.to_lowercase())
    };
    let aliases = published::own_aliases(way.pool, &way.found.id).await?;
    let stored = gesso_db::redirects::sources_around(way.pool, &way.found.id, path).await?;
    let all = aliases.into_iter().chain(stored);
    let all = all.filter(|source| source.is_empty() || Address::parse(source).is_ok_and(near));
    Ok(all.collect())
}
