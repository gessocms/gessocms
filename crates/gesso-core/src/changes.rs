//! Patch format for edits to a page tree (and later, collection items).
//!
//! Pure logic: no I/O. The editor and the server both apply the same ops.
//! Every patch has an inverse: `apply(tree, patch)` then `apply(result, inverse)`
//! yields the original tree. Undo is that inverse; redo is the original patch.
//!
//! The JSON form is a compact array of ops, matching the editor's `Patch`.
//! `set` / `unset` write **field** keys (`[a-z][a-z0-9_]*`, collection schema
//! on items). `set_style` / `unset_style` write **CSS** keys, which must
//! normalize to a property of `styles.json`, optionally behind the prefixes of
//! [`crate::css::Key`]. The two never share a check. `set_binding` connects a
//! node to a collection. Which kinds of block there are, and which props each
//! takes, is in [`crate::blocks`].
//! `set` always has a `value` (JSON `null` is a real value).
//!
//! Persistence (rest of #9): the server stores a change log (`source`, `status`)
//! and named versions. It must call [`apply_mut`] (or [`apply`]) before writing.
//!
//! This [`Node`] (`props`, `style`, `content`) is the apply/editor tree.

use crate::blocks::{self, PropType};
use crate::content::{value, Binding, ValidationError, ITEM_KIND};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashSet};
use std::fmt;

/// Hard caps so a hostile patch cannot blow CPU or memory. The server should
/// reject bodies that deserialize to more than this; `apply` enforces it too.
pub const MAX_OPS: usize = 256;
pub const MAX_NODES: usize = 4096;
pub const MAX_DEPTH: usize = 32;
pub const MAX_CHILDREN: usize = 512;
pub const MAX_ID_LEN: usize = 64;
pub const MAX_PROP_LEN: usize = 64;
pub const MAX_STRING_LEN: usize = 32 * 1024;
pub const MAX_VALUE_WEIGHT: usize = 32 * 1024;
pub const MAX_PATCH_WEIGHT: usize = 64 * 1024;

/// Which size caps a patch has to keep.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Caps {
    /// Stored inverses: the content was there before.
    Off,
    Page,
    /// Articles are longer than any block of a page.
    Item,
}

impl Caps {
    fn string(self) -> usize {
        match self {
            Self::Off => usize::MAX,
            Self::Page => MAX_STRING_LEN,
            Self::Item => value::MAX_TEXT,
        }
    }

    fn value(self) -> usize {
        match self {
            Self::Off => usize::MAX,
            Self::Page => MAX_VALUE_WEIGHT,
            Self::Item => value::MAX_ITEM_BYTES,
        }
    }

    fn patch(self) -> usize {
        match self {
            Self::Off => usize::MAX,
            Self::Page => MAX_PATCH_WEIGHT,
            Self::Item => value::MAX_ITEM_BYTES + MAX_PATCH_WEIGHT,
        }
    }
}

/// One element in a layout tree. Independent of `content::Node` so this file
/// does not collide with the content-model work in #2.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub id: String,
    pub kind: String,
    /// Content / collection-field values. Keys are [`crate::content::validate_field_key`].
    #[serde(default)]
    pub props: BTreeMap<String, Value>,
    /// CSS declarations. Keys pass [`crate::css::normalize_style_key`].
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub style: BTreeMap<String, Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    /// Part of the node so every op and its inverse carry it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binding: Option<Binding>,
    #[serde(default)]
    pub children: Vec<Node>,
}

/// Who produced a change. Stored with the log (`source` column).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChangeSource {
    User,
    Ai,
}

impl ChangeSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Ai => "ai",
        }
    }
}

impl std::str::FromStr for ChangeSource {
    type Err = ChangeError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "user" => Ok(Self::User),
            "ai" => Ok(Self::Ai),
            _ => Err(ChangeError::InvalidSource),
        }
    }
}

/// Lifecycle of a persisted change. Stored with the log (`status` column).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChangeStatus {
    Proposed,
    Kept,
    Undone,
}

impl ChangeStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Proposed => "proposed",
            Self::Kept => "kept",
            Self::Undone => "undone",
        }
    }

    /// `proposed → kept`, `proposed → undone`, `kept → undone`.
    pub fn can_transition(self, to: Self) -> bool {
        matches!(
            (self, to),
            (Self::Proposed, Self::Kept | Self::Undone) | (Self::Kept, Self::Undone)
        )
    }
}

impl std::str::FromStr for ChangeStatus {
    type Err = ChangeError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "proposed" => Ok(Self::Proposed),
            "kept" => Ok(Self::Kept),
            "undone" => Ok(Self::Undone),
            _ => Err(ChangeError::InvalidStatus),
        }
    }
}

/// A list of ops. Serialized as a JSON array.
pub type Patch = Vec<Op>;

/// One edit. Internally tagged with `"op"` so the payload stays small.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Op {
    Insert {
        parent: String,
        index: u32,
        node: Node,
    },
    Remove {
        id: String,
    },
    Move {
        id: String,
        parent: String,
        index: u32,
    },
    /// Set a field prop. `value` is always present; JSON `null` is `Value::Null`.
    Set {
        id: String,
        prop: String,
        value: Value,
    },
    /// Remove a field prop. Inverse of [`Op::Set`] when the prop was missing.
    Unset {
        id: String,
        prop: String,
    },
    /// Set a CSS declaration. The key must normalize to an allowlisted property.
    SetStyle {
        id: String,
        prop: String,
        value: Value,
    },
    /// Remove a CSS declaration. Inverse of [`Op::SetStyle`] when it was missing.
    UnsetStyle {
        id: String,
        prop: String,
    },
    /// Literal content on a node (as opposed to a style/data prop).
    SetContent {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        content: Option<String>,
    },
    /// Connect a node to a collection, or disconnect it (`null` or absent).
    SetBinding {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        binding: Option<Binding>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChangeError {
    TooManyOps,
    PatchTooLarge,
    InvalidId,
    InvalidKind,
    InvalidProp,
    InvalidBinding(&'static str),
    DuplicateId,
    NodeNotFound,
    ParentNotFound,
    CannotModifyRoot,
    IndexOutOfRange,
    Cycle,
    TreeTooDeep,
    TreeTooLarge,
    TooManyChildren,
    ValueTooLarge,
    StringTooLong,
    InvalidSource,
    InvalidStatus,
}

impl ChangeError {
    /// What is wrong, in words that are safe to show to the caller.
    pub fn reason(&self) -> &'static str {
        match self {
            Self::TooManyOps => "patch has too many ops",
            Self::PatchTooLarge => "patch exceeds size limit",
            Self::InvalidId => "invalid node id",
            Self::InvalidKind => "invalid node kind",
            Self::InvalidProp => "invalid prop name",
            Self::InvalidBinding(reason) => reason,
            Self::DuplicateId => "duplicate node id",
            Self::NodeNotFound => "node not found",
            Self::ParentNotFound => "parent not found",
            Self::CannotModifyRoot => "cannot remove or move the root",
            Self::IndexOutOfRange => "index out of range",
            Self::Cycle => "cannot move a node into itself",
            Self::TreeTooDeep => "tree exceeds depth limit",
            Self::TreeTooLarge => "tree exceeds node limit",
            Self::TooManyChildren => "node has too many children",
            Self::ValueTooLarge => "value exceeds size limit",
            Self::StringTooLong => "string exceeds size limit",
            Self::InvalidSource => "invalid change source",
            Self::InvalidStatus => "invalid change status",
        }
    }
}

impl fmt::Display for ChangeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.reason())
    }
}

impl std::error::Error for ChangeError {}

/// Apply `patch` and return a new tree. Clones once. The input is never mutated.
pub fn apply(tree: &Node, patch: &[Op]) -> Result<Node, ChangeError> {
    let mut next = tree.clone();
    apply_mut(&mut next, patch)?;
    Ok(next)
}

/// Inverse ops, reversed so they undo `patch` when applied to the result of
/// `apply(tree, patch)`. Clones once (needed for intermediate state).
pub fn invert(tree: &Node, patch: &[Op]) -> Result<Patch, ChangeError> {
    let mut cur = tree.clone();
    apply_mut(&mut cur, patch)
}

/// Apply `patch` in place and return its inverse. On error, `tree` is restored.
/// This is the server path: no extra clone beyond what the ops themselves need.
pub fn apply_mut(tree: &mut Node, patch: &[Op]) -> Result<Patch, ChangeError> {
    let caps = if tree.kind == ITEM_KIND {
        Caps::Item
    } else {
        Caps::Page
    };
    apply_mut_with(tree, patch, caps)
}

/// Like [`apply_mut`] for stored inverses (undo). Inverses carry content that
/// was already on the page, so the user-input size caps (op count, patch
/// weight, string and value length) are skipped. Structure checks still run.
pub fn apply_inverse_mut(tree: &mut Node, patch: &[Op]) -> Result<Patch, ChangeError> {
    apply_mut_with(tree, patch, Caps::Off)
}

fn apply_mut_with(tree: &mut Node, patch: &[Op], caps: Caps) -> Result<Patch, ChangeError> {
    if caps != Caps::Off {
        check_patch(patch, caps)?;
    }
    // An item is a flat set of fields.
    if tree.kind == ITEM_KIND
        && !patch
            .iter()
            .all(|op| matches!(op, Op::Set { .. } | Op::Unset { .. }))
    {
        return Err(ChangeError::InvalidProp);
    }
    let mut ids = HashSet::new();
    collect_ids(tree, &mut ids);
    let mut invs = Vec::with_capacity(patch.len());
    for op in patch {
        let inv = match invert_op(tree, op) {
            Ok(i) => i,
            Err(e) => {
                rollback(tree, &invs, &mut ids);
                return Err(e);
            }
        };
        if let Err(e) = apply_op(tree, op, &mut ids, caps) {
            rollback(tree, &invs, &mut ids);
            return Err(e);
        }
        invs.push(inv);
    }
    invs.reverse();
    Ok(invs)
}

/// `apply` then inverse identity helper used by tests and, later, the server.
pub fn apply_inverse_is_identity(tree: &Node, patch: &[Op]) -> Result<bool, ChangeError> {
    let mut after = tree.clone();
    let inv = apply_mut(&mut after, patch)?;
    apply_inverse_mut(&mut after, &inv)?;
    Ok(after == *tree)
}

// Earlier inverses may restore content larger than the caps, so skip them here.
fn rollback(tree: &mut Node, invs: &[Op], ids: &mut HashSet<String>) {
    for inv in invs.iter().rev() {
        let _ = apply_op(tree, inv, ids, Caps::Off);
    }
}

fn check_patch(patch: &[Op], caps: Caps) -> Result<(), ChangeError> {
    if patch.len() > MAX_OPS {
        return Err(ChangeError::TooManyOps);
    }
    let mut weight = 0usize;
    for op in patch {
        weight = weight.saturating_add(op_weight(op));
        if weight > caps.patch() {
            return Err(ChangeError::PatchTooLarge);
        }
    }
    Ok(())
}

/// `caps` enables the size caps (string and value length); structure checks always run.
fn apply_op(
    tree: &mut Node,
    op: &Op,
    ids: &mut HashSet<String>,
    caps: Caps,
) -> Result<(), ChangeError> {
    match op {
        Op::Insert {
            parent,
            index,
            node,
        } => {
            check_id(parent)?;
            check_new_subtree(ids, node, caps)?;
            let depth = depth_of(tree, parent).ok_or(ChangeError::ParentNotFound)?;
            if depth + 1 + subtree_height(node) > MAX_DEPTH {
                return Err(ChangeError::TreeTooDeep);
            }
            if ids.len() + count_nodes(node) > MAX_NODES {
                return Err(ChangeError::TreeTooLarge);
            }
            let p = find_mut(tree, parent).ok_or(ChangeError::ParentNotFound)?;
            let i = *index as usize;
            if i > p.children.len() {
                return Err(ChangeError::IndexOutOfRange);
            }
            if p.children.len() >= MAX_CHILDREN {
                return Err(ChangeError::TooManyChildren);
            }
            p.children.insert(i, node.clone());
            collect_ids(node, ids);
            Ok(())
        }
        Op::Remove { id } => {
            check_id(id)?;
            let taken = take_node(tree, id)?.2;
            drop_ids(&taken, ids);
            Ok(())
        }
        Op::Move { id, parent, index } => {
            check_id(id)?;
            check_id(parent)?;
            if id == parent {
                return Err(ChangeError::Cycle);
            }
            let (from_id, from_i, node) = take_node(tree, id)?;
            if contains_id(&node, parent) {
                restore(tree, &from_id, from_i, node);
                return Err(ChangeError::Cycle);
            }
            let dest_depth = match depth_of(tree, parent) {
                Some(d) => d,
                None => {
                    restore(tree, &from_id, from_i, node);
                    return Err(ChangeError::ParentNotFound);
                }
            };
            if dest_depth + 1 + subtree_height(&node) > MAX_DEPTH {
                restore(tree, &from_id, from_i, node);
                return Err(ChangeError::TreeTooDeep);
            }
            let p = find_mut(tree, parent).expect("depth_of found parent");
            let i = *index as usize;
            if i > p.children.len() {
                restore(tree, &from_id, from_i, node);
                return Err(ChangeError::IndexOutOfRange);
            }
            if p.children.len() >= MAX_CHILDREN {
                restore(tree, &from_id, from_i, node);
                return Err(ChangeError::TooManyChildren);
            }
            p.children.insert(i, node);
            Ok(())
        }
        Op::Set { id, prop, value } => {
            check_id(id)?;
            check_value(value, caps)?;
            let n = find_mut(tree, id).ok_or(ChangeError::NodeNotFound)?;
            let key = field_key(&n.kind, prop);
            check_field_key(&n.kind, key, caps)?;
            check_prop_value(&n.kind, key, value)?;
            n.props.insert(key.to_owned(), value.clone());
            Ok(())
        }
        Op::Unset { id, prop } => {
            check_id(id)?;
            let n = find_mut(tree, id).ok_or(ChangeError::NodeNotFound)?;
            let key = field_key(&n.kind, prop);
            check_field_key(&n.kind, key, caps)?;
            n.props.remove(key);
            Ok(())
        }
        Op::SetStyle { id, prop, value } => {
            check_id(id)?;
            let n = find_mut(tree, id).ok_or(ChangeError::NodeNotFound)?;
            let key = check_style_key(&n.kind, prop, value, caps)?;
            n.style.insert(key, value.clone());
            Ok(())
        }
        Op::UnsetStyle { id, prop } => {
            check_id(id)?;
            let key = style_key(prop)?;
            let n = find_mut(tree, id).ok_or(ChangeError::NodeNotFound)?;
            n.style.remove(&key);
            Ok(())
        }
        Op::SetContent { id, content } => {
            check_id(id)?;
            if content.as_ref().is_some_and(|s| s.len() > caps.string()) {
                return Err(ChangeError::StringTooLong);
            }
            let n = find_mut(tree, id).ok_or(ChangeError::NodeNotFound)?;
            n.content = content.clone();
            Ok(())
        }
        Op::SetBinding { id, binding } => {
            check_id(id)?;
            check_binding(binding.as_ref())?;
            let n = find_mut(tree, id).ok_or(ChangeError::NodeNotFound)?;
            n.binding = binding.clone();
            Ok(())
        }
    }
}

pub(crate) fn invert_op(tree: &Node, op: &Op) -> Result<Op, ChangeError> {
    match op {
        Op::Insert { node, .. } => {
            check_id(&node.id)?;
            Ok(Op::Remove {
                id: node.id.clone(),
            })
        }
        Op::Remove { id } => {
            check_id(id)?;
            if *id == tree.id {
                return Err(ChangeError::CannotModifyRoot);
            }
            let parent = find_parent(tree, id).ok_or(ChangeError::NodeNotFound)?;
            let index = parent
                .children
                .iter()
                .position(|c| c.id == *id)
                .ok_or(ChangeError::NodeNotFound)?;
            Ok(Op::Insert {
                parent: parent.id.clone(),
                index: index as u32,
                node: parent.children[index].clone(),
            })
        }
        Op::Move { id, .. } => {
            check_id(id)?;
            if *id == tree.id {
                return Err(ChangeError::CannotModifyRoot);
            }
            let parent = find_parent(tree, id).ok_or(ChangeError::NodeNotFound)?;
            let index = parent
                .children
                .iter()
                .position(|c| c.id == *id)
                .ok_or(ChangeError::NodeNotFound)?;
            Ok(Op::Move {
                id: id.clone(),
                parent: parent.id.clone(),
                index: index as u32,
            })
        }
        Op::Set { id, prop, .. } | Op::Unset { id, prop } => {
            check_id(id)?;
            let n = find(tree, id).ok_or(ChangeError::NodeNotFound)?;
            let key = field_key(&n.kind, prop);
            Ok(match n.props.get(key) {
                Some(old) => Op::Set {
                    id: id.clone(),
                    prop: key.to_owned(),
                    value: old.clone(),
                },
                None => Op::Unset {
                    id: id.clone(),
                    prop: key.to_owned(),
                },
            })
        }
        Op::SetStyle { id, prop, .. } => {
            check_id(id)?;
            let key = style_key(prop)?;
            let n = find(tree, id).ok_or(ChangeError::NodeNotFound)?;
            Ok(match n.style.get(&key) {
                Some(old) => Op::SetStyle {
                    id: id.clone(),
                    prop: key,
                    value: old.clone(),
                },
                None => Op::UnsetStyle {
                    id: id.clone(),
                    prop: key,
                },
            })
        }
        Op::UnsetStyle { id, prop } => {
            check_id(id)?;
            let key = style_key(prop)?;
            let n = find(tree, id).ok_or(ChangeError::NodeNotFound)?;
            Ok(match n.style.get(&key) {
                Some(old) => Op::SetStyle {
                    id: id.clone(),
                    prop: key,
                    value: old.clone(),
                },
                None => Op::UnsetStyle {
                    id: id.clone(),
                    prop: key,
                },
            })
        }
        Op::SetContent { id, .. } => {
            check_id(id)?;
            let n = find(tree, id).ok_or(ChangeError::NodeNotFound)?;
            Ok(Op::SetContent {
                id: id.clone(),
                content: n.content.clone(),
            })
        }
        Op::SetBinding { id, .. } => {
            check_id(id)?;
            let n = find(tree, id).ok_or(ChangeError::NodeNotFound)?;
            Ok(Op::SetBinding {
                id: id.clone(),
                binding: n.binding.clone(),
            })
        }
    }
}

fn take_node(tree: &mut Node, id: &str) -> Result<(String, u32, Node), ChangeError> {
    if tree.id == id {
        return Err(ChangeError::CannotModifyRoot);
    }
    take_rec(tree, id).ok_or(ChangeError::NodeNotFound)
}

fn take_rec(node: &mut Node, id: &str) -> Option<(String, u32, Node)> {
    if let Some(i) = node.children.iter().position(|c| c.id == id) {
        let taken = node.children.remove(i);
        return Some((node.id.clone(), i as u32, taken));
    }
    for c in &mut node.children {
        if let Some(got) = take_rec(c, id) {
            return Some(got);
        }
    }
    None
}

fn restore(tree: &mut Node, parent: &str, index: u32, node: Node) {
    if let Some(p) = find_mut(tree, parent) {
        let i = (index as usize).min(p.children.len());
        p.children.insert(i, node);
    }
}

pub fn find<'a>(node: &'a Node, id: &str) -> Option<&'a Node> {
    if node.id == id {
        return Some(node);
    }
    node.children.iter().find_map(|c| find(c, id))
}

fn find_mut<'a>(node: &'a mut Node, id: &str) -> Option<&'a mut Node> {
    if node.id == id {
        return Some(node);
    }
    node.children.iter_mut().find_map(|c| find_mut(c, id))
}

fn find_parent<'a>(node: &'a Node, id: &str) -> Option<&'a Node> {
    if node.children.iter().any(|c| c.id == id) {
        return Some(node);
    }
    node.children.iter().find_map(|c| find_parent(c, id))
}

fn contains_id(node: &Node, id: &str) -> bool {
    node.id == id || node.children.iter().any(|c| contains_id(c, id))
}

pub(crate) fn count_nodes(node: &Node) -> usize {
    1 + node.children.iter().map(count_nodes).sum::<usize>()
}

fn subtree_height(node: &Node) -> usize {
    node.children
        .iter()
        .map(subtree_height)
        .max()
        .map(|h| h + 1)
        .unwrap_or(0)
}

fn depth_of(node: &Node, id: &str) -> Option<usize> {
    if node.id == id {
        return Some(0);
    }
    node.children
        .iter()
        .find_map(|c| depth_of(c, id).map(|d| d + 1))
}

fn collect_ids(node: &Node, ids: &mut HashSet<String>) {
    ids.insert(node.id.clone());
    for c in &node.children {
        collect_ids(c, ids);
    }
}

fn drop_ids(node: &Node, ids: &mut HashSet<String>) {
    ids.remove(&node.id);
    for c in &node.children {
        drop_ids(c, ids);
    }
}

/// Whether a whole page from elsewhere holds only what an edit could have put
/// there. `tree` is as [`editor_page_tree`] gives it: its root is the page.
pub fn check_page(tree: &Node) -> Result<(), ChangeError> {
    check_id(&tree.id)?;
    if tree.kind != "page" || tree.content.is_some() {
        return Err(ChangeError::InvalidKind);
    }
    // The looks of a shared part, and nothing else.
    for (key, value) in &tree.props {
        blocks::part_prop(&tree.kind, key).ok_or(ChangeError::InvalidKind)?;
        check_prop_value(&tree.kind, key, value)?;
    }
    for (key, value) in &tree.style {
        check_style_key(&tree.kind, key, value, Caps::Page)?;
    }
    check_binding(tree.binding.as_ref())?;
    if tree.children.len() > MAX_CHILDREN {
        return Err(ChangeError::TooManyChildren);
    }
    let mut seen = HashSet::from([tree.id.as_str()]);
    for child in &tree.children {
        check_subtree(child, 1, &mut seen, Caps::Page)?;
    }
    Ok(())
}

fn check_new_subtree(
    tree_ids: &HashSet<String>,
    node: &Node,
    caps: Caps,
) -> Result<(), ChangeError> {
    let mut seen = HashSet::new();
    check_subtree(node, 0, &mut seen, caps)?;
    for id in &seen {
        if tree_ids.contains(*id) {
            return Err(ChangeError::DuplicateId);
        }
    }
    Ok(())
}

fn check_subtree<'a>(
    node: &'a Node,
    depth: usize,
    seen: &mut HashSet<&'a str>,
    caps: Caps,
) -> Result<(), ChangeError> {
    if depth > MAX_DEPTH {
        return Err(ChangeError::TreeTooDeep);
    }
    check_id(&node.id)?;
    check_kind(&node.kind, caps)?;
    if !seen.insert(node.id.as_str()) {
        return Err(ChangeError::DuplicateId);
    }
    if seen.len() > MAX_NODES {
        return Err(ChangeError::TreeTooLarge);
    }
    if node.children.len() > MAX_CHILDREN {
        return Err(ChangeError::TooManyChildren);
    }
    if node
        .content
        .as_ref()
        .is_some_and(|s| s.len() > caps.string())
    {
        return Err(ChangeError::StringTooLong);
    }
    for (k, v) in &node.props {
        // A page keeps the words of a block under either name.
        check_field_key(&node.kind, field_key(&node.kind, k), caps)?;
        check_value(v, caps)?;
        check_prop_value(&node.kind, k, v)?;
    }
    for (k, v) in &node.style {
        check_style_key(&node.kind, k, v, caps)?;
    }
    check_binding(node.binding.as_ref())?;
    for c in &node.children {
        check_subtree(c, depth + 1, seen, caps)?;
    }
    Ok(())
}

fn check_id(id: &str) -> Result<(), ChangeError> {
    if valid_token(id, MAX_ID_LEN) {
        Ok(())
    } else {
        Err(ChangeError::InvalidId)
    }
}

/// Undo may bring back a kind that an import or another version stored.
fn check_kind(kind: &str, caps: Caps) -> Result<(), ChangeError> {
    let known = match caps {
        Caps::Off => valid_token(kind, MAX_ID_LEN),
        _ => blocks::block(kind).is_some(),
    };
    known.then_some(()).ok_or(ChangeError::InvalidKind)
}

/// How a bound date or number is written, in the language of the site.
pub const FORMATS: &[&str] = &[
    "date:iso",
    "date:long",
    "date:medium",
    "number:0",
    "number:2",
];

/// Whether an edit may write `prop` on a node of this kind.
fn check_field_key(kind: &str, prop: &str, caps: Caps) -> Result<(), ChangeError> {
    let known = if kind == ITEM_KIND {
        crate::content::is_item_prop(prop)
    } else if caps == Caps::Off {
        crate::content::validate_field_key(prop).is_ok()
    } else {
        blocks::prop(edited_as(kind), prop).is_some()
    };
    let safe = !matches!(prop, "__proto__" | "constructor" | "prototype");
    (known && safe)
        .then_some(())
        .ok_or(ChangeError::InvalidProp)
}

/// The kind whose rules a stored block follows. One that is in no list draws as
/// a plain box, and the editor shows it as one.
fn edited_as(kind: &str) -> &str {
    let (kind, _) = block_kind(kind);
    if blocks::block(kind).is_some() || kind == "page" {
        kind
    } else {
        "container"
    }
}

/// The prop an op writes. A button's text is its `label`: with both names in
/// use, an edit to one was hidden by the other when the page was stored.
fn field_key<'a>(kind: &str, prop: &'a str) -> &'a str {
    if prop == "text" && kind != ITEM_KIND {
        blocks::text_prop(kind)
    } else {
        prop
    }
}

fn check_binding(binding: Option<&Binding>) -> Result<(), ChangeError> {
    binding.map_or(Ok(()), |b| {
        b.validate().map_err(|e| {
            ChangeError::InvalidBinding(match e {
                ValidationError::Binding(reason) => reason,
                ValidationError::OutOfRange("limit") => "a list shows 1 to 1000 items",
                ValidationError::OutOfRange("per_page") => "a page of a list has 1 to 200 items",
                _ => "invalid collection binding",
            })
        })
    })
}

fn style_key(prop: &str) -> Result<String, ChangeError> {
    crate::css::normalize_style_key(prop).ok_or(ChangeError::InvalidProp)
}

fn check_style_key(kind: &str, prop: &str, v: &Value, caps: Caps) -> Result<String, ChangeError> {
    if caps == Caps::Off && crate::css::is_reserved_key(prop) {
        return Ok(prop.to_owned());
    }
    let key = style_key(prop)?;
    if caps != Caps::Off && blocks::block(kind).is_some_and(|block| !block.styled) {
        return Err(ChangeError::InvalidProp);
    }
    if let Some(state) = crate::css::Key::split(&key).when() {
        if !blocks::block(edited_as(kind)).is_some_and(|block| block.has_state(state)) {
            return Err(ChangeError::InvalidProp);
        }
    }
    match v {
        Value::String(s) if crate::css::sanitize_style(&key, s).is_some() => Ok(key),
        _ => Err(ChangeError::InvalidProp),
    }
}

fn valid_token(s: &str, max: usize) -> bool {
    let b = s.as_bytes();
    (1..=max).contains(&b.len())
        && b.iter()
            .all(|c| c.is_ascii_alphanumeric() || *c == b'-' || *c == b'_')
}

fn check_value(v: &Value, caps: Caps) -> Result<(), ChangeError> {
    if value_weight(v) > caps.value() {
        return Err(ChangeError::ValueTooLarge);
    }
    check_value_depth(v, 0, caps)
}

/// Characters `sanitize_url` also refuses: browsers treat `\` like `/`.
fn href_chars_ok(s: &str) -> bool {
    !s.chars()
        .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '<' | '>' | '"' | '\'' | '\\'))
}

/// HTML fragment id: `[A-Za-z][A-Za-z0-9-]{0,63}`.
pub fn looks_like_anchor(s: &str) -> bool {
    let b = s.as_bytes();
    (1..=64).contains(&b.len())
        && b[0].is_ascii_alphabetic()
        && b.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'-')
}

/// `http(s)`, `mailto`, `tel`, site-absolute `/…`, or in-page `#…`.
pub fn looks_like_href(s: &str) -> bool {
    if !href_chars_ok(s) {
        return false;
    }
    let l = s.to_ascii_lowercase();
    l.starts_with("https://")
        || l.starts_with("http://")
        || l.starts_with("mailto:")
        || l.starts_with("tel:")
        || (s.starts_with('/') && !s.starts_with("//"))
        || s.starts_with('#')
}

/// `code:<id>`: what an owner let in from another service, on a block that
/// shows it. Anywhere else it leads nowhere.
pub fn looks_like_code(s: &str) -> bool {
    s.strip_prefix("code:")
        .is_some_and(|id| crate::content::validate_id(id).is_ok())
}

/// Href schemes plus `data:image/…` for inline images.
pub fn looks_like_img(s: &str) -> bool {
    href_chars_ok(s) && (looks_like_href(s) || s.to_ascii_lowercase().starts_with("data:image/"))
}

fn check_prop_value(kind: &str, prop: &str, value: &Value) -> Result<(), ChangeError> {
    // Values of an item are checked against its collection.
    if kind == ITEM_KIND {
        return Ok(());
    }
    match blocks::stored_prop(kind, prop) {
        Some(known) if !known.accepts(value) => Err(ChangeError::InvalidProp),
        _ => Ok(()),
    }
}

fn check_value_depth(v: &Value, depth: usize, caps: Caps) -> Result<(), ChangeError> {
    // The words in an entry of a block of an add-on are the deepest, where a page
    // says them differently in a shared part.
    let max = if caps == Caps::Page { 7 } else { 20 };
    if depth > max {
        return Err(ChangeError::ValueTooLarge);
    }
    match v {
        Value::String(s) if s.len() > caps.string() => Err(ChangeError::StringTooLong),
        Value::Array(a) => a
            .iter()
            .try_for_each(|x| check_value_depth(x, depth + 1, caps)),
        Value::Object(o) => o.iter().try_for_each(|(k, x)| {
            // What a page says differently stands under the ids of several
            // blocks, which is longer than any name.
            if k.len() > MAX_PROP_LEN && !crate::parts::is_place(k) {
                Err(ChangeError::InvalidProp)
            } else {
                check_value_depth(x, depth + 1, caps)
            }
        }),
        _ => Ok(()),
    }
}

fn value_weight(v: &Value) -> usize {
    match v {
        Value::Null | Value::Bool(_) => 1,
        Value::Number(_) => 8,
        Value::String(s) => s.len(),
        Value::Array(a) => a.iter().map(value_weight).sum::<usize>().saturating_add(1),
        Value::Object(o) => o
            .iter()
            .map(|(k, v)| k.len().saturating_add(value_weight(v)))
            .sum::<usize>()
            .saturating_add(1),
    }
}

fn node_weight(node: &Node) -> usize {
    node.id
        .len()
        .saturating_add(node.kind.len())
        .saturating_add(node.content.as_ref().map(String::len).unwrap_or(0))
        .saturating_add(node.binding.as_ref().map_or(0, Binding::weight))
        .saturating_add(
            node.props
                .iter()
                .map(|(k, v)| k.len().saturating_add(value_weight(v)))
                .sum::<usize>(),
        )
        .saturating_add(
            node.style
                .iter()
                .map(|(k, v)| k.len().saturating_add(value_weight(v)))
                .sum::<usize>(),
        )
        .saturating_add(node.children.iter().map(node_weight).sum::<usize>())
}

/// Extra per-node field props stored under `seo.import.nodes` (`href`, `level`, …).
pub type NodeExtras = BTreeMap<String, Map<String, Value>>;

/// Read `seo.import.nodes` into a per-id prop map.
pub fn extras_from_seo(seo: &Map<String, Value>) -> NodeExtras {
    let mut out = BTreeMap::new();
    let Some(Value::Object(import)) = seo.get("import") else {
        return out;
    };
    let Some(Value::Object(nodes)) = import.get("nodes") else {
        return out;
    };
    for (id, value) in nodes {
        if let Value::Object(props) = value {
            out.insert(id.clone(), props.clone());
        }
    }
    out
}

/// Copy `seo.import.nodes` extras onto each matching node's `props` in a JSON tree.
///
/// Stored pages keep `href`/`src`/`alt`/`level`/`rich` in seo (the content tree
/// has no props field). Publish, the public API and the renderer read the JSON
/// tree, so those extras have to be on the nodes. Only allowlisted, checked
/// values are copied: `javascript:` hrefs and unknown keys are dropped.
pub fn merge_extras_into_tree(tree: &Value, seo: &Map<String, Value>) -> Value {
    merged(tree, seo, |prop, value| prop.published(value))
}

/// The tree of a shared part, with what it leaves to its pages: whoever puts it
/// on a page reads that and takes it away. See [`crate::parts`].
#[must_use]
pub fn part_tree(tree: &Value, seo: &Map<String, Value>) -> Value {
    merged(tree, seo, |prop, value| match prop.kind {
        PropType::Variants | PropType::Shared => prop.in_editor(value),
        _ => prop.published(value),
    })
}

type Read = fn(&blocks::Prop, &Value) -> Option<Value>;

fn merged(tree: &Value, seo: &Map<String, Value>, read: Read) -> Value {
    let extras = extras_from_seo(seo);
    if extras.is_empty() {
        return tree.clone();
    }
    let mut tree = tree.clone();
    merge_extras_walk(&mut tree, &extras, read);
    tree
}

fn merge_extras_walk(node: &mut Value, extras: &NodeExtras, read: Read) {
    let Some(obj) = node.as_object_mut() else {
        return;
    };
    let kind = obj
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    if let Some(id) = obj.get("id").and_then(Value::as_str) {
        if let Some(extra) = extras.get(id) {
            let mut safe = Map::new();
            for (k, v) in extra {
                if let Some(v) = blocks::stored_prop(&kind, k).and_then(|p| read(p, v)) {
                    safe.insert(k.clone(), v);
                }
            }
            if !safe.is_empty() {
                let props = obj
                    .entry("props")
                    .or_insert_with(|| Value::Object(Map::new()));
                if let Some(map) = props.as_object_mut() {
                    for (k, v) in safe {
                        map.entry(k).or_insert(v);
                    }
                }
            }
        }
    }
    if let Some(Value::Array(children)) = obj.get_mut("children") {
        for child in children {
            merge_extras_walk(child, extras, read);
        }
    }
}

/// Write extras back into `seo.import.nodes`, leaving other seo keys alone.
pub fn extras_into_seo(seo: &mut Map<String, Value>, extras: &NodeExtras) {
    if extras.is_empty() {
        if let Some(Value::Object(import)) = seo.get_mut("import") {
            import.remove("nodes");
            if import.is_empty() {
                seo.remove("import");
            }
        }
        return;
    }
    let mut nodes = Map::new();
    for (id, props) in extras {
        nodes.insert(id.clone(), Value::Object(props.clone()));
    }
    match seo.get_mut("import") {
        Some(Value::Object(import)) => {
            import.insert("nodes".into(), Value::Object(nodes));
        }
        _ => {
            let mut import = Map::new();
            import.insert("nodes".into(), Value::Object(nodes));
            seo.insert("import".into(), Value::Object(import));
        }
    }
}

/// Convert a stored page tree (`content::Node`) into the apply/editor shape.
pub fn from_content_tree(node: &crate::content::Node) -> Node {
    from_content_tree_ex(node, &BTreeMap::new())
}

/// Apply-tree including `seo.import.nodes` extras (`href`, `level`, …).
/// This is the tree a patch is validated against.
pub fn editor_tree(node: &crate::content::Node, seo: &Map<String, Value>) -> Node {
    from_content_tree_ex(node, &extras_from_seo(seo))
}

/// The block a stored kind is edited as. A `rich-text` block is a text block
/// with `rich` set: the editor knows only that form, and an edit stores it.
#[must_use]
pub fn block_kind(stored: &str) -> (&str, bool) {
    match stored {
        "rich-text" => ("text", true),
        kind => (kind, false),
    }
}

fn from_content_tree_ex(node: &crate::content::Node, extras: &NodeExtras) -> Node {
    let mut props = BTreeMap::new();
    if let Some(text) = &node.text {
        props.insert(
            blocks::text_prop(&node.kind).into(),
            Value::String(text.clone()),
        );
    }
    if let Some(extra) = extras.get(&node.id) {
        for (k, v) in extra {
            props.insert(k.clone(), v.clone());
        }
    }
    let (kind, rich) = block_kind(&node.kind);
    if rich {
        props.insert("rich".into(), Value::Bool(true));
    }
    Node {
        id: node.id.clone(),
        kind: kind.into(),
        props,
        // One spelling per declaration, or an edit to `font-size` would leave an
        // imported `fontSize` behind to win over it.
        style: node
            .style
            .iter()
            .map(|(k, v)| {
                let key = crate::css::normalize_style_key(k).unwrap_or_else(|| k.clone());
                (key, v.clone())
            })
            .collect(),
        content: None,
        binding: node.binding.clone(),
        children: node
            .children
            .iter()
            .map(|c| from_content_tree_ex(c, extras))
            .collect(),
    }
}

pub fn node_text(node: &Node) -> Option<String> {
    let key = blocks::text_prop(&node.kind);
    [key, "text", "label"]
        .iter()
        .find_map(|k| node.props.get(*k).and_then(Value::as_str))
        .map(str::to_owned)
        .or_else(|| node.content.clone())
}

/// Convert an apply-tree back to a stored page tree. Props other than text live
/// in [`extras_into_seo`].
pub fn to_content_tree(node: &Node) -> crate::content::Node {
    crate::content::Node {
        id: node.id.clone(),
        kind: node.kind.clone(),
        style: node
            .style
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
        text: node_text(node),
        binding: node.binding.clone(),
        children: node.children.iter().map(to_content_tree).collect(),
    }
}

/// Everything besides the words. A key without a meaning stays: it was stored by
/// an import or by a later version, and no edit could have added it.
fn collect_extras(node: &Node, extras: &mut NodeExtras) {
    let is_text = |key: &str| matches!(key, "text" | "label");
    let props: Map<String, Value> = (node.props.iter())
        .filter(|(key, _)| !is_text(key))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    if !props.is_empty() {
        extras.insert(node.id.clone(), props);
    }
    for child in &node.children {
        collect_extras(child, extras);
    }
}

/// A block as a page stores it: its tree, and the rest in the SEO settings.
#[must_use]
pub fn to_stored(node: &Node) -> (crate::content::Node, Map<String, Value>) {
    let (mut extras, mut seo) = (NodeExtras::new(), Map::new());
    collect_extras(node, &mut extras);
    extras_into_seo(&mut seo, &extras);
    (to_content_tree(node), seo)
}

/// Apply `patch` to a stored page tree. Extra field props (`href`, `level`, …)
/// round-trip through `seo.import.nodes`. Returns the new tree, seo, and inverse.
pub fn apply_to_page(
    tree: &crate::content::Node,
    seo: &Map<String, Value>,
    patch: &[Op],
) -> Result<(crate::content::Node, Map<String, Value>, Patch), ChangeError> {
    apply_to_page_with(tree, seo, patch, Caps::Page)
}

/// [`apply_to_page`] for a stored inverse: size caps skipped, structure checked.
pub fn apply_inverse_to_page(
    tree: &crate::content::Node,
    seo: &Map<String, Value>,
    patch: &[Op],
) -> Result<(crate::content::Node, Map<String, Value>, Patch), ChangeError> {
    apply_to_page_with(tree, seo, patch, Caps::Off)
}

type PageResult = (crate::content::Node, Map<String, Value>, Patch);

fn apply_to_page_with(
    tree: &crate::content::Node,
    seo: &Map<String, Value>,
    patch: &[Op],
    caps: Caps,
) -> Result<PageResult, ChangeError> {
    apply_editor_page_with(None, tree, seo, patch, caps)
}

/// Like [`apply_to_page`], but the editor's synthetic page root (`page.id`) is
/// a valid insert parent.
pub fn apply_to_editor_page(
    page_id: &str,
    tree: &crate::content::Node,
    seo: &Map<String, Value>,
    patch: &[Op],
) -> Result<PageResult, ChangeError> {
    apply_editor_page_with(Some(page_id), tree, seo, patch, Caps::Page)
}

/// [`apply_to_editor_page`] for a stored inverse.
pub fn apply_inverse_to_editor_page(
    page_id: &str,
    tree: &crate::content::Node,
    seo: &Map<String, Value>,
    patch: &[Op],
) -> Result<PageResult, ChangeError> {
    apply_editor_page_with(Some(page_id), tree, seo, patch, Caps::Off)
}

/// Apply-tree the editor shows: a `page` root whose id is the page id.
pub fn editor_page_tree(
    page_id: &str,
    node: &crate::content::Node,
    seo: &Map<String, Value>,
) -> Node {
    wrap_editor_root(page_id, from_content_tree_ex(node, &extras_from_seo(seo)))
}

/// Whether two stored forms of a page show and hold the same. An edit rewrites
/// some of it on the way: the name of a style, where a level is kept. Undoing
/// the edit does not bring the old spelling back.
pub fn same_page(
    page_id: &str,
    a: (&crate::content::Node, &Map<String, Value>),
    b: (&crate::content::Node, &Map<String, Value>),
) -> bool {
    fn settings(seo: &Map<String, Value>) -> Map<String, Value> {
        let mut seo = seo.clone();
        extras_into_seo(&mut seo, &NodeExtras::new());
        seo
    }
    settings(a.1) == settings(b.1)
        && editor_page_tree(page_id, a.0, a.1) == editor_page_tree(page_id, b.0, b.1)
}

/// The patch that turns the blocks of `from` into those of `to`: every block at
/// the top that differs is put in whole, so its size does not depend on how
/// much was written since.
pub fn patch_to(from: &Node, to: &Node) -> Patch {
    let mut patch = Patch::new();
    let id = &from.id;
    for (key, value) in &to.props {
        if from.props.get(key) != Some(value) {
            let (id, prop, value) = (id.clone(), key.clone(), value.clone());
            patch.push(Op::Set { id, prop, value });
        }
    }
    for key in from.props.keys().filter(|key| !to.props.contains_key(*key)) {
        let (id, prop) = (id.clone(), key.clone());
        patch.push(Op::Unset { id, prop });
    }
    for (key, value) in &to.style {
        if from.style.get(key) != Some(value) {
            let (id, prop, value) = (id.clone(), key.clone(), value.clone());
            patch.push(Op::SetStyle { id, prop, value });
        }
    }
    for key in from.style.keys().filter(|key| !to.style.contains_key(*key)) {
        let (id, prop) = (id.clone(), key.clone());
        patch.push(Op::UnsetStyle { id, prop });
    }
    if from.binding != to.binding {
        let (id, binding) = (id.clone(), to.binding.clone());
        patch.push(Op::SetBinding { id, binding });
    }
    if from.content != to.content {
        let (id, content) = (id.clone(), to.content.clone());
        patch.push(Op::SetContent { id, content });
    }
    let stays = |child: &&Node| to.children.contains(child);
    let (stay, go): (Vec<&Node>, Vec<&Node>) = from.children.iter().partition(stays);
    patch.extend(go.iter().map(|child| Op::Remove {
        id: child.id.clone(),
    }));
    let mut there: Vec<&str> = stay.iter().map(|child| child.id.as_str()).collect();
    for (at, child) in to.children.iter().enumerate() {
        let (parent, index) = (id.clone(), at as u32);
        match there.iter().position(|id| *id == child.id) {
            Some(was) if was == at => {}
            Some(was) => {
                let moved = there.remove(was);
                there.insert(at, moved);
                patch.push(Op::Move {
                    id: child.id.clone(),
                    parent,
                    index,
                });
            }
            None => {
                there.insert(at, &child.id);
                patch.push(Op::Insert {
                    parent,
                    index,
                    node: child.clone(),
                });
            }
        }
    }
    patch
}

fn wrap_editor_root(page_id: &str, mut inner: Node) -> Node {
    if inner.kind == "page" {
        // Imports used to give the root an id of its own.
        page_id.clone_into(&mut inner.id);
        inner
    } else {
        Node {
            id: page_id.to_owned(),
            kind: "page".into(),
            props: BTreeMap::new(),
            style: BTreeMap::new(),
            content: None,
            binding: None,
            children: vec![inner],
        }
    }
}

/// A page around one block is stored as that block, unless the page has a style
/// or the looks of a shared part to keep.
fn stored_editor_tree<'a>(page_id: Option<&str>, apply_tree: &'a Node) -> &'a Node {
    match page_id {
        Some(id)
            if apply_tree.kind == "page"
                && apply_tree.id == id
                && apply_tree.children.len() == 1
                && apply_tree.style.is_empty()
                && !apply_tree.props.contains_key(crate::parts::VARIANTS)
                && apply_tree.children[0].kind != "page" =>
        {
            &apply_tree.children[0]
        }
        _ => apply_tree,
    }
}

/// A stored page keeps literal content as text, so an op on it has to say so
/// or its inverse could not find the old value.
pub(crate) fn stored_op(op: &Op) -> Op {
    match op {
        Op::SetContent {
            id,
            content: Some(text),
        } => Op::Set {
            id: id.clone(),
            prop: "text".into(),
            value: Value::String(text.clone()),
        },
        Op::SetContent { id, content: None } => Op::Unset {
            id: id.clone(),
            prop: "text".into(),
        },
        _ => op.clone(),
    }
}

fn apply_editor_page_with(
    page_id: Option<&str>,
    tree: &crate::content::Node,
    seo: &Map<String, Value>,
    patch: &[Op],
    caps: Caps,
) -> Result<PageResult, ChangeError> {
    let extras = extras_from_seo(seo);
    let inner = from_content_tree_ex(tree, &extras);
    let mut apply_tree = match page_id {
        Some(id) => wrap_editor_root(id, inner),
        None => inner,
    };
    let patch: Patch = patch.iter().map(stored_op).collect();
    let inverse = apply_mut_with(&mut apply_tree, &patch, caps)?;
    let mut next_extras = BTreeMap::new();
    collect_extras(&apply_tree, &mut next_extras);
    let mut next_seo = seo.clone();
    extras_into_seo(&mut next_seo, &next_extras);
    let next_tree = to_content_tree(stored_editor_tree(page_id, &apply_tree));
    Ok((next_tree, next_seo, inverse))
}

/// Apply `patch` to a stored page tree. Returns the new tree and the inverse.
pub fn apply_to_content(
    tree: &crate::content::Node,
    patch: &[Op],
) -> Result<(crate::content::Node, Patch), ChangeError> {
    let (next, _, inverse) = apply_to_page(tree, &Map::new(), patch)?;
    Ok((next, inverse))
}

fn op_weight(op: &Op) -> usize {
    match op {
        Op::Insert { node, .. } => node_weight(node),
        Op::Remove { .. } | Op::Move { .. } | Op::Unset { .. } | Op::UnsetStyle { .. } => 8,
        Op::Set { value, .. } | Op::SetStyle { value, .. } => 8 + value_weight(value),
        Op::SetContent { content, .. } => 8 + content.as_ref().map(String::len).unwrap_or(0),
        Op::SetBinding { binding, .. } => 8 + binding.as_ref().map_or(0, Binding::weight),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn n(id: &str, kids: Vec<Node>) -> Node {
        Node {
            id: id.into(),
            kind: "section".into(),
            props: BTreeMap::new(),
            style: BTreeMap::new(),
            content: None,
            binding: None,
            children: kids,
        }
    }

    fn text(id: &str, t: &str) -> Node {
        let mut props = BTreeMap::new();
        props.insert("text".into(), json!(t));
        Node {
            id: id.into(),
            kind: "text".into(),
            props,
            style: BTreeMap::new(),
            content: None,
            binding: None,
            children: vec![],
        }
    }

    fn fixture() -> Node {
        n(
            "root",
            vec![
                n(
                    "hero",
                    vec![
                        text("hero-title", "Make something quiet."),
                        text("hero-sub", "A visual CMS."),
                    ],
                ),
                n("footer", vec![text("footer-text", "Made with gesso.")]),
            ],
        )
    }

    fn ids(node: &Node) -> Vec<&str> {
        node.children.iter().map(|c| c.id.as_str()).collect()
    }

    #[test]
    fn a_page_from_elsewhere_holds_what_an_edit_could_have_stored() {
        let page = Node {
            kind: "page".into(),
            ..fixture()
        };
        assert_eq!(check_page(&page), Ok(()));
        assert_eq!(check_page(&fixture()), Err(ChangeError::InvalidKind));

        let with = |change: &dyn Fn(&mut Node)| {
            let mut page = page.clone();
            change(&mut page);
            check_page(&page)
        };
        let twice = with(&|p| p.children[1].children[0].id = "hero".into());
        assert_eq!(twice, Err(ChangeError::DuplicateId));
        let as_root = with(&|p| p.children[0].id = "root".into());
        assert_eq!(as_root, Err(ChangeError::DuplicateId));
        let words = with(&|p| drop(p.props.insert("text".into(), json!("x"))));
        assert_eq!(words, Err(ChangeError::InvalidKind));
        assert!(with(&|p| p.children[0].id = "a b".into()).is_err());
        let css = |value: &str| {
            let value = value.to_owned();
            with(&move |p| {
                let hero = &mut p.children[0];
                hero.style.insert("color".into(), json!(value.clone()));
            })
        };
        assert_eq!(css("#6d28d9"), Ok(()));
        assert!(css("#6d28d9;}</style>").is_err());
        let mut deep = text("last", "x");
        for i in 0..=MAX_DEPTH {
            deep = n(&format!("n{i}"), vec![deep]);
        }
        let deep = with(&|p| p.children.push(deep.clone()));
        assert_eq!(deep, Err(ChangeError::TreeTooDeep));
    }

    #[test]
    fn set_then_inverse_restores_text() {
        let tree = fixture();
        let patch = vec![Op::Set {
            id: "hero-title".into(),
            prop: "text".into(),
            value: json!("Hi"),
        }];
        assert!(apply_inverse_is_identity(&tree, &patch).unwrap());
        let after = apply(&tree, &patch).unwrap();
        assert_eq!(
            find(&after, "hero-title").unwrap().props["text"],
            json!("Hi")
        );
    }

    #[test]
    fn unset_clears_a_prop() {
        let tree = fixture();
        let patch = vec![Op::Unset {
            id: "hero-title".into(),
            prop: "text".into(),
        }];
        let after = apply(&tree, &patch).unwrap();
        assert!(!find(&after, "hero-title")
            .unwrap()
            .props
            .contains_key("text"));
        assert!(apply_inverse_is_identity(&tree, &patch).unwrap());
        assert_eq!(
            serde_json::to_string(&patch).unwrap(),
            r#"[{"op":"unset","id":"hero-title","prop":"text"}]"#
        );
    }

    #[test]
    fn set_null_round_trips_as_null_not_unset() {
        let p: Patch =
            serde_json::from_str(r#"[{"op":"set","id":"hero-title","prop":"text","value":null}]"#)
                .unwrap();
        match &p[0] {
            Op::Set { value, .. } => assert_eq!(value, &Value::Null),
            other => panic!("expected set, got {other:?}"),
        }
        assert_eq!(
            serde_json::to_string(&p).unwrap(),
            r#"[{"op":"set","id":"hero-title","prop":"text","value":null}]"#
        );
        // Words of a block are text. Only a field of an item can be null.
        assert_eq!(apply(&fixture(), &p), Err(ChangeError::InvalidProp));
        let mut tree = text("hero-title", "Hello");
        tree.kind = ITEM_KIND.into();
        let after = apply(&tree, &p).unwrap();
        assert_eq!(after.props["text"], Value::Null);
        assert!(apply_inverse_is_identity(&tree, &p).unwrap());
    }

    #[test]
    fn insert_remove_move_set_content_are_inverses() {
        let tree = fixture();
        let leaf = text("n1", "x");
        let insert = vec![Op::Insert {
            parent: "hero".into(),
            index: 1,
            node: leaf,
        }];
        assert!(apply_inverse_is_identity(&tree, &insert).unwrap());
        assert_eq!(
            ids(find(&apply(&tree, &insert).unwrap(), "hero").unwrap()),
            ["hero-title", "n1", "hero-sub"]
        );

        let remove = vec![Op::Remove {
            id: "hero-sub".into(),
        }];
        assert!(apply_inverse_is_identity(&tree, &remove).unwrap());

        let mv = vec![Op::Move {
            id: "hero-title".into(),
            parent: "footer".into(),
            index: 0,
        }];
        assert!(apply_inverse_is_identity(&tree, &mv).unwrap());

        let content = vec![Op::SetContent {
            id: "hero".into(),
            content: Some("note".into()),
        }];
        assert!(apply_inverse_is_identity(&tree, &content).unwrap());
    }

    #[test]
    fn move_within_parent_reorders_and_inverts() {
        let tree = fixture();
        let patch = vec![Op::Move {
            id: "footer".into(),
            parent: "root".into(),
            index: 0,
        }];
        let after = apply(&tree, &patch).unwrap();
        assert_eq!(ids(&after), ["footer", "hero"]);
        assert!(apply_inverse_is_identity(&tree, &patch).unwrap());
    }

    #[test]
    fn rejects_out_of_range_index_duplicate_id_and_cycles() {
        let tree = fixture();
        let leaf = text("n1", "x");
        assert_eq!(
            apply(
                &tree,
                &[Op::Insert {
                    parent: "root".into(),
                    index: 99,
                    node: leaf,
                }]
            ),
            Err(ChangeError::IndexOutOfRange)
        );
        assert!(apply(
            &tree,
            &[Op::Insert {
                parent: "root".into(),
                index: 0,
                node: text("hero", "dup"),
            }]
        )
        .is_err());
        let dup = Node {
            id: "z".into(),
            kind: "text".into(),
            props: BTreeMap::new(),
            style: BTreeMap::new(),
            content: None,
            binding: None,
            children: vec![text("d", "a"), text("d", "b")],
        };
        assert_eq!(
            apply(
                &tree,
                &[Op::Insert {
                    parent: "root".into(),
                    index: 0,
                    node: dup,
                }]
            ),
            Err(ChangeError::DuplicateId)
        );
        assert_eq!(
            apply(
                &tree,
                &[Op::Move {
                    id: "hero".into(),
                    parent: "hero-title".into(),
                    index: 0,
                }]
            ),
            Err(ChangeError::Cycle)
        );
        assert_eq!(
            apply(&tree, &[Op::Remove { id: "root".into() }]),
            Err(ChangeError::CannotModifyRoot)
        );
    }

    #[test]
    fn rejects_polluting_prop_bad_ids_and_huge_kind() {
        let tree = fixture();
        assert_eq!(
            apply(
                &tree,
                &[Op::Set {
                    id: "hero".into(),
                    prop: "__proto__".into(),
                    value: json!("x"),
                }]
            ),
            Err(ChangeError::InvalidProp)
        );
        assert_eq!(
            apply(
                &tree,
                &[Op::Set {
                    id: "../etc".into(),
                    prop: "text".into(),
                    value: json!("x"),
                }]
            ),
            Err(ChangeError::InvalidId)
        );
        let mut node = text("n1", "x");
        node.kind = "k".repeat(MAX_ID_LEN + 1);
        assert_eq!(
            apply(
                &tree,
                &[Op::Insert {
                    parent: "root".into(),
                    index: 0,
                    node: node.clone(),
                }]
            ),
            Err(ChangeError::InvalidKind)
        );
        node.kind = "bad kind".into();
        assert_eq!(
            apply(
                &tree,
                &[Op::Insert {
                    parent: "root".into(),
                    index: 0,
                    node: node.clone(),
                }]
            ),
            Err(ChangeError::InvalidKind)
        );
        node.kind = "k".repeat(1_000_000);
        assert_eq!(
            apply(
                &tree,
                &[Op::Insert {
                    parent: "root".into(),
                    index: 0,
                    node,
                }]
            ),
            Err(ChangeError::PatchTooLarge)
        );
    }

    #[test]
    fn atomic_second_op_failure_does_not_apply_the_first() {
        let tree = fixture();
        let patch = vec![
            Op::Set {
                id: "hero-sub".into(),
                prop: "text".into(),
                value: json!("x"),
            },
            Op::Remove {
                id: "missing".into(),
            },
        ];
        assert_eq!(apply(&tree, &patch), Err(ChangeError::NodeNotFound));
        assert_eq!(
            find(&tree, "hero-sub").unwrap().props["text"],
            json!("A visual CMS.")
        );
        let mut owned = tree.clone();
        assert_eq!(
            apply_mut(&mut owned, &patch),
            Err(ChangeError::NodeNotFound)
        );
        assert_eq!(owned, tree);
    }

    #[derive(serde::Deserialize)]
    struct CssPayloads {
        #[serde(rename = "rejectKeys")]
        reject_keys: Vec<String>,
        reject: Vec<String>,
        accept: Vec<(String, String)>,
    }

    fn css_payloads() -> CssPayloads {
        serde_json::from_str(include_str!("css_reject.json")).unwrap()
    }

    #[test]
    fn set_and_insert_reject_css_payloads() {
        let tree = fixture();
        let payloads = css_payloads();
        for raw in &payloads.reject {
            for prop in &payloads.reject_keys {
                assert_eq!(
                    apply(
                        &tree,
                        &[Op::Set {
                            id: "hero-title".into(),
                            prop: prop.clone(),
                            value: json!(raw),
                        }]
                    ),
                    Err(ChangeError::InvalidProp),
                    "set {prop} {raw:?}"
                );
                assert_eq!(
                    apply(
                        &tree,
                        &[Op::SetStyle {
                            id: "hero-title".into(),
                            prop: prop.clone(),
                            value: json!(raw),
                        }]
                    ),
                    Err(ChangeError::InvalidProp),
                    "set_style {prop} {raw:?}"
                );
                let mut node = text("evil", "x");
                node.style.insert(prop.clone(), json!(raw));
                assert_eq!(
                    apply(
                        &tree,
                        &[Op::Insert {
                            parent: "hero".into(),
                            index: 0,
                            node,
                        }]
                    ),
                    Err(ChangeError::InvalidProp),
                    "insert style {prop} {raw:?}"
                );
            }
        }
        for (prop, value) in &payloads.accept {
            let key = crate::css::normalize_prop(prop).expect(prop);
            let ok = apply(
                &tree,
                &[Op::SetStyle {
                    id: "hero-title".into(),
                    prop: prop.clone(),
                    value: json!(value),
                }],
            )
            .unwrap_or_else(|e| panic!("accept {prop} {value:?}: {e}"));
            assert_eq!(
                find(&ok, "hero-title").unwrap().style[key.as_str()],
                json!(value)
            );
        }
        assert_eq!(
            apply(
                &tree,
                &[Op::SetStyle {
                    id: "hero-title".into(),
                    prop: "font-size".into(),
                    value: json!(["url(x)"]),
                }]
            ),
            Err(ChangeError::InvalidProp)
        );
        let mut item = text("item-1", "x");
        item.kind = ITEM_KIND.into();
        let field = Op::Set {
            id: "item-1".into(),
            prop: "body_html".into(),
            value: json!("<p>hi</p>"),
        };
        apply(&item, &[field]).unwrap();
    }

    #[test]
    fn a_block_takes_only_what_the_registry_lists_for_it() {
        let mut tree = fixture();
        find_mut(&mut tree, "hero-title").unwrap().kind = "heading".into();
        let set = |prop: &str, value: Value| {
            let id = "hero-title".to_owned();
            let prop = prop.to_owned();
            apply(&tree, &[Op::Set { id, prop, value }])
        };
        set("level", json!(3)).unwrap();
        for (prop, value) in [
            ("href", json!("/about")),
            ("level", json!(7)),
            ("variant", json!("dark")),
            ("classes", json!(["card"])),
            ("motion", json!("fade")),
        ] {
            assert_eq!(set(prop, value), Err(ChangeError::InvalidProp), "{prop}");
        }
        for kind in ["carousel", "page", "item"] {
            let mut node = text("new", "x");
            node.kind = kind.into();
            let (parent, index) = ("hero".into(), 0);
            let insert = [Op::Insert {
                parent,
                index,
                node,
            }];
            assert_eq!(apply(&tree, &insert), Err(ChangeError::InvalidKind));
        }
    }

    #[test]
    fn states_are_for_blocks_that_have_them() {
        let mut tree = fixture();
        let mut button = text("go", "Go");
        button.kind = "button".into();
        tree.children.push(button);
        let hover = |id: &str, prop: &str| Op::SetStyle {
            id: id.into(),
            prop: prop.into(),
            value: json!("#112233"),
        };
        for (id, prop) in [
            ("go", "focus:color"),
            ("go", "tablet:dark:hover:color"),
            ("hero-title", "hover:color"),
            ("hero-title", "dark:color"),
        ] {
            assert!(apply_inverse_is_identity(&tree, &[hover(id, prop)]).unwrap());
        }
        for (id, prop) in [
            ("hero-title", "focus:color"),
            ("hero-title", "open:color"),
            ("go", "enter:color"),
            ("go", "disabled:color"),
        ] {
            let refused = apply(&tree, &[hover(id, prop)]);
            assert_eq!(refused, Err(ChangeError::InvalidProp), "{id} {prop}");
        }
    }

    /// What a later step adds to a page: other states, variants, movement and
    /// new blocks. An edit made without knowing
    /// them leaves every one where it is, and undo brings a removed one back.
    #[test]
    fn a_page_from_a_later_version_loses_nothing() {
        let page = "01ARZ3NDEKTSV4RRFFQ69G5FAV";
        let tree: crate::content::Node = serde_json::from_value(json!({
            "id": page, "kind": "page",
            "style": {"dark:background-color": "#101010"},
            "children": [
                {"id": "01ARZ3NDEKTSV4RRFFQ69G5FAW", "kind": "button", "text": "Go",
                 "style": {"color": "#ffffff", "dark:color": "#000000",
                           "tablet:dark:hover:color": "#111111", "disabled:opacity": "0.5"},
                 "children": []},
                {"id": "01ARZ3NDEKTSV4RRFFQ69G5FAX", "kind": "carousel", "children": [
                    {"id": "01ARZ3NDEKTSV4RRFFQ69G5FAY", "kind": "text", "text": "Slide",
                     "children": []}]}
            ]
        }))
        .unwrap();
        tree.validate().unwrap();
        let nodes = json!({
            "01ARZ3NDEKTSV4RRFFQ69G5FAW": {"href": "/", "classes": "card wide",
                "variant": "large", "motion": {"enter": "fade", "delay": 200}},
            "01ARZ3NDEKTSV4RRFFQ69G5FAX": {"autoplay": true, "slides": [1, 2]}
        });
        let mut seo = Map::new();
        seo.insert("import".into(), json!({ "nodes": nodes }));
        let edit = [
            Op::Set {
                id: "01ARZ3NDEKTSV4RRFFQ69G5FAW".into(),
                prop: "label".into(),
                value: json!("Start"),
            },
            Op::SetStyle {
                id: "01ARZ3NDEKTSV4RRFFQ69G5FAW".into(),
                prop: "color".into(),
                value: json!("#eeeeee"),
            },
        ];
        let (after, after_seo, _) = apply_to_editor_page(page, &tree, &seo, &edit).unwrap();
        assert_eq!(after_seo, seo);
        assert_eq!(after.style, tree.style);
        assert_eq!(after.children[1], tree.children[1]);
        for key in ["dark:color", "tablet:dark:hover:color", "disabled:opacity"] {
            let (was, is) = (&tree.children[0].style, &after.children[0].style);
            assert_eq!(was[key], is[key], "{key}");
        }
        for block in &tree.children {
            let remove = [Op::Remove {
                id: block.id.clone(),
            }];
            let (gone, gone_seo, undo) = apply_to_editor_page(page, &tree, &seo, &remove).unwrap();
            let (back, back_seo, _) =
                apply_inverse_to_editor_page(page, &gone, &gone_seo, &undo).unwrap();
            assert_eq!((back, back_seo), (tree.clone(), seo.clone()));
        }
        // Visitors get what this version knows, and nothing of the rest.
        let shown = merge_extras_into_tree(&serde_json::to_value(&tree).unwrap(), &seo);
        assert_eq!(
            shown["children"][0]["props"],
            json!({"href": "/", "classes": "card wide"})
        );
        assert_eq!(shown["children"][1].get("props"), None);
    }

    #[test]
    fn apply_to_content_set_then_inverse_restores() {
        let tree = crate::content::Node {
            id: "root".into(),
            kind: "section".into(),
            style: Default::default(),
            text: None,
            binding: None,
            children: vec![crate::content::Node {
                id: "hero-title".into(),
                kind: "heading".into(),
                style: Default::default(),
                text: Some("Hello".into()),
                binding: None,
                children: vec![],
            }],
        };
        let patch = vec![Op::Set {
            id: "hero-title".into(),
            prop: "text".into(),
            value: json!("Hi"),
        }];
        let (after, inverse) = apply_to_content(&tree, &patch).unwrap();
        assert_eq!(after.children[0].text.as_deref(), Some("Hi"));
        let (back, _) = apply_to_content(&after, &inverse).unwrap();
        assert_eq!(back, tree);
    }

    fn extra<'a>(seo: &'a Map<String, Value>, id: &str, key: &str) -> &'a Value {
        seo["import"]["nodes"][id].get(key).unwrap()
    }

    #[test]
    fn apply_to_page_round_trips_href_level_alt_src() {
        let tree = crate::content::Node {
            id: "root".into(),
            kind: "section".into(),
            style: Default::default(),
            text: None,
            binding: None,
            children: vec![
                crate::content::Node {
                    id: "h1".into(),
                    kind: "heading".into(),
                    style: Default::default(),
                    text: Some("Hello".into()),
                    binding: None,
                    children: vec![],
                },
                crate::content::Node {
                    id: "btn".into(),
                    kind: "button".into(),
                    style: Default::default(),
                    text: Some("Go".into()),
                    binding: None,
                    children: vec![],
                },
                crate::content::Node {
                    id: "pic".into(),
                    kind: "image".into(),
                    style: Default::default(),
                    text: None,
                    binding: None,
                    children: vec![],
                },
            ],
        };
        let seo = Map::new();
        let patch = vec![
            Op::Set {
                id: "h1".into(),
                prop: "level".into(),
                value: json!(2),
            },
            Op::Set {
                id: "btn".into(),
                prop: "href".into(),
                value: json!("https://example.com"),
            },
            Op::Set {
                id: "pic".into(),
                prop: "src".into(),
                value: json!("/media/photo.jpg"),
            },
            Op::Set {
                id: "pic".into(),
                prop: "alt".into(),
                value: json!("A photo"),
            },
        ];
        let (after, next_seo, inverse) = apply_to_page(&tree, &seo, &patch).unwrap();
        assert_eq!(after.children[0].text.as_deref(), Some("Hello"));
        assert_eq!(*extra(&next_seo, "h1", "level"), json!(2));
        assert_eq!(
            *extra(&next_seo, "btn", "href"),
            json!("https://example.com")
        );
        assert_eq!(*extra(&next_seo, "pic", "src"), json!("/media/photo.jpg"));
        assert_eq!(*extra(&next_seo, "pic", "alt"), json!("A photo"));
        let (back, back_seo, _) = apply_to_page(&after, &next_seo, &inverse).unwrap();
        assert_eq!(back, tree);
        assert!(extras_from_seo(&back_seo).is_empty());

        let stored = serde_json::to_value(&after).unwrap();
        let merged = merge_extras_into_tree(&stored, &next_seo);
        let kids = merged["children"].as_array().unwrap();
        assert_eq!(kids[0]["props"]["level"], json!(2));
        assert_eq!(kids[1]["props"]["href"], json!("https://example.com"));
        assert_eq!(kids[2]["props"]["src"], json!("/media/photo.jpg"));
        assert_eq!(kids[2]["props"]["alt"], json!("A photo"));
        // Existing props on the stored tree are not overwritten.
        let mut with_props = stored.clone();
        with_props["children"][0]["props"] = json!({ "level": 1, "text": "Hello" });
        let keep = merge_extras_into_tree(&with_props, &next_seo);
        assert_eq!(keep["children"][0]["props"]["level"], json!(1));
        assert_eq!(keep["children"][0]["props"]["text"], json!("Hello"));
    }

    #[test]
    fn style_only_edit_keeps_an_existing_anchor() {
        let tree = crate::content::Node {
            id: "root".into(),
            kind: "section".into(),
            style: Default::default(),
            text: None,
            binding: None,
            children: vec![crate::content::Node {
                id: "pricing".into(),
                kind: "container".into(),
                style: Default::default(),
                text: None,
                binding: None,
                children: vec![],
            }],
        };
        let seo: Map<String, Value> = serde_json::from_value(json!({
            "import": { "nodes": { "pricing": { "anchor": "pricing" } } }
        }))
        .unwrap();
        let (after, next_seo, _) = apply_to_page(
            &tree,
            &seo,
            &[Op::SetStyle {
                id: "pricing".into(),
                prop: "padding".into(),
                value: json!("16px"),
            }],
        )
        .unwrap();
        assert_eq!(*extra(&next_seo, "pricing", "anchor"), json!("pricing"));
        assert_eq!(
            after.children[0]
                .style
                .get("padding")
                .and_then(Value::as_str),
            Some("16px")
        );
        let (set, set_seo, _) = apply_to_page(
            &after,
            &next_seo,
            &[Op::Set {
                id: "pricing".into(),
                prop: "anchor".into(),
                value: json!("faq"),
            }],
        )
        .unwrap();
        assert_eq!(*extra(&set_seo, "pricing", "anchor"), json!("faq"));
        assert_eq!(
            apply_to_page(
                &set,
                &set_seo,
                &[Op::Set {
                    id: "pricing".into(),
                    prop: "anchor".into(),
                    value: json!("1bad"),
                }],
            )
            .unwrap_err(),
            ChangeError::InvalidProp
        );
    }

    #[test]
    fn the_format_of_a_bound_value_is_stored_with_the_page() {
        let tree = heading_tree();
        let format = |value: &str| {
            [Op::Set {
                id: tree.children[0].id.clone(),
                prop: "format".into(),
                value: json!(value),
            }]
        };
        let (_, seo, inverse) = apply_to_page(&tree, &Map::new(), &format("date:long")).unwrap();
        assert_eq!(
            *extra(&seo, &tree.children[0].id, "format"),
            json!("date:long")
        );
        let (_, seo, _) = apply_to_page(&tree, &seo, &inverse).unwrap();
        assert_eq!(seo, Map::new());
        assert_eq!(
            apply_to_page(&tree, &seo, &format("date:odd")).unwrap_err(),
            ChangeError::InvalidProp
        );
    }

    #[test]
    fn style_edits_replace_other_spellings_of_the_same_property() {
        let mut tree = heading_tree();
        tree.children[0]
            .style
            .insert("fontSize".into(), json!("24px"));
        let (after, _, _) = apply_to_page(
            &tree,
            &Map::new(),
            &[Op::SetStyle {
                id: "h1".into(),
                prop: "font-size".into(),
                value: json!("32px"),
            }],
        )
        .unwrap();
        let style = serde_json::to_value(&after.children[0].style).unwrap();
        assert_eq!(style, json!({ "font-size": "32px" }));
    }

    #[test]
    fn button_label_edits_reach_the_stored_page() {
        let mut tree = heading_tree();
        tree.children[0].kind = "button".into();
        for prop in ["label", "text"] {
            let (after, seo, inverse) = apply_to_page(
                &tree,
                &Map::new(),
                &[Op::Set {
                    id: "h1".into(),
                    prop: prop.into(),
                    value: json!("Start free"),
                }],
            )
            .unwrap();
            assert_eq!(after.children[0].text.as_deref(), Some("Start free"));
            let (back, _, _) = apply_to_page(&after, &seo, &inverse).unwrap();
            assert_eq!(back, tree);
        }
    }

    fn heading_tree() -> crate::content::Node {
        crate::content::Node {
            id: "root".into(),
            kind: "section".into(),
            style: Default::default(),
            text: None,
            binding: None,
            children: vec![crate::content::Node {
                id: "h1".into(),
                kind: "heading".into(),
                style: Default::default(),
                text: Some("Hello".into()),
                binding: None,
                children: vec![],
            }],
        }
    }

    #[test]
    fn heading_level_accepts_h1_through_h6() {
        let tree = heading_tree();
        let seo = Map::new();
        let (after, next_seo, _) = apply_to_page(
            &tree,
            &seo,
            &[Op::Set {
                id: "h1".into(),
                prop: "level".into(),
                value: json!(6),
            }],
        )
        .unwrap();
        assert_eq!(*extra(&next_seo, "h1", "level"), json!(6));
        assert!(apply_to_page(
            &after,
            &next_seo,
            &[Op::Set {
                id: "h1".into(),
                prop: "level".into(),
                value: json!(7),
            }]
        )
        .is_err());
        assert!(apply_to_page(
            &tree,
            &seo,
            &[Op::Set {
                id: "h1".into(),
                prop: "level".into(),
                value: json!(0),
            }]
        )
        .is_err());
    }

    #[test]
    fn set_rich_on_heading_succeeds() {
        let tree = heading_tree();
        let (after, next_seo, inverse) = apply_to_page(
            &tree,
            &Map::new(),
            &[Op::Set {
                id: "h1".into(),
                prop: "rich".into(),
                value: json!(true),
            }],
        )
        .unwrap();
        assert_eq!(*extra(&next_seo, "h1", "rich"), json!(true));
        let merged = merge_extras_into_tree(&serde_json::to_value(&after).unwrap(), &next_seo);
        assert_eq!(merged["children"][0]["props"]["rich"], json!(true));
        let (back, back_seo, _) = apply_to_page(&after, &next_seo, &inverse).unwrap();
        assert_eq!(back, tree);
        assert!(extras_from_seo(&back_seo).is_empty());
        assert_eq!(
            apply_to_page(
                &tree,
                &Map::new(),
                &[Op::Set {
                    id: "h1".into(),
                    prop: "rich".into(),
                    value: json!("yes"),
                }],
            )
            .unwrap_err(),
            ChangeError::InvalidProp
        );
        let skipped = merge_extras_into_tree(
            &json!({ "id": "root", "kind": "section", "children": [
                { "id": "h1", "kind": "heading", "text": "Hello" }
            ]}),
            &serde_json::from_value(json!({
                "import": { "nodes": { "h1": { "rich": "yes" } } }
            }))
            .unwrap(),
        );
        assert!(skipped["children"][0]
            .get("props")
            .and_then(|p| p.get("rich"))
            .is_none());
    }

    #[test]
    fn merge_extras_skips_unsafe_and_unknown_props() {
        let tree = json!({
            "id": "root", "kind": "section", "children": [
                { "id": "lnk", "kind": "link", "text": "Go" },
                { "id": "pic", "kind": "image" },
                { "id": "h", "kind": "heading", "text": "Deep" }
            ]
        });
        let seo: Map<String, Value> = serde_json::from_value(json!({
            "import": { "nodes": {
                "lnk": {
                    "href": "javascript:alert(1)",
                    "onclick": "alert(1)",
                    "style": "x",
                    "srcdoc": "<script>"
                },
                "pic": { "src": "/media/logo.png", "alt": "AI logo" },
                "h": { "level": 99 }
            }}
        }))
        .unwrap();
        let merged = merge_extras_into_tree(&tree, &seo);
        let kids = merged["children"].as_array().unwrap();
        assert!(
            kids[0].get("props").is_none()
                || kids[0]["props"].as_object().is_some_and(Map::is_empty)
        );
        assert!(kids[0].get("onclick").is_none());
        assert_eq!(kids[1]["props"]["src"], "/media/logo.png");
        assert_eq!(kids[1]["props"]["alt"], "AI logo");
        assert_eq!(kids[2]["props"]["level"], 6);
    }

    #[test]
    fn looks_like_href_rejects_backslash_quotes_and_whitespace() {
        assert!(looks_like_href("/contact/"));
        assert!(looks_like_href("https://example.com"));
        assert!(looks_like_href("#pricing"));
        assert!(looks_like_anchor("pricing"));
        assert!(looks_like_anchor("faq"));
        assert!(!looks_like_anchor(""));
        assert!(!looks_like_anchor("1start"));
        assert!(!looks_like_anchor("has space"));
        assert!(!looks_like_anchor("bad_id"));
        assert!(!looks_like_href("/\\evil.example/"));
        assert!(!looks_like_href("/\\evil.example/x"));
        assert!(!looks_like_href("/a b"));
        assert!(!looks_like_href("/a\"b"));
        assert!(!looks_like_href("/a'b"));
        assert!(!looks_like_href("/a<b"));
        assert!(!looks_like_href("/a>b"));
        assert!(!looks_like_img("/\\evil.example/x.png"));
    }

    #[test]
    fn merge_extras_keeps_in_range_gap_padding_and_drops_the_rest() {
        let tree = json!({
            "id": "root", "kind": "section", "children": [
                { "id": "box", "kind": "container" },
                { "id": "ok", "kind": "container" },
                { "id": "lnk", "kind": "link", "text": "Go" }
            ]
        });
        let seo: Map<String, Value> = serde_json::from_value(json!({
            "import": { "nodes": {
                "box": { "gap": {"a": 1}, "padding": "url(javascript:1)" },
                "ok": { "gap": 8, "padding": 16, "anchor": "pricing" },
                "lnk": { "href": "/\\evil.example/", "anchor": "1bad" }
            }}
        }))
        .unwrap();
        let merged = merge_extras_into_tree(&tree, &seo);
        let kids = merged["children"].as_array().unwrap();
        assert!(
            kids[0].get("props").is_none()
                || kids[0]["props"].as_object().is_some_and(Map::is_empty)
        );
        assert_eq!(kids[1]["props"]["gap"], 8);
        assert_eq!(kids[1]["props"]["padding"], 16);
        assert_eq!(kids[1]["props"]["anchor"], "pricing");
        assert!(kids[2].get("props").is_none() || kids[2]["props"].get("href").is_none());
        assert!(kids[2].get("props").and_then(|p| p.get("anchor")).is_none());
    }

    #[test]
    fn rejects_javascript_href_and_unknown_props() {
        let tree = crate::content::Node {
            id: "root".into(),
            kind: "section".into(),
            style: Default::default(),
            text: None,
            binding: None,
            children: vec![crate::content::Node {
                id: "btn".into(),
                kind: "button".into(),
                style: Default::default(),
                text: Some("Go".into()),
                binding: None,
                children: vec![],
            }],
        };
        assert_eq!(
            apply_to_page(
                &tree,
                &Map::new(),
                &[Op::Set {
                    id: "btn".into(),
                    prop: "href".into(),
                    value: json!("javascript:alert(1)"),
                }]
            )
            .unwrap_err(),
            ChangeError::InvalidProp
        );
        assert_eq!(
            apply_to_page(
                &tree,
                &Map::new(),
                &[Op::Set {
                    id: "btn".into(),
                    prop: "onclick".into(),
                    value: json!("x"),
                }]
            )
            .unwrap_err(),
            ChangeError::InvalidProp
        );
    }

    #[test]
    fn status_transitions_are_one_way() {
        assert!(ChangeStatus::Proposed.can_transition(ChangeStatus::Kept));
        assert!(ChangeStatus::Proposed.can_transition(ChangeStatus::Undone));
        assert!(ChangeStatus::Kept.can_transition(ChangeStatus::Undone));
        assert!(!ChangeStatus::Undone.can_transition(ChangeStatus::Kept));
        assert!(!ChangeStatus::Kept.can_transition(ChangeStatus::Proposed));
        assert!(!ChangeStatus::Kept.can_transition(ChangeStatus::Kept));
    }

    #[test]
    fn editor_set_json_parses() {
        let p: Patch =
            serde_json::from_str(r#"[{"op":"set","id":"hero-title","prop":"text","value":"Hi"}]"#)
                .unwrap();
        match &p[0] {
            Op::Set { id, prop, value } => {
                assert_eq!(id, "hero-title");
                assert_eq!(prop, "text");
                assert_eq!(value, &json!("Hi"));
            }
            _ => panic!("expected set"),
        }
    }

    fn big_section() -> Node {
        let kids = (0..35)
            .map(|i| text(&format!("big-{i}"), &"x".repeat(2 * 1024)))
            .collect();
        n(
            "root",
            vec![n("big", kids), text("huge", &"y".repeat(40 * 1024))],
        )
    }

    #[test]
    fn inverse_of_large_delete_skips_size_caps() {
        let tree = big_section();
        let mut after = tree.clone();
        let inv = apply_mut(
            &mut after,
            &[
                Op::Remove { id: "big".into() },
                Op::Remove { id: "huge".into() },
            ],
        )
        .unwrap();
        // The inverse is over the user caps, so the normal path refuses it.
        assert_eq!(
            apply_mut(&mut after.clone(), &inv),
            Err(ChangeError::PatchTooLarge)
        );
        apply_inverse_mut(&mut after, &inv).unwrap();
        assert_eq!(after, tree);
    }

    #[test]
    fn user_patch_keeps_size_caps() {
        let mut tree = fixture();
        let long = "x".repeat(MAX_STRING_LEN + 1);
        let set = Op::Set {
            id: "hero-title".into(),
            prop: "text".into(),
            value: json!(long),
        };
        assert!(apply_mut(&mut tree, std::slice::from_ref(&set)).is_err());
        let content = Op::SetContent {
            id: "hero-title".into(),
            content: Some(long),
        };
        assert_eq!(
            apply_mut(&mut tree, &[content]),
            Err(ChangeError::StringTooLong)
        );
        assert_eq!(tree, fixture());
    }

    #[test]
    fn inverse_path_keeps_structure_checks() {
        let mut tree = fixture();
        let dup = Op::Insert {
            parent: "root".into(),
            index: 0,
            node: text("hero-title", "dup"),
        };
        assert_eq!(
            apply_inverse_mut(&mut tree, &[dup]),
            Err(ChangeError::DuplicateId)
        );
        let mut bad = text("ok-id", "x");
        bad.kind = "two words".into();
        let bad_kind = Op::Insert {
            parent: "root".into(),
            index: 0,
            node: bad,
        };
        assert_eq!(
            apply_inverse_mut(&mut tree, &[bad_kind]),
            Err(ChangeError::InvalidKind)
        );
        assert_eq!(tree, fixture());
    }

    #[test]
    fn rollback_restores_large_removed_node() {
        let tree = big_section();
        let mut cur = tree.clone();
        let err = apply_mut(
            &mut cur,
            &[
                Op::Remove { id: "huge".into() },
                Op::Remove {
                    id: "missing".into(),
                },
            ],
        );
        assert_eq!(err, Err(ChangeError::NodeNotFound));
        assert_eq!(cur, tree);
    }

    #[test]
    fn a_root_with_another_id_is_not_wrapped_again() {
        let tree = crate::content::Node {
            id: "imported".into(),
            kind: "page".into(),
            style: Map::new(),
            text: None,
            binding: None,
            children: vec![crate::content::Node {
                id: "section".into(),
                kind: "section".into(),
                style: Map::new(),
                text: None,
                binding: None,
                children: Vec::new(),
            }],
        };
        let root = editor_page_tree("page", &tree, &Map::new());
        assert_eq!((root.id.as_str(), ids(&root)), ("page", vec!["section"]));
        let set = [Op::SetStyle {
            id: "section".into(),
            prop: "padding".into(),
            value: json!("8px"),
        }];
        let (after, seo, _) = apply_to_editor_page("page", &tree, &Map::new(), &set).unwrap();
        let root = editor_page_tree("page", &after, &seo);
        assert_eq!((root.id.as_str(), ids(&root)), ("page", vec!["section"]));
    }

    #[test]
    fn editor_page_root_is_a_valid_insert_parent() {
        let page_id = "01ARZ3NDEKTSV4RRFFQ69G5FAV";
        let tree = crate::content::Node {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FAW".into(),
            kind: "section".into(),
            style: Default::default(),
            text: None,
            binding: None,
            children: vec![],
        };
        let mut props = BTreeMap::new();
        props.insert("text".into(), json!("Paragraph"));
        let node = Node {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FAX".into(),
            kind: "text".into(),
            props,
            style: BTreeMap::new(),
            content: None,
            binding: None,
            children: vec![],
        };
        let (after, _, inverse) = apply_to_editor_page(
            page_id,
            &tree,
            &Map::new(),
            &[Op::Insert {
                parent: page_id.into(),
                index: 1,
                node,
            }],
        )
        .unwrap();
        assert_eq!(after.kind, "page");
        assert_eq!(after.children.len(), 2);
        assert_eq!(after.children[1].kind, "text");
        assert_eq!(after.children[1].text.as_deref(), Some("Paragraph"));
        let (restored, _, _) =
            apply_to_editor_page(page_id, &after, &Map::new(), &inverse).unwrap();
        assert_eq!(restored, tree);
    }

    #[test]
    fn a_style_on_the_page_itself_is_stored_and_undone() {
        let tree = to_content_tree(&n("only", vec![text("t", "Hi")]));
        let set = [Op::SetStyle {
            id: "page".into(),
            prop: "background-color".into(),
            value: "#ffeeaa".into(),
        }];
        let (after, seo, inverse) = apply_to_editor_page("page", &tree, &Map::new(), &set).unwrap();
        assert_eq!(after.kind, "page");
        assert_eq!(after.style["background-color"], "#ffeeaa");
        assert_eq!(editor_page_tree("page", &after, &seo).children.len(), 1);
        let (back, _, _) = apply_inverse_to_editor_page("page", &after, &seo, &inverse).unwrap();
        assert_eq!(back, tree);
    }

    #[test]
    fn empty_patch_is_identity() {
        let tree = fixture();
        assert_eq!(apply(&tree, &[]).unwrap(), tree);
        assert!(invert(&tree, &[]).unwrap().is_empty());
    }

    /// Property: for random valid patches (and sequences), apply + inverse
    /// returns the original tree. No extra test crate; a tiny LCG is enough.
    #[test]
    fn random_patches_plus_inverse_are_identity() {
        let mut rng = Lcg(0xC0FFEE);
        for _ in 0..200 {
            let tree = random_tree(&mut rng, 8);
            let patch = random_patch(&mut rng, &tree);
            if patch.is_empty() {
                continue;
            }
            assert!(
                apply_inverse_is_identity(&tree, &patch).unwrap(),
                "patch={patch:?} tree={tree:?}"
            );
        }
        for _ in 0..50 {
            let start = random_tree(&mut rng, 6);
            let mut cur = start.clone();
            let mut invs = Vec::new();
            for _ in 0..6 {
                let patch = random_patch(&mut rng, &cur);
                if patch.is_empty() {
                    continue;
                }
                invs.push(apply_mut(&mut cur, &patch).unwrap());
            }
            for inv in invs.into_iter().rev() {
                apply_mut(&mut cur, &inv).unwrap();
            }
            assert_eq!(cur, start);
        }
    }

    /// Going back to what is live: whatever was done since, one patch makes the
    /// draft the older page again, and undoing that patch brings the draft back.
    #[test]
    fn a_patch_to_an_older_page_arrives_there_and_can_be_undone() {
        let mut rng = Lcg(0xBACC);
        let mut patched = 0;
        for _ in 0..400 {
            let live = editor_page_tree(
                "page",
                &to_content_tree(&random_tree(&mut rng, 10)),
                &Map::new(),
            );
            let mut draft = live.clone();
            for _ in 0..rng.pick(6) {
                let edit = random_patch(&mut rng, &draft);
                apply_mut(&mut draft, &edit).unwrap();
            }
            let patch = patch_to(&draft, &live);
            assert_eq!(patch.is_empty(), draft == live);
            patched += usize::from(!patch.is_empty());
            let mut back = draft.clone();
            let undo = apply_mut(&mut back, &patch).unwrap();
            assert_eq!(back, live, "patch={patch:?}");
            apply_mut(&mut back, &undo).unwrap();
            assert_eq!(back, draft, "undo={undo:?}");
        }
        assert!(patched > 200, "only {patched} of them were edited");
    }

    /// The same property through the stored shape: text, extras, styles and
    /// bindings all have to survive a patch and its undo.
    #[test]
    fn random_page_edits_undo_to_the_same_stored_page() {
        let mut rng = Lcg(0xB1D1);
        for _ in 0..300 {
            let tree = to_content_tree(&random_tree(&mut rng, 10));
            let seo = Map::new();
            let apply_tree = editor_page_tree("page", &tree, &seo);
            let mut patch = Vec::new();
            let mut cur = apply_tree.clone();
            for _ in 0..4 {
                let next = random_patch(&mut rng, &cur);
                // The page wrapper has no stored binding or text of its own.
                let styles = |op: &Op| matches!(op, Op::SetStyle { .. } | Op::UnsetStyle { .. });
                if next.iter().any(|op| touches(op, "page") && !styles(op)) {
                    continue;
                }
                apply_mut(&mut cur, &next).unwrap();
                patch.extend(next);
            }
            let (after, after_seo, inverse) =
                apply_to_editor_page("page", &tree, &seo, &patch).unwrap();
            let (back, back_seo, _) =
                apply_inverse_to_editor_page("page", &after, &after_seo, &inverse).unwrap();
            assert_eq!(back, tree, "patch={patch:?}");
            assert_eq!(back_seo, seo);
        }
    }

    fn touches(op: &Op, target: &str) -> bool {
        match op {
            Op::Insert { parent, .. } => parent == target,
            Op::Move { id, parent, .. } => id == target || parent == target,
            Op::Remove { id }
            | Op::Set { id, .. }
            | Op::Unset { id, .. }
            | Op::SetStyle { id, .. }
            | Op::UnsetStyle { id, .. }
            | Op::SetContent { id, .. }
            | Op::SetBinding { id, .. } => id == target,
        }
    }

    fn bound(field: &str) -> Option<Binding> {
        Some(Binding {
            collection: "posts".into(),
            field: Some(field.into()),
            ..Binding::default()
        })
    }

    fn list_page() -> crate::content::Node {
        let mut list = n("list", vec![text("title", ""), text("date", "")]);
        list.kind = "collection-list".into();
        list.binding = Some(Binding {
            collection: "posts".into(),
            list: Some(crate::content::ListConfig {
                limit: Some(3),
                ..Default::default()
            }),
            ..Binding::default()
        });
        list.children[0].binding = bound("title");
        list.children[1].binding = bound("published");
        to_content_tree(&n("root", vec![list]))
    }

    #[test]
    fn undoing_a_removed_list_restores_its_collection_and_fields() {
        let tree = list_page();
        let seo = Map::new();
        let remove = [Op::Remove { id: "list".into() }];
        let (after, seo, inverse) = apply_to_editor_page("page", &tree, &seo, &remove).unwrap();
        assert!(after.children.is_empty());
        // Undo reads the inverse back from the change log.
        let stored: Patch =
            serde_json::from_str(&serde_json::to_string(&inverse).unwrap()).unwrap();
        let (back, _, _) = apply_inverse_to_editor_page("page", &after, &seo, &stored).unwrap();
        assert_eq!(back, tree);
        let list = back.children[0].binding.as_ref().unwrap();
        assert_eq!(list.list.as_ref().unwrap().limit, Some(3));
    }

    #[test]
    fn insert_and_move_keep_bindings_that_were_not_on_the_page_before() {
        let node = from_content_tree(&list_page().children[0]);
        let tree = to_content_tree(&n("root", vec![text("intro", "Hi")]));
        let (after, seo, _) = apply_to_page(
            &tree,
            &Map::new(),
            &[
                Op::Insert {
                    parent: "root".into(),
                    index: 1,
                    node,
                },
                Op::Move {
                    id: "list".into(),
                    parent: "root".into(),
                    index: 0,
                },
            ],
        )
        .unwrap();
        assert_eq!(after.children[0], list_page().children[0]);
        assert!(extras_from_seo(&seo).is_empty());
    }

    #[test]
    fn set_binding_replaces_clears_and_inverts() {
        let tree = list_page();
        let set = |binding| {
            vec![Op::SetBinding {
                id: "title".into(),
                binding,
            }]
        };
        let (after, _, inverse) = apply_to_page(&tree, &Map::new(), &set(None)).unwrap();
        assert!(after.children[0].children[0].binding.is_none());
        assert_eq!(inverse, set(bound("title")));
        let (back, _, _) = apply_to_page(&after, &Map::new(), &inverse).unwrap();
        assert_eq!(back, tree);

        for bad in [
            Binding {
                collection: "No Slug".into(),
                ..Binding::default()
            },
            Binding {
                collection: "posts".into(),
                field: Some("Not A Key".into()),
                ..Binding::default()
            },
            Binding {
                collection: "posts".into(),
                href: Some("__proto__".into()),
                ..Binding::default()
            },
            Binding {
                collection: "posts".into(),
                list: Some(crate::content::ListConfig {
                    limit: Some(0),
                    ..Default::default()
                }),
                ..Binding::default()
            },
        ] {
            assert!(
                matches!(
                    apply_to_page(&tree, &Map::new(), &set(Some(bad.clone()))).unwrap_err(),
                    ChangeError::InvalidBinding(_)
                ),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn unknown_binding_options_are_refused_not_dropped() {
        for raw in [
            r#"[{"op":"set_binding","id":"a","binding":{"collection":"posts","feild":"x"}}]"#,
            r#"[{"op":"set_binding","id":"a","binding":{"collection":"posts","list":{"skip":2}}}]"#,
        ] {
            assert!(serde_json::from_str::<Patch>(raw).is_err(), "{raw}");
        }
        let clear: Patch =
            serde_json::from_str(r#"[{"op":"set_binding","id":"a","binding":null}]"#).unwrap();
        assert!(matches!(&clear[0], Op::SetBinding { binding: None, .. }));
    }

    #[test]
    fn breakpoint_styles_apply_and_invert_separately_from_the_base() {
        let tree = fixture();
        let set = |prop: &str, value: &str| Op::SetStyle {
            id: "hero".into(),
            prop: prop.into(),
            value: json!(value),
        };
        let patch = vec![
            set("flex-direction", "row"),
            set("mobile:flexDirection", "column"),
            set("tablet:gap", "8px"),
        ];
        let after = apply(&tree, &patch).unwrap();
        let style = &after.children[0].style;
        assert_eq!(style["flex-direction"], "row");
        assert_eq!(style["mobile:flex-direction"], "column");
        assert_eq!(style["tablet:gap"], "8px");
        assert!(apply_inverse_is_identity(&tree, &patch).unwrap());
        for (prop, value) in [
            ("print:color", "#fff"),
            ("mobile:onclick", "x"),
            ("mobile:color", "url(x)"),
            ("mobile:display", "wide"),
        ] {
            assert_eq!(
                apply(&tree, &[set(prop, value)]).unwrap_err(),
                ChangeError::InvalidProp,
                "{prop}"
            );
        }
    }

    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1);
            self.0
        }
        fn pick(&mut self, n: usize) -> usize {
            if n == 0 {
                0
            } else {
                (self.next() as usize) % n
            }
        }
    }

    fn walk<'a>(n: &'a Node, out: &mut Vec<&'a Node>) {
        out.push(n);
        for c in &n.children {
            walk(c, out);
        }
    }

    fn random_tree(rng: &mut Lcg, max: usize) -> Node {
        let count = 1 + rng.pick(max);
        let mut root = n("n0", vec![]);
        for i in 1..count {
            let parent = {
                let mut nodes = Vec::new();
                walk(&root, &mut nodes);
                nodes[rng.pick(nodes.len())].id.clone()
            };
            let binding = random_binding(rng);
            let mut style = BTreeMap::new();
            if rng.pick(3) == 0 {
                style.insert(random_style_key(rng), json!("4px"));
            }
            let leaf = Node {
                id: format!("n{i}"),
                kind: "text".into(),
                props: {
                    let mut p = BTreeMap::new();
                    p.insert("text".into(), json!(format!("t{i}")));
                    p
                },
                style,
                content: None,
                binding,
                children: vec![],
            };
            let p = find_mut(&mut root, &parent).unwrap();
            let idx = rng.pick(p.children.len() + 1) as u32;
            p.children.insert(idx as usize, leaf);
        }
        root
    }

    fn random_binding(rng: &mut Lcg) -> Option<Binding> {
        let key = |rng: &mut Lcg| (rng.pick(2) == 0).then(|| format!("f{}", rng.pick(9)));
        (rng.pick(2) == 0).then(|| Binding {
            collection: format!("c{}", rng.pick(5)),
            field: key(rng),
            href: key(rng),
            props: key(rng)
                .map(|k| BTreeMap::from([("alt".to_owned(), k)]))
                .unwrap_or_default(),
            list: (rng.pick(3) == 0).then(|| crate::content::ListConfig {
                limit: Some(1 + rng.pick(20) as u32),
                per_page: (rng.pick(2) == 0).then_some(5),
                sort: vec![crate::content::SortKey::desc("$slug")],
                ..Default::default()
            }),
        })
    }

    fn random_style_key(rng: &mut Lcg) -> String {
        let at = ["", "tablet:", "mobile:"][rng.pick(3)];
        let prop = ["padding", "gap", "font-size"][rng.pick(3)];
        format!("{at}{prop}")
    }

    fn random_text<'a>(rng: &mut Lcg, nodes: &[&'a Node]) -> Option<&'a Node> {
        let texts: Vec<&Node> = nodes.iter().filter(|n| n.kind == "text").copied().collect();
        (!texts.is_empty()).then(|| texts[rng.pick(texts.len())])
    }

    fn random_patch(rng: &mut Lcg, tree: &Node) -> Patch {
        let mut nodes = Vec::new();
        walk(tree, &mut nodes);
        match rng.pick(8) {
            0 => {
                let parent = nodes[rng.pick(nodes.len())];
                let mut node = text(&format!("x{}", rng.next() % 1_000_000), "new");
                node.binding = random_binding(rng);
                vec![Op::Insert {
                    parent: parent.id.clone(),
                    index: rng.pick(parent.children.len() + 1) as u32,
                    node,
                }]
            }
            1 if nodes.len() > 1 => {
                let node = nodes[1 + rng.pick(nodes.len() - 1)];
                vec![Op::Remove {
                    id: node.id.clone(),
                }]
            }
            2 if nodes.len() > 1 => {
                let node = nodes[1 + rng.pick(nodes.len() - 1)];
                let dest = nodes[rng.pick(nodes.len())];
                if contains_id(node, &dest.id) || node.id == dest.id {
                    return vec![];
                }
                let same_parent = dest.children.iter().any(|c| c.id == node.id);
                let max = dest.children.len() + usize::from(!same_parent);
                vec![Op::Move {
                    id: node.id.clone(),
                    parent: dest.id.clone(),
                    index: rng.pick(max) as u32,
                }]
            }
            3 => {
                let Some(node) = random_text(rng, &nodes) else {
                    return vec![];
                };
                vec![Op::Set {
                    id: node.id.clone(),
                    prop: "text".into(),
                    value: json!(format!("v{}", rng.next() % 100)),
                }]
            }
            4 => {
                let node = nodes[rng.pick(nodes.len())];
                vec![Op::SetBinding {
                    id: node.id.clone(),
                    binding: random_binding(rng),
                }]
            }
            5 => {
                let node = nodes[rng.pick(nodes.len())];
                vec![Op::SetStyle {
                    id: node.id.clone(),
                    prop: random_style_key(rng),
                    value: json!(format!("{}px", 1 + rng.pick(90))),
                }]
            }
            6 => {
                let node = nodes[rng.pick(nodes.len())];
                vec![Op::UnsetStyle {
                    id: node.id.clone(),
                    prop: random_style_key(rng),
                }]
            }
            _ => {
                let Some(node) = random_text(rng, &nodes) else {
                    return vec![];
                };
                vec![Op::SetContent {
                    id: node.id.clone(),
                    content: Some(format!("c{}", rng.next() % 100)),
                }]
            }
        }
    }

    #[test]
    fn button_label_round_trips_through_the_stored_text() {
        let stored: crate::content::Node = serde_json::from_value(json!({
            "id": crate::content::new_id(), "kind": "button", "text": "Button", "children": []
        }))
        .unwrap();
        for prop in ["label", "text"] {
            let patch = vec![Op::Set {
                id: stored.id.clone(),
                prop: prop.into(),
                value: json!("Buy now"),
            }];
            let (after, inverse) = apply_to_content(&stored, &patch).unwrap();
            assert_eq!(after.text.as_deref(), Some("Buy now"));
            let (back, _) = apply_to_content(&after, &inverse).unwrap();
            assert_eq!(back.text.as_deref(), Some("Button"));
        }
    }
}
