//! Prompt sent to the provider. The page tree is the apply-tree (the same
//! shape a change patch addresses), plus the selection when that id exists.

use gesso_core::blocks::{self, Looks, PropType};
use gesso_core::changes::Node;
use gesso_core::content::Shape;
use gesso_core::css::{self, style_props};
use gesso_core::design::{Design, Group};
use gesso_core::{icons, sections};
use std::sync::LazyLock;

pub const MAX_INSTRUCTION: usize = 4000;
const MAX_TREE_BYTES: usize = 48 * 1024;

const INTRO: &str = "\
You edit a page by returning a JSON array of change operations and nothing else. \
No markdown, no prose. If nothing should change, return [].

Operations use an \"op\" field:
- {\"op\":\"set\",\"id\":\"...\",\"prop\":\"text\",\"value\":\"...\"}
- {\"op\":\"unset\",\"id\":\"...\",\"prop\":\"text\"}
- {\"op\":\"set_style\",\"id\":\"...\",\"prop\":\"font-size\",\"value\":\"24px\"}
- {\"op\":\"unset_style\",\"id\":\"...\",\"prop\":\"font-size\"}
- {\"op\":\"set_content\",\"id\":\"...\",\"content\":\"...\"}
- {\"op\":\"insert\",\"parent\":\"...\",\"index\":0,\"node\":{\"id\":\"n1\",\"kind\":\"text\",\"props\":{\"text\":\"...\"},\"children\":[]}}
- {\"op\":\"insert_section\",\"parent\":\"...\",\"index\":0,\"section\":\"opening\",\"texts\":{\"title\":\"...\"}}
- {\"op\":\"remove\",\"id\":\"...\"}
- {\"op\":\"move\",\"id\":\"...\",\"parent\":\"...\",\"index\":0}
- {\"op\":\"set_binding\",\"id\":\"...\",\"binding\":{\"collection\":\"posts\",\"field\":\"title\"}}
";

const RULES: &str = "\
A style prop applies at every width. Prefix it with tablet: (768px and narrower) or mobile: \
(480px and narrower) to override it on small screens, for example mobile:flex-direction. \
Rows of columns need a mobile:flex-direction of column or a flex-wrap of wrap.

After the width, and in this order, a prefix may say dark: (only in dark mode) and one state, \
for example dark:color, hover:opacity or mobile:dark:hover:color. States: {states}. \
In a state and in dark mode only these style props can change: {may}. \
enter: is where a block comes from when it scrolls into view and takes {enter}.

The site has names for its values, listed below. Prefer them to values of your own: they follow \
the design of the site and dark mode, and a plain color does not. The prop look of a heading, \
text or button takes the id of one text style or button style. The prop classes of any block takes ids of block \
styles with a space between them. Use only names and ids that are listed.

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

/// The blocks and styles come from the registry, so the model is told exactly
/// what its answer is checked against.
static SYSTEM: LazyLock<String> = LazyLock::new(|| {
    let mut kinds = String::new();
    for (kind, block) in blocks::all().filter(|(_, block)| block.agent) {
        let props = blocks::props(block);
        // Every kind takes block styles, so the rules tell it once.
        let props = props.filter(|(_, prop)| prop.agent && prop.kind != PropType::Classes);
        let props: Vec<String> = props
            .map(|(name, prop)| match prop.kind {
                PropType::Level => format!("{name} (1 through 6)"),
                PropType::Length => format!("{name} (pixels)"),
                PropType::Icon => {
                    let names: Vec<&str> = icons::all().map(|(name, _)| name).collect();
                    format!("{name} (one of {})", names.join(", "))
                }
                PropType::Choice => format!("{name} ({})", prop.options.join(", ")),
                _ => name.clone(),
            })
            .collect();
        let props = match props.is_empty() {
            true => "none".to_owned(),
            false => props.join(", "),
        };
        kinds.push_str(&format!("- {kind}: {} Props: {props}.\n", block.about));
    }
    let styles = || style_props().filter(|(_, prop)| prop.agent);
    let list = |names: Vec<&str>| names.join(", ");
    let (enter, states): (Vec<_>, Vec<_>) = css::states().iter().partition(|one| one.is_enter());
    let states = states.iter().map(|one| &*one.id).collect();
    let may = styles().filter(|(_, prop)| prop.states);
    let enter = enter.iter().flat_map(|one| one.only()).map(|name| &**name);
    let rules = RULES
        .replace("{states}", &list(states))
        .replace("{may}", &list(may.map(|(name, _)| name).collect()))
        .replace("{enter}", &list(enter.collect()));
    format!(
        "{INTRO}\nKinds of block, and the props each one takes:\n{kinds}\
         Style props: {}.\n\n\
         Ready-made sections for insert_section, with the texts each one takes. They have the look \
         of the site already, so prefer one of them to a section of your own:\n{}\n\n{rules}",
        list(styles().map(|(name, _)| name).collect()),
        sections::told(),
    )
});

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
    collections: &[Shape],
    design: &Design,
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
    let names = describe_design(design);
    let user = format!(
        "Selection: {selected}\n\nInstruction:\n{instruction}\n\nCollections:\n{collections}\n\nNames of the site:\n{names}\nPage tree:\n{tree_json}"
    );
    Ok(BuiltPrompt {
        system: SYSTEM.clone(),
        user,
    })
}

/// `posts: title (text), cover (image)`, one collection per line.
fn describe(collections: &[Shape]) -> String {
    const MAX_BYTES: usize = 8 * 1024;
    let mut out = String::new();
    for c in collections {
        let fields: Vec<String> = c
            .fields
            .iter()
            .map(|f| format!("{} ({})", f.key, f.field_type.as_str()))
            .collect();
        let line = format!("{}: {}\n", c.collection.slug, fields.join(", "));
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

/// `color: var(--site-ink) (Text), …`, one kind of name per line.
fn describe_design(design: &Design) -> String {
    const MAX_BYTES: usize = 8 * 1024;
    let mut lines = Vec::new();
    for group in Group::ALL {
        let names = design.all_names(group).into_iter();
        let names = names.map(|one| format!("var({}) ({})", group.variable(&one.id), one.name));
        lines.push((group.as_str(), names.collect::<Vec<_>>()));
    }
    for (kind, family) in [
        ("text styles", Looks::Text),
        ("button styles", Looks::Button),
        ("block styles", Looks::Block),
    ] {
        let looks = design.all_looks(family).into_iter();
        let looks = looks.map(|one| format!("{} ({})", one.id, one.name));
        lines.push((kind, looks.collect()));
    }
    let mut out = String::new();
    for (kind, names) in lines.iter().filter(|(_, names)| !names.is_empty()) {
        let line = format!("{kind}: {}\n", names.join(", "));
        if out.len() + line.len() <= MAX_BYTES {
            out.push_str(&line);
        }
    }
    out
}

fn contains(node: &Node, id: &str) -> bool {
    node.id == id || node.children.iter().any(|c| contains(c, id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gesso_core::content::{Collection, Field};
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
        let built = build(
            &tree(),
            Some("heading1"),
            &[],
            &Design::default(),
            "  Make it shorter.  ",
        )
        .unwrap();
        assert!(built.system.contains("\"op\":\"set\""));
        assert!(built.user.contains("Selection: heading1"));
        assert!(built.user.contains("Make it shorter."));
        assert!(built.user.contains("\"id\":\"heading1\""));
        assert!(!built.user.starts_with(' '));
        assert!(built
            .system
            .contains("props each one takes:\n- accordion: "));
        assert!(built
            .system
            .contains("Props: level (1 through 6), look, text."));
        assert!(built.system.contains("icon (one of "));
        assert!(built
            .system
            .contains("Style props: align-items, aspect-ratio, "));
        let _: Value =
            serde_json::from_str(built.user.split("Page tree:\n").nth(1).unwrap()).unwrap();
    }

    #[test]
    fn lists_the_collections_a_page_can_show() {
        let posts = Shape {
            collection: Collection {
                slug: "posts".into(),
                ..Collection::default()
            },
            fields: vec![Field {
                key: "title".into(),
                name: "Title".into(),
                ..Field::default()
            }],
        };
        let built = build(
            &tree(),
            None,
            &[posts],
            &Design::default(),
            "Show the latest posts.",
        )
        .unwrap();
        assert!(
            built.user.contains("posts: title (text)\n"),
            "{}",
            built.user
        );
        let none = build(
            &tree(),
            None,
            &[],
            &Design::default(),
            "Show the latest posts.",
        )
        .unwrap();
        assert!(none.user.contains("Collections:\nnone\n"));
    }

    #[test]
    fn tells_the_names_and_the_moments() {
        let design: Design = serde_json::from_value(json!({
            "colors": [{ "id": "sand", "name": "Sand", "value": "#eeddcc" }],
            "classes": [{ "id": "card", "name": "Card", "style": {} }],
        }))
        .unwrap();
        let built = build(&tree(), None, &[], &design, "Make it warmer.").unwrap();
        for told in [
            "var(--site-ink) (Text)",
            "var(--site-c-sand) (Sand)",
            "button styles: main (",
            "block styles: card (Card)\n",
        ] {
            assert!(built.user.contains(told), "{told}: {}", built.user);
        }
        for state in css::states() {
            assert!(built.system.contains(&*state.id), "{}", state.id);
        }
        assert!(built.system.contains("mobile:dark:hover:color"));
        assert!(css::normalize_style_key("mobile:dark:hover:color").is_some());
        for open in ["{states}", "{may}", "{enter}"] {
            assert!(!built.system.contains(open));
        }
    }

    #[test]
    fn unknown_selection_is_none() {
        let built = build(
            &tree(),
            Some("missing"),
            &[],
            &Design::default(),
            "Change the heading.",
        )
        .unwrap();
        assert!(built.user.contains("Selection: none"));
    }

    #[test]
    fn rejects_empty_and_huge_instructions() {
        assert_eq!(
            build(&tree(), None, &[], &Design::default(), "   ").unwrap_err(),
            PromptError::Empty
        );
        let huge = "a".repeat(MAX_INSTRUCTION + 1);
        assert_eq!(
            build(&tree(), None, &[], &Design::default(), &huge).unwrap_err(),
            PromptError::TooLong
        );
    }
}
