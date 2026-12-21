//! Optional password credentials. Never pass plaintext secrets into these functions.
use crate::DbError;
use sqlx::SqlitePool;

pub async fn lookup(
    pool: &SqlitePool,
    identifier: &str,
) -> Result<Option<(String, String)>, DbError> {
    let by_email = sqlx::query!(
        r#"SELECT u.id AS "id!", p.password_hash AS "hash!"
        FROM users u JOIN passwords p ON p.user_id=u.id WHERE u.email=?"#,
        identifier
    )
    .fetch_optional(pool)
    .await?;
    if let Some(row) = by_email {
        return Ok(Some((row.id, row.hash)));
    }
    let row = sqlx::query!(
        r#"SELECT u.id AS "id!", p.password_hash AS "hash!"
        FROM users u JOIN passwords p ON p.user_id=u.id WHERE u.name=?"#,
        identifier
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|r| (r.id, r.hash)))
}

pub async fn enabled(pool: &SqlitePool, user_id: &str) -> Result<bool, DbError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT COUNT(*) AS "n!: i64" FROM passwords WHERE user_id=?"#,
        user_id
    )
    .fetch_one(pool)
    .await?
        > 0)
}

pub async fn hash_for(pool: &SqlitePool, user_id: &str) -> Result<Option<String>, DbError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT password_hash AS "hash!" FROM passwords WHERE user_id=?"#,
        user_id
    )
    .fetch_optional(pool)
    .await?)
}

/// Recheck the hash in the same statement that issues the session. A reset
/// racing a successful verification must never leave an old password usable.
pub async fn issue(
    pool: &SqlitePool,
    id: &str,
    hash: &str,
    token: &[u8],
    device: &str,
    now: i64,
    expires: i64,
) -> Result<bool, DbError> {
    let result = sqlx::query!(
        "INSERT INTO sessions (token_hash,user_id,created_at,expires_at,device)
        SELECT ?,user_id,?,?,? FROM passwords WHERE user_id=? AND password_hash=?",
        token,
        now,
        expires,
        device,
        id,
        hash
    )
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// Called after a fresh passkey assertion. Keep only the requesting session.
pub async fn configure(
    pool: &SqlitePool,
    id: &str,
    current: &[u8],
    credentials: Option<(&str, &[u8])>,
) -> Result<bool, DbError> {
    let mut tx = crate::begin_immediate(pool).await?;
    let now = crate::now_ms();
    if sqlx::query_scalar!(
        "SELECT 1 FROM sessions WHERE user_id=? AND token_hash=? AND expires_at>?",
        id,
        current,
        now
    )
    .fetch_optional(&mut *tx)
    .await?
    .is_none()
    {
        return Ok(false);
    }
    sqlx::query!("DELETE FROM passwords WHERE user_id=?", id)
        .execute(&mut *tx)
        .await?;
    if let Some((hash, key)) = credentials {
        sqlx::query!(
            "INSERT INTO passwords (user_id,password_hash,recovery_hash) VALUES (?,?,?)",
            id,
            hash,
            key
        )
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query!(
        "DELETE FROM sessions WHERE user_id=? AND token_hash<>?",
        id,
        current
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(true)
}

/// Rotate the key and password and invalidate all existing sessions atomically.
pub async fn recover(
    pool: &SqlitePool,
    old: &[u8],
    password: &str,
    next: &[u8],
) -> Result<Option<String>, DbError> {
    let mut tx = crate::begin_immediate(pool).await?;
    let id = sqlx::query_scalar!(
        r#"UPDATE passwords SET password_hash=?, recovery_hash=?
        WHERE recovery_hash=? RETURNING user_id AS "user_id!""#,
        password,
        next,
        old
    )
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(ref user) = id {
        sqlx::query!("DELETE FROM sessions WHERE user_id = ?", user)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(id)
}
