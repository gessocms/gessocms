//! The public folder the server builds and serves at `/`.
//!
//! The folder is derived data: it can be missing (a restored backup, a new
//! disk), built by an older Gesso, or behind the database. The first job of a
//! server is therefore a rebuild. It is incremental (see [`super::build`]), so
//! it finds every difference and costs next to nothing when there is none.
//!
//! It also compares every file with what was written, which takes seconds on a
//! large site, and visitors do not wait for that where it is not needed: what is
//! known to have changed goes online first, and the look follows.

use super::{jobs, out_dir, PublishError};
use crate::config::Config;
use crate::http::AppState;
use crate::startup::{self, plain, Problem};
use gesso_db::live_log::Seen;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long visitors wait for the first build before the server answers with
/// what is there.
const READY_WITHIN: Duration = Duration::from_secs(30);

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
    match std::fs::create_dir_all(parent).and_then(|()| probe(parent)) {
        Ok(()) => {}
        // What is published already can still be shown.
        Err(e) if startup::is_full(&e) => startup::warn_full(parent),
        Err(e) => {
            return Err(bad(format!(
                "cannot write to {} ({}). Gesso builds the site next to {}; give it write access there, or choose another folder with --public-dir",
                parent.display(),
                plain(&e),
                shown.display()
            )));
        }
    }
    if is_mount_point(&root, parent) {
        return Err(bad(format!(
            "{} is a mount of its own, so Gesso cannot swap in a new build. Mount its parent folder instead, or set --public-dir to a folder inside the mount",
            shown.display()
        )));
    }
    let cleaned = out_dir::lock(&root).and_then(|_lock| Ok(out_dir::clean_stale(&root)?));
    match cleaned {
        // Whoever holds the lock is using those folders.
        Ok(0) | Err(PublishError::Busy(_)) => {}
        Ok(n) => tracing::info!(folders = n, "removed leftovers of an interrupted publish"),
        Err(e) => tracing::warn!(error = %e, "could not check for an interrupted publish"),
    }
    Ok(())
}

/// Delete the published site and what builds left beside it. A folder Gesso
/// did not make stays.
pub(crate) fn remove(config: &Config) -> Result<(), std::io::Error> {
    let failed = |e: PublishError| std::io::Error::other(e.to_string());
    let root = out_dir::plan(&config.public_dir(), &protected(config)).map_err(failed)?;
    if !root.exists() || out_dir::read_manifest(&root).is_none() {
        return Ok(());
    }
    let mut lock = out_dir::lock(&root);
    // A build that was under way ends when it cannot read the database.
    for _ in 0..100 {
        if !matches!(lock, Err(PublishError::Busy(_))) {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
        lock = out_dir::lock(&root);
    }
    let _lock = lock.map_err(failed)?;
    std::fs::remove_dir_all(&root)?;
    let (Some(parent), Some(name)) = (root.parent(), root.file_name()) else {
        return Ok(());
    };
    let beside = format!(".{}.gesso-", name.to_string_lossy());
    for entry in std::fs::read_dir(parent)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with(&beside) || name.ends_with("-lock") {
            continue;
        }
        match entry.file_type()?.is_dir() {
            true => std::fs::remove_dir_all(entry.path())?,
            false => std::fs::remove_file(entry.path())?,
        }
    }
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

/// What has to happen before the first answer: a page that ended or was taken
/// offline is not shown again. Visitors do not wait for the look at everything
/// that is published, unless something else than a few items changed.
pub(crate) async fn prepare(state: &AppState) {
    super::schedule::make_up(state).await;
    if !is_ready(state).await {
        bring_up_to_date(state).await;
    }
}

/// Compare the public folder with the database and with what was written there,
/// then start the work that can happen behind the server's back. Visitors are
/// answered already.
pub(crate) async fn start(state: &AppState) {
    // It was done before the first answer when it could not wait. With many pages
    // to make it is still under way.
    let _ = tokio::time::timeout(READY_WITHIN, state.rebuild.idle()).await;
    if state.rebuild.is_new() {
        state.rebuild.look_again();
        bring_up_to_date(state).await;
    }
    jobs::catch_up(state);
}

/// Whether visitors can have what is in the folder before [`start`] looked
/// at it: a whole site, made from this database, where no page and no item
/// changed since, and nothing for a location began or ended. Otherwise they wait
/// for the site of now, see [`bring_up_to_date`].
async fn is_ready(state: &AppState) -> bool {
    // What was due while the server was off is online, and all else with it.
    if jobs::is_online(state) {
        return true;
    }
    let Some(seen) = made_after(&state.public_dir) else {
        return false;
    };
    match gesso_db::live_log::last(&state.pool).await {
        Ok(last) => last == seen,
        Err(error) => {
            tracing::error!(%error, "could not look what the public site was made from");
            false
        }
    }
}

/// Whether the folder holds a whole site that was made from this database, which
/// still says all that changed since. Then a small publish is enough before
/// visitors get an answer. It is not after a restored backup, when the server
/// went down in the middle of a publish, and when something for a location began
/// or ended meanwhile.
pub(super) async fn is_of_this_database(state: &AppState) -> Result<bool, gesso_db::DbError> {
    match made_after(&state.public_dir) {
        Some(seen) => gesso_db::live_log::knows(&state.pool, &seen).await,
        None => Ok(false),
    }
}

/// The last change that the site in this folder has, if it is a whole one and
/// nothing but another change makes it another.
fn made_after(dir: &Path) -> Option<Seen> {
    let dir = dir.canonicalize().ok()?;
    let whole = out_dir::live_build(&dir).is_some() && !out_dir::is_unfinished(&dir);
    let (seen, due) = out_dir::read_seen(&dir).filter(|_| whole)?;
    let is_over = due.is_some_and(|due| due <= gesso_db::now_ms());
    (!is_over).then_some(seen)
}

/// Another database takes the place of the one that the folder was made from.
pub(crate) fn forget(config: &Config) -> std::io::Result<()> {
    match config.public_dir().canonicalize() {
        Ok(dir) => out_dir::write_seen(&dir, None, None),
        // There is nothing that visitors could get.
        Err(_) => Ok(()),
    }
}

/// Make the public folder the site of now. A failure is logged and does not stop
/// the editor from starting.
async fn bring_up_to_date(state: &AppState) {
    let dir = &state.public_dir;
    let before = out_dir::read_manifest(dir);
    let reason = match stale(state, before.as_ref()).await {
        Ok(reason) => reason,
        Err(e) => {
            tracing::error!(error = %e, "could not check the public site");
            return;
        }
    };
    if let Some(reason) = reason {
        tracing::info!(reason, "building the public site");
    }
    let started = Instant::now();
    match jobs::update_within(state, READY_WITHIN).await.0 {
        "ok" => {
            let same = out_dir::live_build(dir) == before.map(|m| m.build);
            if reason.is_none() && same {
                return;
            }
            tracing::info!(
                dir = %dir.display(),
                reason = reason.unwrap_or("it did not match the database or this version"),
                ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                "public site is ready"
            );
        }
        "building" => tracing::warn!(
            "the public site is still being built; until it is ready visitors get the old build, if there is one"
        ),
        "no_site" if before.is_some() => tracing::warn!(
            dir = %dir.display(),
            "the public folder holds a site that is not in this database; delete the folder to stop serving it"
        ),
        "no_site" => {}
        _ => tracing::error!(
            "the public site could not be built (see the error above); visitors get the old build, if there is one"
        ),
    }
}

/// Why the public folder certainly has to be built again. `None` when only
/// the rebuild itself can tell.
async fn stale(
    state: &AppState,
    built: Option<&out_dir::Manifest>,
) -> Result<Option<&'static str>, gesso_db::DbError> {
    let Some(built) = built else {
        let live = gesso_db::published::any(&state.pool).await?;
        return Ok(live.then_some("something is published but the folder has no build"));
    };
    if built.build.is_empty() {
        return Ok(Some("it was built by an older version"));
    }
    Ok(None)
}
