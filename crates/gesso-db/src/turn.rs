//! Whose turn it is to write.
//!
//! SQLite lets one connection write at a time. The others do not stand in a
//! line: each asks again every tenth of a second at most, whoever asks at the
//! right moment is next, and after five seconds they give up. Next to work
//! that writes one piece after the other, such as an import, a person who
//! saves would hardly ever get through.
//!
//! So whoever writes takes a turn first, with [`crate::begin_immediate`] or
//! [`take`], and turns are given in the order they were asked for. Whoever
//! writes a lot does it in short pieces and takes a new turn for each.

use crate::{wake, DbError};
use sqlx::pool::PoolConnection;
use sqlx::sqlite::SqlitePoolOptions;
use sqlx::{SqlSafeStr, Sqlite, SqliteConnection, SqlitePool, Transaction};
use std::future::Future;
use std::ops::{Deref, DerefMut};
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{ready, Context, Poll};
use std::time::{Duration, Instant};
use tokio::sync::OwnedMutexGuard;

/// How long somebody waits for a turn. Turns are short, so it takes this long
/// only when something is wrong.
const PATIENCE: Duration = Duration::from_secs(10);
/// How long the one whose turn it is waits for one of the connections. Those
/// who hold them may be waiting for their turn.
const ROOM: Duration = Duration::from_millis(250);
/// Longer than SQLite sleeps before it asks for the lock again.
const PAUSE: Duration = Duration::from_millis(110);
/// How long turns follow each other without a pause while somebody else has a
/// connection and may be asking for the lock without a turn.
const STRETCH: Duration = Duration::from_secs(1);
/// The same when no one is in sight. `gesso reset-owner` can be, a process of
/// its own. It waits for five seconds.
const LONG_STRETCH: Duration = Duration::from_secs(3);
/// After this long, work that can be split lets the others have a turn.
const PIECE: Duration = Duration::from_millis(50);

/// The line of one database file. What it guards is known to whoever has the
/// turn.
struct Line {
    front: Arc<tokio::sync::Mutex<Stretch>>,
    /// See [`Shut`].
    shut: AtomicBool,
}

/// One entry for each open database: a lock belongs to a file, however many
/// pools have it open.
static LINES: Mutex<Vec<(PathBuf, Arc<Line>)>> = Mutex::new(Vec::new());

fn line_of(pool: &SqlitePool) -> Arc<Line> {
    let options = pool.connect_options();
    let file = options.get_filename();
    let mut lines = LINES.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, line)) = lines.iter().find(|(known, _)| known == file) {
        return Arc::clone(line);
    }
    // Lines nobody stands in belong to databases that may be closed.
    lines.retain(|(_, line)| Arc::strong_count(line) > 1);
    let line = Arc::new(Line {
        front: Arc::new(tokio::sync::Mutex::new(Stretch::new())),
        shut: AtomicBool::new(false),
    });
    lines.push((file.to_path_buf(), Arc::clone(&line)));
    line
}

/// Turns that followed each other without a pause.
struct Stretch {
    since: Instant,
    /// How much of that time somebody was writing.
    busy: Duration,
    /// When the last turn began, and when it was over.
    began: Instant,
    last: Instant,
    /// When we last looked whether somebody else is there.
    looked: Instant,
}

impl Stretch {
    fn new() -> Self {
        let now = Instant::now();
        Self {
            since: now,
            busy: Duration::ZERO,
            began: now,
            last: now,
            looked: now,
        }
    }

    fn restart(&mut self) {
        self.since = Instant::now();
        self.busy = Duration::ZERO;
    }

    /// Whoever asks SQLite for the lock without a turn needs a moment in which
    /// nobody has it.
    async fn pause(&mut self, pool: &SqlitePool) {
        let now = Instant::now();
        let long = now.duration_since(self.since);
        if now.duration_since(self.last) >= PAUSE {
            return self.restart();
        }
        if long < STRETCH {
            return;
        }
        // With gaps in between, one of the times they ask is a good one.
        if self.busy < long * 3 / 4 {
            return self.restart();
        }
        let look = now.duration_since(self.looked) >= PAUSE;
        if look {
            self.looked = now;
        }
        if long >= LONG_STRETCH || (look && is_shared(pool).await) {
            tokio::time::sleep(PAUSE).await;
            self.restart();
        }
    }
}

/// Whether somebody keeps a connection. A quick question to the database, or
/// the last turn giving its connection back, does not count.
async fn is_shared(pool: &SqlitePool) -> bool {
    for _ in 0..3 {
        if pool.size() as usize <= pool.num_idle() {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    true
}

/// The place at the front of the line. Dropping it lets the next one in, and
/// tells those who wait for what was written. So it goes only when SQLite is
/// done, which is later than a request that was cut off.
struct Place(OwnedMutexGuard<Stretch>, Arc<wake::Board>, Arc<Line>);

impl Drop for Place {
    fn drop(&mut self) {
        let now = Instant::now();
        let long = now.duration_since(self.0.began);
        self.0.busy += long;
        self.0.last = now;
        self.1.stored();
    }
}

/// A connection that may write until this is dropped, one statement after the
/// other. For several that belong together there is [`crate::begin_immediate`].
pub struct Turn {
    /// Taken only by what ends the turn.
    open: Option<(PoolConnection<Sqlite>, Place)>,
}

const OPEN: &str = "it is open until it is consumed";

impl Deref for Turn {
    type Target = SqliteConnection;

    fn deref(&self) -> &SqliteConnection {
        &self.open.as_ref().expect(OPEN).0
    }
}

impl DerefMut for Turn {
    fn deref_mut(&mut self) -> &mut SqliteConnection {
        &mut self.open.as_mut().expect(OPEN).0
    }
}

impl Drop for Turn {
    /// Also when a request is cut off in the middle of a statement. SQLite
    /// works on that to its end.
    fn drop(&mut self) {
        let Some((mut conn, place)) = self.open.take() else {
            return;
        };
        go_on(async move {
            // It answers when what it was asked before is done.
            conn.return_to_pool().await;
            drop(place);
        });
    }
}

/// Run this although nobody waits for it.
fn go_on(work: impl Future<Output = ()> + Send + 'static) {
    if let Ok(runtime) = tokio::runtime::Handle::try_current() {
        runtime.spawn(work);
    }
}

/// Work that goes on by itself when whoever waits for it is cut off.
struct ToTheEnd<T: Send + 'static>(Option<Pin<Box<dyn Future<Output = T> + Send>>>);

impl<T: Send + 'static> ToTheEnd<T> {
    fn of(work: impl Future<Output = T> + Send + 'static) -> Self {
        Self(Some(Box::pin(work)))
    }
}

impl<T: Send + 'static> Future for ToTheEnd<T> {
    type Output = T;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<T> {
        let work = self.0.as_mut().expect("it ends once");
        let done = ready!(work.as_mut().poll(cx));
        self.0 = None;
        Poll::Ready(done)
    }
}

impl<T: Send + 'static> Drop for ToTheEnd<T> {
    fn drop(&mut self) {
        if let Some(work) = self.0.take() {
            go_on(async move {
                work.await;
            });
        }
    }
}

/// Wait for a turn to write. [`DbError::Busy`] when it does not come soon.
pub async fn take(pool: &SqlitePool) -> Result<Turn, DbError> {
    take_within(pool, PATIENCE, false).await
}

async fn take_within(pool: &SqlitePool, patience: Duration, holds: bool) -> Result<Turn, DbError> {
    let line = line_of(pool);
    let front = match Arc::clone(&line.front).try_lock_owned() {
        Ok(front) => front,
        Err(_) => tokio::time::timeout(patience, Arc::clone(&line.front).lock_owned())
            .await
            .map_err(|_| DbError::Busy)?,
    };
    // Also for whoever stood in the line when it was shut.
    if !holds && line.shut.load(Ordering::Acquire) {
        return Err(DbError::Shut);
    }
    let file = pool.connect_options();
    let mut place = Place(front, wake::board_of(file.get_filename()), line);
    // An in-memory database has one connection, so nobody can ask beside us.
    let has_more = pool.options().get_max_connections() > 1;
    if has_more {
        place.0.pause(pool).await;
    }
    place.0.began = Instant::now();
    let conn = match tokio::time::timeout(ROOM, pool.acquire()).await {
        Ok(conn) => conn?,
        Err(_) if has_more => spare(pool, &place.1).await?,
        Err(_) => pool.acquire().await?,
    };
    let open = Some((conn, place));
    Ok(Turn { open })
}

/// One connection more than the pool may have. There is never more than one,
/// since only the one at the front of the line opens it.
async fn spare(
    pool: &SqlitePool,
    board: &Arc<wake::Board>,
) -> Result<PoolConnection<Sqlite>, DbError> {
    let options = pool.connect_options().as_ref().clone();
    let own = wake::listen(SqlitePoolOptions::new(), Arc::clone(board))
        .max_connections(1)
        .idle_timeout(None)
        .max_lifetime(None)
        .connect_lazy_with(options);
    Ok(own.acquire().await?)
}

/// A transaction that holds the write lock from its start. It is rolled back
/// unless it is committed.
pub struct Tx {
    /// Taken only by what ends the transaction.
    open: Option<(Transaction<'static, Sqlite>, Place)>,
    since: Instant,
}

impl Tx {
    pub(crate) async fn begin(pool: &SqlitePool) -> Result<Self, DbError> {
        Self::on(take(pool).await?).await
    }

    async fn on(mut turn: Turn) -> Result<Self, DbError> {
        let (conn, place) = turn.open.take().expect(OPEN);
        let begin = "BEGIN IMMEDIATE".into_sql_str();
        let tx = Transaction::begin(conn, Some(begin)).await?;
        Ok(Self {
            open: Some((tx, place)),
            since: Instant::now(),
        })
    }

    /// What was asked for happens also when nobody waits for the answer.
    pub async fn commit(mut self) -> Result<(), sqlx::Error> {
        let Some((tx, place)) = self.open.take() else {
            return Ok(());
        };
        ToTheEnd::of(async move {
            let stored = tx.commit().await;
            if stored.is_err() {
                place.1.undone();
            }
            drop(place);
            stored
        })
        .await
    }

    pub async fn rollback(mut self) -> Result<(), sqlx::Error> {
        match self.open.take() {
            Some((tx, place)) => ToTheEnd::of(undo(tx, place)).await,
            None => Ok(()),
        }
    }

    /// Whether others have waited long enough. Work that can be split commits
    /// then, and goes on with a turn of its own.
    pub fn is_long(&self) -> bool {
        self.since.elapsed() >= PIECE
    }

    /// Go on, or store what was done and go on after the others had their turn
    /// when this got long. Half of the work is stored then, so this waits for
    /// as long as it takes.
    pub async fn pass(self, pool: &SqlitePool) -> Result<Self, DbError> {
        if !self.is_long() {
            return Ok(self);
        }
        self.commit().await?;
        loop {
            match crate::begin_immediate(pool).await {
                Err(DbError::Busy) => {}
                next => return next,
            }
        }
    }
}

/// Nobody gets a turn while somebody holds this: they hear [`DbError::Shut`], and
/// so nothing is stored that a copy made meanwhile would not have. What was
/// stored before is in the file already.
///
/// It is about this process. A command beside the server has a line of its own.
pub struct Shut(Arc<Line>);

impl Shut {
    /// `last` is the turn after which there is no other. It ends here.
    pub async fn after(last: Tx) -> Result<Self, DbError> {
        let line = last.open.as_ref().map(|(_, place)| Arc::clone(&place.2));
        let line = line.expect(OPEN);
        line.shut.store(true, Ordering::Release);
        let shut = Self(line);
        last.commit().await?;
        Ok(shut)
    }

    /// The one who shut it may write all the same.
    pub async fn begin(&self, pool: &SqlitePool) -> Result<Tx, DbError> {
        Tx::on(take_within(pool, PATIENCE, true).await?).await
    }
}

impl Drop for Shut {
    fn drop(&mut self) {
        self.0.shut.store(false, Ordering::Release);
    }
}

async fn undo(tx: Transaction<'static, Sqlite>, place: Place) -> Result<(), sqlx::Error> {
    let undone = tx.rollback().await;
    place.1.undone();
    drop(place);
    undone
}

impl Deref for Tx {
    type Target = SqliteConnection;

    fn deref(&self) -> &SqliteConnection {
        &self.open.as_ref().expect(OPEN).0
    }
}

impl DerefMut for Tx {
    fn deref_mut(&mut self) -> &mut SqliteConnection {
        &mut self.open.as_mut().expect(OPEN).0
    }
}

impl Drop for Tx {
    /// Also when a request is cut off in the middle of a statement. SQLite
    /// works on that to its end, so the next one waits for the end as well.
    fn drop(&mut self) {
        if let Some((tx, place)) = self.open.take() {
            go_on(async move {
                // The connection says so itself when it cannot go on.
                let _ = undo(tx, place).await;
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::begin_immediate;
    use tokio::task::JoinSet;

    /// A database with the connections a server has.
    struct Db {
        pool: SqlitePool,
        dir: PathBuf,
    }

    impl Db {
        async fn new() -> Self {
            let id = gesso_core::content::new_id();
            let dir = std::env::temp_dir().join(format!("gesso-turn-{id}"));
            std::fs::create_dir_all(&dir).unwrap();
            let file = crate::Database::File(dir.join("gesso.db"));
            let pool = crate::open::open(&file, true).await.unwrap();
            sqlx::query("CREATE TABLE t (who TEXT)")
                .execute(&pool)
                .await
                .unwrap();
            Self { pool, dir }
        }

        /// One transaction that writes and takes this long.
        async fn write(&self, who: &str, long: Duration) -> Result<(), DbError> {
            write(&self.pool, who, long).await
        }

        /// Write one piece after the other until `stop`, as an import does.
        fn steady(&self, stop: &Arc<AtomicBool>, ms: u64) -> tokio::task::JoinHandle<u32> {
            let (pool, stop) = (self.pool.clone(), Arc::clone(stop));
            tokio::spawn(async move {
                let mut pieces = 0;
                while !stop.load(Ordering::Relaxed) {
                    let long = Duration::from_millis(ms);
                    write(&pool, "steady", long).await.unwrap();
                    pieces += 1;
                }
                pieces
            })
        }

        async fn who(&self) -> Vec<String> {
            sqlx::query_scalar("SELECT who FROM t ORDER BY rowid")
                .fetch_all(&self.pool)
                .await
                .unwrap()
        }
    }

    impl Drop for Db {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    async fn write(pool: &SqlitePool, who: &str, long: Duration) -> Result<(), DbError> {
        let mut tx = begin_immediate(pool).await?;
        insert(&mut tx, who).await?;
        // The database works for this long, so nobody else can.
        tokio::time::sleep(long).await;
        tx.commit().await?;
        Ok(())
    }

    async fn insert(conn: &mut SqliteConnection, who: &str) -> Result<(), DbError> {
        sqlx::query("INSERT INTO t VALUES (?)")
            .bind(who)
            .execute(conn)
            .await?;
        Ok(())
    }

    const SHORT: Duration = Duration::from_millis(1);

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn everybody_writes_soon_beside_several_that_never_stop() {
        let db = Db::new().await;
        let stop = Arc::default();
        let steady = [0; 3].map(|_| db.steady(&stop, 20));
        for _ in 0..40 {
            db.write("person", SHORT).await.unwrap();
        }
        stop.store(true, Ordering::Relaxed);
        for work in steady {
            assert!(work.await.unwrap() > 10, "each of them goes on as well");
        }
        // One piece of each is ahead, and at most another one of each came before the
        // person asked again. Counted, as nobody knows how long a disk takes.
        let who = db.who().await;
        let between = who.split(|who| who == "person").skip(1);
        let most = between.take(39).map(<[String]>::len).max().unwrap();
        assert!(most <= 6, "{most} pieces before the person");
    }

    /// One client that saves again and again leaves gaps, so it need not stop
    /// for somebody who only reads.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn nobody_waits_while_the_others_only_write_now_and_then() {
        let db = Db::new().await;
        let _reader = db.pool.acquire().await.unwrap();
        let (start, mut saves) = (Instant::now(), 0);
        let mut slow = 0;
        while start.elapsed() < Duration::from_millis(4500) {
            let asked = Instant::now();
            drop(begin_immediate(&db.pool).await.unwrap());
            slow += u32::from(asked.elapsed() >= Duration::from_millis(50));
            saves += 1;
            tokio::time::sleep(Duration::from_millis(3)).await;
        }
        assert!(saves > 100 && slow < 2, "{slow} of {saves} were slow");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_writer_without_a_turn_gets_through_too() {
        let db = Db::new().await;
        let stop = Arc::default();
        let steady = [0; 2].map(|_| db.steady(&stop, 80));
        tokio::time::sleep(Duration::from_millis(1100)).await;
        for _ in 0..6 {
            let asked = Instant::now();
            let mut tx = db.pool.begin_with("BEGIN IMMEDIATE").await.unwrap();
            insert(&mut tx, "without").await.unwrap();
            tx.commit().await.unwrap();
            let waited = asked.elapsed();
            assert!(waited < Duration::from_secs(2), "waited {waited:?}");
        }
        stop.store(true, Ordering::Relaxed);
        for work in steady {
            work.await.unwrap();
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn waiting_with_a_connection_in_hand_stops_nobody() {
        let db = Db::new().await;
        let first = begin_immediate(&db.pool).await.unwrap();
        let mut waiting = JoinSet::new();
        for _ in 0..4 {
            let pool = db.pool.clone();
            waiting.spawn(async move {
                let held = pool.acquire().await.unwrap();
                write(&pool, "holds one", SHORT).await.unwrap();
                drop(held);
            });
        }
        let pool = db.pool.clone();
        tokio::time::sleep(Duration::from_millis(100)).await;
        first.commit().await.unwrap();
        // The fifth connection goes to somebody who waits as well.
        let held = pool.acquire().await.unwrap();
        let asked = Instant::now();
        write(&pool, "me", SHORT).await.unwrap();
        waiting.join_all().await;
        assert!(asked.elapsed() < Duration::from_secs(5));
        drop(held);
        assert_eq!(db.who().await.len(), 5);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn turns_come_in_the_order_they_were_asked_for() {
        let db = Db::new().await;
        let first = begin_immediate(&db.pool).await.unwrap();
        let mut waiting = Vec::new();
        for who in ["a", "b", "gone", "c", "d"] {
            let pool = db.pool.clone();
            waiting.push(tokio::spawn(async move { write(&pool, who, SHORT).await }));
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        // Its request was cut off while it waited.
        waiting.remove(2).abort();
        first.commit().await.unwrap();
        for work in waiting {
            work.await.unwrap().unwrap();
        }
        assert_eq!(db.who().await, ["a", "b", "c", "d"]);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn the_next_one_waits_for_the_end_of_what_was_cut_off() {
        /// More than the five seconds SQLite itself waits.
        const LONG: &str = "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n)
            INSERT INTO t SELECT 'long' FROM (SELECT i FROM n LIMIT ?) WHERE i < 0";
        let db = Db::new().await;
        let timed = Instant::now();
        let mut turn = take(&db.pool).await.unwrap();
        sqlx::query(LONG)
            .bind(1_000_000)
            .execute(&mut *turn)
            .await
            .unwrap();
        drop(turn);
        let steps = 6_000.0 / timed.elapsed().as_millis().max(1) as f64 * 1e6;
        let cut = async {
            let mut tx = begin_immediate(&db.pool).await.unwrap();
            insert(&mut tx, "cut off").await.unwrap();
            sqlx::query(LONG)
                .bind(steps as i64)
                .execute(&mut *tx)
                .await
                .unwrap();
        };
        let waited = tokio::time::timeout(Duration::from_millis(100), cut).await;
        assert!(waited.is_err());
        db.write("next", SHORT).await.unwrap();
        assert_eq!(db.who().await, ["next"]);
    }

    /// Ask once and go away, as a request does whose client is gone. Whether it
    /// was cut off.
    fn cut<T>(work: impl Future<Output = T>) -> bool {
        futures_util::FutureExt::now_or_never(work).is_none()
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn what_was_cut_off_wakes_those_who_wait_when_it_is_stored() {
        const MANY: &str = "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n)
            INSERT INTO t SELECT 'row' FROM n LIMIT ?";
        let db = Db::new().await;
        let signal = wake::on(&db.pool, &["t"]);
        let (mut wanted, mut cuts) = (0, 0);
        for (rows, whole) in [
            (1, true),
            (5000, true),
            (1, false),
            (200, false),
            (5000, false),
        ] {
            for _ in 0..8 {
                let was_cut = if whole {
                    let mut tx = begin_immediate(&db.pool).await.unwrap();
                    let work = sqlx::query(MANY).bind(rows);
                    work.execute(&mut *tx).await.unwrap();
                    cut(tx.commit())
                } else {
                    let mut turn = take(&db.pool).await.unwrap();
                    cut(sqlx::query(MANY).bind(rows).execute(&mut *turn))
                };
                cuts += u32::from(was_cut);
                wanted += rows;
                // A worker looks when it is woken, and not again.
                let woken = tokio::time::timeout(Duration::from_secs(5), signal.notified());
                assert!(woken.await.is_ok(), "nobody was told of {rows} rows");
                let seen: i64 = sqlx::query_scalar("SELECT count(*) FROM t")
                    .fetch_one(&db.pool)
                    .await
                    .unwrap();
                assert_eq!(seen, wanted, "{rows} rows, in a transaction: {whole}");
            }
        }
        // SQLite works in a thread of its own, so nearly all of them are.
        assert!(cuts > 20, "{cuts} of 40 were cut off");
    }

    #[tokio::test]
    async fn who_waits_for_too_long_is_told_to_come_back() {
        let db = Db::new().await;
        let held = begin_immediate(&db.pool).await.unwrap();
        let refused = take_within(&db.pool, Duration::from_millis(50), false).await;
        assert!(matches!(refused, Err(DbError::Busy)));
        held.commit().await.unwrap();
        db.write("again", SHORT).await.unwrap();
        assert_eq!(db.who().await, ["again"]);
    }

    #[tokio::test]
    async fn sqlite_that_is_busy_is_no_other_error() {
        let db = Db::new().await;
        let _held = begin_immediate(&db.pool).await.unwrap();
        let mut conn = db.pool.acquire().await.unwrap();
        sqlx::query("PRAGMA busy_timeout = 0")
            .execute(&mut *conn)
            .await
            .unwrap();
        let refused = insert(&mut conn, "without a turn").await;
        assert!(matches!(refused, Err(DbError::Busy)), "{refused:?}");
    }

    /// A new statement that writes straight through the pool works, but it
    /// waits without a place in the line.
    #[test]
    fn nobody_writes_without_a_turn() {
        fn read(dir: &std::path::Path, out: &mut Vec<(PathBuf, String)>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                if path.is_dir() && name != "tests" {
                    read(&path, out);
                } else if name.ends_with(".rs")
                    && !name.ends_with("tests.rs")
                    && !["testkit.rs", "fixture.rs"].contains(&name.as_str())
                {
                    let text = std::fs::read_to_string(&path).unwrap();
                    // Tests stand at the end, and may write as they like.
                    let test = text.match_indices("\n#[cfg(test)]\n").find(|(at, all)| {
                        let next = text[at + all.len()..].lines().next();
                        !next.is_some_and(|line| line.contains("mod ") && line.ends_with(';'))
                    });
                    let end = test.map_or(text.len(), |(at, _)| at);
                    out.push((path, text[..end].to_owned()));
                }
            }
        }
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut files = Vec::new();
        read(&crates.join("gesso-db/src"), &mut files);
        read(&crates.join("gesso-server/src"), &mut files);
        assert!(files.len() > 100);
        let mut wrong = Vec::new();
        for (path, code) in files {
            for call in ["execute(", "fetch_one(", "fetch_optional(", "fetch_all("] {
                for (at, _) in code.match_indices(call) {
                    let on = code[at + call.len()..].split(')').next().unwrap_or("");
                    let on = on.trim_start_matches('&').trim();
                    if on.contains('(') || (on != "pool" && !on.ends_with(".pool")) {
                        continue;
                    }
                    let starts = ["sqlx::query", "QueryBuilder"].map(|by| code[..at].rfind(by));
                    let start = starts.into_iter().max().flatten().unwrap_or(0);
                    let sql = code[start..at].to_uppercase();
                    let writes = ["INSERT INTO", "UPDATE ", "DELETE FROM", "REPLACE INTO"];
                    if writes.iter().any(|w| sql.contains(w)) {
                        let line = code[..at].lines().count();
                        wrong.push(format!("{}:{line}", path.display()));
                    }
                }
            }
        }
        assert!(wrong.is_empty(), "take a turn first: {wrong:#?}");
    }

    /// Those who wait in the line when it is shut are too late, and so is a
    /// second pool of the same file.
    #[tokio::test]
    async fn nobody_writes_after_the_line_is_shut() {
        let db = Db::new().await;
        let mut last = begin_immediate(&db.pool).await.unwrap();
        let waits = tokio::spawn({
            let pool = db.pool.clone();
            async move { write(&pool, "waits", SHORT).await }
        });
        tokio::time::sleep(Duration::from_millis(20)).await;
        insert(&mut last, "last").await.unwrap();
        let shut = Shut::after(last).await.unwrap();
        assert!(matches!(waits.await.unwrap(), Err(DbError::Shut)));
        assert!(matches!(take(&db.pool).await, Err(DbError::Shut)));
        let file = crate::Database::File(db.dir.join("gesso.db"));
        let beside = crate::open::open(&file, false).await.unwrap();
        assert!(matches!(take(&beside).await, Err(DbError::Shut)));
        let mut own = shut.begin(&db.pool).await.unwrap();
        insert(&mut own, "own").await.unwrap();
        own.commit().await.unwrap();
        drop(shut);
        db.write("again", SHORT).await.unwrap();
        assert_eq!(db.who().await, ["last", "own", "again"]);
    }
}
