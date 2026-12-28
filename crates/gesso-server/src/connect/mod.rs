//! AI apps that work on the site for a person, over the Model Context Protocol.
//!
//! - `mcp`: the one route `/mcp`, in both generations of the protocol.
//! - `tools`: what a tool is, and which there are. A new tool goes there.
//! - `files`: where an app sends a file that comes with a change.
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
mod files;
mod get_site;
mod mcp;
pub(crate) mod notice;
mod oauth;
mod reach;
mod read;
mod routes;
#[cfg(test)]
mod tests;
pub(crate) mod tools;
pub(crate) mod words;
mod write;

use crate::http::AppState;
use crate::suggest::files::SEND_TO;
use axum::extract::{Request, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::Router;
use tools::Tool;

pub use bridge::{run_cli, McpArgs};
pub(crate) use clients::plain_name;
pub(crate) use notice::api_key_made;
pub(crate) use oauth::{is_token, no_store, read_form, Form, Refused, MAX_REQUEST};
pub(crate) use routes::check_key;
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

/// Where an app sends the browser of a person who wants to connect it.
pub(crate) const AUTHORIZE: &str = "/oauth/authorize";

/// Paths that apps call without a session of the editor. No route here reads a
/// cookie, so there is nothing another website could make a browser do.
pub(crate) fn without_cookies(path: &str) -> bool {
    matches!(path, "/mcp" | "/oauth/token" | "/oauth/revoke") || path.starts_with(SEND_TO)
}

/// Every path of this module outside the editor's API. Exactly these: anything
/// else below `/oauth/` belongs to the site.
pub(crate) fn is_path(path: &str) -> bool {
    could_be_page(path)
        || matches!(
            path,
            "/.well-known/oauth-protected-resource"
                | "/.well-known/oauth-protected-resource/mcp"
                | "/.well-known/oauth-authorization-server"
        )
}

/// Those of them that a page of the site can have as well. Visitors who read
/// one get the page.
pub(crate) fn could_be_page(path: &str) -> bool {
    path == AUTHORIZE || without_cookies(path)
}

/// Reading an address that apps only send to: the page of the site that has
/// it, if there is one. Older apps open a stream this way, and have to hear
/// that there is none.
async fn read(State(state): State<AppState>, req: Request) -> Response {
    let accept = req.headers().get(header::ACCEPT);
    let stream = accept
        .and_then(|accept| accept.to_str().ok())
        .is_some_and(|accept| accept.contains("text/event-stream"));
    if !stream {
        let page = crate::site::fallback(State(state), req).await;
        if page.status() != StatusCode::NOT_FOUND {
            return page;
        }
    }
    (StatusCode::METHOD_NOT_ALLOWED, [(header::ALLOW, "POST")]).into_response()
}

/// Outside the short timeout of the others: a file takes minutes on a slow
/// line.
pub(crate) fn upload_router() -> Router<AppState> {
    let route = put(files::receive).get(read);
    Router::new().route("/mcp/files/{token}", route)
}

/// What apps call. Merged beside the editor's own routes.
pub(crate) fn public_router() -> Router<AppState> {
    Router::new()
        .route("/mcp", post(mcp::call).get(read))
        .route("/oauth/authorize", get(oauth::authorize))
        .route("/oauth/token", post(oauth::token).get(read))
        .route("/oauth/revoke", post(oauth::revoke).get(read))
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
