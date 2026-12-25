use crate::config::test_config;
use crate::http::app;
use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use gesso_core::changes::{ChangeSource, Op};
use gesso_core::content::{new_id, Node, Page, Site};
use gesso_core::roles::Role;
use gesso_db::changes::{record, NewChange, MAX_PROPOSED_PER_PAGE};
use gesso_db::users::role_str;
use gesso_db::{pages, sites};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tower::ServiceExt;

pub(super) const KEY: &str = "gesso-test-key-1234";

pub(super) struct Env {
    app: axum::Router,
    pub(super) pool: SqlitePool,
    pub(super) site_id: String,
    pub(super) page_id: String,
    pub(super) leaving: std::sync::Arc<crate::host::leave::Leaving>,
    csrf: String,
    csrf_cookie: String,
    /// Holds the files of the library as long as the test runs.
    _dir: tempfile::TempDir,
}

pub(super) struct Reply {
    pub(super) status: StatusCode,
    pub(super) body: Value,
    /// Everything that came, line by line.
    pub(super) text: String,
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

pub(super) async fn env_with(base: Option<String>) -> Env {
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
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = test_config();
    cfg.data_dir = dir.path().to_path_buf();
    cfg.ai_test_base_url = base;
    let state = crate::http::AppState::new(&cfg, pool.clone());
    let leaving = state.leaving.clone();
    let app = crate::http::app_for_test(state);
    let (csrf, csrf_cookie) = csrf_from(&app).await;
    Env {
        _dir: dir,
        app,
        leaving,
        pool,
        site_id: site.id,
        page_id: page.id,
        csrf,
        csrf_cookie,
    }
}

impl Env {
    pub(super) async fn authed(&self, role: Role) -> Client {
        let user = insert_user(&self.pool, role).await;
        let session = session_cookie(&self.pool, &user).await;
        Client {
            app: self.app.clone(),
            cookie: format!("{}; {session}", self.csrf_cookie),
            csrf: self.csrf.clone(),
            user_id: user,
        }
    }

    /// The same person at a server with another provider.
    pub(super) async fn with_provider(&self, client: &Client, base: String) -> Client {
        let mut cfg = test_config();
        cfg.ai_test_base_url = Some(base);
        let app = app(&cfg, self.pool.clone());
        let (csrf, csrf_cookie) = csrf_from(&app).await;
        let session = session_cookie(&self.pool, &client.user_id).await;
        Client {
            app,
            cookie: format!("{csrf_cookie}; {session}"),
            csrf,
            user_id: client.user_id.clone(),
        }
    }

    fn prompts(&self) -> String {
        format!(
            "/api/editor/sites/{}/pages/{}/ai/prompts",
            self.site_id, self.page_id
        )
    }

    pub(super) fn ask(&self) -> String {
        format!("/api/editor/sites/{}/ai/ask", self.site_id)
    }

    /// What the panel asks about the page.
    pub(super) fn edit(&self, prompt: &str) -> Value {
        json!({ "do": "edit", "page": self.page_id, "prompt": prompt })
    }

    fn changes(&self) -> String {
        format!(
            "/api/editor/sites/{}/pages/{}/changes",
            self.site_id, self.page_id
        )
    }
}

pub(super) struct Client {
    app: axum::Router,
    cookie: String,
    csrf: String,
    pub(super) user_id: String,
}

impl Client {
    async fn call(&self, method: Method, uri: &str, body: Option<Value>) -> Reply {
        self.call_csrf(method, uri, body, true).await
    }

    async fn call_csrf(&self, method: Method, uri: &str, body: Option<Value>, csrf: bool) -> Reply {
        let res = self.send(method, uri, body, csrf).await;
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), 1 << 20)
            .await
            .unwrap();
        // An answer that comes in lines ends with what came of it.
        let last = bytes.trim_ascii_end().split(|b| *b == b'\n').next_back();
        let body = last.and_then(|line| serde_json::from_slice(line).ok());
        let body = body.unwrap_or(Value::Null);
        let text = String::from_utf8_lossy(&bytes).into_owned();
        Reply { status, body, text }
    }

    /// The answer as soon as its head is there.
    pub(super) async fn send(
        &self,
        method: Method,
        uri: &str,
        body: Option<Value>,
        csrf: bool,
    ) -> axum::response::Response {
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
        self.app
            .clone()
            .oneshot(req.body(body).unwrap())
            .await
            .unwrap()
    }

    /// Put a picture into the library. Its id.
    pub(super) async fn upload(&self, png: &[u8]) -> String {
        let mut body =
            b"--x\r\ncontent-disposition: form-data; name=\"file\"; filename=\"a.png\"\r\n\
            content-type: image/png\r\n\r\n"
                .to_vec();
        body.extend_from_slice(png);
        body.extend_from_slice(b"\r\n--x--\r\n");
        let req = Request::post("/api/editor/media")
            .header(header::HOST, "localhost:4848")
            .header(header::ORIGIN, "http://localhost:4848")
            .header(header::COOKIE, &self.cookie)
            .header("x-csrf-token", &self.csrf)
            .header(header::CONTENT_TYPE, "multipart/form-data; boundary=x")
            .body(Body::from(body));
        let res = self.app.clone().oneshot(req.unwrap()).await.unwrap();
        assert!(res.status().is_success(), "{}", res.status());
        let bytes = axum::body::to_bytes(res.into_body(), 1 << 20).await;
        let row: Value = serde_json::from_slice(&bytes.unwrap()).unwrap();
        row["id"].as_str().unwrap().to_owned()
    }

    pub(super) async fn get(&self, uri: &str) -> Reply {
        self.call(Method::GET, uri, None).await
    }

    pub(super) async fn put(&self, uri: &str, body: Value) -> Reply {
        self.call(Method::PUT, uri, Some(body)).await
    }

    pub(super) async fn post(&self, uri: &str, body: Value) -> Reply {
        self.call(Method::POST, uri, Some(body)).await
    }

    pub(super) async fn delete(&self, uri: &str) -> Reply {
        self.call(Method::DELETE, uri, None).await
    }
}

pub(super) fn no_key(body: &Value) {
    let text = body.to_string();
    assert!(!text.contains(KEY), "{text}");
    assert!(!text.contains("ciphertext"));
    assert!(!text.contains("nonce"));
}

async fn serve_json(listener: TcpListener, body: String, times: usize) {
    for _ in 0..times {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut buf = vec![0u8; 8192];
        let mut got = Vec::new();
        loop {
            let n = match tokio::time::timeout(Duration::from_secs(2), sock.read(&mut buf)).await {
                Ok(Ok(0)) | Err(_) => break,
                Ok(Ok(n)) => n,
                Ok(Err(_)) => break,
            };
            got.extend_from_slice(&buf[..n]);
            if let Some(header_end) = got.windows(4).position(|w| w == b"\r\n\r\n") {
                let head = String::from_utf8_lossy(&got[..header_end]);
                let len = head
                    .lines()
                    .find_map(|l| l.strip_prefix("Content-Length:"))
                    .and_then(|n| n.trim().parse::<usize>().ok());
                if len.is_some_and(|len| got.len() >= header_end + 4 + len) {
                    break;
                }
            }
            if got.len() > 256 * 1024 {
                break;
            }
        }
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = sock.write_all(resp.as_bytes()).await;
    }
}

pub(super) fn model_body(content: &str) -> String {
    serde_json::json!({ "choices": [{ "message": { "content": content } }] }).to_string()
}

pub(super) async fn mock(content: &str, times: usize) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let body = model_body(content);
    tokio::spawn(serve_json(listener, body, times));
    format!("http://127.0.0.1:{port}")
}

/// What a model answers to put `text` into a block of the home page.
pub(super) fn edit(id: &str, text: &str) -> String {
    let edit = json!({ "at": format!("/#{id}"), "do": "set", "value": text });
    json!({ "note": "As asked.", "edits": [edit] }).to_string()
}

pub(super) async fn heading_text(pool: &SqlitePool, page_id: &str) -> String {
    pages::get(pool, page_id)
        .await
        .unwrap()
        .unwrap()
        .tree
        .children
        .first()
        .and_then(|node| node.text.clone())
        .unwrap()
}

#[tokio::test]
async fn anonymous_key_is_401() {
    let env = env_with(None).await;
    let res = env
        .app
        .clone()
        .oneshot(
            Request::get("/api/editor/ai/key")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn viewer_cannot_save_a_key_or_prompt() {
    let env = env_with(None).await;
    let viewer = env.authed(Role::Viewer).await;
    let saved = viewer
        .put(
            "/api/editor/ai/key",
            json!({"provider": "openai", "key": KEY}),
        )
        .await;
    assert_eq!(saved.status, StatusCode::FORBIDDEN);
    let prompted = viewer
        .post(&env.ask(), env.edit("Change the heading."))
        .await;
    assert_eq!(prompted.status, StatusCode::FORBIDDEN);
    let listed = viewer.get(&env.prompts()).await;
    assert_eq!(listed.status, StatusCode::OK);
    assert_eq!(listed.body["prompts"], json!([]));
}

#[tokio::test]
async fn key_round_trip_never_returns_the_secret() {
    let env = env_with(None).await;
    let editor = env.authed(Role::Editor).await;
    let missing = editor
        .call(
            Method::PUT,
            "/api/editor/ai/key",
            Some(json!({"provider": "openai", "key": KEY})),
        )
        .await;
    // CSRF is included by call(). Confirm the happy path below.
    assert_eq!(missing.status, StatusCode::OK, "{}", missing.body);
    no_key(&missing.body);
    assert_eq!(missing.body["configured"], true);
    assert_eq!(missing.body["provider"], "openai");
    assert_eq!(missing.body["model"], "gpt-6.1-terra");
    assert_eq!(missing.body["has_key"], true);
    assert_eq!(missing.body["hint"], "1234");

    let got = editor.get("/api/editor/ai/key").await;
    assert_eq!(got.status, StatusCode::OK);
    no_key(&got.body);
    assert_eq!(got.body["hint"], "1234");
    assert_eq!(got.body["model"], "gpt-6.1-terra");
    assert!(got.body["providers"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["id"] == "custom"));

    let stored = gesso_db::ai::get_credential(&env.pool, &editor.user_id)
        .await
        .unwrap()
        .unwrap();
    let ciphertext = stored.ciphertext.as_ref().unwrap();
    assert!(!String::from_utf8_lossy(ciphertext).contains(KEY));
    assert_ne!(ciphertext.as_slice(), KEY.as_bytes());
    assert_eq!(stored.model, "gpt-6.1-terra");

    let no_csrf = editor
        .call_csrf(
            Method::PUT,
            "/api/editor/ai/key",
            Some(json!({"provider": "openai", "key": KEY})),
            false,
        )
        .await;
    assert_eq!(no_csrf.status, StatusCode::FORBIDDEN);

    let removed = editor.delete("/api/editor/ai/key").await;
    assert_eq!(removed.body["configured"], false);
    assert!(removed.body.get("hint").is_none());
    no_key(&removed.body);

    let audits = gesso_db::audit::recent(&env.pool, 20).await.unwrap();
    let dump = format!("{audits:?}");
    assert!(!dump.contains(KEY));
    assert!(audits
        .iter()
        .any(|r| r.event == "ai_key_save" && r.detail.as_deref() == Some("openai")));
    assert!(audits.iter().any(|r| r.event == "ai_key_delete"));
}

#[tokio::test]
async fn proposal_stays_proposed_until_keep_or_undo() {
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
    let kept = edit(&heading_id, "Kept heading");
    let base = mock(&kept, 1).await;
    let mut cfg = test_config();
    cfg.ai_test_base_url = Some(base);
    let app = app(&cfg, pool.clone());
    let (csrf, csrf_cookie) = csrf_from(&app).await;
    let env = Env {
        leaving: std::sync::Arc::default(),
        _dir: tempfile::tempdir().unwrap(),
        app,
        pool: pool.clone(),
        site_id: site.id.clone(),
        page_id: page.id.clone(),
        csrf,
        csrf_cookie,
    };
    let editor = env.authed(Role::Editor).await;
    let saved = editor
        .put(
            "/api/editor/ai/key",
            json!({"provider": "openai", "key": KEY}),
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);

    let proposed = editor
        .post(&env.ask(), {
            let mut asked = env.edit("Rename the heading.");
            asked["selection"] = json!(heading_id);
            asked
        })
        .await;
    assert_eq!(proposed.status, StatusCode::OK, "{}", proposed.body);
    no_key(&proposed.body);
    let proposed = proposed.body["done"].clone();
    assert_eq!(proposed["change"]["source"], "ai");
    assert_eq!(proposed["change"]["status"], "proposed");
    assert_eq!(proposed["change"]["patch"][0]["value"], "Kept heading");
    assert_eq!(heading_text(&pool, &page.id).await, "Hello");

    let history = editor.get(&env.prompts()).await;
    assert_eq!(history.body["prompts"][0]["body"], "Rename the heading.");
    no_key(&history.body);
    let other = env.authed(Role::Editor).await;
    let hidden = other.get(&env.prompts()).await;
    assert_eq!(hidden.body["prompts"], json!([]));

    let change_id = proposed["change"]["id"].as_str().unwrap().to_owned();
    let keep = editor
        .post(&format!("{}/{change_id}/keep", env.changes()), json!({}))
        .await;
    assert_eq!(keep.status, StatusCode::OK, "{}", keep.body);
    assert_eq!(keep.body["status"], "kept");
    assert_eq!(heading_text(&pool, &page.id).await, "Kept heading");

    let discarded = edit(&heading_id, "Discarded heading");
    let base = mock(&discarded, 1).await;
    let mut cfg = test_config();
    cfg.ai_test_base_url = Some(base);
    let router = crate::http::app(&cfg, pool.clone());
    let (csrf, csrf_cookie) = csrf_from(&router).await;
    let editor = Client {
        app: router,
        cookie: format!(
            "{}; {}",
            csrf_cookie,
            session_cookie(&pool, &editor.user_id).await
        ),
        csrf,
        user_id: editor.user_id.clone(),
    };
    let again = editor
        .post(&env.ask(), env.edit("Try another heading."))
        .await;
    assert_eq!(again.status, StatusCode::OK, "{}", again.body);
    assert_eq!(heading_text(&pool, &page.id).await, "Kept heading");
    let undo_id = again.body["done"]["change"]["id"].as_str().unwrap();
    let undone = editor
        .post(&format!("{}/{undo_id}/undo", env.changes()), json!({}))
        .await;
    assert_eq!(undone.status, StatusCode::OK, "{}", undone.body);
    assert_eq!(undone.body["status"], "undone");
    assert_eq!(heading_text(&pool, &page.id).await, "Kept heading");

    // Both are changes like those of a connected app, and closed by now.
    let sets: Vec<(String, String, Option<String>)> =
        sqlx::query_as("SELECT note, state, connection_id FROM change_sets ORDER BY rowid")
            .fetch_all(&pool)
            .await
            .unwrap();
    let set = |state: &str| ("As asked.".to_owned(), state.to_owned(), None);
    assert_eq!(sets, [set("kept"), set("discarded")]);

    let audits = gesso_db::audit::recent(&pool, 40).await.unwrap();
    let dump = format!("{audits:?}");
    assert!(!dump.contains(KEY));
    assert!(audits.iter().any(|r| r.event == "ai_prompt"));
    assert!(audits.iter().any(|r| r.event == "change_keep"));
    assert!(audits.iter().any(|r| r.event == "change_undo"));
}

#[tokio::test]
async fn invalid_model_output_writes_nothing() {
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
    let script = edit(&heading_id, "[x](javascript:alert(1))");
    // Asked a second time, with what was wrong.
    let base = mock(&script, 2).await;
    let mut cfg = test_config();
    cfg.ai_test_base_url = Some(base);
    let app = app(&cfg, pool.clone());
    let (csrf, csrf_cookie) = csrf_from(&app).await;
    let user = insert_user(&pool, Role::Owner).await;
    let client = Client {
        app,
        cookie: format!("{csrf_cookie}; {}", session_cookie(&pool, &user).await),
        csrf,
        user_id: user,
    };
    let uri = format!("/api/editor/sites/{}/ai/ask", site.id);
    assert_eq!(
        client
            .put(
                "/api/editor/ai/key",
                json!({"provider": "openai", "key": KEY})
            )
            .await
            .status,
        StatusCode::OK
    );
    let bad = client
        .post(
            &uri,
            json!({"do": "edit", "page": page.id, "prompt": "Add a link."}),
        )
        .await;
    assert_eq!(bad.body["error"]["code"], "unfit", "{}", bad.body);
    // A person reads one sentence. What was wrong stands beside it.
    let error = &bad.body["error"];
    let message = "The answer of the AI does not fit. Nothing was changed.";
    assert_eq!(error["message"], message);
    let detail = error["detail"].as_str().unwrap();
    assert!(
        detail.starts_with("Edit 1 of 1: ") && detail.contains("javascript:"),
        "{detail}"
    );
    no_key(&bad.body);
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM changes")
        .fetch_one(&pool)
        .await
        .unwrap();
    let prompts_n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ai_prompts")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(n, 0);
    assert_eq!(prompts_n, 0);
    assert_eq!(heading_text(&pool, &page.id).await, "Hello");

    let base = mock("not json", 2).await;
    let mut cfg = test_config();
    cfg.ai_test_base_url = Some(base);
    let router = crate::http::app(&cfg, pool.clone());
    let (csrf, csrf_cookie) = csrf_from(&router).await;
    let client = Client {
        app: router,
        cookie: format!(
            "{csrf_cookie}; {}",
            session_cookie(&pool, &client.user_id).await
        ),
        csrf,
        user_id: client.user_id,
    };
    let malformed = client
        .post(
            &uri,
            json!({"do": "edit", "page": page.id, "prompt": "Again."}),
        )
        .await;
    let detail = malformed.body["error"]["detail"].as_str().unwrap();
    assert!(detail.contains("something that is no edit."), "{detail}");
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM changes")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(n, 0);
}

#[tokio::test]
async fn prompt_rate_limit() {
    let heading_id = new_id();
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
    let real = edit(&heading_id, "Hi");
    let base = mock(&real, 20).await;
    let mut cfg = test_config();
    cfg.ai_test_base_url = Some(base);
    let app = app(&cfg, pool.clone());
    let (csrf, csrf_cookie) = csrf_from(&app).await;
    let user = insert_user(&pool, Role::Editor).await;
    let client = Client {
        app,
        cookie: format!("{csrf_cookie}; {}", session_cookie(&pool, &user).await),
        csrf,
        user_id: user,
    };
    client
        .put(
            "/api/editor/ai/key",
            json!({"provider": "openai", "key": KEY}),
        )
        .await;
    let uri = format!("/api/editor/sites/{}/ai/ask", site.id);
    let ask = |prompt: &str| json!({ "do": "edit", "page": page.id, "prompt": prompt });
    for i in 0..20 {
        let res = client.post(&uri, ask(&format!("Change {i}."))).await;
        assert!(res.body["done"]["change"].is_object(), "{i} {}", res.body);
    }
    let limited = client.post(&uri, ask("One more.")).await;
    assert_eq!(limited.status, StatusCode::TOO_MANY_REQUESTS);
}

async fn mock_status(status_line: &str, body: &str) -> (String, Arc<AtomicUsize>) {
    let hits = Arc::new(AtomicUsize::new(0));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let body = body.to_owned();
    let status_line = status_line.to_owned();
    let counter = Arc::clone(&hits);
    tokio::spawn(async move {
        let Ok((mut sock, _)) = listener.accept().await else {
            return;
        };
        counter.fetch_add(1, Ordering::SeqCst);
        let mut buf = vec![0u8; 8192];
        let mut got = Vec::new();
        loop {
            let n = match tokio::time::timeout(Duration::from_secs(2), sock.read(&mut buf)).await {
                Ok(Ok(0)) | Err(_) => break,
                Ok(Ok(n)) => n,
                Ok(Err(_)) => break,
            };
            got.extend_from_slice(&buf[..n]);
            if got.windows(4).any(|w| w == b"\r\n\r\n") {
                break;
            }
        }
        let resp = format!(
            "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = sock.write_all(resp.as_bytes()).await;
    });
    (format!("http://127.0.0.1:{port}"), hits)
}

async fn mock_recording(
    status_line: &str,
    body: &str,
) -> (String, Arc<AtomicUsize>, Arc<Mutex<String>>) {
    let hits = Arc::new(AtomicUsize::new(0));
    let captured = Arc::new(Mutex::new(String::new()));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let body = body.to_owned();
    let status_line = status_line.to_owned();
    let counter = Arc::clone(&hits);
    let request = Arc::clone(&captured);
    tokio::spawn(async move {
        let Ok((mut sock, _)) = listener.accept().await else {
            return;
        };
        counter.fetch_add(1, Ordering::SeqCst);
        let mut buf = vec![0u8; 8192];
        let mut got = Vec::new();
        loop {
            let n = match tokio::time::timeout(Duration::from_secs(2), sock.read(&mut buf)).await {
                Ok(Ok(0)) | Err(_) => break,
                Ok(Ok(n)) => n,
                Ok(Err(_)) => break,
            };
            got.extend_from_slice(&buf[..n]);
            if got.windows(4).any(|w| w == b"\r\n\r\n") {
                break;
            }
        }
        *request.lock().unwrap() = String::from_utf8_lossy(&got).into_owned();
        let resp = format!(
            "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = sock.write_all(resp.as_bytes()).await;
    });
    (format!("http://127.0.0.1:{port}"), hits, captured)
}

pub(super) async fn editor_with_key(base: String) -> (Env, Client) {
    let env = env_with(Some(base)).await;
    let client = env.authed(Role::Editor).await;
    let saved = client
        .put(
            "/api/editor/ai/key",
            json!({"provider": "openai", "key": KEY}),
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    (env, client)
}

#[tokio::test]
async fn proposed_cap_does_not_call_the_provider() {
    let (base, hits) = mock_status("200 OK", &model_body("[]")).await;
    let (env, client) = editor_with_key(base).await;
    let page = pages::get(&env.pool, &env.page_id).await.unwrap().unwrap();
    let heading = page.tree.children[0].id.clone();
    for i in 0..MAX_PROPOSED_PER_PAGE {
        record(
            &env.pool,
            gesso_db::sessions::Asked::Here,
            NewChange {
                site_id: &env.site_id,
                target: &gesso_core::content::Target::page(&env.page_id),
                source: ChangeSource::User,
                patch: vec![Op::Set {
                    id: heading.clone(),
                    prop: "text".into(),
                    value: json!(format!("p{i}")),
                }],
                created_by: None,
                ip: None,
                keep: false,
                built: &[],
                right: gesso_db::Right::Design,
            },
        )
        .await
        .unwrap();
    }
    let res = client
        .post(&env.ask(), env.edit("Change the heading."))
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.body);
    assert_eq!(
        res.body["message"],
        "Too many AI suggestions wait on this page. Keep or undo them before you ask again."
    );
    assert_eq!(hits.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn rotated_secret_asks_for_the_key_again() {
    let (base, hits) = mock_status("200 OK", &model_body("[]")).await;
    let (env, client) = editor_with_key(base.clone()).await;
    let mut cfg = test_config();
    cfg.secret = Some(crate::config::Secret::new("rotated-secret-01"));
    cfg.ai_test_base_url = Some(base);
    let rotated = Client {
        app: app(&cfg, env.pool.clone()),
        cookie: client.cookie.clone(),
        csrf: client.csrf.clone(),
        user_id: client.user_id.clone(),
    };
    let res = rotated
        .post(&env.ask(), env.edit("Change the heading."))
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.body);
    assert_eq!(res.body["message"], "Re-enter your API key.");
    assert_eq!(hits.load(Ordering::SeqCst), 0);
    no_key(&res.body);
}

#[tokio::test]
async fn a_key_that_does_not_work_and_a_limit_are_told_apart() {
    for (line, code, message) in [
        (
            "401 Unauthorized",
            "key",
            "The provider rejected your API key. Enter it again in the AI settings.",
        ),
        (
            "403 Forbidden",
            "key",
            "The provider rejected your API key. Enter it again in the AI settings.",
        ),
        (
            "429 Too Many Requests",
            "limit",
            "The provider takes no more questions for a moment. Wait a minute and try again.",
        ),
    ] {
        let (base, hits) = mock_status(line, "{}").await;
        let (env, client) = editor_with_key(base).await;
        let res = client
            .post(&env.ask(), env.edit("Change the heading."))
            .await;
        let error = &res.body["error"];
        assert_eq!(
            error,
            &json!({ "code": code, "message": message }),
            "{line}"
        );
        assert_eq!(hits.load(Ordering::SeqCst), 1, "{line}");
        no_key(&res.body);
    }
}

async fn slow_mock(body: String, delay: Duration) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut buf = vec![0u8; 8192];
        let mut got = Vec::new();
        loop {
            let n = match sock.read(&mut buf).await {
                Ok(0) => break,
                Ok(n) => n,
                Err(_) => break,
            };
            got.extend_from_slice(&buf[..n]);
            if got.windows(4).any(|w| w == b"\r\n\r\n") {
                break;
            }
        }
        tokio::time::sleep(delay).await;
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = sock.write_all(resp.as_bytes()).await;
    });
    format!("http://127.0.0.1:{port}")
}

#[tokio::test]
async fn slow_prompt_is_not_cut_off_at_thirty_seconds() {
    let heading_id = new_id();
    let content = edit(&heading_id, "Slow");
    let base = slow_mock(model_body(&content), Duration::from_secs(35)).await;
    let pool = crate::http::test_pool().await;
    let site = sites::create(
        &pool,
        Site {
            id: new_id(),
            name: "Acme".into(),
            domain: "slow.test".into(),
            settings: Map::new(),
            created_at: 0,
        },
    )
    .await
    .unwrap();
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
    let mut cfg = test_config();
    cfg.ai_test_base_url = Some(base);
    let router = app(&cfg, pool.clone());
    let (csrf, csrf_cookie) = csrf_from(&router).await;
    let user = insert_user(&pool, Role::Editor).await;
    let client = Client {
        app: router,
        cookie: format!("{csrf_cookie}; {}", session_cookie(&pool, &user).await),
        csrf,
        user_id: user,
    };
    assert_eq!(
        client
            .put(
                "/api/editor/ai/key",
                json!({"provider": "openai", "key": KEY})
            )
            .await
            .status,
        StatusCode::OK
    );
    let uri = format!("/api/editor/sites/{}/ai/ask", site.id);
    let ask = |prompt: &str| json!({ "do": "edit", "page": page.id, "prompt": prompt });
    let started = std::time::Instant::now();
    let res = client.post(&uri, ask("Change the heading.")).await;
    assert!(
        started.elapsed() >= Duration::from_secs(32),
        "prompt returned in {:?} — the 30s request limit still applies",
        started.elapsed()
    );
    assert!(res.body["done"]["change"].is_object(), "{}", res.body);
}

#[tokio::test]
async fn model_can_change_without_reentering_the_key() {
    let env = env_with(None).await;
    let editor = env.authed(Role::Editor).await;
    let saved = editor
        .put(
            "/api/editor/ai/key",
            json!({"provider": "openai", "key": KEY, "model": "gpt-6-luna"}),
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    assert_eq!(saved.body["model"], "gpt-6-luna");
    let updated = editor
        .put(
            "/api/editor/ai/key",
            json!({"provider": "openai", "model": "gpt-6.2-sol"}),
        )
        .await;
    assert_eq!(updated.status, StatusCode::OK, "{}", updated.body);
    assert_eq!(updated.body["model"], "gpt-6.2-sol");
    assert_eq!(updated.body["hint"], "1234");
    no_key(&updated.body);
    let stored = gesso_db::ai::get_credential(&env.pool, &editor.user_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.model, "gpt-6.2-sol");
    assert!(stored.ciphertext.is_some());
}

#[tokio::test]
async fn custom_loopback_is_blocked_until_allow_local_ai() {
    let (base, hits) = mock_status("200 OK", &model_body("ok")).await;
    let env = env_with(None).await;
    let editor = env.authed(Role::Owner).await;
    let saved = editor
        .put(
            "/api/editor/ai/key",
            json!({
                "provider": "custom",
                "model": "llama3.2",
                "base_url": base,
            }),
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    assert_eq!(saved.body["has_key"], false);
    assert_eq!(saved.body["hint"], "none");
    let tested = editor
        .post(
            "/api/editor/ai/key/test",
            json!({
                "provider": "custom",
                "model": "llama3.2",
                "base_url": base,
            }),
        )
        .await;
    assert_eq!(
        tested.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        tested.body
    );
    assert!(
        tested.body["message"]
            .as_str()
            .unwrap_or("")
            .contains("--allow-local-ai"),
        "{}",
        tested.body
    );
    assert_eq!(hits.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn custom_local_endpoint_can_be_tested_when_opted_in() {
    let (base, hits) = mock_status("200 OK", &model_body("ok")).await;
    let pool = crate::http::test_pool().await;
    let mut cfg = test_config();
    cfg.allow_local_ai = true;
    let app = app(&cfg, pool.clone());
    let (csrf, csrf_cookie) = csrf_from(&app).await;
    let env = Env {
        leaving: std::sync::Arc::default(),
        _dir: tempfile::tempdir().unwrap(),
        app,
        pool,
        site_id: String::new(),
        page_id: String::new(),
        csrf,
        csrf_cookie,
    };
    let owner = env.authed(Role::Owner).await;
    let tested = owner
        .post(
            "/api/editor/ai/key/test",
            json!({
                "provider": "custom",
                "model": "llama3.2",
                "base_url": base,
            }),
        )
        .await;
    assert_eq!(tested.status, StatusCode::OK, "{}", tested.body);
    assert_eq!(tested.body["ok"], true);
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    no_key(&tested.body);
}

#[tokio::test]
async fn names_that_hang_do_not_hold_up_other_people() {
    use std::time::{Duration, Instant};
    let env = env_with(None).await;
    let test = async |person: &Client, provider: &str, host: &str| {
        let mut body = json!({ "provider": provider, "model": "m", "key": KEY });
        if provider == "custom" {
            body["base_url"] = json!(format!("https://{host}.ai.waits.test"));
        }
        let reply = person.post("/api/editor/ai/key/test", body).await;
        reply.body["message"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    };
    let (ann, ben) = (
        env.authed(Role::Editor).await,
        env.authed(Role::Editor).await,
    );
    let cleo = env.authed(Role::Editor).await;
    let healthy = async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        let began = Instant::now();
        // No test looks up a real provider.
        let known = test(&cleo, "openai", "").await;
        assert!(known.contains("lookup failed"), "{known}");
        let own = test(&cleo, "custom", "here").await;
        assert!(own.contains("This address is blocked"), "{own}");
        assert!(began.elapsed() < Duration::from_secs(1));
    };
    let two = async |person: &Client, one: &str, more: &str| {
        let both = tokio::join!(test(person, "custom", one), test(person, "custom", more));
        let mut told = [both.0, both.1];
        told.sort_unstable();
        told
    };
    let (ann, ben, ()) = tokio::join!(
        two(&ann, "long1", "long2"),
        two(&ben, "long3", "long4"),
        healthy
    );
    // Only an address that was looked up is called slow.
    for told in [ann, ben] {
        assert!(told[0].contains("did not answer in time"), "{told:?}");
        assert!(told[1].contains("still looking up"), "{told:?}");
    }
}

#[tokio::test]
async fn blank_key_is_not_reused_when_custom_base_url_changes() {
    let (new_base, hits, request) = mock_recording("200 OK", &model_body("ok")).await;
    let pool = crate::http::test_pool().await;
    let mut cfg = test_config();
    cfg.allow_local_ai = true;
    let app = app(&cfg, pool.clone());
    let (csrf, csrf_cookie) = csrf_from(&app).await;
    let env = Env {
        leaving: std::sync::Arc::default(),
        _dir: tempfile::tempdir().unwrap(),
        app,
        pool,
        site_id: String::new(),
        page_id: String::new(),
        csrf,
        csrf_cookie,
    };
    let owner = env.authed(Role::Owner).await;
    let saved = owner
        .put(
            "/api/editor/ai/key",
            json!({
                "provider": "custom",
                "model": "llama3.2",
                "base_url": "http://127.0.0.1:9",
                "key": KEY,
            }),
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    assert_eq!(saved.body["has_key"], true);
    assert_eq!(saved.body["hint"], "1234");

    let tested = owner
        .post(
            "/api/editor/ai/key/test",
            json!({
                "provider": "custom",
                "model": "llama3.2",
                "base_url": new_base,
            }),
        )
        .await;
    assert_eq!(tested.status, StatusCode::OK, "{}", tested.body);
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    let sent = request.lock().unwrap().clone();
    assert!(
        !sent.contains(KEY),
        "saved key was sent to the new host: {sent}"
    );
    no_key(&tested.body);

    let updated = owner
        .put(
            "/api/editor/ai/key",
            json!({
                "provider": "custom",
                "model": "llama3.2",
                "base_url": new_base,
            }),
        )
        .await;
    assert_eq!(updated.status, StatusCode::OK, "{}", updated.body);
    assert_eq!(updated.body["has_key"], false);
    assert_eq!(updated.body["hint"], "none");
    no_key(&updated.body);
    let stored = gesso_db::ai::get_credential(&env.pool, &owner.user_id)
        .await
        .unwrap()
        .unwrap();
    assert!(stored.ciphertext.is_none());
    assert!(stored.nonce.is_none());
}

#[tokio::test]
async fn metadata_stays_blocked_with_allow_local_ai() {
    let pool = crate::http::test_pool().await;
    let mut cfg = test_config();
    cfg.allow_local_ai = true;
    let app = app(&cfg, pool.clone());
    let (csrf, csrf_cookie) = csrf_from(&app).await;
    let env = Env {
        leaving: std::sync::Arc::default(),
        _dir: tempfile::tempdir().unwrap(),
        app,
        pool,
        site_id: String::new(),
        page_id: String::new(),
        csrf,
        csrf_cookie,
    };
    let owner = env.authed(Role::Owner).await;
    let tested = owner
        .post(
            "/api/editor/ai/key/test",
            json!({
                "provider": "custom",
                "model": "llama3.2",
                "base_url": "http://169.254.169.254/latest",
            }),
        )
        .await;
    assert_eq!(
        tested.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        tested.body
    );
    assert_ne!(
        tested.body["message"].as_str().unwrap_or(""),
        "The provider rejected your API key."
    );
    let ipv6 = owner
        .post(
            "/api/editor/ai/key/test",
            json!({
                "provider": "custom",
                "model": "llama3.2",
                "base_url": "http://[fd00:ec2::254]/latest",
            }),
        )
        .await;
    assert_eq!(
        ipv6.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        ipv6.body
    );
}

#[tokio::test]
async fn rejects_an_invalid_model_id() {
    let env = env_with(None).await;
    let editor = env.authed(Role::Editor).await;
    let bad = editor
        .put(
            "/api/editor/ai/key",
            json!({"provider": "openai", "key": KEY, "model": "../etc/passwd"}),
        )
        .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(bad.body["field"], "model");
}

/// Every answer that is wrong is refused as a whole, with what was wrong.
#[tokio::test]
async fn an_answer_that_does_not_fit_says_why_and_leaves_nothing() {
    let at = |at: &str, what: Value| {
        let mut edit = json!({ "at": at });
        edit.as_object_mut()
            .unwrap()
            .extend(what.as_object().unwrap().clone());
        json!([edit]).to_string()
    };
    let table = [
        (
            at("/#nope", json!({ "do": "set", "value": "x" })),
            "has no \"nope\"",
        ),
        (
            at("/", json!({ "do": "set", "name": "title", "value": "x" })),
            "only change the blocks",
        ),
        (at("/", json!({ "do": "trash" })), "only change the blocks"),
        (
            at(
                "/",
                json!({ "do": "insert", "blocks": [{ "kind": "script" }] }),
            ),
            "\"script\"",
        ),
        ("[]".to_owned(), "nothing to change"),
        ("I would rather not.".to_owned(), "no edit"),
    ];
    for (answer, says) in table {
        let (env, client) = editor_with_key(mock(&answer, 2).await).await;
        let reply = client.post(&env.ask(), env.edit("Do it.")).await;
        // What was wrong with it stands beside the sentence for the person.
        let error = &reply.body["error"];
        let said = format!("{} {}", error["message"], error["detail"]).replace('\\', "");
        assert!(said.contains(says), "{said}");
        for table in ["changes", "change_sets", "change_parts", "ai_prompts"] {
            let count = format!("SELECT count(*) FROM {table}");
            let count: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(count))
                .fetch_one(&env.pool)
                .await
                .unwrap();
            assert_eq!(count, 0, "{table}: {answer}");
        }
    }
}
