//! Sign-in, first landing, the editor bar, noindex, and playground caps.

use super::markup;
use super::{Playground, MAX_BODY, MAX_PAGES};
use crate::auth;
use crate::http::ApiError;
use axum::body::{to_bytes, Body, Bytes};
use axum::extract::Request;
use axum::http::header::{self, HeaderMap, HeaderName, HeaderValue};
use axum::http::{Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Redirect, Response};
use std::sync::Arc;

const LANDED: &str = "gesso_playground_landed";
const ROBOTS: HeaderName = HeaderName::from_static("x-robots-tag");
const ROBOTS_TXT: &str = "User-agent: *\nDisallow: /\n";

pub(super) async fn gate(
    axum::extract::State(pg): axum::extract::State<Arc<Playground>>,
    request: Request,
    next: Next,
) -> Response {
    let mut request = request;
    let path = request.uri().path().to_owned();
    if path == "/healthz" || path == "/healthz/details" {
        return next.run(request).await;
    }
    pg.touch();
    if pg.over() {
        return ApiError::forbidden("This playground has ended.").into_response();
    }

    if request.method() == Method::GET && path == "/robots.txt" {
        return (
            [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
            ROBOTS_TXT,
        )
            .into_response();
    }

    let session = match ensure_session(&pg, &mut request).await {
        Ok(cookie) => cookie,
        Err(_) => return ApiError::internal().into_response(),
    };

    if request.method() == Method::GET && path == "/" && !landed(request.headers()) {
        let to = format!("/editor/?page={}", pg.page);
        let mut response = Redirect::to(&to).into_response();
        let headers = response.headers_mut();
        headers.append(header::SET_COOKIE, landed_cookie());
        if let Some(cookie) = session.clone() {
            headers.append(header::SET_COOKIE, cookie);
        }
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        return response;
    }

    if !request.method().is_safe() {
        let method = request.method().clone();
        let write_path = request.uri().path().to_owned();
        if let Some(refused) = refuse_write(&pg, &method, &write_path).await {
            return refused;
        }
        let (parts, body) = request.into_parts();
        let bytes = match to_bytes(body, MAX_BODY).await {
            Ok(bytes) => bytes,
            Err(_) => return ApiError::payload_too_large().into_response(),
        };
        let multipart = parts
            .headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|t| t.to_ascii_lowercase().starts_with("multipart/"));
        if !multipart && markup::forbidden(&bytes) {
            return ApiError::forbidden(markup::WHY).into_response();
        }
        request = Request::from_parts(parts, Body::from(bytes));
    }

    let is_editor = path == "/editor" || path.starts_with("/editor/");
    let editor_page = is_editor_page(&path);
    if editor_page {
        request.headers_mut().remove(header::ACCEPT_ENCODING);
        request.headers_mut().remove(header::IF_NONE_MATCH);
        request.headers_mut().remove(header::RANGE);
    }
    let mut response = next.run(request).await;
    if let Some(cookie) = session {
        response.headers_mut().append(header::SET_COOKIE, cookie);
    }
    if editor_page && response.status() == StatusCode::OK && is_html(&response) {
        response = with_bar(&pg, response).await;
    } else if is_html(&response) {
        response = with_public(response).await;
    }
    response
        .headers_mut()
        .insert(ROBOTS, HeaderValue::from_static("noindex, nofollow"));
    if is_editor || is_html_headers(response.headers()) {
        response.headers_mut().insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("private, no-store"),
        );
    }
    response
}

async fn refuse_write(pg: &Playground, method: &Method, path: &str) -> Option<Response> {
    if *method == Method::POST && path == "/api/editor/pages" {
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM pages")
            .fetch_one(&pg.state.pool)
            .await
            .unwrap_or(MAX_PAGES);
        if n >= MAX_PAGES {
            return Some(
                ApiError::forbidden("This playground has as many pages as it can hold.")
                    .into_response(),
            );
        }
    }
    None
}

async fn ensure_session(pg: &Playground, request: &mut Request) -> Result<Option<HeaderValue>, ()> {
    if let Some(hash) = auth::demo_pass(request.headers()) {
        let now = gesso_db::now_ms();
        if gesso_db::sessions::find(&pg.state.pool, &hash, now)
            .await
            .ok()
            .flatten()
            .is_some()
        {
            return Ok(None);
        }
    }
    let left = pg.left_ms().max(60_000);
    let (cookie, hash) = auth::demo_ticket(left).map_err(|_| ())?;
    auth::demo_session(&pg.state.pool, &hash, &pg.owner, gesso_db::now_ms() + left)
        .await
        .map_err(|_| ())?;
    let pair = cookie.split(';').next().unwrap_or(&cookie);
    if let Ok(value) = HeaderValue::from_str(pair) {
        request.headers_mut().append(header::COOKIE, value);
    }
    HeaderValue::from_str(&cookie).map(Some).map_err(|_| ())
}

fn landed(headers: &HeaderMap) -> bool {
    headers.get_all(header::COOKIE).iter().any(|value| {
        value
            .to_str()
            .ok()
            .is_some_and(|s| s.split(';').any(|p| p.trim().starts_with(LANDED)))
    })
}

fn landed_cookie() -> HeaderValue {
    HeaderValue::from_static(
        "gesso_playground_landed=1; Path=/; HttpOnly; SameSite=Lax; Max-Age=7200",
    )
}

fn is_html(response: &Response) -> bool {
    is_html_headers(response.headers())
}

fn is_html_headers(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|t| t.starts_with("text/html"))
}

fn is_editor_page(path: &str) -> bool {
    let rest = match path {
        "/editor" | "/editor/" => return true,
        other => other.strip_prefix("/editor/").unwrap_or(""),
    };
    !rest.is_empty() && !rest.contains('.')
}

async fn with_bar(pg: &Playground, mut response: Response) -> Response {
    let Ok(html) = to_bytes(std::mem::take(response.body_mut()), 1 << 20).await else {
        return ApiError::internal().into_response();
    };
    let html = inject_bar(&String::from_utf8_lossy(&html), pg.left_ms(), &pg.page);
    response.headers_mut().remove(header::CONTENT_LENGTH);
    response.headers_mut().remove(header::ETAG);
    response.headers_mut().remove(header::CONTENT_ENCODING);
    *response.body_mut() = Body::from(html);
    response
}

fn inject_bar(html: &str, left: i64, page: &str) -> String {
    const ENTRY: &str = "assets/index-";
    let folder = html
        .find(ENTRY)
        .and_then(|at| html[..at].rfind('"').map(|start| &html[start + 1..at]));
    let Some(folder) = folder else {
        return html.to_owned();
    };
    let bar = format!(
        "<meta name=\"gesso-demo\" content=\"{left}\" data-page=\"{page}\" data-kind=\"playground\">\n    <script type=\"module\" src=\"{folder}assets/playground.js\"></script>\n  </head>"
    );
    html.replacen("</head>", &bar, 1)
}

fn decode(headers: &HeaderMap, bytes: Bytes) -> Bytes {
    use std::io::Read;
    let coding = headers
        .get(header::CONTENT_ENCODING)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let mut out = Vec::new();
    let ok = match coding {
        "gzip" | "x-gzip" => flate2::read::GzDecoder::new(&bytes[..])
            .read_to_end(&mut out)
            .is_ok(),
        "br" => brotli::Decompressor::new(&bytes[..], 16 * 1024)
            .read_to_end(&mut out)
            .is_ok(),
        _ => return bytes,
    };
    if ok {
        out.into()
    } else {
        bytes
    }
}

async fn with_public(mut response: Response) -> Response {
    if response.status() != StatusCode::OK && response.status() != StatusCode::NOT_FOUND {
        return response;
    }
    let Ok(html) = to_bytes(std::mem::take(response.body_mut()), 4 << 20).await else {
        return ApiError::internal().into_response();
    };
    let html = decode(response.headers(), html);
    let html = markup::public_html(&String::from_utf8_lossy(&html));
    response.headers_mut().remove(header::CONTENT_LENGTH);
    response.headers_mut().remove(header::ETAG);
    response.headers_mut().remove(header::CONTENT_ENCODING);
    *response.body_mut() = Body::from(html);
    response
}
