//! Facts of a location in shared texts: "Visit us in {city}".
//!
//! A `{key}` that is not among the values stays as it is. One without a value
//! is never filled in: whoever publishes asks [`missing`] first.

use crate::blocks::{self, PropType};
use crate::changes::Node;
use crate::content::{Field, FieldType};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_KEY: usize = 40;
pub const MAX_VALUE: usize = 500;

/// Those that every network starts with, in the order of a form.
pub const STANDARD: [&str; 10] = [
    "name", "street", "city", "region", "postcode", "country", "phone", "email", "hours", "website",
];

/// By key. An empty text is a value that nobody has given yet.
pub type Values = BTreeMap<String, String>;

/// How a text is read, which decides how a value is written into it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reads {
    Plain,
    Html,
    Link,
}

#[must_use]
pub fn is_key(key: &str) -> bool {
    (1..=MAX_KEY).contains(&key.len())
        && key
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// The keys in a text and where each stands, with its braces.
fn found(text: &str) -> impl Iterator<Item = (usize, &str)> {
    text.match_indices('{').filter_map(move |(at, _)| {
        let rest = &text[at + 1..];
        let end = rest.find('}').filter(|end| *end <= MAX_KEY)?;
        Some((at, &rest[..end])).filter(|(_, key)| is_key(key))
    })
}

/// Every key that stands in a text, known or not.
pub fn keys_in(text: &str) -> impl Iterator<Item = &str> {
    found(text).map(|(_, key)| key)
}

/// The text with its values, or `None` when none stands in it. A key without a
/// value stays, so it can still be found.
#[must_use]
pub fn fill(text: &str, reads: Reads, values: &Values) -> Option<String> {
    let mut out = String::new();
    let mut from = 0;
    for (at, key) in found(text) {
        let Some(value) = values.get(key).filter(|value| !value.is_empty()) else {
            continue;
        };
        let before = &text[from..at];
        out.push_str(before);
        put(&mut out, value, reads);
        from = at + key.len() + 2;
    }
    (from > 0).then(|| {
        out.push_str(&text[from..]);
        out
    })
}

/// Write `value` behind what is there already.
pub(crate) fn put(out: &mut String, value: &str, reads: Reads) {
    let link = match reads {
        Reads::Plain => None,
        Reads::Link => Some(out.as_str()),
        // Within the quotes of an address.
        Reads::Html => out
            .rfind("href=\"")
            .map(|at| &out[at + 6..])
            .filter(|open| !open.contains('"')),
    };
    if let Some(link) = link {
        if let Some(country) = link.strip_prefix("tel:").map(str::len) {
            // `tel:+1{phone}`, for numbers that are written without it.
            if value.trim().starts_with('+') {
                out.truncate(out.len() - country);
            }
            let digits = value.trim().char_indices();
            out.extend(
                digits
                    .filter(|(at, c)| c.is_ascii_digit() || (*at == 0 && *c == '+'))
                    .map(|(_, c)| c),
            );
        } else if link.is_empty() || link.starts_with("mailto:") {
            // The whole address, or the mailbox.
            out.extend(value.trim().chars().filter(|c| !"\"<> ".contains(*c)));
        } else {
            for byte in value.bytes() {
                match byte {
                    b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                        out.push(char::from(byte));
                    }
                    _ => out.push_str(&format!("%{byte:02X}")),
                }
            }
        }
        return;
    }
    if reads != Reads::Html {
        return out.push_str(value);
    }
    for c in value.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
}

/// The keys of a text that are known and have no value yet.
pub fn missing<'a>(text: &'a str, values: &'a Values) -> impl Iterator<Item = &'a str> {
    keys_in(text).filter(|key| values.get(*key).is_some_and(String::is_empty))
}

/// What happens to every text of a thing: it is filled in, or only looked at.
pub struct Filler<'a> {
    values: &'a Values,
    pub missing: BTreeSet<String>,
    /// Keys that stand in it, with a value or without.
    pub used: BTreeSet<String>,
}

impl<'a> Filler<'a> {
    #[must_use]
    pub fn new(values: &'a Values) -> Self {
        Self {
            values,
            missing: BTreeSet::new(),
            used: BTreeSet::new(),
        }
    }

    pub fn text(&mut self, text: &mut String, reads: Reads) {
        if !text.contains('{') {
            return;
        }
        for key in keys_in(text).filter(|key| self.values.contains_key(*key)) {
            self.used.insert(key.to_owned());
        }
        self.missing
            .extend(missing(text, self.values).map(str::to_owned));
        if let Some(filled) = fill(text, reads, self.values) {
            *text = filled;
        }
    }

    /// The texts of a document that is no page.
    pub fn json(&mut self, value: &mut Value) {
        self.value(value, Reads::Plain);
    }

    fn value(&mut self, value: &mut Value, reads: Reads) {
        match value {
            Value::String(text) => {
                let html = reads == Reads::Plain && text.contains('<');
                self.text(text, if html { Reads::Html } else { reads });
            }
            Value::Array(all) => all.iter_mut().for_each(|one| self.value(one, reads)),
            Value::Object(all) => {
                for (key, one) in all {
                    let link = key == "href" || key == "url";
                    self.value(one, if link { Reads::Link } else { reads });
                }
            }
            _ => {}
        }
    }

    /// The texts and links of a block and of those in it.
    pub fn block(&mut self, node: &mut Node) {
        let rich = node.props.get("rich") == Some(&Value::Bool(true));
        for (key, value) in &mut node.props {
            let reads = match blocks::prop(&node.kind, key).map(|prop| prop.kind) {
                Some(PropType::Text) if rich => Reads::Html,
                Some(PropType::Url) => Reads::Link,
                _ => Reads::Plain,
            };
            self.value(value, reads);
        }
        for child in &mut node.children {
            self.block(child);
        }
    }

    /// Settings for search results.
    pub fn seo(&mut self, seo: &mut Map<String, Value>) {
        for (_, value) in seo {
            self.value(value, Reads::Plain);
        }
    }

    /// The values of an entry.
    pub fn data(&mut self, fields: &[Field], data: &mut Map<String, Value>) {
        for field in fields {
            let reads = match field.field_type {
                FieldType::RichText => Reads::Html,
                FieldType::Url => Reads::Link,
                _ => Reads::Plain,
            };
            if let Some(value) = data.get_mut(&field.key) {
                self.value(value, reads);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn values() -> Values {
        [
            ("city", "Austin & more"),
            ("phone", "+1 (512) 555-0100"),
            ("email", "hi@austin.test"),
            ("hours", ""),
        ]
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .into()
    }

    #[test]
    fn fills_what_is_known_and_leaves_the_rest() {
        let all = values();
        let plain = |text| fill(text, Reads::Plain, &all);
        assert_eq!(
            plain("Visit us in {city}, call {phone}").as_deref(),
            Some("Visit us in Austin & more, call +1 (512) 555-0100")
        );
        assert_eq!(plain("Open {hours}. {unknown} {City} { city }"), None);
        assert_eq!(plain("{ {city}} {"), Some("{ Austin & more} {".into()));
        assert_eq!(
            missing("{hours} {city} {nothing}", &all).collect::<Vec<_>>(),
            ["hours"]
        );
    }

    #[test]
    fn writes_a_value_as_the_place_needs_it() {
        let all = values();
        let link = |text| fill(text, Reads::Link, &all).unwrap();
        assert_eq!(link("tel:{phone}"), "tel:+15125550100");
        assert_eq!(link("tel:+49{phone}"), "tel:+15125550100");
        assert_eq!(link("mailto:{email}"), "mailto:hi@austin.test");
        assert_eq!(
            link("https://maps.test/?q={city}"),
            "https://maps.test/?q=Austin%20%26%20more"
        );
        let html = r#"<p><a href="tel:{phone}">{phone}</a> {city}</p>"#;
        assert_eq!(
            fill(html, Reads::Html, &all).unwrap(),
            r#"<p><a href="tel:+15125550100">+1 (512) 555-0100</a> Austin &amp; more</p>"#
        );
    }

    #[test]
    fn a_value_cannot_bring_markup() {
        let bad: Values = [("city".to_owned(), "<img src=x onerror=1>\"".to_owned())].into();
        let html = fill("<p>{city}</p>", Reads::Html, &bad).unwrap();
        assert_eq!(html, "<p>&lt;img src=x onerror=1&gt;&quot;</p>");
        let link = fill(r#"<a href="{city}">x</a>"#, Reads::Html, &bad).unwrap();
        assert_eq!(link, r#"<a href="imgsrc=xonerror=1">x</a>"#);
    }

    #[test]
    fn fills_blocks_and_entries_and_names_what_is_missing() {
        let all = values();
        let mut filler = Filler::new(&all);
        let mut node: Node = serde_json::from_value(json!({
            "id": "a", "kind": "section", "children": [
                {"id": "b", "kind": "heading", "props": {"text": "Bakery {city}"}},
                {"id": "c", "kind": "button", "props": {"label": "Call", "href": "tel:{phone}"}},
                {"id": "d", "kind": "text", "props": {"text": "<p>{hours}</p>", "rich": true}},
            ]
        }))
        .unwrap();
        filler.block(&mut node);
        assert_eq!(node.children[0].props["text"], "Bakery Austin & more");
        assert_eq!(node.children[1].props["href"], "tel:+15125550100");
        assert_eq!(node.children[2].props["text"], "<p>{hours}</p>");
        let missing: Vec<_> = filler.missing.iter().collect();
        assert_eq!(missing, ["hours"]);
        let mut data = json!({"title": "In {city}"}).as_object().unwrap().clone();
        let title = Field {
            key: "title".into(),
            ..Field::default()
        };
        filler.data(&[title], &mut data);
        assert_eq!(data["title"], "In Austin & more");
    }
}
