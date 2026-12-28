//! Folders of Markdown files, as Hugo, Jekyll, Astro, Eleventy and note apps
//! keep them.

mod convert;
mod front;
mod site;
mod text;

/// The settings of a Markdown file and its text, for tests of what writes one.
#[cfg(test)]
pub(crate) fn front_of(text: &str) -> (serde_json::Map<String, serde_json::Value>, &str) {
    let front = front::split(text);
    assert!(!front.repaired, "{text}");
    (front.values, front.body)
}

pub use site::is_markdown;
pub use text::to_html;

use super::assets::Assets;
use super::build::Budget;
use super::bundle::ImportBundle;
use super::decode::Utf8Reader;
use super::notes::NoteKind;
use super::zip::{Entry, Index};
use super::{Limits, ParseError};
use site::{File, Site};
use std::collections::BTreeMap;
use std::io::{Read, Seek};

/// Read every text file of an archive.
pub fn read_folder<R: Read + Seek>(
    index: &mut Index<R>,
    limits: &Limits,
    budget: &mut Budget,
    assets: Assets,
) -> Result<ImportBundle, ParseError> {
    let entries: Vec<Entry> = index.entries().to_vec();
    let root = common_root(entries.iter().map(|e| e.path.as_str()));
    let paths: Vec<&str> = entries.iter().map(|e| &e.path[root.len()..]).collect();
    let mut configs = BTreeMap::new();
    for (i, path) in paths.iter().enumerate() {
        if site::is_config(path) {
            configs.insert((*path).to_owned(), read_text(index, i, limits)?.0);
        }
    }
    let site = Site::detect(&paths, &configs);
    let mut files = Vec::new();
    let mut assets = assets;
    for (i, path) in paths.iter().enumerate() {
        if !is_markdown(path) {
            continue;
        }
        let Some(file) = site.place(path) else {
            continue;
        };
        budget.item()?;
        let (text, repaired) = read_text(index, i, limits)?;
        budget.text(text.len())?;
        files.push(with_text(file, &text, repaired, &mut assets));
    }
    let known = paths
        .iter()
        .map(|p| (p.to_lowercase(), format!("{root}{p}")));
    assets.files().paths = known.filter(|(p, _)| !is_markdown(p)).collect();
    assets.files().roots = site.roots();
    convert::convert(site, files, limits, budget, assets)
}

/// Read a single file.
pub fn read_file<R: Read>(
    name: &str,
    input: R,
    limits: &Limits,
    budget: &mut Budget,
    assets: Assets,
) -> Result<ImportBundle, ParseError> {
    let mut text = String::new();
    let mut reader = Utf8Reader::new(input, limits.max_text as u64);
    reader
        .read_to_string(&mut text)
        .map_err(|e| ParseError::from_io(&e))?;
    let name = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let name = if is_markdown(name) { name } else { "page.md" };
    let site = Site::detect(&[name], &BTreeMap::new());
    let mut assets = assets;
    let file = File {
        path: name.to_owned(),
        stem: name.rsplit_once('.').map_or(name, |n| n.0).to_owned(),
        ..File::default()
    };
    let file = site.place(name).unwrap_or(file);
    let file = with_text(file, &text, reader.repaired(), &mut assets);
    convert::convert(site, vec![file], limits, budget, assets)
}

fn read_text<R: Read + Seek>(
    index: &mut Index<R>,
    i: usize,
    limits: &Limits,
) -> Result<(String, bool), ParseError> {
    let bytes = index
        .read(i, limits.max_text as u64)
        .map_err(ParseError::Zip)?;
    let mut text = String::new();
    let mut reader = Utf8Reader::new(bytes.as_slice(), limits.max_text as u64);
    reader
        .read_to_string(&mut text)
        .map_err(|e| ParseError::from_io(&e))?;
    Ok((text, reader.repaired()))
}

fn with_text(mut file: File, text: &str, repaired: bool, assets: &mut Assets) -> File {
    let front = front::split(text);
    let mut note = |name: &str, detail: &str| {
        let origin = super::Origin {
            collection: String::new(),
            id: file.path.clone(),
            title: file.path.clone(),
        };
        assets
            .notes
            .add(NoteKind::File, name, detail, Some(&origin));
    };
    if front.repaired {
        note(
            "front matter",
            "The settings at the top have a mistake. They were read line by line, please check them.",
        );
    }
    if repaired {
        note(
            "encoding",
            "Some characters were not valid UTF-8 and were read as Windows-1252.",
        );
    }
    front.body.clone_into(&mut file.body);
    file.front = front.values;
    file
}

/// The folder everything is in: GitHub and most archivers add one.
fn common_root<'a>(mut paths: impl Iterator<Item = &'a str>) -> String {
    let Some(root) = paths.next().and_then(|p| p.split_once('/')).map(|(r, _)| r) else {
        return String::new();
    };
    let root = format!("{root}/");
    // `posts/a.md` alone does say where it belongs.
    let is_content = Site::is_articles(root.trim_end_matches('/'))
        || root.starts_with('_')
        || root == "content/"
        || root == "src/";
    match !is_content && paths.all(|p| p.starts_with(&root)) {
        true => root,
        false => String::new(),
    }
}
