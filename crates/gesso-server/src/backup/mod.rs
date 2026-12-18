//! `gesso backup` / `gesso restore`: consistent SQLite + media archives.
//!
//! Backup uses SQLite `VACUUM INTO` so a live WAL database can be snapshotted
//! without stopping the server, then packs that file with `media/` and a
//! SHA-256 manifest into a `.tar.gz`. Restore verifies checksums, refuses
//! path traversal and symlinks, and stages inside `--data-dir` so a read-only
//! parent (Docker `/` with a writable `/data` volume) still works. Failure
//! never replaces existing files. The restored directory is mode `0700` on
//! Unix; backup archives are `0600`.

#[cfg(test)]
mod tests;

use crate::config::Config;
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};

const MANIFEST_NAME: &str = "manifest.json";
const DB_NAME: &str = "gesso.db";
const MEDIA_PREFIX: &str = "media";
const MANIFEST_VERSION: u32 = 1;

/// Flags for `gesso backup`.
#[derive(Debug, Clone, clap::Args)]
pub struct BackupArgs {
    /// Archive to write. Default: `gesso-<unix-ms>.tar.gz` in the current directory.
    #[arg(long, value_name = "FILE")]
    pub out: Option<PathBuf>,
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
    backup(config, &out).await?;
    println!("wrote {}", out.display());
    Ok(())
}

/// `gesso restore`: verify and install an archive into `--data-dir`.
pub fn run_restore(config: &Config, args: RestoreArgs) -> Result<(), Box<dyn std::error::Error>> {
    restore(&args.archive, &config.data_dir)?;
    println!("restored into {}", config.data_dir.display());
    Ok(())
}

/// Snapshot `{data_dir}/gesso.db` (or `--database-url`) and `media/` into `out`.
pub async fn backup(config: &Config, out: &Path) -> Result<(), BackupError> {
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
    let result = backup_into(config, &db_file, &staging_db, &archive_tmp, out).await;
    let _ = fs::remove_file(&staging_db);
    if result.is_err() {
        let _ = fs::remove_file(&archive_tmp);
    }
    result
}

async fn backup_into(
    config: &Config,
    db_file: &Path,
    staging_db: &Path,
    archive_tmp: &Path,
    out: &Path,
) -> Result<(), BackupError> {
    let pool = gesso_db::connect(&config.database_url()).await?;
    vacuum_into(&pool, staging_db).await?;
    pool.close().await;

    let mut files = Vec::new();
    let db_meta = hash_file(staging_db)?;
    files.push(ManifestFile {
        path: DB_NAME.to_owned(),
        sha256: hex(&db_meta.hash),
        size: db_meta.size,
    });

    let media_dir = config.media_dir();
    let mut media = Vec::new();
    if media_dir.is_dir() {
        collect_media(&media_dir, Path::new(""), &mut media)?;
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
    let _ = db_file;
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
    Ok(())
}

fn put_back(dest: &Path, old: &Path, names: &[OsString]) {
    for name in names {
        let _ = fs::rename(old.join(name), dest.join(name));
    }
}

fn child_temp(dir: &Path, tag: &str) -> Result<PathBuf, BackupError> {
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

fn restrict_dir(path: &Path) -> io::Result<()> {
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
    if joined == MANIFEST_NAME || joined == DB_NAME {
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

fn sqlite_file(url: &str) -> Option<PathBuf> {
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
