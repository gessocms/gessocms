//! The site an import goes to, as the planner and the writer look at it.

use super::run::host_of;
use crate::import::migrate::{
    FieldKind, ImportBundle, KnownEntry, Replaces, SiteCollection, SiteField, SiteSnapshot,
};
use gesso_core::content::{Collection, FieldType};
use gesso_db::imports::{self, Member};
use gesso_db::{collections, locations, pages, DbError};
use sqlx::SqliteConnection;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Ids by the slug of a collection and the slug of an item.
pub(super) type Ids = HashMap<(String, String), String>;

pub(super) struct Current {
    pub snapshot: SiteSnapshot,
    pub collections: Vec<Collection>,
    pub items: Ids,
    /// Whether its pages stand alone, without a menu, header and footer.
    pub has_no_frame: bool,
    /// Whether the add-on for locations is on.
    pub has_locations: bool,
    /// What earlier imports brought in, by collection and slug in the export.
    known: Ids,
}

impl Current {
    pub(super) fn known_id(&self, collection: &str, source: &str) -> Option<String> {
        let at = (collection.to_owned(), source.to_owned());
        self.known.get(&at).cloned()
    }
}

/// Look at a site for an import of `bundle`.
pub(super) async fn load(
    conn: &mut SqliteConnection,
    site: &str,
    bundle: &ImportBundle,
) -> Result<Current, DbError> {
    let collections = collections::list_in(conn, site).await?;
    let mut fields: HashMap<String, Vec<SiteField>> = HashMap::new();
    for f in collections::list_site_fields_in(conn, site).await? {
        fields.entry(f.collection_id).or_default().push(SiteField {
            key: f.key,
            name: f.name,
            kind: Some(kind_of(f.field_type)),
            target: f.options.collection,
            required: f.required,
        });
    }
    let taken = imports::taken_in(conn, site).await?;
    let mut slugs: HashMap<&str, BTreeSet<String>> = HashMap::new();
    let by_id: HashMap<&str, &str> = collections
        .iter()
        .map(|c| (c.id.as_str(), c.slug.as_str()))
        .collect();
    let mut items = Ids::new();
    for (collection, id, slug) in taken.items {
        let Some((of, name)) = by_id.get_key_value(collection.as_str()) else {
            continue;
        };
        slugs.entry(of).or_default().insert(slug.clone());
        items.insert(((*name).to_owned(), slug), id);
    }
    let mut known = Ids::new();
    let mut entries: BTreeMap<String, BTreeMap<String, KnownEntry>> = BTreeMap::new();
    for one in same_site(imports::known_in(conn, site).await?, bundle) {
        let entry = KnownEntry {
            slug: one.slug,
            now_in: one.now_in,
            at: one.at,
        };
        known.insert((one.collection.clone(), one.source.clone()), one.id);
        let of = entries.entry(one.collection).or_default();
        of.insert(one.source, entry);
    }
    let look = crate::appearance::load_in(conn, site).await?;
    let has_no_frame = look.has_no_frame();
    let front = pages::front_in(conn, site).await?;
    let places = locations::site_in(conn, site).await?;
    let places = places.and_then(|(id, _)| Some(by_id.get(id.as_str())?.to_string()));
    let snapshot = SiteSnapshot {
        locations: places,
        replaces: Some(Replaces {
            menu: look.links,
            front: front.map(|(id, _)| id),
        }),
        at: gesso_db::now_ms(),
        zone: gesso_db::sites::zone_in(conn, site).await?,
        yielding: taken.yielding.into_iter().collect(),
        known: entries,
        pages: taken.pages.into_iter().collect(),
        redirects: taken.sources.into_iter().collect(),
        collections: collections
            .iter()
            .map(|c| SiteCollection {
                key: c.slug.clone(),
                name: c.name.clone(),
                has_feed: c.feed_route().is_some(),
                route: c.route.clone(),
                fields: fields.remove(&c.id).unwrap_or_default(),
                slugs: slugs.remove(c.id.as_str()).unwrap_or_default(),
            })
            .collect(),
    };
    Ok(Current {
        snapshot,
        collections,
        items,
        has_no_frame,
        has_locations: locations::on_in(conn, site).await?,
        known,
    })
}

/// Of what earlier imports brought in, everything `bundle` has too. An address
/// says that two exports are from the same site. Where one of them does not
/// know it, the title has to be the same.
fn same_site(known: Vec<imports::Known>, bundle: &ImportBundle) -> Vec<imports::Known> {
    let mut titles: HashMap<(&str, &str), &str> = HashMap::new();
    for c in &bundle.collections {
        for i in &c.items {
            titles.insert((&c.key, &i.slug), &i.title);
        }
    }
    for p in &bundle.pages {
        titles.insert(("", &p.path), &p.title);
    }
    let host = |url: Option<&str>| {
        let host = host_of(url?);
        let bare = host.strip_prefix("www.").unwrap_or(&host);
        (!bare.is_empty()).then(|| bare.to_owned())
    };
    let ours = host(bundle.site.url.as_deref());
    let is_same = |one: &imports::Known| {
        let Some(title) = titles.get(&(one.collection.as_str(), one.source.as_str())) else {
            return false;
        };
        match (&ours, host(one.site_url.as_deref())) {
            (Some(ours), Some(theirs)) => *ours == theirs,
            _ => title.trim() == one.title.trim(),
        }
    };
    known.into_iter().filter(is_same).collect()
}

pub(super) fn kind_of(ty: FieldType) -> FieldKind {
    match ty {
        FieldType::Text => FieldKind::Text,
        FieldType::LongText => FieldKind::LongText,
        FieldType::RichText => FieldKind::RichText,
        FieldType::Number => FieldKind::Number,
        FieldType::Date => FieldKind::Date,
        FieldType::DateTime => FieldKind::DateTime,
        FieldType::Bool => FieldKind::Bool,
        FieldType::Select => FieldKind::Select,
        FieldType::Image => FieldKind::Image,
        FieldType::Gallery => FieldKind::Gallery,
        FieldType::File => FieldKind::File,
        FieldType::Url => FieldKind::Url,
        FieldType::Email => FieldKind::Email,
        FieldType::Color => FieldKind::Color,
        FieldType::Reference => FieldKind::Ref,
        FieldType::MultiRef => FieldKind::MultiRef,
        FieldType::Json => FieldKind::Json,
        FieldType::Repeater => FieldKind::Repeater,
    }
}

pub(super) fn type_of(kind: FieldKind) -> FieldType {
    match kind {
        FieldKind::Text => FieldType::Text,
        FieldKind::LongText => FieldType::LongText,
        FieldKind::RichText => FieldType::RichText,
        FieldKind::Number => FieldType::Number,
        FieldKind::Date => FieldType::Date,
        FieldKind::DateTime => FieldType::DateTime,
        FieldKind::Bool => FieldType::Bool,
        FieldKind::Select => FieldType::Select,
        FieldKind::Image => FieldType::Image,
        FieldKind::Gallery => FieldType::Gallery,
        FieldKind::File => FieldType::File,
        FieldKind::Url => FieldType::Url,
        FieldKind::Email => FieldType::Email,
        FieldKind::Color => FieldType::Color,
        FieldKind::Ref => FieldType::Reference,
        FieldKind::MultiRef => FieldType::MultiRef,
        FieldKind::Repeater => FieldType::Repeater,
        FieldKind::Json => FieldType::Json,
    }
}

/// Writers of the old site who have an account here with the same address.
pub(super) fn same_people(bundle: &ImportBundle, members: &[Member]) -> BTreeMap<String, String> {
    let member = |email: &str| {
        let same = |m: &&Member| {
            m.email
                .as_deref()
                .is_some_and(|e| e.trim().eq_ignore_ascii_case(email.trim()))
        };
        members.iter().find(same).map(|m| m.id.clone())
    };
    bundle
        .authors
        .iter()
        .filter_map(|a| {
            let email = a.email.as_deref().filter(|e| !e.trim().is_empty())?;
            Some((a.slug.clone(), member(email)?))
        })
        .collect()
}
