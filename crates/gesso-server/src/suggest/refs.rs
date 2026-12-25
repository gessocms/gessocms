//! Short names of the blocks of a page: the end of their id, as long as it
//! takes to tell them apart.

use super::names::SHORT;
use gesso_core::changes::Node;
use std::collections::HashMap;

#[derive(Debug, Default)]
pub(crate) struct Refs {
    /// Short name by id.
    short: HashMap<String, String>,
}

/// What a short name leads to.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Found {
    One(String),
    None,
    /// Several blocks end like this: their short names.
    Several(Vec<String>),
}

fn ids<'a>(node: &'a Node, out: &mut Vec<&'a str>) {
    for child in &node.children {
        out.push(&child.id);
        ids(child, out);
    }
}

impl Refs {
    /// Of every block in `page`, without the page itself.
    pub(crate) fn of(page: &Node) -> Self {
        let mut all = Vec::new();
        ids(page, &mut all);
        // From the last letter to the first, so that names with the same end
        // stand side by side.
        let mut turned: Vec<(Vec<char>, &str)> = all
            .into_iter()
            .map(|id| (id.to_lowercase().chars().rev().collect(), id))
            .collect();
        turned.sort();
        let shared = |a: &[char], b: &[char]| a.iter().zip(b).take_while(|(a, b)| a == b).count();
        let mut short = HashMap::with_capacity(turned.len());
        for (at, (name, id)) in turned.iter().enumerate() {
            let before = at.checked_sub(1).map(|at| &turned[at].0);
            let after = turned.get(at + 1).map(|(name, _)| name);
            let same = [before, after].into_iter().flatten();
            let same = same.map(|other| shared(name, other)).max().unwrap_or(0);
            let length = SHORT.max(same + 1).min(name.len());
            short.insert((*id).to_owned(), name[..length].iter().rev().collect());
        }
        Self { short }
    }

    pub(crate) fn short<'a>(&'a self, id: &'a str) -> &'a str {
        self.short.get(id).map_or(id, String::as_str)
    }

    /// Case does not matter, and a longer end of the id is fine as well.
    pub(crate) fn find(&self, name: &str) -> Found {
        let name = name.trim_matches(['[', ']', '#']).to_lowercase();
        let ends = |id: &&String| {
            let id = id.to_lowercase();
            id == name || (name.chars().count() >= SHORT && id.ends_with(&name))
        };
        let mut found: Vec<&String> = self.short.keys().filter(ends).collect();
        found.sort();
        match found[..] {
            [] => Found::None,
            [one] => Found::One(one.clone()),
            _ => Found::Several(found.iter().map(|id| self.short(id).to_owned()).collect()),
        }
    }

    pub(crate) fn names(&self) -> impl Iterator<Item = &str> {
        self.short.values().map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn page(ids: &[&str]) -> Node {
        let children: Vec<_> = ids
            .iter()
            .map(|id| json!({ "id": id, "kind": "text" }))
            .collect();
        serde_json::from_value(json!({ "id": "page", "kind": "page", "children": children }))
            .unwrap()
    }

    #[test]
    fn a_name_is_as_long_as_it_takes_and_leads_back() {
        let ids = [
            "01HSTVD10AAAAAAAAAAAAAW27E",
            "01HSTVD10AAAAAAAAAAAABW27E",
            "hero",
            "x",
        ];
        let refs = Refs::of(&page(&ids));
        assert_eq!(refs.short(ids[0]), "aw27e");
        assert_eq!(refs.short(ids[2]), "hero");
        assert_eq!(refs.short(ids[3]), "x");
        for id in ids {
            let short = refs.short(id).to_owned();
            assert_eq!(refs.find(&short), Found::One(id.to_owned()));
        }
        assert_eq!(refs.find("[AW27E]"), Found::One(ids[0].to_owned()));
        assert_eq!(refs.find("nope"), Found::None);
        let several = ["aw27e", "bw27e"].map(str::to_owned).to_vec();
        assert_eq!(refs.find("w27e"), Found::Several(several));
        // Three letters could be anything.
        assert_eq!(refs.find("ero"), Found::None);
    }
}
