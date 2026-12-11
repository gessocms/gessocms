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
