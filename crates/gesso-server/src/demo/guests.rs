//! Who has a copy of the demo, from where, and how much each of them has used
//! up.
//!
//! One person must not be able to take all copies or all room. Behind one
//! address can be an office, though, so an address gets more than a guest. With
//! IPv6 one home has many networks: it gets a /56 or a /48 to itself, so
//! addresses are counted by these.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv6Addr};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tokio::sync::Semaphore;

/// The hash of a session, which is all the server knows of its cookie.
pub(super) type Pass = [u8; 32];

const MINUTE_MS: i64 = 60 * 1000;
/// After this long without a request a copy goes when somebody else needs the
/// place.
pub(super) const IDLE_MS: i64 = 5 * MINUTE_MS;
/// And after this long in any case.
pub(super) const AWAY_MS: i64 = 20 * MINUTE_MS;
/// Changes of one guest that are worked on at the same time, and uploads.
const AT_ONCE: usize = 2;

const MIB: u64 = 1024 * 1024;

/// What one part of the visitors gets.
#[derive(Debug, Clone, Copy)]
pub(super) struct Room {
    pub copies: usize,
    /// Sent to the server, and written into the database because of that.
    pub bytes: u64,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Limits {
    /// Copies there can be at the same time.
    pub copies: usize,
    /// An IPv6 /48. Bytes are those of an hour, here and below.
    pub wide: Room,
    /// An IPv4 address, or an IPv6 /56.
    pub near: Room,
    /// For one copy.
    pub bytes: u64,
    /// The largest the database of a copy may get.
    pub database: u64,
    /// New changes are refused once the folder of a copy has this size.
    pub folder: u64,
    /// What all copies together may take on the disk.
    pub disk: u64,
    /// No new copy is made while the process holds more memory than this.
    /// `None` where nobody can say how much it holds.
    pub memory: Option<u64>,
}

impl Default for Limits {
    fn default() -> Self {
        let room = |copies, mib| Room {
            copies,
            bytes: mib * MIB,
        };
        Self {
            copies: 250,
            wide: room(60, 64),
            near: room(30, 48),
            bytes: 16 * MIB,
            database: 16 * MIB,
            folder: 64 * MIB,
            disk: 2048 * MIB,
            memory: crate::room::for_copies(super::stage::for_pictures()),
        }
    }
}

/// An address without the bits its owner can choose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Net(u32, IpAddr);

impl Net {
    fn v6(ip: Ipv6Addr, bits: u32) -> Self {
        let kept = u128::from(ip) & (u128::MAX << (128 - bits));
        Self(bits, IpAddr::V6(Ipv6Addr::from(kept)))
    }

    fn near(ip: IpAddr) -> Self {
        match ip.to_canonical() {
            IpAddr::V6(ip) => Self::v6(ip, 56),
            v4 => Self(32, v4),
        }
    }

    fn wide(ip: IpAddr) -> Self {
        match ip.to_canonical() {
            IpAddr::V6(ip) => Self::v6(ip, 48),
            v4 => Self(32, v4),
        }
    }
}

/// The address all networks of one connection share, for a rate limit.
pub(super) fn wide(ip: IpAddr) -> IpAddr {
    Net::wide(ip).1
}

/// What somebody used, and until when it counts.
struct Share {
    near: Net,
    wide: Net,
    bytes: u64,
    until: i64,
}

struct Guest<C> {
    share: Share,
    /// Where the last requests came from. A browser can use IPv4 for one and
    /// IPv6 for the next.
    last: [Option<Net>; 2],
    seen: i64,
    turns: Arc<Semaphore>,
    uploads: Arc<Semaphore>,
    /// `None` while it is being made.
    copy: Option<Arc<C>>,
}

impl<C> Guest<C> {
    fn ends(&self) -> i64 {
        self.share.until.min(self.seen + AWAY_MS)
    }

    fn comes_from(&mut self, ip: IpAddr) {
        let v6 = matches!(ip.to_canonical(), IpAddr::V6(_));
        self.last[usize::from(v6)] = Some(Net::near(ip));
    }
}

struct Inner<C> {
    here: HashMap<Pass, Guest<C>>,
    /// Of guests who left before their time, so that nobody gets a new share by
    /// coming back.
    left: Vec<Share>,
}

/// Who has no place left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Full {
    Demo,
    Address,
}

/// Everybody who is here, each with a copy `C`.
pub(super) struct Guests<C> {
    limits: Limits,
    inner: Mutex<Inner<C>>,
}

impl<C> Guests<C> {
    pub(super) fn new(limits: Limits) -> Self {
        Self {
            limits,
            inner: Mutex::new(Inner {
                here: HashMap::new(),
                left: Vec::new(),
            }),
        }
    }

    fn inner(&self) -> MutexGuard<'_, Inner<C>> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Give `pass` a place until `until`. When there is none, or it is `tight`,
    /// the one who has been idle for longest has to go, and the copy is
    /// returned.
    pub(super) fn admit(
        &self,
        pass: Pass,
        ip: IpAddr,
        now: i64,
        until: i64,
        tight: bool,
    ) -> Result<Option<Arc<C>>, Full> {
        let (near, wide) = (Net::near(ip), Net::wide(ip));
        let mut inner = self.inner();
        inner.left.retain(|share| share.until > now);
        let here = &inner.here;
        let count = |of: &dyn Fn(&Share) -> bool| here.values().filter(|g| of(&g.share)).count();
        let limits = &self.limits;
        // From narrow to wide: who leaves the narrow one leaves all of them.
        let (of, full): (Option<Net>, Full) =
            if count(&|share| share.near == near) >= limits.near.copies {
                (Some(near), Full::Address)
            } else if wide != near && count(&|share| share.wide == wide) >= limits.wide.copies {
                (Some(wide), Full::Address)
            } else {
                (None, Full::Demo)
            };
        let mut gone = None;
        if of.is_some() || tight || here.len() >= limits.copies {
            let idle = here
                .iter()
                .filter(|(_, g)| of.is_none_or(|net| g.share.near == net || g.share.wide == net))
                .filter(|(_, g)| now - g.seen >= IDLE_MS && g.copy.is_some())
                .min_by_key(|(_, g)| g.seen)
                .map(|(pass, _)| *pass)
                .ok_or(full)?;
            gone = inner.remove(&idle);
        }
        let mut guest = Guest {
            share: Share {
                near,
                wide,
                bytes: 0,
                until,
            },
            last: [None; 2],
            seen: now,
            turns: Arc::new(Semaphore::new(AT_ONCE)),
            uploads: Arc::new(Semaphore::new(AT_ONCE)),
            copy: None,
        };
        guest.comes_from(ip);
        inner.here.insert(pass, guest);
        Ok(gone)
    }

    /// The copy is ready. `false` when its place is gone already.
    pub(super) fn settle_in(&self, pass: &Pass, copy: Arc<C>) -> bool {
        let mut inner = self.inner();
        let guest = inner.here.get_mut(pass);
        guest.map(|guest| guest.copy = Some(copy)).is_some()
    }

    /// Take the place away. What was used still counts for the address.
    pub(super) fn leave(&self, pass: &Pass) -> Option<Arc<C>> {
        self.inner().remove(pass)
    }

    /// Take the places away whose time is over.
    pub(super) fn over(&self, now: i64) -> Vec<Arc<C>> {
        let mut inner = self.inner();
        let over: Vec<Pass> = inner
            .here
            .iter()
            .filter(|(_, guest)| guest.ends() <= now)
            .map(|(pass, _)| *pass)
            .collect();
        over.iter().filter_map(|pass| inner.remove(pass)).collect()
    }

    pub(super) fn everybody(&self) -> Vec<Arc<C>> {
        let inner = self.inner();
        inner.here.values().filter_map(|g| g.copy.clone()).collect()
    }

    /// When the next copy ends, if nobody does anything until then.
    pub(super) fn next_end(&self) -> Option<i64> {
        self.inner().here.values().map(Guest::ends).min()
    }

    /// When somebody else can have a place, at the latest.
    pub(super) fn next_place(&self) -> Option<i64> {
        let inner = self.inner();
        let free = |g: &Guest<C>| g.share.until.min(g.seen + IDLE_MS);
        inner.here.values().map(free).min()
    }

    pub(super) fn count(&self) -> usize {
        self.inner().here.len()
    }

    /// The copy of a guest at `ip`, and when it ends. `None` for anybody else.
    /// A copy that nobody is `active` in goes.
    pub(super) fn find(
        &self,
        pass: &Pass,
        ip: IpAddr,
        now: i64,
        active: bool,
    ) -> Option<(Arc<C>, i64)> {
        let mut inner = self.inner();
        let guest = inner.here.get_mut(pass)?;
        if guest.ends() <= now {
            return None;
        }
        let copy = guest.copy.clone()?;
        if active {
            guest.seen = now;
        }
        guest.comes_from(ip);
        Some((copy, guest.share.until))
    }

    /// The copies of people who were here from the same address last.
    pub(super) fn beside(&self, ip: IpAddr) -> Vec<Arc<C>> {
        let net = Some(Net::near(ip));
        let inner = self.inner();
        let near = inner.here.values().filter(|g| g.last.contains(&net));
        near.filter_map(|g| g.copy.clone()).collect()
    }

    /// The turns of a guest to change something, or to send a file.
    pub(super) fn turns(&self, pass: &Pass, upload: bool) -> Option<Arc<Semaphore>> {
        let inner = self.inner();
        let guest = inner.here.get(pass)?;
        Some(match upload {
            true => guest.uploads.clone(),
            false => guest.turns.clone(),
        })
    }

    /// Bytes that a guest may still use, for their copy and for all of their
    /// address.
    pub(super) fn left(&self, pass: &Pass) -> u64 {
        let inner = self.inner();
        let limits = &self.limits;
        let Some(guest) = inner.here.get(pass) else {
            return 0;
        };
        let (near, wide) = (guest.share.near, guest.share.wide);
        let mut left = limits
            .near
            .bytes
            .saturating_sub(inner.used(|s| s.near == near));
        if wide != near {
            left = left.min(
                limits
                    .wide
                    .bytes
                    .saturating_sub(inner.used(|s| s.wide == wide)),
            );
        }
        left.min(limits.bytes.saturating_sub(guest.share.bytes))
    }

    pub(super) fn spend(&self, pass: &Pass, bytes: u64) {
        if let Some(guest) = self.inner().here.get_mut(pass) {
            guest.share.bytes = guest.share.bytes.saturating_add(bytes);
        }
    }

    /// What a guest has used up.
    pub(super) fn used(&self, pass: &Pass) -> u64 {
        let inner = self.inner();
        inner.here.get(pass).map_or(0, |guest| guest.share.bytes)
    }
}

impl<C> Inner<C> {
    fn remove(&mut self, pass: &Pass) -> Option<Arc<C>> {
        let guest = self.here.remove(pass)?;
        if guest.share.bytes > 0 {
            self.left.push(guest.share);
        }
        guest.copy
    }

    fn used(&self, of: impl Fn(&Share) -> bool) -> u64 {
        let here = self.here.values().map(|guest| &guest.share);
        let all = here.chain(&self.left).filter(|share| of(share));
        all.fold(0, |sum, share| sum.saturating_add(share.bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: i64 = 60 * MINUTE_MS;

    fn pass(n: usize) -> Pass {
        let mut pass = [0; 32];
        pass[..8].copy_from_slice(&n.to_le_bytes());
        pass
    }

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    /// The copy of guest `n` is `n`.
    fn come(guests: &Guests<usize>, n: usize, from: &str, now: i64) -> Result<Option<usize>, Full> {
        let gone = guests.admit(pass(n), ip(from), now, now + HOUR, false)?;
        assert!(guests.settle_in(&pass(n), Arc::new(n)));
        Ok(gone.map(|gone| *gone))
    }

    fn is_here(guests: &Guests<usize>, n: usize, now: i64) -> bool {
        let found = guests.find(&pass(n), ip("192.0.2.1"), now, true);
        found.is_some_and(|(copy, _)| *copy == n)
    }

    fn plenty() -> Limits {
        Limits {
            copies: 300,
            ..Limits::default()
        }
    }

    #[test]
    fn a_connection_with_many_networks_gets_the_places_of_one() {
        let guests = Guests::new(plenty());
        let mut n = 0;
        let mut come = |from: &str| {
            n += 1;
            come(&guests, n, from, 0)
        };
        // 256 networks of one /56, with 30 guests each.
        let mut got = 0;
        for net in 0..256 {
            for _ in 0..30 {
                got += usize::from(come(&format!("2001:db8:1:{net:x}::1")).is_ok());
            }
        }
        assert_eq!(got, 30);
        // And all /56 of its /48.
        for net in 0..256 {
            while come(&format!("2001:db8:1:{:x}::1", net << 8)).is_ok() {
                got += 1;
            }
        }
        assert_eq!(got, 60);
        assert_eq!(come("2001:db8:1:ff00::1"), Err(Full::Address));
        assert_eq!(come("2001:db8:2::1"), Ok(None));
        assert_eq!(come("203.0.113.9"), Ok(None));
    }

    #[test]
    fn the_guest_who_was_idle_for_longest_makes_room() {
        let mut limits = plenty();
        limits.copies = 3;
        limits.near.copies = 2;
        let guests = Guests::new(limits);
        let (home, office, cafe) = ("192.0.2.1", "192.0.2.2", "192.0.2.3");
        assert_eq!(come(&guests, 1, home, 0), Ok(None));
        assert_eq!(come(&guests, 2, office, 1), Ok(None));
        assert_eq!(come(&guests, 3, office, 2), Ok(None));
        assert_eq!(come(&guests, 4, office, 3), Err(Full::Address));
        assert_eq!(come(&guests, 4, cafe, 3), Err(Full::Demo));
        assert_eq!(guests.next_place(), Some(IDLE_MS));

        assert!(is_here(&guests, 1, 10));
        let later = IDLE_MS + 5;
        // Only somebody of the same address can make room at a full address.
        assert_eq!(come(&guests, 4, office, later), Ok(Some(2)));
        assert!(!is_here(&guests, 2, later));
        assert_eq!(come(&guests, 5, cafe, later), Ok(Some(3)));
        assert_eq!(come(&guests, 6, cafe, later), Err(Full::Demo));
        assert_eq!(come(&guests, 6, cafe, later + 5), Ok(Some(1)));
        assert_eq!(guests.count(), 3);
    }

    #[test]
    fn a_copy_ends_after_an_hour_or_when_nobody_comes_back() {
        let guests = Guests::new(plenty());
        come(&guests, 1, "192.0.2.1", 0).unwrap();
        come(&guests, 2, "192.0.2.1", 0).unwrap();
        assert_eq!(guests.next_end(), Some(AWAY_MS));
        // The first one goes on, the second one does nothing.
        let mut now = 0;
        while now < AWAY_MS {
            now += IDLE_MS;
            assert!(is_here(&guests, 1, now));
        }
        assert!(!is_here(&guests, 2, now), "also before anybody tidies up");
        assert_eq!(guests.over(now), [Arc::new(2)]);
        assert!(guests.over(now).is_empty());
        while now < HOUR - IDLE_MS {
            now += IDLE_MS;
            assert!(is_here(&guests, 1, now));
        }
        assert_eq!(guests.next_end(), Some(HOUR), "an hour is all there is");
        assert!(!is_here(&guests, 1, HOUR));
        assert_eq!(guests.over(HOUR), [Arc::new(1)]);
        assert_eq!((guests.count(), guests.next_end()), (0, None));
    }

    #[test]
    fn without_memory_or_disk_only_an_idle_copy_makes_room() {
        let guests = Guests::new(plenty());
        come(&guests, 1, "192.0.2.1", 0).unwrap();
        let next = |now| guests.admit(pass(2), ip("192.0.2.2"), now, HOUR, true);
        assert_eq!(next(IDLE_MS - 1), Err(Full::Demo));
        // A tab that is only open does not count as use.
        guests
            .find(&pass(1), ip("192.0.2.1"), IDLE_MS - 1, false)
            .unwrap();
        assert_eq!(next(IDLE_MS), Ok(Some(Arc::new(1))));
    }

    #[test]
    fn nobody_can_use_up_everything_alone() {
        let limits = plenty();
        let guests = Guests::new(limits);
        let mut n = 0;
        let mut use_up = |from: &str| {
            let mut used = 0;
            loop {
                n += 1;
                if come(&guests, n, from, 0).is_err() {
                    return used;
                }
                let left = guests.left(&pass(n));
                assert!(left <= limits.bytes);
                guests.spend(&pass(n), left);
                used += left;
            }
        };
        assert_eq!(use_up("192.0.2.1"), limits.near.bytes);
        assert_eq!(use_up("2001:db8:1::1"), limits.near.bytes);
        assert_eq!(
            use_up("2001:db8:1:ff00::1"),
            limits.wide.bytes - limits.near.bytes
        );
        // It is nothing to all the others.
        come(&guests, 9999, "203.0.113.9", 0).unwrap();
        assert_eq!(guests.left(&pass(9999)), limits.bytes);
    }

    #[test]
    fn coming_back_brings_no_new_share_until_the_hour_is_over() {
        let mut limits = plenty();
        limits.near.bytes = limits.bytes;
        let guests = Guests::new(limits);
        let home = "192.0.2.1";
        come(&guests, 1, home, 0).unwrap();
        guests.spend(&pass(1), limits.bytes);
        assert_eq!(guests.left(&pass(1)), 0);
        assert_eq!(guests.leave(&pass(1)), Some(Arc::new(1)));
        come(&guests, 2, home, IDLE_MS).unwrap();
        assert_eq!(guests.left(&pass(2)), 0);
        come(&guests, 3, home, HOUR).unwrap();
        assert_eq!(guests.left(&pass(3)), limits.bytes);
    }

    #[test]
    fn somebody_is_beside_the_copy_only_at_the_same_address() {
        let guests = Guests::new(plenty());
        come(&guests, 1, "192.0.2.1", 0).unwrap();
        let beside = |from: &str| guests.beside(ip(from)).len();
        assert_eq!((beside("192.0.2.1"), beside("192.0.2.2")), (1, 0));
        // The browser goes on by IPv6, and still loads some files by IPv4.
        guests.find(&pass(1), ip("2001:db8:1::1"), 1, true).unwrap();
        assert_eq!((beside("2001:db8:1::2"), beside("192.0.2.1")), (1, 1));
        // From another network.
        guests.find(&pass(1), ip("198.51.100.7"), 2, true).unwrap();
        assert_eq!((beside("198.51.100.7"), beside("192.0.2.1")), (1, 0));
    }
}
