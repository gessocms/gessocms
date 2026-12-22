//! URL and rich-text sanitizers. Fail closed: unknown markup is dropped or escaped.

use crate::escape::escape_text_into;

/// Where a URL will be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UrlKind {
    /// `href` on links and buttons.
    Link,
    /// `src` / `srcset` on images.
    Resource,
}

/// Return a URL that is safe to emit, or `None` to omit the attribute.
pub(crate) fn sanitize_url(raw: &str, kind: UrlKind) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed
        .chars()
        .any(|c| c.is_control() || matches!(c, '<' | '>' | '"' | '\'' | '\\' | ' ' | '\t'))
    {
        return None;
    }

    if let Some(scheme) = scheme_of(trimmed) {
        return match (scheme.as_str(), kind) {
            ("https" | "http", _) => Some(trimmed.to_string()),
            ("mailto" | "tel", UrlKind::Link) => Some(trimmed.to_string()),
            ("data", UrlKind::Resource) if is_raster_data(trimmed) => Some(trimmed.to_string()),
            _ => None,
        };
    }

    if trimmed.starts_with("//") {
        // Protocol-relative: treat as https-equivalent for published sites.
        return Some(trimmed.to_string());
    }

    if trimmed.starts_with('/')
        || trimmed.starts_with("./")
        || trimmed.starts_with('#')
        || trimmed.starts_with('?')
        || !trimmed.contains(':')
    {
        return Some(trimmed.to_string());
    }

    None
}

/// A base64 picture the editor lets people place. SVG is left out: it can hold
/// scripts and outside addresses.
fn is_raster_data(url: &str) -> bool {
    let Some((head, body)) = url.split_once(',') else {
        return false;
    };
    let raster = ["png", "jpg", "jpeg", "gif", "webp"]
        .iter()
        .any(|kind| head.eq_ignore_ascii_case(&format!("data:image/{kind};base64")));
    let digits = body.trim_end_matches('=');
    raster
        && !digits.is_empty()
        && digits
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/')
}

fn scheme_of(url: &str) -> Option<String> {
    let colon = url.find(':')?;
    let scheme = &url[..colon];
    if scheme.is_empty()
        || !scheme
            .chars()
            .all(|c| c.is_ascii_alphabetic() || matches!(c, '+' | '.' | '-'))
    {
        return None;
    }
    Some(scheme.to_ascii_lowercase())
}

/// Allowed rich-text tags. No attributes except `href` on `<a>`.
const ALLOWED_TAGS: &[&str] = &[
    "a",
    "b",
    "blockquote",
    "br",
    "code",
    "em",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "i",
    "li",
    "ol",
    "p",
    "pre",
    "s",
    "strong",
    "u",
    "ul",
];

const VOID_TAGS: &[&str] = &["br", "hr"];

const DROP_WITH_CONTENT: &[&str] = &[
    "embed", "iframe", "math", "noembed", "noframes", "noscript", "object", "script", "style",
    "svg", "template", "textarea", "title", "xmp",
];

/// Escape text that is already HTML. Character references such as `&amp;` stay as they are:
/// they can only ever be text.
fn rich_text_into(mut s: &str, out: &mut String) {
    while let Some(at) = s.find('&') {
        escape_text_into(&s[..at], out);
        let len = reference_len(&s[at..]);
        if len == 0 {
            out.push_str("&amp;");
        } else {
            out.push_str(&s[at..at + len]);
        }
        s = &s[at + len.max(1)..];
    }
    escape_text_into(s, out);
}

/// Length of the character reference `s` starts with, or 0.
fn reference_len(s: &str) -> usize {
    let Some(end) = s.find(';') else {
        return 0;
    };
    let name = &s[1..end];
    let ok = match name.strip_prefix('#') {
        Some(n) => match n.strip_prefix(['x', 'X']) {
            Some(hex) => !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit()),
            None => !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()),
        },
        None => !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric()),
    };
    if ok {
        end + 1
    } else {
        0
    }
}

/// Sanitize a rich-text HTML fragment. Text is escaped; only the allowlist of
/// tags survives. Malformed markup is escaped as text (fail closed).
pub fn sanitize_rich_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut stack: Vec<String> = Vec::new();
    let mut i = 0;
    let mut skipping: Option<String> = None;

    while i < input.len() {
        let rest = &input[i..];
        if !rest.starts_with('<') {
            let n = rest.find('<').unwrap_or(rest.len());
            if skipping.is_none() {
                rich_text_into(&rest[..n], &mut out);
            }
            i += n;
            continue;
        }

        if let Some(after) = rest.strip_prefix("<!--") {
            match after.find("-->") {
                Some(end) => i += 4 + end + 3,
                None => break,
            }
            continue;
        }

        if !rest[1..].starts_with(|c: char| c.is_ascii_alphabetic() || matches!(c, '/' | '!' | '?'))
        {
            if skipping.is_none() {
                out.push_str("&lt;");
            }
            i += 1;
            continue;
        }

        let Some(end) = find_tag_end(rest) else {
            if skipping.is_none() {
                escape_text_into(rest, &mut out);
            }
            break;
        };
        let inner = &rest[1..end];
        i += end + 1;

        let inner = inner.trim();
        if inner.is_empty() || inner.starts_with('!') || inner.starts_with('?') {
            continue;
        }

        let closing = inner.starts_with('/');
        let spec = inner.trim_start_matches('/').trim();
        let name = tag_name(spec);
        if name.is_empty() {
            continue;
        }

        if let Some(skip) = &skipping {
            if closing && *skip == name {
                skipping = None;
            }
            continue;
        }

        if DROP_WITH_CONTENT.binary_search(&name.as_str()).is_ok() {
            if !closing {
                skipping = Some(name);
            }
            continue;
        }

        if ALLOWED_TAGS.binary_search(&name.as_str()).is_err() {
            continue;
        }

        if closing {
            close_until(&mut stack, &name, &mut out);
            continue;
        }

        if VOID_TAGS.binary_search(&name.as_str()).is_ok() {
            out.push('<');
            out.push_str(&name);
            out.push('>');
            continue;
        }

        if stack.len() >= 64 {
            continue;
        }

        out.push('<');
        out.push_str(&name);
        if name == "a" {
            let href = href_of(spec).map(|h| h.replace("&amp;", "&"));
            if let Some(href) = href.and_then(|h| sanitize_url(&h, UrlKind::Link)) {
                out.push_str(" href=\"");
                crate::escape::escape_attr_into(&href, &mut out);
                out.push('"');
            }
        }
        out.push('>');
        stack.push(name);
    }

    while let Some(t) = stack.pop() {
        out.push_str("</");
        out.push_str(&t);
        out.push('>');
    }
    out
}

fn find_tag_end(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = 1; // skip '<'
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

fn tag_name(spec: &str) -> String {
    let name: String = spec
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric())
        .collect();
    name.to_ascii_lowercase()
}

fn close_until(stack: &mut Vec<String>, name: &str, out: &mut String) {
    if !stack.iter().any(|t| t == name) {
        return;
    }
    while let Some(t) = stack.pop() {
        out.push_str("</");
        out.push_str(&t);
        out.push('>');
        if t == name {
            break;
        }
    }
}

fn href_of(spec: &str) -> Option<String> {
    let rest = spec.get(tag_name(spec).len()..)?.trim_start();
    let mut s = rest;
    while !s.is_empty() {
        let name_end = s
            .find(|c: char| c == '=' || c.is_whitespace())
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
        if name == "href" {
            return Some(value);
        }
    }
    None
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_javascript_urls() {
        assert_eq!(sanitize_url("javascript:alert(1)", UrlKind::Link), None);
        assert_eq!(sanitize_url("JAVASCRIPT:alert(1)", UrlKind::Link), None);
        assert_eq!(sanitize_url("vbscript:x", UrlKind::Link), None);
        assert_eq!(sanitize_url("data:text/html,x", UrlKind::Resource), None);
    }

    #[test]
    fn allows_http_and_relative() {
        assert!(sanitize_url("https://ex.com/a.png", UrlKind::Resource).is_some());
        assert!(sanitize_url("/media/a.png", UrlKind::Resource).is_some());
        assert!(sanitize_url("mailto:a@b.c", UrlKind::Link).is_some());
        assert!(sanitize_url("mailto:a@b.c", UrlKind::Resource).is_none());
    }

    #[test]
    fn rich_text_strips_script_and_events() {
        let clean = sanitize_rich_text(
            r#"<p onclick="alert(1)">hi<script>alert(1)</script><img src=x onerror=alert(1)></p>"#,
        );
        assert_eq!(clean, "<p>hi</p>");
    }

    #[test]
    fn rich_text_keeps_safe_link() {
        let clean = sanitize_rich_text(r#"<a href="https://ex.com" onclick="x">ok</a>"#);
        assert_eq!(clean, r#"<a href="https://ex.com">ok</a>"#);
    }

    #[test]
    fn rich_text_drops_javascript_href() {
        let clean = sanitize_rich_text(r#"<a href="javascript:alert(1)">x</a>"#);
        assert_eq!(clean, "<a>x</a>");
    }

    #[test]
    fn rich_text_escapes_bare_text() {
        let clean = sanitize_rich_text("a < b & c");
        assert_eq!(clean, "a &lt; b &amp; c");
    }

    #[test]
    fn text_that_is_already_html_is_not_escaped_twice() {
        let clean = sanitize_rich_text(
            "Salt &amp; <b>&lt;Pepper&gt;</b> &#39;n&#x2019;&nbsp;R&D; & Q&A &; &#; &#x;",
        );
        assert_eq!(
            clean,
            "Salt &amp; <b>&lt;Pepper&gt;</b> &#39;n&#x2019;&nbsp;R&D; &amp; Q&amp;A &amp;; &amp;#; &amp;#x;"
        );
        assert_eq!(
            sanitize_rich_text(
                r#"<a href="/find?a=1&amp;b=2">x</a><a href="javascript&#58;alert(1)">y</a>"#
            ),
            r#"<a href="/find?a=1&amp;b=2">x</a><a href="javascript&amp;#58;alert(1)">y</a>"#
        );
        assert_eq!(
            sanitize_rich_text("&lt;script&gt;x&lt;/script&gt;"),
            "&lt;script&gt;x&lt;/script&gt;"
        );
    }

    #[test]
    fn rich_text_escapes_comparison_less_than() {
        let clean = sanitize_rich_text("x < y and z > w");
        assert_eq!(clean, "x &lt; y and z &gt; w");
    }

    #[test]
    fn rich_text_caps_open_tag_depth() {
        let input = "<ul>".repeat(80) + &"</b>".repeat(80);
        let clean = sanitize_rich_text(&input);
        assert!(clean.matches("<ul>").count() <= 64);
        assert!(clean.len() < input.len());
    }
}
