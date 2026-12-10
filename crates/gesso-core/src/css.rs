//! CSS value sanitizer for style props stored on nodes.
//!
//! Unknown functions (`url()`, `expression()`, …) are dropped so a style
//! string cannot fetch a remote resource or break out of a declaration.

/// Allowlist check for a CSS value: plain tokens, quoted font names and a few
/// safe functions. Anything else is rejected.
pub fn sanitize_css_value(raw: &str) -> Option<&str> {
    let v = raw.trim();
    if v.is_empty() || v.len() > 256 || v.contains("/*") {
        return None;
    }
    let mut depth = 0u32;
    let mut word = String::new();
    let mut chars = v.chars();
    while let Some(c) = chars.next() {
        if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
            word.push(c.to_ascii_lowercase());
            continue;
        }
        match c {
            '(' => {
                if !ALLOWED_FUNCS.contains(&word.as_str()) {
                    return None;
                }
                depth += 1;
            }
            ')' => depth = depth.checked_sub(1)?,
            '"' | '\'' => {
                let mut closed = false;
                for q in chars.by_ref() {
                    if q == c {
                        closed = true;
                        break;
                    }
                    if !(q.is_ascii_alphanumeric() || matches!(q, ' ' | '-' | '_')) {
                        return None;
                    }
                }
                if !closed {
                    return None;
                }
            }
            ' ' | '#' | '%' | '.' | ',' | '/' | '+' | '*' | '!' => {}
            _ => return None,
        }
        word.clear();
    }
    if depth != 0 {
        return None;
    }
    Some(v)
}

const ALLOWED_FUNCS: &[&str] = &[
    "calc",
    "clamp",
    "hsl",
    "hsla",
    "linear-gradient",
    "max",
    "min",
    "radial-gradient",
    "rgb",
    "rgba",
    "var",
];

/// True when `prop` is a CSS property the Design tab (or a stored page style
/// map) may set. Content props like `text` are not CSS.
pub fn is_css_prop(prop: &str) -> bool {
    prop.contains('-') || CSS_WORDS.binary_search(&prop).is_ok()
}

/// Single-token CSS properties (no hyphen). Kept sorted for binary search.
const CSS_WORDS: &[&str] = &[
    "bottom",
    "color",
    "cursor",
    "display",
    "filter",
    "flex",
    "gap",
    "height",
    "left",
    "margin",
    "opacity",
    "order",
    "overflow",
    "padding",
    "position",
    "right",
    "top",
    "visibility",
    "width",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_lengths_and_colors() {
        assert_eq!(sanitize_css_value("24px"), Some("24px"));
        assert_eq!(sanitize_css_value("12px 20px"), Some("12px 20px"));
        assert_eq!(sanitize_css_value("#6d28d9"), Some("#6d28d9"));
        assert_eq!(
            sanitize_css_value("system-ui, sans-serif"),
            Some("system-ui, sans-serif")
        );
    }

    #[test]
    fn rejects_url_expression_and_breakout() {
        assert!(sanitize_css_value("url(https://x)").is_none());
        assert!(sanitize_css_value("expression(alert(1))").is_none());
        assert!(sanitize_css_value("red;position:fixed").is_none());
        assert!(sanitize_css_value("/* comment */ red").is_none());
    }

    #[test]
    fn css_prop_names() {
        assert!(is_css_prop("font-size"));
        assert!(is_css_prop("padding"));
        assert!(is_css_prop("color"));
        assert!(!is_css_prop("text"));
        assert!(!is_css_prop("href"));
        assert!(!is_css_prop("level"));
    }
}
