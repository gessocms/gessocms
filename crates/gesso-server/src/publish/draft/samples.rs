//! Texts and pictures that came with a starter or a ready-made section and are
//! still as they came: whoever puts them online speaks as somebody else. They
//! are found by comparing whole texts and the address of the file, so the pages
//! carry no mark, and sites that exist already are checked too.

use super::{Finding, Level};
use crate::templates::{Picture, Template, TemplateNode};
use gesso_core::content::value::plain_text;
use gesso_core::sections::{self, Fact, Sample};
use serde::Serialize;
use serde_json::Value;
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::LazyLock;

const SITE: &str = "{site}";

/// People have short texts such as "€14" or "Free" of their own. These count
/// only next to another text of the same starter.
const SHORT: usize = 12;

/// Characters of a text in the list of what was found.
const SHOWN: usize = 200;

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
    /// Address of a picture in the library → its place in `known`.
    pictures: HashMap<String, usize>,
}

static BOOK: LazyLock<Book> = LazyLock::new(|| {
    let mut book = Book {
        known: Vec::new(),
        by_text: HashMap::new(),
        named: Vec::new(),
        around: HashMap::new(),
        pictures: HashMap::new(),
    };
    let mut bit = 1;
    for starter in crate::templates::list().unwrap_or_default() {
        book.add(&starter.samples, bit);
        book.read(&starter, bit);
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

    /// Everything else that a starter says and shows.
    fn read(&mut self, starter: &Template, bit: u64) {
        fn walk(node: &TemplateNode, texts: &mut Vec<String>) {
            // What stands on a button says what it does, and that stays true.
            if !matches!(node.kind.as_str(), "button" | "link") {
                texts.extend(node.text.clone());
                let props = ["text", "alt"].into_iter();
                let props = props.filter_map(|key| node.props.get(key)?.as_str());
                texts.extend(props.map(str::to_owned));
            }
            node.children.iter().for_each(|child| walk(child, texts));
        }
        let mut texts: Vec<String> = Vec::new();
        for page in &starter.pages {
            walk(&page.tree, &mut texts);
            let seo = page.seo.values().filter_map(Value::as_str);
            texts.extend(seo.map(str::to_owned));
        }
        texts.extend(starter.look.footer_text().map(str::to_owned));
        let items = starter.collections.iter().flat_map(|c| &c.items);
        let values = items.flat_map(|item| item.data.values().filter_map(Value::as_str));
        // The year of a project is short, and so is the name of a tag.
        let values = values.filter(|text| is_long(text) && !text.starts_with('{'));
        texts.extend(values.map(str::to_owned));
        let named = |text: &str| starter.samples.iter().any(|sample| sample.text == text);
        texts.retain(|text| {
            let text = text.trim();
            let own = text.is_empty() || text == SITE || named(text);
            !own && !starter.fits.iter().any(|fits| fits == text)
        });
        let what = Fact::Text;
        let texts: Vec<Sample> = texts
            .into_iter()
            .map(|text| Sample {
                text: text.trim().to_owned(),
                what,
            })
            .collect();
        self.add(&texts, bit);
        for spec in &starter.pictures {
            let Ok(picture) = Picture::load(spec) else {
                continue;
            };
            self.pictures.insert(picture.src, self.known.len());
            self.known.push(Known {
                sample: Sample {
                    text: spec.alt.clone(),
                    what: Fact::Picture,
                },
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
        if text.contains("/media/") {
            let mut pictures = self.pictures.iter();
            return pictures
                .find(|(src, _)| text.contains(*src))
                .map(|(_, at)| *at);
        }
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
/// id of a block or the key of a field. A text reads as it does there, with the
/// name of the site, and a picture has its description.
pub(crate) fn places<'a>(
    texts: impl Iterator<Item = (&'a str, &'a str)>,
) -> Vec<(&'a str, Sample)> {
    let book = &*BOOK;
    let mut around = 0;
    let mut found: Vec<(&str, &str, usize)> = Vec::new();
    for (place, text) in texts {
        if text.is_empty() {
            continue;
        }
        if let Some(at) = book.find(text) {
            found.push((place, text, at));
        }
        if is_long(text) {
            around |= book.around.get(&mark(text)).copied().unwrap_or_default();
        }
    }
    // Its description belongs to the picture.
    let pictures: Vec<(&str, &str)> = (found.iter())
        .map(|(place, _, at)| (*place, &book.known[*at].sample))
        .filter(|(_, sample)| sample.what == Fact::Picture)
        .map(|(place, sample)| (place, sample.text.as_str()))
        .collect();
    found.retain(|(place, _, at)| {
        let Known { sample, from } = &book.known[*at];
        let told = sample.what == Fact::Text && pictures.contains(&(*place, sample.text.as_str()));
        !told && (is_long(&sample.text) || from & around != 0)
    });
    let of = |(place, text, at): (&'a str, &'a str, usize)| {
        let Sample { text: known, what } = &book.known[at].sample;
        let text = match what {
            Fact::Claim | Fact::Text => shown(text, SHOWN),
            _ => known.clone(),
        };
        (place, Sample { text, what: *what })
    };
    found.into_iter().map(of).collect()
}

/// One text or picture that is still as it came.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(super) struct Left {
    text: String,
    what: Fact,
    /// The block or the field it stands in. Nothing for what search engines read.
    #[serde(skip_serializing_if = "Option::is_none")]
    at: Option<String>,
}

/// The same as a finding, with the places once each.
pub(super) fn find<'a>(
    texts: impl Iterator<Item = (&'a str, &'a str)>,
) -> (Option<Finding>, Vec<String>) {
    let mut places: Vec<String> = Vec::new();
    let mut left: Vec<Left> = Vec::new();
    for (place, sample) in self::places(texts) {
        let at = (!place.is_empty()).then(|| place.to_owned());
        places.extend(at.clone().filter(|at| !places.contains(at)));
        let Sample { text, what } = sample;
        let one = Left { text, what, at };
        if !left.contains(&one) {
            left.push(one);
        }
    }
    if left.is_empty() {
        return (None, places);
    }
    let message = format!("Still from the example: {}.", counted(&left));
    let mut finding = Finding::new(Level::Warn, "sample_fact", "Not yours yet", message);
    finding.samples = left;
    (Some(finding), places)
}

/// "the phone number, 3 prices, 5 texts and 4 pictures"
fn counted(left: &[Left]) -> String {
    let count = |of: &[Fact]| left.iter().filter(|left| of.contains(&left.what)).count();
    let has = |of| count(&[of]) > 0;
    let mut out: Vec<String> = Vec::new();
    for (what, name) in [
        (Fact::Phone, "the phone number"),
        (Fact::Hours, "the opening hours"),
        (Fact::Address, "the address"),
    ] {
        out.extend(has(what).then(|| name.to_owned()));
    }
    let texts = [Fact::Claim, Fact::Text, Fact::Link];
    for (of, one) in [
        (&[Fact::Price][..], "price"),
        (&texts, "text"),
        (&[Fact::Picture], "picture"),
    ] {
        match count(of) {
            0 => {}
            many => out.push(gesso_db::audit::counted(many, one)),
        }
    }
    match out.pop() {
        Some(last) if !out.is_empty() => format!("{} and {last}", out.join(", ")),
        last => last.unwrap_or_default(),
    }
}

/// The footer that came with the starter, below every page.
pub(super) fn around(text: Option<&str>) -> Option<Finding> {
    let (found, _) = find(text.map(|text| ("", text)).into_iter());
    let text = &found?.samples[0].text;
    let message = format!("The footer of every page still says “{text}”, from the example.");
    Some(Finding::new(Level::Warn, "sample_frame", "Footer", message))
}

/// The words of `text` in one line.
pub(super) fn shown(text: &str, most: usize) -> String {
    let plain = match text.trim_start().starts_with('<') {
        true => plain_text(text),
        false => text.to_owned(),
    };
    let line = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(most) {
        // At the end of a word.
        Some((end, _)) => {
            let cut = line[..end]
                .rsplit_once(' ')
                .map_or(&line[..end], |(a, _)| a);
            format!("{}…", cut.trim_end_matches([',', '.']))
        }
        None => line,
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
            Some("Still from the example: the opening hours and the address.")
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
        assert_eq!(found.unwrap().samples.len(), 2);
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
            Some("Still from the example: 1 price and 1 text.")
        );
        // Of another starter than the text next to it.
        assert_eq!(
            message(&["$8", "Red, white or mixed"]).as_deref(),
            Some("Still from the example: 1 text.")
        );
        let section = ["$20", "Say what comes on top, for example delivery or tax."];
        assert!(message(&section).unwrap().contains("1 price"));
    }

    #[test]
    fn a_text_with_the_name_of_the_site_is_found_too() {
        let of = |name: &str| {
            let studio = crate::templates::load("north-studio").unwrap();
            let mut texts = studio.samples.into_iter().map(|s| s.text);
            let text = texts.find(|text| text.contains(SITE)).unwrap();
            text.replace(SITE, name)
        };
        let own = of("Casa Lume");
        let (found, _) = find([("a", own.as_str())].into_iter());
        let text = &found.unwrap().samples[0].text;
        assert!(text.starts_with("Casa Lume is a handful"), "{text}");
        assert_eq!(message(&[&format!("{} And more.", of("Casa Lume"))]), None);
    }

    /// A hairdresser who began with the flower shop is told about every sentence
    /// and every picture on every page, and about nothing on their own ones.
    #[test]
    fn everything_that_a_starter_says_about_itself_is_found() {
        fn walk(node: &TemplateNode, see: &mut impl FnMut(&TemplateNode)) {
            see(node);
            node.children.iter().for_each(|child| walk(child, see));
        }
        for starter in crate::templates::list().unwrap() {
            let picture = |name: &str| {
                let spec = starter
                    .pictures
                    .iter()
                    .find(|p| name == format!("picture:{}", p.name));
                Picture::load(spec.unwrap()).unwrap().src
            };
            for page in &starter.pages {
                let mut texts: Vec<(String, String)> = Vec::new();
                let mut expected: Vec<String> = Vec::new();
                walk(&page.tree, &mut |node| {
                    if let Some(src) = node.props.get("src").and_then(Value::as_str) {
                        texts.push((node.id.clone(), picture(src)));
                        expected.push(node.id.clone());
                    }
                    let Some(text) = &node.text else { return };
                    texts.push((node.id.clone(), text.replace(SITE, "Casa Lume")));
                    let fits = starter.fits.contains(text) || text == SITE;
                    let label = matches!(node.kind.as_str(), "button" | "link");
                    let mail = text.contains('@');
                    let fact = starter.samples.iter().any(|s| s.text == *text);
                    if !fits && !mail && (!label || fact) {
                        expected.push(node.id.clone());
                    }
                });
                let texts = texts.iter().map(|(id, text)| (&**id, &**text));
                let found: Vec<&str> = places(texts).iter().map(|(id, _)| *id).collect();
                assert_eq!(found, expected, "{} /{}", starter.id, page.slug);
            }
        }
        let own = ["We cut hair in Mill Lane", "Contact", "/media/abc.jpg"];
        assert_eq!(message(&own), None);
    }

    /// The words under a picture are about that picture, and wrong below another.
    #[test]
    fn a_picture_counts_once_and_its_words_until_they_are_changed() {
        let shop = crate::templates::load("local-business").unwrap();
        let spec = &shop.pictures[0];
        let src = Picture::load(spec).unwrap().src;
        let said = message(&[&src, &spec.alt]);
        assert_eq!(said.as_deref(), Some("Still from the example: 1 picture."));
        let said = message(&["/media/mine.jpg", &spec.alt]);
        assert_eq!(said.as_deref(), Some("Still from the example: 1 text."));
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
