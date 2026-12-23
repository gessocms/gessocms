//! What a file is, from its bytes. The client's `Content-Type` is never
//! consulted, and the name only tells plain text formats apart.
//!
//! [`family`] judges the first bytes, so a refused upload stops early and the
//! right size limit applies while the rest streams in. Only `inspect` settles
//! the type of anything that is not an image.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Jpeg,
    Png,
    Webp,
    Gif,
    Svg,
    Pdf,
    Txt,
    Csv,
    Docx,
    Xlsx,
    Pptx,
    Odt,
    Ods,
    Vtt,
    Mp3,
    M4a,
    Ogg,
    Wav,
    Mp4,
    Webm,
}

/// The filter a file shows under, and the size limit it gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Group {
    Image,
    Video,
    Audio,
    Document,
}

impl Group {
    pub const ALL: [Group; 4] = [Group::Image, Group::Video, Group::Audio, Group::Document];

    /// As the database and the API spell it.
    pub const fn as_str(self) -> &'static str {
        match self {
            Group::Image => "image",
            Group::Video => "video",
            Group::Audio => "audio",
            Group::Document => "document",
        }
    }

    pub fn parse(name: &str) -> Option<Group> {
        Group::ALL.into_iter().find(|group| group.as_str() == name)
    }
}

impl Kind {
    pub const ALL: [Kind; 20] = [
        Kind::Jpeg,
        Kind::Png,
        Kind::Webp,
        Kind::Gif,
        Kind::Svg,
        Kind::Pdf,
        Kind::Txt,
        Kind::Csv,
        Kind::Docx,
        Kind::Xlsx,
        Kind::Pptx,
        Kind::Odt,
        Kind::Ods,
        Kind::Vtt,
        Kind::Mp3,
        Kind::M4a,
        Kind::Ogg,
        Kind::Wav,
        Kind::Mp4,
        Kind::Webm,
    ];

    pub const fn mime(self) -> &'static str {
        match self {
            Kind::Jpeg => "image/jpeg",
            Kind::Png => "image/png",
            Kind::Webp => "image/webp",
            Kind::Gif => "image/gif",
            Kind::Svg => "image/svg+xml",
            Kind::Pdf => "application/pdf",
            Kind::Txt => "text/plain",
            Kind::Csv => "text/csv",
            Kind::Docx => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            Kind::Xlsx => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            Kind::Pptx => {
                "application/vnd.openxmlformats-officedocument.presentationml.presentation"
            }
            Kind::Odt => "application/vnd.oasis.opendocument.text",
            Kind::Ods => "application/vnd.oasis.opendocument.spreadsheet",
            Kind::Vtt => "text/vtt",
            Kind::Mp3 => "audio/mpeg",
            Kind::M4a => "audio/mp4",
            Kind::Ogg => "audio/ogg",
            Kind::Wav => "audio/wav",
            Kind::Mp4 => "video/mp4",
            Kind::Webm => "video/webm",
        }
    }

    pub const fn ext(self) -> &'static str {
        match self {
            Kind::Jpeg => "jpg",
            Kind::Png => "png",
            Kind::Webp => "webp",
            Kind::Gif => "gif",
            Kind::Svg => "svg",
            Kind::Pdf => "pdf",
            Kind::Txt => "txt",
            Kind::Csv => "csv",
            Kind::Docx => "docx",
            Kind::Xlsx => "xlsx",
            Kind::Pptx => "pptx",
            Kind::Odt => "odt",
            Kind::Ods => "ods",
            Kind::Vtt => "vtt",
            Kind::Mp3 => "mp3",
            Kind::M4a => "m4a",
            Kind::Ogg => "ogg",
            Kind::Wav => "wav",
            Kind::Mp4 => "mp4",
            Kind::Webm => "webm",
        }
    }

    pub fn from_ext(ext: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|kind| kind.ext() == ext)
    }

    pub const fn group(self) -> Group {
        match self {
            Kind::Jpeg | Kind::Png | Kind::Webp | Kind::Gif | Kind::Svg => Group::Image,
            Kind::Mp4 | Kind::Webm => Group::Video,
            Kind::Mp3 | Kind::M4a | Kind::Ogg | Kind::Wav => Group::Audio,
            Kind::Pdf
            | Kind::Txt
            | Kind::Csv
            | Kind::Docx
            | Kind::Xlsx
            | Kind::Pptx
            | Kind::Odt
            | Kind::Ods
            | Kind::Vtt => Group::Document,
        }
    }

    pub const fn is_raster(self) -> bool {
        matches!(self, Kind::Jpeg | Kind::Png | Kind::Webp | Kind::Gif)
    }

    /// Browsers show it. Anything else is only ever sent as a download, and
    /// so is an SVG that is opened by itself.
    pub const fn opens_in_browser(self) -> bool {
        match self {
            Kind::Pdf => true,
            Kind::Svg => false,
            _ => !matches!(self.group(), Group::Document),
        }
    }

    /// `name` with the extension of what the file really is.
    pub fn file_name(self, name: &str) -> String {
        let (stem, ext) = match name.rsplit_once('.') {
            Some((stem, ext)) if !stem.is_empty() => (stem, ext.to_ascii_lowercase()),
            _ => (name, String::new()),
        };
        if ext == self.ext() || (self == Kind::Jpeg && ext == "jpeg") {
            return name.to_owned();
        }
        let short =
            !ext.is_empty() && ext.len() <= 5 && ext.bytes().all(|b| b.is_ascii_alphanumeric());
        format!("{}.{}", if short { stem } else { name }, self.ext())
    }
}

/// Bytes needed before a verdict on a prefix is final.
pub const SNIFF_LEN: usize = 512;

/// What the first bytes of a file leave possible.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    Image(Kind),
    Pdf,
    /// Office documents are zip archives.
    Zip,
    Text,
    Mp3,
    Wav,
    Ogg,
    Webm,
    /// MP4 and M4A.
    Mp4,
}

impl Family {
    /// The most generous group a member can be in.
    pub const fn group(self) -> Group {
        match self {
            Family::Image(_) => Group::Image,
            Family::Pdf | Family::Zip | Family::Text => Group::Document,
            Family::Mp3 | Family::Wav | Family::Ogg => Group::Audio,
            Family::Webm | Family::Mp4 => Group::Video,
        }
    }
}

/// The image type named by the leading bytes, if it is one we accept.
pub fn sniff(head: &[u8]) -> Option<Kind> {
    match family(head)? {
        Family::Image(kind) => Some(kind),
        _ => None,
    }
}

/// SVG is text, so this only checks that the file *opens* like an SVG
/// document; the sanitizer is the authority on whether it really is one
/// (HTML, a `<!DOCTYPE>`, a foreign root element are all rejected there).
/// Any other text that opens with markup is refused, whatever its name.
pub fn family(head: &[u8]) -> Option<Family> {
    if head.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some(Family::Image(Kind::Jpeg));
    }
    if head.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Some(Family::Image(Kind::Png));
    }
    if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") {
        return Some(Family::Image(Kind::Gif));
    }
    if head.len() >= 12 && &head[..4] == b"RIFF" {
        return match &head[8..12] {
            b"WEBP" => Some(Family::Image(Kind::Webp)),
            b"WAVE" => Some(Family::Wav),
            _ => None,
        };
    }
    if head.starts_with(b"%PDF-") {
        return Some(Family::Pdf);
    }
    if head.starts_with(b"PK\x03\x04") {
        return Some(Family::Zip);
    }
    if head.starts_with(b"OggS") {
        return Some(Family::Ogg);
    }
    if head.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        return Some(Family::Webm);
    }
    if head.len() >= 8 && &head[4..8] == b"ftyp" {
        return Some(Family::Mp4);
    }
    if head.starts_with(b"ID3") || super::inspect::mp3_frame(head).is_some() {
        return Some(Family::Mp3);
    }
    if head.starts_with(&[0xFF, 0xFE]) || head.starts_with(&[0xFE, 0xFF]) {
        return Some(Family::Text);
    }
    let text = head.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(head);
    let start = text.iter().position(|b| !b.is_ascii_whitespace())?;
    let rest = &text[start..];
    if rest.starts_with(b"<svg") || rest.starts_with(b"<?xml") || rest.starts_with(b"<!--") {
        return Some(Family::Image(Kind::Svg));
    }
    (!super::inspect::opens_with_markup(rest) && text.iter().all(|b| super::inspect::is_text(*b)))
        .then_some(Family::Text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_each_allowed_type() {
        assert_eq!(sniff(&[0xFF, 0xD8, 0xFF, 0xE0, 0, 0x10]), Some(Kind::Jpeg));
        assert_eq!(
            sniff(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0]),
            Some(Kind::Png)
        );
        assert_eq!(sniff(b"GIF89a\x01\x00"), Some(Kind::Gif));
        assert_eq!(sniff(b"GIF87a\x01\x00"), Some(Kind::Gif));
        assert_eq!(sniff(b"RIFF\x24\0\0\0WEBPVP8 "), Some(Kind::Webp));
        assert_eq!(sniff(b"<svg xmlns='x'/>"), Some(Kind::Svg));
        assert_eq!(
            sniff(b"\xEF\xBB\xBF  \n<?xml version='1.0'?><svg/>"),
            Some(Kind::Svg)
        );
        for (head, wanted) in [
            (&b"%PDF-1.7\n"[..], Family::Pdf),
            (b"PK\x03\x04\x14\0", Family::Zip),
            (b"RIFF\x24\0\0\0WAVEfmt ", Family::Wav),
            (b"OggS\0\x02", Family::Ogg),
            (b"\x1A\x45\xDF\xA3\x9F", Family::Webm),
            (b"\0\0\0\x18ftypisom", Family::Mp4),
            (b"ID3\x04\0\0\0\0\0\x10", Family::Mp3),
            (b"\xFF\xFB\x90\x00", Family::Mp3),
            (b"name,price\nTea,4\n", Family::Text),
            (b"WEBVTT\n\n", Family::Text),
            (b"caf\xE9 in an old encoding", Family::Text),
            (b"\xFF\xFEh\0i\0", Family::Text),
        ] {
            assert_eq!(family(head), Some(wanted), "{head:?}");
        }
    }

    #[test]
    fn rejects_disguised_and_unknown_content() {
        // HTML renamed .png: the extension is never looked at.
        for head in [
            &b"<!DOCTYPE html><html><script>alert(1)</script>"[..],
            b"<html><body>x</body></html>",
            b"<script>alert(1)</script>",
            b"\xEF\xBB\xBF \n<html>",
            b"</p><script>alert(1)</script>",
            b"",
            b"   \n\t",
            b"MZ\x90\x00",
            b"\x7fELF\x02\x01",
            b"RIFF\0\0\0\0AVI LIST",
            b"RIFF\0\0",
            b"\x00<svg/>",
        ] {
            assert_eq!(family(head), None, "{head:?}");
        }
        assert_eq!(sniff(b"%PDF-1.7"), None, "not an image");
        assert_eq!(sniff(b"GIF90a"), None);
        assert_eq!(sniff(b"x<svg/>"), None);
    }

    #[test]
    fn polyglots_are_judged_by_their_first_bytes() {
        // GIF header followed by script: sniffed as GIF, which is then fully
        // decoded and re-encoded, so the script never survives.
        assert_eq!(sniff(b"GIF89a/*<script>*/"), Some(Kind::Gif));
    }

    #[test]
    fn extensions_round_trip_and_only_allowed_ones_parse() {
        for k in Kind::ALL {
            assert_eq!(Kind::from_ext(k.ext()), Some(k));
        }
        for bad in [
            "jpeg", "html", "php", "", "PNG", "svgz", "xml", "js", "xhtml", "docm", "mov",
        ] {
            assert_eq!(Kind::from_ext(bad), None);
        }
    }

    #[test]
    fn a_download_is_named_after_what_the_file_is() {
        for (kind, name, wanted) in [
            (Kind::Pdf, "Annual report.pdf", "Annual report.pdf"),
            (Kind::Pdf, "REPORT.PDF", "REPORT.PDF"),
            (Kind::Docx, "report.pdf", "report.docx"),
            (Kind::Txt, "notes", "notes.txt"),
            (Kind::Txt, "Version 2.0 final", "Version 2.0 final.txt"),
            (Kind::Csv, ".csv", ".csv.csv"),
            (Kind::Jpeg, "photo.jpeg", "photo.jpeg"),
        ] {
            assert_eq!(kind.file_name(name), wanted);
        }
    }
}
