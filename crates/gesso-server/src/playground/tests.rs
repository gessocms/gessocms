use super::boot;
use crate::config::{test_config, Config};
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{header, Method, Request, StatusCode};
use axum::Router;
use clap::Parser;
use serde_json::{json, Value};
use std::path::Path;
use tower::ServiceExt;

const CSRF: &str = "gesso_csrf=0000000000000000000000000000000000000000000000000000000000000000";
const HOME: &str = "192.0.2.1";

type Peer = ConnectInfo<std::net::SocketAddr>;

fn config(root: &Path) -> Config {
    Config {
        playground: true,
        data_dir: root.to_owned(),
        database_url: None,
        public_dir: None,
        secret: None,
        media_memory_mib: None,
        ..test_config()
    }
}

async fn playground(root: &Path) -> (Router, String) {
    let (_pg, app) = boot(config(root)).await.unwrap();
    (app, String::new())
}

fn site_id(v: &Value) -> String {
    v["sites"][0]["id"]
        .as_str()
        .or_else(|| v[0]["id"].as_str())
        .unwrap_or_else(|| panic!("{v}"))
        .to_owned()
}

fn page_id(v: &Value) -> String {
    v["pages"][0]["id"]
        .as_str()
        .or_else(|| v[0]["id"].as_str())
        .unwrap_or_else(|| panic!("{v}"))
        .to_owned()
}

struct Answer {
    status: StatusCode,
    headers: axum::http::HeaderMap,
    text: String,
}

impl Answer {
    fn json(&self) -> Value {
        serde_json::from_str(&self.text).unwrap_or_else(|e| panic!("{e}: {}", self.text))
    }

    fn header(&self, name: &str) -> &str {
        self.headers
            .get(name)
            .map_or("", |v| v.to_str().unwrap_or(""))
    }

    fn cookies(&self) -> String {
        self.headers
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .map(|v| v.split(';').next().unwrap_or(v))
            .collect::<Vec<_>>()
            .join("; ")
    }
}

fn from(ip: &str) -> Peer {
    ConnectInfo(std::net::SocketAddr::new(ip.parse().unwrap(), 5000))
}

async fn send(app: &Router, request: axum::http::request::Builder, body: Body) -> Answer {
    let mut request = request.body(body).unwrap();
    if request.extensions().get::<Peer>().is_none() {
        request.extensions_mut().insert(from(HOME));
    }
    let answer = app.clone().oneshot(request).await.unwrap();
    let (parts, body) = answer.into_parts();
    let bytes = axum::body::to_bytes(body, 16 * 1024 * 1024).await.unwrap();
    Answer {
        status: parts.status,
        headers: parts.headers,
        text: String::from_utf8_lossy(&bytes).into_owned(),
    }
}

fn signed(method: Method, path: &str, cookie: &str) -> axum::http::request::Builder {
    Request::builder()
        .method(method)
        .uri(path)
        .header(header::HOST, "localhost:4848")
        .header(header::COOKIE, format!("{cookie}; {CSRF}"))
        .header("x-csrf-token", &CSRF["gesso_csrf=".len()..])
}

async fn get(app: &Router, path: &str, cookie: &str) -> Answer {
    send(app, signed(Method::GET, path, cookie), Body::empty()).await
}

async fn post(app: &Router, path: &str, cookie: &str, body: Value) -> Answer {
    let request =
        signed(Method::POST, path, cookie).header(header::CONTENT_TYPE, "application/json");
    send(app, request, Body::from(body.to_string())).await
}

async fn put(app: &Router, path: &str, cookie: &str, body: Value) -> Answer {
    let request =
        signed(Method::PUT, path, cookie).header(header::CONTENT_TYPE, "application/json");
    send(app, request, Body::from(body.to_string())).await
}

async fn enter(app: &Router) -> String {
    let first = get(app, "/", "").await;
    assert_eq!(first.status, StatusCode::SEE_OTHER, "{}", first.text);
    assert!(
        first.header("location").starts_with("/editor/?page="),
        "{}",
        first.header("location")
    );
    let cookie = first.cookies();
    assert!(
        cookie.contains("gesso_session") || cookie.contains("gesso_playground_landed"),
        "{cookie}"
    );
    cookie
}

#[tokio::test]
async fn it_lands_in_the_editor_signed_in() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, _) = playground(tmp.path()).await;
    let cookie = enter(&app).await;
    let me = get(&app, "/api/auth/me", &cookie).await;
    assert_eq!(me.status, StatusCode::OK, "{}", me.text);
    assert_eq!(me.json()["role"], "owner");
    let editor = send(
        &app,
        signed(Method::GET, "/editor/", &cookie).header(header::ACCEPT_ENCODING, "br, gzip"),
        Body::empty(),
    )
    .await;
    assert_eq!(editor.status, StatusCode::OK, "{}", editor.text);
    assert!(
        editor.text.contains("data-kind=\"playground\""),
        "{}",
        editor.text
    );
    assert!(
        editor.header("content-encoding").is_empty(),
        "{}",
        editor.header("content-encoding")
    );
}

#[tokio::test]
async fn uploads_are_refused_and_the_library_is_there() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, _) = playground(tmp.path()).await;
    let cookie = enter(&app).await;
    let boundary = "----gesso-playground";
    let mut body = Vec::new();
    body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    body.extend_from_slice(
        b"Content-Disposition: form-data; name=\"file\"; filename=\"x.png\"\r\n\
          Content-Type: image/png\r\n\r\n",
    );
    body.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let request = signed(Method::POST, "/api/editor/media", &cookie).header(
        header::CONTENT_TYPE,
        format!("multipart/form-data; boundary={boundary}"),
    );
    let refused = send(&app, request, Body::from(body)).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN, "{}", refused.text);
    assert!(
        refused.text.contains("Uploads are switched off"),
        "{}",
        refused.text
    );

    let library = get(&app, "/api/editor/media", &cookie).await;
    assert_eq!(library.status, StatusCode::OK, "{}", library.text);
    let page = library.json();
    assert!(page["items"].as_array().unwrap().len() > 3, "{page}");
    assert_eq!(page["limits"]["image"], 0);
    assert_eq!(page["limits"]["document"], 0);
}

#[tokio::test]
async fn custom_code_mail_webhooks_deploy_ai_and_people_are_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, _) = playground(tmp.path()).await;
    let cookie = enter(&app).await;
    let sites = get(&app, "/api/editor/sites", &cookie).await;
    let site = site_id(&sites.json());

    let code = put(
        &app,
        &format!("/api/editor/sites/{site}/code"),
        &cookie,
        json!({"css": "body{color:red}", "head": "<script>x</script>"}),
    )
    .await;
    assert_eq!(code.status, StatusCode::FORBIDDEN, "{}", code.text);

    let pages = get(&app, "/api/editor/pages", &cookie).await;
    let id = page_id(&pages.json());
    let change = json!({
        "keep": true,
        "patch": [{
            "op": "insert",
            "parent": "root",
            "index": 0,
            "node": {
                "id": "01J00000000000000000000001",
                "kind": "html",
                "children": [],
                "props": { "html": "<script>alert(1)</script>" }
            }
        }]
    });
    let path = format!("/api/editor/sites/{site}/pages/{id}/changes");
    let html = post(&app, &path, &cookie, change).await;
    assert_eq!(html.status, StatusCode::FORBIDDEN, "{}", html.text);
    assert!(html.text.contains("Custom HTML"), "{}", html.text);

    for (method, path, body) in [
        (
            Method::POST,
            "/api/editor/webhooks".into(),
            json!({"url": "https://example.com", "events": ["page.published"]}),
        ),
        (Method::POST, "/api/editor/deploy/ftp/now".into(), json!({})),
        (
            Method::POST,
            format!("/api/editor/sites/{site}/ai/ask"),
            json!({"prompt": "hi"}),
        ),
        (
            Method::POST,
            "/api/auth/invites".into(),
            json!({"email": "a@b.c", "role": "editor"}),
        ),
    ] {
        let request =
            signed(method, &path, &cookie).header(header::CONTENT_TYPE, "application/json");
        let answer = send(&app, request, Body::from(body.to_string())).await;
        assert_eq!(
            answer.status,
            StatusCode::FORBIDDEN,
            "{path} {}",
            answer.text
        );
    }

    let mail = put(
        &app,
        &format!("/api/editor/sites/{site}/mail"),
        &cookie,
        json!({"host": "smtp.example.com"}),
    )
    .await;
    assert_eq!(mail.status, StatusCode::FORBIDDEN, "{}", mail.text);
}

#[tokio::test]
async fn public_pages_tell_robots_to_stay_away() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, _) = playground(tmp.path()).await;
    let cookie = enter(&app).await;
    let robots = get(&app, "/robots.txt", &cookie).await;
    assert!(robots.text.contains("Disallow: /"), "{}", robots.text);
    let home = get(&app, "/", &cookie).await;
    assert_eq!(home.header("x-robots-tag"), "noindex, nofollow");
    if home.status == StatusCode::OK && home.text.contains("<html") {
        assert!(
            home.text.contains("noindex") || home.text.contains("gesso-playground-note"),
            "{}",
            home.text
        );
    }
}

#[test]
fn playground_off_is_the_default() {
    let cfg = Config::try_parse_from(["gesso"]).unwrap();
    assert!(!cfg.playground);
    assert!(!cfg.sandbox());
}
