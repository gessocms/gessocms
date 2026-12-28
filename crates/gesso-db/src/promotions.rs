//! What another installation of a site sent here, and how each draft was before,
//! so that all of it can be taken back.
//!
//! What goes online from it is a release ([`crate::releases`]). This only knows
//! the drafts.

use crate::revisions::Author;
use crate::rights::{Because, Right};
use crate::targets::Doc;
use crate::{changes, now_ms, releases, versions, DbError};
use gesso_core::content::{new_id, Target};
use serde::{Deserialize, Serialize};
use sqlx::SqliteConnection;
use std::collections::BTreeMap;

/// How many a site keeps. An older one cannot be taken back any more, but what
/// it replaced is still in the history of each page.
const KEPT: i64 = 50;

/// Name of the copy that is kept of a draft before. The editor shows it.
pub const BEFORE: &str = "Before a promotion";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    /// `page` for everything that has blocks, or `form`.
    pub kind: String,
    pub id: String,
    pub title: String,
    /// The version that holds the draft from before. `None` for what the
    /// promotion made, and for what it left as it was.
    #[serde(default)]
    pub before: Option<String>,
    pub made: bool,
    /// The address it had before, when that is another one.
    #[serde(default)]
    pub slug: Option<String>,
    /// The version that visitors saw then, or nothing in it when it was not
    /// online. `None` for a form, and for a promotion from before this was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shown: Option<String>,
    /// What it said right after, as a short name for its content.
    pub after: String,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Promotion {
    pub id: String,
    pub site_id: String,
    pub release_id: Option<String>,
    pub source: String,
    entries: String,
    went: Option<String>,
    pub created_at: i64,
    pub undone_at: Option<i64>,
}

impl Promotion {
    pub fn entries(&self) -> Result<Vec<Entry>, DbError> {
        Ok(serde_json::from_str(&self.entries)?)
    }

    /// What its release put online, when somebody deleted that one since.
    pub fn went(&self) -> Result<Vec<releases::Entry>, DbError> {
        Ok(match &self.went {
            Some(went) => serde_json::from_str(went)?,
            None => Vec::new(),
        })
    }
}

pub async fn note_in(
    conn: &mut SqliteConnection,
    (site, release): (&str, &str),
    source: &str,
    entries: &[Entry],
    by: &str,
) -> Result<String, DbError> {
    let id = new_id();
    sqlx::query(
        "INSERT INTO promotions (id, site_id, release_id, source, entries, created_by, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(site)
    .bind(release)
    .bind(source)
    .bind(serde_json::to_string(entries)?)
    .bind(by)
    .bind(now_ms())
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "DELETE FROM promotions WHERE site_id = ?1 AND id NOT IN (
             SELECT id FROM promotions WHERE site_id = ?1 ORDER BY created_at DESC, id DESC LIMIT ?2)",
    )
    .bind(site)
    .bind(KEPT)
    .execute(conn)
    .await?;
    Ok(id)
}

pub async fn get_in(conn: &mut SqliteConnection, id: &str) -> Result<Option<Promotion>, DbError> {
    let sql = "SELECT id, site_id, release_id, source, entries, went, created_at, undone_at
               FROM promotions WHERE id = ?";
    Ok(sqlx::query_as(sql).bind(id).fetch_optional(conn).await?)
}

/// Keep what the way back needs of a release that is about to be deleted.
pub(crate) async fn keep_release_in(
    conn: &mut SqliteConnection,
    release: &str,
) -> Result<(), DbError> {
    let online: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM promotions p JOIN releases r ON r.id = p.release_id
                        WHERE r.id = ? AND r.state = 'published' AND p.undone_at IS NULL)",
    )
    .bind(release)
    .fetch_one(&mut *conn)
    .await?;
    if !online {
        return Ok(());
    }
    let went = releases::entries_in(conn, release).await?;
    sqlx::query("UPDATE promotions SET went = ? WHERE release_id = ?")
        .bind(serde_json::to_string(&went)?)
        .bind(release)
        .execute(conn)
        .await?;
    Ok(())
}

pub async fn undone_in(conn: &mut SqliteConnection, id: &str) -> Result<(), DbError> {
    sqlx::query("UPDATE promotions SET undone_at = ?, went = NULL WHERE id = ?")
        .bind(now_ms())
        .bind(id)
        .execute(conn)
        .await?;
    Ok(())
}

/// Give a draft what `to` says, address included, and keep how it was. Returns
/// the version that holds that.
pub async fn replace_in(
    conn: &mut SqliteConnection,
    doc: &Doc,
    to: &Doc,
    (by, right): (&str, Right<'_>),
    ip: Option<&str>,
) -> Result<String, DbError> {
    let site = doc.site_id();
    let kept = versions::safety_in(conn, site, &doc.target(), Some(by), BEFORE).await?;
    let by = (&Author::user(by), right);
    changes::replace_in(conn, site, doc, to, by, ip).await?;
    Ok(kept)
}

/// Bring a draft back to a version that [`replace_in`] kept. False when that
/// version is gone.
pub async fn back_in(
    conn: &mut SqliteConnection,
    doc: &Doc,
    (version, slug): (&str, Option<&str>),
    by: &str,
    ip: Option<&str>,
) -> Result<bool, DbError> {
    let (site, target) = (doc.site_id(), doc.target());
    let Some(version) = versions::get_for(conn, site, &target, version).await? else {
        return Ok(false);
    };
    let authors = versions::authors_of(conn, &version).await?;
    let mut old = doc.clone();
    old.load_in(conn, version.snapshot).await?;
    if let (Doc::Page(page), Some(slug)) = (&mut old, slug) {
        slug.clone_into(&mut page.slug);
    }
    versions::safety_in(conn, site, &target, Some(by), versions::BEFORE_RESTORE).await?;
    let author = Author {
        back: Some(&authors),
        ..Author::user(by)
    };
    let right = Right::Allowed(Because::WasHere);
    changes::replace_in(conn, site, doc, &old, (&author, right), ip).await?;
    Ok(true)
}

/// The file here that a file of another installation became.
pub async fn files_in(conn: &mut SqliteConnection) -> Result<BTreeMap<String, String>, DbError> {
    let rows: Vec<(String, String)> = sqlx::query_as("SELECT theirs, ours FROM promoted_files")
        .fetch_all(conn)
        .await?;
    Ok(rows.into_iter().collect())
}

/// Remember which file one became. Refused when there is no such file here.
pub async fn keep_file_in(
    conn: &mut SqliteConnection,
    theirs: &str,
    ours: &str,
) -> Result<bool, DbError> {
    let done = sqlx::query(
        "INSERT INTO promoted_files (theirs, ours)
         SELECT ?1, id FROM media WHERE id = ?2
         ON CONFLICT (theirs) DO UPDATE SET ours = excluded.ours",
    )
    .bind(theirs)
    .bind(ours)
    .execute(conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// Every page, part and page of a content type, with its kind and the content
/// type it lays out.
pub async fn pages_in(
    conn: &mut SqliteConnection,
    site: &str,
) -> Result<Vec<(Target, String, Option<String>)>, DbError> {
    let rows: Vec<(String, String, Option<String>)> = sqlx::query_as(
        "SELECT p.id, p.page_kind, c.slug FROM pages p
         LEFT JOIN collections c ON c.id = p.collection_id
         WHERE p.site_id = ? AND p.deleted_at IS NULL ORDER BY p.page_kind, p.slug, p.id",
    )
    .bind(site)
    .fetch_all(conn)
    .await?;
    let rows = rows.into_iter();
    Ok(rows
        .map(|(id, kind, of)| (Target::page(&id), kind, of))
        .collect())
}
