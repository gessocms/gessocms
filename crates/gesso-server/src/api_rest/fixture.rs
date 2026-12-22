//! Shared test data for publish, REST and GraphQL tests.
//!
//! Every published thing has a draft twin whose text starts with "SECRET", so
//! a test can assert that string never appears in public output.

use gesso_core::content::{new_id, Collection, Field, FieldType, Item, ItemStatus, Site};
use gesso_db::{collections, items, published, sites};
use serde_json::{json, Map, Value};
use sqlx::SqlitePool;

pub(crate) const SECRET: &str = "SECRET";

pub(crate) struct Fixture {
    pub site_id: String,
    pub about_id: String,
    pub draft_page_id: String,
}

pub(crate) async fn site(pool: &SqlitePool, domain: &str) -> String {
    sites::create(
        pool,
        Site {
            id: new_id(),
            name: "Acme".into(),
            domain: domain.into(),
            settings: Map::new(),
            created_at: 0,
        },
    )
    .await
    .unwrap()
    .id
}

/// Insert a page with any JSON tree (editor or core shape).
pub(crate) async fn page(
    pool: &SqlitePool,
    site_id: &str,
    slug: &str,
    title: &str,
    tree: Value,
) -> String {
    let id = new_id();
    sqlx::query(
        "INSERT INTO pages (id, site_id, slug, title, tree_json, seo_json, updated_at)
         VALUES (?, ?, ?, ?, ?, '{}', 1)",
    )
    .bind(&id)
    .bind(site_id)
    .bind(slug)
    .bind(title)
    .bind(tree.to_string())
    .execute(pool)
    .await
    .unwrap();
    id
}

/// Change the draft of a page (title and tree) without publishing it.
pub(crate) async fn edit_draft(pool: &SqlitePool, page_id: &str, title: &str, tree: Value) {
    sqlx::query("UPDATE pages SET title = ?, tree_json = ? WHERE id = ?")
        .bind(title)
        .bind(tree.to_string())
        .bind(page_id)
        .execute(pool)
        .await
        .unwrap();
}

pub(crate) async fn collection(pool: &SqlitePool, site_id: &str, slug: &str) -> String {
    let c = collections::create(
        pool,
        Collection {
            id: new_id(),
            site_id: site_id.into(),
            name: slug.into(),
            slug: slug.into(),
            ..Collection::default()
        },
    )
    .await
    .unwrap();
    for (i, (key, ty)) in [
        ("title", FieldType::Text),
        ("rank", FieldType::Number),
        ("live", FieldType::Bool),
        ("body", FieldType::RichText),
    ]
    .into_iter()
    .enumerate()
    {
        collections::create_field(
            pool,
            Field {
                id: new_id(),
                collection_id: c.id.clone(),
                name: key.into(),
                key: key.into(),
                field_type: ty,
                required: key == "title",
                position: i as i64,
                ..Field::default()
            },
        )
        .await
        .unwrap();
    }
    c.id
}

pub(crate) async fn item(
    pool: &SqlitePool,
    collection_id: &str,
    slug: &str,
    title: &str,
    rank: i64,
    status: ItemStatus,
) {
    let mut data = Map::new();
    data.insert("title".into(), json!(title));
    data.insert("rank".into(), json!(rank));
    data.insert("live".into(), json!(rank % 2 == 1));
    data.insert("body".into(), json!(format!("<p>{title}</p>")));
    items::create(
        pool,
        Item {
            id: new_id(),
            collection_id: collection_id.into(),
            slug: slug.into(),
            data,
            status,
            updated_at: 0,
            ..Item::default()
        },
    )
    .await
    .unwrap();
}

/// The editor's fixture page, with a collection list of posts.
pub(crate) fn home_tree() -> Value {
    json!({
        "id": "root", "kind": "page", "props": {}, "children": [
            { "id": "hero", "kind": "section", "props": { "padding": 64 }, "children": [
                { "id": "hero-title", "kind": "heading",
                  "props": { "text": "Make something quiet.", "level": 1 }, "children": [] },
                { "id": "hero-sub", "kind": "text",
                  "props": { "text": "A visual CMS for people who like their sites fast." }, "children": [] },
                { "id": "hero-cta", "kind": "button",
                  "props": { "label": "Get started", "href": "/start" }, "children": [] }
            ]},
            { "id": "list", "kind": "collection-list",
              "binding": { "collection": "posts", "field": "title" },
              "style": { "display": "grid", "gap": "16px" }, "children": [
                { "id": "post-title", "kind": "heading", "props": { "level": 2 },
                  "binding": { "collection": "posts", "field": "title" }, "children": [] }
            ]},
            { "id": "footer", "kind": "section", "props": { "padding": 24 }, "children": [
                { "id": "footer-text", "kind": "text", "props": { "text": "Made with gesso." }, "children": [] }
            ]}
        ]
    })
}

fn text_tree(text: &str) -> Value {
    json!({ "id": "root", "kind": "page", "children": [
        { "id": "t", "kind": "text", "props": { "text": text } }
    ]})
}

/// Site with: published home (lists posts) and about (with a newer secret
/// draft), an unpublished page, three published posts and one draft post.
pub(crate) async fn seed(pool: &SqlitePool) -> Fixture {
    let site_id = site(pool, "acme.test").await;
    let posts_id = collection(pool, &site_id, "posts").await;
    item(pool, &posts_id, "alpha", "Alpha", 1, ItemStatus::Published).await;
    item(pool, &posts_id, "beta", "Beta", 2, ItemStatus::Published).await;
    item(pool, &posts_id, "gamma", "Gamma", 3, ItemStatus::Published).await;
    item(
        pool,
        &posts_id,
        "zz-draft",
        "SECRET draft post",
        2,
        ItemStatus::Draft,
    )
    .await;

    let home = page(pool, &site_id, "", "Home", home_tree()).await;
    published::publish_page(pool, &home).await.unwrap();
    let about_id = page(pool, &site_id, "about", "About", text_tree("About us")).await;
    published::publish_page(pool, &about_id).await.unwrap();
    edit_draft(
        pool,
        &about_id,
        "SECRET about title",
        text_tree("SECRET draft text"),
    )
    .await;
    let draft_page_id = page(
        pool,
        &site_id,
        "unreleased",
        "SECRET plan",
        text_tree("SECRET unreleased"),
    )
    .await;
    Fixture {
        site_id,
        about_id,
        draft_page_id,
    }
}
