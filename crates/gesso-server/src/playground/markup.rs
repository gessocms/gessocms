//! Refuse custom HTML, scripts, embeds and password fields in playground writes.

use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

const HTML: &[&str] = &[
    "<script",
    "<iframe",
    "<object",
    "<embed",
    "javascript:",
    "data:text/html",
    "onerror=",
    "onload=",
    "<style",
];

static ROBOTS_META: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<meta\b[^>]*\bname\s*=\s*(?:"robots"|'robots'|robots)[^>]*>"#)
        .expect("robots meta")
});

pub(super) const WHY: &str = "Custom HTML, scripts and embeds are switched off in the playground.";

/// True when this write must be refused. Non-UTF-8 is refused. JSON is parsed
/// first so `\u003cscript` and `"kind" : "embed"` cannot slip through.
pub(super) fn forbidden(bytes: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return true;
    };
    let trimmed = text.trim_start();
    match serde_json::from_str::<Value>(text) {
        Ok(value) => walks(&value, None),
        Err(_) if trimmed.starts_with('{') || trimmed.starts_with('[') => true,
        Err(_) => has_html(text),
    }
}

fn walks(value: &Value, key: Option<&str>) -> bool {
    match value {
        Value::String(s) => match key.map(ascii_lower).as_deref() {
            Some("kind") if eq_ignore(s, "html") || eq_ignore(s, "embed") => true,
            Some("type") if eq_ignore(s, "password") => true,
            _ => has_html(s),
        },
        Value::Array(items) => items.iter().any(|item| walks(item, None)),
        Value::Object(map) => map.iter().any(|(k, v)| has_html(k) || walks(v, Some(k))),
        _ => false,
    }
}

fn has_html(s: &str) -> bool {
    let lower = ascii_lower(s);
    HTML.iter().any(|mark| lower.contains(mark))
}

fn ascii_lower(s: &str) -> String {
    s.to_ascii_lowercase()
}

fn eq_ignore(s: &str, want: &str) -> bool {
    s.eq_ignore_ascii_case(want)
}

pub(super) fn public_html(html: &str) -> String {
    let mut html = ROBOTS_META.replace_all(html, "").into_owned();
    html = html.replacen(
        "</head>",
        "<meta name=\"robots\" content=\"noindex, nofollow\">\n</head>",
        1,
    );
    if !html.contains("gesso-playground-note") {
        let note = concat!(
            "<footer class=\"gesso-playground-note\" style=\"",
            "margin:0;padding:8px 16px;font:14px/1.4 system-ui,sans-serif;",
            "color:#202124;background:#f6f6f4;border-top:1px solid #dadce0;",
            "\">This is a GessoCMS playground, not a real site.</footer>"
        );
        html = html.replacen("</body>", &format!("{note}</body>"), 1);
    }
    html = html.replace("type=\"password\"", "type=\"text\" autocomplete=\"off\"");
    html.replace("type='password'", "type=\"text\" autocomplete=\"off\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_script_in_a_page_is_refused() {
        assert!(forbidden(br#"{"props":{"html":"<script>x</script>"}}"#));
        assert!(forbidden(br#"{"src":"javascript:alert(1)"}"#));
        assert!(forbidden(br#"{"type":"password"}"#));
        assert!(!forbidden(br#"{"title":"Cakes and bread"}"#));
    }

    #[test]
    fn json_escapes_and_spaces_are_still_refused() {
        assert!(forbidden(
            br#"{"html":"\u003cscript\u003ealert(1)\u003c/script\u003e"}"#
        ));
        assert!(forbidden(br#"{"kind":"\u0065mbed"}"#));
        assert!(forbidden(br#"{"type":"\u0070assword"}"#));
        assert!(forbidden(b"{\"kind\" : \"embed\"}"));
        assert!(forbidden(b"{\"kind\":\n\"html\"}"));
        assert!(!forbidden(br#"{"kind":"image","props":{"alt":"bread"}}"#));
    }

    #[test]
    fn non_utf8_and_broken_json_are_refused() {
        assert!(forbidden(&[0xff, 0xfe, b'{', b'}']));
        assert!(forbidden(b"{not json"));
        assert!(forbidden(b"[not json"));
    }

    #[test]
    fn an_existing_robots_tag_is_replaced() {
        let html = concat!(
            "<html><head><meta name=\"robots\" content=\"index, follow\"></head>",
            "<body>Hi</body></html>"
        );
        let out = public_html(html);
        assert!(out.contains("noindex, nofollow"), "{out}");
        assert!(!out.contains("index, follow"), "{out}");
        assert_eq!(out.matches("name=\"robots\"").count(), 1, "{out}");
        let spaced = "<head><meta name = 'robots' content='all'></head><body></body>";
        let out = public_html(spaced);
        assert!(out.contains("noindex, nofollow"), "{out}");
        assert!(!out.contains("content='all'"), "{out}");
    }
}
