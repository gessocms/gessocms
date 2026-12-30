//! End-to-end Axum + SQLite latency/throughput for public and editor paths.
//!
//!     cargo bench -p gesso-server --bench http -- --mode ci --json-out /tmp/http.json

mod stats;

use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use axum::Router;
use gesso_core::content::{
    new_id, Collection, Field, FieldType, Item, ItemStatus, Node, Page, Site,
};
use gesso_db::{collections, items, pages, published, sessions, sites};
use gesso_server::api_rest::PublicApiConfig;
use gesso_server::app;
use gesso_server::config::{Config, Secret};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use stats::{
    failed, json_out_path, markdown_table, measurement_json, ns_to_ms, sample_async, write_json,
    Measurement, Mode,
};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tower::ServiceExt;

const HOST: &str = "localhost:4848";
const ORIGIN: &str = "http://localhost:4848";

/// CI speed-gate p99 ceilings. Generous vs local numbers so shared runners pass.
const P99_PUBLIC_GET_NS: u64 = 25_000_000;
const P99_GRAPHQL_NS: u64 = 40_000_000;
const P99_EDITOR_GET_NS: u64 = 25_000_000;
const P99_DRAFT_SAVE_NS: u64 = 80_000_000;
const P99_PUBLISH_NS: u64 = 80_000_000;
const P99_UPLOAD_NS: u64 = 800_000_000;
const P99_COLD_START_NS: u64 = 3_000_000_000;
const RSS_BUDGET_BYTES: u64 = 192 * 1024 * 1024;

struct Reply {
    status: StatusCode,
    headers: axum::http::HeaderMap,
    body: Vec<u8>,
}

struct Env {
    // Dropped last so SQLite and media files outlive the pool/router.
    _db: tempfile::NamedTempFile,
    _data: tempfile::TempDir,
    app: Router,
    cookie: String,
    csrf: String,
    page_id: String,
    heading_id: String,
    save_n: AtomicU64,
    upload_n: AtomicU64,
}

impl Env {
    async fn call(&self, req: Request<Body>) -> Reply {
        let res = self.app.clone().oneshot(req).await.expect("router");
        let status = res.status();
        let headers = res.headers().clone();
        let body = axum::body::to_bytes(res.into_body(), 16 << 20)
            .await
            .expect("body")
            .to_vec();
        Reply {
            status,
            headers,
            body,
        }
    }

    fn authed(&self, method: Method, uri: &str) -> axum::http::request::Builder {
        Request::builder()
            .method(method)
            .uri(uri)
            .header(header::HOST, HOST)
            .header(header::ORIGIN, ORIGIN)
            .header(header::COOKIE, &self.cookie)
            .header("x-csrf-token", &self.csrf)
    }

    async fn get(&self, uri: &str) -> Reply {
        self.call(
            Request::get(uri)
                .header(header::HOST, HOST)
                .body(Body::empty())
                .unwrap(),
        )
        .await
    }

    async fn get_authed(&self, uri: &str) -> Reply {
        self.call(self.authed(Method::GET, uri).body(Body::empty()).unwrap())
            .await
    }

    async fn get_if_none_match(&self, uri: &str, etag: &str) -> Reply {
        self.call(
            Request::get(uri)
                .header(header::HOST, HOST)
                .header(header::IF_NONE_MATCH, etag)
                .body(Body::empty())
                .unwrap(),
        )
        .await
    }

    async fn post_json(&self, uri: &str, body: Value) -> Reply {
        self.call(
            self.authed(Method::POST, uri)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
    }

    async fn post_graphql(&self, query: &str) -> Reply {
        let body = json!({ "query": query }).to_string();
        self.call(
            Request::post("/graphql")
                .header(header::HOST, HOST)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body))
                .unwrap(),
        )
        .await
    }

    async fn upload_png(&self) -> Reply {
        let n = self.upload_n.fetch_add(1, Ordering::Relaxed);
        let png = png_64(n);
        let (ct, body) = png_multipart(&format!("bench-{n}.png"), &png);
        self.call(
            self.authed(Method::POST, "/api/editor/media")
                .header(header::CONTENT_TYPE, ct)
                .body(Body::from(body))
                .unwrap(),
        )
        .await
    }
}

fn expect_status(reply: &Reply, want: StatusCode, what: &str) {
    if reply.status != want {
        let text = String::from_utf8_lossy(&reply.body);
        panic!("{what}: expected {want}, got {} ({text})", reply.status);
    }
}

fn expect_graphql_page(reply: &Reply, title: &str) {
    expect_status(reply, StatusCode::OK, "graphql");
    let body: Value = serde_json::from_slice(&reply.body).unwrap_or(Value::Null);
    let errors = body.get("errors");
    if errors.is_some_and(|e| !(e.is_null() || e.as_array().is_some_and(|a| a.is_empty()))) {
        panic!("graphql errors: {body}");
    }
    let got = body["data"]["page"]["title"].as_str();
    if got != Some(title) {
        panic!("graphql data.page.title: expected {title:?}, got {got:?} ({body})");
    }
}

fn png_64(n: u64) -> Vec<u8> {
    let img = image::RgbImage::from_fn(64, 64, |x, y| {
        if x == 0 && y == 0 {
            image::Rgb([(n >> 16) as u8, (n >> 8) as u8, n as u8])
        } else {
            image::Rgb([(x as u8).wrapping_mul(3), (y as u8).wrapping_mul(5), 80])
        }
    });
    let mut buf = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(img)
        .write_to(&mut buf, image::ImageFormat::Png)
        .expect("png");
    buf.into_inner()
}

fn png_multipart(filename: &str, data: &[u8]) -> (String, Vec<u8>) {
    let boundary = "----gesso-bench-boundary";
    let mut body = Vec::new();
    body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    body.extend_from_slice(
        format!(
            "Content-Disposition: form-data; name=\"file\"; filename=\"{filename}\"\r\n\
             Content-Type: image/png\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(data);
    body.extend_from_slice(b"\r\n");
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={boundary}"), body)
}

fn bench_config(data_dir: &std::path::Path, db_url: String) -> Config {
    Config {
        host: Default::default(),
        handed: Default::default(),
        demo: false,
        playground: false,
        playground_starter: "local-business".into(),
        playground_ai_key: None,
        addr: "127.0.0.1:0".parse().unwrap(),
        data_dir: data_dir.to_path_buf(),
        public_dir: None,
        site_url: None,
        log_level: "error".into(),
        log_format: gesso_server::config::LogFormat::Text,
        database_url: Some(db_url),
        rate_limit_burst: 100_000,
        rate_limit_refill_per_sec: 100_000,
        trusted_proxy: None,
        metrics_token: None,
        rp_id: "localhost".into(),
        origin: ORIGIN.into(),
        media_max_bytes: 10 * 1024 * 1024,
        media_max_document_bytes: 10 * 1024 * 1024,
        media_max_av_bytes: 10 * 1024 * 1024,
        media_max_pixels: 24_000_000,
        media_max_uploads: 8,
        media_memory_mib: Some(512),
        public_api: PublicApiConfig {
            public_rate_limit_burst: 100_000,
            public_rate_limit_refill_per_sec: 100_000,
            graphql_introspection: false,
            public_site: None,
            public_concurrency: Some(16),
            // What an answer costs, and not what giving it again does.
            public_cache_mib: 0,
        },
        site_limits: gesso_server::http::SiteLimits {
            site_rate_limit_burst: 100_000,
            site_rate_limit_refill_per_sec: 100_000,
        },
        addon_hosts: Default::default(),
        no_addon_programs: false,
        webfont_test_base_url: None,
        command: None,
        healthcheck: false,
        secret: Some(Secret::new("test-secret-value")),
        setup_token: None,
        ai_test_base_url: None,
        allow_local_ai: false,
        brand_local: false,
        allow_local_sso: false,
        webhook_test_allow_loopback: false,
        import_test_allow_loopback: false,
        connect_test_allow_loopback: false,
    }
}

async fn insert_owner(pool: &sqlx::SqlitePool) -> String {
    let id = new_id();
    sqlx::query("INSERT INTO users (id, name, role, created_at) VALUES (?, ?, 'owner', 1)")
        .bind(&id)
        .bind("bench-owner")
        .execute(pool)
        .await
        .expect("user");
    let mut raw = [0u8; 32];
    getrandom::fill(&mut raw).expect("random");
    let token = base64::Engine::encode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, raw);
    let hash: [u8; 32] = Sha256::digest(token.as_bytes()).into();
    let now = gesso_db::now_ms();
    sessions::create(pool, &hash, &id, now, now + 86_400_000)
        .await
        .expect("session");
    format!("__Host-gesso_session={token}")
}

fn tree(heading_id: &str) -> Node {
    Node {
        id: new_id(),
        kind: "section".into(),
        style: Map::new(),
        text: None,
        binding: None,
        children: vec![Node {
            id: heading_id.into(),
            kind: "heading".into(),
            style: Map::new(),
            text: Some("Hello".into()),
            binding: None,
            children: vec![],
        }],
    }
}

async fn seed(pool: &sqlx::SqlitePool) -> (String, String, String) {
    let site = sites::create(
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
    .expect("site");
    let heading_id = new_id();
    let home = pages::create(
        pool,
        Page {
            id: new_id(),
            site_id: site.id.clone(),
            slug: String::new(),
            title: "Home".into(),
            tree: tree(&heading_id),
            seo: Map::new(),
            updated_at: 0,
        },
    )
    .await
    .expect("home");
    published::publish_page(pool, &home.id)
        .await
        .expect("publish home");
    let about = pages::create(
        pool,
        Page {
            id: new_id(),
            site_id: site.id.clone(),
            slug: "about".into(),
            title: "About".into(),
            tree: tree(&new_id()),
            seo: Map::new(),
            updated_at: 0,
        },
    )
    .await
    .expect("about");
    published::publish_page(pool, &about.id)
        .await
        .expect("publish about");

    let collection = collections::create(
        pool,
        Collection {
            id: new_id(),
            site_id: site.id.clone(),
            name: "Posts".into(),
            slug: "posts".into(),
            ..Collection::default()
        },
    )
    .await
    .expect("collection");
    collections::create_field(
        pool,
        Field {
            id: new_id(),
            collection_id: collection.id.clone(),
            name: "Title".into(),
            key: "title".into(),
            field_type: FieldType::Text,
            required: true,
            position: 0,
            ..Field::default()
        },
    )
    .await
    .expect("field");
    let mut data = Map::new();
    data.insert("title".into(), json!("Alpha"));
    items::create(
        pool,
        Item {
            id: new_id(),
            collection_id: collection.id,
            slug: "alpha".into(),
            data,
            status: ItemStatus::Published,
            updated_at: 0,
            ..Item::default()
        },
    )
    .await
    .expect("item");

    (site.id, home.id, heading_id)
}

async fn csrf_from(app: &Router) -> (String, String) {
    let res = app
        .clone()
        .oneshot(Request::get("/editor/").body(Body::empty()).unwrap())
        .await
        .expect("editor");
    let header = res
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find(|v| v.starts_with("gesso_csrf="))
        .expect("csrf cookie");
    let pair = header.split(';').next().unwrap();
    let token = pair.strip_prefix("gesso_csrf=").unwrap().to_owned();
    (token, pair.to_owned())
}

async fn boot() -> (Env, u64, u64) {
    let data = tempfile::tempdir().expect("data dir");
    let db = tempfile::NamedTempFile::new().expect("db file");
    let db_url = format!("sqlite://{}", db.path().display());
    let t0 = Instant::now();
    let pool = gesso_db::connect(&db_url).await.expect("connect");
    let session = insert_owner(&pool).await;
    let (_site_id, page_id, heading_id) = seed(&pool).await;
    let cfg = bench_config(data.path(), db_url);
    cfg.ensure_data_dirs().expect("data dirs");
    let app = app(&cfg, pool);
    let init_ns = t0.elapsed().as_nanos() as u64;
    let (csrf, csrf_cookie) = csrf_from(&app).await;
    let env = Env {
        _db: db,
        _data: data,
        app,
        cookie: format!("{csrf_cookie}; {session}"),
        csrf,
        page_id,
        heading_id,
        save_n: AtomicU64::new(0),
        upload_n: AtomicU64::new(0),
    };
    let t1 = Instant::now();
    let health = env.get("/healthz").await;
    expect_status(&health, StatusCode::OK, "healthz");
    let first_ns = t1.elapsed().as_nanos() as u64;
    (env, init_ns, first_ns)
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = Mode::parse(&args);

    let (env, init_ns, first_ns) = boot().await;
    let env = Arc::new(env);
    let cold_ns = init_ns.saturating_add(first_ns);

    let page = env.get("/api/v1/pages/about").await;
    expect_status(&page, StatusCode::OK, "public page");
    let etag = page
        .headers
        .get(header::ETAG)
        .and_then(|v| v.to_str().ok())
        .expect("etag")
        .to_owned();

    let editor = env.get("/editor/").await;
    expect_status(&editor, StatusCode::OK, "editor shell");
    let editor_etag = editor
        .headers
        .get(header::ETAG)
        .and_then(|v| v.to_str().ok())
        .expect("editor etag")
        .to_owned();

    let mut rows = Vec::new();

    {
        let env = env.clone();
        rows.push(
            sample_async(
                "http_public_page_get",
                mode,
                Some(P99_PUBLIC_GET_NS),
                move || {
                    let env = env.clone();
                    async move {
                        let r = env.get("/api/v1/pages/about").await;
                        expect_status(&r, StatusCode::OK, "public page");
                    }
                },
            )
            .await,
        );
    }

    {
        let env = env.clone();
        let etag = etag.clone();
        rows.push(
            sample_async(
                "http_public_page_304",
                mode,
                Some(P99_PUBLIC_GET_NS),
                move || {
                    let env = env.clone();
                    let etag = etag.clone();
                    async move {
                        let r = env.get_if_none_match("/api/v1/pages/about", &etag).await;
                        expect_status(&r, StatusCode::NOT_MODIFIED, "public 304");
                    }
                },
            )
            .await,
        );
    }

    {
        let env = env.clone();
        rows.push(
            sample_async(
                "http_public_json_items",
                mode,
                Some(P99_PUBLIC_GET_NS),
                move || {
                    let env = env.clone();
                    async move {
                        let r = env.get("/api/v1/collections/posts/items").await;
                        expect_status(&r, StatusCode::OK, "public items");
                    }
                },
            )
            .await,
        );
    }

    {
        let env = env.clone();
        rows.push(
            sample_async("http_graphql_page", mode, Some(P99_GRAPHQL_NS), move || {
                let env = env.clone();
                async move {
                    let r = env
                        .post_graphql(r#"{ page(slug: "about") { title } }"#)
                        .await;
                    expect_graphql_page(&r, "About");
                }
            })
            .await,
        );
    }

    {
        let env = env.clone();
        rows.push(
            sample_async(
                "http_editor_shell",
                mode,
                Some(P99_EDITOR_GET_NS),
                move || {
                    let env = env.clone();
                    async move {
                        let r = env.get("/editor/").await;
                        expect_status(&r, StatusCode::OK, "editor shell");
                    }
                },
            )
            .await,
        );
    }

    {
        let env = env.clone();
        let editor_etag = editor_etag.clone();
        rows.push(
            sample_async(
                "http_editor_shell_304",
                mode,
                Some(P99_EDITOR_GET_NS),
                move || {
                    let env = env.clone();
                    let etag = editor_etag.clone();
                    async move {
                        let r = env.get_if_none_match("/editor/", &etag).await;
                        expect_status(&r, StatusCode::NOT_MODIFIED, "editor 304");
                    }
                },
            )
            .await,
        );
    }

    let page_uri = format!("/api/editor/pages/{}", env.page_id);
    {
        let env = env.clone();
        let page_uri = page_uri.clone();
        rows.push(
            sample_async(
                "http_editor_page_load",
                mode,
                Some(P99_EDITOR_GET_NS),
                move || {
                    let env = env.clone();
                    let page_uri = page_uri.clone();
                    async move {
                        let r = env.get_authed(&page_uri).await;
                        expect_status(&r, StatusCode::OK, "editor page");
                    }
                },
            )
            .await,
        );
    }

    let changes_uri = {
        let loaded = env.get_authed(&page_uri).await;
        expect_status(&loaded, StatusCode::OK, "editor page for site id");
        let body: Value = serde_json::from_slice(&loaded.body).unwrap_or(Value::Null);
        let site_id = body["siteId"].as_str().expect("siteId").to_owned();
        format!(
            "/api/editor/sites/{}/pages/{}/changes",
            site_id, env.page_id
        )
    };
    {
        let env = env.clone();
        let changes_uri = changes_uri.clone();
        let heading_id = env.heading_id.clone();
        rows.push(
            sample_async("http_draft_save", mode, Some(P99_DRAFT_SAVE_NS), move || {
                let env = env.clone();
                let uri = changes_uri.clone();
                let heading = heading_id.clone();
                async move {
                    let n = env.save_n.fetch_add(1, Ordering::Relaxed);
                    let body = json!({
                        "keep": true,
                        "patch": [{ "op": "set", "id": heading, "prop": "text", "value": format!("Hello {n}") }]
                    });
                    let r = env.post_json(&uri, body).await;
                    expect_status(&r, StatusCode::CREATED, "draft save");
                }
            })
            .await,
        );
    }

    {
        let env = env.clone();
        let publish_uri = format!("/api/editor/pages/{}/publish", env.page_id);
        rows.push(
            sample_async("http_publish", mode, Some(P99_PUBLISH_NS), move || {
                let env = env.clone();
                let uri = publish_uri.clone();
                async move {
                    let r = env.post_json(&uri, json!({})).await;
                    expect_status(&r, StatusCode::OK, "publish");
                }
            })
            .await,
        );
    }

    let upload_mode = if mode.name == "ci" {
        Mode {
            name: mode.name,
            warmup: 2,
            samples: 10,
        }
    } else {
        Mode {
            name: mode.name,
            warmup: 4,
            samples: 30,
        }
    };
    {
        let env = env.clone();
        rows.push(
            sample_async(
                "http_media_upload",
                upload_mode,
                Some(P99_UPLOAD_NS),
                move || {
                    let env = env.clone();
                    async move {
                        let r = env.upload_png().await;
                        expect_status(&r, StatusCode::CREATED, "media upload");
                    }
                },
            )
            .await,
        );
    }

    rows.push(Measurement {
        name: "http_cold_start",
        samples_ns: vec![cold_ns],
        budget_p99_ns: Some(P99_COLD_START_NS),
        notes: "connect + migrate + seed + router + first /healthz",
    });
    rows.push(Measurement {
        name: "http_app_init",
        samples_ns: vec![init_ns],
        budget_p99_ns: Some(P99_COLD_START_NS),
        notes: "sqlite connect, migrate, seed, app()",
    });
    rows.push(Measurement {
        name: "http_first_healthz",
        samples_ns: vec![first_ns],
        budget_p99_ns: Some(P99_PUBLIC_GET_NS),
        notes: "first GET /healthz after boot",
    });

    let rss = rss_bytes();
    if let Some(bytes) = rss {
        println!(
            "RSS after warmup: {} KiB (budget {} KiB)\n",
            bytes / 1024,
            RSS_BUDGET_BYTES / 1024
        );
    }

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut extras = serde_json::Map::new();
    extras.insert("cold_start_ns".into(), json!(cold_ns));
    extras.insert("app_init_ns".into(), json!(init_ns));
    extras.insert("first_healthz_ns".into(), json!(first_ns));
    extras.insert("cold_start_ms".into(), json!(ns_to_ms(cold_ns)));
    if let Some(bytes) = rss {
        extras.insert("rss_bytes".into(), json!(bytes));
        extras.insert("rss_budget_bytes".into(), json!(RSS_BUDGET_BYTES));
        extras.insert("rss_ok".into(), json!(bytes <= RSS_BUDGET_BYTES));
    }

    let report = json!({
        "suite": "gesso-server-http",
        "mode": mode.name,
        "generated_at_unix": now,
        "measurements": rows.iter().map(measurement_json).collect::<Vec<_>>(),
        "process": extras,
    });

    print!("{}", markdown_table("HTTP / Axum / SQLite", &rows));
    if let Some(path) = json_out_path(&args) {
        write_json(&path, &report).expect("write json");
        eprintln!("wrote {path}");
    } else {
        println!("{}", serde_json::to_string_pretty(&report).unwrap());
    }

    let mut bad = failed(&rows);
    if rss.is_some_and(|b| b > RSS_BUDGET_BYTES) {
        bad.push("rss");
    }
    if !bad.is_empty() {
        eprintln!("http suite exceeded budget: {}", bad.join(", "));
        std::process::exit(1);
    }
}

fn rss_bytes() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    for line in status.lines() {
        let Some(rest) = line.strip_prefix("VmRSS:") else {
            continue;
        };
        let kb: u64 = rest.split_whitespace().next()?.parse().ok()?;
        return Some(kb.saturating_mul(1024));
    }
    None
}
