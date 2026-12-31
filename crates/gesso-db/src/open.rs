//! Opening, upgrading and copying the SQLite file.
//!
//! [`crate::connect`] does all of it in one step for tests and tools. The
//! server uses the pieces, so it can copy the database before an upgrade and
//! say plainly when the file belongs to a newer version.

use crate::DbError;
use sqlx::sqlite::{
    SqliteConnectOptions, SqliteJournalMode, SqliteLockingMode, SqlitePoolOptions,
    SqliteSynchronous,
};
use sqlx::{ConnectOptions, Connection, SqlitePool};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::Duration;

static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

/// Where the database lives. A path is handed to SQLite as it is and never
/// formatted into a URL, so `C:\sites\data`, `\\server\share`, spaces, `?`
/// and `%` all work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Database {
    File(PathBuf),
    /// `sqlite://path`, `sqlite://path?mode=…` or `sqlite::memory:`.
    Url(String),
}

impl Database {
    fn options(&self) -> Result<SqliteConnectOptions, DbError> {
        Ok(match self {
            Self::File(path) => SqliteConnectOptions::new().filename(path),
            Self::Url(url) => SqliteConnectOptions::from_str(url)?,
        })
    }

    pub fn in_memory(&self) -> bool {
        match self {
            Self::File(_) => false,
            Self::Url(url) => url.contains(":memory:") || url.contains("mode=memory"),
        }
    }

    /// The database file, or `None` for an in-memory database or a URL that
    /// does not parse.
    pub fn file(&self) -> Option<PathBuf> {
        if self.in_memory() {
            return None;
        }
        let path = match self {
            Self::File(path) => path.clone(),
            Self::Url(_) => self.options().ok()?.get_filename().to_path_buf(),
        };
        (!path.as_os_str().is_empty()).then_some(path)
    }
}

/// Open the database without changing its schema.
///
/// With WAL readers don't block the writer. With `FULL` a commit is on the disk
/// when it returns, so what somebody was told is saved is still there after a
/// power cut. `NORMAL` would lose what was written since the last checkpoint.
pub async fn open(db: &Database, create: bool) -> Result<SqlitePool, DbError> {
    open_for(db, create, 5).await
}

/// [`open`] with room for so many who read or write at once. Connections are
/// opened when they are needed.
pub async fn open_for(db: &Database, create: bool, most: u32) -> Result<SqlitePool, DbError> {
    let options = usual(db.options()?.create_if_missing(create));
    // One connection for in-memory DBs so every query sees the same catalog.
    let max_connections = if db.in_memory() { 1 } else { most.max(2) };
    let mut pool = SqlitePoolOptions::new();
    if db.in_memory() {
        // The database ends with its connection.
        pool = pool.idle_timeout(None).max_lifetime(None);
    }
    connect(pool, options, max_connections).await
}

/// [`open`] for one of hundreds of small databases that one process has open.
/// Each connection keeps little in memory and goes soon after it was needed.
pub async fn open_one_of_many(db: &Database) -> Result<SqlitePool, DbError> {
    let options = usual(db.options()?)
        // KiB. The whole database is not much larger, and the system has it.
        .pragma("cache_size", "-256")
        .statement_cache_capacity(16);
    let pool = SqlitePoolOptions::new().idle_timeout(Duration::from_secs(20));
    connect(pool, options, 2).await
}

fn usual(options: SqliteConnectOptions) -> SqliteConnectOptions {
    options
        .foreign_keys(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Full)
        // On a Mac the usual flush stops at the memory of the disk. Other
        // systems do not know this.
        .pragma("fullfsync", "ON")
        .busy_timeout(Duration::from_secs(5))
}

async fn connect(
    pool: SqlitePoolOptions,
    options: SqliteConnectOptions,
    max_connections: u32,
) -> Result<SqlitePool, DbError> {
    let board = crate::wake::board_of(options.get_filename());
    let pool = crate::wake::listen(pool, board);
    Ok(pool
        .max_connections(max_connections)
        // A connection to a file does not go stale, and one that is being
        // checked is closed when whoever waits for it leaves.
        .test_before_acquire(false)
        .after_release(|conn, meta| Box::pin(crate::stop::clear(conn, meta)))
        .connect_with(options)
        .await?)
}

/// Apply every migration this build has and the database does not.
pub async fn migrate(pool: &SqlitePool) -> Result<(), DbError> {
    MIGRATOR.run(pool).await?;
    Ok(())
}

/// Let the database grow to `bytes` and no further. What would make it larger
/// fails with [`DbError::is_full`] and changes nothing. Call it before anybody
/// else has the pool: it takes every connection for a moment.
pub async fn limit(pool: &SqlitePool, bytes: u64) -> Result<(), DbError> {
    const NAME: &str = "max_page_count";
    let page: i64 = sqlx::query_scalar("PRAGMA page_size")
        .fetch_one(pool)
        .await?;
    let pages = (bytes / page.unsigned_abs().max(1)).to_string();
    // SQLite keeps this limit for a connection, not for the file.
    let options = pool.connect_options().as_ref().clone();
    pool.set_connect_options(options.pragma(NAME, pages.clone()));
    // A connection comes back to the pool a moment after its last use, so it is
    // waited for. Only looking for idle ones would leave it without a limit.
    let mut open = Vec::new();
    while open.len() < pool.size() as usize {
        let mut conn = pool.acquire().await?;
        let sql = format!("PRAGMA {NAME} = {pages}");
        sqlx::query(sqlx::AssertSqlSafe(sql))
            .execute(&mut *conn)
            .await?;
        open.push(conn);
    }
    Ok(())
}

/// Bytes of the database that hold something.
pub async fn used(pool: &SqlitePool) -> Result<u64, DbError> {
    let bytes: i64 = sqlx::query_scalar(
        "SELECT (page_count - freelist_count) * page_size
         FROM pragma_page_count, pragma_freelist_count, pragma_page_size",
    )
    .fetch_one(pool)
    .await?;
    Ok(bytes.unsigned_abs())
}

/// The newest migration in this build.
pub fn latest_schema() -> i64 {
    MIGRATOR.iter().map(|m| m.version).max().unwrap_or(0)
}

/// How a database compares with the migrations in this build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Schema {
    /// Newest migration already applied; 0 for a new, empty database.
    pub applied: i64,
    /// Migrations in this build that are not applied yet.
    pub pending: usize,
    /// Newest applied migration this build does not have. Set when a newer
    /// (or otherwise different) build opened the database.
    pub unknown: Option<i64>,
}

pub async fn schema(pool: &SqlitePool) -> Result<Schema, DbError> {
    let table: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = '_sqlx_migrations'",
    )
    .fetch_optional(pool)
    .await?;
    let applied: Vec<i64> = if table.is_some() {
        sqlx::query_scalar("SELECT version FROM _sqlx_migrations")
            .fetch_all(pool)
            .await?
    } else {
        Vec::new()
    };
    Ok(Schema {
        applied: applied.iter().copied().max().unwrap_or(0),
        pending: MIGRATOR
            .iter()
            .filter(|m| !applied.contains(&m.version))
            .count(),
        unknown: applied
            .iter()
            .copied()
            .filter(|v| !MIGRATOR.version_exists(*v))
            .max(),
    })
}

/// Write a consistent copy of the database to `dest`, which must not exist.
/// Works while other connections read and write. Ends soon when this is dropped;
/// what is in `dest` by then is no database.
pub async fn copy_into(pool: &SqlitePool, dest: &Path) -> Result<(), DbError> {
    let path = dest
        .to_str()
        .filter(|p| !p.contains('\0'))
        .ok_or_else(|| sqlx::Error::Protocol("database path is not valid UTF-8".into()))?;
    // SQLite does not bind `VACUUM INTO` filenames. The path is valid UTF-8
    // without NUL, and quotes are escaped.
    let sql = format!("VACUUM INTO '{}'", path.replace('\'', "''"));
    let mut conn = pool.acquire().await?;
    let watch = crate::stop::Watch::over(&mut conn).await?;
    sqlx::query(sqlx::AssertSqlSafe(sql))
        .execute(&mut *conn)
        .await?;
    watch.done(&mut conn).await
}

/// Read a database file nobody else uses and report its schema. Fails when
/// the file is not a SQLite database or is damaged.
pub async fn inspect(file: &Path) -> Result<Schema, DbError> {
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(file)
                .immutable(true)
                .read_only(true),
        )
        .await?;
    let verdict: String = sqlx::query_scalar("PRAGMA quick_check(1)")
        .fetch_one(&pool)
        .await?;
    if verdict != "ok" {
        return Err(sqlx::Error::Protocol(verdict).into());
    }
    let schema = schema(&pool).await?;
    pool.close().await;
    Ok(schema)
}

/// Delete every session, reset link, open invite, connected app, preview link
/// and started passkey sign-in from a database file nobody else uses, of this or
/// an older version. What was ended since the file was written would otherwise work
/// again. For the same reason nothing goes live now whose time has passed:
/// somebody may have called it off, and whoever planned it is told. And nothing
/// is sent that was waiting: most of it was sent since, or its reader has left.
pub async fn end_access(file: &Path) -> Result<(), DbError> {
    let mut conn = SqliteConnectOptions::new()
        .filename(file)
        .synchronous(SqliteSynchronous::Full)
        .connect()
        .await?;
    for (table, delete) in [
        ("sessions", "DELETE FROM sessions"),
        ("password_resets", "DELETE FROM password_resets"),
        ("reset_mails", "DELETE FROM reset_mails"),
        // Nobody was let in here.
        (
            "support_visits",
            "UPDATE support_visits SET token_hash = NULL, until = 0 WHERE ended_at IS NULL",
        ),
        // A site that was closed to be moved is open where it arrives.
        ("meta", "DELETE FROM meta WHERE key IN ('switch', 'last_backup')"),
        ("invites", "DELETE FROM invites WHERE used_at IS NULL"),
        ("challenges", "DELETE FROM challenges"),
        // Two websites with one secret would both be the same location.
        (
            "brand_homes",
            "UPDATE brand_homes SET sealed_token = '', ask_at = NULL,
                 trouble = 'This website was put in place from a backup. Ask head office for a new invitation.'",
        ),
        ("sso_attempts", "DELETE FROM sso_attempts"),
        ("ai_connections", "DELETE FROM ai_connections"),
        ("ai_codes", "DELETE FROM ai_codes"),
        ("preview_links", "DELETE FROM preview_links"),
        // What they say is in the editor too.
        (
            "mail_outbox",
            "DELETE FROM mail_outbox WHERE status = 'pending'",
        ),
        // Somebody can send these again from the list.
        (
            "webhook_deliveries",
            "UPDATE webhook_deliveries SET status = 'failed', error = 'a backup was restored',
                 completed_at = unixepoch() * 1000 WHERE status = 'pending'",
        ),
        (
            "schedules",
            "UPDATE schedules SET status = 'stale', reason = 'a backup was restored after that time'
             WHERE status = 'pending' AND due_at <= unixepoch() * 1000",
        ),
        (
            "releases",
            "UPDATE releases SET state = 'open', reason = 'a backup was restored after that time'
             WHERE state = 'planned' AND due_at <= unixepoch() * 1000",
        ),
        // Its name up to version 33 of the schema, with no place for a reason at
        // first. Migration 66 reads the list and gives them the one above.
        (
            "page_schedules",
            "CREATE TABLE restored_schedules AS SELECT page_id FROM page_schedules
             WHERE status = 'pending' AND due_at <= unixepoch() * 1000;
             UPDATE page_schedules SET status = 'stale'
             WHERE page_id IN (SELECT page_id FROM restored_schedules)",
        ),
    ] {
        let known: Option<i64> =
            sqlx::query_scalar("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?")
                .bind(table)
                .fetch_optional(&mut conn)
                .await?;
        if known.is_some() {
            sqlx::raw_sql(delete).execute(&mut conn).await?;
        }
    }
    conn.close().await?;
    Ok(())
}

/// One value of `meta` in a file that a server may have open. `None` also when
/// there is no such file, or it is from before that table.
pub async fn peek(file: &Path, key: &str) -> Option<String> {
    let mut conn = SqliteConnectOptions::new()
        .filename(file)
        .read_only(true)
        .busy_timeout(Duration::from_secs(5))
        .disable_statement_logging()
        .connect()
        .await
        .ok()?;
    let value = sqlx::query_scalar("SELECT value FROM meta WHERE key = ?")
        .bind(key)
        .fetch_optional(&mut conn)
        .await;
    let _ = conn.close().await;
    value.ok().flatten()
}

/// Whether another connection has the database file open. A connection in WAL
/// mode keeps a shared lock for as long as it lives, so an exclusive lock can
/// only be taken when there is none. A file SQLite cannot read counts as not
/// in use.
pub async fn in_use(file: &Path) -> bool {
    let opened = SqliteConnectOptions::new()
        .filename(file)
        .locking_mode(SqliteLockingMode::Exclusive)
        .busy_timeout(Duration::from_millis(200))
        .disable_statement_logging()
        .connect()
        .await;
    let result = match opened {
        Ok(mut conn) => {
            let read = sqlx::query("SELECT COUNT(*) FROM sqlite_master")
                .execute(&mut conn)
                .await;
            let _ = conn.close().await;
            read.map(|_| ())
        }
        Err(e) => Err(e),
    };
    matches!(result, Err(sqlx::Error::Database(e)) if is_busy(e.code().as_deref()))
}

/// `SQLITE_BUSY` (5) or `SQLITE_LOCKED` (6), extended codes included.
pub(crate) fn is_busy(code: Option<&str>) -> bool {
    code.and_then(|c| c.parse::<i64>().ok())
        .is_some_and(|c| matches!(c & 0xff, 5 | 6))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::AssertSqlSafe;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "gesso-open-{tag}-{}",
                gesso_core::content::new_id()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[tokio::test]
    async fn a_commit_is_on_the_disk() {
        let dir = TempDir::new("flush");
        let pool = open(&Database::File(dir.0.join("gesso.db")), true).await;
        let pool = pool.unwrap();
        for (pragma, expected) in [("synchronous", 2), ("fullfsync", 1)] {
            let asked = AssertSqlSafe(format!("PRAGMA {pragma}"));
            let set: i64 = sqlx::query_scalar(asked).fetch_one(&pool).await.unwrap();
            assert_eq!(set, expected, "{pragma}");
        }
    }

    /// What a commit costs with and without the flush: `cargo test --release
    /// -p gesso-db --lib what_a_flush_costs -- --ignored --nocapture`.
    #[tokio::test]
    #[ignore = "a measurement"]
    async fn what_a_flush_costs() {
        use std::time::Instant;
        let draft = "x".repeat(20_000);
        for (name, level, whole) in [
            ("NORMAL", "NORMAL", "OFF"),
            ("FULL", "FULL", "OFF"),
            ("FULL with fullfsync", "FULL", "ON"),
        ] {
            let dir = TempDir::new("cost");
            let db = Database::File(dir.0.join("gesso.db"));
            let options = usual(db.options().unwrap().create_if_missing(true))
                .pragma("synchronous", level)
                .pragma("fullfsync", whole);
            let mut conn = options.connect().await.unwrap();
            let table = "CREATE TABLE drafts (id INTEGER PRIMARY KEY, text TEXT)";
            sqlx::query(table).execute(&mut conn).await.unwrap();
            let mut took = Vec::new();
            for id in 0..500 {
                let began = Instant::now();
                sqlx::query("INSERT OR REPLACE INTO drafts VALUES (?, ?)")
                    .bind(id % 50)
                    .bind(&draft)
                    .execute(&mut conn)
                    .await
                    .unwrap();
                took.push(began.elapsed());
            }
            took.sort_unstable();
            println!("{name}: median {:?}, 95 % {:?}", took[250], took[475]);
        }
    }

    #[test]
    fn windows_paths_are_not_read_as_urls() {
        // `canonicalize` on Windows returns this form. As part of a URL the
        // text after `?` would be taken for connection parameters.
        for path in [
            r"\\?\C:\Users\ada\data\gesso.db",
            r"C:\Users\Ada Lovelace\100% data\gesso.db",
            r"\\server\share\gesso.db",
            "/srv/what?/data#1/gesso.db",
        ] {
            let db = Database::File(PathBuf::from(path));
            assert_eq!(db.options().unwrap().get_filename(), Path::new(path));
            assert_eq!(db.file().as_deref(), Some(Path::new(path)));
            assert!(!db.in_memory());
        }
    }

    #[test]
    fn urls_keep_working() {
        let url = |s: &str| Database::Url(s.into());
        assert_eq!(
            url("sqlite:///srv/gesso/gesso.db?mode=rwc").file(),
            Some(PathBuf::from("/srv/gesso/gesso.db"))
        );
        assert_eq!(
            url("sqlite://gesso.db").file(),
            Some(PathBuf::from("gesso.db"))
        );
        assert_eq!(url("sqlite::memory:").file(), None);
        assert_eq!(url("sqlite://x?mode=memory").file(), None);
    }

    /// Readers on several connections do not wait for a lock around numbers that
    /// nobody reads, and a query keeps its plan. See .cargo/config.toml.
    #[tokio::test]
    async fn sqlite_is_built_for_several_readers_and_for_queries_that_come_again() {
        let pool = crate::test_pool().await;
        let options: Vec<String> = sqlx::query_scalar("PRAGMA compile_options")
            .fetch_all(&pool)
            .await
            .unwrap();
        for wanted in ["DEFAULT_MEMSTATUS=0", "ENABLE_QPSG"] {
            assert!(options.iter().any(|one| one == wanted), "{options:?}");
        }
    }

    #[tokio::test]
    async fn opens_a_file_whose_folder_contains_url_characters() {
        let tmp = TempDir::new("chars");
        // Windows has no names with a question mark.
        let odd = if cfg!(windows) { "what" } else { "what?" };
        let dir = tmp.0.join(odd).join("100% #1");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("gesso.db");
        let pool = open(&Database::File(file.clone()), true).await.unwrap();
        migrate(&pool).await.unwrap();
        pool.close().await;
        assert!(file.is_file());
    }

    #[tokio::test]
    async fn a_limited_database_stops_growing_on_every_connection() {
        let tmp = TempDir::new("limit");
        // On a slow computer several are open before the first one is back. There
        // has to be room for one more, or it is waited for in vain.
        let pool = open_for(&Database::File(tmp.0.join("gesso.db")), true, 50)
            .await
            .unwrap();
        sqlx::query("CREATE TABLE t (b BLOB)")
            .execute(&pool)
            .await
            .unwrap();
        limit(&pool, 1024 * 1024).await.unwrap();
        // They come back to the pool a moment after they were used.
        while pool.num_idle() < pool.size() as usize {
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
        }
        // All there are, and one that is opened after the limit was set.
        let known = pool.size();
        let mut held = Vec::new();
        for _ in 0..=known {
            let mut conn = pool.acquire().await.unwrap();
            let pages: i64 = sqlx::query_scalar("PRAGMA max_page_count")
                .fetch_one(&mut *conn)
                .await
                .unwrap();
            assert_eq!(pages, 256);
            held.push(conn);
        }
        assert_eq!(pool.size(), known + 1);
        drop(held);
        let fill = "INSERT INTO t VALUES (zeroblob(100000))";
        let mut stored = 0;
        let full = loop {
            match sqlx::query(fill).execute(&pool).await {
                Ok(_) => stored += 1,
                Err(e) => break DbError::from(e),
            }
            assert!(stored < 11, "no limit");
        };
        assert!(full.is_full(), "{full}");
        let used = used(&pool).await.unwrap();
        assert!((900_000..=1024 * 1024).contains(&used), "{used}");
        let one_more = sqlx::query(fill).execute(&pool).await.unwrap_err();
        assert!(DbError::from(one_more).is_full());
    }

    #[tokio::test]
    async fn a_connection_in_use_is_waited_for_and_limited() {
        let tmp = TempDir::new("limit-busy");
        let pool = open(&Database::File(tmp.0.join("gesso.db")), true)
            .await
            .unwrap();
        let mut busy = pool.acquire().await.unwrap();
        sqlx::query("CREATE TEMP TABLE this_one (a)")
            .execute(&mut *busy)
            .await
            .unwrap();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            drop(busy);
        });
        limit(&pool, 1024 * 1024).await.unwrap();
        while pool.num_idle() < pool.size() as usize {
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
        }
        let (mut held, mut found) = (Vec::new(), false);
        for _ in 0..pool.size() {
            let mut conn = pool.acquire().await.unwrap();
            let (pages, this): (i64, bool) = sqlx::query_as(
                "SELECT max_page_count, EXISTS (SELECT 1 FROM temp.sqlite_schema) FROM pragma_max_page_count",
            )
            .fetch_one(&mut *conn)
            .await
            .unwrap();
            assert_eq!(pages, 256);
            found |= this;
            held.push(conn);
        }
        assert!(found, "the busy one is among them");
    }

    #[tokio::test]
    async fn schema_tells_new_current_old_and_newer_apart() {
        let tmp = TempDir::new("schema");
        let db = Database::File(tmp.0.join("gesso.db"));
        assert!(open(&db, false).await.is_err(), "must not create the file");
        let pool = open(&db, true).await.unwrap();
        let fresh = schema(&pool).await.unwrap();
        assert_eq!((fresh.applied, fresh.unknown), (0, None));
        assert_eq!(fresh.pending, MIGRATOR.iter().count());

        migrate(&pool).await.unwrap();
        let current = schema(&pool).await.unwrap();
        assert_eq!(
            current,
            Schema {
                applied: latest_schema(),
                pending: 0,
                unknown: None
            }
        );

        sqlx::query("DELETE FROM _sqlx_migrations WHERE version = ?")
            .bind(latest_schema())
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(schema(&pool).await.unwrap().pending, 1);

        sqlx::query(
            "INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time)
             VALUES (9999, 'future', 1, x'00', 0)",
        )
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(schema(&pool).await.unwrap().unknown, Some(9999));
    }

    #[tokio::test]
    async fn copy_is_a_complete_database_and_inspect_reads_it() {
        let tmp = TempDir::new("copy");
        let pool = open(&Database::File(tmp.0.join("gesso.db")), true)
            .await
            .unwrap();
        migrate(&pool).await.unwrap();
        let copy = tmp.0.join("it's a copy.db");
        copy_into(&pool, &copy).await.unwrap();
        assert_eq!(inspect(&copy).await.unwrap().applied, latest_schema());
        assert!(copy_into(&pool, &copy).await.is_err(), "never overwrites");

        std::fs::write(tmp.0.join("junk.db"), b"not a database, just some text").unwrap();
        assert!(inspect(&tmp.0.join("junk.db")).await.is_err());
    }

    #[tokio::test]
    async fn an_open_database_is_in_use_until_it_is_closed() {
        let tmp = TempDir::new("use");
        let file = tmp.0.join("gesso.db");
        let pool = open(&Database::File(file.clone()), true).await.unwrap();
        migrate(&pool).await.unwrap();
        assert!(in_use(&file).await);
        pool.close().await;
        assert!(!in_use(&file).await);
        std::fs::write(&file, b"garbage").unwrap();
        assert!(!in_use(&file).await, "a damaged file can still be replaced");
    }
}
