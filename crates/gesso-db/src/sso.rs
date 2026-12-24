//! Sign-in with an identity provider: its settings, who is who there, and the
//! rule that at least one owner can always get in without it.

use crate::two_factor::covers;
use crate::users::{revoke_pending_invites, role_str};
use crate::{audit, begin_immediate, DbError, Tx};
use gesso_core::roles::Role;
use sqlx::{SqliteConnection, SqlitePool};

/// The one row of `sso`, and what its secret is sealed for.
pub const ROW: &str = "main";

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Provider {
    pub label: String,
    pub issuer: String,
    pub client_id: String,
    pub nonce: Option<Vec<u8>>,
    pub ciphertext: Option<Vec<u8>>,
    pub metadata: String,
    pub checked_at: i64,
    pub rules: String,
    pub revision: i64,
    pub proven_at: Option<i64>,
    pub required: bool,
}

pub async fn get(pool: &SqlitePool) -> Result<Option<Provider>, DbError> {
    Ok(sqlx::query_as(
        "SELECT label, issuer, client_id, nonce, ciphertext, metadata, checked_at, rules,
             revision, proven_at, required FROM sso WHERE id = ?",
    )
    .bind(ROW)
    .fetch_optional(pool)
    .await?)
}

/// The name on the button, and whether there is no other way in for most.
pub async fn offer(pool: &SqlitePool) -> Result<Option<(String, bool)>, DbError> {
    Ok(
        sqlx::query_as("SELECT label, required FROM sso WHERE id = ?")
            .bind(ROW)
            .fetch_optional(pool)
            .await?,
    )
}

/// Settings to store. A `secret` of `None` keeps the one there is.
pub struct Settings<'a> {
    pub label: &'a str,
    pub issuer: &'a str,
    pub client_id: &'a str,
    pub secret: Option<Option<(&'a [u8], &'a [u8])>>,
    pub metadata: &'a str,
    pub rules: &'a str,
    /// How long a session lasts that the provider started.
    pub longest: i64,
    /// Which group gives which role is not what it was.
    pub regrouped: bool,
    /// The session that asks. It stays.
    pub current: &'a [u8],
}

/// Who changes something, from where and when.
#[derive(Clone, Copy)]
pub struct By<'a> {
    pub user: &'a str,
    pub ip: &'a str,
    pub now: i64,
}

impl By<'_> {
    async fn note(&self, tx: &mut Tx, event: &str, detail: Option<&str>) -> Result<(), DbError> {
        audit::record(
            &mut **tx,
            event,
            Some(self.user),
            None,
            Some(self.ip),
            detail,
        )
        .await
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Saved {
    Done,
    /// Nobody could sign in with another provider or client yet, and most
    /// have no other way in.
    Required,
}

pub async fn save(pool: &SqlitePool, s: &Settings<'_>, by: By<'_>) -> Result<Saved, DbError> {
    let mut tx = begin_immediate(pool).await?;
    let old: Option<(String, String, bool)> =
        sqlx::query_as("SELECT issuer, client_id, required FROM sso WHERE id = ?")
            .bind(ROW)
            .fetch_optional(&mut *tx)
            .await?;
    let other = old
        .as_ref()
        .is_none_or(|(issuer, client, _)| issuer != s.issuer || client != s.client_id);
    if other && old.as_ref().is_some_and(|(_, _, required)| *required) {
        return Ok(Saved::Required);
    }
    let (nonce, ciphertext) = s.secret.flatten().unzip();
    sqlx::query(
        "INSERT INTO sso (id, label, issuer, client_id, nonce, ciphertext, metadata, checked_at,
             rules, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?8)
         ON CONFLICT (id) DO UPDATE SET label = ?2, issuer = ?3, client_id = ?4,
             nonce = iif(?10, ?5, nonce), ciphertext = iif(?10, ?6, ciphertext),
             metadata = ?7, checked_at = ?8, rules = ?9, updated_at = ?8,
             revision = revision + ?11, proven_at = iif(?11, NULL, proven_at)",
    )
    .bind(ROW)
    .bind(s.label)
    .bind(s.issuer)
    .bind(s.client_id)
    .bind(nonce)
    .bind(ciphertext)
    .bind(s.metadata)
    .bind(by.now)
    .bind(s.rules)
    .bind(s.secret.is_some())
    .bind(other || s.secret.is_some())
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE sessions SET expires_at = min(expires_at,
             iif(token_hash = ?1, ?2, created_at) + ?3) WHERE method = 'sso'",
    )
    .bind(s.current)
    .bind(by.now)
    .bind(s.longest)
    .execute(&mut *tx)
    .await?;
    if s.regrouped {
        // They come back with the role they have now, or not at all.
        sqlx::query(
            "DELETE FROM sessions WHERE method = 'sso' AND token_hash <> ?
             AND user_id IN (SELECT user_id FROM sso_identities WHERE by_group = 1)
             AND user_id NOT IN (SELECT user_id FROM sso_exempt)",
        )
        .bind(s.current)
        .execute(&mut *tx)
        .await?;
    }
    let detail = format!("{} ({})", s.label, s.issuer);
    by.note(&mut tx, "sso_saved", Some(&detail)).await?;
    tx.commit().await?;
    Ok(Saved::Done)
}

/// Keep a newer description of the same provider.
pub async fn refresh(
    pool: &SqlitePool,
    revision: i64,
    metadata: &str,
    now: i64,
) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE sso SET metadata = ?, checked_at = ?
         WHERE id = ? AND revision = ? AND issuer = json_extract(?1, '$.issuer')",
    )
    .bind(metadata)
    .bind(now)
    .bind(ROW)
    .bind(revision)
    .execute(&mut *crate::turn(pool).await?)
    .await?;
    Ok(())
}

/// Take the provider away. People who can sign in no other way need a reset
/// link then. `false` while it is required, or when there is none.
pub async fn remove(pool: &SqlitePool, by: By<'_>) -> Result<bool, DbError> {
    let mut tx = begin_immediate(pool).await?;
    let gone = sqlx::query("DELETE FROM sso WHERE id = ? AND required = 0")
        .bind(ROW)
        .execute(&mut *tx)
        .await?
        .rows_affected()
        == 1;
    if gone {
        sqlx::query("DELETE FROM sso_attempts")
            .execute(&mut *tx)
            .await?;
        by.note(&mut tx, "sso_removed", None).await?;
        tx.commit().await?;
    }
    Ok(gone)
}

// ------------------------------------------------------------ the way back in

/// Owners who can sign in without the provider: they have a password or a
/// passkey, and may use it.
pub(crate) async fn ways_in(conn: &mut SqliteConnection) -> Result<i64, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM users u WHERE u.role = 'owner'
         AND (EXISTS (SELECT 1 FROM passwords p WHERE p.user_id = u.id)
              OR EXISTS (SELECT 1 FROM passkeys k WHERE k.user_id = u.id))
         AND (NOT EXISTS (SELECT 1 FROM sso WHERE required = 1)
              OR EXISTS (SELECT 1 FROM sso_exempt e WHERE e.user_id = u.id))",
    )
    .fetch_one(conn)
    .await?)
}

/// Refuse a change that took the last such owner away. `before` is what
/// [`ways_in`] said ahead of it, in the same transaction.
pub(crate) async fn keep_a_way_in(conn: &mut SqliteConnection, before: i64) -> Result<(), DbError> {
    if before > 0 && ways_in(conn).await? == 0 {
        return Err(DbError::LastWayIn);
    }
    Ok(())
}

/// Somebody who is no owner any more signs in like everybody else.
pub(crate) async fn end_exemption(conn: &mut SqliteConnection, user: &str) -> Result<(), DbError> {
    sqlx::query("DELETE FROM sso_exempt WHERE user_id = ?")
        .bind(user)
        .execute(conn)
        .await?;
    Ok(())
}

/// Whether this account may sign in with its password or passkey.
pub async fn may_sign_in_here(pool: &SqlitePool, user: &str) -> Result<bool, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT NOT EXISTS (SELECT 1 FROM sso WHERE required = 1)
             OR EXISTS (SELECT 1 FROM sso_exempt WHERE user_id = ?)",
    )
    .bind(user)
    .fetch_one(pool)
    .await?)
}

/// Whether a password chosen with this reset link or recovery key would open
/// nothing.
pub async fn is_no_use(pool: &SqlitePool, key: &[u8], now: i64) -> Result<bool, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM sso WHERE required = 1) AND EXISTS (
             SELECT 1 FROM (
                 SELECT user_id FROM passwords WHERE recovery_hash = ?1
                 UNION ALL
                 SELECT user_id FROM password_resets WHERE token_hash = ?1 AND expires_at > ?2
             ) WHERE user_id NOT IN (SELECT user_id FROM sso_exempt))",
    )
    .bind(key)
    .bind(now)
    .fetch_one(pool)
    .await?)
}

/// Let an owner in with a password although the provider is required. For
/// `reset-owner`. Whether that was needed.
pub async fn exempt(pool: &SqlitePool, user: &str) -> Result<bool, DbError> {
    Ok(sqlx::query(
        "INSERT OR IGNORE INTO sso_exempt (user_id)
         SELECT ? WHERE EXISTS (SELECT 1 FROM sso WHERE required = 1)",
    )
    .bind(user)
    .execute(&mut *crate::turn(pool).await?)
    .await?
    .rows_affected()
        == 1)
}

/// Keep a person who is being removed from coming back by themselves.
pub(crate) async fn keep_out(
    conn: &mut SqliteConnection,
    user: &str,
    now: i64,
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO sso_removed (issuer, subject, name, email, removed_at)
         SELECT i.issuer, i.subject, COALESCE(u.display_name, u.name),
             COALESCE(i.email, u.email), ?2
         FROM sso_identities i JOIN users u ON u.id = i.user_id WHERE u.id = ?1
         ON CONFLICT (issuer, subject) DO UPDATE SET removed_at = ?2, name = excluded.name,
             email = excluded.email",
    )
    .bind(user)
    .bind(now)
    .execute(conn)
    .await?;
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Removed {
    pub id: String,
    pub name: String,
    pub email: Option<String>,
    pub removed_at: i64,
}

/// Whom the provider that is set up would let in, had an owner not removed
/// them. The last 100.
pub async fn removed(pool: &SqlitePool) -> Result<Vec<Removed>, DbError> {
    Ok(sqlx::query_as(
        "SELECT r.id, r.name, r.email, r.removed_at
         FROM sso_removed r JOIN sso s ON s.issuer = r.issuer
         ORDER BY r.removed_at DESC, r.id LIMIT 100",
    )
    .fetch_all(pool)
    .await?)
}

/// Somebody who was removed may get an account again. `false` when nobody
/// with this id is kept out.
pub async fn let_in_again(pool: &SqlitePool, id: &str, by: By<'_>) -> Result<bool, DbError> {
    let mut tx = begin_immediate(pool).await?;
    let name: Option<String> =
        sqlx::query_scalar("DELETE FROM sso_removed WHERE id = ? RETURNING name")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
    if let Some(name) = &name {
        by.note(&mut tx, "sso_let_in", Some(name)).await?;
        tx.commit().await?;
    }
    Ok(name.is_some())
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Owner {
    pub id: String,
    pub name: String,
    /// Has a password or a passkey.
    pub local: bool,
    pub exempt: bool,
    /// Connected to the provider that is set up.
    pub connected: bool,
}

pub async fn owners(pool: &SqlitePool) -> Result<Vec<Owner>, DbError> {
    Ok(sqlx::query_as(
        "SELECT u.id, u.name,
             EXISTS (SELECT 1 FROM passwords p WHERE p.user_id = u.id)
                 OR EXISTS (SELECT 1 FROM passkeys k WHERE k.user_id = u.id) AS local,
             EXISTS (SELECT 1 FROM sso_exempt e WHERE e.user_id = u.id) AS exempt,
             EXISTS (SELECT 1 FROM sso_identities i JOIN sso s ON s.issuer = i.issuer
                 WHERE i.user_id = u.id) AS connected
         FROM users u WHERE u.role = 'owner' ORDER BY u.created_at, u.id",
    )
    .fetch_all(pool)
    .await?)
}

/// People connected to the provider that is set up, and whether their role
/// came from a group there.
pub async fn connected(pool: &SqlitePool) -> Result<Vec<(String, bool)>, DbError> {
    Ok(sqlx::query_as(
        "SELECT i.user_id, i.by_group FROM sso_identities i JOIN sso s ON s.issuer = i.issuer",
    )
    .fetch_all(pool)
    .await?)
}

/// The address this person has at the provider, when they are connected.
pub async fn identity(pool: &SqlitePool, user: &str) -> Result<Option<Option<String>>, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT i.email FROM sso_identities i JOIN sso s ON s.issuer = i.issuer
         WHERE i.user_id = ?",
    )
    .bind(user)
    .fetch_optional(pool)
    .await?)
}

#[derive(Debug, PartialEq, Eq)]
pub enum Requirement {
    Done,
    NoProvider,
    /// No owner came in with this provider and client yet.
    NotProven,
    /// Nobody was named, or somebody who is no owner or has no password or
    /// passkey.
    NoWayIn,
}

/// Let most people in through the provider only. `exempt` are the owners who
/// can still use their password or passkey. Sessions started another way end,
/// except the one that asks and those of the exempt.
pub async fn require(
    pool: &SqlitePool,
    exempt: &[String],
    current: &[u8],
    by: By<'_>,
) -> Result<Requirement, DbError> {
    let mut tx = begin_immediate(pool).await?;
    let proven: Option<Option<i64>> = sqlx::query_scalar("SELECT proven_at FROM sso WHERE id = ?")
        .bind(ROW)
        .fetch_optional(&mut *tx)
        .await?;
    match proven {
        None => return Ok(Requirement::NoProvider),
        Some(None) => return Ok(Requirement::NotProven),
        Some(Some(_)) => {}
    }
    sqlx::query("DELETE FROM sso_exempt")
        .execute(&mut *tx)
        .await?;
    for user in exempt {
        sqlx::query("INSERT OR IGNORE INTO sso_exempt SELECT id FROM users WHERE id = ?")
            .bind(user)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query("UPDATE sso SET required = 1, updated_at = ? WHERE id = ?")
        .bind(by.now)
        .bind(ROW)
        .execute(&mut *tx)
        .await?;
    // Each of those named has to be a way in, not just one of them.
    let mut named = exempt.to_vec();
    named.sort();
    named.dedup();
    if named.is_empty() || ways_in(&mut tx).await? != named.len() as i64 {
        return Ok(Requirement::NoWayIn);
    }
    sqlx::query(
        "DELETE FROM sessions WHERE method <> 'sso' AND token_hash <> ?
         AND user_id NOT IN (SELECT user_id FROM sso_exempt)",
    )
    .bind(current)
    .execute(&mut *tx)
    .await?;
    let detail = format!(
        "{} can still use a password or passkey",
        match named.len() {
            1 => "one owner".to_owned(),
            n => format!("{n} owners"),
        }
    );
    by.note(&mut tx, "sso_required", Some(&detail)).await?;
    tx.commit().await?;
    Ok(Requirement::Done)
}

/// Let everyone use their password or passkey again.
pub async fn stop_requiring(pool: &SqlitePool, by: By<'_>) -> Result<(), DbError> {
    let mut tx = begin_immediate(pool).await?;
    let was = sqlx::query("UPDATE sso SET required = 0, updated_at = ? WHERE required = 1")
        .bind(by.now)
        .execute(&mut *tx)
        .await?;
    if was.rows_affected() == 1 {
        sqlx::query("DELETE FROM sso_exempt")
            .execute(&mut *tx)
            .await?;
        by.note(&mut tx, "sso_optional", None).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Forget who somebody is at the provider. Only when they can come back
/// another way.
pub async fn disconnect(pool: &SqlitePool, by: By<'_>) -> Result<bool, DbError> {
    let mut tx = begin_immediate(pool).await?;
    let gone = sqlx::query(
        "DELETE FROM sso_identities WHERE user_id = ?1
         AND (EXISTS (SELECT 1 FROM passwords WHERE user_id = ?1)
              OR EXISTS (SELECT 1 FROM passkeys WHERE user_id = ?1))
         AND (NOT EXISTS (SELECT 1 FROM sso WHERE required = 1)
              OR EXISTS (SELECT 1 FROM sso_exempt WHERE user_id = ?1))",
    )
    .bind(by.user)
    .execute(&mut *tx)
    .await?
    .rows_affected()
        > 0;
    if gone {
        sqlx::query("DELETE FROM sessions WHERE user_id = ? AND method = 'sso'")
            .bind(by.user)
            .execute(&mut *tx)
            .await?;
        by.note(&mut tx, "sso_disconnected", None).await?;
        tx.commit().await?;
    }
    Ok(gone)
}

// ------------------------------------------------------------- one sign-in

/// What somebody goes to the provider for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Purpose {
    Login,
    /// To accept the invitation with this hash.
    Invite(Vec<u8>),
    /// To connect the account of a person who is signed in.
    Link {
        user: String,
        session: Vec<u8>,
    },
    /// To connect the account a reset link with this hash is for.
    Reset(Vec<u8>),
}

pub struct Attempt<'a> {
    pub state: &'a [u8],
    pub browser: &'a [u8],
    pub revision: i64,
    pub purpose: &'a Purpose,
    pub caller: &'a str,
    pub now: i64,
    pub expires: i64,
}

/// Note that somebody left for the provider. `false` when `caller` has `per_ip`
/// of them open already. Past `global` the oldest are dropped, those of
/// strangers first.
pub async fn depart(
    pool: &SqlitePool,
    a: &Attempt<'_>,
    caps: crate::sessions::ChallengeCaps,
) -> Result<bool, DbError> {
    let mut tx = begin_immediate(pool).await?;
    sqlx::query("DELETE FROM sso_attempts WHERE expires_at <= ?")
        .bind(a.now)
        .execute(&mut *tx)
        .await?;
    let (purpose, user, proof) = match a.purpose {
        Purpose::Login => ("login", None, None),
        Purpose::Invite(hash) => ("invite", None, Some(hash)),
        Purpose::Link { user, session } => ("link", Some(user), Some(session)),
        Purpose::Reset(hash) => ("reset", None, Some(hash)),
    };
    let stored = sqlx::query(
        "INSERT INTO sso_attempts
             (state_hash, browser_hash, revision, purpose, user_id, proof, caller, expires_at)
         SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8
         WHERE (SELECT count(*) FROM sso_attempts WHERE caller = ?7) < ?9",
    )
    .bind(a.state)
    .bind(a.browser)
    .bind(a.revision)
    .bind(purpose)
    .bind(user)
    .bind(proof)
    .bind(a.caller)
    .bind(a.expires)
    .bind(caps.per_ip)
    .execute(&mut *tx)
    .await?
    .rows_affected()
        == 1;
    if stored {
        sqlx::query(
            "DELETE FROM sso_attempts WHERE state_hash IN (
                 SELECT state_hash FROM sso_attempts
                 ORDER BY caller LIKE 'known:%' DESC, expires_at DESC, rowid DESC
                 LIMIT -1 OFFSET ?)",
        )
        .bind(caps.global)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
    }
    Ok(stored)
}

/// Who left with this state in this browser, as [`Attempt::caller`] has it.
/// The attempt stays.
pub async fn who_left(
    pool: &SqlitePool,
    state: &[u8],
    browser: &[u8],
    now: i64,
) -> Result<Option<String>, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT caller FROM sso_attempts
         WHERE state_hash = ? AND browser_hash = ? AND expires_at > ?",
    )
    .bind(state)
    .bind(browser)
    .bind(now)
    .fetch_optional(pool)
    .await?)
}

/// Purpose, user, proof, revision.
type StoredPurpose = (String, Option<String>, Option<Vec<u8>>, i64);

/// The attempt an answer belongs to, once. Only the browser that left can
/// come back with it.
pub async fn come_back(
    pool: &SqlitePool,
    state: &[u8],
    browser: &[u8],
    now: i64,
) -> Result<Option<(Purpose, i64)>, DbError> {
    let row: Option<StoredPurpose> = sqlx::query_as(
        "DELETE FROM sso_attempts WHERE state_hash = ? AND browser_hash = ? AND expires_at > ?
         RETURNING purpose, user_id, proof, revision",
    )
    .bind(state)
    .bind(browser)
    .bind(now)
    .fetch_optional(&mut *crate::turn(pool).await?)
    .await?;
    Ok(row.and_then(|(purpose, user, proof, revision)| {
        let purpose = match (purpose.as_str(), user, proof) {
            ("login", _, _) => Purpose::Login,
            ("invite", _, Some(hash)) => Purpose::Invite(hash),
            ("link", Some(user), Some(session)) => Purpose::Link { user, session },
            ("reset", _, Some(hash)) => Purpose::Reset(hash),
            _ => return None,
        };
        Some((purpose, revision))
    }))
}

/// What the groups of a person say about the role.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ByGroup {
    /// Groups are not used.
    Unused,
    /// In none of the groups that give a role.
    Nothing,
    Role(Role),
}

/// Somebody the provider vouched for.
pub struct Person<'a> {
    pub issuer: &'a str,
    pub subject: &'a str,
    /// Only an address the provider says it has checked.
    pub email: Option<&'a str>,
    /// The address as the provider shows it, checked or not.
    pub shown: Option<&'a str>,
    pub name: &'a str,
    pub by_group: ByGroup,
    /// What somebody gets who has no account and no invitation.
    pub newcomer: Option<Role>,
    /// Connect an account with the same address the first time.
    pub match_email: bool,
    /// Nobody knows whether the address is theirs, and it would decide.
    pub unconfirmed: bool,
    /// The provider asked for a second step.
    pub second_step: bool,
}

pub struct Session<'a> {
    pub token: &'a [u8],
    pub device: &'a str,
    pub expires: i64,
}

/// Why somebody the provider vouched for does not get in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The settings changed in between.
    Changed,
    NoAccount,
    NoGroup,
    /// The address would let them in, and the provider does not say that it
    /// has checked it.
    Unconfirmed,
    /// An owner removed this person.
    Removed,
    /// Another account has this address.
    KnownAddress,
    Invite,
    Reset,
    /// The account has an authenticator app, and the reset link keeps it.
    ResetKeepsApp,
    /// The account has to keep a password: it is a way in without the provider.
    ResetNeedsPassword,
    /// The session that asked to connect has ended.
    SignedOut,
    /// Somebody else is connected as this person.
    Taken,
    SecondStep,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entered {
    pub user: String,
    /// `false` when an account was only connected: the session stays.
    pub session: bool,
}

/// Turn what the provider said into an account and a session, all at once.
pub async fn enter(
    pool: &SqlitePool,
    purpose: &Purpose,
    revision: i64,
    p: &Person<'_>,
    session: &Session<'_>,
    ip: &str,
    now: i64,
) -> Result<Result<Entered, Refusal>, DbError> {
    let mut tx = begin_immediate(pool).await?;
    let current: Option<i64> =
        sqlx::query_scalar("SELECT revision FROM sso WHERE id = ? AND issuer = ?")
            .bind(ROW)
            .bind(p.issuer)
            .fetch_optional(&mut *tx)
            .await?;
    if current != Some(revision) {
        return Ok(Err(Refusal::Changed));
    }
    let mut e = Entry {
        tx,
        person: p,
        ip,
        now,
    };
    let user = match e.account(purpose).await? {
        Ok(user) => user,
        Err(refusal) => return Ok(Err(refusal)),
    };
    let link = matches!(purpose, Purpose::Link { .. });
    if !link {
        if let Err(refusal) = e.settle_role(&user).await? {
            // Undo the rest, such as an invitation that was used.
            let Entry { tx, .. } = e;
            tx.rollback().await?;
            if refusal == Refusal::NoGroup {
                out_of_every_group(pool, &user, p, ip, now).await?;
            }
            return Ok(Err(refusal));
        }
    }
    let role = e.role(&user).await?;
    let policy: Option<String> =
        sqlx::query_scalar("SELECT value FROM meta WHERE key = 'two_factor_roles'")
            .fetch_optional(&mut *e.tx)
            .await?;
    if !p.second_step && covers(policy.as_deref(), role) {
        return Ok(Err(Refusal::SecondStep));
    }
    if !link {
        sqlx::query(
            "INSERT INTO sessions (token_hash, user_id, created_at, expires_at, device, strong, method)
             VALUES (?, ?, ?, ?, ?, 1, 'sso')",
        )
        .bind(session.token)
        .bind(&user)
        .bind(now)
        .bind(session.expires)
        .bind(session.device)
        .execute(&mut *e.tx)
        .await?;
        sqlx::query(
            "UPDATE sso_identities SET used_at = ?, email = ? WHERE user_id = ? AND issuer = ?",
        )
        .bind(now)
        .bind(p.shown)
        .bind(&user)
        .bind(p.issuer)
        .execute(&mut *e.tx)
        .await?;
    }
    if role == Role::Owner {
        sqlx::query("UPDATE sso SET proven_at = ? WHERE id = ?")
            .bind(now)
            .bind(ROW)
            .execute(&mut *e.tx)
            .await?;
    }
    let event = if link { "sso_connected" } else { "sso_login" };
    e.note(event, &user, None).await?;
    e.tx.commit().await?;
    Ok(Ok(Entered {
        user,
        session: !link,
    }))
}

/// Somebody whose role came from a group is in none any more. The role goes,
/// and so does everything that is open. Another way in they may have, such as
/// a password, opens no more than the least role does.
async fn out_of_every_group(
    pool: &SqlitePool,
    user: &str,
    person: &Person<'_>,
    ip: &str,
    now: i64,
) -> Result<(), DbError> {
    let mut e = Entry {
        tx: begin_immediate(pool).await?,
        person,
        ip,
        now,
    };
    let still: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM sso_identities
         WHERE user_id = ? AND issuer = ? AND subject = ? AND by_group = 1",
    )
    .bind(user)
    .bind(person.issuer)
    .bind(person.subject)
    .fetch_optional(&mut *e.tx)
    .await?;
    if still.is_some() {
        e.give_role(user, Role::Viewer).await?;
        sqlx::query("DELETE FROM sessions WHERE user_id = ?")
            .bind(user)
            .execute(&mut *e.tx)
            .await?;
        e.tx.commit().await?;
    }
    Ok(())
}

struct Entry<'a> {
    tx: Tx,
    person: &'a Person<'a>,
    ip: &'a str,
    now: i64,
}

impl Entry<'_> {
    async fn note(&mut self, event: &str, user: &str, detail: Option<&str>) -> Result<(), DbError> {
        let (actor, ip) = (Some(user), Some(self.ip));
        audit::record(&mut *self.tx, event, actor, Some(user), ip, detail).await
    }

    async fn role(&mut self, user: &str) -> Result<Role, DbError> {
        let role: String = sqlx::query_scalar("SELECT role FROM users WHERE id = ?")
            .bind(user)
            .fetch_one(&mut *self.tx)
            .await?;
        Role::parse(&role).ok_or(DbError::NotAnObject("role"))
    }

    /// Whose account this is. The provider and its name for the person
    /// decide, never an address alone.
    async fn account(&mut self, purpose: &Purpose) -> Result<Result<String, Refusal>, DbError> {
        let known: Option<String> = sqlx::query_scalar(
            "SELECT user_id FROM sso_identities WHERE issuer = ? AND subject = ?",
        )
        .bind(self.person.issuer)
        .bind(self.person.subject)
        .fetch_optional(&mut *self.tx)
        .await?;
        match (purpose, known) {
            (Purpose::Link { user, session }, known) => {
                let live: Option<i64> = sqlx::query_scalar(
                    "SELECT 1 FROM sessions WHERE user_id = ? AND token_hash = ? AND expires_at > ?",
                )
                .bind(user)
                .bind(session)
                .bind(self.now)
                .fetch_optional(&mut *self.tx)
                .await?;
                if live.is_none() {
                    return Ok(Err(Refusal::SignedOut));
                }
                self.connect(user, known).await
            }
            (Purpose::Reset(hash), known) => self.reset(hash, known).await,
            // An invitation stays unused when there is an account already.
            (_, Some(user)) => Ok(Ok(user)),
            (Purpose::Invite(hash), None) => {
                if self.same_address().await?.is_some() {
                    return Ok(Err(Refusal::KnownAddress));
                }
                let role: Option<String> = sqlx::query_scalar(
                    "UPDATE invites SET used_at = ?1
                     WHERE token_hash = ?2 AND used_at IS NULL AND expires_at > ?1 RETURNING role",
                )
                .bind(self.now)
                .bind(hash)
                .fetch_optional(&mut *self.tx)
                .await?;
                match role.as_deref().and_then(Role::parse) {
                    Some(role) => self.create(role, "invite_redeemed").await.map(Ok),
                    None => Ok(Err(Refusal::Invite)),
                }
            }
            (Purpose::Login, None) => self.newcomer().await,
        }
    }

    async fn newcomer(&mut self) -> Result<Result<String, Refusal>, DbError> {
        if let Some((user, role, free)) = self.same_address().await? {
            // An owner connects from the inside, or with a reset link.
            if self.person.match_email && free && role != role_str(Role::Owner) {
                return self.connect(&user, None).await;
            }
            return Ok(Err(Refusal::KnownAddress));
        }
        let removed: Option<i64> =
            sqlx::query_scalar("SELECT 1 FROM sso_removed WHERE issuer = ? AND subject = ?")
                .bind(self.person.issuer)
                .bind(self.person.subject)
                .fetch_optional(&mut *self.tx)
                .await?;
        match (self.person.newcomer, self.person.by_group) {
            _ if removed.is_some() => Ok(Err(Refusal::Removed)),
            _ if self.person.unconfirmed => Ok(Err(Refusal::Unconfirmed)),
            (Some(role), _) => self.create(role, "user_joined").await.map(Ok),
            (None, ByGroup::Nothing) => Ok(Err(Refusal::NoGroup)),
            (None, _) => Ok(Err(Refusal::NoAccount)),
        }
    }

    /// The account with this address, its role, and whether nobody is
    /// connected to it yet.
    async fn same_address(&mut self) -> Result<Option<(String, String, bool)>, DbError> {
        Ok(sqlx::query_as(
            "SELECT u.id, u.role, NOT EXISTS (SELECT 1 FROM sso_identities i
                 WHERE i.user_id = u.id AND i.issuer = ?)
             FROM users u WHERE u.email = ?",
        )
        .bind(self.person.issuer)
        .bind(self.person.email)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    /// Connect an account. It replaces whom the account was connected to.
    async fn connect(
        &mut self,
        user: &str,
        known: Option<String>,
    ) -> Result<Result<String, Refusal>, DbError> {
        if known.is_some_and(|known| known != user) {
            return Ok(Err(Refusal::Taken));
        }
        sqlx::query(
            "INSERT INTO sso_identities (issuer, subject, user_id, email, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (user_id, issuer) DO UPDATE SET subject = ?2, email = ?4,
                 by_group = iif(subject = ?2, by_group, 0)",
        )
        .bind(self.person.issuer)
        .bind(self.person.subject)
        .bind(user)
        .bind(self.person.shown)
        .bind(self.now)
        .execute(&mut *self.tx)
        .await?;
        // An owner let them in, or there would be nothing to connect.
        sqlx::query("DELETE FROM sso_removed WHERE issuer = ? AND subject = ?")
            .bind(self.person.issuer)
            .bind(self.person.subject)
            .execute(&mut *self.tx)
            .await?;
        Ok(Ok(user.to_owned()))
    }

    async fn reset(
        &mut self,
        hash: &[u8],
        known: Option<String>,
    ) -> Result<Result<String, Refusal>, DbError> {
        let row: Option<(String, bool, bool)> = sqlx::query_as(
            "SELECT r.user_id, r.remove_two_factor, EXISTS (SELECT 1 FROM two_factor t
                 WHERE t.user_id = r.user_id AND t.enabled_at IS NOT NULL)
             FROM password_resets r WHERE r.token_hash = ? AND r.expires_at > ?",
        )
        .bind(hash)
        .bind(self.now)
        .fetch_optional(&mut *self.tx)
        .await?;
        let Some((user, removes_app, has_app)) = row else {
            return Ok(Err(Refusal::Reset));
        };
        if has_app && !removes_app {
            return Ok(Err(Refusal::ResetKeepsApp));
        }
        let connected = self.connect(&user, known).await?;
        if connected.is_ok() {
            // The link is used because the password is lost, or because
            // somebody else has it. It must not outlive the link.
            let ways = ways_in(&mut self.tx).await?;
            let had_password = sqlx::query("DELETE FROM passwords WHERE user_id = ?")
                .bind(&user)
                .execute(&mut *self.tx)
                .await?
                .rows_affected()
                > 0;
            if self.is_exempt(&user).await? || keep_a_way_in(&mut self.tx, ways).await.is_err() {
                return Ok(Err(Refusal::ResetNeedsPassword));
            }
            for sql in [
                "DELETE FROM password_resets WHERE user_id = ?",
                "DELETE FROM sessions WHERE user_id = ?",
            ] {
                sqlx::query(sql).bind(&user).execute(&mut *self.tx).await?;
            }
            if has_app {
                sqlx::query("DELETE FROM two_factor WHERE user_id = ?")
                    .bind(&user)
                    .execute(&mut *self.tx)
                    .await?;
            }
            let detail = if had_password {
                "one-time key, password removed"
            } else {
                "one-time key"
            };
            self.note("sso_connected", &user, Some(detail)).await?;
        }
        Ok(connected)
    }

    async fn create(&mut self, role: Role, event: &str) -> Result<String, DbError> {
        let id = gesso_core::content::new_id();
        let mut name = self.person.name.to_owned();
        for n in 2.. {
            let taken: Option<i64> = sqlx::query_scalar("SELECT 1 FROM users WHERE name = ?")
                .bind(&name)
                .fetch_optional(&mut *self.tx)
                .await?;
            if taken.is_none() {
                break;
            }
            name = if n < 100 {
                format!("{} {n}", self.person.name)
            } else {
                id.clone()
            };
        }
        sqlx::query("INSERT INTO users (id, name, role, created_at, email) VALUES (?, ?, ?, ?, ?)")
            .bind(&id)
            .bind(&name)
            .bind(role_str(role))
            .bind(self.now)
            .bind(self.person.email)
            .execute(&mut *self.tx)
            .await?;
        // Nobody is connected as this person, or there would be an account.
        let _ = self.connect(&id, None).await?;
        self.note(event, &id, Some(role_str(role))).await?;
        Ok(id)
    }

    /// Bring the role in line with the groups. Owners who can sign in without
    /// the provider keep theirs: it must not be able to lock everybody out.
    async fn settle_role(&mut self, user: &str) -> Result<Result<(), Refusal>, DbError> {
        let from: bool = sqlx::query_scalar(
            "SELECT by_group FROM sso_identities WHERE user_id = ? AND issuer = ?",
        )
        .bind(user)
        .bind(self.person.issuer)
        .fetch_one(&mut *self.tx)
        .await?;
        let kept = self.is_exempt(user).await?;
        let to = match self.person.by_group {
            _ if kept => return Ok(Ok(())),
            ByGroup::Unused => return Ok(Ok(())),
            // Invited, or given a role by hand: the groups never decided.
            ByGroup::Nothing if !from => return Ok(Ok(())),
            ByGroup::Nothing => return Ok(Err(Refusal::NoGroup)),
            ByGroup::Role(role) => role,
        };
        if !self.give_role(user, to).await? {
            return Ok(Ok(()));
        }
        sqlx::query("UPDATE sso_identities SET by_group = 1 WHERE user_id = ? AND issuer = ?")
            .bind(user)
            .bind(self.person.issuer)
            .execute(&mut *self.tx)
            .await?;
        Ok(Ok(()))
    }

    /// `false` when it cannot be: nobody else could let people in any more.
    async fn give_role(&mut self, user: &str, to: Role) -> Result<bool, DbError> {
        let is = self.role(user).await?;
        if is == to {
            return Ok(true);
        }
        self.set_role(user, to).await?;
        if is == Role::Owner {
            let owners: i64 = sqlx::query_scalar("SELECT count(*) FROM users WHERE role = 'owner'")
                .fetch_one(&mut *self.tx)
                .await?;
            // There was a way in before, so there has to be one now.
            if owners == 0 || ways_in(&mut self.tx).await? == 0 {
                self.set_role(user, is).await?;
                return Ok(false);
            }
            revoke_pending_invites(&mut self.tx, user).await?;
        }
        let detail = audit::changes(&[("role", role_str(is), role_str(to))]);
        self.note("role_changed", user, Some(&format!("{detail}, by group")))
            .await?;
        Ok(true)
    }

    async fn is_exempt(&mut self, user: &str) -> Result<bool, DbError> {
        Ok(
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM sso_exempt WHERE user_id = ?)")
                .bind(user)
                .fetch_one(&mut *self.tx)
                .await?,
        )
    }

    async fn set_role(&mut self, user: &str, role: Role) -> Result<(), DbError> {
        sqlx::query("UPDATE users SET role = ? WHERE id = ?")
            .bind(role_str(role))
            .bind(user)
            .execute(&mut *self.tx)
            .await?;
        Ok(())
    }
}
