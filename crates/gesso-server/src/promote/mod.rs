//! From one installation of a site to another: from the one where something is
//! tried out to the one that visitors see.
//!
//! `gesso promote` ([`crate::cli`]) asks both for a list of what they have
//! ([`Manifest`]), compares the two, and sends what is different. The other
//! side ([`routes`]) puts all of it into drafts and one release, in one
//! transaction. A thing is written down as the brand network does it
//! ([`crate::brand::thing`]): with its ids, and without anything that belongs to
//! the installation.

pub(crate) mod routes;
#[cfg(test)]
mod tests;

use crate::brand::thing::{shared_seo, What, Written};
use gesso_core::changes::Node;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

/// Rises when an older Gesso could misunderstand what a newer one sends.
pub(crate) const FORMAT: u8 = 1;

/// The parts of the look that are the menu. Everything else of what can be
/// shared is the design.
pub(crate) const MENU: &[&str] = &["links", "languages"];

/// What one installation has.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Manifest {
    pub format: u8,
    pub version: String,
    pub site: String,
    pub things: Vec<Line>,
    /// Menu and design as they are online. Head code, analytics and what a web
    /// font became here are not in it.
    pub look: Map<String, Value>,
    /// Files that came from another installation, by the id they have there.
    #[serde(default)]
    pub files: BTreeMap<String, String>,
    /// Slugs of the content types.
    pub collections: BTreeSet<String>,
}

/// A page, a shared part, the page of a content type, or a form.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Line {
    pub kind: String,
    pub id: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slug: Option<String>,
    /// Slug of the content type that a layout is for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub of: Option<String>,
    /// Name for the content of the draft.
    pub draft: String,
    /// The same for what visitors see. `None` when they see nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub live: Option<String>,
    pub revision: i64,
    /// The release that has it already.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release: Option<String>,
}

impl Line {
    /// What people call it, and how they choose it.
    pub(crate) fn name(&self) -> String {
        match (self.kind.as_str(), &self.slug, &self.of) {
            ("page", Some(slug), _) if slug.is_empty() => "pages/index".to_owned(),
            ("page", Some(slug), _) => format!("pages/{slug}"),
            ("layout", _, Some(of)) => format!("layouts/{of}: {}", self.title),
            (kind, ..) => format!("{kind}s/{}", self.title),
        }
    }
}

/// One thing on its way.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Carried {
    pub thing: Written,
    /// Slug of the content type that a layout is for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub of: Option<String>,
    /// What it takes the place of. `None` for something new.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub over: Option<Over>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Over {
    pub id: String,
    /// The revision that somebody compared with.
    pub revision: i64,
}

/// A name for what a thing says. Its id is not in it, nor what every
/// installation has for itself, so the same page has the same name in both.
pub(crate) fn content(thing: &Written) -> String {
    let bare = |tree: &Node| {
        let mut tree = tree.clone();
        tree.id.clear();
        json!(tree)
    };
    let what = match &thing.what {
        What::Page { slug, seo, tree } => {
            // An empty setting is as good as none.
            let mut seo = shared_seo(seo);
            seo.retain(|_, value| *value != json!("") && *value != json!(false));
            json!({ "slug": slug, "seo": seo, "tree": bare(tree) })
        }
        What::Part { tree } => json!({ "tree": bare(tree) }),
        What::Layout { main, tree, .. } => json!({ "main": main, "tree": bare(tree) }),
        other => json!(other),
    };
    let text = json!([thing.title, what]).to_string();
    hex(&Sha256::digest(text))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The menu, or everything else, out of a look.
pub(crate) fn half(look: &Map<String, Value>, menu: bool) -> Map<String, Value> {
    let kept = look
        .iter()
        .filter(|(key, value)| MENU.contains(&key.as_str()) == menu && !value.is_null());
    kept.map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

/// `value` with other ids for its files.
pub(crate) fn renamed<T: Serialize + for<'de> Deserialize<'de>>(
    value: &T,
    files: &BTreeMap<String, String>,
) -> serde_json::Result<T> {
    let mut text = serde_json::to_string(value)?;
    for (theirs, ours) in files {
        if text.contains(theirs.as_str()) {
            text = text.replace(theirs.as_str(), ours);
        }
    }
    serde_json::from_str(&text)
}
