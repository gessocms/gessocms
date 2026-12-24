//! How long sessions last, ending them everywhere, and new browsers.
use super::*;
use axum::http::HeaderMap;
use gesso_db::browsers;
use gesso_db::lifetimes::{self, Lifetimes};
use gesso_db::sessions::Asked;

fn current(headers: &HeaderMap) -> Res<[u8; 32]> {
    session::token_from_headers(headers)
        .map(session::hash_token)
        .ok_or_else(|| ApiError::unauthorized().into())
}

/// End every session of the person who asks, this one included, and their AI
/// apps and keys if they say so.
pub(super) async fn logout_everywhere(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    body: axum::body::Bytes,
) -> Res<Response> {
    let body = Others::read(&body)?;
    let from = ip.to_string();
    let apps = apps(body.end_connections, &from);
    sessions::revoke_all_for_user(&state.pool, &user.user_id, apps).await?;
    audit_event(&state, "logout_everywhere", Some(&user.user_id), ip, None).await;
    let mut res = Json(json!({ "ok": true })).into_response();
    if let Ok(gone) = HeaderValue::from_str(&session::clear_cookie()) {
        res.headers_mut().append(header::SET_COOKIE, gone);
    }
    Ok(res)
}

/// An owner ends every session of somebody else, and their AI apps and keys:
/// a lost laptop has those as well.
pub(super) async fn end_for_member(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Extension(AuthUser(me)): Extension<AuthUser>,
    Path(id): Path<String>,
) -> Res<Json<Value>> {
    let user = users::get(&state.pool, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let ip = ip.to_string();
    let apps = Apps::EndBy(&me.user_id, Some(&ip));
    let ended = sessions::revoke_all_for_user(&state.pool, &user.id, apps).await?;
    audit::record(
        &mut *gesso_db::turn(&state.pool).await?,
        "session_ended_by_owner",
        Some(&me.user_id),
        Some(&user.id),
        Some(&ip),
        None,
    )
    .await?;
    Ok(Json(json!({ "ended": ended })))
}

fn limits_json(limits: Lifetimes) -> Json<Value> {
    const MINUTE: i64 = 60_000;
    Json(json!({
        "idleMinutes": limits.idle / MINUTE,
        "longestMinutes": limits.longest / MINUTE,
    }))
}

pub(super) async fn limits(State(state): State<AppState>) -> Res<Json<Value>> {
    Ok(limits_json(lifetimes::get(&state.pool).await?))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Limits {
    idle_minutes: u32,
    longest_minutes: u32,
}

impl Limits {
    fn lifetimes(&self) -> Lifetimes {
        Lifetimes {
            idle: i64::from(self.idle_minutes) * 60_000,
            longest: i64::from(self.longest_minutes) * 60_000,
        }
    }
}

impl WireBody for Limits {
    const MAX_BYTES: usize = 256;
    fn validate(&self) -> Res<()> {
        if self.lifetimes().valid() {
            Ok(())
        } else {
            Err(ApiError::unprocessable(
                "Choose at least 15 minutes without use and one hour in all, at most 90 days, \
                 and no longer without use than in all.",
            )
            .into())
        }
    }
}

pub(super) async fn set_limits(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Extension(AuthUser(me)): Extension<AuthUser>,
    headers: HeaderMap,
    Wire(body): Wire<Limits>,
) -> Res<Json<Value>> {
    let limits = body.lifetimes();
    lifetimes::set(
        &state.pool,
        Asked::By(&me),
        limits,
        &current(&headers)?,
        &me.user_id,
        Some(&ip.to_string()),
        now(),
    )
    .await?;
    Ok(limits_json(limits))
}

pub(super) async fn has_strangers(state: &AppState, user: &str, headers: &HeaderMap) -> Res<bool> {
    let found = browsers::strangers(&state.pool, user, &current(headers)?).await?;
    Ok(!found.is_empty())
}

/// New browsers this person has not answered for.
pub(super) async fn strangers(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    headers: HeaderMap,
) -> Res<Json<Value>> {
    let found = browsers::strangers(&state.pool, &user.user_id, &current(&headers)?).await?;
    let list: Vec<Value> = found
        .iter()
        .map(|b| json!({ "id": b.id, "label": b.label, "at": b.first_at }))
        .collect();
    Ok(Json(json!({ "browsers": list })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Answer {
    id: String,
    mine: bool,
}

impl WireBody for Answer {
    const MAX_BYTES: usize = 256;
    fn validate(&self) -> Res<()> {
        check_len(&self.id, 64)
    }
}

pub(super) async fn answer(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Wire(body): Wire<Answer>,
) -> Res<Json<Value>> {
    let session = current(&headers)?;
    let from = ip.to_string();
    let answered = browsers::answer(
        &state.pool,
        &user.user_id,
        &session,
        &body.id,
        body.mine,
        Apps::End(Some(&from)),
    );
    if !answered.await? {
        return Err(ApiError::not_found().into());
    }
    let detail = if body.mine {
        "it was them"
    } else {
        "not them, signed out"
    };
    let actor = Some(user.user_id.as_str());
    audit_event(
        &state,
        "login_new_browser_answered",
        actor,
        ip,
        Some(detail),
    )
    .await;
    Ok(Json(json!({ "ok": true })))
}
