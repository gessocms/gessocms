//! Authenticator apps, recovery codes, and which roles must use them.
//!
//! Callers pass the sealed secret and SHA-256 hashes of codes.

use crate::sessions::Asked;
use crate::users::role_str;
use crate::DbError;
use gesso_core::roles::Role;
use sqlx::SqlitePool;

/// `meta` key: comma-separated roles that need two-step sign-in. The session
/// lookup reads it on every request.
const POLICY_KEY: &str = "two_factor_roles";

#[derive(Debug, Clone)]
pub struct Enrolment {
    pub nonce: Vec<u8>,
    pub ciphertext: Vec<u8>,
    /// `None` until the first code was entered.
    pub enabled_at: Option<i64>,
}

pub async fn get(pool: &SqlitePool, user: &str) -> Result<Option<Enrolment>, DbError> {
    Ok(sqlx::query_as!(
        Enrolment,
        r#"SELECT nonce AS "nonce!", ciphertext AS "ciphertext!", enabled_at
           FROM two_factor WHERE user_id = ?"#,
        user
    )
    .fetch_optional(pool)
    .await?)
}

/// Store a secret that still has to be confirmed. `false` when two-step
/// sign-in is already on.
pub async fn begin(
    pool: &SqlitePool,
    asked: Asked<'_>,
    user: &str,
    nonce: &[u8],
    ciphertext: &[u8],
    now: i64,
) -> Result<bool, DbError> {
    let mut tx = asked.begin(pool).await?;
    let done = sqlx::query!(
        "INSERT INTO two_factor (user_id, nonce, ciphertext, created_at) VALUES (?, ?, ?, ?)
         ON CONFLICT (user_id) DO UPDATE
         SET nonce = excluded.nonce, ciphertext = excluded.ciphertext, last_step = 0,
             created_at = excluded.created_at
         WHERE enabled_at IS NULL",
        user,
        nonce,
        ciphertext,
        now
    )
    .execute(&mut *tx)
    .await?
    .rows_affected()
        == 1;
    tx.commit().await?;
    Ok(done)
}

/// Turn it on after the first code at time step `step`. The session that did
/// it counts as strong from here on, and every other one is signed out. The
/// connections of apps that stay count as strong as well.
/// `false` when there is nothing to confirm or `nonce` was replaced meanwhile.
#[allow(clippy::too_many_arguments)]
pub async fn enable(
    pool: &SqlitePool,
    asked: Asked<'_>,
    user: &str,
    nonce: &[u8],
    session: &[u8],
    step: i64,
    codes: &[[u8; 32]],
    apps: crate::connections::Apps<'_>,
    now: i64,
) -> Result<bool, DbError> {
    let mut tx = asked.begin(pool).await?;
    let on = sqlx::query!(
        "UPDATE two_factor SET enabled_at = ?, last_step = ?
         WHERE user_id = ? AND nonce = ? AND enabled_at IS NULL",
        now,
        step,
        user,
        nonce
    )
    .execute(&mut *tx)
    .await?
    .rows_affected()
        == 1;
    if !on {
        return Ok(false);
    }
    insert_codes(&mut tx, user, codes).await?;
    sqlx::query!(
        "UPDATE sessions SET strong = 1 WHERE user_id = ? AND token_hash = ?",
        user,
        session
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "DELETE FROM sessions WHERE user_id = ? AND token_hash <> ?",
        user,
        session
    )
    .execute(&mut *tx)
    .await?;
    // Whatever stays was confirmed with the second step just now.
    apps.apply_in(&mut tx, user).await?;
    crate::connections::confirm_in(&mut tx, user).await?;
    tx.commit().await?;
    Ok(true)
}

async fn insert_codes(
    tx: &mut sqlx::SqliteConnection,
    user: &str,
    codes: &[[u8; 32]],
) -> Result<(), DbError> {
    sqlx::query!("DELETE FROM two_factor_codes WHERE user_id = ?", user)
        .execute(&mut *tx)
        .await?;
    for code in codes {
        let code = code.as_slice();
        sqlx::query!(
            "INSERT INTO two_factor_codes (code_hash, user_id) VALUES (?, ?)",
            code,
            user
        )
        .execute(&mut *tx)
        .await?;
    }
    Ok(())
}

/// Accept a code of time step `step`, once: `false` when this step or a later
/// one was used before.
pub async fn use_step(pool: &SqlitePool, user: &str, step: i64) -> Result<bool, DbError> {
    Ok(sqlx::query!(
        "UPDATE two_factor SET last_step = ?
         WHERE user_id = ? AND enabled_at IS NOT NULL AND last_step < ?",
        step,
        user,
        step
    )
    .execute(&mut *crate::turn(pool).await?)
    .await?
    .rows_affected()
        == 1)
}

/// Spend a recovery code.
pub async fn use_code(pool: &SqlitePool, user: &str, code: &[u8]) -> Result<bool, DbError> {
    Ok(sqlx::query!(
        "DELETE FROM two_factor_codes WHERE code_hash = ? AND user_id = ?",
        code,
        user
    )
    .execute(&mut *crate::turn(pool).await?)
    .await?
    .rows_affected()
        == 1)
}

pub async fn codes_left(pool: &SqlitePool, user: &str) -> Result<i64, DbError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT COUNT(*) AS "n!: i64" FROM two_factor_codes WHERE user_id = ?"#,
        user
    )
    .fetch_one(pool)
    .await?)
}

/// Replace all recovery codes. `false` when two-step sign-in is off.
pub async fn replace_codes(
    pool: &SqlitePool,
    asked: Asked<'_>,
    user: &str,
    codes: &[[u8; 32]],
) -> Result<bool, DbError> {
    let mut tx = asked.begin(pool).await?;
    let on = sqlx::query_scalar!(
        r#"SELECT 1 AS "one!: i64" FROM two_factor
           WHERE user_id = ? AND enabled_at IS NOT NULL"#,
        user
    )
    .fetch_optional(&mut *tx)
    .await?
    .is_some();
    if on {
        insert_codes(&mut tx, user, codes).await?;
        tx.commit().await?;
    }
    Ok(on)
}

pub async fn remove(pool: &SqlitePool, asked: Asked<'_>, user: &str) -> Result<(), DbError> {
    let mut tx = asked.begin(pool).await?;
    sqlx::query!("DELETE FROM two_factor WHERE user_id = ?", user)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

/// How one account signs in, for the team list.
#[derive(Debug, Clone)]
pub struct Methods {
    pub user_id: String,
    pub email: Option<String>,
    pub two_factor: bool,
    pub passkeys: i64,
}

pub async fn methods(pool: &SqlitePool) -> Result<Vec<Methods>, DbError> {
    Ok(sqlx::query_as!(
        Methods,
        r#"SELECT u.id AS "user_id!", u.email AS "email?",
                  EXISTS (SELECT 1 FROM two_factor t
                          WHERE t.user_id = u.id AND t.enabled_at IS NOT NULL)
                      AS "two_factor!: bool",
                  (SELECT COUNT(*) FROM passkeys k WHERE k.user_id = u.id)
                      AS "passkeys!: i64"
           FROM users u"#
    )
    .fetch_all(pool)
    .await?)
}

/// Whether `policy`, as stored, covers `role`.
pub(crate) fn covers(policy: Option<&str>, role: Role) -> bool {
    policy.is_some_and(|p| p.split(',').any(|r| r == role_str(role)))
}

/// Roles that need two-step sign-in. [`Role::Custom`] stands for all roles of
/// the site's own.
pub async fn required_roles(pool: &SqlitePool) -> Result<Vec<Role>, DbError> {
    let stored = crate::meta::get(pool, POLICY_KEY).await?;
    Ok(Role::ALL
        .into_iter()
        .chain([Role::Custom])
        .filter(|r| covers(stored.as_deref(), *r))
        .collect())
}

pub async fn set_required_roles(
    pool: &SqlitePool,
    asked: Asked<'_>,
    roles: &[Role],
) -> Result<(), DbError> {
    let mut tx = asked.begin(pool).await?;
    let text = roles
        .iter()
        .map(|r| role_str(*r))
        .collect::<Vec<_>>()
        .join(",");
    crate::meta::set(&mut *tx, POLICY_KEY, (!roles.is_empty()).then_some(&text)).await?;
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connections::Apps;
    use crate::sessions;
    use crate::users::{create_password_owner_if_empty, NewPasswordAccount};

    async fn pool_with_user() -> SqlitePool {
        let pool = crate::test_pool().await;
        let ann = NewPasswordAccount {
            id: "u1",
            name: "Ann",
            email: "ann@example.com",
            role: Role::Owner,
            password_hash: "h",
            recovery_hash: &[1; 32],
            now: 1,
        };
        create_password_owner_if_empty(&pool, &ann, None)
            .await
            .unwrap();
        pool
    }

    #[tokio::test]
    async fn enrolment_is_confirmed_once_and_marks_the_session() {
        let pool = pool_with_user().await;
        for token in [[1u8; 32], [2u8; 32]] {
            sessions::create(&pool, &token, "u1", 0, 1000)
                .await
                .unwrap();
        }
        assert!(begin(&pool, Asked::Here, "u1", &[1; 12], &[0; 40], 1)
            .await
            .unwrap());
        assert!(begin(&pool, Asked::Here, "u1", &[2; 12], &[0; 40], 2)
            .await
            .unwrap());
        assert!(!use_step(&pool, "u1", 9).await.unwrap(), "not enabled yet");
        let codes = [[7u8; 32], [8u8; 32]];
        // The first secret was replaced, so it cannot be confirmed any more.
        assert!(!enable(
            &pool,
            Asked::Here,
            "u1",
            &[1; 12],
            &[1; 32],
            5,
            &codes,
            Apps::Stay,
            3
        )
        .await
        .unwrap());
        assert!(enable(
            &pool,
            Asked::Here,
            "u1",
            &[2; 12],
            &[1; 32],
            5,
            &codes,
            Apps::Stay,
            3
        )
        .await
        .unwrap());
        assert!(!begin(&pool, Asked::Here, "u1", &[3; 12], &[0; 40], 4)
            .await
            .unwrap());

        set_required_roles(&pool, Asked::Here, &[Role::Owner])
            .await
            .unwrap();
        let me = sessions::lookup(&pool, &[1; 32], 5).await.unwrap().unwrap();
        assert!(me.strong && !me.needs_two_factor);
        assert!(sessions::lookup(&pool, &[2; 32], 5)
            .await
            .unwrap()
            .is_none());

        assert!(!use_step(&pool, "u1", 5).await.unwrap(), "replay");
        assert!(use_step(&pool, "u1", 6).await.unwrap());
        assert!(!use_step(&pool, "u1", 5).await.unwrap(), "older than used");
        assert!(use_code(&pool, "u1", &[7; 32]).await.unwrap());
        assert!(!use_code(&pool, "u1", &[7; 32]).await.unwrap());
        assert_eq!(codes_left(&pool, "u1").await.unwrap(), 1);
        assert!(replace_codes(&pool, Asked::Here, "u1", &[[9; 32]])
            .await
            .unwrap());
        assert!(!use_code(&pool, "u1", &[8; 32]).await.unwrap());

        remove(&pool, Asked::Here, "u1").await.unwrap();
        assert_eq!(codes_left(&pool, "u1").await.unwrap(), 0);
        assert!(!replace_codes(&pool, Asked::Here, "u1", &codes)
            .await
            .unwrap());
    }

    #[tokio::test]
    async fn the_policy_applies_to_weak_sessions_of_its_roles() {
        let pool = pool_with_user().await;
        sessions::create(&pool, &[1; 32], "u1", 0, 1000)
            .await
            .unwrap();
        let needs = || async {
            let me = sessions::lookup(&pool, &[1; 32], 5).await.unwrap().unwrap();
            me.needs_two_factor
        };
        assert!(!needs().await);
        set_required_roles(&pool, Asked::Here, &[Role::Editor])
            .await
            .unwrap();
        assert!(!needs().await);
        set_required_roles(&pool, Asked::Here, &[Role::Owner, Role::Editor])
            .await
            .unwrap();
        assert!(needs().await);
        assert_eq!(
            required_roles(&pool).await.unwrap(),
            [Role::Owner, Role::Editor]
        );
        set_required_roles(&pool, Asked::Here, &[]).await.unwrap();
        assert!(!needs().await);
        assert!(required_roles(&pool).await.unwrap().is_empty());
    }
}
