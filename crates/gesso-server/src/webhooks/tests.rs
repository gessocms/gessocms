use super::*;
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
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tower::ServiceExt;

struct Env {
    app: axum::Router,
    pool: SqlitePool,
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

async fn env(allow_loopback: bool) -> Env {
    let pool = crate::http::test_pool().await;
    let mut cfg = test_config();
    cfg.webhook_test_allow_loopback = allow_loopback;
    let state = AppState::new(&cfg, pool.clone());
    let app = app_for_test(state);
    let (csrf, csrf_cookie) = csrf_from(&app).await;
    Env {
        app,
        pool,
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

struct Captured {
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

async fn spawn_receiver() -> (u16, std::sync::Arc<std::sync::Mutex<Vec<Captured>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let rec = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let rec2 = rec.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let rec = rec2.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut tmp = [0u8; 2048];
                loop {
                    let n = sock.read(&mut tmp).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    if let Some(cap) = parse_http(&buf) {
                        rec.lock().unwrap().push(cap);
                        break;
                    }
                    if buf.len() > 64 * 1024 {
                        break;
                    }
                }
                let resp = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok";
                let _ = sock.write_all(resp).await;
            });
        }
    });
    (port, rec)
}

fn parse_http(buf: &[u8]) -> Option<Captured> {
    let header_end = buf.windows(4).position(|w| w == b"\r\n\r\n")?;
    let header_text = std::str::from_utf8(&buf[..header_end]).ok()?;
    let mut headers = Vec::new();
    for line in header_text.split("\r\n").skip(1) {
        let (n, v) = line.split_once(':')?;
        headers.push((n.trim().to_owned(), v.trim().to_owned()));
    }
    let len = headers.iter().find_map(|(k, v)| {
        k.eq_ignore_ascii_case("content-length")
            .then(|| v.parse::<usize>().ok())
            .flatten()
    })?;
    let body = buf.get(header_end + 4..header_end + 4 + len)?;
    Some(Captured {
        headers,
        body: body.to_vec(),
    })
}

fn header<'a>(cap: &'a Captured, name: &str) -> Option<&'a str> {
    cap.headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

async fn wait_delivery(client: &Client, hook_id: &str) -> Value {
    let uri = format!("/api/editor/webhooks/{hook_id}/deliveries");
    for _ in 0..50 {
        let got = client.get(&uri).await;
        assert_eq!(got.status, StatusCode::OK, "{:?}", got.body);
        if let Some(d) = got.body["deliveries"].as_array() {
            if let Some(first) = d.first() {
                if first["status"] != "pending" {
                    return first.clone();
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("webhook delivery did not finish");
}

#[tokio::test]
async fn viewer_cannot_manage_webhooks() {
    let env = env(false).await;
    let viewer = env.authed(Role::Viewer).await;
    let res = viewer
        .post(
            "/api/editor/webhooks",
            json!({"url":"https://hooks.example/h","events":["page.published"]}),
        )
        .await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    let list = viewer.get("/api/editor/webhooks").await;
    assert_eq!(list.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn ssrf_blocks_private_and_metadata_urls() {
    let env = env(false).await;
    let ed = env.authed(Role::Editor).await;
    for url in [
        "http://127.0.0.1/hook",
        "http://10.1.2.3/hook",
        "http://192.168.0.9/hook",
        "http://169.254.169.254/latest",
        "http://[::1]/hook",
        "file:///etc/passwd",
        "http://localhost/hook",
    ] {
        let res = ed
            .post(
                "/api/editor/webhooks",
                json!({"url": url, "events":["page.published"]}),
            )
            .await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{url}");
        assert_eq!(res.body["field"], "url");
    }
}

#[tokio::test]
async fn hmac_signing_and_delivery_log() {
    let (port, rec) = spawn_receiver().await;
    let env = env(true).await;
    let ed = env.authed(Role::Owner).await;
    let created = ed
        .post(
            "/api/editor/webhooks",
            json!({
                "url": format!("http://127.0.0.1:{port}/hook"),
                "events": ["page.published", "form.submitted"],
            }),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{:?}", created.body);
    let secret = created.body["secret"].as_str().unwrap().to_owned();
    let hook_id = created.body["id"].as_str().unwrap().to_owned();
    assert!(created.body["url"]
        .as_str()
        .unwrap()
        .starts_with("http://127.0.0.1:"));
    let listed = ed.get("/api/editor/webhooks").await;
    assert!(listed.body["webhooks"][0]["secret"].is_null());

    let mut cfg = test_config();
    cfg.webhook_test_allow_loopback = true;
    emit(
        &AppState::new(&cfg, env.pool.clone()),
        Event::PagePublished {
            page_id: "page1".into(),
            site_id: "site1".into(),
            slug: "home".into(),
            title: "Home".into(),
        },
    );
    let log = wait_delivery(&ed, &hook_id).await;
    assert_eq!(log["status"], "success");
    assert_eq!(log["responseCode"], 200);
    assert_eq!(log["event"], "page.published");

    let captured = rec.lock().unwrap();
    assert!(!captured.is_empty());
    let cap = &captured[0];
    assert_eq!(header(cap, "X-Gesso-Event"), Some("page.published"));
    let sig = header(cap, "X-Gesso-Signature-256").unwrap();
    let expected = crypto::signature_header(&secret, &cap.body);
    assert_eq!(sig, expected);
    let payload: Value = serde_json::from_slice(&cap.body).unwrap();
    assert_eq!(payload["event"], "page.published");
    assert_eq!(payload["data"]["pageId"], "page1");
}

#[tokio::test]
async fn csrf_is_required_to_create() {
    let env = env(false).await;
    let user = insert_user(&env.pool, Role::Owner).await;
    let session = session_cookie(&env.pool, &user).await;
    let req = Request::builder()
        .method("POST")
        .uri("/api/editor/webhooks")
        .header(header::HOST, "localhost:4848")
        .header(header::ORIGIN, "http://localhost:4848")
        .header(header::COOKIE, format!("{}; {session}", env.csrf_cookie))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({"url":"https://hooks.example/h","events":["page.published"]}).to_string(),
        ))
        .unwrap();
    let res = env.app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn form_submitted_is_delivered() {
    let (port, rec) = spawn_receiver().await;
    let env = env(true).await;
    let ed = env.authed(Role::Editor).await;
    let created = ed
        .post(
            "/api/editor/webhooks",
            json!({
                "url": format!("http://127.0.0.1:{port}/forms"),
                "events": ["form.submitted"],
            }),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{:?}", created.body);
    let hook_id = created.body["id"].as_str().unwrap().to_owned();
    emit(
        &{
            let mut cfg = test_config();
            cfg.webhook_test_allow_loopback = true;
            AppState::new(&cfg, env.pool.clone())
        },
        Event::FormSubmitted {
            form_id: "contact".into(),
            data: json!({"email": "a@b.test"}),
        },
    );
    let log = wait_delivery(&ed, &hook_id).await;
    assert_eq!(log["status"], "success");
    assert_eq!(log["event"], "form.submitted");
    let captured = rec.lock().unwrap();
    let payload: Value = serde_json::from_slice(&captured[0].body).unwrap();
    assert_eq!(payload["data"]["formId"], "contact");
}
