//! Pages of a page builder as sections and blocks of ours. Every reader of a
//! builder says here what it found, so that the same thing looks the same,
//! whichever tool drew it.

use super::assets::Assets;
use super::bundle::Layout;
use super::markup::{self, Element, Node as Markup};
use super::notes::NoteKind;
use super::pieces::{pieces, split};
use super::richtext::{self, Options};
use super::theme::Theme;
use crate::import::html::icon_called;
use gesso_core::changes::{NodeExtras, MAX_CHILDREN};
use gesso_core::content::{new_id, Node};
use gesso_core::css::sanitize_style;
use serde_json::{json, Map, Value};

/// A page holds 2048 blocks. What is around them needs a few as well.
const MAX_NODES: usize = 1800;
/// Boxes in each other. What is deeper stays, without a box of its own.
const MAX_DEPTH: usize = 24;
/// Bytes of one text block. The editor sends a block as one change, and takes
/// up to 32 KB.
pub const MAX_BLOCK: usize = 24 * 1024;
const MAX_TEXT: usize = 700 * 1024;
const MAX_LINE: usize = 500;

pub type Style = Map<String, Value>;

/// Add `key: value` unless it is nothing a block can be styled with.
pub fn put(style: &mut Style, key: &str, value: &str) {
    if let Some(value) = sanitize_style(key, value) {
        style.insert(key.to_owned(), json!(value));
    }
}

fn styled(pairs: &[(&str, &str)]) -> Style {
    let mut style = Style::new();
    for (key, value) in pairs {
        style.insert((*key).to_owned(), json!(value));
    }
    style
}

const PADDING: &[(&str, &str)] = &[
    ("padding", "var(--site-space-xxl) var(--site-gutter)"),
    ("mobile:padding", "var(--site-space-xl) var(--site-gutter)"),
];

/// A block at the top of a page: a band of its own, or one of several that
/// share a column.
pub enum Top {
    Band(Node),
    Loose(Node),
}

pub struct Blocks<'a> {
    pub assets: &'a mut Assets,
    pub theme: &'a Theme,
    extras: NodeExtras,
    left: usize,
    bytes: usize,
}

impl<'a> Blocks<'a> {
    pub fn new(assets: &'a mut Assets, theme: &'a Theme) -> Self {
        Self {
            assets,
            theme,
            extras: NodeExtras::new(),
            left: MAX_NODES,
            bytes: 0,
        }
    }

    /// Whether the page is larger than a page can be.
    fn is_full(&self) -> bool {
        self.left == 0 || self.bytes > MAX_TEXT
    }

    pub fn node(&mut self, kind: &str, style: Style, children: Vec<Node>) -> Node {
        self.left = self.left.saturating_sub(1);
        Node {
            id: new_id(),
            kind: kind.to_owned(),
            style,
            text: None,
            binding: None,
            children,
        }
    }

    pub fn say(&mut self, node: &Node, key: &str, value: Value) {
        let own = self.extras.entry(node.id.clone()).or_default();
        own.insert(key.to_owned(), value);
    }

    fn said(&self, node: &Node, key: &str) -> Option<&Value> {
        self.extras.get(&node.id)?.get(key)
    }

    fn words_of(&mut self, node: &mut Node, text: String) {
        self.bytes += text.len();
        node.text = Some(text);
    }

    /// Something no block of ours stands for.
    pub fn lost(&mut self, name: &str, detail: &str) {
        self.assets.note(NoteKind::Block, name, detail);
    }

    /// Text without markup, or the HTML of one line. The flag says which.
    fn line(&mut self, html: &str) -> Option<(String, bool)> {
        if !html.contains(['<', '&']) {
            let text = html.split_whitespace().collect::<Vec<_>>().join(" ");
            return (!text.is_empty()).then_some((text, false));
        }
        let clean = richtext::clean(html, Options::default(), self.assets);
        let mut lines = Vec::new();
        for piece in pieces(&clean) {
            let inner = piece
                .strip_prefix('<')
                .and_then(|rest| rest.split_once('>'))
                .filter(|(tag, _)| matches!(*tag, "p" | "h2" | "h3" | "h4"))
                .and_then(|(_, rest)| Some(rest.rsplit_once("</")?.0));
            match inner {
                Some(inner) => lines.push(inner.to_owned()),
                None => lines.push(markup::escape_text(&markup::plain(piece))),
            }
        }
        lines.retain(|l| !l.trim().is_empty());
        let html = lines.join("<br>");
        if html.is_empty() {
            return None;
        }
        Some(match html.contains('<') {
            true => (html, true),
            false => (markup::plain(&html), false),
        })
    }

    pub fn heading(&mut self, level: u8, html: &str, mut style: Style) -> Option<Node> {
        let (text, is_rich) = self.line(html)?;
        let level = level.clamp(1, 6);
        style.entry("margin").or_insert(json!("0"));
        let mut node = self.node("heading", style, Vec::new());
        self.say(&node, "level", json!(level));
        let look = match level {
            1 => "title",
            2 => "heading",
            _ => "subheading",
        };
        self.say(&node, "look", json!(look));
        if is_rich {
            self.say(&node, "rich", json!(true));
        }
        self.words_of(&mut node, text);
        Some(node)
    }

    /// One line in a small, large or usual size.
    pub fn text(&mut self, html: &str, look: Option<&str>, mut style: Style) -> Option<Node> {
        let (text, is_rich) = self.line(html)?;
        style.entry("margin").or_insert(json!("0"));
        let mut node = self.node("text", style, Vec::new());
        if let Some(look) = look {
            self.say(&node, "look", json!(look));
        }
        if is_rich {
            self.say(&node, "rich", json!(true));
        }
        self.words_of(&mut node, text);
        Some(node)
    }

    /// Cleaned HTML that stays one text with its paragraphs and lists.
    fn article(&mut self, html: &str, style: &Style, out: &mut Vec<Node>) {
        for part in split(html, MAX_BLOCK) {
            let mut style = style.clone();
            style.insert("width".into(), json!("100%"));
            let mut node = self.node("text", style, Vec::new());
            self.say(&node, "rich", json!(true));
            self.words_of(&mut node, part);
            out.push(node);
        }
    }

    /// Any HTML: headings, pictures and films as blocks of their own, and what
    /// is between them as texts.
    pub fn flow(&mut self, html: &str, autop: bool, style: &Style) -> Vec<Node> {
        let nodes = markup::parse(html);
        self.flow_nodes(&nodes, html.len(), autop, style)
    }

    pub fn flow_nodes(
        &mut self,
        nodes: &[Markup],
        size: usize,
        autop: bool,
        style: &Style,
    ) -> Vec<Node> {
        let mut out = Vec::new();
        let mut from = 0;
        let nodes = unwrapped(nodes);
        for (at, node) in nodes.iter().enumerate() {
            let Markup::Element(e) = node else { continue };
            let Some(level) = level_of(&e.tag) else {
                continue;
            };
            self.cleaned(&nodes[from..at], size, autop, style, &mut out);
            from = at + 1;
            out.extend(self.heading_of(level, e, style.clone()));
        }
        self.cleaned(&nodes[from..], size, autop, style, &mut out);
        out
    }

    pub fn heading_of(&mut self, level: u8, e: &Element, mut style: Style) -> Option<Node> {
        if let Some(align) = align_of(e) {
            put(&mut style, "text-align", align);
        }
        let html = html_of(&e.children);
        self.heading(level, &html, style)
    }

    fn cleaned(
        &mut self,
        nodes: &[Markup],
        size: usize,
        autop: bool,
        style: &Style,
        out: &mut Vec<Node>,
    ) {
        if nodes.is_empty() {
            return;
        }
        let html = richtext::clean_nodes(
            nodes,
            size,
            Options {
                autop,
                titles: false,
            },
            self.assets,
        );
        let mut text = String::new();
        for piece in pieces(&html) {
            let block = match piece.starts_with("<figure") {
                true => self.figure(piece),
                false => None,
            };
            let Some(block) = block else {
                text.push_str(piece);
                continue;
            };
            self.article(&std::mem::take(&mut text), style, out);
            out.push(block);
        }
        self.article(&text, style, out);
    }

    /// A picture or a player that [`richtext`] wrote.
    fn figure(&mut self, html: &str) -> Option<Node> {
        let nodes = markup::parse(html);
        let [Markup::Element(figure)] = nodes.as_slice() else {
            return None;
        };
        let caption = first(&figure.children, &|e| e.tag == "figcaption");
        let caption = caption.map(|c| html_of(&c.children)).unwrap_or_default();
        if let Some(url) = figure.attr("data-embed") {
            let embed = self.embed(url, "")?;
            return Some(self.captioned(embed, &caption));
        }
        let image = first(&figure.children, &|e| e.tag == "img")?;
        let link = first(&figure.children, &|e| e.tag == "a").and_then(|a| a.attr("href"));
        // It is a key of a file already.
        let key = image.attr("src")?.to_owned();
        let alt = image.attr("alt").unwrap_or("");
        let mut picture = self.picture(key, alt, Style::new());
        if let Some(width) = image.attr("width").filter(|w| w.len() < 6) {
            put(&mut picture.style, "width", &format!("{width}px"));
        }
        let picture = match link.map(str::to_owned) {
            Some(href) => self.linked(picture, href),
            None => picture,
        };
        Some(self.captioned(picture, &caption))
    }

    pub fn picture(&mut self, key: String, alt: &str, mut style: Style) -> Node {
        for (name, value) in [("max-width", "100%"), ("height", "auto")] {
            style.entry(name).or_insert(json!(value));
        }
        let node = self.node("image", style, Vec::new());
        self.say(&node, "src", json!(key));
        self.say(&node, "alt", json!(clip(alt)));
        node
    }

    /// A picture of the old site. `None` when nothing is at the address.
    pub fn image(&mut self, src: &str, alt: &str, style: Style) -> Option<Node> {
        let known = self.assets.media_ref(src, alt)?;
        Some(self.picture(known.key, &known.alt, style))
    }

    pub fn captioned(&mut self, node: Node, caption: &str) -> Node {
        let Some(words) = self.text(caption, Some("small"), Style::new()) else {
            return node;
        };
        let style = styled(&[
            ("display", "flex"),
            ("flex-direction", "column"),
            ("gap", "var(--site-space-s)"),
        ]);
        self.node("container", style, vec![node, words])
    }

    /// A box that leads somewhere as a whole. The words are in it.
    pub fn linked(&mut self, node: Node, href: String) -> Node {
        let link = self.node("link", Style::new(), vec![node]);
        self.say(&link, "href", json!(href));
        link
    }

    /// [`Self::linked`], for an address as the old site has it.
    pub fn leading(&mut self, node: Node, href: &str) -> Node {
        match self.assets.link(href) {
            Some(href) => self.linked(node, href),
            None => node,
        }
    }

    /// A button without an address is text to visitors, so it becomes one.
    pub fn button(&mut self, html: &str, href: &str, look: &str, style: Style) -> Option<Node> {
        let label = clip(&markup::plain(html));
        if label.is_empty() {
            return None;
        }
        let href = self.assets.link(href);
        if href.is_none() {
            self.lost(
                "button",
                "The button leads nowhere. Its words stay, and it needs an address.",
            );
        }
        let mut node = self.node("button", style, Vec::new());
        self.say(&node, "look", json!(look));
        self.say(&node, "href", json!(href.unwrap_or_else(|| "#".into())));
        self.words_of(&mut node, label);
        Some(node)
    }

    pub fn row(&mut self, mut nodes: Vec<Node>, justify: Option<&str>) -> Option<Node> {
        if nodes.len() < 2 && justify.is_none() {
            return nodes.pop();
        }
        if nodes.is_empty() {
            return None;
        }
        let mut style = styled(&[
            ("display", "flex"),
            ("flex-wrap", "wrap"),
            ("align-items", "center"),
            ("gap", "var(--site-space-s)"),
        ]);
        if let Some(justify) = justify {
            put(&mut style, "justify-content", justify);
        }
        let only = nodes.iter().all(|n| n.kind == "button");
        let kind = if only { "button-group" } else { "container" };
        Some(self.node(kind, style, nodes))
    }

    /// A film, a map or a booking calendar, or a link where we show nothing
    /// from that service.
    pub fn embed(&mut self, url: &str, title: &str) -> Option<Node> {
        let url = url.trim();
        if let Some(known) = gesso_render::parse_embed(url) {
            let node = self.node("embed", Style::new(), Vec::new());
            self.say(&node, "href", json!(url));
            if !title.is_empty() {
                self.say(&node, "text", json!(clip(title)));
            }
            drop(known);
            return Some(node);
        }
        let file = url.split(['?', '#']).next().unwrap_or("");
        let ending = file.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        let kind = match ending.as_str() {
            "mp4" | "webm" | "mov" | "m4v" => "video",
            "mp3" | "m4a" | "ogg" | "wav" => "audio",
            _ => return None,
        };
        let key = self.assets.media(url, "", "")?;
        let node = self.node(kind, Style::new(), Vec::new());
        self.say(&node, "src", json!(key));
        Some(node)
    }

    /// A map of an address.
    pub fn map(&mut self, address: &str) -> Option<Node> {
        let address = clip(&markup::plain(address));
        if address.is_empty() {
            return None;
        }
        let mut url = url::Url::parse("https://www.google.com/maps").ok()?;
        url.query_pairs_mut()
            .append_pair("q", &address)
            .append_pair("output", "embed");
        let node = self.embed(url.as_str(), &address)?;
        self.say(&node, "shows", json!("map"));
        Some(node)
    }

    /// The icon that means the same, by its name in another set:
    /// `fas fa-phone-alt`.
    pub fn icon(&mut self, name: &str, href: &str, mut style: Style) -> Option<Node> {
        let word = name.split_whitespace().last().unwrap_or("");
        let word = word.trim_start_matches("fa-");
        let Some(icon) = icon_called(word) else {
            if !word.is_empty() {
                self.assets.note(
                    NoteKind::Style,
                    word,
                    "This icon is not among the icons here, so it was left out.",
                );
            }
            return None;
        };
        style.entry("font-size").or_insert(json!("32px"));
        let node = self.node("icon", style, Vec::new());
        self.say(&node, "icon", json!(icon));
        if let Some(href) = self.assets.link(href) {
            self.say(&node, "href", json!(href));
            self.say(&node, "text", json!(super::build::label(icon)));
        }
        Some(node)
    }

    /// A form of the import, by its name there. See `BundleForm`.
    pub fn form(&mut self, key: &str) -> Node {
        let mut style = Style::new();
        put(&mut style, "width", "100%");
        let node = self.node("form", style, Vec::new());
        self.say(&node, "form", json!(key));
        node
    }

    pub fn divider(&mut self) -> Node {
        self.node("divider", Style::new(), Vec::new())
    }

    pub fn space(&mut self, height: &str) -> Option<Node> {
        let mut style = Style::new();
        put(&mut style, "height", height);
        (!style.is_empty()).then(|| self.node("spacer", style, Vec::new()))
    }

    pub fn fold(&mut self, title: &str, is_open: bool, children: Vec<Node>) -> Option<Node> {
        let title = clip(&markup::plain(title));
        if title.is_empty() {
            return None;
        }
        let mut node = self.node("accordion", Style::new(), children);
        if is_open {
            self.say(&node, "open", json!(true));
        }
        self.words_of(&mut node, title);
        Some(node)
    }

    pub fn tabs(&mut self, tabs: Vec<Node>) -> Option<Node> {
        if tabs.is_empty() {
            return None;
        }
        let node = self.node("tabs", Style::new(), tabs);
        self.say(&node, "repeats", json!("tab"));
        Some(node)
    }

    pub fn list(&mut self, lines: &[String], marks: &str) -> Option<Node> {
        let lines: Vec<Node> = lines
            .iter()
            .take(200)
            .filter_map(|line| self.text(line, None, Style::new()))
            .collect();
        if lines.is_empty() {
            return None;
        }
        let style = styled(&[
            ("display", "flex"),
            ("flex-direction", "column"),
            ("gap", "var(--site-space-s)"),
        ]);
        let node = self.node("list", style, lines);
        self.say(&node, "marks", json!(marks));
        self.say(&node, "repeats", json!("line"));
        Some(node)
    }

    pub fn quote(&mut self, words: &str, by: &str, picture: Option<Node>) -> Option<Node> {
        let said = self.text(words, Some("subheading"), Style::new())?;
        let mut children = vec![said];
        children.extend(picture);
        children.extend(self.text(by, Some("small"), Style::new()));
        let style = styled(&[
            ("display", "flex"),
            ("flex-direction", "column"),
            ("gap", "var(--site-space-s)"),
            ("padding-left", "var(--site-space-l)"),
            ("border-left", "3px solid var(--site-accent)"),
        ]);
        Some(self.node("quote", style, children))
    }

    pub fn gallery(&mut self, pictures: Vec<Node>, columns: usize) -> Option<Node> {
        let mut pictures = pictures;
        if pictures.len() < 2 {
            return pictures.pop();
        }
        for picture in &mut pictures {
            for (key, value) in [
                ("width", "100%"),
                ("aspect-ratio", "1"),
                ("object-fit", "cover"),
            ] {
                picture.style.insert(key.into(), json!(value));
            }
            picture.style.remove("height");
        }
        let mut style = styled(&[("display", "grid"), ("gap", "var(--site-space-s)")]);
        grid(&mut style, &vec![1.0; columns.clamp(1, 8)], true);
        let node = self.node("gallery", style, pictures);
        self.say(&node, "repeats", json!("picture"));
        Some(node)
    }

    /// A column of blocks. `None` when nothing is in it.
    pub fn stack(&mut self, mut style: Style, nodes: Vec<Node>) -> Option<Node> {
        if nodes.is_empty() {
            return None;
        }
        for (key, value) in [
            ("display", "flex"),
            ("flex-direction", "column"),
            ("gap", "var(--site-space-m)"),
        ] {
            style.entry(key).or_insert(json!(value));
        }
        let aligned = match style.get("text-align").and_then(Value::as_str) {
            Some("center") => Some("center"),
            Some("right" | "end") => Some("flex-end"),
            _ => None,
        };
        if let Some(aligned) = aligned {
            style.entry("align-items").or_insert(json!(aligned));
        }
        Some(self.node("container", style, nodes))
    }

    /// Columns next to each other, with their shares of the width.
    pub fn columns(&mut self, mut style: Style, columns: Vec<(f64, Node)>) -> Option<Node> {
        if columns.len() < 2 {
            let (_, only) = columns.into_iter().next()?;
            return match style.is_empty() {
                true => Some(only),
                false => self.stack(style, vec![only]),
            };
        }
        style.insert("display".into(), json!("grid"));
        style.entry("gap").or_insert(json!("var(--site-space-l)"));
        let shares: Vec<f64> = columns.iter().map(|(share, _)| *share).collect();
        grid(&mut style, &shares, false);
        let columns = columns.into_iter().map(|(_, node)| node).collect();
        Some(self.node("container", style, columns))
    }

    /// A band over the whole width with a column in its middle.
    pub fn band(&mut self, mut style: Style, width: &str, nodes: Vec<Node>) -> Option<Node> {
        if nodes.is_empty() {
            return None;
        }
        for (key, value) in PADDING {
            style.entry(*key).or_insert(json!(value));
        }
        let mut column = Style::new();
        // Letters and their place are said once, on the band.
        for (key, value) in [
            ("display", "flex"),
            ("flex-direction", "column"),
            ("gap", "var(--site-space-l)"),
            ("width", "100%"),
            ("max-width", width),
            ("margin", "0 auto"),
        ] {
            column.insert(key.into(), json!(value));
        }
        if style.get("text-align").is_some_and(|v| v == "center") {
            column.insert("align-items".into(), json!("center"));
        }
        let column = self.node("container", column, nodes);
        Some(self.node("section", style, vec![column]))
    }

    /// A picture behind everything in `node`, with a colour over it.
    pub fn behind(&mut self, node: &mut Node, src: &str, over: Option<&str>) {
        let Some(known) = self.assets.media_ref(src, "") else {
            return;
        };
        let full = [
            ("position", "absolute"),
            ("top", "0"),
            ("left", "0"),
            ("width", "100%"),
            ("height", "100%"),
            ("z-index", "-1"),
        ];
        let mut style = styled(&full);
        style.insert("object-fit".into(), json!("cover"));
        style.insert("max-width".into(), json!("none"));
        let picture = self.picture(known.key, "", style);
        self.say(&picture, "decorative", json!(true));
        let mut first = vec![picture];
        if let Some(over) = over {
            let mut style = styled(&full);
            put(&mut style, "background-color", over);
            first.push(self.node("container", style, Vec::new()));
        }
        node.style.insert("position".into(), json!("relative"));
        node.style.insert("z-index".into(), json!("0"));
        node.style.insert("overflow".into(), json!("hidden"));
        first.append(&mut node.children);
        node.children = first;
    }

    /// A name that links can lead to.
    pub fn anchor(&mut self, node: &Node, id: &str) {
        let is_name = (1..=64).contains(&id.len())
            && id.starts_with(|c: char| c.is_ascii_alphabetic())
            && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
        if is_name {
            self.say(node, "anchor", json!(id));
        }
    }

    /// The whole page. `None` when it holds more than one page can.
    pub fn page(mut self, title: Option<&str>, tops: Vec<Top>) -> Option<Layout> {
        let mut bands = Vec::new();
        let mut loose = Vec::new();
        let mut children = Vec::new();
        for top in tops {
            match top {
                Top::Loose(node) => loose.push(node),
                Top::Band(node) => {
                    bands.extend(self.gathered(std::mem::take(&mut loose)));
                    bands.push(node);
                }
            }
        }
        bands.extend(self.gathered(loose));
        let too_wide = |n: &Node| n.children.len() > MAX_CHILDREN;
        children.append(&mut bands);
        if children.is_empty() || self.is_full() || children.iter().any(too_wide) {
            return None;
        }
        self.entitle(title, &mut children);
        let mut tree = self.node("page", Style::new(), Vec::new());
        tree.children = children;
        flatten(&mut tree, 0);
        readable(&mut tree, None, None, &self.extras);
        let mut used = std::collections::BTreeSet::new();
        ids(&tree, &mut used);
        let mut extras = self.extras;
        extras.retain(|id, _| used.contains(id));
        Some(Layout { tree, extras })
    }

    /// Text without a band of its own reads best in a narrow column.
    fn gathered(&mut self, nodes: Vec<Node>) -> Option<Node> {
        let is_wide = |n: &Node| matches!(n.kind.as_str(), "container" | "gallery" | "embed");
        let width = match nodes.iter().any(is_wide) {
            true => "var(--site-width-wide)",
            false => "42em",
        };
        self.band(Style::new(), width, nodes)
    }

    /// Every page has one title. Many themes write it above what was drawn, so
    /// it is not in the export.
    fn entitle(&mut self, title: Option<&str>, bands: &mut Vec<Node>) {
        fn headings<'n>(nodes: &'n mut [Node], out: &mut Vec<&'n mut Node>) {
            for node in nodes {
                match node.kind == "heading" {
                    true => out.push(node),
                    false => headings(&mut node.children, out),
                }
            }
        }
        let mut all = Vec::new();
        headings(bands, &mut all);
        let level = |n: &Node, me: &Self| me.said(n, "level").and_then(Value::as_u64);
        let mut has_title = false;
        for node in &all {
            if level(node, self) == Some(1) {
                if has_title {
                    self.say(node, "level", json!(2));
                }
                has_title = true;
            }
        }
        if has_title {
            return;
        }
        let same = |n: &&mut Node| {
            let own = n.text.as_deref().map(str::trim);
            title.is_none() || own.is_some_and(|own| Some(own) == title.map(str::trim))
        };
        if let Some(first) = all.into_iter().next().filter(same) {
            self.say(first, "level", json!(1));
            self.say(first, "look", json!("title"));
            return;
        }
        let Some(node) = title.and_then(|t| {
            let text = markup::escape_text(t);
            self.heading(1, &text, Style::new())
        }) else {
            return;
        };
        let is_plain = |band: &Node| {
            band.style.keys().all(|k| k.contains("padding"))
                && band.children.len() == 1
                && band.children[0].kind == "container"
        };
        if let Some(first) = bands.first_mut().filter(|b| is_plain(b)) {
            first.children[0].children.insert(0, node);
            return;
        }
        let band = self.band(Style::new(), "var(--site-width-wide)", vec![node]);
        bands.splice(0..0, band);
    }
}

fn ids(node: &Node, out: &mut std::collections::BTreeSet<String>) {
    out.insert(node.id.clone());
    node.children.iter().for_each(|child| ids(child, out));
}

/// Take the boxes away that are too deep in others. What is in them stays.
const ACCENT: &str = "var(--site-accent)";
const ON_ACCENT: &str = "var(--site-on-accent)";

/// A theme colours letters and buttons for a dark band by rules that are in no
/// export. Without them dark words would stand on it, and a button of the same
/// colour would be gone. `ground` is what is behind the block and `ink` the
/// colour of the letters around it, where the page says so.
fn readable(node: &mut Node, ground: Option<&str>, ink: Option<&str>, extras: &NodeExtras) {
    let own = |node: &Node, key: &str| {
        let value = node.style.get(key).and_then(Value::as_str);
        value.map(str::to_owned)
    };
    let is_button = node.kind == "button";
    let behind = own(node, "background-color");
    if !is_button && !node.style.contains_key("color") {
        let color = match behind.as_deref() {
            Some(ACCENT) => Some(ON_ACCENT),
            Some("var(--site-ink)") => Some("var(--site-paper)"),
            _ => None,
        };
        if let Some(color) = color {
            node.style.insert("color".into(), json!(color));
        }
    }
    // Quiet letters are made for the ground of the site.
    if let Some(ink) = ink.filter(|ink| *ink != "var(--site-ink)") {
        let look = extras.get(&node.id).and_then(|said| said.get("look"));
        let look = look.and_then(Value::as_str).filter(|_| node.kind == "text");
        let is_quiet = match own(node, "color") {
            Some(color) => color == "var(--site-muted)",
            None => matches!(look, Some("lead" | "small")),
        };
        if is_quiet {
            node.style.insert("color".into(), json!(ink));
        }
    }
    if is_button && behind.is_none() && !node.style.contains_key("color") {
        let look = extras.get(&node.id).and_then(|said| said.get("look"));
        match look.and_then(Value::as_str) {
            Some("main") if ground == Some(ACCENT) => {
                node.style
                    .insert("background-color".into(), json!(ON_ACCENT));
                node.style.insert("color".into(), json!(ACCENT));
            }
            Some("second") => {
                if let Some(ink) = ink {
                    node.style.insert("color".into(), json!(ink));
                    node.style.insert("border-color".into(), json!(ink));
                }
            }
            _ => {}
        }
    }
    let ink = own(node, "color").or_else(|| ink.map(str::to_owned));
    let ground = behind.or_else(|| ground.map(str::to_owned));
    for child in &mut node.children {
        readable(child, ground.as_deref(), ink.as_deref(), extras);
    }
}

fn flatten(node: &mut Node, depth: usize) {
    fn leaves(nodes: Vec<Node>, out: &mut Vec<Node>) {
        for mut node in nodes {
            match node.children.is_empty() {
                true => out.push(node),
                false => leaves(std::mem::take(&mut node.children), out),
            }
        }
    }
    if depth >= MAX_DEPTH {
        let all = std::mem::take(&mut node.children);
        leaves(all, &mut node.children);
        node.children.truncate(MAX_CHILDREN);
        return;
    }
    for child in &mut node.children {
        flatten(child, depth + 1);
    }
}

/// Columns with these shares of the width, below each other on phones.
fn grid(style: &mut Style, shares: &[f64], is_gallery: bool) {
    let same = shares.windows(2).all(|w| (w[0] - w[1]).abs() < 0.01);
    let columns = match same {
        true => format!("repeat({}, minmax(0, 1fr))", shares.len()),
        false => {
            let least = shares
                .iter()
                .copied()
                .fold(f64::INFINITY, f64::min)
                .max(1.0);
            let share = |s: &f64| {
                let part = (s / least * 100.0).round() / 100.0;
                format!("minmax(0, {}fr)", part.clamp(1.0, 24.0))
            };
            shares.iter().map(share).collect::<Vec<_>>().join(" ")
        }
    };
    put(style, "grid-template-columns", &columns);
    if shares.len() > 3 {
        put(
            style,
            "tablet:grid-template-columns",
            "repeat(2, minmax(0, 1fr))",
        );
    }
    let phone = match is_gallery && shares.len() > 1 {
        true => "repeat(2, minmax(0, 1fr))",
        false => "minmax(0, 1fr)",
    };
    put(style, "mobile:grid-template-columns", phone);
}

pub fn level_of(tag: &str) -> Option<u8> {
    let digit = tag.strip_prefix('h')?;
    digit.parse().ok().filter(|n| (1..=6).contains(n))
}

/// The first element inside that `is` it.
pub fn first<'n>(nodes: &'n [Markup], is: &dyn Fn(&Element) -> bool) -> Option<&'n Element> {
    nodes.iter().find_map(|node| match node {
        Markup::Element(e) if is(e) => Some(e),
        Markup::Element(e) => first(&e.children, is),
        _ => None,
    })
}

/// Nodes as HTML again, for the next step to clean.
pub fn html_of(nodes: &[Markup]) -> String {
    fn walk(nodes: &[Markup], out: &mut String) {
        for node in nodes {
            match node {
                Markup::Text(text) => out.push_str(&markup::escape_text(text)),
                Markup::Comment(_) => {}
                Markup::Element(e) => {
                    out.push('<');
                    out.push_str(&e.tag);
                    for (key, value) in &e.attrs {
                        out.push_str(&format!(" {key}=\"{}\"", markup::escape_attr(value)));
                    }
                    out.push('>');
                    walk(&e.children, out);
                    if !matches!(e.tag.as_str(), "br" | "img" | "hr" | "input") {
                        out.push_str(&format!("</{}>", e.tag));
                    }
                }
            }
        }
    }
    let mut out = String::new();
    walk(nodes, &mut out);
    out
}

/// What is in boxes that only wrap everything.
fn unwrapped(nodes: &[Markup]) -> &[Markup] {
    let mut nodes = nodes;
    loop {
        let is_blank = |n: &&Markup| match n {
            Markup::Text(t) => t.trim().is_empty(),
            Markup::Comment(_) => true,
            Markup::Element(_) => false,
        };
        let mut shown = nodes.iter().filter(|n| !is_blank(n));
        match (shown.next(), shown.next()) {
            (Some(Markup::Element(e)), None)
                if matches!(e.tag.as_str(), "div" | "section" | "article" | "main") =>
            {
                nodes = &e.children;
            }
            _ => return nodes,
        }
    }
}

/// `center` in `has-text-align-center` and in `text-align: center`.
pub fn align_of(e: &Element) -> Option<&'static str> {
    let class = e.attr("class").unwrap_or("");
    let style = e.attr("style").unwrap_or("").replace(' ', "");
    ["center", "right"].into_iter().find(|side| {
        class.contains(&format!("text-align-{side}"))
            || style.contains(&format!("text-align:{side}"))
    })
}

fn clip(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    line.chars().take(MAX_LINE).collect()
}
