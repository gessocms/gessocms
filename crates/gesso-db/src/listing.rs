//! The editor's list of items: search, filter, sort and page through drafts.
//!
//! The SQL text is built only from static fragments chosen by enums. Every
//! caller value, including the JSON path of a field, is a bound parameter.

use crate::items::{self, ItemRow};
use crate::targets::item_title;
use crate::{map_db_err, DbError};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use gesso_core::content::value;
use gesso_core::content::{Dir, Field, Filter, FilterOp, Item, SortKey};
use serde::Serialize;
use serde_json::Value;
use sqlx::{FromRow, QueryBuilder, Row, Sqlite, SqliteConnection};

/// Most items on one page of the list.
pub const MAX_LIMIT: i64 = 200;
/// Longest search text and filter value, in bytes.
const MAX_TEXT: usize = 256;

/// Where an item stands. Each item is in exactly one state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Not on the site.
    Draft,
    /// On the site as it is in the draft.
    Published,
    /// On the site, with edits that are not.
    Changed,
    Trashed,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Published => "published",
            Self::Changed => "changed",
            Self::Trashed => "trashed",
        }
    }

    pub fn of(item: &Item) -> Self {
        if item.deleted_at.is_some() {
            Self::Trashed
        } else if item.live.is_none() {
            Self::Draft
        } else if item.has_unpublished_edits() {
            Self::Changed
        } else {
            Self::Published
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        [Self::Draft, Self::Published, Self::Changed, Self::Trashed]
            .into_iter()
            .find(|state| state.as_str() == s)
    }
}

const STATE: &str = "CASE WHEN i.deleted_at IS NOT NULL THEN 'trashed'
    WHEN i.published_at IS NULL THEN 'draft'
    WHEN i.slug <> i.published_slug OR i.data_json <> i.published_data_json
      OR i.seo_json <> i.published_seo_json THEN 'changed'
    ELSE 'published' END";

#[derive(Debug, Clone, Default)]
pub struct Query<'a> {
    pub collection_id: &'a str,
    /// `None` for everything outside the trash.
    pub state: Option<State>,
    /// Matches the slug and every text of the draft.
    pub text: &'a str,
    /// Fields of the draft, or `$slug`, `$title`, `$created_at`, `$updated_at`,
    /// `$published_at` and `$author` (a user id).
    pub filters: &'a [Filter],
    /// `None` for the last edited first.
    pub sort: Option<SortKey>,
    /// [`Page::next`] of the page before.
    pub after: Option<&'a str>,
    pub limit: i64,
}

/// One row of the list.
#[derive(Debug, Clone, PartialEq)]
pub struct Listed {
    pub item: Item,
    pub title: String,
    pub state: String,
    /// Name of the person who made it.
    pub author: Option<String>,
    /// When a waiting schedule publishes it.
    pub scheduled_for: Option<String>,
    /// `in_review`, `changes_requested` or `approved`.
    pub review: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    pub items: Vec<Listed>,
    /// Items that match, on all pages.
    pub total: i64,
    pub next: Option<String>,
}

/// SQL for a key somebody sorts or filters by, or the reason it is refused.
enum Key<'a> {
    Sql(&'static str),
    Field(&'a Field),
}

fn key<'a>(raw: &str, fields: &'a [Field]) -> Result<Key<'a>, DbError> {
    let sql = match raw {
        "$slug" => "i.slug",
        "$title" => concat!("substr(", item_title!(), ", 1, 200) COLLATE NOCASE"),
        "$created_at" => "i.created_at",
        "$updated_at" => "i.updated_at",
        "$published_at" => "i.first_published_at",
        "$position" => "i.position",
        "$author" => "i.created_by",
        _ => {
            let field = fields.iter().find(|f| f.key == raw);
            return field
                .map(Key::Field)
                .ok_or_else(|| refused(format!("There is no field \"{raw}\".")));
        }
    };
    Ok(Key::Sql(sql))
}

fn refused(message: String) -> DbError {
    DbError::Refused {
        field: "filter",
        message,
    }
}

fn is_time(raw: &str) -> bool {
    matches!(raw, "$created_at" | "$updated_at" | "$published_at")
}

fn path(field: &Field) -> String {
    format!("$.\"{}\"", field.key)
}

fn bind(qb: &mut QueryBuilder<Sqlite>, value: &Value) -> Result<(), DbError> {
    match value {
        Value::String(s) if s.len() > MAX_TEXT => {
            return Err(refused("This value is too long.".into()));
        }
        Value::String(s) => qb.push_bind(s.clone()),
        Value::Bool(b) => qb.push_bind(i64::from(*b)),
        Value::Number(n) => match n.as_i64() {
            Some(n) => qb.push_bind(n),
            None => qb.push_bind(n.as_f64().unwrap_or_default()),
        },
        _ => {
            return Err(refused(
                "Filter by text, a number or true and false.".into(),
            ))
        }
    };
    Ok(())
}

/// Milliseconds of a date or time, for the columns that hold them.
fn millis(value: &Value) -> Result<Value, DbError> {
    if value.is_i64() {
        return Ok(value.clone());
    }
    let day = value.as_str().map(|s| match value::is_date(s) {
        true => format!("{s}T00:00:00Z"),
        false => s.to_owned(),
    });
    day.as_deref()
        .and_then(value::to_utc)
        .and_then(|utc| value::ms_from_utc(&utc))
        .map(Value::from)
        .ok_or_else(|| refused("Use a date like 2026-12-31.".into()))
}

fn push_filter(
    qb: &mut QueryBuilder<Sqlite>,
    filter: &Filter,
    fields: &[Field],
) -> Result<(), DbError> {
    let compare = match filter.op {
        FilterOp::Gt => " > ",
        FilterOp::Gte => " >= ",
        FilterOp::Lt => " < ",
        FilterOp::Lte => " <= ",
        _ => " = ",
    };
    qb.push(" AND ");
    match key(&filter.field, fields)? {
        Key::Sql(sql) => {
            let value = if is_time(&filter.field) && filter.op.takes_value() {
                millis(&filter.value)?
            } else {
                filter.value.clone()
            };
            match filter.op {
                FilterOp::Empty => {
                    qb.push(sql).push(" IS NULL");
                }
                FilterOp::NotEmpty => {
                    qb.push(sql).push(" IS NOT NULL");
                }
                FilterOp::Contains => {
                    qb.push("instr(lower(").push(sql).push("), lower(");
                    bind(qb, &value)?;
                    qb.push(")) > 0");
                }
                FilterOp::Ne => {
                    qb.push(sql).push(" IS NOT ");
                    bind(qb, &value)?;
                }
                _ => {
                    qb.push(sql).push(compare);
                    bind(qb, &value)?;
                }
            }
        }
        // One row for a plain value and one for each entry of a list, so "is"
        // also finds a tag among several.
        Key::Field(field) => {
            let not = matches!(filter.op, FilterOp::Ne | FilterOp::Empty);
            qb.push(if not { "NOT EXISTS (" } else { "EXISTS (" });
            qb.push("SELECT 1 FROM json_each(i.data_json, ")
                .push_bind(path(field))
                .push(") e WHERE ");
            match filter.op {
                FilterOp::Empty | FilterOp::NotEmpty => {
                    qb.push("e.value IS NOT NULL AND e.value <> ''");
                }
                FilterOp::Contains => {
                    qb.push("instr(lower(e.value), lower(");
                    bind(qb, &filter.value)?;
                    qb.push(")) > 0");
                }
                _ => {
                    qb.push("e.value").push(compare);
                    bind(qb, &filter.value)?;
                }
            }
            qb.push(")");
        }
    }
    Ok(())
}

fn push_where(
    qb: &mut QueryBuilder<Sqlite>,
    query: &Query<'_>,
    fields: &[Field],
) -> Result<(), DbError> {
    qb.push(" WHERE i.collection_id = ")
        .push_bind(query.collection_id.to_owned());
    match query.state {
        Some(state) => {
            qb.push(" AND ")
                .push(STATE)
                .push(" = ")
                .push_bind(state.as_str());
        }
        None => {
            qb.push(" AND i.deleted_at IS NULL");
        }
    }
    let text = query.text.trim();
    if !text.is_empty() {
        if text.len() > MAX_TEXT {
            return Err(refused("This search is too long.".into()));
        }
        qb.push(" AND (instr(i.slug, lower(")
            .push_bind(text.to_owned())
            .push(")) > 0 OR EXISTS (SELECT 1 FROM json_tree(i.data_json) j WHERE j.type = 'text' AND instr(lower(j.atom), lower(")
            .push_bind(text.to_owned())
            .push(")) > 0))");
    }
    for filter in query.filters {
        push_filter(qb, filter, fields)?;
    }
    Ok(())
}

/// The value a page is sorted by, never NULL and never long, so that a cursor
/// can name it.
fn push_order_key(qb: &mut QueryBuilder<Sqlite>, key: &Key<'_>) {
    match key {
        Key::Sql(sql) => {
            qb.push("ifnull(").push(*sql).push(", '')");
        }
        Key::Field(field) if field.field_type.is_text() => {
            qb.push("substr(ifnull(json_extract(i.data_json, ")
                .push_bind(path(field))
                .push("), ''), 1, 200) COLLATE NOCASE");
        }
        Key::Field(field) => {
            qb.push("ifnull(json_extract(i.data_json, ")
                .push_bind(path(field))
                .push("), '') COLLATE NOCASE");
        }
    }
}

pub async fn list_in(
    conn: &mut SqliteConnection,
    query: &Query<'_>,
    fields: &[Field],
) -> Result<Page, DbError> {
    let limit = query.limit.clamp(1, MAX_LIMIT);
    let mut count = QueryBuilder::<Sqlite>::new(
        "SELECT count(*) FROM items i JOIN collections c ON c.id = i.collection_id",
    );
    push_where(&mut count, query, fields)?;
    let total: i64 = count
        .build_query_scalar()
        .fetch_one(&mut *conn)
        .await
        .map_err(map_db_err)?;

    let sort = query
        .sort
        .clone()
        .unwrap_or_else(|| SortKey::desc("$updated_at"));
    let by = key(&sort.field, fields).map_err(|err| match err {
        DbError::Refused { message, .. } => DbError::Refused {
            field: "sort",
            message,
        },
        other => other,
    })?;
    if matches!(&by, Key::Field(f) if !f.field_type.sorts()) {
        return Err(refused(format!(
            "Items cannot be sorted by \"{}\".",
            sort.field
        )));
    }
    let mut qb = QueryBuilder::<Sqlite>::new(concat!(
        items::columns!("SELECT", ","),
        item_title!(),
        " AS title, s.publish_at, a.status AS review,
          coalesce(u.display_name, u.name) AS author, "
    ));
    qb.push(STATE).push(" AS state, ");
    push_order_key(&mut qb, &by);
    qb.push(
        " AS order_key FROM items i JOIN collections c ON c.id = i.collection_id
          LEFT JOIN schedules s ON s.target_id = i.id AND s.status = 'pending'
          LEFT JOIN approvals a ON a.target_id = i.id AND a.status <> 'draft'
          LEFT JOIN users u ON u.id = i.created_by",
    );
    push_where(&mut qb, query, fields)?;
    let down = sort.dir == Dir::Desc;
    if let Some(after) = query.after {
        let (value, id) = decode(after, &sort).ok_or_else(|| DbError::Refused {
            field: "after",
            message: "This cursor does not belong to this list.".into(),
        })?;
        qb.push(" AND ((");
        push_order_key(&mut qb, &by);
        qb.push(if down { ", i.id) < (" } else { ", i.id) > (" });
        match value {
            Value::String(s) => qb.push_bind(s),
            value => {
                bind(&mut qb, &value)?;
                &mut qb
            }
        };
        qb.push(", ").push_bind(id).push("))");
    }
    qb.push(if down {
        " ORDER BY order_key DESC, i.id DESC LIMIT "
    } else {
        " ORDER BY order_key ASC, i.id ASC LIMIT "
    });
    qb.push_bind(limit + 1);
    let mut rows = qb.build().fetch_all(conn).await.map_err(map_db_err)?;
    let more = rows.len() as i64 > limit;
    rows.truncate(usize::try_from(limit).unwrap_or(0));
    let next = match rows.last().filter(|_| more) {
        Some(row) => Some(encode(&order_value(row)?, row.try_get("id")?, &sort)),
        None => None,
    };
    let mut out = Vec::with_capacity(rows.len());
    for row in &rows {
        out.push(Listed {
            title: row.try_get("title")?,
            state: row.try_get("state")?,
            scheduled_for: row.try_get("publish_at")?,
            review: row.try_get("review")?,
            author: row.try_get("author")?,
            item: items::to_item(ItemRow::from_row(row)?)?,
        });
    }
    Ok(Page {
        items: out,
        total,
        next,
    })
}

fn order_value(row: &sqlx::sqlite::SqliteRow) -> Result<Value, DbError> {
    if let Ok(n) = row.try_get::<i64, _>("order_key") {
        return Ok(n.into());
    }
    if let Ok(n) = row.try_get::<f64, _>("order_key") {
        return Ok(n.into());
    }
    Ok(row.try_get::<String, _>("order_key")?.into())
}

fn encode(value: &Value, id: &str, sort: &SortKey) -> String {
    URL_SAFE_NO_PAD.encode(serde_json::json!([sort.field, sort.dir, value, id]).to_string())
}

fn decode(raw: &str, sort: &SortKey) -> Option<(Value, String)> {
    let bytes = URL_SAFE_NO_PAD.decode(raw).ok()?;
    let (field, dir, value, id): (String, Dir, Value, String) =
        serde_json::from_slice(&bytes).ok()?;
    (field == sort.field && dir == sort.dir).then_some((value, id))
}

/// Items of a collection by where they stand.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Counts {
    pub draft: i64,
    pub published: i64,
    pub changed: i64,
    pub trashed: i64,
}

pub async fn counts_in(
    conn: &mut SqliteConnection,
    collection_id: &str,
) -> Result<Counts, DbError> {
    let mut qb = QueryBuilder::<Sqlite>::new("SELECT ");
    qb.push(STATE)
        .push(" AS state, count(*) FROM items i WHERE i.collection_id = ")
        .push_bind(collection_id)
        .push(" GROUP BY state");
    let rows: Vec<(String, i64)> = qb.build_query_as().fetch_all(conn).await?;
    let of = |state: State| {
        let row = rows.iter().find(|(name, _)| name == state.as_str());
        row.map_or(0, |(_, n)| *n)
    };
    Ok(Counts {
        draft: of(State::Draft),
        published: of(State::Published),
        changed: of(State::Changed),
        trashed: of(State::Trashed),
    })
}

/// An item in a picker, or behind a reference.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    pub id: String,
    pub collection_id: String,
    pub title: String,
    pub slug: String,
    pub state: String,
}

/// Name these items, whatever state they are in. Ids of other sites and of
/// nothing are left out.
pub async fn choices_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    ids: &[String],
) -> Result<Vec<Choice>, DbError> {
    let mut qb = QueryBuilder::<Sqlite>::new(concat!(
        "SELECT i.id, i.collection_id, i.slug, ",
        item_title!(),
        " AS title, "
    ));
    qb.push(STATE)
        .push(" AS state FROM items i JOIN collections c ON c.id = i.collection_id WHERE c.site_id = ")
        .push_bind(site_id)
        .push(" AND i.id IN (SELECT value FROM json_each(")
        .push_bind(serde_json::to_string(ids)?)
        .push("))");
    Ok(qb.build_query_as().fetch_all(conn).await?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::items::tests::{field, posts, Posts};
    use crate::published;
    use gesso_core::content::{FieldType, ItemStatus};
    use serde_json::json;

    async fn world() -> Posts {
        let posts = posts(vec![
            field("title", FieldType::Text, json!({})),
            field("rank", FieldType::Number, json!({})),
            field(
                "tags",
                FieldType::Select,
                json!({ "multiple": true, "options": [{ "value": "a" }, { "value": "b" }] }),
            ),
            field("on", FieldType::Bool, json!({})),
        ])
        .await;
        for (slug, status, data) in [
            (
                "one",
                "published",
                json!({ "title": "Apple", "rank": 3, "tags": ["a"] }),
            ),
            (
                "two",
                "draft",
                json!({ "title": "banana", "rank": 1.5, "tags": ["a", "b"] }),
            ),
            (
                "three",
                "published",
                json!({ "title": "Cherry", "on": true }),
            ),
            ("four", "draft", json!({ "title": "apple pie", "rank": 3 })),
        ] {
            let status: ItemStatus = status.parse().unwrap();
            posts.add(slug, status, data).await;
        }
        posts
    }

    async fn slugs(posts: &Posts, query: Query<'_>) -> Vec<String> {
        let query = Query {
            collection_id: &posts.collection.id,
            limit: if query.limit == 0 { 50 } else { query.limit },
            ..query
        };
        let mut conn = posts.pool.acquire().await.unwrap();
        let page = list_in(&mut conn, &query, &posts.fields).await.unwrap();
        page.items.into_iter().map(|i| i.item.slug).collect()
    }

    #[tokio::test]
    async fn filters_and_searches() {
        let posts = world().await;
        let filter = |field: &str, op: &str, value: Value| -> Vec<Filter> {
            let filter = json!({ "field": field, "op": op, "value": value });
            vec![serde_json::from_value(filter).unwrap()]
        };
        for (filters, wanted) in [
            (filter("tags", "eq", json!("a")), vec!["one", "two"]),
            (
                filter("tags", "ne", json!("b")),
                vec!["four", "one", "three"],
            ),
            (
                filter("title", "contains", json!("APPLE")),
                vec!["four", "one"],
            ),
            (filter("rank", "gte", json!(3)), vec!["four", "one"]),
            (filter("rank", "lt", json!(2)), vec!["two"]),
            (filter("rank", "empty", Value::Null), vec!["three"]),
            (filter("on", "eq", json!(true)), vec!["three"]),
            (
                filter("$slug", "ne", json!("one")),
                vec!["four", "three", "two"],
            ),
            (
                filter("$published_at", "not_empty", Value::Null),
                vec!["one", "three"],
            ),
            (filter("$created_at", "lt", json!("2000-01-01")), vec![]),
        ] {
            let query = Query {
                filters: &filters,
                sort: Some(SortKey::asc("$slug")),
                ..Query::default()
            };
            assert_eq!(slugs(&posts, query).await, wanted, "{filters:?}");
        }
        let search = |text| Query {
            text,
            sort: Some(SortKey::asc("$slug")),
            ..Query::default()
        };
        assert_eq!(slugs(&posts, search("pie")).await, ["four"]);
        assert_eq!(slugs(&posts, search("THREE")).await, ["three"]);
        assert!(slugs(&posts, search("' OR 1=1 --")).await.is_empty());
    }

    #[tokio::test]
    async fn every_sort_pages_through_all_items_once() {
        let posts = world().await;
        for (key, wanted) in [
            ("title", ["one", "four", "two", "three"]),
            ("$title", ["one", "four", "two", "three"]),
            ("rank", ["two", "one", "four", "three"]),
            ("$position", ["one", "two", "three", "four"]),
        ] {
            for dir in [Dir::Asc, Dir::Desc] {
                let sort = SortKey {
                    field: key.into(),
                    dir,
                };
                let mut wanted = wanted.map(str::to_owned).to_vec();
                if dir == Dir::Desc {
                    wanted.reverse();
                }
                let mut seen = Vec::new();
                let mut after = None;
                loop {
                    let mut conn = posts.pool.acquire().await.unwrap();
                    let query = Query {
                        collection_id: &posts.collection.id,
                        sort: Some(sort.clone()),
                        after: after.as_deref(),
                        limit: 1,
                        ..Query::default()
                    };
                    let page = list_in(&mut conn, &query, &posts.fields).await.unwrap();
                    assert_eq!(page.total, 4);
                    seen.extend(page.items.into_iter().map(|i| i.item.slug));
                    after = page.next;
                    if after.is_none() {
                        break;
                    }
                }
                assert_eq!(seen, wanted, "{key} {dir:?}");
            }
        }
        // A cursor of another order is refused, not misread.
        let mut conn = posts.pool.acquire().await.unwrap();
        let cursor = encode(&json!("x"), "y", &SortKey::asc("title"));
        let query = Query {
            collection_id: &posts.collection.id,
            after: Some(&cursor),
            limit: 1,
            ..Query::default()
        };
        assert!(list_in(&mut conn, &query, &posts.fields).await.is_err());
    }

    #[tokio::test]
    async fn each_item_is_in_one_state() {
        let posts = world().await;
        let mut one = posts.get("one").await;
        one.data.insert("rank".into(), json!(4));
        posts.save(&one).await;
        let four = posts.get("four").await.id;
        let mut tx = crate::begin_immediate(&posts.pool).await.unwrap();
        items::trash_in(&mut tx, &four).await.unwrap();
        tx.commit().await.unwrap();
        for (state, wanted) in [
            (Some(State::Draft), vec!["two"]),
            (Some(State::Published), vec!["three"]),
            (Some(State::Changed), vec!["one"]),
            (Some(State::Trashed), vec!["four"]),
            (None, vec!["one", "three", "two"]),
        ] {
            let query = Query {
                state,
                sort: Some(SortKey::asc("$slug")),
                ..Query::default()
            };
            assert_eq!(slugs(&posts, query).await, wanted, "{state:?}");
        }
        published::publish_item(&posts.pool, &one.id).await.unwrap();
        let mut conn = posts.pool.acquire().await.unwrap();
        let ids = [one.id.clone(), "nothing".into()];
        let site = &posts.collection.site_id;
        let named = choices_in(&mut conn, site, &ids).await.unwrap();
        assert_eq!(named.len(), 1);
        assert_eq!((&*named[0].title, &*named[0].state), ("Apple", "published"));
    }
}
