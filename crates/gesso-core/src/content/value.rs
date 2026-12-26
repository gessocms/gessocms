//! What the fields of an item hold: checking, tidying and converting values.
//!
//! A draft may be incomplete. [`check_draft`] refuses only what could not be
//! stored or shown: unknown fields and values of the wrong kind. Everything a
//! published item needs is in [`check_item`], which returns every problem at
//! once. Whether a value is unique, and whether a reference or a file still
//! exists, only the database knows.

use super::field::{Field, FieldType, Spec, SubField};
use super::id::{validate_id, validate_media_id};
use super::ValidationError;
use crate::changes::looks_like_href;
use crate::local::{Parts, PARTS};
use crate::zone::Zone;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::HashSet;

/// Default of a date field that means the moment an item is made.
pub const NOW: &str = "$now";
/// Longest single text, and everything one item holds, in bytes.
pub const MAX_TEXT: usize = 512 * 1024;
pub const MAX_ITEM_BYTES: usize = 1024 * 1024;
/// Most entries of a gallery, a list of references or a repeater.
pub const MAX_ENTRIES: usize = 500;
const MAX_JSON_DEPTH: usize = 16;

pub type Data = Map<String, Value>;

/// One thing that is wrong with an item. `field` is a key, and says where
/// inside it for repeated values: `steps[2].title`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Problem {
    pub field: String,
    /// Stable name for programs: `required`, `type`, `too_long`, …
    pub code: &'static str,
    pub message: String,
}

impl Problem {
    pub fn new(field: impl Into<String>, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            field: field.into(),
            code,
            message: message.into(),
        }
    }
}

/// What a draft cannot hold.
pub fn check_draft(fields: &[Field], data: &Data) -> Vec<Problem> {
    check(fields, data, false)
}

/// Everything that keeps an item from being published.
pub fn check_item(fields: &[Field], data: &Data) -> Vec<Problem> {
    check(fields, data, true)
}

fn check(fields: &[Field], data: &Data, all: bool) -> Vec<Problem> {
    let mut out: Vec<Problem> = data
        .keys()
        .filter(|key| !fields.iter().any(|f| f.key == **key))
        .map(|key| Problem::new(key, "unknown", "There is no such field."))
        .collect();
    for f in fields {
        check_value(&f.spec(), data.get(&f.key), &f.key, all, &mut out);
        // What a location wrote itself. Anything else under this name is free.
        let own = data.get(&f.key).filter(|_| f.key == PARTS);
        let own = own.and_then(|own| Parts::deserialize(own).ok());
        if let Some(Err(message)) = own.map(|own| own.check()) {
            out.push(Problem::new(&f.key, "invalid", message));
        }
    }
    if data.iter().map(|(k, v)| k.len() + weight(v)).sum::<usize>() > MAX_ITEM_BYTES {
        out.push(Problem::new(
            "",
            "too_long",
            "This item is too large. An item can hold 1 MB.",
        ));
    }
    out
}

pub(super) fn default_fits(spec: &Spec<'_>, value: &Value) -> bool {
    let mut out = Vec::new();
    check_value(spec, Some(value), spec.key, true, &mut out);
    out.is_empty()
}

fn check_value(f: &Spec<'_>, value: Option<&Value>, at: &str, all: bool, out: &mut Vec<Problem>) {
    let Some(value) = value.filter(|v| !is_empty(f.field_type, v)) else {
        if all && f.required {
            out.push(Problem::new(at, "required", "This field is required."));
        }
        return;
    };
    if let Some(message) = wrong_kind(f, value) {
        out.push(Problem::new(at, "type", message));
        return;
    }
    if f.field_type == FieldType::Repeater {
        for (i, row) in value.as_array().into_iter().flatten().enumerate() {
            let Some(row) = row.as_object() else { continue };
            let subs = &f.options.fields;
            for key in row.keys().filter(|k| !subs.iter().any(|s| s.key == **k)) {
                let at = format!("{at}[{i}].{key}");
                out.push(Problem::new(at, "unknown", "There is no such field."));
            }
            for sub in subs {
                let at = format!("{at}[{i}].{}", sub.key);
                check_value(&sub.spec(), row.get(&sub.key), &at, all, out);
            }
        }
    }
    if all {
        check_rules(f, value, at, out);
    }
}

/// Whether stored rich text shows something that is no words: a picture, a
/// film, a recording or what another site plays.
fn shows_media(html: &str) -> bool {
    ["<img", "<video", "<audio", "<iframe", "data-embed"]
        .iter()
        .any(|part| html.contains(part))
}

/// Whether `value` says nothing. `false` and 0 are answers.
pub fn is_empty(ty: FieldType, value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(s) if ty == FieldType::RichText => {
            !shows_media(s) && !s.contains("<hr") && plain_text(s).trim().is_empty()
        }
        Value::String(s) if ty != FieldType::Json => s.trim().is_empty(),
        Value::Array(a) if ty != FieldType::Json => a.is_empty(),
        _ => false,
    }
}

/// Why a value cannot be stored in this kind of field.
fn wrong_kind(f: &Spec<'_>, value: &Value) -> Option<&'static str> {
    use FieldType as T;
    let text = value.as_str();
    let ok = |fine: bool, message: &'static str| (!fine).then_some(message);
    let entries = |each: &dyn Fn(&Value) -> bool, message: &'static str| match value.as_array() {
        Some(list) if list.len() > MAX_ENTRIES => Some("This list is too long."),
        Some(list) if list.iter().all(each) => None,
        _ => Some(message),
    };
    match f.field_type {
        T::Text | T::LongText | T::RichText | T::Url | T::Email | T::Color => match text {
            Some(s) if s.len() > MAX_TEXT => Some("This text is too long. A text can hold 512 KB."),
            Some(_) => None,
            None => Some("This has to be text."),
        },
        T::Number => ok(
            value.as_f64().is_some_and(f64::is_finite),
            "This has to be a number.",
        ),
        T::Bool => ok(value.is_boolean(), "This has to be true or false."),
        T::Date => ok(
            text.is_some_and(is_date),
            "This has to be a date like 2026-12-31.",
        ),
        T::DateTime => ok(
            text.is_some_and(|s| to_utc(s).is_some()),
            "This has to be a date and time like 2026-12-31T09:30:00Z.",
        ),
        T::Select if f.options.multiple => {
            entries(&Value::is_string, "This has to be a list of choices.")
        }
        T::Select => ok(text.is_some(), "This has to be one choice."),
        T::Image | T::File => ok(
            text.is_some_and(|s| validate_media_id(s).is_ok()),
            "This has to be a file from the media library.",
        ),
        T::Gallery => entries(
            &|v| v.as_str().is_some_and(|s| validate_media_id(s).is_ok()),
            "This has to be a list of files from the media library.",
        ),
        T::Reference => ok(
            text.is_some_and(|s| validate_id(s).is_ok()),
            "This has to be the id of an item.",
        ),
        T::MultiRef => entries(
            &|v| v.as_str().is_some_and(|s| validate_id(s).is_ok()),
            "This has to be a list of item ids.",
        ),
        T::Repeater => entries(&Value::is_object, "This has to be a list of rows."),
        T::Json => ok(
            depth_within(value, MAX_JSON_DEPTH) && weight(value) <= MAX_TEXT,
            "This value is too large or too deeply nested.",
        ),
    }
}

fn check_rules(f: &Spec<'_>, value: &Value, at: &str, out: &mut Vec<Problem>) {
    use FieldType as T;
    let o = f.options;
    let mut add = |code, message: String| out.push(Problem::new(at, code, message));
    let text = value.as_str().unwrap_or_default();
    match f.field_type {
        T::Url if !looks_like_href(text) => add(
            "format",
            "This has to be an address like https://example.com or /about/.".into(),
        ),
        T::Email if !is_email(text) => add(
            "format",
            "This has to be an email address like name@example.com.".into(),
        ),
        T::Color if !is_color(text) => {
            add("format", "This has to be a color like #1a2b3c.".into());
        }
        T::Select => {
            let picked = value
                .as_array()
                .map_or(std::slice::from_ref(value), Vec::as_slice);
            let known = |v: &Value| {
                o.options
                    .iter()
                    .any(|c| Some(c.value.as_str()) == v.as_str())
            };
            for v in picked.iter().filter(|v| !known(v)) {
                let v = v.as_str().unwrap_or_default();
                add("choice", format!("\"{v}\" is not one of the choices."));
            }
        }
        _ => {}
    }
    if let Some(p) = &o.pattern {
        if pattern(p).is_some_and(|re| !re.is_match(text)) {
            add("pattern", "This does not have the expected form.".into());
        }
    }
    let (min, max) = (o.min.as_ref(), o.max.as_ref());
    if min.is_none() && max.is_none() {
        return;
    }
    let (size, unit, codes) = match f.field_type {
        T::Number => (
            value.as_f64().unwrap_or_default(),
            "",
            ("too_small", "too_large"),
        ),
        T::RichText => (
            count(plain_text(text).trim()),
            " characters",
            ("too_short", "too_long"),
        ),
        T::Text | T::LongText => (count(text), " characters", ("too_short", "too_long")),
        T::Select if !o.multiple => return,
        _ => {
            let n = value.as_array().map_or(0, Vec::len) as f64;
            (n, " entries", ("too_few", "too_many"))
        }
    };
    if let Some(min) = min.filter(|m| m.as_f64().is_some_and(|m| size < m)) {
        add(codes.0, format!("This has to be at least {min}{unit}."));
    }
    if let Some(max) = max.filter(|m| m.as_f64().is_some_and(|m| size > m)) {
        add(codes.1, format!("This has to be at most {max}{unit}."));
    }
}

fn count(s: &str) -> f64 {
    s.chars().count() as f64
}

/// Compiled so that it has to match the whole text. Linear time, and bounded
/// in size.
pub(super) fn pattern(raw: &str) -> Option<regex::Regex> {
    regex::RegexBuilder::new(&format!("^(?:{raw})$"))
        .size_limit(256 * 1024)
        .build()
        .ok()
}

/// Bring values into the form they are stored in: nothing for empty ones, one
/// spelling for a time, no reference twice.
pub fn tidy(fields: &[Field], data: &mut Data) {
    for f in fields {
        tidy_value(&f.spec(), data);
    }
}

fn tidy_value(f: &Spec<'_>, data: &mut Data) {
    use FieldType as T;
    let Some(value) = data.get_mut(f.key) else {
        return;
    };
    // What a person typed stays as it is, also when it is only a space.
    let keeps_blank = f.field_type.is_text() || f.field_type == T::RichText;
    if value.is_null() || (is_empty(f.field_type, value) && !(keeps_blank && value.is_string())) {
        data.remove(f.key);
        return;
    }
    match f.field_type {
        T::DateTime => {
            if let Some(utc) = value.as_str().and_then(to_utc) {
                *value = utc.into();
            }
        }
        T::MultiRef | T::Select => {
            if let Some(list) = value.as_array_mut() {
                let mut seen = HashSet::new();
                list.retain(|v| v.as_str().is_none_or(|s| seen.insert(s.to_owned())));
            }
        }
        T::Repeater => {
            for row in value.as_array_mut().into_iter().flatten() {
                if let Some(row) = row.as_object_mut() {
                    for sub in &f.options.fields {
                        tidy_value(&sub.spec(), row);
                    }
                }
            }
        }
        _ => {}
    }
}

/// Values of a new item for the fields it leaves out, made at `now` in
/// milliseconds. "Today" is the day it is in `zone`.
pub fn defaults(fields: &[Field], data: &mut Data, now: i64, zone: &Zone) {
    for f in fields {
        let Some(default) = f.options.default.as_ref() else {
            continue;
        };
        if data.contains_key(&f.key) {
            continue;
        }
        let value = match (default.as_str(), f.field_type) {
            (Some(NOW), FieldType::Date) => json!(zone.local_ms(now)[..10]),
            (Some(NOW), FieldType::DateTime) => json!(utc_from_ms(now)),
            _ => default.clone(),
        };
        data.insert(f.key.clone(), value);
    }
}

/// A pointer from an item to another item or to a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link<'a> {
    /// Where it is, as in [`Problem::field`].
    pub field: String,
    /// Collection it has to point into, when the field says so.
    pub collection: Option<&'a str>,
    pub id: &'a str,
}

/// Every reference in `data`, those inside repeaters included.
pub fn references<'a>(fields: &'a [Field], data: &'a Data) -> Vec<Link<'a>> {
    links(fields, data, FieldType::refers)
}

/// Every image and file in `data`. Those inside rich text are not listed.
pub fn files<'a>(fields: &'a [Field], data: &'a Data) -> Vec<Link<'a>> {
    links(fields, data, |ty| {
        matches!(ty, FieldType::Image | FieldType::Gallery | FieldType::File)
    })
}

/// The part of [`files`] that has to be an image.
pub fn images<'a>(fields: &'a [Field], data: &'a Data) -> Vec<Link<'a>> {
    links(fields, data, |ty| {
        matches!(ty, FieldType::Image | FieldType::Gallery)
    })
}

fn links<'a>(fields: &'a [Field], data: &'a Data, wanted: fn(FieldType) -> bool) -> Vec<Link<'a>> {
    fn visit<'a>(
        f: &Spec<'a>,
        data: &'a Data,
        at: &str,
        wanted: fn(FieldType) -> bool,
        out: &mut Vec<Link<'a>>,
    ) {
        let Some(value) = data.get(f.key) else { return };
        let list = value.as_array();
        if f.field_type == FieldType::Repeater {
            for (i, row) in list.into_iter().flatten().enumerate() {
                for sub in &f.options.fields {
                    if let Some(row) = row.as_object() {
                        visit(
                            &sub.spec(),
                            row,
                            &format!("{at}[{i}].{}", sub.key),
                            wanted,
                            out,
                        );
                    }
                }
            }
        } else if wanted(f.field_type) {
            let mut add = |field: String, id: &'a Value| {
                if let Some(id) = id.as_str() {
                    out.push(Link {
                        field,
                        collection: f.options.collection.as_deref(),
                        id,
                    });
                }
            };
            match list {
                Some(list) => {
                    for (i, id) in list.iter().enumerate() {
                        add(format!("{at}[{i}]"), id);
                    }
                }
                None => add(at.to_owned(), value),
            }
        }
    }
    let mut out = Vec::new();
    for f in fields {
        visit(&f.spec(), data, &f.key, wanted, &mut out);
    }
    out
}

/// Take every reference to `id` out of `data`. True when there was one.
pub fn detach(fields: &[Field], data: &mut Data, id: &str) -> bool {
    fn visit(f: &Spec<'_>, data: &mut Data, id: &str) -> bool {
        let hit = match data.get_mut(f.key) {
            Some(Value::Array(rows)) if f.field_type == FieldType::Repeater => rows
                .iter_mut()
                .filter_map(Value::as_object_mut)
                .fold(false, |hit, row| {
                    f.options
                        .fields
                        .iter()
                        .fold(hit, |hit, sub| visit(&sub.spec(), row, id) || hit)
                }),
            Some(Value::Array(list)) if f.field_type.refers() => {
                let before = list.len();
                list.retain(|v| v.as_str() != Some(id));
                list.len() != before
            }
            Some(Value::String(s)) if f.field_type.refers() && s == id => {
                data.remove(f.key);
                return true;
            }
            _ => false,
        };
        if data.get(f.key).is_some_and(|v| v == &json!([])) {
            data.remove(f.key);
        }
        hit
    }
    fields.iter().filter(|f| visit(&f.spec(), data, id)).count() > 0
}

/// What an item is called: the text of its title field, else its slug.
pub fn item_title(title_field: Option<&str>, data: &Data, slug: &str) -> String {
    title_field
        .and_then(|key| data.get(key)?.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(slug)
        .to_owned()
}

/// Types a field can become. Anything else would lose every value.
pub fn conversions(from: FieldType) -> &'static [FieldType] {
    use FieldType as T;
    match from {
        T::Text => &[
            T::LongText,
            T::RichText,
            T::Number,
            T::Date,
            T::DateTime,
            T::Select,
            T::Url,
            T::Email,
            T::Color,
        ],
        T::LongText => &[T::Text, T::RichText],
        T::RichText => &[T::LongText, T::Text],
        T::Number => &[T::Text],
        T::Date => &[T::DateTime, T::Text],
        T::DateTime => &[T::Date, T::Text],
        T::Bool => &[T::Text],
        T::Select => &[T::Text],
        T::Image => &[T::Gallery, T::File],
        T::Gallery => &[T::Image],
        T::File => &[],
        T::Url | T::Email | T::Color => &[T::Text],
        T::Reference => &[T::MultiRef],
        T::MultiRef => &[T::Reference],
        T::Repeater => &[T::Json],
        T::Json => &[],
    }
}

/// A converted value, and whether something of the old one is gone.
#[derive(Debug, Clone, PartialEq)]
pub struct Converted {
    pub value: Option<Value>,
    pub lost: bool,
}

/// Whether values of `from` have to go through [`convert`] to fit `to`.
pub fn reshapes(from: &Field, to: &Field) -> bool {
    let shape = |f: &Field| {
        let subs = f.options.fields.iter();
        let subs: Vec<_> = subs
            .map(|s| (s.key.clone(), s.field_type, s.options.multiple))
            .collect();
        (f.field_type, f.options.multiple, subs)
    };
    shape(from) != shape(to) || moved(&from.spec(), &to.spec())
}

/// A reference that has to point into another collection now.
fn moved(from: &Spec<'_>, to: &Spec<'_>) -> bool {
    let (old, new) = (&from.options.collection, &to.options.collection);
    old.is_some() && new.is_some() && old != new
}

/// `value` of a field that becomes `to`. Only for pairs in [`conversions`],
/// and for the same type with other options. A day begins at midnight in `zone`.
pub fn convert(from: &Field, to: &Field, value: &Value, zone: &Zone) -> Converted {
    convert_spec(&from.spec(), &to.spec(), value, zone)
}

fn convert_spec(from: &Spec<'_>, to: &Spec<'_>, value: &Value, zone: &Zone) -> Converted {
    use FieldType as T;
    let kept = |value: Value| Converted {
        value: Some(value),
        lost: false,
    };
    let gone = Converted {
        value: None,
        lost: true,
    };
    if is_empty(from.field_type, value) {
        return Converted {
            value: None,
            lost: false,
        };
    }
    let text = value.as_str().unwrap_or_default();
    let trimmed = text.trim();
    let first = || {
        let list = value.as_array().map_or(&[][..], Vec::as_slice);
        Converted {
            value: list.first().cloned(),
            lost: list.len() > 1,
        }
    };
    if moved(from, to) {
        return gone;
    }
    match (from.field_type, to.field_type) {
        (T::Repeater, T::Repeater) => {
            let mut lost = false;
            let mut rows = value.clone();
            for row in rows.as_array_mut().into_iter().flatten() {
                let Some(row) = row.as_object_mut() else {
                    continue;
                };
                for old in &from.options.fields {
                    let Some(value) = row.remove(&old.key) else {
                        continue;
                    };
                    let next = to.options.fields.iter().find(|s| s.key == old.key);
                    let same = |s: &&SubField| {
                        s.field_type == old.field_type
                            || conversions(old.field_type).contains(&s.field_type)
                    };
                    let next = match next.filter(same) {
                        Some(new) => convert_spec(&old.spec(), &new.spec(), &value, zone),
                        None => Converted {
                            lost: !is_empty(old.field_type, &value),
                            value: None,
                        },
                    };
                    lost |= next.lost;
                    if let Some(value) = next.value {
                        row.insert(old.key.clone(), value);
                    }
                }
            }
            Converted {
                value: Some(rows),
                lost,
            }
        }
        (T::Select, T::Select) => match (from.options.multiple, to.options.multiple) {
            (false, true) => kept(json!([value])),
            (true, false) => first(),
            _ => kept(value.clone()),
        },
        (T::Text | T::LongText, T::RichText) => kept(paragraphs(text).into()),
        (T::LongText, T::Text) => {
            kept(text.split_whitespace().collect::<Vec<_>>().join(" ").into())
        }
        (T::RichText, T::Text | T::LongText) => {
            let plain = plain_text(text);
            let lines = plain.lines().map(str::trim).filter(|l| !l.is_empty());
            let glue = if to.field_type == T::Text {
                " "
            } else {
                "\n\n"
            };
            Converted {
                value: Some(lines.collect::<Vec<_>>().join(glue).into()),
                lost: shows_media(text) || text.contains("<a "),
            }
        }
        (T::Text, T::Number) => match trimmed.parse::<f64>() {
            Ok(n) if n.is_finite() => {
                let whole = trimmed.parse::<i64>().map(Value::from);
                kept(whole.unwrap_or_else(|_| json!(n)))
            }
            _ => gone,
        },
        (T::Text, T::Date) if is_date(trimmed) => kept(trimmed.into()),
        (T::Text | T::DateTime, T::DateTime) => to_utc(trimmed).map_or(gone, |t| kept(t.into())),
        (T::Text, T::Url) if looks_like_href(trimmed) => kept(trimmed.into()),
        (T::Text, T::Email) if is_email(trimmed) => kept(trimmed.into()),
        (T::Text, T::Color) if is_color(trimmed) => kept(trimmed.into()),
        (T::Text, T::Select) => match to.options.options.iter().find(|c| {
            c.value == trimmed || (!c.label.is_empty() && c.label.eq_ignore_ascii_case(trimmed))
        }) {
            Some(c) if to.options.multiple => kept(json!([c.value])),
            Some(c) => kept(c.value.clone().into()),
            None => gone,
        },
        (T::Text, T::Date | T::Url | T::Email | T::Color) => gone,
        (T::Number | T::Bool, T::Text) => kept(value.to_string().into()),
        (T::Date, T::DateTime) => match zone.moment(text) {
            Some(ms) => kept(utc_from_ms(ms).into()),
            None => gone,
        },
        (T::DateTime, T::Date) => match zone.local(text) {
            Some(local) => Converted {
                value: Some(local[..10].into()),
                lost: !local.ends_with("T00:00:00"),
            },
            None => gone,
        },
        (T::Select, T::Text) => {
            let label = |v: &Value| {
                let v = v.as_str().unwrap_or_default();
                let known = from.options.options.iter().find(|c| c.value == v);
                known
                    .map(|c| &c.label)
                    .filter(|l| !l.is_empty())
                    .map_or(v, |l| l)
                    .to_owned()
            };
            match value.as_array() {
                Some(list) => kept(list.iter().map(label).collect::<Vec<_>>().join(", ").into()),
                None => kept(label(value).into()),
            }
        }
        (T::Image, T::Gallery) | (T::Reference, T::MultiRef) => kept(json!([value])),
        (T::Gallery, T::Image) | (T::MultiRef, T::Reference) => first(),
        _ => kept(value.clone()),
    }
}

fn paragraphs(text: &str) -> String {
    let mut out = String::new();
    for block in text.replace("\r\n", "\n").split("\n\n") {
        let block = block.trim();
        if block.is_empty() {
            continue;
        }
        let block = block.replace('&', "&amp;").replace('<', "&lt;");
        let block = block.replace('>', "&gt;").replace('\n', "<br>");
        out.push_str(&format!("<p>{block}</p>"));
    }
    out
}

/// The words of stored rich text, one line for each block. Good enough to
/// count and search; `gesso_render::rich_text_plain` reads like a page does.
pub fn plain_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        let Some(end) = rest[at..].find('>') else {
            rest = "";
            break;
        };
        let tag = rest[at + 1..at + end].trim_start_matches('/');
        let name = tag.split([' ', '/', '\n']).next().unwrap_or_default();
        let inline = [
            "strong", "em", "s", "u", "code", "a", "mark", "sub", "sup", "span", "b", "i",
        ];
        if !inline.contains(&name) && !out.ends_with('\n') {
            out.push('\n');
        }
        rest = &rest[at + end + 1..];
    }
    out.push_str(rest);
    if !out.contains('&') {
        return out;
    }
    [
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&#39;", "'"),
        ("&nbsp;", " "),
        ("&amp;", "&"),
    ]
    .iter()
    .fold(out, |s, (from, to)| s.replace(from, to))
}

pub fn is_date(s: &str) -> bool {
    let b = s.as_bytes();
    let digits = |r: std::ops::Range<usize>| b[r].iter().all(u8::is_ascii_digit);
    if b.len() != 10
        || b[4] != b'-'
        || b[7] != b'-'
        || !(digits(0..4) && digits(5..7) && digits(8..10))
    {
        return false;
    }
    let n = |r: std::ops::Range<usize>| s[r].parse::<u32>().unwrap_or(0);
    let (year, month, day) = (n(0..4), n(5..7), n(8..10));
    let leap = (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400);
    let last = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => 0,
    };
    (1..=last).contains(&day)
}

/// `2026-12-31T10:30:00+01:00` as `2026-12-31T09:30:00Z`. Seconds may be left
/// out and fractions are dropped; a time without a zone is not a moment.
pub fn to_utc(s: &str) -> Option<String> {
    ms_from_utc(s).map(utc_from_ms)
}

/// Unix milliseconds of a time that [`to_utc`] can read, to the second.
pub fn ms_from_utc(s: &str) -> Option<i64> {
    let (date, time) = (s.get(..10)?, s.get(10..)?);
    if !is_date(date) || !time.is_ascii() {
        return None;
    }
    let time = time.strip_prefix(['T', 't', ' '])?;
    let (clock, offset) = match time.strip_suffix(['Z', 'z']) {
        Some(clock) => (clock, 0),
        None => {
            let at = time.rfind(['+', '-'])?;
            let (clock, zone) = time.split_at(at);
            let (h, m) = zone[1..].split_once(':')?;
            let minutes = two(h, 23)? * 60 + two(m, 59)?;
            (
                clock,
                if zone.starts_with('-') {
                    -minutes
                } else {
                    minutes
                },
            )
        }
    };
    let clock = match clock.split_once('.') {
        Some((clock, f)) if !f.is_empty() && f.bytes().all(|b| b.is_ascii_digit()) => clock,
        Some(_) => return None,
        None => clock,
    };
    let mut parts = clock.split(':');
    let (hour, minute) = (two(parts.next()?, 23)?, two(parts.next()?, 59)?);
    let second = parts.next().map_or(Some(0), |s| two(s, 59))?;
    if parts.next().is_some() {
        return None;
    }
    let n = |r: std::ops::Range<usize>| date[r].parse::<i64>().ok();
    let days = days_from_civil(n(0..4)?, n(5..7)?, n(8..10)?);
    let total = days * 86_400 + (hour * 60 + minute - offset) * 60 + second;
    let (y, ..) = civil_from_days(total.div_euclid(86_400));
    (0..=9999).contains(&y).then_some(total * 1000)
}

fn two(s: &str, max: i64) -> Option<i64> {
    let ok = s.len() == 2 && s.bytes().all(|b| b.is_ascii_digit());
    s.parse().ok().filter(|n| ok && *n <= max)
}

// Howard Hinnant's algorithms for the proleptic Gregorian calendar.
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

pub fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (
        yoe + era * 400 + i64::from(m <= 2),
        m,
        doy - (153 * mp + 2) / 5 + 1,
    )
}

/// Unix milliseconds as `2026-12-31T09:30:00Z`.
pub fn utc_from_ms(ms: i64) -> String {
    let seconds = ms.div_euclid(1000);
    let (y, m, d) = civil_from_days(seconds.div_euclid(86_400));
    let t = seconds.rem_euclid(86_400);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        t / 3600,
        t / 60 % 60,
        t % 60
    )
}

fn is_email(s: &str) -> bool {
    let Some((name, domain)) = s.rsplit_once('@') else {
        return false;
    };
    s.len() <= 254
        && !name.is_empty()
        && !s
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || "<>(),;:\"\\".contains(c))
        && !name.contains('@')
        && domain.split('.').count() > 1
        && domain
            .split('.')
            .all(|l| !l.is_empty() && !l.starts_with('-') && !l.ends_with('-'))
}

fn is_color(s: &str) -> bool {
    s.strip_prefix('#').is_some_and(|hex| {
        matches!(hex.len(), 3 | 4 | 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit())
    })
}

/// About how many bytes a value takes as JSON.
pub fn weight(v: &Value) -> usize {
    match v {
        Value::Null | Value::Bool(_) => 1,
        Value::Number(_) => 8,
        Value::String(s) => s.len(),
        Value::Array(a) => a.iter().map(weight).sum::<usize>() + 1,
        Value::Object(o) => o.iter().map(|(k, v)| k.len() + weight(v)).sum::<usize>() + 1,
    }
}

fn depth_within(v: &Value, left: usize) -> bool {
    match v {
        Value::Array(a) => left > 0 && a.iter().all(|v| depth_within(v, left - 1)),
        Value::Object(o) => left > 0 && o.values().all(|v| depth_within(v, left - 1)),
        _ => true,
    }
}

/// First problem of a complete item as an error, for callers that write one
/// at a time.
pub fn validate_item_data(data: &Data, fields: &[Field]) -> Result<(), ValidationError> {
    let problems = check_item(fields, data);
    if problems.is_empty() {
        Ok(())
    } else {
        Err(ValidationError::Item(problems))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::new_id;

    fn field(key: &str, field_type: FieldType, required: bool, options: Value) -> Field {
        Field {
            id: new_id(),
            collection_id: new_id(),
            name: key.into(),
            key: key.into(),
            field_type,
            required,
            position: 0,
            help: String::new(),
            options: serde_json::from_value(options).unwrap(),
        }
    }

    fn map(v: Value) -> Data {
        v.as_object().unwrap().clone()
    }

    fn codes(problems: &[Problem]) -> Vec<(&str, &str)> {
        problems
            .iter()
            .map(|p| (p.field.as_str(), p.code))
            .collect()
    }

    fn recipe() -> Vec<Field> {
        use FieldType as T;
        vec![
            field(
                "title",
                T::Text,
                true,
                json!({ "min": 3, "max": 5, "pattern": "[A-Z].*" }),
            ),
            field("body", T::RichText, true, json!({})),
            field("serves", T::Number, false, json!({ "min": 1, "max": 12 })),
            field("mail", T::Email, false, json!({})),
            field("site", T::Url, false, json!({})),
            field("tint", T::Color, false, json!({})),
            field(
                "kind",
                T::Select,
                false,
                json!({ "options": [{ "value": "a" }, { "value": "b" }], "multiple": true }),
            ),
            field("photos", T::Gallery, false, json!({ "min": 2 })),
            field(
                "tags",
                T::MultiRef,
                false,
                json!({ "collection": "tags", "max": 1 }),
            ),
            field(
                "steps",
                T::Repeater,
                false,
                json!({ "fields": [
                    { "key": "what", "name": "What", "type": "text", "required": true },
                    { "key": "by", "name": "By", "type": "ref", "options": { "collection": "people" } }
                ] }),
            ),
        ]
    }

    #[test]
    fn a_day_begins_at_midnight_of_its_own_zone() {
        let brazil = Zone::named("America/Sao_Paulo").unwrap();
        // 22:26 on the 23rd there.
        let now = ms_from_utc("2025-12-24T01:26:00Z").unwrap();
        let day = field("day", FieldType::Date, false, json!({ "default": NOW }));
        let mut data = Data::new();
        defaults(&[day], &mut data, now, &brazil);
        assert_eq!(data["day"], "2025-12-23");

        let (date, moment) = (
            field("f", FieldType::Date, false, json!({})),
            field("f", FieldType::DateTime, false, json!({})),
        );
        let got = convert(&date, &moment, &json!("2025-12-23"), &brazil);
        assert_eq!(got.value, Some(json!("2025-12-23T03:00:00Z")));
        let back = convert(&moment, &date, &got.value.unwrap(), &brazil);
        assert_eq!((back.value, back.lost), (Some(json!("2025-12-23")), false));
        let late = json!("2025-12-24T01:26:00Z");
        let day = convert(&moment, &date, &late, &brazil);
        assert_eq!((day.value, day.lost), (Some(json!("2025-12-23")), true));
    }

    #[test]
    fn a_draft_refuses_only_wrong_kinds_of_values() {
        let data = map(json!({
            "title": "x", "serves": 99, "mail": "nope", "site": "nope", "tint": "nope",
            "kind": ["z"], "steps": [{}]
        }));
        assert_eq!(check_draft(&recipe(), &data), []);
        let data = map(json!({
            "title": 1, "serves": "2", "kind": "a", "photos": ["x"], "tags": ["x"],
            "steps": [{ "what": 1, "more": 1 }, 2], "gone": true
        }));
        assert_eq!(
            codes(&check_draft(&recipe(), &data)),
            [
                ("gone", "unknown"),
                ("title", "type"),
                ("serves", "type"),
                ("kind", "type"),
                ("photos", "type"),
                ("tags", "type"),
                ("steps", "type"),
            ]
        );
        let data = map(json!({ "steps": [{ "what": 1, "more": 1 }] }));
        assert_eq!(
            codes(&check_draft(&recipe(), &data)),
            [("steps[0].more", "unknown"), ("steps[0].what", "type")]
        );
    }

    #[test]
    fn publishing_names_every_problem_at_once() {
        let (media, id) = ("ab".repeat(32), new_id());
        let data = map(json!({
            "title": "title too long", "body": "<p> <br></p>", "serves": 0, "mail": "a@b", "site": "nope",
            "tint": "red", "kind": ["a", "z"], "photos": [media], "tags": [id, new_id()],
            "steps": [{ "what": " " }]
        }));
        assert_eq!(
            codes(&check_item(&recipe(), &data)),
            [
                ("title", "pattern"),
                ("title", "too_long"),
                ("body", "required"),
                ("serves", "too_small"),
                ("mail", "format"),
                ("site", "format"),
                ("tint", "format"),
                ("kind", "choice"),
                ("photos", "too_few"),
                ("tags", "too_many"),
                ("steps[0].what", "required"),
            ]
        );
        let data = map(json!({
            "title": "Tea", "body": "<img src=\"/media/x\">", "serves": 12, "mail": "a.b+c@mail.example.com",
            "site": "/about/", "tint": "#a1b2c3", "kind": ["a"], "photos": [media, media],
            "tags": [id], "steps": [{ "what": "Mix", "by": id }]
        }));
        assert_eq!(check_item(&recipe(), &data), []);
    }

    #[test]
    fn dates_and_times_are_real_ones() {
        for ok in ["2026-12-31", "2024-02-29", "2000-02-29", "0001-01-01"] {
            assert!(is_date(ok), "{ok}");
        }
        for bad in [
            "2026-02-30",
            "2025-02-29",
            "1900-02-29",
            "2026-13-01",
            "2026-00-10",
            "2026-1-1",
            "2026-12-31 ",
        ] {
            assert!(!is_date(bad), "{bad}");
        }
        for (raw, utc) in [
            ("2026-12-31T09:30:00Z", "2026-12-31T09:30:00Z"),
            ("2026-12-31T23:30+01:00", "2026-12-31T22:30:00Z"),
            ("2026-12-31 23:30:05.123-02:30", "2027-01-01T02:00:05Z"),
            ("2024-02-28T23:59:59-00:01", "2024-02-29T00:00:59Z"),
        ] {
            assert_eq!(to_utc(raw).as_deref(), Some(utc), "{raw}");
        }
        for bad in [
            "2026-12-31",
            "2026-12-31T09:30",
            "2026-12-31T24:00Z",
            "2026-12-31T9:30Z",
            "2026-02-30T00:00Z",
            "2026-12-31T00:00:00+0100",
            "2026-12-31Té:00Z",
        ] {
            assert_eq!(to_utc(bad), None, "{bad}");
        }
        assert_eq!(utc_from_ms(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc_from_ms(1_798_709_400_999), "2026-12-31T09:30:00Z");
        for days in [-719_468, -1, 0, 59, 11_016, 20_453, 2_932_896] {
            let (y, m, d) = civil_from_days(days);
            assert_eq!(days_from_civil(y, m, d), days);
        }
    }

    #[test]
    fn values_are_stored_in_one_form() {
        use FieldType as T;
        let fields = [
            field("at", T::DateTime, false, json!({})),
            field("day", T::Date, false, json!({ "default": "$now" })),
            field("tags", T::MultiRef, false, json!({})),
            field("photos", T::Gallery, false, json!({})),
            field("note", T::Text, false, json!({ "default": "Hello" })),
            field("raw", T::Json, false, json!({})),
        ];
        let id = new_id();
        let mut data = map(json!({
            "at": "2026-01-01T02:00+02:00", "tags": [id, id], "photos": [], "note": "", "raw": []
        }));
        defaults(&fields, &mut data, 1_778_051_289_000, &Zone::default());
        tidy(&fields, &mut data);
        assert_eq!(
            Value::Object(data),
            json!({ "at": "2026-01-01T00:00:00Z", "day": "2026-05-06", "tags": [id], "note": "", "raw": [] })
        );
        let mut data = Data::new();
        defaults(&fields, &mut data, 1_778_051_289_000, &Zone::default());
        assert_eq!(data["note"], "Hello");
    }

    #[test]
    fn references_are_found_and_taken_out_everywhere() {
        let fields = recipe();
        let (a, b) = (new_id(), new_id());
        let mut data = map(json!({
            "tags": [a, b], "steps": [{ "what": "Mix", "by": a }, { "what": "Bake", "by": b }]
        }));
        let found: Vec<_> = references(&fields, &data)
            .into_iter()
            .map(|l| (l.field, l.collection.unwrap().to_owned(), l.id == a))
            .collect();
        let at = |f: &str, c: &str, first| (f.to_owned(), c.to_owned(), first);
        assert_eq!(
            found,
            [
                at("tags[0]", "tags", true),
                at("tags[1]", "tags", false),
                at("steps[0].by", "people", true),
                at("steps[1].by", "people", false)
            ]
        );
        assert!(detach(&fields, &mut data, &a));
        assert!(!detach(&fields, &mut data, &a));
        assert_eq!(data["tags"], json!([b]));
        assert_eq!(data["steps"][0], json!({ "what": "Mix" }));
        assert!(detach(&fields, &mut data, &b));
        assert!(!data.contains_key("tags"));
    }

    #[test]
    fn types_change_without_losing_what_can_be_kept() {
        use FieldType as T;
        let select = json!({ "options": [{ "value": "a", "label": "Apple" }, { "value": "b" }] });
        let many = json!({ "options": [{ "value": "a", "label": "Apple" }, { "value": "b" }], "multiple": true });
        for (from, to, old, new, lost) in [
            (
                (T::Text, json!({})),
                (T::RichText, json!({})),
                json!("a < b\nc\n\nd"),
                json!("<p>a &lt; b<br>c</p><p>d</p>"),
                false,
            ),
            (
                (T::LongText, json!({})),
                (T::Text, json!({})),
                json!("a\n b"),
                json!("a b"),
                false,
            ),
            (
                (T::RichText, json!({})),
                (T::Text, json!({})),
                json!("<h2>A &amp; B</h2><p>c <strong>d</strong></p>"),
                json!("A & B c d"),
                false,
            ),
            (
                (T::RichText, json!({})),
                (T::LongText, json!({})),
                json!("<p>a</p><p>b<img src=\"x\"></p>"),
                json!("a\n\nb"),
                true,
            ),
            (
                (T::RichText, json!({})),
                (T::LongText, json!({})),
                json!("<figure><video src=\"x\" controls></video></figure>"),
                json!(""),
                true,
            ),
            (
                (T::RichText, json!({})),
                (T::Text, json!({})),
                json!("<p>a</p><figure><audio src=\"x\" controls></audio></figure>"),
                json!("a"),
                true,
            ),
            (
                (T::Text, json!({})),
                (T::Number, json!({})),
                json!(" 12 "),
                json!(12),
                false,
            ),
            (
                (T::Text, json!({})),
                (T::Number, json!({})),
                json!("1.5"),
                json!(1.5),
                false,
            ),
            (
                (T::Text, json!({})),
                (T::Number, json!({})),
                json!("NaN"),
                Value::Null,
                true,
            ),
            (
                (T::Text, json!({})),
                (T::Date, json!({})),
                json!("soon"),
                Value::Null,
                true,
            ),
            (
                (T::Text, json!({})),
                (T::Select, select.clone()),
                json!("apple"),
                json!("a"),
                false,
            ),
            (
                (T::Text, json!({})),
                (T::Select, many.clone()),
                json!("b"),
                json!(["b"]),
                false,
            ),
            (
                (T::Select, many.clone()),
                (T::Text, json!({})),
                json!(["a", "b"]),
                json!("Apple, b"),
                false,
            ),
            (
                (T::Select, many),
                (T::Select, select),
                json!(["a", "b"]),
                json!("a"),
                true,
            ),
            (
                (T::Number, json!({})),
                (T::Text, json!({})),
                json!(1.5),
                json!("1.5"),
                false,
            ),
            (
                (T::Date, json!({})),
                (T::DateTime, json!({})),
                json!("2026-01-02"),
                json!("2026-01-02T00:00:00Z"),
                false,
            ),
            (
                (T::DateTime, json!({})),
                (T::Date, json!({})),
                json!("2026-01-02T03:00:00Z"),
                json!("2026-01-02"),
                true,
            ),
            (
                (T::Gallery, json!({})),
                (T::Image, json!({})),
                json!(["x", "y"]),
                json!("x"),
                true,
            ),
            (
                (T::Reference, json!({})),
                (T::MultiRef, json!({})),
                json!("x"),
                json!(["x"]),
                false,
            ),
            (
                (T::Text, json!({})),
                (T::Number, json!({})),
                json!(" "),
                Value::Null,
                false,
            ),
        ] {
            let same = from.0 == to.0;
            assert!(
                same || conversions(from.0).contains(&to.0),
                "{from:?} {to:?}"
            );
            let got = convert(
                &field("f", from.0, false, from.1),
                &field("f", to.0, false, to.1),
                &old,
                &Zone::default(),
            );
            assert_eq!(got.value.unwrap_or_default(), new, "{old}");
            assert_eq!(got.lost, lost, "{old}");
        }
    }

    #[test]
    fn rows_and_references_follow_a_change_of_their_field() {
        let steps = |fields: Value| {
            field(
                "steps",
                FieldType::Repeater,
                false,
                json!({ "fields": fields }),
            )
        };
        let sub = |key: &str, ty: &str| json!({ "key": key, "name": key, "type": ty });
        let from = steps(json!([
            sub("what", "text"),
            sub("mins", "text"),
            sub("tip", "text")
        ]));
        let to = steps(json!([sub("what", "text"), sub("mins", "number")]));
        assert!(reshapes(&from, &to) && !reshapes(&from, &from));
        let rows = json!([{ "what": "Stir", "mins": "5" }]);
        let done = convert(&from, &to, &rows, &Zone::default());
        assert_eq!(done.value, Some(json!([{ "what": "Stir", "mins": 5 }])));
        assert!(!done.lost);
        let rows = json!([{ "what": "Stir", "tip": "Slowly" }]);
        assert!(convert(&from, &to, &rows, &Zone::default()).lost);

        let refers = |to: &str| {
            field(
                "by",
                FieldType::Reference,
                false,
                json!({ "collection": to }),
            )
        };
        let id = json!(new_id());
        let moved = convert(&refers("people"), &refers("teams"), &id, &Zone::default());
        assert_eq!((moved.value, moved.lost), (None, true));
    }
}
