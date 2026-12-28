//! Passkey sign-in, sessions and roles.
//!
//! - `webauthn`: ceremony verification (ES256 and RS256, attestation none).
//! - `lockout`: per-account and per-caller exponential back-off.
//! - `caller`: whom a limit counts against.
//! - `places`: work that costs something, shared fairly.
//! - `session`: token generation, hashing and the cookie.
//! - `arrival`: the cookies of a new session, and the notice of a new browser.
//! - `guard`: 401/403 middleware.
//! - `doors`: what every address asks for, and what a limit means there.
//! - `still_in`: the same question again, once the body is there.
//! - `setup`: who may create the first owner.
//! - `oidc`: sign-in with an identity provider.
//! - `reset`: `gesso reset-owner`.
//! - `totp`: authenticator app and recovery codes.
//! - `handlers`: the `/api/auth/*` routes.

mod arrival;
mod caller;
pub(crate) mod doors;
mod guard;
mod guest;
mod handlers;
mod lockout;
mod oidc;
mod places;
mod reset;
mod session;
mod setup;
mod still_in;
mod totp;
mod visitor;
mod webauthn;

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) use doors::JustKnocks;
pub(crate) use doors::Part;
pub(crate) use guard::any_user as signed_in_guard;
pub(crate) use guard::current_user;
pub use guard::{editor_api as editor_guard, AuthUser, Need};
pub(crate) use guest::{demo_guest, demo_key, demo_owner, demo_pass, demo_session, demo_ticket};
pub use handlers::{callback_router, moving_router, router};
pub(crate) use handlers::{hash_for_link, opens_link, prove, reset_letter, Proof};
pub(crate) use oidc::provider::{read_elsewhere, Elsewhere};
pub(crate) use reset::owner;
pub use reset::{run_cli as reset_owner, ResetOwnerArgs};
pub(crate) use session::token_from_headers as session_token;
pub(crate) use still_in::StillIn;
pub(crate) use webauthn::ct_eq;

/// 256 random bits for an address that only some people know.
pub(crate) fn new_secret() -> Result<String, getrandom::Error> {
    session::new_token()
}

pub(crate) fn hash_secret(raw: &str) -> [u8; 32] {
    session::hash_token(raw)
}

/// Test helper: insert a user with `role` and a live session; returns the
/// `Cookie` header value that authenticates as them.
#[cfg(test)]
pub(crate) async fn test_session(pool: &sqlx::SqlitePool, name: &str, role: &str) -> String {
    let id = gesso_core::content::new_id();
    sqlx::query("INSERT INTO users (id, name, role, may_design, created_at) VALUES (?1, ?2, ?3, ?3 = 'editor', 0)")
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
use caller::Caller;
use lockout::{Lockout, Policy};
use places::Places;
use std::sync::Arc;
use std::time::Duration;

/// Auth settings and lockout state, shared through `AppState`.
pub struct Auth {
    pub(crate) rp_id: String,
    pub(crate) origin: String,
    /// Keyed by (user, caller): knowing a credential ID must not let anyone
    /// lock the owner out from every other address.
    pub(crate) account_lock: Lockout<(String, Caller)>,
    /// Global ceiling on pending challenges; the oldest are evicted past it.
    pub(crate) max_pending_challenges: i64,
    /// Wrong passwords, passkeys and links of one caller.
    pub(crate) caller_lock: Lockout<Caller>,
    /// Codes of one caller that the identity provider refused. It opens and
    /// closes nothing but the way back from there.
    pub(crate) answer_lock: Lockout<Caller>,
    /// Argon2id uses 19 MiB per operation. This bounds memory and workers.
    hashing: Arc<Places>,
    /// People who come back from the identity provider at once.
    answers: Arc<Places>,
    /// Links to a new password one address asks for, right or wrong.
    pub(crate) forgot_lock: Lockout<Caller>,
    /// How many of these are looked at behind the answer.
    forgotten: Arc<tokio::sync::Semaphore>,
    pub(crate) setup: setup::SetupGate,
    /// A site from another server that waits for a yes.
    pub(crate) arrived: crate::host::moving::Waiting,
    /// Set while the last use of a session is being written down.
    pub(crate) touching: Arc<std::sync::atomic::AtomicBool>,
}

impl Auth {
    pub fn new(config: &Config) -> Self {
        Self {
            rp_id: config.rp_id.clone(),
            origin: config.origin.clone(),
            account_lock: Lockout::new(Policy::ACCOUNT),
            max_pending_challenges: handlers::MAX_PENDING_CHALLENGES,
            caller_lock: Lockout::new(Policy::CALLER),
            answer_lock: Lockout::new(Policy::ANSWER),
            // Tests run without optimisation, many at a time.
            hashing: Places::new(3, 1, Duration::from_secs(if cfg!(test) { 60 } else { 5 })),
            answers: Places::new(12, 4, Duration::from_secs(10)),
            forgot_lock: Lockout::new(Policy::FORGOT),
            forgotten: Arc::new(tokio::sync::Semaphore::new(16)),
            setup: setup::SetupGate::new(config),
            arrived: Default::default(),
            touching: Default::default(),
        }
    }
}
