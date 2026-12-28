//! A frozen copy of the live site, for work that takes longer than a publish:
//! downloading the site as a zip, and deploying it.
//!
//! The copy is made of hard links, so it needs no space worth mentioning. It
//! is taken under the publish lock and stays the same however often the site
//! is published while a slow upload is still reading it. Files are read one at
//! a time, so the size of a site is not limited by memory.
//!
//! It holds what another host needs: no compressed copies, which hosts make
//! themselves, and no page-view script, because only Gesso counts views.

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
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;
use zip::write::SimpleFileOptions;
use zip::CompressionMethod;

/// How long to wait for a running publish.
const LOCK_WAIT: Duration = Duration::from_secs(20);

/// A file of the site.
pub(crate) struct SiteFile {
    /// Path from the root of the site, with `/` between folders.
    pub rel: String,
    pub path: PathBuf,
    pub len: u64,
}

/// Removed when dropped.
pub(crate) struct Snapshot {
    dir: PathBuf,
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
            files: picked,
        };
        (self, picked)
    }
}

impl Drop for Snapshot {
    fn drop(&mut self) {
        if !self.dir.as_os_str().is_empty() {
            out_dir::discard(&self.dir);
        }
    }
}

/// Freeze the site at `public_dir`. [`PublishError::NoSite`] before the first
/// publish. Forms in it are sent to Gesso at `origin`, and page views too when
/// they are `counted`; otherwise it has no script for them.
pub(crate) async fn snapshot(
    public_dir: &Path,
    origin: &str,
    counted: bool,
) -> Result<Snapshot, PublishError> {
    let deadline = Instant::now() + LOCK_WAIT;
    loop {
        let (dir, origin) = (public_dir.to_path_buf(), origin.to_owned());
        let taken = tokio::task::spawn_blocking(move || take(&dir, &origin, counted))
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

pub(super) fn take(
    public_dir: &Path,
    origin: &str,
    counted: bool,
) -> Result<Snapshot, PublishError> {
    if !crate::site::has_published_site(public_dir) {
        return Err(PublishError::NoSite);
    }
    let root = public_dir.canonicalize()?;
    let _lock = out_dir::lock(&root)?;
    if out_dir::is_unfinished(&root) {
        return Err(PublishError::Busy(root.display().to_string()));
    }
    let mut snapshot = Snapshot {
        dir: out_dir::stage_snapshot(&root)?,
        files: Vec::new(),
    };
    let mut found = Vec::new();
    list(&root, "", &mut found)?;
    let export = Export::read(&root, counted);
    if let Some(export) = &export {
        found.retain(|(rel, _)| !export.leaves_out(rel));
    }
    let mut last = "";
    for (rel, _) in &found {
        let folder = rel.rsplit_once('/').map_or("", |(folder, _)| folder);
        if folder != last {
            fs::create_dir_all(snapshot.dir.join(folder))?;
            last = folder;
        }
    }
    let linked = super::parallel(&found, |(rel, len)| {
        let (from, to) = (root.join(rel), snapshot.dir.join(rel));
        let other = export
            .as_ref()
            .map(|export| export.replaces(&root, rel, origin));
        if let Some(bytes) = other.transpose()?.flatten() {
            // A new file: writing through a link would change the live site.
            fs::write(&to, &bytes)?;
            return Ok(SiteFile {
                rel: rel.clone(),
                path: to,
                len: bytes.len() as u64,
            });
        }
        // Not every file system has hard links.
        fs::hard_link(&from, &to).or_else(|_| fs::copy(&from, &to).map(|_| ()))?;
        Ok::<_, io::Error>(SiteFile {
            rel: rel.clone(),
            path: to,
            len: *len,
        })
    });
    snapshot.files = linked.into_iter().collect::<Result<_, _>>()?;
    Ok(snapshot)
}

/// Regular files under `dir`, sorted by path. Links are not followed.
fn list(dir: &Path, prefix: &str, out: &mut Vec<(String, u64)>) -> io::Result<()> {
    let mut entries = fs::read_dir(dir)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let name = entry.file_name();
        let Some(name) = name.to_str().filter(|n| !n.starts_with('.')) else {
            continue;
        };
        let kind = entry.file_type()?;
        if kind.is_dir() {
            list(&entry.path(), &format!("{prefix}{name}/"), out)?;
        } else if kind.is_file() && !is_copy(&entry.path()) {
            out.push((format!("{prefix}{name}"), entry.metadata()?.len()));
        }
    }
    Ok(())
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
