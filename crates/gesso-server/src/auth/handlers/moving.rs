//! The first screen can take a whole site from another server instead of
//! starting a new one. Whoever may create the first owner may do this too.

use super::{
    check_lock, header, internal, json, presented_setup_token, require_setup_token, users,
    ApiError, AppState, Caller, ClientIp, Deserialize, HeaderMap, IntoResponse, Json, Request,
    Requester, Res, Response, State, StatusCode, Wire, WireBody,
};
use crate::host::leave::Next;
use crate::host::moving::{self, Stop};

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

/// The body is the archive.
pub(super) async fn bring(
    State(state): State<AppState>,
    from: Requester,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    request: Request,
) -> Res<Response> {
    may(&state, from, ip, presented_setup_token(&headers, None)).await?;
    let mut waiting = moving::waiting(&state)?;
    // The one before makes room.
    *waiting = None;
    let archive = moving::receive(&state, request).await?;
    let path = archive.0.clone();
    Ok(moving::look(&state, waiting, path, Some(archive)).await?)
}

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
    let mut waiting = moving::waiting(&state)?;
    let arrived = moving::found(&mut waiting, &body.id)?;
    let ip = ip.to_string();
    let (key, owner) = (body.key.as_deref(), body.owner.as_deref());
    let reset = moving::settle(arrived, key, owner, (moving::MOVED, None), &ip)
        .await
        .map_err(internal)?
        .map_err(Stop::said)?;
    let next = waiting
        .take()
        .map(|arrived| Next::Install(Box::new(arrived), None));
    if !next.is_some_and(|next| state.leaving.leave(next)) {
        return Err(moving::busy().into());
    }
    let answer = Json(json!({ "resetKey": reset }));
    Ok((
        StatusCode::ACCEPTED,
        [(header::CACHE_CONTROL, "no-store")],
        answer,
    )
        .into_response())
}
