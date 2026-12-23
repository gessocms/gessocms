//! The site an import goes to, as the planner and the writer look at it.

use crate::import::migrate::{FieldKind, ImportBundle, SiteCollection, SiteField, SiteSnapshot};
use gesso_core::content::{Collection, FieldType};
use gesso_db::imports::{self, Member};
use gesso_db::{collections, DbError};
use sqlx::SqliteConnection;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Ids by the slug of a collection and the slug of an item.
pub(super) type Ids = HashMap<(String, String), String>;

pub(super) struct Current {
    pub snapshot: SiteSnapshot,
    pub collections: Vec<Collection>,
    pub items: Ids,
}

pub(super) async fn load(conn: &mut SqliteConnection, site: &str) -> Result<Current, DbError> {
    let collections = collections::list_in(conn, site).await?;
    let mut fields: HashMap<String, Vec<SiteField>> = HashMap::new();
    for f in collections::list_site_fields_in(conn, site).await? {
        fields.entry(f.collection_id).or_default().push(SiteField {
            key: f.key,
            name: f.name,
            kind: kind_of(f.field_type),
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
    let snapshot = SiteSnapshot {
        pages: taken.pages.into_iter().collect(),
        redirects: taken.sources.into_iter().collect(),
        collections: collections
            .iter()
            .map(|c| SiteCollection {
                key: c.slug.clone(),
                name: c.name.clone(),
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
    })
}

pub(super) fn kind_of(ty: FieldType) -> Option<FieldKind> {
    Some(match ty {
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
        FieldType::Repeater => return None,
    })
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
