//! Small facts about this database that are not content, in the `meta` table.

use crate::DbError;
use sqlx::{Executor, Sqlite, SqliteExecutor, SqlitePool};

pub async fn get(exec: impl SqliteExecutor<'_>, key: &str) -> Result<Option<String>, DbError> {
    Ok(
        sqlx::query_scalar!("SELECT value FROM meta WHERE key = ?", key)
            .fetch_optional(exec)
            .await?,
    )
}

/// Store `value`, or forget the key when it is `None`.
pub async fn set<'e, E>(exec: E, key: &str, value: Option<&str>) -> Result<(), DbError>
where
    E: Executor<'e, Database = Sqlite>,
{
    match value {
        Some(value) => {
            sqlx::query!(
                "INSERT INTO meta (key, value) VALUES (?, ?)
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                key,
                value
            )
            .execute(exec)
            .await?
        }
        None => {
            sqlx::query!("DELETE FROM meta WHERE key = ?", key)
                .execute(exec)
                .await?
        }
    };
    Ok(())
}

/// When a draft was last written, as the clock said then, of those not later than
/// `until`.
pub async fn newest_entry(pool: &SqlitePool, until: i64) -> Result<Option<i64>, DbError> {
    // Both have an index on it.
    let sql = "SELECT max(at) FROM (SELECT max(updated_at) AS at FROM pages WHERE updated_at <= ?1
               UNION ALL SELECT max(updated_at) FROM items WHERE updated_at <= ?1)";
    Ok(sqlx::query_scalar(sql).bind(until).fetch_one(pool).await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn values_are_replaced_and_removed() {
        let pool = crate::test_pool().await;
        assert_eq!(get(&pool, "k").await.unwrap(), None);
        set(&pool, "k", Some("1")).await.unwrap();
        set(&pool, "k", Some("2")).await.unwrap();
        assert_eq!(get(&pool, "k").await.unwrap().as_deref(), Some("2"));
        set(&pool, "k", None).await.unwrap();
        assert_eq!(get(&pool, "k").await.unwrap(), None);
    }
}
