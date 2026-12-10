//! Atomic CSS: one short class per unique (breakpoint, property, value).

use crate::model::Style;
use std::collections::BTreeMap;

/// Tiny reset inlined with the page stylesheet.
pub(crate) const RESET: &str =
    "*{box-sizing:border-box}body{margin:0}img{max-width:100%;height:auto}";

pub(crate) const TABLET_MAX_PX: u32 = 768;
pub(crate) const MOBILE_MAX_PX: u32 = 480;

const BASE: u8 = 0;
const TABLET: u8 = 1;
const MOBILE: u8 = 2;

/// Sorted allowlist. Unknown properties are dropped, not emitted.
static ALLOWED_PROPS: &[&str] = &[
    "align-items",
    "align-self",
    "aspect-ratio",
    "background",
    "background-color",
    "background-image",
    "background-position",
    "background-repeat",
    "background-size",
    "border",
    "border-bottom",
    "border-color",
    "border-left",
    "border-radius",
    "border-right",
    "border-style",
    "border-top",
    "border-width",
    "bottom",
    "box-shadow",
    "color",
    "column-gap",
    "cursor",
    "display",
    "filter",
    "flex",
    "flex-basis",
    "flex-direction",
    "flex-grow",
    "flex-shrink",
    "flex-wrap",
    "font-family",
    "font-size",
    "font-style",
    "font-weight",
    "gap",
    "grid-column",
    "grid-row",
    "grid-template-columns",
    "grid-template-rows",
    "height",
    "justify-content",
    "left",
    "letter-spacing",
    "line-height",
    "margin",
    "margin-bottom",
    "margin-left",
    "margin-right",
    "margin-top",
    "max-height",
    "max-width",
    "min-height",
    "min-width",
    "object-fit",
    "object-position",
    "opacity",
    "order",
    "overflow",
    "overflow-wrap",
    "overflow-x",
    "overflow-y",
    "padding",
    "padding-bottom",
    "padding-left",
    "padding-right",
    "padding-top",
    "position",
    "right",
    "row-gap",
    "text-align",
    "text-decoration",
    "text-overflow",
    "text-transform",
    "top",
    "transform",
    "transition",
    "visibility",
    "white-space",
    "width",
    "word-break",
    "z-index",
];

#[derive(Debug, Default)]
pub(crate) struct CssIntern {
    map: BTreeMap<(u8, String, String), String>,
    decls: Vec<Decl>,
}

#[derive(Debug)]
struct Decl {
    class: String,
    media: u8,
    prop: String,
    value: String,
}

impl CssIntern {
    pub(crate) fn add_style(&mut self, style: &Style) {
        self.add_props(BASE, &style.props);
        if let Some(tablet) = &style.tablet {
            self.add_style_at(TABLET, tablet);
        }
        if let Some(mobile) = &style.mobile {
            self.add_style_at(MOBILE, mobile);
        }
    }

    fn add_style_at(&mut self, media: u8, style: &Style) {
        self.add_props(media, &style.props);
    }

    fn add_props(&mut self, media: u8, props: &BTreeMap<String, String>) {
        for (prop, value) in props {
            let Some(prop) = normalize_prop(prop) else {
                continue;
            };
            let Some(value) = sanitize_css_value(value) else {
                continue;
            };
            self.intern(media, prop, value);
        }
    }

    fn intern(&mut self, media: u8, prop: String, value: String) {
        use std::collections::btree_map::Entry;
        match self.map.entry((media, prop, value)) {
            Entry::Occupied(_) => {}
            Entry::Vacant(slot) => {
                let class = class_name(self.decls.len() as u32);
                let (media, prop, value) = slot.key().clone();
                slot.insert(class.clone());
                self.decls.push(Decl {
                    class,
                    media,
                    prop,
                    value,
                });
            }
        }
    }

    pub(crate) fn class_attr(&self, style: &Style) -> String {
        let mut classes = Vec::new();
        self.collect_classes(BASE, &style.props, &mut classes);
        if let Some(tablet) = &style.tablet {
            self.collect_classes(TABLET, &tablet.props, &mut classes);
        }
        if let Some(mobile) = &style.mobile {
            self.collect_classes(MOBILE, &mobile.props, &mut classes);
        }
        classes.join(" ")
    }

    fn collect_classes(
        &self,
        media: u8,
        props: &BTreeMap<String, String>,
        classes: &mut Vec<String>,
    ) {
        for (prop, value) in props {
            let Some(prop) = normalize_prop(prop) else {
                continue;
            };
            let Some(value) = sanitize_css_value(value) else {
                continue;
            };
            if let Some(class) = self.map.get(&(media, prop, value)) {
                classes.push(class.clone());
            }
        }
    }

    pub(crate) fn emit(&self, include_reset: bool) -> String {
        let mut out = String::new();
        if include_reset {
            out.push_str(RESET);
        }
        emit_media(&mut out, &self.decls, BASE, None);
        emit_media(&mut out, &self.decls, TABLET, Some(TABLET_MAX_PX));
        emit_media(&mut out, &self.decls, MOBILE, Some(MOBILE_MAX_PX));
        out
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.decls.is_empty()
    }
}

fn emit_media(out: &mut String, decls: &[Decl], media: u8, max_px: Option<u32>) {
    let any = decls.iter().any(|d| d.media == media);
    if !any {
        return;
    }
    if let Some(px) = max_px {
        out.push_str("@media (max-width:");
        out.push_str(&px.to_string());
        out.push_str("px){");
    }
    for d in decls {
        if d.media != media {
            continue;
        }
        out.push('.');
        out.push_str(&d.class);
        out.push('{');
        out.push_str(&d.prop);
        out.push(':');
        out.push_str(&d.value);
        out.push('}');
    }
    if max_px.is_some() {
        out.push('}');
    }
}

fn class_name(mut n: u32) -> String {
    let mut s = String::new();
    loop {
        s.insert(0, char::from(b'a' + (n % 26) as u8));
        n /= 26;
        if n == 0 {
            break;
        }
        n -= 1;
    }
    s
}

fn normalize_prop(raw: &str) -> Option<String> {
    let mut out = String::with_capacity(raw.len() + 4);
    for (i, c) in raw.chars().enumerate() {
        if c.is_ascii_uppercase() {
            if i > 0 {
                out.push('-');
            }
            out.extend(c.to_lowercase());
        } else if c == '_' {
            out.push('-');
        } else if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' {
            out.push(c);
        } else {
            return None;
        }
    }
    if ALLOWED_PROPS.binary_search(&out.as_str()).is_ok() {
        Some(out)
    } else {
        None
    }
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

/// Allowlist check for a CSS value: plain tokens, quoted font names and a few
/// safe functions. Anything else is dropped.
pub(crate) fn sanitize_css_value(raw: &str) -> Option<String> {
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
    Some(v.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn class_names_are_short() {
        assert_eq!(class_name(0), "a");
        assert_eq!(class_name(25), "z");
        assert_eq!(class_name(26), "aa");
    }

    #[test]
    fn drops_css_breakout() {
        assert!(sanitize_css_value("red;}</style><script>").is_none());
        assert!(sanitize_css_value("url(https://x)").is_none());
        assert_eq!(sanitize_css_value("24px").as_deref(), Some("24px"));
        assert_eq!(
            sanitize_css_value("12px 20px").as_deref(),
            Some("12px 20px")
        );
        assert_eq!(sanitize_css_value("#6d28d9").as_deref(), Some("#6d28d9"));
    }

    #[test]
    fn rejects_declaration_injection_and_image_set() {
        assert!(sanitize_css_value(
            "red;position:fixed;top:0;left:0;width:100vw;height:100vh;z-index:99999"
        )
        .is_none());
        assert!(sanitize_css_value(r#"image-set("https://evil.test/t.png" 1x)"#).is_none());
        assert!(sanitize_css_value(r#"-webkit-image-set("https://evil.test/t.png" 1x)"#).is_none());
        assert!(sanitize_css_value(r#"cross-fade("https://evil.test/t.png")"#).is_none());
        assert!(sanitize_css_value("rgb(0,0,0").is_none());
        assert!(sanitize_css_value("\"unclosed").is_none());
        assert!(sanitize_css_value("/* comment */ red").is_none());
    }

    #[test]
    fn camel_case_props_normalize() {
        assert_eq!(normalize_prop("fontSize").as_deref(), Some("font-size"));
        assert!(normalize_prop("content").is_none());
    }

    #[test]
    fn shared_decls_share_classes() {
        let mut intern = CssIntern::default();
        let mut a = Style::default();
        a.props.insert("color".into(), "#111".into());
        let mut b = Style::default();
        b.props.insert("color".into(), "#111".into());
        intern.add_style(&a);
        intern.add_style(&b);
        assert_eq!(intern.decls.len(), 1);
        assert_eq!(intern.class_attr(&a), intern.class_attr(&b));
    }
}
