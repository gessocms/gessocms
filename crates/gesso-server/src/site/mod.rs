//! Serve the published static site from the managed public directory.
//!
//! `GET /` shows the live site when `index.html` exists, otherwise it
//! redirects to `/editor/` (first-run onboarding). `/editor/` and `/api/`
//! stay on their own routes. Unknown public paths use `404.html`.
//!
//! A publish writes the pages, brotli and gzip copies, the security policy
//! (`.gesso-site.json` for this server, `_headers` for other hosts), and the
//! fonts and scripts the pages use. Requests only pick what to send.

mod build;
mod fonts;
mod info;
mod serve;
#[cfg(test)]
mod tests;

pub(crate) use build::{files as host_files, finder_src, head, search_src, HEADERS};
pub(crate) use fonts::{
    asset as font_asset, family_in_address, file as font_file, names as font_names,
    store as store_font, stylesheet_href,
};
pub(crate) use info::Export;
pub(crate) use serve::{beside, compressible, content_type, copy_of, Cache};

use crate::http::encoding::Coding;
use crate::http::{ApiError, AppState};
use crate::publish::redirect;
use axum::extract::{Request, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, Uri};
use axum::response::{IntoResponse, Redirect, Response};
use std::fs;
use std::path::{Component, Path, PathBuf};

/// `true` when a previous publish wrote a homepage into `dir`.
pub fn has_published_site(dir: &Path) -> bool {
    is_regular_file(&dir.join("index.html"))
}

fn is_regular_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_file())
}

/// `GET /`: live homepage, or the editor while nothing is published.
pub async fn root(State(state): State<AppState>, req: Request) -> Response {
    if has_published_site(&state.public_dir) {
        if let Some(moved) = redirect(&state.rebuild.rules, &state.public_dir, req.uri()) {
            return moved;
        }
        if let Some(editor) = in_the_editor(req.uri()) {
            return editor;
        }
        if let Some(abs) = contained_file(&state.public_dir, Path::new("index.html")) {
            let (method, headers) = (req.method().clone(), req.headers().clone());
            return send(&state, abs, method, headers, false).await;
        }
    }
    Redirect::temporary("/editor/").into_response()
}

/// Fallback for paths that are not `/editor`, `/api`, `/media`, or `/healthz`.
pub async fn fallback(State(state): State<AppState>, req: Request) -> Response {
    let method = req.method().clone();
    if method != Method::GET && method != Method::HEAD {
        return ApiError::not_found().into_response();
    }
    let path = req.uri().path();
    if reserved(path) || !has_published_site(&state.public_dir) {
        return ApiError::not_found().into_response();
    }
    let rel = safe_rel(path);
    // Before files: an old address also has an HTML page for hosts without rules.
    if rel.is_some() {
        if let Some(moved) = redirect(&state.rebuild.rules, &state.public_dir, req.uri()) {
            return moved;
        }
        if let Some(editor) = in_the_editor(req.uri()) {
            return editor;
        }
    }
    // A language of the site has a page of its own for what is not there.
    let folder = path.trim_start_matches('/').split('/').next();
    let folder = folder.unwrap_or_default().to_owned();
    let found = rel
        .filter(|rel| !internal(&state.public_dir, rel))
        .and_then(|rel| resolve_file(&state.public_dir, &rel));
    let headers = req.headers().clone();
    if let Some(abs) = found {
        return send(&state, abs, method, headers, false).await;
    }
    missing(&state, &folder, method, headers).await
}

/// `?edit` behind any address leads to the sign-in page and from there to that
/// page or item in the editor. Visitors find no trace of it on the site.
fn in_the_editor(uri: &Uri) -> Option<Response> {
    let asks = |part: &str| part == "edit" || part == "edit=";
    uri.query()?.split('&').find(|part| asks(part))?;
    // Encoded once more, as the value of a query.
    let path = uri.path().replace('%', "%25").replace('&', "%26");
    let path = path.replace('+', "%2B");
    let mut res = Redirect::to(&format!("/editor/?open={path}")).into_response();
    res.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Some(res)
}

/// The 404 page of the live site, in the language with this folder if it has one.
pub(crate) async fn missing(
    state: &AppState,
    folder: &str,
    method: Method,
    headers: HeaderMap,
) -> Response {
    let own = safe_rel(folder).filter(|rel| !rel.as_os_str().is_empty());
    let own = own.and_then(|rel| contained_file(&state.public_dir, &rel.join("404.html")));
    match own.or_else(|| contained_file(&state.public_dir, Path::new("404.html"))) {
        Some(abs) => send(state, abs, method, headers, true).await,
        None => ApiError::not_found().into_response(),
    }
}

async fn send(
    state: &AppState,
    path: PathBuf,
    method: Method,
    headers: HeaderMap,
    missing: bool,
) -> Response {
    // `path` is canonical, so what it is compared with has to be too.
    let root = state
        .public_dir
        .canonicalize()
        .unwrap_or_else(|_| state.public_dir.clone());
    serve::send(serve::Ask {
        cache: state.site_cache.clone(),
        root,
        path,
        method,
        headers,
        missing,
    })
    .await
}

/// Files for web servers, not visitors: host rules and compressed copies.
fn internal(root: &Path, rel: &Path) -> bool {
    rel == Path::new(HEADERS) || rel == Path::new("_redirects") || is_copy(&root.join(rel))
}

/// `index.html.br` while `index.html` exists.
pub(crate) fn is_copy(path: &Path) -> bool {
    let coded = path
        .extension()
        .is_some_and(|ext| Coding::ALL.iter().any(|c| ext == c.suffix()));
    coded && compressible(&path.with_extension("")) && is_regular_file(&path.with_extension(""))
}

fn reserved(path: &str) -> bool {
    path == "/healthz"
        || path == "/graphql"
        || path == "/editor"
        || path.starts_with("/editor/")
        || path.starts_with("/api/")
        || path == "/api"
}

/// Relative path under the public directory, or `None` if it is not safe.
pub fn safe_rel(path: &str) -> Option<PathBuf> {
    let raw = path.strip_prefix('/').unwrap_or(path);
    if raw.is_empty() {
        return Some(PathBuf::from("index.html"));
    }
    if raw.as_bytes().contains(&0) || raw.contains('\\') {
        return None;
    }
    let decoded = percent_decode(raw)?;
    if decoded.contains('\0') || decoded.contains('\\') {
        return None;
    }
    let mut out = PathBuf::new();
    for c in Path::new(&decoded).components() {
        match c {
            Component::Normal(name) => {
                let name = name.to_str()?;
                if name.starts_with('.') || name.is_empty() {
                    return None;
                }
                out.push(name);
            }
            Component::CurDir => {}
            _ => return None,
        }
    }
    if out.as_os_str().is_empty() {
        out.push("index.html");
    }
    Some(out)
}

fn percent_decode(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let h = from_hex(bytes[i + 1])?;
                let l = from_hex(bytes[i + 2])?;
                out.push((h << 4) | l);
                i += 3;
            }
            b'%' => return None,
            c if c >= 0x20 && c != b'\\' => {
                out.push(c);
                i += 1;
            }
            _ => return None,
        }
    }
    String::from_utf8(out).ok()
}

fn from_hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn resolve_file(root: &Path, rel: &Path) -> Option<PathBuf> {
    let candidates = [rel.to_path_buf(), rel.join("index.html"), {
        // Added, not exchanged: `index.php` is not the home page.
        let mut html = rel.as_os_str().to_owned();
        html.push(".html");
        html.into()
    }];
    for cand in candidates {
        if cand.as_os_str().is_empty() {
            continue;
        }
        if let Some(abs) = contained_file(root, &cand) {
            return Some(abs);
        }
    }
    None
}

fn contained_file(root: &Path, rel: &Path) -> Option<PathBuf> {
    let joined = join_under(root, rel)?;
    let meta = fs::symlink_metadata(&joined).ok()?;
    if meta.is_dir() {
        let index = joined.join("index.html");
        let meta = fs::symlink_metadata(&index).ok()?;
        if !meta.is_file() {
            return None;
        }
        return confirm_under(root, &index);
    }
    if !meta.is_file() {
        return None;
    }
    confirm_under(root, &joined)
}

fn join_under(root: &Path, rel: &Path) -> Option<PathBuf> {
    let mut dest = root.to_path_buf();
    for c in rel.components() {
        match c {
            Component::Normal(name) => dest.push(name),
            Component::CurDir => {}
            _ => return None,
        }
    }
    Some(dest)
}

fn confirm_under(root: &Path, path: &Path) -> Option<PathBuf> {
    let root = root.canonicalize().ok()?;
    let resolved = path.canonicalize().ok()?;
    if resolved.starts_with(&root) && resolved.is_file() {
        Some(resolved)
    } else {
        None
    }
}
