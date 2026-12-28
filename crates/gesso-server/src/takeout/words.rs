//! Pages and items as Markdown, with their settings in front.
//!
//! The settings are YAML whose values are JSON, which every reader of YAML
//! knows. What a page has beside words, links and files is only in the JSON; a
//! comment says so where it stood.

use super::read::Names;
use gesso_core::changes::Node;
use gesso_core::content::value::Data;
use gesso_core::content::{Field, FieldOptions, FieldType};
use gesso_render::{to_open_markdown, Form};
use serde_json::{Map, Value};
use std::fmt::Write as _;

/// Names that YAML reads as something else than text.
const TAKEN: [&str; 11] = [
    "y", "n", "yes", "no", "on", "off", "true", "false", "null", "nan", "inf",
];

/// The settings in front of a text.
#[derive(Default)]
pub(super) struct Front(Vec<(String, Value)>);

impl Front {
    pub fn has(&self, key: &str) -> bool {
        self.0.iter().any(|(known, _)| known == key)
    }

    pub fn put(&mut self, key: &str, value: impl Into<Value>) {
        self.0.push((key.to_owned(), value.into()));
    }

    /// Unless there is one of that name, or nothing to say.
    pub fn offer(&mut self, key: &str, value: impl Into<Value>) {
        let value = value.into();
        if !self.has(key) && !value.is_null() {
            self.put(key, value);
        }
    }

    /// What only Gesso knows, below one name of its own.
    pub fn own(&mut self, own: Map<String, Value>) {
        let mut name = String::from("gesso");
        while self.has(&name) {
            name.push('_');
        }
        self.put(&name, own);
    }

    /// The whole file.
    pub fn before(&self, body: &str) -> Vec<u8> {
        let mut out = String::from("---\n");
        for (key, value) in &self.0 {
            let plain = key.starts_with(|c: char| c.is_ascii_alphabetic())
                && (key.chars()).all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
                && !TAKEN.contains(&key.to_ascii_lowercase().as_str());
            let _ = match plain {
                true => writeln!(out, "{key}: {value}"),
                false => writeln!(out, "{}: {value}", Value::from(key.as_str())),
            };
        }
        out.push_str("---\n");
        let body = body.trim_matches('\n');
        if !body.is_empty() {
            out.push('\n');
            out.push_str(body);
            out.push('\n');
        }
        out.into_bytes()
    }
}

/// Writes for one file in the ZIP.
pub(super) struct Writer<'a> {
    names: &'a Names,
    /// From the folder of the file to the root of the ZIP: `../../`.
    up: String,
}

impl<'a> Writer<'a> {
    /// For the file `name`.
    pub fn at(name: &str, names: &'a Names) -> Self {
        Self {
            names,
            up: "../".repeat(name.matches('/').count()),
        }
    }

    /// Where the file of a library address is, seen from here.
    fn file_at(&self, address: &str) -> Option<String> {
        let name = address.strip_prefix("/media/")?;
        let id = name.get(..64)?;
        let place = address.find('#').map_or("", |at| &address[at..]);
        Some(format!("{}{place}", self.file(id)?))
    }

    fn file(&self, id: &str) -> Option<String> {
        Some(format!("{}{}", self.up, self.names.files.get(id)?))
    }

    fn rich(&self, html: &str, form: Form) -> String {
        to_open_markdown(html, form, &|src| self.file_at(src))
    }

    // ------------------------------------------------------------- an item

    /// Puts every field into `front`, but the first long text with formats:
    /// that is the body. Gives its key and the text.
    pub fn item(
        &self,
        fields: &[Field],
        data: &Data,
        front: &mut Front,
    ) -> (Option<String>, String) {
        let mut body = (None, String::new());
        for field in fields {
            let Some(value) = data.get(&field.key) else {
                continue;
            };
            if field.field_type == FieldType::RichText && body.0.is_none() {
                if let Some(html) = value.as_str() {
                    body = (Some(field.key.clone()), self.rich(html, Form::Text));
                    continue;
                }
            }
            let value = self.value(field.field_type, &field.options, value);
            front.put(&field.key, value);
        }
        // Left over from a field that was deleted.
        for (key, value) in data {
            if !fields.iter().any(|field| field.key == *key) {
                front.offer(key, value.clone());
            }
        }
        body
    }

    fn value(&self, kind: FieldType, options: &FieldOptions, value: &Value) -> Value {
        let one = |value: &Value, find: &dyn Fn(&str) -> Option<String>| {
            let found = value.as_str().and_then(find);
            found.map_or_else(|| value.clone(), Value::from)
        };
        let each = |find: &dyn Fn(&str) -> Option<String>| match value.as_array() {
            Some(list) => list.iter().map(|value| one(value, find)).collect(),
            None => one(value, find),
        };
        match kind {
            FieldType::RichText => match value.as_str() {
                Some(html) => self.rich(html, Form::Text).into(),
                None => value.clone(),
            },
            FieldType::Image | FieldType::File | FieldType::Gallery => each(&|id| self.file(id)),
            FieldType::Reference | FieldType::MultiRef => {
                each(&|id| self.names.items.get(id).cloned())
            }
            FieldType::Repeater => {
                let row = |row: &Value| match row.as_object() {
                    Some(row) => row
                        .iter()
                        .map(|(key, value)| {
                            let sub = options.fields.iter().find(|sub| sub.key == *key);
                            let value = match sub {
                                Some(sub) => self.value(sub.field_type, &sub.options, value),
                                None => value.clone(),
                            };
                            (key.clone(), value)
                        })
                        .collect::<Map<_, _>>()
                        .into(),
                    None => row.clone(),
                };
                match value.as_array() {
                    Some(rows) => rows.iter().map(row).collect(),
                    None => value.clone(),
                }
            }
            _ => value.clone(),
        }
    }

    // -------------------------------------------------------------- a page

    pub fn page(&self, root: &Node) -> String {
        let mut out = Vec::new();
        self.children(root, &mut out);
        out.join("\n\n")
    }

    fn children(&self, node: &Node, out: &mut Vec<String>) {
        for child in &node.children {
            self.block(child, out);
        }
    }

    fn inside(&self, node: &Node) -> String {
        let mut out = Vec::new();
        self.children(node, &mut out);
        out.join("\n\n")
    }

    fn block(&self, node: &Node, out: &mut Vec<String>) {
        let prop = |key: &str| {
            let text = node.props.get(key).and_then(Value::as_str);
            text.map(str::trim).filter(|text| !text.is_empty())
        };
        let mut say = |text: String| {
            if !text.is_empty() {
                out.push(text);
            }
        };
        match node.kind.as_str() {
            "heading" => {
                let level = node.props.get("level").and_then(Value::as_u64);
                let level = level.unwrap_or(2).clamp(1, 6) as usize;
                let line = self.line(node);
                if !line.is_empty() {
                    say(format!("{} {line}", "#".repeat(level)));
                }
            }
            "text" => say(self.rich(&words(node), Form::Text)),
            "button" | "link" | "icon" => say(self.link(&self.line(node), prop("href"))),
            "image" | "logo" => {
                if let Some(src) = prop("src") {
                    say(self.picture(prop("alt").unwrap_or_default(), src));
                }
            }
            "video" | "audio" => {
                if let Some(poster) = prop("poster") {
                    say(self.picture("", poster));
                }
                say(self.link(&self.line(node), prop("src")));
            }
            "embed" => say(self.link(&self.line(node), prop("href"))),
            "code" => {
                let code = gesso_core::changes::node_text(node).unwrap_or_default();
                if !code.is_empty() {
                    say(fenced(&code));
                }
            }
            "divider" => say("---".into()),
            "accordion" => {
                let line = self.line(node);
                if !line.is_empty() {
                    say(format!("### {line}"));
                }
                self.children(node, out);
            }
            "quote" => say(indented(&self.inside(node), "> ", "> ")),
            "list" => {
                let numbers = prop("marks") == Some("numbers");
                let mut lines = Vec::new();
                for (at, child) in node.children.iter().enumerate() {
                    let mut one = Vec::new();
                    self.block(child, &mut one);
                    let mark = match numbers {
                        true => format!("{}. ", at + 1),
                        false => "- ".into(),
                    };
                    let rest = " ".repeat(mark.len());
                    let one = one.join("\n\n");
                    if !one.is_empty() {
                        lines.push(indented(&one, &mark, &rest));
                    }
                }
                say(lines.join("\n"));
            }
            "table" => {
                let title = self.line(node);
                if !title.is_empty() {
                    say(format!("**{title}**"));
                }
                say(self.table(node));
            }
            "form" => {
                let title = prop("form").and_then(|id| self.names.forms.get(id));
                say(note("Form", title.map_or("", String::as_str)));
            }
            "part" => {
                let part = prop("part").and_then(|id| self.names.parts.get(id));
                let part = part.map(|name| format!("{}{name}", self.up));
                say(note("Shared part", part.as_deref().unwrap_or_default()));
                // What this page says differently in it.
                let own = node.props.get("own").and_then(Value::as_object);
                for own in own.into_iter().flat_map(|own| own.values()) {
                    let own = |key: &str| own.get(key).and_then(Value::as_str).unwrap_or_default();
                    let text = self.rich(&escaped(own("text")), Form::Text);
                    let (alt, src) = (own("alt"), own("src"));
                    if !src.is_empty() {
                        say(self.picture(alt, src));
                    } else {
                        say(self.link(&text, Some(own("href")).filter(|href| !href.is_empty())));
                        say(self.rich(&escaped(alt), Form::Text));
                    }
                }
            }
            // What is in it is the pattern for each item, not words of the page.
            "collection-list" => {
                let of = node.binding.as_ref().map(|to| to.collection.as_str());
                say(note("List of", of.unwrap_or_default()));
            }
            "addon" => say(note(
                "Block of an add-on",
                prop("block").unwrap_or_default(),
            )),
            _ => {
                say(self.rich(&words(node), Form::Text));
                self.children(node, out);
            }
        }
    }

    fn line(&self, node: &Node) -> String {
        self.rich(&words(node), Form::Line)
    }

    fn link(&self, text: &str, href: Option<&str>) -> String {
        let Some(href) = href else {
            return text.to_owned();
        };
        let href = self.file_at(href).unwrap_or_else(|| href.to_owned());
        let text = match text.is_empty() {
            true => plain(&href),
            false => text.to_owned(),
        };
        format!("[{text}]({})", address(&href))
    }

    fn picture(&self, alt: &str, src: &str) -> String {
        let src = self.file_at(src).unwrap_or_else(|| src.to_owned());
        let alt = alt.split_whitespace().collect::<Vec<_>>().join(" ");
        format!("![{}]({})", plain(&alt), address(&src))
    }

    fn table(&self, node: &Node) -> String {
        let row = |row: &Node| -> Vec<String> {
            let cell = |cell: &Node| {
                let mut out = Vec::new();
                self.block(cell, &mut out);
                let text = out.join("\n").replace('|', "\\|");
                text.lines()
                    .map(|line| line.trim_end_matches('\\'))
                    .filter(|line| !line.is_empty())
                    .collect::<Vec<_>>()
                    .join("<br>")
            };
            row.children.iter().map(cell).collect()
        };
        let mut rows: Vec<Vec<String>> = node.children.iter().map(row).collect();
        let wide = rows.iter().map(Vec::len).max().unwrap_or(0);
        if wide == 0 {
            return String::new();
        }
        if node.props.get("head") != Some(&Value::Bool(true)) {
            rows.insert(0, Vec::new());
        }
        let mut out = String::new();
        for (at, mut row) in rows.into_iter().enumerate() {
            row.resize(wide, String::new());
            let _ = writeln!(out, "| {} |", row.join(" | "));
            if at == 0 {
                let _ = writeln!(out, "|{}", " --- |".repeat(wide));
            }
        }
        out.trim_end().to_owned()
    }
}

/// The words of a block as HTML.
fn words(node: &Node) -> String {
    let text = gesso_core::changes::node_text(node).unwrap_or_default();
    match node.props.get("rich") {
        Some(Value::Bool(true)) => text,
        _ => escaped(&text),
    }
}

fn escaped(text: &str) -> String {
    text.trim()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('\n', "<br>")
}

/// Words between brackets.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '\\' | '[' | ']' | '*' | '_' | '`' | '<') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn address(href: &str) -> String {
    let odd = |c: char| c.is_whitespace() || matches!(c, '(' | ')' | '<' | '>');
    match href.is_empty() || href.contains(odd) {
        true => format!("<{}>", href.replace(['<', '>', '\n'], "")),
        false => href.to_owned(),
    }
}

/// `<!-- Form: Contact -->`. Two lines after each other would end it.
fn note(what: &str, name: &str) -> String {
    let name = name.replace("--", "- -").replace(['<', '>', '\n'], " ");
    format!("<!-- {what}: {} -->", name.trim())
}

fn fenced(code: &str) -> String {
    let mut fence = String::from("```");
    while code.contains(&fence) {
        fence.push('`');
    }
    format!("{fence}\n{}\n{fence}", code.trim_end_matches('\n'))
}

fn indented(text: &str, first: &str, rest: &str) -> String {
    let mut out = String::new();
    for (at, line) in text.lines().enumerate() {
        let before = if at == 0 { first } else { rest };
        if at > 0 {
            out.push('\n');
        }
        out.push_str(if line.is_empty() {
            before.trim_end()
        } else {
            before
        });
        out.push_str(line);
    }
    out
}
