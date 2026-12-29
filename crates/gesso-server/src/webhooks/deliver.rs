//! The delivery worker: signed requests with a timeout, retried with growing
//! delays until the receiver accepts them.

use super::address;
use super::crypto::{self, Sealed};
use super::ssrf::{self, SsrfError};
use super::Event;
use crate::ai::egress::{Dial, Feature, LiveDial, Resolve, ResolverFor};
use crate::alarm::Alarm;
use crate::config::Secret;
use crate::http::AppState;
use crate::secretbox::Purpose;
use gesso_db::webhooks::{self, Delivery, NewDelivery, Outcome, Webhook};
use std::collections::HashMap;
use std::sync::{Arc, Weak};
use std::time::Duration;
use tokio::sync::Notify;
use tokio::task::JoinSet;
use url::Url;

const ATTEMPT_TIMEOUT: Duration = Duration::from_secs(10);
/// DNS plus one attempt. The lease outlasts it, so a send is never repeated
/// while it still runs.
const SEND_TIMEOUT: Duration = Duration::from_secs(30);
const LEASE_MS: i64 = 120_000;
/// Wait before each retry: nine attempts over about fifteen hours.
const RETRY_AFTER_SECS: [i64; 8] = [10, 60, 300, 900, 3600, 7200, 14_400, 28_800];
/// Webhooks served at the same time.
pub(crate) const MAX_PARALLEL: usize = 8;
/// When a receiver is tried whose name could not be looked up yet.
const NOT_ASKED_MS: i64 = 5_000;

#[derive(Debug)]
pub enum DeliverError {
    Ssrf(SsrfError),
    Crypto,
    Db,
    /// Others wrote for too long.
    Busy,
    Io,
    Tls,
    Timeout,
    TooLarge,
    /// The receiver was not asked.
    NotAsked,
}

impl std::fmt::Display for DeliverError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Ssrf(e) => return write!(f, "{e}"),
            Self::Crypto => "webhook secret could not be opened",
            Self::Db => "database error",
            Self::Busy => "the database is busy",
            Self::Io => "webhook request failed",
            Self::Tls => "webhook TLS handshake failed",
            Self::Timeout => "webhook request timed out",
            Self::TooLarge => "webhook reply is too large",
            Self::NotAsked => crate::ai::names::BUSY,
        })
    }
}

impl DeliverError {
    /// Trouble that another attempt cannot fix.
    fn permanent(&self) -> bool {
        match self {
            Self::Ssrf(e) => !matches!(e, SsrfError::Dns | SsrfError::Timeout),
            Self::Crypto => true,
            _ => false,
        }
    }
}

impl From<SsrfError> for DeliverError {
    fn from(err: SsrfError) -> Self {
        match err {
            SsrfError::Busy => Self::NotAsked,
            err => Self::Ssrf(err),
        }
    }
}

impl From<gesso_db::DbError> for DeliverError {
    fn from(err: gesso_db::DbError) -> Self {
        match err {
            gesso_db::DbError::Busy | gesso_db::DbError::Shut => Self::Busy,
            _ => Self::Db,
        }
    }
}

/// What a send needs. It does not hold [`AppState`], which owns the signal that
/// tells the worker to stop.
struct Sender {
    pool: sqlx::SqlitePool,
    secret: Option<Secret>,
    allow_loopback: bool,
}

impl Sender {
    fn new(state: &AppState) -> Self {
        Self {
            pool: state.pool.clone(),
            secret: state.secret.clone(),
            allow_loopback: state.webhook_test_allow_loopback,
        }
    }
}

/// Held by the server and rung when it goes, so that the worker ends with it.
#[derive(Default)]
pub(crate) struct Lifeline(Arc<Notify>);

impl Lifeline {
    pub(super) fn ring(&self) {
        self.0.notify_one();
    }
}

impl Drop for Lifeline {
    fn drop(&mut self) {
        self.ring();
    }
}

/// Send queued deliveries until the last [`AppState`] is dropped.
pub(crate) fn spawn_worker(state: &AppState) {
    let sender = Arc::new(Sender::new(state));
    let alarm = Alarm::new(&state.pool, &["webhook_deliveries", "webhooks"]);
    let bell = Arc::clone(&state.webhook_wake.0);
    let server = Arc::downgrade(&state.webhook_wake);
    tokio::spawn(run(sender, alarm, bell, server));
}

async fn run(sender: Arc<Sender>, alarm: Alarm, bell: Arc<Notify>, server: Weak<Lifeline>) {
    let mut sends = JoinSet::new();
    let mut busy = HashMap::new();
    while server.strong_count() > 0 {
        let mut trouble = false;
        while busy.len() < MAX_PARALLEL {
            let hooks: Vec<String> = busy.values().cloned().collect();
            match webhooks::claim(&sender.pool, &hooks, gesso_db::now_ms(), LEASE_MS).await {
                Ok(Some(delivery)) => {
                    let hook = delivery.webhook_id.clone();
                    let sender = sender.clone();
                    let task = sends.spawn(async move {
                        let names = ResolverFor::feature(Feature::Webhooks);
                        if let Err(error) = sender.attempt(&names, &delivery, false).await {
                            tracing::warn!(
                                %error,
                                webhook_id = %delivery.webhook_id,
                                event = %delivery.event,
                                "webhook delivery failed"
                            );
                        }
                    });
                    busy.insert(task.id(), hook);
                }
                Ok(None) => break,
                Err(error) => {
                    tracing::error!(%error, "reading the webhook queue failed");
                    trouble = true;
                    break;
                }
            }
        }
        let hooks: Vec<String> = busy.values().cloned().collect();
        let due = match webhooks::next_due(&sender.pool, &hooks).await {
            Ok(due) if !trouble => due,
            // Try again soon.
            _ => Some(gesso_db::now_ms()),
        };
        tokio::select! {
            Some(done) = sends.join_next_with_id() => {
                let task = match done {
                    Ok((task, ())) => task,
                    Err(error) => error.id(),
                };
                busy.remove(&task);
            }
            () = bell.notified() => {}
            () = alarm.wait(due) => {}
        }
    }
}

/// Send one signed ping even if the webhook is paused. One attempt, no retry.
pub async fn deliver_test(
    state: &AppState,
    person: &str,
    hook: &Webhook,
) -> Result<Delivery, DeliverError> {
    let id = gesso_core::content::new_id();
    // Due only after a lease, so the worker leaves this one alone.
    let due = gesso_db::now_ms() + LEASE_MS;
    let mut turn = gesso_db::turn(&state.pool).await?;
    let payload = Event::Test.body(&mut turn, hook.format, &id, Event::Test.name());
    let payload = payload.await?;
    webhooks::enqueue(
        &mut turn,
        NewDelivery {
            id: &id,
            webhook_id: &hook.id,
            event: Event::Test.name(),
            payload: &payload,
            due,
            redelivery_of: None,
            held_for: None,
        },
    )
    .await?;
    drop(turn);
    if let Some(delivery) = webhooks::claim_one(&state.pool, &id, due, LEASE_MS).await? {
        let names = ResolverFor::person(Feature::Webhooks, person);
        Sender::new(state).attempt(&names, &delivery, true).await?;
    }
    webhooks::delivery(&state.pool, &hook.id, &id)
        .await?
        .ok_or(DeliverError::Db)
}

/// What to do after attempt number `attempts`, or `None` to stop.
fn next_attempt(attempts: i64, now: i64) -> Option<i64> {
    let index = usize::try_from(attempts.saturating_sub(1)).ok()?;
    RETRY_AFTER_SECS.get(index).map(|secs| now + secs * 1000)
}

impl Sender {
    /// Make one attempt and store how it ended. An error means the request was
    /// refused before it left this server.
    async fn attempt(
        &self,
        names: &ResolverFor,
        delivery: &Delivery,
        last: bool,
    ) -> Result<(), DeliverError> {
        let Some(hook) = webhooks::get(&self.pool, &delivery.webhook_id).await? else {
            return Ok(());
        };
        let sent = tokio::time::timeout(SEND_TIMEOUT, self.send(names, &hook, delivery))
            .await
            .unwrap_or(Err(DeliverError::Timeout));
        if matches!(sent, Err(DeliverError::NotAsked)) {
            let again = (!last).then(|| gesso_db::now_ms() + NOT_ASKED_MS);
            webhooks::not_tried(&self.pool, &delivery.id, again).await?;
            return if last { sent.map(|_| ()) } else { Ok(()) };
        }
        let retry = || {
            next_attempt(delivery.attempts, gesso_db::now_ms())
                .filter(|_| !last)
                .map_or(Outcome::GaveUp, Outcome::Retry)
        };
        let (outcome, code, error) = match &sent {
            Ok(code) if (200..300).contains(code) => {
                (Outcome::Delivered, Some(i64::from(*code)), None)
            }
            // 410 Gone is how a receiver asks us to stop.
            Ok(410) => (Outcome::GaveUp, Some(410), Some("status 410".to_owned())),
            Ok(code) => (
                retry(),
                Some(i64::from(*code)),
                Some(format!("status {code}")),
            ),
            Err(err) if err.permanent() => (Outcome::GaveUp, None, Some(err.to_string())),
            Err(err) => (retry(), None, Some(err.to_string())),
        };
        webhooks::finish(&self.pool, delivery, outcome, code, error.as_deref()).await?;
        match sent {
            Err(err) if err.permanent() => Err(err),
            _ => Ok(()),
        }
    }

    async fn send(
        &self,
        names: &ResolverFor,
        hook: &Webhook,
        delivery: &Delivery,
    ) -> Result<u16, DeliverError> {
        let body = delivery.payload.as_deref().ok_or(DeliverError::Io)?;
        let secret = self.open_secret(hook)?;
        let url = ssrf::parse_url(&self.address(hook)?, self.allow_loopback)?;
        let request = Signed::new(&secret, delivery, body, gesso_db::now_ms() / 1000);
        post_once_with(&url, &request, self.allow_loopback, names, &LiveDial).await
    }

    fn server_key(&self) -> Result<&str, DeliverError> {
        let secret = self.secret.as_ref().and_then(|s| s.expose());
        secret.ok_or(DeliverError::Crypto)
    }

    fn address(&self, hook: &Webhook) -> Result<String, DeliverError> {
        let Some(sealed) = &hook.address else {
            return Ok(hook.url.clone());
        };
        address::open(self.server_key()?, Purpose::Webhook, &hook.id, sealed)
            .map_err(|_| DeliverError::Crypto)
    }

    fn open_secret(&self, hook: &Webhook) -> Result<String, DeliverError> {
        let sealed = Sealed::from_stored(&hook.nonce, hook.ciphertext.clone())
            .map_err(|_| DeliverError::Crypto)?;
        crypto::open(self.server_key()?, &hook.id, &sealed).map_err(|_| DeliverError::Crypto)
    }
}

/// A body with the headers that identify and sign it.
pub(crate) struct Signed<'a> {
    body: &'a str,
    headers: [(&'static str, String); 5],
}

impl<'a> Signed<'a> {
    /// `X-Gesso-Signature` covers the time as well as the body, so a captured
    /// request cannot be replayed later. `X-Gesso-Signature-256` covers only the
    /// body and stays for receivers written before the timestamp existed.
    pub(crate) fn new(secret: &str, delivery: &Delivery, body: &'a str, now: i64) -> Self {
        Self {
            body,
            headers: [
                ("X-Gesso-Event", delivery.event.clone()),
                ("X-Gesso-Delivery", delivery.id.clone()),
                ("X-Gesso-Timestamp", now.to_string()),
                (
                    "X-Gesso-Signature",
                    crypto::timestamped_signature(secret, now, body.as_bytes()),
                ),
                (
                    "X-Gesso-Signature-256",
                    crypto::signature_header(secret, body.as_bytes()),
                ),
            ],
        }
    }
}

pub(crate) async fn post_once_with<R: Resolve, D: Dial>(
    url: &Url,
    signed: &Signed<'_>,
    allow_loopback: bool,
    resolver: &R,
    dial: &D,
) -> Result<u16, DeliverError> {
    let dest = ssrf::resolve_dest(url, resolver, allow_loopback).await?;
    let request = build_request(url, signed)?;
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

fn build_request(url: &Url, signed: &Signed<'_>) -> Result<Vec<u8>, DeliverError> {
    let mut extra = String::new();
    for (name, value) in &signed.headers {
        if value.bytes().any(|c| c == b'\r' || c == b'\n') {
            return Err(DeliverError::Io);
        }
        extra.push_str(&format!("{name}: {value}\r\n"));
    }
    let body = signed.body.as_bytes();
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
        "POST {path} HTTP/1.1\r\nHost: {host_header}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\nAccept-Encoding: identity\r\nUser-Agent: GessoCMS/{}\r\n{extra}\r\n",
        body.len(),
        env!("CARGO_PKG_VERSION")
    )
    .into_bytes();
    out.extend_from_slice(body);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retries_grow_and_last_for_hours() {
        let mut at = 0;
        let mut waits = Vec::new();
        for attempt in 1.. {
            let Some(next) = next_attempt(attempt, at) else {
                break;
            };
            waits.push(next - at);
            at = next;
        }
        assert_eq!(waits.len(), 8);
        assert!(waits.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(at > 12 * 3_600_000, "an outage of half a day loses nothing");
    }

    #[test]
    fn only_refusals_by_this_server_are_final() {
        for err in [
            DeliverError::Ssrf(SsrfError::Blocked),
            DeliverError::Ssrf(SsrfError::Host),
            DeliverError::Crypto,
        ] {
            assert!(err.permanent());
        }
        for err in [
            DeliverError::Ssrf(SsrfError::Dns),
            DeliverError::Timeout,
            DeliverError::Tls,
            DeliverError::Io,
        ] {
            assert!(!err.permanent());
        }
    }
}
