//! Starter templates shipped in the binary (`templates/*.json` at the repo root).
//!
//! Each file is a small site: the theme, menu, header and footer that all its
//! pages share (`look`), pages as node trees, and collections with the page
//! that lays out an item and a few sample items. IDs in the files are local
//! names. [`instantiate`] replaces them with ULIDs, `{site}` in texts with the
//! name of the site, `{today-3}` in an item with the date three days ago
//! (`{today+3}` is in three days), and `{item:people/ann}` with the ID of that
//! item, which has to come earlier in the file. A picture is `picture:shop` for `templates/pictures/shop.jpg`, and
//! goes into the library with the site; `form:contact` is one of its `forms`.
//!
//! A starter for many trades has `kinds`: the same pages with other words and
//! pictures. `local-business.json` with the kind `hair` is the starter
//! `local-business-hair`.
//!
//! `templates/words/es.json` has every one of these words in Spanish, and
//! `pt-BR.json` in Portuguese: `texts` by the English text, and `addresses` by
//! one part of a path. A site in one of these languages gets the same starter
//! in its own words, so there is one layout for all of them.
//!
//! Whatever a page says counts as made up until somebody changes it. `samples`
//! names the facts among these texts, and `fits` what is true on any site. Of
//! a starter for one `trade`, the other texts are suggestions: they do not keep
//! a page of whoever chose that trade from going online.
//!
//! Pages must not set a font or page colours of their own: they inherit the
//! theme, and use `var(--site-accent)` and the like for the rest.

use crate::appearance::{StarterLook, SITE_NAME};
use crate::content::kits;
use crate::forms;
use crate::http::wire::{Fail, Res};
use crate::http::{ApiError, AppState};
use axum::extract::{Path, Query};
use axum::http::{header, HeaderName};
use axum::response::Html;
use axum::routing::get;
use axum::{Json, Router};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use gesso_core::blocks;
use gesso_core::changes::{extras_into_seo, NodeExtras};
use gesso_core::content::{
    new_id, validate_field_key, validate_id, validate_slug, value, Binding, Collection, Field,
    FieldOptions, FieldType, Item, ItemStatus, Node, Page, Settings, Shape, SortKey, MAX_NAME_LEN,
    PUBLISHED_AT,
};
use gesso_core::languages;
use gesso_core::sections::Sample;
use gesso_db::published::{Approval, PublishedItem, PublishedPage};
use gesso_db::rights::{Because, Right};
use gesso_render::{render_page, RenderOptions, RenderSite};
use rust_embed::Embed;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::str::FromStr;

/// `templates/*.json`, packed by `build.rs`.
#[derive(Embed)]
#[folder = "$OUT_DIR/templates"]
struct Files;

/// `templates/pictures/*.jpg`.
#[derive(Embed)]
#[folder = "$CARGO_MANIFEST_DIR/../../templates/pictures"]
struct Pictures;

/// A starter site loaded from `templates/{id}.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Template {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub look: StarterLook,
    /// It is for one trade, and whoever chose it said that this is theirs. Its
    /// words can then go online as they are, unlike its facts.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub trade: bool,
    /// What is made up and has to be replaced before visitors read it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub samples: Vec<Sample>,
    /// Texts of its pages that nobody has to change.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fits: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kinds: Vec<TemplateKind>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pictures: Vec<TemplatePicture>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forms: Vec<TemplateForm>,
    #[serde(default)]
    pub collections: Vec<TemplateCollection>,
    pub pages: Vec<TemplatePage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemplatePicture {
    /// `shop` is `templates/pictures/shop.jpg`.
    pub name: String,
    /// Its description in the library.
    pub alt: String,
}

/// The same starter for another trade.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemplateKind {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub trade: bool,
    /// In place of those of the starter, one for one.
    pub pictures: Vec<TemplatePicture>,
    /// Text of the starter → its own.
    pub says: HashMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemplateForm {
    pub id: String,
    pub title: String,
    pub fields: Vec<forms::Field>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemplatePage {
    pub slug: String,
    pub title: String,
    #[serde(default)]
    pub seo: Map<String, Value>,
    pub tree: TemplateNode,
}

/// Template layout node. `props` hold extras (`href`, `src`, `alt`, `level`, `label`, `anchor`)
/// that are stored in `seo.import.nodes` after instantiate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemplateNode {
    pub id: String,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub style: Map<String, Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binding: Option<Binding>,
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub props: Map<String, Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<TemplateNode>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemplateCollection {
    /// The kit that its fields and settings come from, for what they do not say here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kit: Option<String>,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub singular_name: String,
    pub slug: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Path in front of its items, which then have pages of their own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_field: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<Settings>,
    #[serde(default)]
    pub fields: Vec<TemplateField>,
    /// The page that lays out one item. Goes live with the samples.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<TemplateLayout>,
    /// Samples, published at once so that lists have something to show.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<TemplateItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemplateLayout {
    pub title: String,
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub seo: Map<String, Value>,
    pub tree: TemplateNode,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemplateItem {
    pub slug: String,
    /// Day it seems to have been published on: `{today-3}`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published: Option<String>,
    /// The locations that have it. All of them without.
    #[serde(default, rename = "where", skip_serializing_if = "Option::is_none")]
    pub at: Option<gesso_core::places::Where>,
    pub data: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemplateField {
    pub name: String,
    pub key: String,
    #[serde(rename = "type")]
    pub field_type: String,
    #[serde(default)]
    pub required: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub help: String,
    #[serde(default, skip_serializing_if = "no_options")]
    pub options: FieldOptions,
}

fn no_options(options: &FieldOptions) -> bool {
    *options == FieldOptions::default()
}

/// Pages, collections and items with fresh IDs, ready to insert.
#[derive(Debug, Clone)]
pub struct Instance {
    pub look: StarterLook,
    pub pages: Vec<Page>,
    pub collections: Vec<(Collection, Vec<Field>)>,
    pub items: Vec<Item>,
    /// ID of a collection, and the page that lays out its items.
    pub templates: Vec<(String, Page)>,
    pub pictures: Vec<Picture>,
    /// Forms with their new ids.
    pub forms: Vec<TemplateForm>,
    /// Entries that only some locations have.
    pub places: Vec<(String, gesso_core::places::Where)>,
    /// Kits of its collections, with the ID of each.
    pub chain: Vec<(String, String)>,
}

/// A picture that a starter brings along.
#[derive(Debug, Clone)]
pub struct Picture {
    /// The library has it under this.
    pub id: String,
    /// File name for the library.
    pub name: String,
    pub alt: String,
    /// Where it is once the library has it.
    pub src: String,
    pub bytes: std::borrow::Cow<'static, [u8]>,
}

impl Picture {
    pub(crate) fn load(spec: &TemplatePicture) -> Result<Self, LoadError> {
        let name = format!("{}.jpg", spec.name);
        let file = Pictures::get(&name).ok_or(LoadError::Invalid("picture"))?;
        let hash = crate::media::content_hash(&file.data);
        Ok(Self {
            src: format!("/media/{hash}.jpg"),
            id: hash,
            name,
            alt: spec.alt.clone(),
            bytes: file.data,
        })
    }
}

/// What the names of a file stand for on one site.
struct Names<'a> {
    site: &'a str,
    /// `picture:shop` and `form:contact`.
    own: HashMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadError {
    NotFound,
    Invalid(&'static str),
    Conflict,
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/templates", get(list_templates))
        .route("/templates/{id}", get(get_template))
        .route("/templates/{id}/preview", get(preview_template))
}

/// Every shipped template and each of its kinds, sorted by id.
/// `lang` is one of [`gesso_core::languages::SPOKEN`], or English without one.
pub fn list(lang: Option<&str>) -> Result<Vec<Template>, LoadError> {
    let words = Words::of(lang)?;
    let mut out = Vec::new();
    for stem in stems() {
        out.extend(read(&stem, words.as_ref())?);
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(out)
}

pub fn load(id: &str, lang: Option<&str>) -> Result<Template, LoadError> {
    // `local-business-hair` stands in the file of `local-business`.
    let of = |stem: &String| {
        let rest = id.strip_prefix(&**stem);
        rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
    };
    for stem in stems().filter(of) {
        let found = read(&stem, Words::of(lang)?.as_ref())?;
        if let Some(found) = found.into_iter().find(|t| t.id == id) {
            return Ok(found);
        }
    }
    Err(LoadError::NotFound)
}

fn stems() -> impl Iterator<Item = String> {
    Files::iter().filter_map(|name| {
        let stem = name.strip_suffix(".json.br")?;
        (!stem.contains('/')).then(|| stem.to_owned())
    })
}

fn unpacked(name: &str) -> Result<Value, LoadError> {
    let file = Files::get(&format!("{name}.json.br")).ok_or(LoadError::Invalid("missing file"))?;
    let mut text = Vec::new();
    brotli::Decompressor::new(&*file.data, 16 * 1024)
        .read_to_end(&mut text)
        .map_err(|_| LoadError::Invalid("file"))?;
    serde_json::from_slice(&text).map_err(|_| LoadError::Invalid("json"))
}

/// The starters in one file: itself, and one for each of its trades.
fn read(stem: &str, words: Option<&Words>) -> Result<Vec<Template>, LoadError> {
    let file = unpacked(stem)?;
    let kinds: Vec<TemplateKind> = match file.get("kinds") {
        Some(kinds) => serde_json::from_value(kinds.clone()),
        None => Ok(Vec::new()),
    }
    .map_err(|_| LoadError::Invalid("json"))?;
    let mut all = Vec::with_capacity(kinds.len() + 1);
    for kind in &kinds {
        all.push(of_kind(&file, kind)?);
    }
    all.push(file);
    let all = all.into_iter().map(|mut one| {
        if let Some(words) = words {
            words.put(&mut one);
        }
        let id = one["id"].as_str().unwrap_or_default().to_owned();
        parse(one, &id)
    });
    let all: Vec<Template> = all.collect::<Result<_, _>>()?;
    match all.last() {
        Some(own) if own.id == stem => Ok(all),
        _ => Err(LoadError::Invalid("id")),
    }
}

/// What the starters say in another language.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Words {
    /// English text → its own.
    texts: HashMap<String, String>,
    /// One part of a path, as in `/first-steps`, or the name of a place on a
    /// page → its own.
    addresses: HashMap<String, String>,
}

/// Keys whose value is no word that anybody reads, but a name in the program.
const NAMES: [&str; 29] = [
    "day",
    "id",
    "kind",
    "type",
    "key",
    "field",
    "collection",
    "what",
    "look",
    "icon",
    "op",
    "format",
    "dir",
    "font",
    "ink",
    "paper",
    "accent",
    "kit",
    "block",
    "how",
    "repeats",
    "title_field",
    "datetime",
    "opens",
    "closes",
    "published",
    "local",
    "marks",
    "src",
];

/// What a string in the file of a starter is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Is {
    Text,
    /// A path or a part of one.
    Address,
    /// `{item:people/ann}`
    Item,
    /// `region:coast`, the locations with this value.
    Group,
    /// Its language does not matter.
    Name,
}

impl Words {
    fn of(lang: Option<&str>) -> Result<Option<Self>, LoadError> {
        let Some(lang) = lang else { return Ok(None) };
        let words = unpacked(&format!("words/{lang}"))?;
        let words = serde_json::from_value(words).map_err(|_| LoadError::Invalid("words"))?;
        Ok(Some(words))
    }

    /// Every string of a starter with what it is. The name and the description
    /// of the starter itself are said by the editor.
    fn each(file: &mut Value, see: &mut impl FnMut(&mut String, Is)) {
        fn walk(value: &mut Value, path: &mut Vec<String>, see: &mut impl FnMut(&mut String, Is)) {
            match value {
                Value::String(text) => {
                    let is = is(text, path);
                    see(text, is);
                }
                Value::Array(all) => all.iter_mut().for_each(|value| walk(value, path, see)),
                Value::Object(map) => {
                    for (key, value) in map.iter_mut().filter(|(key, _)| *key != "style") {
                        path.push(key.clone());
                        walk(value, path, see);
                        path.pop();
                    }
                }
                _ => {}
            }
        }
        fn is(text: &str, path: &[String]) -> Is {
            let key = path.last().map_or("", String::as_str);
            let above = path.iter().rev().nth(1).map_or("", String::as_str);
            match (above, key) {
                _ if text.starts_with("{item:") => Is::Item,
                ("", "name" | "description") => Is::Name,
                // What `picture:shop` is called, and the name of a list in the API.
                ("pictures", "name") | ("collections", "slug") => Is::Name,
                // The fields that say what search engines read.
                ("seo", _) if path.first().is_some_and(|key| key == "collections") => Is::Name,
                ("where", "groups") => Is::Group,
                (_, "slug" | "route" | "href" | "anchor") => Is::Address,
                (_, key) if NAMES.contains(&key) => Is::Name,
                // `$title` is a field, `{today-3}` a day and `picture:shop` a file.
                _ if ["$", "{today", "picture:", "form:"]
                    .iter()
                    .any(|with| text.starts_with(with) && !is_price(text)) =>
                {
                    Is::Name
                }
                _ => Is::Text,
            }
        }
        /// `$8`, unlike `$title`.
        fn is_price(text: &str) -> bool {
            let number = text.strip_prefix('$');
            number.is_some_and(|number| number.starts_with(|c: char| c.is_ascii_digit()))
        }
        walk(file, &mut Vec::new(), see);
    }

    /// A starter in these words. What has none stays as it is: a test finds it.
    fn put(&self, file: &mut Value) {
        Self::each(file, &mut |text, is| {
            let own = match is {
                Is::Name => None,
                Is::Text => self.texts.get(text.as_str()).cloned(),
                Is::Address => Some(self.path(text)),
                Is::Item => text.rsplit_once('/').map(|(list, slug)| {
                    let slug = self.path(slug.trim_end_matches('}'));
                    format!("{list}/{slug}}}")
                }),
                Is::Group => self.group(text),
            };
            if let Some(own) = own {
                *text = own;
            }
        });
    }

    fn path(&self, path: &str) -> String {
        // `mailto:`, `tel:` and `author.$url` lead elsewhere.
        if path.contains([':', '$', '{']) {
            return path.to_owned();
        }
        let part = |part: &str| {
            let own = self.addresses.get(part);
            own.map_or(part, String::as_str).to_owned()
        };
        let page = |path: &str| path.split('/').map(part).collect::<Vec<_>>().join("/");
        match path.split_once('#') {
            Some((path, place)) => format!("{}#{}", page(path), part(place)),
            None => page(path),
        }
    }

    fn group(&self, name: &str) -> Option<String> {
        let (field, _) = name.split_once(':')?;
        let is_it = |text: &str| gesso_core::places::group(field, text).as_deref() == Some(name);
        let (_, own) = self.texts.iter().find(|(text, _)| is_it(text))?;
        gesso_core::places::group(field, own)
    }
}

/// Copy a template onto `site_id`, giving every page and node a new ULID and
/// putting the name of the site into its texts.
/// `lang` as for [`list`].
pub fn instantiate(
    id: &str,
    site_id: &str,
    site_name: &str,
    lang: Option<&str>,
) -> Result<Instance, LoadError> {
    validate_id(site_id).map_err(|_| LoadError::Invalid("site id"))?;
    let template = load(id, lang)?;
    let now = gesso_db::now_ms();
    let mut names = Names {
        site: site_name,
        own: HashMap::new(),
    };
    let mut ids = HashMap::new();
    let mut pictures = Vec::with_capacity(template.pictures.len());
    for spec in &template.pictures {
        let picture = Picture::load(spec)?;
        let own = format!("picture:{}", spec.name);
        ids.insert(own.clone(), picture.id.clone());
        names.own.insert(own, picture.src.clone());
        pictures.push(picture);
    }
    let mut forms = template.forms;
    for form in &mut forms {
        let own = format!("form:{}", form.id);
        form.id = new_id();
        names.own.insert(own, form.id.clone());
    }
    let mut collections = Vec::with_capacity(template.collections.len());
    let mut items = Vec::new();
    let mut templates = Vec::new();
    let mut places = Vec::new();
    let mut chain = Vec::new();
    for spec in &template.collections {
        let (collection, fields) = materialize_collection(spec, site_id, lang)?;
        if let Some(kit) = &spec.kit {
            chain.push((kit.clone(), collection.id.clone()));
        }
        for item in &spec.items {
            let fill = Fill {
                site_name,
                now,
                ids: &ids,
            };
            let made = materialize_item(item, &collection.id, &fields, &fill)?;
            ids.insert(format!("{}/{}", spec.slug, item.slug), made.id.clone());
            if let Some(at) = &item.at {
                places.push((made.id.clone(), at.clone()));
            }
            items.push(made);
        }
        if let Some(layout) = &spec.template {
            let page = TemplatePage {
                slug: String::new(),
                title: layout.title.clone(),
                seo: layout.seo.clone(),
                tree: layout.tree.clone(),
            };
            let page = materialize_page(&page, site_id, &names)?;
            templates.push((collection.id.clone(), page));
        }
        collections.push((collection, fields));
    }
    let mut slugs = HashSet::new();
    let mut pages = Vec::with_capacity(template.pages.len());
    for page in &template.pages {
        if !slugs.insert(page.slug.as_str()) {
            return Err(LoadError::Invalid("duplicate slug"));
        }
        pages.push(materialize_page(page, site_id, &names)?);
    }
    Ok(Instance {
        look: template.look,
        pages,
        collections,
        items,
        templates,
        pictures,
        forms,
        places,
        chain,
    })
}

/// Insert the template's pages and collections into an existing site, which
/// keeps its own theme and menu.
///
/// Pictures and forms are left to [`crate::import`], which makes new sites.
///
/// Slug conflicts are checked first inside one `BEGIN IMMEDIATE` transaction
/// so a failed apply leaves nothing behind. Template undo is not in this path;
/// it will go through the regular `changes` log and `Patch` inverse later.
pub async fn apply(
    pool: &sqlx::SqlitePool,
    site_id: &str,
    template_id: &str,
) -> Result<Instance, LoadError> {
    let Some(site) = gesso_db::sites::get(pool, site_id).await.map_err(map_db)? else {
        return Err(LoadError::NotFound);
    };
    let lang = spoken(&site.settings);
    let instance = instantiate(template_id, site_id, &site.name, lang)?;
    let mut tx = gesso_db::begin_immediate(pool).await.map_err(map_db)?;

    let page_slugs = gesso_db::pages::slugs_in(&mut tx, site_id)
        .await
        .map_err(map_db)?;
    let collection_slugs = gesso_db::collections::slugs_in(&mut tx, site_id)
        .await
        .map_err(map_db)?;
    if instance
        .pages
        .iter()
        .any(|page| page_slugs.iter().any(|s| s == &page.slug))
        || instance
            .collections
            .iter()
            .any(|(collection, _)| collection_slugs.iter().any(|s| s == &collection.slug))
    {
        return Err(LoadError::Conflict);
    }

    let right = Right::Allowed(Because::ServerMade);
    insert_collections(&mut tx, &instance, right)
        .await
        .map_err(map_db)?;
    for page in &instance.pages {
        create_page_in(&mut tx, page.clone(), right)
            .await
            .map_err(map_db)?;
    }
    tx.commit().await.map_err(|e| map_db(e.into()))?;
    Ok(instance)
}

/// Store a new page the way an edit would: a page around one block, without a
/// style of its own, is that block.
pub(crate) async fn create_page_in(
    conn: &mut sqlx::SqliteConnection,
    mut page: Page,
    right: Right<'_>,
) -> Result<Page, gesso_db::DbError> {
    as_stored(&mut page.tree);
    gesso_db::pages::create_in(conn, page, right).await
}

pub(crate) fn as_stored(tree: &mut Node) {
    if tree.kind == "page" && tree.style.is_empty() && tree.children.len() == 1 {
        *tree = tree.children.remove(0);
    }
}

pub(crate) async fn insert_collections(
    conn: &mut sqlx::SqliteConnection,
    instance: &Instance,
    right: Right<'_>,
) -> Result<(), gesso_db::DbError> {
    // A layout can only have blocks of an add-on that is there.
    if let Some((collection, _)) = instance
        .collections
        .first()
        .filter(|_| !instance.chain.is_empty())
    {
        let (site, addon) = (&collection.site_id, gesso_db::locations::EXTENSION);
        gesso_db::extensions::install(conn, site, addon, &Map::new()).await?;
    }
    for (collection, fields) in &instance.collections {
        gesso_db::collections::create_in(conn, collection.clone()).await?;
        for field in fields {
            gesso_db::collections::create_field_in(conn, field.clone()).await?;
        }
    }
    for item in &instance.items {
        let item = gesso_db::items::create_in(conn, item.clone()).await?;
        gesso_db::items::mark_sample_in(conn, &item.id).await?;
    }
    for (collection, page) in &instance.templates {
        let page = page.clone();
        let page = gesso_db::pages::create_template_in(conn, collection, page, right).await?;
        // Ready for the first item somebody publishes. Until then nobody sees it.
        gesso_db::published::publish_page_in(conn, &page.id, Approval::Bypassed).await?;
    }
    set_up_locations(conn, instance).await
}

/// A starter for a chain of shops turns on the add-on that it is made for.
async fn set_up_locations(
    conn: &mut sqlx::SqliteConnection,
    instance: &Instance,
) -> Result<(), gesso_db::DbError> {
    use gesso_db::locations::{self, ListKind};
    let of = |kit: &str| {
        let found = instance.chain.iter().find(|(id, _)| id == kit);
        found.map(|(_, collection)| collection.as_str())
    };
    let Some(places) = of("locations") else {
        return Ok(());
    };
    let site = &instance.collections[0].0.site_id;
    locations::set_site_in(conn, site, places, &locations::Rules::default()).await?;
    for (kit, kind, own_pages) in [
        ("services", ListKind::Services, true),
        ("offers", ListKind::Offers, false),
    ] {
        if let Some(list) = of(kit) {
            locations::set_list_in(conn, site, list, Some((kind, own_pages))).await?;
        }
    }
    for (item, at) in &instance.places {
        let rule = locations::For {
            owner: None,
            at: at.clone(),
        };
        locations::set_for_in(conn, item, &rule).await?;
    }
    Ok(())
}

fn map_db(err: gesso_db::DbError) -> LoadError {
    match err {
        gesso_db::DbError::Conflict | gesso_db::DbError::Address(_) => LoadError::Conflict,
        gesso_db::DbError::NotFound => LoadError::NotFound,
        _ => LoadError::Invalid("db"),
    }
}

/// The pictures that a starter puts into the library.
pub(crate) fn pictures(template_id: &str, lang: Option<&str>) -> Result<Vec<Picture>, LoadError> {
    let template = load(template_id, lang)?;
    template.pictures.iter().map(Picture::load).collect()
}

/// The language that a site with these settings gets its first words in.
pub(crate) fn spoken(settings: &Map<String, Value>) -> Option<&'static str> {
    languages::spoken(languages::Languages::of(settings).main())
}

fn parse(file: Value, file_id: &str) -> Result<Template, LoadError> {
    let template: Template =
        serde_json::from_value(file).map_err(|_| LoadError::Invalid("json"))?;
    if template.id != file_id {
        return Err(LoadError::Invalid("id"));
    }
    validate_slug(&template.id, false).map_err(|_| LoadError::Invalid("id"))?;
    if template.name.trim().is_empty() || template.name.len() > MAX_NAME_LEN {
        return Err(LoadError::Invalid("name"));
    }
    if template.pages.is_empty() {
        return Err(LoadError::Invalid("pages"));
    }
    if !template.look.valid() {
        return Err(LoadError::Invalid("look"));
    }
    let mut page_slugs = HashSet::new();
    for page in &template.pages {
        if !page_slugs.insert(page.slug.as_str()) {
            return Err(LoadError::Invalid("duplicate slug"));
        }
        check_page(page)?;
    }
    let mut collection_slugs = HashSet::new();
    for collection in &template.collections {
        if !collection_slugs.insert(collection.slug.as_str()) {
            return Err(LoadError::Invalid("duplicate collection"));
        }
        check_collection(collection)?;
    }
    Ok(template)
}

/// The starter in `file` with the words and pictures of `kind`.
fn of_kind(file: &Value, kind: &TemplateKind) -> Result<Value, LoadError> {
    fn say(value: &mut Value, says: &HashMap<String, String>) {
        match value {
            Value::String(text) => {
                if let Some(own) = says.get(text.as_str()) {
                    text.clone_from(own);
                }
            }
            Value::Array(all) => all.iter_mut().for_each(|value| say(value, says)),
            Value::Object(map) => map.values_mut().for_each(|value| say(value, says)),
            _ => {}
        }
    }
    let mut own = file.clone();
    let pictures = own["pictures"].take();
    let pictures: Vec<TemplatePicture> =
        serde_json::from_value(pictures).map_err(|_| LoadError::Invalid("json"))?;
    let mut says = kind.says.clone();
    for (old, new) in pictures.iter().zip(&kind.pictures) {
        says.insert(old.alt.clone(), new.alt.clone());
        says.insert(
            format!("picture:{}", old.name),
            format!("picture:{}", new.name),
        );
    }
    if let Some(own) = own.as_object_mut() {
        own.remove("kinds");
    }
    say(&mut own, &says);
    let id = own["id"].as_str().unwrap_or_default();
    own["id"] = format!("{id}-{}", kind.id).into();
    own["name"] = kind.name.as_str().into();
    own["trade"] = kind.trade.into();
    own["pictures"] = serde_json::to_value(&kind.pictures).unwrap_or_default();
    Ok(own)
}

fn check_page(page: &TemplatePage) -> Result<(), LoadError> {
    validate_slug(&page.slug, true).map_err(|_| LoadError::Invalid("slug"))?;
    check_layout(&page.title, &page.tree)
}

fn check_layout(title: &str, tree: &TemplateNode) -> Result<(), LoadError> {
    if title.trim().is_empty() || title.len() > MAX_NAME_LEN {
        return Err(LoadError::Invalid("title"));
    }
    check_tree(tree, &mut HashSet::new(), 0, &mut 0)
}

fn check_collection(collection: &TemplateCollection) -> Result<(), LoadError> {
    if collection.name.trim().is_empty() || collection.name.len() > MAX_NAME_LEN {
        return Err(LoadError::Invalid("collection name"));
    }
    validate_slug(&collection.slug, false).map_err(|_| LoadError::Invalid("collection slug"))?;
    let mut keys = HashSet::new();
    for field in &collection.fields {
        if field.name.trim().is_empty() || field.name.len() > MAX_NAME_LEN {
            return Err(LoadError::Invalid("field name"));
        }
        validate_field_key(&field.key).map_err(|_| LoadError::Invalid("field key"))?;
        if !keys.insert(field.key.as_str()) {
            return Err(LoadError::Invalid("duplicate field"));
        }
        FieldType::from_str(&field.field_type).map_err(|_| LoadError::Invalid("field type"))?;
    }
    match &collection.template {
        Some(layout) => check_layout(&layout.title, &layout.tree),
        None => Ok(()),
    }
}

fn check_tree(
    node: &TemplateNode,
    seen: &mut HashSet<String>,
    depth: usize,
    nodes: &mut usize,
) -> Result<(), LoadError> {
    if depth > gesso_core::content::MAX_TREE_DEPTH {
        return Err(LoadError::Invalid("tree"));
    }
    *nodes += 1;
    if *nodes > gesso_core::content::MAX_TREE_NODES {
        return Err(LoadError::Invalid("tree"));
    }
    if node.id.trim().is_empty() || !seen.insert(node.id.clone()) {
        return Err(LoadError::Invalid("node id"));
    }
    // A page of several sections has a root of its own around them.
    if blocks::block(&node.kind).is_none() && !(depth == 0 && node.kind == "page") {
        return Err(LoadError::Invalid("kind"));
    }
    if !node.props.is_empty() && !props_ok(&node.kind, &node.props) {
        return Err(LoadError::Invalid("props"));
    }
    for key in node.style.keys() {
        match gesso_core::css::normalize_style_key(key) {
            Some(norm) if norm == *key => {}
            _ => return Err(LoadError::Invalid("style")),
        }
    }
    for child in &node.children {
        check_tree(child, seen, depth + 1, nodes)?;
    }
    Ok(())
}

fn props_ok(kind: &str, props: &Map<String, Value>) -> bool {
    props.iter().all(|(key, value)| {
        let key = if key == "text" {
            blocks::text_prop(kind)
        } else {
            key
        };
        let words = value.as_str().unwrap_or_default();
        let good = match (kind, key) {
            // They are looked up when the site is made.
            ("form", "form") => return words.starts_with("form:"),
            ("image", "src") if words.starts_with("picture:") => return true,
            ("embed", "href") => gesso_render::parse_embed(words).is_some(),
            ("button", "label") => !words.is_empty() && words.len() <= 200,
            _ => true,
        };
        good && blocks::prop(kind, key).is_some_and(|prop| prop.accepts(value))
    })
}

fn named(value: &Value, site_name: &str) -> Value {
    match value {
        Value::String(s) => Value::String(s.replace(SITE_NAME, site_name)),
        Value::Array(all) => all.iter().map(|v| named(v, site_name)).collect(),
        Value::Object(map) => Value::Object(named_map(map, site_name)),
        other => other.clone(),
    }
}

fn named_map(map: &Map<String, Value>, site_name: &str) -> Map<String, Value> {
    map.iter()
        .map(|(key, value)| (key.clone(), named(value, site_name)))
        .collect()
}

fn materialize_page(
    page: &TemplatePage,
    site_id: &str,
    names: &Names<'_>,
) -> Result<Page, LoadError> {
    let mut extras = NodeExtras::new();
    let mut tree = rewrite_node(&page.tree, names, &mut extras);
    let id = new_id();
    if tree.kind == "page" {
        tree.id.clone_from(&id);
    }
    let mut seo = named_map(&page.seo, names.site);
    extras_into_seo(&mut seo, &extras);
    let page = Page {
        id,
        site_id: site_id.into(),
        slug: page.slug.clone(),
        title: page.title.clone(),
        tree,
        seo,
        updated_at: 0,
    };
    page.validate().map_err(|_| LoadError::Invalid("page"))?;
    Ok(page)
}

pub(crate) fn materialize_collection(
    spec: &TemplateCollection,
    site_id: &str,
    lang: Option<&str>,
) -> Result<(Collection, Vec<Field>), LoadError> {
    if let Some(kit) = &spec.kit {
        let kit = kits::find(kit, kits::Language::of(lang)).ok_or(LoadError::Invalid("kit"))?;
        let mut collection = kit.collection(site_id);
        collection.id = new_id();
        collection.slug.clone_from(&spec.slug);
        for (own, usual) in [
            (&spec.name, &mut collection.name),
            (&spec.singular_name, &mut collection.singular_name),
            (&spec.description, &mut collection.description),
        ] {
            if !own.is_empty() {
                usual.clone_from(own);
            }
        }
        if spec.route.is_some() {
            collection.route.clone_from(&spec.route);
        }
        let fields = kit.fields(&collection.id);
        return Ok((collection, fields));
    }
    let collection = Collection {
        id: new_id(),
        site_id: site_id.into(),
        name: spec.name.clone(),
        slug: spec.slug.clone(),
        singular_name: spec.singular_name.clone(),
        description: spec.description.clone(),
        route: spec.route.clone(),
        title_field: spec.title_field.clone(),
        // Items without a day of their own all go live at the same moment.
        settings: spec.settings.clone().unwrap_or_else(|| Settings {
            sort: vec![SortKey::asc("$slug")],
            ..Settings::default()
        }),
        template_page_id: None,
    };
    collection
        .validate()
        .map_err(|_| LoadError::Invalid("collection"))?;
    let mut fields = Vec::with_capacity(spec.fields.len());
    for (i, field) in spec.fields.iter().enumerate() {
        let field = Field {
            id: new_id(),
            collection_id: collection.id.clone(),
            name: field.name.clone(),
            key: field.key.clone(),
            field_type: FieldType::from_str(&field.field_type)
                .map_err(|_| LoadError::Invalid("field type"))?,
            required: field.required,
            position: i as i64,
            help: field.help.clone(),
            options: field.options.clone(),
        };
        field.validate().map_err(|_| LoadError::Invalid("field"))?;
        fields.push(field);
    }
    Ok((collection, fields))
}

/// What takes the place of the names in the data of a sample.
struct Fill<'a> {
    site_name: &'a str,
    now: i64,
    /// `people/ann` and `picture:shop` → the ID of that item or picture.
    ids: &'a HashMap<String, String>,
}

impl Fill<'_> {
    fn value(&self, value: &Value) -> Result<Value, LoadError> {
        Ok(match value {
            Value::Array(all) => {
                let all: Result<Vec<_>, _> = all.iter().map(|v| self.value(v)).collect();
                all?.into()
            }
            Value::String(s) => {
                if let Some(at) = day(s, self.now) {
                    return Ok(crate::render::iso_date(at).into());
                }
                if s.starts_with("picture:") {
                    let id = self.ids.get(s).ok_or(LoadError::Invalid("picture"))?;
                    return Ok(id.as_str().into());
                }
                match s.strip_prefix("{item:").and_then(|s| s.strip_suffix('}')) {
                    Some(name) => {
                        let id = self.ids.get(name).ok_or(LoadError::Invalid("item"))?;
                        id.as_str().into()
                    }
                    None => named(value, self.site_name),
                }
            }
            Value::Object(all) => {
                let all = all.iter().map(|(k, v)| Ok((k.clone(), self.value(v)?)));
                Value::Object(all.collect::<Result<_, LoadError>>()?)
            }
            other => other.clone(),
        })
    }
}

/// The moment `{today}`, `{today-3}` and `{today+3}` stand for.
pub(crate) fn day(text: &str, now: i64) -> Option<i64> {
    let away = text.strip_prefix("{today")?.strip_suffix('}')?;
    let (sign, days) = match away.split_at_checked(1) {
        None => (1, "0"),
        Some(("-", days)) => (-1, days),
        Some(("+", days)) => (1, days),
        Some(_) => return None,
    };
    let days = days.parse::<u16>().ok()?;
    Some(now + sign * i64::from(days) * 86_400_000)
}

fn materialize_item(
    spec: &TemplateItem,
    collection_id: &str,
    fields: &[Field],
    fill: &Fill<'_>,
) -> Result<Item, LoadError> {
    let mut data = Map::new();
    for (key, value) in &spec.data {
        data.insert(key.clone(), fill.value(value)?);
    }
    let at = match &spec.published {
        Some(published) => day(published, fill.now).ok_or(LoadError::Invalid("published"))?,
        None => fill.now,
    };
    // A draft: only the person who publishes it puts it online. It keeps its
    // day then, so that a list of samples has dates that lie apart.
    let date = Value::from(value::utc_from_ms(at));
    let item = Item {
        id: new_id(),
        collection_id: collection_id.into(),
        slug: spec.slug.clone(),
        data,
        seo: Map::from_iter([(PUBLISHED_AT.to_owned(), date)]),
        status: ItemStatus::Draft,
        created_at: fill.now,
        updated_at: at,
        ..Item::default()
    };
    item.validate(fields)
        .map_err(|_| LoadError::Invalid("item"))?;
    Ok(item)
}

fn rewrite_node(node: &TemplateNode, names: &Names<'_>, extras: &mut NodeExtras) -> Node {
    let site_name = names.site;
    let id = new_id();
    let mut props = named_map(&node.props, site_name);
    for value in props.values_mut() {
        if let Some(own) = value.as_str().and_then(|name| names.own.get(name)) {
            *value = own.as_str().into();
        }
    }
    let text = node
        .text
        .as_ref()
        .map(|text| text.replace(SITE_NAME, site_name))
        .or_else(|| {
            let text = props.get("text").or_else(|| props.get("label"));
            text.and_then(Value::as_str).map(str::to_owned)
        });
    if !props.is_empty() {
        extras.insert(id.clone(), props);
    }
    Node {
        id,
        kind: node.kind.clone(),
        style: node.style.clone(),
        text,
        binding: node.binding.clone(),
        children: node
            .children
            .iter()
            .map(|child| rewrite_node(child, names, extras))
            .collect(),
    }
}

#[derive(Serialize)]
struct ListBody {
    templates: Vec<Summary>,
}

#[derive(Serialize)]
struct Summary {
    id: String,
    name: String,
    description: String,
}

async fn list_templates() -> Res<Json<ListBody>> {
    let templates = list(None).map_err(|_| Fail::from(ApiError::internal()))?;
    Ok(Json(ListBody {
        templates: templates
            .into_iter()
            .map(|t| Summary {
                id: t.id,
                name: t.name,
                description: t.description,
            })
            .collect(),
    }))
}

#[derive(Deserialize)]
struct PreviewAsk {
    #[serde(default)]
    name: String,
    /// The language that somebody chose for the site.
    #[serde(default)]
    lang: String,
}

/// The home page of a starter as it would be published for a site called
/// `name`, for the cards people choose from.
async fn preview_template(
    Path(id): Path<String>,
    Query(ask): Query<PreviewAsk>,
) -> Res<([(HeaderName, &'static str); 3], Html<String>)> {
    let name: String = ask.name.chars().filter(|c| !c.is_control()).collect();
    let name = name.trim();
    let name = if name.is_empty() || name.len() > MAX_NAME_LEN {
        match gesso_core::languages::spoken(&ask.lang) {
            Some("pt-BR") => "Seu site",
            Some("es") => "Tu sitio",
            _ => "Your site",
        }
    } else {
        name
    };
    let html = preview(&id, name, &ask.lang).map_err(|err| match err {
        LoadError::NotFound => Fail::from(ApiError::not_found()),
        _ => ApiError::internal().into(),
    })?;
    let headers = [
        (header::CONTENT_SECURITY_POLICY, PREVIEW_POLICY),
        (header::X_FRAME_OPTIONS, "SAMEORIGIN"),
        (header::CACHE_CONTROL, "private, max-age=600"),
    ];
    Ok((headers, Html(html)))
}

/// Only the editor may frame a preview, and nothing in it runs or loads.
pub(crate) const PREVIEW_POLICY: &str =
    "default-src 'none'; img-src data:; style-src 'unsafe-inline'; frame-ancestors 'self'; sandbox";

pub(crate) fn published_item(item: &Item) -> PublishedItem {
    PublishedItem {
        id: item.id.clone(),
        slug: item.slug.clone(),
        data: item.data.clone(),
        published_at: item.chosen_date().unwrap_or_default(),
        updated_at: item.updated_at,
        ..PublishedItem::default()
    }
}

/// The pictures of a starter that no library has yet.
struct InFile<'a>(&'a [Picture]);

impl crate::render::MediaSource for InFile<'_> {
    fn resolve(&self, src: &str) -> Option<gesso_render::ImageAsset> {
        let picture = self.0.iter().find(|picture| picture.id == src)?;
        Some(gesso_render::ImageAsset {
            src: picture.src.clone(),
            alt: picture.alt.clone(),
            width: None,
            height: None,
            variants: Vec::new(),
            captions: Vec::new(),
        })
    }

    fn file(&self, _id: &str) -> Option<gesso_render::FileAsset> {
        None
    }
}

fn preview(id: &str, name: &str, lang: &str) -> Result<String, LoadError> {
    let Instance {
        look,
        pages,
        collections,
        items,
        pictures,
        ..
    } = instantiate(id, &new_id(), name, languages::spoken(lang))?;
    let home = pages
        .into_iter()
        .find(|p| p.slug.is_empty())
        .ok_or(LoadError::Invalid("home"))?;
    let media = &InFile(&pictures);
    let mut page = crate::render::page(
        &PublishedPage {
            id: home.id,
            site_id: home.site_id,
            slug: home.slug,
            title: home.title,
            tree: serde_json::to_value(&home.tree).map_err(|_| LoadError::Invalid("tree"))?,
            seo: home.seo,
            published_at: 0,
        },
        media,
    );
    let (appearance, shell) = look.preview(name);
    appearance.decorate(&mut page, &appearance.globals(), &shell, media);
    let mut site = RenderSite::single(page);
    site.name = name.to_owned();
    if let Some(lang) = languages::spoken(lang) {
        lang.clone_into(&mut site.lang);
    }
    site.shell = shell;
    site.collections = collections
        .iter()
        .map(|(collection, fields)| {
            let shape = Shape {
                collection: collection.clone(),
                fields: fields.clone(),
            };
            let items: Vec<PublishedItem> = items
                .iter()
                .filter(|item| item.collection_id == collection.id)
                .map(published_item)
                .collect();
            crate::render::collection(&shape, &items, media)
        })
        .collect();
    let rendered = render_page(&site, &site.pages[0], &RenderOptions::default());
    let mut html = rendered.map_err(|_| LoadError::Invalid("page"))?.html;
    // The library has none of its pictures yet.
    for picture in &pictures {
        let data = BASE64.encode(&picture.bytes);
        html = html.replace(&picture.src, &format!("data:image/jpeg;base64,{data}"));
    }
    Ok(html)
}

async fn get_template(Path(id): Path<String>) -> Res<Json<Template>> {
    match load(&id, None) {
        Ok(t) => Ok(Json(t)),
        Err(LoadError::NotFound) => Err(ApiError::not_found().into()),
        Err(_) => Err(ApiError::internal().into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::test_app;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use gesso_core::content::Site;
    use tower::ServiceExt;

    fn assert_style_keys(node: &TemplateNode) {
        for (key, _) in &node.style {
            let norm = gesso_core::css::normalize_style_key(key)
                .unwrap_or_else(|| panic!("style key {key} is not a CSS property"));
            assert_eq!(norm, *key, "style key {key} must already be kebab-case");
        }
        for child in &node.children {
            assert_style_keys(child);
        }
    }

    async fn seed_site(pool: &sqlx::SqlitePool) -> Site {
        gesso_db::sites::create(
            pool,
            Site {
                id: new_id(),
                name: "Acme".into(),
                domain: "acme.test".into(),
                settings: Map::new(),
                created_at: 0,
            },
        )
        .await
        .unwrap()
    }

    /// Every starter in every language that it speaks.
    fn every() -> Vec<(Option<&'static str>, Template)> {
        let langs = [None].into_iter().chain(languages::SPOKEN.map(Some));
        langs
            .flat_map(|lang| list(lang).unwrap().into_iter().map(move |t| (lang, t)))
            .collect()
    }

    /// The files as they are, with one for each trade.
    fn files() -> Vec<Value> {
        let mut out = Vec::new();
        for stem in stems() {
            let file = unpacked(&stem).unwrap();
            if let Some(kinds) = file.get("kinds") {
                let kinds: Vec<TemplateKind> = serde_json::from_value(kinds.clone()).unwrap();
                out.extend(kinds.iter().map(|kind| of_kind(&file, kind).unwrap()));
            }
            let mut file = file;
            file.as_object_mut().unwrap().remove("kinds");
            out.push(file);
        }
        out
    }

    /// Whoever starts in Portuguese or Spanish gets no English word and no
    /// English address, and no translation is left of what is gone.
    #[test]
    fn every_starter_speaks_every_language() {
        // Not a word: a number to call, a price or an address to write to.
        let says = |text: &str| {
            let price = text.starts_with(['€', '$']);
            price || text.chars().any(char::is_alphabetic) && !text.contains('@')
        };
        let mut texts = HashSet::new();
        let mut addresses = HashSet::new();
        for mut file in files() {
            let id = file["id"].clone();
            Words::each(&mut file, &mut |text, is| match is {
                Is::Text if says(text) => drop(texts.insert(text.clone())),
                Is::Text => {}
                Is::Address if text.contains([':', '$', '{']) => {}
                Is::Address => addresses.extend(
                    text.split(['/', '#'])
                        .filter(|part| !part.is_empty())
                        .map(str::to_owned),
                ),
                Is::Item => {}
                Is::Group => assert!(text.contains(':'), "{id}: {text}"),
                // A sentence here would stay English without anybody noticing.
                Is::Name => assert!(
                    !text.contains(' ') || *text == file_word(&id, text),
                    "{id}: is {text:?} a name?"
                ),
            });
        }
        let holes = |text: &str| {
            let mut out: Vec<String> = Vec::new();
            for part in text.split('{').skip(1) {
                out.push(part.split('}').next().unwrap().to_owned());
            }
            out.sort();
            out
        };
        for lang in languages::SPOKEN {
            let words = Words::of(Some(lang)).unwrap().unwrap();
            for (asked, own) in [(&texts, &words.texts), (&addresses, &words.addresses)] {
                let mut lacks: Vec<_> = asked.iter().filter(|t| !own.contains_key(*t)).collect();
                lacks.sort();
                assert!(lacks.is_empty(), "{lang}: nobody translated {lacks:#?}");
                let mut over: Vec<_> = own.keys().filter(|t| !asked.contains(*t)).collect();
                over.sort();
                assert!(over.is_empty(), "{lang}: no starter says {over:#?}");
            }
            for (english, own) in &words.texts {
                assert!(!own.trim().is_empty(), "{lang}: {english}");
                assert_eq!(holes(english), holes(own), "{lang}: {english}");
                let tags = |text: &str| text.matches('<').count();
                assert_eq!(tags(english), tags(own), "{lang}: {english}");
            }
            for (english, own) in &words.addresses {
                assert!(validate_slug(own, false).is_ok(), "{lang}: {own}");
                let shared = |(other, same): (&String, &String)| same == own && other != english;
                let twice = words.addresses.iter().any(shared);
                assert!(!twice, "{lang}: two addresses become {own}");
            }
        }
    }

    /// The name and the description of a starter, which the editor says.
    fn file_word(id: &Value, text: &str) -> String {
        let id = id.as_str().unwrap();
        let file = files().into_iter().find(|file| file["id"] == id).unwrap();
        let said = ["name", "description"].map(|key| file[key].as_str().unwrap().to_owned());
        said.into_iter().find(|one| one == text).unwrap_or_default()
    }

    /// One layout for all languages: only words and addresses differ.
    #[test]
    fn a_starter_in_another_language_has_the_same_layout() {
        fn shape(node: &TemplateNode) -> Value {
            let children: Vec<Value> = node.children.iter().map(shape).collect();
            serde_json::json!([node.id, node.kind, node.style, children])
        }
        let english = list(None).unwrap();
        for lang in languages::SPOKEN {
            for (own, other) in list(Some(lang)).unwrap().iter().zip(&english) {
                assert_eq!(own.id, other.id);
                assert_eq!(own.name, other.name);
                let shapes =
                    |t: &Template| trees(t).map(|(_, tree)| shape(tree)).collect::<Vec<_>>();
                assert_eq!(shapes(own), shapes(other), "{} in {lang}", own.id);
                let said = |t: &Template| t.samples.iter().map(|s| s.what).collect::<Vec<_>>();
                assert_eq!(said(own), said(other), "{} in {lang}", own.id);
            }
        }
    }

    #[test]
    fn shipped_templates_use_allowlisted_css_keys() {
        for (_, template) in every() {
            for (_, tree) in trees(&template) {
                assert_style_keys(tree);
            }
        }
    }

    #[test]
    fn shipped_templates_parse_and_instantiate() {
        let all = list(None).unwrap();
        let ids: Vec<&str> = all.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "blank",
                "blog",
                "chain",
                "changelog",
                "club",
                "event",
                "handbook",
                "journal",
                "local-business",
                "local-business-food",
                "local-business-hair",
                "local-business-other",
                "local-business-repairs",
                "north-studio",
                "portfolio",
                "product-launch",
                "restaurant"
            ]
        );
        let site_id = new_id();
        for (lang, t) in &every() {
            let inst = instantiate(&t.id, &site_id, "Casa Lume", *lang)
                .unwrap_or_else(|err| panic!("{} in {lang:?}: {err:?}", t.id));
            assert!(!inst.pages.is_empty(), "{}", t.id);
            assert!(
                inst.pages.iter().any(|p| p.slug.is_empty()),
                "{} needs a home page",
                t.id
            );
            for page in &inst.pages {
                page.validate().unwrap();
                assert_eq!(page.site_id, site_id);
            }
            for (collection, fields) in &inst.collections {
                assert!(!fields.is_empty(), "{}", t.id);
                let items = inst.items.iter();
                let samples = items.filter(|i| i.collection_id == collection.id);
                assert!(samples.count() >= 2, "{} {}", t.id, collection.slug);
                let layout = inst.templates.iter().find(|(id, _)| *id == collection.id);
                assert_eq!(collection.route.is_some(), layout.is_some(), "{}", t.id);
            }
        }
    }

    /// A shop owner starts with pictures and a form that work.
    #[tokio::test]
    async fn a_starter_brings_its_pictures_and_its_form() {
        let app = crate::testkit::App::new().await;
        let empty = "DELETE FROM sites";
        sqlx::query(empty).execute(&app.pool).await.unwrap();
        let owner = app.person("olga", "owner").await;
        let body = serde_json::json!({ "title": "Rosa Flowers", "starter": "local-business" });
        owner.post("/pages", body.clone()).await.expect(201);
        let mut conn = app.pool.acquire().await.unwrap();
        let site = gesso_db::sites::first_id_in(&mut conn).await.unwrap();
        let site = site.unwrap();
        drop(conn);
        let pages = gesso_db::pages::list(&app.pool, &site).await.unwrap();
        let stored = serde_json::to_string(&pages).unwrap();
        assert!(!stored.contains("picture:") && !stored.contains("form:"));

        let files: Vec<(String, String, String)> =
            sqlx::query_as("SELECT id, ext, alt FROM media ORDER BY original_name")
                .fetch_all(&app.pool)
                .await
                .unwrap();
        assert_eq!(files.len(), 4);
        for (id, ext, alt) in &files {
            assert!(stored.contains(&format!("/media/{id}.{ext}")), "{alt}");
            assert!(!alt.is_empty());
        }
        let (form, title): (String, String) = sqlx::query_as("SELECT id, title FROM forms")
            .fetch_one(&app.pool)
            .await
            .unwrap();
        assert_eq!(title, "Contact");
        assert!(stored.contains(&form));

        // Another one is refused, and leaves the files of the first alone.
        owner.post("/pages", body).await.expect(409);
        let count = "SELECT count(*) FROM media";
        let count: i64 = sqlx::query_scalar(count)
            .fetch_one(&app.pool)
            .await
            .unwrap();
        assert_eq!(count, 4);
    }

    /// Everything that visitors meet is in their language, and what was made up
    /// is still known to be.
    #[tokio::test]
    async fn a_shop_in_portuguese_begins_in_portuguese() {
        let app = crate::testkit::App::new().await;
        let empty = "DELETE FROM sites";
        sqlx::query(empty).execute(&app.pool).await.unwrap();
        let owner = app.person("olga", "owner").await;
        let body = serde_json::json!({ "title": "Flores Rosa", "starter": "local-business", "lang": "pt-BR" });
        owner.post("/pages", body).await.expect(201);
        let mut conn = app.pool.acquire().await.unwrap();
        let site = gesso_db::sites::first_id_in(&mut conn).await.unwrap();
        let site = site.unwrap();
        let frame = crate::appearance::load_in(&mut conn, &site).await.unwrap();
        drop(conn);
        let menu: Vec<_> = (frame.links().iter())
            .map(|link| (&*link.label, &*link.href))
            .collect();
        assert_eq!(menu, [("Preços", "/precos"), ("Contato", "/contato")]);
        let pages = gesso_db::pages::list(&app.pool, &site).await.unwrap();
        let mut slugs: Vec<_> = pages.iter().map(|page| &*page.slug).collect();
        slugs.sort_unstable();
        assert_eq!(slugs, ["", "contato", "precos"]);
        let (title, fields): (String, String) = sqlx::query_as("SELECT title, fields FROM forms")
            .fetch_one(&app.pool)
            .await
            .unwrap();
        assert_eq!(title, "Contato");
        assert!(fields.contains("Do que você precisa, e para quando?"));

        let start = owner.get(&format!("/sites/{site}/start")).await.expect(200);
        let start = start.json();
        assert_eq!(start["inEnglish"], false);
        let facts: Vec<_> = start["facts"].as_array().unwrap().iter().collect();
        let known = |what: &str| facts.iter().find(|fact| fact["what"] == what).unwrap();
        assert_eq!(known("address")["text"], "Rua do Jardim, 12");
        assert_eq!(known("hours")["text"], "Terça a sábado, das 9:00 às 18:00");

        // A ready-made section on the same site, and what a new page is made of.
        let own = owner
            .get(&format!("/sites/{site}/sections"))
            .await
            .expect(200);
        let own = own.json();
        assert_eq!(own["texts"]["opening"]["link"], "/contato");
        assert_eq!(own["texts"]["prices"]["title"], "Preços");
        let page = serde_json::json!({ "site_id": site, "title": "Sobre", "layout": "about" });
        let page = owner.post("/pages", page).await.expect(201).json();
        assert_eq!(page["slug"], "sobre");
        let said = page.to_string();
        assert!(said.contains("Com o que você pode contar"), "{said}");
        assert!(!said.contains("href\":\"/sobre"), "{said}");
        assert!(!said.contains("What you can count on"), "{said}");
    }

    /// Otherwise nobody is told that they are made up.
    #[test]
    fn every_starter_names_what_it_made_up() {
        for (_, t) in every() {
            assert_eq!(t.samples.is_empty(), t.id == "blank", "{}", t.id);
            let mut words = Vec::new();
            for node in all_nodes(&t) {
                let props = ["text", "label"].map(|key| node.props.get(key));
                words.extend(node.text.as_deref());
                words.extend(props.into_iter().flatten().filter_map(Value::as_str));
                let to = node.props.get("href").and_then(Value::as_str);
                words.extend(to.and_then(|to| to.strip_prefix("mailto:")));
            }
            let data = t.collections.iter().flat_map(|c| &c.items);
            words.extend(data.flat_map(|i| i.data.values()).filter_map(Value::as_str));
            for sample in &t.samples {
                assert!(
                    words.contains(&sample.text.as_str()),
                    "{}: {}",
                    t.id,
                    sample.text
                );
            }
            for text in &words {
                let fact = text.contains('@')
                    || text.starts_with(['€', '$', '£'])
                    || text.starts_with("R$")
                    || text.ends_with('€')
                    || text.starts_with("0555");
                let named = t.samples.iter().any(|sample| sample.text == *text);
                assert!(named || !fact, "{}: {text}", t.id);
            }
        }
    }

    fn nodes<'a>(node: &'a TemplateNode, out: &mut Vec<&'a TemplateNode>) {
        out.push(node);
        node.children.iter().for_each(|child| nodes(child, out));
    }

    fn all_nodes(template: &Template) -> Vec<&TemplateNode> {
        let mut out = Vec::new();
        for (_, tree) in trees(template) {
            nodes(tree, &mut out);
        }
        out
    }

    /// Pages and the layouts of items, with a name for messages.
    fn trees(template: &Template) -> impl Iterator<Item = (&str, &TemplateNode)> {
        let pages = template.pages.iter().map(|p| (p.slug.as_str(), &p.tree));
        let layouts = template.collections.iter().filter_map(|c| {
            let layout = c.template.as_ref()?;
            Some((c.slug.as_str(), &layout.tree))
        });
        pages.chain(layouts)
    }

    /// Otherwise Colours and fonts would change nothing on them.
    #[test]
    fn starters_take_their_font_and_colours_from_the_theme() {
        for (_, t) in every() {
            for node in all_nodes(&t) {
                for (key, value) in &node.style {
                    let name = key.rsplit(':').next().unwrap();
                    let value = value.as_str().unwrap_or_default();
                    let at = format!("{} {} {key}: {value}", t.id, node.id);
                    // Commands and code look like code on every site.
                    assert!(
                        name != "font-family" || value.ends_with("monospace"),
                        "{at}"
                    );
                    let fixed = value.contains('#') || value.contains("rgb") || value == "white";
                    assert!(!fixed, "{at}");
                }
            }
        }
    }

    #[test]
    fn the_menu_of_a_starter_reaches_every_page_and_no_link_is_dead() {
        for (_, t) in every() {
            let slugs: HashSet<&str> = t.pages.iter().map(|p| p.slug.as_str()).collect();
            let anchors: HashSet<&str> = all_nodes(&t)
                .iter()
                .filter_map(|n| n.props.get("anchor")?.as_str())
                .collect();
            let menu = t.look.addresses();
            // The site name in the header leads home.
            for slug in slugs.iter().filter(|slug| !slug.is_empty()) {
                let reached = menu
                    .iter()
                    .any(|href| crate::appearance::page_slug(href) == Some(slug));
                assert!(reached, "{}: nothing leads to /{slug}", t.id);
            }
            let hrefs = all_nodes(&t);
            let hrefs = hrefs.iter().filter_map(|n| n.props.get("href")?.as_str());
            for href in hrefs.chain(menu) {
                if let Some((_, anchor)) = href.split_once('#') {
                    assert!(anchors.contains(anchor), "{}: {href}", t.id);
                }
                if href.starts_with('#') {
                    continue;
                }
                // Mail to the reserved example domain reaches nobody.
                let ours = crate::appearance::page_slug(href).is_some_and(|s| slugs.contains(s))
                    || ["mailto:hello@example.com", "tel:05550100", "tel:{phone}"].contains(&href);
                assert!(ours, "{}: {href} leads away from the site", t.id);
            }
        }
    }

    #[test]
    fn a_preview_shows_the_name_of_the_site_on_every_starter() {
        for (lang, t) in every() {
            let html = preview(&t.id, "Casa <Lume>", lang.unwrap_or("en")).unwrap();
            assert!(html.contains("Casa &lt;Lume&gt;"), "{}", t.id);
            assert!(
                !html.contains("{site}") && !html.contains("{today"),
                "{}",
                t.id
            );
            for old in ["North Studio", "The Ledger", "Maya", "Lumen", "calendly"] {
                assert!(!html.contains(old), "{} still says {old}", t.id);
            }
        }
    }

    /// A list without entries takes its section along, or says that more is coming.
    #[test]
    fn no_page_of_a_starter_is_only_a_title_while_nothing_is_published() {
        fn silent(node: &TemplateNode) -> bool {
            let list = node.binding.as_ref().and_then(|b| b.list.as_ref());
            let quiet = |l: &gesso_core::content::ListConfig| l.hide_empty && l.empty.is_none();
            list.is_some_and(quiet) || node.children.iter().any(silent)
        }
        for (_, t) in every() {
            for page in &t.pages {
                let all = &page.tree.children;
                let left = all.iter().filter(|part| !silent(part)).count();
                let whole = left == all.len();
                assert!(whole || left > 1, "{}: /{}", t.id, page.slug);
            }
        }
    }

    #[test]
    fn sample_dates_are_counted_back_from_today() {
        let day = 86_400_000;
        let ids = HashMap::from([("people/ann".to_owned(), "01A".to_owned())]);
        let fill = Fill {
            site_name: "Casa Lume",
            now: 3 * day,
            ids: &ids,
        };
        let filled = |value: Value| fill.value(&value).unwrap();
        assert_eq!(filled("{today}".into()), "1970-01-04");
        assert_eq!(filled("{today-2}".into()), "1970-01-02");
        assert_eq!(filled("{today+2}".into()), "1970-01-06");
        for other in ["{today-x}", "today", "{today-2} or so"] {
            assert_eq!(filled(other.into()), other);
        }
        let list = serde_json::json!(["{item:people/ann}", "by {site}"]);
        assert_eq!(filled(list), serde_json::json!(["01A", "by Casa Lume"]));
        assert!(fill.value(&"{item:people/bob}".into()).is_err());
    }

    #[tokio::test]
    async fn previews_can_be_framed_by_the_editor_only_and_run_nothing() {
        let app = crate::testkit::App::new().await;
        let owner = app.person("olga", "owner").await;
        let path = "/templates/portfolio/preview?name=Casa%20Lume";
        let reply = owner.get(path).await.expect(200);
        let header = |name: &str| reply.headers[name].to_str().unwrap().to_owned();
        assert_eq!(header("content-security-policy"), PREVIEW_POLICY);
        assert_eq!(header("x-frame-options"), "SAMEORIGIN");
        assert!(reply.text.contains("Casa Lume") && !reply.text.contains("<script"));
        owner.get("/templates/nope/preview").await.expect(404);
        let long = "x".repeat(MAX_NAME_LEN + 1);
        let path = format!("/templates/blank/preview?name={long}");
        assert!(owner
            .get(&path)
            .await
            .expect(200)
            .text
            .contains("Your site"));
        for (lang, name) in [
            ("pt-BR", "Seu site"),
            ("es", "Tu sitio"),
            ("de", "Your site"),
        ] {
            let path = format!("/templates/blank/preview?lang={lang}");
            let reply = owner.get(&path).await.expect(200);
            assert!(reply.text.contains(name), "{lang}");
        }
    }

    /// What sits side by side on a starter page can stack or wrap on a phone.
    #[test]
    fn shipped_pages_have_phone_styles() {
        fn rows<'a>(node: &'a Node, out: &mut Vec<&'a Node>) {
            if node.style.get("display").and_then(Value::as_str) == Some("flex") {
                out.push(node);
            }
            node.children.iter().for_each(|c| rows(c, out));
        }
        for (lang, t) in every() {
            let inst = instantiate(&t.id, &new_id(), "Casa Lume", lang).unwrap();
            let layouts = inst.templates.iter().map(|(_, page)| page);
            for page in inst.pages.iter().chain(layouts) {
                let mut found = Vec::new();
                rows(&page.tree, &mut found);
                for row in found.iter().filter(|r| r.children.len() > 2) {
                    let stacks = ["flex-direction", "mobile:flex-direction", "flex-wrap"]
                        .iter()
                        .any(|k| row.style.contains_key(*k));
                    let links = row.children.iter().all(|c| c.kind == "link");
                    let shapes = row
                        .children
                        .iter()
                        .all(|c| c.children.is_empty() && c.text.is_none());
                    assert!(stacks || links || shapes, "{}/{} {row:?}", t.id, page.slug);
                }
            }
        }
    }

    /// People who listen to a page move through it by its headings.
    #[test]
    fn starter_pages_have_one_title_and_skip_no_heading_level() {
        for (_, t) in every() {
            for (name, tree) in trees(&t) {
                let mut found = Vec::new();
                nodes(tree, &mut found);
                let levels: Vec<u64> = found
                    .iter()
                    .filter(|node| node.kind == "heading")
                    .map(|node| node.props.get("level").and_then(Value::as_u64).unwrap_or(1))
                    .collect();
                let titles = levels.iter().filter(|level| **level == 1).count();
                let skips = levels.windows(2).any(|pair| pair[1] > pair[0] + 1);
                assert!(titles == 1 && !skips, "{}/{name} {levels:?}", t.id);
            }
        }
    }

    #[test]
    fn product_launch_anchors_survive_instantiate() {
        use gesso_core::changes::extras_from_seo;
        let inst = instantiate("product-launch", &new_id(), "Casa Lume", None).unwrap();
        let extras = extras_from_seo(&inst.pages[0].seo);
        let anchors: Vec<_> = extras
            .values()
            .filter_map(|p| p.get("anchor").and_then(Value::as_str))
            .collect();
        for anchor in ["features", "pricing", "faq"] {
            assert!(anchors.contains(&anchor), "{anchors:?}");
        }
    }

    #[test]
    fn instantiate_assigns_new_ids_each_time() {
        let site = new_id();
        let a = instantiate("blank", &site, "Casa Lume", None).unwrap();
        let b = instantiate("blank", &site, "Casa Lume", None).unwrap();
        assert_ne!(a.pages[0].id, b.pages[0].id);
        assert_ne!(a.pages[0].tree.id, b.pages[0].tree.id);
    }

    #[test]
    fn unknown_template_is_not_found() {
        assert!(matches!(load("nope", None), Err(LoadError::NotFound)));
        assert!(matches!(
            instantiate("nope", &new_id(), "Casa Lume", None),
            Err(LoadError::NotFound)
        ));
    }

    #[test]
    fn parse_rejects_bad_files() {
        assert!(matches!(
            parse(Value::Null, "blank"),
            Err(LoadError::Invalid(_))
        ));
        let json = r##"{"id":"x","name":"X","look":{"theme":{"font":"system","ink":"#000000","paper":"#ffffff"}},"pages":[{"slug":"","title":"Home","tree":{"id":"r","kind":"section"}}]}"##;
        assert!(matches!(
            parse(serde_json::from_str(json).unwrap(), "blank"),
            Err(LoadError::Invalid("id"))
        ));
    }

    #[tokio::test]
    async fn apply_writes_pages_and_collections() {
        let pool = crate::http::test_pool().await;
        let site = seed_site(&pool).await;
        let inst = apply(&pool, &site.id, "journal").await.unwrap();
        let pages = gesso_db::pages::list(&pool, &site.id).await.unwrap();
        assert_eq!(pages.len(), inst.pages.len());
        // One block is stored without the page around it, as after an edit in the editor.
        for (slug, kind) in [("about", "section"), ("", "page")] {
            let page = pages.iter().find(|p| p.slug == slug).unwrap();
            assert_eq!(page.tree.kind, kind, "/{slug}");
        }
        assert_eq!(
            gesso_db::collections::list(&pool, &site.id)
                .await
                .unwrap()
                .len(),
            1
        );
        assert!(inst.pages.iter().any(|p| p.slug.is_empty()));
        // The samples are drafts: nobody has decided to show them to the world.
        let samples: Vec<(String, bool)> = sqlx::query_as("SELECT status, sample FROM items")
            .fetch_all(&pool)
            .await
            .unwrap();
        assert_eq!(samples, vec![("draft".to_owned(), true); 3]);
    }

    /// Ids of the drafts that are chosen from the start.
    fn offered(checks: &Value) -> Vec<String> {
        let drafts = checks["drafts"].as_array().unwrap().iter();
        let ids = drafts.filter(|d| d["suggested"] == true && d["ready"] == true);
        ids.map(|d| d["id"].as_str().unwrap().to_owned()).collect()
    }

    /// Ids of the drafts without which visitors would miss something, also those
    /// that wait for a look because they still speak as the example.
    fn missed(checks: &Value) -> Vec<String> {
        let drafts = checks["drafts"].as_array().unwrap().iter();
        let ids = drafts.filter(|d| d["suggested"] == true);
        ids.map(|d| d["id"].as_str().unwrap().to_owned()).collect()
    }

    /// The first post of a new site brings the pages that lead to it, and none
    /// of the samples. What still speaks as the example waits for a yes.
    #[tokio::test]
    async fn the_first_post_opens_a_site_without_samples() {
        for (starter, collection, front, listed) in [
            ("blog", "posts", "index.html", Some("blog/index.html")),
            ("journal", "posts", "index.html", None),
            ("changelog", "releases", "index.html", None),
        ] {
            let app = crate::testkit::App::new().await;
            sqlx::query("DELETE FROM sites")
                .execute(&app.pool)
                .await
                .unwrap();
            let owner = app.person("olga", "owner").await;
            let body = serde_json::json!({ "title": "Casa Lume", "starter": starter });
            let home = owner.post("/pages", body).await.expect(201).json();
            let site = home["siteId"].as_str().unwrap();
            let (id, route): (String, String) =
                sqlx::query_as("SELECT id, route FROM collections WHERE slug = ?")
                    .bind(collection)
                    .fetch_one(&app.pool)
                    .await
                    .unwrap();
            let mut data = serde_json::json!({ "title": "My own first note" });
            if starter == "changelog" {
                data["version"] = "1.0".into();
            }
            let mine = serde_json::json!({ "data": data });
            let mine = owner.post(&format!("/collections/{id}/items"), mine).await;
            let mine = mine.expect(201).json();
            let mine = mine["id"].as_str().unwrap();

            // The canvas shows the samples, so that the design can be seen.
            let home = home["id"].as_str().unwrap();
            let shown = owner.get(&format!("/pages/{home}/preview")).await;
            assert!(shown.expect(200).text.contains("My own first note"));

            let checks = owner.get(&format!("/items/{mine}/checks")).await;
            let checks = checks.expect(200).json();
            let drafts = checks["drafts"].as_array().unwrap();
            assert!(drafts.iter().all(|d| d["sample"] == false), "{checks}");
            let front_page = drafts.iter().find(|d| d["id"] == *home).unwrap();
            assert_eq!(
                (&front_page["suggested"], &front_page["ready"]),
                (&true.into(), &(starter == "changelog").into()),
                "{starter}"
            );
            let body = serde_json::json!({ "with": missed(&checks) });
            let publish = format!("/items/{mine}/publish");
            owner.post(&publish, body).await.expect(200);

            let public = &app.state.public_dir;
            for page in [Some(front), listed].into_iter().flatten() {
                let html = std::fs::read_to_string(public.join(page)).unwrap();
                assert!(html.contains("My own first note"), "{starter} {page}");
                // No heading stands above a list that has nothing on the site.
                assert!(!html.contains("Browse by tag"), "{starter} {page}");
            }
            let pages: Vec<_> = std::fs::read_dir(public.join(&route)).unwrap().collect();
            let own = |e: &std::io::Result<std::fs::DirEntry>| e.as_ref().unwrap().path().is_dir();
            assert_eq!(pages.iter().filter(|e| own(e)).count(), 1, "{starter}");
            let online: i64 =
                sqlx::query_scalar("SELECT COUNT(*) FROM items WHERE published_at IS NOT NULL")
                    .fetch_one(&app.pool)
                    .await
                    .unwrap();
            assert_eq!(online, 1, "{starter} {site}");
        }
    }

    /// Without samples, a list says what will be there, or its section waits.
    #[test]
    fn no_page_of_a_starter_shows_an_empty_list() {
        fn look(node: &TemplateNode, at: &str) {
            if node.kind == "collection-list" {
                let list = node.binding.as_ref().and_then(|b| b.list.as_ref());
                let ready = list.is_some_and(|l| l.hide_empty || l.empty.is_some());
                assert!(ready, "{at}: {}", node.id);
            }
            for child in &node.children {
                look(child, at);
            }
        }
        for (_, t) in every() {
            for page in &t.pages {
                look(&page.tree, &format!("{} /{}", t.id, page.slug));
            }
        }
    }

    /// A page that still has the address of the starter says so, and somebody
    /// has to choose it.
    #[tokio::test]
    async fn contact_data_of_a_starter_does_not_go_online_by_itself() {
        for (starter, collection, slug) in
            [("blog", "posts", "about"), ("journal", "posts", "about")]
        {
            let app = crate::testkit::App::new().await;
            sqlx::query("DELETE FROM sites")
                .execute(&app.pool)
                .await
                .unwrap();
            let owner = app.person("olga", "owner").await;
            let body = serde_json::json!({ "title": "Casa Lume", "starter": starter });
            let home = owner.post("/pages", body).await.expect(201).json();
            let id: String = sqlx::query_scalar("SELECT id FROM collections WHERE slug = ?")
                .bind(collection)
                .fetch_one(&app.pool)
                .await
                .unwrap();
            let mine = serde_json::json!({ "data": { "title": "My own first note" } });
            let mine = owner.post(&format!("/collections/{id}/items"), mine).await;
            let mine = mine.expect(201).json()["id"].as_str().unwrap().to_owned();
            for path in [
                format!("/items/{mine}/checks"),
                format!("/pages/{}/checks", home["id"].as_str().unwrap()),
            ] {
                let checks = owner.get(&path).await.expect(200).json();
                let drafts = checks["drafts"].as_array().unwrap();
                let at = format!("/{slug}/");
                let Some(page) = drafts.iter().find(|d| d["path"] == *at) else {
                    panic!("{starter}: {path} does not offer {at}: {checks}");
                };
                let found = page["findings"].as_array().unwrap();
                let found = found.iter().find(|f| f["code"] == "sample_address");
                let found = found.expect("the sample address");
                assert_eq!(found["message"], "Replace hello@example.com with your own.");
                assert_eq!(page["ready"], false, "{starter}");
            }
        }
    }

    /// Whoever publishes the front page of a new site as the panel offers it
    /// has no link that leads nowhere on any public page, but for those to a
    /// page that waits because of what the starter made up. With that page
    /// chosen as well there is none left.
    #[tokio::test]
    async fn the_first_publish_of_every_starter_leaves_no_dead_link() {
        for (lang, starter) in every() {
            // What is offered is worked out the same way in every language.
            for all in [false, true]
                .into_iter()
                .filter(|all| *all || lang.is_none())
            {
                let app = crate::testkit::App::new().await;
                sqlx::query("DELETE FROM sites")
                    .execute(&app.pool)
                    .await
                    .unwrap();
                let owner = app.person("olga", "owner").await;
                let body = serde_json::json!({
                    "title": "Casa Lume", "starter": starter.id, "lang": lang.unwrap_or("en"),
                });
                let home = owner.post("/pages", body).await.expect(201).json();
                let home = format!("/pages/{}", home["id"].as_str().unwrap());
                let checks = owner.get(&format!("{home}/checks")).await.expect(200);
                let checks = checks.json();
                let drafts = checks["drafts"].as_array().unwrap();
                let made_up = |draft: &&Value| {
                    let found = draft["findings"].as_array().unwrap().iter();
                    found
                        .filter_map(|f| f["code"].as_str())
                        .any(|code| matches!(code, "sample_fact" | "sample_address"))
                };
                let held: Vec<&Value> = drafts.iter().filter(made_up).collect();
                assert!(held.iter().all(|draft| draft["ready"] == false));
                let mut with = offered(&checks);
                if all {
                    with.extend(held.iter().map(|d| d["id"].as_str().unwrap().to_owned()));
                }
                let body = serde_json::json!({ "seen": checks["seen"], "with": with });
                owner
                    .post(&format!("{home}/publish"), body)
                    .await
                    .expect(200);
                let mut ways = vec!["/".to_owned()];
                let mut at = 0;
                while let Some(path) = ways.get(at).cloned() {
                    at += 1;
                    let file = format!("{}index.html", path.trim_start_matches('/'));
                    let Ok(html) = std::fs::read_to_string(app.state.public_dir.join(&file)) else {
                        let waits = held.iter().any(|draft| draft["path"] == *path);
                        assert!(!all && waits, "{} {lang:?}: {path} is a 404", starter.id);
                        continue;
                    };
                    for href in html.split("<a ").skip(1) {
                        let Some(href) = href.split("href=\"").nth(1) else {
                            continue;
                        };
                        let href = href.split(['"', '#', '?']).next().unwrap_or_default();
                        let way = format!("/{}/", href.trim_matches('/')).replace("//", "/");
                        if href.starts_with('/') && !href.contains('.') && !ways.contains(&way) {
                            ways.push(way);
                        }
                    }
                }
            }
        }
    }

    /// The front page links to the guide right under its heading.
    #[tokio::test]
    async fn the_guide_of_a_changelog_goes_online_with_its_front_page() {
        let app = crate::testkit::App::new().await;
        sqlx::query("DELETE FROM sites")
            .execute(&app.pool)
            .await
            .unwrap();
        let owner = app.person("olga", "owner").await;
        let body = serde_json::json!({ "title": "Casa Lume", "starter": "changelog" });
        let home = owner.post("/pages", body).await.expect(201).json();
        let path = format!("/pages/{}/checks", home["id"].as_str().unwrap());
        let checks = owner.get(&path).await.expect(200).json();
        let drafts = checks["drafts"].as_array().unwrap();
        let guide = drafts.iter().find(|d| d["path"] == "/docs/").unwrap();
        // Its commands are made up, so somebody has to say yes to them.
        let found = &guide["findings"][0];
        assert_eq!(found["code"], "sample_fact", "{guide}");
        assert_eq!(
            (&guide["suggested"], &guide["ready"]),
            (&true.into(), &false.into())
        );
    }

    /// Prices nobody has asked for stay off the site until they are changed.
    #[tokio::test]
    async fn made_up_facts_keep_a_page_back_until_they_are_replaced() {
        let app = crate::testkit::App::new().await;
        let empty = "DELETE FROM sites";
        sqlx::query(empty).execute(&app.pool).await.unwrap();
        let owner = app.person("olga", "owner").await;
        let body = serde_json::json!({ "title": "Rosa Flowers", "starter": "local-business" });
        let home = owner.post("/pages", body).await.expect(201).json();
        let fact = |found: &Value| {
            let found = found["findings"].as_array().unwrap().iter();
            found.clone().find(|f| f["code"] == "sample_fact").cloned()
        };
        let id = home["id"].as_str().unwrap().to_owned();
        let path = format!("/pages/{id}/checks");
        let own = owner.get(&path).await.expect(200).json();
        let what = fact(&own).unwrap()["samples"].clone();
        let what: Vec<&str> = what
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["what"].as_str().unwrap())
            .collect();
        for made_up in ["phone", "address", "hours", "text", "picture"] {
            assert!(what.contains(&made_up), "{made_up}: {what:?}");
        }
        for (at, message) in [
            (
                "/prices/",
                "Still from the example: 3 prices, 14 texts and 3 pictures.",
            ),
            (
                "/contact/",
                "Still from the example: the phone number, the opening hours and the address.",
            ),
        ] {
            let drafts = own["drafts"].as_array().unwrap().iter();
            let page = drafts.clone().find(|d| d["path"] == at).unwrap();
            assert_eq!(fact(page).unwrap()["message"], message);
            assert_eq!(page["ready"], false);
        }

        let (stored, seo): (String, String) =
            sqlx::query_as("SELECT tree_json, seo_json FROM pages WHERE id = ?")
                .bind(&id)
                .fetch_one(&app.pool)
                .await
                .unwrap();
        let mine = |text: String| {
            text.replace("0555 0100", "0201 118")
                .replace("tel:05550100", "tel:0201118")
                .replace("12 Garden Street", "3 Mill Lane")
                .replace(
                    "Tuesday to Saturday, 9:00 to 18:00",
                    "Every day, 8:00 to 12:00",
                )
        };
        sqlx::query("UPDATE pages SET tree_json = ?, seo_json = ? WHERE id = ?")
            .bind(mine(stored))
            .bind(mine(seo))
            .bind(&id)
            .execute(&app.pool)
            .await
            .unwrap();
        let own = owner.get(&path).await.expect(200).json();
        assert_eq!(
            fact(&own).unwrap()["message"],
            "Still our suggestions: 11 texts and 4 pictures."
        );
        let frame = |checks: &Value| {
            let found = checks["findings"].as_array().unwrap().iter();
            let mut of = found.filter(|f| f["code"] == "sample_frame");
            of.next().map(|f| f["known"] == true)
        };
        assert_eq!(frame(&own), Some(false));

        // Once it is online, the next page says nothing about the footer.
        let with = serde_json::json!({ "with": [] });
        owner
            .post(&format!("/pages/{id}/publish"), with)
            .await
            .expect(200);
        let prices = own["drafts"].as_array().unwrap().iter();
        let prices = prices.clone().find(|d| d["path"] == "/prices/").unwrap();
        let prices = format!("/pages/{}/checks", prices["id"].as_str().unwrap());
        let prices = owner.get(&prices).await.expect(200).json();
        assert_eq!(frame(&prices), None);
    }

    /// Every binding of a starter works, and its samples are a whole site.
    #[tokio::test]
    async fn a_new_blog_has_pages_for_posts_authors_and_tags() {
        let app = crate::testkit::App::new().await;
        sqlx::query("DELETE FROM sites")
            .execute(&app.pool)
            .await
            .unwrap();
        let owner = app.person("olga", "owner").await;
        for starter in ["blog", "journal", "changelog"] {
            sqlx::query("DELETE FROM sites")
                .execute(&app.pool)
                .await
                .unwrap();
            let body = serde_json::json!({ "title": "Casa Lume", "starter": starter });
            let home = owner.post("/pages", body).await.expect(201).json();
            let site = home["siteId"].as_str().unwrap();
            if starter == "blog" {
                // Its samples do not go online by themselves.
                let update = owner.post("/publish/rebuild", Value::Null).await;
                assert_eq!(update.expect(200).json()["state"], "no_site");
                assert!(!app.state.public_dir.join("blog").exists());
            }
            let list = owner.get(&format!("/sites/{site}/pages")).await.expect(200);
            for page in list.json()["pages"].as_array().unwrap() {
                let page = page["id"].as_str().unwrap();
                let checks = owner.get(&format!("/pages/{page}/checks")).await;
                let checks = checks.expect(200).json();
                let codes: Vec<&Value> = checks["findings"].as_array().unwrap().iter().collect();
                // The addresses of the starter are for its owner to replace.
                let expected = [
                    "link_draft",
                    "list_drafts",
                    "sample_address",
                    "sample_fact",
                    "sample_frame",
                ];
                let bad = |f: &&&Value| {
                    f["level"] != "note" && !expected.contains(&f["code"].as_str().unwrap())
                };
                assert_eq!(codes.iter().find(bad), None, "{starter}");
                // The samples of its lists are offered, with whoever wrote them.
                let with = missed(&checks);
                let publish = format!("/pages/{page}/publish");
                let body = serde_json::json!({ "with": with });
                owner.post(&publish, body).await.expect(200);
            }
            let templates: Vec<String> = sqlx::query_scalar(
                "SELECT id FROM pages WHERE page_kind = 'item_template' AND published_at > 0",
            )
            .fetch_all(&app.pool)
            .await
            .unwrap();
            assert_eq!(templates.len(), if starter == "blog" { 3 } else { 1 });
            for page in &templates {
                let checks = owner.get(&format!("/pages/{page}/checks")).await;
                assert_eq!(checks.expect(200).json()["findings"], serde_json::json!([]));
            }
            let public = &app.state.public_dir;
            let read = |rel: &str| {
                std::fs::read_to_string(public.join(rel))
                    .unwrap_or_else(|e| panic!("{starter} {rel}: {e}"))
            };
            assert!(!read("index.html").contains("{today"));
            if starter != "blog" {
                let (route, first) = match starter {
                    "journal" => ("journal", "learning-to-prune"),
                    _ => ("releases", "a-calmer-command-line"),
                };
                assert!(read("index.html").contains(&format!("href=\"/{route}/{first}/\"")));
                assert!(read(&format!("{route}/{first}/index.html")).contains("<h1"));
                continue;
            }
            let post = read("blog/how-to-stop-a-chair-from-wobbling/index.html");
            for part in [
                "href=\"/authors/ida-holm/\"",
                "href=\"/tags/how-to/\"",
                "href=\"/blog/repair-it-or-let-it-go/\"",
                "<time datetime=",
            ] {
                assert!(post.contains(part), "{part} is missing: {post}");
            }
            let own = post.matches("href=\"/blog/how-to-stop-a-chair-from-wobbling/\"");
            assert_eq!(own.count(), 0, "a post does not suggest itself");
            let author = read("authors/ida-holm/index.html");
            assert!(author.contains("Repair it or let it go?"));
            assert!(!author.contains("The list on the fridge"));
            assert!(read("tags/habits/index.html").contains("The list on the fridge"));
            // Newest first, by dates that lie apart.
            let index = read("blog/index.html");
            let at = |title: &str| index.find(title).unwrap();
            assert!(at("How to stop") < at("The list on") && at("The list on") < at("Repair it"));
        }
    }

    #[tokio::test]
    async fn apply_conflict_leaves_nothing_written() {
        let pool = crate::http::test_pool().await;
        let site = seed_site(&pool).await;
        let home = gesso_db::pages::create(
            &pool,
            Page {
                id: new_id(),
                site_id: site.id.clone(),
                slug: String::new(),
                title: "Home".into(),
                tree: Node {
                    id: new_id(),
                    kind: "section".into(),
                    style: Map::new(),
                    text: None,
                    binding: None,
                    children: Vec::new(),
                },
                seo: Map::new(),
                updated_at: 0,
            },
        )
        .await
        .unwrap();
        let err = apply(&pool, &site.id, "journal").await.unwrap_err();
        assert_eq!(err, LoadError::Conflict);
        let pages = gesso_db::pages::list(&pool, &site.id).await.unwrap();
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0].id, home.id);
        assert!(gesso_db::collections::list(&pool, &site.id)
            .await
            .unwrap()
            .is_empty());
        assert!(apply(&pool, &site.id, "journal")
            .await
            .is_err_and(|e| e == LoadError::Conflict));
        assert!(gesso_db::collections::list(&pool, &site.id)
            .await
            .unwrap()
            .is_empty());
    }

    #[tokio::test]
    async fn apply_concurrent_writes_once() {
        let path = std::env::temp_dir().join(format!("gesso-tpl-{}.db", new_id()));
        let url = format!("sqlite://{}", path.display());
        let pool = gesso_db::connect(&url).await.unwrap();
        let site = seed_site(&pool).await;
        let site_id = site.id.clone();
        let tasks: Vec<_> = (0..2)
            .map(|_| {
                let pool = pool.clone();
                let site_id = site_id.clone();
                tokio::spawn(async move { apply(&pool, &site_id, "journal").await })
            })
            .collect();
        let mut ok = 0;
        let mut conflict = 0;
        for task in tasks {
            match task.await.unwrap() {
                Ok(_) => ok += 1,
                Err(LoadError::Conflict) => conflict += 1,
                Err(err) => panic!("unexpected {err:?}"),
            }
        }
        assert_eq!(ok, 1);
        assert_eq!(conflict, 1);
        assert!(!gesso_db::pages::list(&pool, &site_id)
            .await
            .unwrap()
            .is_empty());
        assert_eq!(
            gesso_db::collections::list(&pool, &site_id)
                .await
                .unwrap()
                .len(),
            1
        );
        drop(pool);
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
        }
    }

    #[tokio::test]
    async fn templates_require_a_session() {
        let res = test_app()
            .await
            .oneshot(
                Request::get("/api/editor/templates")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    }
}
