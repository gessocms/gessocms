//! Comments of guests. They read and answer only what guests of the same link
//! began, on a page that the link shows.

use super::guest::{open, spot, Refused};
use super::words;
use crate::collaboration::guest_wrote;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use crate::subject::Facts;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, HeaderName};
use axum::response::IntoResponse;
use axum::Json;
use gesso_core::content::Target;
use gesso_db::links::{self, Link};
use gesso_db::DbError;
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::SqliteConnection;

impl From<Refused> for Fail {
    fn from(why: Refused) -> Self {
        match why {
            Refused::Ended => ApiError::not_found().into(),
            Refused::Locked => ApiError::unauthorized().into(),
            Refused::Failed => ApiError::internal().into(),
        }
    }
}

#[derive(Deserialize)]
pub(super) struct Where {
    #[serde(default)]
    path: String,
}

const HEADERS: [(HeaderName, &str); 2] = [
    (header::CACHE_CONTROL, "no-store"),
    (HeaderName::from_static("x-robots-tag"), "noindex, nofollow"),
];

/// The link, and the page or item at `path` behind it.
async fn about(
    conn: &mut SqliteConnection,
    token: &str,
    headers: &HeaderMap,
    path: &str,
) -> Res<(Link, Target)> {
    let link = open(conn, token, headers).await?;
    if !link.comments {
        return Err(ApiError::forbidden(words::NO_COMMENTS).into());
    }
    let spot = spot(conn, &link, path).await?;
    let target = spot.ok_or_else(ApiError::not_found)?.target;
    Ok((link, target))
}

async fn threads(conn: &mut SqliteConnection, link: &Link, target: &Target) -> Res<Value> {
    let mut out: Vec<Value> = Vec::new();
    let mut last = String::new();
    for message in links::talks_in(conn, &link.id, target).await? {
        if message.thread_id != last {
            last.clone_from(&message.thread_id);
            out.push(json!({
                "id": message.thread_id, "resolved": message.resolved, "messages": [],
            }));
        }
        let said = json!({
            "name": message.name, "guest": message.guest,
            "body": message.body, "createdAt": message.created_at,
        });
        if let Some(all) = out.last_mut().and_then(|t| t["messages"].as_array_mut()) {
            all.push(said);
        }
    }
    Ok(json!({ "threads": out }))
}

pub(super) async fn read(
    State(state): State<AppState>,
    Path(token): Path<String>,
    Query(at): Query<Where>,
    headers: HeaderMap,
) -> Res<impl IntoResponse> {
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let (link, target) = about(&mut conn, &token, &headers, &at.path).await?;
    let all = threads(&mut conn, &link, &target).await?;
    Ok((HEADERS, Json(all)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Said {
    path: String,
    name: String,
    body: String,
    thread: Option<String>,
}

impl WireBody for Said {
    const MAX_BYTES: usize = 24 * 1024;

    fn validate(&self) -> Res<()> {
        let name = self.name.trim();
        if !(1..=60).contains(&name.chars().count()) || name.chars().any(char::is_control) {
            return Err(Fail::field("name", words::NAME_LENGTH));
        }
        let body = self.body.trim();
        if !(1..=2000).contains(&body.chars().count()) || body.contains('\0') {
            return Err(Fail::field("body", words::BODY_LENGTH));
        }
        Ok(())
    }
}

pub(super) async fn write(
    State(state): State<AppState>,
    Path(token): Path<String>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Wire(said): Wire<Said>,
) -> Res<impl IntoResponse> {
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    let (link, target) = about(&mut tx, &token, &headers, &said.path).await?;
    if !state.form_limiter.allow(ip, &link.id) {
        return Err(ApiError::rate_limited().into());
    }
    let facts = Facts::of(&mut tx, &target).await?;
    let (name, body) = (said.name.trim(), said.body.trim());
    let thread = said.thread.as_deref();
    let written = links::say_in(&mut tx, &link.id, &target, thread, name, body).await;
    let id = written.map_err(|err| match err {
        DbError::NotFound => ApiError::conflict(words::THREAD_GONE).into(),
        DbError::Conflict => ApiError::conflict(words::FULL).into(),
        err => Fail::from(err),
    })?;
    guest_wrote(&mut tx, &state, &facts, &id, (name, body), thread.is_some()).await?;
    let all = threads(&mut tx, &link, &target).await?;
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    Ok((HEADERS, Json(all)))
}
