//! The data directory: who may read it, and which process is using it.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

/// Held by a running server for as long as it lives. The operating system
/// drops the lock when the process ends, however it ends, so the file itself
/// stays behind and means nothing on its own.
const LOCK_NAME: &str = "gesso.lock";

/// Exclusive use of a data directory. Released on drop.
#[derive(Debug)]
pub struct DataLock {
    _file: File,
}

#[derive(Debug, thiserror::Error)]
pub enum LockError {
    /// Another process holds the lock.
    #[error("in use by another process")]
    Held,
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// Take the lock for `dir`, which must exist. Uses `flock` on Unix and
/// `LockFileEx` on Windows through the standard library.
pub fn lock(dir: &Path) -> Result<DataLock, LockError> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    owner_only(&mut options);
    let mut file = options.open(dir.join(LOCK_NAME))?;
    match file.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => return Err(LockError::Held),
        // Some network filesystems have no locks. Running there worked before
        // the lock existed, so carry on without one.
        Err(TryLockError::Error(e)) if e.kind() == io::ErrorKind::Unsupported => {
            tracing::warn!(dir = %dir.display(), "this filesystem has no file locks; make sure only one Gesso uses it");
        }
        Err(TryLockError::Error(e)) => return Err(e.into()),
    }
    // For the person looking at a locked directory. Never read by Gesso as
    // proof that anything is running.
    let _ = file
        .set_len(0)
        .and_then(|()| writeln!(file, "{}", std::process::id()));
    Ok(DataLock { _file: file })
}

/// Process id the lock holder wrote, for messages only. Windows does not let
/// others read a locked file, so there it is always `None`.
pub fn lock_holder(dir: &Path) -> Option<u32> {
    let mut text = String::new();
    File::open(dir.join(LOCK_NAME))
        .ok()?
        .take(32)
        .read_to_string(&mut text)
        .ok()?;
    text.trim().parse().ok()
}

/// Create `dir` for this user only, or take access away from everyone else
/// when it already exists. A directory owned by someone else is left alone
/// with a warning: a volume can be set up that way on purpose.
pub fn create_private(dir: &Path) -> io::Result<()> {
    if !dir.is_dir() {
        fs::create_dir_all(dir)?;
        return restrict_dir(dir);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(dir)?.permissions().mode() & 0o777;
        if mode & 0o077 != 0 {
            match restrict_dir(dir) {
                Ok(()) => tracing::info!(
                    dir = %dir.display(),
                    "removed other users' access to the data directory (mode {mode:o} is now 700)"
                ),
                Err(e) => tracing::warn!(
                    dir = %dir.display(),
                    error = %e,
                    "other users on this machine may be able to read the data directory"
                ),
            }
        }
    }
    Ok(())
}

/// Make sure SQLite creates the database, `-wal` and `-shm` readable by this
/// user only. It copies the mode of the database file to the other two, so an
/// empty file with the right mode has to exist first.
pub fn protect_database(file: &Path) -> io::Result<()> {
    if !file.exists() {
        match create_private_file(file) {
            Ok(_) => return Ok(()),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    for path in database_files(file) {
        if path.is_file() {
            if let Err(e) = restrict_file(&path) {
                tracing::warn!(file = %path.display(), error = %e, "could not restrict access to the database");
            }
        }
    }
    Ok(())
}

/// The write-ahead log, its index, and the database, in the order they are
/// safe to move away: the log only matters next to its database.
pub fn database_files(file: &Path) -> [PathBuf; 3] {
    let with = |suffix: &str| {
        let mut name = file.as_os_str().to_owned();
        name.push(suffix);
        PathBuf::from(name)
    };
    [with("-wal"), with("-shm"), file.to_path_buf()]
}

/// New file only this user can read. Fails if anything is at `path`.
pub fn create_private_file(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    owner_only(&mut options);
    options.open(path)
}

fn owner_only(options: &mut OpenOptions) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let _ = options;
}

pub fn restrict_dir(path: &Path) -> io::Result<()> {
    set_mode(path, 0o700)
}

pub fn restrict_file(path: &Path) -> io::Result<()> {
    set_mode(path, 0o600)
}

fn set_mode(path: &Path, mode: u32) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // Nothing to do for a private file that belongs to someone else.
        if fs::metadata(path)?.permissions().mode() & 0o777 & !mode != 0 {
            fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
        }
    }
    let _ = (path, mode);
    Ok(())
}

/// Open a finished file to flush it to disk. Windows flushes only what is open
/// for writing, and elsewhere a file may not allow that.
pub fn open_to_sync(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(cfg!(windows))
        .open(path)
}

/// Flush a directory entry (a rename, a new file) to disk. Windows cannot
/// open directories for this and does not need it.
pub fn sync_dir(dir: &Path) -> io::Result<()> {
    #[cfg(unix)]
    File::open(dir)?.sync_all()?;
    let _ = dir;
    Ok(())
}

/// `20261222-101502` (UTC): sorts by time and is safe in file names.
pub fn stamp(ms: i64) -> String {
    let seconds = ms.div_euclid(1000).rem_euclid(86_400);
    format!(
        "{}-{:02}{:02}{:02}",
        crate::render::iso_date(ms).replace('-', ""),
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

/// `2026-12-22 10:15 UTC`, for people.
pub fn readable_time(ms: i64) -> String {
    let minutes = ms.div_euclid(60_000).rem_euclid(1440);
    format!(
        "{} {:02}:{:02} UTC",
        crate::render::iso_date(ms),
        minutes / 60,
        minutes % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_directory_has_one_user_at_a_time() {
        let tmp = tempfile::tempdir().unwrap();
        let held = lock(tmp.path()).unwrap();
        assert!(matches!(lock(tmp.path()), Err(LockError::Held)));
        #[cfg(unix)]
        assert_eq!(lock_holder(tmp.path()), Some(std::process::id()));
        drop(held);
        // The file is still there, which must not matter.
        assert!(tmp.path().join(LOCK_NAME).is_file());
        lock(tmp.path()).unwrap();
    }

    #[test]
    fn stamps_sort_and_read_well() {
        assert_eq!(stamp(0), "19700101-000000");
        assert_eq!(stamp(1_797_934_502_123), "20261222-101502");
        assert_eq!(readable_time(1_797_934_502_123), "2026-12-22 10:15 UTC");
    }

    #[test]
    fn a_finished_file_is_flushed_by_its_name_and_stays_as_it_is() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("done");
        fs::write(&path, "all of it").unwrap();
        open_to_sync(&path).unwrap().sync_all().unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"all of it");
        sync_dir(tmp.path()).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn directory_and_database_are_private() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        let tmp = tempfile::tempdir().unwrap();
        let fresh = tmp.path().join("a").join("b");
        create_private(&fresh).unwrap();
        assert_eq!(mode(&fresh), 0o700);

        let old = tmp.path().join("old");
        fs::create_dir(&old).unwrap();
        fs::set_permissions(&old, fs::Permissions::from_mode(0o755)).unwrap();
        create_private(&old).unwrap();
        assert_eq!(mode(&old), 0o700);

        let db = old.join("gesso.db");
        protect_database(&db).unwrap();
        assert_eq!(mode(&db), 0o600);
        for file in database_files(&db) {
            fs::write(&file, b"x").unwrap();
            fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
        }
        protect_database(&db).unwrap();
        for file in database_files(&db) {
            assert_eq!(mode(&file), 0o600, "{}", file.display());
        }
    }
}
