//! Embedded editor UI served at `/editor`.
//!
//! Assets are staged in `build.rs` from `editor/dist`, or a placeholder when
//! that folder is missing so `cargo build` never runs Node.

use crate::http::ApiError;
use axum::body::Body;
use axum::http::header::{self, HeaderMap, HeaderValue};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::get;
use axum::Router;
use rust_embed::Embed;
use std::borrow::Cow;

#[derive(Embed)]
#[folder = "$OUT_DIR/editor"]
struct Assets;

pub fn router<S>() -> Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    Router::new()
        .route("/editor", get(redirect_slash))
        .route("/editor/", get(index))
        .route("/editor/{*path}", get(file))
}

async fn redirect_slash() -> Redirect {
    Redirect::permanent("/editor/")
}

async fn index(headers: HeaderMap) -> Response {
    serve("index.html", &headers)
}

async fn file(
    axum::extract::Path(path): axum::extract::Path<String>,
    headers: HeaderMap,
) -> Response {
    let Some(path) = safe_path(&path) else {
        return ApiError::not_found().into_response();
    };
    if path.is_empty() || path.ends_with('/') {
        return serve("index.html", &headers);
    }
    serve(path, &headers)
}

fn safe_path(path: &str) -> Option<&str> {
    if path.is_empty()
        || path.starts_with('/')
        || path.starts_with('\\')
        || path.contains("..")
        || path.contains('\\')
        || path.contains('\0')
    {
        return None;
    }
    Some(path)
}

fn serve(path: &str, req_headers: &HeaderMap) -> Response {
    let Some(file) = Assets::get(path) else {
        return ApiError::not_found().into_response();
    };
    let etag = etag_for(&file.metadata.sha256_hash());
    if not_modified(req_headers, &etag) {
        return not_modified_response(path, etag);
    }
    let (encoding, data) = match encoded(path, req_headers) {
        Some((coding, file)) => (Some(coding), file.data),
        None => (None, file.data),
    };
    let body = match data {
        Cow::Borrowed(bytes) => Body::from(bytes),
        Cow::Owned(bytes) => Body::from(bytes),
    };
    let mut res = Response::new(body);
    *res.status_mut() = StatusCode::OK;
    let headers = res.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(content_type(path)),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(cache_control(path)),
    );
    headers.insert(header::ETAG, etag);
    headers.insert(header::VARY, HeaderValue::from_static("Accept-Encoding"));
    if let Some(coding) = encoding {
        headers.insert(header::CONTENT_ENCODING, HeaderValue::from_static(coding));
    }
    frame_headers(path, headers);
    res
}

/// Only the editor may frame the canvas document, and nothing else at all.
fn frame_headers(path: &str, headers: &mut HeaderMap) {
    if path == "canvas.html" {
        headers.insert(
            header::CONTENT_SECURITY_POLICY,
            crate::http::canvas_policy(),
        );
        headers.insert(
            header::X_FRAME_OPTIONS,
            HeaderValue::from_static("SAMEORIGIN"),
        );
    }
}

fn not_modified_response(path: &str, etag: HeaderValue) -> Response {
    let mut res = Response::new(Body::empty());
    *res.status_mut() = StatusCode::NOT_MODIFIED;
    let headers = res.headers_mut();
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(cache_control(path)),
    );
    headers.insert(header::ETAG, etag);
    headers.insert(header::VARY, HeaderValue::from_static("Accept-Encoding"));
    frame_headers(path, headers);
    res
}

fn encoded(path: &str, headers: &HeaderMap) -> Option<(&'static str, rust_embed::EmbeddedFile)> {
    if accepts(headers, "br") {
        if let Some(file) = Assets::get(&format!("{path}.br")) {
            return Some(("br", file));
        }
    }
    if accepts(headers, "gzip") {
        if let Some(file) = Assets::get(&format!("{path}.gz")) {
            return Some(("gzip", file));
        }
    }
    None
}

fn accepts(headers: &HeaderMap, coding: &str) -> bool {
    let Some(value) = headers
        .get(header::ACCEPT_ENCODING)
        .and_then(|v| v.to_str().ok())
    else {
        return false;
    };
    value.split(',').any(|part| {
        let token = part.split(';').next().unwrap_or("").trim();
        token.eq_ignore_ascii_case(coding)
    })
}

fn etag_for(hash: &[u8; 32]) -> HeaderValue {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut buf = [0u8; 66];
    buf[0] = b'"';
    buf[65] = b'"';
    for (i, byte) in hash.iter().enumerate() {
        buf[1 + i * 2] = HEX[(byte >> 4) as usize];
        buf[2 + i * 2] = HEX[(byte & 0xf) as usize];
    }
    HeaderValue::from_bytes(&buf).expect("etag is ascii")
}

fn not_modified(headers: &HeaderMap, etag: &HeaderValue) -> bool {
    let Some(value) = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
    else {
        return false;
    };
    let tag = etag.to_str().unwrap_or("");
    value.split(',').any(|part| {
        let part = part.trim();
        part == "*" || part == tag || part.strip_prefix("W/").is_some_and(|w| w.trim() == tag)
    })
}

fn content_type(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "json" | "map" => "application/json",
        "ico" => "image/x-icon",
        "txt" => "text/plain; charset=utf-8",
        "wasm" => "application/wasm",
        _ => "application/octet-stream",
    }
}

// Vite emits simple names for lazy entries and name-hash for shared chunks.
// New entries must revalidate by default, including after an editor upgrade.
fn cache_control(path: &str) -> &'static str {
    let fingerprinted = path
        .strip_prefix("assets/")
        .and_then(|file| {
            file.strip_suffix(".js")
                .or_else(|| file.strip_suffix(".css"))
        })
        .and_then(|stem| stem.rsplit_once('-'))
        .is_some_and(|(_, hash)| {
            hash.len() == 8 && hash.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        });
    if fingerprinted {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::test_app;
    use axum::http::Request;
    use tower::ServiceExt;

    #[test]
    fn only_hashed_assets_are_immutable() {
        assert_eq!(
            cache_control("assets/index-AbC12345.js"),
            "public, max-age=31536000, immutable"
        );
        for name in [
            "dashboard",
            "library",
            "team",
            "account",
            "devices",
            "password",
            "deploy",
            "future",
        ] {
            assert_eq!(cache_control(&format!("assets/{name}.js")), "no-cache");
        }
        // Stable names => must revalidate, or an upgrade would be shadowed.
        assert_eq!(cache_control("assets/ai.js"), "no-cache");
        assert_eq!(cache_control("assets/design.js"), "no-cache");
        assert_eq!(cache_control("assets/edit.js"), "no-cache");
        assert_eq!(cache_control("canvas.html"), "no-cache");
        assert_eq!(cache_control("assets/media.js"), "no-cache");
        assert_eq!(cache_control("assets/pages.js"), "no-cache");
        assert_eq!(cache_control("assets/signin.js"), "no-cache");
        assert_eq!(cache_control("assets/content.js"), "no-cache");
        assert_eq!(cache_control("assets/versions.js"), "no-cache");
        assert_eq!(cache_control("index.html"), "no-cache");
        assert_eq!(
            content_type("assets/signin.js"),
            "text/javascript; charset=utf-8"
        );
    }

    #[tokio::test]
    async fn editor_page_is_html() {
        let res = test_app()
            .await
            .oneshot(Request::get("/editor/").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let ct = res
            .headers()
            .get(header::CONTENT_TYPE)
            .unwrap()
            .to_str()
            .unwrap();
        assert!(ct.starts_with("text/html"));
        assert!(res.headers().get(header::ETAG).is_some());
        let body = axum::body::to_bytes(res.into_body(), 64 * 1024)
            .await
            .unwrap();
        let html = std::str::from_utf8(&body).unwrap();
        assert!(html.contains("gesso"));
        assert!(!html.contains("<script>"));
        assert!(!html.contains("<style"));
    }

    #[tokio::test]
    async fn only_the_canvas_document_may_be_framed_or_load_from_elsewhere() {
        let mut headers = HeaderMap::new();
        frame_headers("canvas.html", &mut headers);
        let csp = headers[header::CONTENT_SECURITY_POLICY].to_str().unwrap();
        for part in [
            "default-src 'none'",
            "frame-ancestors 'self'",
            "form-action 'none'",
            "sandbox allow-scripts",
        ] {
            assert!(csp.contains(part), "{csp}");
        }
        assert!(!csp.contains("unsafe-inline"), "{csp}");
        assert_eq!(headers[header::X_FRAME_OPTIONS], "SAMEORIGIN");

        let editor = test_app()
            .await
            .oneshot(Request::get("/editor/").body(Body::empty()).unwrap())
            .await
            .unwrap();
        let csp = editor.headers()[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap();
        assert!(!csp.contains("https:") && !csp.contains("sha256-"), "{csp}");
        assert!(csp.contains("frame-ancestors 'none'"), "{csp}");
        assert_eq!(editor.headers()[header::X_FRAME_OPTIONS], "DENY");
    }

    #[tokio::test]
    async fn editor_rejects_dotdot() {
        let res = test_app()
            .await
            .oneshot(
                Request::get("/editor/..%2FCargo.toml")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn matching_etag_is_304() {
        let first = test_app()
            .await
            .oneshot(Request::get("/editor/").body(Body::empty()).unwrap())
            .await
            .unwrap();
        let etag = first.headers().get(header::ETAG).unwrap().clone();
        let res = test_app()
            .await
            .oneshot(
                Request::get("/editor/")
                    .header(header::IF_NONE_MATCH, etag)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::NOT_MODIFIED);
    }

    #[tokio::test]
    async fn gzip_is_served_when_asked() {
        let res = test_app()
            .await
            .oneshot(
                Request::get("/editor/")
                    .header(header::ACCEPT_ENCODING, "gzip")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(res.headers().get(header::CONTENT_ENCODING).unwrap(), "gzip");
        assert_eq!(res.headers().get(header::VARY).unwrap(), "Accept-Encoding");
    }
}
