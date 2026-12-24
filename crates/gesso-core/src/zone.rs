//! Time zones, with daylight saving time of every year.
//!
//! The rules come along as data (the time zone database of IANA, about 250 KB
//! of the program), so they are the same on every computer, also where none are
//! installed. Only the zone in use is read: one or two kilobytes.

use crate::content::value::{civil_from_days, days_from_civil, is_date, ms_from_utc, utc_from_ms};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::sync::Arc;

const DAY: i64 = 86_400;

/// UTC unless it was made from a name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Zone(Option<Arc<Rules>>);

#[derive(Debug, PartialEq, Eq)]
struct Rules {
    name: &'static str,
    /// Before the first change, in seconds east of UTC.
    first: i64,
    /// Moments in seconds, and the offset from then on.
    changes: Vec<(i64, i64)>,
    /// For everything after the last change.
    tail: Tail,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Tail {
    standard: i64,
    summer: Option<Summer>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Summer {
    offset: i64,
    from: Yearly,
    to: Yearly,
}

/// A day that comes every year, and the local second of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Yearly {
    day: DayRule,
    time: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DayRule {
    /// A weekday of a month: the first to fourth, or 5 for the last.
    Week { month: i64, week: i64, day: i64 },
    /// Day of the year, counted from 1, without 29 February.
    Fixed(i64),
    /// Day of the year, counted from 0.
    Counted(i64),
}

impl Serialize for Zone {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(self.name())
    }
}

impl<'de> Deserialize<'de> for Zone {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        let name = String::deserialize(from)?;
        Self::named(&name).ok_or_else(|| serde::de::Error::custom("unknown time zone"))
    }
}

impl Zone {
    /// The zone in a sentence: `Lisbon time`, `UTC`.
    pub fn label(&self) -> String {
        let name = self.name();
        match name.rsplit_once('/') {
            Some((place, city)) if place != "Etc" => format!("{} time", city.replace('_', " ")),
            _ => name.to_owned(),
        }
    }

    #[must_use]
    pub fn is_utc(&self) -> bool {
        self.0.is_none()
    }

    /// The zone with a name like `Europe/Lisbon`.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        if matches!(name, "UTC" | "Etc/UTC") {
            return Some(Self::default());
        }
        let (name, data) = jiff_tzdb::get(name)?;
        read(name, data).map(|rules| Self(Some(Arc::new(rules))))
    }

    /// What a site has stored. UTC when it is nothing, or a name that is gone.
    #[must_use]
    pub fn of(stored: Option<&str>) -> Self {
        stored.and_then(Self::named).unwrap_or_default()
    }

    #[must_use]
    pub fn name(&self) -> &str {
        self.0.as_ref().map_or("UTC", |rules| rules.name)
    }

    /// Seconds east of UTC at a moment.
    #[must_use]
    pub fn offset(&self, seconds: i64) -> i64 {
        let Some(rules) = &self.0 else {
            return 0;
        };
        match rules.changes.partition_point(|(at, _)| *at <= seconds) {
            0 => rules.first,
            n if n == rules.changes.len() => rules.tail.offset(seconds),
            n => rules.changes[n - 1].1,
        }
    }

    /// What a clock shows there at a UTC moment, as `2026-12-31T09:30:00`.
    /// `None` when `utc` is not a moment.
    #[must_use]
    pub fn local(&self, utc: &str) -> Option<String> {
        ms_from_utc(utc).map(|ms| self.local_ms(ms))
    }

    #[must_use]
    pub fn local_ms(&self, ms: i64) -> String {
        let seconds = ms.div_euclid(1000);
        let mut text = utc_from_ms((seconds + self.offset(seconds)) * 1000);
        text.pop();
        text
    }

    /// The day it is there at a UTC moment, as `2026-12-31`.
    #[must_use]
    pub fn day(&self, utc: &str) -> Option<String> {
        self.local(utc).map(|mut local| {
            local.truncate(10);
            local
        })
    }

    /// The moment in milliseconds at which a clock there shows `local`, which
    /// is a time without an offset. A time that a change of the clock leaves
    /// out counts from before it, and of one that comes twice it is the first.
    #[must_use]
    pub fn moment(&self, local: &str) -> Option<i64> {
        let shown = match is_date(local) {
            true => ms_from_utc(&format!("{local}T00:00:00Z"))?,
            false => ms_from_utc(&format!("{local}Z"))?,
        };
        let shown = shown.div_euclid(1000);
        let before = self.offset(shown - DAY);
        let after = self.offset(shown + DAY);
        let fits = |offset: i64| self.offset(shown - offset) == offset;
        let offset = if !fits(before) && fits(after) {
            after
        } else {
            before
        };
        Some((shown - offset) * 1000)
    }
}

impl Tail {
    fn offset(self, seconds: i64) -> i64 {
        let Some(summer) = self.summer else {
            return self.standard;
        };
        let (year, ..) = civil_from_days((seconds + self.standard).div_euclid(DAY));
        let from = summer.from.in_year(year) - self.standard;
        let to = summer.to.in_year(year) - summer.offset;
        let is_summer = if from < to {
            (from..to).contains(&seconds)
        } else {
            !(to..from).contains(&seconds)
        };
        if is_summer {
            summer.offset
        } else {
            self.standard
        }
    }
}

impl Yearly {
    /// In local seconds.
    fn in_year(self, year: i64) -> i64 {
        let new_year = days_from_civil(year, 1, 1);
        let day = match self.day {
            DayRule::Week { month, week, day } => {
                let first = days_from_civil(year, month, 1);
                // 1 January 1970 was a Thursday.
                let weekday = (first + 4).rem_euclid(7);
                let found = first + (day - weekday).rem_euclid(7) + (week - 1) * 7;
                let next = match month {
                    12 => days_from_civil(year + 1, 1, 1),
                    _ => days_from_civil(year, month + 1, 1),
                };
                if found >= next {
                    found - 7
                } else {
                    found
                }
            }
            DayRule::Fixed(day) => {
                let leap = days_from_civil(year, 3, 1) - new_year == 60;
                new_year + day - 1 + i64::from(leap && day >= 60)
            }
            DayRule::Counted(day) => new_year + day,
        };
        day * DAY + self.time
    }
}

/// A file as RFC 9636 describes it. The second part has moments of 64 bits.
fn read(name: &'static str, data: &[u8]) -> Option<Rules> {
    let (first, rest) = header(data)?;
    let (counts, body) = header(rest.get(first.size(4)..)?)?;
    let (moments, body) = body.split_at_checked(counts.moments * 8)?;
    let (kinds, body) = body.split_at_checked(counts.moments)?;
    let (types, _) = body.split_at_checked(counts.types * 6)?;
    let types: Vec<i64> = types
        .as_chunks::<6>()
        .0
        .iter()
        .map(|t| i64::from(i32::from_be_bytes([t[0], t[1], t[2], t[3]])))
        .collect();
    let changes = moments
        .as_chunks::<8>()
        .0
        .iter()
        .zip(kinds)
        .map(|(at, kind)| {
            let at = i64::from_be_bytes(*at);
            Some((at, *types.get(usize::from(*kind))?))
        });
    let footer = body.get(counts.size(8) - counts.moments * 9..)?;
    let footer = footer.strip_prefix(b"\n")?.strip_suffix(b"\n")?;
    Some(Rules {
        name,
        first: *types.first()?,
        changes: changes.collect::<Option<_>>()?,
        tail: tail(std::str::from_utf8(footer).ok()?)?,
    })
}

struct Counts {
    utc: usize,
    standard: usize,
    leaps: usize,
    moments: usize,
    types: usize,
    letters: usize,
}

impl Counts {
    /// Bytes behind the header, when a moment takes `width`.
    fn size(&self, width: usize) -> usize {
        self.moments * (width + 1)
            + self.types * 6
            + self.letters
            + self.leaps * (width + 4)
            + self.standard
            + self.utc
    }
}

fn header(data: &[u8]) -> Option<(Counts, &[u8])> {
    let (head, rest) = data.split_at_checked(44)?;
    if !head.starts_with(b"TZif") || head[4] < b'2' {
        return None;
    }
    let count = |n: usize| {
        let at = 20 + n * 4;
        let bytes: [u8; 4] = head[at..at + 4].try_into().ok()?;
        usize::try_from(u32::from_be_bytes(bytes)).ok()
    };
    let counts = Counts {
        utc: count(0)?,
        standard: count(1)?,
        leaps: count(2)?,
        moments: count(3)?,
        types: count(4)?,
        letters: count(5)?,
    };
    Some((counts, rest))
}

/// `WET0WEST,M3.5.0/1,M10.5.0`: the rule for all years to come.
fn tail(text: &str) -> Option<Tail> {
    let mut rest = text;
    letters(&mut rest)?;
    let standard = -clock(&mut rest)?;
    if rest.is_empty() {
        return Some(Tail {
            standard,
            summer: None,
        });
    }
    letters(&mut rest)?;
    let offset = match rest.starts_with(',') {
        true => standard + 3600,
        false => -clock(&mut rest)?,
    };
    let mut days = rest.strip_prefix(',')?.split(',').map(yearly);
    let (from, to) = (days.next()??, days.next()??);
    let summer = Some(Summer { offset, from, to });
    days.next().is_none().then_some(Tail { standard, summer })
}

/// The short name of a clock: `CET` or `<-03>`.
fn letters(rest: &mut &str) -> Option<()> {
    let len = match rest.strip_prefix('<') {
        Some(quoted) => quoted.find('>')? + 2,
        None => rest
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(rest.len()),
    };
    *rest = &rest[len..];
    (len >= 3).then_some(())
}

/// `-3:30` in seconds.
fn clock(rest: &mut &str) -> Option<i64> {
    let is_part = |c: char| c.is_ascii_digit() || matches!(c, ':' | '+' | '-');
    let end = rest.find(|c| !is_part(c)).unwrap_or(rest.len());
    let (text, after) = rest.split_at(end);
    *rest = after;
    let (sign, text) = match text.strip_prefix('-') {
        Some(text) => (-1, text),
        None => (1, text.strip_prefix('+').unwrap_or(text)),
    };
    let mut seconds = 0;
    let mut unit = 3600;
    for part in text.split(':') {
        seconds += part.parse::<i64>().ok()? * unit;
        unit /= 60;
    }
    Some(sign * seconds)
}

fn yearly(text: &str) -> Option<Yearly> {
    let (day, time) = match text.split_once('/') {
        Some((day, mut time)) => (day, clock(&mut time)?),
        None => (text, 2 * 3600),
    };
    let day = if let Some(week) = day.strip_prefix('M') {
        let mut parts = week.split('.').map(|n| n.parse::<i64>().ok());
        let (month, week, day) = (parts.next()??, parts.next()??, parts.next()??);
        DayRule::Week { month, week, day }
    } else if let Some(day) = day.strip_prefix('J') {
        DayRule::Fixed(day.parse().ok()?)
    } else {
        DayRule::Counted(day.parse().ok()?)
    };
    Some(Yearly { day, time })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_evening_in_the_americas_is_still_that_day() {
        let paulo = Zone::named("America/Sao_Paulo").unwrap();
        assert_eq!(paulo.day("2026-12-24T01:26:00Z").unwrap(), "2026-12-23");
        // Summer time ended there in 2019.
        let local = paulo.local("2018-12-24T01:26:00Z").unwrap();
        assert_eq!(local, "2018-12-23T23:26:00");
        assert_eq!(
            Zone::default().day("2026-12-24T01:26:00Z").unwrap(),
            "2026-12-24"
        );
        assert_eq!(paulo.day("2026-12-24"), None, "a day is not a moment");
    }

    #[test]
    fn summer_time_is_right_in_the_past_and_in_the_future() {
        for (zone, utc, local) in [
            (
                "Europe/Lisbon",
                "1995-07-01T12:00:00Z",
                "1995-07-01T14:00:00",
            ),
            (
                "Europe/Lisbon",
                "2027-03-28T00:59:59Z",
                "2027-03-28T00:59:59",
            ),
            (
                "Europe/Lisbon",
                "2027-03-28T01:00:00Z",
                "2027-03-28T02:00:00",
            ),
            (
                "Europe/Berlin",
                "2087-07-01T12:00:00Z",
                "2087-07-01T14:00:00",
            ),
            (
                "America/New_York",
                "2090-01-01T04:59:00Z",
                "2089-12-31T23:59:00",
            ),
            // The southern half, half an hour, and a change at midnight.
            (
                "Australia/Lord_Howe",
                "2070-01-01T00:00:00Z",
                "2070-01-01T11:00:00",
            ),
            (
                "Australia/Lord_Howe",
                "2070-07-01T00:00:00Z",
                "2070-07-01T10:30:00",
            ),
            (
                "Asia/Kolkata",
                "2070-07-01T18:30:00Z",
                "2070-07-02T00:00:00",
            ),
            (
                "America/Nuuk",
                "2060-07-01T00:00:00Z",
                "2060-06-30T23:00:00",
            ),
            // Before there were zones.
            (
                "Europe/Berlin",
                "1880-01-01T00:00:00Z",
                "1880-01-01T00:53:28",
            ),
        ] {
            let zone = Zone::named(zone).unwrap();
            assert_eq!(zone.local(utc).unwrap(), local, "{}", zone.name());
        }
    }

    #[test]
    fn a_time_on_the_clock_is_one_moment() {
        let berlin = Zone::named("europe/berlin").unwrap();
        assert_eq!(berlin.name(), "Europe/Berlin");
        for (local, utc) in [
            ("2026-07-01", "2026-06-30T22:00:00Z"),
            ("2026-12-31T09:30", "2026-12-31T08:30:00Z"),
            // Left out by the clock, and shown twice.
            ("2027-03-28T02:30:00", "2027-03-28T01:30:00Z"),
            ("2026-10-25T02:30:00", "2026-10-25T00:30:00Z"),
            ("2087-10-26T03:00:00", "2087-10-26T02:00:00Z"),
        ] {
            let at = berlin.moment(local).unwrap();
            assert_eq!(utc_from_ms(at), utc, "{local}");
        }
        assert_eq!(berlin.moment("soon"), None);
        let utc = Zone::default();
        assert_eq!(
            utc_from_ms(utc.moment("2026-07-01").unwrap()),
            "2026-07-01T00:00:00Z"
        );
    }

    #[test]
    fn every_zone_can_be_read() {
        for name in jiff_tzdb::available() {
            let zone = Zone::named(name).unwrap_or_else(|| panic!("{name}"));
            assert!(zone.offset(4_000_000_000).abs() <= 14 * 3600, "{name}");
        }
        assert_eq!(Zone::named("Mars/Olympus"), None);
        assert_eq!(Zone::of(Some("Mars/Olympus")).name(), "UTC");
        assert_eq!(Zone::of(None), Zone::named("UTC").unwrap());
    }
}
