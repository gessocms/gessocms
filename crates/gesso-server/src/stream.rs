//! `GET /api/editor/stream`: tells an open screen what the others do, at the
//! moment it happens: who has a draft open, that it was saved, sent, planned or
//! published, that somebody wrote a comment, and that something waits for this
//! person.
//!
//! It costs nothing while nobody listens: one task does the work for everybody,
//! it starts with the first connection and ends with the last. It sleeps until
//! SQLite says that a row changed ([`gesso_db::wake`]), reads each open draft
//! once, however many people have it open, and writes to those for whom
//! something is new. A tab that nobody can see closes its connection.
//!
//! A stream is a convenience: every screen also works without one, by asking
//! now and then. So whoever comes when all places are taken is told no.

use crate::auth::AuthUser;
use crate::content::presence::{valid_token, Head, Live, Presence, Tab};
use crate::host::leave::Leaving;
use crate::http::wire::Res;
use crate::http::{ApiError, AppState};
use axum::body::{Body, Bytes};
use axum::extract::{Query, State};
use axum::http::{header, HeaderName, HeaderValue};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};
use gesso_core::content::{validate_id, Target};
use gesso_db::sessions::{Asked, SessionUser};
use gesso_db::{own_roles, DbError};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::{SqliteConnection, SqlitePool};
use std::collections::HashMap;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::sync::{mpsc, Notify};
use tokio::time::Instant;
use tokio_stream::Stream;

/// Most connections of a server, and of one person: a browser opens no more
/// than six to a host, and the editor needs some for itself.
const MAX_SEATS: usize = 100;
const MAX_OWN: usize = 4;
/// Messages that may wait for a slow connection. After that it is closed, and
/// the browser comes back for the state as it is then.
const QUEUE: usize = 16;
/// A connection says something this often, so that one that broke is noticed
/// and nothing on the way closes it.
const BEAT: Duration = Duration::from_secs(25);
/// Changes that follow each other quickly are told once.
const GATHER: Duration = Duration::from_millis(150);
/// The list of what waits is long, so nobody reads it more often than this.
const DESK_EVERY: Duration = Duration::from_secs(2);

/// Whose rows say something about an open draft or the list of what waits.
const DRAFTS: &[&str] = &["pages", "items"];
const TALK: &[&str] = &[
    "approvals",
    "change_sets",
    "comment_messages",
    "comment_threads",
    "editorial_notifications",
    "end_dates",
    "form_submissions",
    "releases",
    "review_requests",
    "schedules",
];

/// Everybody who listens.
#[derive(Default)]
pub(crate) struct Hub {
    seats: Mutex<Seats>,
    /// Somebody came or left.
    moved: Notify,
    pub(crate) presence: Presence,
    /// How often the task looked something up, for the tests.
    #[cfg(test)]
    looks: std::sync::atomic::AtomicUsize,
}

#[derive(Default)]
struct Seats {
    all: HashMap<u64, Seat>,
    next: u64,
    running: bool,
}

struct Seat {
    user: SessionUser,
    name: String,
    target: Option<Target>,
    client: String,
    out: mpsc::Sender<Bytes>,
    /// What was told last about the draft.
    told: Option<String>,
}

/// What the task knows about a seat while it works.
struct Listener {
    id: u64,
    user: SessionUser,
    name: String,
    target: Option<Target>,
    client: String,
    told: Option<String>,
}

impl Hub {
    fn lock(&self) -> MutexGuard<'_, Seats> {
        self.seats.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Somebody who asks instead of listening came or left.
    pub(crate) fn moved(&self) {
        if !self.lock().all.is_empty() {
            self.moved.notify_one();
        }
    }

    fn listeners(&self) -> Vec<Listener> {
        let seats = self.lock();
        let of = |(id, seat): (&u64, &Seat)| Listener {
            id: *id,
            user: seat.user.clone(),
            name: seat.name.clone(),
            target: seat.target.clone(),
            client: seat.client.clone(),
            told: seat.told.clone(),
        };
        seats.all.iter().map(of).collect()
    }

    /// Send something to one seat. One that does not read gives up its place.
    fn send(&self, id: u64, text: &str) -> bool {
        let mut seats = self.lock();
        let Some(seat) = seats.all.get(&id) else {
            return false;
        };
        if seat.out.try_send(Bytes::from(text.to_owned())).is_ok() {
            return true;
        }
        let seat = seats.all.remove(&id);
        drop(seats);
        self.leave(seat.as_ref());
        false
    }

    fn told(&self, id: u64, what: String) {
        if let Some(seat) = self.lock().all.get_mut(&id) {
            seat.told = Some(what);
        }
    }

    /// Whether the task is over: nobody listens any more. The next one starts
    /// another.
    fn is_over(&self) -> bool {
        let mut seats = self.lock();
        seats.running = !seats.all.is_empty();
        !seats.running
    }
}

/// The place of one connection. It is free again when the connection ends,
/// however that happens.
struct Place {
    hub: Arc<Hub>,
    id: u64,
    out: mpsc::Receiver<Bytes>,
}

impl Drop for Place {
    fn drop(&mut self) {
        let seat = self.hub.lock().all.remove(&self.id);
        self.hub.leave(seat.as_ref());
        self.hub.moved.notify_one();
    }
}

impl Hub {
    fn leave(&self, seat: Option<&Seat>) {
        let Some(seat) = seat else { return };
        if let Some(target) = &seat.target {
            self.presence
                .visit(&target.id, &seat.client, None, &seat.user.user_id);
        }
    }
}

impl Stream for Place {
    type Item = Result<Bytes, std::convert::Infallible>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.out.poll_recv(cx).map(|next| next.map(Ok))
    }
}

pub(crate) fn router() -> Router<AppState> {
    Router::new().route("/stream", get(open))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ask {
    /// A name that the tab made up for itself.
    client: String,
    #[serde(default)]
    page: Option<String>,
    #[serde(default)]
    item: Option<String>,
}

async fn open(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    Query(ask): Query<Ask>,
) -> Res<Response> {
    if !valid_token(&ask.client) {
        return Err(ApiError::bad_request("invalid client").into());
    }
    let target = match (&ask.page, &ask.item) {
        (Some(id), None) => Some(Target::page(id)),
        (None, Some(id)) => Some(Target::item(id)),
        (None, None) => None,
        _ => return Err(ApiError::bad_request("Name a page or an item.").into()),
    };
    let name = if let Some(target) = &target {
        validate_id(&target.id).map_err(|_| ApiError::not_found())?;
        // Refuses what is not there.
        let (_, name) = gesso_db::revisions::head_for(&state.pool, target, &user.user_id).await?;
        let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
        if !own_roles::has_in(&mut conn, &user.reach(), target).await? {
            return Err(ApiError::outside().into());
        }
        name
    } else {
        gesso_db::account::display_name(&state.pool, &user.user_id).await?
    };
    let place = sit(&state, user, name, target, ask.client)?;
    let headers: [(HeaderName, HeaderValue); 3] = [
        (
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/event-stream"),
        ),
        (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
        // A proxy that gathers an answer before it passes it on would hold
        // everything back.
        (
            HeaderName::from_static("x-accel-buffering"),
            HeaderValue::from_static("no"),
        ),
    ];
    Ok((headers, Body::from_stream(place)).into_response())
}

fn sit(
    state: &AppState,
    user: SessionUser,
    name: String,
    target: Option<Target>,
    client: String,
) -> Res<Place> {
    let hub = &state.stream;
    let mut seats = hub.lock();
    // The same tab came back, and its old connection may not have ended yet.
    let again = |seat: &Seat| seat.client == client && seat.user.user_id == user.user_id;
    seats.all.retain(|_, seat| !again(seat));
    let own = seats.all.values();
    let own = own.filter(|seat| seat.user.user_id == user.user_id).count();
    if seats.all.len() >= MAX_SEATS || own >= MAX_OWN {
        return Err(
            ApiError::unavailable("Too many open tabs. This one asks now and then.").into(),
        );
    }
    let (send, out) = mpsc::channel(QUEUE);
    // How long the browser waits before it comes back after the server restarts.
    let _ = send.try_send(Bytes::from_static(b"retry: 3000\n\n"));
    seats.next += 1;
    let id = seats.next;
    if let Some(target) = &target {
        hub.presence.visit(
            &target.id,
            &client,
            Some(Tab::new(&user, &name)),
            &user.user_id,
        );
    }
    let seat = Seat {
        user,
        name,
        target,
        client,
        out: send,
        told: None,
    };
    seats.all.insert(id, seat);
    if !std::mem::replace(&mut seats.running, true) {
        tokio::spawn(run(
            Arc::clone(hub),
            state.pool.clone(),
            state.leaving.clone(),
        ));
    }
    drop(seats);
    hub.moved.notify_one();
    Ok(Place {
        hub: Arc::clone(hub),
        id,
        out,
    })
}

/// Tell everybody what is new, until nobody listens.
async fn run(hub: Arc<Hub>, pool: SqlitePool, leaving: Arc<Leaving>) {
    let drafts = gesso_db::wake::on(&pool, DRAFTS);
    let talk = gesso_db::wake::on(&pool, TALK);
    let mut beat = Instant::now() + BEAT;
    // When the list of what waits may be read again, if somebody has to.
    let mut desk: Option<Instant> = None;
    let mut read_at = Instant::now();
    loop {
        let wake = desk.map_or(beat, |desk| desk.min(beat));
        let what = AtomicBool::new(false);
        tokio::select! {
            // The server stops. Whoever listens then has to let go of the
            // connection, or the end would wait for them.
            () = leaving.going() => hub.lock().all.clear(),
            () = drafts.notified() => tokio::time::sleep(GATHER).await,
            () = hub.moved.notified() => tokio::time::sleep(GATHER / 5).await,
            () = talk.notified() => {
                what.store(true, Ordering::Relaxed);
                tokio::time::sleep(GATHER).await;
            }
            () = tokio::time::sleep_until(wake) => {}
        }
        if hub.is_over() {
            return;
        }
        if what.into_inner() && desk.is_none() {
            desk = Some(read_at + DESK_EVERY);
        }
        let now = Instant::now();
        let beats = now >= beat;
        let reads = desk.is_some_and(|desk| now >= desk);
        if beats {
            beat = now + BEAT;
        }
        if reads {
            desk = None;
            read_at = now;
        }
        if let Err(err) = tell(&hub, &pool, beats, reads).await {
            tracing::warn!(error = %err, "could not tell open screens what is new");
        }
    }
}

/// What everybody sees who has this draft open.
struct Now {
    head: Head,
    standing: Value,
    round: String,
    talk: String,
}

async fn look(conn: &mut SqliteConnection, target: &Target) -> Result<Option<Now>, DbError> {
    let head = match gesso_db::revisions::head_in(conn, target).await {
        Err(DbError::NotFound) => return Ok(None),
        head => head?,
    };
    let standing = gesso_db::standing::of(conn, target).await?;
    let round: String = sqlx::query_scalar(
        "SELECT coalesce((SELECT max(id) FROM review_history WHERE target_id = ?1), 0) || '-'
             || coalesce((SELECT status FROM approvals WHERE target_id = ?1), '') || '-'
             || coalesce((SELECT status || due_at || coalesce(revision, '') FROM schedules
                 WHERE target_id = ?1), '')",
    )
    .bind(&target.id)
    .fetch_one(&mut *conn)
    .await?;
    let talk: String = sqlx::query_scalar(
        "SELECT count(DISTINCT t.id) || '-' || count(DISTINCT t.resolved_at) || '-'
             || coalesce(max(m.sequence), 0) || '-' || count(m.sequence)
             || '-' || coalesce((SELECT group_concat(s.state) FROM comment_threads o
                 JOIN change_sets s ON s.id = o.change_id WHERE o.target_id = ?1), '')
         FROM comment_threads t LEFT JOIN comment_messages m ON m.thread_id = t.id
         WHERE t.target_id = ?1",
    )
    .bind(&target.id)
    .fetch_one(conn)
    .await?;
    Ok(Some(Now {
        head,
        standing: json!(standing),
        round,
        talk,
    }))
}

#[derive(Serialize)]
struct Told<'a> {
    #[serde(flatten)]
    live: Live,
    id: &'a str,
    standing: &'a Value,
    /// Another text means that the review or the plan moved on.
    round: &'a str,
    /// Another text means another list of comments, or that somebody decided
    /// about one of the texts suggested in them.
    talk: &'a str,
}

async fn tell(hub: &Hub, pool: &SqlitePool, beats: bool, reads: bool) -> Result<(), DbError> {
    let mut conn = pool.acquire().await?;
    let mut known: HashMap<Target, Option<Now>> = HashMap::new();
    for one in hub.listeners() {
        if let Some(target) = &one.target {
            if !known.contains_key(target) {
                #[cfg(test)]
                hub.looks.fetch_add(1, Ordering::Relaxed);
                known.insert(target.clone(), look(&mut conn, target).await?);
            }
        }
        let mut text = String::new();
        let mut told = None;
        if let Some((target, now)) =
            (one.target.as_ref()).and_then(|target| Some((target, known.get(target)?.as_ref()?)))
        {
            // Being there is noted again, so that nobody counts as gone.
            let tab = Some(Tab::new(&one.user, &one.name));
            let me = &one.user.user_id;
            let people = hub.presence.visit(&target.id, &one.client, tab, me);
            let live = Live::new(now.head.clone(), me, people);
            let body = Told {
                live,
                id: &target.id,
                standing: &now.standing,
                round: &now.round,
                talk: &now.talk,
            };
            let body = serde_json::to_string(&body)?;
            if one.told.as_ref() != Some(&body) {
                text = format!("event: draft\ndata: {body}\n\n");
                told = Some(body);
            }
        }
        if reads {
            text.push_str("event: desk\ndata: {}\n\n");
        }
        if text.is_empty() && !beats {
            continue;
        }
        // Whoever was signed out or may do something else by now hears nothing
        // more. The browser comes back, and the guard decides.
        match Asked::By(&one.user).check(&mut *conn).await {
            Ok(()) => {}
            Err(DbError::SessionEnded | DbError::SessionWeak | DbError::SessionChanged) => {
                let seat = hub.lock().all.remove(&one.id);
                hub.leave(seat.as_ref());
                continue;
            }
            Err(err) => return Err(err),
        }
        // The page can have left the part of the site they work on.
        if let (Some(target), true) = (&one.target, told.is_some()) {
            if !own_roles::has_in(&mut conn, &one.user.reach(), target).await? {
                let seat = hub.lock().all.remove(&one.id);
                hub.leave(seat.as_ref());
                continue;
            }
        }
        if text.is_empty() {
            // A line that the browser ignores.
            text.push_str(":\n\n");
        }
        if hub.send(one.id, &text) {
            if let Some(told) = told {
                hub.told(one.id, told);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
