//! How an app gets a connection: OAuth 2.1 with PKCE, for apps that describe
//! themselves in a document ([`super::clients`]) and hold no password.
//!
//! What an app shows later is a random value of which only the hash is
//! stored. The renewal of a connection gives the same answer to the same
//! question for a minute, so an app that lost it can ask again; an older
//! renewal token ends the connection.

use super::clients::{Client, Redirect};
use super::notice;
use super::words::{consent, oauth as say};
use crate::http::{AppState, ClientIp};
use crate::secretbox::hmac_sha256;
use axum::extract::{RawQuery, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Redirect as See, Response};
use axum::Json;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use gesso_db::connections::{self, FirstTokens, NewCode, PickedUp, Pickup, GRACE};
use gesso_db::sessions::Asked;
use gesso_db::sessions::SessionUser;
use serde_json::{json, Value};
use std::sync::Arc;
use url::form_urlencoded::{byte_serialize, parse};
use url::Url;

/// Longest request to connect. Apps send a few hundred characters.
pub(crate) const MAX_REQUEST: usize = 6 * 1024;
const MAX_FORM: usize = 8 * 1024;
const ACCESS_TTL: i64 = 60 * 60 * 1000;
const ACCESS: &str = "gsoa_";
const REFRESH: &str = "gsor_";
/// Characters of the part that all renewal tokens of a connection share.
const FAMILY: usize = 22;

pub(crate) fn no_store(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// The address an app is given, and the only one tokens are good for.
pub(super) fn address(state: &AppState) -> String {
    format!("{}/mcp", state.origin)
}

pub(super) async fn resource(State(state): State<AppState>) -> Json<Value> {
    Json(json!({
        "resource": address(&state),
        "authorization_servers": [state.origin],
        "bearer_methods_supported": ["header"],
        "resource_name": "Gesso",
    }))
}

pub(super) async fn server(State(state): State<AppState>) -> Json<Value> {
    let origin = &state.origin;
    Json(json!({
        "issuer": origin,
        "authorization_endpoint": format!("{origin}/oauth/authorize"),
        "token_endpoint": format!("{origin}/oauth/token"),
        "revocation_endpoint": format!("{origin}/oauth/revoke"),
        "response_types_supported": ["code"],
        "response_modes_supported": ["query"],
        "grant_types_supported": ["authorization_code", "refresh_token"],
        "code_challenge_methods_supported": ["S256"],
        "token_endpoint_auth_methods_supported": ["none"],
        "revocation_endpoint_auth_methods_supported": ["none"],
        "client_id_metadata_document_supported": true,
        "authorization_response_iss_parameter_supported": true,
    }))
}

/// Hand the request to the editor, which signs the person in and shows the
/// consent page. Nothing is read, stored or fetched for somebody unknown.
pub(super) async fn authorize(RawQuery(query): RawQuery) -> Response {
    let query = query.unwrap_or_default();
    if query.len() > MAX_REQUEST {
        return (StatusCode::BAD_REQUEST, consent::TOO_LONG).into_response();
    }
    let query: String = byte_serialize(query.as_bytes()).collect();
    no_store(See::to(&format!("/editor/?connect={query}")).into_response())
}

/// A request to connect that can be shown to a person.
pub(super) struct Request {
    pub client: Arc<Client>,
    pub back: Redirect,
    /// As the app wrote it, for the comparison when it picks the code up.
    redirect_uri: String,
    challenge: String,
    state: Option<String>,
}

/// Why a request to connect cannot be shown.
pub(super) enum NotShown {
    /// Nobody knows where to send the browser, or it must not go there.
    Here(String),
    /// The app made a mistake it can read about, if the person sends them back.
    Back(Box<Faulty>),
}

/// A request that no answer but an error fits.
pub(super) struct Faulty {
    pub client: Arc<Client>,
    pub back: Redirect,
    /// The way back, with the error.
    pub to: Url,
    /// What is wrong, for the makers of the app.
    pub why: &'static str,
}

impl Request {
    pub(super) async fn read(
        state: &AppState,
        person: &str,
        query: &str,
    ) -> Result<Self, NotShown> {
        let here = |text: &str| NotShown::Here(text.to_owned());
        if query.len() > MAX_REQUEST {
            return Err(here(consent::TOO_LONG));
        }
        let form = Form::read(query.as_bytes()).ok_or_else(|| here(consent::TWICE))?;
        let id = form.get("client_id").ok_or_else(|| here(consent::NO_APP))?;
        let redirect_uri = form
            .get("redirect_uri")
            .ok_or_else(|| here(consent::NO_RETURN))?;
        let client = state.connect.clients.get(state, person, id);
        let client = client.await.map_err(NotShown::Here)?;
        let back = client.redirect(redirect_uri).map_err(NotShown::Here)?;
        let app_state = form.get("state").map(str::to_owned);
        let refuse = |error, why| {
            Err(NotShown::Back(Box::new(Faulty {
                to: failed(state, &back, app_state.as_deref(), error, why),
                client: Arc::clone(&client),
                back: back.clone(),
                why,
            })))
        };
        if form.get("response_type") != Some("code") {
            return refuse("unsupported_response_type", say::RESPONSE_TYPE);
        }
        let challenge = form.get("code_challenge").unwrap_or_default();
        if form.get("code_challenge_method") != Some("S256") || !is_token(challenge, 43, 43) {
            return refuse("invalid_request", say::CHALLENGE);
        }
        if form
            .get("resource")
            .is_some_and(|wanted| wanted != address(state))
        {
            return refuse("invalid_target", say::RESOURCE);
        }
        Ok(Self {
            challenge: challenge.to_owned(),
            redirect_uri: redirect_uri.to_owned(),
            state: app_state,
            client,
            back,
        })
    }

    /// Where the browser goes when the person says no.
    pub(super) fn denied(&self, state: &AppState) -> Url {
        failed(
            state,
            &self.back,
            self.state.as_deref(),
            "access_denied",
            say::DENIED,
        )
    }

    /// Where the browser goes when the person agrees, with a code for the app.
    pub(super) async fn allowed(
        &self,
        state: &AppState,
        user: &SessionUser,
        site: &str,
        level: connections::Level,
        replaces: bool,
    ) -> Result<Url, gesso_db::DbError> {
        let code = random::<32>()?;
        let new = NewCode {
            code_hash: &crate::auth::hash_secret(&code),
            site_id: site,
            user_id: &user.user_id,
            name: &self.client.name,
            client_id: &self.client.id,
            host: &self.back.host,
            redirect_uri: &self.redirect_uri,
            challenge: &self.challenge,
            level,
            strong: user.strong,
            replaces,
        };
        connections::add_code(&state.pool, Asked::By(user), &new, gesso_db::now_ms()).await?;
        let mut to = self.back.url.clone();
        to.query_pairs_mut().append_pair("code", &code);
        finish(state, &mut to, self.state.as_deref());
        Ok(to)
    }
}

fn failed(
    state: &AppState,
    back: &Redirect,
    app_state: Option<&str>,
    error: &str,
    text: &str,
) -> Url {
    let mut to = back.url.clone();
    to.query_pairs_mut()
        .append_pair("error", error)
        .append_pair("error_description", text);
    finish(state, &mut to, app_state);
    to
}

/// What every answer carries, so that an app knows which server it is from.
fn finish(state: &AppState, to: &mut Url, app_state: Option<&str>) {
    let mut query = to.query_pairs_mut();
    if let Some(app_state) = app_state {
        query.append_pair("state", app_state);
    }
    query.append_pair("iss", &state.origin);
}

/// Parameters that came once each. Twice the same name is refused: two
/// readers could pick different ones.
pub(crate) struct Form(Vec<(String, String)>);

impl Form {
    pub(crate) fn read(raw: &[u8]) -> Option<Self> {
        let mut pairs: Vec<(String, String)> = Vec::new();
        for (name, value) in parse(raw) {
            if pairs.iter().any(|(known, _)| *known == name) || pairs.len() > 40 {
                return None;
            }
            pairs.push((name.into_owned(), value.into_owned()));
        }
        Some(Self(pairs))
    }

    /// An empty value counts as none.
    pub(crate) fn get(&self, name: &str) -> Option<&str> {
        let found = self.0.iter().find(|(known, _)| known == name);
        found
            .map(|(_, value)| value.as_str())
            .filter(|value| !value.is_empty())
    }
}

pub(crate) fn is_token(value: &str, least: usize, most: usize) -> bool {
    (least..=most).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~'))
}

pub(super) fn random<const N: usize>() -> Result<String, gesso_db::DbError> {
    let mut raw = [0u8; N];
    getrandom::fill(&mut raw).map_err(|error| {
        tracing::error!(%error, "no random numbers");
        gesso_db::DbError::Busy
    })?;
    Ok(URL_SAFE_NO_PAD.encode(raw))
}

/// A refused token request, in the words of the standard.
pub(crate) struct Refused(pub &'static str, pub &'static str);

impl Refused {
    pub(crate) fn body(&self) -> Json<Value> {
        Json(json!({ "error": self.0, "error_description": self.1 }))
    }
}

impl IntoResponse for Refused {
    fn into_response(self) -> Response {
        let status = match self.0 {
            "temporarily_unavailable" => StatusCode::SERVICE_UNAVAILABLE,
            _ => StatusCode::BAD_REQUEST,
        };
        (status, self.body()).into_response()
    }
}

impl From<gesso_db::DbError> for Refused {
    fn from(error: gesso_db::DbError) -> Self {
        tracing::error!(error = ?error, "could not answer a token request");
        Self("temporarily_unavailable", say::BUSY)
    }
}

const ENDED: Refused = Refused("invalid_grant", say::ENDED);

/// The body of a form post.
pub(crate) async fn read_form(
    headers: &HeaderMap,
    body: axum::body::Body,
) -> Result<Form, Refused> {
    let wrong = || Refused("invalid_request", say::FORM);
    let kind = headers
        .get(header::CONTENT_TYPE)
        .and_then(|kind| kind.to_str().ok())
        .and_then(|kind| kind.split(';').next())
        .unwrap_or_default();
    if !kind
        .trim()
        .eq_ignore_ascii_case("application/x-www-form-urlencoded")
    {
        return Err(wrong());
    }
    let body = axum::body::to_bytes(body, MAX_FORM)
        .await
        .map_err(|_| wrong())?;
    Form::read(&body).ok_or_else(wrong)
}

pub(super) async fn token(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    body: axum::body::Body,
) -> Response {
    let answer = async {
        let form = read_form(&headers, body).await?;
        if form
            .get("resource")
            .is_some_and(|wanted| wanted != address(&state))
        {
            return Err(Refused("invalid_target", say::RESOURCE));
        }
        let ip = ip.to_string();
        match form.get("grant_type") {
            Some("authorization_code") => first(&state, &form, &ip).await,
            Some("refresh_token") => again(&state, &form, &ip).await,
            _ => Err(Refused("unsupported_grant_type", say::GRANT)),
        }
    };
    no_store(answer.await.into_response())
}

fn need<'a>(form: &'a Form, name: &str) -> Result<&'a str, Refused> {
    form.get(name)
        .ok_or(Refused("invalid_request", say::MISSING))
}

/// The first tokens, for a code.
async fn first(state: &AppState, form: &Form, ip: &str) -> Result<Json<Value>, Refused> {
    let code = need(form, "code")?;
    let verifier = need(form, "code_verifier")?;
    let client_id = need(form, "client_id")?;
    let redirect_uri = need(form, "redirect_uri")?;
    if !is_token(verifier, 43, 128) {
        return Err(ENDED);
    }
    let now = gesso_db::now_ms();
    let family = random::<16>()?;
    debug_assert_eq!(family.len(), FAMILY);
    let refresh = format!("{REFRESH}{family}{}", random::<32>()?);
    let access = format!("{ACCESS}{}", random::<32>()?);
    let picked_up = connections::pick_up(
        &state.pool,
        &Pickup {
            code_hash: &crate::auth::hash_secret(code),
            client_id,
            redirect_uri,
            challenge: &URL_SAFE_NO_PAD.encode(crate::auth::hash_secret(verifier)),
        },
        &FirstTokens {
            token_hash: &crate::auth::hash_secret(&access),
            expires_at: now + ACCESS_TTL + GRACE,
            family: &family,
            refresh_hash: &crate::auth::hash_secret(&refresh),
            rotation_key: random::<32>()?.as_bytes(),
        },
        Some(ip),
        now,
    )
    .await?;
    let made = match picked_up {
        PickedUp::Made(made) => made,
        // The consent page checked this, but that is some minutes ago.
        PickedUp::Full => return Err(Refused("invalid_grant", say::TOO_MANY)),
        PickedUp::Nothing => return Err(ENDED),
    };
    notice::connected(state, &made).await;
    Ok(tokens(&access, &refresh, &made.level))
}

/// The next tokens, for the last ones.
async fn again(state: &AppState, form: &Form, ip: &str) -> Result<Json<Value>, Refused> {
    let shown = need(form, "refresh_token")?;
    let client_id = need(form, "client_id")?;
    let family = shown
        .strip_prefix(REFRESH)
        .and_then(|rest| rest.get(..FAMILY))
        .ok_or(ENDED)?;
    let hash = crate::auth::hash_secret(shown);
    let now = gesso_db::now_ms();
    let found =
        connections::renewable(&state.pool, family, &hash, client_id, Some(ip), now).await?;
    let found = found.ok_or(ENDED)?;
    let derive = |what: &str| {
        let input = format!("{what} {shown}");
        URL_SAFE_NO_PAD.encode(hmac_sha256(&found.rotation_key, input.as_bytes()))
    };
    let refresh = format!("{REFRESH}{family}{}", derive("refresh"));
    let access = format!("{ACCESS}{}", derive("access"));
    let renewed = connections::renew(
        &state.pool,
        &found.id,
        &hash,
        &crate::auth::hash_secret(&refresh),
        &crate::auth::hash_secret(&access),
        now + ACCESS_TTL + GRACE,
        now,
    )
    .await?;
    if !renewed {
        return Err(ENDED);
    }
    Ok(tokens(&access, &refresh, &found.level))
}

fn tokens(access: &str, refresh: &str, level: &str) -> Json<Value> {
    Json(json!({
        "access_token": access,
        "token_type": "Bearer",
        "expires_in": ACCESS_TTL / 1000,
        "refresh_token": refresh,
        "scope": level,
    }))
}

/// An app says goodbye. The answer is the same whether it was known.
pub(super) async fn revoke(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    body: axum::body::Body,
) -> Response {
    let answer = async {
        let form = read_form(&headers, body).await?;
        let shown = need(&form, "token")?;
        let hash = crate::auth::hash_secret(shown);
        connections::end_by_token(&state.pool, &hash, Some(&ip.to_string())).await?;
        Ok::<_, Refused>(Json(json!({})))
    };
    no_store(answer.await.into_response())
}

/// For the reachability check: whether an answer is this server's.
pub(super) fn is_ours(state: &AppState, body: &[u8]) -> bool {
    serde_json::from_slice::<Value>(body).is_ok_and(|found| found["resource"] == address(state))
}
