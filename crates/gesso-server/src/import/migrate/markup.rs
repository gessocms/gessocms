//! A forgiving HTML parser with fixed limits. It never fails: broken markup
//! costs formatting, not words.

use crate::import::entities;

/// Deeper elements are read as if their tags were not there.
const MAX_DEPTH: usize = 64;
/// Elements per document. Later tags are dropped, their text stays.
const MAX_ELEMENTS: usize = 100_000;
const MAX_ATTRS: usize = 32;
/// Dropped start tags remembered, to drop their end tags as well.
const MAX_FLATTENED: usize = 1_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Node {
    Text(String),
    /// Kept because WordPress marks its blocks with comments.
    Comment(String),
    Element(Element),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Element {
    /// Lowercase.
    pub tag: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<Node>,
}

impl Element {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    pub fn has_class(&self, class: &str) -> bool {
        self.attr("class")
            .is_some_and(|c| c.split_ascii_whitespace().any(|c| c == class))
    }
}

pub fn escape_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        push_escaped(&mut out, c);
    }
    out
}

pub fn escape_attr(s: &str) -> String {
    escape_text(s).replace('"', "&quot;")
}

pub fn push_escaped(out: &mut String, c: char) {
    match c {
        '&' => out.push_str("&amp;"),
        '<' => out.push_str("&lt;"),
        '>' => out.push_str("&gt;"),
        _ => out.push(c),
    }
}

/// All text of `nodes` in order.
pub fn text_of(nodes: &[Node]) -> String {
    fn walk(nodes: &[Node], out: &mut String) {
        for node in nodes {
            match node {
                Node::Text(t) => out.push_str(t),
                Node::Comment(_) => {}
                Node::Element(e) if e.tag == "br" => out.push('\n'),
                Node::Element(e) => walk(&e.children, out),
            }
        }
    }
    let mut out = String::new();
    walk(nodes, &mut out);
    out
}

/// One line of plain text, for descriptions.
pub fn plain(html: &str) -> String {
    fn walk(nodes: &[Node], out: &mut String) {
        for node in nodes {
            match node {
                Node::Text(t) => out.push_str(t),
                Node::Comment(_) => {}
                Node::Element(e) => {
                    let gap = !is_inline(&e.tag);
                    if gap {
                        out.push(' ');
                    }
                    walk(&e.children, out);
                    if gap {
                        out.push(' ');
                    }
                }
            }
        }
    }
    let mut out = String::new();
    walk(&parse(html), &mut out);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_inline(tag: &str) -> bool {
    matches!(
        tag,
        "a" | "abbr"
            | "b"
            | "cite"
            | "code"
            | "del"
            | "em"
            | "i"
            | "ins"
            | "kbd"
            | "mark"
            | "q"
            | "s"
            | "small"
            | "span"
            | "strong"
            | "sub"
            | "sup"
            | "time"
            | "u"
    )
}

fn is_void(tag: &str) -> bool {
    matches!(
        tag,
        "area"
            | "base"
            | "br"
            | "col"
            | "hr"
            | "img"
            | "input"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
}

/// Elements whose content is not HTML and is never shown as text.
fn is_opaque(tag: &str) -> bool {
    matches!(
        tag,
        "script"
            | "style"
            | "template"
            | "noscript"
            | "iframe"
            | "noembed"
            | "noframes"
            | "textarea"
            | "title"
            | "xmp"
    )
}

/// Opening one of these ends an open paragraph.
fn ends_paragraph(tag: &str) -> bool {
    matches!(
        tag,
        "address"
            | "article"
            | "aside"
            | "blockquote"
            | "div"
            | "dl"
            | "fieldset"
            | "figure"
            | "footer"
            | "form"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "header"
            | "hr"
            | "main"
            | "nav"
            | "ol"
            | "p"
            | "pre"
            | "section"
            | "table"
            | "ul"
    )
}

/// Open elements that `tag` closes when it starts, and where to stop looking.
fn implied_end(tag: &str) -> Option<(&'static [&'static str], &'static [&'static str])> {
    Some(match tag {
        "li" => (&["li"], &["ul", "ol"]),
        "dt" | "dd" => (&["dt", "dd"], &["dl"]),
        "td" | "th" => (&["td", "th"], &["tr", "table"]),
        "tr" => (&["tr"], &["table"]),
        "thead" | "tbody" | "tfoot" => (&["thead", "tbody", "tfoot"], &["table"]),
        "option" => (&["option"], &["select"]),
        _ => return None,
    })
}

pub fn parse(html: &str) -> Vec<Node> {
    let mut parser = Parser {
        src: html,
        at: 0,
        stack: vec![Element::default()],
        elements: 0,
        flattened: Vec::new(),
        comments_end: true,
        endless: Vec::new(),
    };
    parser.run();
    while parser.stack.len() > 1 {
        parser.close_top();
    }
    parser.stack.pop().map(|e| e.children).unwrap_or_default()
}

struct Parser<'a> {
    src: &'a str,
    at: usize,
    /// Open elements. The first one stands for the document.
    stack: Vec<Element>,
    elements: usize,
    /// Tags opened past the limits, so their end tags are ignored too.
    flattened: Vec<String>,
    /// False once a comment without an end was seen.
    comments_end: bool,
    /// Opaque elements known to have no end tag further on.
    endless: Vec<String>,
}

struct OpenTag {
    tag: String,
    attrs: Vec<(String, String)>,
    closed: bool,
}

impl Parser<'_> {
    fn run(&mut self) {
        while self.at < self.src.len() {
            let rest = &self.src[self.at..];
            let text = rest.find('<').unwrap_or(rest.len());
            if text > 0 {
                self.text(&rest[..text]);
                self.at += text;
                continue;
            }
            if rest.starts_with("<!--") {
                self.comment();
            } else if let Some(name) = rest.strip_prefix("</") {
                match rest.find('>') {
                    Some(end) => {
                        let len = name.bytes().take_while(|b| is_name(*b)).count();
                        self.end_tag(&name[..len].to_ascii_lowercase());
                        self.at += end + 1;
                    }
                    None => self.rest_as_text(),
                }
            } else if rest.starts_with("<!") || rest.starts_with("<?") {
                match rest.find('>') {
                    Some(end) => self.at += end + 1,
                    None => self.rest_as_text(),
                }
            } else if rest.as_bytes().get(1).is_some_and(u8::is_ascii_alphabetic) {
                match self.open_tag() {
                    Some(tag) => self.start_tag(tag),
                    // Nothing after this point closes the tag, so looking
                    // again from the next `<` would only cost time.
                    None => self.rest_as_text(),
                }
            } else {
                self.text("<");
                self.at += 1;
            }
        }
    }

    fn rest_as_text(&mut self) {
        let rest = &self.src[self.at..];
        self.text(rest);
        self.at = self.src.len();
    }

    fn push(&mut self, node: Node) {
        if let Some(top) = self.stack.last_mut() {
            top.children.push(node);
        }
    }

    fn text(&mut self, raw: &str) {
        let text = entities::decode(raw);
        let Some(top) = self.stack.last_mut() else {
            return;
        };
        if let Some(Node::Text(last)) = top.children.last_mut() {
            last.push_str(&text);
        } else {
            top.children.push(Node::Text(text.into_owned()));
        }
    }

    fn comment(&mut self) {
        let body = &self.src[self.at + 4..];
        let end = self.comments_end.then(|| body.find("-->")).flatten();
        match end {
            Some(end) => {
                if self.elements < MAX_ELEMENTS {
                    self.elements += 1;
                    self.push(Node::Comment(body[..end].trim().to_owned()));
                }
                self.at += 4 + end + 3;
            }
            None => {
                self.comments_end = false;
                self.at += 4;
            }
        }
    }

    /// Read `<name attr=…>` at `self.at`. `None` when it never ends.
    fn open_tag(&mut self) -> Option<OpenTag> {
        let b = self.src.as_bytes();
        let mut i = self.at + 1;
        let start = i;
        while i < b.len() && is_name(b[i]) {
            i += 1;
        }
        let tag = self.src[start..i].to_ascii_lowercase();
        let mut attrs: Vec<(String, String)> = Vec::new();
        let mut closed = false;
        loop {
            while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'/') {
                closed = b[i] == b'/';
                i += 1;
            }
            match b.get(i)? {
                b'>' => {
                    self.at = i + 1;
                    return Some(OpenTag { tag, attrs, closed });
                }
                _ => closed = false,
            }
            let start = i;
            i += 1;
            while i < b.len() && !b[i].is_ascii_whitespace() && !matches!(b[i], b'=' | b'>' | b'/')
            {
                i += 1;
            }
            let name = start..i;
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            let mut value = 0..0;
            if b.get(i) == Some(&b'=') {
                i += 1;
                while i < b.len() && b[i].is_ascii_whitespace() {
                    i += 1;
                }
                match *b.get(i)? {
                    quote @ (b'"' | b'\'') => {
                        let from = i + 1;
                        let len = b[from..].iter().position(|c| *c == quote)?;
                        value = from..from + len;
                        i = from + len + 1;
                    }
                    _ => {
                        let from = i;
                        while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'>' {
                            i += 1;
                        }
                        value = from..i;
                    }
                }
            }
            // `i` may have stopped inside a character only at ASCII bytes, so
            // both ranges are on boundaries.
            let name = self.src.get(name)?.to_ascii_lowercase();
            if attrs.len() < MAX_ATTRS && !attrs.iter().any(|(k, _)| *k == name) {
                let value = self.src.get(value)?;
                attrs.push((name, entities::decode(value).into_owned()));
            }
        }
    }

    fn start_tag(&mut self, open: OpenTag) {
        let OpenTag { tag, attrs, closed } = open;
        if is_opaque(&tag) {
            if !closed {
                self.skip_content(&tag);
            }
            self.elements += 1;
            if self.elements < MAX_ELEMENTS {
                self.push(Node::Element(Element {
                    tag,
                    attrs,
                    children: Vec::new(),
                }));
            }
            return;
        }
        if ends_paragraph(&tag) {
            self.close_until(&["p"], &["td", "th", "li", "blockquote", "div", "table"]);
        }
        if let Some((close, stop)) = implied_end(&tag) {
            self.close_until(close, stop);
        }
        let void = is_void(&tag);
        self.elements += 1;
        if self.elements >= MAX_ELEMENTS || (self.stack.len() > MAX_DEPTH && !void) {
            if !void && self.flattened.len() < MAX_FLATTENED {
                self.flattened.push(tag);
            }
            return;
        }
        let element = Element {
            tag,
            attrs,
            children: Vec::new(),
        };
        // `<div/>` is an open tag in HTML.
        if void {
            self.push(Node::Element(element));
        } else {
            self.stack.push(element);
        }
    }

    fn skip_content(&mut self, tag: &str) {
        if self.endless.iter().any(|t| t == tag) {
            return;
        }
        let b = &self.src.as_bytes()[self.at..];
        let mut i = 0;
        while let Some(lt) = b[i..].iter().position(|c| *c == b'<') {
            i += lt;
            let name = &b[i + 1..];
            if name.first() == Some(&b'/')
                && name.len() > tag.len()
                && name[1..=tag.len()].eq_ignore_ascii_case(tag.as_bytes())
            {
                let end = b[i..].iter().position(|c| *c == b'>');
                self.at += end.map_or(b.len(), |e| i + e + 1);
                return;
            }
            i += 1;
        }
        // A script that never ends is not text. The rest after a stray
        // `<iframe>` most likely is.
        if matches!(tag, "script" | "style") {
            self.at = self.src.len();
        } else {
            self.endless.push(tag.to_owned());
        }
    }

    fn end_tag(&mut self, tag: &str) {
        if let Some(i) = self.flattened.iter().rposition(|t| t == tag) {
            self.flattened.truncate(i);
            return;
        }
        // An end tag inside a table cell does not reach out of the cell.
        let inside = matches!(
            tag,
            "table" | "tr" | "td" | "th" | "thead" | "tbody" | "tfoot"
        );
        for i in (1..self.stack.len()).rev() {
            let open = &self.stack[i].tag;
            if open == tag {
                while self.stack.len() > i {
                    self.close_top();
                }
                return;
            }
            if !inside && matches!(open.as_str(), "td" | "th") {
                return;
            }
        }
    }

    fn close_until(&mut self, close: &[&str], stop: &[&str]) {
        for i in (1..self.stack.len()).rev() {
            let open = self.stack[i].tag.as_str();
            if close.contains(&open) {
                while self.stack.len() > i {
                    self.close_top();
                }
                return;
            }
            if stop.contains(&open) {
                return;
            }
        }
    }

    fn close_top(&mut self) {
        if self.stack.len() > 1 {
            if let Some(done) = self.stack.pop() {
                self.push(Node::Element(done));
            }
        }
    }
}

fn is_name(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b':' | b'_')
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `tag(child,"text")`, short enough to read.
    fn show(nodes: &[Node]) -> String {
        nodes
            .iter()
            .map(|n| match n {
                Node::Text(t) => format!("{t:?}"),
                Node::Comment(c) => format!("<!{c}>"),
                Node::Element(e) => format!("{}({})", e.tag, show(&e.children)),
            })
            .collect::<Vec<_>>()
            .join(",")
    }

    fn tree(html: &str) -> String {
        show(&parse(html))
    }

    #[test]
    fn omitted_end_tags_are_understood() {
        assert_eq!(tree("<p>a<p>b"), r#"p("a"),p("b")"#);
        assert_eq!(
            tree("<ul><li>a<ul><li>b</ul><li>c</ul>d"),
            r#"ul(li("a",ul(li("b"))),li("c")),"d""#
        );
        assert_eq!(
            tree("<table><tr><td>a<td>b<tr><td>c</table>"),
            r#"table(tr(td("a"),td("b")),tr(td("c")))"#
        );
        assert_eq!(tree("<p>a<div>b</div>c"), r#"p("a"),div("b"),"c""#);
    }

    #[test]
    fn broken_markup_keeps_the_words() {
        assert_eq!(tree("a < b <3 & c"), r#""a < b <3 & c""#);
        assert_eq!(tree("<b><i>x</b>y</i>z"), r#"b(i("x")),"yz""#);
        assert_eq!(tree("</p>x</div>"), r#""x""#);
        assert_eq!(tree("x <a href=\"y"), r#""x <a href=\"y""#);
        assert_eq!(tree("x <!-- y"), r#""x  y""#);
        assert_eq!(
            tree("<table><tr><td>a</div>b</td></tr></table>"),
            r#"table(tr(td("ab")))"#
        );
        assert_eq!(
            tree("a<script>if (1<2) x()</script>b"),
            r#""a",script(),"b""#
        );
        assert_eq!(tree("<iframe src=x /> a"), r#"iframe()," a""#);
        assert_eq!(tree("<iframe src=x>a"), r#"iframe(),"a""#);
    }

    #[test]
    fn attributes_in_every_spelling() {
        let nodes = parse(r#"<img src=a.png ALT='it&#39;s "x"' data-x width = "3" src=b hidden/>"#);
        let Node::Element(img) = &nodes[0] else {
            panic!()
        };
        assert_eq!(img.attr("src"), Some("a.png"));
        assert_eq!(img.attr("alt"), Some("it's \"x\""));
        assert_eq!(img.attr("width"), Some("3"));
        assert_eq!(img.attr("data-x"), Some(""));
        assert_eq!(img.attr("hidden"), Some(""));
    }

    #[test]
    fn hostile_documents_stay_cheap() {
        let n = 1 << 20;
        for unit in [
            "<div>",
            "<b><i>",
            "</div>",
            "<",
            "<!--",
            "<a x=",
            "<a x='",
            "<a x=\"",
            "<a x=' y=\"",
            "<!",
            "</",
            "&",
            "<li>",
            "<td>",
            "<p><b>",
            "<script>",
            "<table><tr><td>",
            "<a/",
            "é<",
            "<iframe>",
            "<u></b>",
        ] {
            let html = unit.repeat(n / unit.len());
            let start = std::time::Instant::now();
            let nodes = parse(&html);
            let took = start.elapsed();
            assert!(took.as_secs() < 4, "{unit}: {took:?}");
            assert!(depth(&nodes) <= MAX_DEPTH + 1, "{unit}");
        }
    }

    fn depth(nodes: &[Node]) -> usize {
        nodes
            .iter()
            .map(|n| match n {
                Node::Element(e) => 1 + depth(&e.children),
                _ => 0,
            })
            .max()
            .unwrap_or(0)
    }

    #[test]
    fn text_past_the_limits_survives() {
        let html = format!("{}deep{}", "<div>".repeat(500), "</div>".repeat(500));
        assert_eq!(text_of(&parse(&html)), "deep");
        let html = format!("{}<p>last</p>", "<br>".repeat(MAX_ELEMENTS + 5));
        assert!(text_of(&parse(&html)).ends_with("last"));
    }

    #[test]
    fn plain_text_of_blocks_is_spaced() {
        assert_eq!(
            plain("<h2>A</h2><p>b <b>c</b>d<br>e &amp; f</p>"),
            "A b cd e & f"
        );
    }
}
