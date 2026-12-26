//! From a file somebody has to a block on a page.

use super::pack::pack;
use crate::testkit::{App, Person, SITE};
use axum::http::{header, Method};
use gesso_core::content::new_id;
use gesso_db::addons::hash;
use serde_json::{json, Value};
use std::path::Path;

/// The one in `examples`, changed by `change`.
pub(crate) fn example(name: &str, change: impl FnOnce(&mut Value)) -> Vec<u8> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/addons");
    let file = pack(&folder.join(name)).unwrap();
    let mut addon: Value = serde_json::from_slice(&file).unwrap();
    change(&mut addon);
    serde_json::to_vec(&addon).unwrap()
}

fn at(rest: &str) -> String {
    format!("/sites/{SITE}/{rest}")
}

pub(crate) async fn look(owner: &Person, file: &[u8]) -> crate::testkit::Reply {
    let kind = "application/octet-stream";
    let body = file.to_vec().into();
    owner
        .send_body(
            Method::POST,
            &format!("/api/editor{}", at("addon-file")),
            kind,
            body,
        )
        .await
}

pub(crate) async fn install(owner: &Person, file: &[u8]) -> Value {
    look(owner, file).await.expect(200);
    let body = json!({ "file": hash(file) });
    owner.post(&at("addons"), body).await.expect(201).json()
}

#[tokio::test]
async fn a_file_is_looked_at_before_it_is_installed() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let file = example("opening-hours", |_| {});
    let seen = look(&owner, &file).await.expect(200).json();
    assert_eq!(seen["name"], "Opening hours");
    assert_eq!(seen["license"], "AGPL-3.0-only");
    assert_eq!(seen["file"], hash(&file));
    assert_eq!(seen["replaces"], Value::Null);
    let list = owner.get(&at("addons")).await.expect(200).json();
    assert_eq!(list["addons"], json!([]));

    let shown = at(&format!("addon-file/{}/week", hash(&file)));
    let shown = owner.get(&shown).await.expect(200);
    assert!(shown.text.contains("Monday to Friday"), "{}", shown.text);
    let policy = shown.headers[header::CONTENT_SECURITY_POLICY]
        .to_str()
        .unwrap();
    assert!(policy.starts_with("default-src 'none'") && policy.ends_with("sandbox"));

    // Another file than the one that was looked at.
    let body = json!({ "file": "0".repeat(64) });
    owner.post(&at("addons"), body).await.expect(409);
    let one = install(&owner, &file).await;
    assert_eq!(one["sha256"], hash(&file));
    let blocks = owner.get(&at("addon-blocks")).await.json();
    assert_eq!(blocks["blocks"][0]["block"], "opening-hours/week");
    assert_eq!(
        blocks["blocks"][0]["start"]["title"]["text"],
        "Opening hours"
    );
    // What leaves again is the file that came.
    let again = owner
        .get(&at("addons/opening-hours/file"))
        .await
        .expect(200);
    assert_eq!(again.text.as_bytes(), file);

    let events = "SELECT count(*) FROM audit_log WHERE event = 'addon.install'";
    let events: i64 = sqlx::query_scalar(events)
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(events, 1);
}

#[tokio::test]
async fn only_people_who_may_change_settings_bring_one() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let file = example("opening-hours", |_| {});
    for role in ["editor", "contributor", "viewer"] {
        let person = app.person(role, role).await;
        assert_eq!(look(&person, &file).await.status, 403, "{role}");
        let body = json!({ "address": "https://example.com/a", "sha256": "a".repeat(64) });
        let load = person.post(&at("addon-file/load"), body).await;
        assert_eq!(load.status, 403, "{role}");
    }
    install(&owner, &file).await;
    let editor = app.person("edda", "editor").await;
    editor.get(&at("addon-blocks")).await.expect(200);
    editor.delete(&at("addons/opening-hours")).await.expect(403);
}

#[tokio::test]
async fn a_file_that_is_no_add_on_says_why() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    type Change = fn(&mut Value);
    let cases: [(Change, &str); 4] = [
        (
            |a| a["blocks"][0]["html"] = json!("<script>go()</script>"),
            "week, html",
        ),
        (
            |a| a["blocks"][0]["css"] = json!("p { background: url(//x.test/a) }"),
            "week, css",
        ),
        (|a| a["id"] = json!("reading-time"), "Gesso itself"),
        (|a| a["gesso"] = json!(2), "newer version"),
    ];
    for (change, why) in cases {
        let seen = look(&owner, &example("opening-hours", change)).await;
        let seen = seen.expect(422).json();
        let message = seen["message"].as_str().unwrap();
        assert!(message.contains(why), "{message}");
    }
    // What a program has to say about it is for the command `gesso addon`.
    let odd = example("opening-hours", |a| a["colour"] = json!("red"));
    for (file, says) in [
        (&b"PK\x03\x04"[..], "This is not the file of an add-on."),
        (b"[1", "This is not the file of an add-on."),
        (b"{}", "This is not the file of an add-on."),
        (
            &odd,
            "Something in this file does not belong into an add-on.",
        ),
    ] {
        let seen = look(&owner, file).await.expect(422).json();
        assert_eq!(seen["message"], says);
        let why = gesso_render::addon::Addon::read(file).unwrap_err();
        assert_eq!(why.detail.is_some(), file != b"{}", "{why}");
        assert!(why.to_string().starts_with(says), "{why}");
    }
}

#[tokio::test]
async fn an_address_is_only_asked_with_its_hash() {
    let app = App::with(|config| config.addon_hosts = "good.example".parse().unwrap()).await;
    let owner = app.person("olga", "owner").await;
    let load = |address: &str, sha256: &str| {
        let body = json!({ "address": address, "sha256": sha256 });
        let owner = &owner;
        async move {
            owner
                .post(&at("addon-file/load"), body)
                .await
                .expect(422)
                .json()
        }
    };
    let without = load("https://good.example/a.json", "").await;
    assert_eq!(without["field"], "sha256");
    let plain = load("http://good.example/a.json", &"a".repeat(64)).await;
    assert_eq!(plain["field"], "address");
    let other = load("https://other.example/a.json", &"a".repeat(64)).await;
    let message = other["message"].as_str().unwrap();
    assert!(message.contains("does not load add-ons from"), "{message}");

    let app = App::with(|config| config.addon_hosts = "none".parse().unwrap()).await;
    let owner = app.person("olga", "owner").await;
    let list = owner.get(&at("addons")).await.json();
    assert_eq!(list["canLoad"], false);
}

/// A server on this machine that gives out one file again and again.
async fn serve(file: Vec<u8>) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}/addon.json", listener.local_addr().unwrap());
    let app = axum::Router::new().route("/addon.json", axum::routing::get(move || async { file }));
    tokio::spawn(async move { axum::serve(listener, app).await });
    address
}

#[tokio::test]
async fn a_file_from_the_web_has_to_be_the_one_it_should_be() {
    let app = App::with(|config| config.import_test_allow_loopback = true).await;
    let owner = app.person("olga", "owner").await;
    let file = example("opening-hours", |_| {});
    let address = serve(file.clone()).await;
    let load = |sha256: String| {
        let body = json!({ "address": address, "sha256": sha256 });
        let owner = &owner;
        async move { owner.post(&at("addon-file/load"), body).await }
    };
    let other = load("b".repeat(64)).await.expect(422).json();
    assert_eq!(other["field"], "sha256");
    // What failed the check cannot be installed either.
    let body = json!({ "file": hash(&file) });
    owner.post(&at("addons"), body.clone()).await.expect(409);
    let seen = load(hash(&file).to_uppercase()).await.expect(200).json();
    assert_eq!(seen["id"], "opening-hours");
    owner.post(&at("addons"), body).await.expect(201);
}

#[tokio::test]
async fn a_newer_version_and_the_way_back() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let first = example("opening-hours", |_| {});
    install(&owner, &first).await;
    let newer = example("opening-hours", |a| a["version"] = json!("1.1.0"));
    let seen = look(&owner, &newer).await.expect(200).json();
    assert_eq!(seen["replaces"]["version"], "1.0.0");
    assert_eq!(seen["replaces"]["isNewer"], true);
    let now = install(&owner, &newer).await;
    assert_eq!(now["version"], "1.1.0");
    assert_eq!(now["earlier"][0]["version"], "1.0.0");
    let back = json!({ "sha256": hash(&first) });
    let back = owner.put(&at("addons/opening-hours/version"), back).await;
    assert_eq!(back.expect(200).json()["version"], "1.0.0");
}

#[tokio::test]
async fn one_that_is_used_stays() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    install(&owner, &example("opening-hours", |_| {})).await;
    let page = page_with(&app, &owner, "visit").await;
    let refused = owner
        .delete(&at("addons/opening-hours"))
        .await
        .expect(409)
        .json();
    assert_eq!(refused["error"], "in_use");
    assert_eq!(refused["pages"][0]["id"], page);

    let preview = owner.get(&format!("/pages/{page}/preview")).await;
    let html = preview.expect(200).text;
    assert!(html.contains("ga-opening-hours--week"), "{html}");
    assert!(html.contains("<span>noon</span>"), "{html}");
}

/// A page with the block of the example on it.
pub(crate) async fn page_with(app: &App, owner: &Person, slug: &str) -> String {
    let page = app.page(slug).await;
    let block = json!({
        "block": "opening-hours/week",
        "fields": { "title": { "text": "Come in" },
            "days": { "list": [{ "day": { "text": "Friday" }, "hours": { "text": "noon" } }] } },
    });
    let root = "SELECT json_extract(tree_json, '$.id') FROM pages WHERE id = ?";
    let root = sqlx::query_scalar(root)
        .bind(&page)
        .fetch_one(&app.pool)
        .await;
    let root: String = root.unwrap();
    let node =
        json!({ "id": new_id(), "kind": "addon", "props": block, "style": {}, "children": [] });
    let patch = json!([{ "op": "insert", "parent": root, "index": 0, "node": node }]);
    let body = json!({ "patch": patch, "keep": true });
    let changes = format!("/sites/s/pages/{page}/changes");
    owner.post(&changes, body).await.expect(201);
    page
}
