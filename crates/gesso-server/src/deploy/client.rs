//! What every deploy adapter needs: requests that survive a busy or flaky
//! provider, several uploads at a time, and errors a site owner understands.

use super::http::{self, HostPolicy, HttpError};
use crate::ai::egress::{Dial, EgressError, Feature, HttpReply, Resolve, ResolverFor};
use crate::publish::archive::{SiteFile, Snapshot};
use crate::webhooks::ssrf::SsrfError;
use serde_json::Value;
use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use tokio::sync::{Semaphore, SemaphorePermit};

const ATTEMPTS: u32 = 5;
/// File bytes held at once, in MiB. A larger file is sent on its own.
const HELD_MIB: u32 = 24;
/// Longest wait a provider can ask for before a deploy gives up.
const MAX_PAUSE: Duration = Duration::from_secs(90);

#[derive(Debug)]
pub enum DeployError {
    /// Something the owner can correct; shown as it is.
    Problem(String),
    /// The site could not be read.
    Site(String),
    Http(HttpError),
}

impl std::fmt::Display for DeployError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Problem(what) => f.write_str(what),
            Self::Site(what) => write!(f, "The published site could not be read: {what}."),
            Self::Http(HttpError::Timeout) => {
                f.write_str("The provider took too long to answer. Try again later.")
            }
            Self::Http(HttpError::Busy) => f.write_str(crate::ai::names::BUSY),
            Self::Http(HttpError::Egress(EgressError::TooLarge)) => {
                f.write_str("The provider sent an answer that is too large.")
            }
            Self::Http(HttpError::Egress(_)) => {
                f.write_str("The connection to the provider failed. Try again later.")
            }
            Self::Http(HttpError::Ssrf(SsrfError::Dns)) => {
                f.write_str("The address of the provider was not found.")
            }
            Self::Http(HttpError::Ssrf(SsrfError::Timeout)) => {
                f.write_str("Looking up the address of the provider took too long.")
            }
            Self::Http(HttpError::Ssrf(_)) => {
                f.write_str("Gesso does not connect to this address.")
            }
        }
    }
}

impl From<HttpError> for DeployError {
    fn from(e: HttpError) -> Self {
        Self::Http(e)
    }
}

impl From<io::Error> for DeployError {
    fn from(e: io::Error) -> Self {
        Self::Site(e.to_string())
    }
}

pub(super) fn problem(what: impl Into<String>) -> DeployError {
    DeployError::Problem(what.into())
}

/// Files sent so far, for the settings page.
#[derive(Debug, Default)]
pub struct Progress {
    done: AtomicUsize,
    total: AtomicUsize,
}

impl Progress {
    pub(super) fn expect(&self, total: usize) {
        self.done.store(0, Ordering::Relaxed);
        self.total.store(total, Ordering::Relaxed);
    }

    pub(super) fn add(&self, files: usize) {
        self.done.fetch_add(files, Ordering::Relaxed);
    }

    pub(super) fn get(&self) -> (usize, usize) {
        let total = self.total.load(Ordering::Relaxed);
        (self.done.load(Ordering::Relaxed).min(total), total)
    }
}

pub(super) struct Request<'a> {
    pub method: &'a str,
    pub url: &'a str,
    pub headers: &'a [(&'a str, &'a str)],
    pub body: &'a [u8],
}

pub(super) struct Client<R = ResolverFor, D = http::DeployDial> {
    resolver: R,
    pub dial: D,
    pub allow_loopback: bool,
    /// First wait before a retry; doubles every time.
    pub pause: Duration,
    held: Semaphore,
}

/// A file in memory, counted against [`HELD_MIB`] until it is dropped.
pub(super) struct Held<'a> {
    pub bytes: Vec<u8>,
    _permit: Option<SemaphorePermit<'a>>,
}

impl<R, D> Client<R, D> {
    pub(super) fn with(resolver: R, dial: D, allow_loopback: bool, pause: Duration) -> Self {
        Self {
            resolver,
            dial,
            allow_loopback,
            pause,
            held: Semaphore::new(HELD_MIB as usize),
        }
    }

    pub(super) async fn read(&self, file: &SiteFile) -> Result<Held<'_>, DeployError> {
        let mib = u32::try_from(file.len.div_ceil(1024 * 1024)).unwrap_or(HELD_MIB);
        // Only a closed semaphore refuses, and this one is never closed.
        let permit = self.held.acquire_many(mib.min(HELD_MIB)).await.ok();
        Ok(Held {
            bytes: tokio::fs::read(&file.path).await?,
            _permit: permit,
        })
    }
}

impl<R, D> Client<R, D> {
    /// The next `len` bytes, or what is left.
    pub(super) async fn piece(
        &self,
        file: &mut tokio::fs::File,
        len: u64,
    ) -> Result<Held<'_>, DeployError> {
        use tokio::io::AsyncReadExt;
        let mib = u32::try_from(len.div_ceil(1024 * 1024)).unwrap_or(HELD_MIB);
        let permit = self.held.acquire_many(mib.min(HELD_MIB)).await.ok();
        let mut bytes = Vec::new();
        file.take(len).read_to_end(&mut bytes).await?;
        Ok(Held {
            bytes,
            _permit: permit,
        })
    }
}

impl Client {
    pub(super) fn new(allow_loopback: bool) -> Self {
        Self::with(
            ResolverFor::feature(Feature::Deploys),
            http::DeployDial,
            allow_loopback,
            Duration::from_secs(1),
        )
    }
}

impl<R: Resolve, D: Dial> Client<R, D> {
    pub(super) async fn send_once(
        &self,
        policy: HostPolicy<'_>,
        r: &Request<'_>,
    ) -> Result<HttpReply, HttpError> {
        http::send_with(
            r.url,
            r.method,
            r.headers,
            r.body,
            policy,
            self.allow_loopback,
            &self.resolver,
            &self.dial,
        )
        .await
    }

    /// Send, and try again when the provider is busy or the connection breaks.
    /// Everything a deploy sends can safely arrive twice. Only the end of an
    /// upload in parts is answered differently then, see `s3::put_in_parts`.
    pub(super) async fn send(
        &self,
        policy: HostPolicy<'_>,
        request: &Request<'_>,
    ) -> Result<HttpReply, DeployError> {
        let mut pause = self.pause;
        for attempt in 1.. {
            let result = loop {
                match self.send_once(policy, request).await {
                    // Not asked, so not an attempt. The lookup has waited.
                    Err(HttpError::Busy) => {}
                    result => break result,
                }
            };
            let asked = match &result {
                Ok(reply) if matches!(reply.status, 429 | 500 | 502 | 503 | 504) => {
                    retry_after(reply)
                }
                Err(HttpError::Timeout | HttpError::Egress(EgressError::Io | EgressError::Tls)) => {
                    None
                }
                _ => return Ok(result?),
            };
            if attempt == ATTEMPTS {
                return Ok(result?);
            }
            tokio::time::sleep(asked.unwrap_or(pause).min(MAX_PAUSE)).await;
            pause *= 2;
        }
        unreachable!("the loop returns on its last attempt")
    }
}

fn retry_after(reply: &HttpReply) -> Option<Duration> {
    let secs = reply.header("retry-after")?.trim().parse().ok()?;
    Some(Duration::from_secs(secs))
}

/// Turn a refusal into a sentence. `denied` says what to check when the
/// provider does not accept the credentials.
pub(super) fn accept(
    provider: &str,
    denied: &str,
    reply: HttpReply,
) -> Result<HttpReply, DeployError> {
    if (200..300).contains(&reply.status) {
        return Ok(reply);
    }
    let detail = detail(&reply.body).map_or_else(String::new, |d| format!(" It said: {d}"));
    Err(problem(match reply.status {
        401 | 403 => format!("{provider} refused access. {denied}{detail}"),
        429 => format!("{provider} is limiting requests. Try again later.{detail}"),
        500.. => format!(
            "{provider} has a problem (status {}). Try again later.{detail}",
            reply.status
        ),
        status => format!("{provider} answered with status {status}.{detail}"),
    }))
}

/// The provider's own explanation, from JSON or S3's XML.
fn detail(body: &[u8]) -> Option<String> {
    let text = match serde_json::from_slice::<Value>(body) {
        Ok(v) => v
            .pointer("/errors/0/message")
            .or_else(|| v.get("message"))?
            .as_str()?
            .to_owned(),
        Err(_) => super::s3::tag(std::str::from_utf8(body).ok()?, "Message")?,
    };
    let text: String = text.chars().filter(|c| !c.is_control()).take(160).collect();
    (!text.trim().is_empty()).then(|| text.trim().to_owned())
}

/// Items handed out one by one to the lanes working on them.
pub(super) struct Queue<'a, T> {
    items: &'a [T],
    next: AtomicUsize,
}

impl<'a, T> Queue<'a, T> {
    pub(super) fn new(items: &'a [T]) -> Self {
        Self {
            items,
            next: AtomicUsize::new(0),
        }
    }

    pub(super) fn next(&self) -> Option<&'a T> {
        self.items.get(self.next.fetch_add(1, Ordering::Relaxed))
    }
}

/// Run `n` (at most six) copies of `lane` at once. The first error stops all.
pub(super) async fn lanes<F>(n: usize, lane: impl Fn() -> F) -> Result<(), DeployError>
where
    F: Future<Output = Result<(), DeployError>>,
{
    let lane = |i: usize| {
        let work = (i <= n).then(&lane);
        async move {
            match work {
                Some(work) => work.await,
                None => Ok(()),
            }
        }
    };
    tokio::try_join!(lane(1), lane(2), lane(3), lane(4), lane(5), lane(6))?;
    Ok(())
}

/// One value per file, computed on several threads.
pub(super) async fn hash_files<T: Send + 'static>(
    site: &Snapshot,
    hash: impl Fn(&str, &mut dyn io::Read) -> io::Result<T> + Sync + Send + 'static,
) -> Result<Vec<T>, DeployError> {
    let files: Vec<(String, PathBuf)> = site
        .files
        .iter()
        .map(|f| (f.rel.clone(), f.path.clone()))
        .collect();
    let hashed = tokio::task::spawn_blocking(move || {
        crate::publish::parallel(&files, |(rel, path)| {
            hash(rel, &mut std::fs::File::open(path)?)
        })
        .into_iter()
        .collect::<io::Result<Vec<T>>>()
    })
    .await
    .map_err(io::Error::other)??;
    Ok(hashed)
}

pub(super) fn content_type(rel: &str) -> &'static str {
    crate::site::content_type(Path::new(rel))
}

/// `1234567` as `1,234,567`.
pub(super) fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}
