//! Per-user settings. Session identifiers are unrelated to bearer tokens.
use crate::connections::Apps;
use crate::sessions::Asked;
use crate::{now_ms, DbError};
use sqlx::SqlitePool;

pub struct Key {
    pub id: String,
    pub label: String,
    pub created: i64,
    pub used: Option<i64>,
}

pub struct Device {
    pub id: String,
    pub device: String,
    pub created: i64,
    pub expires: i64,
    pub current: i64,
    /// When it was last used, to within a few minutes.
    pub seen: i64,
    /// `password`, `passkey`, `sso`, or empty when it was not noted.
    pub method: String,
}

pub async fn display_name(pool: &SqlitePool, user: &str) -> Result<String, DbError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT COALESCE(display_name,name) AS "name!: String" FROM users WHERE id=?"#,
        user
    )
    .fetch_one(pool)
    .await?)
}

pub async fn update_profile(pool: &SqlitePool, user: &str, name: &str) -> Result<(), DbError> {
    sqlx::query!("UPDATE users SET display_name=? WHERE id=?", name, user)
        .execute(&mut *crate::turn(pool).await?)
        .await?;
    Ok(())
}

pub async fn keys(pool: &SqlitePool, user: &str) -> Result<Vec<Key>, DbError> {
    Ok(sqlx::query_as!(Key,r#"SELECT credential_id AS "id!", label AS "label!", created_at AS "created!", last_used_at AS "used?" FROM passkeys WHERE user_id=? ORDER BY created_at"#,user).fetch_all(pool).await?)
}

pub async fn devices(
    pool: &SqlitePool,
    user: &str,
    current: &[u8],
) -> Result<Vec<Device>, DbError> {
    let now = now_ms();
    let used = crate::lifetimes::get(pool).await?.unused_since(now);
    Ok(sqlx::query_as!(Device,r#"SELECT session_id AS "id!", device AS "device!", created_at AS "created!", expires_at AS "expires!", (token_hash=?) AS "current!: i64", COALESCE(seen_at,created_at) AS "seen!: i64", method AS "method!" FROM sessions WHERE user_id=? AND expires_at>? AND COALESCE(seen_at,created_at)>? ORDER BY (token_hash=?) DESC, created_at DESC"#,current,user,now,used,current).fetch_all(pool).await?)
}

pub async fn revoke(
    pool: &SqlitePool,
    user: &str,
    id: &str,
    current: &[u8],
    apps: crate::connections::Apps<'_>,
) -> Result<bool, DbError> {
    let mut tx = crate::begin_immediate(pool).await?;
    let ended = sqlx::query!(
        "DELETE FROM sessions WHERE user_id=? AND session_id=? AND token_hash<>?",
        user,
        id,
        current
    )
    .execute(&mut *tx)
    .await?
    .rows_affected()
        == 1;
    if ended {
        apps.apply_in(&mut tx, user).await?;
        tx.commit().await?;
    }
    Ok(ended)
}

pub async fn rename(pool: &SqlitePool, user: &str, id: &str, label: &str) -> Result<bool, DbError> {
    Ok(sqlx::query!(
        "UPDATE passkeys SET label=? WHERE user_id=? AND credential_id=?",
        label,
        user,
        id
    )
    .execute(&mut *crate::turn(pool).await?)
    .await?
    .rows_affected()
        == 1)
}

/// Recheck the verified credential when issuing a session, so a concurrent
/// removal cannot race verification and mint a new session for a removed key.
/// The same for whether this account may still sign in without the provider.
pub async fn issue(
    pool: &SqlitePool,
    user: &str,
    key: &str,
    token: &[u8],
    device: &str,
    now: i64,
    expires: i64,
) -> Result<bool, DbError> {
    Ok(sqlx::query!(
        "INSERT INTO sessions (token_hash,user_id,created_at,expires_at,device,strong)
        SELECT ?,user_id,?,?,?,1 FROM passkeys k WHERE user_id=? AND credential_id=?
        AND (NOT EXISTS (SELECT 1 FROM sso WHERE required=1)
            OR EXISTS (SELECT 1 FROM sso_exempt e WHERE e.user_id=k.user_id))",
        token,
        now,
        expires,
        device,
        user,
        key
    )
    .execute(&mut *crate::turn(pool).await?)
    .await?
    .rows_affected()
        == 1)
}

pub struct NewKey<'a> {
    pub id: &'a str,
    pub label: &'a str,
    pub public_key: &'a [u8],
    pub count: u32,
}

pub async fn add(
    pool: &SqlitePool,
    asked: Asked<'_>,
    user: &str,
    current: &[u8],
    proof: &str,
    key: NewKey<'_>,
) -> Result<bool, DbError> {
    let mut tx = asked.begin(pool).await?;
    let now = now_ms();
    let count = i64::from(key.count);
    let done = sqlx::query!(
        "INSERT INTO passkeys (credential_id,user_id,public_key,sign_count,created_at,label)
        SELECT ?,user_id,?,?,?,? FROM sessions WHERE user_id=? AND token_hash=? AND expires_at>?
        AND EXISTS (SELECT 1 FROM passkeys WHERE user_id=? AND credential_id=?)
        AND (SELECT COUNT(*) FROM passkeys WHERE user_id=?)<10",
        key.id,
        key.public_key,
        count,
        now,
        key.label,
        user,
        current,
        now,
        user,
        proof,
        user
    )
    .execute(&mut *tx)
    .await?
    .rows_affected()
        == 1;
    tx.commit().await?;
    Ok(done)
}

/// First passkey on a password account. The HTTP layer must have already
/// verified the current password or a fresh assertion.
pub async fn add_first(
    pool: &SqlitePool,
    asked: Asked<'_>,
    user: &str,
    current: &[u8],
    key: NewKey<'_>,
) -> Result<bool, DbError> {
    let mut tx = asked.begin(pool).await?;
    let now = now_ms();
    let count = i64::from(key.count);
    let done = sqlx::query!(
        "INSERT INTO passkeys (credential_id,user_id,public_key,sign_count,created_at,label)
        SELECT ?,user_id,?,?,?,? FROM sessions WHERE user_id=? AND token_hash=? AND expires_at>?
        AND EXISTS (SELECT 1 FROM passwords WHERE user_id=?)
        AND (SELECT COUNT(*) FROM passkeys WHERE user_id=?)=0",
        key.id,
        key.public_key,
        count,
        now,
        key.label,
        user,
        current,
        now,
        user,
        user
    )
    .execute(&mut *tx)
    .await?
    .rows_affected()
        == 1;
    tx.commit().await?;
    Ok(done)
}

pub async fn passkey_count(pool: &SqlitePool, user: &str) -> Result<i64, DbError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT COUNT(*) AS "n!: i64" FROM passkeys WHERE user_id=?"#,
        user
    )
    .fetch_one(pool)
    .await?)
}

pub async fn email(pool: &SqlitePool, user: &str) -> Result<Option<String>, DbError> {
    Ok(
        sqlx::query_scalar!(r#"SELECT email AS "email?" FROM users WHERE id=?"#, user)
            .fetch_optional(pool)
            .await?
            .flatten(),
    )
}

/// Removal requires a different, still registered passkey and a live session.
pub async fn remove(
    pool: &SqlitePool,
    asked: Asked<'_>,
    user: &str,
    current: &[u8],
    proof: &str,
    id: &str,
    apps: Apps<'_>,
) -> Result<bool, DbError> {
    if id == proof {
        return Ok(false);
    }
    let mut tx = asked.begin(pool).await?;
    let now = now_ms();
    let deleted = sqlx::query!(
        "DELETE FROM passkeys WHERE user_id=? AND credential_id=?
        AND EXISTS (SELECT 1 FROM passkeys WHERE user_id=? AND credential_id=?)
        AND EXISTS (SELECT 1 FROM sessions WHERE user_id=? AND token_hash=? AND expires_at>?)",
        user,
        id,
        user,
        proof,
        user,
        current,
        now
    )
    .execute(&mut *tx)
    .await?;
    if deleted.rows_affected() != 1 {
        return Ok(false);
    }
    sqlx::query!(
        "DELETE FROM sessions WHERE user_id=? AND token_hash<>?",
        user,
        current
    )
    .execute(&mut *tx)
    .await?;
    apps.apply_in(&mut tx, user).await?;
    tx.commit().await?;
    Ok(true)
}

/// Last remaining passkey may be dropped when password sign-in is enabled.
pub async fn remove_last_with_password(
    pool: &SqlitePool,
    asked: Asked<'_>,
    user: &str,
    current: &[u8],
    id: &str,
    apps: Apps<'_>,
) -> Result<bool, DbError> {
    let mut tx = asked.begin(pool).await?;
    let now = now_ms();
    let n = sqlx::query_scalar!(
        r#"SELECT COUNT(*) AS "n!: i64" FROM passkeys WHERE user_id=?"#,
        user
    )
    .fetch_one(&mut *tx)
    .await?;
    if n != 1 {
        return Ok(false);
    }
    let deleted = sqlx::query!(
        "DELETE FROM passkeys WHERE user_id=? AND credential_id=?
        AND EXISTS (SELECT 1 FROM passwords WHERE user_id=?)
        AND EXISTS (SELECT 1 FROM sessions WHERE user_id=? AND token_hash=? AND expires_at>?)",
        user,
        id,
        user,
        user,
        current,
        now
    )
    .execute(&mut *tx)
    .await?;
    if deleted.rows_affected() != 1 {
        return Ok(false);
    }
    sqlx::query!(
        "DELETE FROM sessions WHERE user_id=? AND token_hash<>?",
        user,
        current
    )
    .execute(&mut *tx)
    .await?;
    apps.apply_in(&mut tx, user).await?;
    tx.commit().await?;
    Ok(true)
}
