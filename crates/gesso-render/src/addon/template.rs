//! The HTML of a block, with values in it.
//!
//! It is read into a tree when an add-on is installed. Only elements and
//! attributes from the lists below can be in it, every element is closed where
//! it was opened, and a value stands in text or in a quoted attribute, where it
//! is escaped for that place. So a value cannot become markup, and a block
//! cannot end the elements around it.

use super::expr::{Expr, Names, Value};
use super::fields::FieldType;
use super::file::{Block, BlockSpec, Problem};
use crate::escape::{escape_attr_into, escape_text_into};
use crate::ext::ExtensionRuntime;
use crate::format::Formats;
use crate::html::{write_href, write_picture, ImageView};
use crate::model::{ImageAsset, RenderSite};
use crate::sanitize::{sanitize_url, UrlKind};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value as Json};
use std::collections::BTreeMap;

const MAX_DEPTH: usize = 30;
/// Longest HTML of one block, and what it may take to write it.
const MAX_HTML: usize = 200 * 1024;
const MAX_STEPS: usize = 50_000;

/// In front of every class of a template and its styles, so that neither meets
/// a class of the site.
pub(super) const CLASS: &str = "x-";

/// What a block shows on a page.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Given {
    /// `corner-shop/opening-hours`.
    pub block: String,
    pub fields: Map<String, Json>,
    pub options: Map<String, Json>,
    /// The pictures in `fields`, by their stored address.
    pub images: BTreeMap<String, ImageAsset>,
}

impl Given {
    /// Every text somebody wrote into it.
    pub(crate) fn words(&self, visit: &mut dyn FnMut(&str)) {
        for value in self.fields.values() {
            let one = |value: &Json, visit: &mut dyn FnMut(&str)| {
                value.get("text").and_then(Json::as_str).map(visit);
            };
            one(value, visit);
            for entry in value
                .get("list")
                .and_then(Json::as_array)
                .into_iter()
                .flatten()
            {
                for value in entry.as_object().into_iter().flat_map(Map::values) {
                    one(value, visit);
                }
            }
        }
    }
}

#[derive(Debug)]
pub(super) struct Template(Vec<Part>);

#[derive(Debug)]
enum Part {
    /// Not escaped yet.
    Text(String),
    Show(Expr),
    Picture(Expr, String),
    Element(Element),
    If(Vec<(Expr, Vec<Part>)>, Vec<Part>),
    Each {
        list: String,
        entry: String,
        inner: Vec<Part>,
        none: Vec<Part>,
    },
}

#[derive(Debug)]
struct Element {
    tag: &'static str,
    attrs: Vec<(&'static str, Vec<Piece>)>,
    inner: Vec<Part>,
}

/// Of the value of an attribute.
#[derive(Debug)]
enum Piece {
    Text(String),
    Show(Expr),
}

/// What an element may stand in and hold.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Model {
    /// Holds and stands in anything.
    Flow,
    /// Holds only `Words`, stands in anything.
    Line,
    /// Holds only `Words`, stands also in a line.
    Words,
    /// The same without anything in it.
    Empty,
    /// Like `Empty`, but between paragraphs.
    Rule,
    /// Holds only these, stands in anything.
    Holds(&'static [&'static str]),
    /// Stands only where a `Holds` allows it, and holds anything.
    Within,
    /// Of a drawing.
    Drawing,
}

use Model::{Drawing, Empty, Flow, Holds, Line, Rule, Within, Words};

const ELEMENTS: &[(&str, Model)] = &[
    ("div", Flow),
    ("section", Flow),
    ("article", Flow),
    ("aside", Flow),
    ("header", Flow),
    ("footer", Flow),
    ("figure", Flow),
    ("figcaption", Flow),
    ("blockquote", Flow),
    ("address", Flow),
    ("details", Flow),
    ("summary", Flow),
    ("p", Line),
    ("h2", Line),
    ("h3", Line),
    ("h4", Line),
    ("h5", Line),
    ("h6", Line),
    ("pre", Line),
    // A link may hold a whole card.
    ("a", Words),
    ("span", Words),
    ("strong", Words),
    ("em", Words),
    ("b", Words),
    ("i", Words),
    ("small", Words),
    ("s", Words),
    ("u", Words),
    ("mark", Words),
    ("sub", Words),
    ("sup", Words),
    ("time", Words),
    ("abbr", Words),
    ("cite", Words),
    ("q", Words),
    ("code", Words),
    ("kbd", Words),
    ("meter", Words),
    ("progress", Words),
    ("br", Empty),
    ("hr", Rule),
    ("ul", Holds(&["li"])),
    ("ol", Holds(&["li"])),
    ("dl", Holds(&["dt", "dd"])),
    ("table", Holds(&["caption", "thead", "tbody", "tfoot"])),
    ("li", Within),
    ("dt", Within),
    ("dd", Within),
    ("caption", Within),
    ("thead", Holds(&["tr"])),
    ("tbody", Holds(&["tr"])),
    ("tfoot", Holds(&["tr"])),
    ("tr", Holds(&["th", "td"])),
    ("th", Within),
    ("td", Within),
    ("svg", Drawing),
    ("g", Drawing),
    ("path", Drawing),
    ("circle", Drawing),
    ("ellipse", Drawing),
    ("rect", Drawing),
    ("line", Drawing),
    ("polyline", Drawing),
    ("polygon", Drawing),
];

/// Only in the tables around them, whatever else they hold.
const PARTS: &[&str] = &[
    "li", "dt", "dd", "caption", "thead", "tbody", "tfoot", "tr", "th", "td",
];

/// How the value of an attribute is checked.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Classes,
    Link,
    /// Words for people.
    Says,
    /// Letters, digits and a few signs.
    Plain,
    Flag,
}

/// Attributes, and the elements that take them. All of them without any.
const ATTRIBUTES: &[(&str, Kind, &[&str])] = &[
    ("class", Kind::Classes, &[]),
    ("title", Kind::Says, &[]),
    ("lang", Kind::Plain, &[]),
    ("dir", Kind::Plain, &[]),
    ("role", Kind::Plain, &[]),
    ("hidden", Kind::Flag, &[]),
    ("tabindex", Kind::Plain, &["div", "pre"]),
    ("aria-label", Kind::Says, &[]),
    ("aria-hidden", Kind::Plain, &[]),
    ("aria-level", Kind::Plain, &[]),
    ("aria-current", Kind::Plain, &[]),
    ("href", Kind::Link, &["a"]),
    ("datetime", Kind::Plain, &["time"]),
    ("open", Kind::Flag, &["details"]),
    ("start", Kind::Plain, &["ol"]),
    ("reversed", Kind::Flag, &["ol"]),
    ("value", Kind::Plain, &["li", "meter", "progress"]),
    ("min", Kind::Plain, &["meter"]),
    ("max", Kind::Plain, &["meter", "progress"]),
    ("low", Kind::Plain, &["meter"]),
    ("high", Kind::Plain, &["meter"]),
    ("optimum", Kind::Plain, &["meter"]),
    ("colspan", Kind::Plain, &["td", "th"]),
    ("rowspan", Kind::Plain, &["td", "th"]),
    ("scope", Kind::Plain, &["th"]),
    ("viewBox", Kind::Plain, &["svg"]),
    ("preserveAspectRatio", Kind::Plain, &["svg"]),
    ("width", Kind::Plain, &["svg", "rect"]),
    ("height", Kind::Plain, &["svg", "rect"]),
    ("d", Kind::Plain, &["path"]),
    ("points", Kind::Plain, &["polyline", "polygon"]),
    ("x", Kind::Plain, &["rect"]),
    ("y", Kind::Plain, &["rect"]),
    ("x1", Kind::Plain, &["line"]),
    ("y1", Kind::Plain, &["line"]),
    ("x2", Kind::Plain, &["line"]),
    ("y2", Kind::Plain, &["line"]),
    ("cx", Kind::Plain, &["circle", "ellipse"]),
    ("cy", Kind::Plain, &["circle", "ellipse"]),
    ("r", Kind::Plain, &["circle"]),
    ("rx", Kind::Plain, &["ellipse", "rect"]),
    ("ry", Kind::Plain, &["ellipse", "rect"]),
    ("pathLength", Kind::Plain, DRAWN),
    ("transform", Kind::Plain, DRAWN),
    ("fill", Kind::Plain, DRAWN),
    ("fill-rule", Kind::Plain, DRAWN),
    ("stroke", Kind::Plain, DRAWN),
    ("stroke-width", Kind::Plain, DRAWN),
    ("stroke-linecap", Kind::Plain, DRAWN),
    ("stroke-linejoin", Kind::Plain, DRAWN),
    ("stroke-dasharray", Kind::Plain, DRAWN),
    ("stroke-dashoffset", Kind::Plain, DRAWN),
    ("opacity", Kind::Plain, DRAWN),
];

const DRAWN: &[&str] = &[
    "svg", "g", "path", "circle", "ellipse", "rect", "line", "polyline", "polygon",
];

fn kind_of(attribute: &str) -> Kind {
    let found = ATTRIBUTES.iter().find(|(name, ..)| *name == attribute);
    found.map_or(Kind::Plain, |(_, kind, _)| *kind)
}

pub(super) fn is_element(tag: &str) -> bool {
    ELEMENTS.iter().any(|(name, _)| *name == tag)
}

fn model(tag: &str) -> Model {
    let found = ELEMENTS.iter().find(|(name, _)| *name == tag);
    found.map_or(Flow, |(_, model)| *model)
}

/// For attributes that take no words.
fn is_plain(value: &str) -> bool {
    let sign = |c| {
        matches!(
            c,
            ' ' | '.' | ',' | '#' | '%' | '(' | ')' | '-' | '+' | '_' | ':'
        )
    };
    value.chars().all(|c| c.is_ascii_alphanumeric() || sign(c))
        // An address in a drawing would load something.
        && !value.to_ascii_lowercase().contains("url")
}

/// What is known where a part stands.
#[derive(Clone, Default)]
struct Scope<'s> {
    entries: Vec<(String, &'s [super::Field])>,
    /// Elements around it, the closest last.
    around: Vec<&'static str>,
}

struct Reader<'s> {
    all: &'s str,
    at: usize,
    spec: &'s BlockSpec,
}

/// What ended a run of parts.
#[derive(Debug, PartialEq)]
enum End {
    File,
    /// `</p>`
    Closed(String),
    /// `{{else}}`, or `{{else if …}}` with its test.
    Else(Option<String>),
    /// `{{/if}}` or `{{/each}}`
    Over(String),
}

impl Template {
    pub fn read(html: &str, spec: &BlockSpec) -> Result<Self, Problem> {
        let mut reader = Reader {
            all: html,
            at: 0,
            spec,
        };
        let (parts, end) = reader.parts(&Scope::default(), 0)?;
        match end {
            End::File if parts.is_empty() => Err(reader.wrong("The template is empty.")),
            End::File => Ok(Self(parts)),
            End::Closed(tag) => Err(reader.wrong(format!("</{tag}> closes nothing."))),
            End::Else(_) => Err(reader.wrong("{{else}} belongs to nothing.")),
            End::Over(name) => Err(reader.wrong(format!("{{{{/{name}}}}} closes nothing."))),
        }
    }
}

impl<'s> Reader<'s> {
    fn wrong(&self, message: impl Into<String>) -> Problem {
        let line = 1 + self.all[..self.at].matches('\n').count();
        Problem::new(format!("line {line}"), message)
    }

    fn rest(&self) -> &'s str {
        &self.all[self.at..]
    }

    fn parts(&mut self, scope: &Scope<'s>, depth: usize) -> Result<(Vec<Part>, End), Problem> {
        if depth > MAX_DEPTH {
            return Err(self.wrong("This is nested too deeply."));
        }
        let mut out = Vec::new();
        loop {
            let rest = self.rest();
            if rest.is_empty() {
                return Ok((out, End::File));
            }
            let end = rest.find(['<', '{']).unwrap_or(rest.len());
            if end > 0 {
                self.text(&rest[..end], scope, &mut out)?;
                self.at += end;
            } else if rest.starts_with("{{") {
                if let Some(end) = self.braces(scope, depth, &mut out)? {
                    return Ok((out, end));
                }
            } else if rest.starts_with('{') {
                self.text("{", scope, &mut out)?;
                self.at += 1;
            } else if let Some(closing) = rest.strip_prefix("</") {
                let end = closing
                    .find('>')
                    .ok_or_else(|| self.wrong("A > is missing."))?;
                let tag = closing[..end].trim().to_owned();
                self.at += end + 3;
                return Ok((out, End::Closed(tag)));
            } else {
                let element = self.element(scope, depth)?;
                out.push(Part::Element(element));
            }
        }
    }

    fn text(&self, raw: &str, scope: &Scope<'_>, out: &mut Vec<Part>) -> Result<(), Problem> {
        let mut text = decode(raw).map_err(|message| self.wrong(message))?;
        if !scope.around.contains(&"pre") {
            text = one_space(&text);
        }
        if let Err(message) = takes_words(scope) {
            // Space between the rows of a table says nothing.
            return match text.trim().is_empty() {
                true => Ok(()),
                false => Err(self.wrong(message)),
            };
        }
        match out.last_mut() {
            Some(Part::Text(before)) => before.push_str(&text),
            _ => out.push(Part::Text(text)),
        }
        Ok(())
    }

    fn expr(&self, source: &str, scope: &Scope<'_>) -> Result<Expr, Problem> {
        let spec = self.spec;
        let known = |name: &str, field: Option<&str>| match field {
            Some(field) => {
                let entry = scope.entries.iter().rev().find(|(known, _)| known == name);
                entry.is_some_and(|(_, fields)| fields.iter().any(|one| one.id == field))
            }
            None => {
                spec.fields.iter().any(|one| one.id == name)
                    || spec.options.iter().any(|one| one.id == name)
                    || (matches!(name, "index" | "first" | "last") && !scope.entries.is_empty())
            }
        };
        Expr::read(source, &known).map_err(|message| self.wrong(message))
    }

    /// What stands between `{{` and `}}`. `Some` when it ends the parts before it.
    fn braces(
        &mut self,
        scope: &Scope<'s>,
        depth: usize,
        out: &mut Vec<Part>,
    ) -> Result<Option<End>, Problem> {
        let rest = &self.rest()[2..];
        let end = rest
            .find("}}")
            .ok_or_else(|| self.wrong("}} is missing."))?;
        let inside = rest[..end].trim();
        let next = self.at + end + 4;
        if inside.starts_with('!') {
            self.at = next;
            return Ok(None);
        }
        if let Some(name) = inside.strip_prefix('/') {
            self.at = next;
            return Ok(Some(End::Over(name.trim().to_owned())));
        }
        if inside == "else" {
            self.at = next;
            return Ok(Some(End::Else(None)));
        }
        if let Some(test) = inside.strip_prefix("else if ") {
            self.at = next;
            return Ok(Some(End::Else(Some(test.to_owned()))));
        }
        if let Some(test) = inside.strip_prefix("#if ") {
            let part = self.choice(test, next, scope, depth)?;
            out.push(part);
            return Ok(None);
        }
        if let Some(what) = inside.strip_prefix("#each ") {
            let part = self.each(what, next, scope, depth)?;
            out.push(part);
            return Ok(None);
        }
        if inside.starts_with('#') {
            return Err(self.wrong("Only #if and #each are known."));
        }
        if let Err(message) = takes_words(scope) {
            return Err(self.wrong(message));
        }
        let part = match inside.strip_prefix("picture ") {
            Some(what) => self.picture(what, scope)?,
            None => {
                let expr = self.expr(inside, scope)?;
                if self.type_of(&expr, scope) == Some(FieldType::Picture) {
                    return Err(self.wrong("Write {{picture …}} to show a picture."));
                }
                Part::Show(expr)
            }
        };
        out.push(part);
        self.at = next;
        Ok(None)
    }

    /// Of a field that an expression names and does nothing else with.
    fn type_of(&self, expr: &Expr, scope: &Scope<'_>) -> Option<FieldType> {
        let (fields, id): (&[super::Field], &str) = match expr {
            Expr::Name(id) => (&self.spec.fields, id),
            Expr::Of(entry, id) => {
                let mut around = scope.entries.iter().rev();
                (around.find(|(known, _)| known == entry)?.1, id)
            }
            _ => return None,
        };
        fields.iter().find(|one| one.id == id).map(|one| one.kind)
    }

    fn picture(&self, what: &str, scope: &Scope<'_>) -> Result<Part, Problem> {
        let (what, sizes) = match what.split_once(char::is_whitespace) {
            Some((what, sizes)) => (what, sizes.trim().trim_matches('"')),
            None => (what, "100vw"),
        };
        let good = |c: char| c.is_ascii_alphanumeric() || " ().,:-%".contains(c);
        if sizes.is_empty() || !sizes.chars().all(good) {
            return Err(self.wrong("Write how wide the picture is, such as \"50vw\"."));
        }
        let expr = self.expr(what, scope)?;
        match self.type_of(&expr, scope) {
            Some(FieldType::Picture) => Ok(Part::Picture(expr, sizes.to_owned())),
            _ => Err(self.wrong(format!("{what} is no picture."))),
        }
    }

    fn choice(
        &mut self,
        test: &str,
        next: usize,
        scope: &Scope<'s>,
        depth: usize,
    ) -> Result<Part, Problem> {
        let mut test = self.expr(test, scope)?;
        self.at = next;
        let mut branches = Vec::new();
        loop {
            let (inner, end) = self.parts(scope, depth + 1)?;
            branches.push((test, inner));
            match end {
                End::Else(Some(more)) => test = self.expr(&more, scope)?,
                End::Else(None) => {
                    let (other, end) = self.parts(scope, depth + 1)?;
                    self.over(&end, "if")?;
                    return Ok(Part::If(branches, other));
                }
                end => {
                    self.over(&end, "if")?;
                    return Ok(Part::If(branches, Vec::new()));
                }
            }
        }
    }

    fn over(&self, end: &End, name: &str) -> Result<(), Problem> {
        match end {
            End::Over(over) if over == name => Ok(()),
            _ => Err(self.wrong(format!("{{{{/{name}}}}} is missing."))),
        }
    }

    fn each(
        &mut self,
        what: &str,
        next: usize,
        scope: &Scope<'s>,
        depth: usize,
    ) -> Result<Part, Problem> {
        let words: Vec<_> = what.split_whitespace().collect();
        let [list, "as", entry] = words[..] else {
            return Err(self.wrong("Write it as {{#each days as day}}."));
        };
        let spec = self.spec;
        let field = spec.fields.iter().find(|one| one.id == list);
        let Some(field) = field.filter(|one| one.kind == FieldType::List) else {
            return Err(self.wrong(format!("{list} is no list.")));
        };
        if !gesso_core::addons::is_key(entry) || super::expr::RESERVED.contains(&entry) {
            return Err(self.wrong(format!("An entry cannot be called {entry}.")));
        }
        self.at = next;
        let mut inside = scope.clone();
        inside.entries.push((entry.to_owned(), &field.fields));
        let (inner, end) = self.parts(&inside, depth + 1)?;
        let mut none = Vec::new();
        let end = match end {
            End::Else(None) => {
                let (other, end) = self.parts(scope, depth + 1)?;
                none = other;
                end
            }
            end => end,
        };
        self.over(&end, "each")?;
        Ok(Part::Each {
            list: list.to_owned(),
            entry: entry.to_owned(),
            inner,
            none,
        })
    }

    fn element(&mut self, scope: &Scope<'s>, depth: usize) -> Result<Element, Problem> {
        let rest = &self.rest()[1..];
        let letter = |c: char| c.is_ascii_alphanumeric();
        let name = &rest[..rest.find(|c| !letter(c)).unwrap_or(rest.len())];
        let known = ELEMENTS.iter().find(|(tag, _)| *tag == name);
        let Some((tag, own)) = known.copied() else {
            return Err(self.wrong(match name {
                "" => "Write &lt; for a < in text.".to_owned(),
                "img" | "picture" => "Write {{picture …}} to show a picture.".to_owned(),
                name => format!("<{name}> is not allowed here."),
            }));
        };
        self.stands(tag, own, scope)?;
        self.at += 1 + name.len();
        let (attrs, closed) = self.attributes(tag, scope)?;
        let mut element = Element {
            tag,
            attrs,
            inner: Vec::new(),
        };
        if closed || matches!(own, Empty | Rule) {
            return match own {
                Empty | Rule | Drawing => Ok(element),
                _ => Err(self.wrong(format!("Close it with </{tag}>."))),
            };
        }
        let mut inside = scope.clone();
        inside.around.push(tag);
        let (inner, end) = self.parts(&inside, depth + 1)?;
        if end != End::Closed(tag.to_owned()) {
            return Err(self.wrong(format!("</{tag}> is missing.")));
        }
        element.inner = inner;
        Ok(element)
    }

    fn stands(&self, tag: &str, own: Model, scope: &Scope<'_>) -> Result<(), Problem> {
        let parent = scope.around.last().copied();
        let wrong = |parent: &str| Err(self.wrong(format!("<{tag}> cannot stand in <{parent}>.")));
        if tag == "a" && scope.around.contains(&"a") {
            return wrong("a");
        }
        let Some(parent) = parent else {
            return match PARTS.contains(&tag) || (own == Drawing && tag != "svg") {
                true => Err(self.wrong(format!("<{tag}> cannot stand alone."))),
                false => Ok(()),
            };
        };
        let good = match model(parent) {
            Holds(these) => {
                return if these.contains(&tag) {
                    Ok(())
                } else {
                    wrong(parent)
                }
            }
            _ if PARTS.contains(&tag) => false,
            Drawing => own == Drawing && tag != "svg",
            _ if own == Drawing => tag == "svg",
            // What the link itself stands in decides.
            Words if parent == "a" => {
                let line = |tag: &&&str| matches!(model(tag), Line | Words) && **tag != "a";
                !scope.around.iter().any(|tag| line(&&tag)) || matches!(own, Words | Empty)
            }
            Line | Words => matches!(own, Words | Empty),
            Empty | Rule => false,
            Flow | Within => true,
        };
        if good {
            Ok(())
        } else {
            wrong(parent)
        }
    }

    /// Everything up to `>`, and whether it was `/>`.
    #[allow(clippy::type_complexity)]
    fn attributes(
        &mut self,
        tag: &str,
        scope: &Scope<'_>,
    ) -> Result<(Vec<(&'static str, Vec<Piece>)>, bool), Problem> {
        let mut out: Vec<(&'static str, Vec<Piece>)> = Vec::new();
        loop {
            let rest = self.rest();
            let space = rest.len() - rest.trim_start().len();
            self.at += space;
            let rest = self.rest();
            if rest.starts_with('>') {
                self.at += 1;
                return Ok((out, false));
            }
            if rest.starts_with("/>") {
                self.at += 2;
                return Ok((out, true));
            }
            let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'));
            let name = &rest[..end.unwrap_or(rest.len())];
            let known = ATTRIBUTES
                .iter()
                .find(|(known, _, on)| *known == name && (on.is_empty() || on.contains(&tag)));
            let Some((name, kind, _)) = known.filter(|_| space > 0) else {
                return Err(self.wrong(match name {
                    "" => format!("<{tag}> has no end."),
                    name => format!("{name} is not allowed on <{tag}>."),
                }));
            };
            if out.iter().any(|(known, _)| known == name) {
                return Err(self.wrong(format!("{name} is there twice.")));
            }
            self.at += name.len();
            let rest = self.rest();
            if !rest.starts_with('=') {
                if *kind != Kind::Flag {
                    return Err(self.wrong(format!("{name} needs a value.")));
                }
                out.push((name, vec![Piece::Text(String::from("true"))]));
                continue;
            }
            let quote = rest[1..].chars().next().filter(|c| matches!(c, '"' | '\''));
            let quote =
                quote.ok_or_else(|| self.wrong(format!("Put the value of {name} in quotes.")))?;
            self.at += 2;
            let pieces = self.pieces(quote, scope)?;
            self.check_value(name, *kind, &pieces)?;
            out.push((name, pieces));
        }
    }

    fn pieces(&mut self, quote: char, scope: &Scope<'_>) -> Result<Vec<Piece>, Problem> {
        let mut out = Vec::new();
        loop {
            let rest = self.rest();
            let close = rest
                .find(quote)
                .ok_or_else(|| self.wrong("A quote is missing."))?;
            let braces = rest.find("{{").filter(|at| *at < close);
            let text = &rest[..braces.unwrap_or(close)];
            if text.contains(['<', '>']) {
                return Err(self.wrong("Write &lt; and &gt; in the value of an attribute."));
            }
            if !text.is_empty() {
                let text = decode(text).map_err(|message| self.wrong(message))?;
                out.push(Piece::Text(text));
            }
            let Some(start) = braces else {
                self.at += close + quote.len_utf8();
                return Ok(out);
            };
            let inside = &rest[start + 2..];
            let end = inside
                .find("}}")
                .ok_or_else(|| self.wrong("}} is missing."))?;
            let expr = self.expr(inside[..end].trim(), scope)?;
            let kind = self.type_of(&expr, scope);
            if matches!(kind, Some(FieldType::Picture | FieldType::List)) {
                return Err(self.wrong("A picture or a list is no value of an attribute."));
            }
            out.push(Piece::Show(expr));
            self.at += start + 2 + end + 2;
        }
    }

    /// The fixed text of a value has to fit its attribute already.
    fn check_value(&self, name: &str, kind: Kind, pieces: &[Piece]) -> Result<(), Problem> {
        let wrong = || Err(self.wrong(format!("{name} does not take this value.")));
        let texts = pieces.iter().filter_map(|piece| match piece {
            Piece::Text(text) => Some(text.as_str()),
            Piece::Show(_) => None,
        });
        for text in texts {
            let good = match kind {
                Kind::Says => true,
                Kind::Classes => text.chars().all(|c| c.is_ascii_whitespace() || in_class(c)),
                Kind::Plain => is_plain(text),
                Kind::Flag => matches!(text, "true" | ""),
                Kind::Link => pieces.len() == 1 && sanitize_url(text, UrlKind::Link).is_some(),
            };
            if !good {
                return wrong();
            }
        }
        // One whole address, so that no part of it is taken for the start.
        if matches!(kind, Kind::Link | Kind::Flag) && pieces.len() > 1 {
            return wrong();
        }
        if name == "tabindex" && !matches!(pieces, [Piece::Text(text)] if text == "0") {
            return wrong();
        }
        Ok(())
    }
}

fn takes_words(scope: &Scope<'_>) -> Result<(), String> {
    match scope.around.last() {
        Some(tag) if matches!(model(tag), Holds(_) | Drawing) => {
            Err(format!("Text cannot stand in <{tag}>."))
        }
        _ => Ok(()),
    }
}

fn in_class(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | '_')
}

fn one_space(text: &str) -> String {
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

/// The few entities that text needs, as characters.
fn decode(raw: &str) -> Result<String, String> {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let end = after.find(';').filter(|end| *end <= 8);
        let name = end.map_or("", |end| &after[..end]);
        out.push(match name {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" | "#39" => '\'',
            "nbsp" => '\u{a0}',
            _ => return Err("Write the character itself, or &amp; for a &.".into()),
        });
        rest = &after[name.len() + 1..];
    }
    out.push_str(rest);
    match out
        .chars()
        .any(|c| c.is_control() && !c.is_ascii_whitespace())
    {
        true => Err("It has a character that nobody sees.".into()),
        false => Ok(out),
    }
}

/// The values of a block where a part is written.
struct Frame<'a> {
    spec: &'a BlockSpec,
    given: &'a Given,
    formats: &'a Formats,
    entries: Vec<Entry<'a>>,
}

struct Entry<'a> {
    name: &'a str,
    fields: &'a [super::Field],
    values: &'a Json,
    index: usize,
    last: bool,
}

impl<'a> Names<'a> for Frame<'a> {
    fn name(&self, name: &str) -> Value<'a> {
        if let Some(entry) = self.entries.last() {
            match name {
                "index" => return Value::Number(entry.index as f64),
                "first" => return Value::Flag(entry.index == 1),
                "last" => return Value::Flag(entry.last),
                _ => {}
            }
        }
        if let Some(option) = self.spec.options.iter().find(|one| one.id == name) {
            let chosen = self.given.options.get(name);
            let chosen = chosen.filter(|value| option.takes(value));
            return Value::of(chosen.unwrap_or(&option.start));
        }
        shown(&self.spec.fields, name, self.given.fields.get(name))
    }

    fn of(&self, entry: &str, field: &str) -> Value<'a> {
        let entry = self.entries.iter().rev().find(|one| one.name == entry);
        let found = entry.map(|entry| shown(entry.fields, field, entry.values.get(field)));
        found.unwrap_or(Value::Nothing)
    }

    fn formats(&self) -> &Formats {
        self.formats
    }
}

/// A stored value, or nothing where it is one that an earlier version of the
/// add-on asked for.
fn shown<'a>(fields: &[super::Field], id: &str, value: Option<&'a Json>) -> Value<'a> {
    let field = fields.iter().find(|one| one.id == id);
    let fits = |field: &super::Field, value: &Json| match field.kind {
        // Each entry is looked at when it is shown.
        FieldType::List => value.get("list").is_some_and(Json::is_array),
        _ => field.problem(value).is_none(),
    };
    match (field, value) {
        (Some(field), Some(value)) if fits(field, value) => Value::of(value),
        _ => Value::Nothing,
    }
}

/// Where a block is written.
struct Writer<'a> {
    out: String,
    steps: usize,
    site: &'a RenderSite,
    ext: &'a ExtensionRuntime,
    first_image: &'a mut bool,
}

/// It would become longer than a block can be.
struct TooLong;

impl Block {
    /// The HTML of the block, in an element with `classes`. Nothing when it
    /// would become too long.
    #[must_use]
    pub(crate) fn draw(
        &self,
        given: &Given,
        anchor: Option<&str>,
        classes: &str,
        site: &RenderSite,
        ext: &ExtensionRuntime,
        first_image: &mut bool,
    ) -> String {
        let formats = Formats::new(&site.lang);
        let mut frame = Frame {
            spec: &self.spec,
            given,
            formats: &formats,
            entries: Vec::new(),
        };
        let mut out = String::from("<div class=\"");
        if !classes.is_empty() {
            out.push_str(classes);
            out.push(' ');
        }
        out.push_str(super::BOX);
        out.push(' ');
        out.push_str(&super::class_of(&self.name));
        out.push('"');
        if let Some(anchor) = anchor {
            out.push_str(" id=\"");
            escape_attr_into(anchor, &mut out);
            out.push('"');
        }
        out.push('>');
        let mut writer = Writer {
            out,
            steps: 0,
            site,
            ext,
            first_image,
        };
        match writer.parts(&self.template.0, &mut frame) {
            Ok(()) => {
                writer.out.push_str("</div>");
                writer.out
            }
            Err(TooLong) => String::new(),
        }
    }
}

impl Writer<'_> {
    fn parts<'a>(&mut self, parts: &'a [Part], frame: &mut Frame<'a>) -> Result<(), TooLong> {
        for part in parts {
            self.steps += 1;
            if self.steps > MAX_STEPS || self.out.len() > MAX_HTML {
                return Err(TooLong);
            }
            match part {
                Part::Text(text) => escape_text_into(text, &mut self.out),
                Part::Show(expr) => {
                    let text = expr.value(frame).text();
                    for (i, line) in text.split('\n').enumerate() {
                        if i > 0 {
                            self.out.push_str("<br>");
                        }
                        escape_text_into(line, &mut self.out);
                    }
                }
                Part::Picture(expr, sizes) => self.picture(&expr.value(frame), sizes, frame.given),
                Part::Element(element) => self.element(element, frame)?,
                Part::If(branches, other) => {
                    let mut branches = branches.iter();
                    let found = branches.find(|(test, _)| test.value(frame).is_true());
                    self.parts(found.map_or(other, |(_, inner)| inner), frame)?;
                }
                Part::Each {
                    list,
                    entry,
                    inner,
                    none,
                } => {
                    let entries = frame.name(list).entries();
                    let spec = frame.spec;
                    let field = spec.fields.iter().find(|one| one.id == *list);
                    let fields = field.map_or(&[][..], |field| &field.fields);
                    if entries.is_empty() {
                        self.parts(none, frame)?;
                    }
                    for (i, values) in entries.iter().enumerate() {
                        frame.entries.push(Entry {
                            name: entry,
                            fields,
                            values,
                            index: i + 1,
                            last: i + 1 == entries.len(),
                        });
                        let done = self.parts(inner, frame);
                        frame.entries.pop();
                        done?;
                    }
                }
            }
        }
        Ok(())
    }

    fn element<'a>(&mut self, element: &'a Element, frame: &mut Frame<'a>) -> Result<(), TooLong> {
        self.out.push('<');
        self.out.push_str(element.tag);
        for (name, pieces) in &element.attrs {
            self.attribute(name, pieces, frame);
        }
        self.out.push('>');
        if matches!(model(element.tag), Empty | Rule) {
            return Ok(());
        }
        self.parts(&element.inner, frame)?;
        self.out.push_str("</");
        self.out.push_str(element.tag);
        self.out.push('>');
        Ok(())
    }

    fn attribute(&mut self, name: &str, pieces: &[Piece], frame: &Frame<'_>) {
        let kind = kind_of(name);
        if kind == Kind::Flag {
            let is_on = pieces.iter().any(|piece| match piece {
                Piece::Text(_) => true,
                Piece::Show(expr) => expr.value(frame).is_true(),
            });
            if is_on {
                self.out.push(' ');
                self.out.push_str(name);
            }
            return;
        }
        let mut value = String::new();
        for piece in pieces {
            match piece {
                Piece::Text(text) => value.push_str(text),
                Piece::Show(expr) => value.push_str(&expr.value(frame).text()),
            }
        }
        match kind {
            Kind::Link => {
                if let Some(href) = sanitize_url(&value, UrlKind::Link) {
                    write_href(&mut self.out, self.site, self.ext, &href);
                }
                return;
            }
            Kind::Classes => {
                let own = value.split_ascii_whitespace();
                let own = own.filter(|class| class.chars().all(in_class));
                let own: Vec<_> = own.map(|class| format!("{CLASS}{class}")).collect();
                value = own.join(" ");
            }
            // Of a value that came in, the whole attribute goes.
            Kind::Plain if !is_plain(&value) => return,
            _ => {}
        }
        if value.trim().is_empty() {
            return;
        }
        self.out.push(' ');
        self.out.push_str(name);
        self.out.push_str("=\"");
        escape_attr_into(&value, &mut self.out);
        self.out.push('"');
    }

    fn picture(&mut self, value: &Value<'_>, sizes: &str, given: &Given) {
        let Some(stored) = value.src() else {
            return;
        };
        let found;
        let image = match given.images.get(stored) {
            Some(image) => image,
            None => {
                found = ImageAsset {
                    src: stored.to_owned(),
                    alt: String::new(),
                    width: None,
                    height: None,
                    variants: Vec::new(),
                    captions: Vec::new(),
                };
                &found
            }
        };
        let Some(src) = sanitize_url(&image.src, UrlKind::Resource) else {
            return;
        };
        let mut alt = String::new();
        escape_attr_into(value.alt().unwrap_or(&image.alt), &mut alt);
        let view = ImageView {
            class: "",
            sizes,
            width: image.width,
            height: image.height,
            alt: &alt,
        };
        write_picture(&mut self.out, image, &src, &view, self.first_image);
    }
}

#[cfg(test)]
mod tests {
    use super::super::Addon;
    use super::*;
    use crate::addon::Blocks;
    use crate::{render_page, RenderNode, RenderNodeKind, RenderOptions, RenderPage, Special};
    use serde_json::json;

    fn file(html: &str) -> Json {
        json!({
            "gesso": 1, "id": "corner-shop", "name": "Corner shop", "version": "1.0.0",
            "author": "Rosa", "license": "MIT", "about": "Blocks for a shop.",
            "blocks": [{
                "id": "hours", "name": "Opening hours", "about": "When the shop is open.",
                "fields": [
                    {"id": "title", "type": "text", "name": "Title", "start": "Hours"},
                    {"id": "note", "type": "text", "name": "Note", "lines": true},
                    {"id": "more", "type": "link", "name": "Link"},
                    {"id": "photo", "type": "picture", "name": "Photo"},
                    {"id": "price", "type": "number", "name": "Price"},
                    {"id": "days", "type": "list", "name": "Days",
                     "start": [{"day": "Monday", "open": 9}],
                     "fields": [
                        {"id": "day", "type": "text", "name": "Day"},
                        {"id": "open", "type": "number", "name": "Opens at"},
                        {"id": "face", "type": "picture", "name": "Who is there"}
                     ]}
                ],
                "options": [
                    {"id": "wide", "type": "flag", "name": "Wide", "start": false},
                    {"id": "layout", "type": "choice", "name": "Layout", "start": "rows",
                     "choices": [{"id": "rows", "name": "Rows"}, {"id": "cards", "name": "Cards"}]}
                ],
                "html": html,
                "css": ".row { color: var(--site-accent) }"
            }]
        })
    }

    fn read(html: &str) -> Result<Addon, Problem> {
        Addon::read(&serde_json::to_vec(&file(html)).unwrap())
    }

    /// The whole page, and the block on it.
    fn page(html: &str, fields: Json, options: Json) -> (String, String) {
        let mut ext = ExtensionRuntime::empty();
        ext.blocks.add(&Blocks::of(&read(html).unwrap()));
        let map = |value: Json| value.as_object().cloned().unwrap();
        let mut photo = ImageAsset::new("/media/a.jpg", "A door");
        (photo.width, photo.height) = (Some(800), Some(600));
        let given = Given {
            block: "corner-shop/hours".into(),
            fields: map(fields),
            options: map(options),
            images: [("/media/a.jpg".to_owned(), photo)].into(),
        };
        let node = RenderNode::new("n", RenderNodeKind::Addon)
            .with_special(Special::Addon(Box::new(given)));
        let site = RenderSite::single(RenderPage::new("p", "", "Home", node));
        let options = RenderOptions::default();
        let whole = crate::render_page_with(&site, &site.pages[0], &options, &ext).unwrap();
        let body = whole.html.split_once("<body").unwrap().1;
        let start = body.find("<div class=\"gesso-addon").map(|at| &body[at..]);
        let block = start.map_or(String::new(), |rest| {
            let inner = rest.split_once('>').unwrap().1;
            inner
                .split_once("</main>")
                .map_or(inner, |(inner, _)| inner)
                .to_owned()
        });
        let block = block
            .rsplit_once("</div>")
            .map_or(String::new(), |(inner, _)| inner.to_owned());
        (whole.html, block)
    }

    fn shown(html: &str, fields: Json) -> String {
        page(html, fields, json!({})).1
    }

    #[test]
    fn a_block_shows_its_values_in_its_own_frame() {
        let (whole, block) = page(
            "<h3>{{title}}</h3>\n<ul>{{#each days as day}}\n<li class=\"row at-{{index}}{{last ? ' end' : ''}}\">{{day.day}}: {{day.open}}</li>{{/each}}</ul>",
            json!({"title": {"text": "Hours"}, "days": {"list": [
                {"day": {"text": "Monday"}, "open": {"number": 9}},
                {"day": {"text": "Tuesday"}, "open": {"number": 10.5}}
            ]}}),
            json!({}),
        );
        assert_eq!(
            block,
            "<h3>Hours</h3> <ul><li class=\"x-row x-at-1\">Monday: 9</li><li class=\"x-row x-at-2 x-end\">Tuesday: 10.5</li></ul>"
        );
        assert!(
            whole.contains("<div class=\"gesso-addon ga-corner-shop--hours\">"),
            "{whole}"
        );
        assert!(whole.contains(".ga-corner-shop--hours .x-row{color:var(--site-accent)}"));
        assert!(whole.contains(".gesso-addon{contain:layout paint"));
        // The colour it uses is there with it.
        assert!(whole.contains("--site-accent:"), "{whole}");
    }

    #[test]
    fn a_page_without_such_a_block_has_nothing_of_it() {
        let mut ext = ExtensionRuntime::empty();
        ext.blocks
            .add(&Blocks::of(&read("<p>{{title}}</p>").unwrap()));
        let node = RenderNode::new("n", RenderNodeKind::Text).with_text("Hello");
        let site = RenderSite::single(RenderPage::new("p", "", "Home", node));
        let options = RenderOptions::default();
        let with = crate::render_page_with(&site, &site.pages[0], &options, &ext).unwrap();
        assert_eq!(
            with.html,
            render_page(&site, &site.pages[0], &options).unwrap().html
        );
        assert_eq!(
            format!("{ext:?}"),
            format!("{:?}", ExtensionRuntime::empty())
        );
    }

    #[test]
    fn a_value_never_becomes_markup() {
        let bad = "\"><script>alert(1)</script>{{title}}&amp;\n' onclick='x";
        let html = shown(
            "<p title=\"{{title}}\" class=\"a {{title}}\">{{title}}</p>",
            json!({"title": {"text": bad.replace('\n', " ")}}),
        );
        assert!(
            !html.contains("<script") && !html.contains("\" on"),
            "{html}"
        );
        assert!(html.contains("{{title}}&amp;amp;"), "{html}");
        for href in ["javascript:alert(1)", "data:text/html,hi", "\" onclick=\"x"] {
            let html = shown(
                "<a href=\"{{more}}\">Go</a>",
                json!({"more": {"href": href}}),
            );
            assert_eq!(html, "<a>Go</a>", "{href}");
            let html = shown(
                "<a href=\"{{title}}\">Go</a>",
                json!({"title": {"text": href}}),
            );
            assert_eq!(html, "<a>Go</a>", "{href}");
        }
        let html = shown(
            "<svg viewBox=\"0 0 9 9\"><path d=\"{{title}}\" fill=\"{{title}}\"/></svg>",
            json!({"title": {"text": "url(https://a.example/x.svg)"}}),
        );
        assert_eq!(html, "<svg viewBox=\"0 0 9 9\"><path></path></svg>");
    }

    #[test]
    fn pictures_come_with_their_sizes_and_words() {
        let html = shown(
            "{{#if photo}}<figure>{{picture photo \"50vw\"}}</figure>{{else}}<p>None</p>{{/if}}",
            json!({"photo": {"src": "/media/a.jpg"}}),
        );
        assert!(
            html.starts_with(
                "<figure><img src=\"/media/a.jpg\" width=\"800\" height=\"600\" alt=\"A door\""
            ),
            "{html}"
        );
        let own = shown(
            "{{picture photo}}",
            json!({"photo": {"src": "/media/a.jpg", "alt": "Our \"door\""}}),
        );
        assert!(own.contains("alt=\"Our &quot;door&quot;\""), "{own}");
        let none = "{{#if photo}}<p>a</p>{{else if price > 2}}<p>b</p>{{else}}<p>c</p>{{/if}}";
        assert_eq!(shown(none, json!({"photo": {"src": ""}})), "<p>c</p>");
        assert_eq!(shown(none, json!({"price": {"number": 3}})), "<p>b</p>");
    }

    #[test]
    fn a_line_break_stays_and_a_wrong_value_shows_nothing() {
        assert_eq!(
            shown("<p>{{note}}</p>", json!({"note": {"text": "a\nb"}})),
            "<p>a<br>b</p>"
        );
        // An earlier version of the add-on had a list there.
        assert_eq!(
            shown("<p>{{title}}</p>", json!({"title": {"list": []}})),
            "<p></p>"
        );
        let days = json!({"days": {"list": [{"gone": {"text": "x"}, "day": {"text": "Monday"}}]}});
        let each = "{{#each days as d}}<p>{{d.day}}</p>{{else}}<p>None</p>{{/each}}";
        assert_eq!(shown(each, days), "<p>Monday</p>");
        assert_eq!(shown(each, json!({})), "<p>None</p>");
        let chosen = |options| page("<p>{{layout}} {{wide ? 1 : 2}}</p>", json!({}), options).1;
        assert_eq!(
            chosen(json!({"layout": "cards", "wide": true})),
            "<p>cards 1</p>"
        );
        assert_eq!(
            chosen(json!({"layout": "gone", "wide": "x"})),
            "<p>rows 2</p>"
        );
    }

    #[test]
    fn a_block_has_a_longest_size() {
        let inner = "<p>{{d.day}}</p>".repeat(700);
        let twice = format!(
            "{{{{#each days as d}}}}{{{{#each days as e}}}}{inner}{{{{/each}}}}{{{{/each}}}}"
        );
        let many: Vec<_> = (0..100).map(|_| json!({"day": {"text": "x"}})).collect();
        assert_eq!(shown(&twice, json!({"days": {"list": many}})), "");
    }

    #[test]
    fn only_known_and_closed_markup_is_read() {
        for good in [
            "<a href=\"/x\"><h3>{{title}}</h3></a>",
            "<table><thead><tr><th scope=\"col\">a</th></tr></thead> <tbody></tbody></table>",
            "<details open><summary><h3>a</h3></summary><p>b<br>c</p></details>",
            "<dl>{{#each days as d}}<dt>{{d.day}}</dt><dd>1</dd>{{/each}}</dl>",
            "{{! only a note }}<p>a { b } &lt; c</p>",
        ] {
            let done = read(good);
            assert!(done.is_ok(), "{good}: {:?}", done.err());
        }
        for bad in [
            "",
            "<script>alert(1)</script>",
            "<style>a{}</style>",
            "<iframe src=\"/x\"></iframe>",
            "<form action=\"/x\"></form>",
            "<input>",
            "<img src=\"/x\">",
            "<svg><use href=\"#a\"/></svg>",
            "<svg><foreignObject></foreignObject></svg>",
            "<svg><path fill=\"url(#a)\"/></svg>",
            "<p onclick=\"x\">a</p>",
            "<p style=\"color:red\">a</p>",
            "<p id=\"a\">a</p>",
            "<p class=a>a</p>",
            "<p {{title}}>a</p>",
            "<{{title}}>a</p>",
            "<p>a",
            "a</p>",
            "</div></div>",
            "<p>{{#if title}}</p><p>{{/if}}</p>",
            "<p><div>a</div></p>",
            "<li>a</li>",
            "<ul>a</ul>",
            "<ul><p>a</p></ul>",
            "<a href=\"/x\"><span><a href=\"/y\">b</a></span></a>",
            "<p><a href=\"/x\"><div>b</div></a></p>",
            "<a href=\"javascript:x\">a</a>",
            "<a href=\"https://a.example/{{title}}\">a</a>",
            "<!-- a --><p>b</p>",
            "<!doctype html>",
            "<P>a</P>",
            "{{nobody}}",
            "{{title",
            "{{#if title}}a",
            "{{/if}}",
            "{{else}}",
            "{{#each title as t}}{{/each}}",
            "{{#each days as first}}{{/each}}",
            "{{#with title}}{{/with}}",
            "{{index}}",
            "{{photo}}",
            "{{picture title}}",
            "<p title=\"{{photo}}\">a</p>",
            "&copy;",
            "<p tabindex=\"3\">a</p>",
        ] {
            assert!(read(bad).is_err(), "{bad}");
        }
        let deep = format!("{}{}", "<div>".repeat(5000), "</div>".repeat(5000));
        assert!(read(&deep).is_err());
        let problem = read("<p>a</p>\n<p>{{nobody}}</p>").unwrap_err();
        assert_eq!(
            problem.to_string(),
            "hours, html, line 2: There is nothing called nobody."
        );
    }

    #[test]
    fn a_file_is_checked_as_a_whole() {
        let good = file("<p>a</p>");
        let with = |change: &dyn Fn(&mut Json)| {
            let mut file = good.clone();
            change(&mut file);
            Addon::read(&serde_json::to_vec(&file).unwrap())
        };
        assert!(with(&|_| ()).is_ok());
        let changes: [&dyn Fn(&mut Json); 14] = [
            &|f| f["gesso"] = json!(2),
            &|f| f["id"] = json!("../x"),
            &|f| f["version"] = json!("1.0"),
            &|f| f["more"] = json!(1),
            &|f| f["updates"] = json!("http://a.example/x.json"),
            &|f| f["updates"] = json!("https://a:b@a.example/x.json"),
            &|f| f["blocks"] = json!([]),
            &|f| f["name"] = json!("Corner\u{202e}shop"),
            &|f| f["blocks"][0]["picture"] = json!("https://a.example/x.png"),
            &|f| f["blocks"][0]["picture"] = json!("data:image/svg+xml;base64,AAAA"),
            &|f| f["blocks"][0]["css"] = json!("body{}"),
            &|f| f["blocks"][0]["fields"][0]["id"] = json!("wide"),
            &|f| f["blocks"][0]["fields"][0]["start"] = json!(5),
            &|f| f["blocks"][0]["fields"][5]["start"] = json!([{"gone": "x"}]),
        ];
        for (i, change) in changes.iter().enumerate() {
            assert!(with(change).is_err(), "change {i}");
        }
        assert!(Addon::read(b"{}").is_err() && Addon::read(b"[1").is_err());
    }
}
