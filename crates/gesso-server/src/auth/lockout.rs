//! Login lockout with exponential back-off. The policy is pure; the tracker
//! takes `now` as an argument so tests need no clock.
//!
//! State is in memory (like the rate limiter): a restart clears it, which is
//! an accepted trade-off for keeping the login path free of extra writes.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{Mutex, MutexGuard};

/// Back-off settings for one kind of key (account or caller).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Policy {
    /// Failures tolerated before any delay.
    pub free_attempts: u32,
    /// Delay after the first failure past the free ones; doubles each time.
    pub base_ms: u64,
    pub max_ms: u64,
    /// Failures are forgotten after this long without a new one.
    pub decay_ms: u64,
}

impl Policy {
    pub const ACCOUNT: Policy = Policy {
        free_attempts: 5,
        base_ms: 1_000,
        max_ms: 15 * 60_000,
        decay_ms: 30 * 60_000,
    };
    pub const CALLER: Policy = Policy {
        free_attempts: 20,
        base_ms: 1_000,
        max_ms: 15 * 60_000,
        decay_ms: 30 * 60_000,
    };

    /// Nothing can be guessed there, so this only spares the provider.
    pub const ANSWER: Policy = Policy {
        free_attempts: 5,
        base_ms: 1_000,
        max_ms: 60_000,
        decay_ms: 10 * 60_000,
    };

    /// Every request counts, since none can be wrong. It spares the mail server.
    pub const FORGOT: Policy = Policy {
        free_attempts: 5,
        base_ms: 10_000,
        max_ms: 15 * 60_000,
        decay_ms: 60 * 60_000,
    };

    /// Lock duration after `failures` consecutive failures.
    pub fn backoff_ms(&self, failures: u32) -> u64 {
        if failures <= self.free_attempts {
            return 0;
        }
        let exp = (failures - self.free_attempts - 1).min(32);
        self.base_ms.saturating_mul(1u64 << exp).min(self.max_ms)
    }
}

#[derive(Debug, Clone, Copy)]
struct Entry {
    failures: u32,
    last_failure: u64,
    locked_until: u64,
}

const MAX_ENTRIES: usize = 10_000;

pub struct Lockout<K> {
    policy: Policy,
    inner: Mutex<HashMap<K, Entry>>,
}

impl<K: Hash + Eq + Clone> Lockout<K> {
    pub fn new(policy: Policy) -> Self {
        Self {
            policy,
            inner: Mutex::new(HashMap::new()),
        }
    }

    /// Count one guess before it is checked, and refuse it while the key is
    /// locked. Checking the lock first and counting a wrong guess afterwards
    /// would let many guesses sent at the same time all pass the check.
    pub fn attempt(&self, key: K, now: u64) -> Result<Attempt<'_, K>, u64> {
        let mut map = self.lock();
        if let Some(e) = map.get(&key).filter(|e| e.locked_until > now) {
            return Err(e.locked_until - now);
        }
        self.count(&mut map, &key, now);
        drop(map);
        Ok(Attempt { lock: self, key })
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<K, Entry>> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `Err(retry_after_ms)` while the key is locked.
    pub fn check(&self, key: &K, now: u64) -> Result<(), u64> {
        match self.lock().get(key) {
            Some(e) if e.locked_until > now => Err(e.locked_until - now),
            _ => Ok(()),
        }
    }

    pub fn record_failure(&self, key: &K, now: u64) {
        self.count(&mut self.lock(), key, now);
    }

    fn count(&self, map: &mut HashMap<K, Entry>, key: &K, now: u64) {
        if !map.contains_key(key) && map.len() >= MAX_ENTRIES {
            let decay = self.policy.decay_ms;
            map.retain(|_, e| now.saturating_sub(e.last_failure) < decay);
            if map.len() >= MAX_ENTRIES {
                if let Some(oldest) = map
                    .iter()
                    .min_by_key(|(_, e)| e.last_failure)
                    .map(|(k, _)| k.clone())
                {
                    map.remove(&oldest);
                }
            }
        }
        let e = map.entry(key.clone()).or_insert(Entry {
            failures: 0,
            last_failure: now,
            locked_until: 0,
        });
        if now.saturating_sub(e.last_failure) >= self.policy.decay_ms {
            e.failures = 0;
        }
        e.failures = e.failures.saturating_add(1);
        e.last_failure = now;
        e.locked_until = now.saturating_add(self.policy.backoff_ms(e.failures));
    }

    pub fn record_success(&self, key: &K) {
        self.lock().remove(key);
    }
}

/// A guess that counts as wrong unless it is settled otherwise, so a request
/// that is dropped half-way stays counted.
#[must_use]
pub struct Attempt<'a, K: Hash + Eq + Clone> {
    lock: &'a Lockout<K>,
    key: K,
}

impl<K: Hash + Eq + Clone> Attempt<'_, K> {
    pub fn right(self) {
        self.lock.record_success(&self.key);
    }

    /// The guess was not looked at, for example because the server is busy.
    pub fn unchecked(self) {
        let mut map = self.lock.lock();
        if let Some(e) = map.get_mut(&self.key) {
            e.failures = e.failures.saturating_sub(1);
            let wait = self.lock.policy.backoff_ms(e.failures);
            e.locked_until = e.locked_until.min(e.last_failure.saturating_add(wait));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: Policy = Policy {
        free_attempts: 3,
        base_ms: 1_000,
        max_ms: 10_000,
        decay_ms: 60_000,
    };

    #[test]
    fn backoff_is_zero_then_doubles_then_caps() {
        assert_eq!(P.backoff_ms(0), 0);
        assert_eq!(P.backoff_ms(3), 0);
        assert_eq!(P.backoff_ms(4), 1_000);
        assert_eq!(P.backoff_ms(5), 2_000);
        assert_eq!(P.backoff_ms(6), 4_000);
        assert_eq!(P.backoff_ms(7), 8_000);
        assert_eq!(P.backoff_ms(8), 10_000);
        assert_eq!(P.backoff_ms(u32::MAX), 10_000);
    }

    #[test]
    fn locks_after_free_attempts_and_unlocks_on_time() {
        let l = Lockout::new(P);
        let k = "a".to_string();
        for _ in 0..3 {
            l.record_failure(&k, 0);
            assert_eq!(l.check(&k, 0), Ok(()));
        }
        l.record_failure(&k, 0);
        assert_eq!(l.check(&k, 0), Err(1_000));
        assert_eq!(l.check(&k, 400), Err(600));
        assert_eq!(l.check(&k, 1_000), Ok(()));
        l.record_failure(&k, 1_000);
        assert_eq!(l.check(&k, 1_000), Err(2_000));
    }

    #[test]
    fn keys_are_independent_and_success_clears() {
        let l = Lockout::new(P);
        let (a, b) = ("a".to_string(), "b".to_string());
        for _ in 0..4 {
            l.record_failure(&a, 0);
        }
        assert!(l.check(&a, 0).is_err());
        assert_eq!(l.check(&b, 0), Ok(()));
        l.record_success(&a);
        assert_eq!(l.check(&a, 0), Ok(()));
    }

    #[test]
    fn failures_decay() {
        let l = Lockout::new(P);
        let k = "a".to_string();
        for _ in 0..4 {
            l.record_failure(&k, 0);
        }
        // After the decay window one more failure starts from scratch.
        l.record_failure(&k, 100_000);
        assert_eq!(l.check(&k, 100_000), Ok(()));
    }

    #[test]
    fn guesses_sent_at_once_are_counted_before_they_are_checked() {
        let l = Lockout::new(P);
        let k = || "a".to_string();
        let open: Vec<_> = (0..20).map(|_| l.attempt(k(), 0)).collect();
        assert_eq!(open.iter().filter(|a| a.is_ok()).count(), 4);
        assert_eq!(l.check(&k(), 0), Err(1_000));
        // A right one clears the count, whatever else is still open.
        open.into_iter().next().unwrap().unwrap().right();
        assert!(l.attempt(k(), 0).is_ok());
    }

    #[test]
    fn a_guess_nobody_looked_at_does_not_count() {
        let l = Lockout::new(P);
        let k = || "a".to_string();
        for _ in 0..10 {
            l.attempt(k(), 0).unwrap().unchecked();
        }
        for _ in 0..4 {
            let _ = l.attempt(k(), 0).unwrap();
        }
        let wait = l.attempt(k(), 0).err();
        assert_eq!(wait, Some(1_000));
        l.attempt(k(), 1_000).unwrap().unchecked();
        let _ = l.attempt(k(), 2_000).unwrap();
        assert_eq!(l.check(&k(), 2_000), Err(2_000), "the second wait");
    }
}
