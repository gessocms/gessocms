//! Optional password login. A session alone cannot enable or replace a password.
use super::*;
use argon2::{password_hash::SaltString, Argon2, PasswordHash, PasswordHasher, PasswordVerifier};
use gesso_core::roles::Role;
use gesso_db::{passwords, sessions, users};
use std::sync::OnceLock;
use tokio::sync::Semaphore;
use zeroize::Zeroizing;

// Argon2id uses 19 MiB per operation. Bound both memory and blocking workers.
static SLOTS: Semaphore = Semaphore::const_new(4);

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

fn validate_password(password: &str) -> Res<()> {
    if password.chars().count() < 15 || password.len() > 512 || password.trim().is_empty() {
        return Err(bad_request());
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Credentials {
    name: String,
    password: String,
}

impl WireBody for Credentials {
    const MAX_BYTES: usize = 4096;
    fn validate(&self) -> Res<()> {
        check_len(&self.name, NAME_FIELD_MAX)?;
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
    let name = body.name.trim();
    // Apply identical throttling and password work even when the name is unknown.
    let bucket = (
        format!(
            "password:{}",
            b64url(&sha256(name.to_ascii_lowercase().as_bytes()))
        ),
        ip,
    );
    state
        .auth
        .account_lock
        .check(&bucket, now_u64())
        .map_err(Reply::Locked)?;
    let record = passwords::lookup(&state.pool, name).await?;
    let verified =
        verify_secret(body.password, record.as_ref().map(|(_, hash)| hash.clone())).await?;
    let Some((id, hash)) = record.filter(|_| verified) else {
        state.auth.account_lock.record_failure(&bucket, now_u64());
        return Err(fail_sign_in(&state, ip, None, "login_failed", "password").await);
    };
    let token = session::new_token().map_err(internal)?;
    let t = now();
    sessions::purge_expired(&state.pool, t).await?;
    if !passwords::issue(
        &state.pool,
        &id,
        &hash,
        &session::hash_token(&token),
        &devices::label(&headers),
        t,
        t + session::TTL_MS,
    )
    .await?
    {
        return Err(ApiError::unauthorized().into());
    }
    state.auth.account_lock.record_success(&bucket);
    audit_event(&state, "password_login", Some(&id), ip, None).await;
    Ok(with_cookie(
        Json(json!({"ok":true})).into_response(),
        &session::set_cookie(&token),
    ))
}

pub(super) async fn status(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
) -> Res<Json<Value>> {
    let enabled = passwords::lookup(&state.pool, &user.name).await?.is_some();
    Ok(Json(json!({"enabled":enabled})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Settings {
    assertion: LoginBody,
    password: String,
    disable: bool,
}

impl WireBody for Settings {
    const MAX_BYTES: usize = BODY_LIMIT;
    fn validate(&self) -> Res<()> {
        self.assertion.validate()?;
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
    let verified = verify_login(&state, ip, body.assertion, scope(&headers)?).await?;
    if verified.id != user.user_id {
        return Err(ApiError::unauthorized().into());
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct SetupPassword {
    name: String,
    password: String,
    setup_token: Option<String>,
}

impl WireBody for SetupPassword {
    const MAX_BYTES: usize = 4096;
    fn validate(&self) -> Res<()> {
        check_len(&self.name, NAME_FIELD_MAX)?;
        check_len(&self.password, 512)?;
        if let Some(token) = &self.setup_token {
            check_len(token, SETUP_TOKEN_FIELD_MAX)?;
        }
        validate_password(&self.password)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct InvitePassword {
    token: String,
    name: String,
    password: String,
}

impl WireBody for InvitePassword {
    const MAX_BYTES: usize = 4096;
    fn validate(&self) -> Res<()> {
        check_b64(&self.token, TOKEN_FIELD_MAX)?;
        check_len(&self.name, NAME_FIELD_MAX)?;
        check_len(&self.password, 512)?;
        validate_password(&self.password)
    }
}

async fn issue_password_session(
    state: &AppState,
    user_id: &str,
    password_hash: &str,
    headers: &axum::http::HeaderMap,
) -> Res<String> {
    let token = session::new_token().map_err(internal)?;
    let t = now();
    sessions::purge_expired(&state.pool, t).await?;
    if !passwords::issue(
        &state.pool,
        user_id,
        password_hash,
        &session::hash_token(&token),
        &devices::label(headers),
        t,
        t + session::TTL_MS,
    )
    .await?
    {
        return Err(ApiError::unauthorized().into());
    }
    Ok(session::set_cookie(&token))
}

fn recovery_and_user(
    user_id: &str,
    name: &str,
    role: gesso_core::roles::Role,
    key: String,
) -> Response {
    (
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({
            "user": { "id": user_id, "name": name, "role": role },
            "recoveryKey": key,
        })),
    )
        .into_response()
}

pub(super) async fn setup(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: axum::http::HeaderMap,
    Wire(body): Wire<SetupPassword>,
) -> Res<Response> {
    check_ip(&state, ip)?;
    require_setup_token(
        &state,
        ip,
        presented_setup_token(&headers, body.setup_token.as_deref()),
    )
    .await?;
    let name = valid_name(&body.name)?;
    if users::count(&state.pool).await? > 0 {
        return Err(ApiError::conflict("already set up").into());
    }
    let user_id = gesso_core::content::new_id();
    let hash = derive(body.password, None)
        .await?
        .ok_or_else(ApiError::internal)?;
    let recovery = session::new_token().map_err(internal)?;
    let recovery_hash = session::hash_token(&recovery);
    let ip_s = ip.to_string();
    users::create_owner_with_password_if_empty(
        &state.pool,
        &users::NewPasswordAccount {
            id: &user_id,
            name: &name,
            role: Role::Owner,
            password_hash: &hash,
            recovery_hash: &recovery_hash,
            now: now(),
        },
        Some(&ip_s),
    )
    .await?;
    let cookie = issue_password_session(&state, &user_id, &hash, &headers).await?;
    audit_event(&state, "setup", Some(&user_id), ip, Some("password")).await;
    Ok(with_cookie(
        recovery_and_user(&user_id, &name, Role::Owner, recovery),
        &cookie,
    ))
}

pub(super) async fn invite(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: axum::http::HeaderMap,
    Wire(body): Wire<InvitePassword>,
) -> Res<Response> {
    check_ip(&state, ip)?;
    let name = valid_name(&body.name)?;
    let hash = session::hash_token(&body.token);
    if !users::invite_is_valid(&state.pool, &hash, now()).await? {
        state.auth.ip_lock.record_failure(&ip, now_u64());
        return Err(ApiError::not_found().into());
    }
    let user_id = gesso_core::content::new_id();
    let password_hash = derive(body.password, None)
        .await?
        .ok_or_else(ApiError::internal)?;
    let recovery = session::new_token().map_err(internal)?;
    let recovery_hash = session::hash_token(&recovery);
    let ip_s = ip.to_string();
    let user = users::create_from_invite_with_password(
        &state.pool,
        &hash,
        users::NewPasswordAccount {
            id: &user_id,
            name: &name,
            role: Role::Viewer,
            password_hash: &password_hash,
            recovery_hash: &recovery_hash,
            now: now(),
        },
        Some(&ip_s),
    )
    .await?;
    let cookie = issue_password_session(&state, &user.id, &password_hash, &headers).await?;
    Ok(with_cookie(
        recovery_and_user(&user.id, &user.name, user.role, recovery),
        &cookie,
    ))
}

pub(super) async fn recover(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Wire(body): Wire<Reset>,
) -> Res<Response> {
    check_ip(&state, ip)?;
    let bucket = ("recovery".to_owned(), ip);
    state
        .auth
        .account_lock
        .check(&bucket, now_u64())
        .map_err(Reply::Locked)?;
    let password = derive(body.password, None)
        .await?
        .ok_or_else(ApiError::internal)?;
    let key = session::new_token().map_err(internal)?;
    let id = passwords::recover(
        &state.pool,
        &session::hash_token(&body.key),
        &password,
        &session::hash_token(&key),
    )
    .await?;
    let Some(id) = id else {
        state.auth.account_lock.record_failure(&bucket, now_u64());
        return Err(fail_sign_in(&state, ip, None, "recovery_failed", "invalid_key").await);
    };
    state.auth.account_lock.record_success(&bucket);
    audit_event(&state, "password_recovered", Some(&id), ip, None).await;
    Ok(secret_response(Some(key)))
}
