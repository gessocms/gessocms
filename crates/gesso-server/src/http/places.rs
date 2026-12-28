//! Who has one of the places for connections. A browser keeps its connection for the next request, and
//! most have none. When places get short, the one that has waited longest makes room for whoever comes.

use axum::body::{Body, HttpBody};
use hyper::body::{Frame, SizeHint};
use std::collections::BTreeMap;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::sync::{Notify, OwnedSemaphorePermit, Semaphore};
use tokio::time::Instant;

/// Places get short when no more than this part of them is free.
const SPARE: usize = 16;
/// Somebody who has just connected is about to ask for something.
const AT_LEAST: Duration = Duration::from_secs(1);
/// How often the log says that places are short.
const SAY_EVERY: Duration = Duration::from_secs(60);

pub(super) struct Places {
    free: Arc<Semaphore>,
    all: usize,
    seated: Mutex<Seated>,
}

#[derive(Default)]
struct Seated {
    /// Counts up, so the smallest number has waited longest.
    next: u64,
    /// Connections without a request, and since when.
    idle: BTreeMap<u64, (Instant, Arc<Notify>)>,
    said: Option<Instant>,
}

impl Places {
    pub fn new(all: usize) -> Arc<Self> {
        Arc::new(Self {
            free: Arc::new(Semaphore::new(all)),
            all,
            seated: Mutex::default(),
        })
    }

    fn seated(&self) -> MutexGuard<'_, Seated> {
        self.seated.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A place for one more connection. Asks the one that was idle longest to go when few are left,
    /// and waits while everybody is busy.
    pub async fn next(self: &Arc<Self>) -> Seat {
        let permit = loop {
            let again = if self.free.available_permits() > self.all / SPARE {
                None
            } else {
                Some(self.make_room())
            };
            let place = self.free.clone().acquire_owned();
            match again {
                None => break place.await,
                Some(again) => tokio::select! {
                    biased;
                    place = place => break place,
                    // Only while all places are taken.
                    () = tokio::time::sleep(again) => {}
                },
            }
        };
        let bell = Arc::new(Notify::new());
        let seat = Seat {
            places: self.clone(),
            bell,
            state: Mutex::default(),
            _permit: permit.expect("semaphore open"),
        };
        seat.rest(&mut seat.state());
        seat
    }

    /// Asks the one that was idle longest to go. Says when to look again.
    fn make_room(&self) -> Duration {
        let mut seated = self.seated();
        let now = Instant::now();
        if seated.said.is_none_or(|at| now - at >= SAY_EVERY) {
            seated.said = Some(now);
            tracing::warn!(
                "{} of {} places for connections are taken: closing those that are idle longest",
                self.all - self.free.available_permits(),
                self.all
            );
        }
        let Some(longest) = seated.idle.first_entry() else {
            return AT_LEAST;
        };
        let waited = now - longest.get().0;
        if waited < AT_LEAST {
            return AT_LEAST - waited;
        }
        longest.remove().1.notify_one();
        // It is gone in a moment.
        Duration::from_millis(50)
    }

    /// Until every connection has ended.
    pub async fn empty(&self) {
        let _ = self.free.acquire_many(self.all as u32).await;
    }
}

/// The place of one connection.
pub(super) struct Seat {
    places: Arc<Places>,
    bell: Arc<Notify>,
    state: Mutex<State>,
    _permit: OwnedSemaphorePermit,
}

#[derive(Default)]
struct State {
    /// Requests under way.
    requests: usize,
    /// There was one.
    asked: bool,
    /// Its number among the idle ones.
    idle: Option<u64>,
}

impl Seat {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn rest(&self, state: &mut State) {
        let mut seated = self.places.seated();
        seated.next += 1;
        let number = seated.next;
        seated
            .idle
            .insert(number, (Instant::now(), self.bell.clone()));
        state.idle = Some(number);
    }

    /// From a request to the end of its answer.
    pub fn work(self: &Arc<Self>) -> Work {
        let mut state = self.state();
        state.requests += 1;
        state.asked = true;
        if let Some(number) = state.idle.take() {
            self.places.seated().idle.remove(&number);
        }
        Work(self.clone())
    }

    /// Whether it ever asked for anything.
    pub fn asked(&self) -> bool {
        self.state().asked
    }

    /// Until somebody else needs the place.
    pub async fn asked_to_go(&self) {
        self.bell.notified().await;
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        if let Some(number) = self.state().idle.take() {
            self.places.seated().idle.remove(&number);
        }
    }
}

/// One request and its answer.
pub(super) struct Work(Arc<Seat>);

impl Drop for Work {
    fn drop(&mut self) {
        let mut state = self.0.state();
        state.requests -= 1;
        if state.requests == 0 {
            self.0.rest(&mut state);
        }
    }
}

/// An answer. The connection is busy until all of it has been taken.
struct Answer {
    body: Body,
    _work: Work,
}

impl HttpBody for Answer {
    type Data = <Body as HttpBody>::Data;
    type Error = <Body as HttpBody>::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Self::Data>, Self::Error>>> {
        Pin::new(&mut self.body).poll_frame(cx)
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.body.size_hint()
    }
}

/// `body`, which ends the work when it is gone.
pub(super) fn until_taken(body: Body, work: Work) -> Body {
    Body::new(Answer { body, _work: work })
}
