//! AI apps that work on the site for a person, over the Model Context Protocol.
//!
//! - `mcp`: the one route `/mcp`, in both generations of the protocol.
//! - `tools`: what a tool is, and which there are. A new tool goes there.
//! - `oauth`: how an app gets a connection through the browser.
//! - `clients`: the documents in which apps describe themselves.
//! - `routes`: what the editor asks: the consent page, the list, keys, limits.
//! - `reach`: whether the address of the site answers from outside.
//! - `notice`: telling a person that an app was connected.
//! - `bridge`: `gesso mcp`, for desktop apps that start a program.
//! - `words`: every sentence people and apps read.
//!
//! Nothing here runs on its own. Without a connected app the only cost is the
//! routes.

mod bridge;
mod clients;
mod get_site;
mod mcp;
pub(crate) mod notice;
mod oauth;
mod reach;
mod routes;
#[cfg(test)]
mod tests;
pub(crate) mod tools;
mod words;

use crate::http::AppState;
use axum::routing::{get, post};
use axum::Router;
use tools::Tool;

pub use bridge::{run_cli, McpArgs};
pub(crate) use routes::router;

/// What the routes share between requests.
pub(crate) struct Connect {
    tools: &'static [&'static Tool],
    clients: clients::Clients,
}

impl Connect {
    pub(crate) fn new() -> Self {
        Self::with(tools::TOOLS)
    }

    pub(crate) fn with(tools: &'static [&'static Tool]) -> Self {
        Self {
            tools,
            clients: clients::Clients::default(),
        }
    }
}

/// Paths that apps call without a session of the editor. No route here reads a
/// cookie, so there is nothing another website could make a browser do.
pub(crate) fn without_cookies(path: &str) -> bool {
    matches!(path, "/mcp" | "/oauth/token" | "/oauth/revoke")
}

/// Every path of this module outside the editor's API.
pub(crate) fn is_path(path: &str) -> bool {
    path == "/mcp" || path.starts_with("/oauth/") || path.starts_with("/.well-known/oauth-")
}

/// What apps call. Merged beside the editor's own routes.
pub(crate) fn public_router() -> Router<AppState> {
    Router::new()
        .route("/mcp", post(mcp::call))
        .route("/oauth/authorize", get(oauth::authorize))
        .route("/oauth/token", post(oauth::token))
        .route("/oauth/revoke", post(oauth::revoke))
        .route(
            "/.well-known/oauth-protected-resource",
            get(oauth::resource),
        )
        .route(
            "/.well-known/oauth-protected-resource/mcp",
            get(oauth::resource),
        )
        .route(
            "/.well-known/oauth-authorization-server",
            get(oauth::server),
        )
}
