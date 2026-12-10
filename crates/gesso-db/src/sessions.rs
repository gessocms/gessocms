//! Sessions and single-use WebAuthn challenges.
//!
//! Callers pass SHA-256 hashes; plaintext tokens never reach the database.

use crate::users::parse_role;
use crate::DbError;
use gesso_core::roles::Role;
use sqlx::SqlitePool;

/// The signed-in user behind a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionUser {
    pub user_id: String,
    pub name: String,
    pub role: Role,
}

pub async fn create(
    pool: &SqlitePool,
    token_hash: &[u8],
    user_id: &str,
    now: i64,
    expires_at: i64,
) -> Result<(), DbError> {
    sqlx::query!(
        "INSERT INTO sessions (token_hash, user_id, created_at, expires_at) VALUES (?, ?, ?, ?)",
        token_hash,
        user_id,
        now,
        expires_at
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// Hot path: one indexed query joining the user. Expired sessions miss.
pub async fn lookup(
    pool: &SqlitePool,
    token_hash: &[u8],
    now: i64,
) -> Result<Option<SessionUser>, DbError> {
    let row = sqlx::query!(
        r#"SELECT u.id AS "id!", u.name AS "name!", u.role AS "role!"
           FROM sessions s JOIN users u ON u.id = s.user_id
           WHERE s.token_hash = ? AND s.expires_at > ?"#,
        token_hash,
        now
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.and_then(|r| {
        Some(SessionUser {
            user_id: r.id,
            name: r.name,
            role: parse_role(&r.role)?,
        })
    }))
}

pub async fn revoke(pool: &SqlitePool, token_hash: &[u8]) -> Result<(), DbError> {
    sqlx::query!("DELETE FROM sessions WHERE token_hash = ?", token_hash)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn revoke_all_for_user(pool: &SqlitePool, user_id: &str) -> Result<(), DbError> {
    sqlx::query!("DELETE FROM sessions WHERE user_id = ?", user_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Drop expired sessions, challenges and used or expired invites.
pub async fn purge_expired(pool: &SqlitePool, now: i64) -> Result<(), DbError> {
    sqlx::query!("DELETE FROM sessions WHERE expires_at <= ?", now)
        .execute(pool)
        .await?;
    sqlx::query!("DELETE FROM challenges WHERE expires_at <= ?", now)
        .execute(pool)
        .await?;
    sqlx::query!(
        "DELETE FROM invites WHERE expires_at <= ? OR used_at IS NOT NULL",
        now
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// Store a challenge. Returns `false` (stored nothing) if `max_pending`
/// unexpired challenges already exist, so unauthenticated callers cannot
/// grow the table without bound.
pub async fn put_challenge(
    pool: &SqlitePool,
    challenge_hash: &[u8],
    kind: &str,
    payload: &str,
    now: i64,
    expires_at: i64,
    max_pending: i64,
) -> Result<bool, DbError> {
    sqlx::query!("DELETE FROM challenges WHERE expires_at <= ?", now)
        .execute(pool)
        .await?;
    let res = sqlx::query!(
        "INSERT INTO challenges (challenge_hash, kind, payload, expires_at)
         SELECT ?, ?, ?, ? WHERE (SELECT COUNT(*) FROM challenges) < ?",
        challenge_hash,
        kind,
        payload,
        expires_at,
        max_pending
    )
    .execute(pool)
    .await?;
    Ok(res.rows_affected() == 1)
}

/// Atomically consume a challenge: returns `(kind, payload)` once, `None`
/// if it is unknown, already used or expired.
pub async fn take_challenge(
    pool: &SqlitePool,
    challenge_hash: &[u8],
    now: i64,
) -> Result<Option<(String, String)>, DbError> {
    let row = sqlx::query!(
        r#"DELETE FROM challenges WHERE challenge_hash = ? AND expires_at > ?
           RETURNING kind AS "kind!", payload AS "payload!""#,
        challenge_hash,
        now
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|r| (r.kind, r.payload)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::users::{create_owner_if_empty, NewAccount};

    async fn pool_with_user() -> SqlitePool {
        let pool = crate::test_pool().await;
        let a = NewAccount {
            id: "u1",
            name: "Ann",
            role: Role::Editor,
            credential_id: "c1",
            public_key: &[4u8; 65],
            sign_count: 0,
            now: 1,
        };
        create_owner_if_empty(&pool, &a, None).await.unwrap();
        pool
    }

    #[tokio::test]
    async fn session_lifecycle() {
        let pool = pool_with_user().await;
        let h = [1u8; 32];
        create(&pool, &h, "u1", 10, 100).await.unwrap();
        let u = lookup(&pool, &h, 50).await.unwrap().unwrap();
        assert_eq!(u.user_id, "u1");
        assert_eq!(u.role, Role::Editor);
        assert!(lookup(&pool, &h, 100).await.unwrap().is_none());
        assert!(lookup(&pool, &[2u8; 32], 50).await.unwrap().is_none());
        revoke(&pool, &h).await.unwrap();
        assert!(lookup(&pool, &h, 50).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn challenges_are_single_use_and_expire() {
        let pool = crate::test_pool().await;
        let h = [9u8; 32];
        assert!(put_challenge(&pool, &h, "login", "{}", 0, 100, 10)
            .await
            .unwrap());
        assert_eq!(
            take_challenge(&pool, &h, 50).await.unwrap(),
            Some(("login".into(), "{}".into()))
        );
        assert_eq!(take_challenge(&pool, &h, 50).await.unwrap(), None);
        assert!(put_challenge(&pool, &h, "login", "{}", 0, 100, 10)
            .await
            .unwrap());
        assert_eq!(take_challenge(&pool, &h, 100).await.unwrap(), None);
    }

    #[tokio::test]
    async fn pending_challenges_are_capped() {
        let pool = crate::test_pool().await;
        assert!(put_challenge(&pool, &[1u8; 32], "login", "{}", 0, 100, 1)
            .await
            .unwrap());
        assert!(!put_challenge(&pool, &[2u8; 32], "login", "{}", 0, 100, 1)
            .await
            .unwrap());
        // Once the first expires there is room again.
        assert!(put_challenge(&pool, &[2u8; 32], "login", "{}", 200, 300, 1)
            .await
            .unwrap());
    }

    #[tokio::test]
    async fn removing_a_user_drops_their_sessions() {
        let pool = pool_with_user().await;
        let h = [1u8; 32];
        create(&pool, &h, "u1", 10, 100).await.unwrap();
        sqlx::query("DELETE FROM users WHERE id = 'u1'")
            .execute(&pool)
            .await
            .unwrap();
        assert!(lookup(&pool, &h, 50).await.unwrap().is_none());
    }
}
