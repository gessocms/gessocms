//! Where media files live and how they are named.
//!
//! Layout: `<media dir>/<hash[0..2]>/<hash>[-<width>].<ext>`. Every part of a
//! name is produced by the server or validated by [`parse_name`]; a client
//! string never reaches the filesystem.

use super::sniff::Kind;
use super::VARIANT_WIDTHS;
use std::io;
use std::path::{Path, PathBuf};

/// A validated public file name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileName {
    pub hash: String,
    /// `None` for the original.
    pub width: Option<u32>,
    pub kind: Kind,
}

/// `<64 lowercase hex>[-480|-960|-1600].<extension of a known kind>`, nothing
/// else. Only photos have variants.
pub fn parse_name(name: &str) -> Option<FileName> {
    if name.len() > 64 + 5 + 1 + 4 {
        return None;
    }
    let (stem, ext) = name.split_once('.')?;
    let kind = Kind::from_ext(ext)?;
    let (hash, width) = match stem.split_once('-') {
        Some((h, w)) => {
            let w: u32 = w.parse().ok()?;
            // Canonical digits only: "0480" or "+480" are different names.
            if !VARIANT_WIDTHS.contains(&w) || stem != format!("{h}-{w}") {
                return None;
            }
            (h, Some(w))
        }
        None => (stem, None),
    };
    if !is_hash(hash) || (width.is_some() && !kind.is_raster()) {
        return None;
    }
    Some(FileName {
        hash: hash.to_owned(),
        width,
        kind,
    })
}

pub fn is_hash(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The file name for an original (`width: None`) or a variant.
pub fn file_name(hash: &str, width: Option<u32>, kind: Kind) -> String {
    match width {
        Some(w) => format!("{hash}-{w}.{}", kind.ext()),
        None => format!("{hash}.{}", kind.ext()),
    }
}

impl FileName {
    pub fn path(&self, root: &Path) -> PathBuf {
        let file = file_name(&self.hash, self.width, self.kind);
        shard(root, &self.hash).join(file)
    }

    /// Strong validator: the name already pins the content.
    pub fn etag(&self) -> String {
        match self.width {
            Some(w) => format!("\"{}-{w}\"", self.hash),
            None => format!("\"{}\"", self.hash),
        }
    }
}

fn shard(root: &Path, hash: &str) -> PathBuf {
    root.join(&hash[..2])
}

/// Write via a temp file in the same directory, then rename into place, so a
/// reader never sees a partial file and a crash leaves no half-written name.
pub async fn write_atomic(root: &Path, file: &FileName, bytes: &[u8]) -> io::Result<()> {
    use tokio::io::AsyncWriteExt;
    let tmp = temp_path(root, file).await?;
    let result = async {
        let mut f = tokio::fs::File::create(&tmp).await?;
        f.write_all(bytes).await?;
        f.sync_all().await?;
        drop(f);
        tokio::fs::rename(&tmp, file.path(root)).await
    }
    .await;
    if result.is_err() {
        let _ = tokio::fs::remove_file(&tmp).await;
    }
    result
}

/// Give a complete file on this machine a name in the library as well, without
/// reading it. On another disk it is copied.
pub async fn link_atomic(root: &Path, file: &FileName, from: &Path) -> io::Result<()> {
    let tmp = temp_path(root, file).await?;
    let result = async {
        if tokio::fs::hard_link(from, &tmp).await.is_err() {
            tokio::fs::copy(from, &tmp).await?;
            let copy = tmp.clone();
            let flushed = move || crate::datadir::open_to_sync(&copy)?.sync_all();
            tokio::task::spawn_blocking(flushed).await??;
        }
        tokio::fs::rename(&tmp, file.path(root)).await
    }
    .await;
    // Also after success: renaming one link of a file onto another does nothing.
    let _ = tokio::fs::remove_file(&tmp).await;
    result
}

/// Files that are being written.
pub(super) const TEMP_PREFIX: &str = ".tmp-";

async fn temp_path(root: &Path, file: &FileName) -> io::Result<PathBuf> {
    let dir = shard(root, &file.hash);
    tokio::fs::create_dir_all(&dir).await?;
    let mut nonce = [0u8; 8];
    getrandom::fill(&mut nonce).map_err(|_| io::Error::other("no randomness"))?;
    let (hash, nonce) = (&file.hash, u64::from_le_bytes(nonce));
    Ok(dir.join(format!("{TEMP_PREFIX}{hash}-{nonce:016x}")))
}

/// Every file that can belong to an original: its sizes, and all of them once
/// more as WebP.
fn all_of<'a>(
    hash: &'a str,
    kind: Kind,
    widths: &'a [u32],
) -> impl Iterator<Item = FileName> + use<'a> {
    let webp = (kind != Kind::Webp && kind.is_raster()).then_some(Kind::Webp);
    let kinds = std::iter::once(kind).chain(webp);
    kinds.flat_map(move |kind| {
        let each = std::iter::once(None).chain(widths.iter().map(|w| Some(*w)));
        each.map(move |width| FileName {
            hash: hash.to_owned(),
            width,
            kind,
        })
    })
}

/// Bytes that are there of the original and every variant.
pub async fn size_of(root: &Path, hash: &str, kind: Kind, widths: &[u32]) -> u64 {
    let mut bytes = 0;
    for file in all_of(hash, kind, widths) {
        let meta = tokio::fs::metadata(file.path(root)).await;
        bytes += meta.map_or(0, |meta| meta.len());
    }
    bytes
}

/// Delete a file. Returns how many bytes that freed, and none when it was gone.
async fn remove(path: &Path) -> u64 {
    let bytes = tokio::fs::metadata(path).await.map_or(0, |meta| meta.len());
    match tokio::fs::remove_file(path).await {
        Ok(()) => bytes,
        Err(e) => {
            if e.kind() != io::ErrorKind::NotFound {
                tracing::warn!(error = %e, "could not remove media file");
            }
            0
        }
    }
}

/// Delete every file that is named after this hash, finished or not, whatever
/// kind it is of. Returns how many bytes that freed.
pub async fn remove_any(root: &Path, hash: &str) -> u64 {
    let dir = shard(root, hash);
    let mut freed = 0;
    let Ok(mut entries) = tokio::fs::read_dir(&dir).await else {
        return 0;
    };
    while let Ok(Some(entry)) = entries.next_entry().await {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.trim_start_matches(TEMP_PREFIX).starts_with(hash) {
            freed += remove(&entry.path()).await;
        }
    }
    let _ = tokio::fs::remove_dir(dir).await;
    freed
}

/// Delete the original and every variant file, ignoring ones already gone.
/// Returns how many bytes that freed.
pub async fn remove_all(root: &Path, hash: &str, kind: Kind, widths: &[u32]) -> u64 {
    let mut freed = 0;
    for file in all_of(hash, kind, widths) {
        freed += remove(&file.path(root)).await;
    }
    // Drop the shard directory when it is now empty (fails harmlessly if not).
    let _ = tokio::fs::remove_dir(shard(root, hash)).await;
    freed
}

#[cfg(test)]
mod tests {
    use super::*;

    const H: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    #[test]
    fn accepts_server_generated_names() {
        let f = parse_name(&format!("{H}.png")).unwrap();
        assert_eq!((f.width, f.kind), (None, Kind::Png));
        let f = parse_name(&format!("{H}-960.webp")).unwrap();
        assert_eq!((f.width, f.kind), (Some(960), Kind::Webp));
        for kind in Kind::ALL {
            let name = format!("{H}.{}", kind.ext());
            assert_eq!(parse_name(&name).map(|f| f.kind), Some(kind));
        }
    }

    #[test]
    fn rejects_everything_else() {
        let bad = [
            "../etc/passwd".to_owned(),
            "..%2f..%2fetc%2fpasswd".to_owned(),
            "/etc/passwd".to_owned(),
            format!("../{H}.png"),
            format!("{H}/../{H}.png"),
            format!("{H}.png/"),
            format!("{H}.png\0.html"),
            format!("{H}.PNG"),
            format!("{H}.html"),
            format!("{H}.jpeg"),
            format!("{H}-481.png"),
            format!("{H}-0480.png"),
            format!("{H}-+480.png"),
            format!("{H}-480.svg"),
            format!("{H}-480.pdf"),
            format!("{H}-480.mp4"),
            format!("{H}-.png"),
            format!("{}.png", H.to_uppercase()),
            format!("{}.png", &H[..63]),
            format!("{H}a.png"),
            format!("{H}.png.png"),
            format!("{H}..png"),
            ".png".to_owned(),
            String::new(),
            "..".to_owned(),
            format!("{H}\\..\\x.png"),
        ];
        for name in &bad {
            assert!(parse_name(name).is_none(), "{name:?} must be rejected");
        }
    }

    #[test]
    fn names_round_trip() {
        for w in [None, Some(480), Some(1600)] {
            let n = file_name(H, w, Kind::Jpeg);
            let p = parse_name(&n).unwrap();
            assert_eq!((p.hash.as_str(), p.width, p.kind), (H, w, Kind::Jpeg));
            assert_eq!(file_name(&p.hash, p.width, p.kind), n);
        }
    }

    #[test]
    fn paths_stay_inside_the_root() {
        let p = parse_name(&format!("{H}-480.png")).unwrap();
        let path = p.path(Path::new("/data/media"));
        assert_eq!(
            path,
            Path::new("/data/media")
                .join("01")
                .join(format!("{H}-480.png"))
        );
    }
}
