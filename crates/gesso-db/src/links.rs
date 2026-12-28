//! Links that show a draft to people without an account.
//!
//! The secret in the address is not stored, only its hash. A link shows what
//! its maker may share at the moment somebody opens it, so whoever loses that
//! right takes their links along.

use crate::own_roles::{self, rights_columns, Rights, RightsRow};
use crate::sessions::Asked;
use crate::{audit, now_ms, DbError};
use gesso_core::content::{new_id, Target, TargetKind};
use gesso_core::roles::Permission;
use sqlx::SqliteConnection;
use std::collections::HashMap;

/// Links of one site that work at the same time.
pub const MAX_LINKS: i64 = 200;
/// Messages that guests can leave through one link.
pub const MAX_MESSAGES: i64 = 200;
/// As many of them in ten minutes, from everybody who has the link together.
/// Enough for a client who goes through a page, and far less than a flood.
pub const MAX_IN_A_WHILE: i64 = 30;
/// How long a link that has ended stays in the list.
const KEEP_MS: i64 = 30 * 86_400_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub id: String,
    pub site_id: String,
    /// The page or item it shows. `None` for the whole draft site.
    pub target: Option<Target>,
    pub password_hash: Option<String>,
    pub comments: bool,
    /// Who it is for, in the words of its maker.
    pub note: Option<String>,
    pub created_by: String,
    /// What others see its maker as.
    pub creator: String,
    pub rights: Rights,
    /// What it shows is in the part of the site that its maker works on.
    pub in_reach: bool,
    pub created_at: i64,
    /// Not later than the end of the visit, when a visitor made it.
    pub expires_at: i64,
}

/// What somebody needs to share this much.
pub fn needs(target: Option<&Target>) -> Permission {
    match target {
        Some(_) => Permission::Edit,
        // It also shows what others have not finished yet.
        None => Permission::Publish,
    }
}

impl Link {
    /// Whether its maker may still share what it shows.
    pub fn allowed(&self) -> bool {
        self.in_reach && self.rights.can(needs(self.target.as_ref()))
    }

    pub fn works(&self, now: i64) -> bool {
        now < self.expires_at && self.allowed()
    }
}

#[derive(sqlx::FromRow)]
struct Row {
    id: String,
    site_id: String,
    target_kind: Option<String>,
    target_id: Option<String>,
    password_hash: Option<String>,
    comments: bool,
    note: Option<String>,
    created_by: String,
    creator: String,
    #[sqlx(flatten)]
    rights: RightsRow,
    created_at: i64,
    expires_at: i64,
}

impl From<Row> for Link {
    fn from(row: Row) -> Self {
        let kind = match row.target_kind.as_deref() {
            Some("item") => TargetKind::Item,
            _ => TargetKind::Page,
        };
        Self {
            id: row.id,
            site_id: row.site_id,
            target: row.target_id.map(|id| Target { kind, id }),
            password_hash: row.password_hash,
            comments: row.comments,
            note: row.note,
            created_by: row.created_by,
            creator: row.creator,
            rights: row.rights.into(),
            in_reach: false,
            created_at: row.created_at,
            expires_at: row.expires_at,
        }
    }
}

macro_rules! links {
    ($rest:literal) => {
        concat!(
            "SELECT l.id, l.site_id, l.target_kind, l.target_id, l.password_hash, l.comments,
                    l.note, l.created_by, coalesce(u.display_name, u.name) AS creator, ",
            rights_columns!(),
            ", l.created_at, min(l.expires_at, coalesce(u.visits_until, l.expires_at))
                        AS expires_at
             FROM preview_links l JOIN users u ON u.id = l.created_by
                  JOIN person_rights r ON r.user_id = u.id ",
            $rest
        )
    };
}

async fn read_in(conn: &mut SqliteConnection, row: Row) -> Result<Link, DbError> {
    let mut link = Link::from(row);
    let reach = link.rights.reach();
    link.in_reach = match &link.target {
        Some(target) => own_roles::has_in(conn, &reach, target).await?,
        None => !reach.is_limited(),
    };
    Ok(link)
}

/// The link with this secret, whether it still works or not.
pub async fn open_in(
    conn: &mut SqliteConnection,
    token_hash: &[u8],
) -> Result<Option<Link>, DbError> {
    let row: Option<Row> = sqlx::query_as(links!("WHERE l.token_hash = ?"))
        .bind(token_hash)
        .fetch_optional(&mut *conn)
        .await?;
    match row {
        Some(row) => Ok(Some(read_in(conn, row).await?)),
        None => Ok(None),
    }
}

pub async fn get_in(conn: &mut SqliteConnection, id: &str) -> Result<Option<Link>, DbError> {
    let row: Option<Row> = sqlx::query_as(links!("WHERE l.id = ?"))
        .bind(id)
        .fetch_optional(&mut *conn)
        .await?;
    match row {
        Some(row) => Ok(Some(read_in(conn, row).await?)),
        None => Ok(None),
    }
}

/// Every link of a site, the newest first. With `target` only those that show it.
pub async fn list_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    target: Option<&Target>,
) -> Result<Vec<Link>, DbError> {
    let rows: Vec<Row> = sqlx::query_as(links!(
        "WHERE l.site_id = ?1 AND l.expires_at > ?2
           AND (?3 IS NULL OR l.target_id IS NULL OR l.target_id = ?3)
         ORDER BY l.created_at DESC, l.id DESC"
    ))
    .bind(site_id)
    .bind(now_ms() - KEEP_MS)
    .bind(target.map(|t| &t.id))
    .fetch_all(&mut *conn)
    .await?;
    let mut links = Vec::with_capacity(rows.len());
    for row in rows {
        links.push(read_in(conn, row).await?);
    }
    Ok(links)
}

pub struct NewLink<'a> {
    pub token_hash: &'a [u8],
    pub site_id: &'a str,
    pub target: Option<&'a Target>,
    pub password_hash: Option<&'a str>,
    pub comments: bool,
    pub note: Option<&'a str>,
    pub created_by: &'a str,
    pub expires_at: i64,
    pub ip: Option<&'a str>,
}

/// Store a link. [`DbError::Conflict`] when the site has [`MAX_LINKS`] already.
pub async fn create_in(
    conn: &mut crate::Tx,
    asked: Asked<'_>,
    new: NewLink<'_>,
) -> Result<Link, DbError> {
    asked.still_in(conn).await?;
    let now = now_ms();
    // Nothing runs to tidy up. It happens when there is one more.
    sqlx::query("DELETE FROM preview_links WHERE site_id = ? AND expires_at <= ?")
        .bind(new.site_id)
        .bind(now - KEEP_MS)
        .execute(&mut **conn)
        .await?;
    let working: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM preview_links WHERE site_id = ? AND expires_at > ?",
    )
    .bind(new.site_id)
    .bind(now)
    .fetch_one(&mut **conn)
    .await?;
    if working >= MAX_LINKS {
        return Err(DbError::Conflict);
    }
    let id = new_id();
    sqlx::query(
        "INSERT INTO preview_links (id, token_hash, site_id, target_kind, target_id, password_hash,
                                    comments, note, created_by, created_at, expires_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(new.token_hash)
    .bind(new.site_id)
    .bind(new.target.map(|t| t.kind.as_str()))
    .bind(new.target.map(|t| &t.id))
    .bind(new.password_hash)
    .bind(new.comments)
    .bind(new.note)
    .bind(new.created_by)
    .bind(now)
    .bind(new.expires_at)
    .execute(&mut **conn)
    .await?;
    let subject = new.target.map_or(new.site_id, |t| &t.id);
    let (actor, ip) = (Some(new.created_by), new.ip);
    audit::record(
        &mut **conn,
        "preview_link.create",
        actor,
        Some(subject),
        ip,
        new.note,
    )
    .await?;
    get_in(conn, &id).await?.ok_or(DbError::NotFound)
}

/// Where a front end of the site's own shows drafts, if it has one.
pub async fn front_in(
    conn: &mut SqliteConnection,
    site_id: &str,
) -> Result<Option<String>, DbError> {
    let address = sqlx::query_scalar("SELECT address FROM front_previews WHERE site_id = ?");
    Ok(address.bind(site_id).fetch_optional(conn).await?)
}

/// Change that, or take it away with `None`.
pub async fn set_front_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    address: Option<&str>,
    (actor, ip): (&str, Option<&str>),
) -> Result<(), DbError> {
    match address {
        Some(address) => {
            sqlx::query(
                "INSERT INTO front_previews (site_id, address) VALUES (?1, ?2)
                 ON CONFLICT (site_id) DO UPDATE SET address = ?2",
            )
            .bind(site_id)
            .bind(address)
            .execute(&mut *conn)
            .await?
        }
        None => {
            sqlx::query("DELETE FROM front_previews WHERE site_id = ?")
                .bind(site_id)
                .execute(&mut *conn)
                .await?
        }
    };
    let (event, actor) = ("preview_address.set", Some(actor));
    audit::record(conn, event, actor, Some(site_id), ip, address).await
}

/// Withdraw a link: from now on it shows nothing. What guests wrote stays,
/// unless `comments` takes the conversations that they began along.
pub async fn delete_in(
    conn: &mut SqliteConnection,
    link: &Link,
    comments: bool,
    actor: &str,
    ip: Option<&str>,
) -> Result<(), DbError> {
    let gone = match comments {
        true => sqlx::query("DELETE FROM comment_threads WHERE link_id = ?")
            .bind(&link.id)
            .execute(&mut *conn)
            .await?
            .rows_affected(),
        false => 0,
    };
    sqlx::query("DELETE FROM preview_links WHERE id = ?")
        .bind(&link.id)
        .execute(&mut *conn)
        .await?;
    let subject = link.target.as_ref().map_or(&link.site_id, |t| &t.id);
    let gone = match gone {
        0 => None,
        1 => Some("1 conversation deleted".to_owned()),
        n => Some(format!("{n} conversations deleted")),
    };
    let detail = match (&link.note, gone) {
        (Some(note), Some(gone)) => Some(format!("{note}; {gone}")),
        (note, gone) => note.clone().or(gone),
    };
    audit::record(
        conn,
        "preview_link.delete",
        Some(actor),
        Some(subject),
        ip,
        detail.as_deref(),
    )
    .await
}

/// How many conversations guests of each link of a site began, by its id.
pub async fn talks_by_link(
    conn: &mut SqliteConnection,
    site_id: &str,
) -> Result<HashMap<String, i64>, DbError> {
    let all: Vec<(String, i64)> = sqlx::query_as(
        "SELECT t.link_id, count(*) FROM comment_threads t JOIN preview_links l ON l.id = t.link_id
         WHERE l.site_id = ? GROUP BY t.link_id",
    )
    .bind(site_id)
    .fetch_all(conn)
    .await?;
    Ok(all.into_iter().collect())
}

#[derive(Debug, sqlx::FromRow)]
pub struct GuestMessage {
    pub thread_id: String,
    /// The words it is about, or nothing.
    pub quote: String,
    pub resolved: bool,
    /// `None` for somebody who has left the team.
    pub name: Option<String>,
    pub guest: bool,
    pub body: String,
    pub created_at: String,
}

/// The conversations about `target` that guests of this link began, oldest
/// first. Nothing else that the team wrote.
pub async fn talks_in(
    conn: &mut SqliteConnection,
    link_id: &str,
    target: &Target,
) -> Result<Vec<GuestMessage>, DbError> {
    Ok(sqlx::query_as(
        "SELECT t.id AS thread_id, t.quote, t.resolved_at IS NOT NULL AS resolved,
                coalesce(m.guest_name, u.display_name, u.name) AS name,
                m.guest_name IS NOT NULL AS guest, m.body, m.created_at
         FROM comment_threads t JOIN comment_messages m ON m.thread_id = t.id
         LEFT JOIN users u ON u.id = m.author_id
         WHERE t.link_id = ? AND t.target_kind = ? AND t.target_id = ?
         ORDER BY t.created_at, t.id, m.sequence",
    )
    .bind(link_id)
    .bind(target.kind.as_str())
    .bind(&target.id)
    .fetch_all(conn)
    .await?)
}

/// Whether guests of this link wrote [`MAX_IN_A_WHILE`] messages just now. Counted
/// for the link: whoever has it can come from many addresses.
pub async fn is_flooded(conn: &mut SqliteConnection, link_id: &str) -> Result<bool, DbError> {
    let lately: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM comment_threads t JOIN comment_messages m ON m.thread_id = t.id
         WHERE t.link_id = ? AND m.guest_name IS NOT NULL
           AND m.created_at > strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-10 minutes')",
    )
    .bind(link_id)
    .fetch_one(conn)
    .await?;
    Ok(lately >= MAX_IN_A_WHILE)
}

/// Where a message is.
pub struct Written {
    pub thread: String,
    /// Its number. A later message has a higher one.
    pub sequence: i64,
}

/// Store what a guest wrote, and say where. `thread` is one to answer in;
/// without it a new one begins. [`DbError::NotFound`] for a thread that this
/// link does not show or that is resolved, [`DbError::Conflict`] after
/// [`MAX_MESSAGES`]. Whether it is too soon is [`is_flooded`].
pub async fn say_in(
    conn: &mut SqliteConnection,
    link_id: &str,
    target: &Target,
    thread: Option<&str>,
    (part, quote): (Option<&str>, &str),
    name: &str,
    body: &str,
) -> Result<Written, DbError> {
    let written: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM comment_threads t JOIN comment_messages m ON m.thread_id = t.id
         WHERE t.link_id = ? AND m.guest_name IS NOT NULL",
    )
    .bind(link_id)
    .fetch_one(&mut *conn)
    .await?;
    if written >= MAX_MESSAGES {
        return Err(DbError::Conflict);
    }
    let thread = match thread {
        Some(id) => {
            let open: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM comment_threads
                 WHERE id = ? AND link_id = ? AND target_kind = ? AND target_id = ?
                   AND resolved_at IS NULL)",
            )
            .bind(id)
            .bind(link_id)
            .bind(target.kind.as_str())
            .bind(&target.id)
            .fetch_one(&mut *conn)
            .await?;
            if !open {
                return Err(DbError::NotFound);
            }
            id.to_owned()
        }
        None => {
            let id = new_id();
            sqlx::query(
                "INSERT INTO comment_threads (id, target_kind, target_id, link_id, node_id, quote)
                 VALUES (?, ?, ?, ?, ?, ?)",
            )
            .bind(&id)
            .bind(target.kind.as_str())
            .bind(&target.id)
            .bind(link_id)
            .bind(part)
            .bind(quote)
            .execute(&mut *conn)
            .await?;
            id
        }
    };
    let sequence = sqlx::query_scalar(
        "INSERT INTO comment_messages (id, thread_id, guest_name, body) VALUES (?, ?, ?, ?)
         RETURNING sequence",
    )
    .bind(new_id())
    .bind(&thread)
    .bind(name)
    .bind(body)
    .fetch_one(conn)
    .await?;
    Ok(Written { thread, sequence })
}

/// Delete a conversation that a guest began, with the answers in it, and say
/// what that guest is called. [`DbError::NotFound`] when `target` has no such
/// thread, [`DbError::Conflict`] for one of the team.
pub async fn delete_talk_in(
    conn: &mut SqliteConnection,
    target: &Target,
    thread: &str,
) -> Result<String, DbError> {
    let first: Option<(Option<String>,)> = sqlx::query_as(
        "SELECT m.guest_name
         FROM comment_threads t JOIN comment_messages m ON m.thread_id = t.id
         WHERE t.id = ? AND t.target_kind = ? AND t.target_id = ?
         ORDER BY m.sequence LIMIT 1",
    )
    .bind(thread)
    .bind(target.kind.as_str())
    .bind(&target.id)
    .fetch_optional(&mut *conn)
    .await?;
    let (name,) = first.ok_or(DbError::NotFound)?;
    let name = name.ok_or(DbError::Conflict)?;
    sqlx::query("DELETE FROM comment_threads WHERE id = ?")
        .bind(thread)
        .execute(conn)
        .await?;
    Ok(name)
}
