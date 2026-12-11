//! Adapter from stored content (`gesso_core::content`, `gesso_db::published`)
//! to the shared renderer's input types (`gesso_render`).
//!
//! The renderer itself lives in `gesso-render`; this module only maps data so
//! that published HTML has the same element structure as the editor canvas
//! (`editor/src/canvas/runtime.ts`):
//!
//! | kind              | canvas tag                  | published tag          |
//! |-------------------|-----------------------------|------------------------|
//! | page / root       | `div`                       | `div`                  |
//! | section           | `section`                   | `section`              |
//! | container         | `div`                       | `div`                  |
//! | heading           | `h1`..`h6` (default `h1`)   | same                   |
//! | text              | `p`                         | `p`                    |
//! | button            | `a` with href, else `button`| same                   |
//! | link              | `a`                         | `a`                    |
//! | image             | `img`                       | `img` (+ srcset)       |
//! | collection-list   | `div`                       | `div` + one copy of the children per published item |
//!
//! Editor props live in the node's `style` map (core `Node` has no separate
//! props bag). Keys in [`ATTR_KEYS`] are content/attributes; every other key is
//! CSS. Numeric CSS lengths get `px`, like the canvas does for padding and gap.
//! `tablet:<prop>` and `mobile:<prop>` keys become breakpoint overrides.

use gesso_core::content::{FieldType, Node};
use gesso_db::published::{PublishedItem, PublishedPage, SchemaField};
use gesso_render::{
    Collection, CollectionItem, FieldValue, ImageAsset, ImageVariant, RenderNode, RenderNodeKind,
    RenderPage, Seo, Style,
};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// Where image variants (for `srcset`) and media ids come from.
///
/// This is the seam for media (#6 / PR #35). Publish asks it for the resized
/// variants of every image URL and to resolve media ids stored in `image`
/// fields. Until the media table exists, [`NoVariants`] yields nothing, so
/// images render with a plain `src` and image *fields* are omitted.
pub trait VariantSource: Send + Sync {
    /// Resized copies of the image at `src` (e.g. 480 / 960 / 1600 px wide).
    fn variants(&self, src: &str) -> Vec<ImageVariant>;
    /// The image stored under media id `id`, with its variants.
    fn image(&self, id: &str) -> Option<ImageAsset>;
}

/// No media table yet: no variants, no media ids.
///
/// TODO(#6): after #35 merges, add a `MediaVariants` source that loads the
/// site's media rows once (one query) into a map keyed by URL and id, and pass
/// it to `publish::publish_site` instead of `NoVariants` (see
/// `publish::run_cli`). Nothing else needs to change: `ImageAsset::variants`
/// already feeds `srcset`/`sizes` in `gesso-render`.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoVariants;

impl VariantSource for NoVariants {
    fn variants(&self, _src: &str) -> Vec<ImageVariant> {
        Vec::new()
    }

    fn image(&self, _id: &str) -> Option<ImageAsset> {
        None
    }
}

/// Style-map keys that are node content or attributes, never CSS.
pub const ATTR_KEYS: &[&str] = &[
    "alt",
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

/// Published page → renderer page.
pub fn page(p: &PublishedPage, media: &dyn VariantSource) -> RenderPage {
    RenderPage {
        id: p.id.clone(),
        slug: p.slug.clone(),
        title: p.title.clone(),
        updated_at: Some(iso_date(p.published_at)),
        seo: seo(&p.seo),
        tree: node(&p.tree, media),
    }
}

/// Published items → renderer collection. Only keys in `fields` are kept.
pub fn collection(
    slug: &str,
    fields: &[SchemaField],
    items: &[PublishedItem],
    media: &dyn VariantSource,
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
    media: &dyn VariantSource,
) -> BTreeMap<String, FieldValue> {
    let mut out = BTreeMap::new();
    for f in fields {
        let Some(v) = data.get(&f.key) else {
            continue;
        };
        let value = match (f.field_type, v) {
            (FieldType::Text, Value::String(s)) => FieldValue::Text(s.clone()),
            (FieldType::RichText, Value::String(s)) => FieldValue::RichText(s.clone()),
            (FieldType::Date, Value::String(s)) => FieldValue::Date(s.clone()),
            (FieldType::Reference, Value::String(s)) => FieldValue::Ref(s.clone()),
            (FieldType::Number, Value::Number(n)) => match n.as_f64() {
                Some(n) => FieldValue::Number(n),
                None => continue,
            },
            (FieldType::Bool, Value::Bool(b)) => FieldValue::Boolean(*b),
            (FieldType::Image, Value::String(id)) => match media.image(id) {
                Some(img) => FieldValue::Image(img),
                None => continue,
            },
            _ => continue,
        };
        out.insert(f.key.clone(), value);
    }
    out
}

/// Every collection slug a collection-list node in `tree` refers to.
pub fn listed_collections(tree: &Node, out: &mut Vec<String>) {
    if kind(&tree.kind) == RenderNodeKind::CollectionList {
        if let Some(slug) = list_collection(tree) {
            if !out.contains(&slug) {
                out.push(slug);
            }
        }
    }
    for c in &tree.children {
        listed_collections(c, out);
    }
}

fn list_collection(n: &Node) -> Option<String> {
    n.binding
        .as_ref()
        .map(|b| b.collection.clone())
        .or_else(|| str_attr(&n.style, "collection").map(str::to_owned))
}

/// Core node → renderer node (recursive; depth is bounded by core validation
/// and again by `gesso_render::MAX_TREE_DEPTH`).
pub fn node(n: &Node, media: &dyn VariantSource) -> RenderNode {
    let kind = kind(&n.kind);
    let mut out = RenderNode::new(n.id.clone(), kind);
    out.style = style(&n.style);
    out.rich = n.kind == "rich-text" || matches!(n.style.get("rich"), Some(Value::Bool(true)));
    let text = n
        .text
        .as_deref()
        .or_else(|| str_attr(&n.style, "text"))
        .filter(|s| !s.is_empty());
    let href = str_attr(&n.style, "href").filter(|s| !s.is_empty());
    match kind {
        RenderNodeKind::Heading => {
            out.level = Some(
                n.style
                    .get("level")
                    .and_then(Value::as_u64)
                    .filter(|l| (1..=6).contains(l))
                    .map_or(1, |l| l as u8),
            );
            out.text = text.map(str::to_owned);
        }
        RenderNodeKind::Button => {
            let label = str_attr(&n.style, "label").filter(|s| !s.is_empty());
            out.text = Some(label.or(text).unwrap_or("Button").to_owned());
            out.href = href.map(str::to_owned);
        }
        RenderNodeKind::Link => {
            out.text = text.or(href).map(str::to_owned);
            out.href = href.map(str::to_owned);
        }
        RenderNodeKind::Image => {
            if let Some(src) = str_attr(&n.style, "src").filter(|s| !s.is_empty()) {
                let mut img = ImageAsset::new(src, str_attr(&n.style, "alt").unwrap_or(""));
                img.variants = media.variants(src);
                out.image = Some(img);
            }
        }
        RenderNodeKind::CollectionList => {
            out.collection = list_collection(n);
        }
        _ => out.text = text.map(str::to_owned),
    }
    if kind != RenderNodeKind::CollectionList {
        out.bind = n.binding.as_ref().map(|b| b.field.clone());
    }
    out.children = n.children.iter().map(|c| node(c, media)).collect();
    out
}

fn kind(k: &str) -> RenderNodeKind {
    match k {
        "section" => RenderNodeKind::Section,
        "container" => RenderNodeKind::Container,
        "heading" => RenderNodeKind::Heading,
        "text" | "rich-text" => RenderNodeKind::Text,
        "image" => RenderNodeKind::Image,
        "button" => RenderNodeKind::Button,
        "link" => RenderNodeKind::Link,
        "collection-list" => RenderNodeKind::CollectionList,
        // `page` (editor) and `root` (core) render as the canvas does: a div.
        _ => RenderNodeKind::Unknown,
    }
}

fn str_attr<'a>(style: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    style.get(key).and_then(Value::as_str)
}

fn style(map: &Map<String, Value>) -> Style {
    let mut base = Style::default();
    let mut tablet = Style::default();
    let mut mobile = Style::default();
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
            // `gesso_render` normalizes names and drops anything not allowlisted.
            target.props.insert(prop.to_owned(), v);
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

fn css_value(prop: &str, value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => {
            let f = n.as_f64().filter(|f| f.is_finite())?;
            // Same bounds the canvas applies before it shows a value.
            let bounds = match prop {
                "padding" => Some(256.0),
                "gap" => Some(128.0),
                _ => None,
            };
            if let Some(max) = bounds {
                if !(0.0..=max).contains(&f) {
                    return None;
                }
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
    Seo {
        description: map
            .get("description")
            .and_then(Value::as_str)
            .map(str::to_owned),
        canonical: map
            .get("canonical")
            .and_then(Value::as_str)
            .map(str::to_owned),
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
