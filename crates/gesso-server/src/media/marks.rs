//! Which files are being written or deleted right now.
//!
//! A file comes into the folder before its row is stored, and leaves it after
//! its row is gone. A server that is stopped hard in between leaves files that
//! no screen shows, nobody can delete, and the storage limit counts. So each
//! one gets a mark first: an empty file named after it, where uploads arrive.
//! The next start looks at what is still marked and at nothing else. A file that
//! somebody put into the folder in another way is never touched.

use super::{store, upload, HASH_LOCK_WAIT};
use crate::http::AppState;
use std::io;
use std::path::{Path, PathBuf};

const PREFIX: &str = "unsettled-";

fn path(dir: &Path, hash: &str) -> PathBuf {
    dir.join(format!("{PREFIX}{hash}"))
}

/// The files of this hash are about to come or to go. Hold its lock.
pub(super) async fn set(dir: &Path, hash: &str) -> io::Result<()> {
    tokio::fs::create_dir_all(dir).await?;
    tokio::fs::File::create(path(dir, hash)).await.map(drop)
}

/// Its files and its row agree.
pub(super) async fn clear(dir: &Path, hash: &str) {
    match tokio::fs::remove_file(path(dir, hash)).await {
        Err(e) if e.kind() != io::ErrorKind::NotFound => {
            tracing::warn!(error = %e, "could not remove the mark of a file");
        }
        _ => {}
    }
}

/// Finish what a stop cut off: a file without a row goes.
pub(crate) async fn settle(state: &AppState) {
    let media = &state.media;
    let Ok(mut marks) = tokio::fs::read_dir(&media.spool_dir).await else {
        return;
    };
    let mut freed = 0;
    while let Ok(Some(mark)) = marks.next_entry().await {
        let name = mark.file_name();
        let hash = name.to_str().and_then(|name| name.strip_prefix(PREFIX));
        let Some(hash) = hash.filter(|hash| store::is_hash(hash)) else {
            continue;
        };
        // Somebody sent the same file again, and settles it.
        let Ok(_lock) = media.locks.lock_timeout(hash, HASH_LOCK_WAIT).await else {
            continue;
        };
        if !path(&media.spool_dir, hash).exists() {
            continue;
        }
        match gesso_db::media::get(&state.pool, hash).await {
            Ok(Some(_)) => {}
            Ok(None) => freed += upload::remove_unknown(media, hash).await,
            Err(e) => {
                tracing::warn!(error = %e, "could not look for the row of a file");
                return;
            }
        }
        clear(&media.spool_dir, hash).await;
    }
    if freed > 0 {
        tracing::info!(bytes = freed, "removed files that a stop had cut off");
    }
}
