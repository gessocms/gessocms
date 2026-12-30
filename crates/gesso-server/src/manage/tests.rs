use super::{listed, BASE, ROUTES};
use crate::testkit::{App, Person, Reply, SITE};
use axum::body::Body;
use axum::http::{header, Method, Request};
use gesso_core::scopes::Scope;
use serde_json::{json, Value};

/// A program with a key.
pub(crate) struct Program<'a> {
    pub app: &'a App,
    pub key: String,
}

const ALL: [&str; 11] = [
    "content:read",
    "content:write",
    "content:publish",
    "media:read",
    "media:write",
    "schema:read",
    "schema:write",
    "forms:read",
    "site:read",
    "site:write",
    "site:design",
];

/// The rest of what a request says about itself.
type Head<'a> = &'a [(&'static str, &'a str)];

impl<'a> Program<'a> {
    pub async fn of(app: &'a App, person: &Person, scopes: &[&str]) -> Self {
        Self::with(app, person, json!({ "name": "Build", "scopes": scopes })).await
    }

    async fn with(app: &'a App, person: &Person, body: Value) -> Self {
        let made = person.post("/api-keys", body).await.expect(201).json();
        let key = made["key"].as_str().unwrap().to_owned();
        Self { app, key }
    }

    pub async fn ask(&self, method: Method, path: &str, body: Value, head: Head<'_>) -> Reply {
        let mut request = Request::builder()
            .method(method.clone())
            .uri(format!("{BASE}{path}"))
            .header(header::HOST, "studio.test")
            .header(header::AUTHORIZATION, format!("Bearer {}", self.key));
        for (name, value) in head {
            request = request.header(*name, *value);
        }
        let body = match body {
            Value::Null => Body::empty(),
            body => {
                request = request.header(header::CONTENT_TYPE, "application/json");
                Body::from(body.to_string())
            }
        };
        let template = super::openapi::template(path);
        let reply = self.app.send(request.body(body).unwrap()).await;
        super::openapi::is_described(&method, template, &reply);
        reply
    }

    pub async fn get(&self, path: &str) -> Reply {
        self.ask(Method::GET, path, Value::Null, &[]).await
    }

    pub async fn post(&self, path: &str, body: Value) -> Reply {
        self.ask(Method::POST, path, body, &[]).await
    }

    async fn publish_now(&self, path: &str) {
        let reply = self.post(&format!("{path}/publish"), json!({})).await;
        reply.expect(200);
    }

    async fn patch(&self, path: &str, body: Value) -> Reply {
        self.ask(Method::PATCH, path, body, &[]).await
    }

    pub async fn upload(&self, name: &str, shade: u8) -> Reply {
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_pixel(40, 40, image::Rgb([shade; 3]))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let mut body = format!(
            "--cut\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\nContent-Type: image/png\r\n\r\n"
        )
        .into_bytes();
        body.extend(png.into_inner());
        body.extend(b"\r\n--cut--\r\n");
        let request = Request::post(format!("{BASE}/media"))
            .header(header::AUTHORIZATION, format!("Bearer {}", self.key))
            .header(header::CONTENT_TYPE, "multipart/form-data; boundary=cut")
            .header(header::CONTENT_LENGTH, body.len())
            .body(Body::from(body));
        let reply = self.app.send(request.unwrap()).await;
        super::openapi::is_described(&Method::POST, Some("/media"), &reply);
        reply
    }
}

#[track_caller]
fn refused(reply: Reply, status: u16, code: &str) -> Value {
    let reply = reply.expect(status);
    assert_eq!(
        reply.headers[header::CONTENT_TYPE],
        "application/problem+json"
    );
    let body = reply.json();
    assert_eq!(body["code"], code, "{body}");
    assert_eq!(body["status"], status);
    assert!(body["detail"].is_string() && body["title"].is_string());
    body
}

fn tag(reply: &Reply) -> String {
    reply.headers[header::ETAG].to_str().unwrap().to_owned()
}

pub(super) async fn posts(program: &Program<'_>) {
    let body = json!({ "name": "Posts", "singularName": "Post", "route": "blog" });
    program.post("/collections", body).await.expect(201);
    for field in [
        json!({ "name": "Price", "type": "number" }),
        json!({ "name": "Text", "key": "text", "type": "longtext" }),
    ] {
        let path = "/collections/posts/fields";
        program.post(path, field).await.expect(201);
    }
}

#[tokio::test]
async fn a_post_goes_from_nothing_to_the_site_and_away_again() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let program = Program::of(&app, &owner, &ALL).await;
    posts(&program).await;

    let items = "/collections/posts/items";
    let body = json!({ "data": { "title": "First", "price": 3 }, "seo": { "socialTitle": "One" } });
    let made = program.post(items, body).await.expect(201);
    let first = made.json()["data"].clone();
    assert_eq!(first["slug"], "first");
    assert_eq!(first["state"], "draft");
    assert_eq!(first["seo"]["socialTitle"], "One");

    // What is not named stays, and `null` empties.
    let change = json!({ "data": { "text": "Words", "price": null } });
    let path = format!("{items}/first");
    let changed = program.patch(&path, change).await.expect(200).json();
    assert_eq!(
        changed["data"]["data"],
        json!({ "title": "First", "text": "Words" })
    );

    let checks = program.get(&format!("{path}/checks")).await.expect(200);
    let seen = checks.json()["data"]["seen"].clone();
    let publish = format!("{path}/publish");
    let live = program.post(&publish, json!({ "seen": seen })).await;
    let live = live.expect(200).json()["data"].clone();
    assert_eq!(live["state"], "published");
    assert!(live["publishedAt"].is_i64());

    let list = program
        .get(&format!("{items}?state=live"))
        .await
        .expect(200);
    let list = list.json();
    assert_eq!(list["page"]["total"], 1);
    assert_eq!(list["data"][0]["data"]["text"], "Words");

    let versions = program.get(&format!("{path}/versions")).await.expect(200);
    assert_eq!(versions.json()["data"][0]["kind"], "published");

    let gone = program
        .post(&format!("{path}/unpublish"), Value::Null)
        .await;
    assert_eq!(gone.expect(200).json()["data"]["state"], "draft");
    let delete = Method::DELETE;
    program
        .ask(delete, &path, Value::Null, &[])
        .await
        .expect(204);
    refused(program.get(&path).await, 404, "not_found");
    let back = program.post(&format!("{path}/restore"), Value::Null).await;
    assert_eq!(back.expect(200).json()["data"]["title"], "First");

    // The log says who, and through what.
    let via: Vec<(String, Option<String>)> =
        sqlx::query_as("SELECT u.name, a.via FROM audit_log a JOIN users u ON u.id = a.actor WHERE a.event LIKE 'item.%'")
            .fetch_all(&app.pool)
            .await
            .unwrap();
    assert!(via.len() >= 5, "{via:?}");
    for (person, via) in via {
        assert_eq!((person.as_str(), via.as_deref()), ("olga", Some("Build")));
    }
}

#[tokio::test]
async fn a_page_is_written_block_by_block_and_as_a_whole() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let program = Program::of(&app, &owner, &ALL).await;
    let made = program
        .post("/pages", json!({ "title": "About us", "slug": "about" }))
        .await;
    let made = made.expect(201);
    let first = tag(&made);
    let page = made.json()["data"].clone();
    let root = page["content"]["id"].as_str().unwrap();
    assert_eq!(page["id"], root);

    let node = json!({ "kind": "heading", "props": { "text": "Hello" } });
    let insert =
        json!({ "changes": [{ "op": "insert", "parent": root, "index": 0, "node": node }] });
    let head = [("if-match", first.as_str())];
    let patch = Method::PATCH;
    let changed = program.ask(patch.clone(), "/pages/about", insert.clone(), &head);
    let changed = changed.await.expect(200);
    assert_ne!(tag(&changed), first);
    let changed = changed.json();
    let heading = &changed["data"]["content"]["children"][0];
    assert_eq!(heading["props"]["text"], "Hello");
    // Somebody else was faster.
    let late = program
        .ask(patch.clone(), "/pages/about", insert, &head)
        .await;
    let late = refused(late, 412, "changed");
    assert!(late["revision"].is_i64());

    // Without an id a block is new.
    let whole = json!({ "content": { "kind": "page", "children": [
        { "id": heading["id"], "kind": "heading", "props": { "text": "Hello again" } },
        { "kind": "text", "props": { "text": "New" } },
    ] } });
    let whole = program
        .patch("/pages/about", whole)
        .await
        .expect(200)
        .json();
    let blocks = whole["data"]["content"]["children"].as_array().unwrap();
    assert_eq!(blocks.len(), 2);
    assert_eq!(blocks[0]["props"]["text"], "Hello again");
    assert_eq!(blocks[0]["id"], heading["id"]);
    assert_eq!(blocks[1]["props"]["text"], "New");

    let seo = json!({ "seo": { "description": "Who we are", "noindex": true } });
    let seo = program.patch("/pages/about", seo).await.expect(200).json();
    assert_eq!(seo["data"]["seo"]["description"], "Who we are");
    let wrong = json!({ "seo": { "descripton": "x" } });
    let wrong = refused(
        program.patch("/pages/about", wrong).await,
        422,
        "validation",
    );
    assert_eq!(wrong["field"], "seo");

    let moved = json!({ "title": "About", "slug": "about/us" });
    program.patch("/pages/about", moved).await.expect(200);
    let page = program.get("/pages/about%2Fus").await.expect(200).json();
    assert_eq!(page["data"]["title"], "About");
    let two = json!({ "title": "X", "seo": {} });
    refused(
        program.patch("/pages/about%2Fus", two).await,
        422,
        "validation",
    );

    let live = program.post("/pages/about%2Fus/publish", json!({})).await;
    assert_eq!(live.expect(200).json()["data"]["state"], "published");
    let list = program.get("/pages?limit=1").await.expect(200).json();
    assert_eq!(list["data"][0]["slug"], "about/us");
    assert_eq!(list["data"][0]["state"], "published");

    let at = json!({ "at": "2099-01-01T00:00:00Z" });
    let later = program.patch("/pages/about%2Fus", json!({ "title": "Later" }));
    later.await.expect(200);
    let plan = "/pages/about%2Fus/schedule";
    let planned = program.ask(Method::PUT, plan, at, &[]).await.expect(200);
    let planned = planned.json();
    assert!(planned["data"]["scheduledFor"]
        .as_str()
        .unwrap()
        .starts_with("2099"));
    let end = program.ask(Method::DELETE, plan, Value::Null, &[]).await;
    end.expect(204);
}

#[tokio::test]
async fn a_key_does_what_it_was_given_and_no_more() {
    let app = App::with(|config| config.rate_limit_burst = 10_000).await;
    let owner = app.person("olga", "owner").await;
    let all = Program::of(&app, &owner, &ALL).await;
    posts(&all).await;
    let items = "/collections/posts/items";
    let first = json!({ "data": { "title": "First" } });
    all.post(items, first.clone()).await.expect(201);

    // Every address asks for its scope before anything else.
    for route in ROUTES {
        let Some(scope) = route.scope else { continue };
        let others: Vec<&str> = ALL
            .into_iter()
            .filter(|name| *name != scope.as_str())
            .collect();
        let program = Program::of(&app, &owner, &others).await;
        let path = route
            .path
            .replace("{collection}", "posts")
            .replace("{item}", "first");
        let reply = program
            .ask(route.method.clone(), &path, Value::Null, &[])
            .await;
        let body = refused(reply, 403, "scope");
        assert_eq!(body["scope"], scope.as_str(), "{}", route.path);
        end(&owner).await;
    }

    // What is online leaves it only with the right to publish.
    let writer = Program::of(&app, &owner, &["content:read", "content:write"]).await;
    let path = format!("{items}/first");
    all.post(&format!("{path}/publish"), json!({}))
        .await
        .expect(200);
    let online = writer.ask(Method::DELETE, &path, Value::Null, &[]).await;
    refused(online, 403, "forbidden");

    // Less for the person is less for the key, at once.
    sqlx::query("UPDATE users SET role = 'contributor' WHERE name = 'olga'")
        .execute(&app.pool)
        .await
        .unwrap();
    let publish = all.post(&format!("{path}/publish"), json!({})).await;
    refused(publish, 403, "scope");
    let me = all.get("").await.expect(200).json();
    let may = me["data"]["scopes"].as_array().unwrap();
    assert!(
        may.contains(&json!("content:write")) && !may.contains(&json!("content:publish")),
        "{may:?}"
    );
}

/// End every key but the first.
async fn end(owner: &Person) {
    let keys = owner.get("/api-keys").await.expect(200).json();
    let mut keys = keys["keys"].as_array().unwrap().clone();
    keys.pop();
    for key in keys {
        let id = key["id"].as_str().unwrap();
        owner.delete(&format!("/connect/{id}")).await.expect(204);
    }
}

#[tokio::test]
async fn a_key_for_one_collection_sees_nothing_of_the_rest() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let all = Program::of(&app, &owner, &ALL).await;
    posts(&all).await;
    let people = json!({ "name": "People" });
    let people = all.post("/collections", people).await.expect(201).json();
    let people = people["data"]["id"].as_str().unwrap();
    let post = json!({ "data": { "title": "First" } });
    let post = all.post("/collections/posts/items", post).await;
    let post = post.expect(201).json()["data"]["id"].clone();
    let post = post.as_str().unwrap();

    let scopes = ["content:read", "content:write", "schema:read"];
    let body = json!({ "name": "People", "scopes": scopes, "collections": [people] });
    let some = Program::with(&app, &owner, body).await;
    let ada = json!({ "data": { "title": "Ada" } });
    let ada = some.post("/collections/people/items", ada).await;
    ada.expect(201);
    let known = some.get("/collections").await.expect(200).json();
    assert_eq!(known["data"].as_array().unwrap().len(), 1);
    for path in [
        "/collections/posts".to_owned(),
        "/collections/posts/items".to_owned(),
        format!("/collections/posts/items/{post}"),
        // The item is not in the collection the key is for.
        format!("/collections/people/items/{post}"),
    ] {
        refused(some.get(&path).await, 404, "not_found");
    }
    refused(some.get("/pages").await, 403, "scope");

    let whole = json!({ "name": "X", "scopes": ["site:read"], "collections": [people] });
    let whole = owner.post("/api-keys", whole).await.expect(422).json();
    assert_eq!(whole["field"], "scopes");
}

#[tokio::test]
async fn nobody_gives_away_more_than_they_have() {
    let app = App::new().await;
    let writer = app.person("wim", "contributor").await;
    let body = json!({ "name": "X", "scopes": ["content:publish"] });
    let no = writer.post("/api-keys", body).await.expect(422).json();
    assert_eq!(no["field"], "scopes");
    let body = json!({ "name": "X", "scopes": ["content:read", "content:write"] });
    writer.post("/api-keys", body).await.expect(201);
    let shown = writer.get("/api-keys").await.expect(200);
    assert_eq!(shown.json()["keys"][0]["mine"], true);
    assert!(!shown.text.contains("gso_"), "a key is shown once");
}

#[tokio::test]
async fn of_several_at_once_with_one_revision_one_wins_and_the_others_hear_412() {
    let app = App::with(|config| config.rate_limit_burst = 10_000).await;
    let owner = app.person("olga", "owner").await;
    let program = Program::of(&app, &owner, &ALL).await;
    posts(&program).await;
    let first = json!({ "data": { "title": "First" } });
    let item = "/collections/posts/items/first";
    program
        .post("/collections/posts/items", first)
        .await
        .expect(201);
    let page = json!({ "title": "About", "slug": "about" });
    program.post("/pages", page).await.expect(201);
    program.publish_now("/pages/about").await;
    type Body = fn(usize) -> Value;
    let writes: [(Method, &str, &str, Body); 8] = [
        (
            Method::PATCH,
            item,
            item,
            |n| json!({ "data": { "title": format!("T{n}") } }),
        ),
        (
            Method::PATCH,
            "/pages/about",
            "/pages/about",
            |n| json!({ "title": format!("T{n}") }),
        ),
        (
            Method::PATCH,
            "/pages/about",
            "/pages/about",
            |n| json!({ "seo": { "title": format!("S{n}") } }),
        ),
        (Method::PATCH, "/pages/about", "/pages/about", |n| {
            json!({ "content": { "kind": "page", "children": [
                { "kind": "text", "props": { "text": format!("W{n}") } }] } })
        }),
        (
            Method::PUT,
            "/menu",
            "/menu",
            |n| json!({ "links": [{ "label": format!("L{n}"), "href": "/about" }] }),
        ),
        // Somebody writes while others take it down, plan it or delete it.
        (
            Method::POST,
            "/pages/about/unpublish",
            "/pages/about",
            |_| Value::Null,
        ),
        (
            Method::PUT,
            "/pages/about/schedule",
            "/pages/about",
            |_| json!({ "at": "2099-01-01T00:00:00Z" }),
        ),
        (Method::DELETE, item, item, |_| Value::Null),
    ];
    for (method, path, of, body) in writes {
        let seen = tag(&program.get(of).await.expect(200));
        let head = [("if-match", seen.as_str())];
        let moves = !matches!(path, p if p.ends_with("publish") || p.ends_with("schedule"));
        let one = |n: usize| {
            // Two of these do not move the revision, so an edit goes in between.
            let edit = !moves && n.is_multiple_of(2);
            let (method, path, body) = match edit {
                true => (Method::PATCH, of, json!({ "title": format!("E{n}") })),
                false => (method.clone(), path, body(n)),
            };
            program.ask(method, path, body, &head)
        };
        let replies = tokio::join!(one(0), one(1), one(2), one(3), one(4), one(5));
        let replies: [Reply; 6] = replies.into();
        let mut done = 0;
        for reply in replies {
            if reply.status.is_success() {
                done += 1;
                continue;
            }
            // Deleted already.
            if reply.status == 404 && method == Method::DELETE {
                continue;
            }
            let late = refused(reply, 412, "changed");
            assert!(late["revision"].is_i64(), "{path}: {late}");
        }
        assert!(
            done >= 1 && (done == 1 || !moves),
            "{path}: {done} of {}",
            body(0)
        );
    }

    // Without `If-Match` nobody is late: each goes on top of what is there.
    for body in [
        (|n| json!({ "seo": { "title": format!("S{n}") } })) as Body,
        |n| {
            json!({ "content": { "kind": "page", "children": [
            { "kind": "text", "props": { "text": format!("W{n}") } }] } })
        },
    ] {
        let one = |n| program.patch("/pages/about", body(n));
        let (a, b, c) = tokio::join!(one(0), one(1), one(2));
        for reply in [a, b, c] {
            reply.expect(200);
        }
    }
}

#[tokio::test]
async fn a_wrong_key_deep_in_the_body_is_named_with_those_that_are_known() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let program = Program::of(&app, &owner, &ALL).await;
    posts(&program).await;
    let field = json!({ "name": "Kind", "type": "select", "options": { "choices": ["a"] } });
    let fields = "/collections/posts/fields";
    let wrong = refused(program.post(fields, field).await, 422, "validation");
    assert_eq!(wrong["field"], "options");
    let detail = wrong["detail"].as_str().unwrap();
    assert!(
        detail.contains("`choices`") && detail.contains("`options`"),
        "{detail}"
    );
    let page = json!({ "title": "About", "slug": "about" });
    program.post("/pages", page).await.expect(201);
    let seo = json!({ "seo": { "noindex": "yes" } });
    let wrong = refused(program.patch("/pages/about", seo).await, 422, "validation");
    assert_eq!(wrong["field"], "seo.noindex");
    let hidden = json!({ "op": "set", "id": "x", "prop": "hidden", "value": true });
    let changes = json!({ "changes": [hidden, { "op": "remove", "it": "x" }] });
    let wrong = refused(
        program.patch("/pages/about", changes).await,
        422,
        "validation",
    );
    assert_eq!(wrong["field"], "changes[1]", "{wrong}");
}

#[tokio::test]
async fn sending_it_twice_does_it_once() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let program = Program::of(&app, &owner, &ALL).await;
    posts(&program).await;
    let items = "/collections/posts/items";
    let head = [("idempotency-key", "one")];
    let body = json!({ "data": { "title": "First" } });
    let post = Method::POST;
    let once = program.ask(post.clone(), items, body.clone(), &head).await;
    let once = once.expect(201);
    let again = program.ask(post.clone(), items, body.clone(), &head).await;
    let again = again.expect(201);
    assert_eq!(once.text, again.text);
    assert_eq!(tag(&once), tag(&again));
    assert_eq!(again.headers["idempotent-replayed"], "true");
    let list = program.get(items).await.json();
    assert_eq!(list["page"]["total"], 1);

    let other = json!({ "data": { "title": "Second" } });
    let other = program.ask(post.clone(), items, other, &head).await;
    refused(other, 422, "key_reused");

    // What was refused can be put right under the same name.
    let head = [("idempotency-key", "two")];
    let wrong = json!({ "data": { "nothing": 1 } });
    let wrong = program.ask(post.clone(), items, wrong, &head).await;
    assert_eq!(wrong.status, 422);
    let right = program.ask(post.clone(), items, body.clone(), &head).await;
    right.expect(201);

    // The server stopped before it could note the answer.
    let head = [("idempotency-key", "three")];
    let fields = "/collections/posts/fields";
    let field = json!({ "name": "Extra" });
    program
        .ask(post.clone(), fields, field.clone(), &head)
        .await
        .expect(201);
    sqlx::query("UPDATE api_calls SET status = NULL, answer = NULL WHERE name = 'three'")
        .execute(&app.pool)
        .await
        .unwrap();
    let running = program
        .ask(post.clone(), fields, field.clone(), &head)
        .await;
    refused(running, 409, "in_progress");
    sqlx::query("UPDATE api_calls SET created_at = created_at - 600000 WHERE name = 'three'")
        .execute(&app.pool)
        .await
        .unwrap();
    let lost = program.ask(post, fields, field, &head).await;
    refused(lost, 409, "outcome_unknown");
}

#[tokio::test]
async fn an_item_that_was_made_before_the_server_stopped_is_not_made_twice() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let program = Program::of(&app, &owner, &ALL).await;
    posts(&program).await;
    let items = "/collections/posts/items";
    let head = [("idempotency-key", "one")];
    let body = json!({ "data": { "title": "First" } });
    let once = program.ask(Method::POST, items, body.clone(), &head).await;
    let once = once.expect(201).json();
    // Nobody noted that it was done, and the process is a new one.
    sqlx::query("UPDATE api_calls SET status = NULL, answer = NULL")
        .execute(&app.pool)
        .await
        .unwrap();
    let key = program.key;
    let app = app.changed(|state| state.started_at += 10);
    let program = Program { app: &app, key };
    let again = program.ask(Method::POST, items, body, &head).await;
    assert_eq!(again.expect(201).json()["data"]["id"], once["data"]["id"]);
    let list = program.get(items).await.json();
    assert_eq!(list["page"]["total"], 1);
}

#[tokio::test]
async fn lists_are_searched_sorted_and_cut_into_parts() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let program = Program::of(&app, &owner, &ALL).await;
    posts(&program).await;
    let items = "/collections/posts/items";
    let long = "word ".repeat(400);
    for (title, price) in [("Ant", 3), ("Bee", 1), ("Cat", 2)] {
        let data = json!({ "title": title, "price": price, "text": long.trim() });
        let body = json!({ "data": data });
        program.post(items, body).await.expect(201);
    }
    let titles = |list: &Value| -> Vec<String> {
        let all = list["data"].as_array().unwrap().iter();
        all.map(|one| one["title"].as_str().unwrap().to_owned())
            .collect()
    };
    let part = program.get(&format!("{items}?sort=-price&limit=2")).await;
    let part = part.expect(200).json();
    assert_eq!(titles(&part), ["Ant", "Cat"]);
    // Whoever writes back what they read must not lose the end of a text.
    assert_eq!(part["data"][0]["data"]["text"], long.trim());
    let next = part["page"]["nextCursor"].as_str().unwrap();
    let next = program
        .get(&format!("{items}?sort=-price&limit=2&cursor={next}"))
        .await;
    let next = next.expect(200).json();
    assert_eq!(titles(&next), ["Bee"]);
    assert_eq!(next["page"]["nextCursor"], Value::Null);
    let some = program
        .get(&format!("{items}?filter[price][lte]=2&sort=price"))
        .await;
    assert_eq!(titles(&some.expect(200).json()), ["Bee", "Cat"]);
    let found = program.get(&format!("{items}?q=ant")).await.expect(200);
    assert_eq!(titles(&found.json()), ["Ant"]);
    for (query, name) in [
        ("limit=0", "limit"),
        ("limit=101", "limit"),
        ("sort=nothing", "sort"),
        ("state=gone", "state"),
        ("filter[nothing]=1", "filter[nothing]"),
        ("filter[price]=x", "filter[price]"),
        ("page=2", "page"),
        ("q=a&q=b", "q"),
    ] {
        let no = program.get(&format!("{items}?{query}")).await;
        let no = refused(no, 400, "bad_parameter");
        assert_eq!(no["parameter"], name, "{query}");
    }
}

#[tokio::test]
async fn files_the_menu_old_addresses_and_messages() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let program = Program::of(&app, &owner, &ALL).await;
    let file = program.upload("sun.png", 10).await.expect(201).json();
    let id = file["data"]["id"].as_str().unwrap();
    assert!(file["data"]["url"].as_str().unwrap().starts_with("http"));
    program.upload("sun.png", 10).await.expect(200);
    let path = format!("/media/{id}");
    let alt = json!({ "alt": "A sun" });
    let alt = program.patch(&path, alt).await.expect(200).json();
    assert_eq!(alt["data"]["alt"], "A sun");
    let list = program.get("/media?limit=1&kind=image").await.expect(200);
    assert_eq!(list.json()["data"][0]["id"], id);
    let via: Vec<Option<String>> =
        sqlx::query_scalar("SELECT via FROM audit_log WHERE event LIKE 'media.%'")
            .fetch_all(&app.pool)
            .await
            .unwrap();
    assert!(!via.is_empty() && via.iter().all(|via| via.as_deref() == Some("Build")));
    let end = program.ask(Method::DELETE, &path, Value::Null, &[]).await;
    end.expect(204);

    let page = json!({ "title": "About", "slug": "about" });
    program.post("/pages", page).await.expect(201);
    program
        .post("/pages/about/publish", json!({}))
        .await
        .expect(200);
    let menu = program.get("/menu").await.expect(200);
    let links = json!({ "links": [{ "label": "About", "href": "/about/", "depth": 0 }] });
    let tag = tag(&menu);
    let head = [("if-match", tag.as_str())];
    let put = Method::PUT;
    let set = program
        .ask(put.clone(), "/menu", links.clone(), &head)
        .await;
    assert_eq!(set.expect(200).json()["data"]["links"][0]["label"], "About");
    let late = program.ask(put, "/menu", links, &head).await;
    refused(late, 412, "changed");

    let old = json!({ "from": "/old-about", "to": "/about" });
    let made = program.post("/redirects", old.clone()).await.expect(201);
    let made = made.json()["data"].clone();
    assert_eq!(made["to"], "/about/");
    program.post("/redirects", old).await.expect(200);
    let there = json!({ "from": "/about", "to": "/about" });
    program.post("/redirects", there).await.expect(409);
    let nowhere = json!({ "from": "/x", "to": "/nothing" });
    let nowhere = program.post("/redirects", nowhere).await;
    let nowhere = refused(nowhere, 422, "validation");
    assert_eq!(nowhere["field"], "to");
    let list = program.get("/redirects").await.expect(200).json();
    assert_eq!(list["data"], json!([made]));
    assert_eq!(list["page"]["total"], 1);
    assert_eq!(list["page"]["nextCursor"], Value::Null);
    let other = json!({ "from": "/a-former-about", "to": "/about" });
    let other = program.post("/redirects", other).await.expect(201).json()["data"].clone();
    let first = program.get("/redirects?limit=1").await.expect(200).json();
    assert_eq!(first["data"], json!([made]));
    assert_eq!(
        first["page"],
        json!({ "limit": 1, "nextCursor": made["id"], "total": 2 })
    );
    let rest = format!("/redirects?limit=1&cursor={}", made["id"].as_str().unwrap());
    let rest = program.get(&rest).await.expect(200).json();
    assert_eq!(rest["data"], json!([other]));
    assert_eq!(
        rest["page"],
        json!({ "limit": 1, "nextCursor": null, "total": 2 })
    );
    let path = format!("/redirects/{}", made["id"].as_str().unwrap());
    let end = program.ask(Method::DELETE, &path, Value::Null, &[]).await;
    end.expect(204);

    let fields = json!([{ "label": "Name", "kind": "text", "required": false }]);
    let form = json!({ "title": "Contact", "fields": fields });
    let form = owner.post("/sites/s/forms", form).await.expect(201).json();
    let form = form["id"].as_str().unwrap();
    let forms = program.get("/forms").await.expect(200).json();
    assert_eq!(forms["data"][0]["title"], "Contact");
    let messages = program.get(&format!("/forms/{form}/messages")).await;
    assert_eq!(messages.expect(200).json()["data"], json!([]));
    assert!(program.get("/status").await.expect(200).json()["data"]["state"].is_string());
}

#[tokio::test]
async fn a_required_approval_stops_a_key_too() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let program = Program::of(&app, &owner, &ALL).await;
    let page = json!({ "title": "About", "slug": "about" });
    program.post("/pages", page).await.expect(201);
    let policy = json!({ "requireApproval": true });
    owner.put("/sites/s/policy", policy).await.expect(200);
    // An owner may skip it, with a reason. A program has none to give.
    let head = [("x-gesso-approval-bypass", "because")];
    let publish = program
        .ask(Method::POST, "/pages/about/publish", json!({}), &head)
        .await;
    refused(publish, 409, "approval_required");
    let links = json!({ "links": [] });
    let menu = program.ask(Method::PUT, "/menu", links, &[]).await;
    refused(menu, 409, "approval_required");
}

/// While nothing may be changed, a program reads and is told why the rest
/// waits. It is no visitor, so a site that is offline is open to it.
#[tokio::test]
async fn a_closed_site_is_read_and_not_changed() {
    let app = App::with(|c| c.rate_limit_burst = 100_000).await;
    let owner = app.person("olga", "owner").await;
    let program = Program::of(&app, &owner, &ALL).await;
    posts(&program).await;
    let shut = json!({ "readOnly": true, "offline": true });
    owner.put("/switch", shut).await.expect(200);
    let before = app.events("%").await.len();
    program.get("/collections").await.expect(200);
    program.get("/pages").await.expect(200);
    let mut waits = 0;
    for route in ROUTES.iter().filter(|route| !route.method.is_safe()) {
        let path = route.path.replace("{collection}", "posts");
        let name = [("idempotency-key", "one")];
        let ask = program.ask(route.method.clone(), &path, json!({}), &name);
        refused(ask.await, 503, "read_only");
        waits += 1;
    }
    assert!(waits > 20, "{waits}");
    assert_eq!(app.events("%").await.len(), before);
    let calls = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM api_calls");
    assert_eq!(calls.fetch_one(&app.pool).await.unwrap(), 0);

    let open = json!({ "readOnly": false, "offline": true });
    owner.put("/switch", open).await.expect(200);
    let body = json!({ "title": "Prices", "slug": "prices" });
    program.post("/pages", body).await.expect(201);
}

#[tokio::test]
async fn whoever_has_no_key_gets_nothing() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    for (method, path) in listed() {
        if path.ends_with("openapi.json") {
            continue;
        }
        let method: Method = method.parse().unwrap();
        // Being signed in in the browser is worth nothing here.
        let reply = owner.call(method.clone(), &path, Value::Null).await;
        if path.contains("*rest") {
            refused(reply, 404, "not_found");
            continue;
        }
        let ask = reply.headers[header::WWW_AUTHENTICATE].clone();
        assert!(ask.to_str().unwrap().starts_with("Bearer"));
        refused(reply, 401, "no_key");
    }
    let program = Program {
        app: &app,
        key: format!("gso_{}", "a".repeat(43)),
    };
    refused(program.get("/pages").await, 401, "unknown_key");
    let real = Program::of(&app, &owner, &ALL).await;
    let trace = real.ask(Method::PUT, "/pages", Value::Null, &[]).await;
    let allow = trace.headers[header::ALLOW].clone();
    refused(trace, 405, "method_not_allowed");
    assert!(allow.to_str().unwrap().contains("POST"));
    // A key for this is not one for AI apps, nor for the editor.
    let request = Request::get("/api/editor/pages")
        .header(header::AUTHORIZATION, format!("Bearer {}", real.key))
        .body(Body::empty());
    app.send(request.unwrap()).await.expect(401);
    let origin = [
        ("origin", "https://evil.test"),
        ("sec-fetch-site", "cross-site"),
    ];
    let page = real.ask(Method::GET, "/pages", Value::Null, &origin).await;
    assert_eq!(page.status, 403);
}

#[tokio::test]
async fn a_key_has_limits_of_its_own() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let one = Program::of(&app, &owner, &ALL).await;
    let other = Program::of(&app, &owner, &ALL).await;
    let mut last = 0;
    for _ in 0..140 {
        let reply = one.post("/pages/none/publish", json!({})).await;
        last = reply.status.as_u16();
        if last == 429 {
            assert!(reply.headers.contains_key(header::RETRY_AFTER));
            refused(reply, 429, "rate_limited");
            break;
        }
    }
    assert_eq!(last, 429);
    one.get("/pages").await.expect(200);
    let theirs = other.post("/pages/none/publish", json!({})).await;
    refused(theirs, 404, "not_found");
}

#[test]
fn every_scope_is_asked_for_somewhere() {
    for scope in Scope::ALL {
        // A promotion asks for this one only when a design is in it.
        let asked = |route: &super::Route| route.scope == Some(scope) || scope == Scope::SiteDesign;
        assert!(ROUTES.iter().any(asked));
        assert!(ALL.contains(&scope.as_str()));
    }
    // A write that is not known to come out the same twice says so.
    for route in ROUTES {
        assert!(
            route.again || route.method == Method::POST,
            "{}",
            route.path
        );
    }
    assert_eq!(SITE.len(), 26);
}
