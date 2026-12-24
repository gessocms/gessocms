//! Dates of imported items that were only a day at the source: no moment before
//! it is known where the site is. Each is stored as the moment its day begins
//! there, and moves when the site gets another time zone.
//!
//! Imports from before this stored midnight UTC and did not say whether the
//! source named a time. Only a person can tell: see [`unclear_in`].

use crate::collections::{self, Rewrite};
use crate::{items, DbError};
use gesso_core::content::value::{ms_from_utc, utc_from_ms, Data};
use gesso_core::content::{Collection, Field, FieldType, Item, PUBLISHED_AT};
use gesso_core::zone::Zone;
use serde_json::{json, Value};
use sqlx::SqliteConnection;
use std::collections::HashMap;

const DAY_MS: i64 = 86_400_000;
/// Items that are read and written at a time.
const PART: i64 = 200;

/// Remember which dates of a new item are days: the id of the field, or `""` for
/// the publication date, and the moment it holds in `zone`.
pub async fn mark_in(
    conn: &mut SqliteConnection,
    item_id: &str,
    days: &[(String, i64)],
    zone: &Zone,
) -> Result<(), DbError> {
    for (field, at) in days {
        let mut day = zone.local_ms(*at);
        day.truncate(10);
        sqlx::query(
            "INSERT INTO whole_days (item_id, field_id, day, at) VALUES (?, ?, ?, ?)
             ON CONFLICT DO UPDATE SET day = excluded.day, at = excluded.at",
        )
        .bind(item_id)
        .bind(field)
        .bind(day)
        .bind(at)
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// Items with a date that may be a day or a moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unclear {
    pub count: usize,
    /// The one with the latest date, which people remember best.
    pub title: String,
    pub at: i64,
}

/// Items of old imports with a date at midnight UTC that visitors would read as
/// another day in `zone`.
pub async fn unclear_in(
    conn: &mut SqliteConnection,
    site: &str,
    zone: &Zone,
) -> Result<Option<Unclear>, DbError> {
    let mut out: Option<Unclear> = None;
    let mut schemas = Schemas::default();
    let mut after = String::new();
    while let Some(part) = old_part(conn, site, &mut after).await? {
        for item in part {
            let Some(schema) = schemas.of(conn, &item.collection_id).await? else {
                continue;
            };
            let moves = |at: &i64| zone.local_ms(*at)[..10] != utc_from_ms(*at)[..10];
            let found = midnights(schema, &item).into_iter().map(|(_, at)| at);
            let Some(at) = found.into_iter().find(moves) else {
                continue;
            };
            let count = out.as_ref().map_or(0, |all| all.count) + 1;
            match &mut out {
                Some(all) if all.at >= at => all.count = count,
                _ => {
                    out = Some(Unclear {
                        count,
                        title: item.title(&schema.collection),
                        at,
                    });
                }
            }
        }
    }
    Ok(out)
}

/// Somebody said what the dates of [`unclear_in`] are. Nobody is asked again.
pub async fn settle_in(
    conn: &mut SqliteConnection,
    site: &str,
    are_days: bool,
) -> Result<(), DbError> {
    let mut schemas = Schemas::default();
    let mut after = String::new();
    if are_days {
        while let Some(part) = old_part(conn, site, &mut after).await? {
            for item in part {
                if let Some(schema) = schemas.of(conn, &item.collection_id).await? {
                    let days = midnights(schema, &item);
                    mark_in(conn, &item.id, &days, &Zone::default()).await?;
                }
            }
        }
    }
    sqlx::query("UPDATE import_jobs SET knows_days = 1 WHERE site_id = ?")
        .bind(site)
        .execute(conn)
        .await?;
    Ok(())
}

/// Let every day of the site begin when it does in `zone`. A date that somebody
/// changed since then stays.
pub async fn move_in(conn: &mut SqliteConnection, site: &str, zone: &Zone) -> Result<(), DbError> {
    let mut schemas = Schemas::default();
    let mut after = String::new();
    loop {
        let ids: Vec<String> = sqlx::query_scalar(
            "SELECT DISTINCT d.item_id FROM whole_days d JOIN items i ON i.id = d.item_id
             JOIN collections c ON c.id = i.collection_id
             WHERE c.site_id = ? AND d.item_id > ? ORDER BY d.item_id LIMIT ?",
        )
        .bind(site)
        .bind(&after)
        .bind(PART)
        .fetch_all(&mut *conn)
        .await?;
        let Some(last) = ids.last() else {
            return Ok(());
        };
        after.clone_from(last);
        let listed = serde_json::to_string(&ids)?;
        let marks: Vec<(String, String, String, i64)> = sqlx::query_as(
            "SELECT item_id, field_id, day, at FROM whole_days
             WHERE item_id IN (SELECT value FROM json_each(?))",
        )
        .bind(&listed)
        .fetch_all(&mut *conn)
        .await?;
        let (mut by_item, mut moved) = (HashMap::<String, Vec<Shift>>::new(), Vec::new());
        for (item, field, day, at) in marks {
            let next = zone.moment(&day).unwrap_or(at);
            if next != at {
                moved.push(json!([item, field, next]));
                by_item.entry(item).or_default().push(Shift {
                    field,
                    from: at,
                    to: next,
                });
            }
        }
        let mut changed = Vec::new();
        for item in items::some_in(conn, &ids).await? {
            let (Some(schema), Some(shifts)) = (
                schemas.of(conn, &item.collection_id).await?,
                by_item.get(&item.id),
            ) else {
                continue;
            };
            let mut next = item.clone();
            shift(schema, shifts, &mut next.data, &mut next.seo);
            let own = shifts.iter().find(|s| s.field.is_empty());
            let own = own.filter(|s| next.first_published_at == Some(s.from));
            if let Some(shift) = own {
                next.first_published_at = Some(shift.to);
            }
            if let Some(live) = &mut next.live {
                shift(schema, shifts, &mut live.data, &mut live.seo);
                if let Some(shift) = own {
                    live.first_published_at = shift.to;
                    // Nothing changed before it was there.
                    live.published_at = live.published_at.max(shift.to);
                }
            }
            keep_versions(conn, schema, shifts, &item.id).await?;
            if next != item {
                changed.push(Rewrite { item, next });
            }
        }
        collections::rewrite_items(conn, changed).await?;
        sqlx::query(
            "UPDATE whole_days SET at = v.value ->> 2 FROM json_each(?) v
             WHERE item_id = v.value ->> 0 AND field_id = v.value ->> 1",
        )
        .bind(serde_json::to_string(&moved)?)
        .execute(&mut *conn)
        .await?;
    }
}

/// Going back to an earlier version brings the same day back.
async fn keep_versions(
    conn: &mut SqliteConnection,
    schema: &Schema,
    shifts: &[Shift],
    item: &str,
) -> Result<(), DbError> {
    let held: [(&str, &str); 3] = [
        (
            "SELECT id, snapshot_json FROM versions WHERE target_id = ?",
            "UPDATE versions SET snapshot_json = ? WHERE id = ?",
        ),
        (
            "SELECT id, plan_json -> '$.snapshot' FROM versions
             WHERE target_id = ? AND json_type(plan_json, '$.snapshot') = 'object'",
            "UPDATE versions SET plan_json = json_set(plan_json, '$.snapshot', json(?))
             WHERE id = ?",
        ),
        (
            "SELECT target_id, snapshot_json FROM schedules
             WHERE target_id = ? AND status = 'pending' AND snapshot_json IS NOT NULL",
            "UPDATE schedules SET snapshot_json = ? WHERE target_id = ?",
        ),
    ];
    for (read, write) in held {
        let rows: Vec<(String, String)> = sqlx::query_as(read)
            .bind(item)
            .fetch_all(&mut *conn)
            .await?;
        for (id, stored) in rows {
            let mut doc: Value = serde_json::from_str(&stored)?;
            let mut hit = false;
            for part in ["data", "seo"] {
                let Some(map) = doc.get_mut(part).and_then(Value::as_object_mut) else {
                    continue;
                };
                let (data, seo) = match part {
                    "data" => (Some(map), None),
                    _ => (None, Some(map)),
                };
                hit |= shift_some(schema, shifts, data, seo);
            }
            if hit {
                sqlx::query(write)
                    .bind(doc.to_string())
                    .bind(id)
                    .execute(&mut *conn)
                    .await?;
            }
        }
    }
    Ok(())
}

struct Shift {
    field: String,
    from: i64,
    to: i64,
}

fn shift(schema: &Schema, shifts: &[Shift], data: &mut Data, seo: &mut Data) {
    shift_some(schema, shifts, Some(data), Some(seo));
}

/// True when something moved.
fn shift_some(
    schema: &Schema,
    shifts: &[Shift],
    mut data: Option<&mut Data>,
    mut seo: Option<&mut Data>,
) -> bool {
    let mut hit = false;
    for one in shifts {
        let value = if one.field.is_empty() {
            seo.as_mut().and_then(|seo| seo.get_mut(PUBLISHED_AT))
        } else {
            let field = schema.moments.iter().find(|f| f.id == one.field);
            field.and_then(|f| data.as_mut()?.get_mut(&f.key))
        };
        if let Some(value) = value {
            if value.as_str().and_then(ms_from_utc) == Some(one.from) {
                *value = utc_from_ms(one.to).into();
                hit = true;
            }
        }
    }
    hit
}

struct Schema {
    collection: Collection,
    /// Those with a day and a time.
    moments: Vec<Field>,
}

/// Collections that were read once.
#[derive(Default)]
struct Schemas(HashMap<String, Option<Schema>>);

impl Schemas {
    async fn of(
        &mut self,
        conn: &mut SqliteConnection,
        id: &str,
    ) -> Result<Option<&Schema>, DbError> {
        if !self.0.contains_key(id) {
            let mut moments = collections::list_fields_on(conn, id).await?;
            moments.retain(|f| f.field_type == FieldType::DateTime);
            let found = collections::get_in(conn, id).await?;
            let found = found.map(|collection| Schema {
                collection,
                moments,
            });
            self.0.insert(id.to_owned(), found);
        }
        Ok(self.0.get(id).and_then(Option::as_ref))
    }
}

/// The next items that an old import made.
async fn old_part(
    conn: &mut SqliteConnection,
    site: &str,
    after: &mut String,
) -> Result<Option<Vec<Item>>, DbError> {
    let ids: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT i.id FROM import_jobs j JOIN import_entries e ON e.job_id = j.id
         JOIN items i ON i.id = e.target_id
         WHERE j.site_id = ? AND j.knows_days = 0 AND e.step = 'item' AND e.state = 'done'
             AND i.id > ?
         ORDER BY i.id LIMIT ?",
    )
    .bind(site)
    .bind(&*after)
    .bind(PART)
    .fetch_all(&mut *conn)
    .await?;
    let Some(last) = ids.last() else {
        return Ok(None);
    };
    after.clone_from(last);
    let mut found = items::some_in(conn, &ids).await?;
    let known: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT item_id FROM whole_days WHERE item_id IN (SELECT value FROM json_each(?))",
    )
    .bind(serde_json::to_string(&ids)?)
    .fetch_all(conn)
    .await?;
    found.retain(|item| !known.contains(&item.id));
    Ok(Some(found))
}

/// The dates of an item at midnight UTC, by field. The publication date is the
/// first.
fn midnights(schema: &Schema, item: &Item) -> Vec<(String, i64)> {
    let mut out = Vec::new();
    let mut put = |field: &str, at: Option<i64>| {
        if let Some(at) = at.filter(|at| at.rem_euclid(DAY_MS) == 0) {
            if out.iter().all(|(known, _)| known != field) {
                out.push((field.to_owned(), at));
            }
        }
    };
    put("", item.chosen_date().or(item.first_published_at));
    let live = item.live.as_ref().map(|live| &live.data);
    for field in &schema.moments {
        for data in [Some(&item.data), live].into_iter().flatten() {
            put(
                &field.id,
                data.get(&field.key).and_then(|v| ms_from_utc(v.as_str()?)),
            );
        }
    }
    out
}
