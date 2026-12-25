//! From the bytes of a file to what it says, within bounds.

use super::{
    FilePicture, Left, Notes, Refused, TemplateFile, DOCUMENT, FORMAT, MAX_COLLECTIONS,
    MAX_DOCUMENT, MAX_FIELDS, MAX_FILE, MAX_FORMS, MAX_ITEMS, MAX_PAGES, MAX_PARTS, MAX_PICTURE,
    MAX_PICTURES, PICTURES,
};
use crate::import::zip::{self, ZipError};
use crate::media;
use std::collections::{BTreeMap, HashSet};
use std::io::{Read, Seek};

/// A file that is well formed. What its blocks say is not checked yet.
#[derive(Debug, Clone)]
pub(super) struct Opened {
    pub file: TemplateFile,
    /// By the name a block gives it.
    pub pictures: BTreeMap<String, Picture>,
}

/// A picture as the library would store it.
#[derive(Debug, Clone)]
pub(super) struct Picture {
    pub file: String,
    pub alt: String,
    /// Its id in the library.
    pub hash: String,
    pub ext: &'static str,
    pub bytes: Vec<u8>,
    /// Its place in the archive.
    at: usize,
}

impl Picture {
    pub fn src(&self) -> String {
        format!("/media/{}.{}", self.hash, self.ext)
    }

    /// Below the address of the file it waits in, before the library has it.
    /// See [`waiting_picture`].
    pub fn waits_at(&self) -> String {
        format!("{}/{}", self.at, self.hash)
    }
}

/// Bounds of an archive.
fn bounds() -> zip::Limits {
    zip::Limits {
        // The pictures, the document, and a few files around them.
        max_entries: MAX_PICTURES + 20,
        max_uncompressed: MAX_FILE as u64,
        max_entry: MAX_PICTURE as u64,
        max_compressed: MAX_FILE as u64,
        max_ratio: 100,
    }
}

/// The picture at one place of an archive, if it is still the one with this
/// hash. Nothing else of the archive is unpacked.
pub(super) fn waiting_picture(
    file: impl Read + Seek,
    at: usize,
    hash: &str,
    limits: &media::Limits,
) -> Option<(&'static str, Option<&'static str>, Vec<u8>)> {
    let mut archive = zip::Index::open(file, bounds()).ok()?;
    let bytes = archive.read(at, MAX_PICTURE as u64).ok()?;
    let kind = media::picture_kind(&bytes, limits)?;
    (media::content_hash(&bytes) == hash).then(|| (kind.mime(), media::serve::policy(kind), bytes))
}

pub(super) fn open(
    bytes: &[u8],
    limits: &media::Limits,
    notes: &mut Notes,
) -> Result<Opened, Refused> {
    let mut archive = zip::open(bytes, bounds()).map_err(|e| {
        Refused::new(match e {
            ZipError::Invalid => "This is not a template file.",
            ZipError::TooLarge | ZipError::Bomb => "This file is too large.",
            ZipError::TooManyEntries => "This file holds too many files.",
            ZipError::Path => "A file inside has a name that is not allowed.",
        })
    })?;
    archive.leave_top_folder();
    let document = archive
        .get(DOCUMENT)
        .ok_or_else(|| Refused::new("This is not a template file."))?;
    if document.len() > MAX_DOCUMENT {
        return Err(Refused::new("This file is too large."));
    }
    let file = read(document)?;
    let mut used = HashSet::from([DOCUMENT.to_owned()]);
    let mut pictures = BTreeMap::new();
    for spec in &file.pictures {
        if !name_ok(&spec.name) || pictures.contains_key(&spec.name) {
            return Err(Refused::new("A picture has a name that is not allowed."));
        }
        let path = format!("{PICTURES}{}", spec.file.to_ascii_lowercase());
        let found = archive
            .get(&path)
            .zip(archive.position(&path))
            .and_then(|(bytes, at)| picture(spec, bytes, at, limits));
        used.insert(path);
        match found {
            Some(picture) => {
                pictures.insert(spec.name.clone(), picture);
            }
            None => notes.add(Left::PictureMissing, &spec.name),
        }
    }
    for path in archive.paths().filter(|path| !used.contains(*path)) {
        notes.add(Left::Extra, path);
    }
    Ok(Opened { file, pictures })
}

/// The document alone, with its numbers in bounds.
fn read(document: &[u8]) -> Result<TemplateFile, Refused> {
    /// Read first, so that a file of a later version is refused for being one.
    #[derive(serde::Deserialize)]
    struct Format {
        gesso: u32,
    }
    let broken = |_| Refused::new("What this file says cannot be read.");
    let Format { gesso } = serde_json::from_slice(document).map_err(broken)?;
    if gesso != FORMAT {
        return Err(Refused::new(
            "This file was made with a newer version of Gesso.",
        ));
    }
    let mut file: TemplateFile = serde_json::from_slice(document).map_err(broken)?;
    file.template
        .tidy()
        .map_err(|field| Refused::new(format!("The {field} of this template is not valid.")))?;
    let many = |what: &str, max: usize| {
        Refused::new(format!("A template file can hold at most {max} {what}."))
    };
    for (what, count, max) in [
        ("pages", file.pages.len(), MAX_PAGES),
        ("shared parts", file.parts.len(), MAX_PARTS),
        ("content types", file.collections.len(), MAX_COLLECTIONS),
        ("forms", file.forms.len(), MAX_FORMS),
        ("pictures", file.pictures.len(), MAX_PICTURES),
    ] {
        if count > max {
            return Err(many(what, max));
        }
    }
    for collection in &file.collections {
        if collection.fields.len() > MAX_FIELDS {
            return Err(many("fields for a content type", MAX_FIELDS));
        }
        if collection.items.len() > MAX_ITEMS {
            return Err(many("entries of a content type", MAX_ITEMS));
        }
    }
    if file.pages.is_empty() && file.parts.is_empty() && file.collections.is_empty() {
        return Err(Refused::new("There is nothing in this template."));
    }
    Ok(file)
}

/// A name that blocks refer to: `shop-front`.
pub(super) fn name_ok(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// `None` for what the library would refuse. No pixel is decoded here.
fn picture(spec: &FilePicture, bytes: &[u8], at: usize, limits: &media::Limits) -> Option<Picture> {
    let kind = media::picture_kind(bytes, limits)?;
    Some(Picture {
        file: media::clean_name(&format!("{}.{}", spec.name, kind.ext())),
        alt: media::clean_alt(&spec.alt).ok()?,
        hash: media::content_hash(bytes),
        ext: kind.ext(),
        bytes: bytes.to_vec(),
        at,
    })
}
