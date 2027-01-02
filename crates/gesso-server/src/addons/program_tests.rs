//! What a program does on a site, from the file to what somebody sees.

use super::hooks::run_due;
use super::program::tests::{program, says};
use super::tests::{example, install, look};
use crate::testkit::{App, Person};
use base64::Engine as _;
use serde_json::{json, Value};

/// An add-on that is nothing but a program.
pub(crate) fn addon(uses: &[&str], wasm: &[u8], change: impl FnOnce(&mut Value)) -> Vec<u8> {
    let wasm = base64::engine::general_purpose::STANDARD.encode(wasm);
    example("opening-hours", |all| {
        all["id"] = json!("helper");
        all["name"] = json!("Helper");
        all.as_object_mut().unwrap().remove("blocks");
        all["program"] = json!({ "wasm": wasm, "uses": uses, "settings": [
            { "id": "word", "name": "Word", "type": "text", "start": "Hello" } ] });
        change(all);
    })
}

const PROGRAM: &str = "/sites/s/addons/helper/program";

async fn turn_on(owner: &Person, uses: &[&str]) -> Value {
    let body = json!({ "isOn": true, "allowed": uses, "settings": {} });
    owner.put(PROGRAM, body).await.expect(200).json()
}

async fn problem(owner: &Person) -> Value {
    owner.get("/sites/s/addons").await.json()["addons"][0]["state"]["problem"].clone()
}

/// A program that puts a box in front of the page: `{"ok":"` and `<p>…</p>`,
/// and then the HTML it was given, which is the last thing in its input.
pub(crate) fn in_front(words: &str) -> Vec<u8> {
    let start = format!("{{\"ok\":\"{words}");
    // It looks for `"html":"`, and from the end for `","page"`, which is what
    // comes next, and copies what is between them.
    let functions = format!(
        r#"(func (export "change_page") (param $at i32) (param $len i32) (result i64)
            (local $from i32) (local $to i32) (local $end i32)
            (local.set $from (local.get $at))
            (loop $find
                (local.set $from (i32.add (local.get $from) (i32.const 1)))
                (br_if $find (i64.ne (i64.load (local.get $from)) (i64.const 0x223a226c6d746822))))
            (local.set $from (i32.add (local.get $from) (i32.const 8)))
            (local.set $end (i32.add (local.get $at) (local.get $len)))
            (loop $behind
                (local.set $end (i32.sub (local.get $end) (i32.const 1)))
                (br_if $behind (i64.ne (i64.load (local.get $end)) (i64.const 0x2265676170222c22))))
            (local.set $to (i32.add (local.get $at) (local.get $len)))
            (drop (memory.grow (i32.const 4)))
            (memory.copy (local.get $to) (i32.const 8) (i32.const {length}))
            (memory.copy (i32.add (local.get $to) (i32.const {length})) (local.get $from)
                (i32.sub (local.get $end) (local.get $from)))
            (local.set $end (i32.add (i32.add (local.get $to) (i32.const {length}))
                (i32.sub (local.get $end) (local.get $from))))
            (i32.store16 (local.get $end) (i32.const 0x7d22))
            (i64.or (i64.shl (i64.extend_i32_u (local.get $to)) (i64.const 32))
                (i64.extend_i32_u (i32.add (i32.const 2) (i32.sub (local.get $end) (local.get $to))))))"#,
        length = start.len()
    );
    program(&functions, &start)
}

#[tokio::test]
async fn a_program_does_nothing_before_somebody_allows_it() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let page = app.page("about").await;
    let preview = format!("/pages/{page}/preview");
    let uses = ["pages.change", "entries.check"];
    let two = format!(
        "{}{}",
        r#"(func (export "check_entry") (param i32 i32) (result i64) (i64.const 0))"#,
        r#"(func (export "change_page") (param i32 i32) (result i64) (unreachable))"#
    );
    let wasm = program(&two, "");
    install(&owner, &addon(&uses, &wasm, |_| {})).await;
    let list = owner.get("/sites/s/addons").await.json();
    assert_eq!(list["addons"][0]["state"]["isOn"], false);
    assert_eq!(list["addons"][0]["program"]["uses"], json!(uses));
    // Allowed something else than changing pages.
    turn_on(&owner, &["entries.check"]).await;
    let before = owner.get(&preview).await.expect(200).text;

    // What it does not ask for cannot be allowed, and only an owner decides.
    let more = json!({ "isOn": true, "allowed": ["schedule"], "settings": {} });
    owner.put(PROGRAM, more).await.expect(422);
    let odd = json!({ "isOn": true, "allowed": [], "settings": { "word": 3 } });
    owner.put(PROGRAM, odd).await.expect(422);
    let editor = app.person("edda", "editor").await;
    let on = json!({ "isOn": true, "allowed": uses, "settings": {} });
    editor.put(PROGRAM, on).await.expect(403);
    assert_eq!(owner.get(&preview).await.text, before);
    assert_eq!(app.events("addon.program").await.len(), 1);
}

#[tokio::test]
async fn a_program_changes_a_page_and_nothing_that_works_on_it() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let page = app.page("about").await;
    let preview = format!("/pages/{page}/preview");
    let before = owner.get(&preview).await.expect(200).text;
    let uses = ["pages.change"];
    install(
        &owner,
        &addon(&uses, &in_front("<p class='x'>Hi</p>").clone(), |_| {}),
    )
    .await;
    turn_on(&owner, &uses).await;
    // A tag in another form than the only one that is allowed.
    assert_eq!(owner.get(&preview).await.expect(200).text, before);

    let good = in_front("<p>Hi there</p>");
    install(
        &owner,
        &addon(&uses, &good, |all| all["version"] = json!("1.0.1")),
    )
    .await;
    let now = owner.get(&preview).await.expect(200).text;
    assert_eq!(now.replacen("<p>Hi there</p>", "", 1), before);
    assert!(now.contains("<p>Hi there</p>"));

    let bad = in_front("<script>go()</script>");
    install(
        &owner,
        &addon(&uses, &bad, |all| all["version"] = json!("1.0.2")),
    )
    .await;
    assert_eq!(owner.get(&preview).await.expect(200).text, before);
}

/// Also when only a few pages are made, as after nearly every publish.
#[tokio::test]
async fn what_goes_wrong_with_a_page_is_said_after_a_publish() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    // Without a front page there is no small publish.
    let home = app.page("").await;
    owner.publish(&format!("/pages/{home}")).await.expect(200);
    let page = app.page("about").await;
    let uses = ["pages.change"];
    let bad = in_front("<script>go()</script>");
    install(&owner, &addon(&uses, &bad, |_| {})).await;
    turn_on(&owner, &uses).await;
    for (nr, what) in ["the whole site", "one page"].into_iter().enumerate() {
        let title = json!({ "set": { "title": format!("About {nr}") } });
        owner.patch(&format!("/pages/{page}"), title).await;
        owner.publish(&format!("/pages/{page}")).await.expect(200);
        let why = problem(&owner).await;
        let why = why.as_str().unwrap_or_default();
        assert!(why.contains("The page was not changed"), "{what}: {why}");
        sqlx::query("UPDATE addon_programs SET problem = NULL")
            .execute(&app.pool)
            .await
            .unwrap();
    }
    let good = in_front("<p>Hi there</p>");
    let good = addon(&uses, &good, |all| all["version"] = json!("1.0.1"));
    install(&owner, &good).await;
    owner.publish(&format!("/pages/{page}")).await.expect(200);
    assert_eq!(problem(&owner).await, Value::Null);
}

#[tokio::test]
async fn an_entry_is_checked_before_it_goes_live() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let (_, item) = menu(&owner).await;
    let checks = format!("/items/{item}/checks");
    let said = |reply: Value| -> Vec<Value> {
        let all = reply["findings"].as_array().unwrap().clone();
        all.into_iter()
            .filter(|one| one["code"] == "addon")
            .collect()
    };
    assert_eq!(
        said(owner.get(&checks).await.expect(200).json()),
        [] as [Value; 0]
    );
    let answer =
        r#"{"ok":[{"message":"No price yet","field":"price"},{"message":"","field":"x"}]}"#;
    let uses = ["entries.check"];
    install(&owner, &addon(&uses, &says("check_entry", answer), |_| {})).await;
    turn_on(&owner, &uses).await;
    let found = said(owner.get(&checks).await.expect(200).json());
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0]["message"], "Helper: No price yet");
    assert_eq!(
        (&found[0]["level"], &found[0]["fields"]),
        (&json!("warn"), &json!(["price"]))
    );
    assert_eq!(problem(&owner).await, Value::Null);

    let broken = says("check_entry", r#"{"error":"I am tired"}"#);
    install(
        &owner,
        &addon(&uses, &broken, |all| all["version"] = json!("1.0.1")),
    )
    .await;
    assert!(said(owner.get(&checks).await.expect(200).json()).is_empty());
    assert_eq!(problem(&owner).await, "The program says: I am tired");
}

/// A collection with one entry. Answers with their ids.
async fn menu(owner: &Person) -> (String, String) {
    let body = json!({ "name": "Menu", "slug": "menu" });
    let made = owner
        .post("/sites/s/collections", body)
        .await
        .expect(201)
        .json();
    let id = made["id"].as_str().unwrap().to_owned();
    for (key, name) in [("price", "Price")] {
        let field = json!({ "key": key, "name": name, "type": "text" });
        let made = owner
            .post(&format!("/collections/{id}/fields"), field)
            .await;
        assert!([201, 409].contains(&made.status.as_u16()), "{}", made.text);
    }
    let item = json!({ "slug": "soup", "data": { "title": "Soup", "price": "4" } });
    let item = owner.post(&format!("/collections/{id}/items"), item).await;
    let item = item.expect(201).json()["id"].as_str().unwrap().to_owned();
    (id, item)
}

fn with_format(all: &mut Value) {
    all["program"]["formats"] = json!([{ "id": "plain", "name": "Plain list", "ending": "txt" }]);
}

#[tokio::test]
async fn entries_leave_and_come_in_a_file() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let (id, _) = menu(&owner).await;
    let file = format!("/collections/{id}/addon-files/helper/plain");
    let write = says("export_entries", r#"{"ok":{"text":"Soup 4"}}"#);
    install(&owner, &addon(&["entries.export"], &write, with_format)).await;
    owner.get(&file).await.expect(404);
    turn_on(&owner, &["entries.export"]).await;
    let offers = owner.get("/sites/s/addon-files").await.json();
    assert_eq!(offers["formats"][0]["writes"], true);
    let saved = owner.get(&file).await.expect(200);
    assert_eq!(saved.text, "Soup 4");
    let name = saved.headers["content-disposition"].to_str().unwrap();
    assert_eq!(name, "attachment; filename=\"menu.txt\"");

    let read = |answer: &str, version: &str| {
        let version = version.to_owned();
        addon(
            &["entries.import"],
            &says("import_entries", answer),
            |all| {
                with_format(all);
                all["version"] = json!(version);
            },
        )
    };
    let two = r#"{"ok":[{"title":"Bread","fields":{"price":"2"}},{"title":"Salad"}]}"#;
    install(&owner, &read(two, "2.0.0")).await;
    // What it asks for now, nobody has allowed.
    let send = |body: &'static str| {
        let uri = format!("/api/editor{file}");
        let owner = &owner;
        async move {
            let kind = "application/octet-stream";
            owner
                .send_body(axum::http::Method::POST, &uri, kind, body.into())
                .await
        }
    };
    send("Bread 2").await.expect(404);
    turn_on(&owner, &["entries.import"]).await;
    let made = send("Bread 2").await.expect(201).json();
    assert_eq!(made["entries"], 2);
    let app_name: String = sqlx::query_scalar("SELECT app FROM change_sets WHERE id = ?")
        .bind(made["change"].as_str().unwrap())
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(app_name, "Helper (add-on)");
    let live = "SELECT count(*) FROM items WHERE status = 'published'";
    let live: i64 = sqlx::query_scalar(live).fetch_one(&app.pool).await.unwrap();
    assert_eq!(live, 0);

    // One that does not fit, and nothing of the file is there.
    let odd = r#"{"ok":[{"title":"Tea"},{"title":"Cake","fields":{"colour":"red"}}]}"#;
    install(&owner, &read(odd, "2.0.1")).await;
    let refused = send("x").await.expect(422).json();
    let message = refused["message"].as_str().unwrap();
    assert!(message.starts_with("Entry 2 “Cake”"), "{message}");
    let all: i64 = sqlx::query_scalar("SELECT count(*) FROM items")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(all, 3);
}

#[tokio::test]
async fn a_program_runs_by_itself_and_only_suggests() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let (_, item) = menu(&owner).await;
    owner.publish(&format!("/items/{item}")).await.expect(200);
    let answer = r#"{"ok":{"note":"New prices","set":[{"entry":"menu/soup","field":"price","value":"5"}],"new":[{"collection":"menu","title":"Tea"}]}}"#;
    let daily = addon(&["schedule"], &says("run", answer), |all| {
        all["program"]["every"] = json!("day");
    });
    install(&owner, &daily).await;
    let now = gesso_db::now_ms();
    assert_eq!(run_due(&app.state, now).await.unwrap(), None);
    turn_on(&owner, &["schedule"]).await;
    let next = run_due(&app.state, now + 1000).await.unwrap().unwrap();
    assert_eq!(next, now + 1000 + 24 * 3_600_000);
    assert_eq!(problem(&owner).await, Value::Null);
    let sets = "SELECT count(*) FROM change_sets WHERE state = 'open'";
    let sets = || async {
        sqlx::query_scalar::<_, i64>(sets)
            .fetch_one(&app.pool)
            .await
            .unwrap()
    };
    assert_eq!(sets().await, 1);
    let price = "SELECT json_extract(data_json, '$.price') FROM items WHERE id = ?";
    let price: String = sqlx::query_scalar(price)
        .bind(&item)
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(price, "4");
    // Nothing is due a second later, and nobody gets a pile of the same ideas.
    run_due(&app.state, now + 2000).await.unwrap();
    assert_eq!(sets().await, 1);
    for day in 2..9 {
        run_due(&app.state, now + day * 25 * 3_600_000)
            .await
            .unwrap();
    }
    assert!(sets().await <= 3, "{}", sets().await);

    // For somebody who may not edit any more it does nothing.
    sqlx::query("UPDATE users SET role = 'viewer' WHERE id = ?")
        .bind(&owner.id)
        .execute(&app.pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM change_sets")
        .execute(&app.pool)
        .await
        .unwrap();
    run_due(&app.state, now + 300 * 3_600_000).await.unwrap();
    assert_eq!(sets().await, 0);
}

#[tokio::test]
async fn a_file_with_a_program_that_cannot_run_is_refused() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let other = addon(&["schedule"], &says("other", "{}"), |all| {
        all["program"]["every"] = json!("hour");
    });
    let seen = look(&owner, &other).await.expect(422).json();
    let message = seen["message"].as_str().unwrap();
    assert!(message.contains("does not export run"), "{message}");
}

/// The example in `examples/addons/entry-notes` as `build.sh` there makes it,
/// which needs a target that not every computer has.
#[tokio::test]
#[ignore = "needs the example built for wasm32-unknown-unknown"]
async fn the_example_in_rust_does_what_it_says() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let (id, item) = menu(&owner).await;
    let file = example("entry-notes", |all| {
        all["id"] = json!("helper");
        all["program"]["settings"][0]["start"] = json!(10);
        all["program"]["settings"][0]["min"] = json!(1);
    });
    install(&owner, &file).await;
    let body = json!({ "isOn": true, "allowed": ["entries.check", "entries.export", "entries.import"],
                       "settings": { "longest": 3 } });
    owner.put(PROGRAM, body).await.expect(200);
    let checks = owner
        .get(&format!("/items/{item}/checks"))
        .await
        .expect(200)
        .text;
    assert!(
        checks.contains("The title has 4 characters. 3 fit."),
        "{checks}"
    );
    let files = format!("/collections/{id}/addon-files/helper/markdown");
    let list = owner.get(&files).await.expect(200).text;
    assert_eq!(list, "# Menu\n\n- [Soup](/menu/soup)\n");
    let uri = format!("/api/editor{files}");
    let kind = "application/octet-stream";
    let body = "- Tea\n- Cake\n".into();
    let made = owner
        .send_body(axum::http::Method::POST, &uri, kind, body)
        .await;
    assert_eq!(made.expect(201).json()["entries"], 2);
}

/// Whoever works on one collection brings entries into that one, whatever the
/// program would like.
#[tokio::test]
async fn a_file_of_entries_stays_in_the_part_of_whoever_has_it() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let (id, _) = menu(&owner).await;
    let news = json!({ "name": "News", "slug": "news" });
    let news = owner.post("/sites/s/collections", news).await;
    let news = news.expect(201).json()["id"].as_str().unwrap().to_owned();
    let answer = r#"{"ok":[{"title":"Tea","collection":"news"}]}"#;
    let read = says("import_entries", answer);
    install(&owner, &addon(&["entries.import"], &read, with_format)).await;
    turn_on(&owner, &["entries.import"]).await;
    let part = json!([{ "kind": "collection", "id": id }]);
    let holds = json!(["edit", "comment"]);
    let cook = app.with_role("cook", holds, Some(part)).await;
    let send = |id: String| {
        let uri = format!("/api/editor/collections/{id}/addon-files/helper/plain");
        let cook = &cook;
        async move {
            let kind = "application/octet-stream";
            let post = axum::http::Method::POST;
            cook.send_body(post, &uri, kind, "x".into()).await
        }
    };
    send(news).await.expect(403);
    send(id.clone()).await.expect(201);
    let tea = "SELECT collection_id FROM items WHERE slug = 'tea'";
    let tea: String = sqlx::query_scalar(tea).fetch_one(&app.pool).await.unwrap();
    assert_eq!(tea, id);
}

#[tokio::test]
async fn a_program_stands_still_while_nobody_can_change_anything() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    menu(&owner).await;
    let answer = r#"{"ok":{"new":[{"collection":"menu","title":"Tea"}]}}"#;
    let daily = addon(&["schedule"], &says("run", answer), |all| {
        all["program"]["every"] = json!("day");
    });
    install(&owner, &daily).await;
    turn_on(&owner, &["schedule"]).await;
    let switch = |on: bool| json!({ "readOnly": on, "offline": false });
    owner.put("/switch", switch(true)).await.expect(200);
    let now = gesso_db::now_ms() + 1000;
    let soon = std::time::Duration::from_millis(200);
    let work = run_due(&app.state, now);
    assert!(tokio::time::timeout(soon, work).await.is_err());
    let sets = "SELECT count(*) FROM change_sets";
    let sets = || sqlx::query_scalar::<_, i64>(sets).fetch_one(&app.pool);
    assert_eq!(sets().await.unwrap(), 0);
    owner.put("/switch", switch(false)).await.expect(200);
    run_due(&app.state, now).await.unwrap();
    assert_eq!(sets().await.unwrap(), 1);

    // It reads the whole site, so somebody for a part of it is not enough.
    let part = json!([{ "kind": "folder", "at": "north" }]);
    let holds = json!(["edit", "comment"]);
    let bea = app.with_role("bea", holds, Some(part)).await;
    sqlx::query("UPDATE addon_programs SET decided_by = ?")
        .bind(&bea.id)
        .execute(&app.pool)
        .await
        .unwrap();
    run_due(&app.state, now + 25 * 3_600_000).await.unwrap();
    assert_eq!(sets().await.unwrap(), 1);
    let why = problem(&owner).await;
    assert!(
        why.as_str().unwrap().contains("may no longer edit"),
        "{why}"
    );
}
