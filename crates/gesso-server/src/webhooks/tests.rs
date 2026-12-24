use super::*;
use crate::config::test_config;
use crate::http::{app_for_test, AppState};
use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use gesso_core::content::{new_id, Node, Page, Site, Target};
use gesso_core::roles::Role;
use gesso_db::users::role_str;
use gesso_db::{pages, sites};
use serde_json::{json, Map, Value};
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
    path: String,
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
        path: header_text.split(' ').nth(1)?.to_owned(),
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
async fn editor_cannot_manage_webhooks() {
    let env = env(false).await;
    let editor = env.authed(Role::Editor).await;
    let create = editor
        .post(
            "/api/editor/webhooks",
            json!({"url":"https://hooks.example/h","events":["page.published"]}),
        )
        .await;
    assert_eq!(create.status, StatusCode::FORBIDDEN);
    let list = editor.get("/api/editor/webhooks").await;
    assert_eq!(list.status, StatusCode::FORBIDDEN);
    let ping = editor
        .post("/api/editor/webhooks/wh_test/test", json!({}))
        .await;
    assert_eq!(ping.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn ssrf_blocks_private_and_metadata_urls() {
    let env = env(false).await;
    let ed = env.authed(Role::Owner).await;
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

    let state = emit_state(&env.pool);
    emit(
        &state,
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
async fn test_delivery_records_a_ping() {
    let (port, rec) = spawn_receiver().await;
    let env = env(true).await;
    let ed = env.authed(Role::Owner).await;
    let created = ed
        .post(
            "/api/editor/webhooks",
            json!({
                "url": format!("http://127.0.0.1:{port}/test"),
                "events": ["page.published"],
            }),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{:?}", created.body);
    let hook_id = created.body["id"].as_str().unwrap().to_owned();
    let paused = ed
        .call(
            Method::PATCH,
            &format!("/api/editor/webhooks/{hook_id}"),
            Some(json!({"enabled": false})),
        )
        .await;
    assert_eq!(paused.status, StatusCode::OK, "{:?}", paused.body);
    let ping = ed
        .post(&format!("/api/editor/webhooks/{hook_id}/test"), json!({}))
        .await;
    assert_eq!(ping.status, StatusCode::OK, "{:?}", ping.body);
    assert_eq!(ping.body["event"], "webhook.test");
    assert_eq!(ping.body["status"], "success");
    let captured = rec.lock().unwrap();
    assert!(!captured.is_empty());
    assert_eq!(header(&captured[0], "X-Gesso-Event"), Some("webhook.test"));
}

#[tokio::test]
async fn a_replaced_secret_is_shown_once_and_signs_from_then_on() {
    let (port, rec) = spawn_receiver().await;
    let env = env(true).await;
    let owner = env.authed(Role::Owner).await;
    let url = format!("http://127.0.0.1:{port}/hook");
    let created = owner
        .post(
            "/api/editor/webhooks",
            json!({"url": url, "events": ["page.published"]}),
        )
        .await;
    let path = format!(
        "/api/editor/webhooks/{}",
        created.body["id"].as_str().unwrap()
    );
    let replaced = owner
        .call(Method::PATCH, &path, Some(json!({"rotateSecret": true})))
        .await;
    assert_eq!(replaced.status, StatusCode::OK, "{:?}", replaced.body);
    let secret = replaced.body["secret"].as_str().unwrap().to_owned();
    assert_ne!(created.body["secret"], replaced.body["secret"]);
    assert!(owner.get(&path).await.body["secret"].is_null());

    owner.post(&format!("{path}/test"), json!({})).await;
    let captured = rec.lock().unwrap();
    assert_eq!(
        header(&captured[0], "X-Gesso-Signature-256").unwrap(),
        crypto::signature_header(&secret, &captured[0].body)
    );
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
    let ed = env.authed(Role::Owner).await;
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
    let state = emit_state(&env.pool);
    emit(
        &state,
        Event::FormSubmitted {
            form_id: "contact".into(),
            site_id: "site1".into(),
            title: "Contact".into(),
            submission_id: 1,
            data: json!(["a@b.test"]),
            fields: json!([{"label": "Email", "value": "a@b.test"}]),
        },
    );
    let log = wait_delivery(&ed, &hook_id).await;
    assert_eq!(log["status"], "success");
    assert_eq!(log["event"], "form.submitted");
    let captured = rec.lock().unwrap();
    let payload: Value = serde_json::from_slice(&captured[0].body).unwrap();
    assert_eq!(payload["data"]["formId"], "contact");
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

async fn seed_page(pool: &SqlitePool) -> (String, String, String) {
    let site = sites::create(
        pool,
        Site {
            id: new_id(),
            name: "Hooks".into(),
            domain: "hooks.test".into(),
            settings: Map::new(),
            created_at: 0,
        },
    )
    .await
    .unwrap();
    let heading_id = new_id();
    let page = pages::create(
        pool,
        Page {
            id: new_id(),
            site_id: site.id.clone(),
            slug: "hello".into(),
            title: "Hello".into(),
            tree: tree(&heading_id),
            seo: Map::new(),
            updated_at: 0,
        },
    )
    .await
    .unwrap();
    (site.id, page.id, heading_id)
}

async fn wait_deliveries(client: &Client, hook_id: &str, n: usize) -> Vec<Value> {
    let uri = format!("/api/editor/webhooks/{hook_id}/deliveries");
    for _ in 0..80 {
        let got = client.get(&uri).await;
        assert_eq!(got.status, StatusCode::OK, "{:?}", got.body);
        if let Some(d) = got.body["deliveries"].as_array() {
            let done: Vec<_> = d
                .iter()
                .filter(|row| row["status"] != "pending")
                .cloned()
                .collect();
            if done.len() >= n {
                return done;
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("webhook deliveries did not finish");
}

fn emit_state(pool: &SqlitePool) -> AppState {
    let mut cfg = test_config();
    cfg.webhook_test_allow_loopback = true;
    AppState::new(&cfg, pool.clone())
}

#[tokio::test]
async fn scheduled_publish_emits_page_published() {
    let (port, rec) = spawn_receiver().await;
    let env = env(true).await;
    let ed = env.authed(Role::Owner).await;
    let (site_id, page_id, _) = seed_page(&env.pool).await;
    let actor = insert_user(&env.pool, Role::Editor).await;
    let mut tx = gesso_db::begin_immediate(&env.pool).await.unwrap();
    gesso_db::schedules::set_in(
        &mut tx,
        &Target::page(&page_id),
        &actor,
        "2020-01-01T00:00:00.000Z",
        1,
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();

    let created = ed
        .post(
            "/api/editor/webhooks",
            json!({
                "url": format!("http://127.0.0.1:{port}/sched"),
                "events": ["page.published"],
            }),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{:?}", created.body);
    let hook_id = created.body["id"].as_str().unwrap().to_owned();

    let state = emit_state(&env.pool);
    crate::publish::schedule::fire_due(&state, i64::MAX)
        .await
        .unwrap();
    let log = wait_delivery(&ed, &hook_id).await;
    assert_eq!(log["status"], "success");
    assert_eq!(log["event"], "page.published");
    let captured = rec.lock().unwrap();
    let payload: Value = serde_json::from_slice(&captured[0].body).unwrap();
    assert_eq!(payload["data"]["pageId"], page_id);
    assert_eq!(payload["data"]["siteId"], site_id);
    assert_eq!(payload["data"]["slug"], "hello");
}

#[tokio::test]
async fn undo_and_restore_emit_content_updated() {
    let (port, _rec) = spawn_receiver().await;
    let env = env(true).await;
    let ed = env.authed(Role::Owner).await;
    let (site_id, page_id, heading_id) = seed_page(&env.pool).await;
    let created = ed
        .post(
            "/api/editor/webhooks",
            json!({
                "url": format!("http://127.0.0.1:{port}/content"),
                "events": ["content.updated"],
            }),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{:?}", created.body);
    let hook_id = created.body["id"].as_str().unwrap().to_owned();

    let versions = format!("/api/editor/sites/{site_id}/pages/{page_id}/versions");
    let changes = format!("/api/editor/sites/{site_id}/pages/{page_id}/changes");
    let saved = ed.post(&versions, json!({ "name": "v1" })).await;
    assert_eq!(saved.status, StatusCode::CREATED, "{:?}", saved.body);
    let vid = saved.body["id"].as_str().unwrap().to_owned();
    let restored = ed
        .post(&format!("{versions}/{vid}/restore"), json!({}))
        .await;
    assert_eq!(restored.status, StatusCode::OK, "{:?}", restored.body);
    let after_restore = wait_deliveries(&ed, &hook_id, 1).await;
    assert_eq!(after_restore[0]["event"], "content.updated");
    assert_eq!(after_restore[0]["status"], "success");

    let rec = ed
        .post(
            &changes,
            json!({ "patch": [{ "op": "set", "id": heading_id, "prop": "text", "value": "Hi" }] }),
        )
        .await;
    assert_eq!(rec.status, StatusCode::CREATED, "{:?}", rec.body);
    let cid = rec.body["id"].as_str().unwrap().to_owned();
    let kept = ed.post(&format!("{changes}/{cid}/keep"), json!({})).await;
    assert_eq!(kept.status, StatusCode::OK, "{:?}", kept.body);
    let undone = ed.post(&format!("{changes}/{cid}/undo"), json!({})).await;
    assert_eq!(undone.status, StatusCode::OK, "{:?}", undone.body);
    let logs = wait_deliveries(&ed, &hook_id, 3).await;
    let events: Vec<_> = logs
        .iter()
        .map(|row| row["event"].as_str().unwrap_or_default())
        .collect();
    assert!(
        events.iter().filter(|e| **e == "content.updated").count() >= 3,
        "{logs:?}"
    );
}

mod queue {
    use super::*;
    use crate::ai::egress::Feature;
    use crate::ai::names::waits;
    use crate::testkit::{App, Person};
    use std::sync::{Arc, Mutex};

    /// A receiver that answers with `statuses` in turn, then with 200.
    async fn receiver(statuses: Vec<u16>) -> (String, Arc<Mutex<Vec<Captured>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/hook", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let (log, mut statuses) = (seen.clone(), statuses.into_iter());
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut buffer = Vec::new();
                let request = loop {
                    let mut part = [0u8; 2048];
                    let read = socket.read(&mut part).await.unwrap_or(0);
                    buffer.extend_from_slice(&part[..read]);
                    if let Some(request) = parse_http(&buffer) {
                        break Some(request);
                    }
                    if read == 0 {
                        break None;
                    }
                };
                log.lock().unwrap().extend(request);
                let status = statuses.next().unwrap_or(200);
                let reply = format!(
                    "HTTP/1.1 {status} X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                let _ = socket.write_all(reply.as_bytes()).await;
            }
        });
        (url, seen)
    }

    async fn app() -> (App, Person) {
        let app = App::with(|config| config.webhook_test_allow_loopback = true).await;
        let owner = app.person("olive", "owner").await;
        (app, owner)
    }

    async fn hook(owner: &Person, url: &str, events: &[&str]) -> (String, String) {
        let made = owner
            .post("/webhooks", json!({"url": url, "events": events}))
            .await
            .expect(201)
            .json();
        let text = |key: &str| made[key].as_str().unwrap().to_owned();
        (text("id"), text("secret"))
    }

    fn published(page: &str) -> Event {
        Event::PagePublished {
            page_id: page.into(),
            site_id: crate::testkit::SITE.into(),
            slug: page.into(),
            title: page.into(),
        }
    }

    async fn queue(app: &App, event: Event) {
        let mut tx = gesso_db::begin_immediate(&app.pool).await.unwrap();
        queue_in(&mut tx, &event).await.unwrap();
        tx.commit().await.unwrap();
    }

    /// The log once `done` accepts its newest entry.
    async fn log(owner: &Person, hook: &str, done: impl Fn(&Value) -> bool) -> Vec<Value> {
        for _ in 0..100 {
            let got = owner
                .get(&format!("/webhooks/{hook}/deliveries"))
                .await
                .expect(200)
                .json();
            let rows = got["deliveries"].as_array().unwrap().clone();
            if rows.first().is_some_and(&done) {
                return rows;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("the delivery did not reach the expected state");
    }

    #[tokio::test]
    async fn an_event_stored_before_a_restart_is_still_delivered() {
        let (app, owner) = app().await;
        let (url, seen) = receiver(vec![]).await;
        let (id, _) = hook(&owner, &url, &["page.published"]).await;
        // Stored as if the process died right after the commit.
        sqlx::query("UPDATE webhooks SET enabled = 0")
            .execute(&app.pool)
            .await
            .unwrap();
        let mut conn = app.pool.acquire().await.unwrap();
        gesso_db::webhooks::enqueue(
            &mut conn,
            gesso_db::webhooks::NewDelivery {
                id: "d",
                webhook_id: &id,
                event: "page.published",
                payload: r#"{"id":"d"}"#,
                due: 1,
                redelivery_of: None,
                held_for: None,
            },
        )
        .await
        .unwrap();
        drop(conn);
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(seen.lock().unwrap().is_empty(), "a paused hook sent");

        let _restarted = app.restart();
        sqlx::query("UPDATE webhooks SET enabled = 1")
            .execute(&app.pool)
            .await
            .unwrap();
        let rows = log(&owner, &id, |row| row["status"] == "success").await;
        assert_eq!(rows.len(), 1);
        assert_eq!(seen.lock().unwrap().len(), 1, "sent once, not per server");
    }

    #[tokio::test]
    async fn a_failing_receiver_is_retried_later_and_can_be_redelivered() {
        let (app, owner) = app().await;
        let (url, seen) = receiver(vec![503, 410]).await;
        let (id, secret) = hook(&owner, &url, &["page.published"]).await;
        queue(&app, published("home")).await;
        wake(&app.state);
        let rows = log(&owner, &id, |row| {
            row["attempts"] == 1 && row["responseCode"] == 503
        })
        .await;
        assert_eq!(rows[0]["status"], "pending");
        assert_eq!(rows[0]["canRedeliver"], false);
        let next = rows[0]["nextAttemptAt"].as_i64().unwrap() - gesso_db::now_ms();
        assert!((1..=10_000).contains(&next), "{next}");
        let delivery = rows[0]["id"].as_str().unwrap().to_owned();
        let path = format!("/webhooks/{id}/deliveries/{delivery}");
        owner
            .post(&format!("{path}/redeliver"), json!({}))
            .await
            .expect(409);

        sqlx::query("UPDATE webhook_deliveries SET next_attempt_at = 1")
            .execute(&app.pool)
            .await
            .unwrap();
        wake(&app.state);
        // 410 means the receiver wants no more of these.
        let rows = log(&owner, &id, |row| row["status"] == "failed").await;
        assert_eq!(
            (&rows[0]["attempts"], &rows[0]["responseCode"]),
            (&json!(2), &json!(410))
        );

        let again = owner
            .post(&format!("{path}/redeliver"), json!({}))
            .await
            .expect(202)
            .json();
        assert_eq!(again["redeliveryOf"], delivery.as_str());
        log(&owner, &id, |row| row["status"] == "success").await;
        let detail = owner.get(&path).await.expect(200).json();
        assert_eq!(detail["payload"]["data"]["pageId"], "home");
        assert_eq!(app.events("webhook.redeliver").await.len(), 1);

        let editor = app.person("eddie", "editor").await;
        editor.get(&path).await.expect(403);
        editor
            .post(&format!("{path}/redeliver"), json!({}))
            .await
            .expect(403);

        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 3);
        assert!(seen.iter().all(|request| request.body == seen[0].body));
        let body: Value = serde_json::from_slice(&seen[0].body).unwrap();
        assert_eq!(body["id"], delivery.as_str());
        for request in seen.iter() {
            let at: i64 = header(request, "X-Gesso-Timestamp")
                .unwrap()
                .parse()
                .unwrap();
            assert_eq!(
                header(request, "X-Gesso-Signature").unwrap(),
                crypto::timestamped_signature(&secret, at, &request.body)
            );
        }
    }

    #[tokio::test]
    async fn a_dead_receiver_does_not_hold_up_another() {
        let (app, owner) = app().await;
        // Accepts connections and never answers.
        let silent = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let dead = format!("http://{}/", silent.local_addr().unwrap());
        hook(&owner, &dead, &["page.published"]).await;
        let (url, seen) = receiver(vec![]).await;
        let (alive, _) = hook(&owner, &url, &["page.published"]).await;
        for page in ["one", "two", "three"] {
            queue(&app, published(page)).await;
        }
        wake(&app.state);
        for _ in 0..100 {
            if seen.lock().unwrap().len() == 3 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let pages: Vec<Value> = seen
            .lock()
            .unwrap()
            .iter()
            .map(|request| serde_json::from_slice::<Value>(&request.body).unwrap())
            .map(|body| body["data"]["slug"].clone())
            .collect();
        assert_eq!(pages, ["one", "two", "three"], "in the order they happened");
        log(&owner, &alive, |row| row["status"] == "success").await;
    }

    #[tokio::test]
    async fn names_that_hang_do_not_hold_up_a_healthy_webhook() {
        let (app, owner) = app().await;
        for n in 0..6 {
            let url = format!("http://long{n}.hooks.waits.test/");
            hook(&owner, &url, &["page.published"]).await;
        }
        let (url, seen) = receiver(vec![]).await;
        let url = url.replace("127.0.0.1", "here.hooks.waits.test");
        let (alive, _) = hook(&owner, &url, &["page.published"]).await;
        queue(&app, published("home")).await;
        wake(&app.state);
        let began = std::time::Instant::now();
        let rows = log(&owner, &alive, |row| row["status"] == "success").await;
        assert_eq!(rows[0]["attempts"], 1);
        let tested = owner
            .post(&format!("/webhooks/{alive}/test"), json!({}))
            .await
            .expect(200)
            .json();
        assert_eq!(tested["status"], "success", "{tested}");
        assert!(
            began.elapsed() < Duration::from_secs(3),
            "{:?}",
            began.elapsed()
        );
        assert_eq!(seen.lock().unwrap().len(), 2);

        // Without a free place it is put back, and that was no attempt.
        waits::fill(Feature::Webhooks, None, "full", 8).await;
        queue(&app, published("next")).await;
        wake(&app.state);
        let rows = log(&owner, &alive, |row| {
            let due = row["nextAttemptAt"].as_i64().unwrap_or_default();
            row["attempts"] == 0 && due > row["createdAt"].as_i64().unwrap() + 1_000
        })
        .await;
        assert_eq!(
            (&rows[0]["status"], &rows[0]["error"]),
            (&json!("pending"), &Value::Null)
        );
        // A test by hand says so, and is not listed as failed.
        waits::fill(Feature::Webhooks, Some("somebody"), "hand", 1).await;
        let told = owner
            .post(&format!("/webhooks/{alive}/test"), json!({}))
            .await
            .expect(503)
            .json();
        assert_eq!(told["message"], crate::ai::names::BUSY);
        assert_eq!(log(&owner, &alive, |_| true).await.len(), rows.len());
        tokio::time::sleep(Duration::from_secs(4)).await;
        let rows = log(&owner, &alive, |row| row["status"] == "success").await;
        assert_eq!(rows[0]["attempts"], 1);
        assert_eq!(seen.lock().unwrap().len(), 3);
    }

    #[tokio::test]
    async fn a_visitors_response_reaches_the_receiver_with_its_labels() {
        let (app, owner) = app().await;
        let (url, seen) = receiver(vec![]).await;
        let (id, _) = hook(&owner, &url, &["form.submitted"]).await;
        let form = owner
            .post(
                "/sites/s/forms",
                json!({"title": "Contact",
                       "fields": [{"label": "Email", "kind": "text", "required": true}]}),
            )
            .await
            .expect(201)
            .json();
        let form = form["id"].as_str().unwrap();
        let status = app
            .submit(&format!("/forms/{form}"), "field0=a%40b.test")
            .await;
        assert!(status.is_success() || status.is_redirection(), "{status}");
        log(&owner, &id, |row| row["status"] == "success").await;
        let body: Value = serde_json::from_slice(&seen.lock().unwrap()[0].body).unwrap();
        assert_eq!(body["event"], "form.submitted");
        assert_eq!(
            body["data"]["fields"],
            json!([{"label": "Email", "value": "a@b.test"}])
        );
        assert!(body["data"]["submissionId"].is_i64());
    }

    #[tokio::test]
    async fn an_item_that_is_gone_keeps_its_title_in_the_message() {
        let (app, owner) = app().await;
        let wish = json!({ "url": "http://127.0.0.1:9/", "format": "slack",
            "events": ["item.trashed", "item.deleted"] });
        owner.post("/webhooks", wish).await.expect(201);
        let posts = owner.post("/sites/s/collections", json!({ "name": "Posts" }));
        let posts = posts.await.expect(201).json();
        let path = format!("/collections/{}/items", posts["id"].as_str().unwrap());
        let post = json!({ "data": { "title": "Dog days" } });
        let post = owner.post(&path, post).await.expect(201).json();
        let path = format!("/items/{}", post["id"].as_str().unwrap());
        owner.delete(&path).await.expect(204);
        owner.delete(&format!("{path}/permanent")).await.expect(204);
        let sent: Vec<String> = sqlx::query_scalar(
            "SELECT payload ->> 'text' FROM webhook_deliveries ORDER BY created_at, rowid",
        )
        .fetch_all(&app.pool)
        .await
        .unwrap();
        assert_eq!(
            sent,
            [
                "“Dog days” was moved to the trash.",
                "“Dog days” was deleted."
            ]
        );
    }

    #[tokio::test]
    async fn a_chat_room_gets_a_message_instead_of_the_event() {
        let (app, owner) = app().await;
        let (url, seen) = receiver(vec![]).await;
        let page = app.page("about").await;
        let wish = json!({ "url": url, "events": ["page.published"], "format": "slack" });
        let made = owner.post("/webhooks", wish).await.expect(201).json();
        assert_eq!(made["format"], "slack");
        let id = made["id"].as_str().unwrap();
        let path = format!("/webhooks/{id}");
        owner
            .post(&format!("{path}/test"), json!({}))
            .await
            .expect(200);
        let publish = format!("/pages/{page}/publish");
        owner.post(&publish, json!({})).await.expect(200);
        log(&owner, id, |row| {
            row["event"] == "page.published" && row["status"] == "success"
        })
        .await;
        let sent =
            |n: usize| -> Value { serde_json::from_slice(&seen.lock().unwrap()[n].body).unwrap() };
        assert_eq!(sent(0), json!({ "text": "Gesso can write here." }));
        assert_eq!(
            sent(1)["text"],
            "“about” is live.\nhttps://studio.test/about/"
        );

        // From now on, and only for what happens from now on.
        let discord = json!({ "format": "discord" });
        let made = owner.patch(&path, discord).await.expect(200).json();
        assert_eq!(made["format"], "discord");
        owner.post(&publish, json!({})).await.expect(200);
        // What was online before can be put back for a while, so nobody hears yet.
        let waits = log(&owner, id, |row| row["event"] == "page.published").await;
        assert_eq!(waits[0]["status"], "pending");
        let mut turn = gesso_db::turn(&app.pool).await.unwrap();
        sqlx::query("UPDATE webhook_deliveries SET next_attempt_at = 1 WHERE status = 'pending'")
            .execute(&mut *turn)
            .await
            .unwrap();
        drop(turn);
        let done = |row: &Value| row["status"] == "success";
        for _ in 0..100 {
            if seen.lock().unwrap().len() > 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        log(&owner, id, done).await;
        assert_eq!(sent(2)["allowed_mentions"], json!({ "parse": [] }));
        assert!(sent(2)["content"].as_str().unwrap().contains("is live."));
        let bad = json!({ "url": url, "events": ["page.published"], "format": "teams" });
        owner.post("/webhooks", bad).await.expect(422);
        let changes = app.audit("webhook.update").await;
        assert!(changes[0].2.as_ref().unwrap().contains("discord"));
    }

    #[test]
    fn older_subscriptions_still_hear_about_items() {
        let event = Event::ItemChanged {
            action: ItemAction::Deleted,
            id: "i".into(),
            collection_id: "c".into(),
            site_id: "s".into(),
            slug: "post".into(),
            title: "Post".into(),
            status: "published".into(),
            changed: vec![],
        };
        let name = |events: &[&str]| {
            let events: Vec<String> = events.iter().map(|e| (*e).to_owned()).collect();
            event.name_for(&events)
        };
        assert_eq!(name(&["item.deleted"]), Some("item.deleted"));
        assert_eq!(name(&["content.updated"]), Some("content.updated"));
        assert_eq!(
            name(&["content.updated", "item.deleted"]),
            Some("item.deleted")
        );
        assert_eq!(name(&["item.created"]), None);
        assert_eq!(event.data()["action"], "deleted");
    }

    #[tokio::test]
    async fn the_address_is_stored_encrypted_and_shown_without_its_secret() {
        let (app, owner) = app().await;
        let (url, seen) = receiver(vec![]).await;
        let (long, other) = ("/T0/B0/aVeryLongToken9x7K", "/T0/B0/anotherToken22Zz");
        let url = |path: &str| url.replace("/hook", path);
        let (id, _) = hook(&owner, &url(long), &["page.published"]).await;
        let path = format!("/webhooks/{id}");
        let shown = owner.get(&path).await.json()["url"].clone();
        assert_eq!(shown, url("/\u{2026}9x7K"));
        let one_row = || async {
            sqlx::query_scalar::<_, String>(
                "SELECT url || ' ' || address || ' ' ||
                    (SELECT group_concat(COALESCE(label, ''), ' ') FROM audit_log) FROM webhooks",
            )
            .fetch_one(&app.pool)
            .await
            .unwrap()
        };
        assert!(!one_row().await.contains("VeryLong"));

        // An owner who edits the events sends the address back as shown.
        let same = json!({ "url": shown, "events": ["page.published", "page.trashed"] });
        owner.patch(&path, same).await.expect(200);
        queue(&app, published("a")).await;
        log(&owner, &id, |row| row["status"] == "success").await;
        let edited = json!({ "url": url("/\u{2026}9x7L") });
        owner.patch(&path, edited).await.expect(422);
        let changed = owner.patch(&path, json!({ "url": url(other) })).await;
        assert_eq!(changed.json()["url"], url("/\u{2026}22Zz"));
        assert!(!one_row().await.contains("anotherT"));
        queue(&app, published("b")).await;
        log(&owner, &id, |row| {
            row["status"] == "success" && seen.lock().unwrap().len() == 2
        })
        .await;
        let paths: Vec<_> = seen
            .lock()
            .unwrap()
            .iter()
            .map(|r| r.path.clone())
            .collect();
        assert_eq!(paths, [long, other]);
    }
}
