//! What an import would do to a site, worked out before anything is written.
//!
//! The plan only reads the bundle and a snapshot of the site, so it can be
//! shown, changed through [`Choices`] and made again. The same input always
//! gives the same plan.

use super::build::field_key;
use super::bundle::*;
use super::notes::{Note, NoteKind, Origin};
use super::places::Answer;
use super::reading::{self, Reading};
use super::slug::{is_path, percent_decode, slugify, Taken, MAX_PATH_LEN};
use super::{dates, rewrite, Change};
use crate::appearance::MenuEntry;
use gesso_core::content::address::{beside_reserved, served_name, Source, MAX_SOURCE_LEN};
use gesso_core::content::Node;
use gesso_core::zone::Zone;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// Links and items listed one by one. Counts go on.
const MAX_LISTED: usize = 500;

/// What the site has already. The caller fills it from the database.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SiteSnapshot {
    /// When it was taken. Days after this are still to come.
    #[serde(default)]
    pub at: i64,
    /// Where its days begin.
    #[serde(default)]
    pub zone: Zone,
    /// Paths of pages in every state, `""` for the start page.
    pub pages: BTreeSet<String>,
    pub collections: Vec<SiteCollection>,
    /// Addresses that redirect somewhere, as [`Source::text`].
    pub redirects: BTreeSet<String>,
    /// Addresses of drafts and of things in the trash. They make room for
    /// what the old site showed there.
    #[serde(default)]
    pub yielding: BTreeSet<String>,
    /// What earlier imports from the same site brought in and is still there,
    /// by [`BundleCollection::key`], empty for pages, and by the slug or path
    /// in the export.
    #[serde(default)]
    pub known: BTreeMap<String, BTreeMap<String, KnownEntry>>,
    /// `None` in an import that began before this was kept.
    #[serde(default)]
    pub replaces: Option<Replaces>,
    /// Slug of the content type that has the locations of the site.
    #[serde(default)]
    pub locations: Option<String>,
}

/// What an import may take the place of. What people chose after it began
/// stays.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Replaces {
    pub(crate) menu: Vec<MenuEntry>,
    /// The id of the start page.
    pub front: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct KnownEntry {
    /// Slug or path now. Somebody may have changed it.
    pub slug: String,
    /// Key of its collection now, `None` for a page.
    pub now_in: Option<String>,
    /// When it came in.
    pub at: i64,
}

impl SiteSnapshot {
    /// The site once the things at these addresses have others.
    fn without(&self, paths: &BTreeSet<String>) -> Self {
        let mut out = self.clone();
        out.pages.retain(|p| !paths.contains(p));
        for c in &mut out.collections {
            if let Some(route) = &c.route {
                c.slugs.retain(|s| !paths.contains(&format!("{route}/{s}")));
            }
        }
        out
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SiteCollection {
    pub key: String,
    pub name: String,
    /// Path in front of its items. `None` when they have no pages.
    pub route: Option<String>,
    pub fields: Vec<SiteField>,
    /// Slugs of its items in every state.
    pub slugs: BTreeSet<String>,
    /// Whether it has a feed, once the site knows its address.
    #[serde(default)]
    pub has_feed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SiteField {
    pub key: String,
    pub name: String,
    /// `None` for a type imports do not write to.
    pub kind: Option<FieldKind>,
    /// Collection a reference points into.
    pub target: Option<String>,
    pub required: bool,
}

/// What a person decided. Whatever is not named here is worked out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Choices {
    /// By [`BundleCollection::key`].
    pub collections: BTreeMap<String, CollectionChoice>,
    /// By collection and [`FieldSpec::key`].
    pub fields: BTreeMap<String, BTreeMap<String, FieldChoice>>,
    /// Another type than the one the values suggest, by the same keys.
    pub kinds: BTreeMap<String, BTreeMap<String, FieldKind>>,
    /// What people call a new collection, by [`BundleCollection::key`].
    pub names: BTreeMap<String, Names>,
    /// Collections that were public, where the file does not say so.
    pub public: BTreeSet<String>,
    pub on_conflict: OnConflict,
    /// For what an earlier import brought in already.
    pub known: OnKnown,
    pub pages: bool,
    /// Lead the old addresses to the new ones.
    pub redirects: bool,
    /// Give new collections a page for each item and a list of them.
    pub layouts: bool,
    /// Let the start page of the import take the place of the site's own,
    /// which stays under another address.
    pub start_page: bool,
    /// Show the menu of the old site, or one that leads to what was imported,
    /// in a header with the name of the site, and a footer.
    pub menu: bool,
    /// Take over the colours, fonts and sizes of the old site.
    pub look: bool,
    /// Bring in the forms of the old site.
    pub forms: bool,
    pub publish: Publish,
    /// Give what was waiting for its day at the old site the same day here.
    pub schedule: bool,
    /// Hosts nothing is downloaded from.
    pub skip_hosts: BTreeSet<String>,
    /// What is like everywhere else after all, by [`Decision::id`]. The name of
    /// a kind, or `all`, answers for those without an answer of their own.
    pub decisions: BTreeMap<String, Answer>,
    /// The team member behind a writer, by [`Author::slug`].
    pub people: BTreeMap<String, String>,
}

impl Default for Choices {
    fn default() -> Self {
        Self {
            collections: BTreeMap::new(),
            fields: BTreeMap::new(),
            kinds: BTreeMap::new(),
            names: BTreeMap::new(),
            public: BTreeSet::new(),
            on_conflict: OnConflict::default(),
            known: OnKnown::default(),
            pages: true,
            redirects: true,
            layouts: true,
            start_page: false,
            menu: false,
            look: false,
            forms: true,
            publish: Publish::default(),
            schedule: true,
            skip_hosts: BTreeSet::new(),
            decisions: BTreeMap::new(),
            people: BTreeMap::new(),
        }
    }
}

/// Empty for the one that the file suggests.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Names {
    pub name: String,
    pub singular: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Publish {
    /// What was public at the old site is public here.
    #[default]
    AsBefore,
    Drafts,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CollectionChoice {
    Skip,
    /// Into a collection the site has.
    Existing(String),
    /// Into a new one. An empty route means no pages.
    New {
        route: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldChoice {
    Skip,
    /// Into this field of the target collection.
    Existing(String),
    New,
    /// The day the item was published.
    Published,
}

/// For an address that is in use.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnConflict {
    /// Import under a free address.
    #[default]
    Rename,
    /// Leave out what the site has already.
    Skip,
}

/// For something an earlier import brought in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnKnown {
    /// Leave it as it is on the site by now.
    #[default]
    Skip,
    /// Bring it in once more, under another address.
    Copy,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ImportPlan {
    pub format: Format,
    pub site: SiteInfo,
    /// Whether its locations need the add-on for them.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub is_network: bool,
    pub counts: Counts,
    pub collections: Vec<CollectionPlan>,
    pub pages: Vec<PagePlan>,
    /// Pages that list the items of a new collection.
    pub lists: Vec<ListPlan>,
    /// Path of a new start page with the newest posts, when the export has
    /// none of its own.
    pub home: Option<String>,
    /// Whether the import has a start page, or could make one.
    pub can_start: bool,
    /// Whether that page, or the start page of the export, takes the place of
    /// the one the site has.
    pub front: bool,
    /// Whether new collections get a page for each item, and lists.
    pub layouts: bool,
    /// Addresses that were wanted by two.
    pub conflicts: Vec<Conflict>,
    /// Addresses that drafts of the site leave to what was public at the old
    /// one.
    pub aside: Vec<String>,
    /// What an earlier import brought in. Counted also when it comes in once
    /// more.
    pub known: Option<Known>,
    /// Old addresses that lead to the new ones.
    pub redirects: Vec<RedirectPlan>,
    /// Old addresses the site cannot answer. A server in front of it can.
    pub lost: Vec<LostAddress>,
    pub links: LinkPlan,
    pub media: MediaPlan,
    pub comments: Comments,
    /// What could not be taken over as it was.
    pub notes: Vec<Note>,
    /// Old addresses of feeds that lead to the new one.
    pub feeds: Vec<RedirectPlan>,
    /// Old address to new, for [`ImportPlan::resolve`].
    #[serde(skip)]
    moved: Moved,
    /// Keys of [`MediaPlan::files`].
    #[serde(skip)]
    files: BTreeSet<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Known {
    /// Entries and pages. Categories and writers do not count.
    pub entries: usize,
    /// When the latest of them came in.
    pub at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ListPlan {
    /// [`BundleCollection::key`].
    pub collection: String,
    pub path: String,
    pub place: ListPlace,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ListPlace {
    New,
    /// At the end of this imported page, by [`BundlePage::path`].
    Page(String),
    /// Something of the site is there, so no list is made.
    Taken,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Counts {
    pub items: usize,
    pub pages: usize,
    pub published: usize,
    pub drafts: usize,
    pub skipped: usize,
    pub authors: usize,
    pub media: usize,
    pub menus: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CollectionPlan {
    /// [`BundleCollection::key`].
    pub source: String,
    pub name: String,
    /// One of its items.
    pub singular: String,
    pub kind: CollectionKind,
    pub target: CollectionTarget,
    pub route: Option<String>,
    /// [`BundleCollection::is_silent`].
    pub is_silent: bool,
    pub fields: Vec<FieldMapping>,
    /// Required fields of the site's collection that stay empty. Such items
    /// can be drafts but cannot be published.
    pub missing_required: Vec<String>,
    pub items: Vec<ItemPlan>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CollectionTarget {
    Skip,
    Existing(String),
    New(String),
}

impl CollectionTarget {
    pub fn key(&self) -> Option<&str> {
        match self {
            Self::Skip => None,
            Self::Existing(key) | Self::New(key) => Some(key),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FieldMapping {
    pub source: String,
    pub name: String,
    pub kind: FieldKind,
    /// Items that have a value.
    pub filled: usize,
    pub target: FieldTarget,
    /// Types its values can be read as.
    pub kinds: Vec<FieldKind>,
    /// Choices of a `select`.
    pub choices: Vec<String>,
    /// Values that are left out, because they do not fit where they go.
    pub misfits: usize,
    /// Fields of the site's collection that could take the values.
    pub options: Vec<String>,
    /// Whether it can be the day of publication.
    pub can_date: bool,
    #[serde(skip)]
    pub reading: Reading,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldTarget {
    Skip,
    Existing {
        key: String,
        kind: FieldKind,
    },
    New {
        key: String,
        kind: FieldKind,
    },
    /// Its values are the days the items were published.
    Published,
}

impl CollectionPlan {
    /// The dates of an item, as its fields are mapped. A day of publication after
    /// `now` is one that it still waits for.
    pub fn dates(&self, of: &BundleCollection, item: &BundleItem, now: i64) -> Dates {
        let mut out = item.dates;
        let day = self
            .fields
            .iter()
            .find(|f| f.target == FieldTarget::Published);
        if let Some(day) = day {
            let read = |v| day.reading.read(v, FieldKind::DateTime);
            match item.value(&day.source).and_then(read) {
                Some(FieldValue::DateTime(ms)) => out.published = Some(ms),
                // The file may know it from elsewhere, such as its name.
                _ if of
                    .fields
                    .iter()
                    .any(|f| f.key == day.source && f.day != Day::No) => {}
                _ => out.published = None,
            }
        } else if of.fields.iter().any(|f| f.day != Day::No) {
            out.published = None;
        }
        if out.scheduled.is_none() && out.published.is_some_and(|day| day > now) {
            out.scheduled = out.published.take();
        }
        out
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Create,
    /// Under another address than it had.
    Rename,
    /// The site has this category or writer already. Posts will use that one.
    Reuse,
    /// An earlier import brought it in. It stays as it is now.
    Known,
    Skip,
}

impl Action {
    /// Whether something new is made.
    pub fn writes(self) -> bool {
        matches!(self, Self::Create | Self::Rename)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ItemPlan {
    pub id: String,
    pub title: String,
    pub status: Status,
    pub action: Action,
    /// [`BundleItem::slug`].
    pub source: String,
    pub slug: String,
    /// `/blog/my-post/`, when it gets a page or, skipped, has one.
    pub address: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PagePlan {
    pub id: String,
    pub title: String,
    pub status: Status,
    pub action: Action,
    /// [`BundlePage::path`].
    pub source: String,
    pub path: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TakenBy {
    /// A page of the site.
    Page,
    /// An item of the site.
    Item,
    /// A redirect of the site.
    Redirect,
    /// A name the site keeps for itself.
    Reserved,
    /// Something else in this import.
    Import,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Conflict {
    pub origin: Origin,
    pub wanted: String,
    pub taken_by: TakenBy,
    /// The free address it gets, unless it is skipped.
    pub given: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct RedirectPlan {
    /// [`Source::text`].
    pub from: String,
    /// Page path.
    pub to: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct LostAddress {
    /// As it was at the old site.
    pub address: String,
    pub reason: LostReason,
    /// Where it should lead.
    pub to: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LostReason {
    TooLong,
    /// Not an address a browser could ask for.
    Characters,
    /// A name the site keeps for itself.
    Reserved,
    /// Another page answers there now.
    InUse,
    /// It led to another site.
    External,
}

/// Links in texts to pages of the old site.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct LinkPlan {
    /// Lead to something imported and will be updated.
    pub updated: usize,
    /// Lead to an address that is neither imported nor on the site.
    pub broken: usize,
    pub broken_list: Vec<BrokenLink>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BrokenLink {
    pub href: String,
    pub origin: Origin,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct MediaPlan {
    pub download: usize,
    pub archive: usize,
    pub inline: usize,
    /// In the old library but shown nowhere that is imported.
    pub unused: usize,
    /// Every host files come from. Nothing is fetched from another one.
    pub hosts: Vec<Host>,
    pub files: Vec<MediaFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Host {
    pub name: String,
    pub files: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MediaFile {
    /// [`MediaItem::key`].
    pub key: String,
    pub file_name: String,
    pub uses: usize,
    /// The first page or item that shows it.
    pub used_in: Origin,
    pub host: Option<String>,
}

/// Places that show a file.
struct Uses {
    count: usize,
    first: Origin,
}

/// New addresses by old ones.
#[derive(Debug, Clone, Default, PartialEq)]
struct Moved {
    by_address: BTreeMap<String, String>,
    /// Pages of the site before the import.
    known: BTreeSet<String>,
}

/// Compare addresses the way servers do: `/a/`, `/a` and `/a/index.html` are
/// the same page.
fn normal(address: &str) -> String {
    let address = address.split('#').next().unwrap_or("");
    let (path, query) = address.split_once('?').unwrap_or((address, ""));
    let path = percent_decode(path).to_lowercase();
    let path = path.trim_matches('/');
    let path = path
        .strip_suffix("index.html")
        .filter(|p| p.is_empty() || p.ends_with('/'))
        .unwrap_or(path)
        .trim_end_matches('/');
    match is_page_query(query) {
        true => format!("{path}?{query}"),
        false => path.to_owned(),
    }
}

/// WordPress names pages by number: `?p=12`. Other queries, such as the ones
/// newsletters add, do not name a page.
pub fn is_page_query(query: &str) -> bool {
    let mut parts = query.split('&');
    parts.next().is_some_and(|first| {
        first.split_once('=').is_some_and(|(k, v)| {
            matches!(k, "p" | "page_id" | "attachment_id" | "cat" | "tag") && !v.is_empty()
        })
    })
}

impl ImportPlan {
    /// The new address of a root-relative link in an imported text. `None`
    /// when nothing imported answers for it.
    pub fn resolve(&self, href: &str) -> Option<String> {
        self.moved.resolve(href)
    }

    /// Whether anything is at `path` once the plan is carried out.
    pub fn is_answered(&self, path: &str) -> bool {
        path.is_empty() || self.moved.known.contains(path)
    }

    /// What becomes of a link in an imported text. `file` gives the new
    /// address of a file by its media key.
    pub fn link(&self, href: &str, file: &dyn Fn(&str) -> Change) -> Change {
        if self.files.contains(href) {
            return file(href);
        }
        self.resolve(href).map_or(Change::Keep, Change::To)
    }

    /// Texts with their links updated and their files in place.
    pub fn text(&self, html: &str, file: &dyn Fn(&str) -> Change) -> String {
        rewrite(html, &mut |href| self.link(href, file), &mut |key| {
            file(key)
        })
    }
}

impl Moved {
    fn resolve(&self, href: &str) -> Option<String> {
        if !is_internal(href) {
            return None;
        }
        let path = self.by_address.get(&normal(href))?;
        let anchor = href.split_once('#').map(|(_, a)| a);
        Some(match anchor {
            Some(anchor) => format!("{}#{anchor}", served(path)),
            None => served(path),
        })
    }

    fn is_known(&self, href: &str) -> bool {
        self.known.contains(&normal(href))
    }
}

/// Cleaned texts keep links inside the old site root-relative.
fn is_internal(href: &str) -> bool {
    href.starts_with('/') && !href.starts_with("//")
}

/// `a/b` → `/a/b/`.
fn served(path: &str) -> String {
    match path {
        "" => "/".to_owned(),
        path => format!("/{path}/"),
    }
}

pub fn plan(bundle: &ImportBundle, site: &SiteSnapshot) -> ImportPlan {
    plan_with(bundle, site, &Choices::default())
}

pub fn plan_with(bundle: &ImportBundle, site: &SiteSnapshot, choices: &Choices) -> ImportPlan {
    let targets = targets(bundle, site, choices);
    let aside = aside(bundle, site, choices, &targets);
    let pared;
    let site = match aside.is_empty() {
        true => site,
        false => {
            pared = site.without(&aside);
            &pared
        }
    };
    let input = Input {
        bundle,
        site,
        choices,
    };
    let mut addresses = Addresses::new(site);
    let mut conflicts = Vec::new();

    // Pages first: people know their addresses, and items can move aside.
    let pages: Vec<PagePlan> = bundle
        .pages
        .iter()
        .map(|p| page(p, input, &mut addresses, &mut conflicts))
        .collect();
    let lists = lists(bundle, &pages, &targets, choices, &mut addresses);
    let own = pages
        .iter()
        .find(|p| p.source.is_empty() && p.action.writes());
    let can_have_home = choices.layouts && !lists.is_empty() && has_posts(bundle, &targets);
    let has_room = match addresses.holder("") {
        None => true,
        Some(by) => by == TakenBy::Page && choices.start_page && own.is_none(),
    };
    let home = (can_have_home && has_room).then(|| addresses.claim("", None, &BTreeSet::new()).0);
    let start = own.map(|p| &p.path).or(home.as_ref());
    let front = choices.start_page && start.is_some_and(|path| !path.is_empty());
    let can_start = own.is_some() || can_have_home;
    let collections: Vec<CollectionPlan> = bundle
        .collections
        .iter()
        .zip(&targets)
        .map(|(c, target)| collection(c, target, &targets, input, &mut addresses, &mut conflicts))
        .collect();

    let mut moved = Moved {
        by_address: BTreeMap::new(),
        known: addresses.taken.keys().cloned().collect(),
    };
    let (mut redirects, mut lost) =
        old_addresses(bundle, &pages, &collections, &addresses, &mut moved);
    if front {
        moved.by_address.insert(String::new(), String::new());
    }
    let mut feeds = feeds(bundle, site, &collections, &addresses);
    if !choices.redirects {
        redirects.clear();
        feeds.clear();
        lost.clear();
    }
    let mut notes = bundle.notes.clone();
    notes.extend(silent(&collections, choices));
    let (links, used) = texts(bundle, &pages, &collections, &moved);
    let media = media(bundle, &used);
    ImportPlan {
        is_network: bundle.places.is_some(),
        format: bundle.format,
        site: bundle.site.clone(),
        counts: counts(bundle, &pages, &collections, &media),
        collections,
        pages,
        lists,
        home,
        can_start,
        front,
        layouts: choices.layouts,
        conflicts,
        aside: aside.into_iter().collect(),
        known: known(bundle, site, &targets),
        redirects,
        lost,
        feeds,
        links,
        files: media.files.iter().map(|f| f.key.clone()).collect(),
        media,
        comments: bundle.comments.clone(),
        notes,
        moved,
    }
}

/// Collections nobody knows more about than that they come in as drafts.
fn silent(collections: &[CollectionPlan], choices: &Choices) -> Option<Note> {
    let is_open = |c: &&CollectionPlan| c.is_silent && !choices.public.contains(&c.source);
    let all = collections.iter().filter(is_open);
    let items = all.flat_map(|c| &c.items);
    let drafts = items.filter(|i| i.action.writes() && i.status == Status::Draft);
    let count = drafts.count();
    (count > 0).then(|| Note {
        kind: NoteKind::Visibility,
        name: "draft".into(),
        detail: "The file does not say that these were public. They come in as drafts.".into(),
        count,
        items: Vec::new(),
    })
}

/// Whether an item was public, as the file or a person says.
fn status_of(c: &BundleCollection, item: &BundleItem, choices: &Choices) -> Status {
    match c.is_silent && !item.is_untitled && choices.public.contains(&c.key) {
        true => Status::Published,
        false => item.status,
    }
}

#[derive(Clone, Copy)]
struct Input<'a> {
    bundle: &'a ImportBundle,
    site: &'a SiteSnapshot,
    choices: &'a Choices,
}

impl SiteSnapshot {
    /// Where an earlier import put this page.
    fn known_page(&self, path: &str) -> Option<&KnownEntry> {
        self.known.get("")?.get(path)
    }

    /// Where an earlier import put this item, if it is still where this one
    /// would put it.
    fn known_item(
        &self,
        collection: &str,
        slug: &str,
        to: &CollectionTarget,
    ) -> Option<&KnownEntry> {
        let entry = self.known.get(collection)?.get(slug)?;
        (entry.now_in.as_deref() == to.key()).then_some(entry)
    }
}

fn is_group(kind: CollectionKind) -> bool {
    matches!(kind, CollectionKind::Terms | CollectionKind::Authors)
}

/// How much of the export an earlier import brought in.
fn known(bundle: &ImportBundle, site: &SiteSnapshot, targets: &[Place]) -> Option<Known> {
    let pages = bundle.pages.iter().filter_map(|p| site.known_page(&p.path));
    let all = bundle.collections.iter().zip(targets);
    let items = all
        .filter(|(c, _)| !is_group(c.kind))
        .flat_map(|(c, (to, _))| c.items.iter().map(move |i| (c, i, to)))
        .filter_map(|(c, i, to)| site.known_item(&c.key, &i.slug, to));
    let mut out = Known { entries: 0, at: 0 };
    for entry in pages.chain(items) {
        out.entries += 1;
        out.at = out.at.max(entry.at);
    }
    (out.entries > 0).then_some(out)
}

/// Addresses of drafts on the site that something public at the old site needs.
/// People and search engines know it there, and nobody has seen the draft.
fn aside(
    bundle: &ImportBundle,
    site: &SiteSnapshot,
    choices: &Choices,
    targets: &[Place],
) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    if choices.on_conflict == OnConflict::Skip || site.yielding.is_empty() {
        return out;
    }
    let mut want = |path: String| {
        if site.yielding.contains(&path) {
            out.insert(path);
        }
    };
    let again = choices.known == OnKnown::Copy;
    for page in bundle.pages.iter().filter(|_| choices.pages) {
        let is_new = again || site.known_page(&page.path).is_none();
        if is_new && page.status == Status::Published && !page.path.is_empty() {
            want(page.path.clone());
        }
    }
    for (c, (target, route)) in bundle.collections.iter().zip(targets) {
        let Some(route) = route else { continue };
        let is_new = matches!(target, CollectionTarget::New(_));
        let same = site
            .collections
            .iter()
            .find(|s| Some(&*s.key) == target.key());
        let was_public = |i: &&BundleItem| status_of(c, i, choices) == Status::Published;
        for item in c.items.iter().filter(was_public) {
            // The site has this category already, and posts will use it.
            let is_reused = is_group(c.kind) && same.is_some_and(|s| s.slugs.contains(&item.slug));
            let is_known = site.known_item(&c.key, &item.slug, target).is_some();
            if !is_reused && (again || !is_known) {
                want(format!("{route}/{}", item.slug));
            }
        }
        if is_new && choices.layouts && !is_group(c.kind) {
            want(route.clone());
        }
    }
    out
}

/// Where readers of the old site have subscribed. The new feed is there once
/// the site knows its public address.
fn feeds(
    bundle: &ImportBundle,
    site: &SiteSnapshot,
    collections: &[CollectionPlan],
    addresses: &Addresses,
) -> Vec<RedirectPlan> {
    let old: &[&str] = match bundle.format {
        Format::WordPress => &["feed", "feed/atom", "feed/rss", "feed/rss2"],
        Format::Ghost => &["rss"],
        _ => return Vec::new(),
    };
    let has_feed = |c: &&CollectionPlan| {
        let is_on = match &c.target {
            CollectionTarget::New(_) => true,
            CollectionTarget::Existing(key) => {
                let mut all = site.collections.iter();
                all.any(|s| s.key == *key && s.has_feed)
            }
            CollectionTarget::Skip => false,
        };
        c.kind == CollectionKind::Posts && is_on
    };
    let posts = collections.iter().find(has_feed);
    let Some(route) = posts.and_then(|c| c.route.as_ref()) else {
        return Vec::new();
    };
    let free = old.iter().filter(|p| addresses.holder(p).is_none());
    free.map(|from| RedirectPlan {
        from: (*from).to_owned(),
        to: format!("{route}/feed.xml"),
    })
    .collect()
}

/// Every address that is in use, as page paths.
struct Addresses {
    taken: BTreeMap<String, TakenBy>,
    next: Taken,
}

impl Addresses {
    fn new(site: &SiteSnapshot) -> Self {
        let mut taken = BTreeMap::new();
        for path in &site.redirects {
            taken.insert(path.clone(), TakenBy::Redirect);
        }
        for c in &site.collections {
            let Some(route) = &c.route else { continue };
            for slug in &c.slugs {
                taken.insert(format!("{route}/{slug}"), TakenBy::Item);
            }
        }
        for path in &site.pages {
            taken.insert(path.clone(), TakenBy::Page);
        }
        Self {
            taken,
            next: Taken::default(),
        }
    }

    /// Who has `path`.
    fn holder(&self, path: &str) -> Option<TakenBy> {
        if served_name(path).is_some() {
            return Some(TakenBy::Reserved);
        }
        self.taken.get(path).copied()
    }

    /// Give out `wanted`, or the next free address after it. `slugs` are in
    /// use in the collection behind `route`.
    fn claim(
        &mut self,
        wanted: &str,
        route: Option<&str>,
        slugs: &BTreeSet<String>,
    ) -> (String, Option<TakenBy>) {
        let start = route.map_or(0, |r| r.len() + 1);
        let is_used = |path: &str| path.get(start..).is_some_and(|slug| slugs.contains(slug));
        let by = match is_used(wanted) {
            true => Some(TakenBy::Item),
            false => self.holder(wanted),
        };
        if by.is_none() {
            self.next.reserve(wanted);
            self.taken.insert(wanted.to_owned(), TakenBy::Import);
            return (wanted.to_owned(), None);
        }
        let is_long = |path: &str| route.is_none() && path.len() > MAX_PATH_LEN - 10;
        // A number has to fit behind it. Very long paths move to the top.
        let base = match wanted {
            "" => "home",
            long if is_long(long) => long.rsplit('/').next().unwrap_or(long),
            other => other,
        };
        let base = match route {
            Some(_) => base.to_owned(),
            None => beside_reserved(base, served_name),
        };
        loop {
            let path = self.next.unique(&base);
            let holder = self.holder(&path);
            if path != wanted && holder.is_none() && !is_used(&path) {
                self.taken.insert(path.clone(), TakenBy::Import);
                return (path, by);
            }
        }
    }
}

fn page(
    page: &BundlePage,
    input: Input<'_>,
    addresses: &mut Addresses,
    conflicts: &mut Vec<Conflict>,
) -> PagePlan {
    let Input { site, choices, .. } = input;
    let known = site
        .known_page(&page.path)
        .filter(|_| choices.pages && choices.known == OnKnown::Skip);
    if let Some(known) = known {
        return PagePlan {
            id: page.id.clone(),
            title: page.title.clone(),
            status: page.status,
            action: Action::Known,
            source: page.path.clone(),
            path: known.slug.clone(),
        };
    }
    let holder = addresses.holder(&page.path);
    if !choices.pages {
        return PagePlan {
            id: page.id.clone(),
            title: page.title.clone(),
            status: page.status,
            action: Action::Skip,
            source: page.path.clone(),
            path: page.path.clone(),
        };
    }
    let takes_front = choices.start_page && page.path.is_empty();
    let skip = holder.filter(|by| !takes_front && can_skip(choices.on_conflict, *by));
    let (path, by) = match skip {
        Some(by) => (page.path.clone(), Some(by)),
        None => addresses.claim(&page.path, None, &BTreeSet::new()),
    };
    if let Some(taken_by) = by {
        conflicts.push(Conflict {
            origin: Origin {
                collection: String::new(),
                id: page.id.clone(),
                title: page.title.clone(),
            },
            wanted: served(&page.path),
            taken_by,
            given: skip.is_none().then(|| served(&path)),
        });
    }
    PagePlan {
        id: page.id.clone(),
        title: page.title.clone(),
        status: page.status,
        action: action(skip.is_some(), by.is_some()),
        source: page.path.clone(),
        path,
    }
}

/// Only what the site shows there already can stand in for an import.
fn can_skip(on_conflict: OnConflict, by: TakenBy) -> bool {
    on_conflict == OnConflict::Skip && matches!(by, TakenBy::Page | TakenBy::Item)
}

fn action(is_skipped: bool, is_moved: bool) -> Action {
    match (is_skipped, is_moved) {
        (true, _) => Action::Skip,
        (_, true) => Action::Rename,
        _ => Action::Create,
    }
}

/// Where each collection goes, and its route.
type Place = (CollectionTarget, Option<String>);

/// Whether posts get pages of their own in a new collection.
fn has_posts(bundle: &ImportBundle, places: &[Place]) -> bool {
    bundle.collections.iter().zip(places).any(|(c, place)| {
        c.kind == CollectionKind::Posts && matches!(place, (CollectionTarget::New(_), Some(_)))
    })
}

/// A list at the address in front of the items, where people look for it.
fn lists(
    bundle: &ImportBundle,
    pages: &[PagePlan],
    places: &[Place],
    choices: &Choices,
    addresses: &mut Addresses,
) -> Vec<ListPlan> {
    if !choices.layouts {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (c, place) in bundle.collections.iter().zip(places) {
        let (CollectionTarget::New(_), Some(route)) = place else {
            continue;
        };
        if is_group(c.kind) {
            continue;
        }
        let own = pages.iter().find(|p| p.action.writes() && p.path == *route);
        let place = match own {
            Some(page) => ListPlace::Page(page.source.clone()),
            None if addresses.holder(route).is_some() => ListPlace::Taken,
            None => {
                addresses.claim(route, None, &BTreeSet::new());
                ListPlace::New
            }
        };
        out.push(ListPlan {
            collection: c.key.clone(),
            path: route.clone(),
            place,
        });
    }
    out
}

fn targets(bundle: &ImportBundle, site: &SiteSnapshot, choices: &Choices) -> Vec<Place> {
    let mut keys = Taken::default();
    let mut routes: BTreeSet<String> = BTreeSet::new();
    for c in &site.collections {
        keys.reserve(&c.key);
        routes.extend(c.route.clone());
    }
    bundle
        .collections
        .iter()
        .map(|c| {
            let existing = |key: &str| site.collections.iter().find(|s| s.key == key);
            let into =
                |s: &SiteCollection| (CollectionTarget::Existing(s.key.clone()), s.route.clone());
            let choice = choices.collections.get(&c.key);
            let wanted = match choice {
                Some(CollectionChoice::Skip) => return (CollectionTarget::Skip, None),
                Some(CollectionChoice::Existing(key)) => match existing(key) {
                    Some(s) => return into(s),
                    None => None,
                },
                Some(CollectionChoice::New { route }) => Some(route.trim_matches('/')),
                None => {
                    // Where an earlier import put them, under any name.
                    let before = site.known.get(&c.key);
                    let before = before.into_iter().flat_map(|all| all.values());
                    let before = before.filter_map(|e| existing(e.now_in.as_deref()?)).next();
                    let same = before.or_else(|| existing(&c.key)).or_else(|| {
                        let named = |s: &&SiteCollection| slugify(&s.name) == slugify(&c.name);
                        site.collections.iter().find(named)
                    });
                    if let Some(s) = same {
                        return into(s);
                    }
                    None
                }
            };
            let named = choices.names.get(&c.key).map(|n| slugify(&n.name));
            let named = named.filter(|n| !n.is_empty());
            let key = keys.unique(named.as_deref().unwrap_or(&c.key));
            let has_pages = match wanted {
                Some(route) => !route.is_empty(),
                None => c
                    .items
                    .iter()
                    .any(|i| i.old_address.is_some() || i.body.is_some()),
            };
            if !has_pages {
                return (CollectionTarget::New(key), None);
            }
            let route = wanted
                .or(c.route.as_deref())
                .filter(|r| is_path(r) && r.split('/').count() < 6 && r.len() <= 120)
                .unwrap_or(&key)
                .to_owned();
            let route = beside_reserved(&route, served_name);
            let mut n = 1;
            let mut free = route.clone();
            while routes.contains(&free) {
                n += 1;
                free = format!("{route}-{n}");
            }
            routes.insert(free.clone());
            (CollectionTarget::New(key), Some(free))
        })
        .collect()
}

fn collection(
    c: &BundleCollection,
    place: &Place,
    places: &[Place],
    input: Input<'_>,
    addresses: &mut Addresses,
    conflicts: &mut Vec<Conflict>,
) -> CollectionPlan {
    let Input { site, choices, .. } = input;
    let (target, route) = place.clone();
    let existing = match &target {
        CollectionTarget::Existing(key) => site.collections.iter().find(|s| s.key == *key),
        _ => None,
    };
    let empty = BTreeSet::new();
    let slugs = existing.map_or(&empty, |s| &s.slugs);
    // Slugs given out in this run, for collections without addresses.
    let mut given = Taken::default();
    let mut items = Vec::with_capacity(c.items.len());
    for item in &c.items {
        let mut plan = ItemPlan {
            id: item.id.clone(),
            title: item.title.clone(),
            status: status_of(c, item, choices),
            action: Action::Skip,
            source: item.slug.clone(),
            slug: item.slug.clone(),
            address: None,
        };
        if target == CollectionTarget::Skip {
            items.push(plan);
            continue;
        }
        let path = |slug: &str| route.as_ref().map(|r| format!("{r}/{slug}"));
        // Two categories of the same name are one category.
        let is_grouping = is_group(c.kind);
        let known = site
            .known_item(&c.key, &item.slug, &target)
            .filter(|_| is_grouping || choices.known == OnKnown::Skip);
        if let Some(known) = known {
            plan.action = match is_grouping {
                true => Action::Reuse,
                false => Action::Known,
            };
            plan.slug.clone_from(&known.slug);
            plan.address = path(&known.slug).map(|p| served(&p));
            items.push(plan);
            continue;
        }
        let wanted = path(&item.slug);
        let holder = match slugs.contains(&item.slug) {
            true => Some(TakenBy::Item),
            false => wanted.as_deref().and_then(|w| addresses.holder(w)),
        };
        if is_grouping && slugs.contains(&item.slug) {
            plan.action = Action::Reuse;
            plan.address = wanted.as_deref().map(served);
            items.push(plan);
            continue;
        }
        let is_skipped = holder.is_some_and(|by| can_skip(choices.on_conflict, by));
        let by = if is_skipped {
            holder
        } else {
            match (&wanted, &route) {
                (Some(wanted), Some(route)) => {
                    let (path, by) = addresses.claim(wanted, Some(route), slugs);
                    path.get(route.len() + 1..)
                        .unwrap_or(&path)
                        .clone_into(&mut plan.slug);
                    by
                }
                _ => loop {
                    let slug = given.unique(&item.slug);
                    if !slugs.contains(&slug) {
                        plan.slug = slug;
                        break holder;
                    }
                },
            }
        };
        plan.action = action(is_skipped, by.is_some());
        plan.address = path(&plan.slug).map(|p| served(&p));
        if let Some(taken_by) = by {
            let shown = |slug: &str| path(slug).map_or_else(|| slug.to_owned(), |p| served(&p));
            conflicts.push(Conflict {
                origin: Origin {
                    collection: c.key.clone(),
                    id: item.id.clone(),
                    title: item.title.clone(),
                },
                wanted: shown(&item.slug),
                taken_by,
                given: (!is_skipped).then(|| shown(&plan.slug)),
            });
        }
        items.push(plan);
    }
    let is_new = matches!(target, CollectionTarget::New(_));
    let named = choices.names.get(&c.key).filter(|_| is_new);
    let or = |own: Option<&String>, other: &str| match own.map(|n| n.trim()) {
        None | Some("") => other.to_owned(),
        Some(own) => own.to_owned(),
    };
    let fields = fields(c, existing, input, places, &target);
    let missing_required = existing
        .into_iter()
        .flat_map(|s| &s.fields)
        .filter(|f| f.required)
        .filter(|f| {
            !fields
                .iter()
                .any(|m| matches!(&m.target, FieldTarget::Existing { key, .. } if *key == f.key))
        })
        .map(|f| f.key.clone())
        .collect();
    let mut plan = CollectionPlan {
        source: c.key.clone(),
        name: or(named.map(|n| &n.name), &c.name),
        singular: or(named.map(|n| &n.singular), &c.singular),
        kind: c.kind,
        target,
        route,
        is_silent: c.is_silent,
        fields,
        missing_required,
        items,
    };
    if site.at > 0 {
        let waits = |item| plan.dates(c, item, site.at).scheduled > Some(site.at);
        let waits: Vec<bool> = c.items.iter().map(waits).collect();
        for (item, _) in plan.items.iter_mut().zip(waits).filter(|(_, waits)| *waits) {
            item.status = Status::Draft;
        }
    }
    plan
}

/// Other names for the fields nearly every article has.
fn aliases(key: &str) -> &'static [&'static str] {
    match key {
        TITLE => &["name", "headline"],
        BODY => &["content", "text", "article"],
        EXCERPT => &["summary", "description", "teaser", "intro"],
        IMAGE => &[
            "cover",
            "cover_image",
            "featured_image",
            "main_image",
            "hero_image",
            "photo",
            "thumbnail",
        ],
        AUTHOR => &["writer", "byline"],
        "tags" => &["topics", "keywords"],
        "categories" => &["category", "topics"],
        _ => &[],
    }
}

fn fields(
    c: &BundleCollection,
    existing: Option<&SiteCollection>,
    input: Input<'_>,
    places: &[Place],
    target: &CollectionTarget,
) -> Vec<FieldMapping> {
    let collections = &input.bundle.collections;
    let choices = input.choices.fields.get(&c.key);
    let kinds = input.choices.kinds.get(&c.key);
    let day = day(c, existing, input);
    // Where the collection a reference points into ends up.
    let points_at = |key: &str| {
        let at = collections.iter().position(|c| c.key == key)?;
        places.get(at)?.0.key()
    };
    let known: &[SiteField] = existing.map_or(&[], |s| &s.fields);
    let mut keys = Taken::default();
    for f in known {
        keys.reserve(&f.key.replace('_', "-"));
    }
    let mut used: BTreeSet<&str> = BTreeSet::new();
    c.fields
        .iter()
        .map(|f| {
            let mut refers_to = f.target.as_deref().map(points_at);
            let values = || c.items.iter().filter_map(|i| i.value(&f.key));
            let (offered, own_choices) = offered(c, f);
            let wanted = kinds.and_then(|k| k.get(&f.key));
            let mut kind = *wanted.filter(|k| offered.contains(k)).unwrap_or(&f.kind);
            let reads = f.kind != kind || f.day != Day::No || existing.is_some();
            let reading = match reads && offered.len() > 1 {
                true => Reading::of(values()),
                false => Reading::default(),
            };
            // Without a collection of writers, a post still says who wrote it.
            if f.key == AUTHOR && refers_to == Some(None) {
                (refers_to, kind) = (None, FieldKind::Text);
            }
            // A field of the site takes what can be read as its type.
            let into: BTreeSet<FieldKind> = known.iter().filter_map(|s| s.kind).collect();
            let into: BTreeSet<FieldKind> = into
                .into_iter()
                .filter(|to| {
                    can_hold(kind, *to)
                        || (*to != FieldKind::Select
                            && offered.contains(to)
                            && values().all(|v| reading.read(v, *to).is_some()))
                })
                .collect();
            let holds = |s: &SiteField| {
                let same_target = match (refers_to, &s.target) {
                    (Some(ours), theirs) => ours == theirs.as_deref(),
                    (None, _) => true,
                };
                same_target && s.kind.is_some_and(|to| into.contains(&to))
            };
            let options = known.iter().filter(|s| holds(s)).map(|s| s.key.clone());
            let options = options.collect();
            let fits = |s: &&SiteField| !used.contains(s.key.as_str()) && holds(s);
            let same_name = |s: &&SiteField| {
                let theirs = slugify(&s.name);
                theirs == slugify(&f.name) || theirs == slugify(&f.source)
            };
            let choice = choices.and_then(|c| c.get(&f.key));
            let is_left_out = *target == CollectionTarget::Skip
                || choice == Some(&FieldChoice::Skip)
                || refers_to == Some(None);
            let is_day = !is_left_out && day == Some(f.key.as_str());
            let found = match choice {
                _ if is_left_out || is_day => None,
                Some(FieldChoice::New) => None,
                Some(FieldChoice::Existing(key)) => {
                    known.iter().filter(fits).find(|s| s.key == *key)
                }
                _ => known
                    .iter()
                    .filter(fits)
                    .find(|s| s.key == *f.rename.as_ref().unwrap_or(&f.key))
                    .or_else(|| known.iter().filter(fits).find(same_name))
                    .or_else(|| {
                        let find = |a: &str| known.iter().filter(fits).find(|s| s.key == a);
                        aliases(&f.key).iter().find_map(|a| find(a))
                    }),
            };
            let target = match found {
                _ if is_left_out => FieldTarget::Skip,
                _ if is_day => FieldTarget::Published,
                Some(s) => {
                    used.insert(&s.key);
                    FieldTarget::Existing {
                        key: s.key.clone(),
                        kind: s.kind.unwrap_or(kind),
                    }
                }
                None => FieldTarget::New {
                    key: field_key(f.rename.as_ref().unwrap_or(&f.key), &mut keys),
                    kind,
                },
            };
            let stored = match &target {
                FieldTarget::Skip => f.kind,
                FieldTarget::Published => FieldKind::DateTime,
                FieldTarget::Existing { kind, .. } | FieldTarget::New { kind, .. } => *kind,
            };
            let is_plain = stored == f.kind || can_hold(f.kind, stored);
            let misfits = match is_plain || offered.len() < 2 {
                true => 0,
                false => values()
                    .filter(|v| reading.read(v.clone(), stored).is_none())
                    .count(),
            };
            FieldMapping {
                source: f.key.clone(),
                name: f.name.clone(),
                kind,
                filled: c.items.iter().filter(|i| i.has(&f.key)).count(),
                target,
                can_date: is_day_kind(kind) && !is_group(c.kind),
                kinds: offered,
                choices: own_choices,
                misfits,
                options,
                reading,
            }
        })
        .collect()
}

fn is_day_kind(kind: FieldKind) -> bool {
    matches!(kind, FieldKind::Date | FieldKind::DateTime)
}

/// The types a person can choose for a field, and its choices as a `select`.
fn offered(c: &BundleCollection, f: &FieldSpec) -> (Vec<FieldKind>, Vec<String>) {
    let is_fixed = matches!(&*f.key, TITLE | EXCERPT | BODY | IMAGE | AUTHOR) || f.multiple;
    if is_fixed {
        return (vec![f.kind], f.choices.clone());
    }
    let mut kinds = reading::kinds(f.kind).to_vec();
    if f.kind == FieldKind::Select {
        return (kinds, f.choices.clone());
    }
    let mut own = Vec::new();
    if kinds.contains(&FieldKind::Select) {
        let values = c.items.iter().filter_map(|i| i.value(&f.key));
        match reading::choices(values) {
            Some(found) => own = found,
            None => kinds.retain(|k| *k != FieldKind::Select),
        }
    }
    (kinds, own)
}

/// The field with the days the items were published, if there is one. It is
/// the one a person chose, or the one its name speaks for.
fn day<'a>(
    c: &'a BundleCollection,
    existing: Option<&SiteCollection>,
    input: Input<'_>,
) -> Option<&'a str> {
    if is_group(c.kind) {
        return None;
    }
    let choice = |f: &FieldSpec| input.choices.fields.get(&c.key)?.get(&f.key);
    let is_date = |f: &&FieldSpec| {
        let kinds = input.choices.kinds.get(&c.key);
        is_day_kind(*kinds.and_then(|k| k.get(&f.key)).unwrap_or(&f.kind))
    };
    let mut chosen = c
        .fields
        .iter()
        .filter(|f| choice(f) == Some(&FieldChoice::Published));
    if let Some(f) = chosen.find(is_date) {
        return Some(&f.key);
    }
    let mut named = c.fields.iter().filter(|f| f.day != Day::No);
    let f = named.find(|f| choice(f).is_none()).filter(is_date)?;
    // `date` may be the day of an event: one that is still to come, or one the
    // site has a field for. A post with such a day waits for it.
    let is_event = || {
        let has_field = existing.is_some_and(|s| s.fields.iter().any(|s| s.key == f.key));
        let is_later = |i: &BundleItem| match i.value(&f.key) {
            Some(FieldValue::Date(day)) => dates::millis(&day).is_some_and(|ms| ms > input.site.at),
            Some(FieldValue::DateTime(ms)) => ms > input.site.at,
            _ => false,
        };
        c.kind != CollectionKind::Posts
            && (has_field || input.site.at > 0 && c.items.iter().any(is_later))
    };
    (f.day == Day::Yes || !is_event()).then_some(f.key.as_str())
}

/// Whether every value of one kind can be kept in a field of another.
pub fn can_hold(from: FieldKind, to: FieldKind) -> bool {
    use FieldKind as K;
    from == to
        || matches!(
            (from, to),
            (
                K::Text | K::Select | K::Url | K::Email | K::Color | K::Number,
                K::Text | K::LongText
            ) | (K::Date, K::DateTime)
                | (K::Image, K::Gallery)
                | (K::Ref, K::MultiRef)
        )
}

impl FieldValue {
    /// The value in the form a field of `kind` stores. `None` when it does not
    /// fit; [`can_hold`] tells beforehand.
    pub fn into_kind(self, kind: FieldKind) -> Option<Self> {
        use FieldKind as K;
        Some(match (self, kind) {
            (Self::Number(n), K::Text | K::LongText) => Self::Text(n.to_string()),
            (Self::Choices(list), K::Text | K::LongText) => Self::Text(list.join(", ")),
            (Self::Date(day), K::DateTime) => Self::DateTime(super::dates::millis(&day)?),
            (Self::Media(one), K::Gallery) => Self::Gallery(vec![one]),
            (Self::Refs(list), K::Ref) if list.len() > 1 => return None,
            (value, kind) => {
                let fits = match value {
                    Self::Text(_) => matches!(
                        kind,
                        K::Text | K::LongText | K::Url | K::Email | K::Color | K::Select
                    ),
                    Self::RichText(_) => kind == K::RichText,
                    Self::Number(_) => kind == K::Number,
                    Self::Bool(_) => kind == K::Bool,
                    Self::Date(_) => kind == K::Date,
                    Self::DateTime(_) => kind == K::DateTime,
                    Self::Media(_) => matches!(kind, K::Image | K::File),
                    Self::Gallery(_) => kind == K::Gallery,
                    Self::Refs(_) => matches!(kind, K::Ref | K::MultiRef),
                    Self::Choices(_) => kind == K::Select,
                    Self::Rows(_) => kind == K::Repeater,
                    Self::Json(_) => kind == K::Json,
                };
                return fits.then_some(value);
            }
        })
    }
}

/// Find the new address of everything that had one.
fn old_addresses(
    bundle: &ImportBundle,
    pages: &[PagePlan],
    collections: &[CollectionPlan],
    addresses: &Addresses,
    moved: &mut Moved,
) -> (Vec<RedirectPlan>, Vec<LostAddress>) {
    let page_paths: BTreeMap<&str, &str> = pages
        .iter()
        .map(|p| (p.source.as_str(), p.path.as_str()))
        .collect();
    let mut item_paths: BTreeMap<(&str, &str), &str> = BTreeMap::new();
    for c in collections {
        for i in &c.items {
            if let Some(address) = &i.address {
                item_paths.insert((&c.source, &i.source), address.trim_matches('/'));
            }
        }
    }
    let mut olds: Vec<(&str, String)> = Vec::new();
    // Led here by the import that brought them in.
    let mut known: BTreeSet<&str> = BTreeSet::new();
    for (page, plan) in bundle.pages.iter().zip(pages) {
        if let Some(old) = &page.old_address {
            olds.push((old, plan.path.clone()));
            if plan.action == Action::Known {
                known.insert(old);
            }
        }
    }
    for (c, plan) in bundle.collections.iter().zip(collections) {
        for (item, plan) in c.items.iter().zip(&plan.items) {
            if c.is_silent && plan.status == Status::Draft {
                continue;
            }
            if let (Some(old), Some(new)) = (&item.old_address, &plan.address) {
                olds.push((old, new.trim_matches('/').to_owned()));
                if matches!(plan.action, Action::Known | Action::Reuse) {
                    known.insert(old);
                }
            }
        }
    }
    let mut lost = BTreeSet::new();
    for redirect in &bundle.redirects {
        let to = match &redirect.to {
            Target::Page(path) => page_paths.get(path.as_str()).copied(),
            Target::Item { collection, slug } => item_paths
                .get(&(collection.as_str(), slug.as_str()))
                .copied(),
            Target::Url(url) if is_internal(url) => olds
                .iter()
                .find(|(old, _)| normal(old) == normal(url))
                .map(|(_, new)| new.as_str()),
            Target::Url(url) => {
                lost.insert(LostAddress {
                    address: redirect.from.clone(),
                    reason: LostReason::External,
                    to: url.clone(),
                });
                None
            }
        };
        if let Some(to) = to.map(str::to_owned) {
            olds.push((&redirect.from, to));
        }
    }
    let mut redirects: BTreeMap<String, String> = BTreeMap::new();
    for (old, new) in olds {
        moved
            .by_address
            .entry(normal(old))
            .or_insert_with(|| new.clone());
        let reason = match old_source(old) {
            Ok(None) => continue,
            Ok(Some(source)) if source.hides() == Some(new.as_str()) => continue,
            Ok(Some(source)) => {
                let hidden = source.hides().and_then(|p| addresses.holder(p));
                let text = source.text();
                let taken = addresses.taken.get(&text);
                if hidden.is_none() && taken.is_none() {
                    redirects.entry(text).or_insert(new);
                    continue;
                }
                if taken == Some(&TakenBy::Redirect) && known.contains(old) {
                    continue;
                }
                LostReason::InUse
            }
            Err(reason) => reason,
        };
        lost.insert(LostAddress {
            address: old.to_owned(),
            reason,
            to: served(&new),
        });
    }
    let redirects = redirects
        .into_iter()
        .map(|(from, to)| RedirectPlan { from, to })
        .collect();
    (redirects, lost.into_iter().collect())
}

/// An old address as a redirect starts from it. `None` for the start page,
/// which stays the start page.
fn old_source(old: &str) -> Result<Option<Source>, LostReason> {
    let address = old.split('#').next().unwrap_or("");
    let address = match address.split_once('?') {
        Some((path, query)) if !is_page_query(query) => path,
        _ => address,
    };
    Source::parse(address).map(Some).or_else(|_| {
        let (path, query) = address.split_once('?').unwrap_or((address, ""));
        let path = percent_decode(path);
        let path = path.trim_matches('/');
        if query.is_empty() && (path.is_empty() || path == "index.html") {
            Ok(None)
        } else if path.len() + query.len() >= MAX_SOURCE_LEN {
            Err(LostReason::TooLong)
        } else if served_name(path).is_some() {
            Err(LostReason::Reserved)
        } else {
            Err(LostReason::Characters)
        }
    })
}

/// Read every text once: which links have a new address, which files are shown.
fn texts(
    bundle: &ImportBundle,
    pages: &[PagePlan],
    collections: &[CollectionPlan],
    moved: &Moved,
) -> (LinkPlan, BTreeMap<String, Uses>) {
    let mut survey = Survey {
        moved,
        files: bundle.media.iter().map(|m| m.key.as_str()).collect(),
        links: LinkPlan::default(),
        used: BTreeMap::new(),
    };
    for (page, plan) in bundle.pages.iter().zip(pages) {
        if !plan.action.writes() {
            continue;
        }
        let origin = || Origin {
            collection: String::new(),
            id: page.id.clone(),
            title: page.title.clone(),
        };
        survey.text(&page.body, &origin);
        if let Some(layout) = &page.layout {
            survey.layout(layout, &origin);
        }
        for one in page.image.iter().chain(&page.seo.image) {
            survey.file(&one.key, &origin);
        }
    }
    for (c, plan) in bundle.collections.iter().zip(collections) {
        let kept: BTreeSet<&str> = plan
            .fields
            .iter()
            .filter(|f| f.target != FieldTarget::Skip)
            .map(|f| f.source.as_str())
            .collect();
        for (item, plan) in c.items.iter().zip(&plan.items) {
            if !plan.action.writes() {
                continue;
            }
            let origin = || Origin {
                collection: c.key.clone(),
                id: item.id.clone(),
                title: item.title.clone(),
            };
            if let Some(body) = item.body.as_deref().filter(|_| kept.contains(BODY)) {
                survey.text(body, &origin);
            }
            let own = item.image.iter().filter(|_| kept.contains(IMAGE));
            for one in own.chain(&item.seo.image) {
                survey.file(&one.key, &origin);
            }
            for (key, value) in &item.values {
                if kept.contains(key.as_str()) {
                    survey.value(value, &origin);
                }
            }
        }
    }
    (survey.links, survey.used)
}

struct Survey<'a> {
    moved: &'a Moved,
    /// Media keys.
    files: BTreeSet<&'a str>,
    links: LinkPlan,
    used: BTreeMap<String, Uses>,
}

impl Survey<'_> {
    fn value(&mut self, value: &FieldValue, origin: &dyn Fn() -> Origin) {
        match value {
            FieldValue::RichText(html) => self.text(html, origin),
            FieldValue::Media(one) => self.file(&one.key, origin),
            FieldValue::Gallery(list) => list.iter().for_each(|one| self.file(&one.key, origin)),
            FieldValue::Rows(rows) => {
                let all = rows.iter().flat_map(BTreeMap::values);
                all.for_each(|value| self.value(value, origin));
            }
            _ => {}
        }
    }

    fn layout(&mut self, layout: &Layout, origin: &dyn Fn() -> Origin) {
        fn texts<'a>(node: &'a Node, out: &mut Vec<&'a str>) {
            out.extend(node.text.as_deref().filter(|t| t.contains('<')));
            node.children.iter().for_each(|child| texts(child, out));
        }
        let mut list = Vec::new();
        texts(&layout.tree, &mut list);
        for html in list {
            self.text(html, origin);
        }
        for props in layout.extras.values() {
            if let Some(href) = props.get("href").and_then(Value::as_str) {
                self.link(href, origin);
            }
            if let Some(src) = props.get("src").and_then(Value::as_str) {
                if self.files.contains(src) {
                    self.file(src, origin);
                }
            }
        }
    }

    fn text(&mut self, html: &str, origin: &dyn Fn() -> Origin) {
        let mut files = Vec::new();
        let mut link = |href: &str| {
            self.link(href, origin);
            Change::Keep
        };
        let mut image = |key: &str| {
            files.push(key.to_owned());
            Change::Keep
        };
        rewrite(html, &mut link, &mut image);
        for key in files {
            self.file(&key, origin);
        }
    }

    fn link(&mut self, href: &str, origin: &dyn Fn() -> Origin) {
        if self.files.contains(href) {
            self.file(href, origin);
            return;
        }
        if !is_internal(href) {
            return;
        }
        if self.moved.resolve(href).is_some() {
            self.links.updated += 1;
            return;
        }
        // The start page is always there.
        if self.moved.is_known(href) || normal(href).is_empty() {
            return;
        }
        self.links.broken += 1;
        if self.links.broken_list.len() < MAX_LISTED {
            self.links.broken_list.push(BrokenLink {
                href: href.to_owned(),
                origin: origin(),
            });
        }
    }

    fn file(&mut self, key: &str, origin: &dyn Fn() -> Origin) {
        match self.used.get_mut(key) {
            Some(uses) => uses.count += 1,
            None => {
                let uses = Uses {
                    count: 1,
                    first: origin(),
                };
                self.used.insert(key.to_owned(), uses);
            }
        }
    }
}

fn media(bundle: &ImportBundle, used: &BTreeMap<String, Uses>) -> MediaPlan {
    let mut plan = MediaPlan::default();
    let mut hosts: BTreeMap<String, usize> = BTreeMap::new();
    for m in &bundle.media {
        let Some(uses) = used.get(&m.key) else {
            plan.unused += 1;
            continue;
        };
        let host = match &m.source {
            MediaSource::Url(url) => {
                plan.download += 1;
                url::Url::parse(url)
                    .ok()
                    .and_then(|u| u.host_str().map(str::to_owned))
            }
            MediaSource::Archive(_) => {
                plan.archive += 1;
                None
            }
            MediaSource::Inline(_) => {
                plan.inline += 1;
                None
            }
        };
        if let Some(host) = &host {
            *hosts.entry(host.clone()).or_default() += 1;
        }
        plan.files.push(MediaFile {
            key: m.key.clone(),
            file_name: m.file_name.clone(),
            uses: uses.count,
            used_in: uses.first.clone(),
            host,
        });
    }
    plan.hosts = hosts
        .into_iter()
        .map(|(name, files)| Host { name, files })
        .collect();
    plan.hosts.sort_by_key(|h| std::cmp::Reverse(h.files));
    plan
}

fn counts(
    bundle: &ImportBundle,
    pages: &[PagePlan],
    collections: &[CollectionPlan],
    media: &MediaPlan,
) -> Counts {
    let mut counts = Counts {
        authors: bundle.authors.len(),
        media: media.files.len(),
        menus: bundle.menus.len(),
        ..Counts::default()
    };
    let mut add = |action: Action, status: Status| {
        if !action.writes() {
            counts.skipped += usize::from(action == Action::Skip);
            return false;
        }
        match status {
            Status::Published => counts.published += 1,
            Status::Draft => counts.drafts += 1,
        }
        true
    };
    let pages = pages.iter().filter(|p| add(p.action, p.status)).count();
    let items = collections
        .iter()
        .flat_map(|c| &c.items)
        .filter(|i| add(i.action, i.status))
        .count();
    counts.pages = pages;
    counts.items = items;
    counts
}
