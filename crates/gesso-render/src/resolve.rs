//! Bindings and collection lists turned into plain content.
//!
//! [`Resolver::resolve`] takes a tree with bindings and gives back the tree a
//! visitor gets: lists repeated, texts and addresses filled in, nodes whose
//! value is empty left out. [`Resolver::view`] gives the same values by node
//! id for the editor canvas. Nothing here reads or writes anything else.

use crate::error::RenderError;
use crate::format::Formats;
use crate::html::MAX_TREE_DEPTH;
use crate::local::Local;
use crate::model::{
    Collection, CollectionItem, FieldValue, ImageAsset, RenderNode, RenderNodeKind, RenderSite,
};
use crate::sanitize::{sanitize_url, UrlKind};
use gesso_core::content::address::sort_text;
use gesso_core::content::binding::{Source, CURRENT, POSITION};
use gesso_core::content::{
    validate_id, value, Dir, Filter, FilterOp, ListConfig, SortKey, MAX_LIST_ITEMS,
};
use gesso_core::zone::Zone;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::borrow::Cow;
use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};

/// Most nodes one page can grow to. A list that would pass it ends early and
/// is reported in [`Resolved::cut`].
pub const MAX_RESOLVED_NODES: usize = 100_000;
/// Most bytes that the values of items can add to one page. Many nodes can
/// repeat the same long article, so counting nodes is not enough.
pub const MAX_RESOLVED_BYTES: usize = 16 << 20;
/// The same for what [`Resolver::view`] gives the canvas.
pub const MAX_VIEW_BYTES: usize = 4 << 20;
/// Most bytes of one text that the canvas gets for an entry of a list.
const MAX_ENTRY_TEXT: usize = 10_000;
/// Orders for the item that a page shows, kept for the next page of its list.
/// Each item can have its own, so only the last ones stay.
const MAX_OWN_ORDERS: usize = 8;
/// A node without any text, about.
const NODE_BYTES: usize = 100;

/// Published items of a site, ready to be looked up. Building it reads every
/// item once; share one between the pages of a publish.
pub struct Resolver<'a> {
    collections: &'a [Collection],
    slugs: Arc<HashMap<&'a str, usize>>,
    ids: Arc<HashMap<&'a str, (usize, usize)>>,
    /// Set on a site with several languages.
    tongue: Option<Tongue>,
    formats: Formats,
    zone: Zone,
    /// Items of a collection in a wanted order, by collection, sort and
    /// filter, so that pages with the same list share the work.
    orders: Mutex<HashMap<(usize, String), Order>>,
    /// The same orders by the item a reference field points at. Without them
    /// every author page would look at every post.
    pointing: Mutex<HashMap<(usize, String), Pointing>>,
    /// The last orders of lists that compare with the item around them.
    /// Without them every page of an author would look at all their posts.
    own: Mutex<VecDeque<((usize, String), Order)>>,
    /// Set when only a part of the items is here.
    partly: Option<&'a Partly>,
    gaps: Mutex<Gaps>,
    /// How the items look from one page, and the way to look them up without.
    local: Option<(&'a Local<'a>, &'a Resolver<'a>)>,
}

/// The language that the lists and references of a page are in.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tongue {
    pub lang: String,
    /// In front of the addresses, and of the slugs of its items. Empty for the
    /// main language.
    pub folder: String,
    /// Items by the id of the same one in another language.
    pub twins: Arc<HashMap<String, String>>,
}

impl Tongue {
    /// The same item in this language, by its id.
    #[must_use]
    pub fn twin(&self, id: &str) -> Option<&str> {
        self.twins.get(id).map(String::as_str)
    }

    /// The ids that are the same item as this one for a list in this language.
    #[must_use]
    pub fn same<'i>(&'i self, id: &'i str) -> Vec<&'i str> {
        let own = self.twin(id).unwrap_or(id);
        let others = self.twins.iter().filter(|(_, twin)| *twin == own);
        let others = others.map(|(other, _)| other.as_str());
        others.chain([own]).collect()
    }

    /// Whether an item with this slug is in this language.
    #[must_use]
    pub fn has(&self, slug: &str) -> bool {
        slug.split_once('/').map_or("", |(folder, _)| folder) == self.folder
    }
}

/// Positions in [`Collection::items`].
type Order = Arc<[u32]>;

/// Id of an item, and what points at it, in order.
type Pointing = Arc<HashMap<String, Vec<u32>>>;

/// One walk over one tree.
struct Pass<'r, 'a> {
    of: &'r Resolver<'a>,
    /// `None` while a list is put in order: what comes out counts then, not
    /// what was compared on the way.
    reads: Option<RefCell<Noted>>,
}

#[derive(Default)]
struct Noted {
    items: BTreeSet<String>,
    names: BTreeSet<String>,
    lists: Vec<ListRead>,
}

impl<'a> std::ops::Deref for Pass<'_, 'a> {
    type Target = Resolver<'a>;

    fn deref(&self) -> &Resolver<'a> {
        self.of
    }
}

/// What a tree was filled from, besides the item it was shown for. As long as
/// all of it is the same, so is the result.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reads {
    /// Ids that were looked up, also those nothing was found for.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<String>,
    /// The same of those that only their title, slug and address were asked for.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lists: Vec<ListRead>,
    /// Paths of this site that its links are written for, sorted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<String>,
}

/// One page of a list. [`Resolver::shown`] says what is on it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListRead {
    pub collection: String,
    pub list: ListConfig,
    pub page: u32,
    /// It is spread over pages and its entries say their number.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub numbered: bool,
}

impl ListRead {
    /// The places among `matching` items that this page shows, and how many
    /// the list has over all its pages. `sort` is the order of the collection.
    #[must_use]
    pub fn window(&self, matching: usize, sort: &[SortKey]) -> (std::ops::Range<usize>, usize) {
        let (from, to) = page_of(&self.list, self.page, matching, is_stream(&self.list, sort));
        (from..to, total_of(&self.list, matching))
    }

    /// What the page says about the list besides its items, see [`Seen::about`],
    /// when that has `total` over all its pages. `sort` is the order of the
    /// collection.
    #[must_use]
    pub fn about(&self, total: usize, sort: &[SortKey]) -> [usize; 2] {
        let Some(per_page) = self.list.per_page else {
            return [total, 0];
        };
        let pages = pages_of(total, per_page) as usize;
        // The links to its pages are others than in a list that is counted from its
        // oldest end, also when the same items are on the first one.
        if !is_stream(&self.list, sort) {
            return [pages, 2];
        }
        // There a page only knows the pages next to it, so that one more changes no
        // others.
        if self.numbered {
            let offset = self.list.offset.unwrap_or(0) as usize;
            let (window, _) = self.window(offset + total, sort);
            return [total, window.start.saturating_sub(offset) + 1];
        }
        match self.page {
            0 | 1 => [pages, 0],
            page => [pages.saturating_sub(page as usize).min(2), 1],
        }
    }

    /// How many matching items have to be known at most, from the first one,
    /// to answer this. `None` when it says how many there are.
    #[must_use]
    pub fn enough(&self) -> Option<usize> {
        let limit = self.list.limit.filter(|_| self.list.per_page.is_none())?;
        Some(self.list.offset.unwrap_or(0) as usize + limit as usize)
    }

    /// Whether the item around the list decides what is in it.
    #[must_use]
    pub fn looks_around(&self) -> bool {
        let compares = |f: &Filter| f.value.as_str() == Some(CURRENT);
        self.list.near || self.list.filter.iter().any(compares)
    }
}

/// One page of a list, asked of a site that is only here in part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub read: ListRead,
    /// Id of the item around the list, when the filter compares with it.
    pub current: Option<String>,
    /// Folder of the language, on a site with several.
    pub folder: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Answer {
    /// Ids of the items on this page, in order. All of them are here.
    pub ids: Vec<String>,
    /// Over all pages, as [`ListRead::window`] says it.
    pub total: usize,
}

/// What is known of a site whose items are not all here. A [`Resolver`] that
/// has this fills in what it can and tells what it missed
/// ([`Resolver::gaps`]), so that a single page can be made without reading the
/// whole site.
#[derive(Debug, Default)]
pub struct Partly {
    /// Slugs of the collections with all their items.
    pub whole: BTreeSet<String>,
    pub answers: Vec<(Question, Answer)>,
}

impl Partly {
    #[must_use]
    pub fn answer(&self, question: &Question) -> Option<&Answer> {
        // A long list has many pages here, and the number is quickly compared.
        let page = question.read.page;
        let mut all = self.answers.iter();
        all.find_map(|(asked, answer)| {
            (asked.read.page == page && asked == question).then_some(answer)
        })
    }
}

/// What a [`Resolver`] was asked for and does not have.
#[derive(Debug, Default)]
pub struct Gaps {
    /// Ids of items. There may be none with such an id.
    pub items: BTreeSet<String>,
    pub lists: Vec<Question>,
}

/// The item an item template shows. It need not be one of the published ones.
#[derive(Debug, Clone, Copy)]
pub struct Current<'v> {
    pub collection: &'v str,
    pub item: &'v CollectionItem,
}

/// What a tree is shown for.
#[derive(Debug, Clone, Copy, Default)]
pub struct At<'v> {
    pub item: Option<Current<'v>>,
    /// Page of the list that is spread over pages. 0 and 1 are the first.
    pub page: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Resolved {
    /// Has no bindings left. The children of a list are its items.
    pub tree: RenderNode,
    /// The list that is spread over pages, when there is one.
    pub paging: Option<Paging>,
    pub cut: Vec<CutOff>,
    /// Nodes outside of lists that would make the page too large
    /// ([`MAX_RESOLVED_BYTES`]).
    pub left_out: Vec<String>,
    pub reads: Reads,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Paging {
    /// Node id of the list.
    pub node: String,
    pub collection: String,
    pub per_page: u32,
    pub total: usize,
    /// From 1. Past the end when the list has no such page.
    pub page: u32,
    /// At least 1, also for an empty list.
    pub pages: u32,
    /// See [`is_stream`].
    pub from_oldest: bool,
}

/// What one page of a list depends on.
#[derive(Debug, Clone)]
pub struct Seen<'a> {
    pub items: Vec<&'a CollectionItem>,
    /// What it says about the list besides them. As long as both are the same,
    /// so is the page.
    pub about: [usize; 2],
}

/// A list that has more items than it can show, and does not say so itself
/// with a limit or pages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CutOff {
    pub node: String,
    pub collection: String,
    pub shown: usize,
    pub total: usize,
}

/// What the binding of one node gives it.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Bound {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// `text` is HTML. It has not been cleaned yet.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub rich: bool,
    /// Images that rich `text` shows, by address.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub text_images: BTreeMap<String, ImageAsset>,
    /// Line breaks in `text` are shown.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub lines: bool,
    /// Safe to follow, or not here at all.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub href: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<ImageAsset>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub datetime: Option<String>,
    /// There is nothing to show, so the published page leaves the node out.
    pub hidden: bool,
}

/// One node of a tree as the editor canvas needs it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum View {
    Node(Bound),
    List {
        /// One map per entry the list shows: the nodes inside it, by id.
        rows: Vec<BTreeMap<String, View>>,
        /// The item that each entry shows, so that the editor can open it.
        items: Vec<String>,
        /// Entries that match, before pages and the limits of a list.
        total: usize,
        #[serde(skip)]
        paging: Option<Paging>,
    },
}

/// One value on its way into a node.
#[derive(Clone, Copy)]
enum Val<'v> {
    Text(&'v str),
    Address(&'v str),
    Time(&'v str),
    Count(usize),
    Field(&'v FieldValue),
    Image(&'v ImageAsset),
}

#[derive(Clone, Copy)]
enum Entry<'v> {
    Row(&'v BTreeMap<String, FieldValue>),
    Image(&'v ImageAsset),
    Item(&'v CollectionItem),
}

/// An item that nodes further down can read.
#[derive(Clone, Copy)]
struct Scope<'v> {
    collection: &'v str,
    item: &'v CollectionItem,
    /// The value a list over one field of the item is at.
    entry: Option<(&'v str, Entry<'v>)>,
    /// Place in the list, from 1. `None` for the item of a template.
    index: Option<usize>,
    /// Whether only its name is noted so far, see [`Pass::named`].
    named: bool,
}

/// What a list shows. Each entry puts one or two scopes around the children.
struct Listed<'v> {
    entries: Vec<Vec<Scope<'v>>>,
    total: usize,
    paging: Option<Paging>,
    cut: bool,
}

struct Walk<'v> {
    at: At<'v>,
    nodes: usize,
    bytes: usize,
    left_out: Vec<String>,
    paging: Option<Paging>,
    cut: Vec<CutOff>,
    /// What the lists of the section at hand came to.
    around: Around,
}

#[derive(Clone, Copy, Default)]
struct Around {
    /// A list that is not to be seen without items has none.
    hidden: bool,
    /// Another one has something to show.
    filled: bool,
}

/// `tree` with the items of `site` in place, unless there is nothing to fill
/// in or it is too deep to walk; the writer refuses such a tree by itself.
pub(crate) fn resolved<'t>(site: &RenderSite, tree: &'t RenderNode) -> Cow<'t, RenderNode> {
    if !tree.is_bound() {
        return Cow::Borrowed(tree);
    }
    match Resolver::new(&site.collections, &site.lang)
        .in_zone(&site.zone)
        .resolve(tree, At::default())
    {
        Ok(done) => Cow::Owned(done.tree),
        Err(_) => Cow::Borrowed(tree),
    }
}

impl RenderNode {
    /// Whether a binding is left anywhere in this tree.
    #[must_use]
    pub fn is_bound(&self) -> bool {
        fn any(node: &RenderNode, level: usize) -> bool {
            node.binding.is_some()
                || (level < MAX_TREE_DEPTH && node.children.iter().any(|c| any(c, level + 1)))
        }
        any(self, 0)
    }
}

impl<'a> Resolver<'a> {
    #[must_use]
    pub fn new(collections: &'a [Collection], lang: &str) -> Self {
        let mut ids = HashMap::new();
        let mut slugs = HashMap::new();
        for (c, collection) in collections.iter().enumerate() {
            slugs.insert(collection.slug.as_str(), c);
            for (i, item) in collection.items.iter().enumerate() {
                ids.insert(item.id.as_str(), (c, i));
            }
        }
        Self {
            collections,
            slugs: Arc::new(slugs),
            ids: Arc::new(ids),
            tongue: None,
            formats: Formats::new(lang),
            zone: Zone::default(),
            orders: Mutex::default(),
            pointing: Mutex::default(),
            own: Mutex::default(),
            partly: None,
            gaps: Mutex::default(),
            local: None,
        }
    }

    /// The same items for pages in this language: lists show what is in it, and
    /// references lead to it. What has no page of its own and was not translated
    /// stands as it is, such as the people of a team.
    #[must_use]
    pub fn speaking(&self, tongue: Tongue) -> Self {
        Self {
            collections: self.collections,
            slugs: Arc::clone(&self.slugs),
            ids: Arc::clone(&self.ids),
            formats: Formats::new(&tongue.lang),
            tongue: Some(tongue),
            zone: self.zone.clone(),
            orders: Mutex::default(),
            pointing: Mutex::default(),
            own: Mutex::default(),
            partly: self.partly,
            gaps: Mutex::default(),
            local: None,
        }
    }

    /// The same items as a page of one location sees them. It takes the orders
    /// of its lists from this one, so making it costs next to nothing.
    #[must_use]
    pub fn from<'b>(&'b self, local: &'b Local<'b>) -> Resolver<'b> {
        Resolver {
            collections: self.collections,
            slugs: Arc::clone(&self.slugs),
            ids: Arc::clone(&self.ids),
            formats: self.formats.clone(),
            tongue: self.tongue.clone(),
            zone: self.zone.clone(),
            orders: Mutex::default(),
            pointing: Mutex::default(),
            own: Mutex::default(),
            partly: self.partly,
            gaps: Mutex::default(),
            local: Some((local, self)),
        }
    }

    /// An item, as this page sees it.
    fn at(&self, c: usize, i: usize) -> &'a CollectionItem {
        let item = &self.collections[c].items[i];
        let own = self.local.and_then(|(local, _)| local.own.get(&item.id));
        own.unwrap_or(item)
    }

    /// Id of the same item in the language of this, if there is one.
    #[must_use]
    pub fn twin(&self, id: &str) -> Option<&str> {
        self.tongue.as_ref()?.twin(id)
    }

    /// One id for all that are the same in different languages.
    fn same<'i>(&'i self, id: &'i str) -> &'i str {
        self.twin(id).unwrap_or(id)
    }

    /// A slug without the folder of its language.
    fn bare<'i>(&self, slug: &'i str) -> &'i str {
        let own = slug.split_once('/').filter(|_| self.tongue.is_some());
        own.map_or(slug, |(_, own)| own)
    }

    /// Whether a list shows this one in its language.
    fn speaks(&self, item: &CollectionItem) -> bool {
        let Some(tongue) = &self.tongue else {
            return true;
        };
        let original = || {
            let twin = tongue.twin(&item.id);
            item.url.is_none()
                && !item.slug.contains('/')
                && !twin.is_some_and(|twin| self.ids.contains_key(twin))
        };
        tongue.has(&item.slug) || original()
    }

    /// Only a part of the items is here.
    #[must_use]
    pub fn partly(mut self, known: &'a Partly) -> Self {
        self.partly = Some(known);
        self
    }

    /// What was asked for in vain so far, and forget it.
    #[must_use]
    pub fn gaps(&self) -> Gaps {
        std::mem::take(&mut *self.gaps.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn miss(&self, add: impl FnOnce(&mut Gaps)) {
        if let Some((_, whole)) = self.local {
            return whole.miss(add);
        }
        if self.partly.is_some() {
            add(&mut self.gaps.lock().unwrap_or_else(PoisonError::into_inner));
        }
    }

    pub fn zone(&self) -> &Zone {
        &self.zone
    }

    /// Days and times as clocks in `zone` show them, instead of in UTC.
    #[must_use]
    pub fn in_zone(mut self, zone: &Zone) -> Self {
        self.zone = zone.clone();
        self
    }

    fn pass(&self, noted: bool) -> Pass<'_, 'a> {
        Pass {
            of: self,
            reads: noted.then(RefCell::default),
        }
    }

    /// A published item by its id.
    #[must_use]
    pub fn item(&self, id: &str) -> Option<Current<'a>> {
        let twin = self.twin(id).and_then(|twin| {
            let found = self.ids.get(twin);
            if found.is_none() {
                self.miss(|gaps| {
                    gaps.items.insert(twin.to_owned());
                });
            }
            found
        });
        let own = self.ids.get(id);
        if own.is_none() {
            // Also when the twin is there: what is remembered of a page counts both.
            self.miss(|gaps| {
                gaps.items.insert(id.to_owned());
            });
        }
        let &(c, i) = twin.or(own)?;
        let collection = &self.collections[c];
        Some(Current {
            collection: &collection.slug,
            item: self.at(c, i),
        })
    }

    /// Items of a collection as a list with these options goes through them,
    /// over all its pages. Without a limit it is all of them.
    #[must_use]
    pub fn list(
        &self,
        collection: &str,
        config: &ListConfig,
        current: Option<Current<'_>>,
    ) -> Vec<&'a CollectionItem> {
        let Some(&c) = self.slugs.get(collection) else {
            return Vec::new();
        };
        if config.near {
            let near = self.near(c, config, current);
            return near.iter().map(|&i| self.at(c, i as usize)).collect();
        }
        let limit = config.limit.map_or(usize::MAX, |n| n as usize);
        let order = self.order(c, config, current, usize::MAX);
        order
            .iter()
            .skip(config.offset.unwrap_or(0) as usize)
            .take(limit)
            .map(|&i| self.at(c, i as usize))
            .collect()
    }

    /// The tree a visitor gets.
    ///
    /// # Errors
    ///
    /// When the tree is deeper than a page can be.
    pub fn resolve<'v>(
        &'v self,
        tree: &'v RenderNode,
        at: At<'v>,
    ) -> Result<Resolved, RenderError> {
        let mut walk = Walk {
            at,
            nodes: 0,
            bytes: 0,
            left_out: Vec::new(),
            paging: None,
            cut: Vec::new(),
            around: Around::default(),
        };
        let pass = self.pass(true);
        let tree = pass
            .node(tree, &self.around(at), 0, &mut walk)?
            .unwrap_or_else(|| RenderNode {
                binding: None,
                text: None,
                children: Vec::new(),
                ..tree.clone()
            });
        let (paging, cut, left_out) = (walk.paging, walk.cut, walk.left_out);
        let mut noted = pass.reads.map(RefCell::into_inner).unwrap_or_default();
        noted.names.retain(|id| !noted.items.contains(id));
        Ok(Resolved {
            tree,
            paging,
            cut,
            left_out,
            reads: Reads {
                items: noted.items.into_iter().collect(),
                names: noted.names.into_iter().collect(),
                lists: noted.lists,
                links: Vec::new(),
            },
        })
    }

    /// The values of every bound node that has an item, by node id. Long texts
    /// in lists are cut, and lists end early when there is too much to show on
    /// a canvas ([`MAX_VIEW_BYTES`]).
    pub fn view<'v>(&'v self, tree: &'v RenderNode, at: At<'v>) -> BTreeMap<String, View> {
        let mut out = BTreeMap::new();
        let mut budget = MAX_VIEW_BYTES;
        self.pass(false)
            .look(tree, &self.around(at), at, 0, &mut budget, &mut out);
        out
    }

    /// The entries on one page of a list, in order.
    #[must_use]
    pub fn shown(&self, read: &ListRead, current: Option<Current<'_>>) -> Seen<'a> {
        let Some(&c) = self.slugs.get(read.collection.as_str()) else {
            return Seen {
                items: Vec::new(),
                about: [0, 0],
            };
        };
        let slice = self.slice(c, &read.list, current, read.page);
        let shown = slice.shown().iter().map(|&i| self.at(c, i as usize));
        Seen {
            items: shown.collect(),
            about: read.about(slice.total, &self.collections[c].sort),
        }
    }

    /// What to ask of a collection that is only here in part, to know what is on
    /// this page of a list. `None` when it is here, or there is no such collection.
    #[must_use]
    pub fn question(&self, read: &ListRead, current: Option<Current<'_>>) -> Option<Question> {
        let slug = &read.collection;
        self.slugs.get(slug.as_str())?;
        self.partly.filter(|p| !p.whole.contains(slug))?;
        Some(self.asking(slug, &read.list, current, read.page))
    }

    fn asking(
        &self,
        slug: &str,
        config: &ListConfig,
        current: Option<Current<'_>>,
        page: u32,
    ) -> Question {
        let read = ListRead {
            collection: slug.to_owned(),
            list: config.clone(),
            page: config.per_page.map_or(1, |_| page.max(1)),
            numbered: false,
        };
        Question {
            current: current
                .filter(|_| read.looks_around())
                .map(|current| current.item.id.clone()),
            read,
            folder: self.tongue.as_ref().map(|tongue| tongue.folder.clone()),
        }
    }

    fn slice(
        &self,
        c: usize,
        config: &ListConfig,
        current: Option<Current<'_>>,
        page: u32,
    ) -> Slice {
        let offset = config.offset.unwrap_or(0) as usize;
        let slug = &self.collections[c].slug;
        if let Some(partly) = self.partly.filter(|p| !p.whole.contains(slug)) {
            return self.answered(partly, slug, config, current, page);
        }
        if config.near {
            let order = self.near(c, config, current);
            return Slice {
                first: 1,
                total: order.len(),
                from: 0,
                to: order.len(),
                order,
                from_oldest: false,
            };
        }
        // Only pages and lists without a limit have to know how many match.
        let enough = match (config.limit, config.per_page) {
            (Some(limit), None) => offset + limit as usize,
            _ => usize::MAX,
        };
        let order = self.order(c, config, current, enough);
        let from_oldest = is_stream(config, &self.collections[c].sort);
        let (from, to) = page_of(config, page, order.len(), from_oldest);
        Slice {
            first: from.saturating_sub(offset) + 1,
            total: total_of(config, order.len()),
            order,
            from,
            to,
            from_oldest,
        }
    }

    /// The same for a collection that is only here in part.
    fn answered(
        &self,
        partly: &Partly,
        slug: &str,
        config: &ListConfig,
        current: Option<Current<'_>>,
        page: u32,
    ) -> Slice {
        let question = self.asking(slug, config, current, page);
        let answer = partly.answer(&question).cloned().unwrap_or_else(|| {
            self.miss(|gaps| {
                if !gaps.lists.contains(&question) {
                    gaps.lists.push(question.clone());
                }
            });
            Answer::default()
        });
        let places = answer.ids.iter().filter_map(|id| self.ids.get(id.as_str()));
        let order: Order = places.map(|&(_, i)| i as u32).collect();
        let sort = self.slugs.get(slug).map(|&c| &*self.collections[c].sort);
        let sort = sort.unwrap_or_default();
        let offset = config.offset.unwrap_or(0) as usize;
        let (window, _) = question.read.window(offset + answer.total, sort);
        Slice {
            first: window.start.saturating_sub(offset) + 1,
            total: answer.total,
            from: 0,
            to: order.len(),
            order,
            from_oldest: is_stream(config, sort),
        }
    }

    /// Positions of the items next to `current`, see [`ListConfig::near`]. For
    /// an item that is not here yet it is where the list starts.
    fn near(&self, c: usize, config: &ListConfig, current: Option<Current<'_>>) -> Order {
        let plain = ListConfig {
            near: false,
            ..config.clone()
        };
        let all = self.order(c, &plain, current, usize::MAX);
        let own = current.and_then(|current| self.ids.get(current.item.id.as_str()));
        let own = own.filter(|(of, _)| *of == c).map(|&(_, i)| i as u32);
        // A filter may leave out the item itself, so its place among all counts.
        let places = self
            .local
            .map_or(self, |(_, whole)| whole)
            .places(c, &plain);
        let place = own.map(|own| places[own as usize]);
        let at = place.filter(|&place| place != u32::MAX).map_or(0, |place| {
            all.partition_point(|&i| places[i as usize] <= place)
        });
        let most = config.limit.unwrap_or(MAX_LIST_ITEMS) as usize;
        let (before, behind) = all.split_at(at);
        let next = behind.iter().chain(before.iter().rev()).copied();
        next.filter(|&i| Some(i) != own).take(most).collect()
    }

    /// The place of each item of a collection in the order of a list.
    fn places(&self, c: usize, config: &ListConfig) -> Order {
        let sort = self.sort_of(c, config);
        self.cached(c, &serde_json::json!(["places", sort]), || {
            let sorted = self.cached(c, &serde_json::json!([sort]), || self.sorted(c, sort));
            let mut places = vec![u32::MAX; self.collections[c].items.len()];
            for (place, &i) in (0..).zip(sorted.iter()) {
                places[i as usize] = place;
            }
            places.into()
        })
    }

    fn sort_of<'c>(&'c self, c: usize, config: &'c ListConfig) -> &'c [SortKey] {
        match config.sort.is_empty() {
            true => &self.collections[c].sort,
            false => &config.sort,
        }
    }

    /// Positions of the items a list is about, in order. It may stop after
    /// `enough` of them.
    fn order(
        &self,
        c: usize,
        config: &ListConfig,
        current: Option<Current<'_>>,
        enough: usize,
    ) -> Order {
        if let Some((local, whole)) = self.local {
            if !local.sees.cares(c) {
                return whole.order(c, config, current, enough);
            }
            let all = whole.order(c, config, current, usize::MAX);
            let seen = all.iter().copied();
            let seen = seen.filter(|&i| local.sees.sees(c, i as usize));
            return seen.take(enough).collect();
        }
        let collection = &self.collections[c];
        let sort = self.sort_of(c, config);
        let sorted = self.cached(c, &serde_json::json!([sort]), || self.sorted(c, sort));
        if config.filter.is_empty() {
            return sorted;
        }
        let keep = |enough: usize| -> Order {
            let pass = self.pass(false);
            let candidates = self.pointing_at(c, sort, &sorted, &config.filter, current);
            let candidates = candidates.as_deref().unwrap_or(&sorted);
            let matching = candidates.iter().copied().filter(|i| {
                let item = &collection.items[*i as usize];
                let scope = Scope {
                    collection: &collection.slug,
                    item,
                    entry: None,
                    index: None,
                    named: false,
                };
                config
                    .filter
                    .iter()
                    .all(|f| pass.matches(scope, f, current))
            });
            matching.take(enough).collect()
        };
        if config
            .filter
            .iter()
            .any(|f| f.value.as_str() == Some(CURRENT))
        {
            if enough < usize::MAX {
                return keep(enough);
            }
            let around = current.map(|around| (&around.item.id, &around.item.slug));
            let key = serde_json::json!([sort, config.filter, around]).to_string();
            return self.own((c, key), || keep(enough));
        }
        self.cached(c, &serde_json::json!([sort, config.filter]), || {
            keep(usize::MAX)
        })
    }

    fn cached(&self, c: usize, key: &Value, make: impl FnOnce() -> Order) -> Order {
        let key = (c, key.to_string());
        let found = |orders: &HashMap<_, Order>| orders.get(&key).cloned();
        let lock = || self.orders.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(order) = found(&lock()) {
            return order;
        }
        let order = make();
        lock().insert(key, Arc::clone(&order));
        order
    }

    fn own(&self, key: (usize, String), make: impl FnOnce() -> Order) -> Order {
        let lock = || self.own.lock().unwrap_or_else(PoisonError::into_inner);
        let known = lock()
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, o)| o.clone());
        known.unwrap_or_else(|| {
            let order = make();
            let mut own = lock();
            own.truncate(MAX_OWN_ORDERS - 1);
            own.push_front((key, Arc::clone(&order)));
            order
        })
    }

    fn sorted(&self, c: usize, sort: &[SortKey]) -> Order {
        let collection = &self.collections[c];
        let items = &collection.items;
        let pass = self.pass(false);
        let keys: Vec<Vec<Rank>> = items
            .iter()
            .map(|item| {
                let scope = Scope {
                    collection: &collection.slug,
                    item,
                    entry: None,
                    index: None,
                    named: false,
                };
                sort.iter().map(|k| pass.rank(scope, &k.field)).collect()
            })
            .collect();
        // From the oldest to the newest, equal ones go that way as well.
        let turned = sort.last().is_some_and(|key| {
            key.dir == Dir::Asc && matches!(key.field.as_str(), "$published_at" | "$updated_at")
        });
        let shown = (0..items.len() as u32).filter(|&i| self.speaks(&items[i as usize]));
        let mut order: Vec<u32> = shown.collect();
        order.sort_by(|a, b| {
            let (a, b) = (*a as usize, *b as usize);
            for (at, key) in sort.iter().enumerate() {
                let by = keys[a][at].compare(&keys[b][at], key.dir);
                if by != Ordering::Equal {
                    return by;
                }
            }
            let newest = items[b].newer(&items[a]);
            if turned {
                newest.reverse()
            } else {
                newest
            }
        });
        order.into()
    }

    /// The part of `sorted` that points at `current` with the field one of the
    /// filters compares with it. `None` when no filter says so.
    fn pointing_at(
        &self,
        c: usize,
        sort: &[SortKey],
        sorted: &[u32],
        filters: &[Filter],
        current: Option<Current<'_>>,
    ) -> Option<Vec<u32>> {
        let key = filters.iter().find_map(|f| {
            let points = f.value.as_str() == Some(CURRENT)
                && matches!(f.op, FilterOp::Eq | FilterOp::Contains);
            match Source::parse(&f.field) {
                Some(Source::Field(key)) if points => Some(key),
                _ => None,
            }
        })?;
        let Some(current) = current else {
            return Some(Vec::new());
        };
        let at = (c, serde_json::json!([sort, key]).to_string());
        let lock = || self.pointing.lock().unwrap_or_else(PoisonError::into_inner);
        let known = lock().get(&at).cloned();
        let pointing = known.unwrap_or_else(|| {
            let items: &'a [CollectionItem] = &self.collections[c].items;
            let mut by: HashMap<String, Vec<u32>> = HashMap::new();
            for &i in sorted {
                let mut add = |id: &'a str| {
                    let all = by.entry(self.same(id).to_owned()).or_default();
                    if all.last() != Some(&i) {
                        all.push(i);
                    }
                };
                match items[i as usize].data.get(key) {
                    Some(FieldValue::Ref(id)) => add(id),
                    Some(FieldValue::Refs(ids)) => ids.iter().for_each(|id| add(id)),
                    _ => {}
                }
            }
            let by = Arc::new(by);
            lock().insert(at, Arc::clone(&by));
            by
        });
        let found = pointing.get(self.same(&current.item.id));
        Some(found.cloned().unwrap_or_default())
    }
}

impl<'a> Pass<'_, 'a> {
    fn note(&self, add: impl FnOnce(&mut Noted)) {
        if let Some(reads) = &self.reads {
            add(&mut reads.borrow_mut());
        }
    }

    /// [`Resolver::item`], noted.
    fn item(&self, id: &str) -> Option<Current<'a>> {
        self.note(|noted| {
            if !noted.items.contains(id) {
                noted.items.insert(id.to_owned());
            }
        });
        self.of.item(id)
    }

    /// The same for who asks only for what [`is_name`] says.
    fn named(&self, id: &str) -> Option<&'a CollectionItem> {
        self.note(|noted| {
            if !noted.names.contains(id) {
                noted.names.insert(id.to_owned());
            }
        });
        self.of.item(id).map(|found| found.item)
    }

    /// More than the name of this one is read.
    fn note_all(&self, scope: Scope<'_>) {
        if scope.named {
            self.item(&scope.item.id);
        }
    }

    fn look<'v>(
        &'v self,
        node: &'v RenderNode,
        scopes: &[Scope<'v>],
        at: At<'v>,
        level: usize,
        budget: &mut usize,
        out: &mut BTreeMap<String, View>,
    ) {
        if level >= MAX_TREE_DEPTH || *budget == 0 {
            return;
        }
        *budget = budget.saturating_sub(NODE_BYTES);
        if node.kind == RenderNodeKind::CollectionList {
            let Some(listed) = self.listed(node, scopes, at) else {
                return;
            };
            let mut rows = Vec::with_capacity(listed.entries.len());
            let mut items = Vec::with_capacity(listed.entries.len());
            for entry in &listed.entries {
                let inner = [scopes, entry].concat();
                let mut row = BTreeMap::new();
                for child in &node.children {
                    self.look(child, &inner, at, level + 1, budget, &mut row);
                }
                // Half an entry would look like one with empty fields.
                if *budget == 0 && !node.children.is_empty() {
                    break;
                }
                rows.push(row);
                items.extend(entry.last().map(|scope| scope.item.id.clone()));
            }
            let (total, paging) = (listed.total, listed.paging);
            let list = View::List {
                rows,
                items,
                total,
                paging,
            };
            out.insert(node.id.clone(), list);
            return;
        }
        if let Some(mut bound) = self.bound(node, scopes) {
            if scopes.iter().any(|scope| scope.index.is_some()) {
                bound.shorten(MAX_ENTRY_TEXT);
            }
            *budget = budget.saturating_sub(bound.bytes());
            // A text that does not fit is not sent, whoever asks for how much.
            if *budget > 0 {
                out.insert(node.id.clone(), View::Node(bound));
            }
        }
        for child in &node.children {
            self.look(child, scopes, at, level + 1, budget, out);
        }
    }

    /// `None` for a node that is left out.
    fn node<'v>(
        &'v self,
        node: &'v RenderNode,
        scopes: &[Scope<'v>],
        level: usize,
        walk: &mut Walk<'v>,
    ) -> Result<Option<RenderNode>, RenderError> {
        if level >= MAX_TREE_DEPTH {
            return Err(RenderError::MaxDepth);
        }
        walk.nodes += 1;
        let list = node.kind == RenderNodeKind::CollectionList && node.binding.is_some();
        let bound = if list { None } else { self.bound(node, scopes) };
        if bound.as_ref().is_some_and(|b| b.hidden) {
            return Ok(None);
        }
        // Everything but the children and the binding.
        let mut out = RenderNode {
            id: node.id.clone(),
            kind: node.kind,
            style: node.style.clone(),
            look: node.look.clone(),
            classes: node.classes.clone(),
            text: node.text.clone(),
            rich: node.rich,
            binding: None,
            format: None,
            datetime: node.datetime.clone(),
            href: node.href.clone(),
            anchor: node.anchor.clone(),
            level: node.level,
            image: node.image.clone(),
            text_images: node.text_images.clone(),
            special: node.special.clone(),
            local: None,
            children: Vec::with_capacity(node.children.len()),
        };
        if list {
            let Some(listed) = self.listed(node, scopes, walk.at) else {
                return Ok(None);
            };
            let config = node.binding.as_ref().and_then(|b| b.list.as_ref());
            let says = config.and_then(|l| l.empty.as_deref());
            if !listed.entries.is_empty() || says.is_some_and(|t| !t.trim().is_empty()) {
                walk.around.filled = true;
            } else if config.is_some_and(|l| l.hide_empty) {
                walk.around.hidden = true;
                return Ok(None);
            }
            self.repeat(node, &listed, scopes, level, walk, &mut out)?;
            return Ok(Some(out));
        }
        let section = node.kind == RenderNodeKind::Section;
        let outer = section.then(|| std::mem::take(&mut walk.around));
        if let Some(bound) = bound {
            let bytes = walk.bytes.saturating_add(bound.bytes());
            if bytes > MAX_RESOLVED_BYTES {
                walk.left_out.push(node.id.clone());
                return Ok(None);
            }
            walk.bytes = bytes;
            bound.put_into(node, &mut out);
        }
        for child in &node.children {
            out.children
                .extend(self.node(child, scopes, level + 1, walk)?);
        }
        if let Some(outer) = outer {
            let own = std::mem::replace(&mut walk.around, outer);
            if own.hidden && !own.filled {
                return Ok(None);
            }
            walk.around.filled |= own.filled;
        }
        Ok(Some(out))
    }

    fn repeat<'v>(
        &'v self,
        node: &'v RenderNode,
        listed: &Listed<'v>,
        scopes: &[Scope<'v>],
        level: usize,
        walk: &mut Walk<'v>,
        out: &mut RenderNode,
    ) -> Result<(), RenderError> {
        let mut shown = 0;
        for entry in &listed.entries {
            if walk.nodes >= MAX_RESOLVED_NODES {
                break;
            }
            let inner = [scopes, entry].concat();
            let before = (out.children.len(), walk.left_out.len());
            for child in &node.children {
                out.children
                    .extend(self.node(child, &inner, level + 1, walk)?);
            }
            // Half an entry would look like one with empty fields.
            if walk.left_out.len() > before.1 {
                out.children.truncate(before.0);
                walk.left_out.truncate(before.1);
                break;
            }
            shown += 1;
        }
        let binding = node.binding.as_ref();
        if shown < listed.entries.len() || listed.cut {
            walk.cut.push(CutOff {
                node: node.id.clone(),
                collection: binding.map_or_else(String::new, |b| b.collection.clone()),
                shown,
                total: listed.total,
            });
        }
        if listed.entries.is_empty() {
            let empty = binding
                .and_then(|b| b.list.as_ref())
                .and_then(|l| l.empty.as_deref());
            if let Some(text) = empty.filter(|t| !t.trim().is_empty()) {
                let id = format!("{}-empty", node.id);
                out.children
                    .push(RenderNode::new(id, RenderNodeKind::Text).with_text(text));
            }
        }
        if walk.paging.is_none() {
            walk.paging.clone_from(&listed.paging);
        }
        Ok(())
    }

    /// The entries of a list node. `None` when it cannot be shown here: a list
    /// of a collection inside another list, where it would multiply.
    fn listed<'v>(
        &'v self,
        node: &'v RenderNode,
        scopes: &[Scope<'v>],
        at: At<'v>,
    ) -> Option<Listed<'v>> {
        let nothing = Listed {
            entries: Vec::new(),
            total: 0,
            paging: None,
            cut: false,
        };
        let Some(binding) = &node.binding else {
            return Some(nothing);
        };
        let default = ListConfig::default();
        let config = binding.list.as_ref().unwrap_or(&default);
        // Lists used to need a field, which meant nothing.
        let own = binding
            .field
            .as_ref()
            .zip(pick(scopes, &binding.collection));
        let mut from_oldest = false;
        let (entries, total) = if let Some((field, scope)) = own {
            let mut all = self.entries(scope, field);
            let len = all.len();
            let (from, to) = page_of(config, at.page, len, false);
            all.truncate(to);
            (all.split_off(from), total_of(config, len))
        } else {
            if scopes.iter().any(|s| s.index.is_some()) {
                return None;
            }
            self.note(|noted| {
                noted.lists.push(ListRead {
                    collection: binding.collection.clone(),
                    list: config.clone(),
                    page: config.per_page.map_or(1, |_| at.page.max(1)),
                    numbered: config.per_page.is_some() && says_places(node),
                });
            });
            let Some(&c) = self.slugs.get(binding.collection.as_str()) else {
                return Some(nothing);
            };
            let collection = &self.collections[c];
            let slice = self.slice(c, config, at.item, at.page);
            from_oldest = slice.from_oldest;
            let shown = slice.shown().iter().enumerate().map(|(n, &i)| {
                vec![Scope {
                    collection: &collection.slug,
                    item: self.at(c, i as usize),
                    entry: None,
                    index: Some(slice.first + n),
                    named: false,
                }]
            });
            (shown.collect(), slice.total)
        };
        let paging = config.per_page.map(|per_page| Paging {
            node: node.id.clone(),
            collection: binding.collection.clone(),
            per_page,
            total,
            page: at.page.max(1),
            pages: pages_of(total, per_page),
            from_oldest,
        });
        Some(Listed {
            cut: paging.is_none() && total > entries.len(),
            entries,
            total,
            paging,
        })
    }

    /// The values of one field that holds several.
    fn entries<'v>(&'v self, scope: Scope<'v>, field: &'v str) -> Vec<Vec<Scope<'v>>> {
        let own = |entry, index| Scope {
            entry: Some((field, entry)),
            index: Some(index),
            ..scope
        };
        self.note_all(scope);
        match scope.item.data.get(field) {
            Some(FieldValue::Rows(rows)) => (rows.iter().enumerate())
                .map(|(i, row)| vec![own(Entry::Row(row), i + 1)])
                .collect(),
            Some(FieldValue::Images(images)) => (images.iter().enumerate())
                .map(|(i, image)| vec![own(Entry::Image(image), i + 1)])
                .collect(),
            Some(FieldValue::Refs(ids)) => {
                // Most show no more of it than its name.
                let found = ids.iter().filter_map(|id| {
                    self.named(id);
                    self.of.item(id)
                });
                let entry = |(i, target): (usize, Current<'v>)| {
                    vec![
                        own(Entry::Item(target.item), i + 1),
                        Scope {
                            collection: target.collection,
                            item: target.item,
                            entry: None,
                            index: Some(i + 1),
                            named: true,
                        },
                    ]
                };
                found.enumerate().map(entry).collect()
            }
            _ => Vec::new(),
        }
    }

    fn rank(&self, scope: Scope<'_>, raw: &str) -> Rank {
        if raw == POSITION {
            return Rank::Number(scope.item.position as f64);
        }
        let mut out = Rank::Nothing;
        self.read(&[scope], scope, raw, &mut |val| {
            out = match val {
                Val::Text(s) | Val::Address(s) => Rank::text(s),
                Val::Time(s) => Rank::text(s),
                Val::Count(n) => Rank::Number(n as f64),
                Val::Field(FieldValue::Number(n)) => Rank::Number(*n),
                Val::Field(FieldValue::Boolean(b)) => Rank::Number(f64::from(u8::from(*b))),
                Val::Field(FieldValue::Ref(id)) => match self.named(id) {
                    Some(target) => Rank::text(&target.title),
                    None => Rank::Nothing,
                },
                Val::Field(value) => Rank::text(&value.display()),
                Val::Image(_) => Rank::Nothing,
            };
            true
        });
        out
    }

    fn matches(&self, scope: Scope<'_>, f: &Filter, current: Option<Current<'_>>) -> bool {
        let is_current = f.value.as_str() == Some(CURRENT);
        let mut filled = false;
        let mut hit = false;
        self.read(&[scope], scope, &f.field, &mut |val| {
            if val.is_empty() {
                return false;
            }
            filled = true;
            hit = f.op.takes_value()
                && if is_current {
                    current.is_some_and(|c| self.is_item(&f.field, val, c.item))
                } else {
                    self.compares(val, f)
                };
            hit
        });
        match f.op {
            FilterOp::Empty => !filled,
            FilterOp::NotEmpty => filled,
            // A box nobody ticked is not ticked.
            _ if !filled && f.value.is_boolean() => {
                (f.value.as_bool() == Some(false)) == (f.op != FilterOp::Ne)
            }
            FilterOp::Ne => !hit,
            _ => hit,
        }
    }

    fn is_item(&self, field: &str, val: Val<'_>, item: &CollectionItem) -> bool {
        match val {
            Val::Text(slug) => field == "$slug" && slug == item.slug,
            Val::Field(FieldValue::Ref(id)) => self.same(id) == self.same(&item.id),
            Val::Field(FieldValue::Refs(ids)) => {
                ids.iter().any(|id| self.same(id) == self.same(&item.id))
            }
            _ => false,
        }
    }

    /// Whether a filled value passes the filter. For `ne` it is the opposite
    /// question: whether it is equal.
    fn compares(&self, val: Val<'_>, f: &Filter) -> bool {
        let text = f.value.as_str().unwrap_or_default();
        let names = |id: &str| {
            let slug = self.named(id).map(|item| item.slug.as_str());
            self.same(id) == self.same(text)
                || slug.is_some_and(|slug| slug == text || self.bare(slug) == self.bare(text))
        };
        let ordered = |by: Ordering| match f.op {
            FilterOp::Gt => by == Ordering::Greater,
            FilterOp::Gte => by != Ordering::Less,
            FilterOp::Lt => by == Ordering::Less,
            FilterOp::Lte => by != Ordering::Greater,
            _ => by == Ordering::Equal,
        };
        let number = |n: f64| {
            f.value
                .as_f64()
                .and_then(|v| n.partial_cmp(&v))
                .is_some_and(ordered)
        };
        let plain = |s: &str| {
            if f.op == FilterOp::Contains {
                sort_text(s).contains(&sort_text(text))
            } else {
                s == text
            }
        };
        let moment = |s: &str| {
            if f.op == FilterOp::Contains {
                return s.contains(text);
            }
            // A day stands for all of it.
            if value::is_date(text) {
                let day = self.zone.day(s);
                let day = day.as_deref().or_else(|| s.get(..10));
                return day.is_some_and(|day| ordered(day.cmp(text)));
            }
            value::to_utc(text).is_some_and(|at| match s.len() {
                10 => (self.zone.day(&at)).is_some_and(|day| ordered(s.cmp(&day))),
                _ => ordered(s.cmp(&at)),
            })
        };
        match val {
            Val::Text(s) | Val::Address(s) => plain(s),
            Val::Time(s) => moment(s),
            Val::Count(n) => number(n as f64),
            Val::Image(_) => false,
            Val::Field(value) => match value {
                FieldValue::Text(s) | FieldValue::LongText(s) | FieldValue::Email(s) => plain(s),
                FieldValue::RichText(s) => plain(&crate::rich_text_plain(&s.html.get())),
                FieldValue::Number(n) => number(*n),
                FieldValue::Boolean(b) => f.value.as_bool() == Some(*b),
                FieldValue::Date(s) | FieldValue::Time(s) => moment(s),
                FieldValue::Choices(picked) => picked.iter().any(|p| p.value == text),
                FieldValue::Ref(id) => names(id),
                FieldValue::Refs(ids) => ids.iter().any(|id| names(id)),
                FieldValue::File(file) => plain(&file.name),
                FieldValue::Image(_) | FieldValue::Images(_) | FieldValue::Rows(_) => false,
            },
        }
    }

    /// Hand each value of `raw` to `take` until it returns true. A field with
    /// several rows or references behind a hop has several values.
    fn read<'v>(
        &'v self,
        scopes: &[Scope<'v>],
        scope: Scope<'v>,
        raw: &str,
        take: &mut dyn FnMut(Val<'v>) -> bool,
    ) -> bool {
        let item = scope.item;
        if !is_name(raw) && raw != "$index" {
            self.note_all(scope);
        }
        let entry = |key: &str| scope.entry.filter(|(k, _)| *k == key).map(|(_, e)| e);
        match Source::parse(raw) {
            Some(Source::System("$index")) => {
                match scopes.last().and_then(|innermost| innermost.index) {
                    Some(n) => take(Val::Count(n)),
                    None => false,
                }
            }
            Some(Source::System(name)) => system(item, name).is_some_and(take),
            Some(Source::Field(key)) => match entry(key) {
                Some(Entry::Image(image)) => take(Val::Image(image)),
                Some(Entry::Item(target)) => take(Val::Text(&target.title)),
                Some(Entry::Row(_)) => false,
                None => item.data.get(key).is_some_and(|v| take(Val::Field(v))),
            },
            Some(Source::Hop(key, sub)) => {
                let mut hop = |target: &'v CollectionItem| match sub.starts_with('$') {
                    true => system(target, sub).is_some_and(&mut *take),
                    false => target.data.get(sub).is_some_and(|v| take(Val::Field(v))),
                };
                let find = |id: &str| match is_name(sub) {
                    true => self.named(id),
                    false => self.item(id).map(|found| found.item),
                };
                match (entry(key), item.data.get(key)) {
                    (Some(Entry::Item(target)), _) => {
                        if !is_name(sub) {
                            self.item(&target.id);
                        }
                        hop(target)
                    }
                    (Some(Entry::Row(row)), _) => row.get(sub).is_some_and(|v| take(Val::Field(v))),
                    (Some(Entry::Image(_)), _) => false,
                    (None, Some(FieldValue::Ref(id))) => find(id).is_some_and(hop),
                    (None, Some(FieldValue::Refs(ids))) => {
                        ids.iter().filter_map(|id| find(id)).any(hop)
                    }
                    (None, Some(FieldValue::Rows(rows))) => rows
                        .iter()
                        .filter_map(|row| row.get(sub))
                        .any(|v| take(Val::Field(v))),
                    _ => false,
                }
            }
            None => false,
        }
    }

    fn all<'v>(&'v self, scopes: &[Scope<'v>], scope: Scope<'v>, raw: &str) -> Vec<Val<'v>> {
        let mut out = Vec::new();
        self.read(scopes, scope, raw, &mut |val| {
            if !val.is_empty() {
                out.push(val);
            }
            false
        });
        out
    }

    /// What `node` shows. `None` when it has no binding or no item.
    fn bound(&self, node: &RenderNode, scopes: &[Scope<'_>]) -> Option<Bound> {
        let binding = node.binding.as_ref()?;
        if node.kind == RenderNodeKind::CollectionList {
            return None;
        }
        let scope = pick(scopes, &binding.collection)?;
        let values = |raw: &str| self.all(scopes, scope, raw);
        let format = node.format.as_deref();
        let texts = |raw: &str| self.texts(&values(raw), format);
        let mut out = Bound::default();
        let mut hidden = false;
        let field = binding.field.as_deref();
        let own_href = binding.prop("href");
        match node.kind {
            RenderNodeKind::Image => {
                if let Some(raw) = binding.prop("src").or(field) {
                    out.image = values(raw).iter().find_map(|v| self.image(*v));
                    hidden = out.image.is_none();
                }
                if let Some(raw) = binding.prop("alt") {
                    let alt = texts(raw);
                    let image = out.image.get_or_insert_with(|| {
                        node.image
                            .clone()
                            .unwrap_or_else(|| ImageAsset::new("", ""))
                    });
                    image.alt = alt;
                }
            }
            RenderNodeKind::Embed => {
                if let Some(raw) = own_href.or(binding.prop("src")).or(field) {
                    out.href = values(raw).iter().find_map(|v| self.address(*v));
                    hidden = out.href.is_none();
                }
                out.text = binding.prop("label").map(texts).filter(|s| !s.is_empty());
            }
            _ => {
                if let Some(raw) = binding.prop("label").or(field) {
                    let shown = values(raw);
                    self.write(node, &shown, format, &mut out);
                    let empty = if out.rich {
                        value::is_empty(
                            gesso_core::content::FieldType::RichText,
                            &Value::String(out.text.clone().unwrap_or_default()),
                        )
                    } else {
                        out.text.as_deref().is_none_or(|s| s.trim().is_empty())
                    };
                    hidden = empty && node.children.is_empty();
                }
            }
        }
        if let RenderNodeKind::Link | RenderNodeKind::Button = node.kind {
            // Without its own address, a bound link points at what it shows.
            let raw = own_href.or(field.filter(|_| node.href.is_none()));
            if let Some(raw) = raw {
                out.href = values(raw).iter().find_map(|v| self.address(*v));
            }
            // The words of a link still say something without an address. A
            // button that leads nowhere does not.
            let useless =
                node.kind == RenderNodeKind::Button || binding.prop("label").or(field).is_none();
            if own_href.is_some() && out.href.is_none() && useless {
                hidden = node.children.is_empty();
            }
        }
        if node.kind == RenderNodeKind::Heading {
            let raw = own_href.map(values).unwrap_or_default();
            out.href = raw.iter().find_map(|v| self.address(*v));
        }
        if let Some(raw) = binding.prop("datetime") {
            out.datetime = values(raw).iter().find_map(|v| v.moment());
        }
        let nothing = |raw: &str| values(raw).is_empty();
        out.hidden = hidden || binding.prop("shown").is_some_and(nothing);
        Some(out)
    }

    fn write(&self, node: &RenderNode, shown: &[Val<'_>], format: Option<&str>, out: &mut Bound) {
        let rich = shown.iter().find_map(|v| match v {
            Val::Field(FieldValue::RichText(text)) => Some(text),
            _ => None,
        });
        if let Some(text) = rich {
            out.rich = true;
            out.text = Some(text.html.get().into_owned());
            out.text_images.clone_from(&text.images);
            return;
        }
        let text = self.texts(shown, format);
        out.lines = !node.rich
            && text.contains('\n')
            && shown
                .iter()
                .any(|v| matches!(v, Val::Field(FieldValue::LongText(_))));
        // A rich text node takes plain text as HTML, but not other values.
        let is_html = shown.iter().all(|v| {
            matches!(
                v,
                Val::Text(_) | Val::Field(FieldValue::Text(_) | FieldValue::LongText(_))
            )
        });
        out.rich = node.rich;
        out.text = Some(if node.rich && !is_html {
            let mut escaped = String::with_capacity(text.len());
            crate::escape::escape_text_into(&text, &mut escaped);
            escaped
        } else {
            text
        });
    }

    fn texts(&self, values: &[Val<'_>], format: Option<&str>) -> String {
        let each = values.iter().map(|v| self.text(*v, format));
        let mut out = String::new();
        for text in each.filter(|t| !t.is_empty()) {
            if !out.is_empty() {
                out.push_str(", ");
            }
            out.push_str(&text);
        }
        out
    }

    fn text(&self, val: Val<'_>, format: Option<&str>) -> String {
        let date = |s: &str| format.and_then(|f| self.formats.date(f, s));
        // A day stays the day it is. Only a moment depends on where it is read.
        let local = |s: &str| self.zone.local(s).unwrap_or_else(|| s.to_owned());
        let number = |n: f64| format.and_then(|f| self.formats.number(f, n));
        // An id of an item that is not online means nothing to a visitor.
        let name = |id: &str| match self.named(id) {
            Some(target) => target.title.clone(),
            None if validate_id(id).is_ok() => String::new(),
            None => id.to_owned(),
        };
        match val {
            Val::Text(s) | Val::Address(s) => s.to_owned(),
            Val::Time(s) => {
                let s = &*local(s);
                date(s).unwrap_or_else(|| s.get(..10).unwrap_or(s).to_owned())
            }
            Val::Count(n) => n.to_string(),
            Val::Image(image) => image.alt.clone(),
            Val::Field(value) => match value {
                FieldValue::Date(s) => date(s).unwrap_or_else(|| value.display()),
                FieldValue::Time(s) => {
                    let s = local(s);
                    date(&s).unwrap_or_else(|| FieldValue::Time(s).display())
                }
                FieldValue::Number(n) => number(*n).unwrap_or_else(|| value.display()),
                FieldValue::Ref(id) => name(id),
                FieldValue::Refs(ids) => {
                    let names: Vec<String> = ids.iter().map(|id| name(id)).collect();
                    let filled: Vec<&str> = names
                        .iter()
                        .map(String::as_str)
                        .filter(|n| !n.is_empty())
                        .collect();
                    filled.join(", ")
                }
                other => other.display(),
            },
        }
    }

    fn image(&self, val: Val<'_>) -> Option<ImageAsset> {
        match val {
            Val::Image(image) | Val::Field(FieldValue::Image(image)) => Some(image.clone()),
            Val::Field(FieldValue::Images(images)) => images.first().cloned(),
            Val::Field(FieldValue::File(file)) => Some(ImageAsset::new(&*file.src, "")),
            Val::Field(FieldValue::Text(src)) => Some(ImageAsset::new(&**src, "")),
            _ => None,
        }
        .filter(|image| sanitize_url(&image.src, UrlKind::Resource).is_some())
    }

    fn address(&self, val: Val<'_>) -> Option<String> {
        let page = |id: &str| match self.named(id) {
            Some(target) => target.url.clone(),
            None if validate_id(id).is_ok() => None,
            None => Some(id.to_owned()),
        };
        let raw = match val {
            Val::Text(s) | Val::Address(s) => s.to_owned(),
            Val::Image(image) => image.src.clone(),
            Val::Time(_) | Val::Count(_) => return None,
            Val::Field(value) => match value {
                FieldValue::Text(s) | FieldValue::LongText(s) => s.clone(),
                FieldValue::Email(s) => format!("mailto:{s}"),
                FieldValue::File(file) => file.src.clone(),
                FieldValue::Image(image) => image.src.clone(),
                FieldValue::Images(images) => images.first()?.src.clone(),
                FieldValue::Ref(id) => page(id)?,
                FieldValue::Refs(ids) => ids.iter().find_map(|id| page(id))?,
                _ => return None,
            },
        };
        sanitize_url(&raw, UrlKind::Link)
    }
}

/// The scope of the item a template shows.
impl Resolver<'_> {
    /// What nodes outside of lists can read: the location of the page, and the
    /// item it is about.
    fn around<'v>(&'v self, at: At<'v>) -> Vec<Scope<'v>> {
        let place = self.local.and_then(|(local, _)| local.place);
        let all = place.into_iter().chain(at.item);
        all.map(|current| Scope {
            collection: current.collection,
            item: current.item,
            entry: None,
            index: None,
            named: false,
        })
        .collect()
    }
}

/// The item a binding reads: the nearest one of its collection, else the
/// nearest one.
fn pick<'v>(scopes: &[Scope<'v>], collection: &str) -> Option<Scope<'v>> {
    let own = scopes.iter().rev().find(|s| s.collection == collection);
    own.or(scopes.last()).copied()
}

/// Whether this is what others call an item by, and where it is. Little that changes
/// in an item changes that.
fn is_name(source: &str) -> bool {
    matches!(source, "$title" | "$slug" | "$url")
}

fn system<'v>(item: &'v CollectionItem, name: &str) -> Option<Val<'v>> {
    Some(match name {
        "$url" => Val::Address(item.url.as_deref()?),
        "$slug" => Val::Text(&item.slug),
        "$title" => Val::Text(&item.title),
        "$author" => Val::Text(&item.author),
        "$published_at" => Val::Time(&item.published_at),
        "$updated_at" => Val::Time(&item.updated_at),
        _ => return None,
    })
}

/// The part of an order that one page of a list shows.
struct Slice {
    order: Order,
    from: usize,
    to: usize,
    /// Place of its first entry in the list, from 1.
    first: usize,
    /// Entries of the list over all its pages.
    total: usize,
    /// See [`is_stream`].
    from_oldest: bool,
}

impl Slice {
    fn shown(&self) -> &[u32] {
        &self.order[self.from..self.to]
    }
}

/// How many of `matching` entries a list shows over all its pages.
fn total_of(config: &ListConfig, matching: usize) -> usize {
    let left = matching.saturating_sub(config.offset.unwrap_or(0) as usize);
    config.limit.map_or(left, |limit| left.min(limit as usize))
}

/// How many pages `total` entries take. An empty list has one as well.
fn pages_of(total: usize, per_page: u32) -> u32 {
    let pages = total.div_ceil(per_page.max(1) as usize);
    u32::try_from(pages).unwrap_or(u32::MAX).max(1)
}

/// Whether a list that is spread over pages has the newest first. The first page
/// of such a list shows the newest, and the others are counted from the oldest
/// end: page 2 has the oldest entries for good. A new entry then changes the
/// first page and the one next to it, and not all of them. `sort` is the order
/// of the collection.
fn is_stream(config: &ListConfig, sort: &[SortKey]) -> bool {
    let sort = match config.sort.is_empty() {
        true => sort,
        false => &config.sort,
    };
    let newest = |key: &SortKey| key.field == "$published_at" && key.dir == Dir::Desc;
    config.per_page.is_some() && config.limit.is_none() && sort.first().is_none_or(newest)
}

/// Whether something in this list shows the number of an entry.
fn says_places(node: &RenderNode) -> bool {
    let own = |binding: &gesso_core::content::Binding| binding.sources().contains(&"$index");
    node.binding.as_ref().is_some_and(own) || node.children.iter().any(says_places)
}

/// The part of `len` items that a page shows.
fn page_of(config: &ListConfig, page: u32, len: usize, from_oldest: bool) -> (usize, usize) {
    let limit = match (config.limit, config.per_page) {
        (Some(limit), _) => limit,
        (None, None) => MAX_LIST_ITEMS,
        (None, Some(_)) => u32::MAX,
    };
    let from = (config.offset.unwrap_or(0) as usize).min(len);
    let to = from.saturating_add(limit as usize).min(len);
    match config.per_page {
        Some(per_page) => {
            let per_page = per_page.max(1) as usize;
            if from_oldest && page > 1 {
                let first = from.saturating_add(per_page).min(to);
                let above = |pages: u32| {
                    let entries = per_page.saturating_mul(pages as usize);
                    to.saturating_sub(entries).max(first)
                };
                return (above(page - 1), above(page - 2));
            }
            let start = from
                .saturating_add(per_page.saturating_mul(page.max(1) as usize - 1))
                .min(to);
            (start, start.saturating_add(per_page).min(to))
        }
        None => (from, to),
    }
}

/// Place of an item in one sort key. Nothing always comes last.
#[derive(Debug, PartialEq)]
enum Rank {
    Number(f64),
    Text(String),
    Nothing,
}

impl Rank {
    fn text(s: &str) -> Self {
        match sort_text(s) {
            s if s.is_empty() => Self::Nothing,
            s => Self::Text(s),
        }
    }

    fn compare(&self, other: &Self, dir: Dir) -> Ordering {
        let by = match (self, other) {
            (Self::Nothing, Self::Nothing) => return Ordering::Equal,
            (Self::Nothing, _) => return Ordering::Greater,
            (_, Self::Nothing) => return Ordering::Less,
            (Self::Number(a), Self::Number(b)) => a.total_cmp(b),
            (Self::Text(a), Self::Text(b)) => a.cmp(b),
            (Self::Number(_), Self::Text(_)) => Ordering::Less,
            (Self::Text(_), Self::Number(_)) => Ordering::Greater,
        };
        match dir {
            Dir::Asc => by,
            Dir::Desc => by.reverse(),
        }
    }
}

impl Val<'_> {
    fn is_empty(self) -> bool {
        match self {
            Self::Text(s) | Self::Address(s) | Self::Time(s) => s.trim().is_empty(),
            Self::Count(_) => false,
            Self::Image(image) => image.src.is_empty(),
            Self::Field(value) => value.is_empty(),
        }
    }

    /// The form the `datetime` attribute takes.
    fn moment(self) -> Option<String> {
        let raw = match self {
            Self::Time(s) => s,
            Self::Field(FieldValue::Date(s) | FieldValue::Time(s)) => s,
            _ => return None,
        };
        (value::is_date(raw) || value::to_utc(raw).is_some()).then(|| raw.to_owned())
    }
}

impl FieldValue {
    /// Nothing a visitor would see.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Text(s)
            | Self::LongText(s)
            | Self::Email(s)
            | Self::Date(s)
            | Self::Time(s)
            | Self::Ref(s) => s.trim().is_empty(),
            Self::RichText(s) => {
                let text = |s: &str| Value::String(s.to_owned());
                value::is_empty(
                    gesso_core::content::FieldType::RichText,
                    &text(&s.html.get()),
                )
            }
            Self::Number(_) | Self::Boolean(_) => false,
            Self::Image(image) => image.src.is_empty(),
            Self::File(file) => file.src.is_empty(),
            Self::Images(list) => list.is_empty(),
            Self::Choices(list) => list.is_empty(),
            Self::Refs(list) => list.is_empty(),
            Self::Rows(list) => list.is_empty(),
        }
    }
}

impl Bound {
    /// About how much memory it takes.
    fn bytes(&self) -> usize {
        let text = |s: &Option<String>| s.as_ref().map_or(0, String::len);
        let image = |i: &ImageAsset| {
            let sizes = i.variants.len() * NODE_BYTES;
            NODE_BYTES + i.src.len() + i.alt.len() + sizes
        };
        let images = self.image.iter().chain(self.text_images.values());
        text(&self.text)
            + text(&self.href)
            + text(&self.datetime)
            + images.map(image).sum::<usize>()
    }

    /// Cut the text to about `max` bytes, between two tags when it is HTML.
    fn shorten(&mut self, max: usize) {
        let Some(text) = self.text.as_mut().filter(|text| text.len() > max) else {
            return;
        };
        let whole = (0..=max).rev().find(|at| text.is_char_boundary(*at));
        let mut at = whole.unwrap_or(0);
        if self.rich {
            let (open, close) = (text[..at].rfind('<'), text[..at].rfind('>'));
            at = open.filter(|open| close < Some(*open)).unwrap_or(at);
        }
        text.truncate(at);
        text.push('…');
        let shown = |src: &String| text.contains(src.as_str());
        self.text_images.retain(|src, _| shown(src));
    }

    /// Put the values into `out`, a copy of `node`.
    fn put_into(self, node: &RenderNode, out: &mut RenderNode) {
        let Some(binding) = &node.binding else {
            return;
        };
        let has_text = match node.kind {
            RenderNodeKind::Image => false,
            RenderNodeKind::Embed => binding.prop("label").is_some(),
            _ => binding.prop("label").is_some() || binding.field.is_some(),
        };
        if has_text {
            out.text = self.text;
            out.rich = self.rich;
            out.text_images = self.text_images;
            if self.lines {
                let space = out.style.props.entry("white-space".into());
                space.or_insert_with(|| "pre-line".into());
            }
        }
        if self.image.is_some() {
            out.image = self.image;
        }
        let takes_href = match node.kind {
            RenderNodeKind::Link | RenderNodeKind::Button => {
                binding.prop("href").is_some() || (binding.field.is_some() && node.href.is_none())
            }
            RenderNodeKind::Embed => self.href.is_some(),
            RenderNodeKind::Heading => binding.prop("href").is_some(),
            _ => false,
        };
        if takes_href {
            out.href = self.href;
        }
        if self.datetime.is_some() {
            out.datetime = self.datetime;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{FileAsset, Picked};
    use crate::{render_page, RenderOptions, RenderPage};
    use gesso_core::content::Binding;
    use serde_json::json;

    fn text(s: &str) -> FieldValue {
        FieldValue::Text(s.into())
    }

    fn item(slug: &str, data: &[(&str, FieldValue)]) -> CollectionItem {
        let data = data.iter().map(|(k, v)| ((*k).to_owned(), v.clone()));
        CollectionItem {
            id: format!("id-{slug}"),
            slug: slug.into(),
            title: slug.to_uppercase(),
            url: Some(format!("/blog/{slug}/")),
            data: data.collect(),
            ..CollectionItem::default()
        }
    }

    #[test]
    fn an_old_list_that_names_a_field_repeats_its_collection() {
        let all = [posts(vec![item("a", &[("title", text("A"))])])];
        let resolver = Resolver::new(&all, "en");
        let old = json!({ "collection": "posts", "field": "title" });
        let tree = node("l", RenderNodeKind::CollectionList, old.clone()).with_child(node(
            "h",
            RenderNodeKind::Heading,
            old,
        ));
        let done = resolver.resolve(&tree, At::default()).unwrap();
        assert_eq!(done.tree.children[0].text.as_deref(), Some("A"));
    }

    #[test]
    fn a_page_in_another_language_lists_what_is_in_it() {
        let of = |author: &str| [("by", FieldValue::Ref(format!("id-{author}")))];
        let posts = posts(vec![
            item("one", &of("ana")),
            item("two", &of("bo")),
            item("pt/um", &of("ana")),
        ]);
        let person = |slug: &str| CollectionItem {
            url: None,
            ..item(slug, &[])
        };
        let mut team = Collection {
            slug: "team".into(),
            ..Collection::default()
        };
        team.items = vec![person("ana"), person("bo"), person("pt/ana")];
        let all = [posts, team];
        let main = Resolver::new(&all, "en");
        let twins = |pairs: &[(&str, &str)]| -> Arc<HashMap<String, String>> {
            let id = |slug: &str| format!("id-{slug}");
            Arc::new(pairs.iter().map(|(a, b)| (id(a), id(b))).collect())
        };
        let english = main.speaking(Tongue {
            lang: "en".into(),
            folder: String::new(),
            twins: twins(&[("pt/ana", "ana"), ("pt/um", "one")]),
        });
        let portuguese = main.speaking(Tongue {
            lang: "pt-BR".into(),
            folder: "pt".into(),
            twins: twins(&[("ana", "pt/ana"), ("one", "pt/um")]),
        });
        let slugs = |resolver: &Resolver<'_>, collection: &str, config: Value, by: Option<&str>| {
            let config = serde_json::from_value(config).unwrap();
            let current = by.map(|id| main.item(id).unwrap());
            let items = resolver.list(collection, &config, current);
            let slugs = items.iter().map(|i| i.slug.clone());
            slugs.collect::<Vec<String>>()
        };
        let sorted = || json!({ "sort": [{ "field": "$slug" }] });
        assert_eq!(slugs(&main, "posts", sorted(), None).len(), 3);
        assert_eq!(slugs(&english, "posts", sorted(), None), ["one", "two"]);
        assert_eq!(slugs(&portuguese, "posts", sorted(), None), ["pt/um"]);
        // Nobody has translated Bo, and there is no page of his to lead to.
        assert_eq!(slugs(&english, "team", sorted(), None), ["ana", "bo"]);
        assert_eq!(slugs(&portuguese, "team", sorted(), None), ["bo", "pt/ana"]);
        assert_eq!(portuguese.item("id-ana").unwrap().item.slug, "pt/ana");
        assert_eq!(portuguese.item("id-bo").unwrap().item.slug, "bo");
        let own = json!({ "filter": [{ "field": "by", "op": "eq", "value": "$current" }] });
        for by in ["id-ana", "id-pt/ana"] {
            assert_eq!(
                slugs(&portuguese, "posts", own.clone(), Some(by)),
                ["pt/um"]
            );
        }
        let named = json!({ "filter": [{ "field": "by", "op": "eq", "value": "ana" }] });
        assert_eq!(slugs(&portuguese, "posts", named, None), ["pt/um"]);
    }

    #[test]
    fn items_can_be_taken_in_the_order_of_a_list() {
        let mut all = posts(["a", "b", "c"].map(|s| item(s, &[])).into());
        all.sort = vec![SortKey::desc("$slug")];
        let all = [all];
        let resolver = Resolver::new(&all, "en");
        let slugs = |config: Value| -> Vec<&str> {
            let config = serde_json::from_value(config).unwrap();
            let items = resolver.list("posts", &config, None);
            items.iter().map(|i| i.slug.as_str()).collect()
        };
        assert_eq!(slugs(json!({})), ["c", "b", "a"]);
        assert_eq!(slugs(json!({ "offset": 1, "limit": 1 })), ["b"]);
        assert!(resolver
            .list("none", &ListConfig::default(), None)
            .is_empty());
    }

    /// An author with many posts has many pages. They look at the posts once.
    #[test]
    fn the_pages_of_a_list_about_an_item_share_its_order() {
        let by =
            |slug: &str, author: &str| item(slug, &[("author", FieldValue::Ref(author.into()))]);
        let all = [posts(vec![by("a", "ana"), by("b", "bo"), by("c", "ana")])];
        let resolver = Resolver::new(&all, "en");
        let config = |more: Value| -> ListConfig {
            let mut config = json!({
                "sort": [{ "field": "$slug", "dir": "asc" }],
                "filter": [{ "field": "author", "op": "eq", "value": CURRENT }],
            });
            config
                .as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            serde_json::from_value(config).unwrap()
        };
        let order = |who: &CollectionItem, config: &ListConfig, enough| {
            let current = Current {
                collection: "people",
                item: who,
            };
            resolver.order(0, config, Some(current), enough)
        };
        let id = |id: &str| CollectionItem {
            id: id.into(),
            ..item(id, &[])
        };
        let (ana, bo) = (id("ana"), id("bo"));
        let paged = config(json!({ "per_page": 1 }));

        let first = order(&ana, &paged, usize::MAX);
        assert_eq!(*first, [0, 2]);
        assert!(Arc::ptr_eq(&first, &order(&ana, &paged, usize::MAX)));
        assert_eq!(*order(&bo, &paged, usize::MAX), [1]);
        assert!(resolver.order(0, &paged, None, usize::MAX).is_empty());
        // A short list ends early and is not taken for the whole one.
        assert_eq!(*order(&ana, &config(json!({ "limit": 1 })), 1), [0]);
        assert_eq!(*order(&ana, &paged, usize::MAX), [0, 2]);
        // A filter by slug follows it, although the item is the same.
        let others =
            config(json!({ "filter": [{ "field": "$slug", "op": "ne", "value": CURRENT }] }));
        let renamed = CollectionItem {
            slug: "c".into(),
            ..id("x")
        };
        assert_eq!(*order(&id("x"), &others, usize::MAX), [0, 1, 2]);
        assert_eq!(*order(&renamed, &others, usize::MAX), [0, 1]);

        for i in 0..3 * MAX_OWN_ORDERS {
            order(&id(&format!("one-{i}")), &others, usize::MAX);
        }
        assert_eq!(resolver.own.lock().unwrap().len(), MAX_OWN_ORDERS);
    }

    fn posts(items: Vec<CollectionItem>) -> Collection {
        Collection {
            slug: "posts".into(),
            items,
            ..Collection::default()
        }
    }

    fn node(id: &str, kind: RenderNodeKind, binding: Value) -> RenderNode {
        let mut binding = binding;
        if binding["collection"].is_null() {
            binding["collection"] = "posts".into();
        }
        let binding: Binding = serde_json::from_value(binding).unwrap();
        binding.validate().unwrap();
        RenderNode::new(id, kind).with_binding(binding)
    }

    fn label(field: &str) -> RenderNode {
        node("t", RenderNodeKind::Text, json!({ "field": field }))
    }

    fn list(config: Value, child: RenderNode) -> RenderNode {
        let binding = json!({ "collection": "posts", "list": config });
        node("list", RenderNodeKind::CollectionList, binding).with_child(child)
    }

    fn resolve(collections: &[Collection], tree: &RenderNode, at: At<'_>) -> Resolved {
        Resolver::new(collections, "en").resolve(tree, at).unwrap()
    }

    /// The texts of a resolved list, in order.
    fn shown(tree: &RenderNode) -> Vec<&str> {
        let texts = tree.children.iter().filter_map(|c| c.text.as_deref());
        texts.collect()
    }

    fn slugs(collections: &[Collection], config: Value, at: At<'_>) -> String {
        shown(&resolve(collections, &list(config, label("$slug")), at).tree).join(" ")
    }

    #[test]
    fn a_button_without_its_address_is_left_out_and_a_link_keeps_its_words() {
        let all = [posts(vec![item("a", &[("title", text("A"))])])];
        let binding = json!({ "props": { "label": "title", "href": "site" } });
        for (kind, kept) in [(RenderNodeKind::Button, 0), (RenderNodeKind::Link, 1)] {
            let tree = list(json!({}), node("x", kind, binding.clone()));
            let out = resolve(&all, &tree, At::default()).tree;
            assert_eq!(out.children.len(), kept, "{out:?}");
        }
    }

    #[test]
    fn a_section_waits_until_its_list_has_items() {
        let heading = || RenderNode::new("h", RenderNodeKind::Heading).with_text("Topics");
        let section = |id: &str, children: Vec<RenderNode>| {
            let new = RenderNode::new(id, RenderNodeKind::Section);
            children.into_iter().fold(new, RenderNode::with_child)
        };
        let page = |children: Vec<RenderNode>| {
            let new = RenderNode::new("page", RenderNodeKind::Container);
            children.into_iter().fold(new, RenderNode::with_child)
        };
        let ids = |all: &[Collection], tree: &RenderNode| {
            let out = resolve(all, tree, At::default());
            let ids: Vec<String> = out.tree.children.iter().map(|c| c.id.clone()).collect();
            // It is still known what fills it.
            assert!(!out.reads.lists.is_empty());
            (ids, out.tree)
        };
        let none = [posts(Vec::new())];
        let some = [posts(vec![item("a", &[("title", text("A"))])])];
        let quiet = || list(json!({ "hide_empty": true }), label("title"));
        let tree = page(vec![
            section("intro", vec![heading()]),
            section("topics", vec![heading(), quiet()]),
        ]);
        assert_eq!(ids(&none, &tree).0, ["intro"]);
        assert_eq!(ids(&some, &tree).0, ["intro", "topics"]);
        // Only where somebody asked for it, and not instead of a text.
        for config in [json!({}), json!({ "hide_empty": true, "empty": "Soon" })] {
            let tree = page(vec![section(
                "topics",
                vec![heading(), list(config, label("title"))],
            )]);
            assert_eq!(ids(&none, &tree).0, ["topics"]);
        }
        // Another list of the section speaks for it, and an outer section has more to show.
        let other = list(json!({ "empty": "Soon" }), label("title"));
        for tree in [
            section("both", vec![quiet(), other]),
            section("outer", vec![heading(), section("inner", vec![quiet()])]),
        ] {
            let (kept, out) = ids(&none, &page(vec![tree]));
            assert_eq!(kept.len(), 1);
            assert_eq!(out.children[0].children.len(), 1, "{out:?}");
        }
        assert!(ids(&none, &page(vec![quiet()])).0.is_empty());
    }

    #[test]
    fn list_items_give_text_address_and_image() {
        let link = node(
            "l",
            RenderNodeKind::Link,
            json!({ "props": { "href": "url" } }),
        )
        .with_text("Read more");
        let titled = node(
            "n",
            RenderNodeKind::Link,
            json!({ "field": "title", "props": { "href": "url" } }),
        );
        let fixed = node("f", RenderNodeKind::Button, json!({ "field": "title" }))
            .with_text("Button")
            .with_href("/fixed");
        let heading = node(
            "h",
            RenderNodeKind::Heading,
            json!({ "field": "title", "props": { "href": "url" } }),
        );
        let mut tree = list(json!({ "limit": 2, "sort": [{ "field": "$slug" }] }), link);
        tree.children.extend([
            heading,
            titled,
            fixed,
            label("date").with_text("Placeholder"),
            node(
                "i",
                RenderNodeKind::Image,
                json!({ "field": "cover", "props": { "alt": "title" } }),
            )
            .with_image(ImageAsset::new("/placeholder.png", "")),
        ]);
        let mut site = RenderSite::single(RenderPage::new("p", "", "Home", tree));
        site.collections.push(posts(vec![
            item(
                "a",
                &[
                    ("title", text("Alpha")),
                    ("url", text("https://a.test/")),
                    ("date", FieldValue::Date("2026-01-02".into())),
                    ("cover", FieldValue::Image(ImageAsset::new("/a.png", "A"))),
                ],
            ),
            item(
                "b",
                &[("title", text("Beta")), ("url", text("javascript:x()"))],
            ),
            item("c", &[("title", text("Gamma"))]),
        ]));
        let page = render_page(&site, &site.pages[0], &RenderOptions::default());
        let html = page.unwrap().html;
        assert!(html.contains("<a href=\"https://a.test/\">Read more</a>"));
        assert!(html.contains("<a href=\"https://a.test/\">Alpha</a>"));
        // The title leads to the page of the item, and stays a heading.
        let bare = "style=\"color:inherit;text-decoration:inherit\"";
        let title = format!("><a {bare} href=\"https://a.test/\">Alpha</a></h2>");
        assert!(html.contains(&title), "{html}");
        assert!(html.contains(">Beta</h2>"));
        assert!(html.contains("<a href=\"/fixed\">Alpha</a>"));
        assert!(html.contains("<p>2026-01-02</p>"));
        assert!(html.contains("src=\"/a.png\" alt=\"Alpha\""));
        // The second item has no safe address, no date and no cover. Nothing
        // stands in for them.
        assert!(html.contains("</p><img"));
        assert!(html.contains("<a>Beta</a><a href=\"/fixed\">Beta</a></div>"));
        assert!(!html.contains("Placeholder") && !html.contains("/placeholder.png"));
        assert!(!html.contains("Gamma"), "limit is ignored: {html}");
    }

    #[test]
    fn items_come_in_the_order_asked_for() {
        let number = |n| ("rank", FieldValue::Number(n));
        let mut items = vec![
            item("a", &[number(2.0), ("name", text("éclair"))]),
            item("b", &[number(10.0), ("name", text("Zoo"))]),
            item("c", &[("name", text("Egg"))]),
            item("d", &[number(2.0), ("name", text("apple"))]),
        ];
        for (i, (item, day)) in items.iter_mut().zip(["03", "01", "04", "02"]).enumerate() {
            item.published_at = format!("2026-01-{day}T00:00:00Z");
            item.position = [3, 1, 2, 4][i];
        }
        let mut all = [posts(items)];
        let by = |fields: Value| json!({ "sort": fields });
        for (config, wanted) in [
            (json!({}), "c a d b"),
            (by(json!([{ "field": "name" }])), "d a c b"),
            (by(json!([{ "field": "name", "dir": "desc" }])), "b c a d"),
            // Nothing comes last in both directions; equals are newest first.
            (by(json!([{ "field": "rank" }])), "a d b c"),
            (by(json!([{ "field": "rank", "dir": "desc" }])), "b a d c"),
            (
                by(json!([{ "field": "rank" }, { "field": "$published_at" }])),
                "d a b c",
            ),
            (by(json!([{ "field": "$position" }])), "b c a d"),
        ] {
            assert_eq!(
                slugs(&all, config.clone(), At::default()),
                wanted,
                "{config}"
            );
        }
        all[0].sort = vec![SortKey::desc("$slug")];
        assert_eq!(slugs(&all, json!({}), At::default()), "d c b a");
    }

    #[test]
    fn items_of_one_second_come_newest_first_as_well() {
        let mut items = vec![
            item("a", &[]),
            item("b", &[]),
            item("c", &[]),
            item("d", &[]),
        ];
        for (item, (ms, id)) in items
            .iter_mut()
            .zip([(5, "02"), (9, "01"), (5, "03"), (1, "04")])
        {
            item.published_at = "2026-01-01T00:00:00Z".into();
            item.published_ms = ms;
            item.id = id.into();
        }
        let all = [posts(items)];
        for (sort, wanted) in [
            (json!([]), "b c a d"),
            (
                json!([{ "field": "$published_at", "dir": "desc" }]),
                "b c a d",
            ),
            (json!([{ "field": "$published_at" }]), "d a c b"),
        ] {
            let config = json!({ "sort": sort });
            assert_eq!(
                slugs(&all, config.clone(), At::default()),
                wanted,
                "{config}"
            );
        }
    }

    #[test]
    fn filters_keep_what_matches_all_of_them() {
        let picked = |values: &[&str]| {
            let each = values.iter().map(|v| Picked {
                value: (*v).into(),
                label: v.to_uppercase(),
            });
            ("tags", FieldValue::Choices(each.collect()))
        };
        let mut a = item(
            "a",
            &[
                ("name", text("Red shoe")),
                ("price", FieldValue::Number(10.0)),
                picked(&["new", "sale"]),
                ("hot", FieldValue::Boolean(true)),
                ("day", FieldValue::Date("2026-03-01".into())),
                (
                    "body",
                    FieldValue::RichText("<p>Soft <b>le</b>ather</p>".into()),
                ),
            ],
        );
        a.published_at = "2026-05-05T10:00:00Z".into();
        let mut b = item(
            "b",
            &[
                ("name", text("Blue Shoe")),
                ("price", FieldValue::Number(0.0)),
                picked(&["sale"]),
                ("hot", FieldValue::Boolean(false)),
                ("by", FieldValue::Ref("id-ann".into())),
            ],
        );
        b.published_at = "2026-04-04T10:00:00Z".into();
        let c = item("c", &[("name", text("  "))]);
        let people = Collection {
            slug: "people".into(),
            items: vec![item("ann", &[("city", text("Oslo"))])],
            ..Collection::default()
        };
        let all = [posts(vec![a, b, c]), people];
        for (field, op, value, wanted) in [
            ("name", "eq", json!("Red shoe"), "a"),
            ("name", "eq", json!("red shoe"), ""),
            ("name", "contains", json!("SHOE"), "a b"),
            ("name", "ne", json!("Red shoe"), "b c"),
            ("name", "empty", Value::Null, "c"),
            ("name", "not_empty", Value::Null, "a b"),
            ("price", "gte", json!(0), "a b"),
            ("price", "lt", json!(10), "b"),
            ("price", "not_empty", Value::Null, "a b"),
            ("tags", "eq", json!("sale"), "a b"),
            ("tags", "contains", json!("new"), "a"),
            ("tags", "ne", json!("new"), "b c"),
            ("hot", "eq", json!(true), "a"),
            ("hot", "eq", json!(false), "b c"),
            ("hot", "ne", json!(true), "b c"),
            ("day", "lte", json!("2026-03-01"), "a"),
            ("day", "gt", json!("2026-02-28T12:00:00Z"), "a"),
            ("body", "contains", json!("leather"), "a"),
            ("by", "eq", json!("ann"), "b"),
            ("by", "eq", json!("id-ann"), "b"),
            ("by.city", "eq", json!("Oslo"), "b"),
            ("$slug", "ne", json!("a"), "b c"),
            ("$published_at", "eq", json!("2026-05-05"), "a"),
            ("$published_at", "gt", json!("2026-05-05"), ""),
            ("$published_at", "lt", json!("2026-05-05T09:00:00Z"), "b"),
        ] {
            let filter = json!({ "field": field, "op": op, "value": value });
            let config = json!({ "filter": [filter], "sort": [{ "field": "$slug" }] });
            let got = slugs(&all, config, At::default());
            assert_eq!(got, wanted, "{field} {op} {value}");
        }
        let both = json!({ "filter": [
            { "field": "tags", "op": "eq", "value": "sale" },
            { "field": "price", "op": "gt", "value": 5 },
        ] });
        assert_eq!(slugs(&all, both, At::default()), "a");
    }

    #[test]
    fn a_template_shows_its_item_and_what_belongs_to_it() {
        let topic = |slug: &str, ids: &[&str]| {
            let ids = ids.iter().map(|id| format!("id-{id}")).collect();
            item(
                slug,
                &[("topics", FieldValue::Refs(ids)), ("title", text(slug))],
            )
        };
        let topics = Collection {
            slug: "topics".into(),
            items: vec![item("art", &[]), item("bees", &[])],
            ..Collection::default()
        };
        let all = [
            posts(vec![
                topic("one", &["art"]),
                topic("two", &["art", "bees"]),
                topic("three", &["bees"]),
            ]),
            topics,
        ];
        let resolver = Resolver::new(&all, "en");
        let config = |field: &str, op: &str| {
            json!({
                "filter": [{ "field": field, "op": op, "value": "$current" }],
                "sort": [{ "field": "$slug" }],
            })
        };
        let at = |id: &str| At {
            item: resolver.item(id),
            page: 0,
        };
        let related = config("topics", "eq");
        assert_eq!(slugs(&all, related.clone(), at("id-art")), "one two");
        assert_eq!(slugs(&all, related.clone(), at("id-bees")), "three two");
        assert_eq!(
            slugs(&all, config("$slug", "ne"), at("id-two")),
            "one three"
        );
        // Without an item there is nothing to compare with.
        assert_eq!(slugs(&all, related, At::default()), "");
        // A limit ends the search early and finds the same.
        let mut first = config("$slug", "ne");
        first["limit"] = 1.into();
        assert_eq!(slugs(&all, first, at("id-one")), "three");

        // Around a list the item is the template's, in it the list's, and a
        // node can still name the other collection.
        let mut inner = list(json!({ "sort": [{ "field": "$slug" }] }), label("title"));
        let other = json!({ "collection": "topics", "field": "$title" });
        inner
            .children
            .push(node("o", RenderNodeKind::Text, other.clone()));
        let page = RenderNode::new("root", RenderNodeKind::Section)
            .with_child(node("h", RenderNodeKind::Heading, other))
            .with_child(inner);
        let done = resolve(&all, &page, at("id-art"));
        assert_eq!(done.tree.children[0].text.as_deref(), Some("ART"));
        assert_eq!(
            shown(&done.tree.children[1]),
            ["one", "ART", "three", "ART", "two", "ART"]
        );
        // A draft can be shown too.
        let draft = item("draft", &[("title", text("Not yet"))]);
        let at = At {
            item: Some(Current {
                collection: "posts",
                item: &draft,
            }),
            page: 0,
        };
        let done = resolve(&all, &label("title"), at);
        assert_eq!(done.tree.text.as_deref(), Some("Not yet"));
        // Without an item a node keeps its own text.
        let alone = label("title").with_text("Placeholder");
        let done = resolve(&all, &alone, At::default());
        assert_eq!(done.tree.text.as_deref(), Some("Placeholder"));
        assert!(!done.tree.is_bound());
    }

    #[test]
    fn a_list_is_spread_over_pages() {
        let items = |n: usize| (0..n).map(|i| item(&format!("p{i:02}"), &[])).collect();
        let all = [posts(items(12))];
        let config = json!({ "per_page": 5, "offset": 1, "sort": [{ "field": "$slug" }] });
        let tree = list(config, label("$slug"));
        let on = |page| At { item: None, page };
        for (page, first, len) in [(0, "p01", 5), (1, "p01", 5), (2, "p06", 5), (3, "p11", 1)] {
            let done = resolve(&all, &tree, on(page));
            let texts = shown(&done.tree);
            assert_eq!((texts[0], texts.len()), (first, len));
            assert_eq!(
                done.paging,
                Some(Paging {
                    node: "list".into(),
                    collection: "posts".into(),
                    per_page: 5,
                    total: 11,
                    page: page.max(1),
                    pages: 3,
                    from_oldest: false,
                })
            );
            assert!(done.cut.is_empty());
        }
        assert!(shown(&resolve(&all, &tree, on(4)).tree).is_empty());
        assert!(shown(&resolve(&all, &tree, on(u32::MAX)).tree).is_empty());
        // Numbers go on over the pages, and a limit counts for all of them.
        let config = json!({ "per_page": 5, "limit": 7, "offset": 2 });
        let done = resolve(&all, &list(config, label("$index")), on(2));
        assert_eq!(shown(&done.tree), ["6", "7"]);
        assert_eq!(done.paging.unwrap().pages, 2);
        let done = resolve(&[posts(vec![])], &tree, on(1));
        assert_eq!(done.paging.map(|p| (p.total, p.pages)), Some((0, 1)));
    }

    /// Posts `1` to `n`, one a day, the newest last.
    fn blog(n: usize) -> [Collection; 1] {
        let item = |i: usize| CollectionItem {
            published_at: format!("2026-01-{i:02}T08:00:00Z"),
            ..item(&i.to_string(), &[])
        };
        [posts((1..=n).map(item).collect())]
    }

    #[test]
    fn more_entries_change_only_the_pages_at_the_newest_end() {
        let tree = list(json!({ "per_page": 3 }), label("$slug"));
        let page = |n: usize, page: u32| {
            let at = At { item: None, page };
            let all = blog(n);
            let done = resolve(&all, &tree, at);
            let paging = done.paging.unwrap();
            assert!(paging.from_oldest);
            let seen = Resolver::new(&all, "en").shown(&done.reads.lists[0], None);
            let slugs: Vec<_> = seen.items.iter().map(|i| i.slug.clone()).collect();
            assert_eq!(slugs, shown(&done.tree));
            (slugs.join(" "), paging.pages, seen.about)
        };
        let words = |n, at| page(n, at).0;
        assert_eq!(
            [1, 4, 3, 2].map(|at| words(11, at)),
            ["11 10 9", "8 7", "6 5 4", "3 2 1"]
        );
        assert_eq!(
            [1, 4, 3, 2].map(|at| words(12, at)),
            ["12 11 10", "9 8 7", "6 5 4", "3 2 1"]
        );
        assert_eq!(
            [1, 5, 4].map(|at| words(13, at)),
            ["13 12 11", "10", "9 8 7"]
        );
        assert_eq!([1, 2].map(|at| words(4, at)), ["4 3 2", "1"]);
        assert_eq!([1, 2, 5].map(|at| words(3, at)), ["3 2 1", "", ""]);
        for n in 1..28 {
            let pages = page(n, 1).1;
            let all = (1..=pages).flat_map(|at| {
                let words = words(n, if at == 1 { 1 } else { pages + 2 - at });
                words.split(' ').map(str::to_owned).collect::<Vec<_>>()
            });
            let down = (1..=n).rev().map(|i| i.to_string());
            assert!(all.eq(down), "every entry of {n} once, in order");
            // The page beside the first one, and what its links name.
            let changed = (2..=pages).filter(|&at| {
                let (before, after) = (page(n, at), page(n + 1, at));
                (before.0, before.2) != (after.0, after.2)
            });
            assert!(changed.count() <= 2, "{n}");
        }
    }

    #[test]
    fn only_lists_with_the_newest_first_are_counted_from_the_oldest_end() {
        let back = |config: Value| {
            let done = resolve(&blog(9), &list(config, label("$slug")), At::default());
            done.paging.unwrap().from_oldest
        };
        let newest = json!([{ "field": "$published_at", "dir": "desc" }]);
        assert!(back(json!({ "per_page": 2, "offset": 1 })));
        assert!(back(json!({ "per_page": 2, "sort": newest })));
        assert!(!back(json!({ "per_page": 2, "limit": 5 })));
        for (field, dir) in [
            ("$published_at", "asc"),
            ("$slug", "desc"),
            ("$position", "asc"),
        ] {
            let sort = json!([{ "field": field, "dir": dir }]);
            assert!(!back(json!({ "per_page": 2, "sort": sort })), "{field}");
        }
    }

    #[test]
    fn a_number_on_each_entry_makes_its_page_follow_the_whole_list() {
        let about = |n: usize, field: &str| {
            let at = At {
                item: None,
                page: 2,
            };
            let all = blog(n);
            let done = resolve(&all, &list(json!({ "per_page": 3 }), label(field)), at);
            (
                Resolver::new(&all, "en")
                    .shown(&done.reads.lists[0], None)
                    .about,
                done.tree,
            )
        };
        assert_eq!(about(20, "$slug"), about(23, "$slug"));
        assert_ne!(about(20, "$index").0, about(23, "$index").0);
        assert_eq!(shown(&about(20, "$index").1), ["18", "19", "20"]);
    }

    #[test]
    fn the_items_next_to_one_stay_the_same_when_there_are_more() {
        let next = |n: usize, own: usize, config: Value| {
            let all = blog(n);
            let item = all[0].items.iter().find(|i| i.slug == own.to_string());
            let at = At {
                item: item.map(|item| Current {
                    collection: "posts",
                    item,
                }),
                page: 1,
            };
            slugs(&all, config, at)
        };
        let two = || json!({ "near": true, "limit": 2 });
        assert_eq!(next(9, 5, two()), "4 3");
        assert_eq!(next(9, 9, two()), "8 7");
        // Where the older ones end, the next newer ones follow.
        assert_eq!(next(9, 2, two()), "1 3");
        assert_eq!(next(9, 1, two()), "2 3");
        assert_eq!(next(2, 1, two()), "2");
        assert_eq!(next(1, 1, two()), "");
        assert_eq!(next(9, 0, two()), "9 8", "on another page");
        for own in 1..=9 {
            assert_eq!(next(9, own, two()) == next(10, own, two()), own < 10);
        }
        let but = json!([{ "field": "$slug", "op": "ne", "value": "4" }]);
        let but = json!({ "near": true, "limit": 2, "filter": but });
        assert_eq!(next(9, 5, but.clone()), "3 2");
        assert_eq!(next(9, 4, but), "3 2", "the item itself need not match");
        let up = json!([{ "field": "$published_at", "dir": "asc" }]);
        assert_eq!(
            next(9, 5, json!({ "near": true, "limit": 2, "sort": up })),
            "6 7"
        );
    }

    #[test]
    fn a_list_that_is_cut_off_says_so() {
        let all = [posts(
            (0..1005).map(|i| item(&i.to_string(), &[])).collect(),
        )];
        let done = resolve(&all, &list(json!({}), label("$slug")), At::default());
        assert_eq!(done.tree.children.len(), 1000);
        assert_eq!(
            done.cut,
            [CutOff {
                node: "list".into(),
                collection: "posts".into(),
                shown: 1000,
                total: 1005,
            }]
        );
        let limited = resolve(
            &all,
            &list(json!({ "limit": 3 }), label("$slug")),
            At::default(),
        );
        assert!(limited.cut.is_empty(), "a limit is a choice");
        // A page cannot grow without end either.
        let row = RenderNode::new("row", RenderNodeKind::Container)
            .with_children(vec![RenderNode::new("x", RenderNodeKind::Container); 999]);
        let done = resolve(&all, &list(json!({}), row), At::default());
        assert_eq!(done.cut[0].shown, 100);
    }

    #[test]
    fn long_texts_do_not_multiply_without_end() {
        let html = format!("<p>{}<strong>end</strong></p>", "word ".repeat(40_000));
        let body = FieldValue::RichText(crate::RichText {
            html: html.clone().into(),
            ..crate::RichText::default()
        });
        let items = (0..200).map(|i| item(&i.to_string(), &[("body", body.clone())]));
        let all = [posts(items.collect())];
        let row = || {
            let body = |id: &str| {
                let binding = json!({ "collection": "posts", "field": "body" });
                node(id, RenderNodeKind::Text, binding)
            };
            RenderNode::new("row", RenderNodeKind::Container).with_children(vec![
                body("a"),
                body("b"),
                body("c"),
            ])
        };
        let size = |tree: &RenderNode| serde_json::to_string(tree).unwrap().len();

        // Published: whole entries as long as there is room, and it says so.
        let done = resolve(&all, &list(json!({}), row()), At::default());
        let shown = done.tree.children.len();
        assert_eq!((done.cut[0].shown, done.cut[0].total), (shown, 200));
        assert!(shown > 20 && size(&done.tree) < MAX_RESOLVED_BYTES * 11 / 10);
        assert!(done.tree.children.iter().all(|c| c.children.len() == 3));
        assert!(done.left_out.is_empty());

        // The canvas gets the start of each text.
        let resolver = Resolver::new(&all, "en");
        let tree = list(json!({}), row());
        let view = resolver.view(&tree, At::default());
        let View::List { rows, total, .. } = &view["list"] else {
            panic!("no list")
        };
        assert_eq!(*total, 200);
        assert!(rows.len() > 50 && rows.iter().all(|row| row.len() == 3));
        assert!(serde_json::to_string(&view).unwrap().len() < MAX_VIEW_BYTES * 11 / 10);
        let View::Node(first) = &rows[0]["a"] else {
            panic!("no text")
        };
        let text = first.text.as_deref().unwrap();
        assert!(text.len() <= MAX_ENTRY_TEXT + 3 && text.ends_with('…'));

        // Outside of a list the whole text is shown, but not without end.
        let current = &all[0].items[0];
        let at = At {
            item: Some(Current {
                collection: "posts",
                item: current,
            }),
            page: 1,
        };
        let page = RenderNode::new("page", RenderNodeKind::Container);
        let one = page.clone().with_children(vec![row()]);
        let view = resolver.view(&one, at);
        assert!(matches!(&view["a"], View::Node(b) if b.text.as_deref() == Some(&*html)));
        let many = page.with_children(vec![row(); 100]);
        let done = resolver.resolve(&many, at).unwrap();
        assert!(!done.left_out.is_empty());
        assert!(size(&done.tree) < MAX_RESOLVED_BYTES * 11 / 10);
    }

    #[test]
    fn a_text_is_not_cut_inside_a_tag() {
        let mut bound = Bound {
            text: Some("<p>One <a href=\"/somewhere/\">two</a></p>".into()),
            rich: true,
            ..Bound::default()
        };
        bound.shorten(12);
        assert_eq!(bound.text.as_deref(), Some("<p>One …"));
        let mut plain = Bound {
            text: Some("a < b é".into()),
            ..Bound::default()
        };
        plain.shorten(7);
        assert_eq!(plain.text.as_deref(), Some("a < b …"));
    }

    #[test]
    fn empty_lists_say_what_they_were_told_to() {
        let all = [posts(vec![])];
        let config = json!({ "empty": "Nothing yet." });
        let done = resolve(&all, &list(config, label("$slug")), At::default());
        assert_eq!(shown(&done.tree), ["Nothing yet."]);
        for collections in [&all[..], &[]] {
            let tree = list(json!({}), label("$slug"));
            let done = resolve(collections, &tree, At::default());
            assert!(done.tree.children.is_empty());
        }
    }

    #[test]
    fn values_with_several_parts_can_be_repeated_in_place() {
        let row = |q: &str| [("q".to_owned(), text(q))].into_iter().collect();
        let people = Collection {
            slug: "people".into(),
            items: vec![
                item("ann", &[("job", text("Editor"))]),
                item("bo", &[("job", text("Cook"))]),
            ],
            ..Collection::default()
        };
        let gone = "01MAFBXSM8Z8RPHQB0YX3WWY50".to_owned();
        let refs = vec!["id-bo".into(), gone.clone(), "id-ann".into()];
        let photos = ["/1.jpg", "/2.jpg"].map(|src| ImageAsset::new(src, ""));
        let post = item(
            "a",
            &[
                ("title", text("Post")),
                ("faq", FieldValue::Rows(vec![row("Why?"), row("How?")])),
                ("photos", FieldValue::Images(photos.to_vec())),
                ("by", FieldValue::Refs(refs)),
                ("lost", FieldValue::Ref(gone)),
            ],
        );
        let all = [posts(vec![post]), people];
        let repeat = |field: &str, children: Vec<RenderNode>| {
            let inner = node(
                "inner",
                RenderNodeKind::CollectionList,
                json!({ "field": field }),
            );
            list(json!({}), inner.with_children(children))
        };
        let inner = |tree: &RenderNode| {
            let done = resolve(&all, tree, At::default()).tree;
            done.children[0].children.clone()
        };
        let texts = |nodes: Vec<RenderNode>| -> Vec<String> {
            nodes.into_iter().filter_map(|n| n.text).collect()
        };
        let got = inner(&repeat(
            "faq",
            vec![label("$index"), label("faq.q"), label("title")],
        ));
        assert_eq!(texts(got), ["1", "Why?", "Post", "2", "How?", "Post"]);
        let image = node("i", RenderNodeKind::Image, json!({ "field": "photos" }));
        let got = inner(&repeat("photos", vec![image.clone()]));
        let sources: Vec<_> = got.into_iter().map(|n| n.image.unwrap().src).collect();
        assert_eq!(sources, ["/1.jpg", "/2.jpg"]);
        // People can be read as items of their own or through the post.
        let own = json!({ "collection": "people", "field": "job" });
        let got = inner(&repeat(
            "by",
            vec![node("j", RenderNodeKind::Text, own), label("by.$title")],
        ));
        assert_eq!(texts(got), ["Cook", "BO", "Editor", "ANN"]);

        // Without a list the parts stand next to each other.
        for (field, wanted) in [
            ("by", Some("BO, ANN")),
            ("by.job", Some("Cook, Editor")),
            ("faq.q", Some("Why?, How?")),
            ("lost", None),
            ("lost.job", None),
        ] {
            let done = resolve(&all, &list(json!({}), label(field)), At::default());
            assert_eq!(shown(&done.tree).first().copied(), wanted, "{field}");
        }
        let done = resolve(&all, &list(json!({}), image), At::default());
        let first = done.tree.children[0].image.as_ref().unwrap();
        assert_eq!(first.src, "/1.jpg");
        // A list of a collection inside another list would multiply.
        let nested = list(json!({}), list(json!({}), label("$slug")));
        let done = resolve(&all, &nested, At::default());
        assert!(done.tree.children.is_empty());
    }

    #[test]
    fn every_kind_of_value_has_a_text_and_maybe_an_address() {
        let picked = ["Red", "Blue"].map(|l| Picked {
            value: l.to_lowercase(),
            label: l.into(),
        });
        let file = FileAsset {
            src: "/media/x.pdf".into(),
            name: "Price list.pdf".into(),
        };
        let mut post = item(
            "a",
            &[
                ("long", FieldValue::LongText("One\nTwo".into())),
                ("n", FieldValue::Number(1234.5)),
                ("on", FieldValue::Boolean(false)),
                ("at", FieldValue::Time("2026-12-31T09:30:00Z".into())),
                ("mail", FieldValue::Email("a@b.test".into())),
                ("file", FieldValue::File(file)),
                ("tags", FieldValue::Choices(picked.to_vec())),
                ("next", FieldValue::Ref("id-b".into())),
            ],
        );
        post.published_at = "2026-05-06T07:08:09Z".into();
        let all = [posts(vec![post, item("b", &[])])];
        let resolver = Resolver::new(&all, "en-GB");
        let at = At {
            item: resolver.item("id-a"),
            page: 0,
        };
        for (field, format, text, href) in [
            ("long", None, "One\nTwo", Some("One\nTwo")),
            ("n", None, "1234.5", None),
            ("n", Some("number:2"), "1,234.50", None),
            ("on", None, "false", None),
            ("at", None, "2026-12-31 09:30", None),
            ("at", Some("date:long"), "31 December 2026", None),
            ("mail", None, "a@b.test", Some("mailto:a@b.test")),
            ("file", None, "Price list.pdf", Some("/media/x.pdf")),
            ("tags", None, "Red, Blue", None),
            ("next", None, "B", Some("/blog/b/")),
            ("next.$slug", None, "b", Some("b")),
            ("$url", None, "/blog/a/", Some("/blog/a/")),
            ("$published_at", None, "2026-05-06", None),
            ("$published_at", Some("date:medium"), "6 May 2026", None),
            // A format for something else changes nothing.
            ("tags", Some("date:long"), "Red, Blue", None),
        ] {
            let binding = json!({ "field": field, "props": { "href": field } });
            let mut link = node("l", RenderNodeKind::Link, binding);
            link.format = format.map(Into::into);
            let done = resolver.resolve(&link, at).unwrap().tree;
            assert_eq!(done.text.as_deref(), Some(text), "{field}");
            if field != "long" {
                assert_eq!(done.href.as_deref(), href, "{field}");
            }
            assert!(!done.is_bound());
        }
        let done = resolver.resolve(&label("long"), at).unwrap().tree;
        assert_eq!(done.style.props["white-space"], "pre-line");
        let when = node(
            "w",
            RenderNodeKind::Text,
            json!({ "field": "at", "props": { "datetime": "at" } }),
        );
        let page = RenderPage::new(
            "p",
            "",
            "Home",
            resolver
                .resolve(&when.with_format("date:long"), at)
                .unwrap()
                .tree,
        );
        let site = RenderSite::single(page);
        let html = render_page(&site, &site.pages[0], &RenderOptions::default());
        let html = html.unwrap().html;
        let time = "<p><time datetime=\"2026-12-31T09:30:00Z\">31 December 2026</time></p>";
        assert!(html.contains(time), "{html}");
    }

    #[test]
    fn the_canvas_gets_the_same_values_by_node() {
        let all = [posts(vec![
            item("a", &[("title", text("Alpha"))]),
            item("b", &[]),
        ])];
        let resolver = Resolver::new(&all, "en");
        let tree = RenderNode::new("root", RenderNodeKind::Section)
            .with_child(node(
                "h",
                RenderNodeKind::Heading,
                json!({ "field": "title" }),
            ))
            .with_child(list(
                json!({ "sort": [{ "field": "$slug" }] }),
                label("title"),
            ));
        let at = At {
            item: resolver.item("id-a"),
            page: 0,
        };
        assert_eq!(
            serde_json::to_value(resolver.view(&tree, at)).unwrap(),
            json!({
                "h": { "text": "Alpha", "hidden": false },
                "list": { "total": 2, "rows": [
                    { "t": { "text": "Alpha", "hidden": false } },
                    { "t": { "text": "", "hidden": true } },
                ], "items": ["id-a", "id-b"] },
            })
        );
        // Outside a list, without an item, there is nothing to say.
        let view = resolver.view(&tree, At::default());
        assert!(!view.contains_key("h") && view.contains_key("list"));
    }

    #[test]
    #[ignore = "measurement: run in release with --ignored --nocapture"]
    fn five_thousand_items() {
        let body = "<p>Some words about it.</p>".repeat(40);
        let items = (0..5000).map(|i| {
            let mut item = item(
                &format!("post-{i}"),
                &[
                    ("title", text(&format!("Post {}", (i * 7919) % 5000))),
                    ("body", FieldValue::RichText(body.as_str().into())),
                    ("rank", FieldValue::Number(f64::from(i % 17))),
                ],
            );
            item.published_at = format!("2026-01-{:02}T00:00:00Z", i % 28 + 1);
            item
        });
        let all = [posts(items.collect())];
        let mut tree = list(
            json!({
                "limit": 20,
                "sort": [{ "field": "title" }],
                "filter": [{ "field": "rank", "op": "gt", "value": 3 }],
            }),
            label("title"),
        );
        tree.children.push(label("body"));
        let start = std::time::Instant::now();
        let resolver = Resolver::new(&all, "en");
        let built = start.elapsed();
        let first = resolver.resolve(&tree, At::default()).unwrap();
        let cold = start.elapsed();
        let start = std::time::Instant::now();
        let fresh = Resolver::new(&all, "en");
        fresh.resolve(&tree, At::default()).unwrap();
        println!("again {:?}", start.elapsed());
        assert_eq!(first.tree.children.len(), 40);
        let start = std::time::Instant::now();
        for _ in 0..1000 {
            resolver.resolve(&tree, At::default()).unwrap();
        }
        println!(
            "index {built:?}, first page {cold:?}, another page {:?}",
            start.elapsed() / 1000
        );
    }
}
