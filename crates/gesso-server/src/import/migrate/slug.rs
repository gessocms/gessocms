//! Addresses: slugs from titles, and old addresses as page paths.

use gesso_core::content::{validate_slug, MAX_SLUG_LEN};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

/// Longest page path in bytes, and the most segments it may have.
pub const MAX_PATH_LEN: usize = 200;
pub const MAX_PATH_SEGMENTS: usize = 6;

/// A slug in `[a-z0-9-]`. Letters with accents, Cyrillic and Greek are spelled
/// in Latin letters. Empty when `name` has nothing that can be spelled.
pub fn slugify(name: &str) -> String {
    let mut out = String::new();
    let mut gap = false;
    for c in name.chars() {
        let mut push = |s: &str| {
            for c in s.chars() {
                if gap && !out.is_empty() {
                    out.push('-');
                }
                gap = false;
                out.push(c.to_ascii_lowercase());
            }
        };
        if c.is_ascii_alphanumeric() {
            push(c.encode_utf8(&mut [0; 4]));
        } else if let Some(latin) = latin(c) {
            push(latin);
        } else if !is_joiner(c) {
            gap = true;
        }
        if out.len() > MAX_SLUG_LEN {
            break;
        }
    }
    clip(&out, MAX_SLUG_LEN).to_owned()
}

/// Cut at a word when one ends in the second half, so no slug stops mid-word.
fn clip(slug: &str, max: usize) -> &str {
    if slug.len() <= max {
        return slug;
    }
    let head = &slug[..max];
    let at = match slug.as_bytes()[max] {
        b'-' => max,
        _ => head.rfind('-').filter(|at| *at > max / 2).unwrap_or(max),
    };
    head[..at].trim_end_matches('-')
}

/// Names already given out in one collection.
#[derive(Debug, Default)]
pub struct Taken {
    names: BTreeSet<String>,
    /// Where to go on counting, so ten thousand equal titles stay cheap.
    next: BTreeMap<String, u32>,
}

impl Taken {
    /// Mark a name as used. False when it already was.
    pub fn reserve(&mut self, name: &str) -> bool {
        self.names.insert(name.to_owned())
    }

    pub fn contains(&self, name: &str) -> bool {
        self.names.contains(name)
    }

    /// `base`, or `base-2`, `base-3`, … when it is taken. The result is used
    /// from then on.
    pub fn unique(&mut self, base: &str) -> String {
        if self.reserve(base) {
            return base.to_owned();
        }
        let next = self.next.entry(base.to_owned()).or_insert(2);
        loop {
            let name = numbered(base, *next);
            *next += 1;
            if self.names.insert(name.clone()) {
                return name;
            }
        }
    }
}

fn numbered(base: &str, n: u32) -> String {
    let suffix = format!("-{n}");
    let head = base.rsplit('/').next().unwrap_or(base);
    let parent = &base[..base.len() - head.len()];
    let head = clip(head, MAX_SLUG_LEN - suffix.len());
    format!("{parent}{head}{suffix}")
}

/// Whether `path` can be a page address: one to six slugs joined by `/`.
pub fn is_path(path: &str) -> bool {
    path.len() <= MAX_PATH_LEN
        && path.split('/').count() <= MAX_PATH_SEGMENTS
        && path.split('/').all(|s| validate_slug(s, false).is_ok())
}

/// Why an old address cannot be served by the new site.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AddressProblem {
    /// `/?p=12`: the page is named by a query, not a path.
    Query,
    /// More than six parts or 200 bytes.
    TooLong,
    /// Capital letters, dots, underscores or letters outside `a-z0-9-`.
    Characters,
}

/// The path of an old address in the form pages use (`a/b/c`, `""` for home).
pub fn old_path(address: &str) -> Result<String, AddressProblem> {
    let address = address.split('#').next().unwrap_or("");
    let (path, query) = address.split_once('?').unwrap_or((address, ""));
    let path = percent_decode(path);
    let path = path.trim_matches('/');
    let path = match path.strip_suffix("index.html") {
        Some(dir) if dir.is_empty() || dir.ends_with('/') => dir.trim_end_matches('/'),
        _ => path,
    };
    if path.is_empty() {
        return if query.is_empty() {
            Ok(String::new())
        } else {
            Err(AddressProblem::Query)
        };
    }
    if path.len() > MAX_PATH_LEN || path.split('/').count() > MAX_PATH_SEGMENTS {
        return Err(AddressProblem::TooLong);
    }
    if !is_path(path) {
        return Err(AddressProblem::Characters);
    }
    Ok(path.to_owned())
}

/// Decode `%xx`. Bytes that do not form UTF-8 stay encoded.
pub fn percent_decode(s: &str) -> Cow<'_, str> {
    if !s.contains('%') {
        return Cow::Borrowed(s);
    }
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let byte = (b[i] == b'%')
            .then(|| s.get(i + 1..i + 3))
            .flatten()
            .filter(|h| h.bytes().all(|c| c.is_ascii_hexdigit()))
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match byte {
            Some(byte) => {
                out.push(byte);
                i += 3;
            }
            None => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    match String::from_utf8(out) {
        Ok(text) => Cow::Owned(text),
        Err(_) => Cow::Borrowed(s),
    }
}

/// Marks that belong to the letter or word around them.
fn is_joiner(c: char) -> bool {
    matches!(
        c,
        '\'' | '’' | '‘' | '`' | '´' | '\u{ad}' | '\u{200b}'..='\u{200d}' | 'ʼ'
    ) || ('\u{300}'..='\u{36f}').contains(&c)
}

/// The usual Latin spelling of one letter. Case does not matter to a slug.
fn latin(c: char) -> Option<&'static str> {
    let lower = c.to_lowercase().next().unwrap_or(c);
    Some(match lower {
        'à'..='å' | 'ā' | 'ă' | 'ą' | 'ǎ' | 'ạ'..='ặ' | 'ª' => "a",
        'æ' | 'ǽ' => "ae",
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => "c",
        'ð' | 'ď' | 'đ' => "d",
        'è'..='ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' | 'ẹ'..='ệ' | 'ə' => "e",
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => "g",
        'ĥ' | 'ħ' => "h",
        'ì'..='ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' | 'ỉ' | 'ị' | 'i' => "i",
        'ĳ' => "ij",
        'ĵ' => "j",
        'ķ' | 'ĸ' => "k",
        'ĺ' | 'ļ' | 'ľ' | 'ŀ' | 'ł' => "l",
        'ñ' | 'ń' | 'ņ' | 'ň' | 'ŋ' => "n",
        'ò'..='ö' | 'ø' | 'ō' | 'ŏ' | 'ő' | 'ơ' | 'ọ'..='ợ' | 'º' => "o",
        'œ' => "oe",
        'ŕ' | 'ŗ' | 'ř' => "r",
        'ś' | 'ŝ' | 'ş' | 'š' | 'ș' => "s",
        'ß' => "ss",
        'ţ' | 'ť' | 'ŧ' | 'ț' => "t",
        'þ' => "th",
        'ù'..='ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' | 'ư' | 'ụ'..='ự' => "u",
        'ŵ' => "w",
        'ý' | 'ÿ' | 'ŷ' | 'ỳ'..='ỹ' => "y",
        'ź' | 'ż' | 'ž' => "z",
        // Cyrillic: Russian, Ukrainian, Belarusian, Bulgarian, Serbian, Macedonian.
        'а' => "a",
        'б' => "b",
        'в' => "v",
        'г' | 'ґ' => "g",
        'д' => "d",
        'ђ' => "dj",
        'ѓ' => "gj",
        'е' | 'э' => "e",
        'ё' => "yo",
        'є' => "ye",
        'ж' => "zh",
        'з' => "z",
        'ѕ' => "dz",
        'и' | 'і' => "i",
        'ї' => "yi",
        'й' | 'ы' => "y",
        'ј' => "j",
        'к' => "k",
        'ќ' => "kj",
        'л' => "l",
        'љ' => "lj",
        'м' => "m",
        'н' => "n",
        'њ' => "nj",
        'о' => "o",
        'п' => "p",
        'р' => "r",
        'с' => "s",
        'т' => "t",
        'ћ' => "c",
        'у' | 'ў' => "u",
        'ф' => "f",
        'х' => "h",
        'ц' => "ts",
        'ч' => "ch",
        'џ' => "dzh",
        'ш' => "sh",
        'щ' => "shch",
        'ъ' | 'ь' => "",
        'ю' => "yu",
        'я' => "ya",
        // Greek, with and without accents.
        'α' | 'ά' => "a",
        'β' => "v",
        'γ' => "g",
        'δ' => "d",
        'ε' | 'έ' => "e",
        'ζ' => "z",
        'η' | 'ή' | 'ι' | 'ί' | 'ϊ' | 'ΐ' => "i",
        'θ' => "th",
        'κ' => "k",
        'λ' => "l",
        'μ' | 'µ' => "m",
        'ν' => "n",
        'ξ' => "x",
        'ο' | 'ό' | 'ω' | 'ώ' => "o",
        'π' => "p",
        'ρ' => "r",
        'σ' | 'ς' => "s",
        'τ' => "t",
        'υ' | 'ύ' | 'ϋ' | 'ΰ' => "y",
        'φ' => "f",
        'χ' => "ch",
        'ψ' => "ps",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_become_readable_slugs() {
        for (title, slug) in [
            ("Hello, World!", "hello-world"),
            ("  Don’t panic — it's fine ", "dont-panic-its-fine"),
            ("Crème Brûlée à la carte", "creme-brulee-a-la-carte"),
            ("Straße & Größe", "strasse-grosse"),
            ("Привет, мир", "privet-mir"),
            ("Καλημέρα κόσμε", "kalimera-kosme"),
            ("Tiếng Việt đẹp", "tieng-viet-dep"),
            ("İstanbul ŁÓDŹ", "istanbul-lodz"),
            ("e\u{301}te\u{301}", "ete"),
            ("C++ / C#", "c-c"),
            ("объект", "obekt"),
            ("日本語", ""),
            ("日本 2024", "2024"),
            ("---", ""),
            ("", ""),
        ] {
            assert_eq!(slugify(title), slug, "{title}");
        }
    }

    #[test]
    fn long_titles_stop_at_a_word() {
        let slug = slugify(&"wonderful ".repeat(20));
        assert!(slug.len() <= MAX_SLUG_LEN, "{slug}");
        assert!(slug.ends_with("wonderful"), "{slug}");
        assert_eq!(slugify(&"a".repeat(500)).len(), MAX_SLUG_LEN);
        assert!(validate_slug(&slugify(&"щ".repeat(500)), false).is_ok());
    }

    #[test]
    fn taken_names_get_a_number() {
        let mut taken = Taken::default();
        for (base, name) in [
            ("a", "a"),
            ("a-2", "a-2"),
            ("a", "a-3"),
            ("a", "a-4"),
            ("x/a", "x/a"),
            ("x/a", "x/a-2"),
        ] {
            assert_eq!(taken.unique(base), name);
        }
        let long = "b".repeat(MAX_SLUG_LEN);
        taken.unique(&long);
        let second = taken.unique(&long);
        assert!(second.ends_with("-2") && validate_slug(&second, false).is_ok());
        for _ in 0..50_000 {
            taken.unique("same");
        }
        assert!(taken.contains("same-50000"));
    }

    #[test]
    fn old_addresses_become_paths_or_say_why_not() {
        for (old, path) in [
            ("/", ""),
            ("", ""),
            ("/2024/01/hello-world/", "2024/01/hello-world"),
            ("/about/index.html", "about"),
            ("/index.html", ""),
            ("/a/b?utm=1#x", "a/b"),
            ("/%61bout/", "about"),
        ] {
            assert_eq!(old_path(old).as_deref(), Ok(path), "{old}");
        }
        for (old, why) in [
            ("/?p=12", AddressProblem::Query),
            ("/a/b/c/d/e/f/g", AddressProblem::TooLong),
            ("/about.html", AddressProblem::Characters),
            ("/About", AddressProblem::Characters),
            ("/my_post/", AddressProblem::Characters),
            ("/%d0%bf%d1%80/", AddressProblem::Characters),
            ("/a//b/", AddressProblem::Characters),
            ("/a/../b/", AddressProblem::Characters),
        ] {
            assert_eq!(old_path(old), Err(why), "{old}");
        }
    }

    #[test]
    fn percent_decoding_keeps_what_it_cannot_read() {
        assert_eq!(percent_decode("a%20b%zz%"), "a b%zz%");
        assert_eq!(percent_decode("%ff%fe"), "%ff%fe");
        assert_eq!(percent_decode("%é1"), "%é1");
    }
}
