//! Per-property CSS allowlist for style props stored on nodes.
//!
//! Values must parse for the property they are assigned to. Backslashes,
//! comments, `@`, `<`, `{`, `}`, `;`, and any function not on the list are
//! rejected so a style string cannot fetch a remote resource or break out of
//! a declaration.

use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::LazyLock;

/// What is known about one property, from `styles.json`. That file is the only
/// list of styles: the publisher, the built-in AI and the canvas follow it.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct StyleProp {
    /// Whether an agent may set it.
    pub agent: bool,
    /// Whether a bare number means pixels.
    pub px: bool,
    /// The names of the site theme that fit: `color`, `type`, `space` or `radius`.
    pub theme: Option<String>,
    /// Whether it may differ while a link or button is pointed at or focused.
    pub states: bool,
}

static STYLES: LazyLock<BTreeMap<String, StyleProp>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("styles.json")).expect("styles.json lists CSS properties")
});

/// Every property a style map may set, in alphabetical order.
pub fn style_props() -> impl Iterator<Item = (&'static str, &'static StyleProp)> {
    STYLES.iter().map(|(name, prop)| (name.as_str(), prop))
}

#[must_use]
pub fn style_prop(name: &str) -> Option<&'static StyleProp> {
    STYLES.get(name)
}

const FUNCS: &[&str] = &[
    "calc",
    "clamp",
    "hsl",
    "hsla",
    "linear-gradient",
    "max",
    "min",
    "minmax",
    "radial-gradient",
    "repeat",
    "rgb",
    "rgba",
    "var",
];

const NAMED_COLOR: &[&str] = &[
    "black",
    "currentcolor",
    "inherit",
    "initial",
    "transparent",
    "unset",
    "white",
];

/// A style key without a prefix applies at every width. `tablet:` and `mobile:`
/// keys apply at or below these viewport widths, mobile over tablet over base.
pub const TABLET_MAX_PX: u32 = 768;
pub const MOBILE_MAX_PX: u32 = 480;

/// Conditions a later version will know. A key that names one is refused in an
/// edit, kept where it is already stored, and never published, so pages need no
/// migration once it gets a meaning.
const RESERVED: &[&str] = &[
    "active",
    "checked",
    "current",
    "dark",
    "disabled",
    "enter",
    "open",
    "parent-hover",
    "visited",
];

/// A style key: `[tablet:|mobile:][hover:|focus:]property`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Key<'a> {
    /// `""`, `"tablet:"` or `"mobile:"`.
    pub width: &'static str,
    /// `""`, `"hover:"` or `"focus:"`.
    pub state: &'static str,
    pub prop: &'a str,
}

impl<'a> Key<'a> {
    #[must_use]
    pub fn split(key: &'a str) -> Self {
        fn take(rest: &mut &str, known: [&'static str; 2]) -> &'static str {
            for prefix in known {
                if let Some(after) = rest.strip_prefix(prefix) {
                    *rest = after;
                    return prefix;
                }
            }
            ""
        }
        let mut prop = key;
        let width = take(&mut prop, ["tablet:", "mobile:"]);
        let state = take(&mut prop, ["hover:", "focus:"]);
        Self { width, state, prop }
    }
}

/// [`normalize_prop`] for a style-map key, keeping its prefixes. A state only
/// takes the properties that `styles.json` lists for it.
pub fn normalize_style_key(raw: &str) -> Option<String> {
    let key = Key::split(raw);
    let prop = normalize_prop(key.prop)?;
    if !key.state.is_empty() && !style_prop(&prop)?.states {
        return None;
    }
    Some(format!("{}{}{prop}", key.width, key.state))
}

/// Whether `key` is written for a later version: see [`RESERVED`].
#[must_use]
pub fn is_reserved_key(key: &str) -> bool {
    let mut parts: Vec<&str> = key.split(':').collect();
    let prop = parts.pop().unwrap_or_default();
    let known = |p: &&str| matches!(*p, "tablet" | "mobile" | "hover" | "focus");
    normalize_prop(prop).is_some()
        && parts.iter().all(|p| known(p) || RESERVED.contains(p))
        && !parts.iter().all(known)
}

/// [`sanitize_css`] for a style-map key that may carry prefixes.
pub fn sanitize_style<'a>(key: &str, raw: &'a str) -> Option<&'a str> {
    let key = normalize_style_key(key)?;
    sanitize_css(Key::split(&key).prop, raw)
}

/// Whether a stored declaration is safe to keep, including one that only a
/// later version understands.
#[must_use]
pub fn may_store(key: &str, raw: &str) -> bool {
    sanitize_style(key, raw).is_some()
        || (is_reserved_key(key) && sanitize_css_value(raw).is_some())
}

/// True when `prop` is a CSS property the Design tab (or a stored page style
/// map) may set. Content props like `text` are not CSS.
pub fn is_css_prop(prop: &str) -> bool {
    STYLES.contains_key(prop)
}

/// Lowercase kebab-case form of a CSS property, or `None` if it is not CSS.
///
/// `backgroundImage` / `FontSize` split on capitals. Names with no lowercase
/// letters (`COLOR`, `BACKGROUND-IMAGE`, `FONT_SIZE`) and mixed kebab/underscore
/// (`BackGround-IMAGE`, `background_image`) are lowercased instead, so a dash
/// is not inserted before every letter.
pub fn normalize_prop(raw: &str) -> Option<String> {
    if raw.is_empty() {
        return None;
    }
    let has_lower = raw.bytes().any(|b| b.is_ascii_lowercase());
    let has_sep = raw.bytes().any(|b| b == b'-' || b == b'_');
    if !has_lower || has_sep {
        let lower = raw.to_ascii_lowercase().replace('_', "-");
        return is_css_prop(&lower).then_some(lower);
    }
    let mut out = String::with_capacity(raw.len() + 4);
    for (i, c) in raw.chars().enumerate() {
        if c.is_ascii_uppercase() {
            if i > 0 {
                out.push('-');
            }
            out.extend(c.to_lowercase());
        } else if c.is_ascii_lowercase() || c.is_ascii_digit() {
            out.push(c);
        } else {
            return None;
        }
    }
    is_css_prop(&out).then_some(out)
}

/// Generic token allowlist (no property kind). Used when the key is unknown.
pub fn sanitize_css_value(raw: &str) -> Option<&str> {
    let v = raw.trim();
    if tokens_ok(v) {
        Some(v)
    } else {
        None
    }
}

/// Per-property allowlist: tokens must be safe *and* match the property.
pub fn sanitize_css<'a>(prop: &str, raw: &'a str) -> Option<&'a str> {
    let v = sanitize_css_value(raw)?;
    if kind_ok(prop, v) {
        Some(v)
    } else {
        None
    }
}

fn tokens_ok(v: &str) -> bool {
    if v.is_empty() || v.len() > 256 || v.contains("/*") {
        return false;
    }
    if v.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return false;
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
                if !FUNCS.contains(&word.as_str()) {
                    return false;
                }
                depth += 1;
            }
            ')' => {
                depth = match depth.checked_sub(1) {
                    Some(d) => d,
                    None => return false,
                }
            }
            '"' | '\'' => {
                let mut closed = false;
                for q in chars.by_ref() {
                    if q == c {
                        closed = true;
                        break;
                    }
                    if !(q.is_ascii_alphanumeric() || matches!(q, ' ' | '-' | '_')) {
                        return false;
                    }
                }
                if !closed {
                    return false;
                }
            }
            ' ' | '#' | '%' | '.' | ',' | '/' | '+' | '*' | '!' => {}
            _ => return false,
        }
        word.clear();
    }
    depth == 0
}

fn kind_ok(prop: &str, v: &str) -> bool {
    if v.len() >= 4 && v.as_bytes()[..4].eq_ignore_ascii_case(b"var(") {
        return true;
    }
    match prop {
        "color" | "background-color" | "border-color" => is_color(v),
        "background" | "background-image" => is_color(v) || is_gradient(v),
        "width" | "height" | "min-width" | "min-height" | "max-width" | "max-height"
        | "font-size" | "letter-spacing" | "row-gap" | "column-gap" | "top" | "right"
        | "bottom" | "left" | "flex-basis" | "padding-top" | "padding-right" | "padding-bottom"
        | "padding-left" | "margin-top" | "margin-right" | "margin-bottom" | "margin-left" => {
            is_length(v)
        }
        "padding" | "margin" | "border-width" | "border-radius" => is_box(v),
        "gap" => is_box(v) && parts(v).count() <= 2,
        "line-height" => is_length(v) || is_number(v),
        "opacity" => is_opacity(v),
        "font-weight" => is_weight(v),
        "z-index" | "order" | "flex-grow" | "flex-shrink" => is_int(v) || eq(v, "auto"),
        "box-shadow" => is_shadow(v),
        "font-family" => true,
        "display" => one_of(
            v,
            &[
                "block",
                "flex",
                "grid",
                "inline",
                "inline-block",
                "inline-flex",
                "contents",
                "none",
            ],
        ),
        "flex-direction" => one_of(v, &["row", "column", "row-reverse", "column-reverse"]),
        "flex-wrap" => one_of(v, &["nowrap", "wrap", "wrap-reverse"]),
        "align-items" | "align-self" => one_of(
            v,
            &[
                "flex-start",
                "flex-end",
                "center",
                "stretch",
                "baseline",
                "start",
                "end",
            ],
        ),
        "justify-content" => one_of(
            v,
            &[
                "flex-start",
                "flex-end",
                "center",
                "space-between",
                "space-around",
                "space-evenly",
                "start",
                "end",
            ],
        ),
        "text-align" => one_of(v, &["left", "center", "right", "justify", "start", "end"]),
        "border-style" => one_of(
            v,
            &["none", "solid", "dashed", "dotted", "hidden", "double"],
        ),
        "overflow" | "overflow-x" | "overflow-y" => {
            one_of(v, &["visible", "hidden", "scroll", "auto", "clip"])
        }
        "position" => one_of(v, &["static", "relative", "absolute", "fixed", "sticky"]),
        "visibility" => one_of(v, &["visible", "hidden", "collapse"]),
        "font-style" => one_of(v, &["normal", "italic", "oblique"]),
        "text-decoration" => one_of(v, &["none", "underline", "line-through", "overline"]),
        "text-transform" => one_of(v, &["none", "uppercase", "lowercase", "capitalize"]),
        "white-space" => one_of(v, &["normal", "nowrap", "pre", "pre-wrap", "pre-line"]),
        "object-fit" => one_of(v, &["contain", "cover", "fill", "none", "scale-down"]),
        "cursor" => one_of(
            v,
            &[
                "auto",
                "default",
                "pointer",
                "text",
                "move",
                "not-allowed",
                "grab",
            ],
        ),
        _ => true,
    }
}

fn eq(v: &str, w: &str) -> bool {
    v.eq_ignore_ascii_case(w)
}

fn one_of(v: &str, opts: &[&str]) -> bool {
    opts.iter().any(|o| eq(v, o))
}

fn is_gradient(v: &str) -> bool {
    let l = v.to_ascii_lowercase();
    l.starts_with("linear-gradient(") || l.starts_with("radial-gradient(")
}

fn is_color(v: &str) -> bool {
    if v.as_bytes().first() == Some(&b'#') {
        let h = &v[1..];
        return matches!(h.len(), 3 | 6 | 8) && h.bytes().all(|b| b.is_ascii_hexdigit());
    }
    let l = v.to_ascii_lowercase();
    if l.starts_with("rgb(")
        || l.starts_with("rgba(")
        || l.starts_with("hsl(")
        || l.starts_with("hsla(")
    {
        return true;
    }
    NAMED_COLOR.binary_search(&l.as_str()).is_ok()
}

fn is_number(v: &str) -> bool {
    split_num(v).is_some_and(|(_, rest)| rest.is_empty())
}

fn is_int(v: &str) -> bool {
    let s = v.strip_prefix('-').unwrap_or(v);
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

fn is_length(v: &str) -> bool {
    if eq(v, "auto") || eq(v, "none") || v == "0" {
        return true;
    }
    let l = v.to_ascii_lowercase();
    if l.starts_with("calc(")
        || l.starts_with("clamp(")
        || l.starts_with("min(")
        || l.starts_with("max(")
        || l.starts_with("var(--")
    {
        return true;
    }
    let Some((_, unit)) = split_num(v) else {
        return false;
    };
    matches!(
        unit,
        "" | "px" | "%" | "rem" | "em" | "vh" | "vw" | "ch" | "ex"
    )
}

/// Parts between spaces, leaving the spaces inside `clamp(1px, 2vw, 3px)` alone.
fn parts(v: &str) -> impl Iterator<Item = &str> {
    let mut depth = 0i32;
    v.split(move |c: char| {
        depth += i32::from(c == '(') - i32::from(c == ')');
        depth == 0 && c.is_ascii_whitespace()
    })
    .filter(|part| !part.is_empty())
}

fn is_box(v: &str) -> bool {
    let mut n = 0;
    for part in parts(v) {
        if !is_length(part) {
            return false;
        }
        n += 1;
        if n > 4 {
            return false;
        }
    }
    n >= 1
}

fn is_opacity(v: &str) -> bool {
    if let Some((n, rest)) = split_num(v) {
        if rest == "%" {
            return n
                .parse::<f32>()
                .ok()
                .is_some_and(|x| (0.0..=100.0).contains(&x));
        }
        if rest.is_empty() {
            return n
                .parse::<f32>()
                .ok()
                .is_some_and(|x| (0.0..=1.0).contains(&x));
        }
    }
    false
}

fn is_weight(v: &str) -> bool {
    if one_of(v, &["normal", "bold"]) {
        return true;
    }
    is_int(v)
        && v.parse::<u16>()
            .ok()
            .is_some_and(|n| (100..=900).contains(&n) && n % 100 == 0)
}

fn is_shadow(v: &str) -> bool {
    if eq(v, "none") {
        return true;
    }
    let mut rest = v;
    if rest.len() >= 6 && rest[..6].eq_ignore_ascii_case("inset ") {
        rest = rest[6..].trim_start();
    }
    let mut lens = 0;
    for part in rest.split_whitespace() {
        if is_length(part) {
            lens += 1;
            if lens > 4 {
                return false;
            }
            continue;
        }
        if lens >= 2 && is_color(part) {
            return true;
        }
        return false;
    }
    lens >= 2
}

fn split_num(v: &str) -> Option<(&str, &str)> {
    let b = v.as_bytes();
    let mut i = 0;
    if b.first() == Some(&b'-') {
        i = 1;
    }
    let start = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    if i < b.len() && b[i] == b'.' {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
    }
    if i == start {
        return None;
    }
    Some((&v[..i], &v[i..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_lengths_and_colors() {
        assert_eq!(sanitize_css("font-size", "24px"), Some("24px"));
        assert_eq!(sanitize_css("padding", "12px 20px"), Some("12px 20px"));
        assert_eq!(sanitize_css("color", "#6d28d9"), Some("#6d28d9"));
        assert_eq!(
            sanitize_css("font-family", "system-ui, sans-serif"),
            Some("system-ui, sans-serif")
        );
        assert!(sanitize_css("color", "24px").is_none());
        assert!(sanitize_css("display", "url(x)").is_none());
    }

    #[test]
    fn accepts_shorthands_of_several_lengths() {
        assert_eq!(sanitize_css("gap", "4px 24px"), Some("4px 24px"));
        assert_eq!(sanitize_css("gap", "4px 24px 1px"), None);
        assert_eq!(
            sanitize_css("padding", "96px var(--site-gutter)"),
            Some("96px var(--site-gutter)")
        );
        assert_eq!(sanitize_css("padding", "96px url(x)"), None);
        assert_eq!(
            sanitize_css("gap", "clamp(6px, 1vw, 14px) max(8px, 2%)"),
            Some("clamp(6px, 1vw, 14px) max(8px, 2%)")
        );
        assert_eq!(sanitize_css("gap", "calc(1px + 2px) solid"), None);
        assert_eq!(sanitize_css("border-width", "1px 0"), Some("1px 0"));
        assert_eq!(
            sanitize_css("border-radius", "8px 8px 0 0"),
            Some("8px 8px 0 0")
        );
        assert_eq!(sanitize_css("row-gap", "4px 24px"), None);
        assert_eq!(sanitize_css("border-radius", "8px solid"), None);
    }

    #[test]
    fn rejects_url_expression_and_breakout() {
        assert!(sanitize_css_value("url(https://x)").is_none());
        assert!(sanitize_css_value("expression(alert(1))").is_none());
        assert!(sanitize_css_value("red;position:fixed").is_none());
        assert!(sanitize_css_value("/* comment */ red").is_none());
        assert!(sanitize_css_value("image-set(\"x\" 1x)").is_none());
        assert!(sanitize_css_value("\\75rl(https://x)").is_none());
        assert!(sanitize_css_value("@import 'x'").is_none());
        assert!(sanitize_css_value("red}body{display:none").is_none());
    }

    #[test]
    fn camel_case_props_normalize() {
        assert_eq!(
            normalize_prop("backgroundImage").as_deref(),
            Some("background-image")
        );
        assert_eq!(normalize_prop("fontSize").as_deref(), Some("font-size"));
        assert_eq!(normalize_prop("FontSize").as_deref(), Some("font-size"));
        assert_eq!(
            normalize_prop("BackgroundImage").as_deref(),
            Some("background-image")
        );
        assert_eq!(normalize_prop("color").as_deref(), Some("color"));
        assert_eq!(
            normalize_prop("BACKGROUND-IMAGE").as_deref(),
            Some("background-image")
        );
        assert_eq!(normalize_prop("COLOR").as_deref(), Some("color"));
        assert_eq!(
            normalize_prop("BackGround-IMAGE").as_deref(),
            Some("background-image")
        );
        assert_eq!(
            normalize_prop("background_image").as_deref(),
            Some("background-image")
        );
        assert_eq!(normalize_prop("FONT_SIZE").as_deref(), Some("font-size"));
        assert_eq!(
            normalize_prop("BACKGROUND_IMAGE").as_deref(),
            Some("background-image")
        );
        assert!(normalize_prop("text").is_none());
        assert!(normalize_prop("aria-label").is_none());
        assert!(normalize_prop("NOT-A-PROP").is_none());
    }

    #[test]
    fn breakpoint_keys_normalize_and_keep_their_prefix() {
        assert_eq!(
            normalize_style_key("mobile:fontSize").as_deref(),
            Some("mobile:font-size")
        );
        assert_eq!(
            normalize_style_key("tablet:flex-direction").as_deref(),
            Some("tablet:flex-direction")
        );
        assert_eq!(normalize_style_key("color").as_deref(), Some("color"));
        for bad in [
            "print:color",
            "mobile:",
            "mobile:text",
            "mobile:tablet:color",
            "Mobile:color",
            ":color",
        ] {
            assert!(normalize_style_key(bad).is_none(), "{bad}");
        }
        assert_eq!(sanitize_style("mobile:color", "#fff"), Some("#fff"));
        assert!(sanitize_style("mobile:color", "url(x)").is_none());
        assert!(sanitize_style("mobile:onclick", "x").is_none());
    }

    #[test]
    fn css_prop_names() {
        assert!(is_css_prop("font-size"));
        assert!(is_css_prop("padding"));
        assert!(is_css_prop("color"));
        assert!(is_css_prop("background"));
        assert!(is_css_prop("border"));
        assert!(is_css_prop("transform"));
        assert!(!is_css_prop("text"));
        assert!(!is_css_prop("href"));
        assert!(!is_css_prop("level"));
        assert!(!is_css_prop("aria-label"));
    }

    #[test]
    fn states_take_only_the_properties_listed_for_them() {
        assert_eq!(
            normalize_style_key("mobile:hover:backgroundColor").as_deref(),
            Some("mobile:hover:background-color")
        );
        assert_eq!(sanitize_style("focus:color", "#fff"), Some("#fff"));
        for bad in ["hover:padding", "hover:mobile:color", "hover:focus:color"] {
            assert!(normalize_style_key(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn a_key_for_a_later_version_is_kept_but_has_no_meaning_yet() {
        for key in ["dark:color", "tablet:dark:hover:color", "disabled:opacity"] {
            assert!(is_reserved_key(key), "{key}");
            assert!(normalize_style_key(key).is_none(), "{key}");
            assert!(may_store(key, "#fff"), "{key}");
            assert!(!may_store(key, "url(https://x)"), "{key}");
        }
        for key in [
            "color",
            "mobile:color",
            "print:color",
            "dark:onclick",
            "dark:",
        ] {
            assert!(!is_reserved_key(key), "{key}");
        }
    }
}
