//! What changed of the published items and pages, see migration 0137.
//!
//! Something that was made of them is kept with the [`Seen`] from before it was
//! made. It says later what to look at again, and whether this is still the
//! same database.

use crate::DbError;
use sqlx::{FromRow, SqliteConnection, SqliteExecutor};

/// The last row of the log that somebody knew.
#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct Seen {
    pub seq: i64,
    pub mark: String,
}

impl Seen {
    /// As one word.
    #[must_use]
    pub fn text(&self) -> String {
        format!("{}-{}", self.seq, self.mark)
    }

    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let (seq, mark) = text.trim().split_once('-')?;
        Some(Self {
            seq: seq.parse().ok()?,
            mark: mark.to_owned(),
        })
    }
}

/// The newest row.
pub async fn last(db: impl SqliteExecutor<'_>) -> Result<Seen, DbError> {
    let last = sqlx::query_as("SELECT seq, mark FROM live_log ORDER BY seq DESC LIMIT 1");
    Ok(last.fetch_one(db).await?)
}

/// Whether the database still knows this row, so that it is the one from then
/// and says all that changed since.
pub async fn knows(db: impl SqliteExecutor<'_>, seen: &Seen) -> Result<bool, DbError> {
    let known = "SELECT EXISTS (SELECT 1 FROM live_log WHERE seq = ? AND mark = ?)";
    let known = sqlx::query_scalar(known).bind(seen.seq).bind(&seen.mark);
    Ok(known.fetch_one(db).await?)
}

/// A row behind the one that somebody knew.
#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct Change {
    /// `item`, `page` or `all`.
    pub kind: String,
    pub id: String,
    /// The date by which lists had the item. `None` when it was not online.
    pub was: Option<i64>,
}

/// What changed since `seen`, the oldest first, or `None` when the log does not
/// say all of it.
pub async fn since(
    conn: &mut SqliteConnection,
    seen: &Seen,
) -> Result<Option<Vec<Change>>, DbError> {
    if !knows(&mut *conn, seen).await? {
        return Ok(None);
    }
    let new = sqlx::query_as("SELECT kind, id, was FROM live_log WHERE seq > ? ORDER BY seq");
    let new: Vec<Change> = new.bind(seen.seq).fetch_all(conn).await?;
    let all = new.iter().any(|change| change.kind == "all");
    Ok((!all).then_some(new))
}

/// Whoever goes by the log looks at everything the next time. For a change that
/// the database does not see.
pub async fn look_at_all(db: impl SqliteExecutor<'_>) -> Result<(), DbError> {
    sqlx::query("INSERT INTO live_log (kind) VALUES ('all')")
        .execute(db)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_row_is_known_until_everything_changed() {
        let pool = crate::test_pool().await;
        let first = last(&pool).await.unwrap();
        assert_eq!(Seen::parse(&first.text()), Some(first.clone()));
        assert!(knows(&pool, &first).await.unwrap());
        let other = Seen {
            mark: "of another database".into(),
            ..first.clone()
        };
        assert!(!knows(&pool, &other).await.unwrap());

        let log = |id: usize| {
            sqlx::query("INSERT INTO live_log (kind, id) VALUES ('item', ?)").bind(id.to_string())
        };
        log(0).execute(&pool).await.unwrap();
        assert!(knows(&pool, &first).await.unwrap());
        let mut conn = pool.acquire().await.unwrap();
        let new = since(&mut conn, &first).await.unwrap().unwrap();
        assert_eq!((new.len(), &*new[0].kind, &*new[0].id), (1, "item", "0"));
        assert_eq!(since(&mut conn, &other).await.unwrap(), None);
        drop(conn);
        for id in 1..501 {
            log(id).execute(&pool).await.unwrap();
        }
        let rows = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM live_log");
        assert_eq!(rows.fetch_one(&pool).await.unwrap(), 500);
        assert!(!knows(&pool, &first).await.unwrap());

        let before = last(&pool).await.unwrap();
        look_at_all(&pool).await.unwrap();
        let rows = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM live_log");
        assert_eq!(rows.fetch_one(&pool).await.unwrap(), 1);
        assert!(!knows(&pool, &before).await.unwrap());
    }
}
