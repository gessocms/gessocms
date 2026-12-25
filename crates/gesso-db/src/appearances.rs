//! What the menu, header, footer and theme of a site were before.
//!
//! The document is stored as it was written. Whoever restores one decides what
//! of it still counts.

use crate::{now_ms, versions, DbError};
use gesso_core::content::{new_id, VersionKind};
use sqlx::{SqliteConnection, SqlitePool};

#[derive(Debug, Clone, serde::Serialize, sqlx::FromRow)]
pub struct Kept {
    pub id: String,
    /// `named`, `published` or `safety`.
    pub kind: String,
    pub name: String,
    /// Absent when nobody is known. The account may be gone since.
    pub author: Option<String>,
    pub created_at: i64,
}

fn limit(kind: VersionKind) -> i64 {
    match kind {
        VersionKind::Named => versions::MAX_PER_TARGET,
        // Looks have no draft, so none is kept by the hour.
        VersionKind::Published | VersionKind::Hourly => versions::MAX_PUBLISHED,
        VersionKind::Safety => versions::MAX_SAFETY,
    }
}

/// Keep a document, and drop the oldest of its kind when there are too many.
pub async fn keep_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    kind: VersionKind,
    document: &str,
    author: Option<&str>,
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO appearance_versions (id, site_id, kind, document, author_id, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5,
                 max(?6, coalesce((SELECT max(created_at) + 1 FROM appearance_versions
                                   WHERE site_id = ?2), 0)))",
    )
    .bind(new_id())
    .bind(site_id)
    .bind(kind.as_str())
    .bind(document)
    .bind(author)
    .bind(now_ms())
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "DELETE FROM appearance_versions WHERE id IN (
             SELECT id FROM appearance_versions WHERE site_id = ? AND kind = ?
             ORDER BY created_at DESC, id DESC LIMIT -1 OFFSET ?)",
    )
    .bind(site_id)
    .bind(kind.as_str())
    .bind(limit(kind))
    .execute(conn)
    .await?;
    Ok(())
}

/// Whether anything was kept of this site.
pub async fn any_in(conn: &mut SqliteConnection, site_id: &str) -> Result<bool, DbError> {
    Ok(
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM appearance_versions WHERE site_id = ?)")
            .bind(site_id)
            .fetch_one(conn)
            .await?,
    )
}

/// The latest first.
pub async fn list(pool: &SqlitePool, site_id: &str) -> Result<Vec<Kept>, DbError> {
    Ok(sqlx::query_as(
        "SELECT v.id, v.kind, v.name, u.name AS author, v.created_at
         FROM appearance_versions v LEFT JOIN users u ON u.id = v.author_id
         WHERE v.site_id = ? ORDER BY v.created_at DESC, v.id DESC",
    )
    .bind(site_id)
    .fetch_all(pool)
    .await?)
}

pub async fn document(
    conn: &mut SqliteConnection,
    site_id: &str,
    id: &str,
) -> Result<Option<String>, DbError> {
    Ok(
        sqlx::query_scalar("SELECT document FROM appearance_versions WHERE site_id = ? AND id = ?")
            .bind(site_id)
            .bind(id)
            .fetch_optional(conn)
            .await?,
    )
}
