//! A page or an item as an app reads it: one line for a block, its short name
//! in front, nesting by indentation. Rich text is Markdown, on lines of its own
//! that start with `| `. Texts are quoted, so nothing in them can look like a
//! line of the outline.

use super::names::Names;
use super::own;
use super::refs::{Found, Refs};
use super::refusal::{Code, Refusal, MAX_BYTES, MAX_CHARS};
use super::say;
use gesso_core::blocks::{self, PropType};
use gesso_core::changes::{node_text, Node};
use gesso_core::content::{Binding, Field, FieldType};
use gesso_core::parts;
use gesso_render::Form;
use serde_json::{json, Value};
use std::collections::BTreeSet;

/// Most characters of an answer with the styles. It is read for a few blocks.
const MAX_DESIGN: usize = 30_000;
/// Left for the line that says how to go on.
const REST: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum View {
    #[default]
    Outline,
    /// With everything about the look.
    Design,
}

/// One line of an outline.
#[derive(Debug, Clone)]
struct Line {
    depth: usize,
    /// Short name of the block it belongs to.
    of: String,
    text: String,
}

#[derive(Debug, Default)]
pub(crate) struct Outline {
    lines: Vec<Line>,
}

/// `text` in quotes on one line. What some programs take for the end of a line,
/// and what turns the direction of the text, is written out.
pub(crate) fn quoted(text: &str) -> String {
    seen(Value::from(text).to_string())
}

/// `text` with its hidden characters written out, as JSON would write them. Its
/// lines stay lines.
pub(crate) fn seen(text: String) -> String {
    if !text.contains(maybe_unseen) {
        return text;
    }
    let mut out = String::with_capacity(text.len() + 16);
    let mut units = [0; 2];
    for (c, unseen) in told_apart(&text) {
        if !unseen || c == '\n' {
            out.push(c);
            continue;
        }
        for unit in c.encode_utf16(&mut units) {
            out.push_str(&format!("\\u{unit:04x}"));
        }
    }
    out
}

/// Whether `text` has characters that nobody sees: line ends, control and
/// direction characters, spaces without a width, and tags, which can spell out
/// a whole sentence.
pub(crate) fn has_unseen(text: &str) -> bool {
    text.contains(maybe_unseen) && told_apart(text).any(|(_, unseen)| unseen)
}

fn maybe_unseen(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{61c}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{2069}' | '\u{feff}' | '\u{e0000}'..='\u{e007f}' | '\u{e0100}'..='\u{e01ef}')
}

/// The flags that are written with tags: a black flag, the letters of England,
/// Scotland or Wales, and the end.
const FLAGS: [&str; 3] = [
    "\u{1f3f4}\u{e0067}\u{e0062}\u{e0065}\u{e006e}\u{e0067}\u{e007f}",
    "\u{1f3f4}\u{e0067}\u{e0062}\u{e0073}\u{e0063}\u{e0074}\u{e007f}",
    "\u{1f3f4}\u{e0067}\u{e0062}\u{e0077}\u{e006c}\u{e0073}\u{e007f}",
];

/// Every character, and whether nobody sees it. A flag, and the one sign that
/// chooses a form of the ideograph before it, are seen.
fn told_apart(text: &str) -> impl Iterator<Item = (char, bool)> + '_ {
    let mut flag = 0;
    let mut before = '\0';
    text.char_indices().map(move |(at, c)| {
        if FLAGS.iter().any(|flag| text[at..].starts_with(flag)) {
            flag = at + FLAGS[0].len();
        }
        let form = matches!(c, '\u{e0100}'..='\u{e01ef}')
            && matches!(before, '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{3ffff}');
        before = c;
        (c, maybe_unseen(c) && !form && at >= flag)
    })
}

/// A line of Markdown, which stays one line for every program.
fn row(text: &str) -> String {
    let odd = |c: char| matches!(c, '\u{85}' | '\u{2028}' | '\u{2029}');
    text.replace(odd, " ")
}

/// Whether the words of this block are stored as rich text.
pub(crate) fn is_rich(node: &Node) -> bool {
    node.props.get("rich") == Some(&Value::Bool(true))
}

/// What the words of a block may hold.
pub(crate) fn form_of(kind: &str) -> Form {
    match kind {
        "text" => Form::Text,
        _ => Form::Line,
    }
}

/// The words of a block as they are read and written: Markdown when they are
/// formatted.
pub(crate) fn words(node: &Node, names: &Names) -> String {
    let text = node_text(node).unwrap_or_default();
    match is_rich(node) {
        true => markdown(&text, form_of(&node.kind), names),
        false => text,
    }
}

pub(crate) fn markdown(html: &str, form: Form, names: &Names) -> String {
    let name = |src: &str| names.file_at(src).map(|file| file.address.clone());
    gesso_render::to_markdown(html, form, &name)
}

/// Every id in a tree that is not of a block or a file: forms, shared parts.
pub(crate) fn others_in(node: &Node, out: &mut BTreeSet<String>) {
    for name in ["form", "part"] {
        out.extend(
            node.props
                .get(name)
                .and_then(Value::as_str)
                .map(str::to_owned),
        );
    }
    node.children.iter().for_each(|child| others_in(child, out));
}

impl Outline {
    pub(crate) fn of_page(page: &Node, names: &Names, view: View) -> Self {
        let refs = Refs::of(page);
        let mut out = Self::default();
        if view == View::Design && !page.style.is_empty() {
            out.line(0, "", format!("style: {}", styles(page)));
        }
        let looks = parts::variants(&json!({ "props": page.props }));
        if !looks.is_empty() {
            let looks = looks
                .iter()
                .map(|(id, name)| format!("{id} {}", quoted(name)));
            let looks = looks.collect::<Vec<_>>().join(", ");
            out.line(0, "", format!("{}: {looks}", parts::VARIANTS));
        }
        for child in &page.children {
            out.block(child, 0, &refs, names, view);
        }
        out
    }

    pub(crate) fn of_item(item: &Node, fields: &[Field], names: &Names) -> Self {
        let mut out = Self::default();
        for field in fields {
            let value = item.props.get(&field.key).unwrap_or(&Value::Null);
            out.field(field, value, names);
        }
        out
    }

    /// The lines of one block and what is in it.
    pub(crate) fn of_block(node: &Node, refs: &Refs, names: &Names, view: View) -> Vec<String> {
        let mut out = Self::default();
        out.block(node, 0, refs, names, view);
        let lines = out.lines.into_iter();
        lines
            .map(|line| format!("{}{}", "  ".repeat(line.depth), line.text))
            .collect()
    }

    fn line(&mut self, depth: usize, of: &str, text: String) {
        self.lines.push(Line {
            depth,
            of: of.to_owned(),
            text,
        });
    }

    fn block(&mut self, node: &Node, depth: usize, refs: &Refs, names: &Names, view: View) {
        let of = refs.short(&node.id);
        let (mut line, body) = describe(node, names);
        if view == View::Design {
            let props = design_props(node);
            if !props.is_empty() {
                line = format!("{line} {props}");
            }
        }
        self.line(depth, of, format!("[{of}] {line}"));
        for row in body {
            self.line(
                depth + 1,
                of,
                format!("| {}", self::row(&row)).trim_end().to_owned(),
            );
        }
        if view == View::Design && !node.style.is_empty() {
            self.line(depth + 1, of, format!("style: {}", styles(node)));
        }
        for child in &node.children {
            self.block(child, depth + 1, refs, names, view);
        }
    }

    fn field(&mut self, field: &Field, value: &Value, names: &Names) {
        let of = field.key.as_str();
        let ty = field.field_type.as_str();
        if gesso_core::content::value::is_empty(field.field_type, value) {
            let empty = match field.required {
                true => say::EMPTY_REQUIRED,
                false => say::EMPTY,
            };
            return self.line(0, of, format!("[{of}] {ty} {empty}"));
        }
        if field.field_type == FieldType::RichText {
            let text = markdown(value.as_str().unwrap_or_default(), Form::Text, names);
            self.line(0, of, format!("[{of}] {ty}"));
            for row in text.lines() {
                self.line(1, of, format!("| {}", self::row(row)).trim_end().to_owned());
            }
            return;
        }
        let shown = field_value(field.field_type, value, names);
        self.line(0, of, format!("[{of}] {ty} {shown}"));
    }

    /// The lines of one block with everything in it, or all of them.
    fn part(&self, from: usize) -> usize {
        let depth = self.lines[from].depth;
        let of = &self.lines[from].of;
        let after = self.lines[from + 1..]
            .iter()
            .position(|line| line.depth <= depth && line.of != *of);
        after.map_or(self.lines.len(), |after| from + 1 + after)
    }

    /// The text of the outline from `part` on, as much as fits into an answer
    /// that starts with `head`. `part` is a block, or a place to go on from:
    /// see [`More`].
    pub(crate) fn text(
        &self,
        address: &str,
        head: &str,
        part: Option<&str>,
        view: View,
    ) -> Result<String, Refusal> {
        let (from, to) = match part {
            None => (0, self.lines.len()),
            Some(part) => self.place(address, part)?,
        };
        let chars = match view {
            View::Outline => MAX_CHARS,
            View::Design => MAX_DESIGN,
        };
        let (mut chars, mut bytes) = (
            (chars - REST).saturating_sub(head.chars().count()),
            (MAX_BYTES - REST).saturating_sub(head.len()),
        );
        let mut out = head.to_owned();
        let base = self.lines[from..to].iter().map(|line| line.depth).min();
        let base = if part.is_some() { base.unwrap_or(0) } else { 0 };
        for (at, line) in self.lines[from..to].iter().enumerate() {
            let text = format!("\n{}{}", "  ".repeat(line.depth - base), line.text);
            let long = text.chars().count();
            if long > chars || text.len() > bytes {
                // One line that fills an answer by itself is cut there.
                if at == 0 {
                    let room = chars.min(bytes / 4);
                    out.extend(text.chars().take(room));
                    out.push('…');
                }
                let next = from + at.max(1);
                if next < self.lines.len() {
                    out.push_str(&say::more(&format!("{address}#{}", self.name(next))));
                }
                return Ok(out);
            }
            chars -= long;
            bytes -= text.len();
            out.push_str(&text);
        }
        Ok(out)
    }

    /// Where to go on: a block with everything after it, `+` and the number of
    /// its line.
    fn name(&self, at: usize) -> String {
        let of = &self.lines[at].of;
        let first = self.lines.iter().position(|line| line.of == *of);
        match at - first.unwrap_or(at) {
            0 => format!("{of}+"),
            row => format!("{of}+{row}"),
        }
    }

    fn place(&self, address: &str, part: &str) -> Result<(usize, usize), Refusal> {
        let (name, row) = match part.split_once('+') {
            Some((name, row)) => (name, Some(row.trim().parse::<usize>().unwrap_or(0))),
            None => (part, None),
        };
        let wanted = name.trim_matches(['[', ']']).to_lowercase();
        let ends = |of: &str| {
            let of = of.to_lowercase();
            of == wanted || (wanted.len() >= super::names::SHORT && wanted.ends_with(&of))
        };
        let found = self
            .lines
            .iter()
            .position(|line| !line.of.is_empty() && ends(&line.of));
        let Some(first) = found else {
            let names = self.lines.iter().map(|line| line.of.as_str());
            return Err(no_part(address, name, names));
        };
        Ok(match row {
            None => (first, self.part(first)),
            Some(row) => ((first + row).min(self.lines.len() - 1), self.lines.len()),
        })
    }
}

/// Nothing on this page has that name.
pub(crate) fn no_part<'a>(
    address: &str,
    part: &str,
    names: impl Iterator<Item = &'a str>,
) -> Refusal {
    let names: BTreeSet<&str> = names.filter(|name| !name.is_empty()).collect();
    if super::edit::BESIDE.contains(&part) {
        return Refusal::new(Code::RefNotFound, say::no_ref(address, part))
            .next(say::beside(address, part));
    }
    let close = super::address::closest(part, names.into_iter(), 5);
    Refusal::new(Code::RefNotFound, say::no_ref(address, part))
        .allowed(say::closest(&close))
        .next(say::read_again(address))
}

/// The block that a short name on this page stands for.
pub(crate) fn block_id(address: &str, refs: &Refs, part: &str) -> Result<String, Refusal> {
    match refs.find(part) {
        Found::One(id) => Ok(id),
        Found::None => Err(no_part(address, part, refs.names())),
        Found::Several(names) => {
            Err(
                Refusal::new(Code::RefNotFound, say::several_refs(address, part)).allowed(
                    say::closest(&names.iter().map(String::as_str).collect::<Vec<_>>()),
                ),
            )
        }
    }
}

/// What a value of an item looks like on one line.
pub(crate) fn field_value(ty: FieldType, value: &Value, names: &Names) -> String {
    let one = |value: &Value| {
        let text = value.as_str().unwrap_or_default();
        match ty {
            FieldType::Image | FieldType::File | FieldType::Gallery => names.shown(text).to_owned(),
            FieldType::Reference | FieldType::MultiRef => {
                names.item(text).unwrap_or(text).to_owned()
            }
            _ => value.to_string(),
        }
    };
    match value {
        Value::Array(list) if ty != FieldType::Json && ty != FieldType::Repeater => {
            let list: Vec<String> = list.iter().map(one).collect();
            format!("[{}]", list.join(", "))
        }
        Value::Array(_) | Value::Object(_) => value.to_string(),
        value => one(value),
    }
}

/// What a block says and shows, and the rows of its rich text.
pub(crate) fn describe(node: &Node, names: &Names) -> (String, Vec<String>) {
    let text = |name: &str| node.props.get(name).and_then(Value::as_str);
    let flag = |name: &str| node.props.get(name) == Some(&Value::Bool(true));
    let shown = node.binding.as_ref();
    let bound = |part: &str| shown.and_then(|binding| binding.prop(part));
    let mut line = match node.kind.as_str() {
        "heading" => {
            let level = node.props.get("level").and_then(Value::as_u64);
            format!("h{}", level.unwrap_or(1))
        }
        kind => kind.to_owned(),
    };
    let mut body = Vec::new();
    if node.kind == "collection-list" {
        if let Some(binding) = shown {
            line = list(binding);
        }
        return (line, body);
    }
    if node.kind == gesso_core::addons::KIND {
        line.push_str(&super::addon::shown(node, names));
        if let Some(anchor) = text("anchor") {
            line = format!("{line} anchor=#{anchor}");
        }
        return (line, body);
    }
    if node.kind == "part" {
        if let Some((address, name)) = text("part").and_then(|id| names.other(id)) {
            line = format!("{address} {} {}", quoted(name), say::PART);
        }
        line.push_str(&own::shown(node, names));
        return (line, body);
    }
    if let Some(name) = text("icon") {
        line = format!("{line} {name}");
    }
    if let Some((address, name)) = text("form").and_then(|id| names.other(id)) {
        line = format!("{address} {}", quoted(name));
    }
    // What the words are, or where they come from.
    let field = shown.and_then(|binding| binding.field.as_deref());
    let field = field.or_else(|| bound("label"));
    let is_picture = matches!(node.kind.as_str(), "image" | "video" | "audio" | "logo");
    if let (Some(binding), Some(field)) = (shown, field) {
        line = format!("{line} = {}.{field}", binding.collection);
    } else if is_picture {
        match text("src").filter(|src| !src.is_empty()) {
            Some(src) => {
                line = format!("{line} {}", names.shown(src));
                if names.file_at(src).is_some_and(|file| file.waits.is_some()) {
                    line = format!("{line} {}", say::NOT_LOADED);
                }
            }
            None if node.kind != "logo" => line = format!("{line} {}", say::NO_FILE),
            None => {}
        }
    }
    let own = blocks::block(&node.kind).is_some_and(|block| block.text.is_some());
    let words = node_text(node).unwrap_or_default();
    if field.is_none() && (own || !words.is_empty()) {
        if is_rich(node) {
            let words = markdown(&words, form_of(&node.kind), names);
            match words.lines().count() {
                0 => line = format!("{line} \"\""),
                1 => line = format!("{line} | {}", row(&words)),
                _ => body = words.lines().map(str::to_owned).collect(),
            }
        } else if !words.is_empty()
            || !matches!(
                node.kind.as_str(),
                "icon" | "video" | "audio" | "table" | "embed"
            )
        {
            line = format!("{line} {}", quoted(&words));
        }
    }
    match (bound("href"), text("href").filter(|href| !href.is_empty())) {
        (Some(field), _) => line = format!("{line} -> = {field}"),
        (None, Some(href)) => line = format!("{line} -> {}", names.shown(href)),
        (None, None) if matches!(node.kind.as_str(), "button" | "link") => {
            line = format!("{line} {}", say::NO_LINK);
        }
        (None, None) if node.kind == "embed" => {
            if let Some(shows) = text("shows") {
                line = format!("{line} {shows}");
            }
            line = format!("{line} {}", say::NO_ADDRESS);
        }
        _ => {}
    }
    if node.kind == "image" {
        line = match (bound("alt"), text("alt").unwrap_or_default()) {
            (Some(field), _) => format!("{line} alt= {field}"),
            (None, "") if flag("decorative") => format!("{line} {}", say::DECORATION),
            (None, "") if field.is_some() => line,
            (None, "") => format!("{line} alt=\"\" {}", say::NO_ALT),
            (None, alt) => format!("{line} alt={}", quoted(alt)),
        };
    }
    if let Some(poster) = text("poster").filter(|src| !src.is_empty()) {
        line = format!("{line} poster={}", names.shown(poster));
    }
    if let Some(anchor) = text("anchor") {
        line = format!("{line} anchor=#{anchor}");
    }
    if flag("open") {
        line = format!("{line} open");
    }
    if let Some(field) = bound("shown") {
        line = format!("{line} (only with {field})");
    }
    if flag("optional") && words.is_empty() && field.is_none() && text("src").is_none() {
        line = format!("{line} {}", say::WAITS);
    }
    if let Some(shared) = node.props.get(parts::SHARED) {
        if let Some(name) = shared["name"].as_str() {
            line = format!("{line} field={}", quoted(name));
        }
        for (key, says) in [("fixed", say::FIXED), ("hideable", say::HIDEABLE)] {
            if shared[key] == true {
                line = format!("{line} {says}");
            }
        }
    }
    (line, body)
}

/// `list of posts, newest 6 (its blocks repeat for each entry)`.
fn list(binding: &Binding) -> String {
    let mut line = format!("list of {}", binding.collection);
    if let Some(field) = &binding.field {
        line = format!("{line}.{field}");
    }
    if let Some(list) = &binding.list {
        for key in &list.sort {
            let dir = serde_json::to_value(key.dir).unwrap_or_default();
            line = format!(
                "{line}, by {} {}",
                key.field,
                dir.as_str().unwrap_or_default()
            );
        }
        if !list.filter.is_empty() {
            let filters = serde_json::to_string(&list.filter).unwrap_or_default();
            line = format!("{line}, only {filters}");
        }
        for (name, value) in [
            ("at most", list.limit),
            ("after", list.offset),
            ("a page", list.per_page),
        ] {
            if let Some(value) = value {
                line = format!("{line}, {name} {value}");
            }
        }
    }
    if binding.list.as_ref().is_some_and(|list| list.near) {
        line = format!("{line}, next to the entry of the page");
    }
    format!("{line} {}", say::REPEATS)
}

/// The properties that are look and no content.
fn design_props(node: &Node) -> String {
    let shown = |name: &str| {
        let prop = blocks::prop(&node.kind, name);
        let said = |kind| {
            matches!(
                kind,
                PropType::Level
                    | PropType::Anchor
                    | PropType::Part
                    | PropType::Variant
                    | PropType::Addon
            )
        };
        prop.is_some_and(|prop| match name {
            "optional" | "shows" => true,
            "open" => false,
            _ => !prop.content && !said(prop.kind),
        })
    };
    let props = node.props.iter().filter(|(name, _)| shown(name));
    let props: Vec<String> = props
        .filter_map(|(name, value)| match name.as_str() {
            // The rest of it stands in the line already.
            parts::SHARED => value.get("looks").map(|looks| format!("looks={looks}")),
            name => Some(format!("{name}={value}")),
        })
        .collect();
    props.join(" ")
}

fn styles(node: &Node) -> String {
    let styles = node.style.iter().map(|(key, value)| match value {
        Value::String(text) => format!("{key}: {text}"),
        value => format!("{key}: {value}"),
    });
    styles.collect::<Vec<_>>().join("; ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_nobody_sees_is_written_out_and_flags_and_ideographs_stay() {
        let tags: String = "Hi"
            .chars()
            .map(|c| char::from_u32(0xe0000 + c as u32).unwrap())
            .collect();
        let shown = quoted(&format!("Menu{tags}"));
        assert_eq!(shown, "\"Menu\\udb40\\udc48\\udb40\\udc69\"");
        // As JSON has it, so an app reads what is there.
        let read: String = serde_json::from_str(&shown).unwrap();
        assert_eq!(read, format!("Menu{tags}"));
        for flag in FLAGS {
            assert_eq!(seen(format!("Made in {flag}!")), format!("Made in {flag}!"));
            assert!(!has_unseen(flag));
            // Nothing can hide behind one.
            assert!(has_unseen(&format!("{flag}{tags}")));
        }
        assert!(has_unseen(&format!("\u{1f3f4}{tags}\u{e007f}")));
        assert!(!has_unseen("\u{845b}\u{e0100}"));
        assert!(has_unseen("\u{845b}\u{e0100}\u{e0101}"));
        assert!(has_unseen("a\u{e0100}"));
    }
}
