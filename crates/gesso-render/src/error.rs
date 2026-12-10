//! Errors from rendering or writing a site.

use std::path::PathBuf;

/// Failure while validating input or writing the output folder.
#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    /// Page slug is not a safe relative path segment.
    #[error("invalid page slug {0:?}")]
    InvalidSlug(String),
    /// Two pages would write the same output path.
    #[error("duplicate page slug {0:?}")]
    DuplicateSlug(String),
    /// Resolved output path would leave the destination directory.
    #[error("output path {0} escapes the destination directory")]
    PathEscape(PathBuf),
    /// Filesystem error.
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}
