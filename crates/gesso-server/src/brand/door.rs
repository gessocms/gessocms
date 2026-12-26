//! What websites of a brand say to each other over the network.
//!
//! Only `/news` is asked of a location; everything else is asked of head
//! office. Nothing here knows a cookie. While the extension is off, none of it
//! is there.

use super::news::News;
use super::sign::{self, Says};
use super::take::{MAX_ANSWER, SIGNATURE, SUM};
use super::thing::{Written, FORMAT, MAX_THING};
use super::{is_on, unseal, Asked as Told, List, Listed, Offered};
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState};
use axum::body::Body;
use axum::extract::State;
use axum::http::{header, HeaderMap, HeaderValue};
use axum::response::Response;
use axum::routing::post;
use axum::{Json, Router};
use gesso_core::content::{new_id, validate_id};
use gesso_core::languages::Languages;
use gesso_core::values::Values;
use gesso_db::brand::office::{self, Asked, Location, Network, Office, Report, Request};
use gesso_db::brand::{home, Sharing};
use gesso_db::{audit, sites, DbError};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::SqliteConnection;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) fn public_router() -> Router<AppState> {
    Router::new()
        .route("/api/brand/join", post(join))
        .route("/api/brand/ask", post(ask))
        .route("/api/brand/objects", post(objects))
        .route("/api/brand/file", post(file))
        .route("/api/brand/tell", post(tell))
        .route("/api/brand/request", post(request))
        .route("/api/brand/values", post(values))
        .route("/api/brand/leave", post(leave))
        .route("/api/brand/news", post(news))
}

/// An address that this server would go to, without a path, name or password.
pub(super) fn address(text: &str) -> Res<String> {
    let bad = || Fail::field("address", "This is not the address of a website.");
    let url = url::Url::parse(text.trim()).map_err(|_| bad())?;
    let web = matches!(url.scheme(), "https" | "http");
    let bare = url.path() == "/" && url.query().is_none() && url.username().is_empty();
    if !web || !bare || text.len() > 300 {
        return Err(bad());
    }
    Ok(url.origin().ascii_serialization())
}

// ---- Joining -------------------------------------------------------------

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct JoinBody {
    code: String,
    nonce: String,
    address: String,
    version: String,
    zone: String,
}
impl WireBody for JoinBody {
    const MAX_BYTES: usize = 4 * 1024;
    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

async fn join(State(state): State<AppState>, Wire(body): Wire<JoinBody>) -> Res<Json<Value>> {
    let address = address(&body.address)?;
    let mut tx = crate::host::switch::turn(&state).await?;
    let unknown = || {
        Fail::field(
            "invitation",
            "This invitation was used already or is too old. Ask head office for a new one.",
        )
    };
    let location = office::by_code_in(&mut tx, &sign::hash(&body.code)).await?;
    let location = location.ok_or_else(unknown)?;
    let site = location.site_id.clone();
    if !is_on(&mut tx, &site).await? {
        return Err(ApiError::not_found().into());
    }
    if address == state.origin {
        return Err(Fail::field(
            "invitation",
            "A head office cannot be a location of itself.",
        ));
    }
    let office = office_in(&mut tx, &site).await?;
    let token = sign::secret().ok_or_else(ApiError::internal)?;
    office::joined_in(&mut tx, &location.id, &sign::hash(&token), &address).await?;
    let text = json!({
        "brand": office.brand_id,
        "name": office.name,
        "location": location.id,
        "locationName": location.name,
        "zone": location.zone,
        "nonce": body.nonce,
        "token": token,
    })
    .to_string();
    let signature = signed(&state, &office, Says::Welcome, &text)?;
    note_in(&mut tx, &location, "brand.joined", Some(&address)).await?;
    tx.commit().await.map_err(DbError::from)?;
    tracing::info!(version = %body.version, zone = %body.zone, "a location joined");
    Ok(Json(json!({ "welcome": text, "signature": signature })))
}

async fn office_in(conn: &mut SqliteConnection, site: &str) -> Res<Office> {
    let office = office::get_in(conn, site).await?;
    Ok(office.ok_or_else(ApiError::not_found)?)
}

fn signed(state: &AppState, office: &Office, says: Says, text: &str) -> Res<String> {
    let secret = unseal(state.secret.as_ref(), &office.brand_id, &office.sealed_key)?;
    let signature = sign::sign(&secret, says, text);
    Ok(signature.ok_or_else(ApiError::internal)?)
}

async fn note_in(
    conn: &mut SqliteConnection,
    location: &Location,
    event: &str,
    detail: Option<&str>,
) -> Result<(), DbError> {
    let detail = match detail {
        Some(detail) => format!("{}: {detail}", location.name),
        None => location.name.clone(),
    };
    audit::record(
        &mut *conn,
        event,
        None,
        Some(&location.id),
        None,
        Some(&detail),
    )
    .await
}

/// Who asks. The secret is one of 256 bits, so its hash can be looked up.
async fn who_in(conn: &mut SqliteConnection, headers: &HeaderMap) -> Res<Location> {
    let token = headers.get(header::AUTHORIZATION);
    let token = token.and_then(|value| value.to_str().ok()?.strip_prefix("Bearer "));
    let found = match token {
        Some(token) => office::by_token_in(conn, &sign::hash(token)).await?,
        None => None,
    };
    let Some(location) = found else {
        return Err(ApiError::forbidden(
            "Head office does not know this website any more. Ask there for a new invitation.",
        )
        .into());
    };
    match is_on(conn, &location.site_id).await? {
        true => Ok(location),
        false => Err(ApiError::not_found().into()),
    }
}

// ---- What a location has -------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AskBody {
    ask: String,
    address: String,
    version: String,
    zone: String,
    seen: i64,
    has_news: i64,
    report: Report,
}
impl WireBody for AskBody {
    const MAX_BYTES: usize = 8 * 1024 * 1024;
    fn validate(&self) -> Res<()> {
        let fits = self.ask.len() <= 100 && self.version.len() <= 40 && self.zone.len() <= 60;
        let seen = (0..1 << 50).contains(&self.seen);
        match fits && seen && report_ok(&self.report) {
            true => Ok(()),
            false => Err(ApiError::bad_request("invalid").into()),
        }
    }
}

fn report_ok(report: &Report) -> bool {
    report.own.len() + report.troubles.len() <= 5000
        && report
            .troubles
            .iter()
            .all(|(id, why)| id.len() <= 100 && why.len() <= 1000)
}

async fn ask(
    State(state): State<AppState>,
    headers: HeaderMap,
    Wire(body): Wire<AskBody>,
) -> Res<Json<Value>> {
    let address = address(&body.address)?;
    let mut tx = crate::host::switch::turn(&state).await?;
    let location = who_in(&mut tx, &headers).await?;
    let asked = Asked {
        address: &address,
        version: &body.version,
        zone: &body.zone,
        seen: body.seen,
        has_news: body.has_news,
        report: &body.report,
    };
    let seq = office::asked_in(&mut tx, &location.id, &asked).await?;
    let network = Network::load_in(&mut tx, &location.site_id).await?;
    let location = network.locations.iter().find(|one| one.id == location.id);
    let location = location.ok_or_else(ApiError::internal)?;
    let list = list_in(&mut tx, &network, location, seq, body.ask).await?;
    let text = serde_json::to_string(&list).map_err(DbError::from)?;
    let signature = signed(&state, &network.office, Says::List, &text)?;
    tx.commit().await.map_err(DbError::from)?;
    Ok(Json(json!({ "list": text, "signature": signature })))
}

pub(super) async fn list_in(
    conn: &mut SqliteConnection,
    network: &Network,
    location: &Location,
    seq: i64,
    ask: String,
) -> Res<List> {
    let now = gesso_db::now_ms();
    let site = sites::get_in(conn, &location.site_id).await?;
    let site = site.ok_or_else(ApiError::not_found)?;
    let languages = Languages::of(&site.settings);
    let things: Vec<Listed> = network
        .list_for(location, now)
        .into_iter()
        .map(|one| Listed {
            id: one.thing.id.clone(),
            kind: one.thing.kind.clone(),
            hash: one.hash.to_owned(),
            sharing: one.thing.sharing,
            rules: one.thing.rules.clone(),
            replaces: one.replaces,
            narrows: one.narrows,
        })
        .collect();
    let have: BTreeSet<&str> = things.iter().map(|one| one.id.as_str()).collect();
    let mut offered = Vec::new();
    for thing in network.things.values() {
        if thing.dropped || thing.kind != "entry" || have.contains(thing.id.as_str()) {
            continue;
        }
        let Some(hash) = network.content(&thing.id, location, now) else {
            continue;
        };
        let body = office::body_in(conn, hash).await?.unwrap_or_default();
        if let Ok(written) = serde_json::from_str::<Written>(&body) {
            offered.extend(offer(&written));
        }
    }
    let mut requests = Vec::new();
    let mut approved = BTreeMap::new();
    for one in office::requests_in(conn, &location.site_id, Some(&location.id)).await? {
        if let ("content", "yes", Some(hash)) = (&*one.kind, &*one.state, &one.hash) {
            approved
                .entry(one.thing_id.clone())
                .or_insert_with(|| hash.clone());
        }
        if requests.len() < 50 {
            requests.push(told(one, network, conn).await?);
        }
    }
    let added = office::additions_in(conn, &location.site_id).await?;
    let added = added.into_iter().filter(|one| one.location == location.id);
    Ok(List {
        gesso: FORMAT,
        brand: network.office.brand_id.clone(),
        name: network.office.name.clone(),
        location: location.id.clone(),
        seq,
        ask,
        news: location.news,
        own_updates: network.office.own_updates,
        trusted: location.trusted,
        main_language: languages.main().to_owned(),
        languages: languages.more().to_vec(),
        values: location.values(&network.office),
        things,
        offered,
        approved,
        added: added.map(|one| (one.thing, one.hash)).collect(),
        requests,
    })
}

fn offer(written: &Written) -> Option<Offered> {
    match &written.what {
        super::thing::What::Entry { of, .. } if written.says.is_none() => Some(Offered {
            id: written.id.clone(),
            title: written.title.clone(),
            of: of.clone(),
        }),
        _ => None,
    }
}

/// A request with the title of what it is about.
pub(super) async fn told(
    one: Request,
    network: &Network,
    conn: &mut SqliteConnection,
) -> Result<Told, DbError> {
    let hash = network
        .newest(&one.thing_id)
        .and_then(|layer| layer.hash.as_deref());
    let title = match hash {
        Some(hash) => title_in(conn, hash).await?,
        None => String::new(),
    };
    Ok(Told {
        id: one.id,
        kind: one.kind,
        thing: one.thing_id,
        title,
        reason: one.reason,
        day: one.day,
        state: one.state,
        answer: one.answer,
        created_at: one.created_at,
    })
}

pub(super) async fn title_in(conn: &mut SqliteConnection, hash: &str) -> Result<String, DbError> {
    let title: Option<Option<String>> =
        sqlx::query_scalar("SELECT body ->> 'title' FROM brand_objects WHERE hash = ?")
            .bind(hash)
            .fetch_optional(conn)
            .await?;
    Ok(title.flatten().unwrap_or_default())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ObjectsBody {
    hashes: Vec<String>,
}
impl WireBody for ObjectsBody {
    const MAX_BYTES: usize = 256 * 1024;
    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

/// Whether head office sent this to anybody. Who names the hash of a text has
/// it from a list.
async fn was_sent_in(conn: &mut SqliteConnection, site: &str, hash: &str) -> Result<bool, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM brand_change_things t
                        JOIN brand_changes c ON c.id = t.change_id
                        WHERE t.hash = ? AND c.site_id = ?)",
    )
    .bind(hash)
    .bind(site)
    .fetch_one(conn)
    .await?)
}

async fn objects(
    State(state): State<AppState>,
    headers: HeaderMap,
    Wire(body): Wire<ObjectsBody>,
) -> Res<Json<Value>> {
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let location = who_in(&mut conn, &headers).await?;
    let (mut found, mut size) = (BTreeMap::new(), 0);
    for hash in body.hashes.iter().take(500) {
        if size > MAX_ANSWER {
            break;
        }
        if was_sent_in(&mut conn, &location.site_id, hash).await? {
            if let Some(body) = office::body_in(&mut conn, hash).await? {
                size += body.len();
                found.insert(hash, body);
            }
        }
    }
    Ok(Json(json!({ "objects": found })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileBody {
    id: String,
    /// The text that it stands in.
    of: String,
}
impl WireBody for FileBody {
    const MAX_BYTES: usize = 4 * 1024;
    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

async fn file(
    State(state): State<AppState>,
    headers: HeaderMap,
    Wire(body): Wire<FileBody>,
) -> Res<Response> {
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let location = who_in(&mut conn, &headers).await?;
    let gone = || Fail::from(ApiError::not_found());
    let text = match was_sent_in(&mut conn, &location.site_id, &body.of).await? {
        true => office::body_in(&mut conn, &body.of).await?,
        false => None,
    };
    let written = text.and_then(|text| serde_json::from_str::<Written>(&text).ok());
    let written = written.ok_or_else(gone)?;
    if !written.files.iter().any(|file| file.id == body.id) {
        return Err(gone());
    }
    let row = gesso_db::media::get_in(&mut conn, &body.id)
        .await?
        .ok_or_else(gone)?;
    let office = office_in(&mut conn, &location.site_id).await?;
    drop(conn);
    let path = crate::media::original(&state.media.dir, &row).ok_or_else(gone)?;
    let from = path.clone();
    let sum = tokio::task::spawn_blocking(move || crate::media::sum_of(&from))
        .await
        .map_err(|_| ApiError::internal())?
        .map_err(|_| gone())?;
    let signature = signed(&state, &office, Says::File, &format!("{}\n{sum}", row.id))?;
    let file = tokio::fs::File::open(&path).await.map_err(|_| gone())?;
    let len = file.metadata().await.map_err(|_| gone())?.len();
    let mut answer = Response::new(Body::from_stream(tokio_util::io::ReaderStream::new(file)));
    let head = answer.headers_mut();
    head.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    head.insert(header::CONTENT_LENGTH, HeaderValue::from(len));
    let text = |text: &str| HeaderValue::from_str(text).map_err(|_| ApiError::internal());
    head.insert(SUM, text(&sum)?);
    head.insert(SIGNATURE, text(&signature)?);
    Ok(answer)
}

// ---- What a location says ------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TellBody {
    has_news: i64,
    report: Report,
    /// Place, title and content, when any of it changed.
    additions: Option<Vec<(String, String, String)>>,
}
impl WireBody for TellBody {
    const MAX_BYTES: usize = 16 * 1024 * 1024;
    fn validate(&self) -> Res<()> {
        let added = self.additions.iter().flatten().all(|(id, title, body)| {
            validate_id(id).is_ok() && title.len() <= 1000 && body.len() <= MAX_THING
        });
        match added && report_ok(&self.report) {
            true => Ok(()),
            false => Err(ApiError::bad_request("invalid").into()),
        }
    }
}

async fn tell(
    State(state): State<AppState>,
    headers: HeaderMap,
    Wire(body): Wire<TellBody>,
) -> Res<Json<Value>> {
    let mut tx = crate::host::switch::turn(&state).await?;
    let location = who_in(&mut tx, &headers).await?;
    office::heard_in(&mut tx, &location.id, body.has_news, &body.report).await?;
    if let Some(mut added) = body.additions {
        // Only into places, and only what could be a shared part here too.
        let places: BTreeSet<String> = office::things_in(&mut tx, &location.site_id)
            .await?
            .into_iter()
            .filter(|thing| thing.sharing == Sharing::Own)
            .map(|thing| thing.id)
            .collect();
        added.retain(|(id, _, text)| {
            let written = serde_json::from_str::<Written>(text);
            places.contains(id) && written.is_ok_and(|written| written.id == *id)
        });
        office::set_additions_in(&mut tx, &location.id, &added).await?;
        office::tidy_objects_in(&mut tx).await?;
    }
    tx.commit().await.map_err(DbError::from)?;
    Ok(Json(json!({})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RequestBody {
    kind: String,
    thing: String,
    #[serde(default)]
    reason: String,
    day: Option<String>,
    /// What should go online, for a place or a free thing.
    body: Option<String>,
}
impl WireBody for RequestBody {
    const MAX_BYTES: usize = 8 * 1024 * 1024;
    fn validate(&self) -> Res<()> {
        let day = self.day.as_ref();
        if day.is_some_and(|day| {
            day.len() != 10 || !day.bytes().all(|b| b.is_ascii_digit() || b == b'-')
        }) {
            return Err(Fail::field("day", "This is not a day."));
        }
        if self.reason.chars().count() > 1000 {
            return Err(Fail::field("reason", "Use up to 1000 characters."));
        }
        match validate_id(&self.thing).is_ok()
            && self.body.as_ref().is_none_or(|b| b.len() <= MAX_THING)
        {
            true => Ok(()),
            false => Err(ApiError::bad_request("invalid").into()),
        }
    }
}

async fn request(
    State(state): State<AppState>,
    headers: HeaderMap,
    Wire(body): Wire<RequestBody>,
) -> Res<Json<Value>> {
    let mut tx = crate::host::switch::turn(&state).await?;
    let location = who_in(&mut tx, &headers).await?;
    let site = location.site_id.clone();
    let things = office::things_in(&mut tx, &site).await?;
    let thing = things.iter().find(|thing| thing.id == body.thing);
    let thing = thing.ok_or_else(|| Fail::field("thing", "Head office does not share this."))?;
    let fits = match body.kind.as_str() {
        "on" | "off" => thing.kind == "entry",
        "content" => thing.sharing != Sharing::Fixed && body.body.is_some(),
        _ => false,
    };
    if !fits {
        return Err(ApiError::bad_request("invalid").into());
    }
    let hash = match body.body.as_ref().filter(|_| body.kind == "content") {
        Some(text) => {
            let written: Written = serde_json::from_str(text)
                .map_err(|_| Fail::field("thing", "Head office uses an older version of Gesso."))?;
            if written.id != thing.id {
                return Err(ApiError::bad_request("invalid").into());
            }
            Some(office::write_down_in(&mut tx, text).await?)
        }
        None => None,
    };
    let one = Request {
        id: new_id(),
        location_id: location.id.clone(),
        kind: body.kind,
        thing_id: body.thing,
        reason: body.reason.trim().to_owned(),
        day: body.day,
        hash,
        state: "open".into(),
        answer: String::new(),
        created_at: 0,
        due_at: None,
        decided_at: None,
    };
    office::ask_in(&mut tx, &site, &one).await?;
    // One that is trusted does not wait.
    let alone = location.trusted && one.kind != "content";
    if alone {
        super::office::answer_in(&mut tx, &site, &one.id, (true, ""), None).await?;
    } else {
        // Its own list says that head office has it.
        office::tell_in(&mut tx, &site, &BTreeSet::from([location.id.clone()])).await?;
    }
    tx.commit().await.map_err(DbError::from)?;
    Ok(Json(json!({ "done": alone })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ValuesBody {
    values: Value,
}
impl WireBody for ValuesBody {
    const MAX_BYTES: usize = 64 * 1024;
    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

async fn values(
    State(state): State<AppState>,
    headers: HeaderMap,
    Wire(body): Wire<ValuesBody>,
) -> Res<Json<Value>> {
    if !office::values_ok(&body.values) {
        return Err(Fail::field(
            "values",
            "One of these is too long or has signs that no text has.",
        ));
    }
    let given: Values = serde_json::from_value(body.values).map_err(DbError::from)?;
    let mut tx = crate::host::switch::turn(&state).await?;
    let location = who_in(&mut tx, &headers).await?;
    let mut all: Values = serde_json::from_str(&location.values_json).unwrap_or_default();
    let keys = office_in(&mut tx, &location.site_id).await?.keys();
    all.extend(given.into_iter().filter(|(key, _)| keys.contains(key)));
    office::describe_in(&mut tx, &location, &all).await?;
    note_in(&mut tx, &location, "brand.values", None).await?;
    office::tell_in(
        &mut tx,
        &location.site_id,
        &BTreeSet::from([location.id.clone()]),
    )
    .await?;
    tx.commit().await.map_err(DbError::from)?;
    Ok(Json(json!({})))
}

#[derive(Deserialize)]
struct Nothing {}
impl WireBody for Nothing {
    const MAX_BYTES: usize = 1024;
    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

async fn leave(
    State(state): State<AppState>,
    headers: HeaderMap,
    Wire(_): Wire<Nothing>,
) -> Res<Json<Value>> {
    let mut tx = crate::host::switch::turn(&state).await?;
    let location = who_in(&mut tx, &headers).await?;
    office::left_in(&mut tx, &location.id).await?;
    note_in(&mut tx, &location, "brand.left", None).await?;
    tx.commit().await.map_err(DbError::from)?;
    Ok(Json(json!({})))
}

// ---- At a location -------------------------------------------------------

/// Whoever has the key of head office can make a location ask it, at the
/// address that the location has. Nothing else follows from this.
async fn news(State(state): State<AppState>, Json(body): Json<News>) -> Res<Json<Value>> {
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let gone = || Fail::from(ApiError::not_found());
    let home = home::of_brand_in(&mut conn, &body.brand, &body.location).await?;
    let home = home
        .filter(|home| body.is_true(&home.public_key))
        .ok_or_else(gone)?;
    if !is_on(&mut conn, &home.site_id).await? {
        return Err(gone());
    }
    drop(conn);
    let mut tx = crate::host::switch::turn(&state).await?;
    home::ask_at_in(&mut tx, &home.site_id, Some(gesso_db::now_ms())).await?;
    tx.commit().await.map_err(DbError::from)?;
    Ok(Json(json!({})))
}
