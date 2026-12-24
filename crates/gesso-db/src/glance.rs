//! The items that one page shows, out of a collection that can have thousands.
//!
//! The order of a list is made from what `live_items` and `draft_items` have:
//! the values of every item without its long texts. Only the items that are
//! shown in the end are read whole.

use crate::published::{live_items, LiveRow, PublishedItem};
use crate::{drafts, parse_some, DbError};
use serde_json::Value;
use sqlx::{AssertSqlSafe, FromRow, SqliteConnection};
use std::collections::HashMap;

/// Which version of the items a page is made from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Version {
    /// What visitors see.
    Live,
    /// Every draft, as if it went live now.
    Draft,
}

impl Version {
    /// Table with the short values.
    fn short(self) -> &'static str {
        match self {
            Self::Live => "live_items",
            Self::Draft => "draft_items",
        }
    }

    /// Ids and dates of the collection `?1` from an index that has both.
    fn dates(self) -> &'static str {
        match self {
            Self::Live => {
                "(SELECT id, first_published_at AS date FROM items
                  WHERE collection_id = ?1 AND published_at IS NOT NULL)"
            }
            Self::Draft => {
                "(SELECT item_id AS id, first_published_at AS date
                  FROM draft_items INDEXED BY draft_items_newest WHERE collection_id = ?1)"
            }
        }
    }
}

/// Place of an item among all by their dates. Of equal ones the one that was
/// made last is the newest.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, FromRow)]
pub struct Date {
    pub date: i64,
    pub id: String,
}

impl Date {
    pub fn of(item: &PublishedItem) -> Self {
        Self {
            date: item.published_at,
            id: item.id.clone(),
        }
    }
}

/// How many items a collection has, without those in `but`.
pub async fn count(
    conn: &mut SqliteConnection,
    collection_id: &str,
    version: Version,
    but: &[&str],
) -> Result<usize, DbError> {
    let sql = format!(
        "SELECT count(*) FROM {} WHERE id NOT IN (SELECT value FROM json_each(?2))",
        version.dates()
    );
    let count: i64 = sqlx::query_scalar(AssertSqlSafe(sql))
        .bind(collection_id)
        .bind(serde_json::to_string(but)?)
        .fetch_one(conn)
        .await?;
    Ok(usize::try_from(count).unwrap_or_default())
}

/// A stretch of the items of a collection by their dates.
#[derive(Debug, Clone, Copy)]
pub struct Stretch<'a> {
    /// The oldest first instead of the newest.
    pub oldest: bool,
    /// It goes on behind this one.
    pub after: Option<&'a Date>,
    pub most: usize,
}

impl Stretch<'_> {
    /// Its dates, as a query after [`Version::dates`], with `?2` to `?4`.
    fn sql(&self) -> &'static str {
        match self.oldest {
            false => "WHERE (date, id) < (?2, ?3) ORDER BY date DESC, id DESC LIMIT ?4",
            true => "WHERE (date, id) > (?2, ?3) ORDER BY date, id LIMIT ?4",
        }
    }

    fn start(&self) -> (i64, &str) {
        match self.after {
            Some(after) => (after.date, &after.id),
            None if self.oldest => (i64::MIN, ""),
            None => (i64::MAX, "~"),
        }
    }

    fn most(&self) -> i64 {
        i64::try_from(self.most).unwrap_or(i64::MAX)
    }
}

/// Ids and dates of a stretch, in its order.
pub async fn dates(
    conn: &mut SqliteConnection,
    collection_id: &str,
    version: Version,
    stretch: Stretch<'_>,
) -> Result<Vec<Date>, DbError> {
    let sql = format!("SELECT date, id FROM {} {}", version.dates(), stretch.sql());
    let (date, id) = stretch.start();
    Ok(sqlx::query_as(AssertSqlSafe(sql))
        .bind(collection_id)
        .bind(date)
        .bind(id)
        .bind(stretch.most())
        .fetch_all(conn)
        .await?)
}

/// Which items to look at.
#[derive(Debug, Clone, Copy)]
pub enum Which<'a> {
    /// Of one collection.
    All(&'a str),
    Stretch(&'a str, Stretch<'a>),
    /// Of any collection.
    Ids(&'a [String]),
}

/// An item, and the collection it is in.
#[derive(Debug, FromRow)]
pub struct Found {
    pub collection_id: String,
    #[sqlx(flatten)]
    pub row: LiveRow,
}

/// Items with only the fields that `keep` wants and nothing for search engines,
/// each with the id of its collection.
pub async fn look(
    conn: &mut SqliteConnection,
    version: Version,
    which: Which<'_>,
    keep: &(dyn Fn(&str) -> bool + Sync),
) -> Result<Vec<(String, PublishedItem)>, DbError> {
    let short = version.short();
    let from = match which {
        Which::All(_) => format!("{short} l"),
        // By id: SQLite would go through whole collections.
        Which::Ids(_) => format!(
            "json_each(?1) v CROSS JOIN items i ON i.id = v.value
             CROSS JOIN {short} l ON l.collection_id = i.collection_id AND l.item_id = i.id"
        ),
        Which::Stretch(_, stretch) => format!(
            "(SELECT id FROM {} {}) s
             CROSS JOIN {short} l ON l.collection_id = ?1 AND l.item_id = s.id",
            version.dates(),
            stretch.sql()
        ),
    };
    let only = match which {
        Which::All(_) => "WHERE l.collection_id = ?1",
        _ => "",
    };
    let sql = format!(
        "SELECT l.collection_id, l.item_id AS id, l.slug AS published_slug,
                l.short_json AS published_data_json, '{{}}' AS published_seo_json,
                l.published_at, l.first_published_at, l.position,
                coalesce(u.display_name, u.name) AS author
         FROM {from} LEFT JOIN users u ON u.id = l.created_by {only}"
    );
    let query = sqlx::query_as::<_, Found>(AssertSqlSafe(sql));
    let query = match which {
        Which::All(id) => query.bind(id),
        Which::Ids(ids) => query.bind(serde_json::to_string(ids)?),
        Which::Stretch(id, stretch) => {
            let (date, after) = stretch.start();
            (query.bind(id).bind(date).bind(after.to_owned())).bind(stretch.most())
        }
    };
    let mut out = Vec::new();
    let mut cut: Vec<String> = Vec::new();
    for Found { collection_id, row } in query.fetch_all(&mut *conn).await? {
        let data = parse_some(row.data(), "short_json", &|key| keep(key))?;
        if data.values().any(Value::is_object) {
            cut.push(row.id().to_owned());
        }
        out.push((collection_id, row.with(data)));
    }
    if !cut.is_empty() {
        // A long text that the caller asked for after all.
        let mut whole = HashMap::new();
        for Found { row, .. } in rows(conn, version, &cut).await? {
            let data = parse_some(row.data(), "data_json", &|key| keep(key))?;
            whole.insert(row.id().to_owned(), data);
        }
        for (_, item) in &mut out {
            if let Some(data) = whole.remove(&item.id) {
                item.data = data;
            }
        }
    }
    Ok(out)
}

/// The items with these ids, whole. Not those that this version does not have.
pub async fn rows(
    conn: &mut SqliteConnection,
    version: Version,
    ids: &[String],
) -> Result<Vec<Found>, DbError> {
    // The plus: by id, not by what else is asked of them.
    let sql = match version {
        Version::Live => concat!(
            live_items!(from "json_each(?) v CROSS JOIN items i ON i.id = v.value"),
            live_items!(author),
            " WHERE +i.published_at IS NOT NULL"
        ),
        Version::Draft => concat!(
            drafts::draft_items!(from "json_each(?) v CROSS JOIN items i ON i.id = v.value"),
            live_items!(author),
            " WHERE +i.deleted_at IS NULL"
        ),
    };
    Ok(sqlx::query_as(sql)
        .bind(serde_json::to_string(ids)?)
        .fetch_all(conn)
        .await?)
}
