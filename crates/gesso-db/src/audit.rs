//! Append-only audit log: security events and every change to site content,
//! settings and people. Rows outlive what they describe.

use crate::{now_ms, DbError};
use sqlx::{Executor, QueryBuilder, Sqlite, SqlitePool};

/// Most rows one page of [`list`] returns.
pub const MAX_PAGE: i64 = 200;

/// One audit row as stored.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct AuditEntry {
    pub id: i64,
    pub at: i64,
    pub event: String,
    pub actor: Option<String>,
    pub subject: Option<String>,
    pub ip: Option<String>,
    pub detail: Option<String>,
    /// Name of the subject when the event happened.
    pub label: Option<String>,
    /// Current name of the actor. `None` for the system and for former members.
    pub actor_name: Option<String>,
}

/// Append an event. Works on a pool or inside a transaction.
///
/// The subject's current name is stored with the row, so record a deletion
/// before deleting. `detail` must never contain secrets (tokens, credentials,
/// challenges).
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
    sqlx::query(
        "INSERT INTO audit_log (at, event, actor, subject, ip, detail, label)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, COALESCE(
            (SELECT title FROM pages WHERE id = ?4),
            (SELECT COALESCE(json_extract(data_json, '$.title'), slug) FROM items WHERE id = ?4),
            (SELECT name FROM collections WHERE id = ?4),
            (SELECT title FROM forms WHERE id = ?4),
            (SELECT url FROM webhooks WHERE id = ?4),
            (SELECT title FROM review_requests WHERE id = ?4),
            (SELECT COALESCE(display_name, name) FROM users WHERE id = ?4),
            (SELECT name FROM sites WHERE id = ?4)))",
    )
    .bind(now_ms())
    .bind(event)
    .bind(actor)
    .bind(subject)
    .bind(ip)
    .bind(detail)
    .execute(exec)
    .await?;
    Ok(())
}

/// What a settings change did, as `name from "Old" to "New"; …`. Give each value
/// as `(what, before, after)`. Empty when nothing differs.
pub fn changes(values: &[(&str, &str, &str)]) -> String {
    let show = |value: &str| match value {
        "" => "none".to_owned(),
        value => format!("\"{value}\""),
    };
    let differ = values.iter().filter(|(_, before, after)| before != after);
    let texts: Vec<String> = differ
        .map(|(what, before, after)| format!("{what} from {} to {}", show(before), show(after)))
        .collect();
    texts.join("; ")
}

/// Which rows [`list`] returns. Empty fields match everything.
#[derive(Debug, Clone, Default)]
pub struct Filter<'a> {
    /// `GLOB` patterns chosen by the caller, never user text.
    pub events: &'a [&'a str],
    pub actor: Option<&'a str>,
    pub subject: Option<&'a str>,
    /// Matches the event, subject name, detail, address or actor name.
    pub text: &'a str,
    pub from: Option<i64>,
    pub until: Option<i64>,
}

/// Rows older than `before`, newest first. `limit` is capped at [`MAX_PAGE`]
/// plus the one extra row that shows there is another page.
pub async fn list(
    pool: &SqlitePool,
    filter: &Filter<'_>,
    before: i64,
    limit: i64,
) -> Result<Vec<AuditEntry>, DbError> {
    let mut query = QueryBuilder::<Sqlite>::new(
        "SELECT a.id, a.at, a.event, a.actor, a.subject, a.ip, a.detail, a.label,
                COALESCE(u.display_name, u.name) AS actor_name
         FROM audit_log a LEFT JOIN users u ON u.id = a.actor WHERE a.id < ",
    );
    query.push_bind(before);
    if !filter.events.is_empty() {
        query.push(" AND (");
        for (index, pattern) in filter.events.iter().enumerate() {
            if index > 0 {
                query.push(" OR ");
            }
            query.push("a.event GLOB ").push_bind(*pattern);
        }
        query.push(")");
    }
    if let Some(actor) = filter.actor {
        query.push(" AND a.actor = ").push_bind(actor);
    }
    if let Some(subject) = filter.subject {
        query.push(" AND a.subject = ").push_bind(subject);
    }
    if let Some(from) = filter.from {
        query.push(" AND a.at >= ").push_bind(from);
    }
    if let Some(until) = filter.until {
        query.push(" AND a.at < ").push_bind(until);
    }
    if !filter.text.is_empty() {
        query
            .push(
                " AND instr(lower(a.event || ' ' || COALESCE(a.label, '') || ' ' ||
                    COALESCE(a.detail, '') || ' ' || COALESCE(a.ip, '') || ' ' ||
                    COALESCE(u.display_name, u.name, '')), lower(",
            )
            .push_bind(filter.text)
            .push(")) > 0");
    }
    query
        .push(" ORDER BY a.id DESC LIMIT ")
        .push_bind(limit.clamp(1, MAX_PAGE + 1));
    Ok(query.build_query_as().fetch_all(pool).await?)
}

/// Newest first.
pub async fn recent(pool: &SqlitePool, limit: i64) -> Result<Vec<AuditEntry>, DbError> {
    list(
        pool,
        &Filter::default(),
        i64::MAX,
        crate::clamp_limit(limit),
    )
    .await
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

    #[tokio::test]
    async fn filters_combine_and_pages_do_not_overlap() {
        let pool = crate::test_pool().await;
        for n in 0..5 {
            record(&pool, "page.publish", Some("ann"), Some("p"), None, None)
                .await
                .unwrap();
            record(
                &pool,
                "login_failed",
                None,
                Some("bob"),
                Some("10.0.0.9"),
                Some(&format!("attempt {n}")),
            )
            .await
            .unwrap();
        }
        let failures = Filter {
            events: &["login*", "logout*"],
            ..Filter::default()
        };
        let first = list(&pool, &failures, i64::MAX, 3).await.unwrap();
        let rest = list(&pool, &failures, first[2].id, 3).await.unwrap();
        assert_eq!((first.len(), rest.len()), (3, 2));
        assert!(first
            .iter()
            .chain(&rest)
            .all(|row| row.event == "login_failed"));
        assert!(rest.iter().all(|row| row.id < first[2].id));

        let text = Filter {
            text: "ATTEMPT 4",
            subject: Some("bob"),
            ..Filter::default()
        };
        assert_eq!(list(&pool, &text, i64::MAX, 50).await.unwrap().len(), 1);
        let later = Filter {
            from: Some(i64::MAX),
            ..Filter::default()
        };
        assert!(list(&pool, &later, i64::MAX, 50).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_row_keeps_the_name_of_a_deleted_subject() {
        let pool = crate::test_pool().await;
        sqlx::query(
            "INSERT INTO users (id, name, role, created_at) VALUES ('u', 'Dana', 'editor', 0)",
        )
        .execute(&pool)
        .await
        .unwrap();
        crate::users::remove(&pool, "u", crate::users::Audit::default())
            .await
            .unwrap();
        let rows = recent(&pool, 1).await.unwrap();
        assert_eq!(rows[0].event, "user_removed");
        assert_eq!(rows[0].label.as_deref(), Some("Dana"));
    }
}
