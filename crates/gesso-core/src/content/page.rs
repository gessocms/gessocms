use super::id::{new_id, require_nonempty, validate_id};
use super::{validate_path, Binding, ValidationError};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};

/// Nesting limit so stored JSON stays within serde_json's recursion cap (128).
pub const MAX_TREE_DEPTH: usize = 32;
/// Hard cap on nodes in one page tree.
pub const MAX_TREE_NODES: usize = 2048;
/// Total bytes of text and keys in a page (tree + seo).
pub const MAX_PAGE_BYTES: usize = 1024 * 1024;
const MAX_TEXT_LEN: usize = 65_536;
const MAX_STYLE_VALUE_LEN: usize = 256;
const MAX_STYLE_KEY_LEN: usize = 64;
const MAX_KIND_LEN: usize = 64;
/// The words in an entry of a block of an add-on, where a page says them
/// differently in a shared part.
const MAX_SEO_DEPTH: usize = 12;

/// A page in a site. Layout is a tree of [`Node`]s, stored as JSON.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Page {
    pub id: String,
    pub site_id: String,
    pub slug: String,
    pub title: String,
    pub tree: Node,
    #[serde(default)]
    pub seo: Map<String, Value>,
    pub updated_at: i64,
}

/// What an item template has in place of a path. It is not a valid path, so a
/// query that forgets about templates still cannot give one an address.
pub fn template_slug(page_id: &str) -> String {
    format!("{TEMPLATE}{page_id}")
}

pub fn is_template_slug(slug: &str) -> bool {
    slug.starts_with(TEMPLATE)
}

const TEMPLATE: &str = "template:";

/// What a shared part has in place of a path.
pub fn part_slug(page_id: &str) -> String {
    format!("{PART}{page_id}")
}

pub fn is_part_slug(slug: &str) -> bool {
    slug.starts_with(PART)
}

/// Whether this stands for a page: templates and shared parts have no address.
pub fn is_address(slug: &str) -> bool {
    // An address has no colon in it.
    !slug.contains(':')
}

const PART: &str = "part:";

impl Page {
    /// Lays out the items of a collection, and has no address of its own.
    pub fn is_template(&self) -> bool {
        is_template_slug(&self.slug)
    }

    /// A section for several pages. It has no address of its own.
    pub fn is_part(&self) -> bool {
        is_part_slug(&self.slug)
    }

    /// Whether it is a page of its own for visitors.
    pub fn has_address(&self) -> bool {
        is_address(&self.slug)
    }

    /// The same design with new ids for all of its nodes, for a copy.
    pub fn with_new_ids(mut self) -> Self {
        let mut ids = HashMap::new();
        self.tree.renew(&mut ids);
        let nodes = self
            .seo
            .get_mut("import")
            .and_then(|import| import.get_mut("nodes"))
            .and_then(Value::as_object_mut);
        if let Some(nodes) = nodes {
            *nodes = std::mem::take(nodes)
                .into_iter()
                .filter_map(|(id, extras)| Some((ids.remove(&id)?, extras)))
                .collect();
        }
        self
    }

    pub fn validate(&self) -> Result<(), ValidationError> {
        validate_id(&self.id)?;
        validate_id(&self.site_id)?;
        if self.slug != template_slug(&self.id) && self.slug != part_slug(&self.id) {
            validate_path(&self.slug, true)?;
        }
        require_nonempty(&self.title, "title")?;
        let mut bytes = 0usize;
        self.tree.validate_budget(&mut bytes)?;
        for (key, value) in &self.seo {
            bytes = bytes.saturating_add(key.len());
            json_bytes(value, &mut bytes, 1, "seo")?;
        }
        if bytes > MAX_PAGE_BYTES {
            return Err(ValidationError::TooLong("page"));
        }
        Ok(())
    }
}

/// Columns needed to list pages without loading `tree_json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageSummary {
    pub id: String,
    pub site_id: String,
    pub slug: String,
    pub title: String,
    pub updated_at: i64,
}

impl PageSummary {
    /// Path of the page. A template has none.
    pub fn path(&self) -> Option<&str> {
        Some(self.slug.as_str()).filter(|slug| is_address(slug))
    }
}

/// One element in a page layout: section, heading, image, and so on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub id: String,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub style: Map<String, Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binding: Option<Binding>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<Node>,
}

impl Node {
    fn renew(&mut self, ids: &mut HashMap<String, String>) {
        let id = new_id();
        ids.insert(std::mem::replace(&mut self.id, id.clone()), id);
        for child in &mut self.children {
            child.renew(ids);
        }
    }

    pub fn validate(&self) -> Result<(), ValidationError> {
        let mut bytes = 0usize;
        self.validate_budget(&mut bytes)
    }

    fn validate_budget(&self, bytes: &mut usize) -> Result<(), ValidationError> {
        let mut seen = HashSet::new();
        let mut nodes = 0usize;
        self.validate_unique(&mut seen, 0, &mut nodes, bytes)
    }

    fn validate_unique<'a>(
        &'a self,
        seen: &mut HashSet<&'a str>,
        depth: usize,
        nodes: &mut usize,
        bytes: &mut usize,
    ) -> Result<(), ValidationError> {
        if depth > MAX_TREE_DEPTH {
            return Err(ValidationError::TreeTooDeep);
        }
        *nodes += 1;
        if *nodes > MAX_TREE_NODES {
            return Err(ValidationError::TreeTooLarge);
        }
        validate_id(&self.id)?;
        if self.kind.trim().is_empty() {
            return Err(ValidationError::EmptyNodeKind);
        }
        if self.kind.len() > MAX_KIND_LEN {
            return Err(ValidationError::TooLong("kind"));
        }
        if !seen.insert(self.id.as_str()) {
            return Err(ValidationError::DuplicateNodeId(self.id.clone()));
        }
        *bytes = bytes.saturating_add(self.kind.len());
        if let Some(text) = &self.text {
            if text.len() > MAX_TEXT_LEN {
                return Err(ValidationError::TooLong("text"));
            }
            *bytes = bytes.saturating_add(text.len());
        }
        for (key, value) in &self.style {
            if key.len() > MAX_STYLE_KEY_LEN {
                return Err(ValidationError::TooLong("style"));
            }
            let ok = match value {
                Value::String(s) => s.len() <= MAX_STYLE_VALUE_LEN && crate::css::may_store(key, s),
                Value::Number(_) | Value::Bool(_) => true,
                _ => false,
            };
            if !ok {
                return Err(ValidationError::TooLong("style"));
            }
            *bytes = bytes.saturating_add(key.len());
            if let Value::String(s) = value {
                *bytes = bytes.saturating_add(s.len());
            }
        }
        if let Some(binding) = &self.binding {
            binding.validate()?;
            *bytes = bytes.saturating_add(binding.weight());
        }
        if *bytes > MAX_PAGE_BYTES {
            return Err(ValidationError::TooLong("page"));
        }
        for child in &self.children {
            child.validate_unique(seen, depth + 1, nodes, bytes)?;
        }
        Ok(())
    }
}

fn json_bytes(
    value: &Value,
    acc: &mut usize,
    depth: usize,
    field: &'static str,
) -> Result<(), ValidationError> {
    if depth > MAX_SEO_DEPTH {
        return Err(ValidationError::TooLong(field));
    }
    match value {
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
        Value::String(s) => *acc = acc.saturating_add(s.len()),
        Value::Array(items) => {
            if items.len() > 256 {
                return Err(ValidationError::TooLong(field));
            }
            for item in items {
                json_bytes(item, acc, depth + 1, field)?;
            }
        }
        Value::Object(map) => {
            for (key, nested) in map {
                *acc = acc.saturating_add(key.len());
                json_bytes(nested, acc, depth + 1, field)?;
            }
        }
    }
    if *acc > MAX_PAGE_BYTES {
        Err(ValidationError::TooLong(field))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::{new_id, ListConfig};

    fn node(id: &str, kind: &str, children: Vec<Node>) -> Node {
        Node {
            id: id.into(),
            kind: kind.into(),
            style: Map::new(),
            text: None,
            binding: None,
            children,
        }
    }

    #[test]
    fn a_copy_has_new_ids_and_keeps_what_belongs_to_its_nodes() {
        let (root, image) = (new_id(), new_id());
        let page = Page {
            id: new_id(),
            site_id: new_id(),
            slug: "a".into(),
            title: "A".into(),
            tree: node(&root, "page", vec![node(&image, "image", vec![])]),
            seo: serde_json::json!({ "import": { "nodes": {
                image.as_str(): { "src": "/a.png" }, "gone": { "src": "/b.png" },
            } } })
            .as_object()
            .unwrap()
            .clone(),
            updated_at: 0,
        };
        let copy = page.clone().with_new_ids();
        let new_image = &copy.tree.children[0].id;
        assert_ne!(copy.tree.id, root);
        assert_ne!(new_image, &image);
        validate_id(new_image).unwrap();
        assert_eq!(
            copy.seo["import"]["nodes"],
            serde_json::json!({ new_image.as_str(): { "src": "/a.png" } })
        );
    }

    #[test]
    fn node_round_trips_through_json() {
        let mut style = Map::new();
        style.insert("fontSize".into(), Value::String("24px".into()));
        let node = Node {
            id: new_id(),
            kind: "section".into(),
            style,
            text: None,
            binding: None,
            children: vec![Node {
                id: new_id(),
                kind: "heading".into(),
                style: Map::new(),
                text: Some("Hello".into()),
                binding: Some(Binding {
                    collection: "posts".into(),
                    field: Some("title".into()),
                    ..Binding::default()
                }),
                children: vec![],
            }],
        };
        let json = serde_json::to_string(&node).unwrap();
        let back: Node = serde_json::from_str(&json).unwrap();
        assert_eq!(node, back);
    }

    #[test]
    fn node_round_trip_keeps_nested_tree() {
        let root_id = new_id();
        let a = new_id();
        let b = new_id();
        let tree = node(
            &root_id,
            "root",
            vec![
                node(&a, "section", vec![node(&b, "text", vec![])]),
                node(&new_id(), "section", vec![]),
            ],
        );
        let json = serde_json::to_vec(&tree).unwrap();
        let back: Node = serde_json::from_slice(&json).unwrap();
        assert_eq!(tree, back);
    }

    #[test]
    fn duplicate_node_ids_are_rejected() {
        let dup = new_id();
        let tree = node(
            &new_id(),
            "root",
            vec![node(&dup, "heading", vec![]), node(&dup, "text", vec![])],
        );
        match tree.validate() {
            Err(ValidationError::DuplicateNodeId(id)) => assert_eq!(id, dup),
            other => panic!("expected duplicate, got {other:?}"),
        }
    }

    #[test]
    fn unique_node_ids_pass() {
        node(
            &new_id(),
            "root",
            vec![
                node(&new_id(), "heading", vec![]),
                node(&new_id(), "text", vec![]),
            ],
        )
        .validate()
        .unwrap();
    }

    #[test]
    fn empty_kind_is_rejected() {
        assert!(matches!(
            node(&new_id(), "  ", vec![]).validate(),
            Err(ValidationError::EmptyNodeKind)
        ));
    }

    #[test]
    fn page_rejects_bad_slug() {
        let page = Page {
            id: new_id(),
            site_id: new_id(),
            slug: "Nope".into(),
            title: "Home".into(),
            tree: node(&new_id(), "root", vec![]),
            seo: Map::new(),
            updated_at: 0,
        };
        assert!(matches!(
            page.validate(),
            Err(ValidationError::InvalidSlug(_))
        ));
    }

    #[test]
    fn page_allows_empty_home_slug() {
        let page = Page {
            id: new_id(),
            site_id: new_id(),
            slug: String::new(),
            title: "Home".into(),
            tree: node(&new_id(), "root", vec![]),
            seo: Map::new(),
            updated_at: 0,
        };
        page.validate().unwrap();
    }

    #[test]
    fn style_url_values_are_rejected() {
        let mut style = Map::new();
        style.insert("background".into(), Value::String("url(https://x)".into()));
        let node = Node {
            id: new_id(),
            kind: "root".into(),
            style,
            text: None,
            binding: None,
            children: vec![],
        };
        assert!(matches!(
            node.validate(),
            Err(ValidationError::TooLong("style"))
        ));
    }

    #[test]
    fn breakpoint_styles_and_list_options_are_stored() {
        let mut list = node(&new_id(), "collection-list", vec![]);
        list.style
            .insert("mobile:flex-direction".into(), "column".into());
        list.binding = Some(Binding {
            collection: "posts".into(),
            list: Some(ListConfig {
                limit: Some(6),
                ..ListConfig::default()
            }),
            ..Binding::default()
        });
        list.validate().unwrap();
        assert_eq!(
            serde_json::to_value(&list.binding).unwrap(),
            serde_json::json!({ "collection": "posts", "list": { "limit": 6 } })
        );
        // The shape stored before lists had options still reads.
        let old: Binding =
            serde_json::from_str(r#"{"collection":"posts","field":"title"}"#).unwrap();
        assert_eq!(old.field.as_deref(), Some("title"));

        list.style.insert("print:color".into(), "#fff".into());
        assert!(list.validate().is_err());
    }

    #[test]
    fn nested_style_values_are_rejected() {
        let mut style = Map::new();
        style.insert("shadow".into(), serde_json::json!(["1px", "2px"]));
        let node = Node {
            id: new_id(),
            kind: "root".into(),
            style,
            text: None,
            binding: None,
            children: vec![],
        };
        assert!(matches!(
            node.validate(),
            Err(ValidationError::TooLong("style"))
        ));
    }

    #[test]
    fn tree_deeper_than_limit_is_rejected() {
        let mut tree = node(&new_id(), "root", vec![]);
        for _ in 0..=MAX_TREE_DEPTH {
            tree = node(&new_id(), "section", vec![tree]);
        }
        assert!(matches!(tree.validate(), Err(ValidationError::TreeTooDeep)));
    }
}
