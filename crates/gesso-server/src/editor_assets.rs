//! Embedded editor UI served at `/editor`.
//!
//! Assets are staged in `build.rs` from `editor/dist`, or a placeholder when
//! that folder is missing so `cargo build` never runs Node.
//!
//! Another language is a folder in there with the files that differ, such as
//! `pt-BR/assets/home.js`. What it lacks is the same in English. Which one a
//! browser gets at `/editor/` says the cookie that the editor sets when somebody
//! chooses a language, and until then what the browser asks for.
//!
//! The page at `/editor/` names everything the screen of its address needs, so a
//! browser asks for all of it at once. The build of the editor writes down what
//! that is (`editor/plugins/screens.ts`).

use crate::http::encoding::{compress, negotiate, none_match, Coding};
use crate::http::ApiError;
use axum::body::Body;
use axum::extract::RawQuery;
use axum::http::header::{self, HeaderMap, HeaderValue};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::get;
use axum::Router;
use rust_embed::Embed;
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write;
use std::io::Read;
use std::sync::LazyLock;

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

async fn index(RawQuery(query): RawQuery, headers: HeaderMap) -> Response {
    page(query.as_deref().unwrap_or_default(), &headers)
}

/// The page of the editor for the address behind `?`.
fn page(query: &str, headers: &HeaderMap) -> Response {
    let folder = language(headers).map_or_else(String::new, |language| format!("{language}/"));
    let path = format!("{folder}index.html");
    let mut res = match VERSIONS.get(&folder) {
        Some(versions) => {
            let links = Address::of(query, headers).links(&folder);
            with_links(&path, versions, &links, headers)
        }
        // A program without a build of the editor.
        None => serve(&path, headers, None),
    };
    res.headers_mut().append(
        header::VARY,
        HeaderValue::from_static("Cookie, Accept-Language"),
    );
    res
}

/// What a build lists for one screen: whole addresses of files and questions.
#[derive(serde::Deserialize)]
struct Screen {
    scripts: Vec<String>,
    styles: Vec<String>,
    font: String,
    /// `{id}` stands for the page or the entry of the address.
    asks: Vec<String>,
}

/// The screen that an address opens, as far as the server can tell.
struct Address {
    screen: String,
    id: String,
}

impl Address {
    /// The same order as in `App.tsx` and `tabOf` of the editor. Being wrong costs
    /// a few files, never the right screen. A cookie is no proof that somebody is
    /// signed in, and nothing here depends on it: what is asked for asks by itself.
    fn of(query: &str, headers: &HeaderMap) -> Self {
        let asked: HashMap<_, _> = url::form_urlencoded::parse(query.as_bytes()).collect();
        let named = |key: &str| asked.get(key).filter(|value| !value.is_empty());
        let of = |screen: &str, id: &str| Self {
            screen: screen.to_owned(),
            id: id.to_owned(),
        };
        // Links with a key, the consent of an app and the way from a page of the site.
        let elsewhere = ["open", "connect", "reset", "support", "sso"];
        if elsewhere.iter().any(|key| asked.contains_key(*key)) {
            return of("", "");
        }
        if crate::auth::session_token(headers).is_none() {
            return of("signin", "");
        }
        for key in ["page", "item"] {
            if let Some(id) = named(key).filter(|id| is_id(id)) {
                return of(key, id);
            }
        }
        let around = [
            "request", "change", "release", "panel", "new", "page", "item",
        ];
        if around.iter().any(|key| asked.contains_key(*key)) {
            return of("other", "");
        }
        if named("collection").is_some() {
            return of("collection", "");
        }
        of(
            &format!("tab:{}", named("tab").map_or("Overview", |tab| tab)),
            "",
        )
    }

    /// Links for the head of the page.
    fn links(&self, folder: &str) -> String {
        let screen = SCREENS
            .get(folder)
            .filter(|_| !self.screen.is_empty())
            .and_then(|all| all.get(&self.screen).or_else(|| all.get("other")));
        let Some(screen) = screen else {
            return String::new();
        };
        let versions = VERSIONS.get(folder);
        let mut links = String::with_capacity(4096);
        let mut link = |rest: &str, href: &str| {
            let _ = write!(links, "<link {rest} href=\"{href}\">");
        };
        // In the order in which they are needed: a line carries six at a time.
        link(
            "rel=\"preload\" as=\"font\" type=\"font/woff2\" crossorigin",
            &screen.font,
        );
        for ask in &screen.asks {
            link(
                "rel=\"preload\" as=\"fetch\" crossorigin",
                &ask.replace("{id}", &self.id),
            );
        }
        for script in &screen.scripts {
            // The same address that the list of versions makes of it.
            let script = versions
                .and_then(|all| all.files.get(script))
                .unwrap_or(script);
            link("rel=\"modulepreload\" crossorigin", script);
        }
        for style in &screen.styles {
            link("rel=\"preload\" as=\"style\"", style);
        }
        links
    }
}

/// Ids are letters and digits, so nothing of an address gets into the page as anything else.
fn is_id(text: &str) -> bool {
    (1..=64).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// The screens by language: the folder, or nothing for English.
static SCREENS: LazyLock<HashMap<String, HashMap<String, Screen>>> = LazyLock::new(|| {
    listed("screens.json")
        .filter_map(|(folder, list)| Some((folder, serde_json::from_slice(&list).ok()?)))
        .collect()
});

/// Files with a name that changes with what is in them.
static KEPT: LazyLock<HashSet<String>> = LazyLock::new(|| {
    listed("kept.json")
        .filter_map(|(_, list)| serde_json::from_slice::<Vec<String>>(&list).ok())
        .flatten()
        .collect()
});

/// The scripts that keep their names, with the version of what is in them behind
/// each. The first page has this list as an import map, so a browser keeps these
/// scripts too, and a new version of the editor has new addresses.
struct Versions {
    /// `/editor/assets/item.js` leads to `/editor/assets/item.js?v=0a1b2c3d`.
    files: BTreeMap<String, String>,
    tag: String,
    policy: HeaderValue,
}

/// By the folder of the language, or nothing for English.
static VERSIONS: LazyLock<HashMap<String, Versions>> = LazyLock::new(|| {
    let folders = listed("screens.json").map(|(folder, _)| folder);
    folders
        .map(|folder| {
            let named = Assets::iter()
                .filter_map(|path| {
                    let path = path.strip_suffix(".br").unwrap_or(&path);
                    let own = path.strip_prefix(&*folder).unwrap_or(path);
                    let script = own.starts_with("assets/") && own.ends_with(".js");
                    (script && !KEPT.contains(own)).then(|| own.to_owned())
                })
                .filter_map(|own| {
                    let path = format!("{folder}{own}");
                    let version = version(&path)?;
                    let from = format!("/editor/{path}");
                    let to = format!("{from}?{version}");
                    Some((from, to))
                });
            let files: BTreeMap<_, _> = named.collect();
            let map = serde_json::json!({ "imports": files }).to_string();
            let versions = Versions {
                files,
                policy: crate::http::editor_policy(&crate::auth::hash_secret(&map)),
                tag: format!("<script type=\"importmap\">{map}</script>"),
            };
            (folder, versions)
        })
        .collect()
});

/// What stands behind `?` for this file as it is now. `path` may be of a language that has it from English.
fn version(path: &str) -> Option<String> {
    let whole = Whole::get(path).or_else(|| Whole::get(plain(path)))?;
    let hash = whole.hash();
    Some(hash[..4].iter().fold("v=".to_owned(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    }))
}

/// One of the lists that each build of the editor writes, with the folder of its language.
fn listed(name: &'static str) -> impl Iterator<Item = (String, Vec<u8>)> {
    Assets::iter().filter_map(move |path| {
        let path = path.strip_suffix(".br").unwrap_or(&path);
        let folder = path.strip_suffix(name)?;
        Some((folder.to_owned(), script(path)?))
    })
}

/// The page with the versions of its scripts and `links` in its head.
fn with_links(path: &str, versions: &Versions, links: &str, req_headers: &HeaderMap) -> Response {
    let Some(page) = script(path).and_then(|page| String::from_utf8(page).ok()) else {
        return ApiError::not_found().into_response();
    };
    // The versions have to be known before the first script is asked for.
    let page = page
        .replacen("<script", &format!("{}<script", versions.tag), 1)
        .replacen("</head>", &format!("{links}</head>"), 1);
    let coding = negotiate(req_headers, &Coding::ALL);
    let etag = etag_for(&crate::auth::hash_secret(&page), coding);
    if none_match(req_headers, etag.to_str().unwrap_or("")) {
        return allowed(
            not_modified_response("index.html", etag, How::PAGE),
            versions,
        );
    }
    let packed = coding.map(|coding| compress(page.as_bytes(), coding, 5));
    match packed.transpose() {
        Ok(packed) => {
            let page = Cow::Owned(packed.unwrap_or_else(|| page.into_bytes()));
            allowed(
                answer("index.html", page, coding, etag, How::PAGE),
                versions,
            )
        }
        Err(e) => {
            tracing::error!("could not pack {path}: {e}");
            ApiError::internal().into_response()
        }
    }
}

fn allowed(mut page: Response, versions: &Versions) -> Response {
    page.headers_mut()
        .insert(header::CONTENT_SECURITY_POLICY, versions.policy.clone());
    page
}

async fn file(
    axum::extract::Path(path): axum::extract::Path<String>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Response {
    let Some(path) = safe_path(&path) else {
        return ApiError::not_found().into_response();
    };
    if path.is_empty() || path.ends_with('/') {
        return page(query.as_deref().unwrap_or_default(), &headers);
    }
    serve(path, &headers, query.as_deref())
}

/// The folder of the language for this browser, or `None` for English.
fn language(headers: &HeaderMap) -> Option<&str> {
    chosen(headers).unwrap_or_else(|| {
        let folders = VERSIONS
            .keys()
            .filter_map(|folder| folder.strip_suffix('/'));
        wished(headers, &folders.collect::<Vec<_>>())
    })
}

/// What somebody chose in the editor. English is a choice too.
fn chosen(headers: &HeaderMap) -> Option<Option<&str>> {
    let wanted = headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .find_map(|part| part.trim().strip_prefix("gesso_language="))?;
    let tag = wanted.len() <= 8 && wanted.bytes().all(|b| b.is_ascii_alphabetic() || b == b'-');
    Some((tag && stored(&format!("{wanted}/index.html"))).then_some(wanted))
}

/// The first language of `Accept-Language` that the editor has, whatever the
/// country: a browser in Portugal gets the Portuguese of Brazil. The same rule as
/// `asked` in `words/speak.ts`.
fn wished<'a>(headers: &HeaderMap, folders: &[&'a str]) -> Option<&'a str> {
    let main = |tag: &str| {
        let tag = tag.split('-').next().unwrap_or_default();
        tag.trim().to_ascii_lowercase()
    };
    let mut best = (0.0, None);
    let values = headers.get_all(header::ACCEPT_LANGUAGE).iter();
    for one in values
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
    {
        let (tag, rest) = one.split_once(';').unwrap_or((one, ""));
        let weight = rest.trim().strip_prefix("q=");
        let weight = weight.map_or(1.0, |q| q.trim().parse::<f32>().unwrap_or(0.0));
        let language = main(tag);
        let folder = folders.iter().find(|folder| main(folder) == language);
        if weight > best.0 && (folder.is_some() || language == "en") {
            best = (weight, folder.copied());
        }
    }
    best.1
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

/// How long a browser keeps an answer, and whether it is a closed canvas.
#[derive(Clone, Copy)]
struct How {
    cache: &'static str,
    closed: bool,
}

impl How {
    const PAGE: Self = Self {
        cache: "no-cache",
        closed: false,
    };
}

fn serve(asked: &str, req_headers: &HeaderMap, query: Option<&str>) -> Response {
    let path = plain(asked);
    let file = if stored(asked) { asked } else { path };
    let Some(whole) = Whole::get(file) else {
        return ApiError::not_found().into_response();
    };
    let how = How {
        cache: cache_control(file, query),
        closed: query == Some(CLOSED),
    };
    let coding = whole.coding(req_headers);
    let etag = etag_for(&whole.hash(), coding);
    if none_match(req_headers, etag.to_str().unwrap_or("")) {
        return not_modified_response(path, etag, how);
    }
    let data = match whole.data(coding) {
        Ok(data) => data,
        Err(e) => {
            tracing::error!("could not unpack {file}: {e}");
            return ApiError::internal().into_response();
        }
    };
    answer(path, data, coding, etag, how)
}

fn answer(
    path: &str,
    data: Cow<'static, [u8]>,
    coding: Option<Coding>,
    etag: HeaderValue,
    how: How,
) -> Response {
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
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(how.cache));
    headers.insert(header::ETAG, etag);
    headers.insert(header::VARY, HeaderValue::from_static("Accept-Encoding"));
    if let Some(coding) = coding {
        let coding = HeaderValue::from_static(coding.token());
        headers.insert(header::CONTENT_ENCODING, coding);
    }
    frame_headers(path, headers, how.closed);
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

fn not_modified_response(path: &str, etag: HeaderValue, how: How) -> Response {
    let mut res = Response::new(Body::empty());
    *res.status_mut() = StatusCode::NOT_MODIFIED;
    let headers = res.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(how.cache));
    headers.insert(header::ETAG, etag);
    headers.insert(header::VARY, HeaderValue::from_static("Accept-Encoding"));
    frame_headers(path, headers, how.closed);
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
    let script = script.or_else(|| Some(b"fetch(`/search-index.json`)".to_vec()));
    let script = script?;
    if folder.is_empty() {
        return Some(script);
    }
    let script = String::from_utf8(script).ok()?;
    let main = "`/search-index.json`";
    debug_assert_eq!(script.matches(main).count(), 1);
    let own = script.replace(main, &format!("`/{folder}/search-index.json`"));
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

/// What the build gave a name of its own for these bytes is kept for good, and so
/// is a script asked for by the version it has. The rest is asked for again, also
/// after an upgrade of the editor.
fn cache_control(path: &str, query: Option<&str>) -> &'static str {
    let own = query.is_some_and(|query| query.starts_with("v="));
    if KEPT.contains(plain(path)) || (own && version(path).as_deref() == query) {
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

    /// Every file, by what the build says and not by what a name looks like.
    #[test]
    fn a_browser_keeps_each_file_whose_name_changes_with_it_and_no_other() {
        assert_eq!(cache_control("assets/future-AbC12345.js", None), "no-cache");
        let mut kept = 0;
        for name in Assets::iter() {
            let name = name.strip_suffix(".br").unwrap_or(&name);
            let path = plain(name);
            let forever = cache_control(name, None) == "public, max-age=31536000, immutable";
            let stem = path.rsplit_once('.').map_or(path, |(stem, _)| stem);
            // Eight characters after a dash. No entry has such a name.
            let hashed = path.starts_with("assets/")
                && stem.len() > 9
                && stem.as_bytes()[stem.len() - 9] == b'-';
            assert_eq!(forever, hashed, "{name}");
            // The others by the version they have, and by no other.
            let version = version(name).unwrap();
            assert!(cache_control(name, Some(&version)).ends_with("immutable"));
            if !forever {
                assert_eq!(cache_control(name, Some("v=00000000")), "no-cache");
            }
            kept += usize::from(forever);
        }
        // The placeholder of a build without the editor has no files.
        assert!(kept > 100 || !stored("screens.json"), "{kept}");
    }

    fn links(address: &str, cookie: &str) -> Vec<String> {
        let mut headers = HeaderMap::new();
        headers.insert(header::COOKIE, cookie.parse().unwrap());
        let links = Address::of(address, &headers).links("");
        links
            .split("href=\"")
            .skip(1)
            .map(|link| link.split('"').next().unwrap().to_owned())
            .collect()
    }

    #[test]
    fn the_first_page_names_what_the_screen_of_its_address_needs() {
        if !stored("screens.json") {
            return;
        }
        let token = format!(
            "{}={}",
            "__Host-gesso_session",
            crate::auth::new_secret().unwrap()
        );
        let has = |links: &[String], what: &str| {
            let versions = |link: &String| link.split('?').next() == Some(what);
            links.iter().any(versions)
        };
        let post = links("item=01ABC", &token);
        for file in ["dashboard", "library", "collections", "item", "richtext"] {
            assert!(has(&post, &format!("/editor/assets/{file}.js")), "{file}");
        }
        assert!(has(&post, "/api/editor/items/01ABC"));
        assert!(!has(&post, "/editor/assets/signin.js"));
        let page = links("page=01ABC&x=1", &token);
        assert!(has(&page, "/editor/assets/canvas.js"));
        assert!(!has(&page, "/editor/assets/dashboard.js"));
        assert!(has(&links("tab=Media", &token), "/editor/assets/media.js"));
        assert!(has(&links("", &token), "/editor/assets/home.js"));
        // Nobody is signed in: neither files of the workspace nor questions about it.
        let out = links("item=01ABC", "");
        assert!(has(&out, "/editor/assets/signin.js"));
        assert!(!out.iter().any(|link| link.starts_with("/api/editor/")));
        // What comes with an address stays out of the page.
        for odd in ["item=%22%3E%3Cscript%3E", "item=..%2Fsites", "tab=%22%3E"] {
            let all = links(odd, &token).concat();
            assert!(!all.contains("script>") && !all.contains(".."), "{all}");
        }
        assert!(links("reset=1", &token).is_empty());
        // Every file is there, in every language.
        for (folder, screens) in SCREENS.iter() {
            for screen in screens.values() {
                for file in screen.scripts.iter().chain(&screen.styles) {
                    let file = file.strip_prefix("/editor/").unwrap();
                    assert!(stored(file) || stored(plain(file)), "{folder}: {file}");
                }
            }
        }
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

    /// Nothing else runs inline: the policy has the hash of exactly this list.
    #[tokio::test]
    async fn the_versions_of_the_scripts_stand_before_the_first_one() {
        let app = test_app().await;
        let res = app
            .oneshot(Request::get("/editor/").body(Body::empty()).unwrap())
            .await
            .unwrap();
        let csp = res.headers()[header::CONTENT_SECURITY_POLICY].clone();
        let body = axum::body::to_bytes(res.into_body(), 64 * 1024).await;
        let html = String::from_utf8(body.unwrap().to_vec()).unwrap();
        let Some((_, map)) = html.split_once("<script type=\"importmap\">") else {
            assert!(!stored("screens.json"), "{html}");
            return;
        };
        let (map, rest) = map.split_once("</script>").unwrap();
        assert!(rest.contains("<script type=\"module\""));
        let hash = crate::auth::hash_secret(map);
        assert_eq!(csp, crate::http::editor_policy(&hash));
        let map: serde_json::Value = serde_json::from_str(map).unwrap();
        let map = map["imports"].as_object().unwrap();
        assert!(map.len() > 100);
        for (from, to) in map {
            let to = to.as_str().unwrap();
            let (path, version) = to.split_once('?').unwrap();
            assert_eq!(path, from);
            let file = path.strip_prefix("/editor/").unwrap();
            assert!(cache_control(file, Some(version)).ends_with("immutable"));
        }
        // It comes with every screen, so it has a limit too: as much as a small script.
        let packed = compress(html.as_bytes(), Coding::Br, 5).unwrap();
        assert!(packed.len() < 5 * 1024, "{}", packed.len());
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
        assert!(!csp.contains("https:") && !csp.contains("unsafe"), "{csp}");
        // Only the versions of its scripts, when there is a build of the editor.
        let inline = usize::from(stored("screens.json"));
        assert_eq!(csp.matches("'sha256-").count(), inline, "{csp}");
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

    #[test]
    fn a_browser_gets_the_language_it_asks_for_until_somebody_chooses() {
        let asks = |wanted: &str| {
            let mut headers = HeaderMap::new();
            headers.insert(header::ACCEPT_LANGUAGE, wanted.parse().unwrap());
            wished(&headers, &["es", "pt-BR"])
        };
        for (wanted, folder) in [
            ("pt-BR,pt;q=0.9,en-US;q=0.8,en;q=0.7", Some("pt-BR")),
            ("pt-PT", Some("pt-BR")),
            ("ES-mx, en;q=0.5", Some("es")),
            ("de-DE,de;q=0.9,es;q=0.6,en;q=0.4", Some("es")),
            ("en-GB,en;q=0.9,pt;q=0.8", None),
            ("en;q=0.3, pt;q=0.8", Some("pt-BR")),
            ("pt;q=0, en", None),
            ("de", None),
            ("*", None),
            ("", None),
            ("pt;q=wrong", None),
        ] {
            assert_eq!(asks(wanted), folder, "{wanted}");
        }
        assert_eq!(wished(&HeaderMap::new(), &["es"]), None);

        if !has_languages() {
            return;
        }
        let of = |cookie: &str| {
            let mut headers = HeaderMap::new();
            headers.insert(header::ACCEPT_LANGUAGE, "es".parse().unwrap());
            headers.insert(header::COOKIE, cookie.parse().unwrap());
            language(&headers).map(str::to_owned)
        };
        assert_eq!(of("a=b").as_deref(), Some("es"));
        assert_eq!(of("gesso_language=pt-BR").as_deref(), Some("pt-BR"));
        // English is a choice too, and lasts.
        assert_eq!(of("gesso_language=en"), None);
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
