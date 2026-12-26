//! The look of the old theme: the global styles of a block theme, a
//! `theme.json` beside the export, and the site settings of Elementor.

use super::builders::text_at;
use super::{php, RawPost};
use crate::import::migrate::theme::Theme;
use serde_json::Value;

/// Palettes are lists in a `theme.json`, and lists by their origin in what
/// people changed. Their own come first.
fn lists(value: &Value) -> Vec<&Value> {
    match value {
        Value::Array(list) => list.iter().collect(),
        Value::Object(map) => ["custom", "theme"]
            .iter()
            .filter_map(|origin| map.get(*origin)?.as_array())
            .flatten()
            .collect(),
        _ => Vec::new(),
    }
}

/// `theme_json` are the files of that name in the archive.
pub fn read(posts: &[RawPost], theme_json: &[Value]) -> Theme {
    let mut theme = Theme::default();
    let own = posts.iter().filter(|p| p.kind == "wp_global_styles");
    let own = own.filter_map(|p| serde_json::from_str::<Value>(&p.content).ok());
    let all: Vec<Value> = own.chain(theme_json.iter().cloned()).collect();
    // What the page is drawn in, before any name takes a role for itself.
    for json in &all {
        roles(json, &all, &mut theme);
    }
    for json in &all {
        for c in lists(&json["settings"]["color"]["palette"])
            .into_iter()
            .take(200)
        {
            theme.add_color(
                text_at(c, &["slug"]),
                text_at(c, &["name"]),
                text_at(c, &["color"]),
            );
        }
        let letters = &json["settings"]["typography"];
        for s in lists(&letters["fontSizes"]).into_iter().take(50) {
            theme.add_size(
                text_at(s, &["slug"]),
                text_at(s, &["name"]),
                text_at(s, &["size"]),
            );
        }
    }
    let kits = posts.iter().filter(|p| {
        p.kind == "elementor_library" && p.meta("_elementor_template_type") == Some("kit")
    });
    for kit in kits {
        if let Some(settings) = kit.meta("_elementor_page_settings").and_then(settings) {
            elementor(&settings, &mut theme);
        }
    }
    theme
}

fn settings(raw: &str) -> Option<Value> {
    match raw.starts_with('{') {
        true => serde_json::from_str(raw).ok(),
        false => php::unserialize(raw),
    }
}

fn roles(json: &Value, all: &[Value], theme: &mut Theme) {
    let styles = &json["styles"];
    let find = |raw: &str, group: &str, key: &str| {
        let slug = raw
            .strip_prefix("var:preset|")
            .and_then(|r| r.strip_prefix(group)?.strip_prefix('|'))
            .or_else(|| {
                let rest = raw.strip_prefix("var(--wp--preset--")?;
                rest.strip_prefix(group)?
                    .strip_prefix("--")?
                    .strip_suffix(')')
            });
        let Some(slug) = slug else {
            return (!raw.is_empty()).then(|| raw.to_owned());
        };
        let (list, own) = match group {
            "color" => (["color", "palette"], "color"),
            _ => (["typography", "fontFamilies"], key),
        };
        let mut known = all
            .iter()
            .flat_map(|j| lists(&j["settings"][list[0]][list[1]]));
        let named = known.find(|c| c["slug"].as_str() == Some(slug))?;
        Some(text_at(named, &[own]).to_owned())
    };
    let color = |path: &[&str]| find(text_at(styles, path), "color", "color");
    let hex = |raw: Option<String>| raw.as_deref().and_then(super::super::theme::written);
    let font = |path: &[&str]| {
        find(text_at(styles, path), "font-family", "fontFamily").and_then(|f| family(&f))
    };
    let paper = hex(color(&["color", "background"]));
    let ink = hex(color(&["color", "text"]));
    let accent = hex(color(&["elements", "button", "color", "background"]))
        .or_else(|| hex(color(&["elements", "link", "color", "text"])));
    theme.paper = theme.paper.take().or(paper);
    theme.ink = theme.ink.take().or(ink);
    let is_new = |c: &String| Some(c) != theme.ink.as_ref() && Some(c) != theme.paper.as_ref();
    let accent = accent.filter(is_new);
    theme.accent = theme.accent.take().or(accent);
    theme.font = theme
        .font
        .take()
        .or_else(|| font(&["typography", "fontFamily"]));
    let headings = ["heading", "h1", "h2"];
    let headings = headings
        .iter()
        .find_map(|h| font(&["elements", h, "typography", "fontFamily"]));
    theme.headings = theme.headings.take().or(headings);
}

/// The first name of `"Open Sans", sans-serif`.
fn family(raw: &str) -> Option<String> {
    let first = raw
        .split(',')
        .next()?
        .trim()
        .trim_matches(['"', '\''])
        .trim();
    let is_name = (1..=60).contains(&first.len())
        && first
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-'));
    let is_general = matches!(
        first.to_ascii_lowercase().as_str(),
        "inherit"
            | "serif"
            | "sans-serif"
            | "monospace"
            | "system-ui"
            | "cursive"
            | "-apple-system"
            | "blinkmacsystemfont"
            | "default"
    );
    (is_name && !is_general).then(|| first.to_owned())
}

fn elementor(kit: &Value, theme: &mut Theme) {
    let named = |group: &str| {
        let list = &kit[group];
        match list {
            Value::Array(list) => list.iter().collect::<Vec<_>>(),
            Value::Object(map) => map.values().collect(),
            _ => Vec::new(),
        }
    };
    let colors: Vec<&Value> = named("system_colors")
        .into_iter()
        .chain(named("custom_colors"))
        .take(200)
        .collect();
    let of = |id: &str| {
        let known = colors.iter().find(|c| c["_id"].as_str() == Some(id))?;
        super::super::theme::written(text_at(known, &["color"]))
    };
    theme.ink = theme.ink.take().or_else(|| of("text"));
    theme.accent = theme.accent.take().or_else(|| of("accent"));
    let paper = text_at(kit, &["body_background_color"]);
    theme.paper = theme
        .paper
        .take()
        .or_else(|| super::super::theme::written(paper));
    for c in &colors {
        let id = format!("elementor-{}", text_at(c, &["_id"]));
        theme.add_color(&id, text_at(c, &["title"]), text_at(c, &["color"]));
    }
    for (id, slot) in [("text", &mut theme.font), ("primary", &mut theme.headings)] {
        let fonts = named("system_typography");
        let known = fonts.into_iter().find(|f| f["_id"].as_str() == Some(id));
        let name = known.map(|f| text_at(f, &["typography_font_family"]));
        *slot = slot.take().or_else(|| family(name?));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_block_theme_gives_its_colours_sizes_and_letters() {
        let json = json!({
            "settings": {
                "color": { "palette": [
                    { "slug": "base", "name": "Base", "color": "#FFF8F0" },
                    { "slug": "contrast", "name": "Contrast", "color": "#221100" },
                    { "slug": "primary", "name": "Rust", "color": "#B5482A" },
                    { "slug": "moss", "name": "Moss", "color": "#5A6B3B" }
                ]},
                "typography": {
                    "fontFamilies": [{ "slug": "body", "name": "Lora", "fontFamily": "\"Lora\", serif" }],
                    "fontSizes": [{ "slug": "hero", "name": "Hero", "size": "4rem" },
                                  { "slug": "evil", "name": "x", "size": "expression(alert(1))" }]
                }
            },
            "styles": {
                "color": { "background": "var(--wp--preset--color--base)", "text": "var:preset|color|contrast" },
                "typography": { "fontFamily": "var:preset|font-family|body" },
                "elements": { "button": { "color": { "background": "var(--wp--preset--color--primary)" } } }
            }
        });
        let theme = read(&[], &[json]);
        assert_eq!(theme.paper.as_deref(), Some("#fff8f0"));
        assert_eq!(theme.ink.as_deref(), Some("#221100"));
        assert_eq!(theme.accent.as_deref(), Some("#b5482a"));
        assert_eq!(theme.font.as_deref(), Some("Lora"));
        let names: Vec<&str> = theme.colors.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["Moss"]);
        assert_eq!(theme.sizes.len(), 1);
        assert_eq!(theme.named("contrast").unwrap(), "var(--site-ink)");
        assert_eq!(theme.size("hero").unwrap(), "var(--site-text-old-hero)");
    }

    #[test]
    fn a_kit_of_elementor_gives_its_colours() {
        let kit = json!({
            "system_colors": [
                { "_id": "primary", "title": "Primary", "color": "#112233" },
                { "_id": "text", "title": "Text", "color": "#333333" },
                { "_id": "accent", "title": "Accent", "color": "#CC5500" }
            ],
            "custom_colors": [{ "_id": "a1b2", "title": "Cream", "color": "#FFF3E0" }],
            "system_typography": [{ "_id": "text", "typography_font_family": "Roboto" }]
        });
        let mut theme = Theme::default();
        elementor(&kit, &mut theme);
        assert_eq!(theme.accent.as_deref(), Some("#cc5500"));
        assert_eq!(
            theme.named("elementor-accent").unwrap(),
            "var(--site-accent)"
        );
        assert_eq!(theme.named("elementor-text").unwrap(), "var(--site-ink)");
        let cream = theme.named("elementor-a1b2").unwrap();
        assert!(cream.starts_with("var(--site-c-"), "{cream}");
        assert_eq!(theme.font.as_deref(), Some("Roboto"));
    }
}
