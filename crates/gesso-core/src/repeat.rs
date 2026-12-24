//! One more of the same: a price, a question, a line of a list.
//!
//! A copy has the blocks, the look and the connections of what it was made
//! from, and none of its words, links or pictures. The editor makes it with
//! `editor/src/layers/repeat.ts`, and `repeat.cases.json` holds both to the
//! same result. What of it needs the permission for the design is up to
//! [`crate::guard`].

use crate::blocks;
use crate::changes::Node;
use crate::content::new_id;
use serde_json::Value;

/// Text that can be formatted stays so, and the drawing beside a line belongs to
/// its look.
const KEPT: [&str; 2] = ["rich", "icon"];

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
        props.retain(|name, _| {
            KEPT.contains(&name.as_str()) || block.props.get(name).is_none_or(|prop| !prop.content)
        });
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::changes::{apply_to_page, Op};
    use serde::Deserialize;
    use serde_json::Map;

    #[derive(Deserialize)]
    struct Cases {
        copies: Vec<Copy>,
    }
    #[derive(Deserialize)]
    struct Copy {
        from: Node,
        copy: Node,
    }
    fn cases() -> Cases {
        serde_json::from_str(include_str!("repeat.cases.json")).unwrap()
    }

    #[test]
    fn a_copy_keeps_the_look_and_none_of_the_words() {
        for case in cases().copies {
            let mut ids = (1..).map(|n| format!("n{n}"));
            assert_eq!(copy(&case.from, &mut ids), case.copy);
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
}
