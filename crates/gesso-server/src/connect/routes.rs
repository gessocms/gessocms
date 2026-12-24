//! What the editor asks: the consent page, the list of connections, keys and
//! limits. Everybody who can sign in may connect an app for themselves; it
//! never gets more rights than they have.

use super::clients::plain_name;
use super::oauth::{self, NotShown, Request};
use super::reach::{self, Reach};
use super::{tools, words};
use crate::auth::AuthUser;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, post, put};
use axum::{Extension, Json, Router};
use gesso_core::roles::Permission;
use gesso_db::connections::{self, Level, Limits, Listed, NewKey};
use gesso_db::{audit, users, DbError};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Days until a key ends that somebody can choose.
const KEY_DAYS: [i64; 3] = [30, 90, 365];
const KEY: &str = "gso_";

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/connect", get(list))
        .route("/connect/check", post(check))
        .route("/connect/request", post(request))
        .route("/connect/decision", post(decision))
        .route("/connect/keys", post(add_key))
        .route("/connect/limits", put(set_limits))
        .route("/connect/{id}", delete(end))
}

/// A level that exists here, and whether this person may give it away.
#[derive(Serialize)]
struct Offered {
    level: Level,
    allowed: bool,
    /// What it adds to the one before, by the titles of its tools.
    tools: Vec<&'static str>,
}

fn offered(state: &AppState, user: &AuthUser) -> Vec<Offered> {
    tools::levels(state.connect.tools)
        .into_iter()
        .map(|(level, tools)| Offered {
            level,
            allowed: level.within(user.0.role) == level,
            tools,
        })
        .collect()
}

/// 422 unless this person may give this level away.
fn check_level(state: &AppState, user: &AuthUser, level: Level) -> Res<()> {
    let may = offered(state, user)
        .iter()
        .any(|one| one.level == level && one.allowed);
    match may {
        true => Ok(()),
        false => Err(Fail::field("level", words::consent::NOT_YOURS)),
    }
}

/// The site apps work on: the one the dashboard shows.
async fn site(state: &AppState) -> Res<(String, String)> {
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let id = gesso_db::sites::first_id_in(&mut conn)
        .await?
        .ok_or_else(|| cannot(words::consent::NO_SITE))?;
    let site = gesso_db::sites::get_in(&mut conn, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok((site.id, site.name))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Line {
    #[serde(flatten)]
    connection: Listed,
    /// What it may do now, which can be less than what was agreed to.
    may: Level,
    mine: bool,
}

async fn list(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> Res<Json<Value>> {
    let everybody = user.can(Permission::ManageTeam);
    let own = (!everybody).then_some(user.0.user_id.as_str());
    let now = gesso_db::now_ms();
    let connections: Vec<Line> = connections::list(&state.pool, own, now)
        .await?
        .into_iter()
        .filter_map(|connection| {
            let role = users::parse_role(&connection.role)?;
            Some(Line {
                may: Level::parse(&connection.level)?.within(role),
                mine: connection.user_id == user.0.user_id,
                connection,
            })
        })
        .collect();
    let limits = match user.can(Permission::ManageSettings) {
        true => Some(connections::limits(&state.pool).await?),
        false => None,
    };
    Ok(Json(json!({
        "address": oauth::address(&state),
        "levels": offered(&state, &user),
        "connections": connections,
        "limits": limits,
    })))
}

async fn check(State(state): State<AppState>) -> Json<Value> {
    let reach: Reach = reach::check(&state).await;
    Json(json!({ "reach": reach }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AskBody {
    /// The query of the link the app opened.
    query: String,
}

impl WireBody for AskBody {
    const MAX_BYTES: usize = 16 * 1024;
    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

/// What the consent page shows.
async fn request(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Wire(body): Wire<AskBody>,
) -> Res<Json<Value>> {
    let (_, site) = site(&state).await?;
    let asked = match Request::read(&state, &user.0.user_id, &body.query).await {
        Ok(asked) => asked,
        Err(not) => return not_shown(not),
    };
    Ok(Json(json!({
        "app": asked.client.name,
        "from": asked.client.host,
        "returnTo": asked.back.host,
        "local": asked.back.local,
        "site": site,
        "person": user.0.name,
        "levels": offered(&state, &user),
    })))
}

/// A mistake of the app goes back to the app. Any other is for the person.
fn not_shown(not: NotShown) -> Res<Json<Value>> {
    match not {
        NotShown::Back(to) => Ok(Json(json!({ "redirect": to.as_str() }))),
        NotShown::Here(message) => Err(cannot(&message)),
    }
}

fn cannot(message: &str) -> Fail {
    Fail::Body(
        StatusCode::UNPROCESSABLE_ENTITY,
        Box::new(json!({ "error": "not_connectable", "message": message })),
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DecisionBody {
    query: String,
    /// Left out when the person says no.
    level: Option<Level>,
}

impl WireBody for DecisionBody {
    const MAX_BYTES: usize = 16 * 1024;
    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

async fn decision(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Wire(body): Wire<DecisionBody>,
) -> Res<Json<Value>> {
    if let Some(level) = body.level {
        check_level(&state, &user, level)?;
    }
    let (site, _) = site(&state).await?;
    let asked = match Request::read(&state, &user.0.user_id, &body.query).await {
        Ok(asked) => asked,
        Err(not) => return not_shown(not),
    };
    let to = match body.level {
        Some(level) => asked.allowed(&state, &user.0, &site, level).await?,
        None => asked.denied(&state),
    };
    Ok(Json(json!({ "redirect": to.as_str() })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KeyBody {
    name: String,
    level: Level,
    /// Days until it ends. `null` for a key that stays.
    days: Option<i64>,
}

impl WireBody for KeyBody {
    const MAX_BYTES: usize = 1024;
    fn validate(&self) -> Res<()> {
        if plain_name(&self.name).is_empty() {
            return Err(Fail::field("name", words::keys::NAME));
        }
        if self.name.chars().count() > super::clients::MAX_NAME {
            return Err(Fail::field("name", words::keys::NAME_LONG));
        }
        if self.days.is_some_and(|days| !KEY_DAYS.contains(&days)) {
            return Err(Fail::field("days", words::keys::DAYS));
        }
        Ok(())
    }
}

/// The only answer that ever holds the key.
async fn add_key(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Wire(body): Wire<KeyBody>,
) -> Res<(StatusCode, Json<Value>)> {
    check_level(&state, &user, body.level)?;
    let (site, _) = site(&state).await?;
    let key = format!("{KEY}{}", oauth::random::<32>()?);
    let now = gesso_db::now_ms();
    let new = NewKey {
        site_id: &site,
        user_id: &user.0.user_id,
        name: &plain_name(&body.name),
        level: body.level,
        strong: user.0.strong,
        token_hash: &crate::auth::hash_secret(&key),
        expires_at: body.days.map(|days| now + days * 24 * 60 * 60 * 1000),
    };
    let id = connections::add_key(&state.pool, &new, Some(&ip.to_string()), now).await?;
    Ok((StatusCode::CREATED, Json(json!({ "id": id, "key": key }))))
}

async fn end(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
) -> Res<StatusCode> {
    let me = user.0.user_id.as_str();
    let own = (!user.can(Permission::ManageTeam)).then_some(me);
    let ip = ip.to_string();
    match connections::end(&state.pool, &id, own, Some(me), Some(&ip)).await? {
        true => Ok(StatusCode::NO_CONTENT),
        false => Err(ApiError::not_found().into()),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct LimitsBody {
    per_minute: i64,
    per_day: i64,
    kilobytes: i64,
}

impl WireBody for LimitsBody {
    const MAX_BYTES: usize = 512;
    fn validate(&self) -> Res<()> {
        for (field, value, most) in [
            ("perMinute", self.per_minute, 600),
            ("perDay", self.per_day, 100_000),
            ("kilobytes", self.kilobytes, 1024),
        ] {
            if !(1..=most).contains(&value) {
                return Err(Fail::field(field, words::keys::range(most)));
            }
        }
        Ok(())
    }
}

async fn set_limits(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Wire(body): Wire<LimitsBody>,
) -> Res<Json<Limits>> {
    user.require(Permission::ManageSettings)?;
    let limits = Limits {
        per_minute: body.per_minute,
        per_day: body.per_day,
        kilobytes: body.kilobytes,
        ..connections::limits(&state.pool).await?
    };
    let detail = format!(
        "{} a minute, {} a day, {} KB",
        limits.per_minute, limits.per_day, limits.kilobytes
    );
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    connections::set_limits_in(&mut tx, &limits).await?;
    audit::record(
        &mut *tx,
        "connection.limits",
        Some(&user.0.user_id),
        None,
        Some(&ip.to_string()),
        Some(&detail),
    )
    .await?;
    tx.commit().await.map_err(DbError::from)?;
    Ok(Json(limits))
}
