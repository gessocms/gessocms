//! Origin/Referer checks, honeypot stripping, and submission caps.

use axum::http::{header, HeaderMap};
use url::Url;

pub const HONEYPOT: &str = "_gotcha";
pub const TURNSTILE_FIELD: &str = "cf-turnstile-response";
pub const DEFAULT_MAX_SUBMISSIONS: i64 = 100_000;
pub const ABSOLUTE_MAX_SUBMISSIONS: i64 = 1_000_000;

pub fn reserved_field(name: &str) -> bool {
    name == HONEYPOT || name == TURNSTILE_FIELD
}

pub fn honeypot_filled(values: &std::collections::BTreeMap<String, String>) -> bool {
    values
        .get(HONEYPOT)
        .is_some_and(|value| !value.trim().is_empty())
}

pub fn clamp_cap(value: i64) -> i64 {
    value.clamp(1, ABSOLUTE_MAX_SUBMISSIONS)
}

pub fn origin_of(value: &str) -> Option<String> {
    let value = value.trim();
    if value.eq_ignore_ascii_case("null") {
        return None;
    }
    let url = Url::parse(value).ok()?;
    if url.scheme() != "http" && url.scheme() != "https" {
        return None;
    }
    if !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    let host = url.host_str()?.to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    Some(match url.port() {
        Some(port) => format!("{}://{host}:{port}", url.scheme()),
        None => format!("{}://{host}", url.scheme()),
    })
}

pub fn request_origin(headers: &HeaderMap) -> Result<String, &'static str> {
    if let Some(raw) = headers.get(header::ORIGIN) {
        let Ok(raw) = raw.to_str() else {
            return Err("origin required");
        };
        return origin_of(raw).ok_or("origin required");
    }
    if let Some(raw) = headers.get(header::REFERER) {
        let Ok(raw) = raw.to_str() else {
            return Err("origin required");
        };
        return origin_of(raw).ok_or("origin required");
    }
    Err("origin required")
}

pub fn host_origins(host: &str) -> Vec<String> {
    let host = host.trim().trim_end_matches('.');
    if host.is_empty() || host.contains(['/', '?', '#', '@', ' ']) {
        return Vec::new();
    }
    vec![format!("http://{host}"), format!("https://{host}")]
}

pub fn domain_origins(domain: &str) -> Vec<String> {
    let domain = domain.trim();
    if domain.is_empty() {
        return Vec::new();
    }
    if let Some(origin) = origin_of(domain) {
        return vec![origin];
    }
    let host = domain.trim_end_matches('.');
    if host.is_empty() || host.contains(['/', '?', '#', '@', ' ']) {
        return Vec::new();
    }
    if host == "localhost" || host.starts_with("localhost:") {
        return host_origins(host);
    }
    vec![format!("https://{host}")]
}

pub fn allowed_origins(
    server_origin: &str,
    host: Option<&str>,
    site_domain: &str,
    configured: &[String],
) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |value: String| {
        if !out
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(&value))
        {
            out.push(value);
        }
    };
    if let Some(origin) = origin_of(server_origin) {
        push(origin);
    }
    if let Some(host) = host {
        for origin in host_origins(host) {
            push(origin);
        }
    }
    for origin in domain_origins(site_domain) {
        push(origin);
    }
    for origin in configured {
        if let Some(origin) = origin_of(origin) {
            push(origin);
        }
    }
    out
}

pub fn origin_allowed(origin: &str, allowed: &[String]) -> bool {
    allowed
        .iter()
        .any(|candidate| candidate.eq_ignore_ascii_case(origin))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    #[test]
    fn parses_origin_and_referer() {
        assert_eq!(
            origin_of("https://Example.COM/path?q=1").as_deref(),
            Some("https://example.com")
        );
        assert_eq!(
            origin_of("http://localhost:4848").as_deref(),
            Some("http://localhost:4848")
        );
        assert!(origin_of("null").is_none());
        assert!(origin_of("https://user:pass@evil.test").is_none());

        let mut headers = HeaderMap::new();
        headers.insert(
            header::REFERER,
            HeaderValue::from_static("https://studio.example/contact"),
        );
        assert_eq!(request_origin(&headers).unwrap(), "https://studio.example");
        headers.insert(header::ORIGIN, HeaderValue::from_static("null"));
        assert!(request_origin(&headers).is_err());
    }

    #[test]
    fn builds_allowlist_from_site_and_settings() {
        let allowed = allowed_origins(
            "http://localhost:4848",
            Some("localhost:4848"),
            "studio.example",
            &["https://shop.example".into()],
        );
        assert!(origin_allowed("http://localhost:4848", &allowed));
        assert!(origin_allowed("https://studio.example", &allowed));
        assert!(origin_allowed("https://shop.example", &allowed));
        assert!(!origin_allowed("https://evil.test", &allowed));
    }

    #[test]
    fn honeypot_is_a_non_empty_reserved_field() {
        let mut values = std::collections::BTreeMap::new();
        assert!(!honeypot_filled(&values));
        values.insert(HONEYPOT.into(), "   ".into());
        assert!(!honeypot_filled(&values));
        values.insert(HONEYPOT.into(), "http://spam.test".into());
        assert!(honeypot_filled(&values));
        assert!(reserved_field(TURNSTILE_FIELD));
    }
}
