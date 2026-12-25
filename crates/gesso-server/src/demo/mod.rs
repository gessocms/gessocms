//! `gesso --demo`: a site for anybody to try, that nobody can break for long.
//!
//! - Everybody gets an account of their own on the same site.
//! - An hour after the first visitor came, the site is replaced by a new one.
//!   A demo that nobody uses has nothing to reset and wakes for nothing.
//! - The process opens no connection to another computer ([`crate::outbound`]).
//! - What people make is shown to people who came through `/demo`, never to
//!   somebody who only follows a link. A public form for web pages would
//!   otherwise soon hold pages that pretend to be a bank.
//! - Files are small. What an hour may bring and store has a limit, for one
//!   guest, one address and all together ([`guests`]). A full site starts over
//!   early.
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

use crate::config::Config;
use crate::host::leave::Leaving;
use crate::http::RateLimiter;
use crate::startup::{self, Problem};
use guests::Limits;
use stage::{Shut, Stage};
use std::fs;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;
use tokio::sync::Notify;

/// How long a site lasts once somebody has come.
const LASTS_MS: i64 = 60 * 60 * 1000;
/// Before a site is made again that could not be made.
const RETRY_MS: i64 = 60 * 1000;
/// How soon a full site starts over.
const HURRY_MS: i64 = 5 * 60 * 1000;
/// For requests that began on the old site.
const DRAIN: Duration = Duration::from_secs(10);

const MIB: u64 = 1024 * 1024;
/// The largest a published demo site may be.
pub(crate) const MAX_PUBLIC: u64 = 128 * MIB;
/// What the files of one import may take.
pub(crate) const MAX_IMPORT: u64 = 16 * MIB;

/// The demo and the site it shows at the moment.
struct Demo {
    config: Config,
    root: PathBuf,
    lasts_ms: i64,
    limits: Limits,
    /// `None` while no site can be made, for example on a full disk.
    now: RwLock<Option<Arc<Stage>>>,
    /// Before then nobody tries again to make a site.
    retry_at: AtomicI64,
    /// One reset at a time.
    turn: tokio::sync::Mutex<()>,
    /// Told when a site ends earlier than planned.
    sooner: Notify,
    /// For the button on the first page.
    door: RateLimiter,
    /// How many of the next sites cannot be made.
    #[cfg(test)]
    broken: std::sync::atomic::AtomicUsize,
}

impl Demo {
    async fn open(
        config: Config,
        root: PathBuf,
        lasts_ms: i64,
        limits: Limits,
    ) -> Result<Arc<Self>, Problem> {
        sweep(&root, None);
        let demo = Self {
            config,
            root,
            lasts_ms,
            limits,
            now: RwLock::default(),
            retry_at: AtomicI64::new(0),
            turn: tokio::sync::Mutex::new(()),
            sooner: Notify::new(),
            door: RateLimiter::new(10, 1),
            #[cfg(test)]
            broken: Default::default(),
        };
        let stage = demo.make().await?;
        demo.show(Some(stage));
        Ok(Arc::new(demo))
    }

    async fn make(&self) -> Result<Arc<Stage>, Problem> {
        #[cfg(test)]
        {
            use std::sync::atomic::Ordering::SeqCst;
            let one_less = |n: usize| n.checked_sub(1);
            if self.broken.try_update(SeqCst, SeqCst, one_less).is_ok() {
                return Err(Problem::new("broken for a test"));
            }
        }
        let stage = Stage::open(&self.config, &self.root, self.limits).await?;
        Ok(Arc::new(stage))
    }

    /// The site of this moment. The timer replaces it when its time is up. A
    /// computer that slept through that does it here, and so does a demo that
    /// has no site.
    async fn stage(self: &Arc<Self>) -> Option<Arc<Stage>> {
        let stage = self.shown();
        let now = gesso_db::now_ms();
        let wanting = match &stage {
            Some(stage) => stage.is_over(now),
            None => now >= self.retry_at.load(Ordering::Relaxed),
        };
        if !wanting {
            return stage;
        }
        self.start_over(stage.as_ref()).await;
        self.shown()
    }

    fn shown(&self) -> Option<Arc<Stage>> {
        self.now
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    fn show(&self, stage: Option<Arc<Stage>>) {
        *self
            .now
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = stage;
    }

    /// Sign a visitor in. The first one starts the hour.
    async fn enter(self: &Arc<Self>, stage: &Arc<Stage>, ip: IpAddr) -> Result<String, Shut> {
        if stage.begin(gesso_db::now_ms() + self.lasts_ms) {
            self.wait_for_the_end(stage);
        }
        stage.sign_in(ip).await
    }

    fn wait_for_the_end(self: &Arc<Self>, stage: &Arc<Stage>) {
        let (demo, stage) = (self.clone(), Arc::downgrade(stage));
        tokio::spawn(async move {
            loop {
                let sooner = demo.sooner.notified();
                let Some(left) = stage.upgrade().map(|s| s.ms_left(gesso_db::now_ms())) else {
                    return;
                };
                if left > 0 {
                    let left = Duration::from_millis(left.unsigned_abs());
                    tokio::select! {
                        () = tokio::time::sleep(left) => {}
                        () = sooner => {}
                    }
                    continue;
                }
                if let Some(stage) = stage.upgrade() {
                    demo.start_over(Some(&stage)).await;
                }
                return;
            }
        });
    }

    /// A site that has no room left helps nobody, so it does not last out the
    /// hour. People still get some minutes to look at what they made.
    fn hurry(&self, stage: &Stage) {
        if stage.end_by(gesso_db::now_ms() + HURRY_MS) {
            self.sooner.notify_waiters();
            tracing::warn!("the demo site is full and starts over early");
        }
    }

    /// Put a new site in the place of `old`. The new one is ready before the
    /// old one goes, so nobody finds a closed door. If it cannot be made, the
    /// old one goes all the same: its time is over, and it may be what fills
    /// the disk.
    async fn start_over(self: &Arc<Self>, old: Option<&Arc<Stage>>) {
        let _turn = self.turn.lock().await;
        let now = gesso_db::now_ms();
        let due = match (old, &self.shown()) {
            (Some(old), Some(shown)) => Arc::ptr_eq(old, shown) && old.is_over(now),
            (None, None) => now >= self.retry_at.load(Ordering::Relaxed),
            _ => false,
        };
        if !due {
            return;
        }
        let mut made = self.make().await;
        if let Err(e) = &made {
            tracing::error!("the demo could not start over: {e}");
            self.show(None);
            if let Some(old) = old {
                old.close().await;
            }
            sweep(&self.root, None);
            if old.is_some() {
                made = self.make().await;
            }
        } else if let Some(old) = old {
            self.let_go(old.clone());
        }
        match made {
            Ok(new) => {
                let guests = old.map_or(0, |old| old.guests.count());
                tracing::info!(guests, "the demo started over");
                self.show(Some(new));
            }
            Err(e) => {
                tracing::error!("the demo has no site for now: {e}");
                sweep(&self.root, None);
                self.retry_at
                    .store(gesso_db::now_ms() + RETRY_MS, Ordering::Relaxed);
            }
        }
    }

    /// Remove a site that is not shown any more.
    fn let_go(self: &Arc<Self>, old: Arc<Stage>) {
        let demo = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(DRAIN).await;
            old.close().await;
            drop(old);
            // Nobody makes a new one while this looks which ones are old.
            let _turn = demo.turn.lock().await;
            let shown = demo.shown();
            sweep(&demo.root, shown.as_ref().map(|stage| stage.dir.as_path()));
        });
    }
}

/// Remove the sites of earlier hours and earlier starts.
fn sweep(root: &Path, keep: Option<&Path>) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for path in entries.filter_map(|e| Some(e.ok()?.path())) {
        let ours = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(stage::is_stage);
        if ours && Some(path.as_path()) != keep {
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
    let demo = Demo::open(config, root, LASTS_MS, Limits::default()).await?;
    tracing::info!(
        "this is a demo: open {}{}",
        demo.config.origin.trim_end_matches('/'),
        words::PATH
    );
    let (up, _) = tokio::sync::oneshot::channel();
    let result = crate::http::serve(
        &listener,
        front::router(demo.clone()),
        &Leaving::default(),
        up,
    )
    .await;
    if let Some(stage) = demo.shown() {
        stage.close().await;
    }
    sweep(&demo.root, None);
    result
}
