//! The items around a single page, read as the page asks for them.
//!
//! A build reads every item, because each has a page and any page can list it.
//! One page shows a few. It is put together with what is at hand, says what it
//! missed ([`gesso_render::Gaps`]), and is put together again until nothing is
//! missing. Which items a list shows is decided by the same code as in a build,
//! over the short values of the items.

use super::media::MediaFiles;
use super::voices::Voices;
use super::{blocking, PublishError};
use crate::render;
use gesso_core::content::binding::{Source, CURRENT};
use gesso_core::content::{Dir, FieldType, FilterOp, ListConfig, Shape, SortKey};
use gesso_core::zone::Zone;
use gesso_db::glance::{self, Date, Speaks, Stretch, Version, Which};
use gesso_db::published::PublishedItem;
use gesso_db::DbError;
use gesso_render::{
    Answer, Collection, CollectionItem, Current, Partly, Question, Resolver, Tongue,
};
use sqlx::pool::PoolConnection;
use sqlx::{Sqlite, SqlitePool};
use std::collections::{BTreeSet, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

/// Items that are looked at first when a filter goes through them in the order
/// of the list. It ends once there are enough, and else takes more each time.
const FIRST: usize = if cfg!(test) { 3 } else { 64 };
/// Most items that are looked at together then.
const MOST: usize = if cfg!(test) { 8 } else { 4096 };

/// Where files of the library are looked up.
#[derive(Clone)]
pub(super) struct Library {
    pub pool: SqlitePool,
    pub dir: Option<PathBuf>,
}

impl Library {
    /// Held for one look only: the files of an item need another one.
    pub(super) async fn conn(&self) -> Result<PoolConnection<Sqlite>, DbError> {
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
pub(super) struct Stock {
    pub version: Version,
    /// Items in the place of what is stored, with the id of their collection.
    pub own: Vec<(String, PublishedItem)>,
    /// Ids that were looked up, also those nothing was found for.
    pub asked: HashSet<String>,
    pub known: Partly,
}

/// The site around a list.
pub(super) struct Desk<'a> {
    pub library: &'a Library,
    pub schema: &'a [Shape],
    /// Slugs of the collections that the page can show something of.
    pub reached: &'a BTreeSet<String>,
    pub lang: &'a str,
    pub zone: &'a Zone,
    pub voices: &'a Voices,
}

impl Stock {
    /// Which items the page of a list shows. `current` is the item around it,
    /// with the slug of its collection.
    pub(super) async fn answer(
        &self,
        desk: &Desk<'_>,
        question: &Question,
        current: Option<(&str, &CollectionItem)>,
    ) -> Result<Answer, PublishError> {
        let read = &question.read;
        let of = |s: &&Shape| s.collection.slug == read.collection;
        let Some(shape) = desk.schema.iter().find(of) else {
            return Ok(Answer::default());
        };
        let id = shape.collection.id.as_str();
        let sort = match read.list.sort.is_empty() {
            true => &shape.collection.settings.sort,
            false => &read.list.sort,
        };
        // An index has the items by date.
        let oldest = match sort.as_slice() {
            [] => Some(false),
            [key] if key.field == "$published_at" => Some(key.dir == Dir::Asc),
            _ => None,
        };
        let tongue = question.folder.as_deref();
        let tongue = tongue.and_then(|folder| desk.voices.tongue(folder));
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

        if let Some(oldest) = oldest.filter(|_| read.list.filter.is_empty()) {
            let count = match read.enough() {
                Some(_) => None,
                None => {
                    let stored = glance::count(
                        &mut *desk.library.conn().await?,
                        id,
                        self.version,
                        speaks,
                        &own_ids,
                    )
                    .await?;
                    Some(stored + own.len())
                }
            };
            let last = read
                .enough()
                .or(count.map(|count| read.window(count).0.end));
            let stretch = Stretch {
                oldest,
                after: None,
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
            let (range, total) = read.window(count.unwrap_or(dates.len()));
            let shown = dates.drain(range).map(|date| date.id);
            return Ok(Answer {
                ids: shown.collect(),
                total,
            });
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
            let pointing = sieve.pointing.clone();
            let which = match oldest {
                Some(oldest) => Which::Stretch(
                    id,
                    Stretch {
                        oldest,
                        after: after.as_ref(),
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
            if is_last || ids.len() >= enough {
                break;
            }
            size = (size * 4).min(MOST);
        }
        let (range, total) = read.window(ids.len());
        Ok(Answer {
            ids: ids.drain(range).collect(),
            total,
        })
    }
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
        let pointing = current.and_then(|(_, item)| {
            list.filter.iter().find_map(|f| {
                let points = f.value.as_str() == Some(CURRENT)
                    && matches!(f.op, FilterOp::Eq | FilterOp::Contains);
                match Source::parse(&f.field) {
                    Some(Source::Field(key)) if points => Some((key.to_owned(), item.id.clone())),
                    _ => None,
                }
            })
        });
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
            let is_own = |id: &str| self.stock.own.iter().any(|(_, item)| item.id == id);
            let stored = stored.into_iter().filter(|(_, item)| !is_own(&item.id));
            let own = self.stock.own.iter();
            let own = own.filter(|(_, item)| missing.contains(&item.id)).cloned();
            let found = self.collections(stored.chain(own).collect()).await?;
            self.around.extend(found);
        }
    }

    /// Items as the renderer has them, without what the page cannot show.
    async fn collections(
        &self,
        items: Vec<(String, PublishedItem)>,
    ) -> Result<Vec<Collection>, PublishError> {
        let is_file = |ty| matches!(ty, FieldType::Image | FieldType::Gallery | FieldType::File);
        let mut out = Vec::new();
        let mut files = Vec::new();
        let mut rest = items;
        let shapes = self.desk.schema.iter();
        for shape in shapes.filter(|s| self.desk.reached.contains(&s.collection.slug)) {
            let is_here = |(id, _): &(String, _)| *id == shape.collection.id;
            let (here, others): (Vec<_>, Vec<_>) = rest.into_iter().partition(is_here);
            rest = others;
            let here: Vec<PublishedItem> = here.into_iter().map(|(_, item)| item).collect();
            if !here.is_empty() {
                render::media_field_values(&shape.fields, &here, is_file, &mut files);
                out.push((shape, here));
            }
        }
        // Whether a picture is there decides whether its field is empty.
        let media = match files.is_empty() {
            true => MediaFiles::default(),
            false => self.desk.library.files([], &files).await?,
        };
        let out = out.into_iter();
        Ok(out
            .map(|(shape, items)| render::collection(shape, &items, &media))
            .collect())
    }
}
