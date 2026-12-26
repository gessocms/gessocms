//! The file of an add-on: JSON that says what it is and what it brings.
//!
//! Reading it checks everything, so that an add-on that is stored can be drawn
//! without another look: names and sizes, that each template and stylesheet
//! holds nothing but what this program knows, and that the words a block starts
//! with fit its fields.

use super::fields::{check_fields, Field, Setting};
use super::styles;
use super::template::Template;
use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use gesso_core::addons::{is_id, MAX_FIELDS};
use gesso_core::blocks::is_name;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

/// The version of this format.
pub const FORMAT: u32 = 1;
/// Largest file of an add-on.
pub const MAX_FILE: usize = 3 * 1024 * 1024;
const MAX_BLOCKS: usize = 20;
const MAX_TEMPLATE: usize = 32 * 1024;
const MAX_STYLES: usize = 24 * 1024;
const MAX_PICTURE: usize = 200 * 1024;
const MAX_PROGRAM: usize = 2 * 1024 * 1024;
const MAX_FORMATS: usize = 8;

/// Why a file is no add-on: where in it, and what is wrong there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub at: String,
    pub message: String,
    /// What a program says about it, for the author of the file.
    pub detail: Option<String>,
}

impl Problem {
    pub(super) fn new(at: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            at: at.into(),
            message: message.into(),
            detail: None,
        }
    }

    fn with(mut self, detail: impl std::fmt::Display) -> Self {
        self.detail = Some(detail.to_string());
        self
    }

    /// For somebody who only wants to install it.
    #[must_use]
    pub fn plain(&self) -> String {
        match self.at.is_empty() {
            true => self.message.clone(),
            false => format!("{}: {}", self.at, self.message),
        }
    }

    pub(super) fn within(mut self, place: &str) -> Self {
        self.at = match self.at.is_empty() {
            true => place.to_owned(),
            false => format!("{place}, {}", self.at),
        };
        self
    }
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.plain())?;
        match &self.detail {
            Some(detail) => write!(f, " ({detail})"),
            None => Ok(()),
        }
    }
}

impl std::error::Error for Problem {}

/// What an add-on says about itself.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Addon {
    /// [`FORMAT`].
    pub gesso: u32,
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub license: String,
    /// One sentence.
    pub about: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub website: Option<String>,
    /// Where its newest version is announced. Asked only when somebody clicks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updates: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocks: Vec<BlockSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<Program>,
}

/// A block, as its author describes it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlockSpec {
    pub id: String,
    pub name: String,
    pub about: String,
    /// Other words somebody may look for.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub search: String,
    /// A small picture of it, as a `data:` address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
    /// Words, links and pictures, which writing may change.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<Field>,
    /// Its look, for people who may change the design.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<Setting>,
    pub html: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub css: String,
}

/// A WebAssembly program, and what it asks to do.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Program {
    /// The module in base64.
    pub wasm: String,
    pub uses: Vec<Use>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub settings: Vec<Setting>,
    /// Files it can read or write, for `entries.import` and `entries.export`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub formats: Vec<FileFormat>,
    /// How often it runs by itself, for `schedule`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub every: Option<Every>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileFormat {
    pub id: String,
    pub name: String,
    /// Ending of its files, without the dot.
    pub ending: String,
}

/// What a program may do once an owner has allowed it. It has nothing else.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Use {
    /// Change the HTML of a page on its way to visitors.
    #[serde(rename = "pages.change")]
    PagesChange,
    /// Look at an entry before it is published, and say what is wrong.
    #[serde(rename = "entries.check")]
    EntriesCheck,
    /// Write entries to a file somebody asked for.
    #[serde(rename = "entries.export")]
    EntriesExport,
    /// Read entries from a file somebody chose.
    #[serde(rename = "entries.import")]
    EntriesImport,
    /// Look at the published entries regularly and suggest changes.
    #[serde(rename = "schedule")]
    Schedule,
}

impl Use {
    pub const ALL: [Self; 5] = [
        Self::PagesChange,
        Self::EntriesCheck,
        Self::EntriesExport,
        Self::EntriesImport,
        Self::Schedule,
    ];

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PagesChange => "pages.change",
            Self::EntriesCheck => "entries.check",
            Self::EntriesExport => "entries.export",
            Self::EntriesImport => "entries.import",
            Self::Schedule => "schedule",
        }
    }

    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|one| one.as_str() == name)
    }

    /// The function that the program needs for it.
    #[must_use]
    pub fn function(self) -> &'static str {
        match self {
            Self::PagesChange => "change_page",
            Self::EntriesCheck => "check_entry",
            Self::EntriesExport => "export_entries",
            Self::EntriesImport => "import_entries",
            Self::Schedule => "run",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Every {
    Hour,
    Day,
    Week,
}

impl Every {
    #[must_use]
    pub fn milliseconds(self) -> i64 {
        const HOUR: i64 = 3_600_000;
        match self {
            Self::Hour => HOUR,
            Self::Day => 24 * HOUR,
            Self::Week => 7 * 24 * HOUR,
        }
    }
}

const NO_ADDON: &str = "This is not the file of an add-on.";

impl Addon {
    /// Read the file of an add-on.
    pub fn read(bytes: &[u8]) -> Result<Self, Problem> {
        if bytes.len() > MAX_FILE {
            return Err(Problem::new("", "The file is larger than 3 MB."));
        }
        // The version first: a later format may have more in it.
        let probe: Value = serde_json::from_slice(bytes)
            .map_err(|error| Problem::new("", NO_ADDON).with(error))?;
        match probe.get("gesso").and_then(Value::as_u64) {
            Some(format) if format == u64::from(FORMAT) => {}
            Some(_) => {
                return Err(Problem::new(
                    "gesso",
                    "This add-on is for a newer version of Gesso.",
                ))
            }
            None => return Err(Problem::new("", NO_ADDON)),
        }
        let addon: Self = serde_json::from_value(probe).map_err(|error| {
            let message = "Something in this file does not belong into an add-on.";
            Problem::new("", message).with(error)
        })?;
        addon.check()?;
        Ok(addon)
    }

    fn check(&self) -> Result<(), Problem> {
        id("id", &self.id)?;
        line("name", &self.name, 60)?;
        if !is_version(&self.version) {
            return Err(Problem::new("version", "Use three numbers, such as 1.0.0."));
        }
        line("author", &self.author, 80)?;
        line("license", &self.license, 60)?;
        line("about", &self.about, 240)?;
        for (at, address) in [("website", &self.website), ("updates", &self.updates)] {
            if let Some(address) = address {
                web_address(at, address)?;
            }
        }
        if self.blocks.is_empty() && self.program.is_none() {
            return Err(Problem::new(
                "blocks",
                "It brings neither a block nor a program.",
            ));
        }
        if self.blocks.len() > MAX_BLOCKS {
            return Err(Problem::new(
                "blocks",
                format!("At most {MAX_BLOCKS} are allowed."),
            ));
        }
        let mut seen = BTreeSet::new();
        for block in &self.blocks {
            if !seen.insert(&block.id) {
                return Err(Problem::new(
                    "blocks",
                    format!("There are two called {}.", block.id),
                ));
            }
            Block::of(self, block).map_err(|problem| problem.within(&block.id))?;
        }
        if let Some(program) = &self.program {
            program
                .check()
                .map_err(|problem| problem.within("program"))?;
        }
        Ok(())
    }

    /// What is stored without the program, which is only read to run it.
    #[must_use]
    pub fn without_program(&self) -> Self {
        let mut rest = self.clone();
        if let Some(program) = &mut rest.program {
            program.wasm = String::new();
        }
        rest
    }
}

impl Program {
    fn check(&self) -> Result<(), Problem> {
        if self.wasm.len() > MAX_PROGRAM.div_ceil(3) * 4 {
            return Err(Problem::new("wasm", "The program is larger than 2 MB."));
        }
        if !self.bytes()?.starts_with(b"\0asm") {
            return Err(Problem::new("wasm", "This is not a WebAssembly module."));
        }
        if self.uses.is_empty() || self.uses.iter().collect::<BTreeSet<_>>().len() < self.uses.len()
        {
            return Err(Problem::new("uses", "Name each thing it does once."));
        }
        let files = [Use::EntriesExport, Use::EntriesImport];
        let has_files = self.uses.iter().any(|one| files.contains(one));
        if has_files == self.formats.is_empty() || self.formats.len() > MAX_FORMATS {
            return Err(Problem::new(
                "formats",
                "Name the files it reads or writes, and only then.",
            ));
        }
        let mut seen = BTreeSet::new();
        for format in &self.formats {
            line("formats", &format.name, 60)?;
            let ending = format.ending.as_bytes();
            let plain = |c: &u8| c.is_ascii_lowercase() || c.is_ascii_digit();
            if !is_name(&format.id)
                || !seen.insert(&format.id)
                || !(1..=8).contains(&ending.len())
                || !ending.iter().all(plain)
            {
                return Err(Problem::new(
                    "formats",
                    "Each needs an id and the ending of its files, such as csv.",
                ));
            }
        }
        if self.uses.contains(&Use::Schedule) != self.every.is_some() {
            return Err(Problem::new(
                "every",
                "Say hour, day or week for a schedule, and only then.",
            ));
        }
        super::fields::check_settings(&self.settings, true)
            .map_err(|problem| problem.within("settings"))
    }

    pub fn bytes(&self) -> Result<Vec<u8>, Problem> {
        STANDARD
            .decode(self.wasm.as_bytes())
            .map_err(|_| Problem::new("wasm", "This is not base64."))
    }
}

/// A block that can be drawn.
#[derive(Debug)]
pub struct Block {
    /// `corner-shop/opening-hours`.
    pub name: String,
    pub spec: BlockSpec,
    pub(super) template: Template,
    /// Its rules, each for this block only.
    pub css: String,
    /// Another one whenever the block draws something else.
    pub key: String,
}

impl Block {
    pub(super) fn of(addon: &Addon, spec: &BlockSpec) -> Result<Self, Problem> {
        id("id", &spec.id)?;
        line("name", &spec.name, 60)?;
        line("about", &spec.about, 240)?;
        if !spec.search.is_empty() {
            line("search", &spec.search, 200)?;
        }
        if spec.fields.len() + spec.options.len() > MAX_FIELDS {
            return Err(Problem::new(
                "fields",
                format!("At most {MAX_FIELDS} fields and options are allowed."),
            ));
        }
        check_fields(&spec.fields, true).map_err(|problem| problem.within("fields"))?;
        super::fields::check_settings(&spec.options, false)
            .map_err(|problem| problem.within("options"))?;
        let ids = spec.fields.iter().map(|field| &field.id);
        let ids: BTreeSet<_> = ids.chain(spec.options.iter().map(|one| &one.id)).collect();
        if ids.len() < spec.fields.len() + spec.options.len() {
            return Err(Problem::new(
                "fields",
                "A field and an option have the same id.",
            ));
        }
        if let Some(picture) = &spec.picture {
            let data = crate::sanitize::sanitize_url(picture, crate::sanitize::UrlKind::Resource)
                .filter(|url| url.starts_with("data:image/"));
            if data.is_none() || picture.len() > MAX_PICTURE {
                return Err(Problem::new(
                    "picture",
                    "Use a PNG, JPEG or WebP file up to 150 KB, as a data: address.",
                ));
            }
        }
        if spec.html.len() > MAX_TEMPLATE {
            return Err(Problem::new("html", "The template is larger than 32 KB."));
        }
        if spec.css.len() > MAX_STYLES {
            return Err(Problem::new("css", "The styles are larger than 24 KB."));
        }
        let name = format!("{}/{}", addon.id, spec.id);
        let template =
            Template::read(&spec.html, spec).map_err(|problem| problem.within("html"))?;
        let css =
            styles::scope(&spec.css, &class_of(&name)).map_err(|problem| problem.within("css"))?;
        let drawn = (&spec.html, &spec.css, &spec.fields, &spec.options);
        let drawn = serde_json::to_vec(&drawn).unwrap_or_default();
        let key = Sha256::digest(&drawn)[..8]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        Ok(Self {
            key,
            name,
            spec: spec.clone(),
            template,
            css,
        })
    }
}

/// The class of the element around a block. Every rule of the block starts with it.
#[must_use]
pub fn class_of(name: &str) -> String {
    // Two hyphens stand in no id, so no two blocks share a class.
    format!("ga-{}", name.replace('/', "--"))
}

fn id(at: &str, id: &str) -> Result<(), Problem> {
    match is_id(id) {
        true => Ok(()),
        false => Err(Problem::new(
            at,
            "Use 2 to 40 small letters, digits and single hyphens, starting with a letter.",
        )),
    }
}

/// One line of words for people.
pub(super) fn line(at: &str, text: &str, max: usize) -> Result<(), Problem> {
    let length = text.chars().count();
    if text.trim() != text || length == 0 {
        return Err(Problem::new(
            at,
            "Write something here, without spaces around it.",
        ));
    }
    if length > max {
        return Err(Problem::new(at, format!("Use at most {max} characters.")));
    }
    // It could turn around or hide what an owner reads before allowing something.
    if gesso_core::names::plain(text) != text {
        return Err(Problem::new(at, "It has characters that nobody sees."));
    }
    Ok(())
}

fn web_address(at: &str, address: &str) -> Result<(), Problem> {
    let good = address.len() <= 500
        && address.starts_with("https://")
        && url::Url::parse(address).is_ok_and(|url| {
            url.host_str().is_some() && url.username().is_empty() && url.password().is_none()
        });
    match good {
        true => Ok(()),
        false => Err(Problem::new(
            at,
            "Use an address that starts with https://.",
        )),
    }
}

/// `1.4.0`, as numbers, to see which one is newer.
#[must_use]
pub fn version_of(text: &str) -> Option<[u32; 3]> {
    let mut parts = text.split('.');
    let mut next = || {
        let part = parts.next()?;
        let plain = part.len() <= 6 && part.bytes().all(|b| b.is_ascii_digit());
        let plain = plain && (part == "0" || !part.starts_with('0'));
        part.parse().ok().filter(|_| plain)
    };
    let found = [next()?, next()?, next()?];
    parts.next().is_none().then_some(found)
}

fn is_version(text: &str) -> bool {
    version_of(text).is_some()
}
