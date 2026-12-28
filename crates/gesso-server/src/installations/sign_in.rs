//! One sign-in: this installation says who somebody is, and another one that an
//! owner added believes it.
//!
//! It is OpenID Connect with a code and PKCE, so the other side needs nothing
//! but what it has for any identity provider. The question comes to
//! [`AUTHORIZE`], which hands it to the editor: there the person is signed in
//! as always, and the editor asks [`visit`] in their name. The other side picks
//! the answer up at [`TOKEN`] with a secret of its own.
//!
//! An answer goes to one address only, that of the installation in the list. It
//! says who somebody is, never what they may do there.

use super::{one_in, words};
use crate::auth::{hash_secret, new_secret, session_token, AuthUser};
use crate::connect::{is_token, no_store, read_form, Form, Refused, MAX_REQUEST};
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use crate::secretbox::{open_parts, seal_parts, Purpose};
use axum::extract::{Path, RawQuery, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use gesso_core::content::validate_id;
use gesso_db::installations::{self as db, Arrival, NewCode, SigningKey};
use gesso_db::{now_ms, DbError};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::SqliteConnection;
use url::form_urlencoded::{byte_serialize, parse};
use url::Url;

const ISSUER: &str = "/api/auth/oidc";
/// A browser is sent here from another website.
pub(crate) const AUTHORIZE: &str = "/api/auth/oidc/authorize";
/// Another server asks here, with a secret in a header and no cookie.
pub(crate) const TOKEN: &str = "/api/auth/oidc/token";
/// Where the other side takes answers.
const BACK: &str = "/api/auth/sso/callback";
/// Tells the editor that a question is for this and not from an app.
const MARK: &str = "visit&";
/// Whoever is asked to prove anew who they are did so at most this long ago.
const JUST_NOW_MS: i64 = 10 * 60_000;
const TOKEN_LIVES_S: i64 = 5 * 60;

/// Below `/api/auth`. Everything is missing while nobody signs in elsewhere
/// from here.
pub(crate) fn public_router() -> Router<AppState> {
    Router::new()
        .route("/oidc/.well-known/openid-configuration", get(describe))
        .route("/oidc/keys", get(keys))
        .route("/oidc/authorize", get(authorize))
        .route("/oidc/token", post(token))
}

fn issuer(state: &AppState) -> String {
    format!("{}{ISSUER}", state.origin)
}

async fn signing_key(state: &AppState) -> Result<SigningKey, ApiError> {
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let key = db::key_in(&mut conn).await?;
    key.ok_or_else(ApiError::not_found)
}

async fn describe(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    signing_key(&state).await?;
    let issuer = issuer(&state);
    Ok(Json(json!({
        "issuer": issuer,
        "authorization_endpoint": format!("{issuer}/authorize"),
        "token_endpoint": format!("{issuer}/token"),
        "jwks_uri": format!("{issuer}/keys"),
        "response_types_supported": ["code"],
        "response_modes_supported": ["query"],
        "grant_types_supported": ["authorization_code"],
        "subject_types_supported": ["public"],
        "id_token_signing_alg_values_supported": ["EdDSA"],
        "code_challenge_methods_supported": ["S256"],
        "token_endpoint_auth_methods_supported": ["client_secret_basic"],
        "scopes_supported": ["openid", "profile", "email"],
        "claims_supported": ["sub", "name", "email", "email_verified", "amr"],
        "authorization_response_iss_parameter_supported": true,
    })))
}

/// The name of a key: nobody can mistake a new one for the one before.
fn kid(public: &str) -> String {
    URL_SAFE_NO_PAD.encode(&hash_secret(public)[..9])
}

async fn keys(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let key = signing_key(&state).await?;
    Ok(Json(json!({ "keys": [{
        "kty": "OKP", "crv": "Ed25519", "use": "sig", "alg": "EdDSA",
        "kid": kid(&key.public), "x": key.public,
    }] })))
}

/// Hand the question to the editor. Nothing is read or stored for somebody
/// unknown.
async fn authorize(RawQuery(query): RawQuery) -> Response {
    let query = query.unwrap_or_default();
    if query.len() > MAX_REQUEST {
        return (StatusCode::BAD_REQUEST, words::NOT_ASKED).into_response();
    }
    let query: String = byte_serialize(format!("{MARK}{query}").as_bytes()).collect();
    no_store(Redirect::to(&format!("/editor/?connect={query}")).into_response())
}

// ---- In the editor --------------------------------------------------------------

/// Let the people of an installation sign in there from here. The answer is the
/// only one that holds the secret. Again, it is a new one, and the one before
/// is worth nothing.
pub(super) async fn turn_on(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
) -> Res<Json<Value>> {
    let secret = new_secret().map_err(|_| ApiError::internal())?;
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    let one = one_in(&mut tx, &id).await?;
    if db::key_in(&mut tx).await?.is_none() {
        let (public, own) = crate::brand::new_keys().ok_or_else(ApiError::internal)?;
        let context = db::KEY.as_bytes();
        let server = super::server_secret(&state)?;
        let sealed = seal_parts(server, Purpose::Sites, context, own.as_bytes());
        let (nonce, ciphertext) = sealed.map_err(|_| ApiError::internal())?;
        let key = SigningKey {
            public,
            nonce: nonce.to_vec(),
            ciphertext,
        };
        db::store_key_in(&mut tx, &key).await?;
    }
    let who = (&*user.0.user_id, &*ip.to_string());
    db::set_sign_in(&mut tx, &one, Some(&hash_secret(&secret)), who).await?;
    tx.commit().await.map_err(DbError::from)?;
    Ok(Json(json!({
        "issuer": issuer(&state),
        "clientId": one.id,
        "secret": secret,
    })))
}

pub(super) async fn turn_off(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
) -> Res<StatusCode> {
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    let one = one_in(&mut tx, &id).await?;
    db::set_sign_in(&mut tx, &one, None, (&user.0.user_id, &ip.to_string())).await?;
    tx.commit().await.map_err(DbError::from)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Visit {
    query: String,
}

impl WireBody for Visit {
    const MAX_BYTES: usize = 2 * MAX_REQUEST;
    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

fn cannot(message: &'static str) -> Fail {
    let body = json!({ "error": "not_connectable", "message": message });
    Fail::Body(StatusCode::UNPROCESSABLE_ENTITY, Box::new(body))
}

/// Whoever is signed in here goes on to the other installation. It gets a code
/// at its own address, which nobody can name another one for.
pub(super) async fn visit(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    headers: HeaderMap,
    Wire(body): Wire<Visit>,
) -> Res<Json<Value>> {
    if user.visits_until.is_some() {
        return Err(cannot(words::SUPPORT));
    }
    let query = body.query.strip_prefix(MARK).unwrap_or(&body.query);
    let form = (query.len() <= MAX_REQUEST)
        .then(|| Form::read(query.as_bytes()))
        .flatten()
        .ok_or_else(|| cannot(words::NOT_ASKED))?;
    let id = form.get("client_id").unwrap_or_default();
    if validate_id(id).is_err() {
        return Err(cannot(words::NOT_ASKED));
    }
    // Only a person in a browser. An app or a key acts for somebody, but is not
    // them.
    let session = session_token(&headers).ok_or_else(ApiError::not_allowed)?;

    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    let one = db::get_in(&mut tx, id).await?.filter(|one| one.sign_in);
    let one = one.ok_or_else(|| cannot(words::UNKNOWN))?;
    if !db::may_see(&mut tx, &one.id, &user.user_id).await? {
        return Err(cannot(words::NOT_LISTED));
    }
    let back = format!("{}{BACK}", one.url);
    let openid = |scope: &str| scope.split(' ').any(|one| one == "openid");
    let good = form.get("redirect_uri") == Some(&back)
        && form.get("response_type") == Some("code")
        && form.get("scope").is_some_and(openid)
        && form.get("code_challenge_method") == Some("S256");
    let challenge = form.get("code_challenge").filter(|c| is_token(c, 43, 43));
    let nonce = form.get("nonce").filter(|n| n.len() <= 512);
    let answers = form.get("state").filter(|s| s.len() <= 512);
    let (true, Some(challenge), Some(nonce), Some(answers)) = (good, challenge, nonce, answers)
    else {
        return Err(cannot(words::NOT_ASKED));
    };
    let began = db::session_began(&mut tx, &hash_secret(session)).await?;
    let began = began.ok_or_else(ApiError::not_allowed)?;
    if form.get("max_age").is_some() && now_ms() - began > JUST_NOW_MS {
        return Err(cannot(words::AGAIN));
    }
    let code = new_secret().map_err(|_| ApiError::internal())?;
    let new = NewCode {
        code_hash: &hash_secret(&code),
        installation: &one.id,
        person: &user.user_id,
        challenge,
        question: nonce,
        strong: user.strong,
    };
    db::add_code_in(&mut tx, &new).await?;
    tx.commit().await.map_err(DbError::from)?;
    let mut to = Url::parse(&back).map_err(|_| ApiError::internal())?;
    to.query_pairs_mut()
        .append_pair("code", &code)
        .append_pair("state", answers)
        .append_pair("iss", &issuer(&state));
    Ok(Json(json!({ "to": to.as_str(), "name": one.name })))
}

// ---- Between the two servers ------------------------------------------------------

const ENDED: Refused = Refused("invalid_grant", "the code is not valid");
const NOBODY: Refused = Refused("invalid_client", "the client id or its secret is not valid");

/// The id and the secret of `client_secret_basic`, each quoted like a form.
fn basic(headers: &HeaderMap) -> Option<(String, String)> {
    let given = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let given = STANDARD.decode(given.strip_prefix("Basic ")?).ok()?;
    let given = String::from_utf8(given).ok()?;
    let (id, secret) = given.split_once(':')?;
    let plain = |text: &str| {
        parse(text.as_bytes())
            .next()
            .map(|(name, _)| name.into_owned())
    };
    Some((plain(id)?, plain(secret)?))
}

async fn token(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    body: axum::body::Body,
) -> Response {
    let answer = async {
        let form = read_form(&headers, body).await?;
        if form.get("grant_type") != Some("authorization_code") {
            return Err(Refused("unsupported_grant_type", "only codes are taken"));
        }
        let (id, secret) = basic(&headers).ok_or(NOBODY)?;
        let mut tx = gesso_db::begin_immediate(&state.pool).await?;
        let one = db::by_secret_in(&mut tx, &id, &hash_secret(&secret)).await?;
        let one = one.ok_or(NOBODY)?;
        let verifier = form.get("code_verifier").filter(|v| is_token(v, 43, 128));
        let verifier = verifier.ok_or(ENDED)?;
        if form.get("redirect_uri") != Some(&format!("{}{BACK}", one.url)) {
            return Err(ENDED);
        }
        let code = hash_secret(form.get("code").ok_or(ENDED)?);
        let challenge = URL_SAFE_NO_PAD.encode(hash_secret(verifier));
        let asked = (&code[..], &*challenge);
        let who = db::pick_up_in(&mut tx, &one, asked, &ip.to_string()).await?;
        let signed = match &who {
            Some(who) => Some(sign(&state, &mut tx, &one.id, who).await?),
            None => None,
        };
        // Also when it was refused: the code is used up.
        tx.commit().await.map_err(DbError::from)?;
        let signed = signed.ok_or(ENDED)?;
        Ok(Json(json!({
            // The standard asks for one. It opens nothing here.
            "access_token": new_secret().map_err(|_| DbError::Busy)?,
            "token_type": "Bearer",
            "expires_in": TOKEN_LIVES_S,
            "id_token": signed,
        })))
    };
    let answer: Result<Json<Value>, Refused> = answer.await;
    no_store(match answer {
        Err(refused) if refused.0 == NOBODY.0 => {
            let basic = [(header::WWW_AUTHENTICATE, "Basic realm=\"gesso\"")];
            (StatusCode::UNAUTHORIZED, basic, refused.body()).into_response()
        }
        answer => answer.into_response(),
    })
}

async fn sign(
    state: &AppState,
    conn: &mut SqliteConnection,
    to: &str,
    who: &Arrival,
) -> Result<String, DbError> {
    let broken = || {
        tracing::error!("the key that signs for other installations cannot be read");
        DbError::NotFound
    };
    let key = db::key_in(conn).await?.ok_or_else(broken)?;
    let server = super::server_secret(state).map_err(|_| broken())?;
    let context = db::KEY.as_bytes();
    let own = open_parts(server, Purpose::Sites, context, &key.nonce, &key.ciphertext);
    let own = own.map_err(|_| broken())?;
    let now = now_ms() / 1000;
    let mut claims = json!({
        "iss": issuer(state), "sub": who.user_id, "aud": to,
        "iat": now, "exp": now + TOKEN_LIVES_S,
        "nonce": who.question, "name": who.name,
    });
    if let Some(email) = &who.email {
        // Nobody checked here that it is theirs.
        claims["email"] = json!(email);
        claims["email_verified"] = json!(false);
    }
    if who.strong {
        claims["amr"] = json!(["mfa"]);
    }
    let head = json!({ "alg": "EdDSA", "typ": "JWT", "kid": kid(&key.public) });
    let part = |value: &Value| URL_SAFE_NO_PAD.encode(value.to_string());
    let text = format!("{}.{}", part(&head), part(&claims));
    let own = std::str::from_utf8(&own).map_err(|_| broken())?;
    let signature = crate::brand::sign_plain(own, &text).ok_or_else(broken)?;
    Ok(format!("{text}.{signature}"))
}
