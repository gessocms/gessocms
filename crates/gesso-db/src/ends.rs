//! The day a page or an item goes offline by itself.
//!
//! It is about what visitors see, whatever version that is by then. It ends
//! when somebody takes the page or the item off the site before that, which
//! triggers see to. A day on which it goes online again stays planned.

use crate::DbError;
use gesso_core::content::Target;
use sqlx::{SqliteConnection, SqliteExecutor};

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct End {
    /// Nobody once that account is gone.
    pub actor: Option<String>,
    pub end_at: String,
    pub due_at: i64,
    /// An owner let it go past the approval of the site.
    pub bypass: bool,
    /// Somebody else approved this very day.
    pub agreed: bool,
    /// `pending`, `done` or `failed`.
    pub status: String,
    pub reason: Option<String>,
}

/// How a day got past the approval that the site asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Past {
    /// The site asks for none.
    Nothing,
    Bypassed,
    Agreed,
}

impl End {
    #[must_use]
    pub fn waits(&self) -> bool {
        self.status == "pending"
    }
}

/// The day that was chosen last, also when it is over.
pub async fn of(conn: &mut SqliteConnection, target: &Target) -> Result<Option<End>, DbError> {
    let sql = "SELECT actor, end_at, due_at, bypass, agreed, status, reason FROM end_dates
               WHERE target_id = ?";
    Ok(sqlx::query_as(sql)
        .bind(&target.id)
        .fetch_optional(conn)
        .await?)
}

/// The day that is still to come.
pub async fn waiting_in(
    conn: &mut SqliteConnection,
    target: &Target,
) -> Result<Option<End>, DbError> {
    Ok(of(conn, target).await?.filter(End::waits))
}

pub async fn set_in(
    conn: &mut SqliteConnection,
    target: &Target,
    actor: &str,
    (end_at, due_at): (&str, i64),
    past: Past,
) -> Result<(), DbError> {
    let end = End {
        actor: Some(actor.to_owned()),
        end_at: end_at.to_owned(),
        due_at,
        bypass: past == Past::Bypassed,
        agreed: past == Past::Agreed,
        status: "pending".into(),
        reason: None,
    };
    store_in(conn, target, &end).await
}

async fn store_in(conn: &mut SqliteConnection, target: &Target, end: &End) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO end_dates (target_kind, target_id, actor, end_at, due_at, bypass, agreed, status, reason)
         VALUES (?, ?, (SELECT id FROM users WHERE id = ?), ?, ?, ?, ?, ?, ?)
         ON CONFLICT(target_id) DO UPDATE SET actor = excluded.actor, end_at = excluded.end_at,
             due_at = excluded.due_at, bypass = excluded.bypass, agreed = excluded.agreed, status = excluded.status,
             reason = excluded.reason",
    )
    .bind(target.kind.as_str())
    .bind(&target.id)
    .bind(&end.actor)
    .bind(&end.end_at)
    .bind(end.due_at)
    .bind(end.bypass)
    .bind(end.agreed)
    .bind(&end.status)
    .bind(&end.reason)
    .execute(conn)
    .await?;
    Ok(())
}

/// Call it off. Returns the day if it was still to come.
pub async fn cancel_in(
    conn: &mut SqliteConnection,
    target: &Target,
) -> Result<Option<End>, DbError> {
    let waited = waiting_in(conn, target).await?;
    sqlx::query("DELETE FROM end_dates WHERE target_id = ?")
        .bind(&target.id)
        .execute(conn)
        .await?;
    Ok(waited)
}

/// Its day is over. Without a `reason` it went offline.
pub async fn settle_in(
    conn: &mut SqliteConnection,
    target: &Target,
    end: &End,
    reason: Option<&str>,
) -> Result<(), DbError> {
    let status = if reason.is_some() { "failed" } else { "done" };
    let over = End {
        status: status.into(),
        reason: reason.map(str::to_owned),
        ..end.clone()
    };
    store_in(conn, target, &over).await
}

/// What goes offline now, the longest overdue first, and days that end before
/// that because nobody can carry them out any more. Those have a `reason`.
pub async fn due(db: impl SqliteExecutor<'_>, now: i64) -> Result<Vec<Target>, DbError> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT target_kind, target_id FROM end_dates WHERE status = 'pending' AND (due_at <= ? OR reason IS NOT NULL)
         ORDER BY due_at, target_id LIMIT 25",
    )
    .bind(now)
    .fetch_all(db)
    .await?;
    rows.into_iter()
        .map(|(kind, id)| {
            Ok(Target {
                kind: kind.parse()?,
                id,
            })
        })
        .collect()
}

pub async fn next_due(db: impl SqliteExecutor<'_>) -> Result<Option<i64>, DbError> {
    let sql = "SELECT min(CASE WHEN reason IS NULL THEN due_at ELSE 0 END) FROM end_dates
               WHERE status = 'pending'";
    Ok(sqlx::query_scalar(sql).fetch_one(db).await?)
}
