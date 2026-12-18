//! Outbound webhook endpoints and recent delivery status.

use crate::{audit, begin_immediate, now_ms, DbError};
use gesso_core::content::new_id;
use sqlx::SqlitePool;

/// Hard cap so a compromised editor cannot register an unbounded fan-out.
pub const MAX_WEBHOOKS: i64 = 50;
/// Newest delivery rows kept per webhook.
pub const MAX_DELIVERIES: i64 = 20;

#[derive(Debug, Clone)]
pub struct Webhook {
    pub id: String,
    pub url: String,
    pub events: String,
    pub nonce: Vec<u8>,
    pub ciphertext: Vec<u8>,
    pub enabled: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone)]
pub struct Delivery {
    pub id: String,
    pub webhook_id: String,
    pub event: String,
    pub status: String,
    pub response_code: Option<i64>,
    pub error: Option<String>,
    pub attempts: i64,
    pub created_at: i64,
    pub completed_at: Option<i64>,
}

pub struct NewWebhook<'a> {
    pub id: &'a str,
    pub url: &'a str,
    pub events: &'a str,
    pub nonce: &'a [u8],
    pub ciphertext: &'a [u8],
    pub enabled: bool,
    pub actor: Option<&'a str>,
    pub ip: Option<&'a str>,
}

pub struct PatchWebhook<'a> {
    pub url: Option<&'a str>,
    pub events: Option<&'a str>,
    pub nonce: Option<&'a [u8]>,
    pub ciphertext: Option<&'a [u8]>,
    pub enabled: Option<bool>,
    pub actor: Option<&'a str>,
    pub ip: Option<&'a str>,
}

struct WebhookRow {
    id: String,
    url: String,
    events: String,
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
        events: row.events,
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
        SELECT id AS "id!", url AS "url!", events AS "events!",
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
        SELECT id AS "id!", url AS "url!", events AS "events!",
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
        SELECT id AS "id!", url AS "url!", events AS "events!",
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

pub async fn insert(pool: &SqlitePool, new: NewWebhook<'_>) -> Result<Webhook, DbError> {
    let mut tx = begin_immediate(pool).await?;
    let n = sqlx::query_scalar!(r#"SELECT COUNT(*) AS "n!: i64" FROM webhooks"#)
        .fetch_one(&mut *tx)
        .await?;
    if n >= MAX_WEBHOOKS {
        return Err(DbError::Conflict);
    }
    let now = now_ms();
    let enabled = i64::from(new.enabled);
    sqlx::query!(
        r#"
        INSERT INTO webhooks (id, url, events, nonce, ciphertext, enabled, created_at, updated_at)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?)
        "#,
        new.id,
        new.url,
        new.events,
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
        events: new.events.to_owned(),
        nonce: new.nonce.to_vec(),
        ciphertext: new.ciphertext.to_vec(),
        enabled: new.enabled,
        created_at: now,
        updated_at: now,
    })
}

pub async fn update(
    pool: &SqlitePool,
    id: &str,
    patch: PatchWebhook<'_>,
) -> Result<Webhook, DbError> {
    let mut tx = begin_immediate(pool).await?;
    let row = sqlx::query_as!(
        WebhookRow,
        r#"
        SELECT id AS "id!", url AS "url!", events AS "events!",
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
    if let Some(url) = patch.url {
        hook.url = url.to_owned();
    }
    if let Some(events) = patch.events {
        hook.events = events.to_owned();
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
    sqlx::query!(
        r#"
        UPDATE webhooks
        SET url = ?, events = ?, nonce = ?, ciphertext = ?, enabled = ?, updated_at = ?
        WHERE id = ?
        "#,
        hook.url,
        hook.events,
        hook.nonce,
        hook.ciphertext,
        enabled,
        now,
        id
    )
    .execute(&mut *tx)
    .await?;
    audit::record(
        &mut *tx,
        "webhook.update",
        patch.actor,
        Some(id),
        patch.ip,
        None,
    )
    .await?;
    tx.commit().await?;
    Ok(hook)
}

pub async fn delete(
    pool: &SqlitePool,
    id: &str,
    actor: Option<&str>,
    ip: Option<&str>,
) -> Result<(), DbError> {
    let mut tx = begin_immediate(pool).await?;
    let res = sqlx::query!("DELETE FROM webhooks WHERE id = ?", id)
        .execute(&mut *tx)
        .await?;
    if res.rows_affected() == 0 {
        return Err(DbError::NotFound);
    }
    audit::record(&mut *tx, "webhook.delete", actor, Some(id), ip, None).await?;
    tx.commit().await?;
    Ok(())
}

pub async fn insert_delivery(
    pool: &SqlitePool,
    webhook_id: &str,
    event: &str,
) -> Result<Delivery, DbError> {
    let id = new_id();
    let now = now_ms();
    let status = "pending";
    let attempts = 0i64;
    sqlx::query!(
        r#"
        INSERT INTO webhook_deliveries (
            id, webhook_id, event, status, response_code, error, attempts, created_at, completed_at
        )
        VALUES (?, ?, ?, ?, NULL, NULL, ?, ?, NULL)
        "#,
        id,
        webhook_id,
        event,
        status,
        attempts,
        now
    )
    .execute(pool)
    .await?;
    Ok(Delivery {
        id,
        webhook_id: webhook_id.to_owned(),
        event: event.to_owned(),
        status: status.to_owned(),
        response_code: None,
        error: None,
        attempts,
        created_at: now,
        completed_at: None,
    })
}

pub async fn finish_delivery(
    pool: &SqlitePool,
    id: &str,
    status: &str,
    response_code: Option<i64>,
    error: Option<&str>,
    attempts: i64,
) -> Result<(), DbError> {
    let now = now_ms();
    sqlx::query!(
        r#"
        UPDATE webhook_deliveries
        SET status = ?, response_code = ?, error = ?, attempts = ?, completed_at = ?
        WHERE id = ?
        "#,
        status,
        response_code,
        error,
        attempts,
        now,
        id
    )
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn list_deliveries(
    pool: &SqlitePool,
    webhook_id: &str,
) -> Result<Vec<Delivery>, DbError> {
    let rows = sqlx::query!(
        r#"
        SELECT id AS "id!", webhook_id AS "webhook_id!", event AS "event!",
               status AS "status!", response_code, error,
               attempts AS "attempts!", created_at AS "created_at!", completed_at
        FROM webhook_deliveries
        WHERE webhook_id = ?
        ORDER BY created_at DESC, id DESC
        LIMIT ?
        "#,
        webhook_id,
        MAX_DELIVERIES
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| Delivery {
            id: r.id,
            webhook_id: r.webhook_id,
            event: r.event,
            status: r.status,
            response_code: r.response_code,
            error: r.error,
            attempts: r.attempts,
            created_at: r.created_at,
            completed_at: r.completed_at,
        })
        .collect())
}

pub async fn prune_deliveries(pool: &SqlitePool, webhook_id: &str) -> Result<(), DbError> {
    sqlx::query(
        r#"
        DELETE FROM webhook_deliveries
        WHERE webhook_id = ?
          AND id NOT IN (
            SELECT id FROM webhook_deliveries
            WHERE webhook_id = ?
            ORDER BY created_at DESC, id DESC
            LIMIT ?
          )
        "#,
    )
    .bind(webhook_id)
    .bind(webhook_id)
    .bind(MAX_DELIVERIES)
    .execute(pool)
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

    #[tokio::test]
    async fn insert_list_and_deliveries() {
        let pool = crate::test_pool().await;
        let (nonce, ct) = blobs();
        let hook = insert(
            &pool,
            NewWebhook {
                id: &new_id(),
                url: "https://hooks.example/gesso",
                events: r#"["page.published"]"#,
                nonce: &nonce,
                ciphertext: &ct,
                enabled: true,
                actor: Some("u1"),
                ip: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(list(&pool).await.unwrap().len(), 1);
        let listed = list_enabled(&pool).await.unwrap();
        assert_eq!(listed[0].id, hook.id);
        let delivery = insert_delivery(&pool, &hook.id, "page.published")
            .await
            .unwrap();
        finish_delivery(&pool, &delivery.id, "success", Some(200), None, 1)
            .await
            .unwrap();
        let logs = list_deliveries(&pool, &hook.id).await.unwrap();
        assert_eq!(logs.len(), 1);
        assert_eq!(logs[0].response_code, Some(200));
        assert_eq!(logs[0].status, "success");
        delete(&pool, &hook.id, None, None).await.unwrap();
        assert!(get(&pool, &hook.id).await.unwrap().is_none());
        assert!(list_deliveries(&pool, &hook.id).await.unwrap().is_empty());
    }
}
