//! Releases: several drafts and changes under one name, with one review, one
//! plan, one publish and one way back.
//!
//! A release holds no copy of a draft. A page or an item in it is the draft
//! that everybody edits; its review and its plan are kept where those of every
//! draft are, in `approvals` and `schedules`, so all screens tell the same. A
//! change that has no draft, such as another menu, is held here as it was put
//! in.

use crate::schedules;
use crate::standing;
use crate::targets::targets;
use crate::translations::names_in;
use crate::{now_ms, DbError};
use gesso_core::content::{new_id, Target, TargetKind};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{AssertSqlSafe, SqliteConnection, SqliteExecutor};

/// Most drafts and changes in one release.
pub const MAX_ENTRIES: usize = 100;
/// Most releases of a site that are not online yet.
pub const MAX_OPEN: i64 = 50;
/// Those that are over, in a list.
const PAST: i64 = 20;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Release {
    pub id: String,
    pub site_id: String,
    pub name: String,
    pub note: String,
    /// `open`, `planned`, `published` or `put_back`.
    pub state: String,
    /// `none`, `in_review`, `changes_requested` or `approved`. It is about what
    /// was in the release then: see the review of each draft.
    pub review: String,
    #[serde(skip)]
    pub submitted_by: Option<String>,
    #[serde(skip)]
    pub reviewed_by: Option<String>,
    pub review_note: String,
    /// Who planned it.
    #[serde(skip)]
    pub actor: Option<String>,
    pub publish_at: Option<String>,
    #[serde(skip)]
    pub due_at: Option<i64>,
    #[serde(skip)]
    pub bypass: bool,
    /// Why the last plan did not put it online.
    pub reason: Option<String>,
    #[serde(skip)]
    pub created_by: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    pub published_at: Option<i64>,
    #[serde(skip)]
    pub published_by: Option<String>,
}

impl Release {
    /// Whether what is in it can still change.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.state == "open"
    }
}

const COLUMNS: &str = "r.id, r.site_id, r.name, r.note, r.state, r.review, r.submitted_by,
    r.reviewed_by, r.review_note, r.actor, r.publish_at, r.due_at, r.bypass, r.reason,
    r.created_by, r.created_at, r.updated_at, r.published_at, r.published_by";

/// A draft in a release, or a change that has none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
pub struct Entry {
    pub id: String,
    pub release_id: String,
    /// `page`, `item`, or the kind of a change.
    pub kind: String,
    pub target_id: String,
    pub title: String,
    pub payload: Option<String>,
    pub base: Option<String>,
    pub added_by: Option<String>,
    pub added_at: i64,
    pub version: Option<String>,
    pub was_public: bool,
    pub undo: Option<String>,
}

impl Entry {
    /// What a change without a draft says.
    pub fn change<T: serde::de::DeserializeOwned>(&self) -> Result<T, DbError> {
        Ok(serde_json::from_str(
            self.payload.as_deref().unwrap_or("null"),
        )?)
    }

    /// What it took the place of.
    pub fn before<T: serde::de::DeserializeOwned>(&self) -> Result<T, DbError> {
        Ok(serde_json::from_str(
            self.undo.as_deref().unwrap_or("null"),
        )?)
    }

    /// The draft that this stands for.
    #[must_use]
    pub fn draft(&self) -> Option<Target> {
        let kind: TargetKind = self.kind.parse().ok()?;
        Some(Target {
            kind,
            id: self.target_id.clone(),
        })
    }
}

pub async fn get_in(conn: &mut SqliteConnection, id: &str) -> Result<Option<Release>, DbError> {
    let sql = format!("SELECT {COLUMNS} FROM releases r WHERE r.id = ?");
    Ok(sqlx::query_as(AssertSqlSafe(sql))
        .bind(id)
        .fetch_optional(conn)
        .await?)
}

/// Those that are not online yet, the next one first, and the last that are.
pub async fn list_in(
    conn: &mut SqliteConnection,
    site: &str,
) -> Result<Vec<(Release, i64)>, DbError> {
    #[derive(sqlx::FromRow)]
    struct Row {
        #[sqlx(flatten)]
        release: Release,
        entries: i64,
    }
    let sql = format!(
        "SELECT {COLUMNS},
            (SELECT count(*) FROM release_entries e WHERE e.release_id = r.id) AS entries
         FROM releases r WHERE r.site_id = ?1 AND (r.state IN ('open', 'planned') OR r.id IN (
             SELECT id FROM releases WHERE site_id = ?1 AND state IN ('published', 'put_back')
             ORDER BY published_at DESC LIMIT {PAST}))
         ORDER BY r.state IN ('published', 'put_back'), r.due_at IS NULL, r.due_at,
             coalesce(r.published_at, r.created_at) DESC"
    );
    let rows: Vec<Row> = sqlx::query_as(AssertSqlSafe(sql))
        .bind(site)
        .fetch_all(conn)
        .await?;
    Ok(rows.into_iter().map(|r| (r.release, r.entries)).collect())
}

/// How many are not online yet.
pub async fn open_count(db: impl SqliteExecutor<'_>, site: &str) -> Result<i64, DbError> {
    let sql = "SELECT count(*) FROM releases WHERE site_id = ? AND state IN ('open', 'planned')";
    Ok(sqlx::query_scalar(sql).bind(site).fetch_one(db).await?)
}

pub async fn create_in(
    conn: &mut SqliteConnection,
    site: &str,
    (name, note): (&str, &str),
    by: &str,
) -> Result<String, DbError> {
    let id = new_id();
    let now = now_ms();
    sqlx::query(
        "INSERT INTO releases (id, site_id, name, note, created_by, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(site)
    .bind(name)
    .bind(note)
    .bind(by)
    .bind(now)
    .bind(now)
    .execute(conn)
    .await?;
    Ok(id)
}

pub async fn rename_in(
    conn: &mut SqliteConnection,
    id: &str,
    (name, note): (&str, &str),
) -> Result<(), DbError> {
    sqlx::query("UPDATE releases SET name = ?, note = ?, updated_at = ? WHERE id = ?")
        .bind(name)
        .bind(note)
        .bind(now_ms())
        .bind(id)
        .execute(conn)
        .await?;
    Ok(())
}

pub async fn delete_in(conn: &mut SqliteConnection, id: &str) -> Result<(), DbError> {
    crate::promotions::keep_release_in(conn, id).await?;
    sqlx::query("DELETE FROM releases WHERE id = ?")
        .bind(id)
        .execute(conn)
        .await?;
    Ok(())
}

/// In the order in which they were put in.
pub async fn entries_in(conn: &mut SqliteConnection, id: &str) -> Result<Vec<Entry>, DbError> {
    let sql = "SELECT id, release_id, kind, target_id, title, payload, base, added_by, added_at,
                      version, was_public, undo
               FROM release_entries WHERE release_id = ? ORDER BY added_at, id";
    Ok(sqlx::query_as(sql).bind(id).fetch_all(conn).await?)
}

/// The release that is not online yet and has this draft.
pub async fn holding_in(
    conn: &mut SqliteConnection,
    target: &Target,
) -> Result<Option<(String, String)>, DbError> {
    let sql = "SELECT r.id, r.name FROM release_entries e JOIN releases r ON r.id = e.release_id
               WHERE e.target_id = ? AND e.kind = ? AND r.state IN ('open', 'planned')";
    Ok(sqlx::query_as(sql)
        .bind(&target.id)
        .bind(target.kind.as_str())
        .fetch_optional(conn)
        .await?)
}

/// The release that a draft waits in, as a draft names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Belongs {
    pub id: String,
    pub name: String,
    /// The day of the release, once somebody planned it.
    pub publish_at: Option<String>,
}

/// [`holding_in`], with the day.
pub async fn belongs_in(
    conn: &mut SqliteConnection,
    target: &Target,
) -> Result<Option<Belongs>, DbError> {
    let sql = "SELECT r.id, r.name, iif(r.state = 'planned', r.publish_at, NULL) AS publish_at
               FROM release_entries e JOIN releases r ON r.id = e.release_id
               WHERE e.target_id = ? AND e.kind = ? AND r.state IN ('open', 'planned')";
    Ok(sqlx::query_as(sql)
        .bind(&target.id)
        .bind(target.kind.as_str())
        .fetch_optional(conn)
        .await?)
}

/// What is new in a release.
pub struct New<'a> {
    pub kind: &'a str,
    pub target_id: &'a str,
    pub title: &'a str,
    pub payload: Option<&'a Value>,
    pub base: Option<&'a str>,
    pub by: &'a str,
}

/// Put something in. The same change of the same place takes the place of the
/// one before.
pub async fn add_in(
    conn: &mut SqliteConnection,
    release: &str,
    new: New<'_>,
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO release_entries
            (id, release_id, kind, target_id, title, payload, base, added_by, added_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(release_id, kind, target_id) DO UPDATE SET title = excluded.title,
             payload = excluded.payload, base = excluded.base, added_by = excluded.added_by,
             id = excluded.id",
    )
    .bind(new_id())
    .bind(release)
    .bind(new.kind)
    .bind(new.target_id)
    .bind(new.title)
    .bind(new.payload.map(Value::to_string))
    .bind(new.base)
    .bind(new.by)
    .bind(now_ms())
    .execute(&mut *conn)
    .await?;
    touched_in(conn, release).await
}

pub async fn remove_in(
    conn: &mut SqliteConnection,
    release: &str,
    entry: &str,
) -> Result<bool, DbError> {
    let gone = sqlx::query("DELETE FROM release_entries WHERE id = ? AND release_id = ?")
        .bind(entry)
        .bind(release)
        .execute(&mut *conn)
        .await?;
    touched_in(conn, release).await?;
    Ok(gone.rows_affected() == 1)
}

/// What is in it changed, so a decision about it was about something else.
async fn touched_in(conn: &mut SqliteConnection, release: &str) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE releases SET updated_at = ?, review = 'none', reviewed_by = NULL,
             reviewed_at = NULL, review_note = '' WHERE id = ?",
    )
    .bind(now_ms())
    .bind(release)
    .execute(conn)
    .await?;
    Ok(())
}

/// Where the review stands. `by` asked for it, or decided.
pub async fn review_in(
    conn: &mut SqliteConnection,
    id: &str,
    status: &str,
    by: &str,
    note: &str,
) -> Result<(), DbError> {
    let now = now_ms();
    sqlx::query(
        "UPDATE releases SET review = ?2, review_note = ?4, updated_at = ?5,
             submitted_by = iif(?2 = 'in_review', ?3, submitted_by),
             reviewed_by = iif(?2 = 'in_review', NULL, ?3),
             reviewed_at = iif(?2 = 'in_review', NULL, ?5)
         WHERE id = ?1",
    )
    .bind(id)
    .bind(status)
    .bind(by)
    .bind(note)
    .bind(now)
    .execute(conn)
    .await?;
    Ok(())
}

/// The day the review is needed by, on the calendar of the site.
pub async fn due_on_in(conn: &mut SqliteConnection, id: &str) -> Result<Option<String>, DbError> {
    let day: Option<Option<String>> =
        sqlx::query_scalar("SELECT due_on FROM releases WHERE id = ?")
            .bind(id)
            .fetch_optional(conn)
            .await?;
    Ok(day.flatten())
}

pub async fn needed_by_in(
    conn: &mut SqliteConnection,
    id: &str,
    day: Option<&str>,
) -> Result<(), DbError> {
    sqlx::query("UPDATE releases SET due_on = ? WHERE id = ?")
        .bind(day)
        .bind(id)
        .execute(conn)
        .await?;
    Ok(())
}

/// All of it goes online at this moment. The drafts have their plans already.
pub async fn plan_in(
    conn: &mut SqliteConnection,
    id: &str,
    actor: &str,
    (publish_at, due_at): (&str, i64),
    bypass: bool,
) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE releases SET state = 'planned', actor = ?, publish_at = ?, due_at = ?, bypass = ?,
             reason = NULL, updated_at = ? WHERE id = ?",
    )
    .bind(actor)
    .bind(publish_at)
    .bind(due_at)
    .bind(bypass)
    .bind(now_ms())
    .bind(id)
    .execute(conn)
    .await?;
    Ok(())
}

/// The plan of this draft belongs to a release: that publishes it.
pub async fn hold_plan_in(
    conn: &mut SqliteConnection,
    id: &str,
    target: &Target,
) -> Result<(), DbError> {
    sqlx::query("UPDATE schedules SET release_id = ? WHERE target_id = ? AND status = 'pending'")
        .bind(id)
        .bind(&target.id)
        .execute(conn)
        .await?;
    Ok(())
}

/// End the plan of a release and those of its drafts. `reason` says why it did
/// not go online.
pub async fn unplan_in(
    conn: &mut SqliteConnection,
    id: &str,
    reason: Option<&str>,
) -> Result<(), DbError> {
    sqlx::query("DELETE FROM schedules WHERE release_id = ? AND status = 'pending'")
        .bind(id)
        .execute(&mut *conn)
        .await?;
    sqlx::query("UPDATE releases SET state = 'open', reason = ?, updated_at = ? WHERE id = ?")
        .bind(reason)
        .bind(now_ms())
        .bind(id)
        .execute(conn)
        .await?;
    Ok(())
}

/// Another moment for a planned release and every draft in it.
pub async fn move_in(
    conn: &mut SqliteConnection,
    id: &str,
    publish_at: &str,
    due: i64,
) -> Result<(), DbError> {
    let schedules = "UPDATE schedules SET publish_at = ?, due_at = ?
        WHERE release_id = ? AND status = 'pending'";
    let release = "UPDATE releases SET publish_at = ?, due_at = ? WHERE id = ?";
    for sql in [schedules, release] {
        sqlx::query(sql)
            .bind(publish_at)
            .bind(due)
            .bind(id)
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

/// What the way back of one entry needs.
pub async fn went_in(
    conn: &mut SqliteConnection,
    entry: &str,
    version: Option<&str>,
    was_public: bool,
    undo: Option<&Value>,
) -> Result<(), DbError> {
    sqlx::query("UPDATE release_entries SET version = ?, was_public = ?, undo = ? WHERE id = ?")
        .bind(version)
        .bind(was_public)
        .bind(undo.map(Value::to_string))
        .bind(entry)
        .execute(conn)
        .await?;
    Ok(())
}

pub async fn published_in(conn: &mut SqliteConnection, id: &str, by: &str) -> Result<(), DbError> {
    let now = now_ms();
    sqlx::query(
        "UPDATE releases SET state = 'published', published_at = ?, published_by = ?, reason = NULL,
             updated_at = ? WHERE id = ?",
    )
    .bind(now)
    .bind(by)
    .bind(now)
    .bind(id)
    .execute(conn)
    .await?;
    Ok(())
}

pub async fn put_back_in(conn: &mut SqliteConnection, id: &str) -> Result<(), DbError> {
    sqlx::query("UPDATE releases SET state = 'put_back', updated_at = ? WHERE id = ?")
        .bind(now_ms())
        .bind(id)
        .execute(conn)
        .await?;
    Ok(())
}

/// Ids of those whose moment has come, or whose plan ends before that because
/// nobody can carry it out any more. Those have a `reason`.
pub async fn due(db: impl SqliteExecutor<'_>, now: i64) -> Result<Vec<String>, DbError> {
    let sql =
        "SELECT id FROM releases WHERE state = 'planned' AND (due_at <= ? OR reason IS NOT NULL)
               ORDER BY due_at, id LIMIT 25";
    Ok(sqlx::query_scalar(sql).bind(now).fetch_all(db).await?)
}

pub async fn next_due(db: impl SqliteExecutor<'_>) -> Result<Option<i64>, DbError> {
    let sql = "SELECT min(CASE WHEN reason IS NULL THEN due_at ELSE 0 END) FROM releases
               WHERE state = 'planned'";
    Ok(sqlx::query_scalar(sql).fetch_one(db).await?)
}

/// The plan of a draft, if it belongs to this release.
pub async fn plan_of_in(
    conn: &mut SqliteConnection,
    id: &str,
    target: &Target,
) -> Result<Option<schedules::Plan>, DbError> {
    let held: Option<Option<String>> = sqlx::query_scalar(
        "SELECT release_id FROM schedules WHERE target_id = ? AND status = 'pending'",
    )
    .bind(&target.id)
    .fetch_optional(&mut *conn)
    .await?;
    match held.flatten().as_deref() == Some(id) {
        true => schedules::plan_in(conn, target).await,
        false => Ok(None),
    }
}

/// A draft that a release could take along.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub kind: String,
    pub id: String,
    pub collection_id: Option<String>,
    pub title: String,
    /// `page`, `part` or `item_template`, for a page.
    pub page_kind: Option<String>,
    /// What the kind of an item is called.
    pub collection: Option<String>,
    #[serde(skip)]
    pub slug: String,
    /// What its language is called. Nothing on a site with one.
    #[sqlx(skip)]
    pub language: Option<String>,
}

/// Everything of a site that says something else than what visitors see and is
/// in no release, the last edited first.
pub async fn candidates_in(
    conn: &mut SqliteConnection,
    site: &str,
    search: &str,
    most: i64,
) -> Result<Vec<Candidate>, DbError> {
    let mut found: Vec<Candidate> = sqlx::query_as(AssertSqlSafe(format!(
        "WITH targets AS ({})
         SELECT t.kind, t.id, t.collection_id, t.title, p.page_kind, c.name AS collection,
                coalesce(p.slug, i.slug, '') AS slug
         FROM targets t
         LEFT JOIN pages p ON t.kind = 'page' AND p.id = t.id
         LEFT JOIN items i ON t.kind = 'item' AND i.id = t.id
         LEFT JOIN collections c ON t.kind = 'item' AND c.id = t.collection_id
         WHERE t.site_id = ?1 AND t.deleted_at IS NULL
           AND (?2 = '' OR instr(lower(t.title), lower(?2)) > 0)
           AND t.id NOT IN (SELECT e.target_id FROM release_entries e JOIN releases r
                            ON r.id = e.release_id WHERE r.state IN ('open', 'planned'))
         ORDER BY t.updated_at DESC, t.id LIMIT ?3",
        targets(standing::WAITING)
    )))
    .bind(site)
    .bind(search)
    .bind(most)
    .fetch_all(&mut *conn)
    .await?;
    let places = found.iter().map(|one| (&*one.id, &*one.slug)).collect();
    if let Some(names) = names_in(conn, site, places).await? {
        for (one, name) in found.iter_mut().zip(names) {
            one.language = Some(name);
        }
    }
    Ok(found)
}
