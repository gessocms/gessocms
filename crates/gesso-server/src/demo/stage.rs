//! One hour of the demo: a data folder, a site in it, and its visitors.

use crate::auth;
use crate::config::Config;
use crate::datadir::DataLock;
use crate::http::{self, AppState};
use crate::startup::{self, Problem};
use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use axum::Router;
use gesso_db::DbError;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::Mutex;
use tokio::task::AbortHandle;
use tower::ServiceExt;

const PREFIX: &str = "site-";
const STARTER: &str = "blog";
const SITE_NAME: &str = "Gesso demo";

/// Accounts of one hour, together and for one address. Offices share one.
const MAX_GUESTS: usize = 300;
const MAX_GUESTS_PER_ADDRESS: usize = 30;
/// What all requests of one hour may send together.
pub(super) const MAX_BYTES: u64 = 128 * 1024 * 1024;

pub(super) struct Stage {
    pub(super) state: AppState,
    pub(super) router: Router,
    pub(super) dir: PathBuf,
    owner: String,
    /// When it is replaced. 0 until somebody comes.
    ends_at: AtomicI64,
    guests: AtomicUsize,
    from: Mutex<HashMap<IpAddr, usize>>,
    taken: Mutex<u64>,
    background: Mutex<Option<AbortHandle>>,
    _lock: DataLock,
}

/// Who has had enough visitors for this hour.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Full {
    Demo,
    Address,
}

pub(super) fn is_stage(name: &str) -> bool {
    name.strip_prefix(PREFIX)
        .is_some_and(|id| gesso_core::content::validate_id(id).is_ok())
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
    config.media_max_pixels = config.media_max_pixels.min(12_000_000);
    config.media_max_uploads = config.media_max_uploads.min(2);
    config.media_memory_mib = config.media_memory_mib.min(128);
    config
}

impl Stage {
    pub(super) async fn open(base: &Config, root: &Path) -> Result<Self, Problem> {
        let dir = root.join(format!("{PREFIX}{}", gesso_core::content::new_id()));
        let mut config = limited(base, &dir);
        // A key that is written nowhere and ends with the site.
        config.secret = Some(auth::demo_key().map_err(|e| Problem::new(e.to_string()))?);
        let lock = startup::claim_data_dir(&config)?;
        let keys = crate::secretbox::load(&config).map_err(|e| {
            Problem::new(format!("no key for the demo site: {}", startup::plain(&e)))
        })?;
        let pool = startup::open_database(&config).await?;
        config.secret = Some(keys.current);
        let state = AppState::new(&config, pool);
        let router = http::app_with_state(state.clone());
        let owner = furnish(&state, &router)
            .await
            .map_err(|e| Problem::new(format!("could not make the demo site: {e}")))?;
        Ok(Self {
            state,
            router,
            dir,
            owner,
            ends_at: AtomicI64::new(0),
            guests: AtomicUsize::new(0),
            from: Mutex::default(),
            taken: Mutex::default(),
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
            let work = tokio::spawn(crate::background(self.state.clone()));
            *lock(&self.background) = Some(work.abort_handle());
        }
        first
    }

    pub(super) fn extend(&self, ends_at: i64) {
        self.ends_at.store(ends_at, Ordering::Relaxed);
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

    pub(super) fn guests(&self) -> usize {
        self.guests.load(Ordering::Relaxed)
    }

    /// Whether one more visitor may come from this address.
    pub(super) fn admit(&self, ip: IpAddr) -> Result<(), Full> {
        let mut from = lock(&self.from);
        if from.values().sum::<usize>() >= MAX_GUESTS {
            return Err(Full::Demo);
        }
        let n = from.entry(ip).or_default();
        if *n >= MAX_GUESTS_PER_ADDRESS {
            return Err(Full::Address);
        }
        *n += 1;
        Ok(())
    }

    /// Take `bytes` from what this hour may still receive.
    pub(super) fn take(&self, bytes: u64) -> bool {
        let mut taken = lock(&self.taken);
        match taken.checked_add(bytes).filter(|sum| *sum <= MAX_BYTES) {
            Some(sum) => *taken = sum,
            None => return false,
        }
        true
    }

    /// A new visitor. Returns the cookie of the session.
    pub(super) async fn sign_in(&self) -> Result<String, DbError> {
        let number = self.guests.fetch_add(1, Ordering::Relaxed) + 1;
        let until = self.ends_at.load(Ordering::Relaxed) + super::RETRY_MS;
        let pool = &self.state.pool;
        let id = auth::demo_guest(pool, &self.owner, number, until).await?;
        auth::demo_session(pool, &id, until).await
    }

    pub(super) async fn close(&self) {
        if let Some(work) = lock(&self.background).take() {
            work.abort();
        }
        self.state.pool.close().await;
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
    let cookie = auth::demo_session(pool, &owner, until).await?;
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
