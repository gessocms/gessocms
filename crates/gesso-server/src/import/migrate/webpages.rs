//! A zip of web pages. Every page becomes blocks and keeps its look as far as
//! the design tools reach; tables next to the pages become collections.

use super::super::css::{self, RuleIndex, MAX_RULES};
use super::super::html::{self, Element};
use super::super::report::{Warning, WarningKind, Warnings};
use super::assets::{is_document, Assets};
use super::build::{some, Budget, Parts};
use super::bundle::*;
use super::decode::Utf8Reader;
use super::notes::{NoteKind, Notes, Origin};
use super::slug::{is_path, slugify, Taken};
use super::tables::Tables;
use super::{head_text, rewrite, Change, Limits, ParseError};
use crate::import::zip::{top_folder, Index};
use gesso_core::content::Node;
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::{Read, Seek};

/// Blocks take far more memory than the HTML they come from.
const MAX_HTML: usize = 32 * 1024 * 1024;
const MAX_PAGES: usize = 2000;

struct File {
    /// Position in the archive.
    at: usize,
    /// As stored, below the top folder.
    path: String,
}

pub fn read<R: Read + Seek>(
    index: &mut Index<R>,
    limits: &Limits,
    budget: &mut Budget,
    mut assets: Assets,
) -> Result<ImportBundle, ParseError> {
    let names: Vec<String> = index.entries().iter().map(|e| e.path.clone()).collect();
    let top = top_folder(names.iter().map(String::as_str)).to_owned();
    let files: BTreeMap<String, File> = names
        .iter()
        .enumerate()
        .filter_map(|(at, name)| {
            let path = name.strip_prefix(&top)?.to_owned();
            Some((path.to_lowercase(), File { at, path }))
        })
        .collect();

    let tables = tables(index, &files, limits, budget, assets.site().cloned())?;
    let mut pages = Vec::new();
    let mut paths = BTreeMap::new();
    let mut taken = Taken::default();
    let mut size = 0;
    for (key, file) in &files {
        if !is_page(key) {
            continue;
        }
        if pages.len() >= MAX_PAGES {
            return Err(ParseError::TooLarge("number of pages"));
        }
        let html = text(index, file, &mut size)?;
        let path = page_path(key);
        let path = match path.is_empty() && !taken.reserve("") {
            true => taken.unique("home"),
            false if path.is_empty() => path,
            false => taken.unique(&path),
        };
        paths.insert(key.clone(), path.clone());
        pages.push((key, file, path, html));
    }

    let archive = assets.files();
    archive.paths = files
        .iter()
        .map(|(key, file)| (key.clone(), names[file.at].clone()))
        .collect();
    archive.roots = vec![String::new()];
    // By path in the archive, for what the pages show and link to.
    let mut media = BTreeMap::new();
    for (key, file) in files.iter().filter(|(key, _)| is_document(key)) {
        if let Some(known) = assets.library(&format!("/{}", encode(&file.path)), "", "", "") {
            media.insert(key.clone(), known);
        }
    }

    let mut sheets = BTreeMap::new();
    let mut rules = MAX_RULES;
    for (key, file) in files.iter().filter(|(key, _)| key.ends_with(".css")) {
        let css = text(index, file, &mut size)?;
        let mut warnings = Warnings::default();
        let sheet = css::parse_sheet(&css, key, &mut warnings, &mut rules);
        sheets.insert(key.clone(), sheet);
        let origin = Origin {
            collection: String::new(),
            id: file.path.clone(),
            title: file.path.clone(),
        };
        note(&mut assets.notes, warnings, &origin);
    }

    let mut parts = Parts::new(Format::Html);
    parts.site.url = assets
        .site()
        .map(|u| u.as_str().trim_end_matches('/').to_owned());
    let (mut blank, all) = (0, pages.len());
    for (position, (key, file, path, html)) in pages.into_iter().enumerate() {
        budget.item()?;
        let root = html::parse_document(&html);
        let mut warnings = Warnings::default();
        let sheet = styles(key, &root, &sheets, &mut warnings);
        let mapped = html::map_parsed(key, &root, &sheet, &media, &paths, &mut warnings);
        let origin = Origin {
            collection: String::new(),
            id: file.path.clone(),
            title: mapped.title.clone(),
        };
        let old_address = old_address(&file.path);
        assets.begin(origin.clone(), Some(&old_address));
        note(&mut assets.notes, warnings, &origin);
        if mapped.is_blank {
            let detail =
                "The page is empty until a program writes it in the browser. It was left out.";
            assets
                .notes
                .add(NoteKind::File, &file.path, detail, Some(&origin));
            blank += 1;
            continue;
        }
        let mut layout = Layout {
            tree: mapped.tree,
            extras: mapped.extras,
        };
        settle(&mut layout, &mut assets);
        if path.is_empty() {
            parts.site.title = mapped.title.clone();
        }
        // Many servers answer without the ending, and links here do too.
        parts.redirects.push(Redirect {
            from: served(&path),
            to: Target::Page(path.clone()),
        });
        parts.pages.push(BundlePage {
            id: file.path.clone(),
            path,
            title: mapped.title,
            status: Status::Published,
            seo: SeoFields {
                description: html::description(&root).and_then(|d| some(&d)),
                ..SeoFields::default()
            },
            layout: Some(layout),
            old_address: Some(old_address),
            position: position as i64,
            ..BundlePage::default()
        });
    }
    if blank == all && tables.is_none() {
        return Err(ParseError::Blank);
    }
    let mut bundle = match tables {
        Some(tables) => {
            parts.collections = tables.collections;
            let mut bundle = parts.finish(assets)?;
            bundle.notes.extend(tables.notes);
            let known = |m: &MediaItem| bundle.media.iter().any(|b| b.key == m.key);
            let more: Vec<_> = tables.media.into_iter().filter(|m| !known(m)).collect();
            bundle.media.extend(more);
            bundle
        }
        None => parts.finish(assets)?,
    };
    bundle.media.sort_by(|a, b| a.key.cmp(&b.key));
    Ok(bundle)
}

fn is_page(path: &str) -> bool {
    path.ends_with(".html") || path.ends_with(".htm")
}

/// A text file, repaired where it is not UTF-8.
fn text<R: Read + Seek>(
    index: &mut Index<R>,
    file: &File,
    size: &mut usize,
) -> Result<String, ParseError> {
    let left = MAX_HTML.saturating_sub(*size) as u64;
    let bytes = index.read(file.at, left).map_err(|e| match e {
        super::ZipError::TooLarge => ParseError::TooLarge("text of the pages"),
        e => ParseError::Zip(e),
    })?;
    *size += bytes.len();
    let mut text = String::new();
    Utf8Reader::new(&bytes[..], u64::MAX)
        .read_to_string(&mut text)
        .map_err(|e| ParseError::from_io(&e))?;
    Ok(text)
}

/// CSV files, and JSON where a site keeps its data.
fn tables<R: Read + Seek>(
    index: &mut Index<R>,
    files: &BTreeMap<String, File>,
    limits: &Limits,
    budget: &mut Budget,
    site: Option<url::Url>,
) -> Result<Option<ImportBundle>, ParseError> {
    let mut assets = Assets::new(site, limits);
    let mut tables = Tables::default();
    for (key, file) in files {
        let is_json =
            key.ends_with(".json") && (key.contains("collection") || key.starts_with("data/"));
        if !is_json && !key.ends_with(".csv") {
            continue;
        }
        let bytes = index
            .read(file.at, limits.max_text as u64)
            .map_err(ParseError::Zip)?;
        let read = if is_json {
            tables.read_json(&file.path, &bytes[..], limits, budget)
        } else {
            let head = head_text(&bytes[..bytes.len().min(4096)]);
            tables.read_csv(&file.path, &head, &bytes[..], limits, budget, &mut assets)
        };
        match read {
            Ok(()) => {}
            Err(e @ ParseError::TooLarge(_)) => return Err(e),
            Err(e) => {
                let detail = format!("The table was left out. {e}");
                assets.notes.add(NoteKind::File, &file.path, &detail, None);
            }
        }
    }
    match tables.convert(limits, budget, assets) {
        Ok(bundle) => Ok(Some(bundle)),
        Err(ParseError::Empty) => Ok(None),
        Err(e) => Err(e),
    }
}

fn styles(
    page: &str,
    root: &Element,
    sheets: &BTreeMap<String, RuleIndex>,
    warnings: &mut Warnings,
) -> RuleIndex {
    let mut budget = MAX_RULES;
    let mut all = RuleIndex::default();
    for href in html::stylesheet_hrefs_from(root) {
        if html::is_remote(&href) {
            warnings.push(Warning::css(page, format!("{href} is on another server")));
            continue;
        }
        let local = html::resolve_local(page, &href);
        if let Some(sheet) = local.and_then(|l| sheets.get(&l)) {
            all.extend_from(sheet, &mut budget);
        }
    }
    for sheet in html::inline_stylesheets_from(root) {
        let sheet = css::parse_sheet(&sheet, page, warnings, &mut budget);
        all.extend_from(&sheet, &mut budget);
    }
    all
}

/// Files on other servers are recorded like those in the archive, and links
/// with the full address of the old site lead inside.
fn settle(layout: &mut Layout, assets: &mut Assets) {
    let is_web = |s: &str| s.starts_with("http://") || s.starts_with("https://");
    for props in layout.extras.values_mut() {
        let text = |props: &serde_json::Map<String, Value>, key: &str| {
            props.get(key).and_then(Value::as_str).map(str::to_owned)
        };
        let alt = text(props, "alt").unwrap_or_default();
        if let Some(src) = text(props, "src") {
            if !is_web(&src) {
                assets.describe(&src, &alt);
            } else if let Some(key) = assets.media(&src, &alt, "") {
                props.insert("src".into(), key.into());
            }
        }
        if let Some(href) = text(props, "href").filter(|h| is_web(h)) {
            if let Some(link) = assets.link(&href) {
                props.insert("href".into(), link.into());
            }
        }
    }
    fn links(node: &mut Node, assets: &mut Assets, is_web: &dyn Fn(&str) -> bool) {
        if let Some(text) = node.text.as_mut().filter(|t| t.contains("<a ")) {
            let mut link = |href: &str| match is_web(href) {
                true => assets.link(href).map_or(Change::Keep, Change::To),
                false => Change::Keep,
            };
            *text = rewrite(text, &mut link, &mut |_| Change::Keep);
        }
        for child in &mut node.children {
            links(child, assets, is_web);
        }
    }
    links(&mut layout.tree, assets, &is_web);
}

fn note(notes: &mut Notes, warnings: Warnings, origin: &Origin) {
    for warning in warnings.finish() {
        let name = warning.detail.as_str();
        let (kind, detail) = match warning.kind {
            WarningKind::Element => (
                NoteKind::Element,
                "There is no block for this element. Its content stays where it has any.",
            ),
            WarningKind::Css => (NoteKind::Style, "This style could not be taken over."),
            WarningKind::Asset => (NoteKind::Media, "This file is not in the archive."),
            WarningKind::Remote => (NoteKind::Media, "This address cannot be used."),
            WarningKind::Link => (
                NoteKind::Reference,
                "The link leads to a page that is not in the archive.",
            ),
            WarningKind::Script => (
                NoteKind::Element,
                "Only a program in the browser shows this. It was left out.",
            ),
            WarningKind::Collection => (NoteKind::File, "Not everything could be read."),
        };
        notes.add(kind, name, detail, Some(origin));
    }
}

/// `docs/about.html` → `docs/about`, `docs/index.html` → `docs`.
fn page_path(key: &str) -> String {
    let stem = key.rsplit_once('.').map_or(key, |(stem, _)| stem);
    let stem = match stem.strip_suffix("index") {
        Some("") => return String::new(),
        Some(dir) if dir.ends_with('/') => dir.trim_end_matches('/'),
        _ => stem,
    };
    let parts: Vec<String> = stem
        .split('/')
        .map(slugify)
        .filter(|part| !part.is_empty())
        .collect();
    let path = parts.join("/");
    if is_path(&path) {
        return path;
    }
    let short: String = parts
        .last()
        .map_or("page", String::as_str)
        .chars()
        .take(60)
        .collect();
    match is_path(&short) {
        true => short,
        false => "page".into(),
    }
}

/// The address a plain web server gave the file.
fn old_address(path: &str) -> String {
    let lower = path.to_lowercase();
    let is_index = |name: &str| {
        lower
            .strip_suffix(name)
            .is_some_and(|dir| dir.is_empty() || dir.ends_with('/'))
    };
    let cut = ["index.html", "index.htm"]
        .into_iter()
        .find(|name| is_index(name))
        .map_or(0, str::len);
    let shown = path.get(..path.len() - cut).unwrap_or(path);
    format!("/{}", encode(shown))
}

fn encode(path: &str) -> String {
    path.chars()
        .map(|c| match c {
            '%' => "%25".into(),
            '?' => "%3F".into(),
            '#' => "%23".into(),
            ' ' => "%20".into(),
            c => c.to_string(),
        })
        .collect::<Vec<String>>()
        .concat()
}

fn served(path: &str) -> String {
    match path {
        "" => "/".into(),
        path => format!("/{path}/"),
    }
}
