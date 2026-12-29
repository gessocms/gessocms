//! SSRF-safe HTTP for deploy adapters. Private, loopback, link-local, and
//! metadata addresses are refused both as literals and after DNS.

use crate::ai::egress::{broken, is_blocked_ip, Dest, Dial, EgressError, HttpReply, Resolve};
use crate::ai::names;
use crate::webhooks::ssrf::{self, SsrfError};
use std::net::SocketAddr;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use url::Url;

const CONNECT: Duration = Duration::from_secs(10);
/// For the answer, counted from the end of the request.
const READ: Duration = Duration::from_secs(120);
/// Slowest upload that is still waited for.
const MIN_BYTES_PER_SEC: usize = 16 * 1024;
/// A listing of every file of a large site has to fit.
const MAX_RESPONSE: usize = 8 * 1024 * 1024;
const MAX_HEADER: usize = 16 * 1024;
pub(super) const CLOUDFLARE: &str = "api.cloudflare.com";
pub(super) const NETLIFY: &str = "api.netlify.com";
pub(crate) const PROVIDERS: &[&str] = &[CLOUDFLARE, NETLIFY];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostPolicy<'a> {
    /// Official HTTPS hosts only (Cloudflare, Netlify).
    Pin(&'a [&'a str]),
    /// User-configured URL; still blocks private/metadata IPs.
    Open,
}

#[derive(Debug)]
pub enum HttpError {
    Ssrf(SsrfError),
    Egress(EgressError),
    Timeout,
    /// The host was not asked.
    Busy,
}

impl std::fmt::Display for HttpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Ssrf(e) => write!(f, "{e}"),
            Self::Egress(e) => write!(f, "{e}"),
            Self::Timeout => f.write_str("deploy request timed out"),
            Self::Busy => f.write_str(names::BUSY),
        }
    }
}

impl From<SsrfError> for HttpError {
    fn from(e: SsrfError) -> Self {
        match e {
            SsrfError::Busy => Self::Busy,
            other => Self::Ssrf(other),
        }
    }
}

impl From<EgressError> for HttpError {
    fn from(e: EgressError) -> Self {
        match e {
            EgressError::Timeout => Self::Timeout,
            EgressError::Busy => Self::Busy,
            other => Self::Egress(other),
        }
    }
}

fn write_budget(len: usize) -> Duration {
    Duration::from_secs(30 + (len / MIN_BYTES_PER_SEC) as u64)
}

/// Longer budgets than AI prompts, so large uploads can leave the machine.
pub(crate) struct DeployDial;

impl Dial for DeployDial {
    async fn exchange(&self, dest: &Dest, request: &[u8]) -> Result<HttpReply, EgressError> {
        let addr = SocketAddr::new(dest.ip, dest.port);
        let stream = tokio::time::timeout(CONNECT, crate::outbound::connect(addr))
            .await
            .map_err(|_| EgressError::Timeout)?
            .map_err(broken)?;
        let _ = stream.set_nodelay(true);
        if dest.tls {
            let name = rustls::pki_types::ServerName::try_from(dest.host.clone())
                .map_err(|_| EgressError::Tls)?;
            let connector = tokio_rustls::TlsConnector::from(crate::ai::egress::tls_config()?);
            let mut tls = tokio::time::timeout(CONNECT, connector.connect(name, stream))
                .await
                .map_err(|_| EgressError::Timeout)?
                .map_err(|_| EgressError::Tls)?;
            write_and_read(&mut tls, request).await
        } else {
            let mut stream = stream;
            write_and_read(&mut stream, request).await
        }
    }
}

async fn write_and_read<S>(stream: &mut S, request: &[u8]) -> Result<HttpReply, EgressError>
where
    S: AsyncReadExt + AsyncWriteExt + Unpin,
{
    tokio::time::timeout(write_budget(request.len()), async {
        stream.write_all(request).await.map_err(broken)?;
        stream.flush().await.map_err(broken)?;
        Ok::<(), EgressError>(())
    })
    .await
    .map_err(|_| EgressError::Timeout)??;
    tokio::time::timeout(READ, read_message(stream))
        .await
        .map_err(|_| EgressError::Timeout)?
}

async fn read_message<S>(stream: &mut S) -> Result<HttpReply, EgressError>
where
    S: AsyncReadExt + Unpin,
{
    let mut buf = Vec::new();
    let mut tmp = vec![0u8; 16 * 1024];
    let mut wait_for = 0;
    loop {
        // Parsing starts over each time, so only do it when it can succeed.
        if buf.len() >= wait_for {
            if let Some(reply) = parse_http(&buf, false)? {
                return Ok(reply);
            }
            wait_for = expected_len(&buf);
        }
        if buf.len() >= MAX_HEADER + MAX_RESPONSE {
            return Err(EgressError::TooLarge);
        }
        let n = stream.read(&mut tmp).await.map_err(broken)?;
        if n == 0 {
            return parse_http(&buf, true)?.ok_or(EgressError::Io);
        }
        buf.extend_from_slice(&tmp[..n]);
    }
}

fn parse_http(buf: &[u8], eof: bool) -> Result<Option<HttpReply>, EgressError> {
    let Some(header_end) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
        if buf.len() > MAX_HEADER {
            return Err(EgressError::TooLarge);
        }
        return Ok(None);
    };
    let head = std::str::from_utf8(&buf[..header_end]).map_err(|_| EgressError::Io)?;
    let mut lines = head.split("\r\n");
    let status_line = lines.next().ok_or(EgressError::Io)?;
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or(EgressError::Io)?;
    let mut headers = Vec::new();
    let mut content_len = None;
    let mut chunked = false;
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let name = name.trim();
        let value = value.trim();
        if name.eq_ignore_ascii_case("content-length") {
            content_len = value.parse().ok();
        }
        chunked |= name.eq_ignore_ascii_case("transfer-encoding")
            && value.to_ascii_lowercase().contains("chunked");
        headers.push((name.to_owned(), value.to_owned()));
    }
    let body_start = header_end + 4;
    if chunked {
        return Ok(dechunk(&buf[body_start..])?.map(|body| HttpReply {
            status,
            headers,
            body,
        }));
    }
    let mut body = buf.get(body_start..).unwrap_or(&[]).to_vec();
    if matches!(status, 204 | 304) {
        body.clear();
    } else if chunked {
        match dechunk(&body)? {
            Some(whole) => body = whole,
            None => return Ok(None),
        }
    } else if let Some(n) = content_len {
        if body.len() < n {
            return Ok(None);
        }
        body.truncate(n);
    } else if !eof {
        return Ok(None);
    }
    if body.len() > MAX_RESPONSE {
        return Err(EgressError::TooLarge);
    }
    Ok(Some(HttpReply {
        status,
        headers,
        body,
    }))
}

/// How many bytes to collect before parsing again: all of them when the
/// length is known, else at least one more.
fn expected_len(buf: &[u8]) -> usize {
    let Some(head) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
        return buf.len() + 1;
    };
    let known = std::str::from_utf8(&buf[..head]).ok().and_then(|head| {
        head.split("\r\n").find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.trim()
                .eq_ignore_ascii_case("content-length")
                .then(|| value.trim().parse::<usize>().ok())?
        })
    });
    match known {
        Some(len) => (head + 4).saturating_add(len),
        // The end of a chunked body can be in the very next bytes.
        None => buf.len() + 1,
    }
}

/// Join `Transfer-Encoding: chunked` pieces. `None` until the last one is in.
fn dechunk(mut rest: &[u8]) -> Result<Option<Vec<u8>>, EgressError> {
    let mut body = Vec::new();
    loop {
        let Some(line_end) = rest.windows(2).position(|w| w == b"\r\n") else {
            return Ok(None);
        };
        let size = std::str::from_utf8(&rest[..line_end])
            .ok()
            .and_then(|line| line.split(';').next())
            .and_then(|hex| usize::from_str_radix(hex.trim(), 16).ok())
            .ok_or(EgressError::Io)?;
        if size == 0 {
            return Ok(Some(body));
        }
        if size > MAX_RESPONSE || body.len() + size > MAX_RESPONSE {
            return Err(EgressError::TooLarge);
        }
        let start = line_end + 2;
        let Some(piece) = rest.get(start..start + size + 2) else {
            return Ok(None);
        };
        if !piece.ends_with(b"\r\n") {
            return Err(EgressError::Io);
        }
        body.extend_from_slice(&piece[..size]);
        rest = &rest[start + size + 2..];
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn send_with<R: Resolve, D: crate::ai::egress::Dial>(
    url: &str,
    method: &str,
    headers: &[(&str, &str)],
    body: &[u8],
    policy: HostPolicy<'_>,
    allow_loopback: bool,
    resolver: &R,
    dial: &D,
) -> Result<HttpReply, HttpError> {
    if method
        .bytes()
        .any(|c| c == b'\r' || c == b'\n' || c == b' ')
    {
        return Err(HttpError::Egress(EgressError::Io));
    }
    let parsed = match policy {
        HostPolicy::Pin(hosts) => parse_pinned(url, hosts, allow_loopback)?,
        HostPolicy::Open => ssrf::parse_url(url, allow_loopback)?,
    };
    let dest = match policy {
        HostPolicy::Pin(_) if !allow_loopback => resolve_pinned(&parsed, resolver).await?,
        _ => ssrf::resolve_dest(&parsed, resolver, allow_loopback).await?,
    };
    let request = build_request(&parsed, method, headers, body)?;
    // Connecting can take two rounds: TCP, then TLS.
    let budget = CONNECT * 2 + write_budget(request.len()) + READ;
    let reply = tokio::time::timeout(budget, dial.exchange(&dest, &request))
        .await
        .map_err(|_| HttpError::Timeout)??;
    if reply.body.len() > MAX_RESPONSE || header_too_large(&reply) {
        return Err(HttpError::Egress(EgressError::TooLarge));
    }
    Ok(reply)
}

fn header_too_large(reply: &HttpReply) -> bool {
    reply
        .headers
        .iter()
        .fold(0usize, |n, (k, v)| n.saturating_add(k.len() + v.len()))
        > MAX_HEADER
}

fn parse_pinned(raw: &str, hosts: &[&str], allow_loopback: bool) -> Result<Url, HttpError> {
    if allow_loopback {
        return Ok(ssrf::parse_url(raw, true)?);
    }
    let url = Url::parse(raw).map_err(|_| HttpError::Ssrf(SsrfError::Host))?;
    if url.scheme() != "https" {
        return Err(HttpError::Ssrf(SsrfError::Scheme));
    }
    if !url.username().is_empty() || url.password().is_some() || url.fragment().is_some() {
        return Err(HttpError::Ssrf(SsrfError::Userinfo));
    }
    let host = url.host_str().ok_or(HttpError::Ssrf(SsrfError::Host))?;
    if !hosts.contains(&host) {
        return Err(HttpError::Ssrf(SsrfError::Host));
    }
    if url.port_or_known_default() != Some(443) {
        return Err(HttpError::Ssrf(SsrfError::Host));
    }
    Ok(url)
}

async fn resolve_pinned<R: Resolve>(url: &Url, resolver: &R) -> Result<Dest, HttpError> {
    let host = url.host_str().ok_or(HttpError::Ssrf(SsrfError::Host))?;
    let port = url
        .port_or_known_default()
        .ok_or(HttpError::Ssrf(SsrfError::Host))?;
    let ips = resolver.lookup(host, port).await?;
    if ips.iter().any(|ip| is_blocked_ip(*ip)) {
        return Err(HttpError::Ssrf(SsrfError::Blocked));
    }
    let ip = *ips.first().ok_or(HttpError::Ssrf(SsrfError::Dns))?;
    Ok(Dest {
        host: host.to_owned(),
        ip,
        port,
        tls: true,
    })
}

fn build_request(
    url: &Url,
    method: &str,
    headers: &[(&str, &str)],
    body: &[u8],
) -> Result<Vec<u8>, HttpError> {
    for (name, value) in headers {
        if name.bytes().any(|c| c == b'\r' || c == b'\n' || c == b':')
            || value.bytes().any(|c| c == b'\r' || c == b'\n')
        {
            return Err(HttpError::Egress(EgressError::Io));
        }
    }
    let host = url.host_str().ok_or(HttpError::Ssrf(SsrfError::Host))?;
    let port = url
        .port_or_known_default()
        .ok_or(HttpError::Ssrf(SsrfError::Host))?;
    let default_port = if url.scheme() == "https" { 443 } else { 80 };
    let host_header = if port == default_port {
        host.to_owned()
    } else if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    let mut path = url.path().to_owned();
    if path.is_empty() {
        path.push('/');
    }
    if let Some(q) = url.query() {
        path.push('?');
        path.push_str(q);
    }
    if path.bytes().any(|c| c == b'\r' || c == b'\n') {
        return Err(HttpError::Egress(EgressError::Io));
    }
    let mut out = format!(
        "{method} {path} HTTP/1.1\r\nHost: {host_header}\r\nContent-Length: {}\r\nConnection: close\r\nAccept-Encoding: identity\r\n",
        body.len()
    );
    if !headers
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("user-agent"))
    {
        out.push_str(concat!(
            "User-Agent: GessoCMS/",
            env!("CARGO_PKG_VERSION"),
            "\r\n"
        ));
    }
    let mut has_type = false;
    for (name, value) in headers {
        if name.eq_ignore_ascii_case("content-type") {
            has_type = true;
        }
        out.push_str(name);
        out.push_str(": ");
        out.push_str(value);
        out.push_str("\r\n");
    }
    if !has_type && !body.is_empty() {
        out.push_str("Content-Type: application/octet-stream\r\n");
    }
    out.push_str("\r\n");
    let mut bytes = out.into_bytes();
    bytes.extend_from_slice(body);
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::egress::{MapResolver, ScriptDial};
    use std::collections::HashMap;
    use std::net::IpAddr;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn pin_rejects_other_hosts_and_http() {
        let hosts = ["api.cloudflare.com"];
        assert!(parse_pinned("http://api.cloudflare.com/v4", &hosts, false).is_err());
        assert!(parse_pinned("https://evil.example/v4", &hosts, false).is_err());
        assert!(parse_pinned("https://api.cloudflare.com/client/v4", &hosts, false).is_ok());
        assert!(parse_pinned("https://169.254.169.254/latest", &hosts, false).is_err());
    }

    #[test]
    fn chunked_answers_are_joined() {
        let raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\n{\"a\r\n5;x=y\r\n\":1}\n\r\n0\r\n\r\n";
        for cut in 0..raw.len() - 4 {
            assert!(parse_http(&raw[..cut], false).unwrap().is_none(), "{cut}");
        }
        let reply = parse_http(raw, false).unwrap().unwrap();
        assert_eq!(reply.body, b"{\"a\":1}\n");
        for body in ["zz\r\n", "2\r\nabcd\r\n0\r\n\r\n"] {
            let bad = format!("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{body}");
            assert!(parse_http(bad.as_bytes(), false).is_err(), "{body:?}");
        }
    }

    #[tokio::test]
    async fn pin_blocks_private_dns() {
        let mut map = HashMap::new();
        map.insert("api.cloudflare.com".into(), vec![ip("169.254.169.254")]);
        let resolver = MapResolver { map };
        let url = Url::parse("https://api.cloudflare.com/client/v4").unwrap();
        let err = resolve_pinned(&url, &resolver).await.unwrap_err();
        assert!(matches!(err, HttpError::Ssrf(SsrfError::Blocked)));
    }

    #[tokio::test]
    async fn open_url_does_not_dial_metadata() {
        let dial = ScriptDial::new(vec![]);
        let mut map = HashMap::new();
        map.insert("evil.example".into(), vec![ip("169.254.169.254")]);
        let resolver = MapResolver { map };
        let err = send_with(
            "https://evil.example/hook",
            "POST",
            &[],
            b"{}",
            HostPolicy::Open,
            false,
            &resolver,
            &dial,
        )
        .await;
        assert!(matches!(err, Err(HttpError::Ssrf(SsrfError::Blocked))));
        assert_eq!(dial.dial_count(), 0);
    }
}
