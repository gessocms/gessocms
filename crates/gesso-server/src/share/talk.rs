//! Comments of guests. They read and answer only what guests of the same link
//! began, on a page that the link shows.

use super::guest::{open, spot, Refused};
use super::{news, words};
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use crate::subject::Facts;
use crate::webhooks::Event;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, HeaderName};
use axum::response::IntoResponse;
use axum::Json;
use gesso_core::content::Target;
use gesso_core::names;
use gesso_db::links::{self, Link};
use gesso_db::{drafts, DbError};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::SqliteConnection;

impl From<Refused> for Fail {
    fn from(why: Refused) -> Self {
        match why {
            Refused::Ended => ApiError::missing(words::ENDED_HERE).into(),
            Refused::Locked => ApiError::locked(words::LOCKED_HERE).into(),
            Refused::Failed => ApiError::unavailable(words::FAILED_HERE).into(),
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

/// The link, and the page or item behind it. `path` says which of a whole site.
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
    let target = match &link.target {
        // The draft may get another address while a guest has it open.
        Some(own) => {
            let has_page = drafts::path_of(conn, own).await?.is_some();
            has_page.then(|| own.clone())
        }
        None => spot(conn, &link, path).await?.map(|spot| spot.target),
    };
    let target = target.ok_or_else(|| ApiError::missing(words::NOT_HERE))?;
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
                "quote": message.quote,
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
    /// The words it is about, as they stand on the page.
    #[serde(default)]
    quote: String,
}

/// Characters of the words that somebody points at.
const MAX_QUOTE: usize = 300;

impl WireBody for Said {
    const MAX_BYTES: usize = 24 * 1024;

    fn validate(&self) -> Res<()> {
        self.name()?;
        let body = self.body.trim();
        if !(1..=2000).contains(&body.chars().count()) || body.contains('\0') {
            return Err(Fail::field("body", words::BODY_LENGTH));
        }
        if self.quote.chars().count() > MAX_QUOTE || self.quote.contains('\0') {
            return Err(Fail::field("quote", words::QUOTE_LENGTH));
        }
        Ok(())
    }
}

impl Said {
    fn name(&self) -> Res<String> {
        let name = names::clean(&self.name).filter(|name| name.chars().count() <= 60);
        name.ok_or_else(|| Fail::field("name", words::NAME_LENGTH))
    }
}

pub(super) async fn write(
    State(state): State<AppState>,
    Path(token): Path<String>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Wire(said): Wire<Said>,
) -> Res<impl IntoResponse> {
    // Looked at first, so that whoever has no link or sends too much never
    // stands in the line of those who write.
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let (link, _) = about(&mut conn, &token, &headers, &said.path).await?;
    let slow_down = || Err(ApiError::too_many(words::TOO_FAST).into());
    if !state.form_limiter.allow(ip, &link.id) || links::is_flooded(&mut conn, &link.id).await? {
        return slow_down();
    }
    drop(conn);
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    let (link, target) = about(&mut tx, &token, &headers, &said.path).await?;
    if links::is_flooded(&mut tx, &link.id).await? {
        return slow_down();
    }
    let (doc, facts) = Facts::draft(&mut tx, &target).await?;
    let quote = said.quote.split_whitespace().collect::<Vec<_>>().join(" ");
    let part = crate::suggest::person::place_of(&mut tx, &doc, &quote).await?;
    let about = (part.as_deref(), quote.as_str());
    let (name, body) = (said.name()?, said.body.trim());
    let name = name.as_str();
    let thread = said.thread.as_deref();
    let written = links::say_in(&mut tx, &link.id, &target, thread, about, name, body).await;
    let written = written.map_err(|err| match err {
        DbError::NotFound => ApiError::conflict(words::THREAD_GONE).into(),
        DbError::Conflict => ApiError::conflict(words::FULL).into(),
        err => Fail::from(err),
    })?;
    news::wrote(&mut tx, &facts, written.sequence).await?;
    // Names in it are not looked for: a guest does not know who there is.
    let data = json!({ "threadId": written.thread, "by": name, "guest": true, "body": body });
    let event = Event::Named {
        name: "comment.created",
        data: facts.data_with(data),
    };
    crate::webhooks::queue_in(&mut tx, &event).await?;
    let all = threads(&mut tx, &link, &target).await?;
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    Ok((HEADERS, Json(all)))
}
