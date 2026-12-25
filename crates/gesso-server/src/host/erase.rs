//! "Delete everything" in the editor. The work itself is in
//! [`crate::backup::erase`], once the server is out of the way.

use super::leave::Next;
use crate::auth::{AuthUser, Proof};
use crate::config::Secret;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use axum::extract::State;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Extension, Json, Router};
use gesso_core::roles::Permission;
use serde::Deserialize;
use serde_json::json;

pub(crate) fn router() -> Router<AppState> {
    Router::new().route("/erase", post(erase))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Erase {
    /// The name of the site, typed by whoever deletes it.
    name: String,
    proof: Proof,
}

impl WireBody for Erase {
    const MAX_BYTES: usize = 16 * 1024;

    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

async fn erase(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Wire(body): Wire<Erase>,
) -> Result<Response, Response> {
    let plain = |e: Fail| e.into_response();
    user.require(Permission::ManageSettings)
        .map_err(IntoResponse::into_response)?;
    let name = gesso_db::sites::first_name(&state.pool)
        .await
        .map_err(|e| plain(e.into()))?
        .unwrap_or_default();
    if body.name.trim() != name.trim() {
        let wrong = "This is not the name of the site. Nothing was deleted.";
        return Err(plain(Fail::field("name", wrong)));
    }
    if state.config.database().file().is_none() {
        return Err(ApiError::bad_request("the database is not a file").into_response());
    }
    crate::auth::prove(&state, &user.0.user_id, ip, &headers, body.proof).await?;
    // Still an owner, after all that.
    drop(user.begin(&state.pool).await.map_err(|e| plain(e.into()))?);
    let token = crate::auth::new_secret().map_err(|_| ApiError::internal().into_response())?;
    let next = Next::Erase {
        token: Secret::new(token.as_str()),
    };
    if !state.leaving.leave(next) {
        return Err(ApiError::conflict("This server is about to start again.").into_response());
    }
    tracing::warn!(user = user.0.user_id, "an owner deletes everything");
    // The terminal shows another one. Not everybody can look there.
    let answer = Json(json!({ "setupToken": token }));
    Ok((
        StatusCode::ACCEPTED,
        [(header::CACHE_CONTROL, "no-store")],
        answer,
    )
        .into_response())
}
