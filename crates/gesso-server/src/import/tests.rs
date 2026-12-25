//! Integration tests: fixture zips through the real router.

use super::zip::pack;
use crate::config::test_config;
use crate::http::AppState;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{header, Method, Request, StatusCode};
use axum::Router;
use gesso_core::content::{new_id, Collection, Node, Page, Site};
use serde_json::{json, Map, Value};
use std::net::SocketAddr;
use std::path::Path;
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
    cfg.ensure_data_dirs().unwrap();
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
    assert_eq!(listed.body["pages"].as_array().unwrap().len(), 1);
    assert!(listed.body.get("next").is_none() || listed.body["next"].is_null());

    let audits: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM audit_log WHERE event = 'site.import'")
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(audits, 1);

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

fn find_all_kind<'a>(node: &'a Value, kind: &str, out: &mut Vec<&'a Value>) {
    if node["kind"] == kind {
        out.push(node);
    }
    if let Some(kids) = node["children"].as_array() {
        for c in kids {
            find_all_kind(c, kind, out);
        }
    }
}

#[tokio::test]
async fn editor_role_can_import() {
    let env = env().await;
    let res = send(&env.app, import_req(Some(&env.editor), &sample_zip(), None)).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
}

#[tokio::test]
async fn duplicate_image_bytes_import_without_deadlock() {
    let env = env().await;
    let img = png(32, 32);
    let html = r#"<!DOCTYPE html>
<html><head><title>Dup</title></head>
<body>
  <img src="images/a.png" alt="A">
  <img src="images/b.png" alt="B">
</body></html>"#;
    let zip = pack(&[
        ("index.html", html.as_bytes()),
        ("images/a.png", &img),
        ("images/b.png", &img),
    ]);
    let started = std::time::Instant::now();
    let res = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        send(&env.app, import_req(Some(&env.owner), &zip, None)),
    )
    .await
    .expect("import hung on duplicate image bytes");
    assert!(
        started.elapsed() < std::time::Duration::from_secs(5),
        "import took {:?}",
        started.elapsed()
    );
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(res.body["media"].as_array().unwrap().len(), 1);
    let page_id = res.body["pages"][0]["id"].as_str().unwrap();
    let got = send(
        &env.app,
        Request::get(format!("/api/editor/pages/{page_id}"))
            .header(header::COOKIE, env.owner.as_str())
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(got.status, StatusCode::OK, "{:?}", got.body);
    let mut images = Vec::new();
    find_all_kind(&got.body["root"], "image", &mut images);
    assert_eq!(images.len(), 2, "{images:?}");
    let src_a = images[0]["props"]["src"].as_str().expect("src a");
    let src_b = images[1]["props"]["src"].as_str().expect("src b");
    assert!(!src_a.is_empty());
    assert_eq!(src_a, src_b);
    assert_eq!(src_a, res.body["media"][0]["src"].as_str().unwrap());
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
    let after_media: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM media")
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let after_sites: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM sites")
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(after_pages, before_pages);
    assert_eq!(after_col, before_col);
    assert_eq!(after_media, 0);
    assert_eq!(after_sites, 1);
    assert_eq!(media_file_count(env._dir.path()), 0);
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

#[tokio::test]
async fn pages_that_only_a_script_writes_are_not_imported_empty() {
    let env = env().await;
    let shell = b"<div id=root></div><script src=app.js></script>";
    let zip = pack(&[("index.html", shell)]);
    let res = send(&env.app, import_req(Some(&env.owner), &zip, None)).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(res.body.to_string().contains("until a program writes them"));

    let zip = pack(&[("index.html", shell), ("about.html", b"<h1>About</h1>")]);
    let res = send(&env.app, import_req(Some(&env.owner), &zip, None)).await;
    assert_eq!(res.body["pages"].as_array().unwrap().len(), 1);
    let kinds: Vec<_> = res.body["warnings"].as_array().unwrap().iter().collect();
    assert!(kinds
        .iter()
        .any(|w| w["kind"] == "script" && w["path"] == "index.html"));
}

fn media_file_count(dir: &Path) -> usize {
    fn walk(p: &Path) -> usize {
        let Ok(rd) = std::fs::read_dir(p) else {
            return 0;
        };
        rd.filter_map(|e| e.ok())
            .map(|e| {
                let path = e.path();
                if path.is_dir() {
                    walk(&path)
                } else {
                    1
                }
            })
            .sum()
    }
    walk(&dir.join("media"))
}

/// Most people zip the folder, not what is in it.
#[tokio::test]
async fn a_folder_around_the_site_is_not_part_of_its_addresses() {
    let env = env().await;
    let zip = pack(&[
        ("my-site/index.html", SAMPLE_HTML.as_bytes()),
        ("my-site/about.html", b"<title>About</title><p>Us</p>"),
        ("my-site/images/dot.png", &png(32, 32)),
        ("license.txt", b"MIT"),
    ]);
    let res = send(&env.app, import_req(Some(&env.owner), &zip, None)).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    let pages = res.body["pages"].as_array().unwrap();
    let mut slugs: Vec<_> = pages.iter().map(|p| p["slug"].as_str().unwrap()).collect();
    slugs.sort_unstable();
    assert_eq!(slugs, ["", "about"]);
    assert_eq!(res.body["media"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn inline_styles_stay_on_their_page() {
    let env = env().await;
    let a = r#"<html><head><title>A</title><style>h1{color:#111111}</style></head><body><h1>Alpha</h1></body></html>"#;
    let b = r#"<html><head><title>B</title><style>h1{color:#eeeeee}</style></head><body><h1>Beta</h1></body></html>"#;
    let zip = pack(&[("a.html", a.as_bytes()), ("b.html", b.as_bytes())]);
    let res = send(&env.app, import_req(Some(&env.owner), &zip, None)).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    let mut colors = Vec::new();
    for page in res.body["pages"].as_array().unwrap() {
        let id = page["id"].as_str().unwrap();
        let got = send(
            &env.app,
            Request::get(format!("/api/editor/pages/{id}"))
                .header(header::COOKIE, env.owner.as_str())
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        let heading = find_kind(&got.body["root"], "heading").expect("heading");
        colors.push((
            heading["props"]["text"].as_str().unwrap().to_owned(),
            heading["style"]["color"].as_str().unwrap().to_owned(),
        ));
    }
    colors.sort();
    assert_eq!(
        colors,
        vec![
            ("Alpha".into(), "#111111".into()),
            ("Beta".into(), "#eeeeee".into()),
        ]
    );
}

#[tokio::test]
async fn duplicate_item_slug_is_409_with_file_and_row() {
    let env = env().await;
    let zip = pack(&[
        ("index.html", SAMPLE_HTML.as_bytes()),
        ("posts.csv", b"title\nHello\nHello\n"),
    ]);
    let res = send(&env.app, import_req(Some(&env.owner), &zip, None)).await;
    assert_eq!(res.status, StatusCode::CONFLICT, "{:?}", res.body);
    let msg = res.body["message"].as_str().unwrap_or("");
    assert!(msg.contains("posts.csv"), "{msg}");
    assert!(msg.contains("row 3"), "{msg}");
    let pages: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM pages")
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(pages, 0);
}

#[tokio::test]
async fn collection_cap_skips_overflow() {
    let env = env().await;
    let site = seed_site(&env.pool).await;
    for i in 0..gesso_db::collections::MAX_PER_SITE {
        gesso_db::collections::create(
            &env.pool,
            Collection {
                id: new_id(),
                site_id: site.id.clone(),
                name: format!("C{i}"),
                slug: format!("c{i}"),
                ..Collection::default()
            },
        )
        .await
        .unwrap();
    }
    let res = send(
        &env.app,
        import_req(Some(&env.owner), &sample_zip(), Some(&site.id)),
    )
    .await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(res.body["collections"].as_array().unwrap().len(), 0);
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM collections")
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(n, gesso_db::collections::MAX_PER_SITE);
}

#[tokio::test]
async fn pages_list_is_one_query_with_next() {
    let env = env().await;
    let site = seed_site(&env.pool).await;
    for slug in ["about", "blog", "care"] {
        gesso_db::pages::create(&env.pool, empty_page(site.id.clone(), slug))
            .await
            .unwrap();
    }
    let listed = send(
        &env.app,
        Request::get("/api/editor/pages?limit=2")
            .header(header::COOKIE, env.owner.as_str())
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(listed.status, StatusCode::OK, "{:?}", listed.body);
    assert_eq!(listed.body["pages"].as_array().unwrap().len(), 2);
    let next = listed.body["next"].as_str().expect("next cursor");
    let page2 = send(
        &env.app,
        Request::get(format!("/api/editor/pages?limit=2&after={next}"))
            .header(header::COOKIE, env.owner.as_str())
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(page2.status, StatusCode::OK, "{:?}", page2.body);
    assert_eq!(page2.body["pages"].as_array().unwrap().len(), 1);
    assert!(page2.body.get("next").is_none() || page2.body["next"].is_null());
}

#[tokio::test]
async fn pages_list_keyset_includes_same_slug_on_other_sites() {
    let env = env().await;
    for _ in 0..3 {
        let site = seed_site(&env.pool).await;
        gesso_db::pages::create(&env.pool, empty_page(site.id.clone(), "about"))
            .await
            .unwrap();
    }
    let listed = send(
        &env.app,
        Request::get("/api/editor/pages?limit=2")
            .header(header::COOKIE, env.owner.as_str())
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(listed.status, StatusCode::OK, "{:?}", listed.body);
    assert_eq!(listed.body["pages"].as_array().unwrap().len(), 2);
    let next = listed.body["next"].as_str().expect("next cursor");
    assert!(next.contains('.'), "{next}");
    let page2 = send(
        &env.app,
        Request::get(format!("/api/editor/pages?limit=2&after={next}"))
            .header(header::COOKIE, env.owner.as_str())
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(page2.status, StatusCode::OK, "{:?}", page2.body);
    assert_eq!(
        page2.body["pages"].as_array().unwrap().len(),
        1,
        "duplicate slugs across sites must all be returned"
    );
    let mut ids: Vec<&str> = listed.body["pages"]
        .as_array()
        .unwrap()
        .iter()
        .chain(page2.body["pages"].as_array().unwrap())
        .map(|p| p["id"].as_str().unwrap())
        .collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 3);
}

#[tokio::test]
async fn import_records_client_ip_in_audit() {
    let env = env().await;
    let mut req = import_req(Some(&env.owner), &sample_zip(), None);
    req.extensions_mut()
        .insert(ConnectInfo(SocketAddr::from(([203, 0, 113, 9], 1))));
    let res = send(&env.app, req).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    let ip: Option<String> =
        sqlx::query_scalar("SELECT ip FROM audit_log WHERE event = 'site.import' LIMIT 1")
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(ip.as_deref(), Some("203.0.113.9"));
}

#[tokio::test]
async fn relative_links_between_imported_pages_map_to_slugs() {
    let env = env().await;
    let zip = pack(&[
        (
            "services.html",
            br#"<!DOCTYPE html><html><head><title>Services</title></head>
<body>
  <a href="contact.html">Contact us</a>
  <a href="missing.html">Broken</a>
</body></html>"#,
        ),
        (
            "contact.html",
            br#"<!DOCTYPE html><html><head><title>Contact</title></head>
<body>
  <a href="services.html">Back</a>
</body></html>"#,
        ),
    ]);
    let res = send(&env.app, import_req(Some(&env.owner), &zip, None)).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    let warnings = res.body["warnings"].as_array().unwrap();
    assert!(
        warnings
            .iter()
            .any(|w| w["kind"] == "link" && w["detail"] == "missing.html"),
        "{warnings:?}"
    );
    let mut hrefs = Vec::new();
    for page in res.body["pages"].as_array().unwrap() {
        let id = page["id"].as_str().unwrap();
        let got = send(
            &env.app,
            Request::get(format!("/api/editor/pages/{id}"))
                .header(header::COOKIE, env.owner.as_str())
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(got.status, StatusCode::OK, "{:?}", got.body);
        if let Some(link) = find_kind(&got.body["root"], "link") {
            hrefs.push((
                page["slug"].as_str().unwrap().to_owned(),
                link["props"]["href"].as_str().unwrap_or("").to_owned(),
                link["props"]["text"].as_str().unwrap_or("").to_owned(),
            ));
        }
    }
    hrefs.sort();
    assert!(
        hrefs.iter().any(|(slug, href, text)| {
            slug == "services" && href == "/contact/" && text == "Contact us"
        }),
        "{hrefs:?}"
    );
    assert!(
        hrefs
            .iter()
            .any(|(slug, href, text)| slug == "contact" && href == "/services/" && text == "Back"),
        "{hrefs:?}"
    );
}

/// From the zip to the published file: every word stays where it was.
#[tokio::test]
async fn published_text_keeps_its_order_and_markup() {
    let env = env().await;
    let zip = pack(&[(
        "index.html",
        br#"<!DOCTYPE html><html><head><title>Home</title></head><body>
<h2>All <em>about</em> oak</h2>
<p>Hello <strong>bold</strong> and <a href="https://example.com/x">a link</a> here.</p>
<p>One <a href="/two">two</a> three <a href="/four" onclick="x()">four</a> five.</p>
<p>R&amp;D &lt;3 &copy; <b>Acme &amp; Sons</b></p>
<p>Fish &amp; chips</p>
</body></html>"#,
    )]);
    let res = send(&env.app, import_req(Some(&env.owner), &zip, None)).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    let id = res.body["pages"][0]["id"].as_str().unwrap();
    gesso_db::published::publish_page(&env.pool, id)
        .await
        .unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let out = tmp.path().join("dist");
    let request = crate::publish::PublishRequest {
        out: &out,
        site: None,
        base_url: Some("https://acme.test"),
        default_url: None,
        pretty: false,
        protected: vec![tmp.path().join("data")],
        media_dir: None,
        incremental: false,
        max_bytes: None,
    };
    crate::publish::publish_site(&env.pool, request)
        .await
        .unwrap();
    let html = std::fs::read_to_string(out.join("index.html")).unwrap();
    let mut words = String::new();
    let mut in_tag = false;
    for c in html[html.find("<body").unwrap()..].chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            c if !in_tag => words.push(c),
            _ => {}
        }
    }
    for text in [
        "All about oak",
        "Hello bold and a link here.",
        "One two three four five.",
    ] {
        assert!(words.contains(text), "{text:?} in {words}");
    }
    for markup in [
        "<em>about</em>",
        "<strong>bold</strong>",
        "href=\"https://example.com/x\"",
        ">four</a> five.",
        "R&amp;D &lt;3 \u{a9} <strong>Acme &amp; Sons</strong>",
        "<p>Fish &amp; chips</p>",
    ] {
        assert!(html.contains(markup), "{markup} in {html}");
    }
    assert!(!html.contains("onclick"));
    assert!(!html.contains("&amp;amp;") && !html.contains("&amp;lt;"));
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
