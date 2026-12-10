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
            let Some(value) = gesso_core::css::sanitize_css(&prop, value).map(str::to_string)
            else {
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
            let Some(value) = gesso_core::css::sanitize_css(&prop, value).map(str::to_string)
            else {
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
    gesso_core::css::normalize_prop(raw)
}

#[cfg(test)]
fn sanitize_css_value(raw: &str) -> Option<String> {
    gesso_core::css::sanitize_css_value(raw).map(str::to_string)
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
    fn shared_payloads() {
        #[derive(serde::Deserialize)]
        struct Payloads {
            #[serde(rename = "rejectKeys")]
            reject_keys: Vec<String>,
            reject: Vec<String>,
            accept: Vec<(String, String)>,
        }
        let p: Payloads =
            serde_json::from_str(include_str!("../../gesso-core/src/css_reject.json")).unwrap();
        for raw in &p.reject {
            assert!(sanitize_css_value(raw).is_none(), "{raw}");
            for key in &p.reject_keys {
                let Some(prop) = gesso_core::css::normalize_prop(key) else {
                    panic!("{key} should normalize");
                };
                assert!(
                    gesso_core::css::sanitize_css(&prop, raw).is_none(),
                    "{key} {raw}"
                );
            }
        }
        for (prop, value) in &p.accept {
            assert!(
                gesso_core::css::sanitize_css(prop, value).is_some(),
                "{prop} {value}"
            );
        }
    }

    #[test]
    fn camel_case_props_normalize() {
        assert_eq!(normalize_prop("fontSize").as_deref(), Some("font-size"));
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
