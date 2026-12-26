//! Colours, fonts and sizes of an old theme, as names of ours.

use crate::import::color::Color;
use gesso_core::content::Node;
use gesso_core::css::sanitize_css;
use gesso_core::design::Group;
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;

/// More names nobody finds his way in.
const MAX_COLORS: usize = 16;
const MAX_SIZES: usize = 8;
const MAX_KNOWN: usize = 500;

/// A name of the old theme and what it stands for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ThemeName {
    pub id: String,
    pub name: String,
    pub value: String,
}

/// What the old theme looked like. Empty when the export does not say.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Theme {
    /// Of the text, behind it, and of links and buttons.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ink: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paper: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accent: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub colors: Vec<ThemeName>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sizes: Vec<ThemeName>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    /// Of headings, where it is another one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub headings: Option<String>,
    /// What the old site calls them, and the value for a style.
    #[serde(skip)]
    known: BTreeMap<String, String>,
    #[serde(skip)]
    known_sizes: BTreeMap<String, String>,
}

/// The colours every WordPress has, whatever its theme.
const WORDPRESS: &[(&str, &str)] = &[
    ("black", "#000000"),
    ("cyan-bluish-gray", "#abb8c3"),
    ("light-green-cyan", "#7bdcb5"),
    ("luminous-vivid-amber", "#fcb900"),
    ("luminous-vivid-orange", "#ff6900"),
    ("pale-cyan-blue", "#8ed1fc"),
    ("pale-pink", "#f78da7"),
    ("vivid-cyan-blue", "#0693e3"),
    ("vivid-green-cyan", "#00d084"),
    ("vivid-purple", "#9b51e0"),
    ("vivid-red", "#cf2e2e"),
    ("white", "#ffffff"),
];

impl Theme {
    pub fn is_empty(&self) -> bool {
        let told = [&self.ink, &self.paper, &self.accent, &self.font];
        told.iter().all(|v| v.is_none())
            && self.headings.is_none()
            && self.colors.is_empty()
            && self.sizes.is_empty()
    }

    /// A colour of the old theme, by what it is called there.
    pub fn add_color(&mut self, slug: &str, name: &str, value: &str) {
        let Some(value) = written(value) else {
            return;
        };
        if slug.is_empty() || self.known.len() >= MAX_KNOWN || self.known.contains_key(slug) {
            return;
        }
        let role = match slug.to_ascii_lowercase().as_str() {
            "contrast" | "foreground" | "text" | "ink" | "body-text" => Some(&mut self.ink),
            "base" | "background" | "paper" => Some(&mut self.paper),
            "primary" | "accent" | "accent-1" | "brand" => Some(&mut self.accent),
            _ => None,
        };
        if let Some(role) = role.filter(|role| role.is_none()) {
            *role = Some(value.clone());
        }
        if let Some(own) = self.own(&value) {
            self.known.insert(slug.to_owned(), own);
            return;
        }
        let id = id_of(slug);
        let is_free = !id.is_empty() && self.colors.iter().all(|c| c.id != id);
        if !is_free || self.colors.len() >= MAX_COLORS {
            self.known.insert(slug.to_owned(), value);
            return;
        }
        let name = short(name, slug);
        let css = format!("var({})", Group::Color.variable(&id));
        self.colors.push(ThemeName { id, name, value });
        self.known.insert(slug.to_owned(), css);
    }

    /// A size of letters.
    pub fn add_size(&mut self, slug: &str, name: &str, value: &str) {
        let is_plain = value.len() < 100 && !value.contains("var(");
        let Some(value) = sanitize_css("font-size", value).filter(|_| is_plain) else {
            return;
        };
        let id = id_of(&format!("old-{slug}"));
        if self.known_sizes.contains_key(slug) || self.sizes.len() >= MAX_SIZES || slug.is_empty() {
            return;
        }
        let css = format!("var({})", Group::Type.variable(&id));
        self.known_sizes.insert(slug.to_owned(), css);
        self.sizes.push(ThemeName {
            id,
            name: short(name, slug),
            value: value.to_owned(),
        });
    }

    /// The name we have for a colour already.
    fn own(&self, value: &str) -> Option<String> {
        let role = |own: &Option<String>, id: &str| {
            (own.as_deref() == Some(value)).then(|| format!("var({})", Group::Color.variable(id)))
        };
        role(&self.accent, "accent")
            .or_else(|| role(&self.ink, "ink"))
            .or_else(|| role(&self.paper, "paper"))
            .or_else(|| {
                let same = self.colors.iter().find(|c| c.value == value)?;
                Some(format!("var({})", Group::Color.variable(&same.id)))
            })
    }

    /// A colour as a style of ours takes it: a name where there is one.
    /// `raw` is a colour, `var(--wp--preset--color--primary)` or
    /// `var:preset|color|primary`.
    pub fn color(&self, raw: &str) -> Option<String> {
        let raw = raw.trim();
        if let Some(slug) = preset(raw, "color") {
            return self.named(slug);
        }
        let value = written(raw)?;
        Some(self.own(&value).unwrap_or(value))
    }

    /// The colour with this name at the old site. A theme that the export does
    /// not have still says by the name what it is for.
    pub fn named(&self, slug: &str) -> Option<String> {
        if let Some(known) = self.known.get(slug) {
            return Some(known.clone());
        }
        let own = WORDPRESS.iter().find(|(name, _)| *name == slug);
        if let Some((_, value)) = own {
            return Some((*value).to_owned());
        }
        let slug = slug.to_ascii_lowercase();
        let has = |words: &[&str]| words.iter().any(|w| slug.contains(w));
        let id = if has(&["contrast", "foreground", "text", "dark"]) {
            "ink"
        } else if has(&["base", "background", "white"]) {
            "paper"
        } else if has(&["primary", "accent", "brand"]) {
            "accent"
        } else if has(&["secondary", "tertiary", "light", "subtle"]) {
            "surface"
        } else {
            return None;
        };
        Some(format!("var({})", Group::Color.variable(id)))
    }

    /// A size of letters with this name at the old site.
    pub fn size(&self, raw: &str) -> Option<String> {
        let slug = preset(raw, "font-size").unwrap_or(raw);
        if let Some(known) = self.known_sizes.get(slug) {
            return Some(known.clone());
        }
        let id = match slug {
            "small" | "x-small" => "small",
            "medium" | "normal" => "normal",
            "large" => "lead",
            "x-large" => "heading-s",
            "xx-large" | "huge" => "heading-m",
            _ => return None,
        };
        Some(format!("var({})", Group::Type.variable(id)))
    }

    /// Every name that only this theme has, and what stands for it on a site
    /// that did not take the theme over.
    pub fn values(&self) -> impl Iterator<Item = (String, &str)> {
        let colors = self.colors.iter().map(|c| (Group::Color, c));
        let sizes = self.sizes.iter().map(|s| (Group::Type, s));
        colors
            .chain(sizes)
            .map(|(group, n)| (format!("var({})", group.variable(&n.id)), n.value.as_str()))
    }
}

/// Values instead of names in the styles of `node`.
pub fn without_names(node: &mut Node, plain: &BTreeMap<String, String>) {
    for value in node.style.values_mut() {
        let Some(old) = value.as_str().filter(|v| v.contains("var(")) else {
            continue;
        };
        let mut new = old.to_owned();
        for (name, value) in plain {
            new = new.replace(name, value);
        }
        if new != old {
            *value = Value::String(new);
        }
    }
    node.children
        .iter_mut()
        .for_each(|c| without_names(c, plain));
}

/// `primary` in `var(--wp--preset--color--primary)` and in
/// `var:preset|color|primary`.
fn preset<'a>(raw: &'a str, group: &str) -> Option<&'a str> {
    let css = raw
        .strip_prefix("var(--wp--preset--")
        .and_then(|r| r.strip_prefix(group)?.strip_prefix("--"))
        .map(|r| r.split([')', ',']).next().unwrap_or(r).trim());
    css.or_else(|| {
        raw.strip_prefix("var:preset|")?
            .strip_prefix(group)?
            .strip_prefix('|')
    })
}

/// `#0a5cff`, or nothing for something that is no colour.
pub fn written(raw: &str) -> Option<String> {
    if raw.len() > 100 {
        return None;
    }
    let raw = raw.trim();
    let color = Color::read(raw, None).or_else(|| Color::read(&format!("#{raw}"), None))?;
    let value = color.write();
    sanitize_css("color", &value).map(str::to_owned)
}

/// A name as names of a theme are written here.
fn id_of(slug: &str) -> String {
    let slug = super::slug::slugify(slug.strip_prefix("elementor-").unwrap_or(slug));
    let id: String = slug.chars().take(28).collect();
    let id = id.trim_matches('-');
    // The names of ours keep their meaning.
    let is_ours = Group::ALL.iter().any(|g| {
        gesso_core::design::Design::built_in()
            .names(*g)
            .iter()
            .any(|n| n.id == id)
    });
    match id.starts_with(|c: char| c.is_ascii_lowercase()) && !is_ours {
        true => id.to_owned(),
        false if id.is_empty() => String::new(),
        false => format!("old-{id}"),
    }
}

fn short(name: &str, slug: &str) -> String {
    let name = super::markup::plain(name);
    let name = match name.trim() {
        "" => super::build::label(slug),
        name => name.to_owned(),
    };
    let clean = name.chars().filter(|c| !c.is_control()).take(40);
    clean.collect::<String>().trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_get_one_name_and_what_means_the_same_is_ours() {
        let mut theme = Theme::default();
        theme.add_color("primary", "Brand", "#0A5CFF");
        theme.add_color("sand", "Sand", "rgb(240, 230, 210)");
        theme.add_color("also-sand", "Sand again", "#f0e6d2");
        theme.add_color("evil", "Evil", "url(javascript:alert(1))");
        assert_eq!(theme.accent.as_deref(), Some("#0a5cff"));
        assert_eq!(theme.colors.len(), 1);
        assert_eq!(theme.color("#0a5cff").unwrap(), "var(--site-accent)");
        let sand = "var(--site-c-sand)";
        assert_eq!(theme.color("var:preset|color|sand").unwrap(), sand);
        assert_eq!(
            theme.color("var(--wp--preset--color--also-sand)").unwrap(),
            sand
        );
        assert_eq!(theme.color("evil"), None);
        assert_eq!(theme.named("vivid-red").unwrap(), "#cf2e2e");
        assert_eq!(theme.named("my-primary-2").unwrap(), "var(--site-accent)");
    }

    #[test]
    fn names_of_ours_are_not_taken() {
        let mut theme = Theme::default();
        theme.add_color("surface", "Surface", "#eeeeee");
        theme.add_color("9-1", "Nine", "#999999");
        let ids: Vec<&str> = theme.colors.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["old-surface", "old-9-1"]);
        assert!(ids.iter().all(|id| gesso_core::blocks::is_name(id)));
    }
}
