//! `gesso --demo`: a site for anybody to try, that nobody can break for long.
//!
//! - Everybody gets an account of their own on the same site.
//! - An hour after the first visitor came, the site is replaced by a new one.
//!   A demo that nobody uses has nothing to reset and wakes for nothing.
//! - The process opens no connection to another computer ([`crate::outbound`]).
//! - What people make is shown to people who came through `/demo`, never to
//!   somebody who only follows a link. A public form for web pages would
//!   otherwise soon hold pages that pretend to be a bank.
//! - Files are small, and all requests of an hour together have a limit.
//!
//! It lives in `{data_dir}/demo` and never reads the site in `{data_dir}`.

mod front;
mod stage;
#[cfg(test)]
mod tests;
mod words;

use crate::config::Config;
use crate::startup::{self, Problem};
use stage::Stage;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::Duration;

/// How long a site lasts once somebody has come.
const LASTS_MS: i64 = 60 * 60 * 1000;
/// Before a site is made again that could not be made.
const RETRY_MS: i64 = 60 * 1000;
/// For requests that began on the old site.
const DRAIN: Duration = Duration::from_secs(10);

/// The demo and the site it shows at the moment.
struct Demo {
    config: Config,
    root: PathBuf,
    lasts_ms: i64,
    now: RwLock<Arc<Stage>>,
    /// One reset at a time.
    turn: tokio::sync::Mutex<()>,
}

impl Demo {
    async fn open(config: Config, root: PathBuf, lasts_ms: i64) -> Result<Arc<Self>, Problem> {
        sweep(&root, None);
        let stage = Stage::open(&config, &root).await?;
        Ok(Arc::new(Self {
            config,
            root,
            lasts_ms,
            now: RwLock::new(Arc::new(stage)),
            turn: tokio::sync::Mutex::new(()),
        }))
    }

    /// The site of this moment. The timer replaces it when its time is up. A
    /// computer that slept through that does it here.
    async fn stage(self: &Arc<Self>) -> Arc<Stage> {
        let stage = self.shown();
        if !stage.is_over(gesso_db::now_ms()) {
            return stage;
        }
        self.start_over(&stage).await;
        self.shown()
    }

    fn shown(&self) -> Arc<Stage> {
        self.now
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    /// Sign a visitor in. The first one starts the hour.
    async fn enter(self: &Arc<Self>, stage: &Arc<Stage>) -> Result<String, gesso_db::DbError> {
        if stage.begin(gesso_db::now_ms() + self.lasts_ms) {
            self.wait_for_the_end(stage);
        }
        stage.sign_in().await
    }

    fn wait_for_the_end(self: &Arc<Self>, stage: &Arc<Stage>) {
        let (demo, stage) = (self.clone(), Arc::downgrade(stage));
        tokio::spawn(async move {
            loop {
                let Some(left) = stage.upgrade().map(|s| s.ms_left(gesso_db::now_ms())) else {
                    return;
                };
                if left > 0 {
                    tokio::time::sleep(Duration::from_millis(left.unsigned_abs())).await;
                    continue;
                }
                let Some(stage) = stage.upgrade() else { return };
                demo.start_over(&stage).await;
                if !Arc::ptr_eq(&stage, &demo.shown()) {
                    return;
                }
            }
        });
    }

    /// Put a new site in the place of `old`. The new one is ready before the
    /// old one goes, so nobody finds a closed door.
    async fn start_over(self: &Arc<Self>, old: &Arc<Stage>) {
        let _turn = self.turn.lock().await;
        if !Arc::ptr_eq(old, &self.shown()) || !old.is_over(gesso_db::now_ms()) {
            return;
        }
        let new = match Stage::open(&self.config, &self.root).await {
            Ok(stage) => Arc::new(stage),
            Err(e) => {
                tracing::error!("the demo could not start over: {e}");
                old.extend(gesso_db::now_ms() + RETRY_MS);
                return;
            }
        };
        tracing::info!(guests = old.guests(), "the demo started over");
        let kept = new.dir.clone();
        *self
            .now
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = new;
        let (old, root) = (old.clone(), self.root.clone());
        tokio::spawn(async move {
            tokio::time::sleep(DRAIN).await;
            old.close().await;
            drop(old);
            sweep(&root, Some(&kept));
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
    let demo = Demo::open(config, root, LASTS_MS).await?;
    tracing::info!(
        "this is a demo: open {}{}",
        demo.config.origin.trim_end_matches('/'),
        words::PATH
    );
    let (up, _) = tokio::sync::oneshot::channel();
    let result = crate::http::serve(listener, front::router(demo.clone()), up).await;
    demo.shown().close().await;
    sweep(&demo.root, None);
    result
}
