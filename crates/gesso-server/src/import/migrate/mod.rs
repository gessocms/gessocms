//! Reading exports of other systems: WordPress, Ghost, Webflow, Markdown
//! folders, feeds, tables and zips of web pages.
//!
//! [`parse`] turns a file into an [`ImportBundle`], a neutral description of
//! its content; [`plan`] compares that with an existing site and says what an
//! import would do. Neither writes anything nor uses the network. [`fetch`]
//! downloads the media of a plan, and only from hosts somebody approved.

mod assets;
mod blocks;
mod build;
mod bundle;
mod csv;
pub(super) mod dates;
mod decode;
mod feed;
mod fetch;
mod ghost;
mod infer;
mod json;
mod markdown;
#[cfg(test)]
pub(crate) use markdown::front_of;
mod markup;
mod notes;
mod pieces;
mod places;
mod plan;
mod reading;
mod richtext;
mod slug;
mod table;
mod tables;
mod theme;
mod webpages;
mod wordpress;
pub(super) mod words;
mod xml;

pub use blocks::MAX_BLOCK;
pub use bundle::*;
pub(crate) use feed::releases;
pub use fetch::{
    downloads, fetch, fetch_document, unpack, Download, FetchError, FetchOptions, FileResult,
    MaxFile, OnProgress, Progress, Stored,
};
pub(crate) use fetch::{fetch_now, fetch_now_from, DOWNLOADS};
pub use notes::{Note, NoteKind, Origin};
pub use pieces::split;
pub use places::{Answer, Decision, DecisionKind, Places, LOCATIONS, SERVICES};
pub use plan::*;
pub use reading::Reading;
pub use richtext::{rewrite, Change};
pub use slug::is_path;
pub use theme::{without_names, Theme, ThemeName};

use super::zip::{self, Index, ZipError};
use assets::{Assets, Packed};
use build::Budget;
use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom};
use tables::Tables;
use url::Url;

/// Caps on what one import may take. Reading stops with an error at a cap that
/// would lose content silently, and with a note where it would not.
#[derive(Debug, Clone)]
pub struct Limits {
    /// Bytes of the export file, or of one text file in an archive.
    pub max_input: u64,
    /// Bytes of one value, such as the body of an article.
    pub max_text: usize,
    /// Bytes of all text kept in the bundle.
    pub max_kept: usize,
    /// Pages, items and terms together.
    pub max_items: usize,
    pub max_media: usize,
    /// Fields of one collection.
    pub max_fields: usize,
    /// Files in an archive, and the bytes they unpack to.
    pub max_files: usize,
    pub max_unpacked: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_input: 512 * 1024 * 1024,
            max_text: 16 * 1024 * 1024,
            max_kept: 256 * 1024 * 1024,
            max_items: 50_000,
            max_media: 50_000,
            max_fields: 100,
            max_files: 20_000,
            max_unpacked: 2 * 1024 * 1024 * 1024,
        }
    }
}

impl Limits {
    fn archive(&self) -> zip::Limits {
        zip::Limits {
            max_entries: self.max_files,
            max_uncompressed: self.max_unpacked,
            max_entry: self.max_input,
            max_compressed: self.max_input,
            ..zip::Limits::default()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    /// None of the known formats.
    Unknown,
    /// The address given for the old site is not one.
    Address,
    /// Known, but without any content.
    Empty,
    /// Web pages that only a script would have written.
    Blank,
    /// XML with a document type.
    Doctype,
    TooLarge(&'static str),
    Syntax {
        /// `line 12` or `byte 3400`, with the file name in an archive.
        at: String,
        message: String,
    },
    Zip(ZipError),
    Io(String),
}

impl ParseError {
    /// Say which file of an archive it was.
    fn in_file(self, name: &str) -> Self {
        match self {
            Self::Syntax { at, message } => Self::Syntax {
                at: format!("{name}, {at}"),
                message,
            },
            other => other,
        }
    }

    fn from_io(e: &std::io::Error) -> Self {
        if decode::is_too_large(e) {
            Self::TooLarge("file")
        } else {
            Self::Io(e.to_string())
        }
    }
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unknown => f.write_str(
                "This is not an export Gesso knows. WordPress, Ghost, Webflow, Markdown, RSS, Atom, CSV, JSON and a zip of web pages work.",
            ),
            Self::Address => f.write_str("The address of the old site is not a web address."),
            Self::Blank => f.write_str(super::apply::BLANK),
            Self::Empty => f.write_str("The export has no pages, articles or rows."),
            Self::Doctype => f.write_str("The XML declares a document type, which is not allowed."),
            Self::TooLarge(what) => write!(f, "The export is over the limit ({what})."),
            Self::Syntax { at, message } => write!(f, "The file is damaged at {at}: {message}"),
            Self::Zip(ZipError::TooLarge | ZipError::Bomb | ZipError::TooManyEntries) => {
                f.write_str("The zip archive is over the limit.")
            }
            Self::Zip(_) => f.write_str("The zip archive cannot be read."),
            Self::Io(e) => write!(f, "The file cannot be read: {e}"),
        }
    }
}

impl std::error::Error for ParseError {}

#[derive(Debug, Clone, Default)]
pub struct ParseOptions {
    /// Address of the old site, for exports that do not name it.
    pub site_url: Option<String>,
    pub limits: Limits,
}

impl ParseOptions {
    fn site(&self) -> Result<Option<Url>, ParseError> {
        let Some(site) = &self.site_url else {
            return Ok(None);
        };
        let text = site.trim();
        let full = match text.contains("://") {
            true => text.to_owned(),
            false => format!("https://{text}"),
        };
        Url::parse(&full)
            .ok()
            .filter(|u| matches!(u.scheme(), "http" | "https") && u.has_host())
            .map(Some)
            .ok_or(ParseError::Address)
    }
}

/// Websites of one archive.
const MAX_SITES: usize = 1_000;

/// Formats told apart by the start of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Zip,
    WordPress,
    /// The same, read from its address.
    PublicWordPress,
    Feed,
    Ghost,
    Json,
    Csv,
    Markdown,
}

/// Bytes looked at to tell formats apart. WordPress starts its exports with a
/// long comment.
const HEAD: u64 = 64 * 1024;

/// The start of a file as text, however it is encoded.
fn head_text(head: &[u8]) -> String {
    let mut text = Vec::new();
    // An error can only be the cut at the end.
    let _ = decode::Utf8Reader::new(head, 2 * HEAD).read_to_end(&mut text);
    String::from_utf8_lossy(&text).into_owned()
}

fn detect(name: &str, head: &[u8]) -> Option<Kind> {
    if head.starts_with(b"PK\x03\x04") || head.starts_with(b"PK\x05\x06") {
        return Some(Kind::Zip);
    }
    if head.contains(&0) && !head.starts_with(b"\xff\xfe") && !head.starts_with(b"\xfe\xff") {
        return None;
    }
    let text = head_text(head);
    let start = text.trim_start();
    if start.starts_with(wordpress::PUBLIC_START) {
        return Some(Kind::PublicWordPress);
    }
    let ext = name.rsplit_once('.').map_or("", |(_, e)| e).to_lowercase();
    if markdown::is_markdown(name) {
        return Some(Kind::Markdown);
    }
    if start.starts_with('<') {
        let has = |s: &str| start.contains(s);
        return if has("wordpress.org/export/") {
            Some(Kind::WordPress)
        } else if has("<rss") || has("<feed") || has("<rdf:RDF") {
            Some(Kind::Feed)
        } else {
            None
        };
    }
    if start.starts_with(['{', '[']) && ext != "csv" {
        let is_ghost = start.contains("\"exported_on\"") || start.contains("\"mobiledoc\"");
        return Some(if is_ghost { Kind::Ghost } else { Kind::Json });
    }
    let line = start.lines().next().unwrap_or("");
    match ext.as_str() {
        "csv" | "tsv" => Some(Kind::Csv),
        "" | "txt" if line.contains([',', ';', '\t']) => Some(Kind::Csv),
        _ => None,
    }
}

/// Read an export. The format is found from the content; `name` only helps
/// where that leaves room for doubt.
pub fn parse<R: Read + Seek>(
    name: &str,
    mut input: R,
    options: &ParseOptions,
) -> Result<ImportBundle, ParseError> {
    let limits = &options.limits;
    let head = read_head(&mut input)?;
    let mut budget = Budget::new(limits);
    let mut assets = Assets::new(options.site()?, limits);
    match detect(name, &head).ok_or(ParseError::Unknown)? {
        Kind::Zip => {
            let mut index = Index::open(input, limits.archive()).map_err(ParseError::Zip)?;
            let ours = is_ours(&mut index);
            let mut bundle = parse_archive(index, limits, &mut budget, assets)?;
            if ours {
                bundle.notes.insert(0, from_gesso());
            }
            Ok(bundle)
        }
        kind @ (Kind::WordPress | Kind::PublicWordPress) => {
            let mut export = wordpress::Export::default();
            match kind {
                Kind::WordPress => export.read(input, limits, &mut budget)?,
                _ => export.read_public(input, limits, &mut budget)?,
            }
            let mut bundle = wordpress::convert(export, limits, Packed::default())?;
            places::recognise(&mut bundle);
            places::plain_addresses(&mut bundle);
            Ok(bundle)
        }
        Kind::Feed => feed::read(input, limits, &mut budget, assets),
        Kind::Ghost => ghost::read(input, limits, &mut budget, assets),
        Kind::Markdown => markdown::read_file(name, input, limits, &mut budget, assets),
        Kind::Json => {
            let mut tables = Tables::default();
            tables.read_json(name, input, limits, &mut budget)?;
            tables.convert(limits, &mut budget, assets)
        }
        Kind::Csv => {
            let mut tables = Tables::default();
            let head = head_text(&head);
            tables.read_csv(name, &head, input, limits, &mut budget, &mut assets)?;
            tables.convert(limits, &mut budget, assets)
        }
    }
}

fn read_head<R: Read + Seek>(input: &mut R) -> Result<Vec<u8>, ParseError> {
    let mut head = Vec::new();
    input
        .by_ref()
        .take(HEAD)
        .read_to_end(&mut head)
        .and_then(|_| input.seek(SeekFrom::Start(0)))
        .map_err(|e| ParseError::from_io(&e))?;
    Ok(head)
}

/// The ZIP that Gesso makes with **Download the content**.
fn is_ours<R: Read + Seek>(index: &mut Index<R>) -> bool {
    let at = |name: &str| index.entries().iter().position(|e| e.path == name);
    let (Some(_), Some(readme)) = (at("site.json"), at("README.txt")) else {
        return false;
    };
    let first = crate::takeout::README.lines().next().unwrap_or("");
    let mut start = Vec::new();
    index
        .reader(readme)
        .is_ok_and(|file| file.take(HEAD).read_to_end(&mut start).is_ok())
        && start.starts_with(first.as_bytes())
}

/// It is read like the files of any other system. A backup is the whole site.
fn from_gesso() -> Note {
    Note {
        kind: NoteKind::ContentType,
        name: "Gesso".into(),
        detail: "This ZIP is made for other systems, so only its texts and pictures come along. To move a whole site to another Gesso, restore a backup there.".into(),
        count: 1,
        items: Vec::new(),
    }
}

/// An archive is read as the richest format in it. Files of the same format
/// belong together: WordPress splits large sites, Webflow has a file for each
/// collection.
fn parse_archive<R: Read + Seek>(
    mut index: Index<R>,
    limits: &Limits,
    budget: &mut Budget,
    mut assets: Assets,
) -> Result<ImportBundle, ParseError> {
    let mut found: BTreeMap<Kind, Vec<usize>> = BTreeMap::new();
    let names: Vec<String> = index.entries().iter().map(|e| e.path.clone()).collect();
    for (i, path) in names.iter().enumerate() {
        let ext = path.rsplit_once('.').map_or("", |(_, e)| e).to_lowercase();
        let kind = match ext.as_str() {
            "xml" | "rss" | "atom" | "json" | "ndjson" | "jsonl" | "csv" | "tsv" => {
                let mut head = Vec::new();
                index
                    .reader(i)
                    .map_err(ParseError::Zip)?
                    .take(HEAD)
                    .read_to_end(&mut head)
                    .map_err(|_| ParseError::Zip(ZipError::Invalid))?;
                detect(path, &head)
            }
            _ if markdown::is_markdown(path) => Some(Kind::Markdown),
            _ => None,
        };
        if let Some(kind) = kind {
            found.entry(kind).or_default().push(i);
        }
    }
    let mut take = |kind: Kind| found.remove(&kind);
    if let Some(files) = take(Kind::WordPress) {
        let beside = wordpress::Beside::read(&mut index, &names)?;
        let mut sites: Vec<(&str, wordpress::Export)> = Vec::new();
        for i in files {
            let input = index.reader(i).map_err(ParseError::Zip)?;
            let mut export = wordpress::Export::default();
            export
                .read(input, limits, budget)
                .map_err(|e| e.in_file(&names[i]))?;
            // WordPress splits a large site. A network has one for each site.
            let is_full = sites.len() >= MAX_SITES;
            match sites.iter_mut().find(|(_, s)| s.is_same_site(&export)) {
                Some((_, known)) => known.append(export),
                None if is_full => return Err(ParseError::TooLarge("websites")),
                None => sites.push((wordpress::folder(&names[i]), export)),
            }
        }
        let mut read = Vec::new();
        for (folder, mut export) in sites {
            beside.give(&mut export, folder);
            let files = names.iter().filter(|n| !n.to_lowercase().ends_with(".xml"));
            let packed = Packed::new(files, folder);
            let network = export.network();
            match wordpress::convert(export, limits, packed) {
                Ok(bundle) => read.push(places::Site { network, bundle }),
                // One empty website does not stop the others.
                Err(ParseError::Empty) => {}
                Err(e) => return Err(e),
            }
        }
        let mut bundle = places::join(read).ok_or(ParseError::Empty)?;
        places::plain_addresses(&mut bundle);
        return Ok(bundle);
    }
    if let Some(i) = take(Kind::Ghost).and_then(|f| f.first().copied()) {
        // Pictures are next to the file, under the paths the site used.
        let root = names[i].rsplit_once('/').map_or("", |(dir, _)| dir);
        let prefix = if root.is_empty() {
            String::new()
        } else {
            format!("{root}/")
        };
        let files = assets.files();
        files.paths = names
            .iter()
            .filter_map(|n| Some((n.strip_prefix(&prefix)?.to_lowercase(), n.clone())))
            .collect();
        files.roots = vec![String::new()];
        *assets.packed() = Packed::new(names.iter(), root);
        let input = index.reader(i).map_err(ParseError::Zip)?;
        return ghost::read(input, limits, budget, assets).map_err(|e| e.in_file(&names[i]));
    }
    if let Some(files) = take(Kind::Markdown) {
        let is_content = |i: &usize| {
            let name = names[*i].rsplit('/').next().unwrap_or("").to_lowercase();
            !name.starts_with("readme.") && !name.starts_with("license.")
        };
        if files.iter().any(is_content) {
            return markdown::read_folder(&mut index, limits, budget, assets);
        }
    }
    let is_site = names.iter().any(|n| {
        let n = n.to_lowercase();
        n.ends_with(".html") || n.ends_with(".htm")
    });
    if let Some(i) = take(Kind::Feed)
        .and_then(|f| f.first().copied())
        .filter(|_| !is_site)
    {
        let input = index.reader(i).map_err(ParseError::Zip)?;
        return feed::read(input, limits, budget, assets).map_err(|e| e.in_file(&names[i]));
    }
    if is_site {
        return webpages::read(&mut index, limits, budget, assets);
    }
    let mut tables = Tables::default();
    let csv = take(Kind::Csv).unwrap_or_default();
    let json = take(Kind::Json).unwrap_or_default();
    if csv.is_empty() && json.is_empty() {
        return Err(ParseError::Unknown);
    }
    for i in csv {
        let mut head = Vec::new();
        index
            .reader(i)
            .map_err(ParseError::Zip)?
            .take(HEAD)
            .read_to_end(&mut head)
            .map_err(|_| ParseError::Zip(ZipError::Invalid))?;
        let head = head_text(&head);
        let input = index.reader(i).map_err(ParseError::Zip)?;
        tables
            .read_csv(&names[i], &head, input, limits, budget, &mut assets)
            .map_err(|e| e.in_file(&names[i]))?;
    }
    for i in json {
        let input = index.reader(i).map_err(ParseError::Zip)?;
        tables
            .read_json(&names[i], input, limits, budget)
            .map_err(|e| e.in_file(&names[i]))?;
    }
    tables.convert(limits, budget, assets)
}

#[cfg(test)]
mod tests;
