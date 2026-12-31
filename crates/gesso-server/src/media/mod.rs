//! Media library: validated uploads, metadata-free re-encoded images, resized
//! variants, documents, audio and video, and cacheable, content-addressed
//! serving.
//!
//! - `sniff`: the accepted types, and a first verdict from the leading bytes
//!   (never the client's `Content-Type`).
//! - `inspect`: the final verdict on everything that is not an image, by its
//!   structure, with the size and length of audio and video.
//! - `raster`: pictures through `gesso_pictures`: size-checked decode, EXIF
//!   orientation, metadata-free re-encode and the 480 / 960 / 1600 px variants.
//! - `svg`: strict allow-list sanitizer built on a real XML parser.
//! - `store`: strict file names, atomic writes under `<data>/media/<aa>/`.
//! - `upload`: receives, checks and stores files; also for imports.
//! - `handlers`: the rest of `/api/editor/media` (guarded, CSRF-protected).
//! - `serve`: the public `/media/{name}` file route.
//!
//! Memory: an upload body is streamed to a temp file under `<data>/uploads`
//! (hashed incrementally), never held in RAM whole while it is read. The
//! in-flight upload count is capped by a semaphore taken before the body is
//! touched; only the CPU-bounded decode step of an image loads the file into
//! memory. Other files are checked by seeking in the temp file.
//!
//! Decoding memory depends on the pixel count and on how much detail there is,
//! which the size of the file tells (a 16 KB GIF can inflate to hundreds of MB,
//! and a small photo saved as PNG is held in several copies). So a decode first
//! reads the header, then takes [`decode_cost`] permits of 1 MiB from a
//! memory-budget semaphore (`--media-memory-mib`), and holds them together with
//! its CPU permit and upload slot until the blocking job really ends, even if
//! the request is cancelled. The file itself is freed as soon as its pixels are
//! read. Peak memory is therefore bounded by the budget plus the file bytes (at
//! most `cpu` x `max_bytes`) that jobs hold while waiting for it, not by a job
//! count. A picture that costs more than a budget that nobody chose takes all of
//! it and is worked on alone.

pub(crate) mod handlers;
pub(crate) mod inspect;
pub(crate) mod marks;
#[cfg(test)]
#[allow(unsafe_code)]
pub(crate) mod memtest;
mod raster;
mod replace;
pub(crate) mod serve;
pub(crate) mod sniff;
pub(crate) mod space;
pub(crate) mod store;
mod svg;
pub(crate) mod upload;
pub(crate) mod uses;
pub(crate) mod webp;

#[cfg(test)]
mod file_tests;
#[cfg(test)]
mod tests;

/// A picture for tests of other parts.
#[cfg(test)]
pub(crate) fn test_png(width: u32, height: u32) -> Vec<u8> {
    raster::testkit::encode_as(sniff::Kind::Png, &raster::testkit::gradient(width, height))
}

pub use handlers::{editor_router, public_router};
pub(crate) use handlers::{going, remove_files, Description, Item};
pub use upload::upload_router;
pub(crate) use upload::{
    content_hash, create_spool, end_ingested, ingest_body, ingest_bytes, ingest_file, ingest_known,
    is_awaited, look_later, rollback_ingested, Ingested, Spool,
};

/// The file of a row in the library, as it was stored.
pub(crate) fn original(dir: &Path, row: &gesso_db::media::Media) -> Option<PathBuf> {
    original_of(dir, &row.id, &row.ext)
}

/// [`original`] of the file with this id and ending.
pub(crate) fn original_of(dir: &Path, id: &str, ext: &str) -> Option<PathBuf> {
    let name = store::FileName {
        hash: id.to_owned(),
        width: None,
        kind: sniff::Kind::from_ext(ext)?,
    };
    Some(name.path(dir))
}

/// SHA-256 of a file.
pub(crate) fn sum_of(path: &Path) -> std::io::Result<String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let (mut sum, mut buf) = (Sha256::new(), vec![0; 64 * 1024]);
    loop {
        match file.read(&mut buf)? {
            0 => break,
            n => sum.update(&buf[..n]),
        }
    }
    Ok(sum.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

use crate::config::Config;
use crate::http::wire::Fail;
use crate::http::ApiError;
use axum::http::StatusCode;
use sniff::Group;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{OwnedMutexGuard, Semaphore};

/// How long an upload or import waits for another task to finish with the
/// same content hash before it is told to retry. Defense against a missed
/// self-deadlock; concurrent work on one hash still serializes.
pub(crate) const HASH_LOCK_WAIT: Duration = Duration::from_secs(10);

/// One async lock per media hash. An upload's write-and-cleanup and a delete
/// of the same hash take it, so neither can remove the files of the other.
/// An entry is removed as soon as its last holder or waiter is done, so the
/// map only holds hashes that are being worked on right now.
#[derive(Default)]
pub(crate) struct HashLocks {
    map: std::sync::Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

pub(crate) struct HashGuard<'a> {
    locks: &'a HashLocks,
    key: String,
    lock: Arc<tokio::sync::Mutex<()>>,
    held: Option<OwnedMutexGuard<()>>,
}

/// Timed out waiting for another task to release a hash lock.
#[derive(Debug)]
pub(crate) struct HashLockTimeout;

impl HashLocks {
    fn entries(&self) -> std::sync::MutexGuard<'_, HashMap<String, Arc<tokio::sync::Mutex<()>>>> {
        self.map.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn prepare(&self, hash: &str) -> HashGuard<'_> {
        let lock = self.entries().entry(hash.to_owned()).or_default().clone();
        // Built before waiting, so a cancelled wait still cleans up.
        HashGuard {
            locks: self,
            key: hash.to_owned(),
            lock,
            held: None,
        }
    }

    /// Wait for and take the lock for `hash`. Tests hold this without a
    /// timeout so they can park a commit or delete behind it.
    #[cfg(test)]
    pub(crate) async fn lock(&self, hash: &str) -> HashGuard<'_> {
        let mut guard = self.prepare(hash);
        guard.held = Some(guard.lock.clone().lock_owned().await);
        guard
    }

    /// Same as [`Self::lock`], but give up after `wait` rather than hanging.
    pub(crate) async fn lock_timeout(
        &self,
        hash: &str,
        wait: Duration,
    ) -> Result<HashGuard<'_>, HashLockTimeout> {
        let mut guard = self.prepare(hash);
        match tokio::time::timeout(wait, guard.lock.clone().lock_owned()).await {
            Ok(held) => {
                guard.held = Some(held);
                Ok(guard)
            }
            Err(_) => Err(HashLockTimeout),
        }
    }

    /// Tasks waiting for the lock of a hash while another holds it. The map
    /// keeps one reference and the held guard two (lock and held); every
    /// waiter adds two (its guard and the clone queued on the mutex).
    #[cfg(test)]
    pub(crate) fn waiters(&self, hash: &str) -> usize {
        self.entries()
            .get(hash)
            .map_or(0, |l| Arc::strong_count(l).saturating_sub(3) / 2)
    }

    /// Hashes currently locked or waited on.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries().len()
    }
}

impl Drop for HashGuard<'_> {
    fn drop(&mut self) {
        self.held = None; // unlock first
        let mut map = self.locks.entries();
        // Every clone comes out of the map under its mutex: the map's own
        // copy plus ours means nobody else holds or waits on this hash.
        if Arc::strong_count(&self.lock) == 2 {
            map.remove(&self.key);
        }
    }
}

/// Most bytes of [`small`]. It travels as text, a third longer.
const MAX_SMALL: u64 = 150 * 1024;

/// A picture of the library in its smallest stored size, for somebody who only
/// has to see what is on it. `None` when there is none that is small enough, or
/// it is a drawing, which is code. Nothing is computed.
pub(crate) async fn small(dir: &std::path::Path, path: &str) -> Option<(&'static str, Vec<u8>)> {
    let name = store::parse_name(path.strip_prefix("/media/")?)?;
    let kind = name.kind;
    let webp = sniff::Kind::Webp;
    let sizes = [
        (Some(VARIANT_WIDTHS[0]), webp),
        (Some(VARIANT_WIDTHS[0]), kind),
        (None, webp),
        (None, kind),
    ];
    for (width, kind) in sizes.into_iter().filter(|_| kind.is_raster()) {
        let file = store::FileName {
            hash: name.hash.clone(),
            width,
            kind,
        };
        let path = file.path(dir);
        let small = tokio::fs::metadata(&path).await;
        if small.is_ok_and(|file| file.len() <= MAX_SMALL) {
            if let Ok(bytes) = tokio::fs::read(&path).await {
                return Some((kind.mime(), bytes));
            }
        }
    }
    None
}

/// Widths of the generated variants. Never upscaled.
pub use gesso_pictures::VARIANT_WIDTHS;

/// Multipart framing and the small text fields ride on top of the file cap.
pub(crate) const BODY_OVERHEAD: usize = 64 * 1024;
pub(crate) const MAX_ALT_CHARS: usize = 300;
pub(crate) const MAX_NAME_CHARS: usize = 120;
pub(crate) const ALT_TOO_LONG: &str = "alt text is too long";

/// Display name only: last path component, on one line, bounded.
/// A name that is cut keeps its extension.
pub(crate) fn clean_name(raw: &str) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or("");
    let odd = |c: char| c.is_control() || matches!(c, '<' | '>' | '"');
    let mut name = gesso_core::names::clean(&base.replace(odd, "")).unwrap_or_default();
    if name.chars().count() > MAX_NAME_CHARS {
        let ext = name
            .rsplit_once('.')
            .map(|(_, ext)| format!(".{ext}"))
            .filter(|ext| ext.len() <= 6)
            .unwrap_or_default();
        let stem = name.chars().take(MAX_NAME_CHARS - ext.len());
        name = stem.chain(ext.chars()).collect();
    }
    if name.is_empty() || name == "." || name == ".." {
        "upload".to_owned()
    } else {
        name
    }
}

/// What kind of picture this is, or `None` for anything the library would not
/// store as one. Reads the size a picture says it has, and no pixel.
pub(crate) fn picture_kind(bytes: &[u8], limits: &Limits) -> Option<sniff::Kind> {
    let sniff::Family::Image(kind) = sniff::family(bytes)? else {
        return None;
    };
    let fits = match kind {
        _ if bytes.len() > limits.max_bytes => false,
        sniff::Kind::Svg => svg::sanitize(bytes).is_ok(),
        kind => raster::pixels(kind, bytes, limits).is_ok(),
    };
    fits.then_some(kind)
}

pub(crate) fn clean_alt(raw: &str) -> Result<String, ApiError> {
    let alt: String = raw.chars().filter(|c| !c.is_control()).collect();
    let alt = alt.trim().to_owned();
    if alt.chars().count() > MAX_ALT_CHARS {
        return Err(ApiError::unprocessable(ALT_TOO_LONG));
    }
    Ok(alt)
}

/// Hard limits applied to every upload.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Bytes of an uploaded image, enforced while streaming.
    pub max_bytes: usize,
    pub max_document_bytes: usize,
    /// Audio and video.
    pub max_av_bytes: usize,
    /// Longest allowed side, in pixels.
    pub max_dimension: u32,
    /// Width x height ceiling (decompression-bomb guard). For animated GIFs
    /// the total over all frames must fit too.
    pub max_pixels: u64,
    pub max_gif_frames: usize,
    /// Bytes the decoder may allocate.
    pub max_alloc: u64,
}

impl Limits {
    pub fn from_config(config: &Config) -> Self {
        Self {
            max_bytes: config.media_max_bytes,
            max_document_bytes: config.media_max_document_bytes,
            max_av_bytes: config.media_max_av_bytes,
            max_dimension: 8192,
            max_pixels: config.media_max_pixels,
            max_gif_frames: 100,
            max_alloc: 256 * 1024 * 1024,
        }
    }

    /// The most bytes a file of this group can have.
    pub fn of(&self, group: Group) -> usize {
        match group {
            Group::Image => self.max_bytes,
            Group::Document => self.max_document_bytes,
            Group::Audio | Group::Video => self.max_av_bytes,
        }
    }

    pub fn largest(&self) -> usize {
        let all = Group::ALL.map(|group| self.of(group));
        all.into_iter().max().unwrap_or_default()
    }

    /// The answer for a refused file, with the limits when it was too large.
    pub(crate) fn refuse(&self, e: MediaError) -> Fail {
        if e == MediaError::TooManyPixels {
            let message = format!(
                "The picture has too many pixels. A JPEG can have {} megapixels and sides of {} pixels, any other picture {} megapixels and sides of {} pixels.",
                self.max_pixels * gesso_pictures::JPEG_PIXELS / 1_000_000,
                self.max_dimension * gesso_pictures::JPEG_SIDES,
                self.max_pixels / 1_000_000,
                self.max_dimension,
            );
            let body = serde_json::json!({ "error": "validation", "message": message });
            return Fail::Body(StatusCode::UNPROCESSABLE_ENTITY, Box::new(body));
        }
        if e != MediaError::TooLarge {
            return e.into();
        }
        // Only the demo has no room for them at all.
        if self.largest() == self.max_bytes && self.max_document_bytes == 0 {
            return ApiError::unprocessable(crate::demo::PICTURES_ONLY).into();
        }
        let message = format!(
            "The file is too large. A picture can have {}, a document {}, audio and video {}.",
            megabytes(self.max_bytes),
            megabytes(self.max_document_bytes),
            megabytes(self.max_av_bytes),
        );
        let body = serde_json::json!({ "error": "payload_too_large", "message": message });
        Fail::Body(StatusCode::PAYLOAD_TOO_LARGE, Box::new(body))
    }
}

/// "25 MB", counted the way people's file managers do closely enough.
pub(crate) fn megabytes(bytes: usize) -> String {
    const KB: usize = 1024;
    if bytes >= KB * KB {
        format!("{} MB", bytes / (KB * KB))
    } else {
        format!("{} KB", bytes.div_ceil(KB))
    }
}

/// Process-wide media state, shared through `AppState`.
pub struct Media {
    pub(crate) dir: PathBuf,
    pub(crate) limits: Limits,
    /// Bounds concurrent decode/encode jobs so uploads cannot starve the server.
    /// Owned permits move into the blocking job, so the cap holds until the
    /// job ends even when the request is cancelled.
    pub(crate) cpu: Arc<Semaphore>,
    /// Bounds in-flight uploads (spool files on disk, bodies being read). A
    /// slot is taken before the first body byte is read, and lives until the
    /// decode job ends.
    pub(crate) uploads: Arc<Semaphore>,
    /// The same for bodies larger than any image, which take longer.
    pub(crate) large_uploads: Arc<Semaphore>,
    /// Decode memory budget in MiB; see [`decode_cost`].
    pub(crate) memory: Arc<Semaphore>,
    /// Size of `memory`.
    pub(crate) memory_total: u32,
    /// Whether somebody chose that size, and so what does not fit is refused.
    is_memory_chosen: bool,
    /// Per-hash locks around writing, cleaning up and deleting files.
    pub(crate) locks: HashLocks,
    pub(crate) arrived: upload::Arrived,
    pub(crate) space: space::Space,
    /// Test hook: lets a test hold decode jobs open.
    #[cfg(test)]
    pub(crate) gate: Arc<memtest::Gate>,
    /// Where upload bodies are spooled while they stream in.
    pub(crate) spool_dir: PathBuf,
}

/// How long an upload waits for a free slot before it is told to retry.
pub(crate) const UPLOAD_WAIT: std::time::Duration = std::time::Duration::from_secs(1);

impl Media {
    pub fn new(config: &Config) -> Self {
        let limits = Limits::from_config(config);
        let largest = decode_cost(limits.max_pixels, limits.max_bytes as u64);
        let chosen = config.media_memory_mib.map(|mib| mib.max(1));
        if let Some(chosen) = chosen.filter(|chosen| *chosen < largest) {
            tracing::warn!(
                chosen,
                needed = largest,
                "--media-memory-mib is too little for the largest images that --media-max-pixels and --media-max-bytes allow: those are refused"
            );
        }
        let memory_total = chosen.unwrap_or_else(crate::room::for_pictures);
        Self::with_memory(config, memory_total, chosen.is_some())
    }

    fn with_memory(config: &Config, memory_total: u32, is_memory_chosen: bool) -> Self {
        let cores = std::thread::available_parallelism().map_or(2, usize::from);
        Self {
            dir: config.media_dir(),
            limits: Limits::from_config(config),
            cpu: Arc::new(Semaphore::new(cores.clamp(1, 4))),
            uploads: Arc::new(Semaphore::new(config.media_max_uploads.max(1))),
            large_uploads: Arc::new(Semaphore::new(config.media_max_uploads.max(1))),
            memory: Arc::new(Semaphore::new(memory_total as usize)),
            memory_total,
            is_memory_chosen,
            locks: HashLocks::default(),
            arrived: upload::Arrived::default(),
            space: space::Space::new(config.media_dir(), config.host.storage_limit()),
            #[cfg(test)]
            gate: Arc::default(),
            spool_dir: config.uploads_dir(),
        }
    }

    /// The library of one of many sites in one process. All of them take their
    /// turns from `all`.
    pub(crate) fn beside(config: &Config, all: &Self) -> Self {
        Self {
            cpu: all.cpu.clone(),
            uploads: all.uploads.clone(),
            large_uploads: all.large_uploads.clone(),
            memory: all.memory.clone(),
            ..Self::with_memory(config, all.memory_total, all.is_memory_chosen)
        }
    }

    /// The permits of `memory` for a decode of this [`decode_cost`]. `None` when
    /// it is refused.
    pub(crate) fn share(&self, cost: u32) -> Option<u32> {
        (cost <= self.memory_total || !self.is_memory_chosen).then(|| cost.min(self.memory_total))
    }
}

/// What a picture takes while it is decoded and written in all sizes, in bytes
/// for each of its pixels and once more for each byte of its file. What is
/// written is about as long as the file and held several times. Measured on the
/// whole server: 12 bytes for each pixel of a JPEG, 15 to 25 of a photo or a
/// cut-out saved as PNG, and 33 to 40 of noise, which is about all of it.
const PER_PIXEL: u64 = 14;
const PER_FILE_BYTE: u64 = 6;

/// Memory-budget permits (MiB) that a picture of so many pixels takes, when its
/// file has so many bytes.
pub(crate) fn decode_cost(pixels: u64, file: u64) -> u32 {
    let own = pixels.saturating_mul(PER_PIXEL);
    let bytes = own.saturating_add(file.saturating_mul(PER_FILE_BYTE));
    u32::try_from(bytes.div_ceil(1024 * 1024))
        .unwrap_or(u32::MAX)
        .max(1)
}

/// Why an upload was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MediaError {
    /// Not one of the accepted types.
    Unsupported,
    /// Right type, but corrupt, empty or otherwise unusable.
    Invalid(&'static str),
    /// Bigger than the byte cap.
    TooLarge,
    /// Over the pixel, dimension or frame limits.
    TooManyPixels,
    /// Needs more memory than somebody chose to give to pictures.
    TooMuchMemory,
    /// The library may not grow so far, see [`space::Space`].
    NoRoom,
    /// Somebody else works with the same file.
    Busy,
    Internal,
}

impl From<MediaError> for ApiError {
    fn from(e: MediaError) -> Self {
        match e {
            MediaError::Unsupported => ApiError::unsupported_type(
                "This type of file is not accepted. Use JPEG, PNG, WebP, GIF or SVG images, \
                 PDF, text, CSV, Word, Excel, PowerPoint or OpenDocument files, \
                 MP3, M4A, Ogg or WAV audio, and MP4 or WebM video.",
            ),
            MediaError::Invalid(m) => ApiError::unprocessable(m),
            MediaError::TooLarge => ApiError::payload_too_large(),
            MediaError::TooManyPixels => {
                ApiError::unprocessable("The picture has too many pixels.")
            }
            MediaError::TooMuchMemory => ApiError::unprocessable(
                "This picture takes more memory than the server has for pictures. Make it smaller.",
            ),
            MediaError::NoRoom => ApiError::no_room(
                "There is no room for this file: the pictures and files here have reached the \
                 limit of this server. Delete some that you do not need, or ask whoever runs the \
                 server for more room.",
            ),
            MediaError::Busy => ApiError::busy(),
            MediaError::Internal => ApiError::internal(),
        }
    }
}

impl From<MediaError> for Fail {
    fn from(e: MediaError) -> Self {
        ApiError::from(e).into()
    }
}
