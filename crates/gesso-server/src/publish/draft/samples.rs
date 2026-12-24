//! Texts that came with a starter or a ready-made section and are made up: a
//! telephone number, opening hours, a price. They are found by comparing whole
//! texts, so the pages carry no mark, and sites that exist already are checked
//! too.

use super::{quoted, Finding, Level};
use gesso_core::sections::{self, Fact, Sample};
use serde_json::Value;
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::LazyLock;

const SITE: &str = "{site}";

/// People have short texts such as "€14" or "Free" of their own. These count
/// only next to another text of the same starter.
const SHORT: usize = 12;

/// Characters of a text in the message.
const SHOWN: usize = 40;

struct Known {
    sample: Sample,
    /// Bits of the starters and sections that it comes with.
    from: u64,
}

struct Book {
    known: Vec<Known>,
    /// Places in `known`. A text with the name of the site is not in here.
    by_text: HashMap<String, usize>,
    named: Vec<usize>,
    /// Hashes of the longer texts of each starter and section.
    around: HashMap<u64, u64>,
}

static BOOK: LazyLock<Book> = LazyLock::new(|| {
    let mut book = Book {
        known: Vec::new(),
        by_text: HashMap::new(),
        named: Vec::new(),
        around: HashMap::new(),
    };
    let mut bit = 1;
    for starter in crate::templates::list().unwrap_or_default() {
        book.add(&starter.samples, bit);
        let texts = (starter.pages.iter().map(|page| &page.tree))
            .filter_map(|tree| serde_json::to_value(tree).ok());
        texts.for_each(|tree| book.surround(&tree, bit));
        for item in starter.collections.iter().flat_map(|c| &c.items) {
            for value in item.data.values().filter_map(Value::as_str) {
                book.hear(value, bit);
            }
        }
        bit <<= 1;
    }
    let all: Value = serde_json::from_str(sections::source()).unwrap_or_default();
    for (name, section) in sections::all() {
        book.add(&section.samples, bit);
        book.surround(&all[name], bit);
        bit <<= 1;
    }
    book
});

fn mark(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.trim().hash(&mut hasher);
    hasher.finish()
}

fn is_long(text: &str) -> bool {
    text.trim().chars().nth(SHORT - 1).is_some()
}

impl Book {
    fn add(&mut self, samples: &[Sample], bit: u64) {
        // The check for sample addresses finds these wherever they stand.
        for sample in samples.iter().filter(|s| s.what != Fact::Mail) {
            if let Some(at) = self.by_text.get(&sample.text) {
                self.known[*at].from |= bit;
                continue;
            }
            let at = self.known.len();
            if sample.text.contains(SITE) {
                self.named.push(at);
            } else {
                self.by_text.insert(sample.text.clone(), at);
            }
            self.known.push(Known {
                sample: sample.clone(),
                from: bit,
            });
        }
    }

    fn hear(&mut self, text: &str, bit: u64) {
        if is_long(text) && !text.contains(SITE) {
            *self.around.entry(mark(text)).or_default() |= bit;
        }
    }

    /// Every text below `value`.
    fn surround(&mut self, value: &Value, bit: u64) {
        match value {
            Value::Object(map) => {
                for (key, value) in map {
                    match value {
                        Value::String(text) if key != "href" => self.hear(text, bit),
                        other => self.surround(other, bit),
                    }
                }
            }
            Value::Array(all) => all.iter().for_each(|value| self.surround(value, bit)),
            _ => {}
        }
    }

    fn find(&self, text: &str) -> Option<usize> {
        let text = text.trim();
        if let Some(at) = self.by_text.get(text) {
            return Some(*at);
        }
        self.named.iter().copied().find(|at| {
            let sample = &self.known[*at].sample.text;
            sample.split_once(SITE).is_some_and(|(before, after)| {
                let rest = text.strip_prefix(before);
                rest.is_some_and(|rest| rest.len() > after.len() && rest.ends_with(after))
            })
        })
    }
}

/// What is made up in the texts of one page or item, each with its place: the
/// id of a block or the key of a field.
pub(crate) fn places<'a>(
    texts: impl Iterator<Item = (&'a str, &'a str)>,
) -> Vec<(&'a str, &'static Sample)> {
    let book = &*BOOK;
    let mut around = 0;
    let mut found: Vec<(&str, usize)> = Vec::new();
    for (place, text) in texts {
        if text.is_empty() {
            continue;
        }
        if let Some(at) = book.find(text) {
            found.push((place, at));
        }
        if is_long(text) {
            around |= book.around.get(&mark(text)).copied().unwrap_or_default();
        }
    }
    found.retain(|(_, at)| {
        let Known { sample, from } = &book.known[*at];
        is_long(&sample.text) || from & around != 0
    });
    let of = |(place, at): (&'a str, usize)| (place, &book.known[at].sample);
    found.into_iter().map(of).collect()
}

/// The same as a finding, with the places once each.
pub(super) fn find<'a>(
    texts: impl Iterator<Item = (&'a str, &'a str)>,
) -> (Option<Finding>, Vec<String>) {
    let mut places: Vec<String> = Vec::new();
    let mut samples: Vec<&'static Sample> = Vec::new();
    for (place, sample) in self::places(texts) {
        if !places.iter().any(|known| known == place) {
            places.push(place.to_owned());
        }
        if !samples.contains(&sample) {
            samples.push(sample);
        }
    }
    if samples.is_empty() {
        return (None, places);
    }
    let short: Vec<String> = samples.iter().map(|s| shortened(&s.text)).collect();
    let message = format!(
        "Replace {} with your own.",
        quoted(short.iter().map(String::as_str))
    );
    let mut finding = Finding::new(Level::Warn, "sample_fact", "Sample texts", message);
    finding.samples = samples;
    (Some(finding), places)
}

fn shortened(text: &str) -> String {
    let text = text.strip_prefix(SITE).unwrap_or(text).trim();
    let line = text.lines().next().unwrap_or_default();
    match line.char_indices().nth(SHOWN) {
        // At the end of a word.
        Some((end, _)) => {
            let cut = line[..end]
                .rsplit_once(' ')
                .map_or(&line[..end], |(a, _)| a);
            format!("{}…", cut.trim_end_matches([',', '.']))
        }
        None => line.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(texts: &[&str]) -> Option<String> {
        find(texts.iter().map(|text| ("a", *text)))
            .0
            .map(|f| f.message)
    }

    #[test]
    fn a_text_of_a_starter_is_found_until_it_is_changed() {
        let said = message(&["12 Garden Street", "Tuesday to Saturday, 9:00 to 18:00 "]);
        assert_eq!(
            said.as_deref(),
            Some("Replace “12 Garden Street” and “Tuesday to Saturday, 9:00 to 18:00” with your own.")
        );
        for own in [
            "14 Garden Street",
            "We are at 12 Garden Street",
            "",
            "Flowers",
        ] {
            assert_eq!(message(&[own]), None, "{own}");
        }
        let (found, places) =
            find([("a", "12 Garden Street"), ("b", "12 Garden Street")].into_iter());
        assert_eq!(places, ["a", "b"]);
        assert_eq!(found.unwrap().samples.len(), 1);
    }

    /// A price that people chose themselves is nobody's sample.
    #[test]
    fn a_short_one_counts_next_to_other_texts_of_its_starter() {
        assert_eq!(
            message(&["€14", "$20", "Free", "Ten tulips from Holland"]),
            None
        );
        assert_eq!(
            message(&["€14", "Red, white or mixed"]).as_deref(),
            Some("Replace “€14” with your own.")
        );
        // Of another starter than the text next to it.
        assert_eq!(message(&["$8", "Red, white or mixed"]), None);
        let section = ["$20", "Say what comes on top, for example delivery or tax."];
        assert!(message(&section).unwrap().contains("“$20”"));
    }

    #[test]
    fn a_text_with_the_name_of_the_site_is_found_too() {
        let of = |name: &str| {
            let studio = crate::templates::load("north-studio").unwrap();
            let mut texts = studio.samples.into_iter().map(|s| s.text);
            let text = texts.find(|text| text.contains(SITE)).unwrap();
            text.replace(SITE, name)
        };
        let said = message(&[&of("Casa Lume")]).unwrap();
        assert!(
            said.starts_with("Replace “is a handful of architects"),
            "{said}"
        );
        assert!(said.contains('…'), "{said}");
        assert_eq!(message(&[&format!("{} And more.", of("Casa Lume"))]), None);
    }

    /// Whoever keeps the words of a section gets told about each of them.
    #[test]
    fn every_sample_of_a_starter_and_a_section_is_found() {
        let of_starters = crate::templates::list().unwrap().into_iter();
        let samples = of_starters.flat_map(|t| t.samples);
        let of_sections = sections::all().values().flat_map(|s| s.samples.clone());
        for sample in samples.chain(of_sections) {
            let known = BOOK.find(&sample.text.replace(SITE, "Casa Lume"));
            assert_eq!(known.is_some(), sample.what != Fact::Mail, "{sample:?}");
        }
    }
}
