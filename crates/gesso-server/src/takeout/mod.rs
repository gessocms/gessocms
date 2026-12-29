//! Everything somebody wrote, to take along: every page and every item as JSON
//! and as Markdown, with the files of the library, in one ZIP. `README.txt` in it
//! says what is where.
//!
//! The database is read in one transaction, so that the parts belong together,
//! and a few hundred rows at a time. The texts go to a file in the folder for
//! uploads first: a download can take an hour, and the database cannot keep one
//! moment open that long. The files of the library follow from where they are.

mod read;

pub(crate) use read::README;
#[cfg(test)]
mod tests;
mod words;

use crate::auth::AuthUser;
use crate::config::Config;
use crate::http::{ApiError, AppState};
use crate::media::{create_spool, Spool};
use crate::publish::archive::{attachment, stream, Chunks};
use axum::extract::{Query, State};
use axum::response::Response;
use axum::routing::get;
use axum::{Extension, Router};
use gesso_core::content::Site;
use gesso_core::roles::{Permission, Role};
use gesso_db::DbError;
use serde::Deserialize;
use sqlx::SqlitePool;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, BufWriter, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::sync::mpsc;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

#[derive(Debug, thiserror::Error)]
pub(crate) enum TakeoutError {
    #[error(transparent)]
    Db(#[from] DbError),
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("{0}")]
    Message(String),
}

impl From<sqlx::Error> for TakeoutError {
    fn from(e: sqlx::Error) -> Self {
        Self::Db(e.into())
    }
}

impl From<serde_json::Error> for TakeoutError {
    fn from(e: serde_json::Error) -> Self {
        Self::Io(e.into())
    }
}

type Done<T> = Result<T, TakeoutError>;

/// How much was packed.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Counts {
    pub pages: u64,
    pub items: u64,
    pub files: u64,
    /// In the library, but not on the disk.
    pub missing: u64,
}

/// What is packed already, and where the rest is.
struct Pack {
    /// A ZIP of all texts.
    texts: Spool,
    /// A line for each file: its name in the ZIP, a tab, and its path.
    files: Spool,
    counts: Counts,
}

// ---------------------------------------------------------------- packing

enum Step {
    Begin(String),
    Bytes(Vec<u8>),
}

/// The ZIP of texts, written on a thread of its own.
struct Texts(mpsc::Sender<Step>);

impl Texts {
    async fn send(&self, step: Step) -> Done<()> {
        // The thread is gone only after an error, which it gives back.
        let sent = self.0.send(step).await;
        sent.map_err(|_| TakeoutError::Message("the texts could not be packed".into()))
    }

    async fn begin(&self, name: impl Into<String>) -> Done<()> {
        self.send(Step::Begin(name.into())).await
    }

    async fn bytes(&self, bytes: Vec<u8>) -> Done<()> {
        self.send(Step::Bytes(bytes)).await
    }

    async fn whole(&self, name: impl Into<String>, bytes: Vec<u8>) -> Done<()> {
        self.begin(name).await?;
        self.bytes(bytes).await
    }
}

fn write_texts(path: &Path, mut steps: mpsc::Receiver<Step>) -> io::Result<()> {
    let mut zip = ZipWriter::new(BufWriter::new(File::create(path)?));
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .large_file(true);
    while let Some(step) = steps.blocking_recv() {
        match step {
            Step::Begin(name) => zip.start_file(name, options).map_err(io::Error::other)?,
            Step::Bytes(bytes) => zip.write_all(&bytes)?,
        }
    }
    let file = zip.finish().map_err(io::Error::other)?;
    file.into_inner().map_err(|e| e.into_error())?.sync_data()
}

/// Whether whoever takes it along may see what only owners see: code from other
/// services.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Everything(bool);

/// Read all of `site`. Unfinished files are kept in `spool` and go with the result.
async fn pack(
    pool: &SqlitePool,
    site: &Site,
    media: &Path,
    spool: &Path,
    all: Everything,
) -> Done<Pack> {
    let (texts, _) = create_spool(spool).await?;
    let (files, _) = create_spool(spool).await?;
    let (tx, rx) = mpsc::channel(8);
    let path = texts.path().to_path_buf();
    let writer = tokio::task::spawn_blocking(move || write_texts(&path, rx));
    let read = read::all(pool, site, media, all, Texts(tx), files.path()).await;
    let written = writer.await.map_err(io::Error::other)?;
    // Why the thread stopped says more than that it did.
    written?;
    Ok(Pack {
        texts,
        files,
        counts: read?,
    })
}

/// The whole ZIP. Runs on a thread that may wait.
fn write_all<W: Write + Seek>(pack: &Pack, mut out: ZipWriter<W>) -> io::Result<W> {
    let mut texts = ZipArchive::new(BufReader::new(File::open(pack.texts.path())?))
        .map_err(io::Error::other)?;
    for at in 0..texts.len() {
        let entry = texts.by_index_raw(at).map_err(io::Error::other)?;
        out.raw_copy_file(entry).map_err(io::Error::other)?;
    }
    for line in BufReader::new(File::open(pack.files.path())?).lines() {
        let line = line?;
        let Some((name, path)) = line.split_once('\t') else {
            continue;
        };
        let mut file = File::open(path)?;
        // Pictures and films are compressed already.
        let options = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Stored)
            .large_file(file.metadata()?.len() >= u64::from(u32::MAX));
        out.start_file(name, options).map_err(io::Error::other)?;
        io::copy(&mut file, &mut out)?;
    }
    out.finish().map_err(io::Error::other)
}

// ------------------------------------------------------------- the editor

pub(crate) fn routes() -> Router<AppState> {
    Router::new().route("/content.zip", get(download))
}

#[derive(Deserialize)]
struct Ask {
    site: Option<String>,
}

/// `GET /api/editor/content.zip`: all content, packed while it is sent.
async fn download(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    Query(ask): Query<Ask>,
) -> Result<Response, ApiError> {
    let Some(Extension(user)) = user else {
        return Err(ApiError::unauthorized());
    };
    user.require(Permission::ManageSettings)?;
    let held = state.heavy.download(&user.0.user_id);
    let held = held.ok_or(ApiError::too_many(
        "Your last download of the site is still running. Wait until it is finished.",
    ))?;
    let site = crate::publish::resolve_site(&state.pool, ask.site.as_deref()).await;
    let site = site.map_err(|_| ApiError::not_found())?;
    let (media, spool) = (state.config.media_dir(), &state.media.spool_dir);
    let all = Everything(user.0.role == Role::Owner);
    let packed = pack(&state.pool, &site, &media, spool, all).await;
    let packed = packed.map_err(|e| {
        tracing::error!(error = %e, "packing the content failed");
        ApiError::internal()
    })?;
    gesso_db::audit::record(
        &mut *gesso_db::turn(&state.pool).await?,
        "content.export",
        Some(&user.0.user_id),
        None,
        None,
        None,
    )
    .await?;
    let body = stream((packed, held), |(packed, _), out: Chunks| {
        let out = write_all(packed, ZipWriter::new_stream(out))?;
        out.into_inner().flush()
    });
    Ok(attachment(body, &file_name(&site)))
}

/// `my-site-content.zip`.
fn file_name(site: &Site) -> String {
    match gesso_core::content::address::slugify(&site.name).as_str() {
        "" => "content.zip".into(),
        name => format!("{name}-content.zip"),
    }
}

// ------------------------------------------------------------ the command

/// Flags for `gesso export`.
#[derive(Debug, Clone, clap::Args)]
pub struct ExportArgs {
    /// The ZIP to write. Default: the name of the site, in the current folder.
    #[arg(long, value_name = "FILE")]
    pub out: Option<PathBuf>,

    /// Site id or domain. Only needed when there are several sites.
    #[arg(long, value_name = "SITE")]
    pub site: Option<String>,
}

/// Works while Gesso is running.
pub async fn run_cli(config: &Config, args: ExportArgs) -> Result<(), Box<dyn std::error::Error>> {
    let gone = Arc::new(AtomicBool::new(false));
    let done = tokio::select! {
        done = export(config, args, &gone) => done?,
        () = crate::http::shutdown_signal() => {
            gone.store(true, Ordering::Relaxed);
            return Err("stopped. Nothing unfinished stays behind".into());
        }
    };
    let (out, counts) = done;
    if counts.missing > 0 {
        eprintln!(
            "warning: {} file(s) of the library are not in {}. media.json in the ZIP names them",
            counts.missing,
            config.media_dir().display()
        );
    }
    println!(
        "wrote {} page(s), {} item(s) and {} file(s) to {}",
        counts.pages,
        counts.items,
        counts.files,
        out.display()
    );
    Ok(())
}

/// Takes the file away again unless it is complete.
struct Partial(Option<PathBuf>);

impl Drop for Partial {
    fn drop(&mut self) {
        if let Some(path) = &self.0 {
            let _ = fs::remove_file(path);
        }
    }
}

/// Fails once nobody waits any more.
struct Until<W>(W, Arc<AtomicBool>);

impl<W: Write> Write for Until<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match self.1.load(Ordering::Relaxed) {
            true => Err(io::Error::other("stopped")),
            false => self.0.write(bytes),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

impl<W: Seek> Seek for Until<W> {
    fn seek(&mut self, to: io::SeekFrom) -> io::Result<u64> {
        self.0.seek(to)
    }
}

async fn export(
    config: &Config,
    args: ExportArgs,
    gone: &Arc<AtomicBool>,
) -> Result<(PathBuf, Counts), Box<dyn std::error::Error>> {
    let pool = crate::startup::open_existing(config).await?;
    let site = crate::publish::resolve_site(&pool, args.site.as_deref()).await?;
    let out = args.out.unwrap_or_else(|| PathBuf::from(file_name(&site)));
    let of_out = |e: io::Error| TakeoutError::Message(format!("{}: {e}", out.display()));
    if let Some(folder) = out.parent().filter(|f| !f.as_os_str().is_empty()) {
        fs::create_dir_all(folder).map_err(of_out)?;
    }
    // Drafts are in it, so it is for nobody else on this computer.
    let file = crate::datadir::create_private_file(&out).map_err(|e| match e.kind() {
        io::ErrorKind::AlreadyExists => TakeoutError::Message(format!(
            "{} exists already. Choose another name with --out",
            out.display()
        )),
        _ => of_out(e),
    })?;
    let mut partial = Partial(Some(out.clone()));
    let packed = pack(
        &pool,
        &site,
        &config.media_dir(),
        &config.uploads_dir(),
        Everything(true),
    )
    .await?;
    pool.close().await;
    let counts = packed.counts.clone();
    let file = Until(BufWriter::new(file), Arc::clone(gone));
    let written = tokio::task::spawn_blocking(move || {
        let Until(file, _) = write_all(&packed, ZipWriter::new(file))?;
        file.into_inner().map_err(|e| e.into_error())?.sync_all()
    });
    written.await?.map_err(of_out)?;
    partial.0 = None;
    Ok((out, counts))
}
