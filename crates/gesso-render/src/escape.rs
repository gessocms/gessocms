//! HTML, attribute and XML escaping. Prefer these over interpolating raw strings.

/// Escape text for HTML body content (`&`, `<`, `>`).
pub fn escape_text_into(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\0' => {}
            _ => out.push(c),
        }
    }
}

/// Escape a value for a double-quoted HTML attribute.
pub fn escape_attr_into(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            '\0' => {}
            _ => out.push(c),
        }
    }
}

/// Escape text for XML element content (sitemaps).
pub fn escape_xml_into(s: &str, out: &mut String) {
    escape_attr_into(s, out);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_escapes_markup() {
        let mut out = String::new();
        escape_text_into("<script>a&b</script>", &mut out);
        assert_eq!(out, "&lt;script&gt;a&amp;b&lt;/script&gt;");
    }

    #[test]
    fn attr_escapes_quotes() {
        let mut out = String::new();
        escape_attr_into(r#"x"y'z"#, &mut out);
        assert_eq!(out, "x&quot;y&#39;z");
    }
}
