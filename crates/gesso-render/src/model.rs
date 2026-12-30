//! Render input types. Names are prefixed so they do not collide with
//! `gesso_core::content::{Node, Page, Site}`.
//!
//! Node kinds match the alpha set from the canvas issue: section, container,
//! heading, text, image, button, link, collection list.

use crate::shelf::Html;
use gesso_core::blocks::Looks;
use gesso_core::content::{Binding, ListConfig, SortKey};
use gesso_core::zone::Zone;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A site to publish: pages plus the collections those pages may list.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RenderSite {
    /// Display name, used by feeds and the page shown while there is no home.
    pub name: String,
    /// Origin used for canonical URLs and the sitemap, with no trailing slash.
    /// Empty while the site has no public address; canonical links and the
    /// sitemap are then left out.
    pub base_url: String,
    /// `html lang` value. Defaults to `"en"` when empty.
    pub lang: String,
    /// The zone that days and times on the pages are in.
    #[serde(default, skip_serializing_if = "Zone::is_utc")]
    pub zone: Zone,
    pub pages: Vec<RenderPage>,
    pub collections: Vec<Collection>,
    /// `/media/<hash>.<ext>` icon, already sanitized.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub favicon: Option<String>,
    /// `https://` webfont stylesheet URL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub webfont_href: Option<String>,
    /// CSS `font-family` to pair with [`Self::webfont_href`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub webfont_family: Option<String>,
    /// Sanitized owner-supplied `<head>` fragment (meta/link/allowlisted scripts).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head_html: Option<String>,
    /// Code from other services that an owner allowed.
    #[serde(default, skip_serializing_if = "crate::OutsideCode::is_empty")]
    pub code: crate::OutsideCode,
    /// Fonts and scripts Gesso adds itself.
    #[serde(default)]
    pub head: HeadAssets,
    /// Theme colours, header and footer.
    #[serde(default)]
    pub shell: crate::SiteShell,
    /// Feeds of collections, named in the head of every page.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub feeds: Vec<FeedLink>,
    /// Write `search.json`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub search: bool,
    /// A page has a search box, which looks in [`crate::page_words`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub lookup: bool,
    /// Every language of the site, the main one first. Empty when it has one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub languages: Vec<SiteLanguage>,
    /// Folder of the language of these pages, or nothing for the main one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub folder: String,
    /// These pages are read in the other direction than the design was made for.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mirrored: bool,
}

/// One of several languages of a site.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiteLanguage {
    pub lang: String,
    /// In front of its addresses. Empty for the main one.
    pub folder: String,
    /// What it calls itself.
    pub name: String,
    /// Whether it has a front page.
    pub home: bool,
}

/// The same page in one of the languages, itself too.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Alternate {
    pub lang: String,
    pub slug: String,
}

impl RenderSite {
    /// This site without its pages and collections, for a page that is filled
    /// in already. Items can be many, so they are not copied.
    #[must_use]
    pub fn emptied(&self) -> Self {
        Self {
            name: self.name.clone(),
            base_url: self.base_url.clone(),
            lang: self.lang.clone(),
            zone: self.zone.clone(),
            pages: Vec::new(),
            collections: Vec::new(),
            favicon: self.favicon.clone(),
            webfont_href: self.webfont_href.clone(),
            webfont_family: self.webfont_family.clone(),
            head_html: self.head_html.clone(),
            code: self.code.clone(),
            head: self.head.clone(),
            shell: self.shell.clone(),
            feeds: self.feeds.clone(),
            search: self.search,
            lookup: self.lookup,
            languages: self.languages.clone(),
            folder: self.folder.clone(),
            mirrored: self.mirrored,
        }
    }

    /// The code of another service that a block with this address shows. Not a
    /// page of the site itself, which its frame would not keep apart.
    #[must_use]
    pub fn embed(&self, href: &str) -> Option<&crate::CodeEmbed> {
        let embed = self.code.embed(href)?;
        if embed.is_file() {
            return Some(embed);
        }
        let source = embed.frame_sources().pop()?;
        let own = url::Url::parse(&self.base_url).ok();
        let own = own.as_ref().and_then(url::Url::host_str);
        (source
            .strip_prefix("https://")
            .is_none_or(|host| own != Some(host)))
        .then_some(embed)
    }

    /// The language of the page at `path`, on a site with several.
    #[must_use]
    pub fn language_at(&self, path: &str) -> Option<&SiteLanguage> {
        let first = path.trim_start_matches('/').split('/').next();
        let own = self.languages.iter().skip(1);
        let own = own.into_iter().find(|l| first == Some(&*l.folder));
        own.or(self.languages.first())
    }

    /// The front page in the language of these pages.
    #[must_use]
    pub fn home(&self) -> String {
        let own = self.languages.iter().find(|l| l.folder == self.folder);
        crate::paths::url_path(own.filter(|l| l.home).map_or("", |l| &l.folder))
    }
}

/// Where the feeds of one collection are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeedLink {
    pub title: String,
    /// Path in front of `feed.xml` and `feed.json`, without outer slashes.
    pub route: String,
}

impl FeedLink {
    /// Paths of the files, as redirects lead to them.
    #[must_use]
    pub fn files(&self) -> [String; 2] {
        crate::feeds::FILES.map(|(_, name)| format!("{}/{name}", self.route))
    }
}

/// Fonts the site serves itself, analytics tags, and Gesso's page-view script.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeadAssets {
    /// Replaces [`RenderSite::webfont_href`] when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<FontAsset>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub analytics: Vec<crate::AnalyticsTag>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metrics: Option<crate::MetricsTag>,
    /// Address of the script behind a search box, for the pages that have one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search: Option<String>,
    /// Address of the script that finds a location, for the same.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finder: Option<String>,
}

/// `@font-face` rules whose files are part of the site.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FontAsset {
    pub css: FontCss,
    /// Font file worth fetching before the page is laid out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preload: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FontCss {
    /// Written into every page.
    Inline(String),
    /// Path of a stylesheet, for families too large to repeat on each page.
    File(String),
}

impl RenderSite {
    /// A one-page site for tests and benches.
    #[must_use]
    pub fn single(page: RenderPage) -> Self {
        Self {
            name: "test".into(),
            base_url: "https://example.com".into(),
            lang: "en".into(),
            zone: Zone::default(),
            pages: vec![page],
            collections: vec![],
            favicon: None,
            webfont_href: None,
            webfont_family: None,
            head_html: None,
            code: crate::OutsideCode::default(),
            head: HeadAssets::default(),
            shell: crate::SiteShell::default(),
            feeds: vec![],
            search: false,
            lookup: false,
            languages: Vec::new(),
            folder: String::new(),
            mirrored: false,
        }
    }
}

/// One page. `tree` is the layout root.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RenderPage {
    pub id: String,
    /// Empty, `/` or `index` is the home page. Otherwise `[a-z0-9-]+` segments
    /// with a slash between them.
    pub slug: String,
    pub title: String,
    /// ISO-8601 timestamp for sitemap `<lastmod>`, if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    #[serde(default)]
    pub seo: Seo,
    pub tree: RenderNode,
    /// Set for the page of an item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<ItemInfo>,
    /// Pages above this one, the front page first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub crumbs: Vec<Crumb>,
    /// The list of this page that goes on at other addresses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paging: Option<PageLinks>,
    /// Where it is in every language that has it, itself too.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alternates: Vec<Alternate>,
    /// It tells social networks about itself without being asked, also with a
    /// picture that it shows. Not on a page that went online before Gesso did so.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tells: bool,
    /// The business behind the site as search engines read it, on the front page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub about: Option<serde_json::Value>,
}

/// What a page about an item says about it to search engines.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemInfo {
    /// Name of the collection.
    pub section: String,
    /// It is something to read, not a product or a person.
    pub article: bool,
    /// In UTC, like `2026-12-31T09:30:00Z`.
    pub published_at: String,
    pub updated_at: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub authors: Vec<Person>,
    /// Leave it out of `search.json`, `llms.txt` and the page statistics.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub private: bool,
    /// The location it is about, for search engines.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
    pub name: String,
    /// Path of their page on this site.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Crumb {
    pub title: String,
    pub slug: String,
}

/// Place of a page in a list that is spread over several.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageLinks {
    /// Node id of the list. The links stand below it.
    pub node: String,
    /// From 1.
    pub page: u32,
    pub pages: u32,
    /// The first page has the newest, and the others are counted from the
    /// oldest end: page 2 is the last one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub from_oldest: bool,
}

impl RenderPage {
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        slug: impl Into<String>,
        title: impl Into<String>,
        tree: RenderNode,
    ) -> Self {
        Self {
            id: id.into(),
            slug: slug.into(),
            title: title.into(),
            updated_at: None,
            seo: Seo::default(),
            tree,
            item: None,
            crumbs: Vec::new(),
            paging: None,
            alternates: Vec::new(),
            tells: false,
            about: None,
        }
    }

    /// Which page of its list this is, from 1.
    #[must_use]
    pub fn number(&self) -> u32 {
        self.paging.as_ref().map_or(1, |p| p.page.max(1))
    }

    /// Its own address: `blog/page/2` for the second page of `blog`.
    #[must_use]
    pub fn path(&self) -> String {
        crate::paths::page_path(&self.slug, self.number())
    }
}

/// What the sitemap, feeds and page statistics need from a page. Kept apart
/// from [`RenderPage`] so an incremental publish can build those files
/// without loading the tree of every page.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageMeta {
    pub slug: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canonical: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub noindex: bool,
    pub words: u32,
    pub headings: u32,
    /// Name of the collection, on the page of an item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    /// See [`ItemInfo::private`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub private: bool,
    /// A later page of a list. It repeats the page before it, so only its
    /// address counts.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub continued: bool,
    /// The words on the page, for `search.json`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// The first words of a page without a description, for the search box.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<String>,
    /// Hash of [`crate::page_words`], when the search box finds the page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said: Option<String>,
    /// For the site's security policy.
    #[serde(default)]
    pub outside: crate::Outside,
}

impl PageMeta {
    #[must_use]
    pub fn of(site: &RenderSite, page: &RenderPage) -> Self {
        Self::with_words(site, page).0
    }

    /// Also what the search box finds the page by, if it does.
    #[must_use]
    pub fn with_words(site: &RenderSite, page: &RenderPage) -> (Self, Option<String>) {
        let tree = crate::resolve::resolved(site, &page.tree);
        let continued = page.number() > 1;
        let private = page.item.as_ref().is_some_and(|item| item.private);
        let listed = !continued && !private && !page.seo.noindex;
        let text = (listed && (site.search || site.lookup)).then(|| crate::search::words_of(&tree));
        let line = text.as_deref().filter(|_| site.lookup);
        let line = line.map(|text| crate::excerpt(text, crate::lookup::LINE));
        let mut meta = Self {
            slug: page.path(),
            title: page.title.clone(),
            updated_at: page.updated_at.clone(),
            description: page.seo.description.clone().filter(|d| !d.is_empty()),
            canonical: page.seo.canonical.clone(),
            noindex: page.seo.noindex,
            words: crate::ext::count_words(&tree),
            headings: crate::ext::heading_count(&tree),
            section: page.item.as_ref().map(|item| item.section.clone()),
            private,
            continued,
            line: line.filter(|_| page.seo.description.as_deref().is_none_or(str::is_empty)),
            text: text.filter(|_| site.search),
            said: None,
            outside: crate::Outside::of(&tree),
        };
        let words = (listed && site.lookup).then(|| crate::lookup::page_words(&meta, &tree));
        meta.said = words.as_deref().map(crate::lookup::hash_of);
        (meta, words)
    }
}

/// Optional SEO fields stored on the page (`seo_json` in the architecture draft).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seo {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub social_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub social_description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub social_image: Option<String>,
    /// The social image as the media library knows it. Its address stands in
    /// for `social_image` when that is not set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<ImageAsset>,
    /// Enable social tags with fallback values for pages edited in the SEO panel.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub metadata_enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Override the canonical URL. Still sanitized before emit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canonical: Option<String>,
    #[serde(default)]
    pub noindex: bool,
}

/// One element in the layout tree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RenderNode {
    pub id: String,
    pub kind: RenderNodeKind,
    #[serde(default)]
    pub style: Style,
    /// Id of the text or button style of the site it wears.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<String>,
    /// Ids of the block styles of the site it wears.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub classes: Vec<String>,
    /// Literal text. A binding takes its place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Treat `text` (or a bound rich-text field) as HTML and sanitize it.
    #[serde(default)]
    pub rich: bool,
    /// What the node shows from an item. [`Resolver`](crate::Resolver) puts the
    /// values in its place; a node without an item keeps its own content.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binding: Option<Binding>,
    /// How a bound date or number is written, like `date:long`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    /// Machine-readable date behind `text`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub datetime: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub href: Option<String>,
    /// Stable HTML `id` from extras (`anchor`). Survives template instantiate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<String>,
    /// Heading level 1–6. Defaults to 2.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<ImageAsset>,
    /// Media library images that rich `text` shows, by address.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    /// One without `src` was deleted, and nothing is shown in its place.
    pub text_images: BTreeMap<String, ImageAsset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub special: Option<crate::Special>,
    /// What it says about locations. [`crate::local::fit`] reads it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local: Option<Box<crate::local::LocalRule>>,
    #[serde(default)]
    pub children: Vec<RenderNode>,
}

impl RenderNode {
    /// Lead its links, those in its text and those of its children where `to`
    /// says.
    pub fn relink(&mut self, to: &mut dyn FnMut(&str) -> Option<String>) {
        if let Some(new) = self.href.as_deref().and_then(&mut *to) {
            self.href = Some(new);
        }
        if let Some(text) = self.text.as_mut().filter(|_| self.rich) {
            if let Some(new) = crate::richtext::relink_rich_text(text, to) {
                *text = new;
            }
        }
        for child in &mut self.children {
            child.relink(to);
        }
    }

    /// Which styles of the site it can wear.
    #[must_use]
    pub fn looks(&self) -> Option<Looks> {
        match self.kind {
            RenderNodeKind::Heading
            | RenderNodeKind::Text
            | RenderNodeKind::Link
            | RenderNodeKind::Accordion
            | RenderNodeKind::Logo => Some(Looks::Text),
            RenderNodeKind::Button => Some(Looks::Button),
            _ => None,
        }
    }

    #[must_use]
    pub fn new(id: impl Into<String>, kind: RenderNodeKind) -> Self {
        Self {
            id: id.into(),
            kind,
            style: Style::default(),
            look: None,
            classes: Vec::new(),
            text: None,
            rich: false,
            binding: None,
            format: None,
            datetime: None,
            href: None,
            anchor: None,
            level: None,
            image: None,
            text_images: BTreeMap::new(),
            special: None,
            local: None,
            children: Vec::new(),
        }
    }

    #[must_use]
    pub fn with_text(mut self, text: impl Into<String>) -> Self {
        self.text = Some(text.into());
        self
    }

    #[must_use]
    pub fn with_rich(mut self, html: impl Into<String>) -> Self {
        self.text = Some(html.into());
        self.rich = true;
        self
    }

    #[must_use]
    pub fn with_binding(mut self, binding: Binding) -> Self {
        self.binding = Some(binding);
        self
    }

    /// Show this field of the item around the node.
    #[must_use]
    pub fn with_bind(self, field: impl Into<String>) -> Self {
        self.with_binding(Binding {
            field: Some(field.into()),
            ..Binding::default()
        })
    }

    #[must_use]
    pub fn with_format(mut self, format: impl Into<String>) -> Self {
        self.format = Some(format.into());
        self
    }

    #[must_use]
    pub fn with_href(mut self, href: impl Into<String>) -> Self {
        self.href = Some(href.into());
        self
    }

    #[must_use]
    pub fn with_anchor(mut self, anchor: impl Into<String>) -> Self {
        self.anchor = Some(anchor.into());
        self
    }

    #[must_use]
    pub fn with_level(mut self, level: u8) -> Self {
        self.level = Some(level);
        self
    }

    #[must_use]
    pub fn with_image(mut self, image: ImageAsset) -> Self {
        self.image = Some(image);
        self
    }

    #[must_use]
    pub fn with_special(mut self, special: crate::Special) -> Self {
        self.special = Some(special);
        self
    }

    /// Repeat the children for the items of a collection.
    #[must_use]
    pub fn with_collection(self, slug: impl Into<String>) -> Self {
        self.with_list(slug, ListConfig::default())
    }

    #[must_use]
    pub fn with_list(self, slug: impl Into<String>, list: ListConfig) -> Self {
        self.with_binding(Binding {
            collection: slug.into(),
            list: Some(list),
            ..Binding::default()
        })
    }

    #[must_use]
    pub fn with_style_prop(mut self, prop: impl Into<String>, value: impl Into<String>) -> Self {
        self.style.props.insert(prop.into(), value.into());
        self
    }

    #[must_use]
    pub fn with_child(mut self, child: RenderNode) -> Self {
        self.children.push(child);
        self
    }

    #[must_use]
    pub fn with_children(mut self, children: Vec<RenderNode>) -> Self {
        self.children = children;
        self
    }
}

/// Alpha node kinds. Unknown values deserialize as [`RenderNodeKind::Unknown`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RenderNodeKind {
    Section,
    Container,
    Heading,
    Text,
    Image,
    Button,
    Link,
    CollectionList,
    Embed,
    Icon,
    Video,
    Divider,
    /// Its text is the line that opens it.
    Accordion,
    Form,
    Logo,
    Menu,
    List,
    /// The words come first and who said them last.
    Quote,
    /// Its children are the rows, and theirs the cells.
    Table,
    /// Its children are texts that fold out.
    Tabs,
    Code,
    Audio,
    /// The way from the home page to this one.
    Breadcrumbs,
    /// The headings of the page, down to its `level`.
    Contents,
    Search,
    /// Drawn from [`RenderSite::shell`]. The site puts them around a page;
    /// they are never part of a stored one.
    SiteHeader,
    SiteFooter,
    /// The blocks of the page itself, between what the site puts around them.
    /// It has no element of its own.
    Content,
    /// Buttons for light and dark colours.
    Modes,
    /// The other languages of the site.
    Languages,
    /// Drawn by the add-on that brings it.
    Addon,
    /// Where the server puts HTML into a page that is already written. See
    /// [`crate::own_page`].
    Slot,
    #[serde(other)]
    Unknown,
}

/// The style of a block.
///
/// Property names are CSS kebab-case (`font-size`). Values are sanitized before
/// they are emitted; `url(` is rejected so background images cannot inject CSS.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Style {
    #[serde(default)]
    pub props: BTreeMap<String, String>,
    /// What only applies at a width, in dark mode or in a state, by the whole
    /// key: `mobile:font-size`. See [`Key`](gesso_core::css::Key).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub when: BTreeMap<String, String>,
}

impl Style {
    /// From a stored style map. Names and values are checked when they are
    /// written.
    #[must_use]
    pub fn of(map: &BTreeMap<String, String>) -> Self {
        let mut style = Self::default();
        for (key, value) in map {
            style.set(key, value.clone());
        }
        style
    }

    pub fn set(&mut self, key: &str, value: String) {
        let map = match key.contains(':') {
            true => &mut self.when,
            false => &mut self.props,
        };
        map.insert(key.to_owned(), value);
    }

    /// As it is stored.
    pub(crate) fn entries(&self) -> impl Iterator<Item = (String, String)> + '_ {
        let all = self.props.iter().chain(&self.when);
        all.map(|(key, value)| (key.clone(), value.clone()))
    }
}

/// An image and its resized variants (see the media issue: 480 / 960 / 1600),
/// or another file of the library that rich text shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageAsset {
    pub src: String,
    #[serde(default)]
    pub alt: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(default)]
    pub variants: Vec<ImageVariant>,
    /// Captions of a video.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub captions: Vec<CaptionAsset>,
}

/// The captions of a video in one language, as a WebVTT file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptionAsset {
    pub src: String,
    pub language: String,
    pub label: String,
    /// Shown without being asked for.
    #[serde(default)]
    pub default: bool,
}

impl ImageAsset {
    #[must_use]
    pub fn new(src: impl Into<String>, alt: impl Into<String>) -> Self {
        Self {
            src: src.into(),
            alt: alt.into(),
            width: None,
            height: None,
            variants: Vec::new(),
            captions: Vec::new(),
        }
    }

    #[must_use]
    pub fn with_size(mut self, width: u32, height: u32) -> Self {
        self.width = Some(width);
        self.height = Some(height);
        self
    }

    #[must_use]
    pub fn with_variant(mut self, src: impl Into<String>, width: u32) -> Self {
        self.variants.push(ImageVariant::raster(src, width));
        self
    }
}

/// One width in a `srcset`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageVariant {
    pub src: String,
    pub width: u32,
    /// `image/webp` for sidecars; omitted for the original JPEG/PNG/GIF encoding.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime: Option<String>,
    /// Its file is larger than the one it was made from, as it can be with few
    /// colors and sharp edges. No reason to show it in place of that.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub heavier: bool,
}

impl ImageVariant {
    #[must_use]
    pub fn raster(src: impl Into<String>, width: u32) -> Self {
        Self {
            src: src.into(),
            width,
            mime: None,
            heavier: false,
        }
    }

    #[must_use]
    pub fn webp(src: impl Into<String>, width: u32) -> Self {
        Self {
            src: src.into(),
            width,
            mime: Some("image/webp".into()),
            heavier: false,
        }
    }

    #[must_use]
    pub fn heavier(mut self, heavier: bool) -> Self {
        self.heavier = heavier;
        self
    }

    #[must_use]
    pub fn is_webp(&self) -> bool {
        self.mime.as_deref() == Some("image/webp")
    }
}

/// A collection whose published items can fill a list node.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Collection {
    pub slug: String,
    /// Order of a list that sets none. Empty: newest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sort: Vec<SortKey>,
    pub items: Vec<CollectionItem>,
}

/// One published item. The renderer does not see drafts; the caller filters.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CollectionItem {
    pub id: String,
    pub slug: String,
    pub title: String,
    /// Address of the item's own page, when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// When it first went online, in UTC.
    #[serde(default)]
    pub published_at: String,
    /// The same in milliseconds. It only tells items of one second apart.
    #[serde(default)]
    pub published_ms: i64,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub author: String,
    /// Place in the order made by hand.
    #[serde(default)]
    pub position: i64,
    pub data: BTreeMap<String, FieldValue>,
}

impl CollectionItem {
    /// Greater is newer. Of items that went online together the one that was
    /// made last is the newest: ids grow with time.
    #[must_use]
    pub fn newer(&self, other: &Self) -> std::cmp::Ordering {
        self.published_at
            .cmp(&other.published_at)
            .then_with(|| self.published_ms.cmp(&other.published_ms))
            .then_with(|| self.id.cmp(&other.id))
    }
}

/// Rich text as stored, and what the media library knows about the images in
/// it, by address. One without an address was deleted, and so was a linked file
/// that is listed here. It is cleaned when it is written, whatever it holds.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RichText {
    pub html: Html,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub images: BTreeMap<String, ImageAsset>,
}

impl From<String> for RichText {
    fn from(html: String) -> Self {
        Self {
            html: html.into(),
            images: BTreeMap::new(),
        }
    }
}

impl From<&str> for RichText {
    fn from(html: &str) -> Self {
        html.to_owned().into()
    }
}

/// A file to download.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileAsset {
    pub src: String,
    pub name: String,
}

/// One choice of a select field.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Picked {
    pub value: String,
    pub label: String,
}

/// The value of one field of an item.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "lowercase")]
pub enum FieldValue {
    Text(String),
    /// Text whose line breaks count.
    LongText(String),
    RichText(RichText),
    Number(f64),
    Date(String),
    /// A moment in UTC, `2026-12-31T09:30:00Z`.
    Time(String),
    Image(ImageAsset),
    Images(Vec<ImageAsset>),
    File(FileAsset),
    Boolean(bool),
    Email(String),
    Choices(Vec<Picked>),
    /// Id of an item.
    Ref(String),
    Refs(Vec<String>),
    Rows(Vec<BTreeMap<String, FieldValue>>),
}
