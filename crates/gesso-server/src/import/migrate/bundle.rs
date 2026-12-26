//! What a parsed export holds, before it is mapped onto a site. Nothing here
//! depends on how Gesso stores content.

use super::notes::Note;
use super::places::{Decision, Places};
use super::theme::Theme;
use crate::forms::fields::Field;
use gesso_core::changes::NodeExtras;
use gesso_core::content::Node;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    #[serde(rename = "wordpress")]
    WordPress,
    Ghost,
    Webflow,
    Csv,
    Json,
    Markdown,
    Rss,
    Atom,
    /// A zip of web pages.
    Html,
}

impl Format {
    pub fn label(self) -> &'static str {
        match self {
            Self::WordPress => "WordPress",
            Self::Ghost => "Ghost",
            Self::Webflow => "Webflow",
            Self::Csv => "CSV",
            Self::Json => "JSON",
            Self::Markdown => "Markdown",
            Self::Rss => "RSS",
            Self::Atom => "Atom",
            Self::Html => "Web pages",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ImportBundle {
    pub format: Format,
    pub site: SiteInfo,
    pub authors: Vec<Author>,
    pub collections: Vec<BundleCollection>,
    pub pages: Vec<BundlePage>,
    pub media: Vec<MediaItem>,
    pub menus: Vec<Menu>,
    pub redirects: Vec<Redirect>,
    pub forms: Vec<BundleForm>,
    #[serde(skip_serializing_if = "Theme::is_empty")]
    pub theme: Theme,
    /// What is different at one of many places, for a person to look at.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub decisions: Vec<Decision>,
    /// What the add-on for locations keeps beside their entries.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub places: Option<Places>,
    pub comments: Comments,
    pub notes: Vec<Note>,
}

impl ImportBundle {
    pub fn empty(format: Format) -> Self {
        Self {
            format,
            site: SiteInfo::default(),
            authors: Vec::new(),
            collections: Vec::new(),
            pages: Vec::new(),
            media: Vec::new(),
            menus: Vec::new(),
            redirects: Vec::new(),
            forms: Vec::new(),
            theme: Theme::default(),
            decisions: Vec::new(),
            places: None,
            comments: Comments::default(),
            notes: Vec::new(),
        }
    }
}

/// A form of the old site. Blocks of kind `form` name it by its key.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BundleForm {
    pub key: String,
    pub title: String,
    pub fields: Vec<Field>,
    /// Places that show it.
    pub uses: usize,
    /// Only a page had it, not the list of forms of the old site.
    #[serde(skip)]
    pub is_drawn: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct SiteInfo {
    pub title: String,
    pub description: String,
    /// Address of the old site without a trailing slash.
    pub url: Option<String>,
    pub language: Option<String>,
}

/// A writer. The email address is for matching team members only: it is never
/// part of the authors collection, which visitors can read.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Author {
    /// Name used by [`BundleItem::author`], and the item slug in the authors
    /// collection.
    pub slug: String,
    pub name: String,
    pub email: Option<String>,
    pub bio: String,
    pub website: Option<String>,
    pub image: Option<MediaRef>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CollectionKind {
    /// Articles: the main reason for the import.
    Posts,
    /// Categories, tags and other groupings.
    Terms,
    Authors,
    Other,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BundleCollection {
    /// Unique in the bundle; field targets and redirects use it. Also a slug.
    pub key: String,
    pub kind: CollectionKind,
    pub name: String,
    pub singular: String,
    /// Path in front of its items at the old site, when all items share one.
    pub route: Option<String>,
    /// Nothing in the file says which of its items were public. They count as
    /// drafts until a person says something else.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub is_silent: bool,
    pub fields: Vec<FieldSpec>,
    pub items: Vec<BundleItem>,
    /// The design of the page of each item, when the old pages had one. Its
    /// bindings name this collection and its fields as they are called here.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub template: Option<Layout>,
}

/// Names of the fields an item carries as members of its own.
pub const TITLE: &str = "title";
pub const EXCERPT: &str = "excerpt";
pub const BODY: &str = "body";
pub const IMAGE: &str = "image";
pub const AUTHOR: &str = "author";
/// Key of the collection made from the authors.
pub const AUTHORS: &str = "authors";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FieldKind {
    Text,
    LongText,
    RichText,
    Number,
    Date,
    DateTime,
    Bool,
    Select,
    Image,
    Gallery,
    File,
    Url,
    Email,
    Color,
    Ref,
    MultiRef,
    /// Rows of the same few fields.
    Repeater,
    Json,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FieldSpec {
    /// `[a-z][a-z0-9_]*`, unique in the collection.
    pub key: String,
    /// The key it gets here, when that is another one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rename: Option<String>,
    /// Label for people.
    pub name: String,
    /// What the export calls it.
    pub source: String,
    pub kind: FieldKind,
    pub required: bool,
    /// Collection a `ref` or `multiref` points into.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// Choices of a `select`, sorted, and whether several can be picked.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub multiple: bool,
    /// What people read instead of a choice.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub labels: BTreeMap<String, String>,
    /// The fields of a row of a `repeater`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<FieldSpec>,
    #[serde(skip_serializing_if = "Day::is_no")]
    pub day: Day,
}

/// Whether a field holds the day its item was published.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Day {
    #[default]
    No,
    /// It is only called `date`, so it may as well be the day of an event.
    Maybe,
    Yes,
}

impl Day {
    fn is_no(&self) -> bool {
        *self == Self::No
    }
}

impl FieldSpec {
    pub fn new(key: &str, name: &str, kind: FieldKind) -> Self {
        Self {
            key: key.to_owned(),
            rename: None,
            name: name.to_owned(),
            source: name.to_owned(),
            kind,
            required: false,
            target: None,
            choices: Vec::new(),
            multiple: false,
            labels: BTreeMap::new(),
            fields: Vec::new(),
            day: Day::No,
        }
    }

    pub fn source(mut self, source: &str) -> Self {
        source.clone_into(&mut self.source);
        self
    }

    pub fn required(mut self) -> Self {
        self.required = true;
        self
    }

    pub fn called(mut self, key: &str) -> Self {
        self.rename = Some(key.to_owned());
        self
    }

    pub fn rows(mut self, fields: Vec<FieldSpec>) -> Self {
        self.fields = fields;
        self
    }

    pub fn target(mut self, collection: &str) -> Self {
        self.target = Some(collection.to_owned());
        self
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    #[default]
    Draft,
    Published,
}

/// Milliseconds since 1970, UTC.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Dates {
    pub created: Option<i64>,
    pub updated: Option<i64>,
    pub published: Option<i64>,
    /// Was waiting to go live at this time. Imported as a draft.
    pub scheduled: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct SeoFields {
    pub title: Option<String>,
    pub description: Option<String>,
    pub image: Option<MediaRef>,
    pub canonical: Option<String>,
    pub noindex: bool,
}

/// Points at [`MediaItem::key`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct MediaRef {
    pub key: String,
    pub alt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", content = "value", rename_all = "lowercase")]
pub enum FieldValue {
    /// Text, long text, URL, email, colour, or one choice.
    Text(String),
    /// Sanitised HTML.
    RichText(String),
    Number(serde_json::Number),
    Bool(bool),
    /// `YYYY-MM-DD`.
    Date(String),
    /// Milliseconds since 1970, UTC.
    DateTime(i64),
    /// An image or a file.
    Media(MediaRef),
    Gallery(Vec<MediaRef>),
    /// Slugs in the field's target collection.
    Refs(Vec<String>),
    Choices(Vec<String>),
    /// Rows of a repeater, by the key of the field in it.
    Rows(Vec<BTreeMap<String, FieldValue>>),
    Json(Value),
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct BundleItem {
    /// Where it comes from: a post id, a file, a row.
    pub id: String,
    pub slug: String,
    pub title: String,
    /// The file gives no title, so this one is made up. It stays a draft until
    /// somebody has looked at it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub is_untitled: bool,
    pub status: Status,
    pub dates: Dates,
    /// [`Author::slug`].
    pub author: Option<String>,
    pub seo: SeoFields,
    pub excerpt: Option<String>,
    /// Rich text. Links to the old site are root-relative old paths and image
    /// sources are media keys, for [`super::rewrite`] to replace.
    pub body: Option<String>,
    pub image: Option<MediaRef>,
    /// Every other field by [`FieldSpec::key`], groupings included.
    pub values: BTreeMap<String, FieldValue>,
    /// Address at the old site, as published there. Also for one that only may
    /// have been, in a collection that [`BundleCollection::is_silent`].
    pub old_address: Option<String>,
    pub comments: usize,
}

impl BundleItem {
    /// The value of a field, also of those that are members of the item.
    pub fn value(&self, key: &str) -> Option<FieldValue> {
        match key {
            TITLE => Some(FieldValue::Text(self.title.clone())),
            EXCERPT => self.excerpt.clone().map(FieldValue::Text),
            BODY => self.body.clone().map(FieldValue::RichText),
            IMAGE if self.image.is_some() => self.image.clone().map(FieldValue::Media),
            AUTHOR if self.author.is_some() => {
                self.author.clone().map(|a| FieldValue::Refs(vec![a]))
            }
            _ => self.values.get(key).cloned(),
        }
    }

    /// Whether the field holds something, without copying it.
    pub fn has(&self, key: &str) -> bool {
        match key {
            TITLE => !self.title.is_empty(),
            EXCERPT => self.excerpt.is_some(),
            BODY => self.body.is_some(),
            IMAGE if self.image.is_some() => true,
            AUTHOR if self.author.is_some() => true,
            _ => self.values.contains_key(key),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct BundlePage {
    pub id: String,
    /// `a/b/c`, or `""` for the home page.
    pub path: String,
    pub title: String,
    pub status: Status,
    pub dates: Dates,
    pub author: Option<String>,
    pub seo: SeoFields,
    /// Rich text, with the same links and images as [`BundleItem::body`].
    pub body: String,
    /// Blocks instead of a text, for pages that are web pages already.
    pub layout: Option<Layout>,
    pub image: Option<MediaRef>,
    pub old_address: Option<String>,
    /// Order among its neighbours.
    pub position: i64,
    pub comments: usize,
}

/// A page as blocks. Files are named by their media key.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Layout {
    pub tree: Node,
    pub extras: NodeExtras,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaSource {
    /// To be downloaded.
    Url(String),
    /// A file in the uploaded archive.
    Archive(String),
    /// Was written into the page itself.
    Inline(#[serde(skip)] Vec<u8>),
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MediaItem {
    /// Unique in the bundle. The address itself for [`MediaSource::Url`].
    pub key: String,
    pub source: MediaSource,
    pub file_name: String,
    pub title: String,
    pub alt: String,
    pub caption: String,
    /// Places that show it. 0 means it is only in the old media library.
    pub uses: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    Page(String),
    Item { collection: String, slug: String },
    Url(String),
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Menu {
    pub name: String,
    pub items: Vec<MenuItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MenuItem {
    pub label: String,
    pub target: Target,
    pub children: Vec<MenuItem>,
}

/// An old address and what answers for it now.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Redirect {
    /// As the old site served it, with its leading slash.
    pub from: String,
    pub to: Target,
}

/// Comments stay behind; people should know how many.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Comments {
    pub total: usize,
    pub approved: usize,
}
