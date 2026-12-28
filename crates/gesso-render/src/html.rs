//! Page tree → HTML document. No executable JavaScript. Inline critical CSS.

use crate::blocks::{self, Around, Marks, Special};
use crate::css::{look_class, CssIntern};
use crate::dark::Mode;
use crate::error::RenderError;
use crate::escape::{escape_attr_into, escape_text_into};
use crate::ext::{self, ExtensionRuntime, Heading};
use crate::model::{
    FieldValue, FontCss, ImageAsset, PageMeta, RenderNode, RenderNodeKind, RenderPage, RenderSite,
};
use crate::modes::modes_script;
use crate::paths::{metadata_url, page_url, site_href, validate_base_url};
use crate::room::Room;
use crate::sanitize::{sanitize_url, UrlKind};
use crate::sides::Sides;
use crate::{data, pager, richtext, shell, theme};
use gesso_core::blocks::Looks;
use gesso_core::design::{Design, Look};
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// Maximum layout-tree depth. Matches `serde_json`'s default nesting limit.
pub const MAX_TREE_DEPTH: usize = 128;

/// How to serialize a page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderOptions {
    /// Newlines and two-space indent. Default off (smallest output).
    pub pretty: bool,
    /// Emit the tiny CSS reset. Default on.
    pub include_reset: bool,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            pretty: false,
            include_reset: true,
        }
    }
}

impl RenderOptions {
    /// Readable HTML for snapshots and debugging.
    #[must_use]
    pub fn pretty() -> Self {
        Self {
            pretty: true,
            include_reset: true,
        }
    }
}

/// Rendered page: the full HTML document and the stylesheet body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedPage {
    pub html: String,
    /// Stylesheet body (no `<style>` wrapper). Useful for tests and later file emit.
    pub css: String,
}

/// Render one page of `site` to a complete HTML document.
///
/// Bindings and collection lists are resolved from `site.collections`. To
/// render many pages, or an item template, resolve them with one shared
/// [`Resolver`](crate::Resolver) first.
/// Output contains no executable `<script>` tags unless the site turned on
/// analytics. JSON-LD data blocks are emitted only when the `json-ld-article`
/// extension is enabled.
pub fn render_page(
    site: &RenderSite,
    page: &RenderPage,
    opts: &RenderOptions,
) -> Result<RenderedPage, RenderError> {
    render_page_with(site, page, opts, &ExtensionRuntime::empty())
}

/// Same as [`render_page`], applying enabled first-party extensions.
pub fn render_page_with(
    site: &RenderSite,
    page: &RenderPage,
    opts: &RenderOptions,
    ext: &ExtensionRuntime,
) -> Result<RenderedPage, RenderError> {
    validate_base_url(&site.base_url)?;
    let tree = &*crate::resolve::resolved(site, &page.tree);
    let dark = Mode::of(&site.shell);
    let dark_tree = dark.zip(site.shell.theme.as_ref()).map(|(_, theme)| {
        let mut tree = tree.clone();
        crate::dark::adapt(&mut tree, theme, &site.shell.design);
        tree
    });
    let tree = dark_tree.as_ref().unwrap_or(tree);
    let mut intern = CssIntern::new(dark).mirrored(site.mirrored);
    intern_tree(tree, &site.shell.design, &mut intern, 0)?;
    let css = intern.emit(opts.include_reset);
    let own = ext::own_content(tree);
    let headings = ext::outline(&page.slug, own, ext);
    let words = if ext.is_enabled("reading-time") {
        ext::count_words(own)
    } else {
        0
    };
    let mut html = String::with_capacity(estimate(page, &css));
    write_document(
        &mut html, site, page, tree, opts, &intern, &css, ext, &headings, words,
    )?;
    Ok(RenderedPage { html, css })
}

/// Most pages the stand-in front page links to.
const MAX_FALLBACK_LINKS: usize = 200;

/// A stand-in front page for a site whose published pages do not include a
/// home page: the site name and links to the pages, so visitors to `/` are
/// never met by an error. `None` when there is a home page, or nothing at all.
#[must_use]
pub fn fallback_home(site: &RenderSite, pages: &[PageMeta]) -> Option<RenderPage> {
    if pages.is_empty() || pages.iter().any(|p| crate::paths::is_home(&p.slug)) {
        return None;
    }
    let listed = pages
        .iter()
        .filter(|p| !p.noindex && !p.continued && p.section.is_none())
        .take(MAX_FALLBACK_LINKS);
    let links = listed.map(|p| {
        RenderNode::new(p.slug.clone(), RenderNodeKind::Container).with_child(
            RenderNode::new(p.slug.clone(), RenderNodeKind::Link)
                .with_text(p.title.clone())
                .with_href(crate::paths::url_path(&p.slug)),
        )
    });
    let tree = RenderNode::new("root", RenderNodeKind::Section)
        .with_style_prop("max-width", "640px")
        .with_style_prop("margin", "0 auto")
        .with_style_prop("padding", "64px 24px")
        .with_style_prop("line-height", "2")
        .with_child(
            RenderNode::new("h", RenderNodeKind::Heading)
                .with_text(site.name.clone())
                .with_level(1),
        )
        .with_child(
            RenderNode::new("pages", RenderNodeKind::Container).with_children(links.collect()),
        );
    let mut home = RenderPage::new("home", "", site.name.clone(), tree);
    home.seo.noindex = true;
    Some(home)
}

/// The styles of the site that a node wears, each over the one before it, with
/// their class.
pub(crate) fn worn<'a>(
    node: &RenderNode,
    design: &'a Design,
) -> impl Iterator<Item = (Looks, &'a Look)> {
    let look = look(node, design);
    let classes: Vec<_> = block_styles(node, design)
        .map(|(_, look)| (Looks::Block, look))
        .collect();
    look.into_iter().chain(classes)
}

/// The text or button style that a node wears.
fn look<'a>(node: &RenderNode, design: &'a Design) -> Option<(Looks, &'a Look)> {
    let family = node.looks()?;
    Some((family, design.look(family, node.look.as_deref()?)?))
}

/// The block styles that a node wears, with their place in the list.
fn block_styles<'a, 'n>(
    node: &'n RenderNode,
    design: &'a Design,
) -> impl Iterator<Item = (usize, &'a Look)> + use<'a, 'n> {
    let all = design.looks(Looks::Block).iter().enumerate();
    all.filter(|(_, look)| node.classes.contains(&look.id))
}

/// The classes of what a node wears.
pub(crate) fn worn_classes(node: &RenderNode, design: &Design) -> String {
    let classes: Vec<String> = worn(node, design)
        .map(|(family, look)| look_class(family, &look.id))
        .collect();
    classes.join(" ")
}

fn intern_tree(
    node: &RenderNode,
    design: &Design,
    intern: &mut CssIntern,
    level: usize,
) -> Result<(), RenderError> {
    if level >= MAX_TREE_DEPTH {
        return Err(RenderError::MaxDepth);
    }
    if let Some((family, look)) = look(node, design) {
        intern.add_look(family, 0, look);
    }
    for (order, look) in block_styles(node, design) {
        intern.add_look(Looks::Block, order, look);
    }
    intern.add_style(&node.style);
    for child in &node.children {
        intern_tree(child, design, intern, level + 1)?;
    }
    Ok(())
}

fn estimate(page: &RenderPage, css: &str) -> usize {
    256 + page.title.len() + css.len() + 128
}

#[allow(clippy::too_many_arguments)]
fn write_document(
    out: &mut String,
    site: &RenderSite,
    page: &RenderPage,
    tree: &RenderNode,
    opts: &RenderOptions,
    intern: &CssIntern,
    css: &str,
    ext: &ExtensionRuntime,
    headings: &[Heading],
    words: u32,
) -> Result<(), RenderError> {
    let lang = if site.lang.is_empty() {
        "en"
    } else {
        site.lang.as_str()
    };
    out.push_str("<!DOCTYPE html>");
    nl(out, opts);
    out.push_str("<html lang=\"");
    escape_attr_into(lang, out);
    out.push('"');
    if gesso_core::languages::is_rtl(lang) {
        out.push_str(" dir=\"rtl\"");
    }
    out.push('>');
    nl(out, opts);
    out.push_str("<head>");
    write_head(out, site, page, tree, opts, intern, css, ext);
    nl(out, opts);
    out.push_str("</head>");
    nl(out, opts);
    out.push_str("<body>");
    let body = out.len();
    let mut first_image = true;
    let depth = usize::from(opts.pretty);
    if opts.pretty {
        out.push('\n');
    }
    let slug = shell::has_address(page).then_some(page.slug.as_str());
    let whole = !shell::has(tree, RenderNodeKind::Content);
    if whole {
        out.push_str(shell::MAIN);
        nl(out, opts);
        ext::write_start(out, slug, ext, opts);
    } else if shell::leads_up(tree) {
        shell::write_skip(out, site);
        nl(out, opts);
    }
    // Only in the page itself, not under a heading of the blocks around it.
    let below = slug.and_then(|_| ext::heading_place(ext::own_content(tree)));
    write_node(
        out,
        site,
        page,
        tree,
        intern,
        opts,
        depth,
        0,
        &mut first_image,
        ext,
        headings,
        words,
        below,
        // Older pages keep their bytes until somebody publishes them again.
        page.tells.then(Room::window),
    )?;
    if whole {
        let timed = slug.is_none() || below.is_some();
        ext::write_end(out, &site.lang, ext, opts, words, timed);
        nl(out, opts);
        out.push_str(shell::MAIN_END);
    }
    if let Some(sides) = Sides::of(site).filter(|_| page.tells) {
        let written = out.split_off(body);
        sides.write(&written, out);
    }
    if opts.pretty {
        out.push('\n');
    }
    out.push_str("</body>");
    nl(out, opts);
    out.push_str("</html>");
    if opts.pretty {
        out.push('\n');
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn write_head(
    out: &mut String,
    site: &RenderSite,
    page: &RenderPage,
    tree: &RenderNode,
    opts: &RenderOptions,
    intern: &CssIntern,
    css: &str,
    ext: &ExtensionRuntime,
) {
    let indent = if opts.pretty { "\n" } else { "" };
    out.push_str(indent);
    out.push_str("<meta charset=\"utf-8\">");
    out.push_str(indent);
    out.push_str("<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">");
    out.push_str(indent);
    out.push_str("<title>");
    let title = page.seo.title.as_deref().unwrap_or(&page.title);
    let title = &*if page.number() > 1 {
        let number = pager::page_name(&site.lang, page.number());
        Cow::Owned(format!("{title} - {number}"))
    } else {
        Cow::Borrowed(title)
    };
    escape_text_into(title, out);
    out.push_str("</title>");
    if let Some(desc) = page.seo.description.as_deref().filter(|s| !s.is_empty()) {
        out.push_str(indent);
        out.push_str("<meta name=\"description\" content=\"");
        escape_attr_into(desc, out);
        out.push_str("\">");
    }
    if page.seo.noindex {
        out.push_str(indent);
        out.push_str("<meta name=\"robots\" content=\"noindex,nofollow\">");
    }
    let canonical = page
        .seo
        .canonical
        .as_deref()
        // It names the first page, and the others are not copies of that.
        .filter(|_| page.number() == 1)
        .and_then(|url| metadata_url(url, &site.base_url))
        .or_else(|| page_url(&site.base_url, &page.path()))
        .filter(|_| shell::has_address(page));
    if let Some(canonical) = canonical.as_deref() {
        out.push_str(indent);
        out.push_str("<link rel=\"canonical\" href=\"");
        escape_attr_into(canonical, out);
        out.push_str("\">");
    }
    if page.number() == 1 && !page.seo.noindex {
        for (lang, href) in crate::tongues::alternates(site, page) {
            let _ = write!(
                out,
                "{indent}<link rel=\"alternate\" hreflang=\"{lang}\" href=\""
            );
            escape_attr_into(&href, out);
            out.push_str("\">");
        }
    }
    if let Some(links) = &page.paging {
        let (previous, next) = pager::around(&page.slug, links);
        for (rel, path) in [("prev", previous), ("next", next)] {
            if let Some(path) = path {
                let href = site_href(&site.base_url, &path);
                let _ = write!(out, "{indent}<link rel=\"{rel}\" href=\"");
                escape_attr_into(&href, out);
                out.push_str("\">");
            }
        }
    }
    if page.tells
        || page.seo.metadata_enabled
        || page.seo.title.is_some()
        || page.seo.social_title.is_some()
        || page.seo.social_description.is_some()
        || page.seo.social_image.is_some()
        || page.item.is_some()
    {
        let social_title = page.seo.social_title.as_deref().unwrap_or(title);
        let social_description = page
            .seo
            .social_description
            .as_deref()
            .or(page.seo.description.as_deref())
            .filter(|description| !description.is_empty())
            .map(Cow::Borrowed)
            .or_else(|| {
                data::first_words(tree)
                    .filter(|_| page.tells)
                    .map(Cow::Owned)
            });
        let social_image = data::social_image(site, page, tree);
        let article = page.item.as_ref().filter(|item| item.article);

        let kind = if article.is_some() {
            "article"
        } else {
            "website"
        };
        write_meta(out, indent, "property", "og:type", kind);
        if let Some(canonical) = canonical.as_deref() {
            write_meta(out, indent, "property", "og:url", canonical);
        }
        write_meta(out, indent, "property", "og:title", social_title);
        let card = if social_image.is_some() {
            "summary_large_image"
        } else {
            "summary"
        };
        write_meta(out, indent, "name", "twitter:card", card);
        write_meta(out, indent, "name", "twitter:title", social_title);
        if let Some(description) = social_description.as_deref() {
            write_meta(out, indent, "property", "og:description", description);
            write_meta(out, indent, "name", "twitter:description", description);
        }
        if let Some((image, asset)) = social_image {
            write_meta(out, indent, "property", "og:image", &image);
            if let Some(asset) = asset {
                for (key, size) in [
                    ("og:image:width", asset.width),
                    ("og:image:height", asset.height),
                ] {
                    if let Some(size) = size {
                        write_meta(out, indent, "property", key, &size.to_string());
                    }
                }
                if !asset.alt.is_empty() {
                    write_meta(out, indent, "property", "og:image:alt", &asset.alt);
                    write_meta(out, indent, "name", "twitter:image:alt", &asset.alt);
                }
            }
            write_meta(out, indent, "name", "twitter:image", &image);
        }
        if (article.is_some() || page.tells) && !site.name.is_empty() {
            write_meta(out, indent, "property", "og:site_name", &site.name);
        }
        if let Some(article) = article {
            for (key, at) in [
                ("article:published_time", &article.published_at),
                ("article:modified_time", &article.updated_at),
            ] {
                if !at.is_empty() {
                    write_meta(out, indent, "property", key, at);
                }
            }
            write_meta(out, indent, "property", "article:section", &article.section);
        }
    }
    if let Some(href) = site.favicon.as_deref() {
        out.push_str(indent);
        out.push_str("<link rel=\"icon\" href=\"");
        escape_attr_into(href, out);
        out.push_str("\">");
    }
    let dark = Mode::of(&site.shell);
    let filled = |_: &&theme::SiteTheme| site.shell.fill || dark.is_some();
    if let Some(theme) = site.shell.theme.as_ref().filter(filled) {
        let paper = theme::paper(theme);
        if dark.is_some() {
            let night = theme::dark_paper(theme, &site.shell.design);
            for (mode, paper) in [("light", paper), ("dark", night)] {
                let _ = write!(out, "{indent}<meta name=\"theme-color\" content=\"{paper}\" media=\"(prefers-color-scheme:{mode})\">");
            }
        } else {
            write_meta(out, indent, "name", "theme-color", &paper);
        }
    }
    write_webfont(out, site, indent, uses_webfont(site, tree));
    if !site.base_url.is_empty() {
        for feed in &site.feeds {
            for (kind, file) in crate::feeds::FILES {
                let _ = write!(
                    out,
                    "{indent}<link rel=\"alternate\" type=\"{kind}\" title=\""
                );
                escape_attr_into(&feed.title, out);
                out.push_str("\" href=\"");
                let path = format!("/{}/{file}", feed.route);
                escape_attr_into(&site_href(&site.base_url, &path), out);
                out.push_str("\">");
            }
        }
    }
    ext::write_head_extras(out, site, page, ext, opts);
    if let Some(json) = data::json_ld(site, page, tree) {
        let _ = write!(
            out,
            "{indent}<script type=\"application/ld+json\">{json}</script>"
        );
    }
    let has = |kind| shell::has(tree, kind);
    let mut ext_css = ext::stylesheet(ext);
    ext_css.push_str(&blocks::stylesheet(tree, site.shell.buttons, ext));
    let used = Styles::of(tree);
    let parts_css: String = match used.parts {
        true => richtext::parts_stylesheet().collect(),
        false => String::new(),
    };
    let mut shell_css = shell::stylesheet(
        site,
        &page.alternates,
        site.shell.header.is_some() && has(RenderNodeKind::SiteHeader),
        site.shell.footer.is_some() && has(RenderNodeKind::SiteFooter),
        Some(&[css, &ext_css, &parts_css]),
    );
    if shell::leads_up(tree) {
        shell_css.push_str(shell::SKIP_CSS);
    }
    let mut code = false;
    each_shown(tree, &mut |shown| {
        code |= matches!(shown, Shown::Embed(url) if site.embed(url).is_some());
    });
    let embed_css = if used.embeds || code { EMBED_CSS } else { "" };
    let rich_css = if used.rich {
        richtext::stylesheet()
    } else {
        ""
    };
    let paged = page.paging.as_ref().is_some_and(|links| links.pages > 1);
    if (!css.is_empty() && (opts.include_reset || !intern.is_empty()))
        || paged
        || !shell_css.is_empty()
        || !ext_css.is_empty()
        || !embed_css.is_empty()
        || !rich_css.is_empty()
    {
        out.push_str(indent);
        out.push_str("<style>");
        out.push_str(css);
        out.push_str(&shell_css);
        out.push_str(&ext_css);
        out.push_str(embed_css);
        out.push_str(if code { crate::outside::CSS } else { "" });
        out.push_str(rich_css);
        if used.rich && dark.is_some() {
            out.extend(richtext::dark_stylesheet());
        }
        if used.files {
            out.extend(richtext::files_stylesheet());
        }
        out.push_str(&parts_css);
        if paged {
            out.extend(pager::stylesheet());
        }
        out.push_str("</style>");
    }
    if let Some(raw) = site.head_html.as_deref().filter(|s| !s.is_empty()) {
        let head = crate::check_head_html_with(raw, site.code.page_hosts());
        if let Some(extra) = head.map(|head| head.html).filter(|s| !s.is_empty()) {
            out.push_str(indent);
            out.push_str(&extra);
        }
    }
    for tag in &site.head.analytics {
        if let Some(html) = tag.html() {
            out.push_str(indent);
            out.push_str(&html);
        }
    }
    if let Some(src) = modes_script(&site.shell) {
        // Before anything is drawn, so that the page never shows both.
        let _ = write!(out, "{indent}<script src=\"{src}\"></script>");
    }
    if let Some(tag) = &site.head.metrics {
        out.push_str(indent);
        out.push_str(&tag.html());
    }
}

/// Whether any words on the page are set in the web font. Unknown counts as
/// yes: a font service's address does not always tell the family.
fn uses_webfont(site: &RenderSite, tree: &RenderNode) -> bool {
    fn first(list: &str) -> String {
        let name = list.split(',').next().unwrap_or_default().trim();
        name.trim_matches(['"', '\'']).to_ascii_lowercase()
    }
    let design = &site.shell.design;
    let set_in = |css: &str, family: &str| {
        let id = css.strip_prefix("var(--site-font-");
        let named = id.and_then(|id| {
            let names = design.all_names(gesso_core::design::Group::Font);
            let id = id.strip_suffix(')')?;
            names.into_iter().find(|n| n.id == id)?.value.as_deref()
        });
        let css = named.unwrap_or(css);
        css.split(',').any(|name| first(name) == family)
    };
    let own = |style: &crate::Style, family: &str| {
        style.props.iter().find_map(|(prop, value)| {
            let prop = gesso_core::css::normalize_prop(prop)?;
            (prop == "font-family").then(|| set_in(value, family))
        })
    };
    let worn = |node: &RenderNode, family: &str| {
        let looks: Vec<_> = worn(node, design).collect();
        let mut looks = looks.into_iter().rev();
        looks.find_map(|(_, look)| own(&crate::Style::of(&look.style), family))
    };
    let sometimes = |style: &crate::Style, family: &str| {
        let mut when = style.when.iter();
        when.any(|(key, css)| key.ends_with(":font-family") && set_in(css, family))
    };
    let font = |node: &RenderNode, family: &str, inherited: bool| {
        let own = own(&node.style, family).or_else(|| worn(node, family));
        own.unwrap_or(inherited) || sometimes(&node.style, family)
    };
    fn walk(
        node: &RenderNode,
        inherited: bool,
        family: &str,
        font: &dyn Fn(&RenderNode, &str, bool) -> bool,
    ) -> bool {
        let here = font(node, family, inherited);
        let words = matches!(
            node.kind,
            RenderNodeKind::Heading
                | RenderNodeKind::Text
                | RenderNodeKind::Button
                | RenderNodeKind::Link
                | RenderNodeKind::SiteHeader
                | RenderNodeKind::SiteFooter
                | RenderNodeKind::Slot
                | RenderNodeKind::Accordion
                | RenderNodeKind::Form
                | RenderNodeKind::Logo
                | RenderNodeKind::Menu
                | RenderNodeKind::Table
                | RenderNodeKind::Audio
                | RenderNodeKind::Breadcrumbs
                | RenderNodeKind::Contents
                | RenderNodeKind::Search
                | RenderNodeKind::Addon
        );
        (here && words) || node.children.iter().any(|c| walk(c, here, family, font))
    }
    let family = site.webfont_family.as_deref().map(first);
    family.is_none_or(|family| walk(tree, false, &family, &font))
}

/// The site's webfont: files it hosts itself, or a font service's stylesheet.
/// A browser fetches a preloaded file even if nothing on the page needs it, so
/// that is only asked for when the font is `used`.
fn write_webfont(out: &mut String, site: &RenderSite, indent: &str, used: bool) {
    if let Some(font) = &site.head.font {
        if let Some(src) = font.preload.as_deref().filter(|_| used) {
            out.push_str(indent);
            out.push_str("<link rel=\"preload\" as=\"font\" type=\"font/woff2\" href=\"");
            escape_attr_into(src, out);
            out.push_str("\" crossorigin>");
        }
        match &font.css {
            FontCss::Inline(css) => {
                out.push_str(indent);
                out.push_str("<style>");
                // Generated by `webfont`; no legal value contains `<`.
                out.extend(css.chars().filter(|c| *c != '<'));
                out.push_str("</style>");
            }
            FontCss::File(href) => {
                out.push_str(indent);
                out.push_str("<link rel=\"stylesheet\" href=\"");
                escape_attr_into(href, out);
                out.push_str("\">");
            }
        }
        return;
    }
    let Some(href) = site.webfont_href.as_deref() else {
        return;
    };
    let Some(host) = crate::webfont_host(href) else {
        return;
    };
    if let Some(files) = host.files.filter(|_| used) {
        out.push_str(indent);
        out.push_str("<link rel=\"preconnect\" href=\"https://");
        out.push_str(files);
        out.push_str("\" crossorigin>");
    }
    out.push_str(indent);
    out.push_str("<link rel=\"stylesheet\" href=\"");
    escape_attr_into(href, out);
    out.push_str("\">");
}

/// Shared with the editor canvas, like `base.css`.
const EMBED_CSS: &str = include_str!("embed.css");

fn write_meta(out: &mut String, indent: &str, attribute: &str, key: &str, value: &str) {
    let _ = write!(out, "{indent}<meta {attribute}=\"{key}\" content=\"");
    escape_attr_into(value, out);
    out.push_str("\">");
}

#[allow(clippy::too_many_arguments)]
fn write_node(
    out: &mut String,
    site: &RenderSite,
    page: &RenderPage,
    node: &RenderNode,
    intern: &CssIntern,
    opts: &RenderOptions,
    depth: usize,
    level: usize,
    first_image: &mut bool,
    ext: &ExtensionRuntime,
    headings: &[Heading],
    words: u32,
    below: Option<&RenderNode>,
    room: Option<Room>,
) -> Result<(), RenderError> {
    if level >= MAX_TREE_DEPTH {
        return Err(RenderError::MaxDepth);
    }
    // A page without an address is nowhere in the menu.
    let slug = shell::has_address(page).then_some(page.slug.as_str());
    match node.kind {
        RenderNodeKind::Image => {
            indent(out, opts, depth);
            let worn = worn_classes(node, &site.shell.design);
            write_image(
                out,
                node,
                intern,
                &worn,
                first_image,
                (room, &site.shell.design),
            );
            return Ok(());
        }
        RenderNodeKind::Embed => {
            indent(out, opts, depth);
            let worn = worn_classes(node, &site.shell.design);
            write_embed(out, site, intern, node, &worn);
            return Ok(());
        }
        RenderNodeKind::SiteHeader => {
            indent(out, opts, depth);
            shell::write_header(out, site, (slug, &page.alternates), ext);
            return Ok(());
        }
        RenderNodeKind::SiteFooter => {
            indent(out, opts, depth);
            shell::write_footer(out, site, slug, ext);
            return Ok(());
        }
        RenderNodeKind::Icon
        | RenderNodeKind::Video
        | RenderNodeKind::Divider
        | RenderNodeKind::Form
        | RenderNodeKind::Logo
        | RenderNodeKind::Menu
        | RenderNodeKind::Code
        | RenderNodeKind::Audio
        | RenderNodeKind::Breadcrumbs
        | RenderNodeKind::Contents
        | RenderNodeKind::Search
        | RenderNodeKind::Modes
        | RenderNodeKind::Languages
        | RenderNodeKind::Addon => {
            indent(out, opts, depth);
            let worn = worn_classes(node, &site.shell.design);
            let own = intern.class_attr(&node.style);
            let classes = [&*worn, &own].join(" ");
            let around = Around {
                slug,
                title: &page.title,
                crumbs: &page.crumbs,
                alternates: &page.alternates,
                headings,
                tree: &page.tree,
            };
            blocks::write(out, site, &around, node, classes.trim(), ext, first_image);
            return Ok(());
        }
        RenderNodeKind::Slot => {
            out.push_str(shell::SLOT);
            return Ok(());
        }
        RenderNodeKind::Content => {
            indent(out, opts, depth);
            out.push_str(shell::MAIN);
            nl(out, opts);
            ext::write_start(out, slug, ext, opts);
            let rooms = rooms_of(node, room, &site.shell.design);
            for (at, child) in node.children.iter().enumerate() {
                write_node(
                    out,
                    site,
                    page,
                    child,
                    intern,
                    opts,
                    depth,
                    level,
                    first_image,
                    ext,
                    headings,
                    words,
                    below,
                    rooms.get(at).copied(),
                )?;
            }
            let timed = slug.is_none() || below.is_some();
            ext::write_end(out, &site.lang, ext, opts, words, timed);
            nl(out, opts);
            indent(out, opts, depth);
            out.push_str(shell::MAIN_END);
            return Ok(());
        }
        _ => {}
    }

    let href = node
        .href
        .as_deref()
        .and_then(|h| sanitize_url(h, UrlKind::Link));
    let is_link = matches!(node.kind, RenderNodeKind::Link | RenderNodeKind::Button);
    let (href, inner_href) = match is_link {
        true => (href, None),
        // The title of an item in a list leads to its page. Text that brings
        // links of its own cannot be inside one.
        false => (
            None,
            href.filter(|_| node.kind == RenderNodeKind::Heading && !node.rich),
        ),
    };
    let tag = semantic_tag(node, href.is_some());
    indent(out, opts, depth);
    out.push('<');
    out.push_str(tag);
    let styled = rich_html(node).is_some_and(richtext::has_blocks);
    let design = &site.shell.design;
    let look = look(node, design).map(|(family, look)| look_class(family, &look.id));
    let look = look.as_deref().unwrap_or("");
    let classes = block_styles(node, design).map(|(_, look)| look_class(Looks::Block, &look.id));
    let classes = classes.collect::<Vec<_>>().join(" ");
    let both = [look, &classes].map(str::to_owned).join(" ");
    let both = both.trim();
    let folds = node.kind == RenderNodeKind::Accordion;
    match blocks::class_of_box(node) {
        // The style of its words belongs to the line that opens it.
        Some(shape) => write_class(out, intern, node, &classes, shape),
        None if styled => write_class(out, intern, node, both, richtext::CLASS),
        None if tag == "button" && site.shell.buttons => {
            write_class(out, intern, node, both, blocks::BUTTON)
        }
        None => write_class(out, intern, node, both, ""),
    }
    if let Some(id) = html_id(node, headings) {
        out.push_str(" id=\"");
        escape_attr_into(id, out);
        out.push('"');
    }
    if let Some(href) = href.as_deref() {
        write_href(out, site, ext, href);
        if slug.is_some_and(|slug| shell::is_page(href, slug)) && shows_current(node, design) {
            out.push_str(" aria-current=\"page\"");
        }
    }
    if tag == "button" {
        out.push_str(" type=\"button\"");
    }
    if folds && node.special == Some(Special::On) {
        out.push_str(" open");
    }
    blocks::write_attrs(out, node);
    out.push('>');

    let words_room = room
        .filter(|_| node.rich)
        .and_then(|room| room.within(node, design));
    let inner_depth = depth.saturating_add(usize::from(opts.pretty));
    let has_block_children = !node.children.is_empty();
    if has_block_children && opts.pretty {
        out.push('\n');
    }
    match inner_href.as_deref() {
        _ if folds => {
            out.push_str("<summary");
            if !look.is_empty() {
                let _ = write!(out, " class=\"{look}\"");
            }
            out.push('>');
            write_inner_text(out, node, first_image, headings, words_room);
            out.push_str("</summary>");
        }
        _ if node.kind == RenderNodeKind::Table => {
            out.push_str("<table>");
            if node.text.as_deref().is_some_and(|t| !t.is_empty()) {
                out.push_str("<caption>");
                write_inner_text(out, node, first_image, headings, words_room);
                out.push_str("</caption>");
            }
            out.push_str("<tbody>");
        }
        Some(href) if node.text.as_deref().is_some_and(|t| !t.is_empty()) => {
            out.push_str("<a style=\"color:inherit;text-decoration:inherit\"");
            write_href(out, site, ext, href);
            out.push('>');
            write_inner_text(out, node, first_image, headings, words_room);
            out.push_str("</a>");
        }
        _ => write_inner_text(out, node, first_image, headings, words_room),
    }
    let mut tabs = blocks::Tabs::of(node, out.len());
    let rooms = rooms_of(node, room, design);
    for (at, child) in node.children.iter().enumerate() {
        let start = out.len();
        write_node(
            out,
            site,
            page,
            child,
            intern,
            opts,
            inner_depth,
            level + 1,
            first_image,
            ext,
            headings,
            words,
            below,
            rooms.get(at).copied(),
        )?;
        if let Some(tabs) = &mut tabs {
            tabs.join(out, start, child);
        }
        if opts.pretty {
            out.push('\n');
        }
    }
    if node.kind == RenderNodeKind::Table {
        out.push_str("</tbody></table>");
    }
    if let Some(links) = page
        .paging
        .as_ref()
        .filter(|links| node.kind == RenderNodeKind::CollectionList && links.node == node.id)
    {
        pager::write(out, &site.lang, &page.slug, links);
    }
    if has_block_children {
        indent(out, opts, depth);
    }
    out.push_str("</");
    out.push_str(tag);
    out.push('>');
    if below.is_some_and(|place| std::ptr::eq(place, node)) {
        ext::write_under_heading(out, &site.lang, ext, opts, words, headings);
    }
    Ok(())
}

/// Whether a link looks different on the page it leads to. Only then does it
/// say so, as the menu always does.
fn shows_current(node: &RenderNode, design: &Design) -> bool {
    let of = |key: &String| {
        let state = gesso_core::css::Key::split(key).when();
        state.is_some_and(|state| state.id == "current")
    };
    node.style.when.keys().any(of) || worn(node, design).any(|(_, look)| look.style.keys().any(of))
}

pub(crate) fn write_href(out: &mut String, site: &RenderSite, ext: &ExtensionRuntime, href: &str) {
    out.push_str(" href=\"");
    escape_attr_into(href, out);
    out.push('"');
    if let Some((rel, new_tab)) = ext::external_rel(ext, site, href) {
        out.push_str(" rel=\"");
        out.push_str(rel);
        out.push('"');
        if new_tab {
            out.push_str(" target=\"_blank\"");
        }
    }
}

/// The room for each child, as long as there are pictures to come.
fn rooms_of(node: &RenderNode, room: Option<Room>, design: &Design) -> Vec<Room> {
    let room = room.and_then(|room| room.within(node, design));
    room.map_or_else(Vec::new, |room| room.children(node, design))
}

fn write_image(
    out: &mut String,
    node: &RenderNode,
    intern: &CssIntern,
    worn: &str,
    first_image: &mut bool,
    (room, design): (Option<Room>, &Design),
) {
    let Some(img) = &node.image else {
        return;
    };
    let Some(src) = sanitize_url(&img.src, UrlKind::Resource) else {
        return;
    };
    let sizes = match room {
        Some(room) => room.picture(node, img, design),
        None => sizes_attr(node, img),
    };
    let mut alt = String::with_capacity(img.alt.len());
    escape_attr_into(&img.alt, &mut alt);
    let class = [worn, &intern.class_attr(&node.style)].join(" ");
    let view = ImageView {
        class: class.trim(),
        sizes: &sizes,
        width: img.width,
        height: img.height,
        alt: &alt,
    };
    write_picture(out, img, &src, &view, first_image);
}

/// How one `<img>` shows its image.
pub(crate) struct ImageView<'a> {
    pub class: &'a str,
    pub sizes: &'a str,
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// Already escaped.
    pub alt: &'a str,
}

/// `src` is a sanitized address. The first image of a page loads at once, the
/// others when they come near the screen.
pub(crate) fn write_picture(
    out: &mut String,
    img: &ImageAsset,
    src: &str,
    view: &ImageView<'_>,
    first_image: &mut bool,
) {
    let webp = srcset_attr(img, true);
    let raster = srcset_attr(img, false);
    if webp.is_some() {
        out.push_str("<picture>");
        if let Some(srcset) = webp.as_deref() {
            out.push_str("<source type=\"image/webp\" srcset=\"");
            escape_attr_into(srcset, out);
            out.push_str("\" sizes=\"");
            escape_attr_into(view.sizes, out);
            out.push_str("\">");
        }
    }
    out.push_str("<img");
    if !view.class.is_empty() {
        out.push_str(" class=\"");
        out.push_str(view.class);
        out.push('"');
    }
    out.push_str(" src=\"");
    escape_attr_into(src, out);
    out.push('"');
    if let Some(srcset) = raster.as_deref() {
        out.push_str(" srcset=\"");
        escape_attr_into(srcset, out);
        out.push('"');
        out.push_str(" sizes=\"");
        escape_attr_into(view.sizes, out);
        out.push('"');
    }
    if let Some(w) = view.width.filter(|w| *w > 0) {
        let _ = write!(out, " width=\"{w}\"");
    }
    if let Some(h) = view.height.filter(|h| *h > 0) {
        let _ = write!(out, " height=\"{h}\"");
    }
    out.push_str(" alt=\"");
    out.push_str(view.alt);
    out.push('"');
    if *first_image {
        out.push_str(" loading=\"eager\" fetchpriority=\"high\" decoding=\"async\"");
        *first_image = false;
    } else {
        out.push_str(" loading=\"lazy\" decoding=\"async\"");
    }
    out.push('>');
    if webp.is_some() {
        out.push_str("</picture>");
    }
}

fn write_embed(
    out: &mut String,
    site: &RenderSite,
    intern: &CssIntern,
    node: &RenderNode,
    worn: &str,
) {
    let Some(raw) = node.href.as_deref() else {
        return;
    };
    let code = site.embed(raw);
    let known = crate::parse_embed(raw);
    if code.is_none() && known.is_none() {
        return;
    }
    let write = |out: &mut String, classes: &str| match (code, &known) {
        (Some(embed), _) => write_code(out, embed, classes, node.text.as_deref()),
        (None, Some(embed)) => write_frame(out, embed, classes, node.text.as_deref()),
        (None, None) => {}
    };
    let classes = [worn, &intern.class_attr(&node.style)].join(" ");
    let classes = classes.trim();
    if node.special != Some(Special::On) {
        write(out, classes);
        return;
    }
    // A frame in text that is folded away loads nothing from the other site.
    out.push_str("<div class=\"");
    if !classes.is_empty() {
        out.push_str(classes);
        out.push(' ');
    }
    out.push_str("gesso-embed gesso-ask");
    if let Some(embed) = code {
        let _ = write!(out, " gesso-code\" style=\"--gesso-code:{}px", embed.height);
    }
    out.push_str("\"><details><summary><span>");
    let name = known.as_ref().map_or("", |embed| embed.provider.name());
    let name = code.map_or(name, |embed| &embed.name);
    let says = crate::words(&site.lang).show_from.replace("{name}", name);
    escape_text_into(&says, out);
    out.push_str("</span></summary>");
    write(out, "");
    out.push_str("</details></div>");
}

/// The frame of code from another service, which has no part in this page.
fn write_code(out: &mut String, embed: &crate::CodeEmbed, classes: &str, title: Option<&str>) {
    let Some((src, may)) = embed.frame() else {
        return;
    };
    out.push_str("<div class=\"");
    if !classes.is_empty() {
        out.push_str(classes);
        out.push(' ');
    }
    let _ = write!(
        out,
        "gesso-embed gesso-code\" style=\"--gesso-code:{}px\"><iframe src=\"",
        embed.height
    );
    escape_attr_into(&src, out);
    out.push_str("\" title=\"");
    let title = title.filter(|s| !s.is_empty()).unwrap_or(&embed.name);
    escape_attr_into(title, out);
    let _ = write!(
        out,
        "\" loading=\"lazy\" referrerpolicy=\"strict-origin-when-cross-origin\" sandbox=\"{may}\"></iframe></div>"
    );
}

/// The frame of an embed. Without a title it is named after its provider.
pub(crate) fn write_frame(
    out: &mut String,
    embed: &crate::SafeEmbed,
    classes: &str,
    title: Option<&str>,
) {
    out.push_str("<div class=\"");
    if !classes.is_empty() {
        out.push_str(classes);
        out.push(' ');
    }
    out.push_str("gesso-embed\" data-provider=\"");
    escape_attr_into(embed.provider.as_str(), out);
    out.push_str("\"><iframe src=\"");
    escape_attr_into(&embed.src, out);
    out.push_str("\" title=\"");
    let title = title
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| crate::embed::default_title(embed.provider));
    escape_attr_into(title, out);
    out.push_str("\" loading=\"lazy\" referrerpolicy=\"");
    out.push_str(embed.provider.referrer_policy());
    out.push_str("\" allowfullscreen></iframe></div>");
}

fn srcset_attr(img: &ImageAsset, webp: bool) -> Option<String> {
    let mut parts: Vec<(u32, String)> = Vec::new();
    for v in &img.variants {
        if v.width == 0 || v.is_webp() != webp {
            continue;
        }
        let Some(src) = sanitize_url(&v.src, UrlKind::Resource) else {
            continue;
        };
        parts.push((v.width, src));
    }
    if parts.is_empty() {
        return None;
    }
    if !webp {
        if let Some(w) = img.width.filter(|w| *w > 0) {
            if let Some(src) = sanitize_url(&img.src, UrlKind::Resource) {
                if !parts.iter().any(|(pw, _)| *pw == w) {
                    parts.push((w, src));
                }
            }
        }
    }
    parts.sort_by_key(|(w, _)| *w);
    parts.dedup_by_key(|(w, _)| *w);
    let mut out = String::new();
    for (i, (w, src)) in parts.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(src);
        out.push(' ');
        let _ = write!(out, "{w}w");
    }
    Some(out)
}

fn sizes_attr(node: &RenderNode, img: &ImageAsset) -> String {
    if let Some(w) = node.style.props.get("width") {
        if w.ends_with("px") {
            return format!("(max-width:{w}) 100vw,{w}");
        }
    }
    if let Some(w) = img.width.filter(|w| *w > 0) {
        return format!("(max-width:{w}px) 100vw,{w}px");
    }
    "100vw".into()
}

fn html_id<'a>(node: &'a RenderNode, headings: &'a [Heading]) -> Option<&'a str> {
    if let Some(id) = node.anchor.as_deref().filter(|s| looks_like_html_id(s)) {
        return Some(id);
    }
    if node.kind == RenderNodeKind::Heading {
        return ext::heading_id(headings, &node.id);
    }
    None
}

pub(crate) fn looks_like_html_id(s: &str) -> bool {
    let b = s.as_bytes();
    (1..=64).contains(&b.len())
        && b[0].is_ascii_alphabetic()
        && b.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'-')
}

fn write_class(out: &mut String, intern: &CssIntern, node: &RenderNode, look: &str, extra: &str) {
    let own = intern.class_attr(&node.style);
    let classes: Vec<&str> = [look, &own, extra]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect();
    let classes = classes.join(" ");
    if classes.is_empty() {
        return;
    }
    out.push_str(" class=\"");
    out.push_str(&classes);
    out.push('"');
}

fn write_inner_text(
    out: &mut String,
    node: &RenderNode,
    first_image: &mut bool,
    headings: &[Heading],
    room: Option<Room>,
) {
    let Some(text) = node.text.as_deref() else {
        return;
    };
    let datetime = node.datetime.as_deref().filter(|_| !text.is_empty());
    if let Some(at) = datetime {
        out.push_str("<time datetime=\"");
        escape_attr_into(at, out);
        out.push_str("\">");
    }
    if node.rich {
        let mut ids = ext::ids_in(headings, &node.id);
        write_rich_text(out, text, &node.text_images, first_image, &mut ids, room);
    } else {
        escape_text_into(text, out);
    }
    if datetime.is_some() {
        out.push_str("</time>");
    }
}

impl FieldValue {
    /// The characters a bound node shows, before escaping or sanitizing.
    #[must_use]
    pub fn display(&self) -> String {
        match self {
            Self::Text(s) | Self::LongText(s) | Self::Email(s) | Self::Date(s) | Self::Ref(s) => {
                s.clone()
            }
            Self::RichText(s) => s.html.get().into_owned(),
            // To the minute, without the letters between date and time.
            Self::Time(s) => s.get(..16).unwrap_or(s).replace('T', " "),
            Self::File(file) => file.name.clone(),
            Self::Choices(picked) => {
                let labels: Vec<&str> = picked.iter().map(|p| p.label.as_str()).collect();
                labels.join(", ")
            }
            Self::Refs(_) | Self::Rows(_) | Self::Images(_) => String::new(),
            Self::Number(n) if n.fract().abs() < f64::EPSILON && n.abs() < 1e15 => {
                format!("{n:.0}")
            }
            Self::Number(n) => n.to_string(),
            Self::Boolean(b) => b.to_string(),
            Self::Image(img) => img.alt.clone(),
        }
    }
}

/// HTML and CSS the enabled extensions put around a page's own content. The
/// editor canvas shows it too, so the page there matches the published one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PageExtras {
    pub css: String,
    pub start: String,
    /// Placed after the first heading, or after the row it stands in. Empty when
    /// there is none.
    pub after_heading: String,
    pub end: String,
}

#[must_use]
pub fn page_extras(page: &RenderPage, lang: &str, ext: &ExtensionRuntime) -> PageExtras {
    let opts = RenderOptions::default();
    let mut out = PageExtras {
        css: ext::stylesheet(ext),
        ..PageExtras::default()
    };
    ext.blocks
        .iter()
        .for_each(|block| out.css.push_str(&block.css));
    let own = ext::own_content(&page.tree);
    let headings = ext::outline(&page.slug, own, ext);
    ext::write_start(&mut out.start, Some(&page.slug), ext, &opts);
    let words = ext::count_words(own);
    let timed = ext::heading_place(own).is_some();
    if timed {
        ext::write_under_heading(&mut out.after_heading, lang, ext, &opts, words, &headings);
    }
    ext::write_end(&mut out.end, lang, ext, &opts, words, timed);
    out
}

fn write_rich_text(
    out: &mut String,
    html: &str,
    images: &BTreeMap<String, ImageAsset>,
    first_image: &mut bool,
    ids: &mut dyn Iterator<Item = Option<&str>>,
    room: Option<Room>,
) {
    richtext::Publisher {
        images,
        first_image,
        ids,
        room,
        columns: 0,
    }
    .write(html, out);
}

/// The HTML `node` shows, if it is rich text.
fn rich_html(node: &RenderNode) -> Option<&str> {
    node.text.as_deref().filter(|_| node.rich)
}

/// Something a page shows.
pub(crate) enum Shown<'a> {
    Rich(&'a str),
    Image(&'a ImageAsset),
    Embed(&'a str),
}

/// Visit what a tree without bindings shows. This has to follow the same rules
/// as `write_node`.
pub(crate) fn each_shown<'a>(node: &'a RenderNode, visit: &mut dyn FnMut(Shown<'a>)) {
    match node.kind {
        // The logo as a picture, and what stands for a film until it plays.
        RenderNodeKind::Image | RenderNodeKind::Logo | RenderNodeKind::Video => {
            node.image.iter().for_each(|img| visit(Shown::Image(img)));
        }
        RenderNodeKind::Embed => {
            let href = node.href.as_deref();
            href.into_iter().for_each(|href| visit(Shown::Embed(href)));
        }
        RenderNodeKind::Addon => {
            if let Some(Special::Addon(given)) = &node.special {
                given
                    .images
                    .values()
                    .for_each(|img| visit(Shown::Image(img)));
            }
        }
        _ => {
            if let Some(html) = rich_html(node) {
                visit(Shown::Rich(html));
            }
            for child in &node.children {
                each_shown(child, visit);
            }
        }
    }
}

/// Which of the shared stylesheets a page needs.
#[derive(Default)]
struct Styles {
    rich: bool,
    embeds: bool,
    files: bool,
    /// A gallery, a callout, text that folds out or a button.
    parts: bool,
}

impl Styles {
    fn of(tree: &RenderNode) -> Self {
        let mut used = Self::default();
        each_shown(tree, &mut |shown| match shown {
            Shown::Rich(html) => {
                used.rich = used.rich || richtext::has_blocks(html);
                used.embeds = used.embeds || !richtext::rich_text_embeds(html).is_empty();
                used.files = used.files || richtext::has_files(html);
                used.parts = used.parts || richtext::has_parts(html);
            }
            Shown::Embed(url) => used.embeds = used.embeds || crate::parse_embed(url).is_some(),
            Shown::Image(_) => {}
        });
        used
    }
}

fn semantic_tag(node: &RenderNode, has_href: bool) -> &'static str {
    if let Some(Special::Place(place)) = &node.special {
        return place.tag();
    }
    match node.kind {
        RenderNodeKind::Section => "section",
        RenderNodeKind::Container
        | RenderNodeKind::Unknown
        | RenderNodeKind::CollectionList
        | RenderNodeKind::Content
        | RenderNodeKind::Slot
        | RenderNodeKind::Icon
        | RenderNodeKind::Video
        | RenderNodeKind::Divider
        | RenderNodeKind::Form
        | RenderNodeKind::Logo
        | RenderNodeKind::Menu
        | RenderNodeKind::Table
        | RenderNodeKind::Tabs
        | RenderNodeKind::Code
        | RenderNodeKind::Audio
        | RenderNodeKind::Breadcrumbs
        | RenderNodeKind::Contents
        | RenderNodeKind::Search
        | RenderNodeKind::Modes
        | RenderNodeKind::Languages
        | RenderNodeKind::Addon
        | RenderNodeKind::Embed => "div",
        RenderNodeKind::List => match node.special {
            Some(Special::Marks(Marks::Numbers)) => "ol",
            _ => "ul",
        },
        RenderNodeKind::Quote => "figure",
        RenderNodeKind::Accordion => "details",
        RenderNodeKind::SiteHeader => "header",
        RenderNodeKind::SiteFooter => "footer",
        RenderNodeKind::Heading => match node.level.unwrap_or(2).clamp(1, 6) {
            1 => "h1",
            2 => "h2",
            3 => "h3",
            4 => "h4",
            5 => "h5",
            _ => "h6",
        },
        RenderNodeKind::Text => {
            if node.children.is_empty() && !node.rich {
                "p"
            } else {
                "div"
            }
        }
        RenderNodeKind::Image => "img",
        RenderNodeKind::Link => "a",
        RenderNodeKind::Button => {
            if has_href {
                "a"
            } else {
                "button"
            }
        }
    }
}

fn nl(out: &mut String, opts: &RenderOptions) {
    if opts.pretty {
        out.push('\n');
    }
}

fn indent(out: &mut String, opts: &RenderOptions, depth: usize) {
    if opts.pretty {
        for _ in 0..depth {
            out.push_str("  ");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ImageAsset, ImageVariant, RenderNode, RenderNodeKind, RenderPage};

    #[test]
    fn no_script_tags_even_with_payload() {
        let page = RenderPage::new(
            "p",
            "",
            "Home",
            RenderNode::new("h", RenderNodeKind::Heading)
                .with_level(1)
                .with_text("<script>alert(1)</script>"),
        );
        let site = RenderSite::single(page);
        let html = render_page(&site, &site.pages[0], &RenderOptions::default())
            .unwrap()
            .html;
        assert!(!html.contains("<script"));
        assert!(html.contains("&lt;script&gt;"));
    }

    /// The editor canvas has its own copy of these rules, checked against the
    /// same file by `editor/src/canvas/published.test.ts`.
    #[test]
    fn publishes_the_addresses_and_markup_the_canvas_shows() {
        let cases: serde_json::Value =
            serde_json::from_str(include_str!("../tests/canvas_cases.json")).unwrap();
        let rows = |key: &str| -> Vec<(String, serde_json::Value)> {
            let list = cases[key].as_array().unwrap();
            list.iter()
                .map(|row| (row[0].as_str().unwrap().to_owned(), row[1].clone()))
                .collect()
        };
        for (key, kind) in [("links", UrlKind::Link), ("images", UrlKind::Resource)] {
            for (raw, kept) in rows(key) {
                let want = kept.as_bool().unwrap().then(|| raw.trim().to_owned());
                assert_eq!(sanitize_url(&raw, kind), want, "{key}: {raw:?}");
            }
        }
        for (raw, provider) in rows("embeds") {
            let got = crate::parse_embed(&raw).map(|e| e.provider.as_str());
            assert_eq!(got, provider.as_str(), "{raw:?}");
        }
        for row in cases["functions"].as_array().unwrap() {
            let [prop, css] = [0, 1].map(|i| row[i].as_str().unwrap());
            let kept = gesso_core::css::sanitize_css(prop, css).is_some();
            assert_eq!(kept, row[2], "{prop}: {css}");
        }
        for (raw, html) in rows("rich") {
            assert_eq!(
                crate::sanitize_rich_text(&raw),
                html.as_str().unwrap(),
                "{raw:?}"
            );
        }
    }

    /// Pages that are online already keep their styles to the letter.
    #[test]
    fn only_a_page_with_a_gallery_a_callout_a_fold_or_a_button_has_their_styles() {
        let drawn = |html: &str| {
            let mut text = RenderNode::new("t", RenderNodeKind::Text).with_text(html);
            text.rich = true;
            let site = RenderSite::single(RenderPage::new("p", "", "Home", text));
            render_page(&site, &site.pages[0], &RenderOptions::default())
                .unwrap()
                .html
        };
        let styled = "details>:last-child";
        for without in ["<p>data-tone</p>", "<ul><li>a</li></ul>"] {
            assert!(!drawn(without).contains(styled), "{without}");
        }
        for with in [
            "<aside data-tone=\"tip\"><p>a</p></aside>",
            "<details><summary>a</summary><p>b</p></details>",
        ] {
            assert!(drawn(with).contains(styled), "{with}");
        }
        let html = drawn("<p data-button=\"filled\"><a href=\"/x\">a</a></p>");
        assert!(html.contains(styled) && !html.contains("<script"), "{html}");
        // In the colours of the site, which the page then has to name.
        assert!(html.contains("--site-accent:#"), "{html}");
    }

    #[test]
    fn rich_text_has_the_form_the_canvas_shows() {
        let cases: serde_json::Value =
            serde_json::from_str(include_str!("../tests/canvas_cases.json")).unwrap();
        for row in cases["published"].as_array().unwrap() {
            let [name, html, want] = [0, 1, 2].map(|i| row[i].as_str().unwrap());
            let mut out = String::new();
            let mut ids = std::iter::empty();
            write_rich_text(&mut out, html, &BTreeMap::new(), &mut false, &mut ids, None);
            // The canvas loads pictures at once and has a card for a frame.
            let mut out = out.replace(" loading=\"lazy\" decoding=\"async\"", "");
            if let Some((before, rest)) = out.split_once("<iframe") {
                out = format!("{before}{}", rest.split_once("</iframe>").unwrap().1);
            }
            assert_eq!(out, want, "{name}");
        }
    }

    #[test]
    fn first_image_is_eager_rest_lazy() {
        let img = |id: &str, src: &str| {
            RenderNode::new(id, RenderNodeKind::Image)
                .with_image(ImageAsset::new(src, "pic").with_size(800, 400))
        };
        let page = RenderPage::new(
            "p",
            "",
            "Home",
            RenderNode::new("s", RenderNodeKind::Section)
                .with_child(img("i1", "/a.jpg"))
                .with_child(img("i2", "/b.jpg")),
        );
        let site = RenderSite::single(page);
        let html = render_page(&site, &site.pages[0], &RenderOptions::default())
            .unwrap()
            .html;
        assert!(html.contains("loading=\"eager\" fetchpriority=\"high\""));
        assert!(html.contains("loading=\"lazy\""));
        assert!(html.contains("width=\"800\" height=\"400\""));
    }

    #[test]
    fn rejects_trees_deeper_than_max() {
        let mut node = RenderNode::new("leaf", RenderNodeKind::Text).with_text("x");
        for i in 0..MAX_TREE_DEPTH {
            node = RenderNode::new(format!("n{i}"), RenderNodeKind::Container).with_child(node);
        }
        let page = RenderPage::new("p", "", "Home", node);
        let site = RenderSite::single(page);
        let err = render_page(&site, &site.pages[0], &RenderOptions::default()).unwrap_err();
        assert!(matches!(err, RenderError::MaxDepth));
    }

    #[test]
    fn nested_collection_lists_do_not_multiply() {
        let inner = RenderNode::new("inner", RenderNodeKind::CollectionList)
            .with_collection("posts")
            .with_child(RenderNode::new("t", RenderNodeKind::Text).with_bind("title"));
        let outer = RenderNode::new("outer", RenderNodeKind::CollectionList)
            .with_collection("posts")
            .with_child(inner);
        let page = RenderPage::new("p", "", "Home", outer);
        let mut data = std::collections::BTreeMap::new();
        data.insert("title".into(), FieldValue::Text("Hello".into()));
        let mut site = RenderSite::single(page);
        site.collections.push(crate::model::Collection {
            slug: "posts".into(),
            items: vec![
                crate::model::CollectionItem {
                    slug: "a".into(),
                    data: data.clone(),
                    ..crate::model::CollectionItem::default()
                },
                crate::model::CollectionItem {
                    slug: "b".into(),
                    data,
                    ..crate::model::CollectionItem::default()
                },
            ],
            ..crate::model::Collection::default()
        });
        let html = render_page(&site, &site.pages[0], &RenderOptions::default())
            .unwrap()
            .html;
        assert!(
            !html.contains("Hello"),
            "nested lists must not expand items: {html}"
        );
    }

    #[test]
    fn css_declaration_injection_is_dropped() {
        let page = RenderPage::new(
            "p",
            "",
            "Home",
            RenderNode::new("s", RenderNodeKind::Section)
                .with_style_prop(
                    "color",
                    "red;position:fixed;top:0;left:0;width:100vw;height:100vh;z-index:99999",
                )
                .with_style_prop(
                    "background-image",
                    r#"image-set("https://evil.test/t.png" 1x)"#,
                )
                .with_text("ok"),
        );
        let site = RenderSite::single(page);
        let rendered = render_page(&site, &site.pages[0], &RenderOptions::default()).unwrap();
        assert!(!rendered.css.contains("position:fixed"));
        assert!(!rendered.css.contains("image-set"));
        assert!(!rendered.html.contains("position:fixed"));
        assert!(!rendered.html.contains("evil.test"));
    }

    #[test]
    fn rejects_base_url_with_newline() {
        let page = RenderPage::new(
            "p",
            "",
            "Home",
            RenderNode::new("n", RenderNodeKind::Section),
        );
        let mut site = RenderSite::single(page);
        site.base_url = "https://x.test\nDisallow: /".into();
        let err = render_page(&site, &site.pages[0], &RenderOptions::default()).unwrap_err();
        assert!(matches!(err, RenderError::InvalidBaseUrl(_)));
    }

    #[test]
    fn explicit_anchor_survives_as_html_id() {
        let page = RenderPage::new(
            "p",
            "",
            "Home",
            RenderNode::new("root", RenderNodeKind::Section)
                .with_child(
                    RenderNode::new("cta", RenderNodeKind::Button)
                        .with_text("Get started")
                        .with_href("#pricing"),
                )
                .with_child(
                    RenderNode::new("pricing", RenderNodeKind::Container)
                        .with_anchor("pricing")
                        .with_child(
                            RenderNode::new("ph", RenderNodeKind::Heading)
                                .with_text("Simple pricing")
                                .with_level(2),
                        ),
                )
                .with_child(RenderNode::new("faq", RenderNodeKind::Container).with_anchor("faq")),
        );
        let site = RenderSite::single(page);
        let html = render_page(&site, &site.pages[0], &RenderOptions::pretty())
            .unwrap()
            .html;
        assert!(html.contains("href=\"#pricing\""), "{html}");
        assert!(html.contains("id=\"pricing\""), "{html}");
        assert!(html.contains("id=\"faq\""), "{html}");
    }

    #[test]
    fn webp_variants_wrap_img_in_picture() {
        let asset = ImageAsset::new("/media/hero.jpg", "Hero")
            .with_size(1600, 900)
            .with_variant("/media/hero-480.jpg", 480)
            .with_variant("/media/hero-960.jpg", 960);
        let mut asset = asset;
        asset
            .variants
            .push(ImageVariant::webp("/media/hero-480.webp", 480));
        asset
            .variants
            .push(ImageVariant::webp("/media/hero-960.webp", 960));
        let page = RenderPage::new(
            "p",
            "",
            "Home",
            RenderNode::new("s", RenderNodeKind::Section)
                .with_child(RenderNode::new("i", RenderNodeKind::Image).with_image(asset)),
        );
        let site = RenderSite::single(page);
        let html = render_page(&site, &site.pages[0], &RenderOptions::pretty())
            .unwrap()
            .html;
        assert!(html.contains("<picture>"));
        assert!(html.contains("<source type=\"image/webp\" srcset=\""));
        assert!(html.contains("/media/hero-480.webp 480w"));
        assert!(html.contains("/media/hero-480.jpg 480w"));
        assert!(html.contains("</picture>"));
    }

    #[test]
    fn allowlisted_embed_is_a_privacy_iframe() {
        let page = RenderPage::new(
            "p",
            "",
            "Home",
            RenderNode::new("e", RenderNodeKind::Embed)
                .with_href("https://www.youtube.com/watch?v=dQw4w9WgXcQ"),
        );
        let site = RenderSite::single(page);
        let html = render_page(&site, &site.pages[0], &RenderOptions::default())
            .unwrap()
            .html;
        assert!(html.contains("youtube-nocookie.com/embed/dQw4w9WgXcQ"));
        assert!(html.contains("class=\"gesso-embed\""));
        assert!(!html.contains("watch?v="));
    }

    #[test]
    fn video_players_are_told_which_site_embeds_them() {
        for (url, policy) in [
            (
                "https://youtu.be/dQw4w9WgXcQ",
                "strict-origin-when-cross-origin",
            ),
            (
                "https://vimeo.com/123456789",
                "strict-origin-when-cross-origin",
            ),
            ("https://calendly.com/maya/intro", "no-referrer"),
        ] {
            let page = RenderPage::new(
                "p",
                "",
                "Home",
                RenderNode::new("e", RenderNodeKind::Embed).with_href(url),
            );
            let site = RenderSite::single(page);
            let html = render_page(&site, &site.pages[0], &RenderOptions::default())
                .unwrap()
                .html;
            assert!(
                html.contains(&format!(" referrerpolicy=\"{policy}\" ")),
                "{url}: {html}"
            );
            // A browser warns when `allow` names it as well.
            assert_eq!(html.matches("fullscreen").count(), 1, "{html}");
        }
    }

    #[test]
    fn hosted_font_analytics_and_metrics_are_written_into_the_head() {
        use crate::{AnalyticsProvider, AnalyticsTag, FontAsset, MetricsTag};
        let page = RenderPage::new(
            "p",
            "",
            "Home",
            RenderNode::new("h", RenderNodeKind::Heading).with_text("Hi"),
        );
        let mut site = RenderSite::single(page);
        site.webfont_href = Some("https://fonts.googleapis.com/css2?family=Newsreader".into());
        let linked = render_page(&site, &site.pages[0], &RenderOptions::default())
            .unwrap()
            .html;
        assert!(linked.contains(
            "<link rel=\"preconnect\" href=\"https://fonts.gstatic.com\" crossorigin><link rel=\"stylesheet\" href=\"https://fonts.googleapis.com/css2?family=Newsreader\">"
        ));

        site.head.font = Some(FontAsset {
            css: FontCss::Inline("@font-face{font-family:Newsreader}".into()),
            preload: Some("/media/fonts/ab.woff2".into()),
        });
        site.head.analytics = vec![AnalyticsTag {
            provider: AnalyticsProvider::Plausible,
            id: "north.studio".into(),
        }];
        site.head.metrics = Some(MetricsTag {
            src: "/media/gesso/metrics-ab.js".into(),
            site: "s1".into(),
        });
        let html = render_page(&site, &site.pages[0], &RenderOptions::default())
            .unwrap()
            .html;
        let head = html.split("</head>").next().unwrap();
        assert!(
            !head.contains("googleapis"),
            "hosted fonts replace the link"
        );
        assert!(head.contains("<link rel=\"preload\" as=\"font\" type=\"font/woff2\" href=\"/media/fonts/ab.woff2\" crossorigin><style>@font-face{font-family:Newsreader}</style>"));
        assert!(head.contains("data-domain=\"north.studio\""));
        assert!(head.contains(
            "<script type=\"module\" src=\"/media/gesso/metrics-ab.js\" data-site=\"s1\" data-pages></script>"
        ));
    }

    #[test]
    fn a_font_is_preloaded_only_where_words_are_set_in_it() {
        use crate::FontAsset;
        let words = || RenderNode::new("h", RenderNodeKind::Heading).with_text("Hi");
        let root = |font: &str| {
            RenderNode::new("root", RenderNodeKind::Container).with_style_prop("font-family", font)
        };
        let section = |font: &str| {
            RenderNode::new("s", RenderNodeKind::Section)
                .with_style_prop("font-family", font)
                .with_child(words())
        };
        const FONT: &str = "\"Playfair Display\", serif";
        let mut narrow = section("Georgia");
        narrow.style.set("mobile:font-family", FONT.into());
        for (tree, used) in [
            (root(FONT).with_child(words()), true),
            (root(FONT).with_child(section("Georgia")), false),
            (root(FONT), false),
            (
                root("system-ui").with_child(section("'playfair display'")),
                true,
            ),
            (root(FONT).with_child(narrow), true),
            (words(), false),
        ] {
            let mut site = RenderSite::single(RenderPage::new("p", "", "Home", tree));
            site.webfont_href = Some("https://fonts.googleapis.com/css2?family=Playfair".into());
            site.webfont_family = Some(FONT.into());
            let html = |site: &RenderSite| {
                render_page(site, &site.pages[0], &RenderOptions::default())
                    .unwrap()
                    .html
            };
            let linked = html(&site);
            assert_eq!(linked.contains("preconnect"), used, "{linked}");
            assert!(linked.contains("rel=\"stylesheet\""));
            site.head.font = Some(FontAsset {
                css: FontCss::Inline("@font-face{font-family:Playfair Display}".into()),
                preload: Some("/media/fonts/ab.woff2".into()),
            });
            let hosted = html(&site);
            assert_eq!(hosted.contains("rel=\"preload\""), used, "{hosted}");
            assert!(hosted.contains("@font-face"));
        }
    }

    #[test]
    fn unknown_embed_url_emits_nothing() {
        let page = RenderPage::new(
            "p",
            "",
            "Home",
            RenderNode::new("e", RenderNodeKind::Embed).with_href("https://evil.test/player.js"),
        );
        let site = RenderSite::single(page);
        let html = render_page(&site, &site.pages[0], &RenderOptions::default())
            .unwrap()
            .html;
        assert!(!html.contains("<iframe"));
        assert!(!html.contains("evil.test"));
    }

    #[test]
    fn favicon_webfont_and_sanitized_head_html_are_emitted() {
        let page = RenderPage::new(
            "p",
            "",
            "Home",
            RenderNode::new("h", RenderNodeKind::Heading).with_text("Hi"),
        );
        let mut site = RenderSite::single(page);
        site.favicon = Some(
            "/media/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.png".into(),
        );
        site.webfont_href = Some("https://fonts.googleapis.com/css2?family=Newsreader".into());
        site.head_html = Some(
            r#"<meta name="google-site-verification" content="abc"><script src="https://evil.test/x.js"></script>"#
                .into(),
        );
        let html = render_page(&site, &site.pages[0], &RenderOptions::default())
            .unwrap()
            .html;
        assert!(html.contains("rel=\"icon\""));
        assert!(html.contains("fonts.googleapis.com"));
        assert!(html.contains("google-site-verification"));
        assert!(!html.contains("evil.test"));
        assert!(!html.contains("<script src=\"https://evil.test"));
    }
}
