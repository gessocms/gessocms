//! Owner-supplied `<head>` HTML: meta, link, and allowlisted analytics scripts.
//! Inline JavaScript, event handlers, and unknown tags are dropped.

use crate::analytics::{domain, uuid, AnalyticsProvider, Sources};
use crate::escape::escape_attr_into;
use crate::sanitize::{sanitize_url, UrlKind};

/// Hard cap on stored custom head HTML.
pub const MAX_HEAD_HTML: usize = 8 * 1024;

const META_NAMES: &[&str] = &[
    "author",
    "color-scheme",
    "description",
    "google-site-verification",
    "keywords",
    "msvalidate.01",
    "referrer",
    "robots",
    "theme-color",
    "twitter:card",
    "twitter:description",
    "twitter:image",
    "twitter:title",
];

const META_PROPERTIES: &[&str] = &[
    "fb:app_id",
    "og:description",
    "og:image",
    "og:locale",
    "og:site_name",
    "og:title",
    "og:type",
    "og:url",
];

const LINK_RELS: &[&str] = &[
    "alternate",
    "author",
    "dns-prefetch",
    "me",
    "preconnect",
    "preload",
];

/// Script hosts allowed in head HTML, and the provider whose hosts the page's
/// policy has to open for them. `None` is Ahrefs, which has no setting.
const SCRIPT_HOSTS: &[(&str, Option<AnalyticsProvider>)] = &[
    ("analytics.ahrefs.com", None),
    ("cdn.usefathom.com", Some(AnalyticsProvider::Fathom)),
    ("cloud.umami.is", Some(AnalyticsProvider::Umami)),
    ("gc.zgo.at", Some(AnalyticsProvider::Goatcounter)),
    ("plausible.io", Some(AnalyticsProvider::Plausible)),
    (
        "scripts.simpleanalyticscdn.com",
        Some(AnalyticsProvider::SimpleAnalytics),
    ),
    (
        "static.cloudflareinsights.com",
        Some(AnalyticsProvider::Cloudflare),
    ),
    ("www.google-analytics.com", Some(AnalyticsProvider::Google)),
    ("www.googletagmanager.com", Some(AnalyticsProvider::Google)),
];

const USE_ANALYTICS: &str = "Inline JavaScript is not published. For analytics, add the service under Analytics → Services.";

/// Something the author wrote that will not be published.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RemovedTag {
    /// The start of the tag, as written.
    pub tag: String,
    pub reason: String,
}

/// Checked head HTML: what is kept, what is not, and what the kept scripts
/// have to be allowed to reach.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HeadCheck {
    pub html: String,
    pub removed: Vec<RemovedTag>,
    pub sources: Sources,
    /// It has a script from a host that an owner named.
    pub named: bool,
}

/// Sanitize a custom head fragment. Empty input yields an empty string.
pub fn sanitize_head_html(input: &str) -> Option<String> {
    check_head_html(input).map(|head| head.html)
}

/// Sanitize a custom head fragment and list everything that was left out.
/// `None` when it is too long or has control characters.
pub fn check_head_html(input: &str) -> Option<HeadCheck> {
    check_head_html_with(input, &[])
}

/// The same on a site whose owner lets scripts from `hosts` run on the pages.
pub fn check_head_html_with(input: &str, hosts: &[String]) -> Option<HeadCheck> {
    if input.len() > MAX_HEAD_HTML {
        return None;
    }
    if input
        .chars()
        .any(|c| c.is_control() && c != '\n' && c != '\r' && c != '\t')
    {
        return None;
    }
    let mut head = HeadCheck::default();
    let mut i = 0;
    let bytes = input.as_bytes();
    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        let rest = &input[i..];
        if let Some(comment) = rest.strip_prefix("<!--") {
            match comment.find("-->") {
                Some(end) => i += 4 + end + 3,
                None => {
                    head.remove(
                        rest,
                        "This comment is never closed, so the rest is ignored.",
                    );
                    break;
                }
            }
            continue;
        }
        let Some(end) = find_tag_end(rest) else {
            head.remove(rest, "This tag is never closed.");
            break;
        };
        let whole = &rest[..=end];
        let inner = rest[1..end].trim();
        i += end + 1;
        if inner.starts_with('/') || inner.starts_with('!') || inner.starts_with('?') {
            continue;
        }
        let kept = match tag_name(inner).as_str() {
            "meta" => write_meta(&mut head, inner),
            "link" => write_link(&mut head, inner),
            "script" => {
                // Skip the matching close tag if present; the body is never kept.
                let lower = input[i..].to_ascii_lowercase();
                let mut has_code = false;
                if let Some(close) = lower.find("</script") {
                    has_code = !input[i..i + close].trim().is_empty();
                    if let Some(gt) = input[i + close..].find('>') {
                        i += close + gt + 1;
                    }
                }
                write_script(&mut head, whole, inner, has_code, hosts)
            }
            name @ ("style" | "title" | "noscript" | "template") => {
                // Their content is not markup of its own.
                let lower = input[i..].to_ascii_lowercase();
                if let Some(close) = lower.find(&format!("</{name}")) {
                    i += close;
                }
                Err("This tag is not allowed in head HTML.".into())
            }
            _ => Err("This tag is not allowed in head HTML.".into()),
        };
        if let Err(reason) = kept {
            head.remove(whole, &reason);
        }
    }
    Some(head)
}

type Kept = Result<(), String>;

impl HeadCheck {
    fn remove(&mut self, tag: &str, reason: &str) {
        const SHOWN: usize = 120;
        let mut text = tag.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.chars().count() > SHOWN {
            text = text.chars().take(SHOWN).collect::<String>() + "\u{2026}";
        }
        self.removed.push(RemovedTag {
            tag: text,
            reason: reason.to_owned(),
        });
    }

    fn attr(&mut self, name: &str, value: &str) {
        self.html.push(' ');
        self.html.push_str(name);
        self.html.push_str("=\"");
        escape_attr_into(value, &mut self.html);
        self.html.push('"');
    }
}

fn write_meta(head: &mut HeadCheck, spec: &str) -> Kept {
    let attrs = attrs_of(spec);
    if let Some(cs) = attr(&attrs, "charset") {
        if cs.eq_ignore_ascii_case("utf-8") {
            head.html.push_str("<meta charset=\"utf-8\">");
            return Ok(());
        }
        return Err("Pages are always UTF-8.".into());
    }
    let (kind, key, allowed) = if let Some(n) = attr(&attrs, "name") {
        let key = n.to_ascii_lowercase();
        let ok = META_NAMES.binary_search(&key.as_str()).is_ok() || verification_name(&key);
        ("name", key, ok)
    } else if let Some(p) = attr(&attrs, "property") {
        let key = p.to_ascii_lowercase();
        let ok = META_PROPERTIES.binary_search(&key.as_str()).is_ok();
        ("property", key, ok)
    } else {
        return Err("Only meta tags with a name or property are published.".into());
    };
    if !allowed {
        return Err(format!("The meta {kind} \"{key}\" is not supported."));
    }
    let Some(content) = attr(&attrs, "content").filter(|c| content_ok(c)) else {
        return Err("The content is empty or longer than 512 characters.".into());
    };
    head.html.push_str("<meta");
    head.attr(kind, &key);
    head.attr("content", content);
    head.html.push('>');
    Ok(())
}

fn verification_name(name: &str) -> bool {
    name.ends_with("-verification") || name == "msvalidate.01" || name.starts_with("verify-")
}

fn write_link(head: &mut HeadCheck, spec: &str) -> Kept {
    let attrs = attrs_of(spec);
    let rel = attr(&attrs, "rel")
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if rel == "stylesheet" {
        return Err(
            "Outside stylesheets are not loaded. For fonts, use the web font setting.".into(),
        );
    }
    if LINK_RELS.binary_search(&rel.as_str()).is_err() {
        return Err(format!("Links with rel \"{rel}\" are not supported."));
    }
    let href = attr(&attrs, "href")
        .and_then(|raw| sanitize_url(raw, UrlKind::Resource))
        .filter(|href| {
            href.starts_with("https://") || (href.starts_with('/') && !href.starts_with("//"))
        })
        .ok_or("The address must start with https:// or /.")?;
    head.html.push_str("<link");
    head.attr("rel", &rel);
    head.attr("href", &href);
    for name in ["as", "type", "hreflang", "title"] {
        if let Some(value) = attr(&attrs, name).filter(|v| content_ok(v)) {
            head.attr(name, value);
        }
    }
    if attr(&attrs, "crossorigin").is_some() {
        head.html.push_str(" crossorigin");
    }
    head.html.push('>');
    Ok(())
}

/// A script from a host that an owner named, with what it reads from its tag.
fn write_named(head: &mut HeadCheck, src: &str, attrs: &[(String, String)]) {
    head.named = true;
    head.html.push_str("<script");
    head.attr("src", src);
    for (name, value) in attrs {
        let fits = match name.as_str() {
            "async" | "defer" => {
                head.html.push(' ');
                head.html.push_str(name);
                continue;
            }
            "id" | "integrity" => true,
            "type" => value == "module",
            "crossorigin" => value == "anonymous",
            name => (name.strip_prefix("data-")).is_some_and(|rest| {
                !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            }),
        };
        if fits && content_ok(value) {
            head.attr(name, value);
        }
    }
    head.html.push_str("></script>");
}

fn write_script(
    head: &mut HeadCheck,
    whole: &str,
    spec: &str,
    has_code: bool,
    hosts: &[String],
) -> Kept {
    let attrs = attrs_of(spec);
    let Some(src_raw) = attr(&attrs, "src") else {
        return Err(USE_ANALYTICS.into());
    };
    let url = sanitize_url(src_raw, UrlKind::Resource)
        .filter(|s| s.starts_with("https://"))
        .and_then(|s| url::Url::parse(&s).ok())
        .ok_or("The script address must start with https://.")?;
    let host = url.host_str().unwrap_or("");
    let named = hosts
        .iter()
        .any(|named| crate::outside::covers(named, &[host]));
    if named && url.port().is_none() {
        write_named(head, url.as_str(), &attrs);
        if has_code {
            head.remove(whole, USE_ANALYTICS);
        }
        return Ok(());
    }
    let Some((_, provider)) = SCRIPT_HOSTS
        .iter()
        .find(|(allowed, _)| *allowed == host && url.port().is_none())
    else {
        return Err(format!(
            "{host} is not one of the supported analytics services."
        ));
    };
    if *provider == Some(AnalyticsProvider::Google) && !google_script(host, &url) {
        return Err(
            "Tag Manager containers can load any script, so they are not published.".into(),
        );
    }
    head.html.push_str("<script");
    head.attr("src", url.as_str());
    for name in ["async", "defer"] {
        if attr(&attrs, name).is_some() {
            head.html.push(' ');
            head.html.push_str(name);
        }
    }
    let mut dropped = Vec::new();
    for (name, value) in &attrs {
        if !name.starts_with("data-") {
            continue;
        }
        match data_value(name, value) {
            Some(value) => {
                if name == "data-goatcounter" {
                    if let Ok(url) = url::Url::parse(&value) {
                        let origin = url.origin().ascii_serialization();
                        head.sources.connect.push(origin.clone());
                        head.sources.img.push(origin);
                    }
                }
                head.attr(name, &value);
            }
            None => dropped.push(name.as_str()),
        }
    }
    head.html.push_str("></script>");
    let sources = provider.map_or_else(
        || Sources {
            script: vec!["https://analytics.ahrefs.com".into()],
            connect: vec!["https://analytics.ahrefs.com".into()],
            img: Vec::new(),
        },
        |p| {
            let mut sources = p.sources();
            sources.script = vec![format!("https://{host}")];
            sources
        },
    );
    head.sources.script.extend(sources.script);
    head.sources.connect.extend(sources.connect);
    head.sources.img.extend(sources.img);
    if !dropped.is_empty() {
        let reason = format!(
            "The script is kept, but {} is not supported or not valid.",
            dropped.join(", ")
        );
        head.remove(whole, &reason);
    }
    if has_code {
        head.remove(whole, USE_ANALYTICS);
    }
    Ok(())
}

/// Google serves containers from the same hosts as its tag, under several
/// addresses, so only the plain tags are let through.
fn google_script(host: &str, url: &url::Url) -> bool {
    let path_ok = match url.path() {
        "/gtag/js" => host == "www.googletagmanager.com",
        "/analytics.js" | "/ga.js" => host == "www.google-analytics.com",
        _ => false,
    };
    path_ok
        && url
            .query_pairs()
            .all(|(_, value)| !value.to_ascii_uppercase().contains("GTM-"))
}

/// Checked value of a `data-*` attribute an analytics script reads.
fn data_value(name: &str, value: &str) -> Option<String> {
    let value = value.trim();
    let token = |max: usize, extra: &[u8]| {
        ((1..=max).contains(&value.len())
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || extra.contains(&b)))
        .then(|| value.to_owned())
    };
    match name {
        "data-domain" => value
            .split(',')
            .map(domain)
            .collect::<Option<Vec<_>>>()
            .map(|all| all.join(",")),
        "data-hostname" => domain(value),
        "data-site" => token(16, b""),
        "data-website-id" => uuid(value),
        "data-key" => token(64, b"+/=_-"),
        "data-spa" => matches!(value, "auto" | "history" | "hash").then(|| value.to_owned()),
        "data-canonical" | "data-auto-track" | "data-collect-dnt" => {
            matches!(value, "true" | "false").then(|| value.to_owned())
        }
        "data-goatcounter" => {
            let code = value
                .strip_prefix("https://")?
                .strip_suffix(".goatcounter.com/count")?;
            domain(&format!("{code}.goatcounter.com"))
                .filter(|_| !code.contains('.'))
                .map(|host| format!("https://{host}/count"))
        }
        "data-cf-beacon" => {
            let beacon: serde_json::Value = serde_json::from_str(value).ok()?;
            let token = beacon.get("token")?.as_str()?;
            (token.len() == 32 && token.bytes().all(|b| b.is_ascii_hexdigit()))
                .then(|| format!("{{\"token\": \"{token}\"}}"))
        }
        _ => None,
    }
}

fn content_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= 512 && !s.chars().any(|c| c.is_control())
}

fn tag_name(spec: &str) -> String {
    spec.chars()
        .take_while(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase()
}

fn find_tag_end(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = 1;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        match bytes[i] {
            q @ (b'"' | b'\'') => {
                if quote == Some(q) {
                    quote = None;
                } else if quote.is_none() {
                    quote = Some(q);
                }
            }
            b'>' if quote.is_none() => return Some(i),
            _ => {}
        }
        i += 1;
    }
    None
}

fn attrs_of(spec: &str) -> Vec<(String, String)> {
    let name_len = tag_name(spec).len();
    let mut s = spec.get(name_len..).unwrap_or("").trim_start();
    let mut out = Vec::new();
    while !s.is_empty() {
        if s.starts_with('/') {
            break;
        }
        let name_end = s
            .find(|c: char| c == '=' || c.is_whitespace() || c == '/')
            .unwrap_or(s.len());
        let name = s[..name_end].to_ascii_lowercase();
        s = s[name_end..].trim_start();
        let value = if s.starts_with('=') {
            s = s[1..].trim_start();
            let (v, next) = parse_attr_value(s);
            s = next.trim_start();
            v
        } else {
            String::new()
        };
        if !name.is_empty() {
            out.push((name, unescape(&value)));
        }
    }
    out
}

/// Undo the entities [`escape_attr_into`] writes, so checking stored HTML
/// again gives the same HTML.
fn unescape(value: &str) -> String {
    if !value.contains('&') {
        return value.to_owned();
    }
    value
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&amp;", "&")
}

fn attr<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, v)| v.as_str())
}

fn parse_attr_value(s: &str) -> (String, &str) {
    if let Some(q) = s.chars().next().filter(|c| matches!(c, '"' | '\'')) {
        let rest = &s[q.len_utf8()..];
        if let Some(e) = rest.find(q) {
            return (rest[..e].to_string(), &rest[e + q.len_utf8()..]);
        }
        return (rest.to_string(), "");
    }
    let e = s.find(char::is_whitespace).unwrap_or(s.len());
    (s[..e].trim_end_matches('/').to_string(), &s[e..])
}

/// Media library icon path: `/media/<sha256>.<ext>`.
pub fn sanitize_favicon(raw: &str) -> Option<String> {
    let href = sanitize_url(raw.trim(), UrlKind::Resource)?;
    let name = href.strip_prefix("/media/")?;
    if name.contains('/') || name.contains("..") {
        return None;
    }
    let (stem, ext) = name.split_once('.')?;
    if stem.len() != 64 || !stem.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return None;
    }
    if !matches!(ext, "ico" | "png" | "svg" | "jpg" | "webp" | "gif") {
        return None;
    }
    Some(href)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_verification_meta_and_drops_script_bodies() {
        let html = sanitize_head_html(
            r#"<meta name="google-site-verification" content="abc123"><script>alert(1)</script><meta name="robots" content="noindex">"#,
        )
        .unwrap();
        assert!(html.contains("google-site-verification"));
        assert!(html.contains("noindex"));
        assert!(!html.contains("alert"));
        assert!(!html.contains("<script>"));
    }

    #[test]
    fn allowlisted_analytics_script_keeps_src() {
        let html = sanitize_head_html(
            r#"<script defer src="https://plausible.io/js/script.js" data-domain="north.studio"></script>"#,
        )
        .unwrap();
        assert!(html.contains(
            "<script src=\"https://plausible.io/js/script.js\" defer data-domain=\"north.studio\"></script>"
        ));
    }

    #[test]
    fn rejects_unknown_script_hosts_and_javascript_urls() {
        let html = sanitize_head_html(r#"<script src="https://evil.test/x.js"></script>"#).unwrap();
        assert!(!html.contains("script"));
        let html =
            sanitize_head_html(r#"<link rel="stylesheet" href="javascript:alert(1)">"#).unwrap();
        assert!(html.is_empty());
    }

    #[test]
    fn favicon_urls() {
        let hash = "ab".repeat(32);
        assert!(sanitize_favicon(&format!("/media/{hash}.png")).is_some());
        assert!(sanitize_favicon(&format!("/media/{hash}-480.png")).is_none());
        assert!(sanitize_favicon("https://evil.test/x.ico").is_none());
    }

    #[test]
    fn site_ids_survive_and_saving_twice_changes_nothing() {
        let html = concat!(
            r#"<script async src="https://cloud.umami.is/script.js" data-website-id="94db1cb1-74f4-4a40-ad6c-962362670409"></script>"#,
            r#"<script src="https://cdn.usefathom.com/script.js" data-site="ABCDEFGH" data-spa="auto" defer></script>"#,
            r#"<script defer src='https://static.cloudflareinsights.com/beacon.min.js' data-cf-beacon='{"token": "0123456789abcdef0123456789abcdef"}'></script>"#,
            r#"<script data-goatcounter="https://north.goatcounter.com/count" async src="https://gc.zgo.at/count.js"></script>"#,
            r#"<script src="https://analytics.ahrefs.com/analytics.js" data-key="aB3+/x==" async></script>"#,
            r#"<meta name="description" content="Salt & 'stone'">"#,
        );
        let once = check_head_html(html).unwrap();
        assert_eq!(once.removed, []);
        for id in [
            "94db1cb1-74f4-4a40-ad6c-962362670409",
            "data-site=\"ABCDEFGH\"",
            "0123456789abcdef0123456789abcdef",
            "https://north.goatcounter.com/count",
            "data-key=\"aB3+/x==\"",
            "Salt &amp; &#39;stone&#39;",
        ] {
            assert!(once.html.contains(id), "{id} missing in {}", once.html);
        }
        let twice = check_head_html(&once.html).unwrap();
        assert_eq!(twice, once);
        assert!(once
            .sources
            .connect
            .contains(&"https://north.goatcounter.com".to_owned()));
    }

    #[test]
    fn everything_left_out_is_named_with_a_reason() {
        let head = check_head_html(
            r#"<link rel="stylesheet" href="https://a.test/x.css">
            <style>body { color: red }</style>
            <script>window.dataLayer = []</script>
            <script src="https://evil.test/x.js"></script>
            <script src="https://www.googletagmanager.com/gtm.js?id=GTM-ABC"></script>
            <script src="https://plausible.io/js/script.js" data-domain="a.com" data-api="https://evil.test"></script>
            <meta http-equiv="refresh" content="0;url=https://evil.test">
            <base href="https://evil.test/">"#,
        )
        .unwrap();
        let tags: Vec<&str> = head.removed.iter().map(|r| r.tag.as_str()).collect();
        assert_eq!(tags.len(), 8, "{tags:?}");
        for (tag, reason) in [
            ("stylesheet", "web font"),
            ("<style>", "not allowed"),
            ("<script>", "Inline JavaScript"),
            ("evil.test/x.js", "evil.test is not one of"),
            ("gtm.js", "Tag Manager"),
            ("data-api", "data-api is not supported"),
            ("refresh", "name or property"),
            ("<base", "not allowed"),
        ] {
            assert!(
                head.removed
                    .iter()
                    .any(|r| r.tag.contains(tag) && r.reason.contains(reason)),
                "{tag}: {:?}",
                head.removed
            );
        }
        assert_eq!(
            head.html,
            r#"<script src="https://plausible.io/js/script.js" data-domain="a.com"></script>"#
        );
    }

    #[test]
    fn no_address_of_a_tag_manager_container_is_published() {
        let check = |src: &str| {
            let head = check_head_html(&format!(r#"<script src="{src}"></script>"#)).unwrap();
            assert_eq!(head.html.is_empty(), !head.removed.is_empty(), "{src}");
            head.html
        };
        for src in [
            "https://www.googletagmanager.com/gtm.js?id=GTM-ABC",
            "https://www.googletagmanager.com/GTM.js?id=GTM-ABC",
            "https://WWW.GoogleTagManager.com/Gtm.JS?id=GTM-ABC",
            "https://www.googletagmanager.com/%67tm.js?id=GTM-ABC",
            "https://www.googletagmanager.com//gtm.js?id=GTM-ABC",
            "https://www.googletagmanager.com/gtm.js/?id=GTM-ABC",
            "https://www.googletagmanager.com/a/../gtm.js?id=GTM-ABC",
            "https://www.googletagmanager.com/gtag/js?id=GTM-ABC",
            "https://www.googletagmanager.com/gtag/js?id=G-ABC123&amp;id=gtm-abc",
            "https://www.googletagmanager.com/gtag/js?id=%47TM-ABC",
            "https://www.google-analytics.com/gtm/js?id=GTM-ABC",
        ] {
            assert_eq!(check(src), "", "{src}");
        }
        for src in [
            "https://www.googletagmanager.com/gtag/js?id=G-ABC123DEF4",
            "https://www.google-analytics.com/analytics.js",
        ] {
            assert!(check(src).contains(src), "{src}");
        }
    }
}
