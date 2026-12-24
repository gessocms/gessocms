//! One more of the same: a price, a question, a line of a list.
//!
//! A copy has the blocks, the look and the connections of what it was made
//! from, and none of its words, links or pictures. The editor makes it with
//! `editor/src/layers/repeat.ts`, and `repeat.cases.json` holds both to the
//! same result. [`like`] tells such a copy from new design.

use crate::blocks;
use crate::changes::Node;
use crate::content::new_id;
use serde_json::Value;

/// Set on a block that waits for its words. Visitors do not see it until then.
pub const OPTIONAL: &str = "optional";

/// `from` once more, with nothing in it yet. Ids come from `ids`, from top to
/// bottom, and are new ones after that.
#[must_use]
pub fn copy(from: &Node, ids: &mut dyn Iterator<Item = String>) -> Node {
    let block = blocks::block(&from.kind);
    let mut props = from.props.clone();
    // An address on the page is there once.
    props.remove("anchor");
    if let Some(block) = block {
        props.retain(|name, _| block.props.get(name).is_none_or(|prop| !prop.content));
        if let Some(text) = &block.text {
            props.insert(text.clone(), Value::from(""));
        }
        if block.props.contains_key(OPTIONAL) {
            props.insert(OPTIONAL.into(), Value::Bool(true));
        }
    }
    Node {
        id: ids.next().unwrap_or_else(new_id),
        kind: from.kind.clone(),
        props,
        style: from.style.clone(),
        content: None,
        binding: from.binding.clone(),
        children: from.children.iter().map(|child| copy(child, ids)).collect(),
    }
}

/// Whether two blocks are the same but for what they say: same kinds, styles
/// and connections. How many entries a list in them has does not matter.
#[must_use]
pub fn like(a: &Node, b: &Node) -> bool {
    a.kind == b.kind && a.style == b.style && a.binding == b.binding && design(a).eq(design(b)) && {
        let (a, b) = (entries(a), entries(b));
        a.len() == b.len() && a.iter().zip(b).all(|(a, b)| like(a, b))
    }
}

/// Whether a block is one that the menu adds: plain, as `blocks.json` starts
/// it, with nothing of its own but the words and the room around it.
#[must_use]
pub fn bare(node: &Node) -> bool {
    let Some(block) = blocks::block(&node.kind).filter(|block| block.plain) else {
        return false;
    };
    let room = |value: &Value| {
        let room = |part: &str| {
            matches!(part, "0" | "12px")
                || (part.starts_with("var(--site-space-") && part.ends_with(')'))
        };
        value.as_str().is_some_and(|v| v.split(' ').all(room))
    };
    let start = |key: &String, value: &Value| block.start.style.get(key) == Some(value);
    node.binding.is_none()
        && node.children.is_empty()
        && design(node).all(|(name, value)| {
            // Text that can be formatted is still plain.
            name == "rich" || block.start.props.get(name) == Some(value)
        })
        && (node.style.iter()).all(|(key, v)| {
            if key == "margin" {
                room(v)
            } else {
                start(key, v)
            }
        })
}

/// The properties that writing does not change.
fn design(node: &Node) -> impl Iterator<Item = (&String, &Value)> {
    let block = blocks::block(&node.kind);
    node.props.iter().filter(move |(name, _)| {
        let prop = block.and_then(|block| block.props.get(*name));
        *name != "anchor" && !prop.is_some_and(|prop| prop.content)
    })
}

/// The children, with one for each run of the same.
fn entries(node: &Node) -> Vec<&Node> {
    let mut out: Vec<&Node> = Vec::new();
    for child in &node.children {
        if !out.last().is_some_and(|last| like(last, child)) {
            out.push(child);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::changes::{apply_to_page, Op};
    use serde::Deserialize;
    use serde_json::Map;

    #[derive(Deserialize)]
    struct Cases {
        copies: Vec<Copy>,
        likes: Vec<Like>,
        bare: Vec<Bare>,
    }
    #[derive(Deserialize)]
    struct Bare {
        node: Node,
        bare: bool,
    }
    #[derive(Deserialize)]
    struct Copy {
        from: Node,
        copy: Node,
    }
    #[derive(Deserialize)]
    struct Like {
        why: String,
        a: Node,
        b: Node,
        like: bool,
    }

    fn cases() -> Cases {
        serde_json::from_str(include_str!("repeat.cases.json")).unwrap()
    }

    #[test]
    fn a_copy_keeps_the_look_and_none_of_the_words() {
        for case in cases().copies {
            let mut ids = (1..).map(|n| format!("n{n}"));
            let copy = copy(&case.from, &mut ids);
            assert_eq!(copy, case.copy);
            assert!(like(&case.from, &copy));
        }
    }

    #[test]
    fn a_copy_can_be_stored() {
        let page = serde_json::json!({ "id": "page", "kind": "page" });
        let page: crate::content::Node = serde_json::from_value(page).unwrap();
        for case in cases().copies {
            let insert = Op::Insert {
                parent: "page".into(),
                index: 0,
                node: copy(&case.from, &mut std::iter::empty()),
            };
            assert!(apply_to_page(&page, &Map::new(), &[insert]).is_ok());
        }
    }

    #[test]
    fn what_is_alike() {
        for case in cases().likes {
            assert_eq!(like(&case.a, &case.b), case.like, "{}", case.why);
            assert_eq!(like(&case.b, &case.a), case.like, "{}", case.why);
        }
    }

    #[test]
    fn what_the_menu_adds_is_bare() {
        for case in cases().bare {
            assert_eq!(bare(&case.node), case.bare, "{:?}", case.node);
        }
    }
}
