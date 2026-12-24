//! Domain model and rules for GessoCMS.
//!
//! No I/O lives here: no HTTP, no SQL, no filesystem. Storage is in `gesso-db`,
//! transport is in `gesso-server`. See `docs/ARCHITECTURE.md`.

#![forbid(unsafe_code)]

pub mod changes;
pub mod content;
pub mod css;
pub mod merge;
pub mod ring;
pub mod roles;
pub mod suggest;
pub mod zone;

/// Crate version, from Cargo.toml.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
