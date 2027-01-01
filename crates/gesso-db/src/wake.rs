//! Telling workers that the rows they wait for have changed.
//!
//! A worker sleeps until the next thing in its table is due. Whatever is written
//! meanwhile can be due sooner, and whoever writes it need not know who waits:
//! SQLite names the table of every row that changes, and the end of the
//! [`crate::turn`] that wrote it wakes those who watch that table.
//!
//! Another process that writes to the file is not heard here.

use sqlx::sqlite::SqlitePoolOptions;
use sqlx::SqlitePool;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use tokio::sync::Notify;

/// Who watches which tables of one database file.
#[derive(Default)]
pub(crate) struct Board(Mutex<Vec<Watch>>);

struct Watch {
    tables: &'static [&'static str],
    tell: Tell,
    /// A row of these tables was written in the turn that is under way.
    seen: bool,
}

enum Tell {
    Ring(Weak<Notify>),
    /// Write down when it was. This is about every table but those named.
    Note(Weak<AtomicI64>),
}

impl Tell {
    fn is_heard(&self) -> bool {
        match self {
            Self::Ring(signal) => signal.strong_count() > 0,
            Self::Note(at) => at.strong_count() > 0,
        }
    }
}

/// One for each open database, however many pools have it open.
static BOARDS: Mutex<Vec<(PathBuf, Weak<Board>)>> = Mutex::new(Vec::new());

/// Rings after every turn that changed a row of one of these tables. A change
/// made while nobody waits is kept for the next one who does.
pub fn on(pool: &SqlitePool, tables: &'static [&'static str]) -> Arc<Notify> {
    let signal = Arc::new(Notify::new());
    watch(pool, tables, Tell::Ring(Arc::downgrade(&signal)));
    signal
}

/// When a row was changed last in any table that is not one of these, in
/// milliseconds of Unix time, and 0 until then. Nobody wakes for it. SQLite says
/// nothing about tables `WITHOUT ROWID`.
pub fn last_beside(pool: &SqlitePool, tables: &'static [&'static str]) -> Arc<AtomicI64> {
    let at = Arc::new(AtomicI64::new(0));
    watch(pool, tables, Tell::Note(Arc::downgrade(&at)));
    at
}

fn watch(pool: &SqlitePool, tables: &'static [&'static str], tell: Tell) {
    let board = board_of(pool.connect_options().get_filename());
    let mut watches = board.watches();
    watches.retain(|watch| watch.tell.is_heard());
    watches.push(Watch {
        tables,
        tell,
        seen: false,
    });
}

pub(crate) fn board_of(file: &Path) -> Arc<Board> {
    let mut boards = BOARDS.lock().unwrap_or_else(PoisonError::into_inner);
    let known = boards.iter().find(|(known, _)| known == file);
    if let Some(board) = known.and_then(|(_, board)| board.upgrade()) {
        return board;
    }
    boards.retain(|(_, board)| board.strong_count() > 0);
    let board = Arc::new(Board::default());
    boards.push((file.to_path_buf(), Arc::downgrade(&board)));
    board
}

/// Have SQLite name what the connections of a pool change. The pool keeps the
/// board.
pub(crate) fn listen(pool: SqlitePoolOptions, board: Arc<Board>) -> SqlitePoolOptions {
    pool.after_connect(move |conn, _| {
        let board = Arc::clone(&board);
        Box::pin(async move {
            let mut handle = conn.lock_handle().await?;
            handle.set_update_hook(move |row| {
                // A copy that is being written for a backup is another database.
                if row.database == "main" {
                    board.see(row.table);
                }
            });
            Ok(())
        })
    })
}

impl Board {
    fn watches(&self) -> MutexGuard<'_, Vec<Watch>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn see(&self, table: &str) {
        for watch in self.watches().iter_mut().filter(|watch| !watch.seen) {
            let named = watch.tables.contains(&table);
            watch.seen = named == matches!(watch.tell, Tell::Ring(_));
        }
    }

    /// What was written is stored now.
    pub(crate) fn stored(&self) {
        for watch in self.watches().iter_mut() {
            if !std::mem::take(&mut watch.seen) {
                continue;
            }
            match &watch.tell {
                Tell::Ring(signal) => {
                    if let Some(signal) = signal.upgrade() {
                        signal.notify_one();
                    }
                }
                Tell::Note(at) => {
                    if let Some(at) = at.upgrade() {
                        at.store(crate::now_ms(), Ordering::Relaxed);
                    }
                }
            }
        }
    }

    /// What was written is gone again.
    pub(crate) fn undone(&self) {
        for watch in self.watches().iter_mut() {
            watch.seen = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{begin_immediate, turn, Database};
    use std::time::Duration;
    use tokio::sync::Notify;

    async fn rang(signal: &Notify) -> bool {
        tokio::time::timeout(Duration::from_millis(50), signal.notified())
            .await
            .is_ok()
    }

    #[tokio::test]
    async fn what_was_stored_wakes_those_who_wait_for_it() {
        let dir =
            std::env::temp_dir().join(format!("gesso-wake-{}", gesso_core::content::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = Database::File(dir.join("gesso.db"));
        for db in [file, Database::Url("sqlite::memory:".into())] {
            let pool = crate::open::open(&db, true).await.unwrap();
            for sql in [
                "CREATE TABLE a (n INTEGER)",
                "CREATE TABLE b (n INTEGER)",
                "CREATE TRIGGER t AFTER INSERT ON b WHEN NEW.n = 9 BEGIN INSERT INTO a VALUES (9); END",
            ] {
                sqlx::query(sql).execute(&pool).await.unwrap();
            }
            let signal = super::on(&pool, &["a"]);
            let beside = super::last_beside(&pool, &["a"]);
            let noted = || beside.swap(0, super::Ordering::Relaxed) > 0;
            assert!(!rang(&signal).await && !noted());

            let write = |sql| sqlx::query(sql);
            // It ends by itself, a moment after it was let go. The next one
            // comes after that.
            let ended = || async { drop(turn(&pool).await.unwrap()) };
            // A single statement, another table, and what a trigger does.
            write("INSERT INTO a VALUES (1)")
                .execute(&mut *turn(&pool).await.unwrap())
                .await
                .unwrap();
            ended().await;
            assert!(rang(&signal).await && !rang(&signal).await);
            assert!(!noted());
            write("INSERT INTO b VALUES (1)")
                .execute(&mut *turn(&pool).await.unwrap())
                .await
                .unwrap();
            ended().await;
            assert!(!rang(&signal).await && noted());
            write("INSERT INTO b VALUES (9)")
                .execute(&mut *turn(&pool).await.unwrap())
                .await
                .unwrap();
            ended().await;
            assert!(rang(&signal).await && noted());

            // Nobody hears of it before it is stored, or when it never is.
            let mut tx = begin_immediate(&pool).await.unwrap();
            write("UPDATE a SET n = 2").execute(&mut *tx).await.unwrap();
            assert!(!rang(&signal).await);
            tx.commit().await.unwrap();
            assert!(rang(&signal).await);
            let mut tx = begin_immediate(&pool).await.unwrap();
            write("DELETE FROM a WHERE n = 2")
                .execute(&mut *tx)
                .await
                .unwrap();
            drop(tx);
            drop(begin_immediate(&pool).await.unwrap());
            // A copy of everything is no change.
            let copy = dir.join(format!("copy-{}.db", gesso_core::content::new_id()));
            crate::open::copy_into(&pool, &copy).await.unwrap();
            drop(begin_immediate(&pool).await.unwrap());
            turn(&pool).await.unwrap();
            assert!(!rang(&signal).await && !noted());
            pool.close().await;
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
