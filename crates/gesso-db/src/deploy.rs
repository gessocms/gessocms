//! Owner-configured static deploy adapters. Ciphertext is opaque.

use crate::sessions::Asked;
use crate::{begin_immediate, now_ms, DbError};
use sqlx::{SqliteConnection, SqlitePool};
use std::collections::{HashMap, HashSet};

pub const KINDS: &[&str] = &["cloudflare", "netlify", "s3", "webhook", "workers"];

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
    /// The live site changed since this host last got a copy.
    pub outdated: bool,
    /// An automatic deploy waits until then.
    pub due_at: Option<i64>,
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
               outdated AS "outdated!: bool",
               due_at AS "due_at?",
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
            outdated: r.outdated,
            due_at: r.due_at,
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
               outdated AS "outdated!: bool",
               due_at AS "due_at?",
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
        outdated: r.outdated,
        due_at: r.due_at,
        updated_at: r.updated_at,
    }))
}

pub async fn upsert(pool: &SqlitePool, asked: Asked<'_>, row: Upsert<'_>) -> Result<(), DbError> {
    if !kind_ok(row.kind) {
        return Err(DbError::Validation(
            gesso_core::content::ValidationError::InvalidId(row.kind.to_owned()),
        ));
    }
    let mut tx = asked.begin(pool).await?;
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

/// Forget a host and the credentials for it.
pub async fn delete(
    pool: &SqlitePool,
    asked: Asked<'_>,
    kind: &str,
    actor: Option<&str>,
) -> Result<bool, DbError> {
    let mut tx = asked.begin(pool).await?;
    let res = sqlx::query!("DELETE FROM deploy_targets WHERE kind = ?", kind)
        .execute(&mut *tx)
        .await?;
    if res.rows_affected() == 0 {
        return Ok(false);
    }
    crate::audit::record(&mut *tx, "deploy.delete", actor, Some(kind), None, None).await?;
    tx.commit().await?;
    Ok(true)
}

/// Somebody sends the live site to a host now. `false` when it is not set up.
pub async fn start(
    pool: &SqlitePool,
    asked: Asked<'_>,
    kind: &str,
    actor: Option<&str>,
) -> Result<bool, DbError> {
    let mut tx = asked.begin(pool).await?;
    let known = sqlx::query(
        "UPDATE deploy_targets SET last_status = 'running', last_error = NULL, outdated = 0,
         updated_at = ? WHERE kind = ?",
    )
    .bind(now_ms())
    .bind(kind)
    .execute(&mut *tx)
    .await?;
    if known.rows_affected() == 0 {
        return Ok(false);
    }
    crate::audit::record(&mut *tx, "deploy.run", actor, Some(kind), None, None).await?;
    tx.commit().await?;
    Ok(true)
}

/// A file put into a bucket by an earlier deploy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentFile {
    pub hash: String,
    pub etag: String,
}

/// Everything earlier deploys put into `target`, by object key.
pub async fn files(pool: &SqlitePool, target: &str) -> Result<HashMap<String, SentFile>, DbError> {
    let rows: Vec<(String, String, String)> =
        sqlx::query_as("SELECT key, hash, etag FROM deploy_files WHERE target = ?")
            .bind(target)
            .fetch_all(pool)
            .await?;
    Ok(rows
        .into_iter()
        .map(|(key, hash, etag)| (key, SentFile { hash, etag }))
        .collect())
}

pub async fn record_file(
    pool: &SqlitePool,
    target: &str,
    key: &str,
    hash: &str,
    etag: &str,
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO deploy_files (target, key, hash, etag) VALUES (?, ?, ?, ?)
         ON CONFLICT (target, key) DO UPDATE SET hash = excluded.hash, etag = excluded.etag",
    )
    .bind(target)
    .bind(key)
    .bind(hash)
    .bind(etag)
    .execute(&mut *crate::turn(pool).await?)
    .await?;
    Ok(())
}

/// Forget the files of `target` that are not in `keys`.
pub async fn keep_files(
    pool: &SqlitePool,
    target: &str,
    keys: &HashSet<String>,
) -> Result<(), DbError> {
    let keys = serde_json::to_string(keys)?;
    sqlx::query(
        "DELETE FROM deploy_files
         WHERE target = ? AND key NOT IN (SELECT value FROM json_each(?))",
    )
    .bind(target)
    .bind(keys)
    .execute(&mut *crate::turn(pool).await?)
    .await?;
    Ok(())
}

/// A deploy still marked as running when the server starts was cut off.
pub async fn fail_interrupted(pool: &SqlitePool) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE deploy_targets SET last_status = 'failed',
         last_error = 'The server stopped during this deploy.'
         WHERE last_status = 'running'",
    )
    .execute(&mut *crate::turn(pool).await?)
    .await?;
    Ok(())
}

/// Let automatic deploys wait until `due`, so that a publish can be taken back
/// before the hosts have it. Returns whether there is any.
pub async fn hold_in(conn: &mut SqliteConnection, due: i64) -> Result<bool, DbError> {
    let held = sqlx::query("UPDATE deploy_targets SET due_at = ? WHERE auto_deploy = 1")
        .bind(due)
        .execute(conn)
        .await?;
    Ok(held.rows_affected() > 0)
}

/// When the next waiting deploy is due.
pub async fn next_due(pool: &SqlitePool) -> Result<Option<i64>, DbError> {
    Ok(
        sqlx::query_scalar("SELECT min(due_at) FROM deploy_targets WHERE auto_deploy = 1")
            .fetch_one(pool)
            .await?,
    )
}

/// End the waits that are over at `now`. Returns the hosts that lack something.
pub async fn take_due(pool: &SqlitePool, now: i64) -> Result<Vec<String>, DbError> {
    let mut tx = begin_immediate(pool).await?;
    let kinds = sqlx::query_scalar(
        "SELECT kind FROM deploy_targets
         WHERE auto_deploy = 1 AND due_at <= ?
           AND (outdated = 1 OR last_status IS NULL OR last_status = 'failed')",
    )
    .bind(now)
    .fetch_all(&mut *tx)
    .await?;
    sqlx::query("UPDATE deploy_targets SET due_at = NULL WHERE due_at <= ?")
        .bind(now)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(kinds)
}

/// Whether a host may have got the site as it was at some time since `at`.
pub async fn sent_since(conn: &mut SqliteConnection, at: i64) -> Result<bool, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM deploy_targets
                        WHERE last_status = 'running' OR last_deployed_at >= ?)",
    )
    .bind(at)
    .fetch_one(conn)
    .await?)
}

/// The live site changed: every host that ever got a copy is now behind.
pub async fn mark_outdated(pool: &SqlitePool) -> Result<(), DbError> {
    sqlx::query("UPDATE deploy_targets SET outdated = 1 WHERE last_status IS NOT NULL")
        .execute(&mut *crate::turn(pool).await?)
        .await?;
    Ok(())
}

/// `running` also means that the current site is on its way, so changes made
/// from then on count as new.
pub async fn record_result(
    pool: &SqlitePool,
    kind: &str,
    status: &str,
    error: Option<&str>,
) -> Result<(), DbError> {
    let now = now_ms();
    let deployed = if status == "success" { Some(now) } else { None };
    let started = status == "running";
    sqlx::query!(
        r#"
        UPDATE deploy_targets
        SET last_status = ?, last_error = ?,
            last_deployed_at = COALESCE(?, last_deployed_at),
            outdated = CASE WHEN ? THEN 0 ELSE outdated END,
            due_at = CASE WHEN ? THEN NULL ELSE due_at END,
            updated_at = ?
        WHERE kind = ?
        "#,
        status,
        error,
        deployed,
        started,
        started,
        now,
        kind
    )
    .execute(&mut *crate::turn(pool).await?)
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
            Asked::Here,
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
        assert!(delete(&pool, Asked::Here, "netlify", None).await.unwrap());
        assert!(get(&pool, "netlify").await.unwrap().is_none());
    }

    #[tokio::test]
    async fn a_host_is_behind_until_the_next_deploy() {
        let pool = test_pool().await;
        let config = Upsert {
            kind: "webhook",
            config: "{}",
            nonce: None,
            ciphertext: None,
            hint: None,
            auto_deploy: false,
            actor: None,
            ip: None,
        };
        upsert(&pool, Asked::Here, config).await.unwrap();
        let behind = || async { get(&pool, "webhook").await.unwrap().unwrap().outdated };
        mark_outdated(&pool).await.unwrap();
        assert!(!behind().await, "it never had a copy");
        for status in ["running", "success"] {
            record_result(&pool, "webhook", status, None).await.unwrap();
            assert!(!behind().await);
        }
        mark_outdated(&pool).await.unwrap();
        assert!(behind().await);
        record_result(&pool, "webhook", "running", None)
            .await
            .unwrap();
        mark_outdated(&pool).await.unwrap();
        record_result(&pool, "webhook", "success", None)
            .await
            .unwrap();
        assert!(behind().await, "the site changed during the deploy");
    }

    #[tokio::test]
    async fn sent_files_are_remembered_per_target() {
        let pool = test_pool().await;
        for (target, key, hash) in [
            ("a", "index.html", "old"),
            ("a", "index.html", "new"),
            ("a", "gone.html", "x"),
            ("b", "index.html", "other"),
        ] {
            record_file(&pool, target, key, hash, "etag").await.unwrap();
        }
        keep_files(&pool, "a", &HashSet::from(["index.html".to_owned()]))
            .await
            .unwrap();
        let sent = files(&pool, "a").await.unwrap();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent["index.html"].hash, "new");
        assert_eq!(files(&pool, "b").await.unwrap()["index.html"].hash, "other");
    }

    #[tokio::test]
    async fn rejects_unknown_kind() {
        let pool = test_pool().await;
        let err = upsert(
            &pool,
            Asked::Here,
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
