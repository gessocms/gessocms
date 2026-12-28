//! The words of a text as the search box of a published page looks for them.
//!
//! `editor/src/search.ts` reads what a visitor types in the same way, and both
//! are checked with `terms.cases.json`. A difference between the two means that a
//! word is on a page and is not found.

use unicode_normalization::char::is_combining_mark;
use unicode_normalization::UnicodeNormalization;

/// Letters of a word that count.
const LONGEST: usize = 32;

/// Written without spaces between the words: Chinese, Japanese, Thai, Lao,
/// Burmese and Khmer. Two letters at a time stand for the words.
fn unspaced(c: char) -> bool {
    matches!(c, '\u{e00}'..='\u{eff}' | '\u{1000}'..='\u{109f}' | '\u{1780}'..='\u{17ff}'
        | '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}'
        | '\u{20000}'..='\u{3ffff}')
}

/// The same text with every letter in one piece. Some computers keep `é` in file
/// names as an `e` and an accent.
#[must_use]
pub fn composed(text: &str) -> String {
    text.nfc().collect()
}

/// Hand every word of `text` to `found`, without capitals, accents and vowel
/// signs. The same word comes as often as it is there.
pub fn terms(text: &str, found: &mut dyn FnMut(&str)) {
    // A soft hyphen only says where a long word may break.
    let letters = text
        .nfkd()
        .filter(|c| !is_combining_mark(*c) && *c != '\u{ad}');
    let letters = letters.flat_map(char::to_lowercase);
    // The dot of a Turkish İ is a mark of its own once it is small.
    let letters = letters.filter(|c| !is_combining_mark(*c));
    // Many write "Strasse" for "Straße".
    let letters = letters.flat_map(|c| match c {
        'ß' => ['s', 's'].into_iter().take(2),
        c => [c, c].into_iter().take(1),
    });
    let mut word = String::new();
    let mut last = None;
    for c in letters.chain([' ']) {
        let c = if c == 'ς' { 'σ' } else { c };
        let own = unspaced(c) && c.is_alphanumeric();
        if !own {
            if let Some(last) = last.take() {
                found(char::encode_utf8(last, &mut [0; 4]));
            }
        }
        if own {
            end(&mut word, found);
            if let Some(last) = last.replace(c) {
                word.extend([last, c]);
                found(&word);
                word.clear();
            }
        } else if c.is_alphanumeric() {
            word.push(c);
        } else {
            end(&mut word, found);
        }
    }
}

fn end(word: &mut String, found: &mut dyn FnMut(&str)) {
    if let Some((at, _)) = word.char_indices().nth(LONGEST) {
        word.truncate(at);
    }
    if !word.is_empty() {
        found(word);
        // "The book" is one word in Arabic, and people look for "book".
        let bare = word.strip_prefix("ال");
        if let Some(bare) = bare.filter(|bare| bare.chars().count() > 2) {
            found(bare);
        }
    }
    word.clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_read_as_the_search_box_reads_them() {
        let cases: Vec<(String, Vec<String>)> =
            serde_json::from_str(include_str!("terms.cases.json")).unwrap();
        for (text, want) in cases {
            let mut got = Vec::new();
            terms(&text, &mut |word| got.push(word.to_owned()));
            assert_eq!(got, want, "{text}");
        }
    }
}
