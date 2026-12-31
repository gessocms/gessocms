//! What there is to build with, as an app or a model reads it. It comes from
//! the same tables that every answer is checked against.

use super::say::told as say;
use super::value::names_of;
use gesso_core::blocks::{self, PropType};
use gesso_core::content::Schema;
use gesso_core::css::{self, style_props, State};
use gesso_core::icons;
use gesso_core::sections::{self, Said, Section};
use std::collections::BTreeMap;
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
        // Those of add-ons are different on every site: see [`super::addon`].
        let own = |(kind, _): &(&str, _)| *kind != gesso_core::addons::KIND;
        let all = blocks::all().filter(|(_, block)| block.agent).filter(own);
        for (kind, block) in all {
            // Every block takes block styles, so [`moments`] says it once.
            let names = names_of(kind).into_iter();
            let names = names.filter(|name| *name != "classes").map(|name| {
                let Some(prop) = blocks::prop(kind, name) else {
                    return name.to_owned();
                };
                match prop.kind {
                    PropType::Url if kind == "embed" => {
                        format!("{name} (an address, or a street and town for a map)")
                    }
                    PropType::Level => format!("{name} (1 to 6)"),
                    PropType::Length => format!("{name} (pixels)"),
                    // Its name alone says little.
                    PropType::Flag => format!("{name} (true: {})", prop.name.to_lowercase()),
                    PropType::Number => format!("{name} (number: {})", prop.name.to_lowercase()),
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

/// When a style can be another one, and how a block wears the styles of the
/// site.
pub(crate) fn moments() -> &'static str {
    static MOMENTS: LazyLock<String> = LazyLock::new(|| {
        let can = |state: &&State, kind: &str| {
            blocks::block(kind).is_some_and(|block| block.agent && block.has_state(state))
        };
        let (enter, states): (Vec<_>, Vec<_>) =
            css::states().iter().partition(|one| one.is_enter());
        // States by the blocks that have them.
        let mut on: BTreeMap<Vec<&str>, Vec<&str>> = BTreeMap::new();
        for state in states {
            let kinds = blocks::all().map(|(kind, _)| kind);
            let kinds: Vec<&str> = kinds.filter(|kind| can(&state, kind)).collect();
            on.entry(kinds).or_default().push(&state.id);
        }
        let most = on.keys().map(Vec::len).max().unwrap_or_default();
        let on = on.iter().map(|(kinds, states)| {
            let of = match kinds.len() == most {
                true => "any block".to_owned(),
                false => kinds.join(", "),
            };
            format!("{} ({of})", states.join(", "))
        });
        let may = style_props().filter(|(_, prop)| prop.agent && prop.states);
        let may: Vec<&str> = may.map(|(name, _)| name).collect();
        let enter = enter.iter().flat_map(|one| one.only());
        let enter: Vec<&str> = enter.map(String::as_str).collect();
        say::moments(
            &on.collect::<Vec<_>>().join(", "),
            &may.join(", "),
            &enter.join(", "),
        )
    });
    &MOMENTS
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
            let told = block.agent && kind != gesso_core::addons::KIND;
            assert_eq!(line, told, "{kind}");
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
        for state in css::states() {
            assert!(moments().contains(state.id.as_str()), "{}", state.id);
        }
        assert!(moments().contains("(any block)") && moments().contains("opacity"));
        // A model reads this with every question.
        let size = blocks().len() + sections().len() + styles().len() + moments().len();
        assert!(size < 15_000, "{size}");
    }
}
