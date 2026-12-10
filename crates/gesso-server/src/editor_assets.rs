//! Embedded editor UI served at `/editor`.
//!
//! Assets are staged in `build.rs` from `editor/dist`, or a placeholder when
//! that folder is missing so `cargo build` never runs Node.

use crate::http::ApiError;
use axum::body::Body;
use axum::http::header::{self, HeaderValue};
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

async fn index() -> Response {
    serve("index.html")
}

async fn file(axum::extract::Path(path): axum::extract::Path<String>) -> Response {
    let Some(path) = safe_path(&path) else {
        return ApiError::not_found().into_response();
    };
    if path.is_empty() || path.ends_with('/') {
        return serve("index.html");
    }
    serve(path)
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

fn serve(path: &str) -> Response {
    let Some(file) = Assets::get(path) else {
        if path == "index.html" {
            return fallback_placeholder();
        }
        return ApiError::not_found().into_response();
    };
    let body = match file.data {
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
    res
}

fn fallback_placeholder() -> Response {
    let html = concat!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">",
        "<title>gesso.</title>",
        "<link rel=\"stylesheet\" href=\"/editor/placeholder.css\">",
        "</head><body><div><b>gesso</b><i></i>",
        "<p>It runs. The editor isn't here yet.</p></div></body></html>",
    );
    (
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/html; charset=utf-8"),
            ),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-cache")),
        ],
        html,
    )
        .into_response()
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

fn cache_control(path: &str) -> &'static str {
    if path.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::test_config;
    use crate::http::app;
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;

    #[tokio::test]
    async fn editor_page_is_html() {
        let res = app(&test_config())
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
        let body = axum::body::to_bytes(res.into_body(), 64 * 1024)
            .await
            .unwrap();
        let html = std::str::from_utf8(&body).unwrap();
        assert!(html.contains("gesso"));
        assert!(!html.contains("<script>"));
    }

    #[tokio::test]
    async fn editor_rejects_dotdot() {
        let res = app(&test_config())
            .oneshot(
                Request::get("/editor/..%2FCargo.toml")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
    }
}
