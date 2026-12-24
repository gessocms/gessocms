//! Sessions and single-use WebAuthn challenges.
//!
//! Callers pass SHA-256 hashes; plaintext tokens never reach the database.

use crate::users::parse_role;
use crate::DbError;
use gesso_core::roles::{Access, Role};
use sqlx::SqlitePool;

/// The signed-in user behind a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionUser {
    pub user_id: String,
    pub name: String,
    pub role: Role,
    /// An editor who may change the design.
    pub design: bool,
    /// Signed in with a passkey, or with a password and a second step.
    pub strong: bool,
    /// The role requires that, and this session was started without it. Such
    /// a session may only set up two-step sign-in.
    pub needs_two_factor: bool,
}

impl SessionUser {
    pub fn access(&self) -> Access {
        Access {
            role: self.role,
            design: self.design,
        }
    }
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
    .execute(&mut *crate::turn(pool).await?)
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
        r#"SELECT u.id AS "id!", u.name AS "name!", u.role AS "role!",
                  u.may_design AS "design!: bool",
                  s.strong AS "strong!: bool",
                  (SELECT value FROM meta WHERE key = 'two_factor_roles') AS "policy?: String"
           FROM sessions s JOIN users u ON u.id = s.user_id
           WHERE s.token_hash = ? AND s.expires_at > ?"#,
        token_hash,
        now
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.and_then(|r| {
        let role = parse_role(&r.role)?;
        Some(SessionUser {
            user_id: r.id,
            name: r.name,
            role,
            design: r.design,
            strong: r.strong,
            needs_two_factor: !r.strong && crate::two_factor::covers(r.policy.as_deref(), role),
        })
    }))
}

pub async fn revoke_others(pool: &SqlitePool, id: &str, current: &[u8]) -> Result<(), DbError> {
    sqlx::query!(
        "DELETE FROM sessions WHERE user_id=? AND token_hash<>?",
        id,
        current
    )
    .execute(&mut *crate::turn(pool).await?)
    .await?;
    Ok(())
}

pub async fn revoke(pool: &SqlitePool, token_hash: &[u8]) -> Result<(), DbError> {
    sqlx::query!("DELETE FROM sessions WHERE token_hash = ?", token_hash)
        .execute(&mut *crate::turn(pool).await?)
        .await?;
    Ok(())
}

pub async fn revoke_all_for_user(pool: &SqlitePool, user_id: &str) -> Result<(), DbError> {
    sqlx::query!("DELETE FROM sessions WHERE user_id = ?", user_id)
        .execute(&mut *crate::turn(pool).await?)
        .await?;
    Ok(())
}

/// Unexpired sessions, for operational metrics.
pub async fn count_unexpired(pool: &SqlitePool, now: i64) -> Result<i64, DbError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT COUNT(*) AS "n!: i64" FROM sessions WHERE expires_at > ?"#,
        now
    )
    .fetch_one(pool)
    .await?)
}

/// Drop expired sessions, challenges and resets, and used or expired invites.
pub async fn purge_expired(pool: &SqlitePool, now: i64) -> Result<(), DbError> {
    let mut tx = crate::begin_immediate(pool).await?;
    sqlx::query!("DELETE FROM sessions WHERE expires_at <= ?", now)
        .execute(&mut *tx)
        .await?;
    sqlx::query!("DELETE FROM challenges WHERE expires_at <= ?", now)
        .execute(&mut *tx)
        .await?;
    sqlx::query!("DELETE FROM password_resets WHERE expires_at <= ?", now)
        .execute(&mut *tx)
        .await?;
    sqlx::query!(
        "DELETE FROM invites WHERE expires_at <= ? OR used_at IS NOT NULL",
        now
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Limits on pending (unexpired) challenges.
#[derive(Debug, Clone, Copy)]
pub struct ChallengeCaps {
    /// Most one client address may hold; past it the request is refused.
    pub per_ip: i64,
    /// Most the table may hold; past it the oldest are evicted, so a flood
    /// from one client cannot stop everyone else from signing in.
    pub global: i64,
}

/// Store a challenge for client address `ip`. Returns `false` (stored
/// nothing) if that address already holds `caps.per_ip` unexpired
/// challenges. If the table then exceeds `caps.global`, the oldest
/// challenges are dropped. All of it runs in one transaction.
#[allow(clippy::too_many_arguments)]
pub async fn put_challenge(
    pool: &SqlitePool,
    challenge_hash: &[u8],
    kind: &str,
    payload: &str,
    ip: &str,
    now: i64,
    expires_at: i64,
    caps: ChallengeCaps,
) -> Result<bool, DbError> {
    let mut tx = crate::begin_immediate(pool).await?;
    sqlx::query!("DELETE FROM challenges WHERE expires_at <= ?", now)
        .execute(&mut *tx)
        .await?;
    let res = sqlx::query!(
        "INSERT INTO challenges (challenge_hash, kind, payload, ip, expires_at)
         SELECT ?, ?, ?, ?, ? WHERE (SELECT COUNT(*) FROM challenges WHERE ip = ?) < ?",
        challenge_hash,
        kind,
        payload,
        ip,
        expires_at,
        ip,
        caps.per_ip
    )
    .execute(&mut *tx)
    .await?;
    if res.rows_affected() != 1 {
        tx.rollback().await?;
        return Ok(false);
    }
    sqlx::query!(
        "DELETE FROM challenges WHERE challenge_hash IN (
             SELECT challenge_hash FROM challenges
             ORDER BY expires_at, rowid
             LIMIT MAX(0, (SELECT COUNT(*) FROM challenges) - ?))",
        caps.global
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(true)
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
    .fetch_optional(&mut *crate::turn(pool).await?)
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

    const CAPS: ChallengeCaps = ChallengeCaps {
        per_ip: 10,
        global: 100,
    };

    async fn put(pool: &SqlitePool, n: u8, ip: &str, now: i64, caps: ChallengeCaps) -> bool {
        put_challenge(pool, &[n; 32], "login", "{}", ip, now, now + 100, caps)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn challenges_are_single_use_and_expire() {
        let pool = crate::test_pool().await;
        let h = [9u8; 32];
        assert!(
            put_challenge(&pool, &h, "login", "{}", "1.1.1.1", 0, 100, CAPS)
                .await
                .unwrap()
        );
        assert_eq!(
            take_challenge(&pool, &h, 50).await.unwrap(),
            Some(("login".into(), "{}".into()))
        );
        assert_eq!(take_challenge(&pool, &h, 50).await.unwrap(), None);
        assert!(
            put_challenge(&pool, &h, "login", "{}", "1.1.1.1", 0, 100, CAPS)
                .await
                .unwrap()
        );
        assert_eq!(take_challenge(&pool, &h, 100).await.unwrap(), None);
    }

    #[tokio::test]
    async fn per_ip_cap_refuses_one_client_but_not_another() {
        let pool = crate::test_pool().await;
        let caps = ChallengeCaps {
            per_ip: 5,
            global: 1000,
        };
        for n in 0..5 {
            assert!(put(&pool, n, "1.1.1.1", 0, caps).await);
        }
        assert!(!put(&pool, 5, "1.1.1.1", 0, caps).await);
        // A different address is unaffected.
        assert!(put(&pool, 6, "2.2.2.2", 0, caps).await);
        // Once the first client's challenges expire there is room again.
        assert!(put(&pool, 7, "1.1.1.1", 200, caps).await);
    }

    #[tokio::test]
    async fn global_cap_evicts_the_oldest_instead_of_refusing() {
        let pool = crate::test_pool().await;
        let caps = ChallengeCaps {
            per_ip: 5,
            global: 3,
        };
        for (n, ip) in [(1u8, "1.1.1.1"), (2, "2.2.2.2"), (3, "3.3.3.3")] {
            assert!(put(&pool, n, ip, i64::from(n), caps).await);
        }
        // The table is full; a new client still gets a challenge and the
        // oldest one (1) is evicted.
        assert!(put(&pool, 4, "4.4.4.4", 4, caps).await);
        assert_eq!(take_challenge(&pool, &[1u8; 32], 5).await.unwrap(), None);
        for n in 2..=4u8 {
            assert!(take_challenge(&pool, &[n; 32], 5).await.unwrap().is_some());
        }
    }

    #[tokio::test]
    async fn refused_requests_do_not_evict_anything() {
        let pool = crate::test_pool().await;
        let caps = ChallengeCaps {
            per_ip: 1,
            global: 2,
        };
        assert!(put(&pool, 1, "1.1.1.1", 1, caps).await);
        assert!(put(&pool, 2, "2.2.2.2", 2, caps).await);
        assert!(!put(&pool, 3, "2.2.2.2", 3, caps).await);
        assert!(take_challenge(&pool, &[1u8; 32], 4)
            .await
            .unwrap()
            .is_some());
        assert!(take_challenge(&pool, &[2u8; 32], 4)
            .await
            .unwrap()
            .is_some());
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
