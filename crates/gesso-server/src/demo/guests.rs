//! Who is in the demo, from where, and how much each of them has used up.
//!
//! One person must not be able to take all places or all room. Behind one
//! address can be an office, though, so an address gets more than a guest. With
//! IPv6 one home has many networks: it gets a /56 or a /48 to itself, so
//! addresses are counted by these.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv6Addr};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tokio::sync::Semaphore;

/// The hash of a session, which is all the server knows of its cookie.
pub(super) type Pass = [u8; 32];

/// After this long without a request a guest gives up the place, if somebody
/// else needs it.
pub(super) const IDLE_MS: i64 = 5 * 60 * 1000;
/// Changes of one guest that are worked on at the same time.
const AT_ONCE: usize = 2;

const MIB: u64 = 1024 * 1024;

/// What fits into one part of the demo.
#[derive(Debug, Clone, Copy)]
pub(super) struct Room {
    pub guests: usize,
    /// Sent to the server, and written into the database because of that.
    pub bytes: u64,
}

/// What fits into one hour.
#[derive(Debug, Clone, Copy)]
pub(super) struct Limits {
    pub all: Room,
    /// An IPv6 /48.
    pub wide: Room,
    /// An IPv4 address, or an IPv6 /56.
    pub near: Room,
    /// For one guest.
    pub bytes: u64,
    /// The largest the database may get.
    pub database: u64,
    /// New changes are refused once the folder of the site has this size.
    pub folder: u64,
}

impl Default for Limits {
    fn default() -> Self {
        let room = |guests, mib| Room {
            guests,
            bytes: mib * MIB,
        };
        Self {
            all: room(300, 128),
            wide: room(60, 64),
            near: room(30, 48),
            bytes: 24 * MIB,
            database: 96 * MIB,
            folder: 512 * MIB,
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

struct Guest {
    near: Net,
    wide: Net,
    seen: i64,
    used: u64,
    turns: Arc<Semaphore>,
}

#[derive(Default)]
struct Inner {
    here: HashMap<Pass, Guest>,
    /// Stays when a guest goes, so that nobody gets a new share by coming back.
    used: HashMap<Net, u64>,
    all: u64,
}

/// Who has no place left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Full {
    Demo,
    Address,
}

/// What a guest may still use, and whose limit that is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Left {
    pub bytes: u64,
    pub of: Full,
}

pub(super) struct Guests {
    limits: Limits,
    inner: Mutex<Inner>,
}

impl Guests {
    pub(super) fn new(limits: Limits) -> Self {
        Self {
            limits,
            inner: Mutex::default(),
        }
    }

    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Give `pass` a place. When there is none, the one who has been idle for
    /// longest has to go, and is returned.
    pub(super) fn admit(&self, pass: Pass, ip: IpAddr, now: i64) -> Result<Option<Pass>, Full> {
        let (near, wide) = (Net::near(ip), Net::wide(ip));
        let mut inner = self.inner();
        let here = &mut inner.here;
        let count = |of: &dyn Fn(&Guest) -> bool| here.values().filter(|g| of(g)).count();
        let limits = &self.limits;
        // From narrow to wide: who leaves the narrow one leaves all of them.
        let (of, full): (Option<Net>, Full) = if count(&|g| g.near == near) >= limits.near.guests {
            (Some(near), Full::Address)
        } else if wide != near && count(&|g| g.wide == wide) >= limits.wide.guests {
            (Some(wide), Full::Address)
        } else {
            (None, Full::Demo)
        };
        let mut left = None;
        if of.is_some() || here.len() >= limits.all.guests {
            let idle = here
                .iter()
                .filter(|(_, g)| of.is_none_or(|net| g.near == net || g.wide == net))
                .filter(|(_, g)| now - g.seen >= IDLE_MS)
                .min_by_key(|(_, g)| g.seen)
                .map(|(pass, _)| *pass)
                .ok_or(full)?;
            here.remove(&idle);
            left = Some(idle);
        }
        here.insert(
            pass,
            Guest {
                near,
                wide,
                seen: now,
                used: 0,
                turns: Arc::new(Semaphore::new(AT_ONCE)),
            },
        );
        Ok(left)
    }

    pub(super) fn leave(&self, pass: &Pass) {
        self.inner().here.remove(pass);
    }

    pub(super) fn count(&self) -> usize {
        self.inner().here.len()
    }

    /// Note that a guest is active. `false` for anybody else.
    pub(super) fn seen(&self, pass: &Pass, now: i64) -> bool {
        let mut inner = self.inner();
        let guest = inner.here.get_mut(pass);
        guest.map(|guest| guest.seen = now).is_some()
    }

    /// The turns of a guest to change something.
    pub(super) fn turns(&self, pass: &Pass) -> Option<Arc<Semaphore>> {
        self.inner().here.get(pass).map(|g| g.turns.clone())
    }

    /// What everybody together has used.
    pub(super) fn used(&self) -> u64 {
        self.inner().all
    }

    pub(super) fn left(&self, pass: &Pass) -> Left {
        let inner = self.inner();
        let limits = &self.limits;
        let of = |net: &Net| inner.used.get(net).copied().unwrap_or(0);
        let own = inner.here.get(pass).map_or(0, |guest| {
            limits
                .bytes
                .saturating_sub(guest.used)
                .min(limits.near.bytes.saturating_sub(of(&guest.near)))
                .min(match guest.wide == guest.near {
                    true => u64::MAX,
                    false => limits.wide.bytes.saturating_sub(of(&guest.wide)),
                })
        });
        let all = limits.all.bytes.saturating_sub(inner.all);
        match all < own || all == 0 {
            true => Left {
                bytes: all,
                of: Full::Demo,
            },
            false => Left {
                bytes: own,
                of: Full::Address,
            },
        }
    }

    pub(super) fn spend(&self, pass: &Pass, bytes: u64) {
        let mut inner = self.inner();
        let Inner { here, used, all } = &mut *inner;
        *all = all.saturating_add(bytes);
        let Some(guest) = here.get_mut(pass) else {
            return;
        };
        guest.used = guest.used.saturating_add(bytes);
        let mut add = |net| {
            let sum = used.entry(net).or_default();
            *sum = sum.saturating_add(bytes);
        };
        add(guest.near);
        if guest.wide != guest.near {
            add(guest.wide);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pass(n: usize) -> Pass {
        let mut pass = [0; 32];
        pass[..8].copy_from_slice(&n.to_le_bytes());
        pass
    }

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    #[test]
    fn a_connection_with_many_networks_gets_the_places_of_one() {
        let guests = Guests::new(Limits::default());
        let mut n = 0;
        let mut come = |from: IpAddr| {
            n += 1;
            guests.admit(pass(n), from, 0)
        };
        // 256 networks of one /56, with 30 guests each.
        let mut got = 0;
        for net in 0..256 {
            for _ in 0..30 {
                got += usize::from(come(ip(&format!("2001:db8:1:{net:x}::1"))).is_ok());
            }
        }
        assert_eq!(got, 30);
        // And all /56 of its /48.
        for net in 0..256 {
            let from = ip(&format!("2001:db8:1:{:x}::1", net << 8));
            while come(from).is_ok() {
                got += 1;
            }
        }
        assert_eq!(got, 60);
        assert_eq!(come(ip("2001:db8:1:ff00::1")), Err(Full::Address));
        assert_eq!(come(ip("2001:db8:2::1")), Ok(None));
        assert_eq!(come(ip("203.0.113.9")), Ok(None));
    }

    #[test]
    fn the_guest_who_was_idle_for_longest_makes_room() {
        let mut limits = Limits::default();
        limits.all.guests = 3;
        limits.near.guests = 2;
        let guests = Guests::new(limits);
        let (home, office, cafe) = (ip("192.0.2.1"), ip("192.0.2.2"), ip("192.0.2.3"));
        assert_eq!(guests.admit(pass(1), home, 0), Ok(None));
        assert_eq!(guests.admit(pass(2), office, 1), Ok(None));
        assert_eq!(guests.admit(pass(3), office, 2), Ok(None));
        assert_eq!(guests.admit(pass(4), office, 3), Err(Full::Address));
        assert_eq!(guests.admit(pass(4), cafe, 3), Err(Full::Demo));

        assert!(guests.seen(&pass(1), 10));
        let later = IDLE_MS + 5;
        // Only somebody of the same address can make room at a full address.
        assert_eq!(guests.admit(pass(4), office, later), Ok(Some(pass(2))));
        assert!(!guests.seen(&pass(2), later));
        assert_eq!(guests.admit(pass(5), cafe, later), Ok(Some(pass(3))));
        assert_eq!(guests.admit(pass(6), cafe, later), Err(Full::Demo));
        assert_eq!(guests.admit(pass(6), cafe, later + 5), Ok(Some(pass(1))));
        assert_eq!(guests.count(), 3);
    }

    #[test]
    fn nobody_can_use_up_everything_alone() {
        let limits = Limits::default();
        let guests = Guests::new(limits);
        let mut n = 0;
        let mut use_up = |from: &str| {
            let mut used = 0;
            loop {
                n += 1;
                if guests.admit(pass(n), ip(from), 0).is_err() {
                    return used;
                }
                let left = guests.left(&pass(n)).bytes;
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
        let guest = pass(9999);
        guests.admit(guest, ip("203.0.113.9"), 0).unwrap();
        let left = guests.left(&guest);
        assert_eq!((left.bytes, left.of), (16 * MIB, Full::Demo));
    }

    #[test]
    fn coming_back_brings_no_new_share() {
        let mut limits = Limits::default();
        limits.near.guests = 1;
        limits.near.bytes = limits.bytes;
        let guests = Guests::new(limits);
        let home = ip("192.0.2.1");
        guests.admit(pass(1), home, 0).unwrap();
        guests.spend(&pass(1), limits.bytes);
        assert_eq!(guests.admit(pass(2), home, IDLE_MS), Ok(Some(pass(1))));
        assert_eq!(guests.left(&pass(2)).bytes, 0);
    }
}
