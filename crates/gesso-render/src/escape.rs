//! HTML, attribute and XML escaping. Prefer these over interpolating raw strings.

/// Copy `s` with other words for some of its bytes. All of these are ASCII, so
/// none is part of another character. What stands between them is copied whole.
fn replace_into(s: &str, out: &mut String, word: impl Fn(u8) -> Option<&'static str>) {
    let mut from = 0;
    for (at, byte) in s.bytes().enumerate() {
        if let Some(word) = word(byte) {
            out.push_str(&s[from..at]);
            out.push_str(word);
            from = at + 1;
        }
    }
    out.push_str(&s[from..]);
}

/// Escape text for HTML body content (`&`, `<`, `>`).
pub fn escape_text_into(s: &str, out: &mut String) {
    replace_into(s, out, |byte| match byte {
        b'&' => Some("&amp;"),
        b'<' => Some("&lt;"),
        b'>' => Some("&gt;"),
        b'\0' => Some(""),
        _ => None,
    });
}

/// Escape a value for a double-quoted HTML attribute.
pub fn escape_attr_into(s: &str, out: &mut String) {
    replace_into(s, out, |byte| match byte {
        b'&' => Some("&amp;"),
        b'<' => Some("&lt;"),
        b'>' => Some("&gt;"),
        b'"' => Some("&quot;"),
        b'\'' => Some("&#39;"),
        b'\0' => Some(""),
        _ => None,
    });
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

    /// Character by character, for all that can stand next to each other.
    #[test]
    fn copying_in_runs_says_the_same_as_each_character_alone() {
        let parts = [
            "",
            "a",
            "&",
            "<",
            ">",
            "\"",
            "'",
            "\0",
            "\u{e9}",
            "\u{1f58c}",
            "&amp;",
            " b ",
        ];
        let alone = |s: &str, quotes: bool| -> String {
            s.chars()
                .map(|c| match c {
                    '&' => "&amp;".to_owned(),
                    '<' => "&lt;".to_owned(),
                    '>' => "&gt;".to_owned(),
                    '"' if quotes => "&quot;".to_owned(),
                    '\'' if quotes => "&#39;".to_owned(),
                    '\0' => String::new(),
                    c => c.to_string(),
                })
                .collect()
        };
        for a in parts {
            for b in parts {
                for c in parts {
                    for d in parts {
                        let s = [a, b, c, d].concat();
                        let (mut text, mut attr) = ("x".to_owned(), "x".to_owned());
                        escape_text_into(&s, &mut text);
                        escape_attr_into(&s, &mut attr);
                        assert_eq!(text[1..], alone(&s, false), "{s:?}");
                        assert_eq!(attr[1..], alone(&s, true), "{s:?}");
                    }
                }
            }
        }
    }
}
