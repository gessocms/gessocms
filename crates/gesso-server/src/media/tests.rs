//! End-to-end tests through the real router: roles, CSRF, limits, storage,
//! serving headers, dedupe and delete.

use super::raster::testkit::{encode_as, gradient, png_claiming};
use super::sniff::Kind;
use super::upload;
use crate::config::{test_config, Config};
use crate::http::encoding::{compress, Coding};
use axum::body::Body;
use axum::http::{header, HeaderMap, Request, StatusCode};
use axum::Router;
use gesso_db::sessions::SessionUser;
use serde_json::Value;
use tower::ServiceExt;

/// 64 hex chars, as the CSRF check requires.
pub(super) const CSRF: &str = "abababababababababababababababababababababababababababababababab";

pub(super) struct Env {
    pub app: Router,
    pub state: crate::http::AppState,
    media: std::sync::Arc<super::Media>,
    pub pool: sqlx::SqlitePool,
    pub dir: tempfile::TempDir,
    pub owner: String,
    pub editor: String,
    pub viewer: String,
}

pub(super) async fn env() -> Env {
    env_with(|_| {}).await
}

pub(super) async fn env_with(tweak: impl FnOnce(&mut Config)) -> Env {
    env_custom(tweak, |_| {}).await
}

/// Like `env_with`, and `media` may also swap the semaphores.
pub(super) async fn env_custom(
    tweak: impl FnOnce(&mut Config),
    media: impl FnOnce(&mut super::Media),
) -> Env {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = test_config();
    cfg.data_dir = dir.path().to_path_buf();
    tweak(&mut cfg);
    let pool = crate::http::test_pool().await;
    let owner = crate::auth::test_session(&pool, "olive", "owner").await;
    let editor = crate::auth::test_session(&pool, "ed", "editor").await;
    let viewer = crate::auth::test_session(&pool, "vi", "viewer").await;
    let mut state = crate::http::AppState::new(&cfg, pool.clone());
    let mut m = super::Media::new(&cfg);
    media(&mut m);
    state.media = std::sync::Arc::new(m);
    let media = state.media.clone();
    let app = crate::http::app_for_test(state.clone());
    Env {
        app,
        state,
        media,
        pool,
        dir,
        owner,
        editor,
        viewer,
    }
}

pub(super) struct Reply {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }
    pub fn header(&self, name: &str) -> &str {
        self.headers
            .get(name)
            .unwrap_or_else(|| panic!("missing header {name}"))
            .to_str()
            .unwrap()
    }
}

pub(super) async fn send(app: &Router, req: Request<Body>) -> Reply {
    let res = app.clone().oneshot(req).await.unwrap();
    let (parts, body) = res.into_parts();
    let body = axum::body::to_bytes(body, 64 << 20).await.unwrap().to_vec();
    Reply {
        status: parts.status,
        headers: parts.headers,
        body,
    }
}

fn multipart(parts: &[(&str, Option<&str>, &[u8])]) -> (String, Vec<u8>) {
    let boundary = "----gesso-test-boundary";
    let mut body = Vec::new();
    for (name, filename, data) in parts {
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        match filename {
            Some(f) => body.extend_from_slice(
                format!("Content-Disposition: form-data; name=\"{name}\"; filename=\"{f}\"\r\nContent-Type: image/png\r\n\r\n")
                    .as_bytes(),
            ),
            None => body.extend_from_slice(
                format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n").as_bytes(),
            ),
        }
        body.extend_from_slice(data);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={boundary}"), body)
}

pub(super) fn upload_req(
    cookie: Option<&str>,
    csrf: bool,
    filename: &str,
    data: &[u8],
    alt: Option<&str>,
) -> Request<Body> {
    let mut parts: Vec<(&str, Option<&str>, &[u8])> = Vec::new();
    if let Some(a) = alt {
        parts.push(("alt", None, a.as_bytes()));
    }
    parts.push(("file", Some(filename), data));
    let (ct, body) = multipart(&parts);
    let mut req = Request::builder()
        .method("POST")
        .uri("/api/editor/media")
        .header(header::CONTENT_TYPE, ct);
    let mut cookies = Vec::new();
    if let Some(c) = cookie {
        cookies.push(c.to_owned());
    }
    if csrf {
        cookies.push(format!("gesso_csrf={CSRF}"));
        req = req.header("x-csrf-token", CSRF);
    }
    if !cookies.is_empty() {
        req = req.header(header::COOKIE, cookies.join("; "));
    }
    req.body(Body::from(body)).unwrap()
}

pub(super) async fn upload(env: &Env, cookie: &str, filename: &str, data: &[u8]) -> Reply {
    send(
        &env.app,
        upload_req(Some(cookie), true, filename, data, None),
    )
    .await
}

pub(super) fn get(path: &str, cookie: Option<&str>) -> Request<Body> {
    let mut req = Request::get(path);
    if let Some(c) = cookie {
        req = req.header(header::COOKIE, c);
    }
    req.body(Body::empty()).unwrap()
}

pub(super) fn delete(path: &str, cookie: &str) -> Request<Body> {
    Request::builder()
        .method("DELETE")
        .uri(path)
        .header(header::COOKIE, format!("{cookie}; gesso_csrf={CSRF}"))
        .header("x-csrf-token", CSRF)
        .body(Body::empty())
        .unwrap()
}

pub(super) fn png(w: u32, h: u32) -> Vec<u8> {
    encode_as(Kind::Png, &gradient(w, h))
}

pub(super) async fn media_rows(env: &Env) -> i64 {
    let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM media")
        .fetch_one(&env.pool)
        .await
        .unwrap();
    n
}

pub(super) fn files_under(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                out.extend(files_under(&p));
            } else {
                out.push(p);
            }
        }
    }
    out
}

// ------------------------------------------------------------- happy path

#[tokio::test]
async fn upload_stores_variants_and_serves_them_with_long_cache_headers() {
    let env = env().await;
    let r = upload(&env, &env.owner, "holiday photo.png", &png(1200, 600)).await;
    assert_eq!(
        r.status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&r.body)
    );
    let item = r.json();
    let id = item["id"].as_str().unwrap();
    assert_eq!(id.len(), 64);
    assert_eq!(item["mime"], "image/png");
    assert_eq!(
        (item["width"].as_i64(), item["height"].as_i64()),
        (Some(1200), Some(600))
    );
    assert_eq!(item["name"], "holiday photo.png");
    assert_eq!(item["src"], format!("/media/{id}.png"));
    let widths: Vec<i64> = item["variants"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["width"].as_i64().unwrap())
        .collect();
    assert_eq!(widths, [480, 960], "no 1600 variant for a 1200px image");
    assert_eq!(item["variants"][0]["src"], format!("/media/{id}-480.png"));
    assert_eq!(item["variants"][0]["height"], 240);

    // Original and variant are public and cacheable for a year.
    for (path, w) in [
        (format!("/media/{id}.png"), 1200),
        (format!("/media/{id}-480.png"), 480),
    ] {
        let f = send(&env.app, get(&path, None)).await;
        assert_eq!(f.status, StatusCode::OK, "{path}");
        assert_eq!(f.header("content-type"), "image/png");
        assert_eq!(
            f.header("cache-control"),
            "public, max-age=31536000, immutable"
        );
        assert_eq!(f.header("x-content-type-options"), "nosniff");
        assert_eq!(f.header("cross-origin-resource-policy"), "cross-origin");
        assert_eq!(f.header("content-length"), f.body.len().to_string());
        assert!(f.headers.get("set-cookie").is_none());
        let img = image::load_from_memory(&f.body).unwrap();
        assert_eq!(img.width(), w);
    }
    // The 1600 variant does not exist.
    let none = send(&env.app, get(&format!("/media/{id}-1600.png"), None)).await;
    assert_eq!(none.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn every_allowed_raster_type_uploads() {
    let env = env().await;
    for (kind, ct, ext) in [
        (Kind::Jpeg, "image/jpeg", "jpg"),
        (Kind::Png, "image/png", "png"),
        (Kind::Webp, "image/webp", "webp"),
        (Kind::Gif, "image/gif", "gif"),
    ] {
        let data = encode_as(kind, &gradient(700, 300));
        // The client's file name lies about the type; it is never used.
        let r = upload(&env, &env.editor, "x.txt", &data).await;
        assert_eq!(r.status, StatusCode::CREATED, "{ct}");
        assert_eq!(r.json()["mime"], ct);
        let src = r.json()["src"].as_str().unwrap().to_owned();
        assert!(src.ends_with(&format!(".{ext}")), "{src}");
        let f = send(&env.app, get(&src, None)).await;
        assert_eq!(f.header("content-type"), ct);
    }
}

#[tokio::test]
async fn etag_gives_304_and_head_has_no_body() {
    let env = env().await;
    let r = upload(&env, &env.owner, "a.png", &png(100, 100)).await;
    let src = r.json()["src"].as_str().unwrap().to_owned();
    let first = send(&env.app, get(&src, None)).await;
    let etag = first.header("etag").to_owned();
    let cond = Request::get(&src)
        .header(header::IF_NONE_MATCH, &etag)
        .body(Body::empty())
        .unwrap();
    let r = send(&env.app, cond).await;
    assert_eq!(r.status, StatusCode::NOT_MODIFIED);
    assert!(r.body.is_empty());
    assert_eq!(
        r.header("cache-control"),
        "public, max-age=31536000, immutable"
    );
    let head = Request::head(&src).body(Body::empty()).unwrap();
    let r = send(&env.app, head).await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(r.body.is_empty());
}

#[tokio::test]
async fn parts_of_a_file_can_be_asked_for() {
    let env = env().await;
    let r = upload(&env, &env.owner, "a.png", &png(100, 100)).await;
    let src = r.json()["src"].as_str().unwrap().to_owned();
    let whole = send(&env.app, get(&src, None)).await;
    assert_eq!(whole.header("accept-ranges"), "bytes");
    let len = whole.body.len();
    let ask = |range: &str, if_range: &str| {
        Request::get(&src)
            .header(header::RANGE, range)
            .header(header::IF_RANGE, if_range)
            .body(Body::empty())
            .unwrap()
    };
    let etag = whole.header("etag").to_owned();
    let part = send(&env.app, ask("bytes=10-19", &etag)).await;
    assert_eq!(part.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(part.body, whole.body[10..20]);
    assert_eq!(part.header("content-range"), format!("bytes 10-19/{len}"));
    assert_eq!(part.header("content-length"), "10");
    // The file changed since the first part: start over.
    let restart = send(&env.app, ask("bytes=10-19", "\"old\"")).await;
    assert_eq!(restart.status, StatusCode::OK);
    assert_eq!(restart.body.len(), len);
    let beyond = send(&env.app, ask(&format!("bytes={len}-"), &etag)).await;
    assert_eq!(beyond.status, StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(beyond.header("content-range"), format!("bytes */{len}"));
}

#[tokio::test]
async fn a_published_svg_is_sent_compressed() {
    let public = tempfile::tempdir().unwrap();
    let env = env_with(|cfg| cfg.public_dir = Some(public.path().to_owned())).await;
    let shapes = r#"<rect width="4" height="4" fill="red"/>"#.repeat(60);
    let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg">{shapes}</svg>"#);
    let r = upload(&env, &env.owner, "a.svg", svg.as_bytes()).await;
    let src = r.json()["src"].as_str().unwrap().to_owned();
    let ask = || {
        Request::get(&src)
            .header(header::ACCEPT_ENCODING, "br")
            .body(Body::empty())
            .unwrap()
    };
    let plain = send(&env.app, ask()).await;
    assert!(!plain.headers.contains_key("content-encoding"));
    assert_eq!(plain.header("vary"), "Accept-Encoding");

    let published = public.path().join(src.trim_start_matches('/'));
    std::fs::create_dir_all(published.parent().unwrap()).unwrap();
    std::fs::write(&published, &plain.body).unwrap();
    let copy = compress(&plain.body, Coding::Br, 9).unwrap();
    std::fs::write(crate::site::beside(&published, Coding::Br), &copy).unwrap();
    let packed = send(&env.app, ask()).await;
    assert_eq!(packed.header("content-encoding"), "br");
    assert_eq!(packed.body, copy);
    assert_ne!(packed.header("etag"), plain.header("etag"));
    assert_eq!(
        packed.header("content-security-policy"),
        plain.header("content-security-policy")
    );
}

#[tokio::test]
async fn duplicate_upload_is_idempotent() {
    let env = env().await;
    let data = png(800, 400);
    let a = upload(&env, &env.owner, "one.png", &data).await;
    let b = upload(&env, &env.editor, "two.png", &data).await;
    assert_eq!(a.status, StatusCode::CREATED);
    assert_eq!(b.status, StatusCode::OK);
    assert_eq!(a.json()["id"], b.json()["id"]);
    assert_eq!(
        b.json()["name"],
        "one.png",
        "the first upload's row is kept"
    );
    assert_eq!(media_rows(&env).await, 1);
    let audit = gesso_db::audit::recent(&env.pool, 10).await.unwrap();
    assert_eq!(
        audit.iter().filter(|e| e.event == "media.upload").count(),
        1
    );
}

#[tokio::test]
async fn files_on_disk_are_hash_named_in_a_shard_directory() {
    let env = env().await;
    let r = upload(&env, &env.owner, "../../etc/passwd.png", &png(1000, 500)).await;
    let id = r.json()["id"].as_str().unwrap().to_owned();
    assert_eq!(
        r.json()["name"],
        "passwd.png",
        "only a display name, never a path"
    );
    let root = env.dir.path().join("media");
    let mut names: Vec<_> = files_under(&root)
        .iter()
        .map(|p| {
            p.strip_prefix(&root)
                .unwrap()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    let shard = &id[..2];
    assert_eq!(
        names,
        [
            format!("{shard}/{id}-480.png"),
            format!("{shard}/{id}-960.png"),
            format!("{shard}/{id}.png"),
            format!("{shard}/{id}.webp"),
        ],
        "no temp files left behind"
    );
}

// ----------------------------------------------------------------- roles

#[tokio::test]
async fn usage_finds_draft_and_published_paths_and_caps_results() {
    use gesso_core::content::{new_id, Node, Page, Site};
    use serde_json::json;

    let env = env().await;
    let item = upload(&env, &env.owner, "a.png", &png(1000, 50))
        .await
        .json();
    let path = format!("/api/editor/media/{}/usage", item["id"].as_str().unwrap());
    assert_eq!(
        send(&env.app, get(&path, None)).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        send(&env.app, get(&path, Some(&env.viewer))).await.status,
        StatusCode::OK
    );
    assert_eq!(
        send(&env.app, get(&path, Some(&env.editor))).await.json(),
        json!({"pages": [], "places": [], "versions": 0, "more": false})
    );
    let missing = format!("/api/editor/media/{}/usage", "0".repeat(64));
    assert_eq!(
        send(&env.app, get(&missing, Some(&env.editor)))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    let site = gesso_db::sites::create(
        &env.pool,
        Site {
            id: new_id(),
            name: "Example".into(),
            domain: "example.test".into(),
            settings: Default::default(),
            created_at: 0,
        },
    )
    .await
    .unwrap();
    let mut page = Page {
        id: new_id(),
        site_id: site.id,
        slug: "a".into(),
        title: "Example".into(),
        tree: Node {
            id: new_id(),
            kind: "image".into(),
            style: Default::default(),
            text: Some(item["src"].as_str().unwrap().into()),
            binding: None,
            children: vec![],
        },
        seo: Default::default(),
        updated_at: 0,
    };
    gesso_db::pages::create(&env.pool, page.clone())
        .await
        .unwrap();
    gesso_db::published::publish_page(&env.pool, &page.id)
        .await
        .unwrap();
    page.tree.text = Some(format!("{}.other", item["src"].as_str().unwrap()));
    gesso_db::pages::update(&env.pool, &page).await.unwrap();
    let published_id = page.id.clone();

    page.id = new_id();
    page.slug = "b".into();
    assert!(item["variants"][0]["src"].is_string());
    page.seo.insert(
        "import_props".into(),
        json!({"image": {"variants": [item["variants"][0].clone()]}}),
    );
    gesso_db::pages::create(&env.pool, page.clone())
        .await
        .unwrap();
    assert_eq!(
        send(&env.app, get(&path, Some(&env.editor))).await.json(),
        json!({"pages": [
            {"id": published_id, "title": "Example", "draft": false, "published": true},
            {"id": page.id, "title": "Example", "draft": true, "published": false}
        ], "places": [], "versions": 1, "more": false})
    );
    for index in 0..49 {
        page.id = new_id();
        page.slug = format!("c{index:02}");
        gesso_db::pages::create(&env.pool, page.clone())
            .await
            .unwrap();
    }
    let result = send(&env.app, get(&path, Some(&env.editor))).await.json();
    assert_eq!(result["pages"].as_array().unwrap().len(), 50);
    assert_eq!(result["more"], true);
}

#[tokio::test]
async fn only_editors_and_owners_can_upload() {
    let env = env().await;
    let data = png(50, 50);
    // Anonymous: 401 (CSRF is satisfied, so this is the guard speaking).
    let anon = send(&env.app, upload_req(None, true, "a.png", &data, None)).await;
    assert_eq!(anon.status, StatusCode::UNAUTHORIZED);
    let viewer = upload(&env, &env.viewer, "a.png", &data).await;
    assert_eq!(viewer.status, StatusCode::FORBIDDEN);
    assert_eq!(media_rows(&env).await, 0);
    assert_eq!(
        upload(&env, &env.editor, "a.png", &data).await.status,
        StatusCode::CREATED
    );
    assert_eq!(
        upload(&env, &env.owner, "b.png", &png(51, 50)).await.status,
        StatusCode::CREATED
    );
}

#[tokio::test]
async fn upload_needs_the_csrf_token() {
    let env = env().await;
    let r = send(
        &env.app,
        upload_req(Some(&env.owner), false, "a.png", &png(10, 10), None),
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(media_rows(&env).await, 0);
}

#[tokio::test]
async fn viewers_can_list_but_not_delete_and_anonymous_cannot_list() {
    let env = env().await;
    let r = upload(&env, &env.owner, "a.png", &png(60, 60)).await;
    let id = r.json()["id"].as_str().unwrap().to_owned();
    let list = send(&env.app, get("/api/editor/media", Some(&env.viewer))).await;
    assert_eq!(list.status, StatusCode::OK);
    assert_eq!(list.json()["items"].as_array().unwrap().len(), 1);
    assert_eq!(list.header("cache-control"), "no-store");
    let anon = send(&env.app, get("/api/editor/media", None)).await;
    assert_eq!(anon.status, StatusCode::UNAUTHORIZED);
    let del = send(
        &env.app,
        delete(&format!("/api/editor/media/{id}"), &env.viewer),
    )
    .await;
    assert_eq!(del.status, StatusCode::FORBIDDEN);
    assert_eq!(media_rows(&env).await, 1);
}

// ------------------------------------------------------------ rejections

#[tokio::test]
async fn disguised_files_are_rejected_whatever_their_name_says() {
    let env = env().await;
    let cases: [(&str, &[u8]); 4] = [
        (
            "evil.png",
            b"<!DOCTYPE html><html><script>alert(1)</script></html>",
        ),
        ("evil.jpg", b"<html><body onload=alert(1)></body></html>"),
        ("evil.gif", b"<script>alert(1)</script>"),
        ("evil.svg", b"MZ\x90\x00\x03\x00\x00\x00"),
    ];
    for (name, data) in cases {
        let r = upload(&env, &env.owner, name, data).await;
        assert_eq!(r.status, StatusCode::UNSUPPORTED_MEDIA_TYPE, "{name}");
    }
    // Judged as the document they start like, and refused with the reason.
    let documents: [(&str, &[u8]); 2] = [
        ("a.png", b"%PDF-1.7 not an image"),
        ("b.png", b"plain text pretending to be a picture"),
    ];
    for (name, data) in documents {
        let r = upload(&env, &env.owner, name, data).await;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{name}");
    }
    // Long enough to trigger the early (first 512 bytes) rejection path too.
    let mut long = b"<html>".to_vec();
    long.extend(std::iter::repeat_n(b'a', 4096));
    assert_eq!(
        upload(&env, &env.owner, "x.png", &long).await.status,
        StatusCode::UNSUPPORTED_MEDIA_TYPE
    );
    assert_eq!(media_rows(&env).await, 0);
    assert!(files_under(&env.dir.path().join("media")).is_empty());
}

#[tokio::test]
async fn polyglots_and_corrupt_images_are_unprocessable() {
    let env = env().await;
    // Starts like a GIF but is really script: sniffed GIF, fails to decode.
    let r = upload(
        &env,
        &env.owner,
        "x.gif",
        b"GIF89a/*<script>alert(1)</script>*/",
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    // A PNG whose body is cut off.
    let data = png(200, 200);
    let r = upload(&env, &env.owner, "x.png", &data[..data.len() / 2]).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    // Valid JPEG magic and nothing else.
    let r = upload(
        &env,
        &env.owner,
        "x.jpg",
        &[0xFF, 0xD8, 0xFF, 0xE0, 0, 0, 0, 0],
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(media_rows(&env).await, 0);
}

#[tokio::test]
async fn empty_file_and_missing_file_part_are_rejected() {
    let env = env().await;
    assert_eq!(
        upload(&env, &env.owner, "e.png", b"").await.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let (ct, body) = multipart(&[("alt", None, b"just text")]);
    let req = Request::builder()
        .method("POST")
        .uri("/api/editor/media")
        .header(header::CONTENT_TYPE, ct)
        .header(header::COOKIE, format!("{}; gesso_csrf={CSRF}", env.owner))
        .header("x-csrf-token", CSRF)
        .body(Body::from(body))
        .unwrap();
    assert_eq!(send(&env.app, req).await.status, StatusCode::BAD_REQUEST);
    // Not multipart at all.
    let req = Request::builder()
        .method("POST")
        .uri("/api/editor/media")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::COOKIE, format!("{}; gesso_csrf={CSRF}", env.owner))
        .header("x-csrf-token", CSRF)
        .body(Body::from("{}"))
        .unwrap();
    assert_eq!(send(&env.app, req).await.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn oversized_uploads_get_413_while_streaming() {
    let env = env_with(|c| {
        c.media_max_bytes = 4096;
        c.media_max_document_bytes = 4096;
        c.media_max_av_bytes = 4096;
    })
    .await;
    // Build the incoming file independently of our lossless upload optimizer.
    // The optimized gradient is small enough to fit under this limit.
    let mut file = std::io::Cursor::new(Vec::new());
    gradient(300, 300)
        .write_to(&mut file, image::ImageFormat::Png)
        .unwrap();
    let big = file.into_inner();
    assert!(big.len() > 4096);
    let r = upload(&env, &env.owner, "big.png", &big).await;
    assert_eq!(r.status, StatusCode::PAYLOAD_TOO_LARGE);
    // Declared up front: refused without reading the body.
    let mut req = upload_req(Some(&env.owner), true, "big.png", &big, None);
    req.headers_mut().insert(
        header::CONTENT_LENGTH,
        (4096 + super::BODY_OVERHEAD + 1)
            .to_string()
            .parse()
            .unwrap(),
    );
    assert_eq!(
        send(&env.app, req).await.status,
        StatusCode::PAYLOAD_TOO_LARGE
    );
    // Far beyond the route's body limit, with no declared length: cut off mid-stream.
    let huge = vec![0x89u8; 1 << 20];
    let r = upload(&env, &env.owner, "huge.png", &huge).await;
    assert_eq!(r.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(media_rows(&env).await, 0);
    // Under the cap still works.
    assert_eq!(
        upload(&env, &env.owner, "ok.png", &png(20, 20))
            .await
            .status,
        StatusCode::CREATED
    );
}

#[tokio::test]
async fn pixel_bombs_are_rejected_before_decoding() {
    let env = env().await;
    // A 1 KiB PNG whose header claims 60000 x 60000 pixels.
    let bomb = png_claiming(60_000, 60_000);
    let r = upload(&env, &env.owner, "bomb.png", &bomb).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(media_rows(&env).await, 0);

    let tight = env_with(|c| c.media_max_pixels = 10_000).await;
    assert_eq!(
        upload(&tight, &tight.owner, "a.png", &png(200, 200))
            .await
            .status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        upload(&tight, &tight.owner, "a.png", &png(90, 90))
            .await
            .status,
        StatusCode::CREATED
    );
}

#[tokio::test]
async fn alt_text_is_stored_trimmed_and_capped() {
    let env = env().await;
    let r = send(
        &env.app,
        upload_req(
            Some(&env.owner),
            true,
            "a.png",
            &png(30, 30),
            Some("  A red door \u{7} "),
        ),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED);
    assert_eq!(r.json()["alt"], "A red door");
    let long = "x".repeat(301);
    let r = send(
        &env.app,
        upload_req(Some(&env.owner), true, "b.png", &png(31, 30), Some(&long)),
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(media_rows(&env).await, 1);
}

// ------------------------------------------------------------------ SVG

#[tokio::test]
async fn svg_is_sanitized_and_served_inert() {
    let env = env().await;
    let evil = br##"<?xml version="1.0"?>
<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20" onload="alert(1)">
  <script>alert(2)</script>
  <foreignObject><iframe src="javascript:alert(3)"/></foreignObject>
  <a href="javascript:alert(4)"><rect width="10" height="10" fill="red" onclick="alert(5)"/></a>
  <use xlink:href="https://evil.test/x.svg#a"/>
  <circle cx="5" cy="5" r="4" fill="blue"/>
</svg>"##;
    let r = upload(&env, &env.owner, "logo.svg", evil).await;
    assert_eq!(
        r.status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&r.body)
    );
    let item = r.json();
    assert_eq!(item["mime"], "image/svg+xml");
    assert_eq!(
        (item["width"].as_i64(), item["height"].as_i64()),
        (Some(40), Some(20))
    );
    assert_eq!(item["variants"].as_array().unwrap().len(), 0);

    let f = send(&env.app, get(item["src"].as_str().unwrap(), None)).await;
    assert_eq!(f.status, StatusCode::OK);
    assert_eq!(f.header("content-type"), "image/svg+xml");
    assert_eq!(
        f.header("content-security-policy"),
        "default-src 'none'; style-src 'unsafe-inline'; sandbox"
    );
    assert_eq!(f.header("x-content-type-options"), "nosniff");
    assert!(f.header("content-disposition").starts_with("attachment;"));
    let body = String::from_utf8(f.body).unwrap();
    for gone in [
        "script",
        "alert",
        "foreignObject",
        "iframe",
        "javascript",
        "evil.test",
        "onload",
        "onclick",
        "<a",
    ] {
        assert!(!body.contains(gone), "{gone} survived: {body}");
    }
    // The `<a>` wrapper (and so its `<rect>`) is dropped; the circle stays.
    assert!(body.contains("<circle") && !body.contains("<rect"));
    // The stored file is the sanitized one, not the upload.
    let stored = files_under(&env.dir.path().join("media"));
    assert_eq!(stored.len(), 1);
    assert!(!std::fs::read_to_string(&stored[0])
        .unwrap()
        .contains("alert"));
}

#[tokio::test]
async fn svg_with_doctype_or_html_is_rejected() {
    let env = env().await;
    let xxe = br#"<?xml version="1.0"?><!DOCTYPE svg [<!ENTITY x SYSTEM "file:///etc/passwd">]><svg xmlns="http://www.w3.org/2000/svg"><text>&x;</text></svg>"#;
    assert_eq!(
        upload(&env, &env.owner, "a.svg", xxe).await.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let html = b"<?xml version=\"1.0\"?><html xmlns=\"http://www.w3.org/1999/xhtml\"><script>alert(1)</script></html>";
    assert_eq!(
        upload(&env, &env.owner, "a.svg", html).await.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(media_rows(&env).await, 0);
}

#[tokio::test]
async fn non_svg_media_does_not_get_the_svg_csp() {
    let env = env().await;
    let r = upload(&env, &env.owner, "a.png", &png(20, 20)).await;
    let f = send(&env.app, get(r.json()["src"].as_str().unwrap(), None)).await;
    assert!(!f.header("content-security-policy").contains("sandbox"));
    assert!(f.headers.get("content-disposition").is_none());
}

// ------------------------------------------------------------- metadata

#[tokio::test]
async fn stored_files_carry_no_exif_or_gps() {
    let env = env().await;
    // JPEG with an EXIF APP1 segment holding GPS text, spliced after SOI.
    let base = encode_as(Kind::Jpeg, &gradient(1000, 500));
    let mut tiff = b"MM\0\x2A\0\0\0\x08\0\0\0\0\0\0".to_vec();
    tiff.extend_from_slice(b"GPSLatitude=51.5007N GPSLongitude=0.1246W");
    let mut seg = vec![0xFF, 0xE1];
    seg.extend_from_slice(&u16::try_from(2 + 6 + tiff.len()).unwrap().to_be_bytes());
    seg.extend_from_slice(b"Exif\0\0");
    seg.extend_from_slice(&tiff);
    let mut jpeg = base[..2].to_vec();
    jpeg.extend_from_slice(&seg);
    jpeg.extend_from_slice(&base[2..]);
    assert!(jpeg.windows(11).any(|w| w == b"GPSLatitude"));

    let r = upload(&env, &env.owner, "gps.jpg", &jpeg).await;
    assert_eq!(r.status, StatusCode::CREATED);
    let files = files_under(&env.dir.path().join("media"));
    assert_eq!(
        files.len(),
        6,
        "the photo and its WebP, each in three sizes"
    );
    for f in files {
        let bytes = std::fs::read(&f).unwrap();
        for needle in [&b"Exif"[..], b"GPSLatitude", b"51.5007"] {
            assert!(!bytes.windows(needle.len()).any(|w| w == needle), "{f:?}");
        }
    }
}

// ----------------------------------------------------- serving: safety

#[tokio::test]
async fn path_traversal_and_odd_names_never_reach_the_filesystem() {
    let env = env().await;
    // A real secret next to the media dir that a traversal would hit.
    std::fs::write(env.dir.path().join("secret.txt"), "top secret").unwrap();
    let r = upload(&env, &env.owner, "a.png", &png(30, 30)).await;
    let id = r.json()["id"].as_str().unwrap().to_owned();
    let bad = [
        "/media/../secret.txt".to_owned(),
        "/media/..%2Fsecret.txt".to_owned(),
        "/media/%2e%2e%2fsecret.txt".to_owned(),
        "/media/%2e%2e/%2e%2e/secret.txt".to_owned(),
        "/media/..%5Csecret.txt".to_owned(),
        "/media/%2Fetc%2Fpasswd".to_owned(),
        "/media//etc/passwd".to_owned(),
        format!("/media/{id}.png%00.html"),
        format!("/media/{}/{id}.png", &id[..2]),
        format!("/media/..%2F{id}.png"),
        format!("/media/{id}.PNG"),
        format!("/media/{id}.html"),
        format!("/media/{id}-481.png"),
        format!("/media/{}.png", &id[..63]),
        "/media/".to_owned(),
        "/media/gesso.db".to_owned(),
    ];
    for path in &bad {
        let res = send(&env.app, get(path, None)).await;
        assert!(
            matches!(res.status, StatusCode::NOT_FOUND | StatusCode::BAD_REQUEST),
            "{path} -> {}",
            res.status
        );
        assert!(
            !String::from_utf8_lossy(&res.body).contains("top secret"),
            "{path}"
        );
    }
    // Sanity: the valid name still works.
    assert_eq!(
        send(&env.app, get(&format!("/media/{id}.png"), None))
            .await
            .status,
        StatusCode::OK
    );
}

#[tokio::test]
async fn a_valid_name_with_the_wrong_extension_is_not_found() {
    let env = env().await;
    let r = upload(&env, &env.owner, "a.png", &png(30, 30)).await;
    let id = r.json()["id"].as_str().unwrap().to_owned();
    for ext in ["jpg", "gif", "svg"] {
        let res = send(&env.app, get(&format!("/media/{id}.{ext}"), None)).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{ext}");
    }
    let webp = send(&env.app, get(&format!("/media/{id}.webp"), None)).await;
    assert!(
        matches!(webp.status, StatusCode::OK | StatusCode::NOT_FOUND),
        "WebP sidecar is omitted when it is not smaller than the PNG, got {}",
        webp.status
    );
}

#[tokio::test]
async fn photos_uploaded_earlier_get_webp_versions_later() {
    let env = env().await;
    let mut ids = Vec::new();
    for w in [700, 701] {
        let photo = encode_as(Kind::Jpeg, &gradient(w, 500));
        let r = upload(&env, &env.owner, "a.jpg", &photo).await;
        ids.push(r.json()["id"].as_str().unwrap().to_owned());
    }
    let shard = |id: &str| env.dir.path().join("media").join(&id[..2]);
    let webp: Vec<_> = ids
        .iter()
        .flat_map(|id| [format!("{id}.webp"), format!("{id}-480.webp")].map(|n| shard(id).join(n)))
        .collect();
    assert!(webp.iter().all(|f| f.exists()), "new uploads have them");
    // As an older version left it: one photo is damaged, too.
    for f in &webp {
        std::fs::remove_file(f).unwrap();
    }
    std::fs::write(shard(&ids[0]).join(format!("{}.jpg", ids[0])), b"broken").unwrap();
    for id in &ids {
        sqlx::query("INSERT INTO media_without_webp VALUES (?)")
            .bind(id)
            .execute(&env.pool)
            .await
            .unwrap();
    }
    assert_eq!(super::webp::catch_up(&env.state).await, 1);
    assert_eq!(
        webp.iter().map(|f| f.exists()).collect::<Vec<_>>(),
        [false, false, true, true]
    );
    assert_eq!(super::webp::catch_up(&env.state).await, 0, "done once");
}

// ------------------------------------------------------- list & delete

#[tokio::test]
async fn list_is_paginated_newest_first() {
    let env = env().await;
    let mut ids = Vec::new();
    for w in [20, 21, 22] {
        let r = upload(&env, &env.owner, "a.png", &png(w, 10)).await;
        ids.push(r.json()["id"].as_str().unwrap().to_owned());
        tokio::time::sleep(std::time::Duration::from_millis(2)).await;
    }
    let p1 = send(
        &env.app,
        get("/api/editor/media?limit=2", Some(&env.viewer)),
    )
    .await
    .json();
    assert_eq!(p1["items"].as_array().unwrap().len(), 2);
    assert_eq!(p1["items"][0]["id"], ids[2]);
    let next = p1["next"].as_str().unwrap().to_owned();
    let p2 = send(
        &env.app,
        get(
            &format!("/api/editor/media?limit=2&before={next}"),
            Some(&env.viewer),
        ),
    )
    .await
    .json();
    assert_eq!(p2["items"].as_array().unwrap().len(), 1);
    assert_eq!(p2["items"][0]["id"], ids[0]);
    assert!(p2["next"].is_null());
    let bad = send(
        &env.app,
        get("/api/editor/media?before=nonsense", Some(&env.viewer)),
    )
    .await;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn delete_removes_rows_and_files() {
    let env = env().await;
    let r = upload(&env, &env.editor, "a.png", &png(1000, 500)).await;
    let id = r.json()["id"].as_str().unwrap().to_owned();
    let keep = upload(&env, &env.editor, "b.png", &png(300, 200))
        .await
        .json();
    assert_eq!(
        files_under(&env.dir.path().join("media")).len(),
        6,
        "webp sidecars only when smaller than the PNG fallback"
    );

    let del = send(
        &env.app,
        delete(&format!("/api/editor/media/{id}"), &env.editor),
    )
    .await;
    assert_eq!(del.status, StatusCode::NO_CONTENT);
    assert_eq!(media_rows(&env).await, 1);
    let (variants,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM media_variants")
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(variants, 0, "the other image has no variants");
    for path in [
        format!("/media/{id}.png"),
        format!("/media/{id}.webp"),
        format!("/media/{id}-480.png"),
        format!("/media/{id}-480.webp"),
        format!("/media/{id}-960.png"),
        format!("/media/{id}-960.webp"),
    ] {
        assert_eq!(
            send(&env.app, get(&path, None)).await.status,
            StatusCode::NOT_FOUND,
            "{path}"
        );
    }
    assert_eq!(files_under(&env.dir.path().join("media")).len(), 2);
    assert_eq!(
        send(&env.app, get(keep["src"].as_str().unwrap(), None))
            .await
            .status,
        StatusCode::OK
    );
    // Gone means gone; junk ids are just 404.
    assert_eq!(
        send(
            &env.app,
            delete(&format!("/api/editor/media/{id}"), &env.owner)
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        send(
            &env.app,
            delete("/api/editor/media/..%2F..%2Fetc", &env.owner)
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );
    let audit = gesso_db::audit::recent(&env.pool, 10).await.unwrap();
    assert!(audit
        .iter()
        .any(|e| e.event == "media.delete" && e.subject.as_deref() == Some(&id)));
    // Re-uploading the same bytes after delete works and recreates the files.
    let again = upload(&env, &env.owner, "a.png", &png(1000, 500)).await;
    assert_eq!(again.status, StatusCode::CREATED);
}

#[tokio::test]
async fn delete_needs_csrf() {
    let env = env().await;
    let r = upload(&env, &env.owner, "a.png", &png(30, 30)).await;
    let id = r.json()["id"].as_str().unwrap().to_owned();
    let req = Request::builder()
        .method("DELETE")
        .uri(format!("/api/editor/media/{id}"))
        .header(header::COOKIE, &env.owner)
        .body(Body::empty())
        .unwrap();
    assert_eq!(send(&env.app, req).await.status, StatusCode::FORBIDDEN);
    assert_eq!(media_rows(&env).await, 1);
}

#[tokio::test]
async fn delete_refuses_media_still_on_a_page_unless_forced() {
    let env = env().await;
    let r = upload(&env, &env.editor, "a.png", &png(40, 40)).await;
    let id = r.json()["id"].as_str().unwrap().to_owned();
    let site = gesso_db::sites::create(
        &env.pool,
        gesso_core::content::Site {
            id: gesso_core::content::new_id(),
            name: "Acme".into(),
            domain: "acme.test".into(),
            settings: serde_json::Map::new(),
            created_at: 0,
        },
    )
    .await
    .unwrap();
    let tree = gesso_core::content::Node {
        id: gesso_core::content::new_id(),
        kind: "root".into(),
        style: serde_json::Map::new(),
        text: Some(format!("/media/{id}.png")),
        binding: None,
        children: vec![],
    };
    gesso_db::pages::create(
        &env.pool,
        gesso_core::content::Page {
            id: gesso_core::content::new_id(),
            site_id: site.id,
            slug: "photo".into(),
            title: "Photo".into(),
            tree,
            seo: serde_json::Map::new(),
            updated_at: 0,
        },
    )
    .await
    .unwrap();
    let blocked = send(
        &env.app,
        delete(&format!("/api/editor/media/{id}"), &env.editor),
    )
    .await;
    assert_eq!(blocked.status, StatusCode::CONFLICT);
    assert_eq!(blocked.json()["error"], "in_use");
    assert_eq!(blocked.json()["pages"][0]["slug"], "photo");
    assert_eq!(media_rows(&env).await, 1);
    let forced = send(
        &env.app,
        delete(&format!("/api/editor/media/{id}?force=1"), &env.editor),
    )
    .await;
    assert_eq!(forced.status, StatusCode::NO_CONTENT);
    assert_eq!(media_rows(&env).await, 0);
}

#[tokio::test]
async fn delete_refuses_media_still_on_a_trashed_page() {
    let env = env().await;
    let r = upload(&env, &env.editor, "a.png", &png(40, 40)).await;
    let id = r.json()["id"].as_str().unwrap().to_owned();
    let site = gesso_db::sites::create(
        &env.pool,
        gesso_core::content::Site {
            id: gesso_core::content::new_id(),
            name: "Acme".into(),
            domain: "acme.test".into(),
            settings: serde_json::Map::new(),
            created_at: 0,
        },
    )
    .await
    .unwrap();
    let tree = gesso_core::content::Node {
        id: gesso_core::content::new_id(),
        kind: "root".into(),
        style: serde_json::Map::new(),
        text: Some(format!("/media/{id}.png")),
        binding: None,
        children: vec![],
    };
    let page = gesso_db::pages::create(
        &env.pool,
        gesso_core::content::Page {
            id: gesso_core::content::new_id(),
            site_id: site.id,
            slug: "photo".into(),
            title: "Photo".into(),
            tree,
            seo: serde_json::Map::new(),
            updated_at: 0,
        },
    )
    .await
    .unwrap();
    gesso_db::pages::trash(&env.pool, &page.id).await.unwrap();
    let blocked = send(
        &env.app,
        delete(&format!("/api/editor/media/{id}"), &env.editor),
    )
    .await;
    assert_eq!(blocked.status, StatusCode::CONFLICT);
    assert_eq!(blocked.json()["error"], "in_use");
    assert_eq!(blocked.json()["pages"][0]["slug"], "photo");
    assert_eq!(media_rows(&env).await, 1);
}

/// A request body that records whether anyone polled it, then either ends
/// at once or never produces data.
struct Probe {
    polled: std::sync::Arc<std::sync::atomic::AtomicBool>,
    hang: bool,
}

impl axum::body::HttpBody for Probe {
    type Data = axum::body::Bytes;
    type Error = std::convert::Infallible;

    fn poll_frame(
        self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Result<hyper::body::Frame<Self::Data>, Self::Error>>> {
        self.polled.store(true, std::sync::atomic::Ordering::SeqCst);
        if self.hang {
            std::task::Poll::Pending
        } else {
            std::task::Poll::Ready(None)
        }
    }
}

#[tokio::test]
async fn saturated_uploads_get_503_without_reading_the_body() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    let env = env_with(|c| c.media_max_uploads = 1).await;

    // First upload takes the only slot and then stalls mid-body.
    let first_polled = Arc::new(AtomicBool::new(false));
    let mut slow = upload_req(Some(&env.owner), true, "a.png", &png(10, 10), None);
    *slow.body_mut() = Body::new(Probe {
        polled: first_polled.clone(),
        hang: true,
    });
    let app = env.app.clone();
    let held = tokio::spawn(async move { app.oneshot(slow).await });
    while !first_polled.load(Ordering::SeqCst) {
        tokio::task::yield_now().await;
    }

    let second_polled = Arc::new(AtomicBool::new(false));
    let mut req = upload_req(Some(&env.owner), true, "b.png", &png(10, 10), None);
    *req.body_mut() = Body::new(Probe {
        polled: second_polled.clone(),
        hang: false,
    });
    let r = send(&env.app, req).await;
    assert_eq!(r.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(r.header("retry-after"), "1");
    assert_eq!(r.json()["error"], "busy");
    assert!(
        !second_polled.load(Ordering::SeqCst),
        "the body must not be read"
    );

    // Releasing the slot (client gone) lets uploads through again.
    held.abort();
    let _ = held.await;
    let r = upload(&env, &env.owner, "c.png", &png(40, 20)).await;
    assert_eq!(r.status, StatusCode::CREATED);
}

#[tokio::test]
async fn upload_spool_files_do_not_linger() {
    let env = env().await;
    let first = upload(&env, &env.owner, "a.png", &png(30, 30)).await;
    assert_eq!(first.status, StatusCode::CREATED);
    // A duplicate (skips decoding) and a rejected upload clean up too.
    let _ = upload(&env, &env.owner, "a.png", &png(30, 30)).await;
    let _ = upload(&env, &env.owner, "x.png", b"not an image at all").await;
    let left = std::fs::read_dir(env.dir.path().join("uploads"))
        .unwrap()
        .count();
    assert_eq!(left, 0);
}

// ------------------------------------------ cancellation and memory budget

async fn wait_for(what: &str, cond: impl Fn() -> bool) {
    for _ in 0..1000 {
        if cond() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("timed out waiting for {what}");
}

/// Start an upload in the background and cancel-able via `abort`.
fn spawn_upload(env: &Env, name: &str, data: &[u8]) -> tokio::task::JoinHandle<Reply> {
    let app = env.app.clone();
    let req = upload_req(Some(&env.owner), true, name, data, None);
    tokio::spawn(async move { send(&app, req).await })
}

#[tokio::test]
async fn cancelled_upload_keeps_its_upload_slot_until_the_decode_ends() {
    let env = env_with(|c| c.media_max_uploads = 1).await;
    env.media.gate.close();
    let first = spawn_upload(&env, "a.png", &png(40, 40));
    wait_for("the decode to start", || env.media.gate.started() == 1).await;

    // The client goes away (or the 30 s timeout fires) mid-decode.
    first.abort();
    let _ = first.await;

    // The job is still running, so the slot is still taken.
    let r = upload(&env, &env.owner, "b.png", &png(41, 41)).await;
    assert_eq!(r.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(env.media.gate.started(), 1);

    // Once the job ends, the slot comes back.
    env.media.gate.open();
    let media = env.media.clone();
    wait_for("the slot to be freed", || {
        media.uploads.available_permits() == 1
    })
    .await;
    let r = upload(&env, &env.owner, "c.png", &png(42, 42)).await;
    assert_eq!(r.status, StatusCode::CREATED);
}

#[tokio::test]
async fn cancelled_upload_keeps_its_cpu_permit_until_the_decode_ends() {
    let env = env_custom(
        |c| c.media_max_uploads = 8,
        |m| m.cpu = std::sync::Arc::new(tokio::sync::Semaphore::new(1)),
    )
    .await;
    env.media.gate.close();
    let first = spawn_upload(&env, "a.png", &png(40, 40));
    wait_for("the decode to start", || env.media.gate.started() == 1).await;
    first.abort();
    let _ = first.await;

    // A second upload has a free slot but must wait for the CPU permit.
    let second = spawn_upload(&env, "b.png", &png(41, 41));
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(!second.is_finished(), "must wait while the job still runs");
    assert_eq!(env.media.gate.started(), 1, "no second concurrent decode");

    env.media.gate.open();
    let r = second.await.unwrap();
    assert_eq!(r.status, StatusCode::CREATED);
    assert_eq!(env.media.gate.started(), 2);
}

#[tokio::test]
async fn memory_budget_is_weighted_by_pixels_and_held_by_the_job() {
    // The budget fits exactly one such decode.
    let large = png(1000, 1000);
    let cost = super::decode_cost(1000 * 1000, large.len() as u64);
    let env = env_with(|c| c.media_memory_mib = Some(cost + 1)).await;
    env.media.gate.close();
    let first = spawn_upload(&env, "a.png", &large);
    wait_for("the decode to start", || env.media.gate.started() == 1).await;
    first.abort();
    let _ = first.await;

    // Even cancelled, the first decode still holds its share, so a second
    // big image waits...
    let second = spawn_upload(&env, "b.png", &png(1000, 999));
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(!second.is_finished());
    assert_eq!(env.media.gate.started(), 1);
    // ...until the first job ends and returns its share.
    env.media.gate.open();
    let r = second.await.unwrap();
    assert_eq!(r.status, StatusCode::CREATED);
    assert_eq!(env.media.memory.available_permits(), (cost + 1) as usize);
}

#[tokio::test]
async fn an_image_larger_than_the_whole_memory_budget_is_refused() {
    let env = env_with(|c| c.media_memory_mib = Some(4)).await;
    // 1000x1000 would need more than the 4 MiB budget: never fits, no waiting.
    let r = upload(&env, &env.owner, "big.png", &png(1000, 1000)).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(media_rows(&env).await, 0);
    assert!(files_under(&env.dir.path().join("media")).is_empty());
    // Small images are fine, and the budget is whole again afterwards.
    let r = upload(&env, &env.owner, "ok.png", &png(100, 100)).await;
    assert_eq!(r.status, StatusCode::CREATED);
    assert_eq!(env.media.memory.available_permits(), 4);
}

#[test]
fn the_cost_grows_with_the_pixels_and_the_file_and_is_clamped() {
    use super::decode_cost;
    assert_eq!(decode_cost(1, 1), 1);
    assert!(decode_cost(24_000_000, 1) > decode_cost(16_000_000, 1));
    assert!(decode_cost(4_000_000, 12_000_000) > decode_cost(4_000_000, 1_000_000));
    assert_eq!(decode_cost(u64::MAX, u64::MAX), u32::MAX);
}

/// A small server takes what a large one does, one after the other.
#[tokio::test]
async fn an_image_larger_than_a_budget_nobody_chose_is_decoded_alone() {
    let mut config = crate::config::test_config();
    config.media_memory_mib = None;
    config.media_max_pixels = 200_000_000;
    let media = super::Media::new(&config);
    let total = media.memory_total;
    assert_eq!(media.share(total + 1), Some(total));
    assert_eq!(media.share(1), Some(1));
    config.media_memory_mib = Some(total);
    assert_eq!(super::Media::new(&config).share(total + 1), None);

    let env = env_custom(
        |c| c.media_memory_mib = None,
        |m| {
            m.memory_total = 4;
            m.memory = std::sync::Arc::new(tokio::sync::Semaphore::new(4));
        },
    )
    .await;
    env.media.gate.close();
    let large = spawn_upload(&env, "large.png", &png(1000, 1000));
    wait_for("the decode to start", || env.media.gate.started() == 1).await;
    let small = spawn_upload(&env, "small.png", &png(40, 40));
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(env.media.gate.started(), 1, "it has all of the memory");
    env.media.gate.open();
    for upload in [large, small] {
        assert_eq!(upload.await.unwrap().status, StatusCode::CREATED);
    }
    assert_eq!(env.media.memory.available_permits(), 4);
}

// ------------------------------------------------------------ animated GIFs

fn gif_frames(frames: u8, w: u32, h: u32) -> Vec<u8> {
    use image::codecs::gif::{GifEncoder, Repeat};
    let mut out = Vec::new();
    {
        let mut enc = GifEncoder::new_with_speed(&mut out, 30);
        enc.set_repeat(Repeat::Infinite).unwrap();
        for i in 0..frames {
            let px = image::Rgba([i * 80, 20, 90, 255]);
            enc.encode_frame(image::Frame::new(image::RgbaImage::from_pixel(w, h, px)))
                .unwrap();
        }
    }
    out
}

fn frame_count(bytes: &[u8]) -> usize {
    use image::AnimationDecoder;
    image::codecs::gif::GifDecoder::new(std::io::Cursor::new(bytes))
        .unwrap()
        .into_frames()
        .count()
}

#[tokio::test]
async fn animated_gifs_have_no_variants_and_the_original_keeps_its_frames() {
    let env = env().await;
    let r = upload(&env, &env.owner, "anim.gif", &gif_frames(2, 1000, 20)).await;
    assert_eq!(r.status, StatusCode::CREATED);
    let item = r.json();
    assert_eq!(item["variants"].as_array().unwrap().len(), 0);
    let id = item["id"].as_str().unwrap();
    let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM media_variants")
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(n, 0);
    // Only the original file exists, and it still has both frames.
    let files = files_under(&env.dir.path().join("media"));
    assert_eq!(files.len(), 1, "{files:?}");
    let original = send(&env.app, get(item["src"].as_str().unwrap(), None)).await;
    assert_eq!(original.status, StatusCode::OK);
    assert_eq!(frame_count(&original.body), 2);
    let missing = send(&env.app, get(&format!("/media/{id}-480.gif"), None)).await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    // The list does not offer variants either.
    let list = send(&env.app, get("/api/editor/media", Some(&env.viewer)))
        .await
        .json();
    assert_eq!(list["items"][0]["variants"].as_array().unwrap().len(), 0);

    // A single-frame GIF of the same size still gets its variants.
    let r = upload(&env, &env.owner, "still.gif", &gif_frames(1, 1000, 20)).await;
    assert_eq!(r.json()["variants"].as_array().unwrap().len(), 2);
}

// ------------------------------------------------------------- list paging

#[tokio::test]
async fn limit_200_still_returns_a_next_cursor_when_there_are_more_rows() {
    use gesso_db::media::{insert, NewMedia};
    let env = env().await;
    for n in 0..201u32 {
        let id = format!("{n:064x}");
        insert(
            &env.pool,
            &NewMedia {
                id: &id,
                kind: "image",
                mime: "image/png",
                duration_ms: None,
                ext: "png",
                bytes: 1,
                width: 1,
                height: 1,
                original_name: "a.png",
                alt: "",
                uploaded_by: None,
                variants: &[],
            },
        )
        .await
        .unwrap();
    }
    let p1 = send(
        &env.app,
        get("/api/editor/media?limit=200", Some(&env.viewer)),
    )
    .await
    .json();
    let first = p1["items"].as_array().unwrap().len();
    assert!(first >= 199, "got {first}");
    let next = p1["next"].as_str().expect("a next cursor").to_owned();
    // Follow it: every row is seen exactly once.
    let p2 = send(
        &env.app,
        get(
            &format!("/api/editor/media?limit=200&before={next}"),
            Some(&env.viewer),
        ),
    )
    .await
    .json();
    assert_eq!(first + p2["items"].as_array().unwrap().len(), 201);
    assert!(p2["next"].is_null());
}

#[tokio::test]
async fn list_shows_each_rows_own_variants_ordered_by_width() {
    let env = env().await;
    let wide = upload(&env, &env.owner, "w.png", &png(1700, 20))
        .await
        .json();
    let mid = upload(&env, &env.owner, "m.png", &png(700, 20))
        .await
        .json();
    let small = upload(&env, &env.owner, "s.png", &png(100, 20))
        .await
        .json();
    let list = send(&env.app, get("/api/editor/media", Some(&env.viewer)))
        .await
        .json();
    let items = list["items"].as_array().unwrap();
    assert_eq!(items.len(), 3);
    let widths = |id: &Value| -> Vec<i64> {
        let it = items.iter().find(|i| i["id"] == *id).unwrap();
        it["variants"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v["width"].as_i64().unwrap())
            .collect()
    };
    assert_eq!(widths(&wide["id"]), [480, 960, 1600]);
    assert_eq!(widths(&mid["id"]), [480]);
    assert!(widths(&small["id"]).is_empty());
}

// ---------------------------------------------------------- failed writes

#[tokio::test]
async fn failed_insert_leaves_no_orphan_files() {
    let env = env().await;
    sqlx::query("ALTER TABLE media_variants RENAME TO media_variants_gone")
        .execute(&env.pool)
        .await
        .unwrap();
    let r = upload(&env, &env.owner, "big.png", &png(1000, 20)).await;
    assert_eq!(r.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(media_rows(&env).await, 0);
    let left = files_under(&env.dir.path().join("media"));
    assert!(left.is_empty(), "orphans: {left:?}");
}

// ------------------------------------------------- same-bytes races

fn sha_hex(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

const LOCAL: std::net::IpAddr = std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);

async fn audit_count(env: &Env, event: &str) -> i64 {
    let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM audit_log WHERE event = ?")
        .bind(event)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    n
}

async fn wait_for_audit(env: &Env, event: &str, n: i64) {
    for _ in 0..500 {
        if audit_count(env, event).await == n {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

/// What an upload hands to `commit_upload` after decoding.
fn decoded(data: &[u8]) -> (upload::UploadMeta, upload::Stored) {
    let meta = upload::UploadMeta {
        hash: sha_hex(data),
        name: "x.png".into(),
        alt: String::new(),
    };
    let image =
        upload::transform(Kind::Png, data.to_vec(), &super::raster::testkit::limits()).unwrap();
    (meta, upload::Stored::image(Kind::Png, image))
}

async fn signed_in(env: &Env, cookie: &str) -> SessionUser {
    let mut headers = axum::http::HeaderMap::new();
    headers.insert(header::COOKIE, cookie.parse().unwrap());
    let user = crate::auth::current_user(&env.state, &headers).await;
    user.unwrap()
}

/// Every file the row points at is on disk and served.
async fn assert_served(env: &Env, item: &Value) {
    let mut srcs = vec![item["src"].as_str().unwrap().to_owned()];
    for v in item["variants"].as_array().unwrap() {
        srcs.push(v["src"].as_str().unwrap().to_owned());
    }
    for src in srcs {
        let r = send(&env.app, get(&src, None)).await;
        assert_eq!(r.status, StatusCode::OK, "{src} must still be served");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failed_upload_cannot_delete_the_files_of_the_same_bytes_uploaded_by_b() {
    for round in 0..15u32 {
        let env = env().await;
        let data = png(1000, 20 + round);
        // A writes its files, then its insert is refused (signed out), then it
        // looks for a row and cleans up. B is a normal upload of the same bytes.
        let (meta, stored) = decoded(&data);
        let gone = SessionUser {
            session: None,
            ..signed_in(&env, &env.owner).await
        };
        let a = tokio::spawn(super::upload::commit_upload(
            env.state.clone(),
            meta,
            stored,
            gone,
            LOCAL,
        ));
        let b = spawn_upload(&env, "b.png", &data);
        let (a, b) = (a.await.unwrap(), b.await.unwrap());
        assert!(a.is_err(), "A must fail");
        assert_eq!(b.status, StatusCode::CREATED, "round {round}");
        assert_eq!(media_rows(&env).await, 1);
        assert_served(&env, &b.json()).await;
        assert_eq!(env.media.locks.len(), 0, "idle locks are dropped");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn delete_and_upload_of_the_same_bytes_never_leave_a_row_without_files() {
    for round in 0..15u32 {
        let env = env().await;
        let data = png(1000, 20 + round);
        let first = upload(&env, &env.owner, "a.png", &data).await;
        assert_eq!(first.status, StatusCode::CREATED);
        let item = first.json();
        let id = item["id"].as_str().unwrap().to_owned();
        let app = env.app.clone();
        let (cookie, path) = (env.owner.clone(), format!("/api/editor/media/{id}"));
        let del = tokio::spawn(async move { send(&app, delete(&path, &cookie)).await });
        let up = spawn_upload(&env, "again.png", &data);
        let (del, up) = (del.await.unwrap(), up.await.unwrap());
        assert_eq!(del.status, StatusCode::NO_CONTENT);
        assert!(up.status == StatusCode::OK || up.status == StatusCode::CREATED);
        let files = files_under(&env.dir.path().join("media")).len();
        match media_rows(&env).await {
            0 => assert_eq!(files, 0, "round {round}: files without a row"),
            1 => assert_served(&env, &item).await,
            n => panic!("{n} rows"),
        }
        assert_eq!(env.media.locks.len(), 0);
    }
}

#[tokio::test]
async fn writes_and_deletes_of_one_hash_wait_for_its_lock() {
    let env = env().await;
    let data = png(1000, 30);
    let id = sha_hex(&data);
    let guard = env.media.locks.lock(&id).await;

    let (meta, stored) = decoded(&data);
    let owner = signed_in(&env, &env.owner).await;
    let commit = tokio::spawn(super::upload::commit_upload(
        env.state.clone(),
        meta,
        stored,
        owner,
        LOCAL,
    ));
    // A different hash is not held up.
    let other = upload(&env, &env.owner, "o.png", &png(40, 40)).await;
    assert_eq!(other.status, StatusCode::CREATED);

    wait_for("the commit to wait for the hash lock", || {
        env.media.locks.waiters(&id) == 1
    })
    .await;
    assert!(!commit.is_finished(), "must wait for the hash lock");
    assert_eq!(media_rows(&env).await, 1, "only the other hash is stored");

    drop(guard);
    let (row, created) = commit.await.unwrap().unwrap();
    assert!(created);
    assert_eq!(row.id, id);

    // The same goes for a delete.
    let guard = env.media.locks.lock(&id).await;
    let app = env.app.clone();
    let (cookie, path) = (env.owner.clone(), format!("/api/editor/media/{id}"));
    let del = tokio::spawn(async move { send(&app, delete(&path, &cookie)).await });
    wait_for("the delete to wait for the hash lock", || {
        env.media.locks.waiters(&id) == 1
    })
    .await;
    assert!(!del.is_finished(), "delete must wait for the hash lock");
    assert_eq!(media_rows(&env).await, 2);
    drop(guard);
    assert_eq!(del.await.unwrap().status, StatusCode::NO_CONTENT);
    assert_eq!(media_rows(&env).await, 1);
    assert_eq!(env.media.locks.len(), 0, "no idle entries remain");
}

#[tokio::test]
async fn a_dropped_request_does_not_cancel_the_write_and_insert() {
    let env = env().await;
    let data = png(1000, 31);
    let id = sha_hex(&data);
    // Hold the lock so the commit step is parked after the decode.
    let guard = env.media.locks.lock(&id).await;
    env.media.gate.close();
    let up = spawn_upload(&env, "a.png", &data);
    wait_for("the decode to start", || env.media.gate.started() == 1).await;
    env.media.gate.open();
    // Wait until the commit task is parked on the lock.
    wait_for("the commit to wait for the hash lock", || {
        env.media.locks.waiters(&id) == 1
    })
    .await;

    // The client goes away while the commit is pending.
    up.abort();
    let _ = up.await;
    drop(guard);

    let pool = env.pool.clone();
    for _ in 0..500 {
        if gesso_db::media::get(&pool, &id).await.unwrap().is_some() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let row = gesso_db::media::get(&pool, &id).await.unwrap();
    assert!(row.is_some(), "the commit still ran to the end");
    wait_for_audit(&env, "media.upload", 1).await;
    assert_eq!(
        audit_count(&env, "media.upload").await,
        1,
        "row and audit entry go together"
    );
    let item = serde_json::json!({
        "src": format!("/media/{id}.png"),
        "variants": row.unwrap().variants.iter()
            .map(|v| serde_json::json!({"src": format!("/media/{id}-{}.png", v.width)}))
            .collect::<Vec<_>>(),
    });
    assert_served(&env, &item).await;
}

#[test]
fn hash_locks_do_not_grow() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    rt.block_on(async {
        let locks = super::HashLocks::default();
        for i in 0..5000 {
            let _g = locks.lock(&format!("{i:064}")).await;
        }
        assert_eq!(locks.len(), 0);
        // A cancelled wait cleans up after itself too.
        let held = locks.lock("k").await;
        let waiting = tokio::time::timeout(std::time::Duration::from_millis(20), locks.lock("k"));
        assert!(waiting.await.is_err());
        let timed = locks
            .lock_timeout("k", std::time::Duration::from_millis(20))
            .await;
        assert!(timed.is_err(), "lock_timeout must not wait forever");
        drop(held);
        assert_eq!(locks.len(), 0);
    });
}

#[tokio::test]
async fn a_dropped_delete_request_still_finishes_and_is_audited() {
    let env = env().await;
    let first = upload(&env, &env.owner, "a.png", &png(1000, 32)).await;
    assert_eq!(first.status, StatusCode::CREATED);
    let id = first.json()["id"].as_str().unwrap().to_owned();
    assert_eq!(audit_count(&env, "media.delete").await, 0);

    // Park the delete behind the hash lock, then drop the request.
    let guard = env.media.locks.lock(&id).await;
    let app = env.app.clone();
    let (cookie, path) = (env.owner.clone(), format!("/api/editor/media/{id}"));
    let del = tokio::spawn(async move { send(&app, delete(&path, &cookie)).await });
    wait_for("the delete to wait for the hash lock", || {
        env.media.locks.waiters(&id) == 1
    })
    .await;
    del.abort();
    let _ = del.await;
    drop(guard);

    wait_for_audit(&env, "media.delete", 1).await;
    assert_eq!(audit_count(&env, "media.delete").await, 1);
    assert_eq!(media_rows(&env).await, 0);
    // The entry is part of the transaction, the files go right after it.
    let folder = env.dir.path().join("media");
    wait_for("the files to go", || files_under(&folder).is_empty()).await;
}

#[tokio::test]
async fn an_unreadable_database_keeps_the_files_of_a_failed_commit() {
    let env = env().await;
    let data = png(1000, 33);
    let first = upload(&env, &env.owner, "a.png", &data).await;
    assert_eq!(first.status, StatusCode::CREATED);
    let before = files_under(&env.dir.path().join("media")).len();
    assert!(before > 1);

    // The database goes away: the insert fails and so does the has-a-row
    // lookup. We cannot tell, so the files must stay.
    let owner = signed_in(&env, &env.owner).await;
    env.pool.close().await;
    let (meta, stored) = decoded(&data);
    let r = super::upload::commit_upload(env.state.clone(), meta, stored, owner, LOCAL).await;
    assert!(r.is_err());
    assert_eq!(files_under(&env.dir.path().join("media")).len(), before);
}

#[tokio::test]
async fn filters_apply_to_the_entire_media_library_before_pagination() {
    let env = env().await;
    let first = send(
        &env.app,
        upload_req(
            Some(&env.owner),
            true,
            "arch.png",
            &png(51, 10),
            Some("North entrance"),
        ),
    )
    .await
    .json();
    upload(&env, &env.owner, "newer.png", &png(52, 10)).await;
    for query in ["q=ARCH", "q=entrance&mime=image%2Fpng"] {
        let results = send(
            &env.app,
            get(
                &format!("/api/editor/media?limit=1&{query}"),
                Some(&env.viewer),
            ),
        )
        .await
        .json();
        assert_eq!(results["items"][0]["id"], first["id"]);
        assert!(results["next"].is_null());
    }
    for query in ["q=%25", "q=entrance&mime=image%2Fjpeg"] {
        let results = send(
            &env.app,
            get(&format!("/api/editor/media?{query}"), Some(&env.viewer)),
        )
        .await
        .json();
        assert_eq!(results["items"], serde_json::json!([]));
    }
}

#[tokio::test]
async fn images_in_articles_count_as_used() {
    use crate::api_rest::fixture;
    use gesso_core::content::ItemStatus;

    let env = env().await;
    let mut ids = Vec::new();
    for (name, width) in [("a.png", 1000), ("b.png", 700), ("c.png", 600)] {
        let item = upload(&env, &env.owner, name, &png(width, 50)).await;
        ids.push(item.json()["id"].as_str().unwrap().to_owned());
    }
    let site = fixture::site(&env.pool, "acme.test").await;
    let posts = fixture::collection(&env.pool, &site, "posts").await;
    fixture::item(&env.pool, &posts, "a", "A", 1, ItemStatus::Draft).await;
    let html = format!(
        "<p>x</p><figure><img src=\"/media/{}.png\" alt=\"\"></figure><img src=\"/media/{}-480.png\" alt=\"\">",
        ids[0], ids[1]
    );
    sqlx::query("UPDATE items SET data_json = json_set(data_json, '$.body', ?)")
        .bind(html)
        .execute(&env.pool)
        .await
        .unwrap();
    let list = send(
        &env.app,
        get("/api/editor/media?unused=true", Some(&env.viewer)),
    )
    .await
    .json();
    let unused: Vec<_> = (list["items"].as_array().unwrap().iter())
        .map(|item| item["id"].as_str().unwrap())
        .collect();
    assert_eq!(unused, [ids[2].as_str()]);
}

#[tokio::test]
async fn bulk_replacement_keeps_live_usage_and_matches_the_variant() {
    use gesso_core::changes::{extras_from_seo, extras_into_seo, NodeExtras};
    use gesso_core::content::{new_id, Node, Page, Site};
    use serde_json::json;

    let env = env().await;
    let source = upload(&env, &env.owner, "source.png", &png(1000, 50))
        .await
        .json();
    let target = upload(&env, &env.owner, "target.png", &png(700, 100))
        .await
        .json();
    let site = gesso_db::sites::create(
        &env.pool,
        Site {
            id: new_id(),
            name: "Example".into(),
            domain: "example.test".into(),
            settings: Default::default(),
            created_at: 0,
        },
    )
    .await
    .unwrap();
    let image = Node {
        id: new_id(),
        kind: "image".into(),
        text: None,
        style: Default::default(),
        binding: None,
        children: vec![],
    };
    let props = json!({"src": source["variants"][0]["src"], "alt": "Editorial alt"});
    let mut seo = Default::default();
    extras_into_seo(
        &mut seo,
        &NodeExtras::from([(image.id.clone(), props.as_object().unwrap().clone())]),
    );
    let page = gesso_db::pages::create(
        &env.pool,
        Page {
            id: new_id(),
            site_id: site.id,
            slug: "example".into(),
            title: "Example".into(),
            tree: image,
            seo,
            updated_at: 0,
        },
    )
    .await
    .unwrap();
    gesso_db::published::publish_page(&env.pool, &page.id)
        .await
        .unwrap();

    let second = gesso_db::pages::create(
        &env.pool,
        Page {
            id: new_id(),
            slug: "another".into(),
            ..page.clone()
        },
    )
    .await
    .unwrap();
    sqlx::query("INSERT INTO schedules(target_kind, target_id, publish_at, due_at) VALUES ('page', ?, '2099-01-01T00:00:00Z', 4070908800000)")
        .bind(&second.id)
        .execute(&env.pool)
        .await
        .unwrap();

    let path = format!(
        "/api/editor/media/{}/replace",
        source["id"].as_str().unwrap()
    );
    let request = |cookie: &str| {
        Request::post(path.as_str())
            .header(header::COOKIE, format!("{cookie}; gesso_csrf={CSRF}"))
            .header("x-csrf-token", CSRF)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({"replacementId": target["id"]}).to_string(),
            ))
            .unwrap()
    };
    let unused = "/api/editor/media?unused=true&mime=image%2Fpng";
    let result = send(&env.app, get(unused, Some(&env.viewer))).await.json();
    assert_eq!(result["items"], json!([target]));
    assert_eq!(
        send(&env.app, request(&env.viewer)).await.status,
        StatusCode::FORBIDDEN
    );
    let result = send(&env.app, request(&env.editor)).await;
    assert_eq!(result.status, StatusCode::OK);
    let mut ids = [page.id.clone(), second.id.clone()];
    ids.sort();
    assert_eq!(
        result.json(),
        json!({
            "pagesUpdated": 2, "itemsUpdated": 0, "referencesUpdated": 2,
            "pageIds": ids, "itemIds": []
        })
    );
    assert_eq!(
        gesso_db::schedules::status(&env.pool, &gesso_core::content::Target::page(&second.id))
            .await
            .unwrap()
            .unwrap()
            .1,
        "pending"
    );
    let draft = gesso_db::pages::get(&env.pool, &page.id)
        .await
        .unwrap()
        .unwrap();
    let props = &extras_from_seo(&draft.seo)[&page.tree.id];
    assert_eq!(props["src"], target["variants"][0]["src"]);
    assert_eq!(props["alt"], "Editorial alt");
    let live_seo: String = sqlx::query_scalar("SELECT published_seo_json FROM pages WHERE id = ?")
        .bind(&page.id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&live_seo).unwrap(),
        json!(page.seo)
    );
    let result = send(&env.app, get(unused, Some(&env.viewer))).await.json();
    assert_eq!(result["items"], json!([]));
    assert_eq!(
        send(&env.app, request(&env.editor)).await.json(),
        json!({
            "pagesUpdated": 0, "itemsUpdated": 0, "referencesUpdated": 0,
            "pageIds": [], "itemIds": []
        })
    );
}

#[tokio::test]
async fn a_file_in_an_item_is_listed_replaced_and_not_deleted_unasked() {
    use gesso_core::content::{new_id, Collection, Field, FieldType, Item, Site};
    use serde_json::json;

    let env = env().await;
    let source = upload(&env, &env.owner, "a.png", &png(40, 30)).await.json();
    let target = upload(&env, &env.owner, "b.png", &png(30, 40)).await.json();
    let site = gesso_db::sites::create(
        &env.pool,
        Site {
            id: new_id(),
            name: "Example".into(),
            domain: "example.test".into(),
            settings: Default::default(),
            created_at: 0,
        },
    )
    .await
    .unwrap();
    let collection = Collection {
        id: new_id(),
        site_id: site.id,
        name: "Works".into(),
        slug: "works".into(),
        ..Default::default()
    };
    gesso_db::collections::create(&env.pool, collection.clone())
        .await
        .unwrap();
    for (position, (key, field_type)) in [
        ("title", FieldType::Text),
        ("cover", FieldType::Image),
        ("body", FieldType::RichText),
    ]
    .into_iter()
    .enumerate()
    {
        let field = Field {
            id: new_id(),
            collection_id: collection.id.clone(),
            name: key.into(),
            key: key.into(),
            field_type,
            required: key == "title",
            position: position as i64,
            ..Default::default()
        };
        gesso_db::collections::create_field(&env.pool, field)
            .await
            .unwrap();
    }
    let src = source["src"].as_str().unwrap();
    let mut item = Item {
        id: new_id(),
        collection_id: collection.id.clone(),
        slug: "tower".into(),
        ..Default::default()
    };
    item.data = json!({
        "title": "Tower", "cover": source["id"],
        "body": format!("<p>Hi</p><figure><img src=\"{src}\" alt=\"x\"></figure>"),
    })
    .as_object()
    .unwrap()
    .clone();
    gesso_db::items::create(&env.pool, item.clone())
        .await
        .unwrap();

    let id = source["id"].as_str().unwrap();
    let path = format!("/api/editor/media/{id}");
    let used = json!([{
        "kind": "item", "id": item.id, "collection_id": collection.id, "title": "Tower",
        "name": "the item \"Tower\"", "draft": true, "published": false, "trashed": false,
    }]);
    let usage = get(&format!("{path}/usage"), Some(&env.viewer));
    assert_eq!(
        send(&env.app, usage).await.json(),
        json!({ "pages": [], "places": used, "versions": 0, "more": false })
    );
    let refused = send(&env.app, delete(&path, &env.editor)).await;
    assert_eq!(refused.status, StatusCode::CONFLICT);
    assert_eq!(refused.json()["items"], json!([item.id]));

    let replace = Request::post(format!("{path}/replace"))
        .header(header::COOKIE, format!("{}; gesso_csrf={CSRF}", env.editor))
        .header("x-csrf-token", CSRF)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({ "replacementId": target["id"] }).to_string(),
        ))
        .unwrap();
    assert_eq!(
        send(&env.app, replace).await.json(),
        json!({
            "pagesUpdated": 0, "itemsUpdated": 1, "referencesUpdated": 2,
            "pageIds": [], "itemIds": [item.id]
        })
    );
    let now = gesso_db::items::get(&env.pool, &item.id).await.unwrap();
    let now = now.unwrap();
    assert_eq!(now.data["cover"], target["id"]);
    let body = now.data["body"].as_str().unwrap();
    assert!(body.contains(target["src"].as_str().unwrap()), "{body}");
    assert_eq!(
        send(&env.app, delete(&path, &env.editor)).await.status,
        StatusCode::NO_CONTENT
    );
}
