//! Reading a small file that the system still has in memory.
//!
//! What may wait for the drive runs on a thread of its own, and to hand a page
//! there and back costs several times what reading it does. Linux can be asked to
//! read only what needs no waiting. Everywhere else, and whenever that fails, the
//! file is read as all others are.
//!
//! Only calls that systemd has let through since it knows `@system-service`
//! (v239) belong here, as `deploy/gesso.service` asks for that list and an
//! installed copy of it stays as it is. Any other ends the program there. So no
//! `openat2`, which could follow no links in one call: v246 was the first to know
//! it, and with `RestrictSUIDSGID` it never works.

use super::serve::Stamp;
use axum::body::Bytes;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Default)]
pub(super) struct AtOnce {
    /// This system or this drive cannot do it, so nobody has to try again.
    never: AtomicBool,
}

impl AtOnce {
    pub fn can(&self) -> bool {
        cfg!(target_os = "linux") && !self.never.load(Ordering::Relaxed)
    }

    /// All bytes of the file at `path`, which is below `root`, and how it looks.
    /// Follows no link on the way from there.
    #[cfg(target_os = "linux")]
    pub fn read(&self, root: &Path, path: &Path) -> Option<(Bytes, Stamp)> {
        use rustix::io::{preadv2, ReadWriteFlags};
        if !self.can() {
            return None;
        }
        let file = std::fs::File::from(open(root, path)?);
        let meta = file.metadata().ok().filter(|meta| meta.is_file())?;
        let len = usize::try_from(meta.len()).ok()?;
        if len == 0 || len > crate::http::content::PIECE {
            return None;
        }
        let mut bytes = vec![0; len];
        let mut room = [std::io::IoSliceMut::new(&mut bytes)];
        match preadv2(&file, &mut room, 0, ReadWriteFlags::NOWAIT) {
            Ok(read) => (read == len).then(|| (bytes.into(), Stamp::of(&meta))),
            Err(e) => {
                if is_for_good(e) {
                    self.never.store(true, Ordering::Relaxed);
                }
                None
            }
        }
    }

    #[cfg(not(target_os = "linux"))]
    pub fn read(&self, _: &Path, _: &Path) -> Option<(Bytes, Stamp)> {
        None
    }

    #[cfg(test)]
    pub fn give_up(&self) {
        self.never.store(true, Ordering::Relaxed);
    }
}

/// `AGAIN` is a file that the system has to fetch from the drive first.
#[cfg(target_os = "linux")]
fn is_for_good(e: rustix::io::Errno) -> bool {
    use rustix::io::Errno;
    [Errno::NOSYS, Errno::OPNOTSUPP, Errno::PERM, Errno::INVAL].contains(&e)
}

/// One folder after the other. `root` itself may lie behind a link.
#[cfg(target_os = "linux")]
fn open(root: &Path, path: &Path) -> Option<rustix::fd::OwnedFd> {
    use rustix::fs::{openat, Mode, OFlags, CWD};
    let folder = OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC;
    let below = path.strip_prefix(root).ok()?;
    let name = below.file_name()?;
    let mut at = openat(CWD, root, folder, Mode::empty()).ok()?;
    for part in below.parent()?.components() {
        let std::path::Component::Normal(part) = part else {
            return None;
        };
        at = openat(&at, part, folder | OFlags::NOFOLLOW, Mode::empty()).ok()?;
    }
    let how = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NONBLOCK | OFlags::NOFOLLOW;
    openat(&at, name, how, Mode::empty()).ok()
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use rustix::io::Errno;
    use std::fs;
    use std::os::unix::fs::symlink;
    use std::path::PathBuf;

    /// A folder with `a/page`, and whether it can be read at once here.
    fn site() -> (tempfile::TempDir, PathBuf, bool) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap().join("site");
        fs::create_dir_all(root.join("a")).unwrap();
        fs::write(root.join("a/page"), "text").unwrap();
        let can = AtOnce::default();
        let read = can.read(&root, &root.join("a/page"));
        assert!(read.is_some() || !can.can(), "it lies in memory");
        (dir, root, read.is_some())
    }

    #[test]
    fn reads_a_small_file_and_follows_no_link() {
        let (dir, root, can) = site();
        let read = |root: &Path, rel| AtOnce::default().read(root, &root.join(rel));
        assert_eq!(read(&root, "a/page").is_some_and(|r| r.0 == "text"), can);
        // The folder of the site may lie behind a link.
        let linked = dir.path().join("linked");
        symlink(&root, &linked).unwrap();
        assert_eq!(read(&linked, "a/page").is_some(), can);
        assert!(open(&linked, &linked.join("a/page")).is_some());
        symlink(root.join("a"), root.join("b")).unwrap();
        symlink(root.join("a/page"), root.join("a/link")).unwrap();
        fs::write(root.join("empty"), "").unwrap();
        fs::write(root.join("large"), vec![1; crate::http::content::PIECE + 1]).unwrap();
        for other in [
            "b/page",
            "a/link",
            "a",
            "none",
            "empty",
            "large",
            "a/../a/page",
        ] {
            assert!(read(&root, other).is_none(), "{other}");
        }
        // Not every drive can read at once, so this asks whether it is opened.
        for other in ["b/page", "a/link", "none", "a/../a/page"] {
            assert!(open(&root, &root.join(other)).is_none(), "{other}");
        }
        assert!(AtOnce::default().read(&root.join("a"), &root).is_none());
    }

    #[test]
    fn what_cannot_work_is_not_tried_again() {
        for e in [Errno::NOSYS, Errno::OPNOTSUPP, Errno::PERM, Errno::INVAL] {
            assert!(is_for_good(e), "{e}");
        }
        assert!(!is_for_good(Errno::AGAIN));
        let (_dir, root, _) = site();
        let given_up = AtOnce::default();
        given_up.give_up();
        assert!(given_up.read(&root, &root.join("a/page")).is_none());
    }

    /// Under systemd v239 a call that is younger ends the program. Here it fails,
    /// and then nothing would be read.
    #[test]
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    fn needs_no_call_that_an_older_systemd_does_not_know() {
        let (_dir, root, can) = site();
        let read = std::thread::spawn(move || {
            only_calls_up_to_statx();
            // `openat2`, which must be refused for this test to say anything.
            let none = rustix::fs::ResolveFlags::empty();
            let (flags, mode) = (rustix::fs::OFlags::RDONLY, rustix::fs::Mode::empty());
            let young = rustix::fs::openat2(rustix::fs::CWD, &root, flags, mode, none);
            assert_eq!(young.err(), Some(Errno::NOSYS));
            assert!(open(&root, &root.join("a/page")).is_some());
            AtOnce::default()
                .read(&root, &root.join("a/page"))
                .is_some()
        });
        assert_eq!(read.join().unwrap(), can);
    }

    /// For this thread. `statx` has the highest number of those in the list of v239.
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    #[allow(unsafe_code)]
    fn only_calls_up_to_statx() {
        #[repr(C)]
        struct Step(u16, u8, u8, u32);
        #[repr(C)]
        struct Program(u16, *const Step);
        extern "C" {
            fn prctl(option: i32, ...) -> i32;
        }
        const STATX: u32 = if cfg!(target_arch = "x86_64") {
            332
        } else {
            291
        };
        const NO_SUCH_CALL: u32 = 0x0005_0000 | 38;
        let steps = [
            Step(0x20, 0, 0, 0),
            Step(0x25, 0, 1, STATX),
            Step(0x06, 0, 0, NO_SUCH_CALL),
            Step(0x06, 0, 0, 0x7fff_0000),
        ];
        let program = Program(4, steps.as_ptr());
        let (on, off) = (1_usize, 0_usize);
        // SAFETY: the kernel copies the program, which lives until then.
        unsafe {
            assert_eq!(prctl(38, on, off, off, off), 0);
            assert_eq!(prctl(22, 2_usize, &raw const program), 0);
        }
    }
}
