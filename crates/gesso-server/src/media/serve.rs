//! The public file route. Names pin the content, so answers can be kept for
//! ever, and nothing a visitor opens here can run in the origin of the site.

use super::sniff::{Group, Kind};
use super::store;
use crate::http::content::Content;
use crate::http::encoding::none_match;
use crate::http::{range, ApiError, AppState};
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::header::{self, HeaderMap, HeaderName, HeaderValue};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use std::fmt::Write as _;
use std::fs::{File, Metadata};

const CORP: HeaderName = HeaderName::from_static("cross-origin-resource-policy");

/// The policy of a file that is opened by itself: data, never a document. No
/// script, no network, no navigation, and an origin of its own. `None` for
/// photos, which have nothing that could run.
pub(crate) const fn policy(kind: Kind) -> Option<&'static str> {
    match kind {
        Kind::Svg => Some("default-src 'none'; style-src 'unsafe-inline'; sandbox"),
        // The browser's own viewer works in a sandbox. The library shows it in
        // a frame.
        Kind::Pdf => {
            Some("default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'self'; sandbox")
        }
        _ => match kind.group() {
            Group::Image => None,
            Group::Audio | Group::Video => Some(
                "default-src 'none'; media-src 'self'; style-src 'unsafe-inline'; \
                 frame-ancestors 'none'; sandbox",
            ),
            Group::Document => Some("default-src 'none'; frame-ancestors 'none'; sandbox"),
        },
    }
}

/// `Content-Disposition` for a file that is called `name`.
pub(crate) fn disposition(kind: Kind, name: &str) -> String {
    let how = if kind.opens_in_browser() {
        "inline"
    } else {
        "attachment"
    };
    let name = kind.file_name(name);
    let plain: String = name
        .chars()
        .map(|c| match c {
            '"' | '\\' | '%' => '_',
            c if c.is_ascii() && !c.is_ascii_control() => c,
            _ => '_',
        })
        .collect();
    let mut out = format!("{how}; filename=\"{plain}\"");
    if plain != name {
        out.push_str("; filename*=UTF-8''");
        for b in name.bytes() {
            if b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_') {
                out.push(char::from(b));
            } else {
                let _ = write!(out, "%{b:02X}");
            }
        }
    }
    out
}

fn not_found() -> Response {
    ApiError::not_found().into_response()
}

pub(super) async fn file(
    State(state): State<AppState>,
    Path(name): Path<String>,
    headers: HeaderMap,
) -> Response {
    // Everything after this line only sees a validated, server-shaped name.
    let Some(file) = store::parse_name(&name) else {
        return not_found();
    };
    let kind = file.kind;
    let stored = LibraryFile {
        path: file.path(&state.media.dir),
        etag: file.etag(),
        mime: kind.mime(),
        // SVG is text; the other formats are compressed already.
        text: (kind == Kind::Svg).then_some(name),
    };
    let mut res = send(&state, stored, &headers).await;
    if res.status().is_client_error() {
        return res;
    }
    let h = res.headers_mut();
    if let Some(policy) = policy(kind) {
        h.insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(policy),
        );
    }
    if kind == Kind::Pdf {
        h.insert(
            header::X_FRAME_OPTIONS,
            HeaderValue::from_static("SAMEORIGIN"),
        );
    }
    let named = match kind.group() {
        // Images embed fine as attachments; opening one directly downloads it.
        Group::Image => (kind == Kind::Svg).then(|| disposition(kind, &file.hash)),
        Group::Document => {
            let row = gesso_db::media::get(&state.pool, &file.hash).await;
            let name = match row {
                Ok(Some(row)) => row.original_name,
                _ => file.hash,
            };
            Some(disposition(kind, &name))
        }
        Group::Audio | Group::Video => None,
    };
    if let Some(value) = named.and_then(|v| HeaderValue::from_str(&v).ok()) {
        h.insert(header::CONTENT_DISPOSITION, value);
    }
    res
}

/// A stored web font. The public pages and the editor canvas load the same
/// address, so a new font shows on the canvas before anything is published.
pub(super) async fn font(
    State(state): State<AppState>,
    Path(name): Path<String>,
    headers: HeaderMap,
) -> Response {
    let Some(path) = crate::site::font_file(&state.media.dir, &name) else {
        return not_found();
    };
    let stylesheet = name.ends_with(".css");
    let stored = LibraryFile {
        etag: format!("\"{}\"", &name[..32]),
        mime: crate::site::content_type(&path),
        path,
        text: stylesheet.then(|| format!("fonts/{name}")),
    };
    let mut res = send(&state, stored, &headers).await;
    // Browsers fetch fonts with CORS, and the canvas has an opaque origin.
    res.headers_mut().insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
    res
}

/// A file of the library whose name holds a hash of its content.
struct LibraryFile {
    path: std::path::PathBuf,
    /// Quoted.
    etag: String,
    mime: &'static str,
    /// Set for text: its name under `media/`, where a publish puts compressed
    /// copies.
    text: Option<String>,
}

async fn send(state: &AppState, file: LibraryFile, headers: &HeaderMap) -> Response {
    let copy = match &file.text {
        Some(name) => {
            let published = state.public_dir.join("media").join(name);
            crate::site::copy_of(state.site_cache.clone(), published, headers).await
        }
        None => None,
    };
    let mut etag = file.etag;
    if let Some((coding, ..)) = &copy {
        etag.insert_str(etag.len() - 1, &format!("-{}", coding.suffix()));
    }
    let mut res = if none_match(headers, &etag) {
        let mut r = Response::new(Body::empty());
        *r.status_mut() = StatusCode::NOT_MODIFIED;
        r
    } else if let Some((coding, content, len)) = copy {
        let mut r = Response::new(content.body());
        r.headers_mut().insert(header::CONTENT_LENGTH, len.into());
        r.headers_mut().insert(
            header::CONTENT_ENCODING,
            HeaderValue::from_static(coding.token()),
        );
        r
    } else {
        let (path, headers, etag) = (file.path, headers.clone(), etag.clone());
        let open = move || {
            let file = File::open(&path).ok()?;
            let meta = file.metadata().ok().filter(Metadata::is_file)?;
            let span = range::requested(&headers, &etag, meta.len());
            let content = Content::of(file, span, meta.len()).ok()?;
            Some((span, meta.len(), content))
        };
        let Ok(Some((span, len, content))) = tokio::task::spawn_blocking(open).await else {
            return not_found();
        };
        let mut r = Response::new(content.body());
        *r.status_mut() = span.status();
        span.write_headers(len, r.headers_mut());
        r
    };
    let h = res.headers_mut();
    if file.text.is_some() {
        h.insert(header::VARY, HeaderValue::from_static("Accept-Encoding"));
    }
    if let Ok(v) = HeaderValue::from_str(&etag) {
        h.insert(header::ETAG, v);
    }
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(file.mime));
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=31536000, immutable"),
    );
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    // Opaque canvas origin (sandbox without allow-same-origin) can embed these.
    h.insert(CORP, HeaderValue::from_static("cross-origin"));
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_download_is_called_what_the_person_called_it() {
        for (kind, name, wanted) in [
            (
                Kind::Docx,
                "Offer.docx",
                r#"attachment; filename="Offer.docx""#,
            ),
            (Kind::Pdf, "Menu.pdf", r#"inline; filename="Menu.pdf""#),
            (
                Kind::Csv,
                "Preise für 100% \"neu\"",
                "attachment; filename=\"Preise f_r 100_ _neu_.csv\"; \
                 filename*=UTF-8''Preise%20f%C3%BCr%20100%25%20%22neu%22.csv",
            ),
            (
                Kind::Txt,
                "a\r\nX-Evil: 1.txt",
                "attachment; filename=\"a__X-Evil: 1.txt\"; \
                 filename*=UTF-8''a%0D%0AX-Evil%3A%201.txt",
            ),
        ] {
            assert_eq!(disposition(kind, name), wanted);
        }
    }

    #[test]
    fn only_photos_go_out_without_a_sandbox() {
        for kind in Kind::ALL {
            let sandboxed = policy(kind).is_some_and(|p| p.contains("sandbox"));
            assert_eq!(sandboxed, !kind.is_raster(), "{kind:?}");
        }
    }
}
