//! Collection item aggregate. Data is checked against the collection's fields.

use crate::collections::list_fields_on;
use crate::{begin_immediate, clamp_limit, now_ms, parse_object, DbError};
use gesso_core::content::{Field, FieldType, Item, ItemStatus};
use serde_json::Value;
use sqlx::{SqliteConnection, SqlitePool};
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

async fn persist_on(
    conn: &mut SqliteConnection,
    mut item: Item,
    stored: Option<&Item>,
) -> Result<Item, DbError> {
    let fields = list_fields_on(conn, &item.collection_id).await?;
    item.validate(&fields)?;
    clean_rich_text(&mut item, &fields, stored);
    if item.updated_at == 0 {
        item.updated_at = now_ms();
    }
    Ok(item)
}

/// Every way to write an item comes through here, so rich text is clean in
/// storage. Text that did not change is left alone: older content may hold
/// markup that pages never showed, and saving a title must not remove it.
fn clean_rich_text(item: &mut Item, fields: &[Field], stored: Option<&Item>) {
    for f in fields
        .iter()
        .filter(|f| f.field_type == FieldType::RichText)
    {
        if let Some(Value::String(html)) = item.data.get_mut(&f.key) {
            let before = stored.and_then(|s| s.data.get(&f.key)?.as_str());
            if before != Some(html.as_str()) {
                *html = gesso_render::sanitize_rich_text(html);
            }
        }
    }
}

pub async fn create(pool: &SqlitePool, item: Item) -> Result<Item, DbError> {
    let mut tx = begin_immediate(pool).await?;
    let out = create_in(&mut tx, item).await?;
    tx.commit().await?;
    Ok(out)
}

pub async fn create_in(conn: &mut SqliteConnection, item: Item) -> Result<Item, DbError> {
    let item = persist_on(conn, item, None).await?;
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
    .execute(&mut *conn)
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

pub async fn list(
    pool: &SqlitePool,
    collection_id: &str,
    status: Option<ItemStatus>,
    after_slug: Option<&str>,
    limit: i64,
) -> Result<Vec<Item>, DbError> {
    let limit = clamp_limit(limit);
    // Item slugs are never empty, so "" means "from the start". Separate
    // queries keep `slug > ?` sargable: the index seeks to the cursor instead of
    // reading and discarding every earlier row.
    let after_slug = after_slug.unwrap_or("");
    let rows = match status.map(ItemStatus::as_str) {
        Some(status) => {
            sqlx::query_as!(
                ItemRow,
                r#"
                SELECT id AS "id!", collection_id AS "collection_id!", slug AS "slug!",
                       data_json AS "data_json!", status AS "status!", updated_at AS "updated_at!"
                FROM items
                WHERE collection_id = ? AND status = ? AND slug > ?
                ORDER BY slug ASC
                LIMIT ?
                "#,
                collection_id,
                status,
                after_slug,
                limit
            )
            .fetch_all(pool)
            .await?
        }
        None => {
            sqlx::query_as!(
                ItemRow,
                r#"
                SELECT id AS "id!", collection_id AS "collection_id!", slug AS "slug!",
                       data_json AS "data_json!", status AS "status!", updated_at AS "updated_at!"
                FROM items
                WHERE collection_id = ? AND slug > ?
                ORDER BY slug ASC
                LIMIT ?
                "#,
                collection_id,
                after_slug,
                limit
            )
            .fetch_all(pool)
            .await?
        }
    };
    rows.into_iter().map(to_item).collect()
}

/// Slugs in `[start, end)` for one collection, used to pick a free `-copy` suffix.
pub async fn list_slugs_in_range(
    pool: &SqlitePool,
    collection_id: &str,
    start: &str,
    end_exclusive: &str,
    limit: i64,
) -> Result<Vec<String>, DbError> {
    const MAX: i64 = 10_000;
    let limit = if limit <= 0 { 512 } else { limit.min(MAX) };
    let rows = sqlx::query!(
        r#"
        SELECT slug AS "slug!"
        FROM items
        WHERE collection_id = ?
          AND slug >= ?
          AND slug < ?
        ORDER BY slug ASC
        LIMIT ?
        "#,
        collection_id,
        start,
        end_exclusive,
        limit
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|row| row.slug).collect())
}

pub async fn update(pool: &SqlitePool, item: Item) -> Result<Item, DbError> {
    let mut tx = begin_immediate(pool).await?;
    let out = update_in(&mut tx, item).await?;
    tx.commit().await?;
    Ok(out)
}

/// Read, change and write one item under the write lock, so two people who
/// edit different fields of it both keep their edit.
pub async fn modify<E>(
    pool: &SqlitePool,
    id: &str,
    change: impl FnOnce(&mut Item) -> Result<(), E>,
) -> Result<Result<Item, E>, DbError> {
    let mut tx = begin_immediate(pool).await?;
    let mut item = get_on(&mut tx, id).await?.ok_or(DbError::NotFound)?;
    if let Err(e) = change(&mut item) {
        return Ok(Err(e));
    }
    let out = update_in(&mut tx, item).await?;
    tx.commit().await?;
    Ok(Ok(out))
}

async fn update_in(conn: &mut SqliteConnection, item: Item) -> Result<Item, DbError> {
    let stored = get_on(conn, &item.id).await?.ok_or(DbError::NotFound)?;
    let item = Item {
        collection_id: stored.collection_id.clone(),
        ..item
    };
    let mut item = persist_on(conn, item, Some(&stored)).await?;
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
    .fetch_optional(&mut *conn)
    .await?;
    to_item(row.ok_or(DbError::NotFound)?)
}

async fn get_on(conn: &mut SqliteConnection, id: &str) -> Result<Option<Item>, DbError> {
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
    .fetch_optional(&mut *conn)
    .await?;
    row.map(to_item).transpose()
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

/// Item ids whose `data_json` contains `needle` (typically a media id).
pub async fn referencing_media(pool: &SqlitePool, needle: &str) -> Result<Vec<String>, DbError> {
    let rows = sqlx::query!(
        r#"SELECT id AS "id!" FROM items WHERE instr(data_json, ?) > 0 ORDER BY id ASC"#,
        needle
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|r| r.id).collect())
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

        assert_eq!(
            list(&pool, &collection.id, None, None, 50)
                .await
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            list(&pool, &collection.id, Some(ItemStatus::Published), None, 50)
                .await
                .unwrap()
                .len(),
            1
        );
        delete(&pool, &created.id).await.unwrap();
        assert!(get(&pool, &created.id).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn rich_text_is_cleaned_when_it_changes() {
        let pool = test_pool().await;
        let collection = seed_collection(&pool).await;
        create_field(
            &pool,
            Field {
                id: new_id(),
                collection_id: collection.id.clone(),
                name: "Body".into(),
                key: "body".into(),
                field_type: FieldType::RichText,
                required: false,
                position: 1,
            },
        )
        .await
        .unwrap();
        let mut item = sample_item(collection.id, "a", "1 < 2 <b>");
        let hostile = "<p onclick=x>a<script>alert(1)</script><b>b</p>";
        item.data.insert("body".into(), json!(hostile));
        let created = create(&pool, item).await.unwrap();
        assert_eq!(created.data["body"], "<p>a<b>b</b></p>");
        assert_eq!(created.data["title"], "1 < 2 <b>", "text is not markup");

        // Written before rich text was cleaned: only a change replaces it.
        let old = "<p>a</p><img src=\"https://old.example/a.png\">";
        sqlx::query("UPDATE items SET data_json = json_set(data_json, '$.body', ?) WHERE id = ?")
            .bind(old)
            .bind(&created.id)
            .execute(&pool)
            .await
            .unwrap();
        let set = |key: &'static str, value: &'static str| {
            move |item: &mut Item| -> Result<(), ()> {
                item.data.insert(key.into(), json!(value));
                Ok(())
            }
        };
        let saved = modify(&pool, &created.id, set("title", "New")).await;
        assert_eq!(saved.unwrap().unwrap().data["body"], old);
        let saved = modify(&pool, &created.id, set("body", "<h1 id=x>New")).await;
        assert_eq!(saved.unwrap().unwrap().data["body"], "<h2>New</h2>");
    }

    #[tokio::test]
    async fn list_pages_by_cursor_with_and_without_status() {
        let pool = test_pool().await;
        let collection = seed_collection(&pool).await;
        for (i, slug) in ["a", "b", "c", "d", "e"].into_iter().enumerate() {
            let mut item = sample_item(collection.id.clone(), slug, slug);
            if i % 2 == 0 {
                item.status = ItemStatus::Published;
            }
            create(&pool, item).await.unwrap();
        }
        let slugs = |items: Vec<Item>| items.into_iter().map(|i| i.slug).collect::<Vec<_>>();
        let id = &collection.id;
        let all = list(&pool, id, None, None, 2).await.unwrap();
        assert_eq!(slugs(all), ["a", "b"]);
        let next = list(&pool, id, None, Some("b"), 2).await.unwrap();
        assert_eq!(slugs(next), ["c", "d"]);
        let published = Some(ItemStatus::Published);
        let first = list(&pool, id, published, None, 2).await.unwrap();
        assert_eq!(slugs(first), ["a", "c"]);
        let rest = list(&pool, id, published, Some("c"), 2).await.unwrap();
        assert_eq!(slugs(rest), ["e"]);
    }

    #[tokio::test]
    async fn item_update_keeps_stored_collection() {
        let pool = test_pool().await;
        let collection = seed_collection(&pool).await;
        let created = create(&pool, sample_item(collection.id.clone(), "hello", "Hello"))
            .await
            .unwrap();
        let mut spoofed = created.clone();
        spoofed.collection_id = new_id();
        spoofed.data.clear();
        assert!(update(&pool, spoofed).await.is_err());
        let got = get(&pool, &created.id).await.unwrap().unwrap();
        assert_eq!(got.data.get("title").unwrap(), "Hello");
        assert_eq!(got.collection_id, collection.id);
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

    #[tokio::test]
    async fn list_slugs_in_range_is_bounded_by_copy_prefix() {
        let pool = test_pool().await;
        let collection = seed_collection(&pool).await;
        for slug in [
            "hello",
            "hello-copy",
            "hello-copy-2",
            "hello-coq",
            "other-copy",
        ] {
            create(&pool, sample_item(collection.id.clone(), slug, slug))
                .await
                .unwrap();
        }
        let slugs = list_slugs_in_range(&pool, &collection.id, "hello-copy", "hello-copz", 100)
            .await
            .unwrap();
        assert_eq!(slugs, vec!["hello-copy".to_string(), "hello-copy-2".into()]);
    }
}
