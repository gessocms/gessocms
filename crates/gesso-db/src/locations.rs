//! Locations of a site: which entries they are, what each of them offers, what
//! head office changes for many of them, and what they ask for. Nobody has a
//! row in these tables without the extension.
//!
//! Which locations something is for is decided by [`gesso_core::places`]. The
//! entries themselves are written like any others.

use crate::{brand, now_ms, DbError};
use gesso_core::content::{new_id, Item};
use gesso_core::local::{is_blank, Act, Parts, PARTS};
use gesso_core::places::{Spot, Where, GROUP_FIELDS};
use gesso_core::reach::Reach;
use gesso_core::zone::Zone;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sqlx::SqliteConnection;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Id of the extension that turns all of it on.
pub const EXTENSION: &str = "locations";
/// Changes one site can have at a time, without those that were taken back.
const MAX_CHANGES: i64 = 500;

/// What head office leaves to the locations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Rules {
    /// Somebody in head office says yes before a location starts or stops
    /// offering something.
    pub ask: bool,
    /// Locations may add entries to the lists of services.
    pub own_services: bool,
    /// They may have pages of their own.
    pub own_pages: bool,
    /// They may set a price of their own and add a sentence.
    pub own_prices: bool,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            ask: true,
            own_services: false,
            own_pages: true,
            own_prices: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ListKind {
    Services,
    Offers,
    Pages,
}

impl ListKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Services => "services",
            Self::Offers => "offers",
            Self::Pages => "pages",
        }
    }

    fn parse(raw: &str) -> Self {
        match raw {
            "services" => Self::Services,
            "pages" => Self::Pages,
            _ => Self::Offers,
        }
    }
}

/// A content type that locations offer from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct List {
    pub collection: String,
    pub kind: ListKind,
    /// Each location that offers an entry has a page about it.
    pub own_pages: bool,
}

/// Which locations an entry is for.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct For {
    /// The location it belongs to.
    pub owner: Option<String>,
    pub at: Where,
}

/// What a location says about an entry.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, sqlx::FromRow)]
pub struct Offer {
    pub offered: Option<bool>,
    pub from_day: Option<String>,
    /// What counts until `from_day`. `None` is what the entry says.
    #[serde(rename = "before", skip_serializing_if = "Option::is_none")]
    pub offered_before: Option<bool>,
    pub price: Option<String>,
    pub note: Option<String>,
}

impl Offer {
    /// What the location says on `today`, its own date.
    fn said(&self, today: &str) -> Option<bool> {
        match self.waits(today) {
            true => self.offered_before,
            false => self.offered,
        }
    }

    fn waits(&self, today: &str) -> bool {
        self.from_day.as_deref().is_some_and(|day| day > today)
    }

    /// Offer it, or not, from a day on. Until then everything stays as it is.
    /// Without a day it is at once.
    pub fn switch(&mut self, offered: Option<bool>, from_day: Option<&str>, today: &str) {
        let before = self.said(today);
        self.offered = offered;
        self.from_day = from_day.filter(|_| offered.is_some()).map(str::to_owned);
        self.offered_before = before.filter(|_| self.waits(today));
    }

    fn is_empty(&self) -> bool {
        self.offered.is_none() && self.price.is_none() && self.note.is_none()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Change {
    pub id: String,
    pub title: String,
    pub act: Act,
    pub at: Where,
    pub few: Option<BTreeSet<String>>,
    pub starts: Option<String>,
    pub ends: Option<String>,
    pub created_by: Option<String>,
    pub created_at: i64,
    pub back_at: Option<i64>,
}

/// A layout that a few locations try.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Trial {
    pub collection_id: String,
    pub page_id: String,
    pub title: String,
    pub tree_json: String,
    pub seo_json: String,
    few: String,
    pub created_at: i64,
}

impl Trial {
    #[must_use]
    pub fn few(&self) -> BTreeSet<String> {
        serde_json::from_str(&self.few).unwrap_or_default()
    }
}

/// Everything there is about the locations of a site, besides their entries.
#[derive(Debug, Clone, Default)]
pub struct Setup {
    pub collection: String,
    pub rules: Rules,
    pub lists: Vec<List>,
    /// By entry. Without one, it is for all locations.
    pub fors: HashMap<String, For>,
    /// By location and entry.
    pub offers: HashMap<String, BTreeMap<String, Offer>>,
    /// Those that were not taken back, the oldest first.
    pub changes: Vec<Change>,
    pub trial: Option<Trial>,
    /// Addresses that lead to a location now, and which one.
    pub gone: Vec<(String, String)>,
}

impl Setup {
    /// What was said about entries before head office of a brand kept them as
    /// they are counts for nothing.
    fn stay_with(&mut self, fixed: &HashMap<String, Vec<String>>) {
        self.fors.retain(|entry, _| !fixed.contains_key(entry));
        for offers in self.offers.values_mut() {
            for (entry, offer) in offers {
                if fixed.contains_key(entry) {
                    offer.offered = None;
                    offer.from_day = None;
                    offer.offered_before = None;
                }
                if holds(fixed, entry, "price") {
                    offer.price = None;
                }
                if holds(fixed, entry, "summary") {
                    offer.note = None;
                }
            }
        }
    }

    #[must_use]
    pub fn list(&self, collection: &str) -> Option<&List> {
        self.lists.iter().find(|list| list.collection == collection)
    }

    #[must_use]
    pub fn offer(&self, location: &str, item: &str) -> Option<&Offer> {
        self.offers.get(location)?.get(item)
    }

    /// Whether a location offers an entry on `today`, its own date.
    #[must_use]
    pub fn offers(&self, spot: &Spot, item: &str, today: &str) -> bool {
        let rule = self.fors.get(item);
        if let Some(owner) = rule.and_then(|rule| rule.owner.as_ref()) {
            return *owner == spot.id;
        }
        let own = self.offer(&spot.id, item);
        let own = own.and_then(|own| own.said(today));
        own.unwrap_or_else(|| rule.is_none_or(|rule| rule.at.has(spot)))
    }
}

fn json<T: serde::de::DeserializeOwned>(raw: &str) -> Result<T, DbError> {
    Ok(serde_json::from_str(raw)?)
}

/// Whether the extension is on, and which content type has the locations.
pub async fn on_in(conn: &mut SqliteConnection, site: &str) -> Result<bool, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM site_extensions
                        WHERE site_id = ? AND extension_id = 'locations' AND enabled = 1)",
    )
    .bind(site)
    .fetch_one(conn)
    .await?)
}

/// The content type of the locations and the rules, whether or not the
/// extension is on.
pub async fn site_in(
    conn: &mut SqliteConnection,
    site: &str,
) -> Result<Option<(String, Rules)>, DbError> {
    let row: Option<(String, String)> =
        sqlx::query_as("SELECT collection_id, rules FROM location_sites WHERE site_id = ?")
            .bind(site)
            .fetch_optional(conn)
            .await?;
    row.map(|(collection, rules)| Ok((collection, json(&rules)?)))
        .transpose()
}

/// Refuse what somebody who works for single locations cannot write into one:
/// the groups it is in, because they decide what it offers, and pages of its
/// own on a site that has none.
pub(crate) async fn check_own_in(
    conn: &mut SqliteConnection,
    stored: &Item,
    next: &Item,
    user: &str,
) -> Result<(), DbError> {
    let blank = |item: &Item, key: &str| is_blank(item.data.get(key));
    let differs = |key: &&&str| {
        let same = stored.data.get(**key) == next.data.get(**key);
        !same && !(blank(stored, key) && blank(next, key))
    };
    let moves = GROUP_FIELDS.iter().find(differs);
    let pages = |item: &Item| Parts::of(&item.data).pages.len();
    let grows = pages(next) > pages(stored);
    if moves.is_none() && !grows {
        return Ok(());
    }
    let rules: Option<String> =
        sqlx::query_scalar("SELECT rules FROM location_sites WHERE collection_id = ?")
            .bind(&stored.collection_id)
            .fetch_optional(&mut *conn)
            .await?;
    let Some(rules) = rules else {
        return Ok(());
    };
    let rights = crate::own_roles::rights_in(conn, user).await?;
    if rights.is_none_or(|rights| rights.reach() == Reach::Everywhere) {
        return Ok(());
    }
    if let Some(field) = moves {
        let message = match *field {
            "region" => "Head office decides about the state or region, because it is a group too.",
            _ => "Head office decides which groups a location is in.",
        };
        return Err(DbError::Refused {
            field,
            message: message.into(),
        });
    }
    match json::<Rules>(&rules)?.own_pages {
        true => Ok(()),
        false => Err(DbError::Refused {
            field: "parts",
            message: "Locations of this site have no pages of their own.".into(),
        }),
    }
}

/// Everything, or `None` for a site without locations.
pub async fn setup_in(conn: &mut SqliteConnection, site: &str) -> Result<Option<Setup>, DbError> {
    let Some((collection, rules)) = site_in(conn, site).await? else {
        return Ok(None);
    };
    let trial = sqlx::query_as(
        "SELECT collection_id, page_id, title, tree_json, seo_json, few, created_at
         FROM location_trials WHERE collection_id = ?",
    )
    .bind(&collection)
    .fetch_optional(&mut *conn)
    .await?;
    let gone = sqlx::query_as(
        "SELECT path, location_id FROM location_gone WHERE site_id = ? ORDER BY path",
    )
    .bind(site)
    .fetch_all(&mut *conn)
    .await?;
    let mut setup = Setup {
        lists: lists_in(conn, site).await?,
        fors: fors_in(conn, site).await?,
        offers: offers_in(conn, &collection).await?,
        changes: changes_in(conn, site, false).await?,
        trial,
        gone,
        collection,
        rules,
    };
    let fixed = brand::home::fixed_entries_in(conn, site).await?;
    if !fixed.is_empty() {
        setup.stay_with(&fixed);
        let places = places_of(conn, &setup.collection).await?;
        setup.changes.retain(|change| match &change.act {
            Act::Field { field, .. } => !places.iter().any(|id| holds(&fixed, id, field)),
            Act::Price { entry, .. } => !holds(&fixed, entry, "price"),
            _ => true,
        });
    }
    Ok(Some(setup))
}

/// The names in braces that stand for what a location of this website says, in
/// the layouts of the content type `of` when it is given.
pub async fn names_of_in(
    conn: &mut SqliteConnection,
    site: &str,
    of: Option<&str>,
) -> Result<BTreeSet<String>, DbError> {
    let places = site_in(conn, site).await?;
    let places = places.filter(|(id, _)| of.is_none_or(|of| of == id));
    let Some((places, _)) = places else {
        return Ok(BTreeSet::new());
    };
    let fields = crate::collections::list_fields_on(conn, &places).await?;
    let names = fields.into_iter().map(|field| field.key);
    Ok(names.chain(["name".to_owned()]).collect())
}

async fn places_of(conn: &mut SqliteConnection, of: &str) -> Result<Vec<String>, DbError> {
    Ok(
        sqlx::query_scalar("SELECT id FROM items WHERE collection_id = ? AND deleted_at IS NULL")
            .bind(of)
            .fetch_all(conn)
            .await?,
    )
}

/// Whether head office of a brand keeps this field of an entry as it is.
fn holds(fixed: &HashMap<String, Vec<String>>, entry: &str, field: &str) -> bool {
    fixed
        .get(entry)
        .is_some_and(|fields| fields.iter().any(|key| key == field))
}

/// Refuse to say something else about an entry that head office of the brand
/// keeps as it is. What the entry itself holds is kept by the database.
async fn check_offer_in(
    conn: &mut SqliteConnection,
    item: &str,
    offer: &Offer,
) -> Result<(), DbError> {
    if !brand::home::is_fixed_in(conn, item).await? {
        return Ok(());
    }
    let fixed = brand::home::fixed_fields_in(conn, item).await?;
    let holds = |field: &str| fixed.iter().flatten().any(|key| key == field);
    let switches = offer.offered.is_some() || offer.from_day.is_some();
    let says =
        (offer.price.is_some() && holds("price")) || (offer.note.is_some() && holds("summary"));
    match switches || says {
        true => Err(DbError::Brand(brand::Lock::Fixed)),
        false => Ok(()),
    }
}

/// Say that the entries of this content type are the locations.
pub async fn set_site_in(
    conn: &mut SqliteConnection,
    site: &str,
    collection: &str,
    rules: &Rules,
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO location_sites (site_id, collection_id, rules, created_at) VALUES (?, ?, ?, ?)
         ON CONFLICT (site_id) DO UPDATE SET collection_id = excluded.collection_id,
             rules = excluded.rules",
    )
    .bind(site)
    .bind(collection)
    .bind(serde_json::to_string(rules)?)
    .bind(now_ms())
    .execute(&mut *conn)
    .await?;
    keep_names_in(conn, site).await
}

/// A name in braces can mean only one thing on a website: what a location here
/// says, unless the websites of a network have a value of that name.
pub async fn keep_names_in(conn: &mut SqliteConnection, site: &str) -> Result<(), DbError> {
    let names = names_of_in(conn, site, None).await?;
    brand::office::drop_keys_in(conn, site, &names).await
}

/// How many locations a site has, in the trash too.
pub async fn entries_of_site_in(conn: &mut SqliteConnection, site: &str) -> Result<i64, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM items i
         JOIN location_sites s ON s.collection_id = i.collection_id WHERE s.site_id = ?",
    )
    .bind(site)
    .fetch_one(conn)
    .await?)
}

/// Nothing is said about the locations of a site any more.
pub async fn forget_in(conn: &mut SqliteConnection, site: &str) -> Result<(), DbError> {
    for table in [
        "DELETE FROM location_changes WHERE site_id = ?",
        "DELETE FROM location_requests WHERE site_id = ?",
        "DELETE FROM location_gone WHERE site_id = ?",
        "DELETE FROM location_lists WHERE site_id = ?",
        "DELETE FROM location_sites WHERE site_id = ?",
    ] {
        sqlx::query(table).bind(site).execute(&mut *conn).await?;
    }
    Ok(())
}

pub async fn lists_in(conn: &mut SqliteConnection, site: &str) -> Result<Vec<List>, DbError> {
    let rows: Vec<(String, String, bool)> = sqlx::query_as(
        "SELECT l.collection_id, l.kind, l.own_pages FROM location_lists l
         JOIN collections c ON c.id = l.collection_id
         WHERE l.site_id = ? ORDER BY l.kind DESC, c.position, c.name, c.id",
    )
    .bind(site)
    .fetch_all(conn)
    .await?;
    let list = |(collection, kind, own_pages): (String, String, bool)| List {
        collection,
        kind: ListKind::parse(&kind),
        own_pages,
    };
    Ok(rows.into_iter().map(list).collect())
}

/// Locations offer from this content type. `None` ends that.
pub async fn set_list_in(
    conn: &mut SqliteConnection,
    site: &str,
    collection: &str,
    list: Option<(ListKind, bool)>,
) -> Result<(), DbError> {
    match list {
        Some((kind, own_pages)) => {
            sqlx::query(
                "INSERT INTO location_lists (collection_id, site_id, kind, own_pages)
                 VALUES (?, ?, ?, ?) ON CONFLICT (collection_id) DO UPDATE SET
                     kind = excluded.kind, own_pages = excluded.own_pages",
            )
            .bind(collection)
            .bind(site)
            .bind(kind.as_str())
            .bind(own_pages)
            .execute(conn)
            .await?;
        }
        None => {
            sqlx::query("DELETE FROM location_lists WHERE collection_id = ? AND site_id = ?")
                .bind(collection)
                .bind(site)
                .execute(conn)
                .await?;
        }
    }
    Ok(())
}

/// An entry of a content type with what somebody wrote last.
#[derive(Debug, Clone)]
pub struct Entry {
    pub id: String,
    pub slug: String,
    pub data: Map<String, Value>,
    pub live: bool,
    /// Whether what is online is older.
    pub edited: bool,
    pub updated_at: i64,
}

/// The entries in the main language that are not in the trash, by address.
pub async fn entries_in(
    conn: &mut SqliteConnection,
    collection: &str,
) -> Result<Vec<Entry>, DbError> {
    first_in(conn, collection, -1).await
}

/// The first few of them.
pub async fn first_in(
    conn: &mut SqliteConnection,
    collection: &str,
    most: i64,
) -> Result<Vec<Entry>, DbError> {
    let rows: Vec<(String, String, String, bool, bool, i64)> = sqlx::query_as(
        "SELECT i.id, i.slug, i.data_json, i.published_at IS NOT NULL,
                i.published_at IS NOT NULL AND (i.data_json <> i.published_data_json
                    OR i.slug <> i.published_slug OR i.seo_json <> i.published_seo_json),
                i.updated_at
         FROM items i WHERE i.collection_id = ? AND i.deleted_at IS NULL AND instr(i.slug, '/') = 0
         ORDER BY i.slug LIMIT ?",
    )
    .bind(collection)
    .bind(most)
    .fetch_all(conn)
    .await?;
    let read = |(id, slug, data, live, edited, updated_at): (_, _, String, _, _, _)| {
        Ok(Entry {
            id,
            slug,
            data: json(&data)?,
            live,
            edited,
            updated_at,
        })
    };
    rows.into_iter().map(read).collect()
}

/// Names of these people, by their ids.
pub async fn names_in(
    conn: &mut SqliteConnection,
    ids: &BTreeSet<&str>,
) -> Result<HashMap<String, String>, DbError> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT id, coalesce(display_name, name) FROM users
         WHERE id IN (SELECT value FROM json_each(?))",
    )
    .bind(serde_json::to_string(ids)?)
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().collect())
}

/// Whether something for locations begins or ends at a time.
pub async fn waits(pool: &sqlx::SqlitePool) -> Result<bool, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM location_changes
             WHERE back_at IS NULL AND (starts IS NOT NULL OR ends IS NOT NULL))
         OR EXISTS (SELECT 1 FROM location_offers WHERE from_day IS NOT NULL)",
    )
    .fetch_one(pool)
    .await?)
}

/// How many questions of locations wait for an answer.
pub async fn waiting_in(conn: &mut SqliteConnection, site: &str) -> Result<i64, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM location_requests WHERE site_id = ? AND status = 'open'",
    )
    .bind(site)
    .fetch_one(conn)
    .await?)
}

/// Id of an entry in the main language: that of its original, or its own.
pub async fn main_id_in(conn: &mut SqliteConnection, id: &str) -> Result<String, DbError> {
    let main: Option<String> = sqlx::query_scalar(
        "SELECT i.id FROM translations t JOIN translations o ON o.group_id = t.group_id
         JOIN items i ON i.id = o.target_id AND instr(i.slug, '/') = 0 WHERE t.target_id = ?",
    )
    .bind(id)
    .fetch_optional(conn)
    .await?;
    Ok(main.unwrap_or_else(|| id.to_owned()))
}

/// The date at a location now, `2027-01-31`.
pub async fn today_in(
    conn: &mut SqliteConnection,
    site: &str,
    location: &str,
) -> Result<String, DbError> {
    let mut today = clock_in(conn, site, location).await?;
    today.truncate(10);
    Ok(today)
}

/// What a clock shows at a location now, `2027-01-31T09:30:00`.
pub async fn clock_in(
    conn: &mut SqliteConnection,
    site: &str,
    location: &str,
) -> Result<String, DbError> {
    let named: Option<Option<String>> =
        sqlx::query_scalar("SELECT json_extract(data_json, '$.zone') FROM items WHERE id = ?")
            .bind(location)
            .fetch_optional(&mut *conn)
            .await?;
    let named = named.flatten().unwrap_or_default();
    let own = Zone::named(named.trim()).filter(|_| !named.trim().is_empty());
    let zone = match own {
        Some(own) => own,
        None => crate::sites::zone_in(conn, site).await?,
    };
    Ok(zone.local_ms(now_ms()))
}

// ---------------------------------------------------------------- who an entry is for

/// What belongs to a location alone and is not in the trash.
pub async fn owned_in(conn: &mut SqliteConnection, location: &str) -> Result<Vec<String>, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT w.item_id FROM location_where w JOIN items i ON i.id = w.item_id
         WHERE w.owner = ? AND i.deleted_at IS NULL ORDER BY i.id",
    )
    .bind(location)
    .fetch_all(conn)
    .await?)
}

/// Nothing of a location is online without it. Its news and offers go to the
/// trash before it is gone for good.
pub(crate) async fn close_in(conn: &mut SqliteConnection, location: &str) -> Result<(), DbError> {
    for id in owned_in(conn, location).await? {
        crate::items::trash_in(conn, &id).await?;
    }
    Ok(())
}

pub async fn fors_in(
    conn: &mut SqliteConnection,
    site: &str,
) -> Result<HashMap<String, For>, DbError> {
    let rows: Vec<(String, Option<String>, String)> = sqlx::query_as(
        "SELECT w.item_id, w.owner, w.at FROM location_where w
         JOIN items i ON i.id = w.item_id JOIN collections c ON c.id = i.collection_id
         WHERE c.site_id = ?",
    )
    .bind(site)
    .fetch_all(conn)
    .await?;
    rows.into_iter()
        .map(|(item, owner, at)| {
            let at = json(&at)?;
            Ok((item, For { owner, at }))
        })
        .collect()
}

pub async fn for_in(conn: &mut SqliteConnection, item: &str) -> Result<For, DbError> {
    let row: Option<(Option<String>, String)> =
        sqlx::query_as("SELECT owner, at FROM location_where WHERE item_id = ?")
            .bind(item)
            .fetch_optional(conn)
            .await?;
    match row {
        Some((owner, at)) => Ok(For {
            owner,
            at: json(&at)?,
        }),
        None => Ok(For::default()),
    }
}

/// Which locations offer an entry. An entry of all locations needs no row.
pub async fn set_for_in(conn: &mut SqliteConnection, item: &str, all: &For) -> Result<(), DbError> {
    if *all != For::default() && brand::home::is_fixed_in(conn, item).await? {
        return Err(DbError::Brand(brand::Lock::Fixed));
    }
    if *all == For::default() {
        sqlx::query("DELETE FROM location_where WHERE item_id = ?")
            .bind(item)
            .execute(conn)
            .await?;
        return Ok(());
    }
    if !all.at.is_said() && !all.at.is_nobody() {
        return Err(DbError::Refused {
            field: "where",
            message: "Choose at least one location or group.".to_owned(),
        });
    }
    sqlx::query(
        "INSERT INTO location_where (item_id, owner, at) VALUES (?, ?, ?)
         ON CONFLICT (item_id) DO UPDATE SET owner = excluded.owner, at = excluded.at",
    )
    .bind(item)
    .bind(&all.owner)
    .bind(serde_json::to_string(&all.at)?)
    .execute(conn)
    .await?;
    Ok(())
}

/// By location, then by entry.
async fn offers_in(
    conn: &mut SqliteConnection,
    collection: &str,
) -> Result<HashMap<String, BTreeMap<String, Offer>>, DbError> {
    #[derive(sqlx::FromRow)]
    struct Row {
        location_id: String,
        item_id: String,
        #[sqlx(flatten)]
        offer: Offer,
    }
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT o.location_id, o.item_id, o.offered, o.from_day, o.offered_before, o.price, o.note
         FROM location_offers o JOIN items i ON i.id = o.location_id
         WHERE i.collection_id = ?",
    )
    .bind(collection)
    .fetch_all(conn)
    .await?;
    let mut out: HashMap<String, BTreeMap<String, Offer>> = HashMap::new();
    for row in rows {
        let own = out.entry(row.location_id).or_default();
        own.insert(row.item_id, row.offer);
    }
    Ok(out)
}

pub async fn offer_in(
    conn: &mut SqliteConnection,
    location: &str,
    item: &str,
) -> Result<Offer, DbError> {
    let row = sqlx::query_as(
        "SELECT offered, from_day, offered_before, price, note FROM location_offers
         WHERE location_id = ? AND item_id = ?",
    )
    .bind(location)
    .bind(item)
    .fetch_optional(conn)
    .await?;
    Ok(row.unwrap_or_default())
}

/// What a location says about an entry. An empty one leaves no row.
pub async fn set_offer_in(
    conn: &mut SqliteConnection,
    location: &str,
    item: &str,
    offer: &Offer,
    by: Option<&str>,
) -> Result<(), DbError> {
    check_offer_in(conn, item, offer).await?;
    if offer.is_empty() {
        sqlx::query("DELETE FROM location_offers WHERE location_id = ? AND item_id = ?")
            .bind(location)
            .bind(item)
            .execute(conn)
            .await?;
        return Ok(());
    }
    sqlx::query(
        "INSERT INTO location_offers
             (location_id, item_id, offered, from_day, offered_before, price, note, updated_by,
              updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT (location_id, item_id) DO UPDATE SET offered = excluded.offered,
             from_day = excluded.from_day, offered_before = excluded.offered_before,
             price = excluded.price, note = excluded.note,
             updated_by = excluded.updated_by, updated_at = excluded.updated_at",
    )
    .bind(location)
    .bind(item)
    .bind(offer.offered)
    .bind(&offer.from_day)
    .bind(offer.offered_before)
    .bind(&offer.price)
    .bind(&offer.note)
    .bind(by)
    .bind(now_ms())
    .execute(conn)
    .await?;
    Ok(())
}

/// Forget what single locations say about whether they offer an entry. Their
/// prices stay.
pub async fn clear_offers_in(conn: &mut SqliteConnection, item: &str) -> Result<(), DbError> {
    sqlx::query("DELETE FROM location_offers WHERE item_id = ? AND price IS NULL AND note IS NULL")
        .bind(item)
        .execute(&mut *conn)
        .await?;
    sqlx::query(
        "UPDATE location_offers SET offered = NULL, from_day = NULL, offered_before = NULL
         WHERE item_id = ?",
    )
    .bind(item)
    .execute(conn)
    .await?;
    Ok(())
}

// ---------------------------------------------------------------- changes for many

#[derive(sqlx::FromRow)]
struct ChangeRow {
    id: String,
    title: String,
    act: String,
    at: String,
    few: Option<String>,
    starts: Option<String>,
    ends: Option<String>,
    created_by: Option<String>,
    created_at: i64,
    back_at: Option<i64>,
}

impl ChangeRow {
    fn read(self) -> Result<Change, DbError> {
        Ok(Change {
            act: json(&self.act)?,
            at: json(&self.at)?,
            few: self.few.as_deref().map(json).transpose()?,
            id: self.id,
            title: self.title,
            starts: self.starts,
            ends: self.ends,
            created_by: self.created_by,
            created_at: self.created_at,
            back_at: self.back_at,
        })
    }
}

/// The oldest first, so that a newer one has the last word. `all` has those
/// that were taken back too.
pub async fn changes_in(
    conn: &mut SqliteConnection,
    site: &str,
    all: bool,
) -> Result<Vec<Change>, DbError> {
    let rows: Vec<ChangeRow> = sqlx::query_as(
        "SELECT id, title, act, at, few, starts, ends, created_by, created_at, back_at
         FROM location_changes WHERE site_id = ? AND (? OR back_at IS NULL)
         ORDER BY created_at, id",
    )
    .bind(site)
    .bind(all)
    .fetch_all(conn)
    .await?;
    rows.into_iter().map(ChangeRow::read).collect()
}

pub async fn change_in(
    conn: &mut SqliteConnection,
    site: &str,
    id: &str,
) -> Result<Option<Change>, DbError> {
    let row: Option<ChangeRow> = sqlx::query_as(
        "SELECT id, title, act, at, few, starts, ends, created_by, created_at, back_at
         FROM location_changes WHERE site_id = ? AND id = ?",
    )
    .bind(site)
    .bind(id)
    .fetch_optional(conn)
    .await?;
    row.map(ChangeRow::read).transpose()
}

/// Store a new change, or what is different about one. Its id stays.
pub async fn save_change_in(
    conn: &mut SqliteConnection,
    site: &str,
    change: &Change,
) -> Result<(), DbError> {
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM location_changes WHERE site_id = ? AND back_at IS NULL AND id <> ?",
    )
    .bind(site)
    .bind(&change.id)
    .fetch_one(&mut *conn)
    .await?;
    if count >= MAX_CHANGES && change.back_at.is_none() {
        return Err(DbError::Refused {
            field: "act",
            message: "There are 500 changes already. Take one back that is over.".to_owned(),
        });
    }
    let fixed = match change.back_at {
        // Whatever was said can be taken back.
        Some(_) => HashMap::new(),
        None => brand::home::fixed_entries_in(conn, site).await?,
    };
    let stays = match &change.act {
        _ if fixed.is_empty() => false,
        Act::Field { field, .. } => {
            let (of, _) = site_in(conn, site).await?.ok_or(DbError::NotFound)?;
            let places = places_of(conn, &of).await?;
            places.iter().any(|id| holds(&fixed, id, field))
        }
        Act::Price { entry, .. } => holds(&fixed, entry, "price"),
        _ => false,
    };
    if stays {
        return Err(DbError::Brand(brand::Lock::Fixed));
    }
    let few = change.few.as_ref().map(serde_json::to_string).transpose()?;
    sqlx::query(
        "INSERT INTO location_changes
             (id, site_id, title, act, at, few, starts, ends, created_by, created_at, back_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT (id) DO UPDATE SET title = excluded.title, act = excluded.act,
             at = excluded.at, few = excluded.few, starts = excluded.starts, ends = excluded.ends,
             back_at = excluded.back_at",
    )
    .bind(&change.id)
    .bind(site)
    .bind(&change.title)
    .bind(serde_json::to_string(&change.act)?)
    .bind(serde_json::to_string(&change.at)?)
    .bind(few)
    .bind(&change.starts)
    .bind(&change.ends)
    .bind(&change.created_by)
    .bind(change.created_at)
    .bind(change.back_at)
    .execute(conn)
    .await?;
    Ok(())
}

// ---------------------------------------------------------------- the layout for a few

pub async fn set_trial_in(
    conn: &mut SqliteConnection,
    collection: &str,
    page: &str,
    few: &BTreeSet<String>,
    by: Option<&str>,
) -> Result<(), DbError> {
    let made = sqlx::query(
        "INSERT INTO location_trials
             (collection_id, page_id, title, tree_json, seo_json, few, created_by, created_at)
         SELECT ?1, id, title, tree_json, seo_json, ?3, ?4, ?5 FROM pages WHERE id = ?2
         ON CONFLICT (collection_id) DO UPDATE SET page_id = excluded.page_id,
             title = excluded.title, tree_json = excluded.tree_json,
             seo_json = excluded.seo_json, few = excluded.few,
             created_by = excluded.created_by, created_at = excluded.created_at",
    )
    .bind(collection)
    .bind(page)
    .bind(serde_json::to_string(few)?)
    .bind(by)
    .bind(now_ms())
    .execute(conn)
    .await?;
    match made.rows_affected() {
        0 => Err(DbError::NotFound),
        _ => Ok(()),
    }
}

/// Everybody has the new layout now, so nobody tries it any more. The locations
/// that did would stay with the version of that day.
pub(crate) async fn went_live_in(conn: &mut SqliteConnection, page: &str) -> Result<(), DbError> {
    sqlx::query("DELETE FROM location_trials WHERE page_id = ?")
        .bind(page)
        .execute(conn)
        .await?;
    Ok(())
}

/// The locations that try a layout.
pub async fn trying_in(
    conn: &mut SqliteConnection,
    page: &str,
) -> Result<BTreeSet<String>, DbError> {
    let few: Option<String> =
        sqlx::query_scalar("SELECT few FROM location_trials WHERE page_id = ?")
            .bind(page)
            .fetch_optional(conn)
            .await?;
    Ok(few.as_deref().map(json).transpose()?.unwrap_or_default())
}

/// Refuse a page of a location at an address where something else is. Visitors
/// would get that, and nobody would hear of it.
pub(crate) async fn check_pages_in(
    conn: &mut SqliteConnection,
    stored: Option<&Item>,
    next: &Item,
) -> Result<(), DbError> {
    let slugs = |item: &Item| -> BTreeSet<String> {
        let pages = Parts::of(&item.data).pages;
        pages.into_iter().map(|page| page.slug).collect()
    };
    let old = stored.filter(|stored| stored.slug == next.slug);
    let mut new = slugs(next);
    if let Some(old) = old {
        let old = slugs(old);
        new.retain(|slug| !old.contains(slug));
    }
    if new.is_empty() {
        return Ok(());
    }
    let of = crate::collections::get_in(conn, &next.collection_id).await?;
    let Some((of, above)) = of.and_then(|of| of.path_of(&next.slug).map(|path| (of, path))) else {
        return Ok(());
    };
    for slug in new {
        let path = format!("{above}/{slug}");
        let taken = crate::addresses::in_the_way(conn, &of.site_id, &path, None).await?;
        if let Some(taken) = taken.filter(|taken| !taken.trashed && taken.kind != "redirect") {
            return Err(DbError::Refused {
                field: PARTS,
                message: format!(
                    "Another page has the address {}: “{}”. Choose another one.",
                    gesso_core::content::address::url_path(&path),
                    taken.title
                ),
            });
        }
    }
    Ok(())
}

/// Whether there was one.
pub async fn end_trial_in(conn: &mut SqliteConnection, collection: &str) -> Result<bool, DbError> {
    let gone = sqlx::query("DELETE FROM location_trials WHERE collection_id = ?")
        .bind(collection)
        .execute(conn)
        .await?;
    Ok(gone.rows_affected() > 0)
}

// ---------------------------------------------------------------- questions

#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::FromRow)]
pub struct Request {
    pub id: String,
    pub location_id: String,
    pub item_id: String,
    pub offered: bool,
    pub reason: String,
    pub from_day: Option<String>,
    pub status: String,
    pub asked_by: Option<String>,
    pub asked_name: Option<String>,
    pub asked_at: i64,
    pub answered_at: Option<i64>,
    pub answer: String,
}

/// Ask head office. A newer question about the same thing replaces the open one.
pub async fn ask_in(
    conn: &mut SqliteConnection,
    site: &str,
    (location, item): (&str, &str),
    offered: bool,
    reason: &str,
    from_day: Option<&str>,
    by: Option<&str>,
) -> Result<String, DbError> {
    let id = new_id();
    sqlx::query(
        "DELETE FROM location_requests WHERE location_id = ? AND item_id = ? AND status = 'open'",
    )
    .bind(location)
    .bind(item)
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "INSERT INTO location_requests
             (id, site_id, location_id, item_id, offered, reason, from_day, asked_by, asked_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(site)
    .bind(location)
    .bind(item)
    .bind(offered)
    .bind(reason)
    .bind(from_day)
    .bind(by)
    .bind(now_ms())
    .execute(conn)
    .await?;
    Ok(id)
}

/// The open ones first, then the answers, the newest first.
pub async fn requests_in(
    conn: &mut SqliteConnection,
    site: &str,
    location: Option<&str>,
    limit: i64,
) -> Result<Vec<Request>, DbError> {
    Ok(sqlx::query_as(
        "SELECT r.id, r.location_id, r.item_id, r.offered, r.reason, r.from_day, r.status,
                r.asked_by, coalesce(u.display_name, u.name) AS asked_name, r.asked_at,
                r.answered_at, r.answer
         FROM location_requests r LEFT JOIN users u ON u.id = r.asked_by
         WHERE r.site_id = ?1 AND (?2 IS NULL OR r.location_id = ?2)
         ORDER BY r.status <> 'open', coalesce(r.answered_at, r.asked_at) DESC, r.id LIMIT ?3",
    )
    .bind(site)
    .bind(location)
    .bind(limit)
    .fetch_all(conn)
    .await?)
}

/// One of these questions, answered or not.
pub async fn request_in(
    conn: &mut SqliteConnection,
    site: &str,
    id: &str,
) -> Result<Option<Request>, DbError> {
    Ok(sqlx::query_as(
        "SELECT r.id, r.location_id, r.item_id, r.offered, r.reason, r.from_day, r.status,
                r.asked_by, NULL AS asked_name, r.asked_at, r.answered_at, r.answer
         FROM location_requests r WHERE r.id = ? AND r.site_id = ?",
    )
    .bind(id)
    .bind(site)
    .fetch_optional(conn)
    .await?)
}

/// Answer an open question. With a yes, the location offers it or stops. `None`
/// when it is not open any more.
pub async fn answer_in(
    conn: &mut SqliteConnection,
    site: &str,
    id: &str,
    yes: bool,
    answer: &str,
    by: Option<&str>,
) -> Result<Option<Request>, DbError> {
    let done = sqlx::query(
        "UPDATE location_requests SET status = ?, answer = ?, answered_by = ?, answered_at = ?
         WHERE id = ? AND site_id = ? AND status = 'open'",
    )
    .bind(if yes { "approved" } else { "declined" })
    .bind(answer)
    .bind(by)
    .bind(now_ms())
    .bind(id)
    .bind(site)
    .execute(&mut *conn)
    .await?;
    if done.rows_affected() == 0 {
        return Ok(None);
    }
    let request: Request = sqlx::query_as(
        "SELECT r.id, r.location_id, r.item_id, r.offered, r.reason, r.from_day, r.status,
                r.asked_by, NULL AS asked_name, r.asked_at, r.answered_at, r.answer
         FROM location_requests r WHERE r.id = ?",
    )
    .bind(id)
    .fetch_one(&mut *conn)
    .await?;
    if yes {
        let today = today_in(conn, site, &request.location_id).await?;
        let mut offer = offer_in(conn, &request.location_id, &request.item_id).await?;
        offer.switch(Some(request.offered), request.from_day.as_deref(), &today);
        set_offer_in(conn, &request.location_id, &request.item_id, &offer, by).await?;
    }
    Ok(Some(request))
}

// ---------------------------------------------------------------- own parts, addresses

/// Put what a location wrote into the values of its entry, for an import. An
/// empty one leaves nothing there.
pub fn put_parts(data: &mut Map<String, Value>, parts: &Parts) -> Result<(), DbError> {
    parts.check().map_err(|message| DbError::Refused {
        field: PARTS,
        message: message.to_owned(),
    })?;
    match parts.is_empty() {
        true => drop(data.remove(PARTS)),
        false => drop(data.insert(PARTS.to_owned(), serde_json::to_value(parts)?)),
    }
    Ok(())
}

/// Remember addresses that visitors know and that are gone now.
pub async fn set_gone_in(
    conn: &mut SqliteConnection,
    site: &str,
    gone: &[(String, String)],
) -> Result<(), DbError> {
    let rows: Vec<Value> = gone
        .iter()
        .map(|(path, location)| serde_json::json!([path, location]))
        .collect();
    sqlx::query(
        "INSERT OR REPLACE INTO location_gone (site_id, path, location_id)
         SELECT ?1, json_extract(value, '$[0]'), json_extract(value, '$[1]') FROM json_each(?2)
         WHERE EXISTS (SELECT 1 FROM items WHERE id = json_extract(value, '$[1]'))",
    )
    .bind(site)
    .bind(serde_json::to_string(&rows)?)
    .execute(conn)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::own_roles;
    use crate::{sites, test_pool};
    use gesso_core::content::{Site, Target};
    use gesso_core::places::How;
    use serde_json::json;

    async fn entry(conn: &mut SqliteConnection, collection: &str, slug: &str) -> String {
        let id = new_id();
        sqlx::query(
            "INSERT INTO items (id, collection_id, slug, data_json, created_at, updated_at)
             VALUES (?, ?, ?, '{}', 0, 0)",
        )
        .bind(&id)
        .bind(collection)
        .bind(slug)
        .execute(conn)
        .await
        .unwrap();
        id
    }

    async fn chain() -> (sqlx::SqlitePool, String, String, String) {
        let pool = test_pool().await;
        let site = new_id();
        let new = Site {
            id: site.clone(),
            name: "Chain".into(),
            domain: "chain.test".into(),
            settings: Map::new(),
            created_at: 0,
        };
        sites::create(&pool, new).await.unwrap();
        let (locations, services) = (new_id(), new_id());
        for (id, slug) in [(&locations, "locations"), (&services, "services")] {
            sqlx::query(
                "INSERT INTO collections (id, site_id, name, slug) VALUES (?1, ?2, ?3, ?3)",
            )
            .bind(id)
            .bind(&site)
            .bind(slug)
            .execute(&pool)
            .await
            .unwrap();
        }
        (pool, site, locations, services)
    }

    #[tokio::test]
    async fn an_answer_of_head_office_turns_a_service_on_and_is_given_once() {
        let (pool, site, locations, services) = chain().await;
        let mut conn = pool.acquire().await.unwrap();
        set_site_in(&mut conn, &site, &locations, &Rules::default())
            .await
            .unwrap();
        set_list_in(
            &mut conn,
            &site,
            &services,
            Some((ListKind::Services, true)),
        )
        .await
        .unwrap();
        let austin = entry(&mut conn, &locations, "austin").await;
        let repair = entry(&mut conn, &services, "repair").await;
        let only = For {
            owner: None,
            at: Where {
                how: How::Only,
                ..Where::default()
            },
        };
        set_for_in(&mut conn, &repair, &only).await.unwrap();
        let ask = (austin.as_str(), repair.as_str());
        ask_in(
            &mut conn,
            &site,
            ask,
            true,
            "Two people know it.",
            None,
            None,
        )
        .await
        .unwrap();
        let id = ask_in(
            &mut conn,
            &site,
            ask,
            true,
            "Three.",
            Some("2027-01-31"),
            None,
        )
        .await
        .unwrap();
        let open = requests_in(&mut conn, &site, None, 10).await.unwrap();
        assert_eq!(
            open.iter().map(|r| r.reason.as_str()).collect::<Vec<_>>(),
            ["Three."]
        );
        assert!(answer_in(&mut conn, &site, &id, true, "", None)
            .await
            .unwrap()
            .is_some());
        assert!(answer_in(&mut conn, &site, &id, false, "", None)
            .await
            .unwrap()
            .is_none());
        let setup = setup_in(&mut conn, &site).await.unwrap().unwrap();
        let offer = setup.offer(&austin, &repair).unwrap();
        assert_eq!(
            (offer.offered, offer.from_day.as_deref()),
            (Some(true), Some("2027-01-31"))
        );
        assert_eq!(setup.fors[&repair], only);
        assert_eq!(
            setup.list(&services).map(|l| l.kind),
            Some(ListKind::Services)
        );
        // An empty answer and an entry for everybody leave no row.
        set_offer_in(&mut conn, &austin, &repair, &Offer::default(), None)
            .await
            .unwrap();
        set_for_in(&mut conn, &repair, &For::default())
            .await
            .unwrap();
        let setup = setup_in(&mut conn, &site).await.unwrap().unwrap();
        assert!(setup.offers.is_empty() && setup.fors.is_empty());
    }

    #[tokio::test]
    async fn changes_keep_their_order_and_leave_the_list_when_taken_back() {
        let (pool, site, locations, _) = chain().await;
        let mut conn = pool.acquire().await.unwrap();
        set_site_in(&mut conn, &site, &locations, &Rules::default())
            .await
            .unwrap();
        let mut change = Change {
            id: new_id(),
            title: "Phone".into(),
            act: Act::Field {
                field: "phone".into(),
                value: json!("1"),
                mode: gesso_core::local::Mode::Replace,
            },
            at: Where {
                how: How::Only,
                groups: ["region:texas".to_owned()].into(),
                ..Where::default()
            },
            few: Some(["a".to_owned()].into()),
            starts: Some("2027-01-31T09:00".into()),
            ends: None,
            created_by: None,
            created_at: 5,
            back_at: None,
        };
        save_change_in(&mut conn, &site, &change).await.unwrap();
        change.few = None;
        save_change_in(&mut conn, &site, &change).await.unwrap();
        assert_eq!(
            changes_in(&mut conn, &site, false).await.unwrap(),
            [change.clone()]
        );
        change.back_at = Some(9);
        save_change_in(&mut conn, &site, &change).await.unwrap();
        assert!(changes_in(&mut conn, &site, false)
            .await
            .unwrap()
            .is_empty());
        assert_eq!(changes_in(&mut conn, &site, true).await.unwrap(), [change]);
    }

    #[tokio::test]
    async fn whoever_works_on_a_location_works_on_what_belongs_to_it() {
        let (pool, site, locations, services) = chain().await;
        let mut conn = pool.acquire().await.unwrap();
        set_site_in(&mut conn, &site, &locations, &Rules::default())
            .await
            .unwrap();
        let austin = entry(&mut conn, &locations, "austin").await;
        let boston = entry(&mut conn, &locations, "boston").await;
        let own = entry(&mut conn, &services, "own").await;
        let theirs = entry(&mut conn, &services, "theirs").await;
        let shared = entry(&mut conn, &services, "shared").await;
        for (item, owner) in [(&own, &austin), (&theirs, &boston)] {
            let all = For {
                owner: Some(owner.clone()),
                at: Where::only(owner),
            };
            set_for_in(&mut conn, item, &all).await.unwrap();
        }
        let places = json!([{ "kind": "item", "collection": locations, "id": austin }]).to_string();
        let rows = "INSERT INTO roles (id, name, holds, reach, created_at, updated_at)
                        VALUES ('r', 'Location', '[\"edit\"]', 'person', 0, 0);
                    INSERT INTO users (id, name, role, role_id, created_at)
                        VALUES ('u', 'U', 'custom', 'r', 0);";
        sqlx::raw_sql(rows).execute(&mut *conn).await.unwrap();
        sqlx::query("UPDATE users SET places = ?")
            .bind(places)
            .execute(&mut *conn)
            .await
            .unwrap();
        let rights = own_roles::rights_in(&mut conn, "u").await.unwrap().unwrap();
        for (item, may) in [
            (&austin, true),
            (&own, true),
            (&boston, false),
            (&theirs, false),
            (&shared, false),
        ] {
            let has = own_roles::has_in(&mut conn, &rights.reach(), &Target::item(item))
                .await
                .unwrap();
            assert_eq!(has, may, "{item}");
        }
    }
}
