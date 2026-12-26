//! Brotli and gzip copies of text files, written once when a site is built so
//! that no request has to wait for compression.
//!
//! `about/index.html` gets `about/index.html.br` and `about/index.html.gz`.
//! nginx (`gzip_static`) and Caddy (`precompressed`) use the same names. The
//! copies follow from the files, so they are not part of the build id.

use super::build::Staging;
use super::out_dir::{self, Stamp};
use super::{parallel, parallel_each, PublishError};
use crate::http::encoding::{compress, Coding};
use crate::site::{beside, compressible};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Smaller files fit in the first packet either way.
const MIN_BYTES: u64 = 512;
/// Larger ones, such as a text file from the media library, are not read into
/// memory for this.
const MAX_BYTES: u64 = 8 * 1024 * 1024;
/// From 7 on brotli fills larger tables for every file, 32 MB of them at 9, on
/// each thread. That takes three times as long to make pages 0.6% smaller.
const QUALITY: u32 = 6;

/// Path of each copy in the site, and what it looks like.
pub(super) type Packed = BTreeMap<String, Stamp>;

/// A file of the new site.
pub(super) struct Plain {
    pub rel: String,
    pub bytes: u64,
    /// Holds the same bytes as the last publish.
    pub same: bool,
}

/// The names copies of `rel` have.
pub(super) fn names(rel: &str) -> impl Iterator<Item = String> + '_ {
    let codings = compressible(Path::new(rel)).then_some(Coding::ALL);
    codings
        .into_iter()
        .flatten()
        .map(move |coding| format!("{rel}.{}", coding.suffix()))
}

/// Give each file its copies: links to those in `live` where the file is the
/// same and `before` still describes them, else new ones. Returns the copies
/// and the files that were written.
pub(super) fn place(
    files: &[Plain],
    live: &Path,
    before: &Packed,
    staging: &Staging,
) -> Result<(Packed, Vec<PathBuf>), PublishError> {
    let files = files.iter().filter(|f| compressible(Path::new(&f.rel)));
    let (same, new): (Vec<&Plain>, Vec<_>) = files.partition(|file| file.same);
    let mut packed = Packed::new();
    let mut written = Vec::new();
    // One large new file is worth a thread of its own.
    let one = |file: &&Plain| one(file, live, before, staging);
    let placed = parallel(&same, one).into_iter();
    for done in placed.chain(parallel_each(&new, one)) {
        for (rel, stamp, new) in done? {
            packed.insert(rel, stamp);
            written.extend(new);
        }
    }
    Ok((packed, written))
}

type Placed = (String, Stamp, Option<PathBuf>);

fn one(
    file: &Plain,
    live: &Path,
    before: &Packed,
    staging: &Staging,
) -> Result<Vec<Placed>, PublishError> {
    let path = staging.dir.join(&file.rel);
    let mut plain = None;
    let mut placed = Vec::new();
    for coding in Coding::ALL {
        let rel = format!("{}.{}", file.rel, coding.suffix());
        let dest = beside(&path, coding);
        let kept = staging.kept.contains(&rel);
        if let Some(stamp) = before.get(&rel).filter(|_| file.same) {
            if kept || out_dir::reuse(&live.join(&rel), *stamp, &dest) {
                staging.room.take(stamp.len())?;
                placed.push((rel, *stamp, None));
                continue;
            }
        }
        // Never write through a link to the live file.
        if kept {
            fs::remove_file(&dest)?;
        }
        if !(MIN_BYTES..=MAX_BYTES).contains(&file.bytes) {
            continue;
        }
        let plain = match &mut plain {
            Some(plain) => &*plain,
            none => none.insert(fs::read(&path)?),
        };
        let packed = compress(plain, coding, QUALITY)?;
        if packed.len() + packed.len() / 16 >= plain.len() {
            continue;
        }
        staging.room.take(packed.len() as u64)?;
        out_dir::write_new(&dest, &packed)?;
        let stamp = out_dir::stamp_of_new(&dest)?;
        placed.push((rel, stamp, Some(dest)));
    }
    Ok(placed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::encoding::unpacks_to;
    use crate::publish::build::Room;
    use std::collections::HashSet;

    fn folder(page: &str) -> (tempfile::TempDir, Staging) {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("about")).unwrap();
        fs::write(dir.path().join("about/index.html"), page).unwrap();
        fs::write(dir.path().join("photo.jpg"), page).unwrap();
        fs::write(dir.path().join("tiny.txt"), "hi").unwrap();
        let staging = Staging {
            dir: dir.path().to_owned(),
            kept: HashSet::new(),
            room: Room::default(),
        };
        (dir, staging)
    }

    fn files(same: bool) -> Vec<Plain> {
        [
            ("about/index.html", 3800),
            ("photo.jpg", 3800),
            ("tiny.txt", 2),
        ]
        .map(|(rel, bytes)| Plain {
            rel: rel.into(),
            bytes,
            same,
        })
        .into()
    }

    #[test]
    fn text_gets_copies_and_unchanged_files_reuse_them() {
        let page = "<p>north studio</p>".repeat(200);
        let nowhere = Path::new("/nonexistent");
        let (old, staging) = folder(&page);
        let (first, written) = place(&files(false), nowhere, &Packed::new(), &staging).unwrap();
        let expect = ["about/index.html.br", "about/index.html.gz"];
        assert!(first.keys().eq(expect));
        assert_eq!(written.len(), 2);
        for coding in Coding::ALL {
            let packed = fs::read(beside(&old.path().join("about/index.html"), coding)).unwrap();
            assert!(unpacks_to(&packed, coding, page.as_bytes()));
        }

        let (_new, staging) = folder(&page);
        let (again, written) = place(&files(true), old.path(), &first, &staging).unwrap();
        assert_eq!(again, first);
        assert!(written.is_empty(), "{written:?}");

        // A copy someone touched is made again, not taken over.
        fs::write(old.path().join(expect[0]), "damaged").unwrap();
        let (new, staging) = folder(&page);
        let (_, written) = place(&files(true), old.path(), &first, &staging).unwrap();
        assert_eq!(written, [new.path().join(expect[0])]);

        // A changed page must not inherit the old copy, not even one that is
        // still in the folder from last time.
        let changed = page.replace("north", "south");
        let (third, mut staging) = folder(&changed);
        for rel in expect {
            fs::hard_link(new.path().join(rel), third.path().join(rel)).ok();
            if third.path().join(rel).exists() {
                staging.kept.insert(rel.into());
            }
        }
        place(&files(false), new.path(), &first, &staging).unwrap();
        for coding in Coding::ALL {
            let packed = fs::read(beside(&third.path().join("about/index.html"), coding)).unwrap();
            assert!(unpacks_to(&packed, coding, changed.as_bytes()));
        }
        let live = fs::read(new.path().join(expect[0])).unwrap();
        assert!(unpacks_to(&live, Coding::Br, page.as_bytes()));
    }
}
