//! What a text still leaves to a person: words, prices and pictures of an
//! example, and places in square brackets where the AI did not know a fact.
//! An app can bring both, and neither may reach visitors without somebody who
//! has seen it.

use super::say::unsaid as say;
use crate::publish::whole::Trade;
use crate::samples;
use gesso_core::changes::Node;
use gesso_core::content::Target;
use gesso_core::sections::Fact;
use gesso_db::targets::Doc;
use gesso_db::{sites, DbError};
use serde_json::Value;
use sqlx::SqliteConnection;

/// Characters of a place that is left open, with its brackets.
const LONGEST: usize = 60;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Unsaid {
    /// Still as they came with an example.
    pub examples: Vec<(Fact, String)>,
    /// Such as `[price]`, with the block or the field it stands in.
    pub open: Vec<(String, String)>,
}

impl Unsaid {
    /// Everything in `doc` that `known` does not have.
    pub(crate) fn of(doc: &Doc, known: Option<&Doc>, trade: Trade) -> Self {
        let mut out = Self {
            examples: examples(doc, trade),
            open: open_in(doc),
        };
        if let Some(known) = known {
            let was = Self::of(known, None, trade);
            out.examples.retain(|one| !was.examples.contains(one));
            out.open.retain(|one| !was.open.contains(one));
        }
        out
    }

    /// Leave out the words and pictures of an example that `new` does not have.
    pub(crate) fn only_facts_or(&mut self, new: &Self) {
        let is_fact = |what: Fact| !matches!(what, Fact::Text | Fact::Picture);
        (self.examples).retain(|one| is_fact(one.0) || new.examples.contains(one));
    }

    /// One sentence for each kind.
    pub(crate) fn told(&self) -> Vec<String> {
        let count =
            |is: fn(Fact) -> bool| self.examples.iter().filter(|(what, _)| is(*what)).count();
        let prices = count(|what| what == Fact::Price);
        let pictures = count(|what| what == Fact::Picture);
        let texts = count(|what| !matches!(what, Fact::Price | Fact::Picture));
        let words = |all: &mut dyn Iterator<Item = &String>| {
            let mut some: Vec<String> = Vec::new();
            for text in all {
                if !some.contains(text) {
                    some.push(text.clone());
                }
            }
            some
        };
        let mut out = Vec::new();
        if !self.examples.is_empty() {
            let mut said = self
                .examples
                .iter()
                .filter(|(what, _)| *what != Fact::Picture);
            let said = words(&mut said.by_ref().map(|(_, text)| text));
            out.push(say::examples(texts, prices, pictures, &said));
        }
        if !self.open.is_empty() {
            out.push(say::open(&words(
                &mut self.open.iter().map(|(_, text)| text),
            )));
        }
        out
    }
}

/// The starter that the site was made from.
pub(crate) async fn trade_in(conn: &mut SqliteConnection, site: &str) -> Result<Trade, DbError> {
    let found = sites::get_in(conn, site).await?;
    let starter = found.as_ref().and_then(|site| site.starter());
    crate::start::own_hours(conn, Trade::of(starter, site), site).await
}

fn examples(doc: &Doc, trade: Trade) -> Vec<(Fact, String)> {
    let left = match doc {
        Doc::Page(page) => samples::in_page(page, trade),
        Doc::Item { item, .. } => samples::in_values(&item.data, trade),
    };
    let left = left.into_iter().filter(|left| left.holds);
    left.map(|left| (left.sample.what, left.sample.text))
        .collect()
}

/// Whether an AI wrote in this draft, so that a place in brackets is one that
/// it did not know. People write brackets of their own.
pub(crate) async fn from_ai_in(
    conn: &mut SqliteConnection,
    target: &Target,
) -> Result<bool, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM changes
                WHERE target_id = ?1 AND (source = 'ai' OR set_id IS NOT NULL))
             OR EXISTS (SELECT 1 FROM change_parts WHERE subject = ?1)",
    )
    .bind(&target.id)
    .fetch_one(conn)
    .await?)
}

/// The places in square brackets of a page or an entry, from top to bottom,
/// each with its block or field.
pub(crate) fn open_in(doc: &Doc) -> Vec<(String, String)> {
    fn texts(value: &Value, see: &mut impl FnMut(&str)) {
        match value {
            Value::String(text) => see(text),
            Value::Array(all) => all.iter().for_each(|value| texts(value, see)),
            Value::Object(all) => all.values().for_each(|value| texts(value, see)),
            _ => {}
        }
    }
    fn visit(node: &Node, whole: bool, out: &mut Vec<(String, String)>) {
        for (key, value) in &node.props {
            if matches!(key.as_str(), "href" | "src" | "poster" | "slug" | "$slug") {
                continue;
            }
            let at = if whole { key } else { &node.id };
            texts(value, &mut |text| {
                out.extend(open_places(text).into_iter().map(|open| (at.clone(), open)));
            });
        }
        let said = node.content.iter().flat_map(|text| open_places(text));
        out.extend(said.map(|open| (node.id.clone(), open)));
        node.children
            .iter()
            .for_each(|child| visit(child, false, out));
    }
    let mut out = Vec::new();
    // The name of a page and what search engines read stand in no block.
    if let Doc::Page(page) = doc {
        let read = |key| page.seo.get(key).and_then(Value::as_str);
        let said = ["title", "description"].map(|key| (key, read(key)));
        for (at, text) in [("title", Some(&*page.title))].into_iter().chain(said) {
            let open = open_places(text.unwrap_or_default());
            out.extend(open.into_iter().map(|open| (at.to_owned(), open)));
        }
    }
    visit(&doc.node(), true, &mut out);
    out
}

/// `[price]` and `[opening hours]`, and neither `[1]`, nor a link or a picture
/// of Markdown, nor what stands in code.
pub(crate) fn open_places(text: &str) -> Vec<String> {
    let without = |text: &str, tag: &str| {
        let (open, close) = (format!("<{tag}"), format!("</{tag}>"));
        let mut parts = text.split(open.as_str());
        let mut out = parts.next().unwrap_or_default().to_owned();
        for part in parts {
            out.push_str(part.split_once(close.as_str()).map_or("", |(_, rest)| rest));
        }
        out
    };
    if !text.contains('[') {
        return Vec::new();
    }
    let text = match text.trim_start().starts_with('<') {
        true => gesso_render::rich_text_plain(&without(&without(text, "pre"), "code")),
        false => text.to_owned(),
    };
    let mut out = Vec::new();
    let mut rest = text.as_str();
    while let Some(start) = rest.find('[') {
        let before = rest[..start].chars().next_back();
        let behind = &rest[start + 1..];
        let Some(end) = behind.find([']', '[', '\n']) else {
            break;
        };
        let (said, after) = (&behind[..end], &behind[end..]);
        let is_place = after.starts_with(']')
            && !after[1..].starts_with(['(', '[', ':'])
            && !before.is_some_and(|c| c.is_alphanumeric() || matches!(c, '!' | ']' | '_'))
            && said.chars().filter(|c| c.is_alphabetic()).count() > 1
            && said.trim() == said
            && said.chars().count() + 2 <= LONGEST
            && !matches!(said.to_lowercase().as_str(), "sic");
        if is_place {
            out.push(format!("[{said}]"));
        }
        rest = after;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_in_brackets_is_found_and_other_brackets_are_not() {
        for (text, found) in [
            (
                "From [price] a month, call [phone number].",
                &["[price]", "[phone number]"][..],
            ),
            ("<p>From <b>[price]</b> a month</p>", &["[price]"]),
            ("<p>[</p><p>price]</p>", &[]),
            ("See the notes [1] and [x], he said [sic].", &[]),
            ("[our shop](/shop) ![a chair](/media/a.png) [ref]: x", &[]),
            ("list[index] and <3", &[]),
            (
                "<p>Call <code>get([key])</code></p><pre>[section]</pre>",
                &[],
            ),
            (
                "[Preis] und [Öffnungszeiten]",
                &["[Preis]", "[Öffnungszeiten]"],
            ),
        ] {
            assert_eq!(open_places(text), found, "{text}");
        }
        let long = format!("[{}]", "a word ".repeat(12));
        assert!(open_places(&long).is_empty());
    }
}
