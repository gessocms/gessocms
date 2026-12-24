//! Colours of the site theme, as custom properties that blocks can use:
//! `var(--site-accent)` follows the theme wherever it stands on a page.

use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

/// What is chosen in Themes. Everything else is worked out from these.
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

type Rgb = [u8; 3];

fn parse(hex: &str) -> Option<Rgb> {
    let hex = hex.strip_prefix('#').filter(|h| h.len() == 6)?;
    let n = u32::from_str_radix(hex, 16).ok()?;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}

fn hex([r, g, b]: Rgb) -> String {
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
fn readable(color: Rgb, ink: Rgb, on: [Rgb; 2]) -> Rgb {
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

/// Every colour of a theme as `#rrggbb`, by the name blocks use:
/// `on-accent` is `var(--site-on-accent)`.
#[must_use]
pub fn theme_colors(theme: &SiteTheme) -> [(&'static str, String); 8] {
    let p = Palette::of(theme);
    [
        ("ink", p.ink),
        ("paper", p.paper),
        ("surface", p.surface),
        ("line", p.line),
        ("muted", p.muted),
        ("accent", p.accent),
        ("on-accent", p.on_accent),
        ("link", p.link),
    ]
    .map(|(name, color)| (name, hex(color)))
}

/// WCAG contrast of two `#rrggbb` colours.
#[must_use]
pub fn contrast_between(a: &str, b: &str) -> Option<f64> {
    Some(contrast(parse(a)?, parse(b)?))
}

/// `:root{…}` with every token.
pub(crate) fn tokens(theme: &SiteTheme) -> String {
    let mut out = String::from(":root{");
    for (name, color) in theme_colors(theme) {
        out.push_str("--site-");
        out.push_str(name);
        out.push(':');
        out.push_str(&color);
        out.push(';');
    }
    out.push_str("--site-gutter:");
    out.push_str(GUTTER);
    out.push('}');
    out
}

/// Paint the whole window in the paper colour, also below a short page, and
/// links that have no colour of their own in the one of the theme.
pub(crate) fn fill(theme: &SiteTheme) -> String {
    let p = Palette::of(theme);
    let scheme = if luminance(p.paper) < luminance(p.ink) {
        ";color-scheme:dark"
    } else {
        ""
    };
    let paper = hex(p.paper);
    format!("html{{background:{paper}{scheme}}}:where(a){{color:var(--site-link)}}")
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
        let css = tokens(&theme("#1a1916", "#f6f3ee", Some("#9a3412")));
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
            fill(&theme("#1a1916", "#f6f3ee", None)),
            "html{background:#f6f3ee}:where(a){color:var(--site-link)}"
        );
        assert_eq!(
            fill(&theme("#ffffff", "#101010", None)),
            "html{background:#101010;color-scheme:dark}:where(a){color:var(--site-link)}"
        );
    }
}
