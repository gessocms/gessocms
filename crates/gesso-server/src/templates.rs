//! Starter templates shipped in the binary (`templates/*.json` at the repo root).
//!
//! Each file is a small site: pages as node trees, optional collections.
//! IDs in the files are local names. [`instantiate`] replaces them with ULIDs.

use crate::http::wire::{Fail, Res};
use crate::http::{ApiError, AppState};
use axum::extract::Path;
use axum::routing::get;
use axum::{Json, Router};
use gesso_core::content::{
    new_id, validate_field_key, validate_id, validate_slug, Change, ChangeSource, ChangeStatus,
    Collection, Field, FieldType, Node, Page, TargetKind, MAX_NAME_LEN,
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
    pub tree: Node,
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

/// Pages and collections written by [`apply`], plus the change-log row for undo.
#[derive(Debug, Clone)]
pub struct Applied {
    pub pages: Vec<Page>,
    pub collections: Vec<(Collection, Vec<Field>)>,
    pub change: Change,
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
/// Slug conflicts are detected inside one `BEGIN IMMEDIATE` transaction so a
/// failed apply leaves nothing behind. A change-log row records the new ids
/// so [`undo`] can delete them.
pub async fn apply(
    pool: &sqlx::SqlitePool,
    site_id: &str,
    template_id: &str,
) -> Result<Applied, LoadError> {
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

    for (collection, fields) in &instance.collections {
        gesso_db::collections::create_in(&mut tx, collection.clone())
            .await
            .map_err(map_db)?;
        for field in fields {
            gesso_db::collections::create_field_in(&mut tx, field.clone())
                .await
                .map_err(map_db)?;
        }
    }
    for page in &instance.pages {
        gesso_db::pages::create_in(&mut tx, page.clone())
            .await
            .map_err(map_db)?;
    }

    let page_ids: Vec<String> = instance.pages.iter().map(|p| p.id.clone()).collect();
    let collection_ids: Vec<String> = instance
        .collections
        .iter()
        .map(|(c, _)| c.id.clone())
        .collect();
    let change = gesso_db::changes::create_in(
        &mut tx,
        Change {
            id: new_id(),
            site_id: site_id.into(),
            target_kind: TargetKind::Page,
            target_id: page_ids
                .first()
                .cloned()
                .ok_or(LoadError::Invalid("pages"))?,
            patch: serde_json::json!({
                "template": template_id,
                "pages": page_ids,
                "collections": collection_ids,
            }),
            source: ChangeSource::User,
            status: ChangeStatus::Kept,
            created_at: 0,
        },
    )
    .await
    .map_err(map_db)?;
    tx.commit().await.map_err(|e| map_db(e.into()))?;
    Ok(Applied {
        pages: instance.pages,
        collections: instance.collections,
        change,
    })
}

/// Delete the pages and collections recorded by [`apply`] and mark the change undone.
pub async fn undo(pool: &sqlx::SqlitePool, change_id: &str) -> Result<(), LoadError> {
    let change = gesso_db::changes::get(pool, change_id)
        .await
        .map_err(map_db)?
        .ok_or(LoadError::NotFound)?;
    if change.status == ChangeStatus::Undone {
        return Err(LoadError::Invalid("undone"));
    }
    let page_ids = patch_ids(&change.patch, "pages")?;
    let collection_ids = patch_ids(&change.patch, "collections")?;
    let mut tx = gesso_db::begin_immediate(pool).await.map_err(map_db)?;
    for id in &collection_ids {
        match gesso_db::collections::delete_in(&mut tx, id).await {
            Ok(()) | Err(gesso_db::DbError::NotFound) => {}
            Err(err) => return Err(map_db(err)),
        }
    }
    for id in &page_ids {
        match gesso_db::pages::delete_in(&mut tx, id).await {
            Ok(()) | Err(gesso_db::DbError::NotFound) => {}
            Err(err) => return Err(map_db(err)),
        }
    }
    gesso_db::changes::set_status_in(&mut tx, change_id, ChangeStatus::Undone)
        .await
        .map_err(map_db)?;
    tx.commit().await.map_err(|e| map_db(e.into()))?;
    Ok(())
}

fn map_db(err: gesso_db::DbError) -> LoadError {
    match err {
        gesso_db::DbError::Conflict => LoadError::Conflict,
        gesso_db::DbError::NotFound => LoadError::NotFound,
        _ => LoadError::Invalid("db"),
    }
}

fn patch_ids(patch: &Value, key: &str) -> Result<Vec<String>, LoadError> {
    patch
        .get(key)
        .and_then(Value::as_array)
        .ok_or(LoadError::Invalid("patch"))?
        .iter()
        .map(|v| {
            v.as_str()
                .map(str::to_owned)
                .ok_or(LoadError::Invalid("patch"))
        })
        .collect()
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
    node: &Node,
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
    for key in node.style.keys() {
        match gesso_core::css::normalize_prop(key) {
            Some(norm) if norm == *key => {}
            _ => return Err(LoadError::Invalid("style")),
        }
    }
    for child in &node.children {
        check_tree(child, seen, depth + 1, nodes)?;
    }
    Ok(())
}

fn materialize_page(page: &TemplatePage, site_id: &str) -> Result<Page, LoadError> {
    let page = Page {
        id: new_id(),
        site_id: site_id.into(),
        slug: page.slug.clone(),
        title: page.title.clone(),
        tree: rewrite_node(&page.tree),
        seo: page.seo.clone(),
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
        };
        field.validate().map_err(|_| LoadError::Invalid("field"))?;
        fields.push(field);
    }
    Ok((collection, fields))
}

fn rewrite_node(node: &Node) -> Node {
    Node {
        id: new_id(),
        kind: node.kind.clone(),
        style: node.style.clone(),
        text: node.text.clone(),
        binding: node.binding.clone(),
        children: node.children.iter().map(rewrite_node).collect(),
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

    fn assert_style_keys(node: &Node) {
        for (key, _) in &node.style {
            let norm = gesso_core::css::normalize_prop(key)
                .unwrap_or_else(|| panic!("style key {key} is not a CSS property"));
            assert_eq!(norm, *key, "style key {key} must already be kebab-case");
            assert!(
                gesso_core::css::CSS_PROPS
                    .binary_search(&key.as_str())
                    .is_ok(),
                "style key {key} is not in CSS_PROPS"
            );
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
        assert_eq!(ids, ["blank", "blog", "landing"]);
        let site_id = new_id();
        for t in &all {
            let inst = instantiate(&t.id, &site_id).unwrap();
            assert!(!inst.pages.is_empty(), "{}", t.id);
            for page in &inst.pages {
                page.validate().unwrap();
                assert_eq!(page.site_id, site_id);
            }
            if t.id == "blog" {
                assert_eq!(inst.collections.len(), 1);
                assert_eq!(inst.collections[0].0.slug, "posts");
                assert_eq!(inst.collections[0].1.len(), 2);
            } else {
                assert!(inst.collections.is_empty(), "{}", t.id);
            }
        }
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
        let inst = apply(&pool, &site.id, "blog").await.unwrap();
        assert_eq!(
            gesso_db::pages::list(&pool, &site.id).await.unwrap().len(),
            1
        );
        assert_eq!(
            gesso_db::collections::list(&pool, &site.id)
                .await
                .unwrap()
                .len(),
            1
        );
        assert_eq!(inst.pages[0].title, "Home");
        assert_eq!(inst.change.status, ChangeStatus::Kept);
        assert_eq!(inst.change.target_id, inst.pages[0].id);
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
        let err = apply(&pool, &site.id, "blog").await.unwrap_err();
        assert_eq!(err, LoadError::Conflict);
        let pages = gesso_db::pages::list(&pool, &site.id).await.unwrap();
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0].id, home.id);
        assert!(gesso_db::collections::list(&pool, &site.id)
            .await
            .unwrap()
            .is_empty());
        assert!(apply(&pool, &site.id, "blog")
            .await
            .is_err_and(|e| e == LoadError::Conflict));
        assert!(gesso_db::collections::list(&pool, &site.id)
            .await
            .unwrap()
            .is_empty());
    }

    #[tokio::test]
    async fn undo_removes_applied_pages_and_collections() {
        let pool = crate::http::test_pool().await;
        let site = seed_site(&pool).await;
        let inst = apply(&pool, &site.id, "blog").await.unwrap();
        undo(&pool, &inst.change.id).await.unwrap();
        assert!(gesso_db::pages::list(&pool, &site.id)
            .await
            .unwrap()
            .is_empty());
        assert!(gesso_db::collections::list(&pool, &site.id)
            .await
            .unwrap()
            .is_empty());
        let change = gesso_db::changes::get(&pool, &inst.change.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(change.status, ChangeStatus::Undone);
        apply(&pool, &site.id, "blog").await.unwrap();
        assert_eq!(
            gesso_db::pages::list(&pool, &site.id).await.unwrap().len(),
            1
        );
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
