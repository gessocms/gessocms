//! Content-type sniffing from magic bytes. The filename and the client's
//! `Content-Type` are never consulted.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Jpeg,
    Png,
    Webp,
    Gif,
    Svg,
}

impl Kind {
    pub const fn mime(self) -> &'static str {
        match self {
            Kind::Jpeg => "image/jpeg",
            Kind::Png => "image/png",
            Kind::Webp => "image/webp",
            Kind::Gif => "image/gif",
            Kind::Svg => "image/svg+xml",
        }
    }

    pub const fn ext(self) -> &'static str {
        match self {
            Kind::Jpeg => "jpg",
            Kind::Png => "png",
            Kind::Webp => "webp",
            Kind::Gif => "gif",
            Kind::Svg => "svg",
        }
    }

    pub fn from_ext(ext: &str) -> Option<Kind> {
        Some(match ext {
            "jpg" => Kind::Jpeg,
            "png" => Kind::Png,
            "webp" => Kind::Webp,
            "gif" => Kind::Gif,
            "svg" => Kind::Svg,
            _ => return None,
        })
    }

    pub const fn is_raster(self) -> bool {
        !matches!(self, Kind::Svg)
    }
}

/// Bytes needed before a verdict on a prefix is final.
pub const SNIFF_LEN: usize = 512;

/// The type named by the leading bytes, if it is one we accept.
///
/// SVG is text, so this only checks that the file *opens* like an SVG
/// document; the sanitizer is the authority on whether it really is one
/// (HTML, a `<!DOCTYPE>`, a foreign root element are all rejected there).
pub fn sniff(head: &[u8]) -> Option<Kind> {
    if head.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some(Kind::Jpeg);
    }
    if head.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Some(Kind::Png);
    }
    if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") {
        return Some(Kind::Gif);
    }
    if head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        return Some(Kind::Webp);
    }
    let text = head.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(head);
    let start = text.iter().position(|b| !b.is_ascii_whitespace())?;
    let text = &text[start..];
    if text.starts_with(b"<svg") || text.starts_with(b"<?xml") || text.starts_with(b"<!--") {
        return Some(Kind::Svg);
    }
    None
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
    }

    #[test]
    fn rejects_disguised_and_unknown_content() {
        // HTML renamed .png: the extension is never looked at.
        assert_eq!(
            sniff(b"<!DOCTYPE html><html><script>alert(1)</script>"),
            None
        );
        assert_eq!(sniff(b"<html><body>x</body></html>"), None);
        assert_eq!(sniff(b"<script>alert(1)</script>"), None);
        assert_eq!(sniff(b""), None);
        assert_eq!(sniff(b"   \n\t"), None);
        assert_eq!(sniff(b"MZ\x90\x00"), None);
        assert_eq!(sniff(b"%PDF-1.7"), None);
        assert_eq!(sniff(b"RIFF\0\0\0\0WAVE"), None, "RIFF but not WebP");
        assert_eq!(sniff(b"RIFF\0\0"), None, "truncated RIFF header");
        assert_eq!(sniff(b"GIF90a"), None);
    }

    #[test]
    fn polyglots_are_judged_by_their_first_bytes() {
        // GIF header followed by script: sniffed as GIF, which is then fully
        // decoded and re-encoded, so the script never survives.
        assert_eq!(sniff(b"GIF89a/*<script>*/"), Some(Kind::Gif));
        // Markup hidden behind a non-image prefix is not an image at all.
        assert_eq!(sniff(b"\x00<svg/>"), None);
        assert_eq!(sniff(b"x<svg/>"), None);
    }

    #[test]
    fn extensions_round_trip_and_only_allowed_ones_parse() {
        for k in [Kind::Jpeg, Kind::Png, Kind::Webp, Kind::Gif, Kind::Svg] {
            assert_eq!(Kind::from_ext(k.ext()), Some(k));
        }
        for bad in ["jpeg", "html", "php", "", "PNG", "svgz"] {
            assert_eq!(Kind::from_ext(bad), None);
        }
    }
}
