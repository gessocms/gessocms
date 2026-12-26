//! Head office in the editor: its locations, what it shares, and one click that
//! sends a change to all of them.

use super::sign::{self, Invitation};
use super::thing::{self, What, Written};
use super::{is_on, need_on, notes, seal, Asked};
use crate::auth::AuthUser;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use crate::policy::Bypass;
use axum::extract::{Path, State};
use axum::routing::{delete, get, post, put};
use axum::{Extension, Json, Router};
use gesso_core::content::{new_id, part_slug, Target, TargetKind};
use gesso_core::roles::Permission;
use gesso_core::values::{is_key, Filler, Values, MAX_KEY};
use gesso_core::zone::Zone;
use gesso_db::brand::office::{self, Change, Layer, Location, Network, Office, Request, Thing};
use gesso_db::brand::{Audience, Rules, Sharing};
use gesso_db::{audit, collections, translations, DbError};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sqlx::SqliteConnection;
use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;

/// How long an invitation counts.
const INVITED_MS: i64 = 7 * 86_400_000;
const MAX_LOCATIONS: usize = 2000;

pub(super) fn router() -> Router<AppState> {
    Router::new()
        .route("/sites/{site_id}/brand", get(overview))
        .route("/sites/{site_id}/brand/office", put(set_office))
        .route(
            "/sites/{site_id}/brand/locations",
            get(list_locations).put(put_locations),
        )
        .route("/sites/{site_id}/brand/locations/{id}", delete(remove))
        .route("/sites/{site_id}/brand/locations/{id}/invite", post(invite))
        .route("/sites/{site_id}/brand/shared", get(shared))
        .route("/sites/{site_id}/brand/shared/{id}", put(share))
        .route(
            "/sites/{site_id}/brand/changes",
            get(list_changes).post(send),
        )
        .route("/sites/{site_id}/brand/changes/check", post(check))
        .route("/sites/{site_id}/brand/changes/{id}/reach", put(widen))
        .route(
            "/sites/{site_id}/brand/changes/{id}/back",
            get(before_back).post(take_back),
        )
        .route("/sites/{site_id}/brand/changes/{id}/again", post(again))
        .route("/sites/{site_id}/brand/services", get(services).put(switch))
        .route(
            "/sites/{site_id}/brand/requests",
            get(requests).post(answer),
        )
        .route(
            "/sites/{site_id}/brand/additions",
            get(additions).post(use_for_all),
        )
}

pub(super) const NEED: Permission = Permission::ManageSettings;

/// The first of every write here.
async fn begin(state: &AppState, user: &AuthUser, site: &str) -> Res<gesso_db::Tx> {
    user.require(NEED)?;
    let mut tx = user.begin(&state.pool).await?;
    need_on(&mut tx, site).await?;
    Ok(tx)
}

async fn reading(
    state: &AppState,
    user: &AuthUser,
    site: &str,
) -> Res<sqlx::pool::PoolConnection<sqlx::Sqlite>> {
    user.require(NEED)?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    need_on(&mut conn, site).await?;
    Ok(conn)
}

async fn note_in(
    conn: &mut SqliteConnection,
    user: Option<(&AuthUser, IpAddr)>,
    (event, subject): (&str, &str),
    detail: &str,
) -> Result<(), DbError> {
    let who = user.map(|(user, _)| user.0.user_id.as_str());
    let ip = user.map(|(_, ip)| ip.to_string());
    audit::record(
        &mut *conn,
        event,
        who,
        Some(subject),
        ip.as_deref(),
        Some(detail),
    )
    .await
}

async fn commit(tx: gesso_db::Tx) -> Res<()> {
    Ok(tx.commit().await.map_err(DbError::from)?)
}

// ---- The brand -----------------------------------------------------------

/// Which of the two this website is, if any.
async fn overview(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(site): Path<String>,
) -> Res<Json<Value>> {
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    if !is_on(&mut conn, &site).await? {
        return Ok(Json(json!({ "on": false })));
    }
    let manages = user.can(NEED);
    let office = office::get_in(&mut conn, &site).await?;
    let office = match office {
        Some(office) => Some(json!({
            "name": office.name,
            "ownUpdates": office.own_updates,
            "keys": office.keys(),
        })),
        None => None,
    };
    let home = super::home::status_in(&mut conn, &site).await?;
    Ok(Json(
        json!({ "on": true, "office": office, "home": home, "manages": manages }),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct OfficeBody {
    name: String,
    own_updates: bool,
    /// Absent: as they are.
    keys: Option<Vec<String>>,
}
impl WireBody for OfficeBody {
    const MAX_BYTES: usize = 16 * 1024;
    fn validate(&self) -> Res<()> {
        name_ok("name", &self.name)?;
        let keys = self.keys.iter().flatten();
        if let Some(bad) = keys.clone().find(|key| !is_key(key)) {
            let why = format!("\"{bad}\" has to be small letters, digits and _, up to {MAX_KEY}.");
            return Err(Fail::field("keys", why));
        }
        match keys.count() <= 60 {
            true => Ok(()),
            false => Err(Fail::field("keys", "Use up to 60 values.")),
        }
    }
}

fn name_ok(field: &'static str, name: &str) -> Res<()> {
    let count = name.trim().chars().count();
    match (1..=100).contains(&count) && !name.chars().any(char::is_control) {
        true => Ok(()),
        false => Err(Fail::field(field, "Use 1 to 100 characters.")),
    }
}

async fn set_office(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(site): Path<String>,
    Wire(body): Wire<OfficeBody>,
) -> Res<Json<Value>> {
    let mut tx = begin(&state, &user, &site).await?;
    let name = body.name.trim();
    let event = match office::get_in(&mut tx, &site).await? {
        Some(office) => {
            let mut keys = body.keys.unwrap_or_else(|| office.keys());
            let mut seen = BTreeSet::new();
            keys.retain(|key| seen.insert(key.clone()));
            let names = gesso_db::locations::names_of_in(&mut tx, &site, None).await?;
            let known = office.keys();
            let twice = |key: &&String| names.contains(*key) && !known.contains(key);
            if let Some(key) = keys.iter().find(twice) {
                let why = format!("The locations in this website have a field \"{key}\". Give the value another name.");
                return Err(Fail::field("keys", why));
            }
            office::set_in(&mut tx, &site, name, body.own_updates, &keys).await?;
            let everybody = joined_in(&mut tx, &site).await?;
            office::tell_in(&mut tx, &site, &everybody).await?;
            "brand.changed"
        }
        None => {
            if gesso_db::brand::home::get_in(&mut tx, &site)
                .await?
                .is_some()
            {
                return Err(ApiError::conflict(
                    "This website belongs to a head office. Leave it first.",
                )
                .into());
            }
            let brand = new_id();
            let (public, secret) = sign::new_keys().ok_or_else(ApiError::internal)?;
            let sealed = seal(state.secret.as_ref(), &brand, &secret)?;
            let office = office::new(&site, brand, name.to_owned(), (public, sealed));
            office::open_in(&mut tx, &office).await?;
            // A name in braces can mean only one thing on a website.
            gesso_db::locations::keep_names_in(&mut tx, &site).await?;
            "brand.opened"
        }
    };
    note_in(&mut tx, Some((&user, ip)), (event, &site), name).await?;
    commit(tx).await?;
    Ok(Json(json!({})))
}

async fn joined_in(conn: &mut SqliteConnection, site: &str) -> Result<BTreeSet<String>, DbError> {
    let all = office::locations_in(conn, site).await?.into_iter();
    Ok(all
        .filter(|one| one.state == "joined")
        .map(|one| one.id)
        .collect())
}

async fn office_in(conn: &mut SqliteConnection, site: &str) -> Res<Office> {
    let office = office::get_in(conn, site).await?;
    Ok(office.ok_or_else(ApiError::not_found)?)
}

// ---- Locations -----------------------------------------------------------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LocationOut {
    id: String,
    name: String,
    state: String,
    address: Option<String>,
    groups: Vec<String>,
    values: Values,
    trusted: bool,
    zone: String,
    version: Option<String>,
    contact_at: Option<i64>,
    /// `live`, `waits` for a click there, `behind`, `trouble` or `silent`.
    standing: &'static str,
    trouble: Option<String>,
    own: usize,
    code_until: Option<i64>,
}

fn standing(one: &Location) -> &'static str {
    let report = one.report();
    match () {
        () if one.state != "joined" => "none",
        () if one.trouble.is_some() => "silent",
        () if !report.troubles.is_empty() => "trouble",
        () if report.waits => "waits",
        () if one.has_news < one.news => "behind",
        () => "live",
    }
}

async fn list_locations(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(site): Path<String>,
) -> Res<Json<Value>> {
    let mut conn = reading(&state, &user, &site).await?;
    let office = office_in(&mut conn, &site).await?;
    let groups = office::groups_in(&mut conn, &site).await?;
    let members = office::members_in(&mut conn, &site).await?;
    let mut out = Vec::new();
    for one in office::locations_in(&mut conn, &site).await? {
        let of = members.get(&one.id);
        let of = groups
            .iter()
            .filter(|group| of.is_some_and(|of| of.contains(&group.id)));
        let report = one.report();
        let values = one.values(&office);
        let trouble = match (&one.trouble, report.troubles.first()) {
            (Some(why), _) => Some(why.clone()),
            (None, Some((id, why))) if id.is_empty() => Some(why.clone()),
            (None, Some((id, why))) => {
                let title: String = titles_in(&mut conn, &site, std::slice::from_ref(id))
                    .await?
                    .remove(id)
                    .unwrap_or_default();
                Some(format!("{title}: {why}"))
            }
            _ => None,
        };
        out.push(LocationOut {
            standing: standing(&one),
            groups: of.map(|group| group.name.clone()).collect(),
            values,
            trusted: one.trusted,
            zone: one.zone,
            version: one.version,
            contact_at: one.contact_at,
            trouble,
            own: report.own.len(),
            code_until: one.code_until,
            id: one.id,
            name: one.name,
            state: one.state,
            address: one.address,
        });
    }
    Ok(Json(
        json!({ "locations": out, "groups": groups, "keys": office.keys() }),
    ))
}

/// The titles of things, as they are here now.
async fn titles_in(
    conn: &mut SqliteConnection,
    site: &str,
    ids: &[String],
) -> Result<BTreeMap<String, String>, DbError> {
    let mut all = BTreeMap::new();
    for thing in office::things_in(conn, site).await? {
        if ids.contains(&thing.id) {
            if let Some(written) = thing::any_in(conn, site, &thing.kind, &thing.id).await? {
                all.insert(thing.id, written.title);
            }
        }
    }
    Ok(all)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LocationsBody {
    locations: Vec<LocationIn>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LocationIn {
    /// Absent for a new one. In a table from a file they are known by name.
    id: Option<String>,
    name: String,
    groups: Option<Vec<String>>,
    #[serde(default)]
    values: Map<String, Value>,
    trusted: Option<bool>,
    /// Its time zone, for as long as it has not joined.
    zone: Option<String>,
}

impl WireBody for LocationsBody {
    const MAX_BYTES: usize = 4 * 1024 * 1024;
    fn validate(&self) -> Res<()> {
        if !(1..=MAX_LOCATIONS).contains(&self.locations.len()) {
            return Err(Fail::field("locations", "Use 1 to 2000 locations."));
        }
        for one in &self.locations {
            name_ok("name", &one.name)?;
            for group in one.groups.iter().flatten() {
                name_ok("groups", group)?;
            }
            if let Some(zone) = one.zone.as_ref().filter(|zone| Zone::named(zone).is_none()) {
                let why = format!("“{zone}” is not a time zone. Write one like America/Chicago.");
                return Err(Fail::field("zone", why));
            }
            if !office::values_ok(&Value::Object(one.values.clone())) {
                let why = format!(
                    "A value of {} is too long or has signs that no text has.",
                    one.name
                );
                return Err(Fail::field("values", why));
            }
        }
        Ok(())
    }
}

/// One location or a whole table. New ones get an invitation.
async fn put_locations(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(site): Path<String>,
    Wire(body): Wire<LocationsBody>,
) -> Res<Json<Value>> {
    let mut tx = begin(&state, &user, &site).await?;
    let office = office_in(&mut tx, &site).await?;
    let mut have = office::locations_in(&mut tx, &site).await?;
    let (mut invitations, mut tell) = (Vec::new(), BTreeSet::new());
    let count = body.locations.len();
    for one in body.locations {
        let name = one.name.trim();
        let at = have.iter().position(|known| match &one.id {
            Some(id) => known.id == *id,
            None => known.name.eq_ignore_ascii_case(name) && known.state != "left",
        });
        let location = match at {
            Some(at) => have.swap_remove(at),
            None if one.id.is_some() => return Err(ApiError::not_found().into()),
            None => {
                if have.len() >= MAX_LOCATIONS {
                    return Err(Fail::field(
                        "locations",
                        "There are 2000 locations already.",
                    ));
                }
                let id = new_id();
                let invitation = invite_in(&mut tx, &state, &office, (&id, name)).await?;
                invitations.push(json!({ "id": id, "name": name, "invitation": invitation }));
                office::location_in(&mut tx, &site, &id).await?
            }
        };
        let mut values: Values = serde_json::from_str(&location.values_json).unwrap_or_default();
        for (key, value) in one.values {
            let value = value.as_str().unwrap_or_default().trim().to_owned();
            values.insert(key, value);
        }
        let next = Location {
            name: name.to_owned(),
            trusted: one.trusted.unwrap_or(location.trusted),
            ..location.clone()
        };
        office::describe_in(&mut tx, &next, &values).await?;
        if let Some(zone) = one.zone.as_deref().and_then(Zone::named) {
            office::set_zone_in(&mut tx, &location.id, &zone).await?;
        }
        if let Some(groups) = &one.groups {
            let groups: Vec<String> = groups.iter().map(|name| name.trim().to_owned()).collect();
            office::put_into_in(&mut tx, &site, &location.id, &groups).await?;
        }
        tell.insert(location.id.clone());
    }
    office::tell_in(&mut tx, &site, &tell).await?;
    let detail = format!("{count} locations");
    note_in(
        &mut tx,
        Some((&user, ip)),
        ("brand.locations", &site),
        &detail,
    )
    .await?;
    commit(tx).await?;
    Ok(Json(json!({ "invitations": invitations })))
}

async fn invite_in(
    conn: &mut SqliteConnection,
    state: &AppState,
    office: &Office,
    (id, name): (&str, &str),
) -> Res<String> {
    let code = sign::secret().ok_or_else(ApiError::internal)?;
    let until = gesso_db::now_ms() + INVITED_MS;
    // Until somebody says otherwise, a new location is where head office is.
    let zone = gesso_db::sites::zone_in(conn, &office.site_id).await?;
    let code_hash = sign::hash(&code);
    let place = (id, name);
    office::invite_in(conn, &office.site_id, place, (&code_hash, until), &zone).await?;
    let invitation = Invitation {
        address: state.origin.to_string(),
        brand: office.name.clone(),
        code,
        key: office.public_key.clone(),
    };
    Ok(invitation.write())
}

async fn invite(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path((site, id)): Path<(String, String)>,
) -> Res<Json<Value>> {
    let mut tx = begin(&state, &user, &site).await?;
    let office = office_in(&mut tx, &site).await?;
    let location = office::location_in(&mut tx, &site, &id).await?;
    let invitation = invite_in(&mut tx, &state, &office, (&id, &location.name)).await?;
    note_in(
        &mut tx,
        Some((&user, ip)),
        ("brand.invited", &id),
        &location.name,
    )
    .await?;
    commit(tx).await?;
    Ok(Json(json!({ "invitation": invitation })))
}

/// The website of the location keeps running and gets nothing any more.
async fn remove(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path((site, id)): Path<(String, String)>,
) -> Res<Json<Value>> {
    let mut tx = begin(&state, &user, &site).await?;
    let location = office::location_in(&mut tx, &site, &id).await?;
    office::forget_in(&mut tx, &site, &id).await?;
    note_in(
        &mut tx,
        Some((&user, ip)),
        ("brand.removed", &id),
        &location.name,
    )
    .await?;
    commit(tx).await?;
    Ok(Json(json!({})))
}

// ---- What is shared ------------------------------------------------------

/// Something here that locations have or could have.
struct Found {
    thing: Thing,
    shared: bool,
    written: Option<Written>,
    body: String,
    /// `new`, `changed`, `same` or `gone`, against what was sent last.
    state: &'static str,
}

/// The translations of something, which go wherever it goes.
async fn translated_in(conn: &mut SqliteConnection, id: &str) -> Result<Vec<String>, DbError> {
    let all = translations::group_in(conn, id).await?.into_iter();
    let of = all.filter(|one| one.original.as_deref() == Some(id));
    Ok(of.map(|one| one.target.id).collect())
}

/// Everything that is shared, with the entries of shared content types and
/// with translations.
async fn found_in(
    conn: &mut SqliteConnection,
    site: &str,
    network: &Network,
    but: Option<&BTreeSet<String>>,
) -> Result<Vec<Found>, DbError> {
    let all = network.things.values().filter(|thing| !thing.dropped);
    let mut all: Vec<Thing> = all.cloned().collect();
    let types: Vec<Thing> = all
        .iter()
        .filter(|one| one.kind == "type")
        .cloned()
        .collect();
    for of in types {
        let ids: Vec<String> = sqlx::query_scalar(
            "SELECT id FROM items WHERE collection_id = ? AND deleted_at IS NULL
             ORDER BY position, id",
        )
        .bind(&of.id)
        .fetch_all(&mut *conn)
        .await?;
        for id in ids {
            all.retain(|one| one.id != id);
            all.push(Thing {
                id,
                kind: "entry".into(),
                sharing: Sharing::Fixed,
                rules: Rules {
                    fields: of.rules.fields.clone(),
                    ..Rules::default()
                },
                dropped: false,
                original: None,
            });
        }
    }
    for of in all.clone() {
        for id in translated_in(conn, &of.id).await? {
            let there = all.iter().position(|one| one.id == id);
            let one = Thing {
                original: Some(of.id.clone()),
                id,
                ..of.clone()
            };
            match there {
                Some(at) => all[at] = one,
                None => all.push(one),
            }
        }
    }
    let mut out = Vec::new();
    for thing in all {
        if but.is_some_and(|only| !only.contains(&thing.id)) {
            continue;
        }
        let written = thing::any_in(conn, site, &thing.kind, &thing.id).await?;
        let body = match &written {
            Some(written) => serde_json::to_string(written)?,
            None => String::new(),
        };
        let last = network.newest(&thing.id);
        let state = match (&written, last) {
            (None, Some(last)) if last.gone => continue,
            (None, None) => continue,
            (None, Some(_)) => "gone",
            (Some(_), None) => "new",
            (Some(_), Some(last)) if last.gone => "new",
            (Some(_), Some(last)) if last.hash.as_ref() == Some(&office::hash(&body)) => "same",
            (Some(_), Some(_)) => "changed",
        };
        out.push(Found {
            shared: true,
            thing,
            written,
            body,
            state,
        });
    }
    Ok(out)
}

/// What could be shared as well.
async fn others_in(
    conn: &mut SqliteConnection,
    site: &str,
    network: &Network,
) -> Result<Vec<(String, String, String)>, DbError> {
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT id, iif(page_kind = 'item_template', 'layout', page_kind) AS kind, title FROM pages
          WHERE site_id = ?1 AND deleted_at IS NULL AND page_kind IN ('page', 'part', 'item_template')
            AND id NOT IN (SELECT target_id FROM translations
                           WHERE site_id = ?1 AND original_id IS NOT NULL)
         UNION ALL SELECT id, 'type', name FROM collections WHERE site_id = ?1
         UNION ALL SELECT id, 'form', title FROM forms WHERE site_id = ?1
         UNION ALL SELECT ?1, 'look', '' ORDER BY 2, 3",
    )
    .bind(site)
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .filter(|(id, ..)| network.things.get(id).is_none_or(|thing| thing.dropped))
        .collect())
}

fn lang_of(one: &Found) -> Option<&str> {
    let says = one.written.as_ref()?.says.as_ref()?;
    Some(&says.lang)
}

async fn shared(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(site): Path<String>,
) -> Res<Json<Value>> {
    let mut conn = reading(&state, &user, &site).await?;
    office_in(&mut conn, &site).await?;
    let network = Network::load_in(&mut conn, &site).await?;
    let found = found_in(&mut conn, &site, &network, None).await?;
    let own = own_in(&mut conn, &site, &network).await?;
    let mut out = Vec::new();
    for one in found {
        let title = match &one.written {
            Some(written) => written.title.clone(),
            None => match network
                .newest(&one.thing.id)
                .and_then(|last| last.hash.as_deref())
            {
                Some(hash) => super::door::title_in(&mut conn, hash).await?,
                None => String::new(),
            },
        };
        let of = one
            .written
            .as_ref()
            .and_then(|written| match &written.what {
                What::Entry { of, .. } | What::Layout { of, .. } => Some(of.clone()),
                _ => None,
            });
        let lang = lang_of(&one);
        let fields = match &one.written.as_ref().map(|written| &written.what) {
            Some(What::Type { fields, .. }) => fields
                .iter()
                .map(|field| json!({ "key": field.key, "name": field.name }))
                .collect(),
            _ => Vec::new(),
        };
        out.push(json!({
            "id": one.thing.id, "kind": one.thing.kind, "title": title, "of": of,
            "original": one.thing.original, "lang": lang,
            "sharing": one.thing.sharing, "rules": one.thing.rules, "state": one.state,
            "fields": fields, "audience": network.rule(&one.thing.id),
            "own": own.get(&one.thing.id),
        }));
    }
    let others: Vec<Value> = others_in(&mut conn, &site, &network)
        .await?
        .into_iter()
        .map(|(id, kind, title)| json!({ "id": id, "kind": kind, "title": title }))
        .collect();
    Ok(Json(json!({ "shared": out, "others": others })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ShareBody {
    kind: String,
    /// `null`: it is not shared any more. Locations keep it until the next
    /// change goes out.
    sharing: Option<Sharing>,
    #[serde(default)]
    rules: Rules,
    /// What becomes of the words of locations that are not free any more. Whoever
    /// does not say it is asked.
    own: Option<OwnWords>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum OwnWords {
    /// They stay until a change replaces them.
    Keep,
    /// What head office has takes their place now.
    Replace,
}
impl WireBody for ShareBody {
    const MAX_BYTES: usize = 16 * 1024;
    fn validate(&self) -> Res<()> {
        let known =
            ["page", "part", "layout", "type", "form", "look"].contains(&self.kind.as_str());
        let own = self.sharing != Some(Sharing::Own) || self.kind == "part";
        let blocks = self.rules.blocks.iter().flatten();
        let blocks = blocks.clone().count() <= 100 && blocks.clone().all(|kind| kind.len() <= 60);
        match known && own && blocks && self.rules.fields.len() <= 100 {
            true => Ok(()),
            false => Err(ApiError::bad_request("invalid").into()),
        }
    }
}

async fn share(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path((site, id)): Path<(String, String)>,
    Wire(body): Wire<ShareBody>,
) -> Res<Json<Value>> {
    let mut tx = begin(&state, &user, &site).await?;
    office_in(&mut tx, &site).await?;
    let written = thing::any_in(&mut tx, &site, &body.kind, &id).await?;
    let title = written.as_ref().map(|written| written.title.clone());
    match body.sharing {
        Some(sharing) => {
            let fits = written.is_some_and(|written| written.what.kind() == body.kind);
            if !fits || (body.kind == "look" && id != site) {
                return Err(ApiError::not_found().into());
            }
            let thing = Thing {
                id: id.clone(),
                kind: body.kind,
                sharing,
                rules: body.rules,
                dropped: false,
                original: None,
            };
            let network = Network::load_in(&mut tx, &site).await?;
            let had = network.things.get(&id).filter(|had| !had.dropped);
            let own = match had.is_some_and(|had| allows_less(had, &thing)) {
                true => own_in(&mut tx, &site, &network).await?.remove(&id),
                false => None,
            };
            if let (Some(names), None) = (&own, body.own) {
                let title = title.clone().unwrap_or_default();
                return Err(own_words(&title, names));
            }
            office::share_in(&mut tx, &site, &thing).await?;
            if own.is_some() && body.own == Some(OwnWords::Replace) {
                let mut all = with_entries_in(&mut tx, &site, &thing.kind, &id).await?;
                all.retain(|id| network.newest(id).is_some_and(|last| !last.gone));
                let layers = all.into_iter().map(|thing| Layer {
                    thing,
                    replaces: true,
                    ..Layer::default()
                });
                let title = title.clone().unwrap_or_default();
                let everywhere = Audience::default();
                let layers = layers.collect();
                send_in(&mut tx, &network, Some(&user), title, everywhere, layers).await?;
            }
            // What is free there changes at once; what it says does not.
            let everybody = joined_in(&mut tx, &site).await?;
            office::tell_in(&mut tx, &site, &everybody).await?;
        }
        None => {
            let network = Network::load_in(&mut tx, &site).await?;
            // The entries of a content type go with it.
            let mut all = with_entries_in(&mut tx, &site, &body.kind, &id).await?;
            // Also those that are in the trash by now.
            let known = network.things.values();
            let with = known.filter(|one| one.original.as_ref().is_some_and(|of| all.contains(of)));
            let with: Vec<String> = with.map(|one| one.id.clone()).collect();
            all.extend(with);
            all.sort_unstable();
            all.dedup();
            let was_sent = |id: &String| network.newest(id).is_some_and(|last| !last.gone);
            let gone = all.iter().filter(|id| was_sent(id)).map(|id| Layer {
                thing: id.clone(),
                gone: true,
                ..Layer::default()
            });
            let gone: Vec<Layer> = gone.collect();
            if !gone.is_empty() {
                let title = title.clone().unwrap_or_default();
                send_in(
                    &mut tx,
                    &network,
                    Some(&user),
                    title,
                    Audience::default(),
                    gone,
                )
                .await?;
            }
            for id in all {
                office::unshare_in(&mut tx, &site, &id, was_sent(&id)).await?;
            }
        }
    }
    note_in(
        &mut tx,
        Some((&user, ip)),
        ("brand.shared", &id),
        &title.unwrap_or_default(),
    )
    .await?;
    commit(tx).await?;
    Ok(Json(json!({})))
}

/// Something by its id, the entries of a content type, and their translations.
async fn with_entries_in(
    conn: &mut SqliteConnection,
    site: &str,
    kind: &str,
    id: &str,
) -> Result<Vec<String>, DbError> {
    let mut all = vec![id.to_owned()];
    if kind == "type" {
        let entries = entries_of_in(conn, site, id).await?;
        all.extend(entries.into_iter().map(|(id, _)| id));
    }
    for id in all.clone() {
        all.extend(translated_in(conn, &id).await?);
    }
    Ok(all)
}

/// Whether locations can write less than before.
fn allows_less(had: &Thing, now: &Thing) -> bool {
    let fixed = had.sharing != Sharing::Fixed && now.sharing == Sharing::Fixed;
    let fields = &now.rules.fields;
    fixed || had.rules.fields.iter().any(|field| !fields.contains(field))
}

/// The names of the locations that wrote something of their own there, for each
/// thing. What stands in an entry also counts for its content type.
async fn own_in(
    conn: &mut SqliteConnection,
    site: &str,
    network: &Network,
) -> Result<BTreeMap<String, Vec<String>>, DbError> {
    let of: BTreeMap<String, String> = sqlx::query_as::<_, (String, String)>(
        "SELECT i.id, i.collection_id FROM items i JOIN collections c ON c.id = i.collection_id
         WHERE c.site_id = ?1 AND i.id IN (SELECT id FROM brand_things WHERE site_id = ?1)",
    )
    .bind(site)
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .collect();
    let added = office::additions_in(conn, site).await?;
    let mut all: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for location in network.locations.iter().filter(|one| one.state == "joined") {
        let report = location.report();
        let added = added.iter().filter(|add| add.location == location.id);
        let mut things: BTreeSet<&str> = added.map(|add| add.thing.as_str()).collect();
        things.extend(report.own.iter().map(|id| network.original(id)));
        things.extend(
            report
                .own
                .iter()
                .filter_map(|id| Some(of.get(id)?.as_str())),
        );
        for thing in things {
            let names = all.entry(thing.to_owned()).or_default();
            names.push(location.name.clone());
        }
    }
    Ok(all)
}

fn own_words(title: &str, names: &[String]) -> Fail {
    let who = match names {
        [one] => one.clone(),
        [first, second] => format!("{first} and {second}"),
        [first, second, rest @ ..] => format!("{first}, {second} and {} more", rest.len()),
        [] => String::new(),
    };
    let message = format!(
        "{who} wrote something of their own in “{title}”. Say whether that stays until you replace it, or goes now."
    );
    Fail::Body(
        axum::http::StatusCode::CONFLICT,
        Box::new(json!({ "error": "own_words", "names": names, "message": message })),
    )
}

// ---- Changes -------------------------------------------------------------

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChangeBody {
    #[serde(default)]
    title: String,
    /// What goes along. A content type takes its entries with it.
    things: Vec<String>,
    /// Those of them that put an own version of a location aside.
    #[serde(default)]
    replaces: BTreeSet<String>,
    #[serde(default)]
    reach: Audience,
    starts: Option<String>,
    ends: Option<String>,
    /// The tokens of the check for drafts in which others wrote something.
    #[serde(default)]
    seen: BTreeMap<String, String>,
}
impl WireBody for ChangeBody {
    const MAX_BYTES: usize = 1024 * 1024;
    fn validate(&self) -> Res<()> {
        if self.title.chars().count() > 200 {
            return Err(Fail::field("title", "Use up to 200 characters."));
        }
        let zone = gesso_core::zone::Zone::default();
        for (field, at) in [("starts", &self.starts), ("ends", &self.ends)] {
            if at
                .as_ref()
                .is_some_and(|at| at.len() != 16 || zone.moment(at).is_none())
            {
                return Err(Fail::field(field, "This is not a day and a time."));
            }
        }
        match (&self.starts, &self.ends) {
            (Some(from), Some(to)) if from >= to => {
                Err(Fail::field("ends", "It has to end after it starts."))
            }
            _ => Ok(()),
        }
    }
}

/// A change before it is sent, and all there is to know about it.
struct Ready {
    layers: Vec<Layer>,
    bodies: Vec<String>,
    /// Things that come along because others cannot be without them.
    new: Vec<Thing>,
    /// Drafts that go out with it.
    drafts: Vec<notes::Draft>,
    about: Value,
}

async fn ready_in(
    conn: &mut SqliteConnection,
    (user, site): (&AuthUser, &str),
    network: &Network,
    body: &ChangeBody,
) -> Res<Ready> {
    let mut chosen: BTreeSet<String> = body.things.iter().cloned().collect();
    let mut found: BTreeMap<String, Found> = BTreeMap::new();
    let mut new: Vec<Thing> = Vec::new();
    for one in found_in(conn, site, network, None).await? {
        found.insert(one.thing.id.clone(), one);
    }
    // A content type takes along what changed of its entries.
    let entries: Vec<String> = found
        .values()
        .filter(|one| one.state != "same")
        .filter(|one| match &one.written {
            _ if one
                .thing
                .original
                .as_ref()
                .is_some_and(|of| chosen.contains(of)) =>
            {
                true
            }
            Some(Written {
                what: What::Entry { of, .. },
                ..
            }) => chosen.contains(of),
            _ => {
                let part = one.thing.kind == "entry" || one.thing.original.is_some();
                one.state == "gone" && part
            }
        })
        .map(|one| one.thing.id.clone())
        .collect();
    chosen.extend(entries);
    // And everything takes along what it cannot be without.
    let mut look: Vec<String> = chosen.iter().cloned().collect();
    while let Some(id) = look.pop() {
        let Some(written) = found.get(&id).and_then(|one| one.written.as_ref()) else {
            continue;
        };
        let (mut ids, slugs) = thing::needs(written);
        ids.extend(translated_in(conn, &id).await?);
        for slug in slugs {
            if let Some(of) = collections::by_slug_in(conn, site, &slug).await? {
                ids.insert(of.id);
            }
        }
        for id in ids {
            let known = found.get(&id);
            if known.is_some_and(|one| one.shared && one.state != "new") || chosen.contains(&id) {
                continue;
            }
            if known.is_none() {
                let Some(written) = whatever_in(conn, site, &id).await? else {
                    continue;
                };
                let thing = Thing {
                    id: id.clone(),
                    kind: written.what.kind().to_owned(),
                    sharing: Sharing::Fixed,
                    rules: Rules::default(),
                    dropped: false,
                    original: written.says.as_ref().map(|says| says.of.clone()),
                };
                new.push(thing.clone());
                let body = serde_json::to_string(&written).map_err(DbError::from)?;
                let one = Found {
                    thing,
                    shared: false,
                    written: Some(written),
                    body,
                    state: "new",
                };
                found.insert(id.clone(), one);
                // Its entries are part of it.
                if let Some(Found {
                    thing: Thing { kind, .. },
                    ..
                }) = found.get(&id)
                {
                    if kind == "type" {
                        let more = entries_of_in(conn, site, &id).await?;
                        for (id, one) in more {
                            chosen.insert(id.clone());
                            look.push(id.clone());
                            found.insert(id, one);
                        }
                    }
                }
            }
            chosen.insert(id.clone());
            look.push(id);
        }
    }
    let mut layers = Vec::new();
    let mut bodies = Vec::new();
    let mut about = Vec::new();
    let mut drafts = Vec::new();
    let mut notes = notes::Notes::of(conn, site).await?;
    let (keys, mut used, mut unknown) = (network.office.keys(), BTreeSet::new(), BTreeSet::new());
    let nobody: Values = keys
        .iter()
        .map(|key| (key.clone(), String::new()))
        .collect();
    for id in &chosen {
        let one = found.get(id).ok_or_else(ApiError::not_found)?;
        if one.body.len() > thing::MAX_THING {
            let title = one.written.as_ref().map_or("", |written| &written.title);
            return Err(Fail::field(
                "things",
                format!("\"{title}\" is too large to be shared."),
            ));
        }
        let replaces = body.replaces.contains(id);
        if one.state == "same" && !replaces && !body.things.contains(id) {
            continue;
        }
        if let Some(written) = &one.written {
            let names = thing::own_names_in(conn, site, written).await?;
            let (mine, strange) = keys_of(written, &nobody);
            used.extend(mine.difference(&names).cloned());
            unknown.extend(strange.difference(&names).cloned());
        }
        let title = match &one.written {
            Some(written) => written.title.clone(),
            None => {
                let last = network.newest(id).and_then(|last| last.hash.clone());
                super::door::title_in(conn, &last.unwrap_or_default()).await?
            }
        };
        // Those that nobody chose to share have no row yet.
        if one.shared && one.thing.original.is_some() && one.state == "new" {
            new.push(one.thing.clone());
        }
        let mut says = json!({
            "id": id, "kind": one.thing.kind, "title": title, "state": one.state, "along": !body.things.contains(id),
        });
        if let Some(written) = one.written.as_ref().filter(|_| one.state != "same") {
            notes.read_in(conn, written).await?;
            let last = network.last_sent(id);
            if let Some(draft) = notes::draft_in(conn, user, written, last).await? {
                says["by"] = json!(draft.by);
                says["review"] = json!(draft.review);
                says["seen"] = json!(draft.token);
                drafts.push(draft);
            }
        }
        about.push(says);
        layers.push(Layer {
            thing: id.clone(),
            hash: one.written.is_some().then(|| office::hash(&one.body)),
            audience: None,
            gone: one.written.is_none(),
            replaces,
        });
        if one.written.is_some() {
            bodies.push(one.body.clone());
        }
    }
    let reached = network.reached(&body.reach);
    let sent: BTreeSet<&str> = layers.iter().map(|layer| layer.thing.as_str()).collect();
    let places = lost_places_in(conn, network, &layers, &found).await?;
    let added = office::additions_in(conn, site).await?;
    let mut locations = Vec::new();
    for one in network
        .locations
        .iter()
        .filter(|one| reached.contains(&one.id))
    {
        let values = one.values(&network.office);
        let missing: Vec<&String> = used
            .iter()
            .filter(|key| values.get(*key).is_none_or(String::is_empty))
            .collect();
        let report = one.report();
        let own: Vec<&String> = report
            .own
            .iter()
            .filter(|id| sent.contains(id.as_str()))
            .collect();
        let lose: Vec<&str> = added
            .iter()
            .filter(|add| add.location == one.id && places.contains(&add.thing))
            .map(|add| add.title.as_str())
            .collect();
        locations.push(json!({
            "id": one.id, "name": one.name, "state": one.state, "missing": missing,
            "own": own, "places": lose, "silent": one.trouble.is_some(),
        }));
    }
    let about = json!({
        "things": about, "locations": locations, "unknown": unknown, "count": reached.len(),
        "samples": notes.samples, "links": notes.links,
        "clocks": notes::clocks(network, &reached, body.starts.as_deref()),
    });
    Ok(Ready {
        layers,
        bodies,
        new,
        drafts,
        about,
    })
}

/// The values that stand in a thing, and those that look like one but are not.
fn keys_of(written: &Written, known: &Values) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut copy = written.clone();
    let filled = thing::fill(&mut copy, known, &[]);
    let text = serde_json::to_string(&written.what).unwrap_or_default();
    // Of a document in JSON, only what stands in its texts counts.
    let mut filler = Filler::new(known);
    if let Ok(mut value) = serde_json::from_str::<Value>(&text) {
        filler.json(&mut value);
        let mut strange = BTreeSet::new();
        strange_in(&value, known, &mut strange);
        let mut used = filler.used;
        used.extend(filled.missing);
        return (used, strange);
    }
    (filled.missing.into_iter().collect(), BTreeSet::new())
}

fn strange_in(value: &Value, known: &Values, out: &mut BTreeSet<String>) {
    match value {
        Value::String(text) => {
            let keys = gesso_core::values::keys_in(text);
            out.extend(
                keys.filter(|key| !known.contains_key(*key))
                    .map(str::to_owned),
            );
        }
        Value::Array(all) => all.iter().for_each(|one| strange_in(one, known, out)),
        Value::Object(all) => all.values().for_each(|one| strange_in(one, known, out)),
        _ => {}
    }
}

/// Something by its id, whatever it is.
async fn whatever_in(
    conn: &mut SqliteConnection,
    site: &str,
    id: &str,
) -> Result<Option<Written>, DbError> {
    if let Some(page) = thing::page_in(conn, site, id).await? {
        return Ok(Some(page));
    }
    if let Some(of) = thing::type_in(conn, site, id).await? {
        return Ok(Some(of));
    }
    if let Some(form) = thing::form_in(conn, site, id).await? {
        return Ok(Some(form));
    }
    thing::entry_in(conn, id).await
}

async fn entries_of_in(
    conn: &mut SqliteConnection,
    site: &str,
    of: &str,
) -> Result<Vec<(String, Found)>, DbError> {
    let ids: Vec<String> =
        sqlx::query_scalar("SELECT id FROM items WHERE collection_id = ? AND deleted_at IS NULL")
            .bind(of)
            .fetch_all(&mut *conn)
            .await?;
    let mut all = Vec::new();
    for id in ids {
        let Some(written) = thing::any_in(conn, site, "entry", &id).await? else {
            continue;
        };
        let thing = Thing {
            id: id.clone(),
            kind: "entry".into(),
            sharing: Sharing::Fixed,
            rules: Rules::default(),
            dropped: false,
            original: written.says.as_ref().map(|says| says.of.clone()),
        };
        let body = serde_json::to_string(&written)?;
        all.push((
            id,
            Found {
                thing,
                shared: false,
                written: Some(written),
                body,
                state: "new",
            },
        ));
    }
    Ok(all)
}

/// Places for the sections of a location that stood on a page and do not any
/// more, neither there nor on another shared page.
async fn lost_places_in(
    conn: &mut SqliteConnection,
    network: &Network,
    layers: &[Layer],
    found: &BTreeMap<String, Found>,
) -> Result<BTreeSet<String>, DbError> {
    let mut before = BTreeSet::new();
    for layer in layers {
        let last = network
            .newest(&layer.thing)
            .and_then(|last| last.hash.clone());
        let body = office::body_in(conn, &last.unwrap_or_default()).await?;
        if let Some(Ok(written)) = body.map(|body| serde_json::from_str::<Written>(&body)) {
            before.extend(thing::needs(&written).0);
        }
    }
    let mut now = BTreeSet::new();
    for one in found.values() {
        now.extend(
            one.written
                .iter()
                .flat_map(|written| thing::needs(written).0),
        );
    }
    let own = |id: &String| {
        network
            .things
            .get(id)
            .is_some_and(|thing| thing.sharing == Sharing::Own)
    };
    let gone = layers
        .iter()
        .filter(|layer| layer.gone)
        .map(|layer| layer.thing.clone());
    let lost = before
        .into_iter()
        .filter(|id| !now.contains(id))
        .chain(gone);
    Ok(lost.filter(own).collect())
}

async fn check(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(site): Path<String>,
    Wire(body): Wire<ChangeBody>,
) -> Res<Json<Value>> {
    let mut conn = reading(&state, &user, &site).await?;
    let network = Network::load_in(&mut conn, &site).await?;
    Ok(Json(
        ready_in(&mut conn, (&user, &site), &network, &body)
            .await?
            .about,
    ))
}

async fn send(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path(site): Path<String>,
    Wire(body): Wire<ChangeBody>,
) -> Res<Json<Value>> {
    let mut tx = begin(&state, &user, &site).await?;
    let network = Network::load_in(&mut tx, &site).await?;
    let ready = ready_in(&mut tx, (&user, &site), &network, &body).await?;
    if ready.layers.is_empty() {
        return Err(Fail::field(
            "things",
            "Nothing of this is new. Choose something that you changed.",
        ));
    }
    notes::admit_in(&mut tx, &user, &bypass, (&ready.drafts, &body.seen)).await?;
    for text in &ready.bodies {
        office::write_down_in(&mut tx, text).await?;
    }
    for thing in &ready.new {
        office::share_in(&mut tx, &site, thing).await?;
    }
    // Every entry has a row of its own, to be switched on and off.
    for one in ready.about["things"].as_array().into_iter().flatten() {
        if one["kind"] == "entry" {
            let id = one["id"].as_str().unwrap_or_default().to_owned();
            office::share_entry_in(&mut tx, &site, &id).await?;
        }
    }
    let title = match body.title.trim() {
        "" => {
            let first = ready.about["things"].as_array().and_then(|all| {
                all.iter()
                    .find(|one| one["along"] == false)
                    .or_else(|| all.first())
            });
            let title = first
                .and_then(|one| one["title"].as_str())
                .unwrap_or_default();
            match ready.layers.len() {
                1 => title.to_owned(),
                n => format!("{title} + {}", n - 1),
            }
        }
        title => title.to_owned(),
    };
    let change = Change {
        starts: body.starts,
        ends: body.ends,
        ..blank(title.clone(), body.reach)
    };
    let who = network.reached(&change.reach);
    let by = Some(user.0.user_id.as_str());
    let change = office::send_in(&mut tx, &site, change, by, &ready.layers, &who).await?;
    note_in(
        &mut tx,
        Some((&user, ip)),
        ("brand.sent", &change.id),
        &title,
    )
    .await?;
    commit(tx).await?;
    Ok(Json(json!({ "id": change.id, "count": who.len() })))
}

fn blank(title: String, reach: Audience) -> Change {
    Change {
        id: new_id(),
        n: 0,
        title,
        created_at: 0,
        by: None,
        reach,
        starts: None,
        ends: None,
        taken_back_at: None,
        taken_back_n: None,
    }
}

async fn send_in(
    conn: &mut SqliteConnection,
    network: &Network,
    user: Option<&AuthUser>,
    title: String,
    reach: Audience,
    layers: Vec<Layer>,
) -> Result<Change, DbError> {
    let who = network.reached(&reach);
    let by = user.map(|user| user.0.user_id.as_str());
    let site = network.office.site_id.as_str();
    office::send_in(conn, site, blank(title, reach), by, &layers, &who).await
}

/// How far each change has come.
async fn list_changes(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(site): Path<String>,
) -> Res<Json<Value>> {
    let mut conn = reading(&state, &user, &site).await?;
    let network = Network::load_in(&mut conn, &site).await?;
    let now = gesso_db::now_ms();
    let mut out = Vec::new();
    for change in office::changes_in(&mut conn, &site, 50).await? {
        let things: BTreeSet<String> = office::layers_in(&mut conn, &change.id)
            .await?
            .into_iter()
            .map(|layer| layer.thing)
            .collect();
        let reached = network.reached(&change.reach);
        let n = change.taken_back_n.unwrap_or(change.n);
        let (mut live, mut open, mut last) = (0, Vec::new(), None::<i64>);
        for one in network
            .locations
            .iter()
            .filter(|one| reached.contains(&one.id))
        {
            let report = one.report();
            let failed = report
                .troubles
                .iter()
                .find(|(id, _)| match one.has_news >= n {
                    true => things.contains(id),
                    false => id.is_empty(),
                });
            let begins = change.starts.as_ref().and_then(|at| one.zone().moment(at));
            let (why, detail) = match () {
                () if one.state != "joined" => ("invited", None),
                () if begins.is_some_and(|at| at > now) => ("starts", None),
                () if failed.is_some() => ("trouble", failed.map(|(_, why)| why.clone())),
                () if one.has_news >= n => {
                    live += 1;
                    last = last.max(report.live_at);
                    continue;
                }
                () if one.trouble.is_some() => ("silent", one.trouble.clone()),
                () if report.waits => ("waits", None),
                () => ("behind", None),
            };
            open.push(json!({ "id": one.id, "name": one.name, "why": why, "detail": detail, "nextAt": one.due_at }));
        }
        out.push(json!({
            "id": change.id, "title": change.title, "createdAt": change.created_at, "by": change.by,
            "starts": change.starts, "ends": change.ends, "takenBackAt": change.taken_back_at,
            "all": change.reach.is_all(), "reach": change.reach, "count": reached.len(),
            "live": live, "open": open, "liveAt": last,
        }));
    }
    Ok(Json(json!({ "changes": out })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReachBody {
    reach: Audience,
}
impl WireBody for ReachBody {
    const MAX_BYTES: usize = 256 * 1024;
    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

/// First a few, then all.
async fn widen(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path((site, id)): Path<(String, String)>,
    Wire(body): Wire<ReachBody>,
) -> Res<Json<Value>> {
    let mut tx = begin(&state, &user, &site).await?;
    let network = Network::load_in(&mut tx, &site).await?;
    let change = network.changes.iter().find(|one| one.id == id);
    let change = change.ok_or_else(ApiError::not_found)?;
    let mut who = network.reached(&body.reach);
    who.extend(network.reached(&change.reach));
    office::widen_in(&mut tx, &site, &id, &body.reach, &who).await?;
    note_in(
        &mut tx,
        Some((&user, ip)),
        ("brand.widened", &id),
        &change.title,
    )
    .await?;
    commit(tx).await?;
    Ok(Json(json!({ "count": who.len() })))
}

/// What disappears from the websites when a change is taken back, because
/// nothing of it was there before.
async fn before_back(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path((site, id)): Path<(String, String)>,
) -> Res<Json<Value>> {
    let mut conn = reading(&state, &user, &site).await?;
    let network = Network::load_in(&mut conn, &site).await?;
    let goes = goes_in(&mut conn, network, &id).await?;
    Ok(Json(json!({ "goes": goes })))
}

async fn goes_in(conn: &mut SqliteConnection, network: Network, change: &str) -> Res<Vec<Value>> {
    if !network.changes.iter().any(|one| one.id == change) {
        return Err(ApiError::not_found().into());
    }
    let kinds: BTreeMap<String, String> = network
        .things
        .values()
        .map(|thing| (thing.id.clone(), thing.kind.clone()))
        .collect();
    let mut goes = Vec::new();
    for (thing, hash, count) in network.only_from(change, gesso_db::now_ms()) {
        let title = super::door::title_in(conn, &hash).await?;
        goes.push(json!({
            "id": thing, "kind": kinds.get(&thing), "title": title, "count": count,
        }));
    }
    Ok(goes)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BackBody {
    /// How many things disappear, as somebody was told.
    #[serde(default)]
    goes: usize,
}
impl WireBody for BackBody {
    const MAX_BYTES: usize = 1024;
    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

async fn take_back(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path((site, id)): Path<(String, String)>,
    Wire(body): Wire<BackBody>,
) -> Res<Json<Value>> {
    let mut tx = begin(&state, &user, &site).await?;
    let network = Network::load_in(&mut tx, &site).await?;
    let change = network.changes.iter().find(|one| one.id == id);
    let change = change.ok_or_else(ApiError::not_found)?.clone();
    let who = network.reached(&change.reach);
    let goes = goes_in(&mut tx, network, &id).await?;
    if goes.len() != body.goes {
        let titles: Vec<&str> = goes
            .iter()
            .filter_map(|one| one["title"].as_str())
            .collect();
        let message = format!(
            "This takes something off the websites that was not there before the change: {}. Look at it first.",
            titles.join(", ")
        );
        return Err(Fail::Body(
            axum::http::StatusCode::CONFLICT,
            Box::new(json!({ "error": "look_first", "goes": goes, "message": message })),
        ));
    }
    office::take_back_in(&mut tx, &site, &id, &who).await?;
    note_in(
        &mut tx,
        Some((&user, ip)),
        ("brand.taken_back", &id),
        &change.title,
    )
    .await?;
    commit(tx).await?;
    Ok(Json(json!({ "count": who.len() })))
}

/// A change that was taken back counts again, in its old place: what was sent
/// after it stays above it.
async fn again(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path((site, id)): Path<(String, String)>,
) -> Res<Json<Value>> {
    let mut tx = begin(&state, &user, &site).await?;
    let network = Network::load_in(&mut tx, &site).await?;
    let all = office::changes_in(&mut tx, &site, i64::MAX).await?;
    let change = all
        .into_iter()
        .find(|one| one.id == id && one.taken_back_at.is_some());
    let change = change.ok_or_else(ApiError::not_found)?;
    let who = network.reached(&change.reach);
    office::put_again_in(&mut tx, &site, &id, &who).await?;
    note_in(
        &mut tx,
        Some((&user, ip)),
        ("brand.sent", &id),
        &change.title,
    )
    .await?;
    commit(tx).await?;
    Ok(Json(json!({ "count": who.len() })))
}

// ---- Services with exceptions --------------------------------------------

/// Which entries are where. `on` has a 1 or a 0 for each location, in the order
/// of the list of locations.
async fn services(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(site): Path<String>,
) -> Res<Json<Value>> {
    let mut conn = reading(&state, &user, &site).await?;
    let network = Network::load_in(&mut conn, &site).await?;
    let now = gesso_db::now_ms();
    let mut types: BTreeMap<String, (String, Vec<Value>)> = BTreeMap::new();
    for one in found_in(&mut conn, &site, &network, None).await? {
        let Some(written) = &one.written else {
            continue;
        };
        match &written.what {
            What::Type { .. } => {
                types.entry(one.thing.id.clone()).or_default().0 = written.title.clone();
            }
            What::Entry { of, .. } if written.says.is_none() => {
                let on: String = network
                    .locations
                    .iter()
                    .map(|location| {
                        let rule = network.audience(&one.thing.id, location, now);
                        let on = rule.includes(&location.id, network.groups_of(&location.id));
                        if on {
                            '1'
                        } else {
                            '0'
                        }
                    })
                    .collect();
                types.entry(of.clone()).or_default().1.push(json!({
                    "id": one.thing.id, "title": written.title, "state": one.state,
                    "audience": network.rule(&one.thing.id), "on": on,
                }));
            }
            _ => {}
        }
    }
    let types: Vec<Value> = types
        .into_iter()
        .filter(|(_, (_, entries))| !entries.is_empty())
        .map(|(id, (name, entries))| json!({ "id": id, "name": name, "entries": entries }))
        .collect();
    let locations: Vec<Value> = network
        .locations
        .iter()
        .map(|one| {
            let groups = network.groups_of(&one.id);
            json!({ "id": one.id, "name": one.name, "state": one.state, "groups": groups })
        })
        .collect();
    let groups = office::groups_in(&mut conn, &site).await?;
    Ok(Json(
        json!({ "types": types, "locations": locations, "groups": groups }),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SwitchBody {
    /// Entries to switch, at these locations or by a rule of their own.
    entries: Vec<String>,
    #[serde(default)]
    locations: Vec<String>,
    on: Option<bool>,
    audience: Option<Audience>,
}
impl WireBody for SwitchBody {
    const MAX_BYTES: usize = 1024 * 1024;
    fn validate(&self) -> Res<()> {
        let one = self.audience.is_some() != (self.on.is_some() && !self.locations.is_empty());
        match one && (1..=500).contains(&self.entries.len()) {
            true => Ok(()),
            false => Err(ApiError::bad_request("invalid").into()),
        }
    }
}

async fn switch(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(site): Path<String>,
    Wire(body): Wire<SwitchBody>,
) -> Res<Json<Value>> {
    let mut tx = begin(&state, &user, &site).await?;
    let network = Network::load_in(&mut tx, &site).await?;
    let mut layers = Vec::new();
    for id in &body.entries {
        let id = network.original(id);
        office::share_entry_in(&mut tx, &site, id).await?;
        let audience = match (&body.audience, body.on) {
            (Some(audience), _) => audience.clone(),
            (None, on) => {
                let mut rule = network.rule(id);
                for location in &body.locations {
                    rule.switch(location, network.groups_of(location), on == Some(true));
                }
                rule
            }
        };
        layers.push(Layer {
            thing: id.to_owned(),
            audience: Some(audience),
            ..Layer::default()
        });
    }
    let mut title = Vec::new();
    for id in body.entries.iter().take(3) {
        title.extend(
            thing::entry_in(&mut tx, id)
                .await?
                .map(|written| written.title),
        );
    }
    let mut title = title.join(", ");
    if body.entries.len() > 3 {
        title = format!("{title} + {}", body.entries.len() - 3);
    }
    let change = send_in(
        &mut tx,
        &network,
        Some(&user),
        title.clone(),
        Audience::default(),
        layers,
    )
    .await?;
    note_in(
        &mut tx,
        Some((&user, ip)),
        ("brand.switched", &change.id),
        &title,
    )
    .await?;
    commit(tx).await?;
    Ok(Json(json!({ "id": change.id })))
}

// ---- The inbox -----------------------------------------------------------

async fn requests(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(site): Path<String>,
) -> Res<Json<Value>> {
    let mut conn = reading(&state, &user, &site).await?;
    let network = Network::load_in(&mut conn, &site).await?;
    let mut out = Vec::new();
    for one in office::requests_in(&mut conn, &site, None).await? {
        let location = network
            .locations
            .iter()
            .find(|known| known.id == one.location_id);
        let name = location
            .map(|location| location.name.clone())
            .unwrap_or_default();
        let hash = one.hash.clone();
        let says = match &hash {
            Some(hash) => words_in(&mut conn, hash).await?,
            None => String::new(),
        };
        let told: Asked = super::door::told(one, &network, &mut conn).await?;
        let mut told = serde_json::to_value(told).map_err(DbError::from)?;
        told["location"] = json!(name);
        told["says"] = json!(says);
        out.push(told);
    }
    Ok(Json(json!({ "requests": out })))
}

/// The words of a text that was kept, to read them.
async fn words_in(conn: &mut SqliteConnection, hash: &str) -> Result<String, DbError> {
    let body = office::body_in(conn, hash).await?.unwrap_or_default();
    let Ok(written) = serde_json::from_str::<Written>(&body) else {
        return Ok(String::new());
    };
    let (What::Page { tree, .. } | What::Part { tree } | What::Layout { tree, .. }) = &written.what
    else {
        return Ok(String::new());
    };
    let units = gesso_core::languages::units(tree);
    let words: Vec<String> = units
        .iter()
        .map(|unit| match unit.rich {
            true => gesso_core::content::value::plain_text(&unit.text),
            false => unit.text.clone(),
        })
        .collect();
    Ok(words.join("\n").chars().take(3000).collect())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AnswerBody {
    ids: Vec<String>,
    yes: bool,
    #[serde(default)]
    answer: String,
}
impl WireBody for AnswerBody {
    const MAX_BYTES: usize = 64 * 1024;
    fn validate(&self) -> Res<()> {
        if self.answer.chars().count() > 1000 {
            return Err(Fail::field("answer", "Use up to 1000 characters."));
        }
        match (1..=500).contains(&self.ids.len()) {
            true => Ok(()),
            false => Err(ApiError::bad_request("invalid").into()),
        }
    }
}

async fn answer(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(site): Path<String>,
    Wire(body): Wire<AnswerBody>,
) -> Res<Json<Value>> {
    let mut tx = begin(&state, &user, &site).await?;
    for id in &body.ids {
        answer_in(
            &mut tx,
            &site,
            id,
            (body.yes, body.answer.trim()),
            Some(&user),
        )
        .await?;
        let event = match body.yes {
            true => "brand.agreed",
            false => "brand.refused",
        };
        note_in(&mut tx, Some((&user, ip)), (event, id), body.answer.trim()).await?;
    }
    commit(tx).await?;
    Ok(Json(json!({})))
}

/// Answer one request, and do what it asks for: now, or on its day.
pub(super) async fn answer_in(
    conn: &mut SqliteConnection,
    site: &str,
    id: &str,
    (yes, answer): (bool, &str),
    user: Option<&AuthUser>,
) -> Res<()> {
    let one: Request = office::request_in(conn, site, id).await?;
    if !matches!(one.state.as_str(), "open" | "due") {
        return Err(ApiError::conflict("Somebody answered this already.").into());
    }
    let network = Network::load_in(conn, site).await?;
    let location = network
        .locations
        .iter()
        .find(|known| known.id == one.location_id);
    let location = location.ok_or_else(ApiError::not_found)?;
    let by = user.map(|user| user.0.user_id.as_str());
    let who = BTreeSet::from([location.id.clone()]);
    if yes && one.kind != "content" {
        let day = one.day.as_ref().filter(|_| one.state == "open");
        let due = day.and_then(|day| location.zone().moment(&format!("{day}T00:00")));
        if let Some(due) = due.filter(|due| *due > gesso_db::now_ms()) {
            office::agree_in(conn, id, due, by).await?;
            office::tell_in(conn, site, &who).await?;
            return Ok(());
        }
        let mut rule = network.rule(&one.thing_id);
        rule.switch(
            &location.id,
            network.groups_of(&location.id),
            one.kind == "on",
        );
        let last = network
            .newest(&one.thing_id)
            .and_then(|layer| layer.hash.clone());
        let title = super::door::title_in(conn, &last.unwrap_or_default()).await?;
        let layer = Layer {
            thing: network.original(&one.thing_id).to_owned(),
            audience: Some(rule),
            ..Layer::default()
        };
        let change = blank(format!("{title}: {}", location.name), Audience::default());
        office::send_in(conn, site, change, by, &[layer], &who).await?;
    } else {
        office::tell_in(conn, site, &who).await?;
    }
    let state = if yes { "yes" } else { "no" };
    office::answer_in(conn, id, (state, answer), by).await?;
    Ok(())
}

// ---- What locations add --------------------------------------------------

async fn additions(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(site): Path<String>,
) -> Res<Json<Value>> {
    let mut conn = reading(&state, &user, &site).await?;
    let locations = office::locations_in(&mut conn, &site).await?;
    let mut out = Vec::new();
    for one in office::additions_in(&mut conn, &site).await? {
        let name = locations.iter().find(|known| known.id == one.location);
        out.push(json!({
            "location": one.location, "name": name.map(|known| &known.name),
            "thing": one.thing, "title": one.title, "says": words_in(&mut conn, &one.hash).await?,
        }));
    }
    Ok(Json(json!({ "additions": out })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UseBody {
    location: String,
    thing: String,
}
impl WireBody for UseBody {
    const MAX_BYTES: usize = 4096;
    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

/// Make a shared part of what one location wrote. It is a draft here, to be put
/// on pages and sent like any other.
async fn use_for_all(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(site): Path<String>,
    Wire(body): Wire<UseBody>,
) -> Res<Json<Value>> {
    let mut tx = begin(&state, &user, &site).await?;
    let location = office::location_in(&mut tx, &site, &body.location).await?;
    let all = office::additions_in(&mut tx, &site).await?;
    let one = all
        .into_iter()
        .find(|one| one.location == location.id && one.thing == body.thing);
    let one = one.ok_or_else(ApiError::not_found)?;
    let text = office::body_in(&mut tx, &one.hash)
        .await?
        .unwrap_or_default();
    let mut written: Written = serde_json::from_str(&text).map_err(DbError::from)?;
    let id = new_id();
    if let What::Part { tree } = &mut written.what {
        tree.id.clone_from(&id);
    }
    written.id.clone_from(&id);
    written.says = None;
    written.title = format!("{} ({})", written.title, location.name)
        .chars()
        .take(190)
        .collect();
    debug_assert_eq!(part_slug(&id), part_slug(&written.id));
    let mut lost = 0;
    for file in &written.files {
        lost += usize::from(gesso_db::media::get_in(&mut tx, &file.id).await?.is_none());
    }
    thing::store_in(&mut tx, &site, written, false).await?;
    let target = Target {
        kind: TargetKind::Page,
        id: id.clone(),
    };
    note_in(
        &mut tx,
        Some((&user, ip)),
        ("brand.used", &target.id),
        &location.name,
    )
    .await?;
    commit(tx).await?;
    Ok(Json(json!({ "id": id, "lostFiles": lost })))
}

/// Changes that begin or end at locations between two moments, for the calendar
/// and for Home. Each has the moment of the first location that it reaches.
pub(crate) async fn planned_in(
    conn: &mut SqliteConnection,
    site: &str,
    (from, until): (i64, i64),
) -> Result<Vec<Value>, DbError> {
    if !is_on(conn, site).await? || office::get_in(conn, site).await?.is_none() {
        return Ok(Vec::new());
    }
    let network = Network::load_in(conn, site).await?;
    let mut out = Vec::new();
    for change in &network.changes {
        let reached = network.reached(&change.reach);
        let there = network
            .locations
            .iter()
            .filter(|one| reached.contains(&one.id));
        for (what, time) in [("start", &change.starts), ("end", &change.ends)] {
            let Some(time) = time else { continue };
            let first = there
                .clone()
                .filter_map(|one| one.zone().moment(time))
                .min();
            if let Some(at) = first.filter(|at| (from..until).contains(at)) {
                out.push(json!({
                    "id": change.id, "title": change.title, "what": what, "at": at, "network": true,
                }));
            }
        }
    }
    Ok(out)
}
