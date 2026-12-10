//! Page tree → HTML document. Zero JavaScript. Inline critical CSS.

use crate::css::CssIntern;
use crate::escape::{escape_attr_into, escape_text_into};
use crate::model::{FieldValue, ImageAsset, Node, NodeKind, Page, Site};
use crate::paths::url_path;
use crate::sanitize::{sanitize_rich_text, sanitize_url, UrlKind};
use std::fmt::Write as _;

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
/// Bindings and collection lists are resolved from `site.collections`.
/// Output contains no `<script>` tags.
#[must_use]
pub fn render_page(site: &Site, page: &Page, opts: &RenderOptions) -> RenderedPage {
    let mut intern = CssIntern::default();
    intern_tree(&page.tree, &mut intern);
    let css = intern.emit(opts.include_reset);
    let mut html = String::with_capacity(estimate(page, &css));
    write_document(&mut html, site, page, opts, &intern, &css);
    RenderedPage { html, css }
}

fn intern_tree(node: &Node, intern: &mut CssIntern) {
    intern.add_style(&node.style);
    for child in &node.children {
        intern_tree(child, intern);
    }
}

fn estimate(page: &Page, css: &str) -> usize {
    256 + page.title.len() + css.len() + 128
}

fn write_document(
    out: &mut String,
    site: &Site,
    page: &Page,
    opts: &RenderOptions,
    intern: &CssIntern,
    css: &str,
) {
    let lang = if site.lang.is_empty() {
        "en"
    } else {
        site.lang.as_str()
    };
    out.push_str("<!DOCTYPE html>");
    nl(out, opts);
    out.push_str("<html lang=\"");
    escape_attr_into(lang, out);
    out.push_str("\">");
    nl(out, opts);
    out.push_str("<head>");
    write_head(out, site, page, opts, intern, css);
    nl(out, opts);
    out.push_str("</head>");
    nl(out, opts);
    out.push_str("<body>");
    let mut first_image = true;
    let mut stack: Vec<(usize, usize)> = Vec::new();
    if opts.pretty {
        out.push('\n');
        write_node(
            out,
            site,
            &page.tree,
            intern,
            opts,
            1,
            &mut first_image,
            &mut stack,
        );
    } else {
        write_node(
            out,
            site,
            &page.tree,
            intern,
            opts,
            0,
            &mut first_image,
            &mut stack,
        );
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
}

fn write_head(
    out: &mut String,
    site: &Site,
    page: &Page,
    opts: &RenderOptions,
    intern: &CssIntern,
    css: &str,
) {
    let indent = if opts.pretty { "\n" } else { "" };
    out.push_str(indent);
    out.push_str("<meta charset=\"utf-8\">");
    out.push_str(indent);
    out.push_str("<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">");
    out.push_str(indent);
    out.push_str("<title>");
    escape_text_into(&page.title, out);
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
        .and_then(|c| sanitize_url(c, UrlKind::Link))
        .unwrap_or_else(|| {
            format!(
                "{}{}",
                site.base_url.trim_end_matches('/'),
                url_path(&page.slug)
            )
        });
    out.push_str(indent);
    out.push_str("<link rel=\"canonical\" href=\"");
    escape_attr_into(&canonical, out);
    out.push_str("\">");
    if !css.is_empty() && (opts.include_reset || !intern.is_empty()) {
        out.push_str(indent);
        out.push_str("<style>");
        out.push_str(css);
        out.push_str("</style>");
    }
}

#[allow(clippy::too_many_arguments)]
fn write_node(
    out: &mut String,
    site: &Site,
    node: &Node,
    intern: &CssIntern,
    opts: &RenderOptions,
    depth: usize,
    first_image: &mut bool,
    stack: &mut Vec<(usize, usize)>,
) {
    match node.kind {
        NodeKind::Image => {
            indent(out, opts, depth);
            write_image(out, site, node, intern, first_image, stack);
            return;
        }
        NodeKind::CollectionList => {
            write_collection_list(out, site, node, intern, opts, depth, first_image, stack);
            return;
        }
        _ => {}
    }

    let href = if matches!(node.kind, NodeKind::Link | NodeKind::Button) {
        node_href(site, node, stack)
    } else {
        None
    };
    let rich = is_rich_text(site, node, stack);
    let tag = semantic_tag(node, href.is_some(), rich);
    indent(out, opts, depth);
    out.push('<');
    out.push_str(tag);
    write_class(out, intern, node);
    if let Some(href) = href {
        out.push_str(" href=\"");
        escape_attr_into(&href, out);
        out.push('"');
    }
    if tag == "button" {
        out.push_str(" type=\"button\"");
    }
    out.push('>');

    let inner_depth = depth.saturating_add(usize::from(opts.pretty));
    let has_block_children = !node.children.is_empty();
    if has_block_children && opts.pretty {
        out.push('\n');
    }
    write_inner_text(out, site, node, stack);
    for child in &node.children {
        write_node(
            out,
            site,
            child,
            intern,
            opts,
            inner_depth,
            first_image,
            stack,
        );
        if opts.pretty {
            out.push('\n');
        }
    }
    if has_block_children {
        indent(out, opts, depth);
    }
    out.push_str("</");
    out.push_str(tag);
    out.push('>');
}

#[allow(clippy::too_many_arguments)]
fn write_collection_list(
    out: &mut String,
    site: &Site,
    node: &Node,
    intern: &CssIntern,
    opts: &RenderOptions,
    depth: usize,
    first_image: &mut bool,
    stack: &mut Vec<(usize, usize)>,
) {
    indent(out, opts, depth);
    out.push_str("<div");
    write_class(out, intern, node);
    out.push('>');
    let inner_depth = depth.saturating_add(usize::from(opts.pretty));
    if opts.pretty {
        out.push('\n');
    }
    let slug = node.collection.as_deref().unwrap_or("");
    if let Some(ci) = site.collections.iter().position(|c| c.slug == slug) {
        let n = site.collections[ci].items.len();
        for item_i in 0..n {
            stack.push((ci, item_i));
            for child in &node.children {
                write_node(
                    out,
                    site,
                    child,
                    intern,
                    opts,
                    inner_depth,
                    first_image,
                    stack,
                );
                if opts.pretty {
                    out.push('\n');
                }
            }
            stack.pop();
        }
    }
    indent(out, opts, depth);
    out.push_str("</div>");
}

fn write_image(
    out: &mut String,
    site: &Site,
    node: &Node,
    intern: &CssIntern,
    first_image: &mut bool,
    stack: &[(usize, usize)],
) {
    let Some(img) = resolve_image(site, node, stack) else {
        return;
    };
    let Some(src) = sanitize_url(&img.src, UrlKind::Resource) else {
        return;
    };
    out.push_str("<img");
    write_class(out, intern, node);
    out.push_str(" src=\"");
    escape_attr_into(&src, out);
    out.push('"');
    if let Some(srcset) = srcset_attr(img) {
        out.push_str(" srcset=\"");
        escape_attr_into(&srcset, out);
        out.push('"');
        out.push_str(" sizes=\"");
        let sizes = sizes_attr(node, img);
        escape_attr_into(&sizes, out);
        out.push('"');
    }
    if let Some(w) = img.width.filter(|w| *w > 0) {
        let _ = write!(out, " width=\"{w}\"");
    }
    if let Some(h) = img.height.filter(|h| *h > 0) {
        let _ = write!(out, " height=\"{h}\"");
    }
    out.push_str(" alt=\"");
    escape_attr_into(&img.alt, out);
    out.push('"');
    if *first_image {
        out.push_str(" loading=\"eager\" fetchpriority=\"high\" decoding=\"async\"");
        *first_image = false;
    } else {
        out.push_str(" loading=\"lazy\" decoding=\"async\"");
    }
    out.push('>');
}

fn srcset_attr(img: &ImageAsset) -> Option<String> {
    let mut parts: Vec<(u32, String)> = Vec::new();
    for v in &img.variants {
        if v.width == 0 {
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
    if let Some(w) = img.width.filter(|w| *w > 0) {
        if let Some(src) = sanitize_url(&img.src, UrlKind::Resource) {
            if !parts.iter().any(|(pw, _)| *pw == w) {
                parts.push((w, src));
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

fn sizes_attr(node: &Node, img: &ImageAsset) -> String {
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

fn write_class(out: &mut String, intern: &CssIntern, node: &Node) {
    let classes = intern.class_attr(&node.style);
    if classes.is_empty() {
        return;
    }
    out.push_str(" class=\"");
    out.push_str(&classes);
    out.push('"');
}

fn node_href(site: &Site, node: &Node, stack: &[(usize, usize)]) -> Option<String> {
    if let Some(field) = node.bind.as_deref() {
        if let Some(FieldValue::Ref(r) | FieldValue::Text(r)) = lookup(site, stack, field) {
            return sanitize_url(r, UrlKind::Link);
        }
    }
    node.href
        .as_deref()
        .and_then(|h| sanitize_url(h, UrlKind::Link))
}

fn write_inner_text(out: &mut String, site: &Site, node: &Node, stack: &[(usize, usize)]) {
    if let Some(field) = node.bind.as_deref() {
        if let Some(value) = lookup(site, stack, field) {
            write_field(out, value, node.rich);
            return;
        }
    }
    let Some(text) = node.text.as_deref() else {
        return;
    };
    if node.rich {
        out.push_str(&sanitize_rich_text(text));
    } else {
        escape_text_into(text, out);
    }
}

fn write_field(out: &mut String, value: &FieldValue, rich: bool) {
    match value {
        FieldValue::Text(s) | FieldValue::Date(s) | FieldValue::Ref(s) => {
            if rich {
                out.push_str(&sanitize_rich_text(s));
            } else {
                escape_text_into(s, out);
            }
        }
        FieldValue::RichText(s) => out.push_str(&sanitize_rich_text(s)),
        FieldValue::Number(n) => write_number(*n, out),
        FieldValue::Boolean(b) => {
            if *b {
                out.push_str("true");
            } else {
                out.push_str("false");
            }
        }
        FieldValue::Image(img) => escape_text_into(&img.alt, out),
    }
}

fn write_number(n: f64, out: &mut String) {
    if n.is_finite() && (n.fract()).abs() < f64::EPSILON && n.abs() < 1e15 {
        let _ = write!(out, "{n:.0}");
    } else {
        let _ = write!(out, "{n}");
    }
}

fn lookup<'a>(site: &'a Site, stack: &[(usize, usize)], field: &str) -> Option<&'a FieldValue> {
    let (ci, ii) = *stack.last()?;
    site.collections.get(ci)?.items.get(ii)?.data.get(field)
}

fn resolve_image<'a>(
    site: &'a Site,
    node: &'a Node,
    stack: &[(usize, usize)],
) -> Option<&'a ImageAsset> {
    if let Some(field) = node.bind.as_deref() {
        if let Some(FieldValue::Image(img)) = lookup(site, stack, field) {
            return Some(img);
        }
    }
    node.image.as_ref()
}

fn is_rich_text(site: &Site, node: &Node, stack: &[(usize, usize)]) -> bool {
    if node.rich {
        return true;
    }
    matches!(
        node.bind.as_deref().and_then(|f| lookup(site, stack, f)),
        Some(FieldValue::RichText(_))
    )
}

fn semantic_tag(node: &Node, has_href: bool, rich: bool) -> &'static str {
    match node.kind {
        NodeKind::Section => "section",
        NodeKind::Container | NodeKind::Unknown | NodeKind::CollectionList => "div",
        NodeKind::Heading => match node.level.unwrap_or(2).clamp(1, 6) {
            1 => "h1",
            2 => "h2",
            3 => "h3",
            4 => "h4",
            5 => "h5",
            _ => "h6",
        },
        NodeKind::Text => {
            if node.children.is_empty() && !rich {
                "p"
            } else {
                "div"
            }
        }
        NodeKind::Image => "img",
        NodeKind::Link => "a",
        NodeKind::Button => {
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
    use crate::model::{ImageAsset, Node, NodeKind, Page};

    #[test]
    fn no_script_tags_even_with_payload() {
        let page = Page::new(
            "p",
            "",
            "Home",
            Node::new("h", NodeKind::Heading)
                .with_level(1)
                .with_text("<script>alert(1)</script>"),
        );
        let site = Site::single(page);
        let html = render_page(&site, &site.pages[0], &RenderOptions::default()).html;
        assert!(!html.contains("<script"));
        assert!(html.contains("&lt;script&gt;"));
    }

    #[test]
    fn first_image_is_eager_rest_lazy() {
        let img = |id: &str, src: &str| {
            Node::new(id, NodeKind::Image)
                .with_image(ImageAsset::new(src, "pic").with_size(800, 400))
        };
        let page = Page::new(
            "p",
            "",
            "Home",
            Node::new("s", NodeKind::Section)
                .with_child(img("i1", "/a.jpg"))
                .with_child(img("i2", "/b.jpg")),
        );
        let site = Site::single(page);
        let html = render_page(&site, &site.pages[0], &RenderOptions::default()).html;
        assert!(html.contains("loading=\"eager\" fetchpriority=\"high\""));
        assert!(html.contains("loading=\"lazy\""));
        assert!(html.contains("width=\"800\" height=\"400\""));
    }
}
