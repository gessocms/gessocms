//! How long a sign-in lasts: at most so long, and at most so long unused.

use crate::sessions::Asked;
use crate::{audit, meta, DbError};
use sqlx::SqlitePool;

const MINUTE: i64 = 60_000;
const DAY: i64 = 24 * 60 * MINUTE;

/// `meta` keys. The session lookup reads the first one with every request.
const IDLE_KEY: &str = "session_idle_ms";
const LONGEST_KEY: &str = "session_longest_ms";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lifetimes {
    /// A session nobody used for this long has ended.
    pub idle: i64,
    /// A session ends this long after the sign-in, used or not.
    pub longest: i64,
}

impl Default for Lifetimes {
    /// Long enough unused for a weekend.
    fn default() -> Self {
        Self {
            idle: 3 * DAY,
            longest: 7 * DAY,
        }
    }
}

impl Lifetimes {
    /// Nobody can lock everyone out with a lifetime of a second.
    pub fn valid(self) -> bool {
        (15 * MINUTE..=self.longest).contains(&self.idle)
            && (60 * MINUTE..=90 * DAY).contains(&self.longest)
    }

    /// The limits as far as the session lookup needs them.
    pub(crate) fn with_idle(stored: Option<String>) -> Self {
        let default = Self::default();
        let idle = parse(stored, default.idle);
        let known = (15 * MINUTE..=90 * DAY).contains(&idle);
        Self {
            idle: if known { idle } else { default.idle },
            ..default
        }
    }

    /// How old the note about the last use may get before it is written anew.
    /// The hot path only reads until then.
    pub fn grain(self) -> i64 {
        (self.idle / 12).clamp(MINUTE, 10 * MINUTE)
    }

    /// Sessions last used before this have ended.
    pub fn unused_since(self, now: i64) -> i64 {
        now - self.idle
    }
}

fn parse(value: Option<String>, default: i64) -> i64 {
    value.and_then(|v| v.parse().ok()).unwrap_or(default)
}

/// The limits in force. Stored values nobody could have chosen are ignored.
pub async fn get(pool: &SqlitePool) -> Result<Lifetimes, DbError> {
    let default = Lifetimes::default();
    let stored = Lifetimes {
        idle: parse(meta::get(pool, IDLE_KEY).await?, default.idle),
        longest: parse(meta::get(pool, LONGEST_KEY).await?, default.longest),
    };
    Ok(if stored.valid() { stored } else { default })
}

/// Store new limits. They hold for sessions that exist as well, except that a
/// longer one does not extend what was promised at the sign-in. The session
/// that asks counts as used now, so whoever sets a short limit stays signed in.
pub async fn set(
    pool: &SqlitePool,
    asked: Asked<'_>,
    to: Lifetimes,
    current: &[u8],
    actor: &str,
    ip: Option<&str>,
    now: i64,
) -> Result<(), DbError> {
    let from = get(pool).await?;
    let mut tx = asked.begin(pool).await?;
    meta::set(&mut *tx, IDLE_KEY, Some(&to.idle.to_string())).await?;
    meta::set(&mut *tx, LONGEST_KEY, Some(&to.longest.to_string())).await?;
    sqlx::query("UPDATE sessions SET seen_at = ? WHERE token_hash = ?")
        .bind(now)
        .bind(current)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "UPDATE sessions SET expires_at = created_at + ?1
         WHERE expires_at > created_at + ?1 AND token_hash <> ?2",
    )
    .bind(to.longest)
    .bind(current)
    .execute(&mut *tx)
    .await?;
    // Whoever asks may have signed in longer ago than the new limit.
    sqlx::query("UPDATE sessions SET expires_at = min(expires_at, ?1 + ?2) WHERE token_hash = ?3")
        .bind(now)
        .bind(to.longest)
        .bind(current)
        .execute(&mut *tx)
        .await?;
    let hours = |ms: i64| format!("{} h", ms as f64 / (60 * MINUTE) as f64);
    let detail = audit::changes(&[
        ("unused", &hours(from.idle), &hours(to.idle)),
        ("at most", &hours(from.longest), &hours(to.longest)),
    ]);
    if !detail.is_empty() {
        audit::record(
            &mut *tx,
            "session_lifetime",
            Some(actor),
            None,
            ip,
            Some(&detail),
        )
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_that_would_lock_people_out_are_refused() {
        let hours = |idle: i64, longest: i64| Lifetimes {
            idle: idle * 60 * MINUTE,
            longest: longest * 60 * MINUTE,
        };
        assert!(Lifetimes::default().valid());
        assert!(hours(1, 1).valid() && hours(720, 2160).valid());
        for bad in [hours(0, 24), hours(25, 24), hours(1, 0), hours(1, 2161)] {
            assert!(!bad.valid(), "{bad:?}");
        }
        assert!(hours(-1, 24).idle < 0 && !hours(-1, 24).valid());
    }

    #[test]
    fn the_last_use_is_written_far_more_often_than_a_session_can_end() {
        for minutes in [15, 60, 480, 4320, 43_200] {
            let l = Lifetimes {
                idle: minutes * MINUTE,
                longest: 90 * DAY,
            };
            assert!(l.grain() >= MINUTE && l.grain() * 12 <= l.idle.max(12 * MINUTE));
        }
    }

    #[tokio::test]
    async fn damaged_values_fall_back_to_the_defaults() {
        let pool = crate::test_pool().await;
        assert_eq!(get(&pool).await.unwrap(), Lifetimes::default());
        for bad in ["", "x", "0", "-5", "99999999999999"] {
            meta::set(&pool, IDLE_KEY, Some(bad)).await.unwrap();
            assert_eq!(get(&pool).await.unwrap(), Lifetimes::default(), "{bad}");
        }
    }
}
