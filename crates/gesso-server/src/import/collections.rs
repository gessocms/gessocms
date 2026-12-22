//! CSV and JSON collection files from the export.

use super::report::{Warning, Warnings};
use super::zip::Archive;
use gesso_core::content::{
    new_id, validate_field_key, validate_item_data, validate_slug, Collection, Field, FieldType,
    Item, ItemStatus, MAX_NAME_LEN, MAX_SLUG_LEN,
};
use serde::de::{Deserializer, IgnoredAny, SeqAccess, Visitor};
use serde::Deserialize;
use serde_json::{Map, Value};
use std::collections::HashSet;
use std::fmt;

pub const MAX_ROWS: usize = 5_000;
pub const MAX_COLUMNS: usize = 50;
pub const MAX_ITEMS: usize = 10_000;
pub const MAX_CELL_BYTES: usize = 8_192;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CollectionError {
    DuplicateItem {
        path: String,
        row: usize,
        slug: String,
    },
    DuplicateField {
        path: String,
        key: String,
    },
}

impl CollectionError {
    pub fn message(&self) -> String {
        match self {
            Self::DuplicateItem { path, row, slug } => {
                format!("{path}: row {row}: duplicate item slug {slug}")
            }
            Self::DuplicateField { path, key } => {
                format!("{path}: duplicate field key {key}")
            }
        }
    }
}

pub struct MappedCollection {
    pub collection: Collection,
    pub fields: Vec<Field>,
    pub items: Vec<Item>,
}

pub fn from_archive(
    archive: &Archive,
    site_id: &str,
    warnings: &mut Warnings,
) -> Result<Vec<MappedCollection>, CollectionError> {
    let mut out = Vec::new();
    let mut remaining = MAX_ITEMS;
    let mut hit_total_cap = false;
    for (path, bytes) in archive.iter() {
        if remaining == 0 {
            hit_total_cap = true;
            break;
        }
        if path.ends_with(".csv") {
            match std::str::from_utf8(bytes) {
                Ok(text) => match from_csv(text, path, site_id, remaining, warnings)? {
                    Some(c) => {
                        remaining = remaining.saturating_sub(c.items.len());
                        out.push(c);
                    }
                    None => warnings.push(Warning::collection(path, "could not map csv")),
                },
                Err(_) => warnings.push(Warning::collection(path, "not utf-8")),
            }
        } else if path.ends_with(".json")
            && (path.contains("collection") || path.starts_with("data/"))
        {
            match std::str::from_utf8(bytes) {
                Ok(text) => match from_json(text, path, site_id, remaining, warnings)? {
                    Some(c) => {
                        remaining = remaining.saturating_sub(c.items.len());
                        out.push(c);
                    }
                    None => warnings.push(Warning::collection(path, "could not map json")),
                },
                Err(_) => warnings.push(Warning::collection(path, "not utf-8")),
            }
        }
    }
    if hit_total_cap {
        warnings.push(Warning::collection(
            "",
            format!("truncated to {MAX_ITEMS} items across collections"),
        ));
    }
    let mut used = HashSet::new();
    for mapped in &mut out {
        mapped.collection.slug = unique_slug(&mapped.collection.slug, &mut used);
    }
    Ok(out)
}

fn from_csv(
    text: &str,
    path: &str,
    site_id: &str,
    row_budget: usize,
    warnings: &mut Warnings,
) -> Result<Option<MappedCollection>, CollectionError> {
    let max_rows = row_budget.min(MAX_ROWS);
    let parsed = parse_csv(text, max_rows);
    if parsed.truncated_columns {
        warnings.push(Warning::collection(
            path,
            format!("truncated to {MAX_COLUMNS} columns"),
        ));
    }
    if parsed.truncated_rows {
        warnings.push(Warning::collection(
            path,
            format!("truncated to {max_rows} rows"),
        ));
    }
    let headers = parsed.headers;
    let rows = parsed.rows;
    if headers.is_empty() {
        return Ok(None);
    }
    let mut keys = Vec::new();
    let mut cols = Vec::new();
    let mut seen_keys = HashSet::new();
    for (i, h) in headers.iter().enumerate() {
        let key = field_key(h);
        if validate_field_key(&key).is_err() {
            warnings.push(Warning::collection(
                path,
                format!("invalid column name {h}"),
            ));
            return Ok(None);
        }
        if !seen_keys.insert(key.clone()) {
            return Err(CollectionError::DuplicateField {
                path: path.to_owned(),
                key,
            });
        }
        keys.push(key);
        cols.push(i);
    }
    if keys.is_empty() {
        return Ok(None);
    }
    let slug = slug_from_path(path);
    let name = name_from_path(path);
    let collection = Collection {
        id: new_id(),
        site_id: site_id.into(),
        name,
        slug,
        ..Collection::default()
    };
    if collection.validate().is_err() {
        return Ok(None);
    }
    let fields: Vec<Field> = keys
        .iter()
        .enumerate()
        .map(|(i, key)| Field {
            id: new_id(),
            collection_id: collection.id.clone(),
            name: headers.get(cols[i]).cloned().unwrap_or_else(|| key.clone()),
            key: key.clone(),
            field_type: FieldType::Text,
            required: i == 0,
            position: i as i64,
            ..Field::default()
        })
        .collect();
    let mut items = Vec::new();
    let mut used_slugs = HashSet::new();
    for (n, row) in rows.iter().enumerate() {
        let mut data = Map::new();
        for (i, key) in keys.iter().enumerate() {
            if let Some(val) = row.get(cols[i]) {
                if !val.is_empty() {
                    data.insert(key.clone(), Value::String(val.clone()));
                }
            }
        }
        if validate_item_data(&data, &fields).is_err() {
            warnings.push(Warning::collection(path, format!("row {n}: skipped")));
            continue;
        }
        let base = item_slug(&data, &keys, n);
        if !used_slugs.insert(base.clone()) {
            return Err(CollectionError::DuplicateItem {
                path: path.to_owned(),
                row: n + 2,
                slug: base,
            });
        }
        let item = Item {
            id: new_id(),
            collection_id: collection.id.clone(),
            slug: base,
            data,
            status: ItemStatus::Published,
            updated_at: 0,
            ..Item::default()
        };
        if item.validate(&fields).is_err() {
            warnings.push(Warning::collection(path, format!("row {n}: skipped")));
            continue;
        }
        items.push(item);
    }
    Ok(Some(MappedCollection {
        collection,
        fields,
        items,
    }))
}

fn from_json(
    text: &str,
    path: &str,
    site_id: &str,
    row_budget: usize,
    warnings: &mut Warnings,
) -> Result<Option<MappedCollection>, CollectionError> {
    let max_rows = row_budget.min(MAX_ROWS);
    let (name, slug, capped) = match peek_json(text) {
        Some('[') => {
            let Ok(capped) = serde_json::from_str::<CappedArray>(text) else {
                return Ok(None);
            };
            (name_from_path(path), slug_from_path(path), capped)
        }
        Some('{') => {
            let Ok(file) = serde_json::from_str::<CollectionObject>(text) else {
                return Ok(None);
            };
            let Some(capped) = file.items else {
                return Ok(None);
            };
            let name = file
                .name
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "Collection".into());
            let slug = file
                .slug
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| slug_from_path(path));
            (name, slug, capped)
        }
        _ => return Ok(None),
    };
    let mut rows = capped.items;
    if rows.is_empty() {
        return Ok(None);
    }
    let truncated_rows = capped.truncated || rows.len() > max_rows;
    if rows.len() > max_rows {
        rows.truncate(max_rows);
    }
    if truncated_rows {
        warnings.push(Warning::collection(
            path,
            format!("truncated to {max_rows} rows"),
        ));
    }
    let mut keys: Vec<String> = Vec::new();
    let mut seen_keys = HashSet::new();
    for row in &rows {
        let Some(obj) = row.as_object() else {
            continue;
        };
        let mut row_keys = HashSet::new();
        for k in obj.keys() {
            let key = field_key(k);
            if validate_field_key(&key).is_err() {
                continue;
            }
            if !row_keys.insert(key.clone()) {
                return Err(CollectionError::DuplicateField {
                    path: path.to_owned(),
                    key,
                });
            }
            if !seen_keys.insert(key.clone()) {
                continue;
            }
            if keys.len() >= MAX_COLUMNS {
                warnings.push(Warning::collection(
                    path,
                    format!("truncated to {MAX_COLUMNS} columns"),
                ));
                break;
            }
            keys.push(key);
        }
        if keys.len() >= MAX_COLUMNS {
            break;
        }
    }
    if keys.is_empty() {
        warnings.push(Warning::collection(path, "no fields"));
        return Ok(None);
    }
    let collection = Collection {
        id: new_id(),
        site_id: site_id.into(),
        name: clip_name(&name),
        slug,
        ..Collection::default()
    };
    if collection.validate().is_err() {
        return Ok(None);
    }
    let fields: Vec<Field> = keys
        .iter()
        .enumerate()
        .map(|(i, key)| Field {
            id: new_id(),
            collection_id: collection.id.clone(),
            name: key.clone(),
            key: key.clone(),
            field_type: FieldType::Text,
            required: i == 0,
            position: i as i64,
            ..Field::default()
        })
        .collect();
    let key_set: HashSet<&str> = keys.iter().map(String::as_str).collect();
    let mut items = Vec::new();
    let mut used_slugs = HashSet::new();
    for (n, row) in rows.iter().enumerate() {
        let Some(obj) = row.as_object() else {
            warnings.push(Warning::collection(path, format!("row {n}: skipped")));
            continue;
        };
        let mut data = Map::new();
        for (k, v) in obj {
            let key = field_key(k);
            if !key_set.contains(key.as_str()) {
                continue;
            }
            match v {
                Value::String(s) => {
                    data.insert(key, Value::String(clip_cell(s)));
                }
                Value::Number(_) | Value::Bool(_) => {
                    data.insert(key, Value::String(clip_cell(&v.to_string())));
                }
                _ => {}
            }
        }
        let base = obj
            .get("slug")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .filter(|s| validate_slug(s, false).is_ok())
            .unwrap_or_else(|| item_slug(&data, &keys, n));
        if !used_slugs.insert(base.clone()) {
            return Err(CollectionError::DuplicateItem {
                path: path.to_owned(),
                row: n + 1,
                slug: base,
            });
        }
        let item = Item {
            id: new_id(),
            collection_id: collection.id.clone(),
            slug: base,
            data,
            status: ItemStatus::Published,
            updated_at: 0,
            ..Item::default()
        };
        if item.validate(&fields).is_err() {
            warnings.push(Warning::collection(path, format!("row {n}: skipped")));
            continue;
        }
        items.push(item);
    }
    Ok(Some(MappedCollection {
        collection,
        fields,
        items,
    }))
}

struct ParsedCsv {
    headers: Vec<String>,
    rows: Vec<Vec<String>>,
    truncated_rows: bool,
    truncated_columns: bool,
}

fn parse_csv(text: &str, max_rows: usize) -> ParsedCsv {
    let mut headers = Vec::new();
    let mut rows = Vec::new();
    let mut truncated_rows = false;
    let mut truncated_columns = false;
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        let row = csv_line(line, &mut truncated_columns);
        if headers.is_empty() {
            headers = row;
            continue;
        }
        if rows.len() >= max_rows {
            truncated_rows = true;
            break;
        }
        rows.push(row);
    }
    ParsedCsv {
        headers,
        rows,
        truncated_rows,
        truncated_columns,
    }
}

fn csv_line(line: &str, truncated_columns: &mut bool) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = line.chars().peekable();
    let mut quoted = false;
    while let Some(c) = chars.next() {
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    push_cell_char(&mut cur, '"');
                } else {
                    quoted = false;
                }
            } else {
                push_cell_char(&mut cur, c);
            }
        } else if c == '"' {
            quoted = true;
        } else if c == ',' {
            if out.len() < MAX_COLUMNS {
                out.push(cur.trim().to_owned());
            } else {
                *truncated_columns = true;
            }
            cur.clear();
        } else {
            push_cell_char(&mut cur, c);
        }
    }
    if out.len() < MAX_COLUMNS {
        out.push(cur.trim().to_owned());
    } else if !cur.is_empty() {
        *truncated_columns = true;
    }
    if out.len() > MAX_COLUMNS {
        *truncated_columns = true;
        out.truncate(MAX_COLUMNS);
    }
    out
}

fn push_cell_char(cur: &mut String, c: char) {
    if cur.len() < MAX_CELL_BYTES {
        cur.push(c);
    }
}

fn clip_cell(s: &str) -> String {
    if s.len() <= MAX_CELL_BYTES {
        s.to_owned()
    } else {
        let end = s
            .char_indices()
            .map(|(i, c)| i + c.len_utf8())
            .take_while(|end| *end <= MAX_CELL_BYTES)
            .last()
            .unwrap_or(0);
        s[..end].to_owned()
    }
}

fn peek_json(text: &str) -> Option<char> {
    text.chars().find(|c| !c.is_whitespace())
}

struct CappedArray {
    items: Vec<Value>,
    truncated: bool,
}

impl<'de> Deserialize<'de> for CappedArray {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct CappedVisitor;
        impl<'de> Visitor<'de> for CappedVisitor {
            type Value = CappedArray;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("array")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<CappedArray, A::Error> {
                let mut items = Vec::new();
                let mut truncated = false;
                while let Some(next) = seq.next_element::<Value>()? {
                    if items.len() >= MAX_ROWS {
                        truncated = true;
                        while seq.next_element::<IgnoredAny>()?.is_some() {}
                        break;
                    }
                    items.push(next);
                }
                Ok(CappedArray { items, truncated })
            }
        }
        deserializer.deserialize_seq(CappedVisitor)
    }
}

#[derive(Deserialize)]
struct CollectionObject {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    slug: Option<String>,
    #[serde(default)]
    items: Option<CappedArray>,
}

fn field_key(raw: &str) -> String {
    let mut out = String::new();
    for c in raw.chars() {
        let c = c.to_ascii_lowercase();
        if c.is_ascii_alphanumeric() {
            if out.is_empty() && c.is_ascii_digit() {
                continue;
            }
            out.push(c);
        } else if (c == '_' || c == '-' || c.is_whitespace())
            && !out.is_empty()
            && !out.ends_with('_')
        {
            out.push('_');
        }
        if out.len() >= 64 {
            break;
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    if out.is_empty() {
        "field".into()
    } else {
        out
    }
}

fn slug_from_path(path: &str) -> String {
    let stem = path
        .rsplit('/')
        .next()
        .unwrap_or(path)
        .rsplit_once('.')
        .map(|(s, _)| s)
        .unwrap_or(path);
    let s = slugify(stem);
    if s.is_empty() {
        "collection".into()
    } else {
        s
    }
}

fn name_from_path(path: &str) -> String {
    let stem = path
        .rsplit('/')
        .next()
        .unwrap_or("collection")
        .rsplit_once('.')
        .map(|(s, _)| s)
        .unwrap_or("collection");
    clip_name(stem)
}

fn clip_name(name: &str) -> String {
    let t = name.trim();
    if t.is_empty() {
        "Collection".into()
    } else {
        t.chars().take(MAX_NAME_LEN).collect()
    }
}

pub fn slugify(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        let c = c.to_ascii_lowercase();
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if matches!(c, ' ' | '-' | '_') && !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
        if out.len() >= MAX_SLUG_LEN {
            break;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

fn unique_slug(base: &str, used: &mut HashSet<String>) -> String {
    let base = if base.is_empty() { "item" } else { base };
    if used.insert(base.to_owned()) {
        return base.to_owned();
    }
    for n in 2u32.. {
        let suffix = format!("-{n}");
        let keep = MAX_SLUG_LEN.saturating_sub(suffix.len());
        let mut s: String = base.chars().take(keep).collect();
        s.push_str(&suffix);
        if used.insert(s.clone()) {
            return s;
        }
    }
    base.to_owned()
}

fn item_slug(data: &Map<String, Value>, keys: &[String], n: usize) -> String {
    for key in ["slug", "title", "name"] {
        if let Some(Value::String(s)) = data.get(key) {
            let slug = slugify(s);
            if validate_slug(&slug, false).is_ok() {
                return slug;
            }
        }
    }
    if let Some(key) = keys.first() {
        if let Some(Value::String(s)) = data.get(key) {
            let slug = slugify(s);
            if validate_slug(&slug, false).is_ok() {
                return slug;
            }
        }
    }
    format!("item-{n}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_maps_rows_and_fields() {
        let mut w = Warnings::default();
        let site = new_id();
        let mapped = from_csv(
            "slug,title,body\nhello,Hello,First post\n",
            "posts.csv",
            &site,
            MAX_ITEMS,
            &mut w,
        )
        .unwrap()
        .unwrap();
        assert_eq!(mapped.collection.slug, "posts");
        assert_eq!(mapped.fields.len(), 3);
        assert_eq!(mapped.items.len(), 1);
        assert_eq!(mapped.items[0].slug, "hello");
        assert!(w.iter().next().is_none());
    }

    #[test]
    fn duplicate_item_slugs_are_rejected_with_path_and_row() {
        let mut w = Warnings::default();
        let err = match from_csv(
            "title\nHello\nHello\n",
            "posts.csv",
            &new_id(),
            MAX_ITEMS,
            &mut w,
        ) {
            Err(e) => e,
            Ok(_) => panic!("expected duplicate item slug"),
        };
        let msg = err.message();
        assert!(msg.contains("posts.csv"), "{msg}");
        assert!(msg.contains("row 3"), "{msg}");
        assert!(msg.contains("hello"), "{msg}");
    }

    #[test]
    fn duplicate_field_keys_are_rejected_with_path() {
        let mut w = Warnings::default();
        let err = match from_csv("Name,name\na,b\n", "t.csv", &new_id(), MAX_ITEMS, &mut w) {
            Err(e) => e,
            Ok(_) => panic!("expected duplicate field key"),
        };
        let msg = err.message();
        assert!(msg.contains("t.csv"), "{msg}");
        assert!(msg.contains("name"), "{msg}");
    }

    #[test]
    fn rows_and_columns_are_capped() {
        let mut headers = String::from("a");
        for i in 1..80 {
            headers.push_str(&format!(",c{i}"));
        }
        let mut body = headers;
        body.push('\n');
        for i in 0..20 {
            body.push_str(&format!("v{i}\n"));
        }
        let mut w = Warnings::default();
        let mapped = from_csv(&body, "wide.csv", &new_id(), MAX_ITEMS, &mut w)
            .unwrap()
            .unwrap();
        assert!(mapped.fields.len() <= MAX_COLUMNS);
        assert!(w.iter().any(|x| x.detail.contains("columns")));
    }

    #[test]
    fn extra_rows_are_truncated() {
        let mut body = String::from("title\n");
        for i in 0..(MAX_ROWS + 3) {
            body.push_str(&format!("row{i}\n"));
        }
        let mut w = Warnings::default();
        let mapped = from_csv(&body, "big.csv", &new_id(), MAX_ITEMS, &mut w)
            .unwrap()
            .unwrap();
        assert_eq!(mapped.items.len(), MAX_ROWS);
        assert!(w.iter().any(|x| x.detail.contains("rows")));
    }

    #[test]
    fn csv_quoted_comma() {
        let mut truncated = false;
        let row = csv_line(r#"a,"b, c",d"#, &mut truncated);
        assert_eq!(row, ["a", "b, c", "d"]);
        assert!(!truncated);
    }

    #[test]
    fn csv_caps_rows_while_streaming() {
        let mut body = String::from("title\n");
        for i in 0..100_000 {
            body.push_str(&format!("row{i}\n"));
        }
        let mut w = Warnings::default();
        let started = std::time::Instant::now();
        let mapped = from_csv(&body, "huge.csv", &new_id(), MAX_ITEMS, &mut w)
            .unwrap()
            .unwrap();
        assert_eq!(mapped.items.len(), MAX_ROWS);
        assert!(w.iter().any(|x| x.detail.contains("rows")));
        assert!(
            started.elapsed() < std::time::Duration::from_secs(2),
            "streaming 100k csv rows took {:?}",
            started.elapsed()
        );
    }

    #[test]
    fn json_caps_rows_without_cloning_the_array() {
        let mut body = String::from("[");
        for i in 0..20_000 {
            if i > 0 {
                body.push(',');
            }
            body.push_str(&format!(r#"{{"title":"n{i}"}}"#));
        }
        body.push(']');
        let mut w = Warnings::default();
        let mapped = from_json(&body, "data/items.json", &new_id(), MAX_ITEMS, &mut w)
            .unwrap()
            .unwrap();
        assert_eq!(mapped.items.len(), MAX_ROWS);
        assert!(w.iter().any(|x| x.detail.contains("rows")));
    }

    #[test]
    fn total_item_cap_stops_before_later_files() {
        let mut a = String::from("title\n");
        let mut b = String::from("title\n");
        let mut c = String::from("title\n");
        for i in 0..4_000 {
            a.push_str(&format!("a{i}\n"));
            b.push_str(&format!("b{i}\n"));
            c.push_str(&format!("c{i}\n"));
        }
        let archive = super::super::zip::open(
            &super::super::zip::pack(&[
                ("a.csv", a.as_bytes()),
                ("b.csv", b.as_bytes()),
                ("c.csv", c.as_bytes()),
            ]),
            super::super::zip::Limits::default(),
        )
        .unwrap();
        let mut w = Warnings::default();
        let mapped = from_archive(&archive, &new_id(), &mut w).unwrap();
        let total: usize = mapped.iter().map(|c| c.items.len()).sum();
        assert!(total <= MAX_ITEMS, "{total}");
        assert_eq!(total, MAX_ITEMS);
        assert!(w
            .iter()
            .any(|x| x.detail.contains("items across") || x.detail.contains("rows")));
    }
}
