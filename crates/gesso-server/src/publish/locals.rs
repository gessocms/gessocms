//! What a build knows about the locations of a site: which of them offers what,
//! what head office changed for many of them, and how a page looks at one.
//!
//! Changes are put into the values of the locations when these are read, so
//! everything after that treats them like values somebody wrote there. What a
//! page of a location leaves out or has of its own is decided when the page is
//! made, by [`gesso_render::local::fit`].

use super::site::{hash, Instead, Row, Site, Uses, What};
use super::voices::Voices;
use super::PublishError;
use crate::render::MediaSource;
use crate::render::Template;
use gesso_core::content::address::url_path;
use gesso_core::content::{FieldType, Shape};
use gesso_core::languages::{item_path, split};
use gesso_core::local::{is_blank, is_on, put, Act, Mode, Parts, Section};
use gesso_core::places::{How, Spot};
use gesso_core::zone::Zone;
use gesso_db::locations::{self, List, ListKind, Setup};
use gesso_db::published::{PublishedItem, PublishedRow};
use gesso_render::local::{self, Priced, Sees};
use gesso_render::{CollectionItem, Current, FieldValue, Resolver};
use serde_json::Value;
use sqlx::SqliteConnection;
use std::collections::{BTreeSet, HashMap, HashSet};

/// The locations of a site, for one build.
pub(crate) struct Locals {
    setup: Setup,
    /// Whether the extension is on. Without it, texts still get their values.
    on: bool,
    now: i64,
    /// By id of the entry, in every language.
    places: HashMap<String, Place>,
    /// Keys of the fields that texts can name, and the one with the title.
    fields: HashSet<String>,
    title: String,
    /// The layout that a few locations try, and its key.
    pub(super) trial: Option<(BTreeSet<String>, Row)>,
    pub(super) template: Option<(String, Template)>,
    /// Which collection has the locations, by its place in the site that is
    /// rendered.
    at: Option<usize>,
    lists: Vec<Offered>,
    /// Id and title of what locations offer, in the main language, when there are
    /// forms: their choices can be such titles.
    choices: Vec<(String, String)>,
    /// The next moment something begins or ends.
    due: Option<i64>,
    /// What entries cost themselves, by their id in the main language, where a
    /// change for all locations is shown on the pages of nobody too.
    was: HashMap<String, String>,
}

/// A location, in one language.
pub(super) struct Place {
    /// Of the entry in the main language, which all rules name.
    pub id: String,
    pub spot: Spot,
    pub parts: Parts,
    /// What a clock shows there, `2027-01-31T09:30:00`.
    pub clock: String,
    pub shared: Vec<(String, Section)>,
}

impl Place {
    fn today(&self) -> &str {
        self.clock.get(..10).unwrap_or_default()
    }
}

/// A collection that locations offer from.
struct Offered {
    list: List,
    /// Its place in the site that is rendered.
    at: usize,
    /// Address of the collection, and its last part.
    route: Option<String>,
    /// Id in the main language of each item, and what a location shows of it.
    items: Vec<(String, [u8; 32])>,
}

impl Locals {
    pub(super) async fn load(
        conn: &mut SqliteConnection,
        site: &str,
        instead: &mut Instead,
    ) -> Result<Option<Self>, PublishError> {
        let Some((collection, _)) = locations::site_in(conn, site).await? else {
            return Ok(None);
        };
        let on = locations::on_in(conn, site).await?;
        let mut setup = match (on, instead.setup.take()) {
            (true, Some(setup)) => setup,
            (true, None) => locations::setup_in(conn, site).await?.unwrap_or_default(),
            (false, _) => switched_off(conn, site).await?,
        };
        setup.collection = collection;
        setup.changes.extend(instead.change.take().filter(|_| on));
        let trial = match setup.trial.take() {
            Some(trial) => {
                let few = trial.few();
                let mut row = PublishedRow {
                    id: trial.page_id,
                    site_id: site.to_owned(),
                    slug: String::new(),
                    title: trial.title,
                    tree_json: trial.tree_json,
                    seo_json: trial.seo_json,
                    published_at: trial.created_at,
                };
                let version = gesso_db::parts::Version::Live;
                gesso_db::parts::place_in(conn, site, std::iter::once(&mut row), version).await?;
                Some((few, Row::new(row)?))
            }
            None => None,
        };
        Ok(Some(Self {
            setup,
            on,
            now: gesso_db::now_ms(),
            places: HashMap::new(),
            fields: HashSet::new(),
            title: String::new(),
            trial,
            template: None,
            at: None,
            lists: Vec::new(),
            choices: Vec::new(),
            due: None,
            was: HashMap::new(),
        }))
    }

    pub(super) fn is_on(&self) -> bool {
        self.on
    }

    pub(super) fn due(&self) -> Option<i64> {
        self.due
    }

    pub(super) fn trial_uses(&self) -> Option<&Uses> {
        self.trial.as_ref().map(|(_, row)| &row.uses)
    }

    /// Whether the entries of this content type are the locations.
    pub(super) fn has(&self, shape: &Shape) -> bool {
        self.setup.collection == shape.collection.id
    }

    /// Whether the items of this collection are read as a whole.
    pub(super) fn needs(&self, collection: &str) -> bool {
        self.setup.collection == collection || self.setup.list(collection).is_some()
    }

    /// Whether locations offer from this collection.
    pub(super) fn lists(&self, shape: &Shape) -> bool {
        self.on && self.setup.list(&shape.collection.id).is_some()
    }

    /// A new price at all locations is the price: the page of the service and
    /// every list of services show it, on the clock of the site, until it ends.
    pub(super) fn price_everywhere<'i>(
        &mut self,
        items: impl Iterator<Item = &'i mut PublishedItem>,
        voices: &Voices,
        zone: &Zone,
    ) {
        let clock = zone.local_ms(self.now);
        let mut prices: HashMap<&str, &str> = HashMap::new();
        let mut edges = Vec::new();
        for change in &self.setup.changes {
            let Act::Price { entry, price, .. } = &change.act else {
                continue;
            };
            if change.at.how != How::All || change.few.is_some() {
                continue;
            }
            edges.extend([&change.starts, &change.ends].into_iter().flatten());
            if is_on(&clock, change.starts.as_deref(), change.ends.as_deref()) {
                prices.insert(entry, price);
            }
        }
        let edges = edges
            .iter()
            .filter_map(|at| zone.moment(&format!("{at}:00")));
        let edges = edges.map(|at| at + 1000).filter(|at| *at > self.now);
        self.due = edges.chain(self.due).min();
        if prices.is_empty() {
            return;
        }
        for item in items {
            let id = voices.main_id(&item.id);
            let Some(price) = prices.get(id) else {
                continue;
            };
            let old = item.data.insert("price".into(), (*price).into());
            let old = old.as_ref().and_then(Value::as_str).unwrap_or_default();
            self.was.insert(id.to_owned(), old.to_owned());
        }
    }

    /// Put the changes of head office into the values of the locations, and
    /// learn what each of them wrote. Returns the pictures all of it shows.
    pub(super) fn read<'i>(
        &mut self,
        shape: &Shape,
        items: impl Iterator<Item = &'i mut PublishedItem>,
        voices: &Voices,
        zone: &Zone,
    ) -> Vec<String> {
        for field in &shape.fields {
            let scalar = matches!(
                field.field_type,
                FieldType::Text
                    | FieldType::LongText
                    | FieldType::Email
                    | FieldType::Url
                    | FieldType::Number
                    | FieldType::Date
                    | FieldType::Select
            );
            if scalar {
                self.fields.insert(field.key.clone());
            }
        }
        self.title = shape.collection.title_field.clone().unwrap_or_default();
        self.fields.insert("name".to_owned());
        let mut srcs = Vec::new();
        let mut zones: HashMap<String, (Zone, String)> = HashMap::new();
        let mut edges: BTreeSet<(String, String)> = BTreeSet::new();
        let of_changes: Vec<_> = (self.setup.changes.iter())
            .flat_map(|change| [&change.starts, &change.ends])
            .flatten()
            .cloned()
            .collect();
        let items: Vec<&mut PublishedItem> = items.collect();
        // The entry in the main language says where a location is, also when
        // the name of its state is translated.
        let mut main: HashMap<String, (Spot, Vec<Option<Value>>)> = HashMap::new();
        let changed: Vec<&str> = (self.setup.changes.iter())
            .filter_map(|change| match &change.act {
                Act::Field { field, .. } => Some(field.as_str()),
                _ => None,
            })
            .collect();
        if self.on && !voices.all.is_empty() {
            let own = items.iter().filter(|item| split(&item.slug).0.is_none());
            main.extend(own.map(|item| {
                let values = changed.iter().map(|key| item.data.get(*key).cloned());
                let spot = Spot::of(&item.id, &item.data);
                (item.id.clone(), (spot, values.collect()))
            }));
        }
        for item in items {
            let id = voices.main_id(&item.id).to_owned();
            let first = main.get(&id).filter(|_| id != item.id);
            let translated = |field: &str| {
                let at = changed.iter().position(|key| *key == field);
                let said = first.zip(at).and_then(|((_, values), at)| values.get(at));
                let own = item.data.get(field);
                said.is_some_and(|said| !is_blank(own) && said.as_ref() != own)
            };
            let translated: HashSet<&str> = changed
                .iter()
                .copied()
                .filter(|key| translated(key))
                .collect();
            let named = item.data.get("zone").and_then(Value::as_str).unwrap_or("");
            let named = named.trim().to_owned();
            let (_, clock) = zones.entry(named.clone()).or_insert_with(|| {
                let own = Zone::named(&named).filter(|_| !named.is_empty());
                let own = own.unwrap_or_else(|| zone.clone());
                let clock = own.local_ms(self.now);
                (own, clock)
            });
            let clock = clock.clone();
            let mut place = Place {
                spot: first.map_or_else(|| Spot::of(&id, &item.data), |(spot, _)| spot.clone()),
                parts: Parts::default(),
                shared: Vec::new(),
                clock,
                id,
            };
            if self.on {
                let parts = Parts::of(&item.data);
                if parts.check().is_ok() {
                    place.parts = parts;
                }
                for change in &self.setup.changes {
                    let few = change.few.as_ref();
                    let holds = change.at.has(&place.spot)
                        && few.is_none_or(|few| few.contains(&place.id))
                        && is_on(
                            &place.clock,
                            change.starts.as_deref(),
                            change.ends.as_deref(),
                        );
                    match &change.act {
                        // What somebody translated stays in that language.
                        Act::Field { field, .. } if translated.contains(field.as_str()) => {}
                        Act::Field { field, value, mode } if holds => {
                            put(&mut item.data, field, value, *mode);
                        }
                        Act::Section { section } if holds => {
                            place.shared.push((section.at.clone(), section.clone()));
                        }
                        Act::Same { blocks } if holds => {
                            place.parts.own.retain(|block, _| !blocks.contains(block));
                        }
                        _ => {}
                    }
                }
                srcs.extend(place.shared.iter().map(|(_, s)| s.src.clone()));
                srcs.extend(srcs_of(&place.parts));
                edges.extend(of_changes.iter().map(|edge| (named.clone(), edge.clone())));
                let offers = self.setup.offers.get(&place.id).into_iter().flatten();
                let days = offers.filter_map(|(_, offer)| offer.from_day.clone());
                edges.extend(days.map(|day| (named.clone(), day)));
                let other = item.data.get("special_hours").and_then(Value::as_array);
                for day in other.into_iter().flatten() {
                    let of = |key: &str| day.get(key).and_then(Value::as_str);
                    let last = of("until").filter(|d| !d.is_empty()).or_else(|| of("from"));
                    let over = last.map(|day| format!("{day}T23:59:59"));
                    edges.extend(over.map(|over| (named.clone(), over)));
                }
            }
            self.places.insert(item.id.clone(), place);
        }
        let moments = edges.iter().filter_map(|(zone, at)| {
            let whole = match at.len() {
                16 => format!("{at}:00"),
                _ => at.clone(),
            };
            zones.get(zone)?.0.moment(&whole)
        });
        // The last second of a day is over when the next one begins.
        let due = moments.map(|at| at + 1000).filter(|at| *at > self.now);
        self.due = due.min();
        srcs.retain(|src| !src.is_empty());
        srcs
    }

    /// Learn where everything is, once all items are there.
    pub(super) fn settle(
        &mut self,
        collections: &[(&Shape, &[CollectionItem])],
        voices: &Voices,
        asks: bool,
    ) {
        self.choices.clear();
        self.lists.clear();
        for (at, (shape, items)) in collections.iter().enumerate() {
            let id = &shape.collection.id;
            if self.setup.collection == *id {
                self.at = Some(at);
            }
            if let Some(list) = self.setup.list(id) {
                if asks {
                    let main = items.iter().filter(|item| split(&item.slug).0.is_none());
                    let main = main.map(|item| (item.id.clone(), item.title.clone()));
                    self.choices.extend(main);
                }
                let items = items.iter();
                let items = items.map(|item| (voices.main_id(&item.id).to_owned(), face(item)));
                self.lists.push(Offered {
                    list: list.clone(),
                    at,
                    route: shape.collection.route.clone(),
                    items: items.collect(),
                });
            }
        }
    }

    pub(super) fn place(&self, id: &str) -> Option<&Place> {
        self.places.get(id)
    }

    /// Whether it tries the new layout.
    fn tries(&self, id: &str) -> bool {
        let few = self.trial.as_ref().map(|(few, _)| few);
        let place = self.places.get(id);
        few.zip(place)
            .is_some_and(|(few, place)| few.contains(&place.id))
    }

    /// The layout that this location tries.
    pub(super) fn template_of(&self, id: &str) -> Option<&Template> {
        let template = self.template.as_ref().filter(|_| self.tries(id));
        template.map(|(_, template)| template)
    }

    /// Whether a location offers an entry, by its id in the main language.
    fn offers(&self, place: &Place, entry: &str) -> bool {
        self.setup.offers(&place.spot, entry, place.today())
    }

    /// What a form at this location does not have among its choices.
    fn withheld(&self, place: &Place) -> Vec<&str> {
        let (has, not): (Vec<_>, Vec<_>) =
            (self.choices.iter()).partition(|(id, _)| self.offers(place, id));
        let not = not.iter().map(|(_, title)| title.as_str());
        not.filter(|title| !has.iter().any(|(_, other)| other == title))
            .collect()
    }

    fn is_owned(&self, entry: &str) -> bool {
        self.setup
            .fors
            .get(entry)
            .is_some_and(|rule| rule.owner.is_some())
    }

    /// The price of an entry there, when it is another one.
    fn price(&self, place: &Place, entry: &str) -> Option<&str> {
        let own = self.setup.offer(&place.id, entry);
        let price = own.and_then(|offer| offer.price.as_deref());
        // Where the change has not begun yet, or where they keep theirs.
        let mut price = price.or_else(|| self.was.get(entry).map(String::as_str));
        for change in &self.setup.changes {
            let Act::Price {
                entry: named,
                price: new,
                mode,
            } = &change.act
            else {
                continue;
            };
            let few = change.few.as_ref();
            let holds = named == entry
                && change.at.has(&place.spot)
                && few.is_none_or(|few| few.contains(&place.id))
                && is_on(
                    &place.clock,
                    change.starts.as_deref(),
                    change.ends.as_deref(),
                );
            let keeps = *mode == Mode::Keep && own.is_some_and(|offer| offer.price.is_some());
            if holds && !keeps {
                price = Some(new);
            }
        }
        price
    }

    /// Changes with everything a location shows besides its own values.
    fn key_of(&self, place: &Place, item: &CollectionItem) -> [u8; 32] {
        let mut h = blake3::Hasher::new();
        let folder = split(&item.slug).0;
        let own = serde_json::to_vec(&(&place.parts, &place.shared)).unwrap_or_default();
        h.update(&(own.len() as u64).to_le_bytes());
        h.update(&own);
        let left = local::hours_of(item).other;
        let left = left
            .iter()
            .filter(|day| day.until.as_str() >= place.today());
        h.update(&(left.count() as u64).to_le_bytes());
        if self.tries(&item.id) {
            h.update(
                self.template
                    .as_ref()
                    .map_or(&[], |(key, _)| key.as_bytes()),
            );
        }
        for list in &self.lists {
            for (id, face) in &list.items {
                if self.offers(place, id) {
                    h.update(face);
                    let offer = self.setup.offer(&place.id, id);
                    let note = offer.and_then(|offer| offer.note.as_deref());
                    for text in [self.price(place, id), note] {
                        h.update(&(text.map_or(u64::MAX, |t| t.len() as u64)).to_le_bytes());
                        h.update(text.unwrap_or_default().as_bytes());
                    }
                }
            }
        }
        for title in self.withheld(place) {
            h.update(&(title.len() as u64).to_le_bytes());
            h.update(title.as_bytes());
        }
        h.update(folder.unwrap_or_default().as_bytes());
        h.finalize().into()
    }
}

/// What is left while the extension is off: news of one location do not become
/// news of everybody.
async fn switched_off(conn: &mut SqliteConnection, site: &str) -> Result<Setup, PublishError> {
    let mut out = Setup {
        fors: locations::fors_in(conn, site).await?,
        ..Setup::default()
    };
    out.fors.retain(|_, rule| rule.owner.is_some());
    if !out.fors.is_empty() {
        out.lists = locations::lists_in(conn, site).await?;
        out.lists.iter_mut().for_each(|list| list.own_pages = false);
    }
    Ok(out)
}

/// Everything of an entry that the page of a location can show in a list.
fn face(item: &CollectionItem) -> [u8; 32] {
    let shown = (&item.id, &item.title, &item.url, item.position);
    let some = ["summary", "price"].map(|key| item.data.get(key));
    let shown = serde_json::to_vec(&(shown, some)).unwrap_or_default();
    *blake3::hash(&shown).as_bytes()
}

fn srcs_of(parts: &Parts) -> impl Iterator<Item = String> + '_ {
    let sections = parts.added.iter();
    let sections = sections.chain(parts.pages.iter().flat_map(|page| &page.sections));
    let own = parts.own.values().filter_map(|own| own.get("src"));
    sections.map(|section| &section.src).chain(own).cloned()
}

/// What decides which items the lists of a page have.
enum View<'a> {
    /// A page that belongs to no location.
    Anywhere,
    At(&'a Place),
    /// About an entry, by its id in the main language. A list of locations has
    /// those that offer it.
    About(&'a str),
}

struct Eyes<'a> {
    site: &'a Site,
    locals: &'a Locals,
    view: View<'a>,
}

impl Sees for Eyes<'_> {
    fn cares(&self, collection: usize) -> bool {
        self.locals.lists.iter().any(|list| list.at == collection)
            || (self.locals.at == Some(collection) && matches!(self.view, View::About(_)))
    }

    fn sees(&self, collection: usize, item: usize) -> bool {
        let list = self.locals.lists.iter().find(|list| list.at == collection);
        let entry = list.and_then(|list| Some(list.items.get(item)?.0.as_str()));
        match (&self.view, entry) {
            (View::At(place), Some(entry)) => self.locals.offers(place, entry),
            (_, Some(entry)) => !self.locals.is_owned(entry),
            (View::About(entry), None) => {
                let items = &self.site.render.collections[collection].items;
                let place = items.get(item).and_then(|item| self.locals.place(&item.id));
                place.is_none_or(|place| self.locals.offers(place, entry))
            }
            (_, None) => true,
        }
    }
}

/// Where a page belongs.
#[derive(Clone, Copy, Default)]
pub(super) struct Belongs<'a> {
    pub place: Option<(&'a Place, &'a CollectionItem)>,
    /// Id in the main language of the entry that the page is about, unless it
    /// is one of the location itself.
    about: Option<&'a str>,
}

impl<'a> Belongs<'a> {
    pub(super) fn about(&self) -> Option<&'a str> {
        self.about
    }
}

impl Site {
    /// The location of a page, or what it is about.
    pub(super) fn belongs<'s>(&'s self, what: &What<'s>) -> Belongs<'s> {
        let Some(locals) = &self.locals else {
            return Belongs::default();
        };
        let item = match what {
            What::Page(_) => return Belongs::default(),
            What::There(_, item) => item,
            What::Item(subject) | What::Own(subject, _) => subject.item,
        };
        let entry = |id: &str| {
            let id = self.voices.main_id(id);
            let mut entries = locals.lists.iter().flat_map(|list| &list.items);
            entries
                .find(|(entry, _)| entry == id)
                .map(|(id, _)| id.as_str())
        };
        if let Some(place) = locals.place(&item.id) {
            let about = match what {
                What::There(subject, _) => entry(&subject.item.id),
                _ => None,
            };
            return Belongs {
                place: Some((place, item)),
                about,
            };
        }
        Belongs {
            place: None,
            about: entry(&item.id),
        }
    }

    /// Do something with the items as a page sees them. Only a page that is
    /// made needs `own`, what is different about them there.
    pub(super) fn seen<R>(
        &self,
        what: &What<'_>,
        base: &Resolver<'_>,
        made: bool,
        then: impl FnOnce(&Resolver<'_>) -> R,
    ) -> R {
        let hides = |locals: &&Locals| locals.on || !locals.setup.fors.is_empty();
        let Some(locals) = self.locals.as_ref().filter(hides) else {
            return then(base);
        };
        let belongs = self.belongs(what);
        let eyes = Eyes {
            site: self,
            locals,
            view: match (belongs.place, belongs.about) {
                (Some((place, _)), _) => View::At(place),
                (None, Some(entry)) => View::About(entry),
                _ => View::Anywhere,
            },
        };
        let own = belongs.place.filter(|_| made);
        let own = own.map(|(place, item)| self.own_items(locals, place, item));
        let slug = |at: usize| self.render.collections[at].slug.as_str();
        let current = matches!(what, What::There(..))
            .then_some(belongs.place)
            .flatten();
        let local = local::Local {
            sees: &eyes,
            own: own.unwrap_or_default(),
            place: current.zip(locals.at).map(|((_, item), at)| Current {
                collection: slug(at),
                item,
            }),
        };
        then(&base.from(&local))
    }

    /// Path of a location.
    fn path_of_place(&self, locals: &Locals, item: &CollectionItem) -> Option<String> {
        let shape = self.shape_at(locals.at?);
        Some(item_path(shape.collection.route.as_ref()?, &item.slug))
    }

    /// Path of the page of an entry at a location.
    fn path_there(&self, above: &str, list: &Offered, slug: &str) -> Option<String> {
        let route = list.route.as_deref()?;
        let last = route.rsplit('/').next()?;
        Some(format!("{above}/{last}/{}", split(slug).1))
    }

    /// The entries that are different at a location: they lead to its own page
    /// about them, or have another price or sentence.
    fn own_items(
        &self,
        locals: &Locals,
        place: &Place,
        item: &CollectionItem,
    ) -> HashMap<String, CollectionItem> {
        let mut out = HashMap::new();
        let above = self.path_of_place(locals, item);
        let folder = split(&item.slug).0;
        for list in &locals.lists {
            let entries = &self.render.collections[list.at].items;
            for ((id, _), entry) in list.items.iter().zip(entries) {
                if split(&entry.slug).0 != folder || !locals.offers(place, id) {
                    continue;
                }
                let own_page = list.list.own_pages && !locals.is_owned(id);
                let page = above.as_deref().filter(|_| own_page);
                let page = page.and_then(|above| self.path_there(above, list, &entry.slug));
                let price = locals.price(place, id);
                let note = locals.setup.offer(&place.id, id);
                let note = note.and_then(|offer| offer.note.as_deref());
                if page.is_none() && price.is_none() && note.is_none() {
                    continue;
                }
                let mut entry = entry.clone();
                if let Some(page) = page {
                    entry.url = Some(url_path(&page));
                }
                if let Some(price) = price {
                    let price = FieldValue::Text(price.to_owned());
                    entry.data.insert("price".into(), price);
                }
                if let Some(note) = note {
                    let said = entry.data.get("summary").map(FieldValue::display);
                    let said = format!("{} {note}", said.unwrap_or_default());
                    let said = FieldValue::LongText(said.trim().to_owned());
                    entry.data.insert("summary".into(), said);
                }
                out.insert(entry.id.clone(), entry);
            }
        }
        out
    }

    /// The services of a location with what they cost there.
    pub(super) fn priced(&self, place: &Place, item: &CollectionItem) -> Vec<Priced> {
        let Some(locals) = &self.locals else {
            return Vec::new();
        };
        let own = self.own_items(locals, place, item);
        let folder = split(&item.slug).0;
        let mut out = Vec::new();
        let lists = locals.lists.iter();
        for list in lists.filter(|list| list.list.kind == ListKind::Services) {
            let entries = &self.render.collections[list.at].items;
            let all = list.items.iter().zip(entries);
            let all = all.filter(|((id, _), entry)| {
                split(&entry.slug).0 == folder && locals.offers(place, id)
            });
            let mut all: Vec<&CollectionItem> = all
                .map(|(_, entry)| own.get(&entry.id).unwrap_or(entry))
                .collect();
            all.sort_by(|a, b| (a.position, &a.title).cmp(&(b.position, &b.title)));
            out.extend(all.into_iter().map(|entry| {
                let of = |key: &str| entry.data.get(key).map(FieldValue::display);
                Priced {
                    name: entry.title.clone(),
                    page: entry.url.clone(),
                    about: of("summary").unwrap_or_default(),
                    price: of("price").unwrap_or_default(),
                }
            }));
        }
        out
    }

    /// The locations in a language that a finder has: all, or those that offer
    /// what the page is about.
    fn findable(&self, folder: Option<&str>, about: Option<&str>) -> Vec<&CollectionItem> {
        let Some((locals, at)) = self.locals.as_ref().and_then(|l| Some((l, l.at?))) else {
            return Vec::new();
        };
        let all = self.render.collections[at].items.iter();
        all.filter(|item| split(&item.slug).0 == folder)
            .filter(|item| {
                let place = locals.place(&item.id).zip(about);
                place.is_none_or(|(place, entry)| locals.offers(place, entry))
            })
            .collect()
    }

    /// Changes when a finder in this language shows something else.
    pub(super) fn finder_key(&self, folder: Option<&str>, about: Option<&str>) -> String {
        let mut h = blake3::Hasher::new();
        for item in self.findable(folder, about) {
            let some = ["street", "postcode", "town", "region", "phone"];
            let some = some.map(|key| item.data.get(key));
            let shown = serde_json::to_vec(&(&item.title, &item.url, some)).unwrap_or_default();
            h.update(&(shown.len() as u64).to_le_bytes());
            h.update(&shown);
        }
        h.finalize().to_hex().to_string()
    }

    /// Fit the page to its location, before its bindings are filled in.
    pub(super) fn fit(
        &self,
        page: &mut gesso_render::RenderPage,
        belongs: Belongs<'_>,
        path: &str,
    ) {
        let Some(locals) = self.locals.as_ref().filter(|locals| locals.is_on()) else {
            return;
        };
        if let Some((place, _)) = belongs.place {
            let names = locals.withheld(place);
            if !names.is_empty() {
                local::without_choices(&mut page.tree, &names);
            }
        }
        if !local::is_local(&page.tree) {
            return;
        }
        let voice = self.voices.at(path);
        let folder = voice.map(|voice| voice.folder.as_str());
        let lang = self.voices.render(path, &self.render).lang.as_str();
        let about = belongs.about;
        let picture = |src: &str| {
            let found = self.media.resolve(src);
            found.unwrap_or_else(|| gesso_render::ImageAsset::new(src, ""))
        };
        let given = |name: &str| match belongs.place {
            // Only itself until somebody searches, so that a new address does
            // not change the pages of all the others.
            Some((_, item)) if name == local::FINDER => {
                Some(local::finder(&[item], about.map(short), lang))
            }
            None if name == local::FINDER => {
                let places = self.findable(folder, about);
                Some(local::finder(&places, about.map(short), lang))
            }
            Some((place, item)) => {
                let priced = || self.priced(place, item);
                local::given(name, item, &priced, lang, place.today())
            }
            None => None,
        };
        let place = belongs.place.map(|(place, _)| place);
        let visit = local::Visit {
            spot: place.map(|place| &place.spot),
            parts: place.map(|place| &place.parts),
            shared: place.map_or(&[], |place| place.shared.as_slice()),
            picture: &picture,
            given: &given,
        };
        let root = gesso_render::RenderNode::new(
            page.tree.id.clone(),
            gesso_render::RenderNodeKind::Section,
        );
        let tree = std::mem::replace(&mut page.tree, root);
        if let Some(tree) = local::fit(tree, &visit) {
            page.tree = tree;
        }
    }

    /// Put the values of the location into the texts of the page.
    pub(super) fn fill_values(
        &self,
        page: &mut gesso_render::RenderPage,
        belongs: Belongs<'_>,
    ) -> BTreeSet<local::Missing> {
        let Some(locals) = &self.locals else {
            return BTreeSet::new();
        };
        local::fill_values(page, &|name| {
            if !locals.fields.contains(name) {
                return None;
            }
            let item = belongs.place.map(|(_, item)| item);
            Some(item.map_or_else(String::new, |item| {
                if name == "name" || name == locals.title {
                    return item.title.clone();
                }
                let value = item.data.get(name).map(FieldValue::display);
                value.unwrap_or_default()
            }))
        })
    }

    /// What of the location is in the key of its pages.
    pub(super) fn place_key(&self, item: &CollectionItem) -> Option<[u8; 32]> {
        let locals = self.locals.as_ref()?;
        let place = locals.place(&item.id)?;
        Some(locals.key_of(place, item))
    }

    /// The pages below those of the locations: about what each of them offers,
    /// and those that they wrote. With the place of the entry in its
    /// collection.
    pub(super) fn below(&self) -> Vec<Below<'_>> {
        let locals = self.locals.as_ref().filter(|locals| locals.on);
        let Some((locals, at)) = locals.and_then(|l| Some((l, l.at?))) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (n, item) in self.render.collections[at].items.iter().enumerate() {
            let above = self.path_of_place(locals, item);
            let Some((place, above)) = locals.place(&item.id).zip(above) else {
                continue;
            };
            let folder = split(&item.slug).0;
            for list in locals.lists.iter().filter(|list| list.list.own_pages) {
                let entries = &self.render.collections[list.at].items;
                for (i, ((id, _), entry)) in list.items.iter().zip(entries).enumerate() {
                    let shown = split(&entry.slug).0 == folder
                        && !locals.is_owned(id)
                        && locals.offers(place, id);
                    let path = shown.then(|| self.path_there(&above, list, &entry.slug));
                    if let Some(path) = path.flatten() {
                        out.push(Below {
                            path,
                            place: (at, n),
                            is: Is::Entry(list.at, i),
                        });
                    }
                }
            }
            for page in &place.parts.pages {
                out.push(Below {
                    path: format!("{above}/{}", page.slug),
                    place: (at, n),
                    is: Is::Own(page),
                });
            }
        }
        out
    }

    /// Everything about all locations for the script that finds one.
    pub(super) fn finder_file(&self) -> Option<String> {
        let locals = self.locals.as_ref()?;
        let about = locals
            .lists
            .iter()
            .filter(|list| list.list.kind == ListKind::Services);
        let about: Vec<_> = about.flat_map(|list| &list.items).collect();
        let items = &self.render.collections[locals.at?].items;
        let rows = items.iter().map(|item| {
            let of = |key: &str| {
                item.data
                    .get(key)
                    .map(FieldValue::display)
                    .unwrap_or_default()
            };
            let (lat, lng) = match local::position_of(item) {
                Some((lat, lng)) => (Some(lat), Some(lng)),
                None => (None, None),
            };
            let folder = split(&item.slug).0.unwrap_or_default();
            let services: BTreeSet<&str> =
                locals.place(&item.id).map_or_else(BTreeSet::new, |place| {
                    let offered = about.iter().filter(|(id, _)| locals.offers(place, id));
                    offered.map(|(id, _)| short(id)).collect()
                });
            serde_json::json!([
                item.url,
                item.title,
                of("street"),
                of("postcode"),
                of("town"),
                of("region"),
                of("phone"),
                lat,
                lng,
                services,
                folder
            ])
        });
        let rows: Vec<Value> = rows.collect();
        serde_json::to_string(&serde_json::json!({ "places": rows })).ok()
    }

    /// Addresses below a location that are gone, and the location they lead to
    /// now: path, id of the location, its path. `before` are those of the last
    /// publish.
    pub(super) fn gone<'p>(
        &self,
        before: impl Iterator<Item = &'p str>,
        live: &HashSet<&str>,
    ) -> Vec<(String, String, String)> {
        let Some((locals, at)) = self.locals.as_ref().and_then(|l| Some((l, l.at?))) else {
            return Vec::new();
        };
        let items = self.render.collections[at].items.iter();
        let paths = items.filter_map(|item| {
            let path = self.path_of_place(locals, item)?;
            live.contains(path.as_str()).then_some((path, item))
        });
        let paths: Vec<(String, &CollectionItem)> = paths.collect();
        let by_path: HashMap<&str, &str> = paths
            .iter()
            .map(|(p, i)| (p.as_str(), i.id.as_str()))
            .collect();
        let by_id: HashMap<&str, &str> = paths
            .iter()
            .map(|(p, i)| (i.id.as_str(), p.as_str()))
            .collect();
        let known = self.locals.iter().flat_map(|locals| &locals.setup.gone);
        let known = known.filter_map(|(path, id)| {
            let to = by_id.get(id.as_str())?;
            Some((path.clone(), id.clone(), (*to).to_owned()))
        });
        let new = before.filter_map(|path| {
            let mut above = path.match_indices('/').map(|(at, _)| &path[..at]);
            let (to, id) = above.find_map(|above| by_path.get_key_value(above))?;
            Some((path.to_owned(), (*id).to_owned(), (*to).to_owned()))
        });
        let all = known
            .chain(new)
            .filter(|(path, ..)| !live.contains(path.as_str()));
        all.collect()
    }

    fn shape_at(&self, at: usize) -> &Shape {
        &self.schema[self.loaded[at].shape]
    }
}

/// A page below that of a location. Items are named by their collection and
/// their place in it.
pub(super) struct Below<'a> {
    pub path: String,
    pub place: (usize, usize),
    pub is: Is<'a>,
}

pub(super) enum Is<'a> {
    Entry(usize, usize),
    Own(&'a gesso_core::local::OwnPage),
}

/// Enough of an id to tell the services of one site apart.
fn short(id: &str) -> &str {
    id.get(id.len().saturating_sub(8)..).unwrap_or(id)
}

/// Hash of the layout that a few try.
pub(super) fn trial_key(row: &Row, found: Vec<String>) -> String {
    let parts = found.into_iter().chain([row.hash.clone()]);
    let parts: Vec<String> = parts.collect();
    hash(parts.iter().map(String::as_bytes))
}
