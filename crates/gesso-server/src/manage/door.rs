//! Who a request is from: the key in its `Authorization` header, and how much
//! that key has asked for lately.

use super::{Shared, KEY};
use crate::auth::{hash_secret, StillIn};
use crate::http::gate::Source;
use crate::http::rate_limit::{client_ip, FormLimiter};
use crate::http::{ApiError, AppState};
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::Json;
use gesso_db::api_keys::{self, ApiKey};
use gesso_db::{audit, connections};
use serde_json::json;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;

#[derive(Clone)]
pub(super) struct Door {
    pub state: AppState,
    pub shared: Arc<Shared>,
}

/// What each key may ask for. Reading allows for a build that reads a whole
/// site, and writing for an import of some hundred entries.
pub(super) struct Rates {
    reads: FormLimiter,
    writes: FormLimiter,
}

impl Default for Rates {
    fn default() -> Self {
        Self {
            // 3000 in a minute, and 300.
            reads: FormLimiter::new(1000, 50),
            writes: FormLimiter::new(100, 5),
        }
    }
}

impl Rates {
    fn allow(&self, key: &str, reads: bool) -> bool {
        // A key counts wherever it is used from.
        let anywhere = IpAddr::V4(Ipv4Addr::UNSPECIFIED);
        let of = if reads { &self.reads } else { &self.writes };
        of.allow(anywhere, key)
    }
}

/// The key as it was sent, if it looks like one.
fn sent(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, key) = value.split_once(' ')?;
    let key = key.trim();
    let fits = scheme.eq_ignore_ascii_case("bearer")
        && key.starts_with(KEY)
        && (20..=200).contains(&key.len());
    fits.then_some(key)
}

fn no_key(error: &str, message: &str) -> Response {
    let ask = [(header::WWW_AUTHENTICATE, "Bearer realm=\"gesso\"")];
    let body = json!({ "error": error, "message": message });
    (StatusCode::UNAUTHORIZED, ask, Json(body)).into_response()
}

async fn known(state: &AppState, key: Option<String>, ip: IpAddr) -> Result<ApiKey, Response> {
    let Some(key) = key else {
        return Err(no_key(
            "no_key",
            "Send a key of this site as Authorization: Bearer gso_… Somebody makes one in the editor, under Settings, Connections, API keys.",
        ));
    };
    let now = gesso_db::now_ms();
    let found = api_keys::lookup(&state.pool, &hash_secret(&key), now).await;
    if let Some(key) = found.map_err(|err| ApiError::from(err).into_response())? {
        // A key reads and changes the whole site, like an app. So there is
        // none for people who work on a part of it.
        if key.user.reach().is_limited() {
            return Err(ApiError::outside().into_response());
        }
        return Ok(key);
    }
    // Whoever tries many has the small share of the editor, not the large one
    // of a build.
    if !state.limiter.allow(ip, Source::Unsaid) {
        return Err(ApiError::rate_limited().into_response());
    }
    Err(no_key(
        "unknown_key",
        "This key does not work. It ended, was deleted, or its person has to confirm it with a second step.",
    ))
}

pub(super) async fn open(State(door): State<Door>, mut request: Request, next: Next) -> Response {
    let Door { state, shared } = door;
    let peer = request.extensions().get::<ConnectInfo<SocketAddr>>();
    let peer = peer.map_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED), |c| {
        c.0.ip().to_canonical()
    });
    let ip = client_ip(peer, request.headers(), state.trusted_proxy.as_ref());
    let key = sent(request.headers()).map(str::to_owned);
    let key = match known(&state, key, ip).await {
        Ok(key) => key,
        Err(refused) => return refused,
    };
    if !shared.rates.allow(&key.id, request.method().is_safe()) {
        let message =
            "This key asked for too much in a short time. Go on after the seconds in Retry-After.";
        return ApiError::too_many(message).into_response();
    }
    let used = connections::touch(&state.pool, &key.id, key.last_used_at, gesso_db::now_ms());
    if let Err(error) = used.await {
        // Reading works while somebody else writes for long.
        tracing::debug!(%error, "could not note the use of a key");
    }
    let (user, name) = (key.user.clone(), key.name.clone());
    request.extensions_mut().insert(key);
    let answer = StillIn::watch(&state, user, request).answer(next);
    let mut response = audit::through(&name, answer).await;
    let kept = HeaderValue::from_static("no-store");
    response.headers_mut().insert(header::CACHE_CONTROL, kept);
    response
}
