//! Publish tests: published-only output, output-folder safety, rollback,
//! media srcset, and the editor publish routes.

use super::*;
use crate::api_rest::fixture::{self, SECRET};
use crate::config::test_config;
use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use gesso_core::content::new_id;
use gesso_core::roles::Role;
use serde_json::json;
use sqlx::SqlitePool;
use std::fs;
use tower::ServiceExt;

async fn pool() -> SqlitePool {
    crate::http::test_pool().await
}

fn request<'a>(out: &'a Path, data: &Path) -> PublishRequest<'a> {
    PublishRequest {
        out,
        site: None,
        base_url: Some("https://acme.test"),
        pretty: false,
        protected: vec![data.to_path_buf()],
        media_dir: None,
    }
}

/// Every file under `dir`, relative, sorted.
fn files(dir: &Path) -> Vec<String> {
    fn rec(root: &Path, dir: &Path, out: &mut Vec<String>) {
        for e in fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                rec(root, &p, out);
            } else {
                out.push(p.strip_prefix(root).unwrap().display().to_string());
            }
        }
    }
    let mut out = Vec::new();
    rec(dir, dir, &mut out);
    out.sort();
    out
}

fn leftovers(parent: &Path) -> Vec<String> {
    fs::read_dir(parent)
        .unwrap()
        .filter_map(|e| {
            let n = e.unwrap().file_name().to_string_lossy().into_owned();
            n.contains(".gesso-").then_some(n)
        })
        .collect()
}

#[tokio::test]
async fn publishes_only_published_content() {
    let pool = pool().await;
    fixture::seed(&pool).await;
    let tmp = tempfile::tempdir().unwrap();
    let out = tmp.path().join("dist");
    let report = publish_site(&pool, request(&out, &tmp.path().join("data")))
        .await
        .unwrap();
    assert_eq!(report.pages, 2);
    assert_eq!(
        files(&out),
        [
            ".gesso-publish.json",
            "about/index.html",
            "index.html",
            "robots.txt",
            "sitemap.xml"
        ]
    );
    for f in files(&out) {
        let text = fs::read_to_string(out.join(&f)).unwrap();
        assert!(!text.contains(SECRET), "draft content in {f}");
        assert!(!text.contains("<script"), "script in {f}");
        assert!(!f.ends_with(".js"));
    }
    let home = fs::read_to_string(out.join("index.html")).unwrap();
    for t in ["Alpha", "Beta", "Gamma", "Make something quiet."] {
        assert!(home.contains(t), "{t} missing");
    }
    let about = fs::read_to_string(out.join("about/index.html")).unwrap();
    assert!(about.contains("<title>About</title>") && about.contains("About us"));
    let sitemap = fs::read_to_string(out.join("sitemap.xml")).unwrap();
    assert!(sitemap.contains("<loc>https://acme.test/about/</loc>"));
    assert!(!sitemap.contains("unreleased"));
    assert!(leftovers(tmp.path()).is_empty());
}

#[tokio::test]
async fn republish_swaps_in_a_clean_site() {
    let pool = pool().await;
    let f = fixture::seed(&pool).await;
    let tmp = tempfile::tempdir().unwrap();
    let out = tmp.path().join("dist");
    let data = tmp.path().join("data");
    publish_site(&pool, request(&out, &data)).await.unwrap();
    assert!(out.join("about/index.html").is_file());

    published::unpublish_page(&pool, &f.about_id).await.unwrap();
    publish_site(&pool, request(&out, &data)).await.unwrap();
    assert!(
        !out.join("about").exists(),
        "unpublished page must disappear"
    );
    assert!(out.join("index.html").is_file());
    assert!(leftovers(tmp.path()).is_empty());
}

#[tokio::test]
async fn refuses_unsafe_output_folders() {
    let pool = pool().await;
    fixture::seed(&pool).await;
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    fs::create_dir_all(&data).unwrap();
    let foreign = tmp.path().join("photos");
    fs::create_dir_all(&foreign).unwrap();
    fs::write(foreign.join("cat.jpg"), b"meow").unwrap();
    let file = tmp.path().join("file.txt");
    fs::write(&file, b"x").unwrap();
    let link = tmp.path().join("link");
    std::os::unix::fs::symlink(&foreign, &link).unwrap();

    let cases = [
        PathBuf::from("/"),
        data.clone(),
        data.join("site"),
        tmp.path().to_path_buf(),
        foreign.clone(),
        file.clone(),
        link.clone(),
        tmp.path().join("missing/../dist"),
        PathBuf::new(),
    ];
    for out in &cases {
        let err = publish_site(&pool, request(out, &data)).await.unwrap_err();
        assert!(matches!(err, PublishError::OutDir(_)), "{out:?}: {err}");
    }
    assert_eq!(fs::read(foreign.join("cat.jpg")).unwrap(), b"meow");
    assert_eq!(fs::read_dir(&foreign).unwrap().count(), 1);
    assert!(!data.join("site").exists());
    assert!(leftovers(tmp.path()).is_empty());
}

#[tokio::test]
async fn unsafe_slugs_never_reach_the_filesystem() {
    let pool = pool().await;
    let f = fixture::seed(&pool).await;
    let tmp = tempfile::tempdir().unwrap();
    let out = tmp.path().join("dist");
    for slug in [
        "../evil", "..", ".", "a/b", "/etc", "%2e%2e", "a\\b", "a\0b", "con", "LPT1", "media", "A",
        "-a", "a-",
    ] {
        sqlx::query("UPDATE pages SET published_slug = ? WHERE id = ?")
            .bind(slug)
            .bind(&f.about_id)
            .execute(&pool)
            .await
            .unwrap();
        let err = publish_site(&pool, request(&out, &tmp.path().join("data")))
            .await
            .unwrap_err();
        assert!(matches!(err, PublishError::Slug(_)), "{slug:?}: {err}");
        assert!(!out.exists());
        assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 0, "{slug:?}");
    }
}

#[tokio::test]
async fn failed_publish_keeps_the_previous_site() {
    let pool = pool().await;
    fixture::seed(&pool).await;
    let tmp = tempfile::tempdir().unwrap();
    let out = tmp.path().join("dist");
    let data = tmp.path().join("data");
    publish_site(&pool, request(&out, &data)).await.unwrap();
    let before = files(&out);
    let home = fs::read(out.join("index.html")).unwrap();

    // Fails inside the staging folder, after rendering starts.
    let mut bad = request(&out, &data);
    bad.base_url = Some("https://x.test\nDisallow: /");
    let err = publish_site(&pool, bad).await.unwrap_err();
    assert!(matches!(err, PublishError::Render(_)), "{err}");
    assert_eq!(files(&out), before);
    assert_eq!(fs::read(out.join("index.html")).unwrap(), home);
    assert!(leftovers(tmp.path()).is_empty(), "staging must be removed");
}

#[tokio::test]
async fn srcset_uses_existing_media_variants_and_copies_files() {
    let pool = pool().await;
    let site = fixture::site(&pool, "acme.test").await;
    let hash = "ab".repeat(32);
    let variants = [480, 960, 1600].map(|w| gesso_db::media::Variant {
        width: w,
        height: w / 2,
        bytes: 1,
    });
    gesso_db::media::insert(
        &pool,
        &gesso_db::media::NewMedia {
            id: &hash,
            mime: "image/jpeg",
            ext: "jpg",
            bytes: 1,
            width: 2000,
            height: 1000,
            original_name: "cat.jpg",
            alt: "A cat",
            uploaded_by: None,
            variants: &variants,
        },
    )
    .await
    .unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let media_dir = tmp.path().join("data/media");
    let shard = media_dir.join("ab");
    fs::create_dir_all(&shard).unwrap();
    fs::write(shard.join(format!("{hash}.jpg")), b"orig").unwrap();
    fs::write(shard.join(format!("{hash}-480.jpg")), b"small").unwrap();
    // 960 is a symlink out of the media folder; 1600 is missing.
    let secret = tmp.path().join("secret.txt");
    fs::write(&secret, b"do not copy").unwrap();
    std::os::unix::fs::symlink(&secret, shard.join(format!("{hash}-960.jpg"))).unwrap();

    let tree = json!({ "id": "root", "kind": "page", "children": [
        { "id": "a", "kind": "image", "props": { "src": format!("/media/{hash}.jpg") } },
        { "id": "b", "kind": "image", "props": { "src": "/media/../../etc/passwd" } },
        { "id": "c", "kind": "image", "props": { "src": format!("/media/{hash}-480.jpg") } }
    ]});
    let page = fixture::page(&pool, &site, "", "Home", tree).await;
    published::publish_page(&pool, &page).await.unwrap();

    let out = tmp.path().join("dist");
    let mut req = request(&out, &tmp.path().join("data"));
    req.media_dir = Some(media_dir);
    let report = publish_site(&pool, req).await.unwrap();
    let html = fs::read_to_string(out.join("index.html")).unwrap();
    assert!(
        html.contains(&format!(
            "srcset=\"/media/{hash}-480.jpg 480w,/media/{hash}.jpg 2000w\""
        )),
        "{html}"
    );
    assert!(html.contains("alt=\"A cat\""));
    assert!(html.contains("width=\"2000\" height=\"1000\""));
    assert!(!html.contains("-960") && !html.contains("-1600"));
    assert_eq!(
        fs::read(out.join(format!("media/{hash}.jpg"))).unwrap(),
        b"orig"
    );
    assert_eq!(
        fs::read(out.join(format!("media/{hash}-480.jpg"))).unwrap(),
        b"small"
    );
    assert!(!out.join(format!("media/{hash}-960.jpg")).exists());
    assert!(report.files.iter().all(|f| !f.contains("passwd")));
    assert_eq!(files(&out.join("media")).len(), 2);
}

#[test]
fn cli_parses_publish_with_global_flags() {
    use clap::Parser;
    let cfg = Config::try_parse_from([
        "gesso",
        "publish",
        "--out",
        "dist",
        "--data-dir",
        "/srv/gesso",
        "--base-url",
        "https://example.com",
    ])
    .unwrap();
    assert_eq!(cfg.data_dir, PathBuf::from("/srv/gesso"));
    let Some(crate::config::Command::Publish(args)) = cfg.command else {
        panic!("expected publish");
    };
    assert_eq!(args.out, PathBuf::from("dist"));
    assert_eq!(args.base_url.as_deref(), Some("https://example.com"));
    assert!(
        Config::try_parse_from(["gesso", "publish"]).is_err(),
        "--out is required"
    );
    assert!(Config::try_parse_from(["gesso"]).unwrap().command.is_none());
}

#[test]
fn publishable_slugs() {
    for ok in ["", "about", "a-b", "2024"] {
        assert!(is_publishable_slug(ok), "{ok}");
    }
    for bad in ["..", "a/b", "con", "media", "A", "a b", "a.html"] {
        assert!(!is_publishable_slug(bad), "{bad}");
    }
    assert_eq!(
        sqlite_file("sqlite:///srv/gesso/gesso.db?mode=rwc"),
        Some(PathBuf::from("/srv/gesso/gesso.db"))
    );
    assert_eq!(sqlite_file("sqlite::memory:"), None);
}

// --- editor routes -------------------------------------------------------

struct Editor {
    app: axum::Router,
    pool: SqlitePool,
    csrf: String,
}

async fn editor_env() -> Editor {
    let pool = pool().await;
    let app = crate::http::app(&test_config(), pool.clone());
    let res = app
        .clone()
        .oneshot(Request::get("/editor/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    let csrf = res
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find_map(|v| v.strip_prefix("gesso_csrf="))
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned();
    Editor { app, pool, csrf }
}

async fn session(pool: &SqlitePool, role: Role) -> String {
    use sha2::Digest;
    let id = new_id();
    sqlx::query("INSERT INTO users (id, name, role, created_at) VALUES (?, ?, ?, 1)")
        .bind(&id)
        .bind(format!("u-{id}"))
        .bind(gesso_db::users::role_str(role))
        .execute(pool)
        .await
        .unwrap();
    let mut raw = [0u8; 32];
    getrandom::fill(&mut raw).unwrap();
    let token = base64::Engine::encode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, raw);
    let hash: [u8; 32] = sha2::Sha256::digest(token.as_bytes()).into();
    let now = gesso_db::now_ms();
    gesso_db::sessions::create(pool, &hash, &id, now, now + 60_000)
        .await
        .unwrap();
    format!("__Host-gesso_session={token}")
}

impl Editor {
    async fn post(&self, uri: &str, session: Option<&str>, csrf: bool) -> StatusCode {
        let mut cookie = format!("gesso_csrf={}", self.csrf);
        if let Some(s) = session {
            cookie = format!("{cookie}; {s}");
        }
        let mut req = Request::builder()
            .method(Method::POST)
            .uri(uri)
            .header(header::HOST, "localhost:4848")
            .header(header::ORIGIN, "http://localhost:4848")
            .header(header::COOKIE, cookie);
        if csrf {
            req = req.header("x-csrf-token", &self.csrf);
        }
        self.app
            .clone()
            .oneshot(req.body(Body::empty()).unwrap())
            .await
            .unwrap()
            .status()
    }
}

#[tokio::test]
async fn publish_routes_need_csrf_session_and_write_role() {
    let env = editor_env().await;
    let f = fixture::seed(&env.pool).await;
    let uri = format!("/api/editor/pages/{}/publish", f.draft_page_id);
    let editor = session(&env.pool, Role::Editor).await;
    let viewer = session(&env.pool, Role::Viewer).await;

    assert_eq!(
        env.post(&uri, Some(&editor), false).await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(env.post(&uri, None, true).await, StatusCode::UNAUTHORIZED);
    assert_eq!(
        env.post(&uri, Some("__Host-gesso_session=forged"), true)
            .await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        env.post(&uri, Some(&viewer), true).await,
        StatusCode::FORBIDDEN
    );
    let site = f.site_id.clone();
    assert!(published::page_by_slug(&env.pool, &site, "unreleased")
        .await
        .unwrap()
        .is_none());

    assert_eq!(env.post(&uri, Some(&editor), true).await, StatusCode::OK);
    assert!(published::page_by_slug(&env.pool, &site, "unreleased")
        .await
        .unwrap()
        .is_some());
    let unpublish = format!("/api/editor/pages/{}/unpublish", f.draft_page_id);
    assert_eq!(
        env.post(&unpublish, Some(&viewer), true).await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        env.post(&unpublish, Some(&editor), true).await,
        StatusCode::OK
    );
    assert!(published::page_by_slug(&env.pool, &site, "unreleased")
        .await
        .unwrap()
        .is_none());

    let events: Vec<String> = gesso_db::audit::recent(&env.pool, 50)
        .await
        .unwrap()
        .into_iter()
        .map(|e| e.event)
        .collect();
    assert!(events.contains(&"page.publish".to_owned()));
    assert!(events.contains(&"page.unpublish".to_owned()));

    for bad in ["nope", "../x"] {
        let uri = format!("/api/editor/pages/{bad}/publish");
        assert_eq!(
            env.post(&uri, Some(&editor), true).await,
            StatusCode::NOT_FOUND
        );
    }
    let missing = format!("/api/editor/pages/{}/publish", new_id());
    assert_eq!(
        env.post(&missing, Some(&editor), true).await,
        StatusCode::NOT_FOUND
    );
}
