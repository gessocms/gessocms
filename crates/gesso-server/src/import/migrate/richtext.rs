//! Any HTML to the rich text Gesso stores: a small allowlist of tags in one
//! fixed form, so the output of this module is also its own input.
//!
//! Blocks: `p h2 h3 h4 ul ol blockquote pre hr table figure`. Text inside them:
//! `strong em u s code mark sub sup a br`. A picture is always
//! `<figure><img …></figure>`, an embed always `<figure data-embed="…">`. Films,
//! recordings and files of the old site are a `video`, an `audio` or a link in a
//! figure of their own. Galleries, callouts, text that folds out and buttons have
//! the form that `richtext.json` of gesso-render gives them.

use super::assets::Assets;
use super::infer;
use super::markup::{self, escape_attr, push_escaped, Element, Node};
use super::notes::NoteKind;
use crate::import::entities;

#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    /// Line breaks in the source mean something: a blank line ends the
    /// paragraph. Content between WordPress block comments is exempt.
    pub autop: bool,
    /// The title of a picture is its caption, as in Markdown. In HTML it is
    /// mostly the name of the file.
    pub titles: bool,
}

/// Clean `html`. Links and pictures are resolved and recorded in `assets`, as
/// is everything that could not be kept.
pub fn clean(html: &str, options: Options, assets: &mut Assets) -> String {
    clean_nodes(&markup::parse(html), html.len(), options, assets)
}

/// [`clean`] for HTML that is parsed already. `size` is its length.
pub fn clean_nodes(nodes: &[Node], size: usize, options: Options, assets: &mut Assets) -> String {
    let mut cleaner = Cleaner {
        assets,
        autop: options.autop,
        titles: options.titles,
        open_blocks: 0,
        language: None,
        button: None,
        // Formatting that spans many paragraphs is repeated in each of them.
        // This bounds what repetition can add.
        repeat: size + 64 * 1024,
    };
    let blocks = cleaner.flow(nodes);
    render(&blocks)
}

/// Formatting around text.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Mark {
    tag: &'static str,
    /// With a leading space, or empty.
    attrs: String,
}

#[derive(Debug)]
enum Block {
    Text {
        tag: &'static str,
        html: String,
    },
    /// A picture, a player or the link to a file.
    Figure {
        html: String,
        caption: Option<String>,
    },
    Embed {
        url: String,
        caption: Option<String>,
    },
    List(String),
    /// Figures, each of them a picture.
    Gallery {
        columns: usize,
        pictures: Vec<Block>,
    },
    Button {
        look: &'static str,
        /// The link with its words.
        link: String,
    },
    /// The line that is always there, and what it opens.
    Fold {
        line: String,
        inside: Vec<Block>,
    },
    Callout {
        tone: &'static str,
        inside: Vec<Block>,
    },
    Other(String),
}

/// The text block being written.
#[derive(Default)]
struct Line {
    html: String,
    /// Marks that are open in `html`, and those the next letter should have.
    open: Vec<Mark>,
    want: Vec<Mark>,
    space: bool,
    breaks: usize,
    /// Holds something a reader can see.
    visible: bool,
}

impl Line {
    fn text(&mut self, text: &str, repeat: &mut usize) {
        for c in text.chars() {
            if c.is_ascii_whitespace() {
                self.space |= !self.html.is_empty();
                continue;
            }
            if c.is_control() || matches!(c, '\u{feff}' | '\u{200b}') {
                continue;
            }
            self.sync(repeat);
            // Joiners and direction marks are part of words, but Webflow writes
            // one alone for an empty line.
            let is_joiner = matches!(c, '\u{200c}'..='\u{200f}' | '\u{ad}' | '\u{2060}');
            self.visible |= !c.is_whitespace() && !is_joiner;
            push_escaped(&mut self.html, c);
        }
    }

    /// Bring open tags, spaces and line breaks up to date before a letter.
    fn sync(&mut self, repeat: &mut usize) {
        if !self.space && self.breaks == 0 && self.open == self.want {
            return;
        }
        let shared = self
            .open
            .iter()
            .zip(&self.want)
            .take_while(|(a, b)| a == b)
            .count();
        self.close(shared);
        if !self.html.is_empty() {
            if self.breaks > 0 {
                self.html.push_str("<br>");
            } else if self.space {
                self.html.push(' ');
            }
        }
        self.space = false;
        self.breaks = 0;
        for i in shared..self.want.len() {
            let mark = &self.want[i];
            let cost = 2 * mark.tag.len() + mark.attrs.len() + 5;
            if *repeat < cost {
                self.want.truncate(i);
                break;
            }
            *repeat -= cost;
            self.html.push('<');
            self.html.push_str(mark.tag);
            self.html.push_str(&mark.attrs);
            self.html.push('>');
            self.open.push(mark.clone());
        }
    }

    fn close(&mut self, keep: usize) {
        while self.open.len() > keep {
            if let Some(mark) = self.open.pop() {
                self.html.push_str("</");
                self.html.push_str(mark.tag);
                self.html.push('>');
            }
        }
    }

    /// The finished line, or `None` when there is nothing to see in it. Marks
    /// stay wanted: formatting around several blocks goes on in the next one.
    fn take(&mut self) -> Option<String> {
        self.close(0);
        self.space = false;
        self.breaks = 0;
        let html = std::mem::take(&mut self.html);
        std::mem::take(&mut self.visible).then_some(html)
    }
}

struct Flow {
    blocks: Vec<Block>,
    line: Line,
    /// Tag of the text block being written.
    tag: &'static str,
    /// Line breaks in the source since the last letter.
    newlines: usize,
}

impl Flow {
    fn new(want: Vec<Mark>) -> Self {
        Self {
            blocks: Vec::new(),
            line: Line {
                want,
                ..Line::default()
            },
            tag: "p",
            newlines: 0,
        }
    }
}

struct Cleaner<'a> {
    assets: &'a mut Assets,
    autop: bool,
    titles: bool,
    /// WordPress block comments around the current position.
    open_blocks: usize,
    /// Language named by the block around a code sample.
    language: Option<String>,
    /// How the button looks that the current element is about.
    button: Option<&'static str>,
    repeat: usize,
}

impl Cleaner<'_> {
    fn flow(&mut self, nodes: &[Node]) -> Vec<Block> {
        let mut flow = Flow::new(Vec::new());
        self.walk(nodes, &mut flow);
        self.flush(&mut flow);
        flow.blocks
    }

    fn walk(&mut self, nodes: &[Node], f: &mut Flow) {
        for node in nodes {
            match node {
                Node::Text(text) => self.text(text, f),
                Node::Comment(text) => self.comment(text, f),
                Node::Element(e) => self.element(e, f),
            }
        }
    }

    /// End the text block. An address alone on its line is an embed, the way
    /// WordPress and most editors read it.
    fn flush(&mut self, f: &mut Flow) {
        let Some(html) = f.line.take() else {
            return;
        };
        if f.tag == "p" && html.starts_with("http") && !html.contains(['<', ' ']) {
            let url = html.replace("&amp;", "&");
            if gesso_render::parse_embed(&url).is_some() {
                f.blocks.push(Block::Embed { url, caption: None });
                return;
            }
        }
        f.blocks.push(Block::Text { tag: f.tag, html });
    }

    fn text(&mut self, text: &str, f: &mut Flow) {
        if !self.autop || self.open_blocks > 0 {
            f.line.text(text, &mut self.repeat);
            return;
        }
        for (i, line) in text.split('\n').enumerate() {
            if i > 0 {
                f.newlines += 1;
                if f.newlines == 1 {
                    f.line.breaks = f.line.breaks.max(1);
                } else if f.tag == "p" {
                    self.flush(f);
                }
            }
            f.line.text(line, &mut self.repeat);
            if !line.trim().is_empty() {
                f.newlines = 0;
            }
        }
    }

    fn comment(&mut self, text: &str, f: &mut Flow) {
        if let Some(name) = text.strip_prefix("/wp:") {
            if !name.is_empty() {
                self.open_blocks = self.open_blocks.saturating_sub(1);
                self.language = None;
            }
            self.flush(f);
            return;
        }
        let Some(spec) = text.strip_prefix("wp:") else {
            return;
        };
        self.flush(f);
        let name = spec
            .split(|c: char| c.is_ascii_whitespace() || c == '{')
            .next()
            .unwrap_or("")
            .trim_end_matches('/');
        if spec.ends_with('/') {
            // Written without content: the old site made it up on each visit.
            self.assets.note(
                NoteKind::Block,
                name,
                "This block has no content of its own in the export and was left out.",
            );
            return;
        }
        self.open_blocks += 1;
        self.language = spec
            .find('{')
            .and_then(|at| serde_json::from_str::<serde_json::Value>(&spec[at..]).ok())
            .and_then(|v| v.get("language")?.as_str().map(str::to_owned));
    }

    fn element(&mut self, e: &Element, f: &mut Flow) {
        let mark = match e.tag.as_str() {
            "b" | "strong" => "strong",
            "i" | "em" | "cite" | "dfn" | "var" => "em",
            "u" | "ins" => "u",
            "s" | "del" | "strike" => "s",
            "code" | "kbd" | "samp" | "tt" => "code",
            "mark" => "mark",
            "sub" => "sub",
            // The address inside a footnote mark leads nowhere without ids.
            "sup" if e.has_class("fn") => {
                let number = Node::Text(markup::text_of(&e.children));
                let mark = Mark {
                    tag: "sup",
                    attrs: String::new(),
                };
                return self.marked(mark, &[number], f);
            }
            "sup" => "sup",
            "a" => return self.anchor(e, f),
            "br" => {
                f.line.breaks += 1;
                if f.line.breaks > 1 && f.tag == "p" {
                    self.flush(f);
                }
                return;
            }
            "wbr" => return,
            _ => return self.block(e, f),
        };
        self.marked(
            Mark {
                tag: mark,
                attrs: String::new(),
            },
            &e.children,
            f,
        );
    }

    fn marked(&mut self, mark: Mark, children: &[Node], f: &mut Flow) {
        if f.line.want.iter().any(|m| m.tag == mark.tag) {
            return self.walk(children, f);
        }
        let depth = f.line.want.len();
        f.line.want.push(mark);
        self.walk(children, f);
        f.line.want.truncate(depth);
    }

    fn anchor(&mut self, e: &Element, f: &mut Flow) {
        // WordPress puts a second link to the same file next to its name.
        if e.has_class("wp-block-file__button") {
            return;
        }
        // A link that only opens the picture in it adds nothing.
        let opens_picture = e.attr("href").is_some_and(infer::is_image)
            && markup::text_of(&e.children).trim().is_empty();
        if opens_picture {
            return self.walk(&e.children, f);
        }
        let href = e.attr("href").and_then(|h| self.assets.link(h));
        let Some(href) = href else {
            return self.walk(&e.children, f);
        };
        let mut attrs = format!(" href=\"{}\"", escape_attr(&href));
        let new_tab = e.attr("target") == Some("_blank");
        let mut rel: Vec<&str> = e
            .attr("rel")
            .unwrap_or("")
            .split_ascii_whitespace()
            .filter_map(|r| {
                ["nofollow", "sponsored", "ugc"]
                    .into_iter()
                    .find(|k| r.eq_ignore_ascii_case(k))
            })
            .collect();
        rel.sort_unstable();
        rel.dedup();
        if new_tab {
            rel.insert(0, "noopener");
        }
        if !rel.is_empty() {
            attrs.push_str(&format!(" rel=\"{}\"", rel.join(" ")));
        }
        if new_tab {
            attrs.push_str(" target=\"_blank\"");
        }
        // The buttons of WordPress and Ghost. In a link there is no other one.
        let look = self.button.or_else(|| {
            let is_button = e.has_class("wp-block-button__link") || e.has_class("kg-btn");
            is_button.then_some("filled")
        });
        if let Some(look) = look.filter(|_| !f.line.want.iter().any(|m| m.tag == "a")) {
            let words = one_line(&markup::text_of(&e.children));
            if !words.is_empty() {
                self.flush(f);
                let link = format!("<a{attrs}>{}</a>", markup::escape_text(&words));
                f.blocks.push(Block::Button { look, link });
                return;
            }
        }
        self.marked(Mark { tag: "a", attrs }, &e.children, f);
    }

    /// Several pictures beside each other. When anything else is among them,
    /// everything follows one after the other.
    fn gallery(&mut self, e: &Element, f: &mut Flow) {
        self.flush(f);
        let is_caption = |n: &Node| matches!(n, Node::Element(c) if c.tag == "figcaption");
        let mut pictures = Vec::new();
        let mut captions = Vec::new();
        for node in &e.children {
            let one = std::slice::from_ref(node);
            if is_caption(node) {
                captions.extend(self.inline(one).map(|html| Block::Text { tag: "p", html }));
                continue;
            }
            for block in self.flow(one) {
                match block {
                    Block::Gallery {
                        pictures: inside, ..
                    } => pictures.extend(inside),
                    block => pictures.push(block),
                }
            }
        }
        let own = e.attr("data-gallery");
        let is_picture =
            |b: &Block| matches!(b, Block::Figure { html, .. } if html.contains("<img "));
        let least = if own.is_some() { 1 } else { 2 };
        if pictures.len() >= least && pictures.iter().all(is_picture) {
            let columns = own.and_then(|n| n.parse().ok()).or_else(|| {
                let classes = e.attr("class")?.split_ascii_whitespace();
                classes
                    .filter_map(|c| c.rsplit_once("columns-")?.1.parse().ok())
                    .next()
            });
            f.blocks.push(Block::Gallery {
                columns: columns.unwrap_or(3).clamp(2, 5),
                pictures,
            });
        } else {
            f.blocks.extend(pictures);
        }
        f.blocks.extend(captions);
    }

    fn callout(&mut self, tone: &'static str, e: &Element, f: &mut Flow) {
        self.flush(f);
        let inside = self.flow(&e.children);
        if !inside.is_empty() {
            f.blocks.push(Block::Callout { tone, inside });
        }
    }

    /// Text that folds out, when it has the line that opens it.
    fn fold(&mut self, e: &Element, f: &mut Flow) -> bool {
        let is_line = |n: &&Node| matches!(n, Node::Element(c) if c.tag == "summary");
        let Some(Node::Element(line)) = e.children.iter().find(is_line) else {
            return false;
        };
        let Some(line) = self.inline(&line.children) else {
            return false;
        };
        self.flush(f);
        let rest: Vec<Node> = e.children.iter().filter(|n| !is_line(n)).cloned().collect();
        let inside = self.flow(&rest);
        f.blocks.push(Block::Fold { line, inside });
        true
    }

    fn block(&mut self, e: &Element, f: &mut Flow) {
        let is_gallery = e.attr("data-gallery").is_some()
            || [
                "wp-block-gallery",
                "blocks-gallery-grid",
                "gallery",
                "kg-gallery-card",
            ]
            .iter()
            .any(|class| e.has_class(class));
        if is_gallery {
            return self.gallery(e, f);
        }
        let alert = |kind: &str| e.has_class(&format!("markdown-alert-{kind}"));
        match e.tag.as_str() {
            "p" | "div" if e.attr("data-button").is_some() || e.has_class("wp-block-button") => {
                let outline =
                    e.attr("data-button") == Some("outline") || e.has_class("is-style-outline");
                let before = self.button;
                self.button = Some(if outline { "outline" } else { "filled" });
                self.flush(f);
                self.walk(&e.children, f);
                self.flush(f);
                self.button = before;
            }
            "aside" if e.attr("data-tone").is_some() => {
                let tone = match e.attr("data-tone") {
                    Some("tip") => "tip",
                    Some("warning") => "warning",
                    _ => "note",
                };
                self.callout(tone, e, f);
            }
            "blockquote" if alert("note") || alert("important") => self.callout("note", e, f),
            "blockquote" if alert("tip") => self.callout("tip", e, f),
            "blockquote" if alert("warning") || alert("caution") => {
                self.callout("warning", e, f);
            }
            "details" if self.fold(e, f) => {}
            "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.flush(f);
                let before = f.tag;
                f.tag = match e.tag.as_str() {
                    "p" => "p",
                    // The title of the page is the only first-level heading.
                    "h1" | "h2" => "h2",
                    "h3" => "h3",
                    _ => "h4",
                };
                self.walk(&e.children, f);
                self.flush(f);
                f.tag = before;
            }
            "img" => self.image(e, f),
            "figure" => self.figure(e, f),
            "div" if e.has_class("wp-caption") => self.figure(e, f),
            // One picture of a gallery as WordPress wrote it before its blocks.
            "dl" | "div" if e.has_class("gallery-item") => self.figure(e, f),
            "div" if e.has_class("wp-block-file") && download(&e.children).is_some() => {
                self.flush(f);
                if let Some(link) = download(&e.children) {
                    f.blocks.extend(self.download(link, None));
                }
            }
            "ul" | "ol" => {
                self.flush(f);
                if let Some(list) = self.list(e) {
                    f.blocks.push(Block::List(list));
                }
            }
            "blockquote" => {
                self.flush(f);
                let inner = render(&self.flow(&e.children));
                if !inner.is_empty() {
                    f.blocks
                        .push(Block::Other(format!("<blockquote>{inner}</blockquote>")));
                }
            }
            "pre" => {
                self.flush(f);
                f.blocks.extend(self.code(e));
            }
            "table" => {
                self.flush(f);
                f.blocks.extend(self.table(e));
                for child in &e.children {
                    if let Node::Element(c) = child {
                        if c.tag == "caption" {
                            self.walk(&c.children, f);
                            self.flush(f);
                        }
                    }
                }
            }
            "hr" => {
                self.flush(f);
                f.blocks.push(Block::Other("<hr>".into()));
            }
            "iframe" | "embed" | "object" | "video" | "audio" => {
                self.flush(f);
                f.blocks.extend(self.player(e));
            }
            "dt" | "summary" => {
                self.flush(f);
                let strong = Mark {
                    tag: "strong",
                    attrs: String::new(),
                };
                self.marked(strong, &e.children, f);
                self.flush(f);
            }
            "script" | "form" | "svg" | "math" | "canvas" | "select" | "textarea" | "input"
            | "map" => {
                let checkbox = e.tag == "input" && e.attr("type") == Some("checkbox");
                if !checkbox {
                    self.assets
                        .note(NoteKind::Element, &e.tag, "This HTML was removed.");
                }
            }
            "style" | "template" | "noscript" | "title" | "head" | "link" | "meta" | "base"
            | "noembed" | "noframes" | "xmp" | "param" | "source" | "track" | "area" | "col"
            | "colgroup" | "caption" => {}
            "q" => {
                f.line.text("“", &mut self.repeat);
                self.walk(&e.children, f);
                f.line.text("”", &mut self.repeat);
            }
            "span" | "font" | "small" | "big" | "abbr" | "acronym" | "time" | "label"
            | "button" | "bdi" | "bdo" | "data" | "output" | "ruby" | "rt" | "rp" | "rb"
            | "picture" | "nobr" => self.walk(&e.children, f),
            tag => {
                let known = matches!(
                    tag,
                    "address"
                        | "article"
                        | "aside"
                        | "body"
                        | "center"
                        | "dd"
                        | "details"
                        | "div"
                        | "dl"
                        | "fieldset"
                        | "figcaption"
                        | "footer"
                        | "header"
                        | "hgroup"
                        | "html"
                        | "legend"
                        | "li"
                        | "main"
                        | "menu"
                        | "nav"
                        | "search"
                        | "section"
                        | "tbody"
                        | "td"
                        | "tfoot"
                        | "th"
                        | "thead"
                        | "tr"
                );
                let class = e.attr("class").unwrap_or("");
                if class.split_whitespace().any(|c| c == "wp-block-columns") {
                    self.assets.note(
                        NoteKind::Block,
                        "columns",
                        "Its columns are below each other now.",
                    );
                }
                if known {
                    self.flush(f);
                } else {
                    self.assets.note(
                        NoteKind::Element,
                        tag,
                        "The tag was removed. The text in it stays.",
                    );
                }
                self.walk(&e.children, f);
                if known {
                    self.flush(f);
                }
            }
        }
    }

    fn image(&mut self, e: &Element, f: &mut Flow) {
        let alt = e.attr("alt").unwrap_or("").trim();
        if e.has_class("wp-smiley") || e.has_class("emoji") {
            f.line.text(alt, &mut self.repeat);
            return;
        }
        let size = |name| {
            e.attr(name)
                .and_then(|v| v.trim().trim_end_matches("px").parse::<u32>().ok())
                .filter(|n| (1..=20_000).contains(n))
        };
        let (width, height) = (size("width"), size("height"));
        if width == Some(1) && height == Some(1) {
            self.assets
                .note(NoteKind::Element, "tracking pixel", "Removed.");
            return;
        }
        // Lazy loaders keep the real address elsewhere and a placeholder in `src`.
        let src = ["data-src", "data-lazy-src", "data-orig-file", "src"]
            .into_iter()
            .filter_map(|k| e.attr(k))
            .find(|s| !s.trim().is_empty())
            .or_else(|| largest(e.attr("srcset")?));
        let Some(key) = src.and_then(|s| self.assets.media(s, alt, "")) else {
            return;
        };
        let known = self.assets.get(&key).map(|m| m.alt.as_str()).unwrap_or("");
        let alt = if alt.is_empty() { known } else { alt };
        let mut html = format!(
            "<img src=\"{}\" alt=\"{}\"",
            escape_attr(&key),
            escape_attr(&one_line(alt))
        );
        if let (Some(w), Some(h)) = (width, height) {
            html.push_str(&format!(" width=\"{w}\" height=\"{h}\""));
        }
        html.push('>');
        if let Some(link) = f.line.want.iter().find(|m| m.tag == "a") {
            html = format!("<a{}>{html}</a>", link.attrs);
        }
        let title = e.attr("title").map(one_line).unwrap_or_default();
        let caption = (self.titles && !title.is_empty() && title != one_line(alt))
            .then(|| markup::escape_text(&title));
        self.flush(f);
        f.blocks.push(Block::Figure { html, caption });
    }

    /// A box with an optional caption: picture, gallery, embed, table, quote.
    fn figure(&mut self, e: &Element, f: &mut Flow) {
        self.flush(f);
        let is_caption = |n: &&Node| {
            matches!(n, Node::Element(c)
                if c.tag == "figcaption" || c.has_class("wp-caption-text"))
        };
        let captions: Vec<String> = e
            .children
            .iter()
            .filter(is_caption)
            .filter_map(|n| self.inline(std::slice::from_ref(n)))
            .collect();
        let caption = (!captions.is_empty()).then(|| captions.join(" "));
        if let Some(url) = e.attr("data-embed") {
            f.blocks.extend(self.embed(url, "", caption));
            return;
        }
        let content = || e.children.iter().filter(|n| !is_caption(n));
        if e.has_class("wp-block-embed") {
            let text: String = content()
                .map(|n| markup::text_of(std::slice::from_ref(n)))
                .collect();
            if text.trim().starts_with("http") {
                f.blocks.extend(self.embed(text.trim(), "", caption));
                return;
            }
        }
        let mut shown = content().filter(|n| !is_blank(n));
        if let (Some(Node::Element(a)), None) = (shown.next(), shown.next()) {
            let is_file = a.tag == "a" && !a.attr("href").is_none_or(infer::is_image);
            if is_file && a.children.iter().all(|n| matches!(n, Node::Text(_))) {
                f.blocks.extend(self.download(a, caption));
                return;
            }
        }
        let mut inner = Flow::new(f.line.want.clone());
        for node in content() {
            self.walk(std::slice::from_ref(node), &mut inner);
        }
        self.flush(&mut inner);
        let mut blocks = inner.blocks;
        if let Some(caption) = caption {
            match blocks.as_mut_slice() {
                [Block::Figure { caption: slot, .. } | Block::Embed { caption: slot, .. }]
                    if slot.is_none() =>
                {
                    *slot = Some(caption);
                }
                _ => blocks.push(Block::Text {
                    tag: "p",
                    html: caption,
                }),
            }
        }
        f.blocks.extend(blocks);
    }

    /// Text of any blocks as one line.
    fn inline(&mut self, nodes: &[Node]) -> Option<String> {
        fn words(blocks: Vec<Block>, out: &mut Vec<String>) {
            for block in blocks {
                match block {
                    Block::Text { html, .. } | Block::Button { link: html, .. } => out.push(html),
                    Block::Fold { line, inside } => {
                        out.push(line);
                        words(inside, out);
                    }
                    Block::Callout { inside, .. } => words(inside, out),
                    _ => {}
                }
            }
        }
        let mut lines = Vec::new();
        words(self.flow(nodes), &mut lines);
        (!lines.is_empty()).then(|| lines.join(" "))
    }

    fn list(&mut self, e: &Element) -> Option<String> {
        let mut items: Vec<String> = Vec::new();
        for child in &e.children {
            match child {
                Node::Element(li) if li.tag == "li" => {
                    let done = match li.attr("data-checked") {
                        Some(done) => Some(done == "true"),
                        None => checkbox(&li.children),
                    };
                    let content = self.item(&li.children);
                    if content.is_empty() {
                        continue;
                    }
                    items.push(match done {
                        Some(done) => format!("<li data-checked=\"{done}\">{content}</li>"),
                        None => format!("<li>{content}</li>"),
                    });
                }
                Node::Comment(c) => {
                    self.comment(c, &mut Flow::new(Vec::new()));
                }
                // A list directly inside a list belongs to the item before it.
                other => {
                    let content = self.item(std::slice::from_ref(other));
                    if content.is_empty() {
                        continue;
                    }
                    let nested = content.starts_with("<ul>") || content.starts_with("<ol>");
                    match items.last_mut().filter(|_| nested) {
                        Some(last) => {
                            last.truncate(last.len() - "</li>".len());
                            last.push_str(&content);
                            last.push_str("</li>");
                        }
                        None => items.push(format!("<li>{content}</li>")),
                    }
                }
            }
        }
        let tag = &e.tag;
        let first = e.attr("start").filter(|_| tag == "ol").map(str::trim);
        if let Some(first) = first.filter(|n| *n != "1" && !items.is_empty()) {
            self.assets.note(
                NoteKind::Element,
                &format!("start=\"{first}\""),
                "This list did not begin with 1. Here it does.",
            );
        }
        (!items.is_empty()).then(|| format!("<{tag}>{}</{tag}>", items.concat()))
    }

    /// One line, or one line and nested lists, needs no paragraph tags.
    fn item(&mut self, nodes: &[Node]) -> String {
        let blocks = self.flow(nodes);
        match blocks.split_first() {
            Some((Block::Text { tag: "p", html }, rest))
                if rest.iter().all(|b| matches!(b, Block::List(_))) =>
            {
                format!("{html}{}", render(rest))
            }
            _ => render(&blocks),
        }
    }

    fn code(&mut self, e: &Element) -> Option<Block> {
        let inner = e.children.iter().find_map(|n| match n {
            Node::Element(c) if c.tag == "code" => Some(c),
            _ => None,
        });
        let language = self
            .language
            .clone()
            .or_else(|| inner.and_then(language))
            .or_else(|| language(e))
            .map(|l| {
                l.to_ascii_lowercase()
                    .chars()
                    .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '#' | '_'))
                    .take(32)
                    .collect::<String>()
            })
            .filter(|l| !l.is_empty());
        let text = markup::text_of(&e.children).replace("\r\n", "\n");
        let text: String = text
            .chars()
            .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
            .collect();
        let text = text.trim_start_matches('\n').trim_end();
        if text.is_empty() {
            return None;
        }
        let class = language
            .map(|l| format!(" class=\"language-{l}\""))
            .unwrap_or_default();
        Some(Block::Other(format!(
            "<pre><code{class}>{}</code></pre>",
            markup::escape_text(text)
        )))
    }

    fn table(&mut self, e: &Element) -> Option<Block> {
        let mut head = String::new();
        let mut body = String::new();
        let mut parts = vec![(e, false)];
        for child in &e.children {
            if let Node::Element(c) = child {
                if matches!(c.tag.as_str(), "thead" | "tbody" | "tfoot") {
                    parts.push((c, c.tag == "thead"));
                }
            }
        }
        for (part, is_head) in parts {
            for row in &part.children {
                let Node::Element(row) = row else { continue };
                if row.tag != "tr" {
                    continue;
                }
                let mut cells = String::new();
                for cell in &row.children {
                    let Node::Element(cell) = cell else { continue };
                    let tag = match cell.tag.as_str() {
                        "td" => "td",
                        "th" => "th",
                        _ => continue,
                    };
                    cells.push('<');
                    cells.push_str(tag);
                    for name in ["colspan", "rowspan"] {
                        let span = cell.attr(name).and_then(|v| v.trim().parse::<u32>().ok());
                        if let Some(n) = span.filter(|n| (2..=100).contains(n)) {
                            cells.push_str(&format!(" {name}=\"{n}\""));
                        }
                    }
                    cells.push('>');
                    cells.push_str(&self.cell(&cell.children));
                    cells.push_str(&format!("</{tag}>"));
                }
                if !cells.is_empty() {
                    let rows = if is_head { &mut head } else { &mut body };
                    rows.push_str(&format!("<tr>{cells}</tr>"));
                }
            }
        }
        if head.is_empty() && body.is_empty() {
            return None;
        }
        let head = match head.is_empty() {
            true => String::new(),
            false => format!("<thead>{head}</thead>"),
        };
        let body = match body.is_empty() {
            true => String::new(),
            false => format!("<tbody>{body}</tbody>"),
        };
        Some(Block::Other(format!("<table>{head}{body}</table>")))
    }

    fn cell(&mut self, nodes: &[Node]) -> String {
        let blocks = self.flow(nodes);
        let lines: Option<Vec<&str>> = blocks
            .iter()
            .map(|b| match b {
                Block::Text { tag: "p", html } => Some(html.as_str()),
                _ => None,
            })
            .collect();
        match lines {
            Some(lines) => lines.join("<br>"),
            None => render(&blocks),
        }
    }

    /// Players and frames: an embed when the service is known, else a link.
    fn player(&mut self, e: &Element) -> Option<Block> {
        let from = |e: &Element| {
            ["src", "data-src", "data"]
                .into_iter()
                .filter_map(|k| e.attr(k))
                .find(|s| !s.trim().is_empty() && *s != "about:blank")
                .map(str::to_owned)
        };
        let src = from(e).or_else(|| {
            e.children.iter().find_map(|n| match n {
                Node::Element(c) if matches!(c.tag.as_str(), "source" | "embed" | "iframe") => {
                    from(c)
                }
                _ => None,
            })
        });
        match src {
            Some(src) => {
                let name = e.attr("aria-label").or_else(|| e.attr("title"));
                self.embed(&src, name.unwrap_or(""), None)
            }
            None => {
                self.assets
                    .note(NoteKind::Embed, &e.tag, "It names no address.");
                None
            }
        }
    }

    /// A film, a recording or a file of the old site, which moves with the
    /// pictures. `None` when `key` is no such file.
    fn file(&self, key: &str, name: &str, caption: Option<String>) -> Option<Block> {
        let file = &self.assets.get(key)?.file_name;
        let (stem, ext) = file.rsplit_once('.')?;
        if infer::is_image(file) {
            return None;
        }
        let name = one_line(if name.trim().is_empty() { stem } else { name });
        let src = escape_attr(key);
        // The library may find that it is something else: see `rewrite`.
        let html = match ext.to_ascii_lowercase().as_str() {
            "mp4" | "m4v" | "webm" | "mov" => player("video", &src, &escape_attr(&name)),
            "mp3" | "m4a" | "ogg" | "wav" => player("audio", &src, &escape_attr(&name)),
            _ => format!("<a href=\"{src}\">{}</a>", markup::escape_text(&name)),
        };
        Some(Block::Figure { html, caption })
    }

    /// The link to a file, in a block of its own.
    fn download(&mut self, link: &Element, caption: Option<String>) -> Option<Block> {
        let name = markup::text_of(&link.children);
        let href = self.assets.link(link.attr("href")?);
        if let Some(block) = href
            .as_deref()
            .and_then(|key| self.file(key, &name, caption.clone()))
        {
            return Some(block);
        }
        let name = markup::escape_text(&one_line(&name));
        let mut html = match href {
            Some(href) => format!("<a href=\"{}\">{name}</a>", escape_attr(&href)),
            None => name,
        };
        if let Some(caption) = caption {
            html = format!("{html} {caption}");
        }
        (!html.trim().is_empty()).then_some(Block::Text { tag: "p", html })
    }

    fn embed(&mut self, url: &str, name: &str, caption: Option<String>) -> Option<Block> {
        let url = url.trim();
        let full = match url.strip_prefix("//") {
            Some(rest) => format!("https://{rest}"),
            None => url.replacen("http://", "https://", 1),
        };
        if gesso_render::parse_embed(&full).is_some() {
            return Some(Block::Embed { url: full, caption });
        }
        let href = self.assets.link(url)?;
        if let Some(file) = self.file(&href, name, caption.clone()) {
            return Some(file);
        }
        let host = url::Url::parse(&full)
            .ok()
            .and_then(|u| u.host_str().map(str::to_owned))
            .unwrap_or_else(|| "file".into());
        self.assets.note(
            NoteKind::Embed,
            host.trim_start_matches("www."),
            "This cannot be embedded. A link to it takes its place.",
        );
        let href = escape_attr(&href);
        let label = caption.unwrap_or_else(|| markup::escape_text(url));
        // A caption may hold links of its own.
        let html = if label.contains("<a ") {
            format!(
                "{label} <a href=\"{href}\">{}</a>",
                markup::escape_text(url)
            )
        } else {
            format!("<a href=\"{href}\">{label}</a>")
        };
        Some(Block::Text { tag: "p", html })
    }
}

fn render(blocks: &[Block]) -> String {
    let mut out = String::new();
    for block in blocks {
        match block {
            Block::Text { tag, html } => out.push_str(&format!("<{tag}>{html}</{tag}>")),
            Block::List(html) | Block::Other(html) => out.push_str(html),
            Block::Gallery { columns, pictures } => {
                out.push_str(&format!("<ul data-gallery=\"{columns}\">"));
                for picture in pictures {
                    out.push_str("<li>");
                    out.push_str(&render(std::slice::from_ref(picture)));
                    out.push_str("</li>");
                }
                out.push_str("</ul>");
            }
            Block::Button { look, link } => {
                out.push_str(&format!("<p data-button=\"{look}\">{link}</p>"));
            }
            Block::Fold { line, inside } => {
                out.push_str(&format!("<details><summary>{line}</summary>"));
                out.push_str(&render(inside));
                out.push_str("</details>");
            }
            Block::Callout { tone, inside } => {
                out.push_str(&format!("<aside data-tone=\"{tone}\">"));
                out.push_str(&render(inside));
                out.push_str("</aside>");
            }
            Block::Figure { html, caption } => {
                out.push_str("<figure>");
                out.push_str(html);
                push_caption(&mut out, caption.as_deref());
            }
            Block::Embed { url, caption } => {
                out.push_str(&format!("<figure data-embed=\"{}\">", escape_attr(url)));
                push_caption(&mut out, caption.as_deref());
            }
        }
    }
    out
}

fn push_caption(out: &mut String, caption: Option<&str>) {
    if let Some(caption) = caption {
        out.push_str("<figcaption>");
        out.push_str(caption);
        out.push_str("</figcaption>");
    }
    out.push_str("</figure>");
}

fn is_blank(node: &Node) -> bool {
    match node {
        Node::Text(text) => text.trim().is_empty(),
        Node::Comment(_) => true,
        Node::Element(_) => false,
    }
}

/// The first link in the file block of WordPress: the name of the file.
fn download(nodes: &[Node]) -> Option<&Element> {
    nodes.iter().find_map(|n| match n {
        Node::Element(e) if e.tag == "a" && e.attr("href").is_some() => Some(e),
        Node::Element(e) => download(&e.children),
        _ => None,
    })
}

/// `src` and `name` are escaped.
fn player(tag: &str, src: &str, name: &str) -> String {
    format!("<{tag} src=\"{src}\" aria-label=\"{name}\"></{tag}>")
}

fn one_line(s: &str) -> String {
    let line: Vec<&str> = s.split_whitespace().collect();
    line.join(" ")
        .chars()
        .filter(|c| !c.is_control())
        .take(1000)
        .collect()
}

/// The state of a task list item: a checkbox before any text.
fn checkbox(nodes: &[Node]) -> Option<bool> {
    let first = nodes
        .iter()
        .find(|n| !matches!(n, Node::Text(t) if t.trim().is_empty()))?;
    match first {
        Node::Element(e) if e.tag == "input" => (e.attr("type") == Some("checkbox"))
            .then(|| e.attr("checked").is_some_and(|v| v != "false")),
        Node::Element(e) if matches!(e.tag.as_str(), "p" | "label" | "span") => {
            checkbox(&e.children)
        }
        _ => None,
    }
}

/// `class="language-js"`, `lang-js`, `highlight-source-js`, `brush: js`, `lang`.
fn language(e: &Element) -> Option<String> {
    let class = e.attr("class").unwrap_or("");
    if let Some((_, after)) = class.split_once("brush:") {
        let name = after.trim_start().split([';', ' ']).next()?;
        return Some(name.to_owned());
    }
    class
        .split_ascii_whitespace()
        .find_map(|c| {
            ["language-", "lang-", "highlight-source-"]
                .iter()
                .find_map(|p| c.strip_prefix(p))
        })
        .or_else(|| e.attr("lang"))
        .or_else(|| e.attr("data-lang"))
        .filter(|l| !matches!(*l, "none" | "plaintext" | "text"))
        .map(str::to_owned)
}

/// The widest candidate of a `srcset`.
fn largest(srcset: &str) -> Option<&str> {
    srcset
        .split(", ")
        .filter_map(|part| {
            let mut words = part.split_ascii_whitespace();
            let url = words.next()?;
            let width = words
                .next()
                .and_then(|w| w.trim_end_matches(['w', 'x', ',']).parse::<f32>().ok());
            Some((width.unwrap_or(0.0), url))
        })
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, url)| url)
}

/// What [`rewrite`] does with one address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Keep,
    To(String),
    /// Unlink the text, or take out the picture with its caption.
    Remove,
}

/// Replace addresses in text made by [`clean`].
pub fn rewrite(
    html: &str,
    link: &mut dyn FnMut(&str) -> Change,
    image: &mut dyn FnMut(&str) -> Change,
) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(at) = rest.find("<figure>") {
        rewrite_links(&rest[..at], link, &mut out);
        rest = &rest[at..];
        let end = rest.find("</figure>").map_or(rest.len(), |e| e + 9);
        let (figure, after) = rest.split_at(end);
        rest = after;
        const SRC: [&str; 3] = ["<img src=\"", "<video src=\"", "<audio src=\""];
        let found = SRC
            .iter()
            .find_map(|s| Some((figure.find(s)? + s.len(), *s)));
        let Some((from, tag)) = found else {
            rewrite_links(figure, link, &mut out);
            continue;
        };
        let to = figure[from..].find('"').map_or(figure.len(), |n| from + n);
        match image(&entities::decode(&figure[from..to])) {
            Change::Remove => {}
            Change::Keep => rewrite_links(figure, link, &mut out),
            Change::To(src) if tag != SRC[0] => {
                let after = &figure[to..];
                let name = after.split_once("aria-label=\"").map_or("", |(_, name)| {
                    name.split_once('"').map_or("", |(name, _)| name)
                });
                let rest = after.find("</").map_or("", |i| &after[i..]);
                let rest = rest.split_once('>').map_or("", |(_, rest)| rest);
                let address = escape_attr(&src);
                out.push_str("<figure>");
                // Only now it is known what the file is.
                match gesso_render::player_of(&src) {
                    Some(tag) => out.push_str(&player(tag, &address, name)),
                    None => out.push_str(&format!("<a href=\"{address}\">{name}</a>")),
                }
                rewrite_links(rest, link, &mut out);
            }
            Change::To(src) => {
                let figure = format!("{}{}{}", &figure[..from], escape_attr(&src), &figure[to..]);
                rewrite_links(&figure, link, &mut out);
            }
        }
    }
    rewrite_links(rest, link, &mut out);
    out
}

fn rewrite_links(html: &str, link: &mut dyn FnMut(&str) -> Change, out: &mut String) {
    const OPEN: &str = "<a href=\"";
    const CLOSE: &str = "</a>";
    let mut rest = html;
    while let Some(at) = rest.find(OPEN) {
        out.push_str(&rest[..at]);
        let tag = &rest[at..];
        let from = OPEN.len();
        let to = tag[from..].find('"').map_or(tag.len(), |n| from + n);
        match link(&entities::decode(&tag[from..to])) {
            Change::Keep => {
                out.push_str(&tag[..to]);
                rest = &tag[to..];
            }
            Change::To(href) => {
                out.push_str(OPEN);
                out.push_str(&escape_attr(&href));
                rest = &tag[to..];
            }
            Change::Remove => {
                let start = tag.find('>').map_or(tag.len(), |n| n + 1);
                let end = tag[start..].find(CLOSE).map_or(tag.len(), |n| start + n);
                out.push_str(&tag[start..end]);
                rest = tag[end..].strip_prefix(CLOSE).unwrap_or("");
            }
        }
    }
    out.push_str(rest);
}

/// A strict reader for what [`clean`] may produce. Every parser's tests use it.
#[cfg(test)]
pub(super) fn check(html: &str) -> Result<(), String> {
    const INLINE: &[&str] = &["strong", "em", "u", "s", "code", "mark", "sub", "sup", "a"];
    let mut open: Vec<String> = Vec::new();
    let mut rest = html;
    while !rest.is_empty() {
        let at = rest.find('<').unwrap_or(rest.len());
        let (text, after) = rest.split_at(at);
        if text.contains('>') {
            return Err(format!("bare > in {text:?}"));
        }
        let parent = open.last().cloned().unwrap_or_default();
        let parent = parent.as_str();
        let holds_text = INLINE.contains(&parent)
            || matches!(
                parent,
                "p" | "h2" | "h3" | "h4" | "li" | "td" | "th" | "figcaption" | "summary"
            );
        if !text.is_empty() && !holds_text {
            return Err(format!("text {text:?} in <{parent}>"));
        }
        if after.is_empty() {
            break;
        }
        let end = after.find('>').ok_or("tag without end")?;
        let tag = &after[1..end];
        rest = &after[end + 1..];
        if let Some(name) = tag.strip_prefix('/') {
            if open.pop().as_deref() != Some(name) {
                return Err(format!("</{name}> closes <{parent}>"));
            }
            continue;
        }
        let (name, attrs) = tag.split_once(' ').unwrap_or((tag, ""));
        let mut names = Vec::new();
        let mut left = attrs;
        while !left.is_empty() {
            let (key, value) = left
                .split_once("=\"")
                .ok_or(format!("attributes {attrs:?}"))?;
            let (value, more) = value
                .split_once('"')
                .ok_or(format!("attributes {attrs:?}"))?;
            names.push(key);
            left = more.trim_start();
            let value = entities::decode(value);
            let ok = match key {
                "href" => {
                    value.starts_with(['/', '#'])
                        || ["https://", "http://", "mailto:", "tel:", "archive:"]
                            .iter()
                            .any(|p| value.starts_with(p))
                }
                "src" => ["https://", "http://", "archive:", "inline:"]
                    .iter()
                    .any(|p| value.starts_with(p)),
                "data-embed" => gesso_render::parse_embed(&value).is_some(),
                "width" | "height" | "colspan" | "rowspan" => value.parse::<u32>().is_ok(),
                "data-checked" => matches!(&*value, "true" | "false"),
                "data-gallery" => matches!(&*value, "2" | "3" | "4" | "5"),
                "data-tone" => matches!(&*value, "note" | "tip" | "warning"),
                "data-button" => matches!(&*value, "filled" | "outline"),
                "class" => value.starts_with("language-"),
                "rel" => value
                    .split(' ')
                    .all(|r| matches!(r, "noopener" | "nofollow" | "sponsored" | "ugc")),
                "target" => value == "_blank",
                "alt" | "aria-label" => true,
                _ => false,
            };
            if !ok || value.chars().any(char::is_control) {
                return Err(format!("{key}={value:?} on <{name}>"));
            }
        }
        let allowed: &[&[&str]] = match name {
            "a" => &[&["href"], &["href", "rel"], &["href", "rel", "target"]],
            "img" => &[&["src", "alt"], &["src", "alt", "width", "height"]],
            "video" | "audio" => &[&["src", "aria-label"]],
            "figure" => &[&[], &["data-embed"]],
            "li" => &[&[], &["data-checked"]],
            "ul" => &[&[], &["data-gallery"]],
            "p" => &[&[], &["data-button"]],
            "aside" => &[&["data-tone"]],
            "code" => &[&[], &["class"]],
            "td" | "th" => &[&[], &["colspan"], &["rowspan"], &["colspan", "rowspan"]],
            _ => &[&[]],
        };
        if !allowed.contains(&names.as_slice()) {
            return Err(format!("attributes {names:?} on <{name}>"));
        }
        let box_ = matches!(
            parent,
            "" | "blockquote" | "li" | "td" | "th" | "aside" | "details"
        );
        let fits = match name {
            "br" => holds_text,
            "code" if parent == "pre" => true,
            "a" if parent == "figure" => true,
            _ if INLINE.contains(&name) => holds_text,
            "p" | "h2" | "h3" | "h4" | "ul" | "ol" | "blockquote" | "pre" | "table" | "hr" => box_,
            "figure" | "aside" | "details" => box_,
            "summary" => parent == "details",
            "img" => matches!(parent, "figure" | "a"),
            "figcaption" | "video" | "audio" => parent == "figure",
            "li" => matches!(parent, "ul" | "ol"),
            "thead" | "tbody" => parent == "table",
            "tr" => matches!(parent, "thead" | "tbody"),
            "td" | "th" => parent == "tr",
            _ => false,
        };
        if !fits {
            return Err(format!("<{name}> in <{parent}>"));
        }
        if !matches!(name, "br" | "hr" | "img") {
            open.push(name.to_owned());
        }
    }
    match open.pop() {
        Some(tag) => Err(format!("<{tag}> is left open")),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Limits, Note};
    use super::*;
    use url::Url;

    fn run(html: &str, autop: bool) -> (String, Vec<Note>) {
        let mut assets = Assets::new(
            Some(Url::parse("https://old.example").unwrap()),
            &Limits::default(),
        );
        let out = clean(
            html,
            Options {
                autop,
                titles: false,
            },
            &mut assets,
        );
        check(&out).unwrap_or_else(|e| panic!("{e}\nin:  {html}\nout: {out}"));
        let again = clean(
            &out,
            Options {
                autop: false,
                titles: true,
            },
            &mut assets,
        );
        assert_eq!(again, out, "not stable for {html}");
        (out, assets.finish().1.finish())
    }

    fn html(source: &str) -> String {
        run(source, false).0
    }

    fn classic(source: &str) -> String {
        run(source, true).0
    }

    #[test]
    fn keeps_words_and_formatting_in_order() {
        assert_eq!(
            html(
                r#"<p class="x" style="color:red">Hello <strong>bold <i>both</i></strong> and <a href="https://e.example/x" onclick="x()">a link</a> here.</p>"#
            ),
            r#"<p>Hello <strong>bold <em>both</em></strong> and <a href="https://e.example/x">a link</a> here.</p>"#
        );
        assert_eq!(
            html("loose <b>text</b>"),
            "<p>loose <strong>text</strong></p>"
        );
        assert_eq!(
            html("<b>a </b>b<b> </b>c <b></b>d<br><br/>e<br>"),
            "<p><strong>a</strong> b c d</p><p>e</p>"
        );
        assert_eq!(
            html("<h1>One</h1><h2>Two</h2><h5>Five</h5>"),
            "<h2>One</h2><h2>Two</h2><h4>Five</h4>"
        );
        assert_eq!(
            html("<b><p>a</p><p>b</p></b>"),
            "<p><strong>a</strong></p><p><strong>b</strong></p>"
        );
        assert_eq!(
            html("<p>R&amp;D &lt;b&gt; &eacute; <q>said</q></p><p>&nbsp;</p><p>&zwj;</p><p> </p>"),
            "<p>R&amp;D &lt;b&gt; é “said”</p>"
        );
    }

    #[test]
    fn unsafe_markup_is_gone() {
        let (out, notes) = run(
            r#"<p onmouseover="x()">a<script>alert(1)</script><style>p{}</style><a href="javascript:x()">b</a><svg><script>c</script></svg><form action="/x"><input name="q">d</form></p><img src="x" onerror="x()"><img src="javascript:x()">"#,
            false,
        );
        assert_eq!(
            out,
            r#"<p>ab</p><figure><img src="https://old.example/x" alt=""></figure>"#
        );
        let names: Vec<&str> = notes.iter().map(|n| n.name.as_str()).collect();
        for name in ["script", "svg", "form", "javascript: link"] {
            assert!(names.contains(&name), "{name}: {names:?}");
        }
    }

    #[test]
    fn pictures_are_blocks_with_their_caption() {
        assert_eq!(
            html(
                r#"<p>a <a href="/big.jpg"><img src="/s.jpg" alt="S &quot;1&quot;" width="30" height="20px"></a> b</p>"#
            ),
            r#"<p>a</p><figure><img src="https://old.example/s.jpg" alt="S &quot;1&quot;" width="30" height="20"></figure><p>b</p>"#
        );
        assert_eq!(
            html(
                r#"<figure><a href="/shop/"><img src="/s.jpg"></a><figcaption>Our <b>shop</b></figcaption></figure>"#
            ),
            r#"<figure><a href="/shop/"><img src="https://old.example/s.jpg" alt=""></a><figcaption>Our <strong>shop</strong></figcaption></figure>"#
        );
        assert_eq!(
            html(
                r#"<div class="wp-caption"><img data-src="/real.jpg" src="data:image/gif;base64,R0lGODlhAQABAAAAACw="><p class="wp-caption-text">Text</p></div>"#
            ),
            r#"<figure><img src="https://old.example/real.jpg" alt=""><figcaption>Text</figcaption></figure>"#
        );
        // The caption of a whole gallery follows it.
        assert_eq!(
            html(
                r#"<figure class="wp-block-gallery"><figure><img src="/1.jpg"></figure><figure><img src="/2.jpg"><figcaption>Two</figcaption></figure><figcaption>Both</figcaption></figure>"#
            ),
            r#"<ul data-gallery="3"><li><figure><img src="https://old.example/1.jpg" alt=""></figure></li><li><figure><img src="https://old.example/2.jpg" alt=""><figcaption>Two</figcaption></figure></li></ul><p>Both</p>"#
        );
        assert_eq!(
            html(
                r#"<p>Hi <img class="emoji" alt="🙂" src="https://s.w.org/x.svg"><img src="/p.gif" width="1" height="1"></p>"#
            ),
            "<p>Hi 🙂</p>"
        );
        assert_eq!(
            html(r#"<img srcset="/s.jpg 480w, /l.jpg 1600w, /m.jpg 960w">"#),
            r#"<figure><img src="https://old.example/l.jpg" alt=""></figure>"#
        );
    }

    #[test]
    fn galleries_stay_together() {
        let shown = |n: u8, caption: &str| {
            format!("<li><figure><img src=\"https://old.example/{n}.jpg\" alt=\"\">{caption}</figure></li>")
        };
        // As WordPress wrote its block at first, and what it made of its shortcode.
        for (source, columns) in [
            (
                r#"<figure class="wp-block-gallery columns-4 is-cropped"><ul class="blocks-gallery-grid"><li class="blocks-gallery-item"><figure><a href="/1.jpg"><img src="/1.jpg"></a><figcaption>One</figcaption></figure></li><li><figure><img src="/2.jpg"></figure></li></ul></figure>"#,
                4,
            ),
            (
                r#"<div class="gallery galleryid-3 gallery-columns-9"><dl class="gallery-item"><dt class="gallery-icon"><a href="/1.jpg"><img src="/1.jpg"></a></dt><dd class="wp-caption-text gallery-caption">One</dd></dl><dl class="gallery-item"><dt><img src="/2.jpg"></dt></dl><br style="clear: both"></div>"#,
                5,
            ),
        ] {
            let want = shown(1, "<figcaption>One</figcaption>") + &shown(2, "");
            assert_eq!(
                html(source),
                format!("<ul data-gallery=\"{columns}\">{want}</ul>")
            );
        }
        // With anything else in it, or one picture, it is what is in it.
        assert_eq!(
            html(r#"<div class="gallery"><p>Our shop</p><img src="/1.jpg"></div>"#),
            r#"<p>Our shop</p><figure><img src="https://old.example/1.jpg" alt=""></figure>"#
        );
        assert_eq!(
            html(
                r#"<figure class="wp-block-gallery"><figure><img src="/1.jpg"></figure></figure>"#
            ),
            r#"<figure><img src="https://old.example/1.jpg" alt=""></figure>"#
        );
    }

    #[test]
    fn buttons_folds_and_callouts_keep_their_form() {
        assert_eq!(
            html(
                r#"<div class="wp-block-buttons"><div class="wp-block-button"><a class="wp-block-button__link wp-element-button" href="/order/"><strong>Order</strong> now</a></div><div class="wp-block-button is-style-outline"><a class="wp-block-button__link" href="/x/" target="_blank">More</a></div><div class="wp-block-button"><a class="wp-block-button__link">Soon</a></div></div>"#
            ),
            "<p data-button=\"filled\"><a href=\"/order/\">Order now</a></p>\
             <p data-button=\"outline\"><a href=\"/x/\" rel=\"noopener\" target=\"_blank\">More</a></p><p>Soon</p>"
        );
        assert_eq!(
            html(
                r#"<details class="wp-block-details"><summary>How <b>long</b>?</summary><p>An hour</p><ul><li>or two</li></ul></details><details><p>No line</p></details>"#
            ),
            "<details><summary>How <strong>long</strong>?</summary><p>An hour</p><ul><li>or two</li></ul></details><p>No line</p>"
        );
        assert_eq!(
            html(
                r#"<blockquote class="markdown-alert-caution"><p>Hot</p></blockquote><aside><p>Beside</p></aside>"#
            ),
            "<aside data-tone=\"warning\"><p>Hot</p></aside><p>Beside</p>"
        );
        // Where only a line fits, their words stay.
        assert_eq!(
            html(
                r#"<figure><img src="/1.jpg"><figcaption><a class="kg-btn" href="/x/">Go</a></figcaption></figure>"#
            ),
            r#"<figure><img src="https://old.example/1.jpg" alt=""><figcaption><a href="/x/">Go</a></figcaption></figure>"#
        );
    }

    #[test]
    fn known_players_become_embeds_and_others_links() {
        let youtube = r#"<figure data-embed="https://www.youtube.com/embed/dQw4w9WgXcQ"></figure>"#;
        assert_eq!(
            html(r#"<p><iframe src="//www.youtube.com/embed/dQw4w9WgXcQ"></iframe></p>"#),
            youtube
        );
        assert_eq!(
            html(
                r#"<figure class="wp-block-embed"><div class="wp-block-embed__wrapper">
                https://youtu.be/dQw4w9WgXcQ
                </div><figcaption>Watch</figcaption></figure>"#
            ),
            r#"<figure data-embed="https://youtu.be/dQw4w9WgXcQ"><figcaption>Watch</figcaption></figure>"#
        );
        let (out, notes) = run(
            r#"<iframe src="https://player.example/v/1?a=1&amp;b=2"></iframe><video controls><source src="https://cdn.example/clip.mp4"></video>"#,
            false,
        );
        assert_eq!(
            out,
            r#"<p><a href="https://player.example/v/1?a=1&amp;b=2">https://player.example/v/1?a=1&amp;b=2</a></p><p><a href="https://cdn.example/clip.mp4">https://cdn.example/clip.mp4</a></p>"#
        );
        assert_eq!(notes.len(), 2, "{notes:?}");
        assert!(notes.iter().all(|n| n.kind == NoteKind::Embed));
    }

    #[test]
    fn films_recordings_and_files_of_the_old_site_come_along() {
        let (out, notes) = run(
            r#"<figure class="wp-block-video"><video controls src="/up/Our%20tour.mp4" poster="/p.jpg"></video><figcaption>In <em>May</em></figcaption></figure>
            <p>Listen: <audio controls title="Talk &quot;one&quot;"><source src="http://www.old.example/up/talk.mp3" type="audio/mpeg"></audio></p>
            <div class="wp-block-file"><object data="/up/list.pdf"></object><a id="x" href="/up/list.pdf">Price <b>list</b></a><a href="/up/list.pdf" class="wp-block-file__button" download>Download</a></div>
            <p>See <a href="/up/list.pdf">the list</a>.</p>"#,
            false,
        );
        assert_eq!(
            out,
            r#"<figure><video src="https://old.example/up/Our%20tour.mp4" aria-label="Our tour"></video><figcaption>In <em>May</em></figcaption></figure><p>Listen:</p><figure><audio src="https://old.example/up/talk.mp3" aria-label="Talk &quot;one&quot;"></audio></figure><figure><a href="https://old.example/up/list.pdf">Price list</a></figure><p>See <a href="https://old.example/up/list.pdf">the list</a>.</p>"#
        );
        assert!(notes.is_empty(), "{notes:?}");
        // Imported, each is what the library found it to be.
        let at = |n: char, ext: &str| format!("/media/{}.{ext}", n.to_string().repeat(64));
        let place = |found: &str| {
            let to = match found.rsplit('/').next() {
                Some("Our%20tour.mp4") => at('a', "mp4"),
                Some("talk.mp3") => at('b', "zip"),
                _ => at('c', "pdf"),
            };
            Change::To(to)
        };
        let stored = rewrite(&out, &mut |href| place(href), &mut |key| place(key));
        let (film, talk, list) = (at('a', "mp4"), at('b', "zip"), at('c', "pdf"));
        assert_eq!(
            stored,
            format!(
                r#"<figure><video src="{film}" aria-label="Our tour"></video><figcaption>In <em>May</em></figcaption></figure><p>Listen:</p><figure><a href="{talk}">Talk &quot;one&quot;</a></figure><figure><a href="{list}">Price list</a></figure><p>See <a href="{list}">the list</a>.</p>"#
            )
        );
        assert_eq!(gesso_render::sanitize_rich_text(&stored), stored);
    }

    #[test]
    fn lists_tables_quotes_and_code() {
        assert_eq!(
            html("<ul><li>a<ul><li>b</li></ul></li><ul><li>c</li></ul><li></li><li><p>d</p><p>e</p></li></ul>"),
            "<ul><li>a<ul><li>b</li></ul><ul><li>c</li></ul></li><li><p>d</p><p>e</p></li></ul>"
        );
        assert_eq!(
            html(
                r#"<ul><li><input type="checkbox" checked disabled> done</li><li><label><input type=checkbox> open</label></li></ul>"#
            ),
            r#"<ul><li data-checked="true">done</li><li data-checked="false">open</li></ul>"#
        );
        assert_eq!(
            html("<table><caption>Prices</caption><thead><tr><th colspan=2>A</th></tr></thead><tr><td><p>1</p><p>2</p></td><td></td></tr></table>"),
            r#"<table><thead><tr><th colspan="2">A</th></tr></thead><tbody><tr><td>1<br>2</td><td></td></tr></tbody></table><p>Prices</p>"#
        );
        assert_eq!(
            html("<blockquote>Said<footer>— Me</footer></blockquote>"),
            "<blockquote><p>Said</p><p>— Me</p></blockquote>"
        );
        assert_eq!(
            html("<pre class=\"brush: php; x\">\nif (a &lt; b) {\n  <b>go</b>();\n}\n</pre>"),
            "<pre><code class=\"language-php\">if (a &lt; b) {\n  go();\n}</code></pre>"
        );
        assert_eq!(
            html("<dl><dt>Term</dt><dd>Meaning</dd></dl><hr>"),
            "<p><strong>Term</strong></p><p>Meaning</p><hr>"
        );
    }

    #[test]
    fn line_breaks_count_in_classic_text() {
        assert_eq!(
            classic("One\ntwo <b>three\n\nfour</b>\r\n\r\n\n<h2>Head</h2>\nfive\n<ul>\n<li>x</li>\n</ul>\n"),
            "<p>One<br>two <strong>three</strong></p><p><strong>four</strong></p><h2>Head</h2><p>five</p><ul><li>x</li></ul>"
        );
        assert_eq!(classic("a<br />\nb"), "<p>a<br>b</p>");
        assert_eq!(
            classic("<pre>a\n\nb</pre>"),
            "<pre><code>a\n\nb</code></pre>"
        );
        assert_eq!(
            classic("See\n\nhttps://vimeo.com/76979871\n\nand https://vimeo.com/76979871 too"),
            r#"<p>See</p><figure data-embed="https://vimeo.com/76979871"></figure><p>and https://vimeo.com/76979871 too</p>"#
        );
    }

    #[test]
    fn columns_of_wordpress_are_named() {
        let (out, notes) = run(
            "<!-- wp:columns --><div class=\"wp-block-columns\"><!-- wp:column --><div class=\"wp-block-column\"><p>Left</p></div><!-- /wp:column -->\
             <!-- wp:column --><div class=\"wp-block-column\"><p>Right</p></div><!-- /wp:column --></div><!-- /wp:columns -->",
            true,
        );
        assert_eq!(out, "<p>Left</p><p>Right</p>");
        let notes: Vec<_> = notes.iter().map(|n| (n.kind, n.name.as_str())).collect();
        assert_eq!(notes, [(NoteKind::Block, "columns")]);
    }

    #[test]
    fn wordpress_blocks_bring_their_own_paragraphs() {
        let (out, notes) = run(
            "Before\n\nblank\n\n<!-- wp:paragraph -->\n<p>In\na block</p>\n<!-- /wp:paragraph -->\n\n\
             <!-- wp:syntaxhighlighter/code {\"language\":\"js\"} --><pre>x()</pre><!-- /wp:syntaxhighlighter/code -->\
             <!-- wp:latest-posts {\"postsToShow\":3} /-->after\n\nit",
            true,
        );
        assert_eq!(
            out,
            "<p>Before</p><p>blank</p><p>In a block</p><pre><code class=\"language-js\">x()</code></pre><p>after</p><p>it</p>"
        );
        assert_eq!(notes.len(), 1);
        assert_eq!(
            (notes[0].kind, notes[0].name.as_str()),
            (NoteKind::Block, "latest-posts")
        );
    }

    #[test]
    fn repeated_formatting_cannot_blow_up_the_output() {
        let source = format!(
            "<a href=\"https://e.example/{}\"><b><i><u>{}",
            "x".repeat(1900),
            "y\n\n".repeat(100_000)
        );
        let mut assets = Assets::new(None, &Limits::default());
        let out = clean(
            &source,
            Options {
                autop: true,
                titles: true,
            },
            &mut assets,
        );
        check(&out).unwrap();
        assert!(out.len() < source.len() * 5, "{}", out.len());
        assert_eq!(out.matches('y').count(), 100_000);
    }

    #[test]
    fn addresses_can_be_replaced_afterwards() {
        let body = html(
            r#"<p><a href="/old/?a=1&amp;b=2">A</a> <a href="/gone/">B <b>b</b></a> <a href="https://e.example/">C</a></p><figure><a href="/old/"><img src="/1.jpg"></a><figcaption>See <a href="/old/">it</a></figcaption></figure><figure><img src="/2.jpg"><figcaption>x</figcaption></figure><figure data-embed="https://youtu.be/dQw4w9WgXcQ"></figure>"#,
        );
        let out = rewrite(
            &body,
            &mut |href| match href {
                "/old/?a=1&b=2" => Change::To("/new/?q=\"".into()),
                "/old/" => Change::To("/new/".into()),
                "/gone/" => Change::Remove,
                _ => Change::Keep,
            },
            &mut |src| match src {
                "https://old.example/1.jpg" => Change::To("/media/aa.jpg".into()),
                _ => Change::Remove,
            },
        );
        assert_eq!(
            out,
            r#"<p><a href="/new/?q=&quot;">A</a> B <strong>b</strong> <a href="https://e.example/">C</a></p><figure><a href="/new/"><img src="/media/aa.jpg" alt=""></a><figcaption>See <a href="/new/">it</a></figcaption></figure><figure data-embed="https://youtu.be/dQw4w9WgXcQ"></figure>"#
        );
        let keep = &mut |_: &str| Change::Keep;
        assert_eq!(rewrite(&body, keep, &mut |_: &str| Change::Keep), body);
    }
}
