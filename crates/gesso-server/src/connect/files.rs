//! `add_media`, and the address that takes a file from an app that has it.
//!
//! The address works once and for an hour, for as long as the change is open
//! and the connection may suggest. Its token is all that a sender shows: a
//! program that uploads a file knows nothing of the connection.

use super::tools::{told, Answer, Call, Problem, Tool};
use super::write::{places, suggested};
use crate::http::wire::Res;
use crate::http::{ApiError, AppState, ClientIp};
use crate::suggest::files::{self, New};
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use gesso_db::change_files::{expected_in, Expected};
use gesso_db::connections::{self, Connected, Level};
use gesso_db::{change_sets, DbError};
use serde::Deserialize;
use serde_json::json;

pub(super) const ADD: Tool = Tool {
    name: "add_media",
    told,
    level: Level::Suggest,
    needs: &[],
    run: |call| Box::pin(add(call)),
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Add {
    name: String,
    alt: String,
    url: Option<String>,
    change: Option<String>,
}

async fn add(call: Call<'_>) -> Result<Answer, Problem> {
    let args: Add = call.args()?;
    let (caller, state) = (call.caller, call.state);
    let mut tx = caller.begin(state).await?;
    let new = New {
        name: &args.name,
        alt: &args.alt,
        url: args.url.as_deref(),
        change: args.change.as_deref(),
    };
    let (done, _) = files::add(&mut tx, state, &caller.site, caller.who(), new).await?;
    let detail = places(&done);
    caller
        .audit(&mut tx, "change.suggest", Some(&done.set.id), &detail)
        .await?;
    tx.commit().await?;
    Ok(suggested(state, &done))
}

/// What is expected at this address, and for whom. One answer for everything
/// that is wrong with it.
async fn expected(state: &AppState, token: &str) -> Res<(Expected, Connected)> {
    let hash = crate::auth::hash_secret(token);
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let found = expected_in(&mut conn, &hash).await?;
    let found = found.ok_or_else(ApiError::not_found)?;
    let now = gesso_db::now_ms();
    let of = connections::by_id_in(&mut conn, &found.connection_id, now).await?;
    let of = of.filter(|of| !of.needs_two_factor && of.level.within(of.role) >= Level::Suggest);
    Ok((found, of.ok_or_else(ApiError::not_found)?))
}

pub(super) async fn receive(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Path(token): Path<String>,
    headers: HeaderMap,
    body: Body,
) -> Res<Response> {
    let origin = headers.get(header::ORIGIN);
    if origin.is_some_and(|origin| origin.as_bytes() != state.origin.as_bytes()) {
        return Ok(StatusCode::FORBIDDEN.into_response());
    }
    // Before a byte of it is read.
    let (found, of) = expected(&state, &token).await?;
    let about = (found.file.name.as_str(), found.file.alt.as_str());
    let got = crate::media::ingest_body(&state, &headers, body, about, &of.user_id).await?;
    // A body takes as long as its sender likes.
    let still = expected(&state, &token).await;
    let (found, of) = match still {
        Ok(still) => still,
        Err(gone) => {
            crate::media::rollback_ingested(&state, vec![got]).await;
            return Err(gone);
        }
    };
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let set = change_sets::get_in(&mut conn, &found.site_id, &found.file.set_id).await?;
    drop(conn);
    let set = set.ok_or_else(ApiError::not_found)?;
    let row = json!({ "change": set.id, "name": got.row.original_name, "kind": got.row.kind,
        "width": got.row.width, "height": got.row.height, "bytes": got.row.bytes });
    let ip = ip.to_string();
    files::arrive(
        &state,
        (&of.user_id, Some(&ip)),
        &set,
        &found.file,
        got,
        true,
    )
    .await?;
    Ok((
        StatusCode::CREATED,
        [(header::CACHE_CONTROL, "no-store")],
        Json(row),
    )
        .into_response())
}
