//! Version snapshots of pages and items.

use crate::{now_ms, DbError};
use gesso_core::content::{TargetKind, Version};
use sqlx::SqlitePool;
use std::str::FromStr;

struct VersionRow {
    id: String,
    site_id: String,
    target_kind: String,
    target_id: String,
    snapshot_json: String,
    author_id: Option<String>,
    created_at: i64,
}

fn to_version(row: VersionRow) -> Result<Version, DbError> {
    Ok(Version {
        id: row.id,
        site_id: row.site_id,
        target_kind: TargetKind::from_str(&row.target_kind)?,
        target_id: row.target_id,
        snapshot: serde_json::from_str(&row.snapshot_json)?,
        author_id: row.author_id,
        created_at: row.created_at,
    })
}

pub async fn create(pool: &SqlitePool, mut version: Version) -> Result<Version, DbError> {
    version.validate()?;
    if version.created_at == 0 {
        version.created_at = now_ms();
    }
    let snapshot_json = serde_json::to_string(&version.snapshot)?;
    let target_kind = version.target_kind.as_str();
    let author_id = version.author_id.as_deref();
    sqlx::query!(
        r#"
        INSERT INTO versions (id, site_id, target_kind, target_id, snapshot_json, author_id, created_at)
        VALUES (?, ?, ?, ?, ?, ?, ?)
        "#,
        version.id,
        version.site_id,
        target_kind,
        version.target_id,
        snapshot_json,
        author_id,
        version.created_at
    )
    .execute(pool)
    .await?;
    Ok(version)
}

pub async fn get(pool: &SqlitePool, id: &str) -> Result<Option<Version>, DbError> {
    let row = sqlx::query_as!(
        VersionRow,
        r#"
        SELECT id AS "id!", site_id AS "site_id!", target_kind AS "target_kind!",
               target_id AS "target_id!", snapshot_json AS "snapshot_json!",
               author_id, created_at AS "created_at!"
        FROM versions
        WHERE id = ?
        "#,
        id
    )
    .fetch_optional(pool)
    .await?;
    row.map(to_version).transpose()
}

pub async fn list(
    pool: &SqlitePool,
    target_kind: TargetKind,
    target_id: &str,
) -> Result<Vec<Version>, DbError> {
    let kind = target_kind.as_str();
    let rows = sqlx::query_as!(
        VersionRow,
        r#"
        SELECT id AS "id!", site_id AS "site_id!", target_kind AS "target_kind!",
               target_id AS "target_id!", snapshot_json AS "snapshot_json!",
               author_id, created_at AS "created_at!"
        FROM versions
        WHERE target_kind = ? AND target_id = ?
        ORDER BY created_at DESC, id DESC
        "#,
        kind,
        target_id
    )
    .fetch_all(pool)
    .await?;
    rows.into_iter().map(to_version).collect()
}

pub async fn update(pool: &SqlitePool, version: &Version) -> Result<Version, DbError> {
    version.validate()?;
    let snapshot_json = serde_json::to_string(&version.snapshot)?;
    let target_kind = version.target_kind.as_str();
    let author_id = version.author_id.as_deref();
    let row = sqlx::query_as!(
        VersionRow,
        r#"
        UPDATE versions
        SET site_id = ?, target_kind = ?, target_id = ?, snapshot_json = ?, author_id = ?
        WHERE id = ?
        RETURNING id AS "id!", site_id AS "site_id!", target_kind AS "target_kind!",
                  target_id AS "target_id!", snapshot_json AS "snapshot_json!",
                  author_id, created_at AS "created_at!"
        "#,
        version.site_id,
        target_kind,
        version.target_id,
        snapshot_json,
        author_id,
        version.id
    )
    .fetch_optional(pool)
    .await?;
    to_version(row.ok_or(DbError::NotFound)?)
}

pub async fn delete(pool: &SqlitePool, id: &str) -> Result<(), DbError> {
    let res = sqlx::query!("DELETE FROM versions WHERE id = ?", id)
        .execute(pool)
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
    use crate::pages::{self, sample_tree};
    use crate::sites;
    use crate::test_pool;
    use gesso_core::content::{new_id, Page, Site};
    use serde_json::Map;

    #[tokio::test]
    async fn version_crud() {
        let pool = test_pool().await;
        let site = sites::create(
            &pool,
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
        let page = pages::create(
            &pool,
            Page {
                id: new_id(),
                site_id: site.id.clone(),
                slug: "home".into(),
                title: "Home".into(),
                tree: sample_tree(),
                seo: Map::new(),
                updated_at: 0,
            },
        )
        .await
        .unwrap();

        let created = create(
            &pool,
            Version {
                id: new_id(),
                site_id: site.id.clone(),
                target_kind: TargetKind::Page,
                target_id: page.id.clone(),
                snapshot: serde_json::to_value(&page.tree).unwrap(),
                author_id: None,
                created_at: 0,
            },
        )
        .await
        .unwrap();
        let got = get(&pool, &created.id).await.unwrap().unwrap();
        assert_eq!(got.target_kind, TargetKind::Page);
        assert_eq!(got.snapshot, serde_json::to_value(&page.tree).unwrap());

        let mut updated = got.clone();
        updated.snapshot = serde_json::json!({"kind": "root"});
        let saved = update(&pool, &updated).await.unwrap();
        assert_eq!(saved.snapshot["kind"], "root");

        assert_eq!(
            list(&pool, TargetKind::Page, &page.id).await.unwrap().len(),
            1
        );
        delete(&pool, &created.id).await.unwrap();
        assert!(get(&pool, &created.id).await.unwrap().is_none());
    }
}
