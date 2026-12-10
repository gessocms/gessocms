//! Local input types for the renderer.
//!
//! TODO(#2): switch to `gesso_core::content` types once that issue merges.
//! Other agents own `gesso-core`; this crate must not depend on it yet.
//!
//! Node kinds match the alpha set from the canvas issue: section, container,
//! heading, text, image, button, link, collection list.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A site to publish: pages plus the collections those pages may list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Site {
    /// Display name (not currently emitted; reserved for later).
    pub name: String,
    /// Origin used for canonical URLs and the sitemap, with no trailing slash.
    pub base_url: String,
    /// `html lang` value. Defaults to `"en"` when empty.
    pub lang: String,
    pub pages: Vec<Page>,
    pub collections: Vec<Collection>,
}

impl Site {
    /// A one-page site for tests and benches.
    #[must_use]
    pub fn single(page: Page) -> Self {
        Self {
            name: "test".into(),
            base_url: "https://example.com".into(),
            lang: "en".into(),
            pages: vec![page],
            collections: vec![],
        }
    }
}

/// One page. `tree` is the layout root.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Page {
    pub id: String,
    /// Empty, `/` or `index` is the home page. Otherwise `[a-z0-9-]+` segments.
    pub slug: String,
    pub title: String,
    /// ISO-8601 timestamp for sitemap `<lastmod>`, if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    #[serde(default)]
    pub seo: Seo,
    pub tree: Node,
}

impl Page {
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        slug: impl Into<String>,
        title: impl Into<String>,
        tree: Node,
    ) -> Self {
        Self {
            id: id.into(),
            slug: slug.into(),
            title: title.into(),
            updated_at: None,
            seo: Seo::default(),
            tree,
        }
    }
}

/// Optional SEO fields stored on the page (`seo_json` in the architecture draft).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seo {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Override the canonical URL. Still sanitized before emit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canonical: Option<String>,
    #[serde(default)]
    pub noindex: bool,
}

/// One element in the layout tree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub id: String,
    pub kind: NodeKind,
    #[serde(default)]
    pub style: Style,
    /// Literal text. Ignored when a binding resolves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Treat `text` (or a bound rich-text field) as HTML and sanitize it.
    #[serde(default)]
    pub rich: bool,
    /// Collection field key to resolve when this node is inside a list item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub href: Option<String>,
    /// Heading level 1–6. Defaults to 2.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<ImageAsset>,
    /// Collection slug for [`NodeKind::CollectionList`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collection: Option<String>,
    #[serde(default)]
    pub children: Vec<Node>,
}

impl Node {
    #[must_use]
    pub fn new(id: impl Into<String>, kind: NodeKind) -> Self {
        Self {
            id: id.into(),
            kind,
            style: Style::default(),
            text: None,
            rich: false,
            bind: None,
            href: None,
            level: None,
            image: None,
            collection: None,
            children: Vec::new(),
        }
    }

    #[must_use]
    pub fn with_text(mut self, text: impl Into<String>) -> Self {
        self.text = Some(text.into());
        self
    }

    #[must_use]
    pub fn with_rich(mut self, html: impl Into<String>) -> Self {
        self.text = Some(html.into());
        self.rich = true;
        self
    }

    #[must_use]
    pub fn with_bind(mut self, field: impl Into<String>) -> Self {
        self.bind = Some(field.into());
        self
    }

    #[must_use]
    pub fn with_href(mut self, href: impl Into<String>) -> Self {
        self.href = Some(href.into());
        self
    }

    #[must_use]
    pub fn with_level(mut self, level: u8) -> Self {
        self.level = Some(level);
        self
    }

    #[must_use]
    pub fn with_image(mut self, image: ImageAsset) -> Self {
        self.image = Some(image);
        self
    }

    #[must_use]
    pub fn with_collection(mut self, slug: impl Into<String>) -> Self {
        self.collection = Some(slug.into());
        self
    }

    #[must_use]
    pub fn with_style_prop(mut self, prop: impl Into<String>, value: impl Into<String>) -> Self {
        self.style.props.insert(prop.into(), value.into());
        self
    }

    #[must_use]
    pub fn with_child(mut self, child: Node) -> Self {
        self.children.push(child);
        self
    }

    #[must_use]
    pub fn with_children(mut self, children: Vec<Node>) -> Self {
        self.children = children;
        self
    }
}

/// Alpha node kinds. Unknown values deserialize as [`NodeKind::Unknown`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NodeKind {
    Section,
    Container,
    Heading,
    Text,
    Image,
    Button,
    Link,
    CollectionList,
    #[serde(other)]
    Unknown,
}

/// CSS props plus optional tablet/mobile overrides.
///
/// Property names are CSS kebab-case (`font-size`). Values are sanitized before
/// they are emitted; `url(` is rejected so background images cannot inject CSS.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Style {
    #[serde(default)]
    pub props: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tablet: Option<Box<Style>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mobile: Option<Box<Style>>,
}

/// An image and its resized variants (see the media issue: 480 / 960 / 1600).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageAsset {
    pub src: String,
    #[serde(default)]
    pub alt: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(default)]
    pub variants: Vec<ImageVariant>,
}

impl ImageAsset {
    #[must_use]
    pub fn new(src: impl Into<String>, alt: impl Into<String>) -> Self {
        Self {
            src: src.into(),
            alt: alt.into(),
            width: None,
            height: None,
            variants: Vec::new(),
        }
    }

    #[must_use]
    pub fn with_size(mut self, width: u32, height: u32) -> Self {
        self.width = Some(width);
        self.height = Some(height);
        self
    }

    #[must_use]
    pub fn with_variant(mut self, src: impl Into<String>, width: u32) -> Self {
        self.variants.push(ImageVariant {
            src: src.into(),
            width,
        });
        self
    }
}

/// One width in a `srcset`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageVariant {
    pub src: String,
    pub width: u32,
}

/// A collection whose published items can fill a list node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Collection {
    pub slug: String,
    pub items: Vec<CollectionItem>,
}

/// One published item. The renderer does not see drafts; the caller filters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CollectionItem {
    pub slug: String,
    pub data: BTreeMap<String, FieldValue>,
}

/// Field types from the architecture draft.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "lowercase")]
pub enum FieldValue {
    Text(String),
    RichText(String),
    Number(f64),
    Date(String),
    Image(ImageAsset),
    Boolean(bool),
    Ref(String),
}
