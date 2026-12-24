//! What a page still has of the example it began as: made-up facts such as a
//! phone number, and whole texts and pictures. Nothing in a page says that a
//! text is a sample. It is one as long as it still reads like the starter wrote
//! it, on every site there is.

use crate::publish::whole;
use crate::templates::{self, LoadError};
use gesso_core::changes::{extras_from_seo, extras_into_seo, NodeExtras};
use gesso_core::content::{Node, Page};
use gesso_core::sections::{Fact, Sample};
use regex::Regex;
use serde_json::{Map, Value};
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::LazyLock;

/// Domains reserved for examples, and one account that an earlier starter
/// embedded.
static ADDRESS: LazyLock<Option<Regex>> = LazyLock::new(|| {
    let hosts = r"(?:[\w.+-]+@|https?://(?:[\w-]+\.)*)(?:[\w-]+\.)*(?:example\.(?:com|net|org)|[\w-]+\.example)\b";
    Regex::new(&format!(r"(?i){hosts}|https://calendly\.com/studio-maya\b")).ok()
});

/// A number to call in a link, also inside formatted text.
static CALL: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"tel:((?:[\d+().\s-]|%20)*)").ok());

/// Mail and web addresses in `text` that cannot be anybody's own.
pub(crate) fn addresses(text: &str) -> impl Iterator<Item = &str> {
    let found = ADDRESS.as_ref().map(|address| address.find_iter(text));
    found.into_iter().flatten().map(|found| found.as_str())
}

/// The made-up facts of every starter. Mail addresses are found by themselves.
pub(crate) fn known() -> Result<Vec<Sample>, LoadError> {
    let mut all: Vec<Sample> = Vec::new();
    for template in templates::list()? {
        for sample in template.samples {
            if sample.what.is_one() && !all.contains(&sample) {
                all.push(sample);
            }
        }
    }
    // A long text comes before one that it contains.
    all.sort_by_key(|sample| std::cmp::Reverse(sample.text.len()));
    Ok(all)
}

fn digits(text: &str) -> String {
    let text = text.replace("%20", "");
    text.chars().filter(char::is_ascii_digit).collect()
}

fn is_html(text: &str) -> bool {
    text.trim_start().starts_with('<')
}

fn html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// `from` as it is written in `value`, and `to` written the same way: as it
/// is, in formatted text, or in the address of a map.
fn forms(value: &str, from: &str, to: &str) -> Vec<(String, String)> {
    let mut out = match is_html(value) {
        true => vec![(html(from), html(to))],
        false => vec![(from.to_owned(), to.to_owned())],
    };
    if value.contains("://") && from.contains(' ') {
        let coded = |text: &str, space: &str| {
            let text: String = url::form_urlencoded::byte_serialize(text.as_bytes()).collect();
            text.replace('+', space)
        };
        for space in ["+", "%20"] {
            out.push((coded(from, space), coded(to, space)));
            // Browsers leave the comma alone.
            let plain = |text: &str| coded(text, space).replace("%2C", ",");
            out.push((plain(from), plain(to)));
        }
    }
    out
}

/// Whether the text at `at` stands alone: `$8` is not in `$80` or `$8.50`.
fn alone(value: &str, at: usize, len: usize) -> bool {
    let Some((before, rest)) = value.split_at_checked(at) else {
        return false;
    };
    let Some((found, after)) = rest.split_at_checked(len) else {
        return false;
    };
    let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    let mut next = after.chars();
    let follows = next.next();
    let goes_on =
        matches!(follows, Some('.' | ',')) && next.next().is_some_and(|c| c.is_ascii_digit());
    !(word(found.chars().next()) && word(before.chars().next_back()))
        && !(word(found.chars().next_back())
            && (word(follows) || goes_on && found.ends_with(|c: char| c.is_ascii_digit())))
}

fn places<'v>(value: &'v str, from: &'v str) -> impl Iterator<Item = usize> + 'v {
    (value.match_indices(from))
        .map(|(at, _)| at)
        .filter(move |at| alone(value, *at, from.len()))
}

fn swap<'v>(value: Cow<'v, str>, from: &str, to: &str) -> Cow<'v, str> {
    let mut out = String::new();
    let mut last = 0;
    for at in places(&value, from) {
        out.push_str(&value[last..at]);
        out.push_str(to);
        last = at + from.len();
    }
    if last == 0 {
        return value;
    }
    out.push_str(&value[last..]);
    Cow::Owned(out)
}

/// What is still made up in `value`.
pub(crate) fn found(known: &[Sample], value: &str) -> Vec<Sample> {
    let mut out: Vec<Sample> = Vec::new();
    let mut taken: Vec<std::ops::Range<usize>> = Vec::new();
    for sample in known {
        let mut hit = false;
        for (from, _) in forms(value, &sample.text, "") {
            for at in places(value, &from) {
                let range = at..at + from.len();
                // Part of a longer sample that was found already.
                if !taken
                    .iter()
                    .any(|t| t.start <= range.start && range.end <= t.end)
                {
                    taken.push(range);
                    hit = true;
                }
            }
        }
        if sample.what == Fact::Phone && calls(value, &sample.text) {
            hit = true;
        }
        if hit {
            out.push(sample.clone());
        }
    }
    for address in addresses(value) {
        let what = match address.contains('@') {
            true => Fact::Mail,
            false => Fact::Link,
        };
        if !out.iter().any(|sample| sample.text == address) {
            let text = address.to_owned();
            out.push(Sample { text, what });
        }
    }
    out
}

fn calls(value: &str, phone: &str) -> bool {
    let Some(call) = &*CALL else { return false };
    let phone = digits(phone);
    !phone.is_empty()
        && call
            .captures_iter(value)
            .any(|found| digits(&found[1]) == phone)
}

/// `value` with one's own fact for a made-up one. `None` when it is not there.
fn replaced(value: &str, sample: &Sample, own: &str) -> Option<String> {
    let mut out = Cow::Borrowed(value);
    if sample.what == Fact::Phone && calls(value, &sample.text) {
        let old = digits(&sample.text);
        let plus = if own.trim_start().starts_with('+') {
            "+"
        } else {
            ""
        };
        if let Some(call) = &*CALL {
            let new = call.replace_all(value, |found: &regex::Captures<'_>| {
                match digits(&found[1]) == old {
                    true => format!("tel:{plus}{}", digits(own)),
                    false => found[0].to_owned(),
                }
            });
            out = Cow::Owned(new.into_owned());
        }
    }
    for (from, to) in forms(value, &sample.text, own) {
        out = swap(out, &from, &to);
    }
    (out != value).then(|| out.into_owned())
}

/// Every text below `value`.
fn each<'v>(value: &'v Value, see: &mut impl FnMut(&'v str)) {
    match value {
        Value::String(text) => see(text),
        Value::Array(all) => all.iter().for_each(|value| each(value, see)),
        Value::Object(map) => map.values().for_each(|value| each(value, see)),
        _ => {}
    }
}

fn each_block<'n>(node: &'n Node, see: &mut impl FnMut(&'n Node)) {
    see(node);
    for child in &node.children {
        each_block(child, see);
    }
}

/// What is made up in the footer and on the button of the header.
pub(crate) fn in_frame(known: &[Sample], words: &[&str]) -> Vec<Sample> {
    let mut out: Vec<Sample> = Vec::new();
    let rest = whole::places(words.iter().map(|text| ("", *text)));
    let facts = words.iter().flat_map(|text| found(known, text));
    for sample in facts.chain(rest.into_iter().map(|(_, sample)| sample)) {
        if !out.contains(&sample) {
            out.push(sample);
        }
    }
    out
}

/// What is made up on a page or in a shared part, from top to bottom, each with
/// the block it stands in. Facts are found wherever they are written.
/// Everything else is what the check before publishing asks for.
pub(crate) fn in_page(known: &[Sample], page: &Page) -> Vec<(Sample, Option<String>)> {
    let blocks = extras_from_seo(&page.seo);
    // With no block for the title and what search engines read.
    let mut texts: Vec<(&str, &str)> = Vec::new();
    let mut order: Vec<&str> = Vec::new();
    each_block(&page.tree, &mut |node| {
        order.push(&node.id);
        texts.extend(node.text.as_ref().map(|text| (&*node.id, &**text)));
        for value in blocks.get(&node.id).into_iter().flat_map(Map::values) {
            each(value, &mut |text| texts.push((&node.id, text)));
        }
    });
    for (_, value) in page.seo.iter().filter(|(key, _)| *key != "import") {
        each(value, &mut |text| texts.push(("", text)));
    }
    let facts = (texts.iter())
        .flat_map(|(id, text)| found(known, text).into_iter().map(move |s| (*id, s)))
        .collect::<Vec<_>>();
    let rest = whole::places(texts.iter().copied()).into_iter();
    let mut out: Vec<(Sample, Option<String>)> = Vec::new();
    for (id, sample) in facts.into_iter().chain(rest) {
        let one = (sample, (!id.is_empty()).then(|| id.to_owned()));
        if !out.contains(&one) {
            out.push(one);
        }
    }
    let order: HashMap<&str, usize> = order.into_iter().zip(0..).collect();
    out.sort_by_key(|(_, id)| {
        let at = id.as_deref().and_then(|id| order.get(id));
        at.copied().unwrap_or(usize::MAX)
    });
    out
}

fn put(value: &mut Value, sample: &Sample, own: &str) -> usize {
    match value {
        Value::String(text) => put_text(text, sample, own),
        Value::Array(all) => all.iter_mut().map(|value| put(value, sample, own)).sum(),
        Value::Object(map) => put_map(map, sample, own),
        _ => 0,
    }
}

pub(crate) fn put_text(text: &mut String, sample: &Sample, own: &str) -> usize {
    let new = replaced(text, sample, own);
    new.map_or(0, |new| {
        *text = new;
        1
    })
}

/// Put one's own fact into the fields or settings of something. Returns in how
/// many texts.
pub(crate) fn put_map(map: &mut Map<String, Value>, sample: &Sample, own: &str) -> usize {
    map.values_mut().map(|value| put(value, sample, own)).sum()
}

/// The same on a page. `map` says whether an empty place for a map shows the
/// address: whoever opens the page then gets the map from Google.
pub(crate) fn put_page(page: &mut Page, sample: &Sample, own: &str, map: bool) -> usize {
    fn walk(node: &mut Node, sample: &Sample, own: &str) -> usize {
        let here = (node.text.as_mut()).map_or(0, |text| put_text(text, sample, own));
        let below = node
            .children
            .iter_mut()
            .map(|child| walk(child, sample, own));
        here + below.sum::<usize>()
    }
    let map = match sample.what {
        Fact::Address if map => empty_map(page, sample),
        _ => None,
    };
    let count = walk(&mut page.tree, sample, own) + put_map(&mut page.seo, sample, own);
    if let Some((id, href)) = map.zip(map_of(own)) {
        let mut blocks = extras_from_seo(&page.seo);
        blocks
            .entry(id)
            .or_default()
            .insert("href".into(), href.into());
        extras_into_seo(&mut page.seo, &blocks);
    }
    count
}

/// The address of a map of `place`, as the field of the block writes it.
fn map_of(place: &str) -> Option<String> {
    let query = [("q", place), ("output", "embed")];
    let url = url::Url::parse_with_params("https://maps.google.com/maps", query).ok()?;
    gesso_render::parse_embed(url.as_str())?;
    Some(url.into())
}

/// The place that a starter leaves for a map: the first embed without an
/// address after the made-up one.
pub(crate) fn empty_map(page: &Page, sample: &Sample) -> Option<String> {
    fn walk<'n>(
        node: &'n Node,
        sample: &Sample,
        blocks: &NodeExtras,
        seen: &mut bool,
    ) -> Option<&'n str> {
        let text = node.text.as_deref().unwrap_or_default();
        *seen |= places(text, &sample.text).next().is_some();
        let href = blocks.get(&node.id).and_then(|props| props.get("href"));
        let empty = href.and_then(Value::as_str).is_none_or(str::is_empty);
        if *seen && node.kind == "embed" && empty {
            return Some(&node.id);
        }
        let mut below = node.children.iter();
        below.find_map(|child| walk(child, sample, blocks, seen))
    }
    walk(&page.tree, sample, &extras_from_seo(&page.seo), &mut false).map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(what: Fact, text: &str) -> Sample {
        Sample {
            text: text.to_owned(),
            what,
        }
    }

    fn texts(known: &[Sample], value: &str) -> Vec<String> {
        found(known, value).into_iter().map(|s| s.text).collect()
    }

    #[test]
    fn a_sample_is_found_where_it_still_stands_alone() {
        let known = [
            sample(Fact::Hours, "Monday to Friday, 9 to 5"),
            sample(Fact::Claim, "Open on Monday"),
            sample(Fact::Price, "$8"),
        ];
        assert_eq!(texts(&known, "$8 a month"), ["$8"]);
        assert_eq!(texts(&known, "<p>From <strong>$8</strong></p>"), ["$8"]);
        for own in ["$80", "$8.50", "US$8b", "Open on Mondays", "8"] {
            assert_eq!(texts(&known, own), [""; 0], "{own}");
        }
        assert_eq!(texts(&known, "It costs $8."), ["$8"]);
        assert_eq!(
            texts(
                &[],
                "Write to hello@example.com or see https://shop.example/a"
            ),
            ["hello@example.com", "https://shop.example"]
        );
        assert_eq!(texts(&[], "hello@rosa.test"), [""; 0]);
    }

    #[test]
    fn a_longer_sample_counts_once() {
        let known = [
            sample(Fact::Address, "4 Long Street, Lisbon"),
            sample(Fact::Address, "4 Long Street"),
        ];
        assert_eq!(
            texts(&known, "Find us: 4 Long Street, Lisbon"),
            ["4 Long Street, Lisbon"]
        );
        let both = "4 Long Street, Lisbon. The door is at 4 Long Street.";
        assert_eq!(texts(&known, both).len(), 2);
    }

    #[test]
    fn a_fact_is_written_the_way_each_place_writes_it() {
        let put = |sample: &Sample, own: &str, value: &str| {
            let mut text = value.to_owned();
            assert_eq!(put_text(&mut text, sample, own), 1, "{value}");
            text
        };
        let phone = sample(Fact::Phone, "(555) 010-0199");
        let own = "+351 21 123 45 67";
        assert_eq!(
            put(&phone, own, "Call (555) 010-0199"),
            "Call +351 21 123 45 67"
        );
        assert_eq!(put(&phone, own, "tel:5550100199"), "tel:+351211234567");
        assert_eq!(
            put(
                &phone,
                own,
                r#"<p><a href="tel:555-010-0199">(555) 010-0199</a></p>"#
            ),
            r#"<p><a href="tel:+351211234567">+351 21 123 45 67</a></p>"#
        );
        assert_eq!(put_text(&mut "tel:5550100200".to_owned(), &phone, own), 0);

        let place = sample(Fact::Address, "4 Long Street, Lisbon");
        let own = "Rua do Sol & Mar 7, Porto";
        assert_eq!(
            put(&place, own, "<p>4 Long Street, Lisbon</p>"),
            "<p>Rua do Sol &amp; Mar 7, Porto</p>"
        );
        assert_eq!(put(&place, own, "4 Long Street, Lisbon"), own);
        let map = "https://www.google.com/maps?output=embed&q=";
        for old in ["4+Long+Street%2C+Lisbon", "4%20Long%20Street,%20Lisbon"] {
            let new = put(&place, own, &format!("{map}{old}"));
            let new = url::Url::parse(&new).unwrap();
            let asked = new.query_pairs().find(|(key, _)| key == "q").unwrap();
            assert_eq!(asked.1, own, "{old}");
        }

        let mail = sample(Fact::Mail, "hello@example.com");
        assert_eq!(
            put(&mail, "rosa@flowers.test", "mailto:hello@example.com"),
            "mailto:rosa@flowers.test"
        );
    }

    #[test]
    fn the_starters_name_what_they_made_up() {
        for sample in known().unwrap() {
            assert_eq!(sample.text, sample.text.trim());
            assert!(!sample.text.is_empty() && !sample.text.contains("{site}"));
            assert!(sample.what.is_one(), "{sample:?}");
        }
    }
}
