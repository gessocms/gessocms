//! Finding words and numbers in what visitors read.
//!
//! There is no index: whoever searches reads the stored drafts one by one. A
//! [`Room`] holds the words of one of them, taken out of the JSON as it is
//! stored, and [`Query::look`] says how good a match can be. Both are made to
//! be fast. They can name a document that has nothing, and miss only what
//! stands inside a tag that somebody wrote out in a text without formatting.
//! [`Query::best`] then finds the place to show.

use crate::content::address;
use memchr::memmem::Finder;
use serde::{Deserialize, Serialize};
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
    /// Every one has to be in the document.
    words: Vec<Finder<'static>>,
    /// The words cut at the signs of HTML, which documents spell differently.
    pieces: Vec<Finder<'static>>,
    phrase: Finder<'static>,
    digits: Option<Vec<u8>>,
}

/// How good a match is. The best come first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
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
        let finder = |word: &str| Finder::new(word.as_bytes()).into_owned();
        Some(Self {
            words: phrase.split(' ').map(finder).collect(),
            pieces: (phrase.split([' ', '<', '>', '&', ';', '"', '\\']))
                .filter(|piece| !piece.is_empty())
                .map(finder)
                .collect(),
            digits: is_number.then_some(digits),
            phrase: finder(&phrase),
        })
    }

    /// The last digits, when there are more than a local number has.
    fn last_digits(&self) -> Option<&[u8]> {
        let digits = self.digits.as_ref().filter(|digits| digits.len() > 9)?;
        Some(&digits[digits.len() - LOCAL_DIGITS..])
    }

    /// How good a match in this document can be. `None` when there is none.
    #[must_use]
    pub fn look(&self, room: &Room) -> Option<Rank> {
        let (text, aside) = (&room.text[..], &room.aside[..]);
        if let Some(all) = &self.digits {
            let has = |text: &[u8]| find_digits(text, all).is_some();
            return if has(text) || has(aside) {
                Some(room.rank(has))
            } else {
                let last = self.last_digits()?;
                let has = |text: &[u8]| find_digits(text, last).is_some();
                (has(text) || has(aside)).then_some(Rank::LastDigits)
            };
        }
        let has =
            |text: &[u8], words: &[Finder]| words.iter().all(|word| word.find(text).is_some());
        let anywhere = self
            .pieces
            .iter()
            .all(|word| word.find(text).is_some() || word.find(aside).is_some());
        if !anywhere {
            return None;
        }
        if has(&text[room.title.clone()], &self.pieces) {
            return Some(Rank::Title);
        }
        let phrase = |text: &[u8]| self.phrase.find(text).is_some();
        Some(match phrase(text) || phrase(aside) {
            true => room.rank(phrase),
            false => Rank::Apart,
        })
    }

    /// The best place among the texts of one document, and which of them has it.
    #[must_use]
    pub fn best<'a>(&self, texts: impl IntoIterator<Item = Text<'a>>) -> Option<(usize, Place)> {
        let mut best: Option<(usize, Place)> = None;
        // When no text has all the words, the one with most of them is shown.
        let mut seen = vec![false; self.words.len()];
        let mut most: Option<(usize, usize, Place)> = None;
        for (nr, of) in texts.into_iter().enumerate() {
            let mut read = match of.rich {
                true => read_html(of.text),
                false => Read::plain(of.text),
            };
            let aside = std::mem::take(&mut read.aside);
            let aside = (aside.iter()).map(|text| (Read::plain(text), of.rank.max(Rank::Text)));
            for (read, rank) in std::iter::once((read, of.rank)).chain(aside) {
                let folded = Folded::of(&read.text);
                if let Some(place) = self.place(&read, &folded, rank) {
                    if best.as_ref().is_none_or(|(_, best)| place.rank < best.rank) {
                        best = Some((nr, place));
                    }
                } else if best.is_none() && self.digits.is_none() {
                    let found: Vec<_> = self
                        .words
                        .iter()
                        .map(|word| Some((word.find(&folded.bytes)?, word.needle().len())))
                        .collect();
                    for (seen, found) in seen.iter_mut().zip(&found) {
                        *seen |= found.is_some();
                    }
                    let count = found.iter().flatten().count();
                    let more = most.as_ref().is_none_or(|(_, most, _)| count > *most);
                    if let Some((at, len)) = found.into_iter().flatten().next().filter(|_| more) {
                        let at = folded.original(&read.text, at..at + len);
                        most = Some((nr, count, Place::around(&read.text, at, Rank::Apart)));
                    }
                }
            }
        }
        best.or_else(|| {
            let (nr, _, place) = most?;
            seen.iter().all(|seen| *seen).then_some((nr, place))
        })
    }

    /// Where this is in one text.
    fn place(&self, read: &Read, folded: &Folded, rank: Rank) -> Option<Place> {
        let text = &folded.bytes;
        let in_heading = |at: &Range<usize>| {
            let at = folded.from[at.start] as usize;
            read.headings.iter().any(|heading| heading.contains(&at))
        };
        let (at, rank) = match &self.digits {
            Some(all) => find_digits(text, all).map(|at| (at, rank)).or_else(|| {
                let at = find_digits(text, self.last_digits()?)?;
                Some((at, Rank::LastDigits))
            })?,
            None => {
                let len = self.phrase.needle().len();
                let mut places = (self.phrase.find_iter(text)).map(|at| at..at + len);
                match places.next() {
                    Some(first) => {
                        let heading = Some(first.clone()).filter(in_heading);
                        let heading = heading.or_else(|| places.find(in_heading));
                        (heading.unwrap_or(first), rank)
                    }
                    None => {
                        let mut found = None;
                        for word in &self.words {
                            let at = word.find(text)?;
                            found.get_or_insert(at..at + word.needle().len());
                        }
                        let is_name = rank < Rank::Text;
                        (found?, if is_name { rank } else { Rank::Apart })
                    }
                }
            }
        };
        let rank = match rank {
            Rank::Text if in_heading(&at) => Rank::Heading,
            rank => rank,
        };
        let at = folded.original(&read.text, at);
        Some(Place::around(&read.text, at, rank))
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
        let after = after.trim_end();
        Self {
            rank,
            before: format!("{}{before}", more(before.len() < head.len())),
            found: text[at].to_owned(),
            after: format!("{after}{}", more(after.len() < tail.trim_end().len())),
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

/// The words of one document, as they are compared. It is used for one after
/// the other.
#[derive(Default)]
pub struct Room {
    text: Vec<u8>,
    /// What visitors get although it is not between the tags: descriptions of
    /// pictures and the numbers behind links.
    aside: Vec<u8>,
    title: Range<usize>,
    headings: Vec<Range<usize>>,
}

impl Room {
    pub fn clear(&mut self) {
        self.text.clear();
        self.aside.clear();
        self.headings.clear();
        self.title = 0..0;
    }

    /// A name that is not a part of the stored JSON.
    pub fn title(&mut self, title: &str) {
        let start = self.text.len();
        let mut last = None;
        for c in title.chars() {
            last = fold(c, last, &mut self.text);
        }
        self.title = start..self.text.len();
        self.text.push(b'"');
    }

    fn rank(&self, has: impl Fn(&[u8]) -> bool) -> Rank {
        if has(&self.text[self.title.clone()]) {
            Rank::Title
        } else if self.headings.iter().any(|at| has(&self.text[at.clone()])) {
            Rank::Heading
        } else {
            Rank::Text
        }
    }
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
    table[b'"' as usize] = 0;
    table
};

/// Take over the letters at the start that need no closer look. Returns how
/// many there are.
fn plain_run(rest: &[u8], text: &mut Vec<u8>) -> usize {
    const STEP: usize = 4;
    let start = text.len();
    let (steps, tail) = rest.as_chunks::<{ STEP * 8 }>();
    for step in steps {
        let mut folded = [0; STEP * 8];
        let mut closer = [0; STEP];
        let words = step.as_chunks().0.iter().zip(folded.as_chunks_mut().0);
        for ((word, folded), closer) in words.zip(&mut closer) {
            let word = u64::from_le_bytes(*word);
            *folded = lowercase(word).to_le_bytes();
            *closer = closer_look(word);
        }
        text.extend_from_slice(&folded);
        for (nr, marks) in closer.into_iter().enumerate() {
            if marks != 0 {
                let kept = nr * 8 + marks.trailing_zeros() as usize / 8;
                text.truncate(text.len() - folded.len() + kept);
                return text.len() - start;
            }
        }
    }
    let more = tail.iter().map(|b| PLAIN[*b as usize]);
    text.extend(more.take_while(|b| *b != 0));
    text.len() - start
}

/// `b` in each of eight bytes.
const fn eight(b: u8) -> u64 {
    u64::from_le_bytes([b; 8])
}

/// The highest bit of the first of these eight bytes that is 0 in [`PLAIN`],
/// and maybe of some after it. All eight are looked at in one number: that a
/// compiler finds this out by itself depends on how the program is built.
fn closer_look(word: u64) -> u64 {
    let is = |b: u8| {
        let same_is_0 = word ^ eight(b);
        same_is_0.wrapping_sub(eight(1)) & !same_is_0
    };
    (word | is(0) | is(b'<') | is(b'&') | is(b'\\') | is(b'"')) & eight(0x80)
}

/// Eight bytes with the letters of ASCII among them in lower case.
fn lowercase(word: u64) -> u64 {
    let low = word & eight(0x7f);
    let from_a = low + eight(0x80 - b'A');
    let after_z = low + eight(0x7f - b'Z');
    let is_upper = (from_a ^ after_z) & !word & eight(0x80);
    word | is_upper >> 2
}

impl Room {
    /// Every string of a document in JSON, without tags. The value of
    /// `title_key` is its title.
    pub fn json(&mut self, json: &str, title_key: Option<&str>) {
        let bytes = json.as_bytes();
        let Self {
            text,
            aside,
            title,
            headings,
        } = self;
        let (mut at, mut last) = (0, None);
        // Where the string starts that is being read, here and there.
        let mut string: Option<(usize, usize)> = None;
        let mut heading = None;
        let mut is_title = false;
        while at < bytes.len() {
            let rest = &bytes[at..];
            let run = plain_run(rest, text);
            if run > 0 {
                at += run;
                last = None;
                continue;
            }
            match rest[0] {
                b'"' => {
                    at += 1;
                    last = None;
                    heading = None;
                    match string.take() {
                        None => string = Some((at, text.len())),
                        // The name of a field is not a word.
                        Some((from, start)) if bytes.get(at) == Some(&b':') => {
                            text.truncate(start);
                            is_title = title_key == Some(&json[from..at - 1]);
                        }
                        Some((_, start)) => {
                            if std::mem::take(&mut is_title) {
                                *title = start..text.len();
                            }
                            text.push(b'"');
                        }
                    }
                }
                b'<' => match tag(&json[at..], true) {
                    Some(tag) => {
                        if tag.is_block {
                            text.push(b' ');
                        }
                        if tag.is_heading() {
                            match heading.take() {
                                Some(start) => headings.push(start..text.len()),
                                None => heading = Some(text.len()),
                            }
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
    // Most have no values.
    let name_ends = html.len() - inner.len() + len;
    let is_short = html.as_bytes().get(name_ends) == Some(&b'>');
    // A sign in a value does not end the tag.
    let mut quote = None;
    let mut bytes = html.bytes().enumerate();
    let end = loop {
        if is_short {
            break name_ends;
        }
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
    let known = known(name);
    Some(Tag {
        whole: &html[..=end],
        name,
        is_known: known.is_some(),
        is_block: known != Some(Known::Inline),
    })
}

#[derive(Clone, Copy, PartialEq)]
enum Known {
    Inline,
    Block,
}

/// Tags that rich text is made of.
fn known(name: &str) -> Option<Known> {
    let mut lower = [0; 10];
    let lower = lower.get_mut(..name.len())?;
    lower.copy_from_slice(name.as_bytes());
    lower.make_ascii_lowercase();
    Some(match &*lower {
        b"a" | b"strong" | b"em" | b"b" | b"i" | b"u" | b"s" | b"mark" | b"sub" | b"sup"
        | b"code" | b"span" | b"small" => Known::Inline,
        b"p" | b"li" | b"ul" | b"ol" | b"h1" | b"h2" | b"h3" | b"h4" | b"h5" | b"h6" | b"br"
        | b"img" | b"figure" | b"figcaption" | b"blockquote" | b"table" | b"thead" | b"tbody"
        | b"tr" | b"td" | b"th" | b"hr" | b"pre" | b"div" | b"video" | b"audio" | b"aside"
        | b"details" | b"summary" => Known::Block,
        _ => return None,
    })
}

impl Tag<'_> {
    fn is_heading(&self) -> bool {
        matches!(self.name.as_bytes(), [b'h' | b'H', b'1'..=b'6'])
    }

    /// Hand over the values that visitors get. In a stored document they still
    /// have the backslashes of JSON.
    fn asides(&self, mut found: impl FnMut(&str)) {
        if !self.whole.contains('=') {
            return;
        }
        let names: &[&str] = match self.name {
            "a" | "A" => &["href="],
            _ => &["alt=", "aria-label=", "href="],
        };
        for name in names {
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
            match *name {
                "href=" => contact(value).into_iter().for_each(&mut found),
                _ => found(value),
            }
        }
    }
}

/// The number or the mailbox that a link leads to, which people look for. The
/// address of a page is none.
#[must_use]
pub fn contact(href: &str) -> Option<&str> {
    let href = href.trim();
    let (kind, rest) = href.split_once(':')?;
    let is_contact = ["tel", "sms", "mailto"]
        .iter()
        .any(|known| kind.eq_ignore_ascii_case(known));
    match is_contact {
        true => Some(rest),
        false => href.contains("wa.me/").then_some(href),
    }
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
                    if tag.is_heading() {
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
        let place = query.best([text]).map(|(_, place)| place);
        let look = query.look(&room(&json!({"id": "x", "body": html, "z": [1]})));
        if let Some(place) = &place {
            let look = look.unwrap_or_else(|| panic!("missed in {html}"));
            assert!(look <= place.rank, "{look:?} for {place:?}");
        }
        place
    }

    fn room(doc: &serde_json::Value) -> Room {
        let mut room = Room::default();
        room.json(&doc.to_string(), Some("name"));
        room
    }

    #[track_caller]
    fn finds(query: &str, html: &str, found: &str) {
        let place = find(query, html).unwrap_or_else(|| panic!("{query} in {html}"));
        assert_eq!(place.found, found);
    }

    #[test]
    fn eight_letters_at_once_are_read_like_one_after_the_other() {
        for b in 0..=u8::MAX {
            for next in [b'a', b'Z', b'"', b'[', 0, 1, 0x7f, 0x80, 0xff] {
                for at in 0..8 {
                    let mut all = [next; 8];
                    all[at] = b;
                    let word = u64::from_le_bytes(all);
                    let lower = all.map(|b| b.to_ascii_lowercase());
                    assert_eq!(lowercase(word).to_le_bytes(), lower, "{all:?}");
                    let first = all.iter().position(|b| PLAIN[*b as usize] == 0);
                    let marks = closer_look(word);
                    let found = (marks != 0).then(|| marks.trailing_zeros() as usize / 8);
                    assert_eq!(found, first, "{all:?}");
                }
            }
        }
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
    fn a_title_comes_before_a_heading_and_a_heading_before_the_text() {
        let doc = json!({
            "name": "Bread & butter",
            "body": "<p>Bread, baked at home.</p><h2>Our bread</h2><p>Every Sunday</p>",
            "sunday": 1,
        });
        let texts = [("name", false, Rank::Title), ("body", true, Rank::Text)];
        let find = |query: &str| {
            let query = Query::read(query).unwrap();
            let texts = texts.map(|(key, rich, rank)| Text {
                text: doc[key].as_str().unwrap(),
                rich,
                rank,
            });
            let best = query.best(texts);
            let ranks = (
                query.look(&room(&doc)),
                best.as_ref().map(|(_, at)| at.rank),
            );
            (best.map(|(nr, at)| (nr, at.found)), ranks)
        };
        let same = |rank| (Some(rank), Some(rank));
        for (query, nr, found, rank) in [
            ("bread", 0, "Bread", Rank::Title),
            ("butter bread", 0, "butter", Rank::Title),
            ("our bread", 1, "Our bread", Rank::Heading),
            ("bread, baked", 1, "Bread, baked", Rank::Text),
            ("home sunday", 1, "home", Rank::Apart),
            // Half of it is in the title, and half in the text.
            ("butter sunday", 0, "butter", Rank::Apart),
        ] {
            assert_eq!(
                find(query),
                (Some((nr, found.into())), same(rank)),
                "{query}"
            );
        }
        assert_eq!(find("body"), (None, (None, None)), "a field is no word");
        assert_eq!(find("butter monday"), (None, (None, None)));
        let mut room = room(&json!({"a": "Bread"}));
        room.title("Our bread");
        assert_eq!(Query::read("bread").unwrap().look(&room), Some(Rank::Title));
        room.clear();
        assert_eq!(Query::read("bread").unwrap().look(&room), None);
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
            let look = query.look(&room(&json!({ "t": text })));
            let has_tag = ["<a", "<b", "<p", "</a", "</b", "</p"]
                .iter()
                .any(|tag| text.contains(tag));
            for rich in [true, false] {
                if has_tag && !rich {
                    continue;
                }
                let rank = Rank::Text;
                let text = text.as_str();
                let place = query.best([Text { text, rich, rank }]);
                assert!(
                    look.is_some() || place.is_none(),
                    "{typed:?} in {text:?}, rich: {rich}"
                );
                hits += usize::from(place.is_some());
            }
        }
        assert!(hits > 1000, "{hits}");
    }
}
