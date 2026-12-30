//! The small files that visitors ask for most, in memory.
//!
//! Opening a published file, checking where it lies and reading it took most of
//! the work of a page view. A file that is held is still looked up in the folder
//! for every request, and is only sent while it looks as it did when it was
//! read. So a publish, or an edit by hand, shows at once.

use super::serve::{Known, Stamp};
use crate::http::encoding::{negotiate, Coding};
use axum::body::Bytes;
use axum::http::HeaderMap;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

/// All of them together. Some 300 pages in one coding.
pub(super) const MOST: usize = 4 << 20;
/// What a file takes besides its bytes and its path, about.
const BESIDE: usize = 300;
/// Nobody asked for so long: a site at night takes no room.
const REST: Duration = Duration::from_secs(5 * 60);

#[derive(Default)]
pub(super) struct Held(Mutex<Halves>);

/// When the new half is full, it becomes the old one, and what nobody asked for
/// since then is forgotten.
#[derive(Default)]
struct Halves {
    new: Half,
    old: Half,
    asked: Option<Instant>,
}

#[derive(Default)]
struct Half {
    files: HashMap<PathBuf, One>,
    bytes: usize,
}

struct One {
    stamp: Stamp,
    known: Arc<Known>,
    /// As it is, and in each coding, once somebody asked for it.
    bodies: [Option<Bytes>; 1 + Coding::ALL.len()],
}

fn place(coding: Option<Coding>) -> usize {
    let at = |wanted| Coding::ALL.iter().position(|c| *c == wanted);
    coding.and_then(at).map_or(0, |at| at + 1)
}

fn weight(path: &Path, one: &One) -> usize {
    let bodies = one.bodies.iter().flatten();
    BESIDE + path.as_os_str().len() + bodies.map(Bytes::len).sum::<usize>()
}

impl Half {
    fn take(&mut self, path: &Path) -> Option<(PathBuf, One)> {
        let (path, one) = self.files.remove_entry(path)?;
        self.bytes -= weight(&path, &one);
        Some((path, one))
    }
}

impl Halves {
    fn take(&mut self, path: &Path) -> Option<(PathBuf, One)> {
        self.new.take(path).or_else(|| self.old.take(path))
    }

    fn put(&mut self, path: PathBuf, one: One) {
        let bytes = weight(&path, &one);
        if self.new.bytes + bytes > MOST / 2 {
            self.old = std::mem::take(&mut self.new);
        }
        self.new.bytes += bytes;
        self.new.files.insert(path, one);
    }
}

impl Held {
    fn halves(&self) -> MutexGuard<'_, Halves> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[cfg(test)]
    pub fn forget(&self) {
        *self.halves() = Halves::default();
    }

    /// Whether something is held for `path`, as it is now or was.
    pub fn has(&self, path: &Path) -> bool {
        let halves = self.halves();
        halves.new.files.contains_key(path) || halves.old.files.contains_key(path)
    }

    /// The file at `path` in the best coding that the client takes, if that is
    /// held and the file still looks like `stamp`.
    pub fn get(
        &self,
        path: &Path,
        stamp: Stamp,
        headers: &HeaderMap,
    ) -> Option<(Arc<Known>, Option<Coding>, Bytes)> {
        let mut halves = self.halves();
        let old = !halves.new.files.contains_key(path);
        let half = if old { &halves.old } else { &halves.new };
        let one = half.files.get(path).filter(|one| one.stamp == stamp)?;
        let coding = negotiate(headers, &one.known.codings);
        let body = one.bodies[place(coding)].clone()?;
        let known = one.known.clone();
        if old {
            let (path, one) = halves.old.take(path)?;
            halves.put(path, one);
        }
        halves.asked = Some(Instant::now());
        Some((known, coding, body))
    }

    /// Returns whether it is the first one, see [`rest`].
    pub fn put(
        &self,
        path: &Path,
        stamp: Stamp,
        known: &Arc<Known>,
        coding: Option<Coding>,
        body: Bytes,
    ) -> bool {
        let mut halves = self.halves();
        let same = |(_, one): &(PathBuf, One)| one.stamp == stamp;
        let (path, mut one) = halves.take(path).filter(same).unwrap_or_else(|| {
            let one = One {
                stamp,
                known: known.clone(),
                bodies: Default::default(),
            };
            (path.to_owned(), one)
        });
        one.bodies[place(coding)] = Some(body);
        halves.put(path, one);
        halves.asked.replace(Instant::now()).is_none()
    }

    /// Forget everything if nobody asked for `long`. Returns how long to wait
    /// before looking again.
    fn tidy(&self, long: Duration) -> Option<Duration> {
        let mut halves = self.halves();
        let since = halves.asked.map_or(long, |asked| asked.elapsed());
        let wait = long.saturating_sub(since);
        if wait.is_zero() {
            *halves = Halves::default();
            return None;
        }
        Some(wait)
    }

    #[cfg(test)]
    pub fn bytes(&self) -> usize {
        let halves = self.halves();
        halves.new.bytes + halves.old.bytes
    }
}

/// Runs from the first file that is held until nobody has asked for a while.
pub(super) async fn rest(cache: Weak<super::Cache>) {
    let mut wait = Some(REST);
    while let Some(long) = wait {
        tokio::time::sleep(long).await;
        wait = cache.upgrade().and_then(|cache| cache.held.tidy(REST));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(codings: Vec<Coding>) -> Arc<Known> {
        Arc::new(Known::for_test("t", codings))
    }

    #[test]
    fn only_so_much_is_held_and_what_is_asked_for_stays() {
        let (held, known) = (Held::default(), file(Vec::new()));
        let stamp = Stamp::for_test(1);
        let none = HeaderMap::new();
        let body = Bytes::from(vec![0; 60_000]);
        let popular = Path::new("popular");
        assert!(held.put(popular, stamp, &known, None, body.clone()));
        for n in 0..200 {
            let path = PathBuf::from(n.to_string());
            assert!(!held.put(&path, stamp, &known, None, body.clone()));
            assert!(held.get(popular, stamp, &none).is_some(), "{n}");
            assert!(held.bytes() <= MOST, "{n}");
        }
        assert!(held.bytes() > MOST / 2);
        assert!(held.get(Path::new("0"), stamp, &none).is_none());
        assert!(held.tidy(Duration::from_secs(60)).is_some());
        assert!(held.tidy(Duration::ZERO).is_none());
        assert_eq!(held.bytes(), 0);
        assert!(held.put(popular, stamp, &known, None, body), "starts again");
    }

    #[test]
    fn another_file_or_coding_is_not_taken_for_the_one_held() {
        let (held, known) = (Held::default(), file(vec![Coding::Gzip]));
        let (one, two) = (Stamp::for_test(1), Stamp::for_test(2));
        let path = Path::new("a");
        let mut gzip = HeaderMap::new();
        gzip.insert("accept-encoding", "gzip".parse().unwrap());
        let plain = HeaderMap::new();
        held.put(path, one, &known, Some(Coding::Gzip), "packed".into());
        assert!(held.get(path, one, &plain).is_none());
        held.put(path, one, &known, None, "plain".into());
        let get = |stamp, headers| held.get(path, stamp, headers).map(|(_, c, b)| (c, b));
        assert_eq!(get(one, &plain), Some((None, "plain".into())));
        assert_eq!(get(one, &gzip), Some((Some(Coding::Gzip), "packed".into())));
        assert!(get(two, &plain).is_none());
        held.put(path, two, &known, None, "new".into());
        assert!(
            get(two, &gzip).is_none(),
            "the old copy went with the old file"
        );
        let left = BESIDE + 1 + 3;
        assert_eq!(held.bytes(), left);
    }
}
