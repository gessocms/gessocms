//! Maps stored, published content to the shared renderer (`gesso_render`).
//!
//! The editor canvas (`editor/src/canvas/runtime.ts`) draws the same tags with
//! the same base stylesheet; `e2e/tests/canvas-parity.e2e.ts` compares the two.
//!
//! | kind            | tag                                         |
//! |-----------------|---------------------------------------------|
//! | page / root     | `div`                                       |
//! | section         | `section`                                   |
//! | container       | `div`                                       |
//! | heading         | `h1`..`h6` (default `h1`)                   |
//! | text            | `p` (`div` when it holds rich text)         |
//! | button          | `a` when it has a safe href, else `button`  |
//! | link            | `a`                                         |
//! | image           | `img` (+ `srcset` from media variants)      |
//! | collection-list | `div`, children repeated per published item |
//! | embed           | `div.gesso-embed` around a provider iframe  |
//!
//! The tree is read as JSON so both stored shapes work: core nodes (`style`,
//! `text`, `binding`) and editor nodes (`props`, `style`, `content`). Content
//! keys come from `props` (falling back to non-string `style` entries such as
//! `level: 2`). String `style` entries are CSS and pass through the renderer's
//! allowlist; numeric `padding`/`gap` become px like on the canvas.

pub(crate) mod canvas;

use gesso_core::content::FieldType;
use gesso_db::published::{PublishedItem, PublishedPage, SchemaField};
use gesso_render::{
    Collection, CollectionItem, FieldValue, ImageAsset, RenderNode, RenderNodeKind, RenderPage,
    RichText, Seo, Style,
};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// Deeper nodes are dropped (stored trees are capped at 32 levels anyway).
const MAX_DEPTH: usize = 64;
/// Nodes per page; later ones are dropped.
const MAX_NODES: usize = 4096;

/// Image metadata for published `src` URLs: size and resized variants.
pub trait MediaSource: Send + Sync {
    /// Full asset for `src`, or `None` to render a plain `<img src>`.
    fn resolve(&self, src: &str) -> Option<ImageAsset>;
}

/// No media lookups (plain `src`, no `srcset`).
#[derive(Debug, Clone, Copy, Default)]
pub struct NoMedia;

impl MediaSource for NoMedia {
    fn resolve(&self, _src: &str) -> Option<ImageAsset> {
        None
    }
}

/// Keys read as node content or attributes, never as CSS.
const ATTR_KEYS: &[&str] = &[
    "alt",
    "anchor",
    "collection",
    "href",
    "label",
    "level",
    "rich",
    "src",
    "text",
];

/// CSS properties whose bare numbers mean pixels.
const PX_PROPS: &[&str] = &[
    "border-radius",
    "border-width",
    "bottom",
    "column-gap",
    "flex-basis",
    "font-size",
    "gap",
    "height",
    "left",
    "letter-spacing",
    "margin",
    "margin-bottom",
    "margin-left",
    "margin-right",
    "margin-top",
    "max-height",
    "max-width",
    "min-height",
    "min-width",
    "padding",
    "padding-bottom",
    "padding-left",
    "padding-right",
    "padding-top",
    "right",
    "row-gap",
    "top",
    "width",
];

/// JSON tree the renderer and public API should see: stored extras (`href`,
/// `src`, `alt`, `level`) copied onto each node's `props`.
pub fn tree_with_props(p: &PublishedPage) -> Value {
    gesso_core::changes::merge_extras_into_tree(&p.tree, &p.seo)
}

/// Clean the rich text blocks of `tree`, as on a published page.
pub fn clean_rich_text(tree: &mut Value) {
    if is_rich(tree) {
        let clean = |holder: &mut Value| {
            for key in ["text", "content"] {
                if let Some(Value::String(html)) = holder.get_mut(key) {
                    *html = gesso_render::sanitize_rich_text(html);
                }
            }
        };
        clean(tree);
        for key in ["props", "style"] {
            if let Some(holder) = tree.get_mut(key) {
                clean(holder);
            }
        }
    }
    if let Some(Value::Array(children)) = tree.get_mut("children") {
        children.iter_mut().for_each(clean_rich_text);
    }
}

/// Published page → renderer page.
pub fn page(p: &PublishedPage, media: &dyn MediaSource) -> RenderPage {
    let tree_json = tree_with_props(p);
    let mut budget = MAX_NODES;
    let tree = node(&tree_json, media, 0, &mut budget)
        .unwrap_or_else(|| RenderNode::new("root", RenderNodeKind::Unknown));
    RenderPage {
        id: p.id.clone(),
        slug: p.slug.clone(),
        title: p.title.clone(),
        updated_at: Some(iso_date(p.published_at)),
        seo: seo(&p.seo),
        tree,
    }
}

/// Published items → renderer collection. Only keys in `fields` are kept.
pub fn collection(
    slug: &str,
    fields: &[SchemaField],
    items: &[PublishedItem],
    media: &dyn MediaSource,
) -> Collection {
    Collection {
        slug: slug.to_owned(),
        items: items
            .iter()
            .map(|item| CollectionItem {
                slug: item.slug.clone(),
                data: item_fields(fields, &item.data, media),
            })
            .collect(),
    }
}

fn item_fields(
    fields: &[SchemaField],
    data: &Map<String, Value>,
    media: &dyn MediaSource,
) -> BTreeMap<String, FieldValue> {
    let mut out = BTreeMap::new();
    for f in fields {
        let Some(v) = data.get(&f.key) else {
            continue;
        };
        let value = match (f.field_type, v) {
            (FieldType::Text, Value::String(s)) => FieldValue::Text(s.clone()),
            (FieldType::RichText, Value::String(s)) => FieldValue::RichText(RichText {
                images: rich_images(s, media),
                html: s.clone(),
            }),
            (FieldType::Date, Value::String(s)) => FieldValue::Date(s.clone()),
            (FieldType::Reference, Value::String(s)) => FieldValue::Ref(s.clone()),
            (FieldType::Number, Value::Number(n)) => match n.as_f64() {
                Some(n) => FieldValue::Number(n),
                None => continue,
            },
            (FieldType::Bool, Value::Bool(b)) => FieldValue::Boolean(*b),
            (FieldType::Image, Value::String(src)) => match media.resolve(src) {
                Some(img) => FieldValue::Image(img),
                None => continue,
            },
            _ => continue,
        };
        out.insert(f.key.clone(), value);
    }
    out
}

/// What the media library knows about the images in rich text, by address.
fn rich_images(html: &str, media: &dyn MediaSource) -> BTreeMap<String, ImageAsset> {
    gesso_render::rich_text_images(html)
        .into_iter()
        .filter_map(|(src, id)| {
            let image = media.resolve(&id).or_else(|| media.resolve(&src))?;
            Some((src, image))
        })
        .collect()
}

fn is_rich(n: &Value) -> bool {
    n.get("kind").and_then(Value::as_str) == Some("rich-text")
        || matches!(attr(n, "rich"), Some(Value::Bool(true)))
}

fn text_of(n: &Value) -> Option<&str> {
    attr_str(n, "text")
        .or_else(|| n.get("text").and_then(Value::as_str))
        .or_else(|| n.get("content").and_then(Value::as_str))
        .filter(|s| !s.is_empty())
}

fn obj<'a>(v: &'a Value, key: &str) -> Option<&'a Map<String, Value>> {
    v.get(key).and_then(Value::as_object)
}

/// A content attribute: `props[key]`, else a non-CSS `style[key]`.
fn attr<'a>(n: &'a Value, key: &str) -> Option<&'a Value> {
    obj(n, "props")
        .and_then(|p| p.get(key))
        .or_else(|| obj(n, "style").and_then(|s| s.get(key)))
}

fn attr_str<'a>(n: &'a Value, key: &str) -> Option<&'a str> {
    attr(n, key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
}

fn kind_of(n: &Value) -> RenderNodeKind {
    match n.get("kind").and_then(Value::as_str).unwrap_or("") {
        "section" => RenderNodeKind::Section,
        "container" => RenderNodeKind::Container,
        "heading" => RenderNodeKind::Heading,
        "text" | "rich-text" => RenderNodeKind::Text,
        "image" => RenderNodeKind::Image,
        "button" => RenderNodeKind::Button,
        "link" => RenderNodeKind::Link,
        "collection-list" => RenderNodeKind::CollectionList,
        "embed" => RenderNodeKind::Embed,
        // `page` (editor) and `root` (core) render as a div, like the canvas.
        _ => RenderNodeKind::Unknown,
    }
}

fn binding_str(n: &Value, key: &str) -> Option<String> {
    obj(n, "binding")?
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_owned)
}

fn list_collection(n: &Value) -> Option<String> {
    binding_str(n, "collection").or_else(|| attr_str(n, "collection").map(str::to_owned))
}

fn list_limit(n: &Value) -> Option<u32> {
    let limit = obj(n, "binding")?.get("list")?.get("limit")?.as_u64()?;
    u32::try_from(limit).ok()
}

fn children(n: &Value) -> &[Value] {
    n.get("children")
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

/// Every collection slug a collection-list node in `tree` refers to.
pub fn listed_collections(tree: &Value, out: &mut Vec<String>) {
    walk(tree, 0, &mut |n| {
        if kind_of(n) == RenderNodeKind::CollectionList {
            if let Some(slug) = list_collection(n) {
                if !out.contains(&slug) {
                    out.push(slug);
                }
            }
        }
    });
}

fn push_new(out: &mut Vec<String>, value: &str) {
    if !out.iter().any(|o| o == value) {
        out.push(value.to_owned());
    }
}

/// Media ids in the image and rich text fields of `items`.
pub fn image_field_values(fields: &[SchemaField], items: &[PublishedItem], out: &mut Vec<String>) {
    for f in fields {
        let values = items
            .iter()
            .filter_map(|i| i.data.get(&f.key).and_then(Value::as_str));
        match f.field_type {
            FieldType::Image => values
                .filter(|id| gesso_core::content::validate_media_id(id).is_ok())
                .for_each(|id| push_new(out, id)),
            FieldType::RichText => values
                .flat_map(gesso_render::rich_text_images)
                .for_each(|(_, id)| push_new(out, &id)),
            _ => {}
        }
    }
}

/// Every image `src` in `tree`, those in rich text included.
pub fn image_srcs(tree: &Value, out: &mut Vec<String>) {
    walk(tree, 0, &mut |n| {
        if kind_of(n) == RenderNodeKind::Image {
            if let Some(src) = attr_str(n, "src") {
                push_new(out, src);
            }
        }
        if let Some(html) = text_of(n).filter(|_| is_rich(n)) {
            for (src, _) in gesso_render::rich_text_images(html) {
                push_new(out, &src);
            }
        }
    });
}

fn walk(n: &Value, depth: usize, f: &mut dyn FnMut(&Value)) {
    if depth >= MAX_DEPTH || !n.is_object() {
        return;
    }
    f(n);
    for c in children(n) {
        walk(c, depth + 1, f);
    }
}

pub(crate) fn node(
    n: &Value,
    media: &dyn MediaSource,
    depth: usize,
    budget: &mut usize,
) -> Option<RenderNode> {
    if depth >= MAX_DEPTH || *budget == 0 || !n.is_object() {
        return None;
    }
    *budget -= 1;
    let kind = kind_of(n);
    let id = n.get("id").and_then(Value::as_str).unwrap_or("");
    let mut out = RenderNode::new(id, kind);
    out.style = style(n);
    out.rich = is_rich(n);
    let text = text_of(n);
    if let Some(html) = text.filter(|_| out.rich) {
        out.text_images = rich_images(html, media);
    }
    let href = attr_str(n, "href");
    out.anchor = attr_str(n, "anchor")
        .filter(|s| gesso_core::changes::looks_like_anchor(s))
        .map(str::to_owned);
    match kind {
        RenderNodeKind::Heading => {
            out.level = Some(
                attr(n, "level")
                    .and_then(Value::as_u64)
                    .filter(|l| (1..=6).contains(l))
                    .map_or(1, |l| l as u8),
            );
            out.text = text.map(str::to_owned);
        }
        RenderNodeKind::Button => {
            let label = attr_str(n, "label");
            out.text = Some(label.or(text).unwrap_or("Button").to_owned());
            out.href = href.map(str::to_owned);
        }
        RenderNodeKind::Link => {
            out.text = text.or(href).map(str::to_owned);
            out.href = href.map(str::to_owned);
        }
        RenderNodeKind::Image => {
            if let Some(src) = attr_str(n, "src") {
                let alt = attr_str(n, "alt");
                let mut img = media
                    .resolve(src)
                    .unwrap_or_else(|| ImageAsset::new(src, ""));
                if let Some(alt) = alt {
                    img.alt = alt.to_owned();
                }
                out.image = Some(img);
            }
        }
        RenderNodeKind::CollectionList => {
            out.collection = list_collection(n);
            out.limit = list_limit(n);
        }
        RenderNodeKind::Embed => {
            out.href = href.map(str::to_owned);
            out.text = text.map(str::to_owned);
        }
        _ => out.text = text.map(str::to_owned),
    }
    if kind != RenderNodeKind::CollectionList {
        out.bind = binding_str(n, "field");
        out.bind_href = binding_str(n, "href");
    }
    for c in children(n) {
        if let Some(child) = node(c, media, depth + 1, budget) {
            out.children.push(child);
        }
    }
    Some(out)
}

fn style(n: &Value) -> Style {
    let mut base = Style::default();
    let mut tablet = Style::default();
    let mut mobile = Style::default();
    if let Some(map) = obj(n, "style") {
        for (key, value) in map {
            let (target, prop) = if let Some(p) = key.strip_prefix("tablet:") {
                (&mut tablet, p)
            } else if let Some(p) = key.strip_prefix("mobile:") {
                (&mut mobile, p)
            } else if ATTR_KEYS.contains(&key.as_str()) {
                continue;
            } else {
                (&mut base, key.as_str())
            };
            if let Some(v) = css_value(prop, value) {
                // The renderer normalizes names and drops anything off the allowlist.
                target.props.insert(prop.to_owned(), v);
            }
        }
    }
    // Editor props the canvas turns into CSS.
    if let Some(props) = obj(n, "props") {
        for key in ["padding", "gap"] {
            if let Some(v) = props.get(key).filter(|v| v.is_number()) {
                if let Some(v) = css_value(key, v) {
                    base.props.entry(key.to_owned()).or_insert(v);
                }
            }
        }
    }
    if !tablet.props.is_empty() {
        base.tablet = Some(Box::new(tablet));
    }
    if !mobile.props.is_empty() {
        base.mobile = Some(Box::new(mobile));
    }
    base
}

pub(crate) fn css_value(prop: &str, value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => {
            let f = n.as_f64().filter(|f| f.is_finite())?;
            // Same bounds the canvas applies.
            let max = match prop {
                "padding" => Some(256.0),
                "gap" => Some(128.0),
                _ => None,
            };
            if max.is_some_and(|max| !(0.0..=max).contains(&f)) {
                return None;
            }
            let num = if f.fract() == 0.0 && f.abs() < 1e15 {
                format!("{f:.0}")
            } else {
                format!("{f}")
            };
            let px = PX_PROPS.contains(&prop) || PX_PROPS.contains(&kebab(prop).as_str());
            Some(if px && f != 0.0 { num + "px" } else { num })
        }
        _ => None,
    }
}

fn kebab(prop: &str) -> String {
    let mut out = String::with_capacity(prop.len() + 4);
    for c in prop.chars() {
        if c.is_ascii_uppercase() {
            out.push('-');
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

fn seo(map: &Map<String, Value>) -> Seo {
    let s = |k: &str| map.get(k).and_then(Value::as_str).map(str::to_owned);
    Seo {
        title: s("title"),
        social_title: s("social_title"),
        social_description: s("social_description"),
        social_image: s("social_image"),
        metadata_enabled: matches!(map.get("metadata_enabled"), Some(Value::Bool(true))),
        description: s("description"),
        canonical: s("canonical"),
        noindex: matches!(map.get("noindex"), Some(Value::Bool(true))),
    }
}

/// Unix milliseconds → `YYYY-MM-DD` (UTC), for sitemap `<lastmod>`.
pub fn iso_date(ms: i64) -> String {
    let days = ms.div_euclid(86_400_000);
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

#[cfg(test)]
mod tests;
