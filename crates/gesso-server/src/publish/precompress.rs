//! Brotli and gzip copies of text files, written once when a site is built so
//! that no request has to wait for compression.
//!
//! `about/index.html` gets `about/index.html.br` and `about/index.html.gz`.
//! nginx (`gzip_static`) and Caddy (`precompressed`) use the same names. The
//! copies follow from the files, so they are not part of the build id.

use super::out_dir::Stamp;
use super::steps::Staging;
use super::{parallel_each, PublishError};
use crate::http::encoding::{compress, Coding};
use crate::site::compressible;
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

/// A file that needs copies.
pub(super) struct Plain {
    pub rel: String,
    pub bytes: u64,
    /// It is in this folder. Its copies go to the staging folder.
    pub from: PathBuf,
}

/// The names copies of `rel` have.
pub(super) fn names(rel: &str) -> impl Iterator<Item = String> + '_ {
    let codings = compressible(Path::new(rel)).then_some(Coding::ALL);
    codings
        .into_iter()
        .flatten()
        .map(move |coding| format!("{rel}.{}", coding.suffix()))
}

/// Write the copies of `files` into the staging folder.
pub(super) fn place(files: &[Plain], staging: &Staging) -> Result<Packed, PublishError> {
    let files = files.iter().filter(|f| compressible(Path::new(&f.rel)));
    let files = files.filter(|file| (MIN_BYTES..=MAX_BYTES).contains(&file.bytes));
    let files: Vec<&Plain> = files.collect();
    let mut packed = Packed::new();
    // One large file is worth a thread of its own.
    for done in parallel_each(&files, |file| one(file, staging)) {
        packed.extend(done?);
    }
    Ok(packed)
}

fn one(file: &Plain, staging: &Staging) -> Result<Vec<(String, Stamp)>, PublishError> {
    let plain = fs::read(file.from.join(&file.rel))?;
    let mut placed = Vec::new();
    for coding in Coding::ALL {
        let packed = compress(&plain, coding, QUALITY)?;
        if packed.len() + packed.len() / 16 >= plain.len() {
            continue;
        }
        staging.room.take(packed.len() as u64)?;
        let rel = format!("{}.{}", file.rel, coding.suffix());
        let stamp = staging.write(&rel, &packed)?;
        placed.push((rel, stamp));
    }
    Ok(placed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::encoding::unpacks_to;
    use crate::publish::steps::Room;

    #[test]
    fn text_gets_copies_that_unpack_to_it() {
        let page = "<p>north studio</p>".repeat(200);
        let live = tempfile::tempdir().unwrap();
        fs::create_dir(live.path().join("about")).unwrap();
        let mut files = Vec::new();
        for (rel, body) in [
            ("about/index.html", page.as_str()),
            ("photo.jpg", &page),
            ("tiny.txt", "hi"),
        ] {
            fs::write(live.path().join(rel), body).unwrap();
            files.push(Plain {
                rel: rel.into(),
                bytes: body.len() as u64,
                from: live.path().to_owned(),
            });
        }
        let staged = tempfile::tempdir().unwrap();
        let staging = Staging {
            dir: staged.path().to_owned(),
            room: Room::default(),
        };
        let packed = place(&files, &staging).unwrap();
        assert!(packed
            .keys()
            .eq(["about/index.html.br", "about/index.html.gz"]));
        for coding in Coding::ALL {
            let name = format!("about/index.html.{}", coding.suffix());
            let packed = fs::read(staged.path().join(name)).unwrap();
            assert!(unpacks_to(&packed, coding, page.as_bytes()));
        }
    }
}
