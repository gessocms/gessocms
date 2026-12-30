//! Publish tests: published-only output, output-folder safety, rollback,
//! media srcset, and the editor publish routes.

use super::*;
use crate::api_rest::fixture::{self, SECRET};
use crate::config::test_config;
use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use gesso_core::content::{new_id, Node, Page, Site, Target};
use gesso_core::roles::Role;
use serde_json::json;
use sqlx::SqlitePool;
use std::fs;
use tower::ServiceExt;

mod actions;
mod alone;
mod any_order;
mod back;
mod capitals;
mod incremental;
mod items;
mod languages;
mod linked_files;
mod live;
mod lookup;
mod panel;
mod restart;
mod short;
mod steps;
mod two_people;
mod zones;

async fn pool() -> SqlitePool {
    crate::http::test_pool().await
}

fn request<'a>(out: &'a Path, data: &Path) -> PublishRequest<'a> {
    PublishRequest {
        out,
        site: None,
        base_url: Some("https://acme.test"),
        default_url: None,
        pretty: false,
        protected: vec![data.to_path_buf()],
        media_dir: None,
        incremental: false,
        max_bytes: None,
    }
}

fn is_copy(name: &str) -> bool {
    name.ends_with(".br") || name.ends_with(".gz")
}

/// Every file under `dir`, relative, sorted. Compressed copies are left out.
fn files(dir: &Path) -> Vec<String> {
    let mut all = all_files(dir);
    all.retain(|name| !is_copy(name));
    all
}

fn all_files(dir: &Path) -> Vec<String> {
    fn rec(root: &Path, dir: &Path, out: &mut Vec<String>) {
        for e in fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                rec(root, &p, out);
            } else {
                let rel = p.strip_prefix(root).unwrap().display().to_string();
                out.push(rel.replace(std::path::MAIN_SEPARATOR, "/"));
            }
        }
    }
    let mut out = Vec::new();
    rec(dir, dir, &mut out);
    out.sort();
    out
}

/// Windows keeps the file of the lock, see [`out_dir::PublishLock`].
fn is_kept_lock(name: &str) -> bool {
    cfg!(windows) && name.ends_with(".gesso-lock")
}

fn leftovers(parent: &Path) -> Vec<String> {
    fs::read_dir(parent)
        .unwrap()
        .filter_map(|e| {
            let n = e.unwrap().file_name().to_string_lossy().into_owned();
            (n.contains(".gesso-") && !is_kept_lock(&n)).then_some(n)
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
            ".gesso-form.json",
            ".gesso-publish.json",
            ".gesso-site.json",
            "404.html",
            "_headers",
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

#[cfg(unix)]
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
        "../evil",
        "..",
        ".",
        "a//b",
        "a/../../b",
        "a/./b",
        "/etc",
        "%2e%2e",
        "a\\b",
        "a\0b",
        "con",
        "a/con",
        "LPT1",
        "media",
        "media/a",
        "A",
        "-a",
        "a-",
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
        let there = fs::read_dir(tmp.path()).unwrap();
        let names = there.map(|e| e.unwrap().file_name().to_string_lossy().into_owned());
        let names: Vec<_> = names.filter(|name| !is_kept_lock(name)).collect();
        assert!(names.is_empty(), "{slug:?}: {names:?}");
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

#[cfg(unix)]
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
            kind: "image",
            duration_ms: None,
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
    assert!(html.contains("width=\"480\" height=\"240\""));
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

/// A host has nothing but the files of the site, so the pictures around the
/// pages go along with them.
#[tokio::test]
async fn the_logo_and_the_icon_are_files_of_the_site() {
    let pool = pool().await;
    let site = fixture::site(&pool, "acme.test").await;
    let page = json!({ "id": "root", "kind": "page", "children": [] });
    let page = fixture::page(&pool, &site, "", "Home", page).await;
    published::publish_page(&pool, &page).await.unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let media_dir = tmp.path().join("data/media");
    let [logo, icon] = ["ab", "cd"].map(|start| start.repeat(32));
    for hash in [&logo, &icon] {
        media(&pool, &media_dir, hash, "Library words").await;
    }
    let shown = async |header: Value| {
        let look = json!({ "revision": 1, "links": [], "theme": null, "look": 1, "header": header,
            "favicon": format!("/media/{icon}.jpg") });
        sqlx::query("INSERT OR REPLACE INTO site_appearance VALUES (?, 1, ?)")
            .bind(&site)
            .bind(look.to_string())
            .execute(&pool)
            .await
            .unwrap();
        let out = tmp.path().join("dist");
        let mut req = request(&out, &tmp.path().join("data"));
        req.media_dir = Some(media_dir.clone());
        publish_site(&pool, req).await.unwrap();
        let there = [&logo, &icon].map(|hash| out.join(format!("media/{hash}.jpg")).exists());
        (fs::read_to_string(out.join("index.html")).unwrap(), there)
    };
    let (html, there) = shown(json!({ "show": true })).await;
    assert!(!html.contains("site-name img"), "{html}");
    assert_eq!(there, [false, true]);
    let with = json!({ "show": true, "logo": format!("/media/{logo}.jpg") });
    let (html, there) = shown(with).await;
    // A copy that is large enough, described by the name of the site.
    let start = "<a class=\"site-name\" href=\"/\" aria-current=\"page\">";
    let image = format!(
        "{start}<img src=\"/media/{logo}-480.jpg\" width=\"1200\" height=\"600\" alt=\"Acme\"></a>"
    );
    assert!(html.contains(&image), "{html}");
    assert!(html.contains(".site-name img{"));
    // The tab shows a few pixels. A page from before still asks for the file.
    let tab = format!("<link rel=\"icon\" href=\"/media/{icon}-480.jpg\">");
    assert!(html.contains(&tab), "{html}");
    assert_eq!(there, [true, true]);
    let copy = tmp.path().join(format!("dist/media/{icon}-480.jpg"));
    assert_eq!(fs::read(copy).unwrap(), b"small");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_publishes_never_hide_the_site_or_fail_with_io() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;

    let pool = pool().await;
    fixture::seed(&pool).await;
    let tmp = tempfile::tempdir().unwrap();
    let out = tmp.path().join("dist");
    let data = tmp.path().join("data");
    publish_site(&pool, request(&out, &data)).await.unwrap();

    // Reader: from now on index.html must always be there and complete.
    let stop = Arc::new(AtomicBool::new(false));
    let reads = Arc::new(AtomicUsize::new(0));
    let misses = Arc::new(AtomicUsize::new(0));
    let reader = {
        let (stop, reads, misses) = (stop.clone(), reads.clone(), misses.clone());
        let index = out.join("index.html");
        std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                match fs::read_to_string(&index) {
                    Ok(s) if s.ends_with("</html>") => {}
                    _ => {
                        misses.fetch_add(1, Ordering::Relaxed);
                    }
                }
                reads.fetch_add(1, Ordering::Relaxed);
            }
        })
    };

    let mut ok = 0;
    let mut busy = 0;
    for _ in 0..20 {
        let (a, b, c, d) = tokio::join!(
            publish_site(&pool, request(&out, &data)),
            publish_site(&pool, request(&out, &data)),
            publish_site(&pool, request(&out, &data)),
            publish_site(&pool, request(&out, &data)),
        );
        for r in [a, b, c, d] {
            match r {
                Ok(_) => ok += 1,
                Err(PublishError::Busy(_)) => busy += 1,
                Err(e) => panic!("concurrent publish failed: {e}"),
            }
        }
    }
    stop.store(true, Ordering::Relaxed);
    reader.join().unwrap();

    assert!(
        ok >= 20,
        "at least one publish per round wins ({ok} ok, {busy} busy)"
    );
    assert!(reads.load(Ordering::Relaxed) > 0);
    // Windows has no way to exchange two folders: for a moment there is none.
    if !cfg!(windows) {
        assert_eq!(misses.load(Ordering::Relaxed), 0, "index.html went missing");
    }
    assert!(out.join("about/index.html").is_file());
    assert!(
        leftovers(tmp.path()).is_empty(),
        "{:?}",
        leftovers(tmp.path())
    );
}

#[tokio::test]
async fn a_held_lock_fails_fast_with_a_clear_error() {
    let pool = pool().await;
    fixture::seed(&pool).await;
    let tmp = tempfile::tempdir().unwrap();
    let out = tmp.path().join("dist");
    let data = tmp.path().join("data");
    let root = out_dir::plan(&out, std::slice::from_ref(&data)).unwrap();
    let held = out_dir::lock(&root).unwrap();
    let err = publish_site(&pool, request(&out, &data)).await.unwrap_err();
    assert!(matches!(err, PublishError::Busy(_)), "{err}");
    assert!(err.to_string().contains("another publish is running"));
    assert!(!out.exists(), "a refused publish writes nothing");
    drop(held);
    publish_site(&pool, request(&out, &data)).await.unwrap();
    assert!(leftovers(tmp.path()).is_empty(), "lock file is removed");
}

#[tokio::test]
async fn a_rebuild_retries_after_a_busy_lock() {
    let pool = pool().await;
    fixture::seed(&pool).await;
    let tmp = tempfile::tempdir().unwrap();
    let mut cfg = test_config();
    cfg.data_dir = tmp.path().join("data");
    cfg.public_dir = Some(tmp.path().join("public"));
    fs::create_dir_all(&cfg.data_dir).unwrap();
    let state = crate::http::AppState::new(&cfg, pool);
    let root = out_dir::plan(&state.public_dir, &managed::protected(&cfg)).unwrap();
    let held = out_dir::lock(&root).unwrap();
    let export = {
        let state = state.clone();
        tokio::spawn(async move { owe(&state).pay().await })
    };
    tokio::time::sleep(std::time::Duration::from_millis(80)).await;
    assert!(
        !state.public_dir.join("index.html").is_file(),
        "export must wait while the publish lock is held"
    );
    drop(held);
    let result = tokio::time::timeout(std::time::Duration::from_secs(10), export)
        .await
        .expect("the rebuild should finish after the lock frees")
        .unwrap();
    assert_eq!(result, "ok");
    assert!(state.public_dir.join("index.html").is_file());
}

#[tokio::test]
async fn a_rebuild_waiter_sees_leader_no_site() {
    let pool = pool().await;
    let tmp = tempfile::tempdir().unwrap();
    let mut cfg = test_config();
    cfg.data_dir = tmp.path().join("data");
    cfg.public_dir = Some(tmp.path().join("public"));
    fs::create_dir_all(&cfg.data_dir).unwrap();
    let state = crate::http::AppState::new(&cfg, pool);
    let root = out_dir::plan(&state.public_dir, &managed::protected(&cfg)).unwrap();
    let held = out_dir::lock(&root).unwrap();
    let leader = {
        let state = state.clone();
        tokio::spawn(async move { owe(&state).pay().await })
    };
    tokio::time::sleep(std::time::Duration::from_millis(80)).await;
    let waiter = {
        let state = state.clone();
        tokio::spawn(async move { owe(&state).pay().await })
    };
    tokio::time::sleep(std::time::Duration::from_millis(80)).await;
    drop(held);
    let leader = tokio::time::timeout(std::time::Duration::from_secs(10), leader)
        .await
        .expect("leader should finish after the lock frees")
        .unwrap();
    let waiter = tokio::time::timeout(std::time::Duration::from_secs(10), waiter)
        .await
        .expect("waiter should finish after the leader")
        .unwrap();
    assert_eq!(leader, "no_site");
    assert_eq!(
        waiter, "no_site",
        "waiter must not report ok for a failed rebuild"
    );
    assert!(!state.public_dir.join("index.html").is_file());
}

/// A rebuild that is due is asked for once, whether somebody pays it, leaves
/// while waiting for it, or never comes to that.
#[tokio::test]
async fn a_rebuild_that_is_due_is_asked_for_once() {
    let app = crate::testkit::App::new().await;
    let state = &app.state;
    let asked = async || {
        for _ in 0..50 {
            tokio::task::yield_now().await;
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
        }
        state.rebuild.asked()
    };
    owe_if(state, false).pay().await;
    drop(owe_if(state, false));
    owe(state).waive();
    assert_eq!(asked().await, 0, "nothing is due");
    owe(state).pay().await;
    assert_eq!(asked().await, 1);
    let owed = owe_if(state, false);
    owed.note();
    owed.note();
    drop(owed);
    assert_eq!(asked().await, 2);
    // Whoever waits for the answer leaves.
    let held = gesso_db::begin_immediate(&app.pool).await.unwrap();
    let waited = std::time::Duration::from_millis(20);
    let paid = tokio::time::timeout(waited, owe(state).pay()).await;
    assert!(paid.is_err());
    drop(held);
    assert_eq!(asked().await, 3);
}

#[cfg(unix)]
#[tokio::test]
async fn planted_lock_symlink_is_refused() {
    let pool = pool().await;
    fixture::seed(&pool).await;
    let tmp = tempfile::tempdir().unwrap();
    let target = tmp.path().join("victim.txt");
    fs::write(&target, b"keep").unwrap();
    std::os::unix::fs::symlink(&target, tmp.path().join(".dist.gesso-lock")).unwrap();
    let out = tmp.path().join("dist");
    let err = publish_site(&pool, request(&out, &tmp.path().join("data")))
        .await
        .unwrap_err();
    assert!(matches!(err, PublishError::OutDir(_)), "{err}");
    assert_eq!(fs::read(&target).unwrap(), b"keep");
    assert!(!out.exists());
}

/// A media row with a 480 px variant, and its files on disk.
async fn media(pool: &SqlitePool, media_dir: &Path, hash: &str, alt: &str) {
    let variants = [gesso_db::media::Variant {
        width: 480,
        height: 240,
        bytes: 1,
    }];
    gesso_db::media::insert(
        pool,
        &gesso_db::media::NewMedia {
            id: hash,
            kind: "image",
            duration_ms: None,
            mime: "image/jpeg",
            ext: "jpg",
            bytes: 1,
            width: 1200,
            height: 600,
            original_name: "x.jpg",
            alt,
            uploaded_by: None,
            variants: &variants,
        },
    )
    .await
    .unwrap();
    let shard = media_dir.join(&hash[..2]);
    fs::create_dir_all(&shard).unwrap();
    fs::write(shard.join(format!("{hash}.jpg")), b"orig").unwrap();
    fs::write(shard.join(format!("{hash}-480.jpg")), b"small").unwrap();
}

#[tokio::test]
async fn image_fields_render_in_collection_lists() {
    use gesso_core::content::{Collection, Field, FieldType, Item, ItemStatus};
    let pool = pool().await;
    let site = fixture::site(&pool, "acme.test").await;
    let gallery = gesso_db::collections::create(
        &pool,
        Collection {
            id: new_id(),
            site_id: site.clone(),
            name: "Gallery".into(),
            slug: "gallery".into(),
            ..Collection::default()
        },
    )
    .await
    .unwrap();
    for (i, (key, ty)) in [("title", FieldType::Text), ("photo", FieldType::Image)]
        .into_iter()
        .enumerate()
    {
        gesso_db::collections::create_field(
            &pool,
            Field {
                id: new_id(),
                collection_id: gallery.id.clone(),
                name: key.into(),
                key: key.into(),
                field_type: ty,
                required: false,
                position: i as i64,
                ..Field::default()
            },
        )
        .await
        .unwrap();
    }
    let tmp = tempfile::tempdir().unwrap();
    let media_dir = tmp.path().join("data/media");
    let shown = "aa".repeat(32);
    let draft = "bb".repeat(32);
    media(&pool, &media_dir, &shown, "Rex the dog").await;
    media(&pool, &media_dir, &draft, "SECRET").await;
    for (slug, title, photo, status) in [
        ("rex", "Rex", &shown, ItemStatus::Published),
        ("hidden", "SECRET", &draft, ItemStatus::Draft),
    ] {
        let mut data = serde_json::Map::new();
        data.insert("title".into(), json!(title));
        data.insert("photo".into(), json!(photo));
        gesso_db::items::create(
            &pool,
            Item {
                id: new_id(),
                collection_id: gallery.id.clone(),
                slug: slug.into(),
                data,
                status,
                updated_at: 0,
                ..Item::default()
            },
        )
        .await
        .unwrap();
    }
    let tree = json!({ "id": "root", "kind": "page", "children": [
        { "id": "list", "kind": "collection-list",
          "binding": { "collection": "gallery", "field": "title" }, "children": [
            { "id": "t", "kind": "heading", "binding": { "collection": "gallery", "field": "title" } },
            { "id": "p", "kind": "image", "binding": { "collection": "gallery", "field": "photo" } }
        ]}
    ]});
    let page = fixture::page(&pool, &site, "", "Home", tree).await;
    published::publish_page(&pool, &page).await.unwrap();

    let out = tmp.path().join("dist");
    let mut req = request(&out, &tmp.path().join("data"));
    req.media_dir = Some(media_dir);
    publish_site(&pool, req).await.unwrap();
    let html = fs::read_to_string(out.join("index.html")).unwrap();
    assert!(html.contains("<h1>Rex</h1>"), "{html}");
    assert!(
        html.contains(&format!(
            "<img src=\"/media/{shown}.jpg\" srcset=\"/media/{shown}-480.jpg 480w,/media/{shown}.jpg 1200w\""
        )),
        "{html}"
    );
    assert!(html.contains("alt=\"Rex the dog\""), "{html}");
    assert!(!html.contains("SECRET") && !html.contains(&draft));
    assert_eq!(
        files(&out.join("media")),
        [format!("{shown}-480.jpg"), format!("{shown}.jpg")]
    );
}

#[tokio::test]
async fn images_and_embeds_in_rich_text_are_published() {
    use gesso_core::content::ItemStatus;
    let pool = pool().await;
    let site = fixture::site(&pool, "acme.test").await;
    let posts = fixture::collection(&pool, &site, "posts").await;
    let tmp = tempfile::tempdir().unwrap();
    let media_dir = tmp.path().join("data/media");
    let [article, block, draft] = ["aa", "bb", "cc"].map(|id| id.repeat(32));
    for id in [&article, &block, &draft] {
        media(&pool, &media_dir, id, "From the library").await;
    }
    for (slug, image, status) in [
        ("shown", &article, ItemStatus::Published),
        ("hidden", &draft, ItemStatus::Draft),
    ] {
        fixture::item(&pool, &posts, slug, slug, 1, status).await;
        let html = format!(
            "<figure><img src=\"/media/{image}.jpg\" alt=\"Rex\" width=\"600\"><figcaption>Hi</figcaption></figure>\
             <figure data-embed=\"https://youtu.be/dQw4w9WgXcQ\"></figure>"
        );
        sqlx::query(
            "UPDATE items SET data_json = json_set(data_json, '$.body', ?1),
                 published_data_json = json_set(published_data_json, '$.body', ?1) WHERE slug = ?2",
        )
        .bind(html)
        .bind(slug)
        .execute(&pool)
        .await
        .unwrap();
    }
    let tree = json!({ "id": "root", "kind": "page", "children": [
        { "id": "list", "kind": "collection-list",
          "binding": { "collection": "posts", "field": "title" }, "children": [
            { "id": "b", "kind": "text", "binding": { "collection": "posts", "field": "body" } }
        ]},
        { "id": "r", "kind": "rich-text",
          "props": { "text": format!("<p><img src=\"/media/{block}.jpg\" alt=\"\"></p>") } }
    ]});
    let page = fixture::page(&pool, &site, "", "Home", tree).await;
    published::publish_page(&pool, &page).await.unwrap();

    let out = tmp.path().join("dist");
    let mut req = request(&out, &tmp.path().join("data"));
    req.media_dir = Some(media_dir);
    publish_site(&pool, req).await.unwrap();
    let html = fs::read_to_string(out.join("index.html")).unwrap();
    assert!(
        html.contains(&format!(
            "<div class=\"gesso-rich\"><figure><img src=\"/media/{article}.jpg\" srcset=\"/media/{article}-480.jpg 480w,/media/{article}.jpg 1200w\" sizes=\"(max-width:600px) 100vw,600px\" width=\"600\" height=\"300\" alt=\"Rex\" loading=\"eager\""
        )),
        "{html}"
    );
    assert!(html.contains("<iframe src=\"https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ\""));
    assert!(html.contains(":where(.gesso-embed)") && html.contains(":where(.gesso-rich"));
    assert!(html.contains(&format!("srcset=\"/media/{block}-480.jpg 480w")));
    assert_eq!(
        files(&out.join("media")),
        [
            format!("{article}-480.jpg"),
            format!("{article}.jpg"),
            format!("{block}-480.jpg"),
            format!("{block}.jpg")
        ]
    );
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
    for ok in ["", "about", "a-b", "2024", "a/b", "a/b/c/d/e/f"] {
        assert!(is_publishable_slug(ok), "{ok}");
    }
    for bad in [
        "..",
        "a//b",
        "a/",
        "/a",
        "a/../b",
        "a/con",
        "a/b/c/d/e/f/g",
        "con",
        "media",
        "media/a",
        "blog/page/2",
        "index",
        "A",
        "a b",
        "a.html",
    ] {
        assert!(!is_publishable_slug(bad), "{bad}");
    }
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
    /// Publish a page as somebody who has looked at its checks.
    async fn publish_shown(&self, id: &str, session: &str) -> StatusCode {
        let mut conn = self.pool.acquire().await.unwrap();
        let seen = super::seen::token(&mut conn, &Target::page(id))
            .await
            .unwrap();
        drop(conn);
        let req = Request::post(format!("/api/editor/pages/{id}/publish"))
            .header(header::HOST, "localhost:4848")
            .header(header::ORIGIN, "http://localhost:4848")
            .header(header::CONTENT_TYPE, "application/json")
            .header(
                header::COOKIE,
                format!("gesso_csrf={}; {session}", self.csrf),
            )
            .header("x-csrf-token", &self.csrf);
        let body = serde_json::json!({ "seen": seen }).to_string();
        let sent = self
            .app
            .clone()
            .oneshot(req.body(Body::from(body)).unwrap());
        sent.await.unwrap().status()
    }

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

#[tokio::test]
async fn scheduled_publish_requires_revision_and_skips_changed_drafts() {
    use gesso_db::schedules;
    use serde_json::json;

    let env = editor_env().await;
    let f = fixture::seed(&env.pool).await;
    let id = f.draft_page_id;
    let uri = format!("/api/editor/pages/{id}/schedule");
    let editor = session(&env.pool, Role::Editor).await;
    let viewer = session(&env.pool, Role::Viewer).await;
    let publish_at = "2099-01-01T12:30:00.000Z";
    let request = |method: Method, session: &str, body: String| {
        env.app.clone().oneshot(
            Request::builder()
                .method(method)
                .uri(&uri)
                .header(header::HOST, "localhost:4848")
                .header(header::ORIGIN, "http://localhost:4848")
                .header(header::CONTENT_TYPE, "application/json")
                .header(
                    header::COOKIE,
                    format!("gesso_csrf={}; {session}", env.csrf),
                )
                .header("x-csrf-token", &env.csrf)
                .body(Body::from(body))
                .unwrap(),
        )
    };
    let page = gesso_db::pages::get(&env.pool, &id).await.unwrap().unwrap();
    let payload =
        json!({"publish_at": publish_at, "revision": gesso_db::approvals::revision(&page)});
    assert_eq!(
        request(Method::POST, &viewer, payload.to_string())
            .await
            .unwrap()
            .status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        request(
            Method::POST,
            &editor,
            json!({"publish_at": publish_at, "revision": "stale"}).to_string()
        )
        .await
        .unwrap()
        .status(),
        StatusCode::CONFLICT
    );
    assert_eq!(
        request(Method::POST, &editor, payload.to_string())
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    schedules::run_due(&env.pool, gesso_db::now_ms(), || ())
        .await
        .unwrap();
    assert!(published::page_published_at(&env.pool, &id)
        .await
        .unwrap()
        .is_none());

    sqlx::query("UPDATE pages SET title = 'Changed draft' WHERE id = ?")
        .bind(&id)
        .execute(&env.pool)
        .await
        .unwrap();
    let response = request(Method::GET, &viewer, String::new()).await.unwrap();
    let body = axum::body::to_bytes(response.into_body(), 512)
        .await
        .unwrap();
    let plan: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        (&plan["status"], &plan["current"], &plan["you"]),
        (&json!("pending"), &json!(false), &json!(false)),
        "{plan}"
    );

    let page = gesso_db::pages::get(&env.pool, &id).await.unwrap().unwrap();
    let payload =
        json!({"publish_at": publish_at, "revision": gesso_db::approvals::revision(&page)});
    assert_eq!(
        request(Method::POST, &editor, payload.to_string())
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    assert_eq!(
        request(Method::DELETE, &editor, String::new())
            .await
            .unwrap()
            .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        schedules::status(&env.pool, &Target::page(&id))
            .await
            .unwrap(),
        None
    );

    assert_eq!(
        request(Method::POST, &editor, payload.to_string())
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    let manual = format!("/api/editor/pages/{id}/publish");
    let unseen = env.post(&manual, Some(&editor), true).await;
    assert_eq!(unseen, StatusCode::CONFLICT, "it would end the plan");
    assert_eq!(env.publish_shown(&id, &editor).await, StatusCode::OK);
    assert_eq!(
        schedules::status(&env.pool, &Target::page(&id))
            .await
            .unwrap(),
        None
    );
    published::unpublish_page(&env.pool, &id).await.unwrap();

    assert_eq!(
        request(Method::POST, &editor, payload.to_string())
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    schedules::run_due(&env.pool, i64::MAX, || ())
        .await
        .unwrap();
    let live = published::page_by_slug(&env.pool, &f.site_id, "unreleased")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(live.title, "Changed draft");
    assert_eq!(
        schedules::status(&env.pool, &Target::page(&id))
            .await
            .unwrap()
            .unwrap()
            .1,
        "published"
    );
}

#[tokio::test]
async fn reserved_slug_is_not_published() {
    let env = editor_env().await;
    let editor = session(&env.pool, Role::Editor).await;
    let site = gesso_db::sites::create(
        &env.pool,
        Site {
            id: new_id(),
            name: "Reserved".into(),
            domain: "reserved.test".into(),
            settings: serde_json::Map::new(),
            created_at: 0,
        },
    )
    .await
    .unwrap();
    for slug in ["media", "con", "nul", "index"] {
        let page = gesso_db::pages::create(
            &env.pool,
            Page {
                id: new_id(),
                site_id: site.id.clone(),
                slug: "free".into(),
                title: "T".into(),
                tree: Node {
                    id: new_id(),
                    kind: "text".into(),
                    style: serde_json::Map::new(),
                    text: Some("Hi".into()),
                    binding: None,
                    children: vec![],
                },
                seo: serde_json::Map::new(),
                updated_at: 0,
            },
        )
        .await
        .unwrap();
        // Such an address cannot be chosen. A page from before may still have it.
        sqlx::query("UPDATE pages SET slug = ? WHERE id = ?")
            .bind(slug)
            .bind(&page.id)
            .execute(&env.pool)
            .await
            .unwrap();
        let uri = format!("/api/editor/pages/{}/publish", page.id);
        assert_eq!(
            env.post(&uri, Some(&editor), true).await,
            StatusCode::CONFLICT,
            "{slug}"
        );
        assert!(published::page_published_at(&env.pool, &page.id)
            .await
            .unwrap()
            .is_none());
        sqlx::query("DELETE FROM pages WHERE id = ?")
            .bind(&page.id)
            .execute(&env.pool)
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn publish_keeps_image_link_button_and_heading_from_seo_extras() {
    let pool = pool().await;
    let site = fixture::site(&pool, "acme.test").await;
    let hash = "ab".repeat(32);
    let src = format!("/media/{hash}.png");
    let tree = json!({
        "id": "root", "kind": "section", "children": [
            { "id": "pic", "kind": "image", "text": src },
            { "id": "lnk", "kind": "link", "text": "About link" },
            { "id": "btn", "kind": "button", "text": "Go" },
            { "id": "h", "kind": "heading", "text": "Deep" }
        ]
    });
    let seo = json!({
        "import": { "nodes": {
            "pic": { "src": src, "alt": "AI logo" },
            "lnk": { "href": "/about/" },
            "btn": { "href": "/about/" },
            "h": { "level": 2 }
        }}
    });
    let id = fixture::page(&pool, &site, "ai-media", "AI Media", tree).await;
    sqlx::query("UPDATE pages SET seo_json = ? WHERE id = ?")
        .bind(seo.to_string())
        .bind(&id)
        .execute(&pool)
        .await
        .unwrap();
    published::publish_page(&pool, &id).await.unwrap();

    let tmp = tempfile::tempdir().unwrap();
    let media_dir = tmp.path().join("data/media");
    let shard = media_dir.join(&hash[..2]);
    fs::create_dir_all(&shard).unwrap();
    fs::write(shard.join(format!("{hash}.png")), b"png-bytes").unwrap();
    gesso_db::media::insert(
        &pool,
        &gesso_db::media::NewMedia {
            id: &hash,
            kind: "image",
            mime: "image/png",
            duration_ms: None,
            ext: "png",
            bytes: 9,
            width: 32,
            height: 32,
            original_name: "logo.png",
            alt: "library alt",
            uploaded_by: None,
            variants: &[],
        },
    )
    .await
    .unwrap();

    let out = tmp.path().join("dist");
    let mut req = request(&out, &tmp.path().join("data"));
    req.media_dir = Some(media_dir);
    let report = publish_site(&pool, req).await.unwrap();
    let html = fs::read_to_string(out.join("ai-media/index.html")).unwrap();
    assert!(html.contains(&format!("src=\"{src}\"")), "{html}");
    assert!(
        html.contains("alt=\"AI logo\"") || html.contains("alt=\"library alt\""),
        "{html}"
    );
    assert!(html.contains("href=\"/about/\""), "{html}");
    assert!(html.contains("<h2>Deep</h2>"), "{html}");
    assert!(!html.contains("<h1>Deep</h1>"), "{html}");
    assert!(
        html.contains("About link") && html.contains(">Go</a>"),
        "{html}"
    );
    assert!(out.join(format!("media/{hash}.png")).is_file());
    assert!(
        report
            .files
            .iter()
            .any(|f| f == &format!("media/{hash}.png")),
        "{:?}",
        report.files
    );
}

#[tokio::test]
async fn republish_after_slug_change_writes_redirects() {
    let env = editor_env().await;
    let f = fixture::seed(&env.pool).await;
    sqlx::query("UPDATE pages SET slug = 'team' WHERE id = ?")
        .bind(&f.about_id)
        .execute(&env.pool)
        .await
        .unwrap();
    let editor = session(&env.pool, Role::Editor).await;
    let uri = format!("/api/editor/pages/{}/publish", f.about_id);
    assert_eq!(env.post(&uri, Some(&editor), true).await, StatusCode::OK);
    let hop = gesso_db::redirects::get(&env.pool, &f.site_id, "about")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(hop.to.as_deref(), Some("team"));
    assert!(gesso_db::redirects::get(&env.pool, &f.site_id, "team")
        .await
        .unwrap()
        .is_none());

    let tmp = tempfile::tempdir().unwrap();
    let out = tmp.path().join("dist");
    let report = publish_site(&env.pool, request(&out, &tmp.path().join("data")))
        .await
        .unwrap();
    assert!(
        report.files.iter().any(|f| f == "_redirects"),
        "{:?}",
        report.files
    );
    let body = fs::read_to_string(out.join("_redirects")).unwrap();
    assert_eq!(body, "/about /team/ 301!\n/about/ /team/ 301!\n");
}

#[tokio::test]
async fn scheduled_publish_records_slug_redirect() {
    use gesso_db::schedules;

    let env = editor_env().await;
    let f = fixture::seed(&env.pool).await;
    sqlx::query("UPDATE pages SET slug = 'team' WHERE id = ?")
        .bind(&f.about_id)
        .execute(&env.pool)
        .await
        .unwrap();

    let actor = new_id();
    sqlx::query("INSERT INTO users (id, name, role, created_at) VALUES (?, ?, 'editor', 1)")
        .bind(&actor)
        .bind(format!("u-{actor}"))
        .execute(&env.pool)
        .await
        .unwrap();
    let mut tx = gesso_db::begin_immediate(&env.pool).await.unwrap();
    schedules::set_in(
        &mut tx,
        &Target::page(&f.about_id),
        &actor,
        "2099-01-01T00:00:00.000Z",
        1,
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();

    assert!(gesso_db::redirects::get(&env.pool, &f.site_id, "about")
        .await
        .unwrap()
        .is_none());
    schedules::run_due(&env.pool, i64::MAX, || ())
        .await
        .unwrap();
    let hop = gesso_db::redirects::get(&env.pool, &f.site_id, "about")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(hop.to.as_deref(), Some("team"));
    assert_eq!(hop.target, Some(Target::page(&f.about_id)));
    assert_eq!(
        published::page_by_slug(&env.pool, &f.site_id, "team")
            .await
            .unwrap()
            .unwrap()
            .id,
        f.about_id
    );
    assert!(gesso_db::redirects::get(&env.pool, &f.site_id, "team")
        .await
        .unwrap()
        .is_none());

    let tmp = tempfile::tempdir().unwrap();
    let out = tmp.path().join("dist");
    publish_site(&env.pool, request(&out, &tmp.path().join("data")))
        .await
        .unwrap();
    let body = fs::read_to_string(out.join("_redirects")).unwrap();
    assert_eq!(body, "/about /team/ 301!\n/about/ /team/ 301!\n");
}

#[tokio::test]
async fn published_appearance_excludes_library_and_applies_global_content() {
    let pool = pool().await;
    let f = fixture::seed(&pool).await;
    let doc = json!({"revision":1,"plugins":["home-link","reading-time"],
        "components":[{"name":"Private","placement":"library","node":{"id":"abc","kind":"text","props":{"text":"Hidden copy"}}},
        {"name":"Banner","placement":"header","node":{"id":"xyz","kind":"text","props":{"text":"Global banner"}}}],
        "links":[{"label":"Studio & news","href":"/about/","depth":0},{"label":"More info","href":"/","depth":1}],
        "theme":{"ink":"#123456","paper":"#ffffff","spacing":18,"font":"serif"}});
    sqlx::query("INSERT INTO site_appearance(site_id,revision,document) VALUES(?,1,?)")
        .bind(f.site_id)
        .bind(doc.to_string())
        .execute(&pool)
        .await
        .unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let out = tmp.path().join("dist");
    publish_site(&pool, request(&out, &tmp.path().join("data")))
        .await
        .unwrap();
    let html = fs::read_to_string(out.join("about/index.html")).unwrap();
    for marker in [
        "Global banner",
        "Studio &amp; news",
        "More info",
        "#123456",
        "Back to home",
        "min read",
    ] {
        assert!(html.contains(marker), "missing {marker}: {html}");
    }
    assert!(!html.contains("Hidden copy"));
    // What plugins write belongs to the page, below what the site puts first.
    let at = |text: &str| html.find(text).unwrap();
    assert!(at("Global banner") < at("Back to home"), "{html}");
    assert!(at("Back to home") < at("min read"), "{html}");
}

#[tokio::test]
async fn redirect_exports_follow_published_snapshots_and_cannot_shadow_pages() {
    let pool = pool().await;
    fixture::seed(&pool).await;
    let tmp = tempfile::tempdir().unwrap();
    let out = tmp.path().join("dist");
    let data = tmp.path().join("data");
    let id: String = sqlx::query_scalar("SELECT id FROM pages WHERE published_slug='about'")
        .fetch_one(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE pages SET seo_json=json_set(seo_json,'$.gesso_redirects',json_array('old-about'),'$.title','New title','$.canonical','https://elsewhere.test/page','$.social_title','Share me') WHERE id=?")
      .bind(&id).execute(&pool).await.unwrap();
    publish_site(&pool, request(&out, &data)).await.unwrap();
    assert!(!out.join("_redirects").exists());
    published::publish_page(&pool, &id).await.unwrap();
    publish_site(&pool, request(&out, &data)).await.unwrap();
    assert!(fs::read_to_string(out.join("_redirects"))
        .unwrap()
        .contains("/old-about/ /about/ 301!"));
    assert!(fs::read_to_string(out.join("old-about/index.html"))
        .unwrap()
        .contains("0;url=/about/"));
    let html = fs::read_to_string(out.join("about/index.html")).unwrap();
    assert!(html.contains("<title>New title</title>") && html.contains("Share me"));
    assert!(!fs::read_to_string(out.join("sitemap.xml"))
        .unwrap()
        .contains("about"));
    sqlx::query("UPDATE pages SET slug='old-about' WHERE published_slug=''")
        .execute(&pool)
        .await
        .unwrap();
    let home: String = sqlx::query_scalar("SELECT id FROM pages WHERE published_slug=''")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(matches!(
        published::publish_page(&pool, &home).await,
        Err(gesso_db::DbError::Address(found)) if found.kind == "redirect"
    ));
    sqlx::query("UPDATE pages SET seo_json='{}' WHERE id=?")
        .bind(&id)
        .execute(&pool)
        .await
        .unwrap();
    published::publish_page(&pool, &id).await.unwrap();
    publish_site(&pool, request(&out, &data)).await.unwrap();
    assert!(!out.join("old-about").exists());
}

#[tokio::test]
async fn editorial_approval_guards_publish_and_schedule_until_reviewed() {
    use serde_json::json;

    let env = editor_env().await;
    let fixture = fixture::seed(&env.pool).await;
    let id = fixture.draft_page_id;
    let writer = session(&env.pool, Role::Editor).await;
    let reviewer = session(&env.pool, Role::Editor).await;
    let owner = session(&env.pool, Role::Owner).await;
    let publish = format!("/api/editor/pages/{id}/publish");
    let request = |route: &str, session: &str, payload: serde_json::Value| {
        env.app.clone().oneshot(
            Request::post(format!("/api/editor/pages/{id}/{route}"))
                .header(header::HOST, "localhost:4848")
                .header(header::ORIGIN, "http://localhost:4848")
                .header(header::CONTENT_TYPE, "application/json")
                .header(
                    header::COOKIE,
                    format!("gesso_csrf={}; {session}", env.csrf),
                )
                .header("x-csrf-token", &env.csrf)
                .body(Body::from(payload.to_string()))
                .unwrap(),
        )
    };
    let page = gesso_db::pages::get(&env.pool, &id).await.unwrap().unwrap();
    let revision = gesso_db::approvals::revision(&page);
    let action =
        |name: &str, note: &str| json!({"action": name, "revision": revision, "note": note});
    let schedule = || json!({"publish_at":"2099-01-01T12:30:00.000Z","revision":revision});
    assert_eq!(
        request("schedule", &writer, schedule())
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    assert_eq!(
        request("approval", &writer, action("submit", ""))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    assert_eq!(
        gesso_db::schedules::status(&env.pool, &Target::page(&id))
            .await
            .unwrap()
            .unwrap()
            .1,
        "pending",
        "it goes if somebody approves it in time"
    );
    assert_eq!(
        request("schedule", &writer, schedule())
            .await
            .unwrap()
            .status(),
        StatusCode::CONFLICT
    );
    assert_eq!(
        env.post(&publish, Some(&owner), true).await,
        StatusCode::CONFLICT
    );
    assert_eq!(
        request("approval", &writer, action("approve", ""))
            .await
            .unwrap()
            .status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        request("approval", &writer, action("withdraw", ""))
            .await
            .unwrap()
            .status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        request(
            "approval",
            &reviewer,
            action("request_changes", "Clarify the title.")
        )
        .await
        .unwrap()
        .status(),
        StatusCode::OK
    );
    assert_eq!(
        env.post(&publish, Some(&writer), true).await,
        StatusCode::CONFLICT
    );
    assert_eq!(
        request("approval", &writer, action("submit", "Ready for review."))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    assert_eq!(
        request("approval", &reviewer, action("approve", ""))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    assert_eq!(
        request("schedule", &writer, schedule())
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );

    sqlx::query("UPDATE pages SET title = 'Changed draft' WHERE id = ?")
        .bind(&id)
        .execute(&env.pool)
        .await
        .unwrap();
    assert_eq!(
        request("approval", &reviewer, action("approve", ""))
            .await
            .unwrap()
            .status(),
        StatusCode::CONFLICT
    );
    assert_eq!(
        env.post(&publish, Some(&writer), true).await,
        StatusCode::CONFLICT
    );
    gesso_db::schedules::run_due(&env.pool, i64::MAX, || ())
        .await
        .unwrap();
    assert_eq!(
        gesso_db::schedules::status(&env.pool, &Target::page(&id))
            .await
            .unwrap()
            .unwrap()
            .1,
        "published"
    );
    // What was approved, and not what somebody changed after that.
    let live = published::page_by_slug(&env.pool, &fixture.site_id, "unreleased").await;
    assert_eq!(live.unwrap().unwrap().title, page.title);

    let revised_page = gesso_db::pages::get(&env.pool, &id).await.unwrap().unwrap();
    let withdraw =
        json!({"action":"withdraw", "revision":gesso_db::approvals::revision(&revised_page)});
    assert_eq!(
        request("approval", &owner, withdraw)
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    assert_eq!(
        env.post(&publish, Some(&writer), true).await,
        StatusCode::OK
    );
}

#[tokio::test]
async fn editorial_collaboration_persists_threads_inbox_and_personal_notifications() {
    let env = editor_env().await;
    let fixture = fixture::seed(&env.pool).await;
    let writer = session(&env.pool, Role::Editor).await;
    let reviewer = session(&env.pool, Role::Owner).await;
    let viewer = session(&env.pool, Role::Viewer).await;
    let page = gesso_db::pages::get(&env.pool, &fixture.draft_page_id)
        .await
        .unwrap()
        .unwrap();
    let comments = format!("/pages/{}/comments", page.id);
    let inbox = format!("/sites/{}/inbox", fixture.site_id);
    let approvals = format!("/pages/{}/approval", page.id);
    let send = |path: &str, auth: &str, payload: Option<serde_json::Value>| {
        let request = Request::builder()
            .method(if payload.is_some() {
                Method::POST
            } else {
                Method::GET
            })
            .uri(format!("/api/editor{path}"))
            .header(header::HOST, "localhost:4848")
            .header(header::ORIGIN, "http://localhost:4848")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::COOKIE, format!("gesso_csrf={}; {auth}", env.csrf))
            .header("x-csrf-token", &env.csrf)
            .body(payload.map_or_else(Body::empty, |value| Body::from(value.to_string())))
            .unwrap();
        let app = env.app.clone();
        async move {
            let response = app.oneshot(request).await.unwrap();
            let status = response.status();
            let bytes = axum::body::to_bytes(response.into_body(), 100_000)
                .await
                .unwrap();
            let body = serde_json::from_slice::<serde_json::Value>(&bytes).unwrap_or_default();
            (status, body)
        }
    };

    assert_eq!(send(&comments, "", None).await.0, StatusCode::UNAUTHORIZED);
    let create = json!({"nodeId":page.tree.id,"body":"  Please clarify this.  "});
    assert_eq!(
        send(&comments, &viewer, Some(create.clone())).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        send(
            &comments,
            &writer,
            Some(json!({"nodeId":new_id(),"body":"Invalid node"}))
        )
        .await
        .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let (status, thread) = send(&comments, &writer, Some(create)).await;
    assert_eq!(status, StatusCode::OK, "{thread}");
    assert_eq!(thread["nodeId"], page.tree.id);
    assert_eq!(thread["messages"][0]["body"], "Please clarify this.");
    let id = thread["id"].as_str().unwrap();
    let thread_path = format!("{comments}/{id}");
    let reply_path = format!("{thread_path}/replies");
    assert_eq!(
        send(&comments, &viewer, None).await.1["threads"][0]["id"],
        id
    );
    assert_eq!(send(&inbox, &viewer, None).await.0, StatusCode::FORBIDDEN);
    assert_eq!(
        send(&inbox, &reviewer, None).await.1["comments"][0]["id"],
        id
    );

    let (status, feed) = send("/notifications", &reviewer, None).await;
    assert_eq!(status, StatusCode::OK, "{feed}");
    assert_eq!(feed["unreadCount"], 1);
    assert_eq!(feed["notifications"][0]["kind"], "comment");
    assert_eq!(feed["notifications"][0]["threadId"], id);
    let read_path = format!(
        "/notifications/{}/read",
        feed["notifications"][0]["id"].as_str().unwrap()
    );
    assert_eq!(
        send(&read_path, &writer, Some(json!({}))).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        send(&read_path, &reviewer, Some(json!({}))).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        send("/notifications", &reviewer, None).await.1["unreadCount"],
        0
    );

    let other = format!("/pages/{}/comments/{id}/replies", fixture.about_id);
    assert_eq!(
        send(&other, &reviewer, Some(json!({"body":"Wrong page"})))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    let (_, replied) = send(&reply_path, &reviewer, Some(json!({"body":"Updated."}))).await;
    assert_eq!(replied["messages"][1]["body"], "Updated.");
    assert_eq!(
        send("/notifications", &writer, None).await.1["notifications"][0]["kind"],
        "reply"
    );

    let (_, resolved) = send(&thread_path, &writer, Some(json!({"action":"resolve"}))).await;
    assert_eq!(resolved["status"], "resolved");
    assert!(resolved["resolvedAt"].is_string());
    assert_eq!(send(&inbox, &reviewer, None).await.1["comments"], json!([]));
    assert_eq!(
        send(&reply_path, &reviewer, Some(json!({"body":"Too late"})))
            .await
            .0,
        StatusCode::CONFLICT
    );
    let (_, reopened) = send(&thread_path, &writer, Some(json!({"action":"reopen"}))).await;
    assert_eq!(reopened["status"], "open");

    let revision = gesso_db::approvals::revision(&page);
    let submit = || json!({"action":"submit","revision":revision,"note":"Ready"});
    assert_eq!(
        send(&approvals, &writer, Some(submit())).await.0,
        StatusCode::OK
    );
    assert_eq!(
        send("/notifications", &reviewer, None).await.1["notifications"][0]["kind"],
        "review_submitted"
    );
    assert_eq!(
        send(&inbox, &reviewer, None).await.1["reviews"][0]["status"],
        "in_review"
    );
    assert_eq!(
        send(
            &approvals,
            &reviewer,
            Some(json!({"action":"request_changes","revision":revision,"note":"Add context"}))
        )
        .await
        .0,
        StatusCode::OK
    );
    let (_, inbox) = send(&inbox, &writer, None).await;
    assert_eq!(inbox["reviews"][0]["status"], "changes_requested");
    assert_eq!(inbox["reviews"][0]["note"], "Add context");
    assert_eq!(send(&approvals, &viewer, None).await.1["note"], "");
    let (_, feed) = send("/notifications", &writer, None).await;
    assert_eq!(feed["unreadCount"], 2);
    assert_eq!(feed["notifications"][0]["kind"], "changes_requested");
    assert_eq!(
        send("/notifications/read-all", &writer, Some(json!({})))
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        send("/notifications", &writer, None).await.1["unreadCount"],
        0
    );
    assert_eq!(
        send("/notifications", &reviewer, None).await.1["unreadCount"],
        3
    );
    assert_eq!(
        send("/notifications", &viewer, None).await.1["unreadCount"],
        0
    );
}

/// These files were written by the version before starters came with a theme.
/// Upgrading must not change how such a site looks.
#[tokio::test]
async fn a_site_from_before_starter_themes_keeps_its_exact_pages() {
    let page = include_str!("tests/before_themes/page.json");
    let seo = include_str!("tests/before_themes/seo.json");
    for (look, golden) in [
        (
            include_str!("tests/before_themes/menu.look.json"),
            include_str!("tests/before_themes/menu.html"),
        ),
        (
            include_str!("tests/before_themes/theme.look.json"),
            include_str!("tests/before_themes/theme.html"),
        ),
    ] {
        let pool = pool().await;
        let site = fixture::site(&pool, "acme.test").await;
        let id = fixture::page(
            &pool,
            &site,
            "",
            "Home",
            serde_json::from_str(page).unwrap(),
        )
        .await;
        sqlx::query("UPDATE pages SET seo_json = ? WHERE id = ?")
            .bind(seo)
            .bind(&id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO site_appearance (site_id, revision, document) VALUES (?, 1, ?)")
            .bind(&site)
            .bind(look)
            .execute(&pool)
            .await
            .unwrap();
        published::publish_page(&pool, &id).await.unwrap();
        // What the update to pages that tell more leaves behind on such a site.
        sqlx::query("UPDATE sites SET tells_since = CAST(unixepoch() + 60 AS INTEGER) * 1000")
            .execute(&pool)
            .await
            .unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let out = tmp.path().join("dist");
        publish_site(&pool, request(&out, &tmp.path().join("data")))
            .await
            .unwrap();
        let mut html = fs::read_to_string(out.join("index.html")).unwrap();
        // Since then the content is marked for screen readers and the keyboard.
        let rule = html.find(".site-skip{").unwrap();
        let rest = html[rule..].find("</style>").unwrap();
        html.replace_range(rule..rule + rest, "");
        for new in [
            "<a class=\"site-skip\" href=\"#site-content\">Skip to content</a>",
            "<main id=\"site-content\">",
            "</main>",
        ] {
            assert_eq!(html.matches(new).count(), 1, "{new}");
            html = html.replace(new, "");
        }
        assert_eq!(html, golden);
    }
}
