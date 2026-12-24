//! From parsed content to what the site stores: field values, search settings
//! and page trees.

use super::clip;
use super::layout::{self, Block};
use super::site::Ids;
use crate::import::migrate::{
    dates, BundleCollection, BundleItem, BundlePage, Change, CollectionPlan, FieldKind,
    FieldMapping, FieldTarget, FieldValue, ImportBundle, ImportPlan, Layout, MediaRef, SeoFields,
    AUTHOR,
};
use gesso_core::changes::{extras_into_seo, NodeExtras};
use gesso_core::content::value::Problem;
use gesso_core::content::{value, Field, Node, MAX_NAME_LEN};
use gesso_core::zone::Zone;
use serde_json::{json, Map, Value};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};

/// Bytes of one text block. The editor sends a block as one change, and takes
/// up to 32 KB.
const MAX_BLOCK: usize = 24 * 1024;

/// A file of the import in the library.
#[derive(Debug, Clone)]
pub(super) struct File {
    pub id: String,
    pub ext: String,
    pub is_image: bool,
}

impl File {
    fn url(&self) -> String {
        format!("/media/{}.{}", self.id, self.ext)
    }
}

pub(super) struct Writer<'a> {
    pub bundle: &'a ImportBundle,
    pub plan: &'a ImportPlan,
    /// By media key.
    pub files: &'a HashMap<String, File>,
    /// Imported items, and the ones of the site that stand in for them, by
    /// collection and slug in the export.
    pub items: &'a Ids,
    /// Address of the published site, for pictures in links others share.
    pub public_url: &'a str,
    /// Where the days of the site begin.
    pub zone: Zone,
}

/// Content ready to store, and what is missing from it.
pub(super) struct Draft {
    pub data: Map<String, Value>,
    pub seo: Map<String, Value>,
    /// Dates that were only a day at the source: id of the field, and moment.
    pub days: Vec<(String, i64)>,
    pub lost: Lost,
}

/// What an item or a page could not keep, for the report.
#[derive(Default)]
pub(super) struct Lost {
    files: BTreeSet<String>,
    parts: Vec<String>,
}

impl Lost {
    pub fn part(&mut self, text: impl Into<String>) {
        self.parts.push(text.into());
    }

    /// Names of files that are not there.
    pub fn files(&self) -> &BTreeSet<String> {
        &self.files
    }

    /// `before` is what the entry says already.
    pub fn sentence(&self, before: Option<&str>) -> Option<String> {
        let mut all: Vec<String> = before.map(str::to_owned).into_iter().collect();
        all.extend(self.parts.iter().cloned());
        if !self.files.is_empty() {
            const SHOWN: usize = 5;
            let names: Vec<&str> = self.files.iter().take(SHOWN).map(String::as_str).collect();
            let more = match self.files.len().saturating_sub(SHOWN) {
                0 => String::new(),
                n => format!(" and {n} more"),
            };
            all.push(format!("Files missing here: {}{more}.", names.join(", ")));
        }
        (!all.is_empty()).then(|| all.join(" "))
    }
}

impl Draft {
    /// Leave out the values with problems. False when that changes nothing.
    pub fn without(&mut self, problems: &[Problem], fields: &[Field]) -> bool {
        let mut hit = false;
        for problem in problems {
            if let Some(key) = problem.field.strip_prefix("$seo.") {
                hit |= self.seo.remove(key).is_some();
                continue;
            }
            let key = problem.field.split(['.', '[']).next().unwrap_or("");
            if self.data.remove(key).is_some() {
                hit = true;
                let name = fields
                    .iter()
                    .find(|f| f.key == key)
                    .map_or(key, |f| f.name.as_str());
                self.lost
                    .part(format!("\"{name}\" was left empty. {}", problem.message));
            }
        }
        hit
    }
}

impl Writer<'_> {
    fn file_name(&self, key: &str) -> String {
        let known = self.bundle.media.iter().find(|m| m.key == key);
        known.map_or_else(|| key.to_owned(), |m| m.file_name.clone())
    }

    fn text(&self, html: &str, lost: &mut Lost) -> String {
        let missing = RefCell::new(Vec::new());
        let file = |key: &str| match self.files.get(key) {
            Some(file) => Change::To(file.url()),
            None => {
                missing.borrow_mut().push(self.file_name(key));
                Change::Remove
            }
        };
        let out = self.plan.text(html, &file);
        lost.files.extend(missing.into_inner());
        out
    }

    fn media(&self, one: &MediaRef, is_image: bool, lost: &mut Lost) -> Option<Value> {
        let file = self.files.get(&one.key);
        let fits = file.filter(|f| f.is_image || !is_image);
        if fits.is_none() {
            lost.files.insert(self.file_name(&one.key));
        }
        fits.map(|f| json!(f.id))
    }

    pub fn item(
        &self,
        plan: &CollectionPlan,
        collection: &BundleCollection,
        item: &BundleItem,
        fields: &[Field],
    ) -> Draft {
        let mut lost = Lost::default();
        let (mut data, mut days) = (Map::new(), Vec::new());
        for f in &plan.fields {
            if f.target == FieldTarget::Published {
                let raw = item.value(&f.source);
                let read = |v| f.reading.read(v, FieldKind::DateTime);
                if let Some(FieldValue::Text(raw)) = raw.filter(|v| read(v.clone()).is_none()) {
                    lost.part(format!(
                        "\"{}\" is no date, so it gets the day it is published.",
                        clip(&raw, 80)
                    ));
                }
            }
            let (FieldTarget::Existing { key, .. } | FieldTarget::New { key, .. }) = &f.target
            else {
                continue;
            };
            let Some(field) = fields.iter().find(|s| s.key == *key) else {
                continue;
            };
            let Some(value) = item.value(&f.source) else {
                continue;
            };
            let refers_to = collection
                .fields
                .iter()
                .find(|s| s.key == f.source)
                .and_then(|s| s.target.as_deref());
            let raw = match &value {
                FieldValue::Text(raw) => clip(raw, 80).to_owned(),
                _ => String::new(),
            };
            let value = match (&value, refers_to) {
                // The name of the writer, where there are no writers.
                (FieldValue::Refs(slugs), _) if f.source == AUTHOR && f.kind == FieldKind::Text => {
                    Some(json!(self.author_name(slugs)))
                }
                (FieldValue::Refs(slugs), Some(target)) => {
                    let ids = slugs
                        .iter()
                        .filter_map(|slug| self.items.get(&(target.to_owned(), slug.clone())));
                    let ids: Vec<&String> = ids.collect();
                    refs(field, &ids)
                }
                _ => self.value(value, f, field, &mut lost, &mut days),
            };
            match value {
                Some(value) => {
                    data.insert(key.clone(), value);
                }
                None if !matches!(f.kind, FieldKind::Ref | FieldKind::MultiRef)
                    && !field.field_type.refers()
                    && !is_media(f.kind) =>
                {
                    lost.part(match raw.as_str() {
                        "" => format!("\"{}\" has another kind of value there.", f.name),
                        raw => format!(
                            "\"{}\" was left empty, because \"{raw}\" does not fit there.",
                            f.name
                        ),
                    });
                }
                None => {}
            }
        }
        let seo = self.seo(&item.seo, item.image.as_ref(), &mut lost);
        Draft {
            data,
            seo,
            days,
            lost,
        }
    }

    fn author_name(&self, slugs: &[String]) -> String {
        let name = |slug: &String| {
            let known = self.bundle.authors.iter().find(|a| a.slug == *slug);
            known.map_or_else(|| slug.clone(), |a| a.name.clone())
        };
        slugs.iter().map(name).collect::<Vec<_>>().join(", ")
    }

    fn value(
        &self,
        value: FieldValue,
        of: &FieldMapping,
        field: &Field,
        lost: &mut Lost,
        days: &mut Vec<(String, i64)>,
    ) -> Option<Value> {
        let kind = super::site::kind_of(field.field_type)?;
        Some(match of.reading.read(value, kind)? {
            FieldValue::Text(text) if field.options.multiple => json!([text]),
            FieldValue::Text(text) | FieldValue::Date(text) => json!(text),
            FieldValue::RichText(html) => json!(self.text(&html, lost)),
            FieldValue::Number(n) => Value::Number(n),
            FieldValue::Bool(on) => json!(on),
            FieldValue::DateTime(ms) => {
                let at = dates::in_zone(ms, &self.zone);
                if dates::is_day(ms) {
                    days.push((field.id.clone(), at));
                }
                json!(value::utc_from_ms(at))
            }
            FieldValue::Media(one) => self.media(&one, kind == FieldKind::Image, lost)?,
            FieldValue::Gallery(list) => list
                .iter()
                .filter_map(|one| self.media(one, true, lost))
                .collect(),
            FieldValue::Choices(list) if field.options.multiple => json!(list),
            FieldValue::Choices(list) => json!(list.first()?),
            FieldValue::Refs(_) => return None,
            FieldValue::Json(value) => value,
        })
    }

    /// Whether an address is one of the old site.
    fn is_old(&self, address: &str) -> bool {
        let host = |raw: &str| {
            let url = url::Url::parse(raw).ok()?;
            let host = url.host_str()?.to_lowercase();
            Some(host.strip_prefix("www.").unwrap_or(&host).to_owned())
        };
        let old = self.bundle.site.url.as_deref().and_then(host);
        old.is_some() && host(address) == old
    }

    fn seo(
        &self,
        seo: &SeoFields,
        image: Option<&MediaRef>,
        lost: &mut Lost,
    ) -> Map<String, Value> {
        let mut out = Map::new();
        let mut text = |key: &str, value: &Option<String>, max: usize| {
            if let Some(value) = value.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
                let short: String = value.chars().filter(|c| *c != '\0').take(max).collect();
                out.insert(key.to_owned(), json!(short));
            }
        };
        text("title", &seo.title, 160);
        text("description", &seo.description, 500);
        // An address at the old site leads here now, so it says nothing more.
        let canonical = seo.canonical.clone().filter(|url| !self.is_old(url));
        text("canonical", &canonical, 2048);
        if seo.noindex {
            out.insert("noindex".into(), json!(true));
        }
        // The picture of the article itself is used without being asked for.
        let own = seo
            .image
            .as_ref()
            .filter(|i| Some(&i.key) != image.map(|i| &i.key));
        if let Some(one) = own {
            match self.files.get(&one.key).filter(|f| f.is_image) {
                Some(file) if !self.public_url.is_empty() => {
                    let url = format!("{}{}", self.public_url, file.url());
                    out.insert("social_image".into(), json!(url));
                }
                Some(_) => lost.part(
                    "Its own picture for social networks needs the address of this site, which is not set yet.",
                ),
                None => {
                    lost.files.insert(self.file_name(&one.key));
                }
            }
        }
        out
    }

    /// The tree of a page, with `list` below its text.
    pub fn page(&self, page: &BundlePage, list: Option<Block>, style: &[(&str, &str)]) -> Tree {
        let mut lost = Lost::default();
        let mut seo = self.seo(&page.seo, page.image.as_ref(), &mut lost);
        let (tree, extras) = match &page.layout {
            Some(layout) => {
                let (mut tree, mut extras) = self.blocks(layout, &mut lost);
                if let Some(list) = list {
                    extras.extend(list.extras);
                    let section = layout::section(vec![list.node]);
                    match tree.kind == "page" {
                        true => tree.children.push(section),
                        false => {
                            let first = std::mem::replace(&mut tree, layout::root(style));
                            tree.children = vec![first, section];
                        }
                    }
                }
                (tree, extras)
            }
            None => {
                let body = self.text(&page.body, &mut lost);
                let image = page.image.as_ref().and_then(|one| {
                    let file = self.files.get(&one.key).filter(|f| f.is_image);
                    if file.is_none() {
                        lost.files.insert(self.file_name(&one.key));
                    }
                    Some((file?.url(), one.alt.clone()))
                });
                let page =
                    layout::text_page(&page.title, image, split(&body, MAX_BLOCK), list, style);
                (page.node, page.extras)
            }
        };
        extras_into_seo(&mut seo, &extras);
        Tree {
            title: title(&page.title),
            tree,
            seo,
            lost,
        }
    }

    /// Blocks made from a web page, with files and links in place.
    fn blocks(&self, layout: &Layout, lost: &mut Lost) -> (Node, NodeExtras) {
        fn texts(node: &mut Node, change: &mut dyn FnMut(&str) -> String) {
            if let Some(text) = node.text.as_mut().filter(|t| t.contains('<')) {
                *text = change(text);
            }
            for child in &mut node.children {
                texts(child, change);
            }
        }
        let mut tree = layout.tree.clone();
        texts(&mut tree, &mut |html| self.text(html, lost));
        let mut extras = layout.extras.clone();
        for props in extras.values_mut() {
            for key in ["src", "href"] {
                let Some(old) = props.get(key).and_then(Value::as_str) else {
                    continue;
                };
                let missing = RefCell::new(None);
                let file = |key: &str| match self.files.get(key) {
                    Some(file) => Change::To(file.url()),
                    None => {
                        *missing.borrow_mut() = Some(self.file_name(key));
                        Change::Remove
                    }
                };
                let change = self.plan.link(old, &file);
                lost.files.extend(missing.into_inner());
                match change {
                    Change::Keep => {}
                    Change::To(new) => {
                        props.insert(key.into(), json!(new));
                    }
                    Change::Remove => {
                        props.remove(key);
                    }
                }
            }
        }
        (tree, extras)
    }
}

fn is_media(kind: FieldKind) -> bool {
    matches!(
        kind,
        FieldKind::Image | FieldKind::Gallery | FieldKind::File
    )
}

fn refs(field: &Field, ids: &[&String]) -> Option<Value> {
    let first = ids.first()?;
    Some(match super::site::kind_of(field.field_type)? {
        FieldKind::Ref => json!(first),
        FieldKind::MultiRef => json!(ids),
        _ => return None,
    })
}

pub(super) struct Tree {
    pub title: String,
    pub tree: Node,
    pub seo: Map<String, Value>,
    pub lost: Lost,
}

/// A name every page and collection can have.
pub(super) fn title(raw: &str) -> String {
    let clean: String = raw.chars().filter(|c| !c.is_control()).collect();
    match clip(clean.trim(), MAX_NAME_LEN) {
        "" => "Untitled".to_owned(),
        title => title.to_owned(),
    }
}

/// Cut cleaned HTML into pieces of at most `max` bytes, between blocks where
/// that is possible and inside of one only when it is larger than that itself.
pub(super) fn split(html: &str, max: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for piece in pieces(html) {
        let mut parts = vec![piece.to_owned()];
        if piece.len() > max {
            parts = cut(piece, max);
        }
        for part in parts {
            match out.last_mut() {
                Some(last) if last.len() + part.len() <= max => last.push_str(&part),
                _ if part.trim().is_empty() => {}
                _ => out.push(part),
            }
        }
    }
    out
}

/// Split one element into several of its kind, or a text at a space.
fn cut(piece: &str, max: usize) -> Vec<String> {
    let inside = piece
        .strip_prefix('<')
        .and_then(|rest| rest.split_once('>'))
        .and_then(|(open, rest)| {
            let name = open.split_whitespace().next()?;
            let close = format!("</{name}>");
            Some((
                format!("<{open}>"),
                rest.strip_suffix(&close)?,
                close.clone(),
            ))
        });
    if let Some((open, inner, close)) = inside {
        let room = max.saturating_sub(open.len() + close.len()).max(64);
        return split(inner, room)
            .into_iter()
            .map(|part| format!("{open}{part}{close}"))
            .collect();
    }
    let mut out = Vec::new();
    let mut rest = piece;
    while rest.len() > max {
        let head = clip(rest, max);
        let at = head
            .rfind(char::is_whitespace)
            .map_or(head.len(), |i| i + 1);
        let (first, after) = rest.split_at(at.max(1).min(rest.len()));
        out.push(first.to_owned());
        rest = after;
    }
    out.push(rest.to_owned());
    out
}

/// The elements and texts at the top of a piece of cleaned HTML, which closes
/// everything it opens.
fn pieces(html: &str) -> Vec<&str> {
    const EMPTY: &[&str] = &["br", "hr", "img", "wbr", "col", "source"];
    let mut out = Vec::new();
    let (mut depth, mut from, mut at) = (0usize, 0, 0);
    while let Some(open) = html[at..].find('<').map(|i| at + i) {
        let Some(end) = html[open..].find('>').map(|i| open + i + 1) else {
            break;
        };
        let tag = &html[open + 1..end - 1];
        let name = tag
            .trim_start_matches('/')
            .split(|c: char| c.is_whitespace() || c == '/')
            .next()
            .unwrap_or("");
        let is_empty = EMPTY.contains(&name);
        if depth == 0 && !tag.starts_with('/') && open > from {
            out.push(&html[from..open]);
            from = open;
        }
        match (tag.starts_with('/'), is_empty) {
            (true, _) => depth = depth.saturating_sub(1),
            (false, true) => {}
            (false, false) => depth += 1,
        }
        at = end;
        if depth == 0 {
            out.push(&html[from..end]);
            from = end;
        }
    }
    if from < html.len() {
        out.push(&html[from..]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_text_is_cut_between_its_blocks() {
        let p = |c: &str, n: usize| format!("<p>{}</p>", c.repeat(n));
        let html = format!("{}{}<hr>{}", p("a", 40), p("b", 40), p("c", 40));
        assert_eq!(split(&html, 1000), std::slice::from_ref(&html));
        assert_eq!(
            split(&html, 100),
            [format!("{}{}<hr>", p("a", 40), p("b", 40)), p("c", 40)]
        );
        assert_eq!(split("", 100), Vec::<String>::new());
        assert_eq!(split(" plain ", 100), [" plain "]);
    }

    #[test]
    fn a_block_that_is_too_long_becomes_several() {
        let item = |n: usize| format!("<li>number <strong>{n:03}</strong></li>");
        let list: String = (0..20).map(item).collect();
        let parts = split(&format!("<p>Before</p><ol start=\"3\">{list}</ol>"), 200);
        assert!(parts.len() > 3, "{parts:?}");
        assert!(parts.iter().all(|p| p.len() <= 200), "{parts:?}");
        assert!(parts[1].starts_with("<ol start=\"3\"><li>") && parts[1].ends_with("</li></ol>"));
        let joined = parts.concat();
        for n in 0..20 {
            assert_eq!(joined.matches(&item(n)).count(), 1, "{n}");
        }
        let words = "word &amp; ".repeat(100);
        let parts = split(&format!("<p>{words}</p>"), 120);
        assert!(parts.iter().all(|p| p.len() <= 120 && p.starts_with("<p>")));
        let text = parts.concat().replace("</p><p>", "");
        assert_eq!(text, format!("<p>{words}</p>"));
        assert!(!parts.iter().any(|p| p.ends_with("&am</p>")));
    }

    #[test]
    fn names_fit_everywhere() {
        assert_eq!(title(" A\nB "), "AB");
        assert_eq!(title("\u{0}"), "Untitled");
        assert!(title(&"ä".repeat(500)).len() <= MAX_NAME_LEN);
    }
}
