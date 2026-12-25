//! Per-property CSS allowlist for style props stored on nodes.
//!
//! Values must parse for the property they are assigned to. Backslashes,
//! comments, `@`, `<`, `{`, `}`, `;`, and any function not on the list are
//! rejected so a style string cannot fetch a remote resource or break out of
//! a declaration.

use serde::Deserialize;
use std::collections::BTreeMap;
use std::fmt;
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
    /// The names of the site design that fit, as in
    /// [`Group::as_str`](crate::design::Group::as_str).
    pub theme: Option<String>,
    /// Whether it may differ in a state, such as while a link is pointed at.
    pub states: bool,
    /// What it takes. Any safe text when it is absent.
    pub value: Option<Takes>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum Takes {
    Kind(Kind),
    OneOf(Vec<String>),
}

/// Kinds of value. The editor checks the same ones in `editor/src/panels/design/controls.tsx`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Color,
    /// A colour or a gradient.
    Paint,
    Length,
    /// One to four lengths.
    Box,
    /// One or two lengths.
    Gap,
    Line,
    Opacity,
    Weight,
    Integer,
    /// One or more, with commas between them.
    Shadow,
    Filter,
    Transform,
    Transition,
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

/// What may stand before and in a style, from `grammar.json`. The editor and
/// the canvas read the same file.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Grammar {
    widths: Widths,
    /// In the order they are written: a later one wins.
    states: Vec<State>,
    /// Conditions a later version will know. A key that names one is refused in
    /// an edit, kept where it is already stored, and never published, so pages
    /// need no migration once it gets a meaning.
    later: Vec<String>,
    functions: Functions,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Widths {
    tablet: u32,
    mobile: u32,
}

/// Functions every property takes, and those of one kind of value.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Functions {
    any: Vec<String>,
    paint: Vec<String>,
    filter: Vec<String>,
    transform: Vec<String>,
    transition: Vec<String>,
}

/// When a style applies that is not there all the time.
#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct State {
    pub id: String,
    /// What stands before and after the class of a block in a selector. Neither
    /// for `enter`, which is where a block comes from when it scrolls into view.
    #[serde(default)]
    pub before: String,
    #[serde(default)]
    pub after: String,
    #[serde(default)]
    pub media: String,
    pub on: Applies,
    /// The only properties it takes. Those with `states` when it is empty.
    #[serde(default)]
    only: Vec<String>,
    /// Properties it takes besides.
    #[serde(default)]
    also: Vec<String>,
}

/// Which blocks have a state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Applies {
    Blocks,
    /// Those a visitor can press.
    Links,
    /// Those that open.
    Folds,
}

impl State {
    fn takes(&self, prop: &str) -> bool {
        if !self.only.is_empty() {
            return self.only.iter().any(|one| one == prop);
        }
        self.also.iter().any(|one| one == prop) || style_prop(prop).is_some_and(|p| p.states)
    }

    /// The properties it takes when it does not take every one with `states`.
    #[must_use]
    pub fn only(&self) -> &[String] {
        &self.only
    }

    /// Whether it says where a block comes from, not how it looks.
    #[must_use]
    pub fn is_enter(&self) -> bool {
        self.id == "enter"
    }
}

static GRAMMAR: LazyLock<Grammar> = LazyLock::new(|| {
    serde_json::from_str(include_str!("grammar.json")).expect("grammar.json says how styles read")
});

/// Every state in the order it is written.
#[must_use]
pub fn states() -> &'static [State] {
    &GRAMMAR.states
}

/// The window widths up to which a style applies, by [`Key::width`]. A key
/// without one applies at every width, and `mobile:` wins over `tablet:`.
#[must_use]
pub fn widths() -> [Option<u32>; 3] {
    [
        None,
        Some(GRAMMAR.widths.tablet),
        Some(GRAMMAR.widths.mobile),
    ]
}

const NAMED_COLOR: &[&str] = &[
    "black",
    "currentcolor",
    "inherit",
    "initial",
    "transparent",
    "unset",
    "white",
];

const WIDTH_NAMES: [&str; 3] = ["", "tablet:", "mobile:"];
const DARK: &str = "dark:";

/// A style key: `[tablet:|mobile:][dark:][state:]property`. What stands further
/// back in this list of conditions wins: a state over dark over a width.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Key<'a> {
    /// 0 for every width, 1 for `tablet:`, 2 for `mobile:`.
    pub width: usize,
    /// Only in dark mode.
    pub dark: bool,
    /// The number of the state in [`states`].
    pub state: Option<usize>,
    pub prop: &'a str,
}

impl<'a> Key<'a> {
    #[must_use]
    pub fn split(key: &'a str) -> Self {
        let (width, rest) = (1..WIDTH_NAMES.len())
            .find_map(|width| Some((width, key.strip_prefix(WIDTH_NAMES[width])?)))
            .unwrap_or((0, key));
        let (dark, rest) = match rest.strip_prefix(DARK) {
            Some(rest) => (true, rest),
            None => (false, rest),
        };
        let found = rest.split_once(':').and_then(|(id, prop)| {
            let state = states().iter().position(|state| state.id == id)?;
            Some((state, prop))
        });
        let (state, prop) = found.map_or((None, rest), |(state, prop)| (Some(state), prop));
        Self {
            width,
            dark,
            state,
            prop,
        }
    }

    #[must_use]
    pub fn when(&self) -> Option<&'static State> {
        states().get(self.state?)
    }
}

impl fmt::Display for Key<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(WIDTH_NAMES[self.width])?;
        if self.dark {
            f.write_str(DARK)?;
        }
        if let Some(state) = self.when() {
            write!(f, "{}:", state.id)?;
        }
        f.write_str(self.prop)
    }
}

/// [`normalize_prop`] for a style-map key, keeping its prefixes. A state only
/// takes the properties that are listed for it.
pub fn normalize_style_key(raw: &str) -> Option<String> {
    let key = Key::split(raw);
    let prop = normalize_prop(key.prop)?;
    if let Some(state) = key.when() {
        let anywhere = key.width == 0 && !key.dark;
        if !state.takes(&prop) || (state.is_enter() && !anywhere) {
            return None;
        }
    }
    Some(Key { prop: &prop, ..key }.to_string())
}

/// Whether `key` is written for a later version: see `later` in `grammar.json`.
#[must_use]
pub fn is_reserved_key(key: &str) -> bool {
    let mut parts: Vec<&str> = key.split(':').collect();
    let prop = parts.pop().unwrap_or_default();
    let known = |p: &&str| {
        matches!(*p, "tablet" | "mobile" | "dark") || states().iter().any(|state| state.id == **p)
    };
    let later = |p: &&str| GRAMMAR.later.iter().any(|one| one == *p);
    normalize_prop(prop).is_some()
        && parts.iter().all(|p| known(p) || later(p))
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
    tokens_ok(v, &[]).then_some(v)
}

/// Per-property allowlist: tokens must be safe *and* match the property.
pub fn sanitize_css<'a>(prop: &str, raw: &'a str) -> Option<&'a str> {
    let v = raw.trim();
    let takes = style_prop(prop).and_then(|prop| prop.value.as_ref());
    let functions = &GRAMMAR.functions;
    let more: &[String] = match takes {
        Some(Takes::Kind(Kind::Paint)) => &functions.paint,
        Some(Takes::Kind(Kind::Filter)) => &functions.filter,
        Some(Takes::Kind(Kind::Transform)) => &functions.transform,
        Some(Takes::Kind(Kind::Transition)) => &functions.transition,
        _ => &[],
    };
    (tokens_ok(v, more) && takes.is_none_or(|takes| value_ok(takes, v))).then_some(v)
}

fn tokens_ok(v: &str, more: &[String]) -> bool {
    if v.is_empty() || v.len() > 256 || v.contains("/*") {
        return false;
    }
    if v.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return false;
    }
    let known = |word: &str| GRAMMAR.functions.any.iter().chain(more).any(|f| f == word);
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
                if !known(&word) {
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

fn value_ok(takes: &Takes, v: &str) -> bool {
    if v.len() >= 4 && v.as_bytes()[..4].eq_ignore_ascii_case(b"var(") {
        return true;
    }
    let kind = match takes {
        Takes::OneOf(options) => return options.iter().any(|o| eq(v, o)),
        Takes::Kind(kind) => kind,
    };
    match kind {
        Kind::Color => is_color(v),
        Kind::Paint => is_color(v) || is_gradient(v),
        Kind::Length => is_length(v),
        Kind::Box => is_box(v),
        Kind::Gap => is_box(v) && parts(v).count() <= 2,
        Kind::Line => is_length(v) || is_number(v),
        Kind::Opacity => is_opacity(v),
        Kind::Weight => is_weight(v),
        Kind::Integer => is_int(v) || eq(v, "auto"),
        Kind::Shadow => eq(v, "none") || layers(v).all(is_shadow),
        // Older pages hold words here that a browser ignores.
        Kind::Filter | Kind::Transform => {
            !v.contains('(') || parts(v).all(|part| part.ends_with(')'))
        }
        Kind::Transition => true,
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
    [
        "linear-",
        "radial-",
        "conic-",
        "repeating-linear-",
        "repeating-radial-",
    ]
    .iter()
    .any(|kind| {
        l.strip_prefix(kind)
            .is_some_and(|rest| rest.starts_with("gradient("))
    })
}

fn is_color(v: &str) -> bool {
    if v.as_bytes().first() == Some(&b'#') {
        let h = &v[1..];
        return matches!(h.len(), 3 | 4 | 6 | 8) && h.bytes().all(|b| b.is_ascii_hexdigit());
    }
    let l = v.to_ascii_lowercase();
    if l.starts_with("rgb(")
        || l.starts_with("rgba(")
        || l.starts_with("hsl(")
        || l.starts_with("hsla(")
        || l.starts_with("oklch(")
        || l.starts_with("color-mix(")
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

/// Split where `at` says so, but not inside brackets.
fn split_outside(v: &str, at: impl Fn(char) -> bool) -> impl Iterator<Item = &str> {
    let mut depth = 0i32;
    v.split(move |c: char| {
        depth += i32::from(c == '(') - i32::from(c == ')');
        depth == 0 && at(c)
    })
}

/// Parts between spaces, leaving the spaces inside `clamp(1px, 2vw, 3px)` alone.
fn parts(v: &str) -> impl Iterator<Item = &str> {
    split_outside(v, |c| c.is_ascii_whitespace()).filter(|part| !part.is_empty())
}

/// Several values with commas between them.
fn layers(v: &str) -> impl Iterator<Item = &str> {
    split_outside(v, |c| c == ',').map(str::trim)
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
    let mut rest = v;
    if rest.len() >= 6 && rest.as_bytes()[..6].eq_ignore_ascii_case(b"inset ") {
        rest = rest[6..].trim_start();
    }
    let all: Vec<&str> = parts(rest).collect();
    // The colour comes last. A name can stand for either.
    let (lengths, color) = match all.split_last() {
        Some((last, lengths)) if is_color(last) || !is_length(last) || all.len() > 4 => {
            (lengths, Some(*last))
        }
        _ => (&all[..], None),
    };
    let named = |v: &str| v.to_ascii_lowercase().starts_with("var(--");
    (2..=4).contains(&lengths.len())
        && lengths.iter().all(|v| is_length(v))
        && color.is_none_or(|v| is_color(v) || named(v))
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
    fn effects_take_their_own_functions_and_no_others() {
        for (prop, value) in [
            ("filter", "blur(4px) brightness(80%)"),
            ("backdrop-filter", "blur(12px)"),
            ("transform", "translateY(-4px) rotate(2deg)"),
            ("transition", "transform 200ms cubic-bezier(.2, 0, 0, 1)"),
            (
                "background-image",
                "conic-gradient(from 45deg, var(--site-accent), #fff)",
            ),
            (
                "box-shadow",
                "0 1px 2px rgb(0 0 0 / 12%), inset 0 0 0 1px var(--site-line)",
            ),
            ("box-shadow", "0 8px 24px 0 var(--site-line)"),
            ("color", "oklch(from #222 max(.78, l) c h)"),
            ("text-wrap", "balance"),
        ] {
            assert_eq!(sanitize_css(prop, value), Some(value), "{prop}: {value}");
        }
        for (prop, value) in [
            ("color", "blur(4px)"),
            ("filter", "url(#x)"),
            ("filter", "blur(4px) red"),
            ("transform", "perspective(4px)"),
            ("background-color", "conic-gradient(#000, #fff)"),
            ("box-shadow", "0 1px 2px 0 0 #000"),
            ("box-shadow", "none, 0 1px 2px"),
            ("text-wrap", "tidy"),
            ("mix-blend-mode", "lighter"),
        ] {
            assert!(sanitize_css(prop, value).is_none(), "{prop}: {value}");
        }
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
        for good in [
            "tablet:dark:hover:color",
            "dark:background-color",
            "parent-hover:transform",
            "current:font-weight",
            "visited:color",
            "enter:opacity",
        ] {
            assert_eq!(normalize_style_key(good).as_deref(), Some(good));
        }
        for bad in [
            "hover:padding",
            "hover:mobile:color",
            "hover:focus:color",
            "hover:dark:color",
            "dark:tablet:color",
            "hover:font-weight",
            "visited:opacity",
            "enter:color",
            "mobile:enter:opacity",
            "dark:enter:opacity",
        ] {
            assert!(normalize_style_key(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn a_key_for_a_later_version_is_kept_but_has_no_meaning_yet() {
        for key in [
            "checked:color",
            "tablet:dark:checked:color",
            "disabled:opacity",
        ] {
            assert!(is_reserved_key(key), "{key}");
            assert!(normalize_style_key(key).is_none(), "{key}");
            assert!(may_store(key, "#fff"), "{key}");
            assert!(!may_store(key, "url(https://x)"), "{key}");
        }
        for key in [
            "color",
            "mobile:color",
            "print:color",
            "disabled:onclick",
            "disabled:",
        ] {
            assert!(!is_reserved_key(key), "{key}");
        }
    }
}
