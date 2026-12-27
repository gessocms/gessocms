//! Ending a query when whoever asked for it has left.
//!
//! SQLite works in a thread of its own. When a request times out, its future
//! is dropped, but the statement would go on to its end and keep one of the few
//! connections until then.

use crate::DbError;
use sqlx::pool::PoolConnectionMetadata;
use sqlx::SqliteConnection;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

/// Steps of SQLite between two looks at the flag, a fraction of a millisecond.
const STEPS: i32 = 10_000;

/// How many connections of this process have a flag. Mostly none, and then there
/// is nothing to clear.
static FLAGS: AtomicUsize = AtomicUsize::new(0);

/// Counted from before the connection has it until after it has it no more.
struct Flag(Arc<AtomicBool>);

impl Flag {
    fn new(left: &Arc<AtomicBool>) -> Self {
        FLAGS.fetch_add(1, Ordering::Relaxed);
        Self(Arc::clone(left))
    }
}

impl Drop for Flag {
    fn drop(&mut self) {
        FLAGS.fetch_sub(1, Ordering::Relaxed);
    }
}

/// While this is alive the statements on its connection run. Dropping it ends
/// the one at work.
pub(crate) struct Watch(Arc<AtomicBool>);

impl Watch {
    pub(crate) async fn over(conn: &mut SqliteConnection) -> Result<Self, DbError> {
        let left = Arc::new(AtomicBool::new(false));
        let mut handle = conn.lock_handle().await?;
        let flag = Flag::new(&left);
        handle.set_progress_handler(STEPS, move || !flag.0.load(Ordering::Relaxed));
        Ok(Self(left))
    }

    /// Everything was read.
    pub(crate) async fn done(self, conn: &mut SqliteConnection) -> Result<(), DbError> {
        conn.lock_handle().await?.remove_progress_handler();
        Ok(())
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// For a pool, once a connection comes back: the next one to use it must not
/// find a flag that is set. Every query ends here, and to look at the connection
/// its thread has to wake up twice. So nobody looks while no connection has one.
pub(crate) async fn clear(
    conn: &mut SqliteConnection,
    _: PoolConnectionMetadata,
) -> Result<bool, sqlx::Error> {
    if FLAGS.load(Ordering::Relaxed) == 0 {
        return Ok(true);
    }
    conn.lock_handle().await?.remove_progress_handler();
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// Counts for minutes.
    const LONG: &str = "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n)
        SELECT count(*) FROM (SELECT i FROM n LIMIT 10000000000)";

    #[tokio::test]
    async fn a_query_ends_with_the_request_that_asked() {
        // One connection, so the next query has to wait for this one.
        let pool = crate::test_pool().await;
        let asked = async {
            let mut conn = pool.acquire().await.unwrap();
            let watch = Watch::over(&mut conn).await.unwrap();
            let n: i64 = sqlx::query_scalar(LONG)
                .fetch_one(&mut *conn)
                .await
                .unwrap();
            watch.done(&mut conn).await.unwrap();
            n
        };
        let waited = tokio::time::timeout(Duration::from_millis(100), asked).await;
        assert!(waited.is_err());
        let start = Instant::now();
        // It is long enough to notice a flag that was left on the connection.
        let rows: i64 = sqlx::query_scalar(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n)
             SELECT count(*) FROM (SELECT i FROM n LIMIT 200000)",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(rows, 200_000);
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    /// Whoever leaves while a connection is handed out does not break it. A
    /// database in memory would be gone with its only connection.
    #[tokio::test]
    async fn a_connection_outlives_the_one_who_was_waiting_for_it() {
        let pool = crate::test_pool().await;
        for polls in (1..8).cycle().take(200) {
            let mut asked = Box::pin(
                sqlx::query_scalar::<_, i64>("SELECT count(*) FROM pages").fetch_one(&pool),
            );
            for _ in 0..polls {
                tokio::select! {
                    biased;
                    _ = &mut asked => break,
                    () = tokio::task::yield_now() => {}
                }
            }
        }
        let pages = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM pages");
        assert_eq!(pages.fetch_one(&pool).await.unwrap(), 0);
    }
}
