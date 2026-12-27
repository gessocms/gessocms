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
use std::io;
use std::path::{Path, PathBuf};

/// A problem worded for the person who ran the command: what is wrong, and
/// what to do about it, on one line.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct Problem(String);

impl Problem {
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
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
            eprintln!("\n  Nobody owns this Gesso yet. Create the owner account at {url}");
            match announced {
                Some((token, true)) => eprintln!("  Setup token: {token}\n"),
                Some((token, false)) => {
                    eprintln!("  Setup token, needed only from another computer: {token}\n");
                }
                None => eprintln!("  It asks for the setup token in GESSO_SETUP_TOKEN.\n"),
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
    datadir::create_private(&dir).map_err(|e| failed(plain(&e)))?;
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
        .map_err(|e| failed(reason(&e)))?;
    datadir::restrict_file(&partial.0)
        .and_then(|()| fs::File::open(&partial.0)?.sync_all())
        .and_then(|()| fs::rename(&partial.0, &path))
        .and_then(|()| datadir::sync_dir(&dir))
        .map_err(|e| failed(plain(&e)))?;
    for old in snapshots(&dir).into_iter().skip(KEEP_SNAPSHOTS) {
        let _ = fs::remove_file(old.path);
    }
    Ok(path)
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

fn database_problem(config: &Config, e: &DbError) -> Problem {
    let place = match config.database().file() {
        Some(file) => file.display().to_string(),
        None => "the database".into(),
    };
    let code = match e {
        DbError::Sqlx(sqlx::Error::Database(e)) => e
            .code()
            .and_then(|c| c.parse::<i64>().ok())
            .map(|c| c & 0xff),
        _ => None,
    };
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
}
