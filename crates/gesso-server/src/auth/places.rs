//! A few places for work that costs something, such as checking a password.
//!
//! Whoever asks for more than their share waits behind themselves, not in
//! front of others. Some places are kept for callers that are known, so any
//! number of strangers leaves those free.

use super::caller::Caller;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

/// One caller works on this many things at once.
const EACH: usize = 2;
/// And has this many more waiting.
const LINE: usize = 8;

pub(crate) struct Places {
    open: Arc<Semaphore>,
    kept: Arc<Semaphore>,
    /// Holds whoever works or waits right now, and nobody else.
    callers: Mutex<HashMap<Caller, (usize, Arc<Semaphore>)>>,
    patience: Duration,
}

/// Ends when it is dropped.
pub(super) struct Place {
    // Given back in this order.
    _place: OwnedSemaphorePermit,
    _own: OwnedSemaphorePermit,
    _turn: InLine,
}

struct InLine {
    places: Arc<Places>,
    caller: Caller,
}

impl Drop for InLine {
    fn drop(&mut self) {
        let mut callers = self.places.callers();
        if let Some((count, _)) = callers.get_mut(&self.caller) {
            *count -= 1;
            if *count == 0 {
                callers.remove(&self.caller);
            }
        }
    }
}

impl Places {
    /// `kept` of them are for known callers only.
    pub(super) fn new(open: usize, kept: usize, patience: Duration) -> Arc<Self> {
        Arc::new(Self {
            open: Arc::new(Semaphore::new(open)),
            kept: Arc::new(Semaphore::new(kept)),
            callers: Mutex::default(),
            patience,
        })
    }

    fn callers(&self) -> MutexGuard<'_, HashMap<Caller, (usize, Arc<Semaphore>)>> {
        self.callers.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Nothing when this caller has too much waiting, or all of it takes too
    /// long.
    pub(super) async fn take(self: &Arc<Self>, caller: &Caller) -> Option<Place> {
        let own = {
            let mut callers = self.callers();
            let (count, own) = callers
                .entry(caller.clone())
                .or_insert_with(|| (0, Arc::new(Semaphore::new(EACH))));
            if *count >= EACH + LINE {
                return None;
            }
            *count += 1;
            own.clone()
        };
        let turn = InLine {
            places: self.clone(),
            caller: caller.clone(),
        };
        let wait = async {
            let own = own.acquire_owned().await.ok()?;
            let open = self.open.clone().acquire_owned();
            let place = if caller.is_known() {
                tokio::select! {
                    biased;
                    place = open => place,
                    place = self.kept.clone().acquire_owned() => place,
                }
            } else {
                open.await
            };
            Some((place.ok()?, own))
        };
        let (place, own) = tokio::time::timeout(self.patience, wait).await.ok()??;
        Some(Place {
            _place: place,
            _own: own,
            _turn: turn,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(n: u8) -> Caller {
        Caller::address([10, 0, 0, n].into())
    }

    #[tokio::test]
    async fn one_caller_leaves_room_for_the_others() {
        let places = Places::new(3, 1, Duration::from_millis(100));
        let mut mine = vec![];
        for _ in 0..EACH {
            mine.push(places.take(&at(1)).await.unwrap());
        }
        assert!(places.take(&at(1)).await.is_none(), "has to wait");
        let other = places.take(&at(2)).await.unwrap();
        // Now strangers hold all that is open to them. Somebody known is not
        // one of them.
        assert!(places.take(&at(3)).await.is_none());
        let known = Caller::with_link(&[1; 32]);
        let kept = places.take(&known).await.unwrap();
        assert!(places.take(&known).await.is_none());
        mine.pop();
        assert!(places.take(&at(3)).await.is_some());
        drop((mine, other, kept));
        assert!(places.callers().is_empty(), "nobody is remembered");
    }

    /// Each check of a password takes 19 MiB, so more at once could take all
    /// the memory of a small server.
    #[tokio::test]
    async fn four_passwords_are_checked_at_once_and_no_more() {
        let hashing = crate::auth::Auth::new(&crate::config::test_config()).hashing;
        let at_once = Duration::from_millis(50);
        let take = |who: Caller| {
            let hashing = hashing.clone();
            async move { tokio::time::timeout(at_once, hashing.take(&who)).await }
        };
        let mut held = vec![];
        for n in 0..10 {
            held.extend(take(at(n)).await.ok().flatten());
        }
        assert_eq!(held.len(), 3, "strangers");
        for n in 0..10 {
            held.extend(take(Caller::with_link(&[n; 32])).await.ok().flatten());
        }
        assert_eq!(held.len(), 4, "with those who are known");
        held.pop();
        assert!(take(Caller::with_link(&[9; 32])).await.is_ok());
    }

    #[tokio::test]
    async fn the_line_of_one_caller_has_an_end() {
        let places = Places::new(1, 0, Duration::from_secs(5));
        let first = places.take(&at(1)).await.unwrap();
        let mut waiting = tokio::task::JoinSet::new();
        for _ in 0..EACH + LINE + 20 {
            let places = places.clone();
            waiting.spawn(async move { places.take(&at(1)).await.is_some() });
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(places.callers()[&at(1)].0, EACH + LINE);
        drop(first);
        let served = waiting.join_all().await.into_iter().filter(|ok| *ok);
        assert_eq!(served.count(), EACH + LINE - 1);
        assert!(places.callers().is_empty());
    }
}
