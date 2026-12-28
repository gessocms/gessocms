//! Field types from values, for exports that do not name them.

use super::assets::Assets;
use super::bundle::{FieldKind, FieldValue};
use super::dates;
use super::richtext::{self, Options};
use std::collections::BTreeSet;

/// Longer values are paragraphs, not labels.
const LONG: usize = 200;
const MAX_CHOICES: usize = 12;
const MAX_CHOICE_LEN: usize = 40;

/// What has been seen in one column.
#[derive(Debug, Default)]
pub struct Column {
    filled: usize,
    numbers: usize,
    bools: usize,
    days: usize,
    times: usize,
    /// `a/b/2024`, and which of the two numbers was ever over 12.
    slashed: usize,
    first_is_day: bool,
    second_is_day: bool,
    urls: usize,
    images: usize,
    emails: usize,
    colors: usize,
    html: bool,
    long: bool,
    choices: BTreeSet<String>,
    too_many_choices: bool,
}

/// The type of a column and how to read its values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Guess {
    pub kind: FieldKind,
    /// `3/4/2024` is the third of April.
    pub day_first: bool,
}

impl Column {
    pub fn observe(&mut self, raw: &str) {
        let s = raw.trim();
        if s.is_empty() {
            return;
        }
        self.filled += 1;
        self.numbers += usize::from(number(s).is_some());
        self.bools += usize::from(boolean(s).is_some());
        match dates::parse(s) {
            Some(m) if m.has_time => self.times += 1,
            Some(_) => self.days += 1,
            None => {}
        }
        if let Some((a, b, _)) = slashed(s) {
            self.slashed += 1;
            // `04.05.2024` is written where the day comes first.
            self.first_is_day |= a > 12 || s.contains('.');
            self.second_is_day |= b > 12;
        }
        if is_url(s) {
            self.urls += 1;
            self.images += usize::from(is_image(s));
        }
        self.emails += usize::from(is_email(s));
        self.colors += usize::from(is_color(s));
        self.html |= has_markup(s);
        self.long |= s.len() > LONG || s.contains('\n');
        if !self.too_many_choices {
            if s.chars().count() > MAX_CHOICE_LEN {
                self.too_many_choices = true;
            } else {
                self.choices.insert(s.to_owned());
                self.too_many_choices = self.choices.len() > MAX_CHOICES;
            }
        }
    }

    pub fn guess(&self) -> Guess {
        let all = |n: usize| self.filled > 0 && n == self.filled;
        let known_order = self.first_is_day != self.second_is_day;
        let kind = if self.html {
            FieldKind::RichText
        } else if all(self.bools) {
            FieldKind::Bool
        } else if all(self.numbers) {
            FieldKind::Number
        } else if all(self.days) || (all(self.slashed) && known_order) {
            FieldKind::Date
        } else if all(self.days + self.times) {
            FieldKind::DateTime
        } else if all(self.images) {
            FieldKind::Image
        } else if all(self.urls) {
            FieldKind::Url
        } else if all(self.emails) {
            FieldKind::Email
        } else if all(self.colors) {
            FieldKind::Color
        } else if self.long {
            FieldKind::LongText
        } else if !self.too_many_choices
            && self.filled >= 8
            && self.choices.len() > 1
            && self.choices.len() * 4 <= self.filled
        {
            FieldKind::Select
        } else {
            FieldKind::Text
        };
        Guess {
            kind,
            day_first: self.first_is_day,
        }
    }

    /// All values look like `3/4/2024`, and none says which number is the day.
    pub fn is_ambiguous_date(&self) -> bool {
        self.filled > 0 && self.slashed == self.filled && self.first_is_day == self.second_is_day
    }

    pub fn choices(&self) -> Vec<String> {
        self.choices.iter().cloned().collect()
    }
}

/// Read one value as `guess` says. `None` for an empty value or one that does
/// not fit after all.
pub fn value(raw: &str, guess: Guess, assets: &mut Assets) -> Option<FieldValue> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    Some(match guess.kind {
        FieldKind::Text
        | FieldKind::LongText
        | FieldKind::Select
        | FieldKind::Email
        | FieldKind::Color => FieldValue::Text(s.to_owned()),
        FieldKind::Url => FieldValue::Text(assets.link(s)?),
        FieldKind::Number => FieldValue::Number(number(s)?),
        FieldKind::Bool => FieldValue::Bool(boolean(s)?),
        FieldKind::Date => FieldValue::Date(match slashed(s) {
            Some((a, b, y)) => {
                let (d, m) = if guess.day_first { (a, b) } else { (b, a) };
                dates::iso_day(dates::day(y, m, d)?)
            }
            None => dates::iso_day(dates::parse(s)?.ms),
        }),
        FieldKind::DateTime => FieldValue::DateTime(dates::millis(s)?),
        FieldKind::Image | FieldKind::File => FieldValue::Media(assets.media_ref(s, "")?),
        FieldKind::RichText => FieldValue::RichText(rich(s, assets)?),
        FieldKind::Gallery
        | FieldKind::Ref
        | FieldKind::MultiRef
        | FieldKind::Repeater
        | FieldKind::Json => return None,
    })
}

/// HTML, or plain text with its line breaks, as rich text.
pub fn rich(raw: &str, assets: &mut Assets) -> Option<String> {
    let options = Options {
        autop: !has_block_markup(raw),
        titles: false,
    };
    Some(richtext::clean(raw, options, assets)).filter(|s| !s.is_empty())
}

fn has_block_markup(s: &str) -> bool {
    ["<p>", "<p ", "<div", "<h2", "<ul", "<P>"]
        .iter()
        .any(|t| s.contains(t))
}

/// A tag of ordinary HTML, not a lone `<`.
pub fn has_markup(s: &str) -> bool {
    s.match_indices('<').any(|(i, _)| {
        let rest = s[i + 1..].trim_start_matches('/');
        let len = rest
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric())
            .count();
        let known = matches!(
            rest[..len].to_ascii_lowercase().as_str(),
            "p" | "br"
                | "a"
                | "b"
                | "i"
                | "em"
                | "strong"
                | "ul"
                | "ol"
                | "li"
                | "div"
                | "span"
                | "img"
                | "h1"
                | "h2"
                | "h3"
                | "h4"
                | "h5"
                | "h6"
                | "blockquote"
                | "table"
                | "figure"
                | "iframe"
                | "u"
                | "code"
                | "pre"
                | "hr"
        );
        known && rest[len..].starts_with(['>', ' ', '/', '\n'])
    })
}

/// A plain number. `007` and `+351 …` are codes, not amounts.
pub fn number(s: &str) -> Option<serde_json::Number> {
    let digits = s.strip_prefix('-').unwrap_or(s);
    let (whole, part) = match digits.split_once('.') {
        Some((whole, part)) => (whole, Some(part)),
        None => (digits, None),
    };
    let is_digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if !is_digits(whole) || (whole.len() > 1 && whole.starts_with('0')) || digits.len() > 16 {
        return None;
    }
    match part {
        None => s.parse::<i64>().ok().map(Into::into),
        Some(part) if is_digits(part) => serde_json::Number::from_f64(s.parse().ok()?),
        Some(_) => None,
    }
}

pub fn boolean(s: &str) -> Option<bool> {
    match s.to_ascii_lowercase().as_str() {
        "true" | "yes" => Some(true),
        "false" | "no" => Some(false),
        _ => None,
    }
}

pub fn slashed(s: &str) -> Option<(u32, u32, i64)> {
    let sep = s.chars().find(|c| matches!(c, '/' | '.' | '-'))?;
    let mut parts = s.split(sep);
    let short = |p: &str| (1..=2).contains(&p.len()).then(|| p.parse::<u32>().ok());
    let a = short(parts.next()?)??;
    let b = short(parts.next()?)??;
    let y = parts.next().filter(|p| p.len() == 4)?.parse().ok()?;
    let valid = (1..=31).contains(&a) && (1..=31).contains(&b) && (a <= 12 || b <= 12);
    (parts.next().is_none() && valid).then_some((a, b, y))
}

pub fn is_url(s: &str) -> bool {
    (s.starts_with("https://") || s.starts_with("http://"))
        && s.len() <= 2048
        && !s.contains(char::is_whitespace)
        && url::Url::parse(s).is_ok()
}

pub fn is_image(s: &str) -> bool {
    let path = s.split(['?', '#']).next().unwrap_or(s).to_ascii_lowercase();
    ["jpg", "jpeg", "png", "gif", "webp", "avif", "svg"]
        .iter()
        .any(|ext| path.strip_suffix(ext).is_some_and(|p| p.ends_with('.')))
}

pub fn is_email(s: &str) -> bool {
    let Some((name, host)) = s.split_once('@') else {
        return false;
    };
    let ok = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._%+-".contains(&b))
    };
    s.len() <= 254 && ok(name) && ok(host) && host.contains('.') && !host.ends_with('.')
}

pub fn is_color(s: &str) -> bool {
    s.strip_prefix('#')
        .is_some_and(|h| matches!(h.len(), 3 | 6 | 8) && h.bytes().all(|b| b.is_ascii_hexdigit()))
}

#[cfg(test)]
mod tests {
    use super::super::Limits;
    use super::*;

    fn guess(values: &[&str]) -> Guess {
        let mut column = Column::default();
        for v in values {
            column.observe(v);
        }
        column.guess()
    }

    #[test]
    fn types_come_from_every_value() {
        use FieldKind::*;
        for (values, kind) in [
            (&["1", "", "2.5", "-3"][..], Number),
            (&["1", "2", "n/a"], Text),
            (&["007", "012"], Text),
            (&["12345678901234567890"], Text),
            (&["1e5"], Text),
            (&["true", "FALSE"], Bool),
            (&["Yes", "no"], Bool),
            (&["2024-01-02", "2023-12-31"], Date),
            (&["2024-01-02", "2024-01-02T10:00:00Z"], DateTime),
            (
                &["Mon Jan 15 2024 10:00:00 GMT+0000 (Coordinated Universal Time)"],
                DateTime,
            ),
            (&["13/01/2024", "01/02/2024"], Date),
            (&["01/02/2024", "03/04/2024"], Text),
            (&["13/01/2024", "01/13/2024"], Text),
            (&["01.02.2024", "3.4.2024"], Date),
            (&["https://a.example/x"], Url),
            (
                &["https://a.example/x.jpg", "https://a.example/y.PNG?w=1"],
                Image,
            ),
            (&["https://a.example/x.jpg", "https://a.example/y"], Url),
            (&["a@b.example"], Email),
            (&["#fff", "#A0b1C2"], Color),
            (&["one <b>two</b>", "x"], RichText),
            (&["a < b", "i <3 u"], Text),
            (&["line\nline"], LongText),
            (&[], Text),
        ] {
            assert_eq!(guess(values).kind, kind, "{values:?}");
        }
        let sizes: Vec<&str> = ["S", "M", "L"].into_iter().cycle().take(12).collect();
        assert_eq!(guess(&sizes).kind, Select);
        assert_eq!(guess(&sizes[..7]).kind, Text);
    }

    #[test]
    fn values_follow_the_column() {
        let mut assets = Assets::new(None, &Limits::default());
        let mut read = |values: &[&str], raw: &str| value(raw, guess(values), &mut assets);
        assert_eq!(
            read(&["13/01/2024"], "02/01/2024"),
            Some(FieldValue::Date("2024-01-02".into()))
        );
        assert_eq!(
            read(&["01/13/2024"], "02/01/2024"),
            Some(FieldValue::Date("2024-02-01".into()))
        );
        assert_eq!(read(&["01/13/2024"], "02/31/2024"), None);
        assert_eq!(read(&["1"], " "), None);
        assert_eq!(
            read(&["1.5"], "1.5"),
            Some(FieldValue::Number(
                serde_json::Number::from_f64(1.5).unwrap()
            ))
        );
        assert_eq!(
            read(&["<p>x</p>"], "<p onclick=x>a</p>"),
            Some(FieldValue::RichText("<p>a</p>".into()))
        );
        assert_eq!(
            read(&["<b>x</b>"], "a\n\nb"),
            Some(FieldValue::RichText("<p>a</p><p>b</p>".into()))
        );
    }
}
