//! The public folder the server builds and serves at `/`.
//!
//! The folder is derived data: it can be missing (a restored backup, a new
//! disk) or built by an older Gesso. Every build is stamped with the program
//! that made it, the pages it was made from and a random id, and the stamp is
//! also stored in the database. At startup the two must agree, or the folder
//! is built again before the first visitor arrives.

use super::out_dir;
use crate::config::Config;
use crate::http::AppState;
use crate::startup::{plain, Problem};
use gesso_db::published::Extent;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Instant;

const META_KEY: &str = "public_build";

/// Identifies the running program: the version, and the size and time of the
/// executable, because the output can change between builds of one version.
fn program() -> &'static str {
    static ID: OnceLock<String> = OnceLock::new();
    ID.get_or_init(|| {
        let file = std::env::current_exe()
            .and_then(std::fs::metadata)
            .ok()
            .map(|m| {
                let time = m
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_secs());
                format!("-{:x}-{time:x}", m.len())
            })
            .unwrap_or_default();
        format!("{}{file}", gesso_core::VERSION)
    })
}

/// Folders and files the public folder must not overlap.
pub(super) fn protected(config: &Config) -> Vec<PathBuf> {
    let mut paths = vec![
        config.media_dir(),
        config.uploads_dir(),
        crate::backup::backups_dir(config),
        config.data_dir.join("gesso.db"),
    ];
    paths.extend(config.database().file());
    paths
}

/// Start a build: until [`finished`] the database says no build is current,
/// so a crash halfway leads to a rebuild at the next start.
pub(super) async fn begin(state: &AppState) -> String {
    remember(state, None).await;
    let pages = match gesso_db::published::extent(&state.pool).await {
        Ok(e) => pages_mark(e),
        // The export is about to fail for the same reason.
        Err(_) => String::new(),
    };
    format!("{}:{pages}:{}", program(), gesso_core::content::new_id())
}

fn pages_mark(e: Extent) -> String {
    format!("{}-{}", e.pages, e.last)
}

pub(super) async fn finished(state: &AppState, stamp: &str) {
    remember(state, Some(stamp)).await;
}

async fn remember(state: &AppState, stamp: Option<&str>) {
    if let Err(e) = gesso_db::meta::set(&state.pool, META_KEY, stamp).await {
        tracing::warn!(error = %e, "could not record the state of the public folder");
    }
}

/// Check before serving that the public folder can be built, so that a wrong
/// `--public-dir` is a clear message now and not a site that never updates.
pub(crate) fn check_folder(config: &Config) -> Result<(), Problem> {
    let shown = config.public_dir();
    let bad = |why: String| Problem::new(format!("cannot use the public folder: {why}"));
    let root = out_dir::plan(&shown, &protected(config)).map_err(|e| {
        bad(format!(
            "{}. Choose another folder with --public-dir",
            e.to_string().replace("--out", &shown.display().to_string())
        ))
    })?;
    // A new build is made next to the folder and swapped in, so the parent
    // has to be writable and on the same filesystem.
    let parent = root.parent().unwrap_or(&root);
    std::fs::create_dir_all(parent)
        .and_then(|()| probe(parent))
        .map_err(|e| {
            bad(format!(
                "cannot write to {} ({}). Gesso builds the site next to {}; give it write access there, or choose another folder with --public-dir",
                parent.display(),
                plain(&e),
                shown.display()
            ))
        })?;
    if is_mount_point(&root, parent) {
        return Err(bad(format!(
            "{} is a mount of its own, so Gesso cannot swap in a new build. Mount its parent folder instead, or set --public-dir to a folder inside the mount",
            shown.display()
        )));
    }
    out_dir::remove_leftovers(&root);
    Ok(())
}

fn probe(dir: &Path) -> std::io::Result<()> {
    let name = format!(".gesso-write-test-{}", gesso_core::content::new_id());
    let path = dir.join(name);
    std::fs::create_dir(&path)?;
    std::fs::remove_dir(&path)
}

#[cfg(unix)]
fn is_mount_point(root: &Path, parent: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (std::fs::metadata(root), std::fs::metadata(parent)) {
        (Ok(a), Ok(b)) => a.dev() != b.dev(),
        _ => false,
    }
}

#[cfg(not(unix))]
fn is_mount_point(_root: &Path, _parent: &Path) -> bool {
    false
}

/// Rebuild the public folder when it does not match the database. A failure
/// is logged and does not stop the editor from starting.
pub(crate) async fn ensure_current(state: &AppState) {
    let reason = match stale(state).await {
        Ok(None) => return,
        Ok(Some(reason)) => reason,
        Err(e) => {
            tracing::error!(error = %e, "could not check the public site");
            return;
        }
    };
    tracing::info!(reason, "building the public site");
    let started = Instant::now();
    match super::export_managed(state).await {
        "ok" => tracing::info!(
            dir = %state.public_dir.display(),
            ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            "public site is ready"
        ),
        "no_site" => tracing::warn!(
            dir = %state.public_dir.display(),
            "the public folder holds a site that is not in this database; delete the folder to stop serving it"
        ),
        _ => tracing::error!(
            "the public site could not be built (see the error above); visitors get the old build, if there is one"
        ),
    }
}

/// Why the public folder has to be built again, or `None` when it is current.
async fn stale(state: &AppState) -> Result<Option<&'static str>, gesso_db::DbError> {
    let extent = gesso_db::published::extent(&state.pool).await?;
    let Some(built) = out_dir::read_manifest(&state.public_dir) else {
        return Ok((extent.pages > 0).then_some("pages are published but the folder has no build"));
    };
    let Some(stamp) = built.build else {
        return Ok(Some("it was built by an older version"));
    };
    let mut parts = stamp.split(':');
    if parts.next() != Some(program()) {
        return Ok(Some("it was built by another version"));
    }
    if parts.next() != Some(&pages_mark(extent))
        || gesso_db::meta::get(&state.pool, META_KEY).await?.as_deref() != Some(&stamp)
    {
        return Ok(Some("it does not match the database"));
    }
    let complete = built
        .files
        .iter()
        .all(|file| state.public_dir.join(file).is_file());
    Ok((!complete).then_some("files are missing"))
}
