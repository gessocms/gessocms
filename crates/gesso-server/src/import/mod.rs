//! Imports. [`migrate`] reads exports of other systems, and `jobs` carries them
//! out for the editor.
//!
//! The rest is the older `POST /import`: map a static-site export in a zip onto
//! pages, media and collections in one request.
//!
//! Remote assets are not fetched (fail closed against SSRF). Local images go
//! through the media pipeline. CSS is filtered through `normalize_prop` and
//! `CSS_PROPS`. Writes are one `BEGIN IMMEDIATE` transaction after a slug check.

mod apply;
mod collections;
mod create_page;
mod css;
mod editor_pages;
mod entities;
mod handlers;
mod html;
pub(crate) mod jobs;
pub mod migrate;
mod report;
pub(crate) mod zip;

#[cfg(test)]
mod create_page_tests;
#[cfg(test)]
mod tests;

pub(crate) use editor_pages::{convert, EditorNode};
pub use editor_pages::{load_editor, load_editor_by_id, to_editor, EditorPage};
pub use handlers::router;
