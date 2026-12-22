//! Owner-configured static deploy adapters. Ciphertext is opaque.

use crate::{begin_immediate, now_ms, DbError};
use sqlx::SqlitePool;

pub const KINDS: &[&str] = &["cloudflare", "netlify", "s3", "webhook"];

#[derive(Debug, Clone)]
pub struct Target {
    pub kind: String,
    pub config: String,
    pub nonce: Option<Vec<u8>>,
    pub ciphertext: Option<Vec<u8>>,
    pub hint: Option<String>,
    pub auto_deploy: bool,
    pub last_status: Option<String>,
    pub last_error: Option<String>,
    pub last_deployed_at: Option<i64>,
    pub updated_at: i64,
}

pub struct Upsert<'a> {
    pub kind: &'a str,
    pub config: &'a str,
    pub nonce: Option<&'a [u8]>,
    pub ciphertext: Option<&'a [u8]>,
    pub hint: Option<&'a str>,
    pub auto_deploy: bool,
    pub actor: Option<&'a str>,
    pub ip: Option<&'a str>,
}

pub fn kind_ok(kind: &str) -> bool {
    KINDS.contains(&kind)
}

pub async fn list(pool: &SqlitePool) -> Result<Vec<Target>, DbError> {
    let rows = sqlx::query!(
        r#"
        SELECT kind AS "kind!", config AS "config!",
               nonce AS "nonce?", ciphertext AS "ciphertext?",
               hint AS "hint?", auto_deploy AS "auto_deploy!",
               last_status AS "last_status?", last_error AS "last_error?",
               last_deployed_at AS "last_deployed_at?",
               updated_at AS "updated_at!"
        FROM deploy_targets
        ORDER BY kind ASC
        "#
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| Target {
            kind: r.kind,
            config: r.config,
            nonce: r.nonce,
            ciphertext: r.ciphertext,
            hint: r.hint,
            auto_deploy: r.auto_deploy != 0,
            last_status: r.last_status,
            last_error: r.last_error,
            last_deployed_at: r.last_deployed_at,
            updated_at: r.updated_at,
        })
        .collect())
}

pub async fn get(pool: &SqlitePool, kind: &str) -> Result<Option<Target>, DbError> {
    let row = sqlx::query!(
        r#"
        SELECT kind AS "kind!", config AS "config!",
               nonce AS "nonce?", ciphertext AS "ciphertext?",
               hint AS "hint?", auto_deploy AS "auto_deploy!",
               last_status AS "last_status?", last_error AS "last_error?",
               last_deployed_at AS "last_deployed_at?",
               updated_at AS "updated_at!"
        FROM deploy_targets
        WHERE kind = ?
        "#,
        kind
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|r| Target {
        kind: r.kind,
        config: r.config,
        nonce: r.nonce,
        ciphertext: r.ciphertext,
        hint: r.hint,
        auto_deploy: r.auto_deploy != 0,
        last_status: r.last_status,
        last_error: r.last_error,
        last_deployed_at: r.last_deployed_at,
        updated_at: r.updated_at,
    }))
}

pub async fn auto_deploy_kinds(pool: &SqlitePool) -> Result<Vec<String>, DbError> {
    let rows = sqlx::query!(
        r#"SELECT kind AS "kind!" FROM deploy_targets WHERE auto_deploy = 1 ORDER BY kind"#
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|r| r.kind).collect())
}

pub async fn upsert(pool: &SqlitePool, row: Upsert<'_>) -> Result<(), DbError> {
    if !kind_ok(row.kind) {
        return Err(DbError::Validation(
            gesso_core::content::ValidationError::InvalidId(row.kind.to_owned()),
        ));
    }
    let mut tx = begin_immediate(pool).await?;
    let now = now_ms();
    let auto = i64::from(row.auto_deploy);
    sqlx::query!(
        r#"
        INSERT INTO deploy_targets (
            kind, config, nonce, ciphertext, hint, auto_deploy, updated_at
        )
        VALUES (?, ?, ?, ?, ?, ?, ?)
        ON CONFLICT(kind) DO UPDATE SET
            config = excluded.config,
            nonce = excluded.nonce,
            ciphertext = excluded.ciphertext,
            hint = excluded.hint,
            auto_deploy = excluded.auto_deploy,
            updated_at = excluded.updated_at
        "#,
        row.kind,
        row.config,
        row.nonce,
        row.ciphertext,
        row.hint,
        auto,
        now
    )
    .execute(&mut *tx)
    .await?;
    crate::audit::record(
        &mut *tx,
        "deploy.configure",
        row.actor,
        Some(row.kind),
        row.ip,
        None,
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

pub async fn delete(pool: &SqlitePool, kind: &str) -> Result<bool, DbError> {
    let res = sqlx::query!("DELETE FROM deploy_targets WHERE kind = ?", kind)
        .execute(pool)
        .await?;
    Ok(res.rows_affected() == 1)
}

/// A deploy still marked as running when the server starts was cut off.
pub async fn fail_interrupted(pool: &SqlitePool) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE deploy_targets SET last_status = 'failed',
         last_error = 'The server stopped during this deploy.'
         WHERE last_status = 'running'",
    )
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn record_result(
    pool: &SqlitePool,
    kind: &str,
    status: &str,
    error: Option<&str>,
) -> Result<(), DbError> {
    let now = now_ms();
    let deployed = if status == "success" { Some(now) } else { None };
    sqlx::query!(
        r#"
        UPDATE deploy_targets
        SET last_status = ?, last_error = ?,
            last_deployed_at = COALESCE(?, last_deployed_at),
            updated_at = ?
        WHERE kind = ?
        "#,
        status,
        error,
        deployed,
        now,
        kind
    )
    .execute(pool)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_pool;

    #[tokio::test]
    async fn upsert_get_and_auto_deploy() {
        let pool = test_pool().await;
        upsert(
            &pool,
            Upsert {
                kind: "netlify",
                config: r#"{"siteId":"abc"}"#,
                nonce: None,
                ciphertext: None,
                hint: None,
                auto_deploy: true,
                actor: Some("u1"),
                ip: None,
            },
        )
        .await
        .unwrap();
        let row = get(&pool, "netlify").await.unwrap().unwrap();
        assert!(row.auto_deploy);
        assert_eq!(row.config, r#"{"siteId":"abc"}"#);
        assert_eq!(auto_deploy_kinds(&pool).await.unwrap(), ["netlify"]);
        assert!(delete(&pool, "netlify").await.unwrap());
        assert!(get(&pool, "netlify").await.unwrap().is_none());
    }

    #[tokio::test]
    async fn rejects_unknown_kind() {
        let pool = test_pool().await;
        let err = upsert(
            &pool,
            Upsert {
                kind: "ftp",
                config: "{}",
                nonce: None,
                ciphertext: None,
                hint: None,
                auto_deploy: false,
                actor: None,
                ip: None,
            },
        )
        .await
        .unwrap_err();
        assert!(matches!(err, DbError::Validation(_)));
    }
}
