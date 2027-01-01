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
    fn dates(self, speaks: Option<Speaks<'_>>) -> String {
        match self {
            Self::Live => format!(
                "(SELECT id, first_published_at AS date FROM items{}
                  WHERE collection_id = ?1 AND published_at IS NOT NULL{})",
                // It has the slug too, see migration 0148. SQLite would take another
                // one to count, and look at every item.
                match speaks {
                    Some(_) => " INDEXED BY items_first_published_idx",
                    None => "",
                },
                self.only(speaks, "items.published_slug", "items.id")
            ),
            Self::Draft => format!(
                "(SELECT item_id AS id, first_published_at AS date
                  FROM draft_items INDEXED BY draft_items_newest WHERE collection_id = ?1{})",
                self.only(speaks, "draft_items.slug", "draft_items.item_id")
            ),
        }
    }

    /// Condition for the items that a list in this language shows.
    fn only(self, speaks: Option<Speaks<'_>>, slug: &str, id: &str) -> String {
        let Some(speaks) = speaks else {
            return String::new();
        };
        let main = format!("instr({slug}, '/') = 0");
        if speaks.folder.is_empty() {
            return format!(" AND {main}");
        }
        // Letters, digits and hyphens, whatever somebody put into the settings.
        let plain = |text: &str| -> String {
            let kept = text
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '-');
            kept.collect()
        };
        let folder = plain(speaks.folder);
        let own = format!("substr({slug}, 1, {}) = '{folder}/'", folder.len() + 1);
        if !speaks.falls_back {
            return format!(" AND {own}");
        }
        let there = match self {
            Self::Live => "j.published_at IS NOT NULL",
            Self::Draft => "j.deleted_at IS NULL",
        };
        let lang = plain(speaks.lang);
        format!(
            " AND ({own} OR ({main} AND NOT EXISTS (
                SELECT 1 FROM translations t
                JOIN translations o ON o.group_id = t.group_id AND o.lang = '{lang}'
                JOIN items j ON j.id = o.target_id
                WHERE t.target_id = {id} AND {there})))"
        )
    }
}

/// The language of a list, on a site with several.
#[derive(Debug, Clone, Copy)]
pub struct Speaks<'a> {
    pub lang: &'a str,
    /// Empty for the main language.
    pub folder: &'a str,
    /// The items have no pages of their own, and stand as they are where nobody
    /// has translated them.
    pub falls_back: bool,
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

/// Items that visitors see and that have the item `to` in their field `key`,
/// see migration 0138.
#[derive(Debug, Clone, Copy)]
pub struct Linked<'a> {
    pub key: &'a str,
    pub to: &'a str,
}

/// Ids and dates like [`Version::dates`] of those that point at `?6` with `?7`.
const LINKED: &str = "(SELECT item_id AS id, date FROM live_links
     WHERE collection_id = ?1 AND target = ?6 AND key = ?7)";

/// How many items of a collection point at one.
pub async fn count_linked(
    conn: &mut SqliteConnection,
    collection_id: &str,
    linked: Linked<'_>,
) -> Result<usize, DbError> {
    let sql = "SELECT count(*) FROM live_links WHERE collection_id = ? AND target = ? AND key = ?";
    let count = sqlx::query_scalar::<_, i64>(sql).bind(collection_id);
    let count = count.bind(linked.to).bind(linked.key).fetch_one(conn);
    Ok(usize::try_from(count.await?).unwrap_or_default())
}

/// [`dates`] of what visitors see, of those only that point at one item if
/// `linked` names it.
pub async fn dates_linked(
    conn: &mut SqliteConnection,
    collection_id: &str,
    linked: Option<Linked<'_>>,
    stretch: Stretch<'_>,
) -> Result<Vec<Date>, DbError> {
    let Some(linked) = linked else {
        return dates(conn, collection_id, Version::Live, None, stretch).await;
    };
    let sql = format!("SELECT date, id FROM {LINKED} {}", stretch.sql());
    let (date, id) = stretch.start();
    Ok(sqlx::query_as(AssertSqlSafe(sql))
        .bind(collection_id)
        .bind(date)
        .bind(id)
        .bind(stretch.most())
        .bind(stretch.skip())
        .bind(linked.to)
        .bind(linked.key)
        .fetch_all(conn)
        .await?)
}

/// On a site with several languages: all of those that have one of the items `to` in
/// their field `key` and that a list in this language shows, the newest first.
pub async fn dates_naming(
    conn: &mut SqliteConnection,
    collection_id: &str,
    key: &str,
    to: &[&str],
    speaks: Speaks<'_>,
) -> Result<Vec<Date>, DbError> {
    // One that has the same in two languages is there once.
    let sql = format!(
        "SELECT DISTINCT l.date, l.item_id AS id FROM live_links l
         CROSS JOIN live_items s ON s.collection_id = l.collection_id AND s.item_id = l.item_id
         WHERE l.collection_id = ?1 AND l.key = ?2
           AND l.target IN (SELECT value FROM json_each(?3)){}
         ORDER BY 1 DESC, 2 DESC",
        Version::Live.only(Some(speaks), "s.slug", "l.item_id")
    );
    Ok(sqlx::query_as(AssertSqlSafe(sql))
        .bind(collection_id)
        .bind(key)
        .bind(serde_json::to_string(to)?)
        .fetch_all(conn)
        .await?)
}

/// How many of them are newer than `date`.
pub async fn newer_linked(
    conn: &mut SqliteConnection,
    collection_id: &str,
    linked: Linked<'_>,
    date: &Date,
) -> Result<usize, DbError> {
    let sql = "SELECT count(*) FROM live_links WHERE collection_id = ? AND target = ? AND key = ?
         AND (date, item_id) > (?, ?)";
    let count = sqlx::query_scalar::<_, i64>(sql).bind(collection_id);
    let count = count.bind(linked.to).bind(linked.key);
    let count = count.bind(date.date).bind(&date.id).fetch_one(conn);
    Ok(usize::try_from(count.await?).unwrap_or_default())
}

/// How many items a collection has, without those in `but`.
pub async fn count(
    conn: &mut SqliteConnection,
    collection_id: &str,
    version: Version,
    speaks: Option<Speaks<'_>>,
    but: &[&str],
) -> Result<usize, DbError> {
    let sql = format!(
        "SELECT count(*) FROM {} WHERE id NOT IN (SELECT value FROM json_each(?2))",
        version.dates(speaks)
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
    /// It begins behind so many more.
    pub skip: usize,
    pub most: usize,
}

impl Stretch<'_> {
    /// Its dates, as a query after [`Version::dates`], with `?2` to `?5`.
    fn sql(&self) -> &'static str {
        match self.oldest {
            false => "WHERE (date, id) < (?2, ?3) ORDER BY date DESC, id DESC LIMIT ?4 OFFSET ?5",
            true => "WHERE (date, id) > (?2, ?3) ORDER BY date, id LIMIT ?4 OFFSET ?5",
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

    fn skip(&self) -> i64 {
        i64::try_from(self.skip).unwrap_or(i64::MAX)
    }
}

/// Ids and dates of a stretch, in its order.
pub async fn dates(
    conn: &mut SqliteConnection,
    collection_id: &str,
    version: Version,
    speaks: Option<Speaks<'_>>,
    stretch: Stretch<'_>,
) -> Result<Vec<Date>, DbError> {
    let sql = format!(
        "SELECT date, id FROM {} {}",
        version.dates(speaks),
        stretch.sql()
    );
    let (date, id) = stretch.start();
    Ok(sqlx::query_as(AssertSqlSafe(sql))
        .bind(collection_id)
        .bind(date)
        .bind(id)
        .bind(stretch.most())
        .bind(stretch.skip())
        .fetch_all(conn)
        .await?)
}

/// Which items to look at.
#[derive(Debug, Clone, Copy)]
pub enum Which<'a> {
    /// Of one collection.
    All(&'a str),
    Stretch(&'a str, Stretch<'a>),
    /// Of one collection, those whose field `key` can have `id` in it. Some
    /// have it somewhere else.
    Naming {
        collection: &'a str,
        key: &'a str,
        id: &'a str,
    },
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
    speaks: Option<Speaks<'_>>,
    keep: &(dyn Fn(&str) -> bool + Sync),
) -> Result<Vec<(String, PublishedItem)>, DbError> {
    let short = version.short();
    let from = match which {
        Which::All(_) | Which::Naming { .. } => format!("{short} l"),
        // By id: SQLite would go through whole collections.
        Which::Ids(_) => format!(
            "json_each(?1) v CROSS JOIN items i ON i.id = v.value
             CROSS JOIN {short} l ON l.collection_id = i.collection_id AND l.item_id = i.id"
        ),
        Which::Stretch(_, stretch) => format!(
            "(SELECT id FROM {} {}) s
             CROSS JOIN {short} l ON l.collection_id = ?1 AND l.item_id = s.id",
            version.dates(speaks),
            stretch.sql()
        ),
    };
    let only = match which {
        Which::All(_) => "WHERE l.collection_id = ?1",
        // On a site with several languages, by the name of the same one there.
        Which::Naming { .. } if speaks.is_some() => {
            "WHERE l.collection_id = ?1
               AND (instr(l.short_json, ?2) > 0 OR instr(l.short_json, ?3) > 0
                    OR EXISTS (SELECT 1 FROM translations t
                               JOIN translations o ON o.group_id = t.group_id
                               WHERE t.target_id = ?2 AND instr(l.short_json, o.target_id) > 0))"
        }
        Which::Naming { .. } => {
            "WHERE l.collection_id = ?1
               AND (instr(l.short_json, ?2) > 0 OR instr(l.short_json, ?3) > 0)"
        }
        _ => "",
    };
    let only = match which {
        Which::All(_) | Which::Naming { .. } => {
            format!("{only}{}", version.only(speaks, "l.slug", "l.item_id"))
        }
        _ => only.to_owned(),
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
        Which::Naming {
            collection,
            key,
            id,
        } => {
            // Or it is too long, and only the item itself knows.
            let left_out = format!("{}:{{}}", Value::from(key));
            query.bind(collection).bind(id).bind(left_out)
        }
        Which::Ids(ids) => query.bind(serde_json::to_string(ids)?),
        Which::Stretch(id, stretch) => {
            let (date, after) = stretch.start();
            let query = query.bind(id).bind(date).bind(after.to_owned());
            query.bind(stretch.most()).bind(stretch.skip())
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::items::tests::{field, posts};
    use gesso_core::content::{new_id, FieldType, ItemStatus};
    use serde_json::json;

    fn slugs(found: &[(String, PublishedItem)]) -> Vec<&str> {
        let mut slugs: Vec<&str> = found.iter().map(|(_, item)| &*item.slug).collect();
        slugs.sort_unstable();
        slugs
    }

    /// The rows of the items hold their texts, so on a site with many of them it is
    /// those that cost. The index has all that decides, and is in the right order.
    #[tokio::test]
    async fn a_list_in_one_language_goes_by_an_index_with_the_slug() {
        let posts = posts(vec![]).await;
        let columns = "SELECT name FROM pragma_index_info('items_first_published_idx')";
        let columns = sqlx::query_scalar::<_, String>(columns).fetch_all(&posts.pool);
        let columns = columns.await.unwrap().join(" ");
        assert_eq!(
            columns,
            "collection_id first_published_at id published_slug"
        );
        let speaks = |falls_back| Speaks {
            lang: "pt-BR",
            folder: "pt-br",
            falls_back,
        };
        for falls_back in [false, true] {
            let all = Version::Live.dates(Some(speaks(falls_back)));
            for sql in [
                format!("SELECT count(*) FROM {all}"),
                format!("SELECT id, date FROM {all} ORDER BY date DESC, id DESC LIMIT 9"),
            ] {
                let plan = sqlx::query(AssertSqlSafe(format!("EXPLAIN QUERY PLAN {sql}")));
                let plan = plan.bind(&posts.collection.id).fetch_all(&posts.pool);
                let plan: Vec<String> = (plan.await.unwrap().iter())
                    .map(|row| sqlx::Row::get(row, "detail"))
                    .collect();
                let index = "INDEX items_first_published_idx (collection_id=?)";
                assert!(plan.iter().any(|step| step.ends_with(index)), "{plan:?}");
                let sorts = plan.iter().any(|step| step.contains("TEMP B-TREE"));
                assert!(!sorts, "{plan:?}");
            }
        }
    }

    #[tokio::test]
    async fn what_points_at_an_item_is_known_by_date() {
        let to = |key| field(key, FieldType::Reference, json!({ "collection": "posts" }));
        let more = field(
            "more",
            FieldType::MultiRef,
            json!({ "collection": "posts" }),
        );
        let posts = posts(vec![to("by"), more]).await;
        let draft = |slug| posts.add(slug, ItemStatus::Draft, json!({}));
        let (ann, bob) = (draft("ann").await.id, draft("bob").await.id);
        let mut ids = Vec::new();
        for (slug, status, data) in [
            ("a", ItemStatus::Published, json!({ "by": ann })),
            (
                "b",
                ItemStatus::Published,
                json!({ "by": bob, "more": [ann, bob, ann] }),
            ),
            ("c", ItemStatus::Draft, json!({ "by": ann })),
            ("d", ItemStatus::Published, json!({ "by": ann, "more": [] })),
        ] {
            ids.push(posts.add(slug, status, data).await.id);
        }
        let day = "UPDATE items SET first_published_at = ? WHERE id = ?";
        for (id, day_) in ids.iter().zip([30, 20, 10, 40]) {
            let set = sqlx::query(day).bind(day_).bind(id);
            set.execute(&posts.pool).await.unwrap();
        }
        let collection = posts.collection.id.as_str();
        let all = async |key: &str, to: &str| {
            let mut conn = posts.pool.acquire().await.unwrap();
            let linked = Linked { key, to };
            let stretch = Stretch {
                oldest: false,
                after: None,
                skip: 0,
                most: 9,
            };
            let found = dates_linked(&mut conn, collection, Some(linked), stretch).await;
            let found = found.unwrap();
            let count = count_linked(&mut conn, collection, linked).await.unwrap();
            assert_eq!(count, found.len());
            for (at, date) in found.iter().enumerate() {
                let newer = newer_linked(&mut conn, collection, linked, date).await;
                assert_eq!(newer.unwrap(), at);
            }
            let days = found.iter().map(|date| date.date);
            days.collect::<Vec<_>>()
        };
        assert_eq!(all("by", &ann).await, [40, 30]);
        assert_eq!(all("more", &ann).await, [20]);
        let run = async |sql: &'static str, id: &str| {
            let done = sqlx::query(sql).bind(id).execute(&posts.pool).await;
            assert_eq!(done.unwrap().rows_affected(), 1);
        };
        run("UPDATE items SET published_at = NULL WHERE id = ?", &ids[3]).await;
        assert_eq!(all("by", &ann).await, [30]);
        run("DELETE FROM items WHERE id = ?", &ids[0]).await;
        assert_eq!(all("by", &ann).await, [] as [i64; 0]);
        // Another field, over what the items have.
        run(
            "UPDATE fields SET type = 'text' WHERE key = 'by' AND collection_id = ?",
            collection,
        )
        .await;
        assert_eq!(all("by", &bob).await, [] as [i64; 0]);
        run(
            "UPDATE fields SET type = 'ref' WHERE key = 'by' AND collection_id = ?",
            collection,
        )
        .await;
        assert_eq!(all("by", &bob).await, [20]);
        run(
            "DELETE FROM fields WHERE key = 'by' AND collection_id = ?",
            collection,
        )
        .await;
        assert_eq!(all("by", &bob).await, [] as [i64; 0]);
        assert_eq!(all("more", &bob).await, [20]);
    }

    #[tokio::test]
    async fn short_values_say_the_same_as_the_items() {
        let plain = |key| field(key, FieldType::Json, json!({}));
        let posts = posts(vec![plain("tag"), plain("body")]).await;
        let (wanted, other) = (new_id(), new_id());
        let mut many: Vec<String> = (0..30).map(|_| new_id()).collect();
        many.push(wanted.clone());
        let long = "word ".repeat(200);
        for (slug, data) in [
            ("one", json!({ "tag": wanted, "body": long })),
            ("many", json!({ "tag": many, "body": long })),
            ("other", json!({ "tag": other, "body": long })),
            ("elsewhere", json!({ "tag": other, "body": wanted })),
        ] {
            posts.add(slug, ItemStatus::Published, data).await;
        }
        posts
            .add("draft", ItemStatus::Draft, json!({ "tag": wanted }))
            .await;
        let mut conn = posts.pool.acquire().await.unwrap();
        let collection = posts.collection.id.as_str();
        let naming = Which::Naming {
            collection,
            key: "tag",
            id: &wanted,
        };
        let tag = |key: &str| key == "tag";
        let live = look(&mut conn, Version::Live, naming, None, &tag)
            .await
            .unwrap();
        assert_eq!(slugs(&live), ["elsewhere", "many", "one"]);
        for (_, item) in &live {
            let keys: Vec<&String> = item.data.keys().collect();
            assert_eq!(keys, ["tag"]);
        }
        let of_many = live.iter().find(|(_, item)| item.slug == "many").unwrap();
        assert_eq!(of_many.1.data["tag"], json!(many));
        let drafts = look(&mut conn, Version::Draft, naming, None, &tag)
            .await
            .unwrap();
        assert_eq!(slugs(&drafts), ["draft", "elsewhere", "many", "one"]);

        // One after the other from the newest, each time from where it ended.
        let all = look(
            &mut conn,
            Version::Live,
            Which::All(collection),
            None,
            &|_| true,
        );
        let all = all.await.unwrap();
        assert!(all.iter().all(|(_, item)| item.data["body"].is_string()));
        let mut dates: Vec<Date> = all.iter().map(|(_, item)| Date::of(item)).collect();
        for oldest in [true, false] {
            dates.sort();
            if !oldest {
                dates.reverse();
            }
            let mut read: Vec<Date> = Vec::new();
            loop {
                let stretch = Stretch {
                    oldest,
                    after: read.last(),
                    skip: 0,
                    most: 3,
                };
                let some = super::dates(&mut conn, collection, Version::Live, None, stretch);
                let some = some.await.unwrap();
                read.extend(some.iter().cloned());
                if some.len() < 3 {
                    break;
                }
            }
            assert_eq!(read, dates);
        }
        let but = [all[0].1.id.as_str()];
        assert_eq!(
            count(&mut conn, collection, Version::Live, None, &but)
                .await
                .unwrap(),
            3
        );
        assert_eq!(
            count(&mut conn, collection, Version::Draft, None, &but)
                .await
                .unwrap(),
            4
        );
    }
}
