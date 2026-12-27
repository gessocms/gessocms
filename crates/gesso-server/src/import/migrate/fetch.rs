//! Bring the files of an import onto this machine, into one folder: they are
//! downloaded from the old site, or taken out of the uploaded archive.
//!
//! Only hosts somebody approved are contacted, and only at public addresses.
//! Everything that arrives is checked against its size limit while it streams
//! and has to be a file the media library takes, by its content. Running it
//! again goes on where the last run stopped: finished files are kept and half
//! a file is continued.

use super::bundle::{ImportBundle, MediaSource};
use super::plan::ImportPlan;
use super::Limits;
use crate::ai::egress::{broken, Dest, Feature, Resolve, ResolverFor};
use crate::import::zip::Index;
use crate::media::sniff::{family, Family, Group, SNIFF_LEN};
use crate::webhooks::ssrf::{self, SsrfError};
use hyper::body::{Body, Incoming};
use hyper::client::conn::http1::{self, SendRequest};
use hyper::header::{self, HeaderMap, HeaderName};
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Read, Seek, Write};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::time::timeout;
use url::Url;

const CONNECT: Duration = Duration::from_secs(10);
const MAX_HOPS: usize = 5;
const MAX_WORKERS: usize = 16;
/// Unless somebody asks for another number.
pub(crate) const DOWNLOADS: usize = 4;
const MAX_WAIT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone)]
pub struct FetchOptions {
    /// Hosts files may come from; [`super::MediaPlan::hosts`] lists the ones
    /// an import needs. A redirect to any other host is refused.
    pub hosts: BTreeSet<String>,
    /// For test servers on this machine.
    pub allow_loopback: bool,
    /// Downloads at the same time.
    pub concurrency: usize,
    /// Bytes of one file.
    pub max_file: MaxFile,
    /// Bytes written by one run.
    pub max_total: u64,
    /// Further attempts after a failure that may pass.
    pub retries: u32,
    /// Wait before the first of them. Doubles each time.
    pub backoff: Duration,
    /// Longest silence of a server.
    pub idle: Duration,
    /// Longest time for one attempt.
    pub deadline: Duration,
}

/// Bytes of one file, by what it turns out to be.
#[derive(Debug, Clone, Copy)]
pub struct MaxFile {
    pub image: u64,
    pub document: u64,
    /// Audio and video.
    pub av: u64,
}

impl MaxFile {
    fn of(&self, group: Group) -> u64 {
        match group {
            Group::Image => self.image,
            Group::Document => self.document,
            Group::Audio | Group::Video => self.av,
        }
    }

    fn largest(&self) -> u64 {
        self.image.max(self.document).max(self.av)
    }
}

impl Default for FetchOptions {
    fn default() -> Self {
        const MB: u64 = 1024 * 1024;
        Self {
            hosts: BTreeSet::new(),
            allow_loopback: false,
            concurrency: DOWNLOADS,
            max_file: MaxFile {
                image: 25 * MB,
                document: 50 * MB,
                av: 200 * MB,
            },
            max_total: 10 * 1024 * 1024 * 1024,
            retries: 3,
            backoff: Duration::from_secs(1),
            idle: Duration::from_secs(30),
            deadline: Duration::from_secs(600),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Download {
    /// [`super::MediaItem::key`].
    pub key: String,
    pub url: String,
}

/// A file in the folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stored {
    #[serde(skip)]
    pub path: PathBuf,
    pub size: u64,
    /// [`Group::as_str`].
    pub group: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FileResult {
    pub key: String,
    pub result: Result<Stored, FetchError>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchError {
    /// Not a web address, or one with a password in it.
    Address,
    /// The host is not on the list.
    Host(String),
    /// The host leads into a private network.
    Private,
    /// The host name is unknown.
    Dns,
    /// Refused, cut off or broken in the middle.
    Connection,
    Timeout,
    Status(u16),
    Redirect,
    TooLarge,
    /// The run reached its limit. Another run goes on from here.
    Total,
    /// Not a file the library takes, whatever its name says.
    Type,
    /// Not in the archive, or damaged there.
    Archive,
    /// This machine could not write the file.
    Disk(String),
    /// The host was not asked.
    Busy,
    /// Nor will any other be: this is the demo.
    Shut,
}

impl std::fmt::Display for FetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Address => f.write_str("The address of the file is not valid."),
            Self::Host(h) => write!(
                f,
                "The file moved to {h}, which is not on the list of hosts."
            ),
            Self::Private => f.write_str("The address leads into a private network."),
            Self::Dns => f.write_str("The host of the file was not found."),
            Self::Connection => f.write_str("The connection broke."),
            Self::Timeout => f.write_str("The server took too long."),
            Self::Status(404 | 410) => f.write_str("The file is gone from the old site."),
            Self::Status(401 | 403) => f.write_str("The old site refuses to give out the file."),
            Self::Status(code) => write!(f, "The old site answered with error {code}."),
            Self::Redirect => f.write_str("The address leads in circles or to an unsafe address."),
            Self::TooLarge => f.write_str("The file is too large."),
            Self::Total => f.write_str("The limit for one run is reached. Start again to go on."),
            Self::Type => f.write_str("The media library does not take this kind of file."),
            Self::Archive => f.write_str("The file is missing or damaged in the archive."),
            Self::Disk(e) => write!(f, "The file could not be saved: {e}."),
            Self::Busy => f.write_str(crate::ai::names::BUSY),
            Self::Shut => {
                f.write_str("The demo contacts nobody, so files on other sites are left out.")
            }
        }
    }
}

impl FetchError {
    /// Whether trying again can help.
    pub fn may_pass(&self) -> bool {
        match self {
            Self::Connection | Self::Timeout | Self::Dns => true,
            Self::Status(code) => matches!(code, 408 | 425 | 429 | 500..=599),
            _ => false,
        }
    }
}

impl From<SsrfError> for FetchError {
    fn from(e: SsrfError) -> Self {
        match e {
            SsrfError::Blocked | SsrfError::Host => Self::Private,
            SsrfError::Dns => Self::Dns,
            SsrfError::Timeout => Self::Timeout,
            SsrfError::Busy => Self::Busy,
            SsrfError::Scheme | SsrfError::Userinfo => Self::Address,
        }
    }
}

fn disk(e: io::Error) -> FetchError {
    FetchError::Disk(e.kind().to_string())
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
    /// Written in this run.
    pub bytes: u64,
}

pub type OnProgress = dyn Fn(Progress) + Send + Sync;

/// The files a plan has to download.
pub fn downloads(bundle: &ImportBundle, plan: &ImportPlan) -> Vec<Download> {
    let sources = sources(bundle);
    plan.media
        .files
        .iter()
        .filter_map(|f| match sources.get(f.key.as_str()) {
            Some(MediaSource::Url(url)) => Some(Download {
                key: f.key.clone(),
                url: url.clone(),
            }),
            _ => None,
        })
        .collect()
}

fn sources(bundle: &ImportBundle) -> BTreeMap<&str, &MediaSource> {
    bundle
        .media
        .iter()
        .map(|m| (m.key.as_str(), &m.source))
        .collect()
}

/// Download files into `dir`, which should be used for this import only.
/// Results come in the order of `files`. Dropping the future stops the run.
pub async fn fetch(
    files: Vec<Download>,
    dir: &Path,
    options: FetchOptions,
    on_progress: Arc<OnProgress>,
) -> io::Result<Vec<FileResult>> {
    let resolver = ResolverFor::feature(Feature::Imports);
    fetch_with(files, dir, options, on_progress, resolver).await
}

/// Download one document from any public host, following it where it moved to.
pub async fn fetch_document(
    url: &str,
    dir: &Path,
    max: u64,
    allow_loopback: bool,
) -> Result<PathBuf, FetchError> {
    let options = FetchOptions {
        allow_loopback,
        ..FetchOptions::default()
    };
    one(url, dir, max, options).await
}

/// The same for somebody who waits for it: one attempt, and not for long.
pub(crate) async fn fetch_now(
    url: &str,
    dir: &Path,
    max: u64,
    allow_loopback: bool,
) -> Result<PathBuf, FetchError> {
    fetch_now_from(BTreeSet::new(), url, dir, max, allow_loopback).await
}

/// The same, and only from these hosts if there are any.
pub(crate) async fn fetch_now_from(
    hosts: BTreeSet<String>,
    url: &str,
    dir: &Path,
    max: u64,
    allow_loopback: bool,
) -> Result<PathBuf, FetchError> {
    let options = FetchOptions {
        hosts,
        allow_loopback,
        retries: 0,
        idle: Duration::from_secs(10),
        deadline: Duration::from_secs(20),
        ..FetchOptions::default()
    };
    one(url, dir, max, options).await
}

async fn one(
    url: &str,
    dir: &Path,
    max: u64,
    options: FetchOptions,
) -> Result<PathBuf, FetchError> {
    let options = FetchOptions {
        max_file: MaxFile {
            image: max,
            document: max,
            av: max,
        },
        ..options
    };
    let file = Download {
        key: String::new(),
        url: url.to_owned(),
    };
    tokio::fs::create_dir_all(dir).await.map_err(disk)?;
    let run = Run::new(
        vec![file],
        dir,
        options,
        Arc::new(|_| {}),
        ResolverFor::feature(Feature::Imports),
        true,
    );
    run.file(&run.files[0], &mut None).await.map(|s| s.path)
}

pub(super) async fn fetch_with<R: Resolve + Send + Sync + 'static>(
    files: Vec<Download>,
    dir: &Path,
    options: FetchOptions,
    on_progress: Arc<OnProgress>,
    resolver: R,
) -> io::Result<Vec<FileResult>> {
    tokio::fs::create_dir_all(dir).await?;
    let workers = options.concurrency.clamp(1, MAX_WORKERS).min(files.len());
    let run = Arc::new(Run::new(files, dir, options, on_progress, resolver, false));
    let mut tasks = tokio::task::JoinSet::new();
    for _ in 0..workers {
        tasks.spawn(Arc::clone(&run).work());
    }
    let mut results: BTreeMap<usize, Result<Stored, FetchError>> = BTreeMap::new();
    while let Some(part) = tasks.join_next().await {
        results.extend(part.map_err(io::Error::other)?);
    }
    Ok(run
        .files
        .iter()
        .enumerate()
        .map(|(i, file)| FileResult {
            key: file.key.clone(),
            result: results.remove(&i).unwrap_or(Err(FetchError::Connection)),
        })
        .collect())
}

/// Where a file is, was, or will be.
struct Slot {
    done: PathBuf,
    done_info: PathBuf,
    part: PathBuf,
    part_info: PathBuf,
    max_file: MaxFile,
    /// Some servers answer with a line of text instead of an error, so a text
    /// has to be called one.
    is_text: bool,
}

/// What makes half a file continuable: the server's name for its version.
#[derive(Default, Serialize, Deserialize)]
struct PartInfo {
    version: String,
}

impl Slot {
    /// `source` is hashed, so no name from outside reaches the disk.
    fn new(dir: &Path, source: &str, max_file: MaxFile) -> Self {
        let path = source.split(['?', '#']).next().unwrap_or("");
        let ext = path.rsplit_once('.').map_or("", |(_, ext)| ext);
        let hash = Sha256::digest(source.as_bytes());
        let name: String = hash[..16].iter().map(|b| format!("{b:02x}")).collect();
        let at = |ext: &str| dir.join(format!("{name}{ext}"));
        Self {
            done: at(""),
            done_info: at(".json"),
            part: at(".part"),
            part_info: at(".part.json"),
            max_file,
            is_text: matches!(ext.to_ascii_lowercase().as_str(), "txt" | "csv" | "vtt"),
        }
    }

    /// A file of an earlier run, unless a crash cut it off.
    fn stored(&self) -> Option<Stored> {
        let info = std::fs::read(&self.done_info).ok()?;
        let mut stored: Stored = serde_json::from_slice(&info).ok()?;
        let len = std::fs::metadata(&self.done).ok()?.len();
        stored.path.clone_from(&self.done);
        (len == stored.size).then_some(stored)
    }

    /// Bytes of an unfinished download that can be continued.
    fn unfinished(&self) -> Option<(u64, String)> {
        let info = std::fs::read(&self.part_info).ok()?;
        let info: PartInfo = serde_json::from_slice(&info).ok()?;
        let len = std::fs::metadata(&self.part).ok()?.len();
        (len > 0 && !info.version.is_empty()).then_some((len, info.version))
    }

    fn forget_part(&self) {
        let _ = std::fs::remove_file(&self.part);
        let _ = std::fs::remove_file(&self.part_info);
    }

    /// What the file is by its first bytes, if the library takes it.
    fn group(&self, head: &[u8], size: u64) -> Result<Group, FetchError> {
        let found = family(head).filter(|f| *f != Family::Text || self.is_text);
        let group = found.ok_or(FetchError::Type)?.group();
        if size > self.max_file.of(group) {
            return Err(FetchError::TooLarge);
        }
        Ok(group)
    }

    /// Check the complete file by its content and give it its final name.
    fn finish(&self) -> Result<Stored, FetchError> {
        let mut head = Vec::with_capacity(SNIFF_LEN);
        let mut file = std::fs::File::open(&self.part).map_err(disk)?;
        let size = file.metadata().map_err(disk)?.len();
        Read::by_ref(&mut file)
            .take(SNIFF_LEN as u64)
            .read_to_end(&mut head)
            .map_err(disk)?;
        drop(file);
        let group = self
            .group(&head, size)
            .inspect_err(|_| self.forget_part())?;
        let stored = Stored {
            path: self.done.clone(),
            size,
            group: group.as_str().to_owned(),
        };
        let info = serde_json::to_vec(&stored).map_err(|e| disk(e.into()))?;
        std::fs::write(&self.done_info, info).map_err(disk)?;
        std::fs::rename(&self.part, &self.done).map_err(disk)?;
        let _ = std::fs::remove_file(&self.part_info);
        Ok(stored)
    }
}

struct Run<R> {
    dir: PathBuf,
    files: Vec<Download>,
    options: FetchOptions,
    on_progress: Arc<OnProgress>,
    resolver: R,
    /// One document of any kind and from any host, not files for the library.
    is_document: bool,
    next: AtomicUsize,
    done: AtomicUsize,
    bytes: AtomicU64,
    /// Hosts that answered, and those that did not when a file was given up.
    answers: Mutex<BTreeMap<String, bool>>,
}

/// An open connection, kept for the next file of the same host.
struct Connection {
    dest: Origin,
    sender: SendRequest<String>,
}

/// Scheme, host and port.
type Origin = (String, String, u16);

fn origin_of(url: &Url) -> Result<Origin, FetchError> {
    let host = url.host_str().ok_or(FetchError::Address)?;
    let port = url.port_or_known_default().ok_or(FetchError::Address)?;
    Ok((url.scheme().to_owned(), host.to_lowercase(), port))
}

impl<R: Resolve + Send + Sync + 'static> Run<R> {
    fn new(
        files: Vec<Download>,
        dir: &Path,
        options: FetchOptions,
        on_progress: Arc<OnProgress>,
        resolver: R,
        is_document: bool,
    ) -> Self {
        Self {
            dir: dir.to_owned(),
            files,
            options,
            on_progress,
            resolver,
            is_document,
            next: AtomicUsize::new(0),
            done: AtomicUsize::new(0),
            bytes: AtomicU64::new(0),
            answers: Mutex::default(),
        }
    }

    fn answers(&self) -> MutexGuard<'_, BTreeMap<String, bool>> {
        self.answers.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn work(self: Arc<Self>) -> Vec<(usize, Result<Stored, FetchError>)> {
        let mut results = Vec::new();
        let mut connection = None;
        loop {
            let i = self.next.fetch_add(1, Ordering::Relaxed);
            let Some(file) = self.files.get(i) else {
                return results;
            };
            let result = self.file(file, &mut connection).await;
            results.push((i, result));
            (self.on_progress)(Progress {
                done: self.done.fetch_add(1, Ordering::Relaxed) + 1,
                total: self.files.len(),
                bytes: self.bytes.load(Ordering::Relaxed),
            });
        }
    }

    async fn file(
        &self,
        file: &Download,
        connection: &mut Option<Connection>,
    ) -> Result<Stored, FetchError> {
        let slot = Slot::new(&self.dir, &file.url, self.options.max_file);
        if let Some(stored) = slot.stored() {
            return Ok(stored);
        }
        if crate::outbound::is_shut() {
            return Err(FetchError::Shut);
        }
        let mut url = Url::parse(&file.url).map_err(|_| FetchError::Address)?;
        url.set_fragment(None);
        let mut attempt = 0;
        loop {
            let mut retry_after = None;
            let once = self.once(&url, &slot, connection, &mut retry_after);
            let error = match timeout(self.options.deadline, once).await {
                Ok(Ok(stored)) => return Ok(stored),
                Ok(Err(e)) => e,
                Err(_) => FetchError::Timeout,
            };
            // Whatever is left on it belongs to the failed answer.
            *connection = None;
            // Not an attempt, and no silence of the host. The lookup has waited.
            if error == FetchError::Busy {
                continue;
            }
            let is_silent = matches!(
                error,
                FetchError::Connection | FetchError::Timeout | FetchError::Dns
            );
            let host = url.host_str().unwrap_or_default();
            // One file waited long enough for a host that is down.
            let is_down = is_silent && self.answers().get(host) == Some(&false);
            if !error.may_pass() || is_down || attempt >= self.options.retries {
                if is_silent {
                    self.answers().entry(host.to_owned()).or_insert(false);
                }
                return Err(error);
            }
            let wait = self.options.backoff.saturating_mul(1 << attempt.min(10));
            tokio::time::sleep(wait.max(retry_after.unwrap_or_default()).min(MAX_WAIT)).await;
            attempt += 1;
        }
    }

    /// One attempt, over all redirects.
    async fn once(
        &self,
        first: &Url,
        slot: &Slot,
        connection: &mut Option<Connection>,
        retry_after: &mut Option<Duration>,
    ) -> Result<Stored, FetchError> {
        let mut url = first.clone();
        for _ in 0..=MAX_HOPS {
            let unfinished = slot.unfinished();
            let response = self.request(&url, unfinished.as_ref(), connection).await?;
            let status = response.status();
            if status.is_redirection() && status != StatusCode::NOT_MODIFIED {
                *connection = None;
                url = redirected(&url, response.headers())?;
                continue;
            }
            let offset = match status {
                StatusCode::OK => 0,
                StatusCode::PARTIAL_CONTENT => {
                    let had = unfinished.map_or(0, |(len, _)| len);
                    if had == 0 || range_start(response.headers()) != Some(had) {
                        slot.forget_part();
                        return Err(FetchError::Connection);
                    }
                    had
                }
                StatusCode::RANGE_NOT_SATISFIABLE => {
                    slot.forget_part();
                    return Err(FetchError::Connection);
                }
                _ => {
                    *retry_after = text(response.headers(), header::RETRY_AFTER)
                        .and_then(|s| s.parse().ok())
                        .map(Duration::from_secs);
                    return Err(FetchError::Status(status.as_u16()));
                }
            };
            return self.body(response, offset, slot).await;
        }
        Err(FetchError::Redirect)
    }

    async fn request(
        &self,
        url: &Url,
        unfinished: Option<&(u64, String)>,
        connection: &mut Option<Connection>,
    ) -> Result<Response<Incoming>, FetchError> {
        let origin = origin_of(url)?;
        // A document may come from anywhere, unless somebody said from where.
        let hosts = &self.options.hosts;
        let is_free = self.is_document && hosts.is_empty();
        if !is_free && !hosts.contains(&origin.1) {
            return Err(FetchError::Host(origin.1));
        }
        let mut open = match connection.take() {
            Some(c) if c.dest == origin && !c.sender.is_closed() => c,
            _ => self.connect(url, origin).await?,
        };
        let host = match url.port() {
            Some(port) => format!("{}:{port}", open.dest.1),
            None => open.dest.1.clone(),
        };
        let path = &url[url::Position::BeforePath..url::Position::AfterQuery];
        let mut request = Request::get(path)
            .header(header::HOST, host)
            .header(header::USER_AGENT, "Gesso importer")
            .header(header::ACCEPT, "*/*")
            .header(header::ACCEPT_ENCODING, "identity");
        if let Some((len, version)) = unfinished {
            request = request
                .header(header::RANGE, format!("bytes={len}-"))
                .header(header::IF_RANGE, version);
        }
        let request = request
            .body(String::new())
            .map_err(|_| FetchError::Address)?;
        let response = timeout(self.options.idle, async {
            open.sender.ready().await?;
            open.sender.send_request(request).await
        })
        .await
        .map_err(|_| FetchError::Timeout)?
        .map_err(|_| FetchError::Connection)?;
        self.answers().insert(open.dest.1.clone(), true);
        *connection = Some(open);
        Ok(response)
    }

    async fn connect(&self, url: &Url, origin: Origin) -> Result<Connection, FetchError> {
        // The address that was checked is the one that is dialled, so the name
        // cannot change its mind in between.
        let lookup = ssrf::resolve_dest(url, &self.resolver, self.options.allow_loopback);
        let dest: Dest = timeout(CONNECT, lookup)
            .await
            .map_err(|_| FetchError::Timeout)??;
        let sender = timeout(CONNECT, dial(&dest))
            .await
            .map_err(|_| FetchError::Timeout)??;
        Ok(Connection {
            dest: origin,
            sender,
        })
    }

    async fn body(
        &self,
        response: Response<Incoming>,
        offset: u64,
        slot: &Slot,
    ) -> Result<Stored, FetchError> {
        let headers = response.headers();
        if text(headers, header::CONTENT_ENCODING).is_some_and(|e| e != "identity") {
            return Err(FetchError::Type);
        }
        let max = self.options.max_file.largest();
        let announced = text(headers, header::CONTENT_LENGTH).and_then(|l| l.parse::<u64>().ok());
        if announced.is_some_and(|len| len > max.saturating_sub(offset)) {
            slot.forget_part();
            return Err(FetchError::TooLarge);
        }
        if offset == 0 {
            slot.forget_part();
            let info = PartInfo {
                version: version(headers).unwrap_or_default(),
            };
            let info = serde_json::to_vec(&info).map_err(|e| disk(e.into()))?;
            std::fs::write(&slot.part_info, info).map_err(disk)?;
        }
        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&slot.part)
            .await
            .map_err(disk)?;
        let mut body = response.into_body();
        let mut size = offset;
        let mut head: Vec<u8> = Vec::new();
        loop {
            let frame = std::future::poll_fn(|cx| Pin::new(&mut body).poll_frame(cx));
            let frame = match timeout(self.options.idle, frame).await {
                Err(_) => Err(FetchError::Timeout),
                Ok(Some(Err(_))) => Err(FetchError::Connection),
                Ok(Some(Ok(frame))) => Ok(frame),
                Ok(None) => break,
            };
            let frame = match frame {
                Ok(frame) => frame,
                Err(e) => {
                    // What arrived so far is where the next attempt goes on.
                    file.flush().await.map_err(disk)?;
                    return Err(e);
                }
            };
            let Ok(data) = frame.into_data() else {
                continue;
            };
            size += data.len() as u64;
            if size > max {
                drop(file);
                slot.forget_part();
                return Err(FetchError::TooLarge);
            }
            let total = self.bytes.fetch_add(data.len() as u64, Ordering::Relaxed);
            if total + data.len() as u64 > self.options.max_total {
                file.flush().await.map_err(disk)?;
                return Err(FetchError::Total);
            }
            // A web page instead of a file is known by its first bytes.
            if offset == 0 && head.len() < SNIFF_LEN && !self.is_document {
                head.extend(data.iter().take(SNIFF_LEN - head.len()));
                if head.len() == SNIFF_LEN {
                    if let Err(e) = slot.group(&head, announced.unwrap_or(0)) {
                        drop(file);
                        slot.forget_part();
                        return Err(e);
                    }
                }
            }
            file.write_all(&data).await.map_err(disk)?;
        }
        file.flush().await.map_err(disk)?;
        file.sync_all().await.map_err(disk)?;
        drop(file);
        if self.is_document {
            return Ok(Stored {
                path: slot.part.clone(),
                size,
                group: String::new(),
            });
        }
        slot.finish()
    }
}

async fn dial(dest: &Dest) -> Result<SendRequest<String>, FetchError> {
    let stream = crate::outbound::connect(SocketAddr::new(dest.ip, dest.port))
        .await
        .map_err(|e| {
            broken(e);
            FetchError::Connection
        })?;
    let _ = stream.set_nodelay(true);
    if !dest.tls {
        return handshake(TokioIo::new(stream)).await;
    }
    let name = rustls::pki_types::ServerName::try_from(dest.host.clone())
        .map_err(|_| FetchError::Address)?;
    let config = crate::ai::egress::tls_config().map_err(|_| FetchError::Connection)?;
    let tls = tokio_rustls::TlsConnector::from(config)
        .connect(name, stream)
        .await
        .map_err(|_| FetchError::Connection)?;
    handshake(TokioIo::new(tls)).await
}

async fn handshake<T>(io: T) -> Result<SendRequest<String>, FetchError>
where
    T: hyper::rt::Read + hyper::rt::Write + Unpin + Send + 'static,
{
    let (sender, connection) = http1::handshake(io)
        .await
        .map_err(|_| FetchError::Connection)?;
    // Ends by itself once the sender and the last answer are dropped.
    tokio::spawn(connection);
    Ok(sender)
}

fn text(headers: &HeaderMap, name: HeaderName) -> Option<&str> {
    headers.get(name)?.to_str().ok().map(str::trim)
}

/// Where a redirect leads. Never from a safe connection to an open one.
pub(super) fn redirected(from: &Url, headers: &HeaderMap) -> Result<Url, FetchError> {
    let location = text(headers, header::LOCATION).ok_or(FetchError::Redirect)?;
    let mut to = from.join(location).map_err(|_| FetchError::Redirect)?;
    to.set_fragment(None);
    match to.scheme() {
        "https" => Ok(to),
        "http" if from.scheme() == "http" => Ok(to),
        _ => Err(FetchError::Redirect),
    }
}

/// `bytes 100-199/200` → 100.
fn range_start(headers: &HeaderMap) -> Option<u64> {
    let range = text(headers, header::CONTENT_RANGE)?.strip_prefix("bytes ")?;
    range.split_once('-')?.0.trim().parse().ok()
}

/// A name for this version of the file that `If-Range` accepts.
fn version(headers: &HeaderMap) -> Option<String> {
    text(headers, header::ETAG)
        .filter(|tag| tag.starts_with('"'))
        .or_else(|| text(headers, header::LAST_MODIFIED))
        .map(str::to_owned)
}

/// Take the files of a plan that need no network into the same folder:
/// those in the archive, and those written into a text itself. Blocks while
/// it works.
pub fn unpack<R: Read + Seek>(
    bundle: &ImportBundle,
    keys: &[&str],
    archive: Option<R>,
    dir: &Path,
    limits: &Limits,
    options: &FetchOptions,
) -> io::Result<Vec<FileResult>> {
    std::fs::create_dir_all(dir)?;
    let mut index = archive.and_then(|input| Index::open(input, limits.archive()).ok());
    let at: BTreeMap<String, usize> = index
        .iter()
        .flat_map(Index::entries)
        .enumerate()
        .map(|(i, e)| (e.path.clone(), i))
        .collect();
    let sources = sources(bundle);
    let mut total = 0;
    let mut results = Vec::new();
    for &key in keys {
        let slot = Slot::new(dir, key, options.max_file);
        let mut save = |input: &mut dyn Read| -> Result<Stored, FetchError> {
            let mut out = std::fs::File::create(&slot.part).map_err(disk)?;
            let max = options.max_file.largest();
            let size = copy(&mut input.take(max.saturating_add(1)), &mut out);
            let result = match size {
                Ok(size) if size > max => Err(FetchError::TooLarge),
                Ok(size) => {
                    total += size;
                    match total > options.max_total {
                        true => Err(FetchError::Total),
                        false => out.sync_all().map_err(disk),
                    }
                }
                Err(e) => Err(e),
            };
            drop(out);
            if let Err(e) = result {
                slot.forget_part();
                return Err(e);
            }
            slot.finish()
        };
        let result = match (slot.stored(), sources.get(key)) {
            (_, Some(MediaSource::Url(_)) | None) => continue,
            (Some(stored), _) => Ok(stored),
            (None, Some(MediaSource::Inline(bytes))) => save(&mut bytes.as_slice()),
            (None, Some(MediaSource::Archive(path))) => match (&mut index, at.get(path)) {
                (Some(index), Some(i)) => match index.reader(*i) {
                    Ok(mut reader) => save(&mut reader),
                    Err(_) => Err(FetchError::Archive),
                },
                _ => Err(FetchError::Archive),
            },
        };
        results.push(FileResult {
            key: key.to_owned(),
            result,
        });
    }
    Ok(results)
}

/// Like [`io::copy`], but tells a damaged source from a full disk.
fn copy(input: &mut dyn Read, out: &mut std::fs::File) -> Result<u64, FetchError> {
    let mut buf = vec![0; 64 * 1024];
    let mut size = 0;
    loop {
        let n = match input.read(&mut buf) {
            Ok(0) => return Ok(size),
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(FetchError::Archive),
        };
        out.write_all(&buf[..n]).map_err(disk)?;
        size += n as u64;
    }
}
