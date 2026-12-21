//! In-memory per-IP token bucket. No extra crates; not shared across processes.
//!
//! IPv6 clients share a /64 key. `X-Forwarded-For` is used only when the peer
//! is `GESSO_TRUSTED_PROXY`. At cap, the least-recently-seen key is evicted.

use super::error::ApiError;
use super::AppState;
use crate::config::TrustedProxies;
use axum::extract::{ConnectInfo, FromRequestParts, Request, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, Method};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use std::collections::HashMap;
use std::convert::Infallible;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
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

pub async fn check(State(state): State<AppState>, req: Request, next: Next) -> Response {
    // The public content API has its own bucket (`api_rest::guard`).
    if req.uri().path() == "/healthz"
        || req.uri().path() == "/metrics"
        || crate::api_rest::is_public_path(req.uri().path())
    {
        return next.run(req).await;
    }
    let peer = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0.ip().to_canonical())
        .unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
    let ip = client_ip(peer, req.headers(), state.trusted_proxy.as_ref());
    // A cold editor load fetches many chunks. Those reads must not exhaust
    // the request budget for saving edits or checking the session.
    let limiter = if req.uri().path().starts_with("/editor/assets/") {
        &state.asset_limiter
    } else if public_ingest(req.method(), req.uri().path()) {
        &state.ingest_limiter
    } else {
        &state.limiter
    };
    if !limiter.allow(ip) {
        return ApiError::rate_limited().into_response();
    }
    next.run(req).await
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
}
