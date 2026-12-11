//! Zip open with zip-slip, zip-bomb and size checks before any file is kept.

use std::io::{Cursor, Read};

const MAX_ENTRIES: usize = 256;
const MAX_UNCOMPRESSED: u64 = 32 * 1024 * 1024;
const MAX_ENTRY: u64 = 8 * 1024 * 1024;
const MAX_COMPRESSED: u64 = 20 * 1024 * 1024;
const MAX_RATIO: u64 = 100;

/// Hard caps applied before a zip entry is decompressed.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub max_entries: usize,
    pub max_uncompressed: u64,
    pub max_entry: u64,
    pub max_compressed: u64,
    pub max_ratio: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_entries: MAX_ENTRIES,
            max_uncompressed: MAX_UNCOMPRESSED,
            max_entry: MAX_ENTRY,
            max_compressed: MAX_COMPRESSED,
            max_ratio: MAX_RATIO,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZipError {
    Invalid,
    TooLarge,
    TooManyEntries,
    Bomb,
    Path,
}

/// Files from a zip, keyed by a normalized relative path (`/` separators, lowercased).
#[derive(Debug, Clone, Default)]
pub struct Archive {
    files: Vec<(String, Vec<u8>)>,
}

impl Archive {
    pub fn get(&self, path: &str) -> Option<&[u8]> {
        let key = normalize_lookup(path);
        self.files
            .iter()
            .find(|(p, _)| p == &key)
            .map(|(_, b)| b.as_slice())
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &[u8])> {
        self.files.iter().map(|(p, b)| (p.as_str(), b.as_slice()))
    }

    pub fn paths(&self) -> impl Iterator<Item = &str> {
        self.files.iter().map(|(p, _)| p.as_str())
    }
}

/// Open `bytes` as a zip. Every entry is checked before its body is read.
pub fn open(bytes: &[u8], limits: Limits) -> Result<Archive, ZipError> {
    if bytes.len() as u64 > limits.max_compressed {
        return Err(ZipError::TooLarge);
    }
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| ZipError::Invalid)?;
    if zip.len() > limits.max_entries {
        return Err(ZipError::TooManyEntries);
    }
    let mut total = 0u64;
    let mut files = Vec::new();
    for i in 0..zip.len() {
        let entry = zip.by_index(i).map_err(|_| ZipError::Invalid)?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name();
        let path = normalize_entry(name)?;
        if skip_path(&path) {
            continue;
        }
        let claimed = entry.size();
        if claimed > limits.max_entry {
            return Err(ZipError::TooLarge);
        }
        total = total.saturating_add(claimed);
        if total > limits.max_uncompressed {
            return Err(ZipError::TooLarge);
        }
        let compressed = entry.compressed_size().max(1);
        if claimed / compressed > limits.max_ratio {
            return Err(ZipError::Bomb);
        }
        let mut buf = Vec::new();
        let mut limited = entry.take(limits.max_entry.saturating_add(1));
        limited
            .read_to_end(&mut buf)
            .map_err(|_| ZipError::Invalid)?;
        if buf.len() as u64 > limits.max_entry {
            return Err(ZipError::TooLarge);
        }
        if buf.len() as u64 > claimed
            && buf.len() as u64 > compressed.saturating_mul(limits.max_ratio)
        {
            return Err(ZipError::Bomb);
        }
        files.push((path, buf));
    }
    Ok(Archive { files })
}

fn skip_path(path: &str) -> bool {
    path.starts_with("__macosx/")
        || path.starts_with('.')
        || path.split('/').any(|p| p.starts_with('.'))
        || path.starts_with("node_modules/")
        || path.contains("/node_modules/")
}

/// Reject absolute paths, `..`, NULs and empty names. Lowercase for lookup.
fn normalize_entry(name: &str) -> Result<String, ZipError> {
    if name.is_empty() || name.contains('\0') {
        return Err(ZipError::Path);
    }
    let unified = name.replace('\\', "/");
    if unified.starts_with('/') || unified.starts_with("~/") {
        return Err(ZipError::Path);
    }
    let mut parts = Vec::new();
    for part in unified.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            return Err(ZipError::Path);
        }
        parts.push(part);
    }
    if parts.is_empty() {
        return Err(ZipError::Path);
    }
    Ok(parts.join("/").to_ascii_lowercase())
}

fn normalize_lookup(path: &str) -> String {
    path.replace('\\', "/")
        .trim_start_matches('/')
        .to_ascii_lowercase()
}

#[cfg(test)]
pub fn pack(files: &[(&str, &[u8])]) -> Vec<u8> {
    use zip::write::SimpleFileOptions;
    use zip::{CompressionMethod, ZipWriter};
    let mut out = Cursor::new(Vec::new());
    let mut zip = ZipWriter::new(&mut out);
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, data) in files {
        zip.start_file(*name, opts).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap();
    out.into_inner()
}

#[cfg(test)]
use std::io::Write;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_archive_round_trips() {
        let bytes = pack(&[
            ("index.html", b"<h1>Hi</h1>"),
            ("css/a.css", b"h1{color:red}"),
        ]);
        let ar = open(&bytes, Limits::default()).unwrap();
        assert_eq!(ar.get("index.html"), Some(b"<h1>Hi</h1>".as_slice()));
        assert_eq!(ar.get("CSS/A.CSS"), Some(b"h1{color:red}".as_slice()));
    }

    #[test]
    fn zip_slip_dotdot_is_rejected() {
        let bytes = pack(&[("../secret.html", b"x")]);
        assert_eq!(open(&bytes, Limits::default()).unwrap_err(), ZipError::Path);
    }

    #[test]
    fn zip_slip_absolute_is_rejected() {
        let bytes = pack(&[("/tmp/x.html", b"x")]);
        assert_eq!(open(&bytes, Limits::default()).unwrap_err(), ZipError::Path);
    }

    #[test]
    fn zip_slip_backslash_dotdot_is_rejected() {
        let bytes = pack(&[("..\\windows.html", b"x")]);
        assert_eq!(open(&bytes, Limits::default()).unwrap_err(), ZipError::Path);
    }

    #[test]
    fn too_many_entries_is_rejected() {
        let files: Vec<(String, Vec<u8>)> = (0..5)
            .map(|i| (format!("f{i}.txt"), b"x".to_vec()))
            .collect();
        let refs: Vec<(&str, &[u8])> = files
            .iter()
            .map(|(n, d)| (n.as_str(), d.as_slice()))
            .collect();
        let bytes = pack(&refs);
        let limits = Limits {
            max_entries: 3,
            ..Limits::default()
        };
        assert_eq!(open(&bytes, limits).unwrap_err(), ZipError::TooManyEntries);
    }

    #[test]
    fn oversized_archive_bytes_are_rejected() {
        let limits = Limits {
            max_compressed: 16,
            ..Limits::default()
        };
        let bytes = pack(&[("a.html", b"0123456789abcdef0123")]);
        assert_eq!(open(&bytes, limits).unwrap_err(), ZipError::TooLarge);
    }

    #[test]
    fn zip_bomb_ratio_is_rejected() {
        let zeros = vec![0u8; 50_000];
        let bytes = pack(&[("bomb.bin", &zeros)]);
        let limits = Limits {
            max_ratio: 10,
            max_entry: 60_000,
            max_uncompressed: 60_000,
            ..Limits::default()
        };
        assert_eq!(open(&bytes, limits).unwrap_err(), ZipError::Bomb);
    }

    #[test]
    fn macos_metadata_is_skipped() {
        let bytes = pack(&[
            ("index.html", b"<p>ok</p>"),
            ("__MACOSX/._index.html", b"meta"),
            (".DS_Store", b"x"),
        ]);
        let ar = open(&bytes, Limits::default()).unwrap();
        assert!(ar.get("index.html").is_some());
        assert!(ar.get("__macosx/._index.html").is_none());
        assert!(ar.get(".ds_store").is_none());
    }
}
