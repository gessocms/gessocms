//! The editor's list of items: search, filter, sort and page through drafts.
//!
//! The SQL text is built only from static fragments chosen by enums. Every
//! caller value, including the JSON path of a field, is a bound parameter.

use crate::items::{self, ItemRow};
use crate::own_roles::{listed, Within};
use crate::standing::{
    self, changed_items, item_changed, page_changed, ready, standing_columns, standing_joins,
    Standing,
};
use crate::stop::Watch;
use crate::targets::{item_title, short_title};
use crate::{map_db_err, translations, DbError, MAX_PAGE_BYTES};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use futures_util::TryStreamExt;
use gesso_core::content::binding::MAX_FILTERS;
use gesso_core::content::value;
use gesso_core::content::{Dir, Field, FieldType, Filter, FilterOp, Item, SortKey, Target};
use gesso_core::reach::Reach;
use serde::Serialize;
use serde_json::Value;
use sqlx::{AssertSqlSafe, FromRow, QueryBuilder, Row, Sqlite, SqliteConnection};

/// Most items on one page of the list.
pub const MAX_LIMIT: i64 = 200;
/// Longest search text and filter value, in bytes.
const MAX_TEXT: usize = 256;
/// Most characters of a text in a table.
const SHORT: usize = 500;
/// Most bytes of rows or free data in a table.
const MAX_CELL: usize = 8 * 1024;

/// One word for where an item stands, and the filters of a list. What visitors
/// see and what waits are two facts ([`Standing`]), so the filters overlap: a
/// live item with a planned change is live, changed and scheduled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Not on the site and not planned.
    Draft,
    /// Everything that visitors see, whatever its draft says.
    Live,
    /// On the site as it is in the draft. As a filter the same as `Live`.
    Published,
    /// On the site, with edits that are not, planned or not.
    Changed,
    Trashed,
    /// Goes live at a time that somebody chose, whether it is live already or
    /// not.
    Scheduled,
    /// Approved, and waiting for somebody to publish it.
    Approved,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Live => "live",
            Self::Published => "published",
            Self::Changed => "changed",
            Self::Trashed => "trashed",
            Self::Scheduled => "scheduled",
            Self::Approved => "approved",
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
        use State::*;
        let mut all = [
            Draft, Live, Published, Changed, Trashed, Scheduled, Approved,
        ]
        .into_iter();
        all.find(|state| state.as_str() == s)
    }
}

/// The word for one row: never `live` or `scheduled`, which are said beside it.
const STATE: &str = concat!(
    "CASE WHEN i.deleted_at IS NOT NULL THEN 'trashed' WHEN i.published_at IS NULL THEN 'draft' WHEN ",
    item_changed!(),
    " THEN 'changed' ELSE 'published' END"
);

macro_rules! planned {
    () => {
        "(i.id IN (SELECT target_id FROM schedules WHERE status = 'pending'))"
    };
}

/// SQL that picks the items of a filter.
fn picks(state: State) -> &'static str {
    match state {
        State::Trashed => "i.deleted_at IS NOT NULL",
        State::Live | State::Published => "i.deleted_at IS NULL AND i.published_at IS NOT NULL",
        State::Changed => concat!("i.id IN (", changed_items!(), ")"),
        State::Scheduled => concat!("i.deleted_at IS NULL AND ", planned!()),
        State::Approved => concat!("i.id IN (", ready!(), ")"),
        State::Draft => concat!(
            "i.deleted_at IS NULL AND i.published_at IS NULL AND NOT ",
            planned!()
        ),
    }
}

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
    /// Rows to skip, for a table that is scrolled to its middle. Not used
    /// together with `after`.
    pub offset: i64,
    pub limit: i64,
    pub want: Want<'a>,
    /// Only what is in this part of the site.
    pub reach: Reach,
    /// Only these ids, for a list that is read to its end: see [`ids_in`].
    pub among: Option<&'a [String]>,
}

/// How much of its content each item of a page brings along.
#[derive(Debug, Clone, Copy, Default)]
pub enum Want<'a> {
    /// All of the draft. The page is shorter than its limit when its items are
    /// long.
    #[default]
    Whole,
    /// These fields, as a table shows them: the start of a text, and nothing
    /// of rows and free data that are too long for a cell.
    Cells(&'a [&'a str]),
}

/// One row of the list.
#[derive(Debug, Clone, PartialEq)]
pub struct Listed {
    /// With an empty live version: the state already says how it differs.
    pub item: Item,
    pub title: String,
    pub state: String,
    pub standing: Standing,
    /// Name of the person who made it.
    pub author: Option<String>,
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

/// The text that another one has to contain.
fn part(value: &Value) -> Result<&str, DbError> {
    match value.as_str() {
        Some(text) if text.len() > MAX_TEXT => Err(refused("This value is too long.".into())),
        Some(text) => Ok(text),
        None => Err(refused("Look for a text.".into())),
    }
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
                FilterOp::Contains => push_found(qb, &Text::Sql(sql), part(&value)?),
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
                FilterOp::Contains => push_found(qb, &Text::Sql("e.value"), part(&filter.value)?),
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
    let some = query.reach.items_of("i", query.collection_id);
    match query.among {
        // The `+` keeps SQLite from going through the whole collection for them.
        Some(ids) => qb
            .push(" WHERE i.id IN (SELECT value FROM json_each(")
            .push_bind(serde_json::to_string(ids)?)
            .push(")) AND +i.collection_id = "),
        // Neither for the few that somebody may see of it.
        None if some.is_some() => qb.push(" WHERE +i.collection_id = "),
        None => qb.push(" WHERE i.collection_id = "),
    };
    qb.push_bind(query.collection_id.to_owned());
    if let Some(some) = some {
        qb.push(" AND ").push(some);
    }
    match query.state {
        Some(state) => {
            qb.push(" AND ").push(picks(state));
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
        for word in words(text) {
            qb.push(" AND (");
            push_found(qb, &Text::Sql("i.slug"), word);
            qb.push(" OR (");
            push_may_have(qb, word);
            qb.push("(0");
            for field in fields.iter().filter(|field| has_words(field.field_type)) {
                qb.push(" OR ");
                if matches!(field.field_type, FieldType::Repeater | FieldType::Json) {
                    qb.push("EXISTS (SELECT 1 FROM json_tree(i.data_json, ")
                        .push_bind(path(field))
                        .push(") j WHERE j.type = 'text' AND ");
                    push_found(qb, &Text::Sql("j.atom"), word);
                    qb.push(")");
                } else {
                    push_found(qb, &Text::Field(path(field)), word);
                }
            }
            qb.push(")))");
        }
    }
    if query.filters.len() > MAX_FILTERS {
        return Err(refused(format!(
            "A list can have {MAX_FILTERS} filters at most."
        )));
    }
    for filter in query.filters {
        push_filter(qb, filter, fields)?;
    }
    Ok(())
}

/// People search for words, not for ids of other items and names of files.
fn has_words(kind: FieldType) -> bool {
    use FieldType::*;
    matches!(
        kind,
        Text | LongText | RichText | Url | Email | Select | Repeater | Json
    )
}

/// Most words of a search that are looked for.
const MAX_WORDS: usize = 8;

/// The words of a search. An item has to have all of them, in any order.
fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split_whitespace().take(MAX_WORDS)
}

/// Where a word is looked for.
enum Text<'a> {
    Sql(&'a str),
    /// The JSON path of a field.
    Field(String),
}

/// How a word is looked for, with the letters of ASCII small. `lower()` of SQLite
/// knows only those, so a word with others is looked for as it stands in a
/// sentence, at its start and in capitals.
fn spellings(word: &str) -> Vec<String> {
    let small = word.to_lowercase();
    let mut spellings = vec![small.clone()];
    if !small.is_ascii() {
        let mut letters = small.chars();
        let first = letters.next().map(|c| c.to_uppercase().collect::<String>());
        let start = first.unwrap_or_default() + letters.as_str();
        for other in [start, small.to_uppercase()] {
            let other = other.to_ascii_lowercase();
            if !spellings.contains(&other) {
                spellings.push(other);
            }
        }
    }
    spellings
}

/// That the fields of an item can have this word, for a look at each of them only
/// then: `data_json` as it is stored has it too, and to take it apart is most of
/// the work. A word that JSON writes in another way is not looked for like this,
/// nor a short one, which nearly every text has.
fn push_may_have(qb: &mut QueryBuilder<Sqlite>, word: &str) {
    let other = |c: char| c.is_control() || matches!(c, '"' | '\\');
    if word.len() < 3 || word.contains(other) {
        return;
    }
    qb.push("(");
    for (i, spelling) in spellings(word).into_iter().enumerate() {
        // LIKE takes the letters of ASCII as equal in both sizes, as `lower()` does.
        let plain = spelling.replace('%', "\\%").replace('_', "\\_");
        qb.push(if i == 0 { "" } else { " OR " })
            .push("i.data_json LIKE ")
            .push_bind(format!("%{plain}%"))
            .push(" ESCAPE '\\'");
    }
    qb.push(") AND ");
}

/// That a text has this word, in capitals or not.
fn push_found(qb: &mut QueryBuilder<Sqlite>, text: &Text<'_>, word: &str) {
    qb.push("(");
    for (i, spelling) in spellings(word).into_iter().enumerate() {
        qb.push(if i == 0 { "" } else { " OR " })
            .push("instr(lower(");
        match text {
            Text::Sql(sql) => qb.push(*sql),
            Text::Field(path) => qb
                .push("json_extract(i.data_json, ")
                .push_bind(path.clone())
                .push(")"),
        };
        qb.push("), ").push_bind(spelling).push(") > 0");
    }
    qb.push(")");
}

/// Whether a list is all of a collection, sorted by something in its fields.
/// `draft_items` has the short values of them all, so nobody reads the long ones.
fn is_short(query: &Query<'_>, sort: &SortKey, by: &Key<'_>) -> bool {
    (matches!(by, Key::Field(_)) || sort.field == "$title")
        && query.state.is_none()
        && query.text.trim().is_empty()
        && query.filters.is_empty()
        && query.among.is_none()
        && query.reach.has_collection(query.collection_id)
}

/// `SELECT id, key FROM` and `WHERE` of a list that [`is_short`], with `name` for
/// the key.
fn push_short(qb: &mut QueryBuilder<Sqlite>, query: &Query<'_>, by: &Key<'_>, name: &str) {
    qb.push("SELECT d.item_id AS id, ");
    push_short_key(qb, by);
    qb.push(" AS ")
        .push(name)
        .push(
            " FROM draft_items d JOIN collections c ON c.id = d.collection_id
              WHERE d.collection_id = ",
        )
        .push_bind(query.collection_id.to_owned());
}

/// What [`push_order_key`] gives, for a row `d` of `draft_items`.
fn push_short_key(qb: &mut QueryBuilder<Sqlite>, by: &Key<'_>) {
    let Key::Field(field) = by else {
        qb.push(concat!(
            "substr(",
            short_title!(),
            ", 1, 200) COLLATE NOCASE"
        ));
        return;
    };
    let path = path(field);
    let text = field.field_type.is_text();
    qb.push(if text { "substr(ifnull(" } else { "ifnull(" })
        .push("iif(json_extract(d.short_json, ")
        .push_bind(path.clone())
        .push(") = '{}', (SELECT json_extract(i.data_json, ")
        .push_bind(path.clone())
        .push(") FROM items i WHERE i.id = d.item_id), json_extract(d.short_json, ")
        .push_bind(path)
        .push(if text {
            ")), ''), 1, 200) COLLATE NOCASE"
        } else {
            ")), '') COLLATE NOCASE"
        });
}

/// The value a page is sorted by, never NULL and never long, so that a cursor
/// can name it. `walks` is for a list that is read in the order of an index
/// ([`walks`]), which SQLite only does for the column as it is.
fn push_order_key(qb: &mut QueryBuilder<Sqlite>, key: &Key<'_>, walks: bool) {
    match key {
        Key::Sql(sql) if walks => {
            qb.push(*sql);
        }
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

/// Whether items are sorted by a column with an index that is never NULL.
fn has_index(sort: &SortKey) -> bool {
    matches!(&*sort.field, "$updated_at" | "$slug" | "$position")
}

/// Whether a page is read in the order of an index, up to its last row, instead
/// of sorting all `total` that match. These columns have an index and are never
/// NULL. With a filter of our own columns another index can lead to a few items
/// at once, and walking past all others would be slower. The same goes for a
/// state, unless `most` of the collection is in it. It also walks past what is in
/// the trash: with most of a collection there, what is left is found faster by
/// sorting it. That is certain only when all of it fits on a page.
fn walks(query: &Query<'_>, sort: &SortKey, limit: i64, total: i64, most: bool) -> bool {
    total > limit
        && has_index(sort)
        && (query.state.is_none() || most)
        && !query.filters.iter().any(|f| f.field.starts_with('$'))
}

/// Whether at least half of a collection, with its trash, is in the state that
/// `query` asks for. To sort an item costs more than to walk past two.
async fn most_in(
    conn: &mut SqliteConnection,
    query: &Query<'_>,
    total: i64,
) -> Result<bool, DbError> {
    let by_date = matches!(
        query.state,
        Some(State::Live | State::Published | State::Draft)
    );
    if !by_date || query.among.is_some() {
        return Ok(false);
    }
    let all: i64 = sqlx::query_scalar("SELECT count(*) FROM items WHERE collection_id = ?")
        .bind(query.collection_id)
        .fetch_one(conn)
        .await?;
    Ok(total >= all - total)
}

/// What a list is sorted by.
fn order<'a>(query: &Query<'_>, fields: &'a [Field]) -> Result<(SortKey, Key<'a>), DbError> {
    let sort = query
        .sort
        .clone()
        .unwrap_or_else(|| SortKey::desc("$updated_at"));
    let refused = |message| DbError::Refused {
        field: "sort",
        message,
    };
    let by = key(&sort.field, fields).map_err(|err| match err {
        DbError::Refused { message, .. } => refused(message),
        other => other,
    })?;
    if matches!(&by, Key::Field(f) if !f.field_type.sorts()) {
        return Err(refused(format!(
            "Items cannot be sorted by \"{}\".",
            sort.field
        )));
    }
    Ok((sort, by))
}

/// That an item comes after the last one of the page before. `row` writes what
/// the list is sorted by, and the id.
fn push_after(
    qb: &mut QueryBuilder<Sqlite>,
    after: &str,
    sort: &SortKey,
    row: impl FnOnce(&mut QueryBuilder<Sqlite>),
) -> Result<(), DbError> {
    let (value, last) = decode(after, sort).ok_or_else(|| DbError::Refused {
        field: "after",
        message: "This cursor does not belong to this list.".into(),
    })?;
    qb.push("((");
    row(qb);
    qb.push(match sort.dir {
        Dir::Desc => ") < (",
        Dir::Asc => ") > (",
    });
    match value {
        Value::String(s) => {
            qb.push_bind(s);
        }
        value => bind(qb, &value)?,
    }
    qb.push(", ").push_bind(last).push("))");
    Ok(())
}

/// The start of the SQL for a page, without its last bracket: the ids in order,
/// one more than `limit`. Sorting whole articles is slow, so their rows come after.
fn picked(
    query: &Query<'_>,
    fields: &[Field],
    limit: i64,
    (total, most): (i64, bool),
) -> Result<QueryBuilder<Sqlite>, DbError> {
    let (sort, by) = order(query, fields)?;
    let walks = walks(query, &sort, limit, total, most);
    let short = is_short(query, &sort, &by);
    let mut qb = QueryBuilder::<Sqlite>::new("WITH picked AS (");
    if short {
        push_short(&mut qb, query, &by, "order_key");
    } else {
        qb.push("SELECT i.id, ");
        push_order_key(&mut qb, &by, walks);
        qb.push(" AS order_key FROM items i JOIN collections c ON c.id = i.collection_id");
        push_where(&mut qb, query, fields)?;
    }
    let id = if short { "d.item_id" } else { "i.id" };
    let down = sort.dir == Dir::Desc;
    if let Some(after) = query.after {
        qb.push(" AND ");
        push_after(&mut qb, after, &sort, |qb| {
            match short {
                true => push_short_key(qb, &by),
                false => push_order_key(qb, &by, walks),
            }
            qb.push(", ").push(id);
        })?;
    }
    let dir = if down { " DESC" } else { " ASC" };
    qb.push(" ORDER BY order_key").push(dir).push(", ").push(id);
    qb.push(dir).push(" LIMIT ");
    qb.push_bind(limit + 1);
    if query.after.is_none() && query.offset > 0 {
        qb.push(" OFFSET ").push_bind(query.offset);
    }
    Ok(qb)
}

/// The ids of a whole list, in its order. Whoever reads a list to its end takes
/// them first, and then the items of a few at a time with [`Query::among`]: most
/// orders have no index, and page after page would sort all of it again.
pub async fn ids_in(
    conn: &mut SqliteConnection,
    query: &Query<'_>,
    fields: &[Field],
) -> Result<Vec<String>, DbError> {
    let (sort, by) = order(query, fields)?;
    let mut qb = QueryBuilder::<Sqlite>::new(
        "SELECT i.id FROM items i JOIN collections c ON c.id = i.collection_id",
    );
    push_where(&mut qb, query, fields)?;
    qb.push(" ORDER BY ");
    push_order_key(&mut qb, &by, false);
    qb.push(if sort.dir == Dir::Desc {
        " DESC, i.id DESC"
    } else {
        " ASC, i.id ASC"
    });
    let watch = Watch::over(conn).await?;
    let ids = qb.build_query_scalar().fetch_all(&mut *conn).await;
    let ids = ids.map_err(map_db_err)?;
    watch.done(conn).await?;
    Ok(ids)
}

/// Most ids that a search takes along while it counts.
const MAX_FOUND: i64 = 500;

/// How many items a list has. A search reads the texts of all items for this, so
/// it brings ids too: all when they are few, and those of the page, with one more
/// than `limit`, when its order has no index and would need all texts again.
async fn count(
    conn: &mut SqliteConnection,
    query: &Query<'_>,
    fields: &[Field],
    (sort, by): (&SortKey, &Key<'_>),
    limit: i64,
) -> Result<(i64, Option<Vec<String>>), DbError> {
    let in_order = !has_index(sort);
    let searches = query.among.is_none() && !query.text.trim().is_empty();
    let mut qb = QueryBuilder::<Sqlite>::new(if searches {
        "WITH found AS MATERIALIZED (SELECT i.id"
    } else {
        "SELECT count(*)"
    });
    if searches && in_order {
        qb.push(", ");
        push_order_key(&mut qb, by, false);
        qb.push(" AS k");
    }
    qb.push(" FROM items i JOIN collections c ON c.id = i.collection_id");
    push_where(&mut qb, query, fields)?;
    if !searches {
        let total = qb.build_query_scalar().fetch_one(conn).await;
        return Ok((total.map_err(map_db_err)?, None));
    }
    qb.push(
        ") SELECT (SELECT count(*) FROM found),
           (SELECT json_group_array(id) FROM (SELECT id FROM found",
    );
    if in_order {
        let down = sort.dir == Dir::Desc;
        if let Some(after) = query.after {
            qb.push(" WHERE ");
            push_after(&mut qb, after, sort, |qb| {
                qb.push("k, id");
            })?;
        }
        qb.push(if down {
            " ORDER BY k DESC, id DESC LIMIT "
        } else {
            " ORDER BY k ASC, id ASC LIMIT "
        });
        qb.push_bind(limit + 1);
        if query.after.is_none() && query.offset > 0 {
            qb.push(" OFFSET ").push_bind(query.offset);
        }
    } else {
        qb.push(" LIMIT ").push_bind(MAX_FOUND);
    }
    qb.push("))");
    let (total, ids): (i64, String) = qb
        .build_query_as()
        .fetch_one(conn)
        .await
        .map_err(map_db_err)?;
    let there = in_order || total <= MAX_FOUND;
    Ok((
        total,
        there.then(|| serde_json::from_str(&ids)).transpose()?,
    ))
}

pub async fn list_in(
    conn: &mut SqliteConnection,
    query: &Query<'_>,
    fields: &[Field],
) -> Result<Page, DbError> {
    let limit = query.limit.clamp(1, MAX_LIMIT);
    let watch = Watch::over(conn).await?;
    let (sort, by) = order(query, fields)?;
    let (total, found) = count(conn, query, fields, (&sort, &by), limit).await?;
    // What a search found is not looked for again.
    let of_found = found.as_deref().map(|ids| {
        let mut rest = Query {
            among: Some(ids),
            text: "",
            ..query.clone()
        };
        if !has_index(&sort) {
            // They are this page already.
            (rest.after, rest.offset) = (None, 0);
        }
        rest
    });
    let query = of_found.as_ref().unwrap_or(query);

    let most = total > limit && most_in(conn, query, total).await?;
    let mut qb = picked(query, fields, limit, (total, most))?;
    qb.push(concat!(
        ") ",
        items::columns!("SELECT", ","),
        item_title!(),
        " AS title, ",
        standing_columns!("i", item_changed!()),
        ", coalesce(u.display_name, u.name) AS author, p.order_key, "
    ));
    qb.push(STATE).push(concat!(
        " AS state FROM picked p JOIN items i ON i.id = p.id
          JOIN collections c ON c.id = i.collection_id
          LEFT JOIN users u ON u.id = i.created_by",
        standing_joins!("i"),
        "ORDER BY "
    ));
    // Only the rows of this page: no index is needed for them.
    push_order_key(&mut qb, &by, false);
    qb.push(if sort.dir == Dir::Desc {
        " DESC, i.id DESC"
    } else {
        " ASC, i.id ASC"
    });
    let mut items = Vec::new();
    let mut next = None;
    let mut bytes = 0;
    let mut rows = qb.build().fetch(&mut *conn);
    let mut last = None;
    // One after the other: a page of long articles is not in memory twice.
    while let Some(row) = rows.try_next().await.map_err(map_db_err)? {
        if items.len() as i64 == limit || bytes > MAX_PAGE_BYTES {
            next = last;
            break;
        }
        last = Some(encode(&order_value(&row)?, row.try_get("id")?, &sort));
        let mut found = ItemRow::from_row(&row)?;
        found.leave_live();
        match query.want {
            Want::Whole => bytes += found.len(),
            Want::Cells(keys) => found.keep(&|key| keys.contains(&key))?,
        }
        let mut item = items::to_item(found)?;
        if matches!(query.want, Want::Cells(_)) {
            shorten(&mut item, fields);
        }
        items.push(Listed {
            title: row.try_get("title")?,
            state: row.try_get("state")?,
            standing: Standing::from_row(&row)?,
            author: row.try_get("author")?,
            item,
        });
    }
    drop(rows);
    watch.done(conn).await?;
    Ok(Page { items, total, next })
}

fn shorten(item: &mut Item, fields: &[Field]) {
    for (key, value) in &mut item.data {
        let field = fields.iter().find(|field| field.key == *key);
        match field.map(|field| field.field_type) {
            Some(FieldType::RichText | FieldType::LongText) => {
                if let Value::String(text) = value {
                    if let Some((at, _)) = text.char_indices().nth(SHORT) {
                        text.truncate(at);
                        text.push('…');
                    }
                }
            }
            Some(FieldType::Repeater | FieldType::Json) if value::weight(value) > MAX_CELL => {
                *value = Value::Null;
            }
            _ => {}
        }
    }
}

/// Where an item stands in a list.
#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct Place {
    pub previous: Option<String>,
    pub next: Option<String>,
    /// Counted from 1.
    pub number: i64,
    pub total: i64,
}

/// Whether the place of an item is found in the index of what the list is
/// sorted by, instead of reading everything that matches. These columns have an
/// index and are never NULL. Not where the list leaves something out: SQLite
/// would walk past it. That is why the trash may not hold more than the list.
async fn near(
    conn: &mut SqliteConnection,
    query: &Query<'_>,
    sort: &SortKey,
) -> Result<bool, DbError> {
    let whole = has_index(sort)
        && query.state.is_none()
        && query.filters.is_empty()
        && query.text.trim().is_empty()
        && query.reach.has_collection(query.collection_id);
    if !whole {
        return Ok(false);
    }
    let (here, all): (i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE deleted_at IS NULL), count(*)
         FROM items WHERE collection_id = ?",
    )
    .bind(query.collection_id)
    .fetch_one(conn)
    .await?;
    Ok(all - here <= here)
}

/// SQL for the place of an item. Without `near` the list is read once and kept
/// until its places are counted.
fn placing(
    query: &Query<'_>,
    fields: &[Field],
    id: &str,
    near: bool,
) -> Result<QueryBuilder<Sqlite>, DbError> {
    let (sort, by) = order(query, fields)?;
    let mut qb = QueryBuilder::<Sqlite>::new("WITH list AS ");
    qb.push(if near {
        "NOT MATERIALIZED"
    } else {
        "MATERIALIZED"
    });
    qb.push(" (");
    if is_short(query, &sort, &by) {
        push_short(&mut qb, query, &by, "k");
    } else {
        qb.push("SELECT i.id, ");
        match by {
            // An index is only of use for the column as it is.
            Key::Sql(sql) if near => {
                qb.push(sql);
            }
            by => push_order_key(&mut qb, &by, false),
        }
        qb.push(" AS k FROM items i JOIN collections c ON c.id = i.collection_id");
        push_where(&mut qb, query, fields)?;
    }
    qb.push("), this AS MATERIALIZED (SELECT k, id FROM list WHERE id = ")
        .push_bind(id.to_owned());
    // Before it are the larger ones when the largest comes first.
    qb.push(match sort.dir {
        Dir::Desc => {
            ") SELECT
               (SELECT id FROM list WHERE (k, id) > (SELECT k, id FROM this)
                ORDER BY k ASC, id ASC LIMIT 1) AS previous,
               (SELECT id FROM list WHERE (k, id) < (SELECT k, id FROM this)
                ORDER BY k DESC, id DESC LIMIT 1) AS next,
               (SELECT count(*) FROM list WHERE (k, id) >= (SELECT k, id FROM this)) AS number,
               (SELECT count(*) FROM list) AS total
             FROM this"
        }
        Dir::Asc => {
            ") SELECT
               (SELECT id FROM list WHERE (k, id) < (SELECT k, id FROM this)
                ORDER BY k DESC, id DESC LIMIT 1) AS previous,
               (SELECT id FROM list WHERE (k, id) > (SELECT k, id FROM this)
                ORDER BY k ASC, id ASC LIMIT 1) AS next,
               (SELECT count(*) FROM list WHERE (k, id) <= (SELECT k, id FROM this)) AS number,
               (SELECT count(*) FROM list) AS total
             FROM this"
        }
    });
    Ok(qb)
}

/// The place of an item in the list that `query` gives, whatever its `limit`.
/// `None` when the item is not in it.
pub async fn place_in(
    conn: &mut SqliteConnection,
    query: &Query<'_>,
    fields: &[Field],
    id: &str,
) -> Result<Option<Place>, DbError> {
    let (sort, _) = order(query, fields)?;
    let watch = Watch::over(conn).await?;
    let near = near(conn, query, &sort).await?;
    let mut qb = placing(query, fields, id, near)?;
    let place = qb.build_query_as().fetch_optional(&mut *conn).await;
    let place = place.map_err(map_db_err)?;
    watch.done(conn).await?;
    Ok(place)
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

/// Items of a collection by where they stand. The filters overlap, and so do
/// their counts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, FromRow)]
pub struct Counts {
    pub draft: i64,
    pub live: i64,
    /// Those of `live` whose draft says the same.
    pub published: i64,
    pub changed: i64,
    pub trashed: i64,
    pub scheduled: i64,
    /// Approved, and waiting for somebody to publish it.
    pub approved: i64,
    /// Everything outside the trash, once each.
    pub total: i64,
}

/// How many somebody with this reach has in a collection.
pub async fn counts_in(
    conn: &mut SqliteConnection,
    collection_id: &str,
    reach: &Reach,
) -> Result<Counts, DbError> {
    let watch = Watch::over(conn).await?;
    if let Some(some) = reach.items_of("i", collection_id) {
        let own = format!("+i.collection_id = ? AND {some}");
        let counts = sqlx::query_as(AssertSqlSafe(counts_of("items i", "i", &own)))
            .bind(collection_id)
            .fetch_one(&mut *conn)
            .await?;
        watch.done(conn).await?;
        return Ok(counts);
    }
    let counts = counts_of_all(conn, &[collection_id]).await?;
    watch.done(conn).await?;
    Ok(counts)
}

/// How many some collections have together. Everything here comes from an index,
/// so no item is read for it.
pub(crate) async fn counts_of_all(
    conn: &mut SqliteConnection,
    collections: &[&str],
) -> Result<Counts, DbError> {
    if collections.is_empty() {
        // SQLite takes no index for an empty list, and refuses the query then.
        return Ok(Counts::default());
    }
    let these = listed(collections);
    let sql = format!(
        "SELECT hidden - planned_draft AS draft, live, live - changed AS published, changed,
                trashed, scheduled, approved, hidden + live AS total
         FROM (SELECT count(*) FILTER (WHERE deleted_at IS NULL AND published_at IS NULL) AS hidden,
                      count(*) FILTER (WHERE deleted_at IS NULL AND published_at IS NOT NULL) AS live,
                      count(*) FILTER (WHERE deleted_at IS NOT NULL) AS trashed
               FROM items WHERE collection_id IN ({these})),
              (SELECT count(*) AS changed FROM ({} AND i.collection_id IN ({these}))),
              (SELECT count(*) AS scheduled,
                      count(*) FILTER (WHERE i.published_at IS NULL) AS planned_draft
               FROM schedules s CROSS JOIN items i ON i.id = s.target_id
               WHERE s.status = 'pending' AND i.collection_id IN ({these})
                 AND i.deleted_at IS NULL),
              (SELECT count(*) AS approved FROM ({}) r CROSS JOIN items i ON i.id = r.target_id
               WHERE i.collection_id IN ({these}))",
        changed_items!(),
        ready!(),
    );
    let counts = sqlx::query_as(AssertSqlSafe(sql));
    Ok(counts.fetch_one(conn).await?)
}

/// SQL for [`Counts`] of a few rows of `from`, whose name is `t`.
pub(crate) fn counts_of(from: &str, t: &str, which: &str) -> String {
    let changed = match t {
        "p" => page_changed!(),
        _ => item_changed!(),
    };
    format!(
        "WITH agreed AS (SELECT target_id FROM approvals WHERE ready = 1)
         SELECT count(*) FILTER (WHERE here AND NOT public AND NOT planned) AS draft,
                count(*) FILTER (WHERE here AND public) AS live,
                count(*) FILTER (WHERE here AND public AND NOT changed) AS published,
                count(*) FILTER (WHERE here AND changed) AS changed,
                count(*) FILTER (WHERE NOT here) AS trashed,
                count(*) FILTER (WHERE here AND planned) AS scheduled,
                count(*) FILTER (WHERE here AND (changed OR NOT public) AND NOT planned
                                 AND id IN agreed) AS approved,
                count(*) FILTER (WHERE here) AS total
         FROM (SELECT {t}.id, {t}.deleted_at IS NULL AS here, {t}.published_at IS NOT NULL AS public,
                      {changed} AS changed,
                      {t}.id IN (SELECT target_id FROM schedules WHERE status = 'pending') AS planned
               FROM {from} WHERE {which})",
    )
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

/// An item of any collection of a site, for a search across all of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    pub id: String,
    pub collection_id: String,
    pub title: String,
    pub slug: String,
    /// Where visitors find it, or will: `/blog/hello/`. `None` without pages.
    pub path: Option<String>,
    pub state: String,
    /// What visitors see, and what waits.
    #[sqlx(skip)]
    pub standing: Standing,
    pub updated_at: i64,
    /// What its language is called, on a site with several.
    #[sqlx(skip)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
}

/// Items outside the trash whose title or slug has the words of `text`, the
/// ones that start with it first. Without a text, the last edited.
pub async fn find_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    text: &str,
    limit: i64,
    reach: &Reach,
) -> Result<Vec<Found>, DbError> {
    let text = text.trim();
    if text.len() > MAX_TEXT {
        return Err(refused("This search is too long.".into()));
    }
    let limit = limit.clamp(1, MAX_LIMIT);
    // Which ones, without a look at long texts, and then what is said of them.
    let mut qb = QueryBuilder::<Sqlite>::new("WITH near AS (SELECT f.id FROM ");
    if text.is_empty() {
        // The last edited of each collection: the titles of all others stay unread.
        qb.push(
            "collections c CROSS JOIN items f ON f.id IN (
                SELECT n.id FROM items n
                WHERE n.collection_id = c.id AND n.deleted_at IS NULL AND ",
        );
        qb.push(reach.items("n"))
            .push(" ORDER BY n.updated_at DESC, n.id DESC LIMIT ")
            .push_bind(limit)
            .push(") WHERE c.site_id = ")
            .push_bind(site_id);
    } else {
        // Here the moment of the last edit is called `published_at`.
        qb.push(concat!(
            "(SELECT d.item_id AS id, d.collection_id, d.slug, d.published_at AS updated_at, ",
            short_title!(),
            " AS title FROM collections c CROSS JOIN draft_items d ON d.collection_id = c.id
              WHERE c.site_id = "
        ));
        qb.push_bind(site_id).push(") f WHERE ");
        qb.push(reach.items("f"));
    }
    for word in words(text) {
        qb.push(" AND (");
        push_found(&mut qb, &Text::Sql("f.title"), word);
        qb.push(" OR ");
        push_found(&mut qb, &Text::Sql("f.slug"), word);
        qb.push(")");
    }
    let order = |qb: &mut QueryBuilder<Sqlite>| {
        qb.push(" ORDER BY ");
        if !text.is_empty() {
            qb.push("instr(lower(f.title), lower(")
                .push_bind(text.to_owned())
                .push(")) <> 1, ");
        }
        qb.push("f.updated_at DESC, f.id DESC LIMIT ")
            .push_bind(limit);
    };
    order(&mut qb);
    qb.push(concat!(
        ") SELECT id, collection_id, title, slug, path, state, updated_at FROM (
           SELECT i.id, i.collection_id, i.slug, i.updated_at, '/' || ",
        crate::item_path!("c.route", "COALESCE(i.published_slug, i.slug)"),
        " || '/' AS path, ",
        item_title!(),
        " AS title, ",
    ));
    qb.push(STATE).push(
        " AS state FROM near CROSS JOIN items i ON i.id = near.id
          JOIN collections c ON c.id = i.collection_id) f",
    );
    order(&mut qb);
    let watch = Watch::over(conn).await?;
    let mut found: Vec<Found> = qb.build_query_as().fetch_all(&mut *conn).await?;
    let ids = found.iter().map(|item| &*item.id);
    let mut languages = translations::names_of(conn, site_id, ids).await?;
    for item in &mut found {
        item.language = languages.remove(&item.id);
        let standing = standing::of(conn, &Target::item(&item.id)).await?;
        item.standing = standing.unwrap_or_default();
    }
    watch.done(conn).await?;
    Ok(found)
}

/// The columns `slug`, `title` and `state` of a [`Choice`].
fn seen(reach: &Reach) -> String {
    let title = item_title!();
    if !reach.is_limited() {
        return format!("i.slug, {title} AS title, {STATE} AS state");
    }
    let (inside, live) = (reach.items("i"), crate::targets::live_title!());
    format!(
        "iif({inside}, i.slug, i.published_slug) AS slug,
         iif({inside}, {title}, {live}) AS title,
         iif({inside}, {STATE}, 'published') AS state"
    )
}

/// Which of the items `i` somebody can point at.
fn shown(reach: &Reach) -> String {
    if !reach.is_limited() {
        return String::new();
    }
    let inside = reach.items("i");
    format!(" AND ({inside} OR (i.deleted_at IS NULL AND i.published_at IS NOT NULL))")
}

/// What somebody who works on a part of the site can point at: their own items,
/// and what visitors see of the others.
pub async fn pick_in(
    conn: &mut SqliteConnection,
    collection_id: &str,
    text: &str,
    after: Option<&str>,
    limit: i64,
    reach: &Reach,
) -> Result<(Vec<Choice>, Option<String>), DbError> {
    let limit = limit.clamp(1, MAX_LIMIT);
    let mut qb = QueryBuilder::<Sqlite>::new("WITH there AS (SELECT i.id, i.collection_id, ");
    qb.push(seen(reach))
        .push(" FROM items i JOIN collections c ON c.id = i.collection_id WHERE c.id = ")
        .push_bind(collection_id)
        .push(" AND i.deleted_at IS NULL")
        .push(shown(reach))
        .push(") SELECT * FROM there WHERE 1");
    for word in words(text) {
        qb.push(" AND (");
        push_found(&mut qb, &Text::Sql("title"), word);
        qb.push(" OR ");
        push_found(&mut qb, &Text::Sql("slug"), word);
        qb.push(")");
    }
    if let Some(after) = after {
        qb.push(" AND (lower(title), id) > (SELECT lower(title), id FROM there WHERE id = ")
            .push_bind(after)
            .push(")");
    }
    qb.push(" ORDER BY lower(title), id LIMIT ")
        .push_bind(limit + 1);
    let mut found: Vec<Choice> = qb.build_query_as().fetch_all(conn).await?;
    let more = found.len() as i64 > limit;
    found.truncate(limit as usize);
    let next = found.last().filter(|_| more).map(|last| last.id.clone());
    Ok((found, next))
}

/// Name these items in the order of `ids`, whatever state they are in. Ids of
/// other sites and of nothing are left out. Of what is outside `reach` only
/// what visitors see.
pub async fn choices_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    ids: &[String],
    reach: &Reach,
) -> Result<Vec<Choice>, DbError> {
    // CROSS JOIN: the ids first. SQLite would go through all items of the site.
    // Somebody can ask for one twice.
    let mut qb = QueryBuilder::<Sqlite>::new("SELECT i.id, i.collection_id, ");
    qb.push(seen(reach))
        .push(" FROM (SELECT value AS id, min(key) AS place FROM json_each(")
        .push_bind(serde_json::to_string(ids)?)
        .push(
            ") GROUP BY value) asked CROSS JOIN items i ON i.id = asked.id
             CROSS JOIN collections c ON c.id = i.collection_id WHERE c.site_id = ",
        )
        .push_bind(site_id)
        .push(shown(reach))
        .push(" ORDER BY asked.place");
    Ok(qb.build_query_as().fetch_all(conn).await?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::items::tests::{field, posts, Posts};
    use crate::published;
    use gesso_core::content::ItemStatus;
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
    async fn a_search_finds_all_its_words_in_any_order_and_spelling() {
        let posts = world().await;
        posts
            .add(
                "menu",
                ItemStatus::Draft,
                json!({ "title": "Über den Fluß, ÄPFEL und Brot" }),
            )
            .await;
        let site = posts.collection.site_id.clone();
        for (text, hits) in [
            ("brot über", 1),
            ("ÜBER brot", 1),
            ("äpfel", 1),
            ("fluß menu", 1),
            ("brot birnen", 0),
        ] {
            let query = Query {
                text,
                ..Query::default()
            };
            assert_eq!(slugs(&posts, query).await.len(), hits, "{text}");
            let mut conn = posts.pool.acquire().await.unwrap();
            let found = find_in(&mut conn, &site, text, 10, &Reach::Everywhere)
                .await
                .unwrap();
            assert_eq!(found.len(), hits, "{text}");
        }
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
        // A table that is scrolled to its middle.
        let page = |offset| Query {
            sort: Some(SortKey::asc("$title")),
            offset,
            limit: 2,
            ..Query::default()
        };
        assert_eq!(slugs(&posts, page(1)).await, ["four", "two"]);
        assert_eq!(slugs(&posts, page(3)).await, ["three"]);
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

    /// The look at the stored text leaves out nothing that a look at each field
    /// finds, whatever a word is made of.
    #[tokio::test]
    async fn a_search_finds_what_is_in_the_fields_however_it_is_stored() {
        let posts = posts(vec![
            field("title", FieldType::Text, json!({})),
            field("rank", FieldType::Number, json!({})),
            field("more", FieldType::Json, json!({})),
        ])
        .await;
        let texts = [
            "Say \"hello\" there",
            r"C:\temp\new",
            "100% sure",
            "snake_case",
            "snakeXcase",
            "100 sure",
            "Ünder dem Äpfelbaum",
            "ÜNDER DEM ÄPFELBAUM",
            "日本語のテキスト",
            "a/b/c </script> & 'x'",
            "tab\there\u{1}and\u{7f}\u{2028}end",
            "RIVER bank",
        ];
        for (i, text) in texts.iter().enumerate() {
            let data = json!({ "title": text, "rank": 12345 });
            posts.add(&format!("t{i}"), ItemStatus::Draft, data).await;
            let data = json!({ "title": "x", "more": { "keyword": [text] } });
            posts.add(&format!("j{i}"), ItemStatus::Draft, data).await;
        }
        for (word, wanted) in [
            ("\"hello\"", vec!["j0", "t0"]),
            (r"c:\temp", vec!["j1", "t1"]),
            (r"\new", vec!["j1", "t1"]),
            ("100%", vec!["j2", "t2"]),
            ("snake_case", vec!["j3", "t3"]),
            ("ünder", vec!["j6", "j7", "t6", "t7"]),
            ("äpfelBAUM", vec!["j6", "j7", "t6", "t7"]),
            ("日本語", vec!["j8", "t8"]),
            ("テキスト", vec!["j8", "t8"]),
            ("b/c", vec!["j9", "t9"]),
            ("</script>", vec!["j9", "t9"]),
            ("'x'", vec!["j9", "t9"]),
            ("here\u{1}and", vec!["j10", "t10"]),
            ("\u{7f}", vec!["j10", "t10"]),
            ("and\u{7f}", vec!["j10", "t10"]),
            ("river", vec!["j11", "t11"]),
            ("ri", vec!["j11", "j9", "t11", "t9"]),
            // Names of fields and numbers are no words of the item.
            ("title", vec![]),
            ("keyword", vec![]),
            ("12345", vec![]),
            ("%%%", vec![]),
            ("___", vec![]),
            // By their slug alone.
            ("t11", vec!["t11"]),
        ] {
            let query = Query {
                text: word,
                sort: Some(SortKey::asc("$slug")),
                ..Query::default()
            };
            assert_eq!(slugs(&posts, query).await, wanted, "{word}");
        }
    }

    /// A search that finds a few takes their ids along, one that finds many does
    /// not. Its pages, their order and the count are the same.
    #[tokio::test]
    async fn a_search_pages_the_same_with_few_and_with_many() {
        let posts = world().await;
        let mut titles = Vec::new();
        for i in 0..MAX_FOUND + 2 {
            let title = format!("Pear {:03}", (i * 7) % 503);
            let slug = format!("pear-{i}");
            let data = json!({ "title": title });
            posts.add(&slug, ItemStatus::Draft, data).await;
            titles.push((title, slug));
        }
        titles.sort();
        let trash = async |slug: &str| {
            sqlx::query("UPDATE items SET deleted_at = 1 WHERE slug = ?")
                .bind(slug)
                .execute(&posts.pool)
                .await
                .unwrap();
        };
        // By something with an index and by something without: the same as a filter
        // that finds them too, whose list is read twice.
        let same: Vec<Filter> = serde_json::from_value(json!([
            { "field": "title", "op": "contains", "value": "pear" }
        ]))
        .unwrap();
        for key in ["title", "$title", "$created_at", "$updated_at", "rank"] {
            for (dir, limit) in [(Dir::Asc, 90), (Dir::Desc, 200)] {
                let search = Query {
                    collection_id: &posts.collection.id,
                    text: "pear",
                    sort: Some(SortKey {
                        field: key.into(),
                        dir,
                    }),
                    limit,
                    ..Query::default()
                };
                let filter = Query {
                    text: "",
                    filters: &same,
                    ..search.clone()
                };
                let pages = every_page(&posts, &search).await;
                assert_eq!(pages, every_page(&posts, &filter).await, "{key} {dir:?}");
                assert!(pages.len() > 2);
            }
        }
        // 502, 501, 500 and 499 of them.
        for _ in 0..4 {
            let wanted: Vec<&String> = titles.iter().map(|(_, slug)| slug).collect();
            let query = Query {
                collection_id: &posts.collection.id,
                text: "pear",
                sort: Some(SortKey::asc("title")),
                limit: 90,
                ..Query::default()
            };
            let pages = every_page(&posts, &query).await;
            let seen: Vec<&String> = pages.iter().flat_map(|page| &page.0).collect();
            assert_eq!(seen, wanted);
            let mut conn = posts.pool.acquire().await.unwrap();
            let far = Query {
                offset: 450,
                ..query.clone()
            };
            let page = list_in(&mut conn, &far, &posts.fields).await.unwrap();
            assert_eq!(page.total, wanted.len() as i64);
            let seen: Vec<&String> = page.items.iter().map(|i| &i.item.slug).collect();
            assert_eq!(seen, wanted[450..]);
            drop(conn);
            trash(&titles.remove(100).1).await;
        }
    }

    /// Pages through a list and gives the slugs of each page and its cursor.
    async fn every_page(posts: &Posts, query: &Query<'_>) -> Vec<(Vec<String>, Option<String>)> {
        let mut conn = posts.pool.acquire().await.unwrap();
        let (mut pages, mut after) = (Vec::new(), None);
        loop {
            let query = Query {
                collection_id: &posts.collection.id,
                after: after.as_deref(),
                ..query.clone()
            };
            let page = list_in(&mut conn, &query, &posts.fields).await.unwrap();
            let slugs = page.items.into_iter().map(|i| i.item.slug).collect();
            after = page.next;
            pages.push((slugs, after.clone()));
            if after.is_none() {
                return pages;
            }
        }
    }

    /// Eight posts that were edited at three moments, one of them in the trash.
    /// A cursor has to tell those of the same moment apart by their id.
    async fn same_moments() -> (Posts, Vec<(i64, String, String)>) {
        let posts = posts(vec![field("title", FieldType::Text, json!({}))]).await;
        let mut wanted = Vec::new();
        for (i, slug) in ["h", "c", "a", "g", "b", "f", "e", "d"].iter().enumerate() {
            let data = json!({ "title": format!("Post {slug}") });
            let id = posts.add(slug, ItemStatus::Draft, data).await.id;
            let moment = 1_000 + (i as i64 * 5) % 3;
            sqlx::query(
                "UPDATE items SET updated_at = ?1, position = ?1, deleted_at = ?2 WHERE id = ?3",
            )
            .bind(moment)
            .bind((*slug == "g").then_some(1_i64))
            .bind(&id)
            .execute(&posts.pool)
            .await
            .unwrap();
            if *slug != "g" {
                wanted.push((moment, id, slug.to_string()));
            }
        }
        (posts, wanted)
    }

    #[tokio::test]
    async fn items_of_the_same_moment_come_once_and_in_order() {
        let (posts, mut wanted) = same_moments().await;
        for key in ["$updated_at", "$position", "$slug"] {
            wanted.sort();
            if key == "$slug" {
                wanted.sort_by(|a, b| a.2.cmp(&b.2));
            }
            for dir in [Dir::Asc, Dir::Desc] {
                let mut in_order: Vec<&str> = wanted.iter().map(|w| &*w.2).collect();
                if dir == Dir::Desc {
                    in_order.reverse();
                }
                let sort = Some(SortKey {
                    field: key.into(),
                    dir,
                });
                for limit in 1..=8 {
                    let query = Query {
                        sort: sort.clone(),
                        limit,
                        ..Query::default()
                    };
                    let pages = every_page(&posts, &query).await;
                    let seen: Vec<&String> = pages.iter().flat_map(|p| &p.0).collect();
                    assert_eq!(seen, in_order, "{key} {dir:?} {limit}");
                    assert_eq!(pages.len(), in_order.len().div_ceil(limit as usize));
                    // The same as with a sort of everything that matches.
                    let drafts = Query {
                        state: Some(State::Draft),
                        ..query.clone()
                    };
                    assert_eq!(every_page(&posts, &drafts).await, pages);
                    for offset in 1..9 {
                        let query = Query {
                            offset,
                            ..query.clone()
                        };
                        let rest: Vec<&str> =
                            in_order.iter().skip(offset as usize).copied().collect();
                        let page = &rest[..rest.len().min(limit as usize)];
                        assert_eq!(slugs(&posts, query).await, page);
                    }
                }
            }
        }
    }

    /// An editor that is open during an update goes on with the cursor it has.
    #[tokio::test]
    async fn a_cursor_reads_as_it_always_did() {
        let (posts, mut wanted) = same_moments().await;
        wanted.sort();
        wanted.reverse();
        let (moment, id, slug) = &wanted[2];
        for (field, value) in [
            ("$updated_at", json!(moment)),
            ("$position", json!(moment)),
            ("$slug", json!(slug)),
        ] {
            let text = format!(r#"["{field}","desc",{value},"{id}"]"#);
            let cursor = URL_SAFE_NO_PAD.encode(text);
            let query = Query {
                sort: Some(SortKey::desc(field)),
                ..Query::default()
            };
            let all = slugs(&posts, query.clone()).await;
            let at = all.iter().position(|s| s == slug).unwrap();
            let after = Query {
                after: Some(&cursor),
                ..query.clone()
            };
            assert_eq!(slugs(&posts, after).await, all[at + 1..], "{field}");
            let limit = at as i64 + 1;
            let first = &every_page(&posts, &Query { limit, ..query }).await[0];
            assert_eq!(first.1.as_ref(), Some(&cursor), "{field}");
        }
    }

    /// Somebody who works on a few posts sees those, page by page.
    #[tokio::test]
    async fn a_part_of_a_collection_is_paged_in_the_same_order() {
        let (posts, mut wanted) = same_moments().await;
        wanted.sort();
        wanted.reverse();
        wanted.retain(|w| ["a", "b", "e", "h"].contains(&&*w.2));
        let places = wanted.iter().map(|w| gesso_core::reach::Place::Item {
            collection: posts.collection.id.clone(),
            id: w.1.clone(),
        });
        let query = Query {
            reach: Reach::only(places.collect()),
            limit: 3,
            ..Query::default()
        };
        let pages = every_page(&posts, &query).await;
        let seen: Vec<&String> = pages.iter().flat_map(|p| &p.0).collect();
        assert_eq!(seen, wanted.iter().map(|w| &w.2).collect::<Vec<_>>());
        assert_eq!(pages.len(), 2);
    }

    /// Who has all of a collection is asked for like somebody without a limit. With
    /// a condition that is always true an export read the collection once for every
    /// 100 rows of it.
    #[tokio::test]
    async fn all_of_a_collection_is_read_as_without_a_limit() {
        let posts = posts(vec![field("title", FieldType::Text, json!({}))]).await;
        let whole = gesso_core::reach::Place::Collection {
            id: posts.collection.id.clone(),
        };
        let other = gesso_core::reach::Place::Collection { id: "other".into() };
        let (whole, other) = (
            Reach::only(vec![other.clone(), whole]),
            Reach::only(vec![other]),
        );
        let some = ["a".to_owned(), "b".to_owned()];
        for field in ["$updated_at", "$title", "title"] {
            for among in [None, Some(&some[..])] {
                for text in ["", "word"] {
                    let sql = |reach: &Reach| {
                        let query = Query {
                            collection_id: &posts.collection.id,
                            sort: Some(SortKey::desc(field)),
                            reach: reach.clone(),
                            among,
                            text,
                            ..Query::default()
                        };
                        let page = picked(&query, &posts.fields, 50, (1000, true)).unwrap();
                        let place = placing(&query, &posts.fields, "a", false).unwrap();
                        [page, place].map(|qb| qb.sql().as_str().to_owned())
                    };
                    assert_eq!(sql(&whole), sql(&Reach::Everywhere));
                    assert_ne!(sql(&other), sql(&Reach::Everywhere));
                }
            }
        }
    }

    /// How SQLite finds the ids of a page of 50 among `total`.
    async fn plan(posts: &Posts, query: &Query<'_>, total: i64) -> String {
        plan_of(posts, query, (total, false)).await
    }

    async fn plan_of(posts: &Posts, query: &Query<'_>, many: (i64, bool)) -> String {
        let mut qb = picked(query, &posts.fields, 50, many).unwrap();
        qb.push(") SELECT id FROM picked");
        let sql = format!("EXPLAIN QUERY PLAN {}", qb.sql().as_str());
        let steps = sqlx::query(AssertSqlSafe(sql)).fetch_all(&posts.pool);
        let steps = steps.await.unwrap();
        let steps = steps.iter().map(|step| step.get::<String, _>("detail"));
        steps.collect::<Vec<_>>().join(" | ")
    }

    #[tokio::test]
    async fn a_page_of_a_long_list_does_not_sort_all_of_it() {
        let posts = world().await;
        let by_tag: Filter =
            serde_json::from_value(json!({ "field": "tags", "op": "eq", "value": "a" })).unwrap();
        for (key, index) in [
            ("$updated_at", "items_updated_idx"),
            ("$slug", "sqlite_autoindex_items_2"),
            ("$position", "items_position_idx"),
        ] {
            for dir in [Dir::Asc, Dir::Desc] {
                let sort = SortKey {
                    field: key.into(),
                    dir,
                };
                let cursor = encode(&json!(5), "y", &sort);
                for after in [None, Some(&*cursor)] {
                    for (text, filters) in [("", &[][..]), ("pie", std::slice::from_ref(&by_tag))] {
                        let query = Query {
                            collection_id: &posts.collection.id,
                            sort: Some(sort.clone()),
                            after,
                            text,
                            filters,
                            ..Query::default()
                        };
                        let plan = plan(&posts, &query, 20_000).await;
                        assert!(plan.contains(index), "{key} {dir:?} {after:?}: {plan}");
                        // By hand several can share a place, and only those are sorted.
                        let sorts = plan.replace("TEMP B-TREE FOR LAST TERM", "");
                        assert!(!sorts.contains("TEMP B-TREE"), "{key} {dir:?}: {plan}");
                    }
                }
            }
        }
    }

    /// The order and the titles from the short values are those of the items
    /// themselves, also where a value is too long to be among them.
    #[tokio::test]
    async fn short_values_say_what_the_items_say() {
        let posts = posts(vec![
            field("title", FieldType::Text, json!({})),
            field("rank", FieldType::Number, json!({})),
            field("on", FieldType::Bool, json!({})),
            field("day", FieldType::Date, json!({})),
        ])
        .await;
        let long = |end: &str| format!("{}{end}", "Long ".repeat(100));
        for (i, title) in [
            json!("pear"),
            json!("Pear"),
            json!("  pear tree "),
            json!("{}"),
            json!(""),
            json!("   "),
            json!(null),
            json!("Äpfel"),
            json!(long("pear")),
            json!(long("a")),
            json!("a".repeat(400)),
            json!("a".repeat(401)),
            json!("PEARS \"and\" more"),
        ]
        .into_iter()
        .enumerate()
        {
            let i = i as i64;
            let mut data = json!({ "rank": (i * 5) % 7 - 3, "on": i % 2 == 0 });
            if !title.is_null() {
                data["title"] = title;
            }
            if i % 3 > 0 {
                data["day"] = json!(format!("2026-01-{:02}", 28 - i));
                data["rank"] = json!(i as f64 / 4.0);
            }
            let status = [ItemStatus::Draft, ItemStatus::Published][i as usize % 2];
            posts.add(&format!("s{i}"), status, data).await;
        }
        let mut ids = Vec::new();
        for slug in ["s0", "s1", "s2", "s8", "s9"] {
            ids.push((slug, posts.get(slug).await.id));
        }
        let mut conn = posts.pool.acquire().await.unwrap();
        // One that says something else than visitors see, and one in the trash.
        for sql in [
            "UPDATE items SET data_json = '{\"title\":\"Zebra pear\"}' WHERE slug = 's1'",
            "UPDATE items SET deleted_at = 1 WHERE slug = 's2'",
        ] {
            sqlx::query(sql).execute(&mut *conn).await.unwrap();
        }
        drop(conn);
        // A condition that all meet, so that the items themselves are read.
        let all: Vec<Filter> =
            serde_json::from_value(json!([{ "field": "$slug", "op": "not_empty" }])).unwrap();
        for key in ["$title", "title", "rank", "on", "day"] {
            for dir in [Dir::Asc, Dir::Desc] {
                let query = Query {
                    collection_id: &posts.collection.id,
                    sort: Some(SortKey {
                        field: key.into(),
                        dir,
                    }),
                    limit: 2,
                    ..Query::default()
                };
                let long = Query {
                    filters: &all,
                    ..query.clone()
                };
                let pages = every_page(&posts, &query).await;
                assert_eq!(pages, every_page(&posts, &long).await, "{key} {dir:?}");
                assert_eq!(pages.iter().map(|page| page.0.len()).sum::<usize>(), 12);
                let mut conn = posts.pool.acquire().await.unwrap();
                for (slug, id) in &ids {
                    let place = place_in(&mut conn, &query, &posts.fields, id).await;
                    let same = place_in(&mut conn, &long, &posts.fields, id).await;
                    let place = place.unwrap();
                    assert_eq!(place, same.unwrap(), "{key} {dir:?} {slug}");
                    assert_eq!(place.is_some(), *slug != "s2");
                }
            }
        }
        let mut conn = posts.pool.acquire().await.unwrap();
        let site = &posts.collection.site_id;
        for (text, wanted) in [
            ("pear", vec!["s0", "s1", "s12", "s8"]),
            ("long", vec!["s8", "s9"]),
            ("{}", vec!["s3"]),
            ("ÄPFEL", vec!["s7"]),
            ("zebra", vec!["s1"]),
            // Without a title it goes by its slug.
            ("s4", vec!["s4"]),
            (
                "s",
                vec![
                    "s0", "s1", "s10", "s11", "s12", "s3", "s4", "s5", "s6", "s7", "s8", "s9",
                ],
            ),
        ] {
            let found = find_in(&mut conn, site, text, 50, &Reach::Everywhere).await;
            let mut found: Vec<String> = found.unwrap().into_iter().map(|i| i.slug).collect();
            found.sort();
            assert_eq!(found, wanted, "{text}");
        }
        let place = |id: String| gesso_core::reach::Place::Item {
            collection: posts.collection.id.clone(),
            id,
        };
        let part = Reach::only(vec![place(ids[3].1.clone())]);
        let found = find_in(&mut conn, site, "pear", 50, &part).await.unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].title, long("pear"));
    }

    /// Most posts of a site are published: a page of those is not sorted either.
    #[tokio::test]
    async fn a_page_of_a_state_that_most_are_in_does_not_sort_all_of_it() {
        let posts = world().await;
        for (key, index) in [
            ("$updated_at", "items_updated_idx"),
            ("$slug", "sqlite_autoindex_items_2"),
            ("$position", "items_position_idx"),
        ] {
            for dir in [Dir::Asc, Dir::Desc] {
                let sort = SortKey {
                    field: key.into(),
                    dir,
                };
                let cursor = encode(&json!(5), "y", &sort);
                for after in [None, Some(&*cursor)] {
                    for state in [State::Live, State::Published, State::Draft] {
                        let query = Query {
                            collection_id: &posts.collection.id,
                            sort: Some(sort.clone()),
                            state: Some(state),
                            after,
                            ..Query::default()
                        };
                        let plan = plan_of(&posts, &query, (20_000, true)).await;
                        assert!(plan.contains(index), "{key} {dir:?} {state:?}: {plan}");
                        let sorts = plan.replace("TEMP B-TREE FOR LAST TERM", "");
                        assert!(!sorts.contains("TEMP B-TREE"), "{key} {dir:?}: {plan}");
                    }
                }
            }
        }
    }

    /// The pages of a state are the same with a few in it and with most.
    #[tokio::test]
    async fn a_state_pages_the_same_with_few_and_with_most() {
        let (posts, _) = same_moments().await;
        for n in 0..9 {
            let data = json!({ "title": "x" });
            posts
                .add(&format!("p{n}"), ItemStatus::Published, data)
                .await;
        }
        let mut conn = posts.pool.acquire().await.unwrap();
        sqlx::query("UPDATE items SET updated_at = 1000 + rowid % 3, position = rowid % 4")
            .execute(&mut *conn)
            .await
            .unwrap();
        let ids: Vec<String> = sqlx::query_scalar("SELECT id FROM items ORDER BY id")
            .fetch_all(&mut *conn)
            .await
            .unwrap();
        let (mut few, mut many) = (0, 0);
        for (gone, id) in ids.iter().enumerate() {
            for state in [State::Live, State::Draft] {
                for key in ["$updated_at", "$slug", "$position"] {
                    for dir in [Dir::Asc, Dir::Desc] {
                        let query = Query {
                            collection_id: &posts.collection.id,
                            sort: Some(SortKey {
                                field: key.into(),
                                dir,
                            }),
                            state: Some(state),
                            ..Query::default()
                        };
                        let wanted = ids_in(&mut conn, &query, &posts.fields).await.unwrap();
                        let total = wanted.len() as i64;
                        match most_in(&mut conn, &query, total).await.unwrap() {
                            true => many += 1,
                            false => few += 1,
                        }
                        let (mut seen, mut after) = (Vec::new(), None);
                        loop {
                            let query = Query {
                                after: after.as_deref(),
                                limit: 2,
                                ..query.clone()
                            };
                            let page = list_in(&mut conn, &query, &posts.fields).await.unwrap();
                            assert_eq!(page.total, total);
                            seen.extend(page.items.into_iter().map(|i| i.item.id));
                            after = page.next;
                            if after.is_none() {
                                break;
                            }
                        }
                        assert_eq!(seen, wanted, "{key} {dir:?} {state:?} {gone}");
                    }
                }
            }
            sqlx::query("UPDATE items SET deleted_at = 1 WHERE id = ?")
                .bind(id)
                .execute(&mut *conn)
                .await
                .unwrap();
        }
        assert!(few > 0 && many > 0, "{few} {many}");
    }

    /// The slugs of a list as an export reads it: all ids, then `few` at a time.
    async fn read_to_its_end(posts: &Posts, query: &Query<'_>, few: usize) -> Vec<String> {
        let query = Query {
            collection_id: &posts.collection.id,
            ..query.clone()
        };
        let mut conn = posts.pool.acquire().await.unwrap();
        let ids = ids_in(&mut conn, &query, &posts.fields).await.unwrap();
        drop(conn);
        let mut seen = Vec::new();
        for ids in ids.chunks(few) {
            let query = Query {
                among: Some(ids),
                ..query.clone()
            };
            let pages = every_page(posts, &query).await;
            seen.extend(pages.into_iter().flat_map(|page| page.0));
        }
        seen
    }

    #[tokio::test]
    async fn a_list_read_to_its_end_is_the_same_as_page_after_page() {
        let (posts, _) = same_moments().await;
        for (slug, title) in [("x", "post A"), ("y", "Post a"), ("z", "")] {
            let data = json!({ "title": title });
            posts.add(slug, ItemStatus::Published, data).await;
        }
        let words = json!([{ "field": "title", "op": "contains", "value": "a" }]);
        let words: Vec<Filter> = serde_json::from_value(words).unwrap();
        for key in [
            "$updated_at",
            "$position",
            "$slug",
            "$title",
            "$created_at",
            "$published_at",
            "$author",
            "title",
        ] {
            for dir in [Dir::Asc, Dir::Desc] {
                for state in [None, Some(State::Live), Some(State::Trashed)] {
                    for (text, filters) in [("", &[][..]), ("post", &[]), ("", &words)] {
                        let query = Query {
                            sort: Some(SortKey {
                                field: key.into(),
                                dir,
                            }),
                            state,
                            text,
                            filters,
                            limit: 2,
                            ..Query::default()
                        };
                        let pages = every_page(&posts, &query).await;
                        let wanted: Vec<String> = pages.into_iter().flat_map(|p| p.0).collect();
                        // The second reads what one page has no room for.
                        for few in [2, 5] {
                            let seen = read_to_its_end(&posts, &query, few).await;
                            assert_eq!(seen, wanted, "{key} {dir:?} {state:?} {text} {few}");
                        }
                    }
                }
            }
        }
        sqlx::query("UPDATE items SET deleted_at = 1")
            .execute(&posts.pool)
            .await
            .unwrap();
        let none = read_to_its_end(&posts, &Query::default(), 2).await;
        assert_eq!(none, Vec::<String>::new());
    }

    /// Somebody writes while the list is read: each item comes once, in its old
    /// place, as it is by then, and nothing that is in the trash.
    #[tokio::test]
    async fn a_list_keeps_its_order_while_it_is_read() {
        let (posts, wanted) = same_moments().await;
        let query = Query {
            collection_id: &posts.collection.id,
            sort: Some(SortKey::asc("$updated_at")),
            limit: MAX_LIMIT,
            ..Query::default()
        };
        let mut conn = posts.pool.acquire().await.unwrap();
        let ids = ids_in(&mut conn, &query, &posts.fields).await.unwrap();
        assert_eq!(ids.len(), wanted.len());
        for (sql, id) in [
            ("UPDATE items SET updated_at = 9000 WHERE id = ?", &ids[0]),
            ("UPDATE items SET updated_at = 1 WHERE id = ?", &ids[6]),
            ("UPDATE items SET deleted_at = 1 WHERE id = ?", &ids[3]),
        ] {
            let done = sqlx::query(sql).bind(id).execute(&mut *conn).await;
            done.unwrap();
        }
        drop(conn);
        let data = json!({ "title": "New" });
        posts.add("new", ItemStatus::Draft, data).await;
        let mut conn = posts.pool.acquire().await.unwrap();
        let mut seen = Vec::new();
        for some in ids.chunks(1) {
            let query = Query {
                among: Some(some),
                ..query.clone()
            };
            let page = list_in(&mut conn, &query, &posts.fields).await.unwrap();
            seen.extend(page.items.into_iter().map(|listed| listed.item.id));
        }
        let mut left = ids.clone();
        left.remove(3);
        assert_eq!(seen, left);
    }

    /// A few hundred ids are looked up, and not looked for in the whole list.
    #[tokio::test]
    async fn some_items_of_a_long_list_are_found_by_their_ids() {
        let posts = world().await;
        let some = vec!["x".to_owned(); 200];
        let place = gesso_core::reach::Place::Item {
            collection: posts.collection.id.clone(),
            id: "x".into(),
        };
        for key in ["$updated_at", "$slug", "$position", "$title", "title"] {
            let sort = SortKey::asc(key);
            let cursor = encode(&json!("x"), "y", &sort);
            for after in [None, Some(&*cursor)] {
                for state in [None, Some(State::Trashed)] {
                    for reach in [Reach::default(), Reach::only(vec![place.clone()])] {
                        let query = Query {
                            collection_id: &posts.collection.id,
                            sort: Some(sort.clone()),
                            state,
                            after,
                            reach,
                            among: Some(&some),
                            ..Query::default()
                        };
                        let plan = plan(&posts, &query, 200).await;
                        assert!(plan.contains("items_1 (id=?)"), "{key} {state:?}: {plan}");
                        assert!(!plan.contains("collection_id=?"), "{key}: {plan}");
                    }
                }
            }
        }
    }

    /// Two drafts or an empty trash among thousands of posts are found at once.
    #[tokio::test]
    async fn a_few_items_of_a_long_list_are_not_looked_for_in_all_of_it() {
        let posts = world().await;
        for (state, part) in [
            (State::Draft, "deleted_at=? AND published_at=?"),
            (State::Trashed, "deleted_at>?"),
            (State::Live, "deleted_at=? AND published_at>?"),
        ] {
            let query = Query {
                collection_id: &posts.collection.id,
                state: Some(state),
                ..Query::default()
            };
            let plan = plan(&posts, &query, 20_000).await;
            assert!(plan.contains(part), "{state:?}: {plan}");
        }
        // One page for all that are left, with thousands in the trash.
        let query = Query {
            collection_id: &posts.collection.id,
            ..Query::default()
        };
        let left = plan(&posts, &query, 50).await;
        assert!(left.contains("deleted_at=?"), "{left}");
        // An order without an index: only what matches is read, as before.
        // By something in the fields, not even that: their short values are enough.
        for (key, read) in [
            (
                "$created_at",
                "SEARCH i USING INDEX items_state_idx (collection_id=? AND deleted_at=?)",
            ),
            ("$title", "SEARCH d USING PRIMARY KEY (collection_id=?)"),
            ("title", "SEARCH d USING PRIMARY KEY (collection_id=?)"),
        ] {
            let query = Query {
                collection_id: &posts.collection.id,
                sort: Some(SortKey::asc(key)),
                ..Query::default()
            };
            let plan = plan(&posts, &query, 20_000).await;
            assert!(plan.contains(read), "{key}: {plan}");
        }
        let filters: Vec<Filter> =
            serde_json::from_value(json!([{ "field": "$position", "op": "eq", "value": 3 }]))
                .unwrap();
        let query = Query {
            collection_id: &posts.collection.id,
            filters: &filters,
            ..Query::default()
        };
        let plan = plan(&posts, &query, 20_000).await;
        assert!(plan.contains("position=?"), "{plan}");
    }

    #[tokio::test]
    async fn an_item_knows_its_neighbours_in_the_list_it_was_opened_from() {
        let posts = world().await;
        let id = |slug: &'static str| {
            let posts = &posts;
            async move { posts.get(slug).await.id }
        };
        let (one, two, three, four) = (
            id("one").await,
            id("two").await,
            id("three").await,
            id("four").await,
        );
        let mut conn = posts.pool.acquire().await.unwrap();
        let mut query = Query {
            collection_id: &posts.collection.id,
            sort: Some(SortKey::asc("title")),
            limit: 1,
            ..Query::default()
        };
        let place = place_in(&mut conn, &query, &posts.fields, &two).await;
        let wanted = Place {
            previous: Some(four.clone()),
            next: Some(three.clone()),
            number: 3,
            total: 4,
        };
        assert_eq!(place.unwrap(), Some(wanted));
        query.sort = Some(SortKey::desc("title"));
        let place = place_in(&mut conn, &query, &posts.fields, &three).await;
        assert_eq!(place.unwrap().unwrap().previous, None);
        query.text = "apple";
        let place = place_in(&mut conn, &query, &posts.fields, &one).await;
        let place = place.unwrap().unwrap();
        assert_eq!((place.previous, place.next), (Some(four), None));
        let place = place_in(&mut conn, &query, &posts.fields, &two).await;
        assert_eq!(place.unwrap(), None);
    }

    /// Every item of the list has the place that the list itself gives it, and
    /// everything else has none.
    async fn places_agree(posts: &Posts, query: Query<'_>) -> usize {
        let query = Query {
            collection_id: &posts.collection.id,
            limit: MAX_LIMIT,
            ..query
        };
        let mut conn = posts.pool.acquire().await.unwrap();
        let page = list_in(&mut conn, &query, &posts.fields).await.unwrap();
        let ids: Vec<String> = page.items.into_iter().map(|i| i.item.id).collect();
        assert_eq!(ids.len() as i64, page.total, "all on one page");
        let all: Vec<String> = sqlx::query_scalar("SELECT id FROM items")
            .fetch_all(&mut *conn)
            .await
            .unwrap();
        for id in &all {
            let wanted = ids.iter().position(|other| other == id).map(|at| Place {
                previous: at.checked_sub(1).map(|at| ids[at].clone()),
                next: ids.get(at + 1).cloned(),
                number: at as i64 + 1,
                total: page.total,
            });
            // Both ways, whichever is taken for this list.
            let place = place_in(&mut conn, &query, &posts.fields, id).await;
            assert_eq!(place.unwrap(), wanted, "{query:?}");
            let mut kept = placing(&query, &posts.fields, id, false).unwrap();
            let kept: Option<Place> = kept
                .build_query_as()
                .fetch_optional(&mut *conn)
                .await
                .unwrap();
            assert_eq!(kept, wanted, "{query:?}");
        }
        ids.len()
    }

    #[tokio::test]
    async fn every_list_agrees_with_the_places_in_it() {
        let posts = world().await;
        // More that are the same in what lists are sorted by.
        for (i, title) in ["apple", "Apple", "banana", "", "Zoë", "zoë"]
            .iter()
            .enumerate()
        {
            let data = json!({ "title": title, "rank": i % 2, "tags": ["a"] });
            posts
                .add(&format!("more-{i}"), ItemStatus::Draft, data)
                .await;
        }
        for sql in [
            "UPDATE items SET updated_at = 1000 + rowid % 3, created_at = 5, position = rowid % 4",
            "UPDATE items SET deleted_at = 9 WHERE slug IN ('two', 'more-1')",
        ] {
            sqlx::query(sql).execute(&posts.pool).await.unwrap();
        }
        let some: Vec<String> = sqlx::query_scalar("SELECT id FROM items WHERE slug LIKE 'more%'")
            .fetch_all(&posts.pool)
            .await
            .unwrap();
        let place = |id: String| gesso_core::reach::Place::Item {
            collection: posts.collection.id.clone(),
            id,
        };
        let part = Reach::only(some.into_iter().map(place).collect());
        let all = Reach::only(vec![gesso_core::reach::Place::Collection {
            id: posts.collection.id.clone(),
        }]);
        let filter = |field: &str, value: Value| -> Vec<Filter> {
            let filter = json!({ "field": field, "op": "eq", "value": value });
            vec![serde_json::from_value(filter).unwrap()]
        };
        let (tag, position) = (filter("tags", json!("a")), filter("$position", json!(1)));
        let keys = [
            "$updated_at",
            "$slug",
            "$position",
            "$created_at",
            "$published_at",
            "$author",
            "$title",
            "title",
            "rank",
            "on",
        ];
        for (field, dir) in keys
            .iter()
            .flat_map(|key| [(*key, Dir::Asc), (*key, Dir::Desc)])
        {
            let base = Query {
                sort: Some(SortKey {
                    field: field.into(),
                    dir,
                }),
                ..Query::default()
            };
            let mut found = Vec::new();
            for state in [
                None,
                Some(State::Draft),
                Some(State::Live),
                Some(State::Trashed),
            ] {
                let query = Query {
                    state,
                    ..base.clone()
                };
                found.push(places_agree(&posts, query).await);
            }
            for text in ["apple", "zoë", "nothing"] {
                let query = Query {
                    text,
                    ..base.clone()
                };
                found.push(places_agree(&posts, query).await);
            }
            for filters in [&tag, &position] {
                let query = Query {
                    filters,
                    ..base.clone()
                };
                found.push(places_agree(&posts, query).await);
            }
            for reach in [&part, &all, &Reach::only(vec![])] {
                let query = Query {
                    reach: reach.clone(),
                    ..base.clone()
                };
                found.push(places_agree(&posts, query).await);
            }
            assert_eq!(found[..4], [8, 6, 2, 2], "{field} {dir:?}");
            assert_eq!(found[9..], [5, 8, 0], "{field} {dir:?}");
        }
        // Nearly all of it in the trash.
        sqlx::query("UPDATE items SET deleted_at = 9 WHERE slug NOT IN ('one', 'four')")
            .execute(&posts.pool)
            .await
            .unwrap();
        assert_eq!(places_agree(&posts, Query::default()).await, 2);
    }

    /// Steps of SQLite for the place of the item in the middle of a list.
    async fn steps(posts: &Posts, sort: SortKey) -> usize {
        let query = Query {
            collection_id: &posts.collection.id,
            sort: Some(sort.clone()),
            ..Query::default()
        };
        let mut conn = posts.pool.acquire().await.unwrap();
        let near = near(&mut conn, &query, &sort).await.unwrap();
        let mut sql = placing(&query, &posts.fields, "i0500", near).unwrap();
        let count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let more = count.clone();
        conn.lock_handle()
            .await
            .unwrap()
            .set_progress_handler(10, move || {
                more.fetch_add(10, std::sync::atomic::Ordering::Relaxed);
                true
            });
        let place: Place = sql.build_query_as().fetch_one(&mut *conn).await.unwrap();
        conn.lock_handle().await.unwrap().remove_progress_handler();
        assert_eq!(place.total, 1000);
        count.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Numbering a sorted list took over 100 steps for each of its items.
    #[tokio::test]
    async fn the_place_of_an_item_is_found_without_sorting_the_list() {
        let posts = posts(vec![field("title", FieldType::Text, json!({}))]).await;
        sqlx::query(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 1000)
             INSERT INTO items (id, collection_id, slug, data_json, created_at, updated_at, position)
             SELECT printf('i%04d', i), ?, printf('post-%04d', i),
                    json_object('title', 'Post ' || i), i, i, i FROM n",
        )
        .bind(&posts.collection.id)
        .execute(&posts.pool)
        .await
        .unwrap();
        for (key, most) in [
            ("$updated_at", 20_000),
            ("$slug", 20_000),
            ("$position", 20_000),
            ("$created_at", 80_000),
            ("$title", 80_000),
        ] {
            for sort in [SortKey::asc(key), SortKey::desc(key)] {
                let steps = steps(&posts, sort).await;
                assert!(steps < most, "{key}: {steps}");
            }
        }
    }

    #[tokio::test]
    async fn a_search_of_the_site_puts_titles_that_start_with_it_first() {
        let posts = world().await;
        let site = posts.collection.site_id.clone();
        posts
            .add("five", ItemStatus::Draft, json!({ "title": "Pineapple" }))
            .await;
        let gone = posts.get("three").await.id;
        let mut tx = crate::begin_immediate(&posts.pool).await.unwrap();
        items::trash_in(&mut tx, &gone).await.unwrap();
        let mut found = Vec::new();
        for (site, text) in [(&*site, "APPLE"), (&site, "cherry"), ("other", "apple")] {
            let items = find_in(&mut tx, site, text, 10, &Reach::Everywhere)
                .await
                .unwrap();
            found.push(items.into_iter().map(|i| i.title).collect::<Vec<_>>());
        }
        found[0][..2].sort();
        assert_eq!(found[0], ["Apple", "apple pie", "Pineapple"]);
        assert!(found[1].is_empty() && found[2].is_empty());
        assert_eq!(
            find_in(&mut tx, &site, "", 2, &Reach::Everywhere)
                .await
                .unwrap()
                .len(),
            2
        );
        for item in find_in(&mut tx, &site, "", 10, &Reach::Everywhere)
            .await
            .unwrap()
        {
            assert_eq!(item.standing.public, item.state != "draft", "{item:?}");
        }
    }

    /// Without a text, the last edited of all collections, and only of the part
    /// of the site somebody works on.
    #[tokio::test]
    async fn the_last_edited_come_from_every_collection() {
        let posts = world().await;
        let site = posts.collection.site_id.clone();
        let two = posts.get("two").await.id;
        let mut conn = posts.pool.acquire().await.unwrap();
        for (id, route, site) in [("c2", "more", &*site), ("c3", "else", "s2")] {
            sqlx::query("INSERT OR IGNORE INTO sites (id, name, domain, created_at) VALUES (?1, 'x', ?1, 1)")
                .bind(site)
                .execute(&mut *conn)
                .await
                .unwrap();
            sqlx::query(
                "INSERT INTO collections (id, site_id, name, slug, route, title_field)
                 VALUES (?1, ?2, ?3, ?3, ?3, 'title')",
            )
            .bind(id)
            .bind(site)
            .bind(route)
            .execute(&mut *conn)
            .await
            .unwrap();
            for n in 0..6 {
                sqlx::query(
                    "INSERT INTO items (id, collection_id, slug, data_json, created_at, updated_at, deleted_at)
                     VALUES (?1 || ?2, ?1, 'n' || ?2, '{}', 1, 1, iif(?2 = 3, 1, NULL))",
                )
                .bind(id)
                .bind(n)
                .execute(&mut *conn)
                .await
                .unwrap();
            }
        }
        let all: Vec<(String, String)> = sqlx::query_as(
            "SELECT i.id, i.collection_id FROM items i JOIN collections c ON c.id = i.collection_id
             WHERE c.site_id = ? AND i.deleted_at IS NULL",
        )
        .bind(&site)
        .fetch_all(&mut *conn)
        .await
        .unwrap();
        assert_eq!(all.len(), 9);
        let place = |collection: &str, id: &str| gesso_core::reach::Place::Item {
            collection: collection.into(),
            id: id.into(),
        };
        let part = Reach::only(vec![
            place("c2", "c21"),
            place("c2", "c23"),
            place("c3", "c31"),
            place(&posts.collection.id, &two),
        ]);
        // By another order of the same moments each time.
        for step in [1, 2, 4, 5, 7] {
            for (at, (id, _)) in all.iter().enumerate() {
                sqlx::query("UPDATE items SET updated_at = ? WHERE id = ?")
                    .bind((at as i64 * step) % 9 / 2 + 5)
                    .bind(id)
                    .execute(&mut *conn)
                    .await
                    .unwrap();
            }
            for (reach, many) in [(&Reach::Everywhere, 9), (&part, 2)] {
                let sql = format!(
                    "SELECT i.id FROM items i JOIN collections c ON c.id = i.collection_id
                     WHERE c.site_id = ? AND i.deleted_at IS NULL AND {}
                     ORDER BY i.updated_at DESC, i.id DESC",
                    reach.items("i")
                );
                let wanted: Vec<String> = sqlx::query_scalar(AssertSqlSafe(sql))
                    .bind(&site)
                    .fetch_all(&mut *conn)
                    .await
                    .unwrap();
                assert_eq!(wanted.len(), many);
                for limit in [1, 2, 4, 50] {
                    let found = find_in(&mut conn, &site, " ", limit, reach).await.unwrap();
                    let found: Vec<String> = found.into_iter().map(|item| item.id).collect();
                    assert_eq!(found, wanted[..many.min(limit as usize)], "{step} {limit}");
                }
            }
        }
    }

    #[tokio::test]
    async fn a_filter_finds_everything_it_names() {
        let posts = world().await;
        let mut one = posts.get("one").await;
        one.data.insert("rank".into(), json!(4));
        posts.save(&one).await;
        let four = posts.get("four").await.id;
        // Plan the change of a live item, and the first publish of a draft.
        for id in [&one.id, &posts.get("two").await.id] {
            sqlx::query(
                "INSERT INTO schedules (target_kind, target_id, publish_at, due_at, revision, status)
                 VALUES ('item', ?, '2099-01-01T00:00:00.000Z', 4070908800000, 1, 'pending')",
            )
            .bind(id)
            .execute(&posts.pool)
            .await
            .unwrap();
        }
        posts
            .add("five", ItemStatus::Draft, json!({ "title": "Fig" }))
            .await;
        let mut tx = crate::begin_immediate(&posts.pool).await.unwrap();
        items::trash_in(&mut tx, &four).await.unwrap();
        tx.commit().await.unwrap();
        for (state, wanted) in [
            (Some(State::Draft), vec!["five"]),
            (Some(State::Live), vec!["one", "three"]),
            (Some(State::Changed), vec!["one"]),
            (Some(State::Scheduled), vec!["one", "two"]),
            (Some(State::Trashed), vec!["four"]),
            (None, vec!["five", "one", "three", "two"]),
        ] {
            let query = Query {
                state,
                sort: Some(SortKey::asc("$slug")),
                ..Query::default()
            };
            assert_eq!(slugs(&posts, query).await, wanted, "{state:?}");
        }
        let mut conn = posts.pool.acquire().await.unwrap();
        let counts = counts_in(&mut conn, &posts.collection.id, &Reach::Everywhere)
            .await
            .unwrap();
        let wanted = Counts {
            draft: 1,
            live: 2,
            published: 1,
            changed: 1,
            trashed: 1,
            scheduled: 2,
            approved: 0,
            total: 4,
        };
        assert_eq!(counts, wanted);
        drop(conn);
        published::publish_item(&posts.pool, &one.id).await.unwrap();
        let (two, three) = (posts.get("two").await, posts.get("three").await);
        let mut conn = posts.pool.acquire().await.unwrap();
        let site = &posts.collection.site_id;
        let ids = [one.id.clone(), "nothing".into()];
        let named = choices_in(&mut conn, site, &ids, &Reach::Everywhere)
            .await
            .unwrap();
        assert_eq!(named.len(), 1);
        assert_eq!((&*named[0].title, &*named[0].state), ("Apple", "published"));

        // In the order they are asked for, each once.
        for order in [[&three, &one, &two], [&two, &three, &one]] {
            let ids = order.map(|item| item.id.clone());
            let twice = [&ids[..], &ids[..1]].concat();
            let named = choices_in(&mut conn, site, &twice, &Reach::Everywhere)
                .await
                .unwrap();
            let named: Vec<String> = named.into_iter().map(|named| named.id).collect();
            assert_eq!(named, ids);
        }
    }
}
