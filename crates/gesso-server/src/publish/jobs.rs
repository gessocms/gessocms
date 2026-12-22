//! The background job that keeps the published site in step with the database.
//!
//! Every change that visitors can see asks for a rebuild. Requests that arrive
//! while one is running share the next run. The job does not belong to the
//! request that started it, so a closed tab or a timed-out request can neither
//! stop it nor hide how it ended: the last result stays readable through
//! `GET /api/editor/publish/status`.

use super::redirects::RuleCache;
use super::{build, out_dir, require_writer, PublishError, PublishReport, PublishRequest};
use crate::auth::AuthUser;
use crate::http::{ApiError, AppState};
use axum::extract::State;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use gesso_core::roles::Role;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tokio::sync::watch;

/// How long a request waits for its rebuild before it answers "building".
const ANSWER_WITHIN: Duration = Duration::from_secs(8);
/// How long to wait for a publish by another process (`gesso publish`).
const LOCK_WAIT: Duration = Duration::from_secs(120);

/// How the last rebuild ended.
#[derive(Debug, Clone, Default)]
struct Outcome {
    /// Why the live site was not updated.
    error: Option<String>,
    /// There is no site to publish yet.
    empty: bool,
    finished_at: i64,
    took: Duration,
    pages: usize,
    rendered: usize,
}

#[derive(Default)]
struct Queue {
    /// Rebuilds asked for so far; the newest number is the newest content.
    asked: u64,
    running_since: Option<i64>,
    last: Option<Outcome>,
}

pub struct Rebuild {
    queue: Mutex<Queue>,
    /// The highest request number whose rebuild has ended.
    ended: watch::Sender<u64>,
    pub(crate) rules: RuleCache,
}

impl Default for Rebuild {
    fn default() -> Self {
        Self {
            queue: Mutex::default(),
            ended: watch::Sender::new(0),
            rules: RuleCache::default(),
        }
    }
}

impl Rebuild {
    fn queue(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Record the end of the rebuild that covered requests up to `covered`.
    /// Returns whether newer requests are waiting.
    fn end(&self, covered: u64, outcome: Outcome) -> bool {
        let mut queue = self.queue();
        queue.last = Some(outcome);
        let more = queue.asked > covered;
        queue.running_since = more.then(gesso_db::now_ms);
        drop(queue);
        self.ended.send_replace(covered);
        more
    }
}

/// If the job dies without an answer (a panic), say so instead of leaving
/// "building" on screen forever.
struct Running(Arc<Rebuild>);

impl Drop for Running {
    fn drop(&mut self) {
        if self.0.queue().running_since.is_none() {
            return;
        }
        let asked = self.0.queue().asked;
        self.0.end(
            asked,
            Outcome {
                error: Some("The update stopped unexpectedly. The server log has details.".into()),
                finished_at: gesso_db::now_ms(),
                ..Outcome::default()
            },
        );
    }
}

/// Ask for a rebuild; returns the number to pass to [`wait`].
fn request(state: &AppState) -> u64 {
    let (ticket, start) = {
        let mut queue = state.rebuild.queue();
        queue.asked += 1;
        let start = queue.running_since.is_none();
        if start {
            queue.running_since = Some(gesso_db::now_ms());
        }
        (queue.asked, start)
    };
    if start {
        tokio::spawn(run(state.clone()));
    }
    ticket
}

async fn wait(state: &AppState, ticket: u64) {
    let mut ended = state.rebuild.ended.subscribe();
    let _ = tokio::time::timeout(ANSWER_WITHIN, ended.wait_for(|n| *n >= ticket)).await;
}

async fn run(state: AppState) {
    let _running = Running(state.rebuild.clone());
    loop {
        // Everything asked for before the database is read is covered.
        let covered = state.rebuild.queue().asked;
        let started = Instant::now();
        let result = export(&state).await;
        let mut outcome = Outcome {
            finished_at: gesso_db::now_ms(),
            took: started.elapsed(),
            ..Outcome::default()
        };
        let mut changed = None;
        match result {
            Ok(report) => {
                tracing::info!(
                    pages = report.pages,
                    rendered = report.rendered,
                    changed = report.changed,
                    ms = outcome.took.as_millis() as u64,
                    "published site updated"
                );
                outcome.pages = report.pages;
                outcome.rendered = report.rendered;
                changed = Some(report.changed);
            }
            Err(PublishError::NoSite) => outcome.empty = true,
            Err(e) => {
                tracing::error!(error = %e, "the published site could not be updated");
                outcome.error = Some(reason(&e));
            }
        }
        // Before the answer goes out, so that nobody is told that a host is
        // up to date while it is not.
        if changed == Some(true) {
            if let Err(error) = gesso_db::deploy::mark_outdated(&state.pool).await {
                tracing::error!(%error, "could not mark deploys as outdated");
            }
        }
        let more = state.rebuild.end(covered, outcome);
        if let Some(changed) = changed {
            crate::deploy::auto_deploy(&state, changed);
        }
        if !more {
            return;
        }
    }
}

/// Rebuild the public directory, waiting for a publish by another process.
async fn export(state: &AppState) -> Result<PublishReport, PublishError> {
    let deadline = Instant::now() + LOCK_WAIT;
    let mut pause = Duration::from_millis(10);
    loop {
        let result = build::publish_site(
            &state.pool,
            PublishRequest {
                out: &state.public_dir,
                site: None,
                base_url: None,
                default_url: state.config.site_url.as_deref(),
                pretty: false,
                protected: protected(state),
                media_dir: Some(state.media_dir.clone()),
                incremental: true,
            },
        )
        .await;
        match result {
            Err(PublishError::Busy(_)) if Instant::now() < deadline => {
                tokio::time::sleep(pause).await;
                pause = (pause * 2).min(Duration::from_millis(500));
            }
            other => return other,
        }
    }
}

/// Folders and files a misconfigured public folder must never replace.
fn protected(state: &AppState) -> Vec<PathBuf> {
    let mut paths = vec![state.media_dir.clone(), state.config.uploads_dir()];
    paths.extend(super::sqlite_file(&state.config.database_url()));
    paths
}

/// What went wrong, for someone who cannot read the server log.
fn reason(error: &PublishError) -> String {
    use std::io::ErrorKind;
    match error {
        PublishError::NoSite => "There is no site to publish yet.".into(),
        PublishError::Busy(_) => "Another publish is still running. Try again in a moment.".into(),
        PublishError::Redirect(slug) => format!(
            "The old address /{slug} is claimed twice. Remove it from one page under SEO, then publish again."
        ),
        PublishError::Slug(slug) => {
            format!("The page address /{slug} cannot be published. Change it, then publish again.")
        }
        PublishError::Io(e) if e.kind() == ErrorKind::StorageFull => {
            "The disk of the server is full.".into()
        }
        PublishError::Io(e)
            if matches!(e.kind(), ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem) =>
        {
            "The server is not allowed to write to the folder of the published site.".into()
        }
        // The details name paths of the server, which not every editor should see.
        PublishError::OutDir(_) => "The folder set for the published site holds something else, \
             so Gesso left it alone. The server log names it."
            .into(),
        PublishError::Render(e) => format!("A page could not be rendered: {e}."),
        PublishError::Db(_) => "The database could not be read.".into(),
        _ => "The server could not write the published site.".into(),
    }
}

/// How the live site relates to the content, as `staticExport` in responses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Live {
    Current,
    Building,
    Failed,
    Empty,
}

impl Live {
    fn as_str(self) -> &'static str {
        match self {
            Self::Current => "ok",
            Self::Building => "building",
            Self::Failed => "failed",
            Self::Empty => "no_site",
        }
    }
}

fn live(state: &AppState) -> (Live, Option<String>) {
    let queue = state.rebuild.queue();
    let live = match &queue.last {
        _ if queue.running_since.is_some() => Live::Building,
        Some(Outcome { error: Some(e), .. }) => return (Live::Failed, Some(e.clone())),
        Some(Outcome { empty: true, .. }) => Live::Empty,
        _ => Live::Current,
    };
    (live, None)
}

/// Rebuild the public directory and, when it changed, fire the automatic
/// deploys. Waits a few seconds for the result: `ok`, `failed`, `no_site`, or
/// `building` while the job is still going.
pub(crate) async fn export_and_deploy(state: &AppState) -> &'static str {
    update(state).await.0
}

/// [`export_and_deploy`], with the reason when the live site was not updated.
pub(super) async fn update(state: &AppState) -> (&'static str, Option<String>) {
    let ticket = request(state);
    wait(state, ticket).await;
    if *state.rebuild.ended.borrow() < ticket {
        return (Live::Building.as_str(), None);
    }
    // This request is done; a newer one may already be running.
    let last = state.rebuild.queue().last.clone().unwrap_or_default();
    match last.error {
        Some(e) => (Live::Failed.as_str(), Some(e)),
        None if last.empty => (Live::Empty.as_str(), None),
        None => (Live::Current.as_str(), None),
    }
}

/// Called once when the server starts: clear folders an interrupted publish
/// left behind, and bring the site up to date with the database (a restored
/// backup, or a new gesso version that renders differently). A folder that
/// cannot be published to is reported now instead of at the first publish.
pub(crate) async fn start(state: &AppState) {
    let (dir, protected) = (state.public_dir.clone(), protected(state));
    let cleaned = tokio::task::spawn_blocking(move || -> Result<usize, PublishError> {
        let root = out_dir::plan(&dir, &protected)?;
        let _lock = out_dir::lock(&root)?;
        Ok(out_dir::clean_stale(&root)?)
    })
    .await;
    match cleaned {
        Ok(Ok(0)) => {}
        Ok(Ok(n)) => tracing::info!(folders = n, "removed leftovers of an interrupted publish"),
        // The rebuild below hits the same problem and reports it.
        Ok(Err(e)) => tracing::warn!(error = %e, "could not check the publish folder"),
        Err(e) => tracing::warn!(error = %e, "publish folder check stopped"),
    }
    crate::deploy::recover(state).await;
    request(state);
    let state = state.clone();
    tokio::spawn(async move {
        let images = crate::media::webp::catch_up(&state).await;
        if images > 0 {
            tracing::info!(images, "made WebP versions of images uploaded earlier");
            request(&state);
        }
    });
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    /// `ok`, `building`, `failed` or `no_site`; same words as `staticExport`.
    state: &'static str,
    error: Option<String>,
    started_at: Option<i64>,
    finished_at: Option<i64>,
    duration_ms: Option<u64>,
    pages: usize,
    rendered: usize,
    deploy: Option<crate::deploy::Summary>,
}

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/publish/status", get(status))
        .route("/publish/rebuild", post(rebuild))
}

async fn status(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
) -> Result<Json<Status>, ApiError> {
    let (live, error) = live(&state);
    let deploy = crate::deploy::summary(&state, user.role == Role::Owner).await?;
    let queue = state.rebuild.queue();
    let last = queue.last.as_ref();
    Ok(Json(Status {
        state: live.as_str(),
        error,
        started_at: queue.running_since,
        finished_at: last.map(|o| o.finished_at),
        duration_ms: last.map(|o| o.took.as_millis() as u64),
        pages: last.map_or(0, |o| o.pages),
        rendered: last.map_or(0, |o| o.rendered),
        deploy,
    }))
}

/// Try again after a failure.
async fn rebuild(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
) -> Result<Json<Status>, ApiError> {
    let user = require_writer(user)?;
    export_and_deploy(&state).await;
    status(State(state), Extension(user)).await
}
