//! Outbound webhook endpoints, their delivery queue and its log.
//!
//! A delivery is one row from the moment an event happens. It stays `pending`
//! until a receiver accepts it or the attempts run out, and then remains as the
//! log entry. Claiming a row takes a lease, so a crash in the middle of a send
//! only delays it.

use crate::sessions::Asked;
use crate::{audit, begin_immediate, now_ms, DbError};
use gesso_core::content::{new_id, Target};
use serde::{Deserialize, Serialize};
use sqlx::{SqliteConnection, SqliteExecutor, SqlitePool};

/// Hard cap so a compromised editor cannot register an unbounded fan-out.
pub const MAX_WEBHOOKS: i64 = 50;
/// Newest finished deliveries kept per webhook.
pub const MAX_DELIVERIES: i64 = 100;
/// Most deliveries that may wait for one webhook. Later events are logged as
/// failed, and can be sent again by hand.
pub const MAX_PENDING: i64 = 5000;

/// What a webhook sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    /// The event as JSON, for programs.
    #[default]
    Gesso,
    /// A message that an incoming webhook of Slack takes.
    Slack,
    Discord,
}

impl Format {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Gesso => "gesso",
            Self::Slack => "slack",
            Self::Discord => "discord",
        }
    }

    fn parse(text: &str) -> Self {
        match text {
            "slack" => Self::Slack,
            "discord" => Self::Discord,
            _ => Self::Gesso,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Webhook {
    pub id: String,
    /// What may be shown of the address.
    pub url: String,
    /// The whole address, encrypted. `None` only before the server has moved a
    /// row of an older version; `url` is the whole address then.
    pub address: Option<String>,
    pub events: String,
    pub format: Format,
    pub nonce: Vec<u8>,
    pub ciphertext: Vec<u8>,
    pub enabled: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Delivery {
    pub id: String,
    pub webhook_id: String,
    pub event: String,
    /// The exact body to send. `None` once it must not be sent again.
    pub payload: Option<String>,
    pub status: String,
    pub response_code: Option<i64>,
    pub error: Option<String>,
    pub attempts: i64,
    pub created_at: i64,
    pub completed_at: Option<i64>,
    /// When a pending delivery is tried next.
    pub next_attempt_at: Option<i64>,
    /// The delivery this one repeats.
    pub redelivery_of: Option<String>,
}

/// How one attempt ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Delivered,
    /// Try again at this time.
    Retry(i64),
    GaveUp,
}

const DELIVERY: &str = "id, webhook_id, event, payload, status, response_code, error, attempts,
    created_at, completed_at, next_attempt_at, redelivery_of";

pub struct NewWebhook<'a> {
    pub id: &'a str,
    pub url: &'a str,
    pub address: &'a str,
    pub events: &'a str,
    pub format: Format,
    pub nonce: &'a [u8],
    pub ciphertext: &'a [u8],
    pub enabled: bool,
    pub actor: Option<&'a str>,
    pub ip: Option<&'a str>,
}

pub struct PatchWebhook<'a> {
    /// What to show, and the whole address encrypted.
    pub address: Option<(&'a str, &'a str)>,
    pub events: Option<&'a str>,
    pub format: Option<Format>,
    pub nonce: Option<&'a [u8]>,
    pub ciphertext: Option<&'a [u8]>,
    pub enabled: Option<bool>,
    pub actor: Option<&'a str>,
    pub ip: Option<&'a str>,
}

struct WebhookRow {
    id: String,
    url: String,
    address: Option<String>,
    events: String,
    format: String,
    nonce: Vec<u8>,
    ciphertext: Vec<u8>,
    enabled: i64,
    created_at: i64,
    updated_at: i64,
}

fn to_webhook(row: WebhookRow) -> Webhook {
    Webhook {
        id: row.id,
        url: row.url,
        address: row.address,
        events: row.events,
        format: Format::parse(&row.format),
        nonce: row.nonce,
        ciphertext: row.ciphertext,
        enabled: row.enabled != 0,
        created_at: row.created_at,
        updated_at: row.updated_at,
    }
}

pub async fn list(pool: &SqlitePool) -> Result<Vec<Webhook>, DbError> {
    let rows = sqlx::query_as!(
        WebhookRow,
        r#"
        SELECT id AS "id!", url AS "url!", address, events AS "events!", format AS "format!",
               nonce AS "nonce!", ciphertext AS "ciphertext!",
               enabled AS "enabled!", created_at AS "created_at!",
               updated_at AS "updated_at!"
        FROM webhooks
        ORDER BY created_at ASC, id ASC
        "#
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(to_webhook).collect())
}

pub async fn list_enabled(pool: &SqlitePool) -> Result<Vec<Webhook>, DbError> {
    let rows = sqlx::query_as!(
        WebhookRow,
        r#"
        SELECT id AS "id!", url AS "url!", address, events AS "events!", format AS "format!",
               nonce AS "nonce!", ciphertext AS "ciphertext!",
               enabled AS "enabled!", created_at AS "created_at!",
               updated_at AS "updated_at!"
        FROM webhooks
        WHERE enabled = 1
        ORDER BY created_at ASC, id ASC
        "#
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(to_webhook).collect())
}

pub async fn get(pool: &SqlitePool, id: &str) -> Result<Option<Webhook>, DbError> {
    let row = sqlx::query_as!(
        WebhookRow,
        r#"
        SELECT id AS "id!", url AS "url!", address, events AS "events!", format AS "format!",
               nonce AS "nonce!", ciphertext AS "ciphertext!",
               enabled AS "enabled!", created_at AS "created_at!",
               updated_at AS "updated_at!"
        FROM webhooks
        WHERE id = ?
        "#,
        id
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.map(to_webhook))
}

pub async fn count(pool: &SqlitePool) -> Result<i64, DbError> {
    let n = sqlx::query_scalar!(r#"SELECT COUNT(*) AS "n!: i64" FROM webhooks"#)
        .fetch_one(pool)
        .await?;
    Ok(n)
}

pub async fn insert(
    pool: &SqlitePool,
    asked: Asked<'_>,
    new: NewWebhook<'_>,
) -> Result<Webhook, DbError> {
    let mut tx = asked.begin(pool).await?;
    let n = sqlx::query_scalar!(r#"SELECT COUNT(*) AS "n!: i64" FROM webhooks"#)
        .fetch_one(&mut *tx)
        .await?;
    if n >= MAX_WEBHOOKS {
        return Err(DbError::Conflict);
    }
    let now = now_ms();
    let enabled = i64::from(new.enabled);
    let format = new.format.as_str();
    sqlx::query!(
        r#"
        INSERT INTO webhooks
            (id, url, address, events, format, nonce, ciphertext, enabled, created_at, updated_at)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        "#,
        new.id,
        new.url,
        new.address,
        new.events,
        format,
        new.nonce,
        new.ciphertext,
        enabled,
        now,
        now
    )
    .execute(&mut *tx)
    .await?;
    audit::record(
        &mut *tx,
        "webhook.create",
        new.actor,
        Some(new.id),
        new.ip,
        None,
    )
    .await?;
    tx.commit().await?;
    Ok(Webhook {
        id: new.id.to_owned(),
        url: new.url.to_owned(),
        address: Some(new.address.to_owned()),
        events: new.events.to_owned(),
        format: new.format,
        nonce: new.nonce.to_vec(),
        ciphertext: new.ciphertext.to_vec(),
        enabled: new.enabled,
        created_at: now,
        updated_at: now,
    })
}

pub async fn update(
    pool: &SqlitePool,
    asked: Asked<'_>,
    id: &str,
    patch: PatchWebhook<'_>,
) -> Result<Webhook, DbError> {
    let mut tx = asked.begin(pool).await?;
    let row = sqlx::query_as!(
        WebhookRow,
        r#"
        SELECT id AS "id!", url AS "url!", address, events AS "events!", format AS "format!",
               nonce AS "nonce!", ciphertext AS "ciphertext!",
               enabled AS "enabled!", created_at AS "created_at!",
               updated_at AS "updated_at!"
        FROM webhooks
        WHERE id = ?
        "#,
        id
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(DbError::NotFound)?;
    let mut hook = to_webhook(row);
    let before = hook.clone();
    if let Some((url, address)) = patch.address {
        hook.url = url.to_owned();
        hook.address = Some(address.to_owned());
    }
    if let Some(events) = patch.events {
        hook.events = events.to_owned();
    }
    if let Some(format) = patch.format {
        hook.format = format;
    }
    if let Some(nonce) = patch.nonce {
        hook.nonce = nonce.to_vec();
    }
    if let Some(ciphertext) = patch.ciphertext {
        hook.ciphertext = ciphertext.to_vec();
    }
    if let Some(enabled) = patch.enabled {
        hook.enabled = enabled;
    }
    let now = now_ms();
    hook.updated_at = now;
    let enabled = i64::from(hook.enabled);
    let format = hook.format.as_str();
    sqlx::query!(
        r#"
        UPDATE webhooks
        SET url = ?, address = ?, events = ?, format = ?, nonce = ?, ciphertext = ?, enabled = ?,
            updated_at = ?
        WHERE id = ?
        "#,
        hook.url,
        hook.address,
        hook.events,
        format,
        hook.nonce,
        hook.ciphertext,
        enabled,
        now,
        id
    )
    .execute(&mut *tx)
    .await?;
    let state = |on: bool| if on { "on" } else { "off" };
    let mut detail = vec![audit::changes(&[
        ("address", &before.url, &hook.url),
        ("state", state(before.enabled), state(hook.enabled)),
        ("format", before.format.as_str(), hook.format.as_str()),
    ])];
    // The part of an address that is not shown may have changed.
    let hidden = patch.address.is_some() && before.url == hook.url;
    for (what, changed) in [
        ("address", hidden),
        ("events", before.events != hook.events),
        ("secret", before.ciphertext != hook.ciphertext),
    ] {
        if changed {
            detail.push(what.to_owned());
        }
    }
    detail.retain(|part| !part.is_empty());
    audit::record(
        &mut *tx,
        "webhook.update",
        patch.actor,
        Some(id),
        patch.ip,
        Some(&detail.join("; ")),
    )
    .await?;
    tx.commit().await?;
    Ok(hook)
}

pub async fn delete(
    pool: &SqlitePool,
    asked: Asked<'_>,
    id: &str,
    actor: Option<&str>,
    ip: Option<&str>,
) -> Result<(), DbError> {
    let mut tx = asked.begin(pool).await?;
    audit::record(&mut *tx, "webhook.delete", actor, Some(id), ip, None).await?;
    let res = sqlx::query!("DELETE FROM webhooks WHERE id = ?", id)
        .execute(&mut *tx)
        .await?;
    if res.rows_affected() == 0 {
        return Err(DbError::NotFound);
    }
    tx.commit().await?;
    Ok(())
}

/// An enabled webhook and the names of the events it wants.
pub struct Subscription {
    pub id: String,
    pub format: Format,
    pub events: Vec<String>,
}

/// Ids and subscriptions of the hooks that receive events now.
pub async fn subscriptions(conn: &mut SqliteConnection) -> Result<Vec<Subscription>, DbError> {
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT id, format, events FROM webhooks WHERE enabled = 1 ORDER BY created_at, id",
    )
    .fetch_all(conn)
    .await?;
    let subscription = |(id, format, events): (_, String, String)| {
        Ok(Subscription {
            id,
            format: Format::parse(&format),
            events: serde_json::from_str(&events)?,
        })
    };
    rows.into_iter().map(subscription).collect()
}

/// One delivery to add to the queue.
pub struct NewDelivery<'a> {
    pub id: &'a str,
    pub webhook_id: &'a str,
    pub event: &'a str,
    pub payload: &'a str,
    /// Not before this time.
    pub due: i64,
    pub redelivery_of: Option<&'a str>,
    /// The published version it tells about, while [`call_off_in`] may still
    /// take it back.
    pub held_for: Option<&'a str>,
}

/// Drop what was to be told about a published version and has not left yet.
/// Returns how many deliveries were called off and how many had left.
pub async fn call_off_in(
    conn: &mut SqliteConnection,
    version: &str,
) -> Result<(u64, i64), DbError> {
    let dropped = sqlx::query(
        "DELETE FROM webhook_deliveries
         WHERE held_for = ? AND status = 'pending' AND attempts = 0",
    )
    .bind(version)
    .execute(&mut *conn)
    .await?
    .rows_affected();
    let left = sqlx::query_scalar("SELECT count(*) FROM webhook_deliveries WHERE held_for = ?")
        .bind(version)
        .fetch_one(conn)
        .await?;
    Ok((dropped, left))
}

/// Drop every notice that would say something is public after it has left the
/// site. What was sent already stays, and is followed by the notice that it is gone.
pub(crate) async fn call_off_all_in(
    conn: &mut SqliteConnection,
    target: &Target,
) -> Result<(), DbError> {
    sqlx::query(
        "DELETE FROM webhook_deliveries
         WHERE held_for IN (SELECT id FROM versions WHERE target_kind = ? AND target_id = ?)
           AND status = 'pending' AND attempts = 0",
    )
    .bind(target.kind.as_str())
    .bind(&target.id)
    .execute(conn)
    .await?;
    Ok(())
}

pub async fn enqueue(conn: &mut SqliteConnection, new: NewDelivery<'_>) -> Result<(), DbError> {
    let waiting: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM webhook_deliveries WHERE webhook_id = ? AND status = 'pending'",
    )
    .bind(new.webhook_id)
    .fetch_one(&mut *conn)
    .await?;
    let now = now_ms();
    let full = waiting >= MAX_PENDING;
    sqlx::query(
        "INSERT INTO webhook_deliveries
            (id, webhook_id, event, payload, status, error, attempts, created_at, completed_at,
             next_attempt_at, redelivery_of, held_for)
         VALUES (?, ?, ?, ?, ?, ?, 0, ?, ?, ?, ?, ?)",
    )
    .bind(new.id)
    .bind(new.webhook_id)
    .bind(new.event)
    .bind(new.payload)
    .bind(if full { "failed" } else { "pending" })
    .bind(full.then_some("too many deliveries are waiting"))
    .bind(now)
    .bind(full.then_some(now))
    .bind((!full).then_some(new.due))
    .bind(new.redelivery_of)
    .bind(new.held_for)
    .execute(conn)
    .await?;
    Ok(())
}

/// Take the oldest due delivery whose webhook is enabled and not in `busy`,
/// counting the attempt. Nobody else gets it before `lease` has passed.
pub async fn claim(
    pool: &SqlitePool,
    busy: &[String],
    now: i64,
    lease: i64,
) -> Result<Option<Delivery>, DbError> {
    // Most polls find nothing. Look first, so they do not take the write lock.
    let Some(id) = oldest_due(pool, busy, now).await? else {
        return Ok(None);
    };
    claim_one(pool, &id, now, lease).await
}

/// The delivery that [`claim`] takes. It looks at the first one of each webhook:
/// thousands can wait for one that is busy or paused.
pub(crate) async fn oldest_due(
    db: impl SqliteExecutor<'_>,
    busy: &[String],
    now: i64,
) -> Result<Option<String>, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT d.id FROM webhooks w CROSS JOIN webhook_deliveries d ON d.rowid =
             (SELECT o.rowid FROM webhook_deliveries o
              WHERE o.webhook_id = w.id AND o.status = 'pending' AND o.next_attempt_at <= ?
              ORDER BY o.next_attempt_at, o.created_at, o.rowid LIMIT 1)
         WHERE w.enabled = 1 AND w.id NOT IN (SELECT value FROM json_each(?))
         ORDER BY d.next_attempt_at, d.created_at, d.rowid LIMIT 1",
    )
    .bind(now)
    .bind(serde_json::to_string(busy)?)
    .fetch_optional(db)
    .await?)
}

/// When the next delivery is due that [`claim`] would take.
pub async fn next_due(
    db: impl SqliteExecutor<'_>,
    busy: &[String],
) -> Result<Option<i64>, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT min((SELECT min(d.next_attempt_at) FROM webhook_deliveries d
                     WHERE d.webhook_id = w.id AND d.status = 'pending'))
         FROM webhooks w
         WHERE w.enabled = 1 AND w.id NOT IN (SELECT value FROM json_each(?))",
    )
    .bind(serde_json::to_string(busy)?)
    .fetch_one(db)
    .await?)
}

/// Take one delivery if it is still pending and due.
pub async fn claim_one(
    pool: &SqlitePool,
    id: &str,
    now: i64,
    lease: i64,
) -> Result<Option<Delivery>, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "UPDATE webhook_deliveries SET attempts = attempts + 1, next_attempt_at = ?
         WHERE id = ? AND status = 'pending' AND next_attempt_at <= ? RETURNING {DELIVERY}"
    )))
    .bind(now + lease)
    .bind(id)
    .bind(now)
    .fetch_optional(&mut *crate::turn(pool).await?)
    .await?)
}

pub async fn finish(
    pool: &SqlitePool,
    delivery: &Delivery,
    outcome: Outcome,
    response_code: Option<i64>,
    error: Option<&str>,
) -> Result<(), DbError> {
    let (status, next) = match outcome {
        Outcome::Delivered => ("success", None),
        Outcome::Retry(at) => ("pending", Some(at)),
        Outcome::GaveUp => ("failed", None),
    };
    let mut tx = begin_immediate(pool).await?;
    // A response that was deleted during the send is no longer pending.
    sqlx::query(
        "UPDATE webhook_deliveries
         SET status = ?, response_code = ?, error = ?, next_attempt_at = ?, completed_at = ?
         WHERE id = ? AND status = 'pending'",
    )
    .bind(status)
    .bind(response_code)
    .bind(error)
    .bind(next)
    .bind(next.is_none().then(now_ms))
    .bind(&delivery.id)
    .execute(&mut *tx)
    .await?;
    if next.is_none() {
        sqlx::query(
            "DELETE FROM webhook_deliveries WHERE id IN (
                SELECT id FROM webhook_deliveries WHERE webhook_id = ? AND status <> 'pending'
                ORDER BY created_at DESC, rowid DESC LIMIT -1 OFFSET ?)",
        )
        .bind(&delivery.webhook_id)
        .bind(MAX_DELIVERIES)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Give back a claimed delivery that was not sent, as if it had never been
/// claimed. It is due `again`, or forgotten when nobody wants it later.
pub async fn not_tried(pool: &SqlitePool, id: &str, again: Option<i64>) -> Result<(), DbError> {
    let query = match again {
        Some(at) => sqlx::query(
            "UPDATE webhook_deliveries SET attempts = attempts - 1, next_attempt_at = ?
             WHERE id = ? AND status = 'pending'",
        )
        .bind(at),
        None => sqlx::query("DELETE FROM webhook_deliveries WHERE id = ? AND status = 'pending'"),
    };
    let mut turn = crate::turn(pool).await?;
    query.bind(id).execute(&mut *turn).await?;
    Ok(())
}

/// Newest first, waiting ones included.
pub async fn list_deliveries(
    pool: &SqlitePool,
    webhook_id: &str,
) -> Result<Vec<Delivery>, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {DELIVERY} FROM webhook_deliveries WHERE webhook_id = ?
         ORDER BY created_at DESC, rowid DESC LIMIT ?"
    )))
    .bind(webhook_id)
    .bind(MAX_DELIVERIES)
    .fetch_all(pool)
    .await?)
}

pub async fn delivery(
    db: impl SqliteExecutor<'_>,
    webhook_id: &str,
    id: &str,
) -> Result<Option<Delivery>, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {DELIVERY} FROM webhook_deliveries WHERE webhook_id = ? AND id = ?"
    )))
    .bind(webhook_id)
    .bind(id)
    .fetch_optional(db)
    .await?)
}

/// Queue the same body again as a new delivery. [`DbError::NotFound`] when the
/// body is gone, [`DbError::Conflict`] while the original still waits.
pub async fn redeliver(
    pool: &SqlitePool,
    asked: Asked<'_>,
    webhook_id: &str,
    id: &str,
    actor: &str,
    ip: Option<&str>,
) -> Result<Delivery, DbError> {
    let mut tx = asked.begin(pool).await?;
    let original = delivery(&mut *tx, webhook_id, id)
        .await?
        .ok_or(DbError::NotFound)?;
    if original.status == "pending" {
        return Err(DbError::Conflict);
    }
    let payload = original.payload.as_deref().ok_or(DbError::NotFound)?;
    let fresh = new_id();
    enqueue(
        &mut tx,
        NewDelivery {
            id: &fresh,
            webhook_id,
            event: &original.event,
            payload,
            due: now_ms(),
            redelivery_of: Some(original.redelivery_of.as_deref().unwrap_or(id)),
            held_for: None,
        },
    )
    .await?;
    audit::record(
        &mut *tx,
        "webhook.redeliver",
        Some(actor),
        Some(webhook_id),
        ip,
        Some(&original.event),
    )
    .await?;
    tx.commit().await?;
    delivery(pool, webhook_id, &fresh)
        .await?
        .ok_or(DbError::NotFound)
}

/// Remove the bodies that quote form responses which no longer exist. Call it
/// in the transaction that deletes them.
pub async fn forget_deleted_submissions(conn: &mut SqliteConnection) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE webhook_deliveries
         SET payload = NULL, next_attempt_at = NULL,
             completed_at = COALESCE(completed_at, ?),
             error = CASE status WHEN 'pending' THEN 'the response was deleted' ELSE error END,
             status = CASE status WHEN 'pending' THEN 'failed' ELSE status END
         WHERE event = 'form.submitted' AND payload IS NOT NULL
           AND json_extract(payload, '$.data.submissionId') NOT IN
               (SELECT id FROM form_submissions)",
    )
    .bind(now_ms())
    .execute(conn)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blobs() -> ([u8; 12], Vec<u8>) {
        let nonce = [7u8; 12];
        let mut ct = vec![9u8; 32];
        ct[0] = 1;
        (nonce, ct)
    }

    async fn hook(pool: &SqlitePool, id: &str) -> Webhook {
        let (nonce, ct) = blobs();
        insert(
            pool,
            Asked::Here,
            NewWebhook {
                id,
                url: "https://hooks.example/\u{2026}",
                address: "sealed",
                events: r#"["page.published"]"#,
                format: Format::Gesso,
                nonce: &nonce,
                ciphertext: &ct,
                enabled: true,
                actor: Some("u1"),
                ip: None,
            },
        )
        .await
        .unwrap()
    }

    async fn queue(pool: &SqlitePool, hook: &str, id: &str, event: &str, payload: &str) {
        let mut conn = pool.acquire().await.unwrap();
        enqueue(
            &mut conn,
            NewDelivery {
                id,
                webhook_id: hook,
                event,
                payload,
                due: 100,
                redelivery_of: None,
                held_for: None,
            },
        )
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn insert_list_and_deliveries() {
        let pool = crate::test_pool().await;
        let hook = hook(&pool, "h").await;
        assert_eq!(list(&pool).await.unwrap().len(), 1);
        let listed = list_enabled(&pool).await.unwrap();
        assert_eq!(listed[0].id, hook.id);
        queue(&pool, "h", "d", "page.published", "{}").await;
        let taken = claim(&pool, &[], 100, 60).await.unwrap().unwrap();
        finish(&pool, &taken, Outcome::Delivered, Some(200), None)
            .await
            .unwrap();
        let logs = list_deliveries(&pool, &hook.id).await.unwrap();
        assert_eq!(logs.len(), 1);
        assert_eq!(logs[0].response_code, Some(200));
        assert_eq!(logs[0].status, "success");
        assert_eq!(logs[0].attempts, 1);
        delete(&pool, Asked::Here, &hook.id, None, None)
            .await
            .unwrap();
        assert!(get(&pool, &hook.id).await.unwrap().is_none());
        assert!(list_deliveries(&pool, &hook.id).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_claim_is_exclusive_until_its_lease_runs_out() {
        let pool = crate::test_pool().await;
        hook(&pool, "h").await;
        hook(&pool, "other").await;
        queue(&pool, "h", "d1", "page.published", "{}").await;
        assert!(claim(&pool, &[], 99, 60).await.unwrap().is_none());
        let first = claim(&pool, &[], 100, 60).await.unwrap().unwrap();
        assert_eq!((first.id.as_str(), first.attempts), ("d1", 1));
        assert!(claim(&pool, &[], 159, 60).await.unwrap().is_none());
        // The process died during the send. The row was not lost.
        let second = claim(&pool, &[], 160, 60).await.unwrap().unwrap();
        assert_eq!((second.id.as_str(), second.attempts), ("d1", 2));

        finish(
            &pool,
            &second,
            Outcome::Retry(500),
            Some(503),
            Some("status 503"),
        )
        .await
        .unwrap();
        assert!(claim(&pool, &[], 499, 60).await.unwrap().is_none());
        // A busy or paused hook never holds up another one.
        queue(&pool, "other", "d2", "page.published", "{}").await;
        let next = claim(&pool, &["h".into()], 500, 60).await.unwrap().unwrap();
        assert_eq!(next.id, "d2");
        sqlx::query("UPDATE webhooks SET enabled = 0 WHERE id = 'h'")
            .execute(&pool)
            .await
            .unwrap();
        assert!(claim(&pool, &[], 500, 60).await.unwrap().is_none());
    }

    /// It once went through all that wait, in the order of time.
    #[tokio::test]
    async fn deliveries_leave_in_the_order_they_always_did() {
        let pool = crate::test_pool().await;
        for id in ["a", "b", "c", "paused", "empty"] {
            hook(&pool, id).await;
        }
        sqlx::raw_sql(
            "UPDATE webhooks SET enabled = 0 WHERE id = 'paused';
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 240)
             INSERT INTO webhook_deliveries
                 (id, webhook_id, event, payload, status, attempts, created_at, next_attempt_at)
             SELECT 'd' || i, substr('a  b  c  paused', 1 + 3 * (i * 7 % 4), iif(i * 7 % 4 = 3, 6, 1)),
                 'e', '{}', iif(i % 9 = 0, 'failed', 'pending'), 0, i * 31 % 5, i * 53 % 17 FROM n",
        )
        .execute(&pool)
        .await
        .unwrap();
        let (mut sent, mut late) = (0, 0);
        for round in 0.. {
            let busy: &[&str] = [&[][..], &["a"], &["b", "c"], &["a", "b", "c"]][round % 4];
            let busy: Vec<String> = busy.iter().map(|&id| id.to_owned()).collect();
            let now = if round < 200 { 8 } else { 20 };
            let named = serde_json::to_string(&busy).unwrap();
            let from = "FROM webhook_deliveries d JOIN webhooks w ON w.id = d.webhook_id
                 WHERE d.status = 'pending' AND w.enabled = 1
                   AND d.webhook_id NOT IN (SELECT value FROM json_each(?))";
            let before: Option<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
                "SELECT d.id {from} AND d.next_attempt_at <= ?
                 ORDER BY d.next_attempt_at, d.created_at, d.rowid LIMIT 1"
            )))
            .bind(&named)
            .bind(now)
            .fetch_optional(&pool)
            .await
            .unwrap();
            let due: Option<i64> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
                "SELECT d.next_attempt_at {from} ORDER BY d.next_attempt_at LIMIT 1"
            )))
            .bind(&named)
            .fetch_optional(&pool)
            .await
            .unwrap();
            assert_eq!(next_due(&pool, &busy).await.unwrap(), due, "{round}");
            let taken = claim(&pool, &busy, now, 60).await.unwrap();
            assert_eq!(taken.as_ref().map(|one| &one.id), before.as_ref());
            late += usize::from(taken.is_none() && due.is_some());
            if let Some(taken) = taken {
                sent += 1;
                // Some are put off, and come again among the others.
                let end = match sent % 3 {
                    0 if taken.attempts < 3 => Outcome::Retry(now + 5),
                    _ => Outcome::Delivered,
                };
                finish(&pool, &taken, end, None, None).await.unwrap();
            } else if busy.is_empty() && round > 200 {
                break;
            }
        }
        assert!(
            sent > 150 && late > 0,
            "{sent} sent, {late} times too early"
        );
    }

    /// Somebody deletes the response while the redelivery waits for its turn.
    #[tokio::test]
    async fn a_response_that_is_gone_is_not_sent_again() {
        let file = std::env::temp_dir().join(format!("gesso-hook-{}.db", new_id()));
        let pool = crate::connect(&format!("sqlite:{}?mode=rwc", file.display())).await;
        let pool = pool.unwrap();
        hook(&pool, "h").await;
        queue(&pool, "h", "gone", "form.submitted", "{}").await;
        let taken = claim_one(&pool, "gone", 100, 60).await.unwrap().unwrap();
        let done = finish(&pool, &taken, Outcome::Delivered, Some(200), None);
        done.await.unwrap();
        let mut tx = begin_immediate(&pool).await.unwrap();
        let deleted = async {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            let gone =
                sqlx::query("UPDATE webhook_deliveries SET payload = NULL WHERE id = 'gone'");
            gone.execute(&mut *tx).await.unwrap();
            tx.commit().await.unwrap();
        };
        let again = redeliver(&pool, Asked::Here, "h", "gone", "u", None);
        let (sent, ()) = tokio::join!(again, deleted);
        assert!(matches!(sent, Err(DbError::NotFound)));
        pool.close().await;
        let _ = std::fs::remove_file(&file);
    }

    #[tokio::test]
    async fn redelivery_repeats_the_body_and_the_log_stays_bounded() {
        let pool = crate::test_pool().await;
        hook(&pool, "h").await;
        queue(&pool, "h", "d", "page.published", r#"{"id":"d"}"#).await;
        assert!(matches!(
            redeliver(&pool, Asked::Here, "h", "d", "u", None).await,
            Err(DbError::Conflict)
        ));
        let taken = claim(&pool, &[], 100, 60).await.unwrap().unwrap();
        finish(&pool, &taken, Outcome::GaveUp, None, Some("down"))
            .await
            .unwrap();
        let again = redeliver(&pool, Asked::Here, "h", "d", "u", None)
            .await
            .unwrap();
        assert_eq!(again.payload.as_deref(), Some(r#"{"id":"d"}"#));
        assert_eq!(again.redelivery_of.as_deref(), Some("d"));
        assert_eq!(again.status, "pending");
        assert!(matches!(
            redeliver(&pool, Asked::Here, "other", "d", "u", None).await,
            Err(DbError::NotFound)
        ));

        for n in 0..MAX_DELIVERIES + 5 {
            queue(&pool, "h", &format!("n{n}"), "page.published", "{}").await;
            let taken = claim_one(&pool, &format!("n{n}"), 100, 60)
                .await
                .unwrap()
                .unwrap();
            finish(&pool, &taken, Outcome::Delivered, Some(200), None)
                .await
                .unwrap();
        }
        let (kept, waiting): (i64, i64) = sqlx::query_as(
            "SELECT count(*), count(*) FILTER (WHERE status = 'pending') FROM webhook_deliveries",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!((kept, waiting), (MAX_DELIVERIES + 1, 1));
    }

    #[tokio::test]
    async fn a_deleted_response_leaves_the_queue_and_the_log() {
        let pool = crate::test_pool().await;
        hook(&pool, "h").await;
        sqlx::raw_sql(
            "INSERT INTO sites (id, name, domain, created_at) VALUES ('s', 'S', '', 0);
             INSERT INTO forms (id, site_id, title, fields, created_at)
                VALUES ('f', 's', 'F', '[]', 0);
             INSERT INTO form_submissions (id, form_id, answers, created_at)
                VALUES (2, 'f', '[]', 0);",
        )
        .execute(&pool)
        .await
        .unwrap();
        for id in [1, 2] {
            let body = format!(r#"{{"data":{{"submissionId":{id}}}}}"#);
            queue(&pool, "h", &format!("d{id}"), "form.submitted", &body).await;
        }
        queue(&pool, "h", "page", "page.published", "{}").await;
        let mut conn = pool.acquire().await.unwrap();
        forget_deleted_submissions(&mut conn).await.unwrap();
        drop(conn);
        let gone = delivery(&pool, "h", "d1").await.unwrap().unwrap();
        assert_eq!((gone.status.as_str(), gone.payload), ("failed", None));
        for id in ["d2", "page"] {
            let kept = delivery(&pool, "h", id).await.unwrap().unwrap();
            assert_eq!(kept.status, "pending");
            assert!(kept.payload.is_some());
        }
    }
}
