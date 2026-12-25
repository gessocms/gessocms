//! How much the library takes on the disk, all sizes of every picture
//! included, and how much it may.
//!
//! The folder is only looked through when somebody wants to know, and once: what
//! is written after that is added up. Deleting starts over.

use super::MediaError;
use std::path::{Path, PathBuf};
use tokio::sync::Mutex;

pub(crate) struct Space {
    dir: PathBuf,
    limit: Option<u64>,
    used: Mutex<Option<u64>>,
}

impl Space {
    pub(super) fn new(dir: PathBuf, limit: Option<u64>) -> Self {
        Self {
            dir,
            limit,
            used: Mutex::new(None),
        }
    }

    pub(crate) fn limit(&self) -> Option<u64> {
        self.limit
    }

    pub(crate) async fn used(&self) -> u64 {
        self.known(&mut *self.used.lock().await).await
    }

    async fn known(&self, used: &mut Option<u64>) -> u64 {
        if let Some(bytes) = *used {
            return bytes;
        }
        let dir = self.dir.clone();
        let bytes = tokio::task::spawn_blocking(move || size_of(&dir)).await;
        *used.insert(bytes.unwrap_or_default())
    }

    /// Whether so many bytes more would fit now.
    pub(super) async fn check(&self, more: u64) -> Result<(), MediaError> {
        let Some(limit) = self.limit else {
            return Ok(());
        };
        match self.used().await.saturating_add(more) <= limit {
            true => Ok(()),
            false => Err(MediaError::NoRoom),
        }
    }

    /// Count what is written next, unless it does not fit.
    pub(super) async fn take(&self, more: u64) -> Result<(), MediaError> {
        let Some(limit) = self.limit else {
            self.add(more).await;
            return Ok(());
        };
        let mut used = self.used.lock().await;
        let next = self.known(&mut used).await.saturating_add(more);
        if next > limit {
            return Err(MediaError::NoRoom);
        }
        *used = Some(next);
        Ok(())
    }

    /// What the server makes itself, whatever the limit.
    pub(super) async fn add(&self, more: u64) {
        let mut used = self.used.lock().await;
        *used = used.map(|used| used.saturating_add(more));
    }

    /// Something was deleted.
    pub(super) async fn forget(&self) {
        *self.used.lock().await = None;
    }
}

/// Bytes of the files below `dir`. Links are not followed.
pub(crate) fn size_of(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let each = entries.flatten().map(|entry| match entry.metadata() {
        Ok(meta) if meta.is_dir() => size_of(&entry.path()),
        Ok(meta) if meta.is_file() => meta.len(),
        _ => 0,
    });
    each.sum()
}
