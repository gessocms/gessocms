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
use std::sync::Arc;
use tower::ServiceExt;

struct Env {
    app: axum::Router,
    pool: SqlitePool,
    state: AppState,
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
    let state = AppState::new(&test_config(), pool.clone());
    let app = app_for_test(state.clone());
    let (csrf, csrf_cookie) = csrf_from(&app).await;
    Env {
        app,
        pool,
        state,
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
            .method(&method)
            .uri(uri)
            .header(header::HOST, "localhost:4848")
            .header(header::ORIGIN, "http://localhost:4848")
            .header(header::COOKIE, &self.cookie);
        if method != Method::GET && method != Method::HEAD {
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
        let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        Reply { status, body }
    }

    async fn get(&self, uri: &str) -> Reply {
        self.call(Method::GET, uri, None).await
    }

    async fn put(&self, uri: &str, body: Value) -> Reply {
        self.call(Method::PUT, uri, Some(body)).await
    }
}

#[tokio::test]
async fn owner_can_save_netlify_and_editors_cannot() {
    let env = env().await;
    let owner = env.authed(Role::Owner).await;
    let editor = env.authed(Role::Editor).await;
    let saved = owner
        .put(
            "/api/editor/deploy/netlify",
            json!({
                "siteId": "site-one",
                "token": "nfp_test_token_value",
                "autoDeploy": true
            }),
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{:?}", saved.body);
    assert_eq!(saved.body["kind"], "netlify");
    assert_eq!(saved.body["autoDeploy"], true);
    assert_eq!(saved.body["configured"], true);
    assert!(saved.body.get("token").is_none());
    let listed = owner.get("/api/editor/deploy").await;
    assert_eq!(listed.status, StatusCode::OK);
    assert_eq!(listed.body["targets"][0]["kind"], "netlify");
    let denied = editor.get("/api/editor/deploy").await;
    assert_eq!(denied.status, StatusCode::FORBIDDEN);
    let denied = editor
        .put(
            "/api/editor/deploy/netlify",
            json!({ "siteId": "x", "token": "nfp_test_token_value" }),
        )
        .await;
    assert_eq!(denied.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn webhook_url_must_not_be_private() {
    let env = env().await;
    let owner = env.authed(Role::Owner).await;
    for url in [
        "http://127.0.0.1/hook",
        "https://169.254.169.254/latest",
        "https://10.0.0.1/hook",
        "ftp://example.com/hook",
    ] {
        let res = owner
            .put(
                "/api/editor/deploy/webhook",
                json!({ "url": url, "autoDeploy": false }),
            )
            .await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{url}");
    }
}

#[tokio::test]
async fn unknown_kind_is_404() {
    let env = env().await;
    let owner = env.authed(Role::Owner).await;
    let res = owner
        .put(
            "/api/editor/deploy/ftp",
            json!({ "token": "nfp_test_token_value" }),
        )
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_build_hook_address_is_stored_encrypted_and_shown_without_its_secret() {
    let env = env().await;
    let owner = env.authed(Role::Owner).await;
    let path = "/api/editor/deploy/webhook";
    let stored = || async {
        sqlx::query_scalar::<_, String>("SELECT config FROM deploy_targets")
            .fetch_one(&env.pool)
            .await
            .unwrap()
    };
    let secret = "https://build.example.com/hooks/prj_0a1b2c3d4e5f";
    let body = json!({ "url": secret, "autoDeploy": false });
    let saved = owner.put(path, body).await;
    assert_eq!(saved.status, StatusCode::OK, "{:?}", saved.body);
    let shown = json!({ "url": "https://build.example.com/\u{2026}4e5f" });
    assert_eq!(saved.body["config"], shown);
    let first = stored().await;
    assert!(!first.contains("0a1b2c3d"), "{first}");

    // The form sends the address back as shown.
    let body = json!({ "url": shown["url"], "autoDeploy": true });
    let saved = owner.put(path, body).await;
    assert_eq!(saved.body["autoDeploy"], true);
    assert_eq!(stored().await, first);
    let config: Value = serde_json::from_str(&first).unwrap();
    let opened = crate::webhooks::address::open(
        test_config().secret.unwrap().expose().unwrap(),
        crate::secretbox::Purpose::Deploy,
        "webhook",
        config["address"].as_str().unwrap(),
    );
    assert_eq!(opened.unwrap(), secret);
    let body = json!({ "url": "https://other.example.com/hooks/prj_f5e4d3c2b1a0" });
    let changed = owner.put(path, body).await;
    assert_eq!(
        changed.body["config"]["url"],
        "https://other.example.com/\u{2026}b1a0"
    );
}

#[tokio::test]
async fn a_saved_credential_stays_with_the_server_it_was_entered_for() {
    let env = env().await;
    let owner = env.authed(Role::Owner).await;
    let hook = "/api/editor/deploy/webhook";
    let save = |url: &str, token: &str| json!({ "url": url, "token": token });
    let first = "https://build.example.com/hooks/0123456789abcdef";
    let made = owner.put(hook, save(first, "hook-token-1234")).await;
    assert_eq!(made.status, StatusCode::OK, "{:?}", made.body);
    let hint = made.body["hint"].clone();
    assert!(hint.is_string());
    let has_token = "SELECT ciphertext IS NOT NULL FROM deploy_targets WHERE kind = 'webhook'";
    // The shown address, and another path of the same server.
    let shown = made.body["config"]["url"].as_str().unwrap().to_owned();
    for same in [shown.as_str(), "https://BUILD.example.com:443/other"] {
        let kept = owner.put(hook, save(same, "")).await;
        assert_eq!(kept.status, StatusCode::OK, "{:?}", kept.body);
        assert_eq!(kept.body["hint"], hint, "{same}");
    }
    for other in [
        "https://build.example.org/other",
        "https://build.example.com:8443/other",
    ] {
        owner.put(hook, save(first, "hook-token-1234")).await;
        let moved = owner.put(hook, save(other, "")).await;
        assert_eq!(moved.status, StatusCode::OK, "{:?}", moved.body);
        assert!(moved.body.get("hint").is_none(), "{other}");
        let has: bool = sqlx::query_scalar(has_token)
            .fetch_one(&env.pool)
            .await
            .unwrap();
        assert!(!has, "{other}");
    }

    let s3 = "/api/editor/deploy/s3";
    let bucket = |endpoint: &str, bucket: &str, key: &str| json!({ "endpoint": endpoint, "bucket": bucket, "accessKey": key, "secretKey": key });
    let first = "https://s3.example.com";
    let made = owner.put(s3, bucket(first, "site", "key-12345678")).await;
    assert_eq!(made.status, StatusCode::OK, "{:?}", made.body);
    let kept = owner.put(s3, bucket("https://s3.example.com/", "other", ""));
    assert_eq!(kept.await.status, StatusCode::OK);
    let moved = owner.put(s3, bucket("https://s3.example.org", "site", ""));
    let moved = moved.await;
    assert_eq!(moved.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(moved.body["field"], "accessKey");
    let there = owner.get(s3).await.body;
    assert_eq!(there["config"]["endpoint"], "https://s3.example.com/");
    let new = owner.put(s3, bucket("https://s3.example.org", "site", "key-87654321"));
    assert_eq!(new.await.status, StatusCode::OK);
}

#[tokio::test]
async fn a_worker_keeps_its_token_when_only_the_bucket_is_added() {
    let env = env().await;
    let owner = env.authed(Role::Owner).await;
    let path = "/api/editor/deploy/workers";
    let of = |extra: Value| {
        let mut body = json!({ "accountId": "acc", "script": "studio", "autoDeploy": false });
        body.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        body
    };
    let refused = owner.put(path, of(json!({}))).await;
    assert_eq!(
        (refused.status, &refused.body["field"]),
        (StatusCode::UNPROCESSABLE_ENTITY, &json!("token"))
    );
    let token = "test-only-token-1234";
    let saved = owner.put(path, of(json!({ "token": token }))).await;
    assert_eq!(saved.status, StatusCode::OK, "{:?}", saved.body);
    assert_eq!(saved.body["hint"], "1234");
    let refused = owner.put(path, of(json!({ "bucket": "films" }))).await;
    assert_eq!(refused.body["field"], "accessKey");
    let keys = json!({ "bucket": "films", "accessKey": "access-key-0001", "secretKey": "secret-key-0002" });
    let saved = owner.put(path, of(keys)).await;
    assert_eq!(saved.status, StatusCode::OK, "{:?}", saved.body);
    assert_eq!(saved.body["config"]["bucket"], "films");
    assert_eq!(saved.body["hint"], "1234", "still the token");
    let again = owner.put(path, of(json!({ "bucket": "films" }))).await;
    assert_eq!(
        again.status,
        StatusCode::OK,
        "nothing has to be typed again"
    );
    assert!(!again.body.to_string().contains("secret-key"));
}

/// An automatic one goes by what the last deploy knew of the files. Whoever asks
/// for one may not trust that.
#[tokio::test]
async fn whoever_asks_for_a_deploy_gets_one_that_reads_everything() {
    let env = env().await;
    let owner = env.authed(Role::Owner).await;
    let s3 = "/api/editor/deploy/s3";
    let to = json!({ "endpoint": "https://s3.invalid", "bucket": "site", "accessKey": "access-key-0001", "secretKey": "secret-key-0002" });
    assert_eq!(owner.put(s3, to.clone()).await.status, StatusCode::OK);
    let other = env.state.deploys.memory("netlify");
    let now = format!("{s3}/now");
    for (method, uri, body, status) in [
        (Method::PUT, s3, Some(to), StatusCode::OK),
        (Method::POST, now.as_str(), None, StatusCode::ACCEPTED),
        (Method::DELETE, s3, None, StatusCode::NO_CONTENT),
    ] {
        let known = env.state.deploys.memory("s3");
        assert!(Arc::ptr_eq(&known, &env.state.deploys.memory("s3")));
        let reply = owner.call(method.clone(), uri, body).await;
        assert_eq!(reply.status, status, "{method} {:?}", reply.body);
        let next = env.state.deploys.memory("s3");
        assert!(!Arc::ptr_eq(&known, &next), "{method}");
    }
    assert!(Arc::ptr_eq(&other, &env.state.deploys.memory("netlify")));
}
