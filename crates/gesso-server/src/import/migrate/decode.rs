//! Any export file as a stream of valid UTF-8, with a cap on its size.

use crate::import::entities::windows_1252;
use std::io::{self, BufRead, Read};

const CHUNK: usize = 64 * 1024;

/// Raised by [`Utf8Reader`] when the input is longer than allowed.
#[derive(Debug)]
pub struct InputTooLarge;

impl std::fmt::Display for InputTooLarge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the file is too large")
    }
}

impl std::error::Error for InputTooLarge {}

/// Whether `e` came from a size cap rather than the disk.
pub fn is_too_large(e: &io::Error) -> bool {
    e.get_ref().is_some_and(|e| e.is::<InputTooLarge>())
}

pub fn too_large() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, InputTooLarge)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Encoding {
    Utf8,
    Latin1,
    Utf16 { big: bool },
}

/// Decodes UTF-8, UTF-16 (by its byte order mark) and Windows-1252. Bytes that
/// are not UTF-8 in a UTF-8 file are read as Windows-1252: that is what they
/// are in practice, and nothing is lost.
pub struct Utf8Reader<R> {
    inner: R,
    raw: Vec<u8>,
    out: String,
    at: usize,
    encoding: Option<Encoding>,
    left: u64,
    done: bool,
    repaired: bool,
}

impl<R: Read> Utf8Reader<R> {
    pub fn new(inner: R, max_input: u64) -> Self {
        Self {
            inner,
            raw: Vec::new(),
            out: String::new(),
            at: 0,
            encoding: None,
            left: max_input,
            done: false,
            repaired: false,
        }
    }

    /// Whether some bytes were not in the encoding the file claims.
    pub fn repaired(&self) -> bool {
        self.repaired
    }

    fn refill(&mut self) -> io::Result<()> {
        self.out.clear();
        self.at = 0;
        while self.out.is_empty() && !self.done {
            let kept = self.raw.len();
            self.raw.resize(kept + CHUNK, 0);
            let n = match self.inner.read(&mut self.raw[kept..]) {
                Ok(n) => n,
                Err(e) => {
                    self.raw.truncate(kept);
                    if e.kind() == io::ErrorKind::Interrupted {
                        continue;
                    }
                    return Err(e);
                }
            };
            self.raw.truncate(kept + n);
            self.done = n == 0;
            self.left = self.left.checked_sub(n as u64).ok_or_else(too_large)?;
            let encoding = match self.encoding {
                Some(e) => e,
                None => {
                    // A byte order mark or an XML declaration needs a few bytes.
                    if self.raw.len() < 128 && !self.done {
                        continue;
                    }
                    let (e, skip) = detect(&self.raw);
                    self.raw.drain(..skip);
                    self.encoding = Some(e);
                    e
                }
            };
            let used = match encoding {
                Encoding::Utf8 => self.utf8(),
                Encoding::Latin1 => {
                    self.out.extend(self.raw.iter().map(|b| windows_1252(*b)));
                    self.raw.len()
                }
                Encoding::Utf16 { big } => self.utf16(big),
            };
            self.raw.drain(..used);
        }
        Ok(())
    }

    fn utf8(&mut self) -> usize {
        let mut at = 0;
        while at < self.raw.len() {
            match std::str::from_utf8(&self.raw[at..]) {
                Ok(text) => {
                    self.out.push_str(text);
                    return self.raw.len();
                }
                Err(e) => {
                    let good = at + e.valid_up_to();
                    if let Ok(text) = std::str::from_utf8(&self.raw[at..good]) {
                        self.out.push_str(text);
                    }
                    let bad = match e.error_len() {
                        Some(n) => n,
                        // A character cut by the end of the chunk.
                        None if !self.done => return good,
                        None => self.raw.len() - good,
                    };
                    self.repaired = true;
                    let bytes = &self.raw[good..good + bad];
                    self.out.extend(bytes.iter().map(|b| windows_1252(*b)));
                    at = good + bad;
                }
            }
        }
        at
    }

    fn utf16(&mut self, big: bool) -> usize {
        let unit = |pair: &[u8; 2]| match big {
            true => u16::from_be_bytes(*pair),
            false => u16::from_le_bytes(*pair),
        };
        let (mut pairs, _) = self.raw.as_chunks::<2>();
        // Keep the first half of a surrogate pair for the next chunk.
        if let Some((last, rest)) = pairs.split_last() {
            if !self.done && unit(last) & 0xFC00 == 0xD800 {
                pairs = rest;
            }
        }
        let used = 2 * pairs.len();
        let units = pairs.iter().map(unit);
        for c in char::decode_utf16(units) {
            self.repaired |= c.is_err();
            self.out.push(c.unwrap_or(char::REPLACEMENT_CHARACTER));
        }
        if self.done {
            self.raw.len()
        } else {
            used
        }
    }
}

fn detect(head: &[u8]) -> (Encoding, usize) {
    if head.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return (Encoding::Utf8, 3);
    }
    if head.starts_with(&[0xFF, 0xFE]) {
        return (Encoding::Utf16 { big: false }, 2);
    }
    if head.starts_with(&[0xFE, 0xFF]) {
        return (Encoding::Utf16 { big: true }, 2);
    }
    let head = String::from_utf8_lossy(&head[..head.len().min(128)]).to_ascii_lowercase();
    let latin = head.trim_start().starts_with("<?xml")
        && head
            .split_once("encoding=")
            .map(|(_, rest)| rest.trim_start_matches(['"', '\'']))
            .is_some_and(|name| {
                [
                    "iso-8859-1",
                    "iso-8859-15",
                    "windows-1252",
                    "latin1",
                    "us-ascii",
                ]
                .iter()
                .any(|n| name.starts_with(n))
            });
    if latin {
        (Encoding::Latin1, 0)
    } else {
        (Encoding::Utf8, 0)
    }
}

impl<R: Read> Read for Utf8Reader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut from = self.fill_buf()?;
        let n = from.read(buf)?;
        self.consume(n);
        Ok(n)
    }
}

impl<R: Read> BufRead for Utf8Reader<R> {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        if self.at >= self.out.len() {
            self.refill()?;
        }
        Ok(&self.out.as_bytes()[self.at..])
    }

    fn consume(&mut self, n: usize) {
        self.at = (self.at + n).min(self.out.len());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Hands out a few bytes at a time, so characters get cut.
    struct Drip<'a>(&'a [u8]);

    impl Read for Drip<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let n = self.0.len().min(3).min(buf.len());
            buf[..n].copy_from_slice(&self.0[..n]);
            self.0 = &self.0[n..];
            Ok(n)
        }
    }

    fn read(bytes: &[u8]) -> (String, bool) {
        let mut r = Utf8Reader::new(Drip(bytes), 1 << 20);
        let mut s = String::new();
        r.read_to_string(&mut s).unwrap();
        (s, r.repaired())
    }

    #[test]
    fn decodes_what_exports_come_in() {
        let text = "slug,título\nolá,€5 😀 fim\n".repeat(20);
        assert_eq!(read(text.as_bytes()), (text.clone(), false));
        let bom = [&[0xEF, 0xBB, 0xBF], text.as_bytes()].concat();
        assert_eq!(read(&bom), (text.clone(), false));
        for big in [false, true] {
            let mut wide = if big {
                vec![0xFE, 0xFF]
            } else {
                vec![0xFF, 0xFE]
            };
            for u in text.encode_utf16() {
                wide.extend(if big {
                    u.to_be_bytes()
                } else {
                    u.to_le_bytes()
                });
            }
            assert_eq!(read(&wide), (text.clone(), false), "big endian: {big}");
        }
    }

    #[test]
    fn stray_windows_bytes_are_read_as_such() {
        let (text, repaired) = read(b"caf\xe9 \x93quoted\x94 \xe2\x82\xac");
        assert_eq!(text, "café “quoted” €");
        assert!(repaired);
        let xml = b"<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?><t>caf\xe9</t>";
        let (text, repaired) = read(xml);
        assert!(text.ends_with("<t>café</t>") && !repaired);
    }

    #[test]
    fn input_over_the_cap_is_an_error() {
        let mut r = Utf8Reader::new(&[b'a'; 1000][..], 999);
        let err = r.read_to_end(&mut Vec::new()).unwrap_err();
        assert!(is_too_large(&err));
        let mut r = Utf8Reader::new(&[b'a'; 1000][..], 1000);
        assert_eq!(r.read_to_end(&mut Vec::new()).unwrap(), 1000);
    }
}
