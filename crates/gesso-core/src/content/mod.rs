//! Structured content: sites, pages, collections, items, versions and changes.
//!
//! No I/O. Storage is in `gesso-db`. See `docs/ARCHITECTURE.md`.

mod collection;
mod id;
mod item;
mod page;
mod site;
mod version;

pub use collection::{Collection, Field, FieldType};
pub use id::{new_id, validate_field_key, validate_id, validate_slug};
pub use item::{validate_item_data, Item, ItemStatus};
pub use page::{Binding, Node, Page};
pub use site::Site;
pub use version::{Change, ChangeSource, ChangeStatus, TargetKind, Version};

/// Domain validation failure. Repositories reject these before writing.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ValidationError {
    #[error("invalid id {0:?}")]
    InvalidId(String),
    #[error("invalid slug {0:?}")]
    InvalidSlug(String),
    #[error("invalid field key {0:?}")]
    InvalidFieldKey(String),
    #[error("duplicate node id {0:?}")]
    DuplicateNodeId(String),
    #[error("empty node kind")]
    EmptyNodeKind,
    #[error("{0} must not be empty")]
    Empty(&'static str),
    #[error("invalid field type {0:?}")]
    InvalidFieldType(String),
    #[error("invalid item status {0:?}")]
    InvalidItemStatus(String),
    #[error("invalid target kind {0:?}")]
    InvalidTargetKind(String),
    #[error("invalid change source {0:?}")]
    InvalidChangeSource(String),
    #[error("invalid change status {0:?}")]
    InvalidChangeStatus(String),
    #[error("item data: {0}")]
    ItemData(&'static str),
    #[error("item data field {field}: {reason}")]
    ItemDataField { field: String, reason: &'static str },
}
