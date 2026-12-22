//! Installed first-party extensions for a site.

use crate::{now_ms, parse_object, DbError};
use serde_json::{Map, Value};
use sqlx::{SqliteConnection, SqlitePool};

/// One installed extension row.
#[derive(Debug, Clone, PartialEq)]
pub struct SiteExtension {
    pub site_id: String,
    pub extension_id: String,
    pub enabled: bool,
    pub config: Map<String, Value>,
    pub updated_at: i64,
}

struct Row {
    site_id: String,
    extension_id: String,
    enabled: i64,
    config_json: String,
    updated_at: i64,
}

fn to_ext(row: Row) -> Result<SiteExtension, DbError> {
    Ok(SiteExtension {
        site_id: row.site_id,
        extension_id: row.extension_id,
        enabled: row.enabled != 0,
        config: parse_object(&row.config_json, "config_json")?,
        updated_at: row.updated_at,
    })
}

pub async fn list(pool: &SqlitePool, site_id: &str) -> Result<Vec<SiteExtension>, DbError> {
    let rows = sqlx::query_as!(
        Row,
        r#"
        SELECT site_id AS "site_id!", extension_id AS "extension_id!",
               enabled AS "enabled!", config_json AS "config_json!",
               updated_at AS "updated_at!"
        FROM site_extensions
        WHERE site_id = ?
        ORDER BY extension_id ASC
        "#,
        site_id
    )
    .fetch_all(pool)
    .await?;
    rows.into_iter().map(to_ext).collect()
}

pub async fn get(
    conn: &mut SqliteConnection,
    site_id: &str,
    extension_id: &str,
) -> Result<Option<SiteExtension>, DbError> {
    let row = sqlx::query_as!(
        Row,
        r#"
        SELECT site_id AS "site_id!", extension_id AS "extension_id!",
               enabled AS "enabled!", config_json AS "config_json!",
               updated_at AS "updated_at!"
        FROM site_extensions
        WHERE site_id = ? AND extension_id = ?
        "#,
        site_id,
        extension_id
    )
    .fetch_optional(conn)
    .await?;
    row.map(to_ext).transpose()
}

pub async fn install(
    conn: &mut SqliteConnection,
    site_id: &str,
    extension_id: &str,
    config: &Map<String, Value>,
) -> Result<SiteExtension, DbError> {
    let now = now_ms();
    let config_json = serde_json::to_string(config)?;
    sqlx::query!(
        r#"
        INSERT INTO site_extensions (site_id, extension_id, enabled, config_json, updated_at)
        VALUES (?, ?, 1, ?, ?)
        "#,
        site_id,
        extension_id,
        config_json,
        now
    )
    .execute(&mut *conn)
    .await?;
    get(conn, site_id, extension_id)
        .await?
        .ok_or(DbError::NotFound)
}

pub async fn set_enabled(
    conn: &mut SqliteConnection,
    site_id: &str,
    extension_id: &str,
    enabled: bool,
) -> Result<SiteExtension, DbError> {
    let now = now_ms();
    let flag: i64 = i64::from(enabled);
    let res = sqlx::query!(
        r#"
        UPDATE site_extensions
        SET enabled = ?, updated_at = ?
        WHERE site_id = ? AND extension_id = ?
        "#,
        flag,
        now,
        site_id,
        extension_id
    )
    .execute(&mut *conn)
    .await?;
    if res.rows_affected() == 0 {
        return Err(DbError::NotFound);
    }
    get(conn, site_id, extension_id)
        .await?
        .ok_or(DbError::NotFound)
}

pub async fn set_config(
    conn: &mut SqliteConnection,
    site_id: &str,
    extension_id: &str,
    config: &Map<String, Value>,
) -> Result<SiteExtension, DbError> {
    let now = now_ms();
    let config_json = serde_json::to_string(config)?;
    let res = sqlx::query!(
        r#"
        UPDATE site_extensions
        SET config_json = ?, updated_at = ?
        WHERE site_id = ? AND extension_id = ?
        "#,
        config_json,
        now,
        site_id,
        extension_id
    )
    .execute(&mut *conn)
    .await?;
    if res.rows_affected() == 0 {
        return Err(DbError::NotFound);
    }
    get(conn, site_id, extension_id)
        .await?
        .ok_or(DbError::NotFound)
}

pub async fn uninstall(
    conn: &mut SqliteConnection,
    site_id: &str,
    extension_id: &str,
) -> Result<(), DbError> {
    let res = sqlx::query!(
        r#"
        DELETE FROM site_extensions
        WHERE site_id = ? AND extension_id = ?
        "#,
        site_id,
        extension_id
    )
    .execute(&mut *conn)
    .await?;
    if res.rows_affected() == 0 {
        Err(DbError::NotFound)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{sites, test_pool};
    use gesso_core::content::{new_id, Site};
    use serde_json::{json, Map};

    async fn site(pool: &sqlx::SqlitePool) -> String {
        let s = sites::create(
            pool,
            Site {
                id: new_id(),
                name: "Acme".into(),
                domain: "acme.test".into(),
                settings: Map::new(),
                created_at: 0,
            },
        )
        .await
        .unwrap();
        s.id
    }

    #[tokio::test]
    async fn install_enable_config_uninstall() {
        let pool = test_pool().await;
        let site_id = site(&pool).await;
        let mut conn = pool.acquire().await.unwrap();
        let mut cfg = Map::new();
        cfg.insert("wordsPerMinute".into(), json!(180));
        let row = install(&mut conn, &site_id, "reading-time", &cfg)
            .await
            .unwrap();
        assert!(row.enabled);
        assert_eq!(row.config.get("wordsPerMinute").unwrap(), 180);

        let off = set_enabled(&mut conn, &site_id, "reading-time", false)
            .await
            .unwrap();
        assert!(!off.enabled);

        cfg.insert("wordsPerMinute".into(), json!(200));
        let saved = set_config(&mut conn, &site_id, "reading-time", &cfg)
            .await
            .unwrap();
        assert_eq!(saved.config.get("wordsPerMinute").unwrap(), 200);

        assert!(get(&mut conn, &site_id, "reading-time")
            .await
            .unwrap()
            .is_some());
        uninstall(&mut conn, &site_id, "reading-time")
            .await
            .unwrap();
        assert!(get(&mut conn, &site_id, "reading-time")
            .await
            .unwrap()
            .is_none());
        assert!(matches!(
            uninstall(&mut conn, &site_id, "reading-time").await,
            Err(DbError::NotFound)
        ));
    }

    #[tokio::test]
    async fn duplicate_install_conflicts() {
        let pool = test_pool().await;
        let site_id = site(&pool).await;
        let mut conn = pool.acquire().await.unwrap();
        install(&mut conn, &site_id, "home-link", &Map::new())
            .await
            .unwrap();
        assert!(matches!(
            install(&mut conn, &site_id, "home-link", &Map::new()).await,
            Err(DbError::Conflict)
        ));
    }
}
