//! Rich text as Markdown, and Markdown as rich text.
//!
//! Apps and models read and write Markdown; pages hold the HTML of
//! `richtext.json`. What Markdown has no form for stands in the text as
//! `{{keep k3f9: table 3x4}}`, and comes back as it was.
//!
//! Each block that is written is read again right away. When something about it
//! would be lost, it is written with tags instead, and else as a `keep`. So a
//! text that goes out and comes back unchanged is the same text, and a block
//! that nobody touched keeps its HTML to the letter.

use crate::richtext::{
    decode, is_format, is_heading, parse, picture, reference_len, write_stored, Attrs, Element,
    Piece,
};
use crate::sanitize::{sanitize_url, UrlKind};
use pulldown_cmark::{html, BlockQuoteKind, Event, Options, Parser, Tag, TagEnd};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::fmt::Write as _;

/// What a block may hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    /// Paragraphs, lists, pictures and so on.
    Text,
    /// One line, such as a heading.
    Line,
}

/// A file of the library that a text shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    /// Its address on the site.
    pub src: String,
    pub size: Option<(u32, u32)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MarkdownError {
    /// These stood in the text, and are not in the new one.
    Lost(Vec<String>),
    /// No such `keep` was in the text, or it is there twice.
    UnknownKeep(String),
    /// A `keep` with something else on its line.
    KeepInLine(String),
    /// A picture from somewhere else, or no file of the library.
    Picture(String),
    /// A link that would lead nowhere on the site.
    Link(String),
    /// HTML that rich text does not hold. Leaving it out without a word would
    /// lose what somebody wrote.
    Html(String),
    /// More than one line where only one fits.
    Lines,
}

/// Around the id of a `keep`, and before the state of a task. Neither can be
/// typed: they are taken out of every text first.
const KEEP: char = '\u{e000}';
const KEPT: char = '\u{e001}';
const TASK: char = '\u{e002}';

const OPTIONS: Options = Options::ENABLE_TABLES
    .union(Options::ENABLE_TASKLISTS)
    .union(Options::ENABLE_STRIKETHROUGH)
    .union(Options::ENABLE_GFM);

/// `html` as Markdown. `name` says how a file of the library is called.
#[must_use]
pub fn to_markdown(html: &str, form: Form, name: &dyn Fn(&str) -> Option<String>) -> String {
    Writer::new(name).text(html, form).join("\n\n")
}

/// `html` as Markdown for other programs: what Markdown has no form for is
/// written as HTML, and no block is left out. `name` says where a file of the
/// library is found.
#[must_use]
pub fn to_open_markdown(html: &str, form: Form, name: &dyn Fn(&str) -> Option<String>) -> String {
    let mut writer = Writer::new(name);
    writer.open = true;
    writer.text(html, form).join("\n\n")
}

/// `text` as rich text that may be stored, in the place of `old`. `find` knows
/// the files of the library by what [`to_markdown`] called them.
pub fn from_markdown(
    text: &str,
    old: &str,
    form: Form,
    find: &dyn Fn(&str) -> Option<Picture>,
) -> Result<String, MarkdownError> {
    let old = Old::read(old, form);
    let mut read = Reader {
        find,
        known: &old.files,
        kept: &old.kept,
        used: HashSet::new(),
        shown: RefCell::default(),
    };
    let mut pieces = read.pieces(text)?;
    let lost: Vec<String> = old
        .order
        .iter()
        .filter(|id| !read.used.contains(*id))
        .map(|id| format!("{{{{keep {id}: {}}}}}", old.kept[id].1))
        .collect();
    if !lost.is_empty() {
        return Err(MarkdownError::Lost(lost));
    }
    if form == Form::Line {
        pieces = one_line(pieces)?;
        if shape(&pieces, true) == old.line {
            return Ok(old.html);
        }
    }
    old.restore(&mut pieces);
    let mut out = String::new();
    write_stored(&pieces, &mut out);
    Ok(crate::sanitize_rich_text(&out))
}

/// `html` without the block that [`to_markdown`] writes as `{{keep id: …}}`, and
/// that line. `None` when it has no such block.
#[must_use]
pub fn without_kept(html: &str, id: &str) -> Option<(String, String)> {
    let none = |_: &str| None;
    let mut writer = Writer::new(&none);
    let sign = format!("{{{{keep {id}: ");
    let pieces = parse(html);
    let (mut out, mut gone) = (String::new(), None);
    for part in parts(&pieces) {
        let line = writer.part(&part);
        if gone.is_none() {
            if let Some(line) = line.filter(|line| line.starts_with(&sign)) {
                gone = Some(line);
                continue;
            }
        }
        match part {
            Part::Words(words) => write_stored(words, &mut out),
            Part::Block(el) => write_stored(&[Piece::Element(el.clone())], &mut out),
        }
    }
    gone.map(|gone| (out, gone))
}

fn one_line(pieces: Vec<Piece>) -> Result<Vec<Piece>, MarkdownError> {
    let mut blocks = pieces.into_iter().filter(|piece| !piece.is_blank());
    let Some(first) = blocks.next() else {
        return Ok(Vec::new());
    };
    let rest: Vec<Piece> = blocks.collect();
    match first {
        Piece::Element(el) if rest.is_empty() && (el.tag == "p" || is_heading(el.tag)) => {
            Ok(el.children)
        }
        first if first.is_inline() && rest.iter().all(Piece::is_inline) => {
            Ok(std::iter::once(first).chain(rest).collect())
        }
        _ => Err(MarkdownError::Lines),
    }
}

// ------------------------------------------------------------------ blocks

/// A block, or words that stand between blocks without one of their own.
enum Part<'a> {
    Words(&'a [Piece]),
    Block(&'a Element),
}

fn parts(pieces: &[Piece]) -> Vec<Part<'_>> {
    let mut out = Vec::new();
    let mut from = 0;
    for (at, piece) in pieces.iter().enumerate() {
        if let Piece::Element(el) = piece {
            if !piece.is_inline() {
                if from < at {
                    out.push(Part::Words(&pieces[from..at]));
                }
                out.push(Part::Block(el));
                from = at + 1;
            }
        }
    }
    if from < pieces.len() {
        out.push(Part::Words(&pieces[from..]));
    }
    out.retain(|part| match part {
        Part::Words(words) => !words.iter().all(Piece::is_blank),
        Part::Block(_) => true,
    });
    out
}

/// The picture a block is, whatever is around it.
fn lone_picture(pieces: &[Piece]) -> Option<Element> {
    let mut shown = pieces.iter().filter(|piece| !piece.is_blank());
    match (shown.next(), shown.next()) {
        (Some(only), None) => picture(only),
        _ => None,
    }
}

fn caption_of(figure: &Element) -> Option<&Element> {
    figure.children.iter().find_map(|piece| match piece {
        Piece::Element(el) if el.tag == "figcaption" => Some(el),
        _ => None,
    })
}

/// The picture of a figure, with the link around it.
fn picture_of(figure: &Element) -> Option<Element> {
    if figure.attr("data-embed").is_some() {
        return None;
    }
    figure
        .children
        .iter()
        .find(|piece| matches!(piece, Piece::Element(el) if el.tag != "figcaption"))
        .and_then(picture)
}

fn image_in(el: &Element) -> Option<&Element> {
    if el.tag == "img" {
        return Some(el);
    }
    el.children.iter().find_map(|piece| match piece {
        Piece::Element(el) => image_in(el),
        Piece::Text(_) => None,
    })
}

// ----------------------------------------------------------------- shapes

/// What a text says and how, without the choices of whoever wrote the HTML:
/// `b` or `strong`, where a mark ends around a space, a size of a picture.
fn shape(pieces: &[Piece], line: bool) -> String {
    let mut out = String::new();
    if line {
        words_shape(pieces, &mut out);
    } else {
        blocks_shape(pieces, &mut out);
    }
    out
}

fn blocks_shape(pieces: &[Piece], out: &mut String) {
    for part in parts(pieces) {
        let (tag, inside) = match &part {
            Part::Words(words) => ("p", *words),
            Part::Block(el) => (el.tag, el.children.as_slice()),
        };
        part_shape(tag, inside, &part, out);
    }
}

fn part_shape(tag: &str, inside: &[Piece], part: &Part<'_>, out: &mut String) {
    let attr = |name: &str| match part {
        Part::Block(el) => el.attr(name).unwrap_or_default(),
        Part::Words(_) => "",
    };
    match tag {
        "p" => {
            if let Some(shown) = lone_picture(inside) {
                out.push_str("<figure>");
                words_shape(&[Piece::Element(shown)], out);
                out.push_str("</figure>");
                return;
            }
            let start = out.len();
            let _ = write!(out, "<p{}>", attr("data-button"));
            let from = out.len();
            words_shape(inside, out);
            if out.len() == from {
                out.truncate(start);
            } else {
                out.push_str("</p>");
            }
        }
        "figure" => {
            let Part::Block(el) = part else { return };
            let _ = write!(out, "<figure{}>", attr("data-embed"));
            match picture_of(el) {
                Some(shown) => words_shape(&[Piece::Element(shown)], out),
                None => write_stored(
                    &el.children
                        .iter()
                        .filter(|p| !matches!(p, Piece::Element(c) if c.tag == "figcaption"))
                        .cloned()
                        .collect::<Vec<_>>(),
                    out,
                ),
            }
            if let Some(caption) = caption_of(el) {
                out.push('|');
                words_shape(&caption.children, out);
            }
            out.push_str("</figure>");
        }
        "pre" => {
            let (language, code) = code_of(inside);
            let _ = write!(
                out,
                "<pre {}>{}</pre>",
                if language.is_empty() {
                    attr("class")
                } else {
                    language
                },
                code.trim_end_matches('\n')
            );
        }
        _ if is_heading(tag) => {
            let _ = write!(out, "<{tag}>");
            words_shape(inside, out);
            let _ = write!(out, "</{tag}>");
        }
        "hr" => out.push_str("<hr>"),
        _ => {
            let _ = write!(out, "<{tag}");
            for name in [
                "start",
                "data-checked",
                "data-gallery",
                "data-tone",
                "colspan",
                "rowspan",
            ] {
                let _ = write!(out, " {}", attr(name));
            }
            out.push('>');
            blocks_shape(inside, out);
            let _ = write!(out, "</{tag}>");
        }
    }
}

/// Language and text of a code block.
fn code_of(inside: &[Piece]) -> (&str, String) {
    let mut code = String::new();
    let mut language = "";
    for piece in inside {
        match piece {
            Piece::Text(text) => code.push_str(&decode(text)),
            Piece::Element(el) => {
                language = el.attr("class").unwrap_or(language);
                for piece in &el.children {
                    if let Piece::Text(text) = piece {
                        code.push_str(&decode(text));
                    }
                }
            }
        }
    }
    (language, code)
}

#[derive(Clone, PartialEq, Default)]
struct Marks {
    bits: u16,
    href: Option<String>,
}

enum Sign {
    Char(char),
    Break,
    Image(String),
}

const MARKS: [(&str, u16); 10] = [
    ("strong", 1),
    ("b", 1),
    ("em", 2),
    ("i", 2),
    ("u", 4),
    ("s", 8),
    ("mark", 16),
    ("sub", 32),
    ("sup", 64),
    ("code", 128),
];

fn signs(pieces: &[Piece], marks: &Marks, out: &mut Vec<(Sign, Marks)>) {
    for piece in pieces {
        match piece {
            Piece::Text(text) => {
                for c in all_references(&decode(text)).chars() {
                    out.push((Sign::Char(c), marks.clone()));
                }
            }
            Piece::Element(el) if el.tag == "br" => out.push((Sign::Break, Marks::default())),
            Piece::Element(el) if el.tag == "img" => {
                let alt = all_references(&decode(el.attr("alt").unwrap_or_default()));
                let words: Vec<&str> = alt.split_whitespace().collect();
                let src = el.attr("src").unwrap_or_default();
                let shown = format!("[{src}|{}]", words.join(" "));
                out.push((Sign::Image(shown), marks.clone()));
            }
            Piece::Element(el) => {
                let mut marks = marks.clone();
                if el.tag == "a" {
                    marks.href = el.attr("href").map(decode);
                } else if let Some((_, bit)) = MARKS.iter().find(|(tag, _)| *tag == el.tag) {
                    marks.bits |= bit;
                }
                signs(&el.children, &marks, out);
            }
        }
    }
}

/// Names that [`decode`] leaves alone, read by the same table Markdown uses.
fn all_references(text: &str) -> String {
    if !text.contains('&') {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let len = reference_len(&rest[at..]);
        if len > 0 {
            let mut read = None;
            for event in Parser::new(&rest[at..at + len]) {
                if let Event::Text(text) = event {
                    read = Some(text.into_string());
                }
            }
            out.push_str(read.as_deref().unwrap_or(&rest[at..at + len]));
        } else {
            out.push('&');
        }
        rest = &rest[at + len.max(1)..];
    }
    out.push_str(rest);
    out
}

fn words_shape(pieces: &[Piece], out: &mut String) {
    let mut all = Vec::new();
    signs(pieces, &Marks::default(), &mut all);
    let is_space = |sign: &Sign| matches!(sign, Sign::Char(c) if c.is_ascii_whitespace());
    let mut line: Vec<(Sign, Marks)> = Vec::with_capacity(all.len());
    for (sign, marks) in all {
        let gap = line
            .last()
            .is_none_or(|(last, _)| is_space(last) || matches!(last, Sign::Break));
        if is_space(&sign) {
            if !gap {
                line.push((Sign::Char(' '), marks));
            }
            continue;
        }
        if matches!(sign, Sign::Break) && line.last().is_some_and(|(last, _)| is_space(last)) {
            line.pop();
        }
        line.push((sign, marks));
    }
    while line
        .last()
        .is_some_and(|(last, _)| is_space(last) || matches!(last, Sign::Break))
    {
        line.pop();
    }
    for at in 1..line.len().saturating_sub(1) {
        if is_space(&line[at].0) {
            let (before, after) = (&line[at - 1].1, &line[at + 1].1);
            let marks = Marks {
                bits: before.bits & after.bits,
                href: before
                    .href
                    .clone()
                    .filter(|href| after.href.as_ref() == Some(href)),
            };
            line[at].1 = marks;
        }
    }
    let mut now = Marks::default();
    for (sign, marks) in line {
        if marks != now {
            let _ = write!(
                out,
                "\u{1}{}:{}\u{1}",
                marks.bits,
                marks.href.as_deref().unwrap_or("-")
            );
            now = marks;
        }
        match sign {
            Sign::Char(c) => out.push(c),
            Sign::Break => out.push_str("\u{2}br"),
            Sign::Image(shown) => {
                out.push('\u{2}');
                out.push_str(&shown);
            }
        }
    }
}

// ----------------------------------------------------------------- writing

#[derive(Clone, Copy, PartialEq, Eq)]
enum Style {
    Marks,
    /// Tags for bold and so on, and a backslash before every sign.
    Tags,
}

struct Writer<'a> {
    name: &'a dyn Fn(&str) -> Option<String>,
    /// The files that were named, for reading a block again.
    named: RefCell<HashMap<String, Picture>>,
    kept: BTreeMap<String, (String, String)>,
    order: Vec<String>,
    /// The id that the last block with this HTML got.
    last: HashMap<String, String>,
    /// Write HTML where a `keep` would stand.
    open: bool,
}

/// Something in a block that Markdown has no form for.
struct NoForm;

type Written = Result<String, NoForm>;

impl<'a> Writer<'a> {
    fn new(name: &'a dyn Fn(&str) -> Option<String>) -> Self {
        Self {
            name,
            named: RefCell::default(),
            kept: BTreeMap::new(),
            order: Vec::new(),
            last: HashMap::new(),
            open: false,
        }
    }

    fn text(&mut self, html: &str, form: Form) -> Vec<String> {
        let pieces = parse(html);
        if form == Form::Line {
            let line = pieces.iter().all(Piece::is_inline);
            let words = if line { pieces } else { flat(pieces) };
            let want = shape(&words, true);
            for style in [Style::Marks, Style::Tags] {
                if let Ok(line) = self.line(&words, style, "<br>") {
                    let read = self.again(&line).and_then(|read| one_line(read).ok());
                    if read.is_some_and(|read| shape(&read, true) == want) {
                        return vec![line];
                    }
                }
            }
            return vec![crate::rich_text_plain(html)];
        }
        let mut out: Vec<String> = Vec::new();
        let mut last = "";
        for part in parts(&pieces) {
            let tag = match &part {
                Part::Words(_) => "p",
                Part::Block(el) => el.tag,
            };
            let Some(text) = self.part(&part) else {
                continue;
            };
            // Two lists after each other would read as one.
            if matches!(tag, "ul" | "ol") && matches!(last, "ul" | "ol") {
                out.push("<!-- -->".into());
            }
            last = tag;
            out.push(text);
        }
        out
    }

    fn again(&self, text: &str) -> Option<Vec<Piece>> {
        let named = self.named.borrow();
        let mut read = Reader {
            find: &|name| named.get(name).cloned(),
            known: &HashSet::new(),
            kept: &self.kept,
            used: HashSet::new(),
            shown: RefCell::default(),
        };
        read.pieces(text).ok()
    }

    /// One block at the top, in the first form that brings all of it back.
    fn part(&mut self, part: &Part<'_>) -> Option<String> {
        let copy = match part {
            Part::Words(words) => words.to_vec(),
            Part::Block(el) => vec![Piece::Element((*el).clone())],
        };
        let want = shape(&copy, false);
        if want.is_empty() {
            return None;
        }
        for style in [Style::Marks, Style::Tags] {
            if let Ok(text) = self.block(part, style) {
                let read = self.again(&text);
                if read.is_some_and(|read| shape(&read, false) == want) {
                    return Some(text);
                }
            }
        }
        if self.open {
            return Some(self.as_html(copy));
        }
        let mut html = String::new();
        write_stored(&copy, &mut html);
        let what = what_is(part);
        let id = self.free_id(&html);
        let text = format!("{{{{keep {id}: {what}}}}}");
        self.kept.insert(id.clone(), (html, what));
        self.order.push(id);
        Some(text)
    }

    /// An id for a block that is not there yet. Each one of several blocks that
    /// are the same follows from the one before it.
    fn free_id(&mut self, html: &str) -> String {
        /// More ids in a row are never taken by chance: they go in a circle.
        const CIRCLE: usize = 32;
        let next = |id: &str| short(&format!("{id}{html}"));
        // All that lead to the last one are taken.
        let first = self
            .last
            .get(html)
            .map_or_else(|| short(html), |id| next(id));
        let mut row = std::iter::successors(Some(first.clone()), |id| Some(next(id)));
        let free = row
            .by_ref()
            .take(CIRCLE)
            .find(|id| !self.kept.contains_key(id));
        let id = free.unwrap_or_else(|| {
            let mut numbered = (0_u64..).map(|n| short(&format!("{n} {first}{html}")));
            let free = numbered.find(|id| !self.kept.contains_key(id));
            free.unwrap_or(first)
        });
        self.last.insert(html.to_owned(), id.clone());
        id
    }

    /// HTML that Markdown leaves alone: without an empty line, which would end
    /// it, and with the files where they are found.
    fn as_html(&self, mut pieces: Vec<Piece>) -> String {
        fn rename(pieces: &mut [Piece], name: &dyn Fn(&str) -> Option<String>) {
            for piece in pieces {
                let Piece::Element(el) = piece else { continue };
                for (key, value) in &mut el.attrs {
                    if matches!(*key, "src" | "href") {
                        if let Some(new) = name(&decode(value)) {
                            value.clear();
                            crate::escape::escape_attr_into(&new, value);
                        }
                    }
                }
                rename(&mut el.children, name);
            }
        }
        rename(&mut pieces, self.name);
        let mut html = String::new();
        write_stored(&pieces, &mut html);
        html.replace('\n', "&#10;")
    }

    fn blocks(&self, pieces: &[Piece], style: Style, loose: bool) -> Written {
        let mut out = String::new();
        let mut last = "";
        for part in parts(pieces) {
            let tag = match &part {
                Part::Words(_) => "p",
                Part::Block(el) => el.tag,
            };
            let text = self.block(&part, style)?;
            if !out.is_empty() {
                let lists = matches!(tag, "ul" | "ol");
                if lists && matches!(last, "ul" | "ol") {
                    out.push_str("\n\n<!-- -->\n\n");
                } else if lists && last == "p" && !loose {
                    out.push('\n');
                } else {
                    out.push_str("\n\n");
                }
            }
            last = tag;
            out.push_str(&text);
        }
        Ok(out)
    }

    fn block(&self, part: &Part<'_>, style: Style) -> Written {
        let el = match part {
            Part::Words(words) => return self.line(words, style, "\\\n"),
            Part::Block(el) => *el,
        };
        Ok(match el.tag {
            "p" if el.attr("data-button").is_some() => tagged(el),
            "p" => self.line(&el.children, style, "\\\n")?,
            "aside" => {
                let tone = el.attr("data-tone").unwrap_or_default();
                let inside = self.blocks(&el.children, style, true)?;
                let text = format!("[!{}]\n{inside}", tone.to_uppercase());
                prefixed(&text, "> ", "> ")
            }
            // Between tags on lines of their own, text is Markdown again.
            "details" => {
                let (line, rest) = el.children.split_first().ok_or(NoForm)?;
                let mut first = String::new();
                write_stored(std::slice::from_ref(line), &mut first);
                let inside = self.blocks(rest, style, true)?;
                format!("<details>{first}\n\n{inside}\n\n</details>")
            }
            "ul" if el.attr("data-gallery").is_some() => self.gallery(el, style)?,
            "blockquote" => prefixed(&self.blocks(&el.children, style, true)?, "> ", "> "),
            "pre" => {
                let (language, code) = code_of(&el.children);
                let language = language
                    .strip_prefix("language-")
                    .or_else(|| el.attr("class")?.strip_prefix("language-"))
                    .unwrap_or_default();
                let fence = "`".repeat(longest(&code, '`').max(2) + 1);
                format!(
                    "{fence}{language}\n{}\n{fence}",
                    code.trim_end_matches('\n')
                )
            }
            "hr" => "---".into(),
            "ul" | "ol" => self.list(el, style)?,
            "table" => self.table(el, style)?,
            "figure" => {
                let shown = picture_of(el).ok_or(NoForm)?;
                let caption = match caption_of(el) {
                    Some(caption) => Some(self.line(&caption.children, style, "<br>")?),
                    None => None,
                };
                self.picture(&shown, caption.as_deref())?
            }
            tag if is_heading(tag) => {
                let level = usize::from(tag.as_bytes()[1] - b'0');
                let line = self.line(&el.children, style, "<br>")?;
                format!("{} {line}", "#".repeat(level))
                    .trim_end()
                    .to_owned()
            }
            _ => return Err(NoForm),
        })
    }

    /// Its pictures, each on a line of its own.
    fn gallery(&self, el: &Element, style: Style) -> Written {
        let mut out = String::new();
        crate::richtext::write_tag(el.tag, &el.attrs, &mut out);
        for item in &el.children {
            let Piece::Element(item) = item else { continue };
            out.push_str("\n\n");
            out.push_str(&self.blocks(&item.children, style, true)?);
        }
        out.push_str("\n\n</ul>");
        Ok(out)
    }

    fn list(&self, el: &Element, style: Style) -> Written {
        let items: Vec<&Element> = el
            .children
            .iter()
            .filter_map(|piece| match piece {
                Piece::Element(item) => Some(item),
                Piece::Text(_) => None,
            })
            .collect();
        let has_paragraph = |item: &Element| matches!(parts(&item.children).first(), Some(Part::Block(el)) if el.tag == "p");
        let loose = items.iter().any(|item| has_paragraph(item));
        let mut number: u32 = match el.attr("start") {
            Some(start) => start.parse().map_err(|_| NoForm)?,
            None => 1,
        };
        let mut out = String::new();
        for item in items {
            let mark = if el.tag == "ol" {
                format!("{number}. ")
            } else {
                "- ".into()
            };
            number = number.saturating_add(1);
            let task = match item.attr("data-checked") {
                Some("true") => "[x] ",
                Some(_) => "[ ] ",
                None => "",
            };
            let inside = self.blocks(&item.children, style, loose)?;
            if !out.is_empty() {
                out.push_str(if loose { "\n\n" } else { "\n" });
            }
            let indent = " ".repeat(mark.len());
            out.push_str(prefixed(&format!("{task}{inside}"), &mark, &indent).trim_end());
        }
        Ok(out)
    }

    /// Only a table with one line of headings and one line in each cell.
    fn table(&self, el: &Element, style: Style) -> Written {
        let mut rows = Vec::new();
        for piece in &el.children {
            let Piece::Element(part) = piece else {
                continue;
            };
            for row in &part.children {
                let Piece::Element(row) = row else { continue };
                let mut cells = Vec::new();
                for cell in &row.children {
                    let Piece::Element(cell) = cell else { continue };
                    let head = cell.tag == "th";
                    if !cell.attrs.is_empty() || head != rows.is_empty() {
                        return Err(NoForm);
                    }
                    let words = match parts(&cell.children).as_slice() {
                        [] => String::new(),
                        [Part::Words(words)] => self.line(words, style, "<br>")?,
                        [Part::Block(p)] if p.tag == "p" => {
                            self.line(&p.children, style, "<br>")?
                        }
                        _ => return Err(NoForm),
                    };
                    cells.push(words.replace('|', "\\|"));
                }
                rows.push(cells);
            }
        }
        let wide = rows.first().map_or(0, Vec::len);
        if wide == 0 || rows.iter().any(|row| row.len() != wide) {
            return Err(NoForm);
        }
        let mut out = String::new();
        for (at, row) in rows.iter().enumerate() {
            if at > 0 {
                out.push('\n');
            }
            let _ = write!(out, "| {} |", row.join(" | "));
            if at == 0 {
                let _ = write!(out, "\n|{}", "---|".repeat(wide));
            }
        }
        Ok(out)
    }

    fn file(&self, src: &str) -> String {
        let name = (self.name)(src).unwrap_or_else(|| src.to_owned());
        let known = Picture {
            src: src.to_owned(),
            size: None,
        };
        self.named.borrow_mut().insert(name.clone(), known);
        name
    }

    fn picture(&self, el: &Element, caption: Option<&str>) -> Written {
        if el.tag == "a" {
            let inside = image_in(el).ok_or(NoForm)?;
            let shown = self.picture(inside, caption)?;
            return Ok(format!(
                "[{shown}]({})",
                self.address(el.attr("href").unwrap_or_default())
            ));
        }
        let alt = all_references(&decode(el.attr("alt").unwrap_or_default()));
        let alt: Vec<&str> = alt.split_whitespace().collect();
        let mut out = String::from("![");
        escape(&alt.join(" "), Style::Tags, None, &mut out);
        let src = decode(el.attr("src").ok_or(NoForm)?);
        out.push_str("](");
        out.push_str(&self.address(&src));
        if let Some(caption) = caption {
            out.push_str(" \"");
            for c in caption.chars() {
                if matches!(c, '\\' | '"' | '&') {
                    out.push('\\');
                }
                out.push(c);
            }
            out.push('"');
        }
        out.push(')');
        Ok(out)
    }

    fn address(&self, href: &str) -> String {
        let href = self.file(&decode(href));
        if href.is_empty()
            || href
                .contains(|c: char| matches!(c, '(' | ')' | '\\' | '&') || c.is_ascii_whitespace())
        {
            return format!("<{}>", href.replace('\\', "\\\\").replace('&', "\\&"));
        }
        href
    }

    fn line(&self, pieces: &[Piece], style: Style, br: &str) -> Written {
        let mut out = String::new();
        self.words(pieces, style, br, None, &mut out)?;
        let text = tidy_lines(&out, br);
        Ok(starts(&text, style))
    }

    fn words(
        &self,
        pieces: &[Piece],
        style: Style,
        br: &str,
        around: Option<&str>,
        out: &mut String,
    ) -> Result<(), NoForm> {
        for (at, piece) in pieces.iter().enumerate() {
            let el = match piece {
                Piece::Text(text) => {
                    let text = all_references(&decode(text));
                    let text = collapsed(&text);
                    escape(&text, style, out.chars().next_back(), out);
                    // Before a link it would make a picture.
                    let link =
                        matches!(pieces.get(at + 1), Some(Piece::Element(el)) if el.tag == "a");
                    if link && text.ends_with('!') && style == Style::Marks {
                        out.pop();
                        out.push_str("\\!");
                    }
                    continue;
                }
                Piece::Element(el) => el,
            };
            match el.tag {
                "br" => out.push_str(br),
                "img" => out.push_str(&self.picture(el, None)?),
                "a" => {
                    let Some(href) = el.attr("href") else {
                        self.words(&el.children, style, br, around, out)?;
                        continue;
                    };
                    let mut inside = String::new();
                    self.words(&el.children, style, br, Some("a"), &mut inside)?;
                    let (before, inside, after) = edges(&inside);
                    if !inside.is_empty() {
                        let _ = write!(out, "{before}[{inside}]({}){after}", self.address(href));
                    }
                }
                "code" if el.children.iter().all(|c| matches!(c, Piece::Text(_))) => {
                    let (_, code) = code_of(&el.children);
                    let code = collapsed(&code);
                    let ticks = "`".repeat(longest(&code, '`') + 1);
                    let pad = if code.starts_with(['`', ' ']) || code.ends_with(['`', ' ']) {
                        " "
                    } else {
                        ""
                    };
                    let _ = write!(out, "{ticks}{pad}{code}{pad}{ticks}");
                }
                tag => {
                    let plain = style == Style::Marks;
                    let lone = matches!(el.children.as_slice(), [Piece::Element(c)] if matches!(c.tag, "strong" | "b"));
                    let mark = match tag {
                        "strong" | "b" if plain => "**",
                        "em" | "i" if plain => {
                            if lone || matches!(around, Some("strong" | "b")) {
                                "_"
                            } else {
                                "*"
                            }
                        }
                        "s" if plain => "~~",
                        _ => "",
                    };
                    let mut inside = String::new();
                    self.words(&el.children, style, br, Some(tag), &mut inside)?;
                    let (before, inside, after) = edges(&inside);
                    if inside.is_empty() {
                        out.push_str(before);
                    } else if mark.is_empty() {
                        let _ = write!(out, "{before}<{tag}>{inside}</{tag}>{after}");
                    } else {
                        let _ = write!(out, "{before}{mark}{inside}{mark}{after}");
                    }
                }
            }
        }
        Ok(())
    }
}

fn tagged(el: &Element) -> String {
    let mut out = String::new();
    write_stored(&[Piece::Element(el.clone())], &mut out);
    out
}

/// Blocks where only a line belongs, as an import may have left them.
fn flat(pieces: Vec<Piece>) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::new();
    for piece in pieces {
        match piece {
            Piece::Element(el) if !(is_format(el.tag) || matches!(el.tag, "br" | "img")) => {
                if !out.is_empty() {
                    out.push(Piece::Text(" ".into()));
                }
                out.extend(flat(el.children));
            }
            piece => out.push(piece),
        }
    }
    out
}

fn collapsed(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if !c.is_ascii_whitespace() {
            out.push(c);
        } else if !out.ends_with(' ') {
            out.push(' ');
        }
    }
    out
}

fn edges(text: &str) -> (&str, &str, &str) {
    let is_space = |c: char| c == ' ';
    let inside = text.trim_matches(is_space);
    if inside.is_empty() {
        return (if text.is_empty() { "" } else { " " }, "", "");
    }
    let before = if text.starts_with(' ') { " " } else { "" };
    let after = if text.ends_with(' ') { " " } else { "" };
    (before, inside, after)
}

/// No space around a line end, and no line end at the end.
fn tidy_lines(text: &str, br: &str) -> String {
    // Not `trim`: a space that does not break is a sign like any other.
    let gap = |c: char| c.is_ascii_whitespace();
    let lines: Vec<&str> = text.split(br).map(|line| line.trim_matches(gap)).collect();
    let used = lines
        .iter()
        .rposition(|line| !line.is_empty())
        .map_or(0, |at| at + 1);
    lines[..used].join(br)
}

fn longest(text: &str, sign: char) -> usize {
    let (mut most, mut now) = (0, 0);
    for c in text.chars() {
        now = if c == sign { now + 1 } else { 0 };
        most = most.max(now);
    }
    most
}

fn prefixed(text: &str, first: &str, rest: &str) -> String {
    let mut out = String::with_capacity(text.len() + first.len());
    for (at, line) in text.split('\n').enumerate() {
        if at > 0 {
            out.push('\n');
        }
        let before = if at == 0 { first } else { rest };
        out.push_str(if line.is_empty() {
            before.trim_end()
        } else {
            before
        });
        out.push_str(line);
    }
    out
}

/// Text that reads as itself. `before` is what stands in front of it.
fn escape(text: &str, style: Style, before: Option<char>, out: &mut String) {
    let mut before = before;
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let next = chars.peek().map(|(_, c)| *c);
        let apart = |c: Option<char>| c.is_none_or(|c| c.is_ascii_whitespace());
        let inside = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
        let needs = match c {
            '`' | '[' | ']' => true,
            '\\' => next.is_none_or(|c| c.is_ascii_punctuation()),
            '*' | '~' => !(apart(before) && next.is_some_and(|c| c.is_ascii_whitespace())),
            '_' => {
                !(inside(before) && inside(next)
                    || apart(before) && next.is_some_and(|c| c.is_ascii_whitespace()))
            }
            '<' => next.is_none_or(|c| c.is_ascii_alphabetic() || matches!(c, '/' | '!' | '?')),
            '&' => next.is_none() || reference_len(&text[at..]) > 0,
            '{' => next == Some('{'),
            _ => false,
        };
        if needs || style == Style::Tags && c.is_ascii_punctuation() && !",;:'\"%".contains(c) {
            out.push('\\');
        }
        out.push(c);
        before = Some(c);
    }
}

/// Keep the start of each line from being read as a list, a heading and so on.
fn starts(text: &str, style: Style) -> String {
    if style == Style::Tags {
        return numbers(text);
    }
    let mut out = String::with_capacity(text.len());
    for (at, line) in text.split('\n').enumerate() {
        if at > 0 {
            out.push('\n');
        }
        let first = line.chars().next();
        let second = line.chars().nth(1);
        let gap = |c: Option<char>| c.is_none_or(|c| c == ' ' || c == '\\');
        let needs = match first {
            Some('#') => gap(line.trim_start_matches('#').chars().next()),
            Some('-' | '+') => gap(second) || line.starts_with("--"),
            Some('*') => gap(second),
            Some('>' | '|' | '=' | ':') => true,
            _ => false,
        };
        if needs {
            out.push('\\');
        }
        out.push_str(&numbers(line));
    }
    out
}

/// `1. ` at the start of a line begins a list.
fn numbers(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (at, line) in text.split('\n').enumerate() {
        if at > 0 {
            out.push('\n');
        }
        let digits = line.bytes().take_while(u8::is_ascii_digit).count();
        let rest = &line[digits..];
        if digits > 0 && rest.starts_with(['.', ')']) {
            let _ = write!(out, "{}\\{rest}", &line[..digits]);
        } else {
            out.push_str(line);
        }
    }
    out
}

/// What stands behind the id of a `keep`, for whoever reads it.
fn what_is(part: &Part<'_>) -> String {
    let Part::Block(el) = part else {
        return "text".into();
    };
    let what = match el.tag {
        "table" => {
            let mut rows = 0;
            let mut wide = 0;
            for piece in &el.children {
                if let Piece::Element(part) = piece {
                    for row in &part.children {
                        if let Piece::Element(row) = row {
                            rows += 1;
                            wide = wide.max(row.children.len());
                        }
                    }
                }
            }
            format!("table {rows}x{wide}")
        }
        "figure" => {
            if let Some(url) = el.attr("data-embed") {
                let url = decode(url);
                let host = url::Url::parse(&url)
                    .ok()
                    .and_then(|url| url.host_str().map(str::to_owned));
                format!("embed {}", host.unwrap_or_default())
            } else {
                let mut kind = "picture";
                for piece in &el.children {
                    if let Piece::Element(c) = piece {
                        kind = match c.tag {
                            "video" => "video",
                            "audio" => "audio",
                            "a" if image_in(c).is_none() => "file",
                            _ => continue,
                        };
                    }
                }
                let mut html = String::new();
                write_stored(&el.children, &mut html);
                format!("{kind} {}", crate::rich_text_plain(&html))
            }
        }
        "ul" if el.attr("data-gallery").is_some() => format!("gallery {}", el.children.len()),
        "ul" | "ol" => "list".into(),
        "aside" => "callout".into(),
        "details" => format!("fold-out text {}", {
            let line = el.children.first().cloned();
            let mut html = String::new();
            write_stored(line.as_slice(), &mut html);
            crate::rich_text_plain(&html)
        }),
        "blockquote" => "quote".into(),
        "pre" => "code".into(),
        _ => "text".into(),
    };
    let short: String = what
        .chars()
        .filter(|c| c.is_alphanumeric() || " .-".contains(*c))
        .take(60)
        .collect();
    short.trim().to_owned()
}

/// A short name for `text` that is the same every time.
fn short(text: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.bytes() {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash ^= hash >> 32;
    let letters = b"0123456789abcdefghjkmnpqrstvwxyz";
    (0..4)
        .map(|at| char::from(letters[(hash >> (at * 5)) as usize & 31]))
        .collect()
}

// ----------------------------------------------------------------- reading

struct Reader<'a> {
    find: &'a dyn Fn(&str) -> Option<Picture>,
    /// Addresses that were in the text before.
    known: &'a HashSet<String>,
    kept: &'a BTreeMap<String, (String, String)>,
    used: HashSet<String>,
    /// The pictures that were found, by their address on the site.
    shown: RefCell<HashSet<String>>,
}

impl Reader<'_> {
    fn pieces(&mut self, text: &str) -> Result<Vec<Piece>, MarkdownError> {
        let source = marked(text);
        let html = self.html(&source)?;
        let mut pieces = parse(&html);
        self.place(&mut pieces)?;
        self.check(&pieces)?;
        // Behind a tag, words can end up without a block of their own.
        let in_blocks = parts(&pieces).into_iter().map(|part| match part {
            Part::Words(words) => Piece::Element(Element {
                children: words.to_vec(),
                ..Element::new("p", Vec::new())
            }),
            Part::Block(el) => Piece::Element(el.clone()),
        });
        Ok(in_blocks.collect())
    }

    fn file(&self, address: &str) -> Result<Option<Picture>, MarkdownError> {
        if self.known.contains(address) {
            return Ok(None);
        }
        match (self.find)(address) {
            Some(found) => Ok(Some(found)),
            None if address.starts_with("media/") => {
                Err(MarkdownError::Picture(address.to_owned()))
            }
            None => Ok(None),
        }
    }

    fn html(&self, source: &str) -> Result<String, MarkdownError> {
        let mut events = Vec::new();
        // A picture whose words are being read, and what they are so far.
        let mut image: Option<(String, String, String)> = None;
        let mut depth = 0;
        for event in Parser::new_ext(source, OPTIONS) {
            if let Some((_, _, alt)) = &mut image {
                match event {
                    Event::Start(_) => depth += 1,
                    Event::End(TagEnd::Image) if depth == 0 => {
                        let (address, title, alt) = image.take().unwrap_or_default();
                        let picture = self.image(&address, &title, &alt)?;
                        events.push(Event::InlineHtml(picture.into()));
                    }
                    Event::End(_) => depth -= 1,
                    Event::Text(text) | Event::Code(text) | Event::InlineHtml(text) => {
                        alt.push_str(&text);
                    }
                    Event::SoftBreak | Event::HardBreak => alt.push(' '),
                    _ => {}
                }
                continue;
            }
            events.push(match event {
                Event::Start(Tag::Image {
                    dest_url, title, ..
                }) => {
                    image = Some((dest_url.into_string(), title.into_string(), String::new()));
                    continue;
                }
                Event::Start(Tag::Link {
                    link_type,
                    dest_url,
                    id,
                    ..
                }) => {
                    let found = self.file(&dest_url)?;
                    let dest_url = found.map_or(dest_url, |file| file.src.into());
                    if sanitize_url(dest_url.trim(), UrlKind::Link).is_none() {
                        return Err(MarkdownError::Link(dest_url.into_string()));
                    }
                    Event::Start(Tag::Link {
                        link_type,
                        dest_url: dest_url.trim().to_owned().into(),
                        title: "".into(),
                        id,
                    })
                }
                Event::TaskListMarker(done) => {
                    Event::Text(format!("{TASK}{}", u8::from(done)).into())
                }
                Event::SoftBreak => Event::Text(" ".into()),
                Event::Html(raw) | Event::InlineHtml(raw) => {
                    no_picture(&raw)?;
                    only_known(&raw)?;
                    Event::InlineHtml(raw)
                }
                other => other,
            });
        }
        let mut out = String::with_capacity(source.len() * 5 / 4);
        // Addresses are written as they are: the parser of this file checks them.
        let events = events.into_iter().map(|event| match event {
            Event::Start(Tag::Link { dest_url, .. }) => {
                let mut tag = String::from("<a href=\"");
                crate::escape::escape_attr_into(&dest_url, &mut tag);
                tag.push_str("\">");
                Event::InlineHtml(tag.into())
            }
            Event::End(TagEnd::Link) => Event::InlineHtml("</a>".into()),
            // `> [!TIP]` is what others write for a callout.
            Event::Start(Tag::BlockQuote(Some(kind))) => {
                let tone = match kind {
                    BlockQuoteKind::Note | BlockQuoteKind::Important => "note",
                    BlockQuoteKind::Tip => "tip",
                    BlockQuoteKind::Warning | BlockQuoteKind::Caution => "warning",
                };
                Event::InlineHtml(format!("<aside data-tone=\"{tone}\">").into())
            }
            Event::End(TagEnd::BlockQuote(Some(_))) => Event::InlineHtml("</aside>".into()),
            other => other,
        });
        html::push_html(&mut out, events);
        Ok(out)
    }

    fn image(&self, address: &str, title: &str, alt: &str) -> Result<String, MarkdownError> {
        let found = self.file(address)?;
        let (src, size) = match found {
            Some(found) => (found.src, found.size),
            None if self.known.contains(address) => (address.to_owned(), None),
            None => return Err(MarkdownError::Picture(address.to_owned())),
        };
        self.shown.borrow_mut().insert(src.clone());
        let mut out = String::from("<img src=\"");
        crate::escape::escape_attr_into(&src, &mut out);
        out.push_str("\" alt=\"");
        crate::escape::escape_attr_into(alt.trim(), &mut out);
        out.push('"');
        if let Some((width, height)) = size {
            let _ = write!(out, " width=\"{width}\" height=\"{height}\"");
        }
        out.push('>');
        if !title.is_empty() {
            let mut caption = String::new();
            let line = one_line(parse(&self.html(title)?))?;
            write_stored(&line, &mut caption);
            out = format!("<figure>{out}<figcaption>{caption}</figcaption></figure>");
        }
        Ok(out)
    }

    /// Put in what stood behind each `keep`, mark the tasks, and give a picture
    /// that stands alone a figure.
    fn place(&mut self, pieces: &mut Vec<Piece>) -> Result<(), MarkdownError> {
        for piece in std::mem::take(pieces) {
            let Piece::Element(mut el) = piece else {
                pieces.push(piece);
                continue;
            };
            if el.tag == "p" {
                if let Some(id) = keep_in(&el.children) {
                    let (html, _) = match self.kept.get(&id) {
                        Some(kept) if self.used.insert(id.clone()) => kept,
                        _ => return Err(MarkdownError::UnknownKeep(id)),
                    };
                    pieces.extend(parse(html));
                    continue;
                }
                if let Some(shown) = lone_picture(&el.children) {
                    pieces.push(Piece::Element(Element {
                        children: vec![Piece::Element(shown)],
                        ..Element::new("figure", Vec::new())
                    }));
                    continue;
                }
            }
            if el.tag == "li" {
                mark_task(&mut el);
            }
            self.place(&mut el.children)?;
            pieces.push(Piece::Element(el));
        }
        Ok(())
    }

    fn check(&self, pieces: &[Piece]) -> Result<(), MarkdownError> {
        for piece in pieces {
            match piece {
                Piece::Text(text) => {
                    if let Some(at) = text.find(KEEP) {
                        let rest = &text[at + KEEP.len_utf8()..];
                        let id = rest.split(KEPT).next().unwrap_or_default();
                        return Err(MarkdownError::KeepInLine(id.to_owned()));
                    }
                }
                Piece::Element(el) => {
                    if let Some(src) = el.attr("src") {
                        let src = decode(src);
                        let known = self.known.contains(&src) || self.shown.borrow().contains(&src);
                        if !known {
                            return Err(MarkdownError::Picture(src));
                        }
                    }
                    self.check(&el.children)?;
                }
            }
        }
        Ok(())
    }
}

/// A picture as a tag goes around the names of the library.
/// Refuse tags that rich text does not hold, and links without an address.
fn only_known(raw: &str) -> Result<(), MarkdownError> {
    // Tags do not overlap, so all links together are no longer than the text.
    // Many that begin inside of each other are not links, and reading each to
    // its end would take very long.
    let mut left = raw.len().saturating_mul(4).max(4096);
    for (at, _) in raw.match_indices('<') {
        let tag = &raw[at + 1..];
        let name = tag.trim_start_matches('/');
        let end = name.find(|c: char| !c.is_ascii_alphanumeric());
        let name = &name[..end.unwrap_or(name.len())];
        if !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
            continue;
        }
        let shown = || raw[at..].chars().take(200).collect();
        if !crate::richtext::knows(&name.to_ascii_lowercase()) {
            return Err(MarkdownError::Html(shown()));
        }
        let link = name.eq_ignore_ascii_case("a") && !tag.starts_with('/');
        if !link {
            continue;
        }
        let one = &raw[at..raw[at..].find('>').map_or(raw.len(), |end| at + end + 1)];
        let rest = left.checked_sub(one.len());
        left = rest.ok_or_else(|| MarkdownError::Link(shown()))?;
        // With a word in it: a link without one is left out.
        if !crate::sanitize_rich_text(&format!("{one}a")).contains(" href=") {
            return Err(MarkdownError::Link(shown()));
        }
    }
    Ok(())
}

fn no_picture(raw: &str) -> Result<(), MarkdownError> {
    let lower = raw.to_ascii_lowercase();
    match ["<img", "<video", "<audio", "<source"]
        .iter()
        .find_map(|tag| lower.find(tag))
    {
        Some(at) => {
            let tag: String = raw.chars().skip(raw[..at].chars().count()).collect();
            Err(MarkdownError::Picture(tag.chars().take(200).collect()))
        }
        None => Ok(()),
    }
}

/// `text` with every `{{keep id: …}}` as a sign of its own, outside of code.
fn marked(text: &str) -> String {
    let clean: String = text
        .chars()
        .filter(|c| !matches!(*c, KEEP | KEPT | TASK | '\0'))
        .collect();
    if !clean.contains("{{keep ") {
        return clean;
    }
    let mut out = String::with_capacity(clean.len());
    let mut fence = "";
    for line in clean.split_inclusive('\n') {
        let start = line.trim_start_matches([' ', '>']);
        let ticks = ["```", "~~~"].into_iter().find(|f| start.starts_with(f));
        if let Some(ticks) = ticks {
            if fence.is_empty() {
                fence = ticks;
            } else if fence == ticks {
                fence = "";
            }
        }
        let mut rest = line;
        while fence.is_empty() {
            let Some(at) = rest.find("{{keep ") else {
                break;
            };
            let Some(end) = rest[at..].find("}}") else {
                break;
            };
            let body = &rest[at + 7..at + end];
            let id: String = body
                .trim_start()
                .chars()
                .take_while(char::is_ascii_alphanumeric)
                .collect();
            let escaped = rest[..at].ends_with('\\') || rest[..at].ends_with('`');
            out.push_str(&rest[..at]);
            if escaped || id.is_empty() {
                out.push_str(&rest[at..at + end + 2]);
            } else {
                let _ = write!(out, "{KEEP}{id}{KEPT}");
            }
            rest = &rest[at + end + 2..];
        }
        out.push_str(rest);
    }
    out
}

fn keep_in(pieces: &[Piece]) -> Option<String> {
    let mut shown = pieces.iter().filter(|piece| !piece.is_blank());
    let (Some(Piece::Text(only)), None) = (shown.next(), shown.next()) else {
        return None;
    };
    let id = only.trim().strip_prefix(KEEP)?.strip_suffix(KEPT)?;
    (!id.contains(KEEP)).then(|| id.to_owned())
}

/// Whether an item of a list is done is an attribute of the item.
fn mark_task(item: &mut Element) {
    fn first(pieces: &mut [Piece]) -> Option<&mut String> {
        pieces
            .iter_mut()
            .find(|piece| !piece.is_blank())
            .and_then(|piece| match piece {
                Piece::Text(text) => Some(text),
                Piece::Element(el) if el.tag == "p" => first(&mut el.children),
                Piece::Element(_) => None,
            })
    }
    let Some(text) = first(&mut item.children) else {
        return;
    };
    let start = text.trim_start();
    let Some(rest) = start.strip_prefix(TASK) else {
        return;
    };
    let done = rest.starts_with('1');
    *text = rest.get(1..).unwrap_or_default().trim_start().to_owned();
    item.attrs = vec![("data-checked", done.to_string())];
}

// ---------------------------------------------------------------- the old text

/// The text that a new one takes the place of.
#[derive(Default)]
struct Old {
    html: String,
    line: String,
    /// Every address of a picture or file in it.
    files: HashSet<String>,
    kept: BTreeMap<String, (String, String)>,
    order: Vec<String>,
    /// The blocks at the top in their order, with the empty lines behind.
    blocks: Vec<Vec<Piece>>,
    /// Where they are, by what they say.
    says: HashMap<String, VecDeque<usize>>,
}

/// A link, a picture or its figure, which may have more to it than Markdown
/// says: a size, or how a link opens.
struct Dressed {
    /// The tag and where it leads.
    of: (&'static str, String),
    /// Everything it says, and what a picture says without its caption.
    words: [String; 2],
    attrs: Attrs,
}

impl Dressed {
    fn all(pieces: &[Piece], out: &mut Vec<Self>) {
        for piece in pieces {
            let Piece::Element(el) = piece else { continue };
            let address = match el.tag {
                "a" => el.attr("href"),
                "img" => el.attr("src"),
                "figure" => image_in(el).and_then(|img| img.attr("src")),
                _ => None,
            };
            if let Some(address) = address {
                let alt = image_in(el).and_then(|img| img.attr("alt"));
                let alt = alt.unwrap_or_default().to_owned();
                out.push(Self {
                    of: (el.tag, decode(address)),
                    words: [shape(&el.children, true) + &alt, alt],
                    attrs: el.attrs.clone(),
                });
            }
            Self::all(&el.children, out);
        }
    }
}

impl Old {
    fn read(html: &str, form: Form) -> Self {
        let mut old = Self {
            html: html.to_owned(),
            ..Self::default()
        };
        if html.is_empty() {
            return old;
        }
        let none = |_: &str| None;
        let mut writer = Writer::new(&none);
        writer.text(html, form);
        (old.kept, old.order) = (writer.kept, writer.order);
        let pieces = parse(html);
        old.collect(&pieces);
        if form == Form::Line {
            let words = if pieces.iter().all(Piece::is_inline) {
                pieces
            } else {
                flat(pieces)
            };
            old.line = shape(&words, true);
            old.blocks.push(words);
            return old;
        }
        for part in parts(&pieces) {
            let copy = match part {
                Part::Words(words) => words.to_vec(),
                Part::Block(el) => vec![Piece::Element(el.clone())],
            };
            let says = shape(&copy, false);
            if says.is_empty() {
                if let Some(before) = old.blocks.last_mut() {
                    before.extend(copy);
                }
                continue;
            }
            let at = old.blocks.len();
            old.says.entry(says).or_default().push_back(at);
            old.blocks.push(copy);
        }
        old
    }

    fn collect(&mut self, pieces: &[Piece]) {
        for piece in pieces {
            let Piece::Element(el) = piece else { continue };
            for name in ["src", "href"] {
                if let Some(address) = el.attr(name) {
                    self.files.insert(decode(address));
                }
            }
            self.collect(&el.children);
        }
    }

    /// Give back what nobody touched, and what Markdown does not say.
    fn restore(&self, pieces: &mut Vec<Piece>) {
        let mut says = self.says.clone();
        let mut same = vec![false; self.blocks.len()];
        let mut out: Vec<Result<usize, Vec<Piece>>> = Vec::with_capacity(pieces.len());
        for part in parts(pieces) {
            let copy = match part {
                Part::Words(words) => words.to_vec(),
                Part::Block(el) => vec![Piece::Element(el.clone())],
            };
            let there = says.get_mut(&shape(&copy, false));
            out.push(match there.and_then(VecDeque::pop_front) {
                Some(at) => {
                    same[at] = true;
                    Ok(at)
                }
                None => Err(copy),
            });
        }
        // What a changed block shows was in a block that is not there any more.
        let mut before = Vec::new();
        for (block, _) in self.blocks.iter().zip(&same).filter(|(_, same)| !**same) {
            Dressed::all(block, &mut before);
        }
        let mut now = Vec::new();
        for block in out.iter().filter_map(|one| one.as_ref().err()) {
            Dressed::all(block, &mut now);
        }
        let mut found = matched(before, &now).into_iter();
        *pieces = Vec::with_capacity(out.len());
        for one in out {
            match one {
                Ok(at) => pieces.extend(self.blocks[at].iter().cloned()),
                Err(mut changed) => {
                    dress(&mut changed, &mut found);
                    pieces.extend(changed);
                }
            }
        }
    }
}

/// What each of `now` was in `before`: the one that says the same, or else the
/// next one that leads to the same address. The same picture may stand in a
/// text twice, in two sizes.
fn matched(before: Vec<Dressed>, now: &[Dressed]) -> Vec<Option<Attrs>> {
    let mut left: Vec<Option<Dressed>> = before.into_iter().map(Some).collect();
    let mut out: Vec<Option<Attrs>> = now.iter().map(|_| None).collect();
    for alike in [Some(0), Some(1), None] {
        for (now, out) in now.iter().zip(&mut out).filter(|(_, out)| out.is_none()) {
            let same = |one: &Dressed| {
                one.of == now.of && alike.is_none_or(|at| one.words[at] == now.words[at])
            };
            let found = left.iter_mut().find(|one| one.as_ref().is_some_and(same));
            *out = found.and_then(Option::take).map(|one| one.attrs);
        }
    }
    out
}

/// Give everything that [`Dressed::all`] names, in its order, what it had.
fn dress(pieces: &mut [Piece], found: &mut impl Iterator<Item = Option<Attrs>>) {
    for piece in pieces {
        let Piece::Element(el) = piece else { continue };
        let named = match el.tag {
            "a" => el.attr("href").is_some(),
            "img" => el.attr("src").is_some(),
            "figure" => image_in(el).is_some_and(|img| img.attr("src").is_some()),
            _ => false,
        };
        if let Some(from) = named.then(|| found.next().flatten()).flatten() {
            if el.tag == "img" {
                // Somebody chose another size than that of the file.
                let size = |name: &str| matches!(name, "width" | "height");
                el.attrs.retain(|(name, _)| !size(name));
            }
            for (name, value) in from {
                if el.attr(name).is_none() {
                    el.attrs.push((name, value));
                }
            }
        }
        dress(&mut el.children, found);
    }
}

#[cfg(test)]
mod tests;
