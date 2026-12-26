//! Values of a column as another type than the one its name and values suggest.
//! A person asks for it, so `49,50` can be a number and `04.05.2024` a day.

use super::bundle::{FieldKind, FieldValue};
use super::{dates, infer};
use std::collections::BTreeSet;

/// Different values a column may have to become a choice.
const MAX_CHOICES: usize = 100;
const MAX_CHOICE_LEN: usize = 100;

/// Types a field of `kind` can be read as, itself first.
pub fn kinds(kind: FieldKind) -> &'static [FieldKind] {
    use FieldKind::*;
    match kind {
        Text => &[
            Text, LongText, Number, Date, DateTime, Bool, Select, Url, Email, Color,
        ],
        LongText => &[LongText, Text],
        Number => &[Number, Text, Select, Bool],
        Bool => &[Bool, Text],
        Date => &[Date, DateTime, Text],
        DateTime => &[DateTime, Date, Text],
        Select => &[Select, Text],
        Url => &[Url, Text],
        Email => &[Email, Text],
        Color => &[Color, Text],
        RichText => &[RichText],
        Image => &[Image],
        Gallery => &[Gallery],
        File => &[File],
        Ref => &[Ref],
        MultiRef => &[MultiRef],
        Repeater => &[Repeater],
        Json => &[Json],
    }
}

/// What only a whole column tells about one of its values.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Reading {
    /// The comma of `1,250` separates the decimals.
    decimal_comma: Option<bool>,
    /// `3/4/2024` is the third of April.
    day_first: Option<bool>,
}

impl Reading {
    pub fn of(values: impl Iterator<Item = FieldValue>) -> Self {
        let mut out = Self::default();
        for value in values {
            let FieldValue::Text(text) = value else {
                continue;
            };
            out.decimal_comma = out.decimal_comma.or_else(|| decimal_comma(bare(&text)));
            out.day_first = out.day_first.or_else(|| day_first(text.trim()));
        }
        out
    }

    /// The value as a field of `kind` stores it, `None` when it does not fit.
    pub fn read(self, value: FieldValue, kind: FieldKind) -> Option<FieldValue> {
        use FieldKind as K;
        let text = match value {
            FieldValue::Text(text) => text,
            FieldValue::Number(n) => match kind {
                K::Bool => return Some(FieldValue::Bool(flag(&n.to_string())?)),
                K::Select => n.to_string(),
                _ => return FieldValue::Number(n).into_kind(kind),
            },
            FieldValue::Bool(on) if kind == K::Text => if on { "yes" } else { "no" }.to_owned(),
            FieldValue::Date(day) if kind == K::Text => day,
            FieldValue::DateTime(ms) if kind == K::Date => {
                return Some(FieldValue::Date(dates::iso_day(ms)))
            }
            FieldValue::DateTime(ms) if kind == K::Text => {
                gesso_core::content::value::utc_from_ms(ms)
            }
            value => return value.into_kind(kind),
        };
        let s = text.trim();
        Some(match kind {
            K::Number => FieldValue::Number(self.number(s)?),
            K::Bool => FieldValue::Bool(flag(s)?),
            K::Date => FieldValue::Date(dates::iso_day(self.day(s)?)),
            K::DateTime => FieldValue::DateTime(self.day(s)?),
            K::Url => FieldValue::Text(infer::is_url(s).then_some(text)?),
            K::Email => FieldValue::Text(infer::is_email(s).then_some(text)?),
            K::Color => FieldValue::Text(infer::is_color(s).then_some(text)?),
            kind => return FieldValue::Text(text).into_kind(kind),
        })
    }

    fn day(self, s: &str) -> Option<i64> {
        let Some((a, b, y)) = infer::slashed(s) else {
            return dates::millis(s);
        };
        let (d, m) = match day_first(s).or(self.day_first)? {
            true => (a, b),
            false => (b, a),
        };
        dates::whole_day(y, m, d)
    }

    /// `49,50`, `1.234,56`, `1,234.56`, `1 234` and `€ 5`.
    fn number(self, s: &str) -> Option<serde_json::Number> {
        let s = bare(s);
        // One comma before three digits groups them, unless the column says else.
        let is_comma = decimal_comma(s).or(self.decimal_comma).unwrap_or(false);
        let (decimal, group) = if is_comma { (',', '.') } else { ('.', ',') };
        let is_minus = s.starts_with('-');
        let (whole, part) = match s.trim_start_matches('-').rsplit_once(decimal) {
            Some((whole, part)) => (whole, part),
            None => (s.trim_start_matches('-'), ""),
        };
        let groups: Vec<&str> = whole.split(|c| c == group || is_space(c)).collect();
        // `1,2,3` is a list. India writes `1,00,000`.
        let is_grouped = groups.iter().rev().enumerate().all(|(i, part)| match i {
            _ if i + 1 == groups.len() => true,
            0 => part.len() == 3,
            _ => matches!(part.len(), 2 | 3),
        });
        let digits = groups.concat();
        let is_digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
        // More digits than this cannot be kept as they are.
        let is_known = digits.len() + part.len() <= 15;
        if digits.is_empty() || !is_grouped || !is_digits(&digits) || !is_digits(part) || !is_known
        {
            return None;
        }
        let sign = if is_minus { "-" } else { "" };
        match part.is_empty() {
            true => format!("{sign}{digits}")
                .parse::<i64>()
                .ok()
                .map(Into::into),
            false => serde_json::Number::from_f64(format!("{sign}{digits}.{part}").parse().ok()?),
        }
    }
}

/// The choices of a field that takes these values. `None` when there are too
/// many for a menu.
pub fn choices(values: impl Iterator<Item = FieldValue>) -> Option<Vec<String>> {
    let mut out = BTreeSet::new();
    for value in values {
        let Some(FieldValue::Text(text)) = Reading::default().read(value, FieldKind::Select) else {
            return None;
        };
        if text.chars().count() > MAX_CHOICE_LEN {
            return None;
        }
        out.insert(text);
        if out.len() > MAX_CHOICES {
            return None;
        }
    }
    Some(out.into_iter().collect())
}

fn is_space(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\'' | '\u{2019}')
}

/// An amount without the sign of its currency.
fn bare(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace() || "€$£¥₹".contains(c))
}

/// What one number says about the comma. `1,234` says nothing.
fn decimal_comma(s: &str) -> Option<bool> {
    if !s.bytes().any(|b| b.is_ascii_digit()) {
        return None;
    }
    let (comma, point) = (s.rfind(','), s.rfind('.'));
    let (is_comma, at, sign) = match (comma, point) {
        (Some(c), Some(p)) => return Some(c > p),
        (Some(at), None) => (true, at, ','),
        (None, Some(at)) => (false, at, '.'),
        (None, None) => return None,
    };
    if s.matches(sign).count() > 1 {
        return Some(!is_comma);
    }
    let before = s[..at].trim_start_matches('-');
    let could_group = s.len() - at == 4 && !before.is_empty() && before != "0";
    (!could_group).then_some(is_comma)
}

/// What one date says about the order of its numbers.
fn day_first(s: &str) -> Option<bool> {
    let (a, b, _) = infer::slashed(s)?;
    match (a > 12, b > 12) {
        (true, _) => Some(true),
        (_, true) => Some(false),
        // `04.05.2024` is written where the day comes first.
        _ => s.contains('.').then_some(true),
    }
}

fn flag(s: &str) -> Option<bool> {
    match s {
        "1" => Some(true),
        "0" => Some(false),
        s => infer::boolean(s),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn all(values: &[&str], kind: FieldKind) -> Vec<Option<serde_json::Value>> {
        let texts = || values.iter().map(|v| FieldValue::Text((*v).to_owned()));
        let reading = Reading::of(texts());
        texts()
            .map(|v| {
                Some(match reading.read(v, kind)? {
                    FieldValue::Number(n) => json!(n),
                    FieldValue::Bool(on) => json!(on),
                    FieldValue::Text(t) | FieldValue::Date(t) => json!(t),
                    FieldValue::DateTime(ms) => json!(ms),
                    other => panic!("{other:?}"),
                })
            })
            .collect()
    }

    #[test]
    fn amounts_are_read_as_their_column_writes_them() {
        for (values, want) in [
            (
                &["49,50", "120,00", "1.234", "-3"][..],
                vec![json!(49.5), json!(120.0), json!(1234), json!(-3)],
            ),
            (
                &["1,234", "900", "€ 5", "1,234.50"],
                vec![json!(1234), json!(900), json!(5), json!(1234.5)],
            ),
            (&["1.234", "2.5"], vec![json!(1.234), json!(2.5)]),
            (
                &["1.234.567", "0,125"],
                vec![json!(1_234_567), json!(0.125)],
            ),
            (&["1 234,5", "12'000"], vec![json!(1234.5), json!(12000)]),
        ] {
            let want: Vec<_> = want.into_iter().map(Some).collect();
            assert_eq!(all(values, FieldKind::Number), want, "{values:?}");
        }
        for bad in [
            "",
            "n/a",
            "12 pcs",
            "1-2",
            "1,2,3",
            ",",
            "12345678901234567890",
        ] {
            assert_eq!(all(&[bad], FieldKind::Number), [None], "{bad}");
        }
    }

    #[test]
    fn days_need_an_order() {
        let day = |d: &str| Some(json!(d));
        let read = |values: &[&str]| all(values, FieldKind::Date);
        assert_eq!(
            read(&["13/01/2024", "02/01/2024"]),
            [day("2024-01-13"), day("2024-01-02")]
        );
        assert_eq!(
            read(&["01/13/2024", "02/01/2024"]),
            [day("2024-01-13"), day("2024-02-01")]
        );
        assert_eq!(read(&["04.05.2024"]), [day("2024-05-04")]);
        assert_eq!(read(&["04/05/2024", "soon"]), [None, None]);
        assert_eq!(read(&["May 4, 2024"]), [day("2024-05-04")]);
    }

    #[test]
    fn other_types_take_only_what_they_can_hold() {
        assert_eq!(
            all(&["yes", "0", "maybe"], FieldKind::Bool),
            [Some(json!(true)), Some(json!(false)), None]
        );
        assert_eq!(
            all(&["https://a.example/", "a.example"], FieldKind::Url),
            [Some(json!("https://a.example/")), None]
        );
        let list = |n: usize| choices((0..n).map(|i| FieldValue::Text(i.to_string())));
        assert_eq!(list(3).unwrap(), ["0", "1", "2"]);
        assert_eq!(list(101), None);
        // Every type a menu offers is one that can be read.
        for from in [FieldKind::Text, FieldKind::Number, FieldKind::Select] {
            assert_eq!(kinds(from)[0], from);
        }
    }
}
