//! Who reads through the public API right now, and who is next.
//!
//! There are few places, so that visitors never take the whole machine or every
//! connection to the database from the editor. Two rules keep one visitor from
//! taking them from the others:
//!
//! - A free place goes to the address that has the fewest of them, then to the
//!   one that had its last turn the longest ago. Asking more often does not
//!   help.
//! - A question that no index answers is a *long* one: it looks at every item
//!   of a collection. One place is never given to those, so whoever asks for a
//!   page or a plain list does not wait for them.
//!
//! What this remembers goes with the requests that are here.

use super::kept::Answer;
use gesso_db::stamp::Stamp;
use std::collections::HashMap;
use std::future::Future;
use std::net::IpAddr;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::sync::oneshot;

#[derive(Clone)]
pub struct Places(Arc<Mutex<Line>>);

struct Line {
    free: usize,
    /// How many of the free ones a long question can have.
    free_for_long: usize,
    people: HashMap<IpAddr, Person>,
    /// By arrival.
    waiting: Vec<Waiting>,
    turns: u64,
}

#[derive(Default)]
struct Person {
    has: usize,
    /// Number of the last turn, 0 before the first.
    last: u64,
}

struct Waiting {
    who: IpAddr,
    long: bool,
    to: oneshot::Sender<Place>,
}

/// Given back when it is dropped.
struct Place {
    of: Option<Places>,
    who: IpAddr,
    long: bool,
}

impl Drop for Place {
    fn drop(&mut self) {
        if let Some(places) = self.of.take() {
            places.back(self.who, self.long);
        }
    }
}

impl Places {
    pub fn new(places: usize) -> Self {
        let places = places.max(1);
        Self(Arc::new(Mutex::new(Line {
            free: places,
            free_for_long: (places - 1).max(1),
            people: HashMap::new(),
            waiting: Vec::new(),
            turns: 0,
        })))
    }

    /// The turn of a request from `who`, or `None` when none came up in `wait`.
    pub async fn turn(&self, who: IpAddr, wait: Duration) -> Option<Turn> {
        let mut place = self.join(who, false);
        let at_once = place.try_recv().ok();
        let waited = at_once.is_none();
        let place = match at_once {
            Some(place) => place,
            None => tokio::time::timeout(wait, place).await.ok()?.ok()?,
        };
        Some(Turn(Arc::new(Inner {
            places: self.clone(),
            who,
            wait,
            waited,
            place: Mutex::new(Some(place)),
            refused: AtomicBool::new(false),
            look: Mutex::default(),
            news: Mutex::default(),
            ready: AtomicBool::new(false),
        })))
    }

    async fn wait(&self, who: IpAddr, long: bool, wait: Duration) -> Option<Place> {
        // Whoever leaves drops the place that is on its way as well.
        let place = self.join(who, long);
        tokio::time::timeout(wait, place).await.ok()?.ok()
    }

    fn join(&self, who: IpAddr, long: bool) -> oneshot::Receiver<Place> {
        let (to, place) = oneshot::channel();
        let mut line = self.line();
        line.waiting.push(Waiting { who, long, to });
        self.serve(line);
        place
    }

    fn line(&self) -> MutexGuard<'_, Line> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn back(&self, who: IpAddr, long: bool) {
        let mut line = self.line();
        line.free += 1;
        line.free_for_long += usize::from(long);
        if let Some(person) = line.people.get_mut(&who) {
            person.has -= 1;
        }
        self.serve(line);
    }

    /// Give out what is free.
    fn serve(&self, mut line: MutexGuard<'_, Line>) {
        line.waiting.retain(|one| !one.to.is_closed());
        while let Some(next) = line.next() {
            let Waiting { who, long, to } = line.waiting.remove(next);
            let place = Place {
                of: Some(self.clone()),
                who,
                long,
            };
            if let Err(mut unwanted) = to.send(place) {
                // Giving it back would wait for the lock that is held here.
                unwanted.of = None;
                continue;
            }
            line.free -= 1;
            line.free_for_long -= usize::from(long);
            line.turns += 1;
            let last = line.turns;
            let person = line.people.entry(who).or_default();
            person.has += 1;
            person.last = last;
        }
        let Line {
            people, waiting, ..
        } = &mut *line;
        people.retain(|who, person| person.has > 0 || waiting.iter().any(|one| one.who == *who));
    }

    #[cfg(test)]
    pub fn free(&self) -> usize {
        self.line().free
    }
}

impl Line {
    fn next(&self) -> Option<usize> {
        let fits = |one: &Waiting| self.free > 0 && (!one.long || self.free_for_long > 0);
        let rank = |one: &Waiting| {
            let person = self.people.get(&one.who);
            person.map_or((0, 0), |person| (person.has, person.last))
        };
        let waiting = self.waiting.iter().enumerate();
        // The first of equal ones, which came first.
        let next = waiting
            .filter(|(_, one)| fits(one))
            .min_by_key(|(_, one)| rank(one));
        next.map(|(at, _)| at)
    }
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The place of a request, until the last copy of this is gone.
#[derive(Clone)]
pub struct Turn(Arc<Inner>);

struct Inner {
    places: Places,
    who: IpAddr,
    wait: Duration,
    waited: bool,
    place: Mutex<Option<Place>>,
    refused: AtomicBool,
    /// See [`Turn::look`].
    look: Mutex<Option<Look>>,
    news: Mutex<Option<News>>,
    /// It has the place for the long question it is about to ask.
    ready: AtomicBool,
}

type Look = Pin<Box<dyn Future<Output = Option<News>> + Send>>;

/// What happened while a request waited for a place.
pub(crate) enum News {
    /// Somebody else got the answer to the same question.
    Answer(Answer),
    /// Something was stored. What the request has read is from before.
    Stored(Stamp),
}

/// No place came free in time, or there is [`News`]. The guard knows which, and
/// goes on.
#[derive(Debug)]
pub struct Busy;

impl Turn {
    /// Call it before each long question. The request gives back its place and
    /// waits for one of those that long questions can have.
    pub async fn long(&self) -> Result<(), Busy> {
        if self.0.ready.swap(false, Ordering::Relaxed) {
            return Ok(());
        }
        let set = |place| std::mem::replace(&mut *lock(&self.0.place), place);
        drop(set(None));
        let place = self.0.places.wait(self.0.who, true, self.0.wait).await;
        if place.is_none() {
            self.0.refused.store(true, Ordering::Relaxed);
            return Err(Busy);
        }
        set(place);
        let Some(look) = lock(&self.0.look).take() else {
            return Ok(());
        };
        let Some(news) = look.await else {
            return Ok(());
        };
        let again = matches!(news, News::Stored(_));
        self.0.ready.store(again, Ordering::Relaxed);
        *lock(&self.0.news) = Some(news);
        Err(Busy)
    }

    /// Whether no place was free when the request came.
    pub(crate) fn waited(&self) -> bool {
        self.0.waited
    }

    /// How to find out what happened when this has waited for its first long
    /// question.
    pub(crate) fn look(&self, look: impl Future<Output = Option<News>> + Send + 'static) {
        *lock(&self.0.look) = Some(Box::pin(look));
    }

    /// What happened while this one waited.
    pub(crate) fn news(&self) -> Option<News> {
        lock(&self.0.news).take()
    }

    /// Whether [`Turn::long`] found no place, whatever the answer says.
    pub fn refused(&self) -> bool {
        self.0.refused.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    const LONG_WAIT: Duration = Duration::from_secs(20);

    fn who(n: u8) -> IpAddr {
        IpAddr::V4(Ipv4Addr::new(203, 0, 113, n))
    }

    /// Requests that wait, in the order they came, and write down their number
    /// when it is their turn.
    async fn order(places: &Places, held: Turn, from: &[(u8, bool)]) -> Vec<usize> {
        let done = Arc::new(Mutex::new(Vec::new()));
        let mut tasks = Vec::new();
        for (n, (address, long)) in from.iter().copied().enumerate() {
            let (places, done) = (places.clone(), done.clone());
            tasks.push(tokio::spawn(async move {
                let place = places.wait(who(address), long, LONG_WAIT).await;
                assert!(place.is_some());
                done.lock().unwrap().push(n);
                tokio::task::yield_now().await;
            }));
            tokio::task::yield_now().await;
        }
        drop(held);
        for task in tasks {
            task.await.unwrap();
        }
        let done = done.lock().unwrap().clone();
        done
    }

    #[tokio::test]
    async fn one_address_does_not_push_others_back_by_asking_more_often() {
        let places = Places::new(1);
        let held = places.turn(who(1), LONG_WAIT).await.unwrap();
        let line = [
            (1, false),
            (1, false),
            (1, false),
            (2, false),
            (2, false),
            (3, false),
        ];
        assert_eq!(order(&places, held, &line).await, [3, 5, 0, 4, 1, 2]);
        assert_eq!(places.free(), 1);
        assert!(places.line().people.is_empty());
    }

    #[tokio::test]
    async fn a_place_is_kept_from_long_questions() {
        let places = Places::new(2);
        let [one, two] = [1, 2].map(|n| (places.clone(), who(n)));
        let first = one.0.turn(one.1, LONG_WAIT).await.unwrap();
        first.long().await.unwrap();
        let second = two.0.turn(two.1, Duration::from_millis(20)).await.unwrap();
        assert!(second.long().await.is_err() && second.refused());
        // It gave its place back, so there is one for a short question.
        let third = places.turn(who(3), Duration::ZERO).await;
        assert!(third.is_some());
        drop(first);
        second.long().await.unwrap();
        drop((second, third));
        assert_eq!(places.free(), 2);
        assert_eq!(places.line().free_for_long, 1);
    }

    /// With one place a long question is not refused for ever.
    #[tokio::test]
    async fn a_single_place_is_for_every_question() {
        let places = Places::new(0);
        let turn = places.turn(who(1), LONG_WAIT).await.unwrap();
        turn.long().await.unwrap();
        assert!(places.turn(who(2), Duration::ZERO).await.is_none());
        drop(turn);
        assert_eq!(places.free(), 1);
    }

    #[tokio::test]
    async fn whoever_leaves_takes_no_place_along() {
        let places = Places::new(1);
        for polls in (0..6).cycle().take(60) {
            let held = places.turn(who(1), LONG_WAIT).await.unwrap();
            let mut waits = Box::pin(places.turn(who(2), LONG_WAIT));
            for _ in 0..polls {
                tokio::select! {
                    biased;
                    _ = &mut waits => break,
                    () = tokio::task::yield_now() => {}
                }
            }
            drop(held);
            drop(waits);
            assert_eq!(places.free(), 1);
            let line = places.line();
            assert!(line.people.is_empty() && line.waiting.is_empty());
        }
    }
}
