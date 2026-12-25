//! Who may create the first owner.
//!
//! A fresh install belongs to whoever reaches it first, so setup asks for a
//! token that only the person at the terminal can read. The one exception is
//! a browser on the same computer talking to a Gesso that only this computer
//! can reach.

use super::session;
use crate::config::{Config, Secret};
use crate::http::AppState;
use axum::extract::{ConnectInfo, FromRequestParts};
use axum::http::request::Parts;
use axum::http::HeaderMap;
use std::convert::Infallible;
use std::net::SocketAddr;

pub(crate) struct SetupGate {
    token_hash: [u8; 32],
    /// The one somebody got who deleted everything.
    handed: Option<[u8; 32]>,
    /// The token of this run, for the terminal. `None` when the operator
    /// chose it with `GESSO_SETUP_TOKEN`.
    generated: Option<Secret>,
    /// Requests from this computer need no token.
    open_locally: bool,
}

impl SetupGate {
    pub(super) fn new(config: &Config) -> Self {
        let handed = config.handed.setup_token.as_ref();
        let handed = handed.and_then(Secret::expose).map(session::hash_token);
        if let Some(raw) = config.setup_token.as_ref().and_then(Secret::expose) {
            return Self {
                token_hash: session::hash_token(raw),
                handed,
                generated: None,
                open_locally: false,
            };
        }
        let token = session::new_token().expect("setup token");
        Self {
            token_hash: session::hash_token(&token),
            handed,
            generated: Some(Secret::new(&token)),
            open_locally: config.addr.ip().is_loopback() && origin_is_localhost(&config.origin),
        }
    }

    pub(super) fn needs_token(&self, from: Requester) -> bool {
        !(self.open_locally && from.on_this_computer)
    }

    pub(super) fn accepts(&self, raw: &str) -> bool {
        let given = session::hash_token(raw);
        let handed = self.handed.is_some_and(|h| super::ct_eq(&given, &h));
        super::ct_eq(&given, &self.token_hash) | handed
    }

    /// The generated token, and whether a browser on this computer needs it.
    pub(crate) fn announce(&self) -> Option<(&str, bool)> {
        Some((self.generated.as_ref()?.expose()?, !self.open_locally))
    }
}

/// Where a request comes from, as far as setup is concerned.
#[derive(Debug, Clone, Copy)]
pub(super) struct Requester {
    on_this_computer: bool,
}

impl FromRequestParts<AppState> for Requester {
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &AppState) -> Result<Self, Infallible> {
        // Every network connection has an address. Requests without one are
        // made inside this process.
        let local_peer = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .is_none_or(|c| c.0.ip().to_canonical().is_loopback());
        Ok(Self {
            on_this_computer: local_peer && !forwarded(&parts.headers),
        })
    }
}

/// A proxy on this computer passes on requests from anywhere.
fn forwarded(headers: &HeaderMap) -> bool {
    [
        "forwarded",
        "x-forwarded-for",
        "x-forwarded-host",
        "x-forwarded-proto",
        "x-real-ip",
        "via",
        "cf-connecting-ip",
    ]
    .iter()
    .any(|name| headers.contains_key(*name))
}

fn origin_is_localhost(origin: &str) -> bool {
    crate::http::origin_host(origin).is_some_and(crate::http::is_loopback_host)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origin_is_localhost_accepts_loopback_hosts() {
        assert!(origin_is_localhost("http://localhost"));
        assert!(origin_is_localhost("http://localhost:4848"));
        assert!(origin_is_localhost("https://127.0.0.1"));
        assert!(origin_is_localhost("https://[::1]:443"));
        assert!(!origin_is_localhost("https://cms.example.com"));
        assert!(!origin_is_localhost("https://example.com:443"));
    }
}
