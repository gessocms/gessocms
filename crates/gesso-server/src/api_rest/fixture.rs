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

/// Name of a file in the library that [`seed_blog`] uses.
pub(crate) const COVER: &str = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";

/// Next to [`seed`]: articles under /blog/ that refer to people (one of them a
/// draft), tags, and staff, a collection that is not public.
pub(crate) async fn seed_blog(pool: &SqlitePool, site_id: &str) {
    sqlx::query(
        "INSERT INTO media (id, kind, mime, ext, bytes, width, height, original_name, alt, created_at)
         VALUES (?, 'image', 'image/jpeg', 'jpg', 9, 1600, 900, 'SECRET-name.jpg', 'A loaf', 1)",
    )
    .bind(COVER)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO media_variants (media_id, width, height, bytes) VALUES (?, 480, 270, 5)",
    )
    .bind(COVER)
    .execute(pool)
    .await
    .unwrap();
    let mut made = Vec::new();
    for (slug, route, public, fields) in [
        (
            "people",
            Some("people"),
            true,
            vec![("name", FieldType::Text, "")],
        ),
        ("tags", None, true, vec![("name", FieldType::Text, "")]),
        ("staff", None, false, vec![("name", FieldType::Text, "")]),
        (
            "articles",
            Some("blog"),
            true,
            vec![
                ("title", FieldType::Text, ""),
                ("on", FieldType::Date, ""),
                ("cover", FieldType::Image, ""),
                ("author", FieldType::Reference, "people"),
                ("editor", FieldType::Reference, "staff"),
                ("tags", FieldType::MultiRef, "tags"),
            ],
        ),
    ] {
        let id = new_id();
        let mut fields = fields;
        if slug == "people" {
            fields.push(("photo", FieldType::Image, ""));
        }
        let fields: Vec<Field> = (fields.into_iter().enumerate())
            .map(|(i, (key, field_type, to))| {
                let options = match to {
                    "" => json!({}),
                    to => json!({ "collection": to }),
                };
                Field {
                    id: new_id(),
                    collection_id: id.clone(),
                    name: key.into(),
                    key: key.into(),
                    field_type,
                    options: serde_json::from_value(options).unwrap(),
                    position: i as i64,
                    ..Field::default()
                }
            })
            .collect();
        let collection = Collection {
            id: id.clone(),
            site_id: site_id.into(),
            name: slug.into(),
            slug: slug.into(),
            route: route.map(str::to_owned),
            title_field: Some(fields[0].key.clone()),
            settings: serde_json::from_value(json!({ "public_api": public })).unwrap(),
            ..Collection::default()
        };
        let mut tx = gesso_db::begin_immediate(pool).await.unwrap();
        collections::create_with_fields_in(&mut tx, &collection, &fields)
            .await
            .unwrap();
        tx.commit().await.unwrap();
        made.push(id);
    }
    let add = |collection: usize, slug: &'static str, status: ItemStatus, data: Value| {
        let collection_id = made[collection].clone();
        async move {
            let item = Item {
                id: new_id(),
                collection_id,
                slug: slug.into(),
                data: data.as_object().unwrap().clone(),
                status,
                ..Item::default()
            };
            items::create(pool, item).await.unwrap().id
        }
    };
    use ItemStatus::{Draft, Published};
    let ada = add(
        0,
        "ada",
        Published,
        json!({ "name": "Ada", "photo": COVER }),
    )
    .await;
    let bob = add(0, "bob", Draft, json!({ "name": "SECRET Bob" })).await;
    let food = add(1, "food", Published, json!({ "name": "Food" })).await;
    let city = add(1, "city", Published, json!({ "name": "City" })).await;
    let hidden = add(1, "hidden", Draft, json!({ "name": "SECRET tag" })).await;
    let staff = add(2, "sam", Published, json!({ "name": "SECRET Sam" })).await;
    for (slug, data) in [
        (
            "bread",
            json!({ "title": "Bread", "on": "2026-03-01", "author": ada, "editor": staff,
                    "tags": [food, hidden, city], "cover": COVER }),
        ),
        (
            "apples",
            json!({ "title": "apples", "on": "2026-02-01", "author": bob, "tags": [food] }),
        ),
        ("cheese", json!({ "title": "Cheese", "author": ada })),
    ] {
        add(3, slug, Published, data).await;
    }
}
