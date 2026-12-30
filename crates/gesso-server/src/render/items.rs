//! Collections and their published items for the shared renderer.

use super::attr;
use super::{attr_str, is_rich, list_binding, push_new, walk, MediaSource};
use gesso_core::addons;
use gesso_core::content::address::url_path;
use gesso_core::content::binding::Source;
use gesso_core::content::value::{item_title, utc_from_ms};
use gesso_core::content::{validate_media_id, Field, FieldOptions, FieldType, Shape};
use gesso_db::published::PublishedItem;
use gesso_render::{
    Collection, CollectionItem, FieldValue, Html, ImageAsset, Picked, RenderNodeKind, RichText,
    TextMedia,
};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

/// Items of one collection for the renderer. Only values of known fields are
/// kept.
pub fn collection(shape: &Shape, items: &[PublishedItem], media: &dyn MediaSource) -> Collection {
    Collection {
        slug: shape.collection.slug.clone(),
        sort: shape.collection.settings.sort.clone(),
        items: items.iter().map(|i| item(shape, i, media)).collect(),
    }
}

pub(crate) fn item(shape: &Shape, item: &PublishedItem, media: &dyn MediaSource) -> CollectionItem {
    let collection = &shape.collection;
    let path = collection.path_of(&item.slug);
    CollectionItem {
        id: item.id.clone(),
        slug: item.slug.clone(),
        title: item_title(collection.title_field.as_deref(), &item.data, &item.slug),
        url: path.map(|path| url_path(&path)),
        published_at: utc_from_ms(item.published_at),
        published_ms: item.published_at,
        updated_at: utc_from_ms(item.updated_at),
        author: item.author.clone().unwrap_or_default(),
        position: item.position,
        data: values(shape.fields.iter().map(parts), &item.data, media),
    }
}

/// A rich text that was taken out of the data of its item.
pub(crate) struct LongText {
    key: String,
    pub html: Html,
    media: Vec<TextMedia>,
}

impl LongText {
    pub(crate) fn media_ids(&self) -> impl Iterator<Item = &str> {
        let ids = self.media.iter().map(|file| &*file.id);
        ids.filter(|id| validate_media_id(id).is_ok())
    }
}

/// Take the rich text out of `item`, so that it can wait where it does not
/// take memory. [`item_with`] puts it back.
pub(crate) fn take_texts(shape: &Shape, item: &mut PublishedItem) -> Vec<LongText> {
    let title = shape.collection.title_field.as_deref();
    let rich = |f: &&Field| f.field_type == FieldType::RichText && title != Some(&f.key);
    let mut out = Vec::new();
    for field in shape.fields.iter().filter(rich) {
        if let Some(Value::String(html)) = item.data.get_mut(&field.key).map(Value::take) {
            out.push(LongText {
                key: field.key.clone(),
                media: gesso_render::rich_text_media(&html),
                html: html.into(),
            });
        }
    }
    out
}

pub(crate) fn item_with(
    shape: &Shape,
    stored: &PublishedItem,
    texts: Vec<LongText>,
    media: &dyn MediaSource,
) -> CollectionItem {
    let mut out = item(shape, stored, media);
    out.data.extend(texts.into_iter().map(|text| {
        let images = known(text.media, media);
        let html = text.html;
        (text.key, FieldValue::RichText(RichText { html, images }))
    }));
    out
}

/// Key, type and options of a field or a part of a repeater.
type Parts<'a> = (&'a str, FieldType, &'a FieldOptions);

fn parts(f: &Field) -> Parts<'_> {
    (&f.key, f.field_type, &f.options)
}

fn sub_parts(options: &FieldOptions) -> impl Iterator<Item = Parts<'_>> {
    options
        .fields
        .iter()
        .map(|f| (f.key.as_str(), f.field_type, &f.options))
}

fn values<'a>(
    fields: impl Iterator<Item = Parts<'a>>,
    data: &Map<String, Value>,
    media: &dyn MediaSource,
) -> BTreeMap<String, FieldValue> {
    fields
        .filter_map(|(key, ty, options)| {
            let value = field_value(ty, options, data.get(key)?, media)?;
            Some((key.to_owned(), value))
        })
        .collect()
}

fn field_value(
    ty: FieldType,
    options: &FieldOptions,
    value: &Value,
    media: &dyn MediaSource,
) -> Option<FieldValue> {
    let text = || value.as_str().map(str::to_owned);
    let list = || value.as_array().map_or(&[][..], Vec::as_slice);
    let picked = |value: &Value| {
        let value = value.as_str()?;
        let choice = options.options.iter().find(|c| c.value == value);
        let label = choice.map_or("", |c| &c.label);
        Some(Picked {
            value: value.to_owned(),
            label: if label.is_empty() { value } else { label }.to_owned(),
        })
    };
    Some(match ty {
        FieldType::Text | FieldType::Url | FieldType::Color => FieldValue::Text(text()?),
        FieldType::LongText => FieldValue::LongText(text()?),
        FieldType::RichText => {
            let html = text()?;
            FieldValue::RichText(RichText {
                images: rich_images(&html, media),
                html: html.into(),
            })
        }
        FieldType::Number => FieldValue::Number(value.as_f64()?),
        FieldType::Date => FieldValue::Date(text()?),
        FieldType::DateTime => FieldValue::Time(text()?),
        FieldType::Bool => FieldValue::Boolean(value.as_bool()?),
        FieldType::Select if options.multiple => {
            FieldValue::Choices(list().iter().filter_map(picked).collect())
        }
        FieldType::Select => FieldValue::Choices(vec![picked(value)?]),
        FieldType::Image => FieldValue::Image(media.resolve(value.as_str()?)?),
        FieldType::Gallery => FieldValue::Images(
            list()
                .iter()
                .filter_map(|id| media.resolve(id.as_str()?))
                .collect(),
        ),
        FieldType::File => FieldValue::File(media.file(value.as_str()?)?),
        FieldType::Email => FieldValue::Email(text()?),
        FieldType::Reference => FieldValue::Ref(text()?),
        FieldType::MultiRef => FieldValue::Refs(
            list()
                .iter()
                .filter_map(|id| id.as_str().map(str::to_owned))
                .collect(),
        ),
        FieldType::Repeater => {
            let rows = list().iter().filter_map(Value::as_object);
            FieldValue::Rows(
                rows.map(|row| values(sub_parts(options), row, media))
                    .collect(),
            )
        }
        // Free data for templates and the API; no element can show it.
        FieldType::Json => return None,
    })
}

/// What the media library knows about the images in rich text, by address, and
/// which images and linked files were deleted.
pub(super) fn rich_images(html: &str, media: &dyn MediaSource) -> BTreeMap<String, ImageAsset> {
    known(gesso_render::rich_text_media(html), media)
}

/// What the library knows about these files.
fn known(files: Vec<TextMedia>, media: &dyn MediaSource) -> BTreeMap<String, ImageAsset> {
    files
        .into_iter()
        .filter_map(|TextMedia { src, id, shown }| {
            let found = media.resolve(&id).or_else(|| media.resolve(&src));
            let gone = || {
                let gone = media.deleted(&src) || media.deleted(&id);
                gone.then(|| ImageAsset::new("", ""))
            };
            let found = match found {
                Some(image) => shown.then_some(image),
                None => gone(),
            };
            Some((src, found?))
        })
        .collect()
}

/// Every collection that a node of `tree` reads.
pub fn listed_collections(tree: &Value, out: &mut Vec<String>) {
    walk(tree, 0, &mut |n| {
        let binding = list_binding(n).or_else(|| super::binding(n));
        if let Some(binding) = binding {
            push_new(out, &binding.collection);
        }
    });
}

/// Keys of all fields that the bindings of some trees read. Which collection
/// has them is not looked at: a key too many costs little.
pub(crate) fn read_keys<'t>(trees: impl Iterator<Item = &'t Value>) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut add = |raw: &str| add_keys(raw, &mut out);
    for tree in trees {
        walk(tree, 0, &mut |n| {
            let Some(binding) = list_binding(n).or_else(|| super::binding(n)) else {
                return;
            };
            let own = binding.field.iter().chain(&binding.href);
            own.chain(binding.props.values()).for_each(|raw| add(raw));
            if let Some(list) = &binding.list {
                list.sort.iter().for_each(|key| add(&key.field));
                list.filter.iter().for_each(|filter| add(&filter.field));
            }
        });
    }
    out
}

fn add_keys(raw: &str, out: &mut BTreeSet<String>) {
    match Source::parse(raw) {
        Some(Source::Field(key)) => drop(out.insert(key.to_owned())),
        Some(Source::Hop(key, sub)) => out.extend([key.to_owned(), sub.to_owned()]),
        Some(Source::System(_)) | None => {}
    }
}

/// Fields that decide whether an item is in one of the lists of these trees.
pub(super) fn filter_keys<'t>(trees: impl Iterator<Item = &'t Value>) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for tree in trees {
        walk(tree, 0, &mut |n| {
            let list = list_binding(n).and_then(|binding| binding.list);
            for filter in list.iter().flat_map(|list| &list.filter) {
                add_keys(&filter.field, &mut out);
            }
        });
    }
    out
}

/// `wanted` and every collection their items refer to, near or far. A binding
/// can follow a reference, so pages depend on all of them.
pub fn reached<'a>(
    schema: &'a [Shape],
    wanted: impl IntoIterator<Item = &'a str>,
) -> BTreeSet<&'a str> {
    let mut out = BTreeSet::new();
    let mut open: Vec<&str> = wanted.into_iter().collect();
    while let Some(slug) = open.pop() {
        let Some(shape) = schema.iter().find(|s| s.collection.slug == slug) else {
            continue;
        };
        if !out.insert(slug) {
            continue;
        }
        let inside = shape.fields.iter().flat_map(|f| sub_parts(&f.options));
        open.extend(
            (shape.fields.iter().map(parts).chain(inside))
                .filter(|(_, ty, _)| ty.refers())
                .filter_map(|(_, _, options)| options.collection.as_deref()),
        );
    }
    out
}

/// Media ids in the files, images and rich text of `items`.
pub fn image_field_values(fields: &[Field], items: &[PublishedItem], out: &mut Vec<String>) {
    media_field_values(fields, items, |_| true, out);
}

/// Media ids in the fields of one of these types.
pub fn media_field_values(
    fields: &[Field],
    items: &[PublishedItem],
    wanted: fn(FieldType) -> bool,
    out: &mut Vec<String>,
) {
    media_values(fields, items.iter().map(|item| &item.data), wanted, out);
}

/// [`media_field_values`] for values that are not published.
pub(crate) fn media_values<'a>(
    fields: &[Field],
    each: impl Iterator<Item = &'a Map<String, Value>>,
    wanted: fn(FieldType) -> bool,
    out: &mut Vec<String>,
) {
    let mut seen: BTreeSet<String> = out.iter().cloned().collect();
    let mut add = |id: &str| {
        if validate_media_id(id).is_ok() && seen.insert(id.to_owned()) {
            out.push(id.to_owned());
        }
    };
    for data in each {
        for f in fields {
            media_in(parts(f), data, wanted, &mut add);
        }
    }
}

fn media_in(
    (key, ty, options): Parts<'_>,
    data: &Map<String, Value>,
    wanted: fn(FieldType) -> bool,
    add: &mut dyn FnMut(&str),
) {
    let Some(value) = data.get(key) else { return };
    if ty != FieldType::Repeater && !wanted(ty) {
        return;
    }
    match (ty, value) {
        (FieldType::Image | FieldType::File, Value::String(id)) => add(id),
        (FieldType::Gallery, Value::Array(ids)) => {
            ids.iter().filter_map(Value::as_str).for_each(add);
        }
        (FieldType::RichText, Value::String(html)) => {
            for file in gesso_render::rich_text_media(html) {
                add(&file.id);
            }
        }
        (FieldType::Repeater, Value::Array(rows)) => {
            for row in rows.iter().filter_map(Value::as_object) {
                for sub in sub_parts(options) {
                    media_in(sub, row, wanted, add);
                }
            }
        }
        _ => {}
    }
}

/// The addresses that `tree` links to, and the rich text in it.
pub(crate) fn hrefs(tree: &Value) -> (Vec<String>, Vec<String>) {
    let (mut hrefs, mut texts) = (Vec::new(), Vec::new());
    walk(tree, 0, &mut |n| {
        hrefs.extend(attr_str(n, "href").map(str::to_owned));
        in_addon(n, "href", &mut |href| hrefs.push(href.to_owned()));
        texts.extend(super::text_of(n).filter(|_| is_rich(n)).map(str::to_owned));
    });
    (hrefs, texts)
}

/// The links or pictures in a block of an add-on.
fn in_addon<'a>(n: &'a Value, wanted: &str, visit: &mut dyn FnMut(&'a str)) {
    if let Some(fields) = attr(n, addons::FIELDS) {
        addons::each(fields, &mut |key, value| {
            if key == wanted && !value.is_empty() {
                visit(value);
            }
        });
    }
}

/// What the links and buttons of `tree` lead to, each with what visitors read
/// on it. A link that holds blocks says the first text in them.
pub(crate) fn link_names(tree: &Value) -> Vec<(String, String)> {
    fn first(node: &Value) -> Option<&str> {
        (attr_str(node, "label").or_else(|| super::text_of(node)))
            .or_else(|| super::children(node).iter().find_map(first))
    }
    let mut out = Vec::new();
    walk(tree, 0, &mut |n| {
        if let Some(href) = attr_str(n, "href") {
            let says = first(n).unwrap_or_default().trim();
            let says = match is_rich(n) {
                true => gesso_render::rich_text_plain(says),
                false => says.to_owned(),
            };
            out.push((href.trim().to_owned(), says));
        }
        if let Some(html) = super::text_of(n).filter(|_| is_rich(n)) {
            for link in html.split("<a ").skip(1) {
                let Some((tag, rest)) = link.split_once('>') else {
                    continue;
                };
                let Some((_, href)) = tag.split_once("href=\"") else {
                    continue;
                };
                let href = href.split('"').next().unwrap_or_default();
                let says = rest.split("</a>").next().unwrap_or_default();
                out.push((href.to_owned(), gesso_render::rich_text_plain(says)));
            }
        }
    });
    out
}

/// What somebody who made a page may have left open: the ids of the blocks.
#[derive(Default)]
pub(crate) struct Marks {
    /// Headings of the first level with something in them.
    pub headings: Vec<String>,
    pub no_image: Vec<String>,
    pub no_alt: Vec<String>,
    /// Links and buttons that lead nowhere.
    pub no_link: Vec<String>,
    pub no_embed: Vec<String>,
    /// Lists of nothing.
    pub no_list: Vec<String>,
    pub no_video: Vec<String>,
    /// Forms that name no form.
    pub no_form: Vec<String>,
    /// Embeds of an address that is not shown.
    pub bad_embed: Vec<String>,
    /// Texts that wait in an entry which has others.
    pub no_words: Vec<Unwritten>,
    /// Every text in the blocks, addresses included.
    pub words: Vec<(String, String)>,
}

/// Blocks that show code of another service which `site` does not let in.
pub(crate) fn code_gone(tree: &Value, site: &gesso_render::RenderSite) -> Vec<String> {
    let mut out = Vec::new();
    walk(tree, 0, &mut |n| {
        let href = attr_str(n, "href").filter(|_| super::kind_of(n) == RenderNodeKind::Embed);
        let href = href.filter(|href| gesso_render::code_embed_id(href).is_some());
        if href.is_some_and(|href| site.embed(href).is_none()) {
            let id = n.get("id").and_then(Value::as_str);
            out.push(id.unwrap_or_default().to_owned());
        }
    });
    out
}

pub(crate) fn marks(tree: &Value) -> Marks {
    let mut out = Marks::default();
    walk(tree, 0, &mut |n| {
        let id = || {
            n.get("id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        let bound = super::binding(n).unwrap_or_default();
        let filled = |key: &str| attr_str(n, key).is_some_and(|text| !text.trim().is_empty());
        if filled("repeats") {
            unwritten(super::children(n), &mut out.no_words);
        }
        match super::kind_of(n) {
            RenderNodeKind::Heading => {
                let first = super::attr(n, "level").and_then(Value::as_u64).unwrap_or(1) == 1;
                let says = super::text_of(n).is_some_and(|text| !text.trim().is_empty());
                if first && (bound.field.is_some() || says) {
                    out.headings.push(id());
                }
            }
            // An image from a collection gets its source and description from each item.
            RenderNodeKind::Image if bound.field.is_none() && bound.prop("src").is_none() => {
                if !filled("src") {
                    out.no_image.push(id());
                } else if bound.prop("alt").is_none() && !filled("alt") && !super::is_decorative(n)
                {
                    out.no_alt.push(id());
                }
            }
            RenderNodeKind::CollectionList if bound.collection.trim().is_empty() => {
                out.no_list.push(id());
            }
            RenderNodeKind::Embed => match attr_str(n, "href").map(str::trim) {
                None | Some("") => out.no_embed.push(id()),
                Some(href) if gesso_render::code_embed_id(href).is_some() => {}
                Some(href) if gesso_render::parse_embed(href).is_none() => out.bad_embed.push(id()),
                Some(_) => {}
            },
            RenderNodeKind::Video if !filled("src") => out.no_video.push(id()),
            RenderNodeKind::Form if !filled("form") => out.no_form.push(id()),
            // The mark of another site says that it leads there.
            RenderNodeKind::Icon if !filled("href") && !super::waits(n) => {
                let icon = attr_str(n, "icon").and_then(gesso_core::icons::icon);
                if icon.is_some_and(|icon| !icon.sites.is_empty()) {
                    out.no_link.push(id());
                }
            }
            RenderNodeKind::Link | RenderNodeKind::Button
                if bound.prop("href").is_none() && !super::waits(n) =>
            {
                if matches!(attr_str(n, "href").map_or("", str::trim), "" | "#") {
                    out.no_link.push(id());
                }
            }
            _ => {}
        }
        let props = n.get("props").and_then(Value::as_object);
        let props = props.into_iter().flat_map(Map::values);
        let words = props.filter_map(Value::as_str).chain(super::text_of(n));
        out.words.extend(words.map(|text| (id(), text.to_owned())));
    });
    out
}

/// A text that somebody has not written, such as the amount of a new price.
pub(crate) struct Unwritten {
    pub id: String,
    /// The first words of its entry.
    pub entry: String,
    /// What another entry has in its place.
    pub like: String,
}

/// The words of a heading or a text, without their formatting.
fn words_of(n: &Value) -> Option<String> {
    let kind = super::kind_of(n);
    let own = matches!(kind, RenderNodeKind::Heading | RenderNodeKind::Text);
    let text = super::text_of(n).filter(|_| own)?;
    let text = gesso_render::rich_text_plain(text);
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// Find what is missing in `entries`, which are built alike. An entry without a
/// single word is not on the site yet, and a text that no other entry has may
/// be left out on purpose.
fn unwritten(entries: &[Value], out: &mut Vec<Unwritten>) {
    fn first(n: &Value, depth: usize) -> Option<String> {
        if depth >= super::MAX_DEPTH {
            return None;
        }
        let mut below = super::children(n).iter();
        words_of(n).or_else(|| below.find_map(|child| first(child, depth + 1)))
    }
    fn look(n: &Value, others: &[&Value], entry: &str, depth: usize, out: &mut Vec<Unwritten>) {
        if depth >= super::MAX_DEPTH {
            return;
        }
        if let Some(like) = others.iter().find_map(|other| words_of(other)) {
            if super::waits(n) {
                let id = n.get("id").and_then(Value::as_str).unwrap_or_default();
                out.push(Unwritten {
                    id: id.to_owned(),
                    entry: entry.to_owned(),
                    like,
                });
            }
        }
        for (i, child) in super::children(n).iter().enumerate() {
            let others: Vec<&Value> = (others.iter())
                .filter_map(|other| super::children(other).get(i))
                .filter(|other| super::kind_of(other) == super::kind_of(child))
                .collect();
            look(child, &others, entry, depth + 1, out);
        }
    }
    for entry in entries {
        let Some(name) = first(entry, 0) else {
            continue;
        };
        let others = entries.iter().filter(|other| !std::ptr::eq(*other, entry));
        look(entry, &others.collect::<Vec<_>>(), &name, 0, out);
    }
}

/// The forms that `tree` shows, by id.
pub(crate) fn forms(tree: &Value, out: &mut Vec<String>) {
    walk(tree, 0, &mut |n| {
        if super::kind_of(n) == RenderNodeKind::Form {
            if let Some(form) = attr_str(n, "form") {
                push_new(out, form);
            }
        }
    });
}

/// Whether `tree` has a search box.
pub(crate) fn searches(tree: &Value) -> bool {
    super::any(tree, &|n| super::kind_of(n) == RenderNodeKind::Search)
}

/// The names of the add-on blocks in `tree`.
pub(crate) fn addon_blocks(tree: &Value, out: &mut Vec<String>) {
    walk(tree, 0, &mut |n| {
        if super::kind_of(n) == RenderNodeKind::Addon {
            attr_str(n, addons::BLOCK)
                .into_iter()
                .for_each(|name| push_new(out, name));
        }
    });
}

/// The address of every library file `tree` shows or links to, those in rich
/// text included.
pub fn image_srcs(tree: &Value, out: &mut Vec<String>) {
    walk(tree, 0, &mut |n| {
        if let Some(href) = attr_str(n, "href") {
            if let Some((src, _)) = gesso_render::linked_file(href) {
                push_new(out, src);
            }
        }
        let shows: &[&str] = match super::kind_of(n) {
            RenderNodeKind::Image | RenderNodeKind::Logo | RenderNodeKind::Audio => &["src"],
            RenderNodeKind::Video => &["src", "poster"],
            _ => &[],
        };
        for src in shows.iter().filter_map(|key| attr_str(n, key)) {
            push_new(out, src);
        }
        in_addon(n, "src", &mut |src| push_new(out, src));
        in_addon(n, "href", &mut |href| {
            if let Some((src, _)) = gesso_render::linked_file(href) {
                push_new(out, src);
            }
        });
        if let Some(html) = super::text_of(n).filter(|_| is_rich(n)) {
            for file in gesso_render::rich_text_media(html) {
                push_new(out, &file.src);
            }
        }
    });
}
