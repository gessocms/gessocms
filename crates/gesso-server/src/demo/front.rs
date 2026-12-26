//! The door of the demo, in front of the copies.

use super::guests::{self, Full, Pass};
use super::rules::{self, Refused};
use super::stage::Stage;
use super::words::{self, Case, Language};
use super::{Demo, Shut};
use crate::auth;
use crate::editor_assets;
use crate::http::{security_headers, ApiError, Source};
use axum::body::{Body, Bytes, HttpBody};
use axum::extract::{Request, State};
use axum::http::header::{self, HeaderMap, HeaderName, HeaderValue};
use axum::http::{Method, StatusCode};
use axum::middleware;
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::get;
use axum::Router;
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio_stream::StreamExt;
use tower::ServiceExt;

const ROBOTS: HeaderName = HeaderName::from_static("x-robots-tag");
/// The first page may be found. The rest is made by visitors.
const ROBOTS_TXT: &str = "User-agent: *\nAllow: /demo$\nDisallow: /\n";

#[derive(Clone)]
struct Front {
    demo: Arc<Demo>,
    /// The files of the editor, which are the same for everybody.
    editor: Router,
}

pub(super) fn router(demo: Arc<Demo>) -> Router {
    let editor = editor_assets::router().layer(middleware::from_fn(security_headers));
    Router::new()
        .route(words::PATH, get(welcome).post(enter))
        .route(words::STYLE_PATH, get(style))
        .route(words::SCRIPT_PATH, get(script))
        .layer(middleware::from_fn(security_headers))
        .fallback(site)
        .with_state(Front { demo, editor })
}

fn part_of_the_page(kind: &'static str, text: &'static str) -> Response {
    let headers = [
        (header::CONTENT_TYPE, kind),
        (header::CACHE_CONTROL, "public, max-age=3600"),
    ];
    (headers, text).into_response()
}

async fn style() -> Response {
    part_of_the_page("text/css; charset=utf-8", words::STYLE)
}

async fn script() -> Response {
    part_of_the_page("text/javascript; charset=utf-8", words::SCRIPT)
}

fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let all = headers.get_all(header::COOKIE).iter();
    let mut parts = all
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'));
    parts.find_map(|part| part.trim().strip_prefix(name)?.strip_prefix('='))
}

fn language(headers: &HeaderMap) -> Language {
    let accepts = headers.get(header::ACCEPT_LANGUAGE);
    let accepts = accepts.and_then(|value| value.to_str().ok());
    Language::of(
        cookie(headers, "gesso_language"),
        accepts.unwrap_or_default(),
    )
}

fn page(status: StatusCode, case: &Case, language: Language) -> Response {
    let headers = [
        (header::CACHE_CONTROL, "no-store"),
        // Under `no-referrer` browsers send the form without its origin.
        (header::REFERRER_POLICY, "same-origin"),
        (header::VARY, "Accept-Language, Cookie"),
    ];
    let html = Html(words::page(case, language));
    let mut page = (status, headers, html).into_response();
    if status == StatusCode::SERVICE_UNAVAILABLE || status == StatusCode::TOO_MANY_REQUESTS {
        page.headers_mut()
            .insert(header::RETRY_AFTER, HeaderValue::from_static("60"));
    }
    page
}

/// Whether somebody comes from this address too often.
fn too_fast(demo: &Demo, ip: IpAddr) -> bool {
    !demo.all.allow(guests::wide(ip), Source::Here)
}

fn slow_down(language: Language) -> Response {
    let why = Case::Refused(words::TOO_FAST);
    page(StatusCode::TOO_MANY_REQUESTS, &why, language)
}

/// The page that a visitor sees first.
fn first_page(demo: &Demo) -> Redirect {
    Redirect::to(&format!("/editor/?page={}", demo.mold.page))
}

async fn welcome(State(front): State<Front>, request: Request) -> Response {
    let demo = &front.demo;
    let ip = demo.address(&request);
    let language = language(request.headers());
    if too_fast(demo, ip) {
        return slow_down(language);
    }
    let query = request.uri().query();
    let inside = demo.copy_for(request.headers(), ip, false).is_some();
    let case = match query {
        Some("about") => Case::About(inside),
        // Somebody clicks on the link to the demo again.
        _ if inside => {
            let to = Redirect::to("/editor/");
            return ([(header::CACHE_CONTROL, "no-store")], to).into_response();
        }
        Some("again") => Case::Again,
        _ => Case::Welcome,
    };
    page(StatusCode::OK, &case, language)
}

async fn enter(State(front): State<Front>, request: Request) -> Response {
    let demo = &front.demo;
    let ip = demo.address(&request);
    let language = language(request.headers());
    let refuse = |status, why| page(status, &Case::Refused(why), language);
    if !crate::http::origin_allowed(request.headers()) {
        return refuse(StatusCode::FORBIDDEN, words::FAILED);
    }
    if !demo.door.allow(guests::wide(ip), Source::Here) || too_fast(demo, ip) {
        return slow_down(language);
    }
    if demo.copy_for(request.headers(), ip, true).is_some() {
        return first_page(demo).into_response();
    }
    match demo.enter(ip).await {
        Ok(cookie) => ([(header::SET_COOKIE, cookie)], first_page(demo)).into_response(),
        Err(Shut::Full(full)) => {
            let (status, why) = match full {
                Full::Demo => (StatusCode::SERVICE_UNAVAILABLE, words::FULL),
                Full::Address => (StatusCode::TOO_MANY_REQUESTS, words::TOO_MANY),
            };
            let next = demo.guests.next_place().unwrap_or_default();
            let wait = (next - gesso_db::now_ms()).max(0);
            page(status, &Case::Full(why, wait), language)
        }
        Err(Shut::Failed) => refuse(StatusCode::SERVICE_UNAVAILABLE, words::FAILED),
    }
}

/// A visitor and their copy.
#[derive(Clone)]
struct Here {
    pass: Pass,
    copy: Arc<Stage>,
    until: i64,
}

impl Demo {
    fn address(&self, request: &Request) -> IpAddr {
        crate::http::ip_behind(self.config.trusted_proxy.as_ref(), request)
    }

    fn copy_for(&self, headers: &HeaderMap, ip: IpAddr, active: bool) -> Option<Here> {
        let pass = auth::demo_pass(headers)?;
        let found = self.guests.find(&pass, ip, gesso_db::now_ms(), active);
        found.map(|(copy, until)| Here { pass, copy, until })
    }
}

/// Requests that show something visitors made as a page of its own, which is
/// where somebody without a copy is sent to the door.
fn shows_a_page(method: &Method, path: &str) -> bool {
    let inside = |folder: &str| {
        path.strip_prefix(folder)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    };
    method.is_safe() && !inside("/api") && !inside("/media") && path != "/graphql"
}

/// A picture on the canvas. That has an origin of its own, so its pictures come
/// without a cookie. They are shown where the visitor is, and nowhere else:
/// nobody can use the demo to store pictures for another site. Opened by itself
/// a file is a page, and those need the cookie.
fn on_the_canvas(request: &Request) -> Option<&str> {
    let name = request.uri().path().strip_prefix("/media/")?;
    let to = request.headers().get("sec-fetch-dest");
    let page = to.is_none_or(|to| matches!(to.as_bytes(), b"document" | b"iframe" | b"empty"));
    (request.method().is_safe() && !page).then_some(name)
}

async fn site(State(front): State<Front>, request: Request) -> Response {
    let demo = &front.demo;
    let path = request.uri().path().to_owned();
    match path.as_str() {
        "/healthz" => return "ok".into_response(),
        "/robots.txt" => return part_of_the_page("text/plain; charset=utf-8", ROBOTS_TXT),
        _ => {}
    }
    let ip = demo.address(&request);
    let api = path.starts_with("/api/") || path == "/graphql";
    let language = language(request.headers());
    if too_fast(demo, ip) {
        return match api {
            true => ApiError::too_many(words::TOO_FAST).into_response(),
            false => slow_down(language),
        };
    }
    let host = request.headers().get(header::HOST).cloned();
    let host = host.as_ref().and_then(|host| host.to_str().ok());
    let host = host.unwrap_or_default();
    let start = matches!(path.as_str(), "/editor" | "/editor/");
    if path.starts_with("/editor/") && !start {
        let Ok(mut file) = front.editor.oneshot(request).await;
        keep_inside(&path, host, file.headers_mut());
        return file;
    }
    // The editor asks now and then who else is there, also when nobody looks.
    let active = !path.ends_with("/presence");
    let Some(here) = demo.copy_for(request.headers(), ip, active) else {
        if let Some(name) = on_the_canvas(&request) {
            let copy = demo
                .guests
                .beside(ip)
                .into_iter()
                .find(|copy| copy.has(name));
            if let Some(copy) = copy {
                let mut file = answer(demo, &copy, request).await;
                keep_inside(&path, host, file.headers_mut());
                return file;
            }
            return ApiError::not_found().into_response();
        }
        if api || !shows_a_page(request.method(), &path) {
            return ApiError::demo_over(words::OVER).into_response();
        }
        let to = match path.as_str() {
            "/" => words::PATH.to_owned(),
            _ => format!("{}?again", words::PATH),
        };
        return ([(header::CACHE_CONTROL, "no-store")], Redirect::to(&to)).into_response();
    };
    let leaves = path == "/api/auth/logout";
    let mut response = if start && request.method().is_safe() {
        editor(front.editor, &demo.mold.page, &here, request).await
    } else {
        inside(demo, &here, request).await
    };
    if leaves && response.status().is_success() {
        let (demo, pass) = (demo.clone(), here.pass);
        tokio::spawn(async move { demo.leave(&pass).await });
    }
    // Nobody can sign in again here.
    if api && response.status() == StatusCode::UNAUTHORIZED {
        response = ApiError::demo_over(words::OVER).into_response();
    }
    if let Some(Refused(why)) = response.extensions().get::<Refused>().copied() {
        let (parts, body) = page(response.status(), &Case::Off(why), language).into_parts();
        response.headers_mut().extend(parts.headers);
        *response.body_mut() = body;
        response.headers_mut().remove(header::CONTENT_LENGTH);
    }
    keep_inside(&path, host, response.headers_mut());
    response
}

/// The editor, with a bar that says when the copy ends. The script of the bar
/// is loaded nowhere else, so the editor of everybody else does not know it.
async fn editor(editor: Router, page: &str, here: &Here, mut request: Request) -> Response {
    // Plain, and never "as you have it": the time is another one each time.
    for name in [
        header::ACCEPT_ENCODING,
        header::IF_NONE_MATCH,
        header::RANGE,
    ] {
        request.headers_mut().remove(name);
    }
    let Ok(mut response) = editor.oneshot(request).await;
    if response.status() != StatusCode::OK {
        return response;
    }
    let Ok(html) = axum::body::to_bytes(std::mem::take(response.body_mut()), 1 << 20).await else {
        return ApiError::internal().into_response();
    };
    let left = (here.until - gesso_db::now_ms()).max(0);
    let html = with_bar(&String::from_utf8_lossy(&html), left, page);
    let headers = response.headers_mut();
    headers.remove(header::CONTENT_LENGTH);
    headers.remove(header::ETAG);
    *response.body_mut() = Body::from(html);
    response
}

/// Put the script of the bar beside the one of the editor, in the same language.
/// It is told how many milliseconds are left, and which page has the prices.
fn with_bar(html: &str, left: i64, page: &str) -> String {
    const ENTRY: &str = "assets/index-";
    let folder = html
        .find(ENTRY)
        .and_then(|at| html[..at].rfind('"').map(|start| &html[start + 1..at]));
    let Some(folder) = folder else {
        return html.to_owned();
    };
    let bar = format!(
        "<meta name=\"gesso-demo\" content=\"{left}\" data-page=\"{page}\">\n    <script type=\"module\" src=\"{folder}assets/demo.js\"></script>\n  </head>"
    );
    html.replacen("</head>", &bar, 1)
}

/// Bodies above this size are in memory only a few at a time.
const SHORT: u64 = 64 * 1024;
/// The largest text. Pages and entries are far below that.
const LARGEST: u64 = 2 * 1024 * 1024;
/// How long somebody has to send a text.
const SENDING: Duration = Duration::from_secs(20);

/// An answer of a copy. All copies share the turns for that, so that many of
/// them at the same moment take time and not memory.
async fn answer(demo: &Demo, copy: &Stage, request: Request) -> Response {
    let _turn = demo.work.acquire().await;
    let Ok(response) = copy.router.clone().oneshot(request).await;
    response
}

/// A request of a visitor to their own copy.
async fn inside(demo: &Arc<Demo>, here: &Here, request: Request) -> Response {
    let changes = !request.method().is_safe() && !rules::takes_no_room(request.uri().path());
    if request.uri().path().starts_with("/api/editor/media") && changes {
        return upload(demo, here, request).await;
    }
    let size = request.body().size_hint();
    if size.lower() > LARGEST {
        return ApiError::payload_too_large().into_response();
    }
    let large = size.upper().is_none_or(|most| most > SHORT);
    // Taken before the text is read, and kept until it was worked on.
    let _large = match large {
        true => match tokio::time::timeout(SENDING, demo.large.acquire()).await {
            Ok(turn) => turn.ok(),
            Err(_) => return ApiError::unavailable(words::TOO_FAST).into_response(),
        },
        false => None,
    };
    let (parts, body) = request.into_parts();
    let read = axum::body::to_bytes(body, LARGEST as usize);
    let body = match tokio::time::timeout(SENDING, read).await {
        Ok(Ok(body)) => body,
        Ok(Err(_)) => return ApiError::payload_too_large().into_response(),
        Err(_) => return StatusCode::REQUEST_TIMEOUT.into_response(),
    };
    let request = |body: Bytes| Request::from_parts(parts, Body::from(body));
    if !changes {
        return answer(demo, &here.copy, request(body)).await;
    }
    let bytes = body.len() as u64;
    change(demo, here, bytes, request(body)).await
}

/// Let a guest change something, and count what that takes.
async fn change(demo: &Arc<Demo>, here: &Here, bytes: u64, request: Request) -> Response {
    // Making room is always allowed.
    let removes = request.method() == Method::DELETE;
    // Many at once would all begin before the first of them is counted.
    let turn = match demo.guests.turns(&here.pass, false) {
        Some(turns) => turns.acquire_owned().await.ok(),
        None => None,
    };
    let (full, before) = here.copy.is_full(demo.guests.used(&here.pass)).await;
    if !removes {
        if full || demo.on_disk() >= demo.limits.disk {
            return ApiError::insufficient_storage(words::NO_ROOM).into_response();
        }
        let left = demo.guests.left(&here.pass);
        if left == 0 || bytes > left {
            return ApiError::insufficient_storage(words::NO_SHARE).into_response();
        }
    }
    demo.guests.spend(&here.pass, bytes);
    // In a task of its own: somebody who hangs up is counted as well.
    let (demo, here) = (demo.clone(), here.clone());
    let work = tokio::spawn(async move {
        let response = answer(&demo, &here.copy, request).await;
        let grown = here.copy.grown(before).await;
        demo.guests.spend(&here.pass, grown);
        drop(turn);
        response
    });
    let Ok(response) = work.await else {
        return ApiError::internal().into_response();
    };
    match response.status() {
        StatusCode::INSUFFICIENT_STORAGE => {
            ApiError::insufficient_storage(words::NO_ROOM).into_response()
        }
        _ => response,
    }
}

/// Take a picture. It goes into a file while it arrives, which can take
/// minutes, so it holds up nobody else.
async fn upload(demo: &Arc<Demo>, here: &Here, request: Request) -> Response {
    let removes = request.method() == Method::DELETE;
    let _turn = match demo.guests.turns(&here.pass, true) {
        Some(turns) => turns.acquire_owned().await.ok(),
        None => None,
    };
    let (full, _) = here.copy.is_full(demo.guests.used(&here.pass)).await;
    if !removes {
        if full || demo.on_disk() >= demo.limits.disk {
            return ApiError::insufficient_storage(words::NO_ROOM).into_response();
        }
        let left = demo.guests.left(&here.pass);
        if left == 0 || request.body().size_hint().lower() > left {
            return ApiError::insufficient_storage(words::NO_SHARE).into_response();
        }
    }
    let over = Arc::new(AtomicBool::new(false));
    let request = request.map(|body| counted(body, demo.clone(), here.pass, over.clone()));
    let Ok(response) = here.copy.router.clone().oneshot(request).await;
    if over.load(Ordering::Relaxed) {
        return ApiError::insufficient_storage(words::NO_SHARE).into_response();
    }
    response
}

/// Count the bytes of a body when they arrive, not when they are announced.
/// `over` is set when they are more than the guest has left.
fn counted(body: Body, demo: Arc<Demo>, pass: Pass, over: Arc<AtomicBool>) -> Body {
    if body.size_hint().exact() == Some(0) {
        return body;
    }
    Body::from_stream(body.into_data_stream().map(move |data| {
        let data = data?;
        let bytes = data.len() as u64;
        if bytes > demo.guests.left(&pass) {
            over.store(true, Ordering::Relaxed);
            return Err(axum::Error::new(words::NO_SHARE));
        }
        demo.guests.spend(&pass, bytes);
        Ok(data)
    }))
}

/// The policy without other hosts: what somebody makes here cannot send anything
/// to an address of their choice, also when they get another person to open
/// their copy. Embedded videos and maps stay: they come from a few known
/// services.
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

/// What a visitor makes stays with them: no search engine lists it, no cache on
/// the way keeps it, and it loads nothing from other sites.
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
    use super::{closed_policy, with_bar};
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

    #[test]
    fn the_bar_comes_in_the_language_of_the_editor() {
        let page = |src: &str| {
            format!("<html><head>\n    <script type=\"module\" crossorigin src=\"{src}\"></script>\n  </head><body></body></html>")
        };
        let english = with_bar(&page("/editor/assets/index-C5.js"), 90, "p1");
        assert!(
            english.contains("src=\"/editor/assets/demo.js\""),
            "{english}"
        );
        assert!(english.contains("name=\"gesso-demo\" content=\"90\" data-page=\"p1\""));
        let other = with_bar(&page("/editor/pt-BR/assets/index-C5.js"), 90, "p1");
        assert!(
            other.contains("src=\"/editor/pt-BR/assets/demo.js\""),
            "{other}"
        );
        // The page that stands in for the editor when nobody built it.
        assert_eq!(with_bar("<head></head>", 90, ""), "<head></head>");
    }
}
