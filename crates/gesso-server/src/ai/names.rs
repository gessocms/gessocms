//! Looking up the addresses of names, for everything that calls another server.
//!
//! The resolver of the system blocks a thread for as long as the name servers
//! take, and nothing can stop it. So a lookup keeps its place until it has
//! really ended, also when nobody waits for the answer any more. Published
//! files, passwords and pictures need the same pool of threads.

use super::egress::EgressError;
use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, ToSocketAddrs};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;
use tokio::sync::{watch, OwnedSemaphorePermit, Semaphore};

/// Longest wait for an answer, with the wait for a place.
const WAIT: Duration = Duration::from_secs(5);
/// Lookups of one feature at the same time. Each has its own places, so none
/// can take those of another.
const PLACES: usize = 4;
/// How many of them one person can have.
const EACH: usize = 2;

/// What a name is looked up for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Feature {
    /// Whatever has no places of its own, for hosts that nobody picks freely.
    Other,
    Ai,
    Apps,
    Deploys,
    Imports,
    Mail,
    Webhooks,
}

const FEATURES: usize = Feature::Webhooks as usize + 1;

type Answer = Result<Vec<IpAddr>, EgressError>;
type Ask = dyn Fn(&str) -> io::Result<Vec<IpAddr>> + Send + Sync;
type Running = Mutex<HashMap<String, watch::Receiver<Option<Answer>>>>;

static NAMES: LazyLock<Names> = LazyLock::new(|| Names::new(system));

/// The addresses of `host`. `person` is empty when the feature acts on its own.
pub(super) async fn lookup(feature: Feature, person: &str, host: &str) -> Answer {
    NAMES.lookup(feature, person, host).await
}

fn system(host: &str) -> io::Result<Vec<IpAddr>> {
    #[cfg(test)]
    if let Some(answer) = waits::answer(host) {
        return answer;
    }
    let found = (host, 0).to_socket_addrs()?;
    Ok(found.map(|found| found.ip()).collect())
}

struct Names {
    ask: Arc<Ask>,
    places: [Arc<Semaphore>; FEATURES],
    /// Only people who have a lookup running or waiting.
    people: Mutex<HashMap<(Feature, String), Weak<Semaphore>>>,
    /// Hosts that are looked up right now. Whoever wants the same one waits
    /// for the same answer.
    running: Arc<Running>,
}

struct Place {
    // `None` only if a semaphore was closed, which nobody does.
    _all: Option<OwnedSemaphorePermit>,
    _own: Option<OwnedSemaphorePermit>,
}

/// Owned by the thread that asks.
struct Lookup {
    host: String,
    running: Arc<Running>,
    _place: Place,
}

impl Drop for Lookup {
    fn drop(&mut self) {
        open(&self.running).remove(&self.host);
    }
}

fn open<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Names {
    fn new(ask: impl Fn(&str) -> io::Result<Vec<IpAddr>> + Send + Sync + 'static) -> Self {
        Self {
            ask: Arc::new(ask),
            places: std::array::from_fn(|_| Arc::new(Semaphore::new(PLACES))),
            people: Mutex::default(),
            running: Arc::default(),
        }
    }

    async fn lookup(&self, feature: Feature, person: &str, host: &str) -> Answer {
        if let Ok(ip) = host.parse::<IpAddr>() {
            return Ok(vec![ip.to_canonical()]);
        }
        let answer = async {
            let known = open(&self.running).get(host).cloned();
            let mut answer = match known {
                Some(answer) => answer,
                None => self.start(host, self.place(feature, person).await),
            };
            let answer = answer.wait_for(Option::is_some).await;
            answer.map_or(None, |answer| answer.clone())
        };
        tokio::time::timeout(WAIT, answer)
            .await
            .map_err(|_| EgressError::Timeout)?
            .unwrap_or(Err(EgressError::Dns))
    }

    async fn place(&self, feature: Feature, person: &str) -> Place {
        // Their own turn first, so that one person fills no line either.
        let own = match person.is_empty() {
            true => None,
            false => self.of(feature, person).acquire_owned().await.ok(),
        };
        let all = Arc::clone(&self.places[feature as usize]);
        Place {
            _all: all.acquire_owned().await.ok(),
            _own: own,
        }
    }

    fn of(&self, feature: Feature, person: &str) -> Arc<Semaphore> {
        let mut people = open(&self.people);
        people.retain(|_, own| own.strong_count() > 0);
        let own = people.entry((feature, person.to_owned())).or_default();
        own.upgrade().unwrap_or_else(|| {
            let new = Arc::new(Semaphore::new(EACH));
            *own = Arc::downgrade(&new);
            new
        })
    }

    fn start(&self, host: &str, place: Place) -> watch::Receiver<Option<Answer>> {
        let mut running = open(&self.running);
        // Somebody may have begun while this one waited for a place.
        if let Some(answer) = running.get(host) {
            return answer.clone();
        }
        let (tell, answer) = watch::channel(None);
        running.insert(host.to_owned(), answer.clone());
        drop(running);
        let lookup = Lookup {
            host: host.to_owned(),
            running: Arc::clone(&self.running),
            _place: place,
        };
        let ask = Arc::clone(&self.ask);
        tokio::task::spawn_blocking(move || {
            let found = distinct(ask(&lookup.host));
            drop(lookup);
            tell.send_replace(Some(found));
        });
        answer
    }
}

fn distinct(found: io::Result<Vec<IpAddr>>) -> Answer {
    let mut ips = Vec::new();
    for ip in found.map_err(|_| EgressError::Dns)? {
        let ip = ip.to_canonical();
        if !ips.contains(&ip) {
            ips.push(ip);
        }
    }
    match ips.is_empty() {
        true => Err(EgressError::Dns),
        false => Ok(ips),
    }
}

/// Stands in for name servers that do not answer, for tests of features.
#[cfg(test)]
pub(crate) mod waits {
    use super::*;

    const HOLD: Duration = Duration::from_millis(1500);
    static HELD: Mutex<Vec<(String, usize, usize)>> = Mutex::new(Vec::new());

    /// Names below `<group>.waits.test` keep a thread for a while.
    pub(super) fn answer(host: &str) -> Option<io::Result<Vec<IpAddr>>> {
        let group = host.strip_suffix(".waits.test")?.rsplit('.').next()?;
        let count = |more: bool| {
            let mut held = open(&HELD);
            let at = held.iter().position(|one| one.0 == group);
            let at = at.unwrap_or_else(|| {
                held.push((group.to_owned(), 0, 0));
                held.len() - 1
            });
            let (_, now, most) = &mut held[at];
            *now = if more { *now + 1 } else { *now - 1 };
            *most = (*most).max(*now);
        };
        count(true);
        std::thread::sleep(HOLD);
        count(false);
        Some(Err(io::ErrorKind::TimedOut.into()))
    }

    /// The most threads that names of this group had at the same time.
    pub(crate) fn most(group: &str) -> usize {
        let held = open(&HELD);
        held.iter()
            .find(|one| one.0 == group)
            .map_or(0, |one| one.2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    use std::sync::Condvar;

    const FOUND: IpAddr = IpAddr::V4(std::net::Ipv4Addr::new(203, 0, 113, 7));

    /// Name servers that keep a thread until they are let go, or a test
    /// failed. Names that begin with "quick" have an answer at once.
    #[derive(Default)]
    struct Stuck {
        free: Mutex<bool>,
        changed: Condvar,
        now: AtomicUsize,
        most: AtomicUsize,
        asked: AtomicUsize,
    }

    impl Stuck {
        fn names() -> (Arc<Self>, Arc<Names>) {
            let stuck = Arc::new(Self::default());
            let of_names = Arc::clone(&stuck);
            let names = Names::new(move |host| {
                of_names.answer(host);
                Ok(vec![FOUND, FOUND])
            });
            (stuck, Arc::new(names))
        }

        fn answer(&self, host: &str) {
            self.asked.fetch_add(1, SeqCst);
            if host.starts_with("quick") {
                return;
            }
            self.most
                .fetch_max(self.now.fetch_add(1, SeqCst) + 1, SeqCst);
            let limit = Duration::from_secs(10);
            let free = open(&self.free);
            drop(self.changed.wait_timeout_while(free, limit, |free| !*free));
            self.now.fetch_sub(1, SeqCst);
        }

        fn let_go(&self) {
            *open(&self.free) = true;
            self.changed.notify_all();
        }
    }

    /// Asks for many names, and gives up on each a moment later.
    async fn give_up_on(names: &Names, feature: Feature, person: &str, many: usize) {
        for n in 0..many {
            let host = format!("{n}.{person}.{feature:?}.test");
            let asked = names.lookup(feature, person, &host);
            let gone = tokio::time::timeout(Duration::from_millis(5), asked).await;
            assert!(gone.is_err());
        }
    }

    async fn is_quick(names: &Names, feature: Feature, person: &str) -> bool {
        let host = format!("quick.{person}.{feature:?}.test");
        let asked = names.lookup(feature, person, &host);
        let answer = tokio::time::timeout(Duration::from_secs(1), asked).await;
        answer == Ok(Ok(vec![FOUND]))
    }

    #[tokio::test]
    async fn a_lookup_nobody_waits_for_keeps_its_place() {
        let (stuck, names) = Stuck::names();
        give_up_on(&names, Feature::Apps, "vi", 30).await;
        assert_eq!(stuck.most.load(SeqCst), EACH);
        assert!(is_quick(&names, Feature::Apps, "ed").await);
        assert!(!is_quick(&names, Feature::Apps, "vi").await);
        assert!(is_quick(&names, Feature::Ai, "vi").await);

        // Several people together fill one feature, and no other.
        for person in ["a", "b", "c", "d"] {
            give_up_on(&names, Feature::Apps, person, 5).await;
        }
        assert_eq!(stuck.most.load(SeqCst), PLACES);
        assert!(!is_quick(&names, Feature::Apps, "ed").await);
        assert!(is_quick(&names, Feature::Webhooks, "").await);

        stuck.let_go();
        assert!(is_quick(&names, Feature::Apps, "ed").await);
        assert!(is_quick(&names, Feature::Apps, "vi").await);
    }

    #[tokio::test]
    async fn all_features_together_have_a_fixed_number_of_threads() {
        use Feature::*;
        let (stuck, names) = Stuck::names();
        let all = [Other, Ai, Apps, Deploys, Imports, Mail, Webhooks];
        assert_eq!(all.len(), FEATURES);
        for feature in all {
            give_up_on(&names, feature, "", 10).await;
        }
        assert_eq!(stuck.most.load(SeqCst), FEATURES * PLACES);
        stuck.let_go();
        for feature in all {
            assert!(is_quick(&names, feature, "").await, "{feature:?}");
        }
        // Nothing is kept about anybody afterwards.
        assert!(open(&names.running).is_empty());
    }

    #[tokio::test]
    async fn one_name_is_asked_for_once_at_a_time() {
        let (stuck, names) = Stuck::names();
        let same = |feature| {
            let names = Arc::clone(&names);
            tokio::spawn(async move { names.lookup(feature, "", "same.test").await })
        };
        let mut asked: Vec<_> = (0..40).map(|_| same(Feature::Other)).collect();
        asked.push(same(Feature::Mail));
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(stuck.asked.load(SeqCst), 1);
        stuck.let_go();
        for one in asked {
            assert_eq!(one.await.unwrap(), Ok(vec![FOUND]));
        }
        // A new question gets a new answer.
        assert!(same(Feature::Other).await.unwrap().is_ok());
        assert_eq!(stuck.asked.load(SeqCst), 2);
    }

    #[tokio::test]
    async fn addresses_need_no_lookup_and_no_answer_is_an_error() {
        let names = Names::new(|_| Ok(Vec::new()));
        let mapped = names.lookup(Feature::Other, "", "::ffff:127.0.0.1").await;
        assert_eq!(mapped, Ok(vec!["127.0.0.1".parse().unwrap()]));
        let empty = names.lookup(Feature::Other, "", "empty.test").await;
        assert_eq!(empty, Err(EgressError::Dns));
        let names = Names::new(|_| panic!("a broken resolver"));
        let broken = names.lookup(Feature::Other, "", "broken.test").await;
        assert_eq!(broken, Err(EgressError::Dns));
        assert!(open(&names.running).is_empty());
        let here = lookup(Feature::Other, "", "localhost").await.unwrap();
        assert!(here.iter().all(IpAddr::is_loopback));
    }
}
