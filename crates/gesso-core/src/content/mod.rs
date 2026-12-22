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
pub use id::{
    new_id, validate_domain, validate_field_key, validate_id, validate_media_id, validate_slug,
    MAX_DOMAIN_LEN, MAX_NAME_LEN, MAX_SLUG_LEN,
};
pub use item::{validate_item_data, Item, ItemStatus};
pub use page::{
    Binding, ListConfig, Node, Page, PageSummary, MAX_LIST_ITEMS, MAX_TREE_DEPTH, MAX_TREE_NODES,
};
pub use site::Site;
pub use version::{Change, ChangeSource, ChangeStatus, TargetKind, Version, VersionSummary};

/// Domain validation failure. Repositories reject these before writing.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ValidationError {
    #[error("invalid id {0:?}")]
    InvalidId(String),
    #[error("invalid slug {0:?}")]
    InvalidSlug(String),
    #[error("invalid field key {0:?}")]
    InvalidFieldKey(String),
    #[error("invalid domain {0:?}")]
    InvalidDomain(String),
    #[error("duplicate node id {0:?}")]
    DuplicateNodeId(String),
    #[error("empty node kind")]
    EmptyNodeKind,
    #[error("{0} must not be empty")]
    Empty(&'static str),
    #[error("{0} is too long")]
    TooLong(&'static str),
    #[error("{0} is out of range")]
    OutOfRange(&'static str),
    #[error("page tree is too deep")]
    TreeTooDeep,
    #[error("page tree has too many nodes")]
    TreeTooLarge,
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
    #[error("invalid patch: {0}")]
    InvalidPatch(&'static str),
    #[error("item data: {0}")]
    ItemData(&'static str),
    #[error("item data field {field}: {reason}")]
    ItemDataField { field: String, reason: &'static str },
}
