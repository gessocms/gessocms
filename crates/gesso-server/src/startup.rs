//! What happens between reading the flags and accepting traffic, and the
//! wording of everything that can go wrong on the way.

use crate::backup;
use crate::config::{Config, LogFormat, DEFAULT_ORIGIN};
use crate::datadir::{self, DataLock, LockError};
use crate::http::AppState;
use crate::secretbox;
use gesso_db::DbError;
use sqlx::SqlitePool;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Write to stderr, or not: it can be a file on a full disk, or a pipe whose
/// reader has gone. `eprintln!` would end the thread then.
pub(crate) fn tell(text: std::fmt::Arguments<'_>) {
    let _ = writeln!(io::stderr(), "{text}");
}

/// A problem worded for the person who ran the command: what is wrong, and
/// what to do about it, on one line.
#[derive(Debug, thiserror::Error)]
#[error("{text}")]
pub struct Problem {
    text: String,
    /// It goes away once the disk has space.
    is_room: bool,
}

impl Problem {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            text: message.into(),
            is_room: false,
        }
    }

    fn about_room(self, is_room: bool) -> Self {
        Self { is_room, ..self }
    }
}

/// Copies made before an upgrade, newest kept.
const KEEP_SNAPSHOTS: usize = 3;
const SNAPSHOT_PREFIX: &str = "pre-upgrade-";
const SNAPSHOT_SUFFIX: &str = ".db";

/// Create the data directory, keep other users out, and make this process its
/// only user. Finishes a restore that was cut short.
pub fn claim_data_dir(config: &Config) -> Result<DataLock, Problem> {
    let dir = &config.data_dir;
    datadir::create_private(dir).map_err(|e| data_dir_problem(dir, &e))?;
    let lock = datadir::lock(dir).map_err(|e| match e {
        LockError::Held => in_use(dir),
        LockError::Io(e) => data_dir_problem(dir, &e),
    })?;
    backup::erase::finish_interrupted(config).map_err(|e| {
        Problem::new(format!(
            "everything in {} is being deleted, and that could not be finished: {e}",
            dir.display()
        ))
    })?;
    if let Some(report) =
        backup::restore::finish_interrupted(dir).map_err(|e| Problem::new(e.to_string()))?
    {
        tracing::warn!(
            previous = %report.display(),
            "finished a restore that had been interrupted; the previous data was kept"
        );
    }
    config
        .ensure_data_dirs()
        .map_err(|e| data_dir_problem(dir, &e))?;
    backup::clear_up(config);
    Ok(lock)
}

/// The site for a command that works on it while Gesso does not run. It holds
/// the lock of [`claim_data_dir`].
pub(crate) async fn open_alone(
    config: &mut Config,
) -> Result<AppState, Box<dyn std::error::Error>> {
    let keys = secretbox::load(config)?;
    let pool = open_database(config).await?;
    secretbox::migrate(&pool, &keys).await?;
    config.secret = Some(keys.current);
    Ok(AppState::new(config, pool))
}

fn in_use(dir: &Path) -> Problem {
    let who = datadir::lock_holder(dir)
        .map(|pid| format!(" (process {pid})"))
        .unwrap_or_default();
    Problem::new(format!(
        "another Gesso{who} is already using {}. Stop it first, or choose another folder with --data-dir",
        dir.display()
    ))
}

fn data_dir_problem(dir: &Path, e: &io::Error) -> Problem {
    let dir = dir.display();
    Problem::new(match e.kind() {
        io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => format!(
            "cannot write to the data folder {dir} ({}). Give the user that runs Gesso write access, or choose another folder with --data-dir",
            plain(e)
        ),
        io::ErrorKind::NotADirectory | io::ErrorKind::AlreadyExists => {
            format!("{dir} is a file, not a folder. Choose another folder with --data-dir")
        }
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => {
            format!("the disk that holds the data folder {dir} is full. Free some space and start again")
        }
        _ => format!("cannot use the data folder {dir}: {}", plain(e)),
    })
    .about_room(is_full(e))
}

/// Whether a start that ended with this would go on if the disk had space.
pub(crate) fn is_about_room(config: &Config, e: &(dyn std::error::Error + 'static)) -> bool {
    let of_database = |e: &DbError| {
        let code = or_full(code_of(e), || lacks_room(&config.data_dir));
        e.is_full() || code == Some(13)
    };
    e.downcast_ref::<Problem>().is_some_and(|e| e.is_room)
        || e.downcast_ref::<DbError>().is_some_and(of_database)
        || e.downcast_ref::<io::Error>().is_some_and(is_full)
}

/// A start writes less than this before it can answer.
const ROOM: usize = 1024 * 1024;

/// Write as much as a start needs, and take it away again. A small file or a
/// folder can still fit on a disk where the database does not open.
pub(crate) fn try_room(dir: &Path) -> io::Result<()> {
    let path = backup::child_temp(dir, "room").map_err(|e| io::Error::other(e.to_string()))?;
    let path = backup::RemoveOnDrop(path);
    let mut file = fs::File::create_new(&path.0)?;
    file.write_all(&vec![1; ROOM])?;
    file.sync_all()
}

fn lacks_room(dir: &Path) -> bool {
    try_room(dir).is_err_and(|e| is_full(&e))
}

pub(crate) fn is_full(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded
    )
}

pub(crate) fn warn_full(place: &Path) {
    tracing::error!(
        place = %place.display(),
        "the disk is full. Nothing can be saved or published until there is space again"
    );
}

/// What a start would write down and can do without for once: with a full disk
/// the site is still shown.
pub(crate) fn unless_full(done: Result<(), gesso_db::DbError>) -> Result<(), gesso_db::DbError> {
    match done {
        Err(e) if e.is_full() => {
            tracing::error!("the disk is full: a step of the start was left out");
            Ok(())
        }
        done => done,
    }
}

/// The operating system's words without Rust's `(os error 13)`.
pub fn plain(e: &io::Error) -> String {
    let text = e.to_string();
    let text = text.split(" (os error").next().unwrap_or(&text);
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_lowercase().chain(chars).collect(),
        None => "unknown error".into(),
    }
}

/// An error on one line, for the terminal and for log collectors.
pub fn one_line(e: &dyn std::error::Error) -> String {
    e.to_string()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// `meta` key: the origin of the last start, for commands run in a shell that
/// does not have the service's settings.
pub(crate) const ORIGIN: &str = "origin";

pub async fn remember_origin(config: &Config, pool: &SqlitePool) {
    let known = gesso_db::meta::get(pool, ORIGIN).await.ok().flatten();
    if known.as_deref() != Some(&config.origin) {
        let done = async {
            let mut turn = gesso_db::turn(pool).await?;
            gesso_db::meta::set(&mut *turn, ORIGIN, Some(&config.origin)).await
        };
        if let Err(e) = done.await {
            tracing::warn!("could not store the site address: {e}");
        }
    }
}

/// What people type to reach this install: the configured origin, else the
/// one the server last ran with.
pub async fn known_origin(config: &Config, pool: &SqlitePool) -> String {
    let stored = match config.origin == DEFAULT_ORIGIN {
        true => gesso_db::meta::get(pool, ORIGIN).await.ok().flatten(),
        false => None,
    };
    let origin = stored.as_deref().unwrap_or(&config.origin);
    origin.trim_end_matches('/').to_owned()
}

/// While nobody owns this install, say where to go and which token to use.
/// Only the terminal (or the service log) gets the token.
pub async fn greet_first_owner(config: &Config, state: &AppState) {
    if !matches!(gesso_db::users::count(&state.pool).await, Ok(0)) {
        return;
    }
    let url = format!("{}/editor/", config.origin.trim_end_matches('/'));
    match (config.log_format, state.auth.setup.announce()) {
        (LogFormat::Json, Some((token, _))) => {
            tracing::warn!(url, setup_token = token, "no owner yet; create one");
        }
        (LogFormat::Json, None) => tracing::warn!(url, "no owner yet; create one"),
        (LogFormat::Text, announced) => {
            tell(format_args!(
                "\n  Nobody owns this Gesso yet. Create the owner account at {url}"
            ));
            match announced {
                Some((token, true)) => tell(format_args!("  Setup token: {token}\n")),
                Some((token, false)) => {
                    tell(format_args!(
                        "  Setup token, needed only from another computer: {token}\n"
                    ));
                }
                None => tell(format_args!(
                    "  It asks for the setup token in GESSO_SETUP_TOKEN.\n"
                )),
            }
        }
    }
}

pub fn listen_problem(addr: std::net::SocketAddr, e: &io::Error) -> Problem {
    let port = addr.port();
    Problem::new(match e.kind() {
        io::ErrorKind::AddrInUse => format!(
            "port {port} is already in use. Stop the program that uses it, or choose another port with --addr {}",
            std::net::SocketAddr::new(addr.ip(), port.checked_add(1).unwrap_or(4848))
        ),
        io::ErrorKind::PermissionDenied => format!(
            "not allowed to listen on {addr}. Ports below 1024 usually need extra rights; use --addr with a port such as 4848 and put a reverse proxy in front"
        ),
        io::ErrorKind::AddrNotAvailable => format!(
            "this machine has no address {}. Use --addr 127.0.0.1:{port} for this computer only, or 0.0.0.0:{port} for every network",
            addr.ip()
        ),
        _ => format!("cannot listen on {addr}: {}", plain(e)),
    })
}

/// Open the database for the server or a command that holds the data lock:
/// create it if needed, and bring it up to date after making a copy.
pub async fn open_database(config: &Config) -> Result<SqlitePool, Problem> {
    let db = config.database();
    if let Some(file) = db.file() {
        datadir::protect_database(&file).map_err(|e| {
            let folder = file.parent().unwrap_or(&config.data_dir);
            data_dir_problem(folder, &e)
        })?;
    }
    let pool = gesso_db::open::open_for(&db, true, config.public_api.connections())
        .await
        .map_err(|e| database_problem(config, &e))?;
    upgrade(config, &pool).await?;
    Ok(pool)
}

/// Open an existing database for a command that can run beside the server.
/// Upgrades it only when no server is running.
pub async fn open_existing(config: &Config) -> Result<SqlitePool, Problem> {
    let db = config.database();
    if let Some(file) = db.file() {
        if !file.is_file() {
            return Err(Problem::new(format!(
                "there is no database at {}. Point --data-dir at the folder Gesso uses",
                file.display()
            )));
        }
    }
    backup::restore::refuse_if_interrupted(&config.data_dir)
        .map_err(|e| Problem::new(e.to_string()))?;
    let pool = gesso_db::open::open(&db, false)
        .await
        .map_err(|e| database_problem(config, &e))?;
    let schema = gesso_db::open::schema(&pool)
        .await
        .map_err(|e| database_problem(config, &e))?;
    if schema.pending == 0 && schema.unknown.is_none() {
        return Ok(pool);
    }
    let _lock = datadir::lock(&config.data_dir).map_err(|e| match e {
        LockError::Held => Problem::new(format!(
            "the Gesso running on {} is a different version from this one. Use the same version for both, or stop it first",
            config.data_dir.display()
        )),
        LockError::Io(e) => data_dir_problem(&config.data_dir, &e),
    })?;
    upgrade(config, &pool).await?;
    Ok(pool)
}

async fn upgrade(config: &Config, pool: &SqlitePool) -> Result<(), Problem> {
    let schema = gesso_db::open::schema(pool)
        .await
        .map_err(|e| database_problem(config, &e))?;
    if let Some(found) = schema.unknown {
        pool.close().await;
        return Err(newer_database(config, found));
    }
    if schema.pending == 0 {
        return Ok(());
    }
    let latest = gesso_db::open::latest_schema();
    if schema.applied > 0 && config.database().file().is_some() {
        let copy = snapshot(config, pool, schema.applied).await?;
        tracing::info!(
            from = schema.applied,
            to = latest,
            copy = %copy.display(),
            "upgrading the database; a copy of the old one was kept"
        );
    }
    gesso_db::open::migrate(pool)
        .await
        .map_err(|e| database_problem(config, &e))
}

/// Copy the database into `backups/` before an upgrade changes it.
async fn snapshot(config: &Config, pool: &SqlitePool, schema: i64) -> Result<PathBuf, Problem> {
    let dir = backup::backups_dir(config);
    let failed = |why: String| {
        Problem::new(format!(
            "could not copy the database to {} before upgrading it ({why}), so nothing was changed. Check free space and write access, then start again",
            dir.display()
        ))
    };
    datadir::create_private(&dir).map_err(|e| failed(plain(&e)).about_room(is_full(&e)))?;
    let name = format!(
        "{SNAPSHOT_PREFIX}{}-schema{schema}{SNAPSHOT_SUFFIX}",
        datadir::stamp(gesso_db::now_ms())
    );
    let path = dir.join(name);
    let partial = backup::RemoveOnDrop(
        backup::child_temp(&dir, "snapshot").map_err(|e| failed(e.to_string()))?,
    );
    gesso_db::open::copy_into(pool, &partial.0)
        .await
        .map_err(|e| failed(reason(&e)).about_room(e.is_full()))?;
    datadir::restrict_file(&partial.0)
        .and_then(|()| datadir::open_to_sync(&partial.0)?.sync_all())
        .and_then(|()| fs::rename(&partial.0, &path))
        .and_then(|()| datadir::sync_dir(&dir))
        .map_err(|e| failed(plain(&e)).about_room(is_full(&e)))?;
    for old in others(snapshots(&dir), &path).skip(KEEP_SNAPSHOTS - 1) {
        let _ = fs::remove_file(old.path);
    }
    Ok(path)
}

/// All but `new`, the newest first. Those with a later date than it were made
/// while the clock was ahead: they come last, so that none takes the place of a
/// real one.
fn others(mut all: Vec<Snapshot>, new: &Path) -> impl Iterator<Item = Snapshot> {
    all.retain(|one| one.path != new);
    all.sort_by_key(|one| one.path.as_path() > new);
    all.into_iter()
}

/// How far a date may be ahead of the clock before somebody has to look: two
/// computers are not further apart than this.
const AHEAD_MS: i64 = 10 * 60_000;

/// Say so when something here is dated later than now: the clock was wrong
/// then, or is wrong now. Nothing is changed.
pub async fn warn_about_the_clock(config: &Config, pool: &SqlitePool) {
    let now = gesso_db::now_ms();
    let newest = gesso_db::meta::newest_entry(pool, i64::MAX).await;
    let files = fs::read_dir(backup::backups_dir(config));
    let files = files.into_iter().flatten().filter_map(|entry| {
        let changed = entry.ok()?.metadata().ok()?.modified().ok()?;
        let since = changed.duration_since(std::time::UNIX_EPOCH).ok()?;
        i64::try_from(since.as_millis()).ok()
    });
    let Some(newest) = newest.unwrap_or_default().into_iter().chain(files).max() else {
        return;
    };
    if newest > now + AHEAD_MS {
        tracing::warn!(
            newest = %datadir::readable_time(newest),
            now = %datadir::readable_time(now),
            "the data holds entries or copies dated later than now. The clock of this computer was \
             ahead, or it is wrong now: check it. Versions, backups and their clean-up go by the \
             time of today"
        );
    }
}

/// Saved secrets were plain text until this start, and they still are in the
/// copies made before the upgrade.
pub fn warn_about_copies(config: &Config) {
    let copies = snapshots(&backup::backups_dir(config));
    if copies.is_empty() {
        return;
    }
    let paths: Vec<_> = copies
        .iter()
        .map(|c| c.path.display().to_string())
        .collect();
    tracing::warn!(
        copies = %paths.join(", "),
        "saved passwords and API keys are encrypted now, but these copies made before the \
         upgrade still hold them as plain text. Delete the copies once this version works for \
         you, or replace the passwords and keys"
    );
}

struct Snapshot {
    path: PathBuf,
    schema: i64,
}

/// Copies made before upgrades, newest first.
fn snapshots(dir: &Path) -> Vec<Snapshot> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(|e| e.ok()?.file_name().into_string().ok())
                .filter(|n| snapshot_schema(n).is_some())
                .collect()
        })
        .unwrap_or_default();
    names.sort_unstable_by(|a, b| b.cmp(a));
    names
        .into_iter()
        .filter_map(|name| {
            Some(Snapshot {
                schema: snapshot_schema(&name)?,
                path: dir.join(name),
            })
        })
        .collect()
}

/// `pre-upgrade-20261222-101502-schema25.db` → 25.
fn snapshot_schema(name: &str) -> Option<i64> {
    name.strip_prefix(SNAPSHOT_PREFIX)?
        .strip_suffix(SNAPSHOT_SUFFIX)?
        .split_once("-schema")?
        .1
        .parse()
        .ok()
}

fn newer_database(config: &Config, found: i64) -> Problem {
    let known = gesso_db::open::latest_schema();
    let version = gesso_core::VERSION;
    let mut text = if found > known {
        format!(
            "this data was last used by a newer Gesso (database version {found}; Gesso {version} knows up to {known}). Install the newer Gesso again"
        )
    } else {
        format!(
            "this data was last used by a different build of Gesso (it has database step {found}, which Gesso {version} does not). Use that build again"
        )
    };
    let usable = snapshots(&backup::backups_dir(config))
        .into_iter()
        .find(|s| s.schema <= known);
    if let Some(copy) = usable {
        text.push_str(&format!(
            ", or go back to the copy made before that upgrade: gesso restore --data-dir \"{}\" \"{}\"",
            config.data_dir.display(),
            copy.path.display()
        ));
    }
    Problem::new(text)
}

/// What the driver said, without the layers around it.
pub(crate) fn reason(e: &DbError) -> String {
    match e {
        DbError::Sqlx(sqlx::Error::Io(e)) => plain(e),
        DbError::Sqlx(sqlx::Error::Database(e)) => e.message().to_owned(),
        DbError::Sqlx(e) => e.to_string(),
        DbError::Migrate(e) => e.to_string(),
        e => e.to_string(),
    }
}

/// SQLite says no more than that it cannot make or shorten its files beside the
/// database. On a full disk that is the reason.
fn or_full(code: Option<i64>, is_full: impl Fn() -> bool) -> Option<i64> {
    match code {
        Some(10 | 14) if is_full() => Some(13),
        code => code,
    }
}

/// What SQLite says went wrong.
fn code_of(e: &DbError) -> Option<i64> {
    let DbError::Sqlx(sqlx::Error::Database(e)) = e else {
        return None;
    };
    let code = e.code().and_then(|c| c.parse::<i64>().ok());
    code.map(|c| c & 0xff)
}

fn database_problem(config: &Config, e: &DbError) -> Problem {
    let place = match config.database().file() {
        Some(file) => file.display().to_string(),
        None => "the database".into(),
    };
    let code = or_full(code_of(e), || lacks_room(&config.data_dir));
    let is_room = code == Some(13);
    Problem::new(match (code, e) {
        (Some(5 | 6), _) => format!(
            "{place} is locked by another program. Close it, or stop the other Gesso, and start again"
        ),
        (Some(8 | 14 | 3), _) => format!(
            "cannot open {place} for writing. Check that the folder exists and that the user running Gesso can write to it"
        ),
        (Some(13), _) => {
            format!("the disk that holds {place} is full. Free some space and start again")
        }
        (Some(11 | 26), _) => format!(
            "{place} is damaged or is not a Gesso database. Restore a backup with: gesso restore --data-dir \"{}\" <archive>",
            config.data_dir.display()
        ),
        (_, DbError::Migrate(_)) => format!("could not upgrade {place}: {}", reason(e)),
        (_, DbError::Sqlx(sqlx::Error::Configuration(_))) => {
            format!("--database-url is not valid: {}", reason(e))
        }
        _ => format!("cannot open {place}: {}", reason(e)),
    })
    .about_room(is_room)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_disk_is_told_from_other_errors() {
        use io::ErrorKind::{PermissionDenied, QuotaExceeded, StorageFull};
        let full = |kind: io::ErrorKind| is_full(&kind.into());
        assert!(full(StorageFull) && full(QuotaExceeded) && !full(PermissionDenied));
        assert!(unless_full(Err(gesso_db::DbError::NotFound)).is_err());
    }

    #[test]
    fn a_full_disk_is_the_reason_for_files_that_sqlite_cannot_make() {
        assert_eq!(or_full(Some(10), || true), Some(13));
        assert_eq!(or_full(Some(14), || true), Some(13));
        assert_eq!(or_full(Some(10), || false), Some(10));
        assert_eq!(or_full(Some(26), || true), Some(26));
    }

    /// A database that may not grow answers like one on a full disk.
    #[tokio::test]
    async fn a_start_goes_on_without_what_it_cannot_write_down() {
        let pool = gesso_db::connect("sqlite::memory:").await.unwrap();
        let pages: i64 = sqlx::query_scalar("PRAGMA page_count")
            .fetch_one(&pool)
            .await
            .unwrap();
        let most = sqlx::AssertSqlSafe(format!("PRAGMA max_page_count = {pages}"));
        sqlx::query(most).execute(&pool).await.unwrap();
        let long = "x".repeat(1 << 20);
        let full = gesso_db::meta::set(&pool, "long", Some(&long)).await;
        assert!(full.as_ref().is_err_and(gesso_db::DbError::is_full));
        unless_full(full).unwrap();
    }

    /// The clock was ahead when three of them were made.
    #[test]
    fn the_copy_just_made_stays_whatever_the_others_are_called() {
        let new = Path::new("/b/pre-upgrade-20261227-101500-schema25.db");
        let at = |stamp: &str| Snapshot {
            path: format!("/b/pre-upgrade-{stamp}-schema25.db").into(),
            schema: 25,
        };
        let all = [
            "20290103", "20290102", "20290101", "20261227", "20261103", "20261001",
        ];
        let all = all.map(|day| at(&format!("{day}-101500")));
        let left: Vec<PathBuf> = others(all.into(), new).map(|one| one.path).collect();
        let days = left
            .iter()
            .map(|path| path.to_str().unwrap()[15..23].to_owned());
        let days: Vec<String> = days.collect();
        let first = ["20261103", "20261001", "20290103", "20290102", "20290101"];
        assert_eq!(days, first);
    }
}
