//! Shared parts: a section that is stored once and stands on several pages.
//!
//! A page holds a block of the kind [`KIND`] with the id of the part and what
//! this page says differently. Whoever draws the page puts the blocks of the
//! part in its place, so a published page has no trace of it.

use crate::changes::{extras_from_seo, looks_like_href, looks_like_img, merge_extras_into_tree};
use crate::content::Node;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

pub const KIND: &str = "part";
/// Parts inside parts are refused in an edit, and drawn where they are stored.
const MAX_NESTED: usize = 5;
/// Most blocks that parts add to one page.
const MAX_ADDED: usize = 8192;
/// Blocks of a part that one page says something else for.
const MAX_OWN: usize = 200;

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
/// the part, by the id they have in it.
#[must_use]
pub fn is_own(value: &Value) -> bool {
    let Some(blocks) = value.as_object() else {
        return false;
    };
    blocks.len() <= MAX_OWN
        && blocks.iter().all(|(id, own)| {
            let own = own.as_object();
            crate::content::validate_id(id).is_ok()
                && own.is_some_and(|own| {
                    own.iter().all(|(key, value)| {
                        let text = value.as_str();
                        match key.as_str() {
                            "text" | "alt" => text.is_some(),
                            "href" => text.is_some_and(looks_like_href),
                            "src" => text.is_some_and(looks_like_img),
                            _ => false,
                        }
                    })
                })
        })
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
#[must_use]
pub fn expand(tree: &Value, seo: &Map<String, Value>, parts: &Parts) -> Value {
    let tree = merge_extras_into_tree(tree, seo);
    let page = tree["id"].clone();
    let mut left = MAX_ADDED;
    let mut blocks = place(tree, parts, 0, &mut left);
    if blocks.len() == 1 {
        return blocks.remove(0);
    }
    serde_json::json!({ "id": page, "kind": "page", "children": blocks })
}

/// The blocks of one part as they stand on a page that says nothing of its own,
/// with the ids they have in it.
#[must_use]
pub fn drawn(id: &str, parts: &Parts) -> Vec<Value> {
    let mut left = MAX_ADDED;
    let blocks = parts.get(id).cloned().map(blocks_of).unwrap_or_default();
    let blocks = blocks.into_iter();
    blocks
        .flat_map(|block| place(block, parts, 1, &mut left))
        .collect()
}

fn place(mut node: Value, parts: &Parts, nested: usize, left: &mut usize) -> Vec<Value> {
    if nested > 0 {
        if *left == 0 {
            return Vec::new();
        }
        *left -= 1;
    }
    if node["kind"] == KIND {
        let part = node["props"]["part"].as_str().and_then(|id| parts.get(id));
        let Some(part) = part.filter(|_| nested < MAX_NESTED) else {
            return Vec::new();
        };
        let mut part = part.clone();
        let own = node["props"]["own"].as_object();
        let place_id = node["id"].as_str().unwrap_or_default();
        say(&mut part, own, place_id);
        let blocks = blocks_of(part).into_iter();
        return blocks
            .flat_map(|block| place(block, parts, nested + 1, left))
            .collect();
    }
    if let Some(Value::Array(children)) = node.get_mut("children") {
        let all = std::mem::take(children).into_iter();
        *children = all
            .flat_map(|child| place(child, parts, nested, left))
            .collect();
    }
    vec![node]
}

/// Put the own words of a page into a copy of a part. The same part can stand on
/// a page twice, so its blocks get ids of this place.
fn say(node: &mut Value, own: Option<&Map<String, Value>>, place: &str) {
    let Some(block) = node.as_object_mut() else {
        return;
    };
    let id = block.get("id").and_then(Value::as_str).unwrap_or_default();
    let said = own.and_then(|own| own.get(id)).and_then(Value::as_object);
    let id = format!("{place}.{id}");
    if let Some(said) = said {
        let kind = block.get("kind").and_then(Value::as_str);
        let words = crate::blocks::text_prop(kind.unwrap_or_default());
        let props = block
            .entry("props")
            .or_insert_with(|| Value::Object(Map::new()));
        if let Some(props) = props.as_object_mut() {
            for (key, value) in said {
                if key == "text" {
                    props.remove("text");
                    props.insert(words.to_owned(), value.clone());
                } else {
                    props.insert(key.clone(), value.clone());
                }
            }
        }
        if let Some(text) = said.get("text") {
            block.insert("text".into(), text.clone());
        }
    }
    block.insert("id".into(), Value::String(id));
    if let Some(Value::Array(children)) = block.get_mut("children") {
        for child in children {
            say(child, own, place);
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

    #[test]
    fn only_words_links_and_pictures_differ() {
        for good in [
            json!({}),
            json!({TITLE: {"text": "x", "href": "/a", "alt": ""}}),
        ] {
            assert!(is_own(&good), "{good}");
        }
        for bad in [
            json!([]),
            json!({"not an id": {"text": "x"}}),
            json!({TITLE: {"style": {"color": "red"}}}),
            json!({TITLE: {"href": "javascript:alert(1)"}}),
            json!({TITLE: "x"}),
        ] {
            assert!(!is_own(&bad), "{bad}");
        }
    }
}
