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
    let seen = json!({ "seen": mine["seen"] });
    desk.publish(seen).await;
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
    pages::update_by(&mut conn, &page, &by, gesso_db::Right::Design)
        .await
        .unwrap();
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
    let open = format!("/pages/{made}");
    let done = desk.ana.publish(&open).await.expect(200).json();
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

/// Everything that goes online is what a person was shown. What moved since
/// then is refused by name: for the page, and for each draft that goes along.
#[tokio::test]
async fn nothing_goes_online_that_moved_after_it_was_shown() {
    let desk = Desk::new().await;
    let ben = desk.app.person("ben", "editor").await;
    let path = format!("/pages/{}", desk.page);
    let publish = format!("{path}/publish");
    desk.say(&desk.ana, "Coffee €14").await;
    let seen = desk.ana.seen(&path).await;
    desk.say(&ben, "Coffee €99").await;
    let refused = desk.ana.post(&publish, json!({ "seen": seen })).await;
    let refused = refused.expect(409).json();
    assert_eq!(refused["error"], "moved");
    assert_eq!(
        (&refused["title"], &refused["what"], &refused["by"]),
        (&json!("prices"), &json!("text"), &json!("ben"))
    );
    // Nor without having looked, or with something made up.
    let refused = desk.ana.post(&publish, json!({})).await.expect(409).json();
    assert_eq!(
        (&refused["error"], &refused["by"]),
        (&json!("look_first"), &json!(["ben"]))
    );
    let odd = json!({ "seen": "anything" });
    desk.ana.post(&publish, odd).await.expect(409);
    let shown = desk.checks(&desk.ana).await;
    assert_eq!(shown["waiting"][0]["name"], "ben");
    desk.publish(json!({ "seen": shown["seen"] })).await;

    // A draft that goes along.
    let other = desk.app.page("allergens").await;
    let link = json!({ "id": new_id(), "kind": "link", "children": [],
        "props": { "text": "Allergens", "href": "/allergens/" } });
    desk.add(link).await;
    let checks = desk.checks(&desk.ana).await;
    let offer = &checks["drafts"][0];
    assert_eq!(offer["ready"], true, "{checks}");
    let rename = json!({ "title": "Nuts" });
    ben.patch(&format!("/pages/{other}"), rename)
        .await
        .expect(200);
    let with = |seen: &Value, along: Value| json!({ "seen": seen, "with": [along] });
    let along = json!({ "id": other, "seen": offer["seen"] });
    let refused = desk
        .ana
        .post(&publish, with(&checks["seen"], along))
        .await
        .expect(409)
        .json();
    assert_eq!(
        (&refused["error"], &refused["id"], &refused["by"]),
        (&json!("moved"), &json!(other), &json!("ben"))
    );
    let bare = with(&checks["seen"], json!(other));
    let refused = desk.ana.post(&publish, bare).await.expect(409).json();
    assert_eq!(
        (&refused["error"], &refused["id"]),
        (&json!("look_first"), &json!(other))
    );
    // Shown again, it names him, and nobody chose it in advance.
    let checks = desk.checks(&desk.ana).await;
    let offer = &checks["drafts"][0];
    assert_eq!(
        (&offer["ready"], &offer["waiting"][0]["name"]),
        (&json!(false), &json!("ben"))
    );
    let along = json!({ "id": other, "seen": offer["seen"] });
    desk.publish(with(&checks["seen"], along)).await;
}

/// A draft in a review does not go along unnoticed, and the refusal names it.
#[tokio::test]
async fn a_draft_in_a_review_is_named_before_it_goes_along() {
    let desk = Desk::new().await;
    let ben = desk.app.person("ben", "editor").await;
    let other = desk.app.page("allergens").await;
    let approval = format!("/pages/{other}/approval");
    let now = ben.get(&approval).await.expect(200).json();
    let ask = json!({ "action": "submit", "revision": now["revision"], "note": "" });
    ben.post(&approval, ask).await.expect(200);
    let link = json!({ "id": new_id(), "kind": "link", "children": [],
        "props": { "text": "Allergens", "href": "/allergens/" } });
    desk.add(link).await;
    let checks = desk.checks(&desk.ana).await;
    let offer = &checks["drafts"][0];
    assert_eq!(
        (&offer["review"], &offer["ready"]),
        (&json!(true), &json!(false))
    );
    let publish = format!("/pages/{}/publish", desk.page);
    let along = json!({ "id": other, "seen": offer["seen"] });
    let body = json!({ "seen": checks["seen"], "with": [along] });
    let refused = desk.ana.post(&publish, body).await.expect(409).json();
    assert_eq!(
        (&refused["error"], &refused["id"], &refused["title"]),
        (
            &json!("approval_required"),
            &json!(other),
            &json!("allergens")
        )
    );
}

/// Publishing, taking down and deleting end a plan. Nobody does that without
/// having been told, and what was planned can come back.
#[tokio::test]
async fn a_plan_does_not_end_unnoticed() {
    let desk = Desk::new().await;
    let ben = desk.app.person("ben", "editor").await;
    let path = format!("/pages/{}", desk.page);
    let publish = format!("{path}/publish");
    let plan = format!("{path}/schedule");
    desk.say(&desk.ana, "Coffee €14").await;
    let at = "2099-05-07T07:00:00.000Z";
    let now = desk.ana.get(&format!("{path}/approval")).await.json();
    let later = json!({ "revision": now["revision"], "publish_at": at });
    desk.ana.post(&plan, later).await.expect(200);

    let refused = ben.post(&publish, json!({})).await.expect(409).json();
    assert_eq!(refused["error"], "look_first");
    let checks = desk.checks(&desk.ana).await;
    assert_eq!(checks["atOnce"], false);
    assert_eq!(
        checks["plan"],
        json!({ "publishAt": at, "by": "ana", "you": true, "current": true })
    );
    let refused = desk.ana.post(&publish, json!({})).await.expect(409).json();
    assert_eq!(
        (&refused["error"], &refused["plan"]),
        (&json!("look_first"), &json!(at))
    );
    let down = format!("{path}/unpublish");
    let refused = ben.post(&down, json!({})).await.expect(409).json();
    assert_eq!(
        (&refused["by"], &refused["plan"]),
        (&json!("ana"), &json!(at))
    );
    desk.ana.delete(&path).await.expect(409);

    // Told, she publishes. Taking that back plans it again.
    let done = desk.publish(json!({ "seen": checks["seen"] })).await;
    assert_eq!(done["canPutBack"], true);
    let back = json!({ "version": done["version"] });
    let back = desk.ana.post(&format!("{path}/put-back"), back).await;
    let back = back.expect(200).json();
    assert_eq!(back["plan"], json!({ "publishAt": at, "again": true }));
    assert_eq!(back["standing"]["goesLiveAt"], at);

    // Without an earlier version there is nothing to put back, whoever asks.
    let known = format!("{down}?plan={at}");
    desk.ana.post(&known, json!({})).await.expect(200);
    let done = desk.ana.publish(&path).await.expect(200).json();
    assert_eq!(done["canPutBack"], false);
    let back = desk.ana.post(&format!("{path}/put-back"), json!({})).await;
    assert_eq!(back.expect(409).json()["error"], "no_earlier");
}

/// A page says which of the shared parts on it have changes that visitors do
/// not see yet.
#[tokio::test]
async fn a_page_offers_the_changed_parts_on_it() {
    let desk = Desk::new().await;
    let hours = Hours::on(&desk).await;
    let part = hours.part.clone();
    let checks = desk.checks(&desk.ana).await;
    assert_eq!(checks["drafts"], json!([]), "{checks}");
    hours.say(&desk.ana, "Open from 9").await;
    let checks = desk.checks(&desk.ana).await;
    let offer = &checks["drafts"][0];
    assert_eq!(
        (&offer["id"], &offer["public"], &offer["suggested"]),
        (&json!(part), &json!(true), &json!(false)),
        "{checks}"
    );
    let along = json!({ "id": part, "seen": offer["seen"] });
    desk.publish(json!({ "seen": checks["seen"], "with": [along] }))
        .await;
    assert_eq!(desk.checks(&desk.ana).await["drafts"], json!([]));
}

/// Visitors meet a new part only once a page with it is online. Both can go out
/// in one step, and nothing goes out unasked.
#[tokio::test]
async fn a_part_offers_the_pages_that_wait_for_it() {
    let desk = Desk::new().await;
    let hours = Hours::on(&desk).await;
    let path = format!("/pages/{}", hours.part);
    let look = || async { desk.ana.get(&format!("{path}/checks")).await.json() };
    hours.say(&desk.ana, "Open from 9").await;
    let checks = look().await;
    let offer = &checks["drafts"][0];
    assert_eq!(
        (&offer["id"], &offer["public"], &offer["suggested"]),
        (&json!(desk.page), &json!(true), &json!(false)),
        "{checks}"
    );
    assert_eq!(checks["shownOn"]["pages"], 0);
    assert_eq!(checks["atOnce"], false, "it would tell nobody: {checks}");
    let along = json!({ "id": desk.page, "seen": offer["seen"] });
    let both = json!({ "seen": checks["seen"], "with": [along] });
    desk.ana
        .post(&format!("{path}/publish"), both)
        .await
        .expect(200);
    let checks = look().await;
    assert_eq!(checks["drafts"], json!([]));
    assert_eq!(checks["shownOn"]["pages"], 1);
}

/// A shared part that is public and stands on the page of the desk.
struct Hours {
    part: String,
    text: String,
}

impl Hours {
    async fn on(desk: &Desk) -> Self {
        let node = json!({ "id": new_id(), "kind": "section", "props": {}, "children": [
            { "id": new_id(), "kind": "text", "props": { "text": "Open from 8" }, "children": [] }
        ] });
        let part = json!({ "name": "Hours", "node": node });
        let part = desk.ana.post("/sites/s/parts", part).await.expect(201);
        let part = part.json()["id"].as_str().unwrap().to_owned();
        desk.ana
            .publish(&format!("/pages/{part}"))
            .await
            .expect(200);
        desk.add(
            json!({ "id": new_id(), "kind": "part", "props": { "part": part }, "children": [] }),
        )
        .await;
        let tree = pages::get(&desk.app.pool, &part)
            .await
            .unwrap()
            .unwrap()
            .tree;
        let top = &tree.children[0];
        let text = top.children.first().unwrap_or(top).id.clone();
        Self { part, text }
    }

    async fn say(&self, who: &Person, words: &str) {
        let patch = json!([{ "op": "set", "id": self.text, "prop": "text", "value": words }]);
        let path = format!("/sites/s/pages/{}/changes", self.part);
        let body = json!({ "keep": true, "patch": patch });
        who.post(&path, body).await.expect(201);
    }
}

/// Everybody who writes can correct the words of a shared part. Whoever puts it
/// online, by itself or with a page, is told whose words go along.
#[tokio::test]
async fn two_people_edit_one_shared_part() {
    let desk = Desk::new().await;
    let hours = Hours::on(&desk).await;
    let of = format!("/pages/{}", hours.part);
    desk.publish(json!({ "seen": desk.checks(&desk.ana).await["seen"] }))
        .await;
    let ben = desk.app.person("ben", "editor").await;
    sqlx::query("UPDATE users SET may_design = 0 WHERE name = 'ben'")
        .execute(&desk.app.pool)
        .await
        .unwrap();
    let shows = |words: &str| {
        let page = desk.app.state.public_dir.join("prices/index.html");
        std::fs::read_to_string(page).unwrap().contains(words)
    };
    assert!(shows("Open from 8"));
    ben.get(&format!("{of}/canvas")).await.expect(200);
    hours.say(&ben, "Open from 9").await;

    // Ana's page offers the part with the name of who changed it.
    let checks = desk.checks(&desk.ana).await;
    let offer = checks["drafts"][0].clone();
    assert_eq!(offer["waiting"][0]["name"], "ben", "{checks}");
    // Ben goes on while she looks at it. So nothing goes online, also not the page.
    hours.say(&ben, "Open from ten").await;
    let path = format!("/pages/{}/publish", desk.page);
    let body = |checks: &Value, offer: &Value| json!({ "seen": checks["seen"], "with": [{ "id": offer["id"], "seen": offer["seen"] }] });
    let refused = desk.ana.post(&path, body(&checks, &offer)).await;
    let refused = refused.expect(409).json();
    assert_eq!(
        (&refused["error"], &refused["id"], &refused["by"]),
        (&json!("moved"), &json!(hours.part), &json!("ben")),
    );
    assert!(shows("Open from 8"));
    // An older script that says nothing about what it saw is told as well.
    let bare = desk.ana.post(&format!("{of}/publish"), json!({})).await;
    let bare = bare.expect(409).json();
    assert_eq!(
        (&bare["error"], &bare["by"]),
        (&json!("look_first"), &json!(["ben"]))
    );

    // Both wrote in it now, and each is told about the other.
    let title = json!({ "title": "Our hours" });
    desk.ana.patch(&of, title).await.expect(200);
    for (who, other) in [(&desk.ana, "ben"), (&ben, "ana")] {
        let checks = who.get(&format!("{of}/checks")).await.expect(200).json();
        let names: Vec<&Value> = checks["waiting"]
            .as_array()
            .unwrap()
            .iter()
            .map(|who| &who["name"])
            .collect();
        assert_eq!(names, [other], "{checks}");
    }
    let checks = desk.checks(&desk.ana).await;
    let body = body(&checks, &checks["drafts"][0]);
    desk.ana.post(&path, body).await.expect(200);
    assert!(shows("Open from ten"));
    desk.app.same_as_a_full_build().await;
}

/// Posts are online while nothing leads to them: the first one can put their
/// list into the menu, and Home names the list until something does.
#[tokio::test]
async fn the_first_post_puts_its_list_into_the_menu() {
    let app = App::new().await;
    let ana = app.person("ana", "owner").await;
    let place = |name: &'static str, kit: &'static str| {
        let ana = &ana;
        async move {
            let kit = json!({ "name": name, "kit": kit, "pages": true });
            let made = ana.post("/sites/s/collections", kit).await;
            made.expect(201).json()["id"].as_str().unwrap().to_owned()
        }
    };
    let post = |id: &str, title: &'static str| {
        let path = format!("/collections/{id}/items");
        let ana = &ana;
        async move {
            let body = json!({ "data": { "title": title } });
            let item = ana.post(&path, body).await.expect(201).json();
            format!("/items/{}", item["id"].as_str().unwrap())
        }
    };
    let publish = |path: String, menu: bool| {
        let ana = &ana;
        async move {
            let checks = ana.get(&format!("{path}/checks")).await.expect(200).json();
            let drafts = checks["drafts"].as_array().unwrap().iter();
            let with: Vec<_> = drafts
                .map(|one| json!({ "id": one["id"], "seen": one["seen"] }))
                .collect();
            let body = json!({ "seen": checks["seen"], "with": with, "menu": menu });
            let done = ana.post(&format!("{path}/publish"), body).await;
            done.expect(200);
        }
    };
    let lists =
        || async { ana.get("/sites/s/reminders").await.expect(200).json()["lists"].clone() };
    let posts = place("Posts", "posts").await;
    let first = post(&posts, "We open").await;
    let checks = ana.get(&format!("{first}/checks")).await.expect(200).json();
    assert_eq!(checks["menu"], false, "{checks}");
    let list = checks["list"].clone();
    assert_eq!(
        (&list["title"], &list["online"]),
        (&json!("Posts"), &json!(false))
    );
    publish(first, false).await;
    assert_eq!(lists().await[0]["id"], list["id"]);

    // It is a question for the first post only. Home reminds of the rest.
    let second = post(&posts, "We bake").await;
    let checks = ana
        .get(&format!("{second}/checks"))
        .await
        .expect(200)
        .json();
    assert_eq!(
        (&checks["menu"], &checks["list"]),
        (&Value::Null, &Value::Null)
    );
    publish(second, true).await;
    let menu = ana.get("/sites/s/menu").await.expect(200).json();
    assert_eq!(menu["links"][0]["href"], "/blog/", "{menu}");
    assert_eq!(menu["links"].as_array().unwrap().len(), 1);
    assert_eq!(lists().await, json!([]));
    let shown = std::fs::read_to_string(app.state.public_dir.join("blog/we-bake/index.html"));
    assert!(shown.unwrap().contains("href=\"/blog/\""));

    // The list goes online with its first post, and into the menu.
    let work = place("Projects", "projects").await;
    publish(post(&work, "A garden").await, true).await;
    let menu = ana.get("/sites/s/menu").await.expect(200).json();
    assert_eq!(menu["links"][1]["label"], "Projects", "{menu}");
    assert_eq!(lists().await, json!([]));

    // Posts have the look around them, also when every page is off the site.
    let pages = ana.get("/dashboard/pages").await.expect(200).json();
    let look = || async { ana.get("/sites/s/appearance").await.expect(200).json() };
    for page in pages["pages"].as_array().unwrap() {
        if page["standing"]["public"] == true {
            let path = format!("/pages/{}/unpublish", page["id"].as_str().unwrap());
            ana.post(&path, json!({})).await.expect(200);
        }
    }
    let doc = look().await;
    assert_eq!(
        doc["offline"],
        Value::Null,
        "visitors read the posts: {doc}"
    );
}

/// The page that shows a new shared part is offered with it. What visitors
/// read on that page already is no reason to look at it again.
#[tokio::test]
async fn a_live_page_that_goes_along_has_only_its_new_problems() {
    let desk = Desk::new().await;
    let sample = json!({ "id": new_id(), "kind": "text", "children": [],
        "props": { "text": "Call us on 0555 0100" } });
    desk.add(sample).await;
    desk.publish(json!({})).await;
    let node = json!({ "id": new_id(), "kind": "section", "props": {}, "children": [
        { "id": new_id(), "kind": "text", "props": { "text": "Book now" }, "children": [] }
    ] });
    let part = json!({ "name": "Book now", "node": node });
    let part = desk.ana.post("/sites/s/parts", part).await;
    let part = part.expect(201).json()["id"].clone();
    desk.add(json!({ "id": new_id(), "kind": "part", "props": { "part": part }, "children": [] }))
        .await;
    let offer = || async {
        let path = format!("/pages/{}/checks", part.as_str().unwrap());
        let checks = desk.ana.get(&path).await.expect(200).json();
        checks["drafts"][0].clone()
    };
    let one = offer().await;
    assert_eq!(one["id"], json!(desk.page), "{one}");
    let findings = one["findings"].as_array().unwrap();
    let code = |code: &str| findings.iter().find(|f| f["code"] == code).unwrap();
    assert_eq!(code("sample_fact")["known"], true, "{one}");
    assert_eq!(code("alt")["known"], true, "{one}");
    assert_eq!(one["ready"], true, "{one}");

    let new = json!({ "id": new_id(), "kind": "text", "children": [],
        "props": { "text": "Open Tuesday to Saturday, 9:00 to 18:00" } });
    desk.add(new).await;
    let one = offer().await;
    assert_eq!(one["ready"], false, "{one}");
}
