//! Blocks that an add-on brings, as a page holds them.
//!
//! A page has a block of kind `addon` with the name of the block it stands for
//! and what somebody wrote into it. Every value says what it is with the names
//! that the other blocks use: `text`, `href`, `src` with `alt`, `number`, or a
//! `list` of entries. So whoever looks for words, links or pictures on a page
//! finds them here without knowing the add-on. Which values a block takes is in
//! the file of the add-on, see `gesso-render/src/addon`.

use crate::changes::{looks_like_href, looks_like_img, Node};
use serde_json::{Map, Value};
use std::collections::BTreeSet;

pub const KIND: &str = "addon";
/// Name of the block, content, and look: the properties of such a block.
pub const BLOCK: &str = "block";
pub const FIELDS: &str = "fields";
pub const OPTIONS: &str = "options";

/// Fields of a block or of an entry.
pub const MAX_FIELDS: usize = 40;
/// Entries of a list.
pub const MAX_ENTRIES: usize = 100;
const MAX_ID: usize = 40;
const MAX_KEY: usize = 32;

/// An id of an add-on or of a block in it: `corner-shop`.
#[must_use]
pub fn is_id(id: &str) -> bool {
    let b = id.as_bytes();
    (2..=MAX_ID).contains(&b.len())
        && b[0].is_ascii_lowercase()
        && !id.ends_with('-')
        && !id.contains("--")
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
}

/// The id of a field. A template can say it, so it has no `-`.
#[must_use]
pub fn is_key(key: &str) -> bool {
    let b = key.as_bytes();
    (1..=MAX_KEY).contains(&b.len())
        && b[0].is_ascii_lowercase()
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'_')
}

/// The add-on and the block in `corner-shop/opening-hours`.
#[must_use]
pub fn split_name(name: &str) -> Option<(&str, &str)> {
    name.split_once('/')
        .filter(|(addon, block)| is_id(addon) && is_id(block))
}

/// The block that this one stands for.
#[must_use]
pub fn block_of(node: &Node) -> Option<&str> {
    let name = node.props.get(BLOCK).filter(|_| node.kind == KIND)?;
    name.as_str().filter(|name| split_name(name).is_some())
}

/// Names of the add-on blocks in `tree`.
pub fn used(tree: &Node, out: &mut BTreeSet<String>) {
    out.extend(block_of(tree).map(str::to_owned));
    tree.children.iter().for_each(|child| used(child, out));
}

/// Whether this has the form of what somebody wrote into such a block.
#[must_use]
pub fn is_fields(value: &Value) -> bool {
    let one = |value: &Value| {
        value.as_object().is_some_and(|value| {
            is_plain(value)
                || (value.len() == 1
                    && value
                        .get("list")
                        .and_then(Value::as_array)
                        .is_some_and(|all| {
                            all.len() <= MAX_ENTRIES
                                && all.iter().all(|entry| {
                                    is_map(entry, &|value| value.as_object().is_some_and(is_plain))
                                })
                        }))
        })
    };
    is_map(value, &one)
}

/// Whether this has the form of the look that somebody chose for it.
#[must_use]
pub fn is_options(value: &Value) -> bool {
    is_map(value, &|value| match value {
        Value::Bool(_) | Value::Number(_) => true,
        Value::String(id) => crate::blocks::is_name(id),
        _ => false,
    })
}

fn is_map(value: &Value, is_one: &dyn Fn(&Value) -> bool) -> bool {
    value.as_object().is_some_and(|all| {
        all.len() <= MAX_FIELDS && all.iter().all(|(key, value)| is_key(key) && is_one(value))
    })
}

/// A value that is not a list.
fn is_plain(value: &Map<String, Value>) -> bool {
    let text = |key: &str| value.get(key).and_then(Value::as_str);
    match value.len() {
        1 => {
            text("text").is_some()
                || text("href").is_some_and(looks_like_href)
                || text("src").is_some_and(looks_like_img)
                || value.get("number").is_some_and(Value::is_number)
        }
        2 => text("src").is_some_and(looks_like_img) && text("alt").is_some(),
        _ => false,
    }
}

/// Every word, link and picture in `fields`, as `text`, `href`, `src` or `alt`
/// and its value.
pub fn each<'a>(fields: &'a Value, visit: &mut dyn FnMut(&'a str, &'a str)) {
    for value in fields.as_object().into_iter().flat_map(Map::values) {
        for (key, value) in value.as_object().into_iter().flatten() {
            match value {
                Value::String(text) => visit(key, text),
                Value::Array(entries) => entries.iter().for_each(|entry| each(entry, visit)),
                _ => {}
            }
        }
    }
}

/// The same to change them. `None` leaves a value out of its field.
pub fn rewrite(fields: &mut Value, change: &mut dyn FnMut(&str, &str) -> Option<String>) {
    let Some(all) = fields.as_object_mut() else {
        return;
    };
    all.retain(|_, value| {
        let Some(value) = value.as_object_mut() else {
            return true;
        };
        value.retain(|key, value| match value {
            Value::String(text) => match change(key, text) {
                Some(new) => {
                    *text = new;
                    true
                }
                None => false,
            },
            Value::Array(entries) => {
                entries.iter_mut().for_each(|entry| rewrite(entry, change));
                true
            }
            _ => true,
        });
        // A description without its picture says nothing.
        !value.is_empty() && !(value.len() == 1 && value.contains_key("alt"))
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn hours() -> Value {
        json!({
            "title": {"text": "Opening hours"},
            "more": {"href": "/contact"},
            "photo": {"src": "/media/a.webp", "alt": "The door"},
            "price": {"number": 12.5},
            "days": {"list": [{"day": {"text": "Monday"}, "hours": {"text": "9 to 5"}}, {}]}
        })
    }

    #[test]
    fn a_value_says_what_it_is_and_nothing_else() {
        assert!(is_fields(&hours()));
        assert!(is_fields(&json!({})));
        let deep = json!({"a": {"list": [{"b": {"list": []}}]}});
        for bad in [
            json!([]),
            json!("x"),
            json!({"title": "Opening hours"}),
            json!({"title": {"text": "a", "href": "/b"}}),
            json!({"title": {"html": "<b>"}}),
            json!({"Title": {"text": "a"}}),
            json!({"go": {"href": "javascript:alert(1)"}}),
            json!({"photo": {"src": "javascript:alert(1)"}}),
            json!({"photo": {"alt": "The door"}}),
            deep,
        ] {
            assert!(!is_fields(&bad), "{bad}");
        }
        let many = vec![json!({}); MAX_ENTRIES + 1];
        assert!(!is_fields(&json!({"days": {"list": many}})));
    }

    #[test]
    fn a_look_is_a_flag_a_number_or_a_name() {
        assert!(is_options(
            &json!({"wide": true, "columns": 3, "layout": "two-up"})
        ));
        for bad in [
            json!({"a": "Not a name"}),
            json!({"a": null}),
            json!({"a": {}}),
        ] {
            assert!(!is_options(&bad), "{bad}");
        }
    }

    #[test]
    fn names_have_two_parts() {
        assert_eq!(
            split_name("corner-shop/opening-hours"),
            Some(("corner-shop", "opening-hours"))
        );
        for bad in [
            "corner-shop",
            "a/b",
            "corner-shop/x y",
            "../x",
            "aa/bb/cc",
            "Aa/bb",
            "a--b/cc",
        ] {
            assert_eq!(split_name(bad), None, "{bad}");
        }
        assert!(is_key("opens_at") && !is_key("opens-at") && !is_key("__proto__") && !is_key(""));
    }

    #[test]
    fn words_links_and_pictures_are_found_and_changed_wherever_they_are() {
        let mut fields = hours();
        let mut seen = Vec::new();
        each(&fields, &mut |key, value| {
            seen.push(format!("{key} {value}"))
        });
        seen.sort();
        assert_eq!(
            seen,
            [
                "alt The door",
                "href /contact",
                "src /media/a.webp",
                "text 9 to 5",
                "text Monday",
                "text Opening hours"
            ]
        );
        rewrite(&mut fields, &mut |key, value| match key {
            "src" => None,
            "text" => Some(value.to_uppercase()),
            _ => Some(value.to_owned()),
        });
        assert_eq!(fields["days"]["list"][0]["day"], json!({"text": "MONDAY"}));
        assert_eq!(fields.get("photo"), None);
        assert!(is_fields(&fields));
    }
}
