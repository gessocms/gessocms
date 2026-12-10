//! Append-only audit log for security events.

use crate::{now_ms, DbError};
use sqlx::{Executor, Sqlite, SqlitePool};

/// One audit row as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditEntry {
    pub id: i64,
    pub at: i64,
    pub event: String,
    pub actor: Option<String>,
    pub subject: Option<String>,
    pub ip: Option<String>,
    pub detail: Option<String>,
}

/// Append an event. Works on a pool or inside a transaction.
///
/// `detail` must never contain secrets (tokens, credentials, challenges).
pub async fn record<'e, E>(
    exec: E,
    event: &str,
    actor: Option<&str>,
    subject: Option<&str>,
    ip: Option<&str>,
    detail: Option<&str>,
) -> Result<(), DbError>
where
    E: Executor<'e, Database = Sqlite>,
{
    let at = now_ms();
    sqlx::query!(
        "INSERT INTO audit_log (at, event, actor, subject, ip, detail) VALUES (?, ?, ?, ?, ?, ?)",
        at,
        event,
        actor,
        subject,
        ip,
        detail
    )
    .execute(exec)
    .await?;
    Ok(())
}

/// Newest first.
pub async fn recent(pool: &SqlitePool, limit: i64) -> Result<Vec<AuditEntry>, DbError> {
    let limit = crate::clamp_limit(limit);
    let rows = sqlx::query!(
        r#"
        SELECT id AS "id!", at AS "at!", event AS "event!", actor, subject, ip, detail
        FROM audit_log
        ORDER BY id DESC
        LIMIT ?
        "#,
        limit
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| AuditEntry {
            id: r.id,
            at: r.at,
            event: r.event,
            actor: r.actor,
            subject: r.subject,
            ip: r.ip,
            detail: r.detail,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn records_and_lists_newest_first() {
        let pool = crate::test_pool().await;
        record(&pool, "a", None, None, Some("1.2.3.4"), None)
            .await
            .unwrap();
        record(&pool, "b", Some("u"), Some("s"), None, Some("d"))
            .await
            .unwrap();
        let rows = recent(&pool, 10).await.unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].event, "b");
        assert_eq!(rows[0].actor.as_deref(), Some("u"));
        assert_eq!(rows[1].ip.as_deref(), Some("1.2.3.4"));
    }
}
