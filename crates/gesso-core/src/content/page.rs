use super::id::{require_nonempty, validate_id, validate_slug};
use super::ValidationError;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashSet;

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

impl Page {
    pub fn validate(&self) -> Result<(), ValidationError> {
        validate_id(&self.id)?;
        validate_id(&self.site_id)?;
        validate_slug(&self.slug, true)?;
        require_nonempty(&self.title, "title")?;
        self.tree.validate()?;
        Ok(())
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

/// Binding of a node to a collection field (resolved at publish time).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Binding {
    pub collection: String,
    pub field: String,
}

impl Node {
    pub fn validate(&self) -> Result<(), ValidationError> {
        let mut seen = HashSet::new();
        self.validate_unique(&mut seen)
    }

    fn validate_unique<'a>(&'a self, seen: &mut HashSet<&'a str>) -> Result<(), ValidationError> {
        validate_id(&self.id)?;
        if self.kind.trim().is_empty() {
            return Err(ValidationError::EmptyNodeKind);
        }
        if !seen.insert(self.id.as_str()) {
            return Err(ValidationError::DuplicateNodeId(self.id.clone()));
        }
        for child in &self.children {
            child.validate_unique(seen)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::new_id;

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
                    field: "title".into(),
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
}
