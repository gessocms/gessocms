//! Content codings: what a client accepts, and compressing public API replies.

use axum::body::{to_bytes, Body, Bytes};
use axum::extract::Request;
use axum::http::header::{self, HeaderMap, HeaderValue};
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use std::cell::Cell;
use std::io::Write;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Coding {
    Br,
    Gzip,
}

impl Coding {
    /// Best first.
    pub(crate) const ALL: [Self; 2] = [Self::Br, Self::Gzip];

    pub(crate) fn token(self) -> &'static str {
        match self {
            Self::Br => "br",
            Self::Gzip => "gzip",
        }
    }

    /// Extension of a precompressed copy next to its file.
    pub(crate) fn suffix(self) -> &'static str {
        match self {
            Self::Br => "br",
            Self::Gzip => "gz",
        }
    }
}

/// How much the client wants `coding`, 0 when it does not take it.
fn weight(headers: &HeaderMap, coding: Coding) -> f32 {
    let mut any = None;
    for value in headers.get_all(header::ACCEPT_ENCODING) {
        for part in value.to_str().unwrap_or("").split(',') {
            let mut params = part.split(';');
            let token = params.next().unwrap_or("").trim();
            let q = params
                .find_map(|p| p.trim().strip_prefix("q=")?.trim().parse::<f32>().ok())
                .unwrap_or(1.0);
            if token.eq_ignore_ascii_case(coding.token())
                || (coding == Coding::Gzip && token.eq_ignore_ascii_case("x-gzip"))
            {
                return q;
            }
            if token == "*" {
                any = Some(q);
            }
        }
    }
    any.unwrap_or(0.0)
}

/// The coding to send, given the ones that exist. `None` is no coding.
pub(crate) fn negotiate(headers: &HeaderMap, have: &[Coding]) -> Option<Coding> {
    let mut best = None;
    let mut best_q = 0.0;
    for coding in Coding::ALL.into_iter().filter(|c| have.contains(c)) {
        let q = weight(headers, coding);
        if q > best_q {
            best = Some(coding);
            best_q = q;
        }
    }
    best
}

/// `If-None-Match` names this entity tag (weak comparison) or `*`.
pub(crate) fn none_match(headers: &HeaderMap, etag: &str) -> bool {
    headers
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .map(str::trim)
        .any(|tag| tag == "*" || tag.strip_prefix("W/").unwrap_or(tag) == etag)
}

const MIN_BYTES: usize = 1024;
const MAX_BYTES: usize = 4 * 1024 * 1024;

/// Whether so many bytes are worth compressing, and not too many for it.
pub(crate) fn worth_it(bytes: u64) -> bool {
    (MIN_BYTES as u64..=MAX_BYTES as u64).contains(&bytes)
}

/// Up to so many bytes are compressed in less than a tenth of a millisecond. To
/// hand them to another thread and back costs as much.
const AT_ONCE: usize = 16 * 1024;

/// `plain` compressed, where it holds up nobody else.
pub(crate) async fn pack(plain: Bytes, coding: Coding) -> Option<Bytes> {
    if plain.len() <= AT_ONCE {
        // Of so little, brotli saves one byte in fifty more with 5, and takes
        // twice as long.
        let quality = match coding {
            Coding::Br => 3,
            Coding::Gzip => 5,
        };
        return Some(exactly(compress(&plain, coding, quality).ok()?));
    }
    let packed = tokio::task::spawn_blocking(move || compress(&plain, coding, 5)).await;
    Some(exactly(packed.ok()?.ok()?))
}

/// `bytes` without the room that they had to grow. `Bytes` would hold on to it
/// for as long as they are kept, and nobody would count it.
pub(crate) fn exactly(bytes: Vec<u8>) -> Bytes {
    bytes.into_boxed_slice().into()
}

/// Compress JSON from the anonymous content API. Only that API: a compressed
/// reply that mixes a secret with request input leaks the secret's length.
pub(crate) async fn compress_public_api(req: Request, next: Next) -> Response {
    let coding = negotiate(req.headers(), &Coding::ALL);
    let res = next.run(req).await;
    let json = res
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("application/json"));
    let worthwhile = json || res.status() == StatusCode::NOT_MODIFIED;
    if !worthwhile || res.headers().contains_key(header::CONTENT_ENCODING) {
        return res;
    }
    let (mut parts, body) = res.into_parts();
    parts
        .headers
        .append(header::VARY, HeaderValue::from_static("Accept-Encoding"));
    let size = axum::body::HttpBody::size_hint(&body).exact();
    let Some(coding) = coding.filter(|_| json && size.is_some_and(worth_it)) else {
        return Response::from_parts(parts, body);
    };
    let Ok(plain) = to_bytes(body, MAX_BYTES).await else {
        return super::ApiError::internal().into_response();
    };
    let Some(packed) = pack(plain.clone(), coding).await else {
        return Response::from_parts(parts, Body::from(plain));
    };
    let h = &mut parts.headers;
    h.remove(header::CONTENT_LENGTH);
    h.insert(
        header::CONTENT_ENCODING,
        HeaderValue::from_static(coding.token()),
    );
    // Same data in other bytes: the tag may stay, but only as a weak one.
    if let Some(tag) = h
        .get(header::ETAG)
        .and_then(|v| v.to_str().ok())
        .filter(|v| v.starts_with('"'))
        .and_then(|v| HeaderValue::from_str(&format!("W/{v}")).ok())
    {
        h.insert(header::ETAG, tag);
    }
    Response::from_parts(parts, Body::from(packed))
}

/// How far back brotli looks, as a power of two: as far as there is something.
/// It takes a buffer of twice that, 8 MB with the usual 22, for every file and on
/// every thread. Below 17 it would look in another way.
fn window(bytes: usize) -> u32 {
    // The last bytes of a window are not for use.
    let all = (bytes.min(1 << 22) + 16).next_power_of_two();
    all.ilog2().clamp(17, 22)
}

/// `quality` is brotli's 0 to 11; gzip uses its own scale's nearest step.
pub(crate) fn compress(bytes: &[u8], coding: Coding, quality: u32) -> std::io::Result<Vec<u8>> {
    let mut out = Vec::with_capacity(bytes.len() / 3);
    match coding {
        Coding::Br => {
            let window = window(bytes.len());
            let mut enc = brotli::CompressorWriter::new(&mut out, 16 * 1024, quality, window);
            enc.write_all(bytes)?;
        }
        Coding::Gzip => gzip(bytes, quality.clamp(1, 9), &mut out)?,
    }
    Ok(out)
}

thread_local! {
    /// The gzip compressor that this thread used last, with its quality. A new one
    /// asks the system for its tables, about 300 KB, and that takes longer than to
    /// compress a short answer.
    static USED: Cell<Option<(u32, flate2::Compress)>> = const { Cell::new(None) };
}

/// The same bytes that `flate2::write::GzEncoder` gives, added to `out`.
fn gzip(bytes: &[u8], quality: u32, out: &mut Vec<u8>) -> std::io::Result<()> {
    let level = flate2::Compression::new(quality);
    let mut deflate = match USED.take() {
        Some((of, mut used)) if of == quality => {
            used.reset();
            used
        }
        _ => flate2::Compress::new(level, false),
    };
    // No name and no time. The ninth says how hard it tried, the last one that
    // the system is not known.
    let tried = match quality {
        9.. => 2,
        0..=1 => 4,
        _ => 0,
    };
    out.extend([0x1f, 0x8b, 8, 0, 0, 0, 0, 0, tried, 255]);
    // First all of it and then the end, as the library does. With both in one go
    // some qualities give other bytes.
    let mut flush = flate2::FlushCompress::None;
    loop {
        let done = usize::try_from(deflate.total_in()).unwrap_or(usize::MAX);
        let rest = bytes.get(done..).unwrap_or_default();
        if rest.is_empty() {
            flush = flate2::FlushCompress::Finish;
        }
        out.reserve((rest.len() / 3).max(1024));
        if deflate.compress_vec(rest, out, flush)? == flate2::Status::StreamEnd {
            break;
        }
    }
    let mut sum = flate2::Crc::new();
    sum.update(bytes);
    out.extend(sum.sum().to_le_bytes());
    out.extend(sum.amount().to_le_bytes());
    USED.set(Some((quality, deflate)));
    Ok(())
}

/// `packed` unpacks to exactly `plain`.
pub(crate) fn unpacks_to(packed: &[u8], coding: Coding, plain: &[u8]) -> bool {
    use std::io::Read;
    let limit = plain.len() as u64 + 1;
    let mut out = Vec::with_capacity(plain.len());
    let read = match coding {
        Coding::Br => brotli::Decompressor::new(packed, 16 * 1024)
            .take(limit)
            .read_to_end(&mut out),
        Coding::Gzip => flate2::read::GzDecoder::new(packed)
            .take(limit)
            .read_to_end(&mut out),
    };
    read.is_ok() && out == plain
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_smaller_window_loses_nothing() {
        for (bytes, bits) in [(0, 17), (131_056, 17), (131_057, 18), (usize::MAX, 22)] {
            assert_eq!(window(bytes), bits, "{bytes}");
        }
        // The same words at both ends, as far from each other as can be.
        let words: String = (0..9_000).map(|n| format!("{} ", n * n % 9_973)).collect();
        let text = format!(
            "{words}{}{words}",
            "-".repeat(130_000 - 2 * words.len() % 130_000)
        );
        let packed = compress(text.as_bytes(), Coding::Br, 6).unwrap();
        assert!(unpacks_to(&packed, Coding::Br, text.as_bytes()));
        let mut usual = Vec::new();
        let mut enc = brotli::CompressorWriter::new(&mut usual, 16 * 1024, 6, 22);
        enc.write_all(text.as_bytes()).unwrap();
        drop(enc);
        assert!(
            packed.len() <= usual.len(),
            "{} {}",
            packed.len(),
            usual.len()
        );
    }
    use axum::routing::get;
    use axum::Router;
    use tower::ServiceExt;

    fn accept(value: &'static str) -> HeaderMap {
        HeaderMap::from_iter([(header::ACCEPT_ENCODING, HeaderValue::from_static(value))])
    }

    #[test]
    fn negotiation_follows_the_client() {
        let pick = |v| negotiate(&accept(v), &Coding::ALL);
        assert_eq!(pick("gzip, deflate, br, zstd"), Some(Coding::Br));
        assert_eq!(pick("gzip"), Some(Coding::Gzip));
        assert_eq!(pick("br;q=0.2, gzip;q=0.8"), Some(Coding::Gzip));
        assert_eq!(pick("br;q=0, gzip;q=0"), None);
        assert_eq!(pick("*"), Some(Coding::Br));
        assert_eq!(pick("br;q=0, *"), Some(Coding::Gzip));
        assert_eq!(pick("identity"), None);
        assert_eq!(negotiate(&HeaderMap::new(), &Coding::ALL), None);
        assert_eq!(
            negotiate(&accept("br, gzip"), &[Coding::Gzip]),
            Some(Coding::Gzip)
        );
    }

    #[test]
    fn packed_bytes_are_checked_against_the_original() {
        let plain = b"<p>hello hello hello hello hello</p>".repeat(40);
        for coding in Coding::ALL {
            let packed = compress(&plain, coding, 9).unwrap();
            assert!(packed.len() < plain.len() / 4);
            assert!(unpacks_to(&packed, coding, &plain));
            assert!(!unpacks_to(&packed, coding, &plain[..plain.len() - 1]));
            assert!(!unpacks_to(&packed[..packed.len() / 2], coding, &plain));
            assert!(!unpacks_to(&[0; 64], coding, &plain));
        }
    }

    /// Also when the compressor was used for something else before.
    #[test]
    fn gzip_gives_what_the_library_gives() {
        for quality in [1, 5, 5, 6, 9, 5] {
            for size in [0, 1, 1_024, 7_000, 40_000, 300_000, 900] {
                let plain: Vec<u8> = (0..size).map(|n: usize| (n * n % 251) as u8).collect();
                let level = flate2::Compression::new(quality);
                let mut usual = flate2::write::GzEncoder::new(Vec::new(), level);
                usual.write_all(&plain).unwrap();
                let packed = compress(&plain, Coding::Gzip, quality).unwrap();
                assert!(packed == usual.finish().unwrap(), "{size} with {quality}");
                assert!(unpacks_to(&packed, Coding::Gzip, &plain));
            }
        }
    }

    #[tokio::test]
    async fn what_is_small_and_what_is_large_unpacks_to_the_same() {
        for size in [MIN_BYTES, AT_ONCE, AT_ONCE + 1] {
            let plain: Vec<u8> = (0..size).map(|n| b'a' + (n * n % 23) as u8).collect();
            let plain = Bytes::from(plain);
            for coding in Coding::ALL {
                let packed = pack(plain.clone(), coding).await.unwrap();
                assert!(packed.len() < size / 2, "{size}");
                assert!(unpacks_to(&packed, coding, &plain), "{size}");
            }
        }
    }

    #[tokio::test]
    async fn public_json_is_compressed_and_small_or_other_replies_are_not() {
        let big = format!("[{}]", "\"gesso\",".repeat(600));
        let app = Router::new()
            .route(
                "/big",
                get({
                    let big = big.clone();
                    move || async move {
                        (
                            [
                                (header::CONTENT_TYPE, "application/json"),
                                (header::ETAG, "\"abc\""),
                            ],
                            big,
                        )
                    }
                }),
            )
            .route(
                "/small",
                get(|| async { ([(header::CONTENT_TYPE, "application/json")], "[]") }),
            )
            .layer(axum::middleware::from_fn(compress_public_api));
        let send = |path: &'static str, accept: &'static str| {
            app.clone().oneshot(
                Request::get(path)
                    .header(header::ACCEPT_ENCODING, accept)
                    .body(Body::empty())
                    .unwrap(),
            )
        };
        for coding in Coding::ALL {
            let res = send("/big", coding.token()).await.unwrap();
            assert_eq!(res.headers()[header::CONTENT_ENCODING], coding.token());
            assert_eq!(res.headers()[header::VARY], "Accept-Encoding");
            assert_eq!(res.headers()[header::ETAG], "W/\"abc\"");
            let body = to_bytes(res.into_body(), 1 << 20).await.unwrap();
            assert!(unpacks_to(&body, coding, big.as_bytes()));
        }
        for (path, accept) in [("/big", "identity"), ("/small", "br")] {
            let res = send(path, accept).await.unwrap();
            assert!(!res.headers().contains_key(header::CONTENT_ENCODING));
            assert_eq!(res.headers()[header::VARY], "Accept-Encoding");
        }
    }
}
