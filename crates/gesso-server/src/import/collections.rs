//! CSV and JSON collection files from the export.

use super::report::{Warning, Warnings};
use super::zip::Archive;
use gesso_core::content::{
    new_id, validate_field_key, validate_item_data, validate_slug, Collection, Field, FieldType,
    Item, ItemStatus, MAX_NAME_LEN, MAX_SLUG_LEN,
};
use serde_json::{Map, Value};
use std::collections::HashSet;

pub const MAX_ROWS: usize = 5_000;
pub const MAX_COLUMNS: usize = 50;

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
    for (path, bytes) in archive.iter() {
        if path.ends_with(".csv") {
            match std::str::from_utf8(bytes) {
                Ok(text) => match from_csv(text, path, site_id, warnings)? {
                    Some(c) => out.push(c),
                    None => warnings.push(Warning::collection(path, "could not map csv")),
                },
                Err(_) => warnings.push(Warning::collection(path, "not utf-8")),
            }
        } else if path.ends_with(".json")
            && (path.contains("collection") || path.starts_with("data/"))
        {
            match std::str::from_utf8(bytes) {
                Ok(text) => match from_json(text, path, site_id, warnings)? {
                    Some(c) => out.push(c),
                    None => warnings.push(Warning::collection(path, "could not map json")),
                },
                Err(_) => warnings.push(Warning::collection(path, "not utf-8")),
            }
        }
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
    warnings: &mut Warnings,
) -> Result<Option<MappedCollection>, CollectionError> {
    let mut rows = parse_csv(text);
    if rows.is_empty() {
        return Ok(None);
    }
    let mut headers = rows.remove(0);
    if headers.is_empty() {
        return Ok(None);
    }
    if headers.len() > MAX_COLUMNS {
        warnings.push(Warning::collection(
            path,
            format!("truncated to {MAX_COLUMNS} columns"),
        ));
        headers.truncate(MAX_COLUMNS);
        for row in &mut rows {
            row.truncate(MAX_COLUMNS);
        }
    }
    if rows.len() > MAX_ROWS {
        warnings.push(Warning::collection(
            path,
            format!("truncated to {MAX_ROWS} rows"),
        ));
        rows.truncate(MAX_ROWS);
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
    warnings: &mut Warnings,
) -> Result<Option<MappedCollection>, CollectionError> {
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        return Ok(None);
    };
    let (name, slug, rows) = match value {
        Value::Array(items) => {
            let slug = slug_from_path(path);
            (name_from_path(path), slug, items)
        }
        Value::Object(map) => {
            let name = map
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("Collection")
                .to_owned();
            let slug = map
                .get("slug")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .unwrap_or_else(|| slug_from_path(path));
            let Some(items) = map.get("items").and_then(Value::as_array).cloned() else {
                return Ok(None);
            };
            (name, slug, items)
        }
        _ => return Ok(None),
    };
    let mut rows = rows;
    if rows.is_empty() {
        return Ok(None);
    }
    if rows.len() > MAX_ROWS {
        warnings.push(Warning::collection(
            path,
            format!("truncated to {MAX_ROWS} rows"),
        ));
        rows.truncate(MAX_ROWS);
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
                    data.insert(key, Value::String(s.clone()));
                }
                Value::Number(_) | Value::Bool(_) => {
                    data.insert(key, Value::String(v.to_string()));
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

fn parse_csv(text: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        rows.push(csv_line(line));
    }
    rows
}

fn csv_line(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = line.chars().peekable();
    let mut quoted = false;
    while let Some(c) = chars.next() {
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cur.push('"');
                } else {
                    quoted = false;
                }
            } else {
                cur.push(c);
            }
        } else if c == '"' {
            quoted = true;
        } else if c == ',' {
            out.push(cur.trim().to_owned());
            cur.clear();
        } else {
            cur.push(c);
        }
    }
    out.push(cur.trim().to_owned());
    out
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
        let err = match from_csv("title\nHello\nHello\n", "posts.csv", &new_id(), &mut w) {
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
        let err = match from_csv("Name,name\na,b\n", "t.csv", &new_id(), &mut w) {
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
        let mapped = from_csv(&body, "wide.csv", &new_id(), &mut w)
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
        let mapped = from_csv(&body, "big.csv", &new_id(), &mut w)
            .unwrap()
            .unwrap();
        assert_eq!(mapped.items.len(), MAX_ROWS);
        assert!(w.iter().any(|x| x.detail.contains("rows")));
    }

    #[test]
    fn csv_quoted_comma() {
        let row = csv_line(r#"a,"b, c",d"#);
        assert_eq!(row, ["a", "b, c", "d"]);
    }
}
