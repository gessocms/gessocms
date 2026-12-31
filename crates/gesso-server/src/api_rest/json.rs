//! What the public API says about an item, and about the items and files it
//! refers to.

use super::query::expands;
use crate::http::ApiError;
use crate::media::store::{file_name, parse_name};
use gesso_core::content::address::url_path;
use gesso_core::content::{Field, FieldType, Shape, SubField};
use gesso_db::media::Media;
use gesso_db::published::{self, PublishedItem};
use serde_json::{json, Map, Value};
use sqlx::SqlitePool;
use std::collections::{BTreeSet, HashMap};

/// Most bytes one answer may carry in expanded items. A list of a hundred
/// items could otherwise repeat the same long article thousands of times.
const MAX_EXPANDED_BYTES: usize = 4 << 20;
const TOO_LARGE: &str = "the expanded items are too large, ask for fewer items at once";

/// Public JSON for an item: schema fields only, no status or owner data. Rich
/// text holds what a published page would show, also when it was stored before
/// it was cleaned on the way in. `base` is the public address of the site, or
/// empty while it has none.
pub fn item_json(item: &PublishedItem, shape: &Shape, base: &str) -> Value {
    item_json_with(item, shape, base, |_| true)
}

/// [`item_json`] with only the fields that are `asked` for.
pub(crate) fn item_json_with(
    item: &PublishedItem,
    shape: &Shape,
    base: &str,
    asked: impl Fn(&Field) -> bool,
) -> Value {
    let mut data = Map::new();
    for f in shape.fields.iter().filter(|f| asked(f)) {
        if let Some(v) = item.data.get(&f.key) {
            let v = cleaned(f.field_type, &f.options.fields, v);
            data.insert(f.key.clone(), v);
        }
    }
    let path = shape.collection.path_of(&item.slug);
    let mut out = json!({
        "id": item.id,
        "slug": item.slug,
        "url": path.map(|path| format!("{base}{}", url_path(&path))),
        "publishedAt": item.published_at,
        "updatedAt": item.updated_at,
        "data": null,
    });
    // `json!` would copy it.
    out["data"] = Value::Object(data);
    out
}

/// A copy of `value`, clean if it is rich text, and with clean rich text in the
/// rows of a list of `parts`.
fn cleaned(ty: FieldType, parts: &[SubField], value: &Value) -> Value {
    let rich = |key: &str| {
        let mut parts = parts.iter();
        parts.any(|p| p.key == key && p.field_type == FieldType::RichText)
    };
    match (ty, value) {
        (FieldType::RichText, Value::String(html)) => {
            Value::String(gesso_render::sanitize_rich_text(html))
        }
        (FieldType::Repeater, Value::Array(rows)) => {
            let row = |row: &Value| match row {
                Value::Object(row) => {
                    let part = |(key, value): (&String, &Value)| {
                        let value = match rich(key) {
                            true => cleaned(FieldType::RichText, &[], value),
                            false => value.clone(),
                        };
                        (key.clone(), value)
                    };
                    Value::Object(row.iter().map(part).collect())
                }
                other => other.clone(),
            };
            Value::Array(rows.iter().map(row).collect())
        }
        _ => value.clone(),
    }
}

fn file_json(media: &Media, field: &Field, base: &str) -> Option<Value> {
    let name = parse_name(&format!("{}.{}", media.id, media.ext))?;
    let url =
        |width: Option<u32>| format!("{base}/media/{}", file_name(&name.hash, width, name.kind));
    let mut out = json!({ "id": media.id, "url": url(None), "type": media.mime });
    if field.field_type == FieldType::File {
        out["name"] = json!(media.original_name);
        out["bytes"] = json!(media.bytes);
    } else {
        out["alt"] = json!(media.alt);
        out["width"] = json!(media.width);
        out["height"] = json!(media.height);
        let sizes = media.variants.iter().filter_map(|v| {
            let width = u32::try_from(v.width).ok()?;
            Some(json!({ "url": url(Some(width)), "width": v.width, "height": v.height }))
        });
        out["sizes"] = sizes.collect();
    }
    Some(out)
}

/// A field to put items or files in the place of ids for, and for a reference
/// the file fields of the items it leads to.
#[derive(Debug, Clone, PartialEq)]
pub struct Expand<'a> {
    pub field: &'a Field,
    pub inner: Vec<String>,
}

/// The items and files that fields point at, read in a few queries for a whole
/// list. What is not public or not published any more stands as nothing.
pub struct Expanded {
    /// By the key of the field and the id of the item, with their size.
    items: HashMap<(String, String), (Value, usize)>,
    files: Files,
    left: usize,
}

struct Files {
    found: HashMap<String, Media>,
    base: String,
}

fn ids<'a>(field: &Field, item: &'a PublishedItem) -> impl Iterator<Item = &'a str> {
    let (one, many) = match item.data.get(&field.key) {
        Some(Value::String(id)) => (Some(id.as_str()), None),
        Some(Value::Array(ids)) => (None, Some(ids)),
        _ => (None, None),
    };
    let many = many.into_iter().flatten().filter_map(Value::as_str);
    one.into_iter().chain(many)
}

fn one_or_all(field: &Field, mut all: Vec<Value>) -> Value {
    match field.field_type {
        FieldType::MultiRef | FieldType::Gallery => Value::Array(all),
        _ => all.pop().unwrap_or(Value::Null),
    }
}

impl Files {
    fn of(&self, field: &Field, item: &PublishedItem) -> Value {
        let found = ids(field, item).filter_map(|id| self.found.get(id));
        let all = found.filter_map(|media| file_json(media, field, &self.base));
        one_or_all(field, all.collect())
    }
}

impl Expanded {
    /// Read what `fields` of `items` point at. Only collections in `schema`,
    /// the public ones, are looked into. Files of an expanded item stand under
    /// the key of their field with `suffix` behind it.
    pub async fn load(
        pool: &SqlitePool,
        schema: &[Shape],
        base: &str,
        fields: &[Expand<'_>],
        items: &[PublishedItem],
        suffix: &str,
    ) -> Result<Self, ApiError> {
        let mut files: BTreeSet<String> = BTreeSet::new();
        let mut read = Vec::new();
        let mut left = MAX_EXPANDED_BYTES;
        for Expand { field, inner } in fields {
            let wanted: BTreeSet<&str> = items.iter().flat_map(|item| ids(field, item)).collect();
            let Some(to) = field.refers_to() else {
                files.extend(wanted.into_iter().map(str::to_owned));
                continue;
            };
            let Some(shape) = schema.iter().find(|s| s.collection.slug == to) else {
                continue;
            };
            let holds_files = |key: &String| {
                let field = shape.fields.iter().find(|f| f.key == *key);
                field.filter(|f| expands(f) && !f.field_type.refers())
            };
            let inner: Option<Vec<&Field>> = inner.iter().map(holds_files).collect();
            let inner = inner.ok_or(ApiError::bad_request(
                "behind a dot, expand takes an image, gallery or file field of the other collection",
            ))?;
            let wanted: Vec<&str> = wanted.into_iter().collect();
            let found = published::items_by_id(pool, &shape.collection.id, &wanted, &mut left);
            let found = found.await?.ok_or(ApiError::bad_request(TOO_LARGE))?;
            for (field, item) in inner
                .iter()
                .flat_map(|f| found.values().map(move |i| (f, i)))
            {
                files.extend(ids(field, item).map(str::to_owned));
            }
            read.push((*field, shape, inner, found));
        }
        let files: Vec<&str> = files.iter().map(String::as_str).collect();
        let files = Files {
            found: gesso_db::media::get_many(pool, &files).await?,
            base: base.to_owned(),
        };
        let mut out = HashMap::new();
        for (field, shape, inner, found) in read {
            for (id, item) in found {
                let mut json = item_json(&item, shape, base);
                for field in &inner {
                    json["data"][format!("{}{suffix}", field.key)] = files.of(field, &item);
                }
                let bytes = json.to_string().len();
                out.insert((field.key.clone(), id), (json, bytes));
            }
        }
        Ok(Self {
            items: out,
            files,
            left: MAX_EXPANDED_BYTES,
        })
    }

    /// What `field` of `item` points at: an object, a list of them, or null.
    pub fn of(&mut self, field: &Field, item: &PublishedItem) -> Result<Value, ApiError> {
        if !field.field_type.refers() {
            return Ok(self.files.of(field, item));
        }
        let mut all = Vec::new();
        for id in ids(field, item) {
            let found = self.items.get(&(field.key.clone(), id.to_owned()));
            let Some((json, bytes)) = found else { continue };
            let left = self.left.checked_sub(*bytes);
            self.left = left.ok_or(ApiError::bad_request(TOO_LARGE))?;
            all.push(json.clone());
        }
        Ok(one_or_all(field, all))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rich_text_is_cleaned_in_the_rows_of_a_list_and_nothing_else_is_touched() {
        let part = |key: &str, field_type| -> SubField {
            let part = json!({ "key": key, "name": key, "type": field_type });
            serde_json::from_value(part).unwrap()
        };
        let parts = [
            part("title", FieldType::Text),
            part("text", FieldType::RichText),
        ];
        let raw = "<p onclick=x>a<script>x</script></p>";
        let rows = json!([
            { "title": raw, "text": raw, "unknown": [1, raw] },
            { "text": null, "title": 4 },
            { "text": 7 },
            raw,
            null,
        ]);
        let clean = json!([
            { "title": raw, "text": "<p>a</p>", "unknown": [1, raw] },
            { "text": null, "title": 4 },
            { "text": 7 },
            raw,
            null,
        ]);
        assert_eq!(cleaned(FieldType::Repeater, &parts, &rows), clean);
        assert_eq!(cleaned(FieldType::Repeater, &[], &rows), rows);
        assert_eq!(cleaned(FieldType::Text, &parts, &rows), rows);
        assert_eq!(cleaned(FieldType::RichText, &[], &json!(raw)), "<p>a</p>");
        assert_eq!(
            cleaned(FieldType::RichText, &[], &json!([raw])),
            json!([raw])
        );
    }
}
