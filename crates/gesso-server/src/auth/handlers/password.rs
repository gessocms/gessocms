//! Optional password login. A session alone cannot enable or replace a password.
use super::*;
use crate::auth::places::Place;
use argon2::password_hash::phc::PasswordHash;
use argon2::{Argon2, PasswordHasher, PasswordVerifier};
use gesso_db::passwords::{self, Key};
use gesso_db::sessions::Asked;
use std::sync::OnceLock;
use zeroize::Zeroizing;

fn dummy_hash() -> &'static str {
    static HASH: OnceLock<String> = OnceLock::new();
    HASH.get_or_init(|| {
        Argon2::default()
            .hash_password_with_salt(b"gesso-dummy-never-used", b"gesso-dummy-salt!")
            .expect("dummy password hash")
            .to_string()
    })
}

/// One of the few places for checking or making a hash.
async fn place(state: &AppState, who: &Caller) -> Res<Place> {
    let place = state.auth.hashing.take(who).await;
    place.ok_or(Reply::Locked(1000))
}

async fn derive(state: &AppState, who: &Caller, password: String) -> Res<String> {
    let secret = Zeroizing::new(password);
    let permit = place(state, who).await?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let argon = Argon2::default();
        let mut salt = [0u8; 16];
        getrandom::fill(&mut salt).map_err(internal)?;
        let hash = argon
            .hash_password_with_salt(secret.as_bytes(), &salt)
            .map_err(internal)?;
        Ok(hash.to_string())
    })
    .await
    .map_err(internal)?
}

/// Always verify against Argon2id so unknown usernames take the same work as known ones.
async fn verify_secret(permit: Place, password: String, stored: Option<String>) -> Res<bool> {
    let secret = Zeroizing::new(password);
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let argon = Argon2::default();
        opens(stored.as_deref(), |hash| {
            argon.verify_password(secret.as_bytes(), hash).is_ok()
        })
    })
    .await
    .map_err(internal)?
}

/// Whether `fits` says so about the stored hash. Without one it is asked about
/// a hash that nobody has, and the answer does not count.
fn opens(stored: Option<&str>, fits: impl FnOnce(&PasswordHash) -> bool) -> Res<bool> {
    let hash = PasswordHash::new(stored.unwrap_or_else(|| dummy_hash())).map_err(internal)?;
    // First the work: `&&` would leave it out for an unknown name.
    let right = fits(&hash);
    Ok(right && stored.is_some())
}

/// Ask the person who is signed in for the password again. Guesses are
/// limited: a session someone left open must not become a way to find it out.
pub(super) async fn confirm(
    state: &AppState,
    user_id: &str,
    who: &Caller,
    typed: String,
    stored: Option<String>,
) -> Res<bool> {
    check_lock(state, who)?;
    guess(state, format!("confirm:{user_id}"), who, typed, stored).await
}

/// Check a password that counts against `what`.
async fn guess(
    state: &AppState,
    what: String,
    who: &Caller,
    typed: String,
    stored: Option<String>,
) -> Res<bool> {
    let attempt = state
        .auth
        .account_lock
        .attempt((what, who.clone()), now_u64())
        .map_err(Reply::Locked)?;
    let looked_at = async {
        let place = place(state, who).await?;
        // Those before this one in the line can have been wrong.
        check_lock(state, who)?;
        verify_secret(place, typed, stored).await
    };
    match looked_at.await {
        Ok(true) => attempt.right(),
        Ok(false) => return Ok(false),
        Err(error) => {
            attempt.unchecked();
            return Err(error);
        }
    }
    Ok(true)
}

/// Hash the password `user` chose for a preview link.
pub(crate) async fn hash_for_link(
    state: &AppState,
    user: &str,
    password: String,
) -> Result<String, Response> {
    let hash = derive(state, &Caller::person(user), password).await;
    hash.map_err(IntoResponse::into_response)
}

/// Whether `typed` opens the link. Guesses of one address are limited for each
/// link, like those at an account.
pub(crate) async fn opens_link(
    state: &AppState,
    (link, ip): (&str, IpAddr),
    typed: String,
    stored: String,
) -> Result<bool, Response> {
    let guest = Caller::guest(link, ip);
    let right = guess(state, format!("link:{link}"), &guest, typed, Some(stored)).await;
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
    headers: HeaderMap,
    Wire(body): Wire<Credentials>,
) -> Res<Response> {
    let identifier = body.identifier()?;
    let record = passwords::lookup(&state.pool, identifier).await?;
    let account = record.as_ref().map(|(id, _)| id.as_str());
    // A browser counts by itself only for accounts it signed in to before.
    let who = match account {
        Some(id) => caller(&state, ip, &headers, Some(id)).await?,
        None => Caller::address(ip),
    };
    check_lock(&state, &who)?;
    // Apply identical throttling and password work even when the name is unknown.
    let name = b64url(&sha256(identifier.to_ascii_lowercase().as_bytes()));
    let stored = record.as_ref().map(|(_, hash)| hash.clone());
    let what = format!("password:{name}");
    let verified = guess(&state, what, &who, body.password, stored).await?;
    let Some((id, hash)) = record.filter(|_| verified) else {
        return Err(fail_sign_in(&state, (ip, &who), None, "login_failed", "password").await);
    };
    sso::may_sign_in_here(&state, &id).await?;
    let two_factor = gesso_db::two_factor::get(&state.pool, &id)
        .await?
        .is_some_and(|e| e.enabled_at.is_some());
    let mut detail = None;
    if two_factor {
        let Some(code) = body.code.as_deref().filter(|c| !c.trim().is_empty()) else {
            return Ok(Json(json!({ "twoFactorRequired": true })).into_response());
        };
        detail = match super::two_factor::verify(&state, &id, &who, code).await? {
            Some(super::two_factor::Step::App) => Some("two_factor"),
            Some(super::two_factor::Step::RecoveryCode) => Some("recovery_code"),
            None => {
                let from = (ip, &who);
                return Err(fail_sign_in(&state, from, Some(&id), "login_failed", "code").await);
            }
        };
    }
    let cookies = password_cookie(&state, &id, &hash, two_factor, ip, &headers).await?;
    audit_event(&state, "password_login", Some(&id), ip, detail).await;
    let user = users::get(&state.pool, &id)
        .await?
        .ok_or_else(ApiError::unauthorized)?;
    Ok(cookies.set(Json(json!({ "user": user_json(&user) })).into_response()))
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

fn scope(headers: &HeaderMap) -> Res<Value> {
    let token = session::token_from_headers(headers).ok_or_else(ApiError::unauthorized)?;
    Ok(json!({"password":b64url(&session::hash_token(token))}))
}

pub(super) async fn begin(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
) -> Res<Json<Value>> {
    let who = caller(&state, ip, &headers, Some(&user.user_id)).await?;
    assertion_options(&state, &who, scope(&headers)?).await
}

/// Whoever is signed in proves again that it is them, with a passkey or the
/// current password.
pub(super) async fn prove(
    state: &AppState,
    user_id: &str,
    ip: IpAddr,
    headers: &HeaderMap,
    assertion: Option<LoginBody>,
    current_password: Option<String>,
) -> Res<users::User> {
    let who = caller(state, ip, headers, Some(user_id)).await?;
    let verified = if let Some(assertion) = assertion {
        verify_login(state, (ip, &who), assertion, scope(headers)?).await?
    } else if let Some(current) = current_password {
        let stored = passwords::hash_for(&state.pool, user_id).await?;
        if !confirm(state, user_id, &who, current, stored).await? {
            return Err(ApiError::unauthorized().into());
        }
        users::get(&state.pool, user_id)
            .await?
            .ok_or_else(ApiError::unauthorized)?
    } else {
        return Err(ApiError::unauthorized().into());
    };
    if verified.id != user_id {
        return Err(ApiError::unauthorized().into());
    }
    Ok(verified)
}

pub(super) async fn configure(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Wire(body): Wire<Settings>,
) -> Res<Response> {
    let proof = (body.assertion, body.current_password);
    let verified = prove(&state, &user.user_id, ip, &headers, proof.0, proof.1).await?;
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
        let who = caller(&state, ip, &headers, Some(&verified.id)).await?;
        Some(derive(&state, &who, body.password).await?)
    };
    let credentials = hash.as_deref().map(|h| (h, digest.as_slice()));
    if !passwords::configure(
        &state.pool,
        Asked::By(&user),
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
    let hash = session::hash_token(&body.key);
    if !passwords::key_works(&state.pool, &hash, now()).await? {
        let who = Caller::address(ip);
        // Fewer of these are free than the address has in all.
        let wrong = ("recovery".to_owned(), who.clone());
        let counted = state.auth.account_lock.attempt(wrong, now_u64());
        counted.map(drop).map_err(Reply::Locked)?;
        return Err(refuse(&state, (ip, &who), None, "recovery_failed", "invalid_key").await);
    }
    // Before the link is used up: a password would open nothing.
    if gesso_db::sso::is_no_use(&state.pool, &hash, now()).await? {
        return Err(ApiError::sso_required().into());
    }
    let who = Caller::with_link(&hash);
    let password = derive(&state, &who, body.password).await?;
    let key = session::new_token().map_err(internal)?;
    let next = session::hash_token(&key);
    let done = passwords::recover(&state.pool, &hash, &password, &next, now()).await?;
    let Some(done) = done else {
        // Used by another request in the meantime.
        return Err(ApiError::unauthorized().into());
    };
    let detail = match (done.by, done.two_factor_removed) {
        (Key::Own, _) => None,
        (Key::Mail, _) => Some("link from a mail"),
        (Key::Reset, false) => Some("one-time key"),
        (Key::Reset, true) => Some("one-time key, two-step sign-in removed"),
    };
    audit_event(
        &state,
        "password_recovered",
        Some(&done.user_id),
        ip,
        detail,
    )
    .await;
    super::forgot::tell(&state, &done.user_id, ip).await;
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
        Asked::By(&me),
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

/// Any owner can take a link back, whoever made it.
pub(super) async fn end_reset(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Extension(AuthUser(me)): Extension<AuthUser>,
    Path(id): Path<String>,
) -> Res<Json<Value>> {
    let ip = ip.to_string();
    let by = Audit {
        actor: Some(&me.user_id),
        ip: Some(&ip),
    };
    if !passwords::end_reset(&state.pool, Asked::By(&me), &id, by).await? {
        return Err(ApiError::not_found().into());
    }
    Ok(Json(json!({ "ok": true })))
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
    ip: IpAddr,
    headers: &HeaderMap,
) -> Res<Cookies> {
    let token = session::new_token().map_err(internal)?;
    let t = now();
    let limits = gesso_db::lifetimes::get(&state.pool).await?;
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
            expires: t + limits.longest,
        },
    )
    .await?
    {
        return Err(ApiError::unauthorized().into());
    }
    let from = (ip, headers);
    Ok(arrival::arrive(state, user_id, &token, Method::Password, limits, from).await)
}

fn created_account(user: Value, recovery: String, cookies: Cookies) -> Response {
    cookies.set(
        (
            [(header::CACHE_CONTROL, "no-store")],
            Json(json!({ "user": user, "recoveryKey": recovery })),
        )
            .into_response(),
    )
}

pub(super) async fn setup(
    State(state): State<AppState>,
    from: Requester,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Wire(body): Wire<PasswordSetup>,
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
    let name = valid_name(&body.name)?;
    let email = valid_email(&body.email)?;
    if users::count(&state.pool).await? > 0 {
        return Err(ApiError::conflict("already set up").into());
    }
    let password_hash = derive(&state, &who, body.password).await?;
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
    let cookies = password_cookie(&state, &user_id, &password_hash, false, ip, &headers).await?;
    let user = json!({ "id": user_id, "name": name, "role": Role::Owner });
    Ok(created_account(user, recovery, cookies))
}

pub(super) async fn invite_accept(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Wire(body): Wire<InviteAccept>,
) -> Res<Response> {
    sso::may_join_here(&state).await?;
    let name = valid_name(&body.name)?;
    let email = valid_email(&body.email)?;
    let hash = session::hash_token(&body.token);
    let who = invited(&state, ip, &hash).await?;
    let password_hash = derive(&state, &who, body.password).await?;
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
    let cookies = password_cookie(&state, &user.id, &password_hash, false, ip, &headers).await?;
    Ok(created_account(user_json(&user), recovery, cookies))
}

#[cfg(test)]
mod tests {
    use super::{dummy_hash, opens, validate_password, Argon2, PasswordHash, PasswordVerifier};

    /// The same work for a name that nobody has, told by what is worked on.
    #[test]
    fn a_name_that_nobody_has_takes_a_hash_as_well() {
        let asked = |stored: Option<&str>, right: bool| {
            let mut seen = Vec::new();
            let opened = opens(stored, |hash| {
                seen.push(hash.to_string());
                right
            });
            (opened.ok().unwrap(), seen)
        };
        let nobody = vec![dummy_hash().to_owned()];
        assert_eq!(asked(None, false), (false, nobody.clone()));
        // Not even the right word for that hash lets anybody in.
        assert_eq!(asked(None, true), (false, nobody.clone()));
        fn fits(hash: &PasswordHash) -> bool {
            let word = b"gesso-dummy-never-used";
            Argon2::default().verify_password(word, hash).is_ok()
        }
        assert!(!opens(None, fits).ok().unwrap());
        assert!(opens(Some(dummy_hash()), fits).ok().unwrap());
        assert_eq!(asked(Some(dummy_hash()), false), (false, nobody.clone()));
        assert_eq!(asked(Some(dummy_hash()), true), (true, nobody));
    }

    /// From the tests of Argon2 itself. What is in a database must open with
    /// every later version of the library.
    #[test]
    fn a_hash_that_another_program_made_opens() {
        let stored = "$argon2id$v=19$m=65536,t=2,p=1$c29tZXNhbHQ$CTFhFdXPJO1aFaMaO6Mm5c8y7cJHAph8ArZWb2GRPPc";
        let with = |word: &'static [u8]| {
            move |hash: &PasswordHash| Argon2::default().verify_password(word, hash).is_ok()
        };
        assert!(opens(Some(stored), with(b"password")).ok().unwrap());
        assert!(!opens(Some(stored), with(b"Password")).ok().unwrap());
    }

    /// What earlier versions of Gesso wrote, down to the length of each part.
    #[test]
    fn a_new_hash_is_written_as_before() {
        assert!(dummy_hash().starts_with("$argon2id$v=19$m=19456,t=2,p=1$Z2Vzc28tZHVtbXktc2FsdCE$"));
        assert_eq!(dummy_hash().rsplit('$').next().unwrap().len(), 43);
    }

    #[test]
    fn a_password_has_fifteen_characters_or_more() {
        assert!(validate_password("fourteen chars").is_err());
        assert!(validate_password("fifteen letters").is_ok());
        // Characters count, not bytes: these fourteen are 28 bytes.
        assert!(validate_password(&"\u{e9}".repeat(14)).is_err());
        assert!(validate_password(&"\u{e9}".repeat(15)).is_ok());
        assert!(validate_password(&" ".repeat(15)).is_err());
        assert!(validate_password(&"a".repeat(512)).is_ok());
        assert!(validate_password(&"a".repeat(513)).is_err());
    }
}
