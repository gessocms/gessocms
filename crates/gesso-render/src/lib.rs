//! Static HTML/CSS renderer for GessoCMS page trees.
//!
//! Turns a layout tree into a complete HTML document with inlined atomic CSS.
//! There is **no executable JavaScript** in the output unless the site turned
//! on an analytics provider or Gesso's own page views. Text and attributes are escaped;
//! rich text is allowlist-sanitized (`richtext.json`). Images get `width`/`height` (to avoid
//! layout shift), `srcset` from media variants, and `loading="lazy"` except
//! the first image (LCP).
//!
//! Input types are a thin adapter (`RenderNode`, `RenderPage`, `RenderSite`)
//! so they do not collide with `gesso_core::content`. [`Resolver`] turns the
//! bindings of a tree into plain content; the HTML is written from the result.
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

pub mod addon;
mod analytics;
mod blocks;
mod closed;
mod csp;
mod css;
mod dark;
mod data;
mod embed;
mod error;
mod escape;
mod ext;
mod feeds;
mod format;
mod head;
mod html;
pub mod local;
mod lookup;
mod markdown;
mod model;
mod modes;
mod outside;
mod pager;
mod paths;
mod phrases;
mod redirects;
mod resolve;
mod richtext;
mod room;
mod sanitize;
mod search;
mod shelf;
mod shell;
mod sides;
mod sitemap;
mod theme;
mod tongues;
mod webfont;
mod words;
mod writer;

pub use analytics::{AnalyticsProvider, AnalyticsTag, MetricsTag, Sources, MAX_ANALYTICS_TAGS};
pub use blocks::{Drawing, Marks, Place, Special};
pub use closed::closed;
pub use csp::{embeds_on, Outside, SitePolicy, HOST_PLACEHOLDER};
pub use dark::{night, NightStyles};
pub use data::shown_image;
pub use embed::{map_place, parse_embed, EmbedProvider, SafeEmbed};
pub use error::RenderError;
pub use escape::escape;
pub use ext::{
    catalog, extra_files, manifest, merge_config, Category, ConfigError, ExtensionRuntime,
    Manifest, Permission, CATEGORIES,
};
pub use feeds::{rfc822, Feed, FeedEntry, FEED_ENTRIES};
pub use format::Formats;
pub use head::{
    check_head_html, check_head_html_with, sanitize_favicon, sanitize_head_html, HeadCheck,
    RemovedTag, MAX_HEAD_HTML,
};
pub use html::{
    fallback_home, page_extras, render_page, render_page_with, PageExtras, RenderOptions,
    RenderedPage, MAX_TREE_DEPTH,
};
pub use lookup::{
    is_lookup, lookup_list, page_words, room, room_of, rooms, Before, Room, LOOKUP_FILE,
};
pub use markdown::{
    from_markdown, to_markdown, to_open_markdown, without_kept, Form, MarkdownError, Picture,
};
pub use model::{
    Alternate, CaptionAsset, Collection, CollectionItem, Crumb, FeedLink, FieldValue, FileAsset,
    FontAsset, FontCss, HeadAssets, ImageAsset, ImageVariant, ItemInfo, PageLinks, PageMeta,
    Person, Picked, RenderNode, RenderNodeKind, RenderPage, RenderSite, RichText, Seo,
    SiteLanguage, Style,
};
pub use modes::{modes_script, MODES_SCRIPT};
pub use outside::{
    code_embed_id, CodeEmbed, OutsideCode, CODE_FOLDER, CODE_SCHEME, MAX_CODE_EMBEDS,
};
pub use pager::page_links;
pub use paths::{page_path, plain_origin};
pub use redirects::{render_redirect_html, render_redirect_rules, render_robots};
pub use resolve::{
    Answer, At, Bound, Current, CutOff, Gaps, ListRead, Paging, Partly, Question, Reads, Resolved,
    Resolver, Seen, Tongue, View, MAX_RESOLVED_BYTES, MAX_RESOLVED_NODES, MAX_VIEW_BYTES,
};
pub use richtext::{
    first_paragraph, linked_file, player_of, relink_rich_text, rich_text_embeds,
    rich_text_lacks_alt, rich_text_media, rich_text_plain, TextMedia,
};
pub use sanitize::sanitize_rich_text;
pub use search::excerpt;
pub use shelf::{Html, Shelf};
pub use shell::{
    draw_shell, fill_slot, not_found, not_found_site, own_page, own_part, DrawnShell, MenuLink,
    SiteFooter, SiteHeader, SiteShell,
};
pub use sitemap::{
    render_sitemap, sitemap_entry, sitemap_files_of, sitemap_names, sitemap_of, MAX_URLS,
};
pub use theme::{
    contrast_between, dark_colors, theme_colors, theme_font, theme_fonts, weak_contrast, SiteTheme,
    WeakContrast,
};
pub use webfont::{
    sanitize_webfont_family, sanitize_webfont_href, webfont_host, WebfontHost, WEBFONT_HOSTS,
};
pub use words::{home_words, speaks, words, Words};
pub use writer::{list_files, list_names, site_files, write_site, write_site_with, WriteReport};
