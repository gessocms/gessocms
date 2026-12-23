//! Turns for requests that read a whole collection or a whole site.
//!
//! A few of them at once would take every database connection and hold up
//! everybody who is writing. [`TOGETHER`] of them run at the same time, and
//! one of each person: the others wait in line, so nobody can fill the line
//! for the rest.

use super::{ApiError, AppState};
use crate::auth::AuthUser;
use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

/// The database has five connections. These leave three for short work.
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
        let own = {
            let mut people = self.people.lock().unwrap_or_else(PoisonError::into_inner);
            people.retain(|_, own| own.strong_count() > 0);
            let known = people.get(user).and_then(Weak::upgrade);
            known.unwrap_or_else(|| {
                let own = Arc::new(Semaphore::new(1));
                people.insert(user.to_owned(), Arc::downgrade(&own));
                own
            })
        };
        // First in the own line, so that a person has one place in the other.
        let own = own.acquire_owned().await.ok();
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
        let user = user.ok_or_else(ApiError::unauthorized)?.0.user_id.clone();
        Ok(state.heavy.turn(&user).await)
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
}
