//! SSRF egress policy for AI provider calls.
//!
//! Production dials only the official provider hosts, over HTTPS, after DNS
//! resolution. Every resolved address must be a public unicast IP. Redirects
//! are checked the same way and followed at most once, and only when they stay
//! on the same host.
//!
//! `GESSO_AI_TEST_BASE_URL` is read from process config, never from a request.
//! It is accepted only as a loopback `http(s)` origin, and while it is set the
//! provider client talks to that origin alone.

use super::names;
pub use super::names::Feature;
#[cfg(test)]
use std::collections::HashMap;
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use url::Url;

pub const MAX_RESPONSE: usize = 64 * 1024;
const MAX_HEADER: usize = 16 * 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// Writing the request. Provider request bodies are small.
const WRITE_TIMEOUT: Duration = Duration::from_secs(15);
/// Reading the response. A model often takes 20–60s to answer.
const READ_TIMEOUT: Duration = Duration::from_secs(60);
/// Longest silence in an answer that arrives bit by bit. Some models think
/// before their first word.
const SILENCE: Duration = Duration::from_secs(120);
/// Most bytes of such an answer: a word of it comes in some 300 bytes.
const MAX_STREAM: usize = 8 * 1024 * 1024;
const MAX_REDIRECTS: u8 = 1;

pub(super) const HOSTS: &[&str] = &[
    "api.openai.com",
    "api.anthropic.com",
    "generativelanguage.googleapis.com",
    "api.mistral.ai",
    "api.groq.com",
    "api.x.ai",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EgressError {
    NotHttps,
    Userinfo,
    Host,
    Port,
    Blocked,
    Dns,
    Redirect,
    Timeout,
    TooLarge,
    Status(u16),
    Io,
    Tls,
    /// The host was not asked, because no name could be looked up. See
    /// [`super::names`].
    Busy,
}

impl std::fmt::Display for EgressError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NotHttps => "provider URL must be https",
            Self::Userinfo => "provider URL rejected",
            Self::Host => "provider host is not allowed",
            Self::Port => "provider port is not allowed",
            Self::Blocked => "provider address is not allowed",
            Self::Dns => "provider DNS lookup failed",
            Self::Redirect => "provider redirect was rejected",
            Self::Timeout => "provider request timed out",
            Self::TooLarge => "provider response is too large",
            Self::Status(_) => "provider request failed",
            Self::Io => "provider request failed",
            Self::Tls => "provider TLS handshake failed",
            Self::Busy => names::BUSY,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestBase {
    pub origin: String,
    pub host: String,
    pub port: u16,
    pub tls: bool,
}

/// Parse `GESSO_AI_TEST_BASE_URL`. Loopback only, no path, query, or userinfo.
pub fn parse_test_base(raw: &str) -> Result<TestBase, &'static str> {
    let url = Url::parse(raw).map_err(|_| "AI test base URL is not a valid URL")?;
    if url.scheme() != "http" && url.scheme() != "https" {
        return Err("AI test base URL must be http or https");
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("AI test base URL must not contain userinfo");
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err("AI test base URL must not contain a query or fragment");
    }
    let path = url.path();
    if path != "/" && !path.is_empty() {
        return Err("AI test base URL must not contain a path");
    }
    let host = url.host_str().ok_or("AI test base URL is missing a host")?;
    if host != "127.0.0.1" && host != "localhost" && host != "[::1]" && host != "::1" {
        return Err("AI test base URL must be a loopback host");
    }
    let port = url
        .port_or_known_default()
        .ok_or("AI test base URL is missing a port")?;
    let host = if host == "[::1]" || host == "::1" {
        "::1".to_owned()
    } else {
        host.to_owned()
    };
    Ok(TestBase {
        origin: format!(
            "{}://{}:{}",
            url.scheme(),
            if host == "::1" {
                "[::1]"
            } else {
                host.as_str()
            },
            port
        ),
        host,
        port,
        tls: url.scheme() == "https",
    })
}

#[derive(Clone)]
pub enum Policy {
    Production,
    Loopback(TestBase),
    /// User-configured OpenAI-compatible URL. Public HTTPS only, unless
    /// `allow_local` is set from process config (`--allow-local-ai`).
    Custom {
        allow_local: bool,
    },
    /// HTTPS to these hosts only (Turnstile, Resend). Same IP rules as production.
    Allowlist(&'static [&'static str]),
}

impl Policy {
    pub fn for_base(base: Option<&TestBase>) -> Self {
        match base {
            Some(base) => Self::Loopback(base.clone()),
            None => Self::Production,
        }
    }

    pub fn for_call(base: Option<&TestBase>, custom: bool, allow_local: bool) -> Self {
        if base.is_some() {
            return Self::for_base(base);
        }
        if custom {
            Self::Custom { allow_local }
        } else {
            Self::Production
        }
    }

    fn hosts(&self) -> Option<&[&str]> {
        match self {
            Self::Production => Some(HOSTS),
            Self::Allowlist(hosts) => Some(hosts),
            Self::Loopback(_) | Self::Custom { .. } => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Dest {
    pub host: String,
    pub ip: IpAddr,
    pub port: u16,
    pub tls: bool,
}

pub trait Resolve {
    fn lookup(
        &self,
        host: &str,
        port: u16,
    ) -> impl Future<Output = Result<Vec<IpAddr>, EgressError>> + Send;
}

pub trait Dial {
    fn exchange(
        &self,
        dest: &Dest,
        request: &[u8],
    ) -> impl Future<Output = Result<HttpReply, EgressError>> + Send;
}

/// The resolver of this computer, in the places of one feature. See
/// [`super::names`].
pub struct ResolverFor {
    feature: Feature,
    person: Option<String>,
}

impl ResolverFor {
    /// For what a feature does by itself, with hosts that are saved.
    pub fn feature(feature: Feature) -> Self {
        Self {
            feature,
            person: None,
        }
    }

    /// For a host that this person chose, and waits for.
    pub fn person(feature: Feature, person: &str) -> Self {
        Self {
            feature,
            person: Some(person.to_owned()),
        }
    }
}

impl Resolve for ResolverFor {
    async fn lookup(&self, host: &str, _port: u16) -> Result<Vec<IpAddr>, EgressError> {
        names::lookup(self.feature, self.person.as_deref(), host).await
    }
}

pub struct LiveDial;

impl Dial for LiveDial {
    async fn exchange(&self, dest: &Dest, request: &[u8]) -> Result<HttpReply, EgressError> {
        let stream = connect(dest).await?;
        if dest.tls {
            https_exchange(&dest.host, stream, request).await
        } else {
            plain_exchange(stream, request).await
        }
    }
}

async fn connect(dest: &Dest) -> Result<TcpStream, EgressError> {
    let addr = SocketAddr::new(dest.ip, dest.port);
    let stream = tokio::time::timeout(CONNECT_TIMEOUT, crate::outbound::connect(addr))
        .await
        .map_err(|_| EgressError::Timeout)?
        .map_err(broken)?;
    let _ = stream.set_nodelay(true);
    Ok(stream)
}

/// A connection that failed. People are not told why, but a failed test shows
/// what the operating system said.
pub(crate) fn broken(error: std::io::Error) -> EgressError {
    #[cfg(test)]
    eprintln!("a connection failed: {error} ({:?})", error.kind());
    tracing::debug!(%error, "a connection failed");
    EgressError::Io
}

pub struct HttpReply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpReply {
    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// POST `body` to `url`. `headers` values must already be free of CR/LF.
pub async fn post_json<R: Resolve, D: Dial>(
    url: &str,
    headers: &[(&str, &str)],
    body: &[u8],
    policy: &Policy,
    resolver: &R,
    dial: &D,
) -> Result<Vec<u8>, EgressError> {
    post(
        url,
        "application/json",
        headers,
        body,
        policy,
        resolver,
        dial,
    )
    .await
}

/// POST `body` with an explicit `Content-Type`. Header values must be CR/LF-free.
pub async fn post<R: Resolve, D: Dial>(
    url: &str,
    content_type: &str,
    headers: &[(&str, &str)],
    body: &[u8],
    policy: &Policy,
    resolver: &R,
    dial: &D,
) -> Result<Vec<u8>, EgressError> {
    if body.len() > MAX_RESPONSE {
        return Err(EgressError::TooLarge);
    }
    let mut current = Url::parse(url).map_err(|_| EgressError::Host)?;
    let mut followed = 0u8;
    loop {
        let dest = resolve_url(&current, policy, resolver).await?;
        let raw = build_request(&current, "", content_type, headers, body)?;
        let reply = dial.exchange(&dest, &raw).await?;
        if is_redirect(reply.status) {
            if followed >= MAX_REDIRECTS {
                return Err(EgressError::Redirect);
            }
            let loc = reply.header("location").ok_or(EgressError::Redirect)?;
            let next = current.join(loc).map_err(|_| EgressError::Redirect)?;
            if next.host_str() != current.host_str() || next.scheme() != current.scheme() {
                // Still classify the target so a blocked address is `Blocked`.
                return Err(classify_target(&next, policy, resolver)
                    .await
                    .err()
                    .unwrap_or(EgressError::Redirect));
            }
            classify_target(&next, policy, resolver).await?;
            current = next;
            followed += 1;
            continue;
        }
        if reply.status != 200 {
            return Err(EgressError::Status(reply.status));
        }
        return Ok(reply.body);
    }
}

async fn classify_target<R: Resolve>(
    url: &Url,
    policy: &Policy,
    resolver: &R,
) -> Result<(), EgressError> {
    let _ = resolve_url(url, policy, resolver).await?;
    Ok(())
}

async fn resolve_url<R: Resolve>(
    url: &Url,
    policy: &Policy,
    resolver: &R,
) -> Result<Dest, EgressError> {
    check_shape(url, policy)?;
    let host = url.host_str().ok_or(EgressError::Host)?.to_owned();
    let port = url.port_or_known_default().ok_or(EgressError::Port)?;
    let ips = resolver.lookup(lookup_host(&host).as_str(), port).await?;
    match policy {
        Policy::Production | Policy::Allowlist(_) => {
            if ips.iter().any(|ip| is_blocked_ip(*ip)) {
                return Err(EgressError::Blocked);
            }
        }
        Policy::Loopback(_) => {
            if ips.iter().any(|ip| !is_loopback(*ip)) {
                return Err(EgressError::Blocked);
            }
        }
        Policy::Custom { allow_local } => {
            if ips.iter().any(|ip| !custom_ip_allowed(*ip, *allow_local)) {
                return Err(EgressError::Blocked);
            }
            if url.scheme() != "https" && ips.iter().any(|ip| !is_loopback(*ip) && !is_lan(*ip)) {
                return Err(EgressError::NotHttps);
            }
        }
    }
    // `localhost` is often ::1 first, and servers there listen on 127.0.0.1.
    let here = ips.iter().find(|ip| ip.is_ipv4() && ip.is_loopback());
    let ip = *here.or(ips.first()).ok_or(EgressError::Dns)?;
    Ok(Dest {
        host: host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_owned(),
        ip,
        port,
        tls: url.scheme() == "https",
    })
}

fn lookup_host(host: &str) -> String {
    host.trim_start_matches('[')
        .trim_end_matches(']')
        .to_owned()
}

fn check_shape(url: &Url, policy: &Policy) -> Result<(), EgressError> {
    if !url.username().is_empty() || url.password().is_some() {
        return Err(EgressError::Userinfo);
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(EgressError::Userinfo);
    }
    let host = url.host_str().ok_or(EgressError::Host)?;
    let bare = lookup_host(host);
    if let Ok(ip) = bare.parse::<IpAddr>() {
        match policy {
            Policy::Production | Policy::Allowlist(_) => return Err(classify_ip_host(&bare)),
            Policy::Loopback(_) => {
                // A loopback test origin may be an IP. Any other blocked address,
                // including a redirect to the metadata service, is still refused.
                if is_blocked_ip(ip) && !is_loopback(ip) {
                    return Err(EgressError::Blocked);
                }
            }
            Policy::Custom { allow_local } => {
                if !custom_ip_allowed(ip, *allow_local) {
                    return Err(EgressError::Blocked);
                }
            }
        }
    }
    match policy {
        Policy::Production | Policy::Allowlist(_) => {
            if url.scheme() != "https" {
                return Err(EgressError::NotHttps);
            }
            if url.port_or_known_default() != Some(443) {
                return Err(EgressError::Port);
            }
            let hosts = policy.hosts().unwrap_or(&[]);
            if !hosts.contains(&host) {
                return Err(EgressError::Host);
            }
        }
        Policy::Loopback(base) => {
            if url.scheme() != if base.tls { "https" } else { "http" } {
                return Err(EgressError::NotHttps);
            }
            let bare = lookup_host(host);
            if bare != base.host || url.port_or_known_default() != Some(base.port) {
                return Err(EgressError::Host);
            }
        }
        Policy::Custom { allow_local } => {
            if url.port_or_known_default().is_none() {
                return Err(EgressError::Port);
            }
            if url.scheme() == "https" {
                // Public HTTPS custom endpoints (OpenRouter, hosted vLLM) are
                // allowed. Local HTTP is handled below.
            } else if url.scheme() == "http" {
                if !*allow_local {
                    return Err(EgressError::NotHttps);
                }
            } else {
                return Err(EgressError::NotHttps);
            }
        }
    }
    Ok(())
}

/// Metadata services of AWS and Google Cloud. ULA (`fc00::/7`) but not LAN.
const IPV6_METADATA: [Ipv6Addr; 2] = [
    Ipv6Addr::new(0xfd00, 0xec2, 0, 0, 0, 0, 0, 0x254),
    Ipv6Addr::new(0xfd20, 0xce, 0, 0, 0, 0, 0, 0x254),
];

/// Loopback and RFC1918 / IPv6 ULA. Not link-local, metadata, or CGNAT.
pub fn is_lan(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v4) => v4.is_private(),
        IpAddr::V6(v6) => (v6.segments()[0] & 0xfe00) == 0xfc00 && !IPV6_METADATA.contains(&v6),
    }
}

/// On this machine or in a private network.
pub fn is_near(ip: IpAddr) -> bool {
    is_loopback(ip) || is_lan(ip)
}

pub fn custom_ip_allowed(ip: IpAddr, allow_local: bool) -> bool {
    if is_near(ip) {
        return allow_local;
    }
    !is_blocked_ip(ip)
}

fn classify_ip_host(host: &str) -> EgressError {
    match host.parse::<IpAddr>() {
        Ok(ip) if is_blocked_ip(ip) => EgressError::Blocked,
        _ => EgressError::Host,
    }
}

fn is_redirect(status: u16) -> bool {
    matches!(status, 301 | 302 | 303 | 307 | 308)
}

pub fn is_blocked_ip(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v4) => is_blocked_v4(v4),
        IpAddr::V6(v6) => is_blocked_v6(v6),
    }
}

fn is_loopback(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v4) => v4.is_loopback(),
        IpAddr::V6(v6) => v6.is_loopback(),
    }
}

/// Everything the IANA special-purpose registry does not list as globally
/// reachable, and Azure's host service, which sits on a public address.
fn is_blocked_v4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_multicast()
        || ip.is_documentation()
        || o[0] == 0
        || o[0] == 100 && (o[1] & 0xc0) == 64
        || o[..3] == [192, 0, 0]
        || o[..3] == [192, 88, 99]
        || o[0] == 198 && (o[1] & 0xfe) == 18
        || o[0] >= 240
        || o == [168, 63, 129, 16]
}

/// Public addresses are all in 2000::/3. Loopback, link-local, unique local,
/// multicast, NAT64 and every form with an IPv4 address inside are outside it.
fn is_blocked_v6(ip: Ipv6Addr) -> bool {
    let s = ip.segments();
    (s[0] & 0xe000) != 0x2000
        // Protocol assignments, with Teredo and benchmarking: 2001::/23.
        || s[0] == 0x2001 && s[1] < 0x0200
        // Documentation: 2001:db8::/32 and 3fff::/20.
        || s[0] == 0x2001 && s[1] == 0x0db8
        || s[0] == 0x3fff && s[1] < 0x1000
        // 6to4, a tunnel to the IPv4 address in the next 32 bits.
        || s[0] == 0x2002
}

fn build_request(
    url: &Url,
    query: &'static str,
    content_type: &str,
    headers: &[(&str, &str)],
    body: &[u8],
) -> Result<Vec<u8>, EgressError> {
    if content_type
        .bytes()
        .any(|c| c == b'\r' || c == b'\n' || c == b':')
    {
        return Err(EgressError::Io);
    }
    for (name, value) in headers {
        if name.bytes().any(|c| c == b'\r' || c == b'\n' || c == b':')
            || value.bytes().any(|c| c == b'\r' || c == b'\n')
        {
            return Err(EgressError::Io);
        }
    }
    let host = url.host_str().ok_or(EgressError::Host)?;
    let port = url.port_or_known_default().ok_or(EgressError::Port)?;
    let default_port = if url.scheme() == "https" { 443 } else { 80 };
    let host_header = if port == default_port {
        host.to_owned()
    } else if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    let path = match url.query() {
        Some(_) => return Err(EgressError::Userinfo),
        None => {
            let p = url.path();
            if p.is_empty() {
                "/"
            } else {
                p
            }
        }
    };
    let mut out = format!(
        "POST {path}{query} HTTP/1.1\r\nHost: {host_header}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\nAccept-Encoding: identity\r\n",
        body.len()
    );
    for (name, value) in headers {
        out.push_str(name);
        out.push_str(": ");
        out.push_str(value);
        out.push_str("\r\n");
    }
    out.push_str("\r\n");
    let mut bytes = out.into_bytes();
    bytes.extend_from_slice(body);
    Ok(bytes)
}

async fn plain_exchange(mut stream: TcpStream, request: &[u8]) -> Result<HttpReply, EgressError> {
    write_and_read(&mut stream, request).await
}

async fn https_exchange(
    host: &str,
    stream: TcpStream,
    request: &[u8],
) -> Result<HttpReply, EgressError> {
    write_and_read(&mut secure(host, stream).await?, request).await
}

async fn secure(
    host: &str,
    stream: TcpStream,
) -> Result<tokio_rustls::client::TlsStream<TcpStream>, EgressError> {
    let name =
        rustls::pki_types::ServerName::try_from(host.to_owned()).map_err(|_| EgressError::Tls)?;
    let config = tls_config()?;
    let connector = tokio_rustls::TlsConnector::from(config);
    tokio::time::timeout(CONNECT_TIMEOUT, connector.connect(name, stream))
        .await
        .map_err(|_| EgressError::Timeout)?
        .map_err(|_| EgressError::Tls)
}

#[allow(deprecated)] // ring has no post-quantum suite; it is the TLS backend this binary uses.
pub(crate) fn tls_config() -> Result<std::sync::Arc<rustls::ClientConfig>, EgressError> {
    use std::sync::{Arc, OnceLock};
    static CONFIG: OnceLock<Arc<rustls::ClientConfig>> = OnceLock::new();
    if let Some(config) = CONFIG.get() {
        return Ok(Arc::clone(config));
    }
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])
        .map_err(|_| EgressError::Tls)?
        .with_root_certificates(roots)
        .with_no_client_auth();
    let config = Arc::new(config);
    let _ = CONFIG.set(Arc::clone(&config));
    Ok(config)
}

async fn write_and_read<S>(stream: &mut S, request: &[u8]) -> Result<HttpReply, EgressError>
where
    S: AsyncReadExt + AsyncWriteExt + Unpin,
{
    write(stream, request).await?;
    tokio::time::timeout(READ_TIMEOUT, read_message(stream))
        .await
        .map_err(|_| EgressError::Timeout)?
}

async fn write<S>(stream: &mut S, request: &[u8]) -> Result<(), EgressError>
where
    S: AsyncWriteExt + Unpin,
{
    tokio::time::timeout(WRITE_TIMEOUT, async {
        stream.write_all(request).await.map_err(broken)?;
        stream.flush().await.map_err(broken)
    })
    .await
    .map_err(|_| EgressError::Timeout)?
}

/// How the end of a body is told.
#[derive(Debug)]
enum Frame {
    /// So many bytes are still to come.
    Length(usize),
    /// Bytes left of the chunk that arrives. `None` between two of them.
    Chunked(Option<usize>),
    UntilClosed,
    Over,
}

/// An answer that is still arriving. Dropping it closes the connection, which
/// is how a request is cancelled.
pub struct Arriving {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    frame: Frame,
    /// Read, and not given out yet.
    buf: Vec<u8>,
    total: usize,
    max: usize,
    stream: Box<dyn AsyncRead + Send + Unpin>,
}

impl Arriving {
    pub fn header(&self, name: &str) -> Option<&str> {
        let mut all = self.headers.iter();
        all.find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// Take in this many bytes instead, for whoever writes them to a file.
    pub(crate) fn up_to(self, max: usize) -> Self {
        Self { max, ..self }
    }

    /// The next bytes of the body. `None` at its end.
    pub async fn next(&mut self) -> Result<Option<Vec<u8>>, EgressError> {
        loop {
            if let Some(piece) = self.take()? {
                self.total += piece.len();
                if self.total > self.max {
                    return Err(EgressError::TooLarge);
                }
                return Ok(Some(piece));
            }
            if matches!(self.frame, Frame::Over) {
                return Ok(None);
            }
            if !self.fill().await? {
                return match self.frame {
                    Frame::UntilClosed => Ok(None),
                    _ => Err(EgressError::Io),
                };
            }
        }
    }

    /// Read more. `false` when the other side has closed.
    async fn fill(&mut self) -> Result<bool, EgressError> {
        let mut tmp = [0u8; 4096];
        let read = tokio::time::timeout(SILENCE, self.stream.read(&mut tmp)).await;
        let n = read.map_err(|_| EgressError::Timeout)?.map_err(broken)?;
        self.buf.extend_from_slice(&tmp[..n]);
        Ok(n > 0)
    }

    /// What `buf` holds of the body, without how it was packed.
    fn take(&mut self) -> Result<Option<Vec<u8>>, EgressError> {
        loop {
            match &mut self.frame {
                Frame::Over => return Ok(None),
                Frame::UntilClosed => {
                    let all = std::mem::take(&mut self.buf);
                    return Ok(Some(all).filter(|all| !all.is_empty()));
                }
                Frame::Length(left) => {
                    if *left == 0 {
                        self.frame = Frame::Over;
                        return Ok(None);
                    }
                    let n = self.buf.len().min(*left);
                    *left -= n;
                    let piece: Vec<u8> = self.buf.drain(..n).collect();
                    return Ok(Some(piece).filter(|piece| !piece.is_empty()));
                }
                Frame::Chunked(None) => {
                    // The end of the chunk before stands in front of this one.
                    let from = if self.buf.starts_with(b"\r\n") { 2 } else { 0 };
                    let Some(end) = find_subsequence(&self.buf[from..], b"\r\n") else {
                        if self.buf.len() > MAX_HEADER {
                            return Err(EgressError::TooLarge);
                        }
                        return Ok(None);
                    };
                    let line = std::str::from_utf8(&self.buf[from..from + end]);
                    let line = line.map_err(|_| EgressError::Io)?;
                    let size = line.split(';').next().unwrap_or_default().trim();
                    let size = usize::from_str_radix(size, 16).map_err(|_| EgressError::Io)?;
                    self.buf.drain(..from + end + 2);
                    self.frame = match size {
                        0 => Frame::Over,
                        size => Frame::Chunked(Some(size)),
                    };
                }
                Frame::Chunked(Some(left)) => {
                    let n = self.buf.len().min(*left);
                    if n == 0 {
                        return Ok(None);
                    }
                    *left -= n;
                    if *left == 0 {
                        self.frame = Frame::Chunked(None);
                    }
                    return Ok(Some(self.buf.drain(..n).collect()));
                }
            }
        }
    }
}

/// POST `body` to `url`, and read the answer while it arrives. A provider has
/// no reason to send a request with a key somewhere else, so no redirect is
/// followed. `query` is one of ours, never from a request.
pub async fn open<R: Resolve>(
    url: &str,
    query: &'static str,
    headers: &[(&str, &str)],
    body: &[u8],
    policy: &Policy,
    resolver: &R,
) -> Result<Arriving, EgressError> {
    let url = Url::parse(url).map_err(|_| EgressError::Host)?;
    let dest = resolve_url(&url, policy, resolver).await?;
    let raw = build_request(&url, query, "application/json", headers, body)?;
    let stream = connect(&dest).await?;
    let mut stream: Box<dyn Both> = match dest.tls {
        true => Box::new(secure(&dest.host, stream).await?),
        false => Box::new(stream),
    };
    write(&mut stream, &raw).await?;
    let mut answer = Arriving {
        status: 0,
        headers: Vec::new(),
        frame: Frame::Over,
        buf: Vec::new(),
        total: 0,
        max: MAX_STREAM,
        stream: Box::new(stream),
    };
    let end = loop {
        if let Some(end) = find_subsequence(&answer.buf, b"\r\n\r\n") {
            break end;
        }
        if answer.buf.len() > MAX_HEADER {
            return Err(EgressError::TooLarge);
        }
        if !answer.fill().await? {
            return Err(EgressError::Io);
        }
    };
    (answer.status, answer.headers) = parse_head(&answer.buf[..end])?;
    answer.buf.drain(..end + 4);
    if is_redirect(answer.status) {
        let to = answer.header("location").and_then(|to| url.join(to).ok());
        let to = to.ok_or(EgressError::Redirect)?;
        // Still classify the target so a blocked address is `Blocked`.
        classify_target(&to, policy, resolver).await?;
        return Err(EgressError::Redirect);
    }
    answer.frame = match content_length(&answer.headers)? {
        Some(len) => Frame::Length(len),
        None if is_chunked(&answer.headers) => Frame::Chunked(None),
        None => Frame::UntilClosed,
    };
    Ok(answer)
}

trait Both: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Both for T {}

async fn read_message<S>(stream: &mut S) -> Result<HttpReply, EgressError>
where
    S: AsyncReadExt + Unpin,
{
    let mut buf = Vec::new();
    let mut tmp = [0u8; 2048];
    loop {
        if let Some(reply) = parse_message(&buf)? {
            return Ok(reply);
        }
        if buf.len() >= MAX_HEADER + MAX_RESPONSE {
            return Err(EgressError::TooLarge);
        }
        let n = stream.read(&mut tmp).await.map_err(broken)?;
        if n == 0 {
            return parse_message(&buf)?.ok_or(EgressError::Io);
        }
        buf.extend_from_slice(&tmp[..n]);
    }
}

fn parse_message(buf: &[u8]) -> Result<Option<HttpReply>, EgressError> {
    let Some(header_end) = find_subsequence(buf, b"\r\n\r\n") else {
        if buf.len() > MAX_HEADER {
            return Err(EgressError::TooLarge);
        }
        return Ok(None);
    };
    if header_end > MAX_HEADER {
        return Err(EgressError::TooLarge);
    }
    let (status, headers) = parse_head(&buf[..header_end])?;
    let body_so_far = &buf[header_end + 4..];
    if let Some(len) = content_length(&headers)? {
        if len > MAX_RESPONSE {
            return Err(EgressError::TooLarge);
        }
        if body_so_far.len() < len {
            return Ok(None);
        }
        return Ok(Some(HttpReply {
            status,
            headers,
            body: body_so_far[..len].to_vec(),
        }));
    }
    if is_chunked(&headers) {
        return parse_chunked(status, headers, body_so_far);
    }
    // Identity body ends when the peer closes. Incomplete until the caller
    // decides EOF. `read_message` treats a final `None` as an error, so an
    // identity body must be parsed by seeing EOF. Signal incompleteness while
    // bytes may still arrive; the EOF path below accepts what we have.
    Ok(None)
}

fn is_chunked(headers: &[(String, String)]) -> bool {
    headers.iter().any(|(k, v)| {
        k.eq_ignore_ascii_case("transfer-encoding") && v.to_ascii_lowercase().contains("chunked")
    })
}

/// Status and headers, from the bytes before the empty line.
fn parse_head(head: &[u8]) -> Result<(u16, Vec<(String, String)>), EgressError> {
    let text = std::str::from_utf8(head).map_err(|_| EgressError::Io)?;
    let mut lines = text.split("\r\n");
    let status = parse_status(lines.next().ok_or(EgressError::Io)?)?;
    let mut headers = Vec::new();
    for line in lines {
        if headers.len() >= 64 {
            return Err(EgressError::TooLarge);
        }
        let (name, value) = line.split_once(':').ok_or(EgressError::Io)?;
        headers.push((name.trim().to_owned(), value.trim().to_owned()));
    }
    Ok((status, headers))
}

fn parse_status(line: &str) -> Result<u16, EgressError> {
    let mut parts = line.split(' ');
    let version = parts.next().ok_or(EgressError::Io)?;
    if version != "HTTP/1.1" && version != "HTTP/1.0" {
        return Err(EgressError::Io);
    }
    parts
        .next()
        .ok_or(EgressError::Io)?
        .parse()
        .map_err(|_| EgressError::Io)
}

fn content_length(headers: &[(String, String)]) -> Result<Option<usize>, EgressError> {
    let mut found = None;
    for (name, value) in headers {
        if !name.eq_ignore_ascii_case("content-length") {
            continue;
        }
        if found.is_some() {
            return Err(EgressError::Io);
        }
        let n: usize = value.parse().map_err(|_| EgressError::Io)?;
        found = Some(n);
    }
    if is_chunked(headers) && found.is_some() {
        return Err(EgressError::Io);
    }
    Ok(found)
}

fn parse_chunked(
    status: u16,
    headers: Vec<(String, String)>,
    body: &[u8],
) -> Result<Option<HttpReply>, EgressError> {
    let mut rest = body;
    let mut decoded = Vec::new();
    loop {
        let Some(line_end) = find_subsequence(rest, b"\r\n") else {
            return Ok(None);
        };
        let line = std::str::from_utf8(&rest[..line_end]).map_err(|_| EgressError::Io)?;
        let size_hex = line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_hex, 16).map_err(|_| EgressError::Io)?;
        if size > MAX_RESPONSE || decoded.len() + size > MAX_RESPONSE {
            return Err(EgressError::TooLarge);
        }
        let after = line_end + 2;
        if size == 0 {
            return Ok(Some(HttpReply {
                status,
                headers,
                body: decoded,
            }));
        }
        if rest.len() < after + size + 2 {
            return Ok(None);
        }
        decoded.extend_from_slice(&rest[after..after + size]);
        if &rest[after + size..after + size + 2] != b"\r\n" {
            return Err(EgressError::Io);
        }
        rest = &rest[after + size + 2..];
    }
}

fn find_subsequence(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// Scripted resolver and dial used by unit tests.
#[cfg(test)]
pub struct MapResolver {
    pub map: HashMap<String, Vec<IpAddr>>,
}

#[cfg(test)]
impl Resolve for MapResolver {
    async fn lookup(&self, host: &str, _port: u16) -> Result<Vec<IpAddr>, EgressError> {
        self.map.get(host).cloned().ok_or(EgressError::Dns)
    }
}

/// Finds no place this many times, then answers.
#[cfg(test)]
pub struct BusyFirst(pub std::sync::atomic::AtomicUsize, pub MapResolver);

#[cfg(test)]
impl Resolve for BusyFirst {
    async fn lookup(&self, host: &str, port: u16) -> Result<Vec<IpAddr>, EgressError> {
        use std::sync::atomic::Ordering::SeqCst;
        let left = self.0.try_update(SeqCst, SeqCst, |n| n.checked_sub(1));
        match left {
            Ok(_) => Err(EgressError::Busy),
            Err(_) => self.1.lookup(host, port).await,
        }
    }
}

#[cfg(test)]
pub struct ScriptDial {
    pub replies: std::sync::Mutex<Vec<Vec<u8>>>,
    pub dials: std::sync::Mutex<Vec<Dest>>,
}

#[cfg(test)]
impl ScriptDial {
    pub fn new(replies: Vec<Vec<u8>>) -> Self {
        Self {
            replies: std::sync::Mutex::new(replies),
            dials: std::sync::Mutex::new(Vec::new()),
        }
    }

    pub fn dial_count(&self) -> usize {
        self.dials.lock().unwrap_or_else(|e| e.into_inner()).len()
    }
}

#[cfg(test)]
impl Dial for ScriptDial {
    async fn exchange(&self, dest: &Dest, _request: &[u8]) -> Result<HttpReply, EgressError> {
        self.dials
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(dest.clone());
        let mut replies = self.replies.lock().unwrap_or_else(|e| e.into_inner());
        if replies.is_empty() {
            return Err(EgressError::Io);
        }
        let raw = replies.remove(0);
        parse_scripted(&raw)
    }
}

#[cfg(test)]
fn parse_scripted(buf: &[u8]) -> Result<HttpReply, EgressError> {
    if let Some(reply) = parse_message(buf)? {
        return Ok(reply);
    }
    // No content-length and no chunked: the buffer is the whole identity body.
    let Some(header_end) = find_subsequence(buf, b"\r\n\r\n") else {
        return Err(EgressError::Io);
    };
    let header_text = std::str::from_utf8(&buf[..header_end]).map_err(|_| EgressError::Io)?;
    let mut lines = header_text.split("\r\n");
    let status = parse_status(lines.next().ok_or(EgressError::Io)?)?;
    let mut headers = Vec::new();
    for line in lines {
        let (name, value) = line.split_once(':').ok_or(EgressError::Io)?;
        headers.push((name.trim().to_owned(), value.trim().to_owned()));
    }
    Ok(HttpReply {
        status,
        headers,
        body: buf[header_end + 4..].to_vec(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn blocks_private_loopback_link_local_and_metadata() {
        for raw in [
            "127.0.0.1",
            "127.0.0.2",
            "0.0.0.0",
            "10.1.2.3",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.1.1",
            "169.254.169.254",
            "169.254.1.1",
            "100.64.0.1",
            "192.0.2.1",
            "198.51.100.1",
            "203.0.113.1",
            "224.0.0.1",
            "255.255.255.255",
            "::1",
            "::",
            "fc00::1",
            "fd00::1",
            "fd00:ec2::254",
            "fe80::1",
            "::ffff:127.0.0.1",
            "::ffff:169.254.169.254",
            "::ffff:10.0.0.1",
            "2001:db8::1",
            "2002:7f00:0001::1",
            "2002:a9fe:a9fe::1",
            "2002:0808:0808::1",
            "::127.0.0.1",
            "::169.254.169.254",
            "::8.8.8.8",
            // The rest of the special-purpose registries.
            "0.1.2.3",
            "192.0.0.1",
            "192.0.0.192",
            "::ffff:192.0.0.192",
            "192.88.99.1",
            "198.18.0.1",
            "198.19.255.255",
            "240.0.0.1",
            "168.63.129.16",
            "::ffff:168.63.129.16",
            "64:ff9b::7f00:1",
            "64:ff9b:1::1",
            "100::1",
            "100:0:0:1::1",
            "2001::1",
            "2001:2::1",
            "2001:10::1",
            "2001:20::1",
            "2001:1ff:ffff::1",
            "3fff::1",
            "3fff:fff::1",
            "5f00::1",
            "fd20:ce::254",
            "fe80::ffff",
            "febf::1",
            "fec0::1",
            "ff02::1",
        ] {
            assert!(is_blocked_ip(ip(raw)), "{raw} should be blocked");
        }
    }

    #[test]
    fn allows_public_addresses() {
        for raw in [
            "8.8.8.8",
            "1.1.1.1",
            "100.63.255.255",
            "100.128.0.1",
            "168.63.129.15",
            "192.0.1.1",
            "192.88.98.1",
            "198.17.0.1",
            "198.20.0.1",
            "223.255.255.255",
            "2606:4700:4700::1111",
            "2001:200::1",
            "2001:4860:4860::8888",
            "2a00:1450::1",
            "3ffe::1",
            "3fff:1000::1",
        ] {
            assert!(!is_blocked_ip(ip(raw)), "{raw} should be public");
        }
    }

    #[test]
    fn rejects_non_https_bad_hosts_userinfo_and_ip_literals() {
        let policy = Policy::Production;
        let bad = [
            (
                "http://api.openai.com/v1/chat/completions",
                EgressError::NotHttps,
            ),
            ("https://evil.example/v1", EgressError::Host),
            ("https://api.openai.com.evil.example/v1", EgressError::Host),
            ("https://user:pass@api.openai.com/v1", EgressError::Userinfo),
            ("https://127.0.0.1/v1", EgressError::Blocked),
            ("https://169.254.169.254/latest", EgressError::Blocked),
            ("https://[::1]/v1", EgressError::Blocked),
            ("https://api.openai.com:444/v1", EgressError::Port),
            ("https://api.openai.com/v1?x=1", EgressError::Userinfo),
        ];
        for (raw, kind) in bad {
            let url = Url::parse(raw).unwrap();
            assert_eq!(check_shape(&url, &policy), Err(kind), "{raw}");
        }
        let ok = Url::parse("https://api.openai.com/v1/chat/completions").unwrap();
        assert_eq!(check_shape(&ok, &policy), Ok(()));
    }

    #[test]
    fn ipv6_metadata_services_are_not_lan() {
        let open = Policy::Custom { allow_local: true };
        for raw in ["fd00:ec2::254", "fd20:ce::254"] {
            assert!(!is_lan(ip(raw)));
            assert!(!custom_ip_allowed(ip(raw), true));
            let url = Url::parse(&format!("http://[{raw}]/latest")).unwrap();
            assert_eq!(check_shape(&url, &open), Err(EgressError::Blocked));
        }
    }

    #[test]
    fn custom_policy_blocks_private_unless_opted_in() {
        let locked = Policy::Custom { allow_local: false };
        let open = Policy::Custom { allow_local: true };
        let ollama = Url::parse("http://127.0.0.1:11434/v1/chat/completions").unwrap();
        assert_eq!(check_shape(&ollama, &locked), Err(EgressError::Blocked));
        assert_eq!(check_shape(&ollama, &open), Ok(()));
        let lan = Url::parse("http://192.168.1.10:8000/v1/chat/completions").unwrap();
        assert_eq!(check_shape(&lan, &locked), Err(EgressError::Blocked));
        assert_eq!(check_shape(&lan, &open), Ok(()));
        let meta = Url::parse("http://169.254.169.254/latest").unwrap();
        assert_eq!(check_shape(&meta, &open), Err(EgressError::Blocked));
        let aws6 = Url::parse("http://[fd00:ec2::254]/latest").unwrap();
        assert_eq!(check_shape(&aws6, &open), Err(EgressError::Blocked));
        assert!(!is_lan(ip("fd00:ec2::254")));
        assert!(!custom_ip_allowed(ip("fd00:ec2::254"), true));
        assert!(is_lan(ip("fd00::1")));
        assert!(custom_ip_allowed(ip("fd00::1"), true));
        let public_http = Url::parse("http://openrouter.ai/api/v1/chat/completions").unwrap();
        assert_eq!(
            check_shape(&public_http, &locked),
            Err(EgressError::NotHttps)
        );
        let public = Url::parse("https://openrouter.ai/api/v1/chat/completions").unwrap();
        assert_eq!(check_shape(&public, &locked), Ok(()));
        assert!(!custom_ip_allowed(ip("169.254.169.254"), true));
        assert!(!custom_ip_allowed(ip("127.0.0.1"), false));
        assert!(custom_ip_allowed(ip("127.0.0.1"), true));
        assert!(custom_ip_allowed(ip("10.0.0.9"), true));
        assert!(custom_ip_allowed(ip("8.8.8.8"), false));
    }

    #[test]
    fn test_base_is_loopback_only() {
        assert!(parse_test_base("http://127.0.0.1:48741").is_ok());
        assert!(parse_test_base("http://localhost:9").is_ok());
        assert!(parse_test_base("http://[::1]:9").is_ok());
        assert!(parse_test_base("http://169.254.169.254/").is_err());
        assert!(parse_test_base("http://10.0.0.1:9").is_err());
        assert!(parse_test_base("https://api.openai.com").is_err());
        assert!(parse_test_base("http://127.0.0.1:9/hook").is_err());
        assert!(parse_test_base("http://user:pass@127.0.0.1:9").is_err());
        assert!(parse_test_base("file:///tmp/x").is_err());
    }

    fn resolver(pairs: &[(&str, &str)]) -> MapResolver {
        let mut map = HashMap::new();
        for (host, addr) in pairs {
            map.insert((*host).to_owned(), vec![ip(addr)]);
        }
        MapResolver { map }
    }

    fn http(status: &str, extra: &str, body: &str) -> Vec<u8> {
        format!(
            "HTTP/1.1 {status}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .into_bytes()
    }

    #[test]
    fn response_read_budget_covers_a_slow_model() {
        assert_eq!(CONNECT_TIMEOUT, Duration::from_secs(5));
        assert_eq!(READ_TIMEOUT, Duration::from_secs(60));
        assert!(READ_TIMEOUT > WRITE_TIMEOUT);
    }

    #[tokio::test]
    async fn non_200_keeps_the_provider_status() {
        for (line, code) in [
            ("401 Unauthorized", 401),
            ("403 Forbidden", 403),
            ("429 Too Many Requests", 429),
            ("500 Internal Server Error", 500),
        ] {
            let dial = ScriptDial::new(vec![http(line, "", "{}")]);
            let resolver = resolver(&[("api.openai.com", "1.1.1.1")]);
            let err = post_json(
                "https://api.openai.com/v1/chat/completions",
                &[],
                b"{}",
                &Policy::Production,
                &resolver,
                &dial,
            )
            .await
            .unwrap_err();
            assert_eq!(err, EgressError::Status(code), "{line}");
        }
    }

    #[tokio::test]
    async fn redirect_to_metadata_is_not_followed() {
        let dial = ScriptDial::new(vec![http(
            "302 Found",
            "Location: http://169.254.169.254/latest/meta-data\r\n",
            "",
        )]);
        let resolver = resolver(&[("api.openai.com", "1.1.1.1")]);
        let err = post_json(
            "https://api.openai.com/v1/chat/completions",
            &[],
            b"{}",
            &Policy::Production,
            &resolver,
            &dial,
        )
        .await
        .unwrap_err();
        assert_eq!(err, EgressError::Blocked);
        assert_eq!(dial.dial_count(), 1);
    }

    #[tokio::test]
    async fn redirect_whose_dns_is_private_is_blocked() {
        let dial = ScriptDial::new(vec![http(
            "302 Found",
            "Location: https://api.anthropic.com/v1/messages\r\n",
            "",
        )]);
        let resolver = resolver(&[
            ("api.openai.com", "1.1.1.1"),
            ("api.anthropic.com", "169.254.169.254"),
        ]);
        let err = post_json(
            "https://api.openai.com/v1/chat/completions",
            &[],
            b"{}",
            &Policy::Production,
            &resolver,
            &dial,
        )
        .await
        .unwrap_err();
        assert_eq!(err, EgressError::Blocked);
        assert_eq!(dial.dial_count(), 1);
    }

    #[tokio::test]
    async fn disallowed_host_and_non_https_do_not_dial() {
        let dial = ScriptDial::new(vec![]);
        let resolver = resolver(&[("evil.example", "1.1.1.1"), ("api.openai.com", "1.1.1.1")]);
        let err = post_json(
            "https://evil.example/v1",
            &[],
            b"{}",
            &Policy::Production,
            &resolver,
            &dial,
        )
        .await
        .unwrap_err();
        assert_eq!(err, EgressError::Host);
        let err = post_json(
            "http://api.openai.com/v1/chat/completions",
            &[],
            b"{}",
            &Policy::Production,
            &resolver,
            &dial,
        )
        .await
        .unwrap_err();
        assert_eq!(err, EgressError::NotHttps);
        assert_eq!(dial.dial_count(), 0);
    }

    #[tokio::test]
    async fn resolved_ula_and_localhost_are_blocked() {
        let dial = ScriptDial::new(vec![]);
        let loopback = resolver(&[("api.openai.com", "::1")]);
        let err = post_json(
            "https://api.openai.com/v1/chat/completions",
            &[],
            b"{}",
            &Policy::Production,
            &loopback,
            &dial,
        )
        .await
        .unwrap_err();
        assert_eq!(err, EgressError::Blocked);
        let ula = resolver(&[("api.openai.com", "fd00::1")]);
        let err = post_json(
            "https://api.openai.com/v1/chat/completions",
            &[],
            b"{}",
            &Policy::Production,
            &ula,
            &dial,
        )
        .await
        .unwrap_err();
        assert_eq!(err, EgressError::Blocked);
        assert_eq!(dial.dial_count(), 0);
    }

    #[tokio::test]
    async fn live_dial_does_not_follow_a_loopback_redirect_to_metadata() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 2048];
            let _ = tokio::time::timeout(Duration::from_secs(2), sock.read(&mut buf)).await;
            let body = "HTTP/1.1 302 Found\r\nLocation: http://169.254.169.254/latest/meta-data\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            let _ = sock.write_all(body.as_bytes()).await;
        });
        let base = parse_test_base(&format!("http://127.0.0.1:{port}")).unwrap();
        let err = post_json(
            &format!("http://127.0.0.1:{port}/v1/chat/completions"),
            &[],
            b"{}",
            &Policy::Loopback(base),
            &ResolverFor::feature(Feature::Ai),
            &LiveDial,
        )
        .await
        .unwrap_err();
        assert_eq!(err, EgressError::Blocked);
    }

    /// What asks a provider with a key follows no redirect, not even one that
    /// stays on the same host.
    #[tokio::test]
    async fn an_answer_that_arrives_bit_by_bit_follows_no_redirect() {
        for (to, refused) in [
            ("/elsewhere", EgressError::Redirect),
            ("http://169.254.169.254/latest", EgressError::Blocked),
        ] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let origin = format!("http://{}", listener.local_addr().unwrap());
            let asked = tokio::spawn(async move {
                let mut times = 0;
                let wait = Duration::from_millis(300);
                while let Ok(Ok((mut sock, _))) =
                    tokio::time::timeout(wait, listener.accept()).await
                {
                    times += 1;
                    let mut buf = [0u8; 2048];
                    let _ = sock.read(&mut buf).await;
                    let head = format!(
                        "HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\n\r\n"
                    );
                    let _ = sock.write_all(head.as_bytes()).await;
                }
                times
            });
            let answer = open(
                &format!("{origin}/v1/chat/completions"),
                "",
                &[("authorization", "Bearer sk-test")],
                b"{}",
                &Policy::Loopback(parse_test_base(&origin).unwrap()),
                &ResolverFor::feature(Feature::Ai),
            )
            .await;
            assert_eq!(answer.err(), Some(refused), "{to}");
            assert_eq!(asked.await.unwrap(), 1, "{to} was asked again");
        }
    }
}
