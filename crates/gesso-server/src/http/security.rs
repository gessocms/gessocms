//! Security headers and CSRF for unsafe methods.

use super::error::ApiError;
use axum::extract::Request;
use axum::http::header::{self, HeaderMap, HeaderName, HeaderValue};
use axum::http::{Method, StatusCode, Uri};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use base64::Engine;

pub(super) const CSRF_COOKIE: &str = "gesso_csrf";
const CSRF_HEADER: HeaderName = HeaderName::from_static("x-csrf-token");
const TOKEN_LEN: usize = 64;

macro_rules! policy {
    ($scripts:literal) => {
        concat!("default-src 'self'; script-src 'self'", $scripts, "; style-src 'self'; img-src 'self' data:; font-src 'self'; connect-src 'self'; object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'none'")
    };
}

const CSP: HeaderValue = HeaderValue::from_static(policy!(""));

/// Policy of the page of the editor, which has one thing inline: the list of its
/// files with their versions. `hash` is the SHA-256 of exactly that.
pub(crate) fn editor_policy(hash: &[u8; 32]) -> HeaderValue {
    let hash = base64::engine::general_purpose::STANDARD.encode(hash);
    HeaderValue::from_str(&format!(policy!(" 'sha256-{}'"), hash))
        .expect("content security policy is a valid header")
}

/// Policy of `/editor/canvas.html`, which draws the page being edited. A page
/// may use pictures and a web font from other hosts, so the document has its
/// own policy and a sandboxed origin instead of a wider one for the editor.
/// Its script may load the writing editor, which works on the text in place.
///
/// `closed` is for what an app suggests or made and no person has read: it
/// draws only what this site has, so that looking at it tells nobody.
pub(crate) fn canvas_policy(closed: bool) -> HeaderValue {
    use std::sync::OnceLock;
    static VALUES: [OnceLock<HeaderValue>; 2] = [const { OnceLock::new() }; 2];
    VALUES[usize::from(closed)]
        .get_or_init(|| {
            // The hashes are the editor build's `canvas-csp.json`: the canvas
            // document's one style, and its script in each language.
            let script = hash_source(option_env!("GESSO_CANVAS_SCRIPT_HASH"));
            let style = hash_source(option_env!("GESSO_CANVAS_STYLE_HASH"));
            let (pages, pictures) = match closed {
                true => ("", ""),
                false => (" https:", " https: http:"),
            };
            let policy = format!(
                "default-src 'none'; script-src {script} 'strict-dynamic'; style-src {style} 'self'{pages}; img-src 'self'{pictures} data:; media-src 'self'; font-src 'self'{pages} data:; base-uri 'none'; form-action 'none'; frame-ancestors 'self'; sandbox allow-scripts"
            );
            HeaderValue::from_str(&policy).expect("content security policy is a valid header")
        })
        .clone()
}

fn hash_source(hashes: Option<&str>) -> String {
    let known: Vec<_> = hashes
        .unwrap_or_default()
        .split(' ')
        .filter(|hash| is_csp_hash(hash))
        .map(|hash| format!("'{hash}'"))
        .collect();
    if known.is_empty() {
        "'none'".into()
    } else {
        known.join(" ")
    }
}

fn is_csp_hash(value: &str) -> bool {
    let Some(rest) = value.strip_prefix("sha256-") else {
        return false;
    };
    (43..=44).contains(&rest.len())
        && rest
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/' || b == b'=')
}
const NOSNIFF: HeaderValue = HeaderValue::from_static("nosniff");
const REFERRER: HeaderValue = HeaderValue::from_static("no-referrer");
const FRAME: HeaderValue = HeaderValue::from_static("DENY");
const COOP_NAME: HeaderName = HeaderName::from_static("cross-origin-opener-policy");
const COOP: HeaderValue = HeaderValue::from_static("same-origin");
const PERMISSIONS_NAME: HeaderName = HeaderName::from_static("permissions-policy");
const PERMISSIONS: &str = "camera=(), microphone=(), geolocation=(), payment=(), usb=()";
const WITH_POSITION: &str = "camera=(), microphone=(), geolocation=(self), payment=(), usb=()";

/// What a page may ask a browser for. Where the visitor is only on a site whose
/// visitors can look for the closest location.
pub(crate) fn permissions(position: bool) -> &'static str {
    match position {
        true => WITH_POSITION,
        false => PERMISSIONS,
    }
}
const HSTS: HeaderValue = HeaderValue::from_static("max-age=31536000");
const NO_STORE: HeaderValue = HeaderValue::from_static("no-store");

pub async fn headers(req: Request, next: Next) -> Response {
    let path = req.uri().path().to_owned();
    let mut res = next.run(req).await;
    add(res.headers_mut(), &path);
    res
}

/// What every answer says that does not say otherwise, about `path`.
pub(crate) fn add(h: &mut HeaderMap, path: &str) {
    // Browsers redact Origin on form POSTs under no-referrer. Keep the origin
    // for the hosted form's same-origin action, never for external sites.
    let hosted_form = path.starts_with("/forms/");
    let is_api = path.starts_with("/api/");
    h.entry(header::CONTENT_SECURITY_POLICY).or_insert(CSP);
    h.insert(header::X_CONTENT_TYPE_OPTIONS, NOSNIFF);
    // Published pages bring their own values; see `site::serve`.
    h.entry(header::REFERRER_POLICY).or_insert(if hosted_form {
        HeaderValue::from_static("same-origin")
    } else {
        REFERRER
    });
    h.entry(header::X_FRAME_OPTIONS).or_insert(FRAME);
    h.entry(COOP_NAME).or_insert(COOP);
    h.entry(PERMISSIONS_NAME)
        .or_insert(HeaderValue::from_static(PERMISSIONS));
    h.insert(header::STRICT_TRANSPORT_SECURITY, HSTS);
    if is_api {
        h.entry(header::CACHE_CONTROL).or_insert(NO_STORE);
    }
}

/// The answer to a request for the editor under another name than the one it
/// is set up for.
pub(super) fn misdirected(origin: &str, page: bool) -> Response {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        tracing::warn!(
            %origin,
            "refused an editor request for another host name; if this is your address, set GESSO_ORIGIN to it"
        );
    });
    let message = "This is not the address Gesso is set up for. If you run this site, set GESSO_ORIGIN to the address in your browser and restart.";
    if page {
        (StatusCode::MISDIRECTED_REQUEST, message).into_response()
    } else {
        ApiError::misdirected(message).into_response()
    }
}

/// HTTP/2 puts the name in the URI and HTTP/1 in `Host`. A request with
/// neither does not come from a browser.
pub(super) fn host_allowed(uri: &Uri, headers: &HeaderMap, origin: &str) -> bool {
    let own = origin_host(origin);
    let allowed = |host: &str| {
        let host = host.strip_suffix('.').unwrap_or(host);
        is_loopback_host(host) || own.is_some_and(|own| own.eq_ignore_ascii_case(host))
    };
    let header = match headers.get(header::HOST) {
        None => true,
        Some(value) => value.to_str().is_ok_and(|v| allowed(without_port(v))),
    };
    header && uri.host().is_none_or(allowed)
}

/// Host name of `scheme://host[:port]`.
pub(crate) fn origin_host(origin: &str) -> Option<&str> {
    origin
        .strip_prefix("https://")
        .or_else(|| origin.strip_prefix("http://"))
        .map(without_port)
}

pub(super) fn without_port(authority: &str) -> &str {
    match authority.rsplit_once(':') {
        Some((host, port)) if port.bytes().all(|b| b.is_ascii_digit()) => host,
        _ => authority,
    }
}

/// `localhost`, or a loopback address with or without IPv6 brackets.
pub(crate) fn is_loopback_host(host: &str) -> bool {
    let host = host
        .strip_prefix('[')
        .and_then(|h| h.strip_suffix(']'))
        .unwrap_or(host);
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.to_canonical().is_loopback())
}

pub async fn csrf(req: Request, next: Next) -> Response {
    let path = req.uri().path().to_owned();
    let unsafe_method = !req.method().is_safe() && *req.method() != Method::TRACE;

    if unsafe_method && !csrf_exempt(&path) {
        let hosted_form = req.method() == Method::POST
            && path
                .strip_prefix("/forms/")
                .is_some_and(|id| !id.is_empty() && !id.contains('/'));
        // Hosted forms validate Origin/Referer against configured site origins
        // in the handler, including published domains that are not this Host.
        // So do page views, see `metrics::is_own_page`.
        let view = req.method() == Method::POST
            && path
                .strip_prefix("/metrics/")
                .is_some_and(|id| !id.is_empty() && !id.contains('/'));
        if !hosted_form && !view && !origin_allowed(req.headers()) {
            return ApiError::forbidden("cross-site request blocked").into_response();
        }
        // Hosted forms and metrics accept anonymous submissions without any session authority.
        // Keep the origin check above and require tokens on all editor endpoints.
        let public_submission = hosted_form
            || view
            // The address itself is the secret, and no session is read.
            || (req.method() == Method::POST && crate::share::is_path(&path));
        if !public_submission && !csrf_ok(req.headers()) {
            return ApiError::forbidden("csrf token missing or invalid").into_response();
        }
    }

    let is_editor_page = path == "/editor/";
    let had_cookie = cookie_named(req.headers(), CSRF_COOKIE)
        .and_then(token_bytes)
        .is_some();
    let mut res = next.run(req).await;
    if is_editor_page && !had_cookie {
        if let Ok(token) = new_token() {
            if let Ok(value) =
                HeaderValue::from_str(&format!("{CSRF_COOKIE}={token}; Path=/; SameSite=Lax"))
            {
                res.headers_mut().append(header::SET_COOKIE, value);
            }
        }
    }
    res
}

/// Public mutating routes opt out here. Keep the list explicit.
fn csrf_exempt(path: &str) -> bool {
    // Anonymous, read-only, never reads cookies: no ambient authority to forge.
    path == "/graphql"
        || crate::connect::without_cookies(path)
        // A key in a header, and no cookie either.
        || crate::manage::is_path(path)
        || crate::brand::is_path(path)
        // A secret in a header.
        || path == crate::installations::TOKEN
}

pub(crate) fn origin_allowed(headers: &HeaderMap) -> bool {
    let Some(origin) = headers.get(header::ORIGIN) else {
        return true;
    };
    let Ok(origin) = origin.to_str() else {
        return false;
    };
    if origin.eq_ignore_ascii_case("null") {
        return false;
    }
    let Some(host) = headers.get(header::HOST).and_then(|h| h.to_str().ok()) else {
        return false;
    };
    origin_host_matches(origin, host)
}

pub(super) fn origin_host_matches(origin: &str, host: &str) -> bool {
    let rest = if origin.len() >= 8 && origin.as_bytes()[..8].eq_ignore_ascii_case(b"https://") {
        &origin[8..]
    } else if origin.len() >= 7 && origin.as_bytes()[..7].eq_ignore_ascii_case(b"http://") {
        &origin[7..]
    } else {
        return false;
    };
    rest.eq_ignore_ascii_case(host)
}

fn csrf_ok(headers: &HeaderMap) -> bool {
    let Some(cookie) = cookie_named(headers, CSRF_COOKIE).and_then(token_bytes) else {
        return false;
    };
    let Some(header) = headers
        .get(&CSRF_HEADER)
        .and_then(|v| v.to_str().ok())
        .and_then(token_bytes)
    else {
        return false;
    };
    ct_eq(cookie, header)
}

pub(super) fn cookie_named<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    for value in headers.get_all(header::COOKIE) {
        let Ok(s) = value.to_str() else {
            continue;
        };
        for part in s.split(';') {
            let part = part.trim();
            if let Some(v) = part
                .strip_prefix(name)
                .and_then(|rest| rest.strip_prefix('='))
            {
                return Some(v);
            }
        }
    }
    None
}

pub(super) fn token_bytes(s: &str) -> Option<&[u8]> {
    let b = s.as_bytes();
    if b.len() != TOKEN_LEN {
        return None;
    }
    if !b.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    Some(b)
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut r = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        r |= x ^ y;
    }
    r == 0
}

fn new_token() -> Result<String, getrandom::Error> {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut raw = [0u8; 32];
    getrandom::fill(&mut raw)?;
    let mut hex = [0u8; TOKEN_LEN];
    for (i, byte) in raw.iter().enumerate() {
        hex[i * 2] = HEX[(byte >> 4) as usize];
        hex[i * 2 + 1] = HEX[(byte & 0xf) as usize];
    }
    Ok(std::str::from_utf8(&hex).expect("hex is ascii").to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origin_must_match_host() {
        assert!(origin_host_matches(
            "http://127.0.0.1:4848",
            "127.0.0.1:4848"
        ));
        assert!(origin_host_matches("HTTPS://Example.COM", "example.com"));
        assert!(!origin_host_matches("http://evil.test", "127.0.0.1:4848"));
        assert!(!origin_host_matches("null", "127.0.0.1:4848"));
    }

    #[test]
    fn ct_eq_rejects_mismatch() {
        assert!(ct_eq(b"abcd", b"abcd"));
        assert!(!ct_eq(b"abcd", b"abce"));
        assert!(!ct_eq(b"abc", b"abcd"));
    }
}
