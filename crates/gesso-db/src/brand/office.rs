//! Head office: its locations, what it shares with them, and what it sent.
//!
//! A change is a layer over those before it. What a location has of a thing is
//! what the newest layer says that reaches it and that is not taken back, so a
//! change can go to a few first, end by itself, or be taken back everywhere
//! without anybody writing down what was there before.

use super::{Audience, Rules, Sharing};
use crate::{now_ms, DbError};
use gesso_core::values::Values;
use gesso_core::zone::Zone;
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::SqliteConnection;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Changes that can be taken back. What is older is folded into one state.
const KEPT: i64 = 100;
/// Until a location that did not answer is told again: a minute at first, and
/// an hour at most.
const AGAIN_SECS: [i64; 6] = [5, 60, 300, 900, 1800, 3600];
/// One that has not answered for this long is told once a day.
const LONG_AGO_MS: i64 = 14 * 86_400_000;

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Office {
    pub site_id: String,
    pub brand_id: String,
    pub name: String,
    pub public_key: String,
    pub sealed_key: String,
    pub own_updates: bool,
    keys_json: String,
}

impl Office {
    /// The values that a location has, in the order of the table.
    pub fn keys(&self) -> Vec<String> {
        serde_json::from_str(&self.keys_json).unwrap_or_default()
    }
}

pub async fn get_in(conn: &mut SqliteConnection, site: &str) -> Result<Option<Office>, DbError> {
    Ok(sqlx::query_as(
        "SELECT site_id, brand_id, name, public_key, sealed_key, own_updates, keys_json
         FROM brand_offices WHERE site_id = ?",
    )
    .bind(site)
    .fetch_optional(conn)
    .await?)
}

pub async fn open_in(conn: &mut SqliteConnection, office: &Office) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO brand_offices (site_id, brand_id, name, public_key, sealed_key, keys_json)
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(&office.site_id)
    .bind(&office.brand_id)
    .bind(&office.name)
    .bind(&office.public_key)
    .bind(&office.sealed_key)
    .bind(serde_json::to_string(&gesso_core::values::STANDARD)?)
    .execute(conn)
    .await?;
    Ok(())
}

/// Values of these names stand for something else on this website now. Those
/// that no location has a value for are dropped; the others stay.
pub(crate) async fn drop_keys_in(
    conn: &mut SqliteConnection,
    site: &str,
    names: &std::collections::BTreeSet<String>,
) -> Result<(), DbError> {
    let Some(office) = get_in(conn, site).await? else {
        return Ok(());
    };
    let used: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT v.key FROM brand_locations l, json_each(l.values_json) v
         WHERE l.site_id = ? AND v.value <> ''",
    )
    .bind(site)
    .fetch_all(&mut *conn)
    .await?;
    let mut keys = office.keys();
    let count = keys.len();
    keys.retain(|key| !names.contains(key) || used.contains(key));
    if keys.len() < count {
        set_in(conn, site, &office.name, office.own_updates, &keys).await?;
    }
    Ok(())
}

/// A new office, before it is stored.
#[must_use]
pub fn new(site: &str, brand: String, name: String, keys: (String, String)) -> Office {
    Office {
        site_id: site.to_owned(),
        brand_id: brand,
        name,
        public_key: keys.0,
        sealed_key: keys.1,
        own_updates: true,
        keys_json: String::new(),
    }
}

pub async fn set_in(
    conn: &mut SqliteConnection,
    site: &str,
    name: &str,
    own_updates: bool,
    keys: &[String],
) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE brand_offices SET name = ?, own_updates = ?, keys_json = ? WHERE site_id = ?",
    )
    .bind(name)
    .bind(own_updates)
    .bind(serde_json::to_string(keys)?)
    .bind(site)
    .execute(conn)
    .await?;
    Ok(())
}

/// Seal the key of every office anew. See `secretbox`.
pub async fn sealed_in(conn: &mut SqliteConnection) -> Result<Vec<(String, String)>, DbError> {
    Ok(
        sqlx::query_as("SELECT brand_id, sealed_key FROM brand_offices")
            .fetch_all(conn)
            .await?,
    )
}

pub async fn reseal_in(
    conn: &mut SqliteConnection,
    brand: &str,
    sealed: &str,
) -> Result<(), DbError> {
    sqlx::query("UPDATE brand_offices SET sealed_key = ? WHERE brand_id = ?")
        .bind(sealed)
        .bind(brand)
        .execute(conn)
        .await?;
    Ok(())
}

// ---- Locations -----------------------------------------------------------

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Location {
    pub id: String,
    pub site_id: String,
    pub name: String,
    pub state: String,
    pub address: Option<String>,
    pub trusted: bool,
    pub zone: String,
    pub values_json: String,
    pub version: Option<String>,
    pub contact_at: Option<i64>,
    pub seq: i64,
    pub news: i64,
    pub has_news: i64,
    pub tries: i64,
    pub due_at: Option<i64>,
    pub trouble: Option<String>,
    pub report_json: String,
    pub code_until: Option<i64>,
}

const LOCATION: &str = "SELECT id, site_id, name, state, address, trusted, zone, values_json,
    version, contact_at, seq, news, has_news, tries, due_at, trouble, report_json, code_until
    FROM brand_locations";

impl Location {
    /// Every value of the brand, and empty where nobody gave one.
    pub fn values(&self, office: &Office) -> Values {
        let mut given: Values = serde_json::from_str(&self.values_json).unwrap_or_default();
        if given.get("name").is_none_or(String::is_empty) {
            given.insert("name".into(), self.name.clone());
        }
        let keys = office.keys().into_iter();
        keys.map(|key| {
            let value = given.remove(&key).unwrap_or_default();
            (key, value)
        })
        .collect()
    }

    pub fn report(&self) -> Report {
        serde_json::from_str(&self.report_json).unwrap_or_default()
    }

    pub fn zone(&self) -> Zone {
        Zone::of(Some(&self.zone))
    }
}

/// What a location says about itself.
#[derive(Debug, Clone, Default, Serialize, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Report {
    /// Things it changed that are free, and keeps.
    pub own: Vec<String>,
    /// Things that could not be taken over, and why.
    pub troubles: Vec<(String, String)>,
    /// Somebody there still has to take the last change over.
    pub waits: bool,
    /// When what is in place went online there.
    pub live_at: Option<i64>,
    /// How long that took, in milliseconds.
    pub took_ms: Option<i64>,
}

pub async fn locations_in(
    conn: &mut SqliteConnection,
    site: &str,
) -> Result<Vec<Location>, DbError> {
    let sql = format!("{LOCATION} WHERE site_id = ? ORDER BY name COLLATE NOCASE, id");
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(site)
        .fetch_all(conn)
        .await?)
}

pub async fn location_in(
    conn: &mut SqliteConnection,
    site: &str,
    id: &str,
) -> Result<Location, DbError> {
    let sql = format!("{LOCATION} WHERE site_id = ? AND id = ?");
    sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(site)
        .bind(id)
        .fetch_optional(conn)
        .await?
        .ok_or(DbError::NotFound)
}

/// Whoever holds the secret with this hash, or the code.
pub async fn by_token_in(
    conn: &mut SqliteConnection,
    hash: &str,
) -> Result<Option<Location>, DbError> {
    let sql = format!("{LOCATION} WHERE token_hash = ? AND state = 'joined'");
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(hash)
        .fetch_optional(conn)
        .await?)
}

pub async fn by_code_in(
    conn: &mut SqliteConnection,
    hash: &str,
) -> Result<Option<Location>, DbError> {
    let sql = format!("{LOCATION} WHERE code_hash = ? AND code_until > ?");
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(hash)
        .bind(now_ms())
        .fetch_optional(conn)
        .await?)
}

/// A new location, or a new code for one that is there.
pub async fn invite_in(
    conn: &mut SqliteConnection,
    site: &str,
    (id, name): (&str, &str),
    (code, until): (&str, i64),
    zone: &Zone,
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO brand_locations (id, site_id, name, state, code_hash, code_until, created_at,
                                      zone)
         VALUES (?1, ?2, ?3, 'invited', ?4, ?5, ?6, ?7)
         ON CONFLICT (id) DO UPDATE SET name = ?3, code_hash = ?4, code_until = ?5",
    )
    .bind(id)
    .bind(site)
    .bind(name)
    .bind(code)
    .bind(until)
    .bind(now_ms())
    .bind(zone.name())
    .execute(conn)
    .await?;
    Ok(())
}

/// Where a location is. A website that has joined says so itself.
pub async fn set_zone_in(
    conn: &mut SqliteConnection,
    id: &str,
    zone: &Zone,
) -> Result<(), DbError> {
    sqlx::query("UPDATE brand_locations SET zone = ? WHERE id = ? AND state = 'invited'")
        .bind(zone.name())
        .bind(id)
        .execute(conn)
        .await?;
    Ok(())
}

/// The code was used. Whoever had the place before is out.
pub async fn joined_in(
    conn: &mut SqliteConnection,
    id: &str,
    token: &str,
    address: &str,
) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE brand_locations SET state = 'joined', token_hash = ?, code_hash = NULL,
             code_until = NULL, address = ?, news = max(news, 1),
             has_news = 0, tries = 0, due_at = NULL, trouble = NULL,
             contact_at = ?, report_json = '{}'
         WHERE id = ?",
    )
    .bind(token)
    .bind(address)
    .bind(now_ms())
    .bind(id)
    .execute(conn)
    .await?;
    Ok(())
}

/// It gets nothing any more. What it asked for is over.
pub async fn left_in(conn: &mut SqliteConnection, id: &str) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE brand_locations SET state = 'left', token_hash = NULL, code_hash = NULL,
             due_at = NULL, trouble = NULL WHERE id = ?",
    )
    .bind(id)
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "UPDATE brand_requests SET state = 'over' WHERE location_id = ? AND state IN ('open', 'due')",
    )
    .bind(id)
    .execute(conn)
    .await?;
    Ok(())
}

pub async fn forget_in(conn: &mut SqliteConnection, site: &str, id: &str) -> Result<(), DbError> {
    let gone = sqlx::query("DELETE FROM brand_locations WHERE site_id = ? AND id = ?")
        .bind(site)
        .bind(id)
        .execute(conn)
        .await?;
    match gone.rows_affected() {
        0 => Err(DbError::NotFound),
        _ => Ok(()),
    }
}

/// Name, values and trust of a location, as head office has them.
pub async fn describe_in(
    conn: &mut SqliteConnection,
    location: &Location,
    values: &Values,
) -> Result<(), DbError> {
    sqlx::query("UPDATE brand_locations SET name = ?, trusted = ?, values_json = ? WHERE id = ?")
        .bind(&location.name)
        .bind(location.trusted)
        .bind(serde_json::to_string(values)?)
        .bind(&location.id)
        .execute(conn)
        .await?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Group {
    pub id: String,
    pub name: String,
}

pub async fn groups_in(conn: &mut SqliteConnection, site: &str) -> Result<Vec<Group>, DbError> {
    Ok(sqlx::query_as(
        "SELECT id, name FROM brand_groups WHERE site_id = ? ORDER BY name COLLATE NOCASE",
    )
    .bind(site)
    .fetch_all(conn)
    .await?)
}

/// The groups of every location that is in one.
pub async fn members_in(
    conn: &mut SqliteConnection,
    site: &str,
) -> Result<HashMap<String, BTreeSet<String>>, DbError> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT m.location_id, m.group_id FROM brand_members m
         JOIN brand_groups g ON g.id = m.group_id WHERE g.site_id = ?",
    )
    .bind(site)
    .fetch_all(conn)
    .await?;
    let mut all: HashMap<String, BTreeSet<String>> = HashMap::new();
    for (location, group) in rows {
        all.entry(location).or_default().insert(group);
    }
    Ok(all)
}

/// Put a location into these groups, by name. A group comes with its first
/// location and goes with its last one, unless something is sent to it.
pub async fn put_into_in(
    conn: &mut SqliteConnection,
    site: &str,
    location: &str,
    names: &[String],
) -> Result<(), DbError> {
    sqlx::query("DELETE FROM brand_members WHERE location_id = ?")
        .bind(location)
        .execute(&mut *conn)
        .await?;
    for name in names {
        sqlx::query(
            "INSERT INTO brand_groups (id, site_id, name) VALUES (?, ?, ?) ON CONFLICT DO NOTHING",
        )
        .bind(gesso_core::content::new_id())
        .bind(site)
        .bind(name)
        .execute(&mut *conn)
        .await?;
        sqlx::query(
            "INSERT INTO brand_members (group_id, location_id)
             SELECT id, ? FROM brand_groups WHERE site_id = ? AND name = ?
             ON CONFLICT DO NOTHING",
        )
        .bind(location)
        .bind(site)
        .bind(name)
        .execute(&mut *conn)
        .await?;
    }
    sqlx::query(
        "DELETE FROM brand_groups WHERE site_id = ?1
           AND id NOT IN (SELECT group_id FROM brand_members)
           AND NOT EXISTS (SELECT 1 FROM brand_changes c WHERE c.site_id = ?1
                           AND instr(c.reach_json, brand_groups.id) > 0)
           AND NOT EXISTS (SELECT 1 FROM brand_change_things t
                           WHERE instr(t.audience_json, brand_groups.id) > 0)",
    )
    .bind(site)
    .execute(conn)
    .await?;
    Ok(())
}

// ---- Things and how they are written down --------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thing {
    pub id: String,
    pub kind: String,
    pub sharing: Sharing,
    pub rules: Rules,
    /// It was sent, and is not shared any more.
    pub dropped: bool,
    /// What it is a translation of. It goes wherever that goes, by its rules.
    pub original: Option<String>,
}

pub async fn things_in(conn: &mut SqliteConnection, site: &str) -> Result<Vec<Thing>, DbError> {
    type Row = (String, String, String, String, bool, Option<String>);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT id, kind, sharing, rules_json, dropped, original_id FROM brand_things
         WHERE site_id = ? ORDER BY id",
    )
    .bind(site)
    .fetch_all(conn)
    .await?;
    rows.into_iter()
        .map(|(id, kind, sharing, rules, dropped, original)| {
            Ok(Thing {
                id,
                kind,
                sharing: Sharing::read(&sharing),
                rules: serde_json::from_str(&rules)?,
                dropped,
                original,
            })
        })
        .collect()
}

pub async fn share_in(
    conn: &mut SqliteConnection,
    site: &str,
    thing: &Thing,
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO brand_things (id, site_id, kind, sharing, rules_json, original_id)
         VALUES (?, ?, ?, ?, ?, ?)
         ON CONFLICT (id) DO UPDATE SET sharing = excluded.sharing, rules_json = excluded.rules_json,
             original_id = excluded.original_id, dropped = 0",
    )
    .bind(&thing.id)
    .bind(site)
    .bind(&thing.kind)
    .bind(thing.sharing.as_str())
    .bind(serde_json::to_string(&thing.rules)?)
    .bind(&thing.original)
    .execute(conn)
    .await?;
    Ok(())
}

/// It is not shared any more. If it was `sent`, its row stays, so that the
/// change that took it away can be taken back.
pub async fn unshare_in(
    conn: &mut SqliteConnection,
    site: &str,
    id: &str,
    sent: bool,
) -> Result<(), DbError> {
    let sql = match sent {
        true => "UPDATE brand_things SET dropped = 1 WHERE site_id = ? AND id = ?",
        false => "DELETE FROM brand_things WHERE site_id = ? AND id = ?",
    };
    sqlx::query(sql).bind(site).bind(id).execute(conn).await?;
    Ok(())
}

/// An entry is shared like its content type, whatever that is at the moment.
pub async fn share_entry_in(
    conn: &mut SqliteConnection,
    site: &str,
    id: &str,
) -> Result<(), DbError> {
    let done = sqlx::query(
        "INSERT INTO brand_things (id, site_id, kind, sharing, original_id)
         SELECT i.id, ?1, 'entry', 'fixed', t.original_id FROM items i
         JOIN collections c ON c.id = i.collection_id
         LEFT JOIN translations t ON t.target_id = i.id WHERE i.id = ?2 AND c.site_id = ?1
         UNION ALL SELECT id, site_id, kind, sharing, original_id FROM brand_things
         WHERE id = ?2 AND site_id = ?1
         LIMIT 1
         ON CONFLICT (id) DO UPDATE SET dropped = 0, original_id = excluded.original_id",
    )
    .bind(site)
    .bind(id)
    .execute(conn)
    .await?;
    match done.rows_affected() {
        0 => Err(DbError::NotFound),
        _ => Ok(()),
    }
}

#[must_use]
pub fn hash(body: &str) -> String {
    let digest = Sha256::digest(body.as_bytes());
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Keep a text under its hash.
pub async fn write_down_in(conn: &mut SqliteConnection, body: &str) -> Result<String, DbError> {
    let hash = hash(body);
    sqlx::query("INSERT INTO brand_objects (hash, body) VALUES (?, ?) ON CONFLICT DO NOTHING")
        .bind(&hash)
        .bind(body)
        .execute(conn)
        .await?;
    Ok(hash)
}

pub async fn body_in(conn: &mut SqliteConnection, hash: &str) -> Result<Option<String>, DbError> {
    Ok(
        sqlx::query_scalar("SELECT body FROM brand_objects WHERE hash = ?")
            .bind(hash)
            .fetch_optional(conn)
            .await?,
    )
}

/// Forget what nothing leads to any more, at head office and at a location.
pub async fn tidy_objects_in(conn: &mut SqliteConnection) -> Result<(), DbError> {
    sqlx::query(
        "DELETE FROM brand_objects WHERE hash NOT IN
             (SELECT hash FROM brand_change_things WHERE hash IS NOT NULL
              UNION SELECT hash FROM brand_additions
              UNION SELECT hash FROM brand_kept
              UNION SELECT t.value ->> 'hash' FROM brand_homes h, json_each(h.list_json, '$.things') t
              UNION SELECT t.value ->> 'hash' FROM brand_homes h, json_each(h.waiting_json, '$.things') t
              UNION SELECT t.value ->> 'hash' FROM brand_homes h, json_each(h.before_json, '$.things') t
              UNION SELECT hash FROM brand_requests WHERE hash IS NOT NULL AND state = 'open')",
    )
    .execute(conn)
    .await?;
    Ok(())
}

// ---- Changes -------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct Change {
    pub id: String,
    pub n: i64,
    pub title: String,
    pub created_at: i64,
    pub by: Option<String>,
    pub reach: Audience,
    /// On the clock of each location, as `2026-12-24T09:00`.
    pub starts: Option<String>,
    pub ends: Option<String>,
    pub taken_back_at: Option<i64>,
    /// Number of the news that took it back, or that put it online again.
    pub taken_back_n: Option<i64>,
}

#[derive(Debug, Clone, Default)]
pub struct Layer {
    pub thing: String,
    pub hash: Option<String>,
    pub audience: Option<Audience>,
    pub gone: bool,
    pub replaces: bool,
}

type ChangeRow = (
    String,
    i64,
    String,
    i64,
    Option<String>,
    String,
    Option<String>,
    Option<String>,
    Option<i64>,
    Option<i64>,
);

fn read_change(row: ChangeRow) -> Result<Change, DbError> {
    let (id, n, title, created_at, by, reach, starts, ends, taken_back_at, taken_back_n) = row;
    Ok(Change {
        id,
        n,
        title,
        created_at,
        by,
        reach: serde_json::from_str(&reach)?,
        starts,
        ends,
        taken_back_at,
        taken_back_n,
    })
}

/// Newest first.
pub async fn changes_in(
    conn: &mut SqliteConnection,
    site: &str,
    limit: i64,
) -> Result<Vec<Change>, DbError> {
    let rows: Vec<ChangeRow> = sqlx::query_as(
        "SELECT c.id, c.n, c.title, c.created_at, u.name, c.reach_json, c.starts, c.ends,
                c.taken_back_at, c.taken_back_n
         FROM brand_changes c LEFT JOIN users u ON u.id = c.created_by
         WHERE c.site_id = ? ORDER BY c.n DESC LIMIT ?",
    )
    .bind(site)
    .bind(limit)
    .fetch_all(conn)
    .await?;
    rows.into_iter().map(read_change).collect()
}

/// Thing, content, whom it is for, gone, replaces.
type LayerRow = (String, Option<String>, Option<String>, bool, bool);
/// The same after the change it is part of.
type ChangeLayerRow = (String, String, Option<String>, Option<String>, bool, bool);

pub async fn layers_in(conn: &mut SqliteConnection, change: &str) -> Result<Vec<Layer>, DbError> {
    let rows: Vec<LayerRow> = sqlx::query_as(
        "SELECT thing_id, hash, audience_json, gone, replaces FROM brand_change_things
         WHERE change_id = ?",
    )
    .bind(change)
    .fetch_all(conn)
    .await?;
    rows.into_iter().map(read_layer).collect()
}

fn read_layer((thing, hash, audience, gone, replaces): LayerRow) -> Result<Layer, DbError> {
    Ok(Layer {
        thing,
        hash,
        audience: audience.as_deref().map(serde_json::from_str).transpose()?,
        gone,
        replaces,
    })
}

/// The next number of the brand, for something that locations have to know.
async fn count_in(conn: &mut SqliteConnection, site: &str) -> Result<i64, DbError> {
    Ok(
        sqlx::query_scalar("UPDATE brand_offices SET n = n + 1 WHERE site_id = ? RETURNING n")
            .bind(site)
            .fetch_one(conn)
            .await?,
    )
}

/// These locations have something to fetch. Returns its number.
pub async fn tell_in(
    conn: &mut SqliteConnection,
    site: &str,
    who: &BTreeSet<String>,
) -> Result<i64, DbError> {
    let n = count_in(conn, site).await?;
    mark_in(conn, who, Some(n)).await?;
    Ok(n)
}

async fn mark_in(
    conn: &mut SqliteConnection,
    who: &BTreeSet<String>,
    n: Option<i64>,
) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE brand_locations SET news = coalesce(?1, news), due_at = ?2, tries = 0
         WHERE state = 'joined' AND id IN (SELECT value FROM json_each(?3))",
    )
    .bind(n)
    .bind(now_ms())
    .bind(serde_json::to_string(who)?)
    .execute(conn)
    .await?;
    Ok(())
}

/// Send a change. Everybody it reaches is told, now or when it starts there.
pub async fn send_in(
    conn: &mut SqliteConnection,
    site: &str,
    mut change: Change,
    by: Option<&str>,
    layers: &[Layer],
    who: &BTreeSet<String>,
) -> Result<Change, DbError> {
    change.n = tell_in(conn, site, who).await?;
    change.created_at = now_ms();
    sqlx::query(
        "INSERT INTO brand_changes (id, site_id, n, title, created_at, created_by, reach_json, starts, ends)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&change.id)
    .bind(site)
    .bind(change.n)
    .bind(&change.title)
    .bind(change.created_at)
    .bind(by)
    .bind(serde_json::to_string(&change.reach)?)
    .bind(&change.starts)
    .bind(&change.ends)
    .execute(&mut *conn)
    .await?;
    for layer in layers {
        let audience = layer.audience.as_ref().map(serde_json::to_string);
        sqlx::query(
            "INSERT INTO brand_change_things (change_id, thing_id, hash, audience_json, gone, replaces)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(&change.id)
        .bind(&layer.thing)
        .bind(&layer.hash)
        .bind(audience.transpose()?)
        .bind(layer.gone)
        .bind(layer.replaces)
        .execute(&mut *conn)
        .await?;
    }
    fold_in(conn, site).await?;
    Ok(change)
}

/// Send a change that went to a few to more of them.
pub async fn widen_in(
    conn: &mut SqliteConnection,
    site: &str,
    id: &str,
    reach: &Audience,
    who: &BTreeSet<String>,
) -> Result<(), DbError> {
    tell_in(conn, site, who).await?;
    let done = sqlx::query(
        "UPDATE brand_changes SET reach_json = ? WHERE id = ? AND site_id = ? AND taken_back_at IS NULL",
    )
    .bind(serde_json::to_string(reach)?)
    .bind(id)
    .bind(site)
    .execute(conn)
    .await?;
    match done.rows_affected() {
        0 => Err(DbError::NotFound),
        _ => Ok(()),
    }
}

/// Take a change back everywhere.
pub async fn take_back_in(
    conn: &mut SqliteConnection,
    site: &str,
    id: &str,
    who: &BTreeSet<String>,
) -> Result<(), DbError> {
    let n = tell_in(conn, site, who).await?;
    let done = sqlx::query(
        "UPDATE brand_changes SET taken_back_at = ?, taken_back_n = ?
         WHERE id = ? AND site_id = ? AND taken_back_at IS NULL",
    )
    .bind(now_ms())
    .bind(n)
    .bind(id)
    .bind(site)
    .execute(conn)
    .await?;
    match done.rows_affected() {
        0 => Err(DbError::NotFound),
        _ => Ok(()),
    }
}

/// Let a change count again that was taken back. It keeps its place among the
/// others.
pub async fn put_again_in(
    conn: &mut SqliteConnection,
    site: &str,
    id: &str,
    who: &BTreeSet<String>,
) -> Result<(), DbError> {
    let n = tell_in(conn, site, who).await?;
    let done = sqlx::query(
        "UPDATE brand_changes SET taken_back_at = NULL, taken_back_n = ?
         WHERE id = ? AND site_id = ? AND taken_back_at IS NOT NULL",
    )
    .bind(n)
    .bind(id)
    .bind(site)
    .execute(conn)
    .await?;
    match done.rows_affected() {
        0 => Err(DbError::NotFound),
        _ => Ok(()),
    }
}

/// Forget layers that nobody can see any more, because a later one of the old
/// changes covers them everywhere.
async fn fold_in(conn: &mut SqliteConnection, site: &str) -> Result<(), DbError> {
    let old: Vec<(String, String, bool, bool, bool)> = sqlx::query_as(
        "SELECT t.change_id, t.thing_id, t.hash IS NOT NULL OR t.gone, t.audience_json IS NOT NULL,
                c.taken_back_at IS NOT NULL
                OR (c.starts IS NULL AND c.ends IS NULL AND c.reach_json = ?)
         FROM brand_changes c JOIN brand_change_things t ON t.change_id = c.id
         WHERE c.site_id = ? AND c.n <= (SELECT n FROM brand_changes WHERE site_id = c.site_id
                                         ORDER BY n DESC LIMIT 1 OFFSET ?)
         ORDER BY c.n DESC",
    )
    .bind(serde_json::to_string(&Audience::default())?)
    .bind(site)
    .bind(KEPT)
    .fetch_all(&mut *conn)
    .await?;
    let mut covered: HashMap<String, (bool, bool)> = HashMap::new();
    for (change, thing, content, audience, everywhere) in old {
        let seen = covered.entry(thing.clone()).or_default();
        let (drop_content, drop_audience) = (content && seen.0, audience && seen.1);
        if drop_content || drop_audience {
            sqlx::query(
                "UPDATE brand_change_things SET hash = iif(?1, NULL, hash), gone = iif(?1, 0, gone),
                     audience_json = iif(?2, NULL, audience_json)
                 WHERE change_id = ?3 AND thing_id = ?4",
            )
            .bind(drop_content)
            .bind(drop_audience)
            .bind(&change)
            .bind(&thing)
            .execute(&mut *conn)
            .await?;
        }
        seen.0 |= content && everywhere;
        seen.1 |= audience && everywhere;
    }
    if !covered.is_empty() {
        sqlx::query("DELETE FROM brand_change_things WHERE hash IS NULL AND audience_json IS NULL AND gone = 0")
            .execute(&mut *conn)
            .await?;
        tidy_objects_in(conn).await?;
    }
    Ok(())
}

// ---- What each location has ----------------------------------------------

/// All of a brand, to say what a location has.
pub struct Network {
    pub office: Office,
    pub things: BTreeMap<String, Thing>,
    pub locations: Vec<Location>,
    pub members: HashMap<String, BTreeSet<String>>,
    /// Oldest first, without those that were taken back.
    pub changes: Vec<Change>,
    layers: HashMap<String, Vec<(usize, Layer)>>,
}

/// A thing as a location should have it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed<'a> {
    pub thing: &'a Thing,
    pub hash: &'a str,
    /// Number of the last change that replaces an own version.
    pub replaces: i64,
    /// Number of the last one that replaces what is not free any more.
    pub narrows: i64,
}

static NOWHERE: BTreeSet<String> = BTreeSet::new();
/// The rule of something that no change has given one: the default.
static EVERYWHERE: Audience = Audience {
    only: false,
    groups: BTreeSet::new(),
    locations: BTreeSet::new(),
    but: BTreeSet::new(),
};

impl Network {
    pub async fn load_in(conn: &mut SqliteConnection, site: &str) -> Result<Self, DbError> {
        let office = get_in(conn, site).await?.ok_or(DbError::NotFound)?;
        let mut things = things_in(conn, site).await?;
        // Fields that are free are written down once, at the content type.
        let of: HashMap<String, String> = sqlx::query_as::<_, (String, String)>(
            "SELECT t.id, i.collection_id FROM brand_things t JOIN items i ON i.id = t.id
             WHERE t.site_id = ? AND t.kind = 'entry'",
        )
        .bind(site)
        .fetch_all(&mut *conn)
        .await?
        .into_iter()
        .collect();
        let rules: HashMap<String, Vec<String>> = things
            .iter()
            .filter(|thing| thing.kind == "type")
            .map(|thing| (thing.id.clone(), thing.rules.fields.clone()))
            .collect();
        for thing in things.iter_mut().filter(|thing| thing.kind == "entry") {
            let fields = of.get(&thing.id).and_then(|of| rules.get(of));
            thing.rules.fields = fields.cloned().unwrap_or_default();
        }
        let shared: HashMap<String, (Sharing, Rules)> = things
            .iter()
            .map(|thing| (thing.id.clone(), (thing.sharing, thing.rules.clone())))
            .collect();
        for thing in &mut things {
            let of = thing.original.as_ref().and_then(|of| shared.get(of));
            if let Some((sharing, rules)) = of {
                (thing.sharing, thing.rules) = (*sharing, rules.clone());
            }
        }
        let locations = locations_in(conn, site).await?;
        let members = members_in(conn, site).await?;
        let mut changes = changes_in(conn, site, i64::MAX).await?;
        changes.retain(|change| change.taken_back_at.is_none());
        changes.reverse();
        let at: HashMap<&str, usize> = changes
            .iter()
            .enumerate()
            .map(|(at, change)| (change.id.as_str(), at))
            .collect();
        let rows: Vec<ChangeLayerRow> = sqlx::query_as(
            "SELECT t.change_id, t.thing_id, t.hash, t.audience_json, t.gone, t.replaces
             FROM brand_changes c JOIN brand_change_things t ON t.change_id = c.id
             WHERE c.site_id = ? AND c.taken_back_at IS NULL ORDER BY c.n",
        )
        .bind(site)
        .fetch_all(conn)
        .await?;
        let mut layers: HashMap<String, Vec<(usize, Layer)>> = HashMap::new();
        for (change, thing, hash, audience, gone, replaces) in rows {
            let layer = read_layer((thing.clone(), hash, audience, gone, replaces))?;
            layers
                .entry(thing)
                .or_default()
                .push((at[change.as_str()], layer));
        }
        Ok(Self {
            office,
            things: things
                .into_iter()
                .map(|thing| (thing.id.clone(), thing))
                .collect(),
            locations,
            members,
            changes,
            layers,
        })
    }

    pub fn groups_of(&self, location: &str) -> &BTreeSet<String> {
        self.members.get(location).unwrap_or(&NOWHERE)
    }

    /// Whether a change counts for a location at this moment.
    fn counts(&self, change: &Change, location: &Location, now: i64) -> bool {
        let clock = || location.zone().local_ms(now);
        change
            .reach
            .includes(&location.id, self.groups_of(&location.id))
            && change.starts.as_ref().is_none_or(|from| clock() >= *from)
            && change.ends.as_ref().is_none_or(|to| clock() < *to)
    }

    /// The one whose rule counts for a thing: a translation goes with its original.
    pub fn original<'a>(&'a self, thing: &'a str) -> &'a str {
        let known = self.things.get(thing);
        known
            .and_then(|known| known.original.as_deref())
            .unwrap_or(thing)
    }

    /// Where a thing is, for one location: the newest rule that reaches it.
    pub fn audience(&self, thing: &str, location: &Location, now: i64) -> &Audience {
        let thing = self.original(thing);
        let layers = self.layers.get(thing).into_iter().flatten().rev();
        layers
            .filter(|(_, layer)| layer.audience.is_some())
            .find(|(at, _)| self.counts(&self.changes[*at], location, now))
            .and_then(|(_, layer)| layer.audience.as_ref())
            .unwrap_or(&EVERYWHERE)
    }

    /// The rule that a new one starts from: what was last said about a thing.
    pub fn rule(&self, thing: &str) -> Audience {
        let thing = self.original(thing);
        let layers = self.layers.get(thing).into_iter().flatten().rev();
        layers
            .filter_map(|(_, layer)| layer.audience.clone())
            .next()
            .unwrap_or_default()
    }

    /// What a thing says at a location, wherever it is switched on.
    pub fn content(&self, thing: &str, location: &Location, now: i64) -> Option<&str> {
        let layers = self.layers.get(thing).into_iter().flatten().rev();
        layers
            .filter(|(_, layer)| layer.gone || layer.hash.is_some())
            .find(|(at, _)| self.counts(&self.changes[*at], location, now))
            .and_then(|(_, layer)| layer.hash.as_deref())
    }

    /// The last thing that was sent of it to anybody.
    pub fn newest(&self, thing: &str) -> Option<&Layer> {
        let layers = self.layers.get(thing)?.iter().rev();
        layers
            .map(|(_, layer)| layer)
            .find(|layer| layer.gone || layer.hash.is_some())
    }

    /// When the content of a thing went out last, to anybody.
    pub fn last_sent(&self, thing: &str) -> Option<i64> {
        let layers = self.layers.get(thing)?.iter().rev();
        let (at, _) = layers.into_iter().find(|(_, layer)| layer.hash.is_some())?;
        Some(self.changes[*at].created_at)
    }

    /// What locations have only because of this change: the thing, what it says,
    /// and at how many of them.
    pub fn only_from(mut self, change: &str, now: i64) -> Vec<(String, String, usize)> {
        let Some(at) = self.changes.iter().position(|one| one.id == change) else {
            return Vec::new();
        };
        let who = self.reached(&self.changes[at].reach);
        // Everything else is the same with it and without it. A translation goes
        // where its original goes.
        let says = |thing: &str| {
            let layers = self.layers.get(thing);
            layers.is_some_and(|layers| layers.iter().any(|(of, _)| *of == at))
        };
        let touched: Vec<String> = (self.things.keys())
            .filter(|id| says(id) || says(self.original(id)))
            .cloned()
            .collect();
        let here = |all: &Self| -> Vec<BTreeMap<String, String>> {
            let there = all.locations.iter().filter(|one| who.contains(&one.id));
            there
                .map(|one| {
                    let list = touched.iter().filter_map(|id| all.listed(id, one, now));
                    list.map(|one| (one.thing.id.clone(), one.hash.to_owned()))
                        .collect()
                })
                .collect()
        };
        let before = here(&self);
        // For nobody, which is the same as if it was not there.
        self.changes[at].reach = Audience {
            only: true,
            ..Audience::default()
        };
        let after = here(&self);
        let mut out: BTreeMap<String, (String, usize)> = BTreeMap::new();
        for (before, after) in before.into_iter().zip(after) {
            for (thing, hash) in before {
                if !after.contains_key(&thing) {
                    out.entry(thing).or_insert((hash, 0)).1 += 1;
                }
            }
        }
        out.into_iter()
            .map(|(thing, (hash, count))| (thing, hash, count))
            .collect()
    }

    pub fn list_for<'a>(&'a self, location: &Location, now: i64) -> Vec<Listed<'a>> {
        let all = self.things.keys();
        all.filter_map(|id| self.listed(id, location, now))
            .collect()
    }

    /// One thing as a location should have it, if it should.
    fn listed<'a>(&'a self, id: &str, location: &Location, now: i64) -> Option<Listed<'a>> {
        let thing = self.things.get(id)?;
        let hash = self.content(id, location, now)?;
        let rule = self.audience(id, location, now);
        if !rule.includes(&location.id, self.groups_of(&location.id)) {
            return None;
        }
        // One that says nothing new is for what is not free any more.
        let last = |says: bool| {
            let layers = self.layers.get(id).into_iter().flatten();
            let layers = layers.filter(|(at, layer)| {
                layer.replaces
                    && layer.hash.is_some() == says
                    && self.counts(&self.changes[*at], location, now)
            });
            layers.map(|(at, _)| self.changes[*at].n).max().unwrap_or(0)
        };
        Some(Listed {
            thing,
            hash,
            replaces: last(true),
            narrows: last(false),
        })
    }

    /// Everybody whom a change with this reach is for.
    pub fn reached(&self, reach: &Audience) -> BTreeSet<String> {
        let there = self.locations.iter().filter(|one| one.state != "left");
        there
            .filter(|one| reach.includes(&one.id, self.groups_of(&one.id)))
            .map(|one| one.id.clone())
            .collect()
    }

    /// Changes begin and end on the clock of each location. Those for whom that
    /// happened since they asked last, and the next moment after `now`.
    pub fn moments(&self, now: i64) -> (BTreeSet<String>, Option<i64>) {
        let (mut passed, mut next) = (BTreeSet::new(), None::<i64>);
        let timed = self.changes.iter();
        let timed: Vec<&Change> = timed
            .filter(|change| change.starts.is_some() || change.ends.is_some())
            .collect();
        if timed.is_empty() {
            return (passed, next);
        }
        for location in self.locations.iter().filter(|one| one.state == "joined") {
            let zone = location.zone();
            let since = location.contact_at.unwrap_or(0);
            for change in &timed {
                if !change
                    .reach
                    .includes(&location.id, self.groups_of(&location.id))
                {
                    continue;
                }
                let both = change.starts.iter().chain(&change.ends);
                for at in both.filter_map(|local| zone.moment(local)) {
                    if at > now {
                        next = Some(next.map_or(at, |next| next.min(at)));
                    } else if at > since && location.due_at.is_none() {
                        passed.insert(location.id.clone());
                    }
                }
            }
        }
        (passed, next)
    }
}

// ---- News ----------------------------------------------------------------

/// Sites with locations that wait for word, or with changes that have a time.
pub async fn busy_in(conn: &mut SqliteConnection) -> Result<Vec<String>, DbError> {
    Ok(sqlx::query_scalar(concat!(
        "SELECT site_id FROM brand_changes
         WHERE taken_back_at IS NULL AND (starts IS NOT NULL OR ends IS NOT NULL) AND ",
        on!(),
        " GROUP BY site_id",
    ))
    .fetch_all(conn)
    .await?)
}

/// The moment has come for these to ask again.
pub async fn wake_in(conn: &mut SqliteConnection, who: &BTreeSet<String>) -> Result<(), DbError> {
    mark_in(conn, who, None).await
}

/// Those to tell now, and when the next one is due.
pub async fn due_in(
    conn: &mut SqliteConnection,
    now: i64,
    but: &BTreeSet<String>,
    limit: i64,
) -> Result<(Vec<Location>, Option<i64>), DbError> {
    let busy = serde_json::to_string(but)?;
    let sql = format!(
        "{LOCATION} WHERE due_at <= ? AND id NOT IN (SELECT value FROM json_each(?)) AND {}
         ORDER BY due_at LIMIT ?",
        on!()
    );
    let due = sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(now)
        .bind(&busy)
        .bind(limit)
        .fetch_all(&mut *conn)
        .await?;
    let next: Option<i64> = sqlx::query_scalar(concat!(
        "SELECT min(due_at) FROM brand_locations
         WHERE due_at IS NOT NULL AND id NOT IN (SELECT value FROM json_each(?)) AND ",
        on!()
    ))
    .bind(&busy)
    .fetch_one(conn)
    .await?;
    Ok((due, next))
}

/// How it went to tell a location. Once told, it is told again until it asked.
pub async fn told_in(
    conn: &mut SqliteConnection,
    location: &Location,
    trouble: Option<&str>,
) -> Result<(), DbError> {
    let now = now_ms();
    let step = usize::try_from(location.tries).unwrap_or(0);
    let mut wait = 1000 * AGAIN_SECS[step.min(AGAIN_SECS.len() - 1)];
    if trouble.is_none() {
        // It is fetching. Only if nothing comes of it, it hears again.
        wait = wait.max(120_000);
    } else if now - location.contact_at.unwrap_or(0) > LONG_AGO_MS {
        wait = 86_400_000;
    }
    // Not when it asked in the meantime.
    sqlx::query(
        "UPDATE brand_locations SET tries = tries + 1, due_at = ?, trouble = ?
         WHERE id = ? AND due_at IS NOT NULL AND contact_at IS ?",
    )
    .bind(now + wait)
    .bind(trouble)
    .bind(&location.id)
    .bind(location.contact_at)
    .execute(conn)
    .await?;
    Ok(())
}

/// What a location says when it asks, and that it did.
pub struct Asked<'a> {
    pub address: &'a str,
    pub version: &'a str,
    pub zone: &'a str,
    /// Number of the last list it read, which can be higher than ours after a
    /// backup was put in place here.
    pub seen: i64,
    pub has_news: i64,
    pub report: &'a Report,
}

/// Returns the number of the list it gets now.
pub async fn asked_in(
    conn: &mut SqliteConnection,
    id: &str,
    asked: &Asked<'_>,
) -> Result<i64, DbError> {
    Ok(sqlx::query_scalar(
        "UPDATE brand_locations SET contact_at = ?1, address = ?2, version = ?3, zone = ?4,
             seq = max(seq, ?5) + 1, has_news = min(max(has_news, ?6), news), report_json = ?7,
             tries = 0, due_at = NULL, trouble = NULL
         WHERE id = ?8 RETURNING seq",
    )
    .bind(now_ms())
    .bind(asked.address)
    .bind(asked.version)
    .bind(asked.zone)
    .bind(asked.seen)
    .bind(asked.has_news)
    .bind(serde_json::to_string(asked.report)?)
    .bind(id)
    .fetch_one(conn)
    .await?)
}

/// What a location has in place now.
pub async fn heard_in(
    conn: &mut SqliteConnection,
    id: &str,
    has_news: i64,
    report: &Report,
) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE brand_locations SET has_news = min(max(has_news, ?), news), report_json = ?
         WHERE id = ?",
    )
    .bind(has_news)
    .bind(serde_json::to_string(report)?)
    .bind(id)
    .execute(conn)
    .await?;
    Ok(())
}

// ---- What locations ask for and add --------------------------------------

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Request {
    pub id: String,
    pub location_id: String,
    pub kind: String,
    pub thing_id: String,
    pub reason: String,
    pub day: Option<String>,
    pub hash: Option<String>,
    pub state: String,
    pub answer: String,
    pub created_at: i64,
    pub due_at: Option<i64>,
    pub decided_at: Option<i64>,
}

const REQUEST: &str = "SELECT id, location_id, kind, thing_id, reason, day, hash, state, answer,
    created_at, due_at, decided_at FROM brand_requests";

/// Open ones first, and of the others the last hundred.
pub async fn requests_in(
    conn: &mut SqliteConnection,
    site: &str,
    location: Option<&str>,
) -> Result<Vec<Request>, DbError> {
    let sql = format!(
        "{REQUEST} WHERE site_id = ?1 AND (?2 IS NULL OR location_id = ?2)
         ORDER BY state <> 'open', created_at DESC, id LIMIT 500"
    );
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(site)
        .bind(location)
        .fetch_all(conn)
        .await?)
}

/// How many wait for an answer, and how many of them are about what a location wrote.
pub async fn open_requests_in(
    conn: &mut SqliteConnection,
    site: &str,
) -> Result<(i64, i64), DbError> {
    Ok(sqlx::query_as(
        "SELECT count(*), count(*) FILTER (WHERE kind = 'content')
         FROM brand_requests WHERE site_id = ? AND state = 'open'",
    )
    .bind(site)
    .fetch_one(conn)
    .await?)
}

pub async fn request_in(
    conn: &mut SqliteConnection,
    site: &str,
    id: &str,
) -> Result<Request, DbError> {
    let sql = format!("{REQUEST} WHERE site_id = ? AND id = ?");
    sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(site)
        .bind(id)
        .fetch_optional(conn)
        .await?
        .ok_or(DbError::NotFound)
}

/// Ask, in place of what the location asked for before about the same thing.
pub async fn ask_in(
    conn: &mut SqliteConnection,
    site: &str,
    request: &Request,
) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE brand_requests SET state = 'over'
         WHERE location_id = ? AND thing_id = ? AND state IN ('open', 'due')",
    )
    .bind(&request.location_id)
    .bind(&request.thing_id)
    .execute(&mut *conn)
    .await?;
    let open: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM brand_requests WHERE location_id = ? AND state = 'open'",
    )
    .bind(&request.location_id)
    .fetch_one(&mut *conn)
    .await?;
    if open >= 200 {
        return Err(DbError::Refused {
            field: "request",
            message: "Head office has 200 requests of this location to answer first.".into(),
        });
    }
    sqlx::query(
        "INSERT INTO brand_requests (id, site_id, location_id, kind, thing_id, reason, day, hash, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&request.id)
    .bind(site)
    .bind(&request.location_id)
    .bind(&request.kind)
    .bind(&request.thing_id)
    .bind(&request.reason)
    .bind(&request.day)
    .bind(&request.hash)
    .bind(now_ms())
    .execute(&mut *conn)
    .await?;
    // Old answers are no archive.
    sqlx::query(
        "DELETE FROM brand_requests WHERE state NOT IN ('open', 'due') AND site_id = ?1 AND id NOT IN
             (SELECT id FROM brand_requests WHERE site_id = ?1 AND state NOT IN ('open', 'due')
              ORDER BY created_at DESC LIMIT 1000)",
    )
    .bind(site)
    .execute(conn)
    .await?;
    Ok(())
}

pub async fn answer_in(
    conn: &mut SqliteConnection,
    id: &str,
    (state, answer): (&str, &str),
    by: Option<&str>,
) -> Result<(), DbError> {
    let done = sqlx::query(
        "UPDATE brand_requests SET state = ?, answer = ?, decided_at = ?, decided_by = coalesce(?, decided_by), due_at = NULL
         WHERE id = ? AND state IN ('open', 'due')",
    )
    .bind(state)
    .bind(answer)
    .bind(now_ms())
    .bind(by)
    .bind(id)
    .execute(conn)
    .await?;
    match done.rows_affected() {
        0 => Err(DbError::NotFound),
        _ => Ok(()),
    }
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Addition {
    #[sqlx(rename = "location_id")]
    pub location: String,
    #[sqlx(rename = "thing_id")]
    pub thing: String,
    pub title: String,
    pub hash: String,
}

pub async fn additions_in(
    conn: &mut SqliteConnection,
    site: &str,
) -> Result<Vec<Addition>, DbError> {
    Ok(sqlx::query_as(
        "SELECT a.location_id, a.thing_id, a.title, a.hash FROM brand_additions a
         JOIN brand_locations l ON l.id = a.location_id WHERE l.site_id = ?
         ORDER BY l.name COLLATE NOCASE, a.title",
    )
    .bind(site)
    .fetch_all(conn)
    .await?)
}

/// Agree to it, for later.
pub async fn agree_in(
    conn: &mut SqliteConnection,
    id: &str,
    due: i64,
    by: Option<&str>,
) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE brand_requests SET state = 'due', due_at = ?, decided_by = ?
         WHERE id = ? AND state = 'open'",
    )
    .bind(due)
    .bind(by)
    .bind(id)
    .execute(conn)
    .await?;
    Ok(())
}

/// Requests that were agreed to for a day, those whose day has come first, and
/// when the next one is.
pub async fn agreed_in(
    conn: &mut SqliteConnection,
    now: i64,
) -> Result<(Vec<(String, Request)>, Option<i64>), DbError> {
    let sites: Vec<(String, String)> = sqlx::query_as(concat!(
        "SELECT site_id, id FROM brand_requests WHERE state = 'due' AND due_at <= ? AND ",
        on!()
    ))
    .bind(now)
    .fetch_all(&mut *conn)
    .await?;
    let mut all = Vec::new();
    for (site, id) in sites {
        let one = request_in(conn, &site, &id).await?;
        all.push((site, one));
    }
    let next = sqlx::query_scalar(
        "SELECT min(due_at) FROM brand_requests WHERE state = 'due' AND due_at > ?",
    )
    .bind(now)
    .fetch_one(conn)
    .await?;
    Ok((all, next))
}

/// All that a location added, in place of what it said before.
pub async fn set_additions_in(
    conn: &mut SqliteConnection,
    location: &str,
    all: &[(String, String, String)],
) -> Result<(), DbError> {
    sqlx::query("DELETE FROM brand_additions WHERE location_id = ?")
        .bind(location)
        .execute(&mut *conn)
        .await?;
    for (thing, title, body) in all {
        let hash = write_down_in(conn, body).await?;
        sqlx::query(
            "INSERT INTO brand_additions (location_id, thing_id, title, hash) VALUES (?, ?, ?, ?)
             ON CONFLICT DO NOTHING",
        )
        .bind(location)
        .bind(thing)
        .bind(title)
        .bind(hash)
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// Whether a text of values is one that can be stored.
#[must_use]
pub fn values_ok(values: &Value) -> bool {
    values.as_object().is_some_and(|all| {
        all.len() <= 60
            && all.iter().all(|(key, value)| {
                gesso_core::values::is_key(key)
                    && value.as_str().is_some_and(|text| {
                        text.len() <= gesso_core::values::MAX_VALUE
                            && !text.chars().any(|c| c.is_control() || "<>".contains(c))
                    })
            })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn office() -> Office {
        Office {
            site_id: "s".into(),
            brand_id: "b".into(),
            name: String::new(),
            public_key: String::new(),
            sealed_key: String::new(),
            own_updates: true,
            keys_json: "[]".into(),
        }
    }

    fn location(id: &str, zone: &str) -> Location {
        Location {
            id: id.into(),
            site_id: "s".into(),
            name: id.into(),
            state: "joined".into(),
            address: None,
            trusted: false,
            zone: zone.into(),
            values_json: "{}".into(),
            version: None,
            contact_at: Some(0),
            seq: 0,
            news: 1,
            has_news: 1,
            tries: 0,
            due_at: None,
            trouble: None,
            report_json: "{}".into(),
            code_until: None,
        }
    }

    fn change(n: i64, reach: Audience, time: [Option<&str>; 2]) -> Change {
        let [starts, ends] = time.map(|one| one.map(str::to_owned));
        Change {
            id: n.to_string(),
            n,
            title: String::new(),
            created_at: 0,
            by: None,
            reach,
            starts,
            ends,
            taken_back_at: None,
            taken_back_n: None,
        }
    }

    fn at(utc: &str) -> i64 {
        Zone::of(Some("UTC")).moment(utc).unwrap()
    }

    #[test]
    fn a_change_begins_and_ends_on_the_clock_of_each_location() {
        let texas = Audience {
            only: true,
            groups: BTreeSet::from(["texas".to_owned()]),
            ..Audience::default()
        };
        let day = [Some("2027-03-01T08:00"), Some("2027-03-02T08:00")];
        let layer = |hash: &str| Layer {
            thing: "page".into(),
            hash: Some(hash.into()),
            ..Layer::default()
        };
        let network = Network {
            office: office(),
            things: BTreeMap::new(),
            locations: vec![
                location("tokyo", "Asia/Tokyo"),
                location("austin", "America/Chicago"),
            ],
            members: HashMap::from([("austin".to_owned(), BTreeSet::from(["texas".to_owned()]))]),
            changes: vec![
                change(1, Audience::default(), [None, None]),
                change(2, Audience::default(), day),
                change(3, texas, [None, None]),
            ],
            layers: HashMap::from([(
                "page".to_owned(),
                vec![(0, layer("always")), (1, layer("one day"))],
            )]),
        };
        let [tokyo, austin] = &network.locations[..] else {
            panic!("two");
        };
        let says = |who, when| network.content("page", who, at(when)).unwrap();
        // 08:00 in Tokyo is 23:00 of the day before at Greenwich.
        assert_eq!(says(tokyo, "2027-02-28T22:59"), "always");
        assert_eq!(says(tokyo, "2027-02-28T23:00"), "one day");
        assert_eq!(says(austin, "2027-02-28T23:00"), "always");
        assert_eq!(says(austin, "2027-03-01T14:00"), "one day");
        assert_eq!(says(tokyo, "2027-03-01T23:00"), "always");

        let (passed, next) = network.moments(at("2027-02-28T23:00"));
        assert_eq!(passed, BTreeSet::from(["tokyo".to_owned()]));
        assert_eq!(next, Some(at("2027-03-01T14:00")));
        let (_, next) = network.moments(at("2027-03-03T00:00"));
        assert_eq!(next, None, "nothing is planned for ever");
        assert_eq!(
            network.reached(&network.changes[2].reach),
            BTreeSet::from(["austin".to_owned()])
        );
    }

    /// Only what a change touches is looked at, and that gives the same as to
    /// look at everything, with the change and without it.
    #[test]
    fn what_goes_with_a_change_is_the_same_as_looking_at_everything() {
        let mut seed = 7_u64;
        let mut roll = move |sides: u64| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % sides
        };
        let mut went = 0;
        for _ in 0..300 {
            let locations: Vec<Location> =
                (0..5).map(|n| location(&format!("l{n}"), "UTC")).collect();
            let some = |names: &str, roll: &mut dyn FnMut(u64) -> u64| -> BTreeSet<String> {
                let all = (0..5).filter(|_| roll(3) == 0);
                all.map(|n| format!("{names}{n}")).collect()
            };
            let rule = |roll: &mut dyn FnMut(u64) -> u64| Audience {
                only: roll(2) == 0,
                groups: some("g", roll),
                locations: some("l", roll),
                but: some("l", roll),
            };
            // The last three are translations of the first three.
            let things: BTreeMap<String, Thing> = (0..9)
                .map(|n| {
                    let thing = Thing {
                        id: format!("t{n}"),
                        kind: "entry".into(),
                        sharing: Sharing::Fixed,
                        rules: Rules::default(),
                        dropped: false,
                        original: (n > 5).then(|| format!("t{}", n - 6)),
                    };
                    (thing.id.clone(), thing)
                })
                .collect();
            let changes: Vec<Change> = (1..7)
                .map(|n| change(n, rule(&mut roll), [None, None]))
                .collect();
            let mut layers: HashMap<String, Vec<(usize, Layer)>> = HashMap::new();
            for at in 0..changes.len() {
                for thing in things.keys() {
                    if roll(3) > 0 {
                        continue;
                    }
                    let what = roll(4);
                    let layer = Layer {
                        thing: thing.clone(),
                        hash: (what < 2).then(|| format!("{thing} {at}")),
                        audience: (what == 1 || what == 2).then(|| rule(&mut roll)),
                        gone: what == 3,
                        replaces: roll(2) == 0,
                    };
                    layers.entry(thing.clone()).or_default().push((at, layer));
                }
            }
            let members = (locations.iter()).map(|one| (one.id.clone(), some("g", &mut roll)));
            let members = members.collect();
            let network = |changes: &[Change]| Network {
                office: office(),
                things: things.clone(),
                locations: locations.clone(),
                members: HashMap::clone(&members),
                changes: changes.to_vec(),
                layers: layers.clone(),
            };
            for at in 0..changes.len() {
                let mut without = changes.clone();
                without[at].reach = Audience {
                    only: true,
                    ..Audience::default()
                };
                let (with, without) = (network(&changes), network(&without));
                let mut want: BTreeMap<String, (String, usize)> = BTreeMap::new();
                for one in &locations {
                    let left: BTreeSet<&str> = without
                        .list_for(one, 0)
                        .iter()
                        .map(|l| l.thing.id.as_str())
                        .collect();
                    for had in with.list_for(one, 0) {
                        if !left.contains(had.thing.id.as_str()) {
                            want.entry(had.thing.id.clone())
                                .or_insert((had.hash.to_owned(), 0))
                                .1 += 1;
                        }
                    }
                }
                let want: Vec<_> = want
                    .into_iter()
                    .map(|(thing, (hash, count))| (thing, hash, count))
                    .collect();
                went += want.len();
                assert_eq!(network(&changes).only_from(&changes[at].id, 0), want);
            }
        }
        assert!(went > 500, "{went}");
    }
}
