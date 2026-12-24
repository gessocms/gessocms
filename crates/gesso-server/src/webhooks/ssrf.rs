//! SSRF policy for user-configured webhook URLs.
//!
//! HTTP and HTTPS only. Credentials, fragments, and empty hosts are rejected.
//! Loopback, link-local, RFC1918, CGNAT, documentation, multicast, and
//! metadata addresses are blocked both as literals and after DNS. Delivery
//! connects to a resolved IP that already passed the check (pinned), not to a
//! hostname that could rebind.

use crate::ai::egress::{is_blocked_ip, Dest, EgressError, Resolve};
use std::net::IpAddr;
use url::Url;

const MAX_URL: usize = 2048;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SsrfError {
    Scheme,
    Userinfo,
    Host,
    Blocked,
    Dns,
    Timeout,
    /// The name was not looked up.
    Busy,
}

impl std::fmt::Display for SsrfError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Scheme => "webhook URL must be http or https",
            Self::Userinfo => "webhook URL rejected",
            Self::Host => "webhook host is not allowed",
            Self::Blocked => "webhook address is not allowed",
            Self::Dns => "webhook DNS lookup failed",
            Self::Timeout => "webhook request timed out",
            Self::Busy => crate::ai::names::BUSY,
        })
    }
}

impl From<EgressError> for SsrfError {
    fn from(err: EgressError) -> Self {
        match err {
            EgressError::Timeout => Self::Timeout,
            EgressError::Dns => Self::Dns,
            EgressError::Blocked => Self::Blocked,
            EgressError::Host | EgressError::Port | EgressError::NotHttps => Self::Host,
            EgressError::Userinfo => Self::Userinfo,
            EgressError::Busy => Self::Busy,
            _ => Self::Host,
        }
    }
}

/// Parse and classify a webhook URL. Does not perform DNS.
pub fn parse_url(raw: &str, allow_loopback: bool) -> Result<Url, SsrfError> {
    if raw.len() < 8 || raw.len() > MAX_URL || raw.bytes().any(|b| b < 0x20) {
        return Err(SsrfError::Host);
    }
    let url = Url::parse(raw).map_err(|_| SsrfError::Host)?;
    check_shape(&url, allow_loopback)?;
    Ok(url)
}

pub fn check_shape(url: &Url, allow_loopback: bool) -> Result<(), SsrfError> {
    if url.scheme() != "http" && url.scheme() != "https" {
        return Err(SsrfError::Scheme);
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(SsrfError::Userinfo);
    }
    if url.fragment().is_some() {
        return Err(SsrfError::Userinfo);
    }
    let host = url.host_str().ok_or(SsrfError::Host)?;
    let bare = lookup_host(host);
    if bare.is_empty() || blocked_hostname(&bare) {
        return Err(SsrfError::Host);
    }
    if let Ok(ip) = bare.parse::<IpAddr>() {
        if is_denied(ip, allow_loopback) {
            return Err(SsrfError::Blocked);
        }
    }
    url.port_or_known_default().ok_or(SsrfError::Host)?;
    Ok(())
}

/// Resolve `url` and pin a public (or, in tests, loopback) destination.
pub async fn resolve_dest<R: Resolve>(
    url: &Url,
    resolver: &R,
    allow_loopback: bool,
) -> Result<Dest, SsrfError> {
    check_shape(url, allow_loopback)?;
    let host = url.host_str().ok_or(SsrfError::Host)?.to_owned();
    let port = url.port_or_known_default().ok_or(SsrfError::Host)?;
    let bare = lookup_host(&host);
    if let Ok(ip) = bare.parse::<IpAddr>() {
        if is_denied(ip, allow_loopback) {
            return Err(SsrfError::Blocked);
        }
        return Ok(Dest {
            host: bare,
            ip,
            port,
            tls: url.scheme() == "https",
        });
    }
    let ips = resolver
        .lookup(&bare, port)
        .await
        .map_err(SsrfError::from)?;
    if ips.iter().any(|ip| is_denied(*ip, allow_loopback)) {
        return Err(SsrfError::Blocked);
    }
    let ip = *ips.first().ok_or(SsrfError::Dns)?;
    Ok(Dest {
        host: bare,
        ip,
        port,
        tls: url.scheme() == "https",
    })
}

fn is_denied(ip: IpAddr, allow_loopback: bool) -> bool {
    if allow_loopback && ip.is_loopback() {
        return false;
    }
    is_blocked_ip(ip)
}

fn lookup_host(host: &str) -> String {
    host.trim_start_matches('[')
        .trim_end_matches(']')
        .to_owned()
}

fn blocked_hostname(host: &str) -> bool {
    let h = host.trim_end_matches('.').to_ascii_lowercase();
    h == "localhost"
        || h.ends_with(".localhost")
        || h == "metadata.google.internal"
        || h.ends_with(".metadata.google.internal")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::egress::MapResolver;
    use std::collections::HashMap;
    use std::net::IpAddr;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn rejects_private_literals_and_schemes() {
        for raw in [
            "http://127.0.0.1/hook",
            "http://10.0.0.1/hook",
            "http://192.168.1.9/hook",
            "http://169.254.169.254/latest",
            "http://[::1]/hook",
            "http://[fd00::1]/hook",
        ] {
            assert_eq!(
                parse_url(raw, false).unwrap_err(),
                SsrfError::Blocked,
                "{raw}"
            );
        }
        assert_eq!(
            parse_url("file:///etc/passwd", false).unwrap_err(),
            SsrfError::Scheme
        );
        assert_eq!(
            parse_url("http://user:pass@example.com/hook", false).unwrap_err(),
            SsrfError::Userinfo
        );
        assert_eq!(
            parse_url("http://localhost/hook", false).unwrap_err(),
            SsrfError::Host
        );
        assert!(parse_url("https://hooks.example.com/gesso", false).is_ok());
        assert!(parse_url("http://127.0.0.1:9/hook", true).is_ok());
    }

    #[tokio::test]
    async fn resolved_private_address_is_blocked() {
        let mut map = HashMap::new();
        map.insert("evil.example".into(), vec![ip("169.254.169.254")]);
        let resolver = MapResolver { map };
        let url = Url::parse("https://evil.example/hook").unwrap();
        let err = resolve_dest(&url, &resolver, false).await.unwrap_err();
        assert_eq!(err, SsrfError::Blocked);
    }

    #[tokio::test]
    async fn public_resolution_is_pinned() {
        let mut map = HashMap::new();
        map.insert("hooks.example".into(), vec![ip("1.1.1.1")]);
        let resolver = MapResolver { map };
        let url = Url::parse("https://hooks.example/hook").unwrap();
        let dest = resolve_dest(&url, &resolver, false).await.unwrap();
        assert_eq!(dest.ip, ip("1.1.1.1"));
        assert!(dest.tls);
        assert_eq!(dest.port, 443);
    }
}
