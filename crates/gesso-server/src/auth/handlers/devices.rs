//! Account-scoped profile, browser sessions and passkey management.
use super::*;
use axum::http::HeaderMap;
use gesso_db::account as db;
use gesso_db::sessions::Asked;

/// Store a coarse hint, never the raw User-Agent. This is not proof of identity.
pub(super) fn label(headers: &HeaderMap) -> String {
    let ua = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let browser = [
        ("Edg/", "Edge"),
        ("Firefox/", "Firefox"),
        ("FxiOS/", "Firefox"),
        ("Chrome/", "Chrome"),
        ("CriOS/", "Chrome"),
        ("Safari/", "Safari"),
    ]
    .into_iter()
    .find(|(s, _)| ua.contains(s))
    .map_or("Browser", |(_, n)| n);
    let os = [
        ("iPhone", "iPhone"),
        ("iPad", "iPad"),
        ("Android", "Android"),
        ("Windows", "Windows"),
        ("Macintosh", "Mac"),
        ("Linux", "Linux"),
    ]
    .into_iter()
    .find(|(s, _)| ua.contains(s));
    match os {
        Some((_, name)) => format!("{browser} on {name}"),
        None => browser.into(),
    }
}

fn current(headers: &HeaderMap) -> Res<[u8; 32]> {
    session::token_from_headers(headers)
        .map(session::hash_token)
        .ok_or_else(|| ApiError::unauthorized().into())
}

pub(super) async fn list(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    headers: HeaderMap,
) -> Res<Json<Value>> {
    let id = &user.user_id;
    let name = db::display_name(&state.pool, id).await?;
    let email = db::email(&state.pool, id).await?;
    let password = gesso_db::passwords::enabled(&state.pool, id).await?;
    let keys = db::keys(&state.pool, id).await?;
    let connections = connections(&state, id).await?;
    let devices = db::devices(&state.pool, id, &current(&headers)?).await?;
    let mut body = json!({
        "name":user.name,"displayName":name,"email":email,"role":user.role,
        "passwordEnabled":password,"connections":connections.working,"stoppedConnections":connections.stopped,
        "keys":keys.iter().map(|k|json!({"id":k.id,"label":k.label,"created":k.created,"used":k.used})).collect::<Vec<_>>(),
        "devices":devices.iter().map(|d|json!({"id":d.id,"label":d.device,"created":d.created,"expires":d.expires,"seen":d.seen,"method":d.method,"current":d.current==1})).collect::<Vec<_>>()
    });
    super::own_json(&mut body, user.own.as_ref());
    if let Some((label, _)) = gesso_db::sso::offer(&state.pool).await? {
        let connected = gesso_db::sso::identity(&state.pool, id).await?.is_some();
        body["sso"] = json!({ "label": label, "connected": connected });
    }
    body["about"] = json!({
        "version": env!("CARGO_PKG_VERSION"),
        "license": env!("CARGO_PKG_LICENSE"),
        "source": state.config.host.source(),
    });
    Ok(Json(body))
}

pub(super) async fn profile(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Wire(body): Wire<NameBody>,
) -> Res<Json<Value>> {
    let name = valid_name(&body.name)?;
    // What they wrote can have their name on it. The answer does not wait.
    let _owed = crate::publish::owe(&state);
    db::update_profile(&state.pool, &user.user_id, &name).await?;
    audit_event(&state, "profile_updated", Some(&user.user_id), ip, None).await;
    Ok(Json(json!({"ok":true})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Target {
    id: String,
}
impl WireBody for Target {
    const MAX_BYTES: usize = 2048;
    fn validate(&self) -> Res<()> {
        check_len(&self.id, CRED_ID_MAX)
    }
}

pub(super) async fn revoke(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Wire(body): Wire<Drop>,
) -> Res<Json<Value>> {
    let ended = db::revoke(
        &state.pool,
        &user.user_id,
        &body.id,
        &current(&headers)?,
        apps(body.end_connections, &ip.to_string()),
    )
    .await?;
    if !ended {
        return Err(ApiError::not_found().into());
    }
    audit_event(&state, "session_revoked", Some(&user.user_id), ip, None).await;
    Ok(Json(json!({"ok":true})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Rename {
    id: String,
    name: String,
}
impl WireBody for Rename {
    const MAX_BYTES: usize = 3072;
    fn validate(&self) -> Res<()> {
        check_b64(&self.id, CRED_ID_MAX)?;
        check_len(&self.name, NAME_FIELD_MAX)
    }
}
pub(super) async fn rename(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Wire(body): Wire<Rename>,
) -> Res<Json<Value>> {
    let name = valid_name(&body.name)?;
    if !db::rename(&state.pool, &user.user_id, &body.id, &name).await? {
        return Err(ApiError::not_found().into());
    }
    audit_event(&state, "passkey_renamed", Some(&user.user_id), ip, None).await;
    Ok(Json(json!({"ok":true})))
}

// A blank target requests enrollment. Otherwise verify a key other than the one being removed.
fn scope(headers: &HeaderMap, target: &str) -> Res<Value> {
    Ok(json!({"manage":b64url(&current(headers)?),"target":target}))
}

pub(super) async fn begin(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Wire(body): Wire<Target>,
) -> Res<Json<Value>> {
    let who = caller(&state, ip, &headers, Some(&user.user_id)).await?;
    let keys = db::keys(&state.pool, &user.user_id).await?;
    if keys.is_empty() {
        return Err(bad_request());
    }
    if !body.id.is_empty() && (!keys.iter().any(|k| k.id == body.id) || keys.len() < 2) {
        return Err(bad_request());
    }
    let mut opts = assertion_options(&state, &who, scope(&headers, &body.id)?).await?;
    opts.0["allowCredentials"] = json!(keys
        .iter()
        .filter(|k| k.id != body.id)
        .map(|k| json!({"type":"public-key","id":k.id}))
        .collect::<Vec<_>>());
    Ok(opts)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Change {
    id: String,
    name: String,
    assertion: LoginBody,
    #[serde(default, rename = "endConnections")]
    end_connections: bool,
}
impl WireBody for Change {
    const MAX_BYTES: usize = BODY_LIMIT;
    fn validate(&self) -> Res<()> {
        check_len(&self.id, CRED_ID_MAX)?;
        check_len(&self.name, NAME_FIELD_MAX)?;
        self.assertion.validate()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Enroll {
    name: String,
    #[serde(default)]
    assertion: Option<LoginBody>,
    #[serde(default, rename = "currentPassword")]
    current_password: Option<String>,
}
impl WireBody for Enroll {
    const MAX_BYTES: usize = BODY_LIMIT;
    fn validate(&self) -> Res<()> {
        check_len(&self.name, NAME_FIELD_MAX)?;
        if let Some(assertion) = &self.assertion {
            assertion.validate()?;
        }
        if let Some(current) = &self.current_password {
            check_len(current, 512)?;
        }
        Ok(())
    }
}

/// First passkey on a password account: current password or a fresh assertion.
pub(super) async fn enroll(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Wire(body): Wire<Enroll>,
) -> Res<Json<Value>> {
    let who = caller(&state, ip, &headers, Some(&user.user_id)).await?;
    check_lock(&state, &who)?;
    let label = valid_name(&body.name)?;
    let keys = db::keys(&state.pool, &user.user_id).await?;
    if !keys.is_empty() {
        return Err(ApiError::conflict("passkey already registered").into());
    }
    if !gesso_db::passwords::enabled(&state.pool, &user.user_id).await? {
        return Err(ApiError::unprocessable("password required to add a passkey").into());
    }
    let reauth = if let Some(assertion) = body.assertion {
        let verified = verify_login(&state, (ip, &who), assertion, scope(&headers, "")?).await?;
        if verified.id != user.user_id {
            return Err(ApiError::unauthorized().into());
        }
        "assertion"
    } else if let Some(current) = body.current_password {
        let stored = gesso_db::passwords::hash_for(&state.pool, &user.user_id).await?;
        if !super::password::confirm(&state, &user.user_id, &who, current, stored).await? {
            return Err(ApiError::unauthorized().into());
        }
        "password"
    } else {
        return Err(ApiError::unauthorized().into());
    };
    let payload = json!({
        "enroll": b64url(&current(&headers)?),
        "proof": "",
        "reauth": reauth,
        "label": label,
    });
    let challenge = issue_challenge(&state, &who, "login", &payload).await?;
    let mut opts = creation_options(&state, &challenge, &user.user_id, &user.name);
    opts["user"]["displayName"] = json!(db::display_name(&state.pool, &user.user_id).await?);
    opts["excludeCredentials"] = json!([]);
    Ok(Json(opts))
}

/// A session or a passkey that goes.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Drop {
    id: String,
    #[serde(default)]
    end_connections: bool,
}
impl WireBody for Drop {
    const MAX_BYTES: usize = 2048;
    fn validate(&self) -> Res<()> {
        check_len(&self.id, CRED_ID_MAX)
    }
}

/// Drop the last passkey when password sign-in remains available.
pub(super) async fn drop_key(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Wire(body): Wire<Drop>,
) -> Res<Json<Value>> {
    if body.id.is_empty() {
        return Err(bad_request());
    }
    let removed = db::remove_last_with_password(
        &state.pool,
        Asked::By(&user),
        &user.user_id,
        &current(&headers)?,
        &body.id,
        apps(body.end_connections, &ip.to_string()),
    )
    .await?;
    if !removed {
        return Err(bad_request());
    }
    audit_event(&state, "passkey_removed", Some(&user.user_id), ip, None).await;
    Ok(Json(json!({"ok":true})))
}

pub(super) async fn change(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Wire(body): Wire<Change>,
) -> Res<Json<Value>> {
    let proof = body.assertion.id.clone();
    let who = caller(&state, ip, &headers, Some(&user.user_id)).await?;
    let from = (ip, &who);
    let verified = verify_login(&state, from, body.assertion, scope(&headers, &body.id)?).await?;
    if verified.id != user.user_id {
        return Err(ApiError::unauthorized().into());
    }
    if !body.id.is_empty() {
        let removed = db::remove(
            &state.pool,
            Asked::By(&user),
            &user.user_id,
            &current(&headers)?,
            &proof,
            &body.id,
            apps(body.end_connections, &ip.to_string()),
        )
        .await?;
        if !removed {
            return Err(bad_request());
        }
        audit_event(&state, "passkey_removed", Some(&user.user_id), ip, None).await;
        return Ok(Json(json!({"ok":true})));
    }
    let label = valid_name(&body.name)?;
    let keys = db::keys(&state.pool, &user.user_id).await?;
    if keys.len() >= 10 {
        return Err(ApiError::conflict("passkey limit reached").into());
    }
    // Reuse the login challenge store with a distinct payload. An assertion
    // cannot consume enrollment as a login (and vice versa).
    let payload = json!({"enroll":b64url(&current(&headers)?),"proof":proof,"label":label});
    let challenge = issue_challenge(&state, &who, "login", &payload).await?;
    let mut opts = creation_options(&state, &challenge, &user.user_id, &user.name);
    opts["user"]["displayName"] = json!(db::display_name(&state.pool, &user.user_id).await?);
    opts["excludeCredentials"] = json!(keys
        .iter()
        .map(|k| json!({"type":"public-key","id":k.id}))
        .collect::<Vec<_>>());
    Ok(Json(opts))
}

pub(super) async fn finish(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Wire(body): Wire<RegisterBody>,
) -> Res<Json<Value>> {
    let who = caller(&state, ip, &headers, Some(&user.user_id)).await?;
    let (reg, payload) = finish_registration(&state, (ip, &who), "login", &body).await?;
    let token = current(&headers)?;
    if payload["enroll"] != b64url(&token) {
        return Err(ApiError::unauthorized().into());
    }
    let key = db::NewKey {
        id: &b64url(&reg.credential_id),
        label: payload_str(&payload, "label")?,
        public_key: &reg.public_key,
        count: reg.sign_count,
    };
    let proof = payload_str(&payload, "proof")?;
    let added = if proof.is_empty() {
        let reauth = payload_str(&payload, "reauth")?;
        if reauth != "password" && reauth != "assertion" {
            return Err(ApiError::unauthorized().into());
        }
        db::add_first(&state.pool, Asked::By(&user), &user.user_id, &token, key).await?
    } else {
        db::add(
            &state.pool,
            Asked::By(&user),
            &user.user_id,
            &token,
            proof,
            key,
        )
        .await?
    };
    if !added {
        return Err(ApiError::conflict("cannot add passkey").into());
    }
    audit_event(&state, "passkey_added", Some(&user.user_id), ip, None).await;
    Ok(Json(json!({"ok":true})))
}
