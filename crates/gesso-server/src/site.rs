//! Serve the published static site from the managed public directory.
//!
//! `GET /` shows the live site when `index.html` exists, otherwise it
//! redirects to `/editor/` (first-run onboarding). `/editor/` and `/api/`
//! stay on their own routes. Unknown public paths use `404.html`.

use crate::auth::AuthUser;
use crate::http::{ApiError, AppState};
use crate::publish::redirect;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::header::{self, HeaderMap, HeaderValue};
use axum::http::{Method, StatusCode, Uri};
use axum::response::{IntoResponse, Redirect, Response};
use axum::Extension;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

const PUBLIC_CSP: HeaderValue = HeaderValue::from_static(
    "default-src 'self'; script-src 'none'; style-src 'unsafe-inline'; img-src 'self' data:; font-src 'self'; connect-src 'self'; object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'none'",
);

/// `true` when a previous publish wrote a homepage into `dir`.
pub fn has_published_site(dir: &Path) -> bool {
    is_regular_file(&dir.join("index.html"))
}

fn is_regular_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_file())
}

/// `GET /`: live homepage, or the editor while nothing is published.
pub async fn root(State(state): State<AppState>, uri: Uri, headers: HeaderMap) -> Response {
    if !has_published_site(&state.public_dir) {
        return Redirect::temporary("/editor/").into_response();
    }
    if let Some(moved) = redirect(&state.rebuild.rules, &state.public_dir, &uri) {
        return moved;
    }
    match contained_file(&state.public_dir, Path::new("index.html")) {
        Some(abs) => serve_abs(&abs, &headers, false),
        None => Redirect::temporary("/editor/").into_response(),
    }
}

/// Fallback for paths that are not `/editor`, `/api`, `/media`, or `/healthz`.
pub async fn fallback(State(state): State<AppState>, req: Request) -> Response {
    let method = req.method().clone();
    if method != Method::GET && method != Method::HEAD {
        return ApiError::not_found().into_response();
    }
    let path = req.uri().path();
    if reserved(path) {
        return ApiError::not_found().into_response();
    }
    if !has_published_site(&state.public_dir) {
        return ApiError::not_found().into_response();
    }
    let Some(rel) = safe_rel(path) else {
        return not_found_page(&state.public_dir, req.headers());
    };
    // Before files: an old address also has an HTML page for hosts without rules.
    if let Some(moved) = redirect(&state.rebuild.rules, &state.public_dir, req.uri()) {
        return moved;
    }
    let headers = req.headers().clone();
    if let Some(abs) = resolve_file(&state.public_dir, &rel) {
        return serve_abs(&abs, &headers, false);
    }
    not_found_page(&state.public_dir, &headers)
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

fn not_found_page(root: &Path, headers: &HeaderMap) -> Response {
    match contained_file(root, Path::new("404.html")) {
        Some(abs) => serve_abs(&abs, headers, true),
        None => ApiError::not_found().into_response(),
    }
}

fn serve_abs(abs: &Path, req_headers: &HeaderMap, is_404: bool) -> Response {
    let mut file = match fs::File::open(abs) {
        Ok(f) => f,
        Err(_) => return ApiError::not_found().into_response(),
    };
    let mut bytes = Vec::new();
    if file.read_to_end(&mut bytes).is_err() {
        return ApiError::internal().into_response();
    }
    let etag = etag_of(&bytes);
    if not_modified(req_headers, &etag) {
        let mut res = Response::new(Body::empty());
        *res.status_mut() = StatusCode::NOT_MODIFIED;
        let h = res.headers_mut();
        h.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static(cache_control(abs)),
        );
        h.insert(header::ETAG, etag);
        h.insert(header::CONTENT_SECURITY_POLICY, PUBLIC_CSP);
        return res;
    }
    let mut res = Response::new(Body::from(bytes));
    *res.status_mut() = if is_404 {
        StatusCode::NOT_FOUND
    } else {
        StatusCode::OK
    };
    let h = res.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(content_type(abs)),
    );
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(cache_control(abs)),
    );
    h.insert(header::ETAG, etag);
    h.insert(header::CONTENT_SECURITY_POLICY, PUBLIC_CSP);
    res
}

fn etag_of(bytes: &[u8]) -> HeaderValue {
    let hash = Sha256::digest(bytes);
    let mut buf = [0u8; 66];
    const HEX: &[u8; 16] = b"0123456789abcdef";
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

fn content_type(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" | "map" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "ico" => "image/x-icon",
        "txt" => "text/plain; charset=utf-8",
        "xml" => "application/xml",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        _ => "application/octet-stream",
    }
}

fn cache_control(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "html" | "htm" | "xml" | "txt" => "public, max-age=0, must-revalidate",
        "css" | "js" | "mjs" | "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" | "woff2"
        | "woff" | "ico" => "public, max-age=86400",
        _ => "public, max-age=3600",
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
}

/// Walk `root` and list files without reading contents. Enforces size caps.
pub fn list_site_files(root: &Path) -> Result<Vec<SiteFile>, std::io::Error> {
    let root = root.canonicalize()?;
    let mut out = Vec::new();
    let mut total = 0u64;
    walk_site(&root, &root, &mut out, &mut total)?;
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
        if !meta.is_file() {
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
        out.push(SiteFile { rel, path, len });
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
        zip.write_all(&fs::read(&file.path)?)?;
    }
    let cursor = zip.finish().map_err(std::io::Error::other)?;
    Ok(cursor.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_rel_rejects_traversal_and_dotfiles() {
        assert_eq!(safe_rel("/about/"), Some(PathBuf::from("about")));
        assert!(safe_rel("/../etc/passwd").is_none());
        assert!(safe_rel("/foo/../../etc/passwd").is_none());
        assert!(safe_rel("/.gesso-publish.json").is_none());
        assert!(safe_rel("/about/%2e%2e/secret").is_none());
        assert!(safe_rel("/a\\b").is_none());
        assert_eq!(safe_rel("/"), Some(PathBuf::from("index.html")));
        assert_eq!(
            safe_rel("/about%2Fteam"),
            Some(PathBuf::from("about").join("team"))
        );
    }

    #[test]
    fn html_is_revalidated() {
        assert_eq!(
            cache_control(Path::new("index.html")),
            "public, max-age=0, must-revalidate"
        );
        assert_eq!(
            cache_control(Path::new("media/ab.jpg")),
            "public, max-age=86400"
        );
    }
}
