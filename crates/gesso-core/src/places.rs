//! Which locations something is for: all of them, all except some, or only
//! some, by name or by group.
//!
//! [`Where::has`] is the only place that decides it. A group is a value that
//! locations have in common, so what is said for a group, or for all except a
//! few, also holds for a location that opens later.

use crate::values::{self, Reads};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeSet;

/// Most groups and locations that can be named at once.
pub const MAX_NAMED: usize = 10_000;
/// Longest name of a group, with its field.
const MAX_GROUP: usize = 200;
/// Fields of a location whose values are groups.
pub const GROUP_FIELDS: [&str; 2] = ["region", "groups"];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum How {
    #[default]
    All,
    Except,
    Only,
}

/// `{"how":"except","groups":["region:texas"],"places":["<id>"]}`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Where {
    pub how: How,
    /// `<field>:<value>`, in lower case.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub groups: BTreeSet<String>,
    /// Ids of locations.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub places: BTreeSet<String>,
}

/// A location, as far as [`Where`] looks at it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Spot {
    pub id: String,
    pub groups: Vec<String>,
}

impl Spot {
    /// `data` are the values of the entry.
    #[must_use]
    pub fn of(id: &str, data: &Map<String, Value>) -> Self {
        let mut groups = Vec::new();
        for field in GROUP_FIELDS {
            let mut add =
                |value: &Value| groups.extend(value.as_str().and_then(|v| group(field, v)));
            match data.get(field) {
                Some(Value::Array(rows)) => rows.iter().for_each(|row| {
                    add(row.get("name").unwrap_or(row));
                }),
                Some(value) => add(value),
                None => {}
            }
        }
        Self {
            id: id.to_owned(),
            groups,
        }
    }
}

/// The group of all locations with this value in this field.
#[must_use]
pub fn group(field: &str, value: &str) -> Option<String> {
    let words: Vec<&str> = value.split_whitespace().collect();
    let name = format!("{field}:{}", words.join(" ").to_lowercase());
    (!words.is_empty() && name.len() <= MAX_GROUP).then_some(name)
}

impl Where {
    /// Only this location.
    #[must_use]
    pub fn only(place: &str) -> Self {
        Self {
            how: How::Only,
            places: [place.to_owned()].into(),
            groups: BTreeSet::new(),
        }
    }

    #[must_use]
    pub fn has(&self, place: &Spot) -> bool {
        let named = || {
            self.places.contains(&place.id) || place.groups.iter().any(|g| self.groups.contains(g))
        };
        match self.how {
            How::All => true,
            How::Except => !named(),
            How::Only => named(),
        }
    }

    /// Nobody: what is prepared, or what each location turns on itself.
    #[must_use]
    pub fn is_nobody(&self) -> bool {
        self.how == How::Only && self.places.is_empty() && self.groups.is_empty()
    }

    /// Whether somebody can mean this. "Only" and "except" name something.
    #[must_use]
    pub fn is_said(&self) -> bool {
        let named = self.groups.len() + self.places.len();
        let clean = |g: &String| {
            g.len() <= MAX_GROUP
                && !g.chars().any(char::is_control)
                && g.split_once(':').is_some_and(|(field, value)| {
                    GROUP_FIELDS.contains(&field) && !value.is_empty()
                })
        };
        let known = |id: &String| crate::content::validate_id(id).is_ok();
        (match self.how {
            How::All => named == 0,
            How::Except | How::Only => (1..=MAX_NAMED).contains(&named),
        }) && self.groups.iter().all(clean)
            && self.places.iter().all(known)
    }
}

/// Whether a property holds a [`Where`] that somebody can mean.
#[must_use]
pub fn is_where(value: &Value) -> bool {
    Where::deserialize(value).is_ok_and(|at| at.is_said())
}

/// The names in curly brackets in a text: `Call {phone}` has `phone`.
pub fn names(text: &str) -> impl Iterator<Item = &str> {
    pieces(text).filter_map(|piece| match piece {
        Piece::Name(name) => Some(name),
        Piece::Text(_) => None,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Piece<'t> {
    Text(&'t str),
    Name(&'t str),
}

/// A text, cut where it names a value.
pub fn pieces(text: &str) -> impl Iterator<Item = Piece<'_>> {
    let mut rest = text;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let (at, name) = next_name(rest).unwrap_or((rest.len(), ""));
        if at > 0 {
            let (text, more) = rest.split_at(at);
            rest = more;
            return Some(Piece::Text(text));
        }
        rest = &rest[name.len() + 2..];
        Some(Piece::Name(name))
    })
}

fn next_name(text: &str) -> Option<(usize, &str)> {
    let mut from = 0;
    while let Some(open) = text[from..].find('{') {
        let open = from + open;
        let inside = &text[open + 1..];
        let name = inside.find('}').map(|end| &inside[..end]);
        let is_name = |name: &&str| {
            (1..=64).contains(&name.len())
                && name.starts_with(|c: char| c.is_ascii_lowercase())
                && name
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        };
        if let Some(name) = name.filter(is_name) {
            return Some((open, name));
        }
        from = open + 1;
    }
    None
}

/// `text` with the values in place. `Err` has the names nobody has a value for.
///
/// # Errors
///
/// When a value is missing, with its name.
pub fn filled(text: &str, value: impl Fn(&str) -> Option<String>) -> Result<String, Vec<String>> {
    filled_as(text, Reads::Plain, value)
}

/// The same for HTML or for the address of a link.
///
/// # Errors
///
/// When a value is missing, with its name.
pub fn filled_as(
    text: &str,
    reads: Reads,
    value: impl Fn(&str) -> Option<String>,
) -> Result<String, Vec<String>> {
    let mut out = String::with_capacity(text.len());
    let mut missing = Vec::new();
    for piece in pieces(text) {
        match piece {
            Piece::Text(text) => out.push_str(text),
            Piece::Name(name) => match value(name).filter(|v| !v.trim().is_empty()) {
                // Somebody who gives the name back wants it to stay.
                Some(same)
                    if same.strip_prefix('{').and_then(|s| s.strip_suffix('}')) == Some(name) =>
                {
                    out.push_str(&same);
                }
                Some(value) => values::put(&mut out, &value, reads),
                None => missing.push(name.to_owned()),
            },
        }
    }
    match missing.is_empty() {
        true => Ok(out),
        false => Err(missing),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn spot(id: &str, data: Value) -> Spot {
        Spot::of(id, data.as_object().unwrap())
    }

    fn at(raw: Value) -> Where {
        serde_json::from_value(raw).unwrap()
    }

    #[test]
    fn everybody_except_holds_for_a_location_that_opens_later() {
        let texas = json!({ "region": " Texas ", "groups": [{ "name": "With  drive-through" }] });
        let (austin, later) = (spot("austin", texas.clone()), spot("later", texas));
        let boston = spot("boston", json!({ "region": "Massachusetts" }));
        let not_austin = at(json!({ "how": "except", "places": ["austin"] }));
        assert!(!not_austin.has(&austin) && not_austin.has(&later) && not_austin.has(&boston));
        let texas = at(json!({ "how": "only", "groups": ["region:texas"] }));
        assert!(texas.has(&austin) && texas.has(&later) && !texas.has(&boston));
        let no_cars = at(json!({ "how": "except", "groups": ["groups:with drive-through"] }));
        assert!(!no_cars.has(&austin) && no_cars.has(&boston));
        assert!(Where::default().has(&boston));
    }

    #[test]
    fn nobody_says_only_without_a_name() {
        for (raw, fine) in [
            (json!({ "how": "all" }), true),
            (json!({ "how": "all", "places": ["a"] }), false),
            (json!({ "how": "only" }), false),
            (json!({ "how": "except", "groups": ["region:texas"] }), true),
            (json!({ "how": "only", "groups": ["phone:1"] }), false),
            (json!({ "how": "only", "places": [""] }), false),
            (json!({ "how": "some" }), false),
            (json!({ "how": "all", "more": 1 }), false),
        ] {
            assert_eq!(is_where(&raw), fine, "{raw}");
        }
    }

    #[test]
    fn a_text_gets_its_values_or_says_which_are_missing() {
        let value = |name: &str| match name {
            "town" => Some("Austin".to_owned()),
            "phone" => Some("  ".to_owned()),
            _ => None,
        };
        assert_eq!(
            filled("Visit us in {town}!", value).unwrap(),
            "Visit us in Austin!"
        );
        let same = "a { b } {Town} {} {town";
        assert_eq!(filled(same, value).unwrap(), same);
        assert_eq!(
            filled("{town}{phone}{hours}", value).unwrap_err(),
            ["phone", "hours"]
        );
        assert_eq!(names("{a}{b} {a}").collect::<Vec<_>>(), ["a", "b", "a"]);
    }
}
