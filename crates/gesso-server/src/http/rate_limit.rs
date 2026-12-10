//! In-memory per-IP token bucket. No extra crates; not shared across processes.

use super::error::ApiError;
use axum::extract::{ConnectInfo, Request, State};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const MAX_BUCKETS: usize = 4096;
const IDLE: Duration = Duration::from_secs(120);

#[derive(Clone)]
pub struct RateLimiter {
    inner: Arc<Mutex<HashMap<IpAddr, Bucket>>>,
    burst: u128,
    refill_per_sec: u128,
}

struct Bucket {
    tokens: u128,
    last: Instant,
}

impl RateLimiter {
    pub fn new(burst: u32, refill_per_sec: u32) -> Self {
        Self {
            inner: Arc::new(Mutex::new(HashMap::new())),
            burst: u128::from(burst.max(1)),
            refill_per_sec: u128::from(refill_per_sec),
        }
    }

    pub fn allow(&self, ip: IpAddr) -> bool {
        let mut map = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        if map.len() >= MAX_BUCKETS {
            map.retain(|_, b| now.saturating_duration_since(b.last) < IDLE);
            if map.len() >= MAX_BUCKETS {
                // Prefer dropping idle keys; if still full, refuse this new IP.
                if !map.contains_key(&ip) {
                    return false;
                }
            }
        }
        let burst = self.burst;
        let refill = self.refill_per_sec;
        let bucket = map.entry(ip).or_insert(Bucket {
            tokens: burst,
            last: now,
        });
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
}

pub async fn check(State(limiter): State<Arc<RateLimiter>>, req: Request, next: Next) -> Response {
    if req.uri().path() == "/healthz" {
        return next.run(req).await;
    }
    let ip = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0.ip().to_canonical())
        .unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
    if !limiter.allow(ip) {
        return ApiError::rate_limited().into_response();
    }
    next.run(req).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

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
}
