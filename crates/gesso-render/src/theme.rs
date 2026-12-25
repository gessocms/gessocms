//! Colours of the site theme, as custom properties that blocks can use:
//! `var(--site-accent)` follows the theme wherever it stands on a page.

use crate::dark::{Mode, SUPPORTED};
use gesso_core::blocks::Looks;
use gesso_core::css::{sanitize_css, Key};
use gesso_core::design::{variables, Design, Group, Look};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::sync::LazyLock;

/// What is chosen in Colours and fonts. Everything else is worked out from these.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiteTheme {
    /// `#rrggbb`, like the others.
    pub ink: String,
    pub paper: String,
    /// Buttons and links. The ink colour when it is not set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent: Option<String>,
}

impl Default for SiteTheme {
    fn default() -> Self {
        Self {
            ink: "#18181b".into(),
            paper: "#ffffff".into(),
            accent: None,
        }
    }
}

#[derive(Deserialize)]
struct Font {
    id: String,
    stack: String,
}

/// `font-family` of a font of the theme. The editor offers the same list.
/// Every one is on the visitor's device, so none is ever downloaded.
#[must_use]
pub fn theme_font(id: &str) -> Option<&'static str> {
    static FONTS: LazyLock<Vec<Font>> = LazyLock::new(|| {
        serde_json::from_str(include_str!("theme-fonts.json")).expect("theme-fonts.json is a list")
    });
    let font = FONTS.iter().find(|f| f.id == id)?;
    Some(&font.stack)
}

/// How blocks refer to the theme.
pub(crate) const TOKEN: &str = "var(--site-";

/// Lowest contrast of text that WCAG 2.2 AA accepts.
const READABLE: f64 = 4.5;

/// Sections start this far from the edge, so that their content, the header
/// and the footer line up and are never wider than 1120px.
const GUTTER: &str = "max(24px,calc(50% - 560px))";

pub(crate) type Rgb = [u8; 3];

fn parse(hex: &str) -> Option<Rgb> {
    let hex = hex.strip_prefix('#').filter(|h| h.len() == 6)?;
    let n = u32::from_str_radix(hex, 16).ok()?;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}

/// Like [`parse`], and `#rgb`, `black` and `white`.
pub(crate) fn read(color: &str) -> Option<Rgb> {
    match color {
        "black" => return Some([0; 3]),
        "white" => return Some([255; 3]),
        _ => {}
    }
    let short = color
        .strip_prefix('#')
        .filter(|h| h.len() == 3 && h.is_ascii());
    match short {
        Some(short) => parse(&format!(
            "#{}",
            short.chars().flat_map(|c| [c, c]).collect::<String>()
        )),
        None => parse(color),
    }
}

pub(crate) fn hex([r, g, b]: Rgb) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// Relative luminance of WCAG 2.
fn luminance(rgb: Rgb) -> f64 {
    let [r, g, b] = rgb.map(|c| {
        let c = f64::from(c) / 255.0;
        if c <= 0.040_45 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn contrast(a: Rgb, b: Rgb) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// `percent` of `top` over `under`.
fn mix(top: Rgb, under: Rgb, percent: u32) -> Rgb {
    let one =
        |t: u8, u: u8| ((u32::from(t) * percent + u32::from(u) * (100 - percent) + 50) / 100) as u8;
    [0, 1, 2].map(|i| one(top[i], under[i]))
}

/// `color` moved towards `ink` until it can be read on both backgrounds, or
/// `ink` itself when nothing before it can.
pub(crate) fn readable(color: Rgb, ink: Rgb, on: [Rgb; 2]) -> Rgb {
    (0..=100)
        .step_by(4)
        .map(|percent| mix(ink, color, percent))
        .find(|c| on.iter().all(|bg| contrast(*c, *bg) >= READABLE))
        .unwrap_or(ink)
}

/// The colours of a theme.
struct Palette {
    ink: Rgb,
    paper: Rgb,
    surface: Rgb,
    line: Rgb,
    muted: Rgb,
    accent: Rgb,
    on_accent: Rgb,
    link: Rgb,
}

impl Palette {
    fn all(&self) -> [(&'static str, Rgb); 8] {
        [
            ("ink", self.ink),
            ("paper", self.paper),
            ("surface", self.surface),
            ("line", self.line),
            ("muted", self.muted),
            ("accent", self.accent),
            ("on-accent", self.on_accent),
            ("link", self.link),
        ]
    }

    fn of(theme: &SiteTheme) -> Self {
        let ink = parse(&theme.ink).unwrap_or([24, 24, 27]);
        let paper = parse(&theme.paper).unwrap_or([255; 3]);
        let accent = theme.accent.as_deref().and_then(parse).unwrap_or(ink);
        let surface = mix(ink, paper, 5);
        let on_accent = [paper, ink, [255; 3], [0; 3]];
        let best = on_accent
            .into_iter()
            .max_by(|a, b| contrast(*a, accent).total_cmp(&contrast(*b, accent)))
            .unwrap_or(paper);
        Self {
            ink,
            paper,
            surface,
            line: mix(ink, paper, 16),
            muted: readable(mix(ink, paper, 62), ink, [paper, surface]),
            accent,
            on_accent: on_accent
                .into_iter()
                .find(|c| contrast(*c, accent) >= READABLE)
                .unwrap_or(best),
            link: readable(accent, ink, [paper, surface]),
        }
    }
}

fn is_dark(theme: &SiteTheme) -> bool {
    let p = Palette::of(theme);
    luminance(p.paper) < luminance(p.ink)
}

/// The value of a colour in dark mode that the site chose.
fn own_dark<'a>(design: &'a Design, id: &str) -> Option<&'a str> {
    let named = design.names(Group::Color).iter().find(|n| n.id == id)?;
    sanitize_css(Group::Color.property(), named.dark.as_deref()?)
}

/// The theme of dark mode: what the site chose, and else its own colours the
/// other way round. A theme that is dark already stays as it is.
fn dark_theme(theme: &SiteTheme, design: &Design) -> SiteTheme {
    /// Darker than this, a window is easy on the eyes and shadows still show.
    const NIGHT: f64 = 0.008;
    let light = Palette::of(theme);
    let own = |id| own_dark(design, id).and_then(read);
    let (ink, paper) = if is_dark(theme) {
        (light.ink, light.paper)
    } else {
        let steps = (0..=20).map(|step| 100 - step * 5);
        let mut paper = steps.map(|percent| mix(light.ink, [0; 3], percent));
        let paper = paper.find(|c| luminance(*c) <= NIGHT).unwrap_or([0; 3]);
        (mix(light.paper, paper, 91), paper)
    };
    let (ink, paper) = (own("ink").unwrap_or(ink), own("paper").unwrap_or(paper));
    let accent = own("accent").or_else(|| {
        let chosen = theme.accent.as_deref().and_then(parse)?;
        let steps = (0..=100).step_by(4);
        let mut lighter = steps.map(|percent| mix(ink, chosen, percent));
        lighter.find(|c| contrast(*c, paper) >= READABLE_LARGE)
    });
    SiteTheme {
        ink: hex(ink),
        paper: hex(paper),
        accent: accent.map(hex),
    }
}

/// Whether dark mode shows anything else than light mode.
pub(crate) fn has_dark(theme: &SiteTheme, design: &Design) -> bool {
    dark_theme(theme, design) != *theme
        || design.names(Group::Color).iter().any(|n| n.dark.is_some())
}

/// The built-in colours of a site in dark mode, by id.
#[must_use]
pub fn dark_colors(theme: &SiteTheme, design: &Design) -> Vec<(&'static str, String)> {
    let all = Palette::of(&dark_theme(theme, design)).all().into_iter();
    all.map(|(id, color)| {
        let own = own_dark(design, id).map(str::to_owned);
        (id, own.unwrap_or_else(|| hex(color)))
    })
    .collect()
}

/// The colour of text in dark mode, and the backgrounds it stands on.
pub(crate) fn dark_ground(theme: &SiteTheme, design: &Design) -> (Rgb, [Rgb; 2]) {
    let p = Palette::of(&dark_theme(theme, design));
    let surface = own_dark(design, "surface").and_then(read);
    (p.ink, [p.paper, surface.unwrap_or(p.surface)])
}

/// The value of a name, checked again before it is written.
fn value<'a>(design: &'a Design, group: Group, id: &str) -> Option<&'a str> {
    let names = design.names(group).iter();
    let named = names
        .chain(Design::built_in().names(group))
        .find(|n| n.id == id)?;
    sanitize_css(group.property(), named.value.as_deref()?)
}

/// The built-in colours of a site by id: chosen, set by it, or worked out.
#[must_use]
pub fn theme_colors(theme: &SiteTheme, design: &Design) -> Vec<(&'static str, String)> {
    let own = |id| value(design, Group::Color, id).map(str::to_owned);
    let all = Palette::of(theme).all().into_iter();
    all.map(|(id, color)| (id, own(id).unwrap_or_else(|| hex(color))))
        .collect()
}

/// WCAG contrast of two colours, `#rrggbb` or `#rgb`.
#[must_use]
pub fn contrast_between(a: &str, b: &str) -> Option<f64> {
    Some(contrast(read(a)?, read(b)?))
}

/// `:root{…}` with the colours, and those of the other names that `css` uses.
/// All of them without `css`. For dark mode another rule follows.
pub(crate) fn tokens(
    theme: &SiteTheme,
    design: &Design,
    css: Option<&[&str]>,
    dark: Option<Mode>,
) -> String {
    let mut out = String::from(":root{");
    let colors = theme_colors(theme, design);
    for (name, color) in &colors {
        let _ = write!(out, "--site-{name}:{color};");
    }
    out.push_str("--site-gutter:");
    out.push_str(GUTTER);
    let mut used: Option<BTreeSet<&str>> =
        css.map(|css| css.iter().flat_map(|c| variables(c)).collect());
    // A gradient or a shadow can refer to a colour.
    if let Some(used) = &mut used {
        let mixed = [Group::Gradient, Group::Shadow].into_iter();
        let names = mixed.flat_map(|group| design.names(group).iter().map(move |n| (group, n)));
        let shown: Vec<_> = names
            .filter(|(group, n)| used.contains(&*group.variable(&n.id)))
            .flat_map(|(_, n)| variables(n.value.as_deref().unwrap_or_default()))
            .collect();
        used.extend(shown);
    }
    let is_used = |variable: &str| used.as_ref().is_none_or(|used| used.contains(variable));
    for group in Group::ALL {
        for named in design.all_names(group) {
            let variable = group.variable(&named.id);
            let own = group != Group::Color || variable.starts_with("--site-c-");
            if !own || !is_used(&variable) {
                continue;
            }
            if let Some(value) = value(design, group, &named.id) {
                let _ = write!(out, ";{variable}:{value}");
            }
        }
    }
    out.push('}');
    let Some(mode) = dark else {
        return out;
    };
    let _ = write!(out, "{SUPPORTED}{{{}:root{{", mode.scheme());
    let dark = dark_colors(theme, design);
    for ((name, light), (_, dark)) in colors.iter().zip(&dark) {
        let _ = write!(out, "--site-{name}:light-dark({light},{dark});");
    }
    for named in design.names(Group::Color) {
        let variable = Group::Color.variable(&named.id);
        let light = value(design, Group::Color, &named.id);
        let dark = own_dark(design, &named.id);
        if let Some((light, dark)) = light.zip(dark) {
            if variable.starts_with("--site-c-") && is_used(&variable) {
                let _ = write!(out, "{variable}:light-dark({light},{dark});");
            }
        }
    }
    out.pop();
    out.push_str("}}");
    out
}

/// Text and what is behind it that are hard to tell apart.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WeakContrast {
    /// `colors`, `text`, `buttons` or `classes`: where it is changed.
    pub group: &'static str,
    /// Of the colour or style.
    pub id: String,
    /// Name of the text or button style, or of the colour.
    pub name: String,
    /// A state such as `hover` when it is only then, or empty.
    pub state: &'static str,
    /// In dark mode.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub dark: bool,
    /// Name of the colour behind it. Empty when it has none.
    pub behind: String,
    pub text: String,
    pub background: String,
    pub ratio: f64,
    /// What WCAG 2.2 AA asks for: 4.5, and 3 for large text.
    pub needed: f64,
}

/// Lowest contrast of large text in WCAG 2.2 AA.
const READABLE_LARGE: f64 = 3.0;

/// Whether text of this style counts as large.
fn is_large(look: &Look, design: &Design) -> bool {
    let of = |prop: &str| look.style.get(prop).map(String::as_str);
    let size = of("font-size").and_then(|size| match variables(size).next() {
        Some(name) => value(design, Group::Type, name.strip_prefix("--site-text-")?),
        None => Some(size),
    });
    // The smallest it gets.
    let size = size.map(|size| match size.strip_prefix("clamp(") {
        Some(rest) => rest.split(',').next().unwrap_or_default().trim(),
        None => size,
    });
    let px = size
        .and_then(|size| match size.strip_suffix("rem") {
            Some(rem) => Some(rem.parse::<f64>().ok()? * 16.0),
            None => size.strip_suffix("px")?.parse().ok(),
        })
        .unwrap_or(0.0);
    let bold = of("font-weight").and_then(|w| w.parse::<u16>().ok()) >= Some(700);
    px >= 24.0 || bold && px >= 18.66
}

/// What of a theme is hard to read. Colours that are worked out are always
/// readable, so only chosen ones can be here. A style whose colours cannot be
/// told, like a gradient, is left out.
#[must_use]
pub fn weak_contrast(theme: &SiteTheme, design: &Design) -> Vec<WeakContrast> {
    let mut found = weak_in(theme, design, false);
    if design.dark.is_some() && has_dark(theme, design) {
        found.extend(weak_in(&dark_theme(theme, design), design, true));
    }
    found
}

fn weak_in(theme: &SiteTheme, design: &Design, dark: bool) -> Vec<WeakContrast> {
    let p = Palette::of(theme);
    let names = design.all_names(Group::Color);
    let called = |id: &str| {
        let name = names.iter().find(|n| n.id == id);
        name.map_or(id, |n| &n.name).to_owned()
    };
    let named = |id: &str| -> Option<Rgb> {
        let own = design.names(Group::Color).iter().find(|n| n.id == id);
        let own_value = own.and_then(|n| n.value.as_deref());
        let own_dark = own.and_then(|n| n.dark.as_deref());
        if let Some(value) = if dark { own_dark } else { own_value } {
            return read(value);
        }
        let mut all = p.all().into_iter();
        let worked_out = all.find(|(name, _)| *name == id).map(|(_, color)| color);
        worked_out.or_else(|| read(own_value?))
    };
    // The colour of a style, and its id when it is one of the names.
    let color = |css: &str| match variables(css).next() {
        Some(name) => {
            let id = name
                .strip_prefix("--site-c-")
                .or(name.strip_prefix("--site-"));
            (id.and_then(named), id.map(called).unwrap_or_default())
        }
        None => (read(css), String::new()),
    };
    let weak = |text: Option<Rgb>, behind: Option<Rgb>, needed: f64| {
        let (text, behind) = (text?, behind?);
        let ratio = contrast(text, behind);
        (ratio < needed).then(|| (hex(text), hex(behind), (ratio * 10.0).floor() / 10.0))
    };
    let mut found = Vec::new();
    for (id, on) in [
        ("ink", &["paper", "surface"][..]),
        ("muted", &["paper", "surface"]),
        ("link", &["paper", "surface"]),
        ("on-accent", &["accent"]),
    ] {
        // Once for each colour of text, where it is met first.
        let first = on
            .iter()
            .find_map(|on| Some((on, weak(named(id), named(on), READABLE)?)));
        if let Some((on, (text, background, ratio))) = first {
            found.push(WeakContrast {
                group: "colors",
                id: id.to_owned(),
                name: called(id),
                state: "",
                dark,
                behind: called(on),
                text,
                background,
                ratio,
                needed: READABLE,
            });
        }
    }
    for (family, group) in [
        (Looks::Text, "text"),
        (Looks::Button, "buttons"),
        (Looks::Block, "classes"),
    ] {
        for look in design.looks(family) {
            let needed = if is_large(look, design) {
                READABLE_LARGE
            } else {
                READABLE
            };
            for state in ["", "hover", "focus", "active", "current"] {
                let find = |dark: bool, prop: &str| {
                    let state = Key::split(&format!("{state}:x")).state;
                    let key = Key {
                        width: 0,
                        dark,
                        state,
                        prop,
                    };
                    look.style.get(&key.to_string())
                };
                let night = |prop: &str| find(true, prop).filter(|_| dark);
                let own = |prop: &str| night(prop).or_else(|| find(false, prop));
                if !state.is_empty() && own("color").or(own("background-color")).is_none() {
                    continue;
                }
                let get = |prop: &str| {
                    let plain = || look.style.get(prop);
                    let night = || look.style.get(&format!("dark:{prop}")).filter(|_| dark);
                    own(prop).or_else(night).or_else(plain)
                };
                // Fixed colours stay readable by themselves: see `dark.rs`.
                let fixed = |css: &String| css != "transparent" && variables(css).next().is_none();
                let set = ["color", "background-color"].into_iter();
                if dark && set.filter_map(get).any(fixed) && night("color").is_none() {
                    continue;
                }
                let text = get("color").map_or(named("ink"), |css| color(css).0);
                let behind = get("background-color").filter(|css| *css != "transparent");
                let (behind, called) =
                    behind.map_or_else(|| (named("paper"), called("paper")), |css| color(css));
                if let Some((text, background, ratio)) = weak(text, behind, needed) {
                    found.push(WeakContrast {
                        group,
                        id: look.id.clone(),
                        name: look.name.clone(),
                        state,
                        dark,
                        behind: called,
                        text,
                        background,
                        ratio,
                        needed,
                    });
                }
            }
        }
    }
    found
}

/// Paint the whole window in the paper colour, also below a short page, and
/// links that have no colour of their own in the one of the theme.
pub(crate) fn fill(theme: &SiteTheme, dark: Option<Mode>) -> String {
    let scheme = if dark.is_none() && is_dark(theme) {
        ";color-scheme:dark"
    } else {
        ""
    };
    let paper = match dark {
        Some(_) => "var(--site-paper)".to_owned(),
        None => paper(theme),
    };
    format!("html{{background:{paper}{scheme}}}:where(a){{color:var(--site-link)}}")
}

/// The paper colour in dark mode.
pub(crate) fn dark_paper(theme: &SiteTheme, design: &Design) -> String {
    dark_theme(theme, design).paper
}

/// The paper colour, for the bar around the page on phones.
pub(crate) fn paper(theme: &SiteTheme) -> String {
    hex(Palette::of(theme).paper)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn theme(ink: &str, paper: &str, accent: Option<&str>) -> SiteTheme {
        SiteTheme {
            ink: ink.into(),
            paper: paper.into(),
            accent: accent.map(str::to_owned),
        }
    }

    #[test]
    fn theme_fonts_are_valid_and_the_first_three_never_change() {
        // Published sites use these.
        assert_eq!(theme_font("system"), Some("system-ui"));
        assert_eq!(theme_font("serif"), Some("serif"));
        assert_eq!(theme_font("mono"), Some("monospace"));
        assert_eq!(theme_font("comic"), None);
        for id in ["grotesque", "georgia", "oldstyle", "code"] {
            let stack = theme_font(id).unwrap();
            assert!(gesso_core::css::sanitize_css("font-family", stack).is_some());
        }
    }

    fn design(value: serde_json::Value) -> Design {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn a_page_gets_the_names_it_uses_with_the_values_of_the_site() {
        let theme = theme("#1a1916", "#f6f3ee", None);
        let own = design(serde_json::json!({
            "colors": [{"id": "muted", "name": "Quiet", "value": "#555555"},
                       {"id": "sand", "name": "Sand", "value": "#eeddcc", "dark": "#332211"}],
            "space": [{"id": "l", "name": "Large", "value": "28px"},
                      {"id": "xs", "name": "Tiny", "value": "red;}x{"}],
        }));
        let css = tokens(
            &theme,
            &own,
            Some(&[
                "a{padding:var(--site-space-l) var(--site-space-m)}",
                "b{gap:var(--site-space-xs)}",
            ]),
            None,
        );
        assert!(css.contains("--site-muted:#555555;"), "{css}");
        assert!(
            css.ends_with(";--site-space-m:16px;--site-space-l:28px}"),
            "{css}"
        );
        let all = tokens(&theme, &own, None, None);
        assert!(all.contains(";--site-c-sand:#eeddcc") && all.contains("--site-radius-full:999px"));
        assert!(!all.contains("332211") && !all.contains("red"));
    }

    #[test]
    fn text_that_is_hard_to_read_is_named() {
        let plain = theme("#1a1916", "#f6f3ee", Some("#9a3412"));
        assert_eq!(weak_contrast(&plain, &Design::default()), []);
        let own = design(serde_json::json!({
            "colors": [{"id": "muted", "name": "Quiet text", "value": "#bbbbbb"}],
            "buttons": [{"id": "main", "name": "Main", "style":
                {"color": "var(--site-c-sand)", "background-color": "#ffffff"}},
                {"id": "x", "name": "X", "style": {"color": "#ffffff", "background-color": "#fafafa"}},
                {"id": "y", "name": "Y", "style": {"color": "#ffffff", "background-color": "#000000",
                    "focus:background-color": "var(--site-line)"}}],
            "text": [{"id": "big", "name": "Big", "style":
                {"color": "#8a8a8a", "font-size": "var(--site-text-heading-l)"}},
                {"id": "fine", "name": "Fine", "style": {"color": "#8a8a8a", "font-size": "1rem"}}],
        }));
        let found = weak_contrast(&plain, &own);
        let names: Vec<_> = found
            .iter()
            .map(|w| (w.group, &*w.name, w.state, &*w.behind))
            .collect();
        assert_eq!(
            names,
            [
                ("colors", "Quiet text", "", "Background"),
                ("text", "Fine", "", "Background"),
                ("buttons", "X", "", ""),
                ("buttons", "Y", "focus", "Lines"),
            ]
        );
        // Quiet text on the second background only.
        let own = design(serde_json::json!({
            "colors": [{"id": "surface", "name": "Second background", "value": "#999999"}],
        }));
        let found = weak_contrast(&plain, &own);
        let names: Vec<_> = found.iter().map(|w| (&*w.id, &*w.behind)).collect();
        assert_eq!(
            names,
            [
                ("muted", "Second background"),
                ("link", "Second background")
            ]
        );
    }

    #[test]
    fn dark_mode_is_worked_out_and_can_be_chosen() {
        // The same values as in editor/src/pages/themeColors.test.ts.
        let light = theme("#1a1916", "#f6f3ee", Some("#9a3412"));
        let night = dark_theme(&light, &Design::default());
        assert_eq!(
            (&*night.ink, &*night.paper, night.accent.as_deref()),
            ("#e2dfda", "#161513", Some("#a3492a"))
        );
        for (ink, paper) in [
            ("#18181b", "#ffffff"),
            ("#1e3a8a", "#eef2ff"),
            ("#444444", "#dddddd"),
        ] {
            let mut design: Design =
                serde_json::from_value(serde_json::json!({"dark": "device"})).unwrap();
            assert_eq!(
                weak_contrast(&theme(ink, paper, Some("#0b5fff")), &design),
                []
            );
            let night = dark_theme(&theme(ink, paper, None), &design);
            let ground = |css: &str| parse(css).unwrap();
            assert!(contrast(ground(&night.ink), ground(&night.paper)) >= 10.0);
            design.colors = vec![gesso_core::design::Named {
                id: "paper".into(),
                name: "Background".into(),
                dark: Some("#999999".into()),
                ..Default::default()
            }];
            let found = weak_contrast(&theme(ink, paper, None), &design);
            assert!(
                found.iter().all(|w| w.dark) && !found.is_empty(),
                "{found:?}"
            );
        }
        let already = theme("#f4f4f5", "#0b0c0f", None);
        assert!(!has_dark(&already, &Design::default()));
    }

    #[test]
    fn contrast_matches_known_values() {
        assert!((contrast([0; 3], [255; 3]) - 21.0).abs() < 0.01);
        assert!((contrast([0x76; 3], [255; 3]) - 4.54).abs() < 0.01);
    }

    #[test]
    fn worked_out_colours_can_be_read_on_every_theme() {
        let accents = [
            None,
            Some("#ffe600"),
            Some("#c2410c"),
            Some("#808080"),
            Some("#1d4ed8"),
        ];
        for (ink, paper) in [
            ("#18181b", "#ffffff"),
            ("#1a1916", "#f6f3ee"),
            ("#f4f4f5", "#0b0c0f"),
            ("#ffe9c7", "#23180f"),
        ] {
            for accent in accents {
                let p = Palette::of(&theme(ink, paper, accent));
                for (name, color) in [("muted", p.muted), ("link", p.link)] {
                    for on in [p.paper, p.surface] {
                        let c = contrast(color, on);
                        assert!(c >= READABLE, "{name} on {ink}/{paper}/{accent:?}: {c}");
                    }
                }
                let c = contrast(p.on_accent, p.accent);
                assert!(c >= READABLE, "button on {ink}/{paper}/{accent:?}: {c}");
            }
        }
    }

    #[test]
    fn tokens_are_plain_colours() {
        let css = tokens(
            &theme("#1a1916", "#f6f3ee", Some("#9a3412")),
            &Design::default(),
            Some(&[]),
            None,
        );
        assert!(
            css.starts_with(":root{--site-ink:#1a1916;--site-paper:#f6f3ee;"),
            "{css}"
        );
        assert!(css.contains("--site-accent:#9a3412;--site-on-accent:#f6f3ee;"));
        assert!(css.ends_with("--site-gutter:max(24px,calc(50% - 560px))}"));
    }

    #[test]
    fn the_editor_works_out_the_same_colours() {
        // The same values as in editor/src/pages/themeColors.test.ts.
        let p = Palette::of(&theme("#1a1916", "#f6f3ee", Some("#ffe600")));
        let all = [p.surface, p.muted, p.line, p.on_accent, p.link].map(hex);
        assert_eq!(all, ["#ebe8e3", "#676561", "#d3d0cb", "#1a1916", "#6c630e"]);
    }

    #[test]
    fn the_window_and_plain_links_follow_the_theme() {
        assert_eq!(
            fill(&theme("#1a1916", "#f6f3ee", None), None),
            "html{background:#f6f3ee}:where(a){color:var(--site-link)}"
        );
        assert_eq!(
            fill(&theme("#ffffff", "#101010", None), None),
            "html{background:#101010;color-scheme:dark}:where(a){color:var(--site-link)}"
        );
    }
}
