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

/// Words, and for each the numbers of its pages, with whether the title has it.
pub type Places = BTreeMap<String, Vec<(u32, bool)>>;

/// Add the page with this number and these [`page_words`].
pub fn add_words(places: &mut Places, page: u32, words: &str) {
    for line in words.lines() {
        let (word, title) = match line.strip_suffix('!') {
            Some(word) => (word, true),
            None => (line, false),
        };
        match places.get_mut(word) {
            Some(pages) => pages.push((page, title)),
            None => {
                places.insert(word.to_owned(), vec![(page, title)]);
            }
        }
    }
}

/// Read a file of words back. `to` has the new number of each page, or none for
/// one that is left out. `None` when the file is not one of ours.
#[must_use]
pub fn read_words(file: &str, to: &[Option<u32>], places: &mut Places) -> Option<()> {
    for line in file.lines() {
        let (word, pages) = line.split_once(' ')?;
        let mut at = 0;
        let mut here = Vec::new();
        for page in pages.split(',') {
            let (step, title) = match page.strip_suffix('!') {
                Some(step) => (step, true),
                None => (page, false),
            };
            at += usize::from_str_radix(step, 36).ok()?;
            here.extend(to.get(at)?.map(|page| (page, title)));
        }
        if !here.is_empty() {
            places.entry(word.to_owned()).or_default().extend(here);
        }
    }
    Some(())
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

fn words_file(name: &str) -> String {
    format!("{FOLDER}/words-{name}.txt")
}

fn pages_file(name: &str) -> String {
    format!("{FOLDER}/pages-{name}.json")
}

/// Write the files of a room.
#[must_use]
pub fn room(pages: &[&PageMeta], places: Places) -> (Room, Vec<(String, String)>) {
    let mut room = Room::default();
    let mut files = Vec::new();
    let mut lines: Vec<(String, usize)> = Vec::with_capacity(places.len());
    let mut all = String::new();
    for (word, mut pages) in places {
        pages.sort_unstable();
        let start = all.len();
        all.push_str(&word);
        let mut before = 0;
        for (nth, (page, title)) in pages.into_iter().enumerate() {
            all.push(if nth == 0 { ' ' } else { ',' });
            base36(page - before, &mut all);
            before = page;
            if title {
                all.push('!');
            }
        }
        all.push('\n');
        lines.push((word, all.len() - start));
    }
    let whole = all.len() <= WHOLE;
    let mut rest = all.as_str();
    let mut lines = lines.into_iter().peekable();
    while let Some((first, mut bytes)) = lines.next() {
        let goes_on = |bytes: usize, word: &str, more: usize| {
            whole || bytes < PART || (!cuts(word) && bytes + more <= 2 * PART)
        };
        while let Some((_, more)) = lines.next_if(|(word, more)| goes_on(bytes, word, *more)) {
            bytes += more;
        }
        let (part, after) = rest.split_at(bytes);
        rest = after;
        let name = hash_of(part);
        files.push((words_file(&name), part.to_owned()));
        room.words.push((first, name));
    }
    for pages in pages.chunks(PAGES) {
        let rows: Vec<_> = pages.iter().map(|page| shown(page)).collect();
        let body = json!(rows).to_string();
        let name = hash_of(&body);
        files.push((pages_file(&name), body));
        room.pages.push(name);
    }
    (room, files)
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
