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

pub(crate) use build::{head, write as write_extras};
pub(crate) use fonts::{family_in_address, store as store_font};
pub(crate) use serve::{beside, compressible, copy_of, Cache};

use crate::auth::AuthUser;
use crate::http::encoding::Coding;
use crate::http::{ApiError, AppState};
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::header::{self, HeaderMap, HeaderValue};
use axum::http::{Method, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::Extension;
use info::{Export, Info};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

/// `true` when a previous publish wrote a homepage into `dir`.
pub fn has_published_site(dir: &Path) -> bool {
    is_regular_file(&dir.join("index.html"))
}

fn is_regular_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_file())
}

/// `GET /`: live homepage, or the editor while nothing is published.
pub async fn root(State(state): State<AppState>, method: Method, headers: HeaderMap) -> Response {
    if has_published_site(&state.public_dir) {
        if let Some(abs) = contained_file(&state.public_dir, Path::new("index.html")) {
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
    let found = safe_rel(path)
        .filter(|rel| !internal(&state.public_dir, rel))
        .and_then(|rel| resolve_file(&state.public_dir, &rel));
    let headers = req.headers().clone();
    if let Some(abs) = found {
        return send(&state, abs, method, headers, false).await;
    }
    match contained_file(&state.public_dir, Path::new("404.html")) {
        Some(abs) => send(&state, abs, method, headers, true).await,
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
    rel == Path::new(build::HEADERS) || rel == Path::new("_redirects") || is_copy(&root.join(rel))
}

/// `index.html.br` while `index.html` exists.
fn is_copy(path: &Path) -> bool {
    let coded = path
        .extension()
        .is_some_and(|ext| Coding::ALL.iter().any(|c| ext == c.suffix()));
    coded && compressible(&path.with_extension("")) && is_regular_file(&path.with_extension(""))
}

/// Build the site again when an older Gesso wrote it, so an upgrade brings
/// the security policy and compressed copies without anyone publishing.
pub(crate) async fn refresh(state: &AppState) {
    let root = &state.public_dir;
    if has_published_site(root) && !Info::read(root).is_some_and(|info| info.current()) {
        let result = crate::publish::export_managed(state).await;
        tracing::info!(result, "rebuilt the site written by an earlier version");
    }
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
        let mut html = rel.to_path_buf();
        html.set_extension("html");
        html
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

/// `GET /api/editor/export.zip` — writers download the built public site.
pub async fn download_zip(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
) -> Result<Response, ApiError> {
    let Some(Extension(user)) = user else {
        return Err(ApiError::unauthorized());
    };
    if !user.0.role.can_edit() {
        return Err(ApiError::forbidden("not allowed"));
    }
    if !has_published_site(&state.public_dir) {
        return Err(ApiError::not_found());
    }
    let dir = state.public_dir.clone();
    let bytes = tokio::task::spawn_blocking(move || zip_dir(&dir))
        .await
        .map_err(|_| ApiError::internal())?
        .map_err(|e| {
            tracing::error!(error = %e, "static export zip failed");
            ApiError::internal()
        })?;
    let mut res = Response::new(Body::from(bytes));
    *res.status_mut() = StatusCode::OK;
    let h = res.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/zip"),
    );
    h.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("attachment; filename=\"gesso-site.zip\""),
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(res)
}

pub const MAX_EXPORT_BYTES: u64 = 50 * 1024 * 1024;
pub const MAX_FILE_BYTES: u64 = 10 * 1024 * 1024;

/// A regular file under the public directory (dotfiles skipped).
pub struct SiteFile {
    pub rel: String,
    pub path: PathBuf,
    pub len: u64,
    export: Option<Arc<Export>>,
}

impl SiteFile {
    /// Contents for a ZIP or a static host, where nothing counts page views.
    pub fn read(&self) -> std::io::Result<Vec<u8>> {
        let bytes = fs::read(&self.path)?;
        let Some(export) = &self.export else {
            return Ok(bytes);
        };
        if self.rel == build::HEADERS {
            return Ok(export.headers.clone().into_bytes());
        }
        if !self.rel.ends_with(".html") {
            return Ok(bytes);
        }
        Ok(match String::from_utf8(bytes) {
            Ok(html) => html.replace(&export.tag, "").into_bytes(),
            Err(e) => e.into_bytes(),
        })
    }
}

/// Walk `root` and list files without reading contents. Enforces size caps.
/// Leaves out compressed copies (hosts make their own) and, when a static host
/// has no use for it, the page-view script.
pub fn list_site_files(root: &Path) -> Result<Vec<SiteFile>, std::io::Error> {
    let root = root.canonicalize()?;
    let export = Info::read(&root).and_then(|info| info.export).map(Arc::new);
    let mut out = Vec::new();
    let mut total = 0u64;
    walk_site(&root, &root, &mut out, &mut total)?;
    if let Some(export) = export {
        out.retain(|file| !export.tag.contains(&format!("\"/{}\"", file.rel)));
        for file in &mut out {
            file.export = Some(export.clone());
        }
    }
    Ok(out)
}

fn walk_site(
    root: &Path,
    dir: &Path,
    out: &mut Vec<SiteFile>,
    total: &mut u64,
) -> Result<(), std::io::Error> {
    let mut entries: Vec<_> = fs::read_dir(dir)?.filter_map(|e| e.ok()).collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        let meta = match fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(_) => continue,
        };
        if meta.is_dir() {
            walk_site(root, &path, out, total)?;
            continue;
        }
        if !meta.is_file() || is_copy(&path) {
            continue;
        }
        let rel = path
            .strip_prefix(root)
            .map_err(|_| std::io::Error::other("path escape"))?
            .to_string_lossy()
            .replace('\\', "/");
        if rel.is_empty() {
            continue;
        }
        let len = meta.len();
        if len > MAX_FILE_BYTES {
            return Err(std::io::Error::other("export file is too large"));
        }
        *total = total.saturating_add(len);
        if *total > MAX_EXPORT_BYTES {
            return Err(std::io::Error::other("export is too large"));
        }
        out.push(SiteFile {
            rel,
            path,
            len,
            export: None,
        });
    }
    Ok(())
}

/// Walk `root` and write a zip of its files (no dotfiles, no lock files).
pub fn zip_dir(root: &Path) -> Result<Vec<u8>, std::io::Error> {
    use std::io::{Cursor, Write};
    let files = list_site_files(root)?;
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for file in files {
        zip.start_file(&file.rel, opts)
            .map_err(std::io::Error::other)?;
        zip.write_all(&file.read()?)?;
    }
    let cursor = zip.finish().map_err(std::io::Error::other)?;
    Ok(cursor.into_inner())
}
