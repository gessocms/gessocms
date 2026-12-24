use super::guests::{Limits, IDLE_MS};
use super::words::PATH;
use super::{front, Demo, Stage, LASTS_MS};
use crate::config::{test_config, Config};
use crate::media::decode_cost;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{header, Method, Request, StatusCode};
use axum::Router;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;
use tower::ServiceExt;

const CSRF: &str = "gesso_csrf=0000000000000000000000000000000000000000000000000000000000000000";

pub(super) fn config(root: &Path) -> Config {
    Config {
        demo: true,
        data_dir: root.to_owned(),
        database_url: None,
        public_dir: None,
        secret: None,
        media_memory_mib: None,
        ..test_config()
    }
}

pub(super) async fn demo(root: &Path, lasts_ms: i64) -> (Arc<Demo>, Router) {
    demo_with(root, lasts_ms, Limits::default()).await
}

async fn demo_with(root: &Path, lasts_ms: i64, limits: Limits) -> (Arc<Demo>, Router) {
    let demo = Demo::open(config(root), root.join("demo"), lasts_ms, limits)
        .await
        .unwrap();
    let router = front::router(demo.clone());
    (demo, router)
}

#[derive(Debug)]
pub(super) struct Answer {
    pub(super) status: StatusCode,
    headers: axum::http::HeaderMap,
    text: String,
}

impl Answer {
    fn header(&self, name: &str) -> &str {
        self.headers
            .get(name)
            .map_or("", |v| v.to_str().unwrap_or(""))
    }

    pub(super) fn json(&self) -> Value {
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

pub(super) async fn get(app: &Router, path: &str, cookie: &str) -> Answer {
    let request = Request::builder()
        .uri(path)
        .header(header::HOST, "localhost:4848")
        .header(header::COOKIE, cookie);
    send(app, request, Body::empty()).await
}

pub(super) fn signed(
    method: Method,
    path: impl AsRef<str>,
    cookie: &str,
) -> axum::http::request::Builder {
    Request::builder()
        .method(method)
        .uri(path.as_ref())
        .header(header::HOST, "localhost:4848")
        .header(header::COOKIE, format!("{cookie}; {CSRF}"))
        .header("x-csrf-token", &CSRF["gesso_csrf=".len()..])
}

async fn post(app: &Router, path: &str, cookie: &str, body: Value) -> Answer {
    let request =
        signed(Method::POST, path, cookie).header(header::CONTENT_TYPE, "application/json");
    send(app, request, Body::from(body.to_string())).await
}

/// Press the button. Returns the cookie.
pub(super) async fn enter(app: &Router) -> String {
    come_from(app, "192.0.2.1").await.unwrap()
}

/// Press the button on a computer with this address.
async fn come_from(app: &Router, ip: &str) -> Result<String, Answer> {
    let from = std::net::SocketAddr::new(ip.parse().unwrap(), 5000);
    let request = Request::builder()
        .method(Method::POST)
        .uri(PATH)
        .header(header::HOST, "localhost:4848")
        .extension(ConnectInfo(from));
    let answer = send(app, request, Body::empty()).await;
    if answer.status != StatusCode::SEE_OTHER {
        return Err(answer);
    }
    assert_eq!(answer.header("location"), "/editor/");
    let cookie = answer.header("set-cookie");
    Ok(cookie.split(';').next().unwrap().to_owned())
}

impl Demo {
    fn site(&self) -> Arc<Stage> {
        self.shown().expect("the demo has a site")
    }
}

/// An item with 500 KB of text. Returns the address that copies it.
async fn large_item(demo: &Demo, app: &Router, guest: &str) -> String {
    let authors: String = sqlx::query_scalar("SELECT id FROM collections WHERE name = 'Authors'")
        .fetch_one(&demo.site().state.pool)
        .await
        .unwrap();
    let path = format!("/api/editor/collections/{authors}/items");
    let item = json!({ "slug": "big", "data": { "name": "Big", "bio": "x".repeat(500_000) } });
    let made = post(app, &path, guest, item).await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.text);
    let id = made.json()["id"].as_str().unwrap().to_owned();
    format!("/api/editor/items/{id}/duplicate")
}

/// Copy until it is refused. Returns how many copies there are, and why.
async fn copy_all(app: &Router, copy: &str, guest: &str) -> (usize, Answer) {
    for n in 0.. {
        let answer = post(app, copy, guest, json!({})).await;
        match answer.status {
            StatusCode::CREATED => {}
            StatusCode::TOO_MANY_REQUESTS => tokio::time::sleep(Duration::from_millis(50)).await,
            _ => return (n, answer),
        }
        assert!(n < 1000, "no limit");
    }
    unreachable!()
}

const MIB: u64 = 1024 * 1024;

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
    .fetch_one(&demo.site().state.pool)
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
    assert_eq!(demo.site().guests.count(), 0);
}

#[tokio::test]
async fn an_hour_after_the_first_visitor_the_site_is_new() {
    let tmp = tempfile::tempdir().unwrap();
    let (demo, app) = demo(tmp.path(), 1500).await;
    let first = demo.site();
    // Nobody came, so there is nothing to reset.
    tokio::time::sleep(Duration::from_millis(1600)).await;
    assert!(Arc::ptr_eq(&first, &demo.site()));
    assert!(first.ms_left(gesso_db::now_ms()) > 1500);

    let guest = enter(&app).await;
    let made = json!({ "title": "Mine", "slug": "mine" });
    let page = post(&app, "/api/editor/pages", &guest, made).await;
    assert_eq!(page.status, StatusCode::CREATED, "{}", page.text);
    for _ in 0..200 {
        if !Arc::ptr_eq(&first, &demo.site()) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let second = demo.site();
    assert!(!Arc::ptr_eq(&first, &second), "no reset");
    assert_ne!(first.dir, second.dir);
    assert_eq!(second.guests.count(), 0);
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
    let first = demo.site();
    first.end_by(gesso_db::now_ms() - 1);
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
    assert!(!Arc::ptr_eq(&first, &demo.site()));
    assert_eq!(sites(tmp.path()), 2, "three requests make one new site");
}

#[tokio::test]
async fn files_are_small_and_a_body_of_unknown_length_is_counted() {
    let tmp = tempfile::tempdir().unwrap();
    let (demo, app) = demo(tmp.path(), LASTS_MS).await;
    let guest = enter(&app).await;
    let stage = demo.site();
    assert!(stage.state.config.media_max_bytes <= 5 * 1024 * 1024);
    assert!(stage.state.config.media_max_av_bytes <= 2 * 1024 * 1024);

    let send_all = |mib: usize| {
        let chunks = (0..mib).map(|_| Ok::<_, std::io::Error>(vec![b'x'; 1024 * 1024]));
        let request = signed(Method::POST, "/api/editor/sites/none/imports", &guest)
            .header(header::CONTENT_TYPE, "application/json");
        send(&app, request, Body::from_stream(tokio_stream::iter(chunks)))
    };
    // Refused before anybody reads it, so it costs nothing.
    let before = stage.guests.used();
    assert_ne!(send_all(200).await.status, StatusCode::INSUFFICIENT_STORAGE);
    assert!(
        stage.guests.used() < before + MIB,
        "{}",
        stage.guests.used()
    );

    let site: String = sqlx::query_scalar("SELECT id FROM sites")
        .fetch_one(&stage.state.pool)
        .await
        .unwrap();
    let mut form =
        b"--x\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.csv\"\r\n\r\n"
            .to_vec();
    form.resize(1024 * 1024, b'x');
    let chunks = (0..200).map(move |_| Ok::<_, std::io::Error>(form.clone()));
    let request = signed(
        Method::POST,
        format!("/api/editor/sites/{site}/imports"),
        &guest,
    )
    .header(header::CONTENT_TYPE, "multipart/form-data; boundary=x");
    let full = send(&app, request, Body::from_stream(tokio_stream::iter(chunks))).await;
    assert_eq!(
        full.status,
        StatusCode::INSUFFICIENT_STORAGE,
        "{}",
        full.text
    );
    assert!(full.text.contains("all the room"), "{}", full.text);
    let used = stage.guests.used();
    let share = Limits::default().bytes;
    assert!((share - 2 * MIB..=share).contains(&used), "{used}");
}

/// A photo as phones take it, 4032 by 3024.
#[tokio::test]
async fn a_photo_from_a_phone_fits() {
    let tmp = tempfile::tempdir().unwrap();
    let (demo, app) = demo(tmp.path(), LASTS_MS).await;
    let guest = enter(&app).await;
    let media = &demo.site().state.media;
    let of = |pixels| decode_cost(pixels, media.limits.max_bytes as u64);
    assert_eq!(media.share(of(4032 * 3024)), Some(of(4032 * 3024)));
    assert!(media.memory_total < 2 * of(4032 * 3024), "one at a time");

    let photo = |width, height| {
        let mut jpeg = std::io::Cursor::new(Vec::new());
        let plain = image::RgbImage::from_pixel(width, height, image::Rgb([200, 90, 40]));
        plain.write_to(&mut jpeg, image::ImageFormat::Jpeg).unwrap();
        jpeg.into_inner()
    };
    let upload = |file: Vec<u8>| {
        let mut form =
            b"--x\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.jpg\"\r\n\r\n"
                .to_vec();
        form.extend(file);
        form.extend(b"\r\n--x--\r\n");
        let request = signed(Method::POST, "/api/editor/media", &guest)
            .header(header::CONTENT_TYPE, "multipart/form-data; boundary=x");
        send(&app, request, Body::from(form))
    };
    let taken = upload(photo(4032, 3024)).await;
    assert_eq!(taken.status, StatusCode::CREATED, "{}", taken.text);
    let large = upload(photo(4400, 3000)).await;
    assert_eq!(large.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(large.text.contains("12 megapixels"), "{}", large.text);
}

/// Reading and leaving work when somebody has used up their share.
#[tokio::test]
async fn whoever_has_no_room_left_can_still_read_and_leave() {
    let tmp = tempfile::tempdir().unwrap();
    let limits = Limits {
        bytes: 1,
        ..Limits::default()
    };
    let (demo, app) = demo_with(tmp.path(), LASTS_MS, limits).await;
    let guest = enter(&app).await;
    let pool = demo.site().state.pool.clone();
    let page: String = sqlx::query_scalar("SELECT id FROM pages WHERE slug = ''")
        .fetch_one(&pool)
        .await
        .unwrap();
    let change = post(
        &app,
        "/api/editor/pages",
        &guest,
        json!({ "title": "Late" }),
    )
    .await;
    assert_eq!(change.status, StatusCode::INSUFFICIENT_STORAGE);
    let bound = format!("/api/editor/pages/{page}/bound");
    let read = post(&app, &bound, &guest, json!({ "nodes": [] })).await;
    assert_ne!(
        read.status,
        StatusCode::INSUFFICIENT_STORAGE,
        "{}",
        read.text
    );
    let out = post(&app, "/api/auth/logout", &guest, json!({})).await;
    assert!(out.status.is_success(), "{}", out.text);
    // Now they are outside, and nobody tells them to sign in.
    let after = get(&app, "/api/editor/pages", &guest).await;
    assert_eq!(after.status, StatusCode::UNAUTHORIZED);
    let after = after.json();
    assert_eq!(after["error"], "demo_over");
    assert!(after["message"].as_str().unwrap().contains("starts over"));
}

/// What nobody was let in to send is not taken from those who were.
#[tokio::test]
async fn strangers_use_up_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let (demo, app) = demo(tmp.path(), LASTS_MS).await;
    let announced = Limits::default().all.bytes.to_string();
    let forged = format!("__Host-gesso_session={}", "a".repeat(43));
    for cookie in ["", forged.as_str()] {
        for path in ["/api/x", "/api/editor/pages", "/graphql", "/forms/x"] {
            let request =
                signed(Method::POST, path, cookie).header(header::CONTENT_LENGTH, &announced);
            let long = Body::from_stream(tokio_stream::iter([Ok::<_, std::io::Error>("x")]));
            send(&app, request, long).await;
        }
    }
    assert_eq!(demo.site().guests.used(), 0);

    let guest = enter(&app).await;
    // Announced by a guest, and never sent.
    let request = Request::builder()
        .method(Method::POST)
        .uri("/api/x")
        .header(header::COOKIE, &guest)
        .header(header::CONTENT_LENGTH, &announced);
    let nothing = Body::from_stream(tokio_stream::iter([Ok::<_, std::io::Error>("x")]));
    send(&app, request, nothing).await;
    let page = json!({ "title": "Mine", "slug": "mine" });
    let saved = post(&app, "/api/editor/pages", &guest, page).await;
    assert_eq!(saved.status, StatusCode::CREATED, "{}", saved.text);
}

#[tokio::test]
async fn small_requests_that_store_much_are_counted_for_who_sent_them() {
    let tmp = tempfile::tempdir().unwrap();
    let mut limits = Limits {
        bytes: 6 * MIB,
        ..Limits::default()
    };
    limits.near.bytes = 9 * MIB;
    let (demo, app) = demo_with(tmp.path(), LASTS_MS, limits).await;
    let greedy = enter(&app).await;
    let copy = large_item(&demo, &app, &greedy).await;
    let (copies, why) = copy_all(&app, &copy, &greedy).await;
    assert!((5..=11).contains(&copies), "{copies}");
    assert_eq!(why.status, StatusCode::INSUFFICIENT_STORAGE, "{}", why.text);
    assert!(why.text.contains("all the room"), "{}", why.text);
    // A second account brings what is left for the address, and no more.
    let again = enter(&app).await;
    let (more, _) = copy_all(&app, &copy, &again).await;
    assert!(more < copies, "{more} after {copies}");

    let other = come_from(&app, "198.51.100.7").await.unwrap();
    let page = json!({ "title": "Other", "slug": "other" });
    let saved = post(&app, "/api/editor/pages", &other, page).await;
    assert_eq!(saved.status, StatusCode::CREATED, "{}", saved.text);
    let left = demo.site().ms_left(gesso_db::now_ms());
    assert!(left > super::HURRY_MS, "the hour goes on: {left}");
    // Making room is still possible.
    let id = copy.split('/').nth(4).unwrap();
    let request = signed(Method::DELETE, format!("/api/editor/items/{id}"), &greedy)
        .header(header::CONTENT_TYPE, "application/json");
    let gone = send(&app, request, Body::empty()).await;
    assert_ne!(
        gone.status,
        StatusCode::INSUFFICIENT_STORAGE,
        "{}",
        gone.text
    );
}

#[tokio::test]
async fn a_full_site_starts_over_early() {
    let tmp = tempfile::tempdir().unwrap();
    let limits = Limits {
        database: 14 * MIB,
        ..Limits::default()
    };
    let (demo, app) = demo_with(tmp.path(), LASTS_MS, limits).await;
    let guest = enter(&app).await;
    let copy = large_item(&demo, &app, &guest).await;
    let (_, why) = copy_all(&app, &copy, &guest).await;
    assert_eq!(why.status, StatusCode::INSUFFICIENT_STORAGE, "{}", why.text);
    assert!(why.text.contains("starts over soon"), "{}", why.text);
    let file = |stage: &Stage| std::fs::metadata(stage.dir.join("gesso.db")).unwrap().len();
    let first = demo.site();
    assert!(file(&first) <= limits.database, "{}", file(&first));
    // Reading goes on, and people still get in.
    assert_eq!(get(&app, "/", &guest).await.status, StatusCode::OK);
    enter(&app).await;

    let left = first.ms_left(gesso_db::now_ms());
    assert!(left <= super::HURRY_MS, "{left}");
    first.end_by(gesso_db::now_ms());
    demo.sooner.notify_waiters();
    // The timer that waits for the end of the hour hears of it.
    for _ in 0..200 {
        if !Arc::ptr_eq(&first, &demo.site()) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let second = demo.site();
    assert!(!Arc::ptr_eq(&first, &second), "no reset");
    assert!(file(&second) < 7 * MIB, "{}", file(&second));
    let guest = enter(&app).await;
    let page = json!({ "title": "New", "slug": "new" });
    let saved = post(&app, "/api/editor/pages", &guest, page).await;
    assert_eq!(saved.status, StatusCode::CREATED, "{}", saved.text);
}

#[tokio::test]
async fn a_folder_that_is_too_large_takes_nothing_more() {
    let tmp = tempfile::tempdir().unwrap();
    let limits = Limits {
        folder: 20 * MIB,
        ..Limits::default()
    };
    let (demo, app) = demo_with(tmp.path(), LASTS_MS, limits).await;
    let guest = enter(&app).await;
    let stage = demo.site();
    std::fs::write(stage.dir.join("media/large"), vec![0; 20 * 1024 * 1024]).unwrap();
    let page = json!({ "title": "New", "slug": "new" });
    let refused = post(&app, "/api/editor/pages", &guest, page).await;
    assert_eq!(refused.status, StatusCode::INSUFFICIENT_STORAGE);
    assert!(stage.ms_left(gesso_db::now_ms()) <= super::HURRY_MS);
}

fn sites(root: &Path) -> usize {
    std::fs::read_dir(root.join("demo"))
        .unwrap()
        .filter(|e| super::stage::is_stage(e.as_ref().unwrap().file_name().to_str().unwrap()))
        .count()
}

#[tokio::test]
async fn the_old_site_goes_when_there_is_no_room_for_the_new_one() {
    let tmp = tempfile::tempdir().unwrap();
    let (demo, app) = demo(tmp.path(), LASTS_MS).await;
    let guest = enter(&app).await;
    let first = demo.site();
    demo.broken.store(1, Ordering::SeqCst);
    first.end_by(gesso_db::now_ms() - 1);
    let welcome = get(&app, PATH, "").await;
    assert_eq!(welcome.status, StatusCode::OK, "{}", welcome.text);
    let second = demo.site();
    assert!(!Arc::ptr_eq(&first, &second));
    assert!(!first.dir.exists(), "the old site is gone first");
    assert_eq!(get(&app, "/", &guest).await.status, StatusCode::SEE_OTHER);

    // Still none after that: the start page says so, and nothing old is shown.
    let guest = enter(&app).await;
    demo.broken.store(3, Ordering::SeqCst);
    second.end_by(gesso_db::now_ms() - 1);
    for path in [PATH, "/", "/editor/"] {
        let away = get(&app, path, &guest).await;
        assert_eq!(away.status, StatusCode::SERVICE_UNAVAILABLE, "{path}");
        assert!(away.text.contains("set up again"), "{}", away.text);
        assert_eq!(away.header("retry-after"), "60");
        assert!(!away.text.contains("<img"), "nothing can answer for it");
    }
    let api = get(&app, "/api/editor/sites", &guest).await;
    assert_eq!(api.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(get(&app, "/healthz", "").await.text, "ok");
    assert!(come_from(&app, "192.0.2.9").await.is_err());
    assert_eq!(sites(tmp.path()), 0, "nothing takes up the disk");
    // Many requests in that minute do not make many attempts.
    assert_eq!(demo.broken.load(Ordering::SeqCst), 1);

    demo.retry_at.store(0, Ordering::SeqCst);
    get(&app, PATH, "").await;
    assert!(demo.shown().is_none());
    demo.retry_at.store(0, Ordering::SeqCst);
    assert_eq!(get(&app, PATH, "").await.status, StatusCode::OK);
    enter(&app).await;
}

#[tokio::test]
async fn one_connection_cannot_take_all_places() {
    let tmp = tempfile::tempdir().unwrap();
    let mut limits = Limits::default();
    limits.near.guests = 3;
    let (demo, app) = demo_with(tmp.path(), LASTS_MS, limits).await;
    let mut inside = Vec::new();
    for net in 0..10 {
        inside.extend(come_from(&app, &format!("2001:db8:1:{net}::1")).await.ok());
    }
    assert_eq!(inside.len(), 3);
    let refused = come_from(&app, "2001:db8:1:77::1").await.unwrap_err();
    // The button itself has a limit, for a whole /48.
    assert_eq!(refused.status, StatusCode::TOO_MANY_REQUESTS);
    assert!(refused.text.contains("at once"), "{}", refused.text);
    let honest = come_from(&app, "203.0.113.9").await.unwrap();

    // Who does nothing for a while makes room, and has no account any more.
    let stage = demo.site();
    let now = gesso_db::now_ms();
    let pass = |cookie: &str| {
        let mut headers = axum::http::HeaderMap::new();
        headers.insert(header::COOKIE, cookie.parse().unwrap());
        crate::auth::demo_pass(&headers).unwrap()
    };
    assert!(stage.guests.seen(&pass(&inside[0]), now - IDLE_MS - 1000));
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let next = come_from(&app, "2001:db8:1:78::1").await;
    assert!(next.is_ok(), "{}", next.err().unwrap().text);
    assert_eq!(
        get(&app, "/editor/", &inside[0]).await.status,
        StatusCode::SEE_OTHER
    );
    let me = get(&app, "/api/auth/me", &inside[0]).await;
    assert_eq!(me.status, StatusCode::UNAUTHORIZED);
    assert_eq!(get(&app, "/editor/", &honest).await.status, StatusCode::OK);
}

#[tokio::test]
async fn nothing_of_the_site_stays_in_other_caches_or_comes_from_other_sites() {
    let tmp = tempfile::tempdir().unwrap();
    let (demo, app) = demo(tmp.path(), LASTS_MS).await;
    let guest = enter(&app).await;
    let pool = &demo.site().state.pool;
    let (site, about): (String, String) =
        sqlx::query_as("SELECT site_id, id FROM pages WHERE slug = 'about'")
            .fetch_one(pool)
            .await
            .unwrap();
    let image = json!({ "id": gesso_core::content::new_id(), "kind": "image", "children": [],
        "props": { "src": "https://tracker.example/p.png", "alt": "" } });
    let root: String = sqlx::query_scalar("SELECT tree_json ->> 'id' FROM pages WHERE id = ?")
        .bind(&about)
        .fetch_one(pool)
        .await
        .unwrap();
    let change = json!({ "keep": true, "patch": [
        { "op": "insert", "parent": root, "index": 0, "node": image } ] });
    let path = format!("/api/editor/sites/{site}/pages/{about}/changes");
    let made = post(&app, &path, &guest, change).await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.text);
    let publish = format!("/api/editor/pages/{about}/publish");
    assert_eq!(
        post(&app, &publish, &guest, json!({})).await.status,
        StatusCode::OK
    );
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"><rect width="9" height="9"/></svg>"#;
    let form = format!(
        "--x\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.svg\"\r\nContent-Type: image/svg+xml\r\n\r\n{svg}\r\n--x--\r\n"
    );
    let request = signed(Method::POST, "/api/editor/media", &guest)
        .header(header::CONTENT_TYPE, "multipart/form-data; boundary=x");
    let upload = send(&app, request, Body::from(form)).await;
    let file = upload.json()["src"].as_str().unwrap().to_owned();

    for (path, cache) in [
        ("/about/", "private, no-cache"),
        ("/feed.xml", "private, no-cache"),
        ("/none/", "private, no-cache"),
        (file.as_str(), "private, max-age=300"),
        ("/editor/", "private, no-cache"),
        ("/api/editor/sites", "no-store"),
    ] {
        let answer = get(&app, path, &guest).await;
        assert_eq!(answer.header("cache-control"), cache, "{path}");
        let vary: Vec<_> = answer.headers.get_all("vary").iter().collect();
        assert!(
            vary.iter().any(|v| *v == "Cookie, Sec-Fetch-Dest"),
            "{path}"
        );
        let policy = answer.header("content-security-policy");
        assert!(!policy.contains("http"), "{path}: {policy}");
    }
    let page = get(&app, "/about/", &guest).await;
    assert!(
        page.text.contains("tracker.example"),
        "the picture is on the page"
    );
    assert!(page
        .header("content-security-policy")
        .contains("img-src 'self' data:;"));

    let request = signed(
        Method::PUT,
        format!("/api/editor/sites/{site}/appearance"),
        &guest,
    )
    .header(header::CONTENT_TYPE, "application/json");
    let mut doc = get(
        &app,
        &format!("/api/editor/sites/{site}/appearance"),
        &guest,
    )
    .await
    .json();
    doc["webfont_url"] = json!("https://fonts.googleapis.com/css2?family=Lora");
    let refused = send(&app, request, Body::from(doc.to_string())).await;
    assert_eq!(
        refused.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        refused.text
    );
    assert!(
        refused.text.contains("no fonts from other sites"),
        "{}",
        refused.text
    );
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
