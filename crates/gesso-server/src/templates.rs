//! Starter templates shipped in the binary (`templates/*.json` at the repo root).
//!
//! Each file is a small site: the theme, menu, header and footer that all its
//! pages share (`look`), pages as node trees, and collections with a few sample
//! items. IDs in the files are local names. [`instantiate`] replaces them with
//! ULIDs, `{site}` in texts with the name of the site, and `{today-3}` in the
//! data of an item with the date three days ago.
//!
//! Pages must not set a font or page colours of their own: they inherit the
//! theme, and use `var(--site-accent)` and the like for the rest.

use crate::appearance::{StarterLook, SITE_NAME};
use crate::http::wire::{Fail, Res};
use crate::http::{ApiError, AppState};
use axum::extract::{Path, Query};
use axum::http::{header, HeaderName};
use axum::response::Html;
use axum::routing::get;
use axum::{Json, Router};
use gesso_core::changes::{extras_into_seo, looks_like_href, NodeExtras};
use gesso_core::content::{
    new_id, validate_field_key, validate_id, validate_slug, Binding, Collection, Field, FieldType,
    Item, ItemStatus, Node, Page, Settings, Shape, SortKey, MAX_NAME_LEN,
};
use gesso_db::published::{PublishedItem, PublishedPage};
use gesso_render::{render_page, RenderOptions, RenderSite};
use rust_embed::Embed;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashSet;
use std::path::Path as FsPath;
use std::str::FromStr;

#[derive(Embed)]
#[folder = "$CARGO_MANIFEST_DIR/../../templates"]
struct Files;

const KINDS: &[&str] = &[
    "section",
    "container",
    "heading",
    "text",
    "image",
    "button",
    "link",
    "collection-list",
    "embed",
];

/// A starter site loaded from `templates/{id}.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Template {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub look: StarterLook,
    #[serde(default)]
    pub collections: Vec<TemplateCollection>,
    pub pages: Vec<TemplatePage>,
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
    pub name: String,
    pub slug: String,
    #[serde(default)]
    pub fields: Vec<TemplateField>,
    /// Samples, published at once so that lists have something to show.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<TemplateItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemplateItem {
    pub slug: String,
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
}

/// Pages, collections and items with fresh IDs, ready to insert.
#[derive(Debug, Clone)]
pub struct Instance {
    pub look: StarterLook,
    pub pages: Vec<Page>,
    pub collections: Vec<(Collection, Vec<Field>)>,
    pub items: Vec<Item>,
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

/// Summaries of every shipped template, sorted by id.
pub fn list() -> Result<Vec<Template>, LoadError> {
    let mut out = Vec::new();
    for name in Files::iter() {
        if !name.ends_with(".json") {
            continue;
        }
        let file = Files::get(name.as_ref()).ok_or(LoadError::Invalid("missing file"))?;
        let stem = FsPath::new(name.as_ref())
            .file_stem()
            .and_then(|s| s.to_str())
            .ok_or(LoadError::Invalid("file name"))?;
        out.push(parse(&file.data, stem)?);
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(out)
}

pub fn load(id: &str) -> Result<Template, LoadError> {
    list()?
        .into_iter()
        .find(|t| t.id == id)
        .ok_or(LoadError::NotFound)
}

/// Copy a template onto `site_id`, giving every page and node a new ULID and
/// putting the name of the site into its texts.
pub fn instantiate(id: &str, site_id: &str, site_name: &str) -> Result<Instance, LoadError> {
    validate_id(site_id).map_err(|_| LoadError::Invalid("site id"))?;
    let template = load(id)?;
    let now = gesso_db::now_ms();
    let mut collections = Vec::with_capacity(template.collections.len());
    let mut items = Vec::new();
    for spec in &template.collections {
        let (collection, fields) = materialize_collection(spec, site_id)?;
        for item in &spec.items {
            items.push(materialize_item(item, &collection.id, &fields, now)?);
        }
        collections.push((collection, fields));
    }
    let mut slugs = HashSet::new();
    let mut pages = Vec::with_capacity(template.pages.len());
    for page in &template.pages {
        if !slugs.insert(page.slug.as_str()) {
            return Err(LoadError::Invalid("duplicate slug"));
        }
        pages.push(materialize_page(page, site_id, site_name)?);
    }
    Ok(Instance {
        look: template.look,
        pages,
        collections,
        items,
    })
}

/// Insert the template's pages and collections into an existing site, which
/// keeps its own theme and menu.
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
    let instance = instantiate(template_id, site_id, &site.name)?;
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

    insert_collections(&mut tx, &instance)
        .await
        .map_err(map_db)?;
    for page in &instance.pages {
        create_page_in(&mut tx, page.clone())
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
) -> Result<Page, gesso_db::DbError> {
    let tree = &mut page.tree;
    if tree.kind == "page" && tree.style.is_empty() && tree.children.len() == 1 {
        *tree = tree.children.remove(0);
    }
    gesso_db::pages::create_in(conn, page).await
}

pub(crate) async fn insert_collections(
    conn: &mut sqlx::SqliteConnection,
    instance: &Instance,
) -> Result<(), gesso_db::DbError> {
    for (collection, fields) in &instance.collections {
        gesso_db::collections::create_in(conn, collection.clone()).await?;
        for field in fields {
            gesso_db::collections::create_field_in(conn, field.clone()).await?;
        }
    }
    for item in &instance.items {
        gesso_db::items::create_in(conn, item.clone()).await?;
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

fn parse(bytes: &[u8], file_id: &str) -> Result<Template, LoadError> {
    let template: Template =
        serde_json::from_slice(bytes).map_err(|_| LoadError::Invalid("json"))?;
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

fn check_page(page: &TemplatePage) -> Result<(), LoadError> {
    validate_slug(&page.slug, true).map_err(|_| LoadError::Invalid("slug"))?;
    if page.title.trim().is_empty() || page.title.len() > MAX_NAME_LEN {
        return Err(LoadError::Invalid("title"));
    }
    check_tree(&page.tree, &mut HashSet::new(), 0, &mut 0)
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
    Ok(())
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
    if !KINDS.contains(&node.kind.as_str()) && !(depth == 0 && node.kind == "page") {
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
    for (key, value) in props {
        match key.as_str() {
            "href" if matches!(kind, "button" | "link" | "embed") => {
                let Some(s) = value.as_str() else {
                    return false;
                };
                if kind == "embed" {
                    if gesso_render::parse_embed(s).is_none() {
                        return false;
                    }
                } else if !looks_like_href(s) {
                    return false;
                }
            }
            "src" if kind == "image" => {
                if !value
                    .as_str()
                    .is_some_and(gesso_core::changes::looks_like_img)
                {
                    return false;
                }
            }
            "alt" if kind == "image" => {
                if !value.is_string() {
                    return false;
                }
            }
            "label" if kind == "button" => {
                if !value
                    .as_str()
                    .is_some_and(|s| !s.is_empty() && s.len() <= 200)
                {
                    return false;
                }
            }
            "text" if matches!(kind, "heading" | "text" | "link" | "button" | "embed") => {
                if !value.is_string() {
                    return false;
                }
            }
            "level" if kind == "heading" => {
                let Some(n) = value.as_u64() else {
                    return false;
                };
                if !(1..=6).contains(&n) {
                    return false;
                }
            }
            "rich" if matches!(kind, "heading" | "text") => {
                if !value.is_boolean() {
                    return false;
                }
            }
            "anchor" => {
                if !value
                    .as_str()
                    .is_some_and(gesso_core::changes::looks_like_anchor)
                {
                    return false;
                }
            }
            _ => return false,
        }
    }
    true
}

fn named(value: &Value, site_name: &str) -> Value {
    match value {
        Value::String(s) => Value::String(s.replace(SITE_NAME, site_name)),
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
    site_name: &str,
) -> Result<Page, LoadError> {
    let mut extras = NodeExtras::new();
    let mut tree = rewrite_node(&page.tree, site_name, &mut extras);
    let id = new_id();
    if tree.kind == "page" {
        tree.id.clone_from(&id);
    }
    let mut seo = named_map(&page.seo, site_name);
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

fn materialize_collection(
    spec: &TemplateCollection,
    site_id: &str,
) -> Result<(Collection, Vec<Field>), LoadError> {
    let collection = Collection {
        id: new_id(),
        site_id: site_id.into(),
        name: spec.name.clone(),
        slug: spec.slug.clone(),
        // The items of a starter all go live at the same moment.
        settings: Settings {
            sort: vec![SortKey::asc("$slug")],
            ..Settings::default()
        },
        ..Collection::default()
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
            ..Field::default()
        };
        field.validate().map_err(|_| LoadError::Invalid("field"))?;
        fields.push(field);
    }
    Ok((collection, fields))
}

/// `{today}` and `{today-3}` as a date.
fn dated(value: &Value, now: i64) -> Value {
    let days = value.as_str().and_then(|s| {
        let ago = s.strip_prefix("{today")?.strip_suffix('}')?;
        if ago.is_empty() {
            return Some(0);
        }
        ago.strip_prefix('-')?.parse::<u16>().ok()
    });
    days.map_or_else(
        || value.clone(),
        |days| crate::render::iso_date(now - i64::from(days) * 86_400_000).into(),
    )
}

fn materialize_item(
    spec: &TemplateItem,
    collection_id: &str,
    fields: &[Field],
    now: i64,
) -> Result<Item, LoadError> {
    let data = spec.data.iter();
    let item = Item {
        id: new_id(),
        collection_id: collection_id.into(),
        slug: spec.slug.clone(),
        data: data.map(|(k, v)| (k.clone(), dated(v, now))).collect(),
        status: ItemStatus::Published,
        ..Item::default()
    };
    item.validate(fields)
        .map_err(|_| LoadError::Invalid("item"))?;
    Ok(item)
}

fn rewrite_node(node: &TemplateNode, site_name: &str, extras: &mut NodeExtras) -> Node {
    let id = new_id();
    let props = named_map(&node.props, site_name);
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
            .map(|child| rewrite_node(child, site_name, extras))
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
    let templates = list().map_err(|_| Fail::from(ApiError::internal()))?;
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
        "Your site"
    } else {
        name
    };
    let html = preview(&id, name).map_err(|err| match err {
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
const PREVIEW_POLICY: &str =
    "default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'self'; sandbox";

fn published_item(item: &Item) -> PublishedItem {
    PublishedItem {
        id: item.id.clone(),
        slug: item.slug.clone(),
        data: item.data.clone(),
        ..PublishedItem::default()
    }
}

fn preview(id: &str, name: &str) -> Result<String, LoadError> {
    let Instance {
        look,
        pages,
        collections,
        items,
    } = instantiate(id, &new_id(), name)?;
    let home = pages
        .into_iter()
        .find(|p| p.slug.is_empty())
        .ok_or(LoadError::Invalid("home"))?;
    let media = &crate::render::NoMedia;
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
            crate::render::collection(&shape, &items, false, media)
        })
        .collect();
    let rendered = render_page(&site, &site.pages[0], &RenderOptions::default());
    Ok(rendered.map_err(|_| LoadError::Invalid("page"))?.html)
}

async fn get_template(Path(id): Path<String>) -> Res<Json<Template>> {
    match load(&id) {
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

    #[test]
    fn shipped_templates_use_allowlisted_css_keys() {
        for template in list().unwrap() {
            for page in &template.pages {
                assert_style_keys(&page.tree);
            }
        }
    }

    #[test]
    fn shipped_templates_parse_and_instantiate() {
        let all = list().unwrap();
        let ids: Vec<&str> = all.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "blank",
                "changelog",
                "journal",
                "north-studio",
                "portfolio",
                "product-launch"
            ]
        );
        let site_id = new_id();
        for t in &all {
            let inst = instantiate(&t.id, &site_id, "Casa Lume").unwrap();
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
                assert!(samples.count() >= 3, "{} {}", t.id, collection.slug);
            }
        }
    }

    fn nodes<'a>(node: &'a TemplateNode, out: &mut Vec<&'a TemplateNode>) {
        out.push(node);
        node.children.iter().for_each(|child| nodes(child, out));
    }

    fn all_nodes(template: &Template) -> Vec<&TemplateNode> {
        let mut out = Vec::new();
        for page in &template.pages {
            nodes(&page.tree, &mut out);
        }
        out
    }

    /// Otherwise the Themes screen would change nothing on them.
    #[test]
    fn starters_take_their_font_and_colours_from_the_theme() {
        for t in list().unwrap() {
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
        for t in list().unwrap() {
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
                    || href == "mailto:hello@example.com";
                assert!(ours, "{}: {href} leads away from the site", t.id);
            }
        }
    }

    #[test]
    fn a_preview_shows_the_name_of_the_site_on_every_starter() {
        for t in list().unwrap() {
            let html = preview(&t.id, "Casa <Lume>").unwrap();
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

    #[test]
    fn sample_dates_are_counted_back_from_today() {
        let day = 86_400_000;
        assert_eq!(dated(&"{today}".into(), 3 * day), "1970-01-04");
        assert_eq!(dated(&"{today-2}".into(), 3 * day), "1970-01-02");
        for other in ["{today-x}", "today", "{today-2} or so"] {
            assert_eq!(dated(&other.into(), 0), other);
        }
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
        for t in list().unwrap() {
            let inst = instantiate(&t.id, &new_id(), "Casa Lume").unwrap();
            for page in &inst.pages {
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
        for t in list().unwrap() {
            for page in &t.pages {
                let mut found = Vec::new();
                nodes(&page.tree, &mut found);
                let levels: Vec<u64> = found
                    .iter()
                    .filter(|node| node.kind == "heading")
                    .map(|node| node.props.get("level").and_then(Value::as_u64).unwrap_or(1))
                    .collect();
                let titles = levels.iter().filter(|level| **level == 1).count();
                let skips = levels.windows(2).any(|pair| pair[1] > pair[0] + 1);
                assert!(titles == 1 && !skips, "{}/{} {levels:?}", t.id, page.slug);
            }
        }
    }

    #[test]
    fn product_launch_anchors_survive_instantiate() {
        use gesso_core::changes::extras_from_seo;
        let inst = instantiate("product-launch", &new_id(), "Casa Lume").unwrap();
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
        let a = instantiate("blank", &site, "Casa Lume").unwrap();
        let b = instantiate("blank", &site, "Casa Lume").unwrap();
        assert_ne!(a.pages[0].id, b.pages[0].id);
        assert_ne!(a.pages[0].tree.id, b.pages[0].tree.id);
    }

    #[test]
    fn unknown_template_is_not_found() {
        assert!(matches!(load("nope"), Err(LoadError::NotFound)));
        assert!(matches!(
            instantiate("nope", &new_id(), "Casa Lume"),
            Err(LoadError::NotFound)
        ));
    }

    #[test]
    fn parse_rejects_bad_files() {
        assert!(matches!(parse(b"{", "blank"), Err(LoadError::Invalid(_))));
        let json = br##"{"id":"x","name":"X","look":{"theme":{"font":"system","ink":"#000000","paper":"#ffffff"}},"pages":[{"slug":"","title":"Home","tree":{"id":"r","kind":"section"}}]}"##;
        assert!(matches!(
            parse(json, "blank"),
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
        let published: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM items WHERE status = 'published'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(published, 3);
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
