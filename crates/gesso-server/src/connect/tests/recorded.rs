//! `recorded.txt`: calls of an app with the answers it gets, on the starter
//! "Blog" and with people who keep, discard and write in between. Both
//! generations of the protocol have to give the same.
//!
//! What is new on every site has a number in the file: `#r3` is the third
//! block that an answer named, `ch_2` the second change, `media/f1` the first
//! file. `GESSO_RECORD=1 cargo test -p gesso-server recorded` writes the
//! answers anew. Read the difference before you commit it.

use super::*;
use crate::auth::AuthUser;
use crate::suggest::decide::Kept;
use crate::suggest::tests::Bench;
use gesso_core::changes::Op;
use gesso_core::roles::Role;
use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::PathBuf;

const ASK: &str = ">>> ";
const TOLD: &str = "<<< ";

fn file() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/connect/tests/recorded.txt")
}

/// Names that are new on every site, with those they have in the file.
#[derive(Default)]
struct Names {
    /// By the real name.
    known: BTreeMap<String, String>,
    counts: BTreeMap<&'static str, usize>,
}

impl Names {
    fn note(&mut self, kind: &'static str, name: &str) {
        if !self.known.contains_key(name) {
            let count = self.counts.entry(kind).or_default();
            *count += 1;
            self.known.insert(name.to_owned(), format!("{kind}{count}"));
        }
    }

    /// Every word of `text` that begins with one of these, or stands in the
    /// place of a block, gets its number.
    fn put(&mut self, text: &str) -> String {
        let end = |c: char| !(c.is_ascii_alphanumeric() || c == '_');
        let word = |text: &str| text[..text.find(end).unwrap_or(text.len())].to_owned();
        let mut out = String::new();
        let mut rest = text;
        while let Some(at) = rest.find(['[', '#', 'c', 'm', '/']) {
            out.push_str(&rest[..at]);
            rest = &rest[at..];
            let alone = !out.ends_with(|c: char| c.is_ascii_alphanumeric());
            let (before, kind) = [("[", "r"), ("#", "r"), ("ch_", "ch_"), ("media/", "f")]
                .into_iter()
                .find(|(before, _)| rest.starts_with(before) && (alone || *before == "#"))
                .unwrap_or_default();
            let name = word(&rest[before.len()..]);
            let real = match kind {
                "r" => (4..=8).contains(&name.len()) && self.is_ref(&name, rest, before),
                "ch_" => name.len() == 8,
                "f" => name.len() >= 6 && name.chars().all(|c| c.is_ascii_hexdigit()),
                _ => false,
            };
            if real {
                let key = match kind {
                    "ch_" => format!("ch_{name}"),
                    _ => name.clone(),
                };
                self.note(kind, &key);
                out.push_str(before.trim_end_matches("ch_"));
                out.push_str(&self.known[&key]);
                rest = &rest[before.len() + name.len()..];
            } else {
                let first = rest.chars().next().map_or(1, char::len_utf8);
                out.push_str(&rest[..first]);
                rest = &rest[first..];
            }
        }
        out.push_str(rest);
        out
    }

    /// `[k2p6]` begins a line of an outline. `#k2p6` counts once it was in one.
    fn is_ref(&self, name: &str, rest: &str, before: &str) -> bool {
        let known = self
            .known
            .get(name)
            .is_some_and(|name| name.starts_with('r'));
        // Names of fields stand in the same place.
        let field = [
            "title",
            "slug",
            "description",
            "summary",
            "cover",
            "author",
            "tags",
            "body",
            "name",
            "role",
            "photo",
            "menu",
            "redirect",
        ];
        let mixed = !field.contains(&name);
        known || (before == "[" && mixed && rest[before.len() + name.len()..].starts_with(']'))
    }

    /// The other way round, for a question.
    fn fill(&self, text: &str) -> String {
        let place = regex::Regex::new(r"(#|media/|\b)(r\d+|f\d+|ch_\d+)\b").unwrap();
        let filled = place.replace_all(text, |found: &regex::Captures<'_>| {
            let known = self.known.iter().find(|(_, name)| **name == found[2]);
            format!("{}{}", &found[1], known.map_or(&found[2], |(real, _)| real))
        });
        filled.into_owned()
    }
}

/// Entries made in the same moment come in any order.
fn sorted(text: &str) -> String {
    let mut lines: Vec<&str> = text.split('\n').collect();
    let end = lines.iter().position(|line| line.starts_with(['[', 'N']));
    lines[..end.unwrap_or(0)].sort_unstable();
    lines.join("\n")
}

/// Moments, which are never the same.
fn timeless(text: &str) -> String {
    let months = "Jan|Feb|Mar|Apr|May|June?|July?|Aug|Sept?|Oct|Nov|Dec";
    let moment = format!(r"\d{{1,2}} ({months})[a-z]* 20\d\d(, \d{{1,2}}:\d\d)?");
    let text = regex::Regex::new(&moment)
        .unwrap()
        .replace_all(text, "DATE");
    let cursor = regex::Regex::new(r#"after: "[^"]+""#).unwrap();
    cursor.replace_all(&text, "after: CURSOR").into_owned()
}

/// What people do in between.
async fn person(bench: &Bench, ben: &AuthUser, words: &str, names: &mut Names) {
    let words = names.fill(words);
    let parts: Vec<&str> = words.splitn(3, ' ').collect();
    match parts[..] {
        ["keeps", id] => {
            let kept = bench.keep(id, &BTreeMap::new()).await;
            assert!(matches!(kept, Kept::Done(_)), "{words}");
        }
        ["writes", at, said] => {
            let (address, block) = at.split_once('#').unwrap();
            let target = bench.target(address).await;
            let op = Op::Set {
                id: bench.block(&target, block).await,
                prop: "text".into(),
                value: json!(said),
            };
            bench.person_writes(ben, &target, vec![op]).await;
        }
        ["formats", at, html] => {
            let (address, block) = at.split_once('#').unwrap();
            let target = bench.target(address).await;
            let id = bench.block(&target, block).await;
            let set = |prop: &str, value: Value| Op::Set {
                id: id.clone(),
                prop: prop.into(),
                value,
            };
            let patch = vec![set("rich", json!(true)), set("text", json!(html))];
            bench.person_writes(ben, &target, patch).await;
        }
        ["publishes", at] => bench.go_live(at).await,
        ["uploads", name] => {
            let address = bench.picture(name, "").await;
            names.note("f", address.strip_prefix("media/").unwrap());
        }
        _ => panic!("{words}"),
    }
}

async fn replay(modern_one: bool) -> String {
    let bench = Bench::with("blog").await;
    let ben = bench.colleague("Ben", Role::Editor).await;
    let key = key_on(&bench.app, &bench.site, &bench.owner.id, Level::Publish).await;
    // More than an app may ask in a minute.
    let limits = json!({ "perMinute": 600, "perDay": 1000, "edits": 100, "kilobytes": 256 });
    bench.owner.put("/connect/limits", limits).await.expect(200);
    let mut names = Names::default();
    let recorded = std::fs::read_to_string(file()).unwrap();
    let mut out = String::new();
    for line in recorded.lines().filter(|line| line.starts_with(ASK)) {
        let asked = &line[ASK.len()..];
        let _ = writeln!(out, "{line}");
        if let Some(words) = asked.strip_prefix("a person ") {
            // Something before went another way than the file says.
            let lost = names
                .fill(words)
                .split(' ')
                .any(|word| word.starts_with("ch_") && word.len() < 11);
            assert!(!lost, "{out}");
            person(&bench, &ben, words, &mut names).await;
            out.push('\n');
            continue;
        }
        let (tool, arguments) = asked.split_once(' ').unwrap();
        let arguments = names.fill(arguments);
        let arguments: Value = serde_json::from_str(&arguments).expect(asked);
        let params = json!({ "name": tool, "arguments": arguments });
        let request = match modern_one {
            true => modern(&key, "tools/call", params),
            false => {
                let message =
                    json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": params });
                let mut request = legacy(&key, message);
                let version = "2025-11-25".parse().unwrap();
                request
                    .headers_mut()
                    .insert("mcp-protocol-version", version);
                request
            }
        };
        let reply = bench.app.send(request).await.expect(200).json();
        let result = &reply["result"];
        let text = result["content"][0]["text"].as_str().expect(asked);
        let refused = result["isError"] == true;
        if refused {
            // A code, and that nothing happened.
            let code = text.split_once(": ").expect(text).0;
            assert!(
                code.chars().all(|c| c.is_ascii_lowercase() || c == '_'),
                "{text}"
            );
            assert!(text.ends_with("Nothing was changed."), "{text}");
        }
        let text = match tool {
            "find_content" => sorted(text),
            _ => text.to_owned(),
        };
        let text = names.put(&timeless(&text));
        let facts = match &result["structuredContent"] {
            Value::Null => String::new(),
            facts => names.put(&format!(" {facts}")),
        };
        let state = if refused { "refused" } else { "ok" };
        let _ = writeln!(out, "{TOLD}{state}{facts}\n{text}\n");
    }
    out
}

#[tokio::test]
async fn recorded_calls_get_the_recorded_answers() {
    let first = replay(true).await;
    if std::env::var_os("GESSO_RECORD").is_some() {
        std::fs::write(file(), &first).unwrap();
    }
    let recorded = std::fs::read_to_string(file()).unwrap();
    compare(&recorded, &first);
    compare(&recorded, &replay(false).await);

    let asked = recorded.lines().filter(|line| line.starts_with(ASK));
    let calls = asked.filter(|line| !line.contains("a person ")).count();
    assert!(calls >= 60, "{calls} calls");
    for tool in TOOLS {
        assert!(
            recorded.contains(&format!("{ASK}{} ", tool.name)),
            "{}",
            tool.name
        );
    }
    for code in [
        "ref_not_found",
        "changed_since",
        "text_not_found",
        "unknown_kind",
        "value_refused",
        "unknown_field",
        "would_lose",
        "needs_person",
    ] {
        assert!(recorded.contains(&format!("\n{code}: ")), "{code}");
    }
}

#[track_caller]
fn compare(recorded: &str, now: &str) {
    for (number, (was, is)) in recorded.lines().zip(now.lines()).enumerate() {
        assert_eq!(was, is, "line {}", number + 1);
    }
    assert_eq!(recorded.lines().count(), now.lines().count());
}
