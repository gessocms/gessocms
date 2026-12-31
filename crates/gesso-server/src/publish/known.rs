//! What the last deploy knew of the files of the site, so that the next one
//! does not read those that are still the same.
//!
//! A wrong "still the same" would leave an old page on the host for good, so
//! everything that is not certain is read again. It is kept in memory only: a
//! restart, and a site that comes from a backup, begin with nothing.

use std::collections::HashMap;
use std::fs;
use std::io::{self, Read};
use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant, UNIX_EPOCH};

/// Every file is read once in this time, whatever it looks like.
const READ_EVERY: Duration = Duration::from_secs(24 * 60 * 60);
/// Seconds that a file has to be left alone before its hash is kept. The times
/// of some file systems are only good to two, and one that is written twice in
/// the same moment looks the same after it. Tests do not wait.
const SETTLED: i64 = if cfg!(test) { -2 } else { 3 };

/// The first of January 2000. FAT knows none before 1980.
const LONG_AGO: u64 = 946_684_800;

/// Seconds and nanoseconds.
pub(super) type Time = (i64, i64);

/// A file as somebody sees it who does not read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Sight {
    len: u64,
    written: Time,
    /// When anything about the file changed. No program can set this one.
    changed: Time,
    disk: u64,
    nr: u64,
}

impl Sight {
    #[cfg(unix)]
    pub(super) fn of(meta: &fs::Metadata) -> Self {
        use std::os::unix::fs::MetadataExt;
        Self {
            len: meta.len(),
            written: (meta.mtime(), meta.mtime_nsec()),
            changed: (meta.ctime(), meta.ctime_nsec()),
            disk: meta.dev(),
            nr: meta.ino(),
        }
    }

    /// Without `changed`, so nothing is kept, see [`Self::lasts`].
    #[cfg(not(unix))]
    pub(super) fn of(meta: &fs::Metadata) -> Self {
        let time = |at: io::Result<std::time::SystemTime>| {
            let at = at.ok()?.duration_since(UNIX_EPOCH).ok()?;
            let seconds = i64::try_from(at.as_secs()).ok()?;
            Some((seconds, i64::from(at.subsec_nanos())))
        };
        let made = time(meta.created()).unwrap_or_default();
        Self {
            len: meta.len(),
            written: time(meta.modified()).unwrap_or_default(),
            changed: (0, 0),
            disk: made.0.unsigned_abs(),
            nr: made.1.unsigned_abs(),
        }
    }

    pub(super) fn len(&self) -> u64 {
        self.len
    }

    /// Whether this is another name of the same file, which nobody wrote to. The
    /// name itself counts as a change, so `changed` cannot say it.
    pub(super) fn is_other_name(&self, of: &Self) -> bool {
        let changed = of.changed;
        Self { changed, ..*self } == *of
    }

    /// Whether every change from now on is one that can be seen. `clock` is from
    /// before this file was looked at.
    fn lasts(&self, clock: Time, settled: i64) -> bool {
        // Without parts of a second, the disk does not keep them.
        self.changed.1 != 0 && self.changed.0.saturating_add(settled) < clock.0
    }

    /// Stands for the file at `rel` that looks like this.
    fn key(&self, rel: &str) -> Key {
        let Self {
            len,
            written,
            changed,
            disk,
            nr,
        } = self;
        let mut hasher = blake3::Hasher::new();
        for part in [*len, *disk, *nr] {
            hasher.update(&part.to_le_bytes());
        }
        for part in [written.0, written.1, changed.0, changed.1] {
            hasher.update(&part.to_le_bytes());
        }
        hasher.update(rel.as_bytes());
        let mut key = Key::default();
        key.copy_from_slice(&hasher.finalize().as_bytes()[..16]);
        key
    }
}

/// The time of the disk that holds `dir`, a folder that was made just now.
///
/// On some disks, as with exFAT, the time of the last change is only another name
/// for the time of writing, which any program can set. So that one is set to
/// long ago first. By such a clock no file is old enough to be kept.
pub(super) fn clock(dir: &Path) -> io::Result<Time> {
    // Windows opens no folder like this, and does not say the time either.
    if cfg!(unix) {
        let long_ago = UNIX_EPOCH + Duration::from_secs(LONG_AGO);
        fs::File::open(dir)?.set_modified(long_ago)?;
    }
    Ok(Sight::of(&fs::symlink_metadata(dir)?).changed)
}

type Key = [u8; 16];

/// How a kind of host names the content of a file.
#[derive(Clone, Copy)]
pub(crate) struct Method {
    /// Never the same for two that differ.
    pub name: &'static str,
    /// From the path and the content, 64 hexadecimal digits at most.
    pub of: fn(&str, &mut dyn Read) -> io::Result<String>,
}

/// For one deploy target.
#[derive(Default)]
pub(crate) struct Memory(Mutex<HashMap<&'static str, Known>>);

/// What a host gets of a file: 56 bytes, however long its path is.
struct Fact {
    key: Key,
    len: u64,
    hash: [u8; 32],
}

/// By one [`Method`].
pub(super) struct Known {
    /// What decides besides the files, see `archive::Live`.
    about: blake3::Hash,
    clock: Time,
    /// When nothing was known.
    since: Instant,
    /// Sorted by the key.
    facts: Vec<Fact>,
    /// Digits of a hash.
    digits: usize,
}

impl Known {
    /// Whether to go by it, for a look that began at `clock`.
    fn holds(&self, about: blake3::Hash, clock: Time, now: Instant) -> bool {
        self.about == about
            // After it went back, a new file can have an old time.
            && self.clock <= clock
            && now.duration_since(self.since) < READ_EVERY
    }

    /// Size and hash of what a host gets for this file, if it is certain.
    pub(super) fn get(&self, rel: &str, sight: &Sight) -> Option<(u64, String)> {
        let key = sight.key(rel);
        let at = self.facts.binary_search_by_key(&key, |fact| fact.key);
        let fact = &self.facts[at.ok()?];
        let mut hash = crate::webhooks::crypto::hex(&fact.hash);
        hash.truncate(self.digits);
        Some((fact.len, hash))
    }

    /// Know these files, `(path, sight, size, hash)`, and no others.
    pub(super) fn set<'a>(&mut self, all: impl Iterator<Item = (&'a str, Sight, u64, &'a str)>) {
        self.digits = 0;
        let clock = self.clock;
        let facts = all.filter(|(_, sight, ..)| sight.lasts(clock, SETTLED));
        let facts = facts.filter_map(|(rel, sight, len, hash)| {
            self.digits = hash.len();
            let hash = bytes(hash)?;
            let key = sight.key(rel);
            Some(Fact { key, len, hash })
        });
        self.facts = facts.collect();
        self.facts.sort_unstable_by_key(|fact| fact.key);
        self.facts.shrink_to_fit();
    }
}

/// The opposite of `hex`, filled up with zeros.
fn bytes(hash: &str) -> Option<[u8; 32]> {
    let mut out = [0; 32];
    for (at, pair) in hash.as_bytes().chunks(2).enumerate() {
        let pair = std::str::from_utf8(pair).ok()?;
        *out.get_mut(at)? = u8::from_str_radix(pair, 16).ok()?;
    }
    Some(out)
}

impl Memory {
    fn all(&self) -> MutexGuard<'_, HashMap<&'static str, Known>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// What is known, to be given back with [`Self::keep`]. Whoever does not come
    /// to that leaves nothing.
    pub(super) fn take(&self, method: &Method, about: blake3::Hash, clock: Time) -> Known {
        let now = Instant::now();
        let known = self.all().remove(method.name);
        match known.filter(|known| known.holds(about, clock, now)) {
            Some(known) => Known { clock, ..known },
            None => Known {
                about,
                clock,
                since: now,
                facts: Vec::new(),
                digits: 0,
            },
        }
    }

    pub(super) fn keep(&self, method: &Method, known: Known) {
        self.all().insert(method.name, known);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: Time = (1000, 5);

    fn sight() -> Sight {
        Sight {
            len: 1,
            written: AT,
            changed: AT,
            disk: 1,
            nr: 1,
        }
    }

    #[test]
    fn a_hash_is_kept_only_when_later_changes_can_be_seen() {
        let lasts = |changed, clock| Sight { changed, ..sight() }.lasts(clock, 3);
        assert!(lasts(AT, (1004, 0)));
        // It can still change within the same moment.
        assert!(!lasts(AT, (1003, 900)));
        assert!(!lasts(AT, AT));
        // From before the clock was set back.
        assert!(!lasts((5000, 5), (1004, 0)));
        // A disk with whole seconds, and Windows, which does not say. See `clock`
        // for one that says something else.
        assert!(!lasts(AT, (0, 0)));
        assert!(!lasts((1000, 0), (2000, 0)));
        assert!(!lasts((0, 0), (0, 0)));
    }

    #[test]
    fn a_large_site_fits_into_a_small_server() {
        assert_eq!(size_of::<Fact>(), 56);
    }

    #[test]
    fn what_was_known_ends_with_what_it_was_known_for() {
        let method = Method {
            name: "test",
            of: |_, _| Ok(String::new()),
        };
        let (one, other) = (blake3::hash(b"1"), blake3::hash(b"2"));
        let memory = Memory::default();
        let hash = "0123456789abcdef0123456789abcdef";
        let fill = || {
            let mut known = memory.take(&method, one, AT);
            known.set([("index.html", sight(), 7, hash)].into_iter());
            assert_eq!(known.get("index.html", &sight()), Some((7, hash.into())));
            assert_eq!(known.get("other.html", &sight()), None);
            let changed = (AT.0, AT.1 + 1);
            let other = Sight { changed, ..sight() };
            assert_eq!(known.get("index.html", &other), None);
            memory.keep(&method, known);
        };
        let left = |about, clock| memory.take(&method, about, clock).facts.len();
        fill();
        assert_eq!(left(one, AT), 1);
        // Whoever took it did not give it back.
        assert_eq!(left(one, AT), 0);
        fill();
        assert_eq!(left(other, AT), 0, "another address of the server");
        fill();
        assert_eq!(left(one, (999, 0)), 0, "the clock went back");

        fill();
        let known = memory.take(&method, one, AT);
        let later = |hours: u64| known.since + Duration::from_secs(hours * 60 * 60);
        assert!(known.holds(one, AT, later(23)));
        assert!(!known.holds(one, AT, later(24)));
    }
}
