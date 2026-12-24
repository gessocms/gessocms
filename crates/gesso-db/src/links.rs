//! Links that show a draft to people without an account.
//!
//! The secret in the address is not stored, only its hash. A link shows what
//! its maker may share at the moment somebody opens it, so whoever loses that
//! right takes their links along.

use crate::{audit, now_ms, DbError};
use gesso_core::content::{new_id, Target, TargetKind};
use gesso_core::roles::{Permission, Role};
use sqlx::SqliteConnection;

/// Links of one site that work at the same time.
pub const MAX_LINKS: i64 = 200;
/// Threads that guests can begin through one link.
pub const MAX_THREADS: i64 = 200;
/// Messages in one of them.
pub const MAX_MESSAGES: i64 = 100;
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
    pub created_by: String,
    /// What others see its maker as.
    pub creator: String,
    pub role: Role,
    pub created_at: i64,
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
        self.role.can(needs(self.target.as_ref()))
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
    created_by: String,
    creator: String,
    role: String,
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
            created_by: row.created_by,
            creator: row.creator,
            // A role this version does not know may do nothing.
            role: Role::parse(&row.role).unwrap_or(Role::Viewer),
            created_at: row.created_at,
            expires_at: row.expires_at,
        }
    }
}

macro_rules! links {
    ($rest:literal) => {
        concat!(
            "SELECT l.id, l.site_id, l.target_kind, l.target_id, l.password_hash, l.comments,
                    l.created_by, coalesce(u.display_name, u.name) AS creator, u.role,
                    l.created_at, l.expires_at
             FROM preview_links l JOIN users u ON u.id = l.created_by ",
            $rest
        )
    };
}

/// The link with this secret, whether it still works or not.
pub async fn open_in(
    conn: &mut SqliteConnection,
    token_hash: &[u8],
) -> Result<Option<Link>, DbError> {
    let row: Option<Row> = sqlx::query_as(links!("WHERE l.token_hash = ?"))
        .bind(token_hash)
        .fetch_optional(conn)
        .await?;
    Ok(row.map(Link::from))
}

pub async fn get_in(conn: &mut SqliteConnection, id: &str) -> Result<Option<Link>, DbError> {
    let row: Option<Row> = sqlx::query_as(links!("WHERE l.id = ?"))
        .bind(id)
        .fetch_optional(conn)
        .await?;
    Ok(row.map(Link::from))
}

/// Every link of a site, the newest first.
pub async fn list_in(conn: &mut SqliteConnection, site_id: &str) -> Result<Vec<Link>, DbError> {
    let rows: Vec<Row> = sqlx::query_as(links!(
        "WHERE l.site_id = ? AND l.expires_at > ? ORDER BY l.created_at DESC, l.id DESC"
    ))
    .bind(site_id)
    .bind(now_ms() - KEEP_MS)
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().map(Link::from).collect())
}

pub struct NewLink<'a> {
    pub token_hash: &'a [u8],
    pub site_id: &'a str,
    pub target: Option<&'a Target>,
    pub password_hash: Option<&'a str>,
    pub comments: bool,
    pub created_by: &'a str,
    pub expires_at: i64,
    pub ip: Option<&'a str>,
}

/// Store a link. [`DbError::Conflict`] when the site has [`MAX_LINKS`] already.
pub async fn create_in(conn: &mut SqliteConnection, new: NewLink<'_>) -> Result<Link, DbError> {
    let now = now_ms();
    // Nothing runs to tidy up. It happens when there is one more.
    sqlx::query("DELETE FROM preview_links WHERE site_id = ? AND expires_at <= ?")
        .bind(new.site_id)
        .bind(now - KEEP_MS)
        .execute(&mut *conn)
        .await?;
    let working: i64 =
        sqlx::query_scalar("SELECT count(*) FROM preview_links WHERE site_id = ? AND expires_at > ?")
            .bind(new.site_id)
            .bind(now)
            .fetch_one(&mut *conn)
            .await?;
    if working >= MAX_LINKS {
        return Err(DbError::Conflict);
    }
    let id = new_id();
    sqlx::query(
        "INSERT INTO preview_links (id, token_hash, site_id, target_kind, target_id, password_hash,
                                    comments, created_by, created_at, expires_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(new.token_hash)
    .bind(new.site_id)
    .bind(new.target.map(|t| t.kind.as_str()))
    .bind(new.target.map(|t| &t.id))
    .bind(new.password_hash)
    .bind(new.comments)
    .bind(new.created_by)
    .bind(now)
    .bind(new.expires_at)
    .execute(&mut *conn)
    .await?;
    let subject = new.target.map_or(new.site_id, |t| &t.id);
    let (actor, ip) = (Some(new.created_by), new.ip);
    audit::record(&mut *conn, "preview_link.create", actor, Some(subject), ip, None).await?;
    get_in(conn, &id).await?.ok_or(DbError::NotFound)
}

/// Withdraw a link: from now on it shows nothing. What guests wrote stays.
pub async fn delete_in(
    conn: &mut SqliteConnection,
    link: &Link,
    actor: &str,
    ip: Option<&str>,
) -> Result<(), DbError> {
    sqlx::query("DELETE FROM preview_links WHERE id = ?")
        .bind(&link.id)
        .execute(&mut *conn)
        .await?;
    let subject = link.target.as_ref().map_or(&link.site_id, |t| &t.id);
    audit::record(conn, "preview_link.delete", Some(actor), Some(subject), ip, None).await
}

#[derive(Debug, sqlx::FromRow)]
pub struct GuestMessage {
    pub thread_id: String,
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
        "SELECT t.id AS thread_id, t.resolved_at IS NOT NULL AS resolved,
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

/// Store what a guest wrote, and say in which thread. `thread` is one to answer
/// in; without it a new one begins. [`DbError::NotFound`] for a thread that this
/// link does not show or that is resolved, [`DbError::Conflict`] when there are
/// too many.
pub async fn say_in(
    conn: &mut SqliteConnection,
    link_id: &str,
    target: &Target,
    thread: Option<&str>,
    name: &str,
    body: &str,
) -> Result<String, DbError> {
    let thread = match thread {
        Some(id) => {
            let messages: Option<i64> = sqlx::query_scalar(
                "SELECT (SELECT count(*) FROM comment_messages WHERE thread_id = t.id)
                 FROM comment_threads t
                 WHERE t.id = ? AND t.link_id = ? AND t.target_kind = ? AND t.target_id = ?
                   AND t.resolved_at IS NULL",
            )
            .bind(id)
            .bind(link_id)
            .bind(target.kind.as_str())
            .bind(&target.id)
            .fetch_optional(&mut *conn)
            .await?;
            if messages.ok_or(DbError::NotFound)? >= MAX_MESSAGES {
                return Err(DbError::Conflict);
            }
            id.to_owned()
        }
        None => {
            let threads: i64 =
                sqlx::query_scalar("SELECT count(*) FROM comment_threads WHERE link_id = ?")
                    .bind(link_id)
                    .fetch_one(&mut *conn)
                    .await?;
            if threads >= MAX_THREADS {
                return Err(DbError::Conflict);
            }
            let id = new_id();
            sqlx::query(
                "INSERT INTO comment_threads (id, target_kind, target_id, link_id)
                 VALUES (?, ?, ?, ?)",
            )
            .bind(&id)
            .bind(target.kind.as_str())
            .bind(&target.id)
            .bind(link_id)
            .execute(&mut *conn)
            .await?;
            id
        }
    };
    sqlx::query(
        "INSERT INTO comment_messages (id, thread_id, guest_name, body) VALUES (?, ?, ?, ?)",
    )
    .bind(new_id())
    .bind(&thread)
    .bind(name)
    .bind(body)
    .execute(conn)
    .await?;
    Ok(thread)
}
