//! Template files: pages, shared parts, content types, forms, pictures and the
//! look of a site as one zip that another site can take over.
//!
//! `template.json` holds a [`TemplateFile`], and `pictures/` what it shows. The
//! blocks are written as in the starters of [`crate::templates`]: ids are names
//! of the file, `picture:shop` is one of its pictures, `form:contact` one of its
//! forms and `part:banner` one of its shared parts.
//!
//! Whoever opens a file did not write it, so nothing in it is trusted.
//! [`open`] keeps sizes and paths within bounds, [`build`] makes every block
//! again from what an edit could have stored, with new ids, and leaves out what
//! would ask another host for something. An import is always a set of drafts.

mod build;
mod export;
mod fit;
mod open;
mod place;
mod routes;

#[cfg(test)]
mod tests;

use crate::appearance::StarterLook;
use crate::http::wire::Fail;
use crate::templates::{TemplateCollection, TemplateForm, TemplateNode, TemplatePage};
use gesso_core::content::MAX_NAME_LEN;
use gesso_core::design::Design;
use gesso_core::names;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub(crate) use routes::router;
#[cfg(test)]
pub(crate) use tests::sample_file;

/// The version of the format this program writes, and the only one it reads.
const FORMAT: u32 = 1;
const DOCUMENT: &str = "template.json";
const PICTURES: &str = "pictures/";

pub(crate) const MAX_FILE: usize = 12 * 1024 * 1024;
const MAX_DOCUMENT: usize = 2 * 1024 * 1024;
const MAX_PICTURE: usize = 4 * 1024 * 1024;
const MAX_PICTURES: usize = 100;
const MAX_PAGES: usize = 100;
const MAX_PARTS: usize = 40;
const MAX_COLLECTIONS: usize = 20;
const MAX_FIELDS: usize = 100;
const MAX_FORMS: usize = 20;
/// Examples of one collection.
const MAX_ITEMS: usize = 20;
const MAX_ABOUT: usize = 500;

/// What `template.json` says.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TemplateFile {
    /// [`FORMAT`].
    gesso: u32,
    template: Label,
    /// Theme, and how the header and the footer look. A menu, a button and a text
    /// in it are left out: they belong to the other site.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    look: Option<StarterLook>,
    /// Names and styles that a site has beyond the built-in ones.
    #[serde(default, skip_serializing_if = "Design::is_empty")]
    design: Design,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pictures: Vec<FilePicture>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    forms: Vec<TemplateForm>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    parts: Vec<TemplatePart>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    collections: Vec<TemplateCollection>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pages: Vec<TemplatePage>,
}

/// What people read about a template before they use it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Label {
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub about: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub author: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub licence: String,
}

impl Label {
    /// Each on one line and within bounds, or the field that is not.
    pub(crate) fn tidy(&mut self) -> Result<(), &'static str> {
        for (field, text, max) in [
            ("name", &mut self.name, MAX_NAME_LEN),
            ("about", &mut self.about, MAX_ABOUT),
            ("author", &mut self.author, MAX_NAME_LEN),
            ("licence", &mut self.licence, MAX_NAME_LEN),
        ] {
            *text = names::clean(text).unwrap_or_default();
            if text.len() > max || (field == "name" && text.is_empty()) {
                return Err(field);
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FilePicture {
    /// `shop` in `picture:shop`.
    name: String,
    /// Its file in `pictures/`.
    file: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    alt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TemplatePart {
    id: String,
    title: String,
    tree: TemplateNode,
}

/// Why a file is not taken, as a sentence.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Refused(String);

impl Refused {
    fn new(why: impl Into<String>) -> Self {
        Self(why.into())
    }

    /// `why` something on the page or part called `place` is not accepted.
    fn at(place: &str, why: &str) -> Self {
        let place = names::clean(place).unwrap_or_else(|| "Untitled".into());
        let place: String = place.chars().take(80).collect();
        Self(format!("“{place}” cannot be used: {why}."))
    }
}

impl From<Refused> for Fail {
    fn from(refused: Refused) -> Self {
        Fail::field("file", refused.0)
    }
}

/// Things that were left out, for the people who have to know.
#[derive(Debug, Default)]
struct Notes(BTreeMap<(Left, String), usize>);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
enum Left {
    /// From another host, by its name.
    PictureElsewhere,
    /// Not in the file, or not a picture.
    PictureMissing,
    /// Too large for the file.
    PictureLarge,
    /// A video, a sound or a document of the library.
    File,
    /// Something embedded from a host that Gesso does not embed.
    Embed,
    /// A link that no page may have.
    Link,
    Form,
    Part,
    /// A block of an add-on that the site does not have.
    Addon,
    /// A text or button style.
    Style,
    Logo,
    /// The menu, the button in the header and the text of the footer.
    Menu,
    /// A font of a font service.
    Font,
    /// A file of the archive that nothing asked for.
    Extra,
    /// Entries beyond the examples a file can have.
    Entries,
}

#[derive(Debug, Serialize)]
struct Note {
    left: Left,
    what: String,
    count: usize,
}

impl Notes {
    fn add(&mut self, left: Left, what: &str) {
        self.many(left, what, 1);
    }

    fn many(&mut self, left: Left, what: &str, count: usize) {
        const MAX: usize = 100;
        let what: String = names::plain(what).chars().take(80).collect();
        let key = (left, what);
        if self.0.len() < MAX || self.0.contains_key(&key) {
            *self.0.entry(key).or_default() += count;
        }
    }

    fn list(self) -> Vec<Note> {
        let notes = self.0.into_iter();
        notes
            .map(|((left, what), count)| Note { left, what, count })
            .collect()
    }
}
