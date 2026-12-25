//! Atomic CSS: one short class per unique (breakpoint, property, value).

use crate::dark::{Mode, SUPPORTED};
use crate::model::Style;
use gesso_core::blocks::Looks;
use gesso_core::css::{self, Key, State};
use gesso_core::design::{Design, Look};
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// Every rule a published page gets besides its own styles. The editor build
/// puts this same file in the canvas, so a rule added here shows in both. Keep
/// it free of looks: it only resets boxes and stops content from overflowing.
pub(crate) const RESET: &str = include_str!("base.css");

/// Where a declaration applies, in the order it is written: the state, then
/// dark mode, then the window width.
type Place = u8;

const WIDTHS: Place = 3;
const MODES: Place = 2;
/// How a block scrolls into view stands in this place as one declaration.
const ENTER: &str = "enter";

fn place_of(key: &Key) -> Place {
    let state = key.state.map_or(0, |state| state + 1);
    ((state * usize::from(MODES) + usize::from(key.dark)) * usize::from(WIDTHS) + key.width)
        as Place
}

fn state_of(place: Place) -> Option<&'static State> {
    css::states().get(usize::from(place / WIDTHS / MODES).checked_sub(1)?)
}

fn is_dark(place: Place) -> bool {
    place / WIDTHS % MODES == 1
}

#[derive(Debug, Default)]
pub(crate) struct CssIntern {
    /// How dark mode is asked for. Its rules are left out without it.
    dark: Option<Mode>,
    /// The page is read in the other direction than its design was made for.
    mirrored: bool,
    map: BTreeMap<(Place, String, String), String>,
    decls: Vec<Decl>,
    looks: BTreeMap<(Looks, String), Worn>,
}

#[derive(Debug)]
struct Worn {
    /// Of two block styles the one further down the list wins.
    order: usize,
    style: Style,
}

#[derive(Debug)]
struct Decl {
    /// Without its dot.
    class: String,
    of_look: Option<usize>,
    place: Place,
    prop: String,
    value: String,
}

impl Decl {
    /// A state of a look does not count for the specificity: `:where()`.
    fn selector(&self, mode: &str) -> String {
        let class = &self.class;
        let (before, after) = state_of(self.place).map_or(("", ""), |s| (&*s.before, &*s.after));
        if self.of_look.is_none() {
            return format!("{mode}{before}.{class}{after}");
        }
        let before = match before.strip_suffix('>') {
            Some(parent) => format!(":where({parent})>"),
            None => String::new(),
        };
        let after = match after {
            "" => String::new(),
            after => format!(":where({after})"),
        };
        format!("{mode}{before}.{class}{after}")
    }
}

impl CssIntern {
    pub(crate) fn new(dark: Option<Mode>) -> Self {
        Self {
            dark,
            ..Self::default()
        }
    }

    pub(crate) fn mirrored(mut self, mirrored: bool) -> Self {
        self.mirrored = mirrored;
        self
    }

    /// Every declaration of a style with its place, checked, in order.
    fn declarations(&self, style: &Style) -> Vec<(Place, String, String)> {
        let mut out = Vec::with_capacity(style.props.len() + style.when.len());
        let mut enter = String::new();
        for (key, value) in style.props.iter().chain(&style.when) {
            let Some(normal) = css::normalize_style_key(key) else {
                continue;
            };
            let key = Key::split(&normal);
            let Some(value) = css::sanitize_css(key.prop, value) else {
                continue;
            };
            if key.dark && self.dark.is_none() {
                continue;
            }
            if key.when().is_some_and(State::is_enter) {
                if !enter.is_empty() {
                    enter.push(';');
                }
                let _ = write!(enter, "{}:{value}", key.prop);
                continue;
            }
            let (prop, value) = match self.mirrored {
                true => gesso_core::mirror::mirror(key.prop, value),
                false => (key.prop.into(), value.into()),
            };
            out.push((place_of(&key), prop.into_owned(), value.into_owned()));
        }
        out.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
        if !enter.is_empty() {
            let states = css::states().iter();
            let place = states.take_while(|state| !state.is_enter()).count() + 1;
            let place = place as Place * MODES * WIDTHS;
            out.push((place, ENTER.to_owned(), enter));
        }
        out
    }

    pub(crate) fn add_style(&mut self, style: &Style) {
        use std::collections::btree_map::Entry;
        for key in self.declarations(style) {
            let Entry::Vacant(slot) = self.map.entry(key) else {
                continue;
            };
            // Forms call the field that only robots fill in `hp`.
            let next = self.decls.len() as u32;
            let class = class_name(next + u32::from(next >= HP));
            let (place, prop, value) = slot.key().clone();
            self.decls.push(Decl {
                class: class.clone(),
                of_look: None,
                place,
                prop,
                value,
            });
            slot.insert(class);
        }
    }

    /// Write the rules of a style of the site, once. `order` is its place among
    /// the block styles.
    pub(crate) fn add_look(&mut self, family: Looks, order: usize, look: &Look) {
        let key = (family, look.id.clone());
        self.looks.entry(key).or_insert_with(|| Worn {
            order,
            style: Style::of(&look.style),
        });
    }

    pub(crate) fn class_attr(&self, style: &Style) -> String {
        let all = self.declarations(style);
        let classes: Vec<&str> = all
            .iter()
            .filter_map(|key| self.map.get(key).map(String::as_str))
            .collect();
        classes.join(" ")
    }

    pub(crate) fn emit(&self, include_reset: bool) -> String {
        let mut out = String::new();
        if include_reset {
            out.push_str(RESET);
        }
        // First what a block wears, so that what it sets itself comes after.
        let (mut looks, mut classes) = (Vec::new(), Vec::new());
        for ((family, id), worn) in &self.looks {
            let to = match family {
                Looks::Block => &mut classes,
                Looks::Text | Looks::Button => &mut looks,
            };
            for (place, prop, value) in self.declarations(&worn.style) {
                to.push(Decl {
                    class: look_class(*family, id),
                    of_look: Some(worn.order),
                    place,
                    prop,
                    value,
                });
            }
        }
        for decls in [&looks, &classes, &self.decls] {
            for place in 0..=(css::states().len() as Place + 1) * MODES * WIDTHS {
                self.emit_place(&mut out, decls, place);
            }
        }
        out
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.decls.is_empty() && self.looks.is_empty()
    }

    /// Classes tie on specificity, so rule order decides between `padding` and
    /// `padding-top`. Sorting by property makes that the same for every node
    /// (the shorthand first), whichever node used the declaration first.
    fn emit_place(&self, out: &mut String, decls: &[Decl], place: Place) {
        let mut rules: Vec<&Decl> = decls.iter().filter(|d| d.place == place).collect();
        if rules.is_empty() {
            return;
        }
        // Looks have several declarations each, and stay together.
        let look = |d: &Decl| d.of_look.map(|order| (order, d.class.clone()));
        rules.sort_by(|a, b| (look(a), &a.prop).cmp(&(look(b), &b.prop)));
        let state = state_of(place);
        if state.is_some_and(State::is_enter) {
            return emit_enter(out, &rules);
        }
        let state = state.map_or("", |state| &*state.media);
        let media = match (css::widths()[usize::from(place % WIDTHS)], state) {
            (None, state) => state.to_owned(),
            (Some(px), "") => format!("(max-width:{px}px)"),
            (Some(px), state) => format!("{state} and (max-width:{px}px)"),
        };
        let mut around = |outer: &[&str], mode: &str| {
            let media = match media.is_empty() {
                true => String::new(),
                false => format!("@media {media}"),
            };
            let mut open = 0;
            for rule in outer.iter().chain([&&*media]).filter(|r| !r.is_empty()) {
                let _ = write!(out, "{rule}{{");
                open += 1;
            }
            write_rules(out, &rules, mode);
            out.extend(std::iter::repeat_n('}', open));
        };
        match self.dark.filter(|_| is_dark(place)) {
            None => around(&[], ""),
            Some(dark) => {
                for (asked, mode) in dark.places() {
                    around(&[SUPPORTED, asked], mode);
                }
            }
        }
    }
}

fn write_rules(out: &mut String, rules: &[&Decl], mode: &str) {
    let mut before = String::new();
    for d in rules {
        let selector = d.selector(mode);
        if selector == before {
            out.pop();
            out.push(';');
        } else {
            out.push_str(&selector);
            out.push('{');
            before = selector;
        }
        out.push_str(&d.prop);
        out.push(':');
        out.push_str(&d.value);
        out.push('}');
    }
}

/// Blocks move into place while they scroll into the window. A browser that
/// cannot tie this to scrolling, and a visitor who asked for less movement, get
/// the block as it is.
fn emit_enter(out: &mut String, rules: &[&Decl]) {
    for d in rules {
        let _ = write!(out, "@keyframes enter-{}{{from{{{}}}}}", d.class, d.value);
    }
    out.push_str(
        "@media (prefers-reduced-motion:no-preference){@supports (animation-timeline:view()){",
    );
    for d in rules {
        let class = &d.class;
        let _ = write!(
            out,
            ".{class}{{animation:enter-{class} linear both;animation-timeline:view();animation-range:entry 0% entry min(100%,240px)}}"
        );
    }
    out.push_str("}}");
}

/// The class of a style of the site.
pub(crate) fn look_class(family: Looks, id: &str) -> String {
    match family {
        Looks::Text => format!("t-{id}"),
        Looks::Button => format!("b-{id}"),
        Looks::Block => format!("c-{id}"),
    }
}

/// The rules of every style of the site, for the canvas. Blocks do not move
/// while somebody works on them.
pub(crate) fn all_looks(design: &Design) -> String {
    let mut intern = CssIntern::new(Some(Mode::Preview));
    for family in Looks::ALL {
        for (order, look) in design.all_looks(family).into_iter().enumerate() {
            let mut look = look.clone();
            look.style.retain(|key, _| !key.starts_with(ENTER));
            let order = if family == Looks::Block { order } else { 0 };
            intern.add_look(family, order, &look);
        }
    }
    intern.emit(false)
}

/// The number that [`class_name`] calls `hp`.
const HP: u32 = 223;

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
        intern.add_look(Looks::Button, 0, main);
        intern.add_look(Looks::Button, 0, main);
        let css = intern.emit(false);
        assert_eq!(css.matches(".b-quiet{").count(), 1, "{css}");
        assert!(css.contains("align-self:flex-start;background-color:transparent;color:"));
        assert!(css.contains("@media (hover:hover){.b-quiet:where(:hover){color:"));
        assert!(css.find(".b-quiet").unwrap() < css.find(".a{color:#ff0000}").unwrap());
        let all = all_looks(&Design::default());
        for family in Looks::ALL {
            for look in design.looks(family) {
                assert!(all.contains(&format!(".{}{{", look_class(family, &look.id))));
            }
        }
    }

    #[test]
    fn every_state_has_its_selector() {
        let mut intern = CssIntern::default();
        let all = [
            ("open:color", "#000001"),
            ("visited:color", "#000002"),
            ("current:color", "#000003"),
            ("parent-hover:color", "#000004"),
            ("active:color", "#000005"),
            ("dark:color", "#000006"),
        ];
        intern.add_style(&style(&all));
        assert_eq!(
            intern.emit(false),
            ".a[open]{color:#000001}.b:visited{color:#000002}.c[aria-current]{color:#000003}\
             @media (hover:hover){:hover>.d{color:#000004}}.e:active{color:#000005}"
        );
        let card = |id: &str| Look {
            id: id.into(),
            style: all.map(|(k, v)| (k.into(), v.into())).into(),
            ..Look::default()
        };
        let mut intern = CssIntern::default();
        // By their place in the list, not by name.
        intern.add_look(Looks::Block, 1, &card("a"));
        intern.add_look(Looks::Block, 0, &card("b"));
        let css = intern.emit(false);
        assert!(css.starts_with(".c-b:where([open]){color:#000001}.c-a:where([open])"));
        assert!(css.contains(":where(:hover)>.c-b{color:#000004}"), "{css}");
    }

    #[test]
    fn a_block_comes_in_only_where_movement_is_welcome() {
        let mut intern = CssIntern::default();
        let come = style(&[
            ("enter:transform", "translateY(24px)"),
            ("enter:opacity", "0"),
        ]);
        intern.add_style(&come);
        assert_eq!(
            intern.emit(false),
            "@keyframes enter-a{from{opacity:0;transform:translateY(24px)}}\
             @media (prefers-reduced-motion:no-preference){@supports (animation-timeline:view()){\
             .a{animation:enter-a linear both;animation-timeline:view();animation-range:entry 0% entry min(100%,240px)}}}"
        );
        assert_eq!(intern.class_attr(&come), "a");
    }

    #[test]
    fn class_names_are_short() {
        assert_eq!(class_name(0), "a");
        assert_eq!(class_name(25), "z");
        assert_eq!(class_name(26), "aa");
        // The one name that a form of ours has already.
        assert_eq!(class_name(HP), "hp");
        let mut intern = CssIntern::default();
        for n in 0..300 {
            let style = style(&[("width", &format!("{n}px"))]);
            intern.add_style(&style);
            assert_ne!(intern.class_attr(&style), "hp", "{n}");
        }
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
