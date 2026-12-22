//! Static HTML/CSS renderer for GessoCMS page trees.
//!
//! Turns a layout tree into a complete HTML document with inlined atomic CSS.
//! There is **no executable JavaScript** in the output. Text and attributes are escaped;
//! rich text is allowlist-sanitized (`richtext.json`). Images get `width`/`height` (to avoid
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
mod embed;
mod error;
mod escape;
mod ext;
mod head;
mod html;
mod model;
mod paths;
mod redirects;
mod richtext;
mod sanitize;
mod sitemap;
mod writer;

pub use embed::{parse_embed, EmbedProvider, SafeEmbed};
pub use error::RenderError;
pub use ext::{
    catalog, extra_files, manifest, merge_config, Category, ConfigError, ExtensionRuntime,
    Manifest, Permission, CATEGORIES,
};
pub use head::{
    sanitize_favicon, sanitize_head_html, sanitize_webfont_family, sanitize_webfont_href,
    MAX_HEAD_HTML,
};
pub use html::{
    render_not_found, render_page, render_page_with, RenderOptions, RenderedPage, MAX_TREE_DEPTH,
};
pub use model::{
    Collection, CollectionItem, FieldValue, ImageAsset, ImageVariant, RenderNode, RenderNodeKind,
    RenderPage, RenderSite, RichText, Seo, Style,
};
pub use redirects::{render_redirect_html, render_redirect_rules, render_robots};
pub use richtext::{rich_text_embeds, rich_text_images, rich_text_plain};
pub use sanitize::sanitize_rich_text;
pub use sitemap::render_sitemap;
pub use writer::{write_site, write_site_with, WriteReport};
