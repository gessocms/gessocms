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
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use tokio::sync::Notify;

/// Who watches which tables of one database file.
#[derive(Default)]
pub(crate) struct Board(Mutex<Vec<Watch>>);

struct Watch {
    tables: &'static [&'static str],
    signal: Weak<Notify>,
    /// A row of these tables was written in the turn that is under way.
    seen: bool,
}

/// One for each open database, however many pools have it open.
static BOARDS: Mutex<Vec<(PathBuf, Weak<Board>)>> = Mutex::new(Vec::new());

/// Rings after every turn that changed a row of one of these tables. A change
/// made while nobody waits is kept for the next one who does.
pub fn on(pool: &SqlitePool, tables: &'static [&'static str]) -> Arc<Notify> {
    let signal = Arc::new(Notify::new());
    let board = board_of(pool.connect_options().get_filename());
    let mut watches = board.watches();
    watches.retain(|watch| watch.signal.strong_count() > 0);
    watches.push(Watch {
        tables,
        signal: Arc::downgrade(&signal),
        seen: false,
    });
    drop(watches);
    signal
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
            handle.set_update_hook(move |row| board.see(row.table));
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
            watch.seen = watch.tables.contains(&table);
        }
    }

    /// What was written is stored now.
    pub(crate) fn stored(&self) {
        for watch in self.watches().iter_mut() {
            if std::mem::take(&mut watch.seen) {
                if let Some(signal) = watch.signal.upgrade() {
                    signal.notify_one();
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
            assert!(!rang(&signal).await);

            let write = |sql| sqlx::query(sql);
            // A single statement, another table, and what a trigger does.
            write("INSERT INTO a VALUES (1)")
                .execute(&mut *turn(&pool).await.unwrap())
                .await
                .unwrap();
            assert!(rang(&signal).await && !rang(&signal).await);
            write("INSERT INTO b VALUES (1)")
                .execute(&mut *turn(&pool).await.unwrap())
                .await
                .unwrap();
            assert!(!rang(&signal).await);
            write("INSERT INTO b VALUES (9)")
                .execute(&mut *turn(&pool).await.unwrap())
                .await
                .unwrap();
            assert!(rang(&signal).await);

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
            assert!(!rang(&signal).await);
            pool.close().await;
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
