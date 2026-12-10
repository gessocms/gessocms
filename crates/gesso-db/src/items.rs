//! Collection item aggregate. Data is checked against the collection's fields.

use crate::collections::list_fields;
use crate::{now_ms, parse_object, DbError};
use gesso_core::content::{Item, ItemStatus};
use sqlx::SqlitePool;
use std::str::FromStr;

struct ItemRow {
    id: String,
    collection_id: String,
    slug: String,
    data_json: String,
    status: String,
    updated_at: i64,
}

fn to_item(row: ItemRow) -> Result<Item, DbError> {
    Ok(Item {
        id: row.id,
        collection_id: row.collection_id,
        slug: row.slug,
        data: parse_object(&row.data_json, "data_json")?,
        status: ItemStatus::from_str(&row.status)?,
        updated_at: row.updated_at,
    })
}

async fn persist(pool: &SqlitePool, mut item: Item) -> Result<Item, DbError> {
    let fields = list_fields(pool, &item.collection_id).await?;
    item.validate(&fields)?;
    if item.updated_at == 0 {
        item.updated_at = now_ms();
    }
    Ok(item)
}

pub async fn create(pool: &SqlitePool, item: Item) -> Result<Item, DbError> {
    let item = persist(pool, item).await?;
    let data_json = serde_json::to_string(&item.data)?;
    let status = item.status.as_str();
    sqlx::query!(
        r#"
        INSERT INTO items (id, collection_id, slug, data_json, status, updated_at)
        VALUES (?, ?, ?, ?, ?, ?)
        "#,
        item.id,
        item.collection_id,
        item.slug,
        data_json,
        status,
        item.updated_at
    )
    .execute(pool)
    .await?;
    Ok(item)
}

pub async fn get(pool: &SqlitePool, id: &str) -> Result<Option<Item>, DbError> {
    let row = sqlx::query_as!(
        ItemRow,
        r#"
        SELECT id AS "id!", collection_id AS "collection_id!", slug AS "slug!",
               data_json AS "data_json!", status AS "status!", updated_at AS "updated_at!"
        FROM items
        WHERE id = ?
        "#,
        id
    )
    .fetch_optional(pool)
    .await?;
    row.map(to_item).transpose()
}

pub async fn list(pool: &SqlitePool, collection_id: &str) -> Result<Vec<Item>, DbError> {
    let rows = sqlx::query_as!(
        ItemRow,
        r#"
        SELECT id AS "id!", collection_id AS "collection_id!", slug AS "slug!",
               data_json AS "data_json!", status AS "status!", updated_at AS "updated_at!"
        FROM items
        WHERE collection_id = ?
        ORDER BY slug ASC, id ASC
        "#,
        collection_id
    )
    .fetch_all(pool)
    .await?;
    rows.into_iter().map(to_item).collect()
}

pub async fn update(pool: &SqlitePool, item: Item) -> Result<Item, DbError> {
    let mut item = persist(pool, item).await?;
    item.updated_at = now_ms();
    let data_json = serde_json::to_string(&item.data)?;
    let status = item.status.as_str();
    let row = sqlx::query_as!(
        ItemRow,
        r#"
        UPDATE items
        SET slug = ?, data_json = ?, status = ?, updated_at = ?
        WHERE id = ?
        RETURNING id AS "id!", collection_id AS "collection_id!", slug AS "slug!",
                  data_json AS "data_json!", status AS "status!", updated_at AS "updated_at!"
        "#,
        item.slug,
        data_json,
        status,
        item.updated_at,
        item.id
    )
    .fetch_optional(pool)
    .await?;
    to_item(row.ok_or(DbError::NotFound)?)
}

pub async fn delete(pool: &SqlitePool, id: &str) -> Result<(), DbError> {
    let res = sqlx::query!("DELETE FROM items WHERE id = ?", id)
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
    use crate::collections::{self, create_field};
    use crate::sites;
    use crate::test_pool;
    use gesso_core::content::{new_id, Collection, Field, FieldType, Site};
    use serde_json::{json, Map};

    async fn seed_collection(pool: &SqlitePool) -> Collection {
        let site = sites::create(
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
        let collection = collections::create(
            pool,
            Collection {
                id: new_id(),
                site_id: site.id,
                name: "Posts".into(),
                slug: "posts".into(),
            },
        )
        .await
        .unwrap();
        create_field(
            pool,
            Field {
                id: new_id(),
                collection_id: collection.id.clone(),
                name: "Title".into(),
                key: "title".into(),
                field_type: FieldType::Text,
                required: true,
                position: 0,
            },
        )
        .await
        .unwrap();
        collection
    }

    fn sample_item(collection_id: String, slug: &str, title: &str) -> Item {
        let mut data = Map::new();
        data.insert("title".into(), json!(title));
        Item {
            id: new_id(),
            collection_id,
            slug: slug.into(),
            data,
            status: ItemStatus::Draft,
            updated_at: 0,
        }
    }

    #[tokio::test]
    async fn item_crud() {
        let pool = test_pool().await;
        let collection = seed_collection(&pool).await;
        let created = create(&pool, sample_item(collection.id.clone(), "hello", "Hello"))
            .await
            .unwrap();
        let got = get(&pool, &created.id).await.unwrap().unwrap();
        assert_eq!(got.data.get("title").unwrap(), "Hello");
        assert_eq!(got.status, ItemStatus::Draft);

        let mut updated = got.clone();
        updated.status = ItemStatus::Published;
        updated.data.insert("title".into(), json!("Hello world"));
        let saved = update(&pool, updated).await.unwrap();
        assert_eq!(saved.status, ItemStatus::Published);
        assert_eq!(saved.data.get("title").unwrap(), "Hello world");

        assert_eq!(list(&pool, &collection.id).await.unwrap().len(), 1);
        delete(&pool, &created.id).await.unwrap();
        assert!(get(&pool, &created.id).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn item_rejects_data_that_does_not_match_fields() {
        let pool = test_pool().await;
        let collection = seed_collection(&pool).await;
        let mut item = sample_item(collection.id.clone(), "hello", "Hello");
        item.data.insert("nope".into(), json!("x"));
        assert!(create(&pool, item).await.is_err());

        let mut item = sample_item(collection.id, "hello", "Hello");
        item.data.remove("title");
        assert!(create(&pool, item).await.is_err());
    }

    #[tokio::test]
    async fn item_rejects_bad_slug() {
        let pool = test_pool().await;
        let collection = seed_collection(&pool).await;
        let item = sample_item(collection.id, "Hello World", "Hello");
        assert!(create(&pool, item).await.is_err());
    }
}
