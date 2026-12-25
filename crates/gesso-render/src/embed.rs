//! Allowlisted, privacy-friendly embeds. The published iframe `src` is always
//! constructed here from a parsed id or path — never the raw user URL.

use crate::sanitize::sanitize_url;
use crate::sanitize::UrlKind;

/// Providers whose URLs may become a published iframe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmbedProvider {
    YouTube,
    Vimeo,
    GoogleMaps,
    Calendly,
}

impl EmbedProvider {
    pub const ALL: [Self; 4] = [Self::YouTube, Self::Vimeo, Self::GoogleMaps, Self::Calendly];

    /// `frame-src` sources that cover every `src` [`parse_embed`] can build.
    pub fn frame_sources(self) -> &'static [&'static str] {
        match self {
            Self::YouTube => &["https://www.youtube-nocookie.com"],
            Self::Vimeo => &["https://player.vimeo.com"],
            // A CSP path without a trailing slash matches only that exact path.
            Self::GoogleMaps => &[
                "https://www.google.com/maps",
                "https://www.google.com/maps/",
            ],
            Self::Calendly => &["https://calendly.com"],
        }
    }

    /// Referrer policy for the iframe. The video players check which site
    /// embeds them and refuse to play without an origin; the others do not.
    pub fn referrer_policy(self) -> &'static str {
        match self {
            Self::YouTube | Self::Vimeo => "strict-origin-when-cross-origin",
            Self::GoogleMaps | Self::Calendly => "no-referrer",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::YouTube => "youtube",
            Self::Vimeo => "vimeo",
            Self::GoogleMaps => "maps",
            Self::Calendly => "calendly",
        }
    }

    /// What the other site is called.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::YouTube => "YouTube",
            Self::Vimeo => "Vimeo",
            Self::GoogleMaps => "Google Maps",
            Self::Calendly => "Calendly",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::YouTube => "YouTube video",
            Self::Vimeo => "Vimeo video",
            Self::GoogleMaps => "Google Map",
            Self::Calendly => "Calendly scheduler",
        }
    }
}

/// A URL that is safe to emit as an iframe `src`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SafeEmbed {
    pub provider: EmbedProvider,
    pub src: String,
}

/// Parse a user-supplied watch/share URL into a privacy-friendly embed `src`.
///
/// Rejects anything that is not an allowlisted host and a well-formed id.
pub fn parse_embed(raw: &str) -> Option<SafeEmbed> {
    let href = sanitize_url(raw.trim(), UrlKind::Link)?;
    // Reject path traversal before the URL crate normalizes `..` away.
    let path = href.split(['?', '#']).next().unwrap_or("");
    if path.contains("..") {
        return None;
    }
    let url = url::Url::parse(&href).ok()?;
    if url.scheme() != "https" {
        return None;
    }
    let host = url.host_str()?.trim_start_matches("www.");
    match host {
        "youtube.com" | "youtube-nocookie.com" | "m.youtube.com" | "youtu.be" => {
            youtube(&url, host)
        }
        "vimeo.com" | "player.vimeo.com" => vimeo(&url, host),
        "google.com" | "maps.google.com" | "google.co.uk" | "google.de" => maps(&url, host),
        "calendly.com" => calendly(&url),
        _ => None,
    }
}

fn youtube(url: &url::Url, host: &str) -> Option<SafeEmbed> {
    let id = if host == "youtu.be" {
        let seg = url.path_segments()?.next()?;
        youtube_id(seg)
    } else {
        let mut segs = url.path_segments()?;
        match segs.next()? {
            "watch" => url
                .query_pairs()
                .find(|(k, _)| k == "v")
                .map(|(_, v)| v.into_owned())
                .as_deref()
                .and_then(youtube_id),
            "embed" | "shorts" | "live" | "v" => youtube_id(segs.next()?),
            _ => None,
        }
    }?;
    Some(SafeEmbed {
        provider: EmbedProvider::YouTube,
        src: format!("https://www.youtube-nocookie.com/embed/{id}"),
    })
}

fn youtube_id(s: &str) -> Option<String> {
    let s = s.trim();
    if (8..=16).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        Some(s.to_owned())
    } else {
        None
    }
}

fn vimeo(url: &url::Url, host: &str) -> Option<SafeEmbed> {
    let mut segs = url.path_segments()?.filter(|s| !s.is_empty());
    let id = if host == "player.vimeo.com" {
        if segs.next()? != "video" {
            return None;
        }
        segs.next()?
    } else {
        segs.next()?
    };
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) || id.len() > 12 {
        return None;
    }
    Some(SafeEmbed {
        provider: EmbedProvider::Vimeo,
        src: format!("https://player.vimeo.com/video/{id}?dnt=1"),
    })
}

fn maps(url: &url::Url, host: &str) -> Option<SafeEmbed> {
    let path = url.path();
    if host == "maps.google.com" {
        if url
            .query_pairs()
            .any(|(k, v)| k == "output" && v == "embed")
        {
            let q = url
                .query_pairs()
                .find(|(k, _)| k == "q")
                .map(|(_, v)| v.into_owned())?;
            if !maps_query_ok(&q) {
                return None;
            }
            let encoded = urlencoding_query(&q);
            return Some(SafeEmbed {
                provider: EmbedProvider::GoogleMaps,
                src: format!("https://www.google.com/maps?q={encoded}&output=embed"),
            });
        }
        return None;
    }
    if path == "/maps/embed" || path.starts_with("/maps/embed/") {
        let pb = url
            .query_pairs()
            .find(|(k, _)| k == "pb")
            .map(|(_, v)| v.into_owned())?;
        if pb.is_empty() || pb.len() > 2048 || !pb.chars().all(maps_pb_char) {
            return None;
        }
        return Some(SafeEmbed {
            provider: EmbedProvider::GoogleMaps,
            src: format!("https://www.google.com/maps/embed?pb={pb}"),
        });
    }
    None
}

fn maps_pb_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '!' | '.' | '-' | '_' | '*' | '(' | ')' | '~')
}

fn maps_query_ok(q: &str) -> bool {
    !q.is_empty()
        && q.chars().count() <= 200
        && q.chars()
            .all(|c| c.is_alphanumeric() || " ,.-_+'’&/#()".contains(c))
}

fn urlencoding_query(q: &str) -> String {
    let mut out = String::new();
    for b in q.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => write_hex(&mut out, b),
        }
    }
    out
}

fn write_hex(out: &mut String, b: u8) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    out.push('%');
    out.push(HEX[(b >> 4) as usize] as char);
    out.push(HEX[(b & 0xf) as usize] as char);
}

fn calendly(url: &url::Url) -> Option<SafeEmbed> {
    let segs: Vec<&str> = url
        .path_segments()?
        .filter(|s| !s.is_empty())
        .take(3)
        .collect();
    if segs.is_empty() || segs.len() > 2 {
        return None;
    }
    if !segs.iter().all(|s| calendly_seg(s)) {
        return None;
    }
    let path = segs.join("/");
    Some(SafeEmbed {
        provider: EmbedProvider::Calendly,
        src: format!("https://calendly.com/{path}?hide_gdpr_banner=1"),
    })
}

fn calendly_seg(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Default accessible title when the node has none.
/// The street and town that a map shows, when its address was made from them.
pub fn map_place(raw: &str) -> Option<String> {
    let url = url::Url::parse(raw.trim()).ok()?;
    if parse_embed(raw)?.provider != EmbedProvider::GoogleMaps {
        return None;
    }
    let mut asked = url.query_pairs();
    asked.find_map(|(key, value)| (key == "q").then(|| value.into_owned()))
}

pub fn default_title(provider: EmbedProvider) -> &'static str {
    provider.title()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn youtube_watch_and_share_become_nocookie() {
        let a = parse_embed("https://www.youtube.com/watch?v=dQw4w9WgXcQ").unwrap();
        assert_eq!(a.provider, EmbedProvider::YouTube);
        assert_eq!(a.src, "https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ");
        let b = parse_embed("https://youtu.be/dQw4w9WgXcQ").unwrap();
        assert_eq!(b.src, a.src);
        let c = parse_embed("https://www.youtube.com/embed/dQw4w9WgXcQ").unwrap();
        assert_eq!(c.src, a.src);
    }

    #[test]
    fn vimeo_gets_dnt() {
        let a = parse_embed("https://vimeo.com/123456789").unwrap();
        assert_eq!(a.src, "https://player.vimeo.com/video/123456789?dnt=1");
        let b = parse_embed("https://player.vimeo.com/video/123456789").unwrap();
        assert_eq!(b.src, a.src);
    }

    #[test]
    fn maps_embed_pb_is_kept() {
        let a = parse_embed("https://www.google.com/maps/embed?pb=!1m18!1m12ok").unwrap();
        assert_eq!(a.provider, EmbedProvider::GoogleMaps);
        assert!(a.src.starts_with("https://www.google.com/maps/embed?pb="));
    }

    /// People write the address of their shop, not only in English.
    #[test]
    fn a_map_can_show_an_address() {
        let of = |q: &str| {
            let url = url::form_urlencoded::byte_serialize(q.as_bytes()).collect::<String>();
            parse_embed(&format!(
                "https://maps.google.com/maps?q={url}&output=embed"
            ))
        };
        assert_eq!(
            of("Gartenstraße 12, Köln").unwrap().src,
            "https://www.google.com/maps?q=Gartenstra%C3%9Fe+12%2C+K%C3%B6ln&output=embed"
        );
        assert!(of("Rosa’s Flowers & Co, 12/4 High Street").is_some());
        for bad in ["", "<script>", "a\"b", &"x".repeat(201)] {
            assert!(of(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn calendly_path_is_rewritten() {
        let a = parse_embed("https://calendly.com/studio-maya/intro").unwrap();
        assert_eq!(
            a.src,
            "https://calendly.com/studio-maya/intro?hide_gdpr_banner=1"
        );
    }

    #[test]
    fn arbitrary_hosts_and_schemes_are_rejected() {
        assert!(parse_embed("https://evil.test/embed/x").is_none());
        assert!(parse_embed("javascript:alert(1)").is_none());
        assert!(parse_embed("http://youtube.com/watch?v=dQw4w9WgXcQ").is_none());
        assert!(parse_embed("https://youtube.com/watch?v=../etc").is_none());
        assert!(parse_embed("https://calendly.com/../admin").is_none());
    }
}
