//! Persisted patches. Undo applies the inverse and sets status to undone.

use crate::{now_ms, DbError};
use gesso_core::content::{Change, ChangeSource, ChangeStatus, TargetKind};
use sqlx::{SqliteConnection, SqlitePool};
use std::str::FromStr;

struct ChangeRow {
    id: String,
    site_id: String,
    target_kind: String,
    target_id: String,
    patch_json: String,
    source: String,
    status: String,
    created_at: i64,
}

fn to_change(row: ChangeRow) -> Result<Change, DbError> {
    Ok(Change {
        id: row.id,
        site_id: row.site_id,
        target_kind: TargetKind::from_str(&row.target_kind)?,
        target_id: row.target_id,
        patch: serde_json::from_str(&row.patch_json)?,
        source: ChangeSource::from_str(&row.source)?,
        status: ChangeStatus::from_str(&row.status)?,
        created_at: row.created_at,
    })
}

pub async fn create(pool: &SqlitePool, change: Change) -> Result<Change, DbError> {
    let mut conn = pool.acquire().await?;
    create_in(&mut conn, change).await
}

pub async fn create_in(conn: &mut SqliteConnection, mut change: Change) -> Result<Change, DbError> {
    change.validate()?;
    if change.created_at == 0 {
        change.created_at = now_ms();
    }
    let patch_json = serde_json::to_string(&change.patch)?;
    let target_kind = change.target_kind.as_str();
    let source = change.source.as_str();
    let status = change.status.as_str();
    sqlx::query!(
        r#"
        INSERT INTO changes (id, site_id, target_kind, target_id, patch_json, source, status, created_at)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?)
        "#,
        change.id,
        change.site_id,
        target_kind,
        change.target_id,
        patch_json,
        source,
        status,
        change.created_at
    )
    .execute(&mut *conn)
    .await?;
    Ok(change)
}

pub async fn get(pool: &SqlitePool, id: &str) -> Result<Option<Change>, DbError> {
    let row = sqlx::query_as!(
        ChangeRow,
        r#"
        SELECT id AS "id!", site_id AS "site_id!", target_kind AS "target_kind!",
               target_id AS "target_id!", patch_json AS "patch_json!",
               source AS "source!", status AS "status!", created_at AS "created_at!"
        FROM changes
        WHERE id = ?
        "#,
        id
    )
    .fetch_optional(pool)
    .await?;
    row.map(to_change).transpose()
}

pub async fn set_status_in(
    conn: &mut SqliteConnection,
    id: &str,
    status: ChangeStatus,
) -> Result<(), DbError> {
    let status = status.as_str();
    let res = sqlx::query!("UPDATE changes SET status = ? WHERE id = ?", status, id)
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
    use crate::{pages, sites, test_pool};
    use gesso_core::content::{new_id, Page, Site};
    use serde_json::{json, Map};

    #[tokio::test]
    async fn create_get_and_set_status() {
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
                slug: String::new(),
                title: "Home".into(),
                tree: pages::sample_tree(),
                seo: Map::new(),
                updated_at: 0,
            },
        )
        .await
        .unwrap();
        let created = create(
            &pool,
            Change {
                id: new_id(),
                site_id: site.id.clone(),
                target_kind: TargetKind::Page,
                target_id: page.id.clone(),
                patch: json!({"pages": [page.id.clone()], "collections": []}),
                source: ChangeSource::User,
                status: ChangeStatus::Kept,
                created_at: 0,
            },
        )
        .await
        .unwrap();
        let got = get(&pool, &created.id).await.unwrap().unwrap();
        assert_eq!(got.target_id, page.id);
        assert_eq!(got.status, ChangeStatus::Kept);
        let mut conn = pool.acquire().await.unwrap();
        set_status_in(&mut conn, &created.id, ChangeStatus::Undone)
            .await
            .unwrap();
        drop(conn);
        assert_eq!(
            get(&pool, &created.id).await.unwrap().unwrap().status,
            ChangeStatus::Undone
        );
    }
}
