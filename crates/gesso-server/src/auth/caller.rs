//! Who is asking, as far as limits are concerned.
//!
//! Many people can share an address, and strangers can be among them. Limits
//! that count by address alone let one of them keep all the others out. So
//! somebody we have a reason to know has limits of their own: they are as
//! strict, and nobody else can use them up.

use super::arrival::BROWSER;
use super::session;
use super::webauthn::b64url;
use crate::http::AppState;
use axum::http::HeaderMap;
use gesso_db::sessions::KNOWN;
use gesso_db::{browsers, DbError};
use std::net::IpAddr;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Caller(String);

impl Caller {
    pub(crate) fn address(ip: IpAddr) -> Self {
        Self(ip.to_string())
    }

    /// Somebody at `ip`, or a browser `user` signed in with before. Without a
    /// `user`, one that anybody did. Its key is random and only this browser
    /// has it, and an account learns of a browser only by a sign-in. So this
    /// gives nobody more guesses at the password of somebody else.
    pub(super) async fn of(
        state: &AppState,
        ip: IpAddr,
        headers: &HeaderMap,
        user: Option<&str>,
    ) -> Result<Self, DbError> {
        if let Some(key) = session::cookie(headers, BROWSER) {
            let hash = session::hash_token(key);
            if browsers::is_known(&state.pool, &hash, user).await? {
                return Ok(Self(format!("{KNOWN}{}", b64url(&hash))));
            }
        }
        Ok(Self::address(ip))
    }

    /// Whoever has a link that was made for one person. `hash` belongs to a
    /// token that was found to be good.
    pub(super) fn with_link(hash: &[u8]) -> Self {
        Self(format!("{KNOWN}{}", b64url(hash)))
    }

    /// Somebody who is signed in.
    pub(super) fn person(user: &str) -> Self {
        Self(format!("{KNOWN}person:{user}"))
    }

    /// A guest at a preview link. What strangers do at the same address counts
    /// for the ways to sign in and not for this, and the other way round.
    pub(super) fn guest(link: &str, ip: IpAddr) -> Self {
        Self(format!("link:{link}:{ip}"))
    }

    /// As [`Self::as_str`] had it.
    pub(super) fn stored(name: String) -> Self {
        Self(name)
    }

    pub(super) fn as_str(&self) -> &str {
        &self.0
    }

    pub(super) fn is_known(&self) -> bool {
        self.0.starts_with(KNOWN)
    }
}
