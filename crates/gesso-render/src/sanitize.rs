//! URL and rich-text sanitizers. Fail closed: unknown markup is dropped or escaped.
//! What rich text may hold is in `richtext.rs`.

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

/// Sanitize a rich-text HTML fragment: only what `richtext.json` allows
/// survives, well formed. Cleaning the result again changes nothing.
pub fn sanitize_rich_text(input: &str) -> String {
    crate::richtext::clean(input)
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
            r#"<a href="/find?a=1&amp;b=2">x</a><a>y</a>"#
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
