//! The items around a single page, read as the page asks for them.
//!
//! A build reads every item, because each has a page and any page can list it.
//! One page shows a few. It is put together with what is at hand, says what it
//! missed ([`gesso_render::Gaps`]), and is put together again until nothing is
//! missing. Which items a list shows is decided by the same code as in a build,
//! over the short values of the items.

use super::media::MediaFiles;
use super::{blocking, PublishError};
use crate::render;
use gesso_core::content::binding::{Source, CURRENT};
use gesso_core::content::{
    Dir, FieldType, Filter, FilterOp, ListConfig, Shape, SortKey, MAX_LIST_ITEMS,
};
use gesso_core::zone::Zone;
use gesso_db::glance::{self, Date, Linked, Speaks, Stretch, Version, Which};
use gesso_db::published::PublishedItem;
use gesso_db::DbError;
use gesso_render::{
    Answer, Collection, CollectionItem, Current, Partly, Question, Resolver, Tongue,
};
use sqlx::pool::PoolConnection;
use sqlx::{Sqlite, SqlitePool};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

/// Items that are looked at first when a filter goes through them in the order
/// of the list. It ends once there are enough, and else takes more each time.
const FIRST: usize = if cfg!(test) { 3 } else { 64 };
/// Most items that are looked at together then.
const MOST: usize = if cfg!(test) { 8 } else { 4096 };

/// With more pages of one list than this all its items are put in order at once.
const FEW: usize = if cfg!(test) { 2 } else { 16 };

/// Where files of the library are looked up.
#[derive(Clone)]
pub(crate) struct Library {
    pub pool: SqlitePool,
    pub dir: Option<PathBuf>,
}

impl Library {
    /// Held for one look only: the files of an item need another one.
    pub(crate) async fn conn(&self) -> Result<PoolConnection<Sqlite>, DbError> {
        Ok(self.pool.acquire().await?)
    }

    pub(super) async fn files(
        &self,
        srcs: impl IntoIterator<Item = &String>,
        ids: &[String],
    ) -> Result<MediaFiles, DbError> {
        match &self.dir {
            Some(dir) => MediaFiles::load(&self.pool, dir, srcs, ids).await,
            None => Ok(MediaFiles::default()),
        }
    }
}

/// What is known of the items of a site that are not all read.
pub(crate) struct Stock {
    pub version: Version,
    /// Items in the place of what is stored, with the id of their collection.
    pub own: Vec<(String, PublishedItem)>,
    /// Ids that were looked up, also those nothing was found for.
    pub asked: HashSet<String>,
    pub known: Partly,
    /// How many items visitors see, by the id of the collection and what they
    /// point at. Lists over pages ask for it again and again.
    pub counted: Mutex<HashMap<Counted, usize>>,
    /// The same on a site with several languages, where the items themselves are
    /// needed to count them. The newest is the first.
    pub naming: Mutex<HashMap<Counted, Arc<[Date]>>>,
    /// What a list has over all its pages, by [`order_key`]. To find out is to look at
    /// every item of the collection, and a list can have hundreds of pages.
    pub orders: Mutex<HashMap<String, Order>>,
}

/// The items of a list, in order.
#[derive(Clone)]
pub(crate) struct Order {
    /// Ids of the first ones, or of all.
    ids: Arc<[String]>,
    /// How many there are.
    total: usize,
}

/// Id of the collection, the field and the item it has, and the folder of the
/// language.
type Counted = (String, Option<(String, String)>, Option<String>);

/// The site around a list.
pub(crate) struct Desk<'a> {
    pub library: &'a Library,
    pub schema: &'a [Shape],
    /// Slugs of the collections that the page can show something of.
    pub reached: &'a BTreeSet<String>,
    pub lang: &'a str,
    pub zone: &'a Zone,
    /// The language with this folder, on a site with several.
    pub tongue: &'a (dyn Fn(&str) -> Option<Tongue> + Sync),
}

/// Whether a list compares the names of what its items refer to, or something in
/// them. Those are others in each language, and nobody knows them before. Whether
/// they are the item around the list goes by that one.
pub(crate) fn compares_names(schema: &[Shape], question: &Question) -> bool {
    let read = &question.read;
    let of = |s: &&Shape| s.collection.slug == read.collection;
    let Some(shape) = schema.iter().find(of) else {
        return false;
    };
    let sort = match read.list.sort.is_empty() {
        true => &shape.collection.settings.sort,
        false => &read.list.sort,
    };
    let filter = read.list.filter.iter();
    let named = filter.filter(|f| match f.value.as_str() {
        Some(CURRENT) => matches!(Source::parse(&f.field), Some(Source::Hop(..))),
        _ => true,
    });
    let mut fields = (sort.iter().map(|key| &key.field)).chain(named.map(|f| &f.field));
    fields.any(|field| match Source::parse(field) {
        Some(Source::Hop(..)) => true,
        Some(Source::Field(key)) => shape.field(key).is_some_and(|f| f.field_type.refers()),
        Some(Source::System(_)) | None => false,
    })
}

/// The order of a list: its own, or that of its collection.
fn sort_of<'a>(shape: &'a Shape, list: &'a ListConfig) -> &'a [SortKey] {
    match list.sort.is_empty() {
        true => &shape.collection.settings.sort,
        false => &list.sort,
    }
}

/// Whether it is the one of the dates, and then whether the oldest comes first.
fn by_date(sort: &[SortKey]) -> Option<bool> {
    match sort {
        [] => Some(false),
        [key] if key.field == "$published_at" => Some(key.dir == Dir::Asc),
        _ => None,
    }
}

/// What decides which items a list has and in which order, before it is cut into
/// pages. `sort` is its own or that of the collection.
fn order_key(question: &Question, sort: &[SortKey]) -> String {
    let read = &question.read;
    let about = (&read.collection, sort, &read.list.filter);
    serde_json::json!([about, question.current, question.folder]).to_string()
}

impl Stock {
    /// How many items of the collection with this id visitors see, or only of
    /// those that point at one, or that a list in one language shows.
    pub(crate) async fn live(
        &self,
        library: &Library,
        id: &str,
        linked: Option<Linked<'_>>,
        speaks: Option<Speaks<'_>>,
    ) -> Result<usize, DbError> {
        let to = linked.map(|linked| (linked.key.to_owned(), linked.to.to_owned()));
        let folder = speaks.map(|speaks| speaks.folder.to_owned());
        let of = (id.to_owned(), to, folder);
        let counted = || self.counted.lock().unwrap_or_else(PoisonError::into_inner);
        let known = counted().get(&of).copied();
        if let Some(known) = known {
            return Ok(known);
        }
        let mut conn = library.conn().await?;
        let count = match linked {
            Some(linked) => glance::count_linked(&mut conn, id, linked).await?,
            None => glance::count(&mut conn, id, Version::Live, speaks, &[]).await?,
        };
        counted().insert(of, count);
        Ok(count)
    }

    /// The items that visitors see and that a list in this language shows, of those
    /// that point at one. The newest is the first.
    pub(crate) async fn naming(
        &self,
        library: &Library,
        shape: &Shape,
        linked: Linked<'_>,
        tongue: &Tongue,
    ) -> Result<Arc<[Date]>, DbError> {
        let id = &shape.collection.id;
        let same = tongue.same(linked.to);
        let own = tongue.twin(linked.to).unwrap_or(linked.to);
        let to = (linked.key.to_owned(), own.to_owned());
        let of = (id.clone(), Some(to), Some(tongue.folder.clone()));
        let found = || self.naming.lock().unwrap_or_else(PoisonError::into_inner);
        let known = found().get(&of).cloned();
        if let Some(known) = known {
            return Ok(known);
        }
        let speaks = Speaks {
            lang: &tongue.lang,
            folder: &tongue.folder,
            falls_back: shape.collection.route.is_none(),
        };
        let mut conn = library.conn().await?;
        let dates = glance::dates_naming(&mut conn, id, linked.key, &same, speaks).await?;
        let dates: Arc<[Date]> = dates.into();
        found().insert(of, dates.clone());
        Ok(dates)
    }

    /// Before many pages of a list are asked for that is in the order of the dates. An
    /// index has each page, but goes past all that are before it.
    pub(crate) async fn prepare(&self, desk: &Desk<'_>, lists: &[Question]) -> Result<(), DbError> {
        if self.version != Version::Live || !self.own.is_empty() || lists.len() <= FEW {
            return Ok(());
        }
        let mut all: HashMap<String, (&Shape, bool, Vec<&Question>)> = HashMap::new();
        for question in lists {
            let list = &question.read.list;
            let of = |s: &&Shape| s.collection.slug == question.read.collection;
            let Some(shape) = desk.schema.iter().find(of) else {
                continue;
            };
            let sort = sort_of(shape, list);
            if let Some(oldest) = by_date(sort).filter(|_| !list.near && list.per_page.is_some()) {
                let key = order_key(question, sort);
                let own = all.entry(key).or_insert((shape, oldest, Vec::new()));
                own.2.push(question);
            }
        }
        for (key, (shape, oldest, pages)) in all {
            let question = pages[0];
            let linked = linked(shape, &question.read.list, question.current.as_deref());
            let tongue = question.folder.as_deref();
            let tongue = tongue.and_then(|folder| (desk.tongue)(folder));
            let is_known = match linked {
                // [`Self::naming`] has those.
                Some(_) => tongue.is_some(),
                None => !question.read.list.filter.is_empty(),
            };
            if pages.len() <= FEW || is_known {
                continue;
            }
            let id = &shape.collection.id;
            let speaks = tongue.as_ref().map(|tongue| Speaks {
                lang: &tongue.lang,
                folder: &tongue.folder,
                falls_back: shape.collection.route.is_none(),
            });
            let total = self.live(desk.library, id, linked, speaks).await?;
            let sort = sort_of(shape, &question.read.list);
            let ends = pages.iter().map(|page| page.read.window(total, sort).0.end);
            let stretch = Stretch {
                oldest,
                after: None,
                skip: 0,
                most: ends.max().unwrap_or_default(),
            };
            let mut conn = desk.library.conn().await?;
            let dates = match linked {
                Some(_) => glance::dates_linked(&mut conn, id, linked, stretch).await?,
                None => glance::dates(&mut conn, id, self.version, speaks, stretch).await?,
            };
            let ids = dates.into_iter().map(|date| date.id).collect();
            let mut orders = self.orders.lock().unwrap_or_else(PoisonError::into_inner);
            orders.insert(key, Order { ids, total });
        }
        Ok(())
    }

    /// Which items the page of a list shows. `current` is the item around it,
    /// with the slug of its collection.
    pub(crate) async fn answer(
        &self,
        desk: &Desk<'_>,
        question: &Question,
        current: Option<(&str, &CollectionItem)>,
    ) -> Result<Answer, PublishError> {
        let mut most = usize::MAX;
        let answer = self.answer_among(desk, question, current, &mut most);
        Ok(answer.await?.unwrap_or_default())
    }

    /// The same, or `None` when a filter that goes by date has not found enough
    /// among the first `most` items. Those it looked at are taken off `most`.
    pub(crate) async fn answer_among(
        &self,
        desk: &Desk<'_>,
        question: &Question,
        current: Option<(&str, &CollectionItem)>,
        most: &mut usize,
    ) -> Result<Option<Answer>, PublishError> {
        let read = &question.read;
        let of = |s: &&Shape| s.collection.slug == read.collection;
        let Some(shape) = desk.schema.iter().find(of) else {
            return Ok(Some(Answer::default()));
        };
        let id = shape.collection.id.as_str();
        let sort = sort_of(shape, &read.list);
        // An index has the items by date.
        let oldest = by_date(sort);
        let tongue = question.folder.as_deref();
        let tongue = tongue.and_then(|folder| (desk.tongue)(folder));
        let falls_back = shape.collection.route.is_none();
        let speaks = tongue.as_ref().map(|tongue| Speaks {
            lang: &tongue.lang,
            folder: &tongue.folder,
            falls_back,
        });
        let is_shown = |item: &PublishedItem| {
            tongue.as_ref().is_none_or(|tongue| {
                let original = falls_back && !item.slug.contains('/');
                tongue.has(&item.slug) || (original && tongue.twin(&item.id).is_none())
            })
        };
        let own = self.own.iter().filter(|(collection, _)| collection == id);
        let own_ids: Vec<&str> = own.clone().map(|(_, item)| &*item.id).collect();
        let own = own.map(|(_, item)| item).filter(|item| is_shown(item));
        let mut own: Vec<&PublishedItem> = own.collect();

        if read.list.near {
            let next = Next {
                shape,
                oldest,
                speaks,
                own: &own,
                own_ids: &own_ids,
            };
            return self.near(desk, question, current, next).await.map(Some);
        }
        // Of what visitors see nothing is different until the end.
        let key = (self.version == Version::Live && self.own.is_empty())
            .then(|| order_key(question, sort));
        let orders = || self.orders.lock().unwrap_or_else(PoisonError::into_inner);
        let known = (key.as_ref()).and_then(|key| orders().get(key).cloned());
        if let Some(known) = known {
            let (range, total) = read.window(known.total, sort);
            if let Some(ids) = known.ids.get(range) {
                let ids = ids.to_vec();
                return Ok(Some(Answer { ids, total }));
            }
        }
        if let Some(oldest) = oldest.filter(|_| read.list.filter.is_empty()) {
            let count = match read.enough() {
                Some(_) => None,
                None => {
                    let stored = match own_ids.is_empty() && self.version == Version::Live {
                        true => self.live(desk.library, id, None, speaks).await?,
                        false => {
                            let mut conn = desk.library.conn().await?;
                            glance::count(&mut conn, id, self.version, speaks, &own_ids).await?
                        }
                    };
                    Some(stored + own.len())
                }
            };
            if let Some(count) = count.filter(|_| own_ids.is_empty()) {
                let (range, total) = read.window(count, sort);
                let stretch = Stretch {
                    oldest,
                    after: None,
                    skip: range.start,
                    most: range.len(),
                };
                let mut conn = desk.library.conn().await?;
                let dates = glance::dates(&mut conn, id, self.version, speaks, stretch).await?;
                return Ok(Some(Answer {
                    ids: dates.into_iter().map(|date| date.id).collect(),
                    total,
                }));
            }
            let last = read
                .enough()
                .or(count.map(|count| read.window(count, sort).0.end));
            let stretch = Stretch {
                oldest,
                after: None,
                skip: 0,
                // Those that are replaced are still among them.
                most: last.unwrap_or_default() + own_ids.len(),
            };
            let mut dates = glance::dates(
                &mut *desk.library.conn().await?,
                id,
                self.version,
                speaks,
                stretch,
            )
            .await?;
            dates.retain(|date| !own_ids.contains(&&*date.id));
            dates.extend(own.iter().map(|item| Date::of(item)));
            dates.sort();
            if !oldest {
                dates.reverse();
            }
            let (range, total) = read.window(count.unwrap_or(dates.len()), sort);
            let shown = dates.drain(range).map(|date| date.id);
            return Ok(Some(Answer {
                ids: shown.collect(),
                total,
            }));
        }

        let linked = linked(shape, &read.list, current.map(|(_, item)| &*item.id));
        let linked = linked.filter(|_| self.version == Version::Live && own_ids.is_empty());
        if let Some((oldest, linked)) = oldest.zip(linked) {
            if let Some(tongue) = &tongue {
                let dates = self.naming(desk.library, shape, linked, tongue).await?;
                let (range, total) = read.window(dates.len(), sort);
                let id = |at: usize| match oldest {
                    true => dates[dates.len() - 1 - at].id.clone(),
                    false => dates[at].id.clone(),
                };
                return Ok(Some(Answer {
                    ids: range.map(id).collect(),
                    total,
                }));
            }
            let count = self.live(desk.library, id, Some(linked), None).await?;
            let mut conn = desk.library.conn().await?;
            let (range, total) = read.window(count, sort);
            let stretch = Stretch {
                oldest,
                after: None,
                skip: range.start,
                most: range.len(),
            };
            let dates = glance::dates_linked(&mut conn, id, Some(linked), stretch).await?;
            return Ok(Some(Answer {
                ids: dates.into_iter().map(|date| date.id).collect(),
                total,
            }));
        }

        let mut sieve = Sieve::new(self, desk, shape, sort, &read.list, current);
        sieve.tongue.clone_from(&tongue);
        let enough = read.enough().unwrap_or(usize::MAX);
        // Few items point at one other, and SQLite finds them.
        let oldest = oldest.filter(|_| sieve.pointing.is_none());
        let mut size = FIRST;
        let mut after: Option<Date> = None;
        let mut ids = Vec::new();
        loop {
            if oldest.is_some() {
                size = size.min(*most);
                if size == 0 {
                    return Ok(None);
                }
                *most -= size;
            }
            let pointing = sieve.pointing.clone();
            let which = match oldest {
                Some(oldest) => Which::Stretch(
                    id,
                    Stretch {
                        oldest,
                        after: after.as_ref(),
                        skip: 0,
                        most: size,
                    },
                ),
                None => match &pointing {
                    Some((key, to)) => Which::Naming {
                        collection: id,
                        key,
                        id: to,
                    },
                    None => Which::All(id),
                },
            };
            let mut some = sieve.look(which, speaks).await?;
            let is_last = oldest.is_none() || some.len() < size;
            let dates = some.iter().map(|(_, item)| Date::of(item));
            after = match oldest {
                Some(true) => dates.max(),
                _ => dates.min(),
            };
            some.retain(|(_, item)| !own_ids.contains(&&*item.id));
            own.retain(|item| {
                let place = Some(Date::of(item));
                let here = is_last
                    || match oldest {
                        Some(true) => place <= after,
                        _ => place >= after,
                    };
                if here {
                    some.push((id.to_owned(), (*item).clone()));
                }
                !here
            });
            ids.extend(sieve.pass(some).await?);
            if let Some(key) = key.as_ref().filter(|_| is_last) {
                let order = Order {
                    ids: ids.as_slice().into(),
                    total: ids.len(),
                };
                orders().insert(key.clone(), order);
            }
            if is_last || ids.len() >= enough {
                break;
            }
            size = (size * 4).min(MOST);
        }
        let (range, total) = read.window(ids.len(), sort);
        Ok(Some(Answer {
            ids: ids.drain(range).collect(),
            total,
        }))
    }

    /// What stands next to the item around the list, see `ListConfig::near`.
    /// By date the index has it, and only that much is read.
    async fn near(
        &self,
        desk: &Desk<'_>,
        question: &Question,
        current: Option<(&str, &CollectionItem)>,
        next: Next<'_>,
    ) -> Result<Answer, PublishError> {
        let list = &question.read.list;
        let most = list.limit.unwrap_or(MAX_LIST_ITEMS) as usize;
        let id = &next.shape.collection.id;
        let around = current
            .filter(|(slug, _)| *slug == next.shape.collection.slug)
            .map(|(_, item)| Date {
                date: item.published_ms,
                id: item.id.clone(),
            });
        let answer = |ids: Vec<String>| Answer {
            total: ids.len(),
            ids,
        };
        if let Some(oldest) = next.oldest.filter(|_| list.filter.is_empty()) {
            let mut ids = Vec::new();
            for (oldest, after) in [(oldest, true), (!oldest, false)] {
                let left = most - ids.len();
                if left == 0 || (!after && around.is_none()) {
                    break;
                }
                let stretch = Stretch {
                    oldest,
                    after: around.as_ref(),
                    skip: 0,
                    // Those that are replaced are still among them.
                    most: left + next.own_ids.len(),
                };
                let mut conn = desk.library.conn().await?;
                let stored = glance::dates(&mut conn, id, self.version, next.speaks, stretch);
                let mut dates = stored.await?;
                dates.retain(|date| !next.own_ids.contains(&&*date.id));
                let own = next.own.iter().map(|item| Date::of(item));
                dates.extend(own.filter(|date| match &around {
                    Some(around) if oldest => date > around,
                    Some(around) => date < around,
                    None => true,
                }));
                dates.sort();
                if !oldest {
                    dates.reverse();
                }
                ids.extend(dates.into_iter().take(left).map(|date| date.id));
            }
            return Ok(answer(ids));
        }
        // In another order its place is known only among all of them.
        let all = async |filter: &[Filter]| -> Result<Vec<String>, PublishError> {
            let mut whole = question.clone();
            whole.read.list = ListConfig {
                sort: list.sort.clone(),
                filter: filter.to_vec(),
                offset: Some(0),
                per_page: Some(u32::MAX),
                ..ListConfig::default()
            };
            Ok(Box::pin(self.answer(desk, &whole, current)).await?.ids)
        };
        let order = all(&[]).await?;
        let fits: HashSet<String> = match list.filter.is_empty() {
            true => order.iter().cloned().collect(),
            false => all(&list.filter).await?.into_iter().collect(),
        };
        let own = around.map(|around| around.id);
        let place = order.iter().position(|id| Some(id) == own.as_ref());
        let (before, behind) = order.split_at(place.unwrap_or(0));
        let ids = behind.iter().chain(before.iter().rev());
        let ids = ids.filter(|id| Some(*id) != own.as_ref() && fits.contains(*id));
        Ok(answer(ids.take(most).cloned().collect()))
    }
}

/// When a list has what points at the item `current` with one field, and nothing
/// else decides about it.
pub(crate) fn linked<'a>(
    shape: &'a Shape,
    list: &'a ListConfig,
    current: Option<&'a str>,
) -> Option<Linked<'a>> {
    let [only] = list.filter.as_slice() else {
        return None;
    };
    let points = only.value.as_str() == Some(CURRENT)
        && matches!(only.op, FilterOp::Eq | FilterOp::Contains);
    let Some(Source::Field(key)) = Source::parse(&only.field) else {
        return None;
    };
    shape.field(key)?.refers_to().filter(|_| points)?;
    Some(Linked { key, to: current? })
}

/// The field that must have the item around the list in it. Few items do, and
/// SQLite finds them.
pub(crate) fn pointing(filters: &[Filter]) -> Option<&str> {
    filters.iter().find_map(|f| {
        let points =
            f.value.as_str() == Some(CURRENT) && matches!(f.op, FilterOp::Eq | FilterOp::Contains);
        match Source::parse(&f.field) {
            Some(Source::Field(key)) if points => Some(key),
            _ => None,
        }
    })
}

/// What [`Stock::near`] has to know.
struct Next<'a> {
    shape: &'a Shape,
    /// The order is by date, with the oldest first.
    oldest: Option<bool>,
    speaks: Option<Speaks<'a>>,
    own: &'a [&'a PublishedItem],
    own_ids: &'a [&'a str],
}

/// Filters items and puts them in order.
struct Sieve<'a> {
    stock: &'a Stock,
    desk: &'a Desk<'a>,
    slug: String,
    /// Fields that decide about it.
    keys: BTreeSet<String>,
    list: ListConfig,
    current: Option<Arc<(String, CollectionItem)>>,
    /// On a site with several languages.
    tongue: Option<Tongue>,
    /// A field that has to have this id in it.
    pointing: Option<(String, String)>,
    /// What the items refer to, as far as it matters.
    around: Vec<Collection>,
    asked: HashSet<String>,
}

impl<'a> Sieve<'a> {
    fn new(
        stock: &'a Stock,
        desk: &'a Desk<'a>,
        shape: &Shape,
        sort: &[SortKey],
        list: &ListConfig,
        current: Option<(&str, &CollectionItem)>,
    ) -> Self {
        let mut keys = BTreeSet::new();
        let sorted = sort.iter().map(|key| key.field.as_str());
        for raw in sorted.chain(list.filter.iter().map(|f| f.field.as_str())) {
            match Source::parse(raw) {
                Some(Source::Field(key)) => drop(keys.insert(key.to_owned())),
                Some(Source::Hop(key, sub)) => {
                    keys.extend([key.to_owned(), sub.to_owned()]);
                }
                Some(Source::System(_)) | None => {}
            }
        }
        // References go by the title of what they name.
        let shapes = desk.schema.iter();
        keys.extend(shapes.filter_map(|s| s.collection.title_field.clone()));
        let pointing = current.zip(pointing(&list.filter));
        let pointing = pointing.map(|((_, item), key)| (key.to_owned(), item.id.clone()));
        Self {
            stock,
            desk,
            tongue: None,
            pointing,
            slug: shape.collection.slug.clone(),
            keys,
            list: ListConfig {
                sort: sort.to_vec(),
                filter: list.filter.clone(),
                ..ListConfig::default()
            },
            current: current.map(|(slug, item)| Arc::new((slug.to_owned(), item.clone()))),
            around: Vec::new(),
            asked: HashSet::new(),
        }
    }

    async fn look(
        &self,
        which: Which<'_>,
        speaks: Option<Speaks<'_>>,
    ) -> Result<Vec<(String, PublishedItem)>, DbError> {
        let keep = |key: &str| self.keys.contains(key);
        glance::look(
            &mut *self.desk.library.conn().await?,
            self.stock.version,
            which,
            speaks,
            &keep,
        )
        .await
    }

    /// Ids of `items` that match, in order.
    async fn pass(
        &mut self,
        items: Vec<(String, PublishedItem)>,
    ) -> Result<Vec<String>, PublishError> {
        let mut own = self.collections(items).await?;
        loop {
            // The collection of the list comes last, and wins over what its own
            // items refer to in it.
            let mut all = std::mem::take(&mut self.around);
            let from = all.len();
            all.append(&mut own);
            let (slug, list) = (self.slug.clone(), self.list.clone());
            let (lang, zone) = (self.desk.lang.to_owned(), self.desk.zone.clone());
            let (current, tongue) = (self.current.clone(), self.tongue.clone());
            let (mut all, ids, missing) = blocking(move || {
                let nothing = Partly::default();
                let resolver = Resolver::new(&all, &lang).in_zone(&zone).partly(&nothing);
                let resolver = match tongue {
                    Some(tongue) => resolver.speaking(tongue),
                    None => resolver,
                };
                let current = current.as_deref();
                let current = current.map(|(collection, item)| Current { collection, item });
                let listed = resolver.list(&slug, &list, current);
                let ids: Vec<String> = listed.into_iter().map(|item| item.id.clone()).collect();
                let missing = resolver.gaps().items;
                drop(resolver);
                Ok((all, ids, missing))
            })
            .await?;
            own = all.split_off(from);
            self.around = all;
            let missing = missing.into_iter();
            let missing: Vec<String> = missing.filter(|id| self.asked.insert(id.clone())).collect();
            if missing.is_empty() {
                return Ok(ids);
            }
            let stored = self.look(Which::Ids(&missing), None).await?;
            let missing: HashSet<String> = missing.into_iter().collect();
            let own = self.stock.own.iter();
            let own = own.filter(|(_, item)| missing.contains(&item.id));
            let own_ids: HashSet<&str> = own.clone().map(|(_, item)| &*item.id).collect();
            let stored = stored.into_iter();
            let stored = stored.filter(|(_, item)| !own_ids.contains(&*item.id));
            let found = self
                .collections(stored.chain(own.cloned()).collect())
                .await?;
            self.around.extend(found);
        }
    }

    /// Items as the renderer has them, without what the page cannot show.
    async fn collections(
        &self,
        items: Vec<(String, PublishedItem)>,
    ) -> Result<Vec<Collection>, PublishError> {
        let is_file = |ty| ty == FieldType::File;
        let is_picture = |ty| matches!(ty, FieldType::Image | FieldType::Gallery);
        let mut out = Vec::new();
        let (mut files, mut pictures) = (Vec::new(), Vec::new());
        let mut rest = items;
        let shapes = self.desk.schema.iter();
        for shape in shapes.filter(|s| self.desk.reached.contains(&s.collection.slug)) {
            let is_here = |(id, _): &(String, _)| *id == shape.collection.id;
            let (here, others): (Vec<_>, Vec<_>) = rest.into_iter().partition(is_here);
            rest = others;
            let here: Vec<PublishedItem> = here.into_iter().map(|(_, item)| item).collect();
            if !here.is_empty() {
                render::media_field_values(&shape.fields, &here, is_file, &mut files);
                render::media_field_values(&shape.fields, &here, is_picture, &mut pictures);
                out.push((shape, here));
            }
        }
        let library = self.desk.library;
        let mut media = match files.is_empty() {
            true => MediaFiles::default(),
            false => library.files([], &files).await?,
        };
        // Whether a picture is there decides whether its field is empty.
        if let Some(dir) = &library.dir {
            media.find(&library.pool, dir, &pictures).await?;
        }
        let out = out.into_iter();
        Ok(out
            .map(|(shape, items)| render::collection(shape, &items, &media))
            .collect())
    }
}
