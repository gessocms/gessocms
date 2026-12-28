//! What a location says about itself: its hours, its address, and all of it for
//! search engines.

use super::{shown, Priced};
use crate::model::{CollectionItem, FieldValue};
use serde_json::{json, Map, Value};

const DAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
const NAMES: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hours {
    /// From Monday on: when it opens and closes, several times with a break.
    pub week: [Vec<(String, String)>; 7],
    pub other: Vec<OtherDay>,
}

/// Days with other hours than usual.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtherDay {
    pub from: String,
    pub until: String,
    /// Closed without.
    pub times: Option<(String, String)>,
    pub note: String,
}

/// The hours of a location, sorted.
#[must_use]
pub fn hours_of(place: &CollectionItem) -> Hours {
    let rows = |key: &str| match place.data.get(key) {
        Some(FieldValue::Rows(rows)) => rows.as_slice(),
        _ => &[],
    };
    let mut out = Hours::default();
    for row in rows("hours") {
        let of = |key: &str| match row.get(key) {
            Some(FieldValue::Choices(picked)) => picked.first().map(|p| p.value.as_str()),
            Some(FieldValue::Text(text)) => Some(text.as_str()),
            _ => None,
        };
        let day = of("day").and_then(|day| DAYS.iter().position(|d| *d == day));
        if let (Some(day), Some(opens), Some(closes)) = (day, of("opens"), of("closes")) {
            out.week[day].push((opens.to_owned(), closes.to_owned()));
        }
    }
    out.week.iter_mut().for_each(|day| day.sort());
    for row in rows("special_hours") {
        let of = |key: &str| match row.get(key) {
            Some(FieldValue::Date(text) | FieldValue::Text(text) | FieldValue::LongText(text)) => {
                text.trim()
            }
            _ => "",
        };
        let from = of("from");
        if from.is_empty() {
            continue;
        }
        let until = Some(of("until")).filter(|until| *until > from);
        let times = (of("opens"), of("closes"));
        out.other.push(OtherDay {
            from: from.to_owned(),
            until: until.unwrap_or(from).to_owned(),
            times: (!times.0.is_empty() && !times.1.is_empty())
                .then(|| (times.0.to_owned(), times.1.to_owned())),
            note: of("note").to_owned(),
        });
    }
    out.other.sort_by(|a, b| a.from.cmp(&b.from));
    out.other.dedup();
    out
}

/// `17:30` as the language writes it: `5:30 pm` in English of America.
#[must_use]
pub fn clock(time: &str, lang: &str) -> String {
    let lang = lang.to_ascii_lowercase();
    let half = lang == "en" || lang == "en-us" || lang == "en-ca" || lang == "en-au";
    let parts = time.split_once(':').filter(|_| half);
    let Some((hour, minute)) = parts.and_then(|(h, m)| Some((h.parse::<u32>().ok()?, m))) else {
        return time.to_owned();
    };
    let half = if hour < 12 { "am" } else { "pm" };
    let hour = match hour % 12 {
        0 => 12,
        hour => hour,
    };
    match minute {
        "00" => format!("{hour} {half}"),
        minute => format!("{hour}:{minute} {half}"),
    }
}

pub(super) fn span(opens: &str, closes: &str, lang: &str) -> String {
    format!("{} – {}", clock(opens, lang), clock(closes, lang))
}

/// The week in lines. Days in a row with the same hours share one.
pub(super) fn week(hours: &Hours, lang: &str) -> Vec<(String, String)> {
    let words = super::local_words(lang);
    if hours.week.iter().all(Vec::is_empty) {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut at = 0;
    while at < 7 {
        let same = hours.week[at..]
            .iter()
            .take_while(|d| **d == hours.week[at]);
        let last = at + same.count() - 1;
        let days = match last - at {
            0 => words.days[at].clone(),
            _ => format!("{} – {}", words.days[at], words.days[last]),
        };
        let times: Vec<String> = (hours.week[at].iter())
            .map(|(opens, closes)| span(opens, closes, lang))
            .collect();
        let times = match times.is_empty() {
            true => words.closed.clone(),
            false => times.join(", "),
        };
        out.push((days, times));
        at = last + 1;
    }
    out
}

/// On one line: `12 Hill Street, 78701 Austin`.
#[must_use]
pub fn address_of(place: &CollectionItem) -> String {
    let town = [shown(place, "postcode"), shown(place, "town")];
    let town = town.map(str::to_owned).join(" ");
    let all = [shown(place, "street"), town.trim()];
    let all: Vec<&str> = all.into_iter().filter(|part| !part.is_empty()).collect();
    all.join(", ")
}

/// Latitude and longitude.
#[must_use]
pub fn position_of(place: &CollectionItem) -> Option<(f64, f64)> {
    let of = |key: &str| match place.data.get(key) {
        Some(FieldValue::Number(n)) if n.is_finite() => Some(*n),
        _ => None,
    };
    Some((of("lat")?, of("lng")?))
}

/// A link to the way there, on a map of OpenStreetMap. Nothing is loaded from
/// there before somebody follows it.
pub(super) fn route(place: &CollectionItem) -> Option<String> {
    let mut url = url::Url::parse("https://www.openstreetmap.org/").ok()?;
    if let Some((lat, lng)) = position_of(place) {
        url.query_pairs_mut()
            .append_pair("mlat", &lat.to_string())
            .append_pair("mlon", &lng.to_string());
        url.set_fragment(Some(&format!("map=17/{lat}/{lng}")));
        return Some(url.into());
    }
    let address = address_of(place);
    if address.is_empty() {
        return None;
    }
    url.set_path("search");
    let country = shown(place, "country");
    let query = [address.as_str(), country].join(", ");
    url.query_pairs_mut()
        .append_pair("query", query.trim_end_matches([',', ' ']));
    Some(url.into())
}

/// Opening hours in a line as search engines read them, if they are clear.
#[must_use]
pub fn spans(text: &str) -> Option<Value> {
    let spans = gesso_core::hours::read(text)?;
    let spans = spans.iter().flat_map(|span| {
        let days: Vec<&str> = span.days.iter().map(|day| NAMES[*day]).collect();
        let times = span.times.iter();
        times.map(move |(opens, closes)| json!({
            "@type": "OpeningHoursSpecification", "dayOfWeek": days, "opens": opens, "closes": closes,
        }))
    });
    Some(spans.collect())
}

/// The location as search engines read it, without its address on the web.
#[must_use]
pub fn about(place: &CollectionItem, priced: &[Priced], today: &str) -> Value {
    let mut out = Map::new();
    let mut put = |key: &str, value: Value| {
        let empty = match &value {
            Value::String(text) => text.is_empty(),
            Value::Array(list) => list.is_empty(),
            Value::Null => true,
            _ => false,
        };
        if !empty {
            out.insert(key.into(), value);
        }
    };
    let of = |key| shown(place, key);
    put("@type", json!("LocalBusiness"));
    put("name", json!(place.title));
    put("description", json!(of("intro")));
    put("telephone", json!(of("phone")));
    put("email", json!(of("email")));
    let mut address = Map::new();
    for (key, field) in [
        ("streetAddress", "street"),
        ("postalCode", "postcode"),
        ("addressLocality", "town"),
        ("addressRegion", "region"),
        ("addressCountry", "country"),
    ] {
        if !of(field).is_empty() {
            address.insert(key.into(), json!(of(field)));
        }
    }
    if !address.is_empty() {
        address.insert("@type".into(), json!("PostalAddress"));
        put("address", Value::Object(address));
    }
    if let Some((lat, lng)) = position_of(place) {
        put(
            "geo",
            json!({ "@type": "GeoCoordinates", "latitude": lat, "longitude": lng }),
        );
    }
    let hours = hours_of(place);
    let mut spans: Vec<(&(String, String), Vec<&str>)> = Vec::new();
    for (day, times) in hours.week.iter().enumerate() {
        for time in times {
            match spans.iter_mut().find(|(known, _)| *known == time) {
                Some((_, days)) => days.push(NAMES[day]),
                None => spans.push((time, vec![NAMES[day]])),
            }
        }
    }
    let spans = spans.into_iter().map(|((opens, closes), days)| {
        json!({
            "@type": "OpeningHoursSpecification", "dayOfWeek": days, "opens": opens, "closes": closes,
        })
    });
    put("openingHoursSpecification", spans.collect());
    let other = hours.other.iter().filter(|day| day.until.as_str() >= today);
    let other = other.map(|day| {
        // Closed is written as opening and closing at the same time.
        let (opens, closes) = day
            .times
            .clone()
            .unwrap_or(("00:00".into(), "00:00".into()));
        json!({
            "@type": "OpeningHoursSpecification", "opens": opens, "closes": closes,
            "validFrom": day.from, "validThrough": day.until,
        })
    });
    put("specialOpeningHoursSpecification", other.collect());
    let offers = priced.iter().map(|one| {
        let mut offer = json!({
            "@type": "Offer", "itemOffered": { "@type": "Service", "name": one.name },
        });
        if !one.price.is_empty() {
            offer["description"] = json!(one.price);
        }
        offer
    });
    put("makesOffer", offers.collect());
    Value::Object(out)
}
