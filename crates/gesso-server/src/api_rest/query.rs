//! Shared by REST and GraphQL: cursors, sort and filters.
//!
//! Cursors are opaque base64url strings around a bounded keyset position (the
//! order, the value and the slug of the last row). They are validated on the
//! way in; a forged cursor can only move the window inside published rows,
//! because the query itself reads nothing else.

use super::json::Expand;
use crate::http::ApiError;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use gesso_core::content::{
    validate_id, validate_path, validate_slug, value, Field, FieldType, FilterOp, Shape,
};
use gesso_core::languages::validate_item_slug;
use gesso_db::published::{
    self, FilterValue, ItemCursor, ItemFilter, ItemKey, ItemSort, PublishedItem, Through,
    MAX_FILTERS, MAX_FILTER_VALUE_LEN, MAX_PAGE_SIZE, MAX_RELATED,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// Page size when the client does not ask.
pub const DEFAULT_PAGE_SIZE: i64 = 20;
/// Longest cursor accepted: the text it stands at and an address fit inside.
const MAX_CURSOR_LEN: usize = 1024;
/// Most fields one request may expand; each takes a query.
const MAX_EXPAND: usize = 10;

/// Operator names, shared with GraphQL input fields.
pub(super) const OPS: [(&str, FilterOp); 9] = [
    ("eq", FilterOp::Eq),
    ("ne", FilterOp::Ne),
    ("contains", FilterOp::Contains),
    ("lt", FilterOp::Lt),
    ("lte", FilterOp::Lte),
    ("gt", FilterOp::Gt),
    ("gte", FilterOp::Gte),
    ("empty", FilterOp::Empty),
    ("not_empty", FilterOp::NotEmpty),
];

/// Names of what every item has, next to its fields.
const COLUMNS: [(&str, ItemKey<'static>); 4] = [
    ("slug", ItemKey::Slug),
    ("updatedAt", ItemKey::UpdatedAt),
    ("publishedAt", ItemKey::PublishedAt),
    ("position", ItemKey::Position),
];

/// What a list is asked for.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Filters<'a> {
    /// All of these hold.
    pub all: Vec<ItemFilter<'a>>,
    /// And all of one of these groups, if there are any.
    pub any: Vec<Vec<ItemFilter<'a>>>,
}

impl Filters<'_> {
    /// How many look at the items of another collection.
    pub fn related(&self) -> usize {
        let all = self.all.iter().chain(self.any.iter().flatten());
        all.filter(|filter| filter.through.is_some()).count()
    }

    /// Few enough to answer.
    pub fn check(&self) -> Result<(), &'static str> {
        if self.all.len() + self.any.iter().map(Vec::len).sum::<usize>() > MAX_FILTERS {
            return Err("too many filters");
        }
        if self.any.iter().any(Vec::is_empty) {
            return Err("a group of filters is empty");
        }
        if self.related() > MAX_RELATED {
            return Err("too many filters on fields of related items");
        }
        Ok(())
    }
}

/// The way from a reference field to the items behind it, and their fields. A
/// collection that is not in `schema`, the public ones, is not there.
pub fn way<'a>(
    name: &str,
    fields: &'a [Field],
    schema: &'a [Shape],
) -> Option<(Through<'a>, &'a [Field])> {
    let field = fields.iter().find(|f| f.key == name)?;
    let to = field.refers_to()?;
    let shape = schema.iter().find(|s| s.collection.slug == to)?;
    let through = Through {
        field,
        collection_id: &shape.collection.id,
    };
    Some((through, &shape.fields))
}

/// Parsed `?limit&sort&filter[...]&expand` for an item list. The cursor waits
/// for the sort it belongs to.
#[derive(Debug, Clone, PartialEq)]
pub struct ListParams<'a> {
    pub limit: i64,
    pub sort: ItemSort<'a>,
    pub filters: Filters<'a>,
    pub expand: Vec<Expand<'a>>,
    pub cursor: Option<String>,
    /// As it was sent. The site knows whether it has it.
    pub language: Option<String>,
}

/// Parse REST list parameters. `fields` is the collection schema (the
/// allow-list); `None` means the endpoint takes only a limit and a cursor.
/// `schema` has every collection that is public.
pub fn parse_list_params<'a>(
    pairs: &[(String, String)],
    fields: Option<&'a [Field]>,
    schema: &'a [Shape],
) -> Result<ListParams<'a>, ApiError> {
    let (mut limit, mut sort, mut cursor, mut expand) = (None, None, None, None);
    let mut language = None;
    let mut filters = Filters::default();
    let mut groups = BTreeMap::<u8, Vec<ItemFilter>>::new();
    let duplicate = || ApiError::bad_request("duplicate parameter");
    for (key, value) in pairs {
        let again = match (key.as_str(), fields) {
            ("limit", _) => limit.replace(parse_limit(value)?).is_some(),
            ("cursor", _) => cursor.replace(value.clone()).is_some(),
            ("language", _) => language.replace(value.clone()).is_some(),
            ("sort", Some(fields)) => sort.replace(parse_sort(value, fields)?).is_some(),
            ("expand", Some(fields)) => expand.replace(parse_expand(value, fields)?).is_some(),
            (key, Some(fields)) if key.starts_with("filter[") => {
                let name = &key["filter".len()..];
                filters.all.push(one_filter(name, value, fields, schema)?);
                false
            }
            (key, Some(fields)) if key.starts_with("anyOf[") => {
                let (group, name) = parse_group(key)?;
                let one = one_filter(name, value, fields, schema)?;
                groups.entry(group).or_default().push(one);
                false
            }
            _ => return Err(ApiError::bad_request("unknown parameter")),
        };
        if again {
            return Err(duplicate());
        }
    }
    filters.any = groups.into_values().collect();
    filters.check().map_err(ApiError::bad_request)?;
    Ok(ListParams {
        limit: limit.unwrap_or(DEFAULT_PAGE_SIZE),
        sort: sort.unwrap_or_default(),
        filters,
        expand: expand.unwrap_or_default(),
        cursor,
        language,
    })
}

/// `1..=MAX_PAGE_SIZE`; anything else is an error, not silently clamped.
pub fn parse_limit(raw: &str) -> Result<i64, ApiError> {
    match raw.parse::<i64>() {
        Ok(n) if (1..=MAX_PAGE_SIZE).contains(&n) => Ok(n),
        _ => Err(ApiError::bad_request("limit must be between 1 and 100")),
    }
}

/// Validate a client-supplied page size (GraphQL `first`).
pub fn check_limit(n: i64) -> Result<i64, &'static str> {
    if (1..=MAX_PAGE_SIZE).contains(&n) {
        Ok(n)
    } else {
        Err("first must be between 1 and 100")
    }
}

/// One plain value that puts items in order.
pub fn sorts(field: &Field) -> bool {
    field.field_type.sorts()
        && field.field_type != FieldType::Reference
        && !(field.field_type == FieldType::Select && field.options.multiple)
}

/// `title`, `-title`, `publishedAt`. A field that is called like one of
/// [`COLUMNS`] is reached as `data.slug`.
fn parse_sort<'a>(raw: &str, fields: &'a [Field]) -> Result<ItemSort<'a>, ApiError> {
    let (name, desc) = match raw.strip_prefix('-') {
        Some(name) => (name, true),
        None => (raw, false),
    };
    if let Some((_, key)) = COLUMNS.iter().find(|(column, _)| *column == name) {
        return Ok(ItemSort { key: *key, desc });
    }
    let name = name.strip_prefix("data.").unwrap_or(name);
    let field = fields.iter().find(|f| f.key == name && sorts(f));
    let key = field.map(ItemKey::Field).ok_or(ApiError::bad_request(
        "sort must be slug, updatedAt, publishedAt, position or a field with one plain value, with - in front to turn it round",
    ))?;
    Ok(ItemSort { key, desc })
}

/// `?expand=author,cover,author.photo`: fields that hold ids, and the files of
/// the items behind them.
pub fn parse_expand<'a>(raw: &str, fields: &'a [Field]) -> Result<Vec<Expand<'a>>, ApiError> {
    let mut out: Vec<Expand> = Vec::new();
    for name in raw.split(',').map(str::trim).filter(|n| !n.is_empty()) {
        let (key, inner) = match name.split_once('.') {
            Some((key, inner)) => (key, Some(inner)),
            None => (name, None),
        };
        let fits =
            |f: &&Field| f.key == key && expands(f) && (inner.is_none() || f.field_type.refers());
        let field = fields.iter().find(fits).ok_or(ApiError::bad_request(
            "expand takes the keys of reference, image, gallery and file fields",
        ))?;
        let at = match out.iter().position(|e| e.field.key == key) {
            Some(at) => at,
            None if out.len() >= MAX_EXPAND => {
                return Err(ApiError::bad_request("too many fields to expand"))
            }
            None => {
                out.push(Expand {
                    field,
                    inner: Vec::new(),
                });
                out.len() - 1
            }
        };
        if let Some(inner) = inner.filter(|i| !out[at].inner.iter().any(|known| known == i)) {
            out[at].inner.push(inner.to_owned());
        }
    }
    Ok(out)
}

/// Holds ids of items or files, so there is something to put in their place.
pub fn expands(field: &Field) -> bool {
    field.field_type.refers()
        || matches!(
            field.field_type,
            FieldType::Image | FieldType::Gallery | FieldType::File
        )
}

/// `anyOf[1][field][op]`: the number of the group, and the rest.
fn parse_group(key: &str) -> Result<(u8, &str), ApiError> {
    let rest = key.strip_prefix("anyOf[").and_then(|r| r.split_once(']'));
    rest.filter(|(n, _)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|(n, name)| Some((n.parse().ok()?, name)))
        .ok_or(ApiError::bad_request(
            "anyOf must look like anyOf[1][field] or anyOf[1][field][op], with a number up to 255",
        ))
}

/// `[field][op]` and its value. `[author.name]` is a field of the item that
/// `author` refers to.
fn one_filter<'a>(
    name: &str,
    value: &str,
    fields: &'a [Field],
    schema: &'a [Shape],
) -> Result<ItemFilter<'a>, ApiError> {
    let (key, op) = parse_filter_key(name)?;
    let Some((key, inner)) = key.split_once('.') else {
        return text_filter(filter_key(key, fields)?, op, value);
    };
    let (through, fields) =
        way(key, fields, schema).ok_or(ApiError::bad_request("unknown filter field"))?;
    let mut filter = text_filter(filter_key(inner, fields)?, op, value)?;
    filter.through = Some(through);
    Ok(filter)
}

/// `[field]` (eq) or `[field][op]`.
fn parse_filter_key(key: &str) -> Result<(&str, FilterOp), ApiError> {
    let bad = || ApiError::bad_request("filter must look like filter[field] or filter[field][op]");
    let rest = key.strip_prefix('[').ok_or_else(bad)?;
    let (field, rest) = rest.split_once(']').ok_or_else(bad)?;
    let op = if rest.is_empty() {
        FilterOp::Eq
    } else {
        let op = rest
            .strip_prefix('[')
            .and_then(|r| r.strip_suffix(']'))
            .ok_or_else(bad)?;
        parse_op(op).ok_or(ApiError::bad_request("unknown filter operator"))?
    };
    Ok((field, op))
}

/// A field, or one of the two times every item has.
pub fn filter_key<'a>(name: &str, fields: &'a [Field]) -> Result<ItemKey<'a>, ApiError> {
    match name {
        "updatedAt" => Ok(ItemKey::UpdatedAt),
        "publishedAt" => Ok(ItemKey::PublishedAt),
        _ => (fields.iter().find(|f| f.key == name))
            .map(ItemKey::Field)
            .ok_or(ApiError::bad_request("unknown filter field")),
    }
}

pub fn parse_op(op: &str) -> Option<FilterOp> {
    OPS.iter().find(|(name, _)| *name == op).map(|(_, op)| *op)
}

/// Operators for `updatedAt` and `publishedAt`.
pub const TIME_OPS: &[&str] = &["lt", "lte", "gt", "gte"];

/// Operators each field supports. Free JSON cannot be filtered by, and what
/// holds files or rows only by whether there are any.
pub fn ops_for(field: &Field) -> &'static [&'static str] {
    match field.field_type {
        ty if ty.is_text() || ty == FieldType::RichText => {
            &["eq", "ne", "contains", "empty", "not_empty"]
        }
        FieldType::Number | FieldType::Date | FieldType::DateTime => {
            &["eq", "ne", "lt", "lte", "gt", "gte", "empty", "not_empty"]
        }
        FieldType::Bool | FieldType::Select | FieldType::Reference | FieldType::MultiRef => {
            &["eq", "ne", "empty", "not_empty"]
        }
        FieldType::Json => &[],
        _ => &["empty", "not_empty"],
    }
}

/// Build a typed filter from a string operand (REST).
fn text_filter<'a>(key: ItemKey<'a>, op: FilterOp, raw: &str) -> Result<ItemFilter<'a>, ApiError> {
    let ty = match key {
        ItemKey::Field(field) => Some(field.field_type),
        _ => None,
    };
    let truth = |raw: &str| match raw {
        "true" => Ok(FilterValue::Bool(true)),
        "false" => Ok(FilterValue::Bool(false)),
        _ => Err(ApiError::bad_request("filter value must be true or false")),
    };
    let value = match ty {
        _ if !op.takes_value() => truth(if raw.is_empty() { "true" } else { raw })?,
        Some(FieldType::Number) => FilterValue::Number(
            raw.parse::<f64>()
                .ok()
                .filter(|n| n.is_finite())
                .ok_or(ApiError::bad_request("filter value must be a number"))?,
        ),
        Some(FieldType::Bool) => truth(raw)?,
        _ => FilterValue::Text(raw.to_owned()),
    };
    typed_filter(key, op, value).map_err(ApiError::bad_request)
}

/// Check operator and operand against the field type (REST and GraphQL).
/// `empty` and `not_empty` take true or false.
pub fn typed_filter<'a>(
    key: ItemKey<'a>,
    op: FilterOp,
    value: FilterValue,
) -> Result<ItemFilter<'a>, &'static str> {
    const NOT_A_TIME: &str =
        "filter value must be a date or a time like 2026-01-31 or 2026-01-31T09:00:00Z";
    let field = match key {
        ItemKey::Field(field) => Some(field),
        _ => None,
    };
    let name = OPS.iter().find(|(_, o)| *o == op).map_or("", |(n, _)| *n);
    if !field.map_or(TIME_OPS, ops_for).contains(&name) {
        return Err("operator not supported for this field");
    }
    if matches!(&value, FilterValue::Text(s) if s.len() > MAX_FILTER_VALUE_LEN) {
        return Err("filter value too long");
    }
    if !op.takes_value() {
        let op = match (op, value) {
            (op, FilterValue::Bool(true)) => op,
            (FilterOp::Empty, FilterValue::Bool(false)) => FilterOp::NotEmpty,
            (_, FilterValue::Bool(false)) => FilterOp::Empty,
            _ => return Err("filter value must be true or false"),
        };
        return Ok(ItemFilter {
            key,
            op,
            value: None,
            through: None,
        });
    }
    let Some(field) = field else {
        let FilterValue::Text(raw) = value else {
            return Err(NOT_A_TIME);
        };
        return since(key, op, &raw).ok_or(NOT_A_TIME);
    };
    let value = match (value, field.field_type) {
        (value @ FilterValue::Number(_), FieldType::Number) => value,
        (value @ FilterValue::Bool(_), FieldType::Bool) => value,
        (FilterValue::Text(s), ty) => match ty {
            FieldType::Number | FieldType::Bool => return Err("filter value has the wrong type"),
            FieldType::Date if !value::is_date(&s) => {
                return Err("filter value must be a date YYYY-MM-DD")
            }
            FieldType::DateTime if !value::is_date(&s) => {
                FilterValue::Text(value::to_utc(&s).ok_or(NOT_A_TIME)?)
            }
            ty if ty.refers() && validate_id(&s).is_err() && validate_slug(&s, false).is_err() => {
                return Err("filter value must be the id or the slug of an item")
            }
            _ => FilterValue::Text(s),
        },
        _ => return Err("filter value has the wrong type"),
    };
    Ok(ItemFilter {
        key,
        op,
        value: Some(value),
        through: None,
    })
}

/// A filter by one of the times every item has. They are kept in milliseconds,
/// which is also what the API gives out. A day stands for all of it.
fn since<'a>(key: ItemKey<'a>, op: FilterOp, raw: &str) -> Option<ItemFilter<'a>> {
    const DAY: i64 = 86_400_000;
    let ms = |raw: &str| value::to_utc(raw).and_then(|utc| value::ms_from_utc(&utc));
    let (op, ms) = if value::is_date(raw) {
        let start = ms(&format!("{raw}T00:00:00Z"))?;
        match op {
            FilterOp::Gt => (FilterOp::Gte, start + DAY),
            FilterOp::Lte => (FilterOp::Lt, start + DAY),
            op => (op, start),
        }
    } else {
        (op, raw.parse().ok().or_else(|| ms(raw))?)
    };
    Some(ItemFilter {
        key,
        op,
        value: Some(FilterValue::Number(ms as f64)),
        through: None,
    })
}

/// Put ids where filters name the item a reference points at by its slug. Only
/// collections in `schema`, the public ones, are looked into.
pub async fn find_named(
    pool: &sqlx::SqlitePool,
    schema: &[Shape],
    filters: &mut Filters<'_>,
) -> Result<(), gesso_db::DbError> {
    let all = filters.all.iter_mut();
    for filter in all.chain(filters.any.iter_mut().flatten()) {
        let ItemKey::Field(field) = filter.key else {
            continue;
        };
        let (Some(to), Some(FilterValue::Text(name))) = (field.refers_to(), &filter.value) else {
            continue;
        };
        if validate_id(name).is_ok() {
            continue;
        }
        let mut id = String::new();
        if let Some(shape) = schema.iter().find(|s| s.collection.slug == to) {
            let found = published::item_by_slug(pool, &shape.collection.id, name).await?;
            id = found.map(|item| item.id).unwrap_or_default();
        }
        filter.value = Some(FilterValue::Text(id));
    }
    Ok(())
}

/// The order in words, so a cursor fits only the list it came from.
fn sort_name(sort: ItemSort<'_>) -> String {
    let turned = if sort.desc { "-" } else { "" };
    match sort.key {
        ItemKey::Field(field) => format!("{turned}data.{}", field.key),
        key => {
            let column = COLUMNS.iter().find(|(_, k)| *k == key);
            format!("{turned}{}", column.map_or("", |(name, _)| name))
        }
    }
}

/// Opaque cursor after `item` for `sort`.
pub fn encode_item_cursor(sort: ItemSort<'_>, item: &PublishedItem) -> String {
    let value = match sort.key.of(item) {
        Some(FilterValue::Text(s)) => json!(s),
        Some(FilterValue::Number(n)) => json!(n),
        Some(FilterValue::Bool(b)) => json!(b),
        None => Value::Null,
    };
    URL_SAFE_NO_PAD.encode(json!([sort_name(sort), value, sort.key.unique(item)]).to_string())
}

/// Decode and validate an item cursor. It must have been issued for `sort`.
pub fn decode_item_cursor(raw: &str, sort: ItemSort<'_>) -> Result<ItemCursor, &'static str> {
    const BAD: &str = "invalid cursor";
    let text = decode(raw).ok_or(BAD)?;
    let (name, value, last): (String, Value, String) =
        serde_json::from_str(&text).map_err(|_| BAD)?;
    if name != sort_name(sort) {
        return Err("cursor does not match sort");
    }
    match sort.key {
        ItemKey::Slug => validate_item_slug(&last),
        _ => validate_id(&last),
    }
    .map_err(|_| BAD)?;
    let value = match value {
        Value::Null => None,
        Value::String(s) => Some(FilterValue::Text(s)),
        Value::Bool(b) => Some(FilterValue::Bool(b)),
        Value::Number(n) => Some(FilterValue::Number(n.as_f64().ok_or(BAD)?)),
        _ => return Err(BAD),
    };
    Ok(ItemCursor { value, last })
}

/// Opaque cursor after the page with published slug `slug`.
pub fn encode_page_cursor(slug: &str) -> String {
    URL_SAFE_NO_PAD.encode(format!("p:{slug}"))
}

/// Decode a page cursor back to a slug (may be `""`, the home page).
pub fn decode_page_cursor(raw: &str) -> Result<String, &'static str> {
    let text = decode(raw).ok_or("invalid cursor")?;
    let slug = text.strip_prefix("p:").ok_or("invalid cursor")?;
    validate_path(slug, true).map_err(|_| "invalid cursor")?;
    Ok(slug.to_owned())
}

fn decode(raw: &str) -> Option<String> {
    if raw.is_empty() || raw.len() > MAX_CURSOR_LEN {
        return None;
    }
    let bytes = URL_SAFE_NO_PAD.decode(raw).ok()?;
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(key: &str, ty: FieldType) -> Field {
        Field {
            key: key.into(),
            name: key.into(),
            field_type: ty,
            ..Field::default()
        }
    }

    fn pairs(q: &[(&str, &str)]) -> Vec<(String, String)> {
        q.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect()
    }

    #[test]
    fn cursor_round_trip_and_tamper() {
        let price = field("price", FieldType::Number);
        let title = field("title", FieldType::Text);
        let data = json!({ "title": "Ünïcode \"quoted\" ".repeat(20) });
        let item = PublishedItem {
            id: gesso_core::content::new_id(),
            slug: "hello-world".into(),
            updated_at: 42,
            data: data.as_object().unwrap().clone(),
            ..PublishedItem::default()
        };
        let sort = |key, desc| ItemSort { key, desc };
        let newest = sort(ItemKey::UpdatedAt, true);
        let c = encode_item_cursor(newest, &item);
        let back = decode_item_cursor(&c, newest).unwrap();
        assert_eq!(back.last, item.id);
        assert_eq!(back.value, Some(FilterValue::Number(42.0)));
        let by = ItemSort::default();
        let back = decode_item_cursor(&encode_item_cursor(by, &item), by).unwrap();
        assert_eq!(back.last, "hello-world");
        assert!(decode_item_cursor(&c, ItemSort::default()).is_err());
        assert!(decode_item_cursor(&c, sort(ItemKey::UpdatedAt, false)).is_err());
        for (field, filled) in [(&title, true), (&price, false)] {
            let by = sort(ItemKey::Field(field), false);
            let back = decode_item_cursor(&encode_item_cursor(by, &item), by).unwrap();
            assert_eq!(back.value, by.key.of(&item));
            assert_eq!(back.value.is_some(), filled);
        }
        for forged in [
            r#"["slug",null,"' OR 1=1 --"]"#,
            r#"["slug",[1],"a"]"#,
            "{}",
        ] {
            let forged = URL_SAFE_NO_PAD.encode(forged);
            assert!(decode_item_cursor(&forged, ItemSort::default()).is_err());
        }
        assert!(decode_item_cursor("!!!", ItemSort::default()).is_err());
        assert!(decode_item_cursor(&"A".repeat(2000), ItemSort::default()).is_err());
        let p = encode_page_cursor("");
        assert_eq!(decode_page_cursor(&p).unwrap(), "");
        let forged = URL_SAFE_NO_PAD.encode("p:../etc");
        assert!(decode_page_cursor(&forged).is_err());
    }

    #[test]
    fn filters_follow_the_schema_allow_list() {
        let schema = [
            field("title", FieldType::Text),
            field("price", FieldType::Number),
            field("live", FieldType::Bool),
            field("cover", FieldType::Image),
            field("author", FieldType::Reference),
            field("at", FieldType::DateTime),
            field("extra", FieldType::Json),
        ];
        let p = parse_list_params(
            &pairs(&[
                ("filter[title][contains]", "hi"),
                ("filter[price][gte]", "10"),
                ("filter[live]", "true"),
                ("sort", "-updatedAt"),
                ("limit", "5"),
            ]),
            Some(&schema),
            &[],
        )
        .unwrap();
        assert_eq!(p.filters.all.len(), 3);
        assert_eq!((p.sort.key, p.sort.desc), (ItemKey::UpdatedAt, true));
        assert_eq!(p.limit, 5);

        let one = |key: &str, value: &str| {
            let p = parse_list_params(&pairs(&[(key, value)]), Some(&schema), &[]).unwrap();
            let f = p.filters.all.into_iter().next().unwrap();
            (f.op, f.value)
        };
        let ms = |n: i64| Some(FilterValue::Number(n as f64));
        let day = 1_769_817_600_000;
        for (key, value, wanted) in [
            ("filter[cover][empty]", "true", (FilterOp::Empty, None)),
            ("filter[cover][empty]", "false", (FilterOp::NotEmpty, None)),
            ("filter[cover][not_empty]", "", (FilterOp::NotEmpty, None)),
            (
                "filter[at][gt]",
                "2026-01-31T10:00:00+01:00",
                (
                    FilterOp::Gt,
                    Some(FilterValue::Text("2026-01-31T09:00:00Z".into())),
                ),
            ),
            (
                "filter[publishedAt][gte]",
                "2026-01-31",
                (FilterOp::Gte, ms(day)),
            ),
            (
                "filter[publishedAt][lte]",
                "2026-01-31",
                (FilterOp::Lt, ms(day + 86_400_000)),
            ),
            ("filter[updatedAt][gt]", "1234", (FilterOp::Gt, ms(1234))),
        ] {
            assert_eq!(one(key, value), wanted, "{key}={value}");
        }
        let sort = |raw: &str| parse_sort(raw, &schema).map(|s| (sort_name(s), s.desc));
        assert_eq!(sort("-price").unwrap(), ("-data.price".into(), true));
        assert_eq!(sort("data.title").unwrap(), ("data.title".into(), false));
        assert_eq!(sort("publishedAt").unwrap(), ("publishedAt".into(), false));
        let keys: Vec<&str> = (parse_expand("author, cover,author", &schema).unwrap())
            .iter()
            .map(|e| e.field.key.as_str())
            .collect();
        assert_eq!(keys, ["author", "cover"]);
        let deep = parse_expand("author.photo,author,author.photo", &schema).unwrap();
        assert_eq!((deep.len(), deep[0].inner.join("|")), (1, "photo".into()));

        for bad in [
            ("filter[nope]", "x"),
            ("filter[title][lt]", "x"),
            ("filter[price]", "ten"),
            ("filter[live]", "yes"),
            ("filter[cover]", "x"),
            ("filter[title][drop table]", "x"),
            ("filter[title", "x"),
            ("limit", "101"),
            ("limit", "0"),
            ("sort", "status"),
            ("sort", "author"),
            ("sort", "extra"),
            ("expand", "title"),
            ("expand", "nope"),
            ("expand", "cover.photo"),
            ("filter[author]", "Not A Slug"),
            ("filter[at]", "yesterday"),
            ("filter[extra][empty]", "true"),
            ("filter[cover][empty]", "maybe"),
            ("filter[publishedAt]", "2026-01-31"),
            ("filter[slug]", "x"),
            ("status", "draft"),
        ] {
            assert!(
                parse_list_params(&pairs(&[bad]), Some(&schema), &[]).is_err(),
                "{bad:?} must be rejected"
            );
        }
        let many: Vec<_> = (0..=MAX_FILTERS).map(|_| ("filter[title]", "x")).collect();
        assert!(parse_list_params(&pairs(&many), Some(&schema), &[]).is_err());
        // Pages take no filters or sort.
        assert!(parse_list_params(&pairs(&[("sort", "slug")]), None, &[]).is_err());
    }
}
