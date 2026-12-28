//! What a search box on a published page looks in: every word of every page, in
//! files of which a visitor loads only the few that a question needs.
//!
//! `search-index.json` names them. The pages are dealt out to rooms of some
//! hundred, by their address, so that a change makes the files of one room again
//! and not those of a large site. Each room has
//!
//! - files of words, in the order of the alphabet. A line is a word and the
//!   pages that have it: `bread 0,2!,1f`. Each number is the distance from the
//!   one before in base 36, and `!` says that the title has the word.
//! - files of pages, with what a result shows.
//!
//! Every name but the first has a hash of the content in it, so an old list and
//! a new file never come together. `gesso_core::terms` says what a word is.

use crate::model::{PageMeta, RenderNode};
use crate::paths::url_path;
use gesso_core::terms::terms;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt::Write;

/// The list, in the folder of its language.
pub const LOOKUP_FILE: &str = "search-index.json";
const FOLDER: &str = "media/gesso";
/// Most pages of one room, on average.
const ROOM: usize = 1500;
/// Pages in one file of results.
const PAGES: usize = 32;
/// The words of a small site are one file, and a word is found from its middle
/// too. A larger one is cut into files between [`PART`] and twice that.
const WHOLE: usize = 96 << 10;
const PART: usize = 12 << 10;
/// Characters of a page that a result shows.
pub(crate) const LINE: usize = 160;

/// The words of one page, each on a line of its own, with `!` when the title
/// has it.
#[must_use]
pub fn page_words(meta: &PageMeta, tree: &RenderNode) -> String {
    let mut words: BTreeMap<String, bool> = BTreeMap::new();
    let mut read = |text: &str, title: bool| {
        terms(text, &mut |word| match words.get_mut(word) {
            Some(known) => *known |= title,
            None => {
                words.insert(word.to_owned(), title);
            }
        });
    };
    read(&meta.title, true);
    read(meta.section.as_deref().unwrap_or_default(), false);
    read(meta.description.as_deref().unwrap_or_default(), false);
    crate::search::texts_of(tree, &mut |text| read(text, false));
    let mut out = String::new();
    for (word, title) in words {
        out.push_str(&word);
        out.push_str(if title { "!\n" } else { "\n" });
    }
    out
}

/// How many rooms a site with so many pages has. It doubles, so that this seldom
/// changes.
#[must_use]
pub fn rooms(pages: usize) -> usize {
    pages.div_ceil(ROOM).next_power_of_two()
}

/// The room of the page at `path`, of so many.
#[must_use]
pub fn room_of(path: &str, rooms: usize) -> usize {
    let hash = Sha256::digest(path.as_bytes());
    usize::from(u16::from_le_bytes([hash[0], hash[1]])) % rooms
}

/// The files of one room, as the list names them.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Room {
    pub pages: Vec<String>,
    /// Each with its first word.
    pub words: Vec<(String, String)>,
}

impl Room {
    /// Every file, from the root of the site.
    pub fn files(&self) -> impl Iterator<Item = String> + '_ {
        let words = self.words.iter().map(|(_, name)| words_file(name));
        words.chain(self.pages.iter().map(|name| pages_file(name)))
    }

    pub fn word_files(&self) -> impl Iterator<Item = String> + '_ {
        self.words.iter().map(|(_, name)| words_file(name))
    }
}

/// Whether the file at this path, from the root of the site, is one of a room.
#[must_use]
pub fn is_lookup(file: &str) -> bool {
    let name = file.strip_prefix(FOLDER).unwrap_or_default();
    name.starts_with("/words-") || name.starts_with("/pages-")
}

fn words_file(name: &str) -> String {
    format!("{FOLDER}/words-{name}.txt")
}

fn pages_file(name: &str) -> String {
    format!("{FOLDER}/pages-{name}.json")
}

/// The files of words that a room had, and the new number of each page in them.
/// None for a page that is gone or says something else now.
pub struct Before<'a> {
    pub files: &'a [String],
    pub to: &'a [Option<u32>],
}

/// Write the files of a room. `said` has the [`page_words`] of the pages, by
/// their number, that are not in the files from before. `None` when one of those
/// is not one of ours.
///
/// Both are in the order of the alphabet, so they are only laid side by side:
/// a room has some hundred thousand entries.
#[must_use]
pub fn room(
    pages: &[&PageMeta],
    before: &Before<'_>,
    said: &[(u32, String)],
) -> Option<(Room, Vec<(String, String)>)> {
    let mut new: Vec<(&str, u32)> = Vec::new();
    for (page, words) in said {
        new.extend(words.lines().map(|line| match line.strip_suffix('!') {
            Some(word) => (word, page * 2 + 1),
            None => (line, page * 2),
        }));
    }
    new.sort_unstable();
    let mut new = new.into_iter().peekable();
    let mut old = before.files.iter().flat_map(|file| file.lines()).peekable();
    let mut all = String::new();
    // Where each line begins.
    let mut lines: Vec<usize> = Vec::new();
    let mut here: Vec<u32> = Vec::new();
    loop {
        let known = old
            .peek()
            .map(|line| line.split(' ').next().unwrap_or_default());
        let word = match (known, new.peek().map(|(word, _)| *word)) {
            (Some(known), Some(word)) => known.min(word),
            (Some(word), None) | (None, Some(word)) => word,
            (None, None) => break,
        };
        here.clear();
        if known == Some(word) {
            let numbers = &old.next()?[word.len()..];
            let mut at = 0;
            for one in numbers.strip_prefix(' ')?.split(',') {
                let step = one.strip_suffix('!');
                at += usize::from_str_radix(step.unwrap_or(one), 36).ok()?;
                let page = before.to.get(at)?;
                here.extend(page.map(|page| page * 2 + u32::from(step.is_some())));
            }
        }
        while let Some((_, page)) = new.next_if(|(own, _)| *own == word) {
            here.push(page);
        }
        if here.is_empty() {
            continue;
        }
        here.sort_unstable();
        lines.push(all.len());
        all.push_str(word);
        let mut last = 0;
        for (nth, code) in here.iter().enumerate() {
            all.push(if nth == 0 { ' ' } else { ',' });
            base36(code / 2 - last, &mut all);
            last = code / 2;
            if code % 2 == 1 {
                all.push('!');
            }
        }
        all.push('\n');
    }

    let mut room = Room::default();
    let mut files = Vec::new();
    let mut put = |from: usize, to: usize| {
        let part = &all[from..to];
        let first = part.split(' ').next().unwrap_or_default();
        let name = hash_of(part);
        files.push((words_file(&name), part.to_owned()));
        room.words.push((first.to_owned(), name));
    };
    let mut from = 0;
    for (nth, at) in lines.iter().copied().enumerate().skip(1) {
        let end = lines.get(nth + 1).copied().unwrap_or(all.len());
        let word = all[at..].split(' ').next().unwrap_or_default();
        let goes_on = at - from < PART || (!cuts(word) && end - from <= 2 * PART);
        if all.len() > WHOLE && !goes_on {
            put(from, at);
            from = at;
        }
    }
    if from < all.len() {
        put(from, all.len());
    }
    for pages in pages.chunks(PAGES) {
        let rows: Vec<_> = pages.iter().map(|page| shown(page)).collect();
        let body = json!(rows).to_string();
        let name = hash_of(&body);
        files.push((pages_file(&name), body));
        room.pages.push(name);
    }
    Some((room, files))
}

/// Whether a file may begin with this word. The word alone decides, so that a new
/// one changes the file it is in and not the borders of all files after it.
fn cuts(word: &str) -> bool {
    let hash = word.bytes().fold(0x811c_9dc5_u32, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    });
    hash >> 25 == 0
}

/// What a result shows: address, title, section, and a line about the page.
fn shown(page: &PageMeta) -> serde_json::Value {
    let line = page.description.as_deref().or(page.line.as_deref());
    let section = page.section.as_deref().unwrap_or_default();
    json!([
        url_path(&page.slug),
        page.title,
        section,
        line.unwrap_or_default()
    ])
}

/// The list of all files.
#[must_use]
pub fn lookup_list(rooms: &[&Room]) -> String {
    json!({ "version": 1, "in": PAGES, "rooms": rooms }).to_string()
}

/// Short hash of a text.
pub(crate) fn hash_of(body: &str) -> String {
    Sha256::digest(body.as_bytes())[..8]
        .iter()
        .fold(String::new(), |mut name, byte| {
            let _ = write!(name, "{byte:02x}");
            name
        })
}

fn base36(mut n: u32, out: &mut String) {
    let mut digits = [0; 7];
    let mut at = digits.len();
    loop {
        at -= 1;
        digits[at] = b"0123456789abcdefghijklmnopqrstuvwxyz"[(n % 36) as usize];
        n /= 36;
        if n == 0 {
            break;
        }
    }
    out.extend(digits[at..].iter().map(|digit| char::from(*digit)));
}
