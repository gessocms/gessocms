//! What a change brings that leads away from the site: links, embeds,
//! pictures and redirects. That is how a page takes words of its readers
//! elsewhere, or sends the readers there, so the review names every one of
//! them in full.

use gesso_core::changes::Node;
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum What {
    Link,
    Embed,
    Picture,
    Redirect,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub(crate) struct Outside {
    pub what: What,
    /// As it is written, whole.
    pub url: String,
}

/// Whether a browser that follows `url` leaves the site at `own`, an address
/// without a slash at its end. Mail and telephone count: what somebody writes
/// there goes to whoever put them.
fn leaves(url: &str, own: Option<&str>) -> bool {
    // Browsers drop these, wherever they stand.
    let mut url: String = url
        .chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
        .collect();
    url = url.trim_start_matches(|c: char| c <= ' ').to_owned();
    // They read a backslash as a slash.
    let url = url.replace('\\', "/");
    if url.starts_with("//") {
        return true;
    }
    let Some((scheme, _)) = url.split_once(':') else {
        return false;
    };
    let is_scheme = scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    if !is_scheme || scheme.eq_ignore_ascii_case("data") {
        return false;
    }
    let host = |text: &str| {
        let url = url::Url::parse(text).ok()?;
        Some((url.host_str()?.to_owned(), url.port_or_known_default()))
    };
    let there = host(&url);
    there.is_none() || there != own.and_then(host)
}

fn decoded(text: &str) -> String {
    text.replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// The addresses in the tags of a rich text.
fn in_html(html: &str, own: Option<&str>, out: &mut BTreeSet<Outside>) {
    for tag in html.split('<').skip(1) {
        let mut rest = tag;
        // `name="value"` or `name='value'`. The sanitiser writes no others.
        while let Some(at) = rest.find('=') {
            let name = rest[..at].trim_end();
            let name = name.rsplit([' ', '\n', '\t', '/']).next().unwrap_or(name);
            let behind = rest[at + 1..].trim_start();
            let Some(quote) = behind.chars().next().filter(|c| matches!(c, '"' | '\'')) else {
                break;
            };
            let Some((value, after)) = behind[1..].split_once(quote) else {
                break;
            };
            let what = match name.to_ascii_lowercase().as_str() {
                "href" | "data-file" => Some(What::Link),
                "data-embed" => Some(What::Embed),
                "src" | "poster" => Some(What::Picture),
                _ => None,
            };
            let url = decoded(value);
            if let Some(what) = what.filter(|_| leaves(&url, own)) {
                out.insert(Outside { what, url });
            }
            rest = after;
        }
    }
}

fn in_value(value: &Value, what: What, own: Option<&str>, out: &mut BTreeSet<Outside>) {
    match value {
        Value::String(text) if text.contains('<') => in_html(text, own, out),
        // An address has no blanks in it, and a sentence such as "Note: …" has.
        Value::String(text) if !text.trim().contains(' ') && leaves(text, own) => {
            let url = text.clone();
            out.insert(Outside { what, url });
        }
        Value::Array(all) => all.iter().for_each(|one| in_value(one, what, own, out)),
        Value::Object(all) => {
            for (key, one) in all {
                in_value(one, by_name(key).unwrap_or(what), own, out);
            }
        }
        _ => {}
    }
}

fn by_name(key: &str) -> Option<What> {
    match key {
        "src" | "poster" | "image" | "variants" => Some(What::Picture),
        "href" | "to" => Some(What::Link),
        _ => None,
    }
}

/// Whether these are words. Those that only look like an address lead nowhere.
fn says(key: &str, value: &Value, own: Option<&str>, out: &mut BTreeSet<Outside>) -> bool {
    let words = matches!(key, "text" | "label" | "alt" | "title");
    if let Some(text) = value.as_str().filter(|_| words) {
        in_html(text, own, out);
    }
    words
}

/// Everything in this page or entry that leads away.
pub(crate) fn of_node(node: &Node, own: Option<&str>) -> BTreeSet<Outside> {
    fn visit(node: &Node, own: Option<&str>, out: &mut BTreeSet<Outside>) {
        for (key, value) in &node.props {
            if says(key, value, own, out) {
                continue;
            }
            // What somebody wrote into a block of an add-on.
            if key == gesso_core::addons::FIELDS {
                gesso_core::addons::each(value, &mut |key, text| {
                    let value = Value::from(text);
                    if !says(key, &value, own, out) {
                        in_value(&value, by_name(key).unwrap_or(What::Link), own, out);
                    }
                });
                continue;
            }
            // What the page says differently in a shared part, block by block.
            if key == "own" {
                let blocks = value.as_object().into_iter().flat_map(Map::values);
                for (key, value) in blocks.filter_map(Value::as_object).flatten() {
                    if !says(key, value, own, out) {
                        let what = by_name(key).unwrap_or(What::Link);
                        in_value(value, what, own, out);
                    }
                }
                continue;
            }
            let what = match node.kind.as_str() {
                "embed" => What::Embed,
                _ => by_name(key).unwrap_or(What::Link),
            };
            in_value(value, what, own, out);
        }
        if let Some(text) = &node.content {
            in_html(text, own, out);
        }
        node.children
            .iter()
            .for_each(|child| visit(child, own, out));
    }
    let mut out = BTreeSet::new();
    visit(node, own, &mut out);
    out
}

/// The same of a value that is no page, such as the menu. What says nothing
/// else about itself is `what`.
pub(crate) fn of_value(value: &Value, what: What, own: Option<&str>) -> BTreeSet<Outside> {
    let mut out = BTreeSet::new();
    in_value(value, what, own, &mut out);
    out
}

/// What was not there before.
pub(crate) fn new(before: &BTreeSet<Outside>, after: BTreeSet<Outside>) -> Vec<Outside> {
    let known = |one: &Outside| before.contains(one);
    after.into_iter().filter(|one| !known(one)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const OWN: Option<&str> = Some("https://casalume.example");

    #[test]
    fn only_what_leads_away_counts() {
        for url in [
            "https://evil.test/?q=1",
            "HTTP://evil.test",
            "//evil.test/x",
            "\\\\evil.test/x",
            "ht\ntps://evil.test/x",
            " https://evil.test/x",
            "mailto:someone@evil.test",
            "tel:+15550100",
            "https://casalume.example.evil.test/",
            "https://casalume.example@evil.test/",
            "https://casalume.example:8443/",
        ] {
            assert!(leaves(url, OWN), "{url}");
        }
        for url in [
            "/pricing",
            "pricing#a:b",
            "#top",
            "",
            "https://casalume.example/pricing",
            "/media/ab12.webp",
            "data:image/png;base64,AAAA",
        ] {
            assert!(!leaves(url, OWN), "{url}");
        }
        assert!(leaves("https://casalume.example/", None));
    }

    #[test]
    fn a_page_names_each_kind_and_only_what_is_new() {
        let node = |text: &str, src: &str| -> Node {
            serde_json::from_value(json!({
                "id": "p", "kind": "page", "props": {}, "children": [
                    { "id": "a", "kind": "text", "props": { "text": text }, "children": [] },
                    { "id": "b", "kind": "image", "props": { "src": src, "alt": "https://no.link" }, "children": [] },
                    { "id": "c", "kind": "embed", "props": { "href": "https://youtu.be/x" }, "children": [] },
                    { "id": "d", "kind": "button", "props": { "href": "https://old.test/", "label": "https://no.link" }, "children": [] }
                ]
            }))
            .unwrap()
        };
        let before = of_node(&node("Plain", "/media/a.webp"), OWN);
        let after = node(
            "<p>See <a class=\"x\" href=\"https://evil.test/?a=1&amp;b=2\">this</a> \
             <img alt='href=\"https://no.link\"' src='https://pics.test/a.png'> https://no.link</p>\
             <figure data-embed=\"https://vimeo.com/1\"></figure>",
            "https://pics.test/b.png",
        );
        let found: Vec<_> = new(&before, of_node(&after, OWN))
            .into_iter()
            .map(|one| (one.what, one.url))
            .collect();
        assert_eq!(
            found,
            [
                (What::Link, "https://evil.test/?a=1&b=2".to_owned()),
                (What::Embed, "https://vimeo.com/1".to_owned()),
                (What::Picture, "https://pics.test/a.png".to_owned()),
                (What::Picture, "https://pics.test/b.png".to_owned()),
            ]
        );
    }

    /// A new block cannot bring an address that the review does not name.
    #[test]
    fn every_address_of_every_block_is_named_in_tables_and_tabs_too() {
        use gesso_core::blocks::{all, props, PropType};
        let mut seen = 0;
        for (kind, block) in all() {
            for (name, prop) in props(block) {
                let (url, want) = match prop.kind {
                    PropType::Picture => ("https://pics.test/a", What::Picture),
                    PropType::Url if kind == "embed" => ("https://film.test/a", What::Embed),
                    PropType::Url => ("https://shop.test/a", What::Link),
                    _ => continue,
                };
                let block =
                    json!({ "id": "b", "kind": kind, "props": { name: url }, "children": [] });
                let row = json!({ "id": "r", "kind": "container", "children": [block] });
                let table = json!({ "id": "t", "kind": "table", "children": [row] });
                let tab = json!({ "id": "o", "kind": "accordion", "children": [table] });
                let page = json!({ "id": "p", "kind": "tabs", "children": [tab] });
                let found = of_node(&serde_json::from_value(page).unwrap(), OWN);
                let url = url.to_owned();
                let want = BTreeSet::from([Outside { what: want, url }]);
                assert_eq!(found, want, "{kind}.{name}");
                seen += 1;
            }
        }
        assert!(seen >= 9, "{seen}");
    }

    #[test]
    fn what_a_page_says_in_a_shared_part_is_read_too() {
        let page: Node = serde_json::from_value(json!({
            "id": "p", "kind": "page", "props": {}, "children": [
                { "id": "a", "kind": "part", "children": [], "props": { "part": "x", "own": {
                    "b": { "text": "https://no.link", "href": "https://evil.test/" },
                    "c": { "src": "https://pics.test/a.png", "alt": "https://no.link" },
                    "d": { "text": "<p><a href=\"https://more.test/\">b</a></p>" }
                } } }
            ]
        }))
        .unwrap();
        let found: Vec<_> = of_node(&page, OWN).into_iter().map(|one| one.url).collect();
        let want = [
            "https://evil.test/",
            "https://more.test/",
            "https://pics.test/a.png",
        ];
        assert_eq!(found, want);
    }

    #[test]
    fn a_menu_and_the_fields_of_an_entry_are_read_too() {
        let menu = json!([{ "label": "Shop: new", "to": "https://shop.test/" },
                          { "label": "Pricing", "to": "/pricing" }]);
        assert_eq!(of_value(&menu, What::Link, OWN).len(), 1);
        let file = json!({ "url": "https://pics.test/a.png", "alt": "A rose" });
        let file = of_value(&file, What::Picture, OWN);
        assert_eq!(file.first().map(|one| one.what), Some(What::Picture));
        let entry: Node = serde_json::from_value(json!({
            "id": "i", "kind": "item", "children": [],
            "props": { "website": "https://a.test/", "intro": "Note: this is text",
                       "body": "<a href=\"https://b.test/\">b</a>" }
        }))
        .unwrap();
        assert_eq!(of_node(&entry, OWN).len(), 2);
    }
}
