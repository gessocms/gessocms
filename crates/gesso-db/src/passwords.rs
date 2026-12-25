//! Optional password credentials. Never pass plaintext secrets into these functions.
use crate::sessions::Asked;
use crate::users::Audit;
use crate::{audit, DbError};
use sqlx::{SqliteConnection, SqlitePool};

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

/// A session to start after a password was verified.
pub struct NewSession<'a> {
    pub token: &'a [u8],
    pub device: &'a str,
    /// A second step was verified too.
    pub strong: bool,
    pub now: i64,
    pub expires: i64,
}

/// Recheck the hash in the same statement that issues the session. A reset
/// racing a successful verification must never leave an old password usable.
/// The same goes for two-step sign-in: if it is on, a session without the
/// second step is refused here, whatever the caller checked before. And for
/// an account that may only come in through the identity provider.
pub async fn issue(
    pool: &SqlitePool,
    id: &str,
    hash: &str,
    session: NewSession<'_>,
) -> Result<bool, DbError> {
    let result = sqlx::query!(
        "INSERT INTO sessions (token_hash,user_id,created_at,expires_at,device,strong)
        SELECT ?,user_id,?,?,?,? FROM passwords p WHERE user_id=? AND password_hash=?
        AND (? OR NOT EXISTS (SELECT 1 FROM two_factor t
            WHERE t.user_id=p.user_id AND t.enabled_at IS NOT NULL))
        AND (NOT EXISTS (SELECT 1 FROM sso WHERE required=1)
            OR EXISTS (SELECT 1 FROM sso_exempt e WHERE e.user_id=p.user_id))",
        session.token,
        session.now,
        session.expires,
        session.device,
        session.strong,
        id,
        hash,
        session.strong
    )
    .execute(&mut *crate::turn(pool).await?)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// Set or remove a password after a fresh passkey assertion or the current
/// password. It is only removed while there is a passkey. Only the requesting session stays, and a reset link made before
/// stops working: whoever holds one must not be able to undo this.
pub async fn configure(
    pool: &SqlitePool,
    asked: Asked<'_>,
    id: &str,
    current: &[u8],
    credentials: Option<(&str, &[u8])>,
    apps: crate::connections::Apps<'_>,
) -> Result<bool, DbError> {
    let mut tx = asked.begin(pool).await?;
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
    if credentials.is_none() {
        let keys = sqlx::query_scalar!(
            r#"SELECT COUNT(*) AS "n!: i64" FROM passkeys WHERE user_id=?"#,
            id
        );
        if keys.fetch_one(&mut *tx).await? == 0 {
            return Ok(false);
        }
    }
    sqlx::query!("DELETE FROM passwords WHERE user_id=?", id)
        .execute(&mut *tx)
        .await?;
    sqlx::query!("DELETE FROM password_resets WHERE user_id = ?", id)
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
    apps.apply_in(&mut tx, id).await?;
    tx.commit().await?;
    Ok(true)
}

/// Create a one-time key for choosing a new password. It replaces an earlier
/// one for the same account, and ends when its maker is no owner any more.
pub async fn create_reset(
    pool: &SqlitePool,
    asked: Asked<'_>,
    user: &str,
    token: &[u8],
    remove_two_factor: bool,
    now: i64,
    expires: i64,
) -> Result<(), DbError> {
    let mut tx = asked.begin(pool).await?;
    if crate::support::is_visitor(&mut *tx, user).await? {
        return Err(DbError::NotFound);
    }
    let maker = match asked {
        Asked::By(owner) => Some(owner.user_id.as_str()),
        Asked::Here => None,
    };
    // It opens the account, so it is worth what the account may do.
    if let Some(rights) = crate::own_roles::rights_in(&mut tx, user).await? {
        asked.may_give(&rights)?;
    }
    sqlx::query!(
        "INSERT INTO password_resets
             (token_hash, user_id, remove_two_factor, created_at, expires_at, created_by)
         VALUES (?, ?, ?, ?, ?, ?)
         ON CONFLICT (user_id) DO UPDATE
         SET token_hash = excluded.token_hash, created_at = excluded.created_at,
             remove_two_factor = excluded.remove_two_factor, expires_at = excluded.expires_at,
             created_by = excluded.created_by",
        token,
        user,
        remove_two_factor,
        now,
        expires,
        maker
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// A reset link that works, for the owners.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct OpenReset {
    /// Whose account it opens.
    pub user_id: String,
    /// Who made it. `None` for `gesso reset-owner`.
    pub maker: Option<String>,
    pub removes_two_factor: bool,
    pub expires_at: i64,
}

pub async fn open_resets(pool: &SqlitePool, now: i64) -> Result<Vec<OpenReset>, DbError> {
    Ok(sqlx::query_as(
        "SELECT r.user_id, COALESCE(u.display_name, u.name) AS maker,
             r.remove_two_factor AS removes_two_factor, r.expires_at
         FROM password_resets r LEFT JOIN users u ON u.id = r.created_by
         WHERE r.expires_at > ?",
    )
    .bind(now)
    .fetch_all(pool)
    .await?)
}

/// Take the reset link of an account back. `false` when there is none.
pub async fn end_reset(
    pool: &SqlitePool,
    asked: Asked<'_>,
    user: &str,
    by: Audit<'_>,
) -> Result<bool, DbError> {
    let mut tx = asked.begin(pool).await?;
    let gone = sqlx::query("DELETE FROM password_resets WHERE user_id = ? AND expires_at > ?")
        .bind(user)
        .bind(crate::now_ms())
        .execute(&mut *tx)
        .await?
        .rows_affected()
        > 0;
    if gone {
        audit::record(
            &mut *tx,
            "reset_link_ended",
            by.actor,
            Some(user),
            by.ip,
            None,
        )
        .await?;
        tx.commit().await?;
    }
    Ok(gone)
}

/// End the reset links somebody made for others.
pub(crate) async fn end_resets_by(conn: &mut SqliteConnection, maker: &str) -> Result<(), DbError> {
    sqlx::query("DELETE FROM password_resets WHERE created_by = ?")
        .bind(maker)
        .execute(conn)
        .await?;
    Ok(())
}

/// Whether [`recover`] would take this key.
pub async fn key_works(pool: &SqlitePool, key: &[u8], now: i64) -> Result<bool, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM passwords WHERE recovery_hash = ?1)
             OR EXISTS (SELECT 1 FROM password_resets WHERE token_hash = ?1 AND expires_at > ?2)
             OR EXISTS (SELECT 1 FROM reset_mails WHERE token_hash = ?1 AND expires_at > ?2)",
    )
    .bind(key)
    .bind(now)
    .fetch_one(pool)
    .await?)
}

/// What opened the way to a new password.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    /// The account's own recovery key.
    Own,
    /// A one-time key somebody made.
    Reset,
    /// A link that was sent to the address of the account.
    Mail,
}

/// What a recovery did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recovered {
    pub user_id: String,
    /// The email address or name that goes with the new password.
    pub sign_in_as: String,
    pub by: Key,
    pub two_factor_removed: bool,
}

/// Set a new password with the account's recovery key or a one-time key, and
/// sign out every session. All these keys stop working; `next` is the new recovery
/// key. An account that only had passkeys gets its first password.
pub async fn recover(
    pool: &SqlitePool,
    key: &[u8],
    password: &str,
    next: &[u8],
    now: i64,
) -> Result<Option<Recovered>, DbError> {
    let mut tx = crate::begin_immediate(pool).await?;
    let own = sqlx::query_scalar!(
        r#"SELECT user_id AS "user_id!" FROM passwords WHERE recovery_hash = ?"#,
        key
    )
    .fetch_optional(&mut *tx)
    .await?;
    let (user_id, by, remove) = match own {
        Some(user) => (user, Key::Own, false),
        None => {
            let reset = sqlx::query!(
                r#"SELECT user_id AS "user_id!", remove_two_factor AS "remove!: bool"
                   FROM password_resets WHERE token_hash = ? AND expires_at > ?"#,
                key,
                now
            )
            .fetch_optional(&mut *tx)
            .await?;
            match reset {
                Some(r) => (r.user_id, Key::Reset, r.remove),
                None => match crate::reset_mails::opens(&mut tx, key, now).await? {
                    Some(user) => (user, Key::Mail, false),
                    None => return Ok(None),
                },
            }
        }
    };
    sqlx::query!(
        "INSERT INTO passwords (user_id, password_hash, recovery_hash) VALUES (?, ?, ?)
         ON CONFLICT (user_id) DO UPDATE
         SET password_hash = excluded.password_hash, recovery_hash = excluded.recovery_hash",
        user_id,
        password,
        next
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!("DELETE FROM password_resets WHERE user_id = ?", user_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query!("DELETE FROM sessions WHERE user_id = ?", user_id)
        .execute(&mut *tx)
        .await?;
    crate::connections::end_all_in(&mut tx, &user_id).await?;
    let two_factor_removed = remove
        && sqlx::query!("DELETE FROM two_factor WHERE user_id = ?", user_id)
            .execute(&mut *tx)
            .await?
            .rows_affected()
            > 0;
    let sign_in_as = sqlx::query_scalar!(
        r#"SELECT COALESCE(email, name) AS "who!: String" FROM users WHERE id = ?"#,
        user_id
    )
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Some(Recovered {
        user_id,
        sign_in_as,
        by,
        two_factor_removed,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connections::Apps;
    use crate::users::{create_owner_if_empty, NewAccount};
    use crate::{sessions, two_factor};
    use gesso_core::roles::Role;

    /// An owner who has a passkey and no password.
    async fn passkey_owner() -> SqlitePool {
        let pool = crate::test_pool().await;
        let ann = NewAccount {
            id: "u1",
            name: "Ann",
            role: Role::Owner,
            credential_id: "c1",
            public_key: &[4u8; 65],
            sign_count: 0,
            now: 1,
        };
        create_owner_if_empty(&pool, &ann, None).await.unwrap();
        pool
    }

    #[tokio::test]
    async fn a_reset_works_once_until_it_expires_and_replaces_the_last_one() {
        let pool = passkey_owner().await;
        sessions::create(&pool, &[9; 32], "u1", 0, 1000)
            .await
            .unwrap();
        create_reset(&pool, Asked::Here, "u1", &[1; 32], false, 10, 100)
            .await
            .unwrap();
        create_reset(&pool, Asked::Here, "u1", &[2; 32], false, 10, 100)
            .await
            .unwrap();
        let try_key = |key: u8, now: i64| {
            let pool = pool.clone();
            async move {
                recover(&pool, &[key; 32], "hash", &[7; 32], now)
                    .await
                    .unwrap()
            }
        };
        assert!(try_key(1, 50).await.is_none(), "replaced");
        assert!(try_key(2, 100).await.is_none(), "expired");
        assert!(!enabled(&pool, "u1").await.unwrap());
        let done = try_key(2, 99).await.unwrap();
        assert_eq!(done.sign_in_as, "Ann");
        assert!(done.by == Key::Reset && !done.two_factor_removed);
        assert!(try_key(2, 99).await.is_none(), "used");
        assert!(enabled(&pool, "u1").await.unwrap());
        assert!(sessions::lookup(&pool, &[9; 32], 50)
            .await
            .unwrap()
            .is_none());
        // The new recovery key works, and an unused reset dies with it.
        create_reset(&pool, Asked::Here, "u1", &[3; 32], false, 10, 1000)
            .await
            .unwrap();
        assert_eq!(try_key(7, 200).await.unwrap().by, Key::Own);
        assert!(try_key(3, 200).await.is_none());
    }

    #[tokio::test]
    async fn two_step_sign_in_survives_a_reset_unless_asked() {
        let pool = passkey_owner().await;
        two_factor::begin(&pool, Asked::Here, "u1", &[1; 12], &[0; 40], 1)
            .await
            .unwrap();
        two_factor::enable(
            &pool,
            Asked::Here,
            "u1",
            &[1; 12],
            &[0; 32],
            1,
            &[],
            Apps::Stay,
            1,
        )
        .await
        .unwrap();
        for (key, remove) in [(1u8, false), (2, true)] {
            create_reset(&pool, Asked::Here, "u1", &[key; 32], remove, 0, 100)
                .await
                .unwrap();
            let done = recover(&pool, &[key; 32], "hash", &[key + 100; 32], 1)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(done.two_factor_removed, remove);
            let session = NewSession {
                token: &[key + 50; 32],
                device: "Browser",
                strong: false,
                now: 1,
                expires: 100,
            };
            assert_eq!(issue(&pool, "u1", "hash", session).await.unwrap(), remove);
        }
    }
}
