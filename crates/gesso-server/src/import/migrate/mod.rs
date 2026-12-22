//! Reading exports of other systems: WordPress, Ghost, Webflow, Markdown
//! folders, feeds and tables.
//!
//! [`parse`] turns a file into an [`ImportBundle`], a neutral description of
//! its content; [`plan`] compares that with an existing site and says what an
//! import would do. Neither writes anything nor uses the network. [`fetch`]
//! downloads the media of a plan, and only from hosts somebody approved.

mod assets;
mod build;
mod bundle;
mod dates;
mod decode;
mod infer;
mod markup;
mod notes;
mod richtext;
mod slug;
mod wordpress;
mod xml;

pub use bundle::*;
pub use notes::{Note, NoteKind, Origin};
pub use richtext::{rewrite, Change};
pub use slug::{is_path, AddressProblem};

use super::zip::{self, ZipError};
use build::Budget;
use std::io::{Read, Seek, SeekFrom};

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
    /// A zip of web pages, which the page importer takes.
    Html,
    /// Known, but without any content.
    Empty,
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
                "This is not an export Gesso knows. WordPress, Ghost, Webflow, Markdown, RSS, Atom, CSV and JSON work.",
            ),
            Self::Html => f.write_str("This archive holds web pages, not an export of content."),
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

/// Formats told apart by the start of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Zip,
    WordPress,
}

/// Bytes looked at to tell formats apart. WordPress starts its exports with a
/// long comment.
const HEAD: u64 = 64 * 1024;

fn detect(name: &str, head: &[u8]) -> Option<Kind> {
    if head.starts_with(b"PK\x03\x04") || head.starts_with(b"PK\x05\x06") {
        return Some(Kind::Zip);
    }
    let mut text = String::new();
    // A read error can only be the cut at the end.
    let _ = decode::Utf8Reader::new(head, HEAD).read_to_string(&mut text);
    let text = text.trim_start();
    let _ = name;
    if text.starts_with('<') {
        if text.contains("wordpress.org/export/") {
            return Some(Kind::WordPress);
        }
        return None;
    }
    None
}

/// Read an export. The format is found from the content; `name` only helps
/// where that leaves room for doubt.
pub fn parse<R: Read + Seek>(
    name: &str,
    mut input: R,
    options: &ParseOptions,
) -> Result<ImportBundle, ParseError> {
    let limits = &options.limits;
    let mut head = Vec::new();
    input
        .by_ref()
        .take(HEAD)
        .read_to_end(&mut head)
        .and_then(|_| input.seek(SeekFrom::Start(0)))
        .map_err(|e| ParseError::from_io(&e))?;
    let mut budget = Budget::new(limits);
    match detect(name, &head).ok_or(ParseError::Unknown)? {
        Kind::Zip => {
            let _index = zip::Index::open(input, limits.archive()).map_err(ParseError::Zip)?;
            Err(ParseError::Unknown)
        }
        Kind::WordPress => {
            let mut export = wordpress::Export::default();
            export.read(input, limits, &mut budget)?;
            wordpress::convert(export, limits)
        }
    }
}

#[cfg(test)]
mod tests;
