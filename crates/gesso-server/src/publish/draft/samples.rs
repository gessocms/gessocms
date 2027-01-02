//! Texts and pictures that came with a starter or a ready-made section and are
//! still as they came: whoever puts them online speaks as somebody else. They
//! are found by comparing whole texts and the address of the file, so the pages
//! carry no mark, and sites that exist already are checked too.

use super::{Finding, Level};
use crate::samples as facts;
use crate::templates::{Picture, Template, TemplateNode};
use gesso_core::content::value::plain_text;
use gesso_core::content::{made_at, validate_id};
use gesso_core::languages::SPOKEN;
use gesso_core::sections::{self, Fact, Sample};
use regex::Regex;
use serde::Serialize;
use serde_json::Value;
use std::collections::hash_map::{DefaultHasher, Entry};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::LazyLock;

const SITE: &str = "{site}";

/// The title of an entry whose collection does not name another field.
pub(super) const TITLE: &str = "title";

/// People have short texts such as "€14" or "Free" of their own. These count
/// only next to another text of the same starter.
const SHORT: usize = 12;

/// Characters of a text in the list of what was found.
const SHOWN: usize = 200;

/// One bit for each starter and each ready-made section.
type Bits = u128;

struct Known {
    sample: Sample,
    /// Bits of the starters and sections that it comes with.
    from: Bits,
}

struct Book {
    known: Vec<Known>,
    /// Places in `known`. A text with the name of the site is not in here.
    by_text: HashMap<String, usize>,
    named: Vec<usize>,
    /// Hashes of the longer texts of each starter and section.
    around: HashMap<u64, Bits>,
    /// Address of a picture in the library → its place in `known`.
    pictures: HashMap<String, usize>,
    /// Places in `known` of the opening hours.
    hours: Vec<usize>,
    /// Telephone numbers, hours and addresses. Whoever writes a sentence around
    /// one has still not given the real one.
    facts: Vec<Sample>,
    /// Any of `facts`.
    any_fact: Option<Regex>,
    /// Id of a starter → its bit, and whether it is for one trade.
    starters: HashMap<String, (Bits, bool)>,
    /// The bits of the ready-made sections, which any site can have.
    sections: Bits,
    /// Short titles of the entries of each starter, such as the name of a person.
    titles: HashMap<String, Bits>,
}

/// The starter that somebody chose for their own trade. Its words and pictures
/// are suggestions for them. Every other example speaks about somebody else.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Trade {
    /// The bit of that starter. None for a starter that is for no trade.
    words: Bits,
    /// The bit of the starter that the site was made from, whichever it is.
    from: Bits,
    /// When the site was made, with everything that came with the starter.
    begun: Option<i64>,
    /// The hours of an example that are the site's own too, as places in
    /// `Book::hours`: many a shop is open from 9:00 to 18:00.
    own_hours: Bits,
}

/// What was made this close together came in one go.
const AT_ONCE: i64 = 10_000;

fn at_once(one: Option<i64>, other: Option<i64>) -> bool {
    matches!((one, other), (Some(one), Some(other)) if (one - other).abs() <= AT_ONCE)
}

/// How a text came to its place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Came {
    /// Nothing says it, as for the field of an entry.
    Somehow,
    /// In a block that somebody added in the editor, alone or in a ready-made
    /// section.
    ByHand,
    /// In a block that the server made at this moment.
    At(i64),
}

impl Came {
    fn to(place: &str) -> Self {
        match (made_at(place), validate_id(place)) {
            (Some(at), _) => Self::At(at),
            (None, Ok(())) => Self::ByHand,
            (None, Err(_)) => Self::Somehow,
        }
    }
}

impl Trade {
    /// `site` is its id.
    pub(crate) fn of(starter: Option<&str>, site: &str) -> Self {
        let found = starter.and_then(|id| BOOK.starters.get(id));
        found.map_or_else(Self::default, |(bit, trade)| Self {
            words: if *trade { *bit } else { 0 },
            from: *bit,
            begun: made_at(site),
            own_hours: 0,
        })
    }

    /// The same for somebody who gave these opening hours.
    pub(crate) fn open_at(mut self, hours: &str) -> Self {
        for (at, bit) in BOOK.hours.iter().zip((0..Bits::BITS).map(|n| 1 << n)) {
            if hours.contains(&BOOK.known[*at].sample.text) {
                self.own_hours |= bit;
            }
        }
        self
    }

    fn is_own(self, sample: &Sample) -> bool {
        let same = |(n, at): (usize, &usize)| {
            self.own_hours >> n & 1 == 1 && BOOK.known[*at].sample.text == sample.text
        };
        self.own_hours != 0
            && sample.what == Fact::Hours
            && BOOK
                .hours
                .iter()
                .enumerate()
                .take(Bits::BITS as usize)
                .any(same)
    }

    pub(crate) fn is_chosen(self) -> bool {
        self.words != 0
    }

    /// Whether the site was made from a starter that is known here.
    pub(crate) fn has_example(self) -> bool {
        self.from != 0
    }

    /// Whether a short text at `place` can have come with the examples in
    /// `from`. The trades share sentences, so the texts `around` it alone would
    /// name the price that somebody asks themselves when another trade has the
    /// same one. A price in a block that somebody added is their own, unless it
    /// came with a ready-made section.
    fn may_hold(self, from: Bits, place: &str, around: &[(Came, Bits)]) -> bool {
        let came = Came::to(place);
        let with = around.iter().filter(|(other, _)| match (came, *other) {
            (Came::At(one), Came::At(other)) => at_once(Some(one), Some(other)),
            (Came::Somehow, _) | (_, Came::Somehow) => true,
            (one, other) => one == other,
        });
        let near = with.fold(0, |all, (_, bits)| all | bits);
        let near = match self.from {
            0 => near,
            own => near & (own | BOOK.sections),
        };
        let words = match came {
            Came::Somehow => self.words,
            Came::At(at) if at_once(Some(at), self.begun) => self.words,
            _ => 0,
        };
        let near = match came {
            Came::ByHand => near & BOOK.sections,
            _ => near,
        };
        from & (near | words) != 0
    }

    /// Whether a page with this waits until somebody says that it is right as
    /// it is. A fact that is made up always does.
    fn holds(self, what: Fact, from: Bits) -> bool {
        !matches!(what, Fact::Text | Fact::Picture) || from & self.words == 0
    }
}

static BOOK: LazyLock<Book> = LazyLock::new(|| {
    let mut book = Book {
        known: Vec::new(),
        by_text: HashMap::new(),
        named: Vec::new(),
        around: HashMap::new(),
        pictures: HashMap::new(),
        hours: Vec::new(),
        facts: Vec::new(),
        any_fact: None,
        starters: HashMap::new(),
        sections: 0,
        titles: HashMap::new(),
    };
    let mut bit: Bits = 1;
    let langs = || [None].into_iter().chain(SPOKEN.map(Some));
    // A starter is the same one in every language, so they share its bit.
    for starter in langs().flat_map(|lang| crate::templates::list(lang).unwrap_or_default()) {
        let next = (bit, starter.trade);
        let bit = match book.starters.entry(starter.id.clone()) {
            Entry::Occupied(known) => known.get().0,
            Entry::Vacant(place) => {
                bit <<= 1;
                place.insert(next).0
            }
        };
        for collection in &starter.collections {
            let key = collection.title_field.as_deref().unwrap_or(TITLE);
            let titles = collection
                .items
                .iter()
                .filter_map(|i| i.data.get(key)?.as_str());
            for title in titles.filter(|title| !is_long(title)) {
                *book.titles.entry(title.to_owned()).or_default() |= bit;
            }
        }
        let one = |s: &&Sample| s.what.is_one() && s.what != Fact::Mail;
        for sample in starter.samples.iter().filter(one) {
            if !book.facts.contains(sample) {
                book.facts.push(sample.clone());
            }
        }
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
    }
    let all: Value = serde_json::from_str(sections::source()).unwrap_or_default();
    for (name, section) in sections::all() {
        for lang in langs() {
            let own = section.samples.iter().map(|sample| Sample {
                text: sections::say(lang, &sample.text).to_owned(),
                what: sample.what,
            });
            book.add(&own.collect::<Vec<_>>(), bit);
            let said = serde_json::to_value(section.texts_in(lang)).unwrap_or_default();
            book.surround(&said, bit);
        }
        book.surround(&all[name], bit);
        book.sections |= bit;
        bit <<= 1;
    }
    let hours = |at: &usize| book.known[*at].sample.what == Fact::Hours;
    book.hours = (0..book.known.len()).filter(hours).collect();
    // A long text comes before one that it contains.
    book.facts
        .sort_by_key(|sample| std::cmp::Reverse(sample.text.len()));
    book.any_fact = facts::any_of(&book.facts);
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
    fn add(&mut self, samples: &[Sample], bit: Bits) {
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
    fn read(&mut self, starter: &Template, bit: Bits) {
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
            if let Some(at) = self.pictures.get(&picture.src) {
                self.known[*at].from |= bit;
                continue;
            }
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

    fn hear(&mut self, text: &str, bit: Bits) {
        if is_long(text) && !text.contains(SITE) {
            *self.around.entry(mark(text)).or_default() |= bit;
        }
    }

    /// Every text below `value`.
    fn surround(&mut self, value: &Value, bit: Bits) {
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

/// The telephone numbers, hours and addresses that starters made up. Mail
/// addresses are found by themselves.
pub(crate) fn made_up_facts() -> &'static [Sample] {
    &BOOK.facts
}

/// One text or picture of an example, where it still stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Made<'a> {
    /// The id of a block or the key of a field.
    pub at: &'a str,
    pub sample: Sample,
    /// It keeps the page from going online by itself.
    pub holds: bool,
}

/// What is made up in the texts of one page or item, each with its place. A
/// text reads as it does there, with the name of the site, and a picture has
/// its description. A fact is also found inside a sentence or a link.
pub(crate) fn places<'a>(
    texts: impl Iterator<Item = (&'a str, &'a str)>,
    trade: Trade,
) -> Vec<Made<'a>> {
    let book = &*BOOK;
    let mut around: Vec<(Came, Bits)> = Vec::new();
    let mut facts: Vec<Made<'a>> = Vec::new();
    let mut found: Vec<(&str, &str, usize)> = Vec::new();
    for (place, text) in texts {
        if text.is_empty() {
            continue;
        }
        let whole = book.find(text);
        if let Some(at) = whole {
            found.push((place, text, at));
        }
        let is_one = whole.is_some_and(|at| book.known[at].sample.what.is_one());
        let known = match facts::may_have(book.any_fact.as_ref(), text) {
            true => facts::facts_in(&book.facts, text),
            false => Vec::new(),
        };
        for sample in known {
            let one = Made {
                at: place,
                sample,
                holds: true,
            };
            if !is_one && !trade.is_own(&one.sample) && !facts.contains(&one) {
                facts.push(one);
            }
        }
        if is_long(text) {
            let from = book.around.get(&mark(text));
            around.extend(from.map(|from| (Came::to(place), *from)));
        }
    }
    // Its description belongs to the picture. A price is short, and counts next
    // to other texts of its starter, or where the site was made from it.
    let pictures: Vec<(&str, &str)> = (found.iter())
        .map(|(place, _, at)| (*place, &book.known[*at].sample))
        .filter(|(_, sample)| sample.what == Fact::Picture)
        .map(|(place, sample)| (place, sample.text.as_str()))
        .collect();
    found.retain(|(place, _, at)| {
        let Known { sample, from } = &book.known[*at];
        let told = sample.what == Fact::Text && pictures.contains(&(*place, sample.text.as_str()));
        !told
            && !trade.is_own(sample)
            && (is_long(&sample.text) || trade.may_hold(*from, place, &around))
    });
    let of = |(place, text, at): (&'a str, &'a str, usize)| {
        let Known { sample, from } = &book.known[at];
        let what = sample.what;
        let text = match what {
            Fact::Claim | Fact::Text => shown(text, SHOWN),
            _ => sample.text.clone(),
        };
        Made {
            at: place,
            sample: Sample { text, what },
            holds: trade.holds(what, *from),
        }
    };
    let mut out: Vec<Made<'a>> = found.into_iter().map(of).collect();
    // The number under a link that says the same is one fact.
    facts.retain(|fact| !out.contains(fact));
    out.extend(facts);
    out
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

/// The title of an entry of the example, however short it is: a name that
/// somebody made up is short too. Elsewhere so few letters say nothing.
fn title<'a>((at, text): (&'a str, &'a str), trade: Trade) -> Option<Made<'a>> {
    let from = *BOOK.titles.get(text.trim())?;
    (from & trade.from != 0).then(|| Made {
        at,
        sample: Sample {
            text: text.trim().to_owned(),
            what: Fact::Text,
        },
        holds: trade.holds(Fact::Text, from),
    })
}

/// The same as a finding, with the places once each. `titled` is the title of
/// an entry.
pub(super) fn find<'a>(
    texts: impl Iterator<Item = (&'a str, &'a str)>,
    titled: Option<(&'a str, &'a str)>,
    trade: Trade,
) -> (Option<Finding>, Vec<String>) {
    let mut places: Vec<String> = Vec::new();
    let mut left: Vec<Left> = Vec::new();
    let mut held = false;
    let titled = titled.and_then(|titled| title(titled, trade));
    for Made { at, sample, holds } in titled.into_iter().chain(self::places(texts, trade)) {
        held |= holds;
        let at = (!at.is_empty()).then(|| at.to_owned());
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
    let left_over = counted(&left);
    let message = match held {
        true => format!("Still from the example: {left_over}."),
        false => format!("Still our suggestions: {left_over}."),
    };
    let mut finding = Finding::new(Level::Warn, "sample_fact", "Not yours yet", message);
    finding.samples = left;
    (Some(finding), places)
}

/// Hours of the example beside other ones on the same page. Whoever has typed
/// their own takes "the opening hours" of [`find`] for a mistake.
pub(super) fn two_hours(found: &Finding, texts: &[(&str, &str)]) -> Option<Finding> {
    let hours = || found.samples.iter().filter(|left| left.what == Fact::Hours);
    let example = hours().next()?;
    let (at, own) = texts.iter().find_map(|(at, text)| {
        let line = shown(text, SHOWN);
        let own = !hours().any(|left| line.contains(&left.text));
        let read = own && gesso_core::hours::read(&line).is_some();
        read.then_some((*at, line))
    })?;
    let Left { text: old, .. } = example;
    let message =
        format!("Two different opening hours on this page: “{own}”, and “{old}” from the example.");
    let finding = Finding::new(Level::Warn, "sample_hours", "Opening hours", message);
    let mut nodes: Vec<String> = example.at.iter().cloned().collect();
    nodes.push(at.to_owned());
    Some(finding.nodes(nodes))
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

/// What the starter wrote above or below every page, said once.
pub(super) fn around(left: &[facts::Left]) -> Option<Finding> {
    let text = shown(&left.first()?.sample.text, SHOWN);
    let message = format!("On every page it still says “{text}”, from the example.");
    let title = "On every page";
    Some(Finding::new(Level::Warn, "sample_frame", title, message))
}

/// The words of `text` in one line.
pub(crate) fn shown(text: &str, most: usize) -> String {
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

    const NONE: Trade = Trade {
        words: 0,
        from: 0,
        begun: None,
        own_hours: 0,
    };

    fn message(texts: &[&str]) -> Option<String> {
        find(texts.iter().map(|text| ("a", *text)), None, NONE)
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
        // Whoever writes a sentence around it has still not given the real one.
        let said = message(&["We are at 12 Garden Street", "tel:05550100"]);
        assert_eq!(
            said.as_deref(),
            Some("Still from the example: the phone number and the address.")
        );
        for own in ["14 Garden Street", "112 Garden Street", "", "Flowers"] {
            assert_eq!(message(&[own]), None, "{own}");
        }
        let (found, places) = find(
            [("a", "12 Garden Street"), ("b", "12 Garden Street")].into_iter(),
            None,
            NONE,
        );
        assert_eq!(places, ["a", "b"]);
        assert_eq!(found.unwrap().samples.len(), 2);
    }

    #[test]
    fn hours_of_the_example_beside_ones_own_are_a_contradiction() {
        let said = |texts: &[(&str, &str)]| {
            let found = find(texts.iter().copied(), None, NONE).0?;
            two_hours(&found, texts).map(|f| (f.message, f.nodes))
        };
        let own = ("own", "Monday to Friday, 8:00 to 17:00");
        let section = [
            own,
            ("day", "Monday to Friday"),
            ("time", "9:00 to 18:00"),
            ("note", "Say when you are closed for a holiday."),
        ];
        let (message, nodes) = said(&section).unwrap();
        assert_eq!(
            message,
            "Two different opening hours on this page: “Monday to Friday, 8:00 to 17:00”, \
             and “9:00 to 18:00” from the example."
        );
        assert_eq!(nodes, ["time", "own"]);
        assert_eq!(said(&section[1..]), None);
        assert_eq!(said(&[own]), None);

        // Who gave these hours as their own has nothing left of the example.
        let open = |hours: &str| find([section[2]].into_iter(), None, NONE.open_at(hours)).0;
        assert!(open("Monday to Friday, 9:00 to 18:00").is_none());
        assert!(open("Monday to Friday, 8:00 to 17:00").is_some());
        assert!(BOOK.hours.len() <= Bits::BITS as usize);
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
        let said = message(&section).unwrap();
        assert!(said.contains("1 price"), "{said}");
    }

    /// Each needs a bit of its own, or what it made up is forgotten.
    #[test]
    fn every_starter_and_section_has_its_own_bit() {
        let starters = BOOK.starters.values().map(|(bit, _)| *bit);
        let bits = starters.fold(BOOK.sections, |all, bit| all | bit);
        let count = BOOK.starters.len() + sections::all().len();
        assert_eq!(bits.count_ones() as usize, count);
    }

    /// The trades share sentences. A price that another one of them has is still
    /// the owner's own.
    #[test]
    fn a_price_of_another_trade_is_nobodys_sample() {
        let chosen = Trade::of(Some("local-business"), "");
        let all = (1 << BOOK.starters.len()) - 1;
        let shared = |text: &&str| {
            let near = BOOK.around.get(&mark(text)).copied().unwrap_or_default();
            near & all & !chosen.from != 0 && near & chosen.from != 0
        };
        let shop = crate::templates::load("local-business", None).unwrap();
        let sentence = (shop.samples.iter().map(|s| s.text.as_str()))
            .chain(BOOK.by_text.keys().map(String::as_str))
            .find(shared)
            .unwrap();
        let near = BOOK.around[&mark(sentence)];
        let of = |known: &&Known, own: bool| {
            let short = known.sample.what == Fact::Price && !is_long(&known.sample.text);
            short && known.from & near != 0 && (known.from & chosen.from != 0) == own
        };
        for (own, count) in [(false, 0), (true, 1)] {
            let price = BOOK.known.iter().find(|known| of(known, own)).unwrap();
            let texts = [("price", &*price.sample.text), ("b", sentence)];
            let found = places(texts.into_iter(), chosen);
            let found = found.iter().filter(|made| made.at == "price").count();
            assert_eq!(found, count, "{:?} next to {sentence}", price.sample);
        }
    }

    /// What people type into a block that they added is theirs, even next to the
    /// words of the starter and with one of its prices.
    #[test]
    fn a_price_in_a_block_that_somebody_added_is_their_own() {
        let chosen = Trade::of(Some("local-business"), "01MAPRRME2H2TQK6567NBK57QJ");
        let shop = crate::templates::load("local-business", None).unwrap();
        let price = shop.samples.iter().find(|s| s.what == Fact::Price);
        let price = &*price.unwrap().text;
        let words = "Red, white or mixed";
        let of = |place: &str, near: &str| {
            let found = places([(place, price), (near, words)].into_iter(), chosen);
            found.iter().any(|made| made.at == place)
        };
        let (came, with) = ("01MAPRRME57K0951D8S75T82Y9", "01MAPRRME58VEXJHDQPR3AFBNF");
        assert!(of(came, with), "both came with the starter");
        assert!(
            !of("7FVWF59JAC7FVWF59JAC7FVWF5", with),
            "added in the editor"
        );
        assert!(!of("01MAPS7RCK7FVWF59JAC7FVWF5", with), "added by an app");
        // Where all other words are the owner's, the price still came with it.
        let found = places([(came, price)].into_iter(), chosen);
        assert_eq!(found.len(), 1);

        // A ready-made section that somebody added has prices that nobody chose.
        let section = [
            ("7FVWF59JAC7FVWF59JAC7FVWF5", "$20"),
            (
                "670CT0BVDG7FVWF59JAC7FVWF5",
                "Say what comes on top, for example delivery or tax.",
            ),
        ];
        assert_eq!(places(section.into_iter(), chosen).len(), 2);
    }

    #[test]
    fn a_text_with_the_name_of_the_site_is_found_too() {
        let of = |name: &str| {
            let studio = crate::templates::load("north-studio", None).unwrap();
            let mut texts = studio.samples.into_iter().map(|s| s.text);
            let text = texts.find(|text| text.contains(SITE)).unwrap();
            text.replace(SITE, name)
        };
        let own = of("Casa Lume");
        let (found, _) = find([("a", own.as_str())].into_iter(), None, NONE);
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
        for starter in crate::templates::list(None).unwrap() {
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
                let found: Vec<&str> = places(texts, NONE).iter().map(|made| made.at).collect();
                assert_eq!(found, expected, "{} /{}", starter.id, page.slug);
            }
        }
        let own = ["We cut hair in Mill Lane", "Contact", "/media/abc.jpg"];
        assert_eq!(message(&own), None);
    }

    /// Only the words of the trade that somebody chose can stay, and never a
    /// price, a promise or a number to call.
    #[test]
    fn a_page_waits_for_facts_and_for_the_words_of_another_trade() {
        let holds = |starter: Option<&str>, text: &str| {
            let of = Trade::of(starter, "");
            let filler = "From a few light strands to a whole new tone. We talk about it first, and about how long it holds.";
            let texts = [("a", text), ("b", filler)].into_iter();
            let all = places(texts, of);
            all.iter().find(|made| made.at == "a").unwrap().holds
        };
        let flowers = "Flowers from the shop around the corner";
        assert!(!holds(Some("local-business"), flowers));
        for other in [
            None,
            Some("local-business-hair"),
            Some("local-business-other"),
            Some("blog"),
            Some("nothing"),
        ] {
            assert!(holds(other, flowers), "{other:?}");
        }
        for fact in ["€34", "0555 0100", "With washing and drying."] {
            assert!(holds(Some("local-business-hair"), fact), "{fact}");
        }
    }

    /// The name of a person is short, and nobody else's either.
    #[test]
    fn the_title_of_an_entry_counts_however_short_it_is() {
        let said = |name: &str, starter: Option<&str>| {
            let own = [("name", name), ("role", "Bakes the bread every morning")];
            let found = find(own.into_iter(), Some(own[0]), Trade::of(starter, ""));
            found.0.map(|found| found.samples[0].text.clone())
        };
        assert_eq!(said("Ida Holm", Some("blog")).as_deref(), Some("Ida Holm"));
        assert_eq!(said("Ida Holms", Some("blog")), None);
        // A site that began otherwise has its own people.
        for other in [None, Some("blank"), Some("local-business")] {
            assert_eq!(said("Ida Holm", other), None, "{other:?}");
        }
    }

    /// The words under a picture are about that picture, and wrong below another.
    #[test]
    fn a_picture_counts_once_and_its_words_until_they_are_changed() {
        let shop = crate::templates::load("local-business", None).unwrap();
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
        let of_starters = crate::templates::list(None).unwrap().into_iter();
        let samples = of_starters.flat_map(|t| t.samples);
        let of_sections = sections::all().values().flat_map(|s| s.samples.clone());
        for sample in samples.chain(of_sections) {
            let known = BOOK.find(&sample.text.replace(SITE, "Casa Lume"));
            assert_eq!(known.is_some(), sample.what != Fact::Mail, "{sample:?}");
        }
    }
}
