//! Saved views of a collection's items: a search, filters, a sort and the
//! columns, under a name.

use crate::{now_ms, DbError};
use gesso_core::content::new_id;
use serde_json::{Map, Value};
use sqlx::SqliteConnection;

/// Views of one collection that one person can have, and that can be shared.
pub const MAX_VIEWS: i64 = 50;

#[derive(Debug, Clone, PartialEq)]
pub struct View {
    pub id: String,
    pub collection_id: String,
    /// `None` once the account is gone. Only shared views outlive it.
    pub owner: Option<String>,
    pub shared: bool,
    pub name: String,
    pub query: Map<String, Value>,
}

#[derive(sqlx::FromRow)]
struct Row {
    id: String,
    collection_id: String,
    owner: Option<String>,
    shared: bool,
    name: String,
    query_json: String,
}

impl TryFrom<Row> for View {
    type Error = DbError;

    fn try_from(row: Row) -> Result<Self, DbError> {
        Ok(Self {
            query: serde_json::from_str(&row.query_json)?,
            id: row.id,
            collection_id: row.collection_id,
            owner: row.owner,
            shared: row.shared,
            name: row.name,
        })
    }
}

const COLUMNS: &str = "SELECT id, collection_id, owner, shared, name, query_json FROM saved_views";

/// The shared views of a collection and those of `user`, oldest first.
pub async fn list_in(
    conn: &mut SqliteConnection,
    collection_id: &str,
    user: &str,
) -> Result<Vec<View>, DbError> {
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{COLUMNS} WHERE collection_id = ? AND (shared = 1 OR owner = ?) ORDER BY created_at, rowid"
    )))
    .bind(collection_id)
    .bind(user)
    .fetch_all(conn)
    .await?;
    rows.into_iter().map(View::try_from).collect()
}

pub async fn get_in(conn: &mut SqliteConnection, id: &str) -> Result<Option<View>, DbError> {
    let row: Option<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!("{COLUMNS} WHERE id = ?")))
        .bind(id)
        .fetch_optional(conn)
        .await?;
    row.map(View::try_from).transpose()
}

pub async fn create_in(conn: &mut SqliteConnection, view: View) -> Result<View, DbError> {
    check_room(conn, &view).await?;
    let view = View {
        id: new_id(),
        ..view
    };
    sqlx::query(
        "INSERT INTO saved_views (id, collection_id, owner, shared, name, query_json, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&view.id)
    .bind(&view.collection_id)
    .bind(&view.owner)
    .bind(view.shared)
    .bind(&view.name)
    .bind(serde_json::to_string(&view.query)?)
    .bind(now_ms())
    .execute(conn)
    .await?;
    Ok(view)
}

pub async fn update_in(conn: &mut SqliteConnection, view: &View) -> Result<(), DbError> {
    let done = sqlx::query(
        "UPDATE saved_views SET owner = ?, shared = ?, name = ?, query_json = ? WHERE id = ?",
    )
    .bind(&view.owner)
    .bind(view.shared)
    .bind(&view.name)
    .bind(serde_json::to_string(&view.query)?)
    .bind(&view.id)
    .execute(conn)
    .await?;
    match done.rows_affected() {
        0 => Err(DbError::NotFound),
        _ => Ok(()),
    }
}

pub async fn delete_in(conn: &mut SqliteConnection, id: &str) -> Result<(), DbError> {
    let done = sqlx::query("DELETE FROM saved_views WHERE id = ?")
        .bind(id)
        .execute(conn)
        .await?;
    match done.rows_affected() {
        0 => Err(DbError::NotFound),
        _ => Ok(()),
    }
}

async fn check_room(conn: &mut SqliteConnection, view: &View) -> Result<(), DbError> {
    let taken: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM saved_views WHERE collection_id = ?1 AND shared = ?2
         AND (?2 OR owner = ?3)",
    )
    .bind(&view.collection_id)
    .bind(view.shared)
    .bind(&view.owner)
    .fetch_one(conn)
    .await?;
    if taken >= MAX_VIEWS {
        return Err(DbError::Refused {
            field: "name",
            message: format!("A collection has room for {MAX_VIEWS} views. Delete one first."),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::items::tests::{field, posts};
    use gesso_core::content::FieldType;
    use serde_json::json;

    #[tokio::test]
    async fn a_view_belongs_to_its_maker_until_it_is_shared() {
        let posts = posts(vec![field("title", FieldType::Text, json!({}))]).await;
        let mut conn = posts.pool.acquire().await.unwrap();
        for id in ["ann", "bob"] {
            sqlx::query(
                "INSERT INTO users (id, name, role, created_at) VALUES (?1, ?1, 'editor', 0)",
            )
            .bind(id)
            .execute(&mut *conn)
            .await
            .unwrap();
        }
        let of = &posts.collection.id;
        let view = |name: &str, shared| View {
            id: String::new(),
            collection_id: of.clone(),
            owner: Some("ann".into()),
            shared,
            name: name.into(),
            query: Map::from_iter([("state".to_owned(), json!("draft"))]),
        };
        let mine = create_in(&mut conn, view("Mine", false)).await.unwrap();
        let ours = create_in(&mut conn, view("Ours", true)).await.unwrap();
        assert_eq!(get_in(&mut conn, &mine.id).await.unwrap().unwrap(), mine);
        let seen = |views: Vec<View>| views.into_iter().map(|v| v.name).collect::<Vec<_>>();
        assert_eq!(
            seen(list_in(&mut conn, of, "ann").await.unwrap()),
            ["Mine", "Ours"]
        );
        assert_eq!(seen(list_in(&mut conn, of, "bob").await.unwrap()), ["Ours"]);

        let renamed = View {
            name: "Drafts".into(),
            ..ours
        };
        update_in(&mut conn, &renamed).await.unwrap();
        // The shared one stays when its maker goes.
        sqlx::query("DELETE FROM users WHERE id = 'ann'")
            .execute(&mut *conn)
            .await
            .unwrap();
        assert_eq!(get_in(&mut conn, &mine.id).await.unwrap(), None);
        let left = list_in(&mut conn, of, "bob").await.unwrap();
        assert_eq!((left[0].name.as_str(), &left[0].owner), ("Drafts", &None));
        delete_in(&mut conn, &left[0].id).await.unwrap();
        assert!(delete_in(&mut conn, &left[0].id).await.is_err());
    }

    #[tokio::test]
    async fn a_collection_holds_a_limited_number_of_views() {
        let posts = posts(vec![field("title", FieldType::Text, json!({}))]).await;
        let mut conn = posts.pool.acquire().await.unwrap();
        let view = View {
            id: String::new(),
            collection_id: posts.collection.id.clone(),
            owner: None,
            shared: true,
            name: "All".into(),
            query: Map::new(),
        };
        for _ in 0..MAX_VIEWS {
            create_in(&mut conn, view.clone()).await.unwrap();
        }
        assert!(create_in(&mut conn, view).await.is_err());
    }
}
