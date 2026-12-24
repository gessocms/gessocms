use crate::config::test_config;
use crate::http::app;
use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use gesso_core::content::{new_id, Node, Page, Site};
use gesso_core::roles::Role;
use gesso_db::users::role_str;
use gesso_db::{pages, sites};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use tower::ServiceExt;

struct Env {
    app: axum::Router,
    pool: SqlitePool,
    site_id: String,
    page_id: String,
    heading_id: String,
    csrf: String,
    csrf_cookie: String,
}

struct Reply {
    status: StatusCode,
    body: Value,
}

fn hash_token(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

fn session_token() -> String {
    let mut raw = [0u8; 32];
    getrandom::fill(&mut raw).unwrap();
    base64::Engine::encode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, raw)
}

async fn insert_user(pool: &SqlitePool, role: Role) -> String {
    let id = new_id();
    let name = format!("{}-{id}", role_str(role));
    let role = role_str(role);
    sqlx::query("INSERT INTO users (id, name, role, may_design, created_at) VALUES (?1, ?2, ?3, ?3 = 'editor', 1)")
        .bind(&id)
        .bind(&name)
        .bind(role)
        .execute(pool)
        .await
        .unwrap();
    id
}

async fn session_cookie(pool: &SqlitePool, user_id: &str) -> String {
    let token = session_token();
    let hash = hash_token(&token);
    let now = gesso_db::now_ms();
    gesso_db::sessions::create(pool, &hash, user_id, now, now + 60_000)
        .await
        .unwrap();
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

async fn csrf_from(app: &axum::Router) -> (String, String) {
    let res = app
        .clone()
        .oneshot(Request::get("/editor/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    let header = res
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find(|v| v.starts_with("gesso_csrf="))
        .unwrap();
    let pair = header.split(';').next().unwrap();
    let token = pair.strip_prefix("gesso_csrf=").unwrap().to_owned();
    (token, pair.to_owned())
}

async fn env() -> Env {
    let pool = crate::http::test_pool().await;
    let site = sites::create(
        &pool,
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
    let heading_id = new_id();
    let page = pages::create(
        &pool,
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
    .unwrap();
    let app = app(&test_config(), pool.clone());
    let (csrf, csrf_cookie) = csrf_from(&app).await;
    Env {
        app,
        pool,
        site_id: site.id,
        page_id: page.id,
        heading_id,
        csrf,
        csrf_cookie,
    }
}

impl Env {
    async fn authed(&self, role: Role) -> Client {
        let user = insert_user(&self.pool, role).await;
        let session = session_cookie(&self.pool, &user).await;
        Client {
            user,
            app: self.app.clone(),
            cookie: format!("{}; {session}", self.csrf_cookie),
            csrf: self.csrf.clone(),
        }
    }

    fn changes(&self) -> String {
        format!(
            "/api/editor/sites/{}/pages/{}/changes",
            self.site_id, self.page_id
        )
    }

    fn versions(&self) -> String {
        format!(
            "/api/editor/sites/{}/pages/{}/versions",
            self.site_id, self.page_id
        )
    }
}

struct Client {
    user: String,
    app: axum::Router,
    cookie: String,
    csrf: String,
}

impl Client {
    async fn call(&self, method: Method, uri: &str, body: Option<Value>) -> Reply {
        self.call_csrf(method, uri, body, true).await
    }

    async fn call_csrf(&self, method: Method, uri: &str, body: Option<Value>, csrf: bool) -> Reply {
        let mut req = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::HOST, "localhost:4848")
            .header(header::ORIGIN, "http://localhost:4848")
            .header(header::COOKIE, &self.cookie);
        if csrf {
            req = req.header("x-csrf-token", &self.csrf);
        }
        let body = match body {
            Some(b) => {
                req = req.header(header::CONTENT_TYPE, "application/json");
                Body::from(b.to_string())
            }
            None => Body::empty(),
        };
        let res = self
            .app
            .clone()
            .oneshot(req.body(body).unwrap())
            .await
            .unwrap();
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), 1 << 20)
            .await
            .unwrap();
        let body = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap_or(Value::Null)
        };
        Reply { status, body }
    }

    async fn get(&self, uri: &str) -> Reply {
        self.call(Method::GET, uri, None).await
    }

    async fn post(&self, uri: &str, body: Value) -> Reply {
        self.call(Method::POST, uri, Some(body)).await
    }

    async fn delete(&self, uri: &str) -> Reply {
        self.call(Method::DELETE, uri, None).await
    }
}

fn set_patch(id: &str, text: &str) -> Value {
    json!({ "patch": [{ "op": "set", "id": id, "prop": "text", "value": text }] })
}

#[tokio::test]
async fn anonymous_is_401() {
    let env = env().await;
    let res = env
        .app
        .clone()
        .oneshot(Request::get(env.versions()).body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn viewer_can_list_but_not_write() {
    let env = env().await;
    let viewer = env.authed(Role::Viewer).await;
    let list = viewer.get(&env.versions()).await;
    assert_eq!(list.status, StatusCode::OK);
    assert_eq!(list.body["versions"].as_array().unwrap().len(), 0);

    let save = viewer.post(&env.versions(), json!({ "name": "v1" })).await;
    assert_eq!(save.status, StatusCode::FORBIDDEN);
    assert_eq!(save.body["error"], "forbidden");

    let rec = viewer
        .post(&env.changes(), set_patch(&env.heading_id, "Hi"))
        .await;
    assert_eq!(rec.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn csrf_required_on_save() {
    let env = env().await;
    let ed = env.authed(Role::Editor).await;
    let res = ed
        .call_csrf(
            Method::POST,
            &env.versions(),
            Some(json!({ "name": "v1" })),
            false,
        )
        .await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn change_record_keep_undo_and_history() {
    let env = env().await;
    let ed = env.authed(Role::Editor).await;
    let created = ed
        .post(&env.changes(), set_patch(&env.heading_id, "Hi"))
        .await;
    assert_eq!(created.status, StatusCode::CREATED);
    assert_eq!(created.body["status"], "proposed");
    assert_eq!(created.body["source"], "user");
    let id = created.body["id"].as_str().unwrap().to_owned();

    let listed = ed.get(&env.changes()).await;
    assert_eq!(listed.body["changes"].as_array().unwrap().len(), 1);

    let kept = ed
        .post(&format!("{}/{id}/keep", env.changes()), json!({}))
        .await;
    assert_eq!(kept.status, StatusCode::OK);
    assert_eq!(kept.body["status"], "kept");
    let page = pages::get(&env.pool, &env.page_id).await.unwrap().unwrap();
    assert_eq!(page.tree.children[0].text.as_deref(), Some("Hi"));

    let undone = ed
        .post(&format!("{}/{id}/undo", env.changes()), json!({}))
        .await;
    assert_eq!(undone.status, StatusCode::OK);
    assert_eq!(undone.body["status"], "undone");
    let page = pages::get(&env.pool, &env.page_id).await.unwrap().unwrap();
    assert_eq!(page.tree.children[0].text.as_deref(), Some("Hello"));

    let again = ed
        .post(&format!("{}/{id}/keep", env.changes()), json!({}))
        .await;
    assert_eq!(again.status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn a_restore_can_be_undone_with_the_name_and_the_settings() {
    let env = env().await;
    let ed = env.authed(Role::Editor).await;
    let page = format!("/api/editor/pages/{}", env.page_id);
    let saved = ed.post(&env.versions(), json!({ "name": "v1" })).await;
    let id = saved.body["id"].as_str().unwrap().to_owned();
    let restore = format!("{}/{id}/restore", env.versions());
    let same = ed.post(&restore, json!({})).await;
    assert_eq!(
        (same.status, &same.body["changeId"]),
        (StatusCode::OK, &Value::Null)
    );

    let old = ed.get(&page).await.body["name"].clone();
    pages::rename(
        &env.pool,
        &env.page_id,
        Some("Contact us"),
        None,
        &Default::default(),
    )
    .await
    .unwrap();
    let done = ed.post(&restore, json!({})).await;
    assert_eq!(done.body["name"], old);
    let change = done.body["changeId"].as_str().unwrap().to_owned();
    for (what, name) in [
        ("undo", json!("Contact us")),
        ("keep", old),
        ("undo", json!("Contact us")),
    ] {
        let answer = ed
            .post(&format!("{}/{change}/{what}", env.changes()), json!({}))
            .await;
        assert_eq!(answer.status, StatusCode::OK, "{what}: {}", answer.body);
        assert_eq!(ed.get(&page).await.body["name"], name, "{what}");
    }
}

#[tokio::test]
async fn version_save_list_restore_round_trip() {
    let env = env().await;
    let ed = env.authed(Role::Owner).await;
    let saved = ed
        .post(&env.versions(), json!({ "name": "  Launch  " }))
        .await;
    assert_eq!(saved.status, StatusCode::CREATED);
    assert_eq!(saved.body["name"], "Launch");
    let vid = saved.body["id"].as_str().unwrap().to_owned();

    assert_eq!(saved.body["author"], format!("owner-{}", ed.user));

    sqlx::query("UPDATE users SET display_name = 'Olga Owner' WHERE id = ?")
        .bind(&ed.user)
        .execute(&env.pool)
        .await
        .unwrap();
    let listed = ed.get(&env.versions()).await;
    assert_eq!(listed.body["versions"].as_array().unwrap().len(), 1);
    assert_eq!(listed.body["versions"][0]["name"], "Launch");
    assert_eq!(listed.body["versions"][0]["author"], "Olga Owner");

    let rec = ed
        .post(&env.changes(), set_patch(&env.heading_id, "Changed"))
        .await;
    let cid = rec.body["id"].as_str().unwrap().to_owned();
    ed.post(&format!("{}/{cid}/keep", env.changes()), json!({}))
        .await;
    assert_eq!(
        pages::get(&env.pool, &env.page_id)
            .await
            .unwrap()
            .unwrap()
            .tree
            .children[0]
            .text
            .as_deref(),
        Some("Changed")
    );

    let viewer = env.authed(Role::Viewer).await;
    let preview = viewer.get(&format!("{}/{vid}", env.versions())).await;
    assert_eq!(preview.status, StatusCode::OK);
    assert_eq!(
        preview.body["root"]["children"][0]["children"][0]["props"]["text"],
        "Hello"
    );
    assert_eq!(
        pages::get(&env.pool, &env.page_id)
            .await
            .unwrap()
            .unwrap()
            .tree
            .children[0]
            .text
            .as_deref(),
        Some("Changed")
    );

    let restored = ed
        .post(&format!("{}/{vid}/restore", env.versions()), json!({}))
        .await;
    assert_eq!(restored.status, StatusCode::OK);
    assert_eq!(restored.body["id"], env.page_id);
    assert_eq!(restored.body["siteId"], env.site_id);
    assert_eq!(
        restored.body["root"]["children"][0]["children"][0]["props"]["text"],
        "Hello"
    );
    assert_eq!(
        pages::get(&env.pool, &env.page_id)
            .await
            .unwrap()
            .unwrap()
            .tree
            .children[0]
            .text
            .as_deref(),
        Some("Hello")
    );

    let audit = gesso_db::audit::recent(&env.pool, 10).await.unwrap();
    assert!(audit.iter().any(|e| e.event == "version_save"));
    assert!(audit.iter().any(|e| e.event == "version_restore"));
    assert!(audit.iter().any(|e| e.event == "change_record"));
    assert!(audit.iter().any(|e| e.event == "change_keep"));
    assert!(audit.iter().any(|e| e.ip.is_some()));
}

#[tokio::test]
async fn an_edit_is_only_saved_for_the_person_who_made_it() {
    let env = env().await;
    let (ana, bo) = (
        env.authed(Role::Editor).await,
        env.authed(Role::Editor).await,
    );
    let mut edit = set_patch(&env.heading_id, "By Ana");
    edit["keep"] = json!(true);
    edit["user"] = json!(ana.user);
    let proposal = ana
        .post(&env.changes(), set_patch(&env.heading_id, "Later"))
        .await;
    let proposal = format!(
        "{}/{}",
        env.changes(),
        proposal.body["id"].as_str().unwrap()
    );
    let version = ana.post(&env.versions(), json!({ "name": "A" })).await;
    let version = format!(
        "{}/{}",
        env.versions(),
        version.body["id"].as_str().unwrap()
    );

    // Bo signed in in the browser where Ana's edits still wait.
    let writes = [
        (env.changes(), edit.clone()),
        (format!("{proposal}/keep"), json!({ "user": ana.user })),
        (format!("{proposal}/undo"), json!({ "user": ana.user })),
        (format!("{version}/restore"), json!({ "user": ana.user })),
    ];
    for (uri, body) in &writes {
        let refused = bo.post(uri, body.clone()).await;
        assert_eq!(refused.status, StatusCode::CONFLICT, "{uri}");
        assert_eq!(refused.body["error"], "other_account", "{uri}");
    }
    let page = pages::get(&env.pool, &env.page_id).await.unwrap().unwrap();
    assert_eq!(page.tree.children[0].text.as_deref(), Some("Hello"));

    let saved = ana.post(&env.changes(), edit).await;
    assert_eq!(saved.status, StatusCode::CREATED);
    assert_eq!(saved.body["created_by"], ana.user);
}

#[tokio::test]
async fn restore_from_another_page_is_404() {
    let env = env().await;
    let ed = env.authed(Role::Editor).await;
    let saved = ed.post(&env.versions(), json!({ "name": "A" })).await;
    let vid = saved.body["id"].as_str().unwrap().to_owned();
    let other = pages::create(
        &env.pool,
        Page {
            id: new_id(),
            site_id: env.site_id.clone(),
            slug: "other".into(),
            title: "Other".into(),
            tree: tree(&new_id()),
            seo: Map::new(),
            updated_at: 0,
        },
    )
    .await
    .unwrap();
    let preview = ed
        .get(&format!(
            "/api/editor/sites/{}/pages/{}/versions/{vid}",
            env.site_id, other.id
        ))
        .await;
    assert_eq!(preview.status, StatusCode::NOT_FOUND);
    let res = ed
        .post(
            &format!(
                "/api/editor/sites/{}/pages/{}/versions/{vid}/restore",
                env.site_id, other.id
            ),
            json!({}),
        )
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn other_site_page_is_404() {
    let env = env().await;
    let other = sites::create(
        &env.pool,
        Site {
            id: new_id(),
            name: "Other".into(),
            domain: "other.test".into(),
            settings: Map::new(),
            created_at: 0,
        },
    )
    .await
    .unwrap();
    let ed = env.authed(Role::Editor).await;
    let res = ed
        .get(&format!(
            "/api/editor/sites/{}/pages/{}/versions",
            other.id, env.page_id
        ))
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn invalid_patch_and_empty_name() {
    let env = env().await;
    let ed = env.authed(Role::Editor).await;
    let bad = ed.post(&env.changes(), set_patch("missing", "x")).await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);

    let empty = ed.post(&env.versions(), json!({ "name": "   " })).await;
    assert_eq!(empty.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(empty.body["field"], "name");
}

#[tokio::test]
async fn out_of_order_undo_is_409_and_leaves_later_edit() {
    let env = env().await;
    let ed = env.authed(Role::Editor).await;
    let a = ed
        .post(&env.changes(), set_patch(&env.heading_id, "A"))
        .await;
    let aid = a.body["id"].as_str().unwrap().to_owned();
    ed.post(&format!("{}/{aid}/keep", env.changes()), json!({}))
        .await;
    let b = ed
        .post(&env.changes(), set_patch(&env.heading_id, "B"))
        .await;
    let bid = b.body["id"].as_str().unwrap().to_owned();
    ed.post(&format!("{}/{bid}/keep", env.changes()), json!({}))
        .await;
    let undo = ed
        .post(&format!("{}/{aid}/undo", env.changes()), json!({}))
        .await;
    assert_eq!(undo.status, StatusCode::CONFLICT);
    assert_eq!(
        pages::get(&env.pool, &env.page_id)
            .await
            .unwrap()
            .unwrap()
            .tree
            .children[0]
            .text
            .as_deref(),
        Some("B")
    );
}

#[tokio::test]
async fn undo_follows_keep_order_not_record_order() {
    let env = env().await;
    let ed = env.authed(Role::Editor).await;
    let a = ed
        .post(&env.changes(), set_patch(&env.heading_id, "A"))
        .await;
    let aid = a.body["id"].as_str().unwrap().to_owned();
    let b = ed
        .post(&env.changes(), set_patch(&env.heading_id, "B"))
        .await;
    let bid = b.body["id"].as_str().unwrap().to_owned();
    ed.post(&format!("{}/{bid}/keep", env.changes()), json!({}))
        .await;
    // The second one was suggested for a text that is gone by now.
    let keep = format!("{}/{aid}/keep", env.changes());
    let clash = ed.post(&keep, json!({})).await;
    assert_eq!(clash.status, StatusCode::CONFLICT);
    let difference = &clash.body["differences"][0];
    assert_eq!(difference["suggested"], "A");
    assert_eq!(difference["current"], "B");
    let seen = json!({ "accept": clash.body["revision"] });
    assert_eq!(ed.post(&keep, seen).await.status, StatusCode::OK);
    let undo = ed
        .post(&format!("{}/{bid}/undo", env.changes()), json!({}))
        .await;
    assert_eq!(undo.status, StatusCode::CONFLICT);
    assert_eq!(
        pages::get(&env.pool, &env.page_id)
            .await
            .unwrap()
            .unwrap()
            .tree
            .children[0]
            .text
            .as_deref(),
        Some("A")
    );
}

#[tokio::test]
async fn record_with_keep_applies_immediately() {
    let env = env().await;
    let ed = env.authed(Role::Editor).await;
    let created = ed
        .post(
            &env.changes(),
            json!({
                "patch": [{ "op": "set", "id": env.heading_id, "prop": "text", "value": "Hi" }],
                "keep": true
            }),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED);
    assert_eq!(created.body["status"], "kept");
    assert_eq!(
        pages::get(&env.pool, &env.page_id)
            .await
            .unwrap()
            .unwrap()
            .tree
            .children[0]
            .text
            .as_deref(),
        Some("Hi")
    );
}

#[tokio::test]
async fn record_ai_with_keep_stays_proposed() {
    let env = env().await;
    let ed = env.authed(Role::Editor).await;
    let created = ed
        .post(
            &env.changes(),
            json!({
                "source": "ai",
                "patch": [{ "op": "set", "id": env.heading_id, "prop": "text", "value": "Hi" }],
                "keep": true
            }),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED);
    assert_eq!(created.body["status"], "proposed");
    assert_eq!(
        pages::get(&env.pool, &env.page_id)
            .await
            .unwrap()
            .unwrap()
            .tree
            .children[0]
            .text
            .as_deref(),
        Some("Hello")
    );
}

#[tokio::test]
async fn undo_after_version_restore_is_409() {
    let env = env().await;
    let ed = env.authed(Role::Editor).await;
    let rec = ed
        .post(&env.changes(), set_patch(&env.heading_id, "Hi"))
        .await;
    let cid = rec.body["id"].as_str().unwrap().to_owned();
    ed.post(&format!("{}/{cid}/keep", env.changes()), json!({}))
        .await;
    let saved = ed.post(&env.versions(), json!({ "name": "snap" })).await;
    let vid = saved.body["id"].as_str().unwrap().to_owned();
    // The draft says something else by now, or nothing would be replaced.
    let text = json!({ "patch": set_patch(&env.heading_id, "Later")["patch"], "keep": true });
    let later = ed.post(&env.changes(), text).await;
    assert_eq!(later.status, StatusCode::CREATED);
    let restored = ed
        .post(&format!("{}/{vid}/restore", env.versions()), json!({}))
        .await;
    assert_eq!(restored.status, StatusCode::OK);
    for id in [&cid, later.body["id"].as_str().unwrap()] {
        let undo = ed
            .post(&format!("{}/{id}/undo", env.changes()), json!({}))
            .await;
        assert_eq!(undo.status, StatusCode::CONFLICT);
    }
}

#[tokio::test]
async fn extra_props_round_trip_on_keep() {
    let env = env().await;
    let ed = env.authed(Role::Editor).await;
    let rec = ed
        .post(
            &env.changes(),
            json!({ "patch": [{ "op": "set", "id": env.heading_id, "prop": "level", "value": 2 }] }),
        )
        .await;
    assert_eq!(rec.status, StatusCode::CREATED);
    let cid = rec.body["id"].as_str().unwrap().to_owned();
    let kept = ed
        .post(&format!("{}/{cid}/keep", env.changes()), json!({}))
        .await;
    assert_eq!(kept.status, StatusCode::OK);
    let page = ed.get(&format!("/api/editor/pages/{}", env.page_id)).await;
    assert_eq!(page.status, StatusCode::OK);
    assert_eq!(
        page.body["root"]["children"][0]["children"][0]["props"]["level"],
        2
    );

    let link_id = new_id();
    let parent = pages::get(&env.pool, &env.page_id)
        .await
        .unwrap()
        .unwrap()
        .tree
        .id;
    let href = ed
        .post(
            &env.changes(),
            json!({
                "patch": [{
                    "op": "insert",
                    "parent": parent,
                    "index": 1,
                    "node": {
                        "id": link_id,
                        "kind": "link",
                        "props": { "text": "Go", "href": "https://example.com" },
                        "children": []
                    }
                }]
            }),
        )
        .await;
    assert_eq!(href.status, StatusCode::CREATED, "{}", href.body);
    let hid = href.body["id"].as_str().unwrap().to_owned();
    ed.post(&format!("{}/{hid}/keep", env.changes()), json!({}))
        .await;
    let page = ed.get(&format!("/api/editor/pages/{}", env.page_id)).await;
    let kids = page.body["root"]["children"][0]["children"]
        .as_array()
        .unwrap();
    let link = kids.iter().find(|n| n["id"] == link_id).unwrap();
    assert_eq!(link["props"]["href"], "https://example.com");

    let img_id = new_id();
    let img = ed
        .post(
            &env.changes(),
            json!({
                "patch": [{
                    "op": "insert",
                    "parent": parent,
                    "index": 2,
                    "node": {
                        "id": img_id,
                        "kind": "image",
                        "props": { "src": "/media/photo.jpg", "alt": "A photo" },
                        "children": []
                    }
                }]
            }),
        )
        .await;
    assert_eq!(img.status, StatusCode::CREATED, "{}", img.body);
    let iid = img.body["id"].as_str().unwrap().to_owned();
    ed.post(&format!("{}/{iid}/keep", env.changes()), json!({}))
        .await;
    let page = ed.get(&format!("/api/editor/pages/{}", env.page_id)).await;
    let kids = page.body["root"]["children"][0]["children"]
        .as_array()
        .unwrap();
    let image = kids.iter().find(|n| n["id"] == img_id).unwrap();
    assert_eq!(image["props"]["src"], "/media/photo.jpg");
    assert_eq!(image["props"]["alt"], "A photo");

    let bad = ed
        .post(
            &env.changes(),
            json!({ "patch": [{ "op": "set", "id": env.heading_id, "prop": "href", "value": "javascript:alert(1)" }] }),
        )
        .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn a_refused_change_says_what_is_wrong() {
    let env = env().await;
    let ed = env.authed(Role::Editor).await;
    let id = &env.heading_id;
    for (op, message) in [
        (
            json!({ "op": "set", "id": id, "prop": "collection", "value": "posts" }),
            "invalid prop name",
        ),
        (
            json!({ "op": "set_style", "id": id, "prop": "mobile:nonsense", "value": "1px" }),
            "invalid prop name",
        ),
        (
            json!({ "op": "set_binding", "id": id, "binding": { "collection": "Not a slug" } }),
            "invalid collection binding",
        ),
        (json!({ "op": "remove", "id": new_id() }), "node not found"),
    ] {
        let res = ed.post(&env.changes(), json!({ "patch": [op] })).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.body);
        assert_eq!(res.body["field"], "patch");
        assert_eq!(res.body["message"], message);
    }
}

#[tokio::test]
async fn delete_version_auth_csrf_isolation_and_frees_slot() {
    let env = env().await;
    let anon = env
        .app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri(format!("{}/x", env.versions()))
                .header(header::HOST, "localhost:4848")
                .header(header::ORIGIN, "http://localhost:4848")
                .header(header::COOKIE, &env.csrf_cookie)
                .header("x-csrf-token", &env.csrf)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(anon.status(), StatusCode::UNAUTHORIZED);

    let viewer = env.authed(Role::Viewer).await;
    let saved_owner = env.authed(Role::Owner).await;
    let saved = saved_owner
        .post(&env.versions(), json!({ "name": "keep" }))
        .await;
    let vid = saved.body["id"].as_str().unwrap().to_owned();
    let forbidden = viewer.delete(&format!("{}/{vid}", env.versions())).await;
    assert_eq!(forbidden.status, StatusCode::FORBIDDEN);

    let ed = env.authed(Role::Editor).await;
    let no_csrf = ed
        .call_csrf(
            Method::DELETE,
            &format!("{}/{vid}", env.versions()),
            None,
            false,
        )
        .await;
    assert_eq!(no_csrf.status, StatusCode::FORBIDDEN);

    let other = pages::create(
        &env.pool,
        Page {
            id: new_id(),
            site_id: env.site_id.clone(),
            slug: "other".into(),
            title: "Other".into(),
            tree: tree(&new_id()),
            seo: Map::new(),
            updated_at: 0,
        },
    )
    .await
    .unwrap();
    let cross = ed
        .delete(&format!(
            "/api/editor/sites/{}/pages/{}/versions/{vid}",
            env.site_id, other.id
        ))
        .await;
    assert_eq!(cross.status, StatusCode::NOT_FOUND);

    let gone = ed.delete(&format!("{}/{vid}", env.versions())).await;
    assert_eq!(gone.status, StatusCode::OK);
    let listed = ed.get(&env.versions()).await;
    assert_eq!(listed.body["versions"].as_array().unwrap().len(), 0);
    let audit = gesso_db::audit::recent(&env.pool, 10).await.unwrap();
    assert!(audit.iter().any(|e| e.event == "version_delete"));
}

#[tokio::test]
async fn change_mutations_write_audit_with_ip() {
    let env = env().await;
    let ed = env.authed(Role::Editor).await;
    let rec = ed
        .post(&env.changes(), set_patch(&env.heading_id, "Hi"))
        .await;
    let id = rec.body["id"].as_str().unwrap().to_owned();
    ed.post(&format!("{}/{id}/keep", env.changes()), json!({}))
        .await;
    ed.post(&format!("{}/{id}/undo", env.changes()), json!({}))
        .await;
    let audit = gesso_db::audit::recent(&env.pool, 20).await.unwrap();
    for event in ["change_record", "change_keep", "change_undo"] {
        assert!(
            audit.iter().any(|e| e.event == event && e.ip.is_some()),
            "missing {event}"
        );
    }
}

/// A `posts` collection with a title and a cover, two published items and a draft.
async fn posts(env: &Env) {
    use gesso_core::content::{Collection, Field, FieldType, Item, ItemStatus};
    let id = new_id();
    let field = |key: &str, field_type, position| Field {
        id: new_id(),
        collection_id: id.clone(),
        name: key.into(),
        key: key.into(),
        field_type,
        required: false,
        position,
        ..Field::default()
    };
    gesso_db::collections::create_with_fields(
        &env.pool,
        &Collection {
            id: id.clone(),
            site_id: env.site_id.clone(),
            name: "Posts".into(),
            slug: "posts".into(),
            ..Collection::default()
        },
        &[
            field("title", FieldType::Text, 0),
            field("body", FieldType::RichText, 1),
        ],
    )
    .await
    .unwrap();
    for (slug, status) in [
        ("alpha", ItemStatus::Published),
        ("beta", ItemStatus::Published),
        ("gamma", ItemStatus::Draft),
    ] {
        let data =
            json!({ "title": format!("Post {slug}"), "body": "<p>Hi<script>x</script></p>" });
        gesso_db::items::create(
            &env.pool,
            Item {
                id: new_id(),
                collection_id: id.clone(),
                slug: slug.into(),
                status,
                data: data.as_object().unwrap().clone(),
                updated_at: 0,
                ..Item::default()
            },
        )
        .await
        .unwrap();
    }
}

fn list_patch(parent: &str, list: &str) -> Value {
    json!({ "patch": [{
        "op": "insert", "parent": parent, "index": 1,
        "node": {
            "id": list, "kind": "collection-list", "props": {},
            "binding": { "collection": "posts", "list": { "limit": 1 } },
            "style": { "display": "flex", "mobile:flex-direction": "column" },
            "children": [{
                "id": new_id(), "kind": "heading", "props": { "text": "Title", "level": 3 },
                "binding": { "collection": "posts", "field": "title" },
                "children": []
            }]
        }
    }] })
}

#[tokio::test]
async fn undoing_a_removed_list_brings_its_items_back() {
    let env = env().await;
    posts(&env).await;
    let ed = env.authed(Role::Editor).await;
    let page_url = format!("/api/editor/pages/{}", env.page_id);
    let stored = pages::get(&env.pool, &env.page_id).await.unwrap().unwrap();
    let list = new_id();
    let keep = |change: Reply| {
        assert_eq!(change.status, StatusCode::CREATED, "{}", change.body);
        format!("{}/{}", env.changes(), change.body["id"].as_str().unwrap())
    };

    let inserted = keep(
        ed.post(&env.changes(), list_patch(&stored.tree.id, &list))
            .await,
    );
    let kept = ed.post(&format!("{inserted}/keep"), json!({})).await;
    assert_eq!(kept.status, StatusCode::OK, "{}", kept.body);
    let before = ed.get(&page_url).await.body["root"].clone();
    let node = &before["children"][0]["children"][1];
    assert_eq!(
        node["binding"],
        json!({ "collection": "posts", "list": { "limit": 1 } })
    );
    assert_eq!(node["children"][0]["binding"]["field"], "title");
    assert_eq!(node["style"]["mobile:flex-direction"], "column");

    let removed = keep(
        ed.post(
            &env.changes(),
            json!({ "patch": [{ "op": "remove", "id": list }] }),
        )
        .await,
    );
    ed.post(&format!("{removed}/keep"), json!({})).await;
    let undone = ed.post(&format!("{removed}/undo"), json!({})).await;
    assert_eq!(undone.status, StatusCode::OK, "{}", undone.body);
    assert_eq!(ed.get(&page_url).await.body["root"], before);

    // A saved version holds the same: the items and the styles per device.
    let version = ed.post(&env.versions(), json!({ "name": "v1" })).await;
    let version = format!(
        "{}/{}",
        env.versions(),
        version.body["id"].as_str().unwrap()
    );
    let style = |value: &str| {
        json!({ "keep": true, "patch": [{ "op": "set_style", "id": list,
            "prop": "mobile:flex-direction", "value": value }] })
    };
    let restyled = ed.post(&env.changes(), style("row")).await;
    assert_eq!(restyled.status, StatusCode::CREATED, "{}", restyled.body);
    let remove = json!({ "keep": true, "patch": [{ "op": "remove", "id": list }] });
    ed.post(&env.changes(), remove).await;
    assert_eq!(ed.get(&version).await.body["root"], before);
    let restored = ed.post(&format!("{version}/restore"), json!({})).await;
    assert_eq!(restored.status, StatusCode::OK, "{}", restored.body);
    assert_eq!(ed.get(&page_url).await.body["root"], before);
}

#[tokio::test]
async fn canvas_data_is_what_publishing_shows() {
    let env = env().await;
    posts(&env).await;
    let appearance = json!({
        "revision": 1,
        "components": [{
            "name": "Banner", "placement": "header",
            "node": { "id": "b1", "kind": "text", "props": { "text": "Sale" }, "children": [] }
        }, {
            "name": "Foot", "placement": "footer",
            "node": { "id": "f1", "kind": "text", "props": { "text": "Bye" },
                      "style": { "color": "#ff0000" }, "children": [] }
        }, {
            "name": "Latest", "placement": "footer",
            "node": { "id": "l1", "kind": "collection-list", "props": {},
                      "binding": { "collection": "posts" }, "children": [
                { "id": "t1", "kind": "text", "props": { "text": "" }, "children": [],
                  "binding": { "collection": "posts", "field": "body" } }
            ] }
        }],
        "links": [{ "label": "Home", "href": "/", "depth": 0 }],
        "theme": { "font": "serif", "ink": "#111111", "paper": "#fafafa", "spacing": 24 },
        "webfont_url": "https://fonts.bunny.net/css?family=inter", "webfont_family": "Inter"
    });
    sqlx::query("INSERT INTO site_appearance(site_id,revision,document) VALUES(?,1,?)")
        .bind(&env.site_id)
        .bind(appearance.to_string())
        .execute(&env.pool)
        .await
        .unwrap();
    let url = format!("/api/editor/pages/{}/canvas", env.page_id);
    let ed = env.authed(Role::Viewer).await;
    let got = ed.get(&url).await;
    assert_eq!(got.status, StatusCode::OK, "{}", got.body);
    let body = &got.body;
    assert_eq!(body["root"]["background-color"], "#fafafa");
    assert_eq!(body["root"]["padding"], "24px");
    assert!(body["root"]["font-family"]
        .as_str()
        .unwrap()
        .contains("Inter"));
    assert_eq!(body["webfont"], "https://fonts.bunny.net/css?family=inter");
    let regions = |key: &str| -> Vec<String> {
        body[key]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["region"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(regions("before"), ["header", "nav"]);
    assert_eq!(regions("after"), ["footer", "footer"]);
    assert_eq!(body["before"][0]["node"]["props"]["text"], "Sale");
    assert_eq!(body["after"][0]["node"]["style"]["color"], "#ff0000");
    // Drafts stay out, and rich text is cleaned.
    let row = json!({ "t1": { "text": "<p>Hi</p>", "rich": true, "hidden": false } });
    let mut live: Vec<String> =
        sqlx::query_scalar("SELECT id FROM items WHERE published_at NOT NULL")
            .fetch_all(&env.pool)
            .await
            .unwrap();
    // Each row says whose it is, so that a click can lead there.
    let items = body["after"][1]["nodes"]["l1"]["items"].clone();
    let mut named: Vec<String> = serde_json::from_value(items.clone()).unwrap();
    named.sort();
    live.sort();
    assert_eq!(named, live);
    let list = json!({ "l1": { "rows": [row, row], "total": 2, "items": items } });
    assert_eq!(body["after"][1]["nodes"], list);
    assert_eq!(body["after"][0]["nodes"], Value::Null);

    // A site made by this version has its header and footer drawn by Gesso.
    sqlx::query(
        "UPDATE site_appearance SET document = json_set(document, '$.look', 1, '$.footer',
            json('{\"text\":\"Lisbon\"}'))",
    )
    .execute(&env.pool)
    .await
    .unwrap();
    let new = ed.get(&url).await.body;
    let menu = new["before"][1].clone();
    assert_eq!(
        (&menu["region"], &menu["node"]),
        (&json!("site-header"), &Value::Null)
    );
    let html = menu["html"].as_str().unwrap();
    assert!(html.starts_with("<header class=\"site-header\">"), "{html}");
    assert!(html.contains(">Home</a>"), "{html}");
    assert!(new["after"][2]["html"].as_str().unwrap().contains("Lisbon"));
    let css = new["extras"]["css"].as_str().unwrap();
    assert!(css.contains("--site-paper:#fafafa") && css.contains(".site-footer"));
    let missing = ed
        .get(&format!("/api/editor/pages/{}/canvas", new_id()))
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
}

fn save(id: &str, prop: &str, value: Value, seen: Value) -> Value {
    let mut body =
        json!({ "keep": true, "patch": [{ "op": "set", "id": id, "prop": prop, "value": value }] });
    body.as_object_mut()
        .unwrap()
        .extend(seen.as_object().unwrap().clone());
    body
}

async fn heading(env: &Env) -> Node {
    let page = pages::get(&env.pool, &env.page_id).await.unwrap().unwrap();
    page.tree.children[0].clone()
}

#[tokio::test]
async fn a_batch_sent_twice_is_saved_once() {
    let env = env().await;
    let ed = env.authed(Role::Editor).await;
    let body = save(
        &env.heading_id,
        "text",
        json!("Hi"),
        json!({ "base": 1, "client": "tab", "batch": "b1" }),
    );
    let first = ed.post(&env.changes(), body.clone()).await;
    assert_eq!(first.status, StatusCode::CREATED);
    assert_eq!(first.body["revision"], 2);
    assert_eq!(first.body["behind"], false);
    // The reply was lost, someone else edited, then the editor retries.
    let other = env.authed(Role::Editor).await;
    other
        .post(
            &env.changes(),
            save(&env.heading_id, "text", json!("Theirs"), json!({})),
        )
        .await;
    let again = ed.post(&env.changes(), body).await;
    assert_eq!(again.status, StatusCode::OK);
    assert_eq!(again.body["repeated"], true);
    assert_eq!(again.body["id"], first.body["id"]);
    assert_eq!(again.body["revision"], 2);
    assert_eq!(again.body["behind"], true);
    assert_eq!(heading(&env).await.text.as_deref(), Some("Theirs"));
}

#[tokio::test]
async fn edits_from_two_people_combine_and_real_conflicts_are_409() {
    let env = env().await;
    let ann = env.authed(Role::Editor).await;
    let bob = env.authed(Role::Editor).await;
    let ann_seen = json!({ "base": 1, "client": "ann" });
    let bob_seen = json!({ "base": 1, "client": "bob" });
    let saved = ann
        .post(
            &env.changes(),
            save(&env.heading_id, "text", json!("Ann"), ann_seen),
        )
        .await;
    assert_eq!(saved.status, StatusCode::CREATED);

    // A different field on the same block: both survive.
    let level = bob
        .post(
            &env.changes(),
            save(&env.heading_id, "level", json!(3), bob_seen.clone()),
        )
        .await;
    assert_eq!(level.status, StatusCode::CREATED);
    assert_eq!(level.body["behind"], true);
    assert_eq!(heading(&env).await.text.as_deref(), Some("Ann"));

    // The same field: nothing is written and Bob is told what is there now.
    let mine = save(&env.heading_id, "text", json!("Bob"), bob_seen);
    let clash = bob.post(&env.changes(), mine.clone()).await;
    assert_eq!(clash.status, StatusCode::CONFLICT);
    assert_eq!(clash.body["error"], "conflict");
    assert_eq!(clash.body["revision"], 3);
    assert_eq!(clash.body["by"]["you"], false);
    let name = clash.body["by"]["name"].as_str().unwrap();
    assert!(name.starts_with("editor-"));
    assert_eq!(clash.body["message"], format!("{name} changed this page."));
    assert_eq!(
        clash.body["overlaps"],
        json!([{ "node": env.heading_id, "field": "text", "gone": false }])
    );
    assert_eq!(clash.body["page"]["revision"], 3);
    assert_eq!(
        clash.body["page"]["root"]["children"][0]["children"][0]["props"]["text"],
        "Ann"
    );
    assert_eq!(heading(&env).await.text.as_deref(), Some("Ann"));

    // Only an explicit choice overwrites, and only what Bob was shown.
    let mut keep = mine;
    keep["accept"] = clash.body["revision"].clone();
    let kept = bob.post(&env.changes(), keep).await;
    assert_eq!(kept.status, StatusCode::CREATED);
    assert_eq!(heading(&env).await.text.as_deref(), Some("Bob"));
}

#[tokio::test]
async fn save_ids_are_checked() {
    let env = env().await;
    let ed = env.authed(Role::Editor).await;
    for seen in [
        json!({ "batch": "" }),
        json!({ "client": "a b" }),
        json!({ "batch": "x".repeat(65) }),
    ] {
        let bad = ed
            .post(
                &env.changes(),
                save(&env.heading_id, "text", json!("x"), seen),
            )
            .await;
        assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
    }
    assert_eq!(heading(&env).await.text.as_deref(), Some("Hello"));
}

#[tokio::test]
async fn renaming_a_page_never_drops_an_edit_saved_at_the_same_time() {
    let env = env().await;
    let ed = env.authed(Role::Editor).await;
    let page = format!("/api/editor/pages/{}", env.page_id);
    let changes = env.changes();
    for i in 0..40 {
        let text = format!("Edit {i}");
        let edit = ed.post(
            &changes,
            save(&env.heading_id, "text", json!(text), json!({})),
        );
        let rename = ed.call(
            Method::PATCH,
            &page,
            Some(json!({ "title": format!("Title {i}") })),
        );
        let (edit, rename) = tokio::join!(edit, rename);
        assert_eq!(edit.status, StatusCode::CREATED);
        assert_eq!(rename.status, StatusCode::OK);
        assert_eq!(heading(&env).await.text.as_deref(), Some(text.as_str()));
    }
}

#[tokio::test]
async fn restore_and_publish_stop_when_someone_else_wrote_since() {
    let env = env().await;
    let ann = env.authed(Role::Editor).await;
    let bob = env.authed(Role::Editor).await;
    let version = ann.post(&env.versions(), json!({ "name": "v1" })).await;
    let restore = format!(
        "{}/{}/restore",
        env.versions(),
        version.body["id"].as_str().unwrap()
    );
    bob.post(
        &env.changes(),
        save(
            &env.heading_id,
            "text",
            json!("Bob"),
            json!({ "base": 1, "client": "bob" }),
        ),
    )
    .await;
    let seen = json!({ "base": 1, "client": "ann" });
    let stop = ann.post(&restore, seen.clone()).await;
    assert_eq!(stop.status, StatusCode::CONFLICT);
    assert_eq!(heading(&env).await.text.as_deref(), Some("Bob"));

    let publish = format!("/api/editor/pages/{}/publish", env.page_id);
    let stop = ann.post(&publish, json!({ "revision": 1 })).await;
    assert_eq!(stop.status, StatusCode::CONFLICT);
    assert_eq!(stop.body["page"]["revision"], 2);
    let live = gesso_db::published::page_published_at(&env.pool, &env.page_id)
        .await
        .unwrap();
    assert_eq!(live, None);
    // A window that only got to know the new number has not shown Bob's text.
    let sent = ann.post(&publish, json!({ "revision": 2 })).await;
    assert_eq!(sent.body["error"], "look_first");
    let checks = format!("/api/editor/pages/{}/checks", env.page_id);
    let token = ann.get(&checks).await.body["seen"].clone();
    let sent = ann
        .post(&publish, json!({ "revision": 2, "seen": token }))
        .await;
    assert_eq!(sent.status, StatusCode::OK);
    assert_eq!(
        ann.post(&publish, json!({ "revison": 2 })).await.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );

    let mut seen = seen;
    seen["accept"] = json!(2);
    let done = ann.post(&restore, seen).await;
    assert_eq!(done.status, StatusCode::OK);
    assert_eq!(done.body["revision"], 3);
    assert_eq!(done.body["hasUnpublishedEdits"], true);
    assert_eq!(heading(&env).await.text.as_deref(), Some("Hello"));
}

#[tokio::test]
async fn presence_shows_the_revision_and_who_else_is_here() {
    let env = env().await;
    let ann = env.authed(Role::Editor).await;
    let bob = env.authed(Role::Viewer).await;
    let url = |tab: &str| format!("/api/editor/pages/{}/presence?client={tab}", env.page_id);
    let alone = ann.get(&url("ann")).await;
    assert_eq!(alone.status, StatusCode::OK);
    assert_eq!(alone.body["revision"], 1);
    assert_eq!(alone.body["people"], json!([]));
    assert_eq!(alone.body["editedBy"], Value::Null);
    ann.post(
        &env.changes(),
        save(
            &env.heading_id,
            "text",
            json!("Hi"),
            json!({ "base": 1, "client": "ann" }),
        ),
    )
    .await;
    let seen = bob.get(&url("bob")).await;
    assert_eq!(seen.body["revision"], 2);
    assert_eq!(seen.body["editedBy"]["you"], false);
    assert_eq!(seen.body["people"][0]["you"], false);
    assert_ne!(seen.body["user"], alone.body["user"]);
    assert_eq!(
        ann.get(&url("ann")).await.body["people"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    bob.get(&format!("{}&leaving=true", url("bob"))).await;
    assert_eq!(ann.get(&url("ann")).await.body["people"], json!([]));
    assert_eq!(ann.get(&url("a%20b")).await.status, StatusCode::BAD_REQUEST);
    let missing = format!("/api/editor/pages/{}/presence?client=a", new_id());
    assert_eq!(ann.get(&missing).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn two_people_editing_different_fields_of_an_item_both_keep_their_edit() {
    let env = env().await;
    let ed = env.authed(Role::Editor).await;
    let collections = format!("/api/editor/sites/{}/collections", env.site_id);
    let posts = ed
        .post(&collections, json!({ "name": "Posts", "slug": "posts" }))
        .await;
    let posts = format!(
        "/api/editor/collections/{}",
        posts.body["id"].as_str().unwrap()
    );
    let field = ed
        .post(
            &format!("{posts}/fields"),
            json!({ "name": "Intro", "key": "intro" }),
        )
        .await;
    assert_eq!(field.status, StatusCode::CREATED);
    let item = ed
        .post(
            &format!("{posts}/items"),
            json!({ "slug": "one", "data": { "title": "One", "intro": "Start" } }),
        )
        .await;
    let id = item.body["id"].as_str().unwrap().to_owned();
    let item = format!("/api/editor/items/{id}");
    let set = |prop: &str, i: usize| {
        let value = format!("{prop} {i}");
        ed.call(
            Method::PATCH,
            &item,
            Some(json!({ "patch": [{ "op": "set", "id": id, "prop": prop, "value": value }] })),
        )
    };
    for i in 0..30 {
        let (a, b) = tokio::join!(set("title", i), set("intro", i));
        assert_eq!((a.status, b.status), (StatusCode::OK, StatusCode::OK));
        let now = ed.get(&item).await.body;
        assert_eq!(now["data"]["title"], format!("title {i}"));
        assert_eq!(now["data"]["intro"], format!("intro {i}"));
    }
}
