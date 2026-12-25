//! The first screen can take a whole site from another server instead of
//! starting a new one. Whoever may create the first owner may do this too.

use super::{
    check_lock, header, internal, json, presented_setup_token, require_setup_token, users,
    ApiError, AppState, Caller, ClientIp, Deserialize, HeaderMap, IntoResponse, Json, Reply,
    Request, Requester, Res, Response, State, StatusCode, Wire, WireBody,
};
use crate::backup::{BackupError, RemoveOnDrop};
use crate::host::leave::Next;
use crate::host::moving::{self, Arrived, Stop};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio_stream::StreamExt;

/// An upload that says nothing for this long has ended.
const IDLE: Duration = Duration::from_secs(60);
/// What nobody decided about is deleted again.
const WAITS: Duration = Duration::from_secs(60 * 60);

/// The site that waits for a yes. Locked while one is on its way.
pub(crate) type Waiting = Arc<tokio::sync::Mutex<Option<Arrived>>>;

/// Only while nobody owns this server.
async fn may(
    state: &AppState,
    from: Requester,
    ip: std::net::IpAddr,
    token: Option<&str>,
) -> Res<()> {
    check_lock(state, &Caller::address(ip))?;
    require_setup_token(state, from, ip, token).await?;
    if users::count(&state.pool).await? > 0 {
        return Err(ApiError::conflict("already set up").into());
    }
    Ok(())
}

fn busy() -> Reply {
    ApiError::conflict("Another backup is on its way to this server.").into()
}

/// The body is the archive.
pub(super) async fn bring(
    State(state): State<AppState>,
    from: Requester,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    request: Request,
) -> Res<Response> {
    may(&state, from, ip, presented_setup_token(&headers, None)).await?;
    let mut waiting = state
        .auth
        .arrived
        .clone()
        .try_lock_owned()
        .map_err(|_| busy())?;
    // The one before makes room.
    *waiting = None;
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
    drop(file);
    let config = state.config.clone();
    let here = tokio::runtime::Handle::current();
    let arrived = tokio::task::spawn_blocking(move || {
        let archive = archive;
        here.block_on(moving::arrive(&config, &archive.0))
    })
    .await
    .map_err(internal)?
    .map_err(|error| refused(&error))?;
    let answer = Json(&arrived.report).into_response();
    let id = arrived.report.id.clone();
    *waiting = Some(arrived);
    drop(waiting);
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

const NO_SPACE: ApiError =
    ApiError::insufficient_storage("There is not enough space on this server for this backup.");

fn refused(error: &BackupError) -> ApiError {
    let BackupError::Message(text) = error else {
        tracing::error!(%error, "could not look through a backup");
        return ApiError::unprocessable(DAMAGED);
    };
    tracing::warn!(%error, "refused a backup");
    let has = |part: &str| text.contains(part);
    if has("not enough disk space") {
        return NO_SPACE;
    }
    ApiError::unprocessable(if has("not a Gesso backup") || has("copy of a database") {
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

const DAMAGED: &str =
    "This backup is damaged or incomplete. Download it again, or choose another one.";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Settle {
    id: String,
    /// The key of the other server, when it did not come along.
    key: Option<String>,
    /// The owner who gets a one-time key for a new password.
    owner: Option<String>,
    setup_token: Option<String>,
}

impl WireBody for Settle {
    const MAX_BYTES: usize = 4 * 1024;

    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

pub(super) async fn settle(
    State(state): State<AppState>,
    from: Requester,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Wire(body): Wire<Settle>,
) -> Res<Response> {
    let token = presented_setup_token(&headers, body.setup_token.as_deref());
    may(&state, from, ip, token).await?;
    let mut waiting = state
        .auth
        .arrived
        .clone()
        .try_lock_owned()
        .map_err(|_| busy())?;
    let Some(arrived) = waiting.as_mut().filter(|a| a.report.id == body.id) else {
        return Err(
            ApiError::missing("This backup is not here any more. Choose the file again.").into(),
        );
    };
    let ip = ip.to_string();
    let done = moving::settle(arrived, body.key.as_deref(), body.owner.as_deref(), &ip)
        .await
        .map_err(internal)?;
    let reset = done.map_err(|stop| {
        ApiError::unprocessable(match stop {
            Stop::WrongKey => "This key does not open the saved passwords of this backup.",
            Stop::WhichOwner => "Choose the owner who gets a new password.",
        })
    })?;
    let next = waiting
        .take()
        .map(|arrived| Next::Install(Box::new(arrived)));
    if !next.is_some_and(|next| state.leaving.leave(next)) {
        return Err(busy());
    }
    let answer = Json(json!({ "resetKey": reset }));
    Ok((
        StatusCode::ACCEPTED,
        [(header::CACHE_CONTROL, "no-store")],
        answer,
    )
        .into_response())
}
