//! Reading a small file that the system still has in memory.
//!
//! What may wait for the drive runs on a thread of its own, and to hand a page
//! there and back costs several times what reading it does. Linux can be asked to
//! read only what needs no waiting. Everywhere else, and whenever that fails, the
//! file is read as all others are.

use super::serve::Stamp;
use axum::body::Bytes;
use std::path::Path;

/// Whether this system can.
pub(super) const CAN: bool = cfg!(target_os = "linux");

/// All bytes of the file at `path` and how it looks. Follows no link anywhere on
/// the way.
#[cfg(target_os = "linux")]
pub(super) fn read(path: &Path) -> Option<(Bytes, Stamp)> {
    use rustix::fs::{openat2, Mode, OFlags, ResolveFlags, CWD};
    use rustix::io::{preadv2, ReadWriteFlags};
    let how = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NONBLOCK;
    let on_the_way = ResolveFlags::CACHED | ResolveFlags::NO_SYMLINKS;
    let file = openat2(CWD, path, how, Mode::empty(), on_the_way).ok()?;
    let file = std::fs::File::from(file);
    let meta = file.metadata().ok().filter(|meta| meta.is_file())?;
    let len = usize::try_from(meta.len()).ok()?;
    if len == 0 || len > crate::http::content::PIECE {
        return None;
    }
    let mut bytes = vec![0; len];
    let mut room = [std::io::IoSliceMut::new(&mut bytes)];
    let read = preadv2(&file, &mut room, 0, ReadWriteFlags::NOWAIT).ok()?;
    (read == len).then(|| (bytes.into(), Stamp::of(&meta)))
}

#[cfg(not(target_os = "linux"))]
pub(super) fn read(_: &Path) -> Option<(Bytes, Stamp)> {
    None
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::read;
    use std::fs;
    use std::os::unix::fs::symlink;

    #[test]
    fn reads_a_small_file_and_follows_no_link() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path().canonicalize().unwrap();
        let file = dir.join("a").join("page");
        fs::create_dir(dir.join("a")).unwrap();
        fs::write(&file, "text").unwrap();
        // Older systems and some drives cannot do it. Then nothing is read here.
        if let Some((bytes, _)) = read(&file) {
            assert_eq!(bytes, "text");
        }
        symlink(dir.join("a"), dir.join("b")).unwrap();
        symlink(&file, dir.join("a").join("link")).unwrap();
        fs::write(dir.join("empty"), "").unwrap();
        fs::write(dir.join("large"), vec![1; crate::http::content::PIECE + 1]).unwrap();
        for other in ["b/page", "a/link", "a", "none", "empty", "large"] {
            assert!(read(&dir.join(other)).is_none(), "{other}");
        }
    }
}
