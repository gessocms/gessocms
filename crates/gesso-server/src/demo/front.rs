//! The door of the demo, in front of the usual router.

use super::words::{self, Case};
use super::Demo;
use crate::auth;
use crate::http::{security_headers, ApiError, ClientIp};
use axum::body::HttpBody;
use axum::extract::{FromRequestParts, Request, State};
use axum::http::header::{self, HeaderMap, HeaderName, HeaderValue};
use axum::http::{Method, StatusCode, Uri};
use axum::middleware;
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::get;
use axum::Router;
use std::sync::Arc;
use tower::ServiceExt;

const ROBOTS: HeaderName = HeaderName::from_static("x-robots-tag");

pub(super) fn router(demo: Arc<Demo>) -> Router {
    Router::new()
        .route(words::PATH, get(welcome).post(enter))
        .route(words::STYLE_PATH, get(style))
        .layer(middleware::from_fn(security_headers))
        .fallback(site)
        .with_state(demo)
}

async fn style() -> Response {
    (
        [
            (header::CONTENT_TYPE, "text/css; charset=utf-8"),
            (header::CACHE_CONTROL, "public, max-age=3600"),
        ],
        words::STYLE,
    )
        .into_response()
}

fn page(status: StatusCode, case: &Case, ms_left: i64) -> Response {
    let headers = [
        (header::CACHE_CONTROL, "no-store"),
        // Under `no-referrer` browsers send the form without its origin.
        (header::REFERRER_POLICY, "same-origin"),
    ];
    (status, headers, Html(words::page(case, ms_left))).into_response()
}

async fn welcome(State(demo): State<Arc<Demo>>, uri: Uri, headers: HeaderMap) -> Response {
    let stage = demo.stage().await;
    let case = if auth::current_user(&stage.state, &headers).await.is_some() {
        Case::Inside
    } else if uri.query() == Some("again") {
        Case::Sent
    } else {
        Case::Welcome
    };
    page(StatusCode::OK, &case, stage.ms_left(gesso_db::now_ms()))
}

async fn enter(State(demo): State<Arc<Demo>>, request: Request) -> Response {
    let stage = demo.stage().await;
    let left = stage.ms_left(gesso_db::now_ms());
    let refuse = |status, why| page(status, &Case::Refused(why), left);
    let (mut parts, _) = request.into_parts();
    if !crate::http::origin_allowed(&parts.headers) {
        return refuse(StatusCode::FORBIDDEN, words::FAILED);
    }
    let editor = Redirect::to("/editor/");
    if auth::current_user(&stage.state, &parts.headers)
        .await
        .is_some()
    {
        return editor.into_response();
    }
    let Ok(ClientIp(ip)) = ClientIp::from_request_parts(&mut parts, &stage.state).await;
    match stage.admit(ip) {
        Ok(()) => {}
        Err(super::stage::Full::Demo) => {
            return refuse(StatusCode::SERVICE_UNAVAILABLE, words::FULL)
        }
        Err(super::stage::Full::Address) => {
            return refuse(StatusCode::TOO_MANY_REQUESTS, words::TOO_MANY)
        }
    }
    match demo.enter(&stage).await {
        Ok(cookie) => ([(header::SET_COOKIE, cookie)], editor).into_response(),
        Err(e) => {
            tracing::error!("could not let a visitor in: {e}");
            refuse(StatusCode::SERVICE_UNAVAILABLE, words::FAILED)
        }
    }
}

/// Requests that show something visitors made as a page of its own. Only
/// people who came through the door get those.
fn shows_a_page(method: &Method, path: &str, headers: &HeaderMap) -> bool {
    let inside = |folder: &str| {
        path.strip_prefix(folder)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    };
    if inside("/editor") {
        return method.is_safe() && matches!(path, "/editor" | "/editor/");
    }
    if inside("/api") || path == "/graphql" || path == "/metrics" {
        return false;
    }
    if inside("/media") {
        // The canvas has an origin of its own, so its pictures come without a
        // cookie. Opened by itself, a file is a page.
        return headers
            .get("sec-fetch-dest")
            .is_none_or(|to| matches!(to.as_bytes(), b"document" | b"iframe" | b"empty"));
    }
    true
}

async fn site(State(demo): State<Arc<Demo>>, request: Request) -> Response {
    if request.uri().path() == "/healthz" {
        return "ok".into_response();
    }
    let stage = demo.stage().await;
    let guarded = shows_a_page(request.method(), request.uri().path(), request.headers());
    if guarded
        && auth::current_user(&stage.state, request.headers())
            .await
            .is_none()
    {
        let to = match request.uri().path() {
            "/" => words::PATH.to_owned(),
            _ => format!("{}?again", words::PATH),
        };
        return ([(header::CACHE_CONTROL, "no-store")], Redirect::to(&to)).into_response();
    }
    if let Err(refused) = weigh(&request, |bytes| stage.take(bytes)) {
        return refused.into_response();
    }
    let Ok(mut response) = stage.router.clone().oneshot(request).await;
    // What visitors make does not belong in a search engine.
    response
        .headers_mut()
        .insert(ROBOTS, HeaderValue::from_static("noindex, nofollow"));
    response
}

/// Count what a request brings. Browsers always say how much that is.
fn weigh(request: &Request, take: impl FnOnce(u64) -> bool) -> Result<(), ApiError> {
    let Some(bytes) = request.body().size_hint().exact() else {
        return Err(ApiError::bad_request(words::NO_LENGTH));
    };
    match bytes == 0 || take(bytes) {
        true => Ok(()),
        false => Err(ApiError::insufficient_storage(words::NO_ROOM)),
    }
}
