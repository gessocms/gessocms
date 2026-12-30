//! Whether anything was stored since somebody last looked.
//!
//! SQLite tells a connection when another one has stored something, whichever
//! program that one belongs to. A connection that never writes hears of every
//! change. Asking it takes a few hundredths of a millisecond, however large the
//! site is. So what was worked out from the database can be kept beside the
//! [`Stamp`] from before the work, and is right for as long as that is the one
//! of now.

use crate::DbError;
use sqlx::{ConnectOptions, Connection, SqliteConnection, SqlitePool};
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::sync::Arc;
use tokio::sync::{Mutex, OwnedMutexGuard};

/// The state of the database at one moment. Two that are equal have nothing
/// stored between them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    /// SQLite counts for each connection anew.
    opened: u32,
    version: i64,
}

#[derive(Default)]
pub struct Stamps {
    /// How many looks have begun.
    begun: AtomicU64,
    last: Arc<Mutex<Last>>,
}

#[derive(Default)]
struct Last {
    conn: Option<SqliteConnection>,
    opened: u32,
    /// Number of the look that found `stamp`.
    look: u64,
    stamp: Option<Stamp>,
}

impl Stamps {
    /// The stamp of now: everything that was stored before this was called has
    /// changed it. Those who ask at the same time share one look. `None` for a
    /// database in memory, which only one connection can see.
    pub async fn now(&self, pool: &SqlitePool) -> Result<Option<Stamp>, DbError> {
        if pool.options().get_max_connections() == 1 {
            return Ok(None);
        }
        let asked = self.begun.load(SeqCst);
        let last = Arc::clone(&self.last).lock_owned().await;
        // One that began after we asked is as good as our own.
        if last.look > asked {
            return Ok(last.stamp);
        }
        let look = self.begun.fetch_add(1, SeqCst) + 1;
        // Whoever asks can leave at any moment. If the connection went with
        // them, no stamp from before would be equal to a later one. So the look
        // goes on without them.
        let looked = tokio::spawn(once(last, look, pool.clone())).await;
        Ok(Some(looked.map_err(|_| sqlx::Error::WorkerCrashed)??))
    }

    /// Close the connection until somebody asks again. No stamp from before is
    /// equal to one from after. When the pool is closed too, it stays closed.
    pub async fn rest(&self) {
        let conn = self.last.lock().await.conn.take();
        if let Some(conn) = conn {
            let _ = conn.close().await;
        }
    }
}

/// Ask the connection, or a new one when there is none. After an error there is
/// none.
async fn once(
    mut last: OwnedMutexGuard<Last>,
    look: u64,
    pool: SqlitePool,
) -> Result<Stamp, DbError> {
    // Whoever closes the pool wants the file for something else.
    if pool.is_closed() {
        return Err(sqlx::Error::PoolClosed.into());
    }
    let mut conn = match last.conn.take() {
        Some(conn) => conn,
        None => {
            last.opened += 1;
            pool.connect_options().connect().await?
        }
    };
    let version = sqlx::query_scalar("PRAGMA data_version")
        .fetch_one(&mut conn)
        .await?;
    let stamp = Stamp {
        opened: last.opened,
        version,
    };
    last.conn = Some(conn);
    (last.look, last.stamp) = (look, Some(stamp));
    Ok(stamp)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{begin_immediate, Database};

    async fn on_disk(name: &str) -> (std::path::PathBuf, SqlitePool) {
        let dir =
            std::env::temp_dir().join(format!("gesso-{name}-{}", gesso_core::content::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = Database::File(dir.join("gesso.db"));
        let pool = crate::open::open(&file, true).await.unwrap();
        sqlx::query("CREATE TABLE t (n INTEGER)")
            .execute(&pool)
            .await
            .unwrap();
        (dir, pool)
    }

    #[tokio::test]
    async fn every_change_and_nothing_else_makes_another_stamp() {
        let (dir, pool) = on_disk("stamp").await;
        let stamps = Stamps::default();
        let now = || async { stamps.now(&pool).await.unwrap().unwrap() };
        let first = now().await;
        let read = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM t");
        assert_eq!(read.fetch_one(&pool).await.unwrap(), 0);
        assert_eq!(now().await, first);

        let write = |n: i64| sqlx::query("INSERT INTO t VALUES (?)").bind(n);
        write(1).execute(&pool).await.unwrap();
        let second = now().await;
        assert_ne!(second, first);

        let mut tx = begin_immediate(&pool).await.unwrap();
        write(2).execute(&mut *tx).await.unwrap();
        assert_eq!(now().await, second, "not stored yet");
        tx.commit().await.unwrap();
        let third = now().await;
        assert_ne!(third, second);
        let mut tx = begin_immediate(&pool).await.unwrap();
        write(3).execute(&mut *tx).await.unwrap();
        tx.rollback().await.unwrap();
        assert_eq!(now().await, third, "never stored");

        // Another program.
        let mut other = pool.connect_options().connect().await.unwrap();
        write(4).execute(&mut other).await.unwrap();
        let fourth = now().await;
        assert_ne!(fourth, third);
        other.close().await.unwrap();

        stamps.rest().await;
        assert_ne!(now().await, fourth, "nobody listened meanwhile");
        // Closed for good, also when somebody still asks.
        pool.close().await;
        stamps.rest().await;
        assert!(stamps.now(&pool).await.is_err());
        assert!(!crate::open::in_use(&dir.join("gesso.db")).await);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Whoever asks after something was stored never gets the look of somebody
    /// who asked before.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_shared_look_is_never_an_older_one() {
        let (dir, pool) = on_disk("stamp-shared").await;
        let stamps = Arc::new(Stamps::default());
        let others: Vec<_> = (0..3)
            .map(|_| {
                let (stamps, pool) = (stamps.clone(), pool.clone());
                tokio::spawn(async move {
                    loop {
                        stamps.now(&pool).await.unwrap();
                    }
                })
            })
            .collect();
        let mut before = stamps.now(&pool).await.unwrap();
        for n in 0..300 {
            let write = sqlx::query("INSERT INTO t VALUES (?)").bind(n);
            write.execute(&pool).await.unwrap();
            let now = stamps.now(&pool).await.unwrap();
            assert_ne!(now, before);
            before = now;
        }
        for other in others {
            other.abort();
            let _ = other.await;
        }
        pool.close().await;
        // Windows removes no file that is open.
        stamps.rest().await;
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Nothing is stored when somebody who asks leaves, wherever that was.
    #[tokio::test]
    async fn whoever_leaves_changes_nothing() {
        let (dir, pool) = on_disk("stamp-left").await;
        let stamps = Stamps::default();
        let first = stamps.now(&pool).await.unwrap();
        let mut left = 0;
        for polls in (0..12).cycle().take(120) {
            let mut asks = Box::pin(stamps.now(&pool));
            let mut done = false;
            for poll in 0..polls {
                if poll > 0 {
                    tokio::task::yield_now().await;
                }
                tokio::select! {
                    biased;
                    _ = &mut asks => { done = true; break }
                    () = std::future::ready(()) => {}
                }
            }
            left += usize::from(!done);
            drop(asks);
            assert_eq!(stamps.now(&pool).await.unwrap(), first, "{polls}");
        }
        // Before and right after the look begins. How many leave later depends on
        // how fast the disk is.
        assert!(left >= 20, "{left}");
        pool.close().await;
        stamps.rest().await;
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn a_database_in_memory_has_none() {
        let pool = crate::test_pool().await;
        assert_eq!(Stamps::default().now(&pool).await.unwrap(), None);
    }
}
