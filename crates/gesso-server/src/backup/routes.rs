//! Owner-only editor routes for listing, creating, downloading, and verifying
//! backup archives. [`super::here`] puts one in place.

use super::{
    archive_path, backups_dir, list_stored, new_archive_id, prune_stored, shelf, verify_archive,
    BackupError, RemoveOnDrop, DAMAGED, NO_SPACE, WITHOUT_PICTURES,
};
use crate::auth::AuthUser;
use crate::auth::Proof;
use crate::config::Config;
use crate::host::health::LAST_BACKUP;
use crate::host::moving;
use crate::host::switch::Stopped;
use crate::http::wire::{Res, Wire};
use crate::http::{ApiError, AppState, ClientIp};
use axum::body::Body;
use axum::extract::multipart::{Multipart, MultipartError, MultipartRejection};
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::header::{self, HeaderMap, HeaderValue};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use gesso_core::roles::Permission;
use gesso_db::sessions::Asked;
use serde::Serialize;
use std::path::{Path as FsPath, PathBuf};
use std::sync::Arc;
use tokio::io::AsyncWriteExt;
use tokio_util::io::ReaderStream;

const VERIFY_OVERHEAD: usize = 64 * 1024;
/// Largest archive accepted for the verify-only upload.
pub(super) const MAX_VERIFY_BYTES: usize = 256 * 1024 * 1024;

pub fn router() -> Router<AppState> {
    let cap = MAX_VERIFY_BYTES.saturating_add(VERIFY_OVERHEAD);
    Router::new()
        .route("/backups", get(list).post(create))
        .route("/backups/with-key", post(create_with_key))
        .route("/backups/{id}", get(download))
        .route(
            "/backups/verify",
            post(verify).layer(DefaultBodyLimit::max(cap)),
        )
        .merge(super::here::router())
        .merge(super::nightly::router())
}

pub(super) fn require_owner(user: &AuthUser) -> Res<()> {
    Ok(user.require(Permission::ManageSettings)?)
}

/// Packing takes a while, and so can the way here. Whoever is no owner any
/// more by now gets nothing.
async fn record(
    state: &AppState,
    event: &str,
    user: &AuthUser,
    backup: &str,
) -> Result<(), ApiError> {
    let tx = user.begin(&state.pool).await?;
    record_in(tx, event, user, backup).await
}

async fn record_in(
    mut tx: gesso_db::Tx,
    event: &str,
    user: &AuthUser,
    backup: &str,
) -> Result<(), ApiError> {
    let actor = Some(user.0.user_id.as_str());
    gesso_db::audit::record(&mut *tx, event, actor, None, None, Some(backup)).await?;
    tx.commit().await.map_err(gesso_db::DbError::from)?;
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct BackupOut {
    pub id: String,
    filename: String,
    created_at: i64,
    bytes: u64,
    /// Whoever has it can read the saved passwords.
    with_key: bool,
    /// The server made it by itself.
    nightly: bool,
    /// The pictures and files are not in it.
    database_only: bool,
    /// Belongs to it and is not on this server any more.
    #[serde(flatten)]
    lost: moving::Lost,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RestoreOut {
    stop: &'static str,
    command: String,
    data_dir: String,
}

#[derive(Serialize)]
struct ListBody {
    /// How many stay here.
    keep: u32,
    backups: Vec<BackupOut>,
    nightly: super::nightly::Nightly,
    restore: RestoreOut,
    /// Another one after each start, so that the editor notices it.
    run: String,
    /// Why a backup that somebody restored is not in place.
    problem: Option<&'static str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct VerifyOut {
    ok: bool,
    created_at: i64,
    files: usize,
    bytes: u64,
    /// The rest of it can be put in place.
    #[serde(flatten)]
    lost: moving::Lost,
    database_only: bool,
}

/// `newest` is the latest backup kept on this server, so that the command
/// works as it is shown.
fn restore_help(config: &Config, newest: Option<&FsPath>) -> RestoreOut {
    let shown = |path: &FsPath| {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        path.display().to_string()
    };
    let dir = shown(&config.data_dir);
    let mut command = format!("gesso restore --data-dir {}", sh_single_quote(&dir));
    // Without this the command would replace another file than the live one.
    if let Some(url) = config.database_url.as_deref() {
        let usual = shown(&config.data_dir.join("gesso.db"));
        if config.database().file().map(|f| shown(&f)) != Some(usual) {
            command.push_str(&format!(" --database-url {}", sh_single_quote(url)));
        }
    }
    command.push(' ');
    command.push_str(&newest.map_or_else(
        || "./gesso-<timestamp>.tar.gz".to_owned(),
        |path| sh_single_quote(&shown(path)),
    ));
    RestoreOut {
        stop: "Stop Gesso, run this command, then start Gesso again. It replaces the database and the media library. The replaced data moves to a dated pre-restore folder; backups and other files stay where they are.",
        command,
        data_dir: dir,
    }
}

/// POSIX single-quote so a data dir with spaces or quotes pastes into a shell.
fn sh_single_quote(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('\'');
    for part in value.split('\'') {
        if out.len() > 1 {
            out.push_str("'\\''");
        }
        out.push_str(part);
    }
    out.push('\'');
    out
}

pub(super) fn busy() -> ApiError {
    ApiError::unavailable("a backup is already in progress")
}

pub(super) fn join<T>(
    r: Result<Result<T, BackupError>, tokio::task::JoinError>,
) -> Result<T, ApiError> {
    r.map_err(|_| ApiError::internal())?.map_err(map_err)
}

fn to_out(row: super::StoredBackup) -> BackupOut {
    BackupOut {
        id: row.id,
        filename: row.filename,
        created_at: row.created_at,
        bytes: row.bytes,
        with_key: row.with_key,
        nightly: row.nightly,
        database_only: false,
        lost: moving::Lost::default(),
    }
}

fn map_err(err: BackupError) -> ApiError {
    match &err {
        BackupError::Message(m) if m.contains("in-memory") => {
            ApiError::bad_request("backup needs a SQLite file")
        }
        BackupError::Message(m) if m.contains("no database") => {
            ApiError::bad_request("database file is missing")
        }
        BackupError::Message(m) if m.contains("already exists") => {
            ApiError::conflict("backup already exists")
        }
        BackupError::Message(m) if m.contains("does not know") => {
            ApiError::unprocessable("unsupported backup version")
        }
        BackupError::Message(m)
            if m.contains(" is full") || m.contains("not enough disk space") =>
        {
            NO_SPACE
        }
        BackupError::Message(m) if m.contains("kept in the folder files") => {
            ApiError::unprocessable(WITHOUT_PICTURES)
        }
        BackupError::Damaged(why) => {
            tracing::warn!(why, "a backup is damaged");
            ApiError::unprocessable(DAMAGED)
        }
        other => {
            tracing::warn!(error = %other, "backup failed");
            ApiError::internal()
        }
    }
}

async fn list(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> Res<Json<ListBody>> {
    require_owner(&user)?;
    let dir = backups_dir(&state.config);
    let stored = dir.clone();
    let found = join(
        tokio::task::spawn_blocking(move || {
            let found = list_stored(&stored)?.into_iter().map(to_out);
            let mut found: Vec<_> = found.map(|one| (one, Vec::new())).collect();
            let place = |one: &BackupOut| stored.join(&one.filename);
            for (one, _) in &mut found {
                let Some(head) = shelf::head(&place(one)) else {
                    continue;
                };
                // With the pictures that are kept beside it, as somebody gets it.
                one.bytes += head.beside.bytes;
                one.database_only = head.database_only;
            }
            let nights = |(one, _): &(BackupOut, _)| one.nightly;
            let paths = found.iter().filter(|one| nights(one));
            let paths: Vec<_> = paths.map(|(one, _)| place(one)).collect();
            // On a full disk there is no room for the lists, and still for this one.
            match shelf::lost_of(&stored, &paths) {
                Ok(lost) => {
                    let nights = found.iter_mut().filter(|one| nights(one));
                    for ((_, gone), lost) in nights.zip(lost) {
                        *gone = lost;
                    }
                }
                Err(error) => tracing::warn!(%error, "could not look for lost pictures"),
            }
            Ok(found)
        })
        .await,
    )?;
    let mut backups = Vec::new();
    for (mut one, gone) in found {
        one.lost = moving::Lost::of(&state.pool, &gone).await?;
        backups.push(one);
    }
    let newest = backups.first().and_then(|b| archive_path(&dir, &b.id));
    let mut nightly = super::nightly::told(&state).await?;
    // Also right after a restore, when the database knows an older state.
    if let Some(last) = backups.iter().find(|b| b.nightly) {
        nightly.without_pictures = last.database_only;
    }
    Ok(Json(ListBody {
        keep: state.config.host.backups_keep,
        backups,
        nightly,
        restore: restore_help(&state.config, newest.as_deref()),
        run: state.run.to_string(),
        problem: state.config.handed.problem,
    }))
}

async fn create(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> Res<(StatusCode, Json<BackupOut>)> {
    make(&state, &user, false).await
}

/// A backup that opens the saved passwords wherever it goes, for moving to
/// another server. So whoever asks proves again that it is them.
async fn create_with_key(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Wire(proof): Wire<Proof>,
) -> Result<(StatusCode, Json<BackupOut>), Response> {
    require_owner(&user).map_err(IntoResponse::into_response)?;
    crate::auth::prove(&state, &user.0.user_id, ip, &headers, proof).await?;
    make(&state, &user, true)
        .await
        .map_err(IntoResponse::into_response)
}

async fn make(
    state: &AppState,
    user: &AuthUser,
    with_key: bool,
) -> Res<(StatusCode, Json<BackupOut>)> {
    let made = pack(state, user, with_key, true).await?;
    Ok((StatusCode::CREATED, Json(made)))
}

/// `prune` makes room for it: the oldest go.
pub(super) async fn pack(
    state: &AppState,
    user: &AuthUser,
    with_key: bool,
    prune: bool,
) -> Res<BackupOut> {
    let made = produce(state, user, with_key, prune, true).await?;
    record(state, "backup.create", user, &made.id).await?;
    Ok(made)
}

/// The backup of what is here before another one takes its place. Without the
/// `pictures` when they stay where they are.
pub(super) async fn pack_before(
    state: &AppState,
    user: &AuthUser,
    stopped: &Stopped,
    pictures: bool,
) -> Res<BackupOut> {
    let made = produce(state, user, false, false, pictures).await?;
    let mut tx = stopped.begin(&state.pool).await?;
    Asked::By(&user.0).still_in(&mut tx).await?;
    let now = made.created_at.to_string();
    gesso_db::meta::set(&mut *tx, LAST_BACKUP, Some(&now)).await?;
    record_in(tx, "backup.create", user, &made.id).await?;
    Ok(made)
}

async fn produce(
    state: &AppState,
    user: &AuthUser,
    with_key: bool,
    prune: bool,
    pictures: bool,
) -> Res<BackupOut> {
    require_owner(user)?;
    let slot = state
        .backup_slots
        .clone()
        .try_acquire_owned()
        .map_err(|_| busy())?;
    let config = Arc::clone(&state.config);
    let handle = tokio::runtime::Handle::current();
    // Hold the slot on the blocking worker so a cancelled/timed-out request
    // cannot start a second VACUUM while this one is still packing.
    Ok(join(
        tokio::task::spawn_blocking(move || {
            let _slot = slot;
            snapshot(&handle, &config, with_key, prune, pictures)
        })
        .await,
    )?)
}

fn snapshot(
    handle: &tokio::runtime::Handle,
    config: &Config,
    with_key: bool,
    prune: bool,
    pictures: bool,
) -> Result<BackupOut, BackupError> {
    let dir = backups_dir(config);
    let id = unique_id(&dir, with_key);
    let path = dir.join(format!("{id}.tar.gz"));
    std::fs::create_dir_all(&dir)
        .and_then(|()| super::restrict_dir(&dir))
        .map_err(|e| super::on_full(e.into(), &path))?;
    handle.block_on(super::write_backup(config, &path, with_key, pictures))?;
    if prune {
        prune_stored(&dir, &id, config.host.backups_keep as usize)?;
    }
    let meta = std::fs::metadata(&path)?;
    let name = format!("{id}{}", super::ARCHIVE_SUFFIX);
    let created_at = super::parse_archive_name(&name).map_or_else(gesso_db::now_ms, |(_, at)| at);
    Ok(BackupOut {
        filename: format!("{id}.tar.gz"),
        id,
        created_at,
        bytes: meta.len(),
        with_key,
        nightly: false,
        database_only: !pictures,
        lost: moving::Lost::default(),
    })
}

fn unique_id(dir: &FsPath, with_key: bool) -> String {
    let mut now = gesso_db::now_ms();
    let new_archive_id = |now| {
        let end = if with_key { super::WITH_KEY } else { "" };
        format!("{}{end}", new_archive_id(now))
    };
    for _ in 0..8 {
        let id = new_archive_id(now);
        if !dir.join(format!("{id}.tar.gz")).exists() {
            return id;
        }
        now = now.saturating_add(1);
    }
    new_archive_id(now)
}

async fn download(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<String>,
) -> Response {
    if require_owner(&user).is_err() {
        return ApiError::not_allowed().into_response();
    }
    let dir = backups_dir(&state.config);
    let Some(path) = archive_path(&dir, &id) else {
        return ApiError::not_found().into_response();
    };
    let Ok(file) = tokio::fs::File::open(&path).await else {
        return ApiError::not_found().into_response();
    };
    let Ok(meta) = file.metadata().await else {
        return ApiError::not_found().into_response();
    };
    if !meta.is_file() {
        return ApiError::not_found().into_response();
    }
    // The file holds every account and draft, so a copy that leaves is recorded.
    if let Err(error) = record(&state, "backup.download", &user, &id).await {
        return error.into_response();
    }
    // What leaves this server is whole, and has the name of such a one.
    let whole = id.strip_suffix(super::NIGHTLY);
    let filename = format!("{}.tar.gz", whole.unwrap_or(&id));
    let mut res = Response::new(match whole {
        Some(_) => whole_body(path),
        None => Body::from_stream(ReaderStream::new(file)),
    });
    let headers = res.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/gzip"),
    );
    if whole.is_none() {
        headers.insert(header::CONTENT_LENGTH, meta.len().into());
    }
    if let Ok(disp) = HeaderValue::from_str(&format!("attachment; filename=\"{filename}\"")) {
        headers.insert(header::CONTENT_DISPOSITION, disp);
    }
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

/// A nightly backup with its pictures, put together while it is sent.
fn whole_body(archive: PathBuf) -> Body {
    let (to, from) = tokio::sync::mpsc::channel(4);
    tokio::task::spawn_blocking(move || {
        let mut out = std::io::BufWriter::with_capacity(PIECE, Sender(to.clone()));
        let done = shelf::write_whole(&archive, &mut out);
        let done = done.and_then(|()| Ok(std::io::Write::flush(&mut out)?));
        // Whoever left gets nothing more, and so does the buffer.
        drop(out.into_parts());
        if let Err(error) = done {
            if !to.is_closed() {
                tracing::warn!(%error, "could not send a nightly backup");
                // The browser says that the download failed.
                let _ = to.blocking_send(Err(std::io::Error::other("incomplete")));
            }
        }
    });
    Body::from_stream(tokio_stream::wrappers::ReceiverStream::new(from))
}

const PIECE: usize = 64 * 1024;

struct Sender(tokio::sync::mpsc::Sender<std::io::Result<axum::body::Bytes>>);

impl std::io::Write for Sender {
    fn write(&mut self, piece: &[u8]) -> std::io::Result<usize> {
        let sent = self
            .0
            .blocking_send(Ok(axum::body::Bytes::copy_from_slice(piece)));
        sent.map_err(|_| std::io::ErrorKind::BrokenPipe)?;
        Ok(piece.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

async fn verify(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    multipart: Result<Multipart, MultipartRejection>,
) -> Res<Json<VerifyOut>> {
    require_owner(&user)?;
    let slot = state
        .backup_slots
        .clone()
        .try_acquire_owned()
        .map_err(|_| busy())?;
    let mut mp = multipart.map_err(|_| ApiError::bad_request("expected a multipart upload"))?;
    let dir = backups_dir(&state.config);
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|_| ApiError::internal())?;
    let staged = RemoveOnDrop(spool_path(&dir).map_err(|_| ApiError::internal())?);
    save_archive(&mut mp, &staged.0).await?;
    let path = staged.0.clone();
    let report = join(
        tokio::task::spawn_blocking(move || {
            let _slot = slot;
            let _staged = staged;
            verify_archive(&path)
        })
        .await,
    )?;
    Ok(Json(VerifyOut {
        ok: true,
        created_at: report.created_at,
        files: report.files,
        bytes: report.bytes,
        lost: moving::Lost::of(&state.pool, &report.lost).await?,
        database_only: report.database_only,
    }))
}

fn spool_path(dir: &FsPath) -> Result<PathBuf, BackupError> {
    let mut raw = [0u8; 8];
    getrandom::fill(&mut raw).map_err(|_| BackupError::Message("no entropy".into()))?;
    let suffix: String = raw.iter().map(|b| format!("{b:02x}")).collect();
    Ok(dir.join(format!(".gesso-verifyup-{suffix}.tar.gz")))
}

async fn save_archive(mp: &mut Multipart, dest: &FsPath) -> Result<(), ApiError> {
    let mut file = tokio::fs::File::create(dest)
        .await
        .map_err(|_| ApiError::internal())?;
    let mut found = false;
    let mut written = 0usize;
    while let Some(mut field) = mp.next_field().await.map_err(multipart_err)? {
        if field.name() != Some("file") && field.name() != Some("archive") {
            continue;
        }
        found = true;
        while let Some(chunk) = field.chunk().await.map_err(multipart_err)? {
            written = written.saturating_add(chunk.len());
            if written > MAX_VERIFY_BYTES {
                return Err(ApiError::payload_too_large());
            }
            file.write_all(&chunk)
                .await
                .map_err(|_| ApiError::internal())?;
        }
    }
    file.flush().await.map_err(|_| ApiError::internal())?;
    if !found {
        return Err(ApiError::bad_request("a `file` part is required"));
    }
    if written < 16 {
        return Err(ApiError::bad_request("archive is empty"));
    }
    Ok(())
}

fn multipart_err(e: MultipartError) -> ApiError {
    if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
        ApiError::payload_too_large()
    } else {
        ApiError::bad_request("malformed multipart body")
    }
}

#[cfg(test)]
mod quote_and_drop_tests {
    use super::*;
    use std::fs;

    // On Windows a folder like these gets the letter of a drive.
    #[cfg(unix)]
    #[test]
    fn restore_command_quotes_spaces_and_apostrophes() {
        let config = |dir: &str, url: Option<&str>| Config {
            data_dir: dir.into(),
            database_url: url.map(str::to_owned),
            ..crate::config::test_config()
        };
        let spaced = restore_help(&config("/srv/My Site/data", None), None);
        assert_eq!(
            spaced.command,
            "gesso restore --data-dir '/srv/My Site/data' ./gesso-<timestamp>.tar.gz"
        );
        let quoted = restore_help(
            &config("/data/o'reilly", None),
            Some(FsPath::new("/data/o'reilly/backups/gesso-9.tar.gz")),
        );
        assert_eq!(
            quoted.command,
            "gesso restore --data-dir '/data/o'\\''reilly' '/data/o'\\''reilly/backups/gesso-9.tar.gz'"
        );
        let usual = restore_help(&config("/data", Some("sqlite:///data/gesso.db")), None);
        assert!(!usual.command.contains("--database-url"));
        let elsewhere = restore_help(&config("/data", Some("sqlite:///db/live.db")), None);
        assert!(elsewhere
            .command
            .contains(" --database-url 'sqlite:///db/live.db' "));
        assert_eq!(sh_single_quote(""), "''");
    }

    #[test]
    fn staged_upload_drop_removes_the_file() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join(".gesso-verifyup-aa.tar.gz");
        fs::write(&path, b"partial").unwrap();
        {
            let _guard = RemoveOnDrop(path.clone());
            assert!(path.exists());
        }
        assert!(!path.exists());
    }
}
