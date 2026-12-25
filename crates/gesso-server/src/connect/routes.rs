//! What the editor asks: the consent page, the list of connections, keys and
//! limits. Everybody who can sign in may connect an app for themselves; it
//! never gets more rights than they have.

use super::clients::{plain_name, source};
use super::notice;
use super::oauth::{self, NotShown, Request};
use super::reach::{self, Reach};
use super::{tools, words};
use crate::auth::AuthUser;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, post, put};
use axum::{Extension, Json, Router};
use gesso_core::roles::Permission;
use gesso_db::connections::{self, Level, Limits, Listed, NewKey, OfApp};
use gesso_db::sessions::Asked;
use gesso_db::{audit, users, DbError};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Days until a key ends that somebody can choose.
const KEY_DAYS: [i64; 3] = [30, 90, 365];
const KEY: &str = "gso_";

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/connect", get(list))
        .route("/connect/others", get(others))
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
    /// Host of the description of the app: the one thing about it that is
    /// proven, and all there is to tell apps on people's computers apart.
    source: String,
    /// What it may do now, which can be less than what was agreed to.
    may: Level,
    mine: bool,
    /// It does not work until the person confirms it with a second step.
    stopped: bool,
}

fn lines(found: Vec<Listed>, me: &str) -> Vec<Line> {
    let line = |connection: Listed| {
        let role = users::parse_role(&connection.role)?;
        Some(Line {
            may: Level::parse(&connection.level)?.within(role),
            mine: connection.user_id == me,
            stopped: connection.is_stopped(),
            source: source(&connection.client_id),
            connection,
        })
    };
    found.into_iter().filter_map(line).collect()
}

/// A part of the connections of other people, and where the next part begins.
async fn page(
    state: &AppState,
    me: &str,
    after: Option<(i64, &str)>,
) -> Res<(Vec<Line>, Option<String>)> {
    let now = gesso_db::now_ms();
    let mut found = connections::of_others(&state.pool, me, after, now).await?;
    let more = found.len() > connections::PAGE;
    found.truncate(connections::PAGE);
    let next = found.last().filter(|_| more);
    let next = next.map(|last| format!("{}-{}", last.created_at, last.id));
    Ok((lines(found, me), next))
}

/// Everything the person has, and the beginning of what others have for people
/// who manage the team.
async fn list(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> Res<Json<Value>> {
    let me = user.0.user_id.as_str();
    let own = connections::of_person(&state.pool, me, gesso_db::now_ms()).await?;
    let mut connections = lines(own, me);
    let mut next = None;
    if user.can(Permission::ManageTeam) {
        let (others, more) = page(&state, me, None).await?;
        connections.extend(others);
        next = more;
    }
    let limits = match user.can(Permission::ManageSettings) {
        true => Some(connections::limits(&state.pool).await?),
        false => None,
    };
    Ok(Json(json!({
        "address": oauth::address(&state),
        "levels": offered(&state, &user),
        "connections": connections,
        "next": next,
        "limits": limits,
    })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct After {
    after: String,
}

async fn others(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Query(asked): Query<After>,
) -> Res<Json<Value>> {
    user.require(Permission::ManageTeam)?;
    let after = asked
        .after
        .split_once('-')
        .and_then(|(at, id)| Some((at.parse().ok()?, id)))
        .ok_or_else(|| ApiError::bad_request("invalid cursor"))?;
    let (connections, next) = page(&state, &user.0.user_id, Some(after)).await?;
    Ok(Json(json!({ "connections": connections, "next": next })))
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

/// What the person has already, as far as it matters for one more app.
struct Has {
    all: i64,
    /// With the same app.
    same: Vec<connections::Earlier>,
}

impl Has {
    async fn read(state: &AppState, user: &AuthUser, site: &str, asked: &Request) -> Res<Self> {
        let now = gesso_db::now_ms();
        let app = OfApp {
            site_id: site,
            user_id: &user.0.user_id,
            client_id: &asked.client.id,
            host: &asked.back.host,
        };
        let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
        Ok(Self {
            same: app.connections(&mut conn, now).await?,
            all: connections::count(&mut conn, app.user_id, now).await?,
        })
    }

    fn full(&self, replace: bool) -> bool {
        let goes = if replace { self.same.len() as i64 } else { 0 };
        self.all - goes >= connections::MAX_PER_PERSON
    }

    /// For the offer to replace them. `null` without any.
    fn offer(&self) -> Value {
        let Some(last) = self.same.first() else {
            return Value::Null;
        };
        json!({
            "count": self.same.len(),
            "createdAt": last.created_at,
            "lastUsedAt": self.same.iter().filter_map(|one| one.last_used_at).max(),
        })
    }
}

/// What the consent page shows. It never sends the browser anywhere by itself:
/// anybody can write a description that lists their own page as the way back,
/// so a person looks at the host and presses a button first.
async fn request(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Wire(body): Wire<AskBody>,
) -> Res<Json<Value>> {
    let (site_id, site) = site(&state).await?;
    let asked = match Request::read(&state, &user.0.user_id, &body.query).await {
        Ok(asked) => asked,
        Err(NotShown::Here(message)) => return Err(cannot(&message)),
        Err(NotShown::Back(faulty)) => {
            return Ok(Json(json!({
                "app": faulty.client.name,
                "from": faulty.client.host,
                "returnTo": faulty.back.host,
                "local": faulty.back.local,
                "problem": words::consent::faulty(faulty.why),
                "back": faulty.to.as_str(),
            })))
        }
    };
    let has = Has::read(&state, &user, &site_id, &asked).await?;
    Ok(Json(json!({
        "app": asked.client.name,
        "from": asked.client.host,
        "returnTo": asked.back.host,
        "local": asked.back.local,
        "site": site,
        "person": user.0.name,
        "levels": offered(&state, &user),
        "same": has.offer(),
        "full": has.full(false),
    })))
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
    /// End what the person already has with this app.
    #[serde(default)]
    replace: bool,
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
        Err(NotShown::Here(message)) => return Err(cannot(&message)),
        // The person pressed a button, and saw where it leads.
        Err(NotShown::Back(faulty)) => return Ok(Json(json!({ "redirect": faulty.to.as_str() }))),
    };
    let to = match body.level {
        Some(level) => {
            let has = Has::read(&state, &user, &site, &asked).await?;
            if has.full(body.replace) {
                return Err(cannot(&words::full(connections::MAX_PER_PERSON)));
            }
            asked
                .allowed(&state, &user.0, &site, level, body.replace)
                .await?
        }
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
        check_key(&self.name, self.days)
    }
}

/// What a key for an app and one for the API have in common.
pub(crate) fn check_key(name: &str, days: Option<i64>) -> Res<()> {
    if plain_name(name).is_empty() {
        return Err(Fail::field("name", words::keys::NAME));
    }
    if name.chars().count() > super::clients::MAX_NAME {
        return Err(Fail::field("name", words::keys::NAME_LONG));
    }
    if days.is_some_and(|days| !KEY_DAYS.contains(&days)) {
        return Err(Fail::field("days", words::keys::DAYS));
    }
    Ok(())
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
    let made = connections::add_key(
        &state.pool,
        Asked::By(&user.0),
        &new,
        Some(&ip.to_string()),
        now,
    )
    .await?
    .ok_or_else(|| Fail::field("name", words::full(connections::MAX_PER_PERSON)))?;
    notice::connected(&state, &made).await;
    let made = json!({ "id": made.id, "key": key });
    Ok((StatusCode::CREATED, Json(made)))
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
    match connections::end(
        &state.pool,
        Asked::By(&user.0),
        &id,
        own,
        Some(me),
        Some(&ip),
    )
    .await?
    {
        true => Ok(StatusCode::NO_CONTENT),
        false => Err(ApiError::not_found().into()),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct LimitsBody {
    per_minute: i64,
    per_day: i64,
    edits: i64,
    kilobytes: i64,
}

impl WireBody for LimitsBody {
    const MAX_BYTES: usize = 512;
    fn validate(&self) -> Res<()> {
        for (field, value, most) in [
            ("perMinute", self.per_minute, 600),
            ("perDay", self.per_day, 100_000),
            // More than the list of tools says would never be sent.
            ("edits", self.edits, 100),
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
        edits: body.edits,
        kilobytes: body.kilobytes,
    };
    let detail = format!(
        "{} a minute, {} a day, {} edits in a call, {} KB",
        limits.per_minute, limits.per_day, limits.edits, limits.kilobytes
    );
    let mut tx = user.begin(&state.pool).await?;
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
