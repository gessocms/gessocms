//! Whose changes a draft holds since it was last published, and which drafts
//! came from an agent and were not read by a person yet.
//!
//! `draft_editors` cannot answer this: an approval empties it. Only publishing
//! empties `pending_authors`, or a draft that says again what visitors see.

use crate::revisions::Author;
use crate::{now_ms, DbError};
use gesso_core::content::Target;
use serde::{Deserialize, Serialize};
use sqlx::SqliteConnection;

/// Changes of one person or agent.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, sqlx::FromRow)]
#[serde(default)]
pub struct Who {
    /// Empty for an agent on its own, and for changes from before anybody
    /// counted.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub user_id: String,
    /// Name of the agent. Empty when a person wrote or kept the change.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub agent: String,
    /// The suggestion or change set, if it was one.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub change_id: String,
    pub edits: i64,
    pub at: i64,
}

impl Who {
    fn is(&self, other: &Self) -> bool {
        (&self.user_id, &self.agent, &self.change_id)
            == (&other.user_id, &other.agent, &other.change_id)
    }
}

pub(crate) fn parse(stored: Option<&str>) -> Result<Vec<Who>, DbError> {
    Ok(stored
        .map(serde_json::from_str)
        .transpose()?
        .unwrap_or_default())
}

/// Add `more` to a list. Says whether that changed it.
pub(crate) fn add(all: &mut Vec<Who>, more: Vec<Who>) -> bool {
    let changed = !more.is_empty();
    for who in more {
        match all.iter_mut().find(|known| known.is(&who)) {
            Some(known) => {
                known.edits += who.edits;
                known.at = known.at.max(who.at);
            }
            None => all.push(who),
        }
    }
    changed
}

/// Everybody with changes in this draft, the latest first.
pub async fn authors_in(conn: &mut SqliteConnection, target: &Target) -> Result<Vec<Who>, DbError> {
    Ok(sqlx::query_as(
        "SELECT user_id, agent, change_id, edits, at FROM pending_authors
         WHERE target_id = ? ORDER BY at DESC, user_id, agent, change_id",
    )
    .bind(&target.id)
    .fetch_all(conn)
    .await?)
}

/// Count one write. One without any author is a rename by the system, which
/// changes nothing that visitors would notice.
pub(crate) async fn note_in(
    conn: &mut SqliteConnection,
    target: &Target,
    by: &Author<'_>,
) -> Result<(), DbError> {
    if by.user.is_none() && by.agent.is_none() {
        return Ok(());
    }
    let who = Who {
        user_id: by.user.unwrap_or_default().to_owned(),
        agent: by.agent.unwrap_or_default().to_owned(),
        change_id: by.suggestion.unwrap_or_default().to_owned(),
        edits: 1,
        at: now_ms(),
    };
    put_in(conn, target, &who).await
}

/// Give changes back to a draft, when the version they went online with leaves
/// the site again.
pub(crate) async fn put_in(
    conn: &mut SqliteConnection,
    target: &Target,
    who: &Who,
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO pending_authors (target_kind, target_id, user_id, agent, change_id, edits, at)
         VALUES (?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT (target_id, user_id, agent, change_id)
         DO UPDATE SET edits = edits + excluded.edits, at = max(at, excluded.at)",
    )
    .bind(target.kind.as_str())
    .bind(&target.id)
    .bind(&who.user_id)
    .bind(&who.agent)
    .bind(&who.change_id)
    .bind(who.edits)
    .bind(who.at)
    .execute(conn)
    .await?;
    Ok(())
}

/// The draft is what visitors see.
pub(crate) async fn clear_in(conn: &mut SqliteConnection, target: &Target) -> Result<(), DbError> {
    sqlx::query("DELETE FROM pending_authors WHERE target_id = ?")
        .bind(&target.id)
        .execute(conn)
        .await?;
    Ok(())
}

/// A person kept what an agent wrote into the draft as `change`: from now on
/// it is theirs, and the draft was read.
pub async fn kept_in(
    conn: &mut SqliteConnection,
    target: &Target,
    change: &str,
    user: &str,
) -> Result<(), DbError> {
    let written: Vec<Who> = sqlx::query_as(
        "DELETE FROM pending_authors WHERE target_id = ? AND change_id = ? AND agent <> ''
         RETURNING user_id, agent, change_id, edits, at",
    )
    .bind(&target.id)
    .bind(change)
    .fetch_all(&mut *conn)
    .await?;
    for who in written {
        let kept = Who {
            user_id: user.to_owned(),
            agent: String::new(),
            ..who
        };
        put_in(conn, target, &kept).await?;
    }
    sqlx::query("DELETE FROM unread_drafts WHERE target_id = ? AND unread_from = ?")
        .bind(&target.id)
        .bind(change)
        .execute(conn)
        .await?;
    Ok(())
}

/// An agent made this draft with `change`. It says so until somebody keeps
/// that change, or opens the draft and publishes it.
pub async fn mark_unread_in(
    conn: &mut SqliteConnection,
    target: &Target,
    agent: &str,
    change: &str,
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO unread_drafts (target_kind, target_id, agent, unread_from, at)
         VALUES (?, ?, ?, ?, ?)
         ON CONFLICT (target_id) DO UPDATE
         SET agent = excluded.agent, unread_from = excluded.unread_from, at = excluded.at",
    )
    .bind(target.kind.as_str())
    .bind(&target.id)
    .bind(agent)
    .bind(change)
    .bind(now_ms())
    .execute(conn)
    .await?;
    Ok(())
}

/// Name of the agent whose draft nobody has read yet.
pub async fn unread_in(
    conn: &mut SqliteConnection,
    target: &Target,
) -> Result<Option<String>, DbError> {
    Ok(
        sqlx::query_scalar("SELECT agent FROM unread_drafts WHERE target_id = ?")
            .bind(&target.id)
            .fetch_optional(conn)
            .await?,
    )
}

/// A person had this draft open and published it.
pub async fn read_in(conn: &mut SqliteConnection, target: &Target) -> Result<(), DbError> {
    sqlx::query("DELETE FROM unread_drafts WHERE target_id = ?")
        .bind(&target.id)
        .execute(conn)
        .await?;
    Ok(())
}
