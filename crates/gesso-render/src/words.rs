//! What Gesso says to visitors around a form and in extension output. The
//! words of the header and the 404 page are in [`crate::phrases`].

use crate::phrases;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::LazyLock;

/// Plain text: escape it before it goes into HTML.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Words {
    pub send: String,
    pub optional: String,
    /// The empty first choice of a drop-down list.
    pub choose: String,
    pub check: String,
    pub required: String,
    pub too_long: String,
    pub bad_email: String,
    pub bad_url: String,
    pub bad_phone: String,
    pub bad_number: String,
    pub bad_choice: String,
    pub leave_blank: String,
    pub security: String,
    pub busy: String,
    pub thanks: String,
    pub received: String,
    pub closed: String,
    pub closed_text: String,
    pub failed: String,
    pub failed_text: String,
    pub contents: String,
    /// `{n}` stands for the number.
    pub min_read: String,
    pub email: String,
    /// The first step of the way to a page.
    pub home: String,
    /// Names the links that lead back up from a page.
    pub here: String,
    pub search: String,
    /// `{n}` stands for the number.
    pub results: String,
    pub nothing: String,
    /// `{name}` stands for the other site.
    pub show_from: String,
}

static ALL: LazyLock<HashMap<String, Words>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("words.json")).expect("words.json has every word")
});

fn known(lang: &str) -> Option<&'static Words> {
    let lang = lang.to_ascii_lowercase();
    let mut parts = lang.split(['-', '_']);
    let key = match parts.next().unwrap_or_default() {
        "nb" | "nn" => "no",
        "zh" if parts.any(|p| matches!(p, "hant" | "tw" | "hk" | "mo")) => "zh-Hant",
        primary => primary,
    };
    ALL.get(key)
}

/// The words in the language `lang`, or in English.
#[must_use]
pub fn words(lang: &str) -> &'static Words {
    known(lang).unwrap_or_else(|| &ALL["en"])
}

/// The words of a link to the home page, as on the 404 page.
#[must_use]
pub fn home_words(lang: &str) -> &'static str {
    phrases::of(lang).unwrap_or(phrases::ENGLISH).home
}

/// Whether [`words`] speaks this language.
#[must_use]
pub fn speaks(lang: &str) -> bool {
    known(lang).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_lists_of_words_know_the_same_languages() {
        for lang in ALL.keys() {
            assert!(phrases::of(lang).is_some(), "{lang}");
        }
        for lang in ["pt-BR", "nb", "nn", "zh-TW", "zh-CN", "de-AT", "en"] {
            assert!(speaks(lang) && phrases::of(lang).is_some(), "{lang}");
        }
        assert_eq!(words("zh-TW"), words("zh-Hant"));
        assert_ne!(words("zh-TW"), words("zh"));
        assert!(!speaks("eu"));
        assert_eq!(words("eu"), words("en"));
    }

    #[test]
    fn every_language_says_everything() {
        let all: HashMap<String, HashMap<String, String>> =
            serde_json::from_str(include_str!("words.json")).unwrap();
        for (lang, said) in &all {
            assert!(said.values().all(|text| !text.trim().is_empty()), "{lang}");
            assert!(said["minRead"].contains("{n}"), "{lang}");
            assert!(said["results"].contains("{n}"), "{lang}");
            assert!(said["showFrom"].contains("{name}"), "{lang}");
            let same = said.iter().filter(|(key, text)| all["en"][*key] == **text);
            // Short ones such as "Email" and "optional" may be the same.
            assert!(lang == "en" || same.count() < 3, "{lang} is not translated");
        }
    }
}
