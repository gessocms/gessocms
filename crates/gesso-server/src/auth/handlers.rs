//! `/api/auth/*` routes.
//!
//! Passkey sign-in uses discoverable credentials, so no username is sent and none can
//! be enumerated. Every sign-in failure returns the same 401.

mod devices;
mod forgot;
mod moving;
mod password;
mod roles;
mod session_rules;
mod sso;
mod support;
mod two_factor;

pub(crate) use forgot::reset_letter;
pub(crate) use moving::Waiting;
pub(crate) use password::{hash_for_link, opens_link};

use super::arrival::{self, Cookies, Method};
use super::caller::Caller;
use super::guard::{self, AuthUser};
use super::session;
use super::setup::Requester;
use super::webauthn::{self, b64url, b64url_decode, sha256, Expect};
use crate::http::{ApiError, AppState, ClientIp};
use axum::body::to_bytes;
use axum::extract::{DefaultBodyLimit, FromRequest, Path, Request, State};
use axum::http::header::{self, HeaderMap, HeaderValue};
use axum::http::StatusCode;
use axum::middleware;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post};
use axum::{Extension, Json, Router};
use gesso_core::reach::Place;
use gesso_core::roles::{Permission, Role};
use gesso_db::connections::Apps;
use gesso_db::own_roles::{Given, OwnRole};
use gesso_db::sessions::Asked;
use gesso_db::users::{self, Audit, NewAccount, NewPasswordAccount};
use gesso_db::{audit, sessions, DbError};
use serde::Deserialize;
use serde_json::{json, Value};
use std::net::IpAddr;

const CHALLENGE_TTL_MS: i64 = 2 * 60_000;
/// Pending challenges one client address may hold.
const MAX_PENDING_PER_IP: i64 = 5;
/// Pending challenges overall; past this the oldest are evicted.
pub(super) const MAX_PENDING_CHALLENGES: i64 = 1000;
const BODY_LIMIT: usize = 16 * 1024;
const DEFAULT_INVITE_HOURS: u32 = 72;
const MAX_INVITE_HOURS: u32 = 24 * 14;

pub fn router(state: AppState) -> Router<AppState> {
    let public = Router::new()
        .route("/status", get(status))
        .route("/setup", post(password::setup))
        .route("/setup/begin", post(setup_begin))
        .route("/setup/finish", post(setup_finish))
        .route("/password/login", post(password::login))
        .route("/password/recover", post(password::recover))
        .route("/password/forgot", post(forgot::ask))
        .route("/login/begin", post(login_begin))
        .route("/login/finish", post(login_finish))
        .route("/invite/accept", post(password::invite_accept))
        .route("/invite/look", post(invite_look))
        .route("/invite/begin", post(invite_begin))
        .route("/invite/finish", post(invite_finish))
        .route("/support/look", post(support::look))
        .route("/support/enter", post(support::enter))
        .route("/sso/begin", post(sso::begin));
    let signed_in = Router::new()
        .route("/account", get(devices::list).post(devices::profile))
        .route("/devices/revoke", post(devices::revoke))
        .route("/keys/rename", post(devices::rename))
        .route("/keys/verify", post(devices::begin))
        .route("/keys/enroll", post(devices::enroll))
        .route("/keys/remove", post(devices::drop_key))
        .route("/keys/change", post(devices::change))
        .route("/keys/finish", post(devices::finish))
        .route("/password/begin", post(password::begin))
        .route("/password", get(password::status).post(password::configure))
        .route("/two-factor/disable", post(two_factor::disable))
        .route("/two-factor/codes", post(two_factor::codes))
        .route("/sso/mine", get(sso::mine))
        .route("/sso/connect", post(sso::connect))
        .route("/sso/disconnect", post(sso::disconnect))
        .route("/me", get(me))
        .route("/logout/others", post(logout_others))
        .route(
            "/browsers",
            get(session_rules::strangers).post(session_rules::answer),
        )
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            guard::any_user,
        ));
    let enrolling = Router::new()
        .route("/two-factor", get(two_factor::status))
        .route("/two-factor/begin", post(two_factor::begin))
        .route("/two-factor/enable", post(two_factor::enable))
        .route("/logout", post(logout))
        .route("/logout/everywhere", post(session_rules::logout_everywhere))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            guard::enrolling,
        ));
    let owner = Router::new()
        .route("/invites", get(list_invites).post(create_invite))
        .route("/invites/{id}", axum::routing::delete(cancel_invite))
        .route("/support", get(support::list).post(support::open))
        .route("/support/{id}", axum::routing::delete(support::end))
        .route("/roles", get(roles::list).post(roles::create))
        .route("/roles/places", post(roles::names))
        .route(
            "/roles/{id}",
            axum::routing::put(roles::change).delete(roles::remove),
        )
        .route("/users", get(list_users))
        .route("/users/{id}", patch(set_role).delete(remove_user))
        .route(
            "/users/{id}/reset",
            post(password::issue_reset).delete(password::end_reset),
        )
        .route("/password/by-mail", get(forgot::allowed).put(forgot::allow))
        .route("/users/{id}/logout", post(session_rules::end_for_member))
        .route(
            "/sso",
            get(sso::settings).put(sso::save).delete(sso::remove),
        )
        .route("/sso/required", axum::routing::put(sso::require))
        .route(
            "/sso/removed/{id}",
            axum::routing::delete(sso::let_in_again),
        )
        .route(
            "/sessions/policy",
            get(session_rules::limits).put(session_rules::set_limits),
        )
        .route(
            "/two-factor/policy",
            get(two_factor::policy).put(two_factor::set_policy),
        )
        .route_layer(middleware::from_fn_with_state(state, guard::owner));
    Router::new()
        .merge(public)
        .merge(signed_in)
        .merge(enrolling)
        .merge(owner)
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
}

/// The way back from the identity provider can take longer than other requests.
/// A whole site on its way here takes as long as any upload.
pub fn moving_router() -> Router<AppState> {
    Router::new()
        .route(
            "/move",
            post(moving::bring).layer(DefaultBodyLimit::disable()),
        )
        .route("/move/finish", post(moving::settle))
}

pub fn callback_router() -> Router<AppState> {
    Router::new()
        .route("/sso/callback", get(sso::callback))
        .layer(tower_http::timeout::TimeoutLayer::with_status_code(
            StatusCode::REQUEST_TIMEOUT,
            sso::CALLBACK_TIMEOUT,
        ))
}

// ---------------------------------------------------------------- plumbing

/// Handler failure: a plain API error, or a lockout with a retry hint.
enum Reply {
    Api(ApiError),
    Locked(u64),
    /// A field that is wrong, and what to do about it.
    Wrong(&'static str, String),
}

impl From<ApiError> for Reply {
    fn from(e: ApiError) -> Self {
        Reply::Api(e)
    }
}

impl From<DbError> for Reply {
    fn from(e: DbError) -> Self {
        match e {
            DbError::Refused { field, message } => Reply::Wrong(field, message),
            e => Reply::Api(ApiError::from(e)),
        }
    }
}

impl IntoResponse for Reply {
    fn into_response(self) -> Response {
        match self {
            Reply::Api(e) => e.into_response(),
            Reply::Wrong(field, message) => sso::wrong(field, &message),
            Reply::Locked(ms) => {
                let mut res = ApiError::rate_limited().into_response();
                let secs = ms.div_ceil(1000).max(1);
                if let Ok(v) = HeaderValue::from_str(&secs.to_string()) {
                    res.headers_mut().insert(header::RETRY_AFTER, v);
                }
                res
            }
        }
    }
}

type Res<T> = Result<T, Reply>;

/// A request body that has passed, in order: the `Content-Type` check, an
/// explicit per-type size cap (enforced before parsing), strict
/// deserialization into a concrete struct, and field validation.
struct Wire<T>(T);

/// Implemented by every auth request body: a concrete struct with
/// `deny_unknown_fields`, a hard byte cap and bounded string fields.
trait WireBody: serde::de::DeserializeOwned {
    /// Largest accepted body, in bytes.
    const MAX_BYTES: usize;
    /// Field checks run right after parsing.
    fn validate(&self) -> Res<()>;
}

fn bad_request() -> Reply {
    ApiError::unprocessable("invalid request").into()
}

fn is_json(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .is_some_and(|m| m.trim().eq_ignore_ascii_case("application/json"))
}

impl<T: WireBody> FromRequest<AppState> for Wire<T> {
    type Rejection = Reply;

    async fn from_request(req: Request, _: &AppState) -> Res<Self> {
        if !is_json(req.headers()) {
            return Err(ApiError::unsupported_media_type().into());
        }
        // Reject on the declared length before reading anything.
        let declared = req
            .headers()
            .get(header::CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<usize>().ok());
        if declared.is_some_and(|n| n > T::MAX_BYTES) {
            return Err(ApiError::payload_too_large().into());
        }
        // Chunked bodies carry no length: the read itself is capped.
        let bytes = to_bytes(req.into_body(), T::MAX_BYTES)
            .await
            .map_err(|_| Reply::Api(ApiError::payload_too_large()))?;
        if bytes.len() > T::MAX_BYTES {
            return Err(ApiError::payload_too_large().into());
        }
        let value: T = serde_json::from_slice(&bytes).map_err(|_| bad_request())?;
        value.validate()?;
        Ok(Wire(value))
    }
}

/// Bounded length, URL-safe base64 alphabet only (padding tolerated).
fn check_b64(s: &str, max: usize) -> Res<()> {
    let ok = !s.is_empty()
        && s.len() <= max
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'='));
    if ok {
        Ok(())
    } else {
        Err(bad_request())
    }
}

fn check_len(s: &str, max: usize) -> Res<()> {
    if s.len() <= max {
        Ok(())
    } else {
        Err(bad_request())
    }
}

fn now() -> i64 {
    gesso_db::now_ms()
}

fn now_u64() -> u64 {
    u64::try_from(now()).unwrap_or(0)
}

fn internal<E>(_: E) -> Reply {
    Reply::Api(ApiError::internal())
}

/// Whom the sign-in limits count this request against.
async fn caller(
    state: &AppState,
    ip: IpAddr,
    headers: &HeaderMap,
    user: Option<&str>,
) -> Res<Caller> {
    Ok(Caller::of(state, ip, headers, user).await?)
}

fn check_lock(state: &AppState, caller: &Caller) -> Res<()> {
    let lock = &state.auth.caller_lock;
    lock.check(caller, now_u64()).map_err(Reply::Locked)
}

fn valid_name(raw: &str) -> Res<String> {
    let name = gesso_core::names::clean(raw).filter(|name| name.chars().count() <= 64);
    name.ok_or_else(|| ApiError::unprocessable("invalid name").into())
}

fn user_json(u: &users::User) -> Value {
    let mut out = json!({ "id": u.id, "name": u.name, "role": u.role,
        "design": u.access().can(Permission::Design), "createdAt": u.created_at });
    own_json(&mut out, u.own.as_ref());
    out
}

/// A role of the site's own beside `role`, as the team screen and the person
/// themselves have it.
fn own_json(out: &mut Value, own: Option<&OwnRole>) {
    if let Some(own) = own {
        out["roleId"] = json!(own.id);
        out["roleName"] = json!(own.name);
        // Where they work. Not there: everywhere.
        if let Some(places) = own.reach.places() {
            out["places"] = json!(places);
        }
    }
}

/// Display name plus unique email used for password sign-in.
const EMAIL_FIELD_MAX: usize = 254;

/// The address as accounts store it, or nothing when it is none.
pub(super) fn clean_email(raw: &str) -> Option<String> {
    valid_email(raw).ok()
}

fn valid_email(raw: &str) -> Res<String> {
    let email = raw.trim().to_ascii_lowercase();
    if email.len() < 3 || email.len() > EMAIL_FIELD_MAX {
        return Err(ApiError::unprocessable("invalid email").into());
    }
    let Some((local, domain)) = email.split_once('@') else {
        return Err(ApiError::unprocessable("invalid email").into());
    };
    let ok = !local.is_empty()
        && local.len() <= 64
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !email.contains("..")
        && email
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b'+' | b'@'));
    if !ok {
        return Err(ApiError::unprocessable("invalid email").into());
    }
    Ok(email)
}

fn with_cookie(mut res: Response, cookie: &str) -> Response {
    if let Ok(v) = HeaderValue::from_str(cookie) {
        res.headers_mut().append(header::SET_COOKIE, v);
    }
    res
}

/// The coarse name of the browser a request came from.
pub(super) fn device_label(headers: &HeaderMap) -> String {
    devices::label(headers)
}

/// Store a fresh challenge; returns its raw bytes for the client.
async fn issue_challenge(
    state: &AppState,
    caller: &Caller,
    kind: &str,
    payload: &Value,
) -> Res<[u8; 32]> {
    let mut challenge = [0u8; 32];
    getrandom::fill(&mut challenge).map_err(internal)?;
    let t = now();
    let stored = sessions::put_challenge(
        &state.pool,
        &sha256(&challenge),
        kind,
        &payload.to_string(),
        caller.as_str(),
        t,
        t + CHALLENGE_TTL_MS,
        sessions::ChallengeCaps {
            per_ip: MAX_PENDING_PER_IP,
            global: state.auth.max_pending_challenges,
        },
    )
    .await?;
    if !stored {
        return Err(Reply::Locked(5_000));
    }
    Ok(challenge)
}

/// Consume the challenge named in `client_data_json` (single use, expiring).
async fn consume_challenge(
    state: &AppState,
    kind: &str,
    client_data_json: &[u8],
) -> Res<Option<(Vec<u8>, Value)>> {
    let Some(challenge) = webauthn::challenge_from_client_data(client_data_json) else {
        return Ok(None);
    };
    let taken = sessions::take_challenge(&state.pool, &sha256(&challenge), now()).await?;
    Ok(taken
        .filter(|(k, _)| k == kind)
        .and_then(|(_, p)| serde_json::from_str(&p).ok())
        .map(|p| (challenge, p)))
}

fn expect<'a>(state: &'a AppState, challenge: &'a [u8]) -> Expect<'a> {
    Expect {
        challenge,
        origin: &state.auth.origin,
        rp_id: &state.auth.rp_id,
    }
}

fn creation_options(state: &AppState, challenge: &[u8], user_id: &str, name: &str) -> Value {
    json!({
        "challenge": b64url(challenge),
        "rp": { "id": state.auth.rp_id, "name": "GessoCMS" },
        "user": { "id": b64url(user_id.as_bytes()), "name": name, "displayName": name },
        // ES256 where the device has a choice.
        "pubKeyCredParams": [
            { "type": "public-key", "alg": -7 },
            { "type": "public-key", "alg": -257 },
        ],
        "authenticatorSelection": { "residentKey": "required", "userVerification": "required" },
        "attestation": "none",
        "timeout": 60000,
    })
}

async fn start_session(
    state: &AppState,
    user_id: &str,
    credential_id: &str,
    ip: IpAddr,
    headers: &HeaderMap,
) -> Res<Cookies> {
    let token = session::new_token().map_err(internal)?;
    let t = now();
    let limits = gesso_db::lifetimes::get(&state.pool).await?;
    sessions::purge_expired(&state.pool, t).await?;
    if !gesso_db::account::issue(
        &state.pool,
        user_id,
        credential_id,
        &session::hash_token(&token),
        &devices::label(headers),
        t,
        t + limits.longest,
    )
    .await?
    {
        return Err(ApiError::unauthorized().into());
    }
    let from = (ip, headers);
    Ok(arrival::arrive(state, user_id, &token, Method::Passkey, limits, from).await)
}

async fn audit_event(
    state: &AppState,
    event: &str,
    actor: Option<&str>,
    ip: IpAddr,
    detail: Option<&str>,
) {
    let ip = ip.to_string();
    let done = async {
        let mut turn = gesso_db::turn(&state.pool).await?;
        audit::record(&mut *turn, event, actor, None, Some(&ip), detail).await
    };
    if let Err(e) = done.await {
        tracing::error!(error = %e, "audit write failed");
    }
}

/// Count a failed attempt, log it, and return the generic 401.
async fn fail_sign_in(
    state: &AppState,
    from: (IpAddr, &Caller),
    account: Option<&str>,
    event: &str,
    reason: &str,
) -> Reply {
    let (ip, caller) = from;
    let t = now_u64();
    state.auth.caller_lock.record_failure(caller, t);
    if let Some(id) = account {
        let key = (id.to_owned(), caller.clone());
        state.auth.account_lock.record_failure(&key, t);
    }
    log_failure(state, event, account, ip, reason).await;
    Reply::Api(ApiError::unauthorized())
}

/// Like [`fail_sign_in`] for what nobody can guess, such as a link or the
/// signature of a passkey. Only those who are wrong wait for the lock: whoever has the
/// right one is not one of the strangers at the same address.
async fn refuse(
    state: &AppState,
    from: (IpAddr, &Caller),
    account: Option<&str>,
    event: &str,
    reason: &str,
) -> Reply {
    match check_lock(state, from.1) {
        Err(locked) => locked,
        Ok(()) => fail_sign_in(state, from, account, event, reason).await,
    }
}

async fn log_failure(
    state: &AppState,
    event: &str,
    account: Option<&str>,
    ip: IpAddr,
    reason: &str,
) {
    let ip = ip.to_string();
    if let Err(e) = audit::record_failure(&state.pool, event, account, &ip, reason).await {
        tracing::error!(error = %e, "audit write failed");
    }
}

// ----------------------------------------------------------------- status

async fn status(
    State(state): State<AppState>,
    from: Requester,
    headers: HeaderMap,
) -> Res<Json<Value>> {
    let setup_required = users::count(&state.pool).await? == 0;
    let user = guard::session_user(&state, &headers).await;
    let mut body = json!({
        "setupRequired": setup_required,
        "setupTokenRequired": setup_required && state.auth.setup.needs_token(from),
        "user": null,
    });
    if let (true, Some(problem)) = (setup_required, state.config.handed.problem) {
        body["moveProblem"] = problem.into();
    }
    if user.is_none() && gesso_db::reset_mails::possible(&state.pool).await? {
        body["resetByMail"] = true.into();
    }
    // The shape of the brush beside the form. Not the name: a site can be unpublished.
    if let Some(name) = gesso_db::sites::first_name(&state.pool).await? {
        body["brush"] = gesso_core::brush::code(&name).into();
    }
    if let Some(offer) = sso::offer(&state).await? {
        body["sso"] = offer;
    }
    match user {
        // Signed in only as far as getting a second step, one way or another.
        Some(u) if u.needs_two_factor => {
            let ways = gesso_db::sso::stronger(&state.pool, &u.user_id).await?;
            body["twoFactorSetup"] = json!({
                "name": u.name,
                "setUp": ways.set_up,
                "signIn": ways.sign_in,
                "provider": ways.provider,
            });
        }
        Some(u) => {
            body["user"] = me_json(&u);
            // The editor offers its AI only to whoever has set one up.
            if gesso_db::ai::is_set_up(&state.pool, &u.user_id).await?
                || gesso_db::ai_team::open_for(&state.pool, &u)
                    .await?
                    .is_some()
            {
                body["user"]["ai"] = true.into();
            }
            if let Some(until) = u.visits_until {
                body["visit"] =
                    json!({ "until": until, "look": !u.access().can(Permission::Edit) });
            }
            if let Some(told) = state.switch.now().told() {
                body["switch"] = told;
            }
            // The page asks for the list only when there is something on it.
            if session_rules::has_strangers(&state, &u.user_id, &headers).await? {
                body["newBrowser"] = true.into();
            }
        }
        None => {}
    }
    Ok(Json(body))
}

async fn me(Extension(AuthUser(u)): Extension<AuthUser>) -> Json<Value> {
    Json(me_json(&u))
}

fn me_json(user: &sessions::SessionUser) -> Value {
    let mut out = json!({
        "id": user.user_id,
        "name": user.name,
        "role": user.role,
        "permissions": user.access().permissions(),
    });
    own_json(&mut out, user.own.as_ref());
    out
}

/// Whether the AI apps and keys of the person end as well.
fn apps(end: bool, ip: &str) -> Apps<'_> {
    match end {
        true => Apps::End(Some(ip)),
        false => Apps::Stay,
    }
}

/// How many AI apps and keys they have.
async fn connections(state: &AppState, user_id: &str) -> Res<gesso_db::connections::Own> {
    Ok(gesso_db::connections::own(&state.pool, user_id, now()).await?)
}

/// Optional: without a body only sessions end.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Others {
    #[serde(default)]
    end_connections: bool,
}

impl Others {
    fn read(body: &[u8]) -> Res<Self> {
        match body {
            [] => Ok(Self::default()),
            some => Ok(serde_json::from_slice(some).map_err(|_| bad_request())?),
        }
    }
}

async fn logout_others(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Res<Json<Value>> {
    let body = Others::read(&body)?;
    let token = session::token_from_headers(&headers).ok_or_else(ApiError::unauthorized)?;
    sessions::revoke_others(
        &state.pool,
        Asked::By(&user),
        &user.user_id,
        &session::hash_token(token),
        apps(body.end_connections, &ip.to_string()),
    )
    .await?;
    audit_event(&state, "logout_others", Some(&user.user_id), ip, None).await;
    Ok(Json(json!({"ok": true})))
}

async fn logout(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
) -> Res<Response> {
    if let Some(token) = session::token_from_headers(&headers) {
        if let Some(user) = guard::current_user(&state, &headers).await {
            audit_event(&state, "logout", Some(&user.user_id), ip, None).await;
            // The link worked once, so whoever leaves has left.
            if user.visits_until.is_some() {
                let ip = ip.to_string();
                gesso_db::support::leave(&state.pool, &user.user_id, &ip).await?;
            }
        }
        sessions::revoke(&state.pool, &session::hash_token(token)).await?;
    }
    Ok(with_cookie(
        Json(json!({ "ok": true })).into_response(),
        &session::clear_cookie(),
    ))
}

// ------------------------------------------------------ registration bodies

/// Raw display-name cap (bytes) before `valid_name` applies the char rules.
const NAME_FIELD_MAX: usize = 256;
/// First-run setup tokens; long enough for a generated 256-bit secret.
const SETUP_TOKEN_FIELD_MAX: usize = 256;
const SETUP_TOKEN_HEADER: &str = "x-gesso-setup-token";
/// Invite tokens are 43 chars of base64url; allow a little slack.
const TOKEN_FIELD_MAX: usize = 64;
/// WebAuthn credential ids are at most 1023 bytes (1364 chars base64url).
const CRED_ID_MAX: usize = 1400;
const CLIENT_DATA_MAX: usize = 4 * 1024;
const ATTESTATION_MAX: usize = 8 * 1024;
const AUTH_DATA_MAX: usize = 1024;
const SIGNATURE_MAX: usize = 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NameBody {
    name: String,
    #[serde(default, rename = "setupToken")]
    setup_token: Option<String>,
}

impl WireBody for NameBody {
    const MAX_BYTES: usize = 1024;
    fn validate(&self) -> Res<()> {
        check_len(&self.name, NAME_FIELD_MAX)?;
        if let Some(token) = &self.setup_token {
            check_len(token, SETUP_TOKEN_FIELD_MAX)?;
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InviteLookBody {
    token: String,
}

impl WireBody for InviteLookBody {
    const MAX_BYTES: usize = 512;
    fn validate(&self) -> Res<()> {
        check_b64(&self.token, TOKEN_FIELD_MAX)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InviteBeginBody {
    token: String,
    name: String,
}

impl WireBody for InviteBeginBody {
    const MAX_BYTES: usize = 1024;
    fn validate(&self) -> Res<()> {
        check_b64(&self.token, TOKEN_FIELD_MAX)?;
        check_len(&self.name, NAME_FIELD_MAX)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RegisterBody {
    id: String,
    #[serde(rename = "clientDataJSON")]
    client_data_json: String,
    attestation_object: String,
    #[serde(default)]
    setup_token: Option<String>,
}

impl WireBody for RegisterBody {
    const MAX_BYTES: usize = BODY_LIMIT;
    fn validate(&self) -> Res<()> {
        check_b64(&self.id, CRED_ID_MAX)?;
        check_b64(&self.client_data_json, CLIENT_DATA_MAX)?;
        check_b64(&self.attestation_object, ATTESTATION_MAX)?;
        if let Some(token) = &self.setup_token {
            check_len(token, SETUP_TOKEN_FIELD_MAX)?;
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct LoginBody {
    id: String,
    #[serde(rename = "clientDataJSON")]
    client_data_json: String,
    authenticator_data: String,
    signature: String,
}

impl WireBody for LoginBody {
    const MAX_BYTES: usize = 8 * 1024;
    fn validate(&self) -> Res<()> {
        check_b64(&self.id, CRED_ID_MAX)?;
        check_b64(&self.client_data_json, CLIENT_DATA_MAX)?;
        check_b64(&self.authenticator_data, AUTH_DATA_MAX)?;
        check_b64(&self.signature, SIGNATURE_MAX)
    }
}

/// What somebody who is signed in shows once more before something that cannot
/// be taken back: a passkey, or the current password.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Proof {
    assertion: Option<LoginBody>,
    current_password: Option<String>,
}

impl crate::http::wire::WireBody for Proof {
    const MAX_BYTES: usize = 16 * 1024;

    // [`prove`] looks at the assertion.
    fn validate(&self) -> crate::http::wire::Res<()> {
        Ok(())
    }
}

/// [`password::prove`] for the rest of the server.
pub(crate) async fn prove(
    state: &AppState,
    user: &str,
    ip: IpAddr,
    headers: &HeaderMap,
    proof: Proof,
) -> Result<(), Response> {
    let done = async {
        if let Some(assertion) = &proof.assertion {
            assertion.validate()?;
        }
        let how = (proof.assertion, proof.current_password);
        password::prove(state, user, ip, headers, how.0, how.1).await
    };
    done.await.map(drop).map_err(IntoResponse::into_response)
}

/// Verify a registration against its stored ceremony.
async fn finish_registration(
    state: &AppState,
    from: (IpAddr, &Caller),
    kind: &str,
    body: &RegisterBody,
) -> Res<(webauthn::Registered, Value)> {
    let bad = |_| ApiError::unprocessable("invalid request");
    let cd = b64url_decode(&body.client_data_json)
        .ok_or(())
        .map_err(bad)?;
    let att = b64url_decode(&body.attestation_object)
        .ok_or(())
        .map_err(bad)?;
    let claimed_id = b64url_decode(&body.id).ok_or(()).map_err(bad)?;
    let Some((challenge, payload)) = consume_challenge(state, kind, &cd).await? else {
        return Err(refuse(state, from, None, "register_failed", "challenge").await);
    };
    let reg = match webauthn::verify_registration(&expect(state, &challenge), &cd, &att) {
        Ok(r) if webauthn::ct_eq(&r.credential_id, &claimed_id) => r,
        Ok(_) => return Err(refuse(state, from, None, "register_failed", "credential_id").await),
        Err(e) => return Err(refuse(state, from, None, "register_failed", e.as_str()).await),
    };
    Ok((reg, payload))
}

fn payload_str<'a>(p: &'a Value, key: &str) -> Res<&'a str> {
    p.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| Reply::Api(ApiError::internal()))
}

fn account<'a>(
    user_id: &'a str,
    name: &'a str,
    role: Role,
    reg: &'a webauthn::Registered,
    cred_id: &'a str,
) -> NewAccount<'a> {
    NewAccount {
        id: user_id,
        name,
        role,
        credential_id: cred_id,
        public_key: &reg.public_key,
        sign_count: reg.sign_count,
        now: now(),
    }
}

// ------------------------------------------------------------------- setup

fn presented_setup_token<'a>(headers: &'a HeaderMap, body: Option<&'a str>) -> Option<&'a str> {
    headers
        .get(SETUP_TOKEN_HEADER)
        .and_then(|v| v.to_str().ok())
        .filter(|s| !s.is_empty() && s.len() <= SETUP_TOKEN_FIELD_MAX)
        .or_else(|| {
            body.map(str::trim)
                .filter(|s| !s.is_empty() && s.len() <= SETUP_TOKEN_FIELD_MAX)
        })
}

async fn require_setup_token(
    state: &AppState,
    from: Requester,
    ip: IpAddr,
    presented: Option<&str>,
) -> Res<()> {
    if !state.auth.setup.needs_token(from) {
        return Ok(());
    }
    let Some(raw) = presented else {
        return Err(ApiError::forbidden("setup token required").into());
    };
    if !state.auth.setup.accepts(raw) {
        let who = (ip, &Caller::address(ip));
        return Err(fail_sign_in(state, who, None, "setup_failed", "setup_token").await);
    }
    Ok(())
}

async fn setup_begin(
    State(state): State<AppState>,
    from: Requester,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Wire(body): Wire<NameBody>,
) -> Res<Json<Value>> {
    let who = Caller::address(ip);
    check_lock(&state, &who)?;
    require_setup_token(
        &state,
        from,
        ip,
        presented_setup_token(&headers, body.setup_token.as_deref()),
    )
    .await?;
    let name = valid_name(&body.name)?;
    if users::count(&state.pool).await? > 0 {
        return Err(ApiError::conflict("already set up").into());
    }
    let user_id = gesso_core::content::new_id();
    let challenge = issue_challenge(
        &state,
        &who,
        "setup",
        &json!({ "user_id": user_id, "name": name }),
    )
    .await?;
    Ok(Json(creation_options(&state, &challenge, &user_id, &name)))
}

async fn setup_finish(
    State(state): State<AppState>,
    from: Requester,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Wire(body): Wire<RegisterBody>,
) -> Res<Response> {
    let who = Caller::address(ip);
    check_lock(&state, &who)?;
    require_setup_token(
        &state,
        from,
        ip,
        presented_setup_token(&headers, body.setup_token.as_deref()),
    )
    .await?;
    let (reg, payload) = finish_registration(&state, (ip, &who), "setup", &body).await?;
    let user_id = payload_str(&payload, "user_id")?;
    let name = payload_str(&payload, "name")?;
    let cred_id = b64url(&reg.credential_id);
    let ip_s = ip.to_string();
    users::create_owner_if_empty(
        &state.pool,
        &account(user_id, name, Role::Owner, &reg, &cred_id),
        Some(&ip_s),
    )
    .await?;
    let cookies = start_session(&state, user_id, &cred_id, ip, &headers).await?;
    let user = json!({ "id": user_id, "name": name, "role": Role::Owner });
    Ok(cookies.set(Json(json!({ "user": user })).into_response()))
}

// ------------------------------------------------------------------- login

async fn login_begin(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
) -> Res<Json<Value>> {
    let who = caller(&state, ip, &headers, None).await?;
    assertion_options(&state, &who, json!({})).await
}

async fn assertion_options(state: &AppState, who: &Caller, scope: Value) -> Res<Json<Value>> {
    let challenge = issue_challenge(state, who, "login", &scope).await?;
    Ok(Json(json!({
        "challenge": b64url(&challenge),
        "rpId": state.auth.rp_id,
        "userVerification": "required",
        "allowCredentials": [],
        "timeout": 60000,
    })))
}

async fn login_finish(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Wire(body): Wire<LoginBody>,
) -> Res<Response> {
    let cred_id = body.id.clone();
    let who = caller(&state, ip, &headers, None).await?;
    let user = verify_login(&state, (ip, &who), body, json!({})).await?;
    sso::may_sign_in_here(&state, &user.id).await?;
    let cookies = start_session(&state, &user.id, &cred_id, ip, &headers).await?;
    audit_event(&state, "login", Some(&user.id), ip, None).await;
    Ok(cookies.set(Json(json!({ "user": user_json(&user) })).into_response()))
}

async fn verify_login(
    state: &AppState,
    from: (IpAddr, &Caller),
    body: LoginBody,
    scope: Value,
) -> Res<users::User> {
    let who = from.1;
    let (Some(cd), Some(ad), Some(sig)) = (
        b64url_decode(&body.client_data_json),
        b64url_decode(&body.authenticator_data),
        b64url_decode(&body.signature),
    ) else {
        return Err(refuse(state, from, None, "login_failed", "encoding").await);
    };
    let Some((challenge, _)) = consume_challenge(state, "login", &cd)
        .await?
        .filter(|(_, purpose)| *purpose == scope)
    else {
        return Err(refuse(state, from, None, "login_failed", "challenge").await);
    };
    let Some(pk) = users::passkey(&state.pool, &body.id).await? else {
        return Err(refuse(state, from, None, "login_failed", "unknown_credential").await);
    };
    state
        .auth
        .account_lock
        .check(&(pk.user_id.clone(), who.clone()), now_u64())
        .map_err(Reply::Locked)?;
    let new_count = match webauthn::verify_assertion(
        &expect(state, &challenge),
        &cd,
        &ad,
        &sig,
        &pk.public_key,
        pk.sign_count,
    ) {
        Ok(n) => n,
        Err(e) => {
            return Err(refuse(state, from, Some(&pk.user_id), "login_failed", e.as_str()).await)
        }
    };
    // Compare-and-set: a concurrent replay of the same assertion loses.
    if !users::advance_sign_count(
        &state.pool,
        &pk.credential_id,
        pk.sign_count,
        new_count,
        now(),
    )
    .await?
    {
        return Err(refuse(state, from, Some(&pk.user_id), "login_failed", "sign_count").await);
    }
    let Some(user) = users::get(&state.pool, &pk.user_id).await? else {
        return Err(refuse(state, from, None, "login_failed", "no_user").await);
    };
    state
        .auth
        .account_lock
        .record_success(&(user.id.clone(), who.clone()));
    Ok(user)
}

// ----------------------------------------------------------------- invites

/// Room for a list of places beside the rest.
const ROLE_BYTES: usize = 64 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateInviteBody {
    role: Role,
    /// An editor who may change the design.
    #[serde(default)]
    design: bool,
    /// Which one, for a role of the site's own.
    #[serde(default, rename = "roleId")]
    role_id: Option<String>,
    /// Where they work, for a role that leaves it to the person.
    #[serde(default)]
    places: Option<Vec<Place>>,
    #[serde(default)]
    ttl_hours: Option<u32>,
}

impl WireBody for CreateInviteBody {
    const MAX_BYTES: usize = ROLE_BYTES;
    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

#[derive(Deserialize)]
struct InviteQuery {
    #[serde(default)]
    offset: u32,
}

async fn list_invites(
    State(state): State<AppState>,
    axum::extract::Query(q): axum::extract::Query<InviteQuery>,
) -> Res<Json<Value>> {
    let rows = gesso_db::dashboard::invitations(&state.pool, i64::from(q.offset)).await?;
    let more = rows.len() > 20;
    let invites = rows.into_iter().take(20).map(|i|json!({
        "id":i.id,"role":i.role,"roleName":i.role_name,"design":i.design,"createdAt":i.created,"expiresAt":i.expires,"usedAt":i.used,"sender":i.sender
    })).collect::<Vec<_>>();
    Ok(Json(json!({"invites":invites,"more":more})))
}

async fn cancel_invite(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
) -> Res<Json<Value>> {
    let ip = ip.to_string();
    let by = Audit {
        actor: Some(&user.user_id),
        ip: Some(&ip),
    };
    gesso_db::dashboard::cancel_invite(&state.pool, Asked::By(&user), &id, by)
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(json!({"ok":true})))
}

async fn create_invite(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Extension(AuthUser(me)): Extension<AuthUser>,
    Wire(body): Wire<CreateInviteBody>,
) -> Res<Json<Value>> {
    let hours = body
        .ttl_hours
        .unwrap_or(DEFAULT_INVITE_HOURS)
        .clamp(1, MAX_INVITE_HOURS);
    let token = session::new_token().map_err(internal)?;
    let t = now();
    let expires_at = t + i64::from(hours) * 3_600_000;
    let ip_s = ip.to_string();
    users::create_invite(
        &state.pool,
        Asked::By(&me),
        &session::hash_token(&token),
        Given {
            role: body.role,
            design: body.design,
            role_id: body.role_id,
            places: body.places,
        },
        &me.user_id,
        t,
        expires_at,
        Some(&ip_s),
    )
    .await?;
    // The plaintext token is shown once; only its hash is stored.
    Ok(Json(
        json!({ "token": token, "role": body.role, "design": body.design, "expiresAt": expires_at }),
    ))
}

/// Whoever holds this invitation, if it is one.
async fn invited(state: &AppState, ip: IpAddr, token: &[u8]) -> Res<Caller> {
    if users::invite_is_valid(&state.pool, token, now()).await? {
        return Ok(Caller::with_link(token));
    }
    let who = Caller::address(ip);
    check_lock(state, &who)?;
    state.auth.caller_lock.record_failure(&who, now_u64());
    Err(ApiError::not_found().into())
}

/// Who invites to what. The token is the proof that this may be told.
async fn invite_look(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Wire(body): Wire<InviteLookBody>,
) -> Res<Json<Value>> {
    let hash = session::hash_token(&body.token);
    invited(&state, ip, &hash).await?;
    let found = users::invitation(&state.pool, &hash, now()).await?;
    let found = found.ok_or_else(ApiError::not_found)?;
    Ok(Json(json!({
        "site": found.site,
        "sender": found.sender,
        "role": found.role,
        "roleName": found.role_name,
        "design": found.may_design,
    })))
}

async fn invite_begin(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Wire(body): Wire<InviteBeginBody>,
) -> Res<Json<Value>> {
    sso::may_join_here(&state).await?;
    let name = valid_name(&body.name)?;
    let hash = session::hash_token(&body.token);
    let who = invited(&state, ip, &hash).await?;
    let user_id = gesso_core::content::new_id();
    let challenge = issue_challenge(
        &state,
        &who,
        "invite",
        &json!({ "user_id": user_id, "name": name, "invite": b64url(&hash) }),
    )
    .await?;
    Ok(Json(creation_options(&state, &challenge, &user_id, &name)))
}

async fn invite_finish(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Wire(body): Wire<RegisterBody>,
) -> Res<Response> {
    sso::may_join_here(&state).await?;
    let who = (ip, &Caller::address(ip));
    let (reg, payload) = finish_registration(&state, who, "invite", &body).await?;
    let user_id = payload_str(&payload, "user_id")?;
    let name = payload_str(&payload, "name")?;
    let hash = b64url_decode(payload_str(&payload, "invite")?)
        .ok_or_else(|| Reply::Api(ApiError::internal()))?;
    let cred_id = b64url(&reg.credential_id);
    let ip_s = ip.to_string();
    let user = users::create_from_invite(
        &state.pool,
        &hash,
        // The role is replaced by the invite's role inside the transaction.
        account(user_id, name, Role::Viewer, &reg, &cred_id),
        Some(&ip_s),
    )
    .await?;
    let cookies = start_session(&state, &user.id, &cred_id, ip, &headers).await?;
    Ok(cookies.set(Json(json!({ "user": user_json(&user) })).into_response()))
}

// ------------------------------------------------------------ user admin

async fn list_users(State(state): State<AppState>) -> Res<Json<Value>> {
    let all = users::list(&state.pool).await?;
    let visitors = gesso_db::support::visitors(&state.pool).await?;
    let methods = gesso_db::two_factor::methods(&state.pool).await?;
    let connected = gesso_db::sso::connected(&state.pool).await?;
    let addressed = gesso_db::sso::with_address(&state.pool).await?;
    let ties = gesso_db::sso::ties(&state.pool).await?;
    let resets = gesso_db::passwords::open_resets(&state.pool, now()).await?;
    let list = all
        .iter()
        // A visitor from support is no member. They have a list of their own.
        .filter(|user| !visitors.contains(&user.id))
        .map(|user| {
            let mut out = user_json(user);
            out["ties"] = json!(sso::ties_json(&ties, &user.id));
            if let Some(m) = methods.iter().find(|m| m.user_id == user.id) {
                out["email"] = json!(m.email);
                out["twoFactor"] = json!(m.two_factor);
                out["passkeys"] = json!(m.passkeys);
            }
            let by_group = connected.iter().find(|(id, _)| *id == user.id);
            out["sso"] = json!(by_group.is_some());
            out["byGroup"] = json!(by_group.is_some_and(|(_, by_group)| *by_group));
            out["hasAddress"] = json!(addressed.contains(&user.id));
            // A link that opens this account, whoever has it.
            out["reset"] = match resets.iter().find(|reset| reset.user_id == user.id) {
                Some(reset) => json!({
                    "by": reset.maker,
                    "removesTwoFactor": reset.removes_two_factor,
                    "expiresAt": reset.expires_at,
                }),
                None => Value::Null,
            };
            out
        })
        .collect::<Vec<_>>();
    Ok(Json(json!({ "users": list })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RoleBody {
    role: Role,
    /// Whether an editor may change the design. Stays as it is without it.
    design: Option<bool>,
    #[serde(default, rename = "roleId")]
    role_id: Option<String>,
    #[serde(default)]
    places: Option<Vec<Place>>,
}

impl WireBody for RoleBody {
    const MAX_BYTES: usize = ROLE_BYTES;
    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

async fn set_role(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Extension(AuthUser(me)): Extension<AuthUser>,
    Path(id): Path<String>,
    Wire(body): Wire<RoleBody>,
) -> Res<Json<Value>> {
    let ip_s = ip.to_string();
    let by = Audit {
        actor: Some(&me.user_id),
        ip: Some(&ip_s),
    };
    let asked = Asked::By(&me);
    let to = Given {
        role: body.role,
        design: false,
        role_id: body.role_id,
        places: body.places,
    };
    users::set_role(&state.pool, asked, &id, to, body.design, by).await?;
    Ok(Json(json!({ "ok": true })))
}

async fn remove_user(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Extension(AuthUser(me)): Extension<AuthUser>,
    Path(id): Path<String>,
) -> Res<Json<Value>> {
    let ip_s = ip.to_string();
    let by = Audit {
        actor: Some(&me.user_id),
        ip: Some(&ip_s),
    };
    // What they wrote had their name on it. The answer does not wait.
    let _owed = crate::publish::owe(&state);
    users::remove(&state.pool, Asked::By(&me), &id, by).await?;
    Ok(Json(json!({ "ok": true })))
}
