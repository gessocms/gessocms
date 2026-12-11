//! SSRF checks for optional remote-asset fetches.
//!
//! Import does not fetch remote URLs by default. If a caller opts in, every
//! URL must pass [`url_allowed`]: HTTPS only, no credentials, no private,
//! loopback, or link-local hosts (including IP literals).

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EgressError {
    NotHttps,
    Credentials,
    Host,
    Port,
}

/// True when `url` is safe to fetch: `https://` public host, no userinfo,
/// default HTTPS port only.
pub fn url_allowed(url: &str) -> Result<(), EgressError> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| {
            if url.len() >= 8 && url.as_bytes()[..8].eq_ignore_ascii_case(b"https://") {
                Some(&url[8..])
            } else {
                None
            }
        })
        .ok_or(EgressError::NotHttps)?;
    if rest.is_empty() || rest.contains('@') {
        return Err(if rest.contains('@') {
            EgressError::Credentials
        } else {
            EgressError::Host
        });
    }
    let hostport = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let (host, port) = split_host_port(hostport).ok_or(EgressError::Host)?;
    if let Some(p) = port {
        if p != 443 {
            return Err(EgressError::Port);
        }
    }
    if !host_allowed(host) {
        return Err(EgressError::Host);
    }
    Ok(())
}

/// Remote assets are never fetched on the default path. The warning names
/// whether the URL would also fail the SSRF allowlist.
pub fn remote_skip_detail(url: &str) -> String {
    match url_allowed(url) {
        Ok(()) => format!("{url} (not fetched)"),
        Err(_) => format!("{url} (blocked)"),
    }
}

/// Hostnames and IP literals that must never be fetched.
pub fn host_allowed(host: &str) -> bool {
    let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty()
        || host == "localhost"
        || host.ends_with(".localhost")
        || host.ends_with(".local")
    {
        return false;
    }
    if host == "metadata.google.internal" {
        return false;
    }
    if let Some(ip) = parse_ip(&host) {
        return ip_public(ip);
    }
    host.bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
        && host.contains('.')
}

fn split_host_port(hostport: &str) -> Option<(&str, Option<u16>)> {
    if let Some(rest) = hostport.strip_prefix('[') {
        let (host, after) = rest.split_once(']')?;
        if after.is_empty() {
            return Some((host, None));
        }
        let port = after.strip_prefix(':')?.parse().ok()?;
        return Some((host, Some(port)));
    }
    match hostport.rsplit_once(':') {
        Some((h, p)) if !h.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) => {
            Some((h, Some(p.parse().ok()?)))
        }
        _ => Some((hostport, None)),
    }
}

fn parse_ip(host: &str) -> Option<IpAddr> {
    if let Ok(v4) = host.parse::<Ipv4Addr>() {
        return Some(IpAddr::V4(v4));
    }
    host.parse::<Ipv6Addr>().ok().map(IpAddr::V6)
}

fn ip_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            !(v.is_private()
                || v.is_loopback()
                || v.is_link_local()
                || v.is_unspecified()
                || v.is_broadcast()
                || v.is_multicast()
                || v.octets()[0] == 0
                || (v.octets()[0] == 169 && v.octets()[1] == 254)
                || (v.octets()[0] == 100 && (v.octets()[1] & 0b1100_0000) == 64))
        }
        IpAddr::V6(v) => {
            !(v.is_loopback()
                || v.is_unspecified()
                || v.is_multicast()
                || v.is_unique_local()
                || v.segments()[0] & 0xffc0 == 0xfe80
                || v.to_ipv4_mapped()
                    .is_some_and(|m| !ip_public(IpAddr::V4(m))))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn https_public_host_is_allowed() {
        url_allowed("https://cdn.example.com/a.png").unwrap();
        url_allowed("HTTPS://CDN.EXAMPLE.COM/a.png").unwrap();
        url_allowed("https://cdn.example.com:443/a.png").unwrap();
    }

    #[test]
    fn http_and_file_are_rejected() {
        assert_eq!(
            url_allowed("http://example.com/a"),
            Err(EgressError::NotHttps)
        );
        assert_eq!(
            url_allowed("file:///etc/passwd"),
            Err(EgressError::NotHttps)
        );
        assert_eq!(
            url_allowed("https://user:pass@example.com/"),
            Err(EgressError::Credentials)
        );
        assert_eq!(
            url_allowed("https://example.com:8443/"),
            Err(EgressError::Port)
        );
    }

    #[test]
    fn private_and_loopback_ips_are_rejected() {
        for url in [
            "https://127.0.0.1/x",
            "https://10.0.0.1/x",
            "https://192.168.1.1/x",
            "https://172.16.0.1/x",
            "https://169.254.169.254/latest",
            "https://100.64.0.1/x",
            "https://[::1]/x",
            "https://[fe80::1]/x",
            "https://[fc00::1]/x",
            "https://localhost/x",
            "https://foo.local/x",
        ] {
            assert_eq!(url_allowed(url), Err(EgressError::Host), "{url}");
        }
    }

    #[test]
    fn mapped_ipv6_loopback_is_rejected() {
        assert_eq!(
            url_allowed("https://[::ffff:127.0.0.1]/x"),
            Err(EgressError::Host)
        );
    }
}
