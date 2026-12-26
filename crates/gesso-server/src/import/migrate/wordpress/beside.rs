//! Files that people put into an archive beside the exports: forms of Gravity
//! Forms, the `theme.json` of a block theme, and lists of redirects.

use super::{forms, Export};
use crate::import::migrate::csv::Reader;
use crate::import::migrate::decode::Utf8Reader;
use crate::import::migrate::{Limits, ParseError};
use crate::import::zip::Index;
use serde_json::Value;
use std::io::{Read, Seek};

/// No file of settings is larger, and nobody has more of them.
const MAX_BYTES: u64 = 8 * 1024 * 1024;
const MAX_FILES: usize = 2_000;
/// What is kept of all of them together.
const MAX_ALL: usize = 16 * 1024 * 1024;
const MAX_LINES: usize = 20_000;

/// An old address and where somebody sent it at the old site.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lead {
    pub from: String,
    pub to: String,
}

enum Found {
    Gravity(Vec<Value>),
    Theme(Value),
    Leads { all: Vec<Lead>, left_out: usize },
}

/// Each with the folder it is in.
#[derive(Default)]
pub struct Beside(Vec<(String, Found)>);

pub fn folder(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

impl Beside {
    pub fn read<R: Read + Seek>(
        index: &mut Index<R>,
        names: &[String],
    ) -> Result<Self, ParseError> {
        let mut out = Vec::new();
        let mut left = MAX_ALL;
        for (i, name) in names.iter().enumerate() {
            if out.len() >= MAX_FILES {
                break;
            }
            let lower = name.to_lowercase();
            let is_json = lower.ends_with(".json");
            if !is_json && !lower.ends_with(".csv") {
                continue;
            }
            let mut bytes = Vec::new();
            let input = index.reader(i).map_err(ParseError::Zip)?;
            let read = input.take(MAX_BYTES + 1).read_to_end(&mut bytes);
            // A damaged file beside the export does not stop the import.
            if read.is_err() || bytes.len() as u64 > MAX_BYTES {
                continue;
            }
            let found = match is_json {
                true => json(&lower, &bytes),
                false => leads(&bytes),
            };
            let Some(found) = found else { continue };
            match left.checked_sub(bytes.len()) {
                Some(rest) => left = rest,
                None => continue,
            }
            out.push((folder(name).to_owned(), found));
        }
        Ok(Self(out))
    }

    /// Hand over what is in the same folder as the export, or in none.
    pub fn give(&self, export: &mut Export, at: &str) {
        let near = self.0.iter().filter(|(folder, _)| {
            folder == at
                || folder.is_empty()
                || at.is_empty()
                || folder.starts_with(&format!("{at}/"))
        });
        for (_, found) in near {
            match found {
                Found::Gravity(all) => export.gravity.extend(all.iter().cloned()),
                Found::Theme(json) => export.theme_json.push(json.clone()),
                Found::Leads { all, left_out } => {
                    export.leads.extend(all.iter().cloned());
                    export.unread_leads += left_out;
                }
            }
        }
    }
}

fn json(name: &str, bytes: &[u8]) -> Option<Found> {
    let mut text = String::new();
    Utf8Reader::new(bytes, MAX_BYTES)
        .read_to_string(&mut text)
        .ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    if name.ends_with("theme.json") {
        return Some(Found::Theme(value));
    }
    let forms = forms::gravity_export(value);
    (!forms.is_empty()).then_some(Found::Gravity(forms))
}

/// The lists of Redirection, Yoast SEO and Rank Math. Rules that are patterns
/// are counted and left out: they would catch addresses of the new site.
fn leads(bytes: &[u8]) -> Option<Found> {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(4_096)]).into_owned();
    let mut reader = Reader::new(bytes, &head, &Limits::default());
    let first = reader.next().ok()??;
    let names: Vec<String> = first
        .cells
        .iter()
        .map(|c| c.trim().trim_matches('"').to_lowercase())
        .collect();
    let at = |known: &[&str]| names.iter().position(|n| known.contains(&n.as_str()));
    let from = at(&[
        "source",
        "source url",
        "origin",
        "from",
        "old url",
        "old address",
    ])?;
    let to = at(&[
        "target",
        "target url",
        "destination",
        "to",
        "new url",
        "new address",
    ])?;
    let pattern = at(&["regex", "format", "matching", "comparison"]);
    let state = at(&["status"]);
    let mut all = Vec::new();
    let mut left_out = 0;
    while let Ok(Some(record)) = reader.next() {
        let cell = |i: usize| record.cells.get(i).map_or("", |c| c.trim());
        let rule = pattern.map_or("", cell).to_lowercase();
        let is_off = state.is_some_and(|i| {
            matches!(
                cell(i).to_lowercase().as_str(),
                "disabled" | "inactive" | "trashed"
            )
        });
        if is_off || cell(from).is_empty() {
            continue;
        }
        let is_plain = matches!(
            rule.as_str(),
            "" | "0" | "plain" | "exact" | "false" | "url"
        );
        if !is_plain || cell(to).is_empty() || all.len() >= MAX_LINES {
            left_out += 1;
            continue;
        }
        all.push(Lead {
            from: cell(from).to_owned(),
            to: cell(to).to_owned(),
        });
    }
    Some(Found::Leads { all, left_out })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_of_three_plugins_are_read() {
        for (csv, count, out) in [
            ("source,target,regex,code,type,hits,title,status\n/old,/new/,0,301,url,3,,enabled\n^/a(.*)$,/b$1,1,301,url,0,,enabled\n", 1, 1),
            ("Origin,Target,Type,Format\n/old,new,301,plain\ngone,,410,plain\n", 1, 1),
            ("id,source,matching,destination,type,category,status,ignore\n1,old,exact,https://a.example/new/,301,,active,\n2,x,contains,/y,301,,active,\n3,z,exact,/y,301,,inactive,\n", 1, 1),
        ] {
            let Some(Found::Leads { all, left_out }) = leads(csv.as_bytes()) else {
                panic!("{csv}");
            };
            assert_eq!((all.len(), left_out), (count, out), "{csv}");
            assert!(all[0].from.ends_with("old"));
        }
        assert!(leads(b"name,price\nRye,4\n").is_none());
    }
}
