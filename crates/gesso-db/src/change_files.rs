//! Files that an app brings with a [change](crate::change_sets).
//!
//! The change has a part for each, so that a person decides about it like
//! about everything else. Here is where the file comes from, and which file of
//! the library it has become.

use crate::change_sets::{part, put_part_in, NewPart};
use crate::{now_ms, DbError};
use gesso_core::changes::Patch;
use serde_json::{json, Value};
use sqlx::SqliteConnection;

/// How long the address that takes a file works.
pub const SEND_WITHIN_MS: i64 = 60 * 60 * 1000;
/// Files of one change.
pub const MOST: i64 = 50;

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct File {
    pub id: String,
    pub set_id: String,
    pub name: String,
    pub alt: String,
    pub kind: String,
    pub url: Option<String>,
    /// The file of the library, once it is here.
    pub media_id: Option<String>,
}

macro_rules! select {
    ($rest:literal) => {
        concat!(
            "SELECT f.id, f.set_id, f.name, f.alt, f.kind, f.url, f.media_id FROM change_files f ",
            $rest
        )
    };
}

pub struct New<'a> {
    pub set: &'a str,
    /// 64 hexadecimal digits that nobody can guess.
    pub id: &'a str,
    pub name: &'a str,
    pub alt: &'a str,
    pub kind: &'a str,
    pub url: Option<&'a str>,
    pub token_hash: Option<&'a [u8]>,
}

/// How a change names the file as long as it is not here.
pub fn path(id: &str) -> String {
    format!("/media/{id}.file")
}

pub async fn add_in(conn: &mut SqliteConnection, new: &New<'_>) -> Result<(), DbError> {
    let now = now_ms();
    sqlx::query(
        "INSERT INTO change_files (id, set_id, name, alt, kind, url, token_hash, token_until,
                                   created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, iif(?7 IS NULL, NULL, ?8), ?9)",
    )
    .bind(new.id)
    .bind(new.set)
    .bind(new.name)
    .bind(new.alt)
    .bind(new.kind)
    .bind(new.url)
    .bind(new.token_hash)
    .bind(now + SEND_WITHIN_MS)
    .bind(now)
    .execute(&mut *conn)
    .await?;
    let mut after = json!({ "name": new.name, "alt": new.alt });
    if let Some(url) = new.url {
        after["url"] = json!(url);
    }
    let part = NewPart {
        kind: part::FILE,
        subject: ("media", new.id),
        name: "",
        before: &Value::Null,
        after: &after,
        revision: None,
    };
    put_part_in(conn, new.set, &part).await
}

pub async fn count_in(conn: &mut SqliteConnection, set: &str) -> Result<i64, DbError> {
    let count = sqlx::query_scalar("SELECT count(*) FROM change_files WHERE set_id = ?");
    Ok(count.bind(set).fetch_one(conn).await?)
}

pub async fn of_set_in(conn: &mut SqliteConnection, set: &str) -> Result<Vec<File>, DbError> {
    let rows = sqlx::query_as(select!("WHERE f.set_id = ? ORDER BY f.created_at, f.id"));
    Ok(rows.bind(set).fetch_all(conn).await?)
}

/// These files by their ids.
pub async fn of_ids_in(conn: &mut SqliteConnection, ids: &[&String]) -> Result<Vec<File>, DbError> {
    let rows = sqlx::query_as(select!("WHERE f.id IN (SELECT value FROM json_each(?))"));
    let ids = serde_json::to_string(ids)?;
    Ok(rows.bind(ids).fetch_all(conn).await?)
}

/// Ids of a site that begin like this, in changes of one connection. `None` is
/// the AI of the editor.
pub async fn with_start_in(
    conn: &mut SqliteConnection,
    (site, connection): (&str, Option<&str>),
    start: &str,
) -> Result<Vec<String>, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT f.id FROM change_files f JOIN change_sets s ON s.id = f.set_id
         WHERE f.id >= ?1 AND f.id < ?1 || 'g' AND s.site_id = ?2 AND s.connection_id IS ?3
         LIMIT 2",
    )
    .bind(start)
    .bind(site)
    .bind(connection)
    .fetch_all(conn)
    .await?)
}

/// A file that is expected at an address, and of whose app.
#[derive(Debug, Clone)]
pub struct Expected {
    pub file: File,
    pub site_id: String,
    pub connection_id: String,
}

/// What the address with this token takes: once, and as long as the change is
/// open.
pub async fn expected_in(
    conn: &mut SqliteConnection,
    token_hash: &[u8],
) -> Result<Option<Expected>, DbError> {
    let now = now_ms();
    let file = sqlx::query_as(select!(
        "WHERE f.token_hash = ? AND f.token_until > ? AND f.media_id IS NULL"
    ));
    let file: Option<File> = file
        .bind(token_hash)
        .bind(now)
        .fetch_optional(&mut *conn)
        .await?;
    let Some(file) = file else {
        return Ok(None);
    };
    let of: Option<(String, String)> = sqlx::query_as(
        "SELECT s.site_id, s.connection_id FROM change_sets s
         JOIN change_parts p ON p.set_id = s.id AND p.subject = ?1 AND p.kind = 'file'
         WHERE s.id = ?2 AND s.connection_id IS NOT NULL AND s.state = 'open'
           AND s.expires_at > ?3 AND p.status = 'proposed'",
    )
    .bind(&file.id)
    .bind(&file.set_id)
    .bind(now)
    .fetch_optional(conn)
    .await?;
    Ok(of.map(|(site_id, connection_id)| Expected {
        file,
        site_id,
        connection_id,
    }))
}

/// The file is in the library. `new` says that it was not before. False when
/// somebody else was faster.
pub async fn arrived_in(
    conn: &mut SqliteConnection,
    id: &str,
    media: &str,
    new: bool,
) -> Result<bool, DbError> {
    let done = sqlx::query(
        "UPDATE change_files SET media_id = ?, brought = ?, token_hash = NULL, token_until = NULL
         WHERE id = ? AND media_id IS NULL",
    )
    .bind(media)
    .bind(new)
    .bind(id)
    .execute(conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// Change what the open edits of a change say. `write` answers whether it did.
/// Only for the place of a file: what the edits were made for stays the same.
pub async fn rewrite_edits_in(
    conn: &mut SqliteConnection,
    set: &str,
    mut write: impl FnMut(&mut Patch) -> bool,
) -> Result<(), DbError> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT id, patch_json FROM changes WHERE set_id = ? AND status = 'proposed'",
    )
    .bind(set)
    .fetch_all(&mut *conn)
    .await?;
    for (id, patch) in rows {
        let mut patch: Patch = serde_json::from_str(&patch)?;
        if write(&mut patch) {
            sqlx::query("UPDATE changes SET patch_json = ? WHERE id = ?")
                .bind(serde_json::to_string(&patch)?)
                .bind(id)
                .execute(&mut *conn)
                .await?;
        }
    }
    Ok(())
}

/// Files of the library that a change brought and nobody kept, and that no
/// other change has.
pub async fn leftovers(conn: &mut SqliteConnection, limit: i64) -> Result<Vec<String>, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT DISTINCT f.media_id FROM change_files f
         WHERE f.brought = 1 AND f.media_id IS NOT NULL
           AND NOT EXISTS (
               SELECT 1 FROM change_files o
               JOIN change_parts p ON p.set_id = o.set_id AND p.subject = o.id AND p.kind = 'file'
               WHERE o.media_id = f.media_id AND p.status <> 'undone')
         LIMIT ?",
    )
    .bind(limit)
    .fetch_all(conn)
    .await?)
}

/// Whether an open suggestion shows this file.
pub async fn is_suggested_in(conn: &mut SqliteConnection, media: &str) -> Result<bool, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM changes
                        WHERE status = 'proposed' AND instr(patch_json, ?1) > 0)",
    )
    .bind(media)
    .fetch_one(conn)
    .await?)
}

/// The app of an open suggestion with a file that is not here and that this
/// text names.
pub async fn awaited_in(
    conn: &mut SqliteConnection,
    text: &str,
) -> Result<Option<String>, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT s.app FROM change_files f
         JOIN change_sets s ON s.id = f.set_id
         JOIN change_parts p ON p.set_id = f.set_id AND p.subject = f.id AND p.kind = 'file'
         WHERE f.media_id IS NULL AND p.status = 'proposed' AND instr(?, f.id) > 0
         LIMIT 1",
    )
    .bind(text)
    .fetch_optional(conn)
    .await?)
}

/// The file belongs to the library like any other.
pub async fn settled_in(conn: &mut SqliteConnection, media: &str) -> Result<(), DbError> {
    sqlx::query("UPDATE change_files SET brought = 0 WHERE media_id = ?")
        .bind(media)
        .execute(conn)
        .await?;
    Ok(())
}
