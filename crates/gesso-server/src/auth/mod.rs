//! Passkey sign-in, sessions and roles.
//!
//! - `webauthn`: pure-Rust ceremony verification (ES256, attestation none).
//! - `lockout`: per-account and per-IP exponential back-off.
//! - `session`: token generation, hashing and the cookie.
//! - `guard`: 401/403 middleware.
//! - `handlers`: the `/api/auth/*` routes.

mod guard;
mod handlers;
mod lockout;
mod session;
mod webauthn;

#[cfg(test)]
mod tests;

pub(crate) use guard::any_user as signed_in_guard;
pub(crate) use guard::current_user;
pub use guard::{editor_api as editor_guard, AuthUser, Need};
pub use handlers::router;
pub(crate) use webauthn::ct_eq;

pub(crate) fn hash_secret(raw: &str) -> [u8; 32] {
    session::hash_token(raw)
}

/// Test helper: insert a user with `role` and a live session; returns the
/// `Cookie` header value that authenticates as them.
#[cfg(test)]
pub(crate) async fn test_session(pool: &sqlx::SqlitePool, name: &str, role: &str) -> String {
    let id = gesso_core::content::new_id();
    sqlx::query("INSERT INTO users (id, name, role, created_at) VALUES (?, ?, ?, 0)")
        .bind(&id)
        .bind(name)
        .bind(role)
        .execute(pool)
        .await
        .unwrap();
    let token = session::new_token().unwrap();
    let now = gesso_db::now_ms();
    gesso_db::sessions::create(
        pool,
        &session::hash_token(&token),
        &id,
        now,
        now + session::TTL_MS,
    )
    .await
    .unwrap();
    format!("{}={token}", session::COOKIE)
}

use crate::config::{Config, Secret};
use lockout::{Lockout, Policy};
use std::net::IpAddr;

/// Auth settings and lockout state, shared through `AppState`.
pub struct Auth {
    pub(crate) rp_id: String,
    pub(crate) origin: String,
    /// Keyed by (user, client address): knowing a credential ID must not let
    /// anyone lock the owner out from every other address.
    pub(crate) account_lock: Lockout<(String, IpAddr)>,
    /// Global ceiling on pending challenges; the oldest are evicted past it.
    pub(crate) max_pending_challenges: i64,
    pub(crate) ip_lock: Lockout<IpAddr>,
    /// SHA-256 of the first-run setup token. `None` only for a loopback bind
    /// whose origin is also localhost, when `GESSO_SETUP_TOKEN` is unset, so
    /// local `cargo run` stays unblocked.
    pub(crate) setup_token_hash: Option<[u8; 32]>,
}

impl Auth {
    pub fn new(config: &Config) -> Self {
        Self {
            rp_id: config.rp_id.clone(),
            origin: config.origin.clone(),
            account_lock: Lockout::new(Policy::ACCOUNT),
            max_pending_challenges: handlers::MAX_PENDING_CHALLENGES,
            ip_lock: Lockout::new(Policy::IP),
            setup_token_hash: setup_token_hash(config),
        }
    }
}

fn setup_token_hash(config: &Config) -> Option<[u8; 32]> {
    if let Some(raw) = config.setup_token.as_ref().and_then(Secret::expose) {
        return Some(session::hash_token(raw));
    }
    if config.addr.ip().is_loopback() && origin_is_localhost(&config.origin) {
        return None;
    }
    let token = session::new_token().expect("setup token");
    tracing::warn!(
        addr = %config.addr,
        origin = %config.origin,
        "public origin or non-loopback bind without GESSO_SETUP_TOKEN; a one-time setup token was written to stderr"
    );
    eprintln!("Gesso first-run setup token (required until an owner exists): {token}");
    Some(session::hash_token(&token))
}

fn origin_is_localhost(origin: &str) -> bool {
    let Some(rest) = origin
        .strip_prefix("https://")
        .or_else(|| origin.strip_prefix("http://"))
    else {
        return false;
    };
    let host = match rest.rsplit_once(':') {
        Some((host, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => host,
        _ => rest,
    };
    let host = host
        .strip_prefix('[')
        .and_then(|h| h.strip_suffix(']'))
        .unwrap_or(host);
    host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "::1"
}
