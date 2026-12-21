//! Asynchronous HMAC-signed delivery with timeout and bounded retries.

use super::crypto::{self, Sealed};
use super::ssrf::{self, SsrfError};
use super::Event;
use crate::ai::egress::{Dial, LiveDial, Resolve, SystemResolver};
use crate::http::AppState;
use gesso_db::webhooks::{self, Webhook};
use serde_json::{json, Value};
use std::time::Duration;
use url::Url;

const MAX_ATTEMPTS: i64 = 3;
const ATTEMPT_TIMEOUT: Duration = Duration::from_secs(10);
const BACKOFF_MS: [u64; 2] = [200, 800];

#[derive(Debug)]
pub enum DeliverError {
    Ssrf(SsrfError),
    Crypto,
    Db,
    Io,
    Tls,
    Timeout,
    TooLarge,
}

impl std::fmt::Display for DeliverError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Ssrf(e) => return write!(f, "{e}"),
            Self::Crypto => "webhook secret could not be opened",
            Self::Db => "database error",
            Self::Io => "webhook request failed",
            Self::Tls => "webhook TLS handshake failed",
            Self::Timeout => "webhook request timed out",
            Self::TooLarge => "webhook payload is too large",
        })
    }
}

impl From<SsrfError> for DeliverError {
    fn from(err: SsrfError) -> Self {
        Self::Ssrf(err)
    }
}

impl From<gesso_db::DbError> for DeliverError {
    fn from(_: gesso_db::DbError) -> Self {
        Self::Db
    }
}

pub async fn dispatch(state: &AppState, event: Event) -> Result<(), DeliverError> {
    let name = event.name();
    let hooks = webhooks::list_enabled(&state.pool).await?;
    for hook in hooks {
        if !subscribes(&hook.events, name) {
            continue;
        }
        if let Err(err) = deliver_one(state, &hook, &event, MAX_ATTEMPTS).await {
            tracing::warn!(
                error = %err,
                webhook_id = %hook.id,
                event = name,
                "webhook delivery failed"
            );
        }
    }
    Ok(())
}

fn subscribes(events_json: &str, name: &str) -> bool {
    serde_json::from_str::<Vec<String>>(events_json)
        .ok()
        .is_some_and(|ev| ev.iter().any(|e| e == name))
}

/// Send one signed ping even if the webhook is paused. One attempt, no backoff.
pub async fn deliver_test(
    state: &AppState,
    hook: &Webhook,
) -> Result<gesso_db::webhooks::Delivery, DeliverError> {
    deliver_one(state, hook, &Event::Test, 1).await?;
    webhooks::list_deliveries(&state.pool, &hook.id)
        .await?
        .into_iter()
        .next()
        .ok_or(DeliverError::Db)
}

async fn deliver_one(
    state: &AppState,
    hook: &Webhook,
    event: &Event,
    attempts_cap: i64,
) -> Result<(), DeliverError> {
    let delivery = webhooks::insert_delivery(&state.pool, &hook.id, event.name()).await?;
    let body = payload(event, &delivery.id);
    let raw = serde_json::to_vec(&body).map_err(|_| DeliverError::Io)?;
    if raw.len() > 64 * 1024 {
        return Err(DeliverError::TooLarge);
    }
    let secret = open_secret(state, hook)?;
    let signature = crypto::signature_header(&secret, &raw);
    let allow_loopback = state.webhook_test_allow_loopback;
    let url = ssrf::parse_url(&hook.url, allow_loopback)?;
    let mut last_code: Option<i64> = None;
    let mut last_err: Option<String> = None;
    let mut attempts = 0i64;
    let cap = attempts_cap.clamp(1, MAX_ATTEMPTS);
    for attempt in 1..=cap {
        attempts = attempt;
        match post_once(&url, event.name(), &signature, &raw, allow_loopback).await {
            Ok(code) => {
                last_code = Some(i64::from(code));
                if (200..300).contains(&code) {
                    finish(
                        state,
                        hook,
                        &delivery.id,
                        "success",
                        last_code,
                        None,
                        attempts,
                    )
                    .await?;
                    return Ok(());
                }
                last_err = Some(format!("status {code}"));
                if !retryable_status(code) {
                    break;
                }
            }
            Err(DeliverError::Ssrf(e)) => {
                last_err = Some(e.to_string());
                finish(
                    state,
                    hook,
                    &delivery.id,
                    "failed",
                    None,
                    last_err.as_deref(),
                    attempts,
                )
                .await?;
                return Err(DeliverError::Ssrf(e));
            }
            Err(err) => {
                last_err = Some(err.to_string());
                if attempt == cap {
                    break;
                }
            }
        }
        if attempt < cap {
            if let Some(&ms) = BACKOFF_MS.get((attempt as usize).saturating_sub(1)) {
                tokio::time::sleep(Duration::from_millis(ms)).await;
            }
        }
    }
    finish(
        state,
        hook,
        &delivery.id,
        "failed",
        last_code,
        last_err.as_deref(),
        attempts,
    )
    .await?;
    Ok(())
}

async fn finish(
    state: &AppState,
    hook: &Webhook,
    id: &str,
    status: &str,
    code: Option<i64>,
    error: Option<&str>,
    attempts: i64,
) -> Result<(), DeliverError> {
    webhooks::finish_delivery(&state.pool, id, status, code, error, attempts).await?;
    webhooks::prune_deliveries(&state.pool, &hook.id).await?;
    Ok(())
}

fn open_secret(state: &AppState, hook: &Webhook) -> Result<String, DeliverError> {
    let server = state
        .secret
        .as_ref()
        .and_then(|s| s.expose())
        .filter(|s| s.len() >= 16)
        .ok_or(DeliverError::Crypto)?;
    let sealed = Sealed::from_stored(&hook.nonce, hook.ciphertext.clone())
        .map_err(|_| DeliverError::Crypto)?;
    crypto::open(server, &hook.id, &sealed).map_err(|_| DeliverError::Crypto)
}

async fn post_once(
    url: &Url,
    event: &str,
    signature: &str,
    body: &[u8],
    allow_loopback: bool,
) -> Result<u16, DeliverError> {
    post_once_with(
        url,
        event,
        signature,
        body,
        allow_loopback,
        &SystemResolver,
        &LiveDial,
    )
    .await
}

pub(crate) async fn post_once_with<R: Resolve, D: Dial>(
    url: &Url,
    event: &str,
    signature: &str,
    body: &[u8],
    allow_loopback: bool,
    resolver: &R,
    dial: &D,
) -> Result<u16, DeliverError> {
    let dest = ssrf::resolve_dest(url, resolver, allow_loopback).await?;
    let request = build_request(url, event, signature, body)?;
    let reply = tokio::time::timeout(ATTEMPT_TIMEOUT, dial.exchange(&dest, &request))
        .await
        .map_err(|_| DeliverError::Timeout)?
        .map_err(|e| match e {
            crate::ai::egress::EgressError::Timeout => DeliverError::Timeout,
            crate::ai::egress::EgressError::Tls => DeliverError::Tls,
            crate::ai::egress::EgressError::TooLarge => DeliverError::TooLarge,
            crate::ai::egress::EgressError::Blocked => DeliverError::Ssrf(SsrfError::Blocked),
            _ => DeliverError::Io,
        })?;
    Ok(reply.status)
}

fn build_request(
    url: &Url,
    event: &str,
    signature: &str,
    body: &[u8],
) -> Result<Vec<u8>, DeliverError> {
    for value in [event, signature] {
        if value.bytes().any(|c| c == b'\r' || c == b'\n') {
            return Err(DeliverError::Io);
        }
    }
    let host = url.host_str().ok_or(DeliverError::Io)?;
    let port = url.port_or_known_default().ok_or(DeliverError::Io)?;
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
        return Err(DeliverError::Io);
    }
    let mut out = format!(
        "POST {path} HTTP/1.1\r\nHost: {host_header}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\nAccept-Encoding: identity\r\nUser-Agent: GessoCMS/0.0.1\r\nX-Gesso-Signature-256: {signature}\r\nX-Gesso-Event: {event}\r\n\r\n",
        body.len()
    )
    .into_bytes();
    out.extend_from_slice(body);
    Ok(out)
}

fn retryable_status(code: u16) -> bool {
    matches!(code, 408 | 429) || (500..600).contains(&code)
}

fn payload(event: &Event, delivery_id: &str) -> Value {
    json!({
        "id": delivery_id,
        "event": event.name(),
        "at": gesso_db::now_ms(),
        "data": event.data(),
    })
}
