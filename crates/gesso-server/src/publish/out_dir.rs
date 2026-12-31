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
//! - A whole site is built in a fresh sibling folder (`create_dir`, so it
//!   cannot be a planted path), then swapped in with one atomic
//!   `renameat2(RENAME_EXCHANGE)` (Linux; `RENAME_SWAP` on macOS): readers of
//!   `--out` always see either the old site or the new one, never a missing
//!   folder. `--out` stays a plain directory, so any static host can serve it.
//!   Where the exchange is unsupported, two renames are used instead and the
//!   old site is put back if the second one fails.
//! - An incremental publish makes only the files that differ, in such a folder
//!   too, and moves each to its place in `--out` ([`put`]). A page is one file,
//!   so nobody ever gets half of one. While some are in place and others are
//!   not, a mark beside the folder says so ([`begin`]). See [`super::steps`] for
//!   the order they go in.
//! - On any error the staging folder is removed. What an interrupted publish
//!   left to do is found by the next one, which compares the folder with what
//!   the last complete one wrote ([`survey`]).

use super::PublishError;
use crate::datadir;
use gesso_db::live_log::Seen;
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

fn beside(root: &Path, tag: &str) -> Result<PathBuf, PublishError> {
    let name = root
        .file_name()
        .ok_or_else(|| PublishError::OutDir("no folder name".into()))?
        .to_string_lossy();
    Ok(root.with_file_name(format!(".{name}.gesso-{tag}")))
}

/// Say that `root` holds parts of two sites, until [`end`].
pub(crate) fn begin(root: &Path) -> Result<(), PublishError> {
    Ok(fs::write(beside(root, "unfinished")?, "")?)
}

pub(crate) fn end(root: &Path) -> Result<(), PublishError> {
    match fs::remove_file(beside(root, "unfinished")?) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

/// A publish began to change `root` and has not come to its end.
pub(crate) fn is_unfinished(root: &Path) -> bool {
    beside(root, "unfinished").is_ok_and(|mark| fs::symlink_metadata(mark).is_ok())
}

/// What the database had last when `root` was brought up to date, and when
/// something for a location begins or ends after that.
pub(crate) fn read_seen(root: &Path) -> Option<(Seen, Option<i64>)> {
    let text = fs::read_to_string(beside(root, "seen").ok()?).ok()?;
    let (seen, due) = match text.split_once('\n') {
        Some((seen, due)) => (seen, Some(due.parse().ok()?)),
        None => (text.as_str(), None),
    };
    Some((Seen::parse(seen)?, due))
}

/// Write it down, or forget it. Losing it only costs time at the next start.
pub(crate) fn write_seen(
    root: &Path,
    seen: Option<&Seen>,
    due: Option<i64>,
) -> std::io::Result<()> {
    let Ok(file) = beside(root, "seen") else {
        return Ok(());
    };
    let Some(seen) = seen else {
        return match fs::remove_file(file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    };
    let mut text = seen.text();
    if let Some(due) = due {
        text = format!("{text}\n{due}");
    }
    if fs::read_to_string(&file).is_ok_and(|before| before == text) {
        return Ok(());
    }
    let new = file.with_extension("gesso-seen-new");
    fs::write(&new, text)?;
    fs::rename(new, file)
}

/// Remove the second copy of the site that Gesso kept until version 0.1.
pub(crate) fn remove_spare(root: &Path) -> std::io::Result<()> {
    let Ok(spare) = beside(root, "spare") else {
        return Ok(());
    };
    match fs::remove_dir_all(spare) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Where an incremental publish remembers what is in `root`.
pub(crate) fn cache_file(root: &Path) -> Result<PathBuf, PublishError> {
    beside(root, "cache")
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

/// How a folder differs from what a publish wrote there.
#[derive(Default)]
pub(crate) struct Survey {
    /// Files that are missing or were changed.
    pub bad: HashSet<String>,
    /// Files and empty folders that nobody published.
    pub strays: Vec<String>,
}

/// Compare every file in `root` with `known`. Links are removed, never followed.
pub(crate) fn survey(root: &Path, known: &HashMap<String, Stamp>) -> std::io::Result<Survey> {
    let mut found = Found::default();
    look_in(root, "", known, &mut found)?;
    let good: HashSet<&str> = found.good.iter().map(String::as_str).collect();
    let bad = known.keys().filter(|rel| !good.contains(rel.as_str()));
    Ok(Survey {
        bad: bad.cloned().collect(),
        strays: found.strays,
    })
}

#[derive(Default)]
struct Found {
    good: Vec<String>,
    strays: Vec<String>,
}

/// The entries of one collection share a folder, so what is in one is worth
/// several threads.
fn look_in(
    dir: &Path,
    rel: &str,
    known: &HashMap<String, Stamp>,
    found: &mut Found,
) -> std::io::Result<()> {
    let entries = fs::read_dir(dir)?.collect::<Result<Vec<_>, _>>()?;
    if entries.is_empty() && !rel.is_empty() {
        found.strays.push(rel.to_owned());
    }
    for looked in super::parallel(&entries, |entry| -> std::io::Result<Found> {
        let mut found = Found::default();
        let (path, name) = (entry.path(), entry.file_name());
        let kind = entry.file_type()?;
        let name = name.to_str().filter(|_| kind.is_dir() || kind.is_file());
        let Some(name) = name else {
            match kind.is_dir() {
                true => fs::remove_dir_all(&path)?,
                false => fs::remove_file(&path)?,
            }
            return Ok(found);
        };
        let rel = match rel {
            "" => name.to_owned(),
            rel => format!("{rel}/{name}"),
        };
        if kind.is_dir() {
            look_in(&path, &rel, known, &mut found)?;
        } else if let Some(stamp) = known.get(rel.as_str()) {
            if Stamp::of(&path) == Some(*stamp) {
                found.good.push(rel);
            }
        } else if rel != MANIFEST {
            found.strays.push(rel);
        }
        Ok(found)
    }) {
        let looked = looked?;
        found.good.extend(looked.good);
        found.strays.extend(looked.strays);
    }
    Ok(())
}

/// Move the file at `rel` from `staging` to its place in `root`, with `copies`,
/// the names its compressed copies can have. Someone who asks for it meanwhile
/// gets either the old file or the new one.
pub(crate) fn put(
    staging: &Path,
    root: &Path,
    rel: &str,
    copies: impl Iterator<Item = String>,
) -> std::io::Result<()> {
    if let Some((folder, _)) = rel.rsplit_once('/') {
        make_way(root, folder)?;
    }
    let to = root.join(rel);
    if let Err(e) = fs::rename(staging.join(rel), &to) {
        // An address that had others below it.
        if !fs::symlink_metadata(&to).is_ok_and(|there| there.is_dir()) {
            return Err(e);
        }
        fs::remove_dir_all(&to)?;
        fs::rename(staging.join(rel), &to)?;
    }
    put_copies(staging, root, copies)
}

/// [`put`] for compressed copies alone. One that was not made again goes.
pub(crate) fn put_copies(
    staging: &Path,
    root: &Path,
    copies: impl Iterator<Item = String>,
) -> std::io::Result<()> {
    for copy in copies {
        let to = root.join(&copy);
        let done = match fs::rename(staging.join(&copy), &to) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => fs::remove_file(&to),
            done => done,
        };
        match done {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    Ok(())
}

/// Make each folder of `rel` below `root`. Whatever else has such a name, a
/// link among it, goes: nothing is ever written through one.
fn make_way(root: &Path, rel: &str) -> std::io::Result<()> {
    let mut dir = root.to_path_buf();
    for name in rel.split('/') {
        dir.push(name);
        match fs::symlink_metadata(&dir) {
            Ok(there) if there.is_dir() => continue,
            Ok(_) => fs::remove_file(&dir)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        make_dir(&dir)?;
    }
    Ok(())
}

/// Create a folder of the new site; one that is there is fine.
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

/// Give the folder of a site another name. Windows refuses that while somebody
/// reads a file in it, which takes a moment, so there it is tried for a while.
fn rename_site(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::time::{Duration, Instant};
    const PATIENCE: Duration = Duration::from_secs(10);
    /// Access is denied, and used by somebody else.
    const IN_USE: [i32; 2] = [5, 32];
    let started = Instant::now();
    loop {
        match fs::rename(from, to) {
            Err(e)
                if cfg!(windows)
                    && e.raw_os_error().is_some_and(|code| IN_USE.contains(&code))
                    && started.elapsed() < PATIENCE =>
            {
                std::thread::sleep(Duration::from_millis(5));
            }
            done => return done,
        }
    }
}

/// Swap `staging` in at `root`. Call with the [`lock`] held.
pub(crate) fn commit(root: &Path, staging: &Path) -> Result<(), PublishError> {
    check_replaceable(root)?;
    if fs::symlink_metadata(root).is_err() {
        rename_site(staging, root)?;
        sync_parent(root);
        return Ok(());
    }
    if exchange(staging, root)? {
        sync_parent(root);
        // `staging` now holds the previous site. On macOS somebody who asked for a
        // page just before the swap can still be on the way into that folder, and
        // would find nothing in it. Measured: 5 of 13,000 swaps with many readers,
        // none after this moment, and none of 31,000 on Linux without it.
        if cfg!(target_vendor = "apple") {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        discard(staging);
        return Ok(());
    }
    let old = sibling(root, "old")?;
    rename_site(root, &old)?;
    if let Err(e) = rename_site(staging, root) {
        if let Err(back) = rename_site(&old, root) {
            tracing::error!(error = %back, old = %old.display(), "could not restore previous output");
        }
        return Err(e.into());
    }
    sync_parent(root);
    // remove_dir_all does not follow symlinks.
    if let Err(e) = fs::remove_dir_all(&old) {
        tracing::warn!(error = %e, old = %old.display(), "could not remove previous output");
    }
    Ok(())
}

/// Make the swap itself durable. Either site is complete, so a failure here
/// only means a power cut may bring the previous one back.
fn sync_parent(root: &Path) {
    // Windows cannot open a folder for this and does not need it.
    #[cfg(unix)]
    if let Err(e) = root
        .parent()
        .map_or(Ok(()), |dir| fs::File::open(dir).and_then(|d| flush(&d)))
    {
        tracing::warn!(error = %e, "could not flush the publish folder");
    }
    let _ = root;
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

/// Above this many files one filesystem-wide flush is cheaper.
#[cfg(target_os = "linux")]
pub(crate) const FSYNC_EACH: usize = 64;

/// Flush a finished staging folder to disk, so a power cut after the swap
/// cannot leave empty files behind. One flush for the whole batch: a full
/// device flush per file is what used to make large sites take minutes.
pub(crate) fn sync(staging: &Path, written: &[PathBuf]) -> Result<(), PublishError> {
    #[cfg(target_os = "linux")]
    if written.len() > FSYNC_EACH {
        match rustix::fs::syncfs(fs::File::open(staging)?) {
            Ok(()) => return Ok(()),
            Err(rustix::io::Errno::NOSYS) => {}
            Err(e) => return Err(std::io::Error::from(e).into()),
        }
    }
    Ok(sync_each(staging, written)?)
}

/// [`sync`] that asks for every one of `written`, so that each can say what went
/// wrong, on any file system.
pub(crate) fn sync_each(staging: &Path, written: &[PathBuf]) -> std::io::Result<()> {
    for done in super::parallel(written, |path| flush(&datadir::open_to_sync(path)?)) {
        done?;
    }
    // On macOS `fsync` only reaches the drive's cache; this last full flush
    // makes everything handed over above durable too.
    datadir::sync_dir(staging)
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

/// What a file looks like that was written a moment ago.
pub(crate) fn stamp_of_new(path: &Path) -> std::io::Result<Stamp> {
    let gone = || format!("{} disappeared while publishing", path.display());
    Stamp::of(path).ok_or_else(|| std::io::Error::other(gone()))
}

/// Whether two names are one file, as `a` and `A` are on a disk that takes no
/// notice of capitals.
pub(crate) fn is_one_file(root: &Path, a: &str, b: &str) -> bool {
    let real = |rel| fs::canonicalize(root.join(rel)).ok();
    real(a).is_some_and(|a| real(b) == Some(a))
}

/// Whether what is found as `rel` has exactly this name, capitals included.
pub(crate) fn is_spelled(root: &Path, rel: &str) -> bool {
    let (top, real) = (fs::canonicalize(root), fs::canonicalize(root.join(rel)));
    top.is_ok_and(|top| real.is_ok_and(|real| real.strip_prefix(top) == Ok(Path::new(rel))))
}

/// Give what is already found as `rel` exactly this name, for a disk that finds
/// it in other capitals too. Says whether there was anything.
pub(crate) fn respell(root: &Path, rel: &str) -> std::io::Result<bool> {
    let path = root.join(rel);
    if fs::symlink_metadata(&path).is_err() {
        return Ok(false);
    }
    let (top, real) = (fs::canonicalize(root)?, fs::canonicalize(&path)?);
    let mut at = root.to_owned();
    if let Ok(real) = real.strip_prefix(top) {
        for (is, name) in real.components().zip(Path::new(rel).components()) {
            if is != name {
                fs::rename(at.join(is), at.join(name))?;
            }
            at.push(name);
        }
    }
    Ok(true)
}

/// Remove a file or an empty folder of `root`, and the folders it leaves empty.
pub(crate) fn take_out(root: &Path, rel: &str) -> std::io::Result<()> {
    let path = root.join(rel);
    let gone = match fs::symlink_metadata(&path) {
        Ok(there) if there.is_dir() => fs::remove_dir(&path),
        Ok(_) => fs::remove_file(&path),
        Err(e) => Err(e),
    };
    match gone {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        // Something has been put there since.
        Err(_) if path.is_dir() => return Ok(()),
        Err(e) => return Err(e),
    }
    let folders = Path::new(rel).ancestors().skip(1);
    for folder in folders.filter(|folder| !folder.as_os_str().is_empty()) {
        // Refused while something is in it.
        if fs::remove_dir(root.join(folder)).is_err() {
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
    /// Always empty: what is there is what the folder holds. Older versions want
    /// it to be here.
    #[serde(default)]
    files: Vec<String>,
}

/// The manifest of an earlier publish, or `None` when `dir` has none.
pub(crate) fn read_manifest(dir: &Path) -> Option<Manifest> {
    serde_json::from_slice(&fs::read(dir.join(MANIFEST)).ok()?).ok()
}

/// Record which site this is. Marks the folder as gesso's.
pub(crate) fn write_manifest(dir: &Path, build: &str) -> Result<(), PublishError> {
    let body = serde_json::to_vec_pretty(&Manifest {
        version: 1,
        build: build.to_owned(),
        files: Vec::new(),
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
