//! Old addresses of the published site: the 301s that follow a renamed page or
//! item, and those that lead from the site a customer had before.
//!
//! Two sources: the table of redirects, and the old paths an editor lists in
//! the SEO panel. Both become one map from old address to the page that answers
//! for it now. It is written four ways, and each host takes what it can:
//!
//! - an HTML page at the old path, for hosts without redirect rules,
//! - `_redirects` for Netlify and Cloudflare Pages, which know paths but not
//!   queries,
//! - `.gesso-redirects.json` with those that ask for a query,
//! - [`redirect`] for Gesso's own server, which reads the last two files so it
//!   can never disagree with the published site.

use super::out_dir::Stamp;
use super::PublishError;
use crate::site::beneath;
use axum::http::header::{self, HeaderValue};
use axum::http::{StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use gesso_core::content::address::{self, url_path, Source};
use gesso_db::redirects::Redirect;
use gesso_db::DbError;
use gesso_render::{render_redirect_html, render_redirect_rules};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex};

pub(crate) const RULES: &str = "_redirects";
/// `[[path, query, target], …]`, read by Gesso only.
pub(super) const QUERIES: &str = ".gesso-redirects.json";
/// Old paths one page may list.
pub(crate) const MAX_ALIASES: usize = 25;

/// Old address → path of a live page, without the outer slashes.
pub(super) type Map = BTreeMap<Source, String>;

/// The old paths listed in a page's SEO settings.
pub(super) fn aliases(
    slug: &str,
    seo: &serde_json::Map<String, Value>,
) -> Result<Vec<String>, PublishError> {
    match seo.get("gesso_redirects") {
        Some(raw) => listed(slug, raw),
        None => Ok(Vec::new()),
    }
}

fn listed(slug: &str, raw: &Value) -> Result<Vec<String>, PublishError> {
    raw.as_array()
        .filter(|list| list.len() <= MAX_ALIASES)
        .and_then(|list| {
            list.iter()
                .map(|v| v.as_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()
        })
        .ok_or_else(|| PublishError::Redirect(slug.to_owned()))
}

/// The front page can move, but nobody can write it down as a source.
fn stored_source(text: &str) -> Option<Source> {
    match text {
        "" => Source::of("", None),
        text => Source::parse(text).ok(),
    }
}

/// Join the old paths that `pages` list with the stored redirects. `live`
/// holds every path of the new site; nothing leads away from one of them, and
/// a redirect to anything else is left out.
pub(super) fn resolve<'a>(
    pages: impl Iterator<Item = (&'a str, &'a [String])>,
    stored: &[Redirect],
    live: &HashSet<&str>,
) -> Result<Map, PublishError> {
    let stored = stored.iter();
    let stored = stored.map(|redirect| (redirect.source.as_str(), redirect.to.as_deref()));
    resolve_each(pages, stored, live)
}

fn resolve_each<'a, 'b>(
    pages: impl Iterator<Item = (&'a str, &'a [String])>,
    stored: impl Iterator<Item = (&'b str, Option<&'b str>)>,
    live: &HashSet<&str>,
) -> Result<Map, PublishError> {
    let hides = |source: &Source| source.hides().is_some_and(|path| live.contains(path));
    let mut out = Map::new();
    for (slug, aliases) in pages {
        for alias in aliases {
            let source = Source::parse(alias)
                .ok()
                .filter(|source| !hides(source))
                .ok_or_else(|| PublishError::Redirect(alias.clone()))?;
            if out.insert(source, slug.to_owned()).is_some() {
                return Err(PublishError::Redirect(alias.clone()));
            }
        }
    }
    for (source, to) in stored {
        let Some(to) = to.filter(|to| live.contains(to)) else {
            continue;
        };
        if let Some(source) = stored_source(source).filter(|source| !hides(source)) {
            out.entry(source).or_insert_with(|| to.to_owned());
        }
    }
    Ok(out)
}

/// Every old address of a site as it is now, and the page that answers for it, for
/// somebody who knows where everything is: `live` has the address of each page and
/// item by its id. `more` are other paths that answer.
pub(super) async fn load(
    pool: &sqlx::SqlitePool,
    site_id: &str,
    live: HashMap<String, String>,
    more: Vec<String>,
) -> Result<Map, PublishError> {
    let mut pages = Vec::new();
    for (slug, raw) in gesso_db::published::aliases_by_page(pool, site_id).await? {
        let raw = raw.as_deref().map(serde_json::from_str::<Value>);
        let raw = raw.transpose().map_err(DbError::from)?;
        let aliases = raw.map_or(Ok(Vec::new()), |raw| listed(&slug, &raw))?;
        pages.push((slug, aliases));
    }
    let stored = gesso_db::redirects::all_stored(pool, site_id).await?;
    super::blocking(move || {
        let stored = stored.iter().map(|one| {
            let to = match &one.target_id {
                Some(id) => live.get(id),
                None => one.path.as_ref(),
            };
            (one.source.as_str(), to.map(String::as_str))
        });
        let paths = live.values().chain(&more).map(String::as_str);
        let paths: HashSet<&str> = paths.collect();
        let pages = pages.iter().map(|(s, a)| (s.as_str(), a.as_slice()));
        resolve_each(pages, stored, &paths)
    })
    .await
}

/// Files and folders of the new site by their name in small letters, so that
/// it comes out the same on a disk that ignores capitals.
#[derive(Default)]
struct Names(HashMap<String, (String, bool)>);

impl Names {
    /// Whether a file can be at `rel`. If so its name is taken.
    fn take(&mut self, rel: &str) -> bool {
        let folders = rel.match_indices('/').map(|(at, _)| (&rel[..at], true));
        let parts: Vec<(&str, bool)> = folders.chain([(rel, false)]).collect();
        let fits = parts.iter().all(|(name, folder)| {
            let known = self.0.get(&name.to_lowercase());
            known.is_none_or(|(exact, is)| exact == name && *is && *folder)
        });
        if fits {
            for (name, folder) in parts {
                let entry = (name.to_owned(), folder);
                self.0.insert(name.to_lowercase(), entry);
            }
        }
        fits
    }
}

/// The address that [`Source::text`] wrote.
pub(super) fn source_of(text: &str) -> Option<Source> {
    match text.split_once('?') {
        Some((path, query)) => Source::of(path, Some(query)),
        None => Source::of(text, None),
    }
}

/// Where an HTML page can stand in for a redirect rule.
pub(super) fn page_at(source: &Source) -> Option<String> {
    if source.query().is_some() {
        return None;
    }
    let path = source.path();
    let safe = |segment: &str| {
        !segment.starts_with('.')
            && !segment.ends_with('.')
            && segment
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    };
    if path.is_empty() {
        return Some("index.html".into());
    }
    let lower = path.to_ascii_lowercase();
    let reserved = address::reserved_name(&lower)
        .is_some_and(|name| name != "index" && name != address::PAGINATION);
    if reserved || !path.split('/').all(safe) {
        return None;
    }
    match extension(path) {
        Some("html" | "htm") => Some(path.to_owned()),
        // Hosts pick the type of a file by its ending, so `x.php` would be
        // downloaded instead of shown.
        Some(_) => None,
        None => Some(format!("{path}/index.html")),
    }
}

/// The ending of a file name. `v1.2` has none.
fn extension(path: &str) -> Option<&str> {
    let (_, name) = path.rsplit_once('/').unwrap_or(("", path));
    let (_, ext) = name.rsplit_once('.')?;
    ext.bytes().any(|b| b.is_ascii_alphabetic()).then_some(ext)
}

/// Which redirects a host without rules can follow, as the file that does it.
fn stand_ins<'a>(redirects: &'a Map, live: &HashSet<&str>) -> Vec<(&'a Source, String)> {
    let mut names = Names::default();
    for slug in live {
        names.take(&super::steps::page_file(slug));
    }
    names.take("404.html");
    redirects
        .keys()
        .filter_map(|source| Some((source, page_at(source)?)))
        .filter(|(_, file)| names.take(file))
        .collect()
}

/// The files that carry `redirects`: HTML pages at old paths, and the rules.
pub(super) fn files(redirects: &Map, live: &HashSet<&str>) -> Vec<(String, String)> {
    let all = files_but(redirects, live, |_| false).into_iter();
    all.filter_map(|(file, text)| Some((file, text?))).collect()
}

/// [`files`], without the text of the pages that are `known`. Those are most of
/// them when only a few addresses changed.
pub(super) fn files_but(
    redirects: &Map,
    live: &HashSet<&str>,
    known: impl Fn(&str) -> bool,
) -> Vec<(String, Option<String>)> {
    if redirects.is_empty() {
        return Vec::new();
    }
    let text = |source: &Source| render_redirect_html(&url_path(&redirects[source]));
    let mut out: Vec<(String, Option<String>)> = stand_ins(redirects, live)
        .into_iter()
        .map(|(source, file)| {
            let text = (!known(&file)).then(|| text(source));
            (file, text)
        })
        .collect();
    let mut rules = String::new();
    let mut queries = Vec::new();
    for (source, to) in redirects {
        let target = url_path(to);
        if let Some(query) = source.query() {
            queries.push([source.path(), query, &target].map(str::to_owned));
        } else {
            // `:name` is a placeholder in these files.
            let from = source.encoded_path().replace(':', "%3A");
            if extension(source.path()).is_some() {
                rules.push_str(&format!("{from} {target} 301!\n"));
            } else {
                rules.push_str(&render_redirect_rules([(&from[1..], target.as_str())]));
            }
        }
    }
    if !rules.is_empty() {
        out.push((RULES.into(), Some(rules)));
    }
    if !queries.is_empty() {
        let list = serde_json::json!(queries).to_string();
        out.push((QUERIES.into(), Some(list)));
    }
    out
}

/// One redirect of the site, and what a host needs to follow it.
pub(crate) struct Old {
    pub source: Source,
    /// Line of `_redirects` that has it, from 1. A query cannot be in there.
    pub line: Option<usize>,
    /// It works on hosts that only have files.
    pub file: bool,
}

/// Every redirect of a site with these pages. Without those in the way of each
/// other, which publishing refuses.
pub(crate) fn redirects_of(
    pages: &[(String, Vec<String>)],
    stored: &[Redirect],
    live: &HashSet<&str>,
) -> Vec<Old> {
    let pages = pages.iter().map(|(s, a)| (s.as_str(), a.as_slice()));
    let redirects = resolve(pages, stored, live)
        .or_else(|_| resolve(std::iter::empty(), stored, live))
        .unwrap_or_default();
    let files: HashSet<&Source> = stand_ins(&redirects, live)
        .into_iter()
        .map(|(source, _)| source)
        .collect();
    let mut lines = 0;
    redirects
        .keys()
        .map(|source| {
            let line = source.query().is_none().then(|| {
                lines += match source.path() {
                    "" => 1,
                    path if extension(path).is_some() => 1,
                    _ => 2,
                };
                lines
            });
            Old {
                line,
                file: files.contains(source),
                source: source.clone(),
            }
        })
        .collect()
}

/// Whether hosts of these kinds follow any of these old addresses, whatever
/// pages the site has. If not, only [`redirects_of`] can tell.
pub(crate) fn all_follow(kinds: &[&str], old: &[String]) -> bool {
    let last = old.len() * 2;
    old.iter()
        .filter_map(|old| stored_source(old))
        .all(|source| {
            let old = Old {
                line: source.query().is_none().then_some(last),
                file: false,
                source,
            };
            kinds.iter().all(|kind| crate::deploy::follows(kind, &old))
        })
}

#[derive(Default)]
struct Rules {
    paths: HashMap<String, (StatusCode, HeaderValue)>,
    /// The key of `paths` for a path in small letters.
    lower: HashMap<String, String>,
    queries: HashMap<Source, HeaderValue>,
}

/// Stamps of the files and what they say.
type Read = ([Option<Stamp>; 2], Arc<Rules>);

/// Parsed redirects of the live site, reread when a file changes.
#[derive(Default)]
pub(crate) struct RuleCache(Mutex<Option<Read>>);

impl RuleCache {
    fn rules(&self, public_dir: &Path) -> Option<Arc<Rules>> {
        let stamps = [RULES, QUERIES].map(|name| beneath(public_dir, name, Stamp::of));
        if stamps == [None, None] {
            return None;
        }
        let mut cached = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, rules)) = cached.as_ref().filter(|(s, _)| *s == stamps) {
            return Some(rules.clone());
        }
        let [rules, queries] = [RULES, QUERIES]
            .map(|name| std::fs::read_to_string(public_dir.join(name)).unwrap_or_default());
        let rules = Arc::new(parse(&rules, &queries));
        *cached = Some((stamps, rules.clone()));
        Some(rules)
    }
}

/// A path of this site that a redirect may lead to.
fn target(to: &str) -> Option<HeaderValue> {
    let local = to.starts_with('/') && !to.starts_with("//");
    HeaderValue::from_str(to).ok().filter(|_| local)
}

/// Only what [`files`] writes: `from to status[!]`, both paths root-relative.
fn parse(body: &str, queries: &str) -> Rules {
    let mut rules = Rules::default();
    for line in body.lines() {
        let mut parts = line.split_ascii_whitespace();
        let (Some(from), Some(to), Some(status)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let status = match status.trim_end_matches('!') {
            "301" => StatusCode::MOVED_PERMANENTLY,
            "302" => StatusCode::FOUND,
            _ => continue,
        };
        let Some((from, target)) = Source::of(from, None).zip(target(to)) else {
            continue;
        };
        let from = from.path();
        if from == to.trim_matches('/') {
            continue;
        }
        rules
            .lower
            .entry(from.to_lowercase())
            .or_insert_with(|| from.to_owned());
        rules
            .paths
            .entry(from.to_owned())
            .or_insert((status, target));
    }
    let list: Vec<[String; 3]> = serde_json::from_str(queries).unwrap_or_default();
    for [path, query, to] in list {
        if let Some((source, target)) = Source::of(&path, Some(&query)).zip(target(&to)) {
            rules.queries.insert(source, target);
        }
    }
    rules
}

/// Whether the site has a page or a file at exactly this path, capitals
/// included, also on a disk that takes no notice of them.
fn is_there(public_dir: &Path, path: &str) -> bool {
    let plain = |name: &str| !name.is_empty() && !name.starts_with('.') && !name.contains('\\');
    let page = super::steps::page_file(path);
    path.split('/').all(plain)
        && [path, &page].iter().any(|rel| {
            let file = public_dir.join(rel);
            let is_file = std::fs::symlink_metadata(&file).is_ok_and(|file| file.is_file());
            is_file && super::out_dir::is_spelled(public_dir, rel)
        })
}

/// Whether [`redirect`] could have something for `path` without a query. It has
/// small letters, needs no decoding, and comes without the outer slashes.
pub(crate) fn may_lead_away(cache: &RuleCache, public_dir: &Path, path: &str) -> bool {
    let rules = cache.rules(public_dir);
    rules.is_some_and(|rules| rules.lower.contains_key(path))
}

/// The redirect for an old address of the live site: one for exactly this path
/// and query, else for the path, else for the path in other capitals if the
/// site has nothing at this one. The query of the request is kept unless it
/// named the page.
pub(crate) fn redirect(cache: &RuleCache, public_dir: &Path, uri: &Uri) -> Option<Response> {
    let rules = cache.rules(public_dir)?;
    let asked = Source::of(uri.path(), uri.query())?;
    let (status, location) = match rules
        .queries
        .get(&asked)
        .filter(|_| asked.query().is_some())
    {
        Some(target) => (StatusCode::MOVED_PERMANENTLY, target.clone()),
        None => {
            let other = || {
                let known = rules.lower.get(&asked.path().to_lowercase())?;
                if is_there(public_dir, asked.path()) {
                    return None;
                }
                rules.paths.get(known)
            };
            let (status, target) = rules.paths.get(asked.path()).or_else(other)?;
            let location = match uri.query() {
                Some(q) => HeaderValue::from_str(&format!("{}?{q}", target.to_str().ok()?)).ok()?,
                None => target.clone(),
            };
            (*status, location)
        }
    };
    let mut res = status.into_response();
    let headers = res.headers_mut();
    headers.insert(header::LOCATION, location);
    // Old names can be given to new pages, so browsers must keep asking.
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=0, must-revalidate"),
    );
    Some(res)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stored(from: &str, to: Option<&str>) -> Redirect {
        Redirect {
            id: String::new(),
            site_id: String::new(),
            source: from.into(),
            target: None,
            to: to.map(str::to_owned),
            created_at: 0,
        }
    }

    fn joined(live: &[(&str, &[&str])], stored: &[Redirect]) -> Result<Map, PublishError> {
        let pages: Vec<(&str, Vec<String>)> = live
            .iter()
            .map(|(s, a)| (*s, a.iter().map(|a| (*a).to_owned()).collect()))
            .collect();
        let live = live.iter().map(|(slug, _)| *slug).collect();
        resolve(pages.iter().map(|(s, a)| (*s, a.as_slice())), stored, &live)
    }

    fn map(live: &[(&str, &[&str])], stored: &[Redirect]) -> Vec<(String, String)> {
        let map = joined(live, stored).unwrap();
        map.into_iter().map(|(s, to)| (s.text(), to)).collect()
    }

    fn pair(a: &str, b: &str) -> (String, String) {
        (a.into(), b.into())
    }

    #[test]
    fn redirects_lead_to_live_pages_and_never_away_from_one() {
        let all = [
            stored("a", Some("team")),
            stored("contact", Some("team")),
            stored("contact/index.html", Some("team")),
            stored("contact?id=1", Some("team")),
            stored("gone", Some("deleted")),
            stored("offline", None),
            stored("old", Some("contact")),
        ];
        assert_eq!(
            map(&[("team", &["old"]), ("contact", &[])], &all),
            [
                pair("a", "team"),
                pair("contact?id=1", "team"),
                pair("old", "team"),
            ]
        );
    }

    #[test]
    fn a_renamed_home_page_sends_visitors_on_temporarily() {
        let redirects = joined(&[("welcome", &[])], &[stored("", Some("welcome"))]).unwrap();
        let files = files(&redirects, &HashSet::from(["welcome"]));
        assert_eq!(files[0].0, "index.html");
        assert_eq!(files[1], pair(RULES, "/ /welcome/ 302!\n"));
    }

    #[test]
    fn conflicting_old_paths_are_refused() {
        for live in [
            &[("a", &["b"][..]), ("b", &[])][..],
            &[("a", &["x"]), ("b", &["x"])],
            &[("a", &["../x"])],
            &[("a", &["media"])],
        ] {
            assert!(joined(live, &[]).is_err());
        }
    }

    #[test]
    fn each_kind_of_host_gets_what_it_can_follow() {
        let live = HashSet::from(["about", "blog/new"]);
        let sources = [
            "2024/03/My_Post.html",
            "About/x",
            "Team",
            "caf\u{e9}",
            "index.php",
            "index.php?id=3",
            "old/post",
            "team",
            "v1.2",
        ];
        let stored: Vec<_> = sources.map(|s| stored(s, Some("blog/new"))).into();
        let redirects = resolve(std::iter::empty(), &stored, &live).unwrap();
        let files = files(&redirects, &live);
        let names: Vec<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(
            names,
            [
                "2024/03/My_Post.html",
                "Team/index.html",
                "old/post/index.html",
                "v1.2/index.html",
                RULES,
                QUERIES,
            ]
        );
        assert_eq!(
            files[4].1,
            "/2024/03/My_Post.html /blog/new/ 301!\n\
             /About/x /blog/new/ 301!\n\
             /About/x/ /blog/new/ 301!\n\
             /Team /blog/new/ 301!\n\
             /Team/ /blog/new/ 301!\n\
             /caf%C3%A9 /blog/new/ 301!\n\
             /caf%C3%A9/ /blog/new/ 301!\n\
             /index.php /blog/new/ 301!\n\
             /old/post /blog/new/ 301!\n\
             /old/post/ /blog/new/ 301!\n\
             /team /blog/new/ 301!\n\
             /team/ /blog/new/ 301!\n\
             /v1.2 /blog/new/ 301!\n\
             /v1.2/ /blog/new/ 301!\n"
        );
        assert_eq!(files[5].1, r#"[["index.php","id=3","/blog/new/"]]"#);
        let old = sources.map(str::to_owned);
        assert!(!all_follow(&["webhook"], &old), "one has a query");
        let plain: Vec<String> = old.into_iter().filter(|old| !old.contains('?')).collect();
        assert!(all_follow(&["webhook", "cloudflare"], &plain));
        assert!(!all_follow(&["webhook", "s3"], &plain));
        let many: Vec<String> = (0..1001).map(|n| format!("old{n}")).collect();
        assert!(all_follow(&["cloudflare"], &many[..1000]));
        assert!(!all_follow(&["cloudflare"], &many));
        assert!(all_follow(&["s3"], &[]));
        let missing: Vec<(String, Option<usize>)> = redirects_of(&[], &stored, &live)
            .into_iter()
            .filter(|old| !old.file)
            .map(|old| (old.source.text(), old.line))
            .collect();
        assert_eq!(
            missing,
            [
                ("About/x".into(), Some(3)),
                ("caf\u{e9}".into(), Some(7)),
                ("index.php".into(), Some(8)),
                ("index.php?id=3".into(), None),
                ("team".into(), Some(12)),
            ]
        );
    }

    #[test]
    fn rules_are_read_back_for_serving() {
        let dir = tempfile::tempdir().unwrap();
        let cache = RuleCache::default();
        let get = |uri: &str| {
            redirect(&cache, dir.path(), &uri.parse().unwrap()).map(|res| {
                let to = res.headers()[header::LOCATION].to_str().unwrap().to_owned();
                (res.status().as_u16(), to)
            })
        };
        assert_eq!(get("/about"), None);
        let live = HashSet::from(["", "team", "docs/setup"]);
        let stored = [
            stored("about", Some("team")),
            stored("start", Some("")),
            stored("?p=12", Some("docs/setup")),
            stored("2024/Caf\u{e9}.html", Some("docs/setup")),
            stored("2024/caf\u{e9}.html", Some("team")),
        ];
        let redirects = resolve(std::iter::empty(), &stored, &live).unwrap();
        for (name, body) in files(&redirects, &live) {
            if [RULES, QUERIES].contains(&name.as_str()) {
                std::fs::write(dir.path().join(name), body).unwrap();
            }
        }
        for (asked, to) in [
            ("/about", "/team/"),
            ("/about/?ref=x", "/team/?ref=x"),
            ("/About", "/team/"),
            ("/start/", "/"),
            ("/?p=12", "/docs/setup/"),
            ("/2024/Caf%C3%A9.html", "/docs/setup/"),
            ("/2024/caf%C3%A9.html", "/team/"),
        ] {
            assert_eq!(get(asked), Some((301, to.into())), "{asked}");
        }
        for asked in ["/team/", "/", "/?p=13", "/?p=12&x=1", "/2024/"] {
            assert_eq!(get(asked), None, "{asked}");
        }
        std::fs::write(
            dir.path().join(RULES),
            "/a //evil.test 301!\n/b https://x 301\n/c /c/ 301\n",
        )
        .unwrap();
        for asked in ["/a", "/b", "/c", "/about"] {
            assert_eq!(get(asked), None, "{asked}");
        }
    }
}
