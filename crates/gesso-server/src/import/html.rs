//! HTML tokenizer and mapping onto Gesso node kinds.

use super::css::{self, RuleIndex};
use super::report::{Warning, Warnings};
use gesso_core::changes::looks_like_href;
use gesso_core::content::{new_id, Node, MAX_TREE_DEPTH, MAX_TREE_NODES};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

const MAX_PARSE_NODES: usize = MAX_TREE_NODES * 2;

const INLINE: &[&str] = &[
    "a", "abbr", "b", "br", "cite", "code", "em", "i", "kbd", "mark", "q", "s", "samp", "small",
    "span", "strong", "sub", "sup", "time", "u", "var", "wbr",
];
const SKIP: &[&str] = &[
    "applet", "audio", "canvas", "embed", "frame", "frameset", "iframe", "link", "meta",
    "noscript", "object", "script", "style", "svg", "template", "video",
];
const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

#[derive(Debug, Clone)]
pub struct Element {
    pub tag: String,
    pub attrs: BTreeMap<String, String>,
    pub children: Vec<Child>,
}

#[derive(Debug, Clone)]
pub enum Child {
    Element(Element),
    Text(String),
}

pub struct MappedPage {
    pub title: String,
    pub tree: Node,
    pub extras: BTreeMap<String, Map<String, Value>>,
}

struct ParseLimits {
    depth: usize,
    nodes: usize,
}

pub fn parse_document(html: &str) -> Element {
    let mut i = 0;
    let mut lim = ParseLimits { depth: 0, nodes: 0 };
    let children = parse_fragment(html.as_bytes(), html, &mut i, None, &mut lim);
    Element {
        tag: "#root".into(),
        attrs: BTreeMap::new(),
        children,
    }
}

#[cfg(test)]
pub fn map_page(
    html_path: &str,
    html: &str,
    sheets: &RuleIndex,
    media: &BTreeMap<String, String>,
    pages: &BTreeMap<String, String>,
    warnings: &mut Warnings,
) -> MappedPage {
    map_parsed(
        html_path,
        &parse_document(html),
        sheets,
        media,
        pages,
        warnings,
    )
}

pub fn map_parsed(
    html_path: &str,
    root: &Element,
    sheets: &RuleIndex,
    media: &BTreeMap<String, String>,
    pages: &BTreeMap<String, String>,
    warnings: &mut Warnings,
) -> MappedPage {
    let title = find_title(root).unwrap_or_else(|| title_from_path(html_path));
    let body = find_tag(root, "body").unwrap_or(root);
    let mut extras = BTreeMap::new();
    let mut mapped = Vec::new();
    let mut ctx = MapCtx {
        html_path,
        sheets,
        media,
        pages,
        warnings,
        extras: &mut extras,
    };
    for child in &body.children {
        if let Child::Element(el) = child {
            if let Some(node) = map_element(el, &mut ctx, 0) {
                mapped.push(node);
            }
        }
    }
    let tree = if mapped.len() == 1 && mapped[0].kind == "section" {
        mapped.pop().unwrap()
    } else {
        Node {
            id: new_id(),
            kind: "section".into(),
            style: Map::new(),
            text: None,
            binding: None,
            children: mapped,
        }
    };
    MappedPage {
        title,
        tree,
        extras,
    }
}

pub fn local_assets_from(root: &Element, html_path: &str) -> Vec<String> {
    let mut out = Vec::new();
    walk_imgs(root, html_path, &mut out);
    out
}

pub fn stylesheet_hrefs_from(root: &Element) -> Vec<String> {
    let mut out = Vec::new();
    walk_links(root, &mut out);
    out
}

pub fn inline_stylesheets_from(root: &Element) -> Vec<String> {
    let mut out = Vec::new();
    walk_style_tags(root, &mut out);
    out
}

fn walk_imgs(el: &Element, html_path: &str, out: &mut Vec<String>) {
    if el.tag == "img" {
        if let Some(src) = el.attrs.get("src") {
            if let Some(local) = resolve_local(html_path, src) {
                out.push(local);
            }
        }
    }
    for child in &el.children {
        if let Child::Element(e) = child {
            walk_imgs(e, html_path, out);
        }
    }
}

fn walk_links(el: &Element, out: &mut Vec<String>) {
    if el.tag == "link" {
        let rel = el.attrs.get("rel").map(|s| s.to_ascii_lowercase());
        if rel.as_deref() == Some("stylesheet") {
            if let Some(href) = el.attrs.get("href") {
                out.push(href.clone());
            }
        }
    }
    for child in &el.children {
        if let Child::Element(e) = child {
            walk_links(e, out);
        }
    }
}

fn walk_style_tags(el: &Element, out: &mut Vec<String>) {
    if el.tag == "style" {
        out.push(text_of(el));
    }
    for child in &el.children {
        if let Child::Element(e) = child {
            walk_style_tags(e, out);
        }
    }
}

struct MapCtx<'a> {
    html_path: &'a str,
    sheets: &'a RuleIndex,
    media: &'a BTreeMap<String, String>,
    pages: &'a BTreeMap<String, String>,
    warnings: &'a mut Warnings,
    extras: &'a mut BTreeMap<String, Map<String, Value>>,
}

fn map_element(el: &Element, ctx: &mut MapCtx<'_>, depth: usize) -> Option<Node> {
    if depth > MAX_TREE_DEPTH {
        ctx.warnings
            .push(Warning::element(ctx.html_path, "tree too deep"));
        return None;
    }
    let tag = el.tag.as_str();
    if SKIP.contains(&tag) {
        ctx.warnings.push(Warning::element(ctx.html_path, tag));
        return None;
    }
    if tag == "head" || tag == "title" || tag == "html" {
        return None;
    }
    let class = el.attrs.get("class").cloned().unwrap_or_default();
    let id_attr = el.attrs.get("id").cloned().unwrap_or_default();
    let inline = el
        .attrs
        .get("style")
        .map(|s| css::parse_decls(s, ctx.html_path, ctx.warnings))
        .unwrap_or_default();
    let style_map = css::computed(tag, &class, &id_attr, &inline, ctx.sheets);
    let style = style_to_json(&style_map);

    if tag == "img" {
        return map_image(
            el,
            ctx.html_path,
            style,
            ctx.media,
            ctx.warnings,
            ctx.extras,
        );
    }

    let kind = kind_for(el);
    if kind.is_none() && !is_wrapper(tag) {
        ctx.warnings.push(Warning::element(ctx.html_path, tag));
    }
    let kind = kind.unwrap_or_else(|| {
        if has_block_children(el) {
            "container"
        } else {
            "text"
        }
        .into()
    });

    let mut children = Vec::new();
    let mut text_buf = String::new();
    for child in &el.children {
        match child {
            Child::Text(t) => append_text(&mut text_buf, t),
            Child::Element(child_el) => {
                if INLINE.contains(&child_el.tag.as_str()) && child_el.tag != "a" {
                    if child_el.tag == "br" {
                        text_buf.push(' ');
                    } else {
                        append_text(&mut text_buf, &text_of(child_el));
                    }
                    if !["br", "span", "strong", "em", "b", "i"].contains(&child_el.tag.as_str()) {
                        ctx.warnings
                            .push(Warning::element(ctx.html_path, &child_el.tag));
                    }
                } else if let Some(n) = map_element(child_el, ctx, depth + 1) {
                    flush_text(&mut text_buf, &mut children);
                    children.push(n);
                }
            }
        }
    }

    let visible = collapse_ws(&text_buf);
    let id = new_id();
    let mut extra = Map::new();
    let text = match kind.as_str() {
        "heading" => {
            extra.insert("level".into(), json!(heading_level(tag)));
            Some(visible)
        }
        "text" => {
            if visible.is_empty() && children.is_empty() {
                return None;
            }
            Some(visible)
        }
        "button" | "link" => {
            extra.insert(
                "href".into(),
                json!(imported_href(
                    ctx.html_path,
                    el.attrs.get("href"),
                    ctx.pages,
                    ctx.warnings
                )),
            );
            Some(if visible.is_empty() {
                "Link".into()
            } else {
                visible
            })
        }
        _ => {
            if !visible.is_empty() {
                let mut buf = visible;
                flush_text(&mut buf, &mut children);
            }
            None
        }
    };

    if !extra.is_empty() {
        ctx.extras.insert(id.clone(), extra);
    }
    Some(Node {
        id,
        kind,
        style,
        text,
        binding: None,
        children,
    })
}

fn map_image(
    el: &Element,
    html_path: &str,
    style: Map<String, Value>,
    media: &BTreeMap<String, String>,
    warnings: &mut Warnings,
    extras: &mut BTreeMap<String, Map<String, Value>>,
) -> Option<Node> {
    let src = el.attrs.get("src").cloned().unwrap_or_default();
    let alt = el.attrs.get("alt").cloned().unwrap_or_default();
    let id = new_id();
    let mut extra = Map::new();
    extra.insert("alt".into(), json!(alt));
    if src.trim().is_empty() {
        warnings.push(Warning::asset(html_path, "missing src"));
        return None;
    }
    if is_remote(&src) {
        if let Some(safe) = safe_remote_img(&src) {
            extra.insert("src".into(), json!(safe));
            extras.insert(id.clone(), extra);
            return Some(Node {
                id,
                kind: "image".into(),
                style,
                text: None,
                binding: None,
                children: vec![],
            });
        }
        warnings.push(Warning::remote(html_path, format!("{src} (skipped)")));
        return None;
    }
    let text = if let Some(local) = resolve_local(html_path, &src) {
        match media.get(&local) {
            Some(url) => {
                extra.insert("src".into(), json!(url));
                Some(url.clone())
            }
            None => {
                warnings.push(Warning::asset(html_path, local));
                return None;
            }
        }
    } else {
        warnings.push(Warning::asset(html_path, src));
        return None;
    };
    extras.insert(id.clone(), extra);
    Some(Node {
        id,
        kind: "image".into(),
        style,
        text,
        binding: None,
        children: vec![],
    })
}

fn kind_for(el: &Element) -> Option<String> {
    match el.tag.as_str() {
        "section" | "header" | "footer" | "main" | "article" | "nav" | "aside" => {
            Some("section".into())
        }
        "div" | "ul" | "ol" | "li" | "figure" | "blockquote" | "table" | "thead" | "tbody"
        | "tr" | "td" | "th" | "form" => Some("container".into()),
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => Some("heading".into()),
        "p" | "figcaption" | "label" | "pre" => Some("text".into()),
        "img" => Some("image".into()),
        "button" => Some("button".into()),
        "a" => {
            let class = el.attrs.get("class").cloned().unwrap_or_default();
            if class.split_whitespace().any(|c| {
                let c = c.to_ascii_lowercase();
                c.contains("btn") || c.contains("button")
            }) {
                Some("button".into())
            } else {
                Some("link".into())
            }
        }
        _ => None,
    }
}

fn is_wrapper(tag: &str) -> bool {
    matches!(tag, "body" | "html" | "#root")
}

fn heading_level(tag: &str) -> u8 {
    match tag {
        "h1" => 1,
        "h2" => 2,
        _ => 3,
    }
}

fn has_block_children(el: &Element) -> bool {
    el.children.iter().any(|c| match c {
        Child::Element(e) => !INLINE.contains(&e.tag.as_str()),
        Child::Text(_) => false,
    })
}

fn style_to_json(style: &BTreeMap<String, String>) -> Map<String, Value> {
    style
        .iter()
        .map(|(k, v)| (k.clone(), Value::String(v.clone())))
        .collect()
}

fn flush_text(buf: &mut String, children: &mut Vec<Node>) {
    let t = collapse_ws(buf);
    buf.clear();
    if t.is_empty() {
        return;
    }
    children.push(Node {
        id: new_id(),
        kind: "text".into(),
        style: Map::new(),
        text: Some(t),
        binding: None,
        children: vec![],
    });
}

fn append_text(buf: &mut String, t: &str) {
    buf.push_str(t);
}

fn collapse_ws(s: &str) -> String {
    let t: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    t
}

fn text_of(el: &Element) -> String {
    let mut s = String::new();
    for child in &el.children {
        match child {
            Child::Text(t) => s.push_str(t),
            Child::Element(e) => {
                if e.tag == "br" {
                    s.push(' ');
                } else {
                    s.push_str(&text_of(e));
                }
            }
        }
    }
    collapse_ws(&s)
}

fn find_title(el: &Element) -> Option<String> {
    if el.tag == "title" {
        let t = text_of(el);
        if !t.is_empty() {
            return Some(t.chars().take(120).collect());
        }
    }
    for child in &el.children {
        if let Child::Element(e) = child {
            if let Some(t) = find_title(e) {
                return Some(t);
            }
        }
    }
    None
}

fn find_tag<'a>(el: &'a Element, tag: &str) -> Option<&'a Element> {
    if el.tag == tag {
        return Some(el);
    }
    for child in &el.children {
        if let Child::Element(e) = child {
            if let Some(found) = find_tag(e, tag) {
                return Some(found);
            }
        }
    }
    None
}

fn title_from_path(path: &str) -> String {
    let stem = path
        .rsplit('/')
        .next()
        .unwrap_or(path)
        .trim_end_matches(".html")
        .trim_end_matches(".htm");
    if stem.is_empty() || stem == "index" {
        "Home".into()
    } else {
        let mut cs = stem.chars();
        match cs.next() {
            Some(c) => format!("{}{}", c.to_uppercase(), cs.as_str()),
            None => "Page".into(),
        }
    }
}

pub fn resolve_local(html_path: &str, src: &str) -> Option<String> {
    let src = src.split(['?', '#']).next().unwrap_or(src).trim();
    if src.is_empty() || is_remote(src) || src.starts_with("data:") {
        return None;
    }
    let src = src.replace('\\', "/");
    if src.starts_with('/') {
        return Some(src.trim_start_matches('/').to_ascii_lowercase());
    }
    let dir = html_path.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
    let mut parts: Vec<&str> = if dir.is_empty() {
        Vec::new()
    } else {
        dir.split('/').collect()
    };
    for part in src.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            parts.pop();
        } else {
            parts.push(part);
        }
    }
    Some(parts.join("/").to_ascii_lowercase())
}

pub fn is_remote(src: &str) -> bool {
    let s = src.trim();
    let lower = s.to_ascii_lowercase();
    lower.starts_with("https://")
        || lower.starts_with("http://")
        || lower.starts_with("//")
        || lower.starts_with("data:")
}

/// http(s) image URLs the editor and renderer already allow. Protocol-relative,
/// `data:`, and other schemes are skipped (never fetched).
pub fn safe_remote_img(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.len() > 2048 {
        return None;
    }
    let lower = t.to_ascii_lowercase();
    if lower.starts_with("https://") || lower.starts_with("http://") {
        return Some(t.into());
    }
    None
}

pub fn safe_href(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.is_empty() || dangerous_href(t) || !looks_like_href(t) {
        return None;
    }
    Some(t.into())
}

fn dangerous_href(raw: &str) -> bool {
    let lower = raw.trim().to_ascii_lowercase();
    lower.starts_with("javascript:")
        || lower.starts_with("data:")
        || lower.starts_with("file:")
        || lower.starts_with("vbscript:")
}

/// Map an imported `href` onto a GessoCMS page slug, or a still-safe URL.
/// Relative links that do not match a page in the zip become `#` and a warning.
fn imported_href(
    html_path: &str,
    raw: Option<&String>,
    pages: &BTreeMap<String, String>,
    warnings: &mut Warnings,
) -> String {
    let Some(raw) = raw.map(|s| s.trim()).filter(|s| !s.is_empty()) else {
        return "#".into();
    };
    if dangerous_href(raw) {
        warnings.push(Warning::link(html_path, raw));
        return "#".into();
    }
    if let Some(mapped) = map_imported_page_href(html_path, raw, pages) {
        return mapped;
    }
    if let Some(safe) = safe_href(raw) {
        return safe;
    }
    if is_remote(raw) {
        warnings.push(Warning::remote(html_path, format!("{raw} (not fetched)")));
    } else {
        warnings.push(Warning::link(html_path, raw));
    }
    "#".into()
}

fn map_imported_page_href(
    html_path: &str,
    href: &str,
    pages: &BTreeMap<String, String>,
) -> Option<String> {
    let (path, suffix) = split_href_suffix(href);
    if path.is_empty() {
        return None;
    }
    let local = resolve_local(html_path, path)?;
    let slug = lookup_imported_slug(&local, pages)?;
    Some(format!("{}{suffix}", slug_href(slug)))
}

fn split_href_suffix(href: &str) -> (&str, &str) {
    match href.find(['?', '#']) {
        Some(i) => (&href[..i], &href[i..]),
        None => (href, ""),
    }
}

fn lookup_imported_slug<'a>(local: &str, pages: &'a BTreeMap<String, String>) -> Option<&'a str> {
    if let Some(slug) = pages.get(local) {
        return Some(slug.as_str());
    }
    if local.ends_with(".html") || local.ends_with(".htm") {
        return None;
    }
    let html = format!("{local}.html");
    if let Some(slug) = pages.get(&html) {
        return Some(slug.as_str());
    }
    let htm = format!("{local}.htm");
    if let Some(slug) = pages.get(&htm) {
        return Some(slug.as_str());
    }
    let index = if local.ends_with('/') {
        format!("{local}index.html")
    } else {
        format!("{local}/index.html")
    };
    pages.get(&index).map(String::as_str)
}

fn slug_href(slug: &str) -> String {
    if slug.is_empty() {
        "/".into()
    } else {
        format!("/{slug}/")
    }
}

fn parse_fragment(
    bytes: &[u8],
    src: &str,
    i: &mut usize,
    until: Option<&str>,
    lim: &mut ParseLimits,
) -> Vec<Child> {
    let mut out = Vec::new();
    while *i < bytes.len() {
        if lim.nodes >= MAX_PARSE_NODES {
            *i = bytes.len();
            return out;
        }
        if bytes[*i] == b'<' {
            if *i + 1 < bytes.len() && bytes[*i + 1] == b'/' {
                let (name, next) = read_end_tag(bytes, *i);
                *i = next;
                if until.is_some_and(|u| name.eq_ignore_ascii_case(u)) {
                    return out;
                }
                continue;
            }
            if starts_with_ci(&bytes[*i..], b"<!--") {
                skip_until(bytes, i, b"-->");
                continue;
            }
            if starts_with_ci(&bytes[*i..], b"<!doctype") || starts_with_ci(&bytes[*i..], b"<?") {
                skip_until(bytes, i, b">");
                continue;
            }
            if let Some((el, next)) = read_start(bytes, src, *i, lim) {
                *i = next;
                out.push(Child::Element(el));
                continue;
            }
            *i += 1;
            continue;
        }
        let start = *i;
        while *i < bytes.len() && bytes[*i] != b'<' {
            *i += 1;
        }
        if let Some(slice) = src.get(start..*i) {
            let decoded = decode_entities(slice);
            if !decoded.is_empty() {
                out.push(Child::Text(decoded));
            }
        }
    }
    out
}

fn read_start(
    bytes: &[u8],
    src: &str,
    mut i: usize,
    lim: &mut ParseLimits,
) -> Option<(Element, usize)> {
    if i >= bytes.len() || bytes[i] != b'<' {
        return None;
    }
    i += 1;
    let name_start = i;
    while i < bytes.len() && is_name_byte(bytes[i]) {
        i += 1;
    }
    if i == name_start {
        return None;
    }
    let tag = src.get(name_start..i)?.to_ascii_lowercase();
    let mut attrs = BTreeMap::new();
    loop {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            return None;
        }
        if bytes[i] == b'>' {
            i += 1;
            break;
        }
        if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'>' {
            i += 2;
            lim.nodes = lim.nodes.saturating_add(1);
            return Some((
                Element {
                    tag,
                    attrs,
                    children: vec![],
                },
                i,
            ));
        }
        let (key, val, next) = read_attr(bytes, src, i)?;
        i = next;
        attrs.insert(key, val);
    }
    lim.nodes = lim.nodes.saturating_add(1);
    let children = if VOID.contains(&tag.as_str()) {
        vec![]
    } else if tag == "script" || tag == "style" || tag == "noscript" {
        let (text, next) = raw_until(bytes, src, i, &tag);
        i = next;
        if text.is_empty() {
            vec![]
        } else {
            vec![Child::Text(text)]
        }
    } else if lim.depth >= MAX_TREE_DEPTH || lim.nodes >= MAX_PARSE_NODES {
        // Flatten overflow as siblings in the caller; do not nest further.
        vec![]
    } else {
        lim.depth += 1;
        let kids = parse_fragment(bytes, src, &mut i, Some(&tag), lim);
        lim.depth -= 1;
        kids
    };
    Some((
        Element {
            tag,
            attrs,
            children,
        },
        i,
    ))
}

fn read_end_tag(bytes: &[u8], mut i: usize) -> (String, usize) {
    i += 2;
    let start = i;
    while i < bytes.len() && is_name_byte(bytes[i]) {
        i += 1;
    }
    let name = String::from_utf8_lossy(&bytes[start..i]).to_ascii_lowercase();
    skip_until(bytes, &mut i, b">");
    (name, i)
}

fn read_attr(bytes: &[u8], src: &str, mut i: usize) -> Option<(String, String, usize)> {
    let start = i;
    while i < bytes.len() && is_name_byte(bytes[i]) {
        i += 1;
    }
    if i == start {
        return None;
    }
    let key = src.get(start..i)?.to_ascii_lowercase();
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    if i >= bytes.len() || bytes[i] != b'=' {
        return Some((key, String::new(), i));
    }
    i += 1;
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    if i >= bytes.len() {
        return Some((key, String::new(), i));
    }
    let val = if bytes[i] == b'"' || bytes[i] == b'\'' {
        let q = bytes[i];
        i += 1;
        let vs = i;
        while i < bytes.len() && bytes[i] != q {
            i += 1;
        }
        let v = src.get(vs..i).unwrap_or("").to_owned();
        if i < bytes.len() {
            i += 1;
        }
        decode_entities(&v)
    } else {
        let vs = i;
        // Stop at `<` too, or every later `<` rescans to the end (quadratic).
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() && !matches!(bytes[i], b'>' | b'<')
        {
            i += 1;
        }
        decode_entities(src.get(vs..i).unwrap_or(""))
    };
    Some((key, val, i))
}

fn raw_until(bytes: &[u8], src: &str, i: usize, tag: &str) -> (String, usize) {
    let close = format!("</{tag}");
    let close_b = close.as_bytes();
    let mut j = i;
    while j + close_b.len() <= bytes.len() {
        if starts_with_ci(&bytes[j..], close_b) {
            let text = src.get(i..j).unwrap_or("").to_owned();
            j += close_b.len();
            skip_until(bytes, &mut j, b">");
            return (text, j);
        }
        j += 1;
    }
    (src.get(i..).unwrap_or("").to_owned(), bytes.len())
}

fn skip_until(bytes: &[u8], i: &mut usize, needle: &[u8]) {
    while *i + needle.len() <= bytes.len() {
        if &bytes[*i..*i + needle.len()] == needle {
            *i += needle.len();
            return;
        }
        *i += 1;
    }
    *i = bytes.len();
}

fn starts_with_ci(bytes: &[u8], prefix: &[u8]) -> bool {
    bytes.len() >= prefix.len()
        && bytes[..prefix.len()]
            .iter()
            .zip(prefix)
            .all(|(a, b)| a.eq_ignore_ascii_case(b))
}

fn is_name_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-' || b == b':'
}

fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let (repl, n) = if rest.starts_with("&amp;") {
            ("&", 5)
        } else if rest.starts_with("&lt;") {
            ("<", 4)
        } else if rest.starts_with("&gt;") {
            (">", 4)
        } else if rest.starts_with("&quot;") {
            ("\"", 6)
        } else if rest.starts_with("&nbsp;") {
            (" ", 6)
        } else if rest.starts_with("&#39;") || rest.starts_with("&apos;") {
            ("'", if rest.starts_with("&#39;") { 5 } else { 6 })
        } else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        out.push_str(repl);
        rest = &rest[n..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_heading_and_reports_iframe() {
        let html = r#"<html><head><title>Home</title></head><body>
            <h1>Imported welcome</h1>
            <p>Hello</p>
            <iframe src="https://example.com"></iframe>
            </body></html>"#;
        let mut w = Warnings::default();
        let page = map_page(
            "index.html",
            html,
            &RuleIndex::default(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            &mut w,
        );
        assert_eq!(page.title, "Home");
        fn find_kind(n: &Node, kind: &str) -> bool {
            n.kind == kind || n.children.iter().any(|c| find_kind(c, kind))
        }
        assert!(find_kind(&page.tree, "heading"));
        assert!(w.iter().any(|x| x.detail == "iframe"));
    }

    fn tree_depth(el: &Element) -> usize {
        1 + el
            .children
            .iter()
            .filter_map(|c| match c {
                Child::Element(e) => Some(tree_depth(e)),
                Child::Text(_) => None,
            })
            .max()
            .unwrap_or(0)
    }

    fn count_elements(el: &Element) -> usize {
        1 + el
            .children
            .iter()
            .map(|c| match c {
                Child::Element(e) => count_elements(e),
                Child::Text(_) => 0,
            })
            .sum::<usize>()
    }

    #[test]
    fn deeply_nested_html_does_not_overflow() {
        let html = "<div>".repeat(200_000);
        let root = parse_document(&html);
        assert!(tree_depth(&root) <= MAX_TREE_DEPTH + 2);
        assert!(count_elements(&root) <= MAX_PARSE_NODES + 2);
    }

    #[test]
    fn raw_until_is_linear_in_script_tags() {
        let mut html = String::new();
        for _ in 0..2_000 {
            html.push_str("<script></script>");
        }
        html.push_str("<p>ok</p>");
        let root = parse_document(&html);
        assert!(count_elements(&root) < 3_000);
    }

    #[test]
    fn unterminated_tags_parse_in_linear_time() {
        // Each `<` used to rescan to the end of the file: quadratic.
        for unit in ["<a x=", "<a x='", "<a x=\"", "<a x=' y=\"", "<a x=\"<b y='"] {
            let html = unit.repeat(256 * 1024 / unit.len());
            let start = std::time::Instant::now();
            parse_document(&html);
            let took = start.elapsed();
            assert!(took < std::time::Duration::from_secs(2), "{unit}: {took:?}");
        }
    }

    #[test]
    fn safe_href_rejects_backslash_protocol_relative() {
        assert_eq!(safe_href("/about/").as_deref(), Some("/about/"));
        assert!(safe_href("/\\evil.example/").is_none());
        assert!(safe_href("/\\evil.example/x").is_none());
    }

    #[test]
    fn resolve_local_joins_relative_paths() {
        assert_eq!(
            resolve_local("about/index.html", "../images/a.png").as_deref(),
            Some("images/a.png")
        );
        assert!(resolve_local("index.html", "https://x/a.png").is_none());
    }

    fn find_node<'a>(n: &'a Node, kind: &str) -> Option<&'a Node> {
        if n.kind == kind {
            return Some(n);
        }
        n.children.iter().find_map(|c| find_node(c, kind))
    }

    #[test]
    fn keeps_http_remote_image_src() {
        let html =
            r#"<html><body><img src="https://cdn.example/logo.png" alt="Logo"></body></html>"#;
        let mut w = Warnings::default();
        let page = map_page(
            "index.html",
            html,
            &RuleIndex::default(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            &mut w,
        );
        let img = find_node(&page.tree, "image").expect("image node");
        let extra = page.extras.get(&img.id).expect("image extras");
        assert_eq!(
            extra.get("src").and_then(Value::as_str),
            Some("https://cdn.example/logo.png")
        );
        assert!(w.iter().all(|x| !x.detail.contains("skipped")));
    }

    #[test]
    fn skips_disallowed_remote_images() {
        let html = r#"<html><body>
            <img src="//evil.example/x.png" alt="x">
            <img src="javascript:alert(1)" alt="x">
            <img src="" alt="x">
            </body></html>"#;
        let mut w = Warnings::default();
        let page = map_page(
            "index.html",
            html,
            &RuleIndex::default(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            &mut w,
        );
        assert!(find_node(&page.tree, "image").is_none());
        assert!(w
            .iter()
            .any(|x| x.detail.contains("skipped") || x.detail == "missing src"));
    }

    #[test]
    fn relative_links_to_imported_pages_become_slugs() {
        let html = r#"<html><body>
            <a href="contact.html">Contact us</a>
            <a href="contact.html#team">Team</a>
            <a href="missing.html">Gone</a>
            <a href="javascript:alert(1)">XSS</a>
            </body></html>"#;
        let mut pages = BTreeMap::new();
        pages.insert("services.html".into(), "services".into());
        pages.insert("contact.html".into(), "contact".into());
        let mut w = Warnings::default();
        let page = map_page(
            "services.html",
            html,
            &RuleIndex::default(),
            &BTreeMap::new(),
            &pages,
            &mut w,
        );
        let mut hrefs = Vec::new();
        fn collect(n: &Node, extras: &BTreeMap<String, Map<String, Value>>, out: &mut Vec<String>) {
            if n.kind == "link" {
                if let Some(h) = extras
                    .get(&n.id)
                    .and_then(|p| p.get("href"))
                    .and_then(Value::as_str)
                {
                    out.push(h.to_owned());
                }
            }
            for c in &n.children {
                collect(c, extras, out);
            }
        }
        collect(&page.tree, &page.extras, &mut hrefs);
        assert_eq!(hrefs, ["/contact/", "/contact/#team", "#", "#"]);
        use crate::import::report::WarningKind;
        assert!(w
            .iter()
            .any(|x| x.kind == WarningKind::Link && x.detail == "missing.html"));
        assert!(w
            .iter()
            .any(|x| x.kind == WarningKind::Link && x.detail.contains("javascript:")));
    }
}
