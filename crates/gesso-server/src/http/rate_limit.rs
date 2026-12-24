//! In-memory per-IP token buckets. No extra crates; not shared across processes.
//!
//! Reading the published site has its own large budget, apart from the strict
//! ones for the editor, sign-in, and anonymous posts.
//!
//! IPv6 clients share a /64 key. `X-Forwarded-For` is used only when the peer
//! is `GESSO_TRUSTED_PROXY`. At cap, the least-recently-seen key is evicted.

use super::error::ApiError;
use super::AppState;
use crate::config::TrustedProxies;
use axum::extract::{ConnectInfo, FromRequestParts, Request, State};
use axum::http::request::Parts;
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{Html, IntoResponse, Response};
use std::collections::HashMap;
use std::convert::Infallible;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Client address as the rate limiter keys it (IPv6 /64). Shared by auth, media, import.
pub(crate) struct ClientIp(pub IpAddr);

impl FromRequestParts<AppState> for ClientIp {
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Infallible> {
        let peer = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED), |c| {
                c.0.ip().to_canonical()
            });
        Ok(ClientIp(bucket_key(client_ip(
            peer,
            &parts.headers,
            state.trusted_proxy.as_ref(),
        ))))
    }
}

/// Limits for reading the published site (flattened into [`crate::Config`]).
#[derive(Debug, Clone, clap::Args)]
pub struct SiteLimits {
    /// Requests one IP address may make at once for published pages, media
    /// and forms. Offices and phone networks share an address between many
    /// people, so keep this far above what one visitor needs.
    #[arg(long, env = "GESSO_SITE_RATE_LIMIT_BURST", default_value_t = 4000)]
    pub site_rate_limit_burst: u32,

    /// Requests per second added back to each address's budget for the
    /// published site.
    #[arg(
        long = "site-rate-limit-refill",
        env = "GESSO_SITE_RATE_LIMIT_REFILL",
        default_value_t = 1000
    )]
    pub site_rate_limit_refill_per_sec: u32,
}

impl Default for SiteLimits {
    fn default() -> Self {
        Self {
            site_rate_limit_burst: 4000,
            site_rate_limit_refill_per_sec: 1000,
        }
    }
}

const MAX_BUCKETS: usize = 4096;
const IDLE: Duration = Duration::from_secs(120);

#[derive(Clone)]
pub struct RateLimiter {
    inner: Arc<Mutex<HashMap<IpAddr, Bucket>>>,
    burst: u128,
    refill_per_sec: u128,
    max_buckets: usize,
}

struct Bucket {
    tokens: u128,
    last: Instant,
    seen: Instant,
}

impl RateLimiter {
    pub fn new(burst: u32, refill_per_sec: u32) -> Self {
        Self::with_max_buckets(burst, refill_per_sec, MAX_BUCKETS)
    }

    pub fn with_max_buckets(burst: u32, refill_per_sec: u32, max_buckets: usize) -> Self {
        Self {
            inner: Arc::new(Mutex::new(HashMap::new())),
            burst: u128::from(burst.max(1)),
            refill_per_sec: u128::from(refill_per_sec),
            max_buckets: max_buckets.max(1),
        }
    }

    pub fn allow(&self, ip: IpAddr) -> bool {
        take_token(
            self.inner.as_ref(),
            bucket_key(ip),
            self.burst,
            self.refill_per_sec,
            self.max_buckets,
        )
    }
}

/// Per-IP, per-form token bucket for hosted form posts.
#[derive(Clone)]
pub struct FormLimiter {
    inner: Arc<Mutex<HashMap<(IpAddr, String), Bucket>>>,
    burst: u128,
    refill_per_sec: u128,
    max_buckets: usize,
}

impl FormLimiter {
    pub fn new(burst: u32, refill_per_sec: u32) -> Self {
        Self {
            inner: Arc::new(Mutex::new(HashMap::new())),
            burst: u128::from(burst.max(1)),
            refill_per_sec: u128::from(refill_per_sec),
            max_buckets: MAX_BUCKETS,
        }
    }

    pub fn allow(&self, ip: IpAddr, form_id: &str) -> bool {
        take_token(
            self.inner.as_ref(),
            (bucket_key(ip), form_id.to_owned()),
            self.burst,
            self.refill_per_sec,
            self.max_buckets,
        )
    }
}

fn take_token<K: Eq + std::hash::Hash + Clone>(
    inner: &Mutex<HashMap<K, Bucket>>,
    key: K,
    burst: u128,
    refill: u128,
    max_buckets: usize,
) -> bool {
    let mut map = inner.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    if !map.contains_key(&key) && map.len() >= max_buckets {
        map.retain(|_, b| now.saturating_duration_since(b.seen) < IDLE);
        if map.len() >= max_buckets {
            if let Some(oldest) = map
                .iter()
                .min_by_key(|(_, b)| b.seen)
                .map(|(k, _)| k.clone())
            {
                map.remove(&oldest);
            }
        }
    }
    let bucket = map.entry(key).or_insert(Bucket {
        tokens: burst,
        last: now,
        seen: now,
    });
    bucket.seen = now;
    if refill > 0 {
        let elapsed = now.saturating_duration_since(bucket.last).as_nanos();
        let add = elapsed.saturating_mul(refill) / 1_000_000_000;
        if add > 0 {
            bucket.tokens = (bucket.tokens + add).min(burst);
            let used = add.saturating_mul(1_000_000_000) / refill;
            bucket.last += Duration::from_nanos(used.min(u128::from(u64::MAX)) as u64);
            if bucket.last > now {
                bucket.last = now;
            }
        }
    }
    if bucket.tokens == 0 {
        return false;
    }
    bucket.tokens -= 1;
    true
}

/// Which budget a request spends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Budget {
    /// Published pages, media and hosted forms: many visitors can share one
    /// address, and a page is many requests.
    Site,
    /// Editor scripts and styles. A cold load fetches many chunks, which must
    /// not use up the budget for saving edits or checking the session.
    Assets,
    /// Anonymous form posts and page-view reports.
    Ingest,
    /// Editor pages, sign-in, and every API call.
    Editor,
}

fn budget(method: &Method, path: &str) -> Budget {
    if path.starts_with("/editor/assets/") {
        Budget::Assets
    } else if public_ingest(method, path) {
        Budget::Ingest
    } else if matches!(*method, Method::GET | Method::HEAD) && !private(path) {
        Budget::Site
    } else {
        Budget::Editor
    }
}

fn private(path: &str) -> bool {
    path == "/editor" || path.starts_with("/editor/") || path == "/api" || path.starts_with("/api/")
}

pub async fn check(State(state): State<AppState>, req: Request, next: Next) -> Response {
    let path = req.uri().path();
    let peer = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0.ip().to_canonical())
        .unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
    if ignored_forwarder(peer, req.headers(), state.trusted_proxy.as_ref()) {
        warn_ignored_forwarder(peer);
    }
    // The public content API has its own bucket (`api_rest::guard`).
    if path == "/healthz" || path == "/metrics" || crate::api_rest::is_public_path(path) {
        return next.run(req).await;
    }
    // Before anything is counted: the visitor did not ask for this.
    if super::security::from_another_site(&req) {
        return ApiError::forbidden("cross-site request blocked").into_response();
    }
    let ip = client_ip(peer, req.headers(), state.trusted_proxy.as_ref());
    let budget = budget(req.method(), path);
    let limiter = match budget {
        Budget::Site => &state.site_limiter,
        Budget::Assets => &state.asset_limiter,
        Budget::Ingest => &state.ingest_limiter,
        Budget::Editor => &state.limiter,
    };
    if !limiter.allow(ip) {
        let visitor = budget == Budget::Site || path.starts_with("/forms/");
        return if visitor {
            busy_page()
        } else {
            ApiError::rate_limited().into_response()
        };
    }
    next.run(req).await
}

const BUSY: &str = "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><meta name=\"robots\" content=\"noindex\"><title>Too many requests</title><style>body{font:1rem/1.5 system-ui;margin:0;color:#202124;background:#f6f6f4}main{max-width:32rem;margin:15vh auto;padding:0 1.5rem}</style><main><h1>Too many requests</h1><p>This site received more requests from your network than it can answer right now. Wait a few seconds, then reload the page.</p></main></html>";

/// What a visitor sees instead of the API's JSON error.
fn busy_page() -> Response {
    let headers = [
        (header::RETRY_AFTER, HeaderValue::from_static("5")),
        (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
        (
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(
                "default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
            ),
        ),
    ];
    (StatusCode::TOO_MANY_REQUESTS, headers, Html(BUSY)).into_response()
}

/// A proxy says who the client is, but it is not one we were told to trust.
fn ignored_forwarder(
    peer: IpAddr,
    headers: &HeaderMap,
    trusted_proxy: Option<&TrustedProxies>,
) -> bool {
    headers.contains_key("x-forwarded-for") && !trusted_proxy.is_some_and(|p| p.contains(peer))
}

fn warn_ignored_forwarder(peer: IpAddr) {
    static WARNED: AtomicBool = AtomicBool::new(false);
    if WARNED.swap(true, Ordering::Relaxed) {
        return;
    }
    tracing::warn!(
        %peer,
        "X-Forwarded-For from {peer} is ignored because GESSO_TRUSTED_PROXY does not include it. \
         If {peer} is your reverse proxy, every visitor now shares one rate limit and one address \
         in the logs: add its address or network to GESSO_TRUSTED_PROXY and restart. If it is not, \
         ignore this. It is reported once."
    );
}

fn public_ingest(method: &Method, path: &str) -> bool {
    *method == Method::POST
        && path
            .strip_prefix("/forms/")
            .or_else(|| path.strip_prefix("/metrics/"))
            .is_some_and(|id| !id.is_empty() && !id.contains('/'))
}

pub(crate) fn bucket_key(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(v6) => IpAddr::V6(Ipv6Addr::from(u128::from(v6) & (u128::MAX << 64))),
        v4 => v4,
    }
}

pub(crate) fn client_ip(
    peer: IpAddr,
    headers: &HeaderMap,
    trusted_proxy: Option<&TrustedProxies>,
) -> IpAddr {
    if trusted_proxy.is_some_and(|p| p.contains(peer)) {
        if let Some(ip) = forwarded_client(headers) {
            return ip;
        }
    }
    peer
}

fn forwarded_client(headers: &HeaderMap) -> Option<IpAddr> {
    let value = headers.get("x-forwarded-for")?.to_str().ok()?;
    let last = value.rsplit(',').next()?.trim();
    last.parse::<IpAddr>().ok().map(|ip| ip.to_canonical())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    #[test]
    fn burst_then_429() {
        let lim = RateLimiter::new(3, 0);
        let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
        assert!(lim.allow(ip));
        assert!(lim.allow(ip));
        assert!(lim.allow(ip));
        assert!(!lim.allow(ip));
    }

    #[test]
    fn buckets_are_per_ip() {
        let lim = RateLimiter::new(1, 0);
        let a = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1));
        let b = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 2));
        assert!(lim.allow(a));
        assert!(!lim.allow(a));
        assert!(lim.allow(b));
    }

    #[test]
    fn ipv6_is_keyed_by_slash_64() {
        let lim = RateLimiter::new(1, 0);
        let a: IpAddr = "2001:db8:1::1".parse().unwrap();
        let b: IpAddr = "2001:db8:1::2".parse().unwrap();
        let c: IpAddr = "2001:db8:2::1".parse().unwrap();
        assert!(lim.allow(a));
        assert!(!lim.allow(b));
        assert!(lim.allow(c));
    }

    #[test]
    fn full_table_evicts_least_recently_seen() {
        let lim = RateLimiter::with_max_buckets(1, 0, 2);
        let a = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1));
        let b = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 2));
        let c = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));
        assert!(lim.allow(a));
        assert!(lim.allow(b));
        assert!(lim.allow(c));
        assert!(lim.allow(a));
        assert!(!lim.allow(c));
    }

    #[test]
    fn form_limiter_is_per_ip_and_form() {
        let lim = FormLimiter::new(1, 0);
        let a = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1));
        assert!(lim.allow(a, "one"));
        assert!(!lim.allow(a, "one"));
        assert!(lim.allow(a, "two"));
    }

    #[test]
    fn xff_is_ignored_unless_peer_is_trusted() {
        let mut headers = HeaderMap::new();
        headers.insert(
            "x-forwarded-for",
            HeaderValue::from_static("203.0.113.9, 10.0.0.1"),
        );
        let peer = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));
        let client = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1));
        assert_eq!(client_ip(peer, &headers, None), peer);
        let trusted: TrustedProxies = peer.to_string().parse().unwrap();
        assert_eq!(client_ip(peer, &headers, Some(&trusted)), client);
        let other: TrustedProxies = "192.0.2.2".parse().unwrap();
        assert_eq!(client_ip(peer, &headers, Some(&other)), peer);
        let cidr: TrustedProxies = "192.0.2.0/24".parse().unwrap();
        assert_eq!(client_ip(peer, &headers, Some(&cidr)), client);
    }

    #[test]
    fn reading_the_site_never_spends_the_editors_budget() {
        for path in [
            "/",
            "/about/",
            "/style.css",
            "/media/ab.jpg",
            "/media/fonts/ab.woff2",
            "/sitemap.xml",
            "/forms/abc",
            "/editorial/",
            "/apiary/",
        ] {
            assert_eq!(budget(&Method::GET, path), Budget::Site, "{path}");
            assert_eq!(budget(&Method::HEAD, path), Budget::Site, "{path}");
        }
        assert_eq!(budget(&Method::GET, "/editor/assets/a.js"), Budget::Assets);
        for path in ["/forms/abc", "/metrics/abc"] {
            assert_eq!(budget(&Method::POST, path), Budget::Ingest);
        }
        for (method, path) in [
            (Method::GET, "/editor/"),
            (Method::GET, "/editor"),
            (Method::GET, "/api/auth/status"),
            (Method::GET, "/api/editor/sites"),
            (Method::POST, "/api/auth/login"),
            (Method::PUT, "/api/editor/sites/a/appearance"),
            (Method::POST, "/about/"),
            (Method::DELETE, "/media/ab.jpg"),
        ] {
            assert_eq!(budget(&method, path), Budget::Editor, "{method} {path}");
        }
    }

    #[test]
    fn an_untrusted_forwarder_is_noticed() {
        let peer: IpAddr = "172.18.0.4".parse().unwrap();
        let mut headers = HeaderMap::new();
        assert!(!ignored_forwarder(peer, &headers, None));
        headers.insert("x-forwarded-for", HeaderValue::from_static("203.0.113.9"));
        assert!(ignored_forwarder(peer, &headers, None));
        let loopback: TrustedProxies = "127.0.0.1".parse().unwrap();
        assert!(ignored_forwarder(peer, &headers, Some(&loopback)));
        let docker: TrustedProxies = "127.0.0.1,172.16.0.0/12".parse().unwrap();
        assert!(!ignored_forwarder(peer, &headers, Some(&docker)));
    }
}
