//! Owner-only editor routes for listing, creating, downloading, and verifying
//! backup archives. Restore stays on the CLI so a live process is never replaced
//! from the browser.

use super::{
    archive_path, backups_dir, list_stored, new_archive_id, prune_stored, verify_archive,
    BackupError, MAX_STORED_BACKUPS,
};
use crate::auth::AuthUser;
use crate::http::wire::Res;
use crate::http::{ApiError, AppState};
use axum::body::Body;
use axum::extract::multipart::{Multipart, MultipartError, MultipartRejection};
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::header::{self, HeaderValue};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use gesso_core::roles::Role;
use serde::Serialize;
use std::path::{Path as FsPath, PathBuf};
use tokio::io::AsyncWriteExt;
use tokio_util::io::ReaderStream;

const VERIFY_OVERHEAD: usize = 64 * 1024;
/// Largest archive accepted for the verify-only upload.
pub(super) const MAX_VERIFY_BYTES: usize = 256 * 1024 * 1024;

pub fn router() -> Router<AppState> {
    let cap = MAX_VERIFY_BYTES.saturating_add(VERIFY_OVERHEAD);
    Router::new()
        .route("/backups", get(list).post(create))
        .route("/backups/{id}", get(download))
        .route(
            "/backups/verify",
            post(verify).layer(DefaultBodyLimit::max(cap)),
        )
}

fn require_owner(user: &AuthUser) -> Res<()> {
    if user.0.role == Role::Owner {
        Ok(())
    } else {
        Err(ApiError::forbidden("owner required").into())
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BackupOut {
    id: String,
    filename: String,
    created_at: i64,
    bytes: u64,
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
    backups: Vec<BackupOut>,
    restore: RestoreOut,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct VerifyOut {
    ok: bool,
    created_at: i64,
    files: usize,
    bytes: u64,
}

fn restore_help(data_dir: &FsPath) -> RestoreOut {
    let dir = data_dir.display().to_string();
    RestoreOut {
        stop: "Stop Gesso before restoring. Restore replaces the data directory.",
        command: format!("gesso restore --data-dir {dir} ./gesso-<timestamp>.tar.gz"),
        data_dir: dir,
    }
}

fn to_out(row: super::StoredBackup) -> BackupOut {
    BackupOut {
        id: row.id,
        filename: row.filename,
        created_at: row.created_at,
        bytes: row.bytes,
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
        BackupError::Message(m) if m.contains("checksum") => {
            ApiError::unprocessable("archive checksum mismatch")
        }
        BackupError::Message(m) if m.contains("manifest") => {
            ApiError::unprocessable("archive manifest is not valid")
        }
        BackupError::Message(m) if m.contains("unsupported backup version") => {
            ApiError::unprocessable("unsupported backup version")
        }
        BackupError::Message(m)
            if m.contains("symlink") || m.contains("link") || m.contains("special file") =>
        {
            ApiError::unprocessable("archive contains a symlink or special file")
        }
        BackupError::Message(m)
            if m.contains("escapes")
                || m.contains("unexpected path")
                || m.contains("not valid") =>
        {
            ApiError::unprocessable("archive path is not allowed")
        }
        BackupError::Message(m) if m.contains("missing gesso.db") => {
            ApiError::unprocessable("archive is missing gesso.db")
        }
        BackupError::Message(m) if m.starts_with("archive:") => {
            ApiError::unprocessable("archive could not be read")
        }
        BackupError::Io(_) => ApiError::unprocessable("archive could not be read"),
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
    let backups = list_stored(&dir).map_err(map_err)?;
    Ok(Json(ListBody {
        backups: backups.into_iter().map(to_out).collect(),
        restore: restore_help(&state.config.data_dir),
    }))
}

async fn create(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> Res<(StatusCode, Json<BackupOut>)> {
    require_owner(&user)?;
    let slot = state
        .backup_slots
        .clone()
        .try_acquire_owned()
        .map_err(|_| ApiError::unavailable("a backup is already in progress"))?;
    let dir = backups_dir(&state.config);
    std::fs::create_dir_all(&dir).map_err(|_| ApiError::internal())?;
    super::restrict_dir(&dir).map_err(|_| ApiError::internal())?;
    let id = unique_id(&dir);
    let path = dir.join(format!("{id}.tar.gz"));
    let result = super::backup(&state.config, &path).await;
    drop(slot);
    result.map_err(map_err)?;
    prune_stored(&dir, MAX_STORED_BACKUPS).map_err(map_err)?;
    let meta = std::fs::metadata(&path).map_err(|_| ApiError::internal())?;
    let created_at = id
        .strip_prefix("gesso-")
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(gesso_db::now_ms);
    Ok((
        StatusCode::CREATED,
        Json(BackupOut {
            filename: format!("{id}.tar.gz"),
            id,
            created_at,
            bytes: meta.len(),
        }),
    ))
}

fn unique_id(dir: &FsPath) -> String {
    let mut now = gesso_db::now_ms();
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
        return ApiError::forbidden("owner required").into_response();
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
    let filename = format!("{id}.tar.gz");
    let mut res = Response::new(Body::from_stream(ReaderStream::new(file)));
    let headers = res.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/gzip"),
    );
    headers.insert(header::CONTENT_LENGTH, meta.len().into());
    if let Ok(disp) = HeaderValue::from_str(&format!("attachment; filename=\"{filename}\"")) {
        headers.insert(header::CONTENT_DISPOSITION, disp);
    }
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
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
        .map_err(|_| ApiError::unavailable("a backup is already in progress"))?;
    let mut mp = multipart.map_err(|_| ApiError::bad_request("expected a multipart upload"))?;
    let dir = backups_dir(&state.config);
    std::fs::create_dir_all(&dir).map_err(|_| ApiError::internal())?;
    let staging = spool_path(&dir).map_err(|_| ApiError::internal())?;
    let result = save_archive(&mut mp, &staging).await;
    let verified = match result {
        Ok(()) => tokio::task::spawn_blocking({
            let staging = staging.clone();
            move || verify_archive(&staging)
        })
        .await
        .map_err(|_| ApiError::internal())?,
        Err(e) => {
            let _ = std::fs::remove_file(&staging);
            drop(slot);
            return Err(e.into());
        }
    };
    let _ = std::fs::remove_file(&staging);
    drop(slot);
    let report = verified.map_err(map_err)?;
    Ok(Json(VerifyOut {
        ok: true,
        created_at: report.created_at,
        files: report.files,
        bytes: report.bytes,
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
                drop(file);
                let _ = std::fs::remove_file(dest);
                return Err(ApiError::payload_too_large());
            }
            file.write_all(&chunk)
                .await
                .map_err(|_| ApiError::internal())?;
        }
    }
    file.flush().await.map_err(|_| ApiError::internal())?;
    if !found {
        drop(file);
        let _ = std::fs::remove_file(dest);
        return Err(ApiError::bad_request("a `file` part is required"));
    }
    if written < 16 {
        drop(file);
        let _ = std::fs::remove_file(dest);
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
