//! Persistent schedules for publishing the current, unchanged page draft.
//!
//! A schedule that ends keeps its row until the outcome is reported to the
//! person who set it: [`unreported`] lists those, [`mark_reported`] settles one.

use crate::published::{self, Approval};
use crate::{approvals, audit, begin_immediate, DbError};
use gesso_core::roles::{Permission, Role};
use sqlx::{Acquire, SqliteConnection, SqlitePool};

/// Most outcomes handled in one pass.
const BATCH: i64 = 25;

pub async fn status(pool: &SqlitePool, id: &str) -> Result<Option<(String, String)>, DbError> {
    let row: Option<(Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT s.publish_at, s.status FROM pages p
         LEFT JOIN page_schedules s ON p.id = s.page_id WHERE p.id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    let (publish_at, status) = row.ok_or(DbError::NotFound)?;
    Ok(publish_at.zip(status))
}

/// Why the last schedule of this page did not publish.
pub async fn reason(pool: &SqlitePool, id: &str) -> Result<Option<String>, DbError> {
    let reason: Option<Option<String>> =
        sqlx::query_scalar("SELECT reason FROM page_schedules WHERE page_id = ?")
            .bind(id)
            .fetch_optional(pool)
            .await?;
    Ok(reason.flatten())
}

pub async fn set_in(
    conn: &mut SqliteConnection,
    id: &str,
    actor: &str,
    publish_at: &str,
    due_at: i64,
) -> Result<(), DbError> {
    approvals::check(conn, id).await?;
    put(conn, id, actor, publish_at, due_at, Approval::Required).await
}

/// Schedule a draft without the approval it needs. The caller records which
/// owner did that and why. An edit still makes the schedule stale.
pub async fn set_bypassed_in(
    conn: &mut SqliteConnection,
    id: &str,
    actor: &str,
    publish_at: &str,
    due_at: i64,
) -> Result<(), DbError> {
    put(conn, id, actor, publish_at, due_at, Approval::Bypassed).await
}

async fn put(
    conn: &mut SqliteConnection,
    id: &str,
    actor: &str,
    publish_at: &str,
    due_at: i64,
    approval: Approval,
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO page_schedules (page_id, actor, publish_at, due_at, bypass)
         VALUES (?, ?, ?, ?, ?)
         ON CONFLICT(page_id) DO UPDATE SET actor = excluded.actor, publish_at = excluded.publish_at,
         due_at = excluded.due_at, bypass = excluded.bypass, status = 'pending', reported = 0,
         reason = NULL",
    )
    .bind(id)
    .bind(actor)
    .bind(publish_at)
    .bind(due_at)
    .bind(approval == Approval::Bypassed)
    .execute(conn)
    .await?;
    Ok(())
}

/// A pending schedule that was called off.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Cancelled {
    /// Who set it, if that person still has an account.
    pub actor: Option<String>,
    pub publish_at: String,
}

/// Remove the page's schedule. Returns it if it was still waiting, so that the
/// person who set it can be told.
pub async fn cancel_in(
    conn: &mut SqliteConnection,
    id: &str,
) -> Result<Option<Cancelled>, DbError> {
    let waiting = sqlx::query_as(
        "SELECT actor, publish_at FROM page_schedules WHERE page_id = ? AND status = 'pending'",
    )
    .bind(id)
    .fetch_optional(&mut *conn)
    .await?;
    sqlx::query("DELETE FROM page_schedules WHERE page_id = ?")
        .bind(id)
        .execute(conn)
        .await?;
    Ok(waiting)
}

/// Publish or fail every schedule that is due.
pub async fn run_due(pool: &SqlitePool, now: i64) -> Result<(), DbError> {
    let ids: Vec<String> = sqlx::query_scalar(
        "SELECT page_id FROM page_schedules WHERE status = 'pending' AND due_at <= ?
         ORDER BY due_at, page_id LIMIT ?",
    )
    .bind(now)
    .bind(BATCH)
    .fetch_all(pool)
    .await?;
    // One page that cannot be handled must not hold up the rest.
    let mut outcome = Ok(());
    for id in ids {
        if let Err(err) = run_one(pool, now, &id).await {
            outcome = Err(err);
        }
    }
    outcome
}

async fn run_one(pool: &SqlitePool, now: i64, id: &str) -> Result<(), DbError> {
    let mut tx = begin_immediate(pool).await?;
    // Recheck eligibility under the write lock. A draft edit marks the schedule
    // stale in its own transaction, and a second worker sees the terminal status.
    let row: Option<(Option<String>, Option<String>, bool)> = sqlx::query_as(
        "SELECT u.id, u.role, s.bypass FROM page_schedules s LEFT JOIN users u ON u.id = s.actor
         WHERE s.page_id = ? AND s.status = 'pending' AND s.due_at <= ?",
    )
    .bind(id)
    .bind(now)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((actor, role, bypass)) = row else {
        return Ok(());
    };
    let role = role.as_deref().and_then(Role::parse);
    let may = |permission| role.is_some_and(|role| role.can(permission));
    let (status, reason) =
        if !may(Permission::Publish) || (bypass && !may(Permission::BypassApproval)) {
            (
                "failed",
                Some("the person who scheduled it can no longer publish"),
            )
        } else {
            let approval = if bypass {
                Approval::Bypassed
            } else {
                Approval::Required
            };
            // A savepoint, so a refusal half way leaves nothing behind.
            let mut attempt = tx.begin().await?;
            match published::publish_page_in(&mut attempt, id, approval).await {
                Ok(_) => {
                    audit::record(
                        &mut *attempt,
                        "page.publish",
                        actor.as_deref(),
                        Some(id),
                        None,
                        Some("scheduled"),
                    )
                    .await?;
                    attempt.commit().await?;
                    ("published", None)
                }
                Err(DbError::Sqlx(err)) => return Err(DbError::Sqlx(err)),
                Err(err) => {
                    attempt.rollback().await?;
                    match err {
                        DbError::ApprovalRequired => ("stale", Some("the draft is not approved")),
                        DbError::Conflict => (
                            "failed",
                            Some("another published page or redirect uses its address"),
                        ),
                        _ => ("failed", Some("the draft cannot be published")),
                    }
                }
            }
        };
    sqlx::query("UPDATE page_schedules SET status = ?, reason = ? WHERE page_id = ?")
        .bind(status)
        .bind(reason)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

/// How a schedule ended.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Outcome {
    pub page_id: String,
    pub site_id: String,
    pub title: String,
    /// Set when the page is live now.
    pub published_slug: Option<String>,
    pub actor: Option<String>,
    pub publish_at: String,
    /// `published`, `stale` or `failed`.
    pub status: String,
    pub reason: Option<String>,
}

/// Outcomes nobody was told about yet.
pub async fn unreported(pool: &SqlitePool) -> Result<Vec<Outcome>, DbError> {
    Ok(sqlx::query_as(
        "SELECT s.page_id, p.site_id, p.title, p.published_slug, s.actor, s.publish_at, s.status,
                s.reason
         FROM page_schedules s JOIN pages p ON p.id = s.page_id
         WHERE s.status <> 'pending' AND s.reported = 0 LIMIT ?",
    )
    .bind(BATCH)
    .fetch_all(pool)
    .await?)
}

/// Claim the report. `false` when another worker did it, or the page was
/// scheduled again in the meantime.
pub async fn mark_reported(
    conn: &mut SqliteConnection,
    outcome: &Outcome,
) -> Result<bool, DbError> {
    let done = sqlx::query(
        "UPDATE page_schedules SET reported = 1 WHERE page_id = ? AND status = ? AND reported = 0",
    )
    .bind(&outcome.page_id)
    .bind(&outcome.status)
    .execute(conn)
    .await?;
    Ok(done.rows_affected() > 0)
}
