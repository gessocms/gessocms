//! Pages of a site as a template file: what a site stores, with the names of a
//! file in place of its ids. Head code, analytics, web fonts, mail addresses of
//! forms, redirects and people never go into one.

use super::build::{self, build, is_media, media_in, SEO};
use super::fit::Site;
use super::open::{name_ok, open};
use super::{
    FilePicture, Label, Left, Notes, Refused, TemplateFile, TemplatePart, DOCUMENT, FORMAT,
    MAX_FILE, MAX_ITEMS, MAX_PICTURE, MAX_PICTURES, PICTURES,
};
use crate::http::wire::{Fail, Res};
use crate::http::{ApiError, AppState};
use crate::import::{convert, EditorNode};
use crate::media::sniff::Kind;
use crate::media::store::{is_hash, parse_name, FileName};
use crate::templates::{
    TemplateCollection, TemplateField, TemplateForm, TemplateItem, TemplateLayout, TemplateNode,
    TemplatePage,
};
use gesso_core::blocks::{self, PropType};
use gesso_core::changes::extras_from_seo;
use gesso_core::content::{address, Collection, FieldOptions, FieldType, Page, Shape};
use gesso_core::parts;
use gesso_db::published::{ItemQuery, PublishedItem};
use gesso_db::DbError;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Write;

/// What goes into the file.
pub(super) struct Wanted {
    pub label: Label,
    /// Ids of pages. Empty takes the whole site.
    pub pages: Vec<String>,
    pub look: bool,
    /// Also the newest published entries of its content types.
    pub entries: bool,
}

pub(super) struct Exported {
    pub file: TemplateFile,
    pub notes: Notes,
    pub zip: Vec<u8>,
}

pub(super) async fn export(state: &AppState, site: &str, wanted: Wanted) -> Res<Exported> {
    let mut notes = Notes::default();
    let whole = wanted.pages.is_empty();
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let mut pages = Vec::new();
    if whole {
        drop(conn);
        pages = gesso_db::pages::list(&state.pool, site).await?;
        conn = state.pool.acquire().await.map_err(DbError::from)?;
    }
    for id in &wanted.pages {
        let page = gesso_db::pages::get_in(&mut conn, id).await?;
        let page = page.filter(|page| page.site_id == site && page.has_address());
        pages.push(page.ok_or_else(ApiError::not_found)?);
    }
    if pages.len() > super::MAX_PAGES {
        let why = format!("Choose at most {} pages.", super::MAX_PAGES);
        return Err(Fail::field("pages", why));
    }
    if pages.is_empty() {
        return Err(Fail::field("pages", "There are no pages yet."));
    }
    let appearance = crate::appearance::load_in(&mut conn, site).await?;
    let mut shapes = gesso_db::published::site_schema_in(&mut conn, site).await?;
    let mut layouts = HashMap::new();
    for shape in &shapes {
        if let Some(id) = &shape.collection.template_page_id {
            if let Some(page) = gesso_db::pages::get_in(&mut conn, id).await? {
                layouts.insert(shape.collection.id.clone(), page);
            }
        }
    }
    let shown = pages.iter().chain(layouts.values());
    let mut part_ids: BTreeSet<String> = shown
        .flat_map(|page| parts::used(&page.tree, &page.seo))
        .collect();
    if whole {
        part_ids.extend(appearance.parts_around());
    }
    let mut shared = parts_in(&mut conn, site, part_ids).await?;
    if !whole {
        let needed = Needed::of(&pages, &shapes, &layouts, &shared);
        shapes.retain(|shape| needed.collections.contains(&shape.collection.slug));
        layouts.retain(|id, _| shapes.iter().any(|shape| shape.collection.id == *id));
        shared.retain(|part| needed.parts.contains(&part.id));
    }
    let forms = forms(&mut conn, site).await?;
    drop(conn);
    let mut entries: HashMap<String, Vec<PublishedItem>> = HashMap::new();
    if wanted.entries {
        for shape in &shapes {
            let query = ItemQuery {
                limit: MAX_ITEMS as i64,
                ..ItemQuery::default()
            };
            let id = &shape.collection.id;
            let found = gesso_db::published::list_items(&state.pool, id, &query).await?;
            if found.more {
                notes.add(Left::Entries, &shape.collection.name);
            }
            entries.insert(id.clone(), found.items);
        }
    }

    // Every file that anything of this names, with the name it gets.
    let mut hashes = BTreeSet::new();
    for page in pages.iter().chain(layouts.values()).chain(&shared) {
        collect_hashes(&serde_json::json!([page.tree, page.seo]), &mut hashes);
    }
    for item in entries.values().flatten() {
        collect_hashes(&Value::Object(item.data.clone()), &mut hashes);
    }
    let ids: Vec<&str> = hashes.iter().map(String::as_str).collect();
    let library = gesso_db::media::get_many(&state.pool, &ids).await?;
    let mut writer = Writer {
        library: HashMap::new(),
        used: BTreeSet::new(),
        forms: names_for(forms.iter().map(|f| (&f.id, &f.title)), "form"),
        used_forms: BTreeSet::new(),
        parts: HashMap::new(),
        items: HashMap::new(),
        notes,
    };
    let mut names = BTreeSet::new();
    for (id, media) in &library {
        let stem = media.original_name.rsplit_once('.');
        let stem = stem.map_or(media.original_name.as_str(), |(stem, _)| stem);
        let kind = Kind::from_ext(&media.ext);
        let picture = kind.filter(|_| media.kind == "image").map(|kind| {
            let name = unique(stem, "picture", &mut names);
            (name, kind, media.alt.clone())
        });
        let original = media.original_name.clone();
        writer.library.insert(id.clone(), (picture, original));
    }
    let part_names = names_for(shared.iter().map(|p| (&p.id, &p.title)), "part");
    let mut parts = Vec::with_capacity(shared.len());
    for part in &shared {
        let mut blocks = HashMap::new();
        let tree = writer.tree(part, &mut blocks);
        let id = part_names[&part.id].clone();
        writer.parts.insert(part.id.clone(), (id.clone(), blocks));
        let title = part.title.clone();
        parts.push(TemplatePart { id, title, tree });
    }
    for shape in &shapes {
        for item in entries.get(&shape.collection.id).into_iter().flatten() {
            let name = format!("{{item:{}/{}}}", shape.collection.slug, item.slug);
            writer.items.insert(item.id.clone(), name);
        }
    }
    let now = gesso_db::now_ms();
    let mut collections = Vec::with_capacity(shapes.len());
    for shape in &shapes {
        let layout = layouts.get(&shape.collection.id);
        let items = entries.remove(&shape.collection.id).unwrap_or_default();
        collections.push(writer.collection(shape, layout, &items, now));
    }
    let pages = pages
        .iter()
        .map(|page| TemplatePage {
            slug: page.slug.clone(),
            title: page.title.clone(),
            seo: seo(page),
            tree: writer.tree(page, &mut HashMap::new()),
        })
        .collect();
    let mut look = appearance.to_starter().filter(|_| wanted.look);
    if look.as_mut().is_some_and(|look| look.take_logo()) {
        writer.notes.add(Left::Logo, "");
    }
    if look.as_mut().is_some_and(|look| look.take_words()) {
        writer.notes.add(Left::Menu, "");
    }
    if look.is_some() && appearance.has_web_font() {
        writer.notes.add(Left::Font, "");
    }
    let (pictures, files) = writer.pictures(state).await?;
    let Writer {
        forms: form_names,
        used_forms,
        notes,
        ..
    } = writer;
    let forms = forms
        .into_iter()
        .filter(|form| used_forms.contains(&form.id));
    let file = TemplateFile {
        gesso: FORMAT,
        template: wanted.label,
        look,
        design: appearance.design().clone(),
        pictures,
        forms: forms
            .map(|form| TemplateForm {
                id: form_names[&form.id].clone(),
                ..form
            })
            .collect(),
        parts,
        collections,
        pages,
    };
    let zip = pack(&file, &files)?;
    if zip.len() > MAX_FILE {
        return Err(
            Refused::new("This would be too large for one file. Choose fewer pages.").into(),
        );
    }
    // Nobody should get a file that no site takes.
    let limits = state.media.limits;
    let mut again = Notes::default();
    let opened = open(&zip, &limits, &mut again)?;
    let nowhere = Site {
        id: site.to_owned(),
        design: file.design.clone(),
        shapes: Vec::new(),
        addons: Default::default(),
    };
    build(opened, &nowhere, &file.design, &mut again)?;
    Ok(Exported { file, notes, zip })
}

fn pack(file: &TemplateFile, pictures: &[(String, Vec<u8>)]) -> Res<Vec<u8>> {
    let failed = |e: &dyn std::fmt::Display| {
        tracing::error!(error = %e, "a template file could not be written");
        ApiError::internal()
    };
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    // Pictures are compressed already, and a stored document never looks like
    // a bomb to whoever opens it.
    let stored =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let document = serde_json::to_vec_pretty(file).map_err(|e| failed(&e))?;
    let files = pictures.iter();
    let files = files.map(|(name, bytes)| (format!("{PICTURES}{name}"), bytes.as_slice()));
    for (name, bytes) in std::iter::once((DOCUMENT.to_owned(), document.as_slice())).chain(files) {
        zip.start_file(name, stored).map_err(|e| failed(&e))?;
        zip.write_all(bytes).map_err(|e| failed(&e))?;
    }
    let out = zip.finish().map_err(|e| failed(&e))?;
    Ok(out.into_inner())
}

async fn forms(
    conn: &mut sqlx::SqliteConnection,
    site: &str,
) -> Result<Vec<TemplateForm>, DbError> {
    let rows: Vec<(String, String, String)> =
        sqlx::query_as("SELECT id, title, fields FROM forms WHERE site_id = ? ORDER BY id")
            .bind(site)
            .fetch_all(conn)
            .await?;
    let forms = rows.into_iter().map(|(id, title, fields)| {
        let fields = serde_json::from_str(&fields)?;
        Ok(TemplateForm { id, title, fields })
    });
    forms.collect()
}

/// These shared parts with those that stand in them, the inner ones first: a
/// part of a file holds only what comes before it.
async fn parts_in(
    conn: &mut sqlx::SqliteConnection,
    site: &str,
    ids: BTreeSet<String>,
) -> Result<Vec<Page>, DbError> {
    let mut found: BTreeMap<String, (Page, BTreeSet<String>)> = BTreeMap::new();
    let mut next: Vec<String> = ids.into_iter().collect();
    while let Some(id) = next.pop() {
        if found.contains_key(&id) {
            continue;
        }
        let part = gesso_db::pages::get_in(conn, &id).await?;
        if let Some(part) = part.filter(|part| part.site_id == site && part.is_part()) {
            let inside = parts::used(&part.tree, &part.seo);
            next.extend(inside.iter().cloned());
            found.insert(id, (part, inside));
        }
    }
    let mut out = Vec::with_capacity(found.len());
    while !found.is_empty() {
        let ready = |inside: &BTreeSet<String>| !inside.iter().any(|id| found.contains_key(id));
        let first = found.iter().find(|(_, (_, inside))| ready(inside));
        // Nothing can store a circle. One would lose a part, and not hang.
        let first = first.or_else(|| found.iter().next());
        let Some(id) = first.map(|(id, _)| id.clone()) else {
            break;
        };
        out.extend(found.remove(&id).map(|(part, _)| part));
    }
    Ok(out)
}

/// Content types and shared parts that some pages cannot do without: what they
/// show, and what that shows and points at.
#[derive(Default)]
struct Needed {
    /// By their slugs.
    collections: BTreeSet<String>,
    parts: BTreeSet<String>,
}

impl Needed {
    fn of(
        pages: &[Page],
        shapes: &[Shape],
        layouts: &HashMap<String, Page>,
        shared: &[Page],
    ) -> Self {
        let mut out = Self::default();
        let mut open: Vec<&Page> = pages.iter().collect();
        while let Some(page) = open.pop() {
            let mut slugs = Vec::new();
            bound(&page.tree, &mut slugs);
            while let Some(slug) = slugs.pop() {
                let shape = shapes.iter().find(|shape| shape.collection.slug == slug);
                let Some(shape) = shape.filter(|_| out.collections.insert(slug)) else {
                    continue;
                };
                for field in &shape.fields {
                    let own = field.options.fields.iter().map(|sub| &sub.options);
                    let all = std::iter::once(&field.options).chain(own);
                    slugs.extend(all.filter_map(|options| options.collection.clone()));
                }
                open.extend(layouts.get(&shape.collection.id));
            }
            for id in parts::used(&page.tree, &page.seo) {
                let part = shared.iter().find(|part| part.id == id);
                open.extend(part.filter(|_| out.parts.insert(id)));
            }
        }
        out
    }
}

fn bound(node: &gesso_core::content::Node, out: &mut Vec<String>) {
    out.extend(node.binding.iter().map(|b| b.collection.clone()));
    node.children.iter().for_each(|child| bound(child, out));
}

fn seo(page: &Page) -> Map<String, Value> {
    let texts = SEO.iter().filter_map(|(key, _)| {
        let text = page.seo.get(*key).filter(|text| text.is_string())?;
        Some(((*key).to_owned(), text.clone()))
    });
    texts.collect()
}

/// A name for a file made from what people call it: `summer-menu`, and
/// `summer-menu-2` for the next one.
fn unique(title: &str, fallback: &str, used: &mut BTreeSet<String>) -> String {
    let base: String = address::slug_or(title, fallback).chars().take(50).collect();
    let base = base.trim_end_matches('-');
    let base = if name_ok(base) { base } else { fallback };
    let mut name = base.to_owned();
    let mut n = 1;
    while !used.insert(name.clone()) {
        n += 1;
        name = format!("{base}-{n}");
    }
    name
}

fn names_for<'a>(
    all: impl Iterator<Item = (&'a String, &'a String)>,
    fallback: &str,
) -> HashMap<String, String> {
    let mut used = BTreeSet::new();
    all.map(|(id, title)| (id.clone(), unique(title, fallback, &mut used)))
        .collect()
}

/// Everything in `value` that could be the id of a file in the library.
fn collect_hashes(value: &Value, out: &mut BTreeSet<String>) {
    match value {
        Value::String(text) => {
            let words = text.split(|c: char| !c.is_ascii_hexdigit());
            out.extend(words.filter(|word| is_hash(word)).map(str::to_owned));
        }
        Value::Array(all) => all.iter().for_each(|value| collect_hashes(value, out)),
        Value::Object(map) => map.values().for_each(|value| collect_hashes(value, out)),
        _ => {}
    }
}

/// Name, kind and description of a picture. `None` for any other file.
type InLibrary = (Option<(String, Kind, String)>, String);

struct Writer {
    library: HashMap<String, InLibrary>,
    /// Ids of the pictures that something shows.
    used: BTreeSet<String>,
    forms: HashMap<String, String>,
    used_forms: BTreeSet<String>,
    /// Name of a part, and the names of its blocks by their ids.
    parts: HashMap<String, (String, HashMap<String, String>)>,
    items: HashMap<String, String>,
    notes: Notes,
}

impl Writer {
    fn tree(&mut self, page: &Page, blocks: &mut HashMap<String, String>) -> TemplateNode {
        let root = convert(&page.tree, &extras_from_seo(&page.seo));
        self.node(&root, blocks)
    }

    fn node(&mut self, node: &EditorNode, blocks: &mut HashMap<String, String>) -> TemplateNode {
        let id = (blocks.len() + 1).to_string();
        blocks.insert(node.id.clone(), id.clone());
        let rich = node.props.get("rich") == Some(&Value::Bool(true));
        let mut props = Map::new();
        for (key, value) in &node.props {
            let Some(prop) = blocks::prop(&node.kind, key) else {
                continue;
            };
            if let Some(value) = self.prop(prop.kind, value, rich) {
                props.insert(key.clone(), value);
            }
        }
        TemplateNode {
            id,
            kind: node.kind.clone(),
            style: node.style.clone(),
            text: None,
            binding: node.binding.clone(),
            props,
            children: node
                .children
                .iter()
                .map(|child| self.node(child, blocks))
                .collect(),
        }
    }

    fn prop(&mut self, of: PropType, value: &Value, rich: bool) -> Option<Value> {
        let text = value.as_str();
        match of {
            PropType::Text if rich => text.map(|text| self.rich(text).into()),
            PropType::Picture => self.picture(text?).map(Value::from),
            PropType::Url if is_media(text?) => {
                self.other_file(text?);
                None
            }
            PropType::Form => {
                let id = text?;
                let name = format!("form:{}", self.forms.get(id)?);
                self.used_forms.insert(id.to_owned());
                Some(name.into())
            }
            PropType::Part => {
                let (name, _) = self.parts.get(text?)?;
                Some(format!("part:{name}").into())
            }
            PropType::Own => Some(self.own(value)),
            PropType::Fields => {
                let mut value = value.clone();
                gesso_core::addons::rewrite(&mut value, &mut |key, text| {
                    let of = match key {
                        "src" => PropType::Picture,
                        "href" => PropType::Url,
                        _ => return Some(text.to_owned()),
                    };
                    let new = self.prop(of, &text.into(), false)?;
                    new.as_str().map(str::to_owned)
                });
                Some(value)
            }
            _ => Some(value.clone()),
        }
    }

    fn own(&mut self, value: &Value) -> Value {
        let mut out = Map::new();
        for (id, own) in value.as_object().into_iter().flatten() {
            // A block of a part inside the part: the ids of both, with a dot.
            let steps = id.split('.').map(|id| {
                self.parts.values().find_map(|(part, blocks)| {
                    let block = blocks.get(id)?;
                    Some(format!("{part}/{block}"))
                })
            });
            let Some(steps) = steps.collect::<Option<Vec<_>>>() else {
                continue;
            };
            let name = steps.join(".");
            let mut says = Map::new();
            for (key, value) in own.as_object().into_iter().flatten() {
                if key == "hidden" {
                    says.insert(key.clone(), value.clone());
                    continue;
                }
                let of = match key.as_str() {
                    "src" => PropType::Picture,
                    "href" => PropType::Url,
                    _ => PropType::Text,
                };
                // Plain words have no address in quotes, so nothing changes.
                let value = self.prop(of, value, of == PropType::Text);
                says.extend(value.map(|value| (key.clone(), value)));
            }
            out.insert(name, says.into());
        }
        out.into()
    }

    /// `picture:shop` for an address of a picture in the library.
    fn picture(&mut self, src: &str) -> Option<String> {
        if src.is_empty() {
            return None;
        }
        let Some(name) = src.strip_prefix("/media/") else {
            self.notes.add(Left::PictureElsewhere, src);
            return None;
        };
        let Some(FileName { hash, .. }) = parse_name(name) else {
            self.notes.add(Left::PictureMissing, src);
            return None;
        };
        self.of_library(&hash)
    }

    fn of_library(&mut self, id: &str) -> Option<String> {
        match self.library.get(id) {
            Some((Some((name, ..)), _)) => {
                self.used.insert(id.to_owned());
                Some(format!("picture:{name}"))
            }
            Some((None, original)) => {
                self.notes.add(Left::File, original);
                None
            }
            None => {
                self.notes.add(Left::PictureMissing, id);
                None
            }
        }
    }

    fn other_file(&mut self, src: &str) {
        let hash = src.rsplit('/').next().and_then(parse_name).map(|f| f.hash);
        let known = hash.and_then(|hash| self.library.get(&hash));
        let name = known.map_or(src, |(_, original)| original);
        self.notes.add(Left::File, name);
    }

    fn rich(&mut self, html: &str) -> String {
        let files: BTreeSet<String> = media_in(html).map(str::to_owned).collect();
        let mut out = html.to_owned();
        for src in files {
            let name = self.picture(&src).unwrap_or_default();
            out = out.replace(&format!("\"{src}\""), &format!("\"{name}\""));
        }
        out
    }

    fn collection(
        &mut self,
        shape: &Shape,
        layout: Option<&Page>,
        items: &[PublishedItem],
        now: i64,
    ) -> TemplateCollection {
        let Collection {
            name,
            singular_name,
            slug,
            description,
            route,
            title_field,
            settings,
            ..
        } = shape.collection.clone();
        let fields = shape.fields.iter().map(|field| {
            let mut options = field.options.clone();
            build::options(&mut options, Some(field.field_type));
            TemplateField {
                name: field.name.clone(),
                key: field.key.clone(),
                field_type: field.field_type.as_str().into(),
                required: field.required,
                help: field.help.clone(),
                options,
            }
        });
        TemplateCollection {
            kit: None,
            name,
            singular_name,
            slug,
            description,
            route,
            title_field,
            settings: Some(settings),
            fields: fields.collect(),
            template: layout.map(|page| TemplateLayout {
                title: page.title.clone(),
                seo: seo(page),
                tree: self.tree(page, &mut HashMap::new()),
            }),
            items: items
                .iter()
                .map(|item| self.item(shape, item, now))
                .collect(),
        }
    }

    fn item(&mut self, shape: &Shape, item: &PublishedItem, now: i64) -> TemplateItem {
        let days = ((now - item.published_at) / 86_400_000).clamp(-36_500, 36_500);
        // An event can carry a date that is still to come.
        let sign = if days < 0 { '+' } else { '-' };
        let mut data = Map::new();
        for field in &shape.fields {
            let Some(value) = item.data.get(&field.key) else {
                continue;
            };
            let value = self.value(field.field_type, &field.options, value);
            data.extend(value.map(|value| (field.key.clone(), value)));
        }
        TemplateItem {
            at: None,
            slug: item.slug.clone(),
            published: Some(format!("{{today{sign}{}}}", days.abs())),
            data,
        }
    }

    fn value(&mut self, of: FieldType, options: &FieldOptions, value: &Value) -> Option<Value> {
        let text = value.as_str();
        match of {
            FieldType::Image | FieldType::File => {
                let id = text.filter(|id| !id.is_empty())?;
                self.of_library(id).map(Value::from)
            }
            FieldType::Reference => self.items.get(text?).map(|name| name.as_str().into()),
            FieldType::Gallery | FieldType::MultiRef => {
                let one = match of {
                    FieldType::Gallery => FieldType::Image,
                    _ => FieldType::Reference,
                };
                let all = value.as_array()?.iter();
                Some(all.filter_map(|v| self.value(one, options, v)).collect())
            }
            FieldType::RichText => text.map(|text| self.rich(text).into()),
            FieldType::Url if is_media(text?) => {
                self.other_file(text?);
                None
            }
            FieldType::Repeater => {
                let rows = value.as_array()?.iter().filter_map(Value::as_object);
                let rows = rows.map(|row| {
                    let mut out = Map::new();
                    for sub in &options.fields {
                        let value = row.get(&sub.key);
                        let value =
                            value.and_then(|value| self.value(sub.field_type, &sub.options, value));
                        out.extend(value.map(|value| (sub.key.clone(), value)));
                    }
                    Value::from(out)
                });
                Some(rows.collect())
            }
            _ => Some(value.clone()),
        }
    }

    /// The pictures that something shows, as they are in the library, until the
    /// file is full.
    async fn pictures(
        &mut self,
        state: &AppState,
    ) -> Res<(Vec<FilePicture>, Vec<(String, Vec<u8>)>)> {
        // Room for the document and for what a zip adds.
        const ALL: usize = MAX_FILE - super::MAX_DOCUMENT - 256 * 1024;
        let mut left = ALL;
        let (mut listed, mut files) = (Vec::new(), Vec::new());
        for id in std::mem::take(&mut self.used) {
            let Some((Some((name, kind, alt)), original)) = self.library.get(&id) else {
                continue;
            };
            let (name, kind, alt) = (name.clone(), *kind, alt.clone());
            let original = original.clone();
            let file = FileName {
                hash: id,
                width: None,
                kind,
            };
            let path = file.path(&state.media.dir);
            let size = tokio::fs::metadata(&path).await.map(|meta| meta.len());
            let size = size.map_or(usize::MAX, |size| {
                usize::try_from(size).unwrap_or(usize::MAX)
            });
            if size > MAX_PICTURE.min(left) || files.len() == MAX_PICTURES {
                self.notes.add(Left::PictureLarge, &original);
                continue;
            }
            let bytes = tokio::fs::read(&path).await;
            let bytes = bytes.map_err(|_| ApiError::internal())?;
            left = left.saturating_sub(bytes.len());
            let file = format!("{name}.{}", kind.ext());
            files.push((file.clone(), bytes));
            listed.push(FilePicture { name, file, alt });
        }
        listed.sort_by(|a, b| a.name.cmp(&b.name));
        Ok((listed, files))
    }
}
