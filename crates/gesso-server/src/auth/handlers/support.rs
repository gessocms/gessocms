//! The door for support: an owner gives a link to one named person, who can
//! look or help until a time the owner chose. See [`gesso_db::support`].

use super::{
    check_lock, devices, header, internal, json, now, now_u64, session, ApiError, AppState, Asked,
    Audit, AuthUser, Caller, ClientIp, Deserialize, Extension, HeaderMap, IntoResponse, Json, Path,
    Res, Response, State, StatusCode, Value, Wire, WireBody,
};
use axum::http::HeaderValue;
use gesso_db::support::{self, Level, New, Visit};
use std::net::IpAddr;

const MOST_NAME: usize = 60;
const MOST_REASON: usize = 200;

fn shown(visit: &Visit) -> Value {
    let ended = visit
        .ended_at
        .or((visit.until <= now()).then_some(visit.until));
    json!({
        "id": visit.id,
        "name": visit.name,
        "reason": visit.reason,
        "level": visit.level,
        "madeBy": visit.made_by,
        "createdAt": visit.created_at,
        "until": visit.until,
        "openedAt": visit.opened_at,
        "endedAt": ended,
        // The activity log knows what they did under this one.
        "person": visit.user_id,
    })
}

pub(super) async fn list(State(state): State<AppState>) -> Res<Json<Value>> {
    let visits = support::list(&state.pool).await?;
    Ok(Json(
        json!({ "visits": visits.iter().map(shown).collect::<Vec<_>>() }),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Open {
    name: String,
    reason: String,
    level: String,
    hours: u32,
}

impl WireBody for Open {
    const MAX_BYTES: usize = 4 * 1024;

    fn validate(&self) -> Res<()> {
        let bad = |message| Err(ApiError::unprocessable(message).into());
        let name = gesso_core::names::clean(&self.name);
        if !name.is_some_and(|name| name.chars().count() <= MOST_NAME) {
            return bad("Enter the name of the person, up to 60 characters.");
        }
        let reason = self.reason.trim();
        if reason.is_empty() || reason.chars().count() > MOST_REASON {
            return bad("Say what the person comes for, in up to 200 characters.");
        }
        if Level::parse(&self.level).is_none() {
            return bad("invalid request");
        }
        if !(1..=support::MOST_HOURS).contains(&self.hours) {
            return bad("Choose a time of up to seven days.");
        }
        Ok(())
    }
}

pub(super) async fn open(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Extension(AuthUser(me)): Extension<AuthUser>,
    Wire(body): Wire<Open>,
) -> Res<Response> {
    let token = session::new_token().map_err(internal)?;
    let until = now() + i64::from(body.hours) * 3_600_000;
    let name = gesso_core::names::clean(&body.name).unwrap_or_default();
    // One line, for the log and the mail.
    let reason = body.reason.split_whitespace().collect::<Vec<_>>().join(" ");
    let new = New {
        name: &name,
        reason: &reason,
        level: Level::parse(&body.level).unwrap_or(Level::Look),
        token: &session::hash_token(&token),
        until,
    };
    let ip = ip.to_string();
    let by = Audit {
        actor: Some(&me.user_id),
        ip: Some(&ip),
    };
    let id = support::open(&state.pool, Asked::By(&me), &new, by).await?;
    // The token is shown once; only its hash is stored.
    let answer = Json(json!({ "id": id, "token": token, "until": until }));
    Ok((
        StatusCode::CREATED,
        [(header::CACHE_CONTROL, "no-store")],
        answer,
    )
        .into_response())
}

pub(super) async fn end(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Extension(AuthUser(me)): Extension<AuthUser>,
    Path(id): Path<String>,
) -> Res<StatusCode> {
    let ip = ip.to_string();
    let by = Audit {
        actor: Some(&me.user_id),
        ip: Some(&ip),
    };
    support::end(&state.pool, Asked::By(&me), &id, by).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Link {
    token: String,
}

impl WireBody for Link {
    const MAX_BYTES: usize = 512;

    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

/// Nobody guesses a link, but whoever tries waits like everybody else.
fn wrong(state: &AppState, ip: IpAddr) -> super::Reply {
    let who = Caller::address(ip);
    if let Err(locked) = check_lock(state, &who) {
        return locked;
    }
    state.auth.caller_lock.record_failure(&who, now_u64());
    ApiError::not_found().into()
}

/// What this link opens, before somebody uses it up.
pub(super) async fn look(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Wire(body): Wire<Link>,
) -> Res<Json<Value>> {
    let hash = session::hash_token(&body.token);
    let Some(visit) = support::of_link(&state.pool, &hash, now()).await? else {
        return Err(wrong(&state, ip));
    };
    Ok(Json(json!({
        "name": visit.name,
        "reason": visit.reason,
        "level": visit.level,
        "until": visit.until,
        "madeBy": visit.made_by,
        "site": gesso_db::sites::first_name(&state.pool).await?,
    })))
}

pub(super) async fn enter(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Wire(body): Wire<Link>,
) -> Res<Response> {
    let token = session::new_token().map_err(internal)?;
    let entered = support::enter(
        &state.pool,
        &session::hash_token(&body.token),
        &session::hash_token(&token),
        &devices::label(&headers),
        &ip.to_string(),
    )
    .await?;
    let Some((visit, owners)) = entered else {
        return Err(wrong(&state, ip));
    };
    if let Err(error) = tell(&state, &visit, &owners).await {
        tracing::error!(%error, "could not tell the owners about a visit");
    }
    let mut answer = Json(json!({ "until": visit.until })).into_response();
    let cookie = session::set_cookie(&token, visit.until - now());
    if let Ok(cookie) = HeaderValue::from_str(&cookie) {
        answer.headers_mut().append(header::SET_COOKIE, cookie);
    }
    Ok(answer)
}

async fn tell(state: &AppState, visit: &Visit, owners: &[String]) -> Result<(), gesso_db::DbError> {
    let subject = format!("{} from support came in", visit.name);
    let may = match Level::parse(&visit.level) {
        Some(Level::Change) => "can change and publish pages and the design",
        _ => "can only look",
    };
    let body = format!(
        "{} came in with the link that {} made: {}\n\n\
         Until {}, this person {may}. Settings, people and backups stay shut.\n\n\
         What they do is written down. You can read it, and end the visit, under Settings, People:\n\
         {}/editor/\n",
        visit.name,
        visit.made_by.as_deref().unwrap_or("an owner"),
        visit.reason,
        crate::datadir::readable_time(visit.until),
        state.origin
    );
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    for owner in owners {
        crate::mail::to_account(&mut tx, owner, &subject, &body).await?;
    }
    tx.commit().await?;
    Ok(())
}
