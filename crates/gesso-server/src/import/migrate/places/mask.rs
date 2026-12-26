//! Texts with what is different at every place taken out: `Your dentist in
//! {town}`. Two such texts are the same when only the place differs.

use super::facts::{digits, Facts};
use crate::import::migrate::bundle::Layout;
use crate::import::migrate::markup;
use gesso_core::content::Node;
use gesso_core::values::{self, Reads, Values};
use serde_json::Value;

/// What stands for a value of a place, as a text shared by all of them says it.
pub const VALUES: [&str; 6] = ["town", "phone", "street", "postcode", "email", "region"];

#[derive(Debug, Clone, Default)]
pub struct Mask {
    /// Value and key, the longest value first.
    pairs: Vec<(String, &'static str)>,
    /// Where the website of the place began: `/austin/`.
    base: Option<String>,
}

impl Mask {
    pub fn new(facts: &Facts, base: Option<&str>) -> Self {
        let mut pairs = Vec::new();
        let mut add = |value: &str, key: &'static str| {
            if value.trim().chars().count() > 1 {
                pairs.push((value.to_owned(), key));
                let escaped = markup::escape_text(value);
                if escaped != value {
                    pairs.push((escaped, key));
                }
            }
        };
        add(&facts.town, "town");
        add(&facts.phone, "phone");
        add(&facts.street, "street");
        add(&facts.postcode, "postcode");
        add(&facts.email, "email");
        add(&facts.region, "region");
        if let Some(digits) = digits(&facts.phone) {
            add(&digits, "phone");
            add(&digits[digits.len().saturating_sub(10)..], "phone");
        }
        pairs.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then(a.cmp(b)));
        pairs.dedup();
        let base = base.filter(|b| *b != "/").map(str::to_owned);
        Self { pairs, base }
    }

    /// Numbers of phones in addresses are written with the code of the country.
    pub fn text(&self, text: &str) -> String {
        let mut out = match &self.base {
            Some(base) => replace(text, base, "/", &|before, _| {
                !before.is_some_and(char::is_alphanumeric)
            }),
            None => text.to_owned(),
        };
        if out.contains("tel:") {
            out = plain_numbers(&out);
        }
        for (value, key) in &self.pairs {
            if out.contains(value.as_str()) {
                let is_word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
                out = replace(&out, value, &format!("{{{key}}}"), &|before, after| {
                    !is_word(before) && !is_word(after)
                });
            }
        }
        let words: Vec<&str> = out.split_whitespace().collect();
        words.join(" ")
    }
}

/// `tel:+1 512…` and `tel:512…` lead to the same phone.
fn plain_numbers(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("tel:") {
        let after = &rest[at + 4..];
        let end = after.find(['"', '<']).unwrap_or(after.len());
        out.push_str(&rest[..at + 4]);
        let number: String = after[..end].chars().filter(char::is_ascii_digit).collect();
        // The last ten digits are the number itself in most countries.
        let skip = number.len().saturating_sub(10);
        out.push_str(&number[skip..]);
        rest = &after[end..];
    }
    out.push_str(rest);
    out
}

fn replace(
    text: &str,
    from: &str,
    to: &str,
    fits: &dyn Fn(Option<char>, Option<char>) -> bool,
) -> String {
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    for (at, _) in text.match_indices(from) {
        let end = at + from.len();
        if at < done || !fits(text[..at].chars().next_back(), text[end..].chars().next()) {
            continue;
        }
        out.push_str(&text[done..at]);
        out.push_str(to);
        done = end;
    }
    out.push_str(&text[done..]);
    out
}

pub fn has_value(text: &str) -> bool {
    VALUES
        .iter()
        .any(|key| text.contains(&format!("{{{key}}}")))
}

/// `masked` as one text for all of these places, or `None` when one of them
/// would say something else than it did. Numbers that are dialled keep the code
/// of their country, which few write out.
pub fn pattern(masked: &str, all: &[(&Facts, &str)], reads: Reads) -> Option<String> {
    let mut out = masked.to_owned();
    let (facts, first) = all.first()?;
    if !has_value(masked) {
        // As somebody wrote it, with its spaces and lines.
        (*first).clone_into(&mut out);
    } else if out.contains("tel:{phone}") {
        let own = digits(&facts.phone)?;
        let at = first.find("tel:").map(|at| &first[at + 4..])?;
        let number = &at[..at.find(['"', '<']).unwrap_or(at.len())];
        let code = number.strip_suffix(own.as_str())?;
        out = out.replace("tel:{phone}", &format!("tel:{code}{{phone}}"));
    }
    let as_line = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let is_same = |(facts, text): &(&Facts, &str)| {
        let mut values = Values::new();
        for key in VALUES {
            values.insert(key.to_owned(), value_of(facts, key).to_owned());
        }
        let now = values::fill(&out, reads, &values);
        as_line(now.as_deref().unwrap_or(&out)) == as_line(text)
    };
    all.iter().all(is_same).then_some(out)
}

/// The text as it is at one place. `None` when the place lacks a value.
pub fn fill(pattern: &str, facts: &Facts) -> Option<String> {
    let mut out = pattern.to_owned();
    for key in VALUES {
        let mark = format!("{{{key}}}");
        if !out.contains(&mark) {
            continue;
        }
        let value = value_of(facts, key);
        if value.is_empty() {
            return None;
        }
        // In an address, only what can be dialled.
        if key == "phone" {
            out = out.replace("tel:{phone}", &format!("tel:{}", digits(value)?));
        }
        out = out.replace(&mark, &markup::escape_text(value));
    }
    Some(out)
}

pub fn value_of<'f>(facts: &'f Facts, key: &str) -> &'f str {
    match key {
        "town" => &facts.town,
        "phone" => &facts.phone,
        "street" => &facts.street,
        "postcode" => &facts.postcode,
        "email" => &facts.email,
        "region" => &facts.region,
        _ => "",
    }
}

/// Everything a page of blocks says, one line for each block. Its look and
/// where its files are kept do not count.
pub fn outline(node: &Node, layout: &Layout, mask: &Mask) -> String {
    fn walk(node: &Node, layout: &Layout, mask: &Mask, depth: usize, out: &mut String) {
        out.push_str(&depth.to_string());
        out.push_str(&node.kind);
        if let Some(text) = &node.text {
            out.push('|');
            out.push_str(&mask.text(text));
        }
        for (key, value) in layout.extras.get(&node.id).into_iter().flatten() {
            let value = match (key.as_str(), value) {
                ("src", Value::String(src)) => file_name(src).to_owned(),
                (_, Value::String(text)) => mask.text(text),
                (_, value) => value.to_string(),
            };
            out.push_str(&format!("|{key}={value}"));
        }
        out.push('\n');
        for child in &node.children {
            walk(child, layout, mask, depth + 1, out);
        }
    }
    let mut out = String::new();
    walk(node, layout, mask, 0, &mut out);
    out
}

pub fn file_name(key: &str) -> &str {
    let path = key.split(['?', '#']).next().unwrap_or(key);
    path.rsplit('/').next().unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn austin() -> Facts {
        Facts {
            town: "Austin".into(),
            phone: "(512) 555-0110".into(),
            email: "austin@a.example".into(),
            ..Facts::default()
        }
    }

    #[test]
    fn what_a_place_says_of_itself_is_taken_out() {
        let mask = Mask::new(&austin(), Some("/austin/"));
        for (text, want) in [
            ("Your dentist in Austin", "Your dentist in {town}"),
            (
                "Austin's best, not Austinite",
                "{town}'s best, not Austinite",
            ),
            (
                "<a href=\"tel:+15125550110\">(512) 555-0110</a>",
                "<a href=\"tel:{phone}\">{phone}</a>",
            ),
            (
                "<a href=\"/austin/contact/\">x</a>",
                "<a href=\"/contact/\">x</a>",
            ),
            ("austin@a.example", "{email}"),
        ] {
            assert_eq!(mask.text(text), want);
        }
    }

    #[test]
    fn a_shared_text_is_filled_in_or_left_out() {
        let fill = |t: &str| fill(t, &austin());
        assert_eq!(fill("In {town}").unwrap(), "In Austin");
        assert_eq!(
            fill("<a href=\"tel:{phone}\">{phone}</a>").unwrap(),
            "<a href=\"tel:5125550110\">(512) 555-0110</a>"
        );
        assert_eq!(fill("At {street}"), None);
        assert_eq!(fill("In {city}").unwrap(), "In {city}");
    }
}
