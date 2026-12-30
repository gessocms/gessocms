//! The published site as a visitor gets it, through the whole router.

use super::fonts;
use super::info;
use super::safe_rel;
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
use tower::ServiceExt;

struct Env {
    app: Router,
    state: AppState,
    site: String,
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
    async fn send(&self, req: Request<Body>) -> Reply {
        let res = self.app.clone().oneshot(req).await.unwrap();
        let (parts, body) = res.into_parts();
        Reply {
            status: parts.status,
            headers: parts.headers,
            body: to_bytes(body, 1 << 26).await.unwrap().to_vec(),
        }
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
