//! First-party, CSP-safe extensions applied at render and static export.
//!
//! Catalog entries are reviewed in-tree. They emit HTML, meta, or extra files
//! with no executable JavaScript and no `unsafe-inline` event handlers or
//! `style=` attributes.

mod catalog;
mod config;
mod files;
mod html;
mod manifest;
mod runtime;

pub use catalog::{catalog, manifest};
pub use config::{merge_config, ConfigError};
pub use files::extra_files;
pub(crate) use files::{extra_files_for, heading_count};
pub use manifest::{Category, Manifest, Permission, CATEGORIES};
pub use runtime::ExtensionRuntime;

pub(crate) use html::{
    collect_headings, contact_form_action, count_words, external_rel, heading_id, stylesheet,
    write_body_end, write_body_start, write_head_extras, write_reading_time, Heading,
};
