//! What one location wrote itself, and what head office changes for many.
//!
//! What a location wrote is kept in its entry, in the field [`PARTS`]. So its
//! history, its approval and its way online are those of the entry.

use crate::changes::{looks_like_href, looks_like_img};
use crate::content::{validate_id, validate_path};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

/// The field of a location with its [`Parts`].
pub const PARTS: &str = "parts";
const MAX_SECTIONS: usize = 100;
const MAX_PAGES: usize = 20;
const MAX_OWN: usize = 500;
const MAX_LINE: usize = 300;
const MAX_WORDS: usize = 20_000;

/// What of a block a location can say in its own words.
pub const OWN_KEYS: [&str; 5] = ["text", "label", "href", "src", "alt"];

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Parts {
    /// By the id of a block in a part that is free to change.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub own: BTreeMap<String, BTreeMap<String, String>>,
    /// In their order, at the places where locations may add something.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub added: Vec<Section>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pages: Vec<OwnPage>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Text,
    Picture,
    /// A picture beside a text.
    Both,
    Button,
    /// A short text in a frame.
    Notice,
}

/// A section in the design of the site. Somebody fills in words and a picture,
/// and nothing about how it looks.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Section {
    pub id: String,
    /// Id of the block where locations may add something.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub at: String,
    pub kind: Kind,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// Plain text. An empty line begins a paragraph.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub src: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub alt: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub label: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub href: String,
}

/// A page below that of the location.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OwnPage {
    pub slug: String,
    pub title: String,
    pub sections: Vec<Section>,
}

impl Section {
    /// Whether a visitor finds something in it.
    #[must_use]
    pub fn says(&self) -> bool {
        let link = !self.href.is_empty() && !self.label.trim().is_empty();
        match self.kind {
            Kind::Button => link,
            Kind::Picture => !self.src.is_empty(),
            _ => {
                [&self.title, &self.text]
                    .iter()
                    .any(|text| !text.trim().is_empty())
                    || !self.src.is_empty()
                    || link
            }
        }
    }

    /// # Errors
    ///
    /// In words, when it cannot be stored.
    pub fn check(&self) -> Result<(), &'static str> {
        validate_id(&self.id).map_err(|_| "This section has no id.")?;
        let lines = [&self.title, &self.alt, &self.label];
        if lines.iter().any(|line| line.chars().count() > MAX_LINE) {
            return Err("This line is too long.");
        }
        if self.text.len() > MAX_WORDS {
            return Err("This text is too long.");
        }
        if !self.src.is_empty() && !looks_like_img(&self.src) {
            return Err("Choose a picture from the library.");
        }
        if !self.href.is_empty() && !looks_like_href(&self.href) {
            return Err(
                "Enter a page of this site, a web address, a mail address or a phone number.",
            );
        }
        Ok(())
    }
}

impl Parts {
    /// Of a stored entry. What cannot be read counts as nothing.
    #[must_use]
    pub fn of(data: &Map<String, Value>) -> Self {
        let stored = data.get(PARTS).filter(|value| value.is_object());
        stored
            .and_then(|value| Self::deserialize(value).ok())
            .unwrap_or_default()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// # Errors
    ///
    /// In words, when it cannot be stored.
    pub fn check(&self) -> Result<(), &'static str> {
        if self.own.len() > MAX_OWN
            || self.added.len() > MAX_SECTIONS
            || self.pages.len() > MAX_PAGES
            || self.pages.iter().any(|p| p.sections.len() > MAX_SECTIONS)
        {
            return Err("This is more than one location can have.");
        }
        for (id, values) in &self.own {
            validate_id(id).map_err(|_| "This part of the page does not exist.")?;
            for (key, value) in values {
                let fine = match key.as_str() {
                    "text" => value.len() <= MAX_WORDS,
                    "label" | "alt" => value.chars().count() <= MAX_LINE,
                    "href" => looks_like_href(value),
                    "src" => looks_like_img(value),
                    _ => false,
                };
                if !fine {
                    return Err("This text, link or picture cannot be used here.");
                }
            }
        }
        let mut slugs = BTreeSet::new();
        for page in &self.pages {
            if page.title.trim().is_empty() || page.title.chars().count() > MAX_LINE {
                return Err("Give the page a name.");
            }
            if page.slug.contains('/') || validate_path(&page.slug, false).is_err() {
                return Err("The address may have small letters, digits and hyphens.");
            }
            if !slugs.insert(&page.slug) {
                return Err("Another page of this location has that address.");
            }
        }
        if self
            .added
            .iter()
            .any(|section| validate_id(&section.at).is_err())
        {
            return Err("This place on the page does not exist.");
        }
        let all = self.added.iter();
        let mut all = all.chain(self.pages.iter().flat_map(|page| &page.sections));
        all.try_for_each(Section::check)
    }
}

/// What happens to a location that has a value of its own.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// It keeps it.
    #[default]
    Keep,
    Replace,
    /// It has both. For fields with several lines.
    Add,
}

/// One change for many locations.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "does", rename_all = "lowercase", deny_unknown_fields)]
pub enum Act {
    /// A field of the locations has this value.
    Field {
        field: String,
        value: Value,
        #[serde(default)]
        mode: Mode,
    },
    /// A service or an offer has this price there.
    Price {
        entry: String,
        price: String,
        #[serde(default)]
        mode: Mode,
    },
    /// A section stands where locations may add something.
    Section { section: Section },
    /// These blocks say the same everywhere, whatever a location wrote there.
    Same { blocks: BTreeSet<String> },
}

/// Whether a stored value says nothing.
#[must_use]
pub fn is_blank(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => true,
        Some(Value::String(text)) => text.trim().is_empty(),
        Some(Value::Array(list)) => list.is_empty(),
        Some(_) => false,
    }
}

/// Put the value of a [`Act::Field`] into the values of a location.
pub fn put(data: &mut Map<String, Value>, field: &str, value: &Value, mode: Mode) {
    let own = !is_blank(data.get(field));
    match (mode, data.get_mut(field), value) {
        (Mode::Add, Some(Value::Array(lines)), Value::Array(more)) => {
            lines.extend(more.iter().cloned());
        }
        (Mode::Add | Mode::Keep, _, _) if own => {}
        _ => {
            data.insert(field.to_owned(), value.clone());
        }
    }
}

/// Whether a change holds now, on a clock that shows `local`
/// (`2027-01-31T09:00:00`).
#[must_use]
pub fn is_on(local: &str, starts: Option<&str>, ends: Option<&str>) -> bool {
    starts.is_none_or(|starts| starts <= local) && ends.is_none_or(|ends| local < ends)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const A: &str = "01HSTVD10AAAAAAAAAAAAAAAAA";

    #[test]
    fn an_own_value_stays_unless_it_is_replaced() {
        let start =
            json!({ "phone": "1", "special_hours": [{ "from": "2027-05-01" }], "email": " " });
        let after = |field: &str, value: Value, mode| {
            let mut data = start.as_object().unwrap().clone();
            put(&mut data, field, &value, mode);
            data[field].clone()
        };
        assert_eq!(after("phone", json!("2"), Mode::Keep), "1");
        assert_eq!(after("phone", json!("2"), Mode::Replace), "2");
        assert_eq!(after("email", json!("a@b.c"), Mode::Keep), "a@b.c");
        let more = json!([{ "from": "2027-12-25" }]);
        let both = after("special_hours", more.clone(), Mode::Add);
        assert_eq!(
            both,
            json!([{ "from": "2027-05-01" }, { "from": "2027-12-25" }])
        );
        assert_eq!(after("hours", more.clone(), Mode::Add), more);
    }

    #[test]
    fn a_change_begins_and_ends_on_the_clocks_of_the_location() {
        let (from, to) = (Some("2027-01-31T09:00"), Some("2027-02-01T00:00"));
        assert!(!is_on("2027-01-31T08:59:59", from, to));
        assert!(is_on("2027-01-31T09:00:00", from, to));
        assert!(is_on("2027-01-31T23:59:59", from, to));
        assert!(!is_on("2027-02-01T00:00:00", from, to));
        assert!(
            is_on("2027-02-01T00:00:00", from, None) && is_on("1990-01-01T00:00:00", None, None)
        );
    }

    #[test]
    fn a_location_fills_in_words_and_no_code() {
        let parts = |raw: Value| serde_json::from_value::<Parts>(raw);
        let fine = parts(json!({
            "own": { A: { "text": "Hello", "href": "/x" } },
            "added": [{ "id": A, "at": A, "kind": "both", "title": "Team", "src": "" }],
            "pages": [{ "slug": "team", "title": "Our team", "sections": [{ "id": A }] }],
        }));
        assert_eq!(fine.unwrap().check(), Ok(()));
        for wrong in [
            json!({ "own": { A: { "href": "javascript:alert(1)" } } }),
            json!({ "own": { A: { "style": "color:red" } } }),
            json!({ "added": [{ "id": A, "kind": "text" }] }),
            json!({ "added": [{ "id": A, "at": A, "src": "https://x.test/\"onload" }] }),
            json!({ "pages": [{ "slug": "a/b", "title": "X", "sections": [] }] }),
            json!({ "pages": [{ "slug": "a", "title": "X" }, { "slug": "a", "title": "Y" }] }),
        ] {
            assert!(parts(wrong.clone()).unwrap().check().is_err(), "{wrong}");
        }
        assert!(parts(json!({ "html": "<b>" })).is_err());
        assert!(Parts::of(json!({ "parts": "x" }).as_object().unwrap()).is_empty());
    }

    #[test]
    fn a_section_without_words_is_not_shown() {
        let of = |raw: Value| serde_json::from_value::<Section>(raw).unwrap().says();
        assert!(!of(json!({ "kind": "text", "text": "  " })) && of(json!({ "title": "x" })));
        assert!(!of(json!({ "kind": "button", "label": "x" })));
        assert!(!of(json!({ "kind": "picture", "title": "x" })));
        assert!(of(json!({ "kind": "picture", "src": "/media/x.webp" })));
    }
}
