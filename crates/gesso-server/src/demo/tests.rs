use super::guests::{Limits, Pass, AWAY_MS, IDLE_MS};
use super::words::PATH;
use super::{front, Demo, Stage, LASTS_MS};
use crate::config::{test_config, Config};
use crate::media::decode_cost;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{header, HeaderMap, Method, Request, StatusCode};
use axum::Router;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tower::ServiceExt;

const CSRF: &str = "gesso_csrf=0000000000000000000000000000000000000000000000000000000000000000";
const HOME: &str = "192.0.2.1";
const MIB: u64 = 1024 * 1024;

type Peer = ConnectInfo<std::net::SocketAddr>;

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

pub(super) async fn demo(root: &Path) -> (Arc<Demo>, Router) {
    demo_with(root, Limits::default()).await
}

async fn demo_with(root: &Path, limits: Limits) -> (Arc<Demo>, Router) {
    demo_that_holds(root, limits, || None).await
}

async fn demo_that_holds(
    root: &Path,
    limits: Limits,
    held: fn() -> Option<u64>,
) -> (Arc<Demo>, Router) {
    let demo = Demo::open(config(root), root.join("demo"), limits, held)
        .await
        .unwrap();
    let router = front::router(demo.clone());
    (demo, router)
}

#[derive(Debug)]
pub(super) struct Answer {
    pub(super) status: StatusCode,
    headers: HeaderMap,
    pub(super) text: String,
}

impl Answer {
    fn header(&self, name: &str) -> &str {
        self.headers
            .get(name)
            .map_or("", |v| v.to_str().unwrap_or(""))
    }

    pub(super) fn json(&self) -> Value {
        serde_json::from_str(&self.text).unwrap_or_else(|e| panic!("{e}: {}", self.text))
    }
}

/// A request from `HOME`, unless it says something else.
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

fn from(ip: &str) -> Peer {
    ConnectInfo(std::net::SocketAddr::new(ip.parse().unwrap(), 5000))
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
    come_from(app, HOME).await.unwrap()
}

/// Press the button on a computer with this address.
async fn come_from(app: &Router, ip: &str) -> Result<String, Answer> {
    let request = Request::builder()
        .method(Method::POST)
        .uri(PATH)
        .header(header::HOST, "localhost:4848")
        .extension(from(ip));
    let answer = send(app, request, Body::empty()).await;
    if answer.status != StatusCode::SEE_OTHER {
        return Err(answer);
    }
    assert!(answer.header("location").starts_with("/editor/?page="));
    let cookie = answer.header("set-cookie");
    Ok(cookie.split(';').next().unwrap().to_owned())
}

fn pass(cookie: &str) -> Pass {
    let mut headers = HeaderMap::new();
    headers.insert(header::COOKIE, cookie.parse().unwrap());
    crate::auth::demo_pass(&headers).unwrap()
}

impl Demo {
    pub(super) fn copy_of(&self, cookie: &str) -> Arc<Stage> {
        let now = gesso_db::now_ms();
        let home = HOME.parse().unwrap();
        let found = self.guests.find(&pass(cookie), home, now, false);
        found.expect("the visitor has a copy").0
    }

    /// Let the visitor have been here last so long ago.
    fn away_for(&self, cookie: &str, ms: i64) {
        let then = gesso_db::now_ms() - ms;
        let home = HOME.parse().unwrap();
        assert!(self.guests.find(&pass(cookie), home, then, true).is_some());
    }
}

async fn id_of(copy: &Stage, slug: &str) -> String {
    sqlx::query_scalar("SELECT id FROM pages WHERE slug = ?")
        .bind(slug)
        .fetch_one(&copy.state.pool)
        .await
        .unwrap()
}

/// Make a page and put it online. Returns its ID.
async fn publish(app: &Router, cookie: &str, title: &str, slug: &str) -> String {
    let made = json!({ "title": title, "slug": slug });
    let page = post(app, "/api/editor/pages", cookie, made).await;
    assert_eq!(page.status, StatusCode::CREATED, "{}", page.text);
    let id = page.json()["id"].as_str().unwrap().to_owned();
    let path = format!("/api/editor/pages/{id}/publish");
    let done = post(app, &path, cookie, json!({})).await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.text);
    id
}

fn form(name: &str, file: &[u8]) -> Vec<u8> {
    let head = format!(
        "--x\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\n\r\n"
    );
    [head.as_bytes(), file, b"\r\n--x--\r\n"].concat()
}

async fn upload(app: &Router, cookie: &str, name: &str, file: &[u8]) -> Answer {
    let request = signed(Method::POST, "/api/editor/media", cookie)
        .header(header::CONTENT_TYPE, "multipart/form-data; boundary=x");
    send(app, request, Body::from(form(name, file))).await
}

fn picture(width: u32, height: u32, kind: image::ImageFormat) -> Vec<u8> {
    let mut file = std::io::Cursor::new(Vec::new());
    let plain = image::RgbImage::from_pixel(width, height, image::Rgb([200, 90, 40]));
    plain.write_to(&mut file, kind).unwrap();
    file.into_inner()
}

fn folders(root: &Path) -> usize {
    std::fs::read_dir(root.join("demo"))
        .unwrap()
        .filter(|e| super::stage::is_stage(e.as_ref().unwrap().file_name().to_str().unwrap()))
        .count()
}

#[tokio::test]
async fn one_click_opens_the_prices_of_a_flower_shop_that_is_online() {
    let tmp = tempfile::tempdir().unwrap();
    let (demo, app) = demo(tmp.path()).await;
    // The page presses its button by itself. Following a link makes nothing.
    let welcome = get(&app, PATH, "").await;
    assert_eq!(welcome.status, StatusCode::OK);
    assert!(welcome.text.contains("Open the demo"), "{}", welcome.text);
    assert!(welcome.text.contains("/demo/door.js"), "{}", welcome.text);
    assert_eq!(welcome.header("referrer-policy"), "same-origin");
    let policy = welcome.header("content-security-policy");
    assert!(policy.contains("default-src 'self'"));
    assert_eq!(demo.guests.count(), 0);
    let script = get(&app, "/demo/door.js", "").await;
    assert!(script.header("content-type").starts_with("text/javascript"));

    let one = enter(&app).await;
    let copy = demo.copy_of(&one);
    assert_eq!(id_of(&copy, "prices").await, demo.mold.page);
    let me = get(&app, "/api/auth/me", &one).await.json();
    assert_eq!(
        (&me["name"], &me["role"]),
        (&json!("Guest"), &json!("editor"))
    );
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
    let prices = get(&app, "/prices/", &one).await;
    assert_eq!(prices.status, StatusCode::OK, "{}", prices.text);
    assert!(prices.text.contains("€18"), "{}", prices.text);
    let sites = get(&app, "/api/editor/sites", &one).await.json();
    assert_eq!(sites["sites"][0]["name"], "Flower shop", "{sites}");
    let drafts: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM pages WHERE published_at IS NULL)
              + (SELECT count(*) FROM items WHERE published_at IS NULL)",
    )
    .fetch_one(&copy.state.pool)
    .await
    .unwrap();
    assert_eq!(drafts, 0, "everything of the starter is online");

    // Clicking on the link to the demo again leads back to the same copy, and
    // so does its button.
    let again = get(&app, PATH, &one).await;
    assert_eq!(again.header("location"), "/editor/");
    let pressed = send(&app, signed(Method::POST, PATH, &one), Body::empty()).await;
    assert_eq!(pressed.header("set-cookie"), "");
    assert_eq!(demo.guests.count(), 1);
    let about = get(&app, "/demo?about", &one).await;
    assert!(about.text.contains("Back to the editor"), "{}", about.text);
}

/// Everybody has a copy, and so nobody reads what a stranger wrote.
#[tokio::test]
async fn nobody_sees_what_another_visitor_made() {
    let tmp = tempfile::tempdir().unwrap();
    let (demo, app) = demo(tmp.path()).await;
    let one = enter(&app).await;
    let two = come_from(&app, "198.51.100.7").await.unwrap();
    assert_ne!(one, two);
    let page = publish(&app, &one, "Your bank", "bank").await;

    assert_eq!(get(&app, "/bank/", &one).await.status, StatusCode::OK);
    assert_eq!(
        get(&app, "/bank/", &two).await.status,
        StatusCode::NOT_FOUND
    );
    let path = format!("/api/editor/pages/{page}");
    assert_eq!(get(&app, &path, &one).await.status, StatusCode::OK);
    assert_eq!(get(&app, &path, &two).await.status, StatusCode::NOT_FOUND);
    // Not in the copy that all others begin as either.
    let three = enter(&app).await;
    assert_eq!(
        get(&app, "/bank/", &three).await.status,
        StatusCode::NOT_FOUND
    );

    // Nothing that is made twice is the same: each copy has a key of its own.
    let key = |cookie: &str| demo.copy_of(cookie).state.secret.clone().unwrap();
    assert_ne!(key(&one).expose(), key(&two).expose());

    // Somebody who follows a link, or who made up a cookie, is sent to the door.
    let forged = format!("__Host-gesso_session={}", "a".repeat(43));
    for cookie in ["", forged.as_str()] {
        for path in [
            "/bank/",
            "/bank",
            "/feed.xml",
            "/forms/x",
            "/editor/",
            "/editor",
        ] {
            let answer = get(&app, path, cookie).await;
            assert_eq!(answer.status, StatusCode::SEE_OTHER, "{path}");
            assert_eq!(answer.header("location"), "/demo?again", "{path}");
        }
        assert_eq!(get(&app, "/", cookie).await.header("location"), "/demo");
        let api = get(&app, "/api/editor/pages", cookie).await;
        assert_eq!(api.status, StatusCode::UNAUTHORIZED);
        assert_eq!(api.json()["error"], "demo_over");
        let graphql = post(
            &app,
            "/graphql",
            cookie,
            json!({ "query": "{ __typename }" }),
        )
        .await;
        assert_eq!(graphql.status, StatusCode::UNAUTHORIZED);
        for rest in ["/api/v1/pages", "/api/v1/openapi.json", "/sitemap.xml"] {
            let answer = get(&app, rest, cookie).await;
            assert!(!answer.status.is_success(), "{rest}");
        }
    }
    // Files of the editor itself are the same for everybody.
    assert_eq!(get(&app, "/healthz", "").await.text, "ok");
    assert_eq!(
        get(&app, "/demo/style.css", "").await.status,
        StatusCode::OK
    );
    // It is only there once the editor was built, and nobody is sent to the door for it.
    let canvas = match crate::editor_assets::has_languages() {
        true => StatusCode::OK,
        false => StatusCode::NOT_FOUND,
    };
    assert_eq!(get(&app, "/editor/canvas.html", "").await.status, canvas);
    let robots = get(&app, "/robots.txt", &one).await;
    assert!(robots.text.contains("Disallow: /\n"), "{}", robots.text);
}

/// A copy shares its files with the mold, so nothing may write into them.
#[tokio::test]
async fn a_visitor_changes_nothing_for_those_who_come_later() {
    fn all(dir: &Path, into: &mut Vec<(std::path::PathBuf, Vec<u8>)>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            match path.is_dir() {
                true => all(&path, into),
                false => into.push((path.clone(), std::fs::read(&path).unwrap())),
            }
        }
        into.sort();
    }
    let tmp = tempfile::tempdir().unwrap();
    let (demo, app) = demo(tmp.path()).await;
    let (mut before, mut after) = (Vec::new(), Vec::new());
    all(&demo.mold.dir, &mut before);
    assert!(before.len() > 5, "{}", before.len());
    let guest = enter(&app).await;
    publish(&app, &guest, "Mine", "mine").await;
    let prices = id_of(&demo.copy_of(&guest), "prices").await;
    let path = format!("/api/editor/pages/{prices}");
    let request = signed(Method::DELETE, path, &guest);
    assert!(send(&app, request, Body::empty()).await.status.is_success());
    let file = picture(40, 30, image::ImageFormat::Png);
    let taken = upload(&app, &guest, "a.png", &file).await;
    assert_eq!(taken.status, StatusCode::CREATED, "{}", taken.text);
    demo.leave(&pass(&guest)).await;
    all(&demo.mold.dir, &mut after);
    assert!(before == after, "the mold is as it was");
    let next = enter(&app).await;
    assert_eq!(get(&app, "/prices/", &next).await.status, StatusCode::OK);
}

#[tokio::test]
async fn the_door_opens_only_from_its_own_page() {
    let tmp = tempfile::tempdir().unwrap();
    let (demo, app) = demo(tmp.path()).await;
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
    assert_eq!(demo.guests.count(), 0);
}

/// The editor is told when the copy ends, and loads the bar that says so.
#[tokio::test]
async fn the_editor_of_a_copy_has_the_bar_and_no_other_has_it() {
    let tmp = tempfile::tempdir().unwrap();
    let (_demo, app) = demo(tmp.path()).await;
    let guest = enter(&app).await;
    let request = Request::builder()
        .uri("/editor/")
        .header(header::HOST, "localhost:4848")
        .header(header::COOKIE, &guest)
        .header(header::ACCEPT_ENCODING, "br, gzip");
    let editor = send(&app, request, Body::empty()).await;
    assert_eq!(editor.status, StatusCode::OK);
    assert_eq!(editor.header("content-encoding"), "");
    // Without this cookie nothing can be saved.
    let cookie = editor.header("set-cookie");
    assert!(cookie.starts_with("gesso_csrf="), "{cookie}");
    assert_eq!(
        editor.header("etag"),
        "",
        "the time is another one each time"
    );
    // Rust tests can run without a build of the editor.
    if editor.text.contains("assets/index-") {
        assert!(
            editor.text.contains("src=\"/editor/assets/demo.js\""),
            "{}",
            editor.text
        );
        let left = editor.text.split("name=\"gesso-demo\" content=\"").nth(1);
        let left: i64 = left.unwrap().split('"').next().unwrap().parse().unwrap();
        assert!((LASTS_MS - 60_000..=LASTS_MS).contains(&left), "{left}");
        let other = Router::new().merge(crate::editor_assets::router());
        // Among the versions of all scripts it stands for everybody.
        let page = get(&other, "/editor/", "").await.text;
        assert!(!page.contains("src=\"/editor/assets/demo.js\""));
    }
}

#[tokio::test]
async fn a_copy_is_deleted_after_an_hour_or_when_nobody_uses_it() {
    let tmp = tempfile::tempdir().unwrap();
    let (demo, app) = demo(tmp.path()).await;
    let one = enter(&app).await;
    let two = enter(&app).await;
    assert_eq!(folders(tmp.path()), 3, "two copies and what they begin as");
    let dirs = [&one, &two].map(|cookie| demo.copy_of(cookie).dir.clone());
    // An open tab that only asks who else is there does not keep it.
    demo.away_for(&one, AWAY_MS - 1000);
    let prices = demo.mold.page.clone();
    let presence = format!("/api/editor/pages/{prices}/presence?client=a");
    assert_eq!(get(&app, &presence, &one).await.status, StatusCode::OK);
    demo.end_what_is_over(gesso_db::now_ms() + 2000).await;
    assert!(!dirs[0].exists(), "deleted from the disk");
    assert!(dirs[1].exists());
    let gone = get(&app, "/editor/", &one).await;
    assert_eq!(gone.header("location"), "/demo?again");
    let page = get(&app, "/demo?again", &one).await;
    assert!(page.text.contains("is gone"), "{}", page.text);
    assert!(!page.text.contains("door.js"), "a new copy takes a click");
    let me = get(&app, "/api/auth/me", &one).await;
    assert_eq!(me.json()["error"], "demo_over");

    demo.end_what_is_over(gesso_db::now_ms() + LASTS_MS).await;
    assert_eq!((demo.guests.count(), folders(tmp.path())), (0, 1));
}

/// The same without anybody who asks: the demo has a timer while it has copies.
#[tokio::test]
async fn the_timer_deletes_what_is_over_and_then_stops() {
    let tmp = tempfile::tempdir().unwrap();
    let (demo, _app) = demo(tmp.path()).await;
    let now = gesso_db::now_ms();
    let home = HOME.parse().unwrap();
    demo.guests
        .admit([1; 32], home, now, now + 300, false)
        .unwrap();
    demo.tend();
    demo.tend();
    let waits = || demo.tended.load(std::sync::atomic::Ordering::SeqCst);
    assert!(waits());
    for _ in 0..100 {
        if !waits() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!waits(), "nothing runs while nobody is here");
    assert_eq!(demo.guests.count(), 0);
}

#[tokio::test]
async fn whoever_signs_out_leaves_nothing_behind() {
    let tmp = tempfile::tempdir().unwrap();
    let (demo, app) = demo(tmp.path()).await;
    let guest = enter(&app).await;
    let out = post(&app, "/api/auth/logout", &guest, json!({})).await;
    assert!(out.status.is_success(), "{}", out.text);
    for _ in 0..100 {
        if folders(tmp.path()) == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!((demo.guests.count(), folders(tmp.path())), (0, 1));
    // Now they are outside, and nobody tells them to sign in.
    let after = get(&app, "/api/editor/pages", &guest).await;
    assert_eq!(after.json()["error"], "demo_over");
}

#[tokio::test]
async fn a_full_demo_says_so_kindly_and_an_idle_copy_makes_room() {
    let tmp = tempfile::tempdir().unwrap();
    let limits = Limits {
        copies: 2,
        ..Limits::default()
    };
    let (demo, app) = demo_with(tmp.path(), limits).await;
    let one = enter(&app).await;
    enter(&app).await;
    let full = come_from(&app, "198.51.100.7").await.unwrap_err();
    assert_eq!(full.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(full.header("retry-after"), "60");
    for says in [
        "The demo is full at the moment. Try again in about 5 minutes.",
        "Try again</button>",
        "https://docs.gessocms.com/run/install/",
    ] {
        assert!(full.text.contains(says), "{says}: {}", full.text);
    }
    assert_eq!(folders(tmp.path()), 3, "nothing was made for them");

    demo.away_for(&one, IDLE_MS);
    let dir = demo.copy_of(&one).dir.clone();
    come_from(&app, "198.51.100.7").await.unwrap();
    assert!(!dir.exists());
    assert_eq!(demo.guests.count(), 2);
}

#[tokio::test]
async fn one_connection_cannot_take_all_places() {
    let tmp = tempfile::tempdir().unwrap();
    let mut limits = Limits::default();
    limits.near.copies = 2;
    limits.wide.copies = 3;
    let (_demo, app) = demo_with(tmp.path(), limits).await;
    // Many networks of one /56, and then of its /48.
    let mut inside = 0;
    for net in ["1:0", "1:1", "1:2", "1:ff00", "1:fe00"] {
        inside += usize::from(come_from(&app, &format!("2001:db8:{net}::1")).await.is_ok());
    }
    assert_eq!(inside, 3);
    let refused = come_from(&app, "2001:db8:1:fd00::1").await.unwrap_err();
    assert_eq!(refused.status, StatusCode::TOO_MANY_REQUESTS);
    assert!(refused.text.contains("your network"), "{}", refused.text);
    come_from(&app, "203.0.113.9").await.unwrap();
}

#[tokio::test]
async fn the_button_and_everything_else_have_a_pace() {
    let tmp = tempfile::tempdir().unwrap();
    let (demo, app) = demo(tmp.path()).await;
    // Copies take longer on a busy computer, and then the pace is kept anyway.
    // So here only the time passes that is said.
    demo.door.pass_only(Duration::ZERO);
    demo.all.pass_only(Duration::ZERO);
    let press = || come_from(&app, "2001:db8:1::1");
    for _ in 0..10 {
        press().await.unwrap();
    }
    let refused = press().await.unwrap_err();
    assert_eq!(refused.status, StatusCode::TOO_MANY_REQUESTS);
    assert!(refused.text.contains("at once"), "{}", refused.text);
    assert_eq!(demo.guests.count(), 10);
    // One more for every second.
    demo.door.pass_only(Duration::from_secs(1));
    press().await.unwrap();
    assert!(press().await.is_err());

    let again = || async { get(&app, "/editor/none.js", "").await.status };
    let slow_down = StatusCode::TOO_MANY_REQUESTS;
    for at in 0..1500 {
        assert_ne!(again().await, slow_down, "{at}");
    }
    assert_eq!(again().await, slow_down);
    demo.all.pass_only(Duration::from_secs(1));
    for at in 0..150 {
        assert_ne!(again().await, slow_down, "{at}");
    }
    assert_eq!(again().await, slow_down);
    // The check of the machine is never held up.
    assert_eq!(get(&app, "/healthz", "").await.text, "ok");
}

#[tokio::test]
async fn no_copy_is_made_without_memory_for_it() {
    let tmp = tempfile::tempdir().unwrap();
    let limits = Limits {
        memory: Some(super::stage::MEMORY * 2),
        ..Limits::default()
    };
    let (demo, app) = demo_that_holds(tmp.path(), limits, || Some(100 * MIB)).await;
    // The system does not always get back at once what was freed, so what is
    // sure to fit is let in.
    enter(&app).await;
    enter(&app).await;
    let full = come_from(&app, HOME).await.unwrap_err();
    assert_eq!(full.status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(full.text.contains("full at the moment"), "{}", full.text);
    assert_eq!(demo.guests.count(), 2);
}

#[tokio::test]
async fn the_pages_of_a_copy_do_not_stay_in_memory() {
    let tmp = tempfile::tempdir().unwrap();
    let (demo, app) = demo(tmp.path()).await;
    let guest = enter(&app).await;
    for _ in 0..2 {
        assert_eq!(get(&app, "/prices/", &guest).await.status, StatusCode::OK);
    }
    assert_eq!(demo.copy_of(&guest).state.site_cache.held_bytes(), 0);
}

#[tokio::test]
async fn the_disk_has_a_limit_for_all_copies_together() {
    let tmp = tempfile::tempdir().unwrap();
    let limits = Limits {
        disk: 24 * MIB,
        ..Limits::default()
    };
    let (demo, app) = demo_with(tmp.path(), limits).await;
    let guest = enter(&app).await;
    let copy = demo.copy_of(&guest);
    std::fs::write(copy.dir.join("media/large"), vec![0; 24 * MIB as usize]).unwrap();
    let page = json!({ "title": "New", "slug": "new" });
    let refused = post(&app, "/api/editor/pages", &guest, page.clone()).await;
    assert_eq!(refused.status, StatusCode::INSUFFICIENT_STORAGE);
    let full = come_from(&app, "198.51.100.7").await.unwrap_err();
    assert_eq!(full.status, StatusCode::SERVICE_UNAVAILABLE);
    // It goes with the copy that took it.
    demo.leave(&pass(&guest)).await;
    let guest = enter(&app).await;
    let saved = post(&app, "/api/editor/pages", &guest, page).await;
    assert_eq!(saved.status, StatusCode::CREATED, "{}", saved.text);
}

#[tokio::test]
async fn the_folder_of_a_copy_has_a_limit() {
    let tmp = tempfile::tempdir().unwrap();
    let limits = Limits {
        folder: 20 * MIB,
        ..Limits::default()
    };
    let (demo, app) = demo_with(tmp.path(), limits).await;
    let guest = enter(&app).await;
    let other = enter(&app).await;
    let copy = demo.copy_of(&guest);
    std::fs::write(copy.dir.join("media/large"), vec![0; 20 * MIB as usize]).unwrap();
    let page = json!({ "title": "New", "slug": "new" });
    let refused = post(&app, "/api/editor/pages", &guest, page.clone()).await;
    assert_eq!(refused.status, StatusCode::INSUFFICIENT_STORAGE);
    assert!(refused.text.contains("copy of the demo is full"));
    let file = picture(40, 30, image::ImageFormat::Png);
    let refused = upload(&app, &guest, "a.png", &file).await;
    assert_eq!(refused.status, StatusCode::INSUFFICIENT_STORAGE);
    let saved = post(&app, "/api/editor/pages", &other, page).await;
    assert_eq!(saved.status, StatusCode::CREATED, "{}", saved.text);
}

/// Make a page with 50 KB of text. Returns its ID, or why that is refused.
async fn large_page(app: &Router, guest: &str, slug: &str) -> Result<String, Answer> {
    let made = json!({ "title": "Big", "slug": slug });
    let page = post(app, "/api/editor/pages", guest, made).await;
    if page.status != StatusCode::CREATED {
        return Err(page);
    }
    let page = page.json();
    let texts: Vec<Value> = (0..50)
        .map(|_| {
            json!({ "id": gesso_core::content::new_id(), "kind": "heading", "children": [],
                "props": { "text": "x".repeat(1000), "level": 2 } })
        })
        .collect();
    let all = json!({ "id": gesso_core::content::new_id(), "kind": "container", "props": {},
        "children": texts });
    let ops = json!([{ "op": "insert", "parent": page["root"]["id"], "index": 0, "node": all }]);
    let (site, id) = (&page["siteId"], page["id"].as_str().unwrap());
    let path = format!(
        "/api/editor/sites/{}/pages/{id}/changes",
        site.as_str().unwrap()
    );
    let made = post(app, &path, guest, json!({ "keep": true, "patch": ops })).await;
    match made.status {
        StatusCode::CREATED => Ok(id.to_owned()),
        _ => Err(made),
    }
}

/// Make large pages until it is refused. Returns one of them, and why.
async fn fill(app: &Router, guest: &str) -> (String, Answer) {
    let mut last = String::new();
    for n in 0..500 {
        match large_page(app, guest, &format!("big-{n}")).await {
            Ok(id) => last = id,
            Err(why) if why.status == StatusCode::TOO_MANY_REQUESTS => {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            Err(why) => return (last, why),
        }
    }
    panic!("no limit");
}

#[tokio::test]
async fn small_requests_that_store_much_are_counted_for_who_sent_them() {
    let tmp = tempfile::tempdir().unwrap();
    let mut limits = Limits {
        bytes: 5 * MIB,
        ..Limits::default()
    };
    limits.near.bytes = 6 * MIB;
    let (demo, app) = demo_with(tmp.path(), limits).await;
    let greedy = enter(&app).await;
    let (page, why) = fill(&app, &greedy).await;
    assert_eq!(why.status, StatusCode::INSUFFICIENT_STORAGE, "{}", why.text);
    assert!(why.text.contains("all the room"), "{}", why.text);
    let used = demo.guests.used(&pass(&greedy));
    assert!((4 * MIB..7 * MIB).contains(&used), "{used}");
    // Making room is still possible, and so is reading.
    let request = signed(Method::DELETE, format!("/api/editor/pages/{page}"), &greedy);
    assert!(send(&app, request, Body::empty()).await.status.is_success());
    assert_eq!(get(&app, "/", &greedy).await.status, StatusCode::OK);
    let bound = format!("/api/editor/pages/{}/bound", demo.mold.page);
    let read = post(&app, &bound, &greedy, json!({ "nodes": [] })).await;
    assert_ne!(read.status, StatusCode::INSUFFICIENT_STORAGE);

    // A new copy brings what is left for the address, and no more.
    demo.leave(&pass(&greedy)).await;
    let again = enter(&app).await;
    assert!(demo.guests.left(&pass(&again)) < 2 * MIB);
    let other = come_from(&app, "198.51.100.7").await.unwrap();
    assert_eq!(demo.guests.left(&pass(&other)), limits.bytes);
}

#[tokio::test]
async fn the_database_of_a_copy_has_a_limit() {
    let tmp = tempfile::tempdir().unwrap();
    let limits = Limits {
        database: 10 * MIB,
        ..Limits::default()
    };
    let (demo, app) = demo_with(tmp.path(), limits).await;
    let guest = enter(&app).await;
    let (_, why) = fill(&app, &guest).await;
    assert_eq!(why.status, StatusCode::INSUFFICIENT_STORAGE, "{}", why.text);
    assert!(why.text.contains("Delete something"), "{}", why.text);
    let file = demo.copy_of(&guest).dir.join("gesso.db");
    let size = std::fs::metadata(file).unwrap().len();
    assert!(size <= limits.database, "{size}");
}

#[tokio::test]
async fn a_body_of_unknown_length_is_counted_and_a_large_one_is_not_read() {
    let tmp = tempfile::tempdir().unwrap();
    let limits = Limits {
        bytes: 3 * MIB,
        ..Limits::default()
    };
    let (demo, app) = demo_with(tmp.path(), limits).await;
    let guest = enter(&app).await;
    let chunks = |first: Vec<u8>, mib: usize| {
        let more = (0..mib).map(|_| Ok::<_, std::io::Error>(vec![b'x'; MIB as usize]));
        Body::from_stream(tokio_stream::iter(std::iter::once(Ok(first)).chain(more)))
    };
    let request = signed(Method::POST, "/api/editor/pages", &guest)
        .header(header::CONTENT_TYPE, "application/json");
    let long = send(&app, request, chunks(Vec::new(), 200)).await;
    assert_eq!(long.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(demo.guests.used(&pass(&guest)), 0);

    let png = picture(400, 300, image::ImageFormat::Png);
    let mut start = form("a.png", &png);
    start.truncate(start.len() - 9);
    let request = signed(Method::POST, "/api/editor/media", &guest)
        .header(header::CONTENT_TYPE, "multipart/form-data; boundary=x");
    let full = send(&app, request, chunks(start, 200)).await;
    assert_eq!(
        full.status,
        StatusCode::INSUFFICIENT_STORAGE,
        "{}",
        full.text
    );
    let used = demo.guests.used(&pass(&guest));
    assert!(
        used <= limits.bytes && used >= limits.bytes - 2 * MIB,
        "{used}"
    );
}

/// Whoever only says that a lot will come uses up nothing.
#[tokio::test]
async fn an_announced_length_takes_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let (demo, app) = demo(tmp.path()).await;
    let guest = enter(&app).await;
    let request = signed(Method::POST, "/api/x", &guest)
        .header(header::CONTENT_LENGTH, (100 * MIB).to_string());
    let little = Body::from_stream(tokio_stream::iter([Ok::<_, std::io::Error>("x")]));
    send(&app, request, little).await;
    assert!(demo.guests.used(&pass(&guest)) < 1024);
}

/// A photo as phones take it, 4032 by 3024, and nothing that is no picture.
#[tokio::test]
async fn only_pictures_come_in_and_a_photo_from_a_phone_fits() {
    let tmp = tempfile::tempdir().unwrap();
    let (demo, app) = demo(tmp.path()).await;
    let guest = enter(&app).await;
    let media = &demo.copy_of(&guest).state.media;
    let of = |pixels| decode_cost(pixels, media.limits.max_bytes as u64);
    assert_eq!(media.share(of(4032 * 3024)), Some(of(4032 * 3024)));
    assert!(media.memory_total < 2 * of(4032 * 3024), "one at a time");
    // All copies wait in one line, or a hundred photos would be too much.
    let other = enter(&app).await;
    let theirs = &demo.copy_of(&other).state.media;
    assert!(Arc::ptr_eq(&media.memory, &theirs.memory));
    assert!(Arc::ptr_eq(&media.cpu, &theirs.cpu));
    assert!(Arc::ptr_eq(&media.uploads, &theirs.uploads));

    let photo = |w, h| picture(w, h, image::ImageFormat::Jpeg);
    let taken = upload(&app, &guest, "a.jpg", &photo(4032, 3024)).await;
    assert_eq!(taken.status, StatusCode::CREATED, "{}", taken.text);
    // A larger one is kept smaller, and takes no more memory.
    let larger = upload(&app, &guest, "a.jpg", &photo(4400, 3000)).await;
    assert_eq!(larger.status, StatusCode::CREATED, "{}", larger.text);
    assert_eq!(larger.json()["width"], 3300);
    let large = picture(4400, 3000, image::ImageFormat::Png);
    let large = upload(&app, &guest, "a.png", &large).await;
    assert_eq!(large.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(large.text.contains("12 megapixels"), "{}", large.text);
    let mut heavy = photo(40, 30);
    heavy.resize(5 * MIB as usize + 1, 0);
    let heavy = upload(&app, &guest, "a.jpg", &heavy).await;
    assert_eq!(
        heavy.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        heavy.text
    );

    let mp4 = [
        b"\0\0\0\x18ftypisom\0\0\x02\0isommp42".as_slice(),
        &[0; 600],
    ]
    .concat();
    let mp3 = [b"ID3\x04\0\0\0\0\0\0".as_slice(), &[0; 600]].concat();
    let pdf = [b"%PDF-1.7\n".as_slice(), &[b' '; 600]].concat();
    for (name, file) in [("a.pdf", pdf), ("a.mp4", mp4), ("a.mp3", mp3)] {
        let refused = upload(&app, &guest, name, &file).await;
        assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY, "{name}");
        assert_eq!(refused.json()["message"], super::PICTURES_ONLY, "{name}");
    }
    let page = upload(&app, &guest, "a.html", b"<!doctype html><p>Hello").await;
    assert!(page.status.is_client_error(), "{}", page.text);
}

/// The canvas has no cookie. Its pictures are shown to whoever is where the
/// visitor is, and to nobody who found the address on another site.
#[tokio::test]
async fn a_picture_is_no_use_to_other_sites() {
    let tmp = tempfile::tempdir().unwrap();
    let (_demo, app) = demo(tmp.path()).await;
    let guest = enter(&app).await;
    come_from(&app, "198.51.100.7").await.unwrap();
    let file = picture(40, 30, image::ImageFormat::Png);
    let taken = upload(&app, &guest, "a.png", &file).await.json();
    let src = taken["src"].as_str().unwrap().to_owned();
    let ask = |ip: &'static str, to: &'static str| {
        let request = Request::builder()
            .uri(&src)
            .header("sec-fetch-dest", to)
            .extension(from(ip));
        let app = app.clone();
        async move { send(&app, request, Body::empty()).await.status }
    };
    assert_eq!(ask(HOME, "image").await, StatusCode::OK);
    assert_eq!(ask("198.51.100.7", "image").await, StatusCode::NOT_FOUND);
    for to in ["document", "iframe", "empty"] {
        assert_eq!(ask(HOME, to).await, StatusCode::UNAUTHORIZED, "{to}");
    }
    let shown = get(&app, &src, &guest).await;
    assert_eq!(shown.status, StatusCode::OK);
    assert_eq!(shown.header("cache-control"), "private, max-age=300");
}

#[tokio::test]
async fn nothing_of_a_copy_is_found_kept_or_loaded_elsewhere() {
    let tmp = tempfile::tempdir().unwrap();
    let (demo, app) = demo(tmp.path()).await;
    let guest = enter(&app).await;
    let page = publish(&app, &guest, "Mine", "mine").await;
    let of = get(&app, &format!("/api/editor/pages/{page}"), &guest)
        .await
        .json();
    let site = of["siteId"].as_str().unwrap();
    let image = json!({ "id": gesso_core::content::new_id(), "kind": "image", "children": [],
        "props": { "src": "https://tracker.example/p.png", "alt": "" } });
    let change = json!({ "keep": true, "patch": [
        { "op": "insert", "parent": of["root"]["id"], "index": 0, "node": image } ] });
    let path = format!("/api/editor/sites/{site}/pages/{page}/changes");
    let made = post(&app, &path, &guest, change).await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.text);
    let path = format!("/api/editor/pages/{page}/publish");
    let done = post(&app, &path, &guest, json!({})).await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.text);

    for (path, cache) in [
        ("/mine/", "private, no-cache"),
        ("/prices/", "private, no-cache"),
        ("/none/", "private, no-cache"),
        ("/editor/", "private, no-cache"),
        ("/api/editor/sites", "no-store"),
    ] {
        let answer = get(&app, path, &guest).await;
        assert_eq!(answer.header("x-robots-tag"), "noindex, nofollow", "{path}");
        assert_eq!(answer.header("cache-control"), cache, "{path}");
        let policy = answer.header("content-security-policy");
        assert!(!policy.contains("http"), "{path}: {policy}");
    }
    let shown = get(&app, "/mine/", &guest).await;
    assert!(shown.text.contains("tracker.example"), "it is on the page");
    let policy = shown.header("content-security-policy");
    assert!(policy.contains("img-src 'self' data:;"), "{policy}");

    let path = format!("/api/editor/sites/{site}/appearance");
    let mut doc = get(&app, &path, &guest).await.json();
    doc["webfont_url"] = json!("https://fonts.googleapis.com/css2?family=Lora");
    let request =
        signed(Method::PUT, &path, &guest).header(header::CONTENT_TYPE, "application/json");
    let refused = send(&app, request, Body::from(doc.to_string())).await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(refused.text.contains("no fonts from other sites"));
    assert_eq!(demo.guests.count(), 1);
}

/// Every way out that the plan names, as a visitor would try it.
#[tokio::test]
async fn every_way_out_is_closed() {
    use super::words::*;
    let tmp = tempfile::tempdir().unwrap();
    let (demo, app) = demo(tmp.path()).await;
    let guest = enter(&app).await;
    let copy = demo.copy_of(&guest);
    let pool = &copy.state.pool;
    let site: String = sqlx::query_scalar("SELECT id FROM sites")
        .fetch_one(pool)
        .await
        .unwrap();
    let form: String = sqlx::query_scalar("SELECT id FROM forms LIMIT 1")
        .fetch_one(pool)
        .await
        .unwrap();
    let page = &demo.mold.page;
    for (path, body, why) in [
        // Mail and invitations.
        (
            "/api/auth/invites".into(),
            json!({ "role": "editor" }),
            OWNER,
        ),
        (
            "/api/auth/password/forgot".into(),
            json!({ "email": "a@example.com" }),
            DOOR,
        ),
        // Webhooks and deploys.
        (
            "/api/editor/webhooks".into(),
            json!({ "url": "https://example.com/", "events": ["page.published"] }),
            OWNER,
        ),
        ("/api/editor/deploy/cloudflare/now".into(), json!({}), OWNER),
        // AI.
        (
            format!("/api/editor/sites/{site}/ai/ask"),
            json!({ "prompt": "Write" }),
            AI,
        ),
        // Fetching addresses, and imports by address and by file.
        (
            format!("/api/editor/sites/{site}/imports/feed"),
            json!({ "url": "https://example.com/feed.xml" }),
            IMPORT,
        ),
        (
            format!("/api/editor/sites/{site}/imports"),
            json!({}),
            IMPORT,
        ),
        (
            format!("/api/editor/sites/{site}/template-file"),
            json!({}),
            PICTURES_ONLY,
        ),
        // Public forms and links for people without a copy.
        (format!("/forms/{form}"), json!({ "name": "A" }), FORMS),
        (
            format!("/api/editor/pages/{page}/preview-links"),
            json!({ "days": 7, "comments": true }),
            SHARING,
        ),
        ("/api/editor/connect/keys".into(), json!({}), APPS),
    ] {
        let answer = post(&app, &path, &guest, body).await;
        assert_eq!(
            answer.status,
            StatusCode::FORBIDDEN,
            "{path}: {}",
            answer.text
        );
        assert!(answer.text.contains(why), "{path}: {}", answer.text);
    }
    let kept: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM mail_outbox) + (SELECT count(*) FROM webhooks)
              + (SELECT count(*) FROM invites WHERE used_at IS NULL)
              + (SELECT count(*) FROM form_submissions) + (SELECT count(*) FROM preview_links)",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(kept, 0);
}

#[tokio::test]
async fn many_come_at_the_same_moment() {
    let tmp = tempfile::tempdir().unwrap();
    let (demo, app) = demo(tmp.path()).await;
    let come = (0..20).map(|n| {
        let app = app.clone();
        tokio::spawn(async move { come_from(&app, &format!("203.0.113.{n}")).await.unwrap() })
    });
    let mut inside = std::collections::BTreeSet::new();
    for one in come.collect::<Vec<_>>() {
        inside.insert(one.await.unwrap());
    }
    assert_eq!((inside.len(), demo.guests.count()), (20, 20));
    for cookie in &inside {
        assert_eq!(get(&app, "/prices/", cookie).await.status, StatusCode::OK);
    }
}

#[test]
fn only_its_own_folders_are_removed() {
    let tmp = tempfile::tempdir().unwrap();
    let id = gesso_core::content::new_id();
    for name in [format!("site-{id}"), "site-mine".into(), "photos".into()] {
        std::fs::create_dir(tmp.path().join(name)).unwrap();
    }
    super::sweep(tmp.path());
    assert!(!tmp.path().join(format!("site-{id}")).exists());
    assert!(tmp.path().join("site-mine").exists());
    assert!(tmp.path().join("photos").exists());
}
