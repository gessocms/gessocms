//! Prompt sent to the provider. The page tree is the apply-tree (the same
//! shape a change patch addresses), plus the selection when that id exists.

use gesso_core::changes::Node;
use gesso_db::published::SchemaCollection;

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
- {\"op\":\"set_binding\",\"id\":\"...\",\"binding\":{\"collection\":\"posts\",\"field\":\"title\"}}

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
A style prop applies at every width. Prefix it with tablet: (768px and narrower) or mobile: \
(480px and narrower) to override it on small screens, for example mobile:flex-direction. \
Rows of columns need a mobile:flex-direction of column or a flex-wrap of wrap.

A collection-list repeats its children once per published item. Give it a \"binding\" of \
{\"collection\":\"slug\"}, optionally with \"list\":{\"limit\":6}. Inside it, a heading, text, \
image, button or link shows a field with {\"collection\":\"slug\",\"field\":\"key\"}; a button or \
link takes its address from \"href\":\"key\". Use only the collections and field keys listed below. \
Lists cannot be nested.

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
    collections: &[SchemaCollection],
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
    let collections = describe(collections);
    let user = format!(
        "Selection: {selected}\n\nInstruction:\n{instruction}\n\nCollections:\n{collections}\n\nPage tree:\n{tree_json}"
    );
    Ok(BuiltPrompt {
        system: SYSTEM.to_owned(),
        user,
    })
}

/// `posts: title (text), cover (image)`, one collection per line.
fn describe(collections: &[SchemaCollection]) -> String {
    const MAX_BYTES: usize = 8 * 1024;
    let mut out = String::new();
    for c in collections {
        let fields: Vec<String> = c
            .fields
            .iter()
            .map(|f| format!("{} ({})", f.key, f.field_type.as_str()))
            .collect();
        let line = format!("{}: {}\n", c.slug, fields.join(", "));
        if out.len() + line.len() > MAX_BYTES {
            break;
        }
        out.push_str(&line);
    }
    if out.is_empty() {
        out.push_str("none");
    }
    out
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
            binding: None,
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
            binding: None,
            children: vec![heading()],
        }
    }

    #[test]
    fn includes_tree_and_known_selection() {
        let built = build(&tree(), Some("heading1"), &[], "  Make it shorter.  ").unwrap();
        assert!(built.system.contains("\"op\":\"set\""));
        assert!(built.user.contains("Selection: heading1"));
        assert!(built.user.contains("Make it shorter."));
        assert!(built.user.contains("\"id\":\"heading1\""));
        assert!(!built.user.starts_with(' '));
        let _: Value =
            serde_json::from_str(built.user.split("Page tree:\n").nth(1).unwrap()).unwrap();
    }

    #[test]
    fn lists_the_collections_a_page_can_show() {
        let posts = SchemaCollection {
            id: "c".into(),
            slug: "posts".into(),
            name: "Posts".into(),
            fields: vec![gesso_db::published::SchemaField {
                key: "title".into(),
                name: "Title".into(),
                field_type: gesso_core::content::FieldType::Text,
                required: true,
            }],
        };
        let built = build(&tree(), None, &[posts], "Show the latest posts.").unwrap();
        assert!(
            built.user.contains("posts: title (text)\n"),
            "{}",
            built.user
        );
        let none = build(&tree(), None, &[], "Show the latest posts.").unwrap();
        assert!(none.user.contains("Collections:\nnone\n"));
    }

    #[test]
    fn unknown_selection_is_none() {
        let built = build(&tree(), Some("missing"), &[], "Change the heading.").unwrap();
        assert!(built.user.contains("Selection: none"));
    }

    #[test]
    fn rejects_empty_and_huge_instructions() {
        assert_eq!(
            build(&tree(), None, &[], "   ").unwrap_err(),
            PromptError::Empty
        );
        let huge = "a".repeat(MAX_INSTRUCTION + 1);
        assert_eq!(
            build(&tree(), None, &[], &huge).unwrap_err(),
            PromptError::TooLong
        );
    }
}
