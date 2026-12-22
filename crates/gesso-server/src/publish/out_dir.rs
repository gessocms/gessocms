//! Where `gesso publish` may write, and how the result replaces the old site.
//!
//! - `--out` is resolved to an absolute, symlink-free path before anything is
//!   created. It must not be a filesystem root, and must not be, contain, or
//!   sit inside the data folder or database file.
//! - An existing `--out` must be empty or carry our manifest
//!   (`.gesso-publish.json`); gesso never replaces a folder it did not write.
//! - One publish per output folder at a time: an exclusive `flock` on a
//!   sibling `.{name}.gesso-lock` file (`LockFileEx` on Windows), held until
//!   the swap is done. The OS drops it if the process dies, so there are no
//!   stale locks.
//! - The whole site is built in a fresh sibling folder (`create_dir`, so it
//!   cannot be a planted path), then swapped in with one atomic
//!   `renameat2(RENAME_EXCHANGE)` (Linux; `RENAME_SWAP` on macOS): readers of
//!   `--out` always see either the old site or the new one, never a missing
//!   folder. `--out` stays a plain directory, so any static host can serve it.
//!   Where the exchange is unsupported, two renames are used instead and the
//!   old site is put back if the second one fails.
//! - On any error the staging folder is removed and the old output is
//!   untouched.

use super::PublishError;
use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};

pub(crate) const MANIFEST: &str = ".gesso-publish.json";

/// Validate `out` and return the absolute path the site will live at.
pub(crate) fn plan(out: &Path, protected: &[PathBuf]) -> Result<PathBuf, PublishError> {
    if out.as_os_str().is_empty() {
        return Err(PublishError::OutDir("--out must not be empty".into()));
    }
    let root = resolve(out)?;
    if root.parent().is_none() {
        return Err(PublishError::OutDir(
            "refusing to publish into a filesystem root".into(),
        ));
    }
    for p in protected {
        let Ok(p) = resolve(p) else { continue };
        if root == p || root.starts_with(&p) || p.starts_with(&root) {
            return Err(PublishError::OutDir(format!(
                "--out must not be, contain, or be inside {}",
                p.display()
            )));
        }
    }
    check_replaceable(&root)?;
    Ok(root)
}

/// `root` is missing, an empty folder, or a folder with our manifest.
fn check_replaceable(root: &Path) -> Result<(), PublishError> {
    let meta = match fs::symlink_metadata(root) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    if !meta.is_dir() {
        return Err(PublishError::OutDir(format!(
            "{} exists and is not a directory",
            root.display()
        )));
    }
    let ours = fs::symlink_metadata(root.join(MANIFEST)).is_ok_and(|m| m.is_file());
    if !ours && fs::read_dir(root)?.next().is_some() {
        return Err(PublishError::OutDir(format!(
            "{} is not empty and was not written by gesso publish",
            root.display()
        )));
    }
    Ok(())
}

/// Absolute, symlink-free form of `path`, which may not exist yet: the
/// deepest existing ancestor is canonicalized and the missing tail appended.
/// `..` in the missing tail is rejected.
fn resolve(path: &Path) -> Result<PathBuf, PublishError> {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    };
    let bad = || PublishError::OutDir(format!("cannot resolve {}", path.display()));
    let mut existing = abs.as_path();
    let mut tail = Vec::new();
    while fs::symlink_metadata(existing).is_err() {
        match (existing.parent(), existing.file_name()) {
            (Some(parent), Some(name)) => {
                tail.push(name);
                existing = parent;
            }
            _ => return Err(bad()),
        }
    }
    let mut resolved = existing.canonicalize()?;
    for name in tail.into_iter().rev() {
        match Path::new(name).components().next() {
            Some(Component::Normal(_)) => resolved.push(name),
            _ => return Err(bad()),
        }
    }
    Ok(resolved)
}

/// Create the staging folder next to `root`.
pub(crate) fn stage(root: &Path) -> Result<PathBuf, PublishError> {
    let staging = sibling(root, "new")?;
    fs::create_dir(&staging)?;
    Ok(staging)
}

/// Exclusive lock on one output folder. On drop the lock file is unlinked
/// first, then closed (which releases the lock); a crash releases it too.
/// Windows keeps the file: there is no way to tell an unlinked one apart.
pub(crate) struct PublishLock {
    _file: fs::File,
    #[cfg(unix)]
    path: PathBuf,
}

#[cfg(unix)]
impl Drop for PublishLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

/// Take the publish lock for `root`, creating its parent folder if needed.
/// Fails fast with [`PublishError::Busy`] if another publish holds it.
pub(crate) fn lock(root: &Path) -> Result<PublishLock, PublishError> {
    let parent = root
        .parent()
        .ok_or_else(|| PublishError::OutDir("no parent folder".into()))?;
    fs::create_dir_all(parent)?;
    if parent.canonicalize()? != parent {
        return Err(PublishError::OutDir(format!(
            "{} changed while publishing",
            parent.display()
        )));
    }
    let name = root
        .file_name()
        .ok_or_else(|| PublishError::OutDir("no folder name".into()))?
        .to_string_lossy();
    let path = root.with_file_name(format!(".{name}.gesso-lock"));
    let busy = || PublishError::Busy(root.display().to_string());
    #[cfg(unix)]
    {
        use rustix::fs::{flock, fstat, FileType, FlockOperation, Mode, OFlags};
        // NOFOLLOW: a planted symlink is refused; NONBLOCK: a planted FIFO
        // cannot hang the open.
        let fd = rustix::fs::open(
            &path,
            OFlags::CREATE | OFlags::RDWR | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::from_raw_mode(0o600),
        )
        .map_err(|e| PublishError::OutDir(format!("lock {}: {e}", path.display())))?;
        if FileType::from_raw_mode(fstat(&fd).map_err(std::io::Error::from)?.st_mode)
            != FileType::RegularFile
        {
            return Err(PublishError::OutDir(format!(
                "{} is not a regular file",
                path.display()
            )));
        }
        match flock(&fd, FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => {}
            Err(rustix::io::Errno::WOULDBLOCK) => return Err(busy()),
            Err(e) => return Err(std::io::Error::from(e).into()),
        }
        // The holder unlinks the file when done. If that happened between our
        // open and flock, we locked an orphan: the path is someone else's now.
        let held = fstat(&fd).map_err(std::io::Error::from)?;
        match rustix::fs::lstat(&path) {
            Ok(now) if now.st_dev == held.st_dev && now.st_ino == held.st_ino => {}
            _ => return Err(busy()),
        }
        Ok(PublishLock {
            _file: fs::File::from(fd),
            path,
        })
    }
    #[cfg(not(unix))]
    {
        let file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)?;
        match file.try_lock() {
            Ok(()) => Ok(PublishLock { _file: file }),
            Err(fs::TryLockError::WouldBlock) => Err(busy()),
            Err(fs::TryLockError::Error(e)) => Err(e.into()),
        }
    }
}

/// Remove what a publish that was killed left next to `root`. Skipped while
/// another publish is running.
pub(crate) fn remove_leftovers(root: &Path) {
    let (Some(parent), Some(name)) = (root.parent(), root.file_name()) else {
        return;
    };
    let Ok(_lock) = lock(root) else { return };
    let name = name.to_string_lossy();
    let staged = format!(".{name}.gesso-new-");
    // Without a current site the previous one may be all there is.
    let previous = root.is_dir().then(|| format!(".{name}.gesso-old-"));
    for entry in fs::read_dir(parent).into_iter().flatten().flatten() {
        let found = entry.file_name();
        let found = found.to_string_lossy();
        if found.starts_with(&staged) || previous.as_ref().is_some_and(|p| found.starts_with(p)) {
            discard(&entry.path());
        }
    }
}

fn sibling(root: &Path, tag: &str) -> Result<PathBuf, PublishError> {
    let name = root
        .file_name()
        .ok_or_else(|| PublishError::OutDir("no folder name".into()))?
        .to_string_lossy();
    let mut raw = [0u8; 8];
    getrandom::fill(&mut raw).map_err(|_| PublishError::OutDir("no entropy".into()))?;
    let suffix: String = raw.iter().map(|b| format!("{b:02x}")).collect();
    Ok(root.with_file_name(format!(".{name}.gesso-{tag}-{suffix}")))
}

/// Swap `staging` in at `root`. Call with the [`lock`] held.
pub(crate) fn commit(root: &Path, staging: &Path) -> Result<(), PublishError> {
    check_replaceable(root)?;
    if fs::symlink_metadata(root).is_err() {
        fs::rename(staging, root)?;
        return Ok(());
    }
    if exchange(staging, root)? {
        // `staging` now holds the previous site.
        discard(staging);
        return Ok(());
    }
    let old = sibling(root, "old")?;
    fs::rename(root, &old)?;
    if let Err(e) = fs::rename(staging, root) {
        if let Err(back) = fs::rename(&old, root) {
            tracing::error!(error = %back, old = %old.display(), "could not restore previous output");
        }
        return Err(e.into());
    }
    // remove_dir_all does not follow symlinks.
    if let Err(e) = fs::remove_dir_all(&old) {
        tracing::warn!(error = %e, old = %old.display(), "could not remove previous output");
    }
    Ok(())
}

/// Atomically swap two folders. `Ok(false)` when the OS or filesystem does
/// not support it (the caller falls back to two renames).
#[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
fn exchange(a: &Path, b: &Path) -> Result<bool, PublishError> {
    use rustix::fs::{renameat_with, RenameFlags, CWD};
    use rustix::io::Errno;
    match renameat_with(CWD, a, CWD, b, RenameFlags::EXCHANGE) {
        Ok(()) => Ok(true),
        Err(e) if [Errno::INVAL, Errno::NOSYS, Errno::NOTSUP, Errno::OPNOTSUPP].contains(&e) => {
            Ok(false)
        }
        Err(e) => Err(std::io::Error::from(e).into()),
    }
}

#[cfg(not(any(target_os = "linux", target_os = "android", target_vendor = "apple")))]
fn exchange(_a: &Path, _b: &Path) -> Result<bool, PublishError> {
    Ok(false)
}

/// Best-effort cleanup after a failed publish.
pub(crate) fn discard(staging: &Path) {
    if let Err(e) = fs::remove_dir_all(staging) {
        tracing::warn!(error = %e, "could not remove staging folder");
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct Manifest {
    version: u32,
    pub files: Vec<String>,
    /// Which build this is. Only in the folder the server manages.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build: Option<String>,
}

/// The manifest of an earlier publish, or `None` when `dir` has none.
pub(crate) fn read_manifest(dir: &Path) -> Option<Manifest> {
    serde_json::from_slice(&fs::read(dir.join(MANIFEST)).ok()?).ok()
}

/// Record what this publish wrote. Marks the folder as gesso's.
pub(crate) fn write_manifest(
    dir: &Path,
    files: &[String],
    build: Option<&str>,
) -> Result<(), PublishError> {
    let manifest = Manifest {
        version: 1,
        files: files.to_vec(),
        build: build.map(str::to_owned),
    };
    let body = serde_json::to_vec_pretty(&manifest)
        .map_err(|e| PublishError::OutDir(format!("manifest: {e}")))?;
    write_new(&dir.join(MANIFEST), &body)
}

/// Create a new file (O_CREAT|O_EXCL: never opens an existing path or link).
pub(crate) fn write_new(path: &Path, bytes: &[u8]) -> Result<(), PublishError> {
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    Ok(())
}
