//! Integration tests: fixture zips through the real router.

use super::zip::pack;
use crate::config::test_config;
use crate::http::AppState;
use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use axum::Router;
use gesso_core::content::{new_id, Node, Page, Site};
use serde_json::{json, Map, Value};
use tower::ServiceExt;

const CSRF: &str = "abababababababababababababababababababababababababababababababab";

const SAMPLE_HTML: &str = r#"<!DOCTYPE html>
<html>
<head>
  <title>Home</title>
  <style>
    h1 { color: #111111; font-size: 32px; zoom: 1 }
    .note { font-size: 18px }
  </style>
</head>
<body>
  <section>
    <h1>Imported welcome</h1>
    <p class="note">A short paragraph.</p>
    <img src="images/dot.png" alt="Dot">
    <a href="/about">Learn more</a>
    <iframe src="https://example.com"></iframe>
  </section>
</body>
</html>"#;

const POSTS_CSV: &str = "slug,title,body\nhello,Hello,First post\n";

struct Env {
    app: Router,
    pool: sqlx::SqlitePool,
    owner: String,
    editor: String,
    viewer: String,
    _dir: tempfile::TempDir,
}

async fn env() -> Env {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = test_config();
    cfg.data_dir = dir.path().to_path_buf();
    let pool = crate::http::test_pool().await;
    let owner = crate::auth::test_session(&pool, "olive", "owner").await;
    let editor = crate::auth::test_session(&pool, "ed", "editor").await;
    let viewer = crate::auth::test_session(&pool, "vi", "viewer").await;
    let state = AppState::new(&cfg, pool.clone());
    let app = crate::http::app_for_test(state);
    Env {
        app,
        pool,
        owner,
        editor,
        viewer,
        _dir: dir,
    }
}

struct Reply {
    status: StatusCode,
    body: Value,
}

async fn send(app: &Router, req: Request<Body>) -> Reply {
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = axum::body::to_bytes(res.into_body(), 8 << 20)
        .await
        .unwrap();
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    };
    Reply { status, body }
}

fn png(w: u32, h: u32) -> Vec<u8> {
    let img = image::RgbImage::from_pixel(w, h, image::Rgb([200, 40, 40]));
    let mut buf = Vec::new();
    image::DynamicImage::ImageRgb8(img)
        .write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Png)
        .unwrap();
    buf
}

fn sample_zip() -> Vec<u8> {
    let img = png(32, 32);
    pack(&[
        ("index.html", SAMPLE_HTML.as_bytes()),
        ("images/dot.png", &img),
        ("posts.csv", POSTS_CSV.as_bytes()),
    ])
}

fn multipart(filename: &str, data: &[u8], site_id: Option<&str>) -> (String, Vec<u8>) {
    let boundary = "----gesso-import-boundary";
    let mut body = Vec::new();
    if let Some(id) = site_id {
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        body.extend_from_slice(b"Content-Disposition: form-data; name=\"site_id\"\r\n\r\n");
        body.extend_from_slice(id.as_bytes());
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    body.extend_from_slice(
        format!(
            "Content-Disposition: form-data; name=\"file\"; filename=\"{filename}\"\r\nContent-Type: application/zip\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(data);
    body.extend_from_slice(b"\r\n");
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={boundary}"), body)
}

fn import_req(cookie: Option<&str>, zip: &[u8], site_id: Option<&str>) -> Request<Body> {
    let (ct, body) = multipart("site.zip", zip, site_id);
    let mut req = Request::builder()
        .method(Method::POST)
        .uri("/api/editor/import")
        .header(header::CONTENT_TYPE, ct);
    let mut cookies = Vec::new();
    if let Some(c) = cookie {
        cookies.push(c.to_owned());
    }
    cookies.push(format!("gesso_csrf={CSRF}"));
    req = req.header("x-csrf-token", CSRF);
    req = req.header(header::COOKIE, cookies.join("; "));
    req.body(Body::from(body)).unwrap()
}

async fn seed_site(pool: &sqlx::SqlitePool) -> Site {
    gesso_db::sites::create(
        pool,
        Site {
            id: new_id(),
            name: "Acme".into(),
            domain: "acme.test".into(),
            settings: Map::new(),
            created_at: 0,
        },
    )
    .await
    .unwrap()
}

fn empty_page(site_id: String, slug: &str) -> Page {
    Page {
        id: new_id(),
        site_id,
        slug: slug.into(),
        title: "Existing".into(),
        tree: Node {
            id: new_id(),
            kind: "section".into(),
            style: Map::new(),
            text: None,
            binding: None,
            children: vec![],
        },
        seo: Map::new(),
        updated_at: 0,
    }
}

#[tokio::test]
async fn anonymous_import_is_401() {
    let env = env().await;
    let (ct, body) = multipart("site.zip", &sample_zip(), None);
    let req = Request::builder()
        .method(Method::POST)
        .uri("/api/editor/import")
        .header(header::CONTENT_TYPE, ct)
        .header("x-csrf-token", CSRF)
        .header(header::COOKIE, format!("gesso_csrf={CSRF}"))
        .body(Body::from(body))
        .unwrap();
    let res = send(&env.app, req).await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn viewer_import_is_403() {
    let env = env().await;
    let res = send(&env.app, import_req(Some(&env.viewer), &sample_zip(), None)).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn valid_export_imports_pages_media_and_csv() {
    let env = env().await;
    let res = send(&env.app, import_req(Some(&env.owner), &sample_zip(), None)).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(res.body["pages"].as_array().unwrap().len(), 1);
    assert_eq!(res.body["pages"][0]["title"], "Home");
    assert_eq!(res.body["collections"].as_array().unwrap().len(), 1);
    assert_eq!(res.body["collections"][0]["slug"], "posts");
    assert_eq!(res.body["media"].as_array().unwrap().len(), 1);
    let warnings = res.body["warnings"].as_array().unwrap();
    assert!(
        warnings
            .iter()
            .any(|w| w["kind"] == "element" && w["detail"] == "iframe"),
        "{warnings:?}"
    );
    assert!(
        warnings
            .iter()
            .any(|w| w["kind"] == "css" && w["detail"].as_str().unwrap().contains("zoom")),
        "{warnings:?}"
    );

    let page_id = res.body["pages"][0]["id"].as_str().unwrap();
    let listed = send(
        &env.app,
        Request::get("/api/editor/pages")
            .header(header::COOKIE, env.owner.as_str())
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(listed.status, StatusCode::OK);
    assert_eq!(listed.body.as_array().unwrap().len(), 1);

    let got = send(
        &env.app,
        Request::get(format!("/api/editor/pages/{page_id}"))
            .header(header::COOKIE, env.owner.as_str())
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(got.status, StatusCode::OK, "{:?}", got.body);
    assert_eq!(got.body["name"], "Home");
    assert_eq!(got.body["root"]["kind"], "page");
    let heading = find_kind(&got.body["root"], "heading").expect("heading");
    assert_eq!(heading["props"]["text"], "Imported welcome");
    assert_eq!(heading["props"]["level"], 1);
    assert_eq!(heading["style"]["color"], "#111111");
    assert!(heading["style"].get("zoom").is_none());
}

fn find_kind<'a>(node: &'a Value, kind: &str) -> Option<&'a Value> {
    if node["kind"] == kind {
        return Some(node);
    }
    let kids = node["children"].as_array()?;
    for c in kids {
        if let Some(found) = find_kind(c, kind) {
            return Some(found);
        }
    }
    None
}

#[tokio::test]
async fn editor_role_can_import() {
    let env = env().await;
    let res = send(&env.app, import_req(Some(&env.editor), &sample_zip(), None)).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
}

#[tokio::test]
async fn zip_slip_is_rejected() {
    let env = env().await;
    let zip = pack(&[("../secret.html", b"<h1>no</h1>")]);
    let res = send(&env.app, import_req(Some(&env.owner), &zip, None)).await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST);
    let pages: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM pages")
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(pages, 0);
}

#[tokio::test]
async fn zip_bomb_is_rejected() {
    let env = env().await;
    let zeros = vec![0u8; 200_000];
    let zip = pack(&[("bomb.html", zeros.as_slice())]);
    let res = send(&env.app, import_req(Some(&env.owner), &zip, None)).await;
    assert!(
        res.status == StatusCode::PAYLOAD_TOO_LARGE || res.status == StatusCode::BAD_REQUEST,
        "{:?}",
        res.status
    );
}

#[tokio::test]
async fn not_a_zip_is_rejected() {
    let env = env().await;
    let res = send(&env.app, import_req(Some(&env.owner), b"not a zip", None)).await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn conflict_leaves_nothing_written() {
    let env = env().await;
    let site = seed_site(&env.pool).await;
    gesso_db::pages::create(&env.pool, empty_page(site.id.clone(), ""))
        .await
        .unwrap();
    let before_pages: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM pages")
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let before_col: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM collections")
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let res = send(
        &env.app,
        import_req(Some(&env.owner), &sample_zip(), Some(&site.id)),
    )
    .await;
    assert_eq!(res.status, StatusCode::CONFLICT, "{:?}", res.body);
    let after_pages: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM pages")
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let after_col: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM collections")
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(after_pages, before_pages);
    assert_eq!(after_col, before_col);
}

#[tokio::test]
async fn import_without_csrf_is_403() {
    let env = env().await;
    let (ct, body) = multipart("site.zip", &sample_zip(), None);
    let req = Request::builder()
        .method(Method::POST)
        .uri("/api/editor/import")
        .header(header::CONTENT_TYPE, ct)
        .header(header::COOKIE, env.owner.as_str())
        .body(Body::from(body))
        .unwrap();
    let res = send(&env.app, req).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn empty_html_archive_is_422() {
    let env = env().await;
    let zip = pack(&[("readme.txt", b"hello")]);
    let res = send(&env.app, import_req(Some(&env.owner), &zip, None)).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[test]
fn sample_report_json_shape() {
    let v = json!({
        "site_id": "x",
        "pages": [{"id": "p", "slug": "", "title": "Home"}],
        "collections": [{"id": "c", "slug": "posts", "name": "posts", "items": 1}],
        "media": [{"id": "m", "name": "dot.png", "src": "/media/aa.png"}],
        "warnings": [{"path": "index.html", "kind": "element", "detail": "iframe"}]
    });
    assert_eq!(v["warnings"][0]["kind"], "element");
}
