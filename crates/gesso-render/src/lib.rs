//! Static HTML/CSS renderer for GessoCMS page trees.
//!
//! Turns a layout tree into a complete HTML document with inlined atomic CSS.
//! There is **no JavaScript** in the output. Text and attributes are escaped;
//! rich text is allowlist-sanitized. Images get `width`/`height` (to avoid
//! layout shift), `srcset` from media variants, and `loading="lazy"` except
//! the first image (LCP).
//!
//! Input types are a thin adapter (`RenderNode`, `RenderPage`, `RenderSite`)
//! so they do not collide with `gesso_core::content`.
//! TODO(#18): switch to `gesso_core::content` types once that PR merges.
//!
//! ```
//! use gesso_render::{
//!     RenderNode, RenderNodeKind, RenderPage, RenderOptions, RenderSite, render_page,
//! };
//!
//! let page = RenderPage::new(
//!     "01h",
//!     "",
//!     "Home",
//!     RenderNode::new("n1", RenderNodeKind::Heading)
//!         .with_text("Hello")
//!         .with_level(1),
//! );
//! let site = RenderSite::single(page);
//! let rendered = render_page(&site, &site.pages[0], &RenderOptions::default()).unwrap();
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
mod redirects;
mod sanitize;
mod sitemap;
mod writer;

pub use error::RenderError;
pub use html::{render_not_found, render_page, RenderOptions, RenderedPage, MAX_TREE_DEPTH};
pub use model::{
    Collection, CollectionItem, FieldValue, ImageAsset, ImageVariant, RenderNode, RenderNodeKind,
    RenderPage, RenderSite, Seo, Style,
};
pub use redirects::{render_redirect_html, render_redirect_rules, render_robots};
pub use sitemap::render_sitemap;
pub use writer::{write_site, WriteReport};
