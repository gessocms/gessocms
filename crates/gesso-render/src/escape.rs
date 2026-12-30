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

/// `s` for HTML, as text or as a quoted attribute.
#[must_use]
pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    escape_attr_into(s, &mut out);
    out
}

/// Escape text for XML (sitemaps and feeds). Characters that XML does not
/// allow, not even escaped, are left out: one of them breaks the whole file.
pub fn escape_xml_into(s: &str, out: &mut String) {
    let allowed = |c: char| match c {
        '\t' | '\n' | '\r' => true,
        '\u{FFFE}' | '\u{FFFF}' => false,
        c => c >= ' ',
    };
    if s.chars().all(allowed) {
        escape_attr_into(s, out);
    } else {
        let clean: String = s.chars().filter(|c| allowed(*c)).collect();
        escape_attr_into(&clean, out);
    }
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
        assert_eq!(escape("<a b='&'>\""), "&lt;a b=&#39;&amp;&#39;&gt;&quot;");
    }
}
