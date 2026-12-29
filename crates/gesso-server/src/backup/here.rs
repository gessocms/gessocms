//! Put a backup in place of the site that runs, from the editor. The work is
//! that of `gesso restore`: the archive is unpacked and checked beside the live
//! files, and only once the server has stopped are they exchanged, one rename
//! each, with a note that lets the next start finish what was cut short. When
//! the server does not start with the backup, what was here comes back.
//!
//! What was here is kept twice: as a new backup in the list, and in the folder
//! that every restore leaves behind.

use super::routes::{pack_before, require_owner};
use super::{archive_path, backups_dir};
use crate::auth::{AuthUser, Proof};
use crate::host::leave::Next;
use crate::host::moving::{self, Stop};
use crate::host::switch::Stopped;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Extension, Json, Router};
use serde::Deserialize;
use serde_json::json;

pub(super) fn router() -> Router<AppState> {
    Router::new()
        .route("/backups/restore", post(restore))
        .route("/backups/restore/look", post(look))
}

/// A file from the computer of whoever restores can be as large as the site.
pub(crate) fn upload_router() -> Router<AppState> {
    Router::new().route(
        "/backups/restore/file",
        post(bring).layer(DefaultBodyLimit::disable()),
    )
}

/// An owner, on a server that keeps its site in files. Whoever runs the server
/// may have closed it to changes, which no owner can turn back.
fn may(state: &AppState, user: &AuthUser) -> Res<()> {
    require_owner(user)?;
    if state.config.database().file().is_none() {
        return Err(ApiError::bad_request("the database is not a file").into());
    }
    if state.switch.held_by_host() {
        return Err(ApiError::conflict(
            "Whoever runs this server has closed it to changes. Nothing can be restored meanwhile.",
        )
        .into());
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Look {
    /// One of the list.
    backup: String,
}

impl WireBody for Look {
    const MAX_BYTES: usize = 1024;

    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

/// What is in a backup that is on this server.
async fn look(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Wire(body): Wire<Look>,
) -> Res<Response> {
    may(&state, &user)?;
    let path = archive_path(&backups_dir(&state.config), &body.backup)
        .filter(|path| path.is_file())
        .ok_or(ApiError::missing("This backup is not here any more."))?;
    // Nobody removes it or its pictures while it is unpacked.
    let kept = state.backup_slots.clone().try_acquire_owned();
    let kept = kept.map_err(|_| super::routes::busy())?;
    let mut slot = moving::waiting(&state)?;
    *slot = None;
    Ok(moving::look(&state, slot, path, kept).await?)
}

/// The body is the archive.
async fn bring(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    request: Request,
) -> Res<Response> {
    may(&state, &user)?;
    let mut slot = moving::waiting(&state)?;
    *slot = None;
    let archive = moving::receive(&state, request).await?;
    let path = archive.0.clone();
    Ok(moving::look(&state, slot, path, archive).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Restore {
    /// From the answer that said what is in it.
    id: String,
    /// The key of the server that made it, when this one has another.
    key: Option<String>,
    /// The owner who gets a one-time key for a new password.
    owner: Option<String>,
    proof: Proof,
}

impl WireBody for Restore {
    const MAX_BYTES: usize = 16 * 1024;

    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

async fn restore(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Wire(body): Wire<Restore>,
) -> Result<Response, Response> {
    let plain = |e: Fail| e.into_response();
    may(&state, &user).map_err(plain)?;
    crate::auth::prove(&state, &user.0.user_id, ip, &headers, body.proof).await?;
    // Still an owner, after all that.
    drop(user.begin(&state.pool).await.map_err(|e| plain(e.into()))?);
    let mut slot = moving::waiting(&state).map_err(IntoResponse::into_response)?;
    let arrived = moving::found(&mut slot, &body.id).map_err(IntoResponse::into_response)?;
    // What is not replaced needs no second copy.
    let pictures = arrived.staged.media.is_some();
    let (key, owner) = (body.key.as_deref(), body.owner.as_deref());
    let by = (moving::RESTORED, Some(user.0.name.as_str()));
    let reset = moving::settle(arrived, key, owner, by, &ip.to_string())
        .await
        .map_err(|error| {
            tracing::error!(%error, "could not make a backup ready");
            ApiError::internal().into_response()
        })?
        .map_err(|stop| Stop::said(stop).into_response())?;
    // Nobody changes anything from here on, or it would be answered as saved and
    // be in neither of the two.
    let last = user.begin(&state.pool).await.map_err(|e| plain(e.into()))?;
    let stopped = Stopped::after(&state, last).await;
    let stopped = stopped.map_err(|e| plain(e.into()))?;
    // The state to come back to. Nothing was touched if there is no room for it.
    let kept = pack_before(&state, &user, &stopped, pictures)
        .await
        .map_err(plain)?;
    let next = slot.take();
    let next = next.map(|arrived| Next::Install(Box::new(arrived), Some(stopped)));
    if !next.is_some_and(|next| state.leaving.leave(next)) {
        return Err(moving::busy().into_response());
    }
    tracing::warn!(user = user.0.user_id, "an owner restores a backup");
    let answer = Json(json!({
        "resetKey": reset,
        "kept": kept.id,
        "run": &*state.run,
    }));
    Ok((
        StatusCode::ACCEPTED,
        [(header::CACHE_CONTROL, "no-store")],
        answer,
    )
        .into_response())
}
