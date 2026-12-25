//! What there is to build with, as an app or a model reads it. It comes from
//! the same tables that every answer is checked against.

use super::value::names_of;
use gesso_core::blocks::{self, PropType};
use gesso_core::content::Schema;
use gesso_core::css::style_props;
use gesso_core::icons;
use gesso_core::sections::{self, Said, Section};
use std::sync::LazyLock;

/// Most characters of the example words of one text of a section.
const EXAMPLE: usize = 60;
/// Most bytes about the collections of a site.
const MAX_COLLECTIONS: usize = 8 * 1024;

/// The texts of a ready-made section, by name.
pub(crate) fn texts_of(section: &Section) -> String {
    let told = section
        .texts
        .iter()
        .map(|(name, text)| match &text.default {
            Said::Words(_) => name.clone(),
            Said::Entries(rows) => {
                let keys = rows.first().map(|row| row.keys().cloned().collect());
                let keys: Vec<String> = keys.unwrap_or_default();
                format!("{name} (a list of {{{}}})", keys.join(", "))
            }
        });
    told.collect::<Vec<_>>().join(", ")
}

/// One line for each kind of block, with the names that it takes.
pub(crate) fn blocks() -> &'static str {
    static BLOCKS: LazyLock<String> = LazyLock::new(|| {
        let mut out = String::new();
        for (kind, block) in blocks::all().filter(|(_, block)| block.agent) {
            let names = names_of(kind).into_iter().map(|name| {
                let Some(prop) = blocks::prop(kind, name) else {
                    return name.to_owned();
                };
                match prop.kind {
                    PropType::Level => format!("{name} (1 to 6)"),
                    PropType::Length => format!("{name} (pixels)"),
                    PropType::Picture => format!("{name} (a media/ address)"),
                    PropType::Icon => {
                        let icons: Vec<&str> = icons::all().map(|(name, _)| name).collect();
                        format!("{name} (one of {})", icons.join(", "))
                    }
                    PropType::Choice => format!("{name} ({})", prop.options.join(", ")),
                    _ => name.to_owned(),
                }
            });
            let names: Vec<String> = names.collect();
            out.push_str(&format!("{kind}: {}", block.about));
            if !names.is_empty() {
                out.push_str(&format!(" Takes {}.", names.join(", ")));
            }
            if block.holds {
                out.push_str(" Holds other blocks.");
            }
            out.push('\n');
        }
        out
    });
    &BLOCKS
}

/// One line for each ready-made section, with its texts and their examples.
pub(crate) fn sections() -> &'static str {
    static SECTIONS: LazyLock<String> = LazyLock::new(|| {
        let mut out = String::new();
        for (id, section) in sections::all() {
            let example = section.texts.values().find_map(|text| match &text.default {
                Said::Words(words) if !words.is_empty() => {
                    Some(words.chars().take(EXAMPLE).collect::<String>())
                }
                _ => None,
            });
            let example = example.map(|words| format!(" Such as \"{words}\"."));
            out.push_str(&format!(
                "{id}: {} Texts: {}.{}\n",
                section.about,
                texts_of(section),
                example.unwrap_or_default()
            ));
        }
        out
    });
    &SECTIONS
}

/// Names of the styles that `style.<name>` takes.
pub(crate) fn styles() -> &'static str {
    static STYLES: LazyLock<String> = LazyLock::new(|| {
        let all = style_props().filter(|(_, prop)| prop.agent);
        all.map(|(name, _)| name).collect::<Vec<_>>().join(", ")
    });
    &STYLES
}

/// `posts "Posts": title (text), cover (image)`, one collection on a line.
pub(crate) fn collections(schema: &Schema) -> String {
    let mut out = String::new();
    for shape in &schema.collections {
        let fields = shape.fields.iter();
        let fields = fields.map(|field| format!("{} ({})", field.key, field.field_type.as_str()));
        let fields: Vec<String> = fields.collect();
        let name = super::outline::quoted(&shape.collection.name);
        let line = format!("{} {name}: {}\n", shape.collection.slug, fields.join(", "));
        if out.len() + line.len() > MAX_COLLECTIONS {
            break;
        }
        out.push_str(&line);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_that_can_be_added_is_told() {
        for (kind, block) in blocks::all() {
            let line = blocks()
                .lines()
                .any(|line| line.starts_with(&format!("{kind}: ")));
            assert_eq!(line, block.agent, "{kind}");
        }
        for id in sections::all().keys() {
            assert!(
                sections()
                    .lines()
                    .any(|line| line.starts_with(&format!("{id}: "))),
                "{id}"
            );
        }
        assert!(sections().contains("prices (a list of {name, price, text})"));
        assert!(styles().contains("font-size"));
        // A model reads this with every question.
        let size = blocks().len() + sections().len() + styles().len();
        assert!(size < 24_000, "{size}");
    }
}
