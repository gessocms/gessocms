//! Structured content: pages and the layout tree.
//!
//! Draft. The full model (sites, collections, fields, versions) is in
//! `docs/ARCHITECTURE.md` and lands in the "content model" issue.

use serde::{Deserialize, Serialize};

/// A page in a site. Its layout is a tree of [`Node`]s, stored as JSON.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Page {
    pub id: String,
    pub site_id: String,
    pub slug: String,
    pub title: String,
}

/// One element in a page's layout tree: section, heading, image, and so on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub id: String,
    pub kind: String,
    #[serde(default)]
    pub children: Vec<Node>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn node_round_trips_through_json() {
        let node = Node {
            id: "n1".into(),
            kind: "section".into(),
            children: vec![Node {
                id: "n2".into(),
                kind: "heading".into(),
                children: vec![],
            }],
        };
        let json = serde_json::to_string(&node).unwrap();
        let back: Node = serde_json::from_str(&json).unwrap();
        assert_eq!(node, back);
    }
}
