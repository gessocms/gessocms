//! The blocks a page is made of, from `blocks.json`.
//!
//! That file is the only list. What an edit may set, what the editor offers,
//! what an agent is told, and which properties count as content all come from
//! it, so a new block is described once. How a block is drawn is code:
//! `gesso-render/src/html.rs` for visitors, `editor/src/canvas/runtime.ts` on
//! the canvas.

use crate::changes::{
    looks_like_anchor, looks_like_code, looks_like_href, looks_like_img, FORMATS,
};
use crate::css::{Applies, State};
use serde::Deserialize;
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::sync::LazyLock;

/// Longest word for "Add another ...".
const MAX_WORD: usize = 40;

/// Property names a later version will use, for movement. No block may take one
/// for something else.
pub const RESERVED_PROPS: &[&str] = &["motion"];

/// Longest list of block styles on one block.
pub const MAX_CLASSES: usize = 8;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Block {
    /// What people call it.
    pub name: String,
    /// One sentence for the menu it is chosen from, and for agents.
    pub about: String,
    /// Other words somebody may look for.
    #[serde(default)]
    pub search: String,
    /// Whether a bare one may be added and removed without the permission to
    /// change the design.
    #[serde(default)]
    pub plain: bool,
    /// Whether it holds other blocks.
    #[serde(default, rename = "box")]
    pub holds: bool,
    /// The property with the words of the block, which a page stores as its text.
    #[serde(default)]
    pub text: Option<String>,
    /// Which styles of the site theme it can wear.
    #[serde(default)]
    pub looks: Option<Looks>,
    /// Whether a visitor can press it, so that it looks different when it has
    /// the focus or leads to where they are.
    #[serde(default)]
    pub states: bool,
    /// Whether a visitor opens and closes it.
    #[serde(default)]
    pub opens: bool,
    /// Whether it can have styles. A shared part has none: its blocks do.
    #[serde(default = "yes")]
    pub styled: bool,
    /// Whether agents may add it.
    #[serde(default = "yes")]
    pub agent: bool,
    /// Whether the server writes the HTML of it, also for the canvas, because
    /// it shows something that is not in the page: a form, the menu, a file.
    #[serde(default)]
    pub drawn: bool,
    pub props: BTreeMap<String, Prop>,
    #[serde(default)]
    pub start: Start,
    /// What the menus offer in place of the block itself, when one block is
    /// several things to people, such as a map and a film.
    #[serde(default)]
    pub choices: Vec<Choice>,
}

/// A block under a name of its own, with something in it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    pub id: String,
    pub name: String,
    pub about: String,
    #[serde(default)]
    pub search: String,
    #[serde(default)]
    pub start: Start,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Looks {
    Text,
    Button,
    /// Block styles. Any block can wear them, several at a time, in `classes`.
    Block,
}

impl Looks {
    pub const ALL: [Self; 3] = [Self::Text, Self::Button, Self::Block];
}

/// What a new one starts with.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Start {
    pub props: Map<String, Value>,
    pub style: Map<String, Value>,
    pub children: Vec<Seed>,
}

/// A block inside a new one.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Seed {
    pub kind: String,
    #[serde(default)]
    pub props: Map<String, Value>,
    #[serde(default)]
    pub style: Map<String, Value>,
    #[serde(default)]
    pub children: Vec<Seed>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Prop {
    #[serde(rename = "type")]
    pub kind: PropType,
    /// What people call it. Empty for one that no screen shows.
    #[serde(default)]
    pub name: String,
    /// Words, addresses and pictures, which writing may change. The rest is design.
    #[serde(default)]
    pub content: bool,
    /// Whether an agent may set it.
    #[serde(default)]
    pub agent: bool,
    /// Whether the editor needs it on every block of this kind.
    #[serde(default)]
    pub required: bool,
    /// What the editor gets when the page has nothing stored.
    #[serde(default)]
    pub default: Option<Value>,
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
    /// The values of a `choice`.
    #[serde(default)]
    pub options: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PropType {
    Text,
    /// A page of this site, a web address, a mail address or a phone number.
    Url,
    Picture,
    Flag,
    /// One of `options`.
    Choice,
    /// Between `min` and `max`.
    Number,
    /// Of a heading, 1 to 6.
    Level,
    /// Pixels as a number from 0 to `max`. Text with a unit is stored as well,
    /// but does not show.
    Length,
    /// Part of an address after `#`.
    Anchor,
    /// How a bound date or number is written.
    Format,
    /// A text or button style of the site theme.
    Look,
    /// Block styles of the site theme, with a space between them.
    Classes,
    /// A short plain word for a button of the editor.
    Word,
    /// The name of a drawing in `icons.json`.
    Icon,
    /// Id of a form of the site.
    Form,
    /// Id of a shared part.
    Part,
    /// What a page says differently in a shared part.
    Own,
    /// Id of a look of the shared part.
    Variant,
    /// The looks a shared part has, beside the usual one.
    Variants,
    /// What a block of a shared part leaves to its pages, and its other looks.
    Shared,
    /// Name of a block that an add-on brings.
    Addon,
    /// What somebody wrote into it.
    Fields,
    /// The look that was chosen for it.
    Options,
    /// The locations that have it, see [`crate::places`].
    Where,
}

impl Prop {
    /// Whether an edit may store `value`.
    #[must_use]
    pub fn accepts(&self, value: &Value) -> bool {
        let text = value.as_str();
        match self.kind {
            PropType::Text => text.is_some(),
            PropType::Url => text.is_some_and(|s| looks_like_href(s) || looks_like_code(s)),
            PropType::Picture => text.is_some_and(looks_like_img),
            PropType::Flag => value.is_boolean(),
            PropType::Choice => text.is_some_and(|s| self.options.iter().any(|o| o == s)),
            PropType::Number => value.as_f64().is_some_and(|n| self.in_range(n)),
            PropType::Level => matches!(value.as_u64(), Some(1..=6)),
            PropType::Length => value.is_number() || value.is_string(),
            PropType::Anchor => text.is_some_and(looks_like_anchor),
            PropType::Format => text.is_some_and(|s| FORMATS.contains(&s)),
            PropType::Look | PropType::Variant => text.is_some_and(is_name),
            PropType::Classes => text.is_some_and(is_classes),
            PropType::Word => text.is_some_and(is_word),
            PropType::Icon => text.is_some_and(|s| crate::icons::icon(s).is_some()),
            PropType::Part | PropType::Form => {
                text.is_some_and(|s| crate::content::validate_id(s).is_ok())
            }
            PropType::Own => crate::parts::is_own(value),
            PropType::Variants => crate::parts::is_variants(value),
            PropType::Shared => crate::parts::is_shared(value),
            PropType::Addon => text.is_some_and(|name| crate::addons::split_name(name).is_some()),
            PropType::Fields => crate::addons::is_fields(value),
            PropType::Options => crate::addons::is_options(value),
            PropType::Where => crate::places::is_where(value),
        }
    }

    /// `value` as visitors get it, or `None` when it is left out. Pages from
    /// imports and older versions hold values that no edit would store today.
    #[must_use]
    pub fn published(&self, value: &Value) -> Option<Value> {
        match self.kind {
            PropType::Level => {
                let n = value
                    .as_u64()
                    .or_else(|| value.as_i64().map(|n| n.max(0) as u64))?;
                Some(Value::from(n.clamp(1, 6)))
            }
            PropType::Length => {
                let shows = value.as_f64().is_some_and(|n| self.in_range(n));
                shows.then(|| value.clone())
            }
            // `parts::expand` reads them, and a page has no trace of them.
            PropType::Variants | PropType::Shared => None,
            _ => self.accepts(value).then(|| value.clone()),
        }
    }

    /// `value` as the editor gets it.
    #[must_use]
    pub fn in_editor(&self, value: &Value) -> Option<Value> {
        match self.kind {
            PropType::Level => self.published(value),
            PropType::Length => value.is_number().then(|| value.clone()),
            PropType::Flag => (value == &Value::Bool(true)).then(|| value.clone()),
            _ => self.accepts(value).then(|| value.clone()),
        }
    }

    fn in_range(&self, n: f64) -> bool {
        n.is_finite() && n >= self.min.unwrap_or(0.0) && self.max.is_none_or(|max| n <= max)
    }
}

/// An id of a style in the site theme: `title`, `button-2`.
#[must_use]
pub fn is_name(s: &str) -> bool {
    let b = s.as_bytes();
    (1..=32).contains(&b.len())
        && b[0].is_ascii_lowercase()
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
}

/// Block styles as a block wears them: their ids, with a space between them.
#[must_use]
pub fn is_classes(s: &str) -> bool {
    let names = s.split(' ').collect::<Vec<_>>();
    names.len() <= MAX_CLASSES && names.into_iter().all(is_name)
}

fn is_word(s: &str) -> bool {
    !s.trim().is_empty()
        && s.chars().count() <= MAX_WORD
        && !s
            .chars()
            .any(|c| c.is_control() || matches!(c, '<' | '>' | '&'))
}

static BLOCKS: LazyLock<BTreeMap<String, Block>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("blocks.json")).expect("blocks.json describes every block")
});

/// Properties of every block that can have styles.
static SHARED: LazyLock<BTreeMap<String, Prop>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("shared-props.json"))
        .expect("shared-props.json describes properties")
});

/// Properties by name, whichever block has them.
static PROPS: LazyLock<BTreeMap<&'static str, &'static Prop>> = LazyLock::new(|| {
    let props = BLOCKS.values().flat_map(|block| &block.props);
    let props = props.chain(SHARED.iter());
    props.map(|(name, prop)| (name.as_str(), prop)).collect()
});

/// Properties that make a shared part: on the page around it, and on every block.
static OF_PARTS: LazyLock<[(&'static str, Prop); 2]> = LazyLock::new(|| {
    let prop = |kind| Prop {
        kind,
        name: String::new(),
        content: false,
        agent: false,
        required: false,
        default: None,
        min: None,
        max: None,
        options: Vec::new(),
    };
    [
        (crate::parts::VARIANTS, prop(PropType::Variants)),
        (crate::parts::SHARED, prop(PropType::Shared)),
    ]
});

/// A property that no block has for itself, because it is about shared parts.
#[must_use]
pub fn part_prop(kind: &str, name: &str) -> Option<&'static Prop> {
    let [variants, shared] = &*OF_PARTS;
    let (known, prop) = match kind {
        "page" => variants,
        _ => shared,
    };
    (name == *known && (kind == "page" || block(kind).is_some())).then_some(prop)
}

/// The block with this `kind`. The page around all of them is not one.
#[must_use]
pub fn block(kind: &str) -> Option<&'static Block> {
    BLOCKS.get(kind)
}

/// Every block with its kind, in alphabetical order.
pub fn all() -> impl Iterator<Item = (&'static str, &'static Block)> {
    BLOCKS.iter().map(|(kind, block)| (kind.as_str(), block))
}

/// Every property of a kind of block, with those that all styled ones share.
pub fn props(block: &'static Block) -> impl Iterator<Item = (&'static String, &'static Prop)> {
    let shared = SHARED.iter().filter(|_| block.styled);
    block.props.iter().chain(shared)
}

/// A property of a kind of block.
#[must_use]
pub fn prop(kind: &str, name: &str) -> Option<&'static Prop> {
    let own = block(kind).and_then(|block| {
        let shared = || SHARED.get(name).filter(|_| block.styled);
        block.props.get(name).or_else(shared)
    });
    own.or_else(|| part_prop(kind, name))
}

/// The block styles that a block wears.
pub fn classes(props: &impl Lookup) -> impl Iterator<Item = &str> {
    let worn = props.text("classes").unwrap_or_default();
    worn.split(' ').filter(|id| is_name(id))
}

/// The properties of a block, however they are kept.
pub trait Lookup {
    fn text(&self, name: &str) -> Option<&str>;
}

impl Lookup for BTreeMap<String, Value> {
    fn text(&self, name: &str) -> Option<&str> {
        self.get(name)?.as_str()
    }
}

impl Lookup for Map<String, Value> {
    fn text(&self, name: &str) -> Option<&str> {
        self.get(name)?.as_str()
    }
}

impl Block {
    /// Whether it can have a style for this state.
    #[must_use]
    pub fn has_state(&self, state: &State) -> bool {
        match state.on {
            Applies::Blocks => self.styled,
            Applies::Links => self.states,
            Applies::Folds => self.opens,
        }
    }
}

/// The property to read a stored value with. Imports left some on blocks of
/// another kind, where they have always been published.
#[must_use]
pub fn stored_prop(kind: &str, name: &str) -> Option<&'static Prop> {
    // A look is one of a shared part. Later versions may give other blocks some.
    let anywhere = || PROPS.get(name).copied();
    prop(kind, name).or_else(|| anywhere().filter(|prop| prop.kind != PropType::Variant))
}

/// The property that holds the words of a block.
#[must_use]
pub fn text_prop(kind: &str) -> &'static str {
    let own = block(kind).and_then(|block| block.text.as_deref());
    own.unwrap_or("text")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::css::{sanitize_style, Key};
    use serde_json::json;

    #[test]
    fn every_block_is_described_in_full() {
        for (kind, block) in all() {
            assert!(
                !block.name.is_empty() && block.about.ends_with('.'),
                "{kind}"
            );
            if let Some(text) = &block.text {
                assert_eq!(block.props[text].kind, PropType::Text, "{kind}");
            }
            assert_eq!(block.looks.is_some(), block.props.contains_key("look"));
            for (name, prop) in &block.props {
                assert!(!RESERVED_PROPS.contains(&name.as_str()), "{kind} {name}");
                assert!(crate::content::validate_field_key(name).is_ok(), "{name}");
                // Only one meaning, because a page may hold it on any block.
                assert_eq!(PROPS[name.as_str()].kind, prop.kind, "{kind} {name}");
                assert_eq!(prop.kind == PropType::Choice, !prop.options.is_empty());
                assert!(!prop.content || !prop.name.is_empty(), "{kind} {name}");
            }
            can_start(kind, &block.start.props, &block.start.style);
            let choices = block.choices.iter().map(|choice| &choice.start);
            for start in choices.chain([&block.start]) {
                can_start(kind, &start.props, &start.style);
                assert!(start.children.is_empty() || block.holds, "{kind}");
                seeds_can_start(&start.children);
            }
            for choice in &block.choices {
                assert!(
                    !choice.name.is_empty() && choice.about.ends_with('.'),
                    "{kind}"
                );
                assert!(choice.id == kind || super::block(&choice.id).is_none());
            }
        }
    }

    fn seeds_can_start(seeds: &[Seed]) {
        for seed in seeds {
            can_start(&seed.kind, &seed.props, &seed.style);
            assert!(seed.children.is_empty() || block(&seed.kind).unwrap().holds);
            seeds_can_start(&seed.children);
        }
    }

    fn can_start(kind: &str, props: &Map<String, Value>, style: &Map<String, Value>) {
        let block = block(kind).unwrap();
        for (name, value) in props {
            assert!(block.props[name].accepts(value), "{kind} {name}");
        }
        for (key, value) in style {
            let value = value.as_str().unwrap();
            assert!(sanitize_style(key, value).is_some(), "{kind} {key}");
            let state = Key::split(key).when();
            assert!(state.is_none_or(|state| block.has_state(state)), "{key}");
        }
    }

    #[test]
    fn every_block_with_styles_wears_block_styles() {
        for (kind, block) in all() {
            assert_eq!(prop(kind, "classes").is_some(), block.styled, "{kind}");
        }
        let classes = prop("container", "classes").unwrap();
        assert!(classes.accepts(&json!("card wide-2")));
        for bad in ["", " card", "card  wide", "Card", "a b c d e f g h i"] {
            assert!(!classes.accepts(&json!(bad)), "{bad}");
        }
        let worn: BTreeMap<String, Value> = [("classes".into(), json!("card WIDE x"))].into();
        assert_eq!(super::classes(&worn).collect::<Vec<_>>(), ["card", "x"]);
    }

    #[test]
    fn stored_values_are_read_as_before() {
        let read =
            |name: &str, value: Value| stored_prop("heading", name).unwrap().published(&value);
        assert_eq!(read("level", json!(9)), Some(json!(6)));
        assert_eq!(read("level", json!(-3)), Some(json!(1)));
        assert_eq!(read("padding", json!(256)), Some(json!(256)));
        assert_eq!(read("padding", json!(257)), None);
        assert_eq!(read("gap", json!("16px")), None);
        assert_eq!(read("href", json!("javascript:alert(1)")), None);
        assert_eq!(read("anchor", json!("prices")), Some(json!("prices")));
    }

    #[test]
    fn a_word_for_the_button_is_short_and_plain() {
        let word = prop("container", "repeats").unwrap();
        for good in ["price", "question", "Preis", "pessoa"] {
            assert!(word.accepts(&json!(good)), "{good}");
        }
        for bad in [json!(""), json!("<b>"), json!("x".repeat(41)), json!(1)] {
            assert!(!word.accepts(&bad), "{bad}");
        }
    }
}
