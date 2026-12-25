//! Turns for requests that read a whole collection or a whole site.
//!
//! A few of them at once would take every database connection and hold up
//! everybody who is writing. [`TOGETHER`] of them run at the same time, and
//! one of each person: the others wait in line, so nobody can fill the line
//! for the rest.

use super::{ApiError, AppState};
use crate::auth::{current_user, AuthUser};
use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

/// The database has five connections or more. These leave three for short work.
const TOGETHER: usize = 2;

pub(crate) struct Heavy {
    all: Arc<Semaphore>,
    /// Only people who have a request running or waiting.
    people: Mutex<HashMap<String, Weak<Semaphore>>>,
    /// People who are downloading the whole site.
    downloads: Arc<Mutex<HashSet<String>>>,
}

/// Held as long as a download of the whole site goes on, which is up to the
/// other end. So it is not in the line: the next one of that person is refused.
pub(crate) struct Download {
    all: Arc<Mutex<HashSet<String>>>,
    user: String,
}

impl Drop for Download {
    fn drop(&mut self) {
        let mut all = self.all.lock().unwrap_or_else(PoisonError::into_inner);
        all.remove(&self.user);
    }
}

impl Default for Heavy {
    fn default() -> Self {
        Self {
            all: Arc::new(Semaphore::new(TOGETHER)),
            people: Mutex::default(),
            downloads: Arc::default(),
        }
    }
}

/// Held by a handler while it works, as an argument that it does not read. It
/// is over when the request is, also when that is cut off.
pub(crate) struct Turn {
    // `None` only if a semaphore was closed, which nobody does.
    _all: Option<OwnedSemaphorePermit>,
    _own: Option<OwnedSemaphorePermit>,
}

impl Heavy {
    pub(crate) async fn turn(&self, user: &str) -> Turn {
        // There is always room for one more.
        let own = self.line(user, usize::MAX);
        self.wait(own).await
    }

    /// A turn for one of many who share the place of `key`. `None` at once when
    /// `most` of them have it or wait for it: they would only wait for long.
    pub(crate) async fn shared_turn(&self, key: &str, most: usize) -> Option<Turn> {
        let own = self.line(key, most)?;
        Some(self.wait(Some(own)).await)
    }

    /// The own line of `user`, if fewer than `most` stand in it.
    fn line(&self, user: &str, most: usize) -> Option<Arc<Semaphore>> {
        let mut people = self.people.lock().unwrap_or_else(PoisonError::into_inner);
        // Everybody who has a turn or waits for one holds it.
        people.retain(|_, own| own.strong_count() > 0);
        let known = people.get(user);
        if known.is_some_and(|own| own.strong_count() >= most) {
            return None;
        }
        Some(known.and_then(Weak::upgrade).unwrap_or_else(|| {
            let own = Arc::new(Semaphore::new(1));
            people.insert(user.to_owned(), Arc::downgrade(&own));
            own
        }))
    }

    async fn wait(&self, own: Option<Arc<Semaphore>>) -> Turn {
        // First in the own line, so that a person has one place in the other.
        let own = match own {
            Some(own) => own.acquire_owned().await.ok(),
            None => None,
        };
        Turn {
            _own: own,
            _all: Arc::clone(&self.all).acquire_owned().await.ok(),
        }
    }
}

impl Heavy {
    /// `None` while `user` has another one.
    pub(crate) fn download(&self, user: &str) -> Option<Download> {
        let mut all = (self.downloads.lock()).unwrap_or_else(PoisonError::into_inner);
        all.insert(user.to_owned()).then(|| Download {
            all: Arc::clone(&self.downloads),
            user: user.to_owned(),
        })
    }
}

impl FromRequestParts<AppState> for Turn {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let user = parts.extensions.get::<AuthUser>();
        let AuthUser(user) = user.ok_or_else(ApiError::unauthorized)?.clone();
        let turn = state.heavy.turn(&user.user_id).await;
        if user.key_id().is_some() {
            let asked = gesso_db::sessions::Asked::By(&user);
            asked.check(&state.pool).await?;
            return Ok(turn);
        }
        // The guard looked before the wait. Whoever was signed out or got
        // another role since then has to ask again.
        let now = current_user(state, &parts.headers).await;
        match now.filter(|now| now.user_id == user.user_id) {
            Some(now) if now.role == user.role => Ok(turn),
            Some(_) => Err(ApiError::forbidden("Your role has changed. Try again.")),
            None => Err(ApiError::unauthorized()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    async fn soon(heavy: &Heavy, user: &str) -> Option<Turn> {
        let turn = tokio::time::timeout(Duration::from_millis(50), heavy.turn(user));
        turn.await.ok()
    }

    #[tokio::test]
    async fn one_person_never_keeps_the_others_waiting() {
        let heavy = Heavy::default();
        let first = soon(&heavy, "ann").await.unwrap();
        assert!(soon(&heavy, "ann").await.is_none(), "one at a time");
        let other = soon(&heavy, "ben").await.unwrap();
        assert!(soon(&heavy, "cat").await.is_none(), "two at a time");
        drop(first);
        let third = soon(&heavy, "cat").await.unwrap();
        drop((other, third));
        assert!(soon(&heavy, "ann").await.is_some());
        assert_eq!(heavy.people.lock().unwrap().len(), 1, "nobody is kept");
    }

    #[tokio::test]
    async fn a_shared_place_has_room_for_so_many() {
        let heavy = Heavy::default();
        let first = heavy.shared_turn("link", 3).await.unwrap();
        let mut second = Box::pin(heavy.shared_turn("link", 3));
        let mut third = Box::pin(heavy.shared_turn("link", 3));
        for waiting in [&mut second, &mut third] {
            let soon = tokio::time::timeout(Duration::from_millis(20), waiting);
            assert!(soon.await.is_err(), "one at a time");
        }
        assert!(heavy.shared_turn("link", 3).await.is_none(), "full");
        assert!(heavy.shared_turn("other", 3).await.is_some());
        drop(first);
        let second = second.await;
        assert!(second.is_some());
        drop((second, third));
        assert!(heavy.shared_turn("link", 1).await.is_some(), "empty again");
    }
}
