//! Sign-in with an identity provider: its settings, who is who there, and the
//! rule that at least one owner can always get in without it.

use crate::own_roles::{self, Given};
use crate::sessions::Asked;
use crate::two_factor::covers;
use crate::users::{end_links_by, give_in, redeem_in, role_str};
use crate::{audit, begin_immediate, DbError, Tx};
use gesso_core::roles::Role;
use sqlx::{SqliteConnection, SqlitePool};
use std::collections::HashSet;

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

pub async fn get(db: impl sqlx::SqliteExecutor<'_>) -> Result<Option<Provider>, DbError> {
    Ok(sqlx::query_as(
        "SELECT label, issuer, client_id, nonce, ciphertext, metadata, checked_at, rules,
             revision, proven_at, required FROM sso WHERE id = ?",
    )
    .bind(ROW)
    .fetch_optional(db)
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

/// What somebody worked with before their turn to write. Not much later it can
/// be something else: a provider takes as long as it likes to answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Read<'a> {
    pub revision: i64,
    pub client_id: &'a str,
    pub rules: &'a str,
}

impl Provider {
    pub fn read(&self) -> Read<'_> {
        Read {
            revision: self.revision,
            client_id: &self.client_id,
            rules: &self.rules,
        }
    }
}

/// Settings to store. A `secret` of `None` keeps the one there is.
pub struct Settings<'a> {
    /// What these replace. [`Self::secret`], [`Self::regrouped`] and
    /// [`Self::unconfirmed`] were found by comparing with it.
    pub old: Option<Read<'a>>,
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
    /// The provider does not ask everybody for a second step after all.
    pub unconfirmed: bool,
    /// The session that asks. It stays.
    pub current: &'a [u8],
}

/// Who changes something, from where and when.
#[derive(Clone, Copy)]
pub struct By<'a> {
    pub user: &'a str,
    pub asked: Asked<'a>,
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
    /// Somebody else saved in between.
    Changed,
}

pub async fn save(pool: &SqlitePool, s: &Settings<'_>, by: By<'_>) -> Result<Saved, DbError> {
    let mut tx = by.asked.begin(pool).await?;
    let old = get(&mut *tx).await?;
    if old.as_ref().map(Provider::read) != s.old {
        return Ok(Saved::Changed);
    }
    let other = old
        .as_ref()
        .is_none_or(|old| old.issuer != s.issuer || old.client_id != s.client_id);
    if other && old.is_some_and(|old| old.required) {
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
    if s.unconfirmed {
        sqlx::query("UPDATE sessions SET strong = 0 WHERE method = 'sso' AND token_hash <> ?")
            .bind(s.current)
            .execute(&mut *tx)
            .await?;
        // Whoever has no second step of their own got the strength from there.
        for sql in [
            "UPDATE ai_connections SET strong = 0
             WHERE user_id IN (SELECT user_id FROM sso_identities)
             AND user_id NOT IN (SELECT user_id FROM passkeys)
             AND user_id NOT IN (SELECT user_id FROM two_factor WHERE enabled_at IS NOT NULL)",
            "UPDATE ai_codes SET strong = 0
             WHERE user_id IN (SELECT user_id FROM sso_identities)
             AND user_id NOT IN (SELECT user_id FROM passkeys)
             AND user_id NOT IN (SELECT user_id FROM two_factor WHERE enabled_at IS NOT NULL)",
        ] {
            sqlx::query(sql).execute(&mut *tx).await?;
        }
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
    let mut tx = by.asked.begin(pool).await?;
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
                 UNION ALL
                 SELECT user_id FROM reset_mails WHERE token_hash = ?1 AND expires_at > ?2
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

/// Keep a person who is being removed from coming back with a provider: by
/// every ID they ever had here, and by their email addresses. Somebody else's
/// account can have one of these now. That account stays open to it, see
/// [`Entry::account`], and it keeps this person out once it no longer does.
pub(crate) async fn keep_out(
    conn: &mut SqliteConnection,
    user: &str,
    now: i64,
) -> Result<(), DbError> {
    let id = gesso_core::content::new_id();
    sqlx::query(
        "INSERT INTO removed_people (id, name, email, removed_at)
         SELECT ?2, COALESCE(display_name, name), COALESCE(email, (SELECT i.email
             FROM sso_identities i WHERE i.user_id = ?1 AND i.email IS NOT NULL LIMIT 1),
             (SELECT value FROM sso_traces WHERE user_id = ?1 AND issuer = ''
              ORDER BY rowid DESC LIMIT 1)), ?3
         FROM users WHERE id = ?1",
    )
    .bind(user)
    .bind(&id)
    .bind(now)
    .execute(&mut *conn)
    .await?;
    for sql in [
        "UPDATE sso_traces SET removed_id = ?2, user_id = NULL WHERE user_id = ?1",
        "INSERT OR IGNORE INTO sso_traces (removed_id, issuer, value)
         SELECT ?2, issuer, subject FROM sso_identities WHERE user_id = ?1
         UNION SELECT ?2, '', email FROM sso_identities WHERE user_id = ?1 AND email IS NOT NULL
         UNION SELECT ?2, '', email FROM users WHERE id = ?1 AND email IS NOT NULL",
        // Removed before, under another account: from now on one entry. An ID or
        // address alone does not say that, two people can have had it.
        "UPDATE OR IGNORE sso_traces SET removed_id = ?2 WHERE removed_id IN (
             SELECT old.removed_id FROM sso_traces old JOIN sso_traces new
                 ON new.issuer = old.issuer AND new.value = old.value
             JOIN removed_people was ON was.id = old.removed_id
             JOIN removed_people now ON now.id = new.removed_id AND now.name = was.name
             WHERE now.id = ?2 AND was.id <> ?2)",
        "DELETE FROM removed_people WHERE id <> ?2
         AND name = (SELECT name FROM removed_people WHERE id = ?2) AND EXISTS (
             SELECT 1 FROM sso_traces old JOIN sso_traces new
                 ON new.issuer = old.issuer AND new.value = old.value
             WHERE new.removed_id = ?2 AND old.removed_id = removed_people.id)",
        // Nothing to recognise them by, so nothing to keep.
        "DELETE FROM removed_people WHERE id = ?2
         AND NOT EXISTS (SELECT 1 FROM sso_traces WHERE removed_id = ?2)",
    ] {
        sqlx::query(sql)
            .bind(user)
            .bind(&id)
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

/// Remember whom a member was at a provider before that is forgotten or
/// replaced, in case an owner removes them later. `but` is who they are now.
async fn leave_traces(
    conn: &mut SqliteConnection,
    user: &str,
    but: Option<&Person<'_>>,
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT OR IGNORE INTO sso_traces (user_id, issuer, value)
         WITH known AS (SELECT * FROM sso_identities
             WHERE user_id = ?1 AND (?2 IS NULL OR issuer = ?2))
         SELECT user_id, issuer, subject FROM known WHERE subject IS NOT ?3
         UNION SELECT user_id, '', email FROM known WHERE email IS NOT NULL AND email IS NOT ?4",
    )
    .bind(user)
    .bind(but.map(|p| p.issuer))
    .bind(but.map(|p| p.subject))
    .bind(but.and_then(|p| p.shown))
    .execute(conn)
    .await?;
    Ok(())
}

/// Remember the addresses the provider names besides the one it shows. A name
/// for signing in can be the only one.
async fn note_addresses(
    conn: &mut SqliteConnection,
    user: &str,
    p: &Person<'_>,
) -> Result<(), DbError> {
    for address in p.addresses {
        if p.shown != Some(address) {
            sqlx::query("INSERT OR IGNORE INTO sso_traces (user_id, value) VALUES (?, ?)")
                .bind(user)
                .bind(address)
                .execute(&mut *conn)
                .await?;
        }
    }
    Ok(())
}

/// Members of whom any address is known, here or at a provider.
pub async fn with_address(pool: &SqlitePool) -> Result<HashSet<String>, DbError> {
    let ids: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM users WHERE email IS NOT NULL
         UNION SELECT user_id FROM sso_identities WHERE email IS NOT NULL
         UNION SELECT user_id FROM sso_traces WHERE user_id IS NOT NULL AND issuer = ''",
    )
    .fetch_all(pool)
    .await?;
    Ok(ids.into_iter().collect())
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Removed {
    pub id: String,
    pub name: String,
    pub email: Option<String>,
    pub removed_at: i64,
}

/// Somebody else with an ID or address of this person, see [`Tie`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type)]
#[sqlx(rename_all = "lowercase")]
pub enum How {
    /// The account of this member opens with it.
    Account,
    /// This member has the same address, here or at a provider.
    Address,
    /// Another removed person. Whoever comes with it stays out as long as one
    /// of the two is on the list.
    Removed,
}

/// Two people whom the same ID or address stands for. Nobody can tell from
/// outside which of them comes with it, so an owner has to know.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Tie {
    /// The member or removed person this is about.
    pub of: String,
    pub name: String,
    pub how: How,
}

/// What ties members and removed people to others: to members by what those
/// have now, and removed people to each other. The closest tie to each counts.
pub async fn ties(pool: &SqlitePool) -> Result<Vec<Tie>, DbError> {
    Ok(sqlx::query_as(
        "WITH now(member, issuer, value) AS (
             SELECT user_id, issuer, subject FROM sso_identities
             UNION SELECT user_id, '', email FROM sso_identities WHERE email IS NOT NULL
             UNION SELECT id, '', email FROM users WHERE email IS NOT NULL),
         ever(id, issuer, value) AS (
             SELECT member, issuer, value FROM now
             UNION SELECT coalesce(removed_id, user_id), issuer, value FROM sso_traces)
         SELECT ever.id AS of, coalesce(u.display_name, u.name) AS name,
             iif(max(now.issuer) = '', 'address', 'account') AS how
         FROM ever JOIN now ON now.issuer = ever.issuer AND now.value = ever.value
             AND now.member <> ever.id
         JOIN users u ON u.id = now.member GROUP BY ever.id, u.id
         UNION ALL
         SELECT DISTINCT a.removed_id, r.name, 'removed'
         FROM sso_traces a JOIN sso_traces b ON b.issuer = a.issuer AND b.value = a.value
             AND b.removed_id <> a.removed_id
         JOIN removed_people r ON r.id = b.removed_id
         ORDER BY 1, 3, 2",
    )
    .fetch_all(pool)
    .await?)
}

/// Whom an owner removed and has not let in again.
pub async fn removed(pool: &SqlitePool) -> Result<Vec<Removed>, DbError> {
    Ok(sqlx::query_as(
        "SELECT id, name, email, removed_at FROM removed_people ORDER BY removed_at DESC, id",
    )
    .fetch_all(pool)
    .await?)
}

/// Somebody who was removed may get an account again, and nothing about them
/// is kept any more. `false` when nobody with this id is kept out.
pub async fn let_in_again(pool: &SqlitePool, id: &str, by: By<'_>) -> Result<bool, DbError> {
    let mut tx = by.asked.begin(pool).await?;
    let name: Option<String> =
        sqlx::query_scalar("DELETE FROM removed_people WHERE id = ? RETURNING name")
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

/// How somebody can go on whose session is too weak for their role.
#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::FromRow)]
pub struct Stronger {
    /// Turn on two-step sign-in, with the password they have.
    pub set_up: bool,
    /// Sign in with what they have already: a passkey, or a password and an app.
    pub sign_in: bool,
    /// Sign in with the provider again, which can confirm a second step.
    pub provider: bool,
}

pub async fn stronger(pool: &SqlitePool, user: &str) -> Result<Stronger, DbError> {
    // A second step beside a password helps nobody whose password opens nothing.
    Ok(sqlx::query_as(
        "SELECT here AND password AND NOT app AS set_up,
                here AND (passkey OR (password AND app)) AS sign_in, provider
         FROM (SELECT
             NOT EXISTS (SELECT 1 FROM sso WHERE required = 1)
                 OR EXISTS (SELECT 1 FROM sso_exempt WHERE user_id = ?1) AS here,
             EXISTS (SELECT 1 FROM passwords WHERE user_id = ?1) AS password,
             EXISTS (SELECT 1 FROM passkeys WHERE user_id = ?1) AS passkey,
             EXISTS (SELECT 1 FROM two_factor WHERE user_id = ?1 AND enabled_at IS NOT NULL) AS app,
             EXISTS (SELECT 1 FROM sso_identities i JOIN sso s ON s.issuer = i.issuer
                 WHERE i.user_id = ?1) AS provider)",
    )
    .bind(user)
    .fetch_one(pool)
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
    let mut tx = by.asked.begin(pool).await?;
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
    let mut tx = by.asked.begin(pool).await?;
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

/// End the connection of an account to the provider. Only when they can come
/// back another way.
pub async fn disconnect(pool: &SqlitePool, by: By<'_>) -> Result<bool, DbError> {
    let mut tx = by.asked.begin(pool).await?;
    leave_traces(&mut tx, by.user, None).await?;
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ByGroup {
    /// Groups are not used.
    Unused,
    /// In none of the groups that give a role.
    Nothing,
    Role(Given),
}

const VIEWER: Given = Given {
    role: Role::Viewer,
    design: false,
    messages: false,
    role_id: None,
    places: None,
};

/// Somebody the provider vouched for.
pub struct Person<'a> {
    pub issuer: &'a str,
    pub subject: &'a str,
    /// Only an address the provider says it has checked.
    pub email: Option<&'a str>,
    /// The address as the provider shows it, checked or not.
    pub shown: Option<&'a str>,
    /// Every address the provider names, in the form they are compared in, to
    /// recognise somebody who was removed.
    pub addresses: &'a [String],
    pub name: &'a str,
    pub by_group: ByGroup,
    /// What somebody gets who has no account and no invitation.
    pub newcomer: Option<Given>,
    /// Connect an account with the same address the first time.
    pub match_email: bool,
    /// The same, had the provider said that it checked the address.
    pub would_match: bool,
    /// Nobody knows whether the address is theirs, and its domain decides.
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
/// `read` is what [`Person`] was made with. With other rules by now this could
/// be somebody else, with another role or none, so they have to come again.
pub async fn enter(
    pool: &SqlitePool,
    purpose: &Purpose,
    read: Read<'_>,
    p: &Person<'_>,
    session: &Session<'_>,
    ip: &str,
    now: i64,
) -> Result<Result<Entered, Refusal>, DbError> {
    let mut tx = begin_immediate(pool).await?;
    let now_is = get(&mut *tx).await?;
    if !now_is.is_some_and(|now| now.issuer == p.issuer && now.read() == read) {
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
             VALUES (?, ?, ?, ?, ?, ?, 'sso')",
        )
        .bind(session.token)
        .bind(&user)
        .bind(now)
        .bind(session.expires)
        .bind(session.device)
        // Nobody asks for it now, but a rule or another role can later.
        .bind(p.second_step)
        .execute(&mut *e.tx)
        .await?;
        leave_traces(&mut e.tx, &user, Some(p)).await?;
        note_addresses(&mut e.tx, &user, p).await?;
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
        e.give_role(user, &VIEWER).await?;
        sqlx::query("DELETE FROM sessions WHERE user_id = ?")
            .bind(user)
            .execute(&mut *e.tx)
            .await?;
        crate::connections::end_all_in(&mut e.tx, user).await?;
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
        // For somebody who has an account the owners decide about that account.
        // An invitation is an owner's word that they may come back.
        let back = known.is_none() && !matches!(purpose, Purpose::Invite(_));
        if back && !self.removed_as().await?.is_empty() {
            return Ok(Err(Refusal::Removed));
        }
        match (purpose, known) {
            (Purpose::Link { user, session }, known) => {
                let live = crate::sessions::find(&mut *self.tx, session, self.now).await?;
                if !live.is_some_and(|(is, _)| is.user_id == *user && !is.needs_two_factor) {
                    return Ok(Err(Refusal::SignedOut));
                }
                self.connect(user, known).await
            }
            (Purpose::Reset(hash), known) => self.reset(hash, known).await,
            // An invitation stays unused when there is an account already.
            (_, Some(user)) => Ok(Ok(user)),
            (Purpose::Invite(hash), None) => {
                if self.same_address(self.person.email).await?.is_some() {
                    return Ok(Err(Refusal::KnownAddress));
                }
                match redeem_in(&mut self.tx, hash, self.now).await? {
                    Some(given) => {
                        self.is_back().await?;
                        self.create(&given, "invite_redeemed").await.map(Ok)
                    }
                    None => Ok(Err(Refusal::Invite)),
                }
            }
            (Purpose::Login, None) => self.newcomer().await,
        }
    }

    async fn newcomer(&mut self) -> Result<Result<String, Refusal>, DbError> {
        let person = self.person;
        let mut refused = person.unconfirmed.then_some(Refusal::Unconfirmed);
        if let Some((user, role, free)) = self.same_address(person.email).await? {
            // An owner connects from the inside, or with a reset link.
            if person.match_email && free && role != role_str(Role::Owner) {
                return self.connect(&user, None).await;
            }
            return Ok(Err(Refusal::KnownAddress));
        } else if let Some((_, role, free)) = self.same_address(person.shown).await? {
            // Not for certain the same person. They get no second account
            // beside that one, and hear why.
            if person.would_match && free && role != role_str(Role::Owner) {
                refused = Some(Refusal::Unconfirmed);
            } else if person.newcomer.is_some() {
                refused = Some(Refusal::KnownAddress);
            }
        }
        if let Some(refusal) = refused {
            return Ok(Err(refusal));
        }
        match (&person.newcomer, &person.by_group) {
            // A role that is gone lets nobody in.
            (Some(given), _) if self.is_there(given).await? => {
                self.create(given, "user_joined").await.map(Ok)
            }
            (_, ByGroup::Nothing | ByGroup::Role(_)) => Ok(Err(Refusal::NoGroup)),
            _ => Ok(Err(Refusal::NoAccount)),
        }
    }

    /// Who this is among the people an owner removed.
    async fn removed_as(&mut self) -> Result<Vec<String>, DbError> {
        let known = [(self.person.issuer, self.person.subject)];
        let addresses = self.person.addresses.iter().map(|a| ("", a.as_str()));
        let mut found = vec![];
        for (issuer, value) in known.into_iter().chain(addresses) {
            let ids: Vec<String> = sqlx::query_scalar(
                "SELECT removed_id FROM sso_traces
                 WHERE issuer = ? AND value = ? AND removed_id IS NOT NULL",
            )
            .bind(issuer)
            .bind(value)
            .fetch_all(&mut *self.tx)
            .await?;
            found.extend(ids);
        }
        Ok(found)
    }

    /// An owner invited this person, so they leave the list of those who were
    /// removed. Who only shares an ID or address with them stays on it: in
    /// doubt nobody else is let in.
    async fn is_back(&mut self) -> Result<(), DbError> {
        for id in self.removed_as().await? {
            sqlx::query(
                "DELETE FROM removed_people WHERE id = ?1 AND (name = ?2 OR (
                     EXISTS (SELECT 1 FROM sso_traces
                         WHERE removed_id = ?1 AND issuer = ?3 AND value = ?4)
                     AND NOT EXISTS (SELECT 1 FROM sso_traces
                         WHERE removed_id = ?1 AND issuer = ?3 AND value <> ?4)))",
            )
            .bind(id)
            .bind(self.person.name)
            .bind(self.person.issuer)
            .bind(self.person.subject)
            .execute(&mut *self.tx)
            .await?;
        }
        Ok(())
    }

    /// The account with this address, its role, and whether nobody is
    /// connected to it yet.
    async fn same_address(
        &mut self,
        address: Option<&str>,
    ) -> Result<Option<(String, String, bool)>, DbError> {
        Ok(sqlx::query_as(
            "SELECT u.id, u.role, NOT EXISTS (SELECT 1 FROM sso_identities i
                 WHERE i.user_id = u.id AND i.issuer = ?)
             FROM users u WHERE u.email = ?",
        )
        .bind(self.person.issuer)
        .bind(address)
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
        leave_traces(&mut self.tx, user, Some(self.person)).await?;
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
        // The account says it again.
        sqlx::query(
            "DELETE FROM sso_traces WHERE user_id = ?
             AND ((issuer = ? AND value = ?) OR (issuer = '' AND value = ?))",
        )
        .bind(user)
        .bind(self.person.issuer)
        .bind(self.person.subject)
        .bind(self.person.shown)
        .execute(&mut *self.tx)
        .await?;
        note_addresses(&mut self.tx, user, self.person).await?;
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
            crate::connections::end_all_in(&mut self.tx, &user).await?;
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

    async fn create(&mut self, given: &Given, event: &str) -> Result<String, DbError> {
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
            .bind(role_str(Role::Viewer))
            .bind(self.now)
            .bind(self.person.email)
            .execute(&mut *self.tx)
            .await?;
        give_in(&mut self.tx, &id, given).await?;
        // Nobody is connected as this person, or there would be an account.
        let _ = self.connect(&id, None).await?;
        let (role, own) = (role_str(given.role), given.role_id.as_deref());
        let name = own_roles::name_in(&mut self.tx, role, own).await?;
        self.note(event, &id, Some(&name)).await?;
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
        let to = match &self.person.by_group {
            _ if kept => return Ok(Ok(())),
            // Invited, or given a role by hand: the groups never decided.
            ByGroup::Unused | ByGroup::Nothing if !from => return Ok(Ok(())),
            // Also when the last group was taken off the list.
            ByGroup::Unused | ByGroup::Nothing => return Ok(Err(Refusal::NoGroup)),
            ByGroup::Role(given) if !self.is_there(given).await? => {
                return Ok(Err(Refusal::NoGroup))
            }
            ByGroup::Role(given) => given,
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

    /// One of the site's own roles can be gone.
    async fn is_there(&mut self, given: &Given) -> Result<bool, DbError> {
        let rights = given.rights_in(&mut self.tx).await?;
        Ok(rights.role != Role::Custom || rights.own.is_some())
    }

    /// `false` when it cannot be: nobody else could let people in any more.
    async fn give_role(&mut self, user: &str, to: &Given) -> Result<bool, DbError> {
        let is = own_roles::given_in(&mut self.tx, user).await?;
        // A group says nothing about what is switched on for a person.
        let to = Given {
            design: is.design && to.role != Role::Custom,
            messages: is.messages && to.role != Role::Custom,
            ..to.clone()
        };
        if is == to {
            return Ok(true);
        }
        let before = is.rights_in(&mut self.tx).await?;
        give_in(&mut self.tx, user, &to).await?;
        if is.role == Role::Owner && to.role != Role::Owner {
            let owners: i64 = sqlx::query_scalar("SELECT count(*) FROM users WHERE role = 'owner'")
                .fetch_one(&mut *self.tx)
                .await?;
            // There was a way in before, so there has to be one now.
            if owners == 0 || ways_in(&mut self.tx).await? == 0 {
                give_in(&mut self.tx, user, &is).await?;
                return Ok(false);
            }
        }
        let after = to.rights_in(&mut self.tx).await?;
        if !after.access().may_give(before.access()) {
            end_links_by(&mut self.tx, user).await?;
        }
        crate::schedules::end_of(&mut self.tx, user, Some(&after)).await?;
        let detail = own_roles::told_change(&mut self.tx, &is, &to).await?;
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
}
