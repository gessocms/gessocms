//! Places of one brand: a network of websites, many websites of one brand, or
//! one website with a page or an entry for each place. They become one content
//! type, `locations`, with one design for all of them. What is the same
//! everywhere is there once; what differs becomes a value of the place, and
//! each exception is a [`Decision`] that a person can turn around.

mod design;
mod facts;
mod mask;
mod merge;

pub use merge::{join, Site};

use super::build::{field_key, label, some};
use super::bundle::*;
use super::infer;
use super::slug::Taken;
use facts::{day_named, hours, lines_in, lines_of, times, Facts, Hours, Line, DAYS};
use gesso_core::local::Parts;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

/// Key and address of the content type.
pub const LOCATIONS: &str = "locations";
pub const SERVICES: &str = "services";
/// A field for what a place has alone and what plain sections cannot hold.
const ONLY_HERE: &str = "only_here";

/// Questions of one import. Beyond that nobody answers them one by one.
const MAX_DECISIONS: usize = 2_000;

/// What the add-on for locations keeps beside their entries, by the slugs of
/// the locations and the services.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Places {
    /// The locations that offer a service, by service.
    pub offers: BTreeMap<String, BTreeSet<String>>,
    /// What it costs at some of them, by service and location.
    pub prices: BTreeMap<String, BTreeMap<String, String>>,
    /// Their own words in the shared design, and their own sections.
    pub parts: BTreeMap<String, Parts>,
}

/// Something that is different at one place.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Decision {
    /// Stable for the same file.
    pub id: String,
    pub kind: DecisionKind,
    /// Slug and name of the place.
    pub place: String,
    pub place_name: String,
    /// What it is about: a service, a heading, a page.
    pub what: String,
    /// What the place says, and what the others say. Empty for nothing.
    pub own: String,
    pub common: String,
    pub answer: Answer,
    #[serde(skip)]
    effect: Effect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DecisionKind {
    /// It does not offer a service of the others.
    Service,
    Price,
    /// A sentence of a shared section in other words.
    Text,
    /// A section that no other place has.
    Section,
    /// A page that is the same everywhere else.
    Page,
}

impl DecisionKind {
    fn name(self) -> &'static str {
        match self {
            Self::Service => "service",
            Self::Price => "price",
            Self::Text => "text",
            Self::Section => "section",
            Self::Page => "page",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    /// As the place had it.
    #[default]
    Own,
    /// Like all the others.
    Common,
}

#[derive(Debug, Clone, PartialEq)]
enum Effect {
    /// Another value in a field of the location.
    Value {
        key: String,
        common: Option<FieldValue>,
    },
    /// It offers this service as well.
    Offer { service: String },
    /// It has the price of the others.
    Price { service: String },
    /// Its own words in a block of the design go.
    Words { block: String },
    /// Sections of its own go.
    Sections { ids: Vec<String> },
    /// Some text of a longer one.
    Cut { key: String, html: String },
    /// The page goes, and its address leads to the shared one.
    Page { path: String, shared: String },
}

impl ImportBundle {
    /// The import as a person answered. Whatever is not in `answers` stays as
    /// the place had it.
    pub fn answered(&self, answers: &BTreeMap<String, Answer>) -> Option<Self> {
        let is_common = |d: &&Decision| {
            let own = answers.get(&d.id).or_else(|| answers.get(d.kind.name()));
            own.or_else(|| answers.get("all")) == Some(&Answer::Common)
        };
        if !self.decisions.iter().any(|d| is_common(&d)) {
            return None;
        }
        let mut out = self.clone();
        for decision in &mut out.decisions {
            if is_common(&&*decision) {
                decision.answer = Answer::Common;
            }
        }
        for decision in self.decisions.iter().filter(is_common) {
            out.apply(decision);
        }
        Some(out)
    }

    fn apply(&mut self, decision: &Decision) {
        if let Effect::Page { path, shared } = &decision.effect {
            let Some(at) = self.pages.iter().position(|p| p.path == *path) else {
                return;
            };
            let page = self.pages.remove(at);
            let to = Target::Page(shared.clone());
            for one in &mut self.redirects {
                if one.to == Target::Page(path.clone()) {
                    one.to = to.clone();
                }
            }
            self.redirects
                .extend(page.old_address.map(|from| Redirect { from, to }));
            return;
        }
        if let Some(all) = &mut self.places {
            all.apply(decision);
        }
        let places = self.collections.iter_mut().find(|c| c.key == LOCATIONS);
        let item = places.and_then(|c| c.items.iter_mut().find(|i| i.slug == decision.place));
        let Some(item) = item else {
            return;
        };
        match &decision.effect {
            Effect::Value { key, common } => match common {
                Some(value) => {
                    item.values.insert(key.clone(), value.clone());
                }
                None => {
                    item.values.remove(key);
                }
            },
            Effect::Cut { key, html } => {
                if let Some(FieldValue::RichText(all)) = item.values.get_mut(key) {
                    *all = all.replacen(html.as_str(), "", 1);
                    if all.is_empty() {
                        item.values.remove(key);
                    }
                }
            }
            _ => {}
        }
    }
}

impl Places {
    fn apply(&mut self, decision: &Decision) {
        let place = &decision.place;
        match &decision.effect {
            Effect::Offer { service } => {
                let offered = self.offers.entry(service.clone()).or_default();
                offered.insert(place.clone());
            }
            Effect::Price { service } => {
                if let Some(own) = self.prices.get_mut(service) {
                    own.remove(place);
                }
            }
            Effect::Words { block } => {
                if let Some(parts) = self.parts.get_mut(place) {
                    parts.own.remove(block);
                }
            }
            Effect::Sections { ids } => {
                if let Some(parts) = self.parts.get_mut(place) {
                    parts.added.retain(|section| !ids.contains(&section.id));
                }
            }
            _ => {}
        }
    }
}

/// One place, before it is an entry.
#[derive(Debug, Clone, Default)]
struct Place {
    id: String,
    slug: String,
    name: String,
    /// Where its website began: `/austin/`.
    base: Option<String>,
    facts: Facts,
    /// The page about the place.
    home: Option<BundlePage>,
    status: Status,
    dates: Dates,
    seo: SeoFields,
    image: Option<MediaRef>,
    intro: Option<String>,
    values: BTreeMap<String, FieldValue>,
    parts: Parts,
    old_address: Option<String>,
}

/// An id that is the same whenever the same file is read, because an import
/// that was interrupted reads it again.
fn steady_id(seed: &str) -> String {
    const LETTERS: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let hash = Sha256::digest(seed.as_bytes());
    let letter = |(at, byte): (usize, &u8)| {
        // The first one says a time, which has fewer bits.
        let most = if at == 0 { 7 } else { 31 };
        char::from(LETTERS[usize::from(byte & most)])
    };
    hash.iter().take(26).enumerate().map(letter).collect()
}

/// What a place has beside its entry, by its slug.
fn parts_of(places: &mut [Place]) -> BTreeMap<String, Parts> {
    let all = places.iter_mut().map(|place| {
        let parts = std::mem::take(&mut place.parts);
        (place.slug.clone(), parts)
    });
    all.filter(|(_, parts)| !parts.is_empty()).collect()
}

fn sub(key: &str, name: &str, kind: FieldKind) -> FieldSpec {
    FieldSpec::new(key, name, kind).source(key)
}

/// The fields every location has, in the order people fill them in. Other
/// parts of the program rely on their keys.
fn standard() -> Vec<FieldSpec> {
    use FieldKind as K;
    let day = || {
        let mut day = sub("day", "Day", K::Select);
        day.choices = DAYS.iter().map(|(key, _)| (*key).to_owned()).collect();
        let label = |(key, name): &(&str, &str)| ((*key).to_owned(), (*name).to_owned());
        day.labels = DAYS.iter().map(label).collect();
        day
    };
    vec![
        FieldSpec::new(TITLE, "Name", K::Text)
            .required()
            .called("name"),
        FieldSpec::new(IMAGE, "Photo", K::Image).called("photo"),
        FieldSpec::new("pictures", "Pictures", K::Gallery),
        FieldSpec::new(EXCERPT, "Introduction", K::LongText).called("intro"),
        FieldSpec::new("street", "Street and number", K::Text),
        FieldSpec::new("postcode", "Postcode", K::Text),
        FieldSpec::new("town", "Town", K::Text),
        FieldSpec::new("region", "State or region", K::Text),
        FieldSpec::new("country", "Country", K::Text),
        FieldSpec::new("phone", "Phone", K::Text),
        FieldSpec::new("email", "Email", K::Email),
        FieldSpec::new("book", "Link for appointments", K::Url),
        FieldSpec::new("hours", "Opening hours", K::Repeater).rows(vec![
            day(),
            sub("opens", "Opens", K::Text),
            sub("closes", "Closes", K::Text),
        ]),
        FieldSpec::new("special_hours", "Days with other hours", K::Repeater).rows(vec![
            sub("from", "First day", K::Date),
            sub("until", "Last day", K::Date),
            sub("opens", "Opens", K::Text),
            sub("closes", "Closes", K::Text),
            sub("note", "Note", K::Text),
        ]),
        FieldSpec::new("lat", "Latitude", K::Number),
        FieldSpec::new("lng", "Longitude", K::Number),
        FieldSpec::new("map", "Picture of the map", K::Image),
        FieldSpec::new("zone", "Time zone", K::Text),
        FieldSpec::new("groups", "Groups", K::Repeater).rows(vec![sub("name", "Group", K::Text)]),
        FieldSpec::new("people", "People", K::Repeater).rows(vec![
            sub("name", "Name", K::Text),
            sub("job", "Role", K::Text),
            sub("photo", "Photo", K::Image),
        ]),
    ]
}

/// The content type with one entry for each place.
fn collection(
    places: Vec<Place>,
    more: Vec<FieldSpec>,
    template: Option<Layout>,
) -> BundleCollection {
    let mut fields = standard();
    fields.extend(more);
    let items = places.into_iter().map(item).collect();
    BundleCollection {
        key: LOCATIONS.into(),
        kind: CollectionKind::Other,
        name: "Locations".into(),
        singular: "Location".into(),
        route: Some(LOCATIONS.into()),
        is_silent: false,
        fields,
        items,
        template,
    }
}

fn item(place: Place) -> BundleItem {
    let Place { facts, .. } = &place;
    let mut values = place.values.clone();
    let texts = [
        ("street", &facts.street),
        ("postcode", &facts.postcode),
        ("town", &facts.town),
        ("region", &facts.region),
        ("country", &facts.country),
        ("phone", &facts.phone),
        ("email", &facts.email),
    ];
    for (key, value) in texts {
        if let Some(value) = some(value) {
            values.insert(key.to_owned(), FieldValue::Text(value));
        }
    }
    if let Some(hours) = facts.hours_value() {
        values.insert("hours".to_owned(), hours);
    }
    for (key, value) in [("lat", facts.lat), ("lng", facts.lng)] {
        if let Some(value) = value.and_then(serde_json::Number::from_f64) {
            values.insert(key.to_owned(), FieldValue::Number(value));
        }
    }
    BundleItem {
        id: place.id,
        slug: place.slug,
        title: place.name,
        status: place.status,
        dates: place.dates,
        seo: place.seo,
        excerpt: place.intro,
        image: place.image,
        values,
        old_address: place.old_address,
        ..BundleItem::default()
    }
}

/// What people call a content type or a page with places below it.
fn is_about_places(word: &str) -> bool {
    let word = word.trim_start_matches("wpsl-").trim_start_matches("our-");
    const WORDS: &[&str] = &[
        "location",
        "store",
        "shop",
        "branch",
        "office",
        "clinic",
        "practice",
        "studio",
        "restaurant",
        "salon",
        "standort",
        "filiale",
        "praxis",
        "loja",
        "unidade",
        "filial",
        "sucursal",
        "tienda",
        "sede",
        "agence",
        "magasin",
        "find-us",
        "where-we-are",
    ];
    WORDS.iter().any(|w| {
        let rest = word.strip_prefix(w);
        rest.is_some_and(|r| matches!(r, "" | "s" | "es" | "n" | "e" | "is"))
    })
}

/// The field of a location that a field of the old site fills.
fn known_as(key: &str) -> Option<&'static str> {
    let key = key
        .trim_start_matches("wpsl_")
        .trim_start_matches("location_")
        .trim_start_matches("store_");
    Some(match key {
        "street" | "address" | "address_1" | "address1" | "street_address" | "strasse"
        | "endereco" | "direccion" | "adresse" => "street",
        "town" | "city" | "ort" | "stadt" | "cidade" | "ciudad" | "ville" => "town",
        "postcode" | "zip" | "zip_code" | "zipcode" | "postal_code" | "plz" | "cep"
        | "codigo_postal" => "postcode",
        "region" | "state" | "county" | "province" | "bundesland" | "estado" | "provincia" => {
            "region"
        }
        "country" | "land" | "pais" => "country",
        "phone" | "phone_number" | "telephone" | "tel" | "telefon" | "telefone" | "telefono" => {
            "phone"
        }
        "email" | "email_address" | "e_mail" | "mail" | "e_mail_address" => "email",
        "book" | "booking" | "booking_url" | "booking_link" | "appointment"
        | "appointment_link" => "book",
        "hours" | "opening_hours" | "open_hours" | "business_hours" | "oeffnungszeiten"
        | "horario" | "horarios" => "hours",
        "lat" | "latitude" => "lat",
        "lng" | "lon" | "long" | "longitude" => "lng",
        "photo" | "picture" | "shop_photo" | "image" | "foto" => "photo",
        "pictures" | "gallery" | "photos" => "pictures",
        "people" | "team" | "staff" | "employees" => "people",
        "intro" | "tagline" | "introduction" | "short_description" => "intro",
        _ => return None,
    })
}

/// A place on a map is stored with numbers and settings of the map. Outside of
/// the locations only its address says something to people.
pub fn plain_addresses(bundle: &mut ImportBundle) {
    fn address(value: &FieldValue) -> Option<&str> {
        match value {
            FieldValue::Json(map) if map.get("lat").is_some() => map["address"].as_str(),
            _ => None,
        }
    }
    for c in bundle.collections.iter_mut().filter(|c| c.key != LOCATIONS) {
        for field in c.fields.iter_mut().filter(|f| f.kind == FieldKind::Json) {
            let mut values = c.items.iter().filter_map(|i| i.values.get(&field.key));
            if !values.all(|v| address(v).is_some()) {
                continue;
            }
            field.kind = FieldKind::Text;
            for value in c
                .items
                .iter_mut()
                .filter_map(|i| i.values.get_mut(&field.key))
            {
                if let Some(text) = address(value).map(str::to_owned) {
                    *value = FieldValue::Text(text);
                }
            }
        }
    }
}

/// Turn a content type of the old site that holds places into `locations`.
pub fn recognise(bundle: &mut ImportBundle) {
    if bundle
        .collections
        .iter()
        .any(|c| c.key == LOCATIONS && c.template.is_some())
    {
        return;
    }
    let is_one = |c: &&BundleCollection| {
        let keys: BTreeSet<&str> = c
            .fields
            .iter()
            .filter_map(|f| known_as(&f.source))
            .collect();
        c.kind == CollectionKind::Other
            && is_about_places(&super::slug::slugify(&c.singular))
            && ["street", "town", "phone", "hours", "lat"]
                .iter()
                .filter(|k| keys.contains(*k))
                .count()
                > 0
    };
    if let Some(at) = bundle.collections.iter().position(|c| is_one(&c)) {
        let old = bundle.collections.remove(at);
        if let Some(other) = bundle.collections.iter_mut().find(|c| c.key == LOCATIONS) {
            // Another content type has the name. It is not about places.
            other.key = format!("{LOCATIONS}-2");
        }
        let key = old.key.clone();
        bundle.collections.push(from_entries(old));
        bundle.places = Some(Places::default());
        retarget(bundle, &|target| match target {
            Target::Item { collection, slug } if *collection == key => Some(Target::Item {
                collection: LOCATIONS.into(),
                slug: slug.clone(),
            }),
            _ => None,
        });
        for field in bundle.collections.iter_mut().flat_map(|c| &mut c.fields) {
            if field.target.as_deref() == Some(&key) {
                field.target = Some(LOCATIONS.into());
            }
        }
        return;
    }
    siblings(bundle);
}

/// Send redirects and menus elsewhere.
fn retarget(bundle: &mut ImportBundle, to: &dyn Fn(&Target) -> Option<Target>) {
    fn walk(items: &mut [MenuItem], to: &dyn Fn(&Target) -> Option<Target>) {
        for item in items {
            if let Some(target) = to(&item.target) {
                item.target = target;
            }
            walk(&mut item.children, to);
        }
    }
    for one in &mut bundle.redirects {
        if let Some(target) = to(&one.to) {
            one.to = target;
        }
    }
    for menu in &mut bundle.menus {
        walk(&mut menu.items, to);
    }
}

fn from_entries(old: BundleCollection) -> BundleCollection {
    let known: BTreeMap<&str, &'static str> = old
        .fields
        .iter()
        .filter_map(|f| Some((f.key.as_str(), known_as(&f.source)?)))
        .collect();
    let mut more: Vec<FieldSpec> = Vec::new();
    let mut taken = Taken::default();
    for f in standard() {
        taken.reserve(&f.rename.as_deref().unwrap_or(&f.key).replace('_', "-"));
    }
    let mut kept: BTreeMap<String, String> = BTreeMap::new();
    for f in &old.fields {
        let is_own =
            known.contains_key(f.key.as_str()) || matches!(&*f.key, TITLE | IMAGE | EXCERPT);
        if !is_own && old.items.iter().any(|i| i.has(&f.key)) {
            let mut f = f.clone();
            if !matches!(&*f.key, BODY | AUTHOR) {
                let key = field_key(&f.key, &mut taken);
                kept.insert(f.key.clone(), key.clone());
                f.key = key;
            }
            more.push(f);
        }
    }
    let items = old.items.iter().map(|item| from_entry(item, &known, &kept));
    let items = items.collect();
    let mut out = collection(Vec::new(), more, None);
    out.items = items;
    out.template = Some(design::plain(&out));
    out
}

fn from_entry(
    old: &BundleItem,
    known: &BTreeMap<&str, &'static str>,
    kept: &BTreeMap<String, String>,
) -> BundleItem {
    let mut facts = Facts::default();
    let mut out = old.clone();
    out.values.clear();
    for (key, value) in &old.values {
        let Some(field) = known.get(key.as_str()) else {
            if let Some(new) = kept.get(key) {
                out.values.insert(new.clone(), value.clone());
            }
            continue;
        };
        let text = match value {
            FieldValue::Text(text) => text.trim().to_owned(),
            FieldValue::Number(n) => n.to_string(),
            FieldValue::Choices(list) => list.join(", "),
            _ => String::new(),
        };
        let slot = match *field {
            "street" => match value {
                FieldValue::Json(map) => {
                    on_map(map, &mut facts);
                    continue;
                }
                _ => {
                    // The whole address in one field.
                    let lines: Vec<&str> = text.lines().collect();
                    let whole = lines.join(", ");
                    let mut read = Facts::default();
                    read.address(&whole, None);
                    if read.postcode.is_empty() {
                        &mut facts.street
                    } else {
                        for (to, from) in [
                            (&mut facts.street, read.street),
                            (&mut facts.town, read.town),
                            (&mut facts.region, read.region),
                            (&mut facts.postcode, read.postcode),
                            (&mut facts.country, read.country),
                        ] {
                            if to.is_empty() {
                                *to = from;
                            }
                        }
                        continue;
                    }
                }
            },
            "town" => &mut facts.town,
            "postcode" => &mut facts.postcode,
            "region" => &mut facts.region,
            "country" => &mut facts.country,
            "phone" => &mut facts.phone,
            "email" => match infer::is_email(&text) {
                true => &mut facts.email,
                false => continue,
            },
            "lat" => {
                facts.lat = text.parse().ok();
                continue;
            }
            "lng" => {
                facts.lng = text.parse().ok();
                continue;
            }
            "hours" => {
                facts.hours = hours_of(value);
                continue;
            }
            "people" => {
                if let Some(people) = people_of(value) {
                    out.values.insert("people".into(), people);
                }
                continue;
            }
            "photo" => {
                if let FieldValue::Media(one) = value {
                    out.image = out.image.or_else(|| Some(one.clone()));
                }
                continue;
            }
            "intro" => {
                out.excerpt = out.excerpt.or_else(|| some(&text));
                continue;
            }
            other => {
                out.values.insert(other.to_owned(), value.clone());
                continue;
            }
        };
        if !text.is_empty() {
            *slot = text;
        }
    }
    let place = Place {
        facts,
        ..Place::default()
    };
    out.values.extend(item(place).values);
    out
}

/// A place picked on a map.
fn on_map(map: &Value, facts: &mut Facts) {
    let text = |key: &str| match map.get(key) {
        Some(Value::String(s)) => s.trim().to_owned(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    };
    let mut read = Facts::default();
    read.address(&text("address"), None);
    let name = text("street_name");
    let number = text("street_number");
    // The order of name and number is the one of the whole address.
    let street = match text("address").contains(&format!("{name} {number}")) {
        _ if name.is_empty() => read.street,
        true => format!("{name} {number}"),
        false => format!("{number} {name}"),
    };
    let first = |a: String, b: String| if a.is_empty() { b } else { a };
    let whole = first(street.trim().to_owned(), text("address"));
    facts.street = first(std::mem::take(&mut facts.street), whole);
    facts.town = first(
        std::mem::take(&mut facts.town),
        first(text("city"), read.town),
    );
    facts.postcode = first(
        std::mem::take(&mut facts.postcode),
        first(text("post_code"), read.postcode),
    );
    facts.region = first(
        std::mem::take(&mut facts.region),
        first(text("state"), read.region),
    );
    facts.country = first(
        std::mem::take(&mut facts.country),
        first(text("country"), read.country),
    );
    facts.lat = facts.lat.or_else(|| text("lat").parse().ok());
    facts.lng = facts.lng.or_else(|| text("lng").parse().ok());
}

/// Hours as rows of a day and two times, or as a text.
fn hours_of(value: &FieldValue) -> Vec<Hours> {
    let mut out: Vec<Hours> = Vec::new();
    match value {
        FieldValue::Rows(rows) => {
            for row in rows.iter().take(28) {
                let words: Vec<&str> = row
                    .values()
                    .filter_map(|v| match v {
                        FieldValue::Text(text) => Some(text.as_str()),
                        _ => None,
                    })
                    .collect();
                let line = |key: &str| match row.get(key) {
                    Some(FieldValue::Text(text)) => text.as_str(),
                    _ => "",
                };
                let day = words.iter().find_map(|w| day_named(w));
                let found = |keys: &[&str]| {
                    let own = keys.iter().map(|k| line(k)).find(|t| !t.is_empty());
                    own.and_then(|t| times(t).into_iter().next())
                };
                let opens = found(&["opens", "open", "from", "start", "opening", "opening_time"]);
                let closes = found(&[
                    "closes",
                    "close",
                    "to",
                    "until",
                    "end",
                    "closing",
                    "closing_time",
                ]);
                match (day, opens, closes) {
                    (Some(day), Some(opens), Some(closes)) => {
                        out.push(Hours { day, opens, closes })
                    }
                    _ => out.extend(hours(std::iter::once(words.join(" ").as_str()))),
                }
            }
        }
        FieldValue::Text(text) => out = hours(text.lines()),
        FieldValue::RichText(html) => {
            let mut lines = Vec::new();
            lines_of(html, false, &mut lines);
            out = hours(lines.iter().map(|l| l.text.as_str()));
        }
        // WP Store Locator: `{"monday": ["9:00 AM,5:00 PM"], …}`
        FieldValue::Json(Value::Object(days)) => {
            for (day, times) in days {
                let list = times.as_array().map_or(&[][..], Vec::as_slice);
                for one in list.iter().filter_map(Value::as_str) {
                    out.extend(hours(std::iter::once(format!("{day} {one}").as_str())));
                }
            }
        }
        _ => {}
    }
    out.sort_by(|a, b| (a.day, &a.opens).cmp(&(b.day, &b.opens)));
    out.dedup();
    out.truncate(28);
    out
}

fn people_of(value: &FieldValue) -> Option<FieldValue> {
    let FieldValue::Rows(rows) = value else {
        return None;
    };
    let person = |row: &BTreeMap<String, FieldValue>| {
        let find = |keys: &[&str]| keys.iter().find_map(|k| row.get(*k)).cloned();
        let name = find(&["name", "full_name", "title", "person"])?;
        let mut out = BTreeMap::from([("name".to_owned(), name)]);
        if let Some(job) = find(&["job", "role", "position", "job_title", "function"]) {
            out.insert("job".into(), job);
        }
        let photo = row.values().find(|v| matches!(v, FieldValue::Media(_)));
        if let Some(photo) = photo {
            out.insert("photo".into(), photo.clone());
        }
        Some(out)
    };
    let list: Vec<_> = rows.iter().take(50).filter_map(person).collect();
    (!list.is_empty()).then_some(FieldValue::Rows(list))
}

/// Pages next to each other that are each about one place.
fn siblings(bundle: &mut ImportBundle) {
    let mut by_parent: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, page) in bundle.pages.iter().enumerate() {
        if let Some((parent, _)) = page.path.rsplit_once('/') {
            by_parent.entry(parent).or_default().push(i);
        }
    }
    let facts = |i: &usize| {
        let mut facts = Facts::default();
        facts.read(&lines_of_page(&bundle.pages[*i]));
        facts
    };
    let found = by_parent.into_iter().find_map(|(parent, pages)| {
        let last = parent.rsplit('/').next().unwrap_or(parent);
        let wanted = if is_about_places(last) { 2 } else { 4 };
        if pages.len() < wanted {
            return None;
        }
        let all: Vec<Facts> = pages.iter().map(facts).collect();
        let streets: BTreeSet<&str> = all
            .iter()
            .map(|f| f.street.as_str())
            .filter(|s| !s.is_empty())
            .collect();
        // Every page of a small shop may have its address at the end.
        (streets.len() >= wanted && streets.len() * 5 >= pages.len() * 4)
            .then(|| (parent.to_owned(), pages, all))
    });
    let Some((_, pages, all)) = found else {
        return;
    };
    let mut places = Vec::new();
    let mut taken = Taken::default();
    let mut moved: BTreeMap<String, String> = BTreeMap::new();
    for (i, facts) in pages.iter().zip(all) {
        let page = &bundle.pages[*i];
        let last = page.path.rsplit('/').next().unwrap_or(&page.path);
        let slug = taken.unique(last);
        moved.insert(page.path.clone(), slug.clone());
        places.push(Place {
            slug,
            facts,
            base: None,
            ..of_page(page)
        });
    }
    let gone: BTreeSet<usize> = pages.into_iter().collect();
    let mut at = 0;
    bundle.pages.retain(|_| {
        at += 1;
        !gone.contains(&(at - 1))
    });
    let design::Made {
        mut places,
        fields,
        template,
        decisions,
    } = design::merge(places, &design::Around::default());
    bundle.decisions = decisions;
    bundle.places = Some(Places {
        parts: parts_of(&mut places),
        ..Places::default()
    });
    bundle
        .collections
        .push(collection(places, fields, Some(template)));
    retarget(bundle, &|target| match target {
        Target::Page(path) => moved.get(path).map(|slug| Target::Item {
            collection: LOCATIONS.into(),
            slug: slug.clone(),
        }),
        _ => None,
    });
}

/// The entry of a place from the page about it.
fn of_page(page: &BundlePage) -> Place {
    Place {
        id: page.id.clone(),
        name: page.title.clone(),
        status: page.status,
        dates: page.dates,
        seo: page.seo.clone(),
        image: page.image.clone(),
        old_address: page.old_address.clone(),
        home: Some(page.clone()),
        ..Place::default()
    }
}

fn lines_of_page(page: &BundlePage) -> Vec<Line> {
    match &page.layout {
        Some(layout) => lines_in(layout),
        None => {
            let mut out = Vec::new();
            lines_of(&page.body, false, &mut out);
            out
        }
    }
}

/// `Brightside Dental` out of the names of many places, and what is left.
fn common_words(names: &[&str]) -> Vec<String> {
    let words =
        |name: &str| -> Vec<String> { name.split_whitespace().map(str::to_owned).collect() };
    let Some((first, rest)) = names.split_first() else {
        return Vec::new();
    };
    let mut out = words(first);
    for name in rest {
        let own = words(name);
        out.retain(|w| own.contains(w));
    }
    out
}

/// A name for a field that holds one sentence of the design.
fn field_name(pattern: &str) -> String {
    let mut out = pattern.to_owned();
    for key in mask::VALUES {
        out = out.replace(&format!("{{{key}}}"), "…");
    }
    let plain = super::markup::plain(&out);
    let short: String = plain.chars().take(48).collect();
    match short.trim() {
        "" | "…" => label("text"),
        short => short.to_owned(),
    }
}
