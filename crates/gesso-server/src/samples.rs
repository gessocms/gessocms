//! What a page still has of the example it began as: made-up facts such as a
//! phone number, and whole texts and pictures. Nothing in a page says that a
//! text is a sample. It is one as long as it still reads like the starter wrote
//! it, on every site there is.

use crate::publish::sections::asks_for_mail;
use crate::publish::whole::{self, Made, Trade};
use gesso_core::changes::{extras_from_seo, extras_into_seo, NodeExtras};
use gesso_core::content::{Node, Page};
use gesso_core::sections::{Fact, Sample};
use gesso_db::DbError;
use regex::Regex;
use serde::Serialize;
use serde_json::{Map, Value};
use sqlx::SqliteConnection;
use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};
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

/// Finds any of the facts in `known` at once, in each way that [`facts_in`] knows
/// to write one. Nearly no text has one, and to look for each of them by itself
/// takes long. None when there is no such pattern.
pub(crate) fn any_of(known: &[Sample]) -> Option<Regex> {
    // As in a plain text, and as in formatted text with an address.
    let ways = ["", "<://"];
    let all = known.iter().flat_map(|sample| {
        let forms = ways.iter().flat_map(|way| forms(way, &sample.text, ""));
        forms.map(|(from, _)| regex::escape(&from))
    });
    let all: BTreeSet<String> = all.collect();
    Regex::new(&all.into_iter().collect::<Vec<_>>().join("|")).ok()
}

/// Whether [`facts_in`] can find something in `value`, with `any` from [`any_of`].
pub(crate) fn may_have(any: Option<&Regex>, value: &str) -> bool {
    any.is_none_or(|any| any.is_match(value)) || value.contains("tel:")
}

/// Which of the facts in `known` still stand in `value`.
pub(crate) fn facts_in(known: &[Sample], value: &str) -> Vec<Sample> {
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
    out
}

/// Mail and web addresses in `value` that nobody can have.
fn unreal(value: &str) -> impl Iterator<Item = Sample> + '_ {
    addresses(value).map(|address| Sample {
        text: address.to_owned(),
        what: match address.contains('@') {
            true => Fact::Mail,
            false => Fact::Link,
        },
    })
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
    if asks_for_mail(&sample.text) {
        // Ordinary words, which somebody can have in a sentence.
        return asks_for_mail(value).then(|| own.to_owned());
    }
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

/// Everything that is made up in these texts, each with its place, and whether
/// the page can go online with it.
fn made_up<'a>(texts: &[(&'a str, &'a str)], trade: Trade) -> Vec<Made<'a>> {
    let mails = (texts.iter()).flat_map(|(at, text)| unreal(text).map(move |s| (*at, s)));
    let mails = mails.map(|(at, sample)| Made {
        at,
        sample,
        holds: true,
    });
    let mut out: Vec<Made<'a>> = Vec::new();
    for one in mails.chain(whole::places(texts.iter().copied(), trade)) {
        if !out.contains(&one) {
            out.push(one);
        }
    }
    out
}

/// A text or picture of an example that is still there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Left {
    #[serde(flatten)]
    pub sample: Sample,
    /// The page or the shared part it stands in, to open it there. `None` for
    /// what stands above and below every page.
    pub page_id: Option<String>,
    /// `None` for what search engines read about the page.
    pub node_id: Option<String>,
    /// It keeps the page from going online by itself: a fact that is made up,
    /// or words that are not for the trade that somebody chose.
    pub holds: bool,
}

/// What is made up above and below every page: in the footer, on the button of
/// the header, and in the shared parts there.
pub(crate) async fn on_every_page(
    conn: &mut SqliteConnection,
    site: &str,
    trade: Trade,
) -> Result<Vec<Left>, DbError> {
    let frame = crate::appearance::load_in(conn, site).await?;
    let mut out = Vec::new();
    for id in frame.parts_around() {
        if let Some(part) = gesso_db::pages::get_in(conn, &id).await? {
            out.extend(in_page(&part, trade));
        }
    }
    let texts: Vec<_> = (frame.shown_words().into_iter())
        .map(|text| ("", text))
        .collect();
    out.extend(made_up(&texts, trade).into_iter().map(|made| Left {
        sample: made.sample,
        page_id: None,
        node_id: None,
        holds: made.holds,
    }));
    Ok(out)
}

/// What is made up on a page or in a shared part, from top to bottom, each with
/// the block it stands in.
pub(crate) fn in_page(page: &Page, trade: Trade) -> Vec<Left> {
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
    let order: HashMap<&str, usize> = order.into_iter().zip(0..).collect();
    let mut found = made_up(&texts, trade);
    found.sort_by_key(|made| order.get(made.at).copied().unwrap_or(usize::MAX));
    let left = found.into_iter().map(|made| Left {
        sample: made.sample,
        page_id: Some(page.id.clone()),
        node_id: (!made.at.is_empty()).then(|| made.at.to_owned()),
        holds: made.holds,
    });
    left.collect()
}

/// What is made up in the fields of an entry, or in other values with a name.
pub(crate) fn in_values(values: &Map<String, Value>, trade: Trade) -> Vec<Left> {
    let mut texts: Vec<(&str, &str)> = Vec::new();
    for (key, value) in values {
        each(value, &mut |text| texts.push((key, text)));
    }
    let left = made_up(&texts, trade).into_iter().map(|made| Left {
        sample: made.sample,
        page_id: None,
        node_id: None,
        holds: made.holds,
    });
    left.collect()
}

/// The same with the shared parts that the page shows. `parts` keeps what was
/// found in them, for the next page.
pub(crate) async fn on_page(
    conn: &mut SqliteConnection,
    page: &Page,
    trade: Trade,
    parts: &mut HashMap<String, Vec<Left>>,
) -> Result<Vec<Left>, DbError> {
    let mut out = in_page(page, trade);
    for id in gesso_core::parts::used(&page.tree, &page.seo) {
        if !parts.contains_key(&id) {
            let mut left = Vec::new();
            // With the parts that stand in it.
            let (mut next, mut seen) = (vec![id.clone()], BTreeSet::from([id.clone()]));
            while let Some(id) = next.pop() {
                let Some(part) = gesso_db::pages::get_in(conn, &id).await? else {
                    continue;
                };
                left.extend(in_page(&part, trade));
                let inside = gesso_core::parts::used(&part.tree, &part.seo);
                next.extend(inside.into_iter().filter(|id| seen.insert(id.clone())));
            }
            parts.insert(id.clone(), left);
        }
        out.extend(parts.get(&id).into_iter().flatten().cloned());
    }
    Ok(out)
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
    let mut links = Vec::new();
    if asks_for_mail(&sample.text) {
        each_block(&page.tree, &mut |node| {
            if node.kind == "link" && node.text.as_deref().is_some_and(asks_for_mail) {
                links.push(node.id.clone());
            }
        });
    }
    let mut count = walk(&mut page.tree, sample, own) + put_map(&mut page.seo, sample, own);
    if !links.is_empty() {
        let mut blocks = extras_from_seo(&page.seo);
        for id in links {
            let href = blocks.entry(id).or_default().entry("href");
            href.or_insert_with(|| format!("mailto:{own}").into());
        }
        extras_into_seo(&mut page.seo, &blocks);
    }
    if let Some((id, href)) = map.zip(map_of(own)) {
        let mut blocks = extras_from_seo(&page.seo);
        blocks
            .entry(id)
            .or_default()
            .insert("href".into(), href.into());
        extras_into_seo(&mut page.seo, &blocks);
        count += 1;
    }
    count
}

/// Take the map of `place` off a page again.
pub(crate) fn take_map(page: &mut Page, place: &str) -> usize {
    let Some(map) = map_of(place) else { return 0 };
    let mut blocks = extras_from_seo(&page.seo);
    let mut count = 0;
    for props in blocks.values_mut() {
        if props.get("href").and_then(Value::as_str) == Some(&map) {
            props.remove("href");
            count += 1;
        }
    }
    if count > 0 {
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
        let found = facts_in(known, value).into_iter().chain(unreal(value));
        found.map(|s| s.text).collect()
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
    fn one_look_tells_whether_a_text_can_have_a_fact() {
        let known = whole::made_up_facts();
        let any = any_of(known);
        assert!(any.is_some());
        for sample in known {
            let text = &sample.text;
            let mut ways = vec![text.clone(), format!("See: {text}."), html(text)];
            ways.push(format!("<p>{}</p>", html(text)));
            // In the address of a map, each way to write one, plain and formatted.
            for (coded, _) in forms("https://", text, "") {
                ways.push(format!("https://maps.test/?q={coded}"));
                ways.push(format!("<a href=\"https://maps.test/?q={coded}\">Map</a>"));
            }
            ways.push(format!("tel:{}", digits(text)));
            for value in ways {
                let found = facts_in(known, &value);
                assert!(
                    found.is_empty() || may_have(any.as_ref(), &value),
                    "{value}"
                );
            }
            assert!(may_have(any.as_ref(), text), "{text}");
        }
        let own = "<p>We bake bread in a small town, and the door is open.</p>";
        assert!(!may_have(any.as_ref(), own));
        // Without a pattern every text is looked at.
        assert!(may_have(None, own));
    }

    #[test]
    fn the_starters_name_what_they_made_up() {
        assert!(whole::made_up_facts().len() >= 3);
        for sample in whole::made_up_facts() {
            assert_eq!(sample.text, sample.text.trim());
            assert!(!sample.text.is_empty() && !sample.text.contains("{site}"));
            assert!(sample.what.is_one(), "{sample:?}");
        }
    }
}
