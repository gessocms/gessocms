//! The drawings that an icon block can show, from `icons.json`.
//!
//! Those with `sites` are the marks of other sites, from Simple Icons 13
//! (CC0 1.0). The rest is from Lucide 0.460 (ISC License, copyright Lucide
//! Contributors 2022; parts copyright Cole Bemis 2013-2022, MIT License). See
//! `icons.LICENSE`.

use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::LazyLock;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Icon {
    /// What it shows.
    pub name: String,
    /// Other words somebody may look for.
    #[serde(default)]
    pub search: String,
    /// The site whose mark it is. Such a mark is filled, the rest is drawn with
    /// a line.
    #[serde(default)]
    pub sites: Vec<String>,
    /// SVG shapes in a square of 24.
    pub draw: String,
}

static ICONS: LazyLock<BTreeMap<String, Icon>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("icons.json")).expect("icons.json holds every drawing")
});

#[must_use]
pub fn icon(name: &str) -> Option<&'static Icon> {
    ICONS.get(name)
}

pub fn all() -> impl Iterator<Item = (&'static str, &'static Icon)> {
    ICONS.iter().map(|(name, icon)| (name.as_str(), icon))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// They go into pages as they are.
    #[test]
    fn a_drawing_is_shapes_and_nothing_else() {
        let shapes = [
            "path", "circle", "rect", "line", "polyline", "polygon", "ellipse",
        ];
        for (id, icon) in all() {
            assert!(!icon.name.is_empty(), "{id}");
            assert!(
                icon.draw.starts_with('<') && icon.draw.ends_with("/>"),
                "{id}"
            );
            for shape in icon.draw.split('<').skip(1) {
                let (tag, rest) = shape.split_once(' ').unwrap();
                assert!(shapes.contains(&tag), "{id}: {tag}");
                let known = |c: char| c.is_ascii_alphanumeric() || " =\"-.,/>".contains(c);
                assert!(rest.chars().all(known), "{id}");
            }
        }
    }
}
