//! Domain model and rules for GessoCMS.
//!
//! No I/O lives here: no HTTP, no SQL, no filesystem. Storage is in `gesso-db`,
//! transport is in `gesso-server`. See `docs/ARCHITECTURE.md`.

#![forbid(unsafe_code)]

pub mod addons;
pub mod blocks;
pub mod brush;
pub mod changes;
pub mod content;
pub mod css;
pub mod design;
pub mod find;
pub mod guard;
pub mod hours;
pub mod icons;
pub mod languages;
pub mod local;
pub mod merge;
pub mod mirror;
pub mod names;
pub mod parts;
pub mod pick;
pub mod places;
pub mod reach;
pub mod repeat;
pub mod roles;
pub mod scopes;
pub mod sections;
pub mod suggest;
pub mod terms;
pub mod values;
pub mod zone;

/// Crate version, from Cargo.toml.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
