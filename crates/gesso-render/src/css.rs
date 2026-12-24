//! Atomic CSS: one short class per unique (breakpoint, property, value).

use crate::model::Style;
use gesso_core::blocks::Looks;
use gesso_core::css;
use gesso_core::design::{Design, Look};
use std::collections::BTreeMap;

/// Every rule a published page gets besides its own styles. The editor build
/// puts this same file in the canvas, so a rule added here shows in both. Keep
/// it free of looks: it only resets boxes and stops content from overflowing.
pub(crate) const RESET: &str = include_str!("base.css");

/// Where a declaration applies, in the order it is written: a window width
/// (0 all, 1 tablet, 2 phone), plus 3 for every state before it.
type Place = u8;

const WIDTHS: [Option<u32>; 3] = [None, Some(css::TABLET_MAX_PX), Some(css::MOBILE_MAX_PX)];
/// Pointing at something is not possible on a touch screen, where the state
/// would stay after a tap.
const STATES: [(&str, &str); 3] = [
    ("", ""),
    (":hover", "(hover:hover)"),
    (":focus-visible", ""),
];

#[derive(Debug, Default)]
pub(crate) struct CssIntern {
    map: BTreeMap<(Place, String, String), String>,
    decls: Vec<Decl>,
    looks: BTreeMap<(Looks, String), Style>,
}

#[derive(Debug)]
struct Decl {
    selector: String,
    of_look: bool,
    place: Place,
    prop: String,
    value: String,
}

/// Every declaration of a style with its place, checked.
fn declarations(style: &Style) -> impl Iterator<Item = (Place, String, String)> + '_ {
    let states = [Some(style), style.hover.as_deref(), style.focus.as_deref()];
    let places = states.into_iter().enumerate().flat_map(|(state, style)| {
        let widths = style.map(|s| [Some(s), s.tablet.as_deref(), s.mobile.as_deref()]);
        let widths = widths.into_iter().flatten().enumerate();
        widths.filter_map(move |(width, s)| Some(((state * 3 + width) as Place, s?)))
    });
    places.flat_map(|(place, style)| {
        style.props.iter().filter_map(move |(prop, value)| {
            let prop = css::normalize_prop(prop)?;
            let value = css::sanitize_css(&prop, value)?.to_owned();
            Some((place, prop, value))
        })
    })
}

impl CssIntern {
    pub(crate) fn add_style(&mut self, style: &Style) {
        use std::collections::btree_map::Entry;
        for key in declarations(style) {
            let Entry::Vacant(slot) = self.map.entry(key) else {
                continue;
            };
            let class = class_name(self.decls.len() as u32);
            let (place, prop, value) = slot.key().clone();
            self.decls.push(Decl {
                selector: format!(".{class}{}", STATES[usize::from(place / 3)].0),
                of_look: false,
                place,
                prop,
                value,
            });
            slot.insert(class);
        }
    }

    /// Write the rules of a text or button style, once.
    pub(crate) fn add_look(&mut self, family: Looks, look: &Look) {
        let key = (family, look.id.clone());
        self.looks
            .entry(key)
            .or_insert_with(|| Style::of(&look.style));
    }

    pub(crate) fn class_attr(&self, style: &Style) -> String {
        let classes: Vec<&str> = declarations(style)
            .filter_map(|key| self.map.get(&key).map(String::as_str))
            .collect();
        classes.join(" ")
    }

    pub(crate) fn emit(&self, include_reset: bool) -> String {
        let mut out = String::new();
        if include_reset {
            out.push_str(RESET);
        }
        // First, so that what a block sets itself comes after its look. For the
        // same reason a state does not count: `:where()`.
        let mut looks = Vec::new();
        for ((family, id), style) in &self.looks {
            for (place, prop, value) in declarations(style) {
                let state = STATES[usize::from(place / 3)].0;
                let state = match state {
                    "" => String::new(),
                    state => format!(":where({state})"),
                };
                looks.push(Decl {
                    selector: format!(".{}{state}", look_class(*family, id)),
                    of_look: true,
                    place,
                    prop,
                    value,
                });
            }
        }
        for decls in [&looks, &self.decls] {
            for place in 0..(STATES.len() * WIDTHS.len()) as Place {
                emit_place(&mut out, decls, place);
            }
        }
        out
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.decls.is_empty() && self.looks.is_empty()
    }
}

/// The class of a text or button style.
pub(crate) fn look_class(family: Looks, id: &str) -> String {
    match family {
        Looks::Text => format!("t-{id}"),
        Looks::Button => format!("b-{id}"),
    }
}

/// The rules of every text and button style, for the canvas.
pub(crate) fn all_looks(design: &Design) -> String {
    let mut intern = CssIntern::default();
    for family in [Looks::Text, Looks::Button] {
        for look in design.all_looks(family) {
            intern.add_look(family, look);
        }
    }
    intern.emit(false)
}

/// Classes tie on specificity, so rule order decides between `padding` and
/// `padding-top`. Sorting by property makes that the same for every node (the
/// shorthand first), whichever node used the declaration first.
fn emit_place(out: &mut String, decls: &[Decl], place: Place) {
    let mut rules: Vec<&Decl> = decls.iter().filter(|d| d.place == place).collect();
    if rules.is_empty() {
        return;
    }
    // Looks have several declarations each, and stay together.
    let look = |d: &Decl| d.of_look.then(|| d.selector.clone());
    rules.sort_by(|a, b| (look(a), &a.prop).cmp(&(look(b), &b.prop)));
    let hover = STATES[usize::from(place / 3)].1;
    let media = match (WIDTHS[usize::from(place % 3)], hover) {
        (None, hover) => hover.to_owned(),
        (Some(px), "") => format!("(max-width:{px}px)"),
        (Some(px), hover) => format!("{hover} and (max-width:{px}px)"),
    };
    if !media.is_empty() {
        out.push_str("@media ");
        out.push_str(&media);
        out.push('{');
    }
    let mut before = "";
    for d in rules {
        if d.selector == before {
            out.pop();
            out.push(';');
        } else {
            out.push_str(&d.selector);
            out.push('{');
        }
        before = &d.selector;
        out.push_str(&d.prop);
        out.push(':');
        out.push_str(&d.value);
        out.push('}');
    }
    if !media.is_empty() {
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

#[cfg(test)]
fn sanitize_css_value(raw: &str) -> Option<String> {
    gesso_core::css::sanitize_css_value(raw).map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gesso_core::css::normalize_prop;

    fn style(props: &[(&str, &str)]) -> Style {
        let props = props.iter().map(|(k, v)| ((*k).into(), (*v).into()));
        Style::of(&props.collect())
    }

    #[test]
    fn states_come_after_every_width() {
        let s = style(&[
            ("color", "#ff0000"),
            ("mobile:color", "#0000ff"),
            ("hover:color", "#00ff00"),
            ("mobile:hover:color", "#000000"),
            ("focus:color", "#ffffff"),
            ("hover:background-color", "url(x)"),
        ]);
        let mut intern = CssIntern::default();
        intern.add_style(&s);
        intern.add_style(&s);
        assert_eq!(
            intern.emit(false),
            ".a{color:#ff0000}@media (max-width:480px){.b{color:#0000ff}}\
             @media (hover:hover){.c:hover{color:#00ff00}}\
             @media (hover:hover) and (max-width:480px){.d:hover{color:#000000}}\
             .e:focus-visible{color:#ffffff}"
        );
        assert_eq!(intern.class_attr(&s), "a b c d e");
    }

    /// What a block sets itself wins over its look, also while it is hovered.
    #[test]
    fn looks_come_first_and_do_not_outweigh_the_block() {
        let mut intern = CssIntern::default();
        intern.add_style(&style(&[("color", "#ff0000")]));
        let design = Design::built_in();
        let main = design.look(Looks::Button, "quiet").unwrap();
        intern.add_look(Looks::Button, main);
        intern.add_look(Looks::Button, main);
        let css = intern.emit(false);
        assert_eq!(css.matches(".b-quiet{").count(), 1, "{css}");
        assert!(css.contains("align-self:flex-start;background-color:transparent;color:"));
        assert!(css.contains("@media (hover:hover){.b-quiet:where(:hover){color:"));
        assert!(css.find(".b-quiet").unwrap() < css.find(".a{color:#ff0000}").unwrap());
        let all = all_looks(&Design::default());
        for family in [Looks::Text, Looks::Button] {
            for look in design.looks(family) {
                assert!(all.contains(&format!(".{}{{", look_class(family, &look.id))));
            }
        }
    }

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
                if let Some(prop) = gesso_core::css::normalize_prop(key) {
                    assert!(
                        gesso_core::css::sanitize_css(&prop, raw).is_none(),
                        "{key} {raw}"
                    );
                }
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
    fn a_shorthand_never_overrides_a_longhand_from_an_earlier_node() {
        let style = |props: &[(&str, &str)]| Style {
            props: props
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
            ..Style::default()
        };
        let mut intern = CssIntern::default();
        intern.add_style(&style(&[("padding-top", "4px")]));
        intern.add_style(&style(&[("padding", "9px"), ("padding-top", "4px")]));
        let css = intern.emit(false);
        assert!(
            css.find("padding:9px") < css.find("padding-top:4px"),
            "{css}"
        );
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
