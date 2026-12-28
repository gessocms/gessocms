//! Ready-made sections: `sections.json` describes them, and an edit names one
//! instead of sending its blocks. The server builds it, so it knows that the
//! design of what comes out is its own.
//!
//! The editor builds the same tree from the same file, to show it at once. See
//! `editor/src/sections/build.ts`; `sections.cases.json` holds both to it.
//!
//! What a section says is English there. `sections.pt-BR.json` and
//! `sections.es.json` have the same words in the other languages, by the
//! English ones. A site in one of them gives them as the texts of the section.

use crate::changes::{Node, Op, Patch, MAX_OPS};
use crate::content::{new_id, Binding};
use crate::languages::SPOKEN;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::LazyLock;

/// Entries of one list in a section, such as questions.
const MAX_ENTRIES: usize = 24;
/// Blocks of one section.
const MAX_BLOCKS: usize = 512;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Section {
    /// Heading it stands under in the menu it is chosen from.
    pub group: String,
    /// What people call it.
    pub name: String,
    /// One sentence for the menu it is chosen from, and for agents.
    pub about: String,
    /// Other words somebody may look for.
    #[serde(default)]
    pub search: String,
    /// The words, links and pictures that an edit can give, by name.
    pub texts: BTreeMap<String, Text>,
    /// What nobody should publish as it is: prices, times and instructions.
    #[serde(default)]
    pub samples: Vec<Sample>,
    pub tree: Blueprint,
}

/// A text that somebody made up, so that a check can ask for the real one.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Sample {
    pub text: String,
    pub what: Fact,
}

/// What a made-up text stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Fact {
    Phone,
    Hours,
    Address,
    Mail,
    Price,
    /// A promise, a number or a name that only the owner can vouch for.
    Claim,
    /// An instruction in place of the text, or what an example says about itself.
    Text,
    /// The address of a website that does not exist.
    Link,
    /// A picture that came with a starter. The text is its description.
    Picture,
}

impl Fact {
    /// Something with one right answer, which can be asked once for all places.
    pub const fn is_one(self) -> bool {
        matches!(self, Self::Phone | Self::Hours | Self::Address | Self::Mail)
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Text {
    pub name: String,
    pub default: Said,
}

/// Words, or a list of entries with several each.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(untagged)]
pub enum Said {
    Words(String),
    Entries(Vec<BTreeMap<String, String>>),
}

impl Said {
    fn within(&self, lang: Option<&str>) -> Self {
        match self {
            Self::Words(words) => Self::Words(say(lang, words).to_owned()),
            Self::Entries(entries) => {
                let own = |entry: &BTreeMap<String, String>| {
                    let all = entry.iter();
                    all.map(|(key, words)| (key.clone(), say(lang, words).to_owned()))
                        .collect()
                };
                Self::Entries(entries.iter().map(own).collect())
            }
        }
    }
}

pub type Texts = BTreeMap<String, Said>;

/// One block of a section.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Blueprint {
    pub kind: String,
    #[serde(default)]
    pub props: BTreeMap<String, Value>,
    #[serde(default)]
    pub style: BTreeMap<String, Value>,
    /// Property → name of the text it shows.
    #[serde(default)]
    pub says: BTreeMap<String, String>,
    /// What it takes from a list of posts. The name of the list and what an
    /// empty one says may be `{text}`, which stands for a text of the section.
    #[serde(default)]
    pub binding: Option<Binding>,
    /// Name of a text with entries: the children are there once for each.
    #[serde(default)]
    pub each: Option<String>,
    #[serde(default)]
    pub children: Vec<Blueprint>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SectionError {
    Unknown(String),
    /// The section has no such text, or another kind of it.
    Text(String),
    TooLarge,
}

impl std::fmt::Display for SectionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unknown(name) => write!(f, "there is no ready-made section \"{name}\""),
            Self::Text(name) => write!(f, "the section has no text \"{name}\" of this kind"),
            Self::TooLarge => write!(f, "the section would be too large"),
        }
    }
}

static SOURCE: &str = include_str!("sections.json");

static SECTIONS: LazyLock<BTreeMap<String, Section>> = LazyLock::new(|| {
    // The file is part of the program, and a test reads it.
    serde_json::from_str(SOURCE).unwrap_or_default()
});

type Words = HashMap<String, String>;

/// English words of the sections → their own, in the order of [`SPOKEN`].
static WORDS: LazyLock<[Words; SPOKEN.len()]> = LazyLock::new(|| {
    [
        include_str!("sections.pt-BR.json"),
        include_str!("sections.es.json"),
    ]
    .map(|words| serde_json::from_str(words).unwrap_or_default())
});

/// What a section says in `lang`, one of [`SPOKEN`]. English without one.
#[must_use]
pub fn say<'a>(lang: Option<&str>, english: &'a str) -> &'a str
where
    'static: 'a,
{
    let at = lang.and_then(|lang| SPOKEN.iter().position(|own| *own == lang));
    let own = at.and_then(|at| WORDS[at].get(english));
    own.map_or(english, String::as_str)
}

pub fn all() -> &'static BTreeMap<String, Section> {
    &SECTIONS
}

pub fn section(name: &str) -> Option<&'static Section> {
    SECTIONS.get(name)
}

/// Words that nobody wrote: those a new block or a ready-made section starts
/// with.
static EXAMPLES: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    let mut all = HashSet::new();
    for text in SECTIONS.values().flat_map(|section| section.texts.values()) {
        match &text.default {
            Said::Words(words) => drop(all.insert(words.as_str())),
            Said::Entries(entries) => {
                all.extend(
                    entries
                        .iter()
                        .flat_map(BTreeMap::values)
                        .map(String::as_str),
                );
            }
        }
    }
    all.extend(WORDS.iter().flat_map(HashMap::values).map(String::as_str));
    for (_, block) in crate::blocks::all() {
        all.extend(block.start.props.values().filter_map(Value::as_str));
    }
    all
});

/// Whether the program offers these words, so that they say nothing about who
/// wrote them.
#[must_use]
pub fn is_example(words: &str) -> bool {
    EXAMPLES.contains(words)
}

/// The file as it is, for the editor and for agents.
pub fn source() -> &'static str {
    SOURCE
}

struct Builder<'a, I> {
    section: &'a Section,
    texts: &'a Texts,
    ids: I,
    blocks: usize,
}

impl Section {
    /// Its examples in `lang`, one of [`SPOKEN`], to build it with. Only what
    /// differs from English, so nothing for an English site.
    #[must_use]
    pub fn texts_in(&self, lang: Option<&str>) -> Texts {
        let own = self.texts.iter().filter_map(|(name, text)| {
            let own = text.default.within(lang);
            (own != text.default).then(|| (name.clone(), own))
        });
        own.collect()
    }

    /// The blocks of this section with `texts` in place of its examples. Ids
    /// come from `ids`, from top to bottom, and are new ones after that.
    pub fn build(
        &self,
        texts: &Texts,
        ids: impl Iterator<Item = String>,
    ) -> Result<Node, SectionError> {
        for (name, said) in texts {
            let fits = match (self.texts.get(name).map(|text| &text.default), said) {
                (Some(Said::Words(_)), Said::Words(_)) => true,
                (Some(Said::Entries(known)), Said::Entries(entries)) => {
                    let keys = known.first();
                    let known = |key| keys.is_some_and(|keys| keys.contains_key(key));
                    entries.len() <= MAX_ENTRIES && entries.iter().flat_map(|e| e.keys()).all(known)
                }
                _ => false,
            };
            if !fits {
                return Err(SectionError::Text(name.clone()));
            }
        }
        let mut builder = Builder {
            section: self,
            texts,
            ids,
            blocks: 0,
        };
        builder.build(&self.tree, None)
    }
}

/// `{posts}` → `posts`, a text of the section.
fn named(value: &str) -> Option<&str> {
    value.strip_prefix('{')?.strip_suffix('}')
}

type Entry<'a> = (
    &'a BTreeMap<String, String>,
    Option<&'a BTreeMap<String, String>>,
);

impl<'a, I: Iterator<Item = String>> Builder<'a, I> {
    fn said(&self, name: &str) -> Option<&'a Said> {
        let text = self.texts.get(name);
        text.or_else(|| self.section.texts.get(name).map(|text| &text.default))
    }

    fn words(&self, name: &str, entry: Option<Entry<'a>>) -> Result<&'a str, SectionError> {
        if let Some((entry, example)) = entry {
            let own = entry.get(name);
            if let Some(words) = own.or_else(|| example.and_then(|example| example.get(name))) {
                return Ok(words);
            }
        }
        match self.said(name) {
            Some(Said::Words(words)) => Ok(words),
            _ => Err(SectionError::Text(name.to_owned())),
        }
    }

    fn build(
        &mut self,
        from: &'a Blueprint,
        entry: Option<Entry<'a>>,
    ) -> Result<Node, SectionError> {
        self.blocks += 1;
        if self.blocks > MAX_BLOCKS {
            return Err(SectionError::TooLarge);
        }
        let id = self.ids.next().unwrap_or_else(new_id);
        let mut props = from.props.clone();
        for (prop, name) in &from.says {
            let words = self.words(name, entry)?;
            // An address or a description that was left empty is not there.
            let words_of_block =
                crate::blocks::block(&from.kind).and_then(|block| block.text.as_deref());
            if !words.is_empty() || words_of_block == Some(prop) {
                props.insert(prop.clone(), Value::String(words.to_owned()));
            }
        }
        let mut binding = from.binding.clone();
        if let Some(binding) = &mut binding {
            let empty = binding.list.as_mut().and_then(|list| list.empty.as_mut());
            for own in [Some(&mut binding.collection), empty].into_iter().flatten() {
                if let Some(name) = named(own) {
                    *own = self.words(name, entry)?.to_owned();
                }
            }
        }
        let mut children = Vec::new();
        match &from.each {
            None => {
                for child in &from.children {
                    children.push(self.build(child, entry)?);
                }
            }
            Some(name) => {
                let Some(Said::Entries(entries)) = self.said(name) else {
                    return Err(SectionError::Text(name.clone()));
                };
                let example = match self.section.texts.get(name).map(|text| &text.default) {
                    Some(Said::Entries(known)) => known.first(),
                    _ => None,
                };
                for entry in entries {
                    for child in &from.children {
                        children.push(self.build(child, Some((entry, example)))?);
                    }
                }
            }
        }
        Ok(Node {
            id,
            kind: from.kind.clone(),
            props,
            style: from.style.clone(),
            content: None,
            binding,
            children,
        })
    }
}

/// An edit as a client sends it, with every ready-made section built.
#[derive(Debug, Clone, Default)]
pub struct Drafted {
    pub patch: Patch,
    /// The sections that the server built for this edit. Whoever asks whether
    /// an edit changes the design can take these as given: none of it came from
    /// the client but words, links and pictures.
    pub known: Vec<Node>,
}

#[derive(Deserialize)]
struct InsertSection {
    parent: String,
    index: u32,
    section: String,
    /// Ids for its blocks, from top to bottom. New ones are made without them.
    #[serde(default)]
    ids: Vec<String>,
    #[serde(default)]
    texts: Texts,
}

impl Drafted {
    /// Read the edits of a client. All are those of [`Op`], and `insert_section`.
    pub fn read(ops: Vec<Value>) -> Result<Self, String> {
        // Building can make much of little.
        if ops.len() > MAX_OPS {
            return Err("too many ops".into());
        }
        let mut out = Self::default();
        for op in ops {
            if op.get("op").and_then(Value::as_str) != Some("insert_section") {
                let op = serde_json::from_value(op).map_err(|err| err.to_string())?;
                out.patch.push(op);
                continue;
            }
            let ask: InsertSection = serde_json::from_value(op).map_err(|err| err.to_string())?;
            let section = section(&ask.section).ok_or(SectionError::Unknown(ask.section));
            let node = section
                .and_then(|section| section.build(&ask.texts, ask.ids.into_iter()))
                .map_err(|err| err.to_string())?;
            out.known.push(node.clone());
            out.patch.push(Op::Insert {
                parent: ask.parent,
                index: ask.index,
                node,
            });
        }
        Ok(out)
    }
}

impl<'de> Deserialize<'de> for Drafted {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        Self::read(Vec::deserialize(from)?).map_err(D::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blocks;
    use crate::changes::apply_to_page;
    use crate::design::Design;
    use serde_json::{json, Map};

    fn stored(node: Node) -> Result<(), String> {
        let page = json!({ "id": "page", "kind": "page" });
        let page = serde_json::from_value(page).unwrap();
        let insert = Op::Insert {
            parent: "page".into(),
            index: 0,
            node,
        };
        let done = apply_to_page(&page, &Map::new(), &[insert]);
        done.map(|_| ()).map_err(|err| err.to_string())
    }

    /// Every one can be put on a page of any site, in the look of that site.
    #[test]
    fn every_section_can_be_stored_and_names_what_the_theme_has() {
        let sections: BTreeMap<String, Section> = serde_json::from_str(SOURCE).unwrap();
        assert_eq!(sections.len(), 48);
        for (id, section) in &sections {
            assert!(
                ![&section.name, &section.about, &section.group]
                    .iter()
                    .any(|words| words.is_empty()),
                "{id}"
            );
            let node = section.build(&Texts::new(), std::iter::empty()).unwrap();
            stored(node.clone()).unwrap_or_else(|err| panic!("{id}: {err}"));
            assert_eq!(node.kind, "section", "{id}");
            look_known(id, &node);
            for part in &node.children {
                if let Some(list) = part.binding.as_ref().and_then(|b| b.list.as_ref()) {
                    assert!(list.empty.is_some(), "{id}: an empty list says nothing");
                }
                // The box of a map is black without it until the map is there.
                let map = part.kind == "embed";
                assert!(!map || part.style.contains_key("background-color"), "{id}");
            }
            let mut used = Vec::new();
            names(&section.tree, &mut used);
            for name in section.texts.keys() {
                assert!(used.contains(name), "{id}: nothing shows {name}");
            }
            let mut words = Vec::new();
            for text in section.texts.values() {
                match &text.default {
                    Said::Words(text) => words.push(text),
                    Said::Entries(entries) => words.extend(entries.iter().flat_map(|e| e.values())),
                }
            }
            for sample in &section.samples {
                assert!(words.contains(&&sample.text), "{id}: {}", sample.text);
            }
        }
    }

    /// Whoever starts in Portuguese or Spanish gets no English sentence, and no
    /// translation is left of a text that is gone.
    #[test]
    fn every_section_speaks_every_language() {
        let mut texts: HashSet<&str> = HashSet::new();
        for (name, text) in all().values().flat_map(|section| &section.texts) {
            match &text.default {
                // The slug of a list, which `Has` in the server finds.
                Said::Words(_) if name == "posts" => {}
                Said::Words(words) => drop(texts.insert(words)),
                Said::Entries(entries) => {
                    let said = entries.iter().flatten().filter(|(key, _)| *key != "icon");
                    texts.extend(said.map(|(_, words)| words.as_str()));
                }
            }
        }
        texts.remove("");
        let marks = |text: &str| text.matches('<').count();
        for (lang, words) in SPOKEN.into_iter().zip(WORDS.iter()) {
            for text in &texts {
                let own = words.get(*text);
                let own = own.unwrap_or_else(|| panic!("{lang}: nobody translated {text:?}"));
                assert_eq!(marks(own), marks(text), "{lang}: {text}");
            }
            for english in words.keys() {
                assert!(
                    texts.contains(&**english),
                    "{lang}: no section says {english:?}"
                );
            }
        }
        for (id, section) in all() {
            assert_eq!(section.texts_in(None), Texts::new(), "{id}");
            for lang in SPOKEN {
                let node = section.build(&section.texts_in(Some(lang)), std::iter::empty());
                stored(node.unwrap()).unwrap_or_else(|err| panic!("{id} in {lang}: {err}"));
            }
        }
        // Nothing of a section is said outside its texts.
        fn silent(id: &str, from: &Blueprint) {
            for key in ["text", "label", "alt", "placeholder"] {
                let said = from.props.get(key).and_then(Value::as_str);
                assert!(said.is_none_or(str::is_empty), "{id}: {said:?}");
            }
            let list = from.binding.as_ref().and_then(|b| b.list.as_ref());
            let empty = list.and_then(|list| list.empty.as_deref());
            assert!(empty.is_none_or(|text| named(text).is_some()), "{id}");
            from.children.iter().for_each(|child| silent(id, child));
        }
        all().iter().for_each(|(id, own)| silent(id, &own.tree));
    }

    fn names(from: &Blueprint, out: &mut Vec<String>) {
        out.extend(from.says.values().cloned());
        out.extend(from.each.clone());
        if let Some(binding) = &from.binding {
            let empty = binding.list.as_ref().and_then(|list| list.empty.as_deref());
            let used = [Some(&*binding.collection), empty].into_iter().flatten();
            out.extend(used.filter_map(named).map(str::to_owned));
        }
        for child in &from.children {
            names(child, out);
        }
    }

    fn look_known(id: &str, node: &Node) {
        let design = Design::default();
        if let Some(Value::String(look)) = node.props.get("look") {
            let looks = blocks::block(&node.kind).unwrap().looks.unwrap();
            assert!(design.look(looks, look).is_some(), "{id}: {look}");
        }
        for value in node.style.values() {
            for name in crate::design::variables(value.as_str().unwrap()) {
                assert!(design.unknown_name(name).is_none(), "{id}: {name}");
            }
        }
        for child in &node.children {
            look_known(id, child);
        }
    }

    fn list() -> Section {
        let cases: Value = serde_json::from_str(include_str!("sections.cases.json")).unwrap();
        serde_json::from_value(cases["section"].clone()).unwrap()
    }

    /// The editor reads the same file.
    #[test]
    fn a_section_is_built_as_in_the_editor() {
        let cases: Value = serde_json::from_str(include_str!("sections.cases.json")).unwrap();
        let section = list();
        for case in cases["cases"].as_array().unwrap() {
            let texts: Texts = serde_json::from_value(case["texts"].clone()).unwrap();
            let ids = (1..).map(|n| format!("n{n}"));
            let node = section.build(&texts, ids).unwrap();
            let node = serde_json::to_value(node).unwrap();
            assert_eq!(bare(node), bare(case["tree"].clone()));
        }
    }

    fn bare(mut node: Value) -> Value {
        let map = node.as_object_mut().unwrap();
        for key in ["props", "style"] {
            if map.get(key).is_none_or(|v| v == &json!({})) {
                map.remove(key);
            }
        }
        let children = map.remove("children").unwrap_or(json!([]));
        let children = children.as_array().unwrap().iter().cloned().map(bare);
        map.insert("children".into(), children.collect());
        node
    }

    #[test]
    fn an_edit_names_a_section_and_its_texts() {
        let ask = json!([
            { "op": "insert_section", "parent": "page", "index": 0, "section": "opening",
              "ids": ["a", "b"], "texts": { "title": "Bread, every morning" } },
            { "op": "set", "id": "b", "prop": "level", "value": 2 },
        ]);
        let drafted: Drafted = serde_json::from_value(ask).unwrap();
        assert_eq!(drafted.patch.len(), 2);
        let Op::Insert { node, .. } = &drafted.patch[0] else {
            panic!("no insert");
        };
        assert_eq!(drafted.known, std::slice::from_ref(node));
        assert_eq!([&*node.id, &*node.children[0].id], ["a", "b"]);
        assert_eq!(node.children[0].props["text"], "Bread, every morning");
        assert_eq!(node.children[2].props["href"], "/contact");
        assert_eq!(node.children[2].id.len(), 26);

        for wrong in [
            json!({ "section": "nothing" }),
            json!({ "section": "opening", "texts": { "style": "color:red" } }),
            json!({ "section": "opening", "texts": { "title": [{ "a": "b" }] } }),
        ] {
            let mut op = json!({ "op": "insert_section", "parent": "page", "index": 0 });
            op.as_object_mut()
                .unwrap()
                .extend(wrong.as_object().unwrap().clone());
            assert!(
                serde_json::from_value::<Drafted>(json!([op])).is_err(),
                "{op}"
            );
        }
        // Words are checked like those of any other edit.
        let texts = BTreeMap::from([("link".into(), Said::Words("javascript:alert(1)".into()))]);
        let node = section("opening")
            .unwrap()
            .build(&texts, std::iter::empty());
        assert!(stored(node.unwrap()).is_err());
    }

    #[test]
    fn a_list_in_a_section_has_an_end() {
        let entry = BTreeMap::from([("question".to_owned(), "Why?".to_owned())]);
        let many = Said::Entries(vec![entry; MAX_ENTRIES + 1]);
        let texts = BTreeMap::from([("questions".into(), many)]);
        let built = list().build(&texts, std::iter::empty());
        assert_eq!(built, Err(SectionError::Text("questions".into())));
    }
}
