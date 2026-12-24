//! Finding words and numbers in what visitors read.
//!
//! There is no index: whoever searches reads the stored drafts one by one.
//! [`Query::may_be_in`] looks at a stored document as it is and is made to be
//! fast. It can name a document that has nothing. It misses only what stands
//! inside a tag that somebody wrote out in a text without formatting.
//! [`Query::place`] then says for each of its texts whether and where.

use crate::content::address;
use memchr::memmem::Finder;
use std::ops::Range;
use unicode_normalization::char::{canonical_combining_class, compose, decompose_canonical};

/// The shortest text that is searched for, in letters.
pub const MIN: usize = 2;
/// The longest, in bytes.
pub const MAX: usize = 200;
/// A number with fewer digits is compared like a word.
const MIN_DIGITS: usize = 5;
/// Digits that stay the same however the country and area are written.
const LOCAL_DIGITS: usize = 7;
/// Signs and spaces that may stand between two digits of one number.
const MAX_GAP: usize = 3;
/// How much is shown on each side of what was found, in letters.
const AROUND: usize = 48;

pub struct Query {
    /// Every one has to be in the text. For a number the text as it was typed.
    words: Vec<Finder<'static>>,
    phrase: String,
    digits: Option<Vec<u8>>,
    /// The query has a sign of HTML in it, which is taken out of documents.
    has_sign: bool,
}

/// How good a match is. The best come first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rank {
    Title,
    Heading,
    /// The words as they were typed.
    Text,
    /// All the words, but not next to each other.
    Apart,
    /// Only the last digits of a long number.
    LastDigits,
}

/// Words that were found, with those around them, as a visitor reads them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub rank: Rank,
    pub before: String,
    pub found: String,
    pub after: String,
}

/// One text of a document.
#[derive(Debug, Clone, Copy)]
pub struct Text<'a> {
    pub text: &'a str,
    /// It is written in HTML.
    pub rich: bool,
    /// What it is when its words are found.
    pub rank: Rank,
}

impl Query {
    /// `None` when there is too little to search for.
    #[must_use]
    pub fn read(typed: &str) -> Option<Self> {
        let typed = typed.trim();
        if typed.len() > MAX {
            return None;
        }
        let mut folded = Folded::default();
        typed.chars().for_each(|c| folded.push(c));
        let phrase = String::from_utf8(folded.bytes).ok()?.trim().to_owned();
        if phrase.chars().count() < MIN {
            return None;
        }
        let digits: Vec<u8> = phrase.bytes().filter(u8::is_ascii_digit).collect();
        let is_number = digits.len() >= MIN_DIGITS
            && phrase
                .bytes()
                .all(|b| b.is_ascii() && !b.is_ascii_alphabetic());
        Some(Self {
            words: (phrase.split(' '))
                .map(|word| Finder::new(word.as_bytes()).into_owned())
                .collect(),
            has_sign: phrase.contains(['<', '>', '&', ';', '"', '\\']),
            digits: is_number.then_some(digits),
            phrase,
        })
    }

    /// The last digits, when there are more than a local number has.
    fn last_digits(&self) -> Option<&[u8]> {
        let digits = self.digits.as_ref().filter(|digits| digits.len() > 9)?;
        Some(&digits[digits.len() - LOCAL_DIGITS..])
    }

    /// Whether a document can hold this. `json` is the document as it is stored
    /// and `room` is reused from one to the next.
    #[must_use]
    pub fn may_be_in(&self, json: &str, room: &mut Room) -> bool {
        if self.has_sign {
            return true;
        }
        fold_json(json, room);
        [&room.text, &room.aside]
            .iter()
            .any(|text| match &self.digits {
                // The fewer digits are in every longer number too.
                Some(all) => find_digits(text, self.last_digits().unwrap_or(all)).is_some(),
                None => false,
            })
            || (self.digits.is_none()
                && self.words.iter().all(|word| {
                    word.find(&room.text).is_some() || word.find(&room.aside).is_some()
                }))
    }

    /// Where this is in one text.
    #[must_use]
    pub fn place(&self, of: Text<'_>) -> Option<Place> {
        let read = match of.rich {
            true => read_html(of.text),
            false => Read::plain(of.text),
        };
        let here = self.within(&read, of.rank);
        let aside = read.aside.iter().filter_map(|text| {
            let mut place = self.within(&Read::plain(text), of.rank)?;
            place.rank = place.rank.max(Rank::Text);
            Some(place)
        });
        here.into_iter().chain(aside).min_by_key(|place| place.rank)
    }

    fn within(&self, read: &Read, rank: Rank) -> Option<Place> {
        let folded = Folded::of(&read.text);
        let (at, found) = match &self.digits {
            Some(all) => find_digits(&folded.bytes, all)
                .map(|at| (at, rank))
                .or_else(|| {
                    let at = find_digits(&folded.bytes, self.last_digits()?)?;
                    Some((at, Rank::LastDigits))
                })?,
            None => self.words_in(&folded.bytes, rank)?,
        };
        let at = folded.original(&read.text, at);
        let in_heading = read
            .headings
            .iter()
            .any(|heading| heading.contains(&at.start));
        let found = match found {
            Rank::Text if in_heading => Rank::Heading,
            found => found,
        };
        Some(Place::around(&read.text, at, found))
    }

    fn words_in(&self, text: &[u8], rank: Rank) -> Option<(Range<usize>, Rank)> {
        let phrase = self.phrase.as_bytes();
        if let Some(at) = memchr::memmem::find(text, phrase) {
            return Some((at..at + phrase.len(), rank));
        }
        let mut first = None;
        for word in &self.words {
            let at = word.find(text)?;
            first.get_or_insert(at..at + word.needle().len());
        }
        let apart = if rank < Rank::Text { rank } else { Rank::Apart };
        first.map(|at| (at, apart))
    }
}

impl Place {
    fn around(text: &str, at: Range<usize>, rank: Rank) -> Self {
        let (head, tail) = (&text[..at.start], &text[at.end..]);
        let from = head.char_indices().rev().take(AROUND).last();
        let mut before = from.map_or("", |(from, _)| &head[from..]);
        // Not in the middle of a word, unless there is no other place.
        if before.len() < head.len() {
            before = before.split_once(' ').map_or(before, |(_, rest)| rest);
        }
        let to = tail
            .char_indices()
            .nth(AROUND)
            .map_or(tail.len(), |(to, _)| to);
        let mut after = &tail[..to];
        if after.len() < tail.len() {
            after = after.rsplit_once(' ').map_or(after, |(rest, _)| rest);
        }
        let more = |cut: bool| if cut { "…" } else { "" };
        Self {
            rank,
            before: format!("{}{before}", more(before.len() < head.len())),
            found: text[at].to_owned(),
            after: format!("{after}{}", more(after.len() < tail.len())),
        }
    }
}

/// Look for a number whatever stands between its digits.
fn find_digits(text: &[u8], digits: &[u8]) -> Option<Range<usize>> {
    let (first, rest) = digits.split_first()?;
    memchr::memchr_iter(*first, text).find_map(|start| {
        let mut at = start + 1;
        for digit in rest {
            let gap = text[at..]
                .iter()
                .take(MAX_GAP + 1)
                .take_while(|b| b.is_ascii() && !b.is_ascii_alphanumeric())
                .count();
            at += gap;
            if gap > MAX_GAP || text.get(at) != Some(digit) {
                return None;
            }
            at += 1;
        }
        Some(start..at)
    })
}

/// A text without capitals and accents, and with one kind of space, dash and
/// quote.
#[derive(Default)]
struct Folded {
    bytes: Vec<u8>,
    /// For each byte where its letter starts in the text it was made of.
    from: Vec<u32>,
    at: u32,
    last: Option<char>,
}

impl Folded {
    fn of(text: &str) -> Self {
        let mut folded = Self {
            bytes: Vec::with_capacity(text.len()),
            from: Vec::with_capacity(text.len()),
            ..Self::default()
        };
        for (at, c) in text.char_indices() {
            folded.at = at as u32;
            folded.push(c);
        }
        folded
    }

    fn push(&mut self, c: char) {
        self.last = fold(c, self.last, &mut self.bytes);
        // A mark can also change the letter before it.
        self.from.resize(self.bytes.len(), self.at);
    }

    /// The letters of the text that these bytes were made of.
    fn original(&self, text: &str, at: Range<usize>) -> Range<usize> {
        let start = self.from[at.start] as usize;
        let end = self.from[at.end - 1] as usize;
        let mut rest = text[end..].char_indices().skip(1);
        // Marks belong to the letter that they follow.
        let end = rest
            .find(|(_, c)| !joins(*c))
            .map_or(text.len(), |(more, _)| end + more);
        start..end
    }
}

/// Whether this is a part of the letter before it.
fn joins(c: char) -> bool {
    canonical_combining_class(c) != 0 || matches!(c, '\u{1161}'..='\u{11ff}')
}

/// Write `c` as it is compared. `last` is the letter before it that a mark can
/// join. Returns the one for the next.
fn fold(c: char, last: Option<char>, out: &mut Vec<u8>) -> Option<char> {
    let mut put = |c: char| {
        out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
    };
    match c {
        ' '
        | '\t'
        | '\n'
        | '\r'
        | '\u{a0}'
        | '\u{1680}'
        | '\u{2000}'..='\u{200a}'
        | '\u{2028}'
        | '\u{2029}'
        | '\u{202f}'
        | '\u{205f}'
        | '\u{3000}' => {
            if out.last() != Some(&b' ') {
                out.push(b' ');
            }
            return None;
        }
        '\0'..='\x7f' => {
            out.push(c.to_ascii_lowercase() as u8);
            return None;
        }
        // Invisible: a soft hyphen, joiners and marks of direction.
        '\u{ad}'
        | '\u{200b}'..='\u{200f}'
        | '\u{202a}'..='\u{202e}'
        | '\u{2060}'..='\u{2069}'
        | '\u{feff}'
        | '\u{fe00}'..='\u{fe0f}' => return last,
        '\u{2010}'..='\u{2015}' | '\u{2212}' | '\u{30fb}' => put('-'),
        '\u{2018}'..='\u{201b}' => put('\''),
        '\u{201c}'..='\u{201f}' => put('"'),
        // The wide forms of Japanese and Chinese keyboards.
        '\u{ff01}'..='\u{ff5e}' => {
            let narrow = char::from_u32(c as u32 - 0xfee0).unwrap_or(c);
            put(narrow.to_ascii_lowercase());
        }
        '\u{300}'..='\u{36f}' => return last,
        '\u{c0}'..='\u{24f}' | '\u{1e00}'..='\u{1eff}' => match address::plain(c) {
            Some(plain) => out.extend(plain.bytes().map(|b| b.to_ascii_lowercase())),
            None => c.to_lowercase().for_each(put),
        },
        '\u{370}'..='\u{58f}' | '\u{1f00}'..='\u{1fff}' => {
            // й is a letter of its own, and nobody types и for it.
            let own = matches!(c, 'й' | 'Й' | 'ї' | 'Ї' | 'ў' | 'Ў');
            for c in c.to_lowercase() {
                if own {
                    put(c);
                    continue;
                }
                decompose_canonical(c, |c| {
                    if canonical_combining_class(c) == 0 {
                        put(if c == 'ς' { 'σ' } else { c });
                    }
                });
            }
        }
        // Names of files from a Mac have the marks of Japanese and the parts of
        // Korean letters on their own.
        '\u{3099}' | '\u{309a}' | '\u{1161}'..='\u{11ff}' => {
            if let Some((last, whole)) = last.and_then(|a| Some((a, compose(a, c)?))) {
                out.truncate(out.len().saturating_sub(last.len_utf8()));
                out.extend_from_slice(whole.encode_utf8(&mut [0; 4]).as_bytes());
                return Some(whole);
            }
            put(c);
        }
        '\u{3000}'..='\u{ffff}' | '\u{1100}'..='\u{1160}' => {
            put(c);
            return Some(c);
        }
        _ => c.to_lowercase().for_each(put),
    }
    None
}

/// Space for one document after the other.
#[derive(Default)]
pub struct Room {
    text: Vec<u8>,
    /// What visitors get although it is not between the tags: descriptions of
    /// pictures and the numbers behind links.
    aside: Vec<u8>,
}

/// What a byte of a stored document asks for: 0 for a closer look, and what it
/// is compared as otherwise.
const PLAIN: [u8; 256] = {
    let mut table = [0; 256];
    let mut b = 0;
    while b < 0x80 {
        table[b] = (b as u8).to_ascii_lowercase();
        b += 1;
    }
    table[b'<' as usize] = 0;
    table[b'&' as usize] = 0;
    table[b'\\' as usize] = 0;
    table
};

/// The text of a stored document: every string of it, without tags.
fn fold_json(json: &str, room: &mut Room) {
    let bytes = json.as_bytes();
    let Room { text, aside } = room;
    text.clear();
    aside.clear();
    let (mut at, mut last) = (0, None);
    while at < bytes.len() {
        let rest = &bytes[at..];
        let run = rest.iter().take_while(|b| PLAIN[**b as usize] != 0).count();
        if run > 0 {
            text.extend(rest[..run].iter().map(|b| PLAIN[*b as usize]));
            at += run;
            last = None;
            continue;
        }
        match rest[0] {
            b'<' => match tag(&json[at..], true) {
                Some(tag) => {
                    if tag.is_block {
                        text.push(b' ');
                    }
                    let mut keep = |raw: &str| {
                        let mut last = None;
                        for c in unescaped(raw) {
                            last = fold(c, last, aside);
                        }
                        aside.push(b'"');
                    };
                    tag.asides(&mut keep);
                    // Without formatting these are words like all others.
                    if !tag.is_known {
                        keep(tag.whole);
                    }
                    at += tag.whole.len();
                }
                None => {
                    text.push(b'<');
                    at += 1;
                }
            },
            b'&' => {
                let (c, len) = entity(&json[at..]).unwrap_or(('&', 1));
                last = fold(c, last, text);
                if len > 1 {
                    aside.extend_from_slice(&rest[1..len]);
                }
                at += len;
            }
            b'\\' => {
                let (c, len) = escape(&json[at..]);
                last = fold(c, last, text);
                at += len;
            }
            _ => {
                let c = json[at..].chars().next().unwrap_or(' ');
                last = fold(c, last, text);
                at += c.len_utf8();
            }
        }
    }
}

/// The letter that starts with a backslash in JSON, and its length there.
fn escape(json: &str) -> (char, usize) {
    let unit = |at: usize| u16::from_str_radix(json.get(at..at + 4)?, 16).ok();
    match json.as_bytes().get(1) {
        Some(b'n' | b'r' | b't' | b'f' | b'b') => (' ', 2),
        Some(b'u') => match unit(2) {
            Some(high @ 0xd800..=0xdbff) if json[6..].starts_with("\\u") => {
                let pair = [high, unit(8).unwrap_or(0)];
                let c = char::decode_utf16(pair).next().and_then(Result::ok);
                (c.unwrap_or(' '), 12)
            }
            Some(unit) => (char::from_u32(unit.into()).unwrap_or(' '), 6),
            None => (' ', 2),
        },
        Some(b) if b.is_ascii() => (*b as char, 2),
        _ => (' ', 1),
    }
}

/// The letters of a part of a JSON string, or of a text without backslashes.
fn unescaped(raw: &str) -> impl Iterator<Item = char> + '_ {
    let mut at = 0;
    std::iter::from_fn(move || {
        let rest = &raw[at..];
        let (c, len) = match rest.as_bytes().first()? {
            b'\\' => escape(rest),
            b'&' => entity(rest).unwrap_or(('&', 1)),
            _ => rest.chars().next().map(|c| (c, c.len_utf8()))?,
        };
        at += len;
        Some(c)
    })
}

/// The letter that an entity at the start of `html` stands for, and its length.
fn entity(html: &str) -> Option<(char, usize)> {
    let end = html.bytes().take(10).position(|b| b == b';')?;
    let name = &html[1..end];
    let c = match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        _ => {
            let number = name.strip_prefix('#')?;
            let code = match number.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => number.parse().ok()?,
            };
            char::from_u32(code)?
        }
    };
    Some((c, end + 1))
}

struct Tag<'a> {
    whole: &'a str,
    name: &'a str,
    is_known: bool,
    /// Words on its two sides are not one word.
    is_block: bool,
}

/// The tag at the start of `html`. In JSON it also ends with its string.
fn tag(html: &str, is_json: bool) -> Option<Tag<'_>> {
    let rest = &html[1..];
    let inner = rest.strip_prefix('/').unwrap_or(rest);
    let len = inner
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric())
        .count();
    if !inner.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return None;
    }
    // A sign in a value does not end the tag.
    let mut quote = None;
    let mut bytes = html.bytes().enumerate();
    let end = loop {
        let (at, mut b) = bytes.next()?;
        if is_json && b == b'"' {
            return None;
        }
        if is_json && b == b'\\' {
            b = bytes.next()?.1;
        }
        match quote {
            None if b == b'>' => break at,
            None if matches!(b, b'"' | b'\'') => quote = Some(b),
            Some(open) if b == open => quote = None,
            _ => {}
        }
    };
    let name = &inner[..len];
    let is = |names: &[&str]| names.iter().any(|known| known.eq_ignore_ascii_case(name));
    let is_inline = is(&[
        "a", "strong", "em", "b", "i", "u", "s", "mark", "sub", "sup", "code", "span", "small",
    ]);
    let is_known = is_inline
        || is(&[
            "p",
            "li",
            "ul",
            "ol",
            "h1",
            "h2",
            "h3",
            "h4",
            "h5",
            "h6",
            "br",
            "img",
            "figure",
            "figcaption",
            "blockquote",
            "table",
            "thead",
            "tbody",
            "tr",
            "td",
            "th",
            "hr",
            "pre",
            "div",
            "video",
            "audio",
        ]);
    Some(Tag {
        whole: &html[..=end],
        name,
        is_known,
        is_block: !is_inline,
    })
}

impl Tag<'_> {
    /// Hand over the values that visitors get. In a stored document they still
    /// have the backslashes of JSON.
    fn asides(&self, mut found: impl FnMut(&str)) {
        if !self.whole.contains('=') {
            return;
        }
        for name in ["alt=", "aria-label=", "href="] {
            let Some(at) = memchr::memmem::find(self.whole.as_bytes(), name.as_bytes()) else {
                continue;
            };
            let value = &self.whole[at + name.len()..];
            let value = value.strip_prefix('\\').unwrap_or(value);
            let Some(quote) = value.chars().next().filter(|c| matches!(c, '"' | '\'')) else {
                continue;
            };
            let value = value[1..].split(quote).next().unwrap_or_default();
            let value = value.strip_suffix('\\').unwrap_or(value);
            if name != "href=" || is_contact(value) {
                found(value);
            }
        }
    }
}

/// Whether a link leads to a number or a mailbox, which people look for, and
/// not to a page.
#[must_use]
pub fn is_contact(href: &str) -> bool {
    let start = href.trim_start().get(..7).unwrap_or(href);
    let start = start.to_ascii_lowercase();
    ["tel:", "sms:", "mailto:"]
        .iter()
        .any(|kind| start.starts_with(kind))
        || href.contains("wa.me/")
}

/// A text as a visitor reads it.
#[derive(Default)]
struct Read {
    text: String,
    headings: Vec<Range<usize>>,
    aside: Vec<String>,
}

impl Read {
    fn plain(text: &str) -> Self {
        let mut read = Self::default();
        text.chars().for_each(|c| read.push(c));
        read
    }

    fn push(&mut self, c: char) {
        let c = if c.is_whitespace() { ' ' } else { c };
        if c != ' ' || !(self.text.is_empty() || self.text.ends_with(' ')) {
            self.text.push(c);
        }
    }
}

fn read_html(html: &str) -> Read {
    let mut read = Read::default();
    let (mut at, mut heading) = (0, None);
    while let Some(c) = html[at..].chars().next() {
        let rest = &html[at..];
        let (c, len) = match c {
            '<' => match tag(rest, false) {
                Some(tag) => {
                    if tag.is_block {
                        read.push(' ');
                    }
                    let name = tag.name.as_bytes();
                    if matches!(name, [b'h' | b'H', b'1'..=b'6']) {
                        match (heading.take(), tag.whole.starts_with("</")) {
                            (Some(start), true) => read.headings.push(start..read.text.len()),
                            _ => heading = Some(read.text.len()),
                        }
                    }
                    tag.asides(|value| read.aside.push(unescaped(value).collect()));
                    at += tag.whole.len();
                    continue;
                }
                None => ('<', 1),
            },
            '&' => entity(rest).unwrap_or(('&', 1)),
            c => (c, c.len_utf8()),
        };
        read.push(c);
        at += len;
    }
    read
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Look for it in a rich text and in the document that holds it.
    fn find(query: &str, html: &str) -> Option<Place> {
        let query = Query::read(query).unwrap();
        let text = Text {
            text: html,
            rich: true,
            rank: Rank::Text,
        };
        let place = query.place(text);
        let stored = json!({"id": "x", "body": html, "z": [1]}).to_string();
        let may = query.may_be_in(&stored, &mut Room::default());
        assert!(may || place.is_none(), "missed in {stored}");
        place
    }

    #[track_caller]
    fn finds(query: &str, html: &str, found: &str) {
        let place = find(query, html).unwrap_or_else(|| panic!("{query} in {html}"));
        assert_eq!(place.found, found);
    }

    #[test]
    fn capitals_accents_and_signs_make_no_difference() {
        for (query, text, found) in [
            ("creme brulee", "<p>Our Crème Brûlée.</p>", "Crème Brûlée"),
            ("CRÈME", "creme", "creme"),
            ("creme", "Cre\u{300}me fraîche", "Cre\u{300}me"),
            ("strasse", "Die Straße", "Straße"),
            ("smørrebrød", "Smorrebrod", "Smorrebrod"),
            ("lodz", "Łódź", "Łódź"),
            ("αθηνα", "Στην Αθήνα", "Αθήνα"),
            ("ΟΔΟΣ", "οδός", "οδός"),
            ("москва", "МОСКВА", "МОСКВА"),
            ("don't", "We don’t", "don’t"),
            ("9-5", "Open 9–5", "9–5"),
            ("fish & chips", "Fish&nbsp;&amp; chips", "Fish\u{a0}& chips"),
            ("day", "On Mondays", "day"),
            ("hello", "<b>H</b>ello", "Hello"),
            ("coop", "co\u{ad}op", "co\u{ad}op"),
            ("営業時間", "本日の営業時間は九時から", "営業時間"),
            ("がっこう", "か\u{3099}っこう", "か\u{3099}っこう"),
            (
                "한글",
                "\u{1112}\u{1161}\u{11ab}\u{1100}\u{1173}\u{11af}",
                "\u{1112}\u{1161}\u{11ab}\u{1100}\u{1173}\u{11af}",
            ),
        ] {
            let found = found.replace('\u{a0}', " ");
            finds(query, text, &found);
        }
        assert_eq!(find("onetwo", "<p>one</p><p>two</p>"), None);
        assert_eq!(find("かっこう", "がっこう"), None, "another word");
        assert_eq!(find("strong", "<strong>Hi</strong>"), None);
        assert_eq!(
            find("example", "<a href=\"https://example.com\">Us</a>"),
            None
        );
    }

    #[test]
    fn a_number_is_found_however_it_is_written() {
        let spellings = [
            "Call 5550100 now",
            "(555) 0100",
            "555-01-00",
            "555 – 0100",
            "<b>555</b> 0100",
            "５５５−０１００",
            "<a href=\"tel:5550100\">Call us</a>",
            "<a href=\"tel:+1-212-555-0100\">Call us</a>",
            "+1 (212) 555.0100",
        ];
        for query in ["5550100", "555 0100", "(555) 0100", "555-0100"] {
            for text in spellings {
                assert!(find(query, text).is_some(), "{query} in {text}");
            }
        }
        for text in [
            "555 and 0100",
            "555 --- - 0100",
            "55501",
            "<td>555</td><td>0101</td>",
        ] {
            assert_eq!(find("5550100", text), None, "{text}");
        }
        // With the country in front it is another way to write the same.
        let long = "+1 212 555 0100";
        for text in ["+1 (212) 555.0100", "tel 12125550100"] {
            assert_eq!(find(long, text).unwrap().rank, Rank::Text, "{text}");
        }
        assert_eq!(find(long, "555 0100").unwrap().rank, Rank::LastDigits);
        assert_eq!(
            find("212 5550100", "555 0100").unwrap().rank,
            Rank::LastDigits
        );
        assert_eq!(find("12 5550100", "555 0100"), None);
        // Four digits are a year or a price.
        assert_eq!(find("2024", "20-24"), None);
        finds("2024", "Since 2024", "2024");
    }

    #[test]
    fn what_was_found_stands_between_the_words_around_it() {
        let text = "<h2>Opening hours</h2><p>We are open from nine to five on every day of the \
                    week, and on Sunday you can call us for bread, until there is none left at \
                    all.</p><p>Bye</p>";
        let place = find("call us", text).unwrap();
        assert_eq!(
            place.before,
            "…every day of the week, and on Sunday you can "
        );
        assert_eq!((place.found.as_str(), place.rank), ("call us", Rank::Text));
        assert_eq!(place.after, " for bread, until there is none left at all.…");
        let place = find("hours", text).unwrap();
        assert_eq!(
            (place.before.as_str(), place.rank),
            ("Opening ", Rank::Heading)
        );
        let place = find("bread sunday", text).unwrap();
        assert_eq!((place.found.as_str(), place.rank), ("bread", Rank::Apart));
        assert_eq!(find("bread monday", text), None);
        // A language without spaces has no better place to cut.
        let text = "あ".repeat(100) + "営業" + &"い".repeat(100);
        let place = find("営業", &text).unwrap();
        assert_eq!(place.before.chars().count(), AROUND + 1);
        assert_eq!(place.after.chars().count(), AROUND + 1);
    }

    #[test]
    fn descriptions_of_pictures_are_read_too() {
        let html = "<figure><img src=\"/media/a.png\" alt=\"Our &quot;old&quot; shop\"></figure>";
        finds("old\" shop", html, "old\" shop");
        assert_eq!(find("media", html), None);
        finds(
            "info@example",
            "<a href='mailto:info@example.com'>Us</a>",
            "info@example",
        );
    }

    #[test]
    fn too_little_is_no_search() {
        for typed in ["", " ", "a", " é ", "\u{301}\u{301}"] {
            assert!(Query::read(typed).is_none(), "{typed:?}");
        }
        assert!(Query::read(&"a".repeat(MAX + 1)).is_none());
        assert!(Query::read("水曜").is_some());
    }

    /// Whatever stands in a text, plain or not, the quick look sees at least as
    /// much as the close one, and neither panics.
    #[test]
    fn the_quick_look_misses_nothing() {
        let bits = [
            "a",
            "b",
            "é",
            "5",
            "0",
            " ",
            "-",
            "<",
            ">",
            "&",
            ";",
            "\"",
            "'",
            "\\",
            "\n",
            "<b>",
            "</b>",
            "<p>",
            "<x y=\"",
            "alt=\"",
            "&amp;",
            "&#53;",
            "&nbsp;",
            "か",
            "\u{3099}",
            "\u{301}",
            "５",
            "tel:",
            "<a href=\"tel:55",
            "=",
            "/",
            "😀",
        ];
        let mut seed = 7u64;
        let mut roll = |sides: usize| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) as usize % sides
        };
        let mut room = Room::default();
        let mut hits = 0;
        for _ in 0..60_000 {
            let mut text = |max: usize| -> String {
                let len = 1 + roll(max);
                (0..len).map(|_| bits[roll(bits.len())]).collect()
            };
            let (typed, text) = (text(4), text(14));
            let Some(query) = Query::read(&typed) else {
                continue;
            };
            let stored = json!({ "t": text }).to_string();
            let may = query.may_be_in(&stored, &mut room);
            let has_tag = ["<a", "<b", "<p", "</a", "</b", "</p"]
                .iter()
                .any(|tag| text.contains(tag));
            for rich in [true, false] {
                if has_tag && !rich {
                    continue;
                }
                let rank = Rank::Text;
                let text = text.as_str();
                let place = query.place(Text { text, rich, rank });
                assert!(
                    may || place.is_none(),
                    "{typed:?} in {text:?}, rich: {rich}"
                );
                hits += usize::from(place.is_some());
            }
        }
        assert!(hits > 1000, "{hits}");
    }
}
