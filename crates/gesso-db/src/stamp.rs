//! Whether anything that the public API says was changed since somebody last
//! looked.
//!
//! SQLite tells a connection when another one has stored something, whichever
//! program that one belongs to. A connection that never writes hears of every
//! change. Asking it takes a few hundredths of a millisecond, however large the
//! site is. Only when something was stored, the database is asked whether it was
//! more than drafts, visits and the like: triggers write that down together with
//! the change, see [`crate::live_log`] and migration 0145.
//!
//! So an answer can be kept beside the [`Stamp`] from before the work, and is
//! right for as long as that is the one of now. A new thing that answers go by
//! needs a trigger. A test in `api_rest` changes every column there is and finds
//! what has none.

use crate::DbError;
use sqlx::{ConnectOptions, Connection, SqliteConnection, SqlitePool};
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::sync::Arc;
use tokio::sync::{Mutex, OwnedMutexGuard};

/// What the public API says at one moment. Two that are equal have no change of
/// that between them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp(u64);

/// The highest number that the log ever gave, which stays when rows are deleted,
/// the mark of its last row, and the mark beside the log. The marks are random, so
/// a database from a backup does not get to the same ones in another way. Without
/// any row this is an error, and nothing is kept.
const PUBLIC: &str = "SELECT (SELECT seq FROM sqlite_sequence WHERE name = 'live_log'),
        mark, (SELECT mark FROM api_changes)
 FROM live_log ORDER BY seq DESC LIMIT 1";

/// What a stamp goes by, as `conn` sees it.
pub async fn public(conn: &mut SqliteConnection) -> Result<(i64, String, String), DbError> {
    Ok(sqlx::query_as(PUBLIC).fetch_one(conn).await?)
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
    /// What `conn` heard last. SQLite counts for each connection anew.
    version: Option<i64>,
    /// See [`PUBLIC`].
    public: Option<(i64, String, String)>,
    /// Number of the look that found `stamp`.
    look: u64,
    /// Each one is given once.
    given: u64,
    stamp: Option<Stamp>,
}

impl Stamps {
    /// The stamp of now: every change that was stored before this was called has
    /// made it another one. Those who ask at the same time share one look. `None` for a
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
            // Nobody listened, so nothing from before counts.
            (last.version, last.public) = (None, None);
            pool.connect_options().connect().await?
        }
    };
    // This comes first. What is stored between the two questions is in the second
    // answer already, and the next look asks again.
    let version = sqlx::query_scalar("PRAGMA data_version")
        .fetch_one(&mut conn)
        .await?;
    if last.version != Some(version) {
        let public = Some(public(&mut conn).await?);
        if last.public != public {
            last.given += 1;
            last.public = public;
        }
        last.version = Some(version);
    }
    let stamp = Stamp(last.given);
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
        crate::open::migrate(&pool).await.unwrap();
        sqlx::query("CREATE TABLE t (n INTEGER)")
            .execute(&pool)
            .await
            .unwrap();
        (dir, pool)
    }

    /// Something that visitors get.
    fn change(n: i64) -> sqlx::query::Query<'static, sqlx::Sqlite, sqlx::sqlite::SqliteArguments> {
        sqlx::query("INSERT INTO live_log (kind, id) VALUES ('item', ?)").bind(n)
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

        // A draft, a visit.
        let draft = "INSERT INTO t VALUES (1)";
        sqlx::query(draft).execute(&pool).await.unwrap();
        assert_eq!(now().await, first, "nobody else sees that");

        change(1).execute(&pool).await.unwrap();
        let second = now().await;
        assert_ne!(second, first);

        let mut tx = begin_immediate(&pool).await.unwrap();
        change(2).execute(&mut *tx).await.unwrap();
        assert_eq!(now().await, second, "not stored yet");
        tx.commit().await.unwrap();
        let third = now().await;
        assert_ne!(third, second);
        let mut tx = begin_immediate(&pool).await.unwrap();
        change(3).execute(&mut *tx).await.unwrap();
        tx.rollback().await.unwrap();
        assert_eq!(now().await, third, "never stored");

        // Another program.
        let mut other = pool.connect_options().connect().await.unwrap();
        change(4).execute(&mut other).await.unwrap();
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
            change(n).execute(&pool).await.unwrap();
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

    /// Rows of the log go, and a database can be put back to what it was and then
    /// changed in another way. Neither leads to a stamp from before.
    #[tokio::test]
    async fn no_stamp_comes_again() {
        let (dir, pool) = on_disk("stamp-again").await;
        let stamps = Stamps::default();
        let now = || async { stamps.now(&pool).await.unwrap().unwrap() };
        let run = |sql: String| {
            let pool = pool.clone();
            async move {
                let mut conn = pool.acquire().await.unwrap();
                let sql = sqlx::raw_sql(sqlx::AssertSqlSafe(sql));
                sql.execute(&mut *conn).await.unwrap();
            }
        };
        let site = |id: &str| {
            format!(
                "INSERT INTO sites (id, name, domain, created_at) VALUES ('{id}', 'S', '{id}', 0)"
            )
        };
        let mut all = vec![now().await];
        let copy = dir.join("copy.db").display().to_string();
        run(format!("VACUUM INTO '{copy}'")).await;
        run(site("one")).await;
        all.push(now().await);
        // As it was in the copy, and then another change of the same kind before
        // anybody looks.
        run(format!(
            "ATTACH '{copy}' AS old;
             DELETE FROM sites;
             DELETE FROM api_changes;
             INSERT INTO api_changes SELECT * FROM old.api_changes;
             DETACH old"
        ))
        .await;
        run(site("two")).await;
        all.push(now().await);

        // The whole log as it was in the copy, with its count, and then as many
        // changes as before. Only the marks tell the two apart.
        run(format!(
            "ATTACH '{copy}' AS old;
             DELETE FROM api_changes;
             INSERT INTO api_changes SELECT * FROM old.api_changes;
             DELETE FROM live_log;
             INSERT INTO live_log SELECT * FROM old.live_log;
             UPDATE sqlite_sequence SET seq = (SELECT max(seq) FROM live_log) WHERE name = 'live_log';
             DETACH old"
        ))
        .await;
        let count = |n: i64| {
            let pool = pool.clone();
            async move {
                let sql = "SELECT max(seq) = ? FROM live_log";
                let same = sqlx::query_scalar::<_, bool>(sql).bind(n);
                assert!(same.fetch_one(&pool).await.unwrap());
            }
        };
        let back = "SELECT max(seq) FROM live_log";
        let back: i64 = sqlx::query_scalar(back).fetch_one(&pool).await.unwrap();
        change(1).execute(&pool).await.unwrap();
        count(back + 1).await;
        all.push(now().await);
        run(format!(
            "DELETE FROM live_log WHERE seq > {back};
             UPDATE sqlite_sequence SET seq = {back} WHERE name = 'live_log'"
        ))
        .await;
        change(1).execute(&pool).await.unwrap();
        count(back + 1).await;
        all.push(now().await);

        change(1).execute(&pool).await.unwrap();
        // The last row is the one that was known again.
        run("DELETE FROM live_log WHERE seq = (SELECT max(seq) FROM live_log)".into()).await;
        all.push(now().await);
        for n in 0..600 {
            change(n).execute(&pool).await.unwrap();
        }
        all.push(now().await);
        run("INSERT INTO live_log (kind) VALUES ('all')".into()).await;
        all.push(now().await);
        for (n, stamp) in all.iter().enumerate() {
            assert!(!all[..n].contains(stamp), "{n}: {all:?}");
        }
        // Without a last row nobody can tell.
        run("DELETE FROM live_log".into()).await;
        assert!(stamps.now(&pool).await.is_err());
        change(1).execute(&pool).await.unwrap();
        assert!(!all.contains(&now().await));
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
