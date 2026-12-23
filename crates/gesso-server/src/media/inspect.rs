//! Checks a document, audio or video file on disk before it enters the
//! library. Reads headers and seeks past the rest, so memory use does not
//! depend on the size of the file.

use super::sniff::{Family, Kind};
use super::MediaError;
use crate::import::zip::{Index, Limits as ZipLimits};
use std::io::{self, BufReader, Read, Seek, SeekFrom};

/// What a checked file turned out to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Facts {
    pub kind: Kind,
    /// Of a video. 0 when there is nothing to see or the file does not say.
    pub width: u32,
    pub height: u32,
    pub duration_ms: Option<u64>,
}

impl From<Kind> for Facts {
    fn from(kind: Kind) -> Self {
        Self {
            kind,
            width: 0,
            height: 0,
            duration_ms: None,
        }
    }
}

const NOT_TEXT: MediaError = MediaError::Invalid("the text file has characters no text has");
const MARKUP: MediaError =
    MediaError::Invalid("web pages, scripts and XML are not accepted, whatever the file is called");
const TEXT_NAME: MediaError =
    MediaError::Invalid("a text file has to be called .txt, .csv or .vtt");
const NOT_VTT: MediaError =
    MediaError::Invalid("captions have to be a WebVTT file, which starts with the word WEBVTT");
const BROKEN_PDF: MediaError = MediaError::Invalid("the PDF is damaged or not complete");
const NOT_OFFICE: MediaError =
    MediaError::Invalid("this archive is not a Word, Excel, PowerPoint or OpenDocument file");
const MACROS: MediaError = MediaError::Invalid("documents with macros are not accepted");
const BROKEN_AUDIO: MediaError = MediaError::Invalid("the audio file is damaged or not complete");
const BROKEN_VIDEO: MediaError = MediaError::Invalid("the video file is damaged or not complete");
const OGG_CODEC: MediaError =
    MediaError::Invalid("an Ogg file has to hold Vorbis, Opus or FLAC audio");
const QUICKTIME: MediaError = MediaError::Invalid(
    "this is a QuickTime movie, which many browsers cannot play. Save it as MP4",
);
const PHOTO: MediaError = MediaError::Invalid(
    "this photo format cannot be shown by every browser. Save it as JPEG or PNG",
);
const MATROSKA: MediaError =
    MediaError::Invalid("browsers cannot play this kind of Matroska file. Save it as MP4 or WebM");

/// Captions are read into the page as text, so they are kept small.
const MAX_VTT: u64 = 2 * 1024 * 1024;
/// Parts looked at in a video or audio container. Real files have a few dozen.
const MAX_PARTS: usize = 4096;

/// `name` only decides between plain text, CSV and captions.
pub fn inspect(
    file: impl Read + Seek,
    len: u64,
    family: Family,
    name: &str,
) -> Result<Facts, MediaError> {
    let mut file = BufReader::new(file);
    match family {
        Family::Image(kind) => Ok(kind.into()),
        Family::Pdf => pdf(&mut file, len),
        Family::Zip => office(file),
        Family::Text => text(&mut file, len, name),
        Family::Mp3 => mp3(&mut file, len),
        Family::Wav => wav(&mut file, len),
        Family::Ogg => ogg(&mut file, len),
        Family::Webm => webm(&mut file, len),
        Family::Mp4 => mp4(&mut file, len),
    }
}

fn io_err(e: io::Error) -> MediaError {
    if e.kind() == io::ErrorKind::UnexpectedEof {
        return MediaError::Invalid("the file is damaged or not complete");
    }
    tracing::error!(error = %e, "upload spool read failed");
    MediaError::Internal
}

/// As many bytes as there are, up to `n`.
fn read_at(f: &mut (impl Read + Seek), at: u64, n: usize) -> Result<Vec<u8>, MediaError> {
    f.seek(SeekFrom::Start(at)).map_err(io_err)?;
    let mut buf = Vec::with_capacity(n);
    f.take(n as u64).read_to_end(&mut buf).map_err(io_err)?;
    Ok(buf)
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn be64(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

fn le32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn finds(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|part| part == needle)
}

/// `units` of `1/per_second` seconds, in milliseconds.
fn millis(units: u64, per_second: u64) -> Option<u64> {
    if per_second == 0 || units == 0 {
        return None;
    }
    u64::try_from(u128::from(units) * 1000 / u128::from(per_second)).ok()
}

// ------------------------------------------------------------- documents

fn pdf(f: &mut (impl Read + Seek), len: u64) -> Result<Facts, MediaError> {
    const TAIL: u64 = 64 * 1024;
    let start = len.saturating_sub(TAIL);
    let tail = read_at(f, start, TAIL as usize)?;
    if !finds(&tail, b"startxref") || !finds(&tail, b"%%EOF") {
        return Err(BROKEN_PDF);
    }
    Ok(Kind::Pdf.into())
}

fn office(f: impl Read + Seek) -> Result<Facts, MediaError> {
    // Only one or two small parts are unpacked, so the ratio does not matter.
    let limits = ZipLimits {
        max_entries: 20_000,
        max_uncompressed: u64::MAX,
        max_entry: u64::MAX,
        max_compressed: u64::MAX,
        max_ratio: u64::MAX,
    };
    let mut zip = Index::open(f, limits).map_err(|_| NOT_OFFICE)?;
    let paths: Vec<String> = zip
        .entries()
        .iter()
        .map(|entry| entry.path.to_ascii_lowercase())
        .collect();
    let has = |wanted: &str| paths.iter().any(|path| path == wanted);
    let macros = |path: &String| {
        path.ends_with("vbaproject.bin")
            || path.starts_with("basic/")
            || path.starts_with("scripts/")
    };
    if paths.iter().any(macros) {
        return Err(MACROS);
    }
    if let Some(at) = paths.iter().position(|path| path == "mimetype") {
        let mime = zip.read(at, 100).map_err(|_| NOT_OFFICE)?;
        return match mime.trim_ascii() {
            b"application/vnd.oasis.opendocument.text" => Ok(Kind::Odt.into()),
            b"application/vnd.oasis.opendocument.spreadsheet" => Ok(Kind::Ods.into()),
            _ => Err(NOT_OFFICE),
        };
    }
    let types = paths
        .iter()
        .position(|path| path == "[content_types].xml")
        .ok_or(NOT_OFFICE)?;
    let types = zip.read(types, 4 * 1024 * 1024).map_err(|_| NOT_OFFICE)?;
    if finds(&types.to_ascii_lowercase(), b"macroenabled") {
        return Err(MACROS);
    }
    if has("word/document.xml") {
        Ok(Kind::Docx.into())
    } else if has("xl/workbook.xml") {
        Ok(Kind::Xlsx.into())
    } else if has("ppt/presentation.xml") {
        Ok(Kind::Pptx.into())
    } else {
        Err(NOT_OFFICE)
    }
}

/// Printable, a line break or a tab. Bytes above ASCII are letters in some
/// encoding.
pub(super) fn is_text(b: u8) -> bool {
    matches!(b, b'\t' | b'\n' | b'\r' | 0x0C) || (b >= 0x20 && b != 0x7F)
}

/// Starts the way HTML, SVG and XML do.
pub(super) fn opens_with_markup(text: &[u8]) -> bool {
    matches!(text, [b'<', next, ..] if next.is_ascii_alphabetic() || matches!(next, b'!' | b'?' | b'/'))
}

fn text(f: &mut (impl Read + Seek), len: u64, name: &str) -> Result<Facts, MediaError> {
    let ext = name
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase());
    let kind = match ext.as_deref() {
        Some("txt" | "text") => Kind::Txt,
        Some("csv") => Kind::Csv,
        Some("vtt") => Kind::Vtt,
        _ => return Err(TEXT_NAME),
    };
    if kind == Kind::Vtt {
        return captions(f, len);
    }
    let head = read_at(f, 0, 2)?;
    // Spreadsheets save text in this encoding: two bytes for a letter.
    let wide = match head.as_slice() {
        [0xFF, 0xFE] => Some(0),
        [0xFE, 0xFF] => Some(1),
        _ => None,
    };
    let mut buf = vec![0u8; 64 * 1024];
    f.seek(SeekFrom::Start(if wide.is_some() { 2 } else { 0 }))
        .map_err(io_err)?;
    let mut opening = Vec::new();
    // The first byte of a pair that the previous read cut.
    let mut odd: Option<u8> = None;
    loop {
        let n = f.read(&mut buf).map_err(io_err)?;
        if n == 0 {
            break;
        }
        let read = &buf[..n];
        let Some(high_last) = wide else {
            if !read.iter().all(|b| is_text(*b)) {
                return Err(NOT_TEXT);
            }
            push_opening(&mut opening, read.iter().copied());
            continue;
        };
        let bytes: Vec<u8> = odd.take().into_iter().chain(read.iter().copied()).collect();
        let (pairs, rest) = bytes.as_chunks::<2>();
        odd = rest.first().copied();
        let units: Vec<u16> = pairs
            .iter()
            .map(|p| {
                if high_last == 0 {
                    u16::from_le_bytes(*p)
                } else {
                    u16::from_be_bytes(*p)
                }
            })
            .collect();
        if units
            .iter()
            .any(|u| u8::try_from(*u).is_ok_and(|b| !is_text(b)))
        {
            return Err(NOT_TEXT);
        }
        let ascii = units.iter().map(|u| u8::try_from(*u).unwrap_or(b'x'));
        push_opening(&mut opening, ascii);
    }
    if odd.is_some() {
        return Err(NOT_TEXT);
    }
    let opening = opening
        .strip_prefix(&[0xEF, 0xBB, 0xBF])
        .unwrap_or(&opening);
    if opens_with_markup(opening.trim_ascii_start()) {
        return Err(MARKUP);
    }
    Ok(kind.into())
}

/// Collect the first few characters that are not white space.
fn push_opening(opening: &mut Vec<u8>, bytes: impl Iterator<Item = u8>) {
    if opening.len() >= 8 {
        return;
    }
    let seen = !opening.is_empty();
    let more = bytes
        .skip_while(|b| !seen && b.is_ascii_whitespace())
        .take(8);
    opening.extend(more);
}

fn captions(f: &mut (impl Read + Seek), len: u64) -> Result<Facts, MediaError> {
    if len > MAX_VTT {
        return Err(MediaError::Invalid("captions can be up to 2 MB"));
    }
    let bytes = read_at(f, 0, MAX_VTT as usize)?;
    let text = std::str::from_utf8(&bytes)
        .map_err(|_| MediaError::Invalid("captions have to be saved as UTF-8 text"))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let rest = text.strip_prefix("WEBVTT").ok_or(NOT_VTT)?;
    if !rest.is_empty() && !rest.starts_with([' ', '\t', '\n', '\r']) {
        return Err(NOT_VTT);
    }
    if !text.bytes().all(is_text) {
        return Err(NOT_TEXT);
    }
    Ok(Kind::Vtt.into())
}

// ----------------------------------------------------------------- audio

pub(super) struct Mp3Frame {
    bytes: u64,
    samples: u64,
    rate: u64,
    bit_rate: u64,
    /// Where an encoder puts the number of frames of a variable bit rate.
    tag_at: usize,
}

/// The MPEG audio layer III frame that starts `head`.
pub(super) fn mp3_frame(head: &[u8]) -> Option<Mp3Frame> {
    let h = be32(head, 0)?;
    if h >> 21 != 0x7FF || (h >> 17) & 3 != 1 {
        return None;
    }
    let version = (h >> 19) & 3;
    let first = version == 3;
    let bit_rate = {
        const V1: [u64; 16] = [
            0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 0,
        ];
        const V2: [u64; 16] = [
            0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160, 0,
        ];
        let at = ((h >> 12) & 15) as usize;
        1000 * if first { V1[at] } else { V2[at] }
    };
    let rate = {
        let base: u64 = match (h >> 10) & 3 {
            0 => 44_100,
            1 => 48_000,
            2 => 32_000,
            _ => return None,
        };
        match version {
            3 => base,
            2 => base / 2,
            0 => base / 4,
            _ => return None,
        }
    };
    if bit_rate == 0 {
        return None;
    }
    let samples = if first { 1152 } else { 576 };
    let padding = u64::from((h >> 9) & 1);
    let mono = (h >> 6) & 3 == 3;
    let side = match (first, mono) {
        (true, false) => 32,
        (true, true) | (false, false) => 17,
        (false, true) => 9,
    };
    Some(Mp3Frame {
        bytes: samples / 8 * bit_rate / rate + padding,
        samples,
        rate,
        bit_rate,
        tag_at: 4 + side,
    })
}

fn mp3(f: &mut (impl Read + Seek), len: u64) -> Result<Facts, MediaError> {
    // Encoders pad the tag, and the padding is not always counted in it.
    const SEARCH: usize = 64 * 1024;
    let head = read_at(f, 0, 10)?;
    let mut at = 0;
    if head.starts_with(b"ID3") {
        let size = head
            .get(6..10)
            .filter(|size| size.iter().all(|b| b & 0x80 == 0))
            .ok_or(BROKEN_AUDIO)?;
        at = 10 + size.iter().fold(0u64, |all, b| all << 7 | u64::from(*b));
        if head[5] & 0x10 != 0 {
            at += 10;
        }
    }
    let window = read_at(f, at, SEARCH)?;
    let (skip, frame) = (0..window.len())
        .find_map(|i| {
            let frame = mp3_frame(&window[i..])?;
            // One header can be a coincidence. The next one has to follow.
            let next = i + frame.bytes as usize;
            let ends = at + next as u64 >= len;
            (ends || window.get(next..).is_some_and(|b| mp3_frame(b).is_some()))
                .then_some((i, frame))
        })
        .ok_or(BROKEN_AUDIO)?;
    let start = at + skip as u64;
    let tag = window.get(skip + frame.tag_at..).unwrap_or_default();
    let counted = (tag.starts_with(b"Xing") || tag.starts_with(b"Info"))
        .then(|| {
            be32(tag, 4)
                .filter(|flags| flags & 1 != 0)
                .and(be32(tag, 8))
        })
        .flatten();
    let duration_ms = match counted {
        Some(frames) => millis(u64::from(frames) * frame.samples, frame.rate),
        None => millis((len - start.min(len)) * 8, frame.bit_rate),
    };
    Ok(Facts {
        duration_ms,
        ..Kind::Mp3.into()
    })
}

fn wav(f: &mut (impl Read + Seek), len: u64) -> Result<Facts, MediaError> {
    let mut at = 12;
    let mut rate = None;
    for _ in 0..MAX_PARTS {
        let head = read_at(f, at, 24)?;
        let (Some(id), Some(size)) = (head.get(..4), le32(&head, 4)) else {
            break;
        };
        if id == b"fmt " {
            rate = le32(&head, 16).map(u64::from);
        } else if id == b"data" {
            let rate = rate.filter(|rate| *rate > 0).ok_or(BROKEN_AUDIO)?;
            // A recorder that was cut off leaves a size that is too large.
            let bytes = u64::from(size).min(len.saturating_sub(at + 8));
            return Ok(Facts {
                duration_ms: millis(bytes, rate),
                ..Kind::Wav.into()
            });
        }
        at += 8 + u64::from(size) + u64::from(size % 2);
    }
    Err(BROKEN_AUDIO)
}

fn ogg(f: &mut (impl Read + Seek), len: u64) -> Result<Facts, MediaError> {
    const TAIL: u64 = 128 * 1024;
    let mut at = 0;
    let mut rate = None;
    // The first page of every stream comes before any other page.
    for _ in 0..16 {
        let page = read_at(f, at, 27 + 255 + 64)?;
        if !page.starts_with(b"OggS") || page.len() < 28 {
            return Err(BROKEN_AUDIO);
        }
        if page[5] & 2 == 0 {
            break;
        }
        let segments = usize::from(page[26]);
        let sizes = page.get(27..27 + segments).ok_or(BROKEN_AUDIO)?;
        let body = &page[27 + segments..];
        let stream = if body.starts_with(b"\x01vorbis") {
            le32(body, 12).map(u64::from)
        } else if body.starts_with(b"OpusHead") {
            Some(48_000)
        } else if body.starts_with(b"\x7FFLAC") {
            // 20 bits, after the block and frame sizes.
            be32(body, 13 + 4 + 10).map(|b| u64::from(b >> 12))
        } else {
            None
        };
        rate = Some(stream.filter(|rate| *rate > 0).ok_or(OGG_CODEC)?);
        let bytes: u64 = sizes.iter().map(|b| u64::from(*b)).sum();
        at += 27 + segments as u64 + bytes;
    }
    let rate = rate.ok_or(BROKEN_AUDIO)?;
    let start = len.saturating_sub(TAIL);
    let tail = read_at(f, start, TAIL as usize)?;
    let last = tail
        .windows(4)
        .rposition(|w| w == b"OggS")
        .and_then(|at| tail.get(at + 6..at + 14))
        .and_then(|b| Some(u64::from_le_bytes(b.try_into().ok()?)))
        .filter(|granule| *granule != u64::MAX);
    Ok(Facts {
        duration_ms: last.and_then(|samples| millis(samples, rate)),
        ..Kind::Ogg.into()
    })
}

// ------------------------------------------------------------------- mp4

#[derive(Default)]
struct Movie {
    parts: usize,
    ticks: u64,
    per_second: u64,
    audio: bool,
    video: bool,
    size: (u32, u32),
}

fn mp4(f: &mut (impl Read + Seek), len: u64) -> Result<Facts, MediaError> {
    let head = read_at(f, 0, 512)?;
    let size = be32(&head, 0).unwrap_or(0) as usize;
    let brands = head.get(8..size.min(head.len())).ok_or(BROKEN_VIDEO)?;
    // The four bytes after the main brand are its version.
    let brands: Vec<&[u8]> = brands
        .as_chunks::<4>()
        .0
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != 1)
        .map(|(_, brand)| &brand[..])
        .collect();
    let main = brands.first().copied().unwrap_or_default();
    if main == b"qt  " {
        return Err(QUICKTIME);
    }
    if [
        &b"heic"[..],
        b"heix",
        b"hevc",
        b"mif1",
        b"msf1",
        b"avif",
        b"avis",
    ]
    .contains(&main)
    {
        return Err(PHOTO);
    }
    let known = |brand: &&[u8]| {
        matches!(
            *brand,
            b"isom" | b"mp41" | b"mp42" | b"avc1" | b"M4V " | b"M4A " | b"M4B " | b"dash" | b"MSNV"
        ) || brand.starts_with(b"iso")
    };
    if !brands.iter().any(known) {
        return Err(MediaError::Unsupported);
    }
    let mut movie = Movie::default();
    boxes(f, (0, len), &[], &mut movie)?;
    let duration_ms = millis(movie.ticks, movie.per_second);
    if movie.video {
        Ok(Facts {
            kind: Kind::Mp4,
            width: movie.size.0,
            height: movie.size.1,
            duration_ms,
        })
    } else if movie.audio {
        Ok(Facts {
            duration_ms,
            ..Kind::M4a.into()
        })
    } else {
        Err(BROKEN_VIDEO)
    }
}

/// Walk the boxes between two offsets, into the ones that describe tracks.
fn boxes(
    f: &mut (impl Read + Seek),
    (mut at, end): (u64, u64),
    inside: &[[u8; 4]],
    movie: &mut Movie,
) -> Result<(), MediaError> {
    while at + 8 <= end {
        movie.parts += 1;
        if movie.parts > MAX_PARTS {
            return Err(BROKEN_VIDEO);
        }
        let head = read_at(f, at, 16)?;
        let (Some(short), Some(name)) = (be32(&head, 0), head.get(4..8)) else {
            return Err(BROKEN_VIDEO);
        };
        let (skip, size) = match short {
            0 => (8, end - at),
            1 => (16, be64(&head, 8).ok_or(BROKEN_VIDEO)?),
            n => (8, u64::from(n)),
        };
        let next = at.checked_add(size).ok_or(BROKEN_VIDEO)?;
        if size < skip || next > end {
            // The end of the pictures can be missing, what describes them not.
            return if inside.is_empty() && name == b"mdat" && (movie.audio || movie.video) {
                Ok(())
            } else {
                Err(BROKEN_VIDEO)
            };
        }
        let body = (at + skip, next);
        match (name, inside) {
            (b"moov", []) | (b"trak", [_]) | (b"mdia", [_, _]) => {
                let mut deeper = inside.to_vec();
                deeper.push([name[0], name[1], name[2], name[3]]);
                boxes(f, body, &deeper, movie)?;
            }
            (b"mvhd", [_]) => {
                let b = read_at(f, body.0, 32)?;
                let found = if b.first() == Some(&1) {
                    be32(&b, 20).zip(be64(&b, 24))
                } else {
                    be32(&b, 12).zip(be32(&b, 16).map(u64::from))
                };
                let (scale, ticks) = found.ok_or(BROKEN_VIDEO)?;
                movie.per_second = u64::from(scale);
                let unknown = ticks == u64::MAX || ticks == u64::from(u32::MAX);
                movie.ticks = if unknown { 0 } else { ticks };
            }
            (b"tkhd", [_, _]) => {
                let b = read_at(f, body.0, 96)?;
                let end = if b.first() == Some(&1) { 96 } else { 84 };
                // Turned by a quarter: the player swaps the sides.
                let turned = be32(&b, end - 44) == Some(0) && be32(&b, end - 28) == Some(0);
                let side = |at| be32(&b, at).map_or(0, |fixed| fixed >> 16);
                let (w, h) = (side(end - 8), side(end - 4));
                if w > 0 && h > 0 {
                    movie.size = if turned { (h, w) } else { (w, h) };
                }
            }
            (b"hdlr", [_, _, _]) => match read_at(f, body.0, 12)?.get(8..12) {
                Some(b"vide") => movie.video = true,
                Some(b"soun") => movie.audio = true,
                _ => {}
            },
            _ => {}
        }
        at = next;
    }
    Ok(())
}

// ------------------------------------------------------------------ webm

/// The length of a variable-size number and its value, marker included or not.
fn vint(b: &[u8], keep_marker: bool) -> Option<(u64, u64)> {
    let first = *b.first()?;
    let n = first.leading_zeros() as usize + 1;
    if n > 8 {
        return None;
    }
    let mut value = u64::from(first);
    if !keep_marker {
        value &= (1u64 << (8 - n)) - 1;
    }
    for byte in b.get(1..n)? {
        value = value << 8 | u64::from(*byte);
    }
    Some((n as u64, value))
}

struct Element {
    id: u64,
    from: u64,
    to: u64,
}

/// The element at `at`. One of unknown size, as in a live recording, reaches
/// to the end of its parent.
fn element(f: &mut (impl Read + Seek), at: u64, end: u64) -> Result<Element, MediaError> {
    let head = read_at(f, at, 12)?;
    let (a, id) = vint(&head, true).ok_or(BROKEN_VIDEO)?;
    let (b, size) = vint(&head[a as usize..], false).ok_or(BROKEN_VIDEO)?;
    let from = at + a + b;
    let unknown = size == (1u64 << (7 * b)) - 1;
    let to = if unknown {
        end
    } else {
        from.checked_add(size).ok_or(BROKEN_VIDEO)?
    };
    Ok(Element { id, from, to })
}

fn number(f: &mut (impl Read + Seek), e: &Element) -> Result<u64, MediaError> {
    let bytes = read_at(f, e.from, (e.to - e.from).min(8) as usize)?;
    Ok(bytes.iter().fold(0, |all, b| all << 8 | u64::from(*b)))
}

fn webm(f: &mut (impl Read + Seek), len: u64) -> Result<Facts, MediaError> {
    const EBML: u64 = 0x1A45_DFA3;
    const DOC_TYPE: u64 = 0x4282;
    const SEGMENT: u64 = 0x1853_8067;
    const CLUSTER: u64 = 0x1F43_B675;
    const INFO: u64 = 0x1549_A966;
    const TICK: u64 = 0x2A_D7B1;
    const DURATION: u64 = 0x4489;
    const TRACKS: u64 = 0x1654_AE6B;
    const TRACK: u64 = 0xAE;
    const TRACK_TYPE: u64 = 0x83;
    const VIDEO: u64 = 0xE0;
    const WIDTH: u64 = 0xB0;
    const HEIGHT: u64 = 0xBA;

    let head = element(f, 0, len)?;
    let mut doc_type = Vec::new();
    let mut at = head.from;
    while head.id == EBML && at < head.to.min(4096) {
        let e = element(f, at, head.to)?;
        if e.id == DOC_TYPE {
            doc_type = read_at(f, e.from, (e.to - e.from).min(16) as usize)?;
        }
        at = e.to;
    }
    match doc_type.trim_ascii_end() {
        b"webm" => {}
        b"matroska" => return Err(MATROSKA),
        _ => return Err(BROKEN_VIDEO),
    }
    let mut facts = Facts::from(Kind::Webm);
    let (mut video, mut tick, mut duration) = (false, 1_000_000u64, None);
    // Offsets still to visit and where each list of elements ends.
    let segment = element(f, head.to, len)?;
    if segment.id != SEGMENT {
        return Err(BROKEN_VIDEO);
    }
    let mut open = vec![(segment.from, segment.to.min(len))];
    let mut parts = 0;
    while let Some((at, end)) = open.pop() {
        if at >= end {
            continue;
        }
        parts += 1;
        if parts > MAX_PARTS {
            return Err(BROKEN_VIDEO);
        }
        let e = element(f, at, end)?;
        if e.id == CLUSTER {
            break;
        }
        if e.to > end {
            return Err(BROKEN_VIDEO);
        }
        open.push((e.to, end));
        match e.id {
            INFO | TRACKS | TRACK | VIDEO => open.push((e.from, e.to)),
            TICK => tick = number(f, &e)?,
            DURATION => {
                let bits = number(f, &e)?;
                duration = Some(match e.to - e.from {
                    4 => f64::from(f32::from_bits(bits as u32)),
                    _ => f64::from_bits(bits),
                });
            }
            TRACK_TYPE => video |= number(f, &e)? == 1,
            WIDTH => facts.width = u32::try_from(number(f, &e)?).unwrap_or(0),
            HEIGHT => facts.height = u32::try_from(number(f, &e)?).unwrap_or(0),
            _ => {}
        }
    }
    if !video {
        return Err(MediaError::Invalid("the WebM file has no video in it"));
    }
    facts.duration_ms = duration
        .map(|ticks| ticks * tick as f64 / 1e6)
        .filter(|ms| *ms >= 1.0 && *ms < 1e12)
        .map(|ms| ms as u64);
    Ok(facts)
}

#[cfg(test)]
pub(crate) mod samples;
#[cfg(test)]
mod tests;
