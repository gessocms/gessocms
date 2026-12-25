//! The door for support: an owner lets a named person in for a limited time.
//!
//! Such a visitor never is an owner, so nothing that counts owners sees them,
//! and settings, people, backups and keys stay shut. [`crate::sessions::find`]
//! refuses them from the minute the time is over; [`sweep`] only tidies up.

use crate::sessions::Asked;
use crate::users::Audit;
use crate::{audit, now_ms, DbError};
use gesso_core::roles::{Access, Role};
use sqlx::SqlitePool;

/// The longest visit.
pub const MOST_HOURS: u32 = 7 * 24;
/// Visits [`list`] returns.
const SHOWN: i64 = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// Read pages, entries, files and forms, as a viewer does.
    Look,
    /// Change and publish pages, and change the design.
    Change,
}

impl Level {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Look => "look",
            Self::Change => "change",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        [Self::Look, Self::Change]
            .into_iter()
            .find(|level| level.as_str() == text)
    }

    pub fn access(self) -> Access {
        match self {
            Self::Look => Access {
                role: Role::Viewer,
                design: false,
            },
            Self::Change => Access {
                role: Role::Editor,
                design: true,
            },
        }
    }
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Visit {
    pub id: String,
    pub name: String,
    pub reason: String,
    pub level: String,
    /// Who opened the door. `None` when that person has left.
    pub made_by: Option<String>,
    pub created_at: i64,
    pub until: i64,
    /// When the person came in.
    pub opened_at: Option<i64>,
    /// Of the activity log.
    pub user_id: Option<String>,
    pub ended_at: Option<i64>,
}

const COLUMNS: &str = "v.id, v.name, v.reason, v.level,
     (SELECT COALESCE(display_name, name) FROM users WHERE id = v.made_by) AS made_by,
     v.created_at, v.until, v.opened_at, v.user_id, v.ended_at";

pub struct New<'a> {
    pub name: &'a str,
    pub reason: &'a str,
    pub level: Level,
    pub token: &'a [u8],
    pub until: i64,
}

/// Open the door. `by` is an owner, which the caller has checked.
pub async fn open(
    pool: &SqlitePool,
    asked: Asked<'_>,
    new: &New<'_>,
    by: Audit<'_>,
) -> Result<String, DbError> {
    let mut tx = asked.begin(pool).await?;
    let id: String = sqlx::query_scalar(
        "INSERT INTO support_visits (name, reason, level, token_hash, made_by, created_at, until)
         VALUES (?, ?, ?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(new.name)
    .bind(new.reason)
    .bind(new.level.as_str())
    .bind(new.token)
    .bind(by.actor)
    .bind(now_ms())
    .bind(new.until)
    .fetch_one(&mut *tx)
    .await?;
    let hours = (new.until - now_ms() + 1_800_000) / 3_600_000;
    let detail = format!(
        "{}, {}, for {}: {}",
        new.name,
        match new.level {
            Level::Look => "only look",
            Level::Change => "look and change",
        },
        audit::counted(usize::try_from(hours).unwrap_or(0), "hour"),
        new.reason
    );
    audit::record(
        &mut *tx,
        "support.open",
        by.actor,
        Some(&id),
        by.ip,
        Some(&detail),
    )
    .await?;
    tx.commit().await?;
    Ok(id)
}

/// The visit a link is for, while it opens something.
pub async fn of_link(
    db: impl sqlx::SqliteExecutor<'_>,
    token: &[u8],
    now: i64,
) -> Result<Option<Visit>, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM support_visits v
         WHERE v.token_hash = ? AND v.until > ? AND v.ended_at IS NULL"
    )))
    .bind(token)
    .bind(now)
    .fetch_optional(db)
    .await?)
}

/// Use the link: an account and a session that both end with the visit.
/// `None` when it opens nothing, or not any more. Also returns the owners.
pub async fn enter(
    pool: &SqlitePool,
    token: &[u8],
    session: &[u8],
    device: &str,
    ip: &str,
) -> Result<Option<(Visit, Vec<String>)>, DbError> {
    let mut tx = crate::begin_immediate(pool).await?;
    let now = now_ms();
    let Some(mut visit) = of_link(&mut *tx, token, now).await? else {
        return Ok(None);
    };
    let level = Level::parse(&visit.level).ok_or(DbError::NotFound)?;
    let access = level.access();
    let user = gesso_core::content::new_id();
    let shown = shown_as(&visit.name);
    sqlx::query(
        "INSERT INTO users (id, name, display_name, role, may_design, created_at, visits_until)
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&user)
    .bind(free_name(&mut tx, &shown).await?)
    .bind(&shown)
    .bind(access.role.as_str())
    .bind(access.design)
    .bind(now)
    .bind(visit.until)
    .execute(&mut *tx)
    .await?;
    // An owner gave this link to one person, and it worked once. That stands
    // for the second step the role may need.
    sqlx::query(
        "INSERT INTO sessions (token_hash, user_id, created_at, expires_at, device, strong, method)
         VALUES (?, ?, ?, ?, ?, 1, 'support')",
    )
    .bind(session)
    .bind(&user)
    .bind(now)
    .bind(visit.until)
    .bind(device)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE support_visits SET token_hash = NULL, opened_at = ?, user_id = ? WHERE id = ?",
    )
    .bind(now)
    .bind(&user)
    .bind(&visit.id)
    .execute(&mut *tx)
    .await?;
    audit::record(
        &mut *tx,
        "support.enter",
        Some(&user),
        Some(&visit.id),
        Some(ip),
        Some(&visit.reason),
    )
    .await?;
    let owners = sqlx::query_scalar("SELECT id FROM users WHERE role = 'owner' ORDER BY id")
        .fetch_all(&mut *tx)
        .await?;
    tx.commit().await?;
    visit.user_id = Some(user);
    visit.opened_at = Some(now);
    Ok(Some((visit, owners)))
}

/// How people see a visitor beside the names of members.
pub fn shown_as(name: &str) -> String {
    format!("{name} (support)")
}

/// Accounts have different names. The same person can be let in again while
/// they are in, and a member can be called that.
async fn free_name(tx: &mut crate::Tx, shown: &str) -> Result<String, DbError> {
    let mut name = shown.to_owned();
    for n in 2.. {
        let taken: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM users WHERE name = ?)")
            .bind(&name)
            .fetch_one(&mut **tx)
            .await?;
        if !taken {
            break;
        }
        name = format!("{shown} {n}");
    }
    Ok(name)
}

pub async fn list(pool: &SqlitePool) -> Result<Vec<Visit>, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM support_visits v ORDER BY v.created_at DESC, v.id LIMIT ?"
    )))
    .bind(SHOWN)
    .fetch_all(pool)
    .await?)
}

/// Shut the door now, whether or not somebody is in.
pub async fn end(
    pool: &SqlitePool,
    asked: Asked<'_>,
    id: &str,
    by: Audit<'_>,
) -> Result<(), DbError> {
    let mut tx = asked.begin(pool).await?;
    let open: Option<i64> =
        sqlx::query_scalar("SELECT 1 FROM support_visits WHERE id = ? AND ended_at IS NULL")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
    if open.is_none() {
        return Err(DbError::NotFound);
    }
    end_in(&mut tx, id, by).await?;
    tx.commit().await?;
    Ok(())
}

/// The visitor leaves by themselves.
pub async fn leave(pool: &SqlitePool, user: &str, ip: &str) -> Result<(), DbError> {
    let mut tx = crate::begin_immediate(pool).await?;
    let id: Option<String> =
        sqlx::query_scalar("SELECT id FROM support_visits WHERE user_id = ? AND ended_at IS NULL")
            .bind(user)
            .fetch_optional(&mut *tx)
            .await?;
    if let Some(id) = id {
        let by = Audit {
            actor: Some(user),
            ip: Some(ip),
        };
        end_in(&mut tx, &id, by).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Preview links they made go with the account, as with every member, and so
/// does what they planned.
async fn end_in(tx: &mut crate::Tx, id: &str, by: Audit<'_>) -> Result<(), DbError> {
    audit::record(&mut **tx, "support.end", by.actor, Some(id), by.ip, None).await?;
    let user: Option<String> =
        sqlx::query_scalar("SELECT user_id FROM support_visits WHERE id = ?")
            .bind(id)
            .fetch_one(&mut **tx)
            .await?;
    if let Some(user) = user {
        crate::schedules::end_of(tx, &user, None).await?;
    }
    sqlx::query("DELETE FROM users WHERE id = (SELECT user_id FROM support_visits WHERE id = ?)")
        .bind(id)
        .execute(&mut **tx)
        .await?;
    sqlx::query("UPDATE support_visits SET token_hash = NULL, ended_at = ? WHERE id = ?")
        .bind(now_ms())
        .bind(id)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

/// Shut every door `owner` opened. Called when they stop being one.
pub(crate) async fn end_by(tx: &mut crate::Tx, owner: &str) -> Result<(), DbError> {
    let open: Vec<String> =
        sqlx::query_scalar("SELECT id FROM support_visits WHERE made_by = ? AND ended_at IS NULL")
            .bind(owner)
            .fetch_all(&mut **tx)
            .await?;
    for id in open {
        let nobody = Audit {
            actor: None,
            ip: None,
        };
        end_in(tx, &id, nobody).await?;
    }
    Ok(())
}

/// Tidy up after visits whose time is over. When the next one ends.
pub async fn sweep(pool: &SqlitePool, now: i64) -> Result<Option<i64>, DbError> {
    let over: Vec<String> =
        sqlx::query_scalar("SELECT id FROM support_visits WHERE ended_at IS NULL AND until <= ?")
            .bind(now)
            .fetch_all(pool)
            .await?;
    if !over.is_empty() {
        let mut tx = crate::begin_immediate(pool).await?;
        for id in over {
            let nobody = Audit {
                actor: None,
                ip: None,
            };
            end_in(&mut tx, &id, nobody).await?;
        }
        tx.commit().await?;
    }
    Ok(
        sqlx::query_scalar("SELECT min(until) FROM support_visits WHERE ended_at IS NULL")
            .fetch_one(pool)
            .await?,
    )
}

/// Whether this account belongs to a visitor. Those have no place among the
/// members, and nobody gives them another role.
pub(crate) async fn is_visitor(
    db: impl sqlx::SqliteExecutor<'_>,
    user: &str,
) -> Result<bool, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM users WHERE id = ? AND visits_until IS NOT NULL)",
    )
    .bind(user)
    .fetch_one(db)
    .await?)
}

/// Whether this is the account of a visitor whose time is over, and that
/// [`sweep`] has not removed yet.
pub async fn is_over(
    db: impl sqlx::SqliteExecutor<'_>,
    user: &str,
    now: i64,
) -> Result<bool, DbError> {
    Ok(
        sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM users WHERE id = ? AND visits_until <= ?)",
        )
        .bind(user)
        .bind(now)
        .fetch_one(db)
        .await?,
    )
}

/// The accounts of everybody who is in at the moment.
pub async fn visitors(pool: &SqlitePool) -> Result<Vec<String>, DbError> {
    Ok(
        sqlx::query_scalar("SELECT id FROM users WHERE visits_until IS NOT NULL")
            .fetch_all(pool)
            .await?,
    )
}

/// Write down that a visitor looked at something: `subject` is a page or an
/// item, `place` anything else. Again within half an hour is the same row.
pub async fn note_look(
    pool: &SqlitePool,
    user: &str,
    subject: Option<&str>,
    place: Option<&str>,
    ip: &str,
) -> Result<(), DbError> {
    let mut tx = crate::begin_immediate(pool).await?;
    let now = now_ms();
    let again = sqlx::query(
        "UPDATE audit_log SET since = COALESCE(since, at), at = ?1, edits = edits + 1
         WHERE id = (SELECT id FROM audit_log WHERE event = 'support.look' AND actor = ?2
             AND subject IS ?3 AND detail IS ?4 AND ip IS ?5 AND at > ?1 - ?6
             ORDER BY id DESC LIMIT 1)",
    )
    .bind(now)
    .bind(user)
    .bind(subject)
    .bind(place)
    .bind(ip)
    .bind(audit::SITTING_MS)
    .execute(&mut *tx)
    .await?;
    if again.rows_affected() == 0 {
        audit::record(
            &mut *tx,
            "support.look",
            Some(user),
            subject,
            Some(ip),
            place,
        )
        .await?;
    }
    tx.commit().await?;
    Ok(())
}
