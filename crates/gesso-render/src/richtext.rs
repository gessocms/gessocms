//! Rich text: what it may contain, and how it is published.
//!
//! `richtext.json` is the allowlist. The editor reads the same file, and
//! `tests/richtext_cases.json` holds the cases both sides are checked against.
//!
//! Input is read into a small tree and written again from nothing but names
//! and values this file knows, so markup cannot get through by being broken.
//! The tree also follows the nesting rules of HTML (a list holds items, a
//! table holds rows, a paragraph holds no blocks). A browser therefore builds
//! exactly the elements written here and cannot move them around.

use crate::embed::{parse_embed, EmbedProvider};
use crate::escape::{escape_attr_into, escape_text_into};
use crate::model::ImageAsset;
use crate::sanitize::{sanitize_url, UrlKind};
use serde::Deserialize;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use std::sync::OnceLock;

/// Default look of published rich text. One rule per line; comments and line
/// ends are left out of the page. Shared with the editor.
const STYLESHEET: &str = include_str!("richtext.css");

/// Marks an element whose content is styled by [`stylesheet`].
pub(crate) const CLASS: &str = "gesso-rich";

pub(crate) fn stylesheet() -> &'static str {
    static CSS: OnceLock<String> = OnceLock::new();
    CSS.get_or_init(|| rules(STYLESHEET).collect())
}

fn rules(css: &'static str) -> impl Iterator<Item = &'static str> {
    css.lines()
        .map(str::trim)
        .filter(|line| !line.starts_with("/*"))
}

/// What a page of a site with dark mode needs besides.
pub(crate) fn dark_stylesheet() -> impl Iterator<Item = &'static str> {
    rules(include_str!("richtext-dark.css"))
}

/// What a page needs besides when its text has a film, a recording or a file.
pub(crate) fn files_stylesheet() -> impl Iterator<Item = &'static str> {
    rules(include_str!("files.css"))
}

/// What a page needs besides when its text has a gallery, a callout, text that
/// folds out or a button.
pub(crate) fn parts_stylesheet() -> impl Iterator<Item = &'static str> {
    rules(include_str!("parts.css"))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", bound(deserialize = "'de: 'static"))]
struct Allowlist {
    elements: HashMap<&'static str, Vec<(&'static str, Check)>>,
    rename: HashMap<&'static str, &'static str>,
    drop: BTreeSet<&'static str>,
    /// Extensions of library files that play.
    video: Vec<&'static str>,
    audio: Vec<&'static str>,
    /// What a callout is for, and how a button looks.
    tone: Vec<&'static str>,
    button: Vec<&'static str>,
    sizes: Vec<&'static str>,
    rel: Vec<&'static str>,
    max_depth: usize,
}

/// Whether this tag may stand in rich text, by itself or by the name it gets.
pub(crate) fn knows(tag: &str) -> bool {
    let list = allowlist();
    list.elements.contains_key(tag) || list.rename.contains_key(tag)
}

/// What an attribute value must be to stay.
#[derive(Debug, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Check {
    Audio,
    Blank,
    Bool,
    Button,
    Columns,
    Embed,
    Language,
    Link,
    Media,
    Number,
    Pixels,
    Rel,
    Size,
    Span,
    Text,
    Tone,
    Video,
}

fn allowlist() -> &'static Allowlist {
    static LIST: OnceLock<Allowlist> = OnceLock::new();
    LIST.get_or_init(|| {
        serde_json::from_str(include_str!("richtext.json")).expect("richtext.json is valid")
    })
}

pub(crate) type Attrs = Vec<(&'static str, String)>;

/// Attribute values and text are kept escaped, ready to write.
#[derive(Debug, Clone)]
pub(crate) struct Element {
    pub(crate) tag: &'static str,
    pub(crate) attrs: Attrs,
    pub(crate) children: Vec<Piece>,
    /// While it is open: whether the text at its end is only space, once known.
    /// Asking the text itself each time would read all of it for every token.
    pub(crate) ends_blank: Option<bool>,
}

#[derive(Debug, Clone)]
pub(crate) enum Piece {
    Text(String),
    Element(Element),
}

impl Element {
    pub(crate) fn new(tag: &'static str, attrs: Attrs) -> Self {
        Self {
            tag,
            attrs,
            children: Vec::new(),
            ends_blank: None,
        }
    }

    /// Whether words, or another inline element, stand at its end.
    fn ends_in_line(&mut self) -> bool {
        match self.children.last() {
            Some(Piece::Text(text)) => !*self.ends_blank.get_or_insert_with(|| is_blank(text)),
            Some(piece) => piece.is_inline(),
            None => false,
        }
    }

    /// Add `raw` to the text at its end.
    fn push_text(&mut self, raw: &str) {
        if !matches!(self.children.last(), Some(Piece::Text(_))) {
            self.children.push(Piece::Text(String::new()));
            self.ends_blank = Some(true);
        }
        if let Some(Piece::Text(text)) = self.children.last_mut() {
            let from = text.len();
            escape_html_into(raw, text, escape_text_into);
            self.ends_blank = (self.ends_blank).map(|blank| blank && is_blank(&text[from..]));
        }
    }

    pub(crate) fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v.as_str())
    }
}

impl Piece {
    pub(crate) fn is_blank(&self) -> bool {
        matches!(self, Self::Text(t) if is_blank(t))
    }

    /// Only space, whatever marks are around it.
    fn shows_nothing(&self) -> bool {
        match self {
            Self::Text(t) => is_blank(t),
            Self::Element(e) => is_format(e.tag) && e.children.iter().all(Self::shows_nothing),
        }
    }

    pub(crate) fn is_inline(&self) -> bool {
        match self {
            Self::Text(_) => true,
            Self::Element(e) => is_format(e.tag) || matches!(e.tag, "br" | "img"),
        }
    }
}

pub(crate) fn is_blank(s: &str) -> bool {
    s.bytes().all(|b| b.is_ascii_whitespace())
}

/// Inline elements that wrap text.
pub(crate) fn is_format(tag: &str) -> bool {
    matches!(
        tag,
        "a" | "b" | "code" | "em" | "i" | "mark" | "s" | "strong" | "sub" | "sup" | "u"
    )
}

/// Blocks that hold a line of text and no other block.
fn is_text_block(tag: &str) -> bool {
    matches!(tag, "p" | "pre" | "figcaption" | "summary") || is_heading(tag)
}

pub(crate) fn is_heading(tag: &str) -> bool {
    matches!(tag, "h2" | "h3" | "h4" | "h5" | "h6")
}

/// What plays in a figure of its own.
fn is_player(tag: &str) -> bool {
    matches!(tag, "video" | "audio")
}

fn is_table_part(tag: &str) -> bool {
    matches!(tag, "thead" | "tbody" | "tr" | "td" | "th")
}

// ---------------------------------------------------------------- reading

enum Token<'a> {
    Text(&'a str),
    Start {
        name: Cow<'a, str>,
        attrs: Raw<'a>,
        closed: bool,
    },
    End(Cow<'a, str>),
}

/// The attributes of a tag as they were written, names in small letters.
type Raw<'a> = Vec<(Cow<'a, str>, &'a str)>;

/// Names are small already nearly always, and then need no copy.
fn small(name: &str) -> Cow<'_, str> {
    if name.bytes().any(|b| b.is_ascii_uppercase()) {
        Cow::Owned(name.to_ascii_lowercase())
    } else {
        Cow::Borrowed(name)
    }
}

/// Attributes read from one tag. What counts comes long before this many.
const MAX_ATTRS: usize = 100;

/// Splits HTML the way a browser does. Comments, doctypes and processing
/// instructions are skipped. An unfinished tag at the end is text.
struct Tokens<'a> {
    rest: &'a str,
}

fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{c}')
}

impl<'a> Tokens<'a> {
    fn new(input: &'a str) -> Self {
        Self { rest: input }
    }

    fn take(&mut self, n: usize) -> &'a str {
        let (head, tail) = self.rest.split_at(n);
        self.rest = tail;
        head
    }

    fn skip_comment(&mut self) {
        let body = &self.rest[4..];
        let end = if body.starts_with('>') {
            1
        } else if body.starts_with("->") {
            2
        } else {
            // One look for both ends: a search for each would read on to the
            // end of the text behind every comment that has the other one.
            let ends = ["--", "--!"];
            body.match_indices('>')
                .find(|(at, _)| ends.iter().any(|end| body[..*at].ends_with(end)))
                .map_or(body.len(), |(at, _)| at + 1)
        };
        self.take(4 + end);
    }

    /// Everything up to the end tag of `name`, for elements whose content is
    /// not markup.
    fn skip_raw(&mut self, name: &str) {
        let bytes = self.rest.as_bytes();
        let mut from = 0;
        while let Some(at) = self.rest[from..].find("</").map(|at| from + at) {
            let end = at + 2 + name.len();
            let named = bytes
                .get(at + 2..end)
                .is_some_and(|n| n.eq_ignore_ascii_case(name.as_bytes()));
            if named && !matches!(bytes.get(end), Some(b) if b.is_ascii_alphanumeric()) {
                self.take(at);
                return;
            }
            from = at + 2;
        }
        self.rest = "";
    }

    /// Reads a tag that starts at `<`. `None` when it never ends.
    fn tag(&mut self) -> Option<Token<'a>> {
        let end_tag = self.rest.starts_with("</");
        let mut s = &self.rest[if end_tag { 2 } else { 1 }..];
        let stop = |c: char| is_space(c) || matches!(c, '/' | '>');
        let at = s.find(stop)?;
        let name = small(&s[..at]);
        s = &s[at..];
        let mut attrs: Raw<'a> = Vec::new();
        let closed = loop {
            let before = s;
            s = s.trim_start_matches(|c| is_space(c) || c == '/');
            let slash = before[..before.len() - s.len()].ends_with('/');
            if let Some(tail) = s.strip_prefix('>') {
                s = tail;
                break slash;
            }
            // A name may start with `=`, which is then part of it.
            let first = s.chars().next()?.len_utf8();
            let at = first + s[first..].find(|c| stop(c) || c == '=')?;
            let key = small(&s[..at]);
            s = s[at..].trim_start_matches(is_space);
            let mut value = "";
            if let Some(tail) = s.strip_prefix('=') {
                s = tail.trim_start_matches(is_space);
                if let Some(q) = s.chars().next().filter(|c| matches!(c, '"' | '\'')) {
                    let at = s[1..].find(q)?;
                    value = &s[1..=at];
                    s = &s[at + 2..];
                } else {
                    let at = s.find(|c| is_space(c) || c == '>')?;
                    value = &s[..at];
                    s = &s[at..];
                }
            }
            if attrs.len() < MAX_ATTRS && !attrs.iter().any(|(k, _)| *k == key) {
                attrs.push((key, value));
            }
        };
        self.rest = s;
        Some(if end_tag {
            Token::End(name)
        } else {
            Token::Start {
                name,
                attrs,
                closed,
            }
        })
    }
}

impl<'a> Iterator for Tokens<'a> {
    type Item = Token<'a>;

    fn next(&mut self) -> Option<Token<'a>> {
        while !self.rest.is_empty() {
            if !self.rest.starts_with('<') {
                let n = self.rest.find('<').unwrap_or(self.rest.len());
                return Some(Token::Text(self.take(n)));
            }
            if self.rest.starts_with("<!--") {
                self.skip_comment();
                continue;
            }
            let mut after = self.rest[1..].chars();
            match (after.next(), after.next()) {
                (Some(c), _) | (Some('/'), Some(c)) if c.is_ascii_alphabetic() => {
                    return Some(match self.tag() {
                        Some(token) => token,
                        None => Token::Text(self.take(self.rest.len())),
                    });
                }
                (Some('!' | '?' | '/'), _) => {
                    let n = self.rest.find('>').map_or(self.rest.len(), |at| at + 1);
                    self.take(n);
                }
                _ => return Some(Token::Text(self.take(1))),
            }
        }
        None
    }
}

/// Length of the character reference `s` starts with, or 0.
pub(crate) fn reference_len(s: &str) -> usize {
    // No name is longer; looking no further keeps a run of `&` cheap.
    let Some(end) = s.bytes().take(40).position(|b| b == b';') else {
        return 0;
    };
    let name = &s[1..end];
    let ok = match name.strip_prefix('#') {
        Some(n) => match n.strip_prefix(['x', 'X']) {
            Some(hex) => !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit()),
            None => !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()),
        },
        None => !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric()),
    };
    if ok {
        end + 1
    } else {
        0
    }
}

/// Escape text that is already HTML. Character references such as `&amp;` stay
/// as they are: they can only ever be text.
fn escape_html_into(mut s: &str, out: &mut String, escape: fn(&str, &mut String)) {
    while let Some(at) = s.find('&') {
        escape(&s[..at], out);
        let len = reference_len(&s[at..]);
        if len == 0 {
            out.push_str("&amp;");
        } else {
            out.push_str(&s[at..at + len]);
        }
        s = &s[at + len.max(1)..];
    }
    escape(s, out);
}

/// Replace character references. Names that cannot matter in an address stay.
pub(crate) fn decode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let len = reference_len(&rest[at..]);
        let name = &rest[at + 1..(at + len).max(at + 2) - 1];
        let code = match name.strip_prefix('#') {
            Some(n) => match n.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok(),
                None => n.parse().ok(),
            }
            .and_then(char::from_u32),
            None => match name {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some('\u{a0}'),
                "colon" => Some(':'),
                "sol" => Some('/'),
                "Tab" => Some('\t'),
                "NewLine" => Some('\n'),
                _ => None,
            },
        };
        match code.filter(|_| len > 0) {
            Some(c) => out.push(c),
            None => out.push_str(&rest[at..at + len.max(1)]),
        }
        rest = &rest[at + len.max(1)..];
    }
    out.push_str(rest);
    out
}

/// The id in a media library address, `/media/<id>[-<width>].<ext>`.
fn media_id(src: &str) -> Option<&str> {
    let (stem, ext) = src.strip_prefix("/media/")?.split_once('.')?;
    let (id, width) = match stem.split_once('-') {
        Some((id, w)) => (id, Some(w)),
        None => (stem, None),
    };
    let ok = id.len() == 64
        && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        && width
            .is_none_or(|w| (1..=5).contains(&w.len()) && w.bytes().all(|b| b.is_ascii_digit()))
        && matches!(ext, "jpg" | "png" | "webp" | "gif" | "svg");
    ok.then_some(id)
}

/// The library file whose address is exactly `src`, whatever its type. `None`
/// for any other address, one with a `?` or `#` behind it, and a resized copy.
fn media_file_id(src: &str) -> Option<&str> {
    let (id, ext) = src.strip_prefix("/media/")?.split_once('.')?;
    let ok = id.len() == 64
        && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        && (1..=4).contains(&ext.len())
        && ext
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
    ok.then_some(id)
}

/// Whether `src` is exactly the address of a library file of one of these types.
fn is_file_of(src: &str, types: &[&str]) -> bool {
    media_file_id(src).is_some()
        && matches!(src.rsplit_once('.'), Some((_, ext)) if types.contains(&ext))
}

/// The element that plays the library file at `src`, if one does.
#[must_use]
pub fn player_of(src: &str) -> Option<&'static str> {
    let list = allowlist();
    if is_file_of(src, &list.video) {
        Some("video")
    } else {
        is_file_of(src, &list.audio).then_some("audio")
    }
}

/// The value to write for `raw`, escaped, or `None` to leave it out. Escaping
/// happens here for every rule, so that none has to be trusted with it.
fn check(check: Check, raw: &str) -> Option<String> {
    let mut out = String::with_capacity(raw.len());
    if check == Check::Text {
        escape_html_into(raw, &mut out, escape_attr_into);
    } else {
        let value = match raw.contains('&') {
            true => Cow::Owned(decode(raw)),
            false => Cow::Borrowed(raw),
        };
        escape_attr_into(&accepted(check, value.trim())?, &mut out);
    }
    Some(out)
}

/// What a rule keeps of a value, without references. `None` when it is refused.
fn accepted(check: Check, value: &str) -> Option<String> {
    let list = allowlist();
    let number = |max: u32| {
        value
            .parse::<u32>()
            .ok()
            .filter(|n| (1..=max).contains(n))
            .map(|n| n.to_string())
    };
    let one_of = |all: &[&str]| all.contains(&value).then(|| value.to_owned());
    match check {
        Check::Audio => is_file_of(value, &list.audio).then(|| value.to_owned()),
        Check::Video => is_file_of(value, &list.video).then(|| value.to_owned()),
        Check::Blank => value
            .eq_ignore_ascii_case("_blank")
            .then(|| "_blank".to_owned()),
        Check::Bool => one_of(&["true", "false"]),
        Check::Button => one_of(&list.button),
        // How many pictures stand beside each other.
        Check::Columns => {
            let columns = value.parse::<u32>().unwrap_or(3).clamp(2, 5);
            Some(columns.to_string())
        }
        Check::Embed => parse_embed(value).map(|_| value.to_owned()),
        Check::Language => value
            .split_ascii_whitespace()
            .find(|c| {
                c.strip_prefix("language-").is_some_and(|l| {
                    (1..=32).contains(&l.len())
                        && l.bytes().all(|b| {
                            b.is_ascii_lowercase()
                                || b.is_ascii_digit()
                                || matches!(b, b'+' | b'#' | b'.' | b'_' | b'-')
                        })
                })
            })
            .map(str::to_owned),
        Check::Link => sanitize_url(value, UrlKind::Link),
        // Or what stands for a picture that a suggestion brings along.
        Check::Media => {
            (media_id(value).is_some() || is_file_of(value, &["file"])).then(|| value.to_owned())
        }
        Check::Number => number(99_999),
        Check::Pixels => number(20_000),
        Check::Rel => {
            let words: Vec<String> = value
                .split_ascii_whitespace()
                .map(str::to_ascii_lowercase)
                .collect();
            let kept: Vec<&str> = (list.rel.iter().copied())
                .filter(|r| words.iter().any(|w| w == r))
                .collect();
            (!kept.is_empty()).then(|| kept.join(" "))
        }
        Check::Size => one_of(&list.sizes),
        Check::Span => number(100).filter(|n| n != "1"),
        Check::Text => Some(value.to_owned()),
        Check::Tone => one_of(&list.tone),
    }
}

/// The attributes of `tag` that may stay, in the order they are written.
fn clean_attrs(tag: &str, attrs: &Raw<'_>) -> Attrs {
    let Some(allowed) = allowlist().elements.get(tag) else {
        return Vec::new();
    };
    let mut out: Attrs = allowed
        .iter()
        .filter_map(|&(name, rule)| {
            let (_, raw) = attrs.iter().find(|(n, _)| n == name)?;
            Some((name, check(rule, raw)?))
        })
        .collect();
    if tag == "a" && out.iter().any(|(n, _)| *n == "target") {
        // The page a link opens in a new tab must not reach back to this one.
        match out.iter_mut().find(|(n, _)| *n == "rel") {
            Some((_, rel)) if rel.split(' ').any(|r| r == "noopener") => {}
            Some((_, rel)) => {
                if let Some(kept) = check(Check::Rel, &format!("{rel} noopener")) {
                    *rel = kept;
                }
            }
            None => {
                let at = out.iter().position(|(n, _)| *n == "target").unwrap_or(0);
                out.insert(at, ("rel", "noopener".into()));
            }
        }
    }
    if tag == "img" && !out.iter().any(|(n, _)| *n == "alt") {
        let at = out.len().min(1);
        out.insert(at, ("alt", String::new()));
    }
    out
}

// ---------------------------------------------------------------- building

struct Format {
    id: usize,
    tag: &'static str,
    attrs: Attrs,
    /// How many blocks were open when it started. It ends with the innermost.
    depth: usize,
}

/// Builds the tree. `stack[0]` is the text itself; the blocks that are open
/// follow, then the inline elements written so far, one per entry of `open`.
struct Builder {
    stack: Vec<Element>,
    open: Vec<usize>,
    formats: Vec<Format>,
    next_id: usize,
    /// Tables open inside the cell of another one. Their cells become lines.
    nested_tables: usize,
    /// Bytes left for inline tags. One long link around thousands of blocks
    /// is written once per block, which must not fill the disk.
    budget: usize,
}

impl Builder {
    fn new(input_len: usize) -> Self {
        Self {
            budget: input_len * 4 + 4096,
            stack: vec![Element::new("", Vec::new())],
            open: Vec::new(),
            formats: Vec::new(),
            next_id: 0,
            nested_tables: 0,
        }
    }

    fn blocks(&self) -> usize {
        self.stack.len() - self.open.len()
    }

    /// The innermost open block.
    fn block(&self) -> &'static str {
        self.stack[self.blocks() - 1].tag
    }

    fn top(&mut self) -> &mut Element {
        self.stack.last_mut().expect("the text itself stays open")
    }

    /// Close the innermost element and hand it to its parent.
    fn pop(&mut self) {
        let done = self.stack.pop().expect("only opened elements are closed");
        if self.open.pop().is_none() {
            let depth = self.stack.len();
            self.formats.retain(|f| f.depth <= depth);
            if done.tag == "table" {
                self.nested_tables = 0;
            }
        }
        let top = self.top();
        finish(done, top);
        // What is left of a figure can end in a text of its own.
        top.ends_blank = None;
    }

    fn close_formats(&mut self, keep: usize) {
        while self.open.len() > keep {
            self.pop();
        }
    }

    /// Close blocks until `len` elements are left open.
    fn close_blocks(&mut self, len: usize) {
        self.close_formats(0);
        while self.stack.len() > len {
            self.pop();
        }
    }

    /// Close the line of text that is open, for a block that cannot be in it.
    fn close_text(&mut self) {
        self.close_formats(0);
        if is_text_block(self.block()) {
            // `<p><figure>`: the paragraph never held anything.
            if self.block() == "p" && self.top().children.is_empty() {
                self.stack.pop();
                let depth = self.stack.len();
                self.formats.retain(|f| f.depth <= depth);
            } else {
                self.pop();
            }
        }
    }

    fn push(&mut self, tag: &'static str, attrs: Attrs) {
        self.stack.push(Element::new(tag, attrs));
    }

    /// Open what a list or table needs before it can hold content.
    fn open_place(&mut self) {
        loop {
            let tag = match self.block() {
                "ul" | "ol" => "li",
                "table" => "tbody",
                "thead" | "tbody" => "tr",
                "tr" => "td",
                _ => return,
            };
            self.close_formats(0);
            self.push(tag, Vec::new());
        }
    }

    fn open_block(&mut self, tag: &'static str, attrs: Attrs) {
        self.close_text();
        self.open_place();
        self.push(tag, attrs);
    }

    /// Make the open inline elements match the ones the author has open. Code
    /// blocks hold plain text, in one `code` at most.
    fn open_formats(&mut self, start_new: bool) {
        let in_pre = self.block() == "pre";
        // Mostly they match already, as between two words.
        let ids = self.formats.iter().map(|f| f.id);
        if ids.eq(self.open.iter().copied()) && (!in_pre || self.open.is_empty()) {
            return;
        }
        let mut wanted: Vec<&Format> = self.formats.iter().collect();
        if in_pre {
            wanted.retain(|f| f.tag == "code");
            wanted.truncate(1);
        }
        let same = (self.open.iter().zip(&wanted))
            .take_while(|(open, f)| **open == f.id)
            .count();
        let new: Vec<(usize, Element)> = (wanted[same..].iter())
            .map(|f| (f.id, Element::new(f.tag, f.attrs.clone())))
            .collect();
        self.close_formats(same);
        if start_new {
            for (id, el) in new {
                let values: usize = el.attrs.iter().map(|(n, v)| n.len() + v.len() + 4).sum();
                match self.budget.checked_sub(el.tag.len() * 2 + 5 + values) {
                    Some(left) => self.budget = left,
                    None => return self.formats.clear(),
                }
                self.stack.push(el);
                self.open.push(id);
            }
        }
    }

    fn text(&mut self, raw: &str) {
        let block = self.block();
        let mut start_new = true;
        if is_blank(raw) && !is_text_block(block) {
            if matches!(block, "ul" | "ol" | "table" | "thead" | "tbody" | "tr") {
                return;
            }
            // Space between blocks belongs to no inline element.
            start_new = !self.open.is_empty() || self.top().ends_in_line();
        } else {
            self.open_place();
        }
        self.open_formats(start_new);
        self.top().push_text(raw);
    }

    fn inline(&mut self, el: Element) {
        self.open_place();
        self.open_formats(true);
        self.top().children.push(Piece::Element(el));
    }

    /// Something that plays goes straight into a figure, whatever it was in.
    fn player(&mut self, el: Option<Element>) {
        let Some(el) = el.filter(|el| el.attr("src").is_some()) else {
            return;
        };
        if self.block() == "pre" || self.stack.len() + 1 >= allowlist().max_depth {
            return;
        }
        self.close_text();
        if self.block() == "figure" {
            self.top().children.push(Piece::Element(el));
        } else {
            self.open_block("figure", Vec::new());
            self.top().children.push(Piece::Element(el));
            self.pop();
        }
    }

    /// Position of the innermost open `tag`, not looking past a `wall`.
    fn find(&self, tags: &[&str], walls: &[&str]) -> Option<usize> {
        for i in (1..self.blocks()).rev() {
            let tag = self.stack[i].tag;
            if tags.contains(&tag) {
                return Some(i);
            }
            if walls.contains(&tag) {
                return None;
            }
        }
        None
    }

    fn start(&mut self, tag: &'static str, raw: &Raw<'_>) {
        let in_pre = self.block() == "pre";
        let full = self.stack.len() + self.formats.len() >= allowlist().max_depth;
        let mut attrs = clean_attrs(tag, raw);
        // The line that is always there is one line: a heading in it is its words.
        if self.block() == "summary" && (tag == "p" || is_heading(tag)) {
            if !self.top().children.is_empty() {
                self.text(" ");
            }
            return;
        }
        match tag {
            "br" if in_pre => self.text("\n"),
            "br" => self.inline(Element::new(tag, attrs)),
            "img" => {
                if !in_pre && attrs.iter().any(|(n, _)| *n == "src") {
                    self.inline(Element::new(tag, attrs));
                }
            }
            "hr" => {
                self.open_block(tag, attrs);
                self.pop();
            }
            _ if is_format(tag) => {
                // A code block holds plain text.
                if full || in_pre && tag != "code" {
                    return;
                }
                if !in_pre && tag == "code" {
                    attrs.clear();
                }
                if tag == "a" {
                    self.formats.retain(|f| f.tag != "a");
                }
                self.next_id += 1;
                self.formats.push(Format {
                    id: self.next_id,
                    tag,
                    attrs,
                    depth: self.blocks(),
                });
                if in_pre {
                    self.open_formats(true);
                }
            }
            "td" | "th" if self.nested_tables > 0 || self.find(&["table"], &[]).is_none() => {
                if !full {
                    self.open_block("p", Vec::new());
                }
            }
            _ if is_table_part(tag)
                && (self.nested_tables > 0 || self.find(&["table"], &[]).is_none()) =>
            {
                self.close_text();
            }
            "table" if self.find(&["table"], &[]).is_some() => {
                self.close_text();
                self.nested_tables += 1;
            }
            _ if full => {}
            "figcaption" => match self.find(&["figure"], &["td", "th", "blockquote", "li"]) {
                Some(at) => {
                    self.close_blocks(at + 1);
                    self.push(tag, attrs);
                }
                None => self.open_block("p", Vec::new()),
            },
            "summary" => {
                let walls = ["td", "th", "blockquote", "li", "figure", "aside"];
                match self.find(&["details"], &walls) {
                    Some(at) => {
                        self.close_blocks(at + 1);
                        self.push(tag, attrs);
                    }
                    None => self.open_block("p", Vec::new()),
                }
            }
            "ul" | "ol" => {
                self.close_text();
                if matches!(self.block(), "ul" | "ol") {
                    // A list directly in a list belongs to the item before it.
                    let list = self.top();
                    list.ends_blank = None;
                    if let Some(Piece::Element(item)) = list.children.pop() {
                        self.stack.push(item);
                    }
                }
                self.open_block(tag, attrs);
            }
            "li" => {
                self.close_formats(0);
                match self.find(
                    &["ul", "ol"],
                    &["td", "th", "blockquote", "figure", "aside", "details"],
                ) {
                    Some(at) => self.close_blocks(at + 1),
                    None => self.open_block("ul", Vec::new()),
                }
                self.push(tag, attrs);
            }
            "thead" | "tbody" => {
                let at = self.find(&["table"], &[]).unwrap_or(0);
                self.close_blocks(at + 1);
                self.push(tag, attrs);
            }
            "tr" => {
                let at = self
                    .find(&["thead", "tbody", "table"], &[])
                    .unwrap_or_default();
                self.close_blocks(at + 1);
                if self.block() == "table" {
                    self.push("tbody", Vec::new());
                }
                self.push(tag, attrs);
            }
            "td" | "th" => {
                let at = self
                    .find(&["tr", "thead", "tbody", "table"], &[])
                    .unwrap_or_default();
                self.close_blocks(at + 1);
                if self.block() == "table" {
                    self.push("tbody", Vec::new());
                }
                if self.block() != "tr" {
                    self.push("tr", Vec::new());
                }
                self.push(tag, attrs);
            }
            _ => self.open_block(tag, attrs),
        }
    }

    fn end(&mut self, tag: &'static str) {
        let block = self.block();
        match tag {
            _ if is_format(tag) => {
                if let Some(at) = self.formats.iter().rposition(|f| f.tag == tag) {
                    self.formats.remove(at);
                }
            }
            _ if is_text_block(tag) => {
                if block == tag || is_heading(tag) && is_heading(block) {
                    self.close_formats(0);
                    self.pop();
                }
            }
            _ if self.nested_tables > 0 && (tag == "table" || is_table_part(tag)) => {
                self.close_text();
                self.nested_tables -= usize::from(tag == "table");
            }
            _ => {
                let walls: &[&str] = match tag {
                    "li" => &["ul", "ol", "td", "th"],
                    "table" | "thead" | "tbody" | "tr" | "td" | "th" => &["table"],
                    _ => &["td", "th"],
                };
                if let Some(at) = self.find(&[tag], walls) {
                    self.close_blocks(at);
                }
            }
        }
    }

    fn finish(mut self) -> Vec<Piece> {
        self.close_blocks(1);
        self.stack.remove(0).children
    }
}

/// Put what a closed element leaves into its parent. Lists, tables and inline
/// elements with nothing in them go; a figure without a picture is unwrapped.
fn finish(mut el: Element, parent: &mut Element) {
    let empty = el.children.is_empty();
    match el.tag {
        "ul" | "ol" | "table" | "thead" | "tbody" | "tr" if empty => return,
        // An empty code block still has its language.
        tag if is_format(tag) && empty && parent.tag != "pre" => return,
        "thead" if !parent.children.is_empty() => el.tag = "tbody",
        "figure" => return parent.children.extend(finish_figure(el)),
        "aside" if el.children.iter().all(Piece::is_blank) => return,
        "details" => return parent.children.extend(finish_details(el)),
        "p" if el.attr("data-button").is_some() => finish_button(&mut el),
        "ul" if el.attr("data-gallery").is_some() => {
            finish_gallery(&mut el);
            // As when its pictures did not come along with an import.
            if el.children.is_empty() {
                return;
            }
        }
        _ => {}
    }
    parent.children.push(Piece::Element(el));
}

/// Text that folds out starts with the one line that is always there. It may be
/// empty, while somebody still writes it.
fn finish_details(mut el: Element) -> Vec<Piece> {
    let mut line = None;
    let mut rest = Vec::new();
    for piece in std::mem::take(&mut el.children) {
        match piece {
            Piece::Element(c) if c.tag == "summary" && line.is_none() => line = Some(c),
            Piece::Element(c) if c.tag == "summary" => {
                rest.push(Piece::Element(Element { tag: "p", ..c }));
            }
            piece => rest.push(piece),
        }
    }
    let line = line.unwrap_or_else(|| Element::new("summary", Vec::new()));
    if line.children.iter().chain(&rest).all(Piece::shows_nothing) {
        return Vec::new();
    }
    el.children = std::iter::once(Piece::Element(line)).chain(rest).collect();
    vec![Piece::Element(el)]
}

/// A button is a line with one link and nothing else, and says it in plain
/// words. Any other line is not one.
fn finish_button(el: &mut Element) {
    let mut inside = el.children.iter().filter(|piece| !piece.is_blank());
    let link = match (inside.next(), inside.next()) {
        (Some(only), None) => lone_link(only),
        _ => None,
    };
    match link {
        Some(link) => el.children = vec![Piece::Element(link)],
        None => el.attrs.clear(),
    }
}

/// The link in `piece` with its words, without the marks around and in it.
fn lone_link(piece: &Piece) -> Option<Element> {
    let Piece::Element(el) = piece else {
        return None;
    };
    if el.tag != "a" {
        let mut inside = el.children.iter().filter(|c| !c.is_blank());
        let (Some(only), None) = (inside.next(), inside.next()) else {
            return None;
        };
        return is_format(el.tag).then(|| lone_link(only))?;
    }
    el.attr("href")?;
    let mut words = String::new();
    words_into(&el.children, &mut words);
    (!is_blank(&words)).then(|| Element {
        children: vec![Piece::Text(words)],
        ..Element::new("a", el.attrs.clone())
    })
}

/// A gallery is a list of pictures, each with its own caption and link. A list
/// with anything else in it is an ordinary one.
fn finish_gallery(el: &mut Element) {
    let mut shown = Vec::new();
    for item in &el.children {
        let Piece::Element(item) = item else { continue };
        for piece in item.children.iter().filter(|piece| !piece.is_blank()) {
            let figure = match piece {
                Piece::Element(figure) if figure.tag == "figure" => figure.clone(),
                _ => Element {
                    children: picture(piece).into_iter().map(Piece::Element).collect(),
                    ..Element::new("figure", Vec::new())
                },
            };
            if !matches!(figure.children.first(), Some(piece) if picture(piece).is_some()) {
                return el.attrs.clear();
            }
            shown.push(Element {
                children: vec![Piece::Element(Element {
                    attrs: Vec::new(),
                    ..figure
                })],
                ..Element::new("li", Vec::new())
            });
        }
    }
    el.children = shown.into_iter().map(Piece::Element).collect();
}

/// The picture in `piece`: an image, or a link around one.
pub(crate) fn picture(piece: &Piece) -> Option<Element> {
    let Piece::Element(el) = piece else {
        return None;
    };
    if el.tag == "img" {
        return Some(el.clone());
    }
    let mut inside = el.children.iter().filter(|c| !c.is_blank());
    let (Some(only), None) = (inside.next(), inside.next()) else {
        return None;
    };
    if !is_format(el.tag) && el.tag != "p" {
        return None;
    }
    let found = picture(only)?;
    if el.tag != "a" || el.attrs.is_empty() || found.tag == "a" {
        return Some(found);
    }
    Some(Element {
        children: vec![Piece::Element(found)],
        ..el.clone()
    })
}

/// The link in `piece` when it leads to a file of the library: that is a file to
/// open or save. Its words are the name of the file and nothing more.
fn file(piece: &Piece) -> Option<Element> {
    let Piece::Element(el) = piece else {
        return None;
    };
    if el.tag != "a" {
        let mut inside = el.children.iter().filter(|c| !c.is_blank());
        let (Some(only), None) = (inside.next(), inside.next()) else {
            return None;
        };
        return (is_format(el.tag) || el.tag == "p").then(|| file(only))?;
    }
    let href = el.attr("href")?;
    linked_file(href).filter(|(src, _)| media_id(src).is_none())?;
    let mut name = String::new();
    words_into(&el.children, &mut name);
    (!is_blank(&name)).then(|| Element {
        children: vec![Piece::Text(name)],
        ..Element::new("a", vec![("href", href.to_owned())])
    })
}

/// The text of `pieces` as it is, without the marks around it.
fn words_into(pieces: &[Piece], out: &mut String) {
    for piece in pieces {
        match piece {
            Piece::Text(text) => out.push_str(text),
            Piece::Element(el) if el.tag == "br" => out.push(' '),
            Piece::Element(el) => words_into(&el.children, out),
        }
    }
}

/// A figure is one picture, embed, film, recording or file, then its caption.
/// Anything else in it follows after.
fn finish_figure(mut el: Element) -> Vec<Piece> {
    let mut caption = None;
    let mut shown = None;
    let mut rest = Vec::new();
    let embed = el.attr("data-embed").is_some();
    let is_caption = |piece: &Piece| matches!(piece, Piece::Element(c) if c.tag == "figcaption");
    let alone = el
        .children
        .iter()
        .filter(|piece| !piece.shows_nothing() && !is_caption(piece))
        .count()
        == 1;
    for piece in std::mem::take(&mut el.children) {
        match piece {
            piece if piece.shows_nothing() => {}
            Piece::Element(c) if is_player(c.tag) => {
                if !embed && shown.is_none() {
                    shown = Some(c);
                } else {
                    rest.push(Piece::Element(Element {
                        children: vec![Piece::Element(c)],
                        ..Element::new("figure", Vec::new())
                    }));
                }
            }
            Piece::Element(c) if c.tag == "figcaption" => {
                if c.children.iter().all(Piece::shows_nothing) {
                } else if caption.is_none() {
                    caption = Some(c);
                } else {
                    rest.push(Piece::Element(Element { tag: "p", ..c }));
                }
            }
            piece if !embed && shown.is_none() => {
                match picture(&piece).or_else(|| alone.then(|| file(&piece))?) {
                    Some(found) => shown = Some(found),
                    None => rest.push(piece),
                }
            }
            piece => rest.push(piece),
        }
    }
    if !embed && shown.is_none() {
        rest.extend(caption.map(|c| Piece::Element(Element { tag: "p", ..c })));
        return rest;
    }
    el.children = (shown.into_iter().chain(caption))
        .map(Piece::Element)
        .collect();
    rest.insert(0, Piece::Element(el));
    rest
}

pub(crate) fn parse(input: &str) -> Vec<Piece> {
    if input.contains('\0') {
        return parse(&input.replace('\0', ""));
    }
    let list = allowlist();
    let mut out = Builder::new(input.len());
    let mut tokens = Tokens::new(input);
    // An element that is dropped with its content, and how often it is open.
    let mut dropping: Option<(Cow<'_, str>, usize)> = None;
    // The film or recording whose content that is. A browser shows none of it.
    let mut player: Option<Element> = None;
    // Whether each open `aside` is a callout. Another one is left out around its words.
    let mut asides: Vec<bool> = Vec::new();
    while let Some(token) = tokens.next() {
        if let Some((name, depth)) = &mut dropping {
            match token {
                Token::Start { name, attrs, .. } if name == "source" => {
                    if let Some(el) = &mut player {
                        let named = el.attrs.iter().any(|(n, _)| *n == "src");
                        let src = clean_attrs(el.tag, &attrs)
                            .into_iter()
                            .find(|(n, _)| *n == "src");
                        if let (false, Some(src)) = (named, src) {
                            el.attrs.insert(0, src);
                        }
                    }
                }
                Token::Start {
                    name: n, closed, ..
                } if n == *name && !closed => *depth += 1,
                Token::End(n) if n == *name => *depth -= 1,
                _ => {}
            }
            if *depth == 0 {
                dropping = None;
                out.player(player.take());
            }
            continue;
        }
        let known = |name: &str| {
            let name = list.rename.get(name).copied().unwrap_or(name);
            list.elements.get_key_value(name).map(|(tag, _)| *tag)
        };
        match token {
            Token::Text(text) => out.text(text),
            Token::End(name) => {
                if name == "aside" && asides.pop() != Some(true) {
                } else if let Some(tag) = known(&name) {
                    out.end(tag);
                }
            }
            Token::Start {
                name,
                attrs,
                closed,
            } => {
                if list.drop.contains(&*name) {
                    match &*name {
                        "iframe" | "noembed" | "noframes" | "noscript" | "script" | "style"
                        | "textarea" | "title" | "xmp" => tokens.skip_raw(&name),
                        // Only drawings may close themselves.
                        "math" | "svg" if closed => {}
                        _ => dropping = Some((name, 1)),
                    }
                } else if let Some(tag) = known(&name) {
                    if tag == "aside" {
                        let callout = !clean_attrs(tag, &attrs).is_empty();
                        asides.push(callout);
                        if !callout {
                            continue;
                        }
                    }
                    if is_player(tag) {
                        player = Some(Element::new(tag, clean_attrs(tag, &attrs)));
                        dropping = Some((name, 1));
                    } else {
                        out.start(tag, &attrs);
                    }
                }
            }
        }
    }
    out.player(player);
    out.finish()
}

// ---------------------------------------------------------------- writing

pub(crate) fn write_tag(tag: &str, attrs: &[(&'static str, String)], out: &mut String) {
    out.push('<');
    out.push_str(tag);
    for (name, value) in attrs {
        let _ = write!(out, " {name}=\"{value}\"");
    }
    out.push('>');
}

fn close_tag(tag: &str, out: &mut String) {
    let _ = write!(out, "</{tag}>");
}

pub(crate) fn write_stored(pieces: &[Piece], out: &mut String) {
    for piece in pieces {
        match piece {
            Piece::Text(text) => out.push_str(text),
            Piece::Element(el) => {
                write_tag(el.tag, &el.attrs, out);
                if !matches!(el.tag, "br" | "hr" | "img") {
                    write_stored(&el.children, out);
                    close_tag(el.tag, out);
                }
            }
        }
    }
}

/// `input` with only what the allowlist holds, well formed. Safe to store and
/// to send to API clients; cleaning it again changes nothing.
pub(crate) fn clean(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    if input.contains('<') {
        write_stored(&parse(input), &mut out);
    } else {
        escape_html_into(input, &mut out, escape_text_into);
    }
    out
}

/// Writes rich text into a published page: pictures with every size from the
/// media library, embeds as frames, tables that scroll on small screens.
pub(crate) struct Publisher<'a, 'i> {
    pub images: &'a BTreeMap<String, ImageAsset>,
    pub first_image: &'a mut bool,
    /// The `id` of each heading in it, on a page that lists its headings.
    pub ids: &'a mut dyn Iterator<Item = Option<&'i str>>,
    /// The room of the text itself, where that is worked out.
    pub room: Option<crate::room::Room>,
    /// How many pictures stand beside each other here. 0 outside of a gallery.
    pub columns: u32,
}

/// The level and the words of the headings in rich text, in order.
pub(crate) fn headings(input: &str) -> Vec<(u8, String)> {
    fn walk(pieces: &[Piece], out: &mut Vec<(u8, String)>) {
        for piece in pieces {
            let Piece::Element(el) = piece else { continue };
            match el.tag.strip_prefix('h').and_then(|n| n.parse().ok()) {
                Some(level) => out.push((level, plain(piece).trim().to_owned())),
                None => walk(&el.children, out),
            }
        }
    }
    let mut out = Vec::new();
    walk(&parse(input), &mut out);
    out
}

impl Publisher<'_, '_> {
    pub(crate) fn write(&mut self, input: &str, out: &mut String) {
        if input.contains('<') {
            self.pieces(&parse(input), "", out);
        } else {
            escape_html_into(input, out, escape_text_into);
        }
    }

    fn pieces(&mut self, pieces: &[Piece], parent: &str, out: &mut String) {
        for piece in pieces {
            match piece {
                Piece::Text(text) => out.push_str(text),
                Piece::Element(el) => self.element(el, parent, out),
            }
        }
    }

    fn element(&mut self, el: &Element, parent: &str, out: &mut String) {
        match el.tag {
            "br" | "hr" => write_tag(el.tag, &[], out),
            "img" => self.image(el, "", out),
            "table" => {
                out.push_str("<div class=\"gesso-table\"><table>");
                self.pieces(&el.children, "table", out);
                out.push_str("</table></div>");
            }
            "th" => {
                let scope = if parent == "thead" { "col" } else { "row" };
                let mut attrs = vec![("scope", scope.to_owned())];
                attrs.extend(el.attrs.iter().cloned());
                write_tag("th", &attrs, out);
                self.pieces(&el.children, "th", out);
                close_tag("th", out);
            }
            "li" if el.attr("data-checked").is_some() => self.task(el, out),
            "figure" => self.figure(el, out),
            "ul" if el.attr("data-gallery").is_some() => self.gallery(el, out),
            "aside" => {
                let mut attrs = el.attrs.clone();
                attrs.push(("role", "note".to_owned()));
                write_tag("aside", &attrs, out);
                self.pieces(&el.children, "aside", out);
                close_tag("aside", out);
            }
            // Without a line to open it by, it stands there open.
            "details" if nameless(el) => {
                self.pieces(el.children.get(1..).unwrap_or_default(), parent, out);
            }
            "p" if el.attr("data-button").is_some() && gone_button(el, self.images) => {}
            "a" if leads_to_gone(el, self.images) => self.pieces(&el.children, parent, out),
            tag if is_heading(tag) => {
                let id = self.ids.next().flatten();
                let id = id.map(|id| ("id", id.to_owned()));
                let attrs: Attrs = id.into_iter().chain(el.attrs.iter().cloned()).collect();
                write_tag(tag, &attrs, out);
                self.pieces(&el.children, tag, out);
                close_tag(tag, out);
            }
            tag => {
                write_tag(tag, &el.attrs, out);
                // Cells need to know whether their row is a heading.
                let parent = if tag == "tr" { parent } else { tag };
                self.pieces(&el.children, parent, out);
                close_tag(tag, out);
            }
        }
    }

    fn gallery(&mut self, el: &Element, out: &mut String) {
        let shown: Vec<&Element> = (el.children.iter())
            .filter_map(|item| match item {
                Piece::Element(item) => match item.children.first() {
                    Some(Piece::Element(figure)) if !only_gone(figure, self.images) => Some(figure),
                    _ => None,
                },
                Piece::Text(_) => None,
            })
            .collect();
        if shown.is_empty() {
            return;
        }
        let columns = el.attr("data-gallery").and_then(|n| n.parse().ok());
        self.columns = columns.unwrap_or(3);
        write_tag("ul", &el.attrs, out);
        for figure in shown {
            out.push_str("<li>");
            self.figure(figure, out);
            out.push_str("</li>");
        }
        close_tag("ul", out);
        self.columns = 0;
    }

    /// The first line of a task names its checkbox.
    fn task(&mut self, el: &Element, out: &mut String) {
        write_tag("li", &el.attrs, out);
        let line = |children: &[Piece]| {
            (children.iter())
                .position(|c| !c.is_inline())
                .unwrap_or(children.len())
        };
        let paragraph = match el.children.iter().position(|c| !c.is_blank()) {
            Some(at) => match &el.children[at] {
                Piece::Element(p) if p.tag == "p" => Some((at, p)),
                _ => None,
            },
            None => None,
        };
        let (label, rest) = match paragraph {
            Some((at, p)) => (p.children.as_slice(), &el.children[at + 1..]),
            None => el.children.split_at(line(&el.children)),
        };
        if paragraph.is_some() {
            out.push_str("<p>");
        }
        out.push_str("<label><input type=\"checkbox\" disabled");
        if el.attr("data-checked") == Some("true") {
            out.push_str(" checked");
        }
        out.push('>');
        self.pieces(label, "li", out);
        out.push_str("</label>");
        if paragraph.is_some() {
            out.push_str("</p>");
        }
        self.pieces(rest, "li", out);
        close_tag("li", out);
    }

    fn figure(&mut self, el: &Element, out: &mut String) {
        if only_gone(el, self.images) {
            return;
        }
        let size = el.attr("data-size").unwrap_or("");
        let mut attrs = el.attrs.clone();
        attrs.retain(|(n, _)| *n != "data-embed");
        if file_of(el).is_some() {
            attrs.insert(0, ("class", "gesso-file".into()));
        }
        write_tag("figure", &attrs, out);
        if let Some(embed) = el
            .attr("data-embed")
            .and_then(|url| parse_embed(&decode(url)))
        {
            let caption = el.children.iter().map(plain).collect::<String>();
            crate::html::write_frame(out, &embed, "", Some(caption.trim()));
        }
        for child in &el.children {
            match child {
                Piece::Element(img) if img.tag == "img" => self.image(img, size, out),
                Piece::Element(film) if is_player(film.tag) => self.player(film, out),
                Piece::Element(a) if file_link(a) => write_file(a, out),
                Piece::Element(a) if a.tag == "a" => {
                    let link = !leads_to_gone(a, self.images);
                    if link {
                        write_tag("a", &a.attrs, out);
                    }
                    for img in &a.children {
                        if let Piece::Element(img) = img {
                            self.image(img, size, out);
                        }
                    }
                    if link {
                        close_tag("a", out);
                    }
                }
                child => self.pieces(std::slice::from_ref(child), "figure", out),
            }
        }
        close_tag("figure", out);
    }

    /// Works without a script: the browser brings the buttons.
    fn player(&self, el: &Element, out: &mut String) {
        let mut attrs = el.attrs.clone();
        let asset = el.attr("src").and_then(|src| self.images.get(src));
        if let Some((w, h)) = asset.and_then(|a| a.width.zip(a.height)) {
            attrs.retain(|(name, _)| !matches!(*name, "width" | "height"));
            attrs.extend([("width", w.to_string()), ("height", h.to_string())]);
        }
        attrs.push(("preload", "metadata".into()));
        write_tag(el.tag, &attrs, out);
        out.truncate(out.len() - 1);
        out.push_str(if el.tag == "video" {
            " controls playsinline>"
        } else {
            " controls>"
        });
        for caption in asset.iter().flat_map(|asset| &asset.captions) {
            let value = |raw: &str| {
                let mut out = String::new();
                escape_attr_into(raw, &mut out);
                out
            };
            let attrs = [
                ("kind", "captions".to_owned()),
                ("src", value(&caption.src)),
                ("srclang", value(&caption.language)),
                ("label", value(&caption.label)),
            ];
            write_tag("track", &attrs, out);
            if caption.default {
                out.truncate(out.len() - 1);
                out.push_str(" default>");
            }
        }
        close_tag(el.tag, out);
    }

    fn image(&mut self, el: &Element, size: &str, out: &mut String) {
        let src = el.attr("src").unwrap_or_default();
        let plain;
        let asset = match self.images.get(src) {
            Some(found) if found.src.is_empty() => return,
            Some(found) => found,
            None => {
                plain = ImageAsset::new(src, "");
                &plain
            }
        };
        let number = |name| el.attr(name).and_then(|n| n.parse::<u32>().ok());
        let (mut width, mut height) = (number("width"), number("height"));
        if let (Some(w), Some(h)) = (asset.width, asset.height) {
            // The library knows the real shape. The text may only show it smaller.
            let shown = width.unwrap_or(w).min(w).max(1);
            let scaled = (u64::from(h) * u64::from(shown) + u64::from(w) / 2) / u64::from(w.max(1));
            width = Some(shown);
            height = Some(u32::try_from(scaled.max(1)).unwrap_or(h));
        }
        let share: u8 = match size {
            "small" => 50,
            "medium" => 75,
            _ => 100,
        };
        let room = self.room.map(|room| match share {
            _ if self.columns > 0 => room.part_of_gallery(self.columns),
            100 => room,
            share => room.part_of_text(f32::from(share) / 100.0),
        });
        let sizes = match width {
            _ if room.is_some() => room.map(|room| room.sizes(width)).unwrap_or_default(),
            None => "100vw".to_owned(),
            Some(w) if self.columns > 0 => {
                format!("(max-width:600px) 50vw,min({}vw,{w}px)", 100 / self.columns)
            }
            Some(w) if share < 100 => format!("(max-width:600px) 100vw,min({share}vw,{w}px)"),
            Some(w) => format!("(max-width:{w}px) 100vw,{w}px"),
        };
        let view = crate::html::ImageView {
            class: "",
            sizes: &sizes,
            width,
            height,
            alt: el.attr("alt").unwrap_or_default(),
        };
        crate::html::write_picture(out, asset, &asset.src, &view, self.first_image);
    }
}

/// Whether nobody wrote the line that text folds out from.
fn nameless(details: &Element) -> bool {
    matches!(details.children.first(), Some(Piece::Element(line)) if line.children.iter().all(Piece::shows_nothing))
}

/// Whether a button leads to a file that was deleted.
fn gone_button(el: &Element, images: &BTreeMap<String, ImageAsset>) -> bool {
    matches!(el.children.first(), Some(Piece::Element(link)) if leads_to_gone(link, images))
}

/// Whether `el`, which is directly in a figure, is the link to a file.
fn file_link(el: &Element) -> bool {
    el.tag == "a" && matches!(el.children.as_slice(), [Piece::Text(_)])
}

fn file_of(figure: &Element) -> Option<&Element> {
    figure.children.iter().find_map(|child| match child {
        Piece::Element(el) if file_link(el) => Some(el),
        _ => None,
    })
}

/// The name of a file and what it is. A browser shows a PDF and saves the rest,
/// under that name.
fn write_file(link: &Element, out: &mut String) {
    let href = link.attr("href").unwrap_or_default();
    let kind = linked_file(href)
        .and_then(|(src, _)| src.rsplit_once('.'))
        .map_or("", |(_, ext)| ext);
    let mut attrs = link.attrs.clone();
    if kind != "pdf" {
        let mut name = String::new();
        link.children.iter().for_each(|text| name += &plain(text));
        let name = name.trim();
        let mut called = String::new();
        escape_attr_into(name, &mut called);
        if !name.to_ascii_lowercase().ends_with(&format!(".{kind}")) {
            let _ = write!(called, ".{kind}");
        }
        attrs.push(("download", called));
    }
    write_tag("a", &attrs, out);
    out.push_str("<span>");
    write_stored(&link.children, out);
    let _ = write!(out, "</span> <small>{}</small></a>", kind.to_uppercase());
}

/// Whether a figure is about a picture or a file that was deleted. Then its
/// caption is about nothing.
fn only_gone(figure: &Element, images: &BTreeMap<String, ImageAsset>) -> bool {
    let (mut gone, mut shown) = (false, figure.attr("data-embed").is_some());
    walk(&figure.children, &mut |el| {
        if el.tag == "a" {
            gone |= leads_to_gone(el, images);
            shown |= file_link(el) && !leads_to_gone(el, images);
        } else if el.tag == "img" || is_player(el.tag) {
            let src = el.attr("src").unwrap_or_default();
            match images.get(src).is_some_and(|asset| asset.src.is_empty()) {
                true => gone = true,
                false => shown = true,
            }
        }
    });
    gone && !shown
}

/// Rich text for a feed: no styles or frames, and full addresses. `url` is the
/// page it belongs to.
pub(crate) fn for_feed(
    input: &str,
    images: &BTreeMap<String, ImageAsset>,
    base: &str,
    url: &str,
) -> String {
    let mut out = String::with_capacity(input.len());
    if input.contains('<') {
        FeedText { images, base, url }.pieces(&parse(input), &mut out);
    } else {
        escape_html_into(input, &mut out, escape_text_into);
    }
    out
}

struct FeedText<'a> {
    images: &'a BTreeMap<String, ImageAsset>,
    base: &'a str,
    url: &'a str,
}

impl FeedText<'_> {
    fn pieces(&self, pieces: &[Piece], out: &mut String) {
        for piece in pieces {
            match piece {
                Piece::Text(text) => out.push_str(text),
                Piece::Element(el) => self.element(el, out),
            }
        }
    }

    /// `address` is escaped, like every attribute of an element.
    fn full(&self, address: &str) -> String {
        let site = self.base.trim_end_matches('/');
        let front = match address.as_bytes() {
            [b'/', b'/', ..] => "https:",
            [b'/', ..] => site,
            [b'#' | b'?', ..] => self.url,
            _ => return address.to_owned(),
        };
        let mut out = String::new();
        escape_attr_into(front, &mut out);
        out + address
    }

    fn element(&self, el: &Element, out: &mut String) {
        match el.tag {
            "br" | "hr" => write_tag(el.tag, &[], out),
            "img" => self.image(el, out),
            // A reader that does not play it shows the link.
            "video" | "audio" => {
                let src = self.full(el.attr("src").unwrap_or_default());
                write_tag(el.tag, &[("src", src.clone())], out);
                out.truncate(out.len() - 1);
                out.push_str(" controls>");
                write_tag("a", &[("href", src.clone())], out);
                out.push_str(&src);
                out.push_str("</a>");
                close_tag(el.tag, out);
            }
            "figure" if only_gone(el, self.images) => {}
            "p" if el.attr("data-button").is_some() && gone_button(el, self.images) => {}
            "details" if nameless(el) => {
                self.pieces(el.children.get(1..).unwrap_or_default(), out);
            }
            "a" if leads_to_gone(el, self.images) => self.pieces(&el.children, out),
            "a" => {
                let href = self.full(el.attr("href").unwrap_or_default());
                write_tag("a", &[("href", href)], out);
                self.pieces(&el.children, out);
                close_tag("a", out);
            }
            tag => {
                let mut attrs = el.attrs.clone();
                attrs.retain(|(name, _)| matches!(*name, "colspan" | "rowspan" | "start"));
                write_tag(tag, &attrs, out);
                match (el.attr("data-checked"), el.attr("data-embed")) {
                    (Some(done), _) => out.push_str(match done {
                        "true" => "\u{2611} ",
                        _ => "\u{2610} ",
                    }),
                    (_, Some(film)) => {
                        write_tag("a", &[("href", film.to_owned())], out);
                        out.push_str(film);
                        close_tag("a", out);
                    }
                    _ => {}
                }
                self.pieces(&el.children, out);
                close_tag(tag, out);
            }
        }
    }

    fn image(&self, el: &Element, out: &mut String) {
        let src = el.attr("src").unwrap_or_default();
        let asset = self.images.get(src);
        if asset.is_some_and(|asset| asset.src.is_empty()) {
            return;
        }
        let shown = asset.map_or(src, |asset| &asset.src);
        let mut attrs = vec![("src", self.full(shown))];
        attrs.push(("alt", el.attr("alt").unwrap_or_default().to_owned()));
        if let Some((w, h)) = asset.and_then(|a| a.width.zip(a.height)) {
            attrs.push(("width", w.to_string()));
            attrs.push(("height", h.to_string()));
        }
        write_tag("img", &attrs, out);
    }
}

// ---------------------------------------------------------------- asking

/// `input` with its links leading where `to` says. `None` when none changes.
#[must_use]
pub fn relink_rich_text(input: &str, to: &mut dyn FnMut(&str) -> Option<String>) -> Option<String> {
    fn go(pieces: &mut [Piece], to: &mut dyn FnMut(&str) -> Option<String>) -> bool {
        let mut hit = false;
        for piece in pieces {
            let Piece::Element(el) = piece else { continue };
            if el.tag == "a" {
                let href = el.attrs.iter_mut().find(|(name, _)| *name == "href");
                if let Some((_, href)) = href {
                    if let Some(new) = to(&decode(href)) {
                        href.clear();
                        escape_attr_into(&new, href);
                        hit = true;
                    }
                }
            }
            hit |= go(&mut el.children, to);
        }
        hit
    }
    if !input.contains("href") {
        return None;
    }
    let mut pieces = parse(input);
    go(&mut pieces, to).then(|| {
        let mut out = String::with_capacity(input.len());
        write_stored(&pieces, &mut out);
        out
    })
}

fn walk<'a>(pieces: &'a [Piece], f: &mut dyn FnMut(&'a Element)) {
    for piece in pieces {
        if let Piece::Element(el) = piece {
            f(el);
            walk(&el.children, f);
        }
    }
}

/// A file of the media library in rich text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextMedia {
    /// Its address, without what follows a `?` or `#`.
    pub src: String,
    pub id: String,
    /// Whether the text shows it. Otherwise it only links to it.
    pub shown: bool,
}

/// The library files `input` shows or links to, each once.
#[must_use]
pub fn rich_text_media(input: &str) -> Vec<TextMedia> {
    let mut out: Vec<TextMedia> = Vec::new();
    let mut add = |src: &str, id: &str, shown| match out.iter_mut().find(|m| m.src == src) {
        Some(known) => known.shown |= shown,
        None => out.push(TextMedia {
            src: src.to_owned(),
            id: id.to_owned(),
            shown,
        }),
    };
    if input.contains("/media/") {
        walk(&parse(input), &mut |el| {
            let id = if is_player(el.tag) {
                media_file_id
            } else {
                media_id
            };
            if let Some((src, id)) = el.attr("src").and_then(|src| Some((src, id(src)?))) {
                add(src, id, true);
            }
            if let Some((src, id)) = el.attr("href").and_then(linked_file) {
                add(src, id, false);
            }
        });
    }
    out
}

/// Address and id of the library file that `href` leads to, also to a place in
/// it. The address is without what follows a `?` or `#`.
#[must_use]
pub fn linked_file(href: &str) -> Option<(&str, &str)> {
    let src = href.split(['?', '#']).next()?;
    Some((src, media_file_id(src)?))
}

/// Whether a link leads to a file that was deleted.
fn leads_to_gone(link: &Element, images: &BTreeMap<String, ImageAsset>) -> bool {
    let file = link.attr("href").and_then(linked_file);
    file.is_some_and(|(src, _)| images.get(src).is_some_and(|asset| asset.src.is_empty()))
}

/// Whether an image in `input` has no words for people who do not see it.
#[must_use]
pub fn rich_text_lacks_alt(input: &str) -> bool {
    let mut lacks = false;
    if input.contains("<img") {
        walk(&parse(input), &mut |el| {
            lacks |= el.tag == "img" && el.attr("alt").is_none_or(|alt| alt.trim().is_empty());
        });
    }
    lacks
}

/// Providers `input` loads a frame from. A published site's content policy has
/// to allow them.
#[must_use]
pub fn rich_text_embeds(input: &str) -> Vec<EmbedProvider> {
    let mut out = Vec::new();
    if input.contains("data-embed") {
        walk(&parse(input), &mut |el| {
            let embed = el.attr("data-embed").and_then(|u| parse_embed(&decode(u)));
            if let Some(embed) = embed.filter(|e| !out.contains(&e.provider)) {
                out.push(embed.provider);
            }
        });
    }
    out
}

fn plain(piece: &Piece) -> String {
    match piece {
        Piece::Text(text) => decode(text),
        Piece::Element(el) if el.tag == "br" => " ".into(),
        Piece::Element(el) => {
            let mut text: String = el.children.iter().map(plain).collect();
            if !is_format(el.tag) {
                text.push(' ');
            }
            text
        }
    }
}

/// The words of `input` without markup, for counting, summaries and search.
#[must_use]
pub fn rich_text_plain(input: &str) -> String {
    let text: String = parse(input).iter().map(plain).collect();
    let words: Vec<&str> = text.split_whitespace().collect();
    words.join(" ")
}

/// A first paragraph is near the start, whatever comes after it.
const FIRST: usize = 32 * 1024;

/// The words of the first paragraph that is one: not a heading, a caption, a
/// quote, a list or a line that is only a link.
#[must_use]
pub fn first_paragraph(input: &str) -> Option<String> {
    let mut end = input.len().min(FIRST);
    while !input.is_char_boundary(end) {
        end -= 1;
    }
    let all = parse(&input[..end]);
    all.iter().find_map(|piece| {
        let Piece::Element(el) = piece else {
            return None;
        };
        let text = |piece: &Piece| plain(piece).contains(char::is_alphanumeric);
        let link = |piece: &Piece| matches!(piece, Piece::Element(el) if el.tag == "a");
        let mut said = el.children.iter().filter(|piece| text(piece));
        if el.tag != "p" || said.clone().next().is_none() || said.all(link) {
            return None;
        }
        let words = plain(piece);
        Some(words.split_whitespace().collect::<Vec<_>>().join(" "))
    })
}

/// Whether `input` has a film, a recording or a file in a figure of its own.
pub(crate) fn has_files(input: &str) -> bool {
    let mut has = false;
    if input.contains("/media/") {
        walk(&parse(input), &mut |el| {
            has |= is_player(el.tag) || el.tag == "figure" && file_of(el).is_some();
        });
    }
    has
}

/// Whether `input` has a gallery, a callout, text that folds out or a button.
pub(crate) fn has_parts(input: &str) -> bool {
    let signs = ["data-gallery", "data-tone", "<details", "data-button"];
    let mut has = false;
    if signs.iter().any(|sign| input.contains(sign)) {
        walk(&parse(input), &mut |el| {
            has |= matches!(el.tag, "aside" | "details")
                || el.attr("data-gallery").is_some()
                || el.attr("data-button").is_some();
        });
    }
    has
}

/// Whether `input` holds more than one line of formatted text. Only then does
/// the published page need the rich text styles.
pub(crate) fn has_blocks(input: &str) -> bool {
    input.split('<').skip(1).any(|tag| {
        let end = tag
            .find(|c: char| !c.is_ascii_alphanumeric())
            .unwrap_or(tag.len());
        let name = tag[..end].to_ascii_lowercase();
        let list = allowlist();
        let name = list
            .rename
            .get(name.as_str())
            .copied()
            .unwrap_or(name.as_str());
        list.elements.contains_key(name) && !is_format(name) && name != "br"
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ImageVariant;
    use serde_json::Value;

    const ID: &str = "abababababababababababababababababababababababababababababababab";

    fn cases() -> Value {
        serde_json::from_str(include_str!("../tests/richtext_cases.json")).unwrap()
    }

    fn rows(cases: &Value, key: &str) -> Vec<Vec<Value>> {
        let list = cases[key].as_array().unwrap();
        list.iter()
            .map(|row| row.as_array().unwrap().clone())
            .collect()
    }

    fn str(v: &Value) -> &str {
        v.as_str().unwrap()
    }

    #[test]
    fn keeps_and_drops_what_the_shared_cases_say() {
        for row in rows(&cases(), "clean") {
            let [name, input, kept] = [0, 1, 2].map(|i| str(&row[i]));
            assert_eq!(clean(input), kept, "{name}");
            assert_eq!(clean(kept), kept, "{name}, a second time");
        }
        for html in cases()["canonical"].as_array().unwrap() {
            assert_eq!(clean(str(html)), str(html));
        }
    }

    #[test]
    fn space_between_tokens_stays_as_it_was_written() {
        let deep = "<blockquote>".repeat(70);
        let around = |inside: &str| {
            let depth = allowlist().max_depth - 1;
            let (open, close) = ("<blockquote>", "</blockquote>");
            format!("{}{inside}{}", open.repeat(depth), close.repeat(depth))
        };
        // What is not opened any more leaves its space, and a mark starts only
        // behind words.
        for (input, kept) in [
            ("<p> <p>\n<p>\t", " \n\t"),
            (" <x>\n</x> a <x> </x>\n", " \n a  \n"),
            ("&#32; <x> <!-- a --!> <!-- b --> c", "&#32;    c"),
        ] {
            assert_eq!(clean(&format!("{deep}{input}")), around(kept), "{input}");
        }
        for (input, kept) in [
            (" <x> </x> <b> <i>\n", "    \n"),
            ("a <x> </x> <b> <i>\n", "a   <b> <i>\n</i></b>"),
            ("<b>a</b> <x> <i> b", "<b>a</b>  <i> b</i>"),
            ("<figure>a</figure> <x> <b> </b> c", "a  <b> </b> c"),
        ] {
            assert_eq!(clean(input), kept, "{input}");
        }
    }

    #[test]
    fn addresses_follow_the_shared_cases() {
        let cases = cases();
        for (key, rule) in [("links", Check::Link), ("media", Check::Media)] {
            for row in rows(&cases, key) {
                let mut raw = String::new();
                escape_attr_into(str(&row[0]), &mut raw);
                assert_eq!(
                    check(rule, &raw).is_some(),
                    row[1].as_bool().unwrap(),
                    "{key}: {raw}"
                );
            }
        }
        for row in rows(&cases, "embeds") {
            let got = parse_embed(str(&row[0])).map(|e| e.provider.as_str());
            assert_eq!(got, row[1].as_str(), "{:?}", row[0]);
        }
    }

    /// Reads back what `clean` wrote with rules much stricter than HTML and
    /// returns how deep it nests. Panics on anything the allowlist, or the
    /// nesting rules a browser applies, would not take.
    fn inspect(html: &str) -> usize {
        let list = allowlist();
        let mut open: Vec<&str> = Vec::new();
        let mut deepest = 0;
        let mut rest = html;
        while let Some(at) = rest.find(['<', '>']) {
            assert!(rest[at..].starts_with('<'), "bare > in {html}");
            let (text, tail) = rest.split_at(at);
            if !is_blank(text) {
                let holder = open.last().copied().unwrap_or("");
                assert!(
                    !matches!(
                        holder,
                        "ul" | "ol" | "table" | "thead" | "tbody" | "tr" | "figure"
                    ),
                    "text in {holder}: {html}"
                );
            }
            let end = tail.find('>').expect("tag ends");
            let tag = &tail[1..end];
            rest = &tail[end + 1..];
            if let Some(name) = tag.strip_prefix('/') {
                assert_eq!(open.pop(), Some(name), "{html}");
                continue;
            }
            let (name, mut attrs) = tag.split_once(' ').unwrap_or((tag, ""));
            let allowed = &list.elements[name];
            let mut last = 0;
            while !attrs.is_empty() {
                let (key, tail) = attrs.split_once("=\"").unwrap();
                let (value, tail) = tail.split_once('"').unwrap();
                let at = allowed.iter().position(|(n, _)| *n == key).unwrap();
                assert!(at >= last, "attribute order in {html}");
                last = at;
                assert_eq!(
                    check(allowed[at].1, value).as_deref(),
                    Some(value),
                    "{html}"
                );
                attrs = tail.trim_start();
            }
            let parent = open.last().copied().unwrap_or("");
            let inside = |tag: &str| open.contains(&tag);
            let fits = match name {
                "li" => matches!(parent, "ul" | "ol"),
                "thead" | "tbody" => parent == "table",
                "tr" => matches!(parent, "thead" | "tbody"),
                "td" | "th" => parent == "tr",
                "figcaption" | "video" | "audio" => parent == "figure",
                "summary" => parent == "details",
                "table" => !inside("table") && !open.iter().any(|t| is_text_block(t)),
                "a" => !inside("a"),
                _ if is_format(name) || matches!(name, "br" | "img") => {
                    !matches!(parent, "ul" | "ol" | "table" | "thead" | "tbody" | "tr")
                }
                _ => !open.iter().any(|t| is_text_block(t) || is_format(t)),
            };
            assert!(fits, "{name} in {parent}: {html}");
            if !matches!(name, "br" | "hr" | "img") {
                open.push(name);
                deepest = deepest.max(open.len());
            }
        }
        assert!(open.is_empty(), "{open:?} left open: {html}");
        deepest
    }

    /// Library addresses with something behind or in them, in every element
    /// that takes one, with quotes and brackets plain and as references, once
    /// and twice.
    fn hostile_addresses() -> Vec<String> {
        let mut out = Vec::new();
        let plain = "\"><img src=x onerror=alert(1)>";
        let once = "&quot;&gt;&lt;img src=x onerror=alert(1)&gt;";
        let numbers = "&#34;&#x3e;&#60;img src=x onerror=alert(1)&#62;";
        let twice = once.replace('&', "&amp;");
        for bad in [
            plain,
            once,
            numbers,
            &twice,
            "&#39; onplay=x a=&#39;",
            "&NewLine;",
        ] {
            for sep in ["?", "#", "&quest;", "&#63;", ".", "-480", "/", ""] {
                for (tag, ext) in [
                    ("video", "webm"),
                    ("audio", "mp3"),
                    ("source", "mp4"),
                    ("track", "vtt"),
                    ("img", "png"),
                    ("a", "pdf"),
                ] {
                    let name = if tag == "a" { "href" } else { "src" };
                    for address in [
                        format!("/media/{ID}.{ext}{sep}{bad}.{ext}"),
                        format!("/media/{ID}{sep}{bad}.{ext}"),
                    ] {
                        out.push(format!("<{tag} {name}='{address}'>"));
                    }
                }
            }
        }
        out
    }

    /// Whatever rich text may hold has a side: it only shows words, or it shows
    /// something without them. A text with only that is not an empty one.
    #[test]
    fn what_shows_without_words_counts_as_content() {
        use gesso_core::content::{value, FieldType};
        let id = "a".repeat(64);
        let alone = [
            ("hr", "<hr>".to_owned()),
            ("img", format!("<img src=\"/media/{id}.png\" alt=\"\">")),
            ("video", format!("<video src=\"/media/{id}.mp4\"></video>")),
            ("audio", format!("<audio src=\"/media/{id}.mp3\"></audio>")),
            (
                "figure",
                "<figure data-embed=\"https://vimeo.com/76979871\"></figure>".to_owned(),
            ),
        ];
        let words = [
            "a",
            "aside",
            "b",
            "blockquote",
            "br",
            "code",
            "details",
            "em",
            "figcaption",
            "h2",
            "h3",
            "h4",
            "h5",
            "h6",
            "i",
            "li",
            "mark",
            "ol",
            "p",
            "pre",
            "s",
            "strong",
            "sub",
            "summary",
            "sup",
            "table",
            "tbody",
            "td",
            "th",
            "thead",
            "tr",
            "u",
            "ul",
        ];
        for tag in allowlist().elements.keys() {
            let shown = alone.iter().find(|(name, _)| name == tag);
            assert!(
                shown.is_some() || words.contains(tag),
                "say whether <{tag}> shows something without words"
            );
        }
        for (tag, html) in alone {
            let kept = clean(&html);
            assert!(kept.contains(tag), "{kept}");
            assert!(
                !value::is_empty(FieldType::RichText, &kept.clone().into()),
                "{kept}"
            );
        }
        assert!(value::is_empty(FieldType::RichText, &"<p><br></p>".into()));
    }

    #[test]
    fn only_the_exact_address_of_a_library_file_is_one() {
        for ext in ["mp4", "mp3", "pdf", "png"] {
            let src = format!("/media/{ID}.{ext}");
            assert_eq!(media_file_id(&src), Some(ID));
            for more in [
                "?", "#", "?a=1", "#t=10", "?.webm", ".webm", " ", "\n", "/", "\"",
            ] {
                let other = format!("{src}{more}");
                assert_eq!(media_file_id(&other), None, "{other}");
                assert_eq!(player_of(&other), None, "{other}");
            }
            assert_eq!(linked_file(&format!("{src}?a#b")), Some((&*src, ID)));
        }
        assert_eq!(player_of(&format!("/media/{ID}.mp4")), Some("video"));
        assert_eq!(player_of(&format!("/media/{ID}.mp3")), Some("audio"));
        for tag in hostile_addresses() {
            for html in [
                tag.clone(),
                format!("<figure>{tag}x"),
                format!("<video>{tag}x"),
            ] {
                let out = clean(&html);
                inspect(&out);
                assert_eq!(clean(&out), out, "{html}");
                let live = publish(&html, &BTreeMap::new());
                let feed = for_feed(
                    &html,
                    &BTreeMap::new(),
                    "https://a.test",
                    "https://a.test/b/",
                );
                for out in [&out, &live, &feed] {
                    assert!(
                        !out.contains("src=x") && !out.contains(" on"),
                        "{html}: {out}"
                    );
                }
            }
        }
    }

    /// Whatever a rule may accept one day, its value stays inside the quotes.
    #[test]
    fn every_kept_value_is_escaped() {
        for rule in [
            Check::Audio,
            Check::Blank,
            Check::Bool,
            Check::Embed,
            Check::Language,
            Check::Link,
            Check::Media,
            Check::Number,
            Check::Pixels,
            Check::Rel,
            Check::Size,
            Check::Span,
            Check::Text,
            Check::Video,
        ] {
            for tag in hostile_addresses() {
                let raw = tag.split_once('\'').unwrap().1.trim_end_matches("'>");
                let kept = check(rule, raw).unwrap_or_default();
                assert!(!kept.contains(['"', '\'', '<', '>']), "{rule:?}: {kept}");
            }
        }
    }

    /// Small repeatable generator, so a failure can be run again.
    struct Dice(u64);

    impl Dice {
        fn roll(&mut self, sides: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % sides as u64) as usize
        }
    }

    #[test]
    fn hostile_markup_always_comes_out_safe_and_stable() {
        let mut parts: Vec<String> = [
            "<",
            ">",
            "\"",
            "'",
            "=",
            "/",
            "&",
            ";",
            "<!--",
            "-->",
            "--!>",
            "<!",
            "<?",
            "]]>",
            "\0",
            "\n",
            " ",
            "a",
            "\u{a0}",
            "é",
            "&lt;",
            "&#60;",
            "&#x3c;script&#62;",
            "&amp;lt;",
            "<script>",
            "</script>",
            "<style>",
            "</style>",
            "<svg>",
            "</svg>",
            "<svg/>",
            "<math>",
            "<mtext>",
            "<mglyph>",
            "<textarea>",
            "</textarea>",
            "<title>",
            "</title>",
            "<noscript>",
            "</noscript>",
            "<template>",
            "</template>",
            "<select>",
            "</select>",
            "<plaintext>",
            "<iframe src=//x>",
            "</iframe>",
            "<form action=x>",
            "<input autofocus onfocus=x>",
            "<img src=x onerror=alert(1)>",
            "<img src=`x`onerror=x>",
            "<a href=javascript:x>",
            "<a href=\"java\nscript:x\">",
            "<a href=\"&#106;avascript:x\">",
            "<a href=/x>",
            "<a href='/x' target=_blank rel=opener>",
            "<p title=\"<img src=x onerror=x>\">",
            "<p title='-->'>",
            "<li data-checked=true>",
            "<ol start=2>",
            "<td colspan=2>",
            "<td colspan=999 rowspan=-1>",
            "<figure data-embed=\"https://youtu.be/dQw4w9WgXcQ\">",
            "<figure data-embed='https://youtu.be/x\"><script>'>",
            "<figure data-size=small>",
            "<pre class=language-js>",
            "<ul data-gallery=9>",
            "<aside data-tone=tip>",
            "<aside data-tone=\"tip' onclick=x>\">",
            "<p data-button=filled>",
            "<p data-button=outline>",
            "<code class='x language-c++'>",
            "<div>",
            "</div>",
        ]
        .map(String::from)
        .to_vec();
        parts.extend([
            format!("<video src=/media/{ID}.mp4 poster=x>"),
            format!("<audio src=/media/{ID}.mp3 aria-label='\"<b>'>"),
            format!("<source src=/media/{ID}.webm>"),
            format!("<a href=/media/{ID}.pdf>"),
            format!("<a href=/media/{ID}.csv>"),
        ]);
        parts.extend(hostile_addresses());
        parts.push(format!("<img src=/media/{ID}.png alt='\"&gt;<b>' width=9>"));
        for tag in allowlist().elements.keys().chain(allowlist().rename.keys()) {
            // Twice as often as the rest: nesting is where parsers disagree.
            for _ in 0..2 {
                parts.push(format!("<{tag}>"));
                parts.push(format!("</{tag}>"));
            }
        }
        parts.sort();
        let mut known = vec![
            "allow",
            "allowfullscreen",
            "checked",
            "class",
            "note",
            "role",
            "decoding",
            "disabled",
            "div",
            "iframe",
            "input",
            "label",
            "loading",
            "referrerpolicy",
            "scope",
            "src",
            "title",
            "type",
            "data-provider",
            "colspan",
            "rowspan",
            "sizes",
            "controls",
            "download",
            "playsinline",
            "preload",
            "small",
            "span",
        ];
        for (tag, attrs) in &allowlist().elements {
            known.push(tag);
            known.extend(attrs.iter().map(|(name, _)| name));
        }
        let mut dice = Dice(0x9e37_79b9_7f4a_7c15);
        for round in 0..30_000 {
            let n = 1 + dice.roll(if round % 50 == 0 { 400 } else { 24 });
            let input: String = (0..n)
                .map(|_| parts[dice.roll(parts.len())].as_str())
                .collect();
            let out = clean(&input);
            // Every list, table or cell that is opened may need two more.
            assert!(inspect(&out) <= allowlist().max_depth + 3, "{input}");
            assert_eq!(clean(&out), out, "{input:?}");
            let mut first = false;
            let mut published = String::new();
            Publisher {
                images: &BTreeMap::new(),
                first_image: &mut first,
                ids: &mut std::iter::empty(),
                room: None,
                columns: 0,
            }
            .write(&input, &mut published);
            // With the text and the values gone, only our own words are left.
            for tag in published.split('<').skip(1) {
                let tag = tag.split_once('>').expect("tag ends").0;
                let bare: String = tag.split('"').step_by(2).collect();
                for word in bare.split([' ', '=', '/']).filter(|w| !w.is_empty()) {
                    assert!(known.contains(&word), "{word}: {published}");
                }
            }
        }
    }

    #[test]
    fn long_hostile_input_stays_cheap() {
        let link = format!("<a href=\"/{}\">", "x".repeat(100_000));
        let many: String = (0..60_000).map(|i| format!(" a{i}")).collect();
        for input in [
            link + &"<p>x".repeat(50_000),
            "&".repeat(500_000),
            "<b>".repeat(30) + &"<p>x".repeat(100_000),
            format!("<p{many}>x</p>"),
            "<!".repeat(200_000),
            "<a ".repeat(200_000),
            "</".repeat(200_000),
        ] {
            let started = std::time::Instant::now();
            let out = clean(&input);
            assert!(out.len() <= input.len() * 6 + 8192, "{}", out.len());
            assert!(started.elapsed().as_secs() < 5);
        }
    }

    #[test]
    fn deep_nesting_ends() {
        for tag in [
            "ul",
            "li",
            "blockquote",
            "table",
            "td",
            "b",
            "figure",
            "details",
            "aside data-tone=tip",
            "ul data-gallery=3",
            "svg",
        ] {
            let html = format!("<{tag}>x").repeat(5_000)
                + &format!("</{}>", tag.split(' ').next().unwrap()).repeat(5_000);
            let out = clean(&html);
            assert!(inspect(&out) <= allowlist().max_depth + 3, "{tag}");
            assert_eq!(clean(&out), out, "{tag}");
        }
    }

    fn publish(html: &str, images: &BTreeMap<String, ImageAsset>) -> String {
        let mut out = String::new();
        let mut first = true;
        Publisher {
            images,
            first_image: &mut first,
            ids: &mut std::iter::empty(),
            room: None,
            columns: 0,
        }
        .write(html, &mut out);
        out
    }

    #[test]
    fn a_deleted_image_leaves_nothing_behind() {
        let src = format!("/media/{}.png", "d".repeat(64));
        let kept = format!("/media/{}.png", "e".repeat(64));
        let images = BTreeMap::from([(src.clone(), ImageAsset::new("", ""))]);
        let text = format!(
            "<p>One <img src=\"{src}\"> two</p><figure><img src=\"{src}\">\
             <figcaption>Gone</figcaption></figure><figure><img src=\"{kept}\"></figure>"
        );
        let html = publish(&text, &images);
        assert!(!html.contains(&src) && !html.contains("Gone"), "{html}");
        assert!(html.contains("One  two") && html.contains(&kept), "{html}");
        let feed = for_feed(&text, &images, "https://a.test", "https://a.test/b/");
        assert!(!feed.contains(&src) && !feed.contains("Gone"), "{feed}");
    }

    #[test]
    fn galleries_callouts_folds_and_buttons_are_published_without_a_script() {
        let kept = format!("/media/{}.png", "e".repeat(64));
        let gone = format!("/media/{}.png", "d".repeat(64));
        let list = format!("/media/{}.pdf", "d".repeat(64));
        let images = BTreeMap::from([
            (
                kept.clone(),
                ImageAsset::new(kept.clone(), "").with_size(800, 600),
            ),
            (gone.clone(), ImageAsset::new("", "")),
            (list.clone(), ImageAsset::new("", "")),
        ]);
        let shown = |src: &str| {
            format!("<li><figure><img src=\"{src}\" alt=\"\"><figcaption>{src}</figcaption></figure></li>")
        };
        let gallery = format!(
            "<ul data-gallery=\"4\">{}{}</ul>",
            shown(&kept),
            shown(&gone)
        );
        let html = publish(&gallery, &images);
        assert!(!html.contains(&gone), "{html}");
        assert_eq!(html.matches("<li>").count(), 1, "{html}");
        let feed = for_feed(&gallery, &images, "https://a.test", "https://a.test/b/");
        assert!(
            feed.contains(&format!("https://a.test{kept}")) && !feed.contains("data-"),
            "{feed}"
        );
        let nothing = format!("<ul data-gallery=\"4\">{}</ul>", shown(&gone));
        assert_eq!(publish(&nothing, &images), "");

        let fold = "<details><summary>How?</summary><p>So</p></details>";
        assert_eq!(publish(fold, &images), fold);
        let unnamed = "<details><summary> </summary><p>So</p></details>";
        assert_eq!(publish(unnamed, &images), "<p>So</p>");
        assert_eq!(
            publish("<aside data-tone=\"tip\"><p>So</p></aside>", &images),
            "<aside data-tone=\"tip\" role=\"note\"><p>So</p></aside>"
        );
        let button =
            |href: &str| format!("<p data-button=\"filled\"><a href=\"{href}\">Go</a></p>");
        assert_eq!(publish(&button("/x"), &images), button("/x"));
        assert_eq!(publish(&button(&list), &images), "");
        assert_eq!(for_feed(&button(&list), &images, "", ""), "");
        // The words of all of them are found, counted and summed up.
        assert_eq!(
            rich_text_plain(&(fold.to_owned() + &button("/x"))),
            "How? So Go"
        );
    }

    #[test]
    fn films_bring_their_captions_and_files_their_name() {
        let film = format!("/media/{ID}.mp4");
        let mut asset = ImageAsset::new(film.clone(), "").with_size(1920, 1080);
        asset.captions = vec![crate::CaptionAsset {
            src: format!("/media/{}.vtt", "c".repeat(64)),
            language: "pt-BR".into(),
            label: "Português \"BR\"".into(),
            default: true,
        }];
        let gone = format!("/media/{}.pdf", "d".repeat(64));
        let images = BTreeMap::from([
            (film.clone(), asset),
            (gone.clone(), ImageAsset::new("", "")),
        ]);
        let text = format!(
            "<figure><video src=\"{film}\" width=\"9\" height=\"9\"></video></figure>\
             <figure><a href=\"{gone}\">Old list</a><figcaption>Prices</figcaption></figure>"
        );
        assert_eq!(
            publish(&text, &images),
            format!(
                "<figure><video src=\"{film}\" width=\"1920\" height=\"1080\" preload=\"metadata\" controls playsinline>\
                 <track kind=\"captions\" src=\"/media/{}.vtt\" srclang=\"pt-BR\" label=\"Português &quot;BR&quot;\" default></video></figure>",
                "c".repeat(64)
            )
        );
        let feed = for_feed(&text, &images, "https://a.test", "https://a.test/b/");
        let full = format!("https://a.test{film}");
        assert_eq!(
            feed,
            format!("<figure><video src=\"{full}\" controls><a href=\"{full}\">{full}</a></video></figure>")
        );
        let used: Vec<_> = rich_text_media(&text)
            .into_iter()
            .map(|m| (m.src, m.shown))
            .collect();
        assert_eq!(used, [(film.clone(), true), (gone, false)]);
        let deleted = BTreeMap::from([(film, ImageAsset::new("", ""))]);
        assert_eq!(
            publish(&text[..text.find("<figure><a").unwrap()], &deleted),
            ""
        );
        assert!(
            has_files(&text) && !has_files(&format!("<p><a href=\"/media/{ID}.pdf\">x</a></p>"))
        );
    }

    #[test]
    fn library_images_are_published_in_every_size() {
        let src = format!("/media/{ID}.jpg");
        let mut asset = ImageAsset::new(src.clone(), "From the library")
            .with_size(1600, 900)
            .with_variant(format!("/media/{ID}-480.jpg"), 480);
        asset
            .variants
            .push(ImageVariant::webp(format!("/media/{ID}-480.webp"), 480));
        let images = BTreeMap::from([(src.clone(), asset)]);
        let html = publish(
            &format!(
                "<figure data-size=\"small\"><img src=\"{src}\" alt=\"Caf&eacute; &amp; &quot;tea&quot;\" width=\"800\"></figure><p><img src=\"{src}\"></p>"
            ),
            &images,
        );
        let small = "sizes=\"(max-width:600px) 100vw,min(50vw,800px)\"";
        assert_eq!(
            html,
            format!(
                "<figure data-size=\"small\"><picture><source type=\"image/webp\" srcset=\"/media/{ID}-480.webp 480w\" {small}><img src=\"{src}\" srcset=\"/media/{ID}-480.jpg 480w,{src} 1600w\" {small} width=\"800\" height=\"450\" alt=\"Caf&eacute; &amp; &quot;tea&quot;\" loading=\"eager\" fetchpriority=\"high\" decoding=\"async\"></picture></figure>\
                 <p><picture><source type=\"image/webp\" srcset=\"/media/{ID}-480.webp 480w\" sizes=\"(max-width:1600px) 100vw,1600px\"><img src=\"{src}\" srcset=\"/media/{ID}-480.jpg 480w,{src} 1600w\" sizes=\"(max-width:1600px) 100vw,1600px\" width=\"1600\" height=\"900\" alt=\"\" loading=\"lazy\" decoding=\"async\"></picture></p>"
            )
        );
        let media = |src: &str, shown| TextMedia {
            src: src.to_owned(),
            id: ID.to_owned(),
            shown,
        };
        assert_eq!(
            rich_text_media(&format!(
                "<p><a href=\"{src}\">a</a><img src=\"{src}\"><img src=\"{src}\"></p>"
            )),
            [media(&src, true)]
        );
        let pdf = format!("/media/{ID}.pdf");
        assert_eq!(
            rich_text_media(&format!(
                "<p><a href=\"{pdf}\">A</a> <a href=\"{pdf}#page=2\">B</a> <a href=\"/media/{ID}.pdf.exe\">C</a>\
                 <a href=\"/media/x.pdf\">D</a> <a href=\"https://a.test{pdf}\">E</a></p>"
            )),
            [media(&pdf, false)]
        );
    }

    #[test]
    fn a_link_to_a_deleted_file_is_text() {
        let pdf = format!("/media/{ID}.pdf");
        let jpg = format!("/media/{ID}.jpg");
        let gone = BTreeMap::from([(pdf.clone(), ImageAsset::new("", ""))]);
        let text = format!(
            "<p>The <a href=\"{pdf}#page=2\"><strong>menu</strong></a> and <a href=\"/a/\">more</a>.</p>\
             <figure><a href=\"{pdf}\"><img src=\"{jpg}\" alt=\"Soup\"></a></figure>"
        );
        let html = publish(&text, &gone);
        assert!(html.starts_with(
            "<p>The <strong>menu</strong> and <a href=\"/a/\">more</a>.</p><figure><img src="
        ));
        assert!(!html.contains(".pdf"), "{html}");
        let feed = for_feed(&text, &gone, "https://a.test", "https://a.test/b/");
        assert!(feed.contains("The <strong>menu</strong> and") && !feed.contains(".pdf"));
        // One that is there, or that nobody knows about, stays a link.
        assert_eq!(publish(&text, &BTreeMap::new()).matches(&pdf).count(), 2);
    }

    #[test]
    fn embeds_tasks_and_tables_get_their_published_form() {
        let none = BTreeMap::new();
        let embed = "<figure data-embed=\"https://youtu.be/dQw4w9WgXcQ\"><figcaption>Our &amp; <em>film</em></figcaption></figure>";
        let html = publish(embed, &none);
        assert!(html.starts_with("<figure><div class=\"gesso-embed\" data-provider=\"youtube\"><iframe src=\"https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ\" title=\"Our &amp; film\""), "{html}");
        assert!(html.ends_with("<figcaption>Our &amp; <em>film</em></figcaption></figure>"));
        assert_eq!(rich_text_embeds(embed), [EmbedProvider::YouTube]);

        assert_eq!(
            publish(
                "<ul><li data-checked=\"true\">a <b>b</b><ul><li>c</li></ul></li><li data-checked=\"false\"><p>d</p><p>e</p></li></ul>",
                &none
            ),
            "<ul><li data-checked=\"true\"><label><input type=\"checkbox\" disabled checked>a <b>b</b></label><ul><li>c</li></ul></li><li data-checked=\"false\"><p><label><input type=\"checkbox\" disabled>d</label></p><p>e</p></li></ul>"
        );
        assert_eq!(
            publish("<table><thead><tr><th>a</th></tr></thead><tbody><tr><th colspan=\"2\">b</th><td>c</td></tr></tbody></table>", &none),
            "<div class=\"gesso-table\"><table><thead><tr><th scope=\"col\">a</th></tr></thead><tbody><tr><th scope=\"row\" colspan=\"2\">b</th><td>c</td></tr></tbody></table></div>"
        );
    }

    #[test]
    fn plain_text_keeps_words_apart() {
        assert_eq!(
            rich_text_plain("<h2>One</h2><p>two<br>three &amp; <b>fo</b>ur</p><ul><li>five</li><li>six</li></ul>"),
            "One two three & four five six"
        );
        // Search and other programs read what these hold too.
        assert_eq!(
            rich_text_plain("<ul data-gallery=\"2\"><li><figure><img src=\"/a.jpg\" alt=\"\"><figcaption>cat</figcaption></figure></li><li><figure><img src=\"/b.jpg\" alt=\"\"><figcaption>dog</figcaption></figure></li></ul><aside data-tone=\"tip\"><p>tip</p></aside><details><summary>more</summary><p>inside</p></details><p data-button=\"fill\"><a href=\"/x\">go</a></p>"),
            "cat dog tip more inside go"
        );
    }

    #[test]
    fn only_blocks_need_the_stylesheet() {
        for html in [
            "a",
            "<b>a</b>",
            "a<br>b",
            "<a href=\"/p>\">x</a>",
            "1 < p",
            "<div>a</div>",
        ] {
            assert!(!has_blocks(html), "{html}");
        }
        for html in [
            "<p>a",
            "x<UL>",
            "<h1 class=x>",
            "<img src=x>",
            "<pre>a</pre>",
        ] {
            assert!(has_blocks(html), "{html}");
        }
        assert!(!stylesheet().contains(['\n', '<']) && !stylesheet().contains("/*"));
    }
}
