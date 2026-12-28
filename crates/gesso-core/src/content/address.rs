//! Addresses on the public site: page paths, slugs made from titles, and the
//! old addresses a redirect may start from.

use super::id::{validate_slug, MAX_FIELD_KEY_LEN, MAX_SLUG_LEN};
use super::ValidationError;
use std::borrow::Cow;

/// Longest page path in bytes, and the most segments it may have.
pub const MAX_PATH_LEN: usize = 200;
pub const MAX_PATH_SEGMENTS: usize = 6;
/// Longest redirect source in bytes, its query included.
pub const MAX_SOURCE_LEN: usize = 512;
/// Folder of the further pages of a list: `/blog/page/2/`.
pub const PAGINATION: &str = "page";

/// Names some filesystems and sync tools refuse for a folder, and `index`,
/// which is the home page in the public API.
const NEVER: &[&str] = &[
    "aux", "con", "nul", "prn", "com0", "com1", "com2", "com3", "com4", "com5", "com6", "com7",
    "com8", "com9", "lpt0", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
    "index",
];
/// Folders of the published site that are not pages.
const FOLDERS: &[&str] = &["media"];
/// Paths `gesso` answers itself. A page may be exported under them, but it
/// would never be reached on the built-in server.
const SERVER: &[&str] = &["api", "editor", "graphql", "healthz", "metrics"];
/// Files every published site may have.
const FILES: &[&str] = &[
    "404.html",
    "_headers",
    "_redirects",
    "feed.json",
    "feed.xml",
    "robots.txt",
    "search-index.json",
    "search.json",
    "sitemap.xml",
];

/// A page path: one to six slugs joined by `/`, at most [`MAX_PATH_LEN`]
/// bytes. Empty is the home page, when `allow_home` is set.
pub fn validate_path(path: &str, allow_home: bool) -> Result<(), ValidationError> {
    if path.is_empty() {
        return validate_slug(path, allow_home);
    }
    let bad = || ValidationError::InvalidSlug(path.into());
    if path.len() > MAX_PATH_LEN || path.split('/').count() > MAX_PATH_SEGMENTS {
        return Err(bad());
    }
    for part in path.split('/') {
        validate_slug(part, false).map_err(|_| bad())?;
    }
    Ok(())
}

/// The path in front of the items of a collection. With the longest slug behind
/// it, it still has to be an address.
pub fn validate_route(route: &str) -> Result<(), ValidationError> {
    if route.len() + 1 + MAX_SLUG_LEN > MAX_PATH_LEN
        || route.split('/').count() >= MAX_PATH_SEGMENTS
    {
        return Err(ValidationError::InvalidSlug(route.into()));
    }
    validate_path(route, false)
}

/// The part of `path` that a page, an item or a collection may not use.
pub fn reserved_name(path: &str) -> Option<&str> {
    let mut parts = path.split('/');
    let first = parts.next().filter(|p| FOLDERS.contains(p));
    first
        .or_else(|| path.split('/').find(|p| NEVER.contains(p)))
        // `/blog/page/2/` continues a list. A lone `/page/` never does.
        .or_else(|| {
            path.contains('/')
                .then(|| path.split('/').find(|p| *p == PAGINATION))
                .flatten()
        })
}

/// [`reserved_name`] for addresses that must also work on the built-in server:
/// the path of a collection, and redirect sources.
pub fn served_name(path: &str) -> Option<&str> {
    let first = path.split('/').next().unwrap_or(path);
    reserved_name(path).or_else(|| Some(first).filter(|p| SERVER.contains(p)))
}

/// `path` with another name for every part that `reserved` refuses: `media/a`
/// becomes `media-2/a`, and everything else below `media` goes the same way. A
/// number at the end would not help there.
pub fn beside_reserved(path: &str, reserved: fn(&str) -> Option<&str>) -> String {
    let mut path = path.to_owned();
    while let Some(name) = reserved(&path).map(str::to_owned) {
        let parts = path.split('/').map(|part| match part == name {
            true => format!("{part}-2"),
            false => part.to_owned(),
        });
        path = parts.collect::<Vec<_>>().join("/");
    }
    path
}

/// `/a/b/`, or `/` for the home page. Files, such as `/a/feed.xml`, have no
/// slash at their end.
pub fn url_path(path: &str) -> String {
    match path.rsplit('/').next() {
        _ if path.is_empty() => "/".into(),
        Some(name) if name.ends_with(".xml") || name.ends_with(".json") => format!("/{path}"),
        _ => format!("/{path}/"),
    }
}

/// Where a redirect starts: a path as visitors type or follow it, decoded and
/// without the outer slashes, and at most one exact query.
///
/// Wider than a page path, so links to a site that moved here keep working:
/// `/2024/03/My_Post.html`, `/caf%C3%A9/`, `/?p=12`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Source {
    path: String,
    query: Option<String>,
}

impl Source {
    /// Read an address typed by a person or found in an import. A scheme and
    /// host in front are dropped. The error says what is wrong with it.
    pub fn parse(raw: &str) -> Result<Self, &'static str> {
        let raw = raw.trim();
        let raw = match raw.split_once("://") {
            Some(("http" | "https", rest)) => rest.find(['/', '?']).map_or("", |at| &rest[at..]),
            _ => raw,
        };
        if raw.contains('#') {
            return Err("leave out the part after #");
        }
        let (path, query) = match raw.split_once('?') {
            Some((path, query)) => (path, Some(query).filter(|q| !q.is_empty())),
            None => (raw, None),
        };
        let source = Self::of(path, query).ok_or("this is not a valid address")?;
        if source.text().len() > MAX_SOURCE_LEN {
            return Err("this address is too long");
        }
        let odd = |c: char| c.is_control() || c == '\\' || crate::names::turns_text(c);
        let segments = || source.path.split('/');
        if source
            .path
            .chars()
            .any(|c| odd(c) || matches!(c, '?' | '#'))
            || (!source.path.is_empty() && segments().any(|s| matches!(s, "" | "." | "..")))
            || source
                .query
                .as_deref()
                .is_some_and(|q| !q.bytes().all(|b| b.is_ascii_graphic()))
        {
            return Err("this is not a valid address");
        }
        if source.path.is_empty() && source.query.is_none() {
            return Err("the home page cannot be redirected");
        }
        if FILES.contains(&source.path.as_str()) {
            return Err("this is a file of the site");
        }
        if served_name(&source.path).is_some_and(|n| n != "index" && n != PAGINATION) {
            return Err("this address is reserved");
        }
        Ok(source)
    }

    /// The address of a request as a source would name it. `None` when it is
    /// not UTF-8 once decoded.
    pub fn of(path: &str, query: Option<&str>) -> Option<Self> {
        let path = percent_decode(path)?;
        Some(Self {
            path: path.trim_matches('/').to_owned(),
            query: query.filter(|q| !q.is_empty()).map(str::to_owned),
        })
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn query(&self) -> Option<&str> {
        self.query.as_deref()
    }

    /// As stored and shown: `old-about`, `2024/03/My_Post.html`, `?p=12`.
    pub fn text(&self) -> String {
        match &self.query {
            Some(query) => format!("{}?{query}", self.path),
            None => self.path.clone(),
        }
    }

    /// The path of the page this address would hide: `about/index.html` is
    /// the file of `/about/`. `None` when a query keeps the two apart.
    pub fn hides(&self) -> Option<&str> {
        if self.query.is_some() {
            return None;
        }
        match self.path.strip_suffix("index.html") {
            Some(dir) if dir.is_empty() || dir.ends_with('/') => Some(dir.trim_end_matches('/')),
            _ => Some(&self.path),
        }
    }

    /// The path as it is written in a link, percent-encoded.
    pub fn encoded_path(&self) -> String {
        let mut out = String::with_capacity(self.path.len() + 1);
        out.push('/');
        for b in self.path.bytes() {
            if b.is_ascii_alphanumeric() || b"-._~/!$&'()+,;=:@".contains(&b) {
                out.push(b as char);
            } else {
                out.push_str(&format!("%{b:02X}"));
            }
        }
        out
    }
}

/// Decode `%xx`. `None` when the result is not UTF-8. A lone `%` stays.
pub fn percent_decode(s: &str) -> Option<Cow<'_, str>> {
    if !s.contains('%') {
        return Some(Cow::Borrowed(s));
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
        out.push(byte.unwrap_or(b[i]));
        i += if byte.is_some() { 3 } else { 1 };
    }
    String::from_utf8(out).ok().map(Cow::Owned)
}

/// A slug in `[a-z0-9-]`. Letters with accents, Cyrillic and Greek are spelled
/// in Latin letters. Empty when `name` has nothing that can be spelled; see
/// [`slug_or`].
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

/// A key for a field or column with this name: `[a-z][a-z0-9_]*`. `field` when
/// nothing of the name can be spelled.
pub fn field_key(name: &str) -> String {
    let slug = slugify(name).replace('-', "_");
    let key = slug.trim_start_matches(|c: char| !c.is_ascii_lowercase());
    match clip(key, MAX_FIELD_KEY_LEN).trim_end_matches('_') {
        "" => "field".into(),
        key => key.into(),
    }
}

/// A Latin letter without its accent, for comparing.
pub(crate) fn plain(c: char) -> Option<&'static str> {
    latin(c).filter(|_| matches!(c, '\u{c0}'..='\u{24f}' | '\u{1e00}'..='\u{1eff}'))
}

/// Text for putting names in order: capitals and accents make no difference.
pub fn sort_text(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.trim().chars() {
        match plain(c) {
            Some(plain) => out.extend(plain.chars().map(|c| c.to_ascii_lowercase())),
            None if ('\u{300}'..='\u{36f}').contains(&c) => {}
            None => out.extend(c.to_lowercase()),
        }
    }
    out
}

/// [`slugify`], or `fallback` for a name in a script it cannot spell. The
/// result is never empty and never reserved.
pub fn slug_or(name: &str, fallback: &str) -> String {
    let slug = [slugify(name), slugify(fallback)]
        .into_iter()
        .find(|s| !s.is_empty())
        .unwrap_or_else(|| "item".into());
    if reserved_name(&slug).is_some() || slug == PAGINATION {
        numbered(&slug, 1)
    } else {
        slug
    }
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

/// `a/b` and 2 give `a/b-2`, within the length of a slug.
pub fn numbered(base: &str, n: u32) -> String {
    let suffix = format!("-{n}");
    let head = base.rsplit('/').next().unwrap_or(base);
    let parent = &base[..base.len() - head.len()];
    // A second start page.
    let head = if head.is_empty() { "home" } else { head };
    let head = clip(head, MAX_SLUG_LEN - suffix.len());
    format!("{parent}{head}{suffix}")
}

/// Looks for the first name in `base`, `base-2`, `base-3`, … that is free. The
/// first few are tried one after the other, then in growing steps: whoever
/// has a thousand items called "Untitled" does not wait for a thousand looks.
///
/// Ask [`Self::next`], say with [`Self::tried`] whether it is free, and go on
/// until there is nothing left to try. The last free one is the answer. When
/// no number helps, it gives up instead of looking for ever.
#[derive(Debug, Default)]
pub struct Numbers {
    taken: u32,
    free: Option<u32>,
    asked: u32,
}

impl Numbers {
    const ONE_BY_ONE: u32 = 10;

    /// The next name to try.
    pub fn next(&mut self, base: &str) -> Option<String> {
        self.asked = match self.free {
            Some(free) if free - self.taken <= 1 => return None,
            Some(free) => self.taken + (free - self.taken) / 2,
            None if self.taken < Self::ONE_BY_ONE => self.taken + 1,
            None => self.taken.checked_mul(2)?,
        };
        Some(Self::name(base, self.asked))
    }

    pub fn tried(&mut self, free: bool) {
        match free {
            true => self.free = Some(self.asked),
            false => self.taken = self.asked,
        }
    }

    /// The free name, after [`Self::next`] had nothing more to try. `None` when
    /// every one was taken.
    pub fn found(&self, base: &str) -> Option<String> {
        self.free.map(|free| Self::name(base, free))
    }

    fn name(base: &str, n: u32) -> String {
        match n {
            1 => base.to_owned(),
            n => numbered(base, n),
        }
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
    fn a_field_gets_a_key_in_any_script() {
        for (name, key) in [
            ("Reading time", "reading_time"),
            ("  1Title  ", "title"),
            ("Größe", "grosse"),
            ("Заголовок", "zagolovok"),
            ("日本語", "field"),
            ("!!!", "field"),
        ] {
            assert_eq!(field_key(name), key, "{name}");
        }
        assert!(field_key(&"long name ".repeat(20)).len() <= MAX_FIELD_KEY_LEN);
    }

    #[test]
    fn files_have_no_slash_at_their_end() {
        for (path, url) in [
            ("", "/"),
            ("about/team", "/about/team/"),
            ("posts/feed.xml", "/posts/feed.xml"),
            ("posts/feed.json", "/posts/feed.json"),
        ] {
            assert_eq!(url_path(path), url);
        }
    }

    #[test]
    fn page_paths_have_up_to_six_slugs() {
        for ok in [
            "about",
            "a/b",
            "docs/guide/first-steps",
            "a/b/c/d/e/f",
            "page",
        ] {
            validate_path(ok, false).unwrap();
        }
        validate_path("", true).unwrap();
        for bad in [
            "",
            "/a",
            "a/",
            "a//b",
            "a/B",
            "a/-b",
            "../a",
            "a/..",
            "a/b/c/d/e/f/g",
            "a b",
            "a.html",
        ] {
            assert!(validate_path(bad, false).is_err(), "{bad}");
        }
        let long = [
            "a".repeat(60),
            "b".repeat(60),
            "c".repeat(60),
            "d".repeat(17),
        ]
        .join("/");
        assert_eq!(long.len(), MAX_PATH_LEN);
        validate_path(&long, false).unwrap();
        assert!(validate_path(&format!("{long}d"), false).is_err());
    }

    #[test]
    fn reserved_names_say_which_part() {
        for (path, name) in [
            ("media", Some("media")),
            ("media/x", Some("media")),
            ("press/media", None),
            ("a/con", Some("con")),
            ("index", Some("index")),
            ("blog/page", Some("page")),
            ("blog/page/2", Some("page")),
            ("page/2", Some("page")),
            ("page", None),
            ("pages/one", None),
            ("api", None),
        ] {
            assert_eq!(reserved_name(path), name, "{path}");
        }
        assert_eq!(served_name("api/x"), Some("api"));
        assert_eq!(served_name("blog"), None);
    }

    #[test]
    fn redirect_sources_accept_old_addresses() {
        for (raw, text) in [
            ("/about", "about"),
            ("about/", "about"),
            ("/2024/03/My_Post.html", "2024/03/My_Post.html"),
            ("/?p=12", "?p=12"),
            ("/index.php?p=12&x=1", "index.php?p=12&x=1"),
            ("/caf%C3%A9/", "café"),
            ("/café", "café"),
            ("https://old.example/2020/post?id=1", "2020/post?id=1"),
            ("https://old.example?p=3", "?p=3"),
            ("/a%20b", "a b"),
        ] {
            let source = Source::parse(raw).expect(raw);
            assert_eq!(source.text(), text, "{raw}");
            // What is stored reads back as the same source.
            assert_eq!(Source::parse(&source.text()), Ok(source));
        }
        for raw in [
            "",
            "/",
            "/?",
            "https://old.example",
            "/a/../b",
            "/a//b",
            "/a\\b",
            "/a%00b",
            "/a%3Fb",
            "/%ff",
            "/a#b",
            "/?p=1 2",
            "/media/x.png",
            "/api/v1",
            "/editor/",
            "/sitemap.xml",
        ] {
            assert!(Source::parse(raw).is_err(), "{raw}");
        }
        assert!(Source::parse(&format!("/{}", "a".repeat(511))).is_ok());
        assert!(Source::parse(&format!("/{}", "a".repeat(513))).is_err());
    }

    #[test]
    fn a_source_knows_the_page_it_would_hide() {
        for (raw, page) in [
            ("/about", Some("about")),
            ("/about/index.html", Some("about")),
            ("/index.html", Some("")),
            ("/myindex.html", Some("myindex.html")),
            ("/about?x=1", None),
        ] {
            assert_eq!(Source::parse(raw).unwrap().hides(), page, "{raw}");
        }
        assert_eq!(
            Source::parse("/a b/é*").unwrap().encoded_path(),
            "/a%20b/%C3%A9%2A"
        );
    }

    #[test]
    fn a_slug_is_never_empty_or_reserved() {
        assert_eq!(slug_or("Été", "post"), "ete");
        assert_eq!(slug_or("日本語", "Post"), "post");
        assert_eq!(slug_or("日本語", "記事"), "item");
        assert_eq!(slug_or("Media", "post"), "media-1");
        assert_eq!(slug_or("Page", "post"), "page-1");
        assert_eq!(numbered("a/b", 2), "a/b-2");
        for (taken, wanted) in [(0, "a"), (1, "a-2"), (9, "a-10"), (4_321, "a-4322")] {
            let mut numbers = Numbers::default();
            let mut looks = 0;
            while let Some(name) = numbers.next("a") {
                looks += 1;
                let n = name.strip_prefix("a-").map_or(1, |n| n.parse().unwrap());
                numbers.tried(n > taken);
            }
            assert_eq!(numbers.found("a").as_deref(), Some(wanted));
            assert!(looks <= 32, "{looks} looks for {taken}");
        }
        assert_eq!(numbered("", 2), "home-2");
        // Nothing is ever free: it ends, and says so.
        let mut numbers = Numbers::default();
        let mut looks = 0;
        while numbers.next("a").is_some() {
            looks += 1;
            assert!(looks <= 64);
            numbers.tried(false);
        }
        assert_eq!(numbers.found("a"), None);
    }

    #[test]
    fn a_reserved_folder_gets_another_name() {
        for (path, next) in [
            ("media/x", "media-2/x"),
            ("a/page", "a/page-2"),
            ("con/media/page", "con-2/media/page-2"),
            ("a/media", "a/media"),
            ("api/x", "api/x"),
        ] {
            assert_eq!(beside_reserved(path, reserved_name), next);
        }
        assert_eq!(beside_reserved("api/x", served_name), "api-2/x");
    }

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
    fn names_sort_without_regard_to_accents() {
        assert_eq!(sort_text(" Éclair Straße "), "eclair strasse");
        assert_eq!(sort_text("e\u{301}t"), "et");
        assert_eq!(sort_text("Жук"), "жук", "other scripts keep their order");
    }
}
