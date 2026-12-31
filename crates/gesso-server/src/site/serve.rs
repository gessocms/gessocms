//! Sending one published file: coding, entity tag, caching, and byte ranges.

use super::at_once::AtOnce;
use super::held::{self, Held};
use super::info::{self, Info};
use super::quick::{self, Written};
use crate::http::content::Content;
use crate::http::encoding::{negotiate, none_match, unpacks_to, Coding};
use crate::http::{range, ApiError, AppState};
use crate::media::sniff::Kind;
use axum::body::{Body, Bytes};
use axum::http::header::{self, HeaderMap, HeaderName, HeaderValue};
use axum::http::{Method, StatusCode};
use axum::response::{IntoResponse, Response};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::{self, File, Metadata};
use std::io::{Read, Seek};
use std::path::{Component, Path, PathBuf};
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

/// What is known about a file, how it is packed, and its bytes.
pub(super) type Page = (Arc<Known>, Option<Coding>, Bytes);

/// What is known about files already sent, valid while their stamp holds.
#[derive(Default)]
pub(crate) struct Cache {
    files: Mutex<HashMap<PathBuf, (Stamp, Arc<Known>)>>,
    info: Mutex<Option<HeldInfo>>,
    pub(super) held: Held,
    pub(super) heads: super::quick::Heads,
    pub(super) at_once: AtOnce,
    pub(crate) names: super::names::Names,
    /// A copy of the demo has one visitor, and hundreds of them share the memory.
    for_one: bool,
}

/// The policy file last read. `None` inside: it is there but not usable.
type HeldInfo = (PathBuf, Stamp, Option<Arc<Info>>);

/// Changes when a file is replaced or edited.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Stamp {
    len: u64,
    modified: Option<SystemTime>,
    inode: u64,
}

impl Stamp {
    pub(super) fn of(meta: &Metadata) -> Self {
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

    #[cfg(test)]
    pub(super) fn for_test(len: u64) -> Self {
        Self {
            len,
            modified: None,
            inode: 0,
        }
    }
}

pub(super) struct Known {
    /// Content hash, without quotes.
    pub(super) tag: String,
    /// Compressed copies next to the file that really hold the same bytes.
    pub(super) codings: Vec<Coding>,
    /// Nothing more comes beside it, so this may be remembered. A small publish puts
    /// the copies there a moment after the page is online.
    settled: bool,
    /// The ways to write its address by which the router has led here.
    written: std::sync::atomic::AtomicU8,
}

impl Cache {
    pub(crate) fn new(for_one: bool) -> Self {
        Self {
            for_one,
            ..Self::default()
        }
    }

    #[cfg(test)]
    pub(crate) fn held_bytes(&self) -> usize {
        self.held.bytes()
    }

    pub(super) fn info(&self, root: &Path) -> Option<Arc<Info>> {
        let meta = super::beneath(root, info::FILE, |file| fs::symlink_metadata(file));
        let stamp = Stamp::of(&meta.ok()?);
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

    fn files(&self) -> std::sync::MutexGuard<'_, HashMap<PathBuf, (Stamp, Arc<Known>)>> {
        self.files.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn known_already(&self, path: &Path, stamp: Stamp) -> Option<Arc<Known>> {
        let files = self.files();
        let (_, known) = files.get(path).filter(|(held, _)| *held == stamp)?;
        Some(known.clone())
    }

    /// Whether the router has led to `path` before, from an address `written`
    /// like this, and the file may be at hand without waiting.
    pub(super) fn may_have(&self, path: &Path, written: Written) -> bool {
        let led = |(_, known): &(Stamp, Arc<Known>)| known.is_led_to(written);
        let led = self.files().get(path).is_some_and(led);
        led && (self.at_once.can() || self.held.has(path))
    }

    /// `root` is the folder of the site, for a file that a publish puts there.
    fn known(
        &self,
        (root, path): (Option<&Path>, &Path),
        file: &File,
        stamp: Stamp,
    ) -> std::io::Result<Arc<Known>> {
        if let Some(known) = self.known_already(path, stamp) {
            return Ok(known);
        }
        // Asked before the copies are: when it ends in between, they are looked at
        // again with the next request.
        let publishing = root.is_some_and(crate::publish::out_dir::is_unfinished);
        let mut known = Known::read(path, file)?;
        known.settled = !publishing || known.codings.len() == Coding::ALL.len();
        let known = Arc::new(known);
        if known.settled {
            self.remember(path, stamp, &known);
        }
        Ok(known)
    }

    fn remember(&self, path: &Path, stamp: Stamp, known: &Arc<Known>) {
        let mut files = self.files();
        if files.len() >= MAX_KNOWN {
            files.clear();
        }
        files.insert(path.to_owned(), (stamp, known.clone()));
    }

    #[cfg(test)]
    pub(super) fn forget_known(&self) {
        self.files().clear();
    }
}

impl Known {
    #[cfg(test)]
    pub(super) fn for_test(tag: &str, codings: Vec<Coding>) -> Self {
        Self {
            tag: tag.to_owned(),
            codings,
            settled: true,
            written: Default::default(),
        }
    }

    fn note(&self, written: Option<Written>) {
        use std::sync::atomic::Ordering;
        if let Some(written) = written.filter(|written| !self.is_led_to(*written)) {
            self.written.fetch_or(written as u8, Ordering::Relaxed);
        }
    }

    /// Whether the router has led here from an address `written` like this.
    pub(super) fn is_led_to(&self, written: Written) -> bool {
        use std::sync::atomic::Ordering;
        self.written.load(Ordering::Relaxed) & written as u8 != 0
    }

    /// Each coding is its own representation, so it has its own tag.
    pub(super) fn entity_tag(&self, coding: Option<Coding>) -> HeaderValue {
        let tag = match coding {
            Some(coding) => format!("\"{}-{}\"", self.tag, coding.suffix()),
            None => format!("\"{}\"", self.tag),
        };
        HeaderValue::from_maybe_shared(Bytes::from(tag)).expect("a hash in quotes")
    }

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
        Ok(Self {
            tag,
            codings,
            settled: true,
            written: Default::default(),
        })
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

/// A published file as the folder shows it.
pub(super) struct Found {
    path: PathBuf,
    stamp: Stamp,
    /// How its address was written, if [`super::quick`] may answer the next one
    /// who asks like this.
    written: Option<Written>,
}

impl Found {
    pub(super) fn new(path: PathBuf, meta: &Metadata) -> Self {
        let stamp = Stamp::of(meta);
        Self {
            path,
            stamp,
            written: None,
        }
    }

    /// The router has led somebody who asked for `address` to this file.
    pub(super) fn led_by(mut self, address: &str, root: &Path) -> Self {
        self.written = quick::folder(address)
            .filter(|(rel, _)| self.path == root.join(rel).join("index.html"))
            .map(|(_, written)| written);
        self
    }
}

/// `missing`: it is the 404 page.
pub(super) async fn send(
    state: &AppState,
    found: Found,
    method: &Method,
    headers: &HeaderMap,
    missing: bool,
) -> Response {
    let cache = &state.site_cache;
    let root = &state.public_dir;
    let editor = crate::http::origin_host(&state.origin).unwrap_or_default();
    let written = found.written;
    if let Some((known, coding, body)) = cache.held.get(&found.path, found.stamp, headers) {
        known.note(written);
        // It outlives what is known about files when that got too much, and
        // `quick` looks for it there.
        if cache.known_already(&found.path, found.stamp).is_none() {
            cache.remember(&found.path, found.stamp, &known);
        }
        let at = (root.as_path(), found.path.as_path(), editor);
        let info = cache.info(root);
        let (mut res, etag) = head(info.as_deref(), at, headers, (&known, coding), missing);
        if missing || !none_match(headers, &etag) {
            of_type(&mut res, &found.path, coding);
            res.headers_mut()
                .insert(header::CONTENT_LENGTH, body.len().into());
            if method != Method::HEAD {
                *res.body_mut() = body.into();
            }
        } else {
            *res.status_mut() = StatusCode::NOT_MODIFIED;
        }
        return res;
    }
    let open = {
        let (cache, root) = (cache.clone(), root.clone());
        let (method, headers) = (method.clone(), headers.clone());
        let editor = editor.to_owned();
        move || {
            let at = (root.as_path(), found.path.as_path(), editor.as_str());
            opened(&cache, at, (&method, &headers, written), missing)
        }
    };
    match tokio::task::spawn_blocking(open).await {
        Ok(Ok((res, first))) => {
            if first {
                tokio::spawn(held::rest(Arc::downgrade(cache)));
            }
            res
        }
        Ok(Err(e)) if e.kind() == std::io::ErrorKind::NotFound => {
            ApiError::not_found().into_response()
        }
        _ => ApiError::internal().into_response(),
    }
}

/// The page at `path`, which looked like `stamp` a moment ago and is read again,
/// if that takes no waiting. See [`super::at_once`].
pub(super) fn read_again(
    cache: &Arc<Cache>,
    (root, path): (&Path, &Path),
    stamp: Stamp,
    asked: &HeaderMap,
) -> Option<Page> {
    let known = cache.known_already(path, stamp)?;
    let coding = negotiate(asked, &known.codings);
    let (bytes, _) = match coding {
        Some(coding) => cache.at_once.read(root, &beside(path, coding))?,
        None => cache
            .at_once
            .read(root, path)
            .filter(|(_, read)| *read == stamp)?,
    };
    // A publish in between may have put a copy of the new page beside the old
    // one. The folder still showing the old one says it did not.
    let now = fs::symlink_metadata(path).ok()?;
    if Stamp::of(&now) != stamp {
        return None;
    }
    let hold = || cache.held.put(path, stamp, &known, coding, bytes.clone());
    if !cache.for_one && hold() {
        tokio::spawn(held::rest(Arc::downgrade(cache)));
    }
    Some((known, coding, bytes))
}

/// The answer from the file itself. Also whether something is held since then.
fn opened(
    cache: &Cache,
    at @ (root, path, _): (&Path, &Path, &str),
    (method, asked, written): (&Method, &HeaderMap, Option<Written>),
    missing: bool,
) -> std::io::Result<(Response, bool)> {
    // A link in the way may lead out of the site.
    let real = super::confirm_under(root, path).ok_or(std::io::ErrorKind::NotFound)?;
    let mut file = File::open(&real)?;
    let meta = file.metadata()?;
    let stamp = Stamp::of(&meta);
    let known = cache.known((Some(root), path), &file, stamp)?;
    known.note(written);
    let mut len = meta.len();
    let mut coding = negotiate(asked, &known.codings);
    if let Some(wanted) = coding {
        match File::open(beside(&real, wanted)).and_then(|f| Ok((f.metadata()?.len(), f))) {
            Ok((n, packed)) => (len, file) = (n, packed),
            Err(_) => coding = None,
        }
    }
    let info = cache.info(root);
    let (mut res, etag) = head(info.as_deref(), at, asked, (&known, coding), missing);
    if !missing && none_match(asked, &etag) {
        *res.status_mut() = StatusCode::NOT_MODIFIED;
        return Ok((res, false));
    }
    of_type(&mut res, path, coding);
    let mut span = range::Span::Whole;
    let whole = compressible(path) || missing;
    if whole {
        res.headers_mut().insert(header::CONTENT_LENGTH, len.into());
    } else {
        if method == Method::GET {
            span = range::requested(asked, &etag, len);
        }
        span.write_headers(len, res.headers_mut());
        *res.status_mut() = span.status();
    }
    if method == Method::HEAD {
        return Ok((res, false));
    }
    let content = Content::of(file, span, len)?;
    let mut first = false;
    let hold = whole && known.settled && !cache.for_one;
    if let (Content::Read(bytes), true) = (&content, hold) {
        // A publish in between may have put a copy of the new page beside the
        // old one. The folder still showing the old one says it did not.
        if fs::symlink_metadata(path).is_ok_and(|now| Stamp::of(&now) == stamp) {
            first = cache.held.put(path, stamp, &known, coding, bytes.clone());
        }
    }
    *res.body_mut() = content.body();
    Ok((res, first))
}

/// What every answer about a file says, 304 too. Returns its entity tag. `at`
/// are the folder, the file and the host with the editor.
pub(super) fn head(
    info: Option<&Info>,
    (root, path, editor): (&Path, &Path, &str),
    asked: &HeaderMap,
    (known, coding): (&Known, Option<Coding>),
    missing: bool,
) -> (Response, String) {
    let host = asked.get(header::HOST).and_then(|h| h.to_str().ok());
    let mut res = Response::new(Body::empty());
    if missing {
        *res.status_mut() = StatusCode::NOT_FOUND;
    }
    let headers = res.headers_mut();
    let rel = path.strip_prefix(root).ok();
    let framed = info.as_ref().filter(|info| !info.framed.is_empty());
    let framed = framed.and_then(|info| info.framed.get(&name_of(rel?)?));
    let policy = match framed.and_then(|policy| HeaderValue::from_str(policy).ok()) {
        Some(policy) => {
            headers.insert(
                header::X_FRAME_OPTIONS,
                HeaderValue::from_static("SAMEORIGIN"),
            );
            policy
        }
        None => Info::policy(info, host, editor),
    };
    headers.insert(header::CONTENT_SECURITY_POLICY, policy);
    headers.insert(header::REFERRER_POLICY, REFERRER);
    headers.insert(COOP, COOP_PUBLIC);
    if info.is_some_and(|info| info.position) {
        let allowed = HeaderValue::from_static(crate::http::permissions(true));
        headers.insert(HeaderName::from_static("permissions-policy"), allowed);
    }
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(if missing {
            "no-cache"
        } else {
            cache_control(path.strip_prefix(root).unwrap_or(path))
        }),
    );
    if compressible(path) {
        headers.insert(header::VARY, HeaderValue::from_static("Accept-Encoding"));
    }
    // Each coding is its own representation, so it has its own tag.
    let etag = match coding {
        Some(coding) => format!("\"{}-{}\"", known.tag, coding.suffix()),
        None => format!("\"{}\"", known.tag),
    };
    if !missing {
        if let Ok(value) = HeaderValue::from_str(&etag) {
            headers.insert(header::ETAG, value);
        }
    }
    (res, etag)
}

pub(super) fn of_type(res: &mut Response, path: &Path, coding: Option<Coding>) {
    let headers = res.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(content_type(path)),
    );
    if let Some(coding) = coding {
        headers.insert(
            header::CONTENT_ENCODING,
            HeaderValue::from_static(coding.token()),
        );
    }
}

/// The compressed copy of a published file, if the client takes one. Media
/// is served from the library, which keeps no copies of its own.
pub(crate) async fn copy_of(
    cache: Arc<Cache>,
    path: PathBuf,
    headers: &HeaderMap,
) -> Option<(Coding, Content, u64)> {
    let wanted = headers.clone();
    let copied = move || {
        let file = File::open(&path).ok()?;
        let known = cache
            .known((None, &path), &file, Stamp::of(&file.metadata().ok()?))
            .ok()?;
        let coding = negotiate(&wanted, &known.codings)?;
        let copy = File::open(beside(&path, coding)).ok()?;
        let len = copy.metadata().ok()?.len();
        let content = Content::of(copy, range::Span::Whole, len).ok()?;
        Some((coding, content, len))
    };
    tokio::task::spawn_blocking(copied).await.ok()?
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

/// A file of the site as the list of them names it: with `/` on every system.
fn name_of(rel: &Path) -> Option<String> {
    let part = |part: Component<'_>| match part {
        Component::Normal(part) => part.to_str().map(str::to_owned),
        _ => None,
    };
    let parts: Option<Vec<String>> = rel.components().map(part).collect();
    parts.map(|parts| parts.join("/"))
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
    fn a_file_has_the_same_name_on_every_system() {
        let rel: PathBuf = ["embeds", "form-1", "index.html"].iter().collect();
        assert_eq!(name_of(&rel).as_deref(), Some("embeds/form-1/index.html"));
        assert_eq!(name_of(Path::new("../index.html")), None);
    }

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
