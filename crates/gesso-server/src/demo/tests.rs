use super::words::PATH;
use super::{front, Demo, LASTS_MS};
use crate::config::{test_config, Config};
use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use axum::Router;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tower::ServiceExt;

const CSRF: &str = "gesso_csrf=0000000000000000000000000000000000000000000000000000000000000000";

fn config(root: &Path) -> Config {
    Config {
        demo: true,
        data_dir: root.to_owned(),
        database_url: None,
        public_dir: None,
        secret: None,
        ..test_config()
    }
}

async fn demo(root: &Path, lasts_ms: i64) -> (Arc<Demo>, Router) {
    let demo = Demo::open(config(root), root.join("demo"), lasts_ms)
        .await
        .unwrap();
    let router = front::router(demo.clone());
    (demo, router)
}

struct Answer {
    status: StatusCode,
    headers: axum::http::HeaderMap,
    text: String,
}

impl Answer {
    fn header(&self, name: &str) -> &str {
        self.headers
            .get(name)
            .map_or("", |v| v.to_str().unwrap_or(""))
    }

    fn json(&self) -> Value {
        serde_json::from_str(&self.text).unwrap()
    }
}

async fn send(app: &Router, request: axum::http::request::Builder, body: Body) -> Answer {
    let answer = app
        .clone()
        .oneshot(request.body(body).unwrap())
        .await
        .unwrap();
    let (parts, body) = answer.into_parts();
    let bytes = axum::body::to_bytes(body, 16 * 1024 * 1024).await.unwrap();
    Answer {
        status: parts.status,
        headers: parts.headers,
        text: String::from_utf8_lossy(&bytes).into_owned(),
    }
}

async fn get(app: &Router, path: &str, cookie: &str) -> Answer {
    let request = Request::builder()
        .uri(path)
        .header(header::HOST, "localhost:4848")
        .header(header::COOKIE, cookie);
    send(app, request, Body::empty()).await
}

async fn post(app: &Router, path: &str, cookie: &str, body: Value) -> Answer {
    let request = Request::builder()
        .method(Method::POST)
        .uri(path)
        .header(header::HOST, "localhost:4848")
        .header(header::COOKIE, format!("{cookie}; {CSRF}"))
        .header("x-csrf-token", &CSRF["gesso_csrf=".len()..])
        .header(header::CONTENT_TYPE, "application/json");
    send(app, request, Body::from(body.to_string())).await
}

/// Press the button. Returns the cookie.
async fn enter(app: &Router) -> String {
    let answer = post(app, PATH, "", json!({})).await;
    assert_eq!(answer.status, StatusCode::SEE_OTHER, "{}", answer.text);
    assert_eq!(answer.header("location"), "/editor/");
    let cookie = answer.header("set-cookie");
    cookie.split(';').next().unwrap().to_owned()
}

#[tokio::test]
async fn a_visitor_gets_a_published_site_and_an_account_of_their_own() {
    let tmp = tempfile::tempdir().unwrap();
    let (demo, app) = demo(tmp.path(), LASTS_MS).await;
    let welcome = get(&app, PATH, "").await;
    assert_eq!(welcome.status, StatusCode::OK);
    assert!(welcome.text.contains("Open the editor"), "{}", welcome.text);
    assert_eq!(welcome.header("referrer-policy"), "same-origin");
    assert!(welcome
        .header("content-security-policy")
        .contains("default-src 'self'"));

    let one = enter(&app).await;
    let two = enter(&app).await;
    assert_ne!(one, two);
    let me = get(&app, "/api/auth/me", &one).await.json();
    assert_eq!(me["name"], "Guest 1");
    assert_eq!(me["role"], "editor");
    assert_eq!(
        get(&app, "/api/auth/me", &two).await.json()["name"],
        "Guest 2"
    );
    // Nobody sees where the others sit.
    let mine = get(&app, "/api/auth/account", &one).await.json();
    assert_eq!(mine["devices"].as_array().unwrap().len(), 1, "{mine}");
    for closed in [
        "/api/auth/users",
        "/api/editor/audit",
        "/api/editor/webhooks",
        "/api/editor/backups",
        "/api/editor/deploy",
    ] {
        let answer = get(&app, closed, &one).await;
        assert_eq!(answer.status, StatusCode::FORBIDDEN, "{closed}");
    }

    let home = get(&app, "/", &one).await;
    assert_eq!(home.status, StatusCode::OK, "{}", home.text);
    assert_eq!(home.header("x-robots-tag"), "noindex, nofollow");
    let sites = get(&app, "/api/editor/sites", &one).await.json();
    assert_eq!(sites["sites"][0]["name"], "Gesso demo", "{sites}");
    let drafts: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM pages WHERE published_at IS NULL)
              + (SELECT count(*) FROM items WHERE published_at IS NULL)",
    )
    .fetch_one(&demo.shown().state.pool)
    .await
    .unwrap();
    assert_eq!(drafts, 0, "everything of the starter is online");
}

#[tokio::test]
async fn pages_of_visitors_are_not_shown_to_people_who_follow_a_link() {
    let tmp = tempfile::tempdir().unwrap();
    let (_demo, app) = demo(tmp.path(), LASTS_MS).await;
    let guest = enter(&app).await;
    let made = json!({ "title": "Your bank", "slug": "bank" });
    let page = post(&app, "/api/editor/pages", &guest, made).await.json();
    let id = page["id"].as_str().unwrap();
    let done = post(
        &app,
        &format!("/api/editor/pages/{id}/publish"),
        &guest,
        json!({}),
    )
    .await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.text);

    assert_eq!(get(&app, "/bank/", &guest).await.status, StatusCode::OK);
    for path in [
        "/bank/",
        "/bank",
        "/feed.xml",
        "/forms/x",
        "/editor/",
        "/editor",
    ] {
        let answer = get(&app, path, "").await;
        assert_eq!(answer.status, StatusCode::SEE_OTHER, "{path}");
        assert_eq!(answer.header("location"), "/demo?again", "{path}");
        assert!(!answer.text.contains("Your bank"));
    }
    assert_eq!(get(&app, "/", "").await.header("location"), "/demo");
    let forged = format!("__Host-gesso_session={}", "a".repeat(43));
    assert_eq!(
        get(&app, "/bank/", &forged).await.status,
        StatusCode::SEE_OTHER
    );

    // A file opened by itself is a page. As a picture on the canvas, which
    // has no cookies, it is not.
    for (dest, status) in [
        ("document", StatusCode::SEE_OTHER),
        ("iframe", StatusCode::SEE_OTHER),
        ("image", StatusCode::NOT_FOUND),
    ] {
        let request = Request::builder()
            .uri("/media/none.png")
            .header("sec-fetch-dest", dest);
        assert_eq!(
            send(&app, request, Body::empty()).await.status,
            status,
            "{dest}"
        );
    }
    // Files of the editor itself are the same for everybody.
    assert_eq!(get(&app, "/healthz", "").await.text, "ok");
    assert_eq!(
        get(&app, "/demo/style.css", "").await.status,
        StatusCode::OK
    );
}

#[tokio::test]
async fn the_door_opens_only_from_its_own_page() {
    let tmp = tempfile::tempdir().unwrap();
    let (demo, app) = demo(tmp.path(), LASTS_MS).await;
    for origin in ["https://elsewhere.example", "null"] {
        let request = Request::builder()
            .method(Method::POST)
            .uri(PATH)
            .header(header::HOST, "localhost:4848")
            .header(header::ORIGIN, origin);
        let answer = send(&app, request, Body::empty()).await;
        assert_eq!(answer.status, StatusCode::FORBIDDEN);
        assert_eq!(answer.header("set-cookie"), "");
    }
    assert_eq!(demo.shown().guests(), 0);
}

#[tokio::test]
async fn an_hour_after_the_first_visitor_the_site_is_new() {
    let tmp = tempfile::tempdir().unwrap();
    let (demo, app) = demo(tmp.path(), 1500).await;
    let first = demo.shown();
    // Nobody came, so there is nothing to reset.
    tokio::time::sleep(Duration::from_millis(1600)).await;
    assert!(Arc::ptr_eq(&first, &demo.shown()));
    assert!(first.ms_left(gesso_db::now_ms()) > 1500);

    let guest = enter(&app).await;
    let made = json!({ "title": "Mine", "slug": "mine" });
    let page = post(&app, "/api/editor/pages", &guest, made).await;
    assert_eq!(page.status, StatusCode::CREATED, "{}", page.text);
    for _ in 0..200 {
        if !Arc::ptr_eq(&first, &demo.shown()) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let second = demo.shown();
    assert!(!Arc::ptr_eq(&first, &second), "no reset");
    assert_ne!(first.dir, second.dir);
    assert_eq!(second.guests(), 0);
    let gone = get(&app, "/editor/", &guest).await;
    assert_eq!(gone.header("location"), "/demo?again");
    let kept: i64 = sqlx::query_scalar("SELECT count(*) FROM pages WHERE slug = 'mine'")
        .fetch_one(&second.state.pool)
        .await
        .unwrap();
    assert_eq!(kept, 0);
}

#[tokio::test]
async fn a_computer_that_slept_resets_at_the_next_request() {
    let tmp = tempfile::tempdir().unwrap();
    let (demo, app) = demo(tmp.path(), LASTS_MS).await;
    enter(&app).await;
    let first = demo.shown();
    first.extend(gesso_db::now_ms() - 1);
    let answers = tokio::join!(
        get(&app, PATH, ""),
        get(&app, PATH, ""),
        get(&app, PATH, "")
    );
    assert_eq!(answers.0.status, StatusCode::OK);
    assert!(
        answers.0.text.contains("in 60 minutes"),
        "{}",
        answers.0.text
    );
    assert!(!Arc::ptr_eq(&first, &demo.shown()));
    let sites = std::fs::read_dir(tmp.path().join("demo"))
        .unwrap()
        .filter(|e| super::stage::is_stage(e.as_ref().unwrap().file_name().to_str().unwrap()))
        .count();
    assert_eq!(sites, 2, "three requests make one new site");
}

#[tokio::test]
async fn an_hour_takes_a_limited_amount_of_files_and_people() {
    let tmp = tempfile::tempdir().unwrap();
    let (demo, app) = demo(tmp.path(), LASTS_MS).await;
    let guest = enter(&app).await;
    let stage = demo.shown();
    assert!(stage.state.config.media_max_bytes <= 5 * 1024 * 1024);
    assert!(stage.state.config.media_max_av_bytes <= 2 * 1024 * 1024);

    let unknown = Request::builder()
        .method(Method::POST)
        .uri("/api/editor/media");
    let stream = tokio_stream::iter([Ok::<_, std::io::Error>("x")]);
    let answer = send(&app, unknown, Body::from_stream(stream)).await;
    assert_eq!(answer.status, StatusCode::BAD_REQUEST);

    assert!(stage.take(super::stage::MAX_BYTES - 1000));
    let big = json!({ "title": "x".repeat(2000), "slug": "big" });
    let full = post(&app, "/api/editor/pages", &guest, big).await;
    assert_eq!(full.status, StatusCode::INSUFFICIENT_STORAGE);
    assert!(full.text.contains("starts over soon"), "{}", full.text);
    // Reading goes on.
    assert_eq!(get(&app, "/", &guest).await.status, StatusCode::OK);

    while stage.admit("192.0.2.1".parse().unwrap()).is_ok() {}
    assert_eq!(
        stage.admit("192.0.2.1".parse().unwrap()),
        Err(super::stage::Full::Address)
    );
    for n in 0..=255 {
        while stage
            .admit(std::net::Ipv4Addr::new(198, 51, 100, n).into())
            .is_ok()
        {}
    }
    let shut = post(&app, PATH, "", json!({})).await;
    assert_eq!(shut.status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(shut.text.contains("The demo is full"), "{}", shut.text);
}

#[test]
fn only_its_own_folders_are_removed() {
    let tmp = tempfile::tempdir().unwrap();
    let id = gesso_core::content::new_id();
    for name in [format!("site-{id}"), "site-mine".into(), "photos".into()] {
        std::fs::create_dir(tmp.path().join(name)).unwrap();
    }
    super::sweep(tmp.path(), None);
    assert!(!tmp.path().join(format!("site-{id}")).exists());
    assert!(tmp.path().join("site-mine").exists());
    assert!(tmp.path().join("photos").exists());
}

#[test]
fn minutes_are_rounded_up() {
    use super::words::minutes;
    assert_eq!(minutes(0), "in a minute");
    assert_eq!(minutes(60_000), "in a minute");
    assert_eq!(minutes(60_001), "in 2 minutes");
    assert_eq!(minutes(LASTS_MS), "in 60 minutes");
}
