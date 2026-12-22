//! One byte range per request (RFC 9110 section 14), for media and fonts.

use axum::body::Body;
use axum::http::header::{self, HeaderMap, HeaderValue};
use axum::http::StatusCode;
use std::io::SeekFrom;
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio_util::io::ReaderStream;

/// The part of a file to send.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Span {
    Whole,
    /// First and last byte, both included.
    Part(u64, u64),
    Unsatisfiable,
}

impl Span {
    pub(crate) fn status(self) -> StatusCode {
        match self {
            Self::Whole => StatusCode::OK,
            Self::Part(..) => StatusCode::PARTIAL_CONTENT,
            Self::Unsatisfiable => StatusCode::RANGE_NOT_SATISFIABLE,
        }
    }

    fn len(self, whole: u64) -> u64 {
        match self {
            Self::Whole => whole,
            Self::Part(first, last) => last - first + 1,
            Self::Unsatisfiable => 0,
        }
    }

    /// `Accept-Ranges`, `Content-Length` and `Content-Range`.
    pub(crate) fn write_headers(self, whole: u64, headers: &mut HeaderMap) {
        headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
        headers.insert(header::CONTENT_LENGTH, self.len(whole).into());
        let range = match self {
            Self::Whole => return,
            Self::Part(first, last) => format!("bytes {first}-{last}/{whole}"),
            Self::Unsatisfiable => format!("bytes */{whole}"),
        };
        if let Ok(value) = HeaderValue::from_str(&range) {
            headers.insert(header::CONTENT_RANGE, value);
        }
    }

    pub(crate) async fn body(self, mut file: tokio::fs::File, whole: u64) -> std::io::Result<Body> {
        if let Self::Part(first, _) = self {
            file.seek(SeekFrom::Start(first)).await?;
        }
        Ok(Body::from_stream(ReaderStream::new(
            file.take(self.len(whole)),
        )))
    }
}

/// The range a `GET` asks for. Anything malformed, more than one range, or an
/// `If-Range` for another version means the whole file.
pub(crate) fn requested(headers: &HeaderMap, etag: &str, whole: u64) -> Span {
    let text = |name| {
        headers
            .get(name)
            .and_then(|v: &HeaderValue| v.to_str().ok())
    };
    if headers.contains_key(header::IF_RANGE) && text(header::IF_RANGE) != Some(etag) {
        return Span::Whole;
    }
    text(header::RANGE)
        .and_then(|value| parse(value, whole))
        .unwrap_or(Span::Whole)
}

fn parse(value: &str, whole: u64) -> Option<Span> {
    let (first, last) = value.strip_prefix("bytes=")?.trim().split_once('-')?;
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if !digits(first) || !digits(last) {
        return None;
    }
    if first.is_empty() {
        let tail: u64 = last.parse().ok()?;
        return Some(if tail == 0 || whole == 0 {
            Span::Unsatisfiable
        } else {
            Span::Part(whole.saturating_sub(tail), whole - 1)
        });
    }
    let first: u64 = first.parse().ok()?;
    let last = if last.is_empty() {
        u64::MAX
    } else {
        last.parse().ok()?
    };
    if last < first {
        return None;
    }
    Some(if first >= whole {
        Span::Unsatisfiable
    } else {
        Span::Part(first, last.min(whole - 1))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(range: &str, if_range: Option<&str>) -> Span {
        let mut h = HeaderMap::new();
        h.insert(header::RANGE, HeaderValue::from_str(range).unwrap());
        if let Some(tag) = if_range {
            h.insert(header::IF_RANGE, HeaderValue::from_str(tag).unwrap());
        }
        requested(&h, "\"v1\"", 1000)
    }

    #[test]
    fn single_ranges_are_cut_to_the_file() {
        assert_eq!(ask("bytes=0-99", None), Span::Part(0, 99));
        assert_eq!(ask("bytes=900-", None), Span::Part(900, 999));
        assert_eq!(ask("bytes=990-5000", None), Span::Part(990, 999));
        assert_eq!(ask("bytes=-10", None), Span::Part(990, 999));
        assert_eq!(ask("bytes=-5000", None), Span::Part(0, 999));
        assert_eq!(ask("bytes=1000-", None), Span::Unsatisfiable);
        assert_eq!(ask("bytes=-0", None), Span::Unsatisfiable);
    }

    #[test]
    fn anything_else_gets_the_whole_file() {
        for odd in [
            "bytes=0-1,5-9",
            "bytes=9-1",
            "bytes=a-b",
            "bytes=",
            "items=0-1",
            "bytes=+1-2",
        ] {
            assert_eq!(ask(odd, None), Span::Whole, "{odd}");
        }
        assert_eq!(requested(&HeaderMap::new(), "\"v1\"", 1000), Span::Whole);
        assert_eq!(ask("bytes=0-9", Some("\"v1\"")), Span::Part(0, 9));
        assert_eq!(ask("bytes=0-9", Some("\"v0\"")), Span::Whole);
        assert_eq!(ask("bytes=0-9", Some("W/\"v1\"")), Span::Whole);
    }
}
