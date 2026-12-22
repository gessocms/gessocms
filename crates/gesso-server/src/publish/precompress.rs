//! Brotli and gzip copies of text files, written once when a site is built so
//! that no request has to wait for compression.
//!
//! `about/index.html` gets `about/index.html.br` and `about/index.html.gz`.
//! nginx (`gzip_static`) and Caddy (`precompressed`) use the same names.

use super::PublishError;
use crate::http::encoding::{compress, Coding};
use crate::site::{beside, compressible};
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Smaller files fit in the first packet either way.
const MIN_BYTES: usize = 512;
/// Brotli's last two steps take ten times as long for about 5% less.
const QUALITY: u32 = 9;

/// Compress `files` in `dir` and return the names written. Copies are taken
/// from `previous`, the site being replaced, where a file did not change.
pub(crate) fn precompress(
    dir: &Path,
    previous: &Path,
    files: &[String],
) -> Result<Vec<String>, PublishError> {
    let files: Vec<&String> = files
        .iter()
        .filter(|rel| compressible(Path::new(rel)))
        .collect();
    let workers = std::thread::available_parallelism()
        .map_or(2, |n| n.get())
        .min(8)
        .min(files.len());
    let next = AtomicUsize::new(0);
    let work = || {
        let mut written = Vec::new();
        while let Some(rel) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
            one(dir, previous, rel, &mut written)?;
        }
        Ok::<_, PublishError>(written)
    };
    let done = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers).map(|_| scope.spawn(work)).collect();
        handles
            .into_iter()
            .map(|h| {
                h.join()
                    .unwrap_or_else(|_| Err(PublishError::OutDir("compression failed".into())))
            })
            .collect::<Result<Vec<_>, _>>()
    })?;
    let mut written = done.concat();
    written.sort();
    Ok(written)
}

fn one(
    dir: &Path,
    previous: &Path,
    rel: &str,
    written: &mut Vec<String>,
) -> Result<(), PublishError> {
    let path = dir.join(rel);
    let plain = fs::read(&path)?;
    if plain.len() < MIN_BYTES {
        return Ok(());
    }
    let old = previous.join(rel);
    let unchanged = fs::read(&old).is_ok_and(|bytes| bytes == plain);
    for coding in Coding::ALL {
        let to = beside(&path, coding);
        // Not every filesystem has hard links; compressing again always works.
        if !unchanged || fs::hard_link(beside(&old, coding), &to).is_err() {
            let packed = compress(&plain, coding, QUALITY)?;
            if packed.len() + packed.len() / 16 >= plain.len() {
                continue;
            }
            // No fsync: the server checks a copy against its file before
            // using it, and the next publish writes it again.
            fs::write(&to, packed)?;
        }
        written.push(format!("{rel}.{}", coding.suffix()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::encoding::unpacks_to;

    #[test]
    fn text_gets_copies_and_unchanged_files_reuse_them() {
        let old = tempfile::tempdir().unwrap();
        let new = tempfile::tempdir().unwrap();
        let page = "<p>north studio</p>".repeat(200);
        for dir in [&old, &new] {
            fs::create_dir(dir.path().join("about")).unwrap();
            fs::write(dir.path().join("about/index.html"), &page).unwrap();
            fs::write(dir.path().join("photo.jpg"), &page).unwrap();
            fs::write(dir.path().join("tiny.txt"), "hi").unwrap();
        }
        let files: Vec<String> = ["about/index.html", "photo.jpg", "tiny.txt"]
            .map(String::from)
            .to_vec();
        let expect = ["about/index.html.br", "about/index.html.gz"];
        let first = precompress(old.path(), Path::new("/nonexistent"), &files).unwrap();
        assert_eq!(first, expect);
        for coding in Coding::ALL {
            let packed = fs::read(beside(&old.path().join("about/index.html"), coding)).unwrap();
            assert!(unpacks_to(&packed, coding, page.as_bytes()));
        }

        assert_eq!(precompress(new.path(), old.path(), &files).unwrap(), expect);
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let inode = |dir: &Path| fs::metadata(dir.join(expect[0])).unwrap().ino();
            assert_eq!(inode(old.path()), inode(new.path()));
        }

        // A changed page must not inherit the old copy.
        let third = tempfile::tempdir().unwrap();
        fs::create_dir(third.path().join("about")).unwrap();
        let changed = page.replace("north", "south");
        fs::write(third.path().join("about/index.html"), &changed).unwrap();
        precompress(third.path(), new.path(), &files[..1]).unwrap();
        let packed = fs::read(third.path().join(expect[0])).unwrap();
        assert!(unpacks_to(&packed, Coding::Br, changed.as_bytes()));
    }
}
