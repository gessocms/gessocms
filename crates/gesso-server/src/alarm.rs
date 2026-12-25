//! Sleeping until something is due.
//!
//! A worker asks the database when the next thing is due and waits here, so that
//! nothing runs while nothing is due. Three things can make that answer wrong:
//!
//! - Something is written that is due sooner. [`gesso_db::wake`] ends the wait.
//! - Another process writes to the database, such as a script.
//! - The clock is set, or the computer sleeps. Times are kept by the clock on the
//!   wall, and a timer of the system does not follow it.
//!
//! For the last two nobody waits longer than [`LOOK`] without asking again. That
//! is once a minute, for all workers at the same moment.

use sqlx::SqlitePool;
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio::sync::Notify;
use tokio::time::Instant;

const LOOK: Duration = Duration::from_secs(60);
/// Between two tries at something that is due and did not get done.
const AGAIN: Duration = Duration::from_secs(1);

pub(crate) struct Alarm {
    signal: Arc<Notify>,
    look: Duration,
}

impl Alarm {
    /// For what is written in these tables.
    pub(crate) fn new(pool: &SqlitePool, tables: &'static [&'static str]) -> Self {
        Self {
            signal: gesso_db::wake::on(pool, tables),
            look: LOOK,
        }
    }

    /// Wait until `due`, in milliseconds of Unix time, or until it is worth
    /// asking again what is due.
    pub(crate) async fn wait(&self, due: Option<i64>) {
        let long = nap(gesso_db::now_ms(), due, awake(), self.look);
        tokio::select! {
            () = self.signal.notified() => {}
            () = tokio::time::sleep(long) => {}
        }
    }

    /// Look more often than once a minute.
    #[cfg(test)]
    pub(crate) fn looking_every(self, look: Duration) -> Self {
        Self { look, ..self }
    }

    /// After something went wrong, whatever is written meanwhile.
    pub(crate) async fn rest(&self) {
        tokio::time::sleep(AGAIN * 5).await;
    }
}

/// How long this process has run. All workers look at full minutes of it.
fn awake() -> Duration {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed()
}

/// Until the next full `look` that this process has run. Everybody who waits
/// for one wakes at the same moment.
pub(crate) fn until_next(look: Duration) -> Duration {
    rest_of(awake(), look)
}

fn rest_of(awake: Duration, look: Duration) -> Duration {
    look - Duration::from_nanos((awake.as_nanos() % look.as_nanos()) as u64)
}

fn nap(now: i64, due: Option<i64>, awake: Duration, look: Duration) -> Duration {
    let to_look = rest_of(awake, look);
    let to_due = due.map(|due| match u64::try_from(due.saturating_sub(now)) {
        Ok(ms) if ms > 0 => Duration::from_millis(ms),
        _ => AGAIN,
    });
    to_due.map_or(to_look, |due| due.min(to_look))
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn a_nap_ends_when_something_is_due_and_at_full_minutes() {
        let at = |due, awake| nap(1_000_000, due, awake, LOOK);
        assert_eq!(at(None, ms(0)), LOOK);
        assert_eq!(at(None, ms(125_000)), ms(55_000));
        assert_eq!(at(Some(1_000_007), ms(0)), ms(7));
        assert_eq!(at(Some(9_000_000), ms(1_000)), ms(59_000));
        assert_eq!(at(Some(i64::MAX), ms(0)), LOOK);
        // What stays due although it was tried does not keep the server busy.
        for due in [1_000_000, 0, i64::MIN] {
            assert_eq!(at(Some(due), ms(0)), AGAIN);
        }
    }

    /// Whether the wait ends within 0.4 seconds.
    async fn soon(wait: impl std::future::Future<Output = ()>) -> bool {
        tokio::time::timeout(ms(400), wait).await.is_ok()
    }

    #[tokio::test]
    async fn a_write_ends_the_wait_and_one_by_another_process_is_found_later() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("gesso.db");
        let pool = gesso_db::open::open(&gesso_db::Database::File(file.clone()), true)
            .await
            .unwrap();
        sqlx::query("CREATE TABLE t (due INTEGER)")
            .execute(&pool)
            .await
            .unwrap();
        let alarm = Alarm::new(&pool, &["t"]);
        let far = Some(gesso_db::now_ms() + 3_600_000);

        assert!(!soon(alarm.wait(far)).await);
        let mut turn = gesso_db::turn(&pool).await.unwrap();
        let insert = sqlx::query("INSERT INTO t VALUES (1)");
        insert.execute(&mut *turn).await.unwrap();
        drop(turn);
        assert!(soon(alarm.wait(far)).await);

        // Not a connection of ours, so nothing tells us.
        let other = sqlx::sqlite::SqliteConnectOptions::new().filename(&file);
        let mut other = sqlx::ConnectOptions::connect(&other).await.unwrap();
        let insert = sqlx::query("INSERT INTO t VALUES (2)");
        insert.execute(&mut other).await.unwrap();
        assert!(!soon(alarm.wait(far)).await);
        let alarm = alarm.looking_every(ms(100));
        assert!(soon(alarm.wait(far)).await);
    }
}
