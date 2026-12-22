//! Starter templates shipped in the binary (`templates/*.json` at the repo root).
//!
//! Each file is a small site: pages as node trees, optional collections.
//! IDs in the files are local names. [`instantiate`] replaces them with ULIDs.

use crate::http::wire::{Fail, Res};
use crate::http::{ApiError, AppState};
use axum::extract::Path;
use axum::routing::get;
use axum::{Json, Router};
use gesso_core::changes::{extras_into_seo, looks_like_href, NodeExtras};
use gesso_core::content::{
    new_id, validate_field_key, validate_id, validate_slug, Binding, Collection, Field, FieldType,
    Node, Page, MAX_NAME_LEN,
};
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemplateCollection {
    pub name: String,
    pub slug: String,
    #[serde(default)]
    pub fields: Vec<TemplateField>,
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

/// Pages and collections with fresh IDs, ready to insert.
#[derive(Debug, Clone)]
pub struct Instance {
    pub pages: Vec<Page>,
    pub collections: Vec<(Collection, Vec<Field>)>,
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

/// Copy a template onto `site_id`, giving every page and node a new ULID.
pub fn instantiate(id: &str, site_id: &str) -> Result<Instance, LoadError> {
    validate_id(site_id).map_err(|_| LoadError::Invalid("site id"))?;
    let template = load(id)?;
    let collections = template
        .collections
        .iter()
        .map(|c| materialize_collection(c, site_id))
        .collect::<Result<Vec<_>, _>>()?;
    let mut slugs = HashSet::new();
    let mut pages = Vec::with_capacity(template.pages.len());
    for page in &template.pages {
        if !slugs.insert(page.slug.as_str()) {
            return Err(LoadError::Invalid("duplicate slug"));
        }
        pages.push(materialize_page(page, site_id)?);
    }
    Ok(Instance { pages, collections })
}

/// Insert the template's pages and collections into an existing site.
///
/// Slug conflicts are checked first inside one `BEGIN IMMEDIATE` transaction
/// so a failed apply leaves nothing behind. Template undo is not in this path;
/// it will go through the regular `changes` log and `Patch` inverse later.
pub async fn apply(
    pool: &sqlx::SqlitePool,
    site_id: &str,
    template_id: &str,
) -> Result<Instance, LoadError> {
    match gesso_db::sites::get(pool, site_id).await.map_err(map_db)? {
        Some(_) => {}
        None => return Err(LoadError::NotFound),
    }
    let instance = instantiate(template_id, site_id)?;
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
        gesso_db::pages::create_in(&mut tx, page.clone())
            .await
            .map_err(map_db)?;
    }
    tx.commit().await.map_err(|e| map_db(e.into()))?;
    Ok(instance)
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
    if !KINDS.contains(&node.kind.as_str()) {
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

fn materialize_page(page: &TemplatePage, site_id: &str) -> Result<Page, LoadError> {
    let mut extras = NodeExtras::new();
    let tree = rewrite_node(&page.tree, &mut extras);
    let mut seo = page.seo.clone();
    extras_into_seo(&mut seo, &extras);
    let page = Page {
        id: new_id(),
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

fn rewrite_node(node: &TemplateNode, extras: &mut NodeExtras) -> Node {
    let id = new_id();
    if !node.props.is_empty() {
        extras.insert(id.clone(), node.props.clone());
    }
    let text = node.text.clone().or_else(|| {
        node.props
            .get("text")
            .or_else(|| node.props.get("label"))
            .and_then(Value::as_str)
            .map(str::to_owned)
    });
    Node {
        id,
        kind: node.kind.clone(),
        style: node.style.clone(),
        text,
        binding: node.binding.clone(),
        children: node
            .children
            .iter()
            .map(|child| rewrite_node(child, extras))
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
            let inst = instantiate(&t.id, &site_id).unwrap();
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
            if t.id == "journal" {
                assert_eq!(inst.collections.len(), 1);
                assert_eq!(inst.collections[0].0.slug, "posts");
                assert!(!inst.collections[0].1.is_empty());
            } else {
                assert!(inst.collections.is_empty(), "{}", t.id);
            }
        }
    }

    /// Every starter page is set for phones, and what sits side by side can stack or wrap there.
    #[test]
    fn shipped_pages_have_phone_styles() {
        fn rows<'a>(node: &'a Node, out: &mut Vec<&'a Node>) {
            if node.style.get("display").and_then(Value::as_str) == Some("flex") {
                out.push(node);
            }
            node.children.iter().for_each(|c| rows(c, out));
        }
        for t in list().unwrap() {
            let inst = instantiate(&t.id, &new_id()).unwrap();
            for page in &inst.pages {
                assert!(
                    page.tree.style.contains_key("mobile:padding"),
                    "{}/{}",
                    t.id,
                    page.slug
                );
                let mut found = Vec::new();
                rows(&page.tree, &mut found);
                for row in found.iter().filter(|r| r.children.len() > 2) {
                    let stacks = ["flex-direction", "mobile:flex-direction", "flex-wrap"]
                        .iter()
                        .any(|k| row.style.contains_key(*k));
                    let links = row.children.iter().all(|c| c.kind == "link");
                    assert!(stacks || links, "{}/{} {}", t.id, page.slug, row.id);
                }
            }
        }
    }

    #[test]
    fn product_launch_anchors_survive_instantiate() {
        use gesso_core::changes::extras_from_seo;
        let inst = instantiate("product-launch", &new_id()).unwrap();
        let extras = extras_from_seo(&inst.pages[0].seo);
        let anchors: Vec<_> = extras
            .values()
            .filter_map(|p| p.get("anchor").and_then(Value::as_str))
            .collect();
        assert!(anchors.contains(&"pricing"), "{anchors:?}");
        assert!(anchors.contains(&"faq"), "{anchors:?}");
        let hrefs: Vec<_> = extras
            .values()
            .filter_map(|p| p.get("href").and_then(Value::as_str))
            .collect();
        assert!(hrefs.contains(&"#pricing"), "{hrefs:?}");
        assert!(hrefs.contains(&"#faq"), "{hrefs:?}");
        assert!(!hrefs.contains(&"/docs"), "{hrefs:?}");
        let labels: Vec<_> = extras
            .values()
            .filter_map(|p| p.get("text").and_then(Value::as_str))
            .collect();
        assert!(labels.contains(&"Read the FAQ"), "{labels:?}");
        assert!(!labels.contains(&"Read the docs"), "{labels:?}");
    }

    #[test]
    fn instantiate_assigns_new_ids_each_time() {
        let site = new_id();
        let a = instantiate("blank", &site).unwrap();
        let b = instantiate("blank", &site).unwrap();
        assert_ne!(a.pages[0].id, b.pages[0].id);
        assert_ne!(a.pages[0].tree.id, b.pages[0].tree.id);
    }

    #[test]
    fn unknown_template_is_not_found() {
        assert!(matches!(load("nope"), Err(LoadError::NotFound)));
        assert!(matches!(
            instantiate("nope", &new_id()),
            Err(LoadError::NotFound)
        ));
    }

    #[test]
    fn parse_rejects_bad_files() {
        assert!(matches!(parse(b"{", "blank"), Err(LoadError::Invalid(_))));
        let json = br#"{"id":"x","name":"X","pages":[{"slug":"","title":"Home","tree":{"id":"r","kind":"section"}}]}"#;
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
        assert_eq!(
            gesso_db::pages::list(&pool, &site.id).await.unwrap().len(),
            inst.pages.len()
        );
        assert_eq!(
            gesso_db::collections::list(&pool, &site.id)
                .await
                .unwrap()
                .len(),
            1
        );
        assert!(inst.pages.iter().any(|p| p.slug.is_empty()));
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
