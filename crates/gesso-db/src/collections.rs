//! Collection and field aggregates.

use crate::{begin_immediate, commit, parse_object, rollback, DbError};
use gesso_core::content::{validate_item_data, Collection, Field, FieldType};
use sqlx::{SqliteConnection, SqlitePool};
use std::str::FromStr;

struct CollectionRow {
    id: String,
    site_id: String,
    name: String,
    slug: String,
}

fn to_collection(row: CollectionRow) -> Collection {
    Collection {
        id: row.id,
        site_id: row.site_id,
        name: row.name,
        slug: row.slug,
    }
}

struct FieldRow {
    id: String,
    collection_id: String,
    name: String,
    key: String,
    field_type: String,
    required: i64,
    position: i64,
}

fn to_field(row: FieldRow) -> Result<Field, DbError> {
    Ok(Field {
        id: row.id,
        collection_id: row.collection_id,
        name: row.name,
        key: row.key,
        field_type: FieldType::from_str(&row.field_type)?,
        required: row.required != 0,
        position: row.position,
    })
}

pub async fn create(pool: &SqlitePool, collection: Collection) -> Result<Collection, DbError> {
    collection.validate()?;
    sqlx::query!(
        r#"
        INSERT INTO collections (id, site_id, name, slug)
        VALUES (?, ?, ?, ?)
        "#,
        collection.id,
        collection.site_id,
        collection.name,
        collection.slug
    )
    .execute(pool)
    .await?;
    Ok(collection)
}

pub async fn get(pool: &SqlitePool, id: &str) -> Result<Option<Collection>, DbError> {
    let row = sqlx::query_as!(
        CollectionRow,
        r#"
        SELECT id AS "id!", site_id AS "site_id!", name AS "name!", slug AS "slug!"
        FROM collections
        WHERE id = ?
        "#,
        id
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.map(to_collection))
}

pub async fn list(pool: &SqlitePool, site_id: &str) -> Result<Vec<Collection>, DbError> {
    let rows = sqlx::query_as!(
        CollectionRow,
        r#"
        SELECT id AS "id!", site_id AS "site_id!", name AS "name!", slug AS "slug!"
        FROM collections
        WHERE site_id = ?
        ORDER BY slug ASC, id ASC
        "#,
        site_id
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(to_collection).collect())
}

pub async fn update(pool: &SqlitePool, collection: &Collection) -> Result<Collection, DbError> {
    collection.validate()?;
    let row = sqlx::query_as!(
        CollectionRow,
        r#"
        UPDATE collections
        SET name = ?, slug = ?
        WHERE id = ?
        RETURNING id AS "id!", site_id AS "site_id!", name AS "name!", slug AS "slug!"
        "#,
        collection.name,
        collection.slug,
        collection.id
    )
    .fetch_optional(pool)
    .await?;
    Ok(to_collection(row.ok_or(DbError::NotFound)?))
}

pub async fn delete(pool: &SqlitePool, id: &str) -> Result<(), DbError> {
    let res = sqlx::query!("DELETE FROM collections WHERE id = ?", id)
        .execute(pool)
        .await?;
    if res.rows_affected() == 0 {
        Err(DbError::NotFound)
    } else {
        Ok(())
    }
}

pub async fn create_field(pool: &SqlitePool, field: Field) -> Result<Field, DbError> {
    field.validate()?;
    let field_type = field.field_type.as_str();
    let required = i64::from(field.required);
    sqlx::query!(
        r#"
        INSERT INTO fields (id, collection_id, name, key, type, required, position)
        VALUES (?, ?, ?, ?, ?, ?, ?)
        "#,
        field.id,
        field.collection_id,
        field.name,
        field.key,
        field_type,
        required,
        field.position
    )
    .execute(pool)
    .await?;
    Ok(field)
}

pub async fn get_field(pool: &SqlitePool, id: &str) -> Result<Option<Field>, DbError> {
    let row = sqlx::query_as!(
        FieldRow,
        r#"
        SELECT id AS "id!", collection_id AS "collection_id!", name AS "name!", key AS "key!",
               type AS "field_type!", required AS "required!", position AS "position!"
        FROM fields
        WHERE id = ?
        "#,
        id
    )
    .fetch_optional(pool)
    .await?;
    row.map(to_field).transpose()
}

pub async fn list_fields(pool: &SqlitePool, collection_id: &str) -> Result<Vec<Field>, DbError> {
    let mut conn = pool.acquire().await?;
    list_fields_on(&mut conn, collection_id).await
}

pub(crate) async fn list_fields_on(
    conn: &mut SqliteConnection,
    collection_id: &str,
) -> Result<Vec<Field>, DbError> {
    let rows = sqlx::query_as!(
        FieldRow,
        r#"
        SELECT id AS "id!", collection_id AS "collection_id!", name AS "name!", key AS "key!",
               type AS "field_type!", required AS "required!", position AS "position!"
        FROM fields
        WHERE collection_id = ?
        ORDER BY position ASC, id ASC
        "#,
        collection_id
    )
    .fetch_all(&mut *conn)
    .await?;
    rows.into_iter().map(to_field).collect()
}

async fn item_count_on(conn: &mut SqliteConnection, collection_id: &str) -> Result<i64, DbError> {
    let row = sqlx::query!(
        r#"SELECT COUNT(*) AS "count!" FROM items WHERE collection_id = ?"#,
        collection_id
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok(row.count)
}

pub async fn update_field(pool: &SqlitePool, field: &Field) -> Result<Field, DbError> {
    field.validate()?;
    let mut conn = begin_immediate(pool).await?;
    let result = update_field_in(&mut conn, field).await;
    if result.is_ok() {
        commit(&mut conn).await?;
    } else {
        rollback(&mut conn).await;
    }
    result
}

async fn update_field_in(conn: &mut SqliteConnection, field: &Field) -> Result<Field, DbError> {
    let stored = get_field_on(conn, &field.id)
        .await?
        .ok_or(DbError::NotFound)?;
    let count = item_count_on(conn, &stored.collection_id).await?;
    if (stored.field_type != field.field_type || stored.key != field.key) && count > 0 {
        return Err(DbError::SchemaInUse);
    }
    if field.required && count > 0 {
        let mut fields = list_fields_on(conn, &stored.collection_id).await?;
        for f in &mut fields {
            if f.id == field.id {
                *f = field.clone();
            }
        }
        let rows = sqlx::query!(
            r#"SELECT data_json AS "data_json!" FROM items WHERE collection_id = ?"#,
            stored.collection_id
        )
        .fetch_all(&mut *conn)
        .await?;
        for row in rows {
            let data = parse_object(&row.data_json, "data_json")?;
            validate_item_data(&data, &fields)?;
        }
    }
    let field_type = field.field_type.as_str();
    let required = i64::from(field.required);
    let row = sqlx::query_as!(
        FieldRow,
        r#"
        UPDATE fields
        SET name = ?, key = ?, type = ?, required = ?, position = ?
        WHERE id = ?
        RETURNING id AS "id!", collection_id AS "collection_id!", name AS "name!", key AS "key!",
                  type AS "field_type!", required AS "required!", position AS "position!"
        "#,
        field.name,
        field.key,
        field_type,
        required,
        field.position,
        field.id
    )
    .fetch_optional(&mut *conn)
    .await?;
    to_field(row.ok_or(DbError::NotFound)?)
}

async fn get_field_on(conn: &mut SqliteConnection, id: &str) -> Result<Option<Field>, DbError> {
    let row = sqlx::query_as!(
        FieldRow,
        r#"
        SELECT id AS "id!", collection_id AS "collection_id!", name AS "name!", key AS "key!",
               type AS "field_type!", required AS "required!", position AS "position!"
        FROM fields
        WHERE id = ?
        "#,
        id
    )
    .fetch_optional(&mut *conn)
    .await?;
    row.map(to_field).transpose()
}

pub async fn delete_field(pool: &SqlitePool, id: &str) -> Result<(), DbError> {
    let mut conn = begin_immediate(pool).await?;
    let result = delete_field_in(&mut conn, id).await;
    if result.is_ok() {
        commit(&mut conn).await?;
    } else {
        rollback(&mut conn).await;
    }
    result
}

async fn delete_field_in(conn: &mut SqliteConnection, id: &str) -> Result<(), DbError> {
    let stored = get_field_on(conn, id).await?.ok_or(DbError::NotFound)?;
    let rows = sqlx::query!(
        r#"
        SELECT id AS "id!", data_json AS "data_json!"
        FROM items
        WHERE collection_id = ?
        "#,
        stored.collection_id
    )
    .fetch_all(&mut *conn)
    .await?;
    for row in rows {
        let mut data = parse_object(&row.data_json, "data_json")?;
        if data.remove(&stored.key).is_some() {
            let data_json = serde_json::to_string(&data)?;
            sqlx::query!(
                r#"UPDATE items SET data_json = ? WHERE id = ?"#,
                data_json,
                row.id
            )
            .execute(&mut *conn)
            .await?;
        }
    }
    let res = sqlx::query!("DELETE FROM fields WHERE id = ?", id)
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
    use crate::sites;
    use crate::test_pool;
    use gesso_core::content::{new_id, Site};
    use serde_json::Map;

    async fn seed_site(pool: &SqlitePool) -> Site {
        sites::create(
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
        .unwrap()
    }

    fn sample_collection(site_id: String) -> Collection {
        Collection {
            id: new_id(),
            site_id,
            name: "Posts".into(),
            slug: "posts".into(),
        }
    }

    fn sample_field(collection_id: String, key: &str, position: i64) -> Field {
        Field {
            id: new_id(),
            collection_id,
            name: key.into(),
            key: key.into(),
            field_type: FieldType::Text,
            required: true,
            position,
        }
    }

    #[tokio::test]
    async fn collection_and_field_crud() {
        let pool = test_pool().await;
        let site = seed_site(&pool).await;
        let created = create(&pool, sample_collection(site.id.clone()))
            .await
            .unwrap();
        assert_eq!(
            get(&pool, &created.id).await.unwrap().unwrap().slug,
            "posts"
        );

        let mut renamed = created.clone();
        renamed.name = "Blog".into();
        assert_eq!(update(&pool, &renamed).await.unwrap().name, "Blog");

        let title = create_field(&pool, sample_field(created.id.clone(), "title", 0))
            .await
            .unwrap();
        let body = create_field(&pool, sample_field(created.id.clone(), "body", 1))
            .await
            .unwrap();
        let fields = list_fields(&pool, &created.id).await.unwrap();
        assert_eq!(fields.len(), 2);
        assert_eq!(fields[0].key, "title");
        assert_eq!(fields[1].key, "body");

        let mut body = body;
        body.required = false;
        body.field_type = FieldType::RichText;
        let saved = update_field(&pool, &body).await.unwrap();
        assert!(!saved.required);
        assert_eq!(saved.field_type, FieldType::RichText);

        delete_field(&pool, &title.id).await.unwrap();
        assert_eq!(list_fields(&pool, &created.id).await.unwrap().len(), 1);

        assert_eq!(list(&pool, &site.id).await.unwrap().len(), 1);
        delete(&pool, &created.id).await.unwrap();
        assert!(get(&pool, &created.id).await.unwrap().is_none());
        assert!(get_field(&pool, &body.id).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn collection_rejects_bad_slug() {
        let pool = test_pool().await;
        let site = seed_site(&pool).await;
        let mut c = sample_collection(site.id);
        c.slug = "Posts".into();
        assert!(create(&pool, c).await.is_err());
    }

    #[tokio::test]
    async fn field_type_change_rejected_when_items_exist() {
        let pool = test_pool().await;
        let site = seed_site(&pool).await;
        let collection = create(&pool, sample_collection(site.id)).await.unwrap();
        let mut field = create_field(&pool, sample_field(collection.id.clone(), "title", 0))
            .await
            .unwrap();
        let mut data = Map::new();
        data.insert("title".into(), serde_json::json!("Hi"));
        crate::items::create(
            &pool,
            gesso_core::content::Item {
                id: new_id(),
                collection_id: collection.id,
                slug: "hello".into(),
                data,
                status: gesso_core::content::ItemStatus::Draft,
                updated_at: 0,
            },
        )
        .await
        .unwrap();
        field.field_type = FieldType::Number;
        assert!(matches!(
            update_field(&pool, &field).await,
            Err(DbError::SchemaInUse)
        ));
    }

    #[tokio::test]
    async fn delete_field_strips_item_data() {
        let pool = test_pool().await;
        let site = seed_site(&pool).await;
        let collection = create(&pool, sample_collection(site.id)).await.unwrap();
        let title = create_field(&pool, sample_field(collection.id.clone(), "title", 0))
            .await
            .unwrap();
        let extra = create_field(&pool, sample_field(collection.id.clone(), "extra", 1))
            .await
            .unwrap();
        let mut extra = extra;
        extra.required = false;
        update_field(&pool, &extra).await.unwrap();
        let mut data = Map::new();
        data.insert("title".into(), serde_json::json!("Hi"));
        data.insert("extra".into(), serde_json::json!("x"));
        let item = crate::items::create(
            &pool,
            gesso_core::content::Item {
                id: new_id(),
                collection_id: collection.id,
                slug: "hello".into(),
                data,
                status: gesso_core::content::ItemStatus::Draft,
                updated_at: 0,
            },
        )
        .await
        .unwrap();
        delete_field(&pool, &extra.id).await.unwrap();
        let got = crate::items::get(&pool, &item.id).await.unwrap().unwrap();
        assert!(got.data.get("extra").is_none());
        assert_eq!(got.data.get("title").unwrap(), "Hi");
        let _ = title;
    }
}
