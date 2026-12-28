//! The languages of a site, and what a translation takes from its original.
//!
//! A site has one main language, and may have more. Whatever is in one of the
//! others stands in a folder: `/pt-br/sobre/`. The address of a page or an item
//! says its language, so there is nothing else to look up, and pages that
//! somebody kept in such a folder before belong to the language at once. An
//! item keeps the folder in its slug, `pt-br/ola`, and has its page in front of
//! the path of the collection: `/pt-br/blog/ola/`.
//!
//! Translations are pages, items and shared parts of their own. A copy keeps
//! the ids of the blocks, so that each text can be put beside the one it was
//! translated from, and [`follow`] can bring over a new arrangement without
//! touching the words.

use crate::addons;
use crate::blocks::{self, PropType};
use crate::changes::Node;
use crate::content::{validate_slug, Field, FieldType, ValidationError, ITEM_KIND};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Key in the settings of a site of its main language.
pub const MAIN_KEY: &str = "lang";
/// Key in the settings of a site of the others.
pub const MORE_KEY: &str = "languages";
/// Most languages a site can have besides the main one.
pub const MAX_MORE: usize = 30;
const DEFAULT: &str = "en";

/// The languages that starters and ready-made sections have words in, beside
/// English.
pub const SPOKEN: [&str; 2] = ["pt-BR", "es"];

/// Which of [`SPOKEN`] a site in `lang` gets its first words in. `None` is
/// English. Whoever writes in Portugal or in Mexico is closer to the words of
/// the same language than to English ones.
#[must_use]
pub fn spoken(lang: &str) -> Option<&'static str> {
    let first = |tag: &str| tag.split(['-', '_']).next().map(str::to_ascii_lowercase);
    let asked = first(lang);
    SPOKEN.into_iter().find(|own| first(own) == asked)
}

/// A BCP 47 language tag such as `en` or `pt-BR`.
#[must_use]
pub fn parse(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let mut parts = raw.split('-');
    let primary = parts.next()?;
    let ok = raw.len() <= 35
        && (2..=3).contains(&primary.len())
        && primary.bytes().all(|b| b.is_ascii_alphabetic())
        && parts
            .all(|p| (1..=8).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric()));
    ok.then(|| raw.to_owned())
}

/// The folder of a language in addresses: `pt-br` for `pt-BR`.
#[must_use]
pub fn folder(lang: &str) -> String {
    lang.to_ascii_lowercase()
}

/// Languages written from right to left, by primary subtag or by script.
#[must_use]
pub fn is_rtl(lang: &str) -> bool {
    let lang = lang.to_ascii_lowercase();
    let mut parts = lang.split('-');
    let primary = parts.next().unwrap_or_default();
    // The script comes before the country, and wins over the language.
    match parts.find(|part| part.len() == 4 && part.bytes().all(|b| b.is_ascii_alphabetic())) {
        Some(script) => matches!(
            script,
            "adlm" | "arab" | "aran" | "hebr" | "mand" | "nkoo" | "rohg" | "syrc" | "thaa"
        ),
        None => matches!(
            primary,
            "ar" | "arc" | "ckb" | "dv" | "fa" | "he" | "nqo" | "ps" | "sd" | "ug" | "ur" | "yi"
        ),
    }
}

/// What languages call themselves, by primary subtag.
const NAMES: &[(&str, &str)] = &[
    ("af", "Afrikaans"),
    ("am", "አማርኛ"),
    ("ar", "العربية"),
    ("az", "Azərbaycan"),
    ("be", "Беларуская"),
    ("bg", "Български"),
    ("bn", "বাংলা"),
    ("bs", "Bosanski"),
    ("ca", "Català"),
    ("ckb", "کوردی"),
    ("cs", "Čeština"),
    ("cy", "Cymraeg"),
    ("da", "Dansk"),
    ("de", "Deutsch"),
    ("el", "Ελληνικά"),
    ("en", "English"),
    ("eo", "Esperanto"),
    ("es", "Español"),
    ("et", "Eesti"),
    ("eu", "Euskara"),
    ("fa", "فارسی"),
    ("fi", "Suomi"),
    ("fil", "Filipino"),
    ("fr", "Français"),
    ("fy", "Frysk"),
    ("ga", "Gaeilge"),
    ("gl", "Galego"),
    ("gu", "ગુજરાતી"),
    ("he", "עברית"),
    ("hi", "हिन्दी"),
    ("hr", "Hrvatski"),
    ("hu", "Magyar"),
    ("hy", "Հայերեն"),
    ("id", "Indonesia"),
    ("is", "Íslenska"),
    ("it", "Italiano"),
    ("ja", "日本語"),
    ("ka", "ქართული"),
    ("kk", "Қазақ тілі"),
    ("km", "ខ្មែរ"),
    ("kn", "ಕನ್ನಡ"),
    ("ko", "한국어"),
    ("ku", "Kurdî"),
    ("lb", "Lëtzebuergesch"),
    ("lo", "ລາວ"),
    ("lt", "Lietuvių"),
    ("lv", "Latviešu"),
    ("mk", "Македонски"),
    ("ml", "മലയാളം"),
    ("mn", "Монгол"),
    ("mr", "मराठी"),
    ("ms", "Melayu"),
    ("mt", "Malti"),
    ("my", "မြန်မာ"),
    ("nb", "Norsk bokmål"),
    ("ne", "नेपाली"),
    ("nl", "Nederlands"),
    ("nn", "Norsk nynorsk"),
    ("no", "Norsk"),
    ("pa", "ਪੰਜਾਬੀ"),
    ("pl", "Polski"),
    ("ps", "پښتو"),
    ("pt", "Português"),
    ("rm", "Rumantsch"),
    ("ro", "Română"),
    ("ru", "Русский"),
    ("si", "සිංහල"),
    ("sk", "Slovenčina"),
    ("sl", "Slovenščina"),
    ("so", "Soomaali"),
    ("sq", "Shqip"),
    ("sr", "Српски"),
    ("sv", "Svenska"),
    ("sw", "Kiswahili"),
    ("ta", "தமிழ்"),
    ("te", "తెలుగు"),
    ("th", "ไทย"),
    ("tr", "Türkçe"),
    ("uk", "Українська"),
    ("ur", "اردو"),
    ("uz", "O‘zbek"),
    ("vi", "Tiếng Việt"),
    ("yi", "ייִדיש"),
    ("yo", "Yorùbá"),
    ("zh", "中文"),
    ("zu", "isiZulu"),
];

/// What a language calls itself, or its tag when that is not known here.
#[must_use]
pub fn name_of(lang: &str) -> &str {
    let primary = lang.split('-').next().unwrap_or(lang);
    let known = NAMES
        .iter()
        .find(|(code, _)| code.eq_ignore_ascii_case(primary));
    known.map_or(lang, |(_, name)| name)
}

/// The languages of one site.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Languages {
    main: String,
    more: Vec<String>,
}

impl Default for Languages {
    fn default() -> Self {
        Self {
            main: DEFAULT.into(),
            more: Vec::new(),
        }
    }
}

impl Languages {
    /// As the settings of the site have them. What is no language is left out.
    #[must_use]
    pub fn of(settings: &Map<String, Value>) -> Self {
        let main = settings.get(MAIN_KEY).and_then(Value::as_str);
        let main = main.and_then(parse).unwrap_or_else(|| DEFAULT.into());
        let mut more: Vec<String> = Vec::new();
        let listed = settings.get(MORE_KEY).and_then(Value::as_array);
        for lang in listed.into_iter().flatten() {
            let Some(lang) = lang.as_str().and_then(parse) else {
                continue;
            };
            let known = |other: &String| folder(other) == folder(&lang);
            if !known(&main) && !more.iter().any(known) && more.len() < MAX_MORE {
                more.push(lang);
            }
        }
        Self { main, more }
    }

    #[must_use]
    pub fn main(&self) -> &str {
        &self.main
    }

    /// The others, in the order somebody gave them.
    #[must_use]
    pub fn more(&self) -> &[String] {
        &self.more
    }

    /// Whether there is more than one.
    #[must_use]
    pub fn several(&self) -> bool {
        !self.more.is_empty()
    }

    /// The main one first.
    pub fn all(&self) -> impl Iterator<Item = &str> {
        std::iter::once(&*self.main).chain(self.more.iter().map(String::as_str))
    }

    /// What `lang` calls itself, with the rest of its tag where the site has it
    /// more than once: `Português` or `Português (BR)`.
    #[must_use]
    pub fn name(&self, lang: &str) -> String {
        let name = name_of(lang);
        let rest = lang.split_once('-').map(|(_, rest)| rest);
        let same = self.all().filter(|other| name_of(other) == name).count();
        match rest.filter(|_| same > 1) {
            Some(rest) => format!("{name} ({rest})"),
            None => name.to_owned(),
        }
    }

    /// The language as this site spells it.
    #[must_use]
    pub fn find(&self, lang: &str) -> Option<&str> {
        self.all().find(|own| own.eq_ignore_ascii_case(lang.trim()))
    }

    /// The language of a page at this path, or of an item with this slug.
    #[must_use]
    pub fn at(&self, path: &str) -> &str {
        let first = path.split('/').next().unwrap_or_default();
        let own = self.more.iter().find(|lang| folder(lang) == first);
        own.map_or(&*self.main, String::as_str)
    }

    /// The language of an item with this slug.
    #[must_use]
    pub fn of_item(&self, slug: &str) -> &str {
        split(slug).0.map_or(&*self.main, |folder| self.at(folder))
    }

    /// The folder of `lang`, or `None` for the main language, which has none.
    #[must_use]
    pub fn folder(&self, lang: &str) -> Option<String> {
        (!lang.eq_ignore_ascii_case(&self.main)).then(|| folder(lang))
    }

    /// `path` without the folder of its language.
    #[must_use]
    pub fn bare<'p>(&self, path: &'p str) -> &'p str {
        match self.folder(self.at(path)) {
            Some(_) => path.split_once('/').map_or("", |(_, rest)| rest),
            None => path,
        }
    }

    /// The path of a page, or the slug of an item, in the folder of `lang`.
    #[must_use]
    pub fn put(&self, lang: &str, bare: &str) -> String {
        match self.folder(lang) {
            Some(folder) if bare.is_empty() => folder,
            Some(folder) => format!("{folder}/{bare}"),
            None => bare.to_owned(),
        }
    }
}

/// The slug of an item: one part, or two with the folder of its language first.
pub fn validate_item_slug(slug: &str) -> Result<(), ValidationError> {
    let (lang, own) = split(slug);
    let lang = lang.map_or(Ok(()), |lang| validate_slug(lang, false));
    lang.and_then(|()| validate_slug(own, false))
        .map_err(|_| ValidationError::InvalidSlug(slug.into()))
}

/// The folder in the slug of an item, if it has one, and the rest.
#[must_use]
pub fn split(slug: &str) -> (Option<&str>, &str) {
    match slug.split_once('/') {
        Some((lang, own)) => (Some(lang), own),
        None => (None, slug),
    }
}

/// Path of an item below `route`: `blog/hello`, or `pt/blog/ola`.
#[must_use]
pub fn item_path(route: &str, slug: &str) -> String {
    match split(slug) {
        (Some(lang), own) => format!("{lang}/{route}/{own}"),
        (None, own) => format!("{route}/{own}"),
    }
}

/// The routes and slugs that an item at `path` could have.
#[must_use]
pub fn places(path: &str) -> Vec<(String, String)> {
    let Some((route, own)) = path.rsplit_once('/') else {
        return Vec::new();
    };
    let mut out = vec![(route.to_owned(), own.to_owned())];
    if let Some((lang, route)) = route.split_once('/') {
        out.push((route.to_owned(), format!("{lang}/{own}")));
    }
    out
}

/// One text that a person or an app translates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Unit {
    /// Where it stands: `block.text`, or the name of a field.
    pub key: String,
    pub text: String,
    /// It is HTML.
    pub rich: bool,
    /// Kind of the block, or `field`.
    pub kind: String,
}

/// What a text of a translation is worth now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// It still says what the original says, or is not there.
    Missing,
    /// The original has changed since somebody translated it.
    Outdated,
    Done,
}

/// The original as it was when each text was translated: a short print of the
/// text, by its key.
pub type Seen = BTreeMap<String, String>;

/// A short print of a text, to notice that it changed.
#[must_use]
pub fn print(text: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut words = text.split_whitespace().peekable();
    while let Some(word) = words.next() {
        let gap = words.peek().map(|_| b' ');
        for byte in word.bytes().chain(gap) {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    format!("{hash:016x}")
}

/// Whether there is anything to translate in it. A price or a telephone number
/// is the same everywhere.
#[must_use]
pub fn has_words(text: &str, rich: bool) -> bool {
    let mut tag = false;
    let mut entity = false;
    text.chars().any(|c| {
        match c {
            '<' if rich => tag = true,
            '>' if rich => tag = false,
            '&' if rich => entity = true,
            ';' | ' ' => entity = false,
            _ => return !tag && !entity && c.is_alphabetic(),
        }
        false
    })
}

/// How the text `now` stands beside `original`.
#[must_use]
pub fn state(original: &Unit, now: Option<&str>, seen: Option<&String>) -> State {
    let said = now.map(str::trim).filter(|now| !now.is_empty());
    let same = seen.is_some_and(|seen| *seen == print(&original.text));
    match said {
        None => State::Missing,
        // The copy still says what the original said when it was made.
        Some(now) if seen.is_some_and(|seen| *seen == print(now)) => State::Missing,
        // Somebody said that it stays as it is, such as a name.
        Some(now) if now == original.text.trim() => match kept(seen) {
            Some(print_then) if print_then == print(&original.text) => State::Done,
            _ => State::Missing,
        },
        Some(_) if same || kept(seen).is_some_and(|then| then == print(&original.text)) => {
            State::Done
        }
        Some(_) => State::Outdated,
    }
}

/// What somebody puts into a formatted text beside its words, and how the
/// stored text has it. `editor/src/languages/blocks.ts` counts the same.
const PLACED: [(&str, &str); 11] = [
    ("gallery", "<ul data-gallery"),
    ("picture", "<img "),
    ("button", "<p data-button"),
    ("video", "<video "),
    ("audio", "<audio "),
    ("file", "<a href=\"/media/"),
    ("embed", "<figure data-embed"),
    ("table", "<table"),
    ("callout", "<aside"),
    ("fold", "<details"),
    ("code", "<pre"),
];

/// How many blocks of each kind `original` has and `translation` does not, for
/// two formatted texts as they are stored.
pub fn lacking<'a>(
    original: &'a str,
    translation: &'a str,
) -> impl Iterator<Item = (&'static str, usize)> + 'a {
    let count = |text: &str, kind: &str, start: &str| {
        let found = text.match_indices(start);
        // A file has a frame of its own. A link in a sentence is none, and a
        // picture that leads to a file is a picture.
        let own = |(at, _): &(usize, &str)| {
            let inside = text[*at..].split_once('>').map_or("", |(_, rest)| rest);
            let around = text[..*at].rfind('<').map_or("", |tag| &text[tag..*at]);
            kind != "file"
                || (around.starts_with("<figure")
                    && around.ends_with('>')
                    && !inside.starts_with("<img"))
        };
        found.filter(own).count()
    };
    PLACED.into_iter().filter_map(move |(kind, start)| {
        let gone = count(original, kind, start).saturating_sub(count(translation, kind, start));
        (gone > 0).then_some((kind, gone))
    })
}

/// How many blocks of `original` are not in `translation`. What stands in one
/// that is gone is gone with it, and counts once.
#[must_use]
pub fn blocks_gone(original: &Node, translation: &Node) -> usize {
    fn ids<'a>(node: &'a Node, out: &mut HashSet<&'a str>) {
        out.insert(&node.id);
        node.children.iter().for_each(|child| ids(child, out));
    }
    fn count(node: &Node, there: &HashSet<&str>) -> usize {
        let children = node.children.iter();
        let gone = |child: &Node| match there.contains(&*child.id) {
            true => count(child, there),
            false => 1,
        };
        children.map(gone).sum()
    }
    let mut there = HashSet::new();
    ids(translation, &mut there);
    count(original, &there)
}

/// How [`Seen`] has a text that is the same in both languages on purpose.
#[must_use]
pub fn keep(text: &str) -> String {
    format!("={}", print(text))
}

fn kept(seen: Option<&String>) -> Option<&str> {
    seen?.strip_prefix('=')
}

fn unit(key: String, text: &str, rich: bool, kind: &str) -> Option<Unit> {
    has_words(text, rich).then(|| Unit {
        key,
        text: text.to_owned(),
        rich,
        kind: kind.to_owned(),
    })
}

/// Every text of a page or a shared part that visitors read, from the top.
#[must_use]
pub fn units(tree: &Node) -> Vec<Unit> {
    let mut out = Vec::new();
    collect(tree, &mut out);
    out
}

fn collect(node: &Node, out: &mut Vec<Unit>) {
    if node.kind == "code" || node.binding.as_ref().is_some_and(|b| b.field.is_some()) {
        // A program is the same in every language, and what comes from an item
        // is translated there.
        return node.children.iter().for_each(|child| collect(child, out));
    }
    let rich = node.props.get("rich") == Some(&Value::Bool(true));
    if let Some(block) = blocks::block(&node.kind) {
        for (name, prop) in blocks::props(block) {
            if !is_words(name, prop) {
                continue;
            }
            if let Some(text) = node.props.get(name).and_then(Value::as_str) {
                let key = format!("{}.{name}", node.id);
                out.extend(unit(key, text, rich && name == "text", &node.kind));
            }
        }
    }
    if let Some(text) = when_empty(node) {
        let key = format!("{}.{EMPTY}", node.id);
        out.extend(unit(key, text, false, "empty"));
    }
    if let Some(own) = own(node) {
        for (id, said) in own {
            for name in ["text", "alt"] {
                if let Some(text) = said[name].as_str() {
                    let key = format!("{}.own.{id}.{name}", node.id);
                    out.extend(unit(key, text, text.contains('<'), "part"));
                }
            }
        }
    }
    if let Some(fields) = brought(node) {
        addons::each_text(fields, &mut |place, text| {
            let key = format!("{}.{FIELDS}{place}", node.id);
            out.extend(unit(key, text, false, &node.kind));
        });
    }
    node.children.iter().for_each(|child| collect(child, out));
}

/// In a key, before the place in the block of an add-on.
const FIELDS: &str = "fields.";
/// In a key, for what a list says while nothing is in it.
const EMPTY: &str = "list.empty";

/// What visitors read in place of the items of a list that has none.
fn when_empty(node: &Node) -> Option<&str> {
    let binding = node.binding.as_ref()?;
    binding.list.as_ref()?.empty.as_deref()
}

/// Its place, when the block shows a list.
fn when_empty_mut(node: &mut Node) -> Option<&mut Option<String>> {
    let binding = node.binding.as_mut()?;
    Some(&mut binding.list.as_mut()?.empty)
}

/// What somebody wrote into the block of an add-on.
fn brought(node: &Node) -> Option<&Value> {
    (node.kind == addons::KIND)
        .then(|| node.props.get(addons::FIELDS))
        .flatten()
}

fn is_words(name: &str, prop: &blocks::Prop) -> bool {
    prop.content && prop.kind == PropType::Text && name != "format"
}

/// What a page says itself in a shared part.
fn own(node: &Node) -> Option<&Map<String, Value>> {
    (node.kind == crate::parts::KIND)
        .then(|| node.props.get("own")?.as_object())
        .flatten()
}

/// Every text in the fields of an item.
#[must_use]
pub fn field_units(fields: &[Field], data: &Map<String, Value>) -> Vec<Unit> {
    let mut out = Vec::new();
    for field in fields {
        let Some(value) = data.get(&field.key) else {
            continue;
        };
        match field.field_type {
            FieldType::Repeater => {
                let subs = field
                    .options
                    .fields
                    .iter()
                    .filter(|sub| is_text(sub.field_type));
                let subs: Vec<_> = subs.collect();
                for (nr, row) in value.as_array().into_iter().flatten().enumerate() {
                    for sub in &subs {
                        let key = format!("{}.{nr}.{}", field.key, sub.key);
                        let text = row[&*sub.key].as_str().unwrap_or_default();
                        let rich = sub.field_type == FieldType::RichText;
                        out.extend(unit(key, text, rich, "field"));
                    }
                }
            }
            kind if is_text(kind) => {
                let text = value.as_str().unwrap_or_default();
                let rich = kind == FieldType::RichText;
                out.extend(unit(field.key.clone(), text, rich, "field"));
            }
            _ => {}
        }
    }
    out
}

fn is_text(kind: FieldType) -> bool {
    matches!(
        kind,
        FieldType::Text | FieldType::LongText | FieldType::RichText
    )
}

/// Put `text` where [`field_units`] found it. False when there is no such place.
pub fn set_field(data: &mut Map<String, Value>, key: &str, text: &str) -> bool {
    let mut parts = key.split('.');
    let (Some(field), nr, sub) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    let Some((nr, sub)) = nr.zip(sub) else {
        data.insert(field.to_owned(), text.into());
        return nr.is_none();
    };
    let row = nr.parse::<usize>().ok().and_then(|nr| {
        let rows = data.get_mut(field)?.as_array_mut()?;
        rows.get_mut(nr)?.as_object_mut()
    });
    row.map(|row| row.insert(sub.to_owned(), text.into()))
        .is_some()
}

/// What stands where [`units`] found a text. `None` when the block is not there.
#[must_use]
pub fn text_in<'a>(tree: &'a Node, key: &str) -> Option<&'a str> {
    let (id, name) = key.split_once('.')?;
    let node = find(tree, id)?;
    if let Some(place) = name.strip_prefix(FIELDS) {
        let text = brought(node).and_then(|fields| addons::text_at(fields, place));
        return Some(text.unwrap_or_default());
    }
    if name == EMPTY {
        return Some(when_empty(node).unwrap_or_default());
    }
    let own = name
        .strip_prefix("own.")
        .and_then(|own| own.rsplit_once('.'));
    match own {
        Some((place, name)) => {
            let said = node
                .props
                .get("own")
                .and_then(|own| own.get(place)?.get(name));
            Some(said.and_then(Value::as_str).unwrap_or_default())
        }
        None => match node.props.get(name) {
            Some(text) => text.as_str(),
            None => Some(""),
        },
    }
}

fn find<'a>(node: &'a Node, id: &str) -> Option<&'a Node> {
    match node.id == id {
        true => Some(node),
        false => node.children.iter().find_map(|child| find(child, id)),
    }
}

/// What stands where [`field_units`] found a text.
#[must_use]
pub fn field_in<'a>(data: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    let mut parts = key.split('.');
    let value = data.get(parts.next()?)?;
    match (parts.next(), parts.next()) {
        (Some(nr), Some(sub)) => value.get(nr.parse::<usize>().ok()?)?.get(sub)?.as_str(),
        _ => value.as_str(),
    }
}

/// Put `text` where [`units`] found it. False when the block is not there.
pub fn set_text(tree: &mut Node, key: &str, text: &str) -> bool {
    let Some((id, name)) = key.split_once('.') else {
        return false;
    };
    let Some(node) = find_mut(tree, id) else {
        return false;
    };
    if let Some(place) = name.strip_prefix(FIELDS) {
        if node.kind != addons::KIND {
            return false;
        }
        let empty = || Value::Object(Map::new());
        let fields = node
            .props
            .entry(addons::FIELDS.into())
            .or_insert_with(empty);
        return addons::put_text(fields, place, text);
    }
    if name == EMPTY {
        let there = when_empty_mut(node);
        return there.map(|empty| *empty = Some(text.to_owned())).is_some();
    }
    match name
        .strip_prefix("own.")
        .and_then(|rest| rest.rsplit_once('.'))
    {
        Some((place, name)) => {
            if node.kind != crate::parts::KIND {
                return false;
            }
            let empty = || Value::Object(Map::new());
            let own = node.props.entry("own".into()).or_insert_with(empty);
            let own = own.as_object_mut();
            let said = own.map(|own| own.entry(place).or_insert_with(empty));
            let said = said.and_then(Value::as_object_mut);
            said.map(|said| said.insert(name.to_owned(), text.into()))
                .is_some()
        }
        None => {
            let known = blocks::prop(&node.kind, name).is_some_and(|prop| is_words(name, prop));
            if known {
                node.props.insert(name.to_owned(), text.into());
            }
            known
        }
    }
}

fn find_mut<'a>(node: &'a mut Node, id: &str) -> Option<&'a mut Node> {
    if node.id == id {
        return Some(node);
    }
    node.children
        .iter_mut()
        .find_map(|child| find_mut(child, id))
}

/// Lead the links of a tree somewhere else: `to` gets each address, and says
/// the new one.
pub fn relink(node: &mut Node, to: &dyn Fn(&str) -> Option<String>) {
    if let Some(Value::String(href)) = node.props.get_mut("href") {
        if let Some(new) = to(href) {
            *href = new;
        }
    }
    for value in node.props.values_mut() {
        relink_text(value, to);
    }
    node.children.iter_mut().for_each(|child| relink(child, to));
}

/// The same for the links in formatted text, wherever it is in `value`.
pub fn relink_text(value: &mut Value, to: &dyn Fn(&str) -> Option<String>) {
    match value {
        Value::String(text) => {
            const START: &str = "href=\"";
            if !text.contains(START) {
                return;
            }
            let mut out = String::with_capacity(text.len());
            let mut rest = text.as_str();
            while let Some((before, after)) = rest.split_once(START) {
                let Some((href, tail)) = after.split_once('"') else {
                    break;
                };
                out.push_str(before);
                out.push_str(START);
                out.push_str(&to(href).unwrap_or_else(|| href.to_owned()));
                out.push('"');
                rest = tail;
            }
            out.push_str(rest);
            *text = out;
        }
        Value::Array(all) => all.iter_mut().for_each(|value| relink_text(value, to)),
        Value::Object(all) => {
            if let Some(Value::String(href)) = all.get_mut("href") {
                if let Some(new) = to(href) {
                    *href = new;
                }
            }
            all.values_mut().for_each(|value| relink_text(value, to));
        }
        _ => {}
    }
}

/// `original` with the words, links and pictures of `translation`: blocks that
/// are new in the original come along, those it gave up go, and everything
/// looks as it does there. A block that only the translation ever had stays
/// behind the one it follows. `seen` tells the two apart.
#[must_use]
pub fn follow(original: &Node, translation: &Node, seen: &Seen) -> Node {
    let mut said = HashMap::new();
    index(translation, &mut said);
    let mut there = HashSet::new();
    ids(original, &mut there);
    let known: HashSet<&str> = seen
        .keys()
        .filter_map(|key| key.split('.').next())
        .collect();
    follow_in(original, &said, &there, &known)
}

fn index<'a>(node: &'a Node, out: &mut HashMap<&'a str, &'a Node>) {
    out.insert(&node.id, node);
    node.children.iter().for_each(|child| index(child, out));
}

fn ids<'a>(node: &'a Node, out: &mut HashSet<&'a str>) {
    out.insert(&node.id);
    node.children.iter().for_each(|child| ids(child, out));
}

fn follow_in(
    node: &Node,
    said: &HashMap<&str, &Node>,
    there: &HashSet<&str>,
    known: &HashSet<&str>,
) -> Node {
    let mut out = Node {
        children: Vec::with_capacity(node.children.len()),
        ..node.clone()
    };
    let own = said.get(&*node.id).filter(|own| {
        // Another block of an add-on has other fields.
        own.kind == node.kind && own.props.get(addons::BLOCK) == node.props.get(addons::BLOCK)
    });
    if let (Some(own), Some(block)) = (own, blocks::block(&node.kind)) {
        for (name, prop) in blocks::props(block) {
            if !prop.content {
                continue;
            }
            match own.props.get(name) {
                Some(value) if prop.kind == PropType::Fields => {
                    let there = node.props.get(name).unwrap_or(&Value::Null);
                    let both = match there.is_object() {
                        true => addons::follow(there, value),
                        false => value.clone(),
                    };
                    out.props.insert(name.clone(), both)
                }
                Some(value) => out.props.insert(name.clone(), value.clone()),
                None => out.props.remove(name),
            };
        }
    }
    // One that says nothing takes the words of the original along.
    if let Some((text, place)) = own
        .and_then(|own| when_empty(own))
        .zip(when_empty_mut(&mut out).filter(|empty| empty.is_some()))
    {
        *place = Some(text.to_owned());
    }
    for child in &node.children {
        out.children.push(follow_in(child, said, there, known));
    }
    let Some(own) = own else {
        return out;
    };
    for (at, extra) in own.children.iter().enumerate() {
        let mut inside = HashSet::new();
        ids(extra, &mut inside);
        if inside
            .iter()
            .any(|id| there.contains(id) || known.contains(id))
        {
            continue;
        }
        let before = own.children[..at].iter().rev();
        let place = before
            .filter_map(|before| out.children.iter().position(|child| child.id == before.id))
            .next();
        out.children
            .insert(place.map_or(0, |place| place + 1), extra.clone());
    }
    out
}

/// Whether [`follow`] would change more than words: the two are not arranged,
/// or do not look, the same.
#[must_use]
pub fn differs(original: &Node, translation: &Node, seen: &Seen) -> bool {
    follow(original, translation, seen) != *translation
}

/// Kinds of the nodes whose units are fields.
#[must_use]
pub fn is_item(node: &Node) -> bool {
    node.kind == ITEM_KIND
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn first_words_are_in_the_nearest_language() {
        for (lang, own) in [
            ("pt-BR", Some("pt-BR")),
            ("pt-PT", Some("pt-BR")),
            ("PT", Some("pt-BR")),
            ("es-MX", Some("es")),
            ("en", None),
            ("en-GB", None),
            ("de", None),
            ("est", None),
        ] {
            assert_eq!(spoken(lang), own, "{lang}");
        }
    }

    fn site(more: Value) -> Languages {
        let settings = json!({ "lang": "en", "languages": more });
        Languages::of(settings.as_object().unwrap())
    }

    fn node(id: &str, kind: &str, props: Value, children: Vec<Node>) -> Node {
        serde_json::from_value(json!({
            "id": id, "kind": kind, "props": props, "children": children,
        }))
        .unwrap()
    }

    #[test]
    fn the_address_says_the_language() {
        let site = site(json!(["pt-BR", "ar", "pt-br", "en", "nonsense!", 3]));
        assert_eq!(site.more(), ["pt-BR", "ar"]);
        for (path, lang, bare) in [
            ("", "en", ""),
            ("about", "en", "about"),
            ("pt-br", "pt-BR", ""),
            ("pt-br/sobre/equipe", "pt-BR", "sobre/equipe"),
            ("pt/sobre", "en", "pt/sobre"),
            ("ar/x", "ar", "x"),
        ] {
            assert_eq!((site.at(path), site.bare(path)), (lang, bare), "{path}");
            assert_eq!(site.put(lang, bare), path);
        }
        assert_eq!(site.find("PT-br"), Some("pt-BR"));
        assert_eq!(
            (&*site.name("pt-BR"), &*site.name("ar")),
            ("Português", "العربية")
        );
        let two = Languages::of(
            json!({ "lang": "pt-PT", "languages": ["pt-BR", "tlh"] })
                .as_object()
                .unwrap(),
        );
        assert_eq!(
            (&*two.name("pt-BR"), &*two.name("tlh")),
            ("Português (BR)", "tlh")
        );
        assert!(!Languages::default().several());
        assert_eq!(Languages::default().at("pt-br/sobre"), "en");
    }

    #[test]
    fn an_item_stands_in_front_of_its_collection() {
        assert_eq!(item_path("blog", "hello"), "blog/hello");
        assert_eq!(item_path("a/blog", "pt-br/ola"), "pt-br/a/blog/ola");
        assert!(places("pt-br/a/blog/ola").contains(&("a/blog".into(), "pt-br/ola".into())));
        assert!(places("blog/hello").contains(&("blog".into(), "hello".into())));
        assert!(places("hello").is_empty());
        for ok in ["hello", "pt-br/ola"] {
            validate_item_slug(ok).unwrap();
        }
        for bad in ["", "a/b/c", "/a", "a/", "A", "pt/Ola"] {
            assert!(validate_item_slug(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn scripts_say_where_a_line_begins() {
        for lang in ["ar", "he-IL", "fa", "az-Arab", "pa-Arab-PK"] {
            assert!(is_rtl(lang), "{lang}");
        }
        for lang in ["en", "pt-BR", "az", "ku-Latn", "uz-Cyrl", "ar-Latn"] {
            assert!(!is_rtl(lang), "{lang}");
        }
    }

    #[test]
    fn only_what_has_words_is_translated() {
        assert!(has_words("Hello", false) && has_words("<p>Olá</p>", true));
        assert!(has_words("السلام", false) && has_words("AT&T Bakery", true));
        for nothing in ["", "€14", "+49 30 5550100", "<p>&nbsp;</p>", "<p><br></p>"] {
            assert!(!has_words(nothing, true), "{nothing}");
        }
        let tree = node(
            "root",
            "page",
            json!({}),
            vec![
                node(
                    "aaaa",
                    "heading",
                    json!({ "text": "Prices", "level": 1 }),
                    vec![],
                ),
                node("bbbb", "text", json!({ "text": "€14" }), vec![]),
                node(
                    "cccc",
                    "button",
                    json!({ "label": "Order", "href": "/order" }),
                    vec![],
                ),
                node(
                    "dddd",
                    "image",
                    json!({ "src": "/media/x.png", "alt": "Roses" }),
                    vec![],
                ),
                node("eeee", "code", json!({ "text": "let a = 1;" }), vec![]),
                node(
                    "ffff",
                    "part",
                    json!({ "part": "p", "own": { "gggg": { "text": "Call us" } } }),
                    vec![],
                ),
                node(
                    "hhhh",
                    "addon",
                    json!({ "block": "shop/hours", "fields": {
                        "days": { "list": [{ "day": { "text": "Monday" }, "to": { "href": "/a" } }] },
                    } }),
                    vec![],
                ),
            ],
        );
        let keys: Vec<String> = units(&tree).into_iter().map(|unit| unit.key).collect();
        assert_eq!(
            keys,
            [
                "aaaa.text",
                "cccc.label",
                "dddd.alt",
                "ffff.own.gggg.text",
                "hhhh.fields.days.0.day.text"
            ]
        );
        let mut said = tree.clone();
        for key in &keys {
            assert!(set_text(&mut said, key, "Olá"), "{key}");
        }
        assert!(units(&said).iter().all(|unit| unit.text == "Olá"));
        for wrong in [
            "zzzz.text",
            "cccc.href",
            "aaaa",
            "aaaa.own.zzzz.text",
            "aaaa.fields.a.text",
        ] {
            assert!(!set_text(&mut said, wrong, "x"), "{wrong}");
        }
    }

    #[test]
    fn what_a_list_says_while_it_is_empty_is_translated() {
        let list = |empty: Value| -> Node {
            serde_json::from_value(json!({
                "id": "aaaa", "kind": "container", "props": {}, "children": [],
                "binding": { "collection": "posts", "list": { "limit": 3, "empty": empty } },
            }))
            .unwrap()
        };
        let (original, mut own) = (list(json!("Nothing yet")), list(json!("Nothing yet")));
        let found = units(&original);
        assert_eq!(
            (&*found[0].key, &*found[0].text, found.len()),
            ("aaaa.list.empty", "Nothing yet", 1)
        );
        assert!(set_text(&mut own, "aaaa.list.empty", "Nada ainda"));
        assert_eq!(text_in(&own, "aaaa.list.empty"), Some("Nada ainda"));
        // Only words are different, so the two are arranged the same.
        assert!(!differs(&original, &own, &Seen::default()));
        // A list that says nothing in the original does not say it here either.
        let quiet = list(Value::Null);
        assert!(units(&quiet).is_empty());
        assert_eq!(follow(&quiet, &own, &Seen::default()), quiet);
        let mut plain = node("bbbb", "text", json!({ "text": "Hi" }), vec![]);
        assert!(!set_text(&mut plain, "bbbb.list.empty", "x"));
    }

    #[test]
    fn a_text_is_missing_done_or_outdated() {
        let unit = |text: &str| Unit {
            key: "a.text".into(),
            text: text.into(),
            rich: false,
            kind: "text".into(),
        };
        let (old, new) = (unit("Hello"), unit("Hello again"));
        let seen = print(&old.text);
        assert_eq!(state(&old, None, None), State::Missing);
        assert_eq!(state(&old, Some("Hello "), Some(&seen)), State::Missing);
        assert_eq!(state(&old, Some("Olá"), Some(&seen)), State::Done);
        assert_eq!(state(&new, Some("Olá"), Some(&seen)), State::Outdated);
        // A name is the same everywhere, until the original has another one.
        let same = keep(&old.text);
        assert_eq!(state(&old, Some("Hello"), Some(&same)), State::Done);
        assert_eq!(state(&new, Some("Hello"), Some(&same)), State::Outdated);
        assert_eq!(
            state(&new, Some("Hello again"), Some(&same)),
            State::Missing
        );
        assert_eq!(print("a  b\n"), print(" a b"));
        assert_ne!(print("ab"), print("a b"));
    }

    #[test]
    fn a_new_arrangement_comes_over_without_the_words() {
        let text = |id: &str, words: &str| node(id, "text", json!({ "text": words }), vec![]);
        let page = |children| node("root", "page", json!({}), children);
        let before = page(vec![
            text("aaaa", "One"),
            text("bbbb", "Two"),
            text("cccc", "Three"),
        ]);
        let seen: Seen = (units(&before).into_iter())
            .map(|unit| (unit.key, print(&unit.text)))
            .collect();
        let translated = page(vec![
            text("aaaa", "Um"),
            text("zzzz", "Só aqui"),
            text("bbbb", "Dois"),
            text("cccc", "Três"),
        ]);
        let mut first = text("aaaa", "One");
        first.style.insert("color".into(), json!("red"));
        // `cccc` first, `bbbb` gone, `dddd` new, and `aaaa` in another color.
        let after = page(vec![text("cccc", "Three"), first, text("dddd", "Four")]);
        let out = follow(&after, &translated, &seen);
        let words: Vec<&str> = (out.children.iter())
            .map(|child| child.props["text"].as_str().unwrap())
            .collect();
        assert_eq!(words, ["Três", "Um", "Só aqui", "Four"]);
        assert_eq!(out.children[1].style["color"], json!("red"));
        assert!(differs(&after, &translated, &seen));
        assert!(!differs(&after, &out, &seen));
        assert!(!differs(&before, &translated, &seen));
    }

    #[test]
    fn links_lead_to_the_other_language() {
        let to = |href: &str| (href == "/about/").then(|| "/pt/sobre/".to_owned());
        let rich = "<p>See <a href=\"/about/\">us</a> or <a href=\"/x/\">x</a></p>";
        let mut tree = node(
            "root",
            "page",
            json!({}),
            vec![
                node(
                    "aaaa",
                    "button",
                    json!({ "label": "x", "href": "/about/" }),
                    vec![],
                ),
                node(
                    "bbbb",
                    "text",
                    json!({ "rich": true, "text": rich }),
                    vec![],
                ),
                node(
                    "cccc",
                    "part",
                    json!({ "own": { "d": { "href": "/about/" } } }),
                    vec![],
                ),
            ],
        );
        relink(&mut tree, &to);
        assert_eq!(tree.children[0].props["href"], "/pt/sobre/");
        let said = tree.children[1].props["text"].as_str().unwrap();
        assert!(said.contains("href=\"/pt/sobre/\"") && said.contains("href=\"/x/\">x</a></p>"));
        assert_eq!(tree.children[2].props["own"]["d"]["href"], "/pt/sobre/");
    }

    #[test]
    fn fields_have_texts_too() {
        let field = |key: &str, field_type, options: Value| Field {
            key: key.into(),
            field_type,
            options: serde_json::from_value(options).unwrap(),
            ..Field::default()
        };
        let fields = [
            field("title", FieldType::Text, json!({})),
            field("body", FieldType::RichText, json!({})),
            field("price", FieldType::Number, json!({})),
            field(
                "steps",
                FieldType::Repeater,
                json!({ "fields": [{ "key": "name", "name": "Name", "type": "text" }] }),
            ),
        ];
        let data = json!({
            "title": "Bread", "body": "<p>Warm</p>", "price": 3,
            "steps": [{ "name": "Mix" }, { "name": "Bake" }],
        });
        let mut data = data.as_object().unwrap().clone();
        let units = field_units(&fields, &data);
        let keys: Vec<&str> = units.iter().map(|unit| &*unit.key).collect();
        assert_eq!(keys, ["title", "body", "steps.0.name", "steps.1.name"]);
        assert!(units[1].rich);
        assert!(set_field(&mut data, "steps.1.name", "Assar"));
        assert!(set_field(&mut data, "title", "Pão"));
        assert!(!set_field(&mut data, "steps.7.name", "x"));
        assert_eq!(data["steps"][1]["name"], "Assar");
        assert_eq!(data["title"], "Pão");
    }

    #[test]
    fn a_translation_lacks_the_blocks_that_the_original_has_more_of() {
        let original = concat!(
            "<p>Hello, see <a href=\"/media/ab.pdf\">the plan</a></p>",
            "<ul data-gallery=\"3\"><li><figure><img src=\"/media/a.jpg\" alt=\"\"></figure></li>",
            "<li><figure><a href=\"/media/b.jpg\"><img src=\"/media/b.jpg\" alt=\"\"></a></figure></li></ul>",
            "<figure><a href=\"/media/cd.pdf\">Plan</a></figure>",
            "<p data-button=\"filled\"><a href=\"/\">Go</a></p><table><tbody></tbody></table>",
        );
        let gone = |own| lacking(original, own).collect::<Vec<_>>();
        assert_eq!(
            gone("<p>Olá</p>"),
            [
                ("gallery", 1),
                ("picture", 2),
                ("button", 1),
                ("file", 1),
                ("table", 1)
            ]
        );
        assert_eq!(gone(original), []);
        assert_eq!(lacking("<p>a</p>", original).count(), 0);
        assert_eq!(gone(&original.replace("<table>", "<p>")), [("table", 1)]);
    }

    #[test]
    fn blocks_that_are_gone_count_once_with_what_is_in_them() {
        let text = |id: &str| node(id, "text", json!({ "text": "x" }), vec![]);
        let two = node("s", "section", json!({}), vec![text("a"), text("b")]);
        let original = node("one", "page", json!({}), vec![two.clone(), text("c")]);
        let own = |children| node("two", "page", json!({}), children);
        assert_eq!(blocks_gone(&original, &own(vec![two, text("c")])), 0);
        assert_eq!(blocks_gone(&original, &own(vec![text("c")])), 1);
        let some = node("s", "section", json!({}), vec![text("a")]);
        assert_eq!(blocks_gone(&original, &own(vec![some])), 2);
    }
}
