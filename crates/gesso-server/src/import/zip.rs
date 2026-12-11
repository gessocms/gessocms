//! Zip open with zip-slip, zip-bomb and size checks before any file is kept.

use std::collections::HashSet;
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
    check_unique_central_names(bytes)?;
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(map_zip)?;
    if zip.len() > limits.max_entries {
        return Err(ZipError::TooManyEntries);
    }
    let mut claimed_total = 0u64;
    let mut read_total = 0u64;
    let mut seen = HashSet::new();
    let mut files = Vec::new();
    for i in 0..zip.len() {
        let entry = zip.by_index(i).map_err(map_zip)?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().map_err(map_zip)?;
        let path = normalize_entry(&name)?;
        if skip_path(&path) {
            continue;
        }
        if !seen.insert(path.clone()) {
            return Err(ZipError::Path);
        }
        let claimed = entry.size();
        if claimed > limits.max_entry {
            return Err(ZipError::TooLarge);
        }
        claimed_total = claimed_total.saturating_add(claimed);
        if claimed_total > limits.max_uncompressed {
            return Err(ZipError::TooLarge);
        }
        let compressed = entry.compressed_size().max(1);
        if claimed / compressed > limits.max_ratio {
            return Err(ZipError::Bomb);
        }
        let remaining = limits.max_uncompressed.saturating_sub(read_total);
        let cap = remaining.min(limits.max_entry);
        let mut buf = Vec::new();
        let mut limited = entry.take(cap.saturating_add(1));
        limited
            .read_to_end(&mut buf)
            .map_err(|_| ZipError::Invalid)?;
        if buf.len() as u64 > limits.max_entry || buf.len() as u64 > remaining {
            return Err(ZipError::TooLarge);
        }
        if buf.len() as u64 > claimed
            && buf.len() as u64 > compressed.saturating_mul(limits.max_ratio)
        {
            return Err(ZipError::Bomb);
        }
        read_total = read_total.saturating_add(buf.len() as u64);
        if read_total > limits.max_uncompressed {
            return Err(ZipError::TooLarge);
        }
        files.push((path, buf));
    }
    Ok(Archive { files })
}

fn find_eocd(bytes: &[u8]) -> Option<usize> {
    if bytes.len() < 22 {
        return None;
    }
    let start = bytes.len().saturating_sub(65_535 + 22);
    let mut i = bytes.len() - 22;
    loop {
        if bytes[i..i + 4] == [0x50, 0x4b, 0x05, 0x06] {
            let comment = u16::from_le_bytes([bytes[i + 20], bytes[i + 21]]) as usize;
            if i + 22 + comment == bytes.len() {
                return Some(i);
            }
        }
        if i == start {
            return None;
        }
        i -= 1;
    }
}

fn check_unique_central_names(bytes: &[u8]) -> Result<(), ZipError> {
    let eocd = find_eocd(bytes).ok_or(ZipError::Invalid)?;
    let n = u16::from_le_bytes([bytes[eocd + 8], bytes[eocd + 9]]) as usize;
    let cd_off = u32::from_le_bytes([
        bytes[eocd + 16],
        bytes[eocd + 17],
        bytes[eocd + 18],
        bytes[eocd + 19],
    ]) as usize;
    let mut i = cd_off;
    let mut seen = HashSet::new();
    for _ in 0..n {
        if i + 46 > bytes.len() || bytes[i..i + 4] != [0x50, 0x4b, 0x01, 0x02] {
            return Err(ZipError::Invalid);
        }
        let name_len = u16::from_le_bytes([bytes[i + 28], bytes[i + 29]]) as usize;
        let extra_len = u16::from_le_bytes([bytes[i + 30], bytes[i + 31]]) as usize;
        let comment_len = u16::from_le_bytes([bytes[i + 32], bytes[i + 33]]) as usize;
        let name_at = i + 46;
        let name_end = name_at.saturating_add(name_len);
        if name_end > bytes.len() {
            return Err(ZipError::Invalid);
        }
        let name = std::str::from_utf8(&bytes[name_at..name_end]).map_err(|_| ZipError::Invalid)?;
        if let Ok(path) = normalize_entry(name) {
            if !skip_path(&path) && !seen.insert(path) {
                return Err(ZipError::Path);
            }
        }
        i = i
            .saturating_add(46)
            .saturating_add(name_len)
            .saturating_add(extra_len)
            .saturating_add(comment_len);
    }
    Ok(())
}

fn map_zip(err: zip::result::ZipError) -> ZipError {
    if err.to_string().to_ascii_lowercase().contains("duplicate") {
        ZipError::Path
    } else {
        ZipError::Invalid
    }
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
use std::io::Write;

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

/// Store-method zip that does not go through `ZipWriter` (which rejects duplicates).
#[cfg(test)]
fn pack_stored(files: &[(&str, &[u8])]) -> Vec<u8> {
    fn crc32(data: &[u8]) -> u32 {
        let mut crc = 0xFFFF_FFFFu32;
        for &b in data {
            crc ^= u32::from(b);
            for _ in 0..8 {
                let bit = crc & 1;
                crc >>= 1;
                if bit != 0 {
                    crc ^= 0xEDB8_8320;
                }
            }
        }
        !crc
    }
    let mut locals = Vec::new();
    let mut centrals = Vec::new();
    let mut offset = 0u32;
    for (name, data) in files {
        let name_b = name.as_bytes();
        let crc = crc32(data);
        let mut local = Vec::with_capacity(30 + name_b.len() + data.len());
        local.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        local.extend_from_slice(&20u16.to_le_bytes());
        local.extend_from_slice(&0u16.to_le_bytes());
        local.extend_from_slice(&0u16.to_le_bytes());
        local.extend_from_slice(&0u16.to_le_bytes());
        local.extend_from_slice(&0u16.to_le_bytes());
        local.extend_from_slice(&crc.to_le_bytes());
        local.extend_from_slice(&(data.len() as u32).to_le_bytes());
        local.extend_from_slice(&(data.len() as u32).to_le_bytes());
        local.extend_from_slice(&(name_b.len() as u16).to_le_bytes());
        local.extend_from_slice(&0u16.to_le_bytes());
        local.extend_from_slice(name_b);
        local.extend_from_slice(data);
        let mut central = Vec::with_capacity(46 + name_b.len());
        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(name_b.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name_b);
        offset += local.len() as u32;
        locals.extend_from_slice(&local);
        centrals.extend_from_slice(&central);
    }
    let mut out = locals;
    let central_len = centrals.len() as u32;
    let central_off = out.len() as u32;
    out.extend_from_slice(&centrals);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    let n = files.len() as u16;
    out.extend_from_slice(&n.to_le_bytes());
    out.extend_from_slice(&n.to_le_bytes());
    out.extend_from_slice(&central_len.to_le_bytes());
    out.extend_from_slice(&central_off.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

/// Overwrite uncompressed-size fields in local and central headers (test helper).
#[cfg(test)]
pub fn lie_uncompressed(bytes: &mut [u8], size: u32) {
    let le = size.to_le_bytes();
    let mut i = 0;
    while i + 30 <= bytes.len() {
        if bytes[i..i + 4] == [0x50, 0x4b, 0x03, 0x04] {
            bytes[i + 22..i + 26].copy_from_slice(&le);
            i += 4;
            continue;
        }
        if bytes[i..i + 4] == [0x50, 0x4b, 0x01, 0x02] && i + 28 <= bytes.len() {
            bytes[i + 24..i + 28].copy_from_slice(&le);
            i += 4;
            continue;
        }
        i += 1;
    }
}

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

    #[test]
    fn duplicate_and_case_colliding_paths_are_rejected() {
        let twice = pack_stored(&[("index.html", b"a"), ("INDEX.HTML", b"b")]);
        assert_eq!(open(&twice, Limits::default()).unwrap_err(), ZipError::Path);
        let same = pack_stored(&[("a/b.txt", b"1"), ("a/b.txt", b"2")]);
        assert_eq!(open(&same, Limits::default()).unwrap_err(), ZipError::Path);
    }

    #[test]
    fn faked_uncompressed_size_cannot_bypass_total_cap() {
        let mut data = vec![0u8; 3_000_000];
        for (i, b) in data.iter_mut().enumerate() {
            *b = (i % 251) as u8;
        }
        let honest = pack(&[("big.bin", &data)]);
        let limits = Limits {
            max_uncompressed: 2_000_000,
            max_entry: 4_000_000,
            max_compressed: 20 * 1024 * 1024,
            max_ratio: 100,
            ..Limits::default()
        };
        assert_eq!(open(&honest, limits).unwrap_err(), ZipError::TooLarge);
        let mut lying = honest;
        lie_uncompressed(&mut lying, 1);
        let err = open(&lying, limits).unwrap_err();
        assert!(
            err == ZipError::TooLarge || err == ZipError::Invalid,
            "faked size must not import, got {err:?}"
        );
    }
}
