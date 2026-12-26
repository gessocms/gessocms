//! The block editor of WordPress. A block is written between comments:
//! `<!-- wp:heading {"level":3} --><h3>…</h3><!-- /wp:heading -->`.

use super::{at, has_ground, length, number, placed, sides, text_at, Page};
use crate::import::migrate::blocks::{align_of, first, html_of, put, Style, Top};
use crate::import::migrate::markup::{self, Element, Node as Markup};
use gesso_core::content::Node;
use serde_json::{json, Value};

/// Blocks in each other. Deeper marks are read as if they were not there.
const MAX_DEPTH: usize = 40;
const MAX_ATTRS: usize = 256 * 1024;

struct Block<'a> {
    /// Without `core/`.
    name: &'a str,
    attrs: Value,
    /// Everything between its marks.
    source: &'a str,
    inner: Vec<Part<'a>>,
}

enum Part<'a> {
    Html(&'a str),
    Block(Block<'a>),
}

impl<'a> Block<'a> {
    fn blocks(&self) -> impl Iterator<Item = &Block<'a>> {
        self.inner.iter().filter_map(|part| match part {
            Part::Block(block) => Some(block),
            Part::Html(_) => None,
        })
    }

    /// Its own HTML without that of the blocks in it.
    fn own(&self) -> String {
        let own = self.inner.iter().filter_map(|part| match part {
            Part::Html(html) => Some(*html),
            Part::Block(_) => None,
        });
        own.collect()
    }

    fn is_words(&self) -> bool {
        matches!(
            self.name,
            "paragraph"
                | "heading"
                | "list"
                | "list-item"
                | "image"
                | "quote"
                | "code"
                | "preformatted"
                | "verse"
                | "table"
                | "embed"
                | "video"
                | "audio"
                | "file"
                | "separator"
                | "footnotes"
                | "freeform"
                | "more"
                | "nextpage"
                | "gallery"
                | "shortcode"
                | "html"
        ) || self.name.starts_with("core-embed/")
    }
}

struct Mark<'a> {
    name: &'a str,
    attrs: Value,
    is_end: bool,
    is_empty: bool,
}

/// The mark in a comment, `wp:name {…}` or `/wp:name`.
fn mark(comment: &str) -> Option<Mark<'_>> {
    let text = comment.trim();
    let (is_end, text) = match text.strip_prefix('/') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let text = text.strip_prefix("wp:")?;
    let (is_empty, text) = match text.strip_suffix('/') {
        Some(rest) => (true, rest.trim_end()),
        None => (false, text),
    };
    let len = text
        .find(|c: char| c.is_ascii_whitespace() || c == '{')
        .unwrap_or(text.len());
    let (name, attrs) = text.split_at(len);
    let attrs = attrs.trim();
    let attrs = match attrs.len() <= MAX_ATTRS && attrs.starts_with('{') {
        true => serde_json::from_str(attrs).unwrap_or_default(),
        false => Value::Null,
    };
    (!name.is_empty()).then(|| Mark {
        name: name.strip_prefix("core/").unwrap_or(name),
        attrs,
        is_end,
        is_empty,
    })
}

struct Open<'a> {
    block: Block<'a>,
    /// Where its content starts.
    from: usize,
}

fn parse(source: &str) -> Vec<Part<'_>> {
    let mut top = Vec::new();
    let mut open: Vec<Open<'_>> = Vec::new();
    // Starts that were left out, so that their ends are as well.
    let mut flat = 0;
    let (mut at, mut shown) = (0, 0);
    while let Some(start) = source[at..].find("<!--").map(|i| at + i) {
        // `<!-->` ends before it has begun.
        let Some(end) = source[start + 4..].find("-->").map(|i| start + 4 + i) else {
            break;
        };
        let after = end + 3;
        at = after;
        let Some(mark) = mark(&source[start + 4..end]) else {
            continue;
        };
        let into = open.last_mut().map_or(&mut top, |o| &mut o.block.inner);
        if start > shown {
            into.push(Part::Html(&source[shown..start]));
        }
        shown = after;
        if mark.is_end {
            if flat > 0 {
                flat -= 1;
                continue;
            }
            let Some(depth) = open.iter().rposition(|o| o.block.name == mark.name) else {
                continue;
            };
            // Whatever nobody closed ends here as well.
            while open.len() > depth {
                close(&mut open, &mut top, source, start);
            }
            continue;
        }
        let block = Block {
            name: mark.name,
            attrs: mark.attrs,
            source: "",
            inner: Vec::new(),
        };
        if mark.is_empty {
            into.push(Part::Block(block));
        } else if open.len() >= MAX_DEPTH {
            flat += 1;
        } else {
            open.push(Open { block, from: after });
        }
    }
    let into = open.last_mut().map_or(&mut top, |o| &mut o.block.inner);
    if shown < source.len() {
        into.push(Part::Html(&source[shown..]));
    }
    while !open.is_empty() {
        close(&mut open, &mut top, source, source.len());
    }
    top
}

fn close<'a>(open: &mut Vec<Open<'a>>, top: &mut Vec<Part<'a>>, source: &'a str, end: usize) {
    if let Some(mut done) = open.pop() {
        done.block.source = source.get(done.from..end).unwrap_or("");
        let into = open.last_mut().map_or(top, |o| &mut o.block.inner);
        into.push(Part::Block(done.block));
    }
}

/// Whether the page is more than a text. A text with headings, lists and
/// pictures is easier to write on as one text.
pub fn is_drawn(content: &str) -> bool {
    let is_more = |comment: &str| {
        mark(comment).is_some_and(|m| {
            let block = Block {
                name: m.name,
                attrs: Value::Null,
                source: "",
                inner: Vec::new(),
            };
            !m.is_end && !block.is_words()
        })
    };
    let mut rest = content;
    while let Some(start) = rest.find("<!--") {
        rest = &rest[start + 4..];
        let Some(end) = rest.find("-->") else {
            return false;
        };
        if is_more(&rest[..end]) {
            return true;
        }
        rest = &rest[end..];
    }
    false
}

fn id_of(raw: &Value) -> u64 {
    let text = raw.as_str().and_then(|s| s.parse().ok());
    raw.as_u64().or(text).unwrap_or(0)
}

fn space(raw: &Value) -> Option<String> {
    let text = length(raw)?;
    let step = text.strip_prefix("var:preset|spacing|").or_else(|| {
        let rest = text.strip_prefix("var(--wp--preset--spacing--")?;
        rest.strip_suffix(')')
    });
    let Some(step) = step else {
        return Some(text);
    };
    let name = match step.parse::<u32>().unwrap_or(50) {
        0..=20 => "xs",
        21..=30 => "s",
        31..=40 => "m",
        41..=50 => "l",
        51..=60 => "xl",
        61..=70 => "xxl",
        _ => "section",
    };
    Some(format!("var(--site-space-{name})"))
}

impl Page<'_> {
    pub(super) fn gutenberg(&mut self, content: &str) -> Vec<Top> {
        let parts = parse(content);
        let mut out = Vec::new();
        let mut words = String::new();
        for part in &parts {
            match part {
                Part::Html(html) if html.trim().is_empty() => {}
                Part::Block(block) if !self.is_plain(block) => {
                    let said = self.words(&mut words);
                    out.extend(said.into_iter().map(Top::Loose));
                    out.extend(self.top(block));
                }
                // Written before there were blocks: line breaks count.
                Part::Html(html) => {
                    let said = self.words(&mut words);
                    out.extend(said.into_iter().map(Top::Loose));
                    let old = self.raw(html, true, &Style::new());
                    out.extend(old.into_iter().map(Top::Loose));
                }
                Part::Block(block) => words.push_str(block.source),
            }
        }
        let said = self.words(&mut words);
        out.extend(said.into_iter().map(Top::Loose));
        out
    }

    /// Paragraphs and lists without a look of their own share one text.
    fn words(&mut self, html: &mut String) -> Vec<Node> {
        let html = std::mem::take(html);
        self.raw(&html, false, &Style::new())
    }

    fn is_plain(&self, block: &Block<'_>) -> bool {
        let is_text = matches!(
            block.name,
            "paragraph"
                | "list"
                | "code"
                | "preformatted"
                | "verse"
                | "table"
                | "file"
                | "footnotes"
        );
        is_text
            && self.look(&block.attrs).is_empty()
            && block.attrs["align"].as_str() != Some("center")
    }

    /// What a block says about its look, in our words.
    fn look(&self, attrs: &Value) -> Style {
        let mut style = Style::new();
        let theme = self.blocks.theme;
        let own = &attrs["style"];
        let color = |slug: &Value, value: &Value| {
            let named = slug.as_str().and_then(|s| theme.named(s));
            named.or_else(|| theme.color(value.as_str()?))
        };
        if let Some(back) = color(&attrs["backgroundColor"], at(own, &["color", "background"])) {
            put(&mut style, "background-color", &back);
        }
        if let Some(text) = color(&attrs["textColor"], at(own, &["color", "text"])) {
            put(&mut style, "color", &text);
        }
        put(
            &mut style,
            "background-image",
            text_at(own, &["color", "gradient"]),
        );
        let size = attrs["fontSize"].as_str().and_then(|s| theme.size(s));
        let size = size.or_else(|| {
            let own = length(at(own, &["typography", "fontSize"]))?;
            Some(theme.size(&own).unwrap_or(own))
        });
        if let Some(size) = size {
            put(&mut style, "font-size", &size);
        }
        for (key, name) in [
            ("font-weight", "fontWeight"),
            ("line-height", "lineHeight"),
            ("letter-spacing", "letterSpacing"),
            ("text-transform", "textTransform"),
            ("font-style", "fontStyle"),
        ] {
            let value = match at(own, &["typography", name]) {
                Value::Number(n) => n.to_string(),
                value => value.as_str().unwrap_or("").to_owned(),
            };
            put(&mut style, key, &value);
        }
        let align = ["textAlign", "align"]
            .iter()
            .find_map(|k| attrs[*k].as_str());
        let align = align.or_else(|| at(own, &["typography", "textAlign"]).as_str());
        if let Some(align) = align.filter(|a| matches!(*a, "center" | "right")) {
            put(&mut style, "text-align", align);
        }
        match at(own, &["spacing", "padding"]) {
            Value::Object(p) => {
                let side = |name: &str| p.get(name).and_then(space);
                sides(
                    &mut style,
                    "padding",
                    [side("top"), side("right"), side("bottom"), side("left")],
                );
            }
            value => {
                if let Some(all) = space(value) {
                    put(&mut style, "padding", &all);
                }
            }
        }
        if let Some(radius) = length(at(own, &["border", "radius"])) {
            put(&mut style, "border-radius", &radius);
        }
        if let Some(width) = length(at(own, &["border", "width"])) {
            put(&mut style, "border-width", &width);
            put(&mut style, "border-style", "solid");
            let line = color(&attrs["borderColor"], at(own, &["border", "color"]));
            if let Some(line) = line {
                put(&mut style, "border-color", &line);
            }
        }
        style
    }

    /// A block that stands at the top of the page.
    fn top(&mut self, block: &Block<'_>) -> Vec<Top> {
        let is_box =
            matches!(
                block.name,
                "group" | "cover" | "columns" | "media-text" | "column"
            ) || (!block.is_words() && block.blocks().next().is_some() && block.name != "buttons");
        if !is_box {
            let nodes = self.block(block);
            return nodes.into_iter().map(placed).collect();
        }
        // Groups that only hold others would hide the bands in them.
        let is_wrapper = block.name == "group"
            && self.look(&block.attrs).is_empty()
            && text_at(&block.attrs, &["layout", "type"]) != "flex"
            && text_at(&block.attrs, &["layout", "type"]) != "grid"
            && block
                .blocks()
                .any(|b| matches!(b.name, "group" | "cover" | "columns" | "media-text"));
        if is_wrapper {
            let inner = block.blocks().flat_map(|b| self.top(b)).collect();
            return inner;
        }
        self.block(block)
            .into_iter()
            .filter_map(|mut node| {
                if node.kind != "container" {
                    return Some(placed(node));
                }
                let is_wide = matches!(block.name, "columns" | "media-text")
                    || block.blocks().any(|b| !b.is_words() && b.name != "buttons");
                let width = match (text_at(&block.attrs, &["layout", "contentSize"]), is_wide) {
                    ("", true) => "var(--site-width-wide)",
                    ("", false) => "42em",
                    (own, _) => own,
                };
                let width = width.to_owned();
                let mut style = std::mem::take(&mut node.style);
                if has_ground(&node)
                    || style.contains_key("background-color")
                    || block.name == "cover"
                {
                    return self.ground(node, style, &width).map(Top::Band);
                }
                let is_stack = style.get("display").is_some_and(|d| d == "flex")
                    && style.get("flex-direction").is_some_and(|d| d == "column");
                if !is_stack {
                    node.style = style;
                    return self
                        .blocks
                        .band(Style::new(), "var(--site-width-wide)", vec![node])
                        .map(Top::Band);
                }
                for key in ["display", "flex-direction", "gap", "align-items"] {
                    style.remove(key);
                }
                self.blocks
                    .band(style, &width, node.children)
                    .map(Top::Band)
            })
            .collect()
    }

    /// A band with a colour or a picture behind it.
    fn ground(&mut self, node: Node, mut style: Style, width: &str) -> Option<Node> {
        let mut children = node.children;
        let is_behind = |n: &Node| n.style.get("z-index").is_some_and(|z| z == "-1");
        let from = children
            .iter()
            .position(|n| !is_behind(n))
            .unwrap_or(children.len());
        let rest = children.split_off(from);
        let is_columns = style.get("display").is_some_and(|d| d == "grid");
        let mut inner = Style::new();
        for key in [
            "display",
            "flex-direction",
            "gap",
            "align-items",
            "grid-template-columns",
            "tablet:grid-template-columns",
            "mobile:grid-template-columns",
        ] {
            if let Some(value) = style.remove(key) {
                inner.insert(key.into(), value);
            }
        }
        let rest = match is_columns {
            true => vec![self.blocks.node("container", inner, rest)],
            false => rest,
        };
        if let Some(height) = style.get("min-height").cloned() {
            style.insert("min-height".into(), height);
            style.insert("display".into(), json!("flex"));
            style.insert("flex-direction".into(), json!("column"));
            style.insert("justify-content".into(), json!("center"));
        }
        let rest = match rest.is_empty() {
            true => vec![self.blocks.space("var(--site-space-section)")?],
            false => rest,
        };
        let mut band = self.blocks.band(style, width, rest)?;
        children.append(&mut band.children);
        band.children = children;
        Some(band)
    }

    fn inside(&mut self, block: &Block<'_>) -> Vec<Node> {
        let mut out = Vec::new();
        let mut words = String::new();
        for inner in block.blocks() {
            if self.is_plain(inner) {
                words.push_str(inner.source);
                continue;
            }
            out.extend(self.words(&mut words));
            out.extend(self.block(inner));
        }
        out.extend(self.words(&mut words));
        out
    }

    fn block(&mut self, block: &Block<'_>) -> Vec<Node> {
        let attrs = &block.attrs;
        let name = block
            .name
            .strip_prefix("core-embed/")
            .map_or(block.name, |_| "embed");
        let one = |node: Option<Node>| node.into_iter().collect::<Vec<_>>();
        match name {
            "paragraph" | "list" | "code" | "preformatted" | "verse" | "table" | "file"
            | "footnotes" | "html" => {
                let mut look = self.look(attrs);
                let is_box = ["background-color", "border-width", "padding"]
                    .iter()
                    .any(|k| look.contains_key(*k));
                if is_box {
                    look.entry("padding")
                        .or_insert(json!("var(--site-space-m)"));
                }
                self.raw(block.source, false, &look)
            }
            "freeform" | "shortcode" => self.raw(block.source, true, &Style::new()),
            "heading" | "post-title" | "site-title" => {
                let nodes = markup::parse(block.source);
                let is_heading = |e: &Element| {
                    crate::import::migrate::blocks::level_of(&e.tag).is_some() || e.tag == "p"
                };
                let Some(e) = first(&nodes, &is_heading) else {
                    return Vec::new();
                };
                let level = crate::import::migrate::blocks::level_of(&e.tag);
                let level = level.or_else(|| attrs["level"].as_u64()?.try_into().ok());
                let look = self.look(attrs);
                one(self.blocks.heading_of(level.unwrap_or(2), e, look))
            }
            "image" => one(self.image(block)),
            "gallery" => {
                let nodes = markup::parse(block.source);
                let mut images = Vec::new();
                pictures(&nodes, &mut images);
                let columns = attrs["columns"].as_u64().unwrap_or(3) as usize;
                let list: Vec<Node> = images
                    .into_iter()
                    .take(500)
                    .filter_map(|e| self.img(e, None, Style::new()))
                    .collect();
                one(self.blocks.gallery(list, columns))
            }
            "buttons" => {
                let list: Vec<Node> = block.blocks().filter_map(|b| self.button(b)).collect();
                let justify = match text_at(attrs, &["layout", "justifyContent"]) {
                    "center" => Some("center"),
                    "right" => Some("flex-end"),
                    "space-between" => Some("space-between"),
                    _ if attrs["align"] == "center" => Some("center"),
                    _ => None,
                };
                one(self.blocks.row(list, justify))
            }
            "button" => one(self.button(block)),
            "separator" => vec![self.blocks.divider()],
            "spacer" => {
                let height = space(&attrs["height"]).unwrap_or_else(|| "100px".into());
                one(self.blocks.space(&height))
            }
            "quote" | "pullquote" => one(self.quotation(block)),
            "details" => {
                let nodes = markup::parse(&block.own());
                let title = first(&nodes, &|e| e.tag == "summary");
                let title = title
                    .map(|e| markup::text_of(&e.children))
                    .unwrap_or_default();
                let children = self.inside(block);
                let is_open = attrs["showContent"] == json!(true);
                one(self.blocks.fold(&title, is_open, children))
            }
            "embed" | "video" | "audio" => {
                let nodes = markup::parse(block.source);
                let player = first(&nodes, &|e| matches!(e.tag.as_str(), "video" | "audio"));
                let url = match (attrs["url"].as_str(), player) {
                    (Some(url), _) => url.to_owned(),
                    (None, Some(e)) => e.attr("src").unwrap_or("").to_owned(),
                    (None, None) => String::new(),
                };
                let caption = first(&nodes, &|e| e.tag == "figcaption");
                let caption = caption.map(|c| html_of(&c.children)).unwrap_or_default();
                match self.blocks.embed(&url, "") {
                    Some(node) => vec![self.blocks.captioned(node, &caption)],
                    None => self.raw(block.source, false, &Style::new()),
                }
            }
            "columns" => {
                let look = self.look(attrs);
                let columns = self.columns(block);
                one(self.blocks.columns(look, columns))
            }
            "cover" => one(self.cover(block)),
            "media-text" => one(self.media_text(block)),
            "group" | "column" => one(self.group(block)),
            "social-links" => {
                let list: Vec<Node> = block
                    .blocks()
                    .filter_map(|b| {
                        let service = text_at(&b.attrs, &["service"]).to_owned();
                        let url = text_at(&b.attrs, &["url"]).to_owned();
                        let mut style = Style::new();
                        put(&mut style, "font-size", "24px");
                        self.blocks.icon(&service, &url, style)
                    })
                    .collect();
                if list.is_empty() {
                    return Vec::new();
                }
                let mut style = Style::new();
                for (key, value) in [
                    ("display", "flex"),
                    ("flex-wrap", "wrap"),
                    ("gap", "var(--site-space-m)"),
                ] {
                    put(&mut style, key, value);
                }
                vec![self.blocks.node("social-links", style, list)]
            }
            // A form that visitors see at the address of the old site.
            "gesso/form" => {
                let fields = serde_json::from_value(attrs["fields"].clone()).unwrap_or_default();
                one(self.form("", fields))
            }
            // The plugins draw these only when the page is shown.
            "contact-form-7/contact-form-selector"
            | "wpforms/form-selector"
            | "gravityforms/form" => {
                let code = match block.name.split_once('/') {
                    _ if self.has_form(block.source) => block.source.to_owned(),
                    Some(("wpforms", _)) => {
                        format!("[wpforms id=\"{}\"]", id_of(&attrs["formId"]))
                    }
                    Some(("gravityforms", _)) => {
                        format!("[gravityform id=\"{}\"]", id_of(&attrs["formId"]))
                    }
                    _ => format!("[contact-form-7 id=\"{}\"]", id_of(&attrs["id"])),
                };
                self.raw(&code, false, &Style::new())
            }
            "search" => vec![self.blocks.node("search", Style::new(), Vec::new())],
            "more" | "nextpage" => Vec::new(),
            _ if block.blocks().next().is_some() => {
                // A box of a plugin. What it holds are blocks we may know.
                one(self.group(block))
            }
            other if block.source.trim().is_empty() => {
                self.blocks.lost(
                    other,
                    "This block has no content of its own in the export and was left out.",
                );
                Vec::new()
            }
            other => {
                self.blocks.lost(
                    other,
                    "There is no block like it here. Its words and pictures stay.",
                );
                self.raw(block.source, false, &Style::new())
            }
        }
    }

    fn group(&mut self, block: &Block<'_>) -> Option<Node> {
        let attrs = &block.attrs;
        let mut look = self.look(attrs);
        if let Some(gap) = space(at(attrs, &["style", "spacing", "blockGap"])) {
            put(&mut look, "gap", &gap);
        }
        let children = self.inside(block);
        let kind = text_at(attrs, &["layout", "type"]);
        let is_row = kind == "flex" && text_at(attrs, &["layout", "orientation"]) != "vertical";
        if kind == "grid" {
            let columns = attrs["layout"]["columnCount"]
                .as_u64()
                .unwrap_or(3)
                .clamp(1, 6) as usize;
            let share = children.len().div_ceil(columns).max(1);
            if share == 1 {
                let list = children.into_iter().map(|n| (1.0, n)).collect();
                return self.blocks.columns(look, list);
            }
            put(&mut look, "display", "grid");
            put(
                &mut look,
                "grid-template-columns",
                &format!("repeat({columns}, minmax(0, 1fr))"),
            );
            put(&mut look, "mobile:grid-template-columns", "minmax(0, 1fr)");
            return self.blocks.stack(look, children);
        }
        if is_row {
            put(&mut look, "display", "flex");
            put(&mut look, "flex-direction", "row");
            put(&mut look, "flex-wrap", "wrap");
            put(&mut look, "align-items", "center");
            let justify = match text_at(attrs, &["layout", "justifyContent"]) {
                "center" => "center",
                "right" => "flex-end",
                "space-between" => "space-between",
                _ => "flex-start",
            };
            put(&mut look, "justify-content", justify);
        }
        if look.is_empty() && children.len() == 1 {
            return children.into_iter().next();
        }
        self.blocks.stack(look, children)
    }

    fn columns(&mut self, block: &Block<'_>) -> Vec<(f64, Node)> {
        let total = block.blocks().count().max(1) as f64;
        let mut out = Vec::new();
        for column in block.blocks() {
            let share = number(&column.attrs["width"]).filter(|n| (1.0..=100.0).contains(n));
            let mut look = self.look(&column.attrs);
            match text_at(&column.attrs, &["verticalAlignment"]) {
                "center" => put(&mut look, "align-self", "center"),
                "bottom" => put(&mut look, "align-self", "flex-end"),
                _ => {}
            }
            let has_ground = look.contains_key("background-color");
            if has_ground {
                look.entry("padding")
                    .or_insert(json!("var(--site-space-l)"));
            }
            let children = self.inside(column);
            let node = self.blocks.stack(look, children);
            // An empty column keeps the others where they were.
            let node =
                node.unwrap_or_else(|| self.blocks.node("container", Style::new(), Vec::new()));
            out.push((share.unwrap_or(100.0 / total), node));
        }
        match out.iter().all(|(_, n)| n.children.is_empty()) {
            true => Vec::new(),
            false => out,
        }
    }

    fn cover(&mut self, block: &Block<'_>) -> Option<Node> {
        let attrs = &block.attrs;
        let mut look = self.look(attrs);
        let theme = self.blocks.theme;
        let over = attrs["overlayColor"].as_str().and_then(|s| theme.named(s));
        let over = over
            .or_else(|| theme.color(attrs["customOverlayColor"].as_str()?))
            .unwrap_or_else(|| "#000000".into());
        let own = markup::parse(&block.own());
        let image = first(&own, &|e| e.tag == "img").and_then(|e| e.attr("src"));
        let src = image
            .or_else(|| attrs["url"].as_str())
            .unwrap_or("")
            .to_owned();
        let unit = attrs["minHeightUnit"].as_str().unwrap_or("px");
        if let Some(height) = number(&attrs["minHeight"]) {
            put(&mut look, "min-height", &format!("{height}{unit}"));
        } else {
            put(&mut look, "min-height", "430px");
        }
        if attrs["isDark"] != json!(false) {
            look.entry("color").or_insert(json!("#ffffff"));
        }
        look.entry("text-align").or_insert(json!("center"));
        if !text_at(attrs, &["contentPosition"]).is_empty()
            && !text_at(attrs, &["contentPosition"]).contains("center center")
        {
            look.remove("text-align");
        }
        let share = attrs["dimRatio"].as_f64().unwrap_or(50.0).clamp(0.0, 100.0);
        let mut children = self.inside(block);
        if children.is_empty() {
            children.extend(self.blocks.space("var(--site-space-xl)"));
        }
        if src.is_empty() {
            put(&mut look, "background-color", &over);
            return self.blocks.stack(look, children);
        }
        let mut node = self.blocks.stack(look, children)?;
        let over = format!("color-mix(in srgb, {over} {share}%, transparent)");
        let over = (share > 0.0).then_some(over);
        let known = attrs["id"].as_u64().and_then(|id| self.library.upload(id));
        let src = known.map_or(src, |(url, ..)| url.to_owned());
        self.blocks.behind(&mut node, &src, over.as_deref());
        Some(node)
    }

    fn media_text(&mut self, block: &Block<'_>) -> Option<Node> {
        let attrs = &block.attrs;
        let own = markup::parse(&block.own());
        let mut style = Style::new();
        put(&mut style, "width", "100%");
        let image = first(&own, &|e| e.tag == "img");
        let media = match image {
            Some(e) => self.img(e, attrs["mediaId"].as_u64(), style),
            None => {
                let film = first(&own, &|e| e.tag == "video").and_then(|e| e.attr("src"));
                film.map(str::to_owned)
                    .and_then(|src| self.blocks.embed(&src, ""))
            }
        };
        let children = self.inside(block);
        let mut look = Style::new();
        put(&mut look, "align-self", "center");
        let words = self.blocks.stack(look, children);
        let width = number(&attrs["mediaWidth"])
            .unwrap_or(50.0)
            .clamp(10.0, 90.0);
        let mut columns: Vec<(f64, Node)> = Vec::new();
        columns.extend(media.map(|m| (width, m)));
        columns.extend(words.map(|w| (100.0 - width, w)));
        if attrs["mediaPosition"] == "right" {
            columns.reverse();
        }
        let look = self.look(attrs);
        self.blocks.columns(look, columns)
    }

    fn image(&mut self, block: &Block<'_>) -> Option<Node> {
        let attrs = &block.attrs;
        let nodes = markup::parse(block.source);
        let e = first(&nodes, &|e| e.tag == "img")?;
        let mut style = Style::new();
        if let Some(width) = length(&attrs["width"]) {
            put(&mut style, "width", &width);
        }
        match attrs["align"].as_str() {
            Some("full" | "wide") => put(&mut style, "width", "100%"),
            Some("center") => put(&mut style, "margin", "0 auto"),
            _ => {}
        }
        if let Some(radius) = length(at(attrs, &["style", "border", "radius"])) {
            put(&mut style, "border-radius", &radius);
        }
        if attrs["className"]
            .as_str()
            .is_some_and(|c| c.contains("is-style-rounded"))
        {
            put(&mut style, "border-radius", "var(--site-radius-full)");
        }
        let picture = self.img(e, attrs["id"].as_u64(), style)?;
        let href = first(&nodes, &|e| e.tag == "a").and_then(|a| a.attr("href"));
        let is_own = |href: &str| crate::import::migrate::infer::is_image(href);
        let picture = match href.filter(|h| !is_own(h)) {
            Some(href) => self.blocks.leading(picture, href),
            None => picture,
        };
        let caption = first(&nodes, &|e| e.tag == "figcaption");
        let caption = caption.map(|c| html_of(&c.children)).unwrap_or_default();
        Some(self.blocks.captioned(picture, &caption))
    }

    fn img(&mut self, e: &Element, id: Option<u64>, style: Style) -> Option<Node> {
        let class = e.attr("class").unwrap_or("");
        let named = class
            .split_whitespace()
            .find_map(|c| c.strip_prefix("wp-image-"));
        let id = id.or_else(|| named?.parse().ok());
        let src = ["data-src", "data-lazy-src", "src"]
            .iter()
            .find_map(|k| e.attr(k))
            .unwrap_or("");
        self.picture(id, src, e.attr("alt").unwrap_or(""), style)
    }

    fn button(&mut self, block: &Block<'_>) -> Option<Node> {
        let nodes = markup::parse(block.source);
        let link = first(&nodes, &|e| matches!(e.tag.as_str(), "a" | "button"))?;
        let is_outline = block.attrs["className"]
            .as_str()
            .is_some_and(|c| c.contains("is-style-outline"));
        let mut look = self.look(&block.attrs);
        look.remove("text-align");
        let label = html_of(&link.children);
        let href = link.attr("href").unwrap_or("").to_owned();
        let kind = if is_outline { "second" } else { "main" };
        self.blocks.button(&label, &href, kind, look)
    }

    fn quotation(&mut self, block: &Block<'_>) -> Option<Node> {
        let nodes = markup::parse(block.source);
        let by = first(&nodes, &|e| e.tag == "cite");
        let by = by.map(|e| html_of(&e.children)).unwrap_or_default();
        fn without(nodes: &[Markup]) -> Vec<Markup> {
            let kept = nodes
                .iter()
                .filter(|n| !matches!(n, Markup::Element(e) if e.tag == "cite"));
            kept.map(|n| match n {
                Markup::Element(e) => Markup::Element(Element {
                    children: without(&e.children),
                    ..e.clone()
                }),
                other => other.clone(),
            })
            .collect()
        }
        let nodes = without(&nodes);
        let quote = first(&nodes, &|e| e.tag == "blockquote");
        let words = match quote {
            Some(e) => html_of(&e.children),
            None => html_of(&nodes),
        };
        let align = quote.and_then(align_of);
        let mut node = self.blocks.quote(&words, &by, None)?;
        if let Some(align) = align {
            put(&mut node.style, "text-align", align);
        }
        Some(node)
    }
}

fn pictures<'n>(nodes: &'n [Markup], out: &mut Vec<&'n Element>) {
    for node in nodes {
        if let Markup::Element(e) = node {
            match e.tag == "img" {
                true => out.push(e),
                false => pictures(&e.children, out),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_comment_that_ends_before_it_begins_is_none() {
        for source in [
            "<!-->",
            "<!--->",
            "a<!--><!-- wp:more -->b",
            "<!--",
            "<!-- wp:",
        ] {
            parse(source);
        }
        assert_eq!(parse("<!-- wp:more /-->").len(), 1);
    }
}
