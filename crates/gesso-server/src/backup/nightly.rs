//! Backups that a site makes by itself, for whoever installs Gesso and does
//! nothing more. One a night after a day with changes, at an hour when hardly
//! anybody works, and otherwise soon after the next start: many computers are off
//! at night. Whoever has backups of their own, from the command or the screen,
//! gets none for what those hold already.
//!
//! They are for the page that somebody deleted and the update that went wrong.
//! When the disk breaks they are gone with the site, and the screen says so.
//!
//! Only a few stay, and only while the disk has room: near its end the oldest go
//! first, and no new one is written. The newest never goes for that.

use super::routes::require_owner;
use super::unfinished::Unfinished;
use super::{
    backups_dir, copy_database, list_stored, on_full, shelf, BackupError, Left, StoredBackup,
    Watch, LAST_HERE, NIGHTLY,
};
use crate::alarm::Alarm;
use crate::auth::{AuthUser, Proof};
use crate::config::Config;
use crate::host::health::{self, LAST_BACKUP};
use crate::http::wire::{Res, Wire, WireBody};
use crate::http::{AppState, ClientIp};
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::{post, put};
use axum::{Extension, Json, Router};
use gesso_core::zone::Zone;
use gesso_db::{audit, meta, now_ms, DbError};
use serde::{Deserialize, Serialize};
use sqlx::{SqliteExecutor, SqlitePool};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;

/// `meta` key of [`Known`].
const KEY: &str = "nightly";
/// `meta` key, there only while an owner does not want them.
const OFF: &str = "nightly_off";

const MINUTE_MS: i64 = 60_000;
const HOUR_MS: i64 = 60 * MINUTE_MS;
const DAY_MS: i64 = 24 * HOUR_MS;
/// The hour, on the clock of the site. Many who have a scheduler use 3 o'clock,
/// and then there is nothing left to do.
const QUIET_HOUR: &str = "04";
/// A start has enough to do.
const AFTER_START_MS: i64 = 5 * MINUTE_MS;
/// Clocks are set by less than this. What is dated further ahead says nothing.
const CLOCK_MS: i64 = 5 * MINUTE_MS;
/// People signed in and nothing says that they changed something: one a week is
/// enough for what is not noticed, see [`changed_at`].
const LOOSELY_MS: i64 = 7 * DAY_MS;
/// Work that is in no backup for so long is worth a word on the first screen.
const OLD_MS: i64 = 7 * DAY_MS;

/// The newest ones stay, and of the time before them the last of each week.
const NEWEST: usize = 7;
const WEEKS: usize = 4;

/// Pictures that cannot be shared with the library are copied as long as all of
/// them take less than this. A large library is not copied by itself.
const COPIES: u64 = 1 << 30;

/// Tables with nothing in them that anybody would want back: who is signed in,
/// what was sent, counted or read. A new table counts as work until it is here.
const QUIET: &[&str] = &[
    "ai_connections",
    "audit_log",
    "browsers",
    "challenges",
    "editorial_notifications",
    "file_unread",
    "mail_outbox",
    "meta",
    "password_resets",
    "preview_links",
    "sessions",
    "sqlite_stat1",
    "sqlite_stat4",
    "sso_attempts",
    "sso_identities",
    "sso_traces",
    "two_factor",
    "passkeys",
    "webhook_deliveries",
];

/// Why there is no new one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Problem {
    /// The disk is nearly full.
    Space,
    Failed,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Known {
    /// Since when there is something that no backup holds.
    since: Option<i64>,
    /// When the last one was tried that did not work out.
    tried: Option<i64>,
    problem: Option<Problem>,
    /// What all of them take on the disk.
    bytes: u64,
    /// The newest one has the database alone.
    without_pictures: bool,
}

async fn known(db: impl SqliteExecutor<'_>) -> Result<Known, DbError> {
    let text = meta::get(db, KEY).await?;
    Ok(text
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default())
}

async fn store(pool: &SqlitePool, known: &Known) -> Result<(), DbError> {
    let text = serde_json::to_string(known)?;
    let mut turn = gesso_db::turn(pool).await?;
    meta::set(&mut *turn, KEY, Some(&text)).await
}

/// When the newest backup of any kind began. One from the future says nothing.
async fn covered(pool: &SqlitePool, now: i64) -> Result<Option<i64>, DbError> {
    let at = meta::get(pool, LAST_BACKUP).await?;
    let at = at.and_then(|at| at.parse().ok());
    Ok(at.filter(|at| *at <= now + CLOCK_MS))
}

/// When somebody did something last, whether or not it changed the site.
async fn stirred(pool: &SqlitePool) -> Result<Option<i64>, DbError> {
    let sql = "SELECT at FROM audit_log WHERE event <> 'backup.create' ORDER BY id DESC LIMIT 1";
    Ok(sqlx::query_scalar(sql).fetch_optional(pool).await?)
}

/// The next time that a clock in `zone` shows the quiet hour. `spread` keeps the
/// sites of one computer from doing it all at once.
fn quiet_after(at: i64, zone: &Zone, spread: u32) -> i64 {
    let clock = format!("T{QUIET_HOUR}:{:02}:00", spread % 60);
    (0..3)
        .filter_map(|days| {
            let day = zone.local_ms(at + days * DAY_MS);
            zone.moment(&format!("{}{clock}", day.get(..10)?))
        })
        .find(|due| *due > at)
        .unwrap_or(at + DAY_MS)
}

/// The nightly ones in `dir`, [`in_order`].
fn stored(dir: &Path, now: i64) -> Result<Vec<StoredBackup>, BackupError> {
    let mut made = list_stored(dir)?;
    made.retain(|one| one.nightly);
    Ok(in_order(made, now))
}

/// The newest first, as `made` is. What is dated after `now` was made while the
/// clock was ahead, and comes last: it never takes the place of a real one.
fn in_order(mut made: Vec<StoredBackup>, now: i64) -> Vec<StoredBackup> {
    made.sort_by_key(|one| one.created_at > now + CLOCK_MS);
    made
}

/// Those of `listed` that go, in the order of [`stored`].
fn too_many(listed: &[StoredBackup]) -> Vec<&StoredBackup> {
    let week = |one: &StoredBackup| one.created_at.div_euclid(7 * DAY_MS);
    let mut weeks: Vec<i64> = listed.iter().take(NEWEST).map(&week).collect();
    let recent = weeks.len();
    listed
        .iter()
        .skip(NEWEST)
        .filter(|one| {
            let its = week(one);
            let stays = !weeks.contains(&its) && weeks.len() < recent + WEEKS;
            if stays {
                weeks.push(its);
            }
            !stays
        })
        .collect()
}

/// So much of the disk stays free for everything else on it.
fn reserve(total: u64) -> u64 {
    (total / 10).clamp(256 << 20, 2 << 30)
}

/// All nightly ones together get no more of the disk than this.
fn share(total: u64) -> u64 {
    total / 10
}

fn paths(dir: &Path, made: &[StoredBackup]) -> Vec<PathBuf> {
    made.iter().map(|one| dir.join(&one.filename)).collect()
}

/// Remove `old`, and the pictures that only it still had.
/// Returns what the shelf takes now.
fn remove(dir: &Path, old: &StoredBackup) -> Result<u64, BackupError> {
    match fs::remove_file(dir.join(&old.filename)) {
        Err(e) if e.kind() != ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    tracing::info!(backup = old.id, "removed an old nightly backup");
    clear(dir)
}

/// Take from the shelf what no backup lists.
fn clear(dir: &Path) -> Result<u64, BackupError> {
    shelf::sweep(dir, &paths(dir, &stored(dir, i64::MAX - CLOCK_MS)?))
}

/// What the disk with `dir` has free. Where the system does not say, whoever
/// writes finds out.
fn free(dir: &Path) -> u64 {
    health::disk(dir).map_or(u64::MAX, |(free, _)| free)
}

/// Remove the oldest while less than `need` is `free`, except for the newest.
/// Whether there is so much now.
fn make_room(dir: &Path, need: u64, now: i64, free: impl Fn() -> u64) -> Result<bool, BackupError> {
    loop {
        if free() >= need {
            return Ok(true);
        }
        let made = stored(dir, now)?;
        match made.last() {
            Some(oldest) if made.len() > 1 => drop(remove(dir, oldest)?),
            _ => return Ok(false),
        }
    }
}

fn no_space() -> BackupError {
    std::io::Error::from(ErrorKind::StorageFull).into()
}

fn is_space(error: &BackupError) -> bool {
    match error {
        BackupError::Io(e) => matches!(e.kind(), ErrorKind::StorageFull | ErrorKind::QuotaExceeded),
        BackupError::Db(e) => e.is_full(),
        _ => false,
    }
}

/// A new one that is complete.
struct Made {
    id: String,
    /// What is in it was here at this time.
    began: i64,
    bytes: u64,
    without_pictures: bool,
}

/// The most that copies of pictures may take. Nothing where the system does not say
/// how large the disk is.
fn copies(total: Option<u64>) -> u64 {
    total.map_or(0, |total| share(total).min(COPIES))
}

async fn make(config: &Config) -> Result<Made, BackupError> {
    make_with(config, None, |from, to| fs::hard_link(from, to)).await
}

/// Write one, and remove those that are too many. Dropping this stops the work.
/// `most` is for copies of pictures, instead of [`copies`], where `link` does not
/// work.
async fn make_with(
    config: &Config,
    most: Option<u64>,
    link: shelf::Link,
) -> Result<Made, BackupError> {
    let database = config.database();
    let db_file = database
        .file()
        .filter(|file| file.is_file())
        .ok_or_else(|| BackupError::Message("there is no database file".into()))?;
    super::restore::refuse_if_interrupted(&config.data_dir)?;
    let dir = backups_dir(config);
    crate::datadir::create_private(&dir)?;
    let disk = health::disk(&dir).map(|(_, total)| total);
    let most = most.unwrap_or_else(|| copies(disk));
    let total = disk.unwrap_or(u64::MAX);
    let spare = reserve(total);
    let size: u64 = crate::datadir::database_files(&db_file)
        .iter()
        .map(|file| fs::metadata(file).map_or(0, |meta| meta.len()))
        .sum();
    let began = now_ms();
    let id = format!("{}{NIGHTLY}", super::new_archive_id(began));
    let out = dir.join(format!("{id}{}", super::ARCHIVE_SUFFIX));
    // A copy of it, and the archive.
    let need = size.saturating_mul(2).saturating_add(spare);
    let (room_in, folder) = (dir.clone(), db_file.parent().map(Path::to_path_buf));
    let roomy = tokio::task::spawn_blocking(move || {
        if free(&room_in) < need {
            // One that was cut short can have left something.
            clear(&room_in)?;
        }
        let elsewhere = folder.is_none_or(|folder| free(&folder) >= need);
        Ok::<_, BackupError>(make_room(&room_in, need, began, || free(&room_in))? && elsewhere)
    });
    if !roomy.await.map_err(|_| worker())?? {
        return Err(no_space());
    }

    let mut beside_db = Unfinished::beside(&db_file)?;
    let mut beside_out = Unfinished::beside(&out)?;
    let copy = beside_db.file(&db_file, "vac");
    copy_database(&database, &copy).await?;

    let archive_tmp = beside_out.file(&out, "tar");
    let list = beside_out.file(&out, "list");
    let scratch = beside_out.file(Path::new("before"), "list");
    let media = config.media_dir();
    let left = Left::default();
    let watch = Watch::new(&left, true);
    let made_id = id.clone();
    tokio::task::spawn_blocking(move || {
        let _unfinished = (beside_db, beside_out);
        let folder = dir.join(shelf::FOLDER);
        // The archive is still to come.
        let spare = spare.saturating_add(size);
        let work = || {
            let shelving = shelf::Shelving::new(&media, &folder, (spare, most), link, &watch);
            let before = stored(&dir, began)?;
            // The last one that knows the pictures saves reading them.
            let newest = paths(&dir, &before)
                .into_iter()
                .find(|one| shelf::head(one).is_some_and(|head| !head.database_only));
            let beside = match shelving.run(newest.as_deref(), &scratch, &list) {
                // The words are worth more than no backup at all.
                Err(error) if is_space(&error) => {
                    clear(&dir)?;
                    let _ = fs::remove_file(&list);
                    crate::datadir::create_private_file(&list)?;
                    None
                }
                beside => Some(beside?),
            };
            shelf::pack((&copy, &list), beside, &archive_tmp, &watch)?;
            super::put_beside_others(&archive_tmp, &out)?;
            Ok::<_, BackupError>(beside.is_none())
        };
        let without_pictures = work().inspect_err(|_| {
            if let Err(error) = clear(&dir) {
                tracing::warn!(%error, "could not remove what an unfinished backup left");
            }
        })?;
        Ok(Made {
            bytes: tidy(&dir, &made_id, began, share(total))?,
            id: made_id,
            began,
            without_pictures,
        })
    })
    .await
    .map_err(|_| worker())?
}

fn worker() -> BackupError {
    BackupError::Message("backup worker failed".into())
}

/// The new one is there: old ones go. Returns what the others take in all, with
/// the pictures that only they have. That some could not be removed does not make
/// the new one worse.
fn tidy(dir: &Path, new: &str, now: i64, share: u64) -> Result<u64, BackupError> {
    for one in too_many(&stored(dir, now)?) {
        if one.id != new {
            let _ = fs::remove_file(dir.join(&one.filename)).inspect_err(
                |error| tracing::warn!(%error, backup = one.id, "could not remove an old nightly backup"),
            );
        }
    }
    let mut alone = clear(dir).unwrap_or_else(|error| {
        tracing::warn!(%error, "could not look for pictures that no backup needs any more");
        0
    });
    loop {
        let made = stored(dir, now)?;
        let all = alone + made.iter().map(|one| one.bytes).sum::<u64>();
        // Two always stay: the last one can have what somebody wants to undo.
        let Some(oldest) = made.last().filter(|_| all > share && made.len() > 2) else {
            return Ok(all);
        };
        alone = match remove(dir, oldest) {
            Ok(alone) => alone,
            Err(error) => {
                tracing::warn!(%error, backup = oldest.id, "could not remove an old nightly backup");
                return Ok(all);
            }
        };
    }
}

// ------------------------------------------------------------------- the worker

pub(crate) async fn run(state: AppState) {
    if state.config.database().file().is_none() || state.config.host.no_nightly_backups {
        return;
    }
    let changed = gesso_db::wake::last_beside(&state.pool, QUIET);
    let alarm = Alarm::new(&state.pool, &["meta"]);
    loop {
        match once(&state, now_ms(), &changed).await {
            Ok(due) if state.switch.now().read_only() => tokio::select! {
                () = alarm.wait(due) => {}
                () = state.switch.writable() => {}
            },
            Ok(due) => alarm.wait(due).await,
            Err(error) => {
                tracing::error!(%error, "looking after the nightly backups failed");
                alarm.rest().await;
            }
        }
    }
}

/// The last change that is known: `noted` while this process runs, and of pages
/// and entries also what another program wrote. A date that is still to come would
/// be a new change every night.
async fn changed_at(
    pool: &SqlitePool,
    noted: &AtomicI64,
    now: i64,
) -> Result<Option<i64>, DbError> {
    let latest = now + CLOCK_MS;
    let entry = meta::newest_entry(pool, latest).await?;
    let noted = noted.load(Ordering::Relaxed);
    Ok(entry.max(Some(noted).filter(|at| (1..=latest).contains(at))))
}

/// Make one when it is time. Returns when to look again.
async fn once(state: &AppState, now: i64, noted: &Arc<AtomicI64>) -> Result<Option<i64>, DbError> {
    if state.switch.now().read_only() {
        return Ok(None);
    }
    keep_free(state).await;
    let pool = &state.pool;
    let was = known(pool).await?;
    let mut next = was.clone();
    let covered = covered(pool, now).await?;
    let open = |at: i64| covered.is_none_or(|covered| at > covered);
    next.since = next.since.map(|at| at.min(now)).filter(|at| open(*at));
    if next.since.is_none() && changed_at(pool, noted, now).await?.is_some_and(open) {
        next.since = Some(now);
    }
    if next.since.is_none() {
        (next.problem, next.tried) = (None, None);
    }
    if next != was {
        store(pool, &next).await?;
    }
    if meta::get(pool, OFF).await?.is_some() {
        return Ok(None);
    }
    // For what [`QUIET`] and SQLite keep to themselves.
    let loosely = match (next.since, covered) {
        (None, Some(covered)) if stirred(pool).await?.is_some_and(open) => {
            Some(covered + LOOSELY_MS)
        }
        _ => None,
    };
    let Some(from) = next.since.or(loosely) else {
        return Ok(None);
    };
    let (zone, spread) = clock(pool).await?;
    let mut due = quiet_after(from, &zone, spread);
    // Further ahead than this, the clock has been set back since.
    let known = |at: &i64| *at <= now + CLOCK_MS;
    if let Some(started) = Some(state.started_at * 1000).filter(known) {
        due = due.max(started + AFTER_START_MS);
    }
    // What stood in the way is rarely gone in an hour, and trying is work.
    if let Some(tried) = next.tried.filter(known) {
        due = due.max(quiet_after(tried, &zone, spread));
    }
    if due > now {
        return Ok(Some(due));
    }
    make_now(state, next, now).await?;
    Ok(None)
}

async fn clock(pool: &SqlitePool) -> Result<(Zone, u32), DbError> {
    let sites = gesso_db::sites::list(pool).await?;
    let site = sites.first();
    let spread = site.map_or(0, |site| site.id.bytes().map(u32::from).sum());
    Ok((
        site.map_or_else(Zone::default, gesso_core::content::Site::time_zone),
        spread,
    ))
}

async fn make_now(state: &AppState, mut known: Known, now: i64) -> Result<(), DbError> {
    // Somebody makes one or puts one in place. There is a next minute.
    let Ok(_slot) = state.backup_slots.clone().try_acquire_owned() else {
        return Ok(());
    };
    match make(&state.config).await {
        Ok(made) => {
            tracing::info!(backup = made.id, "made the nightly backup");
            if made.without_pictures && !known.without_pictures {
                tracing::warn!("the pictures are not in the nightly backups: the library shares no disk with them, and a copy would take too much room");
            }
            let known = Known {
                bytes: made.bytes,
                without_pictures: made.without_pictures,
                ..Known::default()
            };
            let text = serde_json::to_string(&known)?;
            let began = made.began.to_string();
            let mut tx = gesso_db::begin_immediate(&state.pool).await?;
            meta::set(&mut *tx, LAST_BACKUP, Some(&began)).await?;
            meta::set(&mut *tx, LAST_HERE, Some(&made.id)).await?;
            meta::set(&mut *tx, KEY, Some(&text)).await?;
            audit::record(&mut *tx, "backup.create", None, None, None, Some(&made.id)).await?;
            tx.commit().await?;
        }
        Err(error) => {
            let problem = match is_space(&error) {
                true => Problem::Space,
                false => Problem::Failed,
            };
            let error = on_full(error, &backups_dir(&state.config).join("new"));
            if known.problem == Some(problem) {
                tracing::debug!(%error, "still no nightly backup");
            } else {
                tracing::error!(%error, "could not make the nightly backup");
            }
            known.tried = Some(now);
            known.problem = Some(problem);
            store(&state.pool, &known).await?;
        }
    }
    Ok(())
}

/// Near the end of the disk the site needs the room more than old backups do.
async fn keep_free(state: &AppState) {
    let dir = backups_dir(&state.config);
    let short = health::disk(&dir).is_some_and(|(free, total)| free < reserve(total));
    if !short {
        return;
    }
    let Ok(slot) = state.backup_slots.clone().try_acquire_owned() else {
        return;
    };
    let freed = tokio::task::spawn_blocking(move || {
        let _slot = slot;
        let total = health::disk(&dir).map_or(0, |(_, total)| total);
        make_room(&dir, reserve(total), now_ms(), || free(&dir))
    });
    if let Ok(Err(error)) = freed.await {
        tracing::warn!(%error, "could not make room on a disk that is nearly full");
    }
}

// --------------------------------------------------------------- for the screens

/// What the first screen says to whoever looks after the site. Nothing as long as
/// all is well.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Notice {
    problem: Option<Problem>,
    last_at: Option<i64>,
}

pub(crate) async fn notice(state: &AppState) -> Result<Option<Notice>, DbError> {
    if state.config.database().file().is_none() || state.config.host.no_nightly_backups {
        return Ok(None);
    }
    let now = now_ms();
    let known = known(&state.pool).await?;
    let off = meta::get(&state.pool, OFF).await?.is_some();
    // Nothing is tried any more. That work is in no backup is still true.
    let problem = known.problem.filter(|_| !off);
    let old = known.since.is_some_and(|at| now - at > OLD_MS);
    if problem.is_none() && !old {
        return Ok(None);
    }
    Ok(Some(Notice {
        problem,
        last_at: last_there(state, now).await?,
    }))
}

/// When the last backup was made that can still be there: whether one that was
/// written elsewhere is, nobody here knows.
async fn last_there(state: &AppState, now: i64) -> Result<Option<i64>, DbError> {
    let last = covered(&state.pool, now).await?;
    let Some(here) = meta::get(&state.pool, LAST_HERE).await? else {
        return Ok(last);
    };
    let dir = backups_dir(&state.config);
    let left = tokio::task::spawn_blocking(move || list_stored(&dir)).await;
    let left = left.ok().and_then(Result::ok).unwrap_or_default();
    if left.iter().any(|one| one.id == here) {
        return Ok(last);
    }
    let left = left.iter().map(|one| one.created_at);
    Ok(left.filter(|at| *at <= now + CLOCK_MS).max())
}

/// Since when something waits for the next one, where they are made by themselves.
pub(crate) async fn open_since(state: &AppState) -> Result<Option<Option<i64>>, DbError> {
    let made = state.config.database().file().is_some() && !state.config.host.no_nightly_backups;
    if !made || meta::get(&state.pool, OFF).await?.is_some() {
        return Ok(None);
    }
    Ok(Some(known(&state.pool).await?.since))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Nightly {
    on: bool,
    /// Whoever runs the server does not want them.
    held: bool,
    problem: Option<Problem>,
    /// What all of them take on the disk. `None` where the system does not say
    /// which pictures the library has as well.
    bytes: Option<u64>,
    /// The newest one has the database alone.
    pub(super) without_pictures: bool,
}

fn shown(bytes: u64, shared: bool) -> Option<u64> {
    (shared || bytes == 0).then_some(bytes)
}

pub(super) async fn told(state: &AppState) -> Result<Nightly, DbError> {
    let held = state.config.host.no_nightly_backups || state.config.database().file().is_none();
    let known = known(&state.pool).await?;
    Ok(Nightly {
        on: !held && meta::get(&state.pool, OFF).await?.is_none(),
        held,
        problem: known.problem,
        bytes: shown(known.bytes, cfg!(unix)),
        without_pictures: known.without_pictures,
    })
}

pub(super) fn router() -> Router<AppState> {
    Router::new()
        .route("/backups/nightly", put(switch))
        .route("/backups/nightly/delete", post(delete))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wanted {
    on: bool,
}

impl WireBody for Wanted {
    const MAX_BYTES: usize = 64;

    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

async fn switch(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Wire(wanted): Wire<Wanted>,
) -> Res<Json<Nightly>> {
    require_owner(&user)?;
    let mut tx = user.begin(&state.pool).await?;
    let was_off: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM meta WHERE key = ?)")
        .bind(OFF)
        .fetch_one(&mut *tx)
        .await
        .map_err(DbError::from)?;
    if was_off == wanted.on {
        meta::set(&mut *tx, OFF, (!wanted.on).then_some("1")).await?;
        // What went wrong before is over, and whoever wants them again need not
        // wait another night.
        let mut known = known(&mut *tx).await?;
        (known.problem, known.tried) = (None, None);
        let text = serde_json::to_string(&known).map_err(DbError::from)?;
        meta::set(&mut *tx, KEY, Some(&text)).await?;
        let (actor, ip) = (Some(user.0.user_id.as_str()), ip.to_string());
        let detail = if wanted.on { "on" } else { "off" };
        audit::record(
            &mut *tx,
            "backup.nightly",
            actor,
            None,
            Some(&ip),
            Some(detail),
        )
        .await?;
        tx.commit().await.map_err(DbError::from)?;
    } else {
        // What comes next takes a connection of its own.
        drop(tx);
    }
    Ok(Json(told(&state).await?))
}

/// All of them at once, for the room they take. It is the last way back for some,
/// so whoever asks proves again that it is them.
async fn delete(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Wire(proof): Wire<Proof>,
) -> Result<Json<Nightly>, Response> {
    require_owner(&user).map_err(IntoResponse::into_response)?;
    crate::auth::prove(&state, &user.0.user_id, ip, &headers, proof).await?;
    let done = async {
        let slot = state
            .backup_slots
            .clone()
            .try_acquire_owned()
            .map_err(|_| super::routes::busy())?;
        // Still an owner, after all that.
        let mut tx = user.begin(&state.pool).await?;
        let mut known = known(&mut *tx).await?;
        known.bytes = 0;
        known.without_pictures = false;
        // Nothing here holds the site any more.
        known.since = Some(now_ms());
        let text = serde_json::to_string(&known).map_err(DbError::from)?;
        meta::set(&mut *tx, KEY, Some(&text)).await?;
        let (actor, ip) = (Some(user.0.user_id.as_str()), ip.to_string());
        audit::record(&mut *tx, "backup.delete", actor, None, Some(&ip), None).await?;
        tx.commit().await.map_err(DbError::from)?;
        let dir = backups_dir(&state.config);
        let gone = tokio::task::spawn_blocking(move || {
            let _slot = slot;
            for one in stored(&dir, now_ms())? {
                fs::remove_file(dir.join(&one.filename))?;
            }
            shelf::sweep(&dir, &[])
        });
        super::routes::join(gone.await)?;
        Ok::<_, crate::http::wire::Fail>(Json(told(&state).await?))
    };
    done.await.map_err(IntoResponse::into_response)
}

#[cfg(test)]
#[path = "nightly_tests.rs"]
mod tests;
