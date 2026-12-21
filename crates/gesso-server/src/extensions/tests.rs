use crate::config::test_config;
use crate::http::app;
use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use gesso_core::content::{new_id, Site};
use gesso_core::roles::Role;
use gesso_db::sites;
use gesso_db::users::role_str;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use tower::ServiceExt;

struct Env {
    app: axum::Router,
    pool: SqlitePool,
    site_id: String,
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
    let app = app(&test_config(), pool.clone());
    let (csrf, csrf_cookie) = csrf_from(&app).await;
    Env {
        app,
        pool,
        site_id: site.id,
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

    fn path(&self, rest: &str) -> String {
        format!("/api/editor/sites/{}{rest}", self.site_id)
    }
}

struct Client {
    app: axum::Router,
    cookie: String,
    csrf: String,
}

impl Client {
    async fn call(&self, method: Method, uri: &str, body: Option<Value>, csrf: bool) -> Reply {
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
        self.call(Method::GET, uri, None, true).await
    }

    async fn post(&self, uri: &str) -> Reply {
        self.call(Method::POST, uri, Some(json!({})), true).await
    }

    async fn put(&self, uri: &str, body: Value) -> Reply {
        self.call(Method::PUT, uri, Some(body), true).await
    }
}

#[tokio::test]
async fn catalog_lists_first_party_extensions() {
    let env = env().await;
    let c = env.authed(Role::Viewer).await;
    let res = c.get(&env.path("/extensions")).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    let list = res.body["extensions"].as_array().unwrap();
    assert!(list.iter().any(|e| e["id"] == "reading-time"));
    assert!(list.iter().any(|e| e["id"] == "home-link"));
    assert!(list.iter().any(|e| e["id"] == "table-of-contents"));
    assert!(list.iter().any(|e| e["verified"] == true));
    assert_eq!(res.body["canConfigure"], false);
    assert!(res.body["integrations"].as_array().unwrap().len() >= 2);
}

#[tokio::test]
async fn viewer_and_editor_cannot_install_owner_can() {
    let env = env().await;
    let viewer = env.authed(Role::Viewer).await;
    let denied = viewer
        .post(&env.path("/extensions/reading-time/install"))
        .await;
    assert_eq!(denied.status, StatusCode::FORBIDDEN);

    let editor = env.authed(Role::Editor).await;
    let listed = editor.get(&env.path("/extensions")).await;
    assert_eq!(listed.status, StatusCode::OK);
    assert_eq!(listed.body["canConfigure"], false);
    let editor_denied = editor
        .post(&env.path("/extensions/reading-time/install"))
        .await;
    assert_eq!(editor_denied.status, StatusCode::FORBIDDEN);

    let owner = env.authed(Role::Owner).await;
    let created = owner
        .post(&env.path("/extensions/reading-time/install"))
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{:?}", created.body);
    assert_eq!(created.body["installed"], true);
    assert_eq!(created.body["enabled"], true);

    let again = owner
        .post(&env.path("/extensions/reading-time/install"))
        .await;
    assert_eq!(again.status, StatusCode::CONFLICT);

    let enable = editor
        .post(&env.path("/extensions/reading-time/enable"))
        .await;
    assert_eq!(enable.status, StatusCode::FORBIDDEN);
    let cfg = editor
        .put(
            &env.path("/extensions/reading-time/config"),
            json!({ "config": { "wordsPerMinute": 180 } }),
        )
        .await;
    assert_eq!(cfg.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn enable_disable_config_and_uninstall() {
    let env = env().await;
    let c = env.authed(Role::Owner).await;
    let path = env.path("/extensions/reading-time");
    assert_eq!(
        c.post(&format!("{path}/install")).await.status,
        StatusCode::CREATED
    );

    let off = c.post(&format!("{path}/disable")).await;
    assert_eq!(off.status, StatusCode::OK);
    assert_eq!(off.body["enabled"], false);

    let on = c.post(&format!("{path}/enable")).await;
    assert_eq!(on.body["enabled"], true);

    let bad = c
        .put(
            &format!("{path}/config"),
            json!({ "config": { "wordsPerMinute": 1 } }),
        )
        .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(bad.body["field"], "wordsPerMinute");

    let ok = c
        .put(
            &format!("{path}/config"),
            json!({ "config": { "wordsPerMinute": 180 } }),
        )
        .await;
    assert_eq!(ok.status, StatusCode::OK, "{:?}", ok.body);
    assert_eq!(ok.body["config"]["wordsPerMinute"], 180);

    let gone = c.post(&format!("{path}/uninstall")).await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT);
    let missing = c.post(&format!("{path}/enable")).await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn csrf_and_unknown_id() {
    let env = env().await;
    let c = env.authed(Role::Owner).await;
    let no_csrf = c
        .call(
            Method::POST,
            &env.path("/extensions/home-link/install"),
            Some(json!({})),
            false,
        )
        .await;
    assert_eq!(no_csrf.status, StatusCode::FORBIDDEN);

    let unknown = c.post(&env.path("/extensions/not-real/install")).await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);

    let evil = c
        .call(
            Method::POST,
            &env.path("/extensions/home-link/install"),
            Some(json!({})),
            true,
        )
        .await;
    // matching origin + csrf succeeds (created)
    assert_eq!(evil.status, StatusCode::CREATED);
}

#[tokio::test]
async fn runtime_skips_disabled() {
    let env = env().await;
    let c = env.authed(Role::Owner).await;
    c.post(&env.path("/extensions/rss-feed/install")).await;
    c.post(&env.path("/extensions/rss-feed/disable")).await;
    c.post(&env.path("/extensions/llms-txt/install")).await;
    let rt = super::runtime_for_site(&env.pool, &env.site_id)
        .await
        .unwrap();
    assert!(!rt.is_enabled("rss-feed"));
    assert!(rt.is_enabled("llms-txt"));
}
