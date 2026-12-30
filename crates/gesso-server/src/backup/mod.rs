//! `gesso backup` / `gesso restore`: consistent SQLite + media archives.
//!
//! Backup uses SQLite `VACUUM INTO` so a live WAL database can be snapshotted
//! without stopping the server, then packs that file with `media/` and a
//! SHA-256 manifest into a `.tar.gz`. Archives are `0600` on Unix. The key
//! that encrypts saved credentials (`secret.key`) is packed only with
//! `--include-key`. Unpacking verifies checksums and refuses path traversal and
//! symlinks. Installing an archive is in [`restore`].

mod dated;
pub(crate) mod erase;
pub(crate) mod here;
#[cfg(test)]
mod http_tests;
pub(crate) mod nightly;
pub(crate) mod restore;
mod routes;
mod shelf;
#[cfg(test)]
mod tests;
mod unfinished;

pub use erase::EraseArgs;
pub use restore::RestoreArgs;
pub use routes::router;

use crate::config::Config;
use crate::datadir::{create_private_file, restrict_dir, restrict_file, sync_dir};
use crate::http::ApiError;
use crate::secretbox::{self, KEY_FILE};
use sha2::{Digest, Sha256};
use std::cell::Cell;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use unfinished::Unfinished;

const MANIFEST_NAME: &str = "manifest.json";
const DB_NAME: &str = "gesso.db";
const MEDIA_PREFIX: &str = "media";
const MANIFEST_VERSION: u32 = 1;
/// Of an archive whose pictures are on the [`shelf`] beside it.
const NIGHTLY_VERSION: u32 = 2;
const BACKUPS_SUBDIR: &str = "backups";
const ARCHIVE_SUFFIX: &str = ".tar.gz";
const ARCHIVE_PREFIX: &str = "gesso-";
/// At the end of the name of an archive that opens the saved passwords.
const WITH_KEY: &str = "-key";
/// And of one that the server made by itself.
const NIGHTLY: &str = "-nightly";
/// `meta` key: the name of the last backup, when it is one of those on this server.
const LAST_HERE: &str = "last_backup_here";

/// Flags for `gesso backup`.
#[derive(Debug, Clone, clap::Args)]
pub struct BackupArgs {
    /// Archive to write. Default: `gesso-<unix-ms>.tar.gz` in the current directory.
    #[arg(long, value_name = "FILE")]
    pub out: Option<PathBuf>,

    /// Write into this folder instead, with the date in the name, for a scheduler
    /// that runs the same command again and again. It is made when it is missing.
    #[arg(long, value_name = "FOLDER", conflicts_with = "out")]
    pub dir: Option<PathBuf>,

    /// With --dir: once the new archive is complete, remove those that this
    /// command wrote there before, except for the newest ones, so many in all.
    /// Without it nothing is removed.
    #[arg(long, value_name = "COUNT", requires = "dir",
          value_parser = clap::value_parser!(u32).range(1..))]
    pub keep: Option<u32>,

    /// Also pack `secret.key`, which opens the passwords and API keys saved in
    /// the database. Anyone who gets such an archive can read them.
    #[arg(long)]
    pub include_key: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum BackupError {
    #[error("{0}")]
    Message(String),
    /// What is wrong with an archive that cannot be read as a whole.
    #[error("the backup is damaged or incomplete ({0}). Copy it again, or use another one. Nothing was changed")]
    Damaged(String),
    #[error("{}", crate::startup::plain(.0))]
    Io(#[from] io::Error),
    #[error("database: {}", crate::startup::reason(.0))]
    Db(#[from] gesso_db::DbError),
}

/// For somebody in the editor.
pub(crate) const NO_SPACE: ApiError =
    ApiError::insufficient_storage("There is not enough space on this server for this backup.");
/// [`BackupError::Damaged`] for them.
pub(crate) const DAMAGED: &str =
    "This backup is damaged or incomplete. Download it again, or choose another one.";

/// For whoever has the file of a nightly backup, and not what is beside it.
pub(crate) const WITHOUT_PICTURES: &str = "This is the file of a nightly backup without its pictures. Download the backup under Settings, Backups on the server that made it.";

fn damaged(what: impl std::fmt::Display) -> BackupError {
    BackupError::Damaged(what.to_string())
}

#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct Manifest {
    version: u32,
    created_at: i64,
    files: Vec<ManifestFile>,
    /// What belongs to it and is not in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    beside: Option<shelf::Beside>,
    /// The pictures and files of the site are not in it, and stay as they are
    /// where it is put in place.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    database_only: bool,
    /// Pictures and files that belong to it and were missing or damaged when it
    /// was sent, by their path in the library.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    lost: Vec<String>,
}

#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct ManifestFile {
    path: String,
    sha256: String,
    size: u64,
}

/// `gesso backup`: snapshot the database and media directory.
pub async fn run_cli(config: &Config, args: BackupArgs) -> Result<(), Box<dyn std::error::Error>> {
    tokio::select! {
        done = make(config, args) => done,
        // The time limit of a scheduler, Ctrl+C, or a computer that shuts down.
        () = crate::http::shutdown_signal() => Err(Box::new(BackupError::Message(
            "stopped. Nothing unfinished stays behind, and older backups are as they were".into(),
        ))),
    }
}

async fn make(config: &Config, args: BackupArgs) -> Result<(), Box<dyn std::error::Error>> {
    let mut stuck = Vec::new();
    if let Some(dir) = &args.dir {
        let night = dated::write(config, dir, args.keep, args.include_key).await?;
        println!("wrote {}", night.written.display());
        for old in night.removed {
            println!("removed {}", old.display());
        }
        stuck = night.stuck;
    } else {
        let out = match args.out {
            Some(path) => path,
            None => PathBuf::from(format!("gesso-{}.tar.gz", gesso_db::now_ms())),
        };
        write_backup(config, &out, args.include_key, true).await?;
        println!("wrote {}", out.display());
    }
    if !args.include_key && config.data_dir.join(KEY_FILE).is_file() {
        println!(
            "{} is not in this archive. Keep a separate copy, or saved passwords and API keys \
             must be entered again after a restore on another machine.",
            config.data_dir.join(KEY_FILE).display()
        );
    }
    // The new one is good, but the folder would grow and nobody would know.
    if let Some((path, error)) = stuck.first() {
        return Err(Box::new(BackupError::Message(format!(
            "the new backup is complete, but the old one {} could not be removed ({})",
            path.display(),
            crate::startup::plain(error)
        ))));
    }
    Ok(())
}

/// Directory where the editor stores downloadable archives.
pub fn backups_dir(config: &Config) -> PathBuf {
    config.data_dir.join(BACKUPS_SUBDIR)
}

/// One archive listed from `{data_dir}/backups`.
#[derive(Debug, Clone)]
pub struct StoredBackup {
    pub id: String,
    pub filename: String,
    pub created_at: i64,
    pub bytes: u64,
    /// Whoever has it can read the saved passwords.
    pub with_key: bool,
    /// The server made it by itself, and it counts for itself.
    pub nightly: bool,
}

/// Result of verifying an archive without installing it.
#[derive(Debug, Clone)]
pub struct VerifyReport {
    pub created_at: i64,
    pub files: usize,
    pub bytes: u64,
    /// Pictures and files that belong to it and are missing or damaged, by their
    /// path in the library.
    pub lost: Vec<String>,
    /// The pictures and files of the site are not in it.
    pub database_only: bool,
}

/// Snapshot `{data_dir}/gesso.db` (or `--database-url`) and `media/` into `out`.
/// The encryption key is left out.
pub async fn backup(config: &Config, out: &Path) -> Result<(), BackupError> {
    write_backup(config, out, false, true).await
}

/// `pictures`: with the library, as everywhere but before a restore that leaves it
/// as it is.
async fn write_backup(
    config: &Config,
    out: &Path,
    include_key: bool,
    pictures: bool,
) -> Result<(), BackupError> {
    if out.as_os_str().is_empty() {
        return Err(BackupError::Message("--out must not be empty".into()));
    }
    let began = gesso_db::now_ms();
    let database = config.database();
    let db_file = database.file().ok_or_else(|| {
        BackupError::Message("backup needs a SQLite file (not an in-memory database)".into())
    })?;
    if !db_file.is_file() {
        return Err(BackupError::Message(format!(
            "no database at {}",
            db_file.display()
        )));
    }
    restore::refuse_if_interrupted(&config.data_dir)?;
    let of_data = |e: BackupError| on_full(e, &db_file);
    let of_out = |e: BackupError| on_full(e, out);
    config.ensure_data_dirs().map_err(|e| of_data(e.into()))?;
    let parent = out.parent().filter(|p| !p.as_os_str().is_empty());
    if let Some(parent) = parent {
        fs::create_dir_all(parent).map_err(|e| of_out(e.into()))?;
    }
    // Both go when this ends, or when whoever wanted the backup has left.
    let mut beside_db = Unfinished::beside(&db_file).map_err(of_data)?;
    let mut beside_out = Unfinished::beside(out).map_err(of_out)?;
    let staging_db = beside_db.file(&db_file, "vac");
    let archive_tmp = beside_out.file(out, "tar");
    let own_key = beside_out.file(out, "key");
    copy_database(&database, &staging_db)
        .await
        .map_err(of_data)?;
    let key = match include_key {
        true => {
            let key = key_for(config, &staging_db, &own_key).await;
            Some(key.map_err(of_data)?)
        }
        false => None,
    };

    let out = out.to_path_buf();
    let here = (parent == Some(backups_dir(config).as_path()))
        .then(|| parse_archive_name(out.file_name()?.to_str()?))
        .flatten()
        .map(|(id, _)| id);
    let media_dir = pictures.then(|| config.media_dir());
    let left = Left::default();
    let watch = Watch::new(&left, false);
    tokio::task::spawn_blocking(move || {
        // They are removed here, after the last byte was written to them.
        let _unfinished = (beside_db, beside_out);
        pack_snapshot(
            &staging_db,
            media_dir.as_deref(),
            &archive_tmp,
            &out,
            key.as_deref(),
            &watch,
        )
        .map_err(|e| on_full(e, &out))
    })
    .await
    .map_err(|_| BackupError::Message("backup worker failed".into()))??;
    note_backup(&database, began, here.as_deref()).await;
    Ok(())
}

/// Copy the database as it is. Migrating here would let the backup command of a
/// new version upgrade the data it is meant to protect.
async fn copy_database(database: &gesso_db::Database, to: &Path) -> Result<(), BackupError> {
    let pool = gesso_db::open::open(database, false).await?;
    let copied = gesso_db::open::copy_into(&pool, to).await;
    pool.close().await;
    Ok(copied?)
}

/// Tells the thread that packs when nobody waits for it any more.
#[derive(Default)]
struct Left(Arc<AtomicBool>);

impl Drop for Left {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

struct Watch {
    left: Arc<AtomicBool>,
    /// Rest as long as it works, for work that nobody waits for: when it
    /// rested last.
    rested: Option<Cell<Instant>>,
}

impl Watch {
    const STRETCH: Duration = Duration::from_millis(50);

    fn new(left: &Left, gentle: bool) -> Self {
        Self {
            left: Arc::clone(&left.0),
            rested: gentle.then(|| Cell::new(Instant::now())),
        }
    }

    fn look(&self) -> io::Result<()> {
        if self.left.load(Ordering::Relaxed) {
            return Err(io::Error::other("nobody waits for it any more"));
        }
        if let Some(rested) = &self.rested {
            let worked = rested.get().elapsed();
            if worked >= Self::STRETCH {
                std::thread::sleep(worked.min(Self::STRETCH * 4));
                rested.set(Instant::now());
            }
        }
        Ok(())
    }

    /// What `from` holds, for as long as somebody waits for it.
    fn over<R: Read>(&self, from: R) -> Watched<'_, R> {
        Watched(from, self)
    }
}

struct Watched<'a, R>(R, &'a Watch);

impl<R: Read> Read for Watched<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.1.look()?;
        self.0.read(buf)
    }
}

/// Says which disk is full, when that is what `error` is about.
fn on_full(error: BackupError, file: &Path) -> BackupError {
    use io::ErrorKind::{QuotaExceeded, StorageFull};
    let full = match &error {
        BackupError::Io(e) => matches!(e.kind(), StorageFull | QuotaExceeded),
        BackupError::Db(e) => e.is_full(),
        _ => false,
    };
    if !full {
        return error;
    }
    let folder = file.parent().filter(|p| !p.as_os_str().is_empty());
    BackupError::Message(format!(
        "the disk that holds {} is full, so there is no new backup. Nothing was changed. Free some space and try again",
        folder.unwrap_or(Path::new("this folder")).display()
    ))
}

/// Remove what a program left behind that was killed. Call with the data lock held.
/// Archives in other folders are not known here: the next backup there looks.
pub(crate) fn clear_up(config: &Config) {
    let backups = backups_dir(config);
    unfinished::sweep(&backups);
    if let Some(folder) = config.database().file().as_deref().and_then(Path::parent) {
        unfinished::sweep(folder);
    }
    // Only whoever has the lock writes these.
    for (folder, start) in [
        (&backups, ".gesso-verify"),
        (&backups, ".gesso-snapshot-"),
        (&config.data_dir, ".gesso-journal-"),
    ] {
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            if entry.file_name().to_string_lossy().starts_with(start) {
                let _ = match entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                    true => fs::remove_dir_all(entry.path()),
                    false => fs::remove_file(entry.path()),
                };
            }
        }
    }
}

/// The key that opens the saved passwords in `copy`: the one of this server, or
/// where that is `GESSO_SECRET`, which stays here, a new one in `fresh`.
async fn key_for(config: &Config, copy: &Path, fresh: &Path) -> Result<PathBuf, BackupError> {
    let file = config.data_dir.join(KEY_FILE);
    let secret = config.secret.as_ref().and_then(|s| s.expose());
    let Some(secret) = secret else {
        return match file.is_file() {
            true => Ok(file),
            false => Err(BackupError::Message(format!(
                "there is no {} to include. The key is GESSO_SECRET when that is set",
                file.display()
            ))),
        };
    };
    if secretbox::is_key(&file, secret) {
        return Ok(file);
    }
    let database = gesso_db::Database::File(copy.to_path_buf());
    let pool = gesso_db::open::open(&database, false).await?;
    let schema = gesso_db::open::schema(&pool).await?;
    if schema.pending > 0 || schema.unknown.is_some() {
        return Err(BackupError::Message(
            "start this version of Gesso once, then make the backup with the key".into(),
        ));
    }
    secretbox::hand_over(&pool, secret, fresh).await?;
    pool.close().await;
    Ok(fresh.to_path_buf())
}

/// Write down that there is a new backup of what was here when it `began`, for
/// whoever watches over that. `here` is its name among those on this server. It is done already, so this can only be missing
/// from the note.
async fn note_backup(database: &gesso_db::Database, began: i64, here: Option<&str>) {
    let done = async {
        let pool = gesso_db::open::open(database, false).await?;
        let now = began.to_string();
        let mut turn = gesso_db::turn(&pool).await?;
        gesso_db::meta::set(&mut *turn, crate::host::health::LAST_BACKUP, Some(&now)).await?;
        gesso_db::meta::set(&mut *turn, LAST_HERE, here).await?;
        drop(turn);
        pool.close().await;
        Ok::<_, gesso_db::DbError>(())
    };
    match done.await {
        // Whoever puts another one in place writes this down.
        Ok(()) | Err(gesso_db::DbError::Shut) => {}
        Err(error) => tracing::warn!(%error, "could not write down when this backup was made"),
    }
}

fn pack_snapshot(
    staging_db: &Path,
    media_dir: Option<&Path>,
    archive_tmp: &Path,
    out: &Path,
    key: Option<&Path>,
    watch: &Watch,
) -> Result<(), BackupError> {
    let mut files = Vec::new();
    for (name, path) in [(DB_NAME, Some(staging_db)), (KEY_FILE, key)] {
        let Some(path) = path else { continue };
        let hashed = hash(watch.over(File::open(path)?))?;
        files.push(ManifestFile {
            path: name.to_owned(),
            sha256: hex(&hashed.hash),
            size: hashed.size,
        });
    }

    let mut media = Vec::new();
    if let Some(media_dir) = media_dir.filter(|dir| dir.is_dir()) {
        collect_media(media_dir, Path::new(""), &mut media, watch)?;
    }
    for (rel, path, hashed) in &media {
        files.push(ManifestFile {
            path: format!("{MEDIA_PREFIX}/{rel}"),
            sha256: hex(&hashed.hash),
            size: hashed.size,
        });
        let _ = path;
    }

    let manifest = Manifest {
        version: MANIFEST_VERSION,
        created_at: gesso_db::now_ms(),
        files,
        beside: None,
        database_only: media_dir.is_none(),
        lost: Vec::new(),
    };
    let manifest_bytes = serde_json::to_vec_pretty(&manifest)
        .map_err(|e| BackupError::Message(format!("manifest: {e}")))?;

    {
        let file = create_private_file(archive_tmp)?;
        let enc = flate2::write::GzEncoder::new(file, flate2::Compression::default());
        let mut tar = tar::Builder::new(enc);
        // First, where the list of backups looks for it.
        if manifest.database_only {
            append_bytes(&mut tar, MANIFEST_NAME, &manifest_bytes)?;
        }
        append_file(&mut tar, staging_db, DB_NAME, watch)?;
        if let Some(key) = key {
            append_file(&mut tar, key, KEY_FILE, watch)?;
        }
        for (rel, path, _) in &media {
            let name = format!("{MEDIA_PREFIX}/{rel}");
            append_file(&mut tar, path, &name, watch)?;
        }
        if !manifest.database_only {
            append_bytes(&mut tar, MANIFEST_NAME, &manifest_bytes)?;
        }
        // Dropping the encoder would write its last bytes too, and say nothing
        // when the disk is full. Older archives may go once this one is stored.
        tar.into_inner()?.finish()?.sync_all()?;
    }
    put_beside_others(archive_tmp, out)
}

/// Give a finished archive its name.
fn put_beside_others(archive_tmp: &Path, out: &Path) -> Result<(), BackupError> {
    if out.exists() {
        return Err(BackupError::Message(format!(
            "{} already exists",
            out.display()
        )));
    }
    fs::rename(archive_tmp, out)
        .map_err(|e| BackupError::Message(format!("could not write {}: {e}", out.display())))?;
    restrict_file(out)?;
    let folder = out.parent().filter(|p| !p.as_os_str().is_empty());
    sync_dir(folder.unwrap_or(Path::new(".")))?;
    Ok(())
}

/// Extract `archive` into a temp directory, check the manifest, then delete it.
/// One that lacks pictures can still be put in place, so the report names them.
pub fn verify_archive(archive: &Path) -> Result<VerifyReport, BackupError> {
    let parent = archive
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let staging = child_temp(parent, "verify")?;
    fs::create_dir(&staging)?;
    restrict_dir(&staging)?;
    let room = Room::on(&staging, None);
    let result = unpack(archive, &staging, room).and_then(|lost| report_staging(&staging, lost));
    let _ = fs::remove_dir_all(&staging);
    result
}

fn report_staging(staging: &Path, lost: Vec<String>) -> Result<VerifyReport, BackupError> {
    let raw =
        fs::read(staging.join(MANIFEST_NAME)).map_err(|_| damaged("manifest.json is missing"))?;
    let manifest: Manifest =
        serde_json::from_slice(&raw).map_err(|_| damaged("manifest.json is not valid JSON"))?;
    let beside = manifest.beside.unwrap_or_default();
    Ok(VerifyReport {
        created_at: manifest.created_at,
        files: manifest.files.len() + beside.files,
        bytes: manifest.files.iter().map(|f| f.size).sum::<u64>() + beside.bytes,
        lost,
        database_only: manifest.database_only,
    })
}

/// Archives the editor created under `{data_dir}/backups`, newest first.
pub fn list_stored(dir: &Path) -> Result<Vec<StoredBackup>, BackupError> {
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let Some((id, created_at)) = parse_archive_name(name) else {
            continue;
        };
        let meta = match entry.metadata() {
            Ok(m) if m.is_file() => m,
            _ => continue,
        };
        out.push(StoredBackup {
            with_key: id.ends_with(WITH_KEY),
            nightly: id.ends_with(NIGHTLY),
            id,
            filename: name.to_owned(),
            created_at,
            bytes: meta.len(),
        });
    }
    out.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(b.id.cmp(&a.id)));
    Ok(out)
}

pub fn archive_path(dir: &Path, id: &str) -> Option<PathBuf> {
    let (parsed, _) = parse_archive_name(&format!("{id}{ARCHIVE_SUFFIX}"))?;
    if parsed != id {
        return None;
    }
    Some(dir.join(format!("{id}{ARCHIVE_SUFFIX}")))
}

pub fn new_archive_id(now: i64) -> String {
    format!("{ARCHIVE_PREFIX}{now}")
}

fn parse_archive_name(name: &str) -> Option<(String, i64)> {
    let stem = name.strip_suffix(ARCHIVE_SUFFIX)?;
    let rest = stem.strip_prefix(ARCHIVE_PREFIX)?;
    let rest = [WITH_KEY, NIGHTLY]
        .iter()
        .find_map(|end| rest.strip_suffix(end))
        .unwrap_or(rest);
    if rest.is_empty() || !rest.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let created_at = rest.parse().ok()?;
    if created_at < 0 {
        return None;
    }
    Some((stem.to_owned(), created_at))
}

/// Only `new` and the newest others that people made stay, `keep` in all. Those
/// with a later date than `new` were made while the clock was ahead, and go first.
pub fn prune_stored(dir: &Path, new: &str, keep: usize) -> Result<(), BackupError> {
    let mut listed = list_stored(dir)?;
    listed.retain(|one| !one.nightly);
    let Some(at) = listed.iter().position(|one| one.id == new) else {
        return Ok(());
    };
    let new = listed.remove(at);
    listed.sort_by_key(|one| one.created_at > new.created_at);
    for extra in listed.into_iter().skip(keep.saturating_sub(1)) {
        let path = dir.join(&extra.filename);
        let _ = fs::remove_file(path);
    }
    Ok(())
}

/// How much an archive may take up when it is unpacked. It says so itself, one
/// file after the other, so a small one that grows is stopped before it does.
struct Room {
    /// For pictures and files.
    media: u64,
    all: u64,
}

impl Room {
    /// A list of a million files.
    const LIST: u64 = 64 << 20;
    const KEY: u64 = 4 << 10;

    /// What is free on the disk with `folder`, less some for everybody else on
    /// it. `media` is a limit of its own.
    fn on(folder: &Path, media: Option<u64>) -> Self {
        let free = crate::host::health::disk(folder).map_or(u64::MAX, |(free, _)| free);
        Self {
            media: media.unwrap_or(u64::MAX),
            all: free - (free / 8).min(256 << 20),
        }
    }

    fn take(&mut self, name: &Path, size: u64) -> Result<(), BackupError> {
        let refuse = |text: &str| Err(BackupError::Message(text.into()));
        let list = [MANIFEST_NAME, shelf::LIST].map(Path::new).contains(&name);
        let too_large = (list && size > Self::LIST)
            || (name == Path::new(crate::secretbox::KEY_FILE) && size > Self::KEY);
        if too_large {
            return refuse("the list of files or the key in this backup is far too large");
        }
        if name.starts_with(MEDIA_PREFIX) {
            let Some(left) = self.media.checked_sub(size) else {
                return refuse(
                    "its pictures and files are more than the storage limit of this server",
                );
            };
            self.media = left;
        }
        let Some(left) = self.all.checked_sub(size) else {
            return refuse("not enough disk space to unpack the backup. Nothing was changed");
        };
        self.all = left;
        Ok(())
    }
}

/// Unpack `archive` into the empty folder `staging`, as far as there is `room`,
/// and check every file against the manifest. Returns which pictures and files are
/// lost: only those that are, or were, kept beside an archive can be.
/// Nothing is flushed to the drive: a check keeps none of it, and a restore does
/// that once for all of it, before it writes its journal.
fn unpack(archive: &Path, staging: &Path, room: Room) -> Result<Vec<String>, BackupError> {
    unpack_all(archive, staging, room).map_err(unpack_problem)
}

fn unpack_problem(e: BackupError) -> BackupError {
    use io::ErrorKind as Kind;
    match e {
        BackupError::Io(e) => match e.kind() {
            Kind::StorageFull | Kind::QuotaExceeded => BackupError::Message(
                "not enough disk space to unpack the backup. Nothing was changed".into(),
            ),
            // How the gzip and tar readers report bytes they cannot read.
            Kind::UnexpectedEof | Kind::InvalidInput | Kind::InvalidData | Kind::Other => {
                damaged(crate::startup::plain(&e))
            }
            _ => e.into(),
        },
        e => e,
    }
}

fn unpack_all(archive: &Path, staging: &Path, mut room: Room) -> Result<Vec<String>, BackupError> {
    let file = File::open(archive)?;
    let dec = flate2::read::GzDecoder::new(file);
    let mut tar = tar::Archive::new(dec);
    tar.set_preserve_permissions(false);
    tar.set_unpack_xattrs(false);
    for entry in tar.entries().map_err(damaged)? {
        let mut entry = entry.map_err(damaged)?;
        let kind = entry.header().entry_type();
        if kind.is_dir() {
            continue;
        }
        if !kind.is_file() {
            return Err(damaged("it contains a symlink, hard link, or special file"));
        }
        if entry.header().link_name().ok().flatten().is_some() {
            return Err(damaged("it contains a link"));
        }
        let rel = entry.path().map_err(damaged)?;
        let name = archive_path_ok(&rel)?;
        // The reader gives no more of an entry than this.
        room.take(Path::new(&name), entry.size())?;
        let dest = staging.join(&name);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut out = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&dest)?;
        io::copy(&mut entry, &mut out)?;
    }
    let manifest = verify_staging(staging)?;
    match manifest.version {
        NIGHTLY_VERSION => shelf::take_back(archive, staging, &mut room),
        _ => Ok(manifest.lost),
    }
}

/// The pictures and files of a nightly one are still to come from beside it.
fn verify_staging(staging: &Path) -> Result<Manifest, BackupError> {
    let manifest_path = staging.join(MANIFEST_NAME);
    let raw = fs::read(&manifest_path).map_err(|_| damaged("manifest.json is missing"))?;
    let manifest: Manifest =
        serde_json::from_slice(&raw).map_err(|_| damaged("manifest.json is not valid JSON"))?;
    if ![MANIFEST_VERSION, NIGHTLY_VERSION].contains(&manifest.version) {
        return Err(BackupError::Message(
            "this backup has a format that this version of Gesso does not know. Nothing was changed".into(),
        ));
    }
    if !manifest.files.iter().any(|f| f.path == DB_NAME) {
        return Err(damaged("gesso.db is missing"));
    }
    let mut seen = std::collections::HashSet::new();
    for file in &manifest.files {
        if !seen.insert(file.path.as_str()) {
            return Err(damaged("manifest.json names a file twice"));
        }
        let rel = archive_path_ok(Path::new(&file.path))?;
        let path = staging.join(&rel);
        let meta = fs::symlink_metadata(&path)
            .map_err(|_| damaged(format_args!("{} is missing", file.path)))?;
        if !meta.is_file() || meta.file_type().is_symlink() {
            return Err(damaged(format_args!("{} is not a regular file", file.path)));
        }
        let hashed = hash(File::open(&path)?)?;
        if hashed.size != file.size || hex(&hashed.hash) != file.sha256 {
            return Err(damaged(format_args!(
                "the checksum of {} is wrong",
                file.path
            )));
        }
    }
    // Every extracted file except the manifest itself must be listed.
    walk_regular(staging, Path::new(""), &mut |rel, _path| {
        let name = rel.to_str().unwrap_or_default().replace('\\', "/");
        if name == MANIFEST_NAME {
            return Ok(());
        }
        if !seen.contains(name.as_str()) {
            return Err(damaged(format_args!("manifest.json does not name {name}")));
        }
        Ok(())
    })?;
    if manifest.version == NIGHTLY_VERSION && !seen.contains(shelf::LIST) {
        return Err(damaged("the list of its pictures and files is missing"));
    }
    drop(seen);
    Ok(manifest)
}

/// Deletes `path` when dropped. Used for uploads, so that a cancelled request
/// cannot leave those files behind.
pub(crate) struct RemoveOnDrop(pub PathBuf);

impl Drop for RemoveOnDrop {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

pub(crate) fn child_temp(dir: &Path, tag: &str) -> Result<PathBuf, BackupError> {
    Ok(dir.join(format!(".gesso-{tag}-{}", random_id()?)))
}

fn random_id() -> Result<String, BackupError> {
    let mut raw = [0u8; 8];
    getrandom::fill(&mut raw).map_err(|_| BackupError::Message("no entropy".into()))?;
    Ok(hex(&raw))
}

fn check_dest(dest: &Path) -> Result<(), BackupError> {
    match fs::symlink_metadata(dest) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
        Ok(meta) if meta.file_type().is_symlink() => Err(BackupError::Message(
            "refusing to restore over a symlink".into(),
        )),
        Ok(meta) if meta.is_dir() => Ok(()),
        Ok(_) => Err(BackupError::Message(format!(
            "{} exists and is not a directory",
            dest.display()
        ))),
    }
}

fn resolve_dest(path: &Path) -> Result<PathBuf, BackupError> {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    };
    let mut existing = abs.as_path();
    let mut tail = Vec::new();
    while fs::symlink_metadata(existing).is_err() {
        match (existing.parent(), existing.file_name()) {
            (Some(parent), Some(name)) => {
                tail.push(name);
                existing = parent;
            }
            _ => {
                return Err(BackupError::Message(format!(
                    "cannot resolve {}",
                    path.display()
                )))
            }
        }
    }
    let mut resolved = existing.canonicalize()?;
    for name in tail.into_iter().rev() {
        match Path::new(name).components().next() {
            Some(Component::Normal(_)) => resolved.push(name),
            _ => {
                return Err(BackupError::Message(format!(
                    "cannot resolve {}",
                    path.display()
                )))
            }
        }
    }
    Ok(resolved)
}

fn archive_path_ok(path: &Path) -> Result<String, BackupError> {
    if path.as_os_str().is_empty() {
        return Err(damaged("a file in it has no name"));
    }
    let mut parts = Vec::new();
    for c in path.components() {
        match c {
            Component::Normal(p) => {
                let s = p
                    .to_str()
                    .ok_or_else(|| damaged("a name in it is not valid UTF-8"))?;
                if s.is_empty() || s.contains('\0') {
                    return Err(damaged("a name in it is not valid"));
                }
                parts.push(s);
            }
            _ => return Err(damaged("a name in it leads out of the folder")),
        }
    }
    let joined = parts.join("/");
    if [MANIFEST_NAME, DB_NAME, KEY_FILE, shelf::LIST].contains(&joined.as_str()) {
        return Ok(joined);
    }
    if let Some(rest) = joined.strip_prefix("media/") {
        if rest.is_empty() || rest.split('/').any(|p| p.is_empty()) {
            return Err(damaged("a name in it is not valid"));
        }
        return Ok(joined);
    }
    Err(damaged(format_args!("{joined} does not belong in it")))
}

fn collect_media(
    root: &Path,
    rel: &Path,
    out: &mut Vec<(String, PathBuf, FileHash)>,
    watch: &Watch,
) -> Result<(), BackupError> {
    let dir = root.join(rel);
    let mut entries: Vec<_> = fs::read_dir(&dir)?.collect();
    entries.sort_by_key(|e| e.as_ref().map(|e| e.file_name()).unwrap_or_default());
    for entry in entries {
        let entry = entry?;
        let meta = entry.file_type()?;
        let name = entry.file_name();
        if name.to_string_lossy().contains('\0') {
            continue;
        }
        let child_rel = rel.join(&name);
        if meta.is_symlink() {
            continue;
        }
        if meta.is_dir() {
            collect_media(root, &child_rel, out, watch)?;
            continue;
        }
        if !meta.is_file() {
            continue;
        }
        let path = entry.path();
        let hashed = hash(watch.over(File::open(&path)?))?;
        let rel_str = child_rel
            .components()
            .map(|c| match c {
                Component::Normal(p) => p.to_string_lossy().into_owned(),
                _ => String::new(),
            })
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("/");
        out.push((rel_str, path, hashed));
    }
    Ok(())
}

fn walk_regular(
    root: &Path,
    rel: &Path,
    visit: &mut dyn FnMut(&Path, &Path) -> Result<(), BackupError>,
) -> Result<(), BackupError> {
    let dir = root.join(rel);
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let child_rel = rel.join(entry.file_name());
        let meta = entry.file_type()?;
        if meta.is_dir() && !meta.is_symlink() {
            walk_regular(root, &child_rel, visit)?;
        } else if meta.is_file() && !meta.is_symlink() {
            visit(&child_rel, &entry.path())?;
        } else {
            return Err(BackupError::Message(
                "restored tree contained a symlink or special file".into(),
            ));
        }
    }
    Ok(())
}

struct FileHash {
    hash: [u8; 32],
    size: u64,
}

fn hash(mut file: impl Read) -> Result<FileHash, BackupError> {
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 8192];
    let mut size = 0u64;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        size += n as u64;
    }
    Ok(FileHash {
        hash: hasher.finalize().into(),
        size,
    })
}

fn append_file<W: Write>(
    tar: &mut tar::Builder<W>,
    path: &Path,
    name: &str,
    watch: &Watch,
) -> Result<(), BackupError> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(BackupError::Message(format!(
            "{} is not a regular file",
            path.display()
        )));
    }
    let file = File::open(path)?;
    tar.append(&header_for(name, meta.len())?, watch.over(file))?;
    Ok(())
}

fn append_bytes<W: Write>(
    tar: &mut tar::Builder<W>,
    name: &str,
    bytes: &[u8],
) -> Result<(), BackupError> {
    tar.append(&header_for(name, bytes.len() as u64)?, bytes)?;
    Ok(())
}

fn header_for(name: &str, size: u64) -> io::Result<tar::Header> {
    let mut header = tar::Header::new_gnu();
    header.set_path(name)?;
    header.set_size(size);
    header.set_mode(0o644);
    header.set_mtime(0);
    header.set_cksum();
    Ok(header)
}

fn hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 0xf) as usize] as char);
    }
    s
}
