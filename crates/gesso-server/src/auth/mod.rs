//! Passkey sign-in, sessions and roles.
//!
//! - `webauthn`: ceremony verification (ES256 and RS256, attestation none).
//! - `lockout`: per-account and per-IP exponential back-off.
//! - `session`: token generation, hashing and the cookie.
//! - `arrival`: the cookies of a new session, and the notice of a new browser.
//! - `guard`: 401/403 middleware.
//! - `setup`: who may create the first owner.
//! - `oidc`: sign-in with an identity provider.
//! - `reset`: `gesso reset-owner`.
//! - `totp`: authenticator app and recovery codes.
//! - `handlers`: the `/api/auth/*` routes.

mod arrival;
mod guard;
mod handlers;
mod lockout;
mod oidc;
mod reset;
mod session;
mod setup;
mod totp;
mod webauthn;

#[cfg(test)]
mod tests;

pub(crate) use guard::any_user as signed_in_guard;
pub(crate) use guard::current_user;
pub use guard::{editor_api as editor_guard, AuthUser, Need};
pub use handlers::router;
pub use reset::{run_cli as reset_owner, ResetOwnerArgs};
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
        now + gesso_db::lifetimes::Lifetimes::default().longest,
    )
    .await
    .unwrap();
    format!("{}={token}", session::COOKIE)
}

use crate::config::Config;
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
    pub(crate) setup: setup::SetupGate,
    /// Set while the last use of a session is being written down.
    pub(crate) touching: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Auth {
    pub fn new(config: &Config) -> Self {
        Self {
            rp_id: config.rp_id.clone(),
            origin: config.origin.clone(),
            account_lock: Lockout::new(Policy::ACCOUNT),
            max_pending_challenges: handlers::MAX_PENDING_CHALLENGES,
            ip_lock: Lockout::new(Policy::IP),
            setup: setup::SetupGate::new(config),
            touching: Default::default(),
        }
    }
}
