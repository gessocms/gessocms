//! The background job that keeps the published site in step with the database.
//!
//! Every change that visitors can see asks for a rebuild with [`owe`], also when
//! whoever made it is cut off. Requests that arrive while one is running share
//! the next run. Whoever asked is answered once the pages that visitors see first
//! are online ([`super::steps`]); one that asks while the others are being made
//! goes first. The job does not belong to the
//! request that started it, so a closed tab or a timed-out request can neither
//! stop it nor hide how it ended: the last result stays readable through
//! `GET /api/editor/publish/status`.

use super::build;
use super::redirects::RuleCache;
use super::steps::{self, Done, Left, Steps};
use super::{managed, out_dir, require_publisher, PublishError, PublishReport, PublishRequest};
use crate::auth::AuthUser;
use crate::http::{ApiError, AppState};
use axum::extract::State;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use gesso_core::roles::Permission;
use gesso_db::live_log::Seen;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tokio::sync::{oneshot, watch};

/// How long a request waits for its rebuild before it answers "building".
const ANSWER_WITHIN: Duration = Duration::from_secs(8);
/// How long to wait for a publish by another process (`gesso publish`).
const LOCK_WAIT: Duration = Duration::from_secs(120);

/// How often the files of the site are compared with what was written, while
/// somebody publishes. It is done after an answer, never before one.
const LOOK_EVERY: Duration = Duration::from_secs(60 * 60);

/// Pauses before a rebuild that failed is tried again without anybody asking.
/// The last one is repeated.
const TRY_AGAIN: [Duration; 3] = match cfg!(test) {
    true => [Duration::from_secs(1); 3],
    false => [
        Duration::from_secs(30),
        Duration::from_secs(2 * 60),
        Duration::from_secs(10 * 60),
    ],
};

/// The site is not what it should be, since the first of these failures.
#[derive(Debug, Clone, Copy)]
struct Failing {
    since: i64,
    times: usize,
    /// It may work without a change by a person, and is tried again.
    again: bool,
}

/// How the last rebuild ended.
#[derive(Debug, Clone, Default)]
struct Outcome {
    /// Why the live site was not updated.
    error: Option<String>,
    /// There is no site to publish yet.
    empty: bool,
    /// The site has all changes up to this one, if that is known.
    seen: Option<Seen>,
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
    failing: Option<Failing>,
}

/// When the folder was last found to hold what was written there.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
enum Looked {
    /// Not since the program started. What changed meanwhile goes online first,
    /// if the next rebuild can do that without the rest of the site.
    #[default]
    NotYet,
    /// The next rebuild looks at every file.
    Doubtful,
    /// A rebuild runs that looks. If somebody doubts the folder meanwhile, that
    /// counts for the one after it.
    Looking,
    At(Instant),
}

pub struct Rebuild {
    queue: Mutex<Queue>,
    /// The highest request number whose rebuild has ended.
    ended: watch::Sender<u64>,
    pub(crate) rules: RuleCache,
    /// When the site changes without anybody saving something: a change for
    /// locations that begins or ends. Nothing until the first rebuild.
    due: Mutex<Option<Option<i64>>>,
    looked: Mutex<Looked>,
    /// The site changed before anybody looked at its files. Hosts hear of it
    /// after the look.
    untold: AtomicBool,
    /// While a test holds it, no rebuild goes on after its first step.
    #[cfg(test)]
    pub(crate) gate: Arc<Mutex<()>>,
}

impl Default for Rebuild {
    fn default() -> Self {
        Self {
            queue: Mutex::default(),
            ended: watch::Sender::new(0),
            rules: RuleCache::default(),
            due: Mutex::default(),
            looked: Mutex::default(),
            untold: AtomicBool::default(),
            #[cfg(test)]
            gate: Arc::default(),
        }
    }
}

impl Rebuild {
    fn queue(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// When the next rebuild is due on its own, once that is known.
    pub(super) fn due(&self) -> Option<Option<i64>> {
        *self.due.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn set_due(&self, due: Option<i64>) {
        *self.due.lock().unwrap_or_else(|e| e.into_inner()) = Some(due);
    }

    fn looked(&self) -> MutexGuard<'_, Looked> {
        self.looked.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The next rebuild compares every file with what was written.
    pub(super) fn look_again(&self) {
        *self.looked() = Looked::Doubtful;
    }

    /// A rebuild runs that looks if nobody did yet. Says whether it is the first
    /// one of this program.
    fn begin_to_look(&self) -> bool {
        let mut looked = self.looked();
        let is_new = *looked == Looked::NotYet;
        if !matches!(*looked, Looked::At(_)) {
            *looked = Looked::Looking;
        }
        is_new
    }

    /// No rebuild looked at the files of the site since the program started, and
    /// none does now.
    pub(super) fn is_new(&self) -> bool {
        *self.looked() == Looked::NotYet
    }

    #[cfg(test)]
    pub(crate) fn next_due(&self) -> Option<i64> {
        self.due().flatten()
    }

    /// Rebuilds asked for so far.
    #[cfg(test)]
    pub(crate) fn asked(&self) -> u64 {
        self.queue().asked
    }

    #[cfg(test)]
    pub(crate) fn is_running(&self) -> bool {
        self.queue().running_since.is_some()
    }

    /// Wait until no rebuild runs.
    pub(crate) async fn idle(&self) {
        let mut ended = self.ended.subscribe();
        let _ = ended
            .wait_for(|_| self.queue().running_since.is_none())
            .await;
    }

    /// A rebuild failed. How long to wait before the next try, if there is one.
    fn failed(&self, again: bool) -> Option<Duration> {
        let mut queue = self.queue();
        let failing = queue.failing.get_or_insert_with(|| Failing {
            since: gesso_db::now_ms(),
            times: 0,
            again,
        });
        failing.times += 1;
        failing.again = again;
        let pause = TRY_AGAIN[failing.times.min(TRY_AGAIN.len()) - 1];
        again.then_some(pause)
    }

    /// Requests up to `covered` can be answered. The rebuild goes on.
    fn online(&self, covered: u64, outcome: Outcome) {
        self.queue().last = Some(outcome);
        self.ended.send_replace(covered);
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
struct Running {
    rebuild: Arc<Rebuild>,
    ended: bool,
}

impl Drop for Running {
    fn drop(&mut self) {
        // Another job may be running since this one ended.
        if self.ended {
            return;
        }
        let asked = self.rebuild.queue().asked;
        self.rebuild.end(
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

async fn wait(state: &AppState, ticket: u64, limit: Duration) {
    let mut ended = state.rebuild.ended.subscribe();
    let _ = tokio::time::timeout(limit, ended.wait_for(|n| *n >= ticket)).await;
}

async fn run(state: AppState) {
    let mut running = Running {
        rebuild: state.rebuild.clone(),
        ended: false,
    };
    let mut left = None;
    // Something changed since hosts were last told.
    let mut changed = false;
    let mut again;
    let mut covered;
    loop {
        // Everything asked for before the database is read is covered.
        covered = state.rebuild.queue().asked;
        let started = Instant::now();
        let seen = gesso_db::live_log::last(&state.pool).await.ok();
        let begun = Outcome {
            seen,
            ..Outcome::now(started)
        };
        let result = export(&state, covered, left.take(), started, &begun).await;
        let mut outcome = Outcome {
            seen: begun.seen,
            ..Outcome::now(started)
        };
        let mut told = None;
        again = None;
        match result {
            Ok(done) => {
                let report = done.report;
                tracing::info!(
                    pages = report.pages,
                    rendered = report.rendered,
                    changed = report.changed,
                    complete = done.left.is_none(),
                    ms = outcome.took.as_millis() as u64,
                    "published site updated"
                );
                outcome.pages = report.pages;
                outcome.rendered = report.rendered;
                changed |= report.changed;
                if changed {
                    outdated(&state).await;
                }
                // Not while the folder holds parts of two sites.
                left = done.left;
                if left.is_none() {
                    state.rebuild.queue().failing = None;
                    let untold = &state.rebuild.untold;
                    changed |= untold.swap(false, Ordering::Relaxed);
                    match state.rebuild.is_new() {
                        true => untold.store(changed, Ordering::Relaxed),
                        false => told = Some(changed),
                    }
                    changed = false;
                }
            }
            Err(PublishError::NoSite) => outcome.empty = true,
            Err(e) => {
                tracing::error!(error = %e, "the published site could not be updated");
                outcome.error = Some(reason(&e));
                state.rebuild.look_again();
                again = state.rebuild.failed(may_pass(&e));
            }
        }
        let more = state.rebuild.end(covered, outcome);
        running.ended = !more;
        if let Some(changed) = told {
            crate::deploy::auto_deploy(&state, changed);
        }
        if !more {
            break;
        }
    }
    look(&state).await;
    if let Some(pause) = again {
        tokio::spawn(try_again(state, covered, pause));
    }
}

/// Whether the next try can work without a change by a person. The others are
/// about what the site says.
fn may_pass(error: &PublishError) -> bool {
    matches!(
        error,
        PublishError::Io(_) | PublishError::Db(_) | PublishError::Busy(_)
    )
}

/// The site may be a mix of old and new pages, so it does not wait for somebody
/// to publish something.
async fn try_again(state: AppState, covered: u64, pause: Duration) {
    tokio::select! {
        () = tokio::time::sleep(pause) => {}
        () = state.leaving.going() => return,
    }
    // Whoever asked since then has a try of their own.
    if state.rebuild.queue().asked == covered {
        tracing::info!("trying again to bring the published site up to date");
        request(&state);
    }
}

impl Outcome {
    fn now(started: Instant) -> Self {
        Self {
            finished_at: gesso_db::now_ms(),
            took: started.elapsed(),
            ..Self::default()
        }
    }
}

/// Before an answer goes out, so that nobody is told that a host is up to date
/// while it is not.
async fn outdated(state: &AppState) {
    if let Err(error) = gesso_db::deploy::mark_outdated(&state.pool).await {
        tracing::error!(%error, "could not mark deploys as outdated");
    }
}

/// Now and then, see that nobody changed the files of the site, and write again
/// what somebody did.
async fn look(state: &AppState) {
    match *state.rebuild.looked() {
        Looked::At(last) if last.elapsed() >= LOOK_EVERY => {}
        _ => return,
    }
    let dir = state.public_dir.clone();
    let same = async {
        let cache = out_dir::cache_file(&dir)?;
        steps::intact(&dir, &cache).await
    };
    match same.await {
        Ok(true) => *state.rebuild.looked() = Looked::At(Instant::now()),
        Ok(false) => {
            tracing::warn!("files of the published site were changed by hand; writing them again");
            state.rebuild.look_again();
            request(state);
        }
        Err(error) => tracing::warn!(%error, "could not look at the published site"),
    }
}

/// Rebuild the public directory, waiting for a publish by another process.
/// Requests up to `covered` are answered when the first step is online.
async fn export(
    state: &AppState,
    covered: u64,
    mut left: Option<Left>,
    started: Instant,
    begun: &Outcome,
) -> Result<Done, PublishError> {
    // The samples of a new site wait for the first thing somebody publishes.
    let built = out_dir::read_manifest(&state.public_dir).is_some();
    if !built && !gesso_db::published::any(&state.pool).await? {
        return Err(PublishError::NoSite);
    }
    let deadline = Instant::now() + LOCK_WAIT;
    let mut pause = Duration::from_millis(10);
    let is_new = state.rebuild.begin_to_look();
    let early = is_new && managed::is_of_this_database(state).await?;
    loop {
        let (online, first) = oneshot::channel();
        let queue = state.rebuild.clone();
        #[cfg(test)]
        let gate = state.rebuild.gate.clone();
        let steps = Steps {
            trusted: matches!(*state.rebuild.looked(), Looked::At(_)),
            early,
            resume: left.take(),
            online: Some(Box::new(move |report| {
                let _ = online.send(report);
                #[cfg(test)]
                drop(gate.lock());
            })),
            newer: Some(Box::new(move || queue.queue().asked > covered)),
        };
        let publishing = build::publish_in_steps(
            &state.pool,
            PublishRequest {
                out: &state.public_dir,
                site: None,
                base_url: None,
                default_url: state.config.site_url.as_deref(),
                pretty: false,
                protected: managed::protected(&state.config),
                media_dir: Some(state.media_dir.clone()),
                incremental: true,
                max_bytes: state.config.sandbox().then_some(crate::demo::MAX_PUBLIC),
            },
            steps,
        );
        tokio::pin!(publishing);
        let result = tokio::select! {
            // It is sent before the end, and says what the end does not.
            biased;
            Ok(report) = first => {
                tracing::info!(
                    rendered = report.rendered,
                    ms = started.elapsed().as_millis() as u64,
                    "what visitors look for first is online"
                );
                outdated(state).await;
                let told = settle(state, &report).await;
                let mut outcome = Outcome {
                    seen: begun.seen.clone(),
                    ..Outcome::now(started)
                };
                outcome.pages = report.pages;
                outcome.rendered = report.rendered;
                state.rebuild.online(covered, outcome);
                let result = publishing.await;
                told?;
                result
            }
            result = &mut publishing => result,
        };
        match result {
            Err(PublishError::Busy(_)) if Instant::now() < deadline => {
                tokio::time::sleep(pause).await;
                pause = (pause * 2).min(Duration::from_millis(500));
            }
            Ok(done) => {
                settle(state, &done.report).await?;
                let mut looked = state.rebuild.looked();
                if *looked == Looked::Looking {
                    // What it found and did not put right yet is in `done.left`,
                    // which the next one has.
                    *looked = match done.small {
                        true => Looked::NotYet,
                        false => Looked::At(Instant::now()),
                    };
                }
                drop(looked);
                return Ok(done);
            }
            Err(error) => return Err(error),
        }
    }
}

/// What a rebuild leaves to do in the database and for other programs.
async fn settle(state: &AppState, report: &PublishReport) -> Result<(), PublishError> {
    state.rebuild.set_due(report.due);
    if !report.gone.is_empty() {
        // Kept, so that the old address of a service leads on.
        let mut turn = crate::host::switch::turn(state).await?;
        gesso_db::locations::set_gone_in(&mut turn, &report.site_id, &report.gone).await?;
        turn.commit().await.map_err(gesso_db::DbError::from)?;
    }
    crate::addons::hooks::tell(&state.pool, &state.switch, &report.site_id, &report.news).await;
    Ok(())
}

/// What went wrong, for someone who cannot read the server log.
fn reason(error: &PublishError) -> String {
    use std::io::ErrorKind;
    match error {
        PublishError::NoSite => "There is no site to publish yet.".into(),
        PublishError::Busy(_) => "Another publish is still running. Try again in a moment.".into(),
        PublishError::Redirect(slug) => format!(
            "The old address /{slug} is claimed twice. Remove it from one page under Google and sharing, then publish again."
        ),
        PublishError::Slug(slug) => {
            format!("The page address /{slug} cannot be published. Change it, then publish again.")
        }
        PublishError::TooLarge(max) => format!(
            "The published site would be larger than the {} MB it may have. Take something out, then publish again.",
            max / (1024 * 1024)
        ),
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

/// A rebuild that is due because of something visitors can see.
///
/// Whoever changes such a thing makes this before the commit and pays it when
/// all is done. When it never comes to that, because a request was dropped, a
/// later step failed or a job was cancelled, dropping this asks for the rebuild.
/// So work that commits piece by piece has one of these for all of it.
#[must_use]
pub(crate) struct Owed {
    state: AppState,
    due: AtomicBool,
}

/// To be called before the commit of a change that visitors can see.
pub(crate) fn owe(state: &AppState) -> Owed {
    owe_if(state, true)
}

/// [`owe`], for a change that may not be visible, or not yet: see [`Owed::note`].
pub(crate) fn owe_if(state: &AppState, visible: bool) -> Owed {
    Owed {
        state: state.clone(),
        due: AtomicBool::new(visible),
    }
}

impl Owed {
    /// The next commit holds something visitors can see.
    pub(crate) fn note(&self) {
        self.due.store(true, Ordering::Relaxed);
    }

    /// Nothing came of it that visitors can see.
    pub(crate) fn waive(mut self) {
        *self.due.get_mut() = false;
    }

    /// Rebuild the public directory and, when it changed, fire the automatic
    /// deploys. Waits a few seconds for the result: `ok`, `failed`, `no_site`,
    /// or `building` while the job is still going. Does nothing when no rebuild
    /// is due.
    pub(crate) async fn pay(self) -> &'static str {
        self.pay_and_tell().await.0
    }

    /// [`Owed::pay`], with the reason when the live site was not updated.
    pub(super) async fn pay_and_tell(mut self) -> (&'static str, Option<String>) {
        if !std::mem::take(self.due.get_mut()) {
            let (live, error) = live(&self.state);
            return (live.as_str(), error);
        }
        // Asks before it waits, so nothing is lost when this is dropped.
        update_within(&self.state, ANSWER_WITHIN).await
    }
}

impl Drop for Owed {
    fn drop(&mut self) {
        if !*self.due.get_mut() {
            return;
        }
        // Without a runtime the server is gone. It rebuilds when it starts.
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let state = self.state.clone();
        runtime.spawn(async move {
            // SQLite may still be at work on the commit nobody waits for now.
            // Whoever gets the next turn comes after it.
            drop(gesso_db::begin_immediate(&state.pool).await);
            request(&state);
        });
    }
}

/// Whether this process has made the site with all changes up to `seen`, and
/// visitors find it. Files that they do not look for first can still follow.
pub(super) fn is_online(state: &AppState, seen: &Seen) -> bool {
    let queue = state.rebuild.queue();
    let last = queue.last.as_ref();
    last.is_some_and(|last| last.error.is_none() && !last.empty && last.seen.as_ref() == Some(seen))
}

/// Wait until everything that was asked for so far is online, or failed.
pub(super) async fn answered(state: &AppState) {
    let ticket = state.rebuild.queue().asked;
    wait(state, ticket, Duration::MAX).await;
}

pub(super) async fn update_within(
    state: &AppState,
    limit: Duration,
) -> (&'static str, Option<String>) {
    let ticket = request(state);
    wait(state, ticket, limit).await;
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

/// Clear away uploads that a stop cut off. Make the WebP versions of images
/// uploaded before Gesso made them, then show them on the site. Runs in the
/// background once the server has started.
pub(super) fn catch_up(state: &AppState) {
    let state = state.clone();
    tokio::spawn(async move {
        let root = state.public_dir.canonicalize();
        let removed =
            super::blocking(move || Ok(root.map_or(Ok(()), |r| out_dir::remove_spare(&r))?));
        if let Err(error) = removed.await {
            tracing::warn!(%error, "could not remove the old copy of the published site");
        }
        crate::media::marks::settle(&state).await;
        crate::media::upload::sweep(&state.media.spool_dir, &state.media.dir).await;
        let images = crate::media::webp::catch_up(&state).await;
        if images > 0 {
            tracing::info!(images, "made WebP versions of images uploaded earlier");
            // They are files beside the images, and no row says so.
            if let Err(error) = gesso_db::live_log::look_at_all(&state.pool).await {
                tracing::warn!(%error, "could not note the new versions of images");
            }
            request(&state);
        }
    });
}

/// When the published site was last brought up to date by this process, and
/// why that did not work the last time.
pub(crate) fn last_build(state: &AppState) -> (Option<i64>, Option<String>) {
    let queue = state.rebuild.queue();
    let last = queue.last.as_ref();
    (
        last.map(|o| o.finished_at),
        last.and_then(|o| o.error.clone()),
    )
}

/// What a person reads below the reason why the site is not up to date.
fn meanwhile(partly: bool, again: bool) -> &'static str {
    match (partly, again) {
        (true, true) => "Your changes are saved. Some pages are new already, the others still show the previous version. Gesso tries again by itself.",
        (true, false) => "Your changes are saved. Some pages are new already, the others still show the previous version.",
        (false, true) => "Your changes are saved. Visitors still see the previous version. Gesso tries again by itself.",
        (false, false) => "Your changes are saved. Visitors still see the previous version.",
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    /// `ok`, `building`, `failed` or `no_site`; same words as `staticExport`.
    state: &'static str,
    error: Option<String>,
    started_at: Option<i64>,
    finished_at: Option<i64>,
    /// Since when it does not work. Stays while it is tried again.
    failed_since: Option<i64>,
    /// What visitors see meanwhile, and whether somebody has to do something.
    hint: Option<&'static str>,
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
    Extension(user): Extension<AuthUser>,
) -> Result<Json<Status>, ApiError> {
    let (live, error) = live(&state);
    // It can name any page of the site.
    let error = error.filter(|_| !user.0.reach().is_limited());
    let deploy = crate::deploy::summary(&state, user.can(Permission::ManageSettings)).await?;
    let partly = live == Live::Failed && out_dir::is_unfinished(&state.public_dir);
    let queue = state.rebuild.queue();
    let last = queue.last.as_ref();
    let failing = queue.failing.filter(|_| live == Live::Failed);
    Ok(Json(Status {
        state: live.as_str(),
        error,
        started_at: queue.running_since,
        finished_at: last.map(|o| o.finished_at),
        failed_since: failing.map(|f| f.since),
        hint: (live == Live::Failed).then(|| meanwhile(partly, failing.is_some_and(|f| f.again))),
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
    let user = require_publisher(user)?;
    state.rebuild.look_again();
    owe(&state).pay().await;
    status(State(state), Extension(user)).await
}
