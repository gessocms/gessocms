//! Embedded editor UI served at `/editor`.
//!
//! Assets are staged in `build.rs` from `editor/dist`, or a placeholder when
//! that folder is missing so `cargo build` never runs Node.
//!
//! Another language is a folder in there with the files that differ, such as
//! `pt-BR/assets/home.js`. What it lacks is the same in English. A cookie that
//! the editor sets says which one a browser gets at `/editor/`.

use crate::http::encoding::{compress, negotiate, none_match, Coding};
use crate::http::ApiError;
use axum::body::Body;
use axum::http::header::{self, HeaderMap, HeaderValue};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::get;
use axum::Router;
use rust_embed::Embed;
use std::borrow::Cow;
use std::fmt::Write;
use std::io::Read;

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
    let page = language(&headers).map_or_else(
        || "index.html".to_owned(),
        |language| format!("{language}/index.html"),
    );
    let mut res = serve(&page, &headers, false);
    res.headers_mut()
        .append(header::VARY, HeaderValue::from_static("Cookie"));
    res
}

async fn file(
    axum::extract::Path(path): axum::extract::Path<String>,
    axum::extract::RawQuery(query): axum::extract::RawQuery,
    headers: HeaderMap,
) -> Response {
    let Some(path) = safe_path(&path) else {
        return ApiError::not_found().into_response();
    };
    if path.is_empty() || path.ends_with('/') {
        return index(headers).await;
    }
    serve(path, &headers, query.as_deref() == Some(CLOSED))
}

/// The language this browser asked for, when the editor has it.
fn language(headers: &HeaderMap) -> Option<&str> {
    let wanted = headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .find_map(|part| part.trim().strip_prefix("gesso_language="))?;
    let tag = wanted.len() <= 8 && wanted.bytes().all(|b| b.is_ascii_alphabetic() || b == b'-');
    (tag && stored(&format!("{wanted}/index.html"))).then_some(wanted)
}

/// Whether the program holds this file, plain or compressed.
fn stored(path: &str) -> bool {
    Assets::get(path).is_some() || Assets::get(&format!("{path}.br")).is_some()
}

/// `path` without the folder of its language.
fn plain(path: &str) -> &str {
    match path.split_once('/') {
        Some((folder, rest)) if folder != "assets" && stored(&format!("{folder}/index.html")) => {
            rest
        }
        _ => path,
    }
}

/// A script or style of the editor, in English or in a language it has. The
/// canvas loads these from an origin of its own.
pub(crate) fn is_asset(path: &str) -> bool {
    path.strip_prefix("/editor/")
        .is_some_and(|path| plain(path).starts_with("assets/"))
}

/// Whether tests run with a build of the editor in more than one language.
#[cfg(test)]
pub(crate) fn has_languages() -> bool {
    stored("es/index.html")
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

/// `canvas.html?closed` is the same document under the tighter policy. Another
/// address is another entry in the cache of a browser.
const CLOSED: &str = "closed";

fn serve(asked: &str, req_headers: &HeaderMap, closed: bool) -> Response {
    let path = plain(asked);
    let file = if stored(asked) { asked } else { path };
    let Some(whole) = Whole::get(file) else {
        return ApiError::not_found().into_response();
    };
    let coding = whole.coding(req_headers);
    let etag = etag_for(&whole.hash(), coding);
    if none_match(req_headers, etag.to_str().unwrap_or("")) {
        return not_modified_response(path, etag, closed);
    }
    let data = match whole.data(coding) {
        Ok(data) => data,
        Err(e) => {
            tracing::error!("could not unpack {file}: {e}");
            return ApiError::internal().into_response();
        }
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
    if let Some(coding) = coding {
        let coding = HeaderValue::from_static(coding.token());
        headers.insert(header::CONTENT_ENCODING, coding);
    }
    frame_headers(path, headers, closed);
    res
}

/// Only the editor may frame the canvas document, and nothing else at all. The
/// canvas has an origin of its own, so the scripts and styles it loads need a
/// header. They are the same public files for everybody.
fn frame_headers(path: &str, headers: &mut HeaderMap, closed: bool) {
    if path.starts_with("assets/") {
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_ORIGIN,
            HeaderValue::from_static("*"),
        );
    }
    if path == "canvas.html" {
        headers.insert(
            header::CONTENT_SECURITY_POLICY,
            crate::http::canvas_policy(closed),
        );
        headers.insert(
            header::X_FRAME_OPTIONS,
            HeaderValue::from_static("SAMEORIGIN"),
        );
    }
}

fn not_modified_response(path: &str, etag: HeaderValue, closed: bool) -> Response {
    let mut res = Response::new(Body::empty());
    *res.status_mut() = StatusCode::NOT_MODIFIED;
    let headers = res.headers_mut();
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(cache_control(path)),
    );
    headers.insert(header::ETAG, etag);
    headers.insert(header::VARY, HeaderValue::from_static("Accept-Encoding"));
    frame_headers(path, headers, closed);
    res
}

/// A file as it was built.
struct Whole {
    file: rust_embed::EmbeddedFile,
    packed: bool,
}

impl Whole {
    fn get(path: &str) -> Option<Self> {
        let file = |path: &str, packed| Assets::get(path).map(|file| Self { file, packed });
        file(path, false).or_else(|| file(&format!("{path}.br"), true))
    }

    /// How to send it. What is stored plain, such as a font, stays so.
    fn coding(&self, headers: &HeaderMap) -> Option<Coding> {
        negotiate(headers, &Coding::ALL).filter(|_| self.packed)
    }

    /// What tells it from its next version.
    fn hash(&self) -> [u8; 32] {
        self.file.metadata.sha256_hash()
    }

    /// Only brotli is stored. Browsers ask for gzip where a site has no https,
    /// and keep what they get, so it is made when somebody wants it.
    fn data(self, coding: Option<Coding>) -> std::io::Result<Cow<'static, [u8]>> {
        if !self.packed || coding == Some(Coding::Br) {
            return Ok(self.file.data);
        }
        let mut plain = Vec::new();
        brotli::Decompressor::new(&*self.file.data, 16 * 1024).read_to_end(&mut plain)?;
        Ok(Cow::Owned(match coding {
            Some(coding) => compress(&plain, coding, 6)?,
            None => plain,
        }))
    }
}

/// A script that goes into published sites.
fn script(path: &str) -> Option<Vec<u8>> {
    Some(Whole::get(path)?.data(None).ok()?.into_owned())
}

/// The page-view script visitors run when a site measures its own traffic.
pub(crate) fn metrics_script() -> Option<Vec<u8>> {
    let script = script("assets/metrics.js");
    // Rust tests run without an editor build.
    #[cfg(test)]
    let script = script.or_else(|| Some(b"fetch(`/metrics/`)".to_vec()));
    script
}

/// The script for a page on another host, which reports to Gesso at `origin`.
pub(crate) fn counts_at(script: &str, origin: &str) -> Vec<u8> {
    let here = "`/metrics/";
    debug_assert_eq!(script.matches(here).count(), 1);
    script
        .replace(here, &format!("`{origin}/metrics/"))
        .into_bytes()
}

/// What makes a search box find something, in the list of the language with this
/// folder. The script itself knows only the main one. So a site that gets a
/// second language, or a newer Gesso, keeps every page it has.
pub(crate) fn search_script(folder: &str) -> Option<Vec<u8>> {
    let script = script("assets/search.js");
    #[cfg(test)]
    let script = script.or_else(|| Some(b"fetch(`/search.json`)".to_vec()));
    let script = script?;
    if folder.is_empty() {
        return Some(script);
    }
    let script = String::from_utf8(script).ok()?;
    let main = "`/search.json`";
    debug_assert_eq!(script.matches(main).count(), 1);
    let own = script.replace(main, &format!("`/{folder}/search.json`"));
    Some(own.into_bytes())
}

/// What makes the list of all locations find one.
pub(crate) fn finder_script() -> Option<Vec<u8>> {
    let script = script("assets/finder.js");
    #[cfg(test)]
    let script = script.or_else(|| Some(b"fetch(`/locations.json`)".to_vec()));
    script
}

/// Each coding is its own representation, so it has its own tag.
fn etag_for(hash: &[u8; 32], coding: Option<Coding>) -> HeaderValue {
    let mut tag = String::with_capacity(70);
    tag.push('"');
    for byte in hash {
        let _ = write!(tag, "{byte:02x}");
    }
    if let Some(coding) = coding {
        let _ = write!(tag, "-{}", coding.suffix());
    }
    tag.push('"');
    HeaderValue::from_str(&tag).expect("etag is ascii")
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
    use crate::http::encoding::unpacks_to;
    use crate::http::test_app;
    use axum::http::Request;
    use tower::ServiceExt;

    /// Files of an earlier build have other names, so they would pile up.
    #[test]
    fn the_program_holds_the_editor_of_this_build_and_no_older_one() {
        let dist = concat!(env!("CARGO_MANIFEST_DIR"), "/../../editor/dist");
        let dist = std::path::Path::new(dist);
        if !dist.join("index.html").is_file() {
            return; // The placeholder stands in.
        }
        let old: Vec<_> = Assets::iter()
            .filter(|name| {
                !dist
                    .join(name.strip_suffix(".br").unwrap_or(name))
                    .is_file()
            })
            .collect();
        assert!(old.is_empty(), "{} files, such as {}", old.len(), old[0]);
        // One copy of each, or the program is larger than it may be.
        for name in Assets::iter() {
            assert!(!name.ends_with(".gz"), "{name}");
            assert!(!stored(&format!("{name}.br")), "{name} is there twice");
        }
    }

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
        frame_headers("canvas.html", &mut headers, false);
        let csp = headers[header::CONTENT_SECURITY_POLICY].to_str().unwrap();
        for part in [
            "default-src 'none'",
            "frame-ancestors 'self'",
            "form-action 'none'",
            "sandbox allow-scripts",
            // Only scripts that its own script asks for, from no named host.
            "'strict-dynamic'; style-src",
        ] {
            assert!(csp.contains(part), "{csp}");
        }
        assert!(!csp.contains("allow-same-origin"), "{csp}");
        assert!(!csp.contains("unsafe-inline"), "{csp}");
        assert_eq!(headers[header::X_FRAME_OPTIONS], "SAMEORIGIN");
        assert!(headers.get(header::ACCESS_CONTROL_ALLOW_ORIGIN).is_none());

        // What nobody has read yet is drawn with what this site has.
        let mut closed = HeaderMap::new();
        frame_headers("canvas.html", &mut closed, true);
        let csp = closed[header::CONTENT_SECURITY_POLICY].to_str().unwrap();
        assert!(
            !csp.contains("http") && csp.contains("img-src 'self' data:"),
            "{csp}"
        );

        // The canvas has another origin than the files it loads.
        let mut headers = HeaderMap::new();
        frame_headers("assets/write.js", &mut headers, false);
        assert_eq!(headers[header::ACCESS_CONTROL_ALLOW_ORIGIN], "*");
        let mut headers = HeaderMap::new();
        frame_headers("index.html", &mut headers, false);
        assert!(headers.is_empty());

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

    /// Rust tests run without an editor build too, and then there is one page only.
    #[tokio::test]
    async fn a_browser_gets_the_language_it_chose() {
        let app = test_app().await;
        let get = |path: &'static str, cookie: &'static str, coding: &'static str| {
            let request = Request::get(path)
                .header(header::COOKIE, cookie)
                .header(header::ACCEPT_ENCODING, coding)
                .body(Body::empty())
                .unwrap();
            let answer = app.clone().oneshot(request);
            async move {
                let res = answer.await.unwrap();
                let (parts, body) = res.into_parts();
                let body = axum::body::to_bytes(body, 1024 * 1024).await.unwrap();
                (parts.status, parts.headers, body)
            }
        };
        let english = get("/editor/", "", "").await;
        assert_eq!(english.1.get_all(header::VARY).iter().count(), 2);
        for other in ["xx", "../assets", "assets", ""] {
            let cookie = Box::leak(format!("gesso_language={other}").into_boxed_str());
            assert_eq!(get("/editor/", cookie, "").await.2, english.2, "{other}");
        }
        if !has_languages() {
            return;
        }
        let spanish = get("/editor/", "a=b; gesso_language=es", "").await;
        assert!(spanish
            .2
            .starts_with(b"<!doctype html>\n<html lang=\"es\">"));
        assert_ne!(spanish.1[header::ETAG], english.1[header::ETAG]);
        let packed = get("/editor/", "gesso_language=es", "gzip").await;
        assert_eq!(packed.1[header::CONTENT_ENCODING], "gzip");

        // Its own files, and those that are the same in English.
        let own = get("/editor/es/assets/home.js", "", "").await;
        assert_eq!(own.0, StatusCode::OK);
        assert_ne!(own.2, get("/editor/assets/home.js", "", "").await.2);
        assert_eq!(own.1[header::ACCESS_CONTROL_ALLOW_ORIGIN], "*");
        let same = get("/editor/es/icon.svg", "", "").await;
        assert_eq!(same.2, get("/editor/icon.svg", "", "").await.2);
        let canvas = get("/editor/es/canvas.html", "", "br").await;
        assert_eq!(canvas.0, StatusCode::OK);
        assert_eq!(canvas.1[header::X_FRAME_OPTIONS], "SAMEORIGIN");
        for nothing in ["/editor/xx/icon.svg", "/editor/es/es/icon.svg"] {
            assert_eq!(get(nothing, "", "").await.0, StatusCode::NOT_FOUND);
        }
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

    /// Every way to send a file is the same file, with a tag of its own.
    #[tokio::test]
    async fn a_file_is_the_same_in_every_coding() {
        let app = test_app().await;
        let mut found = Vec::new();
        for coding in ["", "gzip", "br"] {
            let request = Request::get("/editor/")
                .header(header::ACCEPT_ENCODING, coding)
                .body(Body::empty())
                .unwrap();
            let res = app.clone().oneshot(request).await.unwrap();
            let tag = res.headers()[header::ETAG].clone();
            let bytes = axum::body::to_bytes(res.into_body(), 64 * 1024).await;
            found.push((tag, bytes.unwrap()));
        }
        let [(plain_tag, plain), (gzip_tag, gzip), (br_tag, br)] = &found[..] else {
            unreachable!()
        };
        assert!(plain.starts_with(b"<!doctype html>"));
        assert!(unpacks_to(gzip, Coding::Gzip, plain));
        assert!(unpacks_to(br, Coding::Br, plain));
        assert!(plain_tag != gzip_tag && gzip_tag != br_tag && plain_tag != br_tag);
    }
}
