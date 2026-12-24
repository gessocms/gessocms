//! Session tokens and the session cookie.
//!
//! A token is 256 random bits (base64url). Only its SHA-256 is stored, so a
//! stolen database cannot be replayed as cookies. Lookup is by hash through
//! the primary key; there is no secret-dependent comparison in this process.

use super::webauthn::{b64url, sha256};
use axum::http::header::{self, HeaderMap};

/// `__Host-` pins the cookie to this exact host: Secure, Path=/, no Domain.
pub const COOKIE: &str = "__Host-gesso_session";
const TOKEN_LEN: usize = 43;

pub fn new_token() -> Result<String, getrandom::Error> {
    let mut raw = [0u8; 32];
    getrandom::fill(&mut raw)?;
    Ok(b64url(&raw))
}

pub fn hash_token(token: &str) -> [u8; 32] {
    sha256(token.as_bytes())
}

/// The raw token from the Cookie header, if it has the right shape.
pub fn token_from_headers(headers: &HeaderMap) -> Option<&str> {
    cookie(headers, COOKIE)
}

/// The value of the cookie `name`, if it is one of our tokens.
pub fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    for value in headers.get_all(header::COOKIE) {
        let Ok(s) = value.to_str() else { continue };
        for part in s.split(';') {
            if let Some(v) = part
                .trim()
                .strip_prefix(name)
                .and_then(|r| r.strip_prefix('='))
            {
                let ok = v.len() == TOKEN_LEN
                    && v.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
                return ok.then_some(v);
            }
        }
    }
    None
}

/// The browser forgets it when the session ends at the latest.
pub fn set_cookie(token: &str, lifetime_ms: i64) -> String {
    format!(
        "{COOKIE}={token}; Path=/; Max-Age={}; Secure; HttpOnly; SameSite=Lax",
        lifetime_ms / 1000
    )
}

pub fn clear_cookie() -> String {
    format!("{COOKIE}=; Path=/; Max-Age=0; Secure; HttpOnly; SameSite=Lax")
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    #[test]
    fn tokens_are_256_bit_unique_and_url_safe() {
        let a = new_token().unwrap();
        let b = new_token().unwrap();
        assert_ne!(a, b);
        assert_eq!(a.len(), TOKEN_LEN);
        assert!(a
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_'));
    }

    #[test]
    fn hash_is_sha256_of_the_token() {
        // sha256("abc")
        let h = hash_token("abc");
        assert_eq!(
            h[..4],
            [0xba, 0x78, 0x16, 0xbf],
            "must be SHA-256, not the token itself"
        );
        assert_eq!(h.len(), 32);
        assert_ne!(hash_token("abc"), hash_token("abd"));
    }

    #[test]
    fn cookie_attributes() {
        let c = set_cookie("t", 3_600_000);
        assert!(c.starts_with("__Host-gesso_session=t;"));
        for attr in [
            "Secure",
            "HttpOnly",
            "SameSite=Lax",
            "Path=/",
            "Max-Age=3600",
        ] {
            assert!(c.contains(attr), "{attr}");
        }
        assert!(!c.contains("Domain"));
        assert!(clear_cookie().contains("Max-Age=0"));
    }

    #[test]
    fn token_parsing_rejects_bad_shapes() {
        let good = "a".repeat(43);
        let mut h = HeaderMap::new();
        h.insert(
            header::COOKIE,
            HeaderValue::from_str(&format!("x=1; {COOKIE}={good}")).unwrap(),
        );
        assert_eq!(token_from_headers(&h), Some(good.as_str()));
        for bad in ["short", &"a".repeat(44), &format!("{}!", "a".repeat(42))] {
            let mut h = HeaderMap::new();
            h.insert(
                header::COOKIE,
                HeaderValue::from_str(&format!("{COOKIE}={bad}")).unwrap(),
            );
            assert_eq!(token_from_headers(&h), None);
        }
        assert_eq!(token_from_headers(&HeaderMap::new()), None);
    }
}
