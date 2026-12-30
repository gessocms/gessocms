//! Refuse custom HTML, scripts, embeds and password fields in playground writes.

const MARKS: &[&str] = &[
    "<script",
    "<iframe",
    "<object",
    "<embed",
    "javascript:",
    "data:text/html",
    "onerror=",
    "onload=",
    "<style",
    "type\":\"password\"",
    "type\": \"password\"",
    "type='password'",
    "\"kind\":\"html\"",
    "\"kind\": \"html\"",
    "\"kind\":\"embed\"",
    "\"kind\": \"embed\"",
];

pub(super) const WHY: &str = "Custom HTML, scripts and embeds are switched off in the playground.";

pub(super) fn forbidden(bytes: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    let lower = text.to_ascii_lowercase();
    MARKS.iter().any(|mark| lower.contains(mark))
}

pub(super) fn public_html(html: &str) -> String {
    let mut html = html.to_owned();
    if !html.contains("name=\"robots\"") {
        html = html.replacen(
            "</head>",
            "<meta name=\"robots\" content=\"noindex, nofollow\">\n</head>",
            1,
        );
    }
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
}
