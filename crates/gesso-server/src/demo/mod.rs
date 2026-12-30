//! `gesso --demo`: a site for anybody to try.
//!
//! - Whoever opens `/demo` gets a copy of the flower shop for themselves
//!   ([`stage`]). Nobody else sees it, so nobody reads what a stranger wrote,
//!   and nobody can show a page that pretends to be a bank on our address.
//! - A copy is thrown away after an hour, and earlier when nobody uses it. A
//!   demo without visitors does nothing at all.
//! - The process opens no connection to another computer ([`crate::outbound`]),
//!   and what would tell somebody else something is switched off ([`rules`]).
//! - Copies, memory, disk and what one address may use have a limit
//!   ([`guests`]).
//!
//! It lives in `{data_dir}/demo` and never reads the site in `{data_dir}`.

mod front;
mod guests;
mod rules;
mod stage;
#[cfg(test)]
mod tests;
mod words;

#[cfg(test)]
pub(crate) use rules::{changing, tests::addresses};
pub(crate) use rules::{check, Kind};
pub(crate) use stage::{furnish_with, Seed};
pub(crate) use words::{NO_UPLOADS, PICTURES_ONLY};

use crate::auth;
use crate::config::Config;
use crate::host::leave::Leaving;
use crate::http::RateLimiter;
use crate::media::Media;
use crate::startup::{self, Problem};
use guests::{Full, Guests, Limits, Pass};
use stage::{Mold, Stage};
use std::fs;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Semaphore;

/// How long a copy lasts.
const LASTS_MS: i64 = 60 * 60 * 1000;
/// For a request that still works on a copy that goes.
const DRAIN: Duration = Duration::from_secs(5);
/// Copies that are made at the same moment. More would only make each slower.
const MAKING: usize = 2;

const MIB: u64 = 1024 * 1024;
/// The largest the published site of a copy may be.
pub(crate) const MAX_PUBLIC: u64 = 32 * MIB;
/// What the disk always keeps free.
const FREE: u64 = 256 * MIB;

/// The demo and all copies that people have at the moment.
struct Demo {
    config: Config,
    root: PathBuf,
    limits: Limits,
    mold: Mold,
    guests: Guests<Stage>,
    /// The turns of all copies to work on pictures.
    media: Media,
    /// How much memory the process holds.
    held: fn() -> Option<u64>,
    making: Semaphore,
    /// Requests of all copies that are worked on at the same time.
    work: Arc<Semaphore>,
    /// Large texts that are in memory at the same time.
    large: Arc<Semaphore>,
    /// Whether something waits for the next copy to end.
    tended: AtomicBool,
    /// For the button on the first page.
    door: RateLimiter,
    /// For everything else.
    all: RateLimiter,
}

/// Why somebody got no copy.
enum Shut {
    Full(Full),
    Failed,
}

impl Demo {
    async fn open(
        config: Config,
        root: PathBuf,
        limits: Limits,
        held: fn() -> Option<u64>,
    ) -> Result<Arc<Self>, Problem> {
        sweep(&root);
        let mold = Mold::make(&config, &root).await?;
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
        Ok(Arc::new(Self {
            guests: Guests::new(limits),
            media: stage::shared_media(&config, &root),
            config,
            root,
            limits,
            mold,
            held,
            making: Semaphore::new(MAKING),
            work: Arc::new(Semaphore::new((cores * 4).clamp(4, 16))),
            large: Arc::new(Semaphore::new(8)),
            tended: AtomicBool::new(false),
            door: RateLimiter::new(10, 1),
            all: RateLimiter::new(1500, 150),
        }))
    }

    /// Give a visitor a copy. Returns the cookie for it.
    async fn enter(self: &Arc<Self>, ip: IpAddr) -> Result<String, Shut> {
        // In a task of its own: somebody who hangs up leaves nothing half done.
        let demo = self.clone();
        let made = tokio::spawn(async move { demo.make(ip).await }).await;
        made.unwrap_or(Err(Shut::Failed))
    }

    async fn make(self: Arc<Self>, ip: IpAddr) -> Result<String, Shut> {
        let failed = |e: &dyn std::fmt::Display| {
            tracing::error!("could not make a copy of the demo: {e}");
            Shut::Failed
        };
        // Also before the question whether there is room: a hundred people who
        // come at once would all hear yes before the first copy takes any.
        let _turn = self.making.acquire().await;
        let (cookie, pass) = auth::demo_ticket(LASTS_MS).map_err(|e| failed(&e))?;
        let now = gesso_db::now_ms();
        self.end_what_is_over(now).await;
        let until = now + LASTS_MS;
        let gone = self
            .guests
            .admit(pass, ip, now, until, self.is_tight())
            .map_err(Shut::Full)?;
        if let Some(gone) = gone {
            gone.throw_away().await;
        }
        self.tend();
        let (mold, limits) = (&self.mold, self.limits);
        let copy = Stage::open(mold, &self.config, &self.media, limits, (&pass, until));
        match copy.await {
            Ok(copy) => {
                let copy = Arc::new(copy);
                if self.guests.settle_in(&pass, copy.clone()) {
                    return Ok(cookie);
                }
                copy.throw_away().await;
                Err(Shut::Failed)
            }
            Err(e) => {
                self.guests.leave(&pass);
                Err(failed(&e))
            }
        }
    }

    /// Whether there is no memory or disk for another copy.
    fn is_tight(&self) -> bool {
        // Memory that was freed is not always given back, so some copies are
        // let in whatever the system says.
        let memory = self.limits.memory.is_some_and(|most| {
            let sure = usize::try_from(most / stage::MEMORY).unwrap_or(usize::MAX);
            self.guests.count() >= sure.min(self.limits.copies)
                && (self.held)().is_some_and(|held| held > most)
        });
        let disk = crate::host::health::disk(&self.root);
        memory || self.on_disk() >= self.limits.disk || disk.is_some_and(|(free, _)| free < FREE)
    }

    /// Bytes of all copies together.
    fn on_disk(&self) -> u64 {
        let copies = self.guests.everybody();
        copies.iter().map(|copy| copy.on_disk()).sum()
    }

    /// Somebody is done with their copy.
    async fn leave(&self, pass: &Pass) {
        if let Some(copy) = self.guests.leave(pass) {
            copy.throw_away().await;
        }
    }

    async fn end_what_is_over(&self, now: i64) {
        for copy in self.guests.over(now) {
            copy.throw_away().await;
        }
    }

    /// See to it that copies end on time. Runs only while there are some, and
    /// sleeps until the first of them is due. One that comes later is not due
    /// earlier.
    fn tend(self: &Arc<Self>) {
        if self.tended.swap(true, Ordering::SeqCst) {
            return;
        }
        let demo = self.clone();
        tokio::spawn(async move {
            loop {
                let Some(next) = demo.guests.next_end() else {
                    demo.tended.store(false, Ordering::SeqCst);
                    // Somebody may have come between these two lines.
                    if demo.guests.next_end().is_none() || demo.tended.swap(true, Ordering::SeqCst)
                    {
                        return;
                    }
                    continue;
                };
                let left = next.saturating_sub(gesso_db::now_ms()).max(0);
                tokio::time::sleep(Duration::from_millis(left.unsigned_abs())).await;
                demo.end_what_is_over(gesso_db::now_ms()).await;
            }
        });
    }
}

/// Remove the copies of earlier starts.
fn sweep(root: &Path) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for path in entries.filter_map(|e| Some(e.ok()?.path())) {
        let ours = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(stage::is_stage);
        if ours {
            if let Err(e) = fs::remove_dir_all(&path) {
                tracing::warn!(dir = %path.display(), "an old demo site stays behind for now: {e}");
            }
        }
    }
}

/// Settings that would point the demo at somebody's real data.
fn conflict(config: &Config) -> Option<&'static str> {
    if config
        .database_url
        .as_deref()
        .is_some_and(|u| !u.is_empty())
    {
        return Some(
            "--demo makes a database of its own. Leave out --database-url (GESSO_DATABASE_URL)",
        );
    }
    if config.public_dir.is_some() {
        return Some(
            "--demo makes a public folder of its own. Leave out --public-dir (GESSO_PUBLIC_DIR)",
        );
    }
    None
}

pub(crate) async fn serve(config: Config) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(problem) = conflict(&config) {
        return Err(problem.into());
    }
    crate::outbound::shut();
    let root = config.data_dir.join("demo");
    let mut own = config.clone();
    own.data_dir.clone_from(&root);
    let _lock = startup::claim_data_dir(&own)?;
    let listener = crate::http::listen(config.addr).await?;
    let limits = Limits::default();
    let files = crate::room::files();
    if files.is_some_and(|files| files < stage::files_for(limits.copies)) {
        tracing::warn!(
            "this process may have {} files open. {} copies of the demo can need {}: raise the limit (ulimit -n)",
            files.unwrap_or_default(),
            limits.copies,
            stage::files_for(limits.copies)
        );
    }
    let demo = Demo::open(config, root, limits, crate::room::held).await?;
    tracing::info!(
        copies = limits.copies,
        memory_mib = limits.memory.map(|bytes| bytes / MIB),
        "this is a demo: open {}{}",
        demo.config.origin.trim_end_matches('/'),
        words::PATH
    );
    let (up, _) = tokio::sync::oneshot::channel();
    let result = crate::http::serve(
        &listener,
        front::router(demo.clone()),
        &std::sync::Arc::new(Leaving::default()),
        up,
    )
    .await;
    for copy in demo.guests.everybody() {
        copy.throw_away().await;
    }
    sweep(&demo.root);
    result
}
