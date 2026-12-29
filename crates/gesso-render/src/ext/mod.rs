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
pub use files::{extra_files, reads_all_pages};
pub(crate) use files::{extra_files_for, heading_count};
pub use manifest::{Category, Manifest, Permission, CATEGORIES};
pub use runtime::ExtensionRuntime;

pub(crate) use html::{
    contact_form_action, count_words, external_rel, heading_id, heading_place, ids_in, outline,
    own_content, stylesheet, write_contents, write_end, write_head_extras, write_start,
    write_under_heading, Heading,
};
