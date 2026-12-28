//! RSS 2.0, RSS 1.0 and Atom feeds: the last resort when a site has no export.

use super::assets::Assets;
use super::build::{Budget, Parts};
use super::bundle::*;
use super::notes::NoteKind;
use super::table::{self, columns, path_of, Keyed, Row, Table};
use super::xml::{local, Tag, Token, Xml};
use super::{markup, Limits, ParseError};
use serde_json::{Map, Value};
use std::io::Read;
use url::Url;

#[derive(Default)]
struct Entry {
    title: String,
    link: String,
    id: String,
    summary: String,
    content: String,
    published: String,
    updated: String,
    authors: Vec<Value>,
    terms: Vec<Value>,
    image: String,
}

pub fn read<R: Read>(
    input: R,
    limits: &Limits,
    budget: &mut Budget,
    mut assets: Assets,
) -> Result<ImportBundle, ParseError> {
    let mut xml = Xml::new(input, limits);
    let mut site = SiteInfo::default();
    let mut link = String::new();
    let mut entries = Vec::new();
    let mut format = Format::Rss;
    loop {
        let tag = match xml.next()? {
            Token::Start(tag) => tag,
            Token::Eof => break,
            Token::End | Token::Text(_) => continue,
        };
        match local(&tag.name) {
            "feed" => format = Format::Atom,
            "rss" | "RDF" | "channel" => {}
            "item" | "entry" => {
                let entry = read_entry(&mut xml)?;
                budget.item()?;
                budget.text(entry.content.len() + entry.summary.len() + entry.title.len())?;
                entries.push(entry);
            }
            "title" if site.title.is_empty() => site.title = markup::plain(&xml.text()?),
            "description" | "subtitle" if site.description.is_empty() => {
                site.description = markup::plain(&xml.text()?);
            }
            "language" => site.language = super::build::some(&xml.text()?),
            // `atom:link rel="self"` is the feed, not the site.
            "link" => match href(&tag) {
                Some(href) => {
                    if link.is_empty() && matches!(tag.attr("rel"), None | Some("alternate")) {
                        href.clone_into(&mut link);
                    }
                    xml.skip()?;
                }
                None => {
                    let text = xml.text()?;
                    if link.is_empty() {
                        text.trim().clone_into(&mut link);
                    }
                }
            },
            _ => xml.skip()?,
        }
    }
    if assets.site().is_none() {
        assets.set_site(Url::parse(&link).ok().filter(Url::has_host));
    }
    site.url = assets
        .site()
        .map(|u| u.as_str().trim_end_matches('/').to_owned());
    let count = entries.len();
    let cut = entries
        .iter()
        .filter(|e| e.content.is_empty() && !e.summary.is_empty())
        .count();
    let rows = entries.into_iter().map(row).collect();
    let (names, rows) = columns(rows, 100);
    let table = Table {
        name: "Posts".into(),
        kind: CollectionKind::Posts,
        names,
        rows,
        status: Status::Published,
        folder: None,
    };
    let mut parts = Parts::new(format);
    parts.site = site;
    table::convert(vec![table], &mut parts, limits, budget, &mut assets)?;
    if count > 0 {
        assets.notes.add_many(
            NoteKind::File,
            "feed",
            "A feed usually holds only the newest articles, and no pages. Check that nothing is missing.",
            None,
            count,
        );
    }
    if cut > 0 {
        assets.notes.add_many(
            NoteKind::File,
            "summaries",
            "The feed holds only a summary of these articles, not their text.",
            None,
            cut,
        );
    }
    parts.finish(assets)
}

/// The releases in a feed of GitHub, by the names of their tags, and whether the
/// notes of each have a heading "Security". The newest ones come first.
pub(crate) fn releases(feed: &[u8]) -> Result<Vec<(String, bool)>, ParseError> {
    let limits = Limits {
        max_input: 8 << 20,
        max_text: 4 << 20,
        ..Limits::default()
    };
    let mut xml = Xml::new(feed, &limits);
    loop {
        match xml.next()? {
            Token::Start(tag) if local(&tag.name) == "feed" => break,
            Token::Start(_) | Token::Eof => return Err(ParseError::Unknown),
            Token::End | Token::Text(_) => {}
        }
    }
    let mut found = Vec::new();
    loop {
        match xml.next()? {
            Token::Start(tag) if local(&tag.name) == "entry" => {
                let entry = read_entry(&mut xml)?;
                if let Some((_, tag)) = entry.link.rsplit_once("/releases/tag/") {
                    found.push((tag.to_owned(), has_heading(&entry.content, "security")));
                }
            }
            Token::Start(_) => xml.skip()?,
            Token::Eof => return Ok(found),
            Token::End | Token::Text(_) => {}
        }
    }
}

fn has_heading(html: &str, name: &str) -> bool {
    let mut rest = html;
    while let Some((_, after)) = rest.split_once("<h") {
        rest = after;
        let Some((words, _)) = after
            .strip_prefix(['1', '2', '3', '4', '5', '6'])
            .and_then(|tag| tag.split_once('>'))
            .and_then(|(_, inside)| inside.split_once("</h"))
        else {
            continue;
        };
        if markup::plain(words).trim().eq_ignore_ascii_case(name) {
            return true;
        }
    }
    false
}

fn href(tag: &Tag) -> Option<&str> {
    tag.attr("href").filter(|h| !h.is_empty())
}

fn read_entry<R: Read>(xml: &mut Xml<R>) -> Result<Entry, ParseError> {
    let mut e = Entry::default();
    loop {
        let tag = match xml.next()? {
            Token::Start(tag) => tag,
            Token::End | Token::Eof => return Ok(e),
            Token::Text(_) => continue,
        };
        let prefix = tag.name.split_once(':').map_or("", |(p, _)| p);
        match (prefix, local(&tag.name)) {
            ("" | "atom", "title") => {
                let text = xml.text()?;
                e.title = match tag.attr("type") {
                    Some("html") | None => markup::plain(&text),
                    _ => text,
                };
            }
            (_, "link") => match href(&tag) {
                Some(href) => {
                    if e.link.is_empty() && matches!(tag.attr("rel"), None | Some("alternate")) {
                        href.clone_into(&mut e.link);
                    }
                    if tag.attr("rel") == Some("enclosure") {
                        picture(&mut e, &tag, href);
                    }
                    xml.skip()?;
                }
                None => {
                    let text = xml.text()?;
                    if e.link.is_empty() {
                        text.trim().clone_into(&mut e.link);
                    }
                }
            },
            (_, "guid" | "id") => {
                let text = xml.text()?;
                text.trim().clone_into(&mut e.id);
                // A permanent id is the address when there is no link.
                if e.link.is_empty()
                    && tag.attr("isPermaLink") != Some("false")
                    && text.starts_with("http")
                {
                    text.trim().clone_into(&mut e.link);
                }
            }
            ("content", "encoded") => e.content = xml.text()?,
            ("" | "atom", "content") => {
                e.content = match tag.attr("type") {
                    Some("xhtml") => xml.markup()?,
                    Some("text") => markup::escape_text(&xml.text()?),
                    _ => xml.text()?,
                };
            }
            ("" | "atom", "description" | "summary") => {
                e.summary = match tag.attr("type") {
                    Some("xhtml") => xml.markup()?,
                    _ => xml.text()?,
                };
            }
            (_, "pubDate" | "published" | "date" | "issued") => e.published = xml.text()?,
            (_, "updated" | "modified") => e.updated = xml.text()?,
            (_, "creator") => push_name(&mut e.authors, &xml.text()?),
            ("" | "atom", "author") => {
                let (mut name, mut text) = (String::new(), String::new());
                loop {
                    match xml.next()? {
                        Token::Start(t) if local(&t.name) == "name" => name = xml.text()?,
                        Token::Start(_) => xml.skip()?,
                        Token::Text(t) => text.push_str(&t),
                        Token::End | Token::Eof => break,
                    }
                }
                // RSS: `ann@example.com (Ann Lee)`.
                let inner = text
                    .split_once('(')
                    .and_then(|(_, r)| r.split_once(')'))
                    .map(|(n, _)| n.to_owned());
                push_name(
                    &mut e.authors,
                    &inner.unwrap_or(if name.is_empty() { text } else { name }),
                );
            }
            (_, "category" | "subject") => {
                let label = tag
                    .attr("label")
                    .or_else(|| tag.attr("term"))
                    .map(str::to_owned);
                let text = xml.text()?;
                push_name(&mut e.terms, &label.unwrap_or(text));
            }
            ("" | "media", "enclosure" | "thumbnail" | "content") => {
                if let Some(url) = tag.attr("url") {
                    picture(&mut e, &tag, url);
                }
                xml.skip()?;
            }
            _ => xml.skip()?,
        }
    }
}

fn push_name(list: &mut Vec<Value>, name: &str) {
    let name = markup::plain(name);
    if !name.is_empty() && list.len() < 100 {
        list.push(name.into());
    }
}

fn picture(e: &mut Entry, tag: &Tag, url: &str) {
    let is_image = tag.name.ends_with("thumbnail")
        || tag.attr("medium") == Some("image")
        || tag.attr("type").is_some_and(|t| t.starts_with("image/"));
    if is_image && e.image.is_empty() {
        url.clone_into(&mut e.image);
    }
}

fn row(e: Entry) -> Keyed {
    let address = path_of(&e.link);
    let slug = address
        .as_deref()
        .and_then(|a| a.trim_matches('/').rsplit('/').next())
        .map(|s| s.split('.').next().unwrap_or(s).to_owned())
        .filter(|s| !s.is_empty());
    let mut map = Map::new();
    let mut put = |key: &str, value: String| {
        if !value.trim().is_empty() {
            map.insert(key.to_owned(), value.into());
        }
    };
    put("title", e.title);
    put("published", e.published);
    put("updated", e.updated);
    put("image", e.image);
    let has_content = !e.content.trim().is_empty();
    if has_content {
        put("excerpt", e.summary.clone());
    }
    let body = if has_content { e.content } else { e.summary };
    map.insert("author".into(), Value::Array(e.authors));
    map.insert("categories".into(), Value::Array(e.terms));
    let row = Row {
        id: if e.id.is_empty() { e.link } else { e.id },
        slug,
        address,
        body: Some(body),
        ..Row::default()
    };
    (row, map)
}
