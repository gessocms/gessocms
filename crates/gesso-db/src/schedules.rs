//! Persistent schedules for publishing the draft of a page or an item.
//!
//! What goes live is the text that was planned. Whoever planned it can go on
//! writing, and the plan takes that along: see [`follow_in`]. What anybody else
//! writes waits in the draft until somebody plans or publishes it.
//!
//! A schedule that ends keeps its row until the outcome is reported to the
//! person who set it: [`unreported`] lists those, [`mark_reported`] settles one.

use crate::pending::{self, Who};
use crate::published::{self, Approval};
use crate::revisions;
use crate::targets::{self, Doc};
use crate::{approvals, audit, begin_immediate, items, standing, DbError};
use gesso_core::content::value::utc_from_ms;
use gesso_core::content::{Target, ValidationError};
use gesso_core::roles::{Permission, Role};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{Acquire, SqliteConnection, SqliteExecutor, SqlitePool};

/// Most outcomes handled in one pass.
const BATCH: i64 = 25;

/// When and in which state the last schedule is. [`DbError::NotFound`] when the
/// target does not exist.
pub async fn status(
    pool: &SqlitePool,
    target: &Target,
) -> Result<Option<(String, String)>, DbError> {
    let mut conn = pool.acquire().await?;
    targets::info_in(&mut conn, target)
        .await?
        .ok_or(DbError::NotFound)?;
    Ok(
        sqlx::query_as("SELECT publish_at, status FROM schedules WHERE target_id = ?")
            .bind(&target.id)
            .fetch_optional(&mut *conn)
            .await?,
    )
}

/// When a page or item goes live, if that is planned.
pub async fn due_in(conn: &mut SqliteConnection, target: &Target) -> Result<Option<i64>, DbError> {
    let sql = "SELECT due_at FROM schedules WHERE target_id = ? AND status = 'pending'";
    let due = sqlx::query_scalar(sql).bind(&target.id);
    Ok(due.fetch_optional(conn).await?)
}

/// Another draft with the same plan.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Together {
    pub id: String,
    pub title: String,
}

/// What the same person planned for the same moment on the same site. That is
/// how drafts end up that were scheduled in one step.
pub async fn together_in(
    conn: &mut SqliteConnection,
    target: &Target,
) -> Result<Vec<Together>, DbError> {
    let Some(own) = targets::info_in(conn, target).await? else {
        return Ok(Vec::new());
    };
    let same: Vec<Target> = sqlx::query_as::<_, (String, String)>(
        "SELECT other.target_kind, other.target_id
         FROM schedules own JOIN schedules other
              ON other.due_at = own.due_at AND other.actor = own.actor
              AND other.status = 'pending' AND other.target_id <> own.target_id
         WHERE own.target_id = ? AND own.status = 'pending' ORDER BY other.rowid LIMIT 100",
    )
    .bind(&target.id)
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|(kind, id)| {
        Ok(Target {
            kind: kind.parse()?,
            id,
        })
    })
    .collect::<Result<_, DbError>>()?;
    let mut out = Vec::new();
    for Target { kind, id } in same {
        let info = targets::info_in(
            conn,
            &Target {
                kind,
                id: id.clone(),
            },
        )
        .await?;
        if let Some(info) = info.filter(|info| !info.deleted && info.site_id == own.site_id) {
            out.push(Together {
                id,
                title: info.title,
            });
        }
    }
    Ok(out)
}

/// Why the last schedule did not publish.
pub async fn reason(pool: &SqlitePool, target: &Target) -> Result<Option<String>, DbError> {
    let reason: Option<Option<String>> =
        sqlx::query_scalar("SELECT reason FROM schedules WHERE target_id = ?")
            .bind(&target.id)
            .fetch_optional(pool)
            .await?;
    Ok(reason.flatten())
}

pub async fn set_in(
    conn: &mut SqliteConnection,
    target: &Target,
    actor: &str,
    publish_at: &str,
    due_at: i64,
) -> Result<(), DbError> {
    approvals::check(conn, target).await?;
    put(conn, target, actor, publish_at, due_at, Approval::Required).await
}

/// Schedule a draft without the approval it needs. The caller records which
/// owner did that and why.
pub async fn set_bypassed_in(
    conn: &mut SqliteConnection,
    target: &Target,
    actor: &str,
    publish_at: &str,
    due_at: i64,
) -> Result<(), DbError> {
    put(conn, target, actor, publish_at, due_at, Approval::Bypassed).await
}

/// What was planned, by whom and for when.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    /// Nobody once that account is gone.
    pub actor: Option<String>,
    pub publish_at: String,
    pub due_at: i64,
    pub bypass: bool,
    pub approved: bool,
    /// The draft revision it holds.
    pub revision: Option<i64>,
    /// Content of the draft, as a version holds it. A plan from outside may not
    /// have it, and means the draft.
    pub snapshot: Option<Value>,
    pub authors: Option<Vec<Who>>,
}

/// The plan of a page or item that still waits for its time.
pub async fn plan_in(
    conn: &mut SqliteConnection,
    target: &Target,
) -> Result<Option<Plan>, DbError> {
    #[derive(sqlx::FromRow)]
    struct Row {
        actor: Option<String>,
        publish_at: String,
        due_at: i64,
        bypass: bool,
        approved: bool,
        revision: Option<i64>,
        snapshot_json: Option<String>,
        authors_json: Option<String>,
    }
    let row: Option<Row> = sqlx::query_as(
        "SELECT actor, publish_at, due_at, bypass, approved, revision, snapshot_json, authors_json
         FROM schedules WHERE target_id = ? AND status = 'pending'",
    )
    .bind(&target.id)
    .fetch_optional(conn)
    .await?;
    row.map(|row| {
        let snapshot = row.snapshot_json.as_deref().map(serde_json::from_str);
        let authors = row.authors_json.as_deref().map(serde_json::from_str);
        Ok(Plan {
            actor: row.actor,
            publish_at: row.publish_at,
            due_at: row.due_at,
            bypass: row.bypass,
            approved: row.approved,
            revision: row.revision,
            snapshot: snapshot.transpose()?,
            authors: authors.transpose()?,
        })
    })
    .transpose()
}

async fn put(
    conn: &mut SqliteConnection,
    target: &Target,
    actor: &str,
    publish_at: &str,
    due_at: i64,
    approval: Approval,
) -> Result<(), DbError> {
    let doc = Doc::get_in(conn, target).await?.ok_or(DbError::NotFound)?;
    let approved =
        approval == Approval::Required && approvals::binds(conn, target, doc.site_id()).await?;
    let plan = Plan {
        actor: Some(actor.to_owned()),
        publish_at: publish_at.to_owned(),
        due_at,
        bypass: approval == Approval::Bypassed,
        approved,
        revision: Some(revisions::current_in(conn, target).await?),
        snapshot: Some(doc.snapshot()),
        authors: Some(pending::authors_in(conn, target).await?),
    };
    store(conn, target, &plan).await
}

async fn store(conn: &mut SqliteConnection, target: &Target, plan: &Plan) -> Result<(), DbError> {
    let text = |json: Option<Value>| json.map(|json| json.to_string());
    let authors = plan.authors.as_ref().map(serde_json::to_value);
    sqlx::query(
        "INSERT INTO schedules (target_kind, target_id, actor, publish_at, due_at, bypass,
                                approved, revision, snapshot_json, authors_json)
         VALUES (?, ?, (SELECT id FROM users WHERE id = ?), ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(target_id) DO UPDATE SET actor = excluded.actor, publish_at = excluded.publish_at,
         due_at = excluded.due_at, bypass = excluded.bypass, approved = excluded.approved,
         revision = excluded.revision, snapshot_json = excluded.snapshot_json,
         authors_json = excluded.authors_json, status = 'pending', reported = 0, reason = NULL",
    )
    .bind(target.kind.as_str())
    .bind(&target.id)
    .bind(&plan.actor)
    .bind(&plan.publish_at)
    .bind(plan.due_at)
    .bind(plan.bypass)
    .bind(plan.approved)
    .bind(plan.revision)
    .bind(text(plan.snapshot.clone()))
    .bind(text(authors.transpose()?))
    .execute(conn)
    .await?;
    Ok(())
}

/// Take an edit into the plan that made revision `now` out of `before`: whoever
/// planned this goes on with it. Somebody else's work in between stays out, and
/// so does what needs an approval. Taking everything back is no new plan.
pub(crate) async fn follow_in(
    conn: &mut SqliteConnection,
    target: &Target,
    user: &str,
    (before, now): (i64, i64),
) -> Result<(), DbError> {
    let Some(plan) = plan_in(conn, target).await? else {
        return Ok(());
    };
    if plan.actor.as_deref() != Some(user) || plan.revision != Some(before) {
        return Ok(());
    }
    let doc = Doc::get_in(conn, target).await?.ok_or(DbError::NotFound)?;
    if approvals::binds(conn, target, doc.site_id()).await?
        || standing::settled_in(conn, target).await?
    {
        return Ok(());
    }
    // An item does not go online before the day it names.
    let day = match &doc {
        Doc::Item { item, .. } => item.planned_date().filter(|day| *day > plan.due_at),
        Doc::Page(_) => None,
    };
    let plan = Plan {
        publish_at: day.map_or(plan.publish_at, moment),
        due_at: day.unwrap_or(plan.due_at),
        // Whoever scheduled it past an approval has not seen this edit.
        bypass: false,
        approved: false,
        revision: Some(now),
        snapshot: Some(doc.snapshot()),
        authors: Some(pending::authors_in(conn, target).await?),
        ..plan
    };
    store(conn, target, &plan).await
}

/// Somebody decided about the draft as it is now. That holds for a plan of the
/// same text, also when the draft moves on.
pub async fn agree_in(
    conn: &mut SqliteConnection,
    target: &Target,
    agreed: bool,
) -> Result<(), DbError> {
    let now = revisions::current_in(conn, target).await?;
    sqlx::query(
        "UPDATE schedules SET approved = ? WHERE target_id = ? AND status = 'pending' AND revision = ?",
    )
    .bind(agreed)
    .bind(&target.id)
    .bind(now)
    .execute(conn)
    .await?;
    Ok(())
}

/// The draft is stored differently now and says the same. So does its plan.
pub(crate) async fn respell_in(
    conn: &mut SqliteConnection,
    target: &Target,
    doc: &Doc,
) -> Result<(), DbError> {
    if let Some(mut plan) = plan_in(conn, target).await? {
        plan.revision = Some(revisions::current_in(conn, target).await?);
        plan.snapshot = Some(doc.snapshot());
        store(conn, target, &plan).await?;
    }
    Ok(())
}

/// Remember the plan that ends because its draft goes online early with
/// `version`, so that it is there again when that version leaves the site.
pub async fn keep_with_in(
    conn: &mut SqliteConnection,
    target: &Target,
    version: &str,
) -> Result<(), DbError> {
    let Some(plan) = plan_in(conn, target).await? else {
        return Ok(());
    };
    sqlx::query("UPDATE versions SET plan_json = ? WHERE id = ?")
        .bind(serde_json::to_string(&plan)?)
        .bind(version)
        .execute(conn)
        .await?;
    Ok(())
}

/// What became of a plan that ended with a version, now that the version left.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Again {
    /// It is planned for this moment again.
    Planned(String),
    /// That moment is over.
    Over(String),
}

/// Plan again what [`keep_with_in`] remembered, unless there is a newer plan.
pub async fn plan_again_in(
    conn: &mut SqliteConnection,
    target: &Target,
    version: &str,
    now: i64,
) -> Result<Option<Again>, DbError> {
    let kept: Option<String> = sqlx::query_scalar("SELECT plan_json FROM versions WHERE id = ?")
        .bind(version)
        .fetch_optional(&mut *conn)
        .await?
        .flatten();
    let Some(kept) = kept else { return Ok(None) };
    let plan: Plan = serde_json::from_str(&kept)?;
    if due_in(conn, target).await?.is_some() {
        return Ok(None);
    }
    if plan.due_at <= now {
        return Ok(Some(Again::Over(plan.publish_at)));
    }
    store(conn, target, &plan).await?;
    Ok(Some(Again::Planned(plan.publish_at)))
}

/// A moment as schedules keep it: `2026-12-31T09:30:00.000Z`.
#[must_use]
pub fn moment(ms: i64) -> String {
    let text = utc_from_ms(ms);
    let whole = text.trim_end_matches('Z');
    format!("{whole}.{:03}Z", ms.rem_euclid(1000))
}

/// A pending schedule that was called off.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Cancelled {
    /// Who set it, if that person still has an account.
    pub actor: Option<String>,
    pub publish_at: String,
}

/// Remove the schedule of a page or item. Returns it if it was still waiting, so that the
/// person who set it can be told.
pub async fn cancel_in(
    conn: &mut SqliteConnection,
    target: &Target,
) -> Result<Option<Cancelled>, DbError> {
    let waiting = sqlx::query_as(
        "SELECT actor, publish_at FROM schedules WHERE target_id = ? AND status = 'pending'",
    )
    .bind(&target.id)
    .fetch_optional(&mut *conn)
    .await?;
    sqlx::query("DELETE FROM schedules WHERE target_id = ?")
        .bind(&target.id)
        .execute(conn)
        .await?;
    Ok(waiting)
}

/// When the next schedule is due.
pub async fn next_due(db: impl SqliteExecutor<'_>) -> Result<Option<i64>, DbError> {
    let sql = "SELECT min(due_at) FROM schedules WHERE status = 'pending'";
    Ok(sqlx::query_scalar(sql).fetch_one(db).await?)
}

/// Publish or fail every schedule that is due. `goes_live` is called before
/// each commit that puts something on the site.
pub async fn run_due(
    pool: &SqlitePool,
    now: i64,
    goes_live: impl Fn() + Sync,
) -> Result<(), DbError> {
    let due: Vec<(String, String)> = sqlx::query_as(
        "SELECT target_kind, target_id FROM schedules WHERE status = 'pending' AND due_at <= ?
         ORDER BY due_at, target_id LIMIT ?",
    )
    .bind(now)
    .bind(BATCH)
    .fetch_all(pool)
    .await?;
    // One that cannot be handled must not hold up the rest.
    let mut outcome = Ok(());
    for (kind, id) in due {
        let target = Target {
            kind: kind.parse()?,
            id,
        };
        if let Err(err) = run_one(pool, now, &target, &goes_live).await {
            outcome = Err(err);
        }
    }
    outcome
}

async fn run_one(
    pool: &SqlitePool,
    now: i64,
    target: &Target,
    goes_live: &(impl Fn() + Sync),
) -> Result<(), DbError> {
    let mut tx = begin_immediate(pool).await?;
    // Look again under the write lock: a second worker sees the terminal status.
    let plan = plan_in(&mut tx, target).await?;
    let Some(plan) = plan.filter(|plan| plan.due_at <= now) else {
        return Ok(());
    };
    let role: Option<String> = sqlx::query_scalar("SELECT role FROM users WHERE id = ?")
        .bind(&plan.actor)
        .fetch_optional(&mut *tx)
        .await?;
    let role = role.as_deref().and_then(Role::parse);
    let may = |permission| role.is_some_and(|role| role.can(permission));
    let (status, reason) =
        if !may(Permission::Publish) || (plan.bypass && !may(Permission::BypassApproval)) {
            (
                "failed",
                Some("the person who scheduled it can no longer publish"),
            )
        } else {
            // A savepoint, so a refusal half way leaves nothing behind.
            let mut attempt = tx.begin().await?;
            let actor = plan.actor.as_deref();
            match published::publish_plan_in(&mut attempt, target, &plan).await {
                Ok(_) => {
                    audit::record(
                        &mut *attempt,
                        &target.event("publish"),
                        actor,
                        Some(&target.id),
                        None,
                        Some("scheduled"),
                    )
                    .await?;
                    attempt.commit().await?;
                    ("published", None)
                }
                Err(err @ (DbError::Sqlx(_) | DbError::Busy)) => return Err(err),
                Err(err) => {
                    attempt.rollback().await?;
                    match err {
                        DbError::ApprovalRequired => ("stale", Some("nobody has approved it")),
                        DbError::Conflict | DbError::Address(_) => (
                            "failed",
                            Some("another published page or redirect uses its address"),
                        ),
                        DbError::Validation(ValidationError::Item(_)) => {
                            ("failed", Some("some of its fields need attention"))
                        }
                        _ => ("failed", Some("the draft cannot be published")),
                    }
                }
            }
        };
    sqlx::query("UPDATE schedules SET status = ?, reason = ? WHERE target_id = ?")
        .bind(status)
        .bind(reason)
        .bind(&target.id)
        .execute(&mut *tx)
        .await?;
    if status == "published" {
        goes_live();
    }
    tx.commit().await?;
    Ok(())
}

/// How a schedule ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub target: Target,
    pub site_id: String,
    pub title: String,
    /// Path of the live version, if it has one.
    pub path: Option<String>,
    pub actor: Option<String>,
    pub publish_at: String,
    /// `published`, `stale` or `failed`.
    pub status: String,
    pub reason: Option<String>,
}

#[derive(sqlx::FromRow)]
struct Ended {
    target_kind: String,
    target_id: String,
    actor: Option<String>,
    publish_at: String,
    status: String,
    reason: Option<String>,
}

/// Outcomes nobody was told about yet.
pub async fn unreported(pool: &SqlitePool) -> Result<Vec<Outcome>, DbError> {
    let mut conn = pool.acquire().await?;
    let rows: Vec<Ended> = sqlx::query_as(
        "SELECT target_kind, target_id, actor, publish_at, status, reason FROM schedules
         WHERE status <> 'pending' AND reported = 0 LIMIT ?",
    )
    .bind(BATCH)
    .fetch_all(&mut *conn)
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let target = Target {
            kind: row.target_kind.parse()?,
            id: row.target_id,
        };
        let Some(info) = targets::info_in(&mut conn, &target).await? else {
            continue;
        };
        out.push(Outcome {
            path: items::live_path_in(&mut conn, &target).await?,
            site_id: info.site_id,
            title: info.title,
            actor: row.actor,
            publish_at: row.publish_at,
            status: row.status,
            reason: row.reason,
            target,
        });
    }
    Ok(out)
}

/// Claim the report. `false` when another worker did it, or it was scheduled
/// again in the meantime.
pub async fn mark_reported(
    conn: &mut SqliteConnection,
    outcome: &Outcome,
) -> Result<bool, DbError> {
    let done = sqlx::query(
        "UPDATE schedules SET reported = 1 WHERE target_id = ? AND status = ? AND reported = 0",
    )
    .bind(&outcome.target.id)
    .bind(&outcome.status)
    .execute(conn)
    .await?;
    Ok(done.rows_affected() > 0)
}
