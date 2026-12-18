//! Dedicated security suite for first-run setup, RBAC/IDOR, auth abuse,
//! XSS neutralization, open redirects, CSRF, and response headers.

use axum::body::{to_bytes, Body};
use axum::http::{header, Method, Request, StatusCode};
use axum::Router;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use clap::Parser;
use gesso_core::content::new_id;
use gesso_server::{app, Config};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use tower::ServiceExt;

struct Harness {
    app: Router,
    pool: SqlitePool,
    csrf: String,
    csrf_cookie: String,
}

struct Reply {
    status: StatusCode,
    headers: axum::http::HeaderMap,
    body: Value,
    raw: Vec<u8>,
}

struct Client<'a> {
    h: &'a Harness,
    cookie: String,
}

fn parse_config(args: &[&str]) -> Config {
    let mut full = vec!["gesso", "--database-url", "sqlite::memory:"];
    full.extend_from_slice(args);
    Config::try_parse_from(full).expect("test config")
}

fn token() -> String {
    let mut raw = [0u8; 32];
    getrandom::fill(&mut raw).unwrap();
    URL_SAFE_NO_PAD.encode(raw)
}

fn hash_token(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

async fn harness_from(cfg: Config) -> Harness {
    let pool = gesso_db::connect("sqlite::memory:").await.unwrap();
    let app = app(&cfg, pool.clone());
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
        .unwrap()
        .to_owned();
    let pair = header.split(';').next().unwrap().to_owned();
    let csrf = pair.strip_prefix("gesso_csrf=").unwrap().to_owned();
    Harness {
        app,
        pool,
        csrf,
        csrf_cookie: pair,
    }
}

async fn harness() -> Harness {
    harness_from(parse_config(&[])).await
}

impl Harness {
    async fn user(&self, role: &str) -> String {
        let id = new_id();
        let name = format!("{role}-{id}");
        sqlx::query("INSERT INTO users (id, name, role, created_at) VALUES (?, ?, ?, 1)")
            .bind(&id)
            .bind(&name)
            .bind(role)
            .execute(&self.pool)
            .await
            .unwrap();
        let token = token();
        let hash = hash_token(&token);
        let now = gesso_db::now_ms();
        gesso_db::sessions::create(&self.pool, &hash, &id, now, now + 60_000)
            .await
            .unwrap();
        format!("__Host-gesso_session={token}")
    }

    fn client(&self, session: &str) -> Client<'_> {
        Client {
            h: self,
            cookie: format!("{}; {session}", self.csrf_cookie),
        }
    }

    fn anon(&self) -> Client<'_> {
        Client {
            h: self,
            cookie: self.csrf_cookie.clone(),
        }
    }

    async fn seed_site(&self) -> (String, String, String) {
        let site = new_id();
        let page = new_id();
        sqlx::query("INSERT INTO sites (id, name, domain, created_at) VALUES (?, 'Site', '', 0)")
            .bind(&site)
            .execute(&self.pool)
            .await
            .unwrap();
        let tree = json!({"id": page, "kind": "page", "children": []}).to_string();
        sqlx::query(
            "INSERT INTO pages (id, site_id, slug, title, tree_json, seo_json, updated_at)
             VALUES (?, ?, '', 'Home', ?, '{}', 1)",
        )
        .bind(&page)
        .bind(&site)
        .bind(&tree)
        .execute(&self.pool)
        .await
        .unwrap();
        let form = new_id();
        sqlx::query(
            "INSERT INTO forms (id, site_id, title, fields, created_at) VALUES (?, ?, ?, ?, 0)",
        )
        .bind(&form)
        .bind(&site)
        .bind("<Invite>")
        .bind(r#"[{"label":"Email","kind":"email","required":true}]"#)
        .execute(&self.pool)
        .await
        .unwrap();
        (site, page, form)
    }
}

impl Client<'_> {
    async fn call(&self, method: Method, uri: &str, body: Option<Value>) -> Reply {
        self.call_raw(
            method,
            uri,
            body.map(|b| b.to_string()),
            Some("application/json"),
            true,
            Some("http://localhost:4848"),
        )
        .await
    }

    async fn call_raw(
        &self,
        method: Method,
        uri: &str,
        body: Option<String>,
        content_type: Option<&str>,
        csrf: bool,
        origin: Option<&str>,
    ) -> Reply {
        let mut req = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::HOST, "localhost:4848")
            .header(header::COOKIE, &self.cookie);
        if let Some(origin) = origin {
            req = req.header(header::ORIGIN, origin);
        }
        if csrf {
            req = req.header("x-csrf-token", &self.h.csrf);
        }
        let body = match body {
            Some(b) => {
                if let Some(ct) = content_type {
                    req = req.header(header::CONTENT_TYPE, ct);
                }
                Body::from(b)
            }
            None => Body::empty(),
        };
        let res = self
            .h
            .app
            .clone()
            .oneshot(req.body(body).unwrap())
            .await
            .unwrap();
        let status = res.status();
        let headers = res.headers().clone();
        let raw = to_bytes(res.into_body(), 2 << 20).await.unwrap().to_vec();
        let body = if raw.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&raw).unwrap_or(Value::Null)
        };
        Reply {
            status,
            headers,
            body,
            raw,
        }
    }

    async fn get(&self, uri: &str) -> Reply {
        self.call(Method::GET, uri, None).await
    }

    async fn post(&self, uri: &str, body: Value) -> Reply {
        self.call(Method::POST, uri, Some(body)).await
    }

    async fn put(&self, uri: &str, body: Value) -> Reply {
        self.call(Method::PUT, uri, Some(body)).await
    }

    async fn patch(&self, uri: &str, body: Value) -> Reply {
        self.call(Method::PATCH, uri, Some(body)).await
    }
}

#[tokio::test]
async fn security_headers_are_strict() {
    let h = harness().await;
    let res = h
        .app
        .clone()
        .oneshot(Request::get("/healthz").body(Body::empty()).unwrap())
        .await
        .unwrap();
    let hdrs = res.headers();
    let csp = hdrs
        .get(header::CONTENT_SECURITY_POLICY)
        .unwrap()
        .to_str()
        .unwrap();
    assert!(csp.contains("script-src 'self'"));
    assert!(!csp.contains("unsafe-inline"));
    assert!(csp.contains("frame-ancestors 'none'"));
    assert_eq!(hdrs.get(header::X_CONTENT_TYPE_OPTIONS).unwrap(), "nosniff");
    assert_eq!(hdrs.get(header::X_FRAME_OPTIONS).unwrap(), "DENY");
    assert_eq!(hdrs.get(header::REFERRER_POLICY).unwrap(), "no-referrer");
    assert_eq!(
        hdrs.get(header::STRICT_TRANSPORT_SECURITY).unwrap(),
        "max-age=31536000"
    );
    let api = h.anon().get("/api/auth/status").await;
    assert_eq!(api.headers.get(header::CACHE_CONTROL).unwrap(), "no-store");
}

#[tokio::test]
async fn loopback_setup_stays_open_without_a_token() {
    let h = harness().await;
    let status = h.anon().get("/api/auth/status").await;
    assert_eq!(status.body["setupRequired"], true);
    assert_eq!(status.body["setupTokenRequired"], false);
    let begin = h
        .anon()
        .post("/api/auth/setup/begin", json!({ "name": "Owner" }))
        .await;
    assert_eq!(begin.status, StatusCode::OK, "{:?}", begin.body);
}

#[tokio::test]
async fn configured_setup_token_is_required() {
    let h = harness_from(parse_config(&["--setup-token", "correct-setup-token"])).await;
    let anon = h.anon();
    assert_eq!(
        anon.get("/api/auth/status").await.body["setupTokenRequired"],
        true
    );
    assert_eq!(
        anon.post("/api/auth/setup/begin", json!({ "name": "Owner" }))
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        anon.post(
            "/api/auth/setup/begin",
            json!({ "name": "Owner", "setupToken": "wrong-setup-token" })
        )
        .await
        .status,
        StatusCode::UNAUTHORIZED
    );
    let ok = anon
        .post(
            "/api/auth/setup/begin",
            json!({ "name": "Owner", "setupToken": "correct-setup-token" }),
        )
        .await;
    assert_eq!(ok.status, StatusCode::OK, "{:?}", ok.body);
}

#[tokio::test]
async fn non_loopback_bind_generates_a_setup_gate() {
    let h = harness_from(parse_config(&["--addr", "0.0.0.0:4848"])).await;
    let anon = h.anon();
    assert_eq!(
        anon.get("/api/auth/status").await.body["setupTokenRequired"],
        true
    );
    assert_eq!(
        anon.post("/api/auth/setup/begin", json!({ "name": "Owner" }))
            .await
            .status,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn loopback_bind_with_public_origin_requires_a_setup_token() {
    let h = harness_from(parse_config(&[
        "--addr",
        "127.0.0.1:4848",
        "--origin",
        "https://cms.example.com",
        "--rp-id",
        "example.com",
    ]))
    .await;
    let anon = h.anon();
    assert_eq!(
        anon.get("/api/auth/status").await.body["setupTokenRequired"],
        true
    );
    assert_eq!(
        anon.post("/api/auth/setup/begin", json!({ "name": "Owner" }))
            .await
            .status,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn csrf_and_cross_origin_are_blocked() {
    let h = harness().await;
    let anon = h.anon();
    let missing = anon
        .call_raw(
            Method::POST,
            "/api/auth/login/begin",
            Some("{}".into()),
            Some("application/json"),
            false,
            Some("http://localhost:4848"),
        )
        .await;
    assert_eq!(missing.status, StatusCode::FORBIDDEN);
    let cross = anon
        .call_raw(
            Method::POST,
            "/api/editor/sites",
            Some("{}".into()),
            Some("application/json"),
            true,
            Some("https://evil.example"),
        )
        .await;
    assert_eq!(cross.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn viewers_cannot_mutate_new_surfaces() {
    let h = harness().await;
    let (site, page, form) = h.seed_site().await;
    let viewer = h.client(&h.user("viewer").await);
    let editor = h.client(&h.user("editor").await);
    let owner = h.client(&h.user("owner").await);

    let comment = json!({"body":"<script>alert(1)</script>"});
    assert_eq!(
        viewer
            .post(
                &format!("/api/editor/pages/{page}/comments"),
                comment.clone()
            )
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    let created = editor
        .post(&format!("/api/editor/pages/{page}/comments"), comment)
        .await;
    assert_eq!(created.status, StatusCode::OK, "{:?}", created.body);
    assert_eq!(
        created.body["messages"][0]["body"],
        "<script>alert(1)</script>"
    );
    let listed = viewer
        .get(&format!("/api/editor/pages/{page}/comments"))
        .await;
    assert_eq!(listed.status, StatusCode::OK);
    assert_eq!(
        listed.body["threads"][0]["messages"][0]["body"],
        "<script>alert(1)</script>"
    );

    let seo = viewer.get(&format!("/api/editor/pages/{page}/seo")).await;
    assert_eq!(seo.status, StatusCode::OK);
    let mut metadata = seo.body["metadata"].clone();
    metadata["canonical"] = json!("javascript:alert(1)");
    assert_eq!(
        viewer
            .put(
                &format!("/api/editor/pages/{page}/seo"),
                json!({"revision": seo.body["revision"], "metadata": metadata})
            )
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    metadata["canonical"] = json!("https://evil.example/\r\nLocation: https://phish.test");
    assert_eq!(
        editor
            .put(
                &format!("/api/editor/pages/{page}/seo"),
                json!({"revision": seo.body["revision"], "metadata": metadata})
            )
            .await
            .status,
        StatusCode::BAD_REQUEST
    );
    let mut metadata = seo.body["metadata"].clone();
    metadata["redirects"] = json!(["https://evil.example"]);
    assert_eq!(
        editor
            .put(
                &format!("/api/editor/pages/{page}/seo"),
                json!({"revision": seo.body["revision"], "metadata": metadata})
            )
            .await
            .status,
        StatusCode::BAD_REQUEST
    );
    metadata["redirects"] = json!(["old\r\nLocation:phish"]);
    assert_eq!(
        editor
            .put(
                &format!("/api/editor/pages/{page}/seo"),
                json!({"revision": seo.body["revision"], "metadata": metadata})
            )
            .await
            .status,
        StatusCode::BAD_REQUEST
    );

    assert_eq!(
        viewer
            .post(
                &format!("/api/editor/sites/{site}/forms"),
                json!({"title":"Contact","fields":[{"label":"Name","kind":"text","required":false}]})
            )
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        viewer
            .get(&format!(
                "/api/editor/sites/{site}/forms/{form}/submissions"
            ))
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        editor
            .get(&format!(
                "/api/editor/sites/{site}/forms/{form}/submissions"
            ))
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        owner
            .get(&format!(
                "/api/editor/sites/{site}/forms/{form}/submissions"
            ))
            .await
            .status,
        StatusCode::OK
    );

    assert_eq!(
        viewer
            .put(
                &format!("/api/editor/sites/{site}/metrics"),
                json!({"enabled":true})
            )
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        editor
            .put(
                &format!("/api/editor/sites/{site}/metrics"),
                json!({"enabled":true})
            )
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        viewer
            .post(
                &format!("/api/editor/pages/{page}/schedule"),
                json!({"revision":"x","publish_at":"2099-01-01T00:00:00.000Z"})
            )
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        viewer
            .post(
                &format!("/api/editor/pages/{page}/approval"),
                json!({"action":"submit","revision":"x","note":""})
            )
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        viewer
            .get(&format!("/api/editor/sites/{site}/inbox"))
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        viewer
            .post("/api/auth/invites", json!({"role":"editor"}))
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        editor
            .post("/api/auth/invites", json!({"role":"owner"}))
            .await
            .status,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn notifications_are_recipient_scoped() {
    let h = harness().await;
    let (_site, page, _form) = h.seed_site().await;
    let owner_id = {
        let id = new_id();
        sqlx::query("INSERT INTO users (id, name, role, created_at) VALUES (?, 'Ann', 'owner', 1)")
            .bind(&id)
            .execute(&h.pool)
            .await
            .unwrap();
        id
    };
    let editor_id = {
        let id = new_id();
        sqlx::query("INSERT INTO users (id, name, role, created_at) VALUES (?, 'Ed', 'editor', 1)")
            .bind(&id)
            .execute(&h.pool)
            .await
            .unwrap();
        id
    };
    let owner_session = {
        let token = token();
        let hash = hash_token(&token);
        let now = gesso_db::now_ms();
        gesso_db::sessions::create(&h.pool, &hash, &owner_id, now, now + 60_000)
            .await
            .unwrap();
        format!("__Host-gesso_session={token}")
    };
    let editor_session = {
        let token = token();
        let hash = hash_token(&token);
        let now = gesso_db::now_ms();
        gesso_db::sessions::create(&h.pool, &hash, &editor_id, now, now + 60_000)
            .await
            .unwrap();
        format!("__Host-gesso_session={token}")
    };
    let note = new_id();
    sqlx::query(
        "INSERT INTO editorial_notifications (id, recipient_id, actor_id, kind, page_id)
         VALUES (?, ?, ?, 'comment', ?)",
    )
    .bind(&note)
    .bind(&owner_id)
    .bind(&editor_id)
    .bind(&page)
    .execute(&h.pool)
    .await
    .unwrap();
    let editor = h.client(&editor_session);
    let owner = h.client(&owner_session);
    assert_eq!(
        editor
            .post(&format!("/api/editor/notifications/{note}/read"), json!({}))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        owner
            .post(&format!("/api/editor/notifications/{note}/read"), json!({}))
            .await
            .status,
        StatusCode::NO_CONTENT
    );
}

#[tokio::test]
async fn hosted_forms_escape_html_require_origin_and_cap_submissions() {
    let h = harness().await;
    let (_site, _page, form) = h.seed_site().await;
    let page = h
        .anon()
        .call_raw(
            Method::GET,
            &format!("/forms/{form}"),
            None,
            None,
            false,
            None,
        )
        .await;
    assert_eq!(page.status, StatusCode::OK);
    let html = String::from_utf8_lossy(&page.raw);
    assert!(html.contains("&lt;Invite&gt;"));
    assert!(!html.contains("<Invite>"));

    let missing_origin = h
        .anon()
        .call_raw(
            Method::POST,
            &format!("/forms/{form}"),
            Some("field0=person%40example.org".into()),
            Some("application/x-www-form-urlencoded"),
            false,
            None,
        )
        .await;
    assert_eq!(missing_origin.status, StatusCode::FORBIDDEN);

    let ok = h
        .anon()
        .call_raw(
            Method::POST,
            &format!("/forms/{form}"),
            Some("field0=person%40example.org".into()),
            Some("application/x-www-form-urlencoded"),
            false,
            Some("http://localhost:4848"),
        )
        .await;
    assert_eq!(ok.status, StatusCode::OK);

    let mut tx = h.pool.begin().await.unwrap();
    for _ in 0..9_999 {
        sqlx::query(
            "INSERT INTO form_submissions (form_id, answers, created_at) VALUES (?, '[]', 0)",
        )
        .bind(&form)
        .execute(&mut *tx)
        .await
        .unwrap();
    }
    tx.commit().await.unwrap();
    let kept = h
        .anon()
        .call_raw(
            Method::POST,
            &format!("/forms/{form}"),
            Some("field0=kept%40example.org".into()),
            Some("application/x-www-form-urlencoded"),
            false,
            Some("http://localhost:4848"),
        )
        .await;
    assert_eq!(kept.status, StatusCode::OK, "{:?}", kept.body);
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM form_submissions WHERE form_id = ?")
        .bind(&form)
        .fetch_one(&h.pool)
        .await
        .unwrap();
    assert_eq!(count, 10_000);
    let newest: String = sqlx::query_scalar(
        "SELECT answers FROM form_submissions WHERE form_id = ? ORDER BY id DESC LIMIT 1",
    )
    .bind(&form)
    .fetch_one(&h.pool)
    .await
    .unwrap();
    assert_eq!(newest, r#"["kept@example.org"]"#);
    let oldest_left: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM form_submissions WHERE form_id = ? AND answers = '[]'",
    )
    .bind(&form)
    .fetch_one(&h.pool)
    .await
    .unwrap();
    assert_eq!(oldest_left, 9_998);
}

#[tokio::test]
async fn password_and_recovery_are_rate_limited() {
    let h = harness().await;
    let anon = h.anon();
    let login = json!({"name":"missing","password":"not a real password!!"});
    for _ in 0..6 {
        assert_eq!(
            anon.post("/api/auth/password/login", login.clone())
                .await
                .status,
            StatusCode::UNAUTHORIZED
        );
    }
    assert_eq!(
        anon.post("/api/auth/password/login", login).await.status,
        StatusCode::TOO_MANY_REQUESTS
    );

    let h = harness().await;
    let anon = h.anon();
    let reset = json!({
        "key": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
        "password": "replacement password"
    });
    for _ in 0..6 {
        assert_eq!(
            anon.post("/api/auth/password/recover", reset.clone())
                .await
                .status,
            StatusCode::UNAUTHORIZED
        );
    }
    assert_eq!(
        anon.post("/api/auth/password/recover", reset).await.status,
        StatusCode::TOO_MANY_REQUESTS
    );
}

#[tokio::test]
async fn profile_cannot_escalate_and_sessions_are_account_scoped() {
    let h = harness().await;
    let editor = h.client(&h.user("editor").await);
    let owner = h.client(&h.user("owner").await);
    let listed = owner.get("/api/auth/users").await;
    assert_eq!(listed.status, StatusCode::OK);
    let editor_id = listed.body["users"]
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["role"] == "editor")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        editor
            .patch(
                &format!("/api/auth/users/{editor_id}"),
                json!({"role":"owner"})
            )
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        editor
            .post("/api/auth/account", json!({"name":"New","role":"owner"}))
            .await
            .status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        editor
            .post("/api/auth/account", json!({"name":"Pat"}))
            .await
            .status,
        StatusCode::OK
    );
    assert_eq!(editor.get("/api/auth/me").await.body["role"], "editor");
}
