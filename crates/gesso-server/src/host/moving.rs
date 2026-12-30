//! A backup that takes the place of what is here: a site that moves here from
//! another server, or an earlier state of the same one. It is opened and looked
//! through beside the live files, until somebody says yes.

use crate::backup::restore::{self, size, Staged};
use crate::backup::{BackupError, RemoveOnDrop, DAMAGED, NO_SPACE, WITHOUT_PICTURES};
use crate::config::Config;
use crate::http::{origin_host, ApiError, AppState};
use crate::secretbox;
use crate::startup;
use axum::extract::Request;
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::Json;
use gesso_core::roles::Role;
use gesso_db::sessions::Asked;
use gesso_db::Database;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::sync::{Mutex, OwnedMutexGuard};
use tokio_stream::StreamExt;

/// How long the one-time password works that an owner gets on arrival.
const RESET_MS: i64 = 24 * 60 * 60 * 1000;

/// An upload that says nothing for this long has ended.
const IDLE: Duration = Duration::from_secs(60);
/// What nobody decided about is deleted again.
const WAITS: Duration = Duration::from_secs(60 * 60);

/// What the log of the site says about it.
pub(crate) const MOVED: &str = "site.moved";
pub(crate) const RESTORED: &str = "site.restored";

/// The one that waits for a yes. Locked while one is on its way.
pub(crate) type Waiting = Arc<Mutex<Option<Arrived>>>;
pub(crate) type Slot = OwnedMutexGuard<Option<Arrived>>;

pub(crate) struct Arrived {
    pub staged: Staged,
    pub report: Report,
}

/// What came, for whoever decides.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Report {
    pub id: String,
    pub site: Option<String>,
    pub created_at: Option<i64>,
    pub people: usize,
    /// Pictures and files.
    pub files: usize,
    pub bytes: u64,
    #[serde(flatten)]
    pub lost: Lost,
    /// The pictures and files are not in it. Those that are here stay.
    pub database_only: bool,
    /// Messages of visitors that are here and not in it.
    pub messages: i64,
    /// Where it was.
    pub from: Option<String>,
    /// Passkeys belong to a host name.
    pub passkeys_work: bool,
    pub passkeys: i64,
    pub key: Key,
    /// People with a second step from an authenticator app.
    pub two_factor: usize,
    pub owners: Vec<Owner>,
}

/// Whether the saved passwords and keys can be read here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Key {
    /// Nothing is saved.
    Unused,
    /// It came along, or this server has the same.
    Here,
    Missing,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Owner {
    id: String,
    name: String,
    email: Option<String>,
    /// Can sign in here with a password.
    pub password: bool,
    two_factor: bool,
}

fn message(text: &str) -> BackupError {
    BackupError::Message(text.into())
}

pub(crate) fn busy() -> ApiError {
    ApiError::conflict("Another backup is on its way to this server.")
}

pub(crate) fn waiting(state: &AppState) -> Result<Slot, ApiError> {
    let slot = state.auth.arrived.clone();
    slot.try_lock_owned().map_err(|_| busy())
}

/// The one that somebody looked at and says yes to.
pub(crate) fn found<'s>(slot: &'s mut Slot, id: &str) -> Result<&'s mut Arrived, ApiError> {
    let found = slot.as_mut().filter(|arrived| arrived.report.id == id);
    found.ok_or(ApiError::missing(
        "This backup is not here any more. Choose the file again.",
    ))
}

/// Keep the body of `request`, which is an archive.
pub(crate) async fn receive(state: &AppState, request: Request) -> Result<RemoveOnDrop, ApiError> {
    fn internal(error: impl std::fmt::Display) -> ApiError {
        tracing::error!(%error, "could not keep a backup that arrives");
        ApiError::internal()
    }
    let path = crate::backup::child_temp(&state.config.data_dir, "arriving").map_err(internal)?;
    let archive = RemoveOnDrop(path);
    let file = crate::datadir::create_private_file(&archive.0).map_err(internal)?;
    let mut file = tokio::fs::File::from_std(file);
    let mut body = request.into_body().into_data_stream();
    let gone = || ApiError::bad_request("the upload stopped before its end");
    while let Some(chunk) = tokio::time::timeout(IDLE, body.next())
        .await
        .map_err(|_| gone())?
    {
        let chunk = chunk.map_err(|_| gone())?;
        file.write_all(&chunk).await.map_err(|_| NO_SPACE)?;
    }
    file.sync_all().await.map_err(|_| NO_SPACE)?;
    Ok(archive)
}

/// Look through the archive at `path` and say what is in it. It waits in `slot`
/// for a yes. `until` is dropped once it is unpacked: an upload, or what keeps the
/// one on this server in its place.
pub(crate) async fn look(
    state: &AppState,
    mut slot: Slot,
    path: PathBuf,
    until: impl Send + 'static,
) -> Result<Response, ApiError> {
    let (config, live) = (state.config.clone(), state.pool.clone());
    let here = tokio::runtime::Handle::current();
    let arrived = tokio::task::spawn_blocking(move || {
        let _until = until;
        here.block_on(arrive(&config, &path, &live))
    })
    .await
    .map_err(|_| ApiError::internal())?
    .map_err(|error| refused(&error))?;
    let answer = Json(&arrived.report).into_response();
    let id = arrived.report.id.clone();
    *slot = Some(arrived);
    drop(slot);
    let slot = Arc::downgrade(&state.auth.arrived);
    tokio::spawn(async move {
        tokio::time::sleep(WAITS).await;
        if let Some(slot) = slot.upgrade() {
            let mut slot = slot.lock().await;
            if slot.as_ref().is_some_and(|a| a.report.id == id) {
                *slot = None;
            }
        }
    });
    Ok(([(header::CACHE_CONTROL, "no-store")], answer).into_response())
}

fn refused(error: &BackupError) -> ApiError {
    let text = match error {
        BackupError::Message(text) | BackupError::Damaged(text) => text,
        // The disk of this server fails (EIO), and not the archive.
        BackupError::Io(e) if cfg!(unix) && e.raw_os_error() == Some(5) => {
            tracing::error!(%error, "could not unpack a backup");
            return ApiError::internal();
        }
        _ => {
            tracing::error!(%error, "could not look through a backup");
            return ApiError::unprocessable(DAMAGED);
        }
    };
    tracing::warn!(%error, "refused a backup");
    let has = |part: &str| text.contains(part);
    if has("not enough disk space") {
        return NO_SPACE;
    }
    // Another copy of the file would not help.
    if has(restore::NOT_WRITTEN) {
        return ApiError::internal();
    }
    ApiError::unprocessable(if has("kept in the folder files") {
        WITHOUT_PICTURES
    } else if has("not a Gesso backup") || has("copy of a database") {
        "This is not a backup of Gesso. Choose the .tar.gz file you downloaded there."
    } else if has("newer Gesso") {
        "This backup comes from a newer version of Gesso. Install that version here first."
    } else if has("storage limit") {
        "The pictures and files in this backup are larger than the storage limit of this server."
    } else if has("nobody owns") {
        "Nobody owns the site in this backup, so nobody could sign in."
    } else {
        DAMAGED
    })
}

/// Unpack and look through the archive. Blocks for as long as that takes.
/// `live` is the database that it would take the place of.
pub(crate) async fn arrive(
    config: &Config,
    archive: &Path,
    live: &sqlx::SqlitePool,
) -> Result<Arrived, BackupError> {
    let staged = restore::arrive(config, archive).await?;
    let media = staged.media.unwrap_or_default();
    let pool = gesso_db::open::open(&Database::File(staged.database()), false).await?;
    gesso_db::open::migrate(&pool).await?;
    let from = gesso_db::meta::get(&pool, startup::ORIGIN).await?;
    let methods = gesso_db::two_factor::methods(&pool).await?;
    let mut owners = Vec::new();
    let people = gesso_db::users::list(&pool).await?;
    for user in people.iter().filter(|u| u.role == Role::Owner) {
        let how = methods.iter().find(|m| m.user_id == user.id);
        let has = gesso_db::passwords::hash_for(&pool, &user.id)
            .await?
            .is_some();
        owners.push(Owner {
            password: has && gesso_db::sso::may_sign_in_here(&pool, &user.id).await?,
            id: user.id.clone(),
            name: user.name.clone(),
            email: how.and_then(|m| m.email.clone()),
            two_factor: how.is_some_and(|m| m.two_factor),
        });
    }
    if owners.is_empty() {
        return Err(message("a site that nobody owns"));
    }
    let mut lost = staged.lost.clone();
    if staged.media.is_none() {
        lost.extend(missing_in(&pool, &config.media_dir()).await?);
    }
    let report = Report {
        id: gesso_core::content::new_id(),
        site: gesso_db::sites::first_name(&pool).await?,
        created_at: staged.created_at,
        people: people.len(),
        files: media.files,
        bytes: media.bytes,
        lost: Lost::of(&pool, &lost).await?,
        database_only: staged.media.is_none(),
        messages: messages_beside(&pool, live).await?,
        passkeys_work: from.as_deref().and_then(origin_host) == origin_host(&config.origin),
        passkeys: methods.iter().map(|m| m.passkeys).sum(),
        from,
        key: key(config, &pool, &staged.key()).await?,
        two_factor: methods.iter().filter(|m| m.two_factor).count(),
        owners,
    };
    pool.close().await;
    Ok(Arrived { staged, report })
}

/// Pictures and files that `pool` knows and the library in `media` does not have.
async fn missing_in(
    pool: &sqlx::SqlitePool,
    media: &Path,
) -> Result<Vec<String>, gesso_db::DbError> {
    let sql = "SELECT substr(id, 1, 2) || '/' || id || '.' || ext FROM media ORDER BY id";
    let mut known = sqlx::query_scalar::<_, String>(sql).fetch(pool);
    let mut gone = Vec::new();
    while let Some(path) = known.next().await.transpose()? {
        if !media.join(&path).is_file() {
            gone.push(path);
        }
    }
    Ok(gone)
}

/// Pictures and files that are missing or damaged, for people.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Lost {
    /// Several sizes of a picture are one.
    pub lost: usize,
    /// What the library calls the first of them.
    pub lost_names: Vec<String>,
}

impl Lost {
    /// Of the files at `paths`. One that `pool` does not know has its name on the
    /// disk.
    pub async fn of(pool: &sqlx::SqlitePool, paths: &[String]) -> Result<Self, gesso_db::DbError> {
        const NAMED: usize = 5;
        let files = paths
            .iter()
            .map(|path| path.rsplit('/').next().unwrap_or(path));
        let ids: std::collections::BTreeSet<&str> =
            files.map(|file| file.get(..64).unwrap_or(file)).collect();
        let mut lost_names = Vec::new();
        for id in ids.iter().take(NAMED) {
            let name = sqlx::query_scalar("SELECT original_name FROM media WHERE id = ?");
            let name: Option<String> = name.bind(id).fetch_optional(pool).await?;
            let name = name.filter(|name| !name.is_empty());
            lost_names.push(name.unwrap_or_else(|| (*id).to_owned()));
        }
        Ok(Self {
            lost: ids.len(),
            lost_names,
        })
    }
}

/// How many messages of visitors `live` has that are not in `backup`. Of another
/// site none of them is in it. Numbers are not enough: once an older backup was put
/// in place, they are given a second time.
async fn messages_beside(
    backup: &sqlx::SqlitePool,
    live: &sqlx::SqlitePool,
) -> Result<i64, gesso_db::DbError> {
    let sites = "SELECT id FROM sites ORDER BY id";
    let theirs: Vec<String> = sqlx::query_scalar(sites).fetch_all(backup).await?;
    let ours: Vec<String> = sqlx::query_scalar(sites).fetch_all(live).await?;
    if theirs != ours {
        let all = sqlx::query_scalar("SELECT count(*) FROM form_submissions");
        return Ok(all.fetch_one(live).await?);
    }
    type Row = (i64, String, i64);
    let rows = "SELECT id, form_id, created_at FROM form_submissions ORDER BY id";
    let mut theirs = sqlx::query_as::<_, Row>(rows).fetch(backup);
    let mut ours = sqlx::query_as::<_, Row>(rows).fetch(live);
    let mut kept = theirs.next().await.transpose()?;
    let mut count = 0;
    while let Some(row) = ours.next().await.transpose()? {
        while kept.as_ref().is_some_and(|kept| kept.0 < row.0) {
            kept = theirs.next().await.transpose()?;
        }
        count += i64::from(kept.as_ref() != Some(&row));
    }
    Ok(count)
}

/// Also leaves behind a key that came and opens nothing, or the one of this
/// server would have to make room for it.
async fn key(config: &Config, pool: &sqlx::SqlitePool, came: &Path) -> Result<Key, BackupError> {
    let (all, _) = secretbox::count(pool, None).await?;
    if all == 0 {
        return Ok(Key::Unused);
    }
    let mut useless = false;
    if let Ok(key) = secretbox::read_key(came) {
        let (_, lost) = secretbox::count(pool, key.expose()).await?;
        if lost == 0 {
            return Ok(Key::Here);
        }
        useless = lost == all;
    }
    let ours = match &config.secret {
        Some(key) => secretbox::count(pool, key.expose()).await?.1 == 0,
        None => false,
    };
    if useless || (ours && came.exists()) {
        std::fs::remove_file(came)?;
    }
    Ok(if ours { Key::Here } else { Key::Missing })
}

/// Why it cannot go on.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Stop {
    WrongKey,
    WhichOwner,
}

impl Stop {
    pub fn said(self) -> ApiError {
        ApiError::unprocessable(match self {
            Self::WrongKey => "This key does not open the saved passwords of this backup.",
            Self::WhichOwner => "Choose the owner who gets a new password.",
        })
    }
}

/// Make ready what [`arrive`] unpacked. `key` opens the saved passwords.
/// `owner` gets a one-time key for a new password, which is returned. The log in
/// the backup gets a line with the event and the name of who did it.
pub(crate) async fn settle(
    arrived: &mut Arrived,
    key: Option<&str>,
    owner: Option<&str>,
    (event, by): (&str, Option<&str>),
    ip: &str,
) -> Result<Result<Option<String>, Stop>, BackupError> {
    let report = &arrived.report;
    let who = match owner {
        Some(id) => match report.owners.iter().find(|o| o.id == id) {
            Some(owner) => Some(owner),
            None => return Ok(Err(Stop::WhichOwner)),
        },
        // Nobody could sign in and let the others in.
        None if !report.passkeys_work && !report.owners.iter().any(|o| o.password) => {
            return Ok(Err(Stop::WhichOwner))
        }
        None => None,
    };
    let database = Database::File(arrived.staged.database());
    let pool = gesso_db::open::open(&database, false).await?;
    let mut lost = report.key == Key::Missing;
    if let (true, Some(key)) = (lost, key.map(str::trim).filter(|k| !k.is_empty())) {
        if secretbox::count(&pool, Some(key)).await?.1 > 0 {
            pool.close().await;
            return Ok(Err(Stop::WrongKey));
        }
        let file = arrived.staged.key();
        // One that came along and does not open them.
        let _ = std::fs::remove_file(&file);
        secretbox::hand_over(&pool, key, &file).await?;
        lost = false;
    }
    let mut opened = None;
    if let Some(owner) = who {
        let raw = crate::auth::new_secret().map_err(|_| message("no entropy"))?;
        let now = gesso_db::now_ms();
        gesso_db::sso::exempt(&pool, &owner.id).await?;
        gesso_db::passwords::create_reset(
            &pool,
            Asked::Here,
            &owner.id,
            &crate::auth::hash_secret(&raw),
            // Nobody can check the codes of the app without the key.
            lost && owner.two_factor,
            now,
            now + RESET_MS,
        )
        .await?;
        opened = Some(raw);
    }
    let mut detail = match report.created_at {
        Some(at) => format!("backup from {}", crate::datadir::readable_time(at)),
        None => "backup".to_owned(),
    };
    if let Some(from) = &report.from {
        detail.push_str(&format!(" of {from}"));
    }
    detail.push_str(&format!(", {}", size(report.bytes)));
    if let Some(owner) = who {
        detail.push_str(&format!(", new password for {}", owner.name));
    }
    if let Some(by) = by {
        detail.push_str(&format!(", by {by}"));
    }
    let mut turn = gesso_db::turn(&pool).await?;
    gesso_db::audit::record(&mut *turn, event, None, None, Some(ip), Some(&detail)).await?;
    drop(turn);
    pool.close().await;
    arrived.report.key = if lost { Key::Missing } else { Key::Here };
    Ok(Ok(opened))
}

#[cfg(test)]
mod tests {
    use crate::backup::{restore::NOT_WRITTEN, BackupError};
    use crate::testkit::App;
    use axum::response::IntoResponse;

    /// Whoever reads that a backup is damaged throws it away.
    #[test]
    fn a_disk_that_fails_is_not_called_a_damaged_backup() {
        let status = |error| super::refused(&error).into_response().status().as_u16();
        let flush = format!("the unpacked backup {NOT_WRITTEN}: input/output error");
        assert_eq!(status(BackupError::Message(flush)), 500);
        #[cfg(unix)]
        assert_eq!(status(std::io::Error::from_raw_os_error(5).into()), 500);
        assert_eq!(
            status(BackupError::Damaged("the end is missing".into())),
            422
        );
    }

    #[tokio::test]
    async fn messages_with_the_number_of_another_one_are_counted() {
        let (kept, live) = (App::new().await, App::new().await);
        let put = |app: &App, at: i64| {
            let pool = app.pool.clone();
            async move {
                let mut on = pool.acquire().await.unwrap();
                let off = sqlx::query("PRAGMA foreign_keys = OFF");
                off.execute(&mut *on).await.unwrap();
                let sql = "INSERT INTO form_submissions (form_id, answers, created_at) VALUES ('f', '[]', ?)";
                sqlx::query(sql).bind(at).execute(&mut *on).await.unwrap();
            }
        };
        let count = || super::messages_beside(&kept.pool, &live.pool);
        for at in 1..=5 {
            put(&kept, at).await;
        }
        for at in 1..=3 {
            put(&live, at).await;
        }
        assert_eq!(count().await.unwrap(), 0);
        // An older backup was put in place, and visitors write again.
        for at in [100, 101, 102] {
            put(&live, at).await;
        }
        assert_eq!(count().await.unwrap(), 3);
        // One that was deleted here is none that goes.
        let gone = sqlx::query("DELETE FROM form_submissions WHERE id = 1");
        gone.execute(&live.pool).await.unwrap();
        assert_eq!(count().await.unwrap(), 3);
    }
}
