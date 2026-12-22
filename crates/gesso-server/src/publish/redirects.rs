//! Old addresses of published pages: the 301s that follow a renamed page.
//!
//! Two sources: the hops recorded when a published page changes its slug, and
//! the old paths an editor lists in the SEO panel. Both become one map from
//! old slug to the page that answers for it now, with chains collapsed to a
//! single hop and loops dropped. It is written three ways: an HTML page at the
//! old path for hosts without redirect rules, `_redirects` for Netlify and
//! Cloudflare Pages, and [`redirect`] for Gesso's own server, which reads that
//! same `_redirects` file so it can never disagree with the published site.

use super::out_dir::Stamp;
use super::PublishError;
use axum::http::header::{self, HeaderValue};
use axum::http::{StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use gesso_db::redirects::Redirect;
use gesso_render::{render_redirect_html, render_redirect_rules};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::{Arc, Mutex};

pub(crate) const RULES: &str = "_redirects";
/// Old paths one page may list.
const MAX_ALIASES: usize = 25;

/// The old paths listed in a page's SEO settings.
pub(super) fn aliases(
    slug: &str,
    seo: &serde_json::Map<String, Value>,
) -> Result<Vec<String>, PublishError> {
    let Some(raw) = seo.get("gesso_redirects") else {
        return Ok(Vec::new());
    };
    raw.as_array()
        .filter(|list| list.len() <= MAX_ALIASES)
        .and_then(|list| {
            list.iter()
                .map(|v| v.as_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()
        })
        .ok_or_else(|| PublishError::Redirect(slug.to_owned()))
}

/// Old slug → slug of a live page. `pages` pairs each live slug with the old
/// paths it lists.
pub(super) fn resolve<'a>(
    pages: impl Iterator<Item = (&'a str, &'a [String])> + Clone,
    hops: &[Redirect],
) -> Result<BTreeMap<String, String>, PublishError> {
    let live: BTreeSet<&str> = pages.clone().map(|(slug, _)| slug).collect();
    let mut out = BTreeMap::new();
    for (slug, aliases) in pages {
        for alias in aliases {
            if alias.is_empty()
                || !super::is_publishable_slug(alias)
                || live.contains(alias.as_str())
                || out.insert(alias.clone(), slug.to_owned()).is_some()
            {
                return Err(PublishError::Redirect(alias.clone()));
            }
        }
    }
    let next: HashMap<&str, &str> = hops
        .iter()
        .map(|h| (h.from_slug.as_str(), h.to_slug.as_str()))
        .collect();
    for from in next.keys() {
        if live.contains(from) || out.contains_key(*from) || !super::is_publishable_slug(from) {
            continue;
        }
        if let Some(target) = follow(from, &next, &live) {
            out.insert((*from).to_owned(), target.to_owned());
        }
    }
    Ok(out)
}

/// The live page at the end of a chain; `None` when it ends nowhere or loops.
fn follow<'a>(
    from: &'a str,
    next: &HashMap<&'a str, &'a str>,
    live: &BTreeSet<&'a str>,
) -> Option<&'a str> {
    let mut seen = BTreeSet::from([from]);
    let mut at = *next.get(from)?;
    while !live.contains(at) {
        if !seen.insert(at) {
            return None;
        }
        at = *next.get(at)?;
    }
    Some(at)
}

fn path_of(slug: &str) -> String {
    if slug.is_empty() {
        "/".into()
    } else {
        format!("/{slug}/")
    }
}

/// The files that carry `redirects`: one HTML page per old path plus the rules.
pub(super) fn files(redirects: &BTreeMap<String, String>) -> Vec<(String, String)> {
    if redirects.is_empty() {
        return Vec::new();
    }
    let targets: Vec<(&str, String)> = redirects
        .iter()
        .map(|(from, to)| (from.as_str(), path_of(to)))
        .collect();
    let mut out: Vec<(String, String)> = targets
        .iter()
        .map(|(from, target)| {
            let file = if from.is_empty() {
                "index.html".into()
            } else {
                format!("{from}/index.html")
            };
            (file, render_redirect_html(target))
        })
        .collect();
    let rules = render_redirect_rules(targets.iter().map(|(from, to)| (*from, to.as_str())));
    out.push((RULES.into(), rules));
    out
}

type Rules = HashMap<String, (StatusCode, HeaderValue)>;

/// Parsed `_redirects` of the live site, reread when the file changes.
#[derive(Default)]
pub(crate) struct RuleCache(Mutex<Option<(Stamp, Arc<Rules>)>>);

impl RuleCache {
    fn rules(&self, public_dir: &Path) -> Option<Arc<Rules>> {
        let file = public_dir.join(RULES);
        let stamp = Stamp::of(&file)?;
        let mut cached = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, rules)) = cached.as_ref().filter(|(s, _)| *s == stamp) {
            return Some(rules.clone());
        }
        let rules = Arc::new(parse(&std::fs::read_to_string(file).ok()?));
        *cached = Some((stamp, rules.clone()));
        Some(rules)
    }
}

/// Only what [`files`] writes: `from to status[!]`, both paths root-relative.
fn parse(body: &str) -> Rules {
    let mut rules = Rules::new();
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
        if !to.starts_with('/') || to.starts_with("//") || from == to {
            continue;
        }
        if let Ok(to) = HeaderValue::from_str(to) {
            rules.entry(from.to_owned()).or_insert((status, to));
        }
    }
    rules
}

/// The redirect for an old address of the live site, keeping its query string.
pub(crate) fn redirect(cache: &RuleCache, public_dir: &Path, uri: &Uri) -> Option<Response> {
    let rules = cache.rules(public_dir)?;
    let (status, target) = rules.get(uri.path())?;
    let location = match uri.query() {
        Some(q) => HeaderValue::from_str(&format!("{}?{q}", target.to_str().ok()?)).ok()?,
        None => target.clone(),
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

    fn hop(from: &str, to: &str) -> Redirect {
        Redirect {
            id: String::new(),
            site_id: String::new(),
            from_slug: from.into(),
            to_slug: to.into(),
            page_id: String::new(),
            created_at: 0,
        }
    }

    fn map(live: &[(&str, &[&str])], hops: &[Redirect]) -> Vec<(String, String)> {
        let pages: Vec<(&str, Vec<String>)> = live
            .iter()
            .map(|(s, a)| (*s, a.iter().map(|a| (*a).to_owned()).collect()))
            .collect();
        resolve(pages.iter().map(|(s, a)| (*s, a.as_slice())), hops)
            .unwrap()
            .into_iter()
            .collect()
    }

    fn pair(a: &str, b: &str) -> (String, String) {
        (a.into(), b.into())
    }

    #[test]
    fn chains_collapse_and_loops_or_dead_ends_are_dropped() {
        let hops = [
            hop("a", "b"),
            hop("b", "c"),
            hop("c", "team"),
            hop("x", "y"),
            hop("y", "x"),
            hop("gone", "deleted"),
            hop("team", "a"),
        ];
        assert_eq!(
            map(&[("team", &["old"])], &hops),
            [
                pair("a", "team"),
                pair("b", "team"),
                pair("c", "team"),
                pair("old", "team"),
            ]
        );
    }

    #[test]
    fn a_renamed_home_page_sends_visitors_on_temporarily() {
        let redirects = map(&[("welcome", &[])], &[hop("", "welcome")]);
        assert_eq!(redirects, [pair("", "welcome")]);
        let files = files(&redirects.into_iter().collect());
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
            let pages: Vec<(&str, Vec<String>)> = live
                .iter()
                .map(|(s, a)| (*s, a.iter().map(|a| (*a).to_owned()).collect()))
                .collect();
            assert!(resolve(pages.iter().map(|(s, a)| (*s, a.as_slice())), &[]).is_err());
        }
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
        let redirects = BTreeMap::from([pair("about", "team"), pair("start", "")]);
        for (name, body) in files(&redirects) {
            if name == RULES {
                std::fs::write(dir.path().join(name), body).unwrap();
            }
        }
        assert_eq!(get("/about"), Some((301, "/team/".into())));
        assert_eq!(get("/about/?ref=x"), Some((301, "/team/?ref=x".into())));
        assert_eq!(get("/start/"), Some((301, "/".into())));
        assert_eq!(get("/team/"), None);
        std::fs::write(
            dir.path().join(RULES),
            "/a //evil.test 301!\n/b https://x 301\n",
        )
        .unwrap();
        assert_eq!(get("/a"), None);
        assert_eq!(get("/b"), None);
        assert_eq!(get("/about"), None);
    }
}
