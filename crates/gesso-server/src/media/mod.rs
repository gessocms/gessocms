//! Media library: validated uploads, metadata-free re-encoded images, resized
//! variants and cacheable, content-addressed serving.
//!
//! - `sniff`: decides the type from magic bytes alone (never the filename or
//!   the client's `Content-Type`).
//! - `raster`: size-checked decode, EXIF orientation, metadata-free re-encode
//!   and the 480 / 960 / 1600 px variants.
//! - `svg`: strict allow-list sanitizer built on a real XML parser.
//! - `store`: strict file names, atomic writes under `<data>/media/<aa>/`.
//! - `handlers`: `/api/editor/media` (guarded, CSRF-protected) and the public
//!   `/media/{name}` file route.
//!
//! Memory: an upload body is streamed to a temp file under `<data>/uploads`
//! (hashed incrementally), never held in RAM whole while it is read. The
//! in-flight upload count is capped by a semaphore taken before the body is
//! touched; only the CPU-bounded decode step loads the file into memory.

mod handlers;
mod raster;
mod sniff;
mod store;
mod svg;

#[cfg(test)]
mod tests;

pub use handlers::{editor_router, public_router};

use crate::config::Config;
use crate::http::ApiError;
use std::path::PathBuf;
use tokio::sync::Semaphore;

/// Widths of the generated variants. Never upscaled.
pub const VARIANT_WIDTHS: [u32; 3] = [480, 960, 1600];

/// Multipart framing and the small text fields ride on top of the file cap.
pub(crate) const BODY_OVERHEAD: usize = 64 * 1024;
pub(crate) const MAX_ALT_CHARS: usize = 300;
pub(crate) const MAX_NAME_CHARS: usize = 120;

/// Hard limits applied to every upload.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Bytes of the uploaded file, enforced while streaming.
    pub max_bytes: usize,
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
            max_dimension: 8192,
            max_pixels: config.media_max_pixels,
            max_gif_frames: 100,
            max_alloc: 256 * 1024 * 1024,
        }
    }
}

/// Process-wide media state, shared through `AppState`.
pub struct Media {
    pub(crate) dir: PathBuf,
    pub(crate) limits: Limits,
    /// Bounds concurrent decode/encode jobs so uploads cannot starve the server.
    pub(crate) cpu: Semaphore,
    /// Bounds in-flight uploads (spool files on disk, bodies being read). A
    /// slot is taken before the first body byte is read.
    pub(crate) uploads: Semaphore,
    /// Where upload bodies are spooled while they stream in.
    pub(crate) spool_dir: PathBuf,
}

/// How long an upload waits for a free slot before it is told to retry.
pub(crate) const UPLOAD_WAIT: std::time::Duration = std::time::Duration::from_secs(1);

impl Media {
    pub fn new(config: &Config) -> Self {
        let cores = std::thread::available_parallelism().map_or(2, usize::from);
        Self {
            dir: config.media_dir(),
            limits: Limits::from_config(config),
            cpu: Semaphore::new(cores.clamp(1, 4)),
            uploads: Semaphore::new(config.media_max_uploads.max(1)),
            spool_dir: config.uploads_dir(),
        }
    }
}

/// Why an upload was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MediaError {
    /// Not one of the allowed image types.
    Unsupported,
    /// Right type, but corrupt, empty or otherwise unusable.
    Invalid(&'static str),
    /// Bigger than the byte cap.
    TooLarge,
    /// Over the pixel, dimension or frame limits.
    TooManyPixels,
    Internal,
}

impl From<MediaError> for ApiError {
    fn from(e: MediaError) -> Self {
        match e {
            MediaError::Unsupported => {
                ApiError::unsupported_type("only JPEG, PNG, WebP, GIF and SVG images are accepted")
            }
            MediaError::Invalid(m) => ApiError::unprocessable(m),
            MediaError::TooLarge => ApiError::payload_too_large(),
            MediaError::TooManyPixels => ApiError::unprocessable("image dimensions are too large"),
            MediaError::Internal => ApiError::internal(),
        }
    }
}
