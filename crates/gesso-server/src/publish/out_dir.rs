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
//! - An incremental publish keeps the site it replaced as a spare
//!   (`.{name}.gesso-spare`) and turns that into the next one. Its unchanged
//!   files are hard links to the live ones, so it takes almost no space, and a
//!   small edit of a large site touches a handful of files instead of all.

use super::PublishError;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};

pub(crate) const MANIFEST: &str = ".gesso-publish.json";

/// Validate `out` and return the absolute path the site will live at.
pub(crate) fn plan(out: &Path, protected: &[PathBuf]) -> Result<PathBuf, PublishError> {
    if out.as_os_str().is_empty() {
        return Err(PublishError::OutDir("the output folder has no name".into()));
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
                "{} must not be, contain, or be inside {}",
                root.display(),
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

/// Name for the long texts of one build. See [`super::texts`].
pub(super) fn text_file(root: &Path) -> Result<PathBuf, PublishError> {
    sibling(root, "text")
}

/// Create the folder for a frozen copy of the site.
pub(crate) fn stage_snapshot(root: &Path) -> Result<PathBuf, PublishError> {
    let dir = sibling(root, "snap")?;
    fs::create_dir(&dir)?;
    Ok(dir)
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
        .map_err(|e| match e {
            rustix::io::Errno::LOOP => {
                PublishError::OutDir(format!("{} is a symbolic link", path.display()))
            }
            e => std::io::Error::new(
                std::io::Error::from(e).kind(),
                format!("cannot open {}: {e}", path.display()),
            )
            .into(),
        })?;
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

fn spare(root: &Path) -> Result<PathBuf, PublishError> {
    let name = root
        .file_name()
        .ok_or_else(|| PublishError::OutDir("no folder name".into()))?
        .to_string_lossy();
    Ok(root.with_file_name(format!(".{name}.gesso-spare")))
}

/// Where an incremental publish remembers what is in `root`.
pub(crate) fn cache_file(root: &Path) -> Result<PathBuf, PublishError> {
    let name = root
        .file_name()
        .ok_or_else(|| PublishError::OutDir("no folder name".into()))?
        .to_string_lossy();
    Ok(root.with_file_name(format!(".{name}.gesso-cache")))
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

/// Stage in the spare site next to `root`: everything in it is removed except
/// the files listed in `reuse` that are links to that very file of the live
/// site, and `folders`, which the new site has too. Returns the folder and the
/// files that are still in place.
pub(crate) fn stage_spare(
    root: &Path,
    reuse: &HashMap<String, Stamp>,
    folders: &HashSet<&str>,
) -> Result<(PathBuf, HashSet<String>), PublishError> {
    let spare = spare(root)?;
    match fs::symlink_metadata(&spare) {
        Ok(m) if m.is_dir() => {}
        Ok(_) => {
            fs::remove_file(&spare)?;
            fs::create_dir(&spare)?;
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => fs::create_dir(&spare)?,
        Err(e) => return Err(e.into()),
    }
    let (kept, _) = sweep_in(
        &spare,
        &Sweep {
            spare: &spare,
            root,
            reuse,
            folders,
        },
    )?;
    Ok((spare, kept.into_iter().collect()))
}

struct Sweep<'a> {
    spare: &'a Path,
    root: &'a Path,
    reuse: &'a HashMap<String, Stamp>,
    folders: &'a HashSet<&'a str>,
}

/// Remove `path` unless it is, or contains, something to keep. Returns the
/// files that stay, and whether `path` does. Links are removed, never followed.
fn sweep(path: &Path, all: &Sweep<'_>) -> std::io::Result<(Vec<String>, bool)> {
    let found = fs::symlink_metadata(path)?;
    let rel = path.strip_prefix(all.spare).ok().and_then(Path::to_str);
    if !found.is_dir() {
        let same = |rel: &&str| {
            let stamp = all.reuse.get(*rel);
            stamp.is_some_and(|stamp| Stamp::in_meta(&found) == Some(*stamp))
                && same_file(&found, &all.root.join(rel))
        };
        if let Some(rel) = rel.filter(same) {
            return Ok((vec![rel.to_owned()], true));
        }
        fs::remove_file(path)?;
        return Ok((Vec::new(), false));
    }
    let (kept, mut stays) = sweep_in(path, all)?;
    if !stays {
        stays = rel.is_some_and(|rel| all.folders.contains(rel));
        if !stays {
            fs::remove_dir(path)?;
        }
    }
    Ok((kept, stays))
}

/// [`sweep`] everything in a folder. The items of a collection share one, so
/// its entries are what is worth several threads.
fn sweep_in(dir: &Path, all: &Sweep<'_>) -> std::io::Result<(Vec<String>, bool)> {
    let entries: Vec<PathBuf> = fs::read_dir(dir)?
        .map(|e| e.map(|e| e.path()))
        .collect::<Result<_, _>>()?;
    let (mut kept, mut stays) = (Vec::new(), false);
    for swept in super::parallel(&entries, |path| sweep(path, all)) {
        let (files, one) = swept?;
        kept.extend(files);
        stays |= one;
    }
    Ok((kept, stays))
}

#[cfg(unix)]
fn same_file(a: &fs::Metadata, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    fs::symlink_metadata(b).is_ok_and(|b| (a.dev(), a.ino()) == (b.dev(), b.ino()))
}

/// Without file identities nothing is kept, and unchanged files are linked.
#[cfg(not(unix))]
fn same_file(_a: &fs::Metadata, _b: &Path) -> bool {
    false
}

/// Create a folder of the new site; one kept by [`stage_spare`] is fine.
pub(crate) fn make_dir(path: &Path) -> std::io::Result<()> {
    match fs::create_dir(path) {
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            if fs::symlink_metadata(path)?.is_dir() {
                Ok(())
            } else {
                Err(e)
            }
        }
        made => made,
    }
}

/// [`make_dir`] for each folder of `rel` below `root`. Mostly all but the last
/// are there, as the pages of a collection share them.
pub(crate) fn make_dirs(root: &Path, rel: &str) -> std::io::Result<()> {
    match make_dir(&root.join(rel)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        made => return made,
    }
    let mut dir = root.to_path_buf();
    for name in rel.split('/') {
        dir.push(name);
        make_dir(&dir)?;
    }
    Ok(())
}

/// Swap `staging` in at `root`. Call with the [`lock`] held. A spare staging
/// folder is left holding the site that was live until now.
pub(crate) fn commit(root: &Path, staging: &Path) -> Result<(), PublishError> {
    let keep = spare(root)? == staging;
    check_replaceable(root)?;
    if fs::symlink_metadata(root).is_err() {
        fs::rename(staging, root)?;
        sync_parent(root);
        return Ok(());
    }
    if exchange(staging, root)? {
        sync_parent(root);
        // `staging` now holds the previous site.
        if !keep {
            discard(staging);
        }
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
    sync_parent(root);
    // remove_dir_all does not follow symlinks.
    let done = if keep {
        fs::rename(&old, staging)
    } else {
        fs::remove_dir_all(&old)
    };
    if let Err(e) = done {
        tracing::warn!(error = %e, old = %old.display(), "could not remove previous output");
    }
    Ok(())
}

/// Make the swap itself durable. Either site is complete, so a failure here
/// only means a power cut may bring the previous one back.
fn sync_parent(root: &Path) {
    let synced = root
        .parent()
        .map_or(Ok(()), |dir| fs::File::open(dir).and_then(|d| flush(&d)));
    if let Err(e) = synced {
        tracing::warn!(error = %e, "could not flush the publish folder");
    }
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

/// Flush a finished staging folder to disk, so a power cut after the swap
/// cannot leave empty files behind. One flush for the whole batch: a full
/// device flush per file is what used to make large sites take minutes.
pub(crate) fn sync(staging: &Path, written: &[PathBuf]) -> Result<(), PublishError> {
    /// Above this many files one filesystem-wide flush is cheaper.
    #[cfg(target_os = "linux")]
    const FSYNC_EACH: usize = 64;
    #[cfg(target_os = "linux")]
    if written.len() > FSYNC_EACH {
        match rustix::fs::syncfs(fs::File::open(staging)?) {
            Ok(()) => return Ok(()),
            Err(rustix::io::Errno::NOSYS) => {}
            Err(e) => return Err(std::io::Error::from(e).into()),
        }
    }
    for done in super::parallel(written, |path| flush(&fs::File::open(path)?)) {
        done?;
    }
    // On macOS `fsync` only reaches the drive's cache; this last full flush
    // makes everything handed over above durable too.
    fs::File::open(staging)?.sync_all()?;
    Ok(())
}

#[cfg(unix)]
fn flush(file: &fs::File) -> std::io::Result<()> {
    rustix::fs::fsync(file).map_err(Into::into)
}

#[cfg(not(unix))]
fn flush(file: &fs::File) -> std::io::Result<()> {
    file.sync_all()
}

/// Remove folders an interrupted publish left next to `root`, and put the
/// previous site back if the crash happened between the two fallback renames.
/// Returns how many were removed. Call with the [`lock`] held.
pub(crate) fn clean_stale(root: &Path) -> std::io::Result<usize> {
    let (Some(parent), Some(name)) = (root.parent(), root.file_name()) else {
        return Ok(0);
    };
    let name = name.to_string_lossy();
    let [new, old, snap, text] =
        ["new", "old", "snap", "text"].map(|tag| format!(".{name}.gesso-{tag}-"));
    let mut stale = Vec::new();
    for entry in fs::read_dir(parent)? {
        let entry = entry?;
        let file = entry.file_name().to_string_lossy().into_owned();
        let ours = [&new, &old, &snap, &text].into_iter().any(|tag| {
            file.strip_prefix(tag.as_str())
                .is_some_and(|s| s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        });
        if ours && entry.file_type()?.is_dir() {
            stale.push((file.starts_with(&old), entry.path()));
        } else if ours && file.starts_with(&text) {
            fs::remove_file(entry.path())?;
        }
    }
    if fs::symlink_metadata(root).is_err() {
        if let Some(i) = stale
            .iter()
            .position(|(is_old, path)| *is_old && path.join(MANIFEST).is_file())
        {
            let (_, previous) = stale.swap_remove(i);
            fs::rename(previous, root)?;
        }
    }
    let count = stale.len();
    for (_, path) in stale {
        fs::remove_dir_all(path)?;
    }
    Ok(count)
}

/// Size and modification time of a regular file: enough to notice that
/// someone changed a published file since we wrote it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Stamp(u64, u64, u32);

impl Stamp {
    /// `None` for anything but a regular file (symlinks are not followed).
    pub(crate) fn of(path: &Path) -> Option<Self> {
        Self::in_meta(&fs::symlink_metadata(path).ok()?)
    }

    fn in_meta(meta: &fs::Metadata) -> Option<Self> {
        let at = Some(meta).filter(|m| m.is_file())?.modified().ok()?;
        let at = at.duration_since(std::time::UNIX_EPOCH).ok()?;
        Some(Self(meta.len(), at.as_secs(), at.subsec_nanos()))
    }

    pub(crate) fn len(self) -> u64 {
        self.0
    }
}

/// Hard-link an already published file into the new site if it is still the
/// file `stamp` describes. `false` means the caller has to write it again.
pub(crate) fn reuse(published: &Path, stamp: Stamp, dest: &Path) -> bool {
    if Stamp::of(published) != Some(stamp) || fs::hard_link(published, dest).is_err() {
        return false;
    }
    // Checked on the link itself: `published` may have been replaced meanwhile.
    if Stamp::of(dest) == Some(stamp) {
        return true;
    }
    let _ = fs::remove_file(dest);
    false
}

/// What a file looks like that was written a moment ago.
pub(crate) fn stamp_of_new(path: &Path) -> std::io::Result<Stamp> {
    let gone = || format!("{} disappeared while publishing", path.display());
    Stamp::of(path).ok_or_else(|| std::io::Error::other(gone()))
}

/// Remove a file that [`stage_spare`] kept, and the folders it leaves empty.
pub(crate) fn take_out(staging: &Path, rel: &str) -> std::io::Result<()> {
    match fs::remove_file(staging.join(rel)) {
        // A copy that did not fit a changed file any more is gone already.
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let folders = Path::new(rel).ancestors().skip(1);
    for folder in folders.filter(|folder| !folder.as_os_str().is_empty()) {
        // Refused while something is in it.
        if fs::remove_dir(staging.join(folder)).is_err() {
            break;
        }
    }
    Ok(())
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
    /// Hash of every file's path and content, so two publishes of the same
    /// site can be told to be the same. Empty when an older Gesso wrote it.
    #[serde(default)]
    pub build: String,
    pub files: Vec<String>,
}

/// The manifest of an earlier publish, or `None` when `dir` has none.
pub(crate) fn read_manifest(dir: &Path) -> Option<Manifest> {
    serde_json::from_slice(&fs::read(dir.join(MANIFEST)).ok()?).ok()
}

/// Record what this publish wrote. Marks the folder as gesso's.
pub(crate) fn write_manifest(dir: &Path, build: &str, files: &[&str]) -> Result<(), PublishError> {
    let body = serde_json::to_vec_pretty(&Manifest {
        version: 1,
        build: build.to_owned(),
        files: files.iter().map(|file| (*file).to_owned()).collect(),
    })
    .map_err(|e| PublishError::OutDir(format!("manifest: {e}")))?;
    write_new(&dir.join(MANIFEST), &body)
}

/// Build id of the site in `dir`, if gesso published one there.
pub(crate) fn live_build(dir: &Path) -> Option<String> {
    read_manifest(dir)
        .map(|manifest| manifest.build)
        .filter(|build| !build.is_empty())
}

/// Create a new file (O_CREAT|O_EXCL: never opens an existing path or link).
/// Not flushed; [`sync`] does that once for the whole site.
pub(crate) fn write_new(path: &Path, bytes: &[u8]) -> Result<(), PublishError> {
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    f.write_all(bytes)?;
    Ok(())
}
