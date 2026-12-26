//! A location in the editor: whom it belongs to, what came from there, what can
//! be changed here, and what it asks for.

use super::sign::{self, Invitation};
use super::take::{self, By};
use super::thing::{What, Written};
use super::{call, is_on, need_on, seal, thing, unseal, List, Trouble};
use crate::auth::AuthUser;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use axum::extract::{Path, State};
use axum::routing::{post, put};
use axum::{Extension, Json, Router};
use gesso_core::content::{Target, ZONE_KEY};
use gesso_core::roles::Permission;
use gesso_core::zone::Zone;
use gesso_db::brand::home::{self, Home};
use gesso_db::brand::office::{body_in, values_ok};
use gesso_db::brand::Sharing;
use gesso_db::{addresses, audit, extensions, pages, sites, DbError};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use sqlx::SqliteConnection;
use std::collections::BTreeMap;

pub(super) fn router() -> Router<AppState> {
    Router::new()
        .route("/sites/{site_id}/brand/home", post(join).delete(leave))
        .route("/sites/{site_id}/brand/home/check", post(check))
        .route("/sites/{site_id}/brand/home/back", post(back))
        .route("/sites/{site_id}/brand/home/values", put(values))
        .route("/sites/{site_id}/brand/home/requests", post(request))
        .route("/sites/{site_id}/brand/home/things/{id}", post(settle))
}

/// What a location sees. `None` for a website that is none.
pub(super) async fn status_in(conn: &mut SqliteConnection, site: &str) -> Res<Option<Value>> {
    let Some(home) = home::get_in(conn, site).await? else {
        return Ok(None);
    };
    let list = take::in_place(&home);
    let waiting: Option<List> = home
        .waiting_json
        .as_deref()
        .and_then(|text| serde_json::from_str(text).ok());
    let mut titles: BTreeMap<String, Option<Written>> = BTreeMap::new();
    let all = list.iter().chain(&waiting).flat_map(|list| &list.things);
    for one in all {
        if !titles.contains_key(&one.hash) {
            let body = body_in(conn, &one.hash).await?.unwrap_or_default();
            titles.insert(one.hash.clone(), serde_json::from_str(&body).ok());
        }
    }
    let written = |hash: &str| titles.get(hash).and_then(Option::as_ref);
    let title = |hash: &str| {
        written(hash)
            .map(|one| one.title.clone())
            .unwrap_or_default()
    };

    let additions = take::additions_in(conn, site).await?;
    let mut things = Vec::new();
    for kept in home::kept_in(conn, site).await? {
        if kept.off && kept.trouble.is_none() {
            continue;
        }
        let listed = list
            .as_ref()
            .and_then(|list| list.things.iter().find(|one| one.id == kept.id));
        let hash = listed.map_or(kept.hash.as_str(), |one| one.hash.as_str());
        let of = written(hash).and_then(|one| match &one.what {
            What::Entry { of, .. } | What::Layout { of, .. } => Some(of.clone()),
            _ => None,
        });
        let place = (kept.sharing == Sharing::Own).then(|| {
            let body = additions
                .get(&kept.id)
                .map(|(_, body)| gesso_db::brand::office::hash(body));
            let asked = list.iter().flat_map(|list| &list.requests);
            let asked = asked
                .clone()
                .find(|one| one.thing == kept.id && one.kind == "content");
            let agreed = list.as_ref().and_then(|list| list.approved.get(&kept.id));
            json!({
                "asks": kept.asks,
                "filled": body.is_some(),
                "agreed": body.is_some() && body.as_ref() == agreed,
                "request": asked,
                "blocks": kept.blocks,
            })
        });
        things.push(json!({
            "id": kept.id, "kind": kept.kind, "title": title(hash), "of": of,
            "sharing": kept.sharing, "fixed": kept.fixed, "adds": kept.adds,
            "own": kept.own > 0 && kept.kind != "entry", "trouble": kept.trouble, "place": place,
        }));
    }
    let types = |of: &str| {
        let things = list.iter().flat_map(|list| &list.things);
        things
            .clone()
            .find(|one| one.id == of)
            .map(|one| title(&one.hash))
            .unwrap_or_default()
    };
    let mut services = Vec::new();
    for one in list.iter().flat_map(|list| &list.things) {
        if let Some(Written {
            what: What::Entry { of, .. },
            says: None,
            title,
            ..
        }) = written(&one.hash)
        {
            services.push(
                json!({ "id": one.id, "title": title, "of": of, "type": types(of), "on": true }),
            );
        }
    }
    for one in list.iter().flat_map(|list| &list.offered) {
        services.push(json!({
            "id": one.id, "title": one.title, "of": one.of, "type": types(&one.of), "on": false,
        }));
    }
    let update = waiting.as_ref().map(|next| {
        let old = list.as_ref();
        let find = |list: Option<&List>, id: &str| {
            list.and_then(|list| {
                list.things
                    .iter()
                    .find(|one| one.id == id)
                    .map(|one| one.hash.clone())
            })
        };
        let changed = next.things.iter().filter_map(|one| {
            let had = find(old, &one.id);
            let what = match &had {
                None => "new",
                Some(hash) if *hash != one.hash => "changed",
                Some(_) => return None,
            };
            Some(json!({ "title": title(&one.hash), "kind": one.kind, "what": what }))
        });
        let mut all: Vec<Value> = changed.collect();
        let gone = old.into_iter().flat_map(|old| &old.things);
        let gone = gone.filter(|one| find(Some(next), &one.id).is_none());
        all.extend(
            gone.map(|one| json!({ "title": title(&one.hash), "kind": one.kind, "what": "gone" })),
        );
        if old.is_some_and(|old| old.values != next.values) {
            all.push(json!({ "title": "", "kind": "values", "what": "changed" }));
        }
        json!(all)
    });
    Ok(Some(json!({
        "name": home.name,
        "address": home.address,
        "joinedAt": home.joined_at,
        "contactAt": home.contact_at,
        "trouble": home.trouble,
        "asking": home.ask_at.is_some_and(|at| at <= gesso_db::now_ms()),
        "connected": !home.sealed_token.is_empty(),
        "first": home.list_json.is_none(),
        "update": update,
        "back": home.before_json.is_some(),
        "ownUpdates": list.as_ref().is_none_or(|list| list.own_updates),
        "trusted": list.as_ref().is_some_and(|list| list.trusted),
        "values": list.as_ref().map(|list| &list.values),
        "requests": list.as_ref().map(|list| &list.requests),
        "things": things,
        "services": services,
    })))
}

async fn home_in(conn: &mut SqliteConnection, site: &str) -> Res<Home> {
    need_on(conn, site).await?;
    let home = home::get_in(conn, site).await?;
    Ok(home.ok_or_else(ApiError::not_found)?)
}

// ---- Joining and leaving -------------------------------------------------

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct JoinBody {
    invitation: String,
}
impl WireBody for JoinBody {
    const MAX_BYTES: usize = 8 * 1024;
    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

/// How head office calls a location, and where it is.
#[derive(Debug, Clone, Default)]
pub(super) struct Called {
    pub name: String,
    pub zone: String,
}

/// Use an invitation. The code in it works once, so what head office answers is
/// stored before anything else can go wrong.
pub(super) async fn use_invitation(
    state: &AppState,
    site: &str,
    text: &str,
    by: Option<&str>,
) -> Result<(Home, Called), Trouble> {
    #[derive(Deserialize)]
    struct Answer {
        welcome: String,
        signature: String,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Welcome {
        brand: String,
        name: String,
        location: String,
        nonce: String,
        token: String,
        #[serde(default)]
        location_name: String,
        #[serde(default)]
        zone: String,
    }
    let invitation = Invitation::read(text)?;
    let zone = {
        let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
        sites::zone_in(&mut conn, site).await?.name().to_owned()
    };
    let nonce = sign::secret().ok_or_else(|| Trouble::Said("No random numbers.".into()))?;
    let body = json!({
        "code": invitation.code, "nonce": nonce, "address": state.origin,
        "version": env!("CARGO_PKG_VERSION"), "zone": zone,
    });
    let answer = call(state, &invitation.address, "join", None, &body, 64 * 1024).await?;
    let strange = || {
        Trouble::Said(
            "Whoever answered at the address of head office does not have its key. Ask head office for a new invitation in another way than the last one.".into(),
        )
    };
    let answer: Answer = serde_json::from_slice(&answer).map_err(|_| strange())?;
    if !sign::is_signed(
        &invitation.key,
        sign::Says::Welcome,
        &answer.welcome,
        &answer.signature,
    ) {
        return Err(strange());
    }
    let welcome: Welcome = serde_json::from_str(&answer.welcome).map_err(|_| strange())?;
    if welcome.nonce != nonce {
        return Err(strange());
    }
    let now = gesso_db::now_ms();
    let called = Called {
        name: welcome.location_name,
        zone: welcome.zone,
    };
    let home = Home {
        site_id: site.to_owned(),
        brand_id: welcome.brand,
        name: welcome.name,
        location_id: welcome.location,
        address: invitation.address,
        public_key: invitation.key,
        sealed_token: seal(state.secret.as_ref(), site, &welcome.token)?,
        joined_by: by.map(str::to_owned),
        joined_at: now,
        seq: 0,
        list_json: None,
        waiting_json: None,
        before_json: None,
        contact_at: None,
        trouble: None,
        ask_at: Some(now),
        tries: 0,
    };
    Ok((home, called))
}

/// A website on whose clock nobody has looked yet is where head office says.
/// Changes begin and end by it. `name`: it has none of its own yet either.
pub(super) async fn settle_in_place_in(
    conn: &mut SqliteConnection,
    site: &str,
    called: &Called,
    name: bool,
) -> Result<(), DbError> {
    let mut site = sites::get_in(conn, site).await?.ok_or(DbError::NotFound)?;
    if site.chosen_zone().is_none() {
        if let Some(zone) = Zone::named(&called.zone).filter(|zone| !zone.is_utc()) {
            let zone = json!(zone.name());
            site.settings.insert(ZONE_KEY.to_owned(), zone);
        }
    }
    if name && !called.name.trim().is_empty() {
        site.name = called.name.trim().to_owned();
    }
    sites::save_in(conn, &site).await?;
    Ok(())
}

async fn join(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(site): Path<String>,
    Wire(body): Wire<JoinBody>,
) -> Res<Json<Value>> {
    user.require(Permission::ManageSettings)?;
    let had = {
        let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
        need_on(&mut conn, &site).await?;
        if gesso_db::brand::office::get_in(&mut conn, &site)
            .await?
            .is_some()
        {
            return Err(ApiError::conflict("This website is a head office itself.").into());
        }
        home::get_in(&mut conn, &site).await?
    };
    let said =
        Invitation::read(&body.invitation).map_err(|why| Fail::field("invitation", why.text()))?;
    if had.as_ref().is_some_and(|had| had.public_key != said.key) {
        return Err(ApiError::conflict(
            "This website belongs to another head office. Leave that one first.",
        )
        .into());
    }
    let by = user.0.user_id.as_str();
    let (home, called) = use_invitation(&state, &site, &body.invitation, Some(by))
        .await
        .map_err(|why| Fail::field("invitation", why.text()))?;
    let mut tx = user.begin(&state.pool).await?;
    home::join_in(&mut tx, &home).await?;
    settle_in_place_in(&mut tx, &site, &called, false).await?;
    let ip = ip.to_string();
    let event = "brand.home_joined";
    audit::record(
        &mut *tx,
        event,
        Some(by),
        Some(&site),
        Some(&ip),
        Some(&home.name),
    )
    .await?;
    tx.commit().await.map_err(DbError::from)?;
    Ok(Json(json!({ "name": home.name })))
}

/// Everything that came from head office stays, and can be changed from now on.
async fn leave(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(site): Path<String>,
) -> Res<Json<Value>> {
    user.require(Permission::ManageSettings)?;
    let mut tx = user.begin(&state.pool).await?;
    let home = home_in(&mut tx, &site).await?;
    home::leave_in(&mut tx, &site).await?;
    let (by, ip) = (user.0.user_id.as_str(), ip.to_string());
    let event = "brand.home_left";
    audit::record(
        &mut *tx,
        event,
        Some(by),
        Some(&site),
        Some(&ip),
        Some(&home.name),
    )
    .await?;
    tx.commit().await.map_err(DbError::from)?;
    // Head office hears of it if it can. It does not have to agree.
    let told = match unseal(state.secret.as_ref(), &site, &home.sealed_token) {
        Ok(token) => {
            call(
                &state,
                &home.address,
                "leave",
                Some(&token),
                &json!({}),
                4096,
            )
            .await
        }
        Err(why) => Err(why),
    };
    Ok(Json(json!({ "told": told.is_ok() })))
}

// ---- Taking over ---------------------------------------------------------

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CheckBody {
    /// Put in place what is new. Otherwise only look.
    take: bool,
}
impl WireBody for CheckBody {
    const MAX_BYTES: usize = 1024;
    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

async fn read_for(state: &AppState, user: &AuthUser, site: &str) -> Res<Home> {
    user.require(Permission::Publish)?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    home_in(&mut conn, site).await
}

async fn check(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(site): Path<String>,
    Wire(body): Wire<CheckBody>,
) -> Res<Json<Value>> {
    read_for(&state, &user, &site).await?;
    let by = if body.take { By::Click } else { By::News };
    take::run(&state, &site, by).await?;
    Ok(Json(json!({})))
}

async fn back(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(site): Path<String>,
) -> Res<Json<Value>> {
    read_for(&state, &user, &site).await?;
    take::back(&state, &site).await?;
    Ok(Json(json!({})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SettleBody {
    /// `theirs`: the version of head office instead of the own one.
    /// `room`: a page of this website goes to the trash, because it stands
    /// where one of head office belongs.
    to: String,
}
impl WireBody for SettleBody {
    const MAX_BYTES: usize = 1024;
    fn validate(&self) -> Res<()> {
        match self.to.as_str() {
            "theirs" | "room" => Ok(()),
            _ => Err(ApiError::bad_request("invalid").into()),
        }
    }
}

async fn settle(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path((site, id)): Path<(String, String)>,
    Wire(body): Wire<SettleBody>,
) -> Res<Json<Value>> {
    let home = read_for(&state, &user, &site).await?;
    user.require(Permission::Delete)?;
    let mut tx = user.begin(&state.pool).await?;
    if body.to == "theirs" {
        take::theirs_in(&mut tx, &site, &id).await?;
    } else {
        let list = take::in_place(&home).ok_or_else(ApiError::not_found)?;
        let one = list
            .things
            .iter()
            .find(|one| one.id == id)
            .ok_or_else(ApiError::not_found)?;
        let text = body_in(&mut tx, &one.hash).await?.unwrap_or_default();
        let written: Written = serde_json::from_str(&text).map_err(DbError::from)?;
        let What::Page { slug, .. } = written.what else {
            return Err(ApiError::bad_request("invalid").into());
        };
        let own = Target::page(&id);
        let found = addresses::in_the_way(&mut tx, &site, &slug, Some(&own)).await?;
        let found = found
            .filter(|found| found.kind == "page")
            .and_then(|found| found.id);
        let found =
            found.ok_or_else(|| ApiError::conflict("No page of this website is in the way."))?;
        let (page, _) = pages::trash_in(&mut tx, &found).await?;
        let (by, ip) = (user.0.user_id.as_str(), ip.to_string());
        let event = Target::page(&found).event("trash");
        audit::record(
            &mut *tx,
            &event,
            Some(by),
            Some(&found),
            Some(&ip),
            Some(&page.title),
        )
        .await?;
    }
    tx.commit().await.map_err(DbError::from)?;
    take::run(&state, &site, By::Click).await?;
    Ok(Json(json!({})))
}

// ---- Asking --------------------------------------------------------------

/// Say something to head office with the secret of this location.
async fn say(state: &AppState, home: &Home, path: &str, body: &Value) -> Result<Value, Trouble> {
    let token = unseal(state.secret.as_ref(), &home.site_id, &home.sealed_token)?;
    let answer = call(state, &home.address, path, Some(&token), body, 64 * 1024).await?;
    Ok(serde_json::from_slice(&answer).unwrap_or_default())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ValuesBody {
    values: Map<String, Value>,
}
impl WireBody for ValuesBody {
    const MAX_BYTES: usize = 64 * 1024;
    fn validate(&self) -> Res<()> {
        match values_ok(&Value::Object(self.values.clone())) {
            true => Ok(()),
            false => Err(Fail::field(
                "values",
                "One of these is too long or has signs that no text has.",
            )),
        }
    }
}

async fn values(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(site): Path<String>,
    Wire(body): Wire<ValuesBody>,
) -> Res<Json<Value>> {
    let home = read_for(&state, &user, &site).await?;
    let body = json!({ "values": body.values });
    say(&state, &home, "values", &body).await?;
    take::run(&state, &site, By::News).await?;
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
}
impl WireBody for RequestBody {
    const MAX_BYTES: usize = 16 * 1024;
    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

/// Ask for a service, or for something of one's own to go online.
async fn request(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(site): Path<String>,
    Wire(body): Wire<RequestBody>,
) -> Res<Json<Value>> {
    let home = read_for(&state, &user, &site).await?;
    let mut text = None;
    if body.kind == "content" {
        let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
        let kept = home::kept_in(&mut conn, &site).await?;
        let kept = kept.iter().find(|kept| kept.id == body.thing);
        let kept = kept.ok_or_else(ApiError::not_found)?;
        let written = thing::any_in(&mut conn, &site, &kept.kind, &kept.id).await?;
        let written = written.ok_or_else(ApiError::not_found)?;
        text = Some(serde_json::to_string(&written).map_err(DbError::from)?);
    }
    let said = json!({
        "kind": body.kind, "thing": body.thing, "reason": body.reason, "day": body.day, "body": text,
    });
    let done = say(&state, &home, "request", &said).await?;
    let mut tx = user.begin(&state.pool).await?;
    let (by, ip) = (user.0.user_id.as_str(), ip.to_string());
    let event = "brand.asked";
    audit::record(
        &mut *tx,
        event,
        Some(by),
        Some(&body.thing),
        Some(&ip),
        Some(&body.kind),
    )
    .await?;
    tx.commit().await.map_err(DbError::from)?;
    // Its own list knows of the request, and of what is done already.
    take::run(&state, &site, By::News).await?;
    Ok(Json(done))
}

/// Turn the extension on for a site that joins from the command line.
pub(super) async fn turn_on_in(conn: &mut SqliteConnection, site: &str) -> Result<(), DbError> {
    if is_on(conn, site).await? {
        return Ok(());
    }
    match extensions::install(conn, site, super::EXTENSION, &Map::new()).await {
        Ok(_) | Err(DbError::Conflict) => {}
        Err(error) => return Err(error),
    }
    extensions::set_enabled(conn, site, super::EXTENSION, true)
        .await
        .map(drop)
}
