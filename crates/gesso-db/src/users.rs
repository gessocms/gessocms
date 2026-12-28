//! Users, passkeys and invites.
//!
//! Anything that must not race (first-run setup, invite redemption, the
//! last-owner rule) runs inside a `BEGIN IMMEDIATE` transaction, so SQLite's
//! single writer serializes it.

use crate::own_roles::{self, rights_columns, Given, OwnRole, Rights, RightsRow};
use crate::sessions::Asked;
use crate::{audit, begin_immediate, passwords, sso, DbError};
use gesso_core::reach::Reach;
use gesso_core::roles::{Access, Role};
use sqlx::{SqliteConnection, SqliteExecutor, SqlitePool};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    pub id: String,
    pub name: String,
    pub role: Role,
    /// An editor who may change the design.
    pub design: bool,
    /// An editor who may read what visitors sent.
    pub messages: bool,
    /// The role, when it is one of the site's own.
    pub own: Option<OwnRole>,
    pub created_at: i64,
}

impl User {
    pub fn rights(&self) -> Rights {
        Rights {
            role: self.role,
            design: self.design,
            messages: self.messages,
            own: self.own.clone(),
        }
    }

    pub fn access(&self) -> Access {
        self.rights().access()
    }

    pub fn reach(&self) -> Reach {
        self.rights().reach()
    }
}

#[derive(sqlx::FromRow)]
struct UserRow {
    id: String,
    name: String,
    created_at: i64,
    #[sqlx(flatten)]
    rights: RightsRow,
}

impl From<UserRow> for User {
    fn from(row: UserRow) -> Self {
        let Rights {
            role,
            design,
            messages,
            own,
        } = row.rights.into();
        Self {
            id: row.id,
            name: row.name,
            role,
            design,
            messages,
            own,
            created_at: row.created_at,
        }
    }
}

macro_rules! users {
    ($rest:literal) => {
        concat!(
            "SELECT u.id, u.name, u.created_at, ",
            rights_columns!(),
            " FROM users u JOIN person_rights r ON r.user_id = u.id ",
            $rest
        )
    };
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
    let row: Option<UserRow> = sqlx::query_as(users!("WHERE u.id = ?"))
        .bind(id)
        .fetch_optional(db)
        .await?;
    Ok(row.map(User::from))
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
    let rows: Vec<UserRow> = sqlx::query_as(users!("ORDER BY u.created_at, u.id"))
        .fetch_all(pool)
        .await?;
    Ok(rows.into_iter().map(User::from).collect())
}

/// Store the role of a person, and where they work.
pub(crate) async fn give_in(
    conn: &mut SqliteConnection,
    id: &str,
    given: &Given,
) -> Result<(), DbError> {
    let (role_id, places) = given.columns()?;
    sqlx::query(
        "UPDATE users SET role = ?, may_design = ?, may_read_messages = ?, role_id = ?, places = ?
         WHERE id = ?",
    )
    .bind(role_str(given.role))
    .bind(given.design)
    .bind(given.messages)
    .bind(role_id)
    .bind(places)
    .bind(id)
    .execute(conn)
    .await?;
    Ok(())
}

/// What an invitation gives.
#[derive(sqlx::FromRow)]
pub(crate) struct GivenRow {
    role: String,
    may_design: bool,
    may_read_messages: bool,
    role_id: Option<String>,
    places: Option<String>,
}

impl TryFrom<GivenRow> for Given {
    type Error = DbError;

    fn try_from(row: GivenRow) -> Result<Self, DbError> {
        Ok(Self {
            role: role_from_db(&row.role)?,
            design: row.may_design,
            messages: row.may_read_messages,
            role_id: row.role_id,
            places: row
                .places
                .as_deref()
                .map(serde_json::from_str)
                .transpose()?,
        })
    }
}

/// Use an invitation up. `None` when it is none, or not any more.
pub(crate) async fn redeem_in(
    conn: &mut SqliteConnection,
    token_hash: &[u8],
    now: i64,
) -> Result<Option<Given>, DbError> {
    let row: Option<GivenRow> = sqlx::query_as(
        "UPDATE invites SET used_at = ?1
         WHERE token_hash = ?2 AND used_at IS NULL AND expires_at > ?1
         RETURNING role, may_design, may_read_messages, role_id, places",
    )
    .bind(now)
    .bind(token_hash)
    .fetch_optional(conn)
    .await?;
    row.map(Given::try_from).transpose()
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

/// Give somebody who came with an invitation what it says.
async fn welcome_in(
    tx: &mut crate::Tx,
    id: &str,
    given: &Given,
    ip: Option<&str>,
) -> Result<(), DbError> {
    give_in(tx, id, given).await?;
    let role = own_roles::name_in(tx, role_str(given.role), given.role_id.as_deref()).await?;
    audit::record(
        &mut **tx,
        "invite_redeemed",
        Some(id),
        Some(id),
        ip,
        Some(&role),
    )
    .await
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
    let Some(given) = redeem_in(&mut tx, token_hash, account.now).await? else {
        return Err(DbError::NotFound);
    };
    // The invitation says the rest.
    account.role = Role::Viewer;
    insert_account(&mut tx, &account).await?;
    welcome_in(&mut tx, account.id, &given, ip).await?;
    let user = get(&mut *tx, account.id).await?.ok_or(DbError::NotFound)?;
    tx.commit().await?;
    Ok(user)
}

/// Redeem an invite into an email/password account (no passkey).
pub async fn create_from_invite_with_password(
    pool: &SqlitePool,
    token_hash: &[u8],
    mut account: NewPasswordAccount<'_>,
    ip: Option<&str>,
) -> Result<User, DbError> {
    let mut tx = begin_immediate(pool).await?;
    let Some(given) = redeem_in(&mut tx, token_hash, account.now).await? else {
        return Err(DbError::NotFound);
    };
    // The invitation says the rest.
    account.role = Role::Viewer;
    insert_password_account(&mut tx, &account).await?;
    welcome_in(&mut tx, account.id, &given, ip).await?;
    let user = get(&mut *tx, account.id).await?.ok_or(DbError::NotFound)?;
    tx.commit().await?;
    Ok(user)
}

#[allow(clippy::too_many_arguments)]
pub async fn create_invite(
    pool: &SqlitePool,
    asked: Asked<'_>,
    token_hash: &[u8],
    given: Given,
    for_whom: Option<&str>,
    created_by: &str,
    now: i64,
    expires_at: i64,
    ip: Option<&str>,
) -> Result<(), DbError> {
    let mut tx = asked.begin(pool).await?;
    let (given, rights) = given.check_in(&mut tx).await?;
    asked.may_give(&rights)?;
    let (role_id, places) = given.columns()?;
    sqlx::query(
        "INSERT INTO invites (token_hash, role, may_design, may_read_messages, role_id, places, for_whom, created_by,
           created_at, expires_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(token_hash)
    .bind(role_str(given.role))
    .bind(given.design)
    .bind(given.messages)
    .bind(role_id)
    .bind(places)
    .bind(for_whom)
    .bind(created_by)
    .bind(now)
    .bind(expires_at)
    .execute(&mut *tx)
    .await?;
    let role = own_roles::name_in(&mut tx, role_str(given.role), role_id).await?;
    let by = Some(created_by);
    audit::record(&mut *tx, "invite_created", by, None, ip, Some(&role)).await?;
    tx.commit().await?;
    Ok(())
}

/// What an invitation says to whoever holds it, before there is an account.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Invitation {
    pub role: String,
    /// What the site calls the role, when it is one of its own.
    pub role_name: Option<String>,
    pub may_design: bool,
    pub may_read_messages: bool,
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
        "SELECT i.role, i.may_design, i.may_read_messages,
                (SELECT name FROM roles r WHERE r.id = i.role_id) AS role_name, coalesce(u.display_name, u.name) AS sender,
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

/// End the invitations and reset links somebody made. Called when they may do
/// less than before, so that they cannot come back through one of these.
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

/// What an owner switches on for one editor. What is left out stays as it is.
#[derive(Debug, Clone, Copy, Default)]
pub struct Switches {
    pub design: Option<bool>,
    pub messages: Option<bool>,
}

/// Change a role, and what is switched on for an editor. Refuses to demote the last owner
/// ([`DbError::LastOwner`]).
pub async fn set_role(
    pool: &SqlitePool,
    asked: Asked<'_>,
    id: &str,
    to: Given,
    switches: Switches,
    by: Audit<'_>,
) -> Result<(), DbError> {
    let mut tx = asked.begin(pool).await?;
    if crate::support::is_visitor(&mut *tx, id).await? {
        return Err(DbError::NotFound);
    }
    let is = get(&mut *tx, id).await?.ok_or(DbError::NotFound)?;
    let was = own_roles::given_in(&mut tx, id).await?;
    let given = Given {
        design: switches.design.unwrap_or(is.design),
        messages: switches.messages.unwrap_or(is.messages),
        ..to
    };
    let (to, rights) = given.check_in(&mut tx).await?;
    // Whoever may not give what somebody has may not take it away either.
    asked.may_give(&is.rights())?;
    asked.may_give(&rights)?;
    let (current, role) = (is.role, to.role);
    if current == Role::Owner && role != Role::Owner && owner_count(&mut tx).await? <= 1 {
        return Err(DbError::LastOwner);
    }
    let ways = sso::ways_in(&mut tx).await?;
    if current == Role::Owner && role != Role::Owner {
        sso::end_exemption(&mut tx, id).await?;
    }
    if !rights.access().may_give(is.access()) {
        end_links_by(&mut tx, id).await?;
    }
    crate::schedules::end_of(&mut tx, id, Some(&rights)).await?;
    give_in(&mut tx, id, &to).await?;
    // A link of somebody who may not give this much would open the account.
    sqlx::query(
        "DELETE FROM password_resets WHERE user_id = ? AND created_by IN
             (SELECT id FROM users WHERE role <> 'owner')",
    )
    .bind(id)
    .execute(&mut *tx)
    .await?;
    // Given by hand from now on, unless only a switch was moved. A group they are in still decides at the next sign-in with the
    // provider.
    let same = (was.role, &was.role_id, &was.places) == (role, &to.role_id, &to.places);
    if !same || (switches.design, switches.messages) == (None, None) {
        sqlx::query("UPDATE sso_identities SET by_group = 0 WHERE user_id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    sso::keep_a_way_in(&mut tx, ways).await?;
    let detail = own_roles::told_change(&mut tx, &was, &to).await?;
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
    let is = get(&mut *tx, id).await?.ok_or(DbError::NotFound)?;
    asked.may_give(&is.rights())?;
    if is.role == Role::Owner && owner_count(&mut tx).await? <= 1 {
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

    fn plain(role: Role) -> Given {
        Given::plain(Access::of(role, false))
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
            set_role(
                &pool,
                Asked::Here,
                "u1",
                plain(Role::Editor),
                Default::default(),
                by
            )
            .await,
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
        set_role(
            &pool,
            Asked::Here,
            "u1",
            plain(Role::Viewer),
            Default::default(),
            by,
        )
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
        create_invite(
            &pool,
            Asked::Here,
            &hash,
            viewer,
            None,
            "u1",
            1000,
            5000,
            None,
        )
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
        create_invite(
            &pool,
            Asked::Here,
            &demoted,
            owner.clone(),
            None,
            "u1",
            1000,
            5000,
            None,
        )
        .await
        .unwrap();
        create_invite(
            &pool,
            Asked::Here,
            &removed,
            owner,
            None,
            "u2",
            1000,
            5000,
            None,
        )
        .await
        .unwrap();
        let by = Audit::default();
        set_role(
            &pool,
            Asked::Here,
            "u1",
            plain(Role::Viewer),
            Default::default(),
            by,
        )
        .await
        .unwrap();
        // Promote u1 back so u2 is not the last owner, then remove u2.
        set_role(
            &pool,
            Asked::Here,
            "u1",
            plain(Role::Owner),
            Default::default(),
            by,
        )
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
