//! The door of the demo, in front of the usual router.

use super::guests::{self, Full, Pass};
use super::rules::{self, Refused};
use super::stage::{Shut, Stage};
use super::words::{self, Case};
use super::Demo;
use crate::auth;
use crate::http::{security_headers, ApiError, ClientIp, Source};
use axum::body::{Body, HttpBody};
use axum::extract::{FromRequestParts, Request, State};
use axum::http::header::{self, HeaderMap, HeaderName, HeaderValue};
use axum::http::{Method, StatusCode, Uri};
use axum::middleware;
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::get;
use axum::Router;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio_stream::StreamExt;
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

/// There is no site at the moment.
fn away() -> Response {
    let mut page = page(StatusCode::SERVICE_UNAVAILABLE, &Case::Away, 0);
    page.headers_mut()
        .insert(header::RETRY_AFTER, HeaderValue::from_static("60"));
    page
}

async fn welcome(State(demo): State<Arc<Demo>>, uri: Uri, headers: HeaderMap) -> Response {
    let Some(stage) = demo.stage().await else {
        return away();
    };
    let case = if came_in(&stage, &headers).await {
        Case::Inside
    } else if uri.query() == Some("again") {
        Case::Sent
    } else {
        Case::Welcome
    };
    page(StatusCode::OK, &case, stage.ms_left(gesso_db::now_ms()))
}

async fn enter(State(demo): State<Arc<Demo>>, request: Request) -> Response {
    let Some(stage) = demo.stage().await else {
        return away();
    };
    let left = stage.ms_left(gesso_db::now_ms());
    let refuse = |status, why| page(status, &Case::Refused(why), left);
    let (mut parts, _) = request.into_parts();
    if !crate::http::origin_allowed(&parts.headers) {
        return refuse(StatusCode::FORBIDDEN, words::FAILED);
    }
    let Ok(ClientIp(ip)) = ClientIp::from_request_parts(&mut parts, &stage.state).await;
    if !demo.door.allow(guests::wide(ip), Source::Here) {
        return refuse(StatusCode::TOO_MANY_REQUESTS, words::TOO_FAST);
    }
    let editor = Redirect::to("/editor/");
    if came_in(&stage, &parts.headers).await {
        return editor.into_response();
    }
    match demo.enter(&stage, ip).await {
        Ok(cookie) => ([(header::SET_COOKIE, cookie)], editor).into_response(),
        Err(Shut::Full(Full::Demo)) => refuse(StatusCode::SERVICE_UNAVAILABLE, words::FULL),
        Err(Shut::Full(Full::Address)) => refuse(StatusCode::TOO_MANY_REQUESTS, words::TOO_MANY),
        Err(Shut::Failed(e)) => {
            tracing::error!("could not let a visitor in: {e}");
            refuse(StatusCode::SERVICE_UNAVAILABLE, words::FAILED)
        }
    }
}

/// Whether this browser came through the door and still has its account.
async fn came_in(stage: &Stage, headers: &HeaderMap) -> bool {
    auth::demo_pass(headers).is_some_and(|pass| stage.guests.seen(&pass, gesso_db::now_ms()))
        && auth::current_user(&stage.state, headers).await.is_some()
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
    let path = request.uri().path();
    if path == "/healthz" {
        return "ok".into_response();
    }
    let api = path.starts_with("/api/");
    let Some(stage) = demo.stage().await else {
        return match api {
            true => ApiError::unavailable(words::AWAY).into_response(),
            false => away(),
        };
    };
    let changes = !request.method().is_safe() && !rules::takes_no_room(path);
    let guest = auth::demo_pass(request.headers())
        .filter(|pass| stage.guests.seen(pass, gesso_db::now_ms()));
    let known = shows_a_page(request.method(), path, request.headers());
    if known && !came_in(&stage, request.headers()).await {
        let to = match path {
            "/" => words::PATH.to_owned(),
            _ => format!("{}?again", words::PATH),
        };
        return ([(header::CACHE_CONTROL, "no-store")], Redirect::to(&to)).into_response();
    }
    let path = path.to_owned();
    let host = request.headers().get(header::HOST).cloned();
    let mut response = match guest {
        Some(pass) if changes => change(&demo, &stage, pass, request).await,
        // An account that somebody signed in to around the door.
        None if changes
            && auth::current_user(&stage.state, request.headers())
                .await
                .is_some() =>
        {
            ApiError::demo_over(words::OVER).into_response()
        }
        // Nothing that strangers send is stored, so it is not counted either.
        _ => {
            let Ok(response) = stage.router.clone().oneshot(request).await;
            response
        }
    };
    // Nobody can sign in again here.
    if api && response.status() == StatusCode::UNAUTHORIZED {
        response = ApiError::demo_over(words::OVER).into_response();
    }
    if let Some(Refused(why)) = response.extensions().get::<Refused>().copied() {
        let made = page(
            response.status(),
            &Case::Off(why),
            stage.ms_left(gesso_db::now_ms()),
        );
        let (parts, body) = made.into_parts();
        response.headers_mut().extend(parts.headers);
        *response.body_mut() = body;
        response.headers_mut().remove(header::CONTENT_LENGTH);
    }
    let host = host.as_ref().and_then(|host| host.to_str().ok());
    keep_inside(&path, host.unwrap_or_default(), response.headers_mut());
    response
}

/// Bodies above this size come from uploads. They can take minutes, and what
/// they bring goes into files.
const UPLOAD: u64 = 2 * 1024 * 1024;

/// Let a guest change something, and count what that takes.
async fn change(demo: &Demo, stage: &Arc<Stage>, pass: Pass, request: Request) -> Response {
    let refuse = |of: Full| {
        ApiError::insufficient_storage(match of {
            Full::Demo => words::NO_ROOM,
            Full::Address => words::NO_SHARE,
        })
        .into_response()
    };
    // Making room is always allowed.
    let removes = request.method() == Method::DELETE;
    let size = request.body().size_hint();
    let short = size.upper().is_some_and(|most| most <= UPLOAD);
    // Many at once would all begin before the first of them is counted.
    let turn = match stage.guests.turns(&pass) {
        Some(turns) if short => turns.acquire_owned().await.ok(),
        _ => None,
    };
    let (full, before) = stage.is_full().await;
    let left = stage.left(&pass);
    if full {
        demo.hurry(stage);
    }
    if full && !removes {
        return refuse(Full::Demo);
    }
    if size.lower() > left.bytes || (left.bytes == 0 && !removes) {
        return refuse(left.of);
    }
    let over = Arc::new(AtomicBool::new(false));
    let request = request.map(|body| counted(body, stage.clone(), pass, over.clone()));
    // In a task of its own: somebody who hangs up is counted as well.
    let work = tokio::spawn({
        let stage = stage.clone();
        async move {
            let Ok(response) = stage.router.clone().oneshot(request).await;
            if short {
                stage.settle(&pass, before).await;
            }
            drop(turn);
            response
        }
    });
    let Ok(response) = work.await else {
        return ApiError::internal().into_response();
    };
    if stage.state.rebuild.too_large() {
        demo.hurry(stage);
    }
    if over.load(Ordering::Relaxed) {
        return refuse(stage.left(&pass).of);
    }
    if response.status() == StatusCode::INSUFFICIENT_STORAGE {
        demo.hurry(stage);
        return refuse(Full::Demo);
    }
    response
}

/// The policy without other hosts. Otherwise one visitor could make the browsers
/// of all others contact an address of their choice, and see who is there and
/// when. Embedded videos and maps stay: they come from a few known services.
fn closed_policy(policy: &str, host: &str) -> String {
    let own = |source: &&str| {
        source.starts_with('\'')
            || matches!(*source, "data:" | "blob:")
            || source
                .strip_prefix("https://")
                .unwrap_or(source)
                .strip_prefix(host)
                .is_some_and(|rest| !host.is_empty() && (rest.is_empty() || rest.starts_with('/')))
    };
    let directives = policy.split(';').map(str::trim).filter(|d| !d.is_empty());
    let closed = directives.map(|directive| {
        let (name, sources) = directive.split_once(' ').unwrap_or((directive, ""));
        if name == "frame-src" || !(name.ends_with("-src") || name == "form-action") {
            return directive.to_owned();
        }
        let kept: Vec<&str> = sources.split_whitespace().filter(own).collect();
        match kept.is_empty() {
            true => format!("{name} 'none'"),
            false => format!("{name} {}", kept.join(" ")),
        }
    });
    closed.collect::<Vec<_>>().join("; ")
}

/// Count the bytes of a body when they arrive, not when they are announced.
/// `over` is set when they are more than the guest has left.
fn counted(body: Body, stage: Arc<Stage>, pass: Pass, over: Arc<AtomicBool>) -> Body {
    if body.size_hint().exact() == Some(0) {
        return body;
    }
    Body::from_stream(body.into_data_stream().map(move |data| {
        let data = data?;
        let bytes = data.len() as u64;
        if bytes > stage.left(&pass).bytes {
            over.store(true, Ordering::Relaxed);
            return Err(axum::Error::new(words::NO_SHARE));
        }
        stage.guests.spend(&pass, bytes);
        Ok(data)
    }))
}

/// What visitors make is shown to people who came through the door, for as
/// long as the site lasts, and loads nothing from other sites.
fn keep_inside(path: &str, host: &str, headers: &mut HeaderMap) {
    headers.insert(ROBOTS, HeaderValue::from_static("noindex, nofollow"));
    if let Some(policy) = headers.get_mut(header::CONTENT_SECURITY_POLICY) {
        let closed = closed_policy(policy.to_str().unwrap_or_default(), host);
        *policy = HeaderValue::from_str(&closed)
            .unwrap_or(HeaderValue::from_static("default-src 'none'"));
    }
    // Part of the program, and the same for everybody.
    if path.starts_with("/editor/") && path != "/editor/" {
        return;
    }
    let never = headers
        .get(header::CACHE_CONTROL)
        .is_some_and(|value| value.as_bytes().windows(8).any(|w| w == b"no-store"));
    if !never {
        // Caches of others would keep files after the reset, and hand them to
        // people who never saw the start page.
        headers.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static(match path.starts_with("/media/") {
                true => "private, max-age=300",
                false => "private, no-cache",
            }),
        );
    }
    headers.append(
        header::VARY,
        HeaderValue::from_static("Cookie, Sec-Fetch-Dest"),
    );
}

#[cfg(test)]
mod tests {
    use super::closed_policy;
    use crate::http::canvas_policy;

    #[test]
    fn no_policy_names_another_host() {
        let host = "demo.example.com";
        let published = "default-src 'self'; script-src https://www.googletagmanager.com demo.example.com/metrics/s https://demo.example.com.evil.test; style-src 'unsafe-inline' https://fonts.example; img-src 'self' data: https:; connect-src http: wss:; frame-src https://player.vimeo.com; form-action 'self' https://forms.example; frame-ancestors 'none'";
        assert_eq!(
            closed_policy(published, host),
            "default-src 'self'; script-src demo.example.com/metrics/s; style-src 'unsafe-inline'; img-src 'self' data:; connect-src 'none'; frame-src https://player.vimeo.com; form-action 'self'; frame-ancestors 'none'"
        );
        let canvas = closed_policy(canvas_policy(false).to_str().unwrap(), host);
        assert!(!canvas.contains("http"), "{canvas}");
        assert!(canvas.contains("img-src 'self' data:; "), "{canvas}");
        assert!(canvas.ends_with("sandbox allow-scripts"), "{canvas}");
    }
}
