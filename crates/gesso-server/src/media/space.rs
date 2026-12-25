//! How much the library takes on the disk, all sizes of every picture
//! included, and how much it may.
//!
//! The folder is only looked through once, when somebody wants to know. After
//! that every file is counted before it is written, and whatever is deleted or
//! did not get written is taken off again. Looking again would miss the files
//! that are being written at that moment, and let others have their room.

use super::MediaError;
use std::future::Future;
use std::io;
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

    /// Without a limit this is only shown, and what is being written during the
    /// first look can be missing.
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

    /// Count what is written next, unless it does not fit. `there` bytes of it
    /// are in the folder already and are written over.
    pub(super) async fn take(&self, more: u64, there: u64) -> Result<(), MediaError> {
        let mut used = self.used.lock().await;
        let next = |used: u64| used.saturating_sub(there).saturating_add(more);
        if let Some(limit) = self.limit {
            if next(self.known(&mut used).await) > limit {
                return Err(MediaError::NoRoom);
            }
        }
        *used = used.map(next);
        Ok(())
    }

    /// What the server makes itself, whatever the limit.
    pub(super) async fn add(
        &self,
        more: u64,
        write: impl Future<Output = io::Result<()>>,
    ) -> io::Result<()> {
        // A first look comes before it or after it.
        let mut used = self.used.lock().await;
        write.await?;
        *used = used.map(|used| used.saturating_add(more));
        Ok(())
    }

    /// So many bytes were deleted, or counted and not written.
    pub(super) async fn give_back(&self, bytes: u64) {
        let mut used = self.used.lock().await;
        *used = used.map(|used| used.saturating_sub(bytes));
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
