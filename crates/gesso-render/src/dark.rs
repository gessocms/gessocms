//! The site in dark colours, for visitors whose device asks for them.
//!
//! The names of the theme change by themselves: `light-dark()` in their value
//! follows the `color-scheme` around the block that uses them. What is left is
//! worked out here. A block with a background that stays as it is, like a fixed
//! colour or a picture, stays light with everything in it. Elsewhere a fixed
//! colour of text gets a dark one that can be read.
//!
//! The canvas does the same in `editor/src/canvas/night.ts`, and both follow
//! `dark` of `tests/canvas_cases.json`.

use crate::html::worn;
use crate::model::{RenderNode, RenderNodeKind, Style};
use crate::shell::SiteShell;
use crate::theme::{self, Rgb, SiteTheme};
use gesso_core::css::Key;
use gesso_core::design::{variables, Dark, Design, Group};
use std::collections::BTreeMap;

/// How a page learns that it is dark.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    /// The device says so.
    Device,
    /// The device, until the visitor chooses: `data-mode` on the root.
    Choice,
    /// Only `data-mode`, for the canvas.
    Preview,
}

/// Browsers without this show the light site.
pub(crate) const SUPPORTED: &str = "@supports (color:light-dark(red,red))";
const ASKED: &str = "@media (prefers-color-scheme:dark)";

impl Mode {
    /// The mode of a published page. A theme that is dark already has none.
    pub(crate) fn of(shell: &SiteShell) -> Option<Self> {
        let dark = shell.design.dark?;
        let theme = shell.theme.as_ref()?;
        theme::has_dark(theme, &shell.design).then_some(match dark {
            Dark::Device => Self::Device,
            Dark::Choice => Self::Choice,
        })
    }

    /// Around the rules for dark mode, and what stands before each selector.
    pub(crate) fn places(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Device => &[(ASKED, "")],
            Self::Choice => &[
                (ASKED, ":where(:root:not([data-mode=light])) "),
                ("", ":where([data-mode=dark]) "),
            ],
            Self::Preview => &[("", ":where([data-mode=dark]) ")],
        }
    }

    /// What tells the browser which colours are shown.
    pub(crate) fn scheme(self) -> &'static str {
        match self {
            Self::Device => ":root{color-scheme:light dark}",
            Self::Choice => ":root{color-scheme:light dark}:root[data-mode=light]{color-scheme:light}:root[data-mode=dark]{color-scheme:dark}",
            Self::Preview => ":root{color-scheme:light}:root[data-mode=dark]{color-scheme:dark}",
        }
    }
}

const BEHIND: [&str; 3] = ["background", "background-color", "background-image"];

struct Night<'a> {
    design: &'a Design,
    ink: Rgb,
    on: [Rgb; 2],
}

/// Give the blocks of a page what they need besides the names of the theme.
pub(crate) fn adapt(tree: &mut RenderNode, theme: &SiteTheme, design: &Design) {
    let (ink, on) = theme::dark_ground(theme, design);
    let night = Night { design, ink, on };
    night.walk(tree, "var(--site-ink)", false, false);
}

/// What each block has only in dark mode, by its id and the name of the style.
pub type NightStyles = BTreeMap<String, BTreeMap<String, String>>;

/// The dark mode of a page as visitors see it. `None` when they never do.
/// `color-scheme` stands at blocks that stay light, with all that is in them
/// and the `color` they have there.
#[must_use]
pub fn night(shell: &SiteShell, tree: &RenderNode) -> Option<NightStyles> {
    fn take(node: &RenderNode, out: &mut NightStyles) {
        let stays = node.style.props.contains_key("color-scheme");
        let only =
            |key: &str| Key::split(key).dark || stays && matches!(key, "color-scheme" | "color");
        let own: BTreeMap<_, _> = (node.style.entries())
            .filter(|(key, _)| only(key))
            .collect();
        if !own.is_empty() {
            out.insert(node.id.clone(), own);
        }
        node.children.iter().for_each(|child| take(child, out));
    }
    Mode::of(shell)?;
    let mut tree = tree.clone();
    adapt(&mut tree, shell.theme.as_ref()?, &shell.design);
    let mut out = NightStyles::new();
    take(&tree, &mut out);
    Some(out)
}

impl Night<'_> {
    /// `inherited` is the colour of the text around the block in light mode.
    fn walk(&self, node: &mut RenderNode, inherited: &str, mut light: bool, mut drawn: bool) {
        let style = self.styles(node);
        let fixed = !light && !drawn && self.stays_light(node, &style);
        drawn |= fixed && self.is_drawn(node, &style);
        if fixed && !drawn {
            light = true;
            node.style.set("color-scheme", "light".into());
            if !style.contains_key("color") {
                node.style.set("color", inherited.to_owned());
            }
        }
        if !light {
            self.add_colors(&mut node.style, &style);
        }
        let color = style.get("color").map_or(inherited, String::as_str);
        for child in &mut node.children {
            self.walk(child, color, light, drawn);
        }
    }

    fn stays_light(&self, node: &RenderNode, style: &BTreeMap<String, String>) -> bool {
        if BEHIND
            .iter()
            .any(|p| style.contains_key(&format!("dark:{p}")))
        {
            return false;
        }
        if node.kind == RenderNodeKind::Button && is_a_pair(style) {
            return false;
        }
        let picture = |child: &RenderNode| {
            child.kind == RenderNodeKind::Image
                && child.style.props.get("position").map(String::as_str) == Some("absolute")
        };
        let fixed = |p: &&str| style.get(*p).is_some_and(|css| !self.follows(css));
        BEHIND.iter().any(fixed) || node.children.iter().any(picture)
    }

    /// Whether it is only shapes in the colours of the theme, with nothing to read in it.
    /// They all change together, so a dark one does not vanish on the dark page.
    fn is_drawn(&self, node: &RenderNode, style: &BTreeMap<String, String>) -> bool {
        let shape = matches!(
            node.kind,
            RenderNodeKind::Container | RenderNodeKind::Section
        ) && node.binding.is_none()
            && node.text.as_deref().is_none_or(str::is_empty);
        let themed = |css: &str| {
            let name = |name: &str| !name.starts_with("--site-c-") || self.has_own_dark(name);
            let own = ["#", "rgb", "hsl", "url("]
                .iter()
                .any(|own| css.contains(own));
            self.follows(css)
                || (!own && variables(css).next().is_some() && variables(css).all(name))
        };
        let mut every = style.iter().map(|(key, css)| (Key::split(key).prop, css));
        shape
            && every.all(|(prop, css)| !BEHIND.contains(&prop) || themed(css))
            && node
                .children
                .iter()
                .all(|child| self.is_drawn(child, &self.styles(child)))
    }

    /// What a block wears and says itself.
    fn styles(&self, node: &RenderNode) -> BTreeMap<String, String> {
        let mut style: BTreeMap<String, String> = BTreeMap::new();
        for (_, look) in worn(node, self.design) {
            style.extend(look.style.clone());
        }
        style.extend(node.style.entries());
        style
    }

    /// Whether a background is one of the page in both modes, or none.
    fn follows(&self, css: &str) -> bool {
        const NONE: [&str; 6] = [
            "transparent",
            "none",
            "inherit",
            "initial",
            "unset",
            "currentcolor",
        ];
        match variables(css).next() {
            None => NONE
                .iter()
                .any(|none| css.trim().eq_ignore_ascii_case(none)),
            Some("--site-paper" | "--site-surface" | "--site-line") => true,
            Some(name) => self.has_own_dark(name),
        }
    }

    fn has_own_dark(&self, variable: &str) -> bool {
        let mut names = self.design.names(Group::Color).iter();
        names.any(|n| n.dark.is_some() && Group::Color.variable(&n.id) == variable)
    }

    fn add_colors(&self, own: &mut Style, style: &BTreeMap<String, String>) {
        for (key, css) in style {
            let key = Key::split(key);
            if key.prop != "color" || key.dark {
                continue;
            }
            let dark = Key { dark: true, ..key }.to_string();
            if style.contains_key(&dark) {
                continue;
            }
            let color = match css.strip_prefix("var(--site-c-") {
                Some(id) => {
                    let id = id.trim_end_matches(')');
                    let mut names = self.design.names(Group::Color).iter();
                    let named = names.find(|n| n.id == id && n.dark.is_none());
                    named.and_then(|n| n.value.as_deref())
                }
                None => Some(css.as_str()),
            };
            let Some(color) = color.and_then(theme::read) else {
                continue;
            };
            let readable = theme::readable(color, self.ink, self.on);
            if readable != color {
                own.set(&dark, theme::hex(readable));
            }
        }
    }
}

/// The accent and the text on it change together, so a button in them is the
/// same as every other one of the site, in a form or in the header.
fn is_a_pair(style: &BTreeMap<String, String>) -> bool {
    const PAIR: [&str; 2] = ["var(--site-accent)", "var(--site-on-accent)"];
    let is = |key: &str| style.get(key).map(|css| css.trim());
    let mut every = style.iter().map(|(key, css)| (Key::split(key).prop, css));
    is("background-color") != is("color")
        && ["background-color", "color"]
            .map(is)
            .iter()
            .all(|css| css.is_some_and(|css| PAIR.contains(&css)))
        && every.all(|(prop, css)| {
            !(prop == "color" || prop.starts_with("background")) || PAIR.contains(&css.trim())
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{render_page, RenderOptions, RenderPage, RenderSite};
    use serde_json::json;

    fn site(design: serde_json::Value, tree: RenderNode) -> RenderSite {
        let mut site = RenderSite::single(RenderPage::new("p", "p", "P", tree));
        site.shell.theme = Some(SiteTheme::default());
        site.shell.design = serde_json::from_value(design).unwrap();
        site
    }

    fn html(site: &RenderSite) -> String {
        let page = render_page(site, &site.pages[0], &RenderOptions::default());
        page.unwrap().html
    }

    fn text(id: &str, style: &[(&str, &str)]) -> RenderNode {
        let mut node = RenderNode::new(id, RenderNodeKind::Text).with_text(id);
        for (key, value) in style {
            node.style.set(key, (*value).into());
        }
        node
    }

    fn page() -> RenderNode {
        let mut band = RenderNode::new("band", RenderNodeKind::Section);
        band.style.set("background-color", "#222222".into());
        band.children = vec![text("in", &[("color", "#ffffff")]), text("plain", &[])];
        RenderNode::new("root", RenderNodeKind::Container).with_children(vec![
            text("fixed", &[("color", "#333333")]),
            text("named", &[("color", "var(--site-muted)")]),
            text(
                "chosen",
                &[
                    ("color", "#333333"),
                    ("dark:color", "#ffcc00"),
                    ("dark:hover:opacity", "0.5"),
                ],
            ),
            band,
        ])
    }

    #[test]
    fn without_dark_mode_nothing_of_it_is_published() {
        let plain = html(&site(json!({}), page()));
        for part in ["dark", "color-scheme", "#ffcc00", "data-mode"] {
            assert!(!plain.contains(part), "{part}: {plain}");
        }
    }

    #[test]
    fn marked_text_is_darker_in_dark_mode() {
        let marked = || {
            RenderNode::new("t", RenderNodeKind::Text).with_rich("<p>Read <mark>this</mark></p>")
        };
        let dark = html(&site(json!({"dark": "device"}), marked()));
        assert!(dark.contains("mark){background:light-dark("), "{dark}");
        assert!(!html(&site(json!({}), marked())).contains("light-dark"));
    }

    #[test]
    fn a_device_in_dark_mode_gets_dark_colours() {
        let page = html(&site(json!({"dark": "device"}), page()));
        assert!(page.contains(":root{color-scheme:light dark}"), "{page}");
        assert!(page.contains("--site-ink:light-dark(#18181b,"), "{page}");
        let dark = page.split(ASKED).nth(1).unwrap();
        assert!(dark.contains("{color:#ffcc00}"), "{page}");
        assert!(!page.contains("data-mode"), "{page}");
        // The band keeps its colours, and so does the text in it.
        assert!(page.contains("{color-scheme:light}"), "{page}");
        assert_eq!(page.matches("color:#ffffff").count(), 1, "{page}");
        assert!(
            page.contains("{color:var(--site-ink)}"),
            "inherited: {page}"
        );
    }

    #[test]
    fn a_visitor_who_chose_is_asked_no_more() {
        let page = html(&site(json!({"dark": "choice"}), page()));
        assert!(
            page.contains(":where(:root:not([data-mode=light])) .")
                && page.contains(":where([data-mode=dark]) .")
        );
        assert!(page.contains(":root[data-mode=light]{color-scheme:light}"));
    }

    #[test]
    fn what_stays_light_is_told_by_the_background() {
        let design: Design = serde_json::from_value(json!({
            "colors": [{"id": "sand", "name": "Sand", "value": "#eeddcc"},
                       {"id": "sea", "name": "Sea", "value": "#aaddee", "dark": "#113344"},
                       {"id": "accent", "name": "Accent", "dark": "#88aaff"}],
            "buttons": [{"id": "x", "name": "X", "style": {"background-color": "#ff0000"}}],
        }))
        .unwrap();
        let light = |css: &str| {
            let mut node = RenderNode::new("a", RenderNodeKind::Container);
            node.style.set("background-color", css.into());
            node.children = vec![text("words", &[])];
            adapt(&mut node, &SiteTheme::default(), &design);
            node.style.props.contains_key("color-scheme")
        };
        for css in ["#fff", "var(--site-c-sand)", "var(--site-ink)"] {
            assert!(light(css), "{css}");
        }
        for css in [
            "transparent",
            "var(--site-paper)",
            "var(--site-surface)",
            "var(--site-c-sea)",
            "var(--site-accent)",
        ] {
            assert!(!light(css), "{css}");
        }
        let mut button = RenderNode::new("b", RenderNodeKind::Button);
        button.look = Some("x".into());
        adapt(&mut button, &SiteTheme::default(), &design);
        assert_eq!(button.style.props["color-scheme"], "light");
        let mut hero = RenderNode::new("c", RenderNodeKind::Section);
        let mut picture = RenderNode::new("d", RenderNodeKind::Image);
        picture.style.set("position", "absolute".into());
        hero.children.push(picture);
        adapt(&mut hero, &SiteTheme::default(), &design);
        assert_eq!(hero.style.props["color-scheme"], "light");
    }

    /// The canvas checks the same file, so it shows the dark page that visitors get.
    #[test]
    fn the_canvas_and_the_page_need_the_same() {
        let cases: serde_json::Value =
            serde_json::from_str(include_str!("../tests/canvas_cases.json")).unwrap();
        let dark = &cases["dark"];
        let design: Design = serde_json::from_value(dark["names"]["own"].clone()).unwrap();
        fn build(node: &serde_json::Value) -> RenderNode {
            let kind = serde_json::from_value(node["kind"].clone()).unwrap();
            let mut made = RenderNode::new(node["id"].as_str().unwrap(), kind);
            made.look = node["props"]["look"].as_str().map(str::to_owned);
            let worn = node["props"]["classes"].as_str().unwrap_or_default();
            made.classes = worn.split_whitespace().map(str::to_owned).collect();
            for (key, css) in node["style"].as_object().unwrap() {
                made.style.set(key, css.as_str().unwrap().into());
            }
            made.children = node["children"]
                .as_array()
                .unwrap()
                .iter()
                .map(build)
                .collect();
            made
        }
        fn added(
            was: &RenderNode,
            now: &RenderNode,
            out: &mut serde_json::Map<String, serde_json::Value>,
        ) {
            let mut more: BTreeMap<_, _> = now.style.entries().collect();
            for (key, _) in was.style.entries() {
                more.remove(&key);
            }
            if !more.is_empty() {
                out.insert(now.id.clone(), json!(more));
            }
            for (was, now) in was.children.iter().zip(&now.children) {
                added(was, now, out);
            }
        }
        let was = build(&dark["tree"]);
        let mut now = was.clone();
        adapt(&mut now, &SiteTheme::default(), &design);
        let mut needs = serde_json::Map::new();
        added(&was, &now, &mut needs);
        assert_eq!(json!(needs), dark["needs"]);
        let theme = SiteTheme::default();
        for (id, css) in theme::dark_colors(&theme, &design) {
            let named = dark["names"]["colors"].as_array().unwrap();
            let named = named.iter().find(|one| one["id"] == id).unwrap();
            assert_eq!(named["dark"], css, "{id}");
        }
    }
}
