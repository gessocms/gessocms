//! Two-step sign-in: an authenticator app and one-time recovery codes on top
//! of a password. A passkey already proves possession and a person, so it
//! needs no second step.

use super::password::verify_secret;
use super::*;
use crate::auth::totp;
use crate::config::Secret;
use crate::deploy::crypto;
use gesso_db::{passwords, two_factor as db};
use std::net::Ipv4Addr;
use zeroize::Zeroizing;

const CODE_FIELD_MAX: usize = 64;

fn sealed_for(user_id: &str) -> String {
    format!("totp:{user_id}")
}

fn no_store(body: Value) -> Response {
    ([(header::CACHE_CONTROL, "no-store")], Json(body)).into_response()
}

/// Which second step was accepted.
pub(super) enum Step {
    App,
    RecoveryCode,
}

/// Check a second step. Attempts are limited per account and not per address:
/// whoever gets here knows the password and can use many addresses.
pub(super) async fn verify(state: &AppState, user_id: &str, typed: &str) -> Res<Option<Step>> {
    let bucket = (format!("code:{user_id}"), IpAddr::V4(Ipv4Addr::UNSPECIFIED));
    let lock = &state.auth.account_lock;
    lock.check(&bucket, now_u64()).map_err(Reply::Locked)?;
    let code = Zeroizing::new(totp::clean(typed));
    let accepted = if totp::is_app_code(&code) {
        match app_step(state, user_id, &code).await? {
            Some(step) if db::use_step(&state.pool, user_id, step).await? => Some(Step::App),
            _ => None,
        }
    } else {
        db::use_code(&state.pool, user_id, &session::hash_token(&code))
            .await?
            .then_some(Step::RecoveryCode)
    };
    match accepted {
        Some(_) => lock.record_success(&bucket),
        None => lock.record_failure(&bucket, now_u64()),
    }
    Ok(accepted)
}

/// The time step an app code belongs to. Does not mark it as used.
async fn app_step(state: &AppState, user_id: &str, code: &str) -> Res<Option<i64>> {
    let Some(row) = db::get(&state.pool, user_id).await? else {
        return Ok(None);
    };
    let secret = state
        .secret
        .as_ref()
        .and_then(Secret::expose)
        .and_then(|key| {
            let sealed = crypto::Sealed::from_stored(&row.nonce, row.ciphertext).ok()?;
            crypto::open(key, &sealed_for(user_id), &sealed).ok()
        })
        .map(Zeroizing::new);
    let Some(secret) = secret else {
        tracing::error!(
            user = user_id,
            "cannot read the authenticator secret: GESSO_SECRET is missing or was changed. Recovery codes still work; `gesso reset-owner --remove-two-factor` helps when they are gone"
        );
        return Ok(None);
    };
    Ok(totp::matching_step(&secret, code, now()))
}

/// Ask for the password again before the second step is changed.
async fn confirm_password(state: &AppState, user_id: &str, ip: IpAddr, typed: String) -> Res<()> {
    check_ip(state, ip)?;
    let bucket = (format!("confirm:{user_id}"), ip);
    let lock = &state.auth.account_lock;
    lock.check(&bucket, now_u64()).map_err(Reply::Locked)?;
    let stored = passwords::hash_for(&state.pool, user_id).await?;
    if stored.is_none() {
        return Err(ApiError::unprocessable(
            "Two-step sign-in protects a password. This account signs in with a passkey, which is already two steps in one.",
        )
        .into());
    }
    if !verify_secret(typed, stored).await? {
        lock.record_failure(&bucket, now_u64());
        return Err(ApiError::unprocessable("That password is not right.").into());
    }
    lock.record_success(&bucket);
    Ok(())
}

pub(super) async fn status(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
) -> Res<Json<Value>> {
    let on = db::get(&state.pool, &user.user_id)
        .await?
        .is_some_and(|e| e.enabled_at.is_some());
    let required = db::required_roles(&state.pool).await?.contains(&user.role);
    Ok(Json(json!({
        "enabled": on,
        "codesLeft": db::codes_left(&state.pool, &user.user_id).await?,
        "required": required,
        "password": passwords::enabled(&state.pool, &user.user_id).await?,
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Begin {
    current_password: String,
}

impl WireBody for Begin {
    const MAX_BYTES: usize = 2048;
    fn validate(&self) -> Res<()> {
        check_len(&self.current_password, 512)
    }
}

/// Make a secret for the app. Nothing changes for sign-in until a code from
/// the app is sent to [`enable`].
pub(super) async fn begin(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Wire(body): Wire<Begin>,
) -> Res<Response> {
    let Some(key) = state.secret.as_ref().and_then(Secret::expose) else {
        return Err(ApiError::unprocessable(
            "Two-step sign-in needs GESSO_SECRET on the server, to encrypt the authenticator secret. Ask the person who runs this Gesso to set it.",
        )
        .into());
    };
    confirm_password(&state, &user.user_id, ip, body.current_password).await?;
    let secret = Zeroizing::new(totp::new_secret().map_err(internal)?);
    let sealed = crypto::seal(key, &sealed_for(&user.user_id), &secret).map_err(internal)?;
    if !db::begin(
        &state.pool,
        &user.user_id,
        &sealed.nonce,
        &sealed.ciphertext,
        now(),
    )
    .await?
    {
        return Err(ApiError::conflict("Two-step sign-in is already on.").into());
    }
    let host = crate::http::origin_host(&state.origin).unwrap_or("Gesso");
    let account = gesso_db::account::email(&state.pool, &user.user_id)
        .await?
        .unwrap_or_else(|| user.name.clone());
    let uri = totp::uri(&secret, host, &account);
    let qr = totp::qr(&uri).ok_or_else(ApiError::internal)?;
    Ok(no_store(json!({
        "secret": *secret,
        "uri": uri,
        "qr": { "size": qr.size, "path": qr.path },
    })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Code {
    code: String,
}

impl WireBody for Code {
    const MAX_BYTES: usize = 256;
    fn validate(&self) -> Res<()> {
        check_len(&self.code, CODE_FIELD_MAX)
    }
}

/// Ten new codes: what to show, and what to store.
fn new_codes() -> Res<(Vec<String>, Vec<[u8; 32]>)> {
    let shown = (0..totp::RECOVERY_CODES)
        .map(|_| totp::recovery_code())
        .collect::<Result<Vec<_>, _>>()
        .map_err(internal)?;
    let hashes = shown
        .iter()
        .map(|c| session::hash_token(&totp::clean(c)))
        .collect();
    Ok((shown, hashes))
}

fn wrong_code() -> Reply {
    ApiError::unprocessable("That code is not right. Codes change every 30 seconds; check that the clock on your phone is correct.").into()
}

pub(super) async fn enable(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    headers: axum::http::HeaderMap,
    Wire(body): Wire<Code>,
) -> Res<Response> {
    check_ip(&state, ip)?;
    let pending = db::get(&state.pool, &user.user_id)
        .await?
        .filter(|e| e.enabled_at.is_none())
        .ok_or_else(|| ApiError::conflict("Start again to get a new QR code."))?;
    let bucket = (format!("enable:{}", user.user_id), ip);
    let lock = &state.auth.account_lock;
    lock.check(&bucket, now_u64()).map_err(Reply::Locked)?;
    let Some(step) = app_step(&state, &user.user_id, &totp::clean(&body.code)).await? else {
        lock.record_failure(&bucket, now_u64());
        return Err(wrong_code());
    };
    lock.record_success(&bucket);
    let token = session::token_from_headers(&headers).ok_or_else(ApiError::unauthorized)?;
    let (codes, hashes) = new_codes()?;
    if !db::enable(
        &state.pool,
        &user.user_id,
        &pending.nonce,
        &session::hash_token(token),
        step,
        &hashes,
        now(),
    )
    .await?
    {
        return Err(ApiError::conflict("Start again to get a new QR code.").into());
    }
    audit_event(&state, "two_factor_on", Some(&user.user_id), ip, None).await;
    Ok(no_store(json!({ "recoveryCodes": codes })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Confirmed {
    current_password: String,
    code: String,
}

impl WireBody for Confirmed {
    const MAX_BYTES: usize = 2048;
    fn validate(&self) -> Res<()> {
        check_len(&self.current_password, 512)?;
        check_len(&self.code, CODE_FIELD_MAX)
    }
}

async fn confirm_both(state: &AppState, user_id: &str, ip: IpAddr, body: Confirmed) -> Res<()> {
    confirm_password(state, user_id, ip, body.current_password).await?;
    match verify(state, user_id, &body.code).await? {
        Some(_) => Ok(()),
        None => Err(wrong_code()),
    }
}

pub(super) async fn disable(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Wire(body): Wire<Confirmed>,
) -> Res<Json<Value>> {
    if db::required_roles(&state.pool).await?.contains(&user.role) {
        return Err(ApiError::conflict("Your role requires two-step sign-in.").into());
    }
    confirm_both(&state, &user.user_id, ip, body).await?;
    db::remove(&state.pool, &user.user_id).await?;
    audit_event(&state, "two_factor_off", Some(&user.user_id), ip, None).await;
    Ok(Json(json!({ "ok": true })))
}

/// Replace the recovery codes, used or not.
pub(super) async fn codes(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Wire(body): Wire<Confirmed>,
) -> Res<Response> {
    confirm_both(&state, &user.user_id, ip, body).await?;
    let (codes, hashes) = new_codes()?;
    if !db::replace_codes(&state.pool, &user.user_id, &hashes).await? {
        return Err(ApiError::conflict("Two-step sign-in is off.").into());
    }
    audit_event(&state, "two_factor_codes", Some(&user.user_id), ip, None).await;
    Ok(no_store(json!({ "recoveryCodes": codes })))
}

// ------------------------------------------------------- policy, owners only

pub(super) async fn policy(State(state): State<AppState>) -> Res<Json<Value>> {
    let roles = db::required_roles(&state.pool).await?;
    Ok(Json(json!({ "roles": roles })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Policy {
    roles: Vec<Role>,
}

impl WireBody for Policy {
    const MAX_BYTES: usize = 256;
    fn validate(&self) -> Res<()> {
        if self.roles.len() > 8 {
            return Err(bad_request());
        }
        Ok(())
    }
}

pub(super) async fn set_policy(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Extension(AuthUser(me)): Extension<AuthUser>,
    Wire(body): Wire<Policy>,
) -> Res<Json<Value>> {
    if !body.roles.is_empty() && state.secret.is_none() {
        return Err(ApiError::unprocessable(
            "Set GESSO_SECRET on the server first. Without it nobody can turn on two-step sign-in.",
        )
        .into());
    }
    // Otherwise this request would be the owner's last one.
    if body.roles.contains(&me.role) && !me.strong {
        return Err(ApiError::conflict(
            "Turn on two-step sign-in for your own account first, or sign in with a passkey.",
        )
        .into());
    }
    db::set_required_roles(&state.pool, &body.roles).await?;
    let roles = db::required_roles(&state.pool).await?;
    let detail = json!(roles).to_string();
    audit_event(
        &state,
        "two_factor_policy",
        Some(&me.user_id),
        ip,
        Some(&detail),
    )
    .await;
    Ok(Json(json!({ "roles": roles })))
}
