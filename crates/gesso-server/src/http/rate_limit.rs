//! In-memory per-IP token buckets. No extra crates; not shared across processes.
//!
//! Reading the published site has its own large budget, apart from the strict
//! ones for the editor, sign-in, and anonymous posts. [`super::gate`] decides
//! which one a request spends, and what other websites cause has a share of
//! its own in each.
//!
//! IPv6 clients share a /64 key. `X-Forwarded-For` is used only when the peer
//! is `GESSO_TRUSTED_PROXY`. At cap, the least-recently-seen key is evicted.

use super::error::ApiError;
use super::gate::{self, Budget, Source, Verdict};
use super::{security, AppState};
use crate::config::TrustedProxies;
use axum::extract::{ConnectInfo, FromRequestParts, Request, State};
use axum::http::request::Parts;
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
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

/// The same outside a handler.
pub(crate) fn ip_of(state: &AppState, req: &Request) -> IpAddr {
    ip_behind(state.trusted_proxy.as_ref(), req)
}

/// The same before a request reaches a site.
pub(crate) fn ip_behind(proxies: Option<&TrustedProxies>, req: &Request) -> IpAddr {
    let peer = req.extensions().get::<ConnectInfo<SocketAddr>>();
    let peer = peer.map_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED), |c| {
        c.0.ip().to_canonical()
    });
    bucket_key(client_ip(peer, req.headers(), proxies))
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

const MAX_BUCKETS: usize = 8192;
const IDLE: Duration = Duration::from_secs(120);

#[derive(Clone)]
pub struct RateLimiter {
    inner: Arc<Mutex<HashMap<(IpAddr, Source), Bucket>>>,
    burst: u128,
    refill_per_sec: u128,
    max_buckets: usize,
    /// The time, for a test that stopped the clock.
    #[cfg(test)]
    stopped: Arc<Mutex<Option<Instant>>>,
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
            #[cfg(test)]
            stopped: Arc::default(),
        }
    }

    fn now(&self) -> Instant {
        #[cfg(test)]
        if let Some(at) = *self.stopped.lock().unwrap() {
            return at;
        }
        Instant::now()
    }

    /// From here on only as much time passes as a test says, however long the
    /// computer takes for what is in between.
    #[cfg(test)]
    pub(crate) fn pass_only(&self, time: Duration) {
        let now = self.now();
        *self.stopped.lock().unwrap() = Some(now + time);
    }

    /// Whose requests were counted.
    #[cfg(test)]
    pub(super) fn sources(&self) -> Vec<Source> {
        let buckets = self.inner.lock().unwrap();
        buckets.keys().map(|(_, source)| *source).collect()
    }

    pub(crate) fn allow(&self, ip: IpAddr, source: Source) -> bool {
        take_token(
            self.inner.as_ref(),
            (bucket_key(ip), source),
            self.burst,
            self.refill_per_sec,
            self.max_buckets,
            self.now(),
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
            Instant::now(),
        )
    }
}

fn take_token<K: Eq + std::hash::Hash + Clone>(
    inner: &Mutex<HashMap<K, Bucket>>,
    key: K,
    burst: u128,
    refill: u128,
    max_buckets: usize,
    now: Instant,
) -> bool {
    let mut map = inner.lock().unwrap_or_else(|e| e.into_inner());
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

pub async fn check(State(state): State<AppState>, mut req: Request, next: Next) -> Response {
    let peer = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0.ip().to_canonical())
        .unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
    if ignored_forwarder(peer, req.headers(), state.trusted_proxy.as_ref()) {
        warn_ignored_forwarder(peer);
    }
    let path = req.uri().path();
    let source = gate::source(req.headers(), &state.origin);
    let verdict = gate::decide(
        req.method(),
        req.uri(),
        req.headers(),
        source,
        &state.origin,
    );
    let limiter = match verdict {
        Verdict::Free => return next.run(req).await,
        Verdict::Foreign => {
            let kept = [(header::CACHE_CONTROL, HeaderValue::from_static("no-store"))];
            let refused = ApiError::forbidden("cross-site request blocked").into_response();
            if crate::manage::is_path(path) {
                return crate::manage::shape(refused).await;
            }
            return (kept, refused).into_response();
        }
        Verdict::Misdirected => return security::misdirected(&state.origin, gate::page(path)),
        // The public content API counts in `api_rest::guard`.
        Verdict::Count(Budget::Public) => {
            req.extensions_mut().insert(source);
            return next.run(req).await;
        }
        Verdict::SiteOnly | Verdict::Count(Budget::Site | Budget::Keys) => &state.site_limiter,
        Verdict::Count(Budget::Assets) => &state.asset_limiter,
        Verdict::Count(Budget::Forms) => &state.answer_limiter,
        Verdict::Count(Budget::Views) => &state.view_limiter,
        Verdict::Count(Budget::Editor) => &state.limiter,
    };
    let ip = client_ip(peer, req.headers(), state.trusted_proxy.as_ref());
    if limiter.allow(ip, source) {
        return match verdict {
            Verdict::SiteOnly => crate::site::page_instead(&state, req).await,
            _ => next.run(req).await,
        };
    }
    match verdict {
        Verdict::SiteOnly | Verdict::Count(Budget::Site) => busy_page(true),
        Verdict::Count(Budget::Keys) => crate::manage::busy(),
        Verdict::Count(Budget::Forms) => busy_page(false),
        // The password of a preview link is sent like an answer to a form.
        _ if crate::share::is_unlock(path) => busy_page(false),
        _ if gate::page(path) => busy_page(true),
        _ => ApiError::rate_limited().into_response(),
    }
}

/// Counts a visit to a published page as [`check`] does. `false`, and nothing is
/// counted, when it is something else or the address has used up its share.
pub(crate) fn visit_counts<B>(
    state: &AppState,
    peer: IpAddr,
    req: &axum::http::Request<B>,
) -> bool {
    let (peer, headers) = (peer.to_canonical(), req.headers());
    if ignored_forwarder(peer, headers, state.trusted_proxy.as_ref()) {
        warn_ignored_forwarder(peer);
    }
    let source = gate::source(headers, &state.origin);
    let verdict = gate::decide(req.method(), req.uri(), headers, source, &state.origin);
    let ip = client_ip(peer, headers, state.trusted_proxy.as_ref());
    verdict == Verdict::Count(Budget::Site) && state.site_limiter.allow(ip, source)
}

const BUSY: &str = "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><meta name=\"robots\" content=\"noindex\"><title>Too many requests</title><style>body{font:1rem/1.5 system-ui;margin:0;color:#202124;background:#f6f6f4}main{max-width:32rem;margin:15vh auto;padding:0 1.5rem}a{color:inherit}</style><main><h1>Too many requests</h1><p>This site received more requests from your network than it can answer right now. Wait a few seconds, then ";

/// What people see instead of the API's JSON error. Whoever came by a link
/// and tries again asks from here, and does not share a budget with what
/// other websites cause.
fn busy_page(link: bool) -> Response {
    let again = if link {
        "<a href=\"\">try again</a>."
    } else {
        "reload the page."
    };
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
    let page = Html(format!("{BUSY}{again}</p></main></html>"));
    (StatusCode::TOO_MANY_REQUESTS, headers, page).into_response()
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
    // A proxy may add a line of its own behind the one that the client sent.
    let lines = headers.get_all("x-forwarded-for");
    let value = lines.iter().next_back()?.to_str().ok()?;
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
        assert!(lim.allow(ip, Source::Here));
        assert!(lim.allow(ip, Source::Here));
        assert!(lim.allow(ip, Source::Here));
        assert!(!lim.allow(ip, Source::Here));
    }

    #[test]
    fn buckets_are_per_ip() {
        let lim = RateLimiter::new(1, 0);
        let a = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1));
        let b = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 2));
        assert!(lim.allow(a, Source::Here));
        assert!(!lim.allow(a, Source::Here));
        assert!(lim.allow(b, Source::Here));
    }

    #[test]
    fn ipv6_is_keyed_by_slash_64() {
        let lim = RateLimiter::new(1, 0);
        let a: IpAddr = "2001:db8:1::1".parse().unwrap();
        let b: IpAddr = "2001:db8:1::2".parse().unwrap();
        let c: IpAddr = "2001:db8:2::1".parse().unwrap();
        assert!(lim.allow(a, Source::Here));
        assert!(!lim.allow(b, Source::Here));
        assert!(lim.allow(c, Source::Here));
    }

    #[test]
    fn full_table_evicts_least_recently_seen() {
        let lim = RateLimiter::with_max_buckets(1, 0, 2);
        let a = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1));
        let b = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 2));
        let c = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));
        assert!(lim.allow(a, Source::Here));
        assert!(lim.allow(b, Source::Here));
        assert!(lim.allow(c, Source::Here));
        assert!(lim.allow(a, Source::Here));
        assert!(!lim.allow(c, Source::Here));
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
    fn the_last_line_is_the_one_of_the_proxy() {
        let peer: IpAddr = "192.0.2.1".parse().unwrap();
        let trusted: TrustedProxies = peer.to_string().parse().unwrap();
        let mut headers = HeaderMap::new();
        for line in ["198.51.100.7", "203.0.113.9, 10.0.0.1"] {
            headers.append("x-forwarded-for", HeaderValue::from_static(line));
        }
        let client: IpAddr = "10.0.0.1".parse().unwrap();
        assert_eq!(client_ip(peer, &headers, Some(&trusted)), client);
        // Nothing the client sent takes the place of one that says nothing.
        headers.append("x-forwarded-for", HeaderValue::from_static("unknown"));
        assert_eq!(client_ip(peer, &headers, Some(&trusted)), peer);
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
