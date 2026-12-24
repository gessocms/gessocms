//! Optional password login. A session alone cannot enable or replace a password.
use super::*;
use argon2::{password_hash::SaltString, Argon2, PasswordHash, PasswordHasher, PasswordVerifier};
use gesso_db::passwords;
use std::sync::OnceLock;
use tokio::sync::Semaphore;
use zeroize::Zeroizing;

// Argon2id uses 19 MiB per operation. Bound both memory and blocking workers.
// Tests of unrelated servers share this process.
static SLOTS: Semaphore = Semaphore::const_new(if cfg!(test) { 64 } else { 4 });

fn dummy_hash() -> &'static str {
    static HASH: OnceLock<String> = OnceLock::new();
    HASH.get_or_init(|| {
        let argon = Argon2::default();
        let salt = SaltString::encode_b64(b"gesso-dummy-salt!").expect("dummy salt");
        argon
            .hash_password(b"gesso-dummy-never-used", &salt)
            .expect("dummy password hash")
            .to_string()
    })
}

async fn derive(password: String, verify: Option<String>) -> Res<Option<String>> {
    let secret = Zeroizing::new(password);
    let permit = SLOTS.try_acquire().map_err(|_| Reply::Locked(1000))?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let argon = Argon2::default();
        if let Some(hash) = verify {
            let parsed = PasswordHash::new(&hash).map_err(internal)?;
            return Ok(argon
                .verify_password(secret.as_bytes(), &parsed)
                .ok()
                .map(|_| hash));
        }
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).map_err(internal)?;
        let salt = SaltString::encode_b64(&bytes).map_err(internal)?;
        let hash = argon
            .hash_password(secret.as_bytes(), &salt)
            .map_err(internal)?;
        Ok(Some(hash.to_string()))
    })
    .await
    .map_err(internal)?
}

/// Always verify against Argon2id so unknown usernames take the same work as known ones.
async fn verify_secret(password: String, stored: Option<String>) -> Res<bool> {
    let present = stored.is_some();
    let secret = Zeroizing::new(password);
    let permit = SLOTS.try_acquire().map_err(|_| Reply::Locked(1000))?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let argon = Argon2::default();
        let hash = match stored.as_deref() {
            Some(hash) => hash,
            None => dummy_hash(),
        };
        let parsed = PasswordHash::new(hash).map_err(internal)?;
        Ok(present && argon.verify_password(secret.as_bytes(), &parsed).is_ok())
    })
    .await
    .map_err(internal)?
}

/// Ask the person who is signed in for the password again. Guesses are
/// limited: a session someone left open must not become a way to find it out.
pub(super) async fn confirm(
    state: &AppState,
    user_id: &str,
    ip: IpAddr,
    typed: String,
    stored: Option<String>,
) -> Res<bool> {
    check_ip(state, ip)?;
    guess(state, (format!("confirm:{user_id}"), ip), typed, stored).await
}

/// Check a password that counts against `bucket`.
async fn guess(
    state: &AppState,
    bucket: (String, IpAddr),
    typed: String,
    stored: Option<String>,
) -> Res<bool> {
    let attempt = state
        .auth
        .account_lock
        .attempt(bucket, now_u64())
        .map_err(Reply::Locked)?;
    match verify_secret(typed, stored).await {
        Ok(true) => attempt.right(),
        Ok(false) => return Ok(false),
        Err(error) => {
            attempt.unchecked();
            return Err(error);
        }
    }
    Ok(true)
}

/// Hash the password of a preview link.
pub(crate) async fn hash_for_link(password: String) -> Result<String, Response> {
    let hash = derive(password, None).await;
    let hash = hash.map_err(IntoResponse::into_response)?;
    hash.ok_or_else(|| ApiError::internal().into_response())
}

/// Whether `typed` opens the link. Guesses of one address are limited for each
/// link, like those at an account.
pub(crate) async fn opens_link(
    state: &AppState,
    (link, ip): (&str, IpAddr),
    typed: String,
    stored: String,
) -> Result<bool, Response> {
    let bucket = (format!("link:{link}"), ip);
    let right = guess(state, bucket, typed, Some(stored)).await;
    right.map_err(IntoResponse::into_response)
}

fn validate_password(password: &str) -> Res<()> {
    if password.chars().count() < 15 || password.len() > 512 || password.trim().is_empty() {
        return Err(bad_request());
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Credentials {
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    name: Option<String>,
    password: String,
    /// Second step: a code from the authenticator app, or a recovery code.
    #[serde(default)]
    code: Option<String>,
}

impl Credentials {
    fn identifier(&self) -> Res<&str> {
        let raw = self
            .email
            .as_deref()
            .or(self.name.as_deref())
            .unwrap_or("")
            .trim();
        if raw.is_empty() {
            return Err(bad_request());
        }
        Ok(raw)
    }
}

impl WireBody for Credentials {
    const MAX_BYTES: usize = 4096;
    fn validate(&self) -> Res<()> {
        if let Some(email) = &self.email {
            check_len(email, EMAIL_FIELD_MAX)?;
        }
        if let Some(name) = &self.name {
            check_len(name, NAME_FIELD_MAX)?;
        }
        if let Some(code) = &self.code {
            check_len(code, 64)?;
        }
        check_len(&self.password, 512)
    }
}

pub(super) async fn login(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: axum::http::HeaderMap,
    Wire(body): Wire<Credentials>,
) -> Res<Response> {
    check_ip(&state, ip)?;
    let identifier = body.identifier()?;
    // Apply identical throttling and password work even when the name is unknown.
    let bucket = (
        format!(
            "password:{}",
            b64url(&sha256(identifier.to_ascii_lowercase().as_bytes()))
        ),
        ip,
    );
    let record = passwords::lookup(&state.pool, identifier).await?;
    let stored = record.as_ref().map(|(_, hash)| hash.clone());
    let verified = guess(&state, bucket, body.password, stored).await?;
    let Some((id, hash)) = record.filter(|_| verified) else {
        return Err(fail_sign_in(&state, ip, None, "login_failed", "password").await);
    };
    let two_factor = gesso_db::two_factor::get(&state.pool, &id)
        .await?
        .is_some_and(|e| e.enabled_at.is_some());
    let mut detail = None;
    if two_factor {
        let Some(code) = body.code.as_deref().filter(|c| !c.trim().is_empty()) else {
            return Ok(Json(json!({ "twoFactorRequired": true })).into_response());
        };
        detail = match super::two_factor::verify(&state, &id, code).await? {
            Some(super::two_factor::Step::App) => Some("two_factor"),
            Some(super::two_factor::Step::RecoveryCode) => Some("recovery_code"),
            None => {
                return Err(fail_sign_in(&state, ip, Some(&id), "login_failed", "code").await);
            }
        };
    }
    let cookie = password_cookie(&state, &id, &hash, two_factor, &headers).await?;
    audit_event(&state, "password_login", Some(&id), ip, detail).await;
    let user = users::get(&state.pool, &id)
        .await?
        .ok_or_else(ApiError::unauthorized)?;
    Ok(with_cookie(
        Json(json!({ "user": user_json(&user) })).into_response(),
        &cookie,
    ))
}

pub(super) async fn status(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
) -> Res<Json<Value>> {
    let enabled = passwords::enabled(&state.pool, &user.user_id).await?;
    let passkeys = gesso_db::account::passkey_count(&state.pool, &user.user_id).await?;
    let connections = connections(&state, &user.user_id).await?;
    Ok(Json(
        json!({"enabled":enabled,"passkeys":passkeys,"connections":connections.working,"stoppedConnections":connections.stopped}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Settings {
    #[serde(default)]
    assertion: Option<LoginBody>,
    #[serde(default, rename = "currentPassword")]
    current_password: Option<String>,
    password: String,
    disable: bool,
    /// The AI apps and keys of the person end too.
    #[serde(default, rename = "endConnections")]
    end_connections: bool,
}

impl WireBody for Settings {
    const MAX_BYTES: usize = BODY_LIMIT;
    fn validate(&self) -> Res<()> {
        if let Some(assertion) = &self.assertion {
            assertion.validate()?;
        }
        if let Some(current) = &self.current_password {
            check_len(current, 512)?;
        }
        if self.disable && self.password.is_empty() {
            return Ok(());
        }
        if self.disable {
            return Err(bad_request());
        }
        validate_password(&self.password)
    }
}

fn secret_response(key: Option<String>) -> Response {
    (
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({"recoveryKey":key})),
    )
        .into_response()
}

fn scope(headers: &axum::http::HeaderMap) -> Res<Value> {
    let token = session::token_from_headers(headers).ok_or_else(ApiError::unauthorized)?;
    Ok(json!({"password":b64url(&session::hash_token(token))}))
}

pub(super) async fn begin(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: axum::http::HeaderMap,
) -> Res<Json<Value>> {
    assertion_options(&state, ip, scope(&headers)?).await
}

pub(super) async fn configure(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    headers: axum::http::HeaderMap,
    Wire(body): Wire<Settings>,
) -> Res<Response> {
    let verified = if let Some(assertion) = body.assertion {
        verify_login(&state, ip, assertion, scope(&headers)?).await?
    } else if let Some(current) = body.current_password {
        let stored = passwords::hash_for(&state.pool, &user.user_id).await?;
        if !confirm(&state, &user.user_id, ip, current, stored).await? {
            return Err(ApiError::unauthorized().into());
        }
        users::get(&state.pool, &user.user_id)
            .await?
            .ok_or_else(ApiError::unauthorized)?
    } else {
        return Err(ApiError::unauthorized().into());
    };
    if verified.id != user.user_id {
        return Err(ApiError::unauthorized().into());
    }
    if body.disable {
        let keys = gesso_db::account::passkey_count(&state.pool, &verified.id).await?;
        if keys == 0 {
            return Err(ApiError::unprocessable("passkey required to disable password").into());
        }
    }
    let current = session::token_from_headers(&headers).ok_or_else(ApiError::unauthorized)?;
    let key = session::new_token().map_err(internal)?;
    let digest = session::hash_token(&key);
    let hash = if body.disable {
        None
    } else {
        Some(
            derive(body.password, None)
                .await?
                .ok_or_else(ApiError::internal)?,
        )
    };
    let credentials = hash.as_deref().map(|h| (h, digest.as_slice()));
    if !passwords::configure(
        &state.pool,
        &verified.id,
        &session::hash_token(current),
        credentials,
        apps(body.end_connections, &ip.to_string()),
    )
    .await?
    {
        return Err(ApiError::unauthorized().into());
    }
    audit_event(
        &state,
        if body.disable {
            "password_disabled"
        } else {
            "password_set"
        },
        Some(&verified.id),
        ip,
        None,
    )
    .await;
    Ok(secret_response(hash.map(|_| key)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Reset {
    key: String,
    password: String,
}

impl WireBody for Reset {
    const MAX_BYTES: usize = 4096;
    fn validate(&self) -> Res<()> {
        check_b64(&self.key, TOKEN_FIELD_MAX)?;
        validate_password(&self.password)
    }
}

pub(super) async fn recover(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Wire(body): Wire<Reset>,
) -> Res<Response> {
    check_ip(&state, ip)?;
    let attempt = state
        .auth
        .account_lock
        .attempt(("recovery".to_owned(), ip), now_u64())
        .map_err(Reply::Locked)?;
    let password = match derive(body.password, None).await {
        Ok(hash) => hash.ok_or_else(ApiError::internal)?,
        Err(error) => {
            attempt.unchecked();
            return Err(error);
        }
    };
    let key = session::new_token().map_err(internal)?;
    let done = passwords::recover(
        &state.pool,
        &session::hash_token(&body.key),
        &password,
        &session::hash_token(&key),
        now(),
    )
    .await?;
    let Some(done) = done else {
        return Err(fail_sign_in(&state, ip, None, "recovery_failed", "invalid_key").await);
    };
    attempt.right();
    let detail = match (done.by_reset, done.two_factor_removed) {
        (false, _) => None,
        (true, false) => Some("one-time key"),
        (true, true) => Some("one-time key, two-step sign-in removed"),
    };
    audit_event(
        &state,
        "password_recovered",
        Some(&done.user_id),
        ip,
        detail,
    )
    .await;
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({ "recoveryKey": key, "signInAs": done.sign_in_as })),
    )
        .into_response())
}

const RESET_TTL_MS: i64 = 24 * 3_600_000;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct IssueReset {
    #[serde(default)]
    remove_two_factor: bool,
}

impl WireBody for IssueReset {
    const MAX_BYTES: usize = 256;
    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

/// An owner makes a one-time link for a member who lost their password. The
/// member's current password keeps working until the link is used.
pub(super) async fn issue_reset(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Extension(AuthUser(me)): Extension<AuthUser>,
    Path(id): Path<String>,
    Wire(body): Wire<IssueReset>,
) -> Res<Response> {
    if id == me.user_id {
        return Err(ApiError::conflict("Change your own password under Account.").into());
    }
    let user = users::get(&state.pool, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let token = session::new_token().map_err(internal)?;
    let expires = now() + RESET_TTL_MS;
    passwords::create_reset(
        &state.pool,
        &user.id,
        &session::hash_token(&token),
        body.remove_two_factor,
        now(),
        expires,
    )
    .await?;
    let ip = ip.to_string();
    audit::record(
        &mut *gesso_db::turn(&state.pool).await?,
        "reset_link_created",
        Some(&me.user_id),
        Some(&user.id),
        Some(&ip),
        body.remove_two_factor.then_some("removes two-step sign-in"),
    )
    .await?;
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({ "token": token, "expiresAt": expires })),
    )
        .into_response())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct PasswordSetup {
    name: String,
    email: String,
    password: String,
    #[serde(default)]
    setup_token: Option<String>,
}

impl WireBody for PasswordSetup {
    const MAX_BYTES: usize = 4096;
    fn validate(&self) -> Res<()> {
        check_len(&self.name, NAME_FIELD_MAX)?;
        check_len(&self.email, EMAIL_FIELD_MAX)?;
        if let Some(token) = &self.setup_token {
            check_len(token, SETUP_TOKEN_FIELD_MAX)?;
        }
        validate_password(&self.password)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct InviteAccept {
    token: String,
    name: String,
    email: String,
    password: String,
}

impl WireBody for InviteAccept {
    const MAX_BYTES: usize = 4096;
    fn validate(&self) -> Res<()> {
        check_b64(&self.token, TOKEN_FIELD_MAX)?;
        check_len(&self.name, NAME_FIELD_MAX)?;
        check_len(&self.email, EMAIL_FIELD_MAX)?;
        validate_password(&self.password)
    }
}

/// Start a session after a password was verified. `strong` when a second step
/// was verified as well.
async fn password_cookie(
    state: &AppState,
    user_id: &str,
    hash: &str,
    strong: bool,
    headers: &axum::http::HeaderMap,
) -> Res<String> {
    let token = session::new_token().map_err(internal)?;
    let t = now();
    sessions::purge_expired(&state.pool, t).await?;
    if !passwords::issue(
        &state.pool,
        user_id,
        hash,
        passwords::NewSession {
            token: &session::hash_token(&token),
            device: &super::devices::label(headers),
            strong,
            now: t,
            expires: t + session::TTL_MS,
        },
    )
    .await?
    {
        return Err(ApiError::unauthorized().into());
    }
    Ok(session::set_cookie(&token))
}

fn created_account(user: Value, recovery: String, cookie: String) -> Response {
    with_cookie(
        (
            [(header::CACHE_CONTROL, "no-store")],
            Json(json!({ "user": user, "recoveryKey": recovery })),
        )
            .into_response(),
        &cookie,
    )
}

pub(super) async fn setup(
    State(state): State<AppState>,
    from: Requester,
    ClientIp(ip): ClientIp,
    headers: axum::http::HeaderMap,
    Wire(body): Wire<PasswordSetup>,
) -> Res<Response> {
    check_ip(&state, ip)?;
    require_setup_token(
        &state,
        from,
        ip,
        presented_setup_token(&headers, body.setup_token.as_deref()),
    )
    .await?;
    let name = valid_name(&body.name)?;
    let email = valid_email(&body.email)?;
    if users::count(&state.pool).await? > 0 {
        return Err(ApiError::conflict("already set up").into());
    }
    let password_hash = derive(body.password, None)
        .await?
        .ok_or_else(ApiError::internal)?;
    let recovery = session::new_token().map_err(internal)?;
    let user_id = gesso_core::content::new_id();
    let ip_s = ip.to_string();
    users::create_password_owner_if_empty(
        &state.pool,
        &NewPasswordAccount {
            id: &user_id,
            name: &name,
            email: &email,
            role: Role::Owner,
            password_hash: &password_hash,
            recovery_hash: &session::hash_token(&recovery),
            now: now(),
        },
        Some(&ip_s),
    )
    .await?;
    let cookie = password_cookie(&state, &user_id, &password_hash, false, &headers).await?;
    let user = json!({ "id": user_id, "name": name, "role": Role::Owner });
    Ok(created_account(user, recovery, cookie))
}

pub(super) async fn invite_accept(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: axum::http::HeaderMap,
    Wire(body): Wire<InviteAccept>,
) -> Res<Response> {
    check_ip(&state, ip)?;
    let name = valid_name(&body.name)?;
    let email = valid_email(&body.email)?;
    let hash = session::hash_token(&body.token);
    if !users::invite_is_valid(&state.pool, &hash, now()).await? {
        state.auth.ip_lock.record_failure(&ip, now_u64());
        return Err(ApiError::not_found().into());
    }
    let password_hash = derive(body.password, None)
        .await?
        .ok_or_else(ApiError::internal)?;
    let recovery = session::new_token().map_err(internal)?;
    let user_id = gesso_core::content::new_id();
    let ip_s = ip.to_string();
    let user = users::create_from_invite_with_password(
        &state.pool,
        &hash,
        NewPasswordAccount {
            id: &user_id,
            name: &name,
            email: &email,
            role: Role::Viewer,
            password_hash: &password_hash,
            recovery_hash: &session::hash_token(&recovery),
            now: now(),
        },
        Some(&ip_s),
    )
    .await?;
    let cookie = password_cookie(&state, &user.id, &password_hash, false, &headers).await?;
    Ok(created_account(user_json(&user), recovery, cookie))
}
