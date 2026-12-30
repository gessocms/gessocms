//! One copy of the demo: a data folder and the site in it, for one visitor.
//!
//! Every copy begins as the [`Mold`], which is made once when the demo starts.
//! So a visitor waits for a few files to be copied, and not for a site to be
//! built and published.

use super::guests::{Limits, Pass};
use super::rules;
use crate::auth;
use crate::config::{Config, Secret};
use crate::http::{self, AppState};
use crate::media::{decode_cost, store, Media};
use crate::startup::{self, Problem};
use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use axum::{middleware, Router};
use serde_json::{json, Value};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tokio::task::AbortHandle;
use tower::ServiceExt;

const PREFIX: &str = "site-";
/// The flower shop, and the page that visitors see first.
const STARTER: &str = "local-business";
const FIRST_PAGE: &str = "prices";
const SITE_NAME: &str = "Flower shop";

/// Room in the database that a guest cannot use up, so that pages can still be
/// published.
const RESERVE: u64 = 4 * 1024 * 1024;
/// The size of the folder is looked up again when somebody changes something
/// after this much was brought, or after this time.
const MEASURE_EVERY: u64 = 1024 * 1024;
const MEASURE_AGAIN: Duration = Duration::from_secs(60);

type Failure = Box<dyn std::error::Error + Send + Sync>;

/// The site that every copy begins as. Nobody opens it after it was made.
pub(super) struct Mold {
    pub(super) dir: PathBuf,
    /// The account that each visitor gets in their own copy.
    guest: String,
    /// The page they see first.
    pub(super) page: String,
}

pub(super) struct Stage {
    pub(super) state: AppState,
    pub(super) router: Router,
    pub(super) dir: PathBuf,
    limits: Limits,
    /// Size of the database after the last change.
    database: Mutex<u64>,
    folder: Mutex<Option<Measured>>,
    background: AbortHandle,
}

/// The size of the folder at some moment.
#[derive(Clone, Copy)]
struct Measured {
    at: Instant,
    /// What the guest had used until then.
    used: u64,
    bytes: u64,
}

pub(super) fn is_stage(name: &str) -> bool {
    name.strip_prefix(PREFIX)
        .is_some_and(|id| gesso_core::content::validate_id(id).is_ok())
}

fn new_folder(root: &Path) -> PathBuf {
    root.join(format!("{PREFIX}{}", gesso_core::content::new_id()))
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

/// Memory that a copy in use takes, measured and rounded up.
pub(super) const MEMORY: u64 = 4 * 1024 * 1024;

/// Files that are open when so many copies are in use at the same moment: two
/// connections of three files to each database, and what goes on beside them.
pub(super) const fn files_for(copies: usize) -> u64 {
    copies as u64 * 6 + 1200
}

const MIB: usize = 1024 * 1024;
/// The photos of phones have 4032 x 3024.
const PIXELS: u64 = 12_500_000;
const PICTURE: usize = 5 * MIB;

/// MiB for the largest picture, or less on a small server.
pub(super) fn for_pictures() -> u32 {
    decode_cost(PIXELS, PICTURE as u64).min(crate::room::for_pictures())
}

/// The operator's settings, with a folder of its own and smaller limits.
fn limited(base: &Config, dir: &Path) -> Config {
    let mut config = base.clone();
    config.data_dir = dir.to_owned();
    config.database_url = None;
    config.public_dir = None;
    config.media_max_bytes = config.media_max_bytes.min(PICTURE);
    // Pictures only.
    config.media_max_document_bytes = 0;
    config.media_max_av_bytes = 0;
    config.media_max_pixels = config.media_max_pixels.min(PIXELS);
    // Room for one of the largest, so that they are read one after the other.
    let one = for_pictures();
    config.media_memory_mib = Some(config.media_memory_mib.map_or(one, |mib| mib.min(one)));
    // Nobody but the visitor asks, so an answer is not worth keeping.
    config.public_api.public_cache_mib = 0;
    config
}

/// What all copies have together: a hundred visitors who add a photo at the same
/// moment wait for each other, and do not fill the memory.
pub(super) fn shared_media(base: &Config, root: &Path) -> Media {
    let mut config = limited(base, root);
    // They come over slow lines, into files and not into memory.
    config.media_max_uploads = 16;
    Media::new(&config)
}

/// Give every file of `from` a name in `to` as well. The program never writes
/// into a file that is there: it makes a new one and puts it in the place. Only
/// SQLite does, so the database is copied, and what a publish remembers.
fn copy_folder(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let (path, name) = (entry.path(), entry.file_name());
        let copy = to.join(&name);
        if entry.file_type()?.is_dir() {
            copy_folder(&path, &copy)?;
        } else if ["gesso.db", ".public.gesso-cache"]
            .iter()
            .any(|begin| name.to_string_lossy().starts_with(begin))
            || fs::hard_link(&path, &copy).is_err()
        {
            fs::copy(&path, &copy)?;
        }
    }
    Ok(())
}

fn router(state: &AppState) -> Router {
    http::app_with_state(state.clone())
        .layer(middleware::from_fn_with_state(
            super::Kind::Demo,
            rules::check,
        ))
        .layer(middleware::from_fn(http::security_headers))
}

impl Mold {
    pub(super) async fn make(base: &Config, root: &Path) -> Result<Self, Problem> {
        let dir = new_folder(root);
        let failed = |e: Failure| Problem::new(format!("could not make the demo site: {e}"));
        let mut config = limited(base, &dir);
        config.secret = Some(new_key().map_err(failed)?);
        let lock = startup::claim_data_dir(&config)?;
        let pool = startup::open_database(&config).await?;
        let state = AppState::new(&config, pool);
        let made = furnish(&state).await;
        state.public.close().await;
        // The last connection puts everything into the one file.
        state.pool.close().await;
        drop(state);
        drop(lock);
        let (guest, page) = made.map_err(failed)?;
        Ok(Self { dir, guest, page })
    }
}

/// A key that is written nowhere and ends with the copy.
fn new_key() -> Result<Secret, Failure> {
    Ok(auth::demo_key()?)
}

impl Stage {
    /// A copy of its own for the visitor with the session `pass`.
    pub(super) async fn open(
        mold: &Mold,
        base: &Config,
        media: &Media,
        limits: Limits,
        (pass, until): (&Pass, i64),
    ) -> Result<Self, Failure> {
        let root = mold.dir.parent().ok_or("the demo has no folder")?;
        let dir = new_folder(root);
        let made = Self::open_in(&dir, mold, base, media, limits, (pass, until)).await;
        if made.is_err() {
            remove(dir).await;
        }
        made
    }

    async fn open_in(
        dir: &Path,
        mold: &Mold,
        base: &Config,
        media: &Media,
        limits: Limits,
        (pass, until): (&Pass, i64),
    ) -> Result<Self, Failure> {
        let (from, to) = (mold.dir.clone(), dir.to_owned());
        tokio::task::spawn_blocking(move || copy_folder(&from, &to)).await??;
        let mut config = limited(base, dir);
        config.secret = Some(new_key()?);
        let pool = gesso_db::open::open_one_of_many(&config.database()).await?;
        gesso_db::open::limit(&pool, limits.database).await?;
        auth::demo_session(&pool, pass, &mold.guest, until).await?;
        let state = AppState::beside(&config, pool, media);
        let work = tokio::spawn(crate::work_inside(state.clone()));
        Ok(Self {
            router: router(&state),
            state,
            dir: dir.to_owned(),
            limits,
            database: Mutex::default(),
            folder: Mutex::default(),
            background: work.abort_handle(),
        })
    }

    /// Whether the copy has no room for another change, and the size of its
    /// database. `used` is what the guest has used so far.
    pub(super) async fn is_full(&self, used: u64) -> (bool, u64) {
        let database = match gesso_db::open::used(&self.state.pool).await {
            Ok(bytes) => bytes,
            Err(e) => {
                tracing::error!("could not read the size of a demo database: {e}");
                return (true, u64::MAX);
            }
        };
        let full = database + RESERVE > self.limits.database
            || self.folder(used).await >= self.limits.folder;
        (full, database)
    }

    async fn folder(&self, used: u64) -> u64 {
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

    /// Bytes on the disk, as far as somebody looked. A new copy is little more
    /// than its database.
    pub(super) fn on_disk(&self) -> u64 {
        let database = *lock(&self.database);
        lock(&self.folder).map_or(database, |known| known.bytes.max(database))
    }

    /// What a change wrote into the database, which can be much more than the
    /// request that asked for it. `before` is the size when it began.
    pub(super) async fn grown(&self, before: u64) -> u64 {
        let Ok(after) = gesso_db::open::used(&self.state.pool).await else {
            return 0;
        };
        let mut last = lock(&self.database);
        // Up to there it was another change, which is counted already.
        let from = before.max(*last);
        *last = after;
        after.saturating_sub(from)
    }

    /// Whether the file at this address of `/media/` is here.
    pub(super) fn has(&self, name: &str) -> bool {
        store::parse_name(name).is_some_and(|file| file.path(&self.state.media_dir).is_file())
    }

    /// End the work of the copy and remove what it has on the disk.
    pub(super) async fn throw_away(&self) {
        self.background.abort();
        self.state.public.close().await;
        // Somebody who still holds a connection does not hold up the rest.
        let _ = tokio::time::timeout(super::DRAIN, self.state.pool.close()).await;
        remove(self.dir.clone()).await;
    }
}

async fn remove(dir: PathBuf) {
    let _ = tokio::task::spawn_blocking(move || match fs::remove_dir_all(&dir) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => {
            tracing::warn!(dir = %dir.display(), "an old copy stays behind for now: {e}");
        }
        _ => {}
    })
    .await;
}

fn lock<T>(of: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Make the starter site and publish all of it, with the same requests the
/// editor sends. Returns the IDs of the account for the visitor and of the page
/// they see first.
pub(crate) struct Seed {
    pub starter: String,
    pub title: String,
    pub first_page: String,
    pub as_guest: bool,
}

impl Seed {
    fn demo() -> Self {
        Self {
            starter: STARTER.into(),
            title: SITE_NAME.into(),
            first_page: FIRST_PAGE.into(),
            as_guest: true,
        }
    }
}

async fn furnish(state: &AppState) -> Result<(String, String), Failure> {
    furnish_with(state, &Seed::demo()).await
}

pub(crate) async fn furnish_with(
    state: &AppState,
    seed: &Seed,
) -> Result<(String, String), Failure> {
    let (pool, router) = (&state.pool, &http::app_with_state(state.clone()));
    let owner = auth::demo_owner(pool).await?;
    let until = gesso_db::now_ms() + 60_000;
    let (cookie, pass) = auth::demo_ticket(60_000)?;
    auth::demo_session(pool, &pass, &owner, until).await?;
    let cookie = cookie.split(';').next().unwrap_or_default().to_owned();
    let made = json!({ "title": seed.title, "starter": seed.starter });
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
        Some("ok") => {}
        // A copy of half a site helps nobody.
        Some("building") => state.rebuild.idle().await,
        other => return Err(format!("the public site is not there ({other:?})").into()),
    }
    let first: Option<String> = sqlx::query_scalar("SELECT id FROM pages WHERE slug = ?")
        .bind(&seed.first_page)
        .fetch_optional(pool)
        .await?;
    let first = match first {
        Some(id) => id,
        None => sqlx::query_scalar("SELECT id FROM pages WHERE id <> ? ORDER BY rowid LIMIT 1")
            .bind(home)
            .fetch_optional(pool)
            .await?
            .unwrap_or_else(|| home.to_owned()),
    };
    let who = if seed.as_guest {
        auth::demo_guest(pool, &owner).await?
    } else {
        owner
    };
    let mut turn = gesso_db::begin_immediate(pool).await?;
    sqlx::query("DELETE FROM sessions")
        .execute(&mut *turn)
        .await?;
    turn.commit().await?;
    Ok((who, first))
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
