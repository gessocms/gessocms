//! Shared parts: a section that is stored once and stands on several pages.
//!
//! A page holds a block of the kind [`KIND`] with the id of the part and what
//! this page says differently. Whoever draws the page puts the blocks of the
//! part in its place, so a published page has no trace of it.
//!
//! What a part leaves to its pages stands on its blocks, in [`SHARED`]: the name
//! of a field, whether it may be changed or left out, and how the block differs
//! in each other look of the part. The looks themselves are named at the top of
//! the part, in [`VARIANTS`].

use crate::blocks::{is_classes, is_name};
use crate::changes::{
    extras_from_seo, looks_like_href, looks_like_img, merge_extras_into_tree, MAX_NODES,
};
use crate::content::Node;
use crate::css::{normalize_style_key, sanitize_style};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

pub const KIND: &str = "part";
/// The property of a block in a part with what holds for its pages.
pub const SHARED: &str = "shared";
/// The property of the page around a part with its other looks.
pub const VARIANTS: &str = "variants";
/// How many parts can stand in each other, the outermost counted.
pub const MAX_NESTED: usize = 5;
/// Looks of one part beside the usual one.
pub const MAX_VARIANTS: usize = 8;
/// Most blocks that are put in place on one page. No page with more than
/// [`MAX_NODES`] goes online: what comes later there is not drawn.
const MAX_ADDED: usize = 2 * MAX_NODES;
/// Most bytes that parts add to one page, as JSON. A part inside a part inside a
/// part grows without anybody seeing it, and every copy is held in memory.
const MAX_BYTES: usize = 4 * 1024 * 1024;
/// Blocks of a part that one page says something else for.
const MAX_OWN: usize = 200;
/// Longest name of a look or a field.
const MAX_TITLE: usize = 40;

/// The parts a page needs, by id: their trees with every property in place.
pub type Parts = BTreeMap<String, Value>;

/// Ids of the parts that blocks of this page stand for.
#[must_use]
pub fn used(tree: &Node, seo: &Map<String, Value>) -> BTreeSet<String> {
    fn walk(node: &Node, extras: &crate::changes::NodeExtras, out: &mut BTreeSet<String>) {
        if node.kind == KIND {
            let id = extras.get(&node.id).and_then(|props| props.get("part"));
            out.extend(id.and_then(Value::as_str).map(str::to_owned));
        }
        for child in &node.children {
            walk(child, extras, out);
        }
    }
    let mut out = BTreeSet::new();
    walk(tree, &extras_from_seo(seo), &mut out);
    out
}

/// [`used`] for a tree that has its properties in place.
pub fn used_in(tree: &Value, out: &mut BTreeSet<String>) {
    if tree["kind"] == KIND {
        out.extend(tree["props"]["part"].as_str().map(str::to_owned));
    }
    for child in tree["children"].as_array().into_iter().flatten() {
        used_in(child, out);
    }
}

/// Whether this stored page may hold a part. Cheap, and true too often rather
/// than too rarely: most pages have none.
#[must_use]
pub fn mentions(tree_json: &str) -> bool {
    tree_json.contains("\"part\"")
}

/// What one page may say differently: words, links and pictures of the blocks of
/// the part, by the id they have in it, and which of them it leaves out. A block
/// of a part inside the part has the ids of both, with a dot between them.
#[must_use]
pub fn is_own(value: &Value) -> bool {
    let Some(blocks) = value.as_object() else {
        return false;
    };
    blocks.len() <= MAX_OWN
        && blocks.iter().all(|(id, own)| {
            let own = own.as_object();
            is_place(id)
                && own.is_some_and(|own| {
                    own.iter().all(|(key, value)| {
                        let text = value.as_str();
                        match key.as_str() {
                            "text" | "alt" => text.is_some(),
                            "href" => text.is_some_and(looks_like_href),
                            "src" => text.is_some_and(looks_like_img),
                            "hidden" => value == &Value::Bool(true),
                            _ => false,
                        }
                    })
                })
        })
}

/// The name of a block in a part, also of one in a part inside it.
pub(crate) fn is_place(name: &str) -> bool {
    name.split('.').count() <= MAX_NESTED
        && (name.split('.')).all(|id| crate::content::validate_id(id).is_ok())
}

fn is_title(value: &Value) -> bool {
    let title = value.as_str().unwrap_or_default();
    (1..=MAX_TITLE).contains(&title.chars().count())
        && title.trim() == title
        && !title.chars().any(char::is_control)
}

/// The other looks of a part: `[{"id": "dark", "name": "Dark"}]`.
#[must_use]
pub fn is_variants(value: &Value) -> bool {
    let mut seen = BTreeSet::new();
    value.as_array().is_some_and(|all| {
        all.len() <= MAX_VARIANTS
            && all.iter().all(|one| {
                let id = one["id"].as_str().unwrap_or_default();
                one.as_object().is_some_and(|one| one.len() == 2)
                    && is_name(id)
                    && seen.insert(id)
                    && is_title(&one["name"])
            })
    })
}

/// What a block of a part has to say about its pages. `null` in a look takes
/// away what the block has in the usual one.
#[must_use]
pub fn is_shared(value: &Value) -> bool {
    let yes = |value: &Value| value == &Value::Bool(true);
    let look = |look: &Value| {
        look.as_object().is_some_and(|look| {
            look.iter().all(|(key, value)| match key.as_str() {
                "style" => value.as_object().is_some_and(|style| {
                    style.iter().all(|(key, value)| {
                        normalize_style_key(key).is_some_and(|known| known == *key)
                            && (value.is_null()
                                || (value.as_str())
                                    .is_some_and(|value| sanitize_style(key, value).is_some()))
                    })
                }),
                "look" | "variant" => value.is_null() || value.as_str().is_some_and(is_name),
                "classes" => value.is_null() || value.as_str().is_some_and(is_classes),
                "hidden" => yes(value),
                _ => false,
            })
        })
    };
    value.as_object().is_some_and(|shared| {
        shared.iter().all(|(key, value)| match key.as_str() {
            "name" => is_title(value),
            "fixed" | "hideable" => yes(value),
            "looks" => value.as_object().is_some_and(|looks| {
                looks.len() <= MAX_VARIANTS && looks.iter().all(|(id, v)| is_name(id) && look(v))
            }),
            _ => false,
        })
    })
}

/// The other looks of a part, by id and name. `tree` has its properties in place.
#[must_use]
pub fn variants(tree: &Value) -> Vec<(String, String)> {
    let all = tree["props"][VARIANTS].as_array().into_iter().flatten();
    all.filter_map(|one| Some((one["id"].as_str()?.into(), one["name"].as_str()?.into())))
        .collect()
}

/// Which parts stand in which, by id.
pub type Nesting = BTreeMap<String, BTreeSet<String>>;

/// Why a part cannot stand where somebody wants to put it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// The part would stand in itself. The id is that of the one it holds that
    /// leads back to it.
    Circle(String),
    /// More than [`MAX_NESTED`] in each other.
    TooDeep,
}

/// Whether `part` can hold what `nesting` says it holds.
pub fn check_nesting(nesting: &Nesting, part: &str) -> Result<(), Refused> {
    /// Parts below `part`, itself counted. `None` when `from` is among them.
    fn height(
        all: &Nesting,
        part: &str,
        from: &str,
        known: &mut BTreeMap<String, usize>,
    ) -> Option<usize> {
        if let Some(known) = known.get(part) {
            return Some(*known);
        }
        // A circle that does not touch `from` is not its fault, and ends here.
        known.insert(part.to_owned(), 1);
        let mut most = 0;
        for inner in all.get(part).into_iter().flatten() {
            if inner == from {
                return None;
            }
            most = most.max(height(all, inner, from, known)?);
        }
        known.insert(part.to_owned(), most + 1);
        Some(most + 1)
    }
    let mut below = 0;
    for inner in nesting.get(part).into_iter().flatten() {
        let circle = || Refused::Circle(inner.clone());
        if inner == part {
            return Err(circle());
        }
        below = below.max(height(nesting, inner, part, &mut BTreeMap::new()).ok_or_else(circle)?);
    }
    // The other way round, from what holds it.
    let mut around = Nesting::new();
    for (outer, inside) in nesting {
        for inner in inside {
            around
                .entry(inner.clone())
                .or_default()
                .insert(outer.clone());
        }
    }
    let above = height(&around, part, "", &mut BTreeMap::new()).unwrap_or(1);
    (above + below <= MAX_NESTED)
        .then_some(())
        .ok_or(Refused::TooDeep)
}

/// The blocks a part puts on a page: what stands in it, without the page that
/// the editor keeps around it.
#[must_use]
pub fn blocks_of(tree: Value) -> Vec<Value> {
    let bare = |tree: &Value| {
        matches!(tree["kind"].as_str(), Some("page" | "root"))
            && tree["style"].as_object().is_none_or(Map::is_empty)
    };
    match tree {
        Value::Object(mut root) if bare(&Value::Object(root.clone())) => {
            match root.remove("children") {
                Some(Value::Array(children)) => children,
                _ => Vec::new(),
            }
        }
        tree => vec![tree],
    }
}

/// The tree of a page with its parts in place, and every property on its node.
/// What does not fit is left out, see [`too_large`].
#[must_use]
pub fn expand(tree: &Value, seo: &Map<String, Value>, parts: &Parts) -> Value {
    put_in_place(tree, seo, parts).0
}

/// Whether this page grows larger than a page can be once its parts are in
/// place: then part of it would be missing online. Names the part that adds
/// most, and how often it stands there.
#[must_use]
pub fn too_large(tree: &Value, seo: &Map<String, Value>, parts: &Parts) -> Option<(String, usize)> {
    let (tree, draw) = put_in_place(tree, seo, parts);
    if !draw.cut && count(&tree) <= MAX_NODES {
        return None;
    }
    let most = draw
        .bytes
        .into_iter()
        .max_by_key(|(_, (size, times))| size * times);
    most.map(|(part, (_, times))| (part.to_owned(), times))
}

/// Blocks and bytes that one copy of a part puts on a page, with everything in it.
#[must_use]
pub fn size_of(id: &str, parts: &Parts) -> (usize, usize) {
    let page = serde_json::json!({ "id": "p", "kind": KIND, "props": { "part": id } });
    let (tree, draw) = put_in_place(&page, &Map::new(), parts);
    (count(&tree), MAX_BYTES - draw.room)
}

fn put_in_place<'a>(tree: &Value, seo: &Map<String, Value>, parts: &'a Parts) -> (Value, Draw<'a>) {
    let tree = merge_extras_into_tree(tree, seo);
    let page = tree["id"].clone();
    let mut draw = Draw::new(parts, false);
    let mut blocks = draw.place(tree, 0, false);
    let tree = match blocks.len() {
        1 => blocks.remove(0),
        _ => serde_json::json!({ "id": page, "kind": "page", "children": blocks }),
    };
    (tree, draw)
}

fn count(tree: &Value) -> usize {
    let children = tree["children"].as_array().into_iter().flatten();
    1 + children.map(count).sum::<usize>()
}

/// Bytes of a tree as JSON.
fn weight(tree: &Value) -> usize {
    struct Bytes(usize);
    impl std::io::Write for Bytes {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0 += bytes.len();
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut bytes = Bytes(0);
    // Counting cannot fail.
    let _ = serde_json::to_writer(&mut bytes, tree);
    bytes.0
}

/// The blocks of one part as they stand on a page that says nothing of its own,
/// with the ids they have in it, in one of its looks. [`SHARED`] stays, without
/// the looks: the editor asks there what a page may change.
#[must_use]
pub fn drawn(id: &str, variant: Option<&str>, parts: &Parts) -> Vec<Value> {
    let mut draw = Draw::new(parts, true);
    let Some(mut part) = draw.copy(id) else {
        return Vec::new();
    };
    let there = Dress {
        variant,
        own: None,
        place: "",
        fixed: false,
        keep: true,
    }
    .put_on(&mut part);
    let blocks = if there { blocks_of(part) } else { Vec::new() };
    let blocks = blocks.into_iter();
    blocks
        .flat_map(|block| draw.place(block, 1, false))
        .collect()
}

struct Draw<'a> {
    parts: &'a Parts,
    /// Blocks and bytes there is still room for.
    left: usize,
    room: usize,
    /// The size of each part that was needed, and how often it was.
    bytes: BTreeMap<&'a str, (usize, usize)>,
    /// Something did not fit.
    cut: bool,
    keep: bool,
}

impl<'a> Draw<'a> {
    fn new(parts: &'a Parts, keep: bool) -> Self {
        Self {
            parts,
            left: MAX_ADDED,
            room: MAX_BYTES,
            bytes: BTreeMap::new(),
            cut: false,
            keep,
        }
    }

    /// A copy of a part, while there is room for one. Also what does not show
    /// in the end takes its room, because it is copied.
    fn copy(&mut self, id: &str) -> Option<Value> {
        let (id, part) = self.parts.get_key_value(id)?;
        let (size, times) = (self.bytes.entry(id)).or_insert_with(|| (weight(part), 0));
        *times += 1;
        match self.room.checked_sub(*size) {
            Some(room) => {
                self.room = room;
                Some(part.clone())
            }
            None => {
                self.cut = true;
                None
            }
        }
    }

    fn place(&mut self, mut node: Value, nested: usize, fixed: bool) -> Vec<Value> {
        if nested > 0 {
            if self.left == 0 {
                self.cut = true;
                return Vec::new();
            }
            self.left -= 1;
        }
        if node["kind"] == KIND {
            let props = &node["props"];
            let part = props["part"].as_str().filter(|_| nested < MAX_NESTED);
            let Some(mut part) = part.and_then(|id| self.copy(id)) else {
                return Vec::new();
            };
            let fixed = fixed || props[SHARED]["fixed"] == true;
            let there = Dress {
                variant: props["variant"].as_str(),
                own: props["own"].as_object(),
                place: node["id"].as_str().unwrap_or_default(),
                fixed,
                keep: self.keep,
            }
            .put_on(&mut part);
            if !there {
                return Vec::new();
            }
            let blocks = blocks_of(part).into_iter();
            return blocks
                .flat_map(|block| self.place(block, nested + 1, fixed))
                .collect();
        }
        if let Some(Value::Array(children)) = node.get_mut("children") {
            let all = std::mem::take(children).into_iter();
            *children = all
                .flat_map(|child| self.place(child, nested, fixed))
                .collect();
        }
        vec![node]
    }
}

/// How a part stands in one place.
struct Dress<'a> {
    variant: Option<&'a str>,
    /// What is said there instead.
    own: Option<&'a Map<String, Value>>,
    /// The same part can stand on a page twice, so its blocks get ids of this
    /// place.
    place: &'a str,
    /// Nothing in it may be changed from outside.
    fixed: bool,
    /// Leave on the blocks what the editor asks for.
    keep: bool,
}

impl Dress<'_> {
    /// Change a copy of the part. False when the block is left out here.
    fn put_on(&self, node: &mut Value) -> bool {
        let Some(block) = node.as_object_mut() else {
            return true;
        };
        let id = block.get("id").and_then(Value::as_str).unwrap_or_default();
        let id = id.to_owned();
        let shared = match block.get_mut("props").and_then(Value::as_object_mut) {
            Some(props) => {
                props.remove(VARIANTS);
                props.remove(SHARED)
            }
            None => None,
        };
        let mut shared = shared.unwrap_or(Value::Null);
        let look = self.variant.map(|id| shared["looks"][id].take());
        if !look.is_none_or(|look| wear(block, &look)) {
            return false;
        }
        let said = (self.own)
            .and_then(|own| own.get(&id))
            .and_then(Value::as_object);
        if shared["hideable"] == true && said.is_some_and(|said| said.contains_key("hidden")) {
            return false;
        }
        let is_part = block.get("kind").is_some_and(|kind| kind == KIND);
        let fixed = shared["fixed"] == true;
        if let Some(said) = said.filter(|_| !fixed && !is_part) {
            say(block, said);
        }
        if let Some(own) = self.own.filter(|_| is_part && !fixed) {
            hand_down(block, &id, own);
        }
        if !self.place.is_empty() {
            block.insert("id".into(), Value::String(format!("{}.{id}", self.place)));
        }
        // Whoever draws the part inside asks its place.
        if self.keep || (is_part && fixed) {
            let mut kept = Map::new();
            for key in ["name", "hideable"] {
                if let Some(value) = shared.get(key).filter(|value| !value.is_null()) {
                    kept.insert(key.into(), value.clone());
                }
            }
            if self.fixed || fixed {
                kept.insert("fixed".into(), Value::Bool(true));
            }
            if !kept.is_empty() {
                props_of(block).insert(SHARED.into(), Value::Object(kept));
            }
        }
        if let Some(Value::Array(children)) = block.get_mut("children") {
            children.retain_mut(|child| self.put_on(child));
        }
        true
    }
}

fn props_of(block: &mut Map<String, Value>) -> &mut Map<String, Value> {
    let props = block.entry("props").or_insert(Value::Null);
    if !props.is_object() {
        *props = Value::Object(Map::new());
    }
    props.as_object_mut().expect("an object was put there")
}

/// Give a block what it has in one look of its part. False when it is not there.
fn wear(block: &mut Map<String, Value>, look: &Value) -> bool {
    if look["hidden"] == true {
        return false;
    }
    if let Some(changes) = look["style"].as_object() {
        let style = block
            .entry("style")
            .or_insert_with(|| Value::Object(Map::new()));
        if let Some(style) = style.as_object_mut() {
            // Imported blocks can spell a style in another way.
            style.retain(|key, _| {
                let key = normalize_style_key(key);
                !key.is_some_and(|key| changes.contains_key(&key))
            });
            let new = changes.iter().filter(|(_, value)| !value.is_null());
            style.extend(new.map(|(key, value)| (key.clone(), value.clone())));
        }
    }
    for key in ["look", "variant", "classes"] {
        match look.get(key) {
            None => {}
            Some(Value::Null) => {
                props_of(block).remove(key);
            }
            Some(value) => {
                props_of(block).insert(key.into(), value.clone());
            }
        }
    }
    true
}

fn say(block: &mut Map<String, Value>, said: &Map<String, Value>) {
    let kind = block.get("kind").and_then(Value::as_str);
    let words = crate::blocks::text_prop(kind.unwrap_or_default());
    let props = props_of(block);
    for (key, value) in said.iter().filter(|(key, _)| *key != "hidden") {
        if key == "text" {
            props.remove("text");
            props.insert(words.to_owned(), value.clone());
        } else {
            props.insert(key.clone(), value.clone());
        }
    }
    if let Some(text) = said.get("text") {
        block.insert("text".into(), text.clone());
    }
}

/// Pass on to a part inside the part what is said about its blocks: the outer
/// place has the last word.
fn hand_down(block: &mut Map<String, Value>, id: &str, own: &Map<String, Value>) {
    let mut inner = Vec::new();
    for (key, said) in own {
        let rest = key.strip_prefix(id).and_then(|rest| rest.strip_prefix('.'));
        if let Some((rest, said)) = rest.zip(said.as_object()) {
            inner.push((rest, said));
        }
    }
    if inner.is_empty() {
        return;
    }
    let props = props_of(block);
    let own = props
        .entry("own")
        .or_insert_with(|| Value::Object(Map::new()));
    let Some(own) = own.as_object_mut() else {
        return;
    };
    for (id, said) in inner {
        let there = own.entry(id).or_insert_with(|| Value::Object(Map::new()));
        if let Some(there) = there.as_object_mut() {
            there.extend(said.iter().map(|(key, value)| (key.clone(), value.clone())));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const TITLE: &str = "01HSTVD10AAAAAAAAAAAAAAAT1";

    fn call() -> Value {
        json!({"id": "root", "kind": "page", "children": [
            {"id": "box", "kind": "section", "style": {"padding": "8px"}, "children": [
                {"id": TITLE, "kind": "heading", "text": "Call us", "props": {"level": 2}},
                {"id": "go", "kind": "button", "text": "Call", "props": {"label": "Call", "href": "/call"}},
            ]},
        ]})
    }

    fn page(children: Value) -> Value {
        json!({"id": "p", "kind": "page", "children": children})
    }

    fn part(id: &str, props: Value) -> Value {
        json!({"id": id, "kind": KIND, "props": props, "children": []})
    }

    #[test]
    fn a_part_stands_in_its_place_with_the_words_of_the_page() {
        let parts = Parts::from([("call".into(), call())]);
        let own = json!({TITLE: {"text": "Book a table"}});
        let tree = page(json!([
            {"id": "h", "kind": "heading", "text": "Hi"},
            part("a", json!({"part": "call", "own": own})),
            part("b", json!({"part": "call"})),
            part("c", json!({"part": "gone"})),
        ]));
        let drawn = expand(&tree, &Map::new(), &parts);
        let blocks = drawn["children"].as_array().unwrap();
        assert_eq!(blocks.len(), 3);
        assert_eq!(blocks[1]["kind"], "section");
        assert_eq!(blocks[1]["children"][0]["props"]["text"], "Book a table");
        assert_eq!(blocks[1]["children"][0]["text"], "Book a table");
        assert_eq!(blocks[2]["children"][0]["text"], "Call us");
        assert_ne!(blocks[1]["id"], blocks[2]["id"]);
        // A button keeps its words in another property.
        let own = json!({"go": {"text": "Write", "href": "/write"}});
        let tree = page(json!([part("a", json!({"part": "call", "own": own}))]));
        let drawn = expand(&tree, &Map::new(), &parts);
        let button = &drawn["children"][0]["children"][1]["props"];
        assert_eq!(button, &json!({"label": "Write", "href": "/write"}));
    }

    /// A page around one block is stored as that block, which can be a part.
    #[test]
    fn a_page_can_be_nothing_but_a_part() {
        let parts = Parts::from([
            ("call".into(), call()),
            (
                "two".into(),
                page(json!([{"id": "x", "kind": "text"}, {"id": "y", "kind": "text"}])),
            ),
        ]);
        let draw = |id: &str| expand(&part("a", json!({"part": id})), &Map::new(), &parts);
        assert_eq!(draw("call")["kind"], "section");
        assert_eq!(draw("two")["children"].as_array().unwrap().len(), 2);
        assert_eq!(draw("gone")["children"], json!([]));
    }

    #[test]
    fn stored_parts_in_parts_are_drawn_and_come_to_an_end() {
        let inner = page(json!([part("n", json!({"part": "call"}))]));
        let circle = page(
            json!([{"id": "t", "kind": "text", "text": "x"}, part("n", json!({"part": "me"})), part("m", json!({"part": "me"}))]),
        );
        let parts = Parts::from([
            ("call".into(), call()),
            ("outer".into(), inner),
            ("me".into(), circle),
        ]);
        let tree = page(json!([part("a", json!({"part": "outer"}))]));
        assert_eq!(
            expand(&tree, &Map::new(), &parts)["children"][0]["kind"],
            "section"
        );
        let tree = page(json!([part("a", json!({"part": "me"}))]));
        let drawn = expand(&tree, &Map::new(), &parts);
        assert_eq!(drawn["children"].as_array().unwrap().len(), 31);
    }

    /// A small part can stand on a page many times, and hold others that do.
    #[test]
    fn parts_never_grow_beyond_a_page() {
        let many = |part_id: &str, n: usize| {
            let copies = (0..n).map(|i| part(&format!("{part_id}{i}"), json!({"part": part_id})));
            page(copies.collect())
        };
        let long = page(json!([{"id": "t", "kind": "text", "text": "x".repeat(32_000)}]));
        let row = page(
            (0..25)
                .map(|i| json!({"id": format!("w{i}"), "kind": "text"}))
                .collect(),
        );
        let parts = Parts::from([
            ("long".into(), long),
            ("b".into(), many("long", 1500)),
            ("row".into(), row),
        ]);
        let none = Map::new();
        let grown = expand(&many("b", 6), &none, &parts);
        assert!(weight(&grown) < 6 * 1024 * 1024, "{}", weight(&grown));
        assert_eq!(
            too_large(&many("b", 6), &none, &parts),
            Some(("long".into(), 1500))
        );
        assert_eq!(too_large(&many("long", 100), &none, &parts), None);
        // 163 rows and the page around them, one more is one too many.
        assert_eq!(too_large(&many("row", 163), &none, &parts), None);
        let (id, times) = too_large(&many("row", 300), &none, &parts).unwrap();
        assert_eq!((id.as_str(), times), ("row", 300));
        assert!(
            serde_json::to_string(&drawn("b", None, &parts))
                .unwrap()
                .len()
                < 6 * 1024 * 1024
        );
    }

    /// A part with another look, named fields, one that is the same everywhere
    /// and one that a page can leave out.
    fn styled() -> Value {
        json!({"id": "root", "kind": "page", "props": {"variants": [{"id": "dark", "name": "Dark"}]}, "children": [
            {"id": "box", "kind": "section", "style": {"padding": "8px", "fontSize": "20px"},
             "props": {"shared": {"looks": {"dark": {"classes": "card", "style": {"color": "#ffffff", "font-size": "24px", "padding": null}}}}},
             "children": [
                {"id": TITLE, "kind": "heading", "text": "Call us", "props": {"look": "title",
                    "shared": {"name": "Question", "looks": {"dark": {"look": null}}}}},
                {"id": "law", "kind": "text", "text": "Terms", "props": {"shared": {"fixed": true}}},
                {"id": "pic", "kind": "image", "props": {"shared": {"hideable": true, "looks": {"dark": {"hidden": true}}}}},
            ]},
        ]})
    }

    #[test]
    fn a_part_has_looks_and_settings_that_visitors_never_see() {
        let parts = Parts::from([("call".into(), styled())]);
        let on = |props: Value| {
            let tree = page(json!([part("a", props), {"id": "t", "kind": "text"}]));
            expand(&tree, &Map::new(), &parts)
        };
        let plain = on(json!({"part": "call"}));
        assert!(!plain.to_string().contains("shared") && !plain.to_string().contains("variants"));
        assert_eq!(
            plain["children"][0]["children"].as_array().unwrap().len(),
            3
        );
        let dark = &on(json!({"part": "call", "variant": "dark"}))["children"][0];
        assert_eq!(
            dark["style"],
            json!({"color": "#ffffff", "font-size": "24px"})
        );
        assert_eq!(dark["props"], json!({"classes": "card"}));
        assert_eq!(dark["children"][0]["props"], json!({}));
        assert_eq!(dark["children"].as_array().unwrap().len(), 2);
        // A look that is gone is the usual one.
        assert_eq!(on(json!({"part": "call", "variant": "gone"})), plain);
        // What is fixed stays, and only what may go goes.
        let own =
            json!({"law": {"text": "None"}, "pic": {"hidden": true}, TITLE: {"hidden": true}});
        let said = &on(json!({"part": "call", "own": own}))["children"][0]["children"];
        assert_eq!(said.as_array().unwrap().len(), 2);
        assert_eq!(said[1]["text"], "Terms");
        // The editor learns what a page may do.
        let shown = drawn("call", Some("dark"), &parts);
        assert_eq!(
            shown[0]["children"][0]["props"]["shared"],
            json!({"name": "Question"})
        );
        assert_eq!(
            shown[0]["children"][1]["props"]["shared"],
            json!({"fixed": true})
        );
        assert_eq!(variants(&parts["call"]), [("dark".into(), "Dark".into())]);
    }

    /// The page speaks last, unless the outer part keeps the inner one as it is.
    #[test]
    fn a_page_says_something_in_a_part_inside_a_part() {
        const IN: &str = "01HSTVD10AAAAAAAAAAAAAAAT2";
        let outer = |fixed: Value| {
            let own = json!({TITLE: {"text": "From outside", "href": "/outer"}});
            page(json!([part(
                IN,
                json!({"part": "call", "own": own, "shared": fixed})
            )]))
        };
        let draw = |fixed: Value| {
            let parts = Parts::from([("call".into(), styled()), ("outer".into(), outer(fixed))]);
            let own = json!({format!("{IN}.{TITLE}"): {"text": "From the page"}});
            assert!(is_own(&own));
            let tree = page(
                json!([part("a", json!({"part": "outer", "own": own})), {"id": "t", "kind": "text"}]),
            );
            let title = expand(&tree, &Map::new(), &parts)["children"][0]["children"][0].clone();
            (title, drawn("outer", None, &parts))
        };
        let (title, shown) = draw(json!({}));
        assert_eq!(
            (&title["text"], &title["props"]["href"]),
            (&json!("From the page"), &json!("/outer"))
        );
        assert_eq!(title["id"], format!("a.{IN}.{TITLE}"));
        assert_eq!(shown[0]["children"][0]["id"], format!("{IN}.{TITLE}"));
        let (title, shown) = draw(json!({"fixed": true}));
        assert_eq!(title["text"], "From outside");
        assert_eq!(shown[0]["children"][0]["props"]["shared"]["fixed"], true);
    }

    #[test]
    fn parts_stand_in_each_other_five_deep_and_never_in_themselves() {
        let nest = |all: &[(&str, &[&str])]| -> Nesting {
            let set = |inside: &[&str]| inside.iter().map(|id| (*id).to_owned()).collect();
            all.iter()
                .map(|(id, inside)| ((*id).to_owned(), set(inside)))
                .collect()
        };
        let line: &[(&str, &[&str])] =
            &[("a", &["b"]), ("b", &["c"]), ("c", &["d"]), ("d", &["e"])];
        for id in ["a", "c", "d", "e"] {
            assert_eq!(check_nesting(&nest(line), id), Ok(()), "{id}");
        }
        let six = [line, &[("e", &["f"] as &[&str])]].concat();
        for id in ["a", "e", "c"] {
            assert_eq!(
                check_nesting(&nest(&six), id),
                Err(Refused::TooDeep),
                "{id}"
            );
        }
        let round = [line, &[("e", &["x", "b"] as &[&str])]].concat();
        assert_eq!(
            check_nesting(&nest(&round), "e"),
            Err(Refused::Circle("b".into()))
        );
        assert_eq!(
            check_nesting(&nest(&[("a", &["a"])]), "a"),
            Err(Refused::Circle("a".into()))
        );
        // Twice side by side is no circle.
        assert_eq!(
            check_nesting(
                &nest(&[("a", &["b", "c"]), ("b", &["d"]), ("c", &["d"])]),
                "a"
            ),
            Ok(())
        );
    }

    #[test]
    fn names_and_looks_of_a_part_are_checked() {
        let many = |n: usize| {
            (0..n)
                .map(|i| json!({"id": format!("l{i}"), "name": "Look"}))
                .collect::<Value>()
        };
        assert!(is_variants(&json!([])) && is_variants(&many(MAX_VARIANTS)));
        for bad in [
            many(MAX_VARIANTS + 1),
            json!([{"id": "a", "name": "A"}, {"id": "a", "name": "B"}]),
            json!([{"id": "A b", "name": "A"}]),
            json!([{"id": "a", "name": " "}]),
            json!([{"id": "a", "name": "A", "more": 1}]),
            json!({}),
        ] {
            assert!(!is_variants(&bad), "{bad}");
        }
        assert!(is_shared(
            &json!({"name": "Title", "fixed": true, "hideable": true,
            "looks": {"dark": {"style": {"mobile:color": "#fff", "padding": null}, "look": null, "classes": "card wide", "variant": "small", "hidden": true}}})
        ));
        for bad in [
            json!([]),
            json!({"name": ""}),
            json!({"fixed": false}),
            json!({"more": true}),
            json!({"looks": {"dark": {"style": {"color": "red;}"}}}}),
            json!({"looks": {"dark": {"style": {"behavior": "x"}}}}),
            json!({"looks": {"dark": {"text": "x"}}}),
            json!({"looks": {"dark": {"classes": "card  wide"}}}),
            json!({"looks": {"<b>": {}}}),
        ] {
            assert!(!is_shared(&bad), "{bad}");
        }
    }

    #[test]
    fn only_words_links_and_pictures_differ() {
        for good in [
            json!({}),
            json!({TITLE: {"text": "x", "href": "/a", "alt": "", "hidden": true}}),
            json!({format!("{TITLE}.{TITLE}"): {"text": "x"}}),
        ] {
            assert!(is_own(&good), "{good}");
        }
        for bad in [
            json!([]),
            json!({"not an id": {"text": "x"}}),
            json!({format!("{TITLE}."): {"text": "x"}}),
            json!({[TITLE; 6].join("."): {"text": "x"}}),
            json!({TITLE: {"hidden": false}}),
            json!({TITLE: {"style": {"color": "red"}}}),
            json!({TITLE: {"href": "javascript:alert(1)"}}),
            json!({TITLE: "x"}),
        ] {
            assert!(!is_own(&bad), "{bad}");
        }
    }
}
