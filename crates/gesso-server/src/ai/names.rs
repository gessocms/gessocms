//! Looking up the addresses of names, for everything that calls another server.
//!
//! The resolver of the system blocks a thread for as long as the name servers
//! take, and nothing can stop it. The rule for these threads:
//!
//! - A lookup has a place until it has really ended, also when nobody waits
//!   for the answer any more. A host is looked up once at a time, so it never
//!   has more than one place, and everybody who wants it gets that answer.
//! - Every feature has places of its own: for its own work as many as it does
//!   at once, and apart from them a few for hosts that people try by hand. One
//!   person has one place at most, whatever they do.
//! - Hosts that are written in the code need no place. There are only a few.
//! - Whoever finds no place gets [`EgressError::Busy`]. Nobody asked the host,
//!   so that is never told as its failure, never remembered and never counted
//!   as an attempt.

use super::egress::{self, EgressError};
use std::collections::HashMap;
use std::io;
use std::net::IpAddr;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;
use tokio::sync::{watch, OwnedSemaphorePermit, Semaphore};

/// Longest wait for a place. Shorter than any limit around a lookup, which
/// could not tell this wait from a host that is slow.
const FOR_PLACE: Duration = Duration::from_secs(1);
/// Longest wait for an answer.
const FOR_ANSWER: Duration = Duration::from_secs(5);
/// Places of all features together. Published files, passwords and pictures
/// use the same threads, of which there are 512.
const MOST: usize = 64;

/// [`EgressError::Busy`] for people.
pub(crate) const BUSY: &str =
    "This site is still looking up other addresses. Try again in a moment.";

/// What a name is looked up for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Feature {
    Ai,
    Apps,
    /// Head office and its locations.
    Brand,
    /// `gesso mcp`, which talks to one site.
    Bridge,
    Deploys,
    Fonts,
    /// Notices of forms, each through a mail server of its own.
    FormMail,
    Imports,
    Mail,
    /// The own address of this site.
    Reach,
    /// Signing in with a provider. Take [`ResolverFor::feature`] when somebody
    /// signs in, because the host is a saved one, and [`ResolverFor::person`]
    /// when an owner sets a provider up.
    ///
    /// [`ResolverFor::feature`]: super::egress::ResolverFor::feature
    /// [`ResolverFor::person`]: super::egress::ResolverFor::person
    SignIn,
    /// Other installations that this team looks after.
    Sites,
    Turnstile,
    /// The list of releases of Gesso.
    Updates,
    Webhooks,
}

const FEATURES: [Feature; Feature::Webhooks as usize + 1] = {
    use Feature::*;
    [
        Ai, Apps, Brand, Bridge, Deploys, Fonts, FormMail, Imports, Mail, Reach, SignIn, Sites,
        Turnstile, Updates, Webhooks,
    ]
};

impl Feature {
    /// Places for its own work, and for people. None where nobody asks so.
    const fn places(self) -> [usize; 2] {
        match self {
            Self::Ai | Self::Apps => [0, 12],
            Self::Brand => [2, 1],
            // One for each kind of target.
            Self::Deploys => [4, 0],
            // Mail goes out one by one, but a server that hangs must not hold
            // up the mail of other sites.
            Self::FormMail => [4, 0],
            Self::Mail => [4, 1],
            // The files of one import, and the feed of the next.
            Self::Imports => [crate::import::migrate::DOWNLOADS + 1, 0],
            // A provider can have its endpoints on different hosts.
            Self::SignIn => [4, 1],
            Self::Webhooks => [crate::webhooks::deliver::MAX_PARALLEL, 1],
            Self::Bridge | Self::Fonts | Self::Reach | Self::Sites | Self::Turnstile => [1, 0],
            // It asks one host, which is written in the code.
            Self::Updates => [0, 0],
        }
    }
}

const _: () = {
    let (mut at, mut all) = (0, 0);
    while at < FEATURES.len() {
        assert!(FEATURES[at] as usize == at, "in the order of the features");
        let [own, people] = FEATURES[at].places();
        all += own + people;
        at += 1;
    }
    assert!(all <= MOST);
};

/// Whether `host` is written in the code.
fn is_known(host: &str) -> bool {
    let fonts = gesso_render::WEBFONT_HOSTS.iter();
    let mut fonts = fonts.flat_map(|one| [Some(one.host), one.files]).flatten();
    [
        egress::HOSTS,
        crate::deploy::http::PROVIDERS,
        crate::forms::mail::RESEND_HOSTS,
        crate::forms::turnstile::HOSTS,
        crate::host::updates::HOSTS,
    ]
    .iter()
    .any(|hosts| hosts.contains(&host))
        || fonts.any(|font| font == host)
}

type Answer = Result<Vec<IpAddr>, EgressError>;
type Ask = dyn Fn(&str) -> io::Result<Vec<IpAddr>> + Send + Sync;
type Running = Mutex<HashMap<String, watch::Receiver<Option<Answer>>>>;
/// Free again when it is dropped. Empty for hosts that need none.
type Place = Vec<OwnedSemaphorePermit>;

static NAMES: LazyLock<Names> = LazyLock::new(|| Names::new(system));

/// The addresses of `host`, which `person` chose, if anybody did.
pub(super) async fn lookup(feature: Feature, person: Option<&str>, host: &str) -> Answer {
    NAMES.lookup(feature, person, host).await
}

fn system(host: &str) -> io::Result<Vec<IpAddr>> {
    #[cfg(test)]
    if let Some(answer) = waits::answer(host) {
        return answer;
    }
    crate::outbound::lookup(host)
}

struct Names {
    ask: Arc<Ask>,
    places: [[Arc<Semaphore>; 2]; FEATURES.len()],
    /// The one place of everybody who has a lookup running or waiting.
    people: Mutex<HashMap<String, Weak<Semaphore>>>,
    running: Arc<Running>,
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
            places: FEATURES.map(|one| one.places().map(|many| Arc::new(Semaphore::new(many)))),
            people: Mutex::default(),
            running: Arc::default(),
        }
    }

    async fn lookup(&self, feature: Feature, person: Option<&str>, host: &str) -> Answer {
        if let Ok(ip) = host.parse::<IpAddr>() {
            return Ok(vec![ip.to_canonical()]);
        }
        let mut answer = match self.running(host) {
            Some(answer) => answer,
            None if is_known(host) => self.start(host, Place::new()),
            None => {
                let place = self.place(feature, person);
                match tokio::time::timeout(FOR_PLACE, place).await {
                    Ok(place) => self.start(host, place),
                    // Unless somebody else asks for the same host by now.
                    Err(_) => self.running(host).ok_or(EgressError::Busy)?,
                }
            }
        };
        let answer = answer.wait_for(Option::is_some);
        let answer = tokio::time::timeout(FOR_ANSWER, answer)
            .await
            .map_err(|_| EgressError::Timeout)?;
        let answer = answer.map_or(None, |answer| answer.clone());
        answer.unwrap_or(Err(EgressError::Dns))
    }

    fn running(&self, host: &str) -> Option<watch::Receiver<Option<Answer>>> {
        open(&self.running).get(host).cloned()
    }

    async fn place(&self, feature: Feature, person: Option<&str>) -> Place {
        let all = &self.places[feature as usize][usize::from(person.is_some())];
        // Their own first, so that one person fills no line either.
        let own = person.map(|person| self.of(person));
        let mut place = Place::new();
        for turn in own.into_iter().chain([Arc::clone(all)]) {
            // Fails only if a semaphore was closed, which nobody does.
            place.extend(turn.acquire_owned().await);
        }
        place
    }

    fn of(&self, person: &str) -> Arc<Semaphore> {
        let mut people = open(&self.people);
        people.retain(|_, own| own.strong_count() > 0);
        let own = people.entry(person.to_owned()).or_default();
        own.upgrade().unwrap_or_else(|| {
            let new = Arc::new(Semaphore::new(1));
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
    /// Longer than anybody waits for an answer.
    const LONG: Duration = Duration::from_secs(6);
    static HELD: Mutex<Vec<(String, usize, usize)>> = Mutex::new(Vec::new());

    /// Names below `<group>.waits.test` keep a thread for a while, those that
    /// begin with "long" for longer. "here" is this computer, found at once.
    /// No test asks for a real provider.
    pub(super) fn answer(host: &str) -> Option<io::Result<Vec<IpAddr>>> {
        if is_known(host) {
            return Some(Err(io::ErrorKind::NotFound.into()));
        }
        let group = host.strip_suffix(".waits.test")?.rsplit('.').next()?;
        if host.starts_with("here") {
            return Some(Ok(vec![IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)]));
        }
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
        std::thread::sleep(if host.starts_with("long") { LONG } else { HOLD });
        count(false);
        Some(Err(io::ErrorKind::TimedOut.into()))
    }

    /// Takes places for a while: gives up on `many` names of this group.
    pub(crate) async fn fill(feature: Feature, person: Option<&str>, group: &str, many: usize) {
        for n in 0..many {
            let host = format!("long{n}.{group}.waits.test");
            let asked = lookup(feature, person, &host);
            let _ = tokio::time::timeout(Duration::from_millis(20), asked).await;
        }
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
    async fn give_up_on(names: &Names, feature: Feature, person: Option<&str>, many: usize) {
        for n in 0..many {
            let host = format!("{n}.{person:?}.{feature:?}.test");
            let asked = names.lookup(feature, person, &host);
            let gone = tokio::time::timeout(Duration::from_millis(5), asked).await;
            assert!(gone.is_err());
        }
    }

    async fn quick(names: &Names, feature: Feature, person: Option<&str>) -> Answer {
        let host = format!("quick.{person:?}.{feature:?}.test");
        names.lookup(feature, person, &host).await
    }

    fn found() -> Answer {
        Ok(vec![FOUND])
    }

    #[tokio::test]
    async fn one_person_has_one_place_and_a_few_do_not_fill_a_feature() {
        use Feature::{Ai, Apps, Webhooks};
        let (stuck, names) = Stuck::names();
        for person in ["a", "b", "c", "d", "e"] {
            for feature in [Apps, Ai, Webhooks] {
                give_up_on(&names, feature, Some(person), 10).await;
            }
        }
        assert_eq!(stuck.most.load(SeqCst), 5);
        // Nobody waits behind them, and they hear why they have to wait.
        assert_eq!(quick(&names, Apps, Some("ed")).await, found());
        assert_eq!(quick(&names, Ai, Some("ed")).await, found());
        let asked = stuck.asked.load(SeqCst);
        let refused = quick(&names, Apps, Some("a")).await;
        assert_eq!(refused, Err(EgressError::Busy));
        assert_eq!(stuck.asked.load(SeqCst), asked);

        stuck.let_go();
        assert_eq!(quick(&names, Apps, Some("a")).await, found());
    }

    #[tokio::test]
    async fn features_do_not_take_places_of_each_other_or_of_people() {
        use Feature::{Mail, SignIn, Webhooks};
        let (stuck, names) = Stuck::names();
        let own = Webhooks.places()[0];
        give_up_on(&names, Webhooks, None, own + 5).await;
        assert_eq!(stuck.most.load(SeqCst), own);
        let refused = quick(&names, Webhooks, None).await;
        assert_eq!(refused, Err(EgressError::Busy));
        // A test by hand still gets through, and so does everything else.
        assert_eq!(quick(&names, Webhooks, Some("o")).await, found());
        assert_eq!(quick(&names, Mail, None).await, found());
        // An owner who tries a provider does not keep anybody from signing in.
        give_up_on(&names, SignIn, Some("o"), 3).await;
        assert_eq!(quick(&names, SignIn, None).await, found());
        stuck.let_go();
    }

    #[tokio::test]
    async fn known_hosts_do_not_wait_for_a_place() {
        use Feature::{Ai, Mail};
        let (stuck, names) = Stuck::names();
        for n in 0..Ai.places()[1] {
            give_up_on(&names, Ai, Some(&n.to_string()), 1).await;
        }
        give_up_on(&names, Mail, None, Mail.places()[0]).await;
        let refused = quick(&names, Ai, Some("ed")).await;
        assert_eq!(refused, Err(EgressError::Busy));
        let asked = stuck.asked.load(SeqCst);
        // Also when that same person already has a place.
        give_up_on(&names, Ai, Some("ed"), 1).await;
        for (feature, person, host) in [
            (Ai, Some("ed"), "api.openai.com"),
            (Mail, None, "api.resend.com"),
        ] {
            let sent = names.lookup(feature, person, host);
            let hangs = tokio::time::timeout(Duration::from_millis(20), sent).await;
            assert!(hangs.is_err());
        }
        assert_eq!(stuck.asked.load(SeqCst), asked + 2);
        stuck.let_go();
        for host in [
            "api.anthropic.com",
            "api.netlify.com",
            "challenges.cloudflare.com",
            "fonts.gstatic.com",
            "github.com",
        ] {
            assert!(is_known(host), "{host}");
        }
        assert!(!is_known("api.openai.com.evil.test"));
    }

    #[tokio::test]
    async fn all_features_together_have_a_fixed_number_of_threads() {
        let (stuck, names) = Stuck::names();
        let mut all = 0;
        for feature in FEATURES {
            let [own, people] = feature.places();
            give_up_on(&names, feature, None, own + 2).await;
            for n in 0..people + 2 {
                let person = format!("{feature:?} {n}");
                give_up_on(&names, feature, Some(&person), 1).await;
            }
            all += own + people;
        }
        assert_eq!(stuck.most.load(SeqCst), all);
        assert!(all <= MOST);
        stuck.let_go();
        for feature in FEATURES {
            let [own, people] = feature.places();
            let person = (own == 0).then_some("ed");
            let answer = match own + people {
                0 => Err(EgressError::Busy),
                _ => found(),
            };
            assert_eq!(quick(&names, feature, person).await, answer);
        }
        // Nothing is kept about anybody afterwards.
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(open(&names.running).is_empty());
        drop(names.of("somebody"));
        assert_eq!(open(&names.people).len(), 1);
    }

    #[tokio::test]
    async fn one_name_is_asked_for_once_at_a_time() {
        let (stuck, names) = Stuck::names();
        let same = |feature| {
            let names = Arc::clone(&names);
            tokio::spawn(async move { names.lookup(feature, None, "same.test").await })
        };
        // More than there are places, and one place is enough for them.
        let mut asked: Vec<_> = (0..40).map(|_| same(Feature::Reach)).collect();
        asked.push(same(Feature::Mail));
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(stuck.asked.load(SeqCst), 1);
        stuck.let_go();
        for one in asked {
            assert_eq!(one.await.unwrap(), found());
        }
        // A new question gets a new answer.
        assert!(same(Feature::Reach).await.unwrap().is_ok());
        assert_eq!(stuck.asked.load(SeqCst), 2);
    }

    #[tokio::test]
    async fn addresses_need_no_lookup_and_no_answer_is_an_error() {
        let ask = async |names: &Names, host| names.lookup(Feature::Reach, None, host).await;
        let names = Names::new(|_| Ok(Vec::new()));
        let mapped = ask(&names, "::ffff:127.0.0.1").await;
        assert_eq!(mapped, Ok(vec!["127.0.0.1".parse().unwrap()]));
        assert_eq!(ask(&names, "empty.test").await, Err(EgressError::Dns));
        let names = Names::new(|_| panic!("a broken resolver"));
        assert_eq!(ask(&names, "broken.test").await, Err(EgressError::Dns));
        assert!(open(&names.running).is_empty());
        let here = lookup(Feature::Reach, None, "localhost").await.unwrap();
        assert!(here.iter().all(IpAddr::is_loopback));
    }
}
