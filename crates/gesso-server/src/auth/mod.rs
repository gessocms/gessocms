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

pub use guard::{editor_api as editor_guard, AuthUser, Need};
pub use handlers::router;

use crate::config::Config;
use lockout::{Lockout, Policy};
use std::net::IpAddr;

/// Auth settings and lockout state, shared through `AppState`.
pub struct Auth {
    pub(crate) rp_id: String,
    pub(crate) origin: String,
    pub(crate) account_lock: Lockout<String>,
    pub(crate) ip_lock: Lockout<IpAddr>,
}

impl Auth {
    pub fn new(config: &Config) -> Self {
        Self {
            rp_id: config.rp_id.clone(),
            origin: config.origin.clone(),
            account_lock: Lockout::new(Policy::ACCOUNT),
            ip_lock: Lockout::new(Policy::IP),
        }
    }
}
