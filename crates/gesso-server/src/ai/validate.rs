//! Strict parse of model output into a change patch.
//!
//! Unknown fields, unknown ops, disallowed kinds, props, or styles, and
//! anything that looks like script or markup injection are rejected before
//! the patch is stored. `apply_to_page` then checks ids, ranges, and size caps.
//! A failure here writes nothing.

use gesso_core::changes::{apply_mut, apply_to_editor_page, Node, Op, Patch, MAX_OPS};
use gesso_core::content::{new_id, validate_id, Binding, Page, Schema};
use gesso_core::css::split_breakpoint;
use serde_json::Value;
use std::collections::HashMap;

const KINDS: &[&str] = &[
    "section",
    "container",
    "heading",
    "text",
    "image",
    "button",
    "link",
    "embed",
    "collection-list",
];

const STYLES: &[&str] = &[
    "align-items",
    "background-color",
    "border-color",
    "border-radius",
    "border-style",
    "border-width",
    "box-shadow",
    "color",
    "column-gap",
    "display",
    "flex-direction",
    "flex-wrap",
    "font-family",
    "font-size",
    "font-weight",
    "gap",
    "height",
    "justify-content",
    "letter-spacing",
    "line-height",
    "margin",
    "margin-bottom",
    "margin-left",
    "margin-right",
    "margin-top",
    "max-height",
    "max-width",
    "min-height",
    "min-width",
    "opacity",
    "padding",
    "padding-bottom",
    "padding-left",
    "padding-right",
    "padding-top",
    "row-gap",
    "text-align",
    "width",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProposalError {
    Empty,
    Malformed,
    Unsafe,
    Rejected,
}

impl ProposalError {
    pub fn message(self) -> &'static str {
        match self {
            Self::Empty => "the model proposed no changes",
            Self::Malformed => "the model returned an invalid change",
            Self::Unsafe => "the model returned an unsafe change",
            Self::Rejected => "the model returned an invalid change",
        }
    }
}

/// Mint a real id for every inserted node whose id is not already a ULID,
/// and rewrite references to those placeholders in the same patch.
fn remap_inserted_ids(patch: &mut [Op]) {
    let mut map = HashMap::<String, String>::new();
    for op in patch.iter() {
        if let Op::Insert { node, .. } = op {
            collect_inserted(&mut map, node);
        }
    }
    if map.is_empty() {
        return;
    }
    for op in patch.iter_mut() {
        rewrite_op(op, &map);
    }
}

fn collect_inserted(map: &mut HashMap<String, String>, node: &Node) {
    if validate_id(&node.id).is_err() {
        map.entry(node.id.clone()).or_insert_with(new_id);
    }
    for child in &node.children {
        collect_inserted(map, child);
    }
}

fn rewrite_op(op: &mut Op, map: &HashMap<String, String>) {
    match op {
        Op::Insert { parent, node, .. } => {
            rewrite_ref(parent, map);
            rewrite_node(node, map);
        }
        Op::Move { id, parent, .. } => {
            rewrite_ref(id, map);
            rewrite_ref(parent, map);
        }
        Op::Remove { id }
        | Op::Set { id, .. }
        | Op::Unset { id, .. }
        | Op::SetStyle { id, .. }
        | Op::UnsetStyle { id, .. }
        | Op::SetContent { id, .. }
        | Op::SetBinding { id, .. } => rewrite_ref(id, map),
    }
}

fn rewrite_node(node: &mut Node, map: &HashMap<String, String>) {
    rewrite_ref(&mut node.id, map);
    for child in &mut node.children {
        rewrite_node(child, map);
    }
}

fn rewrite_ref(id: &mut String, map: &HashMap<String, String>) {
    if let Some(next) = map.get(id.as_str()) {
        *id = next.clone();
    }
}

/// `template` is the collection of the item template the page is.
pub fn parse_and_check(
    page: &Page,
    schema: &Schema,
    template: Option<&str>,
    model_text: &str,
) -> Result<Patch, ProposalError> {
    let value = parse_model_text(model_text)?;
    let mut patch = strict_patch(&value)?;
    if patch.is_empty() {
        return Err(ProposalError::Empty);
    }
    if patch.len() > MAX_OPS {
        return Err(ProposalError::Rejected);
    }
    scan_strings(&value)?;
    remap_inserted_ids(&mut patch);
    let mut sim = gesso_core::changes::editor_page_tree(&page.id, &page.tree, &page.seo);
    check_ops(&mut sim, &patch, schema, template)?;
    apply_to_editor_page(&page.id, &page.tree, &page.seo, &patch)
        .map_err(|_| ProposalError::Rejected)?;
    Ok(patch)
}

fn parse_model_text(text: &str) -> Result<Value, ProposalError> {
    let stripped = strip_fence(text.trim());
    if stripped.len() > 64 * 1024 {
        return Err(ProposalError::Rejected);
    }
    serde_json::from_str(stripped).map_err(|_| ProposalError::Malformed)
}

fn strip_fence(text: &str) -> &str {
    let Some(rest) = text.strip_prefix("```") else {
        return text;
    };
    let rest = rest.trim_start_matches(|c: char| c.is_ascii_alphabetic() || c == '\n' || c == '\r');
    rest.trim().strip_suffix("```").unwrap_or(rest).trim()
}

fn strict_patch(value: &Value) -> Result<Patch, ProposalError> {
    let array = match value {
        Value::Array(items) => items,
        Value::Object(map) if map.len() == 1 && map.contains_key("changes") => map
            .get("changes")
            .and_then(Value::as_array)
            .ok_or(ProposalError::Malformed)?,
        _ => return Err(ProposalError::Malformed),
    };
    if array.len() > MAX_OPS {
        return Err(ProposalError::Rejected);
    }
    let mut patch = Vec::with_capacity(array.len());
    for item in array {
        check_op_keys(item)?;
        let op: Op = serde_json::from_value(item.clone()).map_err(|_| ProposalError::Malformed)?;
        patch.push(op);
    }
    Ok(patch)
}

fn check_op_keys(value: &Value) -> Result<(), ProposalError> {
    let obj = value.as_object().ok_or(ProposalError::Malformed)?;
    let op = obj
        .get("op")
        .and_then(Value::as_str)
        .ok_or(ProposalError::Malformed)?;
    let allowed: &[&str] = match op {
        "insert" => &["op", "parent", "index", "node"],
        "remove" => &["op", "id"],
        "move" => &["op", "id", "parent", "index"],
        "set" | "set_style" => &["op", "id", "prop", "value"],
        "unset" | "unset_style" => &["op", "id", "prop"],
        "set_content" => &["op", "id", "content"],
        "set_binding" => &["op", "id", "binding"],
        _ => return Err(ProposalError::Malformed),
    };
    if obj.len() != allowed.len() || allowed.iter().any(|k| !obj.contains_key(*k)) {
        return Err(ProposalError::Malformed);
    }
    if op == "insert" {
        check_node(obj.get("node").ok_or(ProposalError::Malformed)?)?;
    }
    Ok(())
}

fn check_node(value: &Value) -> Result<(), ProposalError> {
    let obj = value.as_object().ok_or(ProposalError::Malformed)?;
    for key in obj.keys() {
        if !matches!(
            key.as_str(),
            "id" | "kind" | "props" | "style" | "children" | "content" | "binding"
        ) {
            return Err(ProposalError::Malformed);
        }
    }
    if !obj.contains_key("id") || !obj.contains_key("kind") {
        return Err(ProposalError::Malformed);
    }
    if let Some(props) = obj.get("props") {
        if !props.is_object() {
            return Err(ProposalError::Malformed);
        }
    }
    if let Some(style) = obj.get("style") {
        let style = style.as_object().ok_or(ProposalError::Malformed)?;
        for (key, val) in style {
            if !style_ok(key) || !val.is_string() {
                return Err(ProposalError::Unsafe);
            }
        }
    }
    if let Some(children) = obj.get("children") {
        let children = children.as_array().ok_or(ProposalError::Malformed)?;
        for child in children {
            check_node(child)?;
        }
    }
    Ok(())
}

fn style_ok(key: &str) -> bool {
    STYLES.contains(&split_breakpoint(key).1)
}

/// A binding must name a collection of this site and fields it has: a wrong
/// guess would publish as an empty list.
fn check_binding(
    kind: &str,
    binding: Option<&Binding>,
    schema: &Schema,
    template: Option<&str>,
) -> Result<(), ProposalError> {
    let Some(b) = binding else {
        return Ok(());
    };
    let shape = match kind {
        "collection-list" => b.href.is_none(),
        "button" | "link" => b.field.is_some() || b.prop("href").is_some(),
        "image" => b.href.is_none() && (b.field.is_some() || b.prop("src").is_some()),
        "heading" | "text" => b.href.is_none() && b.field.is_some(),
        _ => false,
    };
    if shape && b.validate().is_ok() && schema.check(kind, b, template).is_ok() {
        Ok(())
    } else {
        Err(ProposalError::Rejected)
    }
}

fn check_ops(
    tree: &mut Node,
    patch: &[Op],
    schema: &Schema,
    template: Option<&str>,
) -> Result<(), ProposalError> {
    for op in patch {
        match op {
            Op::Set { id, prop, value } => {
                let kind = find(tree, id).ok_or(ProposalError::Rejected)?.kind.clone();
                require_prop(&kind, prop, value)?;
            }
            Op::Unset { id, prop } => {
                let kind = find(tree, id).ok_or(ProposalError::Rejected)?.kind.clone();
                if !prop_names(&kind).is_some_and(|names| names.contains(&prop.as_str())) {
                    return Err(ProposalError::Rejected);
                }
            }
            Op::SetStyle { prop, .. } | Op::UnsetStyle { prop, .. } => {
                if !style_ok(prop) {
                    return Err(ProposalError::Unsafe);
                }
            }
            Op::SetBinding { id, binding } => {
                let kind = &find(tree, id).ok_or(ProposalError::Rejected)?.kind;
                check_binding(kind, binding.as_ref(), schema, template)?;
            }
            Op::Insert { node, .. } => check_inserted(node, schema, template)?,
            Op::Remove { .. } | Op::Move { .. } | Op::SetContent { .. } => {}
        }
        apply_mut(tree, std::slice::from_ref(op)).map_err(|_| ProposalError::Rejected)?;
    }
    Ok(())
}

fn check_inserted(
    node: &Node,
    schema: &Schema,
    template: Option<&str>,
) -> Result<(), ProposalError> {
    if !KINDS.contains(&node.kind.as_str()) {
        return Err(ProposalError::Unsafe);
    }
    for (prop, value) in &node.props {
        require_prop(&node.kind, prop, value)?;
    }
    if !node.style.keys().all(|key| style_ok(key)) {
        return Err(ProposalError::Unsafe);
    }
    check_binding(&node.kind, node.binding.as_ref(), schema, template)?;
    for child in &node.children {
        check_inserted(child, schema, template)?;
    }
    Ok(())
}

fn require_prop(kind: &str, prop: &str, value: &Value) -> Result<(), ProposalError> {
    let Some(names) = prop_names(kind) else {
        return Err(ProposalError::Rejected);
    };
    if !names.contains(&prop) || !value_ok(prop, value) {
        return Err(ProposalError::Rejected);
    }
    Ok(())
}

fn prop_names(kind: &str) -> Option<&'static [&'static str]> {
    const SECTION: &[&str] = &["padding"];
    const CONTAINER: &[&str] = &["padding", "gap"];
    const HEADING: &[&str] = &["text", "level"];
    const TEXT: &[&str] = &["text"];
    const IMAGE: &[&str] = &["src", "alt"];
    const BUTTON: &[&str] = &["label", "href"];
    const LINK: &[&str] = &["href", "text"];
    const LIST: &[&str] = &[];
    const EMBED: &[&str] = &["href", "text"];
    Some(match kind {
        "section" => SECTION,
        "container" => CONTAINER,
        "heading" => HEADING,
        "text" => TEXT,
        "image" => IMAGE,
        "button" => BUTTON,
        "link" => LINK,
        "embed" => EMBED,
        "collection-list" => LIST,
        _ => return None,
    })
}

fn value_ok(prop: &str, value: &Value) -> bool {
    match prop {
        "text" | "label" | "alt" | "href" | "src" => value.is_string(),
        "level" => matches!(value.as_u64(), Some(1..=6)),
        "padding" | "gap" => {
            value.is_string() || value.as_u64().is_some() || value.as_i64().is_some()
        }
        _ => false,
    }
}

fn scan_strings(value: &Value) -> Result<(), ProposalError> {
    match value {
        Value::String(s) if dirty(s) => Err(ProposalError::Unsafe),
        Value::Array(items) => items.iter().try_for_each(scan_strings),
        Value::Object(map) => map.iter().try_for_each(|(k, v)| {
            if dirty(k) {
                Err(ProposalError::Unsafe)
            } else {
                scan_strings(v)
            }
        }),
        _ => Ok(()),
    }
}

fn dirty(s: &str) -> bool {
    if s.contains('\0') {
        return true;
    }
    let lower = s.to_ascii_lowercase();
    const NEEDLES: &[&str] = &[
        "<script",
        "</script",
        "<iframe",
        "<object",
        "<embed",
        "<svg",
        "<math",
        "javascript:",
        "vbscript:",
        "data:text/html",
        "data:text/javascript",
        "onerror=",
        "onload=",
        "onclick=",
        "onmouseover=",
        "onfocus=",
        "expression(",
        "srcdoc=",
    ];
    NEEDLES.iter().any(|n| lower.contains(n))
}

fn find<'a>(node: &'a Node, id: &str) -> Option<&'a Node> {
    if node.id == id {
        return Some(node);
    }
    node.children.iter().find_map(|c| find(c, id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gesso_core::content::Node as ContentNode;
    use gesso_core::content::{Collection, Field, Shape};
    use serde_json::Map;

    fn page() -> Page {
        Page {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FAV".into(),
            site_id: "01ARZ3NDEKTSV4RRFFQ69G5FAV".into(),
            slug: "home".into(),
            title: "Home".into(),
            tree: ContentNode {
                id: "section1".into(),
                kind: "section".into(),
                style: Map::new(),
                text: None,
                binding: None,
                children: vec![ContentNode {
                    id: "heading1".into(),
                    kind: "heading".into(),
                    style: Map::new(),
                    text: Some("Hello".into()),
                    binding: None,
                    children: vec![],
                }],
            },
            seo: Map::new(),
            updated_at: 0,
        }
    }

    #[test]
    fn accepts_a_text_change_and_a_fenced_object() {
        let patch = parse_and_check(
            &page(),
            &Schema::default(),
            None,
            r#"[{"op":"set","id":"heading1","prop":"text","value":"Hi"}]"#,
        )
        .unwrap();
        assert_eq!(patch.len(), 1);
        let fenced = "```json\n{\"changes\":[{\"op\":\"set_style\",\"id\":\"heading1\",\"prop\":\"font-size\",\"value\":\"24px\"}]}\n```";
        assert!(parse_and_check(&page(), &Schema::default(), None, fenced).is_ok());
    }

    #[test]
    fn rejects_malformed_unsafe_and_unknown_targets() {
        let page = page();
        assert_eq!(
            parse_and_check(&page, &Schema::default(), None, "not json").unwrap_err(),
            ProposalError::Malformed
        );
        assert_eq!(
            parse_and_check(&page, &Schema::default(), None, "[]").unwrap_err(),
            ProposalError::Empty
        );
        assert_eq!(
            parse_and_check(
                &page,
                &Schema::default(),
                None,
                r#"[{"op":"eval","id":"heading1"}]"#
            )
            .unwrap_err(),
            ProposalError::Malformed
        );
        assert_eq!(
            parse_and_check(
                &page,
                &Schema::default(),
                None,
                r#"[{"op":"set","id":"heading1","prop":"text","value":"Hi","extra":1}]"#
            )
            .unwrap_err(),
            ProposalError::Malformed
        );
        assert_eq!(
            parse_and_check(
                &page,
                &Schema::default(),
                None,
                r#"[{"op":"set","id":"missing","prop":"text","value":"Hi"}]"#
            )
            .unwrap_err(),
            ProposalError::Rejected
        );
        assert_eq!(
            parse_and_check(
                &page,
                &Schema::default(),
                None,
                r#"[{"op":"set","id":"heading1","prop":"href","value":"https://example.com"}]"#
            )
            .unwrap_err(),
            ProposalError::Rejected
        );
        let script =
            r#"[{"op":"set","id":"heading1","prop":"text","value":"<script>alert(1)</script>"}]"#;
        assert_eq!(
            parse_and_check(&page, &Schema::default(), None, script).unwrap_err(),
            ProposalError::Unsafe
        );
        let js = r#"[{"op":"set","id":"heading1","prop":"text","value":"javascript:alert(1)"}]"#;
        assert_eq!(
            parse_and_check(&page, &Schema::default(), None, js).unwrap_err(),
            ProposalError::Unsafe
        );
        let insert = r#"[{"op":"insert","parent":"section1","index":0,"node":{"id":"bad","kind":"script","props":{},"children":[]}}]"#;
        assert_eq!(
            parse_and_check(&page, &Schema::default(), None, insert).unwrap_err(),
            ProposalError::Unsafe
        );
        let style = r#"[{"op":"set_style","id":"heading1","prop":"background-image","value":"url(https://evil.example/a.png)"}]"#;
        assert_eq!(
            parse_and_check(&page, &Schema::default(), None, style).unwrap_err(),
            ProposalError::Unsafe
        );
    }

    #[test]
    fn a_list_must_name_a_real_collection_and_its_fields() {
        let posts = Shape {
            collection: Collection {
                slug: "posts".into(),
                ..Collection::default()
            },
            fields: ["title", "link"]
                .map(|key| Field {
                    key: key.into(),
                    name: key.into(),
                    ..Field::default()
                })
                .to_vec(),
        };
        let posts = Schema {
            collections: vec![posts],
        };
        let list = |collection: &str, field: &str, own: &str| {
            format!(
                r#"[{{"op":"insert","parent":"section1","index":1,"node":{{"id":"l","kind":"collection-list","props":{{}},"binding":{{"collection":"{collection}"{own}}},"style":{{"display":"flex","mobile:flex-direction":"column"}},"children":[{{"id":"t","kind":"link","props":{{}},"binding":{{"collection":"{collection}","field":"{field}","href":"link"}},"children":[]}}]}}}}]"#
            )
        };
        let patch = parse_and_check(&page(), &posts, None, &list("posts", "title", "")).unwrap();
        let Op::Insert { node, .. } = &patch[0] else {
            panic!("expected an insert");
        };
        assert_eq!(node.binding.as_ref().unwrap().collection, "posts");
        assert_eq!(
            node.children[0].binding.as_ref().unwrap().href.as_deref(),
            Some("link")
        );
        for (raw, want) in [
            (list("news", "title", ""), ProposalError::Rejected),
            (list("posts", "nope", ""), ProposalError::Rejected),
            (
                list("posts", "title", r#","field":"title""#),
                ProposalError::Rejected,
            ),
            (
                list("posts", "title", r#","sql":"x""#),
                ProposalError::Malformed,
            ),
            (
                r#"[{"op":"set_binding","id":"section1","binding":{"collection":"posts"}}]"#.into(),
                ProposalError::Rejected,
            ),
        ] {
            assert_eq!(
                parse_and_check(&page(), &posts, None, &raw).unwrap_err(),
                want,
                "{raw}"
            );
        }
        let bind = r#"[{"op":"set_binding","id":"heading1","binding":{"collection":"posts","field":"title"}}]"#;
        assert!(parse_and_check(&page(), &posts, None, bind).is_ok());
    }

    #[test]
    fn placeholder_insert_ids_become_ulids() {
        let section = "01ARZ3NDEKTSV4RRFFQ69G5FAY";
        let page = Page {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FAV".into(),
            site_id: "01ARZ3NDEKTSV4RRFFQ69G5FAX".into(),
            slug: "home".into(),
            title: "Home".into(),
            tree: ContentNode {
                id: section.into(),
                kind: "section".into(),
                style: Map::new(),
                text: None,
                binding: None,
                children: vec![],
            },
            seo: Map::new(),
            updated_at: 0,
        };
        let raw = format!(
            r#"[{{"op":"insert","parent":"{section}","index":0,"node":{{"id":"n1","kind":"text","props":{{"text":"Hi"}},"children":[{{"id":"new-text-1","kind":"text","props":{{"text":"Nested"}},"children":[]}}]}}}},{{"op":"set","id":"n1","prop":"text","value":"Hello"}}]"#
        );
        let patch = parse_and_check(&page, &Schema::default(), None, &raw).unwrap();
        let json = serde_json::to_string(&patch).unwrap();
        assert!(!json.contains("n1"), "{json}");
        assert!(!json.contains("new-text-1"), "{json}");
        match &patch[..] {
            [Op::Insert { parent, node, .. }, Op::Set { id, .. }] => {
                assert_eq!(parent, section);
                assert_eq!(id, &node.id);
                assert_eq!(node.children.len(), 1);
                assert_ne!(node.id, node.children[0].id);
                assert!(gesso_core::content::validate_id(&node.id).is_ok());
                assert!(gesso_core::content::validate_id(&node.children[0].id).is_ok());
            }
            other => panic!("unexpected patch: {other:?}"),
        }
        let (tree, seo, _) = apply_to_editor_page(&page.id, &page.tree, &page.seo, &patch).unwrap();
        let mut preview = page;
        preview.tree = tree;
        preview.seo = seo;
        preview.validate().unwrap();
        assert_eq!(preview.tree.children[0].text.as_deref(), Some("Hello"));
        assert_eq!(
            preview.tree.children[0].children[0].text.as_deref(),
            Some("Nested")
        );
    }
}
