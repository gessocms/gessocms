//! Apps that work on a site for a person: their connections, the codes that
//! start them, and how much they may ask.
//!
//! Callers pass SHA-256 hashes; what an app shows never reaches the database.
//! Nothing here runs on its own. A connection that ended counts as gone when
//! it is read, and its row is removed when somebody makes a new one.

use crate::own_roles::{self, rights_columns, Rights, RightsRow};
use crate::sessions::Asked;
use crate::users::parse_role;
use crate::{audit, DbError};
use gesso_core::content::new_id;
use gesso_core::roles::{Access, Permission, Role};
use serde::{Deserialize, Serialize};
use sqlx::{SqliteConnection, SqlitePool};

const MINUTE: i64 = 60_000;
const DAY: i64 = 24 * 60 * MINUTE;
/// An app nobody used for this long has to ask again.
pub const UNUSED: i64 = 90 * DAY;
/// How long the tokens before the last renewal still work. An answer can get
/// lost on the way, and an app can have more than one request under way.
pub const GRACE: i64 = MINUTE;
/// How long an app has to pick up what a person agreed to.
pub const CODE_TTL: i64 = 5 * MINUTE;
/// A key that ended stays in the list for this long, to say so.
const ENDED_KEY: i64 = 30 * DAY;
/// Most connections of one person that work at the same time.
pub const MAX_PER_PERSON: i64 = 50;
const MAX_CODES: i64 = 20;
/// How many connections of other people one answer lists.
pub const PAGE: usize = 100;

/// Conditions on a connection `c`, with the time as `?1` and [`UNUSED`] as
/// `?2`: it works, and it is in the list. Keys for the API have a list of their
/// own, see [`crate::api_keys`].
macro_rules! works {
    () => {
        "(c.kind = 'app' AND coalesce(c.last_used_at, c.created_at) > ?1 - ?2
          OR c.kind = 'key' AND coalesce(c.expires_at > ?1, 1))"
    };
}
macro_rules! listed {
    () => {
        concat!(
            "SELECT c.id, c.kind, c.name, c.client_id, c.host, c.level, c.user_id,
                coalesce(u.display_name, u.name) AS person, ",
            rights_columns!(),
            ", c.created_at, c.last_used_at,
                iif(c.kind = 'key', c.expires_at, NULL) AS ends_at, c.strong,
                (SELECT value FROM meta WHERE key = 'two_factor_roles') AS policy
         FROM ai_connections c JOIN users u ON u.id = c.user_id
              JOIN person_rights r ON r.user_id = u.id
         WHERE c.scopes IS NULL
           AND (c.kind = 'key' OR coalesce(c.last_used_at, c.created_at) > ?1 - ?2)"
        )
    };
}

/// How far a connection goes. The person's own permissions limit it further on
/// every call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// Read content.
    Look,
    /// Also suggest changes, which a person keeps or discards.
    Suggest,
    /// Also publish what a person has kept.
    Publish,
}

impl Level {
    pub const ALL: [Level; 3] = [Level::Look, Level::Suggest, Level::Publish];

    pub fn as_str(self) -> &'static str {
        match self {
            Level::Look => "look",
            Level::Suggest => "suggest",
            Level::Publish => "publish",
        }
    }

    pub fn parse(name: &str) -> Option<Level> {
        Level::ALL.into_iter().find(|level| level.as_str() == name)
    }

    /// What a person needs to give this level away.
    pub fn needs(self) -> Option<Permission> {
        match self {
            Level::Look => None,
            Level::Suggest => Some(Permission::Edit),
            Level::Publish => Some(Permission::Publish),
        }
    }

    /// The highest level up to this one that someone with this access may give.
    pub fn within(self, access: Access) -> Level {
        Level::ALL
            .into_iter()
            .rev()
            .filter(|level| *level <= self)
            .find(|level| level.needs().is_none_or(|need| access.can(need)))
            .unwrap_or(Level::Look)
    }
}

/// The connection behind a token, with the person as they are now.
#[derive(Debug, Clone)]
pub struct Connected {
    pub id: String,
    pub site_id: String,
    pub name: String,
    /// What was agreed to. See [`Level::within`].
    pub level: Level,
    pub user_id: String,
    pub user_name: String,
    pub rights: Rights,
    pub strong: bool,
    /// The person's role asks for a second step now, and had none then.
    pub needs_two_factor: bool,
    pub last_used_at: Option<i64>,
}

#[derive(sqlx::FromRow)]
struct ConnectedRow {
    id: String,
    site_id: String,
    name: String,
    level: String,
    user_id: String,
    user_name: String,
    #[sqlx(flatten)]
    rights: RightsRow,
    strong: bool,
    policy: Option<String>,
    last_used_at: Option<i64>,
}

/// The role of the person asks for a second step, and they agreed without one.
/// It works again when they confirm it with one, or the rule goes.
pub(crate) fn is_stopped(strong: bool, policy: Option<&str>, role: Role) -> bool {
    !strong && crate::two_factor::covers(policy, role)
}

macro_rules! connected {
    ($rest:expr) => {
        concat!(
            "SELECT c.id, c.site_id, c.name, c.level, u.id AS user_id, u.name AS user_name, ",
            rights_columns!(),
            ", c.strong,
                    (SELECT value FROM meta WHERE key = 'two_factor_roles') AS policy,
                    c.last_used_at
             FROM ai_connections c JOIN users u ON u.id = c.user_id
                  JOIN person_rights r ON r.user_id = u.id
             WHERE ",
            $rest
        )
    };
}

fn to_connected(r: ConnectedRow) -> Option<Connected> {
    let rights = Rights::from(r.rights);
    Some(Connected {
        level: Level::parse(&r.level)?,
        needs_two_factor: is_stopped(r.strong, r.policy.as_deref(), rights.role),
        id: r.id,
        site_id: r.site_id,
        name: r.name,
        user_id: r.user_id,
        user_name: r.user_name,
        rights,
        strong: r.strong,
        last_used_at: r.last_used_at,
    })
}

/// Hot path: one indexed query. Ended connections and tokens miss, and keys
/// for the API.
pub async fn lookup(
    pool: &SqlitePool,
    token_hash: &[u8],
    now: i64,
) -> Result<Option<Connected>, DbError> {
    let row: Option<ConnectedRow> = sqlx::query_as(connected!(
        "(c.token_hash = ?1 OR (c.old_token_hash = ?1 AND c.rotated_at > ?2 - ?3))
           AND (c.expires_at IS NULL OR c.expires_at > ?2) AND c.scopes IS NULL
           AND (c.kind = 'key' OR coalesce(c.last_used_at, c.created_at) > ?2 - ?4)"
    ))
    .bind(token_hash)
    .bind(now)
    .bind(GRACE)
    .bind(UNUSED)
    .fetch_optional(pool)
    .await?;
    Ok(row.and_then(to_connected))
}

/// The same by its id, for something else that proves who is asking.
pub async fn by_id_in(
    conn: &mut SqliteConnection,
    id: &str,
    now: i64,
) -> Result<Option<Connected>, DbError> {
    let row: Option<ConnectedRow> = sqlx::query_as(connected!(concat!("c.id = ?3 AND ", works!())))
        .bind(now)
        .bind(UNUSED)
        .bind(id)
        .fetch_optional(conn)
        .await?;
    Ok(row.and_then(to_connected))
}

/// Whether the connection is there still, and its person may do what they could
/// when it was looked up. Asked in the transaction of a write.
pub async fn unchanged_in(
    conn: &mut SqliteConnection,
    id: &str,
    user_id: &str,
    rights: &Rights,
) -> Result<bool, DbError> {
    let there: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM ai_connections WHERE id = ? AND user_id = ?)",
    )
    .bind(id)
    .bind(user_id)
    .fetch_one(&mut *conn)
    .await?;
    Ok(there && own_roles::rights_in(conn, user_id).await?.as_ref() == Some(rights))
}

/// How much one connection may ask.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Limits {
    pub per_minute: i64,
    pub per_day: i64,
    /// Edits in one call.
    pub edits: i64,
    /// Size of one request.
    pub kilobytes: i64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            per_minute: 60,
            per_day: 1_000,
            edits: 100,
            kilobytes: 256,
        }
    }
}

const LIMITS: &str = "ai_connection_limits";

pub async fn limits(pool: &SqlitePool) -> Result<Limits, DbError> {
    let saved = crate::meta::get(pool, LIMITS).await?;
    Ok(saved
        .and_then(|saved| serde_json::from_str(&saved).ok())
        .unwrap_or_default())
}

pub async fn set_limits_in(conn: &mut SqliteConnection, limits: &Limits) -> Result<(), DbError> {
    crate::meta::set(conn, LIMITS, Some(&serde_json::to_string(limits)?)).await
}

/// Which limit a call ran into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spent {
    Minute,
    Day,
}

/// Count one call. A refused call is not counted and writes nothing.
pub async fn count_call(
    pool: &SqlitePool,
    id: &str,
    now: i64,
    limits: &Limits,
) -> Result<Result<(), Spent>, DbError> {
    let (minute, day) = (now / MINUTE, now / DAY);
    let used: Option<(i64, i64)> = sqlx::query_as(
        "SELECT iif(minute = ?2, minute_calls, 0), iif(day = ?3, day_calls, 0)
         FROM ai_connections WHERE id = ?1",
    )
    .bind(id)
    .bind(minute)
    .bind(day)
    .fetch_optional(pool)
    .await?;
    let Some((in_minute, in_day)) = used else {
        return Err(DbError::NotFound);
    };
    if in_day >= limits.per_day {
        return Ok(Err(Spent::Day));
    }
    if in_minute >= limits.per_minute {
        return Ok(Err(Spent::Minute));
    }
    // Two calls at once can both have seen the last free place, so the write
    // asks again.
    let counted = sqlx::query(
        "UPDATE ai_connections
         SET minute_calls = iif(minute = ?2, minute_calls, 0) + 1, minute = ?2,
             day_calls = iif(day = ?3, day_calls, 0) + 1, day = ?3, last_used_at = ?4
         WHERE id = ?1 AND iif(minute = ?2, minute_calls, 0) < ?5
           AND iif(day = ?3, day_calls, 0) < ?6",
    )
    .bind(id)
    .bind(minute)
    .bind(day)
    .bind(now)
    .bind(limits.per_minute)
    .bind(limits.per_day)
    .execute(&mut *crate::turn(pool).await?)
    .await?;
    Ok(if counted.rows_affected() == 1 {
        Ok(())
    } else {
        Err(Spent::Minute)
    })
}

/// Remember that a connection was used. Once a minute is enough.
pub async fn touch(
    pool: &SqlitePool,
    id: &str,
    last: Option<i64>,
    now: i64,
) -> Result<(), DbError> {
    if last.is_some_and(|at| at > now - MINUTE) {
        return Ok(());
    }
    sqlx::query("UPDATE ai_connections SET last_used_at = ? WHERE id = ?")
        .bind(now)
        .bind(id)
        .execute(&mut *crate::turn(pool).await?)
        .await?;
    Ok(())
}

/// What a person agreed to on the consent page.
pub struct NewCode<'a> {
    pub code_hash: &'a [u8],
    pub site_id: &'a str,
    pub user_id: &'a str,
    pub name: &'a str,
    pub client_id: &'a str,
    pub host: &'a str,
    pub redirect_uri: &'a str,
    pub challenge: &'a str,
    pub level: Level,
    pub strong: bool,
    /// End what this person already has with this app.
    pub replaces: bool,
}

pub async fn add_code(
    pool: &SqlitePool,
    asked: Asked<'_>,
    code: &NewCode<'_>,
    now: i64,
) -> Result<(), DbError> {
    let mut tx = asked.begin(pool).await?;
    sqlx::query("DELETE FROM ai_codes WHERE expires_at <= ?")
        .bind(now)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "DELETE FROM ai_codes WHERE user_id = ?1 AND rowid NOT IN
           (SELECT rowid FROM ai_codes WHERE user_id = ?1 ORDER BY rowid DESC LIMIT ?2)",
    )
    .bind(code.user_id)
    .bind(MAX_CODES - 1)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO ai_codes (code_hash, site_id, user_id, name, client_id, host, redirect_uri,
           challenge, level, strong, replaces, expires_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(code.code_hash)
    .bind(code.site_id)
    .bind(code.user_id)
    .bind(code.name)
    .bind(code.client_id)
    .bind(code.host)
    .bind(code.redirect_uri)
    .bind(code.challenge)
    .bind(code.level.as_str())
    .bind(code.strong)
    .bind(code.replaces)
    .bind(now + CODE_TTL)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// The first tokens of a new connection, as hashes.
pub struct FirstTokens<'a> {
    pub token_hash: &'a [u8],
    pub expires_at: i64,
    pub family: &'a str,
    pub refresh_hash: &'a [u8],
    pub rotation_key: &'a [u8],
}

/// What an app shows to pick up a connection.
pub struct Pickup<'a> {
    pub code_hash: &'a [u8],
    pub client_id: &'a str,
    pub redirect_uri: &'a str,
    /// SHA-256 of the verifier, as the app sent it before.
    pub challenge: &'a str,
}

/// A connection that was just made.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Made {
    pub id: String,
    pub user_id: String,
    pub name: String,
    /// Both empty for a key.
    pub client_id: String,
    pub host: String,
    pub level: String,
}

/// What became of a code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PickedUp {
    Made(Made),
    /// The person has [`MAX_PER_PERSON`] connections.
    Full,
    /// The code is unknown, ended or used, or belongs to another request.
    Nothing,
}

#[derive(sqlx::FromRow)]
struct CodeRow {
    site_id: String,
    user_id: String,
    name: String,
    client_id: String,
    host: String,
    redirect_uri: String,
    challenge: String,
    level: String,
    strong: bool,
    replaces: bool,
    connection_id: Option<String>,
}

/// Turn a code into a connection, once.
pub async fn pick_up(
    pool: &SqlitePool,
    shown: &Pickup<'_>,
    first: &FirstTokens<'_>,
    ip: Option<&str>,
    now: i64,
) -> Result<PickedUp, DbError> {
    let mut tx = crate::begin_immediate(pool).await?;
    let code: Option<CodeRow> = sqlx::query_as(
        "SELECT site_id, user_id, name, client_id, host, redirect_uri, challenge, level, strong,
                replaces, connection_id
         FROM ai_codes WHERE code_hash = ? AND expires_at > ?",
    )
    .bind(shown.code_hash)
    .bind(now)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(code) = code else {
        return Ok(PickedUp::Nothing);
    };
    if let Some(made) = &code.connection_id {
        // Two have the same code, and one of them must not.
        end_in(&mut tx, made, "connection.end_reuse", None, ip).await?;
        tx.commit().await?;
        return Ok(PickedUp::Nothing);
    }
    if code.client_id != shown.client_id
        || code.redirect_uri != shown.redirect_uri
        || code.challenge != shown.challenge
    {
        return Ok(PickedUp::Nothing);
    }
    if code.replaces {
        let app = OfApp {
            site_id: &code.site_id,
            user_id: &code.user_id,
            client_id: &code.client_id,
            host: &code.host,
        };
        for one in app.connections(&mut tx, now).await? {
            end_in(
                &mut tx,
                &one.id,
                "connection.replace",
                Some(&code.user_id),
                ip,
            )
            .await?;
        }
    }
    if !make_room_in(&mut tx, &code.user_id, now).await? {
        return Ok(PickedUp::Full);
    }
    let id = new_id();
    sqlx::query(
        "INSERT INTO ai_connections (id, site_id, user_id, kind, name, client_id, host, level,
           strong, token_hash, expires_at, family, refresh_hash, rotation_key, created_at)
         VALUES (?, ?, ?, 'app', ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(&code.site_id)
    .bind(&code.user_id)
    .bind(&code.name)
    .bind(&code.client_id)
    .bind(&code.host)
    .bind(&code.level)
    .bind(code.strong)
    .bind(first.token_hash)
    .bind(first.expires_at)
    .bind(first.family)
    .bind(first.refresh_hash)
    .bind(first.rotation_key)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    sqlx::query("UPDATE ai_codes SET connection_id = ? WHERE code_hash = ?")
        .bind(&id)
        .bind(shown.code_hash)
        .execute(&mut *tx)
        .await?;
    let made = Made {
        id,
        user_id: code.user_id,
        name: code.name,
        client_id: code.client_id,
        host: code.host,
        level: code.level,
    };
    let detail = format!("{} ({}), {}", made.name, made.host, made.level);
    audit::record(
        &mut *tx,
        "connection.create",
        Some(&made.user_id),
        Some(&made.id),
        ip,
        Some(&detail),
    )
    .await?;
    tx.commit().await?;
    Ok(PickedUp::Made(made))
}

/// One app as one person has it: described at the same address, and signed in
/// through the same host.
pub struct OfApp<'a> {
    pub site_id: &'a str,
    pub user_id: &'a str,
    pub client_id: &'a str,
    pub host: &'a str,
}

/// A connection that somebody could replace.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Earlier {
    pub id: String,
    pub created_at: i64,
    pub last_used_at: Option<i64>,
}

impl OfApp<'_> {
    /// Its connections that work, the newest first.
    pub async fn connections(
        &self,
        conn: &mut SqliteConnection,
        now: i64,
    ) -> Result<Vec<Earlier>, DbError> {
        Ok(sqlx::query_as(concat!(
            "SELECT c.id, c.created_at, c.last_used_at FROM ai_connections c
             WHERE c.kind = 'app' AND c.user_id = ?3 AND c.site_id = ?4 AND c.client_id = ?5
               AND c.host = ?6 AND ",
            works!(),
            " ORDER BY c.created_at DESC"
        ))
        .bind(now)
        .bind(UNUSED)
        .bind(self.user_id)
        .bind(self.site_id)
        .bind(self.client_id)
        .bind(self.host)
        .fetch_all(conn)
        .await?)
    }
}

/// How many connections of a person have not ended. Those that stopped for a
/// time are counted, because they can come back.
pub async fn count(conn: &mut SqliteConnection, user_id: &str, now: i64) -> Result<i64, DbError> {
    Ok(sqlx::query_scalar(concat!(
        "SELECT count(*) FROM ai_connections c WHERE c.user_id = ?3 AND ",
        works!()
    ))
    .bind(now)
    .bind(UNUSED)
    .bind(user_id)
    .fetch_one(conn)
    .await?)
}

/// How many connections a person has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Own {
    pub working: i64,
    /// See [`Listed::is_stopped`].
    pub stopped: i64,
}

pub async fn own(pool: &SqlitePool, user_id: &str, now: i64) -> Result<Own, DbError> {
    let row: Option<(i64, i64, String, Option<String>)> = sqlx::query_as(concat!(
        "SELECT count(c.id), count(iif(c.strong, NULL, c.id)), u.role,
                (SELECT value FROM meta WHERE key = 'two_factor_roles')
         FROM users u LEFT JOIN ai_connections c ON c.user_id = u.id AND ",
        works!(),
        " WHERE u.id = ?3 GROUP BY u.id"
    ))
    .bind(now)
    .bind(UNUSED)
    .bind(user_id)
    .fetch_optional(pool)
    .await?;
    let (all, weak, role, policy) = row.ok_or(DbError::NotFound)?;
    let stopped = match parse_role(&role) {
        Some(role) if is_stopped(false, policy.as_deref(), role) => weak,
        _ => 0,
    };
    Ok(Own {
        working: all - stopped,
        stopped,
    })
}

/// What the renewal of a connection needs to know about it.
pub struct Renewal {
    pub id: String,
    pub rotation_key: Vec<u8>,
    pub level: String,
}

#[derive(sqlx::FromRow)]
struct RenewalRow {
    id: String,
    rotation_key: Vec<u8>,
    level: String,
    refresh_hash: Vec<u8>,
    old_refresh_hash: Option<Vec<u8>>,
    rotated_at: i64,
    client_id: String,
    strong: bool,
    role: String,
    policy: Option<String>,
}

/// The connection of a renewal token, if the app shows the last one or, for a
/// moment, the one before. Any older one ends the connection. One that is
/// stopped is not renewed, so that the app asks the person again.
pub async fn renewable(
    pool: &SqlitePool,
    family: &str,
    refresh_hash: &[u8],
    client_id: &str,
    ip: Option<&str>,
    now: i64,
) -> Result<Option<Renewal>, DbError> {
    let row: Option<RenewalRow> = sqlx::query_as(
        "SELECT c.id, c.rotation_key, c.level, c.refresh_hash, c.old_refresh_hash, c.rotated_at,
                c.client_id, c.strong, u.role,
                (SELECT value FROM meta WHERE key = 'two_factor_roles') AS policy
         FROM ai_connections c JOIN users u ON u.id = c.user_id
         WHERE c.family = ? AND coalesce(c.last_used_at, c.created_at) > ? - ?",
    )
    .bind(family)
    .bind(now)
    .bind(UNUSED)
    .fetch_optional(pool)
    .await?;
    let Some(row) = row.filter(|row| row.client_id == client_id) else {
        return Ok(None);
    };
    let before = row.old_refresh_hash.as_deref();
    let again = before == Some(refresh_hash) && row.rotated_at > now - GRACE;
    if row.refresh_hash == refresh_hash || again {
        let role = parse_role(&row.role);
        let works = role.is_some_and(|role| !is_stopped(row.strong, row.policy.as_deref(), role));
        return Ok(works.then_some(Renewal {
            id: row.id,
            rotation_key: row.rotation_key,
            level: row.level,
        }));
    }
    let mut tx = crate::begin_immediate(pool).await?;
    end_in(&mut tx, &row.id, "connection.end_reuse", None, ip).await?;
    tx.commit().await?;
    Ok(None)
}

/// Put the next tokens in place of the ones shown. The same renewal again, by
/// an app that lost the answer, changes nothing. False when the connection
/// ended or moved on in the meantime.
pub async fn renew(
    pool: &SqlitePool,
    id: &str,
    shown: &[u8],
    next: &[u8],
    token_hash: &[u8],
    expires_at: i64,
    now: i64,
) -> Result<bool, DbError> {
    let mut tx = crate::begin_immediate(pool).await?;
    let renewed = sqlx::query(
        "UPDATE ai_connections
         SET old_refresh_hash = refresh_hash, refresh_hash = ?3,
             old_token_hash = token_hash, token_hash = ?4, expires_at = ?5,
             rotated_at = ?6, last_used_at = ?6
         WHERE id = ?1 AND refresh_hash = ?2",
    )
    .bind(id)
    .bind(shown)
    .bind(next)
    .bind(token_hash)
    .bind(expires_at)
    .bind(now)
    .execute(&mut *tx)
    .await?
    .rows_affected()
        == 1;
    let same = renewed
        || sqlx::query_scalar::<_, i64>(
            "SELECT 1 FROM ai_connections WHERE id = ? AND refresh_hash = ? AND old_refresh_hash = ?",
        )
        .bind(id)
        .bind(next)
        .bind(shown)
        .fetch_optional(&mut *tx)
        .await?
        .is_some();
    tx.commit().await?;
    Ok(same)
}

/// A key somebody makes for an app that cannot sign in.
pub struct NewKey<'a> {
    pub site_id: &'a str,
    pub user_id: &'a str,
    pub name: &'a str,
    pub level: Level,
    pub strong: bool,
    pub token_hash: &'a [u8],
    pub expires_at: Option<i64>,
}

/// `None` when the person has [`MAX_PER_PERSON`] connections.
pub async fn add_key(
    pool: &SqlitePool,
    asked: Asked<'_>,
    key: &NewKey<'_>,
    ip: Option<&str>,
    now: i64,
) -> Result<Option<Made>, DbError> {
    let mut tx = asked.begin(pool).await?;
    if !make_room_in(&mut tx, key.user_id, now).await? {
        return Ok(None);
    }
    let id = new_id();
    sqlx::query(
        "INSERT INTO ai_connections (id, site_id, user_id, kind, name, level, strong, token_hash,
           expires_at, created_at) VALUES (?, ?, ?, 'key', ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(key.site_id)
    .bind(key.user_id)
    .bind(key.name)
    .bind(key.level.as_str())
    .bind(key.strong)
    .bind(key.token_hash)
    .bind(key.expires_at)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    let detail = format!("{} (key), {}", key.name, key.level.as_str());
    audit::record(
        &mut *tx,
        "connection.create",
        Some(key.user_id),
        Some(&id),
        ip,
        Some(&detail),
    )
    .await?;
    tx.commit().await?;
    Ok(Some(Made {
        id,
        user_id: key.user_id.to_owned(),
        name: key.name.to_owned(),
        client_id: String::new(),
        host: String::new(),
        level: key.level.as_str().to_owned(),
    }))
}

/// Remove what ended. False when the person has as many as anybody may.
pub(crate) async fn make_room_in(
    conn: &mut SqliteConnection,
    user_id: &str,
    now: i64,
) -> Result<bool, DbError> {
    sqlx::query(
        "DELETE FROM ai_connections WHERE
           (kind = 'app' AND coalesce(last_used_at, created_at) <= ?1 - ?2)
           OR (kind = 'key' AND expires_at <= ?1 - ?3)",
    )
    .bind(now)
    .bind(UNUSED)
    .bind(ENDED_KEY)
    .execute(&mut *conn)
    .await?;
    Ok(count(conn, user_id, now).await? < MAX_PER_PERSON)
}

/// One line of the list.
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Listed {
    pub id: String,
    pub kind: String,
    pub name: String,
    #[serde(skip)]
    pub client_id: String,
    pub host: String,
    pub level: String,
    #[serde(skip)]
    pub user_id: String,
    pub person: String,
    #[serde(skip)]
    #[sqlx(flatten)]
    rights: RightsRow,
    pub created_at: i64,
    pub last_used_at: Option<i64>,
    /// When a key ends. An app renews its tokens itself.
    pub ends_at: Option<i64>,
    #[serde(skip)]
    pub strong: bool,
    #[serde(skip)]
    pub policy: Option<String>,
}

impl Listed {
    /// The role of the person asks for two-step sign-in now, and they
    /// connected this without.
    pub fn is_stopped(&self) -> bool {
        is_stopped(self.strong, self.policy.as_deref(), self.rights().role)
    }

    /// What its person may do now.
    pub fn rights(&self) -> Rights {
        self.rights.clone().into()
    }
}

/// All connections of one person that work, and their keys that ended a short
/// time ago.
pub async fn of_person(pool: &SqlitePool, user_id: &str, now: i64) -> Result<Vec<Listed>, DbError> {
    Ok(sqlx::query_as(concat!(
        listed!(),
        " AND c.user_id = ?3 ORDER BY c.created_at DESC, c.id DESC"
    ))
    .bind(now)
    .bind(UNUSED)
    .bind(user_id)
    .fetch_all(pool)
    .await?)
}

/// The same of everybody else, [`PAGE`] at a time and one more if there is
/// one. `after` is the time and the id of the last one somebody has.
pub async fn of_others(
    pool: &SqlitePool,
    user_id: &str,
    after: Option<(i64, &str)>,
    now: i64,
) -> Result<Vec<Listed>, DbError> {
    let (at, id) = after.unwrap_or((i64::MAX, ""));
    Ok(sqlx::query_as(concat!(
        listed!(),
        " AND c.user_id <> ?3 AND (c.created_at, c.id) < (?4, ?5)
         ORDER BY c.created_at DESC, c.id DESC LIMIT ?6"
    ))
    .bind(now)
    .bind(UNUSED)
    .bind(user_id)
    .bind(at)
    .bind(id)
    .bind(PAGE as i64 + 1)
    .fetch_all(pool)
    .await?)
}

/// End a connection. `owner` limits it to one person's own. False when there
/// is none.
pub async fn end(
    pool: &SqlitePool,
    asked: Asked<'_>,
    id: &str,
    owner: Option<&str>,
    actor: Option<&str>,
    ip: Option<&str>,
) -> Result<bool, DbError> {
    let mut tx = asked.begin(pool).await?;
    if let Some(owner) = owner {
        let own = sqlx::query_scalar::<_, i64>(
            "SELECT 1 FROM ai_connections WHERE id = ? AND user_id = ?",
        )
        .bind(id)
        .bind(owner)
        .fetch_optional(&mut *tx)
        .await?;
        if own.is_none() {
            return Ok(false);
        }
    }
    let ended = end_in(&mut tx, id, "connection.end", actor, ip).await?;
    tx.commit().await?;
    Ok(ended)
}

/// End the connection an app shows a token of, as its person.
pub async fn end_by_token(
    pool: &SqlitePool,
    token_hash: &[u8],
    ip: Option<&str>,
) -> Result<bool, DbError> {
    let found: Option<(String, String)> = sqlx::query_as(
        "SELECT id, user_id FROM ai_connections
         WHERE kind = 'app' AND (token_hash = ?1 OR refresh_hash = ?1)",
    )
    .bind(token_hash)
    .fetch_optional(pool)
    .await?;
    match found {
        Some((id, user)) => end(pool, Asked::Here, &id, None, Some(&user), ip).await,
        None => Ok(false),
    }
}

async fn end_in(
    conn: &mut SqliteConnection,
    id: &str,
    event: &str,
    actor: Option<&str>,
    ip: Option<&str>,
) -> Result<bool, DbError> {
    let gone: Option<(String, bool)> = sqlx::query_as(
        "DELETE FROM ai_connections WHERE id = ? RETURNING name, scopes IS NOT NULL",
    )
    .bind(id)
    .fetch_optional(&mut *conn)
    .await?;
    let Some((name, api)) = gone else {
        return Ok(false);
    };
    let event = if api { "api_key.end" } else { event };
    audit::record(&mut *conn, event, actor, Some(id), ip, Some(&name)).await?;
    Ok(true)
}

/// What happens to the connections of a person whose other sessions end. They
/// have secrets of their own, so they would go on working.
#[derive(Debug, Clone, Copy)]
pub enum Apps<'a> {
    Stay,
    /// With the address of the person, for the log.
    End(Option<&'a str>),
    /// An owner ends them: who, and their address.
    EndBy(&'a str, Option<&'a str>),
}

impl Apps<'_> {
    pub(crate) async fn apply_in(
        self,
        conn: &mut SqliteConnection,
        user_id: &str,
    ) -> Result<(), DbError> {
        match self {
            Apps::Stay => Ok(()),
            Apps::End(ip) => end_logged_in(conn, user_id, user_id, ip).await,
            Apps::EndBy(owner, ip) => end_logged_in(conn, user_id, owner, ip).await,
        }
    }
}

/// A person who just turned on two-step sign-in keeps their connections, so
/// these count as agreed to with it.
pub(crate) async fn confirm_in(conn: &mut SqliteConnection, user_id: &str) -> Result<(), DbError> {
    for change in [
        "UPDATE ai_codes SET strong = 1 WHERE user_id = ?",
        "UPDATE ai_connections SET strong = 1 WHERE user_id = ?",
    ] {
        sqlx::query(change)
            .bind(user_id)
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

/// End everything a person connected, with a line about each in the log.
async fn end_logged_in(
    conn: &mut SqliteConnection,
    user_id: &str,
    actor: &str,
    ip: Option<&str>,
) -> Result<(), DbError> {
    let ids: Vec<String> = sqlx::query_scalar("SELECT id FROM ai_connections WHERE user_id = ?")
        .bind(user_id)
        .fetch_all(&mut *conn)
        .await?;
    for id in &ids {
        end_in(conn, id, "connection.end", Some(actor), ip).await?;
    }
    end_all_in(conn, user_id).await
}

/// End everything a person connected, and what they agreed to but no app has
/// picked up yet. With it go the reset links they made for others: whoever was
/// in their account can have made one, and it opens another.
pub async fn end_all_in(conn: &mut SqliteConnection, user_id: &str) -> Result<(), DbError> {
    for delete in [
        "DELETE FROM ai_codes WHERE user_id = ?",
        "DELETE FROM ai_connections WHERE user_id = ?",
    ] {
        sqlx::query(delete)
            .bind(user_id)
            .execute(&mut *conn)
            .await?;
    }
    crate::passwords::end_resets_by(conn, user_id).await
}

/// An app that was connected or a key that was made, for the person's notices.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Notice {
    pub id: String,
    /// `app`, `key`, or `api` for a key for the API.
    pub kind: String,
    pub site_id: String,
    pub name: String,
    pub host: String,
    pub made_at: i64,
    /// The same, as the other notices have it.
    pub created_at: String,
    pub noticed_at: Option<String>,
}

/// The latest of them, those that are new first.
pub async fn notices(conn: &mut SqliteConnection, user_id: &str) -> Result<Vec<Notice>, DbError> {
    Ok(sqlx::query_as(
        "SELECT id, iif(scopes IS NULL, kind, 'api') AS kind, site_id, name, host,
                created_at AS made_at,
                strftime('%Y-%m-%dT%H:%M:%fZ', created_at / 1000.0, 'unixepoch') AS created_at,
                strftime('%Y-%m-%dT%H:%M:%fZ', noticed_at / 1000.0, 'unixepoch') AS noticed_at
         FROM ai_connections WHERE user_id = ?
         ORDER BY ai_connections.noticed_at IS NOT NULL, ai_connections.created_at DESC LIMIT 20",
    )
    .bind(user_id)
    .fetch_all(conn)
    .await?)
}

/// How many are new, also those that [`notices`] leaves out.
pub async fn unread(conn: &mut SqliteConnection, user_id: &str) -> Result<i64, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM ai_connections WHERE user_id = ? AND noticed_at IS NULL",
    )
    .bind(user_id)
    .fetch_one(conn)
    .await?)
}

/// Mark one notice as read, or all of them that were made up to `until`. False
/// when there was none.
pub async fn read(
    conn: &mut SqliteConnection,
    user_id: &str,
    id: Option<&str>,
    until: Option<&str>,
) -> Result<bool, DbError> {
    let marked = sqlx::query(
        "UPDATE ai_connections SET noticed_at = coalesce(noticed_at, ?4)
         WHERE user_id = ?1 AND (?2 IS NULL OR id = ?2)
           AND (?3 IS NULL
                OR strftime('%Y-%m-%dT%H:%M:%fZ', created_at / 1000.0, 'unixepoch') <= ?3)",
    )
    .bind(user_id)
    .bind(id)
    .bind(until)
    .bind(crate::now_ms())
    .execute(conn)
    .await?;
    Ok(marked.rows_affected() > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_level_never_exceeds_what_the_person_may_do() {
        for (role, most) in [
            (Role::Owner, Level::Publish),
            (Role::Editor, Level::Publish),
            (Role::Contributor, Level::Suggest),
            (Role::Reviewer, Level::Look),
            (Role::Viewer, Level::Look),
        ] {
            for level in Level::ALL {
                assert_eq!(
                    level.within(Access::of(role, false)),
                    level.min(most),
                    "{role:?} {level:?}"
                );
            }
        }
    }
}
