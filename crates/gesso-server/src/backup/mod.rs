//! `gesso backup` / `gesso restore`: consistent SQLite + media archives.
//!
//! Backup uses SQLite `VACUUM INTO` so a live WAL database can be snapshotted
//! without stopping the server, then packs that file with `media/` and a
//! SHA-256 manifest into a `.tar.gz`. Restore verifies checksums, refuses
//! path traversal and symlinks, and stages inside `--data-dir` so a read-only
//! parent (Docker `/` with a writable `/data` volume) still works. Failure
//! never replaces existing files. The restored directory is mode `0700` on
//! Unix; backup archives are `0600`. The key that encrypts saved credentials
//! (`secret.key`) is packed only with `--include-key`, and a restore keeps the
//! key already in the directory when the archive has none.

#[cfg(test)]
mod http_tests;
mod routes;
#[cfg(test)]
mod tests;

pub use routes::router;

use crate::config::Config;
use crate::secretbox::KEY_FILE;
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};

const MANIFEST_NAME: &str = "manifest.json";
const DB_NAME: &str = "gesso.db";
const MEDIA_PREFIX: &str = "media";
const MANIFEST_VERSION: u32 = 1;
const BACKUPS_SUBDIR: &str = "backups";
const ARCHIVE_SUFFIX: &str = ".tar.gz";
const ARCHIVE_PREFIX: &str = "gesso-";
/// Newest editor-created archives kept on disk.
pub const MAX_STORED_BACKUPS: usize = 20;

/// Flags for `gesso backup`.
#[derive(Debug, Clone, clap::Args)]
pub struct BackupArgs {
    /// Archive to write. Default: `gesso-<unix-ms>.tar.gz` in the current directory.
    #[arg(long, value_name = "FILE")]
    pub out: Option<PathBuf>,

    /// Also pack `secret.key`, which opens the passwords and API keys saved in
    /// the database. Anyone who gets such an archive can read them.
    #[arg(long)]
    pub include_key: bool,
}

/// Flags for `gesso restore`.
#[derive(Debug, Clone, clap::Args)]
pub struct RestoreArgs {
    /// Archive produced by `gesso backup`.
    pub archive: PathBuf,
}

#[derive(Debug, thiserror::Error)]
pub enum BackupError {
    #[error("{0}")]
    Message(String),
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("database: {0}")]
    Db(#[from] gesso_db::DbError),
}

#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct Manifest {
    version: u32,
    created_at: i64,
    files: Vec<ManifestFile>,
}

#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct ManifestFile {
    path: String,
    sha256: String,
    size: u64,
}

/// `gesso backup`: snapshot the database and media directory.
pub async fn run_cli(config: &Config, args: BackupArgs) -> Result<(), Box<dyn std::error::Error>> {
    let out = match args.out {
        Some(path) => path,
        None => PathBuf::from(format!("gesso-{}.tar.gz", gesso_db::now_ms())),
    };
    write_backup(config, &out, args.include_key).await?;
    println!("wrote {}", out.display());
    if !args.include_key && config.data_dir.join(KEY_FILE).is_file() {
        println!(
            "{} is not in this archive. Keep a separate copy, or saved passwords and API keys \
             must be entered again after a restore on another machine.",
            config.data_dir.join(KEY_FILE).display()
        );
    }
    Ok(())
}

/// `gesso restore`: verify and install an archive into `--data-dir`.
pub fn run_restore(config: &Config, args: RestoreArgs) -> Result<(), Box<dyn std::error::Error>> {
    restore(&args.archive, &config.data_dir)?;
    println!("restored into {}", config.data_dir.display());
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
}

/// Result of verifying an archive without installing it.
#[derive(Debug, Clone)]
pub struct VerifyReport {
    pub created_at: i64,
    pub files: usize,
    pub bytes: u64,
}

/// Snapshot `{data_dir}/gesso.db` (or `--database-url`) and `media/` into `out`.
/// The encryption key is left out.
pub async fn backup(config: &Config, out: &Path) -> Result<(), BackupError> {
    write_backup(config, out, false).await
}

async fn write_backup(config: &Config, out: &Path, include_key: bool) -> Result<(), BackupError> {
    if out.as_os_str().is_empty() {
        return Err(BackupError::Message("--out must not be empty".into()));
    }
    let db_file = sqlite_file(&config.database_url()).ok_or_else(|| {
        BackupError::Message("backup needs a SQLite file (not an in-memory database)".into())
    })?;
    if !db_file.is_file() {
        return Err(BackupError::Message(format!(
            "no database at {}",
            db_file.display()
        )));
    }
    config.ensure_data_dirs().map_err(BackupError::Io)?;
    let parent = out.parent().filter(|p| !p.as_os_str().is_empty());
    if let Some(parent) = parent {
        fs::create_dir_all(parent)?;
    }
    let staging_db = sibling_temp(&db_file, "vac")?;
    let archive_tmp = sibling_temp(out, "tar")?;
    // Unlink staging files if the caller is cancelled mid-VACUUM or pack.
    let _staging = RemoveOnDrop(staging_db.clone());
    let _archive = RemoveOnDrop(archive_tmp.clone());
    let key = config.data_dir.join(KEY_FILE);
    if include_key && !key.is_file() {
        return Err(BackupError::Message(format!(
            "there is no {} to include. The key is GESSO_SECRET when that is set",
            key.display()
        )));
    }
    let key = include_key.then_some(key);
    backup_into(config, &staging_db, &archive_tmp, out, key).await
}

async fn backup_into(
    config: &Config,
    staging_db: &Path,
    archive_tmp: &Path,
    out: &Path,
    key: Option<PathBuf>,
) -> Result<(), BackupError> {
    let pool = gesso_db::connect(&config.database_url()).await?;
    vacuum_into(&pool, staging_db).await?;
    pool.close().await;

    let staging_db = staging_db.to_path_buf();
    let archive_tmp = archive_tmp.to_path_buf();
    let out = out.to_path_buf();
    let media_dir = config.media_dir();
    tokio::task::spawn_blocking(move || {
        pack_snapshot(&staging_db, &media_dir, &archive_tmp, &out, key.as_deref())
    })
    .await
    .map_err(|_| BackupError::Message("backup worker failed".into()))?
}

fn pack_snapshot(
    staging_db: &Path,
    media_dir: &Path,
    archive_tmp: &Path,
    out: &Path,
    key: Option<&Path>,
) -> Result<(), BackupError> {
    let mut files = Vec::new();
    for (name, path) in [(DB_NAME, Some(staging_db)), (KEY_FILE, key)] {
        let Some(path) = path else { continue };
        let hashed = hash_file(path)?;
        files.push(ManifestFile {
            path: name.to_owned(),
            sha256: hex(&hashed.hash),
            size: hashed.size,
        });
    }

    let mut media = Vec::new();
    if media_dir.is_dir() {
        collect_media(media_dir, Path::new(""), &mut media)?;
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
    };
    let manifest_bytes = serde_json::to_vec_pretty(&manifest)
        .map_err(|e| BackupError::Message(format!("manifest: {e}")))?;

    {
        let file = create_private_file(archive_tmp)?;
        let enc = flate2::write::GzEncoder::new(file, flate2::Compression::default());
        let mut tar = tar::Builder::new(enc);
        append_file(&mut tar, staging_db, DB_NAME)?;
        if let Some(key) = key {
            append_file(&mut tar, key, KEY_FILE)?;
        }
        for (rel, path, _) in &media {
            let name = format!("{MEDIA_PREFIX}/{rel}");
            append_file(&mut tar, path, &name)?;
        }
        append_bytes(&mut tar, MANIFEST_NAME, &manifest_bytes)?;
        tar.finish()?;
    }
    if out.exists() {
        return Err(BackupError::Message(format!(
            "{} already exists",
            out.display()
        )));
    }
    fs::rename(archive_tmp, out)
        .map_err(|e| BackupError::Message(format!("could not write {}: {e}", out.display())))?;
    restrict_file(out)?;
    Ok(())
}

async fn vacuum_into(pool: &sqlx::SqlitePool, dest: &Path) -> Result<(), BackupError> {
    if dest.exists() {
        return Err(BackupError::Message(
            "backup staging file already exists".into(),
        ));
    }
    let path = dest
        .to_str()
        .ok_or_else(|| BackupError::Message("database path is not valid UTF-8".into()))?;
    if path.contains('\0') {
        return Err(BackupError::Message("database path is not valid".into()));
    }
    let literal = path.replace('\'', "''");
    // Path is validated (UTF-8, no NUL). Quotes are escaped. SQLite does not
    // bind `VACUUM INTO` filenames, so the literal is audited here.
    let sql = format!("VACUUM INTO '{literal}'");
    sqlx::query(sqlx::AssertSqlSafe(sql))
        .execute(pool)
        .await
        .map_err(|e| BackupError::Db(e.into()))?;
    if !dest.is_file() {
        return Err(BackupError::Message(
            "VACUUM INTO did not create a database file".into(),
        ));
    }
    Ok(())
}

/// Extract `archive` into a temp directory, check the manifest, then delete it.
pub fn verify_archive(archive: &Path) -> Result<VerifyReport, BackupError> {
    let parent = archive
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let staging = child_temp(parent, "verify")?;
    fs::create_dir(&staging)?;
    restrict_dir(&staging)?;
    let result = restore_into(archive, &staging).and_then(|()| report_staging(&staging));
    let _ = fs::remove_dir_all(&staging);
    result
}

fn report_staging(staging: &Path) -> Result<VerifyReport, BackupError> {
    let raw = fs::read(staging.join(MANIFEST_NAME))
        .map_err(|_| BackupError::Message("archive is missing manifest.json".into()))?;
    let manifest: Manifest = serde_json::from_slice(&raw)
        .map_err(|_| BackupError::Message("archive manifest is not valid JSON".into()))?;
    Ok(VerifyReport {
        created_at: manifest.created_at,
        files: manifest.files.len(),
        bytes: manifest.files.iter().map(|f| f.size).sum(),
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
    if rest.is_empty() || !rest.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let created_at = rest.parse().ok()?;
    if created_at < 0 {
        return None;
    }
    Some((stem.to_owned(), created_at))
}

pub fn prune_stored(dir: &Path, keep: usize) -> Result<(), BackupError> {
    let listed = list_stored(dir)?;
    for extra in listed.into_iter().skip(keep) {
        let path = dir.join(&extra.filename);
        let _ = fs::remove_file(path);
    }
    Ok(())
}

/// Verify `archive` and install it at `data_dir` without clobbering on failure.
pub fn restore(archive: &Path, data_dir: &Path) -> Result<(), BackupError> {
    if data_dir.as_os_str().is_empty() {
        return Err(BackupError::Message("--data-dir must not be empty".into()));
    }
    let dest = resolve_dest(data_dir)?;
    if dest.parent().is_none() {
        return Err(BackupError::Message(
            "refusing to restore into a filesystem root".into(),
        ));
    }
    check_dest(&dest)?;
    // Stage inside dest so a read-only parent (Docker `/` + writable `/data`)
    // can still restore. dest itself may be a mount point, so we never rename it.
    if fs::symlink_metadata(&dest).is_err() {
        fs::create_dir_all(&dest)?;
        restrict_dir(&dest)?;
    }
    let staging = child_temp(&dest, "restore")?;
    fs::create_dir(&staging)?;
    restrict_dir(&staging)?;
    let result = restore_into(archive, &staging).and_then(|()| {
        fs::remove_file(staging.join(MANIFEST_NAME))?;
        commit(&dest, &staging)
    });
    if result.is_err() {
        let _ = fs::remove_dir_all(&staging);
    }
    result
}

fn restore_into(archive: &Path, staging: &Path) -> Result<(), BackupError> {
    let file = File::open(archive)?;
    let dec = flate2::read::GzDecoder::new(file);
    let mut tar = tar::Archive::new(dec);
    tar.set_preserve_permissions(false);
    tar.set_unpack_xattrs(false);
    for entry in tar.entries().map_err(tar_err)? {
        let mut entry = entry.map_err(tar_err)?;
        let kind = entry.header().entry_type();
        if kind.is_dir() {
            continue;
        }
        if !kind.is_file() {
            return Err(BackupError::Message(
                "archive contains a symlink, hard link, or special file".into(),
            ));
        }
        if entry.header().link_name().ok().flatten().is_some() {
            return Err(BackupError::Message("archive contains a link".into()));
        }
        let rel = entry.path().map_err(tar_err)?;
        let name = archive_path_ok(&rel)?;
        let dest = staging.join(&name);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut out = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&dest)?;
        io::copy(&mut entry, &mut out)?;
        out.sync_all()?;
    }
    verify_staging(staging)
}

fn verify_staging(staging: &Path) -> Result<(), BackupError> {
    let manifest_path = staging.join(MANIFEST_NAME);
    let raw = fs::read(&manifest_path)
        .map_err(|_| BackupError::Message("archive is missing manifest.json".into()))?;
    let manifest: Manifest = serde_json::from_slice(&raw)
        .map_err(|_| BackupError::Message("archive manifest is not valid JSON".into()))?;
    if manifest.version != MANIFEST_VERSION {
        return Err(BackupError::Message("unsupported backup version".into()));
    }
    if !manifest.files.iter().any(|f| f.path == DB_NAME) {
        return Err(BackupError::Message("archive is missing gesso.db".into()));
    }
    let mut seen = std::collections::HashSet::new();
    for file in &manifest.files {
        if !seen.insert(file.path.as_str()) {
            return Err(BackupError::Message(
                "archive manifest has duplicate paths".into(),
            ));
        }
        let rel = archive_path_ok(Path::new(&file.path))?;
        let path = staging.join(&rel);
        let meta = fs::symlink_metadata(&path)
            .map_err(|_| BackupError::Message(format!("archive is missing {}", file.path)))?;
        if !meta.is_file() || meta.file_type().is_symlink() {
            return Err(BackupError::Message(format!(
                "archive path {} is not a regular file",
                file.path
            )));
        }
        let hashed = hash_file(&path)?;
        if hashed.size != file.size || hex(&hashed.hash) != file.sha256 {
            return Err(BackupError::Message(format!(
                "checksum mismatch for {}",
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
        if !manifest.files.iter().any(|f| f.path == name) {
            return Err(BackupError::Message(format!(
                "archive contains an unlisted file {name}"
            )));
        }
        Ok(())
    })?;
    Ok(())
}

fn commit(dest: &Path, staging: &Path) -> Result<(), BackupError> {
    let old = child_temp(dest, "old")?;
    fs::create_dir(&old)?;
    restrict_dir(&old)?;
    let staging_name = staging
        .file_name()
        .ok_or_else(|| BackupError::Message("invalid restore staging path".into()))?;
    let old_name = old
        .file_name()
        .ok_or_else(|| BackupError::Message("invalid restore backup path".into()))?;

    let mut aside = Vec::new();
    let stash = (|| -> Result<(), BackupError> {
        for entry in fs::read_dir(dest)? {
            let entry = entry?;
            let name = entry.file_name();
            if name == staging_name || name == old_name {
                continue;
            }
            // The key is not in a normal archive. Losing it here would lose
            // every saved password and API key the archive holds.
            if name == KEY_FILE && !staging.join(KEY_FILE).exists() {
                continue;
            }
            fs::rename(entry.path(), old.join(&name))?;
            aside.push(name);
        }
        Ok(())
    })();
    if let Err(e) = stash {
        put_back(dest, &old, &aside);
        let _ = fs::remove_dir_all(&old);
        return Err(e);
    }

    let mut installed = Vec::new();
    let install = (|| -> Result<(), BackupError> {
        for entry in fs::read_dir(staging)? {
            let entry = entry?;
            let name = entry.file_name();
            fs::rename(entry.path(), dest.join(&name))?;
            installed.push(name);
        }
        Ok(())
    })();
    if let Err(e) = install {
        for name in &installed {
            let path = dest.join(name);
            let _ = fs::remove_dir_all(&path);
            let _ = fs::remove_file(&path);
        }
        put_back(dest, &old, &aside);
        let _ = fs::remove_dir_all(&old);
        return Err(e);
    }

    let _ = fs::remove_dir_all(staging);
    let _ = fs::remove_dir_all(&old);
    restrict_dir(dest)?;
    for name in [DB_NAME, KEY_FILE] {
        let file = dest.join(name);
        if file.is_file() {
            restrict_file(&file)?;
        }
    }
    Ok(())
}

fn put_back(dest: &Path, old: &Path, names: &[OsString]) {
    for name in names {
        let _ = fs::rename(old.join(name), dest.join(name));
    }
}

/// Deletes `path` when dropped. Used for VACUUM/tar staging and verify uploads
/// so a cancelled request cannot leave those files behind.
pub(super) struct RemoveOnDrop(pub PathBuf);

impl Drop for RemoveOnDrop {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

pub(super) fn child_temp(dir: &Path, tag: &str) -> Result<PathBuf, BackupError> {
    let mut raw = [0u8; 8];
    getrandom::fill(&mut raw).map_err(|_| BackupError::Message("no entropy".into()))?;
    let suffix: String = raw.iter().map(|b| format!("{b:02x}")).collect();
    Ok(dir.join(format!(".gesso-{tag}-{suffix}")))
}

fn create_private_file(path: &Path) -> io::Result<File> {
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    opts.open(path)
}

pub(super) fn restrict_dir(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    let _ = path;
    Ok(())
}

fn restrict_file(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    }
    let _ = path;
    Ok(())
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
        return Err(BackupError::Message(
            "archive entry has an empty path".into(),
        ));
    }
    let mut parts = Vec::new();
    for c in path.components() {
        match c {
            Component::Normal(p) => {
                let s = p.to_str().ok_or_else(|| {
                    BackupError::Message("archive path is not valid UTF-8".into())
                })?;
                if s.is_empty() || s.contains('\0') {
                    return Err(BackupError::Message("archive path is not valid".into()));
                }
                parts.push(s);
            }
            _ => {
                return Err(BackupError::Message(
                    "archive path escapes the restore directory".into(),
                ))
            }
        }
    }
    let joined = parts.join("/");
    if [MANIFEST_NAME, DB_NAME, KEY_FILE].contains(&joined.as_str()) {
        return Ok(joined);
    }
    if let Some(rest) = joined.strip_prefix("media/") {
        if rest.is_empty() || rest.split('/').any(|p| p.is_empty()) {
            return Err(BackupError::Message(
                "archive media path is not valid".into(),
            ));
        }
        return Ok(joined);
    }
    Err(BackupError::Message(format!(
        "archive contains an unexpected path {joined}"
    )))
}

fn collect_media(
    root: &Path,
    rel: &Path,
    out: &mut Vec<(String, PathBuf, FileHash)>,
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
            collect_media(root, &child_rel, out)?;
            continue;
        }
        if !meta.is_file() {
            continue;
        }
        let path = entry.path();
        let hashed = hash_file(&path)?;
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

fn hash_file(path: &Path) -> Result<FileHash, BackupError> {
    let mut file = File::open(path)?;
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
) -> Result<(), BackupError> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(BackupError::Message(format!(
            "{} is not a regular file",
            path.display()
        )));
    }
    let mut file = File::open(path)?;
    let mut header = tar::Header::new_gnu();
    header.set_path(name).map_err(tar_err)?;
    header.set_size(meta.len());
    header.set_mode(0o644);
    header.set_mtime(0);
    header.set_cksum();
    tar.append(&header, &mut file).map_err(tar_err)?;
    Ok(())
}

fn append_bytes<W: Write>(
    tar: &mut tar::Builder<W>,
    name: &str,
    bytes: &[u8],
) -> Result<(), BackupError> {
    let mut header = tar::Header::new_gnu();
    header.set_path(name).map_err(tar_err)?;
    header.set_size(bytes.len() as u64);
    header.set_mode(0o644);
    header.set_mtime(0);
    header.set_cksum();
    tar.append(&header, bytes).map_err(tar_err)?;
    Ok(())
}

fn sibling_temp(path: &Path, tag: &str) -> Result<PathBuf, BackupError> {
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("gesso");
    let mut raw = [0u8; 8];
    getrandom::fill(&mut raw).map_err(|_| BackupError::Message("no entropy".into()))?;
    let suffix: String = raw.iter().map(|b| format!("{b:02x}")).collect();
    let file = format!(".{name}.gesso-{tag}-{suffix}");
    Ok(match parent {
        Some(parent) => parent.join(file),
        None => PathBuf::from(file),
    })
}

pub(crate) fn sqlite_file(url: &str) -> Option<PathBuf> {
    let rest = url.strip_prefix("sqlite://")?;
    let path = rest.split('?').next()?;
    if path.is_empty() || path.contains(":memory:") {
        return None;
    }
    Some(PathBuf::from(path))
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

fn tar_err(err: impl std::fmt::Display) -> BackupError {
    BackupError::Message(format!("archive: {err}"))
}
