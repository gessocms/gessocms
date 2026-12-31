//! The published site as a visitor gets it, through the whole router.

use super::fonts;
use super::info;
use super::{quick, safe_rel};
use crate::api_rest::fixture;
use crate::config::test_config;
use crate::http::encoding::{unpacks_to, Coding};
use crate::http::{app_for_test, AppState};
use crate::publish::{archive, owe};
use axum::body::{to_bytes, Body};
use axum::http::header::{self, HeaderMap};
use axum::http::{Method, Request, StatusCode};
use axum::Router;
use gesso_core::content::new_id;
use gesso_core::roles::Role;
use gesso_db::published;
use gesso_db::users::role_str;
use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use tower::ServiceExt;

struct Env {
    app: Router,
    state: AppState,
    site: String,
    /// Answers that came the quick way, see [`Env::send`].
    quick: AtomicUsize,
    _dir: tempfile::TempDir,
}

struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    body: Vec<u8>,
}

impl Reply {
    fn text(&self) -> String {
        String::from_utf8(self.body.clone()).unwrap()
    }
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }
    fn header(&self, name: impl header::AsHeaderName) -> &str {
        self.headers
            .get(name)
            .map_or("", |value| value.to_str().unwrap())
    }
    /// Sources of one policy directive.
    fn sources(&self, directive: &str) -> Vec<String> {
        self.header(header::CONTENT_SECURITY_POLICY)
            .split("; ")
            .find_map(|d| d.strip_prefix(directive)?.strip_prefix(' '))
            .unwrap_or_default()
            .split(' ')
            .map(str::to_owned)
            .collect()
    }
}

async fn read(res: axum::response::Response) -> Reply {
    let (parts, body) = res.into_parts();
    Reply {
        status: parts.status,
        headers: parts.headers,
        body: to_bytes(body, 1 << 26).await.unwrap().to_vec(),
    }
}

const LONG: &str = "Quiet rooms, honest materials, and light that changes through the day. ";

async fn env_with(tree: Value, font_service: Option<String>) -> Env {
    let pool = crate::http::test_pool().await;
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = test_config();
    cfg.data_dir = dir.path().join("data");
    cfg.public_dir = Some(dir.path().join("public"));
    cfg.webfont_test_base_url = font_service;
    cfg.ensure_data_dirs().unwrap();
    let site = fixture::site(&pool, "north.studio").await;
    let page = fixture::page(&pool, &site, "", "Home", tree).await;
    published::publish_page(&pool, &page).await.unwrap();
    let state = AppState::new(&cfg, pool);
    assert_eq!(owe(&state).pay().await, "ok");
    Env {
        app: app_for_test(state.clone()),
        state,
        site,
        quick: AtomicUsize::new(0),
        _dir: dir,
    }
}

async fn env() -> Env {
    env_with(text(), None).await
}

fn text() -> Value {
    json!({"id":"root","kind":"page","children":[
        {"id":"t","kind":"text","props":{"text": LONG.repeat(30)}}
    ]})
}

impl Env {
    /// Asks through the router. Where a page would be answered before that, both
    /// have to say the same, down to the order of the headers.
    async fn send(&self, req: Request<Body>) -> Reply {
        let (parts, body) = req.into_parts();
        let again = Request::from_parts(parts.clone(), ());
        let routed = self.app.clone();
        let routed = routed.oneshot(Request::from_parts(parts, body)).await;
        let routed = read(routed.unwrap()).await;
        if let Some(quick) = self.quickly(&again).await {
            let order = |reply: &Reply| -> Vec<_> {
                let headers = reply.headers.iter();
                headers.map(|(n, v)| (n.clone(), v.clone())).collect()
            };
            let uri = again.uri();
            assert_eq!(quick.status, routed.status, "{uri}");
            assert_eq!(order(&quick), order(&routed), "{uri}");
            assert_eq!(quick.body, routed.body, "{uri}");
        }
        routed
    }

    /// The answer of [`quick`], if it has one.
    async fn quickly(&self, req: &Request<()>) -> Option<Reply> {
        let res = quick::answer(&self.state, [127, 0, 0, 1].into(), req)?;
        self.quick.fetch_add(1, Relaxed);
        Some(read(res).await)
    }

    /// How many answers came the quick way since the last time.
    fn quick(&self) -> usize {
        self.quick.swap(0, Relaxed)
    }

    async fn ask(&self, method: Method, path: &str, headers: &[(&str, &str)]) -> Reply {
        let mut req = Request::builder()
            .method(method)
            .uri(path)
            .header(header::HOST, "north.studio");
        for (name, value) in headers {
            req = req.header(*name, *value);
        }
        self.send(req.body(Body::empty()).unwrap()).await
    }

    async fn get(&self, path: &str) -> Reply {
        self.ask(Method::GET, path, &[]).await
    }

    /// A call about the site by a new user with `role`.
    async fn call(&self, role: Role, method: Method, path: &str, body: Value) -> Reply {
        let path = format!("/sites/{}{path}", self.site);
        self.api(role, method, &path, body).await
    }

    async fn api(&self, role: Role, method: Method, path: &str, body: Value) -> Reply {
        let session = crate::auth::test_session(&self.state.pool, &new_id(), role_str(role)).await;
        let token = "a".repeat(64);
        self.send(
            Request::builder()
                .method(method)
                .uri(format!("/api/editor{path}"))
                .header(header::HOST, "localhost")
                .header(header::COOKIE, format!("{session}; gesso_csrf={token}"))
                .header("x-csrf-token", token)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
    }

    async fn appearance(&self) -> Value {
        self.call(Role::Owner, Method::GET, "/appearance", Value::Null)
            .await
            .json()
    }
}

/// The copies of a page follow a moment after it. Somebody who asked in between
/// must not be the reason that all others get it as it is.
#[tokio::test]
async fn a_page_that_was_seen_before_its_copies_has_them_later() {
    let env = env().await;
    let page = env.state.public_dir.join("index.html");
    let copy = super::serve::beside(&page, Coding::Br);
    let packed = fs::read(&copy).unwrap();
    for coding in Coding::ALL {
        fs::remove_file(super::serve::beside(&page, coding)).unwrap();
    }
    let root = &env.state.public_dir;
    crate::publish::out_dir::begin(root).unwrap();
    // Another file for the server, as after a publish.
    fs::write(page.with_extension("new"), fs::read(&page).unwrap()).unwrap();
    fs::rename(page.with_extension("new"), &page).unwrap();
    let ask = [("accept-encoding", "br")];
    for _ in 0..3 {
        let bare = env.ask(Method::GET, "/", &ask).await;
        assert_eq!(bare.header(header::CONTENT_ENCODING), "");
        assert!(bare.text().contains(LONG));
    }
    fs::write(&copy, &packed).unwrap();
    let after = env.ask(Method::GET, "/", &ask).await;
    assert_eq!(after.header(header::CONTENT_ENCODING), "br");
    assert_eq!(after.body, packed);
    crate::publish::out_dir::end(root).unwrap();
}

#[tokio::test]
async fn each_client_gets_the_coding_it_takes() {
    let env = env().await;
    let plain = env.get("/").await;
    assert_eq!(plain.status, StatusCode::OK);
    assert!(plain.text().contains(LONG));
    assert_eq!(plain.header(header::CONTENT_ENCODING), "");
    assert_eq!(plain.header(header::VARY), "Accept-Encoding");

    let mut tags = vec![plain.header(header::ETAG).to_owned()];
    for (accept, coding) in [
        ("gzip, deflate, br", Coding::Br),
        ("gzip;q=1.0, br;q=0", Coding::Gzip),
    ] {
        let ask = [("accept-encoding", accept)];
        let packed = env.ask(Method::GET, "/", &ask).await;
        assert_eq!(packed.header(header::CONTENT_ENCODING), coding.token());
        assert!(packed.body.len() * 4 < plain.body.len());
        assert!(unpacks_to(&packed.body, coding, &plain.body));
        assert_eq!(
            packed.header(header::CONTENT_LENGTH),
            packed.body.len().to_string()
        );
        assert_eq!(
            packed.header(header::CONTENT_TYPE),
            "text/html; charset=utf-8"
        );

        let head = env.ask(Method::HEAD, "/", &ask).await;
        assert!(head.body.is_empty());
        for name in [
            header::CONTENT_LENGTH,
            header::CONTENT_ENCODING,
            header::ETAG,
            header::VARY,
            header::CACHE_CONTROL,
            header::CONTENT_SECURITY_POLICY,
        ] {
            assert_eq!(head.header(&name), packed.header(&name), "{name}");
        }

        let tag = packed.header(header::ETAG).to_owned();
        let again = env
            .ask(
                Method::GET,
                "/",
                &[("accept-encoding", accept), ("if-none-match", &tag)],
            )
            .await;
        assert_eq!(again.status, StatusCode::NOT_MODIFIED);
        assert!(again.body.is_empty());
        assert_eq!(again.header(header::ETAG), tag);
        assert_eq!(again.header(header::VARY), "Accept-Encoding");
        tags.push(tag);
    }
    // The same tag for different bytes would let a cache mix them up.
    tags.sort();
    tags.dedup();
    assert_eq!(tags.len(), 3);
}

#[tokio::test]
async fn copies_that_do_not_match_the_page_are_never_sent() {
    let env = env().await;
    let index = env.state.public_dir.join("index.html");
    let br = [("accept-encoding", "br")];
    assert_eq!(
        env.ask(Method::GET, "/", &br)
            .await
            .header(header::CONTENT_ENCODING),
        "br"
    );
    // Someone edits the page by hand and leaves the compressed copy.
    fs::write(&index, "<p>edited</p>").unwrap();
    let edited = env.ask(Method::GET, "/", &br).await;
    assert_eq!(edited.text(), "<p>edited</p>");
    assert_eq!(edited.header(header::CONTENT_ENCODING), "");
}

/// A page is held in memory once somebody asked for it.
#[tokio::test]
async fn a_held_page_follows_its_file_and_leaves_with_it() {
    let env = env().await;
    let public = env.state.public_dir.clone();
    let about = public.join("about");
    fs::create_dir(&about).unwrap();
    fs::write(about.join("index.html"), "<p>one</p>").unwrap();
    let first = env.get("/about/").await;
    assert_eq!(first.text(), "<p>one</p>");
    assert!(env.state.site_cache.held_bytes() > 0);
    let again = env.get("/about/").await;
    assert_eq!(again.headers, first.headers);
    assert_eq!(again.text(), first.text());
    let tag = first.header(header::ETAG);
    let same = [("if-none-match", tag)];
    let known = env.ask(Method::GET, "/about/", &same).await;
    assert_eq!(known.status, StatusCode::NOT_MODIFIED);
    assert!(known.body.is_empty());
    assert_eq!(known.header(header::ETAG), tag);
    assert!(known.headers.get(header::CONTENT_TYPE).is_none());
    let head = env.ask(Method::HEAD, "/about/", &[]).await;
    assert_eq!(head.header(header::CONTENT_LENGTH), "10");
    assert!(head.body.is_empty());

    fs::write(about.join("index.html"), "<p>edited</p>").unwrap();
    assert_eq!(env.get("/about/").await.text(), "<p>edited</p>");
    fs::remove_file(about.join("index.html")).unwrap();
    for _ in 0..2 {
        let gone = env.get("/about/").await;
        assert_eq!(gone.status, StatusCode::NOT_FOUND);
        assert_eq!(gone.header(header::CACHE_CONTROL), "no-cache");
        assert!(gone.headers.get(header::ETAG).is_none());
        assert_eq!(
            gone.header(header::CONTENT_TYPE),
            "text/html; charset=utf-8"
        );
    }
}

#[cfg(unix)]
#[tokio::test]
async fn a_link_in_the_way_does_not_lead_out_of_the_site() {
    let env = env().await;
    let public = env.state.public_dir.clone();
    let outside = tempfile::tempdir().unwrap();
    for dir in [public.join("shop"), outside.path().join("shop")] {
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("index.html"), dir.display().to_string()).unwrap();
        fs::write(dir.join("other.html"), "other").unwrap();
    }
    assert_eq!(env.get("/shop/").await.status, StatusCode::OK);
    fs::remove_dir_all(public.join("shop")).unwrap();
    let link = |to: PathBuf| std::os::unix::fs::symlink(to, public.join("shop")).unwrap();
    link(outside.path().join("shop"));
    for path in [
        "/shop/",
        "/shop/index.html",
        "/shop/other",
        "/shop/other.html",
    ] {
        for _ in 0..2 {
            let reply = env.get(path).await;
            assert_eq!(reply.status, StatusCode::NOT_FOUND, "{path}");
        }
    }
}

#[tokio::test]
async fn server_files_are_not_pages() {
    let env = env().await;
    for path in [
        "/index.html.br",
        "/index.html.gz",
        "/_headers",
        "/_redirects",
        "/.gesso-site.json",
    ] {
        let res = env.get(path).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{path}");
        assert!(res.text().contains("Page not found"), "{path}");
    }
    let missing = env.get("/nope/").await;
    assert_eq!(missing.header(header::CACHE_CONTROL), "no-cache");
    assert_eq!(missing.header(header::ETAG), "");
    let conditional = env
        .ask(Method::GET, "/nope/", &[("if-none-match", "*")])
        .await;
    assert_eq!(conditional.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_policy_follows_the_content_and_the_editor_keeps_its_own() {
    let plain = env().await;
    let home = plain.get("/").await;
    assert_eq!(home.sources("frame-src"), ["'none'"]);
    assert_eq!(home.sources("img-src"), ["'self'", "data:"]);
    assert_eq!(home.sources("script-src"), ["'none'"]);
    assert_eq!(
        home.header(header::REFERRER_POLICY),
        "strict-origin-when-cross-origin"
    );
    assert_eq!(
        home.header("cross-origin-opener-policy"),
        "same-origin-allow-popups"
    );

    let env = env_with(
        json!({"id":"root","kind":"page","children":[
            {"id":"e","kind":"embed","props":{"href":"https://youtu.be/dQw4w9WgXcQ"}},
            {"id":"i","kind":"image","props":{"src":"https://images.example.net/a.jpg"}}
        ]}),
        None,
    )
    .await;
    let home = env.get("/").await;
    assert!(home
        .text()
        .contains("youtube-nocookie.com/embed/dQw4w9WgXcQ"));
    assert_eq!(
        home.sources("frame-src"),
        ["https://www.youtube-nocookie.com"]
    );
    assert_eq!(home.sources("img-src"), ["'self'", "data:", "https:"]);
    assert_eq!(home.sources("script-src"), ["'none'"]);
    let policy = home.header(header::CONTENT_SECURITY_POLICY);
    let file = fs::read_to_string(env.state.public_dir.join("_headers")).unwrap();
    assert!(file.contains(&format!("  Content-Security-Policy: {policy}\n")));

    let editor = env.get("/editor/").await;
    assert_eq!(editor.header(header::REFERRER_POLICY), "no-referrer");
    assert_eq!(editor.header("cross-origin-opener-policy"), "same-origin");
    assert!(!editor
        .header(header::CONTENT_SECURITY_POLICY)
        .contains("youtube"));
}

#[tokio::test]
async fn a_folder_from_an_older_version_is_closed_until_it_is_rebuilt() {
    let env = env_with(
        json!({"id":"root","kind":"page","children":[
            {"id":"e","kind":"embed","props":{"href":"https://vimeo.com/123456789"}}
        ]}),
        None,
    )
    .await;
    let info = env.state.public_dir.join(info::FILE);
    fs::remove_file(&info).unwrap();
    assert_eq!(env.get("/").await.sources("frame-src"), ["'none'"]);

    let again = || AppState::new(&env.state.config, env.state.pool.clone());
    crate::publish::start(&again()).await;
    assert!(info.is_file());
    assert_eq!(
        env.get("/").await.sources("frame-src"),
        ["https://player.vimeo.com"]
    );
    let before = fs::metadata(&info).unwrap().modified().unwrap();
    crate::publish::start(&again()).await;
    assert_eq!(fs::metadata(&info).unwrap().modified().unwrap(), before);
}

#[tokio::test]
async fn one_switch_measures_the_served_site() {
    let env = env().await;
    assert!(!env.get("/").await.text().contains("<script"));
    let refused = env
        .call(
            Role::Editor,
            Method::PUT,
            "/metrics",
            json!({"enabled": true}),
        )
        .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    let on = env
        .call(
            Role::Owner,
            Method::PUT,
            "/metrics",
            json!({"enabled": true}),
        )
        .await;
    assert_eq!(on.json(), json!({"enabled": true, "staticExport": "ok"}));

    let home = env.get("/").await;
    let html = home.text();
    assert!(html.contains(&format!("data-site=\"{}\" data-pages", env.site)));
    assert_eq!(home.sources("script-src"), ["'self'"]);
    let src = html
        .split("<script type=\"module\" src=\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .unwrap();
    let script = env.get(src).await;
    assert_eq!(script.status, StatusCode::OK, "{src}");
    assert_eq!(
        script.header(header::CONTENT_TYPE),
        "text/javascript; charset=utf-8"
    );
    assert!(script.header(header::CACHE_CONTROL).contains("immutable"));

    let view = Request::post(format!("/metrics/{}", env.site))
        .header(header::HOST, "north.studio")
        .header(header::ORIGIN, "https://north.studio")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({"view": "12345678-1234-1234-1234-123456789012", "metric": "view", "value": 1, "slug": ""})
                .to_string(),
        ))
        .unwrap();
    assert_eq!(env.send(view).await.status, StatusCode::NO_CONTENT);

    // A static host has nothing that could count, so its copy has no script.
    let copy = archive::snapshot(&env.state.public_dir, "https://cms.example", false)
        .await
        .unwrap();
    let names: Vec<&str> = copy.files.iter().map(|f| f.rel.as_str()).collect();
    assert_eq!(
        names,
        [
            "404.html",
            "_headers",
            "index.html",
            "robots.txt",
            "sitemap.xml"
        ]
    );
    for file in &copy.files {
        let text = fs::read_to_string(&file.path).unwrap();
        assert_eq!(text.len() as u64, file.len, "{}", file.rel);
        assert!(!text.contains("<script"), "{}", file.rel);
        if file.rel == "_headers" {
            assert!(text.contains("script-src 'none'"));
        }
    }
    drop(copy);

    // Another host can send the views here, when it is asked to.
    let copy = archive::snapshot(&env.state.public_dir, "https://cms.example", true)
        .await
        .unwrap();
    let text = |rel: &str| {
        let file = copy.files.iter().find(|f| f.rel == rel).unwrap();
        fs::read_to_string(&file.path).unwrap()
    };
    let to = format!("https://cms.example/metrics/{}", env.site);
    let headers = text("_headers");
    assert!(
        headers.contains(&format!("connect-src 'self' {to};")),
        "{headers}"
    );
    assert!(headers.contains("script-src 'self'"));
    let home = text("index.html");
    let (path, _) = home.split_once("data-site").unwrap();
    let (_, path) = path.rsplit_once("src=\"/").unwrap();
    let (path, version) = path.split_once('?').unwrap();
    assert_eq!(version.trim_end_matches("\" ").len(), 8);
    assert!(text(path).contains("`https://cms.example/metrics/"));

    // The copy is linked to the live files, which must stay as they were.
    assert!(env.get("/").await.text().contains("<script"));

    env.call(
        Role::Owner,
        Method::PUT,
        "/metrics",
        json!({"enabled": false}),
    )
    .await;
    let off = env.get("/").await;
    assert!(!off.text().contains("<script"));
    assert_eq!(off.sources("script-src"), ["'none'"]);
}

#[tokio::test]
async fn analytics_are_added_by_id_and_checked() {
    let env = env().await;
    let path = "/analytics/providers";
    let put = |role, tags: Value| env.call(role, Method::PUT, path, json!({"tags": tags}));
    let plausible = json!([{"provider":"plausible","id":" https://North.studio/ "}]);
    assert_eq!(
        put(Role::Editor, plausible.clone()).await.status,
        StatusCode::FORBIDDEN
    );
    let bad = put(
        Role::Owner,
        json!([{"provider":"fathom","id":"ABCDEFGH"},{"provider":"google","id":"GTM-ABC123"}]),
    )
    .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(bad.json()["field"], "tags.1");
    assert!(bad.json()["message"]
        .as_str()
        .unwrap()
        .contains("Tag Manager"));
    let unknown = put(Role::Owner, json!([{"provider":"evil","id":"x"}])).await;
    assert!(unknown.status.is_client_error());

    let saved = put(Role::Owner, plausible).await.json();
    assert_eq!(
        saved["tags"],
        json!([{"provider":"plausible","id":"north.studio"}])
    );
    assert_eq!(saved["staticExport"], "ok");
    assert_eq!(saved["providers"].as_array().unwrap().len(), 7);
    let home = env.get("/").await;
    assert!(home.text().contains("data-domain=\"north.studio\""));
    assert_eq!(home.sources("script-src"), ["https://plausible.io"]);
    assert_eq!(home.sources("connect-src"), ["https://plausible.io"]);

    // With page views on too, other scripts still reach only that endpoint.
    env.call(
        Role::Owner,
        Method::PUT,
        "/metrics",
        json!({"enabled": true}),
    )
    .await;
    assert_eq!(
        env.get("/").await.sources("connect-src"),
        [
            format!("north.studio/metrics/{}", env.site),
            "https://plausible.io".to_owned()
        ]
    );

    // Saving something else on the Appearance page keeps the provider.
    let mut doc = env.appearance().await;
    doc.as_object_mut().unwrap().remove("analytics");
    doc["links"] = json!([{"label":"Home","href":"/","depth":0}]);
    let kept = env
        .call(Role::Editor, Method::PUT, "/appearance", doc)
        .await;
    assert_eq!(kept.status, StatusCode::OK);
    assert_eq!(kept.json()["analytics"], saved["tags"]);
}

#[tokio::test]
async fn a_web_font_is_served_from_the_site() {
    let (service, asked) = fonts::tests::service(fonts::tests::CSS).await;
    let env = env_with(text(), Some(service)).await;
    let mut doc = env.appearance().await;
    doc["webfont_url"] = json!("https://fonts.googleapis.com/css2?family=Source+Serif+4");
    let saved = env
        .call(Role::Editor, Method::PUT, "/appearance", doc)
        .await
        .json();
    assert_eq!(saved["webfont"]["files"], 2);
    assert_eq!(saved["webfont"]["reason"], Value::Null);
    assert_eq!(saved["webfont_family"], "\"Source Serif 4\", serif");

    let home = env.get("/").await;
    let html = home.text();
    assert!(!html.contains("googleapis") && !html.contains("gstatic"));
    assert!(html.contains("@font-face{font-family:\"Source Serif 4\""));
    assert_eq!(home.sources("font-src"), ["'self'"]);
    assert_eq!(home.sources("style-src"), ["'unsafe-inline'"]);
    let src = html
        .split("rel=\"preload\" as=\"font\" type=\"font/woff2\" href=\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .unwrap();
    let font = env.get(src).await;
    assert_eq!(font.status, StatusCode::OK);
    assert_eq!(font.header(header::CONTENT_TYPE), "font/woff2");
    assert!(font.header(header::CACHE_CONTROL).contains("immutable"));
    assert_eq!(font.header(header::ACCEPT_RANGES), "bytes");
    assert_eq!(font.header(header::VARY), "");

    let part = env.ask(Method::GET, src, &[("range", "bytes=0-3")]).await;
    assert_eq!(part.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(part.body, b"wOF2");
    assert_eq!(
        part.header(header::CONTENT_RANGE),
        format!("bytes 0-3/{}", font.body.len())
    );
    let beyond = env
        .ask(Method::GET, src, &[("range", "bytes=999999-")])
        .await;
    assert_eq!(beyond.status, StatusCode::RANGE_NOT_SATISFIABLE);

    // The canvas loads the same files, before and without a publish.
    let page = gesso_db::pages::list(&env.state.pool, &env.site)
        .await
        .unwrap();
    let canvas = env
        .api(
            Role::Editor,
            Method::GET,
            &format!("/pages/{}/canvas", page[0].id),
            Value::Null,
        )
        .await;
    let sheet = canvas.json()["webfont"].as_str().unwrap().to_owned();
    assert!(sheet.starts_with("/media/fonts/"), "{sheet}");
    fs::remove_dir_all(env.state.public_dir.join("media")).unwrap();
    for (path, kind) in [
        (sheet.as_str(), "text/css; charset=utf-8"),
        (src, "font/woff2"),
    ] {
        let file = env.get(path).await;
        assert_eq!(file.status, StatusCode::OK, "{path}");
        assert_eq!(file.header(header::CONTENT_TYPE), kind);
        // The canvas is sandboxed, so its requests come from no origin.
        assert_eq!(file.header(header::ACCESS_CONTROL_ALLOW_ORIGIN), "*");
    }
    for name in ["../../gesso.db", "%2e%2e%2fgesso.db", "x.css", ".tmp"] {
        let file = env.get(&format!("/media/fonts/{name}")).await;
        assert_eq!(file.status, StatusCode::NOT_FOUND, "{name}");
    }

    // The next save does not fetch the font again.
    let before = asked.lock().unwrap().len();
    let again = env
        .call(Role::Editor, Method::PUT, "/appearance", saved.clone())
        .await;
    assert_eq!(again.json()["webfont"], saved["webfont"]);
    assert_eq!(asked.lock().unwrap().len(), before);
}

#[tokio::test]
async fn a_font_service_that_is_down_leaves_a_working_link_and_a_reason() {
    let env = env_with(text(), Some("http://127.0.0.1:1".into())).await;
    let mut doc = env.appearance().await;
    doc["webfont_url"] = json!("https://fonts.googleapis.com/css2?family=Newsreader");
    let saved = env
        .call(Role::Editor, Method::PUT, "/appearance", doc)
        .await
        .json();
    let reason = saved["webfont"]["reason"].as_str().unwrap();
    assert!(reason.contains("could not be reached"), "{reason}");
    assert_eq!(saved["webfont_family"], "\"Newsreader\", sans-serif");
    let home = env.get("/").await;
    assert!(home
        .text()
        .contains("href=\"https://fonts.googleapis.com/css2?family=Newsreader\""));
    assert_eq!(
        home.sources("font-src"),
        ["'self'", "https://fonts.gstatic.com"]
    );

    let retry = env
        .call(
            Role::Editor,
            Method::POST,
            "/appearance/webfont",
            Value::Null,
        )
        .await;
    assert_eq!(retry.status, StatusCode::OK);
    assert_eq!(retry.json()["revision"], 2);
}

#[tokio::test]
async fn an_unsupported_font_is_refused_but_an_old_one_does_not_block_saving() {
    let env = env().await;
    let mut doc = env.appearance().await;
    doc["webfont_url"] = json!("https://cdn.example.net/font.css");
    let refused = env
        .call(Role::Owner, Method::PUT, "/appearance", doc.clone())
        .await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(refused.json()["field"], "webfont_url");

    let old = json!({"revision":1,"components":[],"links":[],"theme":null,
        "webfont_url":"https://cdn.example.net/font.css","webfont_family":"Old"});
    sqlx::query("INSERT INTO site_appearance(site_id,revision,document) VALUES(?,1,?)")
        .bind(&env.site)
        .bind(old.to_string())
        .execute(&env.state.pool)
        .await
        .unwrap();
    let mut doc = env.appearance().await;
    doc["links"] = json!([{"label":"Home","href":"/","depth":0}]);
    let saved = env.call(Role::Owner, Method::PUT, "/appearance", doc).await;
    assert_eq!(saved.status, StatusCode::OK);
    assert_eq!(saved.json()["webfont_url"], Value::Null);
}

/// An owner lets code of another service in, and takes it back.
#[tokio::test]
async fn code_from_another_service_is_let_in_by_an_owner_only() {
    let env = env().await;
    let before = env.get("/").await;
    let was = env
        .call(Role::Owner, Method::GET, "/code", Value::Null)
        .await
        .json();
    assert_eq!(
        was,
        json!({ "on": false, "hosts": [], "embeds": [], "revision": 0, "besideEditor": false })
    );
    let change = json!({ "revision": 0, "on": true, "hosts": ["chat.test"], "embeds": [
        { "id": "", "name": "Newsletter", "height": 200, "hosts": ["news.test"],
          "html": "<form action='https://news.test/in'></form>" },
        { "id": "", "name": "Comments", "height": 500, "address": "https://talk.test/t" },
    ] });
    for role in [Role::Editor, Role::Viewer] {
        let no = env.call(role, Method::PUT, "/code", change.clone()).await;
        assert_eq!(no.status, StatusCode::FORBIDDEN);
    }
    let mut own = change.clone();
    own["embeds"][1]["address"] = json!("https://north.studio/x");
    let no = env.call(Role::Owner, Method::PUT, "/code", own).await;
    assert_eq!(no.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(no.json()["field"], "embeds.1.address");

    let saved = env.call(Role::Owner, Method::PUT, "/code", change).await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.text());
    let saved = saved.json();
    let late = json!({ "revision": 0, "on": false });
    let late = env.call(Role::Owner, Method::PUT, "/code", late).await;
    assert_eq!(late.status, StatusCode::CONFLICT);
    let said: String =
        sqlx::query_scalar("SELECT detail FROM audit_log WHERE event = 'code.update'")
            .fetch_one(&env.state.pool)
            .await
            .unwrap();
    assert_eq!(
        said,
        "on; pages: chat.test; Newsletter: news.test; Comments: https://talk.test/t"
    );
    let seen = env.call(Role::Editor, Method::GET, "/code", Value::Null);
    let seen = seen.await.json();
    assert_eq!(seen["embeds"][0]["name"], "Newsletter");
    assert!(!seen.to_string().contains(".test"), "{seen}");
    let to_add = env.call(Role::Editor, Method::GET, "/addon-blocks", Value::Null);
    let to_add = to_add.await.json();
    assert_eq!(to_add["outside"], seen["embeds"], "{to_add}");
    assert!(env.appearance().await.get("code").is_none());

    // Nothing shows it yet, so nothing is different.
    let after = env.get("/").await;
    assert_eq!(before.body, after.body);
    let policy = |reply: &Reply| reply.header(header::CONTENT_SECURITY_POLICY).to_owned();
    assert_eq!(policy(&before), policy(&after));

    let id = |n: usize| saved["embeds"][n]["id"].as_str().unwrap().to_owned();
    let tree = json!({"id":"root","kind":"page","children":[
        {"id":"a","kind":"embed","props":{"href": format!("code:{}", id(0))}},
        {"id":"b","kind":"embed","props":{"href": format!("code:{}", id(1))}},
    ]});
    let page = fixture::page(&env.state.pool, &env.site, "news", "News", tree).await;
    published::publish_page(&env.state.pool, &page)
        .await
        .unwrap();
    assert_eq!(owe(&env.state).pay().await, "ok");
    let news = env.get("/news/").await;
    let file = format!("/embeds/{}.html", id(0));
    assert!(news.text().contains(&format!("<iframe src=\"{file}\"")));
    let frames = ["'self'", "https://news.test", "https://talk.test"];
    assert_eq!(news.sources("frame-src"), frames);
    assert_eq!(news.sources("script-src"), ["'none'"]);
    let framed = env.get(&file).await;
    assert_eq!(framed.status, StatusCode::OK);
    assert_eq!(framed.header(header::X_FRAME_OPTIONS), "SAMEORIGIN");
    assert_eq!(framed.sources("form-action"), ["https://news.test"]);
    assert!(policy(&framed).ends_with(
        "sandbox allow-scripts allow-forms allow-popups allow-popups-to-escape-sandbox"
    ));
    assert_eq!(framed.sources("frame-ancestors"), ["'self'"]);

    // Off, and it is gone with its file, but not forgotten.
    let mut off = saved.clone();
    for key in ["besideEditor", "staticExport"] {
        off.as_object_mut().unwrap().remove(key);
    }
    off["on"] = json!(false);
    let off = env.call(Role::Owner, Method::PUT, "/code", off).await;
    assert_eq!(off.status, StatusCode::OK, "{}", off.text());
    assert_eq!(off.json()["embeds"], saved["embeds"]);
    let to_add = env.call(Role::Editor, Method::GET, "/addon-blocks", Value::Null);
    assert!(to_add.await.json().get("outside").is_none());
    assert!(!env.get("/news/").await.text().contains("<iframe"));
    assert_eq!(env.get(&file).await.status, StatusCode::NOT_FOUND);
}

/// A script can do on a page what the page can. Where the editor has the same
/// address, that would be too much.
#[tokio::test]
async fn named_scripts_do_not_run_beside_the_editor() {
    let env = env().await;
    let change = json!({ "revision": 0, "on": true, "hosts": ["chat.test"] });
    let saved = env.call(Role::Owner, Method::PUT, "/code", change).await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.text());
    let mut doc = env.appearance().await;
    doc["head_html"] = json!(
        r#"<script src="https://chat.test/w.js" async></script><script src="https://other.test/w.js"></script>"#
    );
    let saved = env.call(Role::Owner, Method::PUT, "/appearance", doc).await;
    assert_eq!(saved.json()["removed"].as_array().unwrap().len(), 1);
    let page = env.get("/").await;
    assert!(page.text().contains("https://chat.test/w.js"));
    assert!(!page.text().contains("other.test"));
    assert_eq!(page.sources("script-src"), ["https://chat.test"]);
    for host in ["localhost", "127.0.0.1:4848"] {
        let ask = Request::get("/").header(header::HOST, host);
        let beside = env.send(ask.body(Body::empty()).unwrap()).await;
        assert_eq!(beside.sources("script-src"), ["'none'"], "{host}");
    }
}

#[tokio::test]
async fn saving_head_html_names_what_was_left_out() {
    let env = env().await;
    let mut doc = env.appearance().await;
    doc["head_html"] =
        json!(r#"<meta name="google-site-verification" content="abc"><script>gtag()</script>"#);
    let saved = env
        .call(Role::Owner, Method::PUT, "/appearance", doc)
        .await
        .json();
    assert_eq!(saved["removed"].as_array().unwrap().len(), 1);
    assert!(saved["removed"][0]["reason"]
        .as_str()
        .unwrap()
        .contains("Inline JavaScript"));
    assert!(env.appearance().await.get("removed").is_none());
    // The editor sends the whole reply back with its next change.
    let next = env
        .call(Role::Owner, Method::PUT, "/appearance", saved)
        .await;
    assert_eq!(next.status, StatusCode::OK);
}

#[test]
fn safe_rel_rejects_traversal_and_dotfiles() {
    assert_eq!(safe_rel("/about/"), Some(PathBuf::from("about")));
    assert!(safe_rel("/../etc/passwd").is_none());
    assert!(safe_rel("/foo/../../etc/passwd").is_none());
    assert!(safe_rel("/.gesso-publish.json").is_none());
    assert!(safe_rel("/about/%2e%2e/secret").is_none());
    assert!(safe_rel("/a\\b").is_none());
    assert_eq!(safe_rel("/"), Some(PathBuf::from("index.html")));
    assert_eq!(
        safe_rel("/about%2Fteam"),
        Some(PathBuf::from("about").join("team"))
    );
}

#[tokio::test]
async fn edit_behind_an_address_leads_to_the_editor_and_changes_nothing_else() {
    let env = env().await;
    let plain = env.get("/").await;
    for (asked, open) in [
        ("/?edit", "/"),
        ("/?utm=a&edit", "/"),
        ("/about/?edit=", "/about/"),
        ("/caf%C3%A9&tea?edit", "/caf%25C3%25A9%26tea"),
    ] {
        let reply = env.get(asked).await;
        assert_eq!(reply.status, StatusCode::SEE_OTHER, "{asked}");
        let to = format!("/editor/?open={open}");
        assert_eq!(reply.header(header::LOCATION), to, "{asked}");
        assert_eq!(reply.header(header::CACHE_CONTROL), "no-store");
        assert_eq!(reply.header(header::SET_COOKIE), "");
    }
    // Other words, and addresses that are not of the site, mean what they did.
    assert_eq!(env.get("/?credit").await.body, plain.body);
    assert_eq!(env.get("/?q=edit").await.body, plain.body);
    assert_eq!(env.get("/healthz?edit").await.status, StatusCode::OK);
    assert!(!plain.text().contains("editor"));
}

/// A page in the folder that no publish knows of.
fn put(env: &Env, folder: &str, text: &str) -> PathBuf {
    let folder = env.state.public_dir.join(folder);
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("index.html"), text).unwrap();
    folder
}

fn visit(path: &str, headers: &[(&str, &str)]) -> Request<()> {
    let mut req = Request::builder().uri(path).header("host", "north.studio");
    for (name, value) in headers {
        req = req.header(*name, *value);
    }
    req.body(()).unwrap()
}

/// `Env::send` compares each of these with what the router says.
#[tokio::test]
async fn a_page_in_memory_is_answered_the_quick_way_with_the_same_words() {
    let env = env().await;
    for folder in ["about", "blog/a-post", "de", "de/ueber_uns-2"] {
        put(&env, folder, folder);
    }
    let packed = [("accept-encoding", "gzip, deflate, br")];
    for path in [
        "/",
        "/about/",
        "/about",
        "/blog/a-post/",
        "/de/",
        "/de/ueber_uns-2/",
    ] {
        for headers in [&[][..], &packed] {
            for _ in 0..3 {
                assert_eq!(
                    env.ask(Method::GET, path, headers).await.status,
                    200,
                    "{path}"
                );
            }
            assert_eq!(env.quick(), 3, "{path}");
        }
    }
    let home = env.ask(Method::GET, "/", &packed).await;
    assert_eq!(home.header(header::CONTENT_ENCODING), "br");
    let tag = home.header(header::ETAG);
    let same = [packed[0], ("if-none-match", tag)];
    let other = [packed[0], ("if-none-match", "\"other\"")];
    assert_eq!(env.ask(Method::GET, "/", &same).await.status, 304);
    assert_eq!(env.ask(Method::GET, "/", &other).await.status, 200);
    for more in [
        ("range", "bytes=0-3"),
        ("cookie", "a=b"),
        ("sec-fetch-site", "cross-site"),
        ("x-forwarded-for", "203.0.113.9"),
        (
            "user-agent",
            "Mozilla/5.0 AppleWebKit/605.1.15 Safari/605.1.15",
        ),
    ] {
        assert_eq!(env.ask(Method::GET, "/", &[more]).await.status, 200);
    }
    assert_eq!(env.quick(), 8);
    // Each name of the site has a policy of its own.
    for host in [
        "north.studio",
        "www.north.studio:8080",
        "localhost",
        "127.0.0.1:4848",
        "a b",
    ] {
        for _ in 0..2 {
            let req = Request::builder().uri("/about/").header("host", host);
            env.send(req.body(Body::empty()).unwrap()).await;
        }
    }
    assert_eq!(env.quick(), 10);
    // More names than are kept.
    for n in 0..40 {
        let req = Request::builder()
            .uri("/")
            .header("host", format!("n{n}.example"));
        env.send(req.body(Body::empty()).unwrap()).await;
    }
    assert_eq!(env.quick(), 40);
}

#[tokio::test]
async fn whatever_is_not_a_plain_visit_goes_through_the_router() {
    let env = env().await;
    put(&env, "about", "about");
    // Apps ask here, and whoever reads it may get a page of the site.
    put(&env, "mcp", "a page");
    put(&env, "mcp/files/a", "a page");
    put(&env, "healthz", "never");
    fs::write(env.state.public_dir.join("notes.html"), "notes").unwrap();
    for path in [
        "/about/?edit",
        "/about/?",
        "/about/?a=1",
        "/about/index.html",
        "/notes",
        "/notes.html",
        "/About/",
        "/%61bout/",
        "/nope/",
        "/mcp",
        "/mcp/files/a",
        "/healthz",
        "/editor/",
        "/404.html",
    ] {
        for _ in 0..3 {
            env.get(path).await;
        }
        assert_eq!(env.quick(), 0, "{path}");
    }
    env.get("/about/").await;
    assert_eq!(env.quick(), 1);
    for method in [Method::HEAD, Method::POST, Method::OPTIONS] {
        env.ask(method, "/about/", &[]).await;
    }
    // The router was never asked for this one, which it could lead elsewhere.
    assert!(env.quickly(&visit("/about", &[])).await.is_none());
    let whole = visit("http://north.studio/about/", &[]);
    assert!(env.quickly(&whole).await.is_none());
}

/// While nothing may change, or the site is replaced, the router decides about each
/// visit. It sends the page as before.
#[tokio::test]
async fn a_switch_that_is_on_leaves_every_visit_to_the_router() {
    use crate::host::switch::{Flags, Stopped};
    let env = env().await;
    let ask = || async {
        let reply = env.get("/").await;
        (reply.status.as_u16(), env.quick())
    };
    ask().await;
    assert_eq!(ask().await, (200, 1));
    for read_only in [true, false] {
        let switch = json!({"readOnly": read_only, "offline": false, "message": ""});
        env.api(Role::Owner, Method::PUT, "/switch", switch).await;
        assert_eq!(ask().await, (200, usize::from(!read_only)));
    }
    let last = gesso_db::begin_immediate(&env.state.pool).await.unwrap();
    let stopped = Stopped::after(&env.state, last).await.unwrap();
    assert_eq!(ask().await, (200, 0));
    drop(stopped);
    assert_eq!(ask().await, (200, 1));
    // Whoever runs the server has switches of its own, in a file.
    for (offline, seen) in [(false, (200, 0)), (true, (503, 0))] {
        env.state.switch.set_host(Flags {
            read_only: !offline,
            offline,
            message: String::new(),
        });
        assert_eq!(ask().await, seen);
    }
    env.state.switch.set_host(Flags::default());
    assert_eq!(ask().await, (200, 1));
}

/// After many other files, what is known about files is forgotten. What is held
/// stays, and has to find its way back.
#[tokio::test]
async fn a_page_in_memory_stays_on_the_quick_way_after_many_others() {
    let env = env().await;
    env.get("/").await;
    env.quick();
    env.state.site_cache.forget_known();
    env.get("/").await;
    env.quick();
    env.get("/").await;
    assert_eq!(env.quick(), 1);
}

/// Where a file cannot be read at once, only what is held is looked for.
#[tokio::test]
async fn a_page_that_cannot_be_read_at_once_costs_no_second_look() {
    let env = env().await;
    let cache = &env.state.site_cache;
    let page = env.state.public_dir.join("index.html");
    env.get("/").await;
    assert!(cache.may_have(&page, quick::Written::Slash));
    cache.at_once.give_up();
    assert!(cache.may_have(&page, quick::Written::Slash));
    cache.held.forget();
    assert!(!cache.may_have(&page, quick::Written::Slash));
}

/// The quick way asks the folder as well, each time.
#[tokio::test]
async fn a_change_shows_at_the_next_visit_on_the_quick_way_too() {
    let env = env().await;
    let public = env.state.public_dir.clone();
    let about = put(&env, "about", "one");
    let ask = || async {
        let reply = env.get("/about/").await;
        (reply.status.as_u16(), reply.text(), env.quick())
    };
    let warm = || async {
        ask().await;
        assert_eq!(ask().await.2, 1);
    };
    warm().await;
    // By hand, in place and as a new file.
    fs::write(about.join("index.html"), "two").unwrap();
    let quick = env.quickly(&visit("/about/", &[])).await;
    assert!(quick.is_none(), "the old page is not sent");
    assert_eq!(ask().await.1, "two");
    fs::write(public.join("new"), "six").unwrap();
    fs::rename(public.join("new"), about.join("index.html")).unwrap();
    assert!(env.quickly(&visit("/about/", &[])).await.is_none());
    assert_eq!(ask().await.1, "six");

    // The policy of the site.
    warm().await;
    let before = env.get("/about/").await;
    let file = public.join(info::FILE);
    let policy = fs::read_to_string(&file).unwrap();
    fs::write(
        &file,
        policy.replace("default-src 'self'", "default-src 'none'"),
    )
    .unwrap();
    let after = env.quickly(&visit("/about/", &[])).await.unwrap();
    assert_ne!(after.headers, before.headers);
    assert_eq!(after.headers, env.get("/about/").await.headers);
    // A page with a policy of its own.
    let mut own: Value = serde_json::from_str(&policy).unwrap();
    own["framed"] = json!({"about/index.html": "default-src 'none'"});
    fs::write(&file, own.to_string()).unwrap();
    env.quick();
    let framed = env.get("/about/").await;
    assert_eq!(
        framed.header(header::CONTENT_SECURITY_POLICY),
        "default-src 'none'"
    );
    assert_eq!(env.quick(), 0);
    fs::remove_file(&file).unwrap();
    env.get("/about/").await;
    assert_eq!(env.quick(), 1);

    // An old address, also one that is written in other letters.
    for rule in ["/about/ /elsewhere/ 301!\n", "/About/ /elsewhere/ 301!\n"] {
        warm().await;
        fs::write(public.join("_redirects"), rule).unwrap();
        assert!(
            env.quickly(&visit("/about/", &[])).await.is_none(),
            "{rule}"
        );
        ask().await;
        fs::remove_file(public.join("_redirects")).unwrap();
    }

    // The site is taken offline, and is back.
    warm().await;
    let home = fs::read(public.join("index.html")).unwrap();
    fs::remove_file(public.join("index.html")).unwrap();
    assert!(env.quickly(&visit("/about/", &[])).await.is_none());
    fs::write(public.join("index.html"), home).unwrap();
    warm().await;
    let switch = json!({"readOnly": false, "offline": true, "message": ""});
    let away = env.api(Role::Owner, Method::PUT, "/switch", switch).await;
    assert!(away.status.is_success(), "{} {}", away.status, away.text());
    let closed = ask().await;
    assert_eq!((closed.0, closed.2), (503, 0));
    let switch = json!({"readOnly": false, "offline": false, "message": ""});
    env.api(Role::Owner, Method::PUT, "/switch", switch).await;

    // The page is taken offline.
    warm().await;
    fs::remove_file(about.join("index.html")).unwrap();
    assert!(env.quickly(&visit("/about/", &[])).await.is_none());
    assert_eq!(ask().await.0, 404);
}

#[cfg(unix)]
#[tokio::test]
async fn the_quick_way_follows_no_link() {
    let env = env().await;
    let public = env.state.public_dir.clone();
    let shop = put(&env, "shop", "shop");
    env.get("/shop/").await;
    assert_eq!(env.quick(), 1);
    // The same file, so that it looks as before, behind a link.
    let outside = tempfile::tempdir_in(public.parent().unwrap()).unwrap();
    let moved = outside.path().join("shop");
    fs::rename(&shop, &moved).unwrap();
    std::os::unix::fs::symlink(&moved, &shop).unwrap();
    assert!(env.quickly(&visit("/shop/", &[])).await.is_none());
    fs::remove_file(&shop).unwrap();
    fs::create_dir(&shop).unwrap();
    std::os::unix::fs::symlink(moved.join("index.html"), shop.join("index.html")).unwrap();
    assert!(env.quickly(&visit("/shop/", &[])).await.is_none());
    assert_eq!(env.get("/shop/").await.status, 404);
}

#[tokio::test]
async fn the_quick_way_spends_the_same_share_of_an_address() {
    let mut env = env().await;
    env.state.site_limiter = std::sync::Arc::new(crate::http::RateLimiter::new(5, 0));
    let front = crate::http::Front::with_pages(app_for_test(env.state.clone()), &env.state);
    let ask = || async {
        let from = ([203, 0, 113, 7], 1).into();
        front
            .answer(from, visit("/", &[]).map(|()| Body::empty()))
            .await
    };
    for n in 0..5 {
        assert_eq!(ask().await.status(), 200, "{n}");
    }
    let busy = ask().await;
    assert_eq!(busy.status(), 429);
    assert_eq!(busy.headers()["retry-after"], "5");
}

/// The limit is for the visitor that a trusted proxy names, not for the proxy.
#[tokio::test]
async fn the_quick_way_knows_the_visitor_behind_a_proxy() {
    let mut env = env().await;
    env.get("/").await;
    env.state.site_limiter = std::sync::Arc::new(crate::http::RateLimiter::new(2, 0));
    env.state.trusted_proxy = Some("127.0.0.1".parse().unwrap());
    let from = |ip| visit("/", &[("x-forwarded-for", ip)]);
    for ip in ["203.0.113.7", "203.0.113.8"] {
        for n in 0..3 {
            let quick = env.quickly(&from(ip)).await;
            assert_eq!(quick.is_some(), n < 2, "{ip} {n}");
        }
    }
    // One that is not trusted cannot name another visitor to get a new share.
    env.state.trusted_proxy = None;
    for (n, ip) in ["203.0.113.20", "203.0.113.21", "203.0.113.22"]
        .into_iter()
        .enumerate()
    {
        assert_eq!(env.quickly(&from(ip)).await.is_some(), n < 2, "{n}");
    }
}

#[derive(Clone, Default)]
struct Lines(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for Lines {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn the_quick_way_writes_the_same_line_into_the_log() {
    let env = env().await;
    env.get("/").await;
    let lines = Lines::default();
    let writer = lines.clone();
    let log = tracing_subscriber::fmt()
        .with_ansi(false)
        .without_time()
        .with_writer(move || writer.clone())
        .finish();
    // While there is only one log, the first thread that writes a line decides
    // for all whether the line is wanted, and the other tests have no log.
    let silent = tracing_subscriber::fmt().with_max_level(tracing::level_filters::LevelFilter::OFF);
    let _second = tracing::Dispatch::new(silent.finish());
    let _log = tracing::subscriber::set_default(log);
    // `send` asks both ways.
    env.quick();
    env.get("/").await;
    assert_eq!(env.quick(), 1);
    let text = String::from_utf8(lines.0.lock().unwrap().clone()).unwrap();
    let of_visits = |line: &&str| line.contains("path=\"/\"");
    let without_time = |line: &str| line.split(" latency_ms=").next().unwrap().to_owned();
    let visits: Vec<_> = text.lines().filter(of_visits).map(without_time).collect();
    assert_eq!(visits.len(), 2, "{text}");
    assert_eq!(visits[0], visits[1]);
    assert!(visits[0].contains("status=200"), "{text}");
}

/// Memory is what visitors would wait for each other for: the allocator of the
/// program for Linux lets in one thread at a time.
#[tokio::test]
async fn a_page_in_memory_asks_for_little_more() {
    let env = env().await;
    let pages = crate::http::Front::with_pages(env.app.clone(), &env.state);
    let routes = crate::http::Front::from(env.app.clone());
    let mut asked = Vec::new();
    for front in [&routes, &pages] {
        for _ in 0..3 {
            let request = visit("/", &[("accept-encoding", "gzip")]).map(|()| Body::empty());
            let before = crate::media::memtest::thread_calls();
            let reply = front.answer(([127, 0, 0, 1], 1).into(), request).await;
            asked.push(crate::media::memtest::thread_calls() - before);
            assert_eq!(reply.status(), 200);
        }
    }
    println!("{asked:?}");
    let (routed, quick) = (asked[2], asked[5]);
    assert!(quick <= 12 && quick * 5 < routed, "{asked:?}");
}
