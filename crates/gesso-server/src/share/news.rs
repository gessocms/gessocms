//! How the team hears about what guests write.
//!
//! One rule: *new to somebody is every message of a guest that they have not
//! marked as read, and everything else is counted from that.*
//!
//! - The bell has one entry for each draft with comments of guests. It shows the
//!   last one and how many are new. Its number counts entries, so a draft counts
//!   once. At most [`MAX_ENTRIES`] of them are listed, new ones first, and the
//!   others move up as these are read.
//! - Reading covers what the list showed. What came after stays new.
//! - A mail goes out at once, with everything that is new since the last one.
//!   The next follows an hour later at the earliest, and only if there is
//!   something in it. The row in the outbox that waits for this is the only
//!   thing that knows of the hour: it is there from the first message until an
//!   hour passes without another, and the outbox worker looks at it when it is
//!   due.
//!
//! Whoever has a link can therefore not bury other news or fill a mailbox, and
//! deleting a comment or a link needs nothing here.

use crate::http::AppState;
use crate::notify::{self, Kind, Topic};
use crate::subject::Facts;
use gesso_core::roles::Permission;
use gesso_db::targets::targets;
use gesso_db::{now_ms, DbError};
use sqlx::SqliteConnection;

/// Entries about guests in the bell. The news of the team stay beside them.
pub(crate) const MAX_ENTRIES: i64 = 20;
/// Between two mails about guests to the same person.
pub(crate) const MAIL_EVERY_MS: i64 = 3_600_000;
/// Messages that one mail quotes. It counts the others.
const MAX_QUOTES: i64 = 10;

/// Messages of guests about the draft of a row `g` in `guest_news`.
macro_rules! written {
    ($what:literal) => {
        concat!(
            "(SELECT ",
            $what,
            " FROM comment_threads y JOIN comment_messages x ON x.thread_id = y.id
              WHERE y.target_id = g.target_id AND x.guest_name IS NOT NULL)"
        )
    };
}

/// The drafts that [`ENTRIES`] are about, which it reads from `targets`.
pub(crate) const ABOUT: &str = "SELECT target_id FROM guest_news WHERE user_id = ?1";

/// Entries for the bell of the member `?1`, with the columns of a notification.
pub(crate) const ENTRIES: &str = concat!(
    "SELECT g.target_id AS id,
      iif(m.sequence = (SELECT min(sequence) FROM comment_messages WHERE thread_id = t.id),
          'comment', 'reply') AS kind,
      p.site_id, iif(p.kind = 'page', p.id, NULL) AS page_id,
      iif(p.kind = 'item', p.id, NULL) AS item_id, p.collection_id, p.title AS page_title,
      t.id AS thread_id, NULL AS review_id, '' AS detail, m.guest_name AS actor_name,
      1 AS guest, ",
    written!("count(iif(x.sequence > g.seen, 1, NULL))"),
    " AS count, m.created_at, iif(m.sequence > g.seen, NULL, g.read_at) AS read_at
     FROM guest_news g JOIN targets p ON p.id = g.target_id
     JOIN comment_messages m ON m.sequence = ",
    written!("max(x.sequence)"),
    " JOIN comment_threads t ON t.id = m.thread_id
     WHERE g.user_id = ?1 AND (m.sequence > g.seen OR g.read_at IS NOT NULL)
     ORDER BY m.sequence > g.seen DESC, m.sequence DESC"
);

/// How many of all entries of this member have something new.
pub(crate) async fn unread(conn: &mut SqliteConnection, member: &str) -> Result<i64, DbError> {
    Ok(sqlx::query_scalar(concat!(
        "SELECT count(*) FROM guest_news g WHERE g.user_id = ? AND g.seen < ",
        written!("max(x.sequence)")
    ))
    .bind(member)
    .fetch_one(conn)
    .await?)
}

/// Mark entries of this member as read, up to the message `seen`. Without it,
/// up to now. `entry` is one of them, otherwise it is all.
pub(crate) async fn read(
    conn: &mut SqliteConnection,
    member: &str,
    entry: Option<&str>,
    seen: Option<i64>,
) -> Result<bool, DbError> {
    let done = sqlx::query(
        "UPDATE guest_news AS g
         SET seen = max(g.seen, min(coalesce(?3, m.last), m.last)),
             read_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
         FROM (SELECT coalesce(max(sequence), 0) AS last FROM comment_messages) m
         WHERE g.user_id = ?1 AND (?2 IS NULL OR g.target_id = ?2)",
    )
    .bind(member)
    .bind(entry)
    .bind(seen)
    .execute(conn)
    .await?;
    Ok(done.rows_affected() > 0)
}

/// A guest wrote the message `sequence` about this draft.
pub(super) async fn wrote(
    conn: &mut SqliteConnection,
    about: &Facts,
    sequence: i64,
) -> Result<(), DbError> {
    let team = notify::holding(conn, Permission::Comment).await?;
    // Whoever joined later begins here.
    sqlx::query(
        "INSERT INTO guest_news (user_id, target_id, seen)
         SELECT value, ?, ? FROM json_each(?) WHERE true ON CONFLICT DO NOTHING",
    )
    .bind(&about.target.id)
    .bind(sequence - 1)
    .bind(&team)
    .execute(&mut *conn)
    .await?;
    // Nothing happens where a mail waits already: this message will be in it.
    let wanting = notify::wanting(Topic::Comments);
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "INSERT INTO mail_outbox (site_id, member_id, after_message, recipient, subject, body,
                                  next_attempt_at, created_at)
         SELECT ?2, u.id, ?3, '', '', '', ?4, ?4 FROM {wanting} ON CONFLICT DO NOTHING"
    )))
    .bind(&team)
    .bind(&about.site)
    .bind(sequence - 1)
    .bind(now_ms())
    .execute(conn)
    .await?;
    Ok(())
}

pub(crate) struct Letter {
    pub address: String,
    pub subject: String,
    pub body: String,
    /// The last message that it covers.
    pub last: i64,
}

#[derive(sqlx::FromRow)]
struct Message {
    kind: String,
    target: String,
    title: String,
    thread: String,
    is_reply: bool,
    name: String,
    body: String,
    /// Of all that are new, not only of those that are quoted.
    total: i64,
    last: i64,
    one_draft: bool,
}

/// The mail to a member with what guests of a site wrote after the message
/// `after`. `None` when nothing of it is new to them, or they want no mail now.
pub(crate) async fn letter(
    conn: &mut SqliteConnection,
    state: &AppState,
    site: &str,
    member: &str,
    after: i64,
) -> Result<Option<Letter>, DbError> {
    let team = notify::holding(conn, Permission::Comment).await?;
    let wanting = notify::wanting(Topic::Comments);
    let address: Option<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT u.email FROM {wanting} AND u.id = ?3"
    )))
    .bind(&team)
    .bind(site)
    .bind(member)
    .fetch_optional(&mut *conn)
    .await?;
    let Some(address) = address else {
        return Ok(None);
    };
    let new: Vec<Message> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "WITH targets AS ({targets})
         SELECT p.kind, p.id AS target, p.title, t.id AS thread, m.guest_name AS name, m.body,
          m.sequence > (SELECT min(sequence) FROM comment_messages WHERE thread_id = t.id)
            AS is_reply,
          count(*) OVER () AS total, max(m.sequence) OVER () AS last,
          min(p.id) OVER () = max(p.id) OVER () AS one_draft
         FROM guest_news g JOIN targets p ON p.id = g.target_id
         JOIN comment_threads t ON t.target_id = g.target_id
         JOIN comment_messages m ON m.thread_id = t.id
         WHERE g.user_id = ?1 AND p.site_id = ?2 AND m.guest_name IS NOT NULL
           AND p.deleted_at IS NULL AND m.sequence > g.seen AND m.sequence > ?3
         ORDER BY m.sequence LIMIT {MAX_QUOTES}",
        targets = targets(ABOUT)
    )))
    .bind(member)
    .bind(site)
    .bind(after)
    .fetch_all(conn)
    .await?;
    let Some(first) = new.first() else {
        return Ok(None);
    };
    let kind = match first.is_reply {
        true => Kind::Reply,
        false => Kind::Comment,
    };
    let subject = match (first.total, first.one_draft) {
        (1, _) => kind.line(&format!("{} (guest)", first.name), &first.title),
        (n, true) => format!("{n} new comments by guests on \"{}\"", first.title),
        (n, false) => format!("{n} new comments by guests"),
    };
    let mut body = format!("{subject}.\n");
    for message in &new {
        body.push('\n');
        if first.total > 1 {
            body.push_str(&format!("{} (guest)", message.name));
            if !first.one_draft {
                body.push_str(&format!(" on \"{}\"", message.title));
            }
            body.push_str(":\n");
        }
        for line in message.body.lines() {
            body.push_str(&format!("> {line}\n"));
        }
    }
    let quoted = i64::try_from(new.len()).unwrap_or(i64::MAX);
    if first.total > quoted {
        body.push_str(&format!("\nAnd {} more.\n", first.total - quoted));
    }
    body.push_str("\nWhat guests write in the next hour comes together in one mail after it.\n");
    let link = match first.one_draft {
        true => format!("?{}={}&comment={}", first.kind, first.target, first.thread),
        false => "?tab=Overview".to_owned(),
    };
    Ok(Some(Letter {
        address,
        subject,
        body: notify::with_link(state, &body, &link),
        last: first.last,
    }))
}
