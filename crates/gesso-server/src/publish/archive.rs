//! A frozen copy of the live site, for work that takes longer than a publish:
//! downloading the site as a zip, and deploying it.
//!
//! The copy is made of hard links, so it needs no space worth mentioning. It
//! is taken under the publish lock and stays the same however often the site
//! is published while a slow upload is still reading it. Files are read one at
//! a time, so the size of a site is not limited by memory.
//!
//! Most of the time a deploy has only a few files to send. For that there is
//! [`glance`]: a list of the site, without a copy. A file is read to know its
//! hash, or not even that when the last deploy did so and it is still the same
//! ([`super::known`]), and [`Snapshot::hold`] freezes only what will be sent.
//! When one of those changed meanwhile, the deploy looks once more, and then
//! takes a whole copy.
//!
//! It holds what another host needs: no compressed copies, which hosts make
//! themselves, and no page-view script, because only Gesso counts views.

use super::known::{self, Memory, Method, Sight, Time};
use super::out_dir;
use super::PublishError;
use crate::auth::AuthUser;
use crate::http::{ApiError, AppState};
use crate::site::{is_copy, Export};
use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::header::{self, HeaderValue};
use axum::response::Response;
use axum::{Extension, Router};
use gesso_core::roles::Permission;
use std::fs;
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;
use zip::write::SimpleFileOptions;
use zip::CompressionMethod;

/// How long to wait for a running publish.
const LOCK_WAIT: Duration = Duration::from_secs(20);

/// Files that are frozen in one go.
const HELD_AT_ONCE: usize = 1000;

/// A file of the site.
#[derive(Clone)]
pub(crate) struct SiteFile {
    /// Path from the root of the site, with `/` between folders.
    pub rel: String,
    /// Its frozen copy. After a [`glance`] it is there once it is held.
    pub path: PathBuf,
    pub len: u64,
    /// How the host names its content, after [`Snapshot::hash`].
    pub hash: String,
    method: Option<Method>,
    /// How it was at a [`glance`].
    sight: Option<Sight>,
}

impl SiteFile {
    /// Whether this content is the one that the host was told of. Somebody can
    /// write to a file by hand, and to its frozen copy with it.
    pub(crate) fn is(&self, content: &mut dyn Read) -> io::Result<bool> {
        match self.method {
            Some(method) => Ok((method.of)(&self.rel, content)? == self.hash),
            None => Ok(true),
        }
    }
}

/// The site where it is, which was only looked at.
struct Live {
    root: PathBuf,
    origin: String,
    export: Option<Export>,
    /// Changes with everything but the files that decides what a host gets.
    about: blake3::Hash,
    /// By the disk, from before the look.
    clock: Time,
    memory: Arc<Memory>,
    link: Link,
}

type Link = fn(&Path, &Path) -> io::Result<()>;

/// What a host gets of a file of the live site.
enum Content {
    /// The file as it is.
    Same(fs::File),
    Other(Vec<u8>),
}

impl Live {
    fn moved(&self, file: &SiteFile) -> io::Error {
        io::Error::other(format!("{} changed meanwhile", file.rel))
    }

    /// Whether `file` is still what it was.
    fn check(&self, now: &fs::Metadata, file: &SiteFile) -> io::Result<()> {
        match now.is_file() && file.sight == Some(Sight::of(now)) {
            true => Ok(()),
            false => Err(self.moved(file)),
        }
    }

    fn open(&self, file: &SiteFile) -> io::Result<Content> {
        let mut source = fs::File::open(self.root.join(&file.rel))?;
        self.check(&source.metadata()?, file)?;
        let export = self.export.as_ref();
        let Some(export) = export.filter(|export| export.concerns(&file.rel)) else {
            return Ok(Content::Same(source));
        };
        let mut text = String::new();
        source.read_to_string(&mut text)?;
        self.check(&source.metadata()?, file)?;
        Ok(match export.instead_of(&file.rel, &text, &self.origin) {
            Some(bytes) => Content::Other(bytes),
            None => {
                source.rewind()?;
                Content::Same(source)
            }
        })
    }

    /// Size and hash of what the host gets.
    fn hash(&self, file: &SiteFile, method: &Method) -> io::Result<(u64, String)> {
        match self.open(file)? {
            Content::Other(bytes) => {
                let hash = (method.of)(&file.rel, &mut bytes.as_slice())?;
                Ok((bytes.len() as u64, hash))
            }
            Content::Same(mut source) => {
                let hash = (method.of)(&file.rel, &mut source)?;
                self.check(&source.metadata()?, file)?;
                Ok((file.len, hash))
            }
        }
    }

    /// Hash the files that are not known, and know these from now on.
    fn hash_all(&self, files: &mut [SiteFile], method: Method) -> io::Result<()> {
        let mut known = self.memory.take(&method, self.about, self.clock);
        let hashed = super::parallel(files, |file| {
            let same = file.sight.as_ref();
            match same.and_then(|sight| known.get(&file.rel, sight)) {
                Some(same) => Ok(same),
                None => self.hash(file, &method),
            }
        });
        // One that changed does not take what is known of the others with it.
        let mut failed = None;
        for (file, hashed) in files.iter_mut().zip(hashed) {
            match hashed {
                Ok((len, hash)) => (file.len, file.hash, file.method) = (len, hash, Some(method)),
                Err(error) => failed = Some(error),
            }
        }
        let good = files.iter().filter(|file| file.method.is_some());
        known.set(good.filter_map(|f| Some((f.rel.as_str(), f.sight?, f.len, f.hash.as_str()))));
        self.memory.keep(&method, known);
        failed.map_or(Ok(()), Err)
    }

    /// Freeze this file, if it is still what it was.
    fn hold(&self, file: &SiteFile) -> io::Result<()> {
        if fs::symlink_metadata(&file.path).is_ok() {
            return Ok(());
        }
        if let Content::Other(bytes) = self.open(file)? {
            return fs::write(&file.path, bytes);
        }
        let from = self.root.join(&file.rel);
        // Not every file system has hard links.
        if (self.link)(&from, &file.path).is_err() {
            // Never into something that is there: it could be the file itself.
            let mut to = fs::File::create_new(&file.path)?;
            io::copy(&mut fs::File::open(&from)?, &mut to)?;
            return self.check(&fs::symlink_metadata(&from)?, file);
        }
        // Another file can have come to its place since it was opened. The link
        // has changed the time of the last change, so that is left out here. What
        // somebody writes and hides like this is found when it is sent, see
        // [`SiteFile::is`].
        let held = Sight::of(&fs::symlink_metadata(&file.path)?);
        match file.sight.is_some_and(|sight| held.is_other_name(&sight)) {
            true => Ok(()),
            false => Err(self.moved(file)),
        }
    }
}

/// Removed when dropped.
pub(crate) struct Snapshot {
    dir: PathBuf,
    /// Nothing is frozen before it is held.
    live: Option<Arc<Live>>,
    /// Sorted by path. Files whose names start with a dot are left out.
    pub files: Vec<SiteFile>,
}

impl Snapshot {
    /// The rest, and the files that `apart` picks. Those are there only as long
    /// as the rest is.
    pub(crate) fn split(mut self, apart: impl Fn(&SiteFile) -> bool) -> (Self, Self) {
        let (picked, rest) = std::mem::take(&mut self.files)
            .into_iter()
            .partition(|file| apart(file));
        self.files = rest;
        let picked = Self {
            // The rest keeps the folder, and removes it.
            dir: PathBuf::new(),
            live: self.live.clone(),
            files: picked,
        };
        (self, picked)
    }

    /// Freeze files like this from now on.
    #[cfg(test)]
    pub(crate) fn linked_by(mut self, link: Link) -> Self {
        let live = self.live.as_mut().and_then(Arc::get_mut);
        live.expect("a glance").link = link;
        self
    }

    /// Say of each file how `method` names its content.
    /// [`PublishError::Busy`] when the site changed since the [`glance`].
    pub(crate) async fn hash(&mut self, method: Method) -> Result<(), PublishError> {
        let (mut files, live) = (std::mem::take(&mut self.files), self.live.clone());
        self.files = super::blocking(move || {
            if let Some(live) = live {
                live.hash_all(&mut files, method).map_err(|e| unsure(&e))?;
                return Ok(files);
            }
            let hashes = super::parallel(&files, |file| {
                (method.of)(&file.rel, &mut fs::File::open(&file.path)?)
            });
            for (file, hash) in files.iter_mut().zip(hashes) {
                (file.hash, file.method) = (hash?, Some(method));
            }
            Ok(files)
        })
        .await?;
        Ok(())
    }

    /// Freeze these files of it, as they were at the [`glance`].
    /// [`PublishError::Busy`] when they are not like that any more.
    pub(crate) async fn hold(
        &self,
        files: impl Iterator<Item = &SiteFile>,
    ) -> Result<(), PublishError> {
        let Some(live) = self.live.clone() else {
            return Ok(());
        };
        let files: Vec<&SiteFile> = files.collect();
        // The other thread needs a list of its own, and all of a large site is a
        // lot of memory.
        for part in files.chunks(HELD_AT_ONCE) {
            let live = live.clone();
            let part: Vec<SiteFile> = part.iter().copied().cloned().collect();
            super::blocking(move || {
                let hold = || {
                    make_folders(part.iter().map(|file| &file.path))?;
                    let held = super::parallel(&part, |file| live.hold(file));
                    held.into_iter().collect::<io::Result<()>>()
                };
                hold().map_err(|error| unsure(&error))
            })
            .await?;
        }
        Ok(())
    }
}

impl Drop for Snapshot {
    fn drop(&mut self) {
        if !self.dir.as_os_str().is_empty() {
            out_dir::discard(&self.dir);
        }
    }
}

/// Whatever goes wrong with a site that is not frozen: a copy of it says more.
fn unsure(error: &io::Error) -> PublishError {
    tracing::debug!(%error, "the site is not what it was when a deploy looked at it");
    PublishError::Busy(error.to_string())
}

/// Freeze the site at `public_dir`. [`PublishError::NoSite`] before the first
/// publish. Forms in it are sent to Gesso at `origin`, and page views too when
/// they are `counted`; otherwise it has no script for them.
pub(crate) async fn snapshot(
    public_dir: &Path,
    origin: &str,
    counted: bool,
) -> Result<Snapshot, PublishError> {
    let (dir, origin) = (public_dir.to_path_buf(), origin.to_owned());
    when_free(move || take(&dir, &origin, counted)).await
}

/// Look at the site at `public_dir` and freeze nothing yet, see
/// [`Snapshot::hold`]. `memory` is what the last deploy to this host left.
pub(crate) async fn glance(
    public_dir: &Path,
    origin: &str,
    counted: bool,
    memory: Arc<Memory>,
) -> Result<Snapshot, PublishError> {
    let (dir, origin) = (public_dir.to_path_buf(), origin.to_owned());
    when_free(move || look(&dir, &origin, counted, &memory)).await
}

/// Wait for a publish that is under way, but not for ever.
async fn when_free(
    take: impl Fn() -> Result<Snapshot, PublishError> + Send + Sync + 'static,
) -> Result<Snapshot, PublishError> {
    let deadline = Instant::now() + LOCK_WAIT;
    let take = Arc::new(take);
    loop {
        let take = take.clone();
        let taken = tokio::task::spawn_blocking(move || take())
            .await
            .map_err(|e| std::io::Error::other(format!("copying the site failed: {e}")))?;
        match taken {
            Err(PublishError::Busy(_)) if Instant::now() < deadline => {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            done => return done,
        }
    }
}

/// The folder of the site, while nobody publishes to it, and an empty one for
/// what is taken of it.
fn begin(public_dir: &Path) -> Result<(PathBuf, out_dir::PublishLock, Snapshot), PublishError> {
    if !crate::site::has_published_site(public_dir) {
        return Err(PublishError::NoSite);
    }
    let root = public_dir.canonicalize()?;
    let lock = out_dir::lock(&root)?;
    if out_dir::is_unfinished(&root) {
        return Err(PublishError::Busy(root.display().to_string()));
    }
    let empty = Snapshot {
        dir: out_dir::stage_snapshot(&root)?,
        live: None,
        files: Vec::new(),
    };
    Ok((root, lock, empty))
}

fn look(
    public_dir: &Path,
    origin: &str,
    counted: bool,
    memory: &Arc<Memory>,
) -> Result<Snapshot, PublishError> {
    let (root, _lock, mut site) = begin(public_dir)?;
    let clock = known::clock(&site.dir)?;
    let (found, export) = for_a_host(&root, counted)?;
    let files = found.into_iter().map(|(rel, seen)| SiteFile {
        path: site.dir.join(&rel),
        rel,
        len: seen.len(),
        hash: String::new(),
        method: None,
        sight: Some(seen),
    });
    site.files = files.collect();
    let about = serde_json::to_vec(&(root.to_string_lossy(), origin, counted, &export))
        .map_err(io::Error::from)?;
    site.live = Some(Arc::new(Live {
        root,
        origin: origin.to_owned(),
        export,
        about: blake3::hash(&about),
        clock,
        memory: memory.clone(),
        link: |from, to| fs::hard_link(from, to),
    }));
    Ok(site)
}

pub(super) fn take(
    public_dir: &Path,
    origin: &str,
    counted: bool,
) -> Result<Snapshot, PublishError> {
    let (root, _lock, mut snapshot) = begin(public_dir)?;
    let (found, export) = for_a_host(&root, counted)?;
    let paths: Vec<PathBuf> = found
        .iter()
        .map(|(rel, _)| snapshot.dir.join(rel))
        .collect();
    make_folders(paths.iter())?;
    let linked = super::parallel(&found, |(rel, seen)| {
        let (from, to) = (root.join(rel), snapshot.dir.join(rel));
        let mut len = seen.len();
        let export = export.as_ref().filter(|export| export.concerns(rel));
        let other = match export {
            Some(export) => export.instead_of(rel, &fs::read_to_string(&from)?, origin),
            None => None,
        };
        if let Some(bytes) = other {
            // A new file: writing through a link would change the live site.
            fs::write(&to, &bytes)?;
            len = bytes.len() as u64;
        } else {
            // Not every file system has hard links.
            fs::hard_link(&from, &to).or_else(|_| fs::copy(&from, &to).map(|_| ()))?;
        }
        Ok::<_, io::Error>(SiteFile {
            rel: rel.clone(),
            path: to,
            len,
            hash: String::new(),
            method: None,
            sight: None,
        })
    });
    snapshot.files = linked.into_iter().collect::<Result<_, _>>()?;
    Ok(snapshot)
}

type Found = Vec<(String, Sight)>;

/// What another host gets of the site in `root`, and what to change in it.
fn for_a_host(root: &Path, counted: bool) -> io::Result<(Found, Option<Export>)> {
    let mut found = list(root, "")?;
    let export = Export::read(root, counted);
    if let Some(export) = &export {
        found.retain(|(rel, _)| !export.leaves_out(rel));
    }
    Ok((found, export))
}

/// Make the folders that `files` go to. Those of one come one after the other.
fn make_folders<'a>(files: impl Iterator<Item = &'a PathBuf>) -> io::Result<()> {
    let mut last = None;
    for folder in files.filter_map(|file| file.parent()) {
        if last != Some(folder) {
            fs::create_dir_all(folder)?;
            last = Some(folder);
        }
    }
    Ok(())
}

/// Regular files under `dir`, sorted by path. Links are not followed.
fn list(dir: &Path, prefix: &str) -> io::Result<Found> {
    let mut entries = fs::read_dir(dir)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(fs::DirEntry::file_name);
    // The entries of one collection share a folder.
    let found = super::parallel(&entries, |entry| -> io::Result<Found> {
        let name = entry.file_name();
        let Some(name) = name.to_str().filter(|n| !n.starts_with('.')) else {
            return Ok(Vec::new());
        };
        let kind = entry.file_type()?;
        let rel = format!("{prefix}{name}");
        if kind.is_dir() {
            return list(&entry.path(), &format!("{rel}/"));
        }
        Ok(match kind.is_file() && !is_copy(&entry.path()) {
            true => vec![(rel, Sight::of(&entry.metadata()?))],
            false => Vec::new(),
        })
    });
    let found = found.into_iter().collect::<io::Result<Vec<_>>>()?;
    Ok(found.into_iter().flatten().collect())
}

pub(super) fn routes() -> Router<AppState> {
    Router::new().route("/export.zip", axum::routing::get(download))
}

/// `GET /api/editor/export.zip`: the live site, packed while it is sent.
async fn download(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
) -> Result<Response, ApiError> {
    let Some(Extension(user)) = user else {
        return Err(ApiError::unauthorized());
    };
    user.require(Permission::Edit)?;
    // Each one is a copy of the site on disk and a busy thread.
    let held = state.heavy.download(&user.0.user_id);
    let held = held.ok_or(ApiError::too_many(
        "Your last download of the site is still running. Wait until it is finished.",
    ))?;
    let site = snapshot(&state.public_dir, &state.config.origin, false)
        .await
        .map_err(|e| match e {
            PublishError::NoSite => ApiError::not_found(),
            PublishError::Busy(_) => {
                ApiError::unavailable("The site is being updated. Try again in a moment.")
            }
            e => {
                tracing::error!(error = %e, "site download failed");
                ApiError::internal()
            }
        })?;
    let actor = Some(user.0.user_id.as_str());
    gesso_db::audit::record(
        &mut *gesso_db::turn(&state.pool).await?,
        "site.export",
        actor,
        None,
        None,
        None,
    )
    .await?;
    // `held` goes last: whoever has the whole file may ask for the next one.
    let body = stream((site, held), |(site, _), out| write_zip(site, out));
    Ok(attachment(body, "gesso-site.zip"))
}

/// A ZIP to keep as `name`, which holds nothing but letters, digits, `-` and `.`.
pub(crate) fn attachment(body: Body, name: &str) -> Response {
    let mut res = Response::new(body);
    let h = res.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/zip"),
    );
    let disposition = format!("attachment; filename=\"{name}\"");
    let disposition = HeaderValue::from_str(&disposition);
    h.insert(
        header::CONTENT_DISPOSITION,
        disposition.unwrap_or(HeaderValue::from_static("attachment")),
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

const CHUNK: usize = 64 * 1024;

/// What `write` writes, on a thread that waits whenever the download is slower.
/// `from` is let go of before the download ends.
pub(crate) fn stream<T: Send + 'static>(
    from: T,
    write: impl FnOnce(&T, Chunks) -> io::Result<()> + Send + 'static,
) -> Body {
    let (tx, rx) = mpsc::channel::<io::Result<Bytes>>(8);
    tokio::task::spawn_blocking(move || {
        let out = Chunks {
            tx: tx.clone(),
            buf: Vec::with_capacity(CHUNK),
        };
        // An error ends the response early, so the browser reports a failed
        // download instead of keeping half an archive.
        if let Err(e) = write(&from, out) {
            if e.kind() != io::ErrorKind::BrokenPipe {
                tracing::error!(error = %e, "site download failed");
            }
            let _ = tx.blocking_send(Err(e));
        }
        drop(from);
    });
    Body::from_stream(ReceiverStream::new(rx))
}

fn write_zip(site: &Snapshot, out: Chunks) -> io::Result<()> {
    let mut zip = zip::ZipWriter::new_stream(out);
    for file in &site.files {
        // Images are compressed already; packing them again only costs time.
        let method = if file.rel.starts_with("media/") {
            CompressionMethod::Stored
        } else {
            CompressionMethod::Deflated
        };
        let options = SimpleFileOptions::default()
            .compression_method(method)
            .large_file(file.len >= u64::from(u32::MAX));
        zip.start_file(&file.rel, options)
            .map_err(io::Error::other)?;
        io::copy(&mut fs::File::open(&file.path)?, &mut zip)?;
    }
    zip.finish().map_err(io::Error::other)?.into_inner().flush()
}

pub(crate) struct Chunks {
    tx: mpsc::Sender<io::Result<Bytes>>,
    buf: Vec<u8>,
}

impl Write for Chunks {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.buf.extend_from_slice(bytes);
        if self.buf.len() >= CHUNK {
            self.flush()?;
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.buf.is_empty() {
            return Ok(());
        }
        let chunk = std::mem::replace(&mut self.buf, Vec::with_capacity(CHUNK));
        self.tx
            .blocking_send(Ok(chunk.into()))
            .map_err(|_| io::ErrorKind::BrokenPipe.into())
    }
}
