//! One hour of the demo: a data folder, a site in it, and its visitors.

use super::guests::{Full, Guests, Left, Limits, Pass};
use super::rules;
use crate::auth;
use crate::config::Config;
use crate::datadir::DataLock;
use crate::http::{self, AppState};
use crate::media::decode_cost;
use crate::startup::{self, Problem};
use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use axum::{middleware, Router};
use gesso_db::DbError;
use serde_json::{json, Value};
use std::fs;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tokio::task::AbortHandle;
use tower::ServiceExt;

const PREFIX: &str = "site-";
const STARTER: &str = "blog";
const SITE_NAME: &str = "Gesso demo";

/// Room in the database that guests cannot use up: people still have to be
/// signed in, and pages to be published.
const RESERVE: u64 = 4 * 1024 * 1024;
/// The size of the folder is looked up again when somebody changes something
/// after guests brought this much, or after this time. Imports go on by
/// themselves.
const MEASURE_EVERY: u64 = 1024 * 1024;
const MEASURE_AGAIN: Duration = Duration::from_secs(60);

pub(super) struct Stage {
    pub(super) state: AppState,
    pub(super) router: Router,
    pub(super) dir: PathBuf,
    owner: String,
    /// When it is replaced. 0 until somebody comes.
    ends_at: AtomicI64,
    pub(super) guests: Guests,
    limits: Limits,
    /// Guests so far, for their names.
    names: AtomicUsize,
    /// Size of the database after the last change.
    database: Mutex<u64>,
    folder: Mutex<Option<Measured>>,
    background: Mutex<Option<AbortHandle>>,
    _lock: DataLock,
}

/// The size of the folder at some moment.
#[derive(Clone, Copy)]
struct Measured {
    at: Instant,
    /// What guests had used until then.
    used: u64,
    bytes: u64,
}

/// Why somebody did not get in.
#[derive(Debug)]
pub(super) enum Shut {
    Full(Full),
    Failed(DbError),
}

impl From<DbError> for Shut {
    fn from(e: DbError) -> Self {
        Self::Failed(e)
    }
}

pub(super) fn is_stage(name: &str) -> bool {
    name.strip_prefix(PREFIX)
        .is_some_and(|id| gesso_core::content::validate_id(id).is_ok())
}

/// Bytes of all files below `dir`. One that has several names counts once.
fn size_of(dir: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    let sizes = entries.flatten().map(|entry| match entry.file_type() {
        Ok(kind) if kind.is_dir() => size_of(&entry.path()),
        Ok(kind) if kind.is_file() => entry.metadata().map_or(0, |meta| share_of(&meta)),
        _ => 0,
    });
    sizes.sum()
}

#[cfg(unix)]
fn share_of(meta: &fs::Metadata) -> u64 {
    use std::os::unix::fs::MetadataExt;
    meta.len() / meta.nlink().max(1)
}

#[cfg(not(unix))]
fn share_of(meta: &fs::Metadata) -> u64 {
    meta.len()
}

/// The operator's settings, with a folder of its own and smaller limits.
fn limited(base: &Config, dir: &Path) -> Config {
    const MIB: usize = 1024 * 1024;
    let mut config = base.clone();
    config.data_dir = dir.to_owned();
    config.database_url = None;
    config.public_dir = None;
    config.media_max_bytes = config.media_max_bytes.min(5 * MIB);
    config.media_max_document_bytes = config.media_max_document_bytes.min(2 * MIB);
    config.media_max_av_bytes = config.media_max_av_bytes.min(2 * MIB);
    // The photos of phones have 4032 x 3024.
    config.media_max_pixels = config.media_max_pixels.min(12_500_000);
    config.media_max_uploads = config.media_max_uploads.min(2);
    // Room for one of the largest, so that they are read one after the other.
    let one = decode_cost(config.media_max_pixels, config.media_max_bytes as u64);
    config.media_memory_mib = Some(config.media_memory_mib.map_or(one, |mib| mib.min(one)));
    config
}

impl Stage {
    pub(super) async fn open(base: &Config, root: &Path, limits: Limits) -> Result<Self, Problem> {
        let dir = root.join(format!("{PREFIX}{}", gesso_core::content::new_id()));
        let mut config = limited(base, &dir);
        // A key that is written nowhere and ends with the site.
        config.secret = Some(auth::demo_key().map_err(|e| Problem::new(e.to_string()))?);
        let lock = startup::claim_data_dir(&config)?;
        let keys = crate::secretbox::load(&config).map_err(|e| {
            Problem::new(format!("no key for the demo site: {}", startup::plain(&e)))
        })?;
        let pool = startup::open_database(&config).await?;
        gesso_db::open::limit(&pool, limits.database)
            .await
            .map_err(|e| Problem::new(format!("could not limit the demo database: {e}")))?;
        config.secret = Some(keys.current);
        let state = AppState::new(&config, pool);
        let router = http::app_with_state(state.clone());
        let owner = furnish(&state, &router)
            .await
            .map_err(|e| Problem::new(format!("could not make the demo site: {e}")))?;
        // Only now: the site was made with requests that visitors may not send.
        let router = router
            .layer(middleware::from_fn(rules::check))
            .layer(middleware::from_fn(http::security_headers));
        Ok(Self {
            state,
            router,
            dir,
            owner,
            ends_at: AtomicI64::new(0),
            guests: Guests::new(limits),
            limits,
            names: AtomicUsize::new(0),
            database: Mutex::default(),
            folder: Mutex::default(),
            background: Mutex::default(),
            _lock: lock,
        })
    }

    /// Start the hour and the work beside the server (dates to publish on,
    /// imports). `false` when it has begun already.
    pub(super) fn begin(&self, ends_at: i64) -> bool {
        let first = self
            .ends_at
            .compare_exchange(0, ends_at, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok();
        if first {
            let work = tokio::spawn(crate::work_inside(self.state.clone()));
            *lock(&self.background) = Some(work.abort_handle());
        }
        first
    }

    /// End earlier than planned. `false` when it ends before that anyway.
    pub(super) fn end_by(&self, at: i64) -> bool {
        let before = self.ends_at.load(Ordering::Relaxed);
        if before != 0 && before <= at {
            return false;
        }
        self.ends_at.store(at, Ordering::Relaxed);
        true
    }

    /// Time left, and 0 when it is over. The whole hour until somebody comes.
    pub(super) fn ms_left(&self, now: i64) -> i64 {
        match self.ends_at.load(Ordering::Relaxed) {
            0 => super::LASTS_MS,
            at => (at - now).max(0),
        }
    }

    pub(super) fn is_over(&self, now: i64) -> bool {
        self.ms_left(now) == 0
    }

    /// Sign a new visitor in. Returns the cookie of the session.
    pub(super) async fn sign_in(&self, ip: IpAddr) -> Result<String, Shut> {
        let now = gesso_db::now_ms();
        let until = self.ends_at.load(Ordering::Relaxed) + super::RETRY_MS;
        let (cookie, pass) = auth::demo_ticket(until - now)?;
        let pool = &self.state.pool;
        let gone = self.guests.admit(pass, ip, now);
        if let Some(gone) = gone.map_err(Shut::Full)? {
            gesso_db::sessions::revoke(pool, &gone).await?;
        }
        let number = self.names.fetch_add(1, Ordering::Relaxed) + 1;
        let made = async {
            let id = auth::demo_guest(pool, &self.owner, number, until).await?;
            auth::demo_session(pool, &pass, &id, until).await
        };
        if let Err(e) = made.await {
            self.guests.leave(&pass);
            return Err(e.into());
        }
        Ok(cookie)
    }

    /// Whether the whole site has no room for another change, and the size of
    /// its database.
    pub(super) async fn is_full(&self) -> (bool, u64) {
        let database = match gesso_db::open::used(&self.state.pool).await {
            Ok(bytes) => bytes,
            Err(e) => {
                tracing::error!("could not read the size of the demo database: {e}");
                return (true, u64::MAX);
            }
        };
        let full = database + RESERVE > self.limits.database
            || self.folder().await >= self.limits.folder
            || self.guests.used() >= self.limits.all.bytes;
        (full, database)
    }

    async fn folder(&self) -> u64 {
        let used = self.guests.used();
        let known = lock(&self.folder).filter(|known| {
            used - known.used.min(used) < MEASURE_EVERY && known.at.elapsed() < MEASURE_AGAIN
        });
        if let Some(known) = known {
            return known.bytes;
        }
        let at = Instant::now();
        let dir = self.dir.clone();
        let bytes = tokio::task::spawn_blocking(move || size_of(&dir)).await;
        let bytes = bytes.unwrap_or(u64::MAX);
        *lock(&self.folder) = Some(Measured { at, used, bytes });
        bytes
    }

    /// Count what a change wrote into the database, which can be much more
    /// than the request that asked for it. `before` is the size when it began.
    pub(super) async fn settle(&self, pass: &Pass, before: u64) {
        let Ok(after) = gesso_db::open::used(&self.state.pool).await else {
            return;
        };
        let grown = {
            let mut last = lock(&self.database);
            // Up to there it was the work of somebody who is done already.
            let from = before.max(*last);
            *last = after;
            after.saturating_sub(from)
        };
        self.guests.spend(pass, grown);
    }

    pub(super) fn left(&self, pass: &Pass) -> Left {
        self.guests.left(pass)
    }

    pub(super) async fn close(&self) {
        if let Some(work) = lock(&self.background).take() {
            work.abort();
        }
        // Somebody who still holds a connection does not hold up the rest.
        let _ = tokio::time::timeout(super::DRAIN, self.state.pool.close()).await;
    }
}

fn lock<T>(of: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

type Failure = Box<dyn std::error::Error + Send + Sync>;

/// Make the starter site and publish all of it, with the same requests the
/// editor sends. Returns the ID of the owner.
async fn furnish(state: &AppState, router: &Router) -> Result<String, Failure> {
    let pool = &state.pool;
    let owner = auth::demo_owner(pool).await?;
    let until = gesso_db::now_ms() + super::RETRY_MS;
    let (cookie, pass) = auth::demo_ticket(super::RETRY_MS)?;
    auth::demo_session(pool, &pass, &owner, until).await?;
    let cookie = cookie.split(';').next().unwrap_or_default().to_owned();
    let made = json!({ "title": SITE_NAME, "starter": STARTER });
    let home = ask(router, &cookie, "/api/editor/pages", &made).await?;
    let home = home["id"].as_str().ok_or("no front page")?;
    // Entries first, as pages list them.
    let mut rest: Vec<String> = sqlx::query_scalar("SELECT id FROM items ORDER BY rowid")
        .fetch_all(pool)
        .await?;
    let pages: Vec<String> = sqlx::query_scalar("SELECT id FROM pages WHERE id <> ?")
        .bind(home)
        .fetch_all(pool)
        .await?;
    rest.extend(pages);
    let publish = format!("/api/editor/pages/{home}/publish");
    let done = ask(router, &cookie, &publish, &json!({ "with": rest })).await?;
    match done["staticExport"].as_str() {
        Some("ok" | "building") => {}
        other => return Err(format!("the public site is not there ({other:?})").into()),
    }
    let mut turn = gesso_db::begin_immediate(pool).await?;
    sqlx::query("DELETE FROM sessions")
        .execute(&mut *turn)
        .await?;
    turn.commit().await?;
    Ok(owner)
}

async fn ask(router: &Router, cookie: &str, path: &str, body: &Value) -> Result<Value, Failure> {
    let csrf = "0".repeat(64);
    let request = Request::builder()
        .method(Method::POST)
        .uri(path)
        .header(header::COOKIE, format!("{cookie}; gesso_csrf={csrf}"))
        .header("x-csrf-token", &csrf)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))?;
    let answer = router.clone().oneshot(request).await?;
    let status = answer.status();
    let bytes = axum::body::to_bytes(answer.into_body(), 4 * 1024 * 1024).await?;
    if !matches!(status, StatusCode::OK | StatusCode::CREATED) {
        return Err(format!("{path}: {status} {}", String::from_utf8_lossy(&bytes)).into());
    }
    Ok(serde_json::from_slice(&bytes)?)
}
