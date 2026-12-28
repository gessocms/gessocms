//! REST integration tests through the full app router.

use super::fixture::{self, SECRET};
use crate::config::test_config;
use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use gesso_core::content::ItemStatus;
use serde_json::Value;
use sqlx::SqlitePool;
use tower::ServiceExt;

pub(crate) struct Reply {
    pub status: StatusCode,
    pub headers: axum::http::HeaderMap,
    pub body: Value,
    pub text: String,
}

pub(crate) async fn send(app: &axum::Router, req: Request<Body>) -> Reply {
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = axum::body::to_bytes(res.into_body(), 1 << 20)
        .await
        .unwrap();
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    Reply {
        status,
        headers,
        body,
        text,
    }
}

pub(crate) async fn get(app: &axum::Router, uri: &str) -> Reply {
    send(app, Request::get(uri).body(Body::empty()).unwrap()).await
}

async fn env() -> (axum::Router, SqlitePool, fixture::Fixture) {
    let pool = crate::http::test_pool().await;
    let f = fixture::seed(&pool).await;
    (crate::http::app(&test_config(), pool.clone()), pool, f)
}

fn slugs(r: &Reply) -> Vec<String> {
    r.body["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["slug"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn items_are_published_only() {
    let (app, _, _) = env().await;
    let r = get(&app, "/api/v1/collections/posts/items").await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(slugs(&r), ["alpha", "beta", "gamma"]);
    assert!(!r.text.contains(SECRET));
    let item = &r.body["data"][0];
    assert_eq!(item["data"]["title"], "Alpha");
    // Only public fields.
    let keys: Vec<_> = item.as_object().unwrap().keys().cloned().collect();
    let public = ["data", "id", "publishedAt", "slug", "updatedAt", "url"];
    assert_eq!(keys, public);
    assert_eq!(
        get(&app, "/api/v1/collections/posts/items/zz-draft")
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    let one = get(&app, "/api/v1/collections/posts/items/beta").await;
    assert_eq!(one.body["data"]["data"]["rank"], 2);
}

/// Content stored before rich text was cleaned on the way in.
pub(crate) async fn store_hostile_body(pool: &SqlitePool, slug: &str) {
    let html = "<p>a<script>alert(1)</script></p><img src=x onerror=alert(1)><a href=\"javascript:x\">b</a>";
    sqlx::query(
        "UPDATE items SET data_json = json_set(data_json, '$.body', ?1),
             published_data_json = json_set(published_data_json, '$.body', ?1) WHERE slug = ?2",
    )
    .bind(html)
    .bind(slug)
    .execute(pool)
    .await
    .unwrap();
}

#[tokio::test]
async fn rich_text_is_clean_whatever_was_stored() {
    let (app, pool, _) = env().await;
    store_hostile_body(&pool, "beta").await;
    let one = get(&app, "/api/v1/collections/posts/items/beta").await;
    assert_eq!(one.body["data"]["data"]["body"], "<p>a</p><a>b</a>");
    let list = get(&app, "/api/v1/collections/posts/items").await;
    assert_eq!(list.body["data"][1]["data"]["body"], "<p>a</p><a>b</a>");
    assert_eq!(list.body["data"][0]["data"]["body"], "<p>Alpha</p>");
}

#[tokio::test]
async fn rich_text_blocks_of_a_page_are_clean() {
    use serde_json::json;
    let (app, pool, fx) = env().await;
    let html = "<p onclick=\"x()\">a<script>x()</script><b>b</b></p>";
    let tree = json!({ "id": "root", "kind": "section", "children": [
        { "id": "a", "kind": "rich-text", "text": html },
        { "id": "b", "kind": "container", "children": [
            { "id": "c", "kind": "text", "props": { "rich": true, "text": html } },
            // Plain text is shown as it was written, so it stays.
            { "id": "d", "kind": "text", "text": html },
        ] },
    ] });
    let id = fixture::page(&pool, &fx.site_id, "story", "Story", tree).await;
    gesso_db::published::publish_page(&pool, &id).await.unwrap();

    let rest = get(&app, "/api/v1/pages/story").await;
    let tree = &rest.body["data"]["tree"]["children"];
    let clean = "<p>a<b>b</b></p>";
    assert_eq!(tree[0]["text"], clean, "{}", rest.text);
    assert_eq!(tree[1]["children"][0]["props"]["text"], clean);
    assert_eq!(tree[1]["children"][1]["text"], html);
}

#[tokio::test]
async fn filters_and_cursors_never_reach_drafts() {
    let (app, _, _) = env().await;
    // The draft has rank 2 and a title containing SECRET.
    for q in [
        "filter[rank]=2",
        "filter[title][contains]=secret",
        "filter[rank][gte]=0&sort=-slug",
        "sort=-updatedAt",
    ] {
        let r = get(&app, &format!("/api/v1/collections/posts/items?{q}")).await;
        assert_eq!(r.status, StatusCode::OK, "{q}");
        assert!(!r.text.contains(SECRET), "{q}");
    }
    let r = get(&app, "/api/v1/collections/posts/items?filter[rank]=2").await;
    assert_eq!(slugs(&r), ["beta"]);

    // Walk every page with limit=1: three items, then the end.
    let mut seen = Vec::new();
    let mut uri = "/api/v1/collections/posts/items?limit=1".to_owned();
    loop {
        let r = get(&app, &uri).await;
        assert_eq!(r.status, StatusCode::OK);
        seen.extend(slugs(&r));
        match r.body["page"]["nextCursor"].as_str() {
            Some(c) => uri = format!("/api/v1/collections/posts/items?limit=1&cursor={c}"),
            None => break,
        }
    }
    assert_eq!(seen, ["alpha", "beta", "gamma"]);

    // A forged cursor pointing just before the draft still shows nothing secret.
    let forged = base64::Engine::encode(
        &base64::engine::general_purpose::URL_SAFE_NO_PAD,
        r#"["slug",null,"zz"]"#,
    );
    let r = get(
        &app,
        &format!("/api/v1/collections/posts/items?cursor={forged}"),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(slugs(&r).is_empty());
}

#[tokio::test]
async fn bad_parameters_are_400_json() {
    let (app, _, _) = env().await;
    for q in [
        "limit=101",
        "limit=0",
        "limit=-1",
        "limit=abc",
        "filter[status]=draft",
        "filter[title][like]=x",
        "filter[rank]=1;DROP",
        "filter[title)]=x",
        "status=draft",
        "sort=status",
        "cursor=not-a-cursor",
        "limit=1&limit=2",
    ] {
        let r = get(&app, &format!("/api/v1/collections/posts/items?{q}")).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{q}");
        assert_eq!(r.body["error"], "bad_request", "{q}");
    }
    let long = format!(
        "/api/v1/collections/posts/items?filter[title]={}",
        "a".repeat(3000)
    );
    assert_eq!(get(&app, &long).await.status, StatusCode::BAD_REQUEST);
    for p in [
        "/api/v1/collections/nope/items",
        "/api/v1/collections/..%2fx/items",
        "/api/v1/pages/unreleased",
        "/api/v1/pages/NOPE",
        "/api/v1/whatever",
    ] {
        assert_eq!(get(&app, p).await.status, StatusCode::NOT_FOUND, "{p}");
    }
}

#[tokio::test]
async fn pages_serve_the_published_snapshot() {
    let (app, _, _) = env().await;
    let r = get(&app, "/api/v1/pages/about").await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["data"]["title"], "About");
    assert!(!r.text.contains(SECRET));
    let home = get(&app, "/api/v1/pages/index").await;
    assert_eq!(home.body["data"]["slug"], "");
    let list = get(&app, "/api/v1/pages?limit=1").await;
    assert_eq!(slugs(&list), [""]);
    let next = list.body["page"]["nextCursor"].as_str().unwrap();
    let rest = get(&app, &format!("/api/v1/pages?limit=1&cursor={next}")).await;
    assert_eq!(slugs(&rest), ["about"]);
    assert!(rest.body["page"]["nextCursor"].is_null());
    assert!(!rest.text.contains(SECRET));
}

fn find_kind<'a>(node: &'a Value, kind: &str) -> Option<&'a Value> {
    if node["kind"] == kind {
        return Some(node);
    }
    for c in node["children"].as_array()? {
        if let Some(found) = find_kind(c, kind) {
            return Some(found);
        }
    }
    None
}

#[tokio::test]
async fn public_api_keeps_image_link_button_heading_props() {
    use gesso_db::published;
    use serde_json::json;

    let pool = crate::http::test_pool().await;
    let site = fixture::site(&pool, "acme.test").await;
    let tree = json!({
        "id": "root", "kind": "section", "children": [
            { "id": "pic", "kind": "image", "text": "/media/logo.png" },
            { "id": "lnk", "kind": "link", "text": "About link" },
            { "id": "btn", "kind": "button", "text": "Go" },
            { "id": "h", "kind": "heading", "text": "Deep" }
        ]
    });
    let seo = json!({
        "import": { "nodes": {
            "pic": { "src": "/media/logo.png", "alt": "AI logo" },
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
    let app = crate::http::app(&test_config(), pool);

    let r = get(&app, "/api/v1/pages/ai-media").await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    let tree = &r.body["data"]["tree"];
    assert_eq!(
        find_kind(tree, "image").unwrap()["props"]["src"],
        "/media/logo.png"
    );
    assert_eq!(find_kind(tree, "image").unwrap()["props"]["alt"], "AI logo");
    assert_eq!(find_kind(tree, "link").unwrap()["props"]["href"], "/about/");
    assert_eq!(
        find_kind(tree, "button").unwrap()["props"]["href"],
        "/about/"
    );
    assert_eq!(find_kind(tree, "heading").unwrap()["props"]["level"], 2);
    assert_eq!(find_kind(tree, "heading").unwrap()["text"], "Deep");

    let gql = send(
        &app,
        Request::post("/graphql")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::HOST, "localhost:4848")
            .body(Body::from(
                json!({ "query": r#"{ page(slug: "ai-media") { tree seo } }"# }).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(gql.status, StatusCode::OK, "{}", gql.text);
    let gql_tree = &gql.body["data"]["page"]["tree"];
    assert_eq!(
        find_kind(gql_tree, "image").unwrap()["props"]["alt"],
        "AI logo"
    );
    assert_eq!(
        find_kind(gql_tree, "link").unwrap()["props"]["href"],
        "/about/"
    );
    assert_eq!(
        find_kind(gql_tree, "button").unwrap()["props"]["href"],
        "/about/"
    );
    assert_eq!(find_kind(gql_tree, "heading").unwrap()["props"]["level"], 2);
}

#[tokio::test]
async fn public_api_filters_unsafe_stored_extras() {
    use gesso_db::published;
    use serde_json::json;

    let pool = crate::http::test_pool().await;
    let site = fixture::site(&pool, "acme.test").await;
    let tree = json!({
        "id": "root", "kind": "section", "children": [
            { "id": "lnk", "kind": "link", "text": "Go" },
            { "id": "slash", "kind": "link", "text": "Slash" },
            { "id": "box", "kind": "container" },
            { "id": "ok", "kind": "container" },
            { "id": "h", "kind": "heading", "text": "Deep" }
        ]
    });
    let seo = json!({
        "import": { "nodes": {
            "lnk": {
                "href": "javascript:alert(1)",
                "onclick": "alert(1)",
                "style": "x",
                "srcdoc": "<script>"
            },
            "slash": { "href": "/\\evil.example/" },
            "box": { "gap": {"a": 1}, "padding": "url(javascript:1)" },
            "ok": { "gap": 8, "padding": 16 },
            "h": { "level": 99 }
        }},
        "title": "Media"
    });
    let id = fixture::page(&pool, &site, "ai-media", "AI Media", tree).await;
    sqlx::query("UPDATE pages SET seo_json = ? WHERE id = ?")
        .bind(seo.to_string())
        .bind(&id)
        .execute(&pool)
        .await
        .unwrap();
    published::publish_page(&pool, &id).await.unwrap();
    let app = crate::http::app(&test_config(), pool);

    let r = get(&app, "/api/v1/pages/ai-media").await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    // Nor does it stand beside the tree as it was stored.
    assert_eq!(r.body["data"]["seo"], json!({ "title": "Media" }));
    let rest_tree = &r.body["data"]["tree"];
    let lnk = find_kind(rest_tree, "link").unwrap();
    assert!(lnk["props"].get("href").is_none(), "{lnk}");
    assert!(lnk["props"].get("onclick").is_none(), "{lnk}");
    assert!(lnk["props"].get("style").is_none(), "{lnk}");
    assert!(lnk["props"].get("srcdoc").is_none(), "{lnk}");
    let slash = rest_tree["children"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == "slash")
        .unwrap();
    assert!(slash["props"].get("href").is_none(), "{slash}");
    let boxn = rest_tree["children"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == "box")
        .unwrap();
    assert!(boxn["props"].get("gap").is_none(), "{boxn}");
    assert!(boxn["props"].get("padding").is_none(), "{boxn}");
    let ok = rest_tree["children"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == "ok")
        .unwrap();
    assert_eq!(ok["props"]["gap"], 8);
    assert_eq!(ok["props"]["padding"], 16);
    assert_eq!(
        find_kind(rest_tree, "heading").unwrap()["props"]["level"],
        6
    );

    let gql = send(
        &app,
        Request::post("/graphql")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::HOST, "localhost:4848")
            .body(Body::from(
                json!({ "query": r#"{ page(slug: "ai-media") { tree seo } }"# }).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(gql.status, StatusCode::OK, "{}", gql.text);
    let gql_tree = &gql.body["data"]["page"]["tree"];
    assert_eq!(gql.body["data"]["page"]["seo"], json!({ "title": "Media" }));
    let gql_lnk = find_kind(gql_tree, "link").unwrap();
    assert!(gql_lnk["props"].get("href").is_none(), "{gql_lnk}");
    assert!(gql_lnk["props"].get("onclick").is_none(), "{gql_lnk}");
    assert!(gql_lnk["props"].get("style").is_none(), "{gql_lnk}");
    assert!(gql_lnk["props"].get("srcdoc").is_none(), "{gql_lnk}");
    assert!(!gql.text.contains("javascript:"));
    let gql_slash = gql_tree["children"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == "slash")
        .unwrap();
    assert!(gql_slash["props"].get("href").is_none(), "{gql_slash}");
    assert!(!gql.text.contains("evil.example"));
    let gql_box = gql_tree["children"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == "box")
        .unwrap();
    assert!(gql_box["props"].get("gap").is_none(), "{gql_box}");
    assert!(gql_box["props"].get("padding").is_none(), "{gql_box}");
    let gql_ok = gql_tree["children"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == "ok")
        .unwrap();
    assert_eq!(gql_ok["props"]["gap"], 8);
    assert_eq!(gql_ok["props"]["padding"], 16);
    assert_eq!(find_kind(gql_tree, "heading").unwrap()["props"]["level"], 6);
}

#[tokio::test]
async fn read_only_with_cors_and_cache_headers() {
    let (app, _, _) = env().await;
    for m in [Method::POST, Method::PUT, Method::PATCH, Method::DELETE] {
        let r = send(
            &app,
            Request::builder()
                .method(m.clone())
                .uri("/api/v1/collections/posts/items")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        // CSRF answers first for cross-site writes; either way nothing is written.
        assert!(
            r.status == StatusCode::METHOD_NOT_ALLOWED || r.status == StatusCode::FORBIDDEN,
            "{m}: {}",
            r.status
        );
    }
    let pre = send(
        &app,
        Request::builder()
            .method(Method::OPTIONS)
            .uri("/api/v1/pages")
            .header(header::ORIGIN, "https://example.org")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(pre.status, StatusCode::NO_CONTENT);
    assert_eq!(pre.headers["access-control-allow-origin"], "*");
    assert_eq!(
        pre.headers["access-control-allow-methods"],
        "GET, HEAD, OPTIONS"
    );
    assert!(pre
        .headers
        .get("access-control-allow-credentials")
        .is_none());

    let r = get(&app, "/api/v1/pages/about").await;
    assert_eq!(r.headers["access-control-allow-origin"], "*");
    assert_eq!(r.headers[header::CACHE_CONTROL], "public, max-age=60");
    assert_eq!(r.headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    assert!(r.headers.get(header::SET_COOKIE).is_none());
    let etag = r.headers[header::ETAG].to_str().unwrap().to_owned();
    let again = send(
        &app,
        Request::get("/api/v1/pages/about")
            .header(header::IF_NONE_MATCH, &etag)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(again.status, StatusCode::NOT_MODIFIED);
    assert!(again.text.is_empty());
    // Errors are not cached.
    let miss = get(&app, "/api/v1/pages/nope").await;
    assert_eq!(miss.headers[header::CACHE_CONTROL], "no-store");
}

/// Whatever the setting says, three connections are left for everybody else.
#[tokio::test]
async fn the_editor_keeps_three_connections() {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = test_config();
    (cfg.data_dir, cfg.database_url) = (dir.path().into(), None);
    for places in [
        None,
        Some(0),
        Some(5),
        Some(16),
        Some(17),
        Some(64),
        Some(9999),
    ] {
        cfg.public_api.public_concurrency = places;
        let pool = crate::startup::open_database(&cfg).await.unwrap();
        let state = crate::http::AppState::new(&cfg, pool.clone());
        let connections = pool.options().get_max_connections() as usize;
        assert_eq!(connections - state.public.places.free(), 3, "{places:?}");
        pool.close().await;
    }
}

#[tokio::test]
async fn public_reads_cannot_take_every_db_connection() {
    let pool = crate::http::test_pool().await;
    fixture::seed(&pool).await;
    let mut cfg = test_config();
    cfg.public_api.public_concurrency = Some(1);
    let mut state = crate::http::AppState::new(&cfg, pool);
    state.public.place_wait = std::time::Duration::from_millis(50);
    let app = crate::http::app_for_test(state.clone());

    // Every public slot is busy (a slow query, say).
    let somebody = std::net::Ipv4Addr::new(203, 0, 113, 9).into();
    let wait = std::time::Duration::ZERO;
    let held = state.public.places.turn(somebody, wait).await.unwrap();
    let r = get(&app, "/api/v1/pages").await;
    assert_eq!(r.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(r.body["error"], "busy");
    assert_eq!(r.headers[header::RETRY_AFTER], "1");
    assert_eq!(r.headers["access-control-allow-origin"], "*");
    let g = send(
        &app,
        Request::post("/graphql")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"query":"{ pages { items { slug } } }"}"#))
            .unwrap(),
    )
    .await;
    assert_eq!(g.status, StatusCode::SERVICE_UNAVAILABLE);
    // The editor side is not queued behind public traffic.
    assert_eq!(get(&app, "/healthz").await.status, StatusCode::OK);
    assert_eq!(get(&app, "/editor/").await.status, StatusCode::OK);

    drop(held);
    assert_eq!(get(&app, "/api/v1/pages").await.status, StatusCode::OK);
    // Slots are returned after each request.
    for _ in 0..5 {
        assert_eq!(get(&app, "/api/v1/pages").await.status, StatusCode::OK);
    }
    assert_eq!(state.public.places.free(), 1);
}

/// Whoever asks for a plain list does not wait for questions that look at every
/// item, and one place is never theirs.
#[tokio::test]
async fn questions_about_every_item_leave_a_place_for_the_others() {
    let pool = crate::http::test_pool().await;
    fixture::seed(&pool).await;
    let mut state = crate::http::AppState::new(&test_config(), pool);
    state.public.place_wait = std::time::Duration::from_millis(50);
    let app = crate::http::app_for_test(state.clone());
    let somebody = std::net::Ipv4Addr::new(203, 0, 113, 9).into();
    let wait = std::time::Duration::ZERO;
    let held = state.public.places.turn(somebody, wait).await.unwrap();
    held.long().await.unwrap();

    let posts = "/api/v1/collections/posts/items";
    let long = [
        format!("{posts}?filter[title][contains]=a"),
        format!("{posts}?sort=title"),
        "/graphql?query=%7Bposts(filter:%7Btitle:%7Bcontains:%22a%22%7D%7D)%7Bitems%7Bslug%7D%7D%7D"
            .to_owned(),
    ];
    for path in &long {
        let refused = get(&app, path).await;
        assert_eq!(refused.status, StatusCode::SERVICE_UNAVAILABLE, "{path}");
        assert_eq!(refused.headers[header::RETRY_AFTER], "1");
        let list = get(&app, &format!("{posts}?sort=-publishedAt")).await;
        assert_eq!(list.status, StatusCode::OK, "{}", list.text);
    }
    drop(held);
    for path in &long {
        let found = get(&app, path).await;
        assert_eq!(found.status, StatusCode::OK, "{}", found.text);
    }
    assert_eq!(state.public.places.free(), 2);
}

#[tokio::test]
async fn slots_are_returned_under_concurrent_load() {
    let pool = crate::http::test_pool().await;
    fixture::seed(&pool).await;
    let mut cfg = test_config();
    cfg.public_api.public_concurrency = Some(2);
    cfg.public_api.public_rate_limit_burst = 1000;
    let state = crate::http::AppState::new(&cfg, pool);
    let app = crate::http::app_for_test(state.clone());
    let calls = (0..24).map(|i| {
        let app = app.clone();
        async move {
            let uri = if i % 2 == 0 {
                "/api/v1/collections/posts/items?filter[title][contains]=a".to_owned()
            } else {
                "/graphql?query=%7Bposts%7Bitems%7Bslug%7D%7D%7D".to_owned()
            };
            get(&app, &uri).await.status
        }
    });
    let statuses = futures_join_all(calls).await;
    for s in statuses {
        assert!(
            s == StatusCode::OK || s == StatusCode::SERVICE_UNAVAILABLE,
            "{s}"
        );
    }
    assert_eq!(state.public.places.free(), 2);
}

/// Run futures on separate tasks (truly concurrent) and collect results.
async fn futures_join_all<F>(fs: impl IntoIterator<Item = F>) -> Vec<F::Output>
where
    F: std::future::Future + Send + 'static,
    F::Output: Send + 'static,
{
    let handles: Vec<_> = fs.into_iter().map(tokio::spawn).collect();
    let mut out = Vec::new();
    for h in handles {
        out.push(h.await.unwrap());
    }
    out
}

#[tokio::test]
async fn public_api_has_its_own_rate_limit() {
    let pool = crate::http::test_pool().await;
    fixture::seed(&pool).await;
    let mut cfg = test_config();
    cfg.public_api.public_rate_limit_burst = 2;
    cfg.public_api.public_rate_limit_refill_per_sec = 0;
    cfg.rate_limit_burst = 1;
    cfg.rate_limit_refill_per_sec = 0;
    let app = crate::http::app(&cfg, pool);
    assert_eq!(get(&app, "/api/v1/pages").await.status, StatusCode::OK);
    assert_eq!(get(&app, "/api/v1/pages").await.status, StatusCode::OK);
    let r = get(&app, "/api/v1/pages").await;
    assert_eq!(r.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(r.headers[header::RETRY_AFTER], "1");
    assert_eq!(r.headers["access-control-allow-origin"], "*");
    // Unknown public paths and GraphQL share the public bucket.
    assert_eq!(
        get(&app, "/api/v1/nope").await.status,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(
        get(&app, "/graphql?query={pages{items{slug}}}")
            .await
            .status,
        StatusCode::TOO_MANY_REQUESTS
    );
    // The editor bucket was not spent by public calls.
    assert_eq!(get(&app, "/editor/").await.status, StatusCode::OK);
}

#[tokio::test]
async fn sites_are_isolated() {
    let pool = crate::http::test_pool().await;
    fixture::seed(&pool).await;
    let other = fixture::site(&pool, "other.test").await;
    let posts = fixture::collection(&pool, &other, "posts").await;
    fixture::item(
        &pool,
        &posts,
        "only-other",
        "Other",
        1,
        ItemStatus::Published,
    )
    .await;
    let app = crate::http::app(&test_config(), pool);
    let with_host = |host: &str| {
        Request::get("/api/v1/collections/posts/items")
            .header(header::HOST, host)
            .body(Body::empty())
            .unwrap()
    };
    let a = send(&app, with_host("acme.test")).await;
    assert_eq!(slugs(&a), ["alpha", "beta", "gamma"]);
    let b = send(&app, with_host("other.test:443")).await;
    assert_eq!(slugs(&b), ["only-other"]);
    // Two sites and an unknown host: nothing.
    let c = send(&app, with_host("evil.test")).await;
    assert_eq!(c.status, StatusCode::NOT_FOUND);
    // Pages of one site are not visible from the other.
    let r = send(
        &app,
        Request::get("/api/v1/pages/about")
            .header(header::HOST, "other.test")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn schema_endpoint_lists_fields_not_content() {
    let (app, _, _) = env().await;
    let r = get(&app, "/api/v1/collections").await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["data"][0]["slug"], "posts");
    assert_eq!(r.body["data"][0]["fields"][1]["key"], "rank");
    assert!(!r.text.contains(SECRET) && !r.text.contains("count"));
}

#[tokio::test]
async fn old_published_slug_redirects_to_the_new_one() {
    let (app, pool, f) = env().await;
    sqlx::query("UPDATE pages SET slug = 'team' WHERE id = ?")
        .bind(&f.about_id)
        .execute(&pool)
        .await
        .unwrap();
    gesso_db::published::publish_page(&pool, &f.about_id)
        .await
        .unwrap();
    let r = get(&app, "/api/v1/pages/about").await;
    assert_eq!(r.status, StatusCode::MOVED_PERMANENTLY);
    assert_eq!(
        r.headers
            .get(header::LOCATION)
            .and_then(|v| v.to_str().ok()),
        Some("/api/v1/pages/team")
    );
    let live = get(&app, "/api/v1/pages/team").await;
    assert_eq!(live.status, StatusCode::OK);
    assert_eq!(live.body["data"]["slug"], "team");
}

/// Measurement: JSON body for a large published page (public GET hot path).
#[test]
#[ignore = "measurement: run with --release --ignored --nocapture"]
fn page_json_timing() {
    use gesso_db::published::PublishedPage;
    use serde_json::json;
    let text = "lorem ipsum dolor sit amet ".repeat(4);
    let children: Vec<Value> = (0..4000)
        .map(|i| {
            json!({
                "id": format!("n{i}"),
                "kind": "text",
                "props": { "content": text },
                "style": { "padding": "8px", "color": "#111111" },
                "children": [],
            })
        })
        .collect();
    let page = PublishedPage {
        id: "p".into(),
        site_id: "s".into(),
        slug: "home".into(),
        title: "Home".into(),
        tree: json!({ "id": "root", "kind": "root", "children": children }),
        seo: serde_json::Map::new(),
        published_at: 1,
    };
    let pages: Vec<PublishedPage> = (0..200).map(|_| page.clone()).collect();
    let start = std::time::Instant::now();
    for p in pages {
        let mut body = serde_json::Map::new();
        body.insert("data".into(), super::page_json(p, ""));
        let _ = super::cached_json(&Value::Object(body));
    }
    println!("page_json + cached_json x200: {:?}", start.elapsed());
}

async fn blog() -> axum::Router {
    let (_, pool, f) = env().await;
    fixture::seed_blog(&pool, &f.site_id).await;
    let mut cfg = test_config();
    cfg.site_url = Some("https://acme.example".into());
    crate::http::app(&cfg, pool)
}

const ARTICLES: &str = "/api/v1/collections/articles/items";

#[tokio::test]
async fn items_say_where_they_are_and_how_many_there_are() {
    let app = blog().await;
    let r = get(&app, &format!("{ARTICLES}?limit=2")).await;
    assert_eq!(slugs(&r), ["apples", "bread"]);
    assert_eq!(r.body["page"]["total"], 3);
    let bread = &r.body["data"][1];
    assert_eq!(bread["url"], "https://acme.example/blog/bread/");
    assert!(bread["publishedAt"].is_i64() && bread["updatedAt"].is_i64());
    assert!(bread["data"]["author"].is_string(), "ids unless asked");
    let tag = get(&app, "/api/v1/collections/tags/items/food").await;
    assert_eq!(tag.body["data"]["url"], Value::Null, "no page of its own");
    let pages = get(&app, "/api/v1/pages").await;
    assert_eq!(pages.body["page"]["total"], 2);
    assert_eq!(pages.body["data"][0]["url"], "https://acme.example/");
    let page = get(&app, "/api/v1/pages/about").await;
    assert_eq!(page.body["data"]["url"], "https://acme.example/about/");
}

/// One request asks for little, and what is not public is not there.
#[tokio::test]
async fn groups_and_related_fields_have_limits() {
    let app = blog().await;
    let three = "filter[author.name]=a&filter[tags.name]=b&anyOf[1][author.name]=c";
    let fits = get(&app, &format!("{ARTICLES}?{three}")).await;
    assert_eq!(fits.status, StatusCode::OK, "{}", fits.text);
    let nine: String = (1..=9).map(|n| format!("&anyOf[{n}][title]=a")).collect();
    let unknown = get(&app, &format!("{ARTICLES}?filter[nope.name]=a")).await;
    for (query, why) in [
        (format!("{three}&anyOf[2][author.name]=d"), "too many"),
        (nine[1..].to_owned(), "too many"),
        ("filter[editor.name]=Sam".into(), "unknown filter field"),
        ("filter[title.name]=a".into(), "unknown filter field"),
        ("filter[author.nope]=a".into(), "unknown filter field"),
        ("filter[author.photo.id]=a".into(), "unknown filter field"),
        ("anyOf[title]=a".into(), "anyOf must look like"),
        ("anyOf[1]=a".into(), "filter must look like"),
        ("anyOf[300][title]=a".into(), "anyOf must look like"),
    ] {
        let r = get(&app, &format!("{ARTICLES}?{query}")).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{query}: {}", r.text);
        assert!(r.text.contains(why), "{query}: {}", r.text);
        if query.contains("editor") {
            assert_eq!(r.text, unknown.text, "nobody learns that it is there");
        }
    }
}

#[tokio::test]
async fn items_sort_and_filter_by_every_kind_of_field() {
    let app = blog().await;
    for (query, wanted, total) in [
        ("sort=title", "apples bread cheese", 3),
        ("sort=-title", "cheese bread apples", 3),
        ("sort=on", "apples bread cheese", 3),
        ("sort=-on", "bread apples cheese", 3),
        ("sort=publishedAt", "", 3),
        ("filter[author]=ada", "bread cheese", 2),
        ("filter[author]=bob", "", 0),
        ("filter[author]=nobody", "", 0),
        ("filter[editor]=sam", "", 0),
        ("filter[tags]=city", "bread", 1),
        ("filter[tags][ne]=city", "apples cheese", 2),
        ("filter[tags][empty]=true", "cheese", 1),
        ("filter[cover][not_empty]=true", "bread", 1),
        ("filter[on][gte]=2026-02-02", "bread", 1),
        ("filter[publishedAt][gte]=2020-01-01&limit=1", "apples", 3),
        ("filter[updatedAt][lt]=2020-01-01", "", 0),
        ("filter[author.name]=Ada", "bread cheese", 2),
        ("filter[author.name][ne]=Ada", "", 0),
        ("filter[author.photo][not_empty]=true", "bread cheese", 2),
        ("filter[tags.name][contains]=o", "apples bread", 2),
        // The author of apples and a tag of bread are drafts.
        ("filter[author.name][contains]=SECRET", "", 0),
        ("filter[tags.name][contains]=SECRET", "", 0),
        (
            "filter[author.publishedAt][gte]=2020-01-01",
            "bread cheese",
            2,
        ),
        (
            "anyOf[1][title]=Bread&anyOf[2][title]=apples",
            "apples bread",
            2,
        ),
        (
            "anyOf[1][title]=Bread&anyOf[1][tags]=food&anyOf[7][tags][empty]=true",
            "bread cheese",
            2,
        ),
        (
            "filter[author]=ada&anyOf[1][tags.name]=City&anyOf[2][title]=apples",
            "bread",
            1,
        ),
    ] {
        let r = get(&app, &format!("{ARTICLES}?{query}")).await;
        assert_eq!(r.status, StatusCode::OK, "{query}: {}", r.text);
        if !query.starts_with("sort=p") {
            assert_eq!(slugs(&r).join(" "), wanted, "{query}");
        }
        assert_eq!(r.body["page"]["total"], total, "{query}");
    }
    // Every page of every order together is the whole list.
    for sort in ["title", "-on", "publishedAt", "-publishedAt", "position"] {
        let (mut seen, mut cursor) = (Vec::new(), String::new());
        for _ in 0..3 {
            let r = get(&app, &format!("{ARTICLES}?limit=1&sort={sort}{cursor}")).await;
            seen.extend(slugs(&r));
            let next = r.body["page"]["nextCursor"].as_str();
            cursor = next.map_or(String::new(), |c| format!("&cursor={c}"));
        }
        assert_eq!(cursor, "", "{sort}");
        seen.sort();
        assert_eq!(seen, ["apples", "bread", "cheese"], "{sort}");
    }
}

#[tokio::test]
async fn references_and_files_are_put_in_place_of_their_ids() {
    let app = blog().await;
    let uri = format!("{ARTICLES}/bread?expand=author.photo,tags,cover,editor");
    let r = get(&app, &uri).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    let data = &r.body["data"]["data"];
    assert_eq!(data["author"]["slug"], "ada");
    assert_eq!(data["author"]["url"], "https://acme.example/people/ada/");
    assert_eq!(data["author"]["data"]["name"], "Ada");
    let file = format!("https://acme.example/media/{}.jpg", fixture::COVER);
    assert_eq!(data["author"]["data"]["photo"]["url"], file.as_str());
    assert_eq!(data["cover"]["alt"], "A loaf");
    assert_eq!(data["cover"]["sizes"][0]["width"], 480);
    // In the order they were chosen, without the draft.
    let tags: Vec<&str> = (data["tags"].as_array().unwrap().iter())
        .map(|t| t["slug"].as_str().unwrap())
        .collect();
    assert_eq!(tags, ["food", "city"]);
    assert_eq!(data["editor"], Value::Null, "staff is not public");
    assert!(!r.text.contains(SECRET), "{}", r.text);

    let list = get(&app, &format!("{ARTICLES}?expand=author")).await;
    let authors: Vec<_> = (list.body["data"].as_array().unwrap().iter())
        .map(|i| i["data"]["author"]["slug"].as_str())
        .collect();
    assert_eq!(authors, [None, Some("ada"), Some("ada")]);
    assert!(!list.text.contains(SECRET));

    for bad in ["title", "author.name", "nope", "cover.x"] {
        let r = get(&app, &format!("{ARTICLES}?expand={bad}")).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{bad}");
    }
}

#[tokio::test]
async fn private_collections_are_nowhere() {
    let app = blog().await;
    let schema = get(&app, "/api/v1/collections").await;
    assert!(!schema.text.contains("staff"), "{}", schema.text);
    for uri in ["items", "items/sam", "items?expand=x"] {
        let r = get(&app, &format!("/api/v1/collections/staff/{uri}")).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{uri}");
    }
    let fields = &schema.body["data"][0]["fields"];
    assert_eq!(schema.body["data"][0]["slug"], "articles");
    assert_eq!(fields[3]["collection"], "people");
    assert_eq!(fields[4].get("collection"), None);
}

#[tokio::test]
async fn expanding_has_a_size_it_does_not_pass() {
    let (app, pool, f) = env().await;
    fixture::seed_blog(&pool, &f.site_id).await;
    // Forty articles by one person with a very long name.
    let long = format!("{{\"name\":\"{}\"}}", "x".repeat(200_000));
    sqlx::query("UPDATE items SET published_data_json = ? WHERE slug = 'ada'")
        .bind(long)
        .execute(&pool)
        .await
        .unwrap();
    let (collection, data): (String, String) = sqlx::query_as(
        "SELECT collection_id, published_data_json FROM items WHERE slug = 'cheese'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    for n in 0..40 {
        let item = gesso_core::content::Item {
            id: gesso_core::content::new_id(),
            collection_id: collection.clone(),
            slug: format!("more-{n}"),
            data: serde_json::from_str(&data).unwrap(),
            status: ItemStatus::Published,
            ..Default::default()
        };
        gesso_db::items::create(&pool, item).await.unwrap();
    }
    let r = get(&app, &format!("{ARTICLES}?limit=100&expand=author")).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert!(r.text.contains("fewer items"), "{}", r.text);
    let r = get(&app, &format!("{ARTICLES}?limit=4&expand=author")).await;
    assert_eq!(r.status, StatusCode::OK);
}
