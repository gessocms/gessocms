//! What the publish button asks about, and when it does not have to.

use crate::testkit::{App, Person};
use gesso_core::content::{new_id, Target};
use gesso_db::revisions::Author;
use gesso_db::{pages, pending};
use serde_json::{json, Value};

struct Desk {
    app: App,
    ana: Person,
    page: String,
    text: String,
}

impl Desk {
    /// A public page with a heading, a sentence and an old problem: a picture
    /// that nobody described.
    async fn new() -> Self {
        let app = App::new().await;
        let ana = app.person("ana", "owner").await;
        let page = app.page("prices").await;
        let text = new_id();
        let desk = Self {
            app,
            ana,
            page,
            text,
        };
        let node = |id: &str, kind: &str, props: Value| json!({ "id": id, "kind": kind, "props": props, "children": [] });
        let heading = json!({ "level": 1, "text": "Prices" });
        for node in [
            node(&desk.text, "text", json!({ "text": "Coffee €12" })),
            node(
                &new_id(),
                "image",
                json!({ "src": "https://pics.test/cup.png" }),
            ),
            node(&new_id(), "heading", heading),
        ] {
            desk.add(node).await;
        }
        desk.publish(json!({})).await;
        desk
    }

    async fn change(&self, who: &Person, patch: Value) {
        let path = format!("/sites/s/pages/{}/changes", self.page);
        let body = json!({ "keep": true, "patch": patch });
        who.post(&path, body).await.expect(201);
    }

    async fn add(&self, node: Value) {
        let add = json!([{ "op": "insert", "parent": self.page, "index": 0, "node": node }]);
        self.change(&self.ana, add).await;
    }

    async fn say(&self, who: &Person, words: &str) {
        let set = json!([{ "op": "set", "id": self.text, "prop": "text", "value": words }]);
        self.change(who, set).await;
    }

    async fn publish(&self, body: Value) -> Value {
        let path = format!("/pages/{}/publish", self.page);
        self.ana.post(&path, body).await.expect(200).json()
    }

    async fn checks(&self, who: &Person) -> Value {
        let path = format!("/pages/{}/checks", self.page);
        who.get(&path).await.expect(200).json()
    }
}

fn find<'a>(checks: &'a Value, code: &str) -> &'a Value {
    let all = checks["findings"].as_array().unwrap();
    let found = all.iter().find(|f| f["code"] == code);
    found.unwrap_or_else(|| panic!("no {code} in {checks}"))
}

#[tokio::test]
async fn an_old_problem_does_not_ask_again_and_a_new_one_does() {
    let desk = Desk::new().await;
    desk.say(&desk.ana, "Coffee €14").await;
    let checks = desk.checks(&desk.ana).await;
    assert_eq!(find(&checks, "alt")["known"], true);
    assert_eq!(checks["atOnce"], true, "{checks}");

    // The same kind of problem at another place is a new one.
    let picture = json!({ "id": new_id(), "kind": "image", "children": [],
        "props": { "src": "https://pics.test/cake.png" } });
    desk.add(picture).await;
    let checks = desk.checks(&desk.ana).await;
    assert_eq!(find(&checks, "alt")["known"], false);
    assert_eq!(checks["atOnce"], false);
}

#[tokio::test]
async fn text_that_nobody_can_read_is_found_by_the_server() {
    let desk = Desk::new().await;
    let pale = json!({ "id": new_id(), "kind": "text", "children": [],
        "props": { "text": "Closed in May" }, "style": { "color": "#fff" } });
    desk.add(pale).await;
    let checks = desk.checks(&desk.ana).await;
    let found = find(&checks, "contrast");
    assert_eq!(
        (&found["level"], &found["known"]),
        (&json!("warn"), &json!(false))
    );
    assert_eq!(
        found["message"],
        "“Closed in May” is hard to read against the color behind."
    );
}

#[tokio::test]
async fn what_somebody_else_wrote_is_named_first() {
    let desk = Desk::new().await;
    let ben = desk.app.person("ben", "editor").await;
    desk.say(&ben, "Coffee €13").await;
    desk.say(&desk.ana, "Coffee €14").await;
    let mine = desk.checks(&desk.ana).await;
    assert_eq!(mine["atOnce"], false);
    let one = &mine["waiting"][0];
    assert_eq!(
        (&one["name"], &one["agent"], &one["edits"]),
        (&json!("ben"), &json!(false), &json!(1))
    );
    assert_eq!(mine["waiting"].as_array().unwrap().len(), 1);
    assert_eq!(desk.checks(&ben).await["waiting"][0]["name"], "ana");

    // Once it is live, the next edit is only one's own.
    desk.publish(json!({})).await;
    desk.say(&desk.ana, "Coffee €15").await;
    assert_eq!(desk.checks(&desk.ana).await["atOnce"], true);

    // Going back gives the changes back to whoever made them.
    let path = format!("/pages/{}/put-back", desk.page);
    desk.ana.post(&path, json!({})).await.expect(200);
    let names = desk.checks(&desk.ana).await;
    assert_eq!(names["waiting"][0]["name"], "ben");
}

/// A copy takes the names along: that of a post, and a shared part made from a
/// section.
#[tokio::test]
async fn a_copy_names_who_wrote_what_nobody_has_published() {
    let desk = Desk::new().await;
    let ben = desk.app.person("ben", "editor").await;
    let names = async |path: String| {
        let checks = desk.ana.get(&format!("{path}/checks")).await.expect(200);
        let waiting = checks.json()["waiting"].clone();
        let all = waiting.as_array().unwrap().iter();
        all.map(|who| who["name"].clone()).collect::<Vec<_>>()
    };
    let posts = json!({ "name": "Posts", "slug": "posts", "route": "posts" });
    let posts = desk
        .ana
        .post("/sites/s/collections", posts)
        .await
        .expect(201);
    let posts = posts.json()["id"].as_str().unwrap().to_owned();
    let new = json!({ "slug": "rye", "data": { "title": "Rye" } });
    let path = format!("/collections/{posts}/items");
    let item = ben.post(&path, new).await.expect(201).json();
    let path = format!("/items/{}/duplicate", item["id"].as_str().unwrap());
    let copy = desk.ana.post(&path, json!({})).await.expect(201).json();
    let copy = format!("/items/{}", copy["id"].as_str().unwrap());
    assert_eq!(names(copy).await, ["ben"]);

    let words = "Everything is baked here, every morning from four";
    desk.say(&ben, words).await;
    let node = json!({ "id": new_id(), "kind": "section", "props": {}, "children": [
        { "id": new_id(), "kind": "text", "props": { "text": words }, "children": [] }
    ] });
    let part = json!({ "name": "Baked here", "node": node });
    let part = desk
        .ana
        .post("/sites/s/parts", part)
        .await
        .expect(201)
        .json();
    let part = format!("/pages/{}", part["id"].as_str().unwrap());
    assert_eq!(names(part).await, ["ben"]);
}

#[tokio::test]
async fn what_an_agent_wrote_asks_until_a_person_keeps_it() {
    let desk = Desk::new().await;
    let me = desk.ana.id.clone();
    let mut conn = desk.app.pool.acquire().await.unwrap();
    let mut page = pages::get_in(&mut conn, &desk.page).await.unwrap().unwrap();
    let mut blocks = page.tree.children.iter_mut();
    let text = blocks.find(|node| node.id == desk.text).unwrap();
    text.text = Some("Coffee €14".into());
    let change = new_id();
    let by = Author {
        user: Some(&me),
        agent: Some("Claude"),
        suggestion: Some(&change),
        ..Author::default()
    };
    pages::update_by(&mut conn, &page, &by).await.unwrap();
    drop(conn);
    let checks = desk.checks(&desk.ana).await;
    assert_eq!(checks["atOnce"], false);
    let one = &checks["waiting"][0];
    assert_eq!(
        (&one["name"], &one["agent"], &one["changeId"]),
        (&json!("Claude"), &json!(true), &json!(change))
    );

    let mut conn = desk.app.pool.acquire().await.unwrap();
    let target = Target::page(&desk.page);
    pending::kept_in(&mut conn, &target, &change, &me)
        .await
        .unwrap();
    drop(conn);
    let checks = desk.checks(&desk.ana).await;
    assert_eq!(checks["waiting"], json!([]));
    assert_eq!(checks["atOnce"], true, "{checks}");
}

/// Somebody keeps a suggestion that links to a page which an agent made and
/// nobody has read.
#[tokio::test]
async fn a_draft_of_an_agent_is_never_chosen_in_advance() {
    let desk = Desk::new().await;
    let made = desk.app.page("allergens").await;
    let mut conn = desk.app.pool.acquire().await.unwrap();
    let target = Target::page(&made);
    pending::mark_unread_in(&mut conn, &target, "Claude", &new_id())
        .await
        .unwrap();
    drop(conn);
    let link = json!({ "id": new_id(), "kind": "link", "children": [],
        "props": { "text": "Allergens", "href": "/allergens/" } });
    desk.add(link).await;
    let checks = desk.checks(&desk.ana).await;
    let offer = &checks["drafts"][0];
    assert_eq!(offer["id"], json!(made), "{checks}");
    assert_eq!(
        (&offer["ready"], &offer["unreadBy"]),
        (&json!(false), &json!("Claude"))
    );
    assert_eq!(find(&checks, "link_draft")["known"], false);
    assert_eq!(checks["atOnce"], false);
    // It says so until somebody opens it and publishes it.
    let rows = desk.ana.get("/dashboard/pages").await.expect(200).json();
    let rows = rows["pages"].as_array().unwrap();
    let row = rows.iter().find(|row| row["id"] == json!(made)).unwrap();
    assert_eq!(row["standing"]["unreadBy"], "Claude", "{row}");
    let open = format!("/pages/{made}/publish");
    let done = desk.ana.post(&open, json!({})).await.expect(200).json();
    assert!(done["standing"].get("unreadBy").is_none(), "{done}");
}

#[tokio::test]
async fn a_new_page_goes_into_the_menu_with_the_same_step() {
    let desk = Desk::new().await;
    let checks = desk.checks(&desk.ana).await;
    assert_eq!(checks["menu"], false);
    desk.publish(json!({ "menu": true })).await;
    let menu = desk.ana.get("/sites/s/menu").await.expect(200).json();
    assert_eq!(menu["links"][0]["href"], "/prices/");
    assert_eq!(desk.checks(&desk.ana).await["menu"], true);
    desk.publish(json!({ "menu": true })).await;
    let menu = desk.ana.get("/sites/s/menu").await.expect(200).json();
    assert_eq!(menu["links"].as_array().unwrap().len(), 1, "only once");

    // Planned together with its page, the entry shows when the page does.
    let later = desk.app.page("later").await;
    let draft = desk.ana.get(&format!("/pages/{later}/comparison")).await;
    let revision = draft.expect(200).json()["revision"].clone();
    let body = json!({ "revision": revision, "publish_at": "2999-05-07T07:00:00Z", "menu": true });
    let path = format!("/pages/{later}/schedule");
    let planned = desk.ana.post(&path, body).await.expect(200).json();
    assert_eq!(
        planned["standing"],
        json!({ "public": false, "pending": "planned",
            "goesLiveAt": "2999-05-07T07:00:00.000Z", "review": null })
    );
    let shown = std::fs::read_to_string(desk.app.state.public_dir.join("prices/index.html"));
    let shown = shown.unwrap();
    assert!(!shown.contains("/later/"), "{shown}");
    desk.app.same_as_a_full_build().await;
}

#[tokio::test]
async fn the_panel_names_the_address_that_visitors_will_type() {
    let desk = Desk::new().await;
    let checks = desk.checks(&desk.ana).await;
    assert_eq!(checks["path"], "/prices/");
    assert_eq!(checks["url"], "https://studio.test/prices/");
    let site = json!({ "publicUrl": "https://coffee.test" });
    desk.ana.patch("/sites/s", site).await.expect(200);
    let checks = desk.checks(&desk.ana).await;
    assert_eq!(checks["url"], "https://coffee.test/prices/");
}
