//! Imports as jobs: read an export, show what it would make, make it, and take
//! it back.
//!
//! The upload only stores the file. Two loops beside the server do the rest,
//! one reading files and one writing to sites, each one job at a time. What a
//! job will make is written down as entries before it begins, and every piece
//! of work is stored together with the entries it settles. So a job that was
//! cut off by a restart goes on where it was, and one that was carried out can
//! be taken back.

mod command;
mod compare;
mod entries;
mod feed;
mod layout;
mod look;
mod plan_view;
mod public;
mod report;
mod routes;
mod run;
mod site;
#[cfg(test)]
mod tests;
mod undo;
mod write;

pub(crate) use command::run_cli;
pub use command::ImportArgs;
pub(crate) use routes::{router, upload_router, TakeBack};

use super::migrate::{self, Choices, ImportBundle, ImportPlan, ParseOptions};
use crate::alarm::Alarm;
use crate::host::switch;
use crate::http::AppState;
use gesso_core::content::value::civil_from_days;
use gesso_core::content::ValidationError;
use gesso_core::roles::Permission;
use gesso_core::zone::Zone;
use gesso_db::imports::{self, Job, State};
use gesso_db::DbError;
use gesso_db::Right;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use tokio::sync::Notify;

/// A folder for each job, below the data folder.
pub(crate) const FOLDER: &str = "imports";
/// The uploaded file, or the feed as it was fetched.
const SOURCE: &str = "source";
const NO_SOURCE: &str = "The file is not on the server any more. Uploads are not part of a backup. Delete this import and choose the file again.";
/// Fields of one collection, a few below what a site allows.
const MAX_FIELDS: usize = 60;
/// Starts of a job that ended with the server. A file that takes the server down must not
/// do it for ever: after a power cut a job goes on by itself, but only once.
const MAX_TRIES: i64 = 2;
/// How long the server is up before it goes on with a job it was cut off from.
/// Until then somebody can cancel it.
const RETRY_AFTER: Duration = match cfg!(test) {
    true => Duration::from_millis(50),
    false => Duration::from_secs(20),
};
/// How long the contents of a file stay in memory for the next question.
const KEEP: Duration = Duration::from_secs(10 * 60);
/// An upload that nobody started is thrown away after this long.
const STALE_MS: i64 = 30 * 24 * 60 * 60 * 1000;
/// A folder without a job may be an upload that is on its way, right after a start.
const ARRIVING: Duration = Duration::from_secs(60 * 60);

pub(crate) struct Imports {
    /// Something went into `cache`.
    kept: Notify,
    cache: Mutex<Option<Cached>>,
    /// Jobs that are worked on now.
    started: Mutex<BTreeSet<String>>,
}

struct Cached {
    job: String,
    bundle: Arc<ImportBundle>,
    used: Instant,
}

impl Imports {
    pub(crate) fn new() -> Self {
        Self {
            kept: Notify::new(),
            cache: Mutex::new(None),
            started: Mutex::default(),
        }
    }

    fn cache(&self) -> MutexGuard<'_, Option<Cached>> {
        self.cache.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn started(&self) -> MutexGuard<'_, BTreeSet<String>> {
        self.started.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn cached(&self, job: &str) -> Option<Arc<ImportBundle>> {
        let mut cache = self.cache();
        let hit = cache.as_mut().filter(|c| c.job == job)?;
        hit.used = Instant::now();
        Some(Arc::clone(&hit.bundle))
    }

    fn keep(&self, job: &str, bundle: &Arc<ImportBundle>) {
        *self.cache() = Some(Cached {
            job: job.to_owned(),
            bundle: Arc::clone(bundle),
            used: Instant::now(),
        });
        self.kept.notify_one();
    }

    /// Free the contents of a file nobody asks about any more. How long the
    /// ones that stay have left.
    fn let_go(&self) -> Option<Duration> {
        let mut cache = self.cache();
        cache.take_if(|c| c.used.elapsed() >= KEEP);
        cache
            .as_ref()
            .map(|c| KEEP.saturating_sub(c.used.elapsed()))
    }

    fn forget(&self, job: &str) {
        self.cache().take_if(|c| c.job == job);
    }
}

/// Why work on a job ended before its end.
#[derive(Debug)]
enum Stop {
    /// Somebody cancelled it.
    Cancelled,
    /// A sentence for the person who started it.
    Problem(String),
}

impl Stop {
    fn problem(text: impl Into<String>) -> Self {
        Self::Problem(text.into())
    }
}

impl From<DbError> for Stop {
    fn from(err: DbError) -> Self {
        tracing::error!(error = ?err, "import could not be stored");
        Self::problem(
            "The server could not store the next part. Try to go on. If it happens again, its log says why.",
        )
    }
}

impl From<sqlx::Error> for Stop {
    fn from(err: sqlx::Error) -> Self {
        DbError::from(err).into()
    }
}

/// Why one thing could not be stored, for the report. Trouble with the
/// database itself ends the job instead.
fn reason(err: DbError) -> Result<String, Stop> {
    Ok(match err {
        DbError::Validation(ValidationError::Item(problems)) => problems
            .first()
            .map_or_else(String::new, |p| format!("{}: {}", p.field, p.message)),
        DbError::Validation(ValidationError::TooLong("page")) => {
            "It is larger than a page can be. Split it at the old site, or paste it in parts."
                .into()
        }
        DbError::Validation(ValidationError::TreeTooLarge) => {
            "It has more blocks than a page can have.".into()
        }
        DbError::Validation(ValidationError::TreeTooDeep) => {
            "Its blocks are nested more deeply than a page can have them.".into()
        }
        DbError::Validation(e) => format!("It cannot be stored: {e}."),
        DbError::Address(found) => found.message(),
        DbError::Refused { message, .. } => message,
        DbError::ApprovalRequired => "It needs approval before it can go online.".into(),
        DbError::Conflict => "Its address is in use.".into(),
        other => return Err(other.into()),
    })
}

/// A job has time: when the database is busy it asks again, and while nobody
/// can change anything it waits. Everything a job writes begins here.
async fn wait_for_turn(state: &AppState) -> Result<gesso_db::Tx, DbError> {
    loop {
        match switch::turn(state).await {
            Err(DbError::Busy) => tracing::warn!("an import waits for the database"),
            other => return other,
        }
    }
}

/// A transaction for a job that is still in this state.
async fn begin(state: &AppState, job: &str, is: State) -> Result<gesso_db::Tx, Stop> {
    let mut tx = wait_for_turn(state).await?;
    match imports::hold_in(&mut tx, job, is).await? {
        true => Ok(tx),
        false => Err(Stop::Cancelled),
    }
}

fn folder(state: &AppState, job: &str) -> PathBuf {
    state.config.data_dir.join(FOLDER).join(job)
}

async fn has_source(state: &AppState, job: &str) -> bool {
    let source = folder(state, job).join(SOURCE);
    tokio::fs::try_exists(source).await.unwrap_or(false)
}

async fn remove_folder(state: &AppState, job: &str) {
    let path = folder(state, job);
    if let Err(e) = tokio::fs::remove_dir_all(&path).await {
        if e.kind() != std::io::ErrorKind::NotFound {
            tracing::warn!(error = %e, path = %path.display(), "import folder stays");
        }
    }
}

/// Work on imports for as long as the server runs.
pub(crate) async fn run(state: AppState) {
    tokio::join!(
        work(&state, &[State::Reading]),
        work(&state, &[State::Running, State::Undoing]),
        let_go(&state),
    );
}

/// The server stops as it should: what it was doing goes on at the next start,
/// and that is not a retry.
pub(crate) async fn pause(state: &AppState) {
    let started = std::mem::take(&mut *state.imports.started());
    for id in started {
        if let Err(e) = imports::forgive_try(&state.pool, &id).await {
            tracing::warn!(error = %e, "import keeps its count of tries");
        }
    }
}

async fn work(state: &AppState, states: &[State]) {
    let alarm = Alarm::new(&state.pool, &["import_jobs"]);
    loop {
        state.switch.writable().await;
        match step(state, states).await {
            Ok(true) => {}
            Ok(false) => alarm.wait(None).await,
            Err(e) => {
                tracing::error!(error = ?e, "imports cannot be read");
                tokio::time::sleep(Duration::from_secs(10)).await;
            }
        }
    }
}

/// Do all the work that waits, as the loops of the server would.
#[cfg(test)]
pub(crate) async fn finish_all(state: &AppState) {
    let states = [State::Reading, State::Running, State::Undoing];
    while step(state, &states).await.unwrap() {}
}

/// Work on the job that waits longest in one of these states until it ends or
/// stops. One that ended with the server last time has to wait first. False when there is none.
async fn step(state: &AppState, states: &[State]) -> Result<bool, DbError> {
    let Some(job) = imports::next(&state.pool, states).await? else {
        return Ok(false);
    };
    work_on(state, job, states).await?;
    Ok(true)
}

async fn work_on(state: &AppState, mut job: Job, states: &[State]) -> Result<(), DbError> {
    if job.tries > 0 {
        tracing::warn!(job = %job.id, "this import was cut off when the server stopped");
        tokio::time::sleep(RETRY_AFTER).await;
        match imports::get(&state.pool, &job.id).await? {
            Some(now) if states.contains(&now.state) => job = now,
            _ => return Ok(()),
        }
    }
    let (id, from) = (job.id.clone(), job.state);
    let tries = imports::add_try(&state.pool, &id).await?;
    state.imports.started().insert(id.clone());
    let result = if tries > MAX_TRIES {
        Err(Stop::problem(format!(
            "The server stopped {MAX_TRIES} times while it worked on this. The file may be damaged, or too large for the memory of the server."
        )))
    } else {
        let state = state.clone();
        // In a task of its own, so that a bug in it ends the job and not the
        // server.
        let task = tokio::spawn(async move {
            match from {
                State::Reading => read(&state, &job).await,
                State::Undoing => undo::run(&state, &job).await,
                _ => run::run(&state, job).await,
            }
        });
        task.await.unwrap_or_else(|e| {
            tracing::error!(error = %e, "import stopped");
            Err(Stop::problem(
                "Something in this file made the import stop.",
            ))
        })
    };
    state.imports.started().remove(&id);
    if let Err(Stop::Problem(problem)) = result {
        tracing::warn!(job = %id, problem, "import failed");
        let mut tx = wait_for_turn(state).await?;
        imports::go(&mut tx, &id, &[from], State::Failed, Some(&problem)).await?;
        tx.commit().await?;
        if from == State::Reading {
            remove_folder(state, &id).await;
        }
        state.imports.forget(&id);
    }
    Ok(())
}

/// Free the memory of a file nobody asks about any more, and the disk of
/// exports that waited too long.
async fn let_go(state: &AppState) {
    let memory = async {
        loop {
            state.imports.kept.notified().await;
            while let Some(left) = state.imports.let_go() {
                tokio::time::sleep(left).await;
            }
        }
    };
    let disk = async {
        loop {
            state.switch.writable().await;
            if let Err(e) = tidy(state).await {
                tracing::error!(error = ?e, "old imports could not be removed");
            }
            tokio::time::sleep(Duration::from_secs(24 * 60 * 60)).await;
        }
    };
    tokio::join!(memory, disk);
}

/// Remove uploads nobody started, folders without a job, and exports that were
/// kept in case something can still come out of them.
async fn tidy(state: &AppState) -> Result<(), DbError> {
    let before = gesso_db::now_ms() - STALE_MS;
    for id in imports::done_before(&state.pool, before).await? {
        remove_folder(state, &id).await;
    }
    let stale = imports::stale(&state.pool, before).await?;
    if !stale.is_empty() {
        let mut tx = wait_for_turn(state).await?;
        for id in &stale {
            imports::delete_in(&mut tx, id).await?;
        }
        tx.commit().await?;
        for id in &stale {
            remove_folder(state, id).await;
        }
    }
    let known = imports::ids(&state.pool).await?;
    let Ok(mut entries) = tokio::fs::read_dir(state.config.data_dir.join(FOLDER)).await else {
        return Ok(());
    };
    while let Ok(Some(entry)) = entries.next_entry().await {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let made = entry.metadata().await.and_then(|folder| folder.modified());
        let age = made.map(|made| made.elapsed().unwrap_or_default());
        let arriving = age.is_ok_and(|age| age < ARRIVING);
        if !arriving && !known.iter().any(|id| *id == name) {
            remove_folder(state, &name).await;
        }
    }
    Ok(())
}

/// Read the file and work out who its writers are. The plan itself is made
/// when somebody looks at it, from the site as it is then.
async fn read(state: &AppState, job: &Job) -> Result<(), Stop> {
    let path = folder(state, &job.id).join(SOURCE);
    if job.is_feed && !path.exists() {
        state.switch.writable().await;
        feed::fetch(state, job).await?;
    }
    let bundle = bundle(state, job).await?;
    let members = imports::members(&state.pool).await?;
    let mut conn = state.pool.acquire().await?;
    let front = gesso_db::pages::front_in(&mut conn, &job.site_id).await?;
    let look = crate::appearance::load_in(&mut conn, &job.site_id).await?;
    drop(conn);
    let choices = Choices {
        people: site::same_people(&bundle, &members),
        // A start page nobody has published yet is most likely the first
        // draft of a new site.
        start_page: matches!(front, Some((_, false))),
        menu: look.has_no_frame(),
        look: look.has_no_frame() && !bundle.theme.is_empty(),
        ..Choices::default()
    };
    let mut tx = wait_for_turn(state).await?;
    if !imports::go(&mut tx, &job.id, &[State::Reading], State::Review, None).await? {
        return Err(Stop::Cancelled);
    }
    imports::set_format(&mut tx, &job.id, bundle.format.label()).await?;
    imports::set_choices(&mut tx, &job.id, &to_json(&choices)?).await?;
    if let Some(url) = &bundle.site.url {
        imports::set_site_url(&mut tx, &job.id, url).await?;
    }
    tx.commit().await?;
    Ok(())
}

fn to_json(value: &impl serde::Serialize) -> Result<String, DbError> {
    Ok(serde_json::to_string(value)?)
}

/// What the file of a job holds. Read once and kept for a while.
async fn bundle(state: &AppState, job: &Job) -> Result<Arc<ImportBundle>, Stop> {
    if let Some(bundle) = state.imports.cached(&job.id) {
        return Ok(bundle);
    }
    let (state, id) = (state.clone(), job.id.clone());
    let path = folder(&state, &id).join(SOURCE);
    let name = match job.is_feed {
        true => "feed.xml".to_owned(),
        false => job.source.clone(),
    };
    let mut options = ParseOptions {
        site_url: job.site_url.clone(),
        ..ParseOptions::default()
    };
    options.limits.max_fields = MAX_FIELDS;
    // A task, so that the work is not lost when a request gives up waiting.
    let task = tokio::spawn(async move {
        let _slot = state.import_slots.acquire().await;
        if let Some(bundle) = state.imports.cached(&id) {
            return Ok(bundle);
        }
        let parsed = tokio::task::spawn_blocking(move || parse(&path, &name, &options)).await;
        let bundle =
            parsed.map_err(|_| Stop::problem("Something in this file made the import stop."))??;
        let bundle = Arc::new(bundle);
        state.imports.keep(&id, &bundle);
        Ok(bundle)
    });
    task.await
        .map_err(|_| Stop::problem("The file could not be read."))?
}

fn parse(path: &Path, name: &str, options: &ParseOptions) -> Result<ImportBundle, Stop> {
    let file = std::fs::File::open(path).map_err(|e| {
        tracing::warn!(error = %e, "import file cannot be opened");
        Stop::problem(NO_SOURCE)
    })?;
    let input = std::io::BufReader::with_capacity(256 * 1024, file);
    migrate::parse(name, input, options).map_err(|e| Stop::problem(e.to_string()))
}

/// The import as the person wants it, with every exception answered.
async fn settled(bundle: Arc<ImportBundle>, choices: &Choices) -> Result<Arc<ImportBundle>, Stop> {
    if bundle.decisions.is_empty() || choices.decisions.is_empty() {
        return Ok(bundle);
    }
    let answers = choices.decisions.clone();
    tokio::task::spawn_blocking(move || match bundle.answered(&answers) {
        Some(own) => Arc::new(own),
        None => bundle,
    })
    .await
    .map_err(|_| Stop::problem("Something in this file made the plan stop."))
}

/// The plan for a site as `snapshot` describes it. Takes a while for a large
/// export, so it is made on a thread of its own.
async fn plan(
    bundle: &Arc<ImportBundle>,
    snapshot: migrate::SiteSnapshot,
    choices: Choices,
) -> Result<ImportPlan, Stop> {
    let bundle = Arc::clone(bundle);
    tokio::task::spawn_blocking(move || migrate::plan_with(&bundle, &snapshot, &choices))
        .await
        .map_err(|e| {
            tracing::error!(error = %e, "import plan stopped");
            Stop::problem("Something in this file made the plan stop.")
        })
}

/// What the person behind a job may do now, not when it began.
struct Rights {
    publish: bool,
    /// Publishing needs somebody else's approval here.
    approval: bool,
    /// Menu, header, footer and colours.
    look: bool,
    /// Taking an import back.
    delete: bool,
    pages: Right<'static>,
}

impl Rights {
    fn of(access: gesso_core::roles::Access, approval: bool) -> Self {
        Self {
            publish: access.can(Permission::Publish),
            approval,
            look: access.can(Permission::ManageAppearance) && !approval,
            delete: access.can(Permission::Delete),
            pages: Right::of(access),
        }
    }
}

/// What whoever works on this may do now. Asked in the transaction it is for.
async fn rights(conn: &mut sqlx::SqliteConnection, job: &Job) -> Result<Rights, Stop> {
    let user = match &job.user_id {
        Some(id) if !gesso_db::support::is_over(&mut *conn, id, gesso_db::now_ms()).await? => {
            gesso_db::users::get(&mut *conn, id).await?
        }
        _ => None,
    };
    let access = user
        .map(|u| u.access())
        .filter(|a| a.can(Permission::Edit) && a.can(Permission::ManageSchema));
    let Some(access) = access else {
        return Err(Stop::problem(
            "The person who works on this import may no longer change content types and content.",
        ));
    };
    let approval = gesso_db::approvals::required(conn, &job.site_id).await?;
    Ok(Rights::of(access, approval))
}

/// `5 January 2027, 08:00 Lisbon time`
fn day_and_time(ms: i64, zone: &Zone) -> String {
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let seconds = ms.div_euclid(1000);
    let local = seconds + zone.offset(seconds);
    let (year, month, day) = civil_from_days(local.div_euclid(86_400));
    let month = MONTHS[(month as usize + 11) % 12];
    let minutes = local.rem_euclid(86_400) / 60;
    let (hour, minute) = (minutes / 60, minutes % 60);
    format!(
        "{day} {month} {year}, {hour:02}:{minute:02} {}",
        zone.label()
    )
}

/// At most `max` bytes of a text, without cutting a character in half.
pub(in crate::import) fn clip(text: &str, max: usize) -> &str {
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].trim_end()
}
