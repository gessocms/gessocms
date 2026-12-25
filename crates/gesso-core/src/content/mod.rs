//! Structured content: sites, pages, collections, items, versions and changes.
//!
//! No I/O. Storage is in `gesso-db`. See `docs/ARCHITECTURE.md`.

pub mod address;
pub mod binding;
mod collection;
mod extreme;
mod face;
mod field;
mod id;
mod item;
mod page;
mod site;
pub mod value;
mod version;

pub use address::{validate_path, validate_route};
pub use binding::{
    Binding, Dir, Filter, FilterOp, ListConfig, Schema, Shape, SortKey, MAX_LIST_ITEMS,
};
pub use collection::{Collection, SeoFields, Settings};
pub use extreme::{extreme, Extreme};
pub use face::OnSite;
pub use field::{Choice, Field, FieldOptions, FieldType, SubField, MAX_SUB_FIELDS};
pub use id::{
    id_of, made_at, new_id, validate_domain, validate_field_key, validate_id, validate_media_id,
    validate_slug, MAX_DOMAIN_LEN, MAX_FIELD_KEY_LEN, MAX_NAME_LEN, MAX_SLUG_LEN,
};
pub(crate) use item::is_item_prop;
pub use item::{
    check_seo, item_node, item_parts, Item, ItemStatus, LiveItem, ITEM_KIND, PUBLISHED_AT, SEO_KEYS,
};
pub use page::{
    is_address, is_part_slug, is_template_slug, part_slug, template_slug, Node, Page, PageSummary,
    MAX_PAGE_BYTES, MAX_TREE_DEPTH, MAX_TREE_NODES,
};
pub use site::{Site, STARTER_KEY, ZONE_KEY};
pub use value::Problem;
pub use version::{
    Change, ChangeSource, ChangeStatus, Target, TargetKind, Version, VersionKind, VersionSummary,
};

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
    /// Everything that is wrong with an item. Never empty.
    #[error("item has {} problem(s), first: {}", .0.len(), first(.0))]
    Item(Vec<Problem>),
    #[error("field option {option}: {reason}")]
    FieldOption {
        option: &'static str,
        reason: &'static str,
    },
    #[error("binding: {0}")]
    Binding(&'static str),
}

fn first(problems: &[Problem]) -> String {
    problems
        .first()
        .map(|p| format!("{} {}", p.field, p.code))
        .unwrap_or_default()
}
