//! The blocks that the add-ons of a site bring.

use super::{Addon, Block};
use std::collections::BTreeMap;
use std::sync::Arc;

/// By their whole names.
#[derive(Clone, Default)]
pub struct Blocks(BTreeMap<String, Arc<Block>>);

impl Blocks {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Blocks of an add-on that was read, and so checked, before. One that a
    /// newer version of this program refuses is left out.
    #[must_use]
    pub fn of(addon: &Addon) -> Vec<Arc<Block>> {
        let blocks = addon.blocks.iter();
        blocks
            .filter_map(|spec| Block::of(addon, spec).ok())
            .map(Arc::new)
            .collect()
    }

    pub fn add(&mut self, blocks: &[Arc<Block>]) {
        for block in blocks {
            self.0.insert(block.name.clone(), block.clone());
        }
    }

    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Block> {
        self.0.get(name).map(|block| &**block)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Block> {
        self.0.values().map(|block| &**block)
    }
}

impl PartialEq for Blocks {
    fn eq(&self, other: &Self) -> bool {
        self.0.len() == other.0.len() && self.iter().zip(other.iter()).all(|(a, b)| a.is(b))
    }
}

impl Block {
    fn is(&self, other: &Self) -> bool {
        self.name == other.name && self.key == other.key
    }
}
