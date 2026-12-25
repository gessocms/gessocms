//! HTML hooks: head extras, body chrome, heading ids, and link rel.

use super::runtime::ExtensionRuntime;
use crate::escape::{escape_attr_into, escape_text_into};
use crate::html::RenderOptions;
use crate::model::{RenderNode, RenderNodeKind, RenderPage, RenderSite, Style};
use crate::paths::{is_home, page_url, site_href};
use crate::sanitize::{sanitize_url, UrlKind};
use std::fmt::Write as _;

/// A heading that the page leads to from a list of them.
#[derive(Debug, Clone)]
pub(crate) struct Heading {
    pub node_id: String,
    pub level: u8,
    pub text: String,
    pub html_id: String,
    /// Which one it is in the rich text of its node.
    nth: Option<usize>,
    /// The extension lists it.
    ext: bool,
}

/// The levels that are listed. A page with a block for it needs no list from
/// the extension.
struct Levels {
    min: u8,
    max: u8,
    block: bool,
}

impl Levels {
    fn of(slug: &str, own: &RenderNode, ext: &ExtensionRuntime) -> Option<Self> {
        if let Some(max) = deepest(own) {
            return Some(Self {
                min: 2,
                max,
                block: true,
            });
        }
        if is_home(slug) || !ext.is_enabled("table-of-contents") {
            return None;
        }
        let level = |key, or| ext.int("table-of-contents", key, or).clamp(1, 6) as u8;
        let (min, max) = (level("minLevel", 2), level("maxLevel", 3));
        Some(Self {
            min: min.min(max),
            max: min.max(max),
            block: false,
        })
    }

    fn has(&self, level: u8) -> bool {
        (self.min..=self.max).contains(&level)
    }
}

/// How deep the tables of contents among the blocks go.
fn deepest(node: &RenderNode) -> Option<u8> {
    let own = (node.kind == RenderNodeKind::Contents).then(|| depth_of(node));
    node.children.iter().map(deepest).fold(own, Option::max)
}

fn depth_of(node: &RenderNode) -> u8 {
    node.level.unwrap_or(3).clamp(2, 4)
}

fn walk_headings(node: &RenderNode, levels: &Levels, out: &mut Vec<Heading>) {
    let text = node.text.as_deref().unwrap_or_default();
    if node.kind == RenderNodeKind::Heading {
        let level = node.level.unwrap_or(2).clamp(1, 6);
        if levels.has(level) {
            let anchor = node.anchor.as_deref();
            let anchor = anchor.filter(|id| crate::html::looks_like_html_id(id));
            out.push(Heading {
                node_id: node.id.clone(),
                level,
                text: match node.rich {
                    true => crate::rich_text_plain(text),
                    false => text.to_owned(),
                },
                html_id: anchor.unwrap_or_default().to_owned(),
                nth: None,
                ext: !levels.block,
            });
        }
    } else if levels.block && node.rich {
        // Those in an article count as well.
        for (nth, (level, text)) in crate::richtext::headings(text).into_iter().enumerate() {
            if levels.has(level) && !text.is_empty() {
                out.push(Heading {
                    node_id: node.id.clone(),
                    level,
                    text,
                    html_id: String::new(),
                    nth: Some(nth),
                    ext: false,
                });
            }
        }
    }
    if node.kind != RenderNodeKind::CollectionList {
        for child in &node.children {
            walk_headings(child, levels, out);
        }
    }
}

/// The `id` of each heading in the rich text of a node.
pub(crate) fn ids_in<'a>(
    headings: &'a [Heading],
    node_id: &'a str,
) -> impl Iterator<Item = Option<&'a str>> {
    let of = move |nth| {
        let mut own = headings.iter().filter(|h| h.node_id == node_id);
        let found = own.find(|h| h.nth == Some(nth));
        found.map(|h| h.html_id.as_str())
    };
    (0..).map(of)
}

/// The list of a block. Those without words are not worth a link.
pub(crate) fn write_contents(out: &mut String, node: &RenderNode, headings: &[Heading]) {
    let depth = depth_of(node);
    let listed = headings.iter().filter(|h| (2..=depth).contains(&h.level));
    write_links(out, listed.filter(|h| !h.text.trim().is_empty()));
}

fn write_links<'a>(out: &mut String, headings: impl Iterator<Item = &'a Heading>) {
    out.push_str("<ol>");
    for h in headings {
        let _ = write!(out, "<li data-level=\"{}\"><a href=\"#", h.level);
        escape_attr_into(&h.html_id, out);
        out.push_str("\">");
        escape_text_into(&h.text, out);
        out.push_str("</a></li>");
    }
    out.push_str("</ol>");
}

pub(crate) fn heading_id<'a>(headings: &'a [Heading], node_id: &str) -> Option<&'a str> {
    headings
        .iter()
        .find(|h| h.node_id == node_id && h.nth.is_none())
        .map(|h| h.html_id.as_str())
}

pub(crate) fn count_words(node: &RenderNode) -> u32 {
    let text = node.text.as_deref().unwrap_or("");
    let mut n = if node.rich {
        words(&crate::rich_text_plain(text))
    } else {
        words(text)
    };
    if let Some(crate::Special::Addon(given)) = &node.special {
        given.words(&mut |text| n = n.saturating_add(words(text)));
    }
    if node.kind != RenderNodeKind::CollectionList {
        for child in &node.children {
            n = n.saturating_add(count_words(child));
        }
    }
    n
}

fn words(s: &str) -> u32 {
    s.split_whitespace().filter(|w| !w.is_empty()).count() as u32
}

/// Extra CSS for enabled extensions. Declarations only; no `unsafe-inline` attrs.
/// Fonts and colours come from the page around them.
pub(crate) fn stylesheet(ext: &ExtensionRuntime) -> String {
    let mut css = String::new();
    if ext.is_enabled("reading-time") {
        css.push_str(".gesso-ext-reading-time{margin:.75em 0 1.25em;font-size:.875rem;line-height:1.5}.gesso-ext-end{padding:0 var(--site-gutter) 24px}");
    }
    if ext.is_enabled("home-link") {
        css.push_str(".gesso-ext-home{padding:16px var(--site-gutter) 0;font-size:.9375rem;line-height:1.5}.gesso-ext-home a{display:inline-block;padding-block:4px}");
    }
    if ext.is_enabled("table-of-contents") {
        css.push_str(include_str!("toc.css").trim_end());
    }
    if contact_form_action(ext).is_some() {
        css.push_str(include_str!("contact.css").trim_end());
    }
    css
}

pub(crate) fn write_head_extras(
    out: &mut String,
    site: &RenderSite,
    page: &RenderPage,
    ext: &ExtensionRuntime,
    opts: &RenderOptions,
) {
    let indent = if opts.pretty { "\n" } else { "" };
    if ext.is_enabled("rss-feed") {
        out.push_str(indent);
        out.push_str("<link rel=\"alternate\" type=\"application/rss+xml\" href=\"");
        escape_attr_into(&site_href(&site.base_url, "/feed.xml"), out);
        out.push_str("\">");
    }
    if ext.is_enabled("llms-txt") {
        out.push_str(indent);
        out.push_str("<link rel=\"alternate\" type=\"text/plain\" title=\"llms.txt\" href=\"");
        escape_attr_into(&site_href(&site.base_url, "/llms.txt"), out);
        out.push_str("\">");
    }
    // The page of an item already says so, and more.
    let told = page.item.as_ref().is_some_and(|item| item.article);
    if ext.is_enabled("json-ld-article") && !told {
        out.push_str(indent);
        out.push_str("<script type=\"application/ld+json\">");
        out.push_str(&json_ld(site, page));
        out.push_str("</script>");
    }
}

fn json_ld(site: &RenderSite, page: &RenderPage) -> String {
    let mut obj = serde_json::Map::new();
    obj.insert(
        "@context".into(),
        serde_json::Value::String("https://schema.org".into()),
    );
    obj.insert("@type".into(), serde_json::Value::String("Article".into()));
    obj.insert(
        "headline".into(),
        serde_json::Value::String(page.title.clone()),
    );
    if let Some(url) = page_url(&site.base_url, &page.slug) {
        obj.insert("url".into(), serde_json::Value::String(url));
    }
    if !site.lang.is_empty() {
        obj.insert(
            "inLanguage".into(),
            serde_json::Value::String(site.lang.clone()),
        );
    }
    if let Some(desc) = page.seo.description.as_deref().filter(|s| !s.is_empty()) {
        obj.insert(
            "description".into(),
            serde_json::Value::String(desc.to_owned()),
        );
    }
    if let Some(updated) = page.updated_at.as_deref().filter(|s| !s.is_empty()) {
        obj.insert(
            "dateModified".into(),
            serde_json::Value::String(updated.to_owned()),
        );
    }
    crate::data::embedded(&serde_json::Value::Object(obj))
}

/// The blocks of the page itself, without what the site puts around them.
pub(crate) fn own_content(tree: &RenderNode) -> &RenderNode {
    fn find(node: &RenderNode) -> Option<&RenderNode> {
        if node.kind == RenderNodeKind::Content {
            return Some(node);
        }
        node.children.iter().find_map(find)
    }
    find(tree).unwrap_or(tree)
}

/// The headings of the page that something on it leads to: a block, or the
/// extension, for which the home page has none and a single one is too few.
pub(crate) fn outline(slug: &str, own: &RenderNode, ext: &ExtensionRuntime) -> Vec<Heading> {
    let Some(levels) = Levels::of(slug, own, ext) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    walk_headings(own, &levels, &mut out);
    if out.len() < 2 && !levels.block {
        return Vec::new();
    }
    for (i, h) in out.iter_mut().enumerate() {
        if h.html_id.is_empty() {
            h.html_id = format!("gesso-h-{}", i + 1);
        }
    }
    out
}

/// The node that the reading time and the table of contents stand under: the
/// first heading of the page itself, or the outermost row or grid around it,
/// where they would become a column. The canvas follows the same rule, see
/// `belowHeading` in `editor/src/canvas/runtime.ts`.
pub(crate) fn heading_place(own: &RenderNode) -> Option<&RenderNode> {
    match own.kind {
        RenderNodeKind::Heading => return Some(own),
        // Those of its items are not headings of the page.
        RenderNodeKind::CollectionList
        | RenderNodeKind::Accordion
        | RenderNodeKind::Image
        | RenderNodeKind::Embed => return None,
        _ => {}
    }
    let found = own.children.iter().find_map(heading_place)?;
    Some(if in_columns(&own.style) { own } else { found })
}

/// Whether children stand side by side on a wide screen.
fn in_columns(style: &Style) -> bool {
    let is = |prop: &str, one: &str| {
        let value = style.props.iter().find(|(key, _)| {
            let key = gesso_core::css::normalize_prop(key);
            key.as_deref() == Some(prop)
        });
        value.is_some_and(|(_, value)| value.trim().eq_ignore_ascii_case(one))
    };
    if is("display", "flex") {
        return !is("flex-direction", "column") && !is("flex-direction", "column-reverse");
    }
    is("display", "grid")
        && style.props.keys().any(|key| {
            gesso_core::css::normalize_prop(key).as_deref() == Some("grid-template-columns")
        })
        && !is("grid-template-columns", "1fr")
        && !is("grid-template-columns", "none")
}

/// Before the blocks of the page at `slug`, or of one without an address.
pub(crate) fn write_start(
    out: &mut String,
    slug: Option<&str>,
    ext: &ExtensionRuntime,
    opts: &RenderOptions,
) {
    if slug.is_none_or(is_home) || !ext.is_enabled("home-link") {
        return;
    }
    let label = ext.str("home-link", "label", "Home");
    let href = sanitize_url(ext.str("home-link", "href", "/"), UrlKind::Link);
    indent(out, opts, 1);
    out.push_str("<nav class=\"gesso-ext-home\" aria-label=\"");
    escape_attr_into(label, out);
    out.push_str("\"><a href=\"");
    escape_attr_into(href.as_deref().unwrap_or("/"), out);
    out.push_str("\">");
    escape_text_into(label, out);
    out.push_str("</a></nav>");
    nl(out, opts);
}

/// Reading time and table of contents, under [`heading_place`].
pub(crate) fn write_under_heading(
    out: &mut String,
    lang: &str,
    ext: &ExtensionRuntime,
    opts: &RenderOptions,
    words: u32,
    headings: &[Heading],
) {
    write_reading_time(out, lang, ext, opts, words);
    if !headings.iter().any(|h| h.ext) {
        return;
    }
    let title = &crate::words(lang).contents;
    let open = ext.bool("table-of-contents", "open", false);
    nl(out, opts);
    indent(out, opts, 1);
    out.push_str("<details class=\"gesso-ext-toc\"");
    out.push_str(if open { " open" } else { "" });
    out.push_str("><summary>");
    escape_text_into(title, out);
    out.push_str("</summary><nav aria-label=\"");
    escape_attr_into(title, out);
    out.push_str("\">");
    write_links(out, headings.iter());
    out.push_str("</nav></details>");
}

fn write_reading_time(
    out: &mut String,
    lang: &str,
    ext: &ExtensionRuntime,
    opts: &RenderOptions,
    words: u32,
) {
    if !ext.is_enabled("reading-time") {
        return;
    }
    let wpm = ext.int("reading-time", "wordsPerMinute", 228).max(1) as u32;
    let mins = words.div_ceil(wpm).max(1).to_string();
    nl(out, opts);
    indent(out, opts, 1);
    out.push_str("<p class=\"gesso-ext-reading-time\">");
    escape_text_into(&crate::words(lang).min_read.replace("{n}", &mins), out);
    out.push_str("</p>");
}

/// Where the contact-form extension posts, when it writes a form at all.
pub(crate) fn contact_form_action(ext: &ExtensionRuntime) -> Option<String> {
    if !ext.is_enabled("contact-form") {
        return None;
    }
    let action = ext.str("contact-form", "action", "");
    sanitize_url(action, UrlKind::Link).filter(|u| u.starts_with("https://"))
}

/// After the blocks of the page. `timed` says whether the reading time stands
/// under a heading already, or has no place on this page.
pub(crate) fn write_end(
    out: &mut String,
    lang: &str,
    ext: &ExtensionRuntime,
    opts: &RenderOptions,
    words: u32,
    timed: bool,
) {
    if !timed && ext.is_enabled("reading-time") {
        out.push_str("<div class=\"gesso-ext-end\">");
        write_reading_time(out, lang, ext, opts, words);
        out.push_str("</div>");
    }
    let Some(action) = contact_form_action(ext) else {
        return;
    };
    let method = match ext.str("contact-form", "method", "post") {
        "get" => "get",
        _ => "post",
    };
    let email = ext.str("contact-form", "emailName", "email");
    let text = crate::words(lang);
    // The label it comes with is in the language of the site.
    let submit = match ext.str("contact-form", "submitLabel", "Send") {
        "Send" => &text.send,
        own => own,
    };
    nl(out, opts);
    indent(out, opts, 1);
    out.push_str("<form class=\"gesso-ext-form\" action=\"");
    escape_attr_into(&action, out);
    out.push_str("\" method=\"");
    out.push_str(method);
    out.push_str("\"><label>");
    escape_text_into(&text.email, out);
    out.push_str("<input type=\"email\" autocomplete=\"email\" name=\"");
    escape_attr_into(email, out);
    out.push_str("\" required></label><button type=\"submit\">");
    escape_text_into(submit, out);
    out.push_str("</button></form>");
}

/// `rel` (and whether to add `target=_blank`) for an off-site http(s) href.
pub(crate) fn external_rel<'a>(
    ext: &'a ExtensionRuntime,
    site: &RenderSite,
    href: &str,
) -> Option<(&'a str, bool)> {
    if !ext.is_enabled("external-links-noopener") {
        return None;
    }
    if !is_offsite(&site.base_url, href) {
        return None;
    }
    let new_tab = ext.bool("external-links-noopener", "newTab", false);
    Some(("noopener noreferrer", new_tab))
}

fn strip_http_scheme(url: &str) -> Option<&str> {
    for scheme in ["https://", "http://"] {
        if url
            .get(..scheme.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(scheme))
        {
            return Some(&url[scheme.len()..]);
        }
    }
    url.strip_prefix("//")
}

fn is_offsite(base_url: &str, href: &str) -> bool {
    let href = href.trim();
    let Some(rest) = strip_http_scheme(href) else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let base = strip_http_scheme(base_url).unwrap_or(base_url);
    let base_host = base.split(['/', '?', '#']).next().unwrap_or("");
    !host.is_empty() && !host.eq_ignore_ascii_case(base_host)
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
    use crate::ext::ExtensionRuntime;
    use serde_json::json;

    #[test]
    fn offsite_detects_other_hosts_only() {
        assert!(is_offsite("https://example.com", "https://evil.test/x"));
        assert!(!is_offsite("https://example.com", "https://example.com/x"));
        assert!(!is_offsite("https://example.com", "/about/"));
        assert!(!is_offsite("https://example.com", "mailto:a@b.c"));
        assert!(is_offsite("https://example.com", "HTTPS://evil.test/x"));
        assert!(!is_offsite("https://example.com", "HTTPS://example.com/x"));
        assert!(is_offsite("HTTPS://example.com", "HTTP://evil.test/x"));
    }

    #[test]
    fn non_ascii_relative_link_is_not_offsite_with_noopener() {
        let href = "日本語テスト";
        let site = RenderSite::single(RenderPage::new(
            "p",
            "",
            "t",
            RenderNode::new("root", RenderNodeKind::Section).with_child(
                RenderNode::new("a", RenderNodeKind::Link)
                    .with_text("日本語")
                    .with_href(href),
            ),
        ));
        let rt = ExtensionRuntime::load([("external-links-noopener", &json!({ "newTab": true }))]);
        assert!(external_rel(&rt, &site, href).is_none());
        let html = crate::render_page_with(&site, &site.pages[0], &RenderOptions::default(), &rt)
            .unwrap()
            .html;
        assert!(html.contains("href=\"日本語テスト\""));
        assert!(!html.contains("noopener"));
    }

    #[test]
    fn the_table_of_contents_shows_the_words_of_formatted_headings() {
        let heading = |id: &str| RenderNode::new(id, RenderNodeKind::Heading);
        let tree = RenderNode::new("root", RenderNodeKind::Section).with_children(vec![
            heading("a").with_rich("Fish &amp; <em>chips</em>"),
            heading("b").with_text("Salt & <vinegar>"),
        ]);
        let site = RenderSite::single(RenderPage::new("p", "guide", "t", tree));
        let rt = ExtensionRuntime::load([("table-of-contents", &json!({}))]);
        let html = crate::render_page_with(&site, &site.pages[0], &RenderOptions::default(), &rt)
            .unwrap()
            .html;
        for text in [
            "<a href=\"#gesso-h-1\">Fish &amp; chips</a>",
            "<a href=\"#gesso-h-2\">Salt &amp; &lt;vinegar&gt;</a>",
            "<h2 id=\"gesso-h-1\">Fish &amp; <em>chips</em></h2>",
        ] {
            assert!(html.contains(text), "{text} in {html}");
        }
    }

    #[test]
    fn json_ld_cannot_break_out_of_the_script_tag() {
        let page = RenderPage::new(
            "p",
            "",
            "Hi</script><script>alert(1)",
            RenderNode::new("n", RenderNodeKind::Section),
        );
        let site = RenderSite::single(page);
        let block = json_ld(&site, &site.pages[0]);
        assert!(!block.contains("</script"));
        assert!(block.contains("\\u003c"));
    }

    #[test]
    fn word_count_skips_collection_lists() {
        let list = RenderNode::new("l", RenderNodeKind::CollectionList)
            .with_child(RenderNode::new("t", RenderNodeKind::Text).with_text("one two three"));
        let root = RenderNode::new("r", RenderNodeKind::Section)
            .with_child(RenderNode::new("h", RenderNodeKind::Heading).with_text("Hello world"))
            .with_child(list);
        assert_eq!(count_words(&root), 2);
    }

    #[test]
    fn empty_runtime_emits_no_css() {
        assert!(stylesheet(&ExtensionRuntime::empty()).is_empty());
        let cfg = json!({ "wordsPerMinute": 200 });
        let rt = ExtensionRuntime::load([("reading-time", &cfg)]);
        assert!(stylesheet(&rt).contains("gesso-ext-reading-time"));
        assert!(!stylesheet(&rt).contains("unsafe-inline"));
    }
}
