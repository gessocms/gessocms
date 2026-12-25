//! Append-only audit log: security events and every change to site content,
//! settings and people. Rows outlive what they describe. Only two kinds still
//! change: the row of a sitting of draft edits, see [`record_edit`], and that of
//! work which is stored in pieces, see [`record_piece`].

use crate::targets::item_title;
use crate::{now_ms, DbError};
use sqlx::{Executor, QueryBuilder, Sqlite, SqliteConnection, SqlitePool};
use std::future::Future;

/// Most rows one page of [`list`] returns.
pub const MAX_PAGE: i64 = 200;
/// Somebody who pauses for less than this is still at the same piece of work.
pub const SITTING_MS: i64 = 30 * 60 * 1000;

tokio::task_local! {
    /// What acts for the person in this task.
    static VIA: String;
}

/// Name whatever carries out `work` for a person: every row it writes says so.
/// Work that it leaves to another task does not.
pub async fn through<T>(name: &str, work: impl Future<Output = T>) -> T {
    VIA.scope(name.to_owned(), work).await
}

/// Work for a task of its own, in the name that [`through`] gave to this one.
pub fn carried<F: Future>(work: F) -> impl Future<Output = F::Output> {
    let name = via();
    async move {
        match name {
            Some(name) => through(&name, work).await,
            None => work.await,
        }
    }
}

fn via() -> Option<String> {
    VIA.try_with(Clone::clone).ok()
}

/// One audit row as stored.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct AuditEntry {
    pub id: i64,
    /// When it happened. For a sitting of edits, the last one.
    pub at: i64,
    /// First edit of a sitting, when it had more than one.
    pub since: Option<i64>,
    /// How many saves the row stands for.
    pub edits: i64,
    pub event: String,
    pub actor: Option<String>,
    pub subject: Option<String>,
    pub ip: Option<String>,
    pub detail: Option<String>,
    /// Name of the subject when the event happened.
    pub label: Option<String>,
    /// Current name of the actor. `None` for the system and for former members.
    pub actor_name: Option<String>,
    /// Name of the key that acted for the actor.
    pub via: Option<String>,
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
    sqlx::query(concat!(
        "INSERT INTO audit_log (at, event, actor, subject, ip, detail, via, label)
         VALUES (?1, ?2, ?3, ?4, ?5, NULLIF(?6, ''), ?7, COALESCE(
            (SELECT title FROM pages WHERE id = ?4),
            (SELECT ",
        item_title!(),
        " FROM items i JOIN collections c ON c.id = i.collection_id WHERE i.id = ?4),
            (SELECT name FROM collections WHERE id = ?4),
            (SELECT title FROM forms WHERE id = ?4),
            (SELECT url FROM webhooks WHERE id = ?4),
            (SELECT original_name FROM media WHERE id = ?4),
            (SELECT title FROM review_requests WHERE id = ?4),
            (SELECT NULLIF(note, '') FROM change_sets WHERE id = ?4),
            (SELECT COALESCE(display_name, name) FROM users WHERE id = ?4),
            (SELECT name FROM support_visits WHERE id = ?4),
            (SELECT name FROM sites WHERE id = ?4)))"
    ))
    .bind(now_ms())
    .bind(event)
    .bind(actor)
    .bind(subject)
    .bind(ip)
    .bind(detail)
    .bind(via())
    .execute(exec)
    .await?;
    Ok(())
}

/// Record work that is stored in several pieces, with each of them, so that the
/// log says how far it got wherever it stops. All of it is one row: `row` is
/// what this returned for the piece before. It moves to the end of the log.
pub async fn record_piece(
    conn: &mut SqliteConnection,
    row: Option<i64>,
    event: &str,
    actor: Option<&str>,
    subject: Option<&str>,
    ip: Option<&str>,
    detail: &str,
) -> Result<i64, DbError> {
    let moved: Option<i64> = sqlx::query_scalar(
        "UPDATE audit_log
         SET id = (SELECT max(id) + 1 FROM audit_log), since = COALESCE(since, at), at = ?1,
             event = ?2, detail = ?3
         WHERE id = ?4 RETURNING id",
    )
    .bind(now_ms())
    .bind(event)
    .bind(detail)
    .bind(row)
    .fetch_optional(&mut *conn)
    .await?;
    if let Some(row) = moved {
        return Ok(row);
    }
    record(&mut *conn, event, actor, subject, ip, Some(detail)).await?;
    let row = sqlx::query_scalar("SELECT last_insert_rowid()");
    Ok(row.fetch_one(conn).await?)
}

/// Record that somebody edited a draft. The editor saves every few seconds, so
/// the edits of one sitting are one row that counts them and moves to the end of
/// the log. A new row starts after a pause, from another address, and after
/// anything else happened to the page or item.
pub async fn record_edit(
    conn: &mut SqliteConnection,
    actor: Option<&str>,
    target: &str,
    ip: Option<&str>,
) -> Result<(), DbError> {
    let now = now_ms();
    let grown = sqlx::query(concat!(
        "UPDATE audit_log
         SET id = (SELECT max(id) + 1 FROM audit_log), since = COALESCE(since, at), at = ?1,
             edits = edits + 1, label = COALESCE(
                 (SELECT title FROM pages WHERE id = ?3),
                 (SELECT ",
        item_title!(),
        " FROM items i JOIN collections c ON c.id = i.collection_id WHERE i.id = ?3), label)
         WHERE id = (
             SELECT id FROM audit_log AS last
             WHERE subject = ?3 AND event = 'change_keep' AND detail IS NULL
               AND actor IS ?2 AND ip IS ?4 AND via IS ?6 AND at > ?1 - ?5
               AND NOT EXISTS (
                   SELECT 1 FROM audit_log WHERE subject = ?3 AND id > last.id
                   AND event NOT IN ('change_keep', 'change_undo'))
             ORDER BY id DESC LIMIT 1)",
    ))
    .bind(now)
    .bind(actor)
    .bind(target)
    .bind(ip)
    .bind(SITTING_MS)
    .bind(via())
    .execute(&mut *conn)
    .await?;
    if grown.rows_affected() == 0 {
        record(conn, "change_keep", actor, Some(target), ip, None).await?;
    }
    Ok(())
}

/// Different addresses whose failures get a row of their own within
/// [`SITTING_MS`]. Those of all others share one.
const MOST_ADDRESSES: i64 = 200;

/// Record something that went wrong for somebody who is not signed in. Anybody
/// can cause these as often as they like, so what repeats is one row that
/// counts, and there are only so many rows.
pub async fn record_failure(
    pool: &SqlitePool,
    event: &str,
    subject: Option<&str>,
    ip: &str,
    detail: &str,
) -> Result<(), DbError> {
    let mut tx = crate::begin_immediate(pool).await?;
    let now = now_ms();
    if grow(&mut tx, event, subject, Some(ip), detail, now).await? {
        return Ok(tx.commit().await?);
    }
    let rows: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM (SELECT at FROM audit_log WHERE event = ?1 AND actor IS NULL
             ORDER BY id DESC LIMIT ?3) WHERE at > ?2",
    )
    .bind(event)
    .bind(now - SITTING_MS)
    .bind(MOST_ADDRESSES)
    .fetch_one(&mut *tx)
    .await?;
    if rows < MOST_ADDRESSES {
        record(&mut *tx, event, None, subject, Some(ip), Some(detail)).await?;
    } else if !grow(&mut tx, event, None, None, MANY, now).await? {
        record(&mut *tx, event, None, None, None, Some(MANY)).await?;
    }
    Ok(tx.commit().await?)
}

const MANY: &str = "from many addresses";

/// Count one more in the row there is, and move it to the end of the log.
async fn grow(
    conn: &mut SqliteConnection,
    event: &str,
    subject: Option<&str>,
    ip: Option<&str>,
    detail: &str,
    now: i64,
) -> Result<bool, DbError> {
    Ok(sqlx::query(
        "UPDATE audit_log
         SET id = (SELECT max(id) + 1 FROM audit_log), since = COALESCE(since, at), at = ?1,
             edits = edits + 1
         WHERE id = (SELECT id FROM (SELECT * FROM audit_log
                 WHERE event = ?2 AND actor IS NULL ORDER BY id DESC LIMIT 2 * ?7)
             WHERE subject IS ?3 AND ip IS ?4 AND detail IS ?5 AND at > ?1 - ?6
             ORDER BY id DESC LIMIT 1)",
    )
    .bind(now)
    .bind(event)
    .bind(subject)
    .bind(ip)
    .bind(detail)
    .bind(SITTING_MS)
    .bind(MOST_ADDRESSES)
    .execute(conn)
    .await?
    .rows_affected()
        == 1)
}

/// `meta` key: for how many days rows stay. Without it they stay forever.
const KEEP_KEY: &str = "audit_keep_days";
/// The shortest time somebody can choose. What happened last month has to be
/// there when somebody finds out about it.
pub const LEAST_KEEP_DAYS: u32 = 30;
pub const MOST_KEEP_DAYS: u32 = 3650;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;
/// Rows deleted in one transaction.
const PURGE_BATCH: i64 = 2000;

/// For how many days rows stay. `None` is forever.
pub async fn keep_days(pool: &SqlitePool) -> Result<Option<u32>, DbError> {
    let stored = crate::meta::get(pool, KEEP_KEY).await?;
    Ok(stored
        .and_then(|days| days.parse().ok())
        .filter(|days| (LEAST_KEEP_DAYS..=MOST_KEEP_DAYS).contains(days)))
}

/// Choose how long rows stay. The change itself is a row.
pub async fn set_keep_days(
    pool: &SqlitePool,
    asked: crate::sessions::Asked<'_>,
    days: Option<u32>,
    by: crate::users::Audit<'_>,
) -> Result<(), DbError> {
    let text = |days: Option<u32>| days.map_or("forever".to_owned(), |days| format!("{days} days"));
    let before = keep_days(pool).await?;
    if before == days {
        return Ok(());
    }
    let mut tx = asked.begin(pool).await?;
    let value = days.map(|days| days.to_string());
    crate::meta::set(&mut *tx, KEEP_KEY, value.as_deref()).await?;
    let detail = changes(&[("kept", &text(before), &text(days))]);
    record(&mut *tx, "audit.keep", by.actor, None, by.ip, Some(&detail)).await?;
    tx.commit().await?;
    Ok(())
}

/// Delete the rows that are older than anybody wants. When to look again, if
/// there is a limit.
pub async fn purge(pool: &SqlitePool, now: i64) -> Result<Option<i64>, DbError> {
    let Some(days) = keep_days(pool).await? else {
        return Ok(None);
    };
    let keep = i64::from(days) * DAY_MS;
    loop {
        let gone = sqlx::query(
            "DELETE FROM audit_log WHERE id IN
                 (SELECT id FROM audit_log WHERE at < ? ORDER BY id LIMIT ?)",
        )
        .bind(now - keep)
        .bind(PURGE_BATCH)
        .execute(&mut *crate::turn(pool).await?)
        .await?;
        if gone.rows_affected() < PURGE_BATCH.unsigned_abs() {
            break;
        }
    }
    let oldest: Option<i64> = sqlx::query_scalar("SELECT min(at) FROM audit_log")
        .fetch_one(pool)
        .await?;
    Ok(oldest.map(|at| at + keep))
}

/// `3 pages`, `1 page`.
pub fn counted(count: usize, one: &str) -> String {
    format!("{count} {one}{}", if count == 1 { "" } else { "s" })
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
    /// Patterns like those of `events`, for what to leave out.
    pub without: &'a [&'a str],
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
        "SELECT a.id, a.at, a.since, a.edits, a.event, a.actor, a.subject, a.ip, a.detail, a.label, a.via,
                COALESCE(u.display_name, u.name, v.name || ' (support)') AS actor_name
         FROM audit_log a LEFT JOIN users u ON u.id = a.actor
         LEFT JOIN support_visits v ON v.user_id = a.actor WHERE a.id < ",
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
    for pattern in filter.without {
        query.push(" AND a.event NOT GLOB ").push_bind(*pattern);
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
        // A sitting belongs to every day on which it had an edit.
        query
            .push(" AND COALESCE(a.since, a.at) < ")
            .push_bind(until);
    }
    if !filter.text.is_empty() {
        query
            .push(
                " AND instr(lower(a.event || ' ' || COALESCE(a.label, '') || ' ' ||
                    COALESCE(a.detail, '') || ' ' || COALESCE(a.ip, '') || ' ' ||
                    COALESCE(a.via, '') || ' ' ||
                    COALESCE(u.display_name, u.name, v.name, '')), lower(",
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
/// Whether this has happened to `subject`.
pub async fn has_in(
    conn: &mut SqliteConnection,
    event: &str,
    subject: &str,
) -> Result<bool, DbError> {
    let sql = "SELECT EXISTS (SELECT 1 FROM audit_log WHERE subject = ? AND event = ?)";
    let has = sqlx::query_scalar(sql).bind(subject).bind(event);
    Ok(has.fetch_one(conn).await?)
}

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
    async fn failures_of_strangers_do_not_flood_the_log() {
        let pool = crate::test_pool().await;
        record(&pool, "login", Some("u"), None, None, None)
            .await
            .unwrap();
        for n in 0..MOST_ADDRESSES + 60 {
            let ip = format!("2001:db8:0:{n:x}::");
            for _ in 0..2 {
                record_failure(&pool, "login_failed", None, &ip, "password")
                    .await
                    .unwrap();
            }
        }
        record_failure(&pool, "login_failed", None, "2001:db8:0:1::", "code")
            .await
            .unwrap();
        let rows: Vec<(i64, i64, Option<String>)> = sqlx::query_as(
            "SELECT count(*), sum(edits), max(iif(ip IS NULL, detail, NULL)) FROM audit_log
             WHERE event = 'login_failed'",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        let said = Some(MANY.to_owned());
        assert_eq!(
            rows,
            [(MOST_ADDRESSES + 1, 2 * (MOST_ADDRESSES + 60) + 1, said)]
        );
        let last = &recent(&pool, 1).await.unwrap()[0];
        assert_eq!((last.edits, last.ip.as_deref()), (121, None));
        // The next day starts anew.
        sqlx::query("UPDATE audit_log SET at = at - 86400000")
            .execute(&pool)
            .await
            .unwrap();
        record_failure(&pool, "login_failed", None, "::1", "password")
            .await
            .unwrap();
        let last = &recent(&pool, 1).await.unwrap()[0];
        assert_eq!((last.edits, last.ip.as_deref()), (1, Some("::1")));
    }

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
        let rest = Filter {
            without: failures.events,
            ..Filter::default()
        };
        let rest = list(&pool, &rest, i64::MAX, 50).await.unwrap();
        assert_eq!(rest.len(), 5);
        assert!(rest.iter().all(|row| row.event == "page.publish"));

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

    async fn move_back(conn: &mut SqliteConnection, minutes: i64) {
        sqlx::query("UPDATE audit_log SET at = at - ?1, since = since - ?1")
            .bind(minutes * 60_000)
            .execute(conn)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn the_edits_of_one_sitting_are_one_row() {
        let pool = crate::test_pool().await;
        let mut conn = pool.acquire().await.unwrap();
        let ip = Some("10.0.0.1");
        for _ in 0..3 {
            record_edit(&mut conn, Some("ann"), "p", ip).await.unwrap();
            // Ben edits the same page meanwhile, and Ann another one.
            record_edit(&mut conn, Some("ben"), "p", ip).await.unwrap();
            record_edit(&mut conn, Some("ann"), "q", ip).await.unwrap();
            move_back(&mut conn, 20).await;
        }
        move_back(&mut conn, 15).await;
        record_edit(&mut conn, Some("ann"), "p", ip).await.unwrap();
        record(&mut *conn, "page.publish", Some("ben"), Some("p"), ip, None)
            .await
            .unwrap();
        record_edit(&mut conn, Some("ann"), "p", ip).await.unwrap();
        record_edit(&mut conn, Some("ann"), "p", Some("10.0.0.2"))
            .await
            .unwrap();
        drop(conn);

        let rows = recent(&pool, 20).await.unwrap();
        let seen: Vec<_> = rows
            .iter()
            .map(|row| {
                let subject = row.subject.as_deref().unwrap();
                (
                    row.event.as_str(),
                    row.actor.as_deref().unwrap(),
                    subject,
                    row.edits,
                )
            })
            .collect();
        assert_eq!(
            seen,
            [
                ("change_keep", "ann", "p", 1),
                ("change_keep", "ann", "p", 1),
                ("page.publish", "ben", "p", 1),
                ("change_keep", "ann", "p", 1),
                ("change_keep", "ann", "q", 3),
                ("change_keep", "ben", "p", 3),
                ("change_keep", "ann", "p", 3),
            ],
            "the last three grew; a pause, a publish and another address start a new row"
        );
        let grown = &rows[6];
        assert_eq!((grown.at - grown.since.unwrap()) / 60_000, 40);
        assert_eq!(rows[0].since, None);
        // Found by the time of its first edit as well as by that of its last.
        let on = |from, until| Filter {
            subject: Some("q"),
            from: Some(from),
            until: Some(until),
            ..Filter::default()
        };
        for time in [grown.since.unwrap(), grown.at] {
            let found = list(&pool, &on(time - 60_000, time + 60_000), i64::MAX, 9).await;
            assert_eq!(found.unwrap().len(), 1);
        }
    }

    #[test]
    fn a_settings_change_names_the_old_and_the_new_value() {
        let changed = [
            ("name", "A", "B"),
            ("language", "en", "en"),
            ("address", "", "x"),
        ];
        let text = "name from \"A\" to \"B\"; address from none to \"x\"";
        assert_eq!(changes(&changed), text);
        assert_eq!(changes(&[("name", "A", "A")]), "");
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
        crate::users::remove(
            &pool,
            crate::sessions::Asked::Here,
            "u",
            crate::users::Audit::default(),
        )
        .await
        .unwrap();
        let rows = recent(&pool, 1).await.unwrap();
        assert_eq!(rows[0].event, "user_removed");
        assert_eq!(rows[0].label.as_deref(), Some("Dana"));
    }
}
