//! Persistent schedules for publishing the current, unchanged page draft.

use crate::{audit, begin_immediate, published, DbError};
use sqlx::{SqliteConnection, SqlitePool};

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

pub async fn set_in(
    conn: &mut SqliteConnection,
    id: &str,
    actor: &str,
    publish_at: &str,
    due_at: i64,
) -> Result<(), DbError> {
    published::require_approval(conn, id).await?;
    sqlx::query(
        "INSERT INTO page_schedules (page_id, actor, publish_at, due_at) VALUES (?, ?, ?, ?)
         ON CONFLICT(page_id) DO UPDATE SET actor = excluded.actor, publish_at = excluded.publish_at,
         due_at = excluded.due_at, status = 'pending'",
    )
    .bind(id)
    .bind(actor)
    .bind(publish_at)
    .bind(due_at)
    .execute(conn)
    .await?;
    Ok(())
}

pub async fn cancel_in(conn: &mut SqliteConnection, id: &str) -> Result<(), DbError> {
    sqlx::query("DELETE FROM page_schedules WHERE page_id = ?")
        .bind(id)
        .execute(conn)
        .await?;
    Ok(())
}

pub async fn run_due(
    pool: &SqlitePool,
    now: i64,
) -> Result<Vec<published::PublishedPage>, DbError> {
    let ids: Vec<String> = sqlx::query_scalar(
        "SELECT page_id FROM page_schedules WHERE status = 'pending' AND due_at <= ?
         ORDER BY due_at, page_id LIMIT 25",
    )
    .bind(now)
    .fetch_all(pool)
    .await?;
    let mut published_pages = Vec::new();
    for id in ids {
        if let Some(page) = run_one(pool, now, &id).await? {
            published_pages.push(page);
        }
    }
    Ok(published_pages)
}

async fn run_one(
    pool: &SqlitePool,
    now: i64,
    id: &str,
) -> Result<Option<published::PublishedPage>, DbError> {
    let mut tx = begin_immediate(pool).await?;
    // Recheck eligibility under the write lock. A draft edit marks the schedule
    // stale in its own transaction, and a second worker sees the terminal status.
    let row: Option<(Option<String>,)> = sqlx::query_as(
        "SELECT u.id FROM page_schedules s
         LEFT JOIN users u ON u.id = s.actor AND u.role IN ('owner', 'editor')
         WHERE s.page_id = ? AND s.status = 'pending' AND s.due_at <= ?",
    )
    .bind(id)
    .bind(now)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((actor,)) = row else {
        return Ok(None);
    };
    let mut published_page = None;
    let status = if let Some(actor) = actor.as_deref() {
        match published::publish_page_in(&mut tx, id).await {
            Ok(page) => {
                audit::record(
                    &mut *tx,
                    "page.publish",
                    Some(actor),
                    Some(id),
                    None,
                    Some("scheduled"),
                )
                .await?;
                published_page = Some(page);
                "published"
            }
            Err(DbError::ApprovalRequired) => "stale",
            Err(DbError::Conflict) => "failed",
            Err(err) => return Err(err),
        }
    } else {
        "failed"
    };
    sqlx::query("UPDATE page_schedules SET status = ? WHERE page_id = ?")
        .bind(status)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(published_page)
}
