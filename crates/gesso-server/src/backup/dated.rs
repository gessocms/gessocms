//! `gesso backup --dir … --keep …`, for a scheduler that runs the same command
//! every night: each archive has its date in the name, and older ones go when a
//! new one is complete.

use super::{BackupError, ARCHIVE_PREFIX, ARCHIVE_SUFFIX, WITH_KEY};
use crate::config::Config;
use crate::datadir;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Longer than any backup takes. What is older was left by one that was killed.
const ABANDONED: Duration = Duration::from_secs(24 * 60 * 60);

/// What one night did.
pub(super) struct Night {
    pub written: PathBuf,
    pub removed: Vec<PathBuf>,
    /// Those that should have gone, and why they are still there.
    pub stuck: Vec<(PathBuf, io::Error)>,
}

/// Write a new archive into `dir`. After that, only the newest `keep` of those
/// this command has written stay, and the new one always does.
pub(super) async fn write(
    config: &Config,
    dir: &Path,
    keep: Option<u32>,
    include_key: bool,
) -> Result<Night, BackupError> {
    if !dir.as_os_str().is_empty() && !dir.exists() {
        datadir::create_private(dir)?;
    }
    for folder in [
        Some(dir),
        config.database().file().as_deref().and_then(Path::parent),
    ] {
        folder.into_iter().for_each(sweep);
    }
    let written = loop {
        let path = dir.join(name(gesso_db::now_ms(), include_key));
        if !path.exists() {
            break path;
        }
        // Two within one second.
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    super::write_backup(config, &written, include_key).await?;
    let mut night = Night {
        written,
        removed: Vec::new(),
        stuck: Vec::new(),
    };
    let Some(keep) = keep else {
        return Ok(night);
    };
    let others = keep.saturating_sub(1) as usize;
    for old in older(dir, &night.written)?.into_iter().skip(others) {
        match fs::remove_file(&old) {
            Ok(()) => night.removed.push(old),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => night.stuck.push((old, error)),
        }
    }
    Ok(night)
}

/// `gesso-20261227-030000.tar.gz`, in UTC. The archives of the editor have other
/// names, so neither removes what the other made.
fn name(now: i64, with_key: bool) -> String {
    let key = if with_key { WITH_KEY } else { "" };
    format!(
        "{ARCHIVE_PREFIX}{}{key}{ARCHIVE_SUFFIX}",
        datadir::stamp(now)
    )
}

fn is_dated(name: &str) -> bool {
    let stem = name.strip_prefix(ARCHIVE_PREFIX);
    let Some(stem) = stem.and_then(|rest| rest.strip_suffix(ARCHIVE_SUFFIX)) else {
        return false;
    };
    let stamp = stem.strip_suffix(WITH_KEY).unwrap_or(stem).as_bytes();
    stamp.len() == 15
        && stamp.iter().enumerate().all(|(at, b)| {
            if at == 8 {
                *b == b'-'
            } else {
                b.is_ascii_digit()
            }
        })
}

/// All archives of this command but `new`, the newest first. `new` is not looked
/// up by its date: a computer whose clock is wrong would remove it at once.
fn older(dir: &Path, new: &Path) -> Result<Vec<PathBuf>, BackupError> {
    let folder = if dir.as_os_str().is_empty() {
        Path::new(".")
    } else {
        dir
    };
    let mut found = Vec::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name();
        let dated = name.to_str().is_some_and(is_dated);
        if dated && Some(name.as_os_str()) != new.file_name() && entry.file_type()?.is_file() {
            found.push(dir.join(name));
        }
    }
    found.sort_unstable_by(|a, b| b.cmp(a));
    Ok(found)
}

/// Remove what backups left that were killed, or every such night would take room
/// for good.
fn sweep(folder: &Path) {
    let folder = if folder.as_os_str().is_empty() {
        Path::new(".")
    } else {
        folder
    };
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let ours = entry.file_name().to_str().is_some_and(is_staging);
        let age = || entry.metadata().ok()?.modified().ok()?.elapsed().ok();
        if ours && age().is_some_and(|age| age > ABANDONED) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// A name of [`super::sibling_temp`].
fn is_staging(name: &str) -> bool {
    ["vac", "tar", "key"].iter().any(|tag| {
        let end = name.rsplit_once(&format!(".gesso-{tag}-"));
        end.is_some_and(|(start, random)| {
            start.starts_with('.')
                && random.len() == 16
                && random.bytes().all(|b| b.is_ascii_hexdigit())
        })
    })
}

#[cfg(test)]
mod tests {
    use super::super::tests::{cfg_for, seed};
    use super::*;

    #[test]
    fn only_names_of_this_command_count() {
        let made = name(1_798_340_400_000, false);
        assert_eq!(made, "gesso-20261227-030000.tar.gz");
        assert!(is_dated(&made));
        assert!(is_dated(&name(0, true)));
        for other in [
            "gesso-1798340400000.tar.gz",
            "gesso-20261227-030000.tar",
            "gesso-20261227-030000-old.tar.gz",
            "gesso-before-the-move.tar.gz",
            "pre-upgrade-20261227-030000-schema25.db",
            "20261227-030000.tar.gz",
        ] {
            assert!(!is_dated(other), "{other}");
        }
        for temp in [
            super::super::sibling_temp(Path::new("gesso.db"), "vac").unwrap(),
            super::super::sibling_temp(Path::new(&made), "tar").unwrap(),
        ] {
            assert!(is_staging(temp.to_str().unwrap()), "{temp:?}");
            assert!(!is_dated(temp.to_str().unwrap()), "{temp:?}");
        }
        for mine in [
            ".gesso.db",
            "gesso.db",
            ".gesso-tar-x",
            "a.gesso-tar-0123456789abcdef",
        ] {
            assert!(!is_staging(mine), "{mine}");
        }
    }

    #[tokio::test]
    async fn old_ones_go_after_the_new_one_is_there() {
        let tmp = tempfile::tempdir().unwrap();
        let (data, dir) = (tmp.path().join("data"), tmp.path().join("nightly"));
        seed(&data).await;
        let config = cfg_for(&data);
        fs::create_dir(&dir).unwrap();
        // One is from the future: a clock was wrong.
        for old in [
            "gesso-20990101-000000.tar.gz",
            "gesso-20200103-000000.tar.gz",
            "gesso-20200102-000000.tar.gz",
            "gesso-1577836800000.tar.gz",
            "notes.txt",
        ] {
            fs::write(dir.join(old), b"old").unwrap();
        }
        let killed = dir.join(".gesso-20200101-000000.tar.gz.gesso-tar-0123456789abcdef");
        let running = dir.join(".gesso-20200101-000000.tar.gz.gesso-tar-fedcba9876543210");
        fs::write(&running, b"half").unwrap();
        let long_ago = std::time::SystemTime::now() - ABANDONED * 2;
        let file = fs::File::create(&killed).unwrap();
        file.set_modified(long_ago).unwrap();
        let there = || {
            let names = fs::read_dir(&dir).unwrap();
            let mut names: Vec<_> = names.map(|e| e.unwrap().path()).collect();
            names.sort();
            names
        };

        let night = write(&config, &dir, Some(2), false).await.unwrap();
        super::super::verify_archive(&night.written).unwrap();
        assert!(!killed.exists());
        assert!(night.stuck.is_empty());
        assert_eq!(
            night.removed,
            [
                dir.join("gesso-20200103-000000.tar.gz"),
                dir.join("gesso-20200102-000000.tar.gz")
            ]
        );
        let mut left = vec![
            running,
            dir.join("gesso-1577836800000.tar.gz"),
            night.written.clone(),
            dir.join("gesso-20990101-000000.tar.gz"),
            dir.join("notes.txt"),
        ];
        left.sort();
        assert_eq!(there(), left);

        // Only one: the new one takes the place of all others.
        let next = write(&config, &dir, Some(1), false).await.unwrap();
        assert!(next.written.exists());
        assert_eq!(next.removed.len(), 2);

        // One that fails takes nothing away.
        fs::remove_file(data.join("gesso.db")).unwrap();
        let before = there();
        assert!(write(&config, &dir, Some(1), false).await.is_err());
        assert_eq!(there(), before);
    }
}
