//! Links to a new password that go out by mail. Whoever asks learns nothing:
//! that is up to the caller, who answers before any of this runs.

use crate::sessions::Asked;
use crate::users::Audit;
use crate::{audit, meta, DbError};
use sqlx::{SqliteConnection, SqlitePool};

/// A link works this long after it was sent.
pub const WORKS_MS: i64 = 60 * 60_000;
/// One account gets a mail at most this often, and so many in [`WORKS_MS`].
const APART_MS: i64 = 60_000;
const MOST: i64 = 5;
/// `meta` key, there only when the owners switched it off.
const OFF_KEY: &str = "reset_by_mail_off";

const POSSIBLE: &str = "SELECT NOT EXISTS (SELECT 1 FROM meta WHERE key = 'reset_by_mail_off')
     AND EXISTS (SELECT 1 FROM sites_with_mail)";

pub async fn allowed(pool: &SqlitePool) -> Result<bool, DbError> {
    Ok(meta::get(pool, OFF_KEY).await?.is_none())
}

/// Allowed, and this server can send mail.
pub async fn possible(pool: &SqlitePool) -> Result<bool, DbError> {
    Ok(sqlx::query_scalar(POSSIBLE).fetch_one(pool).await?)
}

/// Switch it on or off. Off ends the links that are on their way.
pub async fn allow(
    pool: &SqlitePool,
    asked: Asked<'_>,
    yes: bool,
    by: Audit<'_>,
) -> Result<(), DbError> {
    let mut tx = asked.begin(pool).await?;
    let was: bool = sqlx::query_scalar("SELECT NOT EXISTS (SELECT 1 FROM meta WHERE key = ?)")
        .bind(OFF_KEY)
        .fetch_one(&mut *tx)
        .await?;
    if was == yes {
        return Ok(());
    }
    meta::set(&mut *tx, OFF_KEY, (!yes).then_some("1")).await?;
    if !yes {
        sqlx::raw_sql(
            "DELETE FROM reset_mails;
             DELETE FROM mail_outbox WHERE reset = 1 AND status = 'pending'",
        )
        .execute(&mut *tx)
        .await?;
    }
    let detail = if yes { "on" } else { "off" };
    audit::record(
        &mut *tx,
        "reset_by_mail",
        by.actor,
        None,
        by.ip,
        Some(detail),
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Put a mail for the account with this address on its way. `None` when there
/// is no such account, or it has had enough of them.
pub async fn ask(
    pool: &SqlitePool,
    email: &str,
    subject: &str,
    now: i64,
) -> Result<Option<String>, DbError> {
    let mut tx = crate::begin_immediate(pool).await?;
    if !sqlx::query_scalar::<_, bool>(POSSIBLE)
        .fetch_one(&mut *tx)
        .await?
    {
        return Ok(None);
    }
    let user: Option<String> = sqlx::query_scalar(
        "SELECT id FROM users u WHERE email = ?1
           AND NOT EXISTS (SELECT 1 FROM reset_mails r
               WHERE r.user_id = u.id AND r.created_at > ?2 - ?3)
           AND (SELECT count(*) FROM reset_mails r
               WHERE r.user_id = u.id AND r.created_at > ?2 - ?4) < ?5",
    )
    .bind(email)
    .bind(now)
    .bind(APART_MS)
    .bind(WORKS_MS)
    .bind(MOST)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(user) = user else { return Ok(None) };
    // One that is waiting already says the same.
    let queued = sqlx::query(
        "INSERT OR IGNORE INTO mail_outbox
             (site_id, member_id, recipient, subject, body, next_attempt_at, created_at, reset)
         SELECT site_id, ?1, ?2, ?3, '', ?4, ?4, 1 FROM sites_with_mail
         ORDER BY site_id LIMIT 1",
    )
    .bind(&user)
    .bind(email)
    .bind(subject)
    .bind(now)
    .execute(&mut *tx)
    .await?
    .rows_affected()
        > 0;
    tx.commit().await?;
    Ok(queued.then_some(user))
}

/// Of an account that signs in with a passkey and has no password.
macro_rules! only_passkey {
    ($user:literal) => {
        concat!(
            "(EXISTS (SELECT 1 FROM passkeys k WHERE k.user_id = ",
            $user,
            ") AND NOT EXISTS (SELECT 1 FROM passwords p WHERE p.user_id = ",
            $user,
            "))"
        )
    };
}

/// Whom a mail goes to.
#[derive(sqlx::FromRow)]
pub struct Reader {
    pub email: String,
    pub name: String,
    /// A password would open nothing: this person signs in with the provider.
    /// The link does not work either.
    pub needs_provider: bool,
    /// They chose to sign in with a passkey only. A mailbox must not be a way
    /// past that, so the link does not work here either.
    pub only_passkey: bool,
    pub two_factor: bool,
}

/// Make the link with this hash, for a mail that goes out now. `None` when
/// there is nobody to write to any more.
pub async fn issue(
    conn: &mut SqliteConnection,
    user: &str,
    hash: &[u8],
    now: i64,
) -> Result<Option<Reader>, DbError> {
    let reader: Option<Reader> = sqlx::query_as(concat!(
        "SELECT email, COALESCE(display_name, name) AS name,
             EXISTS (SELECT 1 FROM sso WHERE required = 1)
                 AND NOT EXISTS (SELECT 1 FROM sso_exempt e WHERE e.user_id = u.id)
                 AS needs_provider,
             ",
        only_passkey!("u.id"),
        " AS only_passkey,
             EXISTS (SELECT 1 FROM two_factor t
                 WHERE t.user_id = u.id AND t.enabled_at IS NOT NULL) AS two_factor
         FROM users u WHERE id = ? AND email IS NOT NULL"
    ))
    .bind(user)
    .fetch_optional(&mut *conn)
    .await?;
    if reader.is_some() {
        sqlx::query(
            "INSERT INTO reset_mails (token_hash, user_id, created_at, expires_at)
             VALUES (?1, ?2, ?3, ?3 + ?4)",
        )
        .bind(hash)
        .bind(user)
        .bind(now)
        .bind(WORKS_MS)
        .execute(&mut *conn)
        .await?;
    }
    Ok(reader)
}

/// The account this link opens. The row of a link is also what counts the
/// mails of an account, so there is one for a passkey too, and it opens nothing.
pub(crate) async fn opens(
    conn: &mut SqliteConnection,
    key: &[u8],
    now: i64,
) -> Result<Option<String>, DbError> {
    Ok(sqlx::query_scalar(concat!(
        "SELECT user_id FROM reset_mails r WHERE token_hash = ? AND expires_at > ? AND NOT ",
        only_passkey!("r.user_id")
    ))
    .bind(key)
    .bind(now)
    .fetch_optional(conn)
    .await?)
}
