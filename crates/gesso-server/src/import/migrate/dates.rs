//! Dates as exports write them, to milliseconds since 1970 (UTC).
//!
//! An export often names only a day. That is no moment before it is known where
//! the site is, so [`millis`] marks it and [`in_zone`] makes it midnight there.

use gesso_core::zone::Zone;

const DAY_MS: i64 = 86_400_000;
const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];

/// A moment, and whether the source named a time or only a day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Moment {
    pub ms: i64,
    pub has_time: bool,
}

/// Read a date in ISO 8601, RFC 2822 (feeds), JavaScript `toString` (Webflow)
/// or written English form. `03/04/2024` is not read: its order is unknown.
pub fn parse(raw: &str) -> Option<Moment> {
    let s = raw.trim();
    if s.len() < 6 || s.len() > 80 || !s.is_ascii() {
        return None;
    }
    if s.as_bytes()[..4].iter().all(u8::is_ascii_digit) {
        numeric(s)
    } else {
        written(s)
    }
}

/// Added to midnight UTC of a day without a time. No export writes a moment
/// like that.
const ONLY_A_DAY: i64 = 1;

/// Milliseconds only. A day without a time is marked as one.
pub fn millis(raw: &str) -> Option<i64> {
    parse(raw).map(|m| m.ms + if m.has_time { 0 } else { ONLY_A_DAY })
}

/// [`day`] without a time, marked as [`millis`] does.
pub fn whole_day(y: i64, m: u32, d: u32) -> Option<i64> {
    day(y, m, d).map(|ms| ms + ONLY_A_DAY)
}

/// The moment on a site in `zone`: a day without a time begins there.
pub fn in_zone(ms: i64, zone: &Zone) -> i64 {
    match ms.rem_euclid(DAY_MS) {
        ONLY_A_DAY => zone.moment(&iso_day(ms)).unwrap_or(ms - ONLY_A_DAY),
        _ => ms,
    }
}

/// Whether [`millis`] marked it as a day without a time.
pub fn is_day(ms: i64) -> bool {
    ms.rem_euclid(DAY_MS) == ONLY_A_DAY
}

/// `YYYY-MM-DD` of a moment.
pub fn iso_day(ms: i64) -> String {
    let (y, m, d) = civil(ms.div_euclid(DAY_MS));
    format!("{y:04}-{m:02}-{d:02}")
}

/// Midnight UTC of a day, or `None` when there is no such day.
pub fn day(y: i64, m: u32, d: u32) -> Option<i64> {
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let days = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    if !(1..=9999).contains(&y) || d == 0 || d > days {
        return None;
    }
    // Days from civil, counted from 1 March so leap days come last.
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = i64::from((m + 9) % 12);
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some((era * 146_097 + doe - 719_468) * DAY_MS)
}

fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// `2024-03-05`, `2024/3/5`, with an optional time and zone.
fn numeric(s: &str) -> Option<Moment> {
    let sep = *s.as_bytes().get(4)?;
    if !matches!(sep, b'-' | b'/' | b'.') {
        return None;
    }
    let mut parts = s.splitn(3, char::from(sep));
    let y = parts.next()?.parse().ok()?;
    let m = number(parts.next()?, 2)?;
    let rest = parts.next()?;
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let d = number(rest.get(..digits)?, 2)?;
    let base = day(y, m, d)?;
    let rest = rest[digits..].trim_start_matches(['T', 't']).trim();
    if rest.is_empty() {
        return Some(Moment {
            ms: base,
            has_time: false,
        });
    }
    let time = rest
        .find(|c: char| !(c.is_ascii_digit() || matches!(c, ':' | '.' | ',')))
        .unwrap_or(rest.len());
    let ms = clock(&rest[..time])?;
    let zone = zone(rest[time..].trim())?;
    Some(Moment {
        ms: base + ms - zone,
        has_time: true,
    })
}

/// Dates with a month name, in any of the usual word orders.
fn written(s: &str) -> Option<Moment> {
    // JavaScript adds the zone's name in brackets.
    let s = s.split('(').next().unwrap_or(s);
    let (mut y, mut m, mut d) = (None, None, None);
    let mut time = None;
    let mut offset = 0;
    let mut pm = None;
    for word in s
        .split(|c: char| c.is_ascii_whitespace() || c == ',')
        .filter(|w| !w.is_empty())
    {
        let lower = word.to_ascii_lowercase();
        if word.contains(':') && word.as_bytes()[0].is_ascii_digit() {
            let digits = lower.trim_end_matches(['a', 'p', 'm']);
            if digits.len() < lower.len() {
                pm = Some(lower[digits.len()..].starts_with('p'));
            }
            time = Some(clock(digits)?);
        } else if matches!(lower.as_str(), "am" | "pm") {
            pm = Some(lower == "pm");
        } else if let Some(number) = lower
            .trim_end_matches(['s', 't', 'n', 'd', 'r', 'h'])
            .parse::<u32>()
            .ok()
            .filter(|_| word.as_bytes()[0].is_ascii_digit())
        {
            if number > 31 && y.is_none() {
                y = Some(i64::from(number));
            } else if d.is_none() {
                d = Some(number);
            } else if y.is_none() {
                y = Some(i64::from(number));
            } else {
                return None;
            }
        } else if let Some(at) = month(&lower) {
            m = Some(at);
        } else if !is_weekday(&lower) && !matches!(lower.as_str(), "at" | "of" | "on") {
            offset = time.and_then(|_| zone(word))?;
        }
    }
    let y = match y? {
        // Two digits only ever appear in old feeds.
        y @ 0..=69 => y + 2000,
        y @ 70..=99 => y + 1900,
        y => y,
    };
    let base = day(y, m?, d?)?;
    let ms = match (time, pm) {
        (None, _) => {
            return Some(Moment {
                ms: base,
                has_time: false,
            })
        }
        (Some(t), None) => t,
        (Some(t), Some(pm)) => {
            let twelve = 12 * 3_600_000;
            t % twelve + if pm { twelve } else { 0 }
        }
    };
    Some(Moment {
        ms: base + ms - offset,
        has_time: true,
    })
}

fn month(word: &str) -> Option<u32> {
    let word = word.trim_end_matches('.');
    if word.len() < 3 {
        return None;
    }
    const FULL: [&str; 12] = [
        "january",
        "february",
        "march",
        "april",
        "may",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
    ];
    let i = MONTHS.iter().position(|m| word.starts_with(m))?;
    (FULL[i].starts_with(word) || word == "sept").then_some(i as u32 + 1)
}

fn is_weekday(word: &str) -> bool {
    const DAYS: [&str; 7] = [
        "monday",
        "tuesday",
        "wednesday",
        "thursday",
        "friday",
        "saturday",
        "sunday",
    ];
    let word = word.trim_end_matches('.');
    word.len() >= 3 && DAYS.iter().any(|d| d.starts_with(word))
}

fn number(s: &str, max: usize) -> Option<u32> {
    (!s.is_empty() && s.len() <= max && s.bytes().all(|b| b.is_ascii_digit()))
        .then(|| s.parse().ok())
        .flatten()
}

/// `HH:MM[:SS[.fff]]` in milliseconds.
fn clock(s: &str) -> Option<i64> {
    let mut parts = s.split(':');
    let h = number(parts.next()?, 2).filter(|h| *h < 24)?;
    let m = number(parts.next()?, 2).filter(|m| *m < 60)?;
    let mut ms = (i64::from(h) * 60 + i64::from(m)) * 60_000;
    if let Some(sec) = parts.next() {
        let (whole, fraction) = sec.split_once(['.', ',']).unwrap_or((sec, ""));
        // 60 is a leap second; it counts as the next minute.
        ms += i64::from(number(whole, 2).filter(|s| *s <= 60)?) * 1000;
        if !fraction.is_empty() {
            let digits: String = fraction.chars().chain("00".chars()).take(3).collect();
            ms += i64::from(number(&digits, 3)?);
        }
    }
    parts.next().is_none().then_some(ms)
}

/// A zone as milliseconds ahead of UTC.
fn zone(s: &str) -> Option<i64> {
    let name = s.to_ascii_uppercase();
    let hours = match name.as_str() {
        "" | "Z" | "GMT" | "UTC" | "UT" => return Some(0),
        "EST" => -5,
        "EDT" => -4,
        "CST" => -6,
        "CDT" => -5,
        "MST" => -7,
        "MDT" => -6,
        "PST" => -8,
        "PDT" => -7,
        _ => {
            let s = name
                .strip_prefix("GMT")
                .or_else(|| name.strip_prefix("UTC"))
                .unwrap_or(&name);
            let sign = match s.as_bytes().first()? {
                b'+' => 1,
                b'-' => -1,
                _ => return None,
            };
            let digits: String = s[1..].chars().filter(|c| *c != ':').collect();
            let (h, m) = match digits.len() {
                1 | 2 => (number(&digits, 2)?, 0),
                4 => (number(&digits[..2], 2)?, number(&digits[2..], 2)?),
                _ => return None,
            };
            if h > 14 || m > 59 {
                return None;
            }
            return Some(sign * (i64::from(h) * 60 + i64::from(m)) * 60_000);
        }
    };
    Some(hours * 3_600_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    // 2024-03-05T14:22:11Z
    const AT: i64 = 1_709_648_531_000;

    #[test]
    fn reads_the_formats_exports_use() {
        for s in [
            "2024-03-05T14:22:11Z",
            "2024-03-05T14:22:11.000Z",
            "2024-03-05 14:22:11",
            "2024-03-05 14:22:11 +0000",
            "2024-03-05T09:22:11-05:00",
            "2024-03-05 19:52:11 +0530",
            "Tue, 05 Mar 2024 14:22:11 GMT",
            "Tue, 05 Mar 2024 14:22:11 +0000",
            "Tue, 05 Mar 2024 09:22:11 EST",
            "Tue Mar 05 2024 14:22:11 GMT+0000 (Coordinated Universal Time)",
            "Tue Mar 05 2024 15:22:11 GMT+0100 (Central European Standard Time)",
            "March 5, 2024 2:22:11 PM",
            "5 March 2024 at 2:22:11pm",
        ] {
            let got = parse(s).unwrap_or_else(|| panic!("{s}"));
            assert_eq!((got.ms, got.has_time), (AT, true), "{s}");
        }
    }

    #[test]
    fn days_have_no_time() {
        for s in [
            "2024-03-05",
            "2024/03/05",
            "2024-3-5",
            "March 5, 2024",
            "5 Mar 2024",
            "Mar 5th, 2024",
            "Tuesday, March 5, 2024",
        ] {
            let got = parse(s).unwrap_or_else(|| panic!("{s}"));
            assert_eq!(iso_day(got.ms), "2024-03-05", "{s}");
            assert!(!got.has_time, "{s}");
        }
        assert_eq!(parse("12:00 AM May 1, 2024").unwrap().ms % DAY_MS, 0);
        assert_eq!(
            parse("12:30 PM May 1, 2024").unwrap().ms % DAY_MS,
            45_000_000
        );
    }

    #[test]
    fn round_trips_every_kind_of_year() {
        for y in [1600, 1899, 1900, 1969, 1970, 2000, 2023, 2024, 2100] {
            for (m, d) in [(1, 1), (2, 28), (3, 1), (12, 31)] {
                let ms = day(y, m, d).unwrap();
                assert_eq!(iso_day(ms), format!("{y:04}-{m:02}-{d:02}"));
            }
        }
        assert!(day(2024, 2, 29).is_some());
        assert!(day(1900, 2, 29).is_none());
    }

    #[test]
    fn refuses_what_is_not_a_date() {
        for s in [
            "",
            "hello",
            "2024",
            "0000-00-00 00:00:00",
            "2024-13-01",
            "2024-02-30",
            "2024-03-05 25:00",
            "03/04/2024",
            "2024-03",
            "Marching on",
            "May",
            "1.5.2",
            "2024-03-05 10:00 nonsense",
            "2024-03-05é",
            "March 99, 2024",
            "+351 912 345 678",
        ] {
            assert_eq!(parse(s), None, "{s}");
        }
    }
}
