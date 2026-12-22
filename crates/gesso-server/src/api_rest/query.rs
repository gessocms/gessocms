//! Shared by REST and GraphQL: cursors, sort, filters, item JSON.
//!
//! Cursors are opaque base64url strings around a bounded keyset position
//! (`sort code`, `updated_at`, `slug`). They are validated on the way in; a
//! forged cursor can only move the window inside published rows, because the
//! query itself always filters on `status = 'published'`.

use crate::http::ApiError;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use gesso_core::content::{validate_id, validate_path, validate_slug, Field, FieldType};
use gesso_db::published::{
    FilterOp, FilterValue, ItemCursor, ItemFilter, ItemSort, PublishedItem, MAX_FILTERS,
    MAX_FILTER_VALUE_LEN, MAX_PAGE_SIZE,
};
use serde_json::{Map, Value};

/// Page size when the client does not ask.
pub const DEFAULT_PAGE_SIZE: i64 = 20;
/// Longest cursor accepted (a page path plus header fits well inside).
const MAX_CURSOR_LEN: usize = 320;

/// Parsed `?limit&cursor&sort&filter[...]` for an item list.
#[derive(Debug, Clone, PartialEq)]
pub struct ListParams {
    pub limit: i64,
    pub sort: ItemSort,
    pub after: Option<ItemCursor>,
    pub filters: Vec<ItemFilter>,
}

/// Parse REST list parameters. `fields` is the collection schema (the filter
/// allow-list); `None` means the endpoint takes no filters or sort.
pub fn parse_list_params(
    pairs: &[(String, String)],
    fields: Option<&[Field]>,
) -> Result<(ListParams, Option<String>), ApiError> {
    let mut limit = None;
    let mut sort = None;
    let mut cursor = None;
    let mut filters = Vec::new();
    for (key, value) in pairs {
        match key.as_str() {
            "limit" => {
                if limit.is_some() {
                    return Err(ApiError::bad_request("duplicate parameter"));
                }
                limit = Some(parse_limit(value)?);
            }
            "cursor" => {
                if cursor.is_some() {
                    return Err(ApiError::bad_request("duplicate parameter"));
                }
                cursor = Some(value.clone());
            }
            "sort" if fields.is_some() => {
                if sort.is_some() {
                    return Err(ApiError::bad_request("duplicate parameter"));
                }
                sort = Some(parse_sort(value)?);
            }
            k if fields.is_some() && k.starts_with("filter[") => {
                let schema = fields.unwrap_or_default();
                let (field, op) = parse_filter_key(k)?;
                let def = schema
                    .iter()
                    .find(|f| f.key == field)
                    .ok_or(ApiError::bad_request("unknown filter field"))?;
                if filters.len() >= MAX_FILTERS {
                    return Err(ApiError::bad_request("too many filters"));
                }
                filters.push(text_filter(def, op, value)?);
            }
            _ => return Err(ApiError::bad_request("unknown parameter")),
        }
    }
    Ok((
        ListParams {
            limit: limit.unwrap_or(DEFAULT_PAGE_SIZE),
            sort: sort.unwrap_or_default(),
            after: None,
            filters,
        },
        cursor,
    ))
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

fn parse_sort(raw: &str) -> Result<ItemSort, ApiError> {
    Ok(match raw {
        "slug" => ItemSort::SlugAsc,
        "-slug" => ItemSort::SlugDesc,
        "updatedAt" => ItemSort::UpdatedAsc,
        "-updatedAt" => ItemSort::UpdatedDesc,
        _ => {
            return Err(ApiError::bad_request(
                "sort must be slug, -slug, updatedAt or -updatedAt",
            ))
        }
    })
}

/// `filter[field]` (eq) or `filter[field][op]`.
fn parse_filter_key(key: &str) -> Result<(&str, FilterOp), ApiError> {
    let bad = || ApiError::bad_request("filter must look like filter[field] or filter[field][op]");
    let rest = key.strip_prefix("filter[").ok_or_else(bad)?;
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

/// Operator names, shared with GraphQL input fields.
pub fn parse_op(op: &str) -> Option<FilterOp> {
    Some(match op {
        "eq" => FilterOp::Eq,
        "ne" => FilterOp::Ne,
        "lt" => FilterOp::Lt,
        "lte" => FilterOp::Lte,
        "gt" => FilterOp::Gt,
        "gte" => FilterOp::Gte,
        "contains" => FilterOp::Contains,
        _ => return None,
    })
}

/// Operators each field supports. Media and everything that holds several
/// values cannot be filtered by.
pub fn ops_for(field: &Field) -> &'static [&'static str] {
    match field.field_type {
        ty if ty.is_text() || ty == FieldType::RichText => &["eq", "ne", "contains"],
        FieldType::Number | FieldType::Date | FieldType::DateTime => {
            &["eq", "ne", "lt", "lte", "gt", "gte"]
        }
        FieldType::Bool | FieldType::Reference => &["eq", "ne"],
        FieldType::Select if !field.options.multiple => &["eq", "ne"],
        _ => &[],
    }
}

fn op_name(op: FilterOp) -> &'static str {
    match op {
        FilterOp::Eq => "eq",
        FilterOp::Ne => "ne",
        FilterOp::Lt => "lt",
        FilterOp::Lte => "lte",
        FilterOp::Gt => "gt",
        FilterOp::Gte => "gte",
        FilterOp::Contains => "contains",
    }
}

/// Build a typed filter from a string operand (REST).
pub fn text_filter(def: &Field, op: FilterOp, raw: &str) -> Result<ItemFilter, ApiError> {
    let value = match def.field_type {
        FieldType::Number => FilterValue::Number(
            raw.parse::<f64>()
                .ok()
                .filter(|n| n.is_finite())
                .ok_or(ApiError::bad_request("filter value must be a number"))?,
        ),
        FieldType::Bool => FilterValue::Bool(match raw {
            "true" => true,
            "false" => false,
            _ => return Err(ApiError::bad_request("filter value must be true or false")),
        }),
        _ => FilterValue::Text(raw.to_owned()),
    };
    typed_filter(def, op, value).map_err(ApiError::bad_request)
}

/// Check operator and operand against the field type (REST and GraphQL).
pub fn typed_filter(
    def: &Field,
    op: FilterOp,
    value: FilterValue,
) -> Result<ItemFilter, &'static str> {
    if !ops_for(def).contains(&op_name(op)) {
        return Err("operator not supported for this field");
    }
    match (&value, def.field_type) {
        (FilterValue::Text(s), _) if s.len() > MAX_FILTER_VALUE_LEN => {
            return Err("filter value too long")
        }
        (FilterValue::Text(s), FieldType::Date) if !is_date(s) => {
            return Err("filter value must be a date YYYY-MM-DD")
        }
        (FilterValue::Text(s), FieldType::DateTime) if !s.get(..10).is_some_and(is_date) => {
            return Err("filter value must be a date or a time like 2026-01-31T09:00:00Z")
        }
        (FilterValue::Text(s), FieldType::Reference) if validate_id(s).is_err() => {
            return Err("filter value must be an id")
        }
        (FilterValue::Number(_), FieldType::Number) | (FilterValue::Bool(_), FieldType::Bool) => {}
        (FilterValue::Text(_), ty) if !matches!(ty, FieldType::Number | FieldType::Bool) => {}
        _ => return Err("filter value has the wrong type"),
    }
    Ok(ItemFilter {
        field: def.key.clone(),
        op,
        value,
    })
}

fn is_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
}

fn sort_code(sort: ItemSort) -> char {
    match sort {
        ItemSort::SlugAsc => 's',
        ItemSort::SlugDesc => 'S',
        ItemSort::UpdatedAsc => 'u',
        ItemSort::UpdatedDesc => 'U',
    }
}

/// Opaque cursor after `item` for `sort`.
pub fn encode_item_cursor(sort: ItemSort, item: &PublishedItem) -> String {
    URL_SAFE_NO_PAD.encode(format!(
        "{}:{}:{}",
        sort_code(sort),
        item.updated_at,
        item.slug
    ))
}

/// Decode and validate an item cursor. It must have been issued for `sort`.
pub fn decode_item_cursor(raw: &str, sort: ItemSort) -> Result<ItemCursor, &'static str> {
    const BAD: &str = "invalid cursor";
    let text = decode(raw).ok_or(BAD)?;
    let mut parts = text.splitn(3, ':');
    let (Some(code), Some(ts), Some(slug)) = (parts.next(), parts.next(), parts.next()) else {
        return Err(BAD);
    };
    if code.len() != 1 || !code.starts_with(sort_code(sort)) {
        return Err("cursor does not match sort");
    }
    let updated_at = ts.parse::<i64>().map_err(|_| BAD)?;
    validate_slug(slug, false).map_err(|_| BAD)?;
    Ok(ItemCursor {
        slug: slug.to_owned(),
        updated_at,
    })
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

/// Public JSON for an item: schema fields only, no status or owner data. Rich
/// text holds what a published page would show, also when it was stored before
/// it was cleaned on the way in.
pub fn item_json(item: &PublishedItem, fields: &[Field]) -> Value {
    let mut data = Map::new();
    for f in fields {
        if let Some(v) = item.data.get(&f.key) {
            let v = match v.as_str() {
                Some(html) if f.field_type == FieldType::RichText => {
                    Value::String(gesso_render::sanitize_rich_text(html))
                }
                _ => v.clone(),
            };
            data.insert(f.key.clone(), v);
        }
    }
    let mut out = Map::new();
    out.insert("id".into(), Value::String(item.id.clone()));
    out.insert("slug".into(), Value::String(item.slug.clone()));
    out.insert("updatedAt".into(), Value::from(item.updated_at));
    out.insert("data".into(), Value::Object(data));
    Value::Object(out)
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
        let item = PublishedItem {
            id: "x".into(),
            slug: "hello-world".into(),
            updated_at: 42,
            ..PublishedItem::default()
        };
        let c = encode_item_cursor(ItemSort::UpdatedDesc, &item);
        let back = decode_item_cursor(&c, ItemSort::UpdatedDesc).unwrap();
        assert_eq!(back.slug, "hello-world");
        assert_eq!(back.updated_at, 42);
        assert!(decode_item_cursor(&c, ItemSort::SlugAsc).is_err());
        let forged = URL_SAFE_NO_PAD.encode("s:0:' OR 1=1 --");
        assert!(decode_item_cursor(&forged, ItemSort::SlugAsc).is_err());
        assert!(decode_item_cursor("!!!", ItemSort::SlugAsc).is_err());
        assert!(decode_item_cursor(&"A".repeat(500), ItemSort::SlugAsc).is_err());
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
        ];
        let (p, _) = parse_list_params(
            &pairs(&[
                ("filter[title][contains]", "hi"),
                ("filter[price][gte]", "10"),
                ("filter[live]", "true"),
                ("sort", "-updatedAt"),
                ("limit", "5"),
            ]),
            Some(&schema),
        )
        .unwrap();
        assert_eq!(p.filters.len(), 3);
        assert_eq!(p.sort, ItemSort::UpdatedDesc);
        assert_eq!(p.limit, 5);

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
            ("status", "draft"),
        ] {
            assert!(
                parse_list_params(&pairs(&[bad]), Some(&schema)).is_err(),
                "{bad:?} must be rejected"
            );
        }
        let many: Vec<_> = (0..=MAX_FILTERS).map(|_| ("filter[title]", "x")).collect();
        assert!(parse_list_params(&pairs(&many), Some(&schema)).is_err());
        // Pages take no filters or sort.
        assert!(parse_list_params(&pairs(&[("sort", "slug")]), None).is_err());
    }
}
