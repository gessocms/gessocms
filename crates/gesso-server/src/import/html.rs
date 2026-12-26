//! HTML tokenizer and mapping onto Gesso node kinds.

use super::css::{self, RuleIndex};
use super::looks::Looks;
use super::report::{Warning, Warnings};
use super::values;
use super::{entities, utilities};
use gesso_core::changes::looks_like_href;
use gesso_core::content::address::percent_decode;
use gesso_core::content::{new_id, Node, MAX_TREE_DEPTH, MAX_TREE_NODES};
use gesso_core::css::sanitize_css;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

const MAX_PARSE_NODES: usize = MAX_TREE_NODES * 2;

const INLINE: &[&str] = &[
    "a", "abbr", "acronym", "b", "bdi", "bdo", "big", "br", "cite", "code", "data", "del", "dfn",
    "em", "font", "i", "ins", "kbd", "mark", "q", "s", "samp", "small", "span", "strike", "strong",
    "sub", "sup", "time", "tt", "u", "var", "wbr",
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
    /// Nothing is written on it until a script runs.
    pub is_blank: bool,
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
    let looks = Looks::new(root, sheets, html_path, warnings);
    let mut extras = BTreeMap::new();
    let mut mapped = Vec::new();
    let from = looks.place(body);
    let mut ctx = MapCtx {
        html_path,
        looks: &looks,
        from: None,
        media,
        pages,
        warnings,
        extras: &mut extras,
    };
    let mut style = ctx.style(from, "div");
    // The body gives these to the window, not to what is in it.
    style.retain(|key, _| {
        !["margin", "overflow", "display"]
            .iter()
            .any(|p| key.contains(p))
    });
    if style.contains_key("background-color") || style.contains_key("background-image") {
        style.insert("min-height".into(), json!("100vh"));
    }
    ctx.from = from;
    mapped.extend(map_flow(&body.children, Role::Flow, &mut ctx, 0));
    let is_blank = !has_content(body) && find_tag(root, "script").is_some();
    let tree = if mapped.len() == 1 && mapped[0].kind == "section" && style.is_empty() {
        mapped.pop().unwrap()
    } else {
        Node {
            id: new_id(),
            kind: "section".into(),
            style,
            text: None,
            binding: None,
            children: mapped,
        }
    };
    MappedPage {
        title,
        tree,
        extras,
        is_blank,
    }
}

/// What the page says about itself for search engines.
pub fn description(el: &Element) -> Option<String> {
    let is_named = |a: &str| {
        el.attrs
            .get(a)
            .is_some_and(|v| v.eq_ignore_ascii_case("description"))
    };
    if el.tag == "meta" && is_named("name") {
        return el.attrs.get("content").cloned();
    }
    el.children.iter().find_map(|child| match child {
        Child::Element(e) => description(e),
        Child::Text(_) => None,
    })
}

/// The first feed a page names for readers.
pub fn feed_link(el: &Element) -> Option<String> {
    let attr = |name: &str| el.attrs.get(name).map(|v| v.trim().to_ascii_lowercase());
    let is_feed = el.tag == "link"
        && attr("rel").is_some_and(|rel| rel.split_whitespace().any(|r| r == "alternate"))
        && matches!(
            attr("type").as_deref(),
            Some("application/rss+xml" | "application/atom+xml")
        );
    if is_feed {
        return el.attrs.get("href").cloned();
    }
    el.children.iter().find_map(|child| match child {
        Child::Element(e) => feed_link(e),
        Child::Text(_) => None,
    })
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
    // Written by a script while the page loads, before what stands on it.
    out.extend(utilities::written(root));
    walk_style_tags(root, &mut out);
    out
}

fn walk_imgs(el: &Element, html_path: &str, out: &mut Vec<String>) {
    match el.tag.as_str() {
        "style" => out.extend(css::pictures(&raw_text(el), html_path)),
        "video" => out.extend(video_src(el).and_then(|src| resolve_local(html_path, src))),
        _ => {}
    }
    if let Some(style) = el.attrs.get("style") {
        out.extend(css::pictures(style, html_path));
    }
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
    // Other types are source for a program that makes the style.
    let is_css = |t: &String| t.trim().is_empty() || t.trim().eq_ignore_ascii_case("text/css");
    if el.tag == "style" && el.attrs.get("type").is_none_or(is_css) {
        out.push(raw_text(el));
    }
    for child in &el.children {
        if let Child::Element(e) = child {
            walk_style_tags(e, out);
        }
    }
}

struct MapCtx<'a> {
    html_path: &'a str,
    looks: &'a Looks<'a>,
    /// The element whose block the next ones go into.
    from: Option<usize>,
    media: &'a BTreeMap<String, String>,
    pages: &'a BTreeMap<String, String>,
    warnings: &'a mut Warnings,
    extras: &'a mut BTreeMap<String, Map<String, Value>>,
}

impl MapCtx<'_> {
    /// See [`Looks::style`]. `at` is `None` for loose text.
    fn style(&mut self, at: Option<usize>, target: &str) -> Map<String, Value> {
        let (path, warnings) = (self.html_path, &mut *self.warnings);
        let mut warn = |detail| warnings.push(Warning::css(path, detail));
        self.looks.style(at, target, self.from, &mut warn)
    }

    /// The children of `el`, which go into the block of `at`.
    fn inside(
        &mut self,
        children: &[Child],
        at: Option<usize>,
        role: Role,
        depth: usize,
    ) -> Vec<Node> {
        let before = self.from;
        self.from = at.or(before);
        let nodes = map_flow(children, role, self, depth);
        self.from = before;
        nodes
    }

    fn lost(&mut self, tag: &str) {
        self.warnings.push(Warning::element(self.html_path, tag));
    }

    fn unseen(&mut self, el: &Element) {
        let words: String = text_of(el).chars().take(60).collect();
        if !words.is_empty() {
            self.warnings.push(Warning::script(self.html_path, words));
        }
    }

    fn say(&mut self, node: &Node, props: Value) {
        if let Value::Object(props) = props {
            let known = self.extras.entry(node.id.clone()).or_default();
            known.extend(props);
        }
    }
}

fn node(kind: &str, style: Map<String, Value>, children: Vec<Node>) -> Node {
    Node {
        id: new_id(),
        kind: kind.into(),
        style,
        text: None,
        binding: None,
        children,
    }
}

fn elements(el: &Element) -> impl Iterator<Item = &Element> {
    el.children.iter().filter_map(|c| match c {
        Child::Element(e) => Some(e),
        Child::Text(_) => None,
    })
}

fn holds(el: &Element, is: &dyn Fn(&Element) -> bool) -> bool {
    elements(el).any(|e| is(e) || holds(e, is))
}

fn is_field(el: &Element) -> bool {
    let is_typed = |t: &String| !matches!(t.as_str(), "hidden" | "submit" | "button");
    match el.tag.as_str() {
        "textarea" | "select" => true,
        "input" => el.attrs.get("type").is_none_or(is_typed),
        _ => false,
    }
}

fn map_element(el: &Element, ctx: &mut MapCtx<'_>, depth: usize) -> Option<Node> {
    if depth > MAX_TREE_DEPTH {
        ctx.lost("tree too deep");
        return None;
    }
    let tag = el.tag.as_str();
    let looks = ctx.looks;
    let at = looks.place(el);
    if let Some(at) = at {
        if looks.is_closed(at) {
            ctx.unseen(el);
            return None;
        }
        // A curtain that a script takes away, or a dot that follows the mouse.
        if looks.get(at, 0, "position") == "fixed" && !has_content(el) {
            return None;
        }
    }
    if let Some(special) = map_special(el, at, ctx, depth) {
        return special;
    }
    if SKIP.contains(&tag) {
        ctx.lost(tag);
        return None;
    }
    if tag == "head" || tag == "title" || tag == "html" {
        return None;
    }
    if tag == "img" {
        let style = ctx.style(at, "img");
        return map_image(
            el,
            ctx.html_path,
            style,
            ctx.media,
            ctx.warnings,
            ctx.extras,
        );
    }

    let kind = kind_of(el, ctx);
    if kind.is_none() && !is_wrapper(tag) && !INLINE.contains(&tag) {
        ctx.lost(tag);
    }
    let kind = kind.unwrap_or_else(|| {
        if has_block_children(el) {
            "container"
        } else {
            "text"
        }
        .into()
    });

    if matches!(kind.as_str(), "text" | "heading") {
        let role = match kind.as_str() {
            "heading" => Role::Heading(heading_level(tag)),
            _ => Role::Paragraph,
        };
        let mut nodes = if tag == "pre" {
            code_block(el, ctx).into_iter().collect()
        } else if let Some(number) = counted(el) {
            let number = [Child::Text(number.to_owned())];
            ctx.inside(&number, at, role, depth)
        } else {
            ctx.inside(&el.children, at, role, depth)
        };
        // One run of text is the element itself. Anything else keeps its order
        // inside a container that carries the element's style.
        if nodes.len() == 1 && nodes[0].children.is_empty() && nodes[0].kind == kind {
            let mut node = nodes.remove(0);
            let target = match kind.as_str() {
                "heading" => tag,
                _ => published_as(&node, ctx),
            };
            // All of its words may stand in another element with a look.
            let words = std::mem::take(&mut node.style);
            node.style = ctx.style(at, target);
            let words = words.into_iter().filter(|(key, _)| is_of_words(key));
            node.style.extend(words);
            return Some(node);
        }
        if nodes.is_empty() && !at.is_some_and(|at| is_drawn(at, looks)) {
            return None;
        }
        let style = ctx.style(at, "div");
        return Some(settled(node("container", style, nodes), el, at, ctx));
    }

    if matches!(kind.as_str(), "button" | "link") {
        let words = text_of(el);
        let spoken = el.attrs.get("aria-label").or_else(|| el.attrs.get("title"));
        let spoken = spoken.map(|s| collapse_ws(s)).filter(|s| !s.is_empty());
        let is_plain = |c: &Child| match c {
            Child::Element(e) => is_icon(e) || is_inline(c, Role::Heading(0), ctx),
            Child::Text(_) => true,
        };
        let within = match words.is_empty() {
            true => Vec::new(),
            false => wrapped(el),
        };
        let inner = within.last().copied().unwrap_or(el);
        if inner.children.iter().all(is_plain) {
            if words.is_empty() && tag == "button" && at.is_some() {
                // Without its script it does nothing, and says nothing either.
                let name = spoken.unwrap_or_else(|| "button".into());
                ctx.warnings.push(Warning::script(ctx.html_path, name));
                return None;
            }
            let href = imported_href(el.attrs.get("href"), ctx);
            let icon = elements(el)
                .find_map(icon_name)
                .filter(|_| words.is_empty());
            let mut style = ctx.style(at, "a");
            let before = ctx.from;
            ctx.from = at.or(before);
            for at in within.into_iter().filter_map(|e| looks.place(e)) {
                let words = ctx.style(Some(at), "div");
                style.extend(words.into_iter().filter(|(key, _)| is_of_words(key)));
                ctx.from = Some(at);
            }
            ctx.from = before;
            if let Some(icon) = icon {
                let node = node("icon", as_icon(style, el, at, ctx), Vec::new());
                let text = spoken.unwrap_or_default();
                ctx.say(&node, json!({ "icon": icon, "href": href, "text": text }));
                return Some(node);
            }
            let mut node = node(&kind, style, Vec::new());
            let label = [Some(words), spoken].into_iter().flatten();
            let label = label.into_iter().find(|l| !l.is_empty());
            node.text = Some(label.unwrap_or_else(|| "Link".into()));
            ctx.say(&node, json!({ "href": href }));
            return Some(node);
        }
    }
    let mut out = node(
        &kind,
        ctx.style(
            at,
            if kind == "link" || kind == "button" {
                "a"
            } else {
                "div"
            },
        ),
        Vec::new(),
    );
    if matches!(kind.as_str(), "button" | "link") {
        let href = imported_href(el.attrs.get("href"), ctx);
        // A button only holds words. An empty label says that the blocks inside
        // are what there is to read; its address would stand before them.
        out.kind = "link".into();
        ctx.say(&out, json!({ "href": href, "label": "" }));
    }
    out.children = match fold(el, ctx, depth) {
        Some((words, answer)) => {
            out.kind = "accordion".into();
            out.style = ctx.style(at, "fold");
            out.text = Some(words);
            answer
        }
        None => ctx.inside(&el.children, at, Role::Flow, depth),
    };
    if !matches!(kind.as_str(), "section" | "container") {
        return Some(out);
    }
    Some(settled(out, el, at, ctx))
}

/// The elements around the words of `el`, from the outside in: some builders put
/// the words of a button into blocks of their own.
fn wrapped(el: &Element) -> Vec<&Element> {
    let mut out = Vec::new();
    let mut inner = el;
    loop {
        let is_blank = |c: &&Child| matches!(c, Child::Text(t) if t.trim().is_empty());
        let mut parts = inner.children.iter().filter(|c| !is_blank(c));
        match (parts.next(), parts.next()) {
            (Some(Child::Element(only)), None) if !is_icon(only) => {
                out.push(only);
                inner = only;
            }
            _ => return out,
        }
    }
}

/// Whether a style is about letters, and not about the box they stand in.
fn is_of_words(key: &str) -> bool {
    let name = key.rsplit(':').next().unwrap_or(key);
    name == "color"
        || ["font", "letter", "line", "text-"]
            .iter()
            .any(|p| name.starts_with(p))
}

/// Finishes a box: its picture behind everything, its name for links, and
/// nothing at all where it only wraps another box.
fn settled(mut out: Node, el: &Element, at: Option<usize>, ctx: &mut MapCtx<'_>) -> Node {
    if let Some(at) = at {
        let mut layers = behind(at, ctx);
        if !layers.is_empty() {
            let is_static = ctx.looks.get(at, 0, "position") == "static";
            if is_static {
                out.style.insert("position".into(), json!("relative"));
            }
            out.style.entry("z-index").or_insert(json!("0"));
            if out.style.contains_key("border-radius") {
                out.style.insert("overflow".into(), json!("hidden"));
            }
            out.style.retain(|key, _| !key.contains("background-image"));
            layers.append(&mut out.children);
            out.children = layers;
        }
    }
    out.style.retain(|key, _| {
        !key.contains("background-")
            || key.ends_with("color")
            || key.ends_with("image")
            || !out.children.first().is_some_and(is_behind)
    });
    let name = el.attrs.get("id").and_then(|id| anchor(id));
    if let Some(name) = name.filter(|n| !matches!(n.as_str(), "root" | "app" | "next")) {
        ctx.say(&out, json!({ "anchor": name }));
        return out;
    }
    let is_box = |n: &Node| matches!(n.kind.as_str(), "section" | "container");
    let lined_up = ctx.from.is_some_and(|f| ctx.looks.lines_up(f));
    let only = out.children.len() == 1 && out.style.is_empty() && out.kind == "container";
    if at.is_some() && only && !lined_up && is_box(&out.children[0]) {
        if let Some(child) = out.children.pop() {
            return child;
        }
    }
    out
}

fn is_behind(node: &Node) -> bool {
    node.style.get("z-index").is_some_and(|z| z == "-1")
}

/// Pictures that a stylesheet puts behind a box, as blocks below what is in it.
fn behind(at: usize, ctx: &mut MapCtx<'_>) -> Vec<Node> {
    let looks = ctx.looks;
    let image = looks.get(at, 0, "background-image");
    if !image.contains("url(") {
        return Vec::new();
    }
    let size = looks.get(at, 0, "background-size");
    let repeats = looks.get(at, 0, "background-repeat").starts_with("repeat");
    if repeats && size == "auto" {
        ctx.lost("pattern in the background");
        return Vec::new();
    }
    let place = json!({
        "position": "absolute", "top": "0", "left": "0",
        "width": "100%", "height": "100%", "z-index": "-1",
    });
    let place = place.as_object().cloned().unwrap_or_default();
    let mut out = Vec::new();
    // The first layer is on top of the others.
    for layer in super::color::split(image, ',').into_iter().rev() {
        let layer = layer.trim();
        let mut style = place.clone();
        let Some(url) = layer.strip_prefix("url(") else {
            let Some(value) = sanitize_css("background-image", layer) else {
                continue;
            };
            style.insert("background-image".into(), json!(value));
            out.push(node("container", style, Vec::new()));
            continue;
        };
        let src = url.trim_end_matches(')').trim_matches('"');
        let known = match src.strip_prefix('/').filter(|_| !src.starts_with("//")) {
            Some(local) => ctx.media.get(local).cloned(),
            None => safe_remote_img(src),
        };
        let Some(known) = known else {
            ctx.warnings.push(Warning::asset(ctx.html_path, src));
            continue;
        };
        let fit = if size == "contain" {
            "contain"
        } else {
            "cover"
        };
        style.insert("object-fit".into(), json!(fit));
        style.insert("max-width".into(), json!("none"));
        let position = looks.get(at, 0, "background-position");
        if !matches!(position, "0% 0%" | "center" | "center center" | "50% 50%") {
            if let Some(position) = sanitize_css("object-position", position) {
                style.insert("object-position".into(), json!(position));
            }
        }
        let mut picture = node("image", style, Vec::new());
        picture.text = Some(known.clone()).filter(|k| k.starts_with('/'));
        ctx.say(
            &picture,
            json!({ "src": known, "alt": "", "decorative": true }),
        );
        out.push(picture);
    }
    // Only a gradient is left: that needs no block of its own.
    if out.iter().any(|n| n.kind == "image") {
        out
    } else {
        Vec::new()
    }
}

/// Elements that have a block of their own. The inner `None` leaves one out.
fn map_special(
    el: &Element,
    at: Option<usize>,
    ctx: &mut MapCtx<'_>,
    depth: usize,
) -> Option<Option<Node>> {
    if is_icon(el) {
        let Some(icon) = icon_name(el) else {
            ctx.lost("icon");
            return Some(None);
        };
        let style = ctx.style(at, "span");
        let node = node("icon", as_icon(style, el, at, ctx), Vec::new());
        ctx.say(&node, json!({ "icon": icon }));
        return Some(Some(node));
    }
    match el.tag.as_str() {
        "hr" => {
            let mut style = ctx.style(at, "div");
            style.retain(|key, _| key.contains("margin"));
            Some(Some(node("divider", style, Vec::new())))
        }
        "iframe" => {
            let src = el.attrs.get("src")?;
            gesso_render::parse_embed(src)?;
            let node = node("embed", Map::new(), Vec::new());
            let title = el.attrs.get("title").cloned().unwrap_or_default();
            ctx.say(&node, json!({ "href": src, "text": title }));
            Some(Some(node))
        }
        "video" => {
            let src = video_src(el).and_then(|src| resolve_local(ctx.html_path, src))?;
            let src = ctx.media.get(&src)?.clone();
            let node = node("video", ctx.style(at, "div"), Vec::new());
            ctx.say(&node, json!({ "src": src }));
            Some(Some(node))
        }
        "details" => {
            let summary = elements(el).find(|e| e.tag == "summary")?;
            let mut out = node("accordion", ctx.style(at, "fold"), Vec::new());
            out.text = Some(text_of(summary));
            out.children = ctx.inside(&el.children, at, Role::Folded, depth);
            if el.attrs.contains_key("open") {
                ctx.say(&out, json!({ "open": true }));
            }
            Some(Some(out))
        }
        "form" if is_field(el) || holds(el, &is_field) => {
            let mut children = Vec::new();
            let mut placed = false;
            for child in elements(el) {
                let is_part = |e: &Element| {
                    is_field(e) || matches!(e.tag.as_str(), "label" | "button" | "input")
                };
                if !is_part(child) && !holds(child, &is_part) {
                    let before = ctx.from;
                    ctx.from = at.or(before);
                    children.extend(map_element(child, ctx, depth + 1));
                    ctx.from = before;
                } else if !placed {
                    placed = true;
                    children.push(node("form", Map::new(), Vec::new()));
                }
            }
            ctx.lost("form");
            Some(Some(node("container", ctx.style(at, "div"), children)))
        }
        "ul" | "ol" | "table" => {
            let html = match el.tag.as_str() {
                "table" => table(el, ctx)?,
                tag => list(el, tag, at, ctx)?,
            };
            let mut node = text_node("text", html);
            node.style = ctx.style(at, "rich");
            // The block has room for the marks itself.
            node.style
                .retain(|key, v| !(key == "padding-left" && v == "40px"));
            let pads = |at| values::px(ctx.looks.get(at, 0, "padding-left"), 16.0);
            let is_pushed = at.and_then(pads) == Some(0.0);
            node.style
                .retain(|key, _| !(is_pushed && key.ends_with("margin-left")));
            for (key, value) in node.style.iter_mut().filter(|_| is_pushed) {
                let sides = value.as_str().map(|v| v.split(' ').collect::<Vec<_>>());
                if let (true, Some([top, right, bottom, _])) =
                    (key.ends_with("margin"), sides.as_deref())
                {
                    *value = json!(format!("{top} {right} {bottom} 0"));
                }
            }
            ctx.say(&node, json!({ "rich": true }));
            Some(Some(node))
        }
        _ => None,
    }
}

/// A list with marks whose entries are only words.
fn list(el: &Element, tag: &str, at: Option<usize>, ctx: &mut MapCtx<'_>) -> Option<String> {
    let looks = ctx.looks;
    if at.is_some_and(|at| looks.get(at, 0, "list-style-type") == "none" || looks.lines_up(at)) {
        return None;
    }
    let is_menu = elements(el).all(|li| {
        li.children.iter().all(|c| match c {
            Child::Text(t) => t.trim().is_empty(),
            Child::Element(e) => e.tag == "a",
        })
    });
    let is_words = |li: &Element| {
        li.tag == "li"
            && li
                .children
                .iter()
                .all(|c| is_inline(c, Role::Paragraph, ctx))
            && !looks.place(li).is_some_and(|at| looks.lines_up(at))
    };
    if is_menu || !elements(el).all(is_words) {
        return None;
    }
    let mut out = format!("<{tag}>");
    for li in elements(el) {
        if let Some(words) = inline_html(&li.children, ctx) {
            out.push_str(&format!("<li>{words}</li>"));
        }
    }
    out.push_str(&format!("</{tag}>"));
    out.contains("<li>").then_some(out)
}

/// A table whose cells are only words.
fn table(el: &Element, ctx: &mut MapCtx<'_>) -> Option<String> {
    fn rows<'a>(el: &'a Element, is_head: bool, out: &mut Vec<(bool, &'a Element)>) -> bool {
        elements(el).all(|e| match e.tag.as_str() {
            "tr" => {
                out.push((is_head, e));
                true
            }
            "thead" | "tbody" | "tfoot" => rows(e, e.tag == "thead", out),
            "colgroup" | "caption" => true,
            _ => false,
        })
    }
    let mut all = Vec::new();
    if !rows(el, false, &mut all) || all.is_empty() {
        return None;
    }
    let is_cell = |e: &Element| {
        matches!(e.tag.as_str(), "td" | "th")
            && e.children
                .iter()
                .all(|c| is_inline(c, Role::Heading(0), ctx))
    };
    if !all.iter().all(|(_, row)| elements(row).all(is_cell)) {
        return None;
    }
    let mut out = String::from("<table>");
    for part in [true, false] {
        let mine: Vec<&Element> = all
            .iter()
            .filter(|(h, _)| *h == part)
            .map(|(_, r)| *r)
            .collect();
        if mine.is_empty() {
            continue;
        }
        let name = if part { "thead" } else { "tbody" };
        out.push_str(&format!("<{name}>"));
        for row in mine {
            out.push_str("<tr>");
            for cell in elements(row) {
                let words = inline_html(&cell.children, ctx).unwrap_or_default();
                out.push_str(&format!("<{0}", cell.tag));
                for span in ["colspan", "rowspan"] {
                    let n = cell
                        .attrs
                        .get(span)
                        .and_then(|n| n.trim().parse::<u8>().ok());
                    if let Some(n) = n.filter(|n| *n > 1) {
                        out.push_str(&format!(" {span}=\"{n}\""));
                    }
                }
                out.push_str(&format!(">{words}</{}>", cell.tag));
            }
            out.push_str("</tr>");
        }
        out.push_str(&format!("</{name}>"));
    }
    out.push_str("</table>");
    Some(out)
}

fn inline_html(children: &[Child], ctx: &mut MapCtx<'_>) -> Option<String> {
    let mut html = InlineHtml::default();
    for child in children {
        html.push(child, ctx);
    }
    let (words, rich) = html.finish()?;
    Some(if rich { words } else { escape(&words) })
}

/// A question that a script opens, and its answer that is hidden until then.
fn fold(el: &Element, ctx: &mut MapCtx<'_>, depth: usize) -> Option<(String, Vec<Node>)> {
    let looks = ctx.looks;
    let parts: Vec<&Element> = elements(el).collect();
    let [question, answer] = parts.as_slice() else {
        return None;
    };
    let closed = looks.place(answer).filter(|at| looks.is_closed(*at))?;
    let words = text_of(question);
    let words = words.trim_end_matches(|c: char| " +-−–▼▾⌄›".contains(c));
    let is = |tag: &'static str| move |e: &Element| e.tag == tag;
    let presses = question.tag == "button"
        || holds(question, &is("button"))
        || question.attrs.contains_key("onclick")
        || !matches!(el.tag.as_str(), "nav" | "header");
    let fits = presses
        && (3..=200).contains(&words.chars().count())
        && !holds(question, &is("a"))
        && !text_of(answer).is_empty()
        && !answer.children.iter().all(|c| match c {
            Child::Element(e) => e.tag == "a",
            Child::Text(t) => t.trim().is_empty(),
        });
    if !fits || matches!(el.tag.as_str(), "nav" | "header") {
        return None;
    }
    let nodes = ctx.inside(&answer.children, Some(closed), Role::Flow, depth + 1);
    Some((words.to_owned(), nodes))
}

fn video_src(el: &Element) -> Option<&str> {
    let own = el.attrs.get("src");
    let own = own.or_else(|| elements(el).find_map(|e| e.attrs.get("src")));
    own.map(String::as_str)
}

fn has_content(el: &Element) -> bool {
    let shows =
        |e: &Element| matches!(e.tag.as_str(), "img" | "video" | "iframe" | "svg" | "input");
    !text_of(el).is_empty() || holds(el, &shows)
}

/// Whether a box without anything in it is there to be seen.
fn is_drawn(at: usize, looks: &Looks<'_>) -> bool {
    let is = |name: &str, not: &str| looks.get(at, 0, name) != not;
    let filled = is("background-color", "transparent") || is("background-image", "none");
    let sized = is("height", "auto") || is("padding-top", "0") || is("bottom", "auto");
    (filled && sized) || is("border-top-style", "none")
}

/// How a text node is published, which decides what it looks like by itself.
fn published_as(node: &Node, ctx: &MapCtx<'_>) -> &'static str {
    let is_rich = ctx
        .extras
        .get(&node.id)
        .is_some_and(|e| e.contains_key("rich"));
    match node.text.as_deref() {
        Some(text)
            if is_rich
                && ["<p>", "<ul>", "<ol>", "<pre>", "<table>"]
                    .iter()
                    .any(|t| text.starts_with(t)) =>
        {
            "rich"
        }
        _ if is_rich => "div",
        _ => "p",
    }
}

fn is_icon(el: &Element) -> bool {
    el.tag == "svg"
        || (matches!(el.tag.as_str(), "i" | "span")
            && el
                .children
                .iter()
                .all(|c| matches!(c, Child::Text(t) if t.trim().is_empty()))
            && icon_words(el).next().is_some())
}

/// What the class names and attributes of icon sets call a drawing.
fn icon_words(el: &Element) -> impl Iterator<Item = String> + '_ {
    const SETS: [&str; 8] = [
        "lucide-", "fa-", "bi-", "ti-", "feather-", "ph-", "ri-", "icon-",
    ];
    let named = ["data-lucide", "data-feather", "data-icon"].into_iter();
    let named = named.filter_map(|name| el.attrs.get(name).cloned());
    let classes = el
        .attrs
        .get("class")
        .map(String::as_str)
        .unwrap_or_default();
    let classes = classes
        .split_ascii_whitespace()
        .filter_map(|c| SETS.iter().find_map(|set| c.strip_prefix(set)))
        .filter(|c| {
            !matches!(
                *c,
                "solid" | "regular" | "brands" | "light" | "fw" | "lg" | "2x"
            )
        });
    named.chain(classes.map(str::to_owned))
}

/// The icon of ours for a name that other icon sets give a drawing.
pub fn icon_called(word: &str) -> Option<&'static str> {
    const OTHER: &[(&str, &str)] = &[
        ("arrow-right-long", "arrow-right"),
        ("bag-shopping", "shopping-bag"),
        ("bolt", "lightbulb"),
        ("building", "store"),
        ("calendar-days", "calendar"),
        ("cart", "shopping-bag"),
        ("cart-shopping", "shopping-bag"),
        ("check-circle", "check"),
        ("circle-check", "check"),
        ("comment", "message-circle"),
        ("cutlery", "utensils"),
        ("envelope", "mail"),
        ("facebook-f", "facebook"),
        ("geo-alt", "map-pin"),
        ("geo-alt-fill", "map-pin"),
        ("home", "house"),
        ("info-circle", "info"),
        ("linkedin-in", "linkedin"),
        ("location-dot", "map-pin"),
        ("map-marker", "map-pin"),
        ("map-marker-alt", "map-pin"),
        ("message-square", "message-circle"),
        ("phone-alt", "phone"),
        ("seedling", "leaf"),
        ("shield", "shield-check"),
        ("shield-halved", "shield-check"),
        ("shopping-cart", "shopping-bag"),
        ("star-fill", "star"),
        ("telephone", "phone"),
        ("telephone-fill", "phone"),
        ("trophy", "award"),
        ("twitter", "x"),
        ("twitter-x", "x"),
        ("x-twitter", "x"),
    ];
    let known = |word: &str| {
        gesso_core::icons::all()
            .map(|(id, _)| id)
            .find(|id| *id == word)
    };
    known(word).or_else(|| {
        let other = OTHER.iter().find(|(name, _)| *name == word);
        other.map(|(_, id)| *id)
    })
}

/// The icon of ours that shows the same, by its name or by its lines.
fn icon_name(el: &Element) -> Option<&'static str> {
    let named = icon_words(el).find_map(|word| icon_called(&word));
    if named.is_some() || el.tag != "svg" {
        // Only the drawing of a cross is an `x`; as a name it closes something.
        return named.filter(|id| *id != "x" || !icon_words(el).any(|w| w == "x"));
    }
    fn lines<'a>(el: &'a Element, out: &mut Vec<&'a str>) {
        out.extend(el.attrs.get("d").map(|d| d.trim()));
        elements(el).for_each(|e| lines(e, out));
    }
    let mut drawn = Vec::new();
    lines(el, &mut drawn);
    let has_all = |draw: &str| drawn.iter().all(|d| draw.contains(&format!("d=\"{d}\"")));
    let same = |draw: &str| draw.matches(" d=\"").count() == drawn.len() && has_all(draw);
    let mut all = gesso_core::icons::all();
    all.find(|(_, icon)| !drawn.is_empty() && same(&icon.draw))
        .map(|(id, _)| id)
}

/// An icon is as large as its letters.
fn as_icon(
    mut style: Map<String, Value>,
    el: &Element,
    at: Option<usize>,
    ctx: &MapCtx<'_>,
) -> Map<String, Value> {
    let svg = if el.tag == "svg" {
        Some(el)
    } else {
        elements(el).find(|e| e.tag == "svg")
    };
    const KEEP: [&str; 5] = ["color", "margin", "opacity", "align-self", "font-size"];
    style.retain(|key, _| KEEP.iter().any(|k| key.contains(k)) && !key.contains("background"));
    if el.tag == "a" {
        return style;
    }
    let looks = ctx.looks;
    let drawn = svg.and_then(|svg| {
        let of_style = at.and_then(|at| values::px(looks.get(at, 0, "width"), 16.0));
        of_style.or_else(|| {
            svg.attrs
                .get("width")
                .and_then(|w| values::px(&format!("{}px", w.trim_end_matches("px")), 16.0))
        })
    });
    if let Some(px) = drawn.filter(|px| (8.0..=200.0).contains(px)) {
        style.insert("font-size".into(), json!(values::write_px(px)));
    }
    style
}

/// A name that links can lead to here.
fn anchor(id: &str) -> Option<String> {
    let name = id.trim().replace(['_', ':', '.'], "-");
    let name = name.trim_matches('-').to_owned();
    let is_ok = name.len() <= 64
        && name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    is_ok.then_some(name)
}

/// What a run of text inside an element becomes.
#[derive(Clone, Copy, PartialEq)]
enum Role {
    Paragraph,
    Heading(u8),
    /// Text directly inside a box. Links that stand alone there, as in a menu,
    /// stay separate link nodes.
    Flow,
    /// The same, without the line that is always seen.
    Folded,
}

/// Map children in document order: neighbouring inline content becomes one
/// text node, everything else its own node.
fn map_flow(children: &[Child], role: Role, ctx: &mut MapCtx<'_>, depth: usize) -> Vec<Node> {
    let mut line = Line::default();
    let mut run: Vec<&Child> = Vec::new();
    for child in children {
        if is_inline(child, role, ctx) {
            run.push(child);
            continue;
        }
        let Child::Element(el) = child else { continue };
        // Its rules are in what every block looks like.
        let is_read = el.tag == "style" && ctx.looks.styled;
        if is_read || (role == Role::Folded && el.tag == "summary") {
            continue;
        }
        let is_lost =
            SKIP.contains(&el.tag.as_str()) && !matches!(el.tag.as_str(), "iframe" | "video");
        if is_lost && !(el.tag == "svg" && icon_name(el).is_some()) {
            // Dropped, so it does not split the sentence it sits in.
            ctx.lost(if el.tag == "svg" { "icon" } else { &el.tag });
            continue;
        }
        if let ("iframe" | "video", Role::Paragraph) = (el.tag.as_str(), role) {
            ctx.lost(&el.tag);
            continue;
        }
        flush_run(&mut run, role, ctx, depth, &mut line);
        line.element(el, ctx, depth);
    }
    flush_run(&mut run, role, ctx, depth, &mut line);
    line.finish(ctx)
}

/// Blocks next to each other in one box, and whether they share a line there.
#[derive(Default)]
struct Line {
    nodes: Vec<Node>,
    /// `Some(true)` for an element in the line, `None` for loose text.
    inline: Vec<Option<bool>>,
    /// Whether a space came before.
    spaced: Vec<bool>,
    space: bool,
}

impl Line {
    fn add(&mut self, node: Node, inline: Option<bool>) {
        self.nodes.push(node);
        self.inline.push(inline);
        self.spaced.push(self.space);
        self.space = false;
    }

    fn element(&mut self, el: &Element, ctx: &mut MapCtx<'_>, depth: usize) {
        let Some(node) = map_element(el, ctx, depth + 1) else {
            return;
        };
        let looks = ctx.looks;
        let inline = looks.place(el).is_some_and(|at| {
            looks.get(at, 0, "display").starts_with("inline")
                && !matches!(looks.get(at, 0, "position"), "absolute" | "fixed")
        });
        let own = raw_text(el);
        self.space = self.space || own.starts_with(|c: char| c.is_ascii_whitespace());
        self.add(node, Some(inline));
    }

    fn finish(mut self, ctx: &MapCtx<'_>) -> Vec<Node> {
        let lined_up = ctx
            .from
            .is_none_or(|f| !ctx.looks.styled || ctx.looks.lines_up(f));
        if lined_up || self.nodes.len() < 2 {
            return self.nodes;
        }
        let is_in = |i: Option<usize>| i.and_then(|i| self.inline.get(i)) == Some(&Some(true));
        let shares: Vec<bool> = (0..self.nodes.len())
            .map(|i| match self.inline[i] {
                Some(inline) => inline,
                None => is_in(i.checked_sub(1)) || is_in(Some(i + 1)),
            })
            .collect();
        for i in 0..self.nodes.len() {
            if !shares[i] {
                continue;
            }
            let style = &mut self.nodes[i].style;
            if self.inline[i].is_none() {
                style.insert("display".into(), json!("inline"));
            }
            // A space between two blocks is not published.
            let apart = i > 0 && shares[i - 1] && self.spaced[i];
            if apart && !style.contains_key("margin") && !style.contains_key("margin-left") {
                style.insert("margin-left".into(), json!("0.25em"));
            }
        }
        self.nodes
    }
}

fn flush_run(
    run: &mut Vec<&Child>,
    role: Role,
    ctx: &mut MapCtx<'_>,
    depth: usize,
    line: &mut Line,
) {
    let run = std::mem::take(run);
    let only_links = matches!(role, Role::Flow | Role::Folded)
        && run.iter().all(|c| match c {
            Child::Text(t) => t.trim().is_empty(),
            Child::Element(e) => e.tag == "a",
        });
    let blank = |t: &str| t.starts_with(|c: char| c.is_ascii_whitespace());
    if only_links {
        for child in run {
            match child {
                Child::Element(link) => line.element(link, ctx, depth),
                Child::Text(t) => line.space = line.space || !t.is_empty(),
            }
        }
        return;
    }
    if let Some(Child::Text(first)) = run.first() {
        line.space = line.space || blank(first);
    }
    let ends_spaced = matches!(run.last(), Some(Child::Text(last)) if last.ends_with(|c: char| c.is_ascii_whitespace()));
    let looks = ctx.looks;
    let is_link = |e: &Element| e.tag == "a";
    let has_link = run.iter().any(|c| match c {
        Child::Element(e) => is_link(e) || holds(e, &is_link),
        Child::Text(_) => false,
    });
    // Words that all stand in one element look like it.
    let mut said = run
        .iter()
        .filter(|c| !matches!(c, Child::Text(t) if t.trim().is_empty()));
    let alone = match (said.next(), said.next()) {
        (Some(Child::Element(e)), None) if matches!(e.tag.as_str(), "span" | "small" | "time") => {
            looks.place(e)
        }
        _ => None,
    };
    let mut html = InlineHtml::default();
    for child in run {
        match child {
            Child::Element(e) if alone.is_some() => {
                e.children.iter().for_each(|c| html.push(c, ctx));
            }
            child => html.push(child, ctx),
        }
    }
    let Some((mut text, rich)) = html.finish() else {
        line.space = line.space || ends_spaced;
        return;
    };
    let (kind, level) = match role {
        Role::Heading(level) => ("heading", Some(level)),
        _ => ("text", None),
    };
    // In a paragraph of rich text a link has the color of the words around it.
    // Without one it would have the browser's blue.
    if has_link && level.is_none() && looks.styled {
        text = format!("<p>{text}</p>");
    }
    let mut node = text_node(kind, text);
    let mut extra = Map::new();
    if let Some(level) = level {
        extra.insert("level".into(), json!(level));
    }
    if rich {
        extra.insert("rich".into(), json!(true));
    }
    if !extra.is_empty() {
        ctx.extras.insert(node.id.clone(), extra);
    }
    if level.is_none() {
        let target = published_as(&node, ctx);
        node.style = ctx.style(alone, target);
        node.style.retain(|key, _| !key.ends_with("display"));
    } else if alone.is_some() {
        node.style = ctx.style(alone, "span");
        node.style.retain(|key, _| !key.ends_with("display"));
    }
    line.add(node, None);
    line.space = ends_spaced;
}

fn text_node(kind: &str, text: String) -> Node {
    Node {
        id: new_id(),
        kind: kind.into(),
        style: Map::new(),
        text: Some(text),
        binding: None,
        children: vec![],
    }
}

/// Text, or markup that only wraps text. A link drawn as a button is a button,
/// and what is drawn as a box is one, except in a heading, which stays whole.
fn is_inline(child: &Child, role: Role, ctx: &MapCtx<'_>) -> bool {
    let Child::Element(e) = child else {
        return true;
    };
    let is_box = |at: usize| {
        let looks = ctx.looks;
        match (role, e.tag.as_str()) {
            (Role::Heading(_), _) => looks.get(at, 0, "position") == "absolute",
            (_, "br" | "wbr") => false,
            // What is always the same kind of word, whatever it looks like.
            (_, "a" | "b" | "strong" | "em" | "code" | "kbd" | "mark" | "sub" | "sup" | "abbr") => {
                !matches!(looks.get(at, 0, "display"), "inline" | "contents")
                    || looks.lines_up(ctx.looks.parent(at).unwrap_or(at))
            }
            _ => looks.is_box(at) || looks.is_closed(at),
        }
    };
    INLINE.contains(&e.tag.as_str())
        && !is_icon(e)
        && kind_of(e, ctx).as_deref() != Some("button")
        && !ctx.looks.place(e).is_some_and(is_box)
        && e.children.iter().all(|c| is_inline(c, role, ctx))
}

/// [`kind_for`], and a link that is drawn like a button is one.
fn kind_of(el: &Element, ctx: &MapCtx<'_>) -> Option<String> {
    let kind = kind_for(el);
    let looks = ctx.looks;
    let pressable = |at| {
        looks.is_pressable(at)
            && !text_of(el).is_empty()
            && wrapped(el)
                .last()
                .unwrap_or(&el)
                .children
                .iter()
                .all(|c| match c {
                    Child::Element(e) => is_icon(e) || INLINE.contains(&e.tag.as_str()),
                    Child::Text(_) => true,
                })
    };
    match looks.place(el) {
        Some(at) if el.tag == "a" && pressable(at) => Some("button".into()),
        _ => kind,
    }
}

/// The sanitised HTML of a run and, for a run without markup, its text.
#[derive(Default)]
struct InlineHtml {
    html: String,
    text: String,
    /// Something is written and the last character is not a space.
    solid: bool,
    /// What comes next stands on a line of its own.
    breaks: bool,
}

impl InlineHtml {
    fn push(&mut self, child: &Child, ctx: &mut MapCtx<'_>) {
        let el = match child {
            Child::Text(t) => return self.push_text(t),
            // Some pages count up to a number while they are looked at.
            Child::Element(el) if counted(el).is_some() => {
                return self.push_text(counted(el).unwrap_or_default());
            }
            Child::Element(el) => el,
        };
        let is_line = ctx.looks.place(el).is_some_and(|at| {
            el.tag != "br" && matches!(ctx.looks.get(at, 0, "display"), "block" | "flex")
        });
        self.breaks = self.breaks || (is_line && !self.text.is_empty());
        let start = self.html.len();
        let tag = match el.tag.as_str() {
            "br" => {
                self.trim_end();
                self.html.push_str("<br>");
                self.text.push(' ');
                self.solid = false;
                return;
            }
            "wbr" => return,
            "a" => {
                let href = imported_href(el.attrs.get("href"), ctx);
                self.html
                    .push_str(&format!("<a href=\"{}\">", escape(&href)));
                "a"
            }
            tag => {
                let looks = ctx.looks;
                let at = looks.place(el);
                let differs = |name: &str, is: &str| {
                    let above = |at| looks.parent(at).map_or("", |p| looks.get(p, 0, name));
                    at.is_some_and(|at| looks.get(at, 0, name) == is && above(at) != is)
                };
                // Marked for its color only.
                let plain = |at| match tag {
                    "b" | "strong" => looks.get(at, 0, "font-weight") == "400",
                    _ => looks.get(at, 0, "font-style") == "normal",
                };
                let is_strong = ["600", "700", "800", "900"]
                    .iter()
                    .any(|w| differs("font-weight", w));
                let keep = match tag {
                    "span" | "small" | "data" | "time" if is_strong => "strong",
                    "span" | "small" if differs("font-style", "italic") => "em",
                    "b" | "strong" | "i" | "em" | "cite" if at.is_some_and(plain) => "",
                    "b" | "strong" => "strong",
                    "i" | "em" | "cite" | "dfn" | "var" => "em",
                    "u" | "ins" => "u",
                    "s" | "del" | "strike" => "s",
                    "code" | "kbd" | "samp" | "tt" => "code",
                    "mark" => "mark",
                    "sub" => "sub",
                    "sup" => "sup",
                    _ => "",
                };
                if keep.is_empty() {
                    if !matches!(
                        tag,
                        "span"
                            | "small"
                            | "time"
                            | "abbr"
                            | "data"
                            | "b"
                            | "strong"
                            | "i"
                            | "em"
                            | "cite"
                    ) {
                        ctx.warnings.push(Warning::element(ctx.html_path, tag));
                    }
                } else {
                    self.html.push_str(&format!("<{keep}>"));
                }
                keep
            }
        };
        let opened = self.html.len();
        for child in &el.children {
            self.push(child, ctx);
        }
        if self.html.len() == opened {
            self.html.truncate(start);
        } else if !tag.is_empty() {
            self.html.push_str("</");
            self.html.push_str(tag);
            self.html.push('>');
        }
        self.breaks = self.breaks || (is_line && !self.text.is_empty());
    }

    /// Runs of white space count as one space, and none starts a line.
    fn push_text(&mut self, t: &str) {
        for c in t.chars() {
            if c.is_ascii_whitespace() {
                if self.solid {
                    self.html.push(' ');
                    self.text.push(' ');
                    self.solid = false;
                }
                continue;
            }
            if std::mem::take(&mut self.breaks) {
                self.trim_end();
                self.html.push_str("<br>");
                if self.solid {
                    self.text.push(' ');
                }
            }
            match c {
                '&' => self.html.push_str("&amp;"),
                '<' => self.html.push_str("&lt;"),
                '>' => self.html.push_str("&gt;"),
                _ => self.html.push(c),
            }
            self.text.push(c);
            self.solid = true;
        }
    }

    fn trim_end(&mut self) {
        while self.html.ends_with(' ') {
            self.html.pop();
        }
    }

    /// The content and whether it is HTML. `None` when nothing is visible.
    fn finish(mut self) -> Option<(String, bool)> {
        let text = collapse_ws(&self.text);
        if text.is_empty() {
            return None;
        }
        // Text is escaped, so a `<` is always a tag.
        if !self.html.contains('<') {
            return Some((text, false));
        }
        self.trim_end();
        while let Some(rest) = self.html.strip_suffix("<br>") {
            self.html.truncate(rest.len());
            self.trim_end();
        }
        Some((self.html, true))
    }
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Code keeps its line breaks, which only a `pre` in rich text does.
fn code_block(el: &Element, ctx: &mut MapCtx<'_>) -> Option<Node> {
    fn raw(el: &Element, out: &mut String) {
        for child in &el.children {
            match child {
                Child::Text(t) => out.push_str(t),
                Child::Element(e) if e.tag == "br" => out.push('\n'),
                Child::Element(e) => raw(e, out),
            }
        }
    }
    let mut code = String::new();
    raw(el, &mut code);
    let code = code.trim_matches('\n').trim_end();
    if code.is_empty() {
        return None;
    }
    let node = text_node("text", format!("<pre><code>{}</code></pre>", escape(code)));
    let mut extra = Map::new();
    extra.insert("rich".into(), json!(true));
    ctx.extras.insert(node.id.clone(), extra);
    Some(node)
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
        | "tr" | "td" | "th" | "form" | "fieldset" | "dl" | "picture" => Some("container".into()),
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => Some("heading".into()),
        "p" | "figcaption" | "label" | "pre" | "dt" | "dd" | "address" | "legend" => {
            Some("text".into())
        }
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
        "h3" => 3,
        "h4" => 4,
        "h5" => 5,
        _ => 6,
    }
}

fn has_block_children(el: &Element) -> bool {
    el.children.iter().any(|c| match c {
        Child::Element(e) => !INLINE.contains(&e.tag.as_str()),
        Child::Text(_) => false,
    })
}

fn collapse_ws(s: &str) -> String {
    let t: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    t
}

/// The number that a script counts up to, where the page itself starts at 0.
fn counted(el: &Element) -> Option<&str> {
    const NAMES: [&str; 5] = [
        "data-target",
        "data-count",
        "data-to",
        "data-value",
        "data-end",
    ];
    let [Child::Text(now)] = el.children.as_slice() else {
        return None;
    };
    let end = NAMES.iter().find_map(|name| el.attrs.get(*name))?.trim();
    let is_number = !end.is_empty() && end.bytes().all(|b| b.is_ascii_digit() || b == b'.');
    (is_number && now.trim() == "0").then_some(end)
}

/// Everything between the tags, as it stands there.
pub fn raw_text(el: &Element) -> String {
    let texts = el.children.iter().filter_map(|c| match c {
        Child::Text(t) => Some(t.as_str()),
        Child::Element(_) => None,
    });
    texts.collect()
}

fn text_of(el: &Element) -> String {
    let mut s = String::new();
    for child in &el.children {
        match child {
            Child::Text(t) => s.push_str(t),
            Child::Element(e) => {
                if e.tag == "br" {
                    s.push(' ');
                } else if !SKIP.contains(&e.tag.as_str()) && e.tag != "title" {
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
    let src = percent_decode(src)
        .unwrap_or(std::borrow::Cow::Borrowed(src))
        .replace('\\', "/");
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

/// Map an imported `href` onto a GessoCMS page slug, a file of the import, or
/// a still-safe URL. Relative links that match neither become `#` and a warning.
fn imported_href(raw: Option<&String>, ctx: &mut MapCtx<'_>) -> String {
    let MapCtx {
        html_path,
        media,
        pages,
        warnings,
        ..
    } = ctx;
    let Some(raw) = raw.map(|s| s.trim()).filter(|s| !s.is_empty()) else {
        return "#".into();
    };
    if dangerous_href(raw) {
        warnings.push(Warning::link(*html_path, raw));
        return "#".into();
    }
    if let Some(mapped) = map_imported_page_href(html_path, raw, pages) {
        return mapped;
    }
    if let Some(file) = resolve_local(html_path, raw).and_then(|local| media.get(&local)) {
        return file.clone();
    }
    if let Some(safe) = safe_href(raw) {
        return safe;
    }
    if is_remote(raw) {
        warnings.push(Warning::remote(*html_path, format!("{raw} (not fetched)")));
    } else {
        warnings.push(Warning::link(*html_path, raw));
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
            if !slice.is_empty() {
                out.push(Child::Text(entities::decode(slice).into_owned()));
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
        entities::decode(&v).into_owned()
    } else {
        let vs = i;
        // Stop at `<` too, or every later `<` rescans to the end (quadratic).
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() && !matches!(bytes[i], b'>' | b'<')
        {
            i += 1;
        }
        entities::decode(src.get(vs..i).unwrap_or("")).into_owned()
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

    fn map(body: &str) -> (MappedPage, Vec<Warning>) {
        let mut w = Warnings::default();
        let html = format!("<html><body>{body}</body></html>");
        let mut rules = RuleIndex::default();
        let mut budget = 10_000;
        for sheet in inline_stylesheets_from(&parse_document(&html)) {
            let sheet = css::parse_sheet(&sheet, "index.html", &mut w, &mut budget);
            rules.extend_from(&sheet, &mut 10_000);
        }
        let page = map_page(
            "index.html",
            &html,
            &rules,
            &BTreeMap::from([("a.png".to_owned(), "/media/a.png".to_owned())]),
            &BTreeMap::new(),
            &mut w,
        );
        (page, w.finish())
    }

    /// `kind:text` of every node that shows something, in reading order.
    /// Rich text is marked with `~`.
    fn outline(body: &str) -> Vec<String> {
        fn walk(n: &Node, extras: &BTreeMap<String, Map<String, Value>>, out: &mut Vec<String>) {
            let rich = extras.get(&n.id).and_then(|e| e.get("rich")).is_some();
            if n.text.as_ref().is_some_and(|t| !t.is_empty()) || n.kind == "image" {
                out.push(format!(
                    "{}{}:{}",
                    n.kind,
                    if rich { "~" } else { "" },
                    n.text.as_deref().unwrap_or("")
                ));
            }
            for c in &n.children {
                walk(c, extras, out);
            }
        }
        let (page, _) = map(body);
        let mut out = Vec::new();
        walk(&page.tree, &page.extras, &mut out);
        out
    }

    /// The page body a visitor gets.
    fn published(body: &str) -> String {
        let (page, _) = map(body);
        let nodes = page.extras.into_iter().map(|(k, v)| (k, Value::Object(v)));
        let seo = json!({ "import": { "nodes": Map::from_iter(nodes) } });
        let stored = gesso_db::published::PublishedPage {
            id: new_id(),
            site_id: new_id(),
            slug: String::new(),
            title: "Home".into(),
            tree: serde_json::to_value(&page.tree).unwrap(),
            seo: seo.as_object().unwrap().clone(),
            published_at: 0,
        };
        let page = crate::render::page(&stored, &crate::render::NoMedia);
        let site = gesso_render::RenderSite::single(page);
        let html = gesso_render::render_page(&site, &site.pages[0], &Default::default())
            .unwrap()
            .html;
        html[html.find("<section>").unwrap() + 9..html.find("</section>").unwrap()].to_owned()
    }

    #[test]
    fn a_sentence_with_links_keeps_its_word_order() {
        assert_eq!(
            published(
                r#"<p>Hello <strong>bold</strong> and <a href="https://example.com/x">a link</a> here.</p>"#
            ),
            r#"<div>Hello <strong>bold</strong> and <a href="https://example.com/x">a link</a> here.</div>"#
        );
        assert_eq!(
            published(r##"<p>One <a href="#1">two</a> three <a href="#2">four</a> five.</p>"##),
            r##"<div>One <a href="#1">two</a> three <a href="#2">four</a> five.</div>"##
        );
        assert_eq!(
            published(r#"<h2>The <em>new</em> <a href="/x">site</a></h2>"#),
            r#"<h2>The <em>new</em> <a href="/x">site</a></h2>"#
        );
        assert_eq!(published("<p>Just\n  words</p>"), "<p>Just words</p>");
    }

    #[test]
    fn inline_markup_becomes_one_rich_text_node() {
        assert_eq!(
            outline(
                "<p>\n  A <b>b</b> <i>c</i> <u>d</u> <del>e</del> <kbd>f</kbd>\
                 H<sub>2</sub>O <mark>g</mark> <span>h</span><b></b><br>\n i <br></p>"
            ),
            [
                "text~:A <strong>b</strong> <em>c</em> <u>d</u> <s>e</s> <code>f</code>\
              H<sub>2</sub>O <mark>g</mark> h<br>i"
            ]
        );
        assert_eq!(
            outline("<ul><li>Buy <b>milk</b> today</li><li>Rest</li></ul>"),
            // A list used to lose its marks, and an ordered one its numbers.
            ["text~:<ul><li>Buy <strong>milk</strong> today</li><li>Rest</li></ul>"]
        );
        assert_eq!(
            outline("<h4>Plain</h4><h4></h4><p> <b> </b> </p>"),
            ["heading:Plain"]
        );
        let (page, _) = map("<h5>Deep</h5>");
        let heading = find_node(&page.tree, "heading").unwrap();
        assert_eq!(page.extras[&heading.id]["level"], 5);
    }

    #[test]
    fn other_content_inside_a_paragraph_stays_in_its_place() {
        assert_eq!(
            outline(
                r#"<p>Before <img src="a.png" alt=""> between <a class="btn" href="/buy">Buy</a> after <b>all</b></p>"#
            ),
            [
                "text:Before",
                "image:/media/a.png",
                "text:between",
                "button:Buy",
                "text~:after <strong>all</strong>"
            ]
        );
        assert_eq!(
            outline(r#"<p>A <script>x()</script> whole <iframe src="x"></iframe> line</p>"#),
            ["text:A whole line"]
        );
        assert_eq!(
            outline(r#"<h1><img src="a.png" alt=""> Acme</h1>"#),
            ["image:/media/a.png", "heading:Acme"]
        );
    }

    #[test]
    fn links_that_stand_alone_stay_links() {
        assert_eq!(
            outline(r#"<nav><a href="/a">A</a> <a href="/b">B</a></nav>"#),
            ["link:A", "link:B"]
        );
        assert_eq!(
            outline(r#"<div>See <a href="/a">A</a> first</div>"#),
            [r#"text~:See <a href="/a">A</a> first"#]
        );
        // An image link used to gain the word "Link".
        assert_eq!(
            outline(r#"<a href="/"><img src="a.png" alt="Home"> Acme</a>"#),
            ["image:/media/a.png", "text:Acme"]
        );
        assert_eq!(outline(r#"<a href="/"></a>"#), ["link:Link"]);
    }

    #[test]
    fn rich_text_is_sanitised_and_escaped() {
        let (page, warnings) = map(
            r#"<p onclick="x()">1 &lt; 2 &amp;&amp; <a href="javascript:alert(1)" onclick="x()">go</a> &copy; <a href='/a"b'>q</a></p>"#,
        );
        let text = find_node(&page.tree, "text").unwrap();
        assert_eq!(
            text.text.as_deref(),
            Some(r##"1 &lt; 2 &amp;&amp; <a href="#">go</a> © <a href="#">q</a>"##)
        );
        assert!(warnings.iter().any(|w| w.detail.contains("javascript:")));
        assert_eq!(
            outline("<p>&lt;script&gt; &mdash; R&amp;D</p>"),
            ["text:<script> — R&D"]
        );
    }

    #[test]
    fn the_look_of_every_width_comes_from_the_rules_that_win() {
        let css = "<style>:root{--c:#112233} .a{color:red;font-size:20px} p.a{color:var(--c)} \
                   @media(max-width:768px){.a{font-size:18px}} \
                   @media(max-width:500px){.a{font-size:1rem}} .a:hover{opacity:.5}</style>";
        let (page, _) = map(&format!("{css}<p class=a>x</p>"));
        let style = &find_node(&page.tree, "text").unwrap().style;
        let said: Vec<String> = style
            .iter()
            .map(|(k, v)| format!("{k}:{}", v.as_str().unwrap()))
            .collect();
        assert_eq!(
            said,
            [
                "color:#112233",
                "font-size:20px",
                "hover:opacity:0.5",
                "mobile:font-size:1rem",
                "tablet:font-size:18px",
            ]
        );
    }

    #[test]
    fn links_drawn_as_buttons_and_words_in_blocks_stay_whole() {
        let css = "<style>.b{display:inline-block;padding:8px 20px;background:#111}</style>";
        assert_eq!(
            outline(&format!(
                r##"{css}<a class=b href="#x"><p style="color:#fff">Ask</p></a>
                    <a href="#y"><p>Work</p></a>"##
            )),
            ["button:Ask", "link:Work"]
        );
        // More than words: nothing is said in place of what is inside.
        let html = published(r#"<a href="/x"><h3>Bread</h3><p>Fresh</p></a>"#);
        assert_eq!(html, r#"<a href="/x"><h3>Bread</h3><p>Fresh</p></a>"#);
    }

    #[test]
    fn what_a_script_would_open_becomes_a_fold_and_the_rest_is_named() {
        let css = "<style>.shut{display:none}</style>";
        let (page, warnings) = map(&format!(
            "{css}<div><button>Do you take cards? +</button><div class=shut><p>Yes.</p></div></div>\
             <details open><summary>Dogs?</summary><p>Yes, too.</p></details>\
             <div class=shut>Our newsletter</div><b data-target=120>0</b>"
        ));
        let told = published(&format!("{css}<b data-target=120>0</b>"));
        assert!(told.contains("120"), "{told}");
        let fold = find_node(&page.tree, "accordion").unwrap();
        assert_eq!(fold.text.as_deref(), Some("Do you take cards?"));
        assert_eq!(fold.children[0].text.as_deref(), Some("Yes."));
        let named: Vec<&str> = warnings.iter().map(|w| w.detail.as_str()).collect();
        assert_eq!(named, ["Our newsletter"]);
    }

    #[test]
    fn tables_lists_icons_and_forms_have_a_block() {
        assert_eq!(
            outline(
                "<table><thead><tr><th>Dish</th><th>Price</th></tr></thead>\
                 <tr><td colspan=2>Soup</td></tr></table>\
                 <ol><li>One</li><li>Two</li></ol><hr>\
                 <svg class='lucide lucide-map-pin'><path d='M1 1'/></svg><i class='fa-solid fa-phone'></i>\
                 <iframe src='https://www.youtube.com/embed/dQw4w9WgXcQ'></iframe>"
            ),
            [
                "text~:<table><thead><tr><th>Dish</th><th>Price</th></tr></thead>\
                 <tbody><tr><td colspan=\"2\">Soup</td></tr></tbody></table>",
                "text~:<ol><li>One</li><li>Two</li></ol>",
            ]
        );
        let (page, warnings) = map(
            "<hr><svg class='lucide lucide-map-pin'><path d='M1 1'/></svg>\
             <i class='fa-solid fa-phone'></i><svg><path d='M1 1'/></svg>\
             <iframe src='https://www.youtube.com/embed/dQw4w9WgXcQ'></iframe>",
        );
        let kinds: Vec<&str> = page.tree.children.iter().map(|c| c.kind.as_str()).collect();
        assert_eq!(kinds, ["divider", "icon", "icon", "embed"]);
        let icons: Vec<_> = page.extras.values().filter_map(|e| e.get("icon")).collect();
        assert!(icons.contains(&&json!("map-pin")) && icons.contains(&&json!("phone")));
        let named: Vec<&str> = warnings.iter().map(|w| w.detail.as_str()).collect();
        assert_eq!(named, ["icon"]);
        let (page, warnings) = map(
            "<form><p>Write to us.</p><label>Name <input name=n></label><button>Send</button></form>",
        );
        let form = find_node(&page.tree, "form").unwrap();
        assert!(form.children.is_empty());
        assert_eq!(
            find_node(&page.tree, "text").unwrap().text.as_deref(),
            Some("Write to us.")
        );
        assert!(warnings.iter().any(|w| w.detail == "form"));
    }

    #[test]
    fn a_space_and_the_marks_of_a_list_stay_where_they_were() {
        let css = "<style>*{margin:0;padding:0} span{font-size:12px} \
                   ul{margin:8px 0 4px 20px}</style>";
        let (page, _) = map(&format!(
            "{css}<p>$39<span> a plant</span></p><ul><li>One</li><li>Two</li></ul>"
        ));
        let price = &page.tree.children[0].children;
        assert_eq!(price[1].style["margin-left"], "0.25em");
        let list = &page.tree.children[1].style;
        assert_eq!(list["margin-top"], "8px");
        assert!(!list.contains_key("margin-left"), "{list:?}");
    }

    #[test]
    fn pages_made_to_be_slow_are_not() {
        let start = std::time::Instant::now();
        let rule = |i| {
            let next = i + 1;
            format!("a b,div>a~b:not(.x{i}) *{{--v{i}:var(--v{next});color:var(--v{i})}}")
        };
        let rules: String = (0..200).map(rule).collect();
        let deep = "<a class='x y' style='padding:1px;background:red'><b>".repeat(400);
        let wide = "<div><button>x</button><p hidden>y</p></div>".repeat(1500);
        for body in [format!("{deep}{wide}"), "<ul><li>".repeat(900)] {
            map(&format!("<style>{rules}</style>{body}"));
        }
        // A few seconds without optimization.
        assert!(start.elapsed().as_secs() < 30, "{:?}", start.elapsed());
    }

    #[test]
    fn pictures_behind_a_box_become_a_block_below_its_words() {
        let css = "<style>.h{background:linear-gradient(rgba(0,0,0,.5),rgba(0,0,0,.5)),\
                   url(https://cdn.example/a.jpg) center/cover}</style>";
        let (page, _) = map(&format!("{css}<section class=h><h1>Hi</h1></section>"));
        let section = find_node(&page.tree, "section").unwrap();
        let section = match find_node(section, "image") {
            Some(_) if section.children[0].kind == "section" => &section.children[0],
            _ => section,
        };
        let kinds: Vec<&str> = section.children.iter().map(|c| c.kind.as_str()).collect();
        assert_eq!(kinds, ["image", "container", "heading"]);
        assert_eq!(section.style["position"], "relative");
        let picture = &section.children[0];
        assert_eq!(page.extras[&picture.id]["src"], "https://cdn.example/a.jpg");
        assert_eq!(page.extras[&picture.id]["decorative"], true);
        assert!(section.children[1].style.contains_key("background-image"));
    }

    #[test]
    fn a_page_that_a_script_writes_is_known_as_blank() {
        assert!(
            map("<div id=root></div><script src=app.js></script>")
                .0
                .is_blank
        );
        assert!(
            !map("<div id=root>Hi</div><script src=app.js></script>")
                .0
                .is_blank
        );
        assert!(!map("<div></div>").0.is_blank);
    }

    #[test]
    fn text_and_code_are_not_lost_or_reflowed() {
        assert_eq!(
            outline("Loose <b>text</b><p>Then</p>tail"),
            [
                "text~:Loose <strong>text</strong>",
                "text:Then",
                "text:tail"
            ]
        );
        assert_eq!(
            outline("<pre><code>if a &lt; b {\n    <i>go</i>()\n}\n</code></pre>"),
            ["text~:<pre><code>if a &lt; b {\n    go()\n}</code></pre>"]
        );
    }
}
