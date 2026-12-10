//! Storage for GessoCMS.
//!
//! SQLite is the default and needs no setup. Postgres comes later behind the
//! same repository functions.

#![forbid(unsafe_code)]

pub mod collections;
pub mod items;
pub mod pages;
pub mod sites;
pub mod versions;

use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::SqlitePool;
use std::str::FromStr;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error("database error: {0}")]
    Sqlx(sqlx::Error),
    #[error("migration error: {0}")]
    Migrate(#[from] sqlx::migrate::MigrateError),
    #[error(transparent)]
    Validation(#[from] gesso_core::content::ValidationError),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("column {0} is not a json object")]
    NotAnObject(&'static str),
    #[error("not found")]
    NotFound,
    #[error("unique constraint violated")]
    Conflict,
    #[error("foreign key constraint violated")]
    ForeignKey,
}

impl From<sqlx::Error> for DbError {
    fn from(err: sqlx::Error) -> Self {
        map_db_err(err)
    }
}

pub(crate) fn map_db_err(err: sqlx::Error) -> DbError {
    if let sqlx::Error::Database(e) = &err {
        if e.is_unique_violation() {
            return DbError::Conflict;
        }
        if e.is_foreign_key_violation() {
            return DbError::ForeignKey;
        }
    }
    DbError::Sqlx(err)
}

pub(crate) fn now_ms() -> i64 {
    i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or_default(),
    )
    .unwrap_or(i64::MAX)
}

pub(crate) fn parse_object(
    json: &str,
    column: &'static str,
) -> Result<serde_json::Map<String, serde_json::Value>, DbError> {
    match serde_json::from_str(json)? {
        serde_json::Value::Object(map) => Ok(map),
        _ => Err(DbError::NotAnObject(column)),
    }
}

/// Open the database, creating the file if it is missing, and run migrations.
///
/// `url` looks like `sqlite://gesso.db` or `sqlite::memory:`.
pub async fn connect(url: &str) -> Result<SqlitePool, DbError> {
    let options = SqliteConnectOptions::from_str(url)?
        .create_if_missing(true)
        .foreign_keys(true);
    // One connection for in-memory DBs so every query sees the same catalog.
    let in_memory = url.contains(":memory:") || url.contains("mode=memory");
    let max_connections = if in_memory { 1 } else { 5 };
    let pool = SqlitePoolOptions::new()
        .max_connections(max_connections)
        .connect_with(options)
        .await?;
    sqlx::migrate!("./migrations").run(&pool).await?;
    Ok(pool)
}

#[cfg(test)]
pub(crate) async fn test_pool() -> SqlitePool {
    connect("sqlite::memory:").await.expect("connect test db")
}

#[cfg(test)]
mod tests {
    use super::*;
    use gesso_core::content::new_id;

    #[tokio::test]
    async fn migrations_run_on_a_fresh_database() {
        let pool = connect("sqlite::memory:").await.unwrap();
        let (count,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM meta")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 1);
        let (sites,): (i64,) = sqlx::query_as(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'sites'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(sites, 1);
    }

    #[tokio::test]
    async fn migrations_are_idempotent_on_restart() {
        let path = std::env::temp_dir().join(format!("gesso-mig-{}.db", new_id()));
        let url = format!("sqlite://{}", path.display());
        connect(&url).await.unwrap();
        connect(&url).await.unwrap();
        let _ = std::fs::remove_file(&path);
    }
}
