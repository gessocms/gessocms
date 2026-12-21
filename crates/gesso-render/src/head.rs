//! Owner-supplied `<head>` HTML: meta, link, and allowlisted analytics scripts.
//! Inline JavaScript, event handlers, and unknown tags are dropped.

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

const SCRIPT_HOSTS: &[&str] = &[
    "analytics.ahrefs.com",
    "cdn.usefathom.com",
    "cloud.umami.is",
    "plausible.io",
    "static.cloudflareinsights.com",
    "www.google-analytics.com",
    "www.googletagmanager.com",
];

/// Sanitize a custom head fragment. Empty input yields an empty string.
pub fn sanitize_head_html(input: &str) -> Option<String> {
    if input.len() > MAX_HEAD_HTML {
        return None;
    }
    if input
        .chars()
        .any(|c| c.is_control() && c != '\n' && c != '\r' && c != '\t')
    {
        return None;
    }
    let mut out = String::new();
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
                None => break,
            }
            continue;
        }
        let Some(end) = find_tag_end(rest) else {
            break;
        };
        let inner = rest[1..end].trim();
        i += end + 1;
        if inner.starts_with('/') || inner.starts_with('!') || inner.starts_with('?') {
            continue;
        }
        let name = tag_name(inner);
        match name.as_str() {
            "meta" => write_meta(&mut out, inner),
            "link" => write_link(&mut out, inner),
            "script" => {
                // Skip the matching close tag if present; the body is never kept.
                let lower = input[i..].to_ascii_lowercase();
                if let Some(close) = lower.find("</script") {
                    if let Some(gt) = input[i + close..].find('>') {
                        i += close + gt + 1;
                    }
                }
                write_script(&mut out, inner);
            }
            _ => {}
        }
    }
    Some(out)
}

fn write_meta(out: &mut String, spec: &str) {
    let attrs = attrs_of(spec);
    if let Some(cs) = attr(&attrs, "charset") {
        if cs.eq_ignore_ascii_case("utf-8") {
            out.push_str("<meta charset=\"utf-8\">");
        }
        return;
    }
    let content = attr(&attrs, "content").filter(|c| content_ok(c));
    if let Some(n) = attr(&attrs, "name") {
        let key = n.to_ascii_lowercase();
        if META_NAMES.binary_search(&key.as_str()).is_err() && !verification_name(&key) {
            return;
        }
        let Some(content) = content else {
            return;
        };
        out.push_str("<meta name=\"");
        escape_attr_into(&key, out);
        out.push_str("\" content=\"");
        escape_attr_into(content, out);
        out.push_str("\">");
        return;
    }
    if let Some(p) = attr(&attrs, "property") {
        let key = p.to_ascii_lowercase();
        if META_PROPERTIES.binary_search(&key.as_str()).is_err() {
            return;
        }
        let Some(content) = content else {
            return;
        };
        out.push_str("<meta property=\"");
        escape_attr_into(&key, out);
        out.push_str("\" content=\"");
        escape_attr_into(content, out);
        out.push_str("\">");
    }
}

fn verification_name(name: &str) -> bool {
    name.ends_with("-verification") || name == "msvalidate.01" || name.starts_with("verify-")
}

fn write_link(out: &mut String, spec: &str) {
    let attrs = attrs_of(spec);
    let Some(rel) = attr(&attrs, "rel").map(|s| s.to_ascii_lowercase()) else {
        return;
    };
    if LINK_RELS.binary_search(&rel.as_str()).is_err() {
        return;
    }
    let Some(href_raw) = attr(&attrs, "href") else {
        return;
    };
    let Some(href) = sanitize_url(href_raw, UrlKind::Resource) else {
        return;
    };
    if !(href.starts_with("https://") || href.starts_with('/')) {
        return;
    }
    out.push_str("<link rel=\"");
    escape_attr_into(&rel, out);
    out.push_str("\" href=\"");
    escape_attr_into(&href, out);
    out.push_str("\">");
}

fn write_script(out: &mut String, spec: &str) {
    let attrs = attrs_of(spec);
    let Some(src_raw) = attr(&attrs, "src") else {
        return;
    };
    let Some(src) = sanitize_url(src_raw, UrlKind::Resource).filter(|s| s.starts_with("https://"))
    else {
        return;
    };
    let Ok(url) = url::Url::parse(&src) else {
        return;
    };
    let host = url.host_str().unwrap_or("");
    if !script_host_ok(host) {
        return;
    }
    out.push_str("<script src=\"");
    escape_attr_into(&src, out);
    out.push('"');
    if attr(&attrs, "async").is_some() {
        out.push_str(" async");
    }
    if attr(&attrs, "defer").is_some() {
        out.push_str(" defer");
    }
    if let Some(id) = attr(&attrs, "data-domain").filter(|s| domain_ok(s)) {
        out.push_str(" data-domain=\"");
        escape_attr_into(id, out);
        out.push('"');
    }
    out.push_str("></script>");
}

fn script_host_ok(host: &str) -> bool {
    let host = host.trim_start_matches("www.");
    SCRIPT_HOSTS
        .iter()
        .any(|allowed| allowed.trim_start_matches("www.") == host)
}

fn domain_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 253
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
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
            out.push((name, value));
        }
    }
    out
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

/// `https://` stylesheet URL for a webfont CSS file.
pub fn sanitize_webfont_href(raw: &str) -> Option<String> {
    let href = sanitize_url(raw.trim(), UrlKind::Resource)?;
    if !href.starts_with("https://") || href.len() > 2048 {
        return None;
    }
    Some(href)
}

/// CSS `font-family` token used with a webfont stylesheet.
pub fn sanitize_webfont_family(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.is_empty() || s.len() > 80 {
        return None;
    }
    gesso_core::css::sanitize_css("font-family", s).map(str::to_string)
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
    fn favicon_and_font_urls() {
        let hash = "ab".repeat(32);
        assert!(sanitize_favicon(&format!("/media/{hash}.png")).is_some());
        assert!(sanitize_favicon(&format!("/media/{hash}-480.png")).is_none());
        assert!(sanitize_favicon("https://evil.test/x.ico").is_none());
        assert!(
            sanitize_webfont_href("https://fonts.googleapis.com/css2?family=Newsreader").is_some()
        );
        assert!(sanitize_webfont_href("http://fonts.googleapis.com/css2").is_none());
        assert_eq!(
            sanitize_webfont_family("Newsreader, serif").as_deref(),
            Some("Newsreader, serif")
        );
    }
}
