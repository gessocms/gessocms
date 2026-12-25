//! Zip open with zip-slip, zip-bomb and size checks before any file is kept.

use std::collections::HashSet;
use std::io::{Cursor, Read, Seek, SeekFrom};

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

    /// Its place among the entries of the archive, for [`Index::read`].
    pub fn position(&self, path: &str) -> Option<usize> {
        let key = normalize_lookup(path);
        self.files.iter().position(|(p, _)| p == &key)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &[u8])> {
        self.files.iter().map(|(p, b)| (p.as_str(), b.as_slice()))
    }

    pub fn paths(&self) -> impl Iterator<Item = &str> {
        self.files.iter().map(|(p, _)| p.as_str())
    }

    /// Name the files as if the folder they all sit in had been the archive.
    pub fn leave_top_folder(&mut self) {
        let top = top_folder(self.paths()).to_owned();
        for (path, _) in &mut self.files {
            if let Some(rest) = path.strip_prefix(&top) {
                *path = rest.to_owned();
            }
        }
    }
}

/// The folder everything in an archive sits in, as `site/dist/`, or nothing.
/// A note next to it, such as a license, does not count.
pub fn top_folder<'a>(paths: impl Iterator<Item = &'a str>) -> &'a str {
    let is_note = |path: &str| {
        let (_, ext) = path.rsplit_once('.').unwrap_or(("", ""));
        !path.contains('/') && matches!(ext, "" | "txt" | "md" | "pdf")
    };
    let folder = |path: &'a str| path.rfind('/').map_or("", |at| &path[..=at]);
    paths
        .filter(|path| !is_note(path))
        .fold(None, |common: Option<&str>, path| {
            let mut common = common.unwrap_or_else(|| folder(path));
            while !path.starts_with(common) {
                common = folder(&common[..common.len() - 1]);
            }
            Some(common)
        })
        .unwrap_or("")
}

/// Open `bytes` as a zip. Every entry is checked before its body is read.
pub fn open(bytes: &[u8], limits: Limits) -> Result<Archive, ZipError> {
    let mut index = Index::open(Cursor::new(bytes), limits)?;
    let mut read_total = 0u64;
    let mut files = Vec::new();
    for i in 0..index.entries.len() {
        let remaining = limits.max_uncompressed.saturating_sub(read_total);
        let body = index.read(i, remaining)?;
        read_total = read_total.saturating_add(body.len() as u64);
        files.push((index.entries[i].path.to_ascii_lowercase(), body));
    }
    Ok(Archive { files })
}

/// A file in an archive that was checked but not read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Relative, with `/` separators, in the letters it was stored with. No
    /// two entries differ only in case.
    pub path: String,
    /// Bytes it claims to unpack to.
    pub size: u64,
    compressed: u64,
    at: usize,
}

/// The list of files in a zip. Bodies are read one at a time, on demand.
pub struct Index<R> {
    zip: zip::ZipArchive<R>,
    entries: Vec<Entry>,
    limits: Limits,
}

impl<R: Read + Seek> Index<R> {
    pub fn open(mut input: R, limits: Limits) -> Result<Self, ZipError> {
        let len = input
            .seek(SeekFrom::End(0))
            .map_err(|_| ZipError::Invalid)?;
        if len > limits.max_compressed {
            return Err(ZipError::TooLarge);
        }
        check_unique_central_names(&mut input, len, &limits)?;
        let zip = zip::ZipArchive::new(input).map_err(map_zip)?;
        if zip.len() > limits.max_entries {
            return Err(ZipError::TooManyEntries);
        }
        let mut claimed_total = 0u64;
        let mut seen = HashSet::new();
        let mut entries = Vec::new();
        for at in 0..zip.len() {
            let entry = zip.by_index_data(at).map_err(map_zip)?;
            if entry.is_dir() {
                continue;
            }
            let path = normalize_entry(&entry.name().map_err(map_zip)?)?;
            let lower = path.to_ascii_lowercase();
            if skip_path(&lower) {
                continue;
            }
            if !seen.insert(lower) {
                return Err(ZipError::Path);
            }
            let size = entry.size();
            if size > limits.max_entry {
                return Err(ZipError::TooLarge);
            }
            claimed_total = claimed_total.saturating_add(size);
            if claimed_total > limits.max_uncompressed {
                return Err(ZipError::TooLarge);
            }
            let compressed = entry.compressed_size().max(1);
            if size / compressed > limits.max_ratio {
                return Err(ZipError::Bomb);
            }
            entries.push(Entry {
                path,
                size,
                compressed,
                at,
            });
        }
        Ok(Self {
            zip,
            entries,
            limits,
        })
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Unpack one file of at most `max` bytes. What the entry claims about its
    /// size is not trusted.
    pub fn read(&mut self, i: usize, max: u64) -> Result<Vec<u8>, ZipError> {
        let max = max.min(self.limits.max_entry);
        let (size, compressed) = self
            .entries
            .get(i)
            .map(|e| (e.size, e.compressed))
            .ok_or(ZipError::Invalid)?;
        let mut body = Vec::new();
        self.reader(i)?
            .take(max.saturating_add(1))
            .read_to_end(&mut body)
            .map_err(|_| ZipError::Invalid)?;
        let len = body.len() as u64;
        if len > max {
            return Err(ZipError::TooLarge);
        }
        if len > size && len > compressed.saturating_mul(self.limits.max_ratio) {
            return Err(ZipError::Bomb);
        }
        Ok(body)
    }

    /// Unpack one file as a stream. The caller caps how much it reads.
    pub fn reader(&mut self, i: usize) -> Result<impl Read + '_, ZipError> {
        let at = self.entries.get(i).ok_or(ZipError::Invalid)?.at;
        self.zip.by_index(at).map_err(map_zip)
    }
}

const EOCD_LEN: usize = 22;

fn find_eocd(tail: &[u8]) -> Option<usize> {
    if tail.len() < EOCD_LEN {
        return None;
    }
    (0..=tail.len() - EOCD_LEN).rev().find(|&i| {
        tail[i..i + 4] == [0x50, 0x4b, 0x05, 0x06]
            && i + EOCD_LEN + usize::from(u16::from_le_bytes([tail[i + 20], tail[i + 21]]))
                == tail.len()
    })
}

/// Compare names in the archive's directory, where the `zip` crate only shows
/// the last of two equal ones.
fn check_unique_central_names<R: Read + Seek>(
    input: &mut R,
    len: u64,
    limits: &Limits,
) -> Result<(), ZipError> {
    let mut read_at = |from: u64, n: usize| -> Result<Vec<u8>, ZipError> {
        let mut buf = vec![0; n];
        input
            .seek(SeekFrom::Start(from))
            .and_then(|_| input.read_exact(&mut buf))
            .map_err(|_| ZipError::Invalid)?;
        Ok(buf)
    };
    let tail_len = len.min(65_535 + EOCD_LEN as u64);
    let tail = read_at(len - tail_len, tail_len as usize)?;
    let eocd = find_eocd(&tail).ok_or(ZipError::Invalid)?;
    let n = usize::from(u16::from_le_bytes([tail[eocd + 8], tail[eocd + 9]]));
    let word = |at: usize| {
        u64::from(u32::from_le_bytes([
            tail[at],
            tail[at + 1],
            tail[at + 2],
            tail[at + 3],
        ]))
    };
    let (size, offset) = (word(eocd + 12), word(eocd + 16));
    if offset.saturating_add(size) > len {
        return Err(ZipError::Invalid);
    }
    // The directory is read whole, so its size has to fit the entry cap.
    if size > limits.max_entries as u64 * 4096 {
        return Err(ZipError::TooManyEntries);
    }
    let bytes = read_at(offset, size as usize)?;
    let mut i = 0usize;
    let mut seen = HashSet::new();
    for _ in 0..n {
        if i + 46 > bytes.len() || bytes[i..i + 4] != [0x50, 0x4b, 0x01, 0x02] {
            return Err(ZipError::Invalid);
        }
        let short = |at: usize| usize::from(u16::from_le_bytes([bytes[at], bytes[at + 1]]));
        let name_len = short(i + 28);
        let name_at = i + 46;
        let name_end = name_at.saturating_add(name_len);
        if name_end > bytes.len() {
            return Err(ZipError::Invalid);
        }
        let name = std::str::from_utf8(&bytes[name_at..name_end]).map_err(|_| ZipError::Invalid)?;
        if let Ok(path) = normalize_entry(name) {
            let path = path.to_ascii_lowercase();
            if !skip_path(&path) && !seen.insert(path) {
                return Err(ZipError::Path);
            }
        }
        i = name_end
            .saturating_add(short(i + 30))
            .saturating_add(short(i + 32));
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

/// Reject absolute paths, `..`, NULs and empty names.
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
    Ok(parts.join("/"))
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
    fn an_index_lists_files_and_reads_them_one_by_one() {
        let noise: Vec<u8> = (0..5000u32).map(|i| (i * i % 251) as u8).collect();
        let bytes = pack(&[
            ("Posts/First Post.md", b"# Hi"),
            (".git/config", b"x"),
            ("img/A.png", &noise),
        ]);
        let mut index = Index::open(Cursor::new(&bytes), Limits::default()).unwrap();
        let paths: Vec<&str> = index.entries().iter().map(|e| e.path.as_str()).collect();
        assert_eq!(paths, ["Posts/First Post.md", "img/A.png"]);
        assert_eq!(index.read(0, 100).unwrap(), b"# Hi");
        assert_eq!(index.read(1, 100).unwrap_err(), ZipError::TooLarge);
        assert_eq!(index.read(2, 100).unwrap_err(), ZipError::Invalid);
        let mut lying = bytes;
        lie_uncompressed(&mut lying, 1);
        let mut index = Index::open(Cursor::new(&lying), Limits::default()).unwrap();
        assert!(index.read(1, 100).is_err());
    }

    #[test]
    fn a_directory_past_the_end_is_rejected() {
        let mut bytes = pack(&[("a.html", b"x")]);
        let eocd = bytes.len() - EOCD_LEN;
        bytes[eocd + 16..eocd + 20].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(
            open(&bytes, Limits::default()).unwrap_err(),
            ZipError::Invalid
        );
        assert_eq!(
            open(b"PK", Limits::default()).unwrap_err(),
            ZipError::Invalid
        );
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
