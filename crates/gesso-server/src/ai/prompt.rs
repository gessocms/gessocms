//! Prompt sent to the provider. The page tree is the apply-tree (the same
//! shape a change patch addresses), plus the selection when that id exists.

use gesso_core::changes::Node;

pub const MAX_INSTRUCTION: usize = 4000;
const MAX_TREE_BYTES: usize = 48 * 1024;

const SYSTEM: &str = "\
You edit a page by returning a JSON array of change operations and nothing else. \
No markdown, no prose. If nothing should change, return [].

Operations use an \"op\" field:
- {\"op\":\"set\",\"id\":\"...\",\"prop\":\"text\",\"value\":\"...\"}
- {\"op\":\"unset\",\"id\":\"...\",\"prop\":\"text\"}
- {\"op\":\"set_style\",\"id\":\"...\",\"prop\":\"font-size\",\"value\":\"24px\"}
- {\"op\":\"unset_style\",\"id\":\"...\",\"prop\":\"font-size\"}
- {\"op\":\"set_content\",\"id\":\"...\",\"content\":\"...\"}
- {\"op\":\"insert\",\"parent\":\"...\",\"index\":0,\"node\":{\"id\":\"n1\",\"kind\":\"text\",\"props\":{\"text\":\"...\"},\"children\":[]}}
- {\"op\":\"remove\",\"id\":\"...\"}
- {\"op\":\"move\",\"id\":\"...\",\"parent\":\"...\",\"index\":0}

Kinds: section, container, heading, text, image, button, link, embed, collection-list.
Props by kind: heading text and level (1 through 6); text text; image src and alt; \
button label and href; link href and text; embed href (YouTube, Vimeo, Maps, or Calendly) \
and optional text; section padding; container padding and gap.
Style props: align-items, background-color, border-color, border-radius, border-style, \
border-width, box-shadow, color, column-gap, display, flex-direction, flex-wrap, \
font-family, font-size, font-weight, gap, height, justify-content, letter-spacing, \
line-height, margin, margin-bottom, margin-left, margin-right, margin-top, max-height, \
max-width, min-height, min-width, opacity, padding, padding-bottom, padding-left, \
padding-right, padding-top, row-gap, text-align, width.
Use only ids that exist in the tree, except ids on nodes you insert. \
A new node's id may be a short placeholder of letters, digits, hyphens, or underscores. \
The server replaces every placeholder with a real id, including references to it in this array. \
Do not remove the root. Do not emit scripts, event handlers, or javascript: URLs.\
";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptError {
    Empty,
    TooLong,
    PageTooLarge,
}

#[derive(Debug)]
pub struct BuiltPrompt {
    pub system: String,
    pub user: String,
}

pub fn build(
    tree: &Node,
    selection: Option<&str>,
    instruction: &str,
) -> Result<BuiltPrompt, PromptError> {
    let instruction = instruction.trim();
    if instruction.is_empty() {
        return Err(PromptError::Empty);
    }
    if instruction.len() > MAX_INSTRUCTION {
        return Err(PromptError::TooLong);
    }
    let tree_json = serde_json::to_string(tree).map_err(|_| PromptError::PageTooLarge)?;
    if tree_json.len() > MAX_TREE_BYTES {
        return Err(PromptError::PageTooLarge);
    }
    let selected = selection.filter(|id| contains(tree, id)).unwrap_or("none");
    let user =
        format!("Selection: {selected}\n\nInstruction:\n{instruction}\n\nPage tree:\n{tree_json}");
    Ok(BuiltPrompt {
        system: SYSTEM.to_owned(),
        user,
    })
}

fn contains(node: &Node, id: &str) -> bool {
    node.id == id || node.children.iter().any(|c| contains(c, id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    use std::collections::BTreeMap;

    fn heading() -> Node {
        Node {
            id: "heading1".into(),
            kind: "heading".into(),
            props: BTreeMap::from([("text".into(), json!("Hello")), ("level".into(), json!(1))]),
            style: BTreeMap::new(),
            content: None,
            children: vec![],
        }
    }

    fn tree() -> Node {
        Node {
            id: "section1".into(),
            kind: "section".into(),
            props: BTreeMap::new(),
            style: BTreeMap::new(),
            content: None,
            children: vec![heading()],
        }
    }

    #[test]
    fn includes_tree_and_known_selection() {
        let built = build(&tree(), Some("heading1"), "  Make it shorter.  ").unwrap();
        assert!(built.system.contains("\"op\":\"set\""));
        assert!(built.user.contains("Selection: heading1"));
        assert!(built.user.contains("Make it shorter."));
        assert!(built.user.contains("\"id\":\"heading1\""));
        assert!(!built.user.starts_with(' '));
        let _: Value =
            serde_json::from_str(built.user.split("Page tree:\n").nth(1).unwrap()).unwrap();
    }

    #[test]
    fn unknown_selection_is_none() {
        let built = build(&tree(), Some("missing"), "Change the heading.").unwrap();
        assert!(built.user.contains("Selection: none"));
    }

    #[test]
    fn rejects_empty_and_huge_instructions() {
        assert_eq!(build(&tree(), None, "   ").unwrap_err(), PromptError::Empty);
        let huge = "a".repeat(MAX_INSTRUCTION + 1);
        assert_eq!(
            build(&tree(), None, &huge).unwrap_err(),
            PromptError::TooLong
        );
    }
}
