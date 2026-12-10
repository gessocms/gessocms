//! Static HTML/CSS renderer for GessoCMS page trees.
//!
//! Turns a layout tree into a complete HTML document with inlined atomic CSS.
//! There is **no JavaScript** in the output. Text and attributes are escaped;
//! rich text is allowlist-sanitized. Images get `width`/`height` (to avoid
//! layout shift), `srcset` from media variants, and `loading="lazy"` except
//! the first image (LCP).
//!
//! Input types are local for now.
//! TODO(#2): switch to `gesso_core::content` types once that issue merges.
//!
//! ```
//! use gesso_render::{Node, NodeKind, Page, RenderOptions, Site, render_page};
//!
//! let page = Page::new(
//!     "01h",
//!     "",
//!     "Home",
//!     Node::new("n1", NodeKind::Heading)
//!         .with_text("Hello")
//!         .with_level(1),
//! );
//! let site = Site::single(page);
//! let rendered = render_page(&site, &site.pages[0], &RenderOptions::default());
//! assert!(rendered.html.contains("<h1>Hello</h1>"));
//! assert!(!rendered.html.contains("<script"));
//! ```

#![forbid(unsafe_code)]

mod css;
mod error;
mod escape;
mod html;
mod model;
mod paths;
mod sanitize;
mod sitemap;
mod writer;

pub use error::RenderError;
pub use html::{render_page, RenderOptions, RenderedPage};
pub use model::{
    Collection, CollectionItem, FieldValue, ImageAsset, ImageVariant, Node, NodeKind, Page, Seo,
    Site, Style,
};
pub use sitemap::render_sitemap;
pub use writer::{write_site, WriteReport};
