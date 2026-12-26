//! What a website says about one place: its address, its phone number and when
//! it is open. Read from the words of its pages, in the ways people write it.

use crate::import::migrate::bundle::{FieldValue, Layout};
use crate::import::migrate::{markup, rewrite, Change};
use gesso_core::content::Node;
use regex::Regex;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::LazyLock;

/// Lines of one place that are looked at.
const MAX_LINES: usize = 4_000;
const MAX_LINE: usize = 400;

pub const DAYS: [(&str, &str); 7] = [
    ("mon", "Monday"),
    ("tue", "Tuesday"),
    ("wed", "Wednesday"),
    ("thu", "Thursday"),
    ("fri", "Friday"),
    ("sat", "Saturday"),
    ("sun", "Sunday"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hours {
    /// Index in [`DAYS`].
    pub day: usize,
    /// `08:00`.
    pub opens: String,
    pub closes: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Facts {
    pub street: String,
    pub postcode: String,
    pub town: String,
    pub region: String,
    pub country: String,
    pub phone: String,
    pub email: String,
    pub hours: Vec<Hours>,
    pub lat: Option<f64>,
    pub lng: Option<f64>,
}

/// One line of a page as people see it.
#[derive(Debug, Clone, Default)]
pub struct Line {
    pub text: String,
    /// Where its links lead.
    pub links: Vec<String>,
    pub is_heading: bool,
}

/// The lines of cleaned HTML.
pub fn lines_of(html: &str, is_heading: bool, out: &mut Vec<Line>) {
    let mut rest = html;
    let mut line = String::new();
    let mut heading = is_heading;
    let mut push = |line: &mut String, heading: bool| {
        let raw = std::mem::take(line);
        if out.len() >= MAX_LINES {
            return;
        }
        let text = markup::plain(&raw);
        let words: Vec<&str> = text.split_whitespace().collect();
        if words.is_empty() {
            return;
        }
        let mut links = Vec::new();
        rewrite(
            &raw,
            &mut |href| {
                links.push(href.to_owned());
                Change::Keep
            },
            &mut |_| Change::Keep,
        );
        out.push(Line {
            text: words.join(" ").chars().take(MAX_LINE).collect(),
            links,
            is_heading: heading,
        });
    };
    while let Some(at) = rest.find('<') {
        line.push_str(&rest[..at]);
        let Some(end) = rest[at..].find('>') else {
            break;
        };
        let tag = &rest[at + 1..at + end];
        let name = tag.trim_start_matches('/');
        let name = name.split([' ', '/']).next().unwrap_or("");
        match name {
            "br" | "p" | "li" | "td" | "th" | "tr" | "ul" | "ol" | "div" | "h1" | "h2" | "h3"
            | "h4" | "h5" | "h6" | "figure" | "figcaption" | "blockquote" | "hr" => {
                push(&mut line, heading);
                heading =
                    is_heading || (name.starts_with('h') && name != "hr" && !tag.starts_with('/'));
            }
            _ => line.push_str(&rest[at..=at + end]),
        }
        rest = &rest[at + end + 1..];
    }
    line.push_str(rest);
    push(&mut line, heading);
}

/// The lines of a page of blocks, in their order.
pub fn lines_in(layout: &Layout) -> Vec<Line> {
    let mut out = Vec::new();
    walk(&layout.tree, layout, &mut out);
    out
}

pub fn walk(node: &Node, layout: &Layout, out: &mut Vec<Line>) {
    let said = layout.extras.get(&node.id);
    let say = |key: &str| said?.get(key)?.as_str();
    if let Some(text) = node.text.as_deref() {
        let from = out.len();
        match said.and_then(|s| s.get("rich")) == Some(&Value::Bool(true)) {
            true => lines_of(text, node.kind == "heading", out),
            false => {
                for line in text.lines() {
                    lines_of(&markup::escape_text(line), node.kind == "heading", out);
                }
            }
        }
        if let Some(line) = out.get_mut(from) {
            line.links.extend(say("href").map(str::to_owned));
        }
    }
    if node.kind == "embed" {
        // The map of an address says it best.
        let at = say("src").and_then(|src| url::Url::parse(src).ok());
        let query = at.and_then(|u| {
            let mut pairs = u.query_pairs();
            pairs.find(|(k, _)| k == "q").map(|(_, v)| v.into_owned())
        });
        out.extend(query.map(|text| Line {
            text,
            ..Line::default()
        }));
    }
    node.children
        .iter()
        .for_each(|child| walk(child, layout, out));
}

const STREET: &str = r"(?:(?P<street>[^,|]*\d[^,|]*(?:,[^,|]*)?),\s+)?";

static ADDRESSES: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    let town = r"(?P<town>\p{Lu}[\p{L} .'’-]{1,60}?)";
    [
        // Austin, Texas 78701 and Toronto, ON M5V 2T6
        format!(r"^{STREET}{town},\s+(?P<region>\p{{Lu}}[\p{{L}} .]{{1,30}}?)\.?,?\s+(?P<postcode>\d{{5}}(?:-\d{{4}})?|[A-Z]\d[A-Z] ?\d[A-Z]\d)$"),
        // Bath BA1 1AA
        format!(r"^{STREET}{town},?\s+(?P<postcode>[A-Z]{{1,2}}\d[A-Z\d]? \d[A-Z]{{2}})$"),
        // São Paulo - SP, 01310-100
        format!(r"^{STREET}{town}\s*[-/,]\s*(?P<region>[A-Z]{{2}})\s*[,-]?\s*(?:CEP:?\s*)?(?P<postcode>\d{{5}}-\d{{3}})$"),
        // 1012 AB Amsterdam, D-80331 München and 28013 Madrid
        format!(r"^{STREET}(?:[A-Z]{{1,2}}-)?(?P<postcode>\d{{4,5}}(?: [A-Z]{{2}})?)\s+(?P<town>\p{{Lu}}[\p{{L}} .'’/()-]{{1,60}})$"),
    ]
    .iter()
    .filter_map(|p| Regex::new(p).ok())
    .collect()
});

static COUNTRY: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"(?i),?\s*(USA|United States|UK|United Kingdom|Canada|Deutschland|Germany|Österreich|Austria|Schweiz|Switzerland|España|Spain|Brasil|Brazil|Portugal|France|Nederland|Ireland|Australia)\.?$").ok()
});

static PHONE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:phone|tel(?:efone?|éfono|ephone)?\.?|fone|téléphone|whatsapp|call(?: us)?(?: on| at)?)[\s:.–-]{0,4}(?P<number>\+?[\d(][\d ()./-]{5,20}\d)").ok()
});

static EMAIL: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"[A-Za-z0-9._%+-]{1,64}@[A-Za-z0-9.-]{1,100}\.[A-Za-z]{2,20}").ok()
});

static TIMES: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"(?i)(?P<h>\d{1,2})(?:[:.h](?P<m>\d{2}))?\s*(?P<half>a\.?m\b\.?|p\.?m\b\.?)?(?:\s*(?:uhr|h|hrs)\b)?").ok()
});

/// The digits of a phone number, enough of them to be one.
pub fn digits(text: &str) -> Option<String> {
    let digits: String = text.chars().filter(char::is_ascii_digit).collect();
    (6..=16).contains(&digits.len()).then_some(digits)
}

impl Facts {
    /// Whether it says where the place is, or how to reach it.
    pub fn is_somewhere(&self) -> bool {
        !self.street.is_empty() || !self.phone.is_empty() || !self.town.is_empty()
    }

    /// Fill what is still empty from these lines.
    pub fn read(&mut self, lines: &[Line]) {
        for (i, line) in lines.iter().enumerate() {
            let before = i.checked_sub(1).and_then(|i| lines.get(i));
            self.address(&line.text, before.map(|l| l.text.as_str()));
            self.reach(line);
        }
        if self.hours.is_empty() {
            self.hours = hours(lines.iter().map(|l| l.text.as_str()));
        }
    }

    /// A line with an address, and the one above it.
    pub fn address(&mut self, text: &str, before: Option<&str>) {
        if !self.postcode.is_empty() || text.len() > 200 {
            return;
        }
        let mut text = text.trim().trim_end_matches('.');
        let country = COUNTRY.as_ref().and_then(|r| r.captures(text));
        if let Some(found) = &country {
            text = &text[..found.get(0).map_or(text.len(), |m| m.start())];
        }
        // "Address: 4 Mill Lane, Bath BA1 1AA"
        let bare = text.split_once(": ").map_or(text, |(_, rest)| rest);
        let Some(found) = ADDRESSES.iter().find_map(|r| r.captures(bare)) else {
            return;
        };
        let part = |name: &str| found.name(name).map_or("", |m| m.as_str().trim());
        let street = match part("street") {
            "" => before.map(str::trim).filter(|b| {
                let is_number = digits(b).is_some_and(|d| d.len() + 4 > b.len());
                b.len() <= 90 && b.chars().any(|c| c.is_ascii_digit()) && !is_number
            }),
            street => Some(street),
        };
        // Any capital word before five digits looks like a town.
        let Some(street) = street else {
            return;
        };
        self.street = street.trim_end_matches(',').to_owned();
        self.postcode = part("postcode").to_owned();
        self.region = part("region").to_owned();
        self.town = part("town").to_owned();
        let country = country.as_ref().and_then(|c| c.get(1));
        self.country = country.map_or("", |c| c.as_str()).to_owned();
    }

    fn reach(&mut self, line: &Line) {
        for href in &line.links {
            if let Some(number) = href.strip_prefix("tel:") {
                if self.phone.is_empty() {
                    let own = PHONE.as_ref().and_then(|r| r.captures(&line.text));
                    let own = own.and_then(|c| Some(c.name("number")?.as_str().to_owned()));
                    let own = own.or_else(|| number_in(&line.text, number));
                    self.phone = own.unwrap_or_else(|| number.to_owned());
                }
            }
            if let Some(mail) = href.strip_prefix("mailto:") {
                let mail = mail.split('?').next().unwrap_or("");
                if self.email.is_empty() && mail.contains('@') {
                    mail.clone_into(&mut self.email);
                }
            }
        }
        if self.phone.is_empty() {
            if let Some(found) = PHONE.as_ref().and_then(|r| r.captures(&line.text)) {
                let number = found.name("number").map_or("", |m| m.as_str());
                if digits(number).is_some() {
                    number.trim().clone_into(&mut self.phone);
                }
            }
        }
        if self.email.is_empty() {
            if let Some(found) = EMAIL.as_ref().and_then(|r| r.find(&line.text)) {
                found.as_str().clone_into(&mut self.email);
            }
        }
    }

    pub fn hours_value(&self) -> Option<FieldValue> {
        let row = |h: &Hours| {
            BTreeMap::from([
                ("day".to_owned(), FieldValue::Text(DAYS[h.day].0.to_owned())),
                ("opens".to_owned(), FieldValue::Text(h.opens.clone())),
                ("closes".to_owned(), FieldValue::Text(h.closes.clone())),
            ])
        };
        (!self.hours.is_empty()).then(|| FieldValue::Rows(self.hours.iter().map(row).collect()))
    }
}

/// `(512) 555-0110` out of a line, for a link to `tel:+15125550110`.
fn number_in(text: &str, number: &str) -> Option<String> {
    let wanted = digits(number)?;
    let is_part = |c: char| c.is_ascii_digit() || " ()+-./".contains(c);
    let runs = text.split(|c| !is_part(c)).map(str::trim);
    runs.filter(|run| digits(run).is_some_and(|d| wanted.ends_with(d.trim_start_matches('0'))))
        .map(|run| run.trim_end_matches(['.', '-', '/']).to_owned())
        .next()
}

/// The day a word names, in the languages of most sites.
fn day_of(word: &str) -> Option<usize> {
    let word = word
        .trim_matches(|c: char| !c.is_alphabetic())
        .to_lowercase();
    let word = word.strip_suffix("-feira").unwrap_or(&word);
    Some(match word {
        "monday" | "mon" | "mo" | "montag" | "lunes" | "lun" | "segunda" | "seg" | "lundi" => 0,
        "tuesday" | "tue" | "tues" | "tu" | "dienstag" | "di" | "martes" | "terça" | "ter"
        | "mardi" | "mar" => 1,
        "wednesday" | "wed" | "we" | "mittwoch" | "mi" | "miércoles" | "mié" | "quarta" | "qua"
        | "mercredi" | "mer" => 2,
        "thursday" | "thu" | "thur" | "thurs" | "th" | "donnerstag" | "do" | "jueves" | "jue"
        | "quinta" | "qui" | "jeudi" | "jeu" => 3,
        "friday" | "fri" | "fr" | "freitag" | "viernes" | "vie" | "sexta" | "sex" | "vendredi"
        | "ven" => 4,
        "saturday" | "sat" | "sa" | "samstag" | "sonnabend" | "sábado" | "sáb" | "sab"
        | "samedi" | "sam" => 5,
        "sunday" | "sun" | "su" | "sonntag" | "so" | "domingo" | "dom" | "dimanche" | "dim" => 6,
        _ => return None,
    })
}

/// `08:00:00`, `8am` and `17.30` as `08:00` and so on, in the order they stand.
pub fn times(text: &str) -> Vec<String> {
    let Some(times) = TIMES.as_ref() else {
        return Vec::new();
    };
    let mut found: Vec<(u32, u32, Option<bool>)> = Vec::new();
    let mut end = 0;
    for c in times.captures_iter(text).take(12) {
        let (Some(all), Some(hour)) = (c.get(0), c.name("h")) else {
            continue;
        };
        // The seconds of `08:00:00`.
        if all.start() == end + 1 && end > 0 && text[end..].starts_with(':') {
            end = all.end();
            continue;
        }
        end = all.end();
        let hour: u32 = hour.as_str().parse().unwrap_or(99);
        let minute: u32 = c.name("m").map_or(0, |m| m.as_str().parse().unwrap_or(99));
        let half = c
            .name("half")
            .map(|h| h.as_str().to_lowercase().starts_with('p'));
        if hour <= 24 && minute <= 59 {
            found.push((hour, minute, half));
        }
    }
    // "8 - 5pm" begins in the morning, "1 - 5pm" does not.
    for i in 1..found.len() {
        if let (None, Some(true)) = (found[i - 1].2, found[i].2) {
            let (a, b) = (found[i - 1].0 % 12, found[i].0 % 12);
            found[i - 1].2 = Some(a <= b && found[i - 1].0 <= 12);
        }
    }
    let clock = |(hour, minute, half): (u32, u32, Option<bool>)| {
        let hour = match half {
            Some(true) if hour < 12 => hour + 12,
            Some(false) if hour == 12 => 0,
            _ => hour,
        };
        match hour {
            24 => "23:59".to_owned(),
            _ => format!("{hour:02}:{minute:02}"),
        }
    };
    found.into_iter().map(clock).collect()
}

/// Opening hours out of lines like `Monday to Friday 8am - 5pm`.
pub fn hours<'l>(lines: impl Iterator<Item = &'l str>) -> Vec<Hours> {
    let mut out: Vec<Hours> = Vec::new();
    for line in lines {
        if line.len() > 160 {
            continue;
        }
        let split = line
            .find(|c: char| c.is_ascii_digit())
            .unwrap_or(line.len());
        let (days, rest) = line.split_at(split);
        let lower = days.to_lowercase();
        let every = [
            "daily",
            "every day",
            "täglich",
            "todos los días",
            "todos os dias",
            "tous les jours",
        ];
        let mut open = [false; 7];
        if every.iter().any(|w| lower.contains(w)) {
            open = [true; 7];
        } else if lower.contains("weekdays") {
            open[..5].fill(true);
        } else {
            let mut last: Option<usize> = None;
            let mut is_range = false;
            let spaced = lower
                .replace(['-', '–', '—'], " - ")
                .replace(" - feira", "");
            let mut is_first = true;
            for word in spaced.split_whitespace() {
                match day_of(word) {
                    Some(day) => {
                        if let (Some(from), true) = (last, is_range) {
                            let mut at = from;
                            while at != day {
                                at = (at + 1) % 7;
                                open[at] = true;
                            }
                        }
                        open[day] = true;
                        (last, is_range, is_first) = (Some(day), false, false);
                    }
                    None => {
                        // A sentence that only mentions a day.
                        if is_first
                            && !matches!(
                                word,
                                "open" | "geöffnet" | "de" | "von" | "from" | "hours:"
                            )
                        {
                            break;
                        }
                        is_range |= matches!(
                            word,
                            "-" | "to" | "bis" | "a" | "à" | "au" | "through" | "thru" | "until"
                        );
                    }
                }
            }
        }
        if !open.contains(&true) {
            continue;
        }
        let times = times(rest);
        for pair in times.as_chunks::<2>().0.iter().take(3) {
            for (day, _) in open.iter().enumerate().filter(|(_, is_open)| **is_open) {
                let hour = Hours {
                    day,
                    opens: pair[0].clone(),
                    closes: pair[1].clone(),
                };
                if !out.contains(&hour) && out.len() < 28 {
                    out.push(hour);
                }
            }
        }
    }
    out.sort_by(|a, b| (a.day, &a.opens).cmp(&(b.day, &b.opens)));
    out
}

/// The day a value of a field names: `mon`, `Monday` or `1`.
pub fn day_named(text: &str) -> Option<usize> {
    day_of(text.split_whitespace().next()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(html: &str) -> Facts {
        let mut lines = Vec::new();
        lines_of(html, false, &mut lines);
        let mut facts = Facts::default();
        facts.read(&lines);
        facts
    }

    #[test]
    fn addresses_are_read_as_people_write_them() {
        for (html, want) in [
            (
                "<p>210 Congress Avenue<br>Austin, Texas 78701</p>",
                ("210 Congress Avenue", "Austin", "Texas", "78701"),
            ),
            (
                "<p>5 Larimer Square, Suite 4, Denver, CO 80202, USA</p>",
                ("5 Larimer Square, Suite 4", "Denver", "CO", "80202"),
            ),
            (
                "<p>9 Mill Lane</p><p>Bath BA1 1AA</p>",
                ("9 Mill Lane", "Bath", "", "BA1 1AA"),
            ),
            (
                "<p>Lindenstraße 7, 10969 Berlin</p>",
                ("Lindenstraße 7", "Berlin", "", "10969"),
            ),
            (
                "<p>Rua Augusta 1200<br>São Paulo - SP, 01305-100</p>",
                ("Rua Augusta 1200", "São Paulo", "SP", "01305-100"),
            ),
            (
                "<p>Address: 4 Lyon Street, Ashford TN23 1AA</p>",
                ("4 Lyon Street", "Ashford", "", "TN23 1AA"),
            ),
            ("<p>We sold 12000 Loaves</p>", ("", "", "", "")),
        ] {
            let f = read(html);
            assert_eq!(
                (&*f.street, &*f.town, &*f.region, &*f.postcode),
                want,
                "{html}"
            );
        }
    }

    #[test]
    fn numbers_and_mail_come_from_links_and_words() {
        let f = read("<p>Call us on <a href=\"tel:+15125550110\">(512) 555-0110</a> or write to <a href=\"mailto:austin@a.example?subject=x\">us</a>.</p>");
        assert_eq!(
            (&*f.phone, &*f.email),
            ("(512) 555-0110", "austin@a.example")
        );
        let f = read("<p>Phone: 01225 555011</p><p>Email: bath@a.example</p>");
        assert_eq!((&*f.phone, &*f.email), ("01225 555011", "bath@a.example"));
        assert_eq!(read("<p>We have 12 rooms.</p>").phone, "");
    }

    #[test]
    fn hours_are_read_in_several_languages() {
        let read = |text: &str| -> Vec<String> {
            let rows = hours(text.lines());
            rows.iter()
                .map(|h| format!("{} {}-{}", DAYS[h.day].0, h.opens, h.closes))
                .collect()
        };
        assert_eq!(read("Monday to Friday 8am - 5pm").len(), 5);
        assert_eq!(read("Monday to Friday 8am - 5pm")[0], "mon 08:00-17:00");
        assert_eq!(read("Sat 9:30 – 13:00\nSunday closed"), ["sat 09:30-13:00"]);
        assert_eq!(read("Mo-Do 9-12 und 14-18 Uhr").len(), 8);
        assert_eq!(read("Segunda a sexta: 8h às 18h")[4], "fri 08:00-18:00");
        assert_eq!(
            read("Sábado y domingo 10.00 a 14.00"),
            ["sat 10:00-14:00", "sun 10:00-14:00"]
        );
        assert_eq!(
            read("Fri - Sun 1 - 5pm"),
            ["fri 13:00-17:00", "sat 13:00-17:00", "sun 13:00-17:00"]
        );
        assert_eq!(
            read("In 2009 we opened on Monday 5 to 7 people"),
            Vec::<String>::new()
        );
        assert_eq!(times("08:00:00"), ["08:00"]);
    }
}
