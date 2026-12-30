//! Every word that visitors of the demo read, and the page they read it on.
//!
//! The editor translates what the server says. This page has no editor around
//! it, so its words are in `words.json`, in the languages of the editor.

use std::collections::BTreeMap;
use std::sync::LazyLock;

pub(super) const PATH: &str = "/demo";
pub(super) const STYLE_PATH: &str = "/demo/style.css";
pub(super) const SCRIPT_PATH: &str = "/demo/door.js";
/// Where somebody goes on who wants to keep Gesso.
const INSTALL: &str = "https://docs.gessocms.com/run/install/";

pub(super) const FULL: &str = "The demo is full at the moment. Please try again later.";
pub(super) const TOO_MANY: &str =
    "Many people have opened the demo from your network. Please try again later.";
pub(super) const FAILED: &str = "That did not work. Please try again.";
pub(super) const TOO_FAST: &str = "Too many people at once. Please try again in a few seconds.";
pub(super) const NO_ROOM: &str = "Your copy of the demo is full. Delete something to go on.";
pub(super) const NO_SHARE: &str =
    "You have used all the room the demo has for you this hour. The others need the rest.";
/// Somebody whose copy is gone, or who never had one.
pub(super) const OVER: &str =
    "Your copy of the demo is gone. Open the demo again to get a new one.";
pub(super) const DOOR: &str = "The demo signs you in by itself, so passwords, passkeys, codes and other ways to sign in are switched off here.";
pub(super) const OWNER: &str =
    "Only the owner of a site can do this, and in the demo you are an editor.";
pub(super) const APPS: &str =
    "AI apps and keys are switched off in the demo, so nothing can connect to this address.";
pub(super) const KEYS: &str =
    "API keys are switched off in the demo, so no program can use this site.";
pub(super) const SHARING: &str =
    "Preview links are switched off in the demo, so no draft can be opened from outside.";
pub(super) const STREAM: &str =
    "The demo keeps no connection open. What others do is on the screen after a few seconds.";
pub(super) const MAIL: &str = "The demo sends no mail.";
pub(super) const AI: &str = "The demo contacts nobody, so there is no AI here.";
pub(super) const IMPORT: &str = "Imports are switched off in the demo.";
pub(crate) const PICTURES_ONLY: &str = "The demo takes pictures only, of up to 5 MB.";
pub(crate) const NO_UPLOADS: &str =
    "Uploads are switched off in the playground. Choose a picture that is already in the library.";
pub(super) const FORMS: &str = "The demo takes no answers to forms.";
pub(super) const UNDECIDED: &str = "This is switched off in the demo.";
const PLAYGROUND_DOOR: &str = "The playground signs you in by itself, so passwords, passkeys, codes and other ways to sign in are switched off here.";
const PLAYGROUND_OWNER: &str =
    "People, roles and site settings that change who can sign in are switched off in the playground.";
const PLAYGROUND_APPS: &str =
    "AI apps and keys are switched off in the playground, so nothing can connect to this address.";
const PLAYGROUND_KEYS: &str =
    "API keys are switched off in the playground, so no program can use this site.";
const PLAYGROUND_SHARING: &str =
    "Preview links are switched off in the playground, so no draft can be opened from outside.";
const PLAYGROUND_STREAM: &str =
    "The playground keeps no connection open. What others do is on the screen after a few seconds.";
const PLAYGROUND_MAIL: &str = "The playground sends no mail. Answers stay in the inbox.";
const PLAYGROUND_AI: &str = "AI edits work with your own key once installed.";
const PLAYGROUND_IMPORT: &str = "Imports are switched off in the playground.";
const PLAYGROUND_UNDECIDED: &str = "This is switched off in the playground.";

/// Demo sentences in the words of the playground.
pub(super) fn playground(msg: &'static str) -> &'static str {
    if msg == DOOR {
        PLAYGROUND_DOOR
    } else if msg == OWNER {
        PLAYGROUND_OWNER
    } else if msg == APPS {
        PLAYGROUND_APPS
    } else if msg == KEYS {
        PLAYGROUND_KEYS
    } else if msg == SHARING {
        PLAYGROUND_SHARING
    } else if msg == STREAM {
        PLAYGROUND_STREAM
    } else if msg == MAIL {
        PLAYGROUND_MAIL
    } else if msg == AI {
        PLAYGROUND_AI
    } else if msg == IMPORT {
        PLAYGROUND_IMPORT
    } else if msg == UNDECIDED {
        PLAYGROUND_UNDECIDED
    } else if msg == PICTURES_ONLY {
        NO_UPLOADS
    } else {
        msg
    }
}

type Words = BTreeMap<String, BTreeMap<String, String>>;

static WORDS: LazyLock<Words> =
    LazyLock::new(|| serde_json::from_str(include_str!("words.json")).expect("words.json"));

/// A language of the editor, as its folder is called.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Language(&'static str);

const LANGUAGES: [Language; 3] = [Language("en"), Language("es"), Language("pt-BR")];

impl Language {
    /// The one that was chosen in the editor, or the first that the browser
    /// asks for and the editor has.
    pub(super) fn of(chosen: Option<&str>, accepts: &str) -> Self {
        let main = |tag: &str| tag.split('-').next().unwrap_or("").to_ascii_lowercase();
        let known = |tag: &str| {
            let tag = main(tag.split(';').next().unwrap_or("").trim());
            LANGUAGES.into_iter().find(|one| main(one.0) == tag)
        };
        let asked = || accepts.split(',').take(8).find_map(known);
        chosen
            .and_then(known)
            .or_else(asked)
            .unwrap_or(LANGUAGES[0])
    }

    fn say(self, key: &'static str) -> &'static str {
        let of = WORDS.get(key);
        of.and_then(|of| of.get(self.0)).map_or(key, String::as_str)
    }

    /// When it is worth trying again. Never "in 0 minutes".
    fn when(self, ms: i64) -> String {
        match ms / 60_000 + i64::from(ms % 60_000 > 0) {
            ..=1 => self.say("soon").into(),
            n => self.say("later").replace("{n}", &n.to_string()),
        }
    }
}

/// Why somebody sees the first page.
pub(super) enum Case {
    /// They want in, so the page presses its button by itself.
    Welcome,
    /// They read what the demo is. `true` when they have a copy.
    About(bool),
    /// The copy they had is gone.
    Again,
    /// There is no place, and it may take so many milliseconds until there is.
    Full(&'static str, i64),
    Refused(&'static str),
    /// Something that does not work in the demo.
    Off(&'static str),
}

pub(super) fn page(case: &Case, language: Language) -> String {
    let say = |key| language.say(key);
    let alert = |text: &str| format!("<p class=\"note\" role=\"alert\">{text}</p>");
    let note = match case {
        Case::Welcome | Case::About(_) => String::new(),
        Case::Again => format!("<p class=\"note\" role=\"status\">{}</p>", say("again")),
        Case::Full(why, wait) => alert(&format!(
            "{} {} {}",
            say(why)
                .split_inclusive(". ")
                .next()
                .unwrap_or_default()
                .trim(),
            language.when(*wait),
            say("own")
        )),
        Case::Refused(why) | Case::Off(why) => alert(say(why)),
    };
    let (label, method, action) = match case {
        Case::Off(_) | Case::About(true) => ("back", "get", "/editor/"),
        Case::Full(..) | Case::Refused(_) => ("retry", "post", PATH),
        _ => ("open", "post", PATH),
    };
    let (label, opening) = (say(label), say("opening"));
    let script = match case {
        Case::Welcome => format!("<script src=\"{SCRIPT_PATH}\" defer></script>\n"),
        _ => String::new(),
    };
    let facts = [
        "alone", "ends", "private", "nobody", "others", "pictures", "editor",
    ];
    let facts: String = facts
        .iter()
        .map(|key| format!("<li>{}</li>\n", say(key)))
        .collect();
    let (title, lead, know, install) = (say("title"), say("lead"), say("know"), say("install"));
    format!(
        r#"<!doctype html>
<html lang="{lang}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<link rel="icon" href="/editor/icon.svg">
<link rel="stylesheet" href="{STYLE_PATH}">
{script}</head>
<body>
<main>
<img src="/editor/icon.svg" alt="" width="40" height="40">
<h1>{title}</h1>
<p class="lead">{lead}</p>
{note}
<form method="{method}" action="{action}"><button data-busy="{opening}">{label}</button></form>
<p class="install"><a href="{INSTALL}">{install}</a></p>
<h2>{know}</h2>
<ul>
{facts}</ul>
</main>
</body>
</html>
"#,
        lang = language.0
    )
}

/// Press the button, so that one click on another site is enough. Without the
/// script the button is there. A program that only follows links makes no copy.
pub(super) const SCRIPT: &str = r#"const form = document.forms[0];
const button = form.querySelector('button');
form.addEventListener('submit', () => {
  button.textContent = button.dataset.busy;
  button.disabled = true;
});
form.requestSubmit();
"#;

pub(super) const STYLE: &str = r#":root{color-scheme:light dark;--ink:#18181b;--muted:#62626b;--bg:#fafafa;--surface:#fff;--line:#e4e4e7;--accent:#aa361b;--on-accent:#fff}
@media (prefers-color-scheme:dark){:root{--ink:#f4f4f5;--muted:#a9a9b2;--bg:#18181b;--surface:#27272a;--line:#3f3f46;--accent:#ff7a5c;--on-accent:#18181b}}
*{box-sizing:border-box}
body{margin:0;min-height:100vh;display:grid;place-items:center;padding:24px;background:var(--bg);color:var(--ink);font:400 1rem/1.5 "Helvetica Neue",Arial,sans-serif}
main{width:100%;max-width:34rem;padding:32px;background:var(--surface);border:1px solid var(--line);border-radius:12px}
h1{margin:16px 0 8px;font-size:2rem;line-height:1.25;letter-spacing:-.035em}
h2{margin:32px 0 8px;font-size:1rem}
p{margin:0 0 16px}
.lead{font-size:1.125rem}
li{color:var(--muted);font-size:.875rem}
.install{margin:16px 0 0;text-align:center}
a{color:var(--accent)}
a:focus-visible{outline:3px solid var(--ink);outline-offset:2px}
.note{padding:12px 16px;border:1px solid var(--line);border-left:3px solid var(--accent);border-radius:6px}
ul{margin:0;padding-left:20px}
li{margin:6px 0}
button{width:100%;min-height:48px;padding:12px 24px;border:0;border-radius:8px;background:var(--accent);color:var(--on-accent);font:inherit;font-weight:500;cursor:pointer}
button:hover{opacity:.92}
button:disabled{opacity:.7;cursor:progress}
button:focus-visible{outline:3px solid var(--ink);outline-offset:2px}
@media (max-width:30rem){body{padding:0;place-items:stretch}main{border:0;border-radius:0;padding:24px}}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_word_is_there_in_every_language() {
        for (key, of) in WORDS.iter() {
            let have: Vec<_> = of.keys().map(String::as_str).collect();
            assert_eq!(have, ["en", "es", "pt-BR"], "{key}");
            assert!(of.values().all(|text| !text.is_empty()), "{key}");
            let holes = |text: &String| text.matches("{n}").count();
            assert!(of.values().all(|text| holes(text) == holes(&of["en"])));
        }
        // A sentence that the editor has as well is the same there.
        for language in ["es", "pt-BR"] {
            let file = format!(
                "{}/../../editor/src/words/{language}/server.json",
                env!("CARGO_MANIFEST_DIR")
            );
            let editor: BTreeMap<String, String> =
                serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
            for (key, of) in WORDS.iter().filter(|(key, _)| key.contains(' ')) {
                assert_eq!(*key, of["en"]);
                assert_eq!(editor.get(key), Some(&of[language]), "{key}");
            }
        }
    }

    #[test]
    fn the_page_says_everything_in_the_language_of_the_visitor() {
        let of = |chosen, accepts| Language::of(chosen, accepts).0;
        assert_eq!(of(None, "de-DE,pt;q=0.8,en;q=0.5"), "pt-BR");
        assert_eq!(of(None, "es-419"), "es");
        assert_eq!(of(Some("es"), "en"), "es");
        assert_eq!(of(Some("<b>"), "xx"), "en");
        assert_eq!(of(None, ""), "en");
        // Each case, with its words: none is a key.
        let whys = [
            FULL,
            TOO_MANY,
            FAILED,
            TOO_FAST,
            NO_ROOM,
            NO_SHARE,
            OVER,
            DOOR,
            OWNER,
            APPS,
            KEYS,
            SHARING,
            STREAM,
            MAIL,
            AI,
            IMPORT,
            PICTURES_ONLY,
            FORMS,
            UNDECIDED,
        ];
        let mut cases = vec![Case::Welcome, Case::About(true), Case::Again];
        cases.extend(whys.map(Case::Off));
        cases.push(Case::Full(FULL, 60_001));
        for case in &cases {
            let portuguese = page(case, Language("pt-BR"));
            for word in WORDS.keys().filter(|key| key.contains(' ')) {
                assert!(!portuguese.contains(word.as_str()), "{word}");
            }
        }
        let full = page(&Case::Full(FULL, 60_001), LANGUAGES[0]);
        assert!(
            full.contains("The demo is full at the moment. Try again in about 2 minutes."),
            "{full}"
        );
        assert!(page(&Case::Full(TOO_MANY, 0), LANGUAGES[0])
            .contains("from your network. Try again in a minute."));
    }

    /// Only somebody who comes for the first time gets a copy without a click.
    #[test]
    fn the_page_presses_its_button_once() {
        let scripted = |case| page(&case, LANGUAGES[0]).contains("<script");
        assert!(scripted(Case::Welcome));
        for case in [
            Case::Again,
            Case::About(false),
            Case::Full(FULL, 0),
            Case::Refused(FAILED),
            Case::Off(AI),
        ] {
            assert!(!scripted(case));
        }
    }
}
