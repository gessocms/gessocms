//! What an import could not take over as it was, grouped so that a thousand
//! uses of one plugin are one line with a list of articles behind it.

use serde::Serialize;
use std::collections::BTreeMap;

/// Items listed per note; the count goes on.
const MAX_ITEMS: usize = 500;
/// Different names per kind. The rest shares one line.
const MAX_NAMES: usize = 500;
const MAX_NAME_CHARS: usize = 80;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteKind {
    /// A plugin's or theme's `[shortcode]`, include or component.
    Shortcode,
    /// A block or card with no equivalent.
    Block,
    /// HTML that rich text cannot hold.
    Element,
    /// CSS the design tools do not know.
    Style,
    /// Video, audio or a post from a service that cannot be embedded.
    Embed,
    /// A kind of content that has no place here, such as plugin settings.
    ContentType,
    Field,
    /// Was public, private or scheduled and comes in as a draft.
    Visibility,
    /// An old address the new site cannot answer.
    Address,
    Media,
    Comments,
    /// A link or relation to something the export does not have.
    Reference,
    /// A line of the old page that the new one does not say.
    Words,
    /// The file itself: encoding, cut-off rows, limits.
    File,
}

/// One item in the source.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Origin {
    /// Collection key, or empty for pages and the file as a whole.
    pub collection: String,
    /// [`super::BundleItem::id`].
    pub id: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Note {
    pub kind: NoteKind,
    /// The shortcode, block, element, host, …
    pub name: String,
    /// What happened to it, in one sentence.
    pub detail: String,
    /// How often it occurs, also beyond the listed items.
    pub count: usize,
    pub items: Vec<Origin>,
}

#[derive(Debug, Default)]
pub struct Notes {
    map: BTreeMap<(NoteKind, String), Note>,
    names: BTreeMap<NoteKind, usize>,
}

impl Notes {
    pub fn add(&mut self, kind: NoteKind, name: &str, detail: &str, item: Option<&Origin>) {
        self.add_many(kind, name, detail, item, 1);
    }

    pub fn add_many(
        &mut self,
        kind: NoteKind,
        name: &str,
        detail: &str,
        item: Option<&Origin>,
        count: usize,
    ) {
        let mut name: String = name.chars().take(MAX_NAME_CHARS).collect();
        if !self.map.contains_key(&(kind, name.clone())) {
            let names = self.names.entry(kind).or_default();
            if *names >= MAX_NAMES {
                name = "…".into();
            }
            *names += 1;
        }
        let note = self
            .map
            .entry((kind, name.clone()))
            .or_insert_with(|| Note {
                kind,
                name,
                detail: detail.to_owned(),
                count: 0,
                items: Vec::new(),
            });
        note.count += count;
        if let Some(item) = item {
            // One article often repeats a shortcode; it is still one article.
            if note.items.len() < MAX_ITEMS && note.items.last() != Some(item) {
                note.items.push(item.clone());
            }
        }
    }

    pub fn finish(self) -> Vec<Note> {
        self.map
            .into_values()
            .map(|mut n| {
                n.items.sort();
                n.items.dedup();
                n
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn origin(id: usize) -> Origin {
        Origin {
            collection: "posts".into(),
            id: id.to_string(),
            title: format!("Post {id}"),
        }
    }

    #[test]
    fn repeats_are_counted_and_listed_once_per_item() {
        let mut notes = Notes::default();
        for id in [2, 2, 1, 2] {
            notes.add(NoteKind::Shortcode, "form", "Removed.", Some(&origin(id)));
        }
        let notes = notes.finish();
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].count, 4);
        assert_eq!(notes[0].items, [origin(1), origin(2)]);
    }

    #[test]
    fn hostile_input_cannot_grow_the_list_without_end() {
        let mut notes = Notes::default();
        for n in 0..5_000 {
            let name = format!("{n}{}", "x".repeat(500));
            notes.add(NoteKind::Element, &name, "", Some(&origin(n)));
            notes.add(NoteKind::Shortcode, "same", "", Some(&origin(n)));
        }
        let notes = notes.finish();
        assert!(notes.len() <= MAX_NAMES + 2);
        assert!(notes.iter().all(|n| n.items.len() <= MAX_ITEMS));
        assert_eq!(notes.iter().map(|n| n.count).sum::<usize>(), 10_000);
        assert!(notes
            .iter()
            .all(|n| n.name.chars().count() <= MAX_NAME_CHARS));
    }
}
