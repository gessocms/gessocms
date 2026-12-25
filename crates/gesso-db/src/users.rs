//! Users, passkeys and invites.
//!
//! Anything that must not race (first-run setup, invite redemption, the
//! last-owner rule) runs inside a `BEGIN IMMEDIATE` transaction, so SQLite's
//! single writer serializes it.

use crate::sessions::Asked;
use crate::{audit, begin_immediate, passwords, sso, DbError};
use gesso_core::roles::{Access, Role};
use sqlx::{SqliteConnection, SqliteExecutor, SqlitePool};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    pub id: String,
    pub name: String,
    pub role: Role,
    /// An editor who may change the design.
    pub design: bool,
    pub created_at: i64,
}

impl User {
    pub fn access(&self) -> Access {
        Access {
            role: self.role,
            design: self.design,
        }
    }
}

/// A stored passkey. `public_key` is a SEC1 uncompressed P-256 point, or an
/// `RSAPublicKey` in DER.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Passkey {
    pub credential_id: String,
    pub user_id: String,
    pub public_key: Vec<u8>,
    pub sign_count: u32,
}

pub fn role_str(role: Role) -> &'static str {
    role.as_str()
}

pub fn parse_role(s: &str) -> Option<Role> {
    Role::parse(s)
}

fn role_from_db(s: &str) -> Result<Role, DbError> {
    parse_role(s).ok_or(DbError::NotAnObject("role"))
}

fn sign_count_from_db(n: i64) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// Who did it and from where, for the audit log.
#[derive(Debug, Clone, Copy, Default)]
pub struct Audit<'a> {
    pub actor: Option<&'a str>,
    pub ip: Option<&'a str>,
}

pub async fn count(pool: &SqlitePool) -> Result<i64, DbError> {
    let row = sqlx::query!(r#"SELECT COUNT(*) AS "n!: i64" FROM users"#)
        .fetch_one(pool)
        .await?;
    Ok(row.n)
}

pub async fn get(db: impl SqliteExecutor<'_>, id: &str) -> Result<Option<User>, DbError> {
    let row = sqlx::query!(
        r#"SELECT id AS "id!", name AS "name!", role AS "role!",
                  may_design AS "design!: bool", created_at AS "created_at!"
           FROM users WHERE id = ?"#,
        id
    )
    .fetch_optional(db)
    .await?;
    row.map(|r| {
        Ok(User {
            id: r.id,
            name: r.name,
            role: role_from_db(&r.role)?,
            design: r.design,
            created_at: r.created_at,
        })
    })
    .transpose()
}

/// What others see this person as.
pub async fn shown_name_in(
    conn: &mut SqliteConnection,
    id: &str,
) -> Result<Option<String>, DbError> {
    Ok(
        sqlx::query_scalar("SELECT coalesce(display_name, name) FROM users WHERE id = ?")
            .bind(id)
            .fetch_optional(conn)
            .await?,
    )
}

pub async fn list(pool: &SqlitePool) -> Result<Vec<User>, DbError> {
    let rows = sqlx::query!(
        r#"SELECT id AS "id!", name AS "name!", role AS "role!",
                  may_design AS "design!: bool", created_at AS "created_at!"
           FROM users ORDER BY created_at ASC, id ASC"#
    )
    .fetch_all(pool)
    .await?;
    rows.into_iter()
        .map(|r| {
            Ok(User {
                id: r.id,
                name: r.name,
                role: role_from_db(&r.role)?,
                design: r.design,
                created_at: r.created_at,
            })
        })
        .collect()
}

/// New user and first passkey, as the ceremony produced them.
pub struct NewAccount<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub role: Role,
    pub credential_id: &'a str,
    pub public_key: &'a [u8],
    pub sign_count: u32,
    pub now: i64,
}

async fn insert_account(tx: &mut crate::Tx, a: &NewAccount<'_>) -> Result<(), DbError> {
    let role = role_str(a.role);
    sqlx::query!(
        "INSERT INTO users (id, name, role, created_at) VALUES (?, ?, ?, ?)",
        a.id,
        a.name,
        role,
        a.now
    )
    .execute(&mut **tx)
    .await?;
    let sign_count = i64::from(a.sign_count);
    sqlx::query!(
        "INSERT INTO passkeys (credential_id, user_id, public_key, sign_count, created_at)
         VALUES (?, ?, ?, ?, ?)",
        a.credential_id,
        a.id,
        a.public_key,
        sign_count,
        a.now
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// First-run setup: create the owner only while zero users exist.
///
/// Returns [`DbError::Conflict`] if any user exists. The count and the insert
/// share one immediate transaction, so concurrent setups cannot both win.
pub async fn create_owner_if_empty(
    pool: &SqlitePool,
    account: &NewAccount<'_>,
    ip: Option<&str>,
) -> Result<(), DbError> {
    let mut tx = begin_immediate(pool).await?;
    let existing = sqlx::query!(r#"SELECT COUNT(*) AS "n!: i64" FROM users"#)
        .fetch_one(&mut *tx)
        .await?;
    if existing.n > 0 {
        return Err(DbError::Conflict);
    }
    insert_account(&mut tx, account).await?;
    audit::record(
        &mut *tx,
        "setup",
        Some(account.id),
        Some(account.id),
        ip,
        None,
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

/// New user with a password and no passkey. Email is the sign-in identifier.
pub struct NewPasswordAccount<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub email: &'a str,
    pub role: Role,
    pub password_hash: &'a str,
    pub recovery_hash: &'a [u8],
    pub now: i64,
}

async fn insert_password_account(
    tx: &mut crate::Tx,
    a: &NewPasswordAccount<'_>,
) -> Result<(), DbError> {
    let role = role_str(a.role);
    sqlx::query!(
        "INSERT INTO users (id, name, email, role, created_at) VALUES (?, ?, ?, ?, ?)",
        a.id,
        a.name,
        a.email,
        role,
        a.now
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query!(
        "INSERT INTO passwords (user_id, password_hash, recovery_hash) VALUES (?, ?, ?)",
        a.id,
        a.password_hash,
        a.recovery_hash
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// First-run setup with email and password. Same empty-DB race as passkey setup.
pub async fn create_password_owner_if_empty(
    pool: &SqlitePool,
    account: &NewPasswordAccount<'_>,
    ip: Option<&str>,
) -> Result<(), DbError> {
    let mut tx = begin_immediate(pool).await?;
    let existing = sqlx::query!(r#"SELECT COUNT(*) AS "n!: i64" FROM users"#)
        .fetch_one(&mut *tx)
        .await?;
    if existing.n > 0 {
        return Err(DbError::Conflict);
    }
    insert_password_account(&mut tx, account).await?;
    audit::record(
        &mut *tx,
        "setup",
        Some(account.id),
        Some(account.id),
        ip,
        None,
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Redeem an invite: mark it used (once) and create the account with the
/// invite's role. `token_hash` is the SHA-256 of the invite token.
pub async fn create_from_invite(
    pool: &SqlitePool,
    token_hash: &[u8],
    mut account: NewAccount<'_>,
    ip: Option<&str>,
) -> Result<User, DbError> {
    let mut tx = begin_immediate(pool).await?;
    let row = sqlx::query!(
        r#"UPDATE invites SET used_at = ?
           WHERE token_hash = ? AND used_at IS NULL AND expires_at > ?
           RETURNING role AS "role!", may_design AS "design!: bool", created_by"#,
        account.now,
        token_hash,
        account.now
    )
    .fetch_optional(&mut *tx)
    .await?;
    let Some(row) = row else {
        return Err(DbError::NotFound);
    };
    account.role = role_from_db(&row.role)?;
    insert_account(&mut tx, &account).await?;
    let id = account.id;
    sqlx::query!(
        "UPDATE users SET may_design = ? WHERE id = ?",
        row.design,
        id
    )
    .execute(&mut *tx)
    .await?;
    audit::record(
        &mut *tx,
        "invite_redeemed",
        Some(account.id),
        Some(account.id),
        ip,
        Some(role_str(account.role)),
    )
    .await?;
    tx.commit().await?;
    Ok(User {
        id: account.id.to_owned(),
        name: account.name.to_owned(),
        role: account.role,
        design: row.design,
        created_at: account.now,
    })
}

/// Redeem an invite into an email/password account (no passkey).
pub async fn create_from_invite_with_password(
    pool: &SqlitePool,
    token_hash: &[u8],
    mut account: NewPasswordAccount<'_>,
    ip: Option<&str>,
) -> Result<User, DbError> {
    let mut tx = begin_immediate(pool).await?;
    let row = sqlx::query!(
        r#"UPDATE invites SET used_at = ?
           WHERE token_hash = ? AND used_at IS NULL AND expires_at > ?
           RETURNING role AS "role!", may_design AS "design!: bool", created_by"#,
        account.now,
        token_hash,
        account.now
    )
    .fetch_optional(&mut *tx)
    .await?;
    let Some(row) = row else {
        return Err(DbError::NotFound);
    };
    account.role = role_from_db(&row.role)?;
    insert_password_account(&mut tx, &account).await?;
    let id = account.id;
    sqlx::query!(
        "UPDATE users SET may_design = ? WHERE id = ?",
        row.design,
        id
    )
    .execute(&mut *tx)
    .await?;
    audit::record(
        &mut *tx,
        "invite_redeemed",
        Some(account.id),
        Some(account.id),
        ip,
        Some(role_str(account.role)),
    )
    .await?;
    tx.commit().await?;
    Ok(User {
        id: account.id.to_owned(),
        name: account.name.to_owned(),
        role: account.role,
        design: row.design,
        created_at: account.now,
    })
}

#[allow(clippy::too_many_arguments)]
pub async fn create_invite(
    pool: &SqlitePool,
    asked: Asked<'_>,
    token_hash: &[u8],
    access: Access,
    created_by: &str,
    now: i64,
    expires_at: i64,
    ip: Option<&str>,
) -> Result<(), DbError> {
    let mut tx = asked.begin(pool).await?;
    let role_s = role_str(access.role);
    sqlx::query!(
        "INSERT INTO invites (token_hash, role, may_design, created_by, created_at, expires_at)
         VALUES (?, ?, ?, ?, ?, ?)",
        token_hash,
        role_s,
        access.design,
        created_by,
        now,
        expires_at
    )
    .execute(&mut *tx)
    .await?;
    audit::record(
        &mut *tx,
        "invite_created",
        Some(created_by),
        None,
        ip,
        Some(role_s),
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

/// What an invitation says to whoever holds it, before there is an account.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Invitation {
    pub role: String,
    pub may_design: bool,
    /// Who sent it. `None` when nobody by that name is left.
    pub sender: Option<String>,
    pub site: Option<String>,
}

/// The unused, unexpired invite with this hash.
pub async fn invitation(
    pool: &SqlitePool,
    token_hash: &[u8],
    now: i64,
) -> Result<Option<Invitation>, DbError> {
    let found = sqlx::query_as(
        "SELECT i.role, i.may_design, coalesce(u.display_name, u.name) AS sender,
                (SELECT name FROM sites ORDER BY created_at, id LIMIT 1) AS site
         FROM invites i LEFT JOIN users u ON u.id = i.created_by
         WHERE i.token_hash = ? AND i.used_at IS NULL AND i.expires_at > ?",
    )
    .bind(token_hash)
    .bind(now)
    .fetch_optional(pool)
    .await?;
    Ok(found)
}

/// Whether an unused, unexpired invite exists.
pub async fn invite_is_valid(
    pool: &SqlitePool,
    token_hash: &[u8],
    now: i64,
) -> Result<bool, DbError> {
    let row = sqlx::query!(
        r#"SELECT COUNT(*) AS "n!: i64" FROM invites
           WHERE token_hash = ? AND used_at IS NULL AND expires_at > ?"#,
        token_hash,
        now
    )
    .fetch_one(pool)
    .await?;
    Ok(row.n > 0)
}

async fn owner_count(tx: &mut crate::Tx) -> Result<i64, DbError> {
    let row = sqlx::query!(r#"SELECT COUNT(*) AS "n!: i64" FROM users WHERE role = 'owner'"#)
        .fetch_one(&mut **tx)
        .await?;
    Ok(row.n)
}

/// End the invitations and reset links somebody made. Called when they stop
/// being an owner, so that they cannot come back through one of these.
pub(crate) async fn end_links_by(tx: &mut crate::Tx, user_id: &str) -> Result<(), DbError> {
    sqlx::query!(
        "DELETE FROM invites WHERE created_by = ? AND used_at IS NULL",
        user_id
    )
    .execute(&mut **tx)
    .await?;
    crate::support::end_by(tx, user_id).await?;
    passwords::end_resets_by(tx, user_id).await
}

/// Change a role, and whether an editor may change the design; without
/// `design` that stays as it is. Refuses to demote the last owner
/// ([`DbError::LastOwner`]).
pub async fn set_role(
    pool: &SqlitePool,
    asked: Asked<'_>,
    id: &str,
    role: Role,
    design: Option<bool>,
    by: Audit<'_>,
) -> Result<(), DbError> {
    let mut tx = asked.begin(pool).await?;
    if crate::support::is_visitor(&mut *tx, id).await? {
        return Err(DbError::NotFound);
    }
    let current = sqlx::query!(
        r#"SELECT role AS "role!", may_design AS "design!: bool" FROM users WHERE id = ?"#,
        id
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(DbError::NotFound)?;
    let was = current.design;
    let only_design = design.is_some();
    let design = design.unwrap_or(was);
    let current = role_from_db(&current.role)?;
    if current == Role::Owner && role != Role::Owner && owner_count(&mut tx).await? <= 1 {
        return Err(DbError::LastOwner);
    }
    let ways = sso::ways_in(&mut tx).await?;
    if current == Role::Owner && role != Role::Owner {
        end_links_by(&mut tx, id).await?;
        sso::end_exemption(&mut tx, id).await?;
    }
    let role_s = role_str(role);
    crate::schedules::end_of(&mut tx, id, Some(role)).await?;
    sqlx::query!(
        "UPDATE users SET role = ?, may_design = ? WHERE id = ?",
        role_s,
        design,
        id
    )
    .execute(&mut *tx)
    .await?;
    // Given by hand from now on, unless only the switch for the design was
    // moved. A group they are in still decides at the next sign-in with the
    // provider.
    if current != role || !only_design {
        sqlx::query("UPDATE sso_identities SET by_group = 0 WHERE user_id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    sso::keep_a_way_in(&mut tx, ways).await?;
    let yes = |on: bool| if on { "yes" } else { "no" };
    let detail = audit::changes(&[
        ("role", role_str(current), role_s),
        ("may change the design", yes(was), yes(design)),
    ]);
    audit::record(
        &mut *tx,
        "role_changed",
        by.actor,
        Some(id),
        by.ip,
        Some(&detail),
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Remove a user (passkeys and sessions cascade). Refuses the last owner.
/// Open invitations and reset links end, whoever made them: a link says nothing
/// about who has it, and the person who goes could be one of them.
pub async fn remove(
    pool: &SqlitePool,
    asked: Asked<'_>,
    id: &str,
    by: Audit<'_>,
) -> Result<(), DbError> {
    let mut tx = asked.begin(pool).await?;
    if crate::support::is_visitor(&mut *tx, id).await? {
        return Err(DbError::NotFound);
    }
    let current = sqlx::query!(r#"SELECT role AS "role!" FROM users WHERE id = ?"#, id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(DbError::NotFound)?;
    if role_from_db(&current.role)? == Role::Owner && owner_count(&mut tx).await? <= 1 {
        return Err(DbError::LastOwner);
    }
    let ways = sso::ways_in(&mut tx).await?;
    let now = crate::now_ms();
    let mut ended = Vec::new();
    for (what, delete) in [
        (
            "open invitation",
            "DELETE FROM invites WHERE used_at IS NULL AND expires_at > ?",
        ),
        (
            "open reset link",
            "DELETE FROM password_resets WHERE expires_at > ?",
        ),
    ] {
        let done = sqlx::query(delete).bind(now).execute(&mut *tx).await?;
        match done.rows_affected() {
            0 => {}
            1 => ended.push(format!("one {what} ended")),
            n => ended.push(format!("{n} {what}s ended")),
        }
    }
    end_links_by(&mut tx, id).await?;
    let detail = Some(ended.join(", ")).filter(|ended| !ended.is_empty());
    // Before the delete, so the row keeps the name.
    let detail = detail.as_deref();
    audit::record(&mut *tx, "user_removed", by.actor, Some(id), by.ip, detail).await?;
    sso::keep_out(&mut tx, id, now).await?;
    crate::schedules::end_of(&mut tx, id, None).await?;
    sqlx::query!("DELETE FROM users WHERE id = ?", id)
        .execute(&mut *tx)
        .await?;
    sso::keep_a_way_in(&mut tx, ways).await?;
    tx.commit().await?;
    Ok(())
}

pub async fn passkey(pool: &SqlitePool, credential_id: &str) -> Result<Option<Passkey>, DbError> {
    let row = sqlx::query!(
        r#"SELECT credential_id AS "credential_id!", user_id AS "user_id!",
                  public_key AS "public_key!", sign_count AS "sign_count!"
           FROM passkeys WHERE credential_id = ?"#,
        credential_id
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|r| Passkey {
        credential_id: r.credential_id,
        user_id: r.user_id,
        public_key: r.public_key,
        sign_count: sign_count_from_db(r.sign_count),
    }))
}

/// Compare-and-set the signature counter. Returns `false` if another request
/// already moved it (a concurrent replay of the same assertion loses).
pub async fn advance_sign_count(
    pool: &SqlitePool,
    credential_id: &str,
    old: u32,
    new: u32,
    now: i64,
) -> Result<bool, DbError> {
    let old = i64::from(old);
    let new = i64::from(new);
    let res = sqlx::query!(
        "UPDATE passkeys SET sign_count = ?, last_used_at = ?
         WHERE credential_id = ? AND sign_count = ?",
        new,
        now,
        credential_id,
        old
    )
    .execute(&mut *crate::turn(pool).await?)
    .await?;
    Ok(res.rows_affected() == 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_pool;

    fn plain(role: Role) -> Access {
        Access {
            role,
            design: false,
        }
    }

    fn account<'a>(id: &'a str, name: &'a str, cred: &'a str) -> NewAccount<'a> {
        NewAccount {
            id,
            name,
            role: Role::Owner,
            credential_id: cred,
            public_key: &[4u8; 65],
            sign_count: 0,
            now: 1000,
        }
    }

    #[tokio::test]
    async fn setup_only_while_empty() {
        let pool = test_pool().await;
        create_owner_if_empty(&pool, &account("u1", "Ann", "c1"), None)
            .await
            .unwrap();
        let err = create_owner_if_empty(&pool, &account("u2", "Bob", "c2"), None)
            .await
            .unwrap_err();
        assert!(matches!(err, DbError::Conflict));
        assert_eq!(count(&pool).await.unwrap(), 1);
        assert_eq!(get(&pool, "u1").await.unwrap().unwrap().role, Role::Owner);
    }

    #[tokio::test]
    async fn password_owner_setup_is_single_use() {
        let pool = test_pool().await;
        let recovery = [3u8; 32];
        let a = NewPasswordAccount {
            id: "u1",
            name: "Ann",
            email: "ann@example.test",
            role: Role::Owner,
            password_hash: "hash",
            recovery_hash: &recovery,
            now: 1000,
        };
        create_password_owner_if_empty(&pool, &a, None)
            .await
            .unwrap();
        let err = create_password_owner_if_empty(&pool, &a, None)
            .await
            .unwrap_err();
        assert!(matches!(err, DbError::Conflict));
        assert_eq!(count(&pool).await.unwrap(), 1);
        assert_eq!(
            crate::passwords::lookup(&pool, "ann@example.test")
                .await
                .unwrap()
                .unwrap()
                .0,
            "u1"
        );
    }

    #[tokio::test]
    async fn concurrent_setups_create_one_owner() {
        let path =
            std::env::temp_dir().join(format!("gesso-setup-{}.db", gesso_core::content::new_id()));
        let url = format!("sqlite://{}", path.display());
        let pool = crate::connect(&url).await.unwrap();
        let mut tasks = Vec::new();
        for i in 0..8 {
            let pool = pool.clone();
            tasks.push(tokio::spawn(async move {
                let id = format!("u{i}");
                let name = format!("n{i}");
                let cred = format!("c{i}");
                create_owner_if_empty(&pool, &account(&id, &name, &cred), None).await
            }));
        }
        let mut ok = 0;
        for t in tasks {
            if t.await.unwrap().is_ok() {
                ok += 1;
            }
        }
        assert_eq!(ok, 1);
        assert_eq!(count(&pool).await.unwrap(), 1);
        drop(pool);
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
        }
    }

    #[tokio::test]
    async fn last_owner_cannot_be_demoted_or_removed() {
        let pool = test_pool().await;
        create_owner_if_empty(&pool, &account("u1", "Ann", "c1"), None)
            .await
            .unwrap();
        let by = Audit::default();
        assert!(matches!(
            set_role(&pool, Asked::Here, "u1", Role::Editor, None, by).await,
            Err(DbError::LastOwner)
        ));
        assert!(matches!(
            remove(&pool, Asked::Here, "u1", by).await,
            Err(DbError::LastOwner)
        ));
        // A second owner makes the first removable.
        let mut second = account("u2", "Bob", "c2");
        second.role = Role::Owner;
        let mut tx = begin_immediate(&pool).await.unwrap();
        insert_account(&mut tx, &second).await.unwrap();
        tx.commit().await.unwrap();
        set_role(&pool, Asked::Here, "u1", Role::Viewer, None, by)
            .await
            .unwrap();
        assert_eq!(get(&pool, "u1").await.unwrap().unwrap().role, Role::Viewer);
        assert!(matches!(
            remove(&pool, Asked::Here, "u2", by).await,
            Err(DbError::LastOwner)
        ));
    }

    #[tokio::test]
    async fn invites_are_single_use_and_expire() {
        let pool = test_pool().await;
        create_owner_if_empty(&pool, &account("u1", "Ann", "c1"), None)
            .await
            .unwrap();
        let hash = [7u8; 32];
        let viewer = plain(Role::Viewer);
        create_invite(&pool, Asked::Here, &hash, viewer, "u1", 1000, 5000, None)
            .await
            .unwrap();
        assert!(invite_is_valid(&pool, &hash, 2000).await.unwrap());
        assert!(!invite_is_valid(&pool, &hash, 6000).await.unwrap());
        let mut a = account("u2", "Bob", "c2");
        a.now = 6000;
        assert!(matches!(
            create_from_invite(&pool, &hash, a, None).await,
            Err(DbError::NotFound)
        ));
        let mut a = account("u2", "Bob", "c2");
        a.now = 2000;
        let user = create_from_invite(&pool, &hash, a, None).await.unwrap();
        assert_eq!(user.role, Role::Viewer);
        let mut a = account("u3", "Cy", "c3");
        a.now = 2000;
        assert!(matches!(
            create_from_invite(&pool, &hash, a, None).await,
            Err(DbError::NotFound)
        ));
    }

    #[tokio::test]
    async fn invites_die_with_their_owner() {
        let pool = test_pool().await;
        create_owner_if_empty(&pool, &account("u1", "Ann", "c1"), None)
            .await
            .unwrap();
        let mut tx = begin_immediate(&pool).await.unwrap();
        insert_account(&mut tx, &account("u2", "Bob", "c2"))
            .await
            .unwrap();
        tx.commit().await.unwrap();
        let demoted = [8u8; 32];
        let removed = [9u8; 32];
        let owner = plain(Role::Owner);
        create_invite(&pool, Asked::Here, &demoted, owner, "u1", 1000, 5000, None)
            .await
            .unwrap();
        create_invite(&pool, Asked::Here, &removed, owner, "u2", 1000, 5000, None)
            .await
            .unwrap();
        let by = Audit::default();
        set_role(&pool, Asked::Here, "u1", Role::Viewer, None, by)
            .await
            .unwrap();
        // Promote u1 back so u2 is not the last owner, then remove u2.
        set_role(&pool, Asked::Here, "u1", Role::Owner, None, by)
            .await
            .unwrap();
        remove(&pool, Asked::Here, "u2", by).await.unwrap();
        for (hash, id) in [(demoted, "u3"), (removed, "u4")] {
            assert!(!invite_is_valid(&pool, &hash, 2000).await.unwrap());
            let mut a = account(id, "Eve", id);
            a.now = 2000;
            assert!(matches!(
                create_from_invite(&pool, &hash, a, None).await,
                Err(DbError::NotFound)
            ));
        }
    }

    #[tokio::test]
    async fn sign_count_is_compare_and_set() {
        let pool = test_pool().await;
        create_owner_if_empty(&pool, &account("u1", "Ann", "c1"), None)
            .await
            .unwrap();
        assert!(advance_sign_count(&pool, "c1", 0, 5, 10).await.unwrap());
        assert!(!advance_sign_count(&pool, "c1", 0, 6, 10).await.unwrap());
        assert_eq!(passkey(&pool, "c1").await.unwrap().unwrap().sign_count, 5);
    }
}
