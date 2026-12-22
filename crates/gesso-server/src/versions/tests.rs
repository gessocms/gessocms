use crate::config::test_config;
use crate::http::app;
use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use gesso_core::content::{new_id, Node, Page, Site};
use gesso_core::roles::Role;
use gesso_db::users::role_str;
use gesso_db::{pages, sites};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use tower::ServiceExt;

struct Env {
    app: axum::Router,
    pool: SqlitePool,
    site_id: String,
    page_id: String,
    heading_id: String,
    csrf: String,
    csrf_cookie: String,
}

struct Reply {
    status: StatusCode,
    body: Value,
}

fn hash_token(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

fn session_token() -> String {
    let mut raw = [0u8; 32];
    getrandom::fill(&mut raw).unwrap();
    base64::Engine::encode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, raw)
}

async fn insert_user(pool: &SqlitePool, role: Role) -> String {
    let id = new_id();
    let name = format!("{}-{id}", role_str(role));
    let role = role_str(role);
    sqlx::query("INSERT INTO users (id, name, role, created_at) VALUES (?, ?, ?, 1)")
        .bind(&id)
        .bind(&name)
        .bind(role)
        .execute(pool)
        .await
        .unwrap();
    id
}

async fn session_cookie(pool: &SqlitePool, user_id: &str) -> String {
    let token = session_token();
    let hash = hash_token(&token);
    let now = gesso_db::now_ms();
    gesso_db::sessions::create(pool, &hash, user_id, now, now + 60_000)
        .await
        .unwrap();
    format!("__Host-gesso_session={token}")
}

fn tree(heading_id: &str) -> Node {
    Node {
        id: new_id(),
        kind: "section".into(),
        style: Map::new(),
        text: None,
        binding: None,
        children: vec![Node {
            id: heading_id.into(),
            kind: "heading".into(),
            style: Map::new(),
            text: Some("Hello".into()),
            binding: None,
            children: vec![],
        }],
    }
}

async fn csrf_from(app: &axum::Router) -> (String, String) {
    let res = app
        .clone()
        .oneshot(Request::get("/editor/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    let header = res
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find(|v| v.starts_with("gesso_csrf="))
        .unwrap();
    let pair = header.split(';').next().unwrap();
    let token = pair.strip_prefix("gesso_csrf=").unwrap().to_owned();
    (token, pair.to_owned())
}

async fn env() -> Env {
    let pool = crate::http::test_pool().await;
    let site = sites::create(
        &pool,
        Site {
            id: new_id(),
            name: "Acme".into(),
            domain: "acme.test".into(),
            settings: Map::new(),
            created_at: 0,
        },
    )
    .await
    .unwrap();
    let heading_id = new_id();
    let page = pages::create(
        &pool,
        Page {
            id: new_id(),
            site_id: site.id.clone(),
            slug: String::new(),
            title: "Home".into(),
            tree: tree(&heading_id),
            seo: Map::new(),
            updated_at: 0,
        },
    )
    .await
    .unwrap();
    let app = app(&test_config(), pool.clone());
    let (csrf, csrf_cookie) = csrf_from(&app).await;
    Env {
        app,
        pool,
        site_id: site.id,
        page_id: page.id,
        heading_id,
        csrf,
        csrf_cookie,
    }
}

impl Env {
    async fn authed(&self, role: Role) -> Client {
        let user = insert_user(&self.pool, role).await;
        let session = session_cookie(&self.pool, &user).await;
        Client {
            app: self.app.clone(),
            cookie: format!("{}; {session}", self.csrf_cookie),
            csrf: self.csrf.clone(),
        }
    }

    fn changes(&self) -> String {
        format!(
            "/api/editor/sites/{}/pages/{}/changes",
            self.site_id, self.page_id
        )
    }

    fn versions(&self) -> String {
        format!(
            "/api/editor/sites/{}/pages/{}/versions",
            self.site_id, self.page_id
        )
    }
}

struct Client {
    app: axum::Router,
    cookie: String,
    csrf: String,
}

impl Client {
    async fn call(&self, method: Method, uri: &str, body: Option<Value>) -> Reply {
        self.call_csrf(method, uri, body, true).await
    }

    async fn call_csrf(&self, method: Method, uri: &str, body: Option<Value>, csrf: bool) -> Reply {
        let mut req = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::HOST, "localhost:4848")
            .header(header::ORIGIN, "http://localhost:4848")
            .header(header::COOKIE, &self.cookie);
        if csrf {
            req = req.header("x-csrf-token", &self.csrf);
        }
        let body = match body {
            Some(b) => {
                req = req.header(header::CONTENT_TYPE, "application/json");
                Body::from(b.to_string())
            }
            None => Body::empty(),
        };
        let res = self
            .app
            .clone()
            .oneshot(req.body(body).unwrap())
            .await
            .unwrap();
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), 1 << 20)
            .await
            .unwrap();
        let body = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap_or(Value::Null)
        };
        Reply { status, body }
    }

    async fn get(&self, uri: &str) -> Reply {
        self.call(Method::GET, uri, None).await
    }

    async fn post(&self, uri: &str, body: Value) -> Reply {
        self.call(Method::POST, uri, Some(body)).await
    }

    async fn delete(&self, uri: &str) -> Reply {
        self.call(Method::DELETE, uri, None).await
    }
}

fn set_patch(id: &str, text: &str) -> Value {
    json!({ "patch": [{ "op": "set", "id": id, "prop": "text", "value": text }] })
}

#[tokio::test]
async fn anonymous_is_401() {
    let env = env().await;
    let res = env
        .app
        .clone()
        .oneshot(Request::get(env.versions()).body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn viewer_can_list_but_not_write() {
    let env = env().await;
    let viewer = env.authed(Role::Viewer).await;
    let list = viewer.get(&env.versions()).await;
    assert_eq!(list.status, StatusCode::OK);
    assert_eq!(list.body["versions"].as_array().unwrap().len(), 0);

    let save = viewer.post(&env.versions(), json!({ "name": "v1" })).await;
    assert_eq!(save.status, StatusCode::FORBIDDEN);
    assert_eq!(save.body["error"], "forbidden");

    let rec = viewer
        .post(&env.changes(), set_patch(&env.heading_id, "Hi"))
        .await;
    assert_eq!(rec.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn csrf_required_on_save() {
    let env = env().await;
    let ed = env.authed(Role::Editor).await;
    let res = ed
        .call_csrf(
            Method::POST,
            &env.versions(),
            Some(json!({ "name": "v1" })),
            false,
        )
        .await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn change_record_keep_undo_and_history() {
    let env = env().await;
    let ed = env.authed(Role::Editor).await;
    let created = ed
        .post(&env.changes(), set_patch(&env.heading_id, "Hi"))
        .await;
    assert_eq!(created.status, StatusCode::CREATED);
    assert_eq!(created.body["status"], "proposed");
    assert_eq!(created.body["source"], "user");
    let id = created.body["id"].as_str().unwrap().to_owned();

    let listed = ed.get(&env.changes()).await;
    assert_eq!(listed.body["changes"].as_array().unwrap().len(), 1);

    let kept = ed
        .post(&format!("{}/{id}/keep", env.changes()), json!({}))
        .await;
    assert_eq!(kept.status, StatusCode::OK);
    assert_eq!(kept.body["status"], "kept");
    let page = pages::get(&env.pool, &env.page_id).await.unwrap().unwrap();
    assert_eq!(page.tree.children[0].text.as_deref(), Some("Hi"));

    let undone = ed
        .post(&format!("{}/{id}/undo", env.changes()), json!({}))
        .await;
    assert_eq!(undone.status, StatusCode::OK);
    assert_eq!(undone.body["status"], "undone");
    let page = pages::get(&env.pool, &env.page_id).await.unwrap().unwrap();
    assert_eq!(page.tree.children[0].text.as_deref(), Some("Hello"));

    let again = ed
        .post(&format!("{}/{id}/keep", env.changes()), json!({}))
        .await;
    assert_eq!(again.status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn version_save_list_restore_round_trip() {
    let env = env().await;
    let ed = env.authed(Role::Owner).await;
    let saved = ed
        .post(&env.versions(), json!({ "name": "  Launch  " }))
        .await;
    assert_eq!(saved.status, StatusCode::CREATED);
    assert_eq!(saved.body["name"], "Launch");
    let vid = saved.body["id"].as_str().unwrap().to_owned();

    let listed = ed.get(&env.versions()).await;
    assert_eq!(listed.body["versions"].as_array().unwrap().len(), 1);
    assert_eq!(listed.body["versions"][0]["name"], "Launch");

    let rec = ed
        .post(&env.changes(), set_patch(&env.heading_id, "Changed"))
        .await;
    let cid = rec.body["id"].as_str().unwrap().to_owned();
    ed.post(&format!("{}/{cid}/keep", env.changes()), json!({}))
        .await;
    assert_eq!(
        pages::get(&env.pool, &env.page_id)
            .await
            .unwrap()
            .unwrap()
            .tree
            .children[0]
            .text
            .as_deref(),
        Some("Changed")
    );

    let viewer = env.authed(Role::Viewer).await;
    let preview = viewer.get(&format!("{}/{vid}", env.versions())).await;
    assert_eq!(preview.status, StatusCode::OK);
    assert_eq!(
        preview.body["root"]["children"][0]["children"][0]["props"]["text"],
        "Hello"
    );
    assert_eq!(
        pages::get(&env.pool, &env.page_id)
            .await
            .unwrap()
            .unwrap()
            .tree
            .children[0]
            .text
            .as_deref(),
        Some("Changed")
    );

    let restored = ed
        .post(&format!("{}/{vid}/restore", env.versions()), json!({}))
        .await;
    assert_eq!(restored.status, StatusCode::OK);
    assert_eq!(restored.body["id"], env.page_id);
    assert_eq!(restored.body["siteId"], env.site_id);
    assert_eq!(
        restored.body["root"]["children"][0]["children"][0]["props"]["text"],
        "Hello"
    );
    assert_eq!(
        pages::get(&env.pool, &env.page_id)
            .await
            .unwrap()
            .unwrap()
            .tree
            .children[0]
            .text
            .as_deref(),
        Some("Hello")
    );

    let audit = gesso_db::audit::recent(&env.pool, 10).await.unwrap();
    assert!(audit.iter().any(|e| e.event == "version_save"));
    assert!(audit.iter().any(|e| e.event == "version_restore"));
    assert!(audit.iter().any(|e| e.event == "change_record"));
    assert!(audit.iter().any(|e| e.event == "change_keep"));
    assert!(audit.iter().any(|e| e.ip.is_some()));
}

#[tokio::test]
async fn restore_from_another_page_is_404() {
    let env = env().await;
    let ed = env.authed(Role::Editor).await;
    let saved = ed.post(&env.versions(), json!({ "name": "A" })).await;
    let vid = saved.body["id"].as_str().unwrap().to_owned();
    let other = pages::create(
        &env.pool,
        Page {
            id: new_id(),
            site_id: env.site_id.clone(),
            slug: "other".into(),
            title: "Other".into(),
            tree: tree(&new_id()),
            seo: Map::new(),
            updated_at: 0,
        },
    )
    .await
    .unwrap();
    let preview = ed
        .get(&format!(
            "/api/editor/sites/{}/pages/{}/versions/{vid}",
            env.site_id, other.id
        ))
        .await;
    assert_eq!(preview.status, StatusCode::NOT_FOUND);
    let res = ed
        .post(
            &format!(
                "/api/editor/sites/{}/pages/{}/versions/{vid}/restore",
                env.site_id, other.id
            ),
            json!({}),
        )
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn other_site_page_is_404() {
    let env = env().await;
    let other = sites::create(
        &env.pool,
        Site {
            id: new_id(),
            name: "Other".into(),
            domain: "other.test".into(),
            settings: Map::new(),
            created_at: 0,
        },
    )
    .await
    .unwrap();
    let ed = env.authed(Role::Editor).await;
    let res = ed
        .get(&format!(
            "/api/editor/sites/{}/pages/{}/versions",
            other.id, env.page_id
        ))
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn invalid_patch_and_empty_name() {
    let env = env().await;
    let ed = env.authed(Role::Editor).await;
    let bad = ed.post(&env.changes(), set_patch("missing", "x")).await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);

    let empty = ed.post(&env.versions(), json!({ "name": "   " })).await;
    assert_eq!(empty.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(empty.body["field"], "name");
}

#[tokio::test]
async fn out_of_order_undo_is_409_and_leaves_later_edit() {
    let env = env().await;
    let ed = env.authed(Role::Editor).await;
    let a = ed
        .post(&env.changes(), set_patch(&env.heading_id, "A"))
        .await;
    let aid = a.body["id"].as_str().unwrap().to_owned();
    ed.post(&format!("{}/{aid}/keep", env.changes()), json!({}))
        .await;
    let b = ed
        .post(&env.changes(), set_patch(&env.heading_id, "B"))
        .await;
    let bid = b.body["id"].as_str().unwrap().to_owned();
    ed.post(&format!("{}/{bid}/keep", env.changes()), json!({}))
        .await;
    let undo = ed
        .post(&format!("{}/{aid}/undo", env.changes()), json!({}))
        .await;
    assert_eq!(undo.status, StatusCode::CONFLICT);
    assert_eq!(
        pages::get(&env.pool, &env.page_id)
            .await
            .unwrap()
            .unwrap()
            .tree
            .children[0]
            .text
            .as_deref(),
        Some("B")
    );
}

#[tokio::test]
async fn undo_follows_keep_order_not_record_order() {
    let env = env().await;
    let ed = env.authed(Role::Editor).await;
    let a = ed
        .post(&env.changes(), set_patch(&env.heading_id, "A"))
        .await;
    let aid = a.body["id"].as_str().unwrap().to_owned();
    let b = ed
        .post(&env.changes(), set_patch(&env.heading_id, "B"))
        .await;
    let bid = b.body["id"].as_str().unwrap().to_owned();
    ed.post(&format!("{}/{bid}/keep", env.changes()), json!({}))
        .await;
    ed.post(&format!("{}/{aid}/keep", env.changes()), json!({}))
        .await;
    let undo = ed
        .post(&format!("{}/{bid}/undo", env.changes()), json!({}))
        .await;
    assert_eq!(undo.status, StatusCode::CONFLICT);
    assert_eq!(
        pages::get(&env.pool, &env.page_id)
            .await
            .unwrap()
            .unwrap()
            .tree
            .children[0]
            .text
            .as_deref(),
        Some("A")
    );
}

#[tokio::test]
async fn record_with_keep_applies_immediately() {
    let env = env().await;
    let ed = env.authed(Role::Editor).await;
    let created = ed
        .post(
            &env.changes(),
            json!({
                "patch": [{ "op": "set", "id": env.heading_id, "prop": "text", "value": "Hi" }],
                "keep": true
            }),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED);
    assert_eq!(created.body["status"], "kept");
    assert_eq!(
        pages::get(&env.pool, &env.page_id)
            .await
            .unwrap()
            .unwrap()
            .tree
            .children[0]
            .text
            .as_deref(),
        Some("Hi")
    );
}

#[tokio::test]
async fn record_ai_with_keep_stays_proposed() {
    let env = env().await;
    let ed = env.authed(Role::Editor).await;
    let created = ed
        .post(
            &env.changes(),
            json!({
                "source": "ai",
                "patch": [{ "op": "set", "id": env.heading_id, "prop": "text", "value": "Hi" }],
                "keep": true
            }),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED);
    assert_eq!(created.body["status"], "proposed");
    assert_eq!(
        pages::get(&env.pool, &env.page_id)
            .await
            .unwrap()
            .unwrap()
            .tree
            .children[0]
            .text
            .as_deref(),
        Some("Hello")
    );
}

#[tokio::test]
async fn undo_after_version_restore_is_409() {
    let env = env().await;
    let ed = env.authed(Role::Editor).await;
    let rec = ed
        .post(&env.changes(), set_patch(&env.heading_id, "Hi"))
        .await;
    let cid = rec.body["id"].as_str().unwrap().to_owned();
    ed.post(&format!("{}/{cid}/keep", env.changes()), json!({}))
        .await;
    let saved = ed.post(&env.versions(), json!({ "name": "snap" })).await;
    let vid = saved.body["id"].as_str().unwrap().to_owned();
    let restored = ed
        .post(&format!("{}/{vid}/restore", env.versions()), json!({}))
        .await;
    assert_eq!(restored.status, StatusCode::OK);
    let undo = ed
        .post(&format!("{}/{cid}/undo", env.changes()), json!({}))
        .await;
    assert_eq!(undo.status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn extra_props_round_trip_on_keep() {
    let env = env().await;
    let ed = env.authed(Role::Editor).await;
    let rec = ed
        .post(
            &env.changes(),
            json!({ "patch": [{ "op": "set", "id": env.heading_id, "prop": "level", "value": 2 }] }),
        )
        .await;
    assert_eq!(rec.status, StatusCode::CREATED);
    let cid = rec.body["id"].as_str().unwrap().to_owned();
    let kept = ed
        .post(&format!("{}/{cid}/keep", env.changes()), json!({}))
        .await;
    assert_eq!(kept.status, StatusCode::OK);
    let page = ed.get(&format!("/api/editor/pages/{}", env.page_id)).await;
    assert_eq!(page.status, StatusCode::OK);
    assert_eq!(
        page.body["root"]["children"][0]["children"][0]["props"]["level"],
        2
    );

    let link_id = new_id();
    let parent = pages::get(&env.pool, &env.page_id)
        .await
        .unwrap()
        .unwrap()
        .tree
        .id;
    let href = ed
        .post(
            &env.changes(),
            json!({
                "patch": [{
                    "op": "insert",
                    "parent": parent,
                    "index": 1,
                    "node": {
                        "id": link_id,
                        "kind": "link",
                        "props": { "text": "Go", "href": "https://example.com" },
                        "children": []
                    }
                }]
            }),
        )
        .await;
    assert_eq!(href.status, StatusCode::CREATED, "{}", href.body);
    let hid = href.body["id"].as_str().unwrap().to_owned();
    ed.post(&format!("{}/{hid}/keep", env.changes()), json!({}))
        .await;
    let page = ed.get(&format!("/api/editor/pages/{}", env.page_id)).await;
    let kids = page.body["root"]["children"][0]["children"]
        .as_array()
        .unwrap();
    let link = kids.iter().find(|n| n["id"] == link_id).unwrap();
    assert_eq!(link["props"]["href"], "https://example.com");

    let img_id = new_id();
    let img = ed
        .post(
            &env.changes(),
            json!({
                "patch": [{
                    "op": "insert",
                    "parent": parent,
                    "index": 2,
                    "node": {
                        "id": img_id,
                        "kind": "image",
                        "props": { "src": "/media/photo.jpg", "alt": "A photo" },
                        "children": []
                    }
                }]
            }),
        )
        .await;
    assert_eq!(img.status, StatusCode::CREATED, "{}", img.body);
    let iid = img.body["id"].as_str().unwrap().to_owned();
    ed.post(&format!("{}/{iid}/keep", env.changes()), json!({}))
        .await;
    let page = ed.get(&format!("/api/editor/pages/{}", env.page_id)).await;
    let kids = page.body["root"]["children"][0]["children"]
        .as_array()
        .unwrap();
    let image = kids.iter().find(|n| n["id"] == img_id).unwrap();
    assert_eq!(image["props"]["src"], "/media/photo.jpg");
    assert_eq!(image["props"]["alt"], "A photo");

    let bad = ed
        .post(
            &env.changes(),
            json!({ "patch": [{ "op": "set", "id": env.heading_id, "prop": "href", "value": "javascript:alert(1)" }] }),
        )
        .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn a_refused_change_says_what_is_wrong() {
    let env = env().await;
    let ed = env.authed(Role::Editor).await;
    let id = &env.heading_id;
    for (op, message) in [
        (
            json!({ "op": "set", "id": id, "prop": "collection", "value": "posts" }),
            "invalid prop name",
        ),
        (
            json!({ "op": "set_style", "id": id, "prop": "mobile:nonsense", "value": "1px" }),
            "invalid prop name",
        ),
        (
            json!({ "op": "set_binding", "id": id, "binding": { "collection": "Not a slug" } }),
            "invalid collection binding",
        ),
        (json!({ "op": "remove", "id": new_id() }), "node not found"),
    ] {
        let res = ed.post(&env.changes(), json!({ "patch": [op] })).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.body);
        assert_eq!(res.body["field"], "patch");
        assert_eq!(res.body["message"], message);
    }
}

#[tokio::test]
async fn delete_version_auth_csrf_isolation_and_frees_slot() {
    let env = env().await;
    let anon = env
        .app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri(format!("{}/x", env.versions()))
                .header(header::HOST, "localhost:4848")
                .header(header::ORIGIN, "http://localhost:4848")
                .header(header::COOKIE, &env.csrf_cookie)
                .header("x-csrf-token", &env.csrf)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(anon.status(), StatusCode::UNAUTHORIZED);

    let viewer = env.authed(Role::Viewer).await;
    let saved_owner = env.authed(Role::Owner).await;
    let saved = saved_owner
        .post(&env.versions(), json!({ "name": "keep" }))
        .await;
    let vid = saved.body["id"].as_str().unwrap().to_owned();
    let forbidden = viewer.delete(&format!("{}/{vid}", env.versions())).await;
    assert_eq!(forbidden.status, StatusCode::FORBIDDEN);

    let ed = env.authed(Role::Editor).await;
    let no_csrf = ed
        .call_csrf(
            Method::DELETE,
            &format!("{}/{vid}", env.versions()),
            None,
            false,
        )
        .await;
    assert_eq!(no_csrf.status, StatusCode::FORBIDDEN);

    let other = pages::create(
        &env.pool,
        Page {
            id: new_id(),
            site_id: env.site_id.clone(),
            slug: "other".into(),
            title: "Other".into(),
            tree: tree(&new_id()),
            seo: Map::new(),
            updated_at: 0,
        },
    )
    .await
    .unwrap();
    let cross = ed
        .delete(&format!(
            "/api/editor/sites/{}/pages/{}/versions/{vid}",
            env.site_id, other.id
        ))
        .await;
    assert_eq!(cross.status, StatusCode::NOT_FOUND);

    let gone = ed.delete(&format!("{}/{vid}", env.versions())).await;
    assert_eq!(gone.status, StatusCode::OK);
    let listed = ed.get(&env.versions()).await;
    assert_eq!(listed.body["versions"].as_array().unwrap().len(), 0);
    let audit = gesso_db::audit::recent(&env.pool, 10).await.unwrap();
    assert!(audit.iter().any(|e| e.event == "version_delete"));
}

#[tokio::test]
async fn change_mutations_write_audit_with_ip() {
    let env = env().await;
    let ed = env.authed(Role::Editor).await;
    let rec = ed
        .post(&env.changes(), set_patch(&env.heading_id, "Hi"))
        .await;
    let id = rec.body["id"].as_str().unwrap().to_owned();
    ed.post(&format!("{}/{id}/keep", env.changes()), json!({}))
        .await;
    ed.post(&format!("{}/{id}/undo", env.changes()), json!({}))
        .await;
    let audit = gesso_db::audit::recent(&env.pool, 20).await.unwrap();
    for event in ["change_record", "change_keep", "change_undo"] {
        assert!(
            audit.iter().any(|e| e.event == event && e.ip.is_some()),
            "missing {event}"
        );
    }
}

/// A `posts` collection with a title and a cover, two published items and a draft.
async fn posts(env: &Env) {
    use gesso_core::content::{Collection, Field, FieldType, Item, ItemStatus};
    let id = new_id();
    let field = |key: &str, field_type, position| Field {
        id: new_id(),
        collection_id: id.clone(),
        name: key.into(),
        key: key.into(),
        field_type,
        required: false,
        position,
    };
    gesso_db::collections::create_with_fields(
        &env.pool,
        &Collection {
            id: id.clone(),
            site_id: env.site_id.clone(),
            name: "Posts".into(),
            slug: "posts".into(),
        },
        &[
            field("title", FieldType::Text, 0),
            field("body", FieldType::RichText, 1),
        ],
    )
    .await
    .unwrap();
    for (slug, status) in [
        ("alpha", ItemStatus::Published),
        ("beta", ItemStatus::Published),
        ("gamma", ItemStatus::Draft),
    ] {
        let data =
            json!({ "title": format!("Post {slug}"), "body": "<p>Hi<script>x</script></p>" });
        gesso_db::items::create(
            &env.pool,
            Item {
                id: new_id(),
                collection_id: id.clone(),
                slug: slug.into(),
                status,
                data: data.as_object().unwrap().clone(),
                updated_at: 0,
            },
        )
        .await
        .unwrap();
    }
}

fn list_patch(parent: &str, list: &str) -> Value {
    json!({ "patch": [{
        "op": "insert", "parent": parent, "index": 1,
        "node": {
            "id": list, "kind": "collection-list", "props": {},
            "binding": { "collection": "posts", "list": { "limit": 1 } },
            "style": { "display": "flex", "mobile:flex-direction": "column" },
            "children": [{
                "id": new_id(), "kind": "heading", "props": { "text": "Title", "level": 3 },
                "binding": { "collection": "posts", "field": "title" },
                "children": []
            }]
        }
    }] })
}

#[tokio::test]
async fn undoing_a_removed_list_brings_its_items_back() {
    let env = env().await;
    posts(&env).await;
    let ed = env.authed(Role::Editor).await;
    let page_url = format!("/api/editor/pages/{}", env.page_id);
    let stored = pages::get(&env.pool, &env.page_id).await.unwrap().unwrap();
    let list = new_id();
    let keep = |change: Reply| {
        assert_eq!(change.status, StatusCode::CREATED, "{}", change.body);
        format!("{}/{}", env.changes(), change.body["id"].as_str().unwrap())
    };

    let inserted = keep(
        ed.post(&env.changes(), list_patch(&stored.tree.id, &list))
            .await,
    );
    let kept = ed.post(&format!("{inserted}/keep"), json!({})).await;
    assert_eq!(kept.status, StatusCode::OK, "{}", kept.body);
    let before = ed.get(&page_url).await.body["root"].clone();
    let node = &before["children"][0]["children"][1];
    assert_eq!(
        node["binding"],
        json!({ "collection": "posts", "list": { "limit": 1 } })
    );
    assert_eq!(node["children"][0]["binding"]["field"], "title");
    assert_eq!(node["style"]["mobile:flex-direction"], "column");

    let removed = keep(
        ed.post(
            &env.changes(),
            json!({ "patch": [{ "op": "remove", "id": list }] }),
        )
        .await,
    );
    ed.post(&format!("{removed}/keep"), json!({})).await;
    let undone = ed.post(&format!("{removed}/undo"), json!({})).await;
    assert_eq!(undone.status, StatusCode::OK, "{}", undone.body);
    assert_eq!(ed.get(&page_url).await.body["root"], before);
}

#[tokio::test]
async fn canvas_data_is_what_publishing_shows() {
    let env = env().await;
    posts(&env).await;
    let appearance = json!({
        "revision": 1,
        "components": [{
            "name": "Banner", "placement": "header",
            "node": { "id": "b1", "kind": "text", "props": { "text": "Sale" }, "children": [] }
        }, {
            "name": "Foot", "placement": "footer",
            "node": { "id": "f1", "kind": "text", "props": { "text": "Bye" },
                      "style": { "color": "#ff0000" }, "children": [] }
        }],
        "links": [{ "label": "Home", "href": "/", "depth": 0 }],
        "theme": { "font": "serif", "ink": "#111111", "paper": "#fafafa", "spacing": 24 },
        "webfont_url": "https://fonts.example/a.css", "webfont_family": "Inter"
    });
    sqlx::query("INSERT INTO site_appearance(site_id,revision,document) VALUES(?,1,?)")
        .bind(&env.site_id)
        .bind(appearance.to_string())
        .execute(&env.pool)
        .await
        .unwrap();
    let url = format!("/api/editor/pages/{}/canvas", env.page_id);
    let ed = env.authed(Role::Viewer).await;
    let got = ed
        .get(&format!(
            "{url}?fields=posts.title,posts.body,missing.title"
        ))
        .await;
    assert_eq!(got.status, StatusCode::OK, "{}", got.body);
    let body = &got.body;
    assert_eq!(body["root"]["background-color"], "#fafafa");
    assert_eq!(body["root"]["padding"], "24px");
    assert!(body["root"]["font-family"]
        .as_str()
        .unwrap()
        .contains("Inter"));
    assert_eq!(body["webfont"], "https://fonts.example/a.css");
    let regions = |key: &str| -> Vec<String> {
        body[key]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["region"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(regions("before"), ["header", "nav"]);
    assert_eq!(regions("after"), ["footer"]);
    assert_eq!(body["before"][0]["node"]["props"]["text"], "Sale");
    assert_eq!(body["after"][0]["node"]["style"]["color"], "#ff0000");
    // Drafts stay out, rich text is cleaned, unknown collections are left out.
    assert_eq!(
        body["lists"],
        json!({ "posts": { "name": "Posts", "items": [
            { "title": "Post alpha", "body": { "html": "<p>Hi</p>" } },
            { "title": "Post beta", "body": { "html": "<p>Hi</p>" } }
        ] } })
    );

    let bare = ed.get(&url).await;
    assert_eq!(bare.body["lists"], json!({}));
    let bad = ed.get(&format!("{url}?fields=posts.%3Cscript%3E")).await;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST);
    let missing = ed
        .get(&format!("/api/editor/pages/{}/canvas", new_id()))
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
}
