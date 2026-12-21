use crate::config::test_config;
use crate::http::{app_for_test, AppState};
use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use gesso_core::content::new_id;
use gesso_core::roles::Role;
use gesso_db::users::role_str;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use std::fs;
use std::path::Path;
use tower::ServiceExt;

struct Env {
    app: axum::Router,
    pool: SqlitePool,
    data: std::path::PathBuf,
    csrf: String,
    csrf_cookie: String,
    _tmp: tempfile::TempDir,
}

struct Reply {
    status: StatusCode,
    body: Value,
    bytes: Vec<u8>,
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
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let mut cfg = test_config();
    cfg.data_dir = data.clone();
    cfg.database_url = None;
    cfg.ensure_data_dirs().unwrap();
    let pool = gesso_db::connect(&cfg.database_url()).await.unwrap();
    let app = app_for_test(AppState::new(&cfg, pool.clone()));
    let (csrf, csrf_cookie) = csrf_from(&app).await;
    Env {
        app,
        pool,
        data,
        csrf,
        csrf_cookie,
        _tmp: tmp,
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
}

struct Client {
    app: axum::Router,
    cookie: String,
    csrf: String,
}

impl Client {
    async fn call(&self, method: Method, uri: &str, body: Option<Value>) -> Reply {
        let mut req = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::HOST, "localhost:4848")
            .header(header::ORIGIN, "http://localhost:4848")
            .header(header::COOKIE, &self.cookie)
            .header("x-csrf-token", &self.csrf);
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
        let bytes = axum::body::to_bytes(res.into_body(), 8 << 20)
            .await
            .unwrap()
            .to_vec();
        let body = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap_or(Value::Null)
        };
        Reply {
            status,
            body,
            bytes,
        }
    }

    async fn get(&self, uri: &str) -> Reply {
        self.call(Method::GET, uri, None).await
    }

    async fn post(&self, uri: &str, body: Option<Value>) -> Reply {
        self.call(Method::POST, uri, body).await
    }

    async fn multipart(&self, uri: &str, filename: &str, data: &[u8]) -> Reply {
        let boundary = "gessoboundary";
        let mut body = Vec::new();
        body.extend_from_slice(
            format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{filename}\"\r\nContent-Type: application/gzip\r\n\r\n")
                .as_bytes(),
        );
        body.extend_from_slice(data);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        let req = Request::builder()
            .method(Method::POST)
            .uri(uri)
            .header(header::HOST, "localhost:4848")
            .header(header::ORIGIN, "http://localhost:4848")
            .header(header::COOKIE, &self.cookie)
            .header("x-csrf-token", &self.csrf)
            .header(
                header::CONTENT_TYPE,
                format!("multipart/form-data; boundary={boundary}"),
            )
            .body(Body::from(body))
            .unwrap();
        let res = self.app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), 1 << 20)
            .await
            .unwrap()
            .to_vec();
        let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        Reply {
            status,
            body,
            bytes,
        }
    }
}

fn write_media(data: &Path) {
    let dir = data.join("media").join("ab");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("original.bin"), b"media-bytes").unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn editor_cannot_manage_backups() {
    let env = env().await;
    write_media(&env.data);
    let ed = env.authed(Role::Editor).await;
    let list = ed.get("/api/editor/backups").await;
    assert_eq!(list.status, StatusCode::FORBIDDEN);
    let created = ed.post("/api/editor/backups", Some(json!({}))).await;
    assert_eq!(created.status, StatusCode::FORBIDDEN);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn owner_creates_lists_and_downloads_backup() {
    let env = env().await;
    write_media(&env.data);
    let owner = env.authed(Role::Owner).await;
    let empty = owner.get("/api/editor/backups").await;
    assert_eq!(empty.status, StatusCode::OK, "{:?}", empty.body);
    assert_eq!(empty.body["backups"].as_array().unwrap().len(), 0);
    assert!(empty.body["restore"]["command"]
        .as_str()
        .unwrap()
        .contains("gesso restore"));

    let created = owner.post("/api/editor/backups", Some(json!({}))).await;
    assert_eq!(created.status, StatusCode::CREATED, "{:?}", created.body);
    let id = created.body["id"].as_str().unwrap().to_owned();
    assert!(id.starts_with("gesso-"));
    assert!(created.body["bytes"].as_u64().unwrap() > 0);

    let listed = owner.get("/api/editor/backups").await;
    assert_eq!(listed.body["backups"][0]["id"], id);

    let dl = owner.get(&format!("/api/editor/backups/{id}")).await;
    assert_eq!(dl.status, StatusCode::OK);
    assert!(dl.bytes.starts_with(&[0x1f, 0x8b]), "expected gzip magic");
    assert_eq!(dl.body, Value::Null);

    let verified = owner
        .multipart(
            "/api/editor/backups/verify",
            &format!("{id}.tar.gz"),
            &dl.bytes,
        )
        .await;
    assert_eq!(verified.status, StatusCode::OK, "{:?}", verified.body);
    assert_eq!(verified.body["ok"], true);
    assert!(verified.body["files"].as_u64().unwrap() >= 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn verify_rejects_a_corrupt_archive() {
    let env = env().await;
    let owner = env.authed(Role::Owner).await;
    let bad = owner
        .multipart(
            "/api/editor/backups/verify",
            "bad.tar.gz",
            b"not-an-archive-at-all!!",
        )
        .await;
    assert_eq!(
        bad.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{:?}",
        bad.body
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn memory_sqlite_cannot_backup_over_http() {
    let pool = crate::http::test_pool().await;
    let app = app_for_test(AppState::new(&test_config(), pool.clone()));
    let (csrf, csrf_cookie) = csrf_from(&app).await;
    let user = insert_user(&pool, Role::Owner).await;
    let session = session_cookie(&pool, &user).await;
    let client = Client {
        app,
        cookie: format!("{csrf_cookie}; {session}"),
        csrf,
    };
    let created = client.post("/api/editor/backups", Some(json!({}))).await;
    assert_eq!(
        created.status,
        StatusCode::BAD_REQUEST,
        "{:?}",
        created.body
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn download_unknown_id_is_404() {
    let env = env().await;
    let owner = env.authed(Role::Owner).await;
    let missing = owner.get("/api/editor/backups/gesso-1").await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    let slip = owner.get("/api/editor/backups/../gesso.db").await;
    assert!(
        slip.status == StatusCode::NOT_FOUND || slip.status == StatusCode::BAD_REQUEST,
        "{:?}",
        slip.status
    );
}
