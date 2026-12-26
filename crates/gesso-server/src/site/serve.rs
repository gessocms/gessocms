//! Sending one published file: coding, entity tag, caching, and byte ranges.

use super::info::{self, Info};
use crate::http::encoding::{negotiate, none_match, unpacks_to, Coding};
use crate::http::{range, ApiError};
use crate::media::sniff::Kind;
use axum::body::Body;
use axum::http::header::{self, HeaderMap, HeaderName, HeaderValue};
use axum::http::{Method, StatusCode};
use axum::response::{IntoResponse, Response};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::{self, File, Metadata};
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

/// Files remembered between requests. One entry is a tag and two flags.
const MAX_KNOWN: usize = 20_000;

const COOP: HeaderName = HeaderName::from_static("cross-origin-opener-policy");
/// The editor uses `same-origin`. A different value here cuts the link
/// between the two when one opens the other, so a script on a public page
/// never gets a handle on an editor window.
const COOP_PUBLIC: HeaderValue = HeaderValue::from_static("same-origin-allow-popups");
/// Embedded players and analytics need to know the site, never the page.
const REFERRER: HeaderValue = HeaderValue::from_static("strict-origin-when-cross-origin");

/// What is known about files already sent, valid while their stamp holds.
#[derive(Default)]
pub(crate) struct Cache {
    files: Mutex<HashMap<PathBuf, (Stamp, Arc<Known>)>>,
    info: Mutex<Option<HeldInfo>>,
}

/// The policy file last read. `None` inside: it is there but not usable.
type HeldInfo = (PathBuf, Stamp, Option<Arc<Info>>);

/// Changes when a file is replaced or edited.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    len: u64,
    modified: Option<SystemTime>,
    inode: u64,
}

impl Stamp {
    fn of(meta: &Metadata) -> Self {
        #[cfg(unix)]
        let inode = std::os::unix::fs::MetadataExt::ino(meta);
        #[cfg(not(unix))]
        let inode = 0;
        Self {
            len: meta.len(),
            modified: meta.modified().ok(),
            inode,
        }
    }
}

struct Known {
    /// Content hash, without quotes.
    tag: String,
    /// Compressed copies next to the file that really hold the same bytes.
    codings: Vec<Coding>,
}

impl Cache {
    pub(super) fn info(&self, root: &Path) -> Option<Arc<Info>> {
        let stamp = Stamp::of(&fs::symlink_metadata(root.join(info::FILE)).ok()?);
        let mut held = self.info.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, known, info)) = held.as_ref() {
            if at == root && *known == stamp {
                return info.clone();
            }
        }
        let info = Info::read(root).map(Arc::new);
        *held = Some((root.to_owned(), stamp, info.clone()));
        info
    }

    fn known(&self, path: &Path, file: &File, stamp: Stamp) -> std::io::Result<Arc<Known>> {
        let lock = || self.files.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((held, known)) = lock().get(path) {
            if *held == stamp {
                return Ok(known.clone());
            }
        }
        let known = Arc::new(Known::read(path, file)?);
        let mut files = lock();
        if files.len() >= MAX_KNOWN {
            files.clear();
        }
        files.insert(path.to_owned(), (stamp, known.clone()));
        Ok(known)
    }
}

impl Known {
    fn read(path: &Path, mut file: &File) -> std::io::Result<Self> {
        let mut hasher = Sha256::new();
        let mut codings = Vec::new();
        if compressible(path) {
            let mut plain = Vec::new();
            file.read_to_end(&mut plain)?;
            hasher.update(&plain);
            // A hand-edited page or an interrupted write must not leave
            // visitors with an old or broken compressed copy.
            for coding in Coding::ALL {
                if fs::read(beside(path, coding))
                    .is_ok_and(|packed| unpacks_to(&packed, coding, &plain))
                {
                    codings.push(coding);
                }
            }
        } else {
            let mut buf = vec![0; 64 * 1024];
            loop {
                match file.read(&mut buf)? {
                    0 => break,
                    n => hasher.update(&buf[..n]),
                }
            }
        }
        // The same handle is sent next.
        file.rewind()?;
        let tag = hasher.finalize()[..16]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        Ok(Self { tag, codings })
    }
}

/// The compressed copy of `path`: `index.html.br`.
pub(crate) fn beside(path: &Path, coding: Coding) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".");
    name.push(coding.suffix());
    name.into()
}

/// Formats that shrink. Images and fonts are compressed already, and nobody is
/// sent the files Gesso keeps for itself (`.gesso-site.json`).
pub(crate) fn compressible(path: &Path) -> bool {
    let own = path
        .file_name()
        .is_some_and(|name| name.as_encoded_bytes().starts_with(b"."));
    !own && matches!(
        extension(path).as_str(),
        "html" | "htm" | "css" | "js" | "mjs" | "json" | "map" | "svg" | "txt" | "xml"
    )
}

/// A published file and how it was asked for.
pub(super) struct Ask {
    pub cache: Arc<Cache>,
    pub root: PathBuf,
    pub path: PathBuf,
    pub method: Method,
    pub headers: HeaderMap,
    /// `path` is the 404 page.
    pub missing: bool,
}

struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    body: Option<(File, u64, range::Span)>,
}

pub(super) async fn send(ask: Ask) -> Response {
    let reply = match tokio::task::spawn_blocking(move || prepare(&ask)).await {
        Ok(Ok(reply)) => reply,
        Ok(Err(e)) if e.kind() == std::io::ErrorKind::NotFound => {
            return ApiError::not_found().into_response()
        }
        _ => return ApiError::internal().into_response(),
    };
    let body = match reply.body {
        None => Body::empty(),
        Some((file, len, span)) => match span.body(tokio::fs::File::from_std(file), len).await {
            Ok(body) => body,
            Err(_) => return ApiError::internal().into_response(),
        },
    };
    let mut res = Response::new(body);
    *res.status_mut() = reply.status;
    *res.headers_mut() = reply.headers;
    res
}

fn prepare(ask: &Ask) -> std::io::Result<Reply> {
    let mut file = File::open(&ask.path)?;
    let meta = file.metadata()?;
    let known = ask.cache.known(&ask.path, &file, Stamp::of(&meta))?;
    let mut len = meta.len();
    let mut coding = negotiate(&ask.headers, &known.codings);
    if let Some(wanted) = coding {
        match File::open(beside(&ask.path, wanted)).and_then(|f| Ok((f.metadata()?.len(), f))) {
            Ok((n, packed)) => (len, file) = (n, packed),
            Err(_) => coding = None,
        }
    }

    let host = ask.headers.get(header::HOST).and_then(|h| h.to_str().ok());
    let info = ask.cache.info(&ask.root);
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        Info::policy(info.as_deref(), host),
    );
    headers.insert(header::REFERRER_POLICY, REFERRER);
    headers.insert(COOP, COOP_PUBLIC);
    if info.is_some_and(|info| info.position) {
        let allowed = HeaderValue::from_static(crate::http::permissions(true));
        headers.insert(HeaderName::from_static("permissions-policy"), allowed);
    }
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(if ask.missing {
            "no-cache"
        } else {
            cache_control(ask.path.strip_prefix(&ask.root).unwrap_or(&ask.path))
        }),
    );
    let shrinks = compressible(&ask.path);
    if shrinks {
        headers.insert(header::VARY, HeaderValue::from_static("Accept-Encoding"));
    }
    // Each coding is its own representation, so it has its own tag.
    let etag = match coding {
        Some(coding) => format!("\"{}-{}\"", known.tag, coding.suffix()),
        None => format!("\"{}\"", known.tag),
    };
    if !ask.missing {
        if let Ok(value) = HeaderValue::from_str(&etag) {
            headers.insert(header::ETAG, value);
        }
        if none_match(&ask.headers, &etag) {
            return Ok(Reply {
                status: StatusCode::NOT_MODIFIED,
                headers,
                body: None,
            });
        }
    }
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(content_type(&ask.path)),
    );
    let mut span = range::Span::Whole;
    if let Some(coding) = coding {
        headers.insert(
            header::CONTENT_ENCODING,
            HeaderValue::from_static(coding.token()),
        );
    }
    if shrinks || ask.missing {
        headers.insert(header::CONTENT_LENGTH, len.into());
    } else {
        if ask.method == Method::GET {
            span = range::requested(&ask.headers, &etag, len);
        }
        span.write_headers(len, &mut headers);
    }
    Ok(Reply {
        status: if ask.missing {
            StatusCode::NOT_FOUND
        } else {
            span.status()
        },
        headers,
        body: (ask.method != Method::HEAD).then_some((file, len, span)),
    })
}

/// The compressed copy of a published file, if the client takes one. Media
/// is served from the library, which keeps no copies of its own.
pub(crate) async fn copy_of(
    cache: Arc<Cache>,
    path: PathBuf,
    headers: &HeaderMap,
) -> Option<(Coding, tokio::fs::File, u64)> {
    let wanted = headers.clone();
    let (coding, file, len) = tokio::task::spawn_blocking(move || {
        let file = File::open(&path).ok()?;
        let known = cache
            .known(&path, &file, Stamp::of(&file.metadata().ok()?))
            .ok()?;
        let coding = negotiate(&wanted, &known.codings)?;
        let copy = File::open(beside(&path, coding)).ok()?;
        let len = copy.metadata().ok()?.len();
        Some((coding, copy, len))
    })
    .await
    .ok()??;
    Some((coding, tokio::fs::File::from_std(file), len))
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

pub(crate) fn content_type(path: &Path) -> &'static str {
    match extension(path).as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" | "map" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "gif" => "image/gif",
        "ico" => "image/x-icon",
        "txt" => "text/plain; charset=utf-8",
        "xml" => "application/xml",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        // Everything else the media library takes.
        ext => Kind::from_ext(ext).map_or("application/octet-stream", Kind::mime),
    }
}

/// `rel` is the path inside the published folder.
fn cache_control(rel: &Path) -> &'static str {
    if hashed(rel) {
        return "public, max-age=31536000, immutable";
    }
    match extension(rel).as_str() {
        "html" | "htm" | "xml" | "txt" => "public, max-age=0, must-revalidate",
        "css" | "js" | "mjs" | "png" | "jpg" | "jpeg" | "webp" | "avif" | "gif" | "svg"
        | "woff2" | "woff" | "ico" => "public, max-age=86400",
        _ => "public, max-age=3600",
    }
}

/// Under `media/`, a name that contains the file's own hash. Its content can
/// never change, so browsers need not ask again.
fn hashed(rel: &Path) -> bool {
    let stem = rel.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    rel.starts_with("media")
        && stem
            .split('-')
            .any(|part| part.len() >= 32 && part.bytes().all(|b| b.is_ascii_hexdigit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_names_that_hold_a_hash_are_immutable() {
        let hash = "ab".repeat(32);
        for rel in [
            format!("media/{hash}.jpg"),
            format!("media/{hash}-480.webp"),
            format!("media/fonts/{hash}.woff2"),
            format!("media/gesso/metrics-{}.js", &hash[..32]),
        ] {
            assert!(
                cache_control(Path::new(&rel)).contains("immutable"),
                "{rel}"
            );
        }
        assert_eq!(
            cache_control(Path::new("index.html")),
            "public, max-age=0, must-revalidate"
        );
        assert_eq!(
            cache_control(Path::new("media/ab.jpg")),
            "public, max-age=86400"
        );
        assert!(!hashed(Path::new(&format!("{hash}/index.html"))));
    }
}
