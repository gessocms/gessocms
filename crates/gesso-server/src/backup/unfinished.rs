//! The files that a backup writes before it is complete. They are as large as the
//! site, so none may stay behind. They go when the backup ends, also when somebody
//! stops it. Those of a program that was killed go before the next backup, and when
//! Gesso starts.
//!
//! To tell them from those of a backup that is still at work, each folder has a
//! mark meanwhile: a small file that is locked. The system lets go of the lock
//! however the program ends.

use super::{random_id, BackupError};
use crate::datadir;
use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Longer than any backup takes. Counts where files have no mark, as those of older
/// versions, and where the system has no locks.
pub(super) const ABANDONED: Duration = Duration::from_secs(24 * 60 * 60);

const MARK: &str = ".gesso-at-work-";
const TAGS: [&str; 4] = ["vac", "tar", "key", "list"];

/// The place of one backup in one folder. Dropping it removes what it wrote there.
pub(super) struct Unfinished {
    folder: PathBuf,
    id: String,
    files: Vec<PathBuf>,
    mark: PathBuf,
    /// Holds the lock.
    _locked: File,
}

impl Unfinished {
    /// Clear up in `folder`, and take a place there.
    pub fn beside(file: &Path) -> Result<Self, BackupError> {
        let folder = folder_of(file);
        sweep(&folder);
        loop {
            let id = random_id()?;
            let mark = folder.join(format!("{MARK}{id}"));
            let locked = datadir::create_private_file(&mark)?;
            match locked.try_lock() {
                // Somebody who clears up may have taken it for an old one before it
                // was locked.
                Ok(()) if !mark.exists() => continue,
                Err(TryLockError::WouldBlock) => continue,
                Ok(()) => {}
                Err(TryLockError::Error(e)) if e.kind() == io::ErrorKind::Unsupported => {}
                Err(TryLockError::Error(e)) => {
                    let _ = fs::remove_file(&mark);
                    return Err(e.into());
                }
            }
            return Ok(Self {
                folder,
                id,
                files: Vec::new(),
                mark,
                _locked: locked,
            });
        }
    }

    /// The name for one more file, beside the finished `file`.
    pub fn file(&mut self, file: &Path, tag: &str) -> PathBuf {
        let name = file.file_name().and_then(|n| n.to_str()).unwrap_or("gesso");
        let path = self.folder.join(format!(".{name}.gesso-{tag}-{}", self.id));
        self.files.push(path.clone());
        path
    }
}

impl Drop for Unfinished {
    fn drop(&mut self) {
        for file in self.files.iter().chain([&self.mark]) {
            let _ = fs::remove_file(file);
        }
    }
}

fn folder_of(file: &Path) -> PathBuf {
    match file.parent() {
        Some(folder) if !folder.as_os_str().is_empty() => folder.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

/// Remove what backups left in `folder` that no longer run.
pub(super) fn sweep(folder: &Path) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    let (mut marks, mut files) = (BTreeMap::new(), Vec::new());
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if let Some(id) = name.strip_prefix(MARK) {
            marks.insert(id.to_owned(), entry.path());
        } else if let Some(id) = id_of(name) {
            files.push((id.to_owned(), entry.path()));
        }
    }
    let mut at_work = HashSet::new();
    for (id, mark) in &marks {
        let opened = OpenOptions::new().read(true).write(true).open(mark);
        let Ok(opened) = opened else { continue };
        match opened.try_lock() {
            Ok(()) => {
                let mut its = files.iter().filter(|(of, _)| of == id);
                // With one that cannot be removed, the mark stays for the next time.
                if its.all(|(_, file)| fs::remove_file(file).is_ok()) {
                    let _ = fs::remove_file(mark);
                }
            }
            Err(TryLockError::WouldBlock) => {
                at_work.insert(id);
            }
            Err(TryLockError::Error(_)) => {}
        }
    }
    let old = |path: &Path| {
        let age = || fs::metadata(path).ok()?.modified().ok()?.elapsed().ok();
        age().is_some_and(|age| age > ABANDONED)
    };
    for (id, path) in files.iter().map(|(id, path)| (id, path)).chain(&marks) {
        if !at_work.contains(id) && old(path) {
            let _ = fs::remove_file(path);
        }
    }
}

/// What stands at the end of a name of [`Unfinished::file`].
fn id_of(name: &str) -> Option<&str> {
    TAGS.iter().find_map(|tag| {
        let (start, id) = name.rsplit_once(&format!(".gesso-{tag}-"))?;
        let ours =
            start.starts_with('.') && id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit());
        ours.then_some(id)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_nobody_works_on_goes() {
        let tmp = tempfile::tempdir().unwrap();
        let out = tmp.path().join("gesso-1.tar.gz");
        let mut at_work = Unfinished::beside(&out).unwrap();
        let half = at_work.file(&out, "tar");
        fs::write(&half, b"half").unwrap();

        // As a program leaves it that was killed a moment ago.
        let id = "0123456789abcdef";
        let killed = tmp.path().join(format!(".gesso.db.gesso-vac-{id}"));
        let its_mark = tmp.path().join(format!("{MARK}{id}"));
        // Of an older version, which made no mark.
        let recent = tmp.path().join(".gesso.db.gesso-vac-fedcba9876543210");
        let old = tmp.path().join(".gesso.db.gesso-key-aaaaaaaaaaaaaaaa");
        let mine = tmp.path().join("gesso.db");
        for file in [&killed, &its_mark, &recent, &old, &mine] {
            fs::write(file, b"x").unwrap();
        }
        let long_ago = std::time::SystemTime::now() - ABANDONED * 2;
        for file in [&old, &mine, &half] {
            let file = OpenOptions::new().write(true).open(file).unwrap();
            file.set_modified(long_ago).unwrap();
        }

        sweep(tmp.path());
        assert!(!killed.exists() && !its_mark.exists() && !old.exists());
        assert!(half.exists() && recent.exists() && mine.exists());

        drop(at_work);
        let left: Vec<_> = fs::read_dir(tmp.path()).unwrap().flatten().collect();
        assert_eq!(left.len(), 2, "{left:?}");
    }

    #[test]
    fn names_of_others_are_left_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("gesso.db");
        let mut place = Unfinished::beside(&file).unwrap();
        for tag in TAGS {
            let path = place.file(&file, tag);
            let name = path.file_name().unwrap().to_str().unwrap();
            assert_eq!(id_of(name), Some(place.id.as_str()));
        }
        for other in [
            ".gesso.db",
            "gesso.db",
            ".gesso-tar-x",
            "a.gesso-tar-0123456789abcdef",
            ".a.gesso-incoming-0123456789abcdef",
        ] {
            assert_eq!(id_of(other), None, "{other}");
        }
    }
}
