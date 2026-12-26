//! From parsed content to what the site stores: field values, search settings
//! and page trees.

use super::clip;
use super::layout::{self, Block};
use super::site::Ids;
use crate::import::migrate::{
    dates, split, BundleCollection, BundleItem, BundlePage, Change, CollectionPlan, FieldKind,
    FieldMapping, FieldTarget, FieldValue, ImportBundle, ImportPlan, Layout, MediaRef, Reading,
    SeoFields, AUTHOR, MAX_BLOCK,
};
use gesso_core::changes::{extras_into_seo, NodeExtras};
use gesso_core::content::value::Problem;
use gesso_core::content::{value, Field, Node, MAX_NAME_LEN};
use gesso_core::zone::Zone;
use serde_json::{json, Map, Value};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};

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
    /// Forms of the site by their key in the export.
    pub forms: &'a BTreeMap<String, String>,
    /// Values for names of the old theme that the site does not have.
    pub plain: &'a BTreeMap<String, String>,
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
        let kind = super::site::kind_of(field.field_type);
        let value = of.reading.read(value, kind)?;
        if let FieldValue::Rows(rows) = value {
            return Some(self.rows(rows, field, lost));
        }
        if let FieldValue::DateTime(ms) = value {
            if dates::is_day(ms) {
                days.push((field.id.clone(), dates::in_zone(ms, &self.zone)));
            }
        }
        self.plain(value, kind, field.options.multiple, lost)
    }

    /// Rows of a repeater, with what its fields take.
    fn rows(
        &self,
        rows: Vec<BTreeMap<String, FieldValue>>,
        field: &Field,
        lost: &mut Lost,
    ) -> Value {
        let mut unknown = BTreeSet::new();
        let mut out = Vec::new();
        for row in rows
            .into_iter()
            .take(gesso_core::content::value::MAX_ENTRIES)
        {
            let mut made = Map::new();
            for (key, value) in row {
                let Some(sub) = field.options.fields.iter().find(|s| s.key == key) else {
                    unknown.insert(key);
                    continue;
                };
                let kind = super::site::kind_of(sub.field_type);
                let value = Reading::default().read(value, kind);
                let value = value.and_then(|v| self.plain(v, kind, sub.options.multiple, lost));
                if let Some(value) = value {
                    made.insert(key, value);
                }
            }
            if !made.is_empty() {
                out.push(Value::Object(made));
            }
        }
        if !unknown.is_empty() {
            let names: Vec<String> = unknown.into_iter().collect();
            lost.part(format!(
                "\"{}\" has no place for: {}.",
                field.name,
                names.join(", ")
            ));
        }
        Value::Array(out)
    }

    fn plain(
        &self,
        value: FieldValue,
        kind: FieldKind,
        is_multiple: bool,
        lost: &mut Lost,
    ) -> Option<Value> {
        Some(match value {
            FieldValue::Text(text) if is_multiple => json!([text]),
            FieldValue::Text(text) | FieldValue::Date(text) => json!(text),
            FieldValue::RichText(html) => json!(self.text(&html, lost)),
            FieldValue::Number(n) => Value::Number(n),
            FieldValue::Bool(on) => json!(on),
            FieldValue::DateTime(ms) => json!(value::utc_from_ms(dates::in_zone(ms, &self.zone))),
            FieldValue::Media(one) => self.media(&one, kind == FieldKind::Image, lost)?,
            FieldValue::Gallery(list) => list
                .iter()
                .filter_map(|one| self.media(one, true, lost))
                .collect(),
            FieldValue::Choices(list) if is_multiple => json!(list),
            FieldValue::Choices(list) => json!(list.first()?),
            FieldValue::Refs(_) | FieldValue::Rows(_) => return None,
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
    pub fn blocks(&self, layout: &Layout, lost: &mut Lost) -> (Node, NodeExtras) {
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
        if !self.plain.is_empty() {
            restyle(&mut tree, self.plain);
        }
        let mut extras = layout.extras.clone();
        for props in extras.values_mut() {
            if let Some(form) = props.remove("form") {
                let id = form.as_str().and_then(|key| self.forms.get(key));
                match id {
                    Some(id) => {
                        props.insert("form".into(), json!(id));
                    }
                    None => lost.part("A form is missing. Choose one there."),
                }
            }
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

/// Values instead of names in the styles of `node`.
fn restyle(node: &mut Node, plain: &BTreeMap<String, String>) {
    for value in node.style.values_mut() {
        let Some(old) = value.as_str().filter(|v| v.contains("var(")) else {
            continue;
        };
        let mut new = old.to_owned();
        for (name, value) in plain {
            new = new.replace(name, value);
        }
        if new != old {
            *value = json!(new);
        }
    }
    node.children.iter_mut().for_each(|c| restyle(c, plain));
}

fn is_media(kind: FieldKind) -> bool {
    matches!(
        kind,
        FieldKind::Image | FieldKind::Gallery | FieldKind::File
    )
}

fn refs(field: &Field, ids: &[&String]) -> Option<Value> {
    let first = ids.first()?;
    Some(match super::site::kind_of(field.field_type) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_fit_everywhere() {
        assert_eq!(title(" A\nB "), "AB");
        assert_eq!(title("\u{0}"), "Untitled");
        assert!(title(&"ä".repeat(500)).len() <= MAX_NAME_LEN);
    }
}
