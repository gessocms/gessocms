//! Who may put something on the live site, across every route that can.

use crate::testkit::{App, Person, Reply, SITE};
use axum::http::Method;
use gesso_core::content::new_id;
use serde_json::{json, Value};

const BYPASS: (&str, &str) = (crate::policy::BYPASS_HEADER, "Legal%20asked%20for%20it");

async fn revision(person: &Person, page: &str) -> String {
    let approval = person.get(&format!("/pages/{page}/approval")).await;
    approval.expect(200).json()["revision"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// Submit, approve, request changes or withdraw the current draft.
async fn review(person: &Person, page: &str, action: &str) -> Reply {
    let body = json!({ "action": action, "revision": revision(person, page).await });
    person.post(&format!("/pages/{page}/approval"), body).await
}

async fn rename(person: &Person, page: &str, title: &str) -> Reply {
    let body = json!({ "title": title });
    person.patch(&format!("/pages/{page}"), body).await
}

/// A collection with one published item.
async fn posts(owner: &Person) -> (String, String) {
    let body = json!({ "name": "Posts", "slug": "posts" });
    let made = owner.post("/sites/s/collections", body).await.expect(201);
    let collection = made.json()["id"].as_str().unwrap().to_owned();
    let field = json!({ "name": "Author", "key": "author", "type": "text" });
    owner
        .post(&format!("/collections/{collection}/fields"), field)
        .await
        .expect(201);
    let item = json!({ "slug": "one", "status": "published", "data": { "title": "One" } });
    let made = owner
        .post(&format!("/collections/{collection}/items"), item)
        .await
        .expect(201);
    let item = made.json()["id"].as_str().unwrap().to_owned();
    (collection, item)
}

fn survey(title: &str) -> Value {
    let field = json!({ "label": "Name", "kind": "text", "required": true });
    json!({ "title": title, "fields": [field] })
}

/// A form that accepts responses.
async fn form(owner: &Person, title: &str) -> String {
    let made = owner.post("/sites/s/forms", survey(title)).await;
    made.expect(201).json()["id"].as_str().unwrap().to_owned()
}

async fn require_approval(owner: &Person) {
    let on = json!({ "requireApproval": true });
    owner.put("/sites/s/policy", on).await.expect(200);
}

fn appearance(revision: u32, label: &str) -> Value {
    json!({
        "revision": revision, "components": [], "theme": null,
        "links": [{ "label": label, "href": "/", "depth": 0 }],
    })
}

async fn notices(person: &Person) -> Vec<(String, String)> {
    let list = person.get("/notifications").await.expect(200).json();
    list["notifications"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| {
            let text = |key: &str| n[key].as_str().unwrap_or_default().to_owned();
            (text("kind"), text("detail"))
        })
        .collect()
}

async fn later(person: &Person, page: &str) -> Value {
    json!({ "publish_at": "2099-01-01T12:30:00.000Z", "revision": revision(person, page).await })
}

#[tokio::test]
async fn a_contributor_edits_and_submits_but_puts_nothing_live() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let cora = app.person("cora", "contributor").await;
    let (collection, item) = posts(&owner).await;
    owner
        .post(
            &format!("/pages/{}/publish", app.page("live").await),
            json!({}),
        )
        .await
        .expect(200);

    let page = cora
        .post(
            "/pages",
            json!({ "title": "News", "slug": "news", "site_id": SITE }),
        )
        .await
        .expect(201)
        .json()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    rename(&cora, &page, "News!").await.expect(200);
    let draft = json!({ "slug": "two", "data": { "title": "Two" } });
    let draft = cora
        .post(&format!("/collections/{collection}/items"), draft)
        .await
        .expect(201)
        .json();
    let draft = draft["id"].as_str().unwrap();

    let publish = json!({ "status": "published" });
    let live = json!({ "slug": "three", "status": "published", "data": { "title": "Three" } });
    let schedule = later(&cora, &page).await;
    for (method, path, body) in [
        (Method::POST, format!("/pages/{page}/publish"), json!({})),
        (Method::POST, format!("/pages/{page}/unpublish"), json!({})),
        (Method::POST, format!("/pages/{page}/home"), json!({})),
        (Method::POST, "/publish/rebuild".into(), json!({})),
        (
            Method::PATCH,
            "/sites/s".into(),
            json!({ "publicUrl": "https://x.test" }),
        ),
        (Method::POST, format!("/pages/{page}/schedule"), schedule),
        (
            Method::DELETE,
            format!("/pages/{page}/schedule"),
            Value::Null,
        ),
        (Method::DELETE, format!("/pages/{page}"), Value::Null),
        (
            Method::DELETE,
            format!("/pages/{page}/permanent"),
            Value::Null,
        ),
        (Method::PATCH, format!("/items/{draft}"), publish),
        (
            Method::PATCH,
            format!("/items/{item}"),
            json!({ "slug": "uno" }),
        ),
        (Method::DELETE, format!("/items/{item}"), Value::Null),
        (Method::DELETE, format!("/items/{draft}"), Value::Null),
        (
            Method::POST,
            format!("/collections/{collection}/items"),
            live,
        ),
        (
            Method::PATCH,
            format!("/collections/{collection}"),
            json!({ "name": "X" }),
        ),
        (
            Method::DELETE,
            format!("/collections/{collection}"),
            Value::Null,
        ),
        (
            Method::PUT,
            "/sites/s/appearance".into(),
            appearance(0, "Home"),
        ),
        (
            Method::PUT,
            "/sites/s/policy".into(),
            json!({ "requireApproval": false }),
        ),
        (
            Method::PUT,
            "/sites/s/analytics/providers".into(),
            json!({ "tags": [] }),
        ),
        (
            Method::PUT,
            "/sites/s/metrics".into(),
            json!({ "enabled": true }),
        ),
        (
            Method::POST,
            "/sites/s/appearance/webfont".into(),
            json!({}),
        ),
        (Method::GET, "/sites/s/mail".into(), Value::Null),
        (Method::GET, "/audit".into(), Value::Null),
        (Method::GET, "/backups".into(), Value::Null),
        (Method::GET, "/webhooks".into(), Value::Null),
        (Method::GET, "/deploy".into(), Value::Null),
        (
            Method::DELETE,
            format!("/media/{}", "a".repeat(64)),
            Value::Null,
        ),
    ] {
        let reply = cora.call(method.clone(), &path, body).await;
        assert_eq!(
            reply.status.as_u16(),
            403,
            "{method} {path}: {}",
            reply.text
        );
    }
    review(&cora, &page, "submit").await.expect(200);
    review(&cora, &page, "approve").await.expect(403);
}

#[tokio::test]
async fn a_reviewer_comments_and_decides_but_changes_nothing() {
    let app = App::new().await;
    let editor = app.person("eddie", "editor").await;
    let rita = app.person("rita", "reviewer").await;
    let page = app.page("about").await;
    rename(&editor, &page, "About us").await.expect(200);

    let comments = format!("/pages/{page}/comments");
    let thread = rita
        .post(&comments, json!({ "body": "Too long" }))
        .await
        .expect(200)
        .json();
    let thread = format!("{comments}/{}", thread["id"].as_str().unwrap());
    rita.post(&thread, json!({ "action": "resolve" }))
        .await
        .expect(200);
    rita.get("/sites/s/inbox").await.expect(200);

    rename(&rita, &page, "Mine").await.expect(403);
    review(&rita, &page, "submit").await.expect(403);
    let publish = format!("/pages/{page}/publish");
    rita.post(&publish, json!({})).await.expect(403);
    review(&editor, &page, "submit").await.expect(200);
    review(&rita, &page, "approve").await.expect(200);
    rita.post(&publish, json!({})).await.expect(403);
    editor.post(&publish, json!({})).await.expect(200);

    let viewer = app.person("vera", "viewer").await;
    let body = json!({ "body": "Hi" });
    viewer.post(&comments, body).await.expect(403);
    viewer.get("/sites/s/inbox").await.expect(403);
    viewer.get("/sites/s/reviews").await.expect(403);
}

#[tokio::test]
async fn whoever_decides_reads_where_the_draft_leads() {
    let app = App::new().await;
    let ann = app.person("ann", "editor").await;
    let cat = app.person("cat", "editor").await;
    let page = app.page("prices").await;
    let read = format!("/pages/{page}/approval");
    let root: String = sqlx::query_scalar("SELECT tree_json ->> 'id' FROM pages WHERE id = ?")
        .bind(&page)
        .fetch_one(&app.pool)
        .await
        .unwrap();
    let button = |to: &str| {
        json!({ "keep": true, "patch": [{ "op": "insert", "parent": root, "index": 0, "node": {
            "id": new_id(), "kind": "button", "props": { "label": "Order", "href": to },
            "children": [] } }] })
    };
    let changes = format!("/sites/s/pages/{page}/changes");
    let known = button("https://known.test/");
    ann.post(&changes, known).await.expect(201);
    let publish = format!("/pages/{page}/publish");
    ann.post(&publish, json!({})).await.expect(200);

    let new = button("https://shop.test/?from=us");
    ann.post(&changes, new).await.expect(201);
    review(&ann, &page, "submit").await.expect(200);
    assert_eq!(
        cat.get(&read).await.json()["outside"],
        json!([{ "what": "link", "url": "https://shop.test/?from=us" }])
    );
    // Nobody else needs it.
    assert!(ann.get(&read).await.json().get("outside").is_none());
    review(&cat, &page, "approve").await.expect(200);
    assert!(cat.get(&read).await.json().get("outside").is_none());
}

/// Somebody else sends it for a review: still not for whoever made it.
pub(crate) async fn only_others_approve(app: &App, page: &str, maker: &Person) {
    let name = |who: &str| format!("{who} {}", new_id());
    let sender = app.person(&name("sender"), "editor").await;
    let other = app.person(&name("other"), "owner").await;
    review(&sender, page, "submit").await.expect(200);
    let seen = maker.get(&format!("/pages/{page}/approval")).await.json();
    assert_eq!(seen["conflict"], "edited", "{seen}");
    review(maker, page, "approve").await.expect(403);
    review(&other, page, "approve").await.expect(200);
}

#[tokio::test]
async fn nobody_approves_what_they_made_from_nothing() {
    let app = App::new().await;
    let ann = app.person("ann", "owner").await;
    let on = json!({ "requireApproval": true });
    ann.put("/sites/s/policy", on).await.expect(200);
    let id = |made: Reply| made.expect(201).json()["id"].as_str().unwrap().to_owned();

    let part = ann.post("/sites/s/parts", json!({ "name": "Hours" })).await;
    only_others_approve(&app, &id(part), &ann).await;

    // The first pages of a content type: its layout, and the page with the list.
    let new = json!({ "name": "News", "slug": "news", "route": "news", "pages": true });
    let news = id(ann.post("/sites/s/collections", new).await);
    let made = "SELECT id FROM pages WHERE page_kind = 'item_template' OR slug = 'news'";
    let made: Vec<String> = sqlx::query_scalar(made).fetch_all(&app.pool).await.unwrap();
    assert_eq!(made.len(), 2);
    for page in &made {
        only_others_approve(&app, page, &ann).await;
    }

    // More layouts, one from the fields and one from a page that Ben wrote.
    let ben = app.person("ben", "editor").await;
    let source = app.page("prices").await;
    rename(&ben, &source, "Prices").await.expect(200);
    for body in [json!({}), json!({ "copy_of": source })] {
        let layouts = format!("/collections/{news}/templates");
        let layout = id(ann.post(&layouts, body).await);
        only_others_approve(&app, &layout, &ann).await;
    }
}

#[tokio::test]
async fn nobody_approves_a_draft_they_changed_themselves() {
    let app = App::new().await;
    let ann = app.person("ann", "editor").await;
    let ben = app.person("ben", "editor").await;
    let cat = app.person("cat", "editor").await;
    let page = app.page("prices").await;

    // Ben writes the draft and lets Ann send it, so that he can approve it.
    rename(&ben, &page, "Half price").await.expect(200);
    review(&ann, &page, "submit").await.expect(200);
    let seen = ben.get(&format!("/pages/{page}/approval")).await.json();
    assert_eq!(seen["can_approve"], false);
    assert_eq!(seen["conflict"], "edited");
    assert_eq!(seen["can_request_changes"], true);
    let refused = review(&ben, &page, "approve").await.expect(403);
    assert!(refused.text.contains("Someone else must review it"));
    review(&ann, &page, "approve").await.expect(403);
    review(&cat, &page, "approve").await.expect(200);

    // The approval covers that draft and no other.
    let publish = format!("/pages/{page}/publish");
    rename(&ben, &page, "Free").await.expect(200);
    // Somebody still had the review on screen.
    let gone = review(&cat, &page, "approve").await.expect(409);
    assert_eq!(
        gone.json()["message"],
        "ben changed this after it was sent for a review. It has to be sent again."
    );
    let late = ben.post(&publish, json!({})).await.expect(409);
    assert_eq!(late.json()["error"], "approval_required");
    // Told who can help: whoever approves and has not changed it.
    let others = |seen: &Reply| seen.json()["reviewers"].clone();
    let seen = ben.get(&format!("/pages/{page}/approval")).await;
    let owner = others(&seen).as_array().unwrap().len();
    assert_eq!(others(&seen).as_array().unwrap()[..2], ["ann", "cat"]);
    let seen = cat.get(&format!("/pages/{page}/approval")).await;
    assert!(!others(&seen).as_array().unwrap().contains(&json!("ben")));
    assert!(owner <= 5);
    review(&ben, &page, "submit").await.expect(200);
    review(&cat, &page, "approve").await.expect(200);
    ben.post(&publish, json!({})).await.expect(200);

    let seen = ann.get(&format!("/pages/{page}/approval")).await.json();
    let steps: Vec<_> = seen["history"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| {
            (
                step["action"].as_str().unwrap(),
                step["by"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        steps,
        [
            ("approved", "cat"),
            ("submitted", "ben"),
            ("approved", "cat"),
            ("submitted", "ann")
        ]
    );
}

#[tokio::test]
async fn an_approval_covers_device_styles_and_content_from_collections() {
    let app = App::new().await;
    let ann = app.person("ann", "editor").await;
    let ben = app.person("ben", "editor").await;
    posts(&ann).await;
    let page = app.page("prices").await;
    let root: String = sqlx::query_scalar("SELECT tree_json ->> 'id' FROM pages WHERE id = ?")
        .bind(&page)
        .fetch_one(&app.pool)
        .await
        .unwrap();
    let (list, title) = (new_id(), new_id());
    let changes = format!("/sites/s/pages/{page}/changes");
    let change = |op: Value| json!({ "keep": true, "patch": [op] });
    let insert = json!({ "op": "insert", "parent": root, "index": 0, "node": {
        "id": list, "kind": "collection-list", "props": {},
        "binding": { "collection": "posts", "list": { "limit": 1 } },
        "children": [{ "id": title, "kind": "heading", "props": { "text": "Title", "level": 3 },
                       "children": [] }]
    } });
    ann.post(&changes, change(insert)).await.expect(201);

    let publish = format!("/pages/{page}/publish");
    let bind = json!({ "op": "set_binding", "id": title,
        "binding": { "collection": "posts", "field": "title" } });
    let device =
        json!({ "op": "set_style", "id": list, "prop": "mobile:color", "value": "#ff0000" });
    for op in [bind, device] {
        review(&ann, &page, "submit").await.expect(200);
        review(&ben, &page, "approve").await.expect(200);
        let approved = revision(&ben, &page).await;
        let at: i64 = sqlx::query_scalar("SELECT updated_at FROM pages WHERE id = ?")
            .bind(&page)
            .fetch_one(&app.pool)
            .await
            .unwrap();
        ann.post(&changes, change(op.clone())).await.expect(201);
        // Even when it is saved within the same millisecond.
        sqlx::query("UPDATE pages SET updated_at = ? WHERE id = ?")
            .bind(at)
            .bind(&page)
            .execute(&app.pool)
            .await
            .unwrap();
        assert_ne!(revision(&ben, &page).await, approved, "{op}");
        let late = ann.post(&publish, json!({})).await.expect(409);
        assert_eq!(late.json()["error"], "approval_required", "{op}");
    }
}

#[tokio::test]
async fn the_policy_stops_every_way_to_the_live_site() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let editor = app.person("eddie", "editor").await;
    let (collection, item) = posts(&owner).await;
    let live = app.page("live").await;
    let draft = app.page("draft").await;
    owner
        .post(&format!("/pages/{live}/publish"), json!({}))
        .await
        .expect(200);
    editor
        .put("/sites/s/policy", json!({ "requireApproval": true }))
        .await
        .expect(403);
    require_approval(&owner).await;

    let field: String = sqlx::query_scalar("SELECT id FROM fields WHERE key = 'author'")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    let new_item = json!({ "slug": "two", "status": "published", "data": { "title": "Two" } });
    let ways = [
        (Method::POST, format!("/pages/{draft}/publish"), json!({})),
        (
            Method::POST,
            format!("/pages/{draft}/schedule"),
            later(&owner, &draft).await,
        ),
        (
            Method::PUT,
            "/sites/s/appearance".into(),
            appearance(0, "Home"),
        ),
        (
            Method::PATCH,
            format!("/items/{item}"),
            json!({ "slug": "uno" }),
        ),
        (
            Method::POST,
            format!("/collections/{collection}/items"),
            new_item,
        ),
        (Method::POST, format!("/pages/{live}/home"), json!({})),
        (Method::POST, format!("/pages/{live}/unpublish"), json!({})),
        (Method::DELETE, format!("/fields/{field}"), Value::Null),
        (Method::DELETE, format!("/items/{item}"), Value::Null),
    ];
    for person in [&editor, &owner] {
        for (method, path, body) in &ways {
            let reply = person.call(method.clone(), path, body.clone()).await;
            assert_eq!(
                reply.status.as_u16(),
                409,
                "{method} {path}: {}",
                reply.text
            );
            assert_eq!(reply.json()["error"], "approval_required", "{path}");
        }
        person.delete(&format!("/pages/{live}")).await.expect(409);
    }
    // A reason only helps an owner.
    for (method, path, body) in &ways {
        editor
            .call_with(method.clone(), path, body.clone(), &[BYPASS])
            .await
            .expect(403);
    }
    assert!(app.audit("approval.bypass").await.is_empty());
    let (method, path, body) = &ways[0];
    let short = (crate::policy::BYPASS_HEADER, "%20%20x");
    owner
        .call_with(method.clone(), path, body.clone(), &[short])
        .await
        .expect(422);

    for (method, path, body) in &ways {
        let reply = owner
            .call_with(method.clone(), path, body.clone(), &[BYPASS])
            .await;
        assert!(reply.status.is_success(), "{method} {path}: {}", reply.text);
    }
    let bypassed = app.audit("approval.bypass").await;
    assert_eq!(bypassed.len(), ways.len());
    assert_eq!(bypassed[0].1.as_deref(), Some("olga"));
    assert_eq!(
        bypassed[0].2.as_deref(),
        Some("page.publish: Legal asked for it")
    );
    let nowhere: Vec<String> =
        sqlx::query_scalar("SELECT event FROM audit_log WHERE event LIKE '%.%' AND ip IS NULL")
            .fetch_all(&app.pool)
            .await
            .unwrap();
    assert!(nowhere.is_empty(), "without an address: {nowhere:?}");

    // Drafts need nobody's approval.
    let body = json!({ "slug": "three", "data": { "title": "Three" } });
    editor
        .post(&format!("/collections/{collection}/items"), body)
        .await
        .expect(201);
    rename(&editor, &draft, "Draft 2").await.expect(200);
}

/// Each of `ways` is refused without an approval, for everybody who may make
/// the change, and an owner's reason lets it through.
async fn need_approval(app: &App, people: &[&Person], ways: &[(Method, String, Value)]) {
    let recorded = app.audit("approval.bypass").await.len();
    for (method, path, body) in ways {
        for person in people {
            let reply = person.call(method.clone(), path, body.clone()).await;
            assert_eq!(
                reply.status.as_u16(),
                409,
                "{method} {path} {body}: {}",
                reply.text
            );
            assert_eq!(reply.json()["error"], "approval_required", "{path}");
        }
        let owner = people.last().unwrap();
        let reply = owner
            .call_with(method.clone(), path, body.clone(), &[BYPASS])
            .await;
        assert!(
            reply.status.is_success(),
            "{method} {path} {body}: {}",
            reply.text
        );
    }
    let reasons = app.audit("approval.bypass").await.len() - recorded;
    assert_eq!(reasons, ways.len(), "each reason is on record");
}

#[tokio::test]
async fn forms_open_change_and_close_with_an_approval() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let editor = app.person("eddie", "editor").await;
    let contact = format!("/sites/s/forms/{}", form(&owner, "Contact").await);
    let old = format!("/sites/s/forms/{}", form(&owner, "Old").await);
    owner
        .patch(&old, json!({ "active": false }))
        .await
        .expect(204);
    require_approval(&owner).await;

    let both = [&editor, &owner];
    let ways = [
        (Method::POST, "/sites/s/forms".into(), survey("Survey")),
        (Method::PATCH, contact.clone(), json!({ "active": false })),
        (Method::PATCH, contact.clone(), json!({ "active": true })),
    ];
    need_approval(&app, &both, &ways).await;
    let check = json!({ "turnstileSiteKey": "0x4AAA", "turnstileSecret": "s3cr3t" });
    let ways = [
        (
            Method::PATCH,
            contact.clone(),
            json!({ "settings": check.clone() }),
        ),
        (
            Method::PATCH,
            contact.clone(),
            json!({ "settings": { "maxSubmissions": 5 } }),
        ),
        (Method::DELETE, contact.clone(), Value::Null),
    ];
    // Visitors notice nothing of a new address for the mail, or of a closed form.
    let mail = json!({ "settings": { "notifyEmail": "new@studio.test" } });
    owner.patch(&contact, mail).await.expect(204);
    owner
        .patch(&old, json!({ "settings": check }))
        .await
        .expect(204);
    owner.delete(&old).await.expect(204);
    need_approval(&app, &[&owner], &ways).await;
}

#[tokio::test]
async fn a_request_to_open_a_form_covers_all_that_visitors_would_get() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let eddie = app.person("eddie", "editor").await;
    let rita = app.person("rita", "reviewer").await;
    let id = form(&owner, "Contact").await;
    let path = format!("/sites/s/forms/{id}");
    let setup = json!({ "active": false, "settings": {
        "allowedOrigins": ["https://studio.test"], "maxSubmissions": 9,
    } });
    owner.patch(&path, setup).await.expect(204);
    require_approval(&owner).await;
    let ask = || async {
        let ask = json!({ "kind": "form.open", "targetId": id });
        let made = eddie.post("/sites/s/reviews", ask).await;
        made.expect(201).json()
    };
    let check = json!({ "turnstileSiteKey": "0x4AAA", "turnstileSecret": "s3cr3t" });
    // The owner may change a closed form freely, but not what was asked for.
    for change in [
        json!({ "allowedOrigins": ["https://other.test"] }),
        json!({ "maxSubmissions": 7 }),
        check,
        json!({ "turnstileSiteKey": "0x4BBB" }),
    ] {
        let made = ask().await;
        let settings = json!({ "settings": change });
        owner.patch(&path, settings).await.expect(204);
        let decide = json!({ "action": "approve", "digest": made["digest"] });
        let review = format!("/reviews/{}", made["id"].as_str().unwrap());
        rita.post(&review, decide).await.expect(409);
        assert_eq!(rita.get(&review).await.json()["status"], "stale");
    }
    let mail = json!({ "settings": { "notifyEmail": "new@studio.test" } });
    let made = ask().await;
    let shown = |path: &str| {
        let changes = made["changes"].as_array().unwrap();
        let change = changes.iter().find(|change| change["path"] == path);
        change.unwrap_or_else(|| panic!("{path} is not shown"))["after"].clone()
    };
    assert_eq!(shown("title"), "Contact");
    assert_eq!(shown("fields")[0]["label"], "Name");
    assert_eq!(shown("allowedOrigins"), json!(["https://other.test"]));
    assert_eq!(shown("responseLimit"), 7);
    assert_eq!(shown("botCheckKey"), "0x4BBB");
    // Where responses are mailed to is not something visitors meet.
    owner.patch(&path, mail).await.expect(204);
    let decide = json!({ "action": "approve", "digest": made["digest"] });
    let review = format!("/reviews/{}", made["id"].as_str().unwrap());
    rita.post(&review, decide).await.expect(200);
}

#[tokio::test]
async fn site_settings_and_plugins_change_with_an_approval() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let plugin = |id: &str, action: &str| format!("/sites/s/extensions/{id}/{action}");
    for id in ["home-link", "reading-time"] {
        owner
            .post(&plugin(id, "install"), json!({}))
            .await
            .expect(201);
    }
    let off = plugin("home-link", "disable");
    owner.post(&off, json!({})).await.expect(200);
    require_approval(&owner).await;

    let site = || "/sites/s".to_owned();
    let words = |count: u32| json!({ "config": { "wordsPerMinute": count } });
    let ways = [
        (Method::PATCH, site(), json!({ "name": "Casa Lume" })),
        (Method::PATCH, site(), json!({ "lang": "pt-BR" })),
        (
            Method::PATCH,
            site(),
            json!({ "publicUrl": "https://casalume.example" }),
        ),
        (
            Method::PUT,
            "/sites/s/metrics".into(),
            json!({ "enabled": true }),
        ),
        (Method::POST, plugin("contact-form", "install"), json!({})),
        (Method::PUT, plugin("reading-time", "config"), words(150)),
        (Method::POST, plugin("reading-time", "disable"), json!({})),
        (Method::POST, plugin("reading-time", "enable"), json!({})),
        (Method::POST, plugin("reading-time", "uninstall"), json!({})),
    ];
    need_approval(&app, &[&owner], &ways).await;

    // Nothing changes for visitors here.
    let same = json!({ "name": "Casa Lume", "lang": "pt-BR" });
    owner.patch("/sites/s", same).await.expect(200);
    let label = json!({ "config": { "label": "Start" } });
    let path = plugin("home-link", "config");
    owner.put(&path, label).await.expect(200);
    owner.post(&off, json!({})).await.expect(200);
    let path = plugin("home-link", "uninstall");
    owner.post(&path, json!({})).await.expect(204);
}

#[tokio::test]
async fn a_request_goes_live_as_approved_or_not_at_all() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let cora = app.person("cora", "contributor").await;
    let rita = app.person("rita", "reviewer").await;
    let eddie = app.person("eddie", "editor").await;
    let (_, item) = posts(&owner).await;
    require_approval(&owner).await;
    let slug = || async {
        sqlx::query_scalar::<_, String>("SELECT slug FROM items")
            .fetch_one(&app.pool)
            .await
            .unwrap()
    };
    let ask = |change: Value| json!({ "kind": "item.update", "targetId": item, "change": change, "message": "Typo" });
    let made = cora
        .post("/sites/s/reviews", ask(json!({ "slug": "uno" })))
        .await
        .expect(201)
        .json();
    assert_eq!(slug().await, "one", "nothing is live yet");
    assert_eq!(
        made["changes"],
        json!([{ "path": "slug", "before": "one", "after": "uno" }])
    );
    let path = format!("/reviews/{}", made["id"].as_str().unwrap());
    let decide = |action: &str| json!({ "action": action, "digest": made["digest"] });
    cora.post(&path, decide("approve")).await.expect(403);
    // Neither a contributor nor a reviewer may publish, so not together either.
    let seen = rita.get(&path).await.expect(200).json();
    assert_eq!(seen["conflict"], "permission");
    rita.post(&path, decide("approve")).await.expect(403);
    let other = json!({ "action": "approve", "digest": "something else" });
    eddie.post(&path, other).await.expect(409);
    eddie.post(&path, decide("approve")).await.expect(200);
    assert_eq!(slug().await, "uno");
    eddie.post(&path, decide("approve")).await.expect(409);
    assert_eq!(notices(&cora).await[0].0, "request_approved");
    assert_eq!(
        app.events("review.%").await,
        ["review.submit", "review.approve"]
    );

    // Words of others that wait in the draft would go online with it. Whoever
    // decides is told whose they are.
    let theirs = json!({ "data": { "title": "One and only" } });
    owner
        .call_with(Method::PATCH, &format!("/items/{item}"), theirs, &[BYPASS])
        .await
        .expect(200);
    let made = cora
        .post("/sites/s/reviews", ask(json!({ "slug": "zwei" })))
        .await
        .expect(201)
        .json();
    assert_eq!(made["waiting"], json!([]), "{made}");
    let draft = json!({ "set": { "title": "Not yet" } });
    eddie
        .patch(&format!("/items/{item}"), draft)
        .await
        .expect(200);
    let made = cora
        .post("/sites/s/reviews", ask(json!({ "slug": "zwei" })))
        .await
        .expect(201)
        .json();
    let path = format!("/reviews/{}", made["id"].as_str().unwrap());
    let seen = rita.get(&path).await.expect(200).json();
    let one = &seen["waiting"][0];
    assert_eq!(
        (&one["name"], &one["edits"]),
        (&json!("eddie"), &json!(1)),
        "{seen}"
    );
    // What the request says itself is by whoever asks.
    let all = json!({ "slug": "zwei", "data": { "title": "Mine" } });
    let made = cora.post("/sites/s/reviews", ask(all)).await.expect(201);
    assert_eq!(made.json()["waiting"], json!([]));
    let back = format!("/items/{item}/back-to-live");
    eddie.post(&back, json!({})).await.expect(200);

    // Somebody else changes the item while a request waits.
    let made = eddie
        .post("/sites/s/reviews", ask(json!({ "slug": "eins" })))
        .await
        .expect(201)
        .json();
    let path = format!("/reviews/{}", made["id"].as_str().unwrap());
    let body = json!({ "data": { "title": "Other" } });
    owner
        .call_with(Method::PATCH, &format!("/items/{item}"), body, &[BYPASS])
        .await
        .expect(200);
    assert_eq!(rita.get(&path).await.json()["outdated"], true);
    let decide = json!({ "action": "approve", "digest": made["digest"] });
    rita.post(&path, decide).await.expect(409);
    assert_eq!(slug().await, "uno");
    assert_eq!(rita.get(&path).await.json()["status"], "stale");
    assert_eq!(notices(&eddie).await[0].0, "request_stale");

    // A change that cannot work is refused when it is asked for.
    let clash =
        json!({ "kind": "item.update", "targetId": item, "change": { "data": { "title": null } } });
    cora.post("/sites/s/reviews", clash).await.expect(422);
}

/// Where a request and a colleague both write, only one text goes online. Whoever
/// decides reads the other one first, and who wrote it.
#[tokio::test]
async fn a_request_shows_the_text_of_a_colleague_that_it_would_replace() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let cora = app.person("cora", "contributor").await;
    let ben = app.person("ben", "editor").await;
    let eddie = app.person("eddie", "editor").await;
    let (_, item) = posts(&owner).await;
    let path = format!("/items/{item}");
    let ask = async |who: &Person, change: Value| {
        let ask = json!({ "kind": "item.update", "targetId": item, "change": change });
        let made = who.post("/sites/s/reviews", ask).await.expect(201).json();
        let made = format!("/reviews/{}", made["id"].as_str().unwrap());
        eddie.get(&made).await.expect(200).json()["replaces"].clone()
    };
    let title = |text: &str| json!({ "data": { "title": text } });
    assert_eq!(ask(&cora, title("Two")).await, json!([]));

    let by_ben = json!({ "set": { "title": "Only on Fridays" }, "slug": "fridays" });
    ben.patch(&path, by_ben).await.expect(200);
    let both = json!({ "data": { "title": "Two" }, "slug": "two" });
    let found = ask(&cora, both).await;
    let told: Vec<_> = found.as_array().unwrap().iter().collect();
    let told: Vec<_> = told
        .iter()
        .map(|one| (&one["path"], &one["text"], &one["by"][0]["name"]))
        .collect();
    let (ben_s, slug, data) = (json!("ben"), json!("slug"), json!("data.title"));
    let texts = (json!("fridays"), json!("Only on Fridays"));
    assert_eq!(
        told,
        [(&slug, &texts.0, &ben_s), (&data, &texts.1, &ben_s)],
        "{found}"
    );
    // Another field, the same words, and one's own text are nothing to tell.
    let other = json!({ "data": { "author": "Cora" } });
    assert_eq!(ask(&cora, other).await, json!([]));
    assert_eq!(ask(&cora, title("Only on Fridays")).await, json!([]));
    assert_eq!(ask(&ben, title("Never")).await, json!([]));
}

/// A request says which fields it changes. What a colleague wrote in the others
/// stays in the draft, and whoever approves it is shown that it goes along.
#[tokio::test]
async fn a_request_about_one_field_leaves_the_others_alone() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let cora = app.person("cora", "contributor").await;
    let ben = app.person("ben", "editor").await;
    let eddie = app.person("eddie", "editor").await;
    let (_, item) = posts(&owner).await;
    let path = format!("/items/{item}");
    let draft = async || owner.get(&path).await.expect(200).json()["data"].clone();
    let approve = async |change: Value| {
        let ask = json!({ "kind": "item.update", "targetId": item, "change": change });
        let made = cora.post("/sites/s/reviews", ask).await.expect(201).json();
        let decide = json!({ "action": "approve", "digest": made["digest"] });
        let decided = format!("/reviews/{}", made["id"].as_str().unwrap());
        eddie.post(&decided, decide).await.expect(200);
        made
    };
    let by_ben = json!({ "set": { "author": "Benjamin" } });
    ben.patch(&path, by_ben).await.expect(200);
    let made = approve(json!({ "data": { "title": "Two" } })).await;
    assert_eq!(made["waiting"][0]["name"], "ben", "{made}");
    let told = made["changes"].as_array().unwrap().iter();
    let told: Vec<_> = told.map(|change| change["path"].clone()).collect();
    assert_eq!(told, ["data.title", "data.author"], "{made}");
    assert_eq!(
        draft().await,
        json!({ "title": "Two", "author": "Benjamin" })
    );

    // The other ways to say it, and one that means to empty a field.
    approve(json!({ "set": { "title": "Three" } })).await;
    approve(json!({ "slug": "three" })).await;
    assert_eq!(
        draft().await,
        json!({ "title": "Three", "author": "Benjamin" })
    );
    let made = approve(json!({ "data": { "author": null } })).await;
    assert_eq!(made["changes"][0]["path"], "data.author");
    assert_eq!(draft().await, json!({ "title": "Three" }));
}

/// The older form of the direct route replaces all fields. It does not throw
/// away what somebody else wrote and nobody has published without a word.
#[tokio::test]
async fn a_whole_item_does_not_drop_the_words_of_others_unnoticed() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let ben = app.person("ben", "editor").await;
    let (_, item) = posts(&owner).await;
    let path = format!("/items/{item}");
    let by_ben = json!({ "set": { "author": "Benjamin" } });
    ben.patch(&path, by_ben).await.expect(200);
    let title = |seen: Option<&Value>| match seen {
        Some(seen) => json!({ "data": { "title": "Two" }, "seen": seen }),
        None => json!({ "data": { "title": "Two" } }),
    };
    let refused = owner.patch(&path, title(None)).await.expect(409).json();
    assert_eq!(
        (&refused["error"], &refused["by"]),
        (&json!("look_first"), &json!(["ben"]))
    );
    let now = owner.get(&path).await.json();
    assert_eq!(now["data"], json!({ "title": "One", "author": "Benjamin" }));
    // His own he may drop, and whoever has looked too.
    let checks = owner.get(&format!("{path}/checks")).await.json();
    owner
        .patch(&path, title(Some(&checks["seen"])))
        .await
        .expect(200);
    ben.patch(&path, json!({ "set": { "author": "B." } }))
        .await
        .expect(200);
    ben.patch(&path, title(None)).await.expect(200);
}

/// A client that read the item a while ago sends all of it back. Where it says
/// something else than a colleague since, that is not left unsaid.
#[tokio::test]
async fn a_whole_item_does_not_replace_the_words_of_others_unnoticed() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let ben = app.person("ben", "editor").await;
    let (_, item) = posts(&owner).await;
    let path = format!("/items/{item}");
    let live = json!({ "status": "published" });
    owner.patch(&path, live).await.expect(200);
    let read = owner.get(&path).await.expect(200).json();
    let mut data = read["data"].clone();
    data["author"] = json!("Olga");

    let title = &read["data"]["title"];
    let (whole, moved) = (
        json!({ "data": data }),
        json!({ "slug": read["slug"], "data": data }),
    );
    for (by_ben, body, back) in [
        (
            json!({ "set": { "title": "Ben was here" } }),
            &whole,
            json!({ "set": { "title": title } }),
        ),
        (
            json!({ "slug": "ben", "set": {} }),
            &moved,
            json!({ "slug": read["slug"], "set": {} }),
        ),
    ] {
        ben.patch(&path, by_ben).await.expect(200);
        let now = owner.get(&path).await.json();
        let refused = owner.patch(&path, body.clone()).await;
        let refused = refused.expect(409).json();
        assert_eq!(
            (&refused["error"], &refused["by"]),
            (&json!("look_first"), &json!(["ben"]))
        );
        let after = owner.get(&path).await.json();
        assert_eq!(
            (&after["data"], &after["slug"]),
            (&now["data"], &now["slug"])
        );
        ben.patch(&path, back).await.expect(200);
    }
    // Whoever was told may, and he may drop his own.
    let by_ben = json!({ "set": { "title": "Ben was here" } });
    ben.patch(&path, by_ben).await.expect(200);
    let mut told = whole;
    let checks = owner.get(&format!("{path}/checks")).await.json();
    told["seen"] = checks["seen"].clone();
    owner.patch(&path, told).await.expect(200);
}

#[tokio::test]
async fn a_long_article_can_be_sent_for_review_and_is_cleaned() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let cora = app.person("cora", "contributor").await;
    let eddie = app.person("eddie", "editor").await;
    let (collection, item) = posts(&owner).await;
    let field = |key: &str| json!({ "name": key, "key": key, "type": "richtext" });
    for key in ["body", "notes"] {
        owner
            .post(&format!("/collections/{collection}/fields"), field(key))
            .await
            .expect(201);
    }
    require_approval(&owner).await;
    // Two values just below the limit of one value: almost the largest item.
    let long = |n: usize| format!("<p>{}</p>", "word ".repeat(n / 5));
    let body = format!(
        "<p onclick=\"x()\">Hello</p><script>x()</script>{}",
        long(500_000)
    );
    let data = json!({ "title": "Long", "body": body, "notes": long(500_000) });
    for (kind, target, change) in [
        (
            "item.create",
            &collection,
            json!({ "slug": "long", "data": data }),
        ),
        ("item.update", &item, json!({ "data": data })),
    ] {
        let ask = json!({ "kind": kind, "targetId": target, "change": change, "message": "x".repeat(1000) });
        let made = cora.post("/sites/s/reviews", ask).await.expect(201).json();
        let shown = made["changes"].as_array().unwrap();
        let shown = shown.iter().find(|c| c["path"] == "data.body").unwrap();
        let shown = shown["after"].as_str().unwrap();
        let decide = json!({ "action": "approve", "digest": made["digest"] });
        let path = format!("/reviews/{}", made["id"].as_str().unwrap());
        eddie.post(&path, decide).await.expect(200);
        let saved: String = sqlx::query_scalar(
            "SELECT json_extract(data_json, '$.body') FROM items ORDER BY updated_at DESC, id DESC",
        )
        .fetch_one(&app.pool)
        .await
        .unwrap();
        assert!(saved.starts_with("<p>Hello</p><p>word word"), "{kind}");
        assert_eq!(saved.len(), "<p>Hello</p>".len() + long(500_000).len());
        assert_eq!(shown, saved, "{kind}: the reviewer sees what is saved");
    }

    // The direct route and the request agree about what is too much.
    let huge = json!({ "data": { "title": "x".repeat(1024 * 1024) } });
    let ask = json!({ "kind": "item.update", "targetId": item, "change": huge });
    cora.post("/sites/s/reviews", ask).await.expect(413);
    let path = format!("/items/{item}");
    owner.patch(&path, huge).await.expect(413);
    // The larger body does not raise the limit of the other kinds.
    let mut wide = appearance(0, "Home");
    wide["note"] = json!("x".repeat(300_000));
    let ask = json!({ "kind": "appearance.update", "change": wide });
    cora.post("/sites/s/reviews", ask).await.expect(413);
}

#[tokio::test]
async fn each_kind_of_request_can_be_carried_out() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let eddie = app.person("eddie", "editor").await;
    let rita = app.person("rita", "reviewer").await;
    let (collection, item) = posts(&owner).await;
    let (first, second) = (app.page("first").await, app.page("second").await);
    for page in [&first, &second] {
        owner
            .post(&format!("/pages/{page}/publish"), json!({}))
            .await
            .expect(200);
    }
    let (open, closed) = (form(&owner, "Contact").await, form(&owner, "Old").await);
    let close = json!({ "active": false });
    owner
        .patch(&format!("/sites/s/forms/{closed}"), close)
        .await
        .expect(204);
    let file = owner.upload(7).await;
    let image = file["id"].as_str().unwrap();
    let stored = crate::media::store::parse_name(&format!("{image}.png"))
        .unwrap()
        .path(&app.state.media.dir);
    assert!(stored.exists());
    require_approval(&owner).await;
    let field: String = sqlx::query_scalar("SELECT id FROM fields WHERE key = 'author'")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    let two = json!({ "slug": "two", "data": { "title": "Two" } });
    for (kind, target, change) in [
        ("item.create", collection.as_str(), two),
        ("item.delete", &item, Value::Null),
        ("appearance.update", SITE, appearance(0, "Home")),
        ("page.home", &second, Value::Null),
        ("page.unpublish", &first, Value::Null),
        ("page.trash", &second, Value::Null),
        ("field.delete", &field, Value::Null),
        ("collection.delete", &collection, Value::Null),
        ("form.create", SITE, survey("Survey")),
        ("form.open", &closed, Value::Null),
        ("form.close", &open, Value::Null),
        ("media.delete", image, Value::Null),
    ] {
        let ask = json!({ "kind": kind, "targetId": target, "change": change });
        let made = eddie.post("/sites/s/reviews", ask).await;
        assert_eq!(made.status.as_u16(), 201, "{kind}: {}", made.text);
        let made = made.json();
        let path = format!("/reviews/{}", made["id"].as_str().unwrap());
        assert_ne!(made["changes"], json!([]), "{kind}");
        let decide = json!({ "action": "approve", "digest": made["digest"] });
        rita.post(&path, decide).await.expect(200);
    }
    for (query, left) in [
        ("SELECT count(*) FROM collections", 0),
        (
            "SELECT count(*) FROM pages WHERE published_at IS NOT NULL AND deleted_at IS NULL",
            0,
        ),
        ("SELECT count(*) FROM site_appearance WHERE revision = 1", 1),
        (
            "SELECT count(*) FROM forms WHERE active AND title = 'Survey'",
            1,
        ),
        (
            "SELECT count(*) FROM forms WHERE active AND title = 'Old'",
            1,
        ),
        ("SELECT count(*) FROM forms WHERE active", 2),
        ("SELECT count(*) FROM media", 0),
    ] {
        let count: i64 = sqlx::query_scalar(query)
            .fetch_one(&app.pool)
            .await
            .unwrap();
        assert_eq!(count, left, "{query}");
    }
    assert!(!stored.exists(), "the file goes with its row");
    let again = json!({ "kind": "form.open", "targetId": closed });
    eddie.post("/sites/s/reviews", again).await.expect(422);
    let mut secret = survey("Mail");
    secret["settings"] = json!({ "smtpPassword": "hunter2" });
    let secret = json!({ "kind": "form.create", "change": secret });
    eddie.post("/sites/s/reviews", secret).await.expect(422);
    let home = json!({ "kind": "page.home", "targetId": second });
    eddie.post("/sites/s/reviews", home).await.expect(404);
    assert_eq!(app.events("page.home").await, ["page.home"]);
    assert_eq!(
        app.events("item.%").await,
        ["item.create", "item.create", "item.trash"],
        "the change itself is recorded under the approver"
    );
}

#[tokio::test]
async fn names_of_the_look_wait_for_approval_with_its_colours() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let eddie = app.person("eddie", "editor").await;
    let rita = app.person("rita", "reviewer").await;
    require_approval(&owner).await;
    let mut change = appearance(0, "Home");
    change["own"] = json!({ "colors": [{ "id": "sand", "name": "Sand", "value": "#eeddcc" }] });
    let ask = json!({ "kind": "appearance.update", "change": change });
    let made = eddie.post("/sites/s/reviews", ask).await.expect(201).json();
    assert!(made["changes"].to_string().contains("#eeddcc"), "{made}");
    let path = format!("/reviews/{}", made["id"].as_str().unwrap());
    let decide = json!({ "action": "approve", "digest": made["digest"] });
    rita.post(&path, decide).await.expect(200);
    let names = owner.get("/sites/s/design").await.expect(200).json();
    assert_eq!(names["own"], change["own"]);
}

/// Whoever may publish may change the menu, and nothing else of the look. So
/// two such people settle a change of the menu between them.
#[tokio::test]
async fn a_change_of_the_menu_needs_nobody_who_may_change_the_design() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let wim = app.person("wim", "editor").await;
    let eddie = app.person("eddie", "editor").await;
    let rita = app.person("rita", "reviewer").await;
    let cora = app.person("cora", "contributor").await;
    sqlx::query("UPDATE users SET may_design = 0")
        .execute(&app.pool)
        .await
        .unwrap();
    require_approval(&owner).await;
    let menu = json!({ "revision": 0, "links": appearance(0, "Home")["links"] });
    wim.put("/sites/s/menu", menu).await.expect(409);
    let look = async || owner.get("/sites/s/appearance").await.json();
    let desk = async |who: &Person| {
        let desk = who.get("/sites/s/desk").await.expect(200).json();
        let waiting = desk["waiting"].as_array().unwrap().iter();
        waiting.filter(|row| row["kind"] == "request").count()
    };
    let ask = async |who: &Person, change: Value| {
        let ask = json!({ "kind": "appearance.update", "change": change });
        let made = who.post("/sites/s/reviews", ask).await.expect(201).json();
        let path = format!("/reviews/{}", made["id"].as_str().unwrap());
        let decide = json!({ "action": "approve", "digest": made["digest"] });
        (made, path, decide)
    };
    for (who, label) in [(&rita, "Start"), (&eddie, "Home")] {
        let mut change = look().await;
        change["links"] = appearance(0, label)["links"].clone();
        let (made, path, decide) = ask(&wim, change).await;
        assert_eq!(made["title"], "Change the menu");
        assert_eq!(desk(who).await, 1);
        who.post(&path, decide).await.expect(200);
        assert_eq!(look().await["links"][0]["label"], label);
    }

    // One of the two has to be allowed to publish.
    let mut change = look().await;
    change["links"] = json!([]);
    let (_, path, decide) = ask(&cora, change).await;
    assert_eq!(desk(&rita).await, 0);
    let refused = rita.post(&path, decide.clone()).await.expect(403);
    assert!(refused.text.contains("An editor must"), "{}", refused.text);
    eddie.post(&path, decide).await.expect(200);

    // Anything beside the menu is design, also together with it.
    let mut change = look().await;
    change["links"] = appearance(0, "Home")["links"].clone();
    change["footer"] = json!({ "text": "All rights reserved", "menu": true });
    let (made, path, decide) = ask(&wim, change).await;
    assert_eq!(made["title"], "Change the site appearance");
    assert_eq!(desk(&eddie).await, 0);
    assert_eq!(eddie.get(&path).await.json()["conflict"], "design");
    let refused = eddie.post(&path, decide.clone()).await.expect(403);
    let told = "Somebody who may change the design";
    assert!(refused.text.contains(told), "{}", refused.text);
    assert_eq!(look().await["links"], json!([]));
    assert_eq!(desk(&owner).await, 1);
    owner.post(&path, decide).await.expect(200);
}

#[tokio::test]
async fn an_owner_may_not_be_asked_to_trust_an_editors_head_html() {
    let app = App::new().await;
    let eddie = app.person("eddie", "editor").await;
    let mut change = appearance(0, "Home");
    change["head_html"] = json!("<meta name=\"google-site-verification\" content=\"x\">");
    let ask = json!({ "kind": "appearance.update", "change": change });
    eddie.post("/sites/s/reviews", ask).await.expect(403);
    let mut plugins = appearance(0, "Home");
    plugins["plugins"] = json!(["reading-time"]);
    eddie.put("/sites/s/appearance", plugins).await.expect(403);
}

#[tokio::test]
async fn analytics_and_fonts_follow_the_rules_of_the_appearance() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let eddie = app.person("eddie", "editor").await;
    let rita = app.person("rita", "reviewer").await;
    let services = "/sites/s/analytics/providers";
    let tags = json!({ "tags": [{ "provider": "plausible", "id": "acme.test" }] });
    eddie.put(services, tags.clone()).await.expect(403);
    let mut hidden = appearance(0, "Home");
    hidden["analytics"] = tags["tags"].clone();
    let ask = json!({ "kind": "appearance.update", "change": hidden });
    eddie.post("/sites/s/reviews", ask).await.expect(403);

    require_approval(&owner).await;
    let stopped = owner.put(services, tags.clone()).await;
    assert_eq!(stopped.expect(409).json()["error"], "approval_required");
    owner
        .call_with(Method::PUT, services, tags.clone(), &[BYPASS])
        .await
        .expect(200);
    let row = &app.audit("appearance.update").await[0];
    assert_eq!(row.2.as_deref(), Some("analytics"));
    assert_eq!(app.audit("approval.bypass").await.len(), 1);

    // Whoever decides sees how the font will be served.
    let mut change = appearance(1, "Home");
    change["webfont_url"] = json!("https://fonts.bunny.net/css?family=inter");
    let ask = json!({ "kind": "appearance.update", "change": change });
    let made = eddie.post("/sites/s/reviews", ask).await.expect(201).json();
    assert!(made.to_string().contains("not reachable"), "{made}");
    let decide = json!({ "action": "approve", "digest": made["digest"] });
    let path = format!("/reviews/{}", made["id"].as_str().unwrap());
    rita.post(&path, decide).await.expect(200);
    let doc = owner.get("/sites/s/appearance").await.expect(200).json();
    assert!(doc["webfont"]["reason"].is_string(), "{doc}");
    assert_eq!(doc["webfont_family"], "\"Inter\", sans-serif");
    assert_eq!(doc["analytics"], tags["tags"]);

    // Fetching the files again changes nothing that would need approval.
    let again = eddie.post("/sites/s/appearance/webfont", json!({})).await;
    assert_eq!(again.expect(200).json()["revision"], 3);
}

#[tokio::test]
async fn whoever_scheduled_a_page_hears_how_it_ended() {
    let app = App::new().await;
    let ann = app.person("ann", "editor").await;
    let ben = app.person("ben", "editor").await;
    let page = app.page("launch").await;
    let schedule = format!("/pages/{page}/schedule");

    let body = later(&ann, &page).await;
    ann.post(&schedule, body.clone()).await.expect(200);
    // Moving your own schedule is not news.
    ann.post(&schedule, body.clone()).await.expect(200);
    assert!(notices(&ann).await.is_empty());
    ben.delete(&schedule).await.expect(204);
    let told = notices(&ann).await;
    assert_eq!(told[0].0, "schedule_cancelled");
    assert!(told[0].1.contains("1 Jan 2099, 12:30 UTC"), "{}", told[0].1);
    assert_eq!(app.events("page.schedule.cancel").await.len(), 1);

    ann.post(&schedule, body).await.expect(200);
    // What others write stays out of the plan, and somebody who wants to see
    // it reviewed does not end it either, until the moment comes.
    let approval = format!("/pages/{page}/approval");
    let plans = async || {
        let mut all = notices(&ann).await;
        all.retain(|(kind, _)| kind.starts_with("schedule"));
        all
    };
    rename(&ben, &page, "Launch!").await.expect(200);
    let now = ben.get(&approval).await.expect(200).json();
    let ask = json!({ "action": "submit", "revision": now["revision"], "note": "New name" });
    ben.post(&approval, ask).await.expect(200);
    crate::publish::schedule::fire_due(&app.state, 0)
        .await
        .unwrap();
    assert_eq!(plans().await.len(), 1);
    crate::publish::schedule::fire_due(&app.state, i64::MAX)
        .await
        .unwrap();
    let told = plans().await;
    assert_eq!(told[0].0, "schedule_stale");
    assert!(
        told[0].1.contains("nobody has approved it"),
        "{}",
        told[0].1
    );
    assert_eq!(app.events("page.schedule.stale").await.len(), 1);
    crate::publish::schedule::fire_due(&app.state, i64::MAX)
        .await
        .unwrap();
    assert_eq!(plans().await.len(), 2, "said once");
    let owner = app.person("olga", "owner").await;
    let now = owner.get(&approval).await.expect(200).json();
    let withdraw = json!({ "action": "withdraw", "revision": now["revision"] });
    owner.post(&approval, withdraw).await.expect(200);

    let mut again = later(&ann, &page).await;
    again["seen"] = ann.seen(&format!("/pages/{page}")).await;
    ann.post(&schedule, again).await.expect(200);
    sqlx::query("UPDATE users SET role = 'viewer' WHERE name = 'ann'")
        .execute(&app.pool)
        .await
        .unwrap();
    crate::publish::schedule::fire_due(&app.state, i64::MAX)
        .await
        .unwrap();
    assert_eq!(notices(&ann).await[0].0, "schedule_failed");
    let failed = app.audit("page.schedule.failed").await;
    assert!(failed[0].2.as_deref().unwrap().contains("can no longer"));

    ben.post(&schedule, later(&ben, &page).await)
        .await
        .expect(200);
    crate::publish::schedule::fire_due(&app.state, i64::MAX)
        .await
        .unwrap();
    assert_eq!(notices(&ben).await[0].0, "schedule_published");
}

/// Somebody agrees to what is planned. That goes online then, also when the
/// draft has moved on.
#[tokio::test]
async fn a_plan_goes_as_it_was_approved() {
    let app = App::new().await;
    let ann = app.person("ann", "editor").await;
    let ben = app.person("ben", "editor").await;
    let page = app.page("launch").await;
    ann.post(&format!("/pages/{page}/schedule"), later(&ann, &page).await)
        .await
        .expect(200);
    let approval = format!("/pages/{page}/approval");
    for (person, action) in [(&ann, "submit"), (&ben, "approve")] {
        let now = person.get(&approval).await.expect(200).json();
        let step = json!({ "action": action, "revision": now["revision"] });
        person.post(&approval, step).await.expect(200);
    }
    rename(&ben, &page, "Something else").await.expect(200);
    crate::publish::schedule::fire_due(&app.state, i64::MAX)
        .await
        .unwrap();
    assert_eq!(notices(&ann).await[0].0, "schedule_published");
    let live: (String, String) = sqlx::query_as("SELECT published_title, title FROM pages")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(live, ("launch".into(), "Something else".into()));
    // Whoever planned it hears that visitors do not see the rest, and whose it is.
    let told = || async {
        let sql = "SELECT detail FROM editorial_notifications ORDER BY rowid DESC LIMIT 1";
        let detail: String = sqlx::query_scalar(sql).fetch_one(&app.pool).await.unwrap();
        detail.split_once(". ").unwrap().1.to_owned()
    };
    assert_eq!(
        told().await,
        "What ben changed after that is not online yet."
    );

    // The version of now takes the same time.
    let withdraw =
        json!({ "action": "withdraw", "revision": ann.get(&approval).await.json()["revision"] });
    app.person("eve", "owner")
        .await
        .post(&approval, withdraw)
        .await;
    let mut now = later(&ann, &page).await;
    now["seen"] = ann.seen(&format!("/pages/{page}")).await;
    ann.post(&format!("/pages/{page}/schedule"), now)
        .await
        .expect(200);
    rename(&ann, &page, "A third name").await.expect(200);
    rename(&ben, &page, "A fourth name").await.expect(200);
    let plan = ann.get(&format!("/pages/{page}/schedule")).await.json();
    assert_eq!(plan["current"], false);
    let mut now = later(&ann, &page).await;
    now["seen"] = ann.seen(&format!("/pages/{page}")).await;
    ann.post(&format!("/pages/{page}/schedule"), now)
        .await
        .expect(200);
    crate::publish::schedule::fire_due(&app.state, i64::MAX)
        .await
        .unwrap();
    let live: String = sqlx::query_scalar("SELECT published_title FROM pages")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(live, "A fourth name");
    let sql = "SELECT detail FROM editorial_notifications ORDER BY rowid DESC LIMIT 1";
    let detail: String = sqlx::query_scalar(sql).fetch_one(&app.pool).await.unwrap();
    assert!(!detail.contains("not online yet"), "{detail}");
}

#[tokio::test]
async fn nobody_is_named_for_a_schedule_that_a_restore_ended() {
    let app = App::new().await;
    let ann = app.person("ann", "editor").await;
    let cora = app.person("cora", "contributor").await;
    for (title, reason) in [
        ("Edited", None),
        ("Restored", Some("a backup was restored")),
    ] {
        let page = app.page(&title.to_lowercase()).await;
        rename(&cora, &page, title).await.expect(200);
        let schedule = format!("/pages/{page}/schedule");
        let mut body = later(&ann, &page).await;
        body["seen"] = ann.seen(&format!("/pages/{page}")).await;
        ann.post(&schedule, body).await.expect(200);
        sqlx::query("UPDATE schedules SET status = 'stale', reason = ? WHERE target_id = ?")
            .bind(reason)
            .bind(&page)
            .execute(&app.pool)
            .await
            .unwrap();
        crate::publish::schedule::fire_due(&app.state, 0)
            .await
            .unwrap();
    }
    let actors: Vec<Option<String>> = sqlx::query_scalar(
        "SELECT u.name FROM audit_log a LEFT JOIN users u ON u.id = a.actor
         WHERE a.event = 'page.schedule.stale' ORDER BY a.id",
    )
    .fetch_all(&app.pool)
    .await
    .unwrap();
    assert_eq!(actors, [Some("cora".to_owned()), None]);
}

#[tokio::test]
async fn a_policy_switched_on_later_still_binds_a_waiting_schedule() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let ann = app.person("ann", "editor").await;
    let page = app.page("launch").await;
    let schedule = format!("/pages/{page}/schedule");
    ann.post(&schedule, later(&ann, &page).await)
        .await
        .expect(200);
    require_approval(&owner).await;
    crate::publish::schedule::fire_due(&app.state, i64::MAX)
        .await
        .unwrap();
    let live: Option<i64> = sqlx::query_scalar("SELECT published_at FROM pages")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert!(live.is_none());
    let told = notices(&ann).await;
    assert_eq!(told[0].0, "schedule_stale");
    assert!(told[0].1.contains("nobody has approved it"));
}

async fn outbox(app: &App) -> Vec<(String, String, String)> {
    sqlx::query_as("SELECT recipient, subject, body FROM mail_outbox ORDER BY id")
        .fetch_all(&app.pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn a_site_uses_the_mail_of_the_server_until_it_has_its_own_or_wants_none() {
    let (port, mut letters) = crate::testkit::letter_box().await;
    let app = App::with(|config| config.host = crate::testkit::mail_to(port)).await;
    let config = app.state.config.clone();
    crate::mail::note_server(&config, &app.pool).await.unwrap();
    let owner = app.person("olga", "owner").await;
    let ann = app.person("ann", "editor").await;
    sqlx::query("UPDATE users SET email = name || '@studio.test'")
        .execute(&app.pool)
        .await
        .unwrap();
    let comments = format!("/pages/{}/comments", app.page("about").await);
    let say = |text: &str| json!({ "body": text });
    let ways = |view: &Value| {
        let from = view["server"]["from"].as_str().map(str::to_owned);
        (view["enabled"] == true, view["fromServer"] == true, from)
    };
    let server = || Some("post@host.test".to_owned());

    let view = owner.get("/sites/s/mail").await.expect(200);
    assert_eq!(ways(&view.json()), (false, true, server()));
    assert!(
        !view.text.contains("127.0.0.1"),
        "where it is concerns nobody"
    );
    ann.post(&comments, say("One")).await.expect(200);
    let later = gesso_db::now_ms() + 1;
    crate::mail::send_due(&app.state, later).await.unwrap();
    let letter = letters.try_recv().unwrap();
    assert!(letter.contains("To: olga@studio.test") && letter.contains("ann commented"));
    let tried = owner
        .post("/sites/s/mail/test", Value::Null)
        .await
        .expect(200);
    assert_eq!(tried.json()["sent"], true, "{}", tried.text);

    // Off is off, also after the next start.
    let off = json!({ "enabled": false, "fromServer": false });
    let view = owner.put("/sites/s/mail", off).await.expect(200).json();
    assert_eq!(ways(&view), (false, false, server()));
    crate::mail::note_server(&config, &app.pool).await.unwrap();
    ann.post(&comments, say("Two")).await.expect(200);
    assert!(outbox(&app).await.is_empty());

    let own = json!({ "enabled": true, "from": "own@studio.test", "smtpHost": "mail.studio.test" });
    let view = owner.put("/sites/s/mail", own).await.expect(200).json();
    assert_eq!(ways(&view), (true, false, server()));
    let back = json!({ "enabled": false, "fromServer": true });
    let view = owner.put("/sites/s/mail", back).await.expect(200).json();
    assert_eq!(ways(&view), (false, true, server()));
    let said: Vec<_> = app
        .audit("site.mail")
        .await
        .into_iter()
        .map(|a| a.2)
        .collect();
    assert_eq!(said.len(), 3);
    assert_eq!(said[0].as_deref(), Some("disabled"));
    assert_eq!(
        said[2].as_deref(),
        Some("enabled with the mail server of this server")
    );

    // A server that lost its settings sends nothing, and nothing waits for it.
    let mut without = crate::config::test_config();
    without.host = Default::default();
    crate::mail::note_server(&without, &app.pool).await.unwrap();
    ann.post(&comments, say("Three")).await.expect(200);
    assert!(outbox(&app).await.is_empty());
}

#[tokio::test]
async fn mail_follows_the_site_setting_and_each_persons_choice() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let ann = app.person("ann", "editor").await;
    let ben = app.person("ben", "editor").await;
    sqlx::query("UPDATE users SET email = name || '@studio.test'")
        .execute(&app.pool)
        .await
        .unwrap();
    let comments = format!("/pages/{}/comments", app.page("about").await);
    let say = |text: &str| json!({ "body": text });
    ann.post(&comments, say("One")).await.expect(200);
    assert!(
        outbox(&app).await.is_empty(),
        "off until an owner sets it up"
    );

    let mail = json!({ "enabled": true });
    owner.put("/sites/s/mail", mail).await.expect(422);
    let mail = json!({
        "enabled": true, "from": "site@studio.test", "smtpHost": "mail.studio.test",
        "smtpUsername": "site", "smtpPassword": "S3cr3t-SMTP",
    });
    ann.put("/sites/s/mail", mail.clone()).await.expect(403);
    let saved = owner.put("/sites/s/mail", mail).await.expect(200);
    assert!(!saved.text.contains("S3cr3t") && saved.json()["smtpConfigured"] == true);
    let stored: String = sqlx::query_scalar("SELECT settings FROM site_mail")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert!(!stored.contains("S3cr3t"), "sealed in the database");
    // Pointing the settings at another server must not send it the password.
    let moved = json!({ "smtpHost": "mail.evil.test" });
    let moved = owner.put("/sites/s/mail", moved).await.expect(200);
    assert_eq!(moved.json()["smtpConfigured"], false);
    let detail = &app.audit("site.mail").await[1].2;
    assert_eq!(detail.as_deref(), Some("smtpHost, smtpPassword"));

    let mut wants = json!({
        "mentions": true, "comments": false, "reviews": true, "schedules": true, "forms": false,
    });
    ben.put("/notifications/preferences", wants.clone())
        .await
        .expect(200);
    ann.post(&comments, say("Two")).await.expect(200);
    ann.post(&comments, say("@ben see <this>"))
        .await
        .expect(200);
    let sent = outbox(&app).await;
    let to: Vec<_> = sent.iter().map(|m| (m.0.as_str(), m.1.as_str())).collect();
    assert_eq!(
        to,
        [
            ("olga@studio.test", "ann commented on \"about\""),
            ("ben@studio.test", "ann mentioned you on \"about\""),
            ("olga@studio.test", "ann commented on \"about\""),
        ]
    );
    assert!(sent[1].2.contains("> @ben see <this>"));
    assert!(sent[1].2.contains("http://localhost:4848/editor/?page="));
    assert_eq!(notices(&ben).await[0].0, "mention");

    // Responses are mailed only on request, only to owners, and without answers.
    let fields = json!([{ "label": "Email", "kind": "text", "required": false }]);
    let form = json!({ "title": "Contact", "fields": fields, "settings": {} });
    let form = owner.post("/sites/s/forms", form).await.expect(201).json();
    let form = format!("/forms/{}", form["id"].as_str().unwrap());
    app.submit(&form, "field0=private%40person.test").await;
    assert_eq!(outbox(&app).await.len(), 3);
    wants["forms"] = json!(true);
    for person in [&owner, &ben] {
        person
            .put("/notifications/preferences", wants.clone())
            .await
            .expect(200);
    }
    app.submit(&form, "field0=private%40person.test").await;
    let sent = outbox(&app).await;
    assert_eq!(sent.len(), 4);
    assert_eq!(sent[3].0, "olga@studio.test");
    assert!(!sent[3].2.contains("private"));

    // The first screen has the words of a comment, as the mail does.
    let desk = ben.get("/sites/s/desk").await.expect(200).json();
    assert_eq!(desk["waiting"][0]["note"], "@ben see <this>", "{desk}");
    // An item opens on its fields, which say what should change.
    let (_, item) = posts(&owner).await;
    let path = format!("/items/{item}");
    let title = json!({ "data": { "title": "Two" } });
    ann.patch(&path, title).await.expect(200);
    let path = format!("{path}/approval");
    for (person, action) in [(&ann, "submit"), (&ben, "request_changes")] {
        let revision = person.get(&path).await.json()["revision"].clone();
        let ask = json!({ "action": action, "revision": revision, "note": "Shorter" });
        person.post(&path, ask).await.expect(200);
    }
    let sent = outbox(&app).await;
    let of = |action: &str| {
        let mail = sent.iter().find(|mail| mail.1.contains(action)).unwrap();
        mail.2.contains(&format!("?item={item}\n"))
    };
    assert!(of("asked for changes") && !of("review"), "{sent:?}");

    owner
        .put("/sites/s/mail", json!({ "enabled": false }))
        .await
        .expect(200);
    assert!(outbox(&app).await.is_empty(), "nothing old goes out later");
}

/// News of the same millisecond stay in the order in which they were made.
#[tokio::test]
async fn the_bell_keeps_the_order_of_one_moment() {
    let app = App::new().await;
    let ann = app.person("ann", "editor").await;
    let ben = app.person("ben", "editor").await;
    let comments = format!("/pages/{}/comments", app.page("about").await);
    for turn in 0..6 {
        let body = if turn % 2 == 0 { "Plain" } else { "@ben look" };
        ann.post(&comments, json!({ "body": body }))
            .await
            .expect(200);
    }
    sqlx::query("UPDATE editorial_notifications SET created_at = '2026-01-01T00:00:00.000Z'")
        .execute(&app.pool)
        .await
        .unwrap();
    let kinds: Vec<_> = notices(&ben).await.into_iter().map(|n| n.0).collect();
    let pair = ["mention", "comment"];
    assert_eq!(kinds, [pair, pair, pair].concat());
}

/// What the worker would send at this moment, in the order of the outbox.
async fn goes_out(app: &App) -> Vec<(String, String)> {
    let mut all = Vec::new();
    while let Some(mail) = crate::mail::next(&app.state, gesso_db::now_ms())
        .await
        .unwrap()
    {
        all.push((mail.recipient, mail.subject));
    }
    all
}

#[tokio::test]
async fn a_mail_goes_only_while_its_member_and_its_subject_are_there() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let ann = app.person("ann", "editor").await;
    let mut people = Vec::new();
    for name in ["gone", "lowered", "silent", "moved", "stays"] {
        people.push(app.person(name, "editor").await);
    }
    let [gone, lowered, silent, moved, _] = people.as_slice() else {
        unreachable!()
    };
    sqlx::query("UPDATE users SET email = name || '@studio.test' WHERE name <> 'olga'")
        .execute(&app.pool)
        .await
        .unwrap();
    let mail = json!({
        "enabled": true, "from": "site@studio.test", "smtpHost": "mail.invalid",
    });
    owner.put("/sites/s/mail", mail).await.expect(200);
    let page = app.page("about").await;
    let comments = format!("/pages/{page}/comments");
    let secret = json!({ "body": "@gone @lowered @silent @moved @stays the date is 3 March" });
    ann.post(&comments, secret).await.expect(200);
    assert_eq!(outbox(&app).await.len(), 5);

    sqlx::query("DELETE FROM users WHERE id = ?")
        .bind(&gone.id)
        .execute(&app.pool)
        .await
        .unwrap();
    let left = outbox(&app).await;
    assert_eq!(left.len(), 4, "it went with the member");
    for (person, sql) in [
        (lowered, "UPDATE users SET role = 'viewer' WHERE id = ?"),
        (
            moved,
            "UPDATE users SET email = 'new@studio.test' WHERE id = ?",
        ),
    ] {
        sqlx::query(sql)
            .bind(&person.id)
            .execute(&app.pool)
            .await
            .unwrap();
    }
    let wants = json!({
        "mentions": false, "comments": true, "reviews": true, "schedules": true, "forms": false,
    });
    silent
        .put("/notifications/preferences", wants)
        .await
        .expect(200);
    let mut sent = goes_out(&app).await;
    sent.sort();
    let subject = "ann mentioned you on \"about\"".to_owned();
    assert_eq!(
        sent,
        [
            ("new@studio.test".to_owned(), subject.clone()),
            ("stays@studio.test".to_owned(), subject)
        ]
    );
    assert_eq!(outbox(&app).await.len(), 2, "the others are not kept");

    // A page in the trash, a review that was called off, a deleted form.
    let empty = async || {
        sqlx::query("DELETE FROM mail_outbox")
            .execute(&app.pool)
            .await
            .unwrap();
    };
    empty().await;
    ann.post(&comments, json!({ "body": "@stays look" }))
        .await
        .expect(200);
    ann.delete(&format!("/pages/{page}")).await.expect(204);
    assert!(goes_out(&app).await.is_empty(), "nothing to look at");

    let page = app.page("plans").await;
    review(&ann, &page, "submit").await.expect(200);
    assert!(!outbox(&app).await.is_empty());
    review(&owner, &page, "withdraw").await.expect(200);
    let asked = goes_out(&app).await;
    assert!(
        asked
            .iter()
            .all(|(_, subject)| !subject.contains("asked for a review")),
        "{asked:?}"
    );
}

#[tokio::test]
async fn a_mail_about_a_response_goes_with_its_form() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    sqlx::query("UPDATE users SET email = 'olga@studio.test'")
        .execute(&app.pool)
        .await
        .unwrap();
    let mail = json!({
        "enabled": true, "from": "site@studio.test", "smtpHost": "mail.invalid",
    });
    owner.put("/sites/s/mail", mail).await.expect(200);
    let wants = json!({
        "mentions": true, "comments": true, "reviews": true, "schedules": true, "forms": true,
    });
    owner
        .put("/notifications/preferences", wants)
        .await
        .expect(200);
    let fields = json!([{ "label": "Email", "kind": "text", "required": false }]);
    let form = json!({ "title": "Contact", "fields": fields, "settings": {} });
    let form = owner.post("/sites/s/forms", form).await.expect(201).json();
    let form = format!("/forms/{}", form["id"].as_str().unwrap());
    app.submit(&form, "field0=x").await;
    assert_eq!(outbox(&app).await.len(), 1);
    sqlx::query("DELETE FROM forms")
        .execute(&app.pool)
        .await
        .unwrap();
    assert!(outbox(&app).await.is_empty());
}

#[tokio::test]
async fn visitors_cannot_fill_the_mail_queue_for_the_team() {
    use crate::mail::{queue_in, About, Mail};
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    sqlx::query("UPDATE users SET email = 'a@studio.test'")
        .execute(&app.pool)
        .await
        .unwrap();
    let fields = json!([{ "label": "Email", "kind": "text", "required": false }]);
    let form = json!({ "title": "Contact", "fields": fields, "settings": {} });
    let form = owner.post("/sites/s/forms", form).await.expect(201).json();
    let form = form["id"].as_str().unwrap();
    sqlx::query(
        "WITH n(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM n WHERE n < 1001)
         INSERT INTO mail_outbox (site_id, recipient, subject, body, next_attempt_at, created_at)
         SELECT ?, 'a@studio.test', 'New response', '', 9e15, 1 FROM n",
    )
    .bind(SITE)
    .execute(&app.pool)
    .await
    .unwrap();
    let mut conn = app.pool.acquire().await.unwrap();
    for (subject, about) in [("Response", About::Form(form)), ("Review", About::Account)] {
        let mail = Mail {
            site: SITE,
            to: &owner.id,
            about,
            subject,
            body: "",
        };
        queue_in(&mut conn, mail).await.unwrap();
    }
    drop(conn);
    let sent = outbox(&app).await;
    assert_eq!(sent.len(), 1002);
    assert_eq!(sent[1001].1, "Review");
}

#[tokio::test]
async fn a_new_mail_wakes_whoever_sends_them() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    sqlx::query("UPDATE users SET email = 'a@studio.test'")
        .execute(&app.pool)
        .await
        .unwrap();
    let worker = tokio::spawn(crate::mail::run(app.state.clone()));
    let nap = || tokio::time::sleep(std::time::Duration::from_millis(100));
    nap().await;
    let mut conn = gesso_db::turn(&app.pool).await.unwrap();
    let mail = crate::mail::Mail {
        site: SITE,
        to: &owner.id,
        about: crate::mail::About::Account,
        subject: "Hi",
        body: "Text",
    };
    crate::mail::queue_in(&mut conn, mail).await.unwrap();
    drop(conn);
    // This site has no mail server, so the mail is given up at once.
    let given_up = async {
        let sql = "SELECT count(*) FROM mail_outbox WHERE status = 'failed'";
        while sqlx::query_scalar::<_, i64>(sql)
            .fetch_one(&app.pool)
            .await
            .unwrap()
            == 0
        {
            nap().await;
        }
    };
    let given_up = tokio::time::timeout(std::time::Duration::from_secs(10), given_up);
    assert!(given_up.await.is_ok(), "nobody looked at the mail");
    worker.abort();
}

#[tokio::test]
async fn mail_that_cannot_be_sent_is_retried_and_then_listed() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    sqlx::query("UPDATE users SET email = 'a@studio.test'")
        .execute(&app.pool)
        .await
        .unwrap();
    // Port 25 of a name that does not resolve: every attempt fails.
    let mail = json!({
        "enabled": true, "from": "site@studio.test", "smtpHost": "mail.invalid",
    });
    owner.put("/sites/s/mail", mail).await.expect(200);
    let mut conn = app.pool.acquire().await.unwrap();
    let mail = |subject| crate::mail::Mail {
        site: SITE,
        to: &owner.id,
        about: crate::mail::About::Account,
        subject,
        body: "Text",
    };
    let first = mail("Hi\r\nBcc: x@y.z");
    crate::mail::queue_in(&mut conn, first).await.unwrap();
    drop(conn);
    assert_eq!(outbox(&app).await[0].1, "HiBcc: x@y.z", "one header only");
    let mut now = gesso_db::now_ms();
    for attempt in 1..=6 {
        crate::mail::send_due(&app.state, now).await.unwrap();
        let (status, attempts): (String, i64) =
            sqlx::query_as("SELECT status, attempts FROM mail_outbox")
                .fetch_one(&app.pool)
                .await
                .unwrap();
        assert_eq!(attempts, attempt);
        assert_eq!(status, if attempt < 6 { "pending" } else { "failed" });
        now += 7 * 3_600_000;
    }
    let seen = owner.get("/sites/s/mail").await.expect(200).json();
    assert_eq!(seen["waiting"], 0);
    assert_eq!(seen["failures"][0]["recipient"], "a@studio.test");

    // While its server cannot even be looked up, nothing was tried.
    use crate::ai::{egress::Feature, names::waits};
    waits::fill(Feature::Mail, None, "post", 4).await;
    let mut conn = app.pool.acquire().await.unwrap();
    crate::mail::queue_in(&mut conn, mail("Second"))
        .await
        .unwrap();
    drop(conn);
    let now = gesso_db::now_ms();
    crate::mail::send_due(&app.state, now).await.unwrap();
    let left: (String, i64, Option<String>, i64) = sqlx::query_as(
        "SELECT status, attempts, error, next_attempt_at FROM mail_outbox
         WHERE subject = 'Second'",
    )
    .fetch_one(&app.pool)
    .await
    .unwrap();
    assert_eq!(left, ("pending".into(), 0, None, now + 5_000));
}

#[tokio::test]
async fn the_inbox_shows_open_work_only() {
    let app = App::new().await;
    let ann = app.person("ann", "editor").await;
    let cora = app.person("cora", "contributor").await;
    let (gone, page) = (app.page("gone").await, app.page("here").await);
    for page in [&gone, &page] {
        let body = json!({ "body": "Look" });
        ann.post(&format!("/pages/{page}/comments"), body)
            .await
            .expect(200);
        review(&ann, page, "submit").await.expect(200);
    }
    ann.delete(&format!("/pages/{gone}")).await.expect(204);
    let ask = json!({ "kind": "page.trash", "targetId": page });
    cora.post("/sites/s/reviews", ask).await.expect(201);
    let inbox = ann.get("/sites/s/inbox").await.expect(200).json();
    for list in ["comments", "reviews"] {
        assert_eq!(inbox[list].as_array().unwrap().len(), 1, "{list}");
        assert_eq!(inbox[list][0]["pageId"], page.as_str());
    }
    assert_eq!(inbox["requests"][0]["title"], "Move \"here\" to the trash");
    assert_eq!(inbox["requests"][0]["requestedBy"], "cora");
    let row = &inbox["reviews"][0];
    assert_eq!(row["by"], "ann");
    assert!(row["at"].as_i64().unwrap() > 0);
    let people = cora.get("/people").await.expect(200).json();
    assert_eq!(people["people"][0]["name"], "ann");
}

#[tokio::test]
async fn sign_out_and_settings_changes_are_recorded() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    owner
        .call(
            Method::PATCH,
            &format!("/api/editor/sites/{SITE}"),
            json!({ "name": "Studio 2" }),
        )
        .await
        .expect(200);
    owner
        .put("/sites/s/appearance", appearance(0, "Home"))
        .await
        .expect(200);
    owner
        .put("/sites/s/metrics", json!({ "enabled": true }))
        .await
        .expect(200);
    require_approval(&owner).await;
    owner
        .call(Method::POST, "/api/auth/logout", json!({}))
        .await
        .expect(200);
    for (event, detail) in [
        ("site.rename", Some("name from \"Studio\" to \"Studio 2\"")),
        ("appearance.update", Some("links")),
        ("site.metrics", Some("enabled")),
        ("site.policy", Some("approval required")),
        ("logout", None),
    ] {
        let rows = app.audit(event).await;
        assert_eq!(rows.len(), 1, "{event}");
        assert_eq!(rows[0].1.as_deref(), Some("olga"), "{event}");
        assert_eq!(rows[0].2.as_deref(), detail, "{event}");
    }
}

#[tokio::test]
async fn site_settings_changes_are_recorded_with_old_and_new_values() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let save = |body: Value| owner.patch("/sites/s", body);
    save(json!({ "publicUrl": "https://one.test", "lang": "pt-BR" }))
        .await
        .expect(200);
    save(json!({ "publicUrl": "https://two.test" }))
        .await
        .expect(200);
    save(json!({ "publicUrl": "https://two.test" }))
        .await
        .expect(200);
    save(json!({ "name": "New name" })).await.expect(200);
    let details: Vec<_> = app
        .audit("site.settings")
        .await
        .into_iter()
        .map(|entry| entry.2.unwrap_or_default())
        .collect();
    assert_eq!(
        details,
        [
            "language from \"en\" to \"pt-BR\"; public address from none to \"https://one.test\"",
            "public address from \"https://one.test\" to \"https://two.test\"",
        ]
    );
    assert_eq!(app.audit("site.rename").await.len(), 1);
}

#[tokio::test]
async fn the_audit_log_reads_as_what_somebody_did() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let ann = app.person("ann", "editor").await;
    let page = app.page("prices").await;
    let changes = format!("/sites/s/pages/{page}/changes");
    let root: String = sqlx::query_scalar("SELECT tree_json ->> 'id' FROM pages WHERE id = ?")
        .bind(&page)
        .fetch_one(&app.pool)
        .await
        .unwrap();
    let heading = new_id();
    let insert = json!({ "op": "insert", "parent": root, "index": 0, "node": {
        "id": heading, "kind": "heading", "props": { "text": "New", "level": 2 }, "children": []
    } });
    let mut ops = vec![insert];
    for text in ["F", "Fr", "Fre", "Fres", "Fresh", "Fresh bread"] {
        ops.push(json!({ "op": "set", "id": heading, "prop": "text", "value": text }));
    }
    for op in ops {
        let body = json!({ "keep": true, "patch": [op] });
        ann.post(&changes, body).await.expect(201);
    }
    let log = owner.get("/audit").await.expect(200).json();
    let row = &log["entries"][0];
    assert_eq!(row["event"], "change_keep");
    assert_eq!(row["edits"], 7, "{log}");
    assert!(row["since"].as_i64().unwrap() <= row["at"].as_i64().unwrap());
    assert_eq!(app.audit("change_%").await.len(), 1, "one sitting, one row");

    // A suggestion, and what became of it.
    let op = json!({ "op": "set", "id": heading, "prop": "text", "value": "Bread" });
    let made = ann.post(&changes, json!({ "patch": [op] })).await;
    let made = made.expect(201).json();
    let id = made["id"].as_str().unwrap();
    ann.post(&format!("{changes}/{id}/keep"), json!({}))
        .await
        .expect(200);

    rename(&owner, &page, "Our prices").await.expect(200);
    let move_page = json!({ "slug": "our-prices" });
    owner
        .patch(&format!("/pages/{page}"), move_page)
        .await
        .expect(200);
    let versions = format!("/sites/s/pages/{page}/versions");
    let saved = ann
        .post(&versions, json!({ "name": "Before summer" }))
        .await;
    let version = saved.expect(201).json()["id"].as_str().unwrap().to_owned();
    let version = format!("{versions}/{version}");
    ann.post(&format!("{version}/restore"), json!({}))
        .await
        .expect(200);
    owner.delete(&version).await.expect(200);

    let (collection, _) = posts(&owner).await;
    let path = format!("/collections/{collection}");
    let made = owner.get(&path).await;
    let fields = made.expect(200).json();
    let author = fields["fields"].as_array().unwrap();
    let author = author.iter().find(|f| f["key"] == "author").unwrap();
    let author = format!("/fields/{}", author["id"].as_str().unwrap());
    let same = json!({ "name": "Author" });
    owner.patch(&author, same).await.expect(200);
    let body = json!({ "name": "Writer" });
    owner.patch(&author, body).await.expect(200);
    let body = json!({ "name": "News" });
    owner.patch(&path, body).await.expect(200);

    let (old, new) = (owner.upload(10).await, owner.upload(200).await);
    let old = format!("/media/{}", old["id"].as_str().unwrap());
    let body = json!({ "replacementId": new["id"] });
    owner
        .post(&format!("{old}/replace"), body)
        .await
        .expect(200);
    owner.delete(&old).await.expect(204);

    let plugin = |action: &str| format!("/sites/s/extensions/reading-time/{action}");
    owner.post(&plugin("install"), json!({})).await.expect(201);
    let body = json!({ "config": { "wordsPerMinute": 150 } });
    owner.put(&plugin("config"), body).await.expect(200);

    let auth = |method, path: String, body| {
        let owner = &owner;
        async move { owner.call(method, &format!("/api/auth{path}"), body).await }
    };
    let body = json!({ "role": "reviewer" });
    auth(Method::POST, "/invites".into(), body)
        .await
        .expect(200);
    let made = auth(Method::GET, "/invites".into(), Value::Null).await;
    let invite = made.expect(200).json()["invites"][0]["id"].clone();
    let path = format!("/invites/{}", invite.as_str().unwrap());
    auth(Method::DELETE, path, Value::Null).await.expect(200);
    let ann = ann.call(Method::GET, "/api/auth/me", Value::Null).await;
    let path = format!("/users/{}", ann.json()["id"].as_str().unwrap());
    let body = json!({ "role": "contributor" });
    auth(Method::PATCH, path, body).await.expect(200);
    let body = json!({ "roles": ["editor"] });
    auth(Method::PUT, "/two-factor/policy".into(), body)
        .await
        .expect(200);

    let rows: Vec<(String, Option<String>, Option<String>)> =
        sqlx::query_as("SELECT event, label, detail FROM audit_log ORDER BY id")
            .fetch_all(&app.pool)
            .await
            .unwrap();
    let rows: Vec<_> = rows
        .iter()
        .map(|(event, label, detail)| {
            let text = |value: &Option<String>| value.clone().unwrap_or_default();
            (event.as_str(), text(label), text(detail))
        })
        .collect();
    for (event, label, detail) in [
        ("change_keep", "prices", ""),
        ("change_record", "prices", ""),
        ("change_keep", "prices", "suggested change"),
        (
            "page.update",
            "Our prices",
            "title from \"prices\" to \"Our prices\"",
        ),
        (
            "page.update",
            "Our prices",
            "address from \"/prices\" to \"/our-prices\"",
        ),
        ("version_save", "Our prices", "Before summer"),
        ("version_restore", "Our prices", "Before summer"),
        ("version_delete", "Our prices", "Before summer"),
        (
            "field.update",
            "Posts",
            "Author: name from \"Author\" to \"Writer\"",
        ),
        (
            "collection.update",
            "News",
            "name from \"Posts\" to \"News\"",
        ),
        ("media.replace", "a.png", "by \"a.png\" on 0 pages"),
        ("media.delete", "a.png", ""),
        ("extension.install", "", "Reading time"),
        (
            "extension.config",
            "",
            "Reading time: wordsPerMinute from \"228\" to \"150\"",
        ),
        ("invite_revoked", "", "reviewer"),
        (
            "role_changed",
            "ann",
            "role from \"editor\" to \"contributor\"",
        ),
        ("two_factor_policy", "", "roles from none to \"editor\""),
    ] {
        let row = (event, label.to_owned(), detail.to_owned());
        assert!(rows.contains(&row), "{row:?} is missing in {rows:#?}");
    }
    assert_eq!(app.audit("field.update").await.len(), 1);
    // Ids and hashes tell a reader nothing.
    for (event, label, detail) in &rows {
        let text = format!("{label} {detail}");
        let mut words = text.split(|c: char| !c.is_ascii_alphanumeric());
        assert!(!words.any(|word| word.len() >= 26), "{event}: {text}");
    }
}

/// Without the switch an editor writes, publishes and changes the menu, but
/// not colours, structure or anything else of the design.
#[tokio::test]
async fn the_design_is_a_switch_on_an_editor() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let ed = app.person("ed", "editor").await;
    let look = "/sites/s/appearance";
    let doc = owner.get(look).await.expect(200).json();
    let doc = ed.put(look, doc).await.expect(200).json();

    let path = format!("/api/auth/users/{}", ed.id);
    let auth = |body: Value| owner.call(Method::PATCH, &path, body);
    auth(json!({ "role": "editor", "design": false }))
        .await
        .expect(200);
    let me = ed.get("/api/auth/me").await.expect(200).json();
    let can = json!(["edit", "comment", "publish", "approve", "delete"]);
    assert_eq!(me["permissions"], can, "{me}");
    ed.put(look, doc).await.expect(403);
    let posts = json!({ "name": "Posts" });
    ed.post("/sites/s/collections", posts).await.expect(403);
    let menu = json!({ "revision": 1, "links": [{ "label": "Home", "href": "/", "depth": 0 }] });
    ed.put("/sites/s/menu", menu).await.expect(200);
    let page = app.page("hours").await;
    let publish = format!("/pages/{page}/publish");
    ed.post(&publish, json!({})).await.expect(200);

    // A change of role alone leaves the switch as it is.
    auth(json!({ "role": "editor" })).await.expect(200);
    let users = owner.get("/api/auth/users").await.expect(200).json();
    let of = |name: &str| {
        let mut users = users["users"].as_array().unwrap().iter();
        users.find(|user| user["name"] == name).unwrap()["design"].clone()
    };
    assert_eq!((of("ed"), of("olga")), (json!(false), json!(true)));
    let entry = app.audit("role_changed").await;
    let said = "may change the design from \"yes\" to \"no\"";
    assert_eq!(entry[0].2.as_deref(), Some(said));

    // New invitations start without it.
    let invite = "/api/auth/invites";
    let made = owner.post(invite, json!({ "role": "editor" })).await;
    assert_eq!(made.expect(200).json()["design"], false);
}

/// A request shows the plan that ends with it, and one that was planned since
/// has to be asked again.
#[tokio::test]
async fn a_request_never_ends_a_plan_unsaid() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let eddie = app.person("eddie", "editor").await;
    let page = app.page("launch").await;
    owner.publish(&format!("/pages/{page}")).await.expect(200);
    let ask = json!({ "kind": "page.trash", "targetId": page });
    let approve = |made: &Value| json!({ "action": "approve", "digest": made["digest"] });
    let first = eddie.post("/sites/s/reviews", ask.clone()).await;
    let first = first.expect(201).json();
    assert!(!first["changes"].to_string().contains("planned"), "{first}");

    rename(&owner, &page, "Next").await.expect(200);
    let plan = later(&owner, &page).await;
    owner
        .post(&format!("/pages/{page}/schedule"), plan)
        .await
        .expect(200);
    let path = format!("/reviews/{}", first["id"].as_str().unwrap());
    owner.post(&path, approve(&first)).await.expect(409);

    let again = eddie.post("/sites/s/reviews", ask).await;
    let again = again.expect(201).json();
    let row = json!({ "path": "planned", "before": "2099-01-01T12:30:00.000Z", "after": null });
    assert!(
        again["changes"].as_array().unwrap().contains(&row),
        "{again}"
    );
    let path = format!("/reviews/{}", again["id"].as_str().unwrap());
    owner.post(&path, approve(&again)).await.expect(200);
}
