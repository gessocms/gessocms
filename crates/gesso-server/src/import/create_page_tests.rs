//! `POST /api/editor/pages` through the real router.

use crate::config::test_config;
use crate::http::AppState;
use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use axum::Router;
use gesso_core::content::{new_id, Site};
use serde_json::{json, Map, Value};
use tower::ServiceExt;

const CSRF: &str = "abababababababababababababababababababababababababababababababab";

struct Env {
    app: Router,
    pool: sqlx::SqlitePool,
    owner: String,
    editor: String,
    viewer: String,
}

async fn env() -> Env {
    let pool = crate::http::test_pool().await;
    let owner = crate::auth::test_session(&pool, "olive", "owner").await;
    let editor = crate::auth::test_session(&pool, "ed", "editor").await;
    let viewer = crate::auth::test_session(&pool, "vi", "viewer").await;
    let app = crate::http::app(&test_config(), pool.clone());
    Env {
        app,
        pool,
        owner,
        editor,
        viewer,
    }
}

struct Reply {
    status: StatusCode,
    body: Value,
}

async fn send(app: &Router, req: Request<Body>) -> Reply {
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = axum::body::to_bytes(res.into_body(), 64 * 1024)
        .await
        .unwrap();
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    };
    Reply { status, body }
}

fn post(cookie: Option<&str>, csrf: bool, body: Value) -> Request<Body> {
    let mut cookies = Vec::new();
    if let Some(c) = cookie {
        cookies.push(c.to_owned());
    }
    if csrf {
        cookies.push(format!("gesso_csrf={CSRF}"));
    }
    let mut req = Request::builder()
        .method(Method::POST)
        .uri("/api/editor/pages")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::COOKIE, cookies.join("; "));
    if csrf {
        req = req.header("x-csrf-token", CSRF);
    }
    req.body(Body::from(body.to_string())).unwrap()
}

async fn counts(pool: &sqlx::SqlitePool) -> (i64, i64) {
    let sites: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM sites")
        .fetch_one(pool)
        .await
        .unwrap();
    let pages: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM pages")
        .fetch_one(pool)
        .await
        .unwrap();
    (sites, pages)
}

fn page(title: &str, slug: &str) -> Value {
    json!({ "title": title, "slug": slug })
}

#[tokio::test]
async fn fresh_database_creates_a_default_site_and_page() {
    let env = env().await;
    assert_eq!(counts(&env.pool).await, (0, 0));
    let res = send(
        &env.app,
        post(Some(&env.owner), true, page("About", "about")),
    )
    .await;
    assert_eq!(res.status, StatusCode::CREATED, "{:?}", res.body);
    assert_eq!(res.body["name"], "About");
    assert!(res.body["publishedAt"].is_null());
    assert_eq!(res.body["root"]["kind"], "page");
    assert_eq!(res.body["root"]["children"][0]["kind"], "section");
    let heading = &res.body["root"]["children"][0]["children"][0];
    assert_eq!(heading["kind"], "heading");
    assert_eq!(heading["props"]["text"], "About");
    assert_eq!(heading["props"]["level"], 1);

    let sites = gesso_db::sites::list(&env.pool).await.unwrap();
    assert_eq!(sites.len(), 1);
    assert_eq!(sites[0].name, "Site");
    assert_eq!(sites[0].domain, "localhost");
    assert_eq!(res.body["siteId"], sites[0].id);

    let id = res.body["id"].as_str().unwrap();
    let stored = gesso_db::pages::get(&env.pool, id).await.unwrap().unwrap();
    assert_eq!(stored.slug, "about");
    assert_eq!(stored.site_id, sites[0].id);

    let audits = gesso_db::audit::recent(&env.pool, 10).await.unwrap();
    let created = audits.iter().find(|e| e.event == "page.create").unwrap();
    assert_eq!(created.subject.as_deref(), Some(id));
    assert!(created.actor.is_some());

    let got = send(
        &env.app,
        Request::get(format!("/api/editor/pages/{id}"))
            .header(header::COOKIE, env.owner.as_str())
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(got.status, StatusCode::OK, "{:?}", got.body);
    assert!(got.body["publishedAt"].is_null());

    let published = send(
        &env.app,
        Request::builder()
            .method(Method::POST)
            .uri(format!("/api/editor/pages/{id}/publish"))
            .header(header::COOKIE, format!("{}; gesso_csrf={CSRF}", env.owner))
            .header("x-csrf-token", CSRF)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(published.status, StatusCode::OK, "{:?}", published.body);
    assert!(published.body["publishedAt"].is_number());

    let again = send(
        &env.app,
        Request::get(format!("/api/editor/pages/{id}"))
            .header(header::COOKIE, env.owner.as_str())
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(again.body["publishedAt"], published.body["publishedAt"]);
    assert_eq!(again.body["hasUnpublishedEdits"], false);
}

#[tokio::test]
async fn a_blank_page_sets_a_font_only_when_the_site_has_none() {
    let env = env().await;
    let create = |slug| send(&env.app, post(Some(&env.owner), true, page("Plain", slug)));
    let font = |res: &Reply| {
        assert_eq!(res.status, StatusCode::CREATED, "{:?}", res.body);
        res.body["root"]["children"][0]["style"]["font-family"].clone()
    };
    let first = create("one").await;
    assert_eq!(font(&first), Value::Null, "a new site has a theme");
    let site = first.body["siteId"].as_str().unwrap();
    let look = |look: Value| {
        sqlx::query("UPDATE site_appearance SET document = ? WHERE site_id = ?")
            .bind(look.to_string())
            .bind(site)
            .execute(&env.pool)
    };

    // A site from before new ones came with a theme.
    let bare = json!({ "revision": 1, "components": [], "links": [], "theme": null });
    look(bare).await.unwrap();
    assert_eq!(font(&create("two").await), "system-ui, sans-serif");

    let theme = json!({ "revision": 1, "components": [], "links": [],
        "theme": { "font": "serif", "ink": "#111111", "paper": "#ffffff", "spacing": 24 } });
    look(theme).await.unwrap();
    assert_eq!(font(&create("three").await), Value::Null);
}

#[tokio::test]
async fn editor_can_create_and_viewer_cannot() {
    let env = env().await;
    let site = gesso_db::sites::create(
        &env.pool,
        Site {
            id: new_id(),
            name: "Acme".into(),
            domain: "acme.test".into(),
            settings: Map::new(),
            created_at: 0,
        },
    )
    .await
    .unwrap();

    let denied = send(
        &env.app,
        post(Some(&env.viewer), true, page("Nope", "nope")),
    )
    .await;
    assert_eq!(denied.status, StatusCode::FORBIDDEN);
    assert_eq!(counts(&env.pool).await, (1, 0));

    let res = send(
        &env.app,
        post(
            Some(&env.editor),
            true,
            json!({ "title": "Hello", "slug": "hello", "site_id": site.id }),
        ),
    )
    .await;
    assert_eq!(res.status, StatusCode::CREATED, "{:?}", res.body);
    assert_eq!(res.body["siteId"], site.id);
    assert_eq!(counts(&env.pool).await, (1, 1));

    let home = send(&env.app, post(Some(&env.owner), true, page("Home", ""))).await;
    assert_eq!(home.status, StatusCode::CREATED, "{:?}", home.body);
    let home_id = home.body["id"].as_str().unwrap();
    assert_eq!(
        gesso_db::pages::get(&env.pool, home_id)
            .await
            .unwrap()
            .unwrap()
            .slug,
        ""
    );
}

#[tokio::test]
async fn missing_csrf_is_403_and_missing_session_is_401() {
    let env = env().await;
    let no_csrf = send(
        &env.app,
        post(Some(&env.owner), false, page("About", "about")),
    )
    .await;
    assert_eq!(no_csrf.status, StatusCode::FORBIDDEN);
    let no_session = send(&env.app, post(None, true, page("About", "about"))).await;
    assert_eq!(no_session.status, StatusCode::UNAUTHORIZED);
    assert_eq!(counts(&env.pool).await, (0, 0));
}

#[tokio::test]
async fn invalid_slug_or_title_is_422_and_writes_nothing() {
    let env = env().await;
    for slug in [
        "../x",
        "foo//bar",
        "media/bar",
        "foo/page/2",
        "a/b/c/d/e/f/g",
        "foo\\bar",
        "..",
        "%2e%2e",
        "-bad",
        "Bad",
        "has space",
        "media",
        "con",
        "nul",
        "prn",
        "com1",
        "lpt1",
        "index",
    ] {
        let res = send(&env.app, post(Some(&env.owner), true, page("About", slug))).await;
        assert_eq!(
            res.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{slug} {:?}",
            res.body
        );
        assert_eq!(res.body["field"], "slug");
        if slug == "media/bar" {
            let why = "\"media\" is reserved. Choose another address.";
            assert_eq!(res.body["message"], why);
        }
    }
    let empty = send(&env.app, post(Some(&env.owner), true, page("   ", "about"))).await;
    assert_eq!(empty.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(empty.body["field"], "title");
    let long = send(
        &env.app,
        post(Some(&env.owner), true, page(&"a".repeat(121), "about")),
    )
    .await;
    assert_eq!(long.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(long.body["field"], "title");
    for title in [
        "Hello\nWorld",
        "Hello\rWorld",
        "a\0b",
        "go\u{202e}od",
        "a\u{2028}b",
    ] {
        let res = send(&env.app, post(Some(&env.owner), true, page(title, "about"))).await;
        assert_eq!(
            res.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{title:?} {:?}",
            res.body
        );
        assert_eq!(res.body["field"], "title");
    }
    let extra = send(
        &env.app,
        post(
            Some(&env.owner),
            true,
            json!({ "title": "About", "slug": "about", "tree": {} }),
        ),
    )
    .await;
    assert_eq!(extra.status, StatusCode::UNPROCESSABLE_ENTITY);
    let bad_site = send(
        &env.app,
        post(
            Some(&env.owner),
            true,
            json!({ "title": "About", "slug": "about", "site_id": "../x" }),
        ),
    )
    .await;
    assert_eq!(bad_site.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(bad_site.body["field"], "site_id");
    let missing = send(
        &env.app,
        post(
            Some(&env.owner),
            true,
            json!({ "title": "About", "slug": "about", "site_id": new_id() }),
        ),
    )
    .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    assert_eq!(counts(&env.pool).await, (0, 0));
}

#[tokio::test]
async fn duplicate_slug_is_409() {
    let env = env().await;
    let first = send(
        &env.app,
        post(Some(&env.owner), true, page("About", "about")),
    )
    .await;
    assert_eq!(first.status, StatusCode::CREATED, "{:?}", first.body);
    let second = send(
        &env.app,
        post(Some(&env.editor), true, page("Again", "about")),
    )
    .await;
    assert_eq!(second.status, StatusCode::CONFLICT, "{:?}", second.body);
    assert_eq!(counts(&env.pool).await, (1, 1));
    let home = send(&env.app, post(Some(&env.owner), true, page("Home", "  "))).await;
    assert_eq!(home.status, StatusCode::CREATED, "{:?}", home.body);
    let home_again = send(&env.app, post(Some(&env.owner), true, page("Other", ""))).await;
    assert_eq!(home_again.status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn a_page_without_an_address_gets_one_from_its_title() {
    let env = env().await;
    for (title, slug) in [
        ("Über uns", "uber-uns"),
        ("Über uns", "uber-uns-2"),
        ("Наша команда", "nasha-komanda"),
        ("会社概要", "page-1"),
        ("Media", "media-1"),
    ] {
        let res = send(
            &env.app,
            post(Some(&env.owner), true, json!({ "title": title })),
        )
        .await;
        assert_eq!(res.status, StatusCode::CREATED, "{:?}", res.body);
        assert_eq!(res.body["slug"], slug, "{title}");
    }
}

#[tokio::test]
async fn create_is_rate_limited() {
    let mut cfg = test_config();
    cfg.rate_limit_burst = 2;
    cfg.rate_limit_refill_per_sec = 0;
    let pool = crate::http::test_pool().await;
    let owner = crate::auth::test_session(&pool, "olive", "owner").await;
    let state = AppState::new(&cfg, pool.clone());
    let app = crate::http::app_for_test(state);
    let a = send(&app, post(Some(&owner), true, page("A", "a"))).await;
    let b = send(&app, post(Some(&owner), true, page("B", "b"))).await;
    let c = send(&app, post(Some(&owner), true, page("C", "c"))).await;
    assert_eq!(a.status, StatusCode::CREATED, "{:?}", a.body);
    assert_eq!(b.status, StatusCode::CREATED, "{:?}", b.body);
    assert_eq!(c.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(c.body["error"], "rate_limited");
}

#[tokio::test]
async fn starter_is_atomic_and_only_for_the_first_site() {
    let env = env().await;
    let create = |template: &str| {
        post(
            Some(&env.owner),
            true,
            json!({
                "title": "Casa Lume", "slug": "", "starter": template
            }),
        )
    };
    let invalid = send(&env.app, create("unknown")).await;
    assert!(invalid.status.is_client_error());
    assert_eq!(counts(&env.pool).await, (0, 0));
    let res = send(&env.app, create("journal")).await;
    assert_eq!(res.status, StatusCode::CREATED, "{:?}", res.body);
    let sites = gesso_db::sites::list(&env.pool).await.unwrap();
    assert_eq!(sites[0].name, "Casa Lume");
    let collections = gesso_db::collections::list(&env.pool, &sites[0].id)
        .await
        .unwrap();
    assert_eq!(collections[0].slug, "posts");
    let look: String = sqlx::query_scalar("SELECT document FROM site_appearance")
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let look: Value = serde_json::from_str(&look).unwrap();
    assert_eq!(look["theme"]["font"], "transitional", "{look}");
    assert_eq!(look["links"][1]["href"], "/about", "{look}");
    assert_eq!(
        send(&env.app, create("product-launch")).await.status,
        StatusCode::CONFLICT
    );
    let (sites_n, pages_n) = counts(&env.pool).await;
    assert_eq!(sites_n, 1);
    assert!(pages_n >= 1);
}

#[tokio::test]
async fn every_page_of_a_starter_counts_as_created() {
    let env = env().await;
    let body = json!({ "title": "North Studio", "slug": "", "starter": "north-studio" });
    let res = send(&env.app, post(Some(&env.owner), true, body)).await;
    assert_eq!(res.status, StatusCode::CREATED, "{:?}", res.body);
    let (_, pages) = counts(&env.pool).await;
    assert!(pages > 1, "{pages}");
    let site = res.body["siteId"].as_str().unwrap();
    let report = Request::get(format!("/api/editor/sites/{site}/analytics?days=7"))
        .header(header::COOKIE, env.owner.as_str())
        .body(Body::empty())
        .unwrap();
    let report = send(&env.app, report).await;
    assert_eq!(report.body["rows"][0][1], pages, "{:?}", report.body);
}

#[tokio::test]
async fn dashboard_filters_states_and_shows_only_page_activity() {
    let env = env().await;
    let create = send(
        &env.app,
        post(
            Some(&env.owner),
            true,
            json!({"title":"Our Story","slug":"about","layout":"article"}),
        ),
    )
    .await;
    assert_eq!(create.status, StatusCode::CREATED);
    let id = create.body["id"].as_str().unwrap();
    assert_eq!(
        create.body["root"]["children"][0]["children"][1]["kind"],
        "text"
    );
    let query = |url: &str| {
        Request::get(url)
            .header(header::COOKIE, env.viewer.as_str())
            .body(Body::empty())
            .unwrap()
    };
    let base = "/api/editor/dashboard/pages";
    let draft = send(&env.app, query(&format!("{base}?status=draft&q=STORY"))).await;
    assert_eq!(draft.body["pages"][0]["id"], id);
    assert!(draft.body["pages"][0].get("root").is_none());
    assert!(draft.body["pages"][0]["live"].is_null());
    assert_eq!(
        send(&env.app, query(&format!("{base}?status=other")))
            .await
            .status,
        StatusCode::BAD_REQUEST
    );
    gesso_db::published::publish_page(&env.pool, id)
        .await
        .unwrap();
    let published = send(&env.app, query(&format!("{base}?status=published&q=about"))).await;
    assert_eq!(published.body["pages"][0]["standing"]["public"], true);
    let mut page = gesso_db::pages::get(&env.pool, id).await.unwrap().unwrap();
    page.title = "Revised".into();
    tokio::time::sleep(std::time::Duration::from_millis(3)).await;
    gesso_db::pages::update(&env.pool, &page).await.unwrap();
    let changed = send(&env.app, query(&format!("{base}?status=changed"))).await;
    assert_eq!(changed.body["pages"][0]["name"], "Revised");
    assert_eq!(changed.body["pages"][0]["standing"]["pending"], "changes");
    let link = changed.body["pages"][0]["live"].as_str().unwrap();
    assert!(link.ends_with("/about/"), "{link}");
    gesso_db::audit::record(
        &env.pool,
        "login_failed",
        None,
        Some(id),
        Some("127.0.0.1"),
        Some("private"),
    )
    .await
    .unwrap();
    let history = send(
        &env.app,
        query(&format!("/api/editor/dashboard/activity?page={id}")),
    )
    .await;
    assert_eq!(history.body["events"].as_array().unwrap().len(), 1);
    assert_eq!(history.body["events"][0]["action"], "page.create");
    assert!(history.body["events"][0].get("ip").is_none());
    let guest = send(&env.app, Request::get(base).body(Body::empty()).unwrap()).await;
    assert_eq!(guest.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn publishing_calendar_limits_schedules_to_a_site_and_window() {
    let env = env().await;
    let create_site = |name: &'static str| {
        gesso_db::sites::create(
            &env.pool,
            Site {
                id: new_id(),
                name: name.into(),
                domain: format!("{name}.test"),
                settings: Map::new(),
                created_at: 0,
            },
        )
    };
    let local = create_site("local").await.unwrap();
    let other = create_site("other").await.unwrap();
    let mut ids = Vec::new();
    for (title, site, at) in [
        ("Opening", &local, 100),
        ("Later", &local, 200),
        ("Other", &other, 150),
    ] {
        let created = send(
            &env.app,
            post(
                Some(&env.owner),
                true,
                json!({"title": title, "slug": title.to_lowercase(), "site_id": site.id}),
            ),
        )
        .await;
        assert_eq!(created.status, StatusCode::CREATED);
        let id = created.body["id"].as_str().unwrap().to_owned();
        sqlx::query("INSERT INTO schedules (target_kind, target_id, publish_at, due_at) VALUES ('page', ?, '', ?)")
            .bind(&id)
            .bind(at)
            .execute(&env.pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO approvals (target_kind, target_id, status, revision, note) VALUES ('page', ?, 'in_review', 'r', 'private note')")
            .bind(&id).execute(&env.pool).await.unwrap();
        ids.push(id);
    }
    let uri = format!(
        "/api/editor/dashboard/calendar?site={}&start=100&end=200",
        local.id
    );
    let query = |url: &str| {
        Request::get(url)
            .header(header::COOKIE, env.viewer.as_str())
            .body(Body::empty())
            .unwrap()
    };
    let response = send(&env.app, query(&uri)).await;
    assert_eq!(response.status, StatusCode::OK);
    let waits =
        json!({"public": false, "pending": "planned", "goesLiveAt": "", "review": "in_review"});
    assert_eq!(
        response.body,
        json!({
            "online": [], "moreOnline": false, "wanted": [],
            "schedules": [{
                "kind": "page", "id": ids[0], "collectionId": null, "title": "Opening",
                "at": 100, "status": "pending", "standing": waits
            }],
            "ends": [],
            "many": [],
            "releases": [],
            "ready": [],
            "approvals": [
                {"kind": "page", "id": ids[1], "collectionId": null, "title": "Later", "standing": waits},
                {"kind": "page", "id": ids[0], "collectionId": null, "title": "Opening", "standing": waits}
            ]
        })
    );
    assert_eq!(
        send(
            &env.app,
            query(&format!(
                "/api/editor/dashboard/calendar?site={}&start=200&end=100",
                local.id
            ))
        )
        .await
        .status,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        send(&env.app, Request::get(uri).body(Body::empty()).unwrap())
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
}

fn collect_anchors(node: &Value, out: &mut Vec<String>) {
    if let Some(anchor) = node
        .get("props")
        .and_then(|p| p.get("anchor"))
        .and_then(Value::as_str)
    {
        out.push(anchor.to_owned());
    }
    if let Some(children) = node.get("children").and_then(Value::as_array) {
        for child in children {
            collect_anchors(child, out);
        }
    }
}

#[tokio::test]
async fn the_first_text_of_a_blank_page_is_easy_to_read() {
    let env = env().await;
    let body = json!({ "title": "Story", "slug": "story", "layout": "blank" });
    let made = send(&env.app, post(Some(&env.owner), true, body)).await;
    assert_eq!(made.status, StatusCode::CREATED, "{:?}", made.body);
    let section = &made.body["root"]["children"][0];
    let style = &section["children"][1]["style"];
    for key in ["margin", "font-size", "line-height", "max-width"] {
        assert!(style[key].is_string(), "{key}: {section}");
    }
}

#[tokio::test]
async fn articles_take_the_look_of_the_site_when_it_has_one() {
    let env = env().await;
    let create = |slug| {
        let body = json!({ "title": "Story", "slug": slug, "layout": "article" });
        send(&env.app, post(Some(&env.owner), true, body))
    };
    let style = |res: &Reply, key: &str| {
        assert_eq!(res.status, StatusCode::CREATED, "{:?}", res.body);
        res.body["root"]["children"][0]["style"][key].clone()
    };
    let themed = create("one").await;
    for key in ["font-family", "color", "background-color"] {
        assert_eq!(style(&themed, key), Value::Null, "{key}");
    }
    sqlx::query("DELETE FROM site_appearance")
        .execute(&env.pool)
        .await
        .unwrap();
    let plain = create("two").await;
    assert_eq!(style(&plain, "font-family"), "Georgia");
    assert_eq!(style(&plain, "background-color"), "#fff8ee");
}

#[tokio::test]
async fn article_and_landing_layouts_create_editor_pages() {
    let env = env().await;
    let article = send(
        &env.app,
        post(
            Some(&env.owner),
            true,
            json!({"title":"Our Story","slug":"story","layout":"article"}),
        ),
    )
    .await;
    assert_eq!(article.status, StatusCode::CREATED, "{:?}", article.body);
    assert_eq!(
        article.body["root"]["children"][0]["children"][1]["kind"],
        "text"
    );
    assert_eq!(
        article.body["root"]["children"][0]["children"][0]["props"]["text"],
        "Our Story"
    );

    let landing = send(
        &env.app,
        post(
            Some(&env.owner),
            true,
            json!({"title":"Launch","slug":"launch","layout":"landing"}),
        ),
    )
    .await;
    assert_eq!(landing.status, StatusCode::CREATED, "{:?}", landing.body);
    let mut anchors = Vec::new();
    collect_anchors(&landing.body["root"], &mut anchors);
    assert!(anchors.contains(&"pricing".to_string()), "{anchors:?}");
    assert!(anchors.contains(&"faq".to_string()), "{anchors:?}");
}

/// Every kind has one title, which is the one of the page, in the text style of
/// the site, and begins and ends where the header does.
#[tokio::test]
async fn pages_for_common_purposes_begin_with_ready_made_sections() {
    fn walk<'a>(node: &'a Value, out: &mut Vec<&'a Value>) {
        out.push(node);
        let children = node["children"].as_array().into_iter().flatten();
        children.for_each(|child| walk(child, out));
    }
    let env = env().await;
    for (kind, has) in [
        ("about", "image"),
        ("contact", "form"),
        ("prices", "text"),
        ("gallery", "gallery"),
        ("team", "image"),
    ] {
        let body = json!({ "title": "What we call it", "slug": kind, "layout": kind });
        let made = send(&env.app, post(Some(&env.owner), true, body)).await;
        assert_eq!(made.status, StatusCode::CREATED, "{:?}", made.body);
        let mut all = Vec::new();
        walk(&made.body["root"], &mut all);
        let titles = all.iter().filter(|n| n["props"]["level"] == 1);
        let titles: Vec<_> = titles.map(|n| &n["props"]).collect();
        let title = json!({ "text": "What we call it", "level": 1, "look": "title" });
        assert_eq!(titles, [&title], "{kind}");
        assert!(all.iter().any(|n| n["kind"] == has), "{kind}");
        let itself = all.iter().any(|n| n["props"]["href"] == "/about");
        assert!(!itself, "{kind} leads to a page about this one");
        let sections: Vec<_> = all.iter().filter(|n| n["kind"] == "section").collect();
        assert!(sections.len() > 1, "{kind}");
        for section in sections {
            let padding = section["style"]["padding"].as_str().unwrap();
            assert!(padding.contains("var(--site-gutter)"), "{kind}: {padding}");
        }
    }
}

/// The cursor can stand in the text at once, and publishing now shows a heading.
#[tokio::test]
async fn a_new_page_has_an_empty_text_below_its_heading() {
    let env = env().await;
    for (layout, slug) in [
        (None, "first"),
        (Some("blank"), "second"),
        (Some("article"), "third"),
    ] {
        let made = send(
            &env.app,
            post(
                Some(&env.owner),
                true,
                json!({ "title": "Opening hours", "slug": slug, "layout": layout }),
            ),
        )
        .await;
        assert_eq!(made.status, StatusCode::CREATED, "{:?}", made.body);
        let blocks = &made.body["root"]["children"][0]["children"];
        assert_eq!(blocks[0]["props"]["text"], "Opening hours");
        let props = json!({ "text": "", "rich": true, "optional": true });
        assert_eq!(blocks[1]["kind"], "text");
        assert_eq!(blocks[1]["props"], props, "{slug}");
        assert!(blocks[2].is_null());
    }
}
