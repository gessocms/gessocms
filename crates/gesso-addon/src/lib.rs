//! Write the program of an add-on for GessoCMS in Rust.
//!
//! ```
//! use gesso_addon::{CheckEntry, Finding};
//!
//! fn check(ask: CheckEntry) -> Result<Vec<Finding>, String> {
//!     let longest = ask.settings.number("longest").unwrap_or(60.0) as usize;
//!     let title = &ask.entry.title;
//!     Ok(match title.chars().count() > longest {
//!         true => vec![Finding::new("Search results cut this title.").at("title")],
//!         false => Vec::new(),
//!     })
//! }
//!
//! # #[cfg(target_arch = "wasm32")]
//! gesso_addon::export!(check_entry = check);
//! # let ask = gesso_addon::example(serde_json::json!({
//! #     "settings": {}, "collection": { "slug": "news", "name": "News" },
//! #     "entry": { "address": "news/a", "slug": "a", "title": "A", "values": {} } }));
//! # assert_eq!(check(ask).unwrap().len(), 0);
//! ```
//!
//! Build it with `cargo build --release --target wasm32-unknown-unknown` as a
//! `cdylib`, and put the file next to `addon.json` as `program.wasm`. A program
//! has nothing but what it is given: no files, no network, no clock and no
//! random numbers. It starts afresh for each call. Whoever owns the site decides
//! which of its functions are called at all.

#![forbid(unsafe_code)]

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::cell::RefCell;

/// What an owner of the site has set, by the ids in `addon.json`. One that was
/// never changed has the value it starts with.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(transparent)]
pub struct Settings(pub Map<String, Value>);

impl Settings {
    #[must_use]
    pub fn text(&self, id: &str) -> Option<&str> {
        self.0.get(id)?.as_str()
    }

    #[must_use]
    pub fn number(&self, id: &str) -> Option<f64> {
        self.0.get(id)?.as_f64()
    }

    #[must_use]
    pub fn is_on(&self, id: &str) -> bool {
        self.0.get(id).and_then(Value::as_bool).unwrap_or(false)
    }
}

/// `pages.change`: a page on its way to visitors.
#[derive(Debug, Clone, Deserialize)]
pub struct ChangePage {
    pub settings: Settings,
    pub page: Page,
    /// What stands in its `body`. The function answers with all of it, changed
    /// or not. Words, pictures and plain tags can change. Scripts, forms,
    /// frames, styles and handlers have to stay as they are, or the page goes
    /// out as it was.
    pub html: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Page {
    /// Without a `/` in front. Empty for the first page.
    pub path: String,
    pub title: String,
    pub lang: String,
}

/// `entries.check`: an entry that somebody is about to publish.
#[derive(Debug, Clone, Deserialize)]
pub struct CheckEntry {
    pub settings: Settings,
    pub collection: Collection,
    pub entry: Entry,
}

/// Something to look at before an entry is published. It stops nobody.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Finding {
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
}

impl Finding {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            field: None,
        }
    }

    /// With the key of the field that it is about.
    #[must_use]
    pub fn at(mut self, field: impl Into<String>) -> Self {
        self.field = Some(field.into());
        self
    }
}

/// `entries.export`: all entries of one collection, for a file.
#[derive(Debug, Clone, Deserialize)]
pub struct ExportEntries {
    pub settings: Settings,
    /// The id of one of the formats in `addon.json`.
    pub format: String,
    pub collection: Collection,
    pub entries: Vec<Entry>,
}

/// `entries.import`: a file with entries for one collection.
#[derive(Debug, Clone, Deserialize)]
pub struct ImportEntries {
    pub settings: Settings,
    pub format: String,
    pub file: File,
    pub collection: Collection,
}

/// Text, or anything else in base64.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum File {
    Text(String),
    Base64(String),
}

/// `schedule`: it is time to run.
#[derive(Debug, Clone, Deserialize)]
pub struct Run {
    pub settings: Settings,
    /// Milliseconds since 1970, UTC.
    pub now: i64,
    pub collections: Vec<Collection>,
    /// What is published, of all collections. Its `address` starts with the
    /// slug of its collection.
    pub entries: Vec<Entry>,
}

/// What a program that runs by itself suggests. A person decides about it.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Ideas {
    /// One sentence for whoever decides.
    pub note: String,
    pub set: Vec<NewValue>,
    pub new: Vec<NewEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NewValue {
    /// The `address` of the entry.
    pub entry: String,
    /// The key of the field.
    pub field: String,
    pub value: Value,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct NewEntry {
    /// The slug of its collection. Only for `schedule`: a file is read for one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collection: Option<String>,
    pub title: String,
    /// Made from the title without one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slug: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// By the keys of the fields.
    pub fields: Map<String, Value>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Collection {
    pub slug: String,
    pub name: String,
    /// The key of the field with the title.
    #[serde(default)]
    pub title_field: Option<String>,
    #[serde(default)]
    pub fields: Vec<Field>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Field {
    pub key: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Entry {
    /// `news/summer-party`
    pub address: String,
    pub slug: String,
    pub title: String,
    /// By the keys of the fields.
    #[serde(default)]
    pub values: Map<String, Value>,
}

impl Entry {
    #[must_use]
    pub fn text(&self, field: &str) -> Option<&str> {
        self.values.get(field)?.as_str()
    }
}

/// What a function gets, written by hand, for its tests.
///
/// # Panics
/// When something is missing in it.
#[must_use]
pub fn example<T: DeserializeOwned>(ask: Value) -> T {
    serde_json::from_value(ask).expect("what the function gets")
}

/// Give functions of a program to Gesso, once in a program:
/// `export!(check_entry = check, change_page = change);`. The names on the left
/// are `change_page`, `check_entry`, `import_entries`, `export_entries` and
/// `run`, and each has to be asked for in `addon.json`.
#[macro_export]
macro_rules! export {
    ($($name:ident = $function:path),+ $(,)?) => {
        const _: () = {
            #[export_name = "gesso_alloc"]
            extern "C" fn alloc(length: u32) -> u32 {
                $crate::abi::alloc(length)
            }
            $(const _: () = {
                #[export_name = stringify!($name)]
                extern "C" fn exported(_at: u32, length: u32) -> u64 {
                    $crate::abi::answer(length, $function)
                }
            };)+
        };
    };
}

/// How a text gets into a program and out of it. `export!` uses it.
///
/// Both texts stay in a buffer of the program, so nothing here follows an
/// address that came from outside.
#[doc(hidden)]
pub mod abi {
    use super::*;

    thread_local! {
        static BUFFER: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    }

    /// Make room for what the program is given, and say where.
    pub fn alloc(length: u32) -> u32 {
        BUFFER.with_borrow_mut(|buffer| {
            *buffer = vec![0; length as usize];
            address(buffer)
        })
    }

    /// Addresses have 32 bits where a program runs.
    fn address(buffer: &[u8]) -> u32 {
        buffer.as_ptr() as usize as u32
    }

    /// Read what is in the buffer, and leave the answer there.
    pub fn answer<A, T>(length: u32, function: impl FnOnce(A) -> Result<T, String>) -> u64
    where
        A: DeserializeOwned,
        T: Serialize,
    {
        let asked = BUFFER.take();
        let answer = answer_to(asked.get(..length as usize).unwrap_or_default(), function);
        BUFFER.with_borrow_mut(|buffer| {
            *buffer = answer;
            u64::from(address(buffer)) << 32 | buffer.len() as u64
        })
    }

    /// The same with both texts at hand.
    pub fn answer_to<A, T>(asked: &[u8], function: impl FnOnce(A) -> Result<T, String>) -> Vec<u8>
    where
        A: DeserializeOwned,
        T: Serialize,
    {
        let asked = serde_json::from_slice(asked).map_err(|error| error.to_string());
        let answer = match asked.and_then(function) {
            Ok(ok) => serde_json::to_vec(&serde_json::json!({ "ok": ok })),
            Err(error) => serde_json::to_vec(&serde_json::json!({ "error": error })),
        };
        answer.unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn say(
        function: impl FnOnce(CheckEntry) -> Result<Vec<Finding>, String>,
        ask: &Value,
    ) -> Value {
        serde_json::from_slice(&abi::answer_to(ask.to_string().as_bytes(), function)).unwrap()
    }

    #[test]
    fn a_function_gets_what_gesso_sends_and_answers_in_its_words() {
        let ask = json!({
            "settings": { "longest": 3, "strict": true, "word": "Hi" },
            "collection": { "slug": "news", "name": "News", "title_field": "title",
                "fields": [{ "key": "title", "name": "Title", "type": "text" }] },
            "entry": { "address": "news/a", "slug": "a", "title": "Long", "values": { "body": "x" } },
        });
        let long = |ask: CheckEntry| {
            assert_eq!(ask.settings.number("longest"), Some(3.0));
            assert!(ask.settings.is_on("strict") && !ask.settings.is_on("word"));
            assert_eq!(
                (ask.settings.text("word"), ask.entry.text("body")),
                (Some("Hi"), Some("x"))
            );
            assert_eq!(ask.collection.fields[0].kind, "text");
            Ok(vec![
                Finding::new("Too long").at("title"),
                Finding::new("Look"),
            ])
        };
        let ok =
            json!({ "ok": [{ "message": "Too long", "field": "title" }, { "message": "Look" }] });
        assert_eq!(say(long, &ask), ok);
        assert_eq!(say(|_| Err("No".into()), &ask), json!({ "error": "No" }));
        assert!(say(long, &json!({}))["error"].is_string());
    }

    #[test]
    fn the_buffer_takes_one_text_and_holds_the_other() {
        abi::alloc(40);
        let answer = abi::answer(40, |_: Value| Ok(1));
        let error = r#"{"error":"expected value at line 1 column 1"}"#;
        assert_eq!(answer & 0xffff_ffff, error.len() as u64);
    }

    #[test]
    fn ideas_and_files_have_the_form_that_gesso_reads() {
        let ideas = Ideas {
            note: "Prices".into(),
            set: vec![NewValue {
                entry: "menu/soup".into(),
                field: "price".into(),
                value: json!("5"),
            }],
            new: vec![NewEntry {
                title: "Tea".into(),
                ..NewEntry::default()
            }],
        };
        let expected = json!({ "note": "Prices",
            "set": [{ "entry": "menu/soup", "field": "price", "value": "5" }],
            "new": [{ "title": "Tea", "fields": {} }] });
        assert_eq!(serde_json::to_value(ideas).unwrap(), expected);
        assert_eq!(
            serde_json::to_value(File::Text("a".into())).unwrap(),
            json!({ "text": "a" })
        );
        let bytes: File = serde_json::from_value(json!({ "base64": "AA==" })).unwrap();
        assert_eq!(bytes, File::Base64("AA==".into()));
    }
}
