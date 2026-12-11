//! CSV and JSON collection files from the export.

use super::report::Warning;
use super::zip::Archive;
use gesso_core::content::{
    new_id, validate_field_key, validate_item_data, validate_slug, Collection, Field, FieldType,
    Item, ItemStatus, MAX_NAME_LEN, MAX_SLUG_LEN,
};
use serde_json::{Map, Value};

pub struct MappedCollection {
    pub collection: Collection,
    pub fields: Vec<Field>,
    pub items: Vec<Item>,
}

pub fn from_archive(
    archive: &Archive,
    site_id: &str,
    warnings: &mut Vec<Warning>,
) -> Vec<MappedCollection> {
    let mut out = Vec::new();
    for (path, bytes) in archive.iter() {
        if path.ends_with(".csv") {
            match std::str::from_utf8(bytes) {
                Ok(text) => match from_csv(text, path, site_id, warnings) {
                    Some(c) => out.push(c),
                    None => warnings.push(Warning::collection(path, "could not map csv")),
                },
                Err(_) => warnings.push(Warning::collection(path, "not utf-8")),
            }
        } else if path.ends_with(".json")
            && (path.contains("collection") || path.starts_with("data/"))
        {
            match std::str::from_utf8(bytes) {
                Ok(text) => match from_json(text, path, site_id, warnings) {
                    Some(c) => out.push(c),
                    None => warnings.push(Warning::collection(path, "could not map json")),
                },
                Err(_) => warnings.push(Warning::collection(path, "not utf-8")),
            }
        }
    }
    out
}

fn from_csv(
    text: &str,
    path: &str,
    site_id: &str,
    warnings: &mut Vec<Warning>,
) -> Option<MappedCollection> {
    let mut rows = parse_csv(text);
    if rows.is_empty() {
        return None;
    }
    let headers = rows.remove(0);
    if headers.is_empty() {
        return None;
    }
    let keys: Vec<String> = headers.iter().map(|h| field_key(h)).collect();
    if keys.iter().any(|k| validate_field_key(k).is_err()) {
        warnings.push(Warning::collection(path, "invalid column name"));
        return None;
    }
    let slug = slug_from_path(path);
    let name = name_from_path(path);
    let collection = Collection {
        id: new_id(),
        site_id: site_id.into(),
        name,
        slug,
    };
    collection.validate().ok()?;
    let fields: Vec<Field> = keys
        .iter()
        .enumerate()
        .map(|(i, key)| Field {
            id: new_id(),
            collection_id: collection.id.clone(),
            name: headers.get(i).cloned().unwrap_or_else(|| key.clone()),
            key: key.clone(),
            field_type: FieldType::Text,
            required: i == 0,
            position: i as i64,
        })
        .collect();
    let mut items = Vec::new();
    for (n, row) in rows.iter().enumerate() {
        let mut data = Map::new();
        for (i, key) in keys.iter().enumerate() {
            if let Some(val) = row.get(i) {
                if !val.is_empty() {
                    data.insert(key.clone(), Value::String(val.clone()));
                }
            }
        }
        if validate_item_data(&data, &fields).is_err() {
            warnings.push(Warning::collection(path, format!("skipped row {n}")));
            continue;
        }
        let item_slug = item_slug(&data, &keys, n);
        let item = Item {
            id: new_id(),
            collection_id: collection.id.clone(),
            slug: item_slug,
            data,
            status: ItemStatus::Published,
            updated_at: 0,
        };
        if item.validate(&fields).is_err() {
            warnings.push(Warning::collection(path, format!("skipped row {n}")));
            continue;
        }
        items.push(item);
    }
    Some(MappedCollection {
        collection,
        fields,
        items,
    })
}

fn from_json(
    text: &str,
    path: &str,
    site_id: &str,
    warnings: &mut Vec<Warning>,
) -> Option<MappedCollection> {
    let value: Value = serde_json::from_str(text).ok()?;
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
            let items = map.get("items").and_then(Value::as_array).cloned()?;
            (name, slug, items)
        }
        _ => return None,
    };
    if rows.is_empty() {
        return None;
    }
    let mut keys: Vec<String> = Vec::new();
    for row in &rows {
        let Some(obj) = row.as_object() else {
            continue;
        };
        for k in obj.keys() {
            let key = field_key(k);
            if validate_field_key(&key).is_ok() && !keys.contains(&key) {
                keys.push(key);
            }
        }
    }
    if keys.is_empty() {
        warnings.push(Warning::collection(path, "no fields"));
        return None;
    }
    let collection = Collection {
        id: new_id(),
        site_id: site_id.into(),
        name: clip_name(&name),
        slug,
    };
    collection.validate().ok()?;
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
    let mut items = Vec::new();
    for (n, row) in rows.iter().enumerate() {
        let Some(obj) = row.as_object() else {
            warnings.push(Warning::collection(path, format!("skipped item {n}")));
            continue;
        };
        let mut data = Map::new();
        for (k, v) in obj {
            let key = field_key(k);
            if !keys.contains(&key) {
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
        let item_slug = obj
            .get("slug")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .filter(|s| validate_slug(s, false).is_ok())
            .unwrap_or_else(|| item_slug(&data, &keys, n));
        let item = Item {
            id: new_id(),
            collection_id: collection.id.clone(),
            slug: item_slug,
            data,
            status: ItemStatus::Published,
            updated_at: 0,
        };
        if item.validate(&fields).is_err() {
            warnings.push(Warning::collection(path, format!("skipped item {n}")));
            continue;
        }
        items.push(item);
    }
    Some(MappedCollection {
        collection,
        fields,
        items,
    })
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
        let mut w = Vec::new();
        let site = new_id();
        let mapped = from_csv(
            "slug,title,body\nhello,Hello,First post\n",
            "posts.csv",
            &site,
            &mut w,
        )
        .unwrap();
        assert_eq!(mapped.collection.slug, "posts");
        assert_eq!(mapped.fields.len(), 3);
        assert_eq!(mapped.items.len(), 1);
        assert_eq!(mapped.items[0].slug, "hello");
        assert!(w.is_empty());
    }

    #[test]
    fn csv_quoted_comma() {
        let row = csv_line(r#"a,"b, c",d"#);
        assert_eq!(row, ["a", "b, c", "d"]);
    }
}
