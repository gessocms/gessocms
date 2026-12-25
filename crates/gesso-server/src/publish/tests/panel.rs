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

/// Whoever changes a number to call means every place that has it.
#[tokio::test]
async fn an_old_number_on_other_pages_is_named_until_they_are_changed() {
    let desk = Desk::new().await;
    let (here, there) = (new_id(), new_id());
    let button = |id: &str, number: &str| {
        json!({ "id": id, "kind": "button", "children": [],
            "props": { "label": number, "href": format!("tel:{number}") } })
    };
    desk.add(button(&here, "05550100")).await;
    let other = desk.app.page("contact").await;
    let edit = async |patch: Value| {
        let body = json!({ "keep": true, "patch": patch });
        let path = format!("/sites/s/pages/{other}/changes");
        desk.ana.post(&path, body).await.expect(201);
    };
    // A longer number begins with the old one.
    let longer = json!({ "op": "insert", "parent": other, "index": 0, "node": button(&new_id(), "0555010022") });
    edit(json!([longer])).await;
    let publish = format!("/pages/{other}/publish");
    desk.ana.post(&publish, json!({})).await.expect(200);
    desk.publish(json!({ "seen": desk.checks(&desk.ana).await["seen"] }))
        .await;
    let set =
        |id: &str, value: &str| json!([{ "op": "set", "id": id, "prop": "href", "value": value }]);
    desk.change(&desk.ana, set(&here, "tel:0201118")).await;
    let codes = async || {
        let checks = desk.checks(&desk.ana).await;
        let all = checks["findings"].as_array().unwrap().iter();
        let all = all.filter(|f| f["code"] == "same_elsewhere").cloned();
        (checks["atOnce"] == true, all.collect::<Vec<_>>())
    };
    assert_eq!(codes().await, (true, vec![]));

    edit(json!([{ "op": "insert", "parent": other, "index": 0, "node": button(&there, "05550100") }])).await;
    let (at_once, found) = codes().await;
    assert!(!at_once);
    let message = "You changed 05550100 here. It is still on “contact”.";
    assert_eq!(found[0]["message"], message, "{found:?}");
    assert_eq!(found[0]["places"][0]["id"], json!(other));
    // It is settled as soon as the other draft has the new one, too.
    edit(set(&there, "tel:0201118")).await;
    assert_eq!(codes().await.1.len(), 0);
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

/// The checklist looks at the page in dark mode too, once the site has one.
#[tokio::test]
async fn text_that_is_lost_in_the_dark_is_found_by_the_server() {
    let desk = Desk::new().await;
    let text = |words: &str, style: Value| {
        json!({ "id": new_id(), "kind": "text", "children": [],
            "props": { "text": words }, "style": style })
    };
    let boxed = |style: Value, inside: Value| {
        json!({ "id": new_id(), "kind": "container", "props": {}, "style": style,
            "children": [inside] })
    };
    for node in [
        text(
            "Lost at night",
            json!({ "color": "#222222", "dark:color": "#101010" }),
        ),
        // The page puts a color that can be read in its place.
        text("Dark on its own", json!({ "color": "#222222" })),
        // It stays light with what is in it.
        boxed(
            json!({ "background-color": "#ffffff" }),
            text("On white", json!({ "color": "#222222" })),
        ),
        boxed(
            json!({ "background-color": "#ffffff", "dark:background-color": "#000000" }),
            text(
                "On black",
                json!({ "color": "#222222", "dark:color": "#222222" }),
            ),
        ),
    ] {
        desk.add(node).await;
    }
    let codes = |checks: &Value| {
        let all = checks["findings"].as_array().unwrap().iter();
        let all = all.map(|one| one["code"].as_str().unwrap().to_owned());
        all.filter(|code| code.starts_with("contrast"))
            .collect::<Vec<_>>()
    };
    let checks = desk.checks(&desk.ana).await;
    assert!(codes(&checks).is_empty(), "{checks}");

    let owner = desk.app.person("olga", "owner").await;
    let look = "/sites/s/appearance";
    let mut doc = owner.get(look).await.json();
    doc["theme"] = json!({ "font": "system", "ink": "#101010", "paper": "#fafafa" });
    doc["own"] = json!({ "dark": "device" });
    owner.put(look, doc).await.expect(200);
    let checks = desk.checks(&desk.ana).await;
    assert_eq!(codes(&checks), ["contrast_dark"], "{checks}");
    let found = find(&checks, "contrast_dark");
    assert_eq!(
        found["message"],
        "In dark mode, “On black” and “Lost at night” are hard to read against the color behind."
    );
    assert_eq!(found["nodes"].as_array().unwrap().len(), 2);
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

/// However short a text is and however it got into another draft: it says whose
/// it is as long as nobody has published it.
#[tokio::test]
async fn a_short_text_keeps_its_author_in_every_copy() {
    let desk = Desk::new().await;
    let ben = desk.app.person("ben", "editor").await;
    let names = async |path: &str| {
        let checks = desk.ana.get(&format!("{path}/checks")).await.expect(200);
        let waiting = checks.json()["waiting"].clone();
        let all = waiting.as_array().unwrap().iter();
        all.map(|who| who["name"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    let words = |id: &str, says: &str| json!({ "id": id, "kind": "text", "props": { "text": says }, "children": [] });
    let section = |id: &str, says: &[(&str, &str)]| {
        let children: Vec<_> = says.iter().map(|(id, says)| words(id, says)).collect();
        json!({ "id": id, "kind": "section", "props": {}, "children": children })
    };
    let insert = |page: &str, node: &Value| json!([{ "op": "insert", "parent": page, "index": 0, "node": node }]);
    let change = async |who: &Person, page: &str, patch: Value| {
        let path = format!("/sites/s/pages/{page}/changes");
        let body = json!({ "keep": true, "patch": patch });
        who.post(&path, body).await.expect(201);
    };
    let part = async |name: &str, node: &Value| {
        let part = json!({ "name": name, "node": node });
        let part = desk.ana.post("/sites/s/parts", part).await.expect(201);
        part.json()["id"].as_str().unwrap().to_owned()
    };

    // A part of a section that Ben put on the page, and one with a word of his.
    let (top, text) = (new_id(), new_id());
    let node = section(&top, &[(&text, "Closed")]);
    change(&ben, &desk.page, insert(&desk.page, &node)).await;
    let made = part("Closed", &node).await;
    assert_eq!(names(&format!("/pages/{made}")).await, ["ben"]);
    let (mine, his) = (new_id(), new_id());
    let node = section(&top, &[(&mine, "Open"), (&his, "Monday")]);
    let node =
        json!({ "id": new_id(), "kind": "section", "props": {}, "children": node["children"] });
    change(&desk.ana, &desk.page, insert(&desk.page, &node)).await;
    let own = part("Mine", &node).await;
    assert_eq!(names(&format!("/pages/{own}")).await, [""; 0]);
    let set = json!([{ "op": "set", "id": his, "prop": "text", "value": "Tuesday" }]);
    change(&ben, &desk.page, set).await;
    let mut node = node;
    node["children"][1]["props"]["text"] = json!("Tuesday");
    let both = part("Both", &node).await;
    assert_eq!(names(&format!("/pages/{both}")).await, ["ben"]);

    // Pasted on another page, where it has ids of its own.
    let other = desk.app.page("other").await;
    let pasted = words(&new_id(), "Tuesday");
    change(&desk.ana, &other, insert(&other, &pasted)).await;
    assert_eq!(names(&format!("/pages/{other}")).await, ["ben"]);
    // Words that the program offers belong to nobody.
    let third = desk.app.page("third").await;
    change(&ben, &other, insert(&other, &words(&new_id(), "Paragraph"))).await;
    let mine = words(&new_id(), "Paragraph");
    change(&desk.ana, &third, insert(&third, &mine)).await;
    assert_eq!(names(&format!("/pages/{third}")).await, [""; 0]);

    // The words of a page in a shared part, which becomes a normal section.
    let tree = pages::get(&desk.app.pool, &made)
        .await
        .unwrap()
        .unwrap()
        .tree;
    let inside = tree.children[0].children[0].id.clone();
    desk.publish(json!({ "seen": desk.checks(&desk.ana).await["seen"] }))
        .await;
    let seen = desk.ana.seen(&format!("/pages/{made}")).await;
    let path = format!("/pages/{made}/publish");
    desk.ana
        .post(&path, json!({ "seen": seen }))
        .await
        .expect(200);
    let placed = new_id();
    let use_it = json!({ "id": placed, "kind": "part", "props": { "part": made }, "children": [] });
    change(&desk.ana, &third, insert(&third, &use_it)).await;
    let differs = json!({ inside: { "text": "Shut" } });
    let set = json!([{ "op": "set", "id": placed, "prop": "own", "value": differs }]);
    change(&ben, &third, set).await;
    let blocks = section(&new_id(), &[(&new_id(), "Shut")]);
    let mut patch = insert(&third, &blocks);
    patch
        .as_array_mut()
        .unwrap()
        .insert(0, json!({ "op": "remove", "id": placed }));
    change(&desk.ana, &third, patch).await;
    assert_eq!(names(&format!("/pages/{third}")).await, ["ben"]);

    // A template that starts as a copy of a page.
    let posts = json!({ "name": "Posts", "slug": "posts", "route": "posts" });
    let posts = desk.ana.post("/sites/s/collections", posts).await;
    let posts = posts.expect(201).json()["id"].as_str().unwrap().to_owned();
    let path = format!("/collections/{posts}/templates");
    let copy = json!({ "title": "Copy", "copy_of": third });
    let copy = desk.ana.post(&path, copy).await.expect(201).json();
    let copy = format!("/pages/{}", copy["id"].as_str().unwrap());
    assert_eq!(names(&copy).await, ["ben"]);
}

/// The same for what has left the site, and for what was cut before the page
/// it stood on went online.
#[tokio::test]
async fn a_short_text_that_nobody_can_read_any_more_has_its_author_again() {
    let desk = Desk::new().await;
    let ben = desk.app.person("ben", "editor").await;
    let page = format!("/pages/{}", desk.page);
    let text = |says: &str| json!({ "id": new_id(), "kind": "text", "props": { "text": says }, "children": [] });
    // Whose text Ana hears of when she pastes it on a new page.
    let pasted = async |slug: &str, says: &str| {
        let other = desk.app.page(slug).await;
        let add = json!([{ "op": "insert", "parent": other, "index": 0, "node": text(says) }]);
        let path = format!("/sites/s/pages/{other}/changes");
        let body = json!({ "keep": true, "patch": add });
        desk.ana.post(&path, body).await.expect(201);
        let checks = desk.ana.get(&format!("/pages/{other}/checks")).await;
        let waiting = checks.expect(200).json()["waiting"].clone();
        let all = waiting.as_array().unwrap().iter();
        all.map(|who| who["name"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    let add =
        |node: &Value| json!([{ "op": "insert", "parent": desk.page, "index": 0, "node": node }]);
    let shut = text("Shut");
    desk.change(&ben, add(&shut)).await;
    desk.ana.publish(&page).await.expect(200);
    assert_eq!(pasted("a", "Shut").await, [""; 0]);
    let off = format!("{page}/unpublish");
    desk.ana.post(&off, Value::Null).await.expect(200);
    assert_eq!(pasted("b", "Shut").await, ["ben"]);

    // The same after it was in the trash.
    desk.change(&ben, add(&text("Gone"))).await;
    desk.ana.publish(&page).await.expect(200);
    desk.ana.delete(&page).await.expect(204);
    let restore = format!("{page}/restore");
    desk.ana.post(&restore, json!({})).await.expect(200);
    assert_eq!(pasted("e", "Gone").await, ["ben"]);

    // It was public, went, and comes back with an undo.
    desk.ana.publish(&page).await.expect(200);
    let out = json!([{ "op": "remove", "id": shut["id"] }]);
    desk.change(&desk.ana, out).await;
    let history = format!("/sites/s{page}/changes");
    let all = desk.ana.get(&history).await.json();
    let undo = format!(
        "{history}/{}/undo",
        all["changes"][0]["id"].as_str().unwrap()
    );
    desk.ana.publish(&page).await.expect(200);
    desk.ana.post(&undo, json!({})).await.expect(200);
    assert_eq!(pasted("c", "Shut").await, ["ben"]);

    let late = text("Late");
    desk.change(&ben, add(&late)).await;
    let out = json!([{ "op": "remove", "id": late["id"] }]);
    desk.change(&desk.ana, out).await;
    desk.ana.publish(&page).await.expect(200);
    assert_eq!(pasted("d", "Late").await, ["ben"]);
}

/// A post that starts with what somebody else wrote in another one.
#[tokio::test]
async fn a_new_post_names_whose_long_text_it_repeats() {
    let desk = Desk::new().await;
    let ben = desk.app.person("ben", "editor").await;
    let posts = json!({ "name": "Posts", "slug": "posts", "kit": "posts" });
    let posts = desk.ana.post("/sites/s/collections", posts).await;
    let posts = posts.expect(201).json()["id"].as_str().unwrap().to_owned();
    let path = format!("/collections/{posts}/items");
    let new = |title: &str, words: &str| json!({ "data": { "title": title, "excerpt": words } });
    let whose = async |title: &str, words: &str| {
        let mine = desk.ana.post(&path, new(title, words)).await;
        let mine = mine.expect(201).json();
        let checks = format!("/items/{}/checks", mine["id"].as_str().unwrap());
        let checks = desk.ana.get(&checks).await.expect(200).json();
        checks["waiting"][0]["name"].clone()
    };
    let baked = "Everything is baked here, every morning from four";
    ben.post(&path, new("First", baked)).await.expect(201);
    assert_eq!(whose("Second", baked).await, "ben");

    // What visitors could read is anybody's, until it is in the trash.
    let closed = "We are closed on Monday, and on every second Sunday";
    let made = ben.post(&path, new("Third", closed)).await.expect(201);
    let third = format!("/items/{}", made.json()["id"].as_str().unwrap());
    ben.publish(&third).await.expect(200);
    ben.delete(&third).await.expect(204);
    assert_eq!(whose("Fourth", closed).await, "ben");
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

/// The AI had no number for it. The page that leads there may not take it along.
#[tokio::test]
async fn a_linked_draft_with_a_place_left_open_is_not_chosen_in_advance() {
    let desk = Desk::new().await;
    let made = desk.app.page("workshops").await;
    let link = json!({ "id": new_id(), "kind": "link", "children": [],
        "props": { "text": "Workshops", "href": "/workshops/" } });
    desk.add(link).await;
    let offer = async || desk.checks(&desk.ana).await["drafts"][0].clone();
    assert_eq!(offer().await["ready"], true);
    let mut conn = desk.app.pool.acquire().await.unwrap();
    let mut page = pages::get_in(&mut conn, &made).await.unwrap().unwrap();
    page.title = "Workshops for [price]".into();
    pages::update_by(
        &mut conn,
        &page,
        &Author::user(&desk.ana.id),
        gesso_db::Right::Design,
    )
    .await
    .unwrap();
    drop(conn);
    // A person may write in brackets.
    assert_eq!(offer().await["ready"], true);
    let mut conn = desk.app.pool.acquire().await.unwrap();
    sqlx::query(
        "INSERT INTO change_sets (id, site_id, app, state, note, created_at, updated_at, expires_at)
         SELECT 'ch_1', site_id, 'AI', 'kept', '', 1, 1, 1 FROM pages WHERE id = ?",
    )
    .bind(&made)
    .execute(&mut *conn)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO change_parts (id, set_id, kind, subject_kind, subject, name, status, created_at, updated_at)
         VALUES ('1', 'ch_1', 'draft', 'page', ?, '', 'kept', 1, 1)",
    )
    .bind(&made)
    .execute(&mut *conn)
    .await
    .unwrap();
    drop(conn);
    let offer = offer().await;
    assert_eq!(offer["ready"], false, "{offer}");
    let found = offer["findings"].as_array().unwrap();
    assert!(found.iter().any(|one| one["code"] == "open_place"));
}

/// A policy stops the frame of a video, but the browser has asked for its
/// computer by then.
#[tokio::test]
async fn a_draft_that_nobody_has_read_names_a_video_and_opens_none() {
    let desk = Desk::new().await;
    let video = json!({ "id": new_id(), "kind": "embed", "children": [],
        "props": { "href": "https://www.youtube.com/watch?v=dQw4w9WgXcQ" } });
    desk.add(video).await;
    let path = format!("/pages/{}/preview", desk.page);
    let read = desk.ana.get(&path).await.expect(200).text;
    assert!(read.contains("<iframe src=\"https://www.youtube-nocookie.com/"));
    let mut conn = desk.app.pool.acquire().await.unwrap();
    let target = Target::page(&desk.page);
    pending::mark_unread_in(&mut conn, &target, "Claude", &new_id())
        .await
        .unwrap();
    drop(conn);
    let unread = desk.ana.get(&path).await.expect(200).text;
    assert!(!unread.contains("<iframe") && !unread.contains("preconnect"));
    assert!(unread.contains(">https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ"));
    // A person who asks for it gets the draft as visitors would.
    let whole = desk.ana.get(&format!("{path}?outside=true")).await;
    assert!(whole.expect(200).text.contains("<iframe"));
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

/// An id alone says that there is nothing to tell. Then the draft goes along
/// also when an older text of it is public, and otherwise nothing goes online.
#[tokio::test]
async fn a_public_page_goes_along_by_its_id_or_the_answer_says_why_not() {
    let desk = Desk::new().await;
    let ben = desk.app.person("ben", "editor").await;
    let other = desk.app.page("allergens").await;
    let along = format!("/pages/{other}");
    let publish = format!("/pages/{}/publish", desk.page);
    let waits = async |id: &str| {
        let sql = "SELECT title <> published_title FROM pages WHERE id = ?";
        let waits = sqlx::query_scalar::<_, bool>(sql).bind(id);
        waits.fetch_one(&desk.app.pool).await.unwrap()
    };
    let title = async |who: &Person, title: &str| {
        let title = json!({ "title": title });
        who.patch(&along, title).await.expect(200);
    };
    desk.ana.publish(&along).await.expect(200);

    title(&desk.ana, "Nuts").await;
    assert!(waits(&other).await);
    desk.say(&desk.ana, "Coffee €14").await;
    desk.publish(json!({ "with": [other] })).await;
    assert!(!waits(&other).await);

    title(&ben, "Nuts and milk").await;
    desk.say(&desk.ana, "Coffee €15").await;
    let now = format!("/pages/{}/approval", desk.page);
    let now = desk.ana.get(&now).await.json();
    let later = json!({
        "revision": now["revision"], "publish_at": "2099-05-07T07:00:00.000Z",
        "with": [other],
    });
    let plan = format!("/pages/{}/schedule", desk.page);
    for (path, body) in [(&publish, json!({ "with": [other] })), (&plan, later)] {
        let refused = desk.ana.post(path, body).await.expect(409).json();
        assert_eq!(
            (&refused["error"], &refused["id"], &refused["by"]),
            (&json!("look_first"), &json!(other), &json!(["ben"]))
        );
    }
    assert!(waits(&other).await);
    assert_eq!(desk.checks(&desk.ana).await["plan"], Value::Null);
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

/// Whatever happens to a draft after it was planned, the plan holds what the
/// planner was shown, and everything says so.
#[tokio::test]
async fn a_plan_holds_what_its_planner_was_shown() {
    let desk = Desk::new().await;
    let ben = desk.app.person("ben", "editor").await;
    let path = format!("/pages/{}", desk.page);
    let history = format!("/sites/s/pages/{}", desk.page);
    // What the plan would put online, and whether it says that the draft is
    // another text by now.
    let plan = async || {
        let row: (String, String) =
            sqlx::query_as("SELECT snapshot_json, authors_json FROM schedules WHERE target_id = ?")
                .bind(&desk.page)
                .fetch_one(&desk.app.pool)
                .await
                .unwrap();
        let checks = desk.checks(&desk.ana).await;
        let older = checks["standing"]["olderPlan"] == true;
        assert_eq!(checks["plan"]["current"], !older, "{checks}");
        let rows = desk.ana.get("/dashboard/pages").await.json()["pages"].clone();
        let mut rows = rows.as_array().unwrap().iter();
        let row_of = rows.find(|row| row["id"] == json!(desk.page)).unwrap();
        assert_eq!(row_of["standing"], checks["standing"]);
        assert!(
            !row.1.contains(&ben.id),
            "she was not told of Ben: {}",
            row.1
        );
        let held: Value = serde_json::from_str(&row.0).unwrap();
        assert!(!held.to_string().contains("BEN"), "{held}");
        (held.to_string().contains("Coffee €20"), older)
    };
    let last = async || {
        let all = desk.ana.get(&format!("{history}/changes")).await.json();
        all["changes"][0]["id"].as_str().unwrap().to_owned()
    };
    let to_live = format!("{path}/back-to-live");

    // Ben's half sentence is there, and Ana takes it out before she plans.
    let half = json!({ "id": new_id(), "kind": "text", "children": [],
        "props": { "text": "BEN HALF SENT" } });
    let add = json!([{ "op": "insert", "parent": desk.page, "index": 0, "node": half }]);
    desk.change(&ben, add).await;
    desk.say(&desk.ana, "Coffee €20").await;
    let out = json!([{ "op": "remove", "id": half["id"] }]);
    desk.change(&desk.ana, out).await;
    let undo = format!("{history}/changes/{}/undo", last().await);
    let checks = desk.checks(&desk.ana).await;
    assert_eq!(checks["waiting"], json!([]), "{checks}");
    let now = desk.ana.get(&format!("{path}/approval")).await.json();
    let later = json!({ "revision": now["revision"], "seen": checks["seen"],
        "publish_at": "2099-05-07T07:00:00.000Z" });
    let schedule = format!("{path}/schedule");
    desk.ana.post(&schedule, later).await.expect(200);
    assert_eq!(plan().await, (true, false));

    // Undo brings his words back into the draft. They stay there.
    desk.ana.post(&undo, json!({})).await.expect(200);
    assert_eq!(plan().await, (true, true));
    let checks = desk.checks(&desk.ana).await;
    assert_eq!(checks["waiting"][0]["name"], "ben");
    let redo = json!([{ "op": "remove", "id": half["id"] }]);
    desk.change(&desk.ana, redo).await;
    assert_eq!(plan().await, (true, false));

    // Back to what is live, and on from there.
    desk.ana.post(&to_live, json!({})).await.expect(200);
    assert_eq!(plan().await, (true, true));
    desk.say(&desk.ana, "Coffee €15").await;
    assert_eq!(plan().await, (true, true));
    let kept = desk.ana.get(&format!("{history}/versions")).await.json();
    let safety = kept["versions"].as_array().unwrap().iter();
    let safety = safety.clone().find(|v| v["kind"] == "safety").unwrap();
    let safety = safety["id"].as_str().unwrap();
    let restore = format!("{history}/versions/{safety}/restore");
    desk.ana.post(&restore, json!({})).await.expect(200);
    assert_eq!(plan().await, (true, false));

    // A colleague writes, and somebody keeps a suggestion.
    desk.say(&ben, "Coffee €21").await;
    assert_eq!(plan().await, (true, true));
    let set = json!([{ "op": "set", "id": desk.text, "prop": "text", "value": "Coffee €20" }]);
    let body = json!({ "keep": false, "patch": set });
    let changes = format!("{history}/changes");
    let made = desk.ana.post(&changes, body).await.expect(201).json();
    let keep = format!("{changes}/{}/keep", made["id"].as_str().unwrap());
    desk.ana.post(&keep, json!({})).await.expect(200);
    assert_eq!(plan().await, (true, false));
    desk.say(&desk.ana, "Coffee €22").await;

    super::super::schedule::fire_due(&desk.app.state, i64::MAX)
        .await
        .unwrap();
    let page = desk.app.state.public_dir.join("prices/index.html");
    let page = std::fs::read_to_string(page).unwrap();
    assert!(
        page.contains("Coffee €20") && !page.contains("BEN"),
        "{page}"
    );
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

/// The design of a post can show a shared part too, and the canvas shows its draft.
#[tokio::test]
async fn a_post_names_the_changed_parts_of_its_design() {
    let desk = Desk::new().await;
    let hours = Hours::on(&desk).await;
    let posts = json!({ "name": "Posts", "slug": "posts", "route": "posts" });
    let posts = desk.ana.post("/sites/s/collections", posts).await;
    let posts = posts.expect(201).json()["id"].as_str().unwrap().to_owned();
    let copy = json!({ "title": "Post", "copy_of": desk.page });
    let copy = (desk
        .ana
        .post(&format!("/collections/{posts}/templates"), copy))
    .await;
    let design = copy.expect(201).json()["id"].as_str().unwrap().to_owned();
    let post = json!({ "data": {} });
    let post = (desk.ana.post(&format!("/collections/{posts}/items"), post)).await;
    let post = post.expect(201).json()["id"].as_str().unwrap().to_owned();
    let parts = async || {
        let checks = desk.ana.get(&format!("/items/{post}/checks")).await;
        let checks = checks.expect(200).json();
        let drafts = checks["drafts"].as_array().unwrap().iter();
        let parts = drafts.filter(|draft| draft["kind"] == "part");
        parts.map(|part| part["id"].clone()).collect::<Vec<_>>()
    };
    assert_eq!(parts().await, [json!(null); 0]);
    hours.say(&desk.ana, "Open from 9").await;
    assert_eq!(parts().await, [json!(hours.part)]);

    // Visitors get the design that is online, whatever its draft says.
    let design = format!("/pages/{design}");
    desk.ana.publish(&design).await.expect(200);
    let tree = pages::get(&desk.app.pool, design.trim_start_matches("/pages/"));
    let tree = tree.await.unwrap().unwrap().tree;
    let placed = tree.children.iter().find(|node| node.kind == "part");
    let out = json!([{ "op": "remove", "id": placed.unwrap().id }]);
    let body = json!({ "keep": true, "patch": out });
    let path = format!("/sites/s{design}/changes");
    desk.ana.post(&path, body).await.expect(201);
    let checks = desk.ana.get(&format!("{design}/checks")).await.json();
    assert_eq!(checks["lays"], "Posts", "what the layout is for: {checks}");
    assert_eq!(desk.checks(&desk.ana).await["lays"], json!(null));
    assert_eq!(parts().await, [json!(hours.part)]);
    desk.ana.publish(&design).await.expect(200);
    assert_eq!(parts().await, [json!(null); 0]);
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

/// The words a draft began with are those of whoever made it, also when they
/// come back long after they were online.
#[tokio::test]
async fn the_first_words_come_back_with_who_wrote_them() {
    let desk = Desk::new().await;
    let ben = desk.app.person("ben", "editor").await;
    let posts = json!({ "name": "Posts", "slug": "posts", "kit": "posts" });
    let posts = desk.ana.post("/sites/s/collections", posts).await;
    let posts = posts.expect(201).json()["id"].as_str().unwrap().to_owned();
    // Many titles: what they are called in the log must not get mixed up.
    for n in 0..8 {
        let new = json!({ "data": { "title": format!("Old {n}") } });
        let path = format!("/collections/{posts}/items");
        let post = desk.ana.post(&path, new).await.expect(201).json();
        let of = format!("/items/{}", post["id"].as_str().unwrap());
        desk.ana.publish(&of).await.expect(200);
        let title = json!({ "set": { "title": format!("New {n}") } });
        ben.patch(&of, title).await.expect(200);
        ben.publish(&of).await.expect(200);
        let id = post["id"].as_str().unwrap();
        let all = ben.get(&format!("/sites/s/items/{id}/changes")).await;
        let change = all.expect(200).json()["changes"][0]["id"].clone();
        let undo = format!(
            "/sites/s/items/{id}/changes/{}/undo",
            change.as_str().unwrap()
        );
        ben.post(&undo, json!({})).await.expect(200);
        let checks = ben.get(&format!("{of}/checks")).await.expect(200).json();
        assert_eq!(checks["waiting"][0]["name"], "ana", "{n}: {checks}");
        // Nobody else wrote what is live, so going back there names nobody.
        ben.post(&format!("{of}/back-to-live"), json!({}))
            .await
            .expect(200);
        let checks = ben.get(&format!("{of}/checks")).await.expect(200).json();
        assert_eq!(checks["waiting"], json!([]));
    }
}

/// A new title of the list waits in its draft. The menu that a post brings along
/// says what visitors read on that page, and so does what Home offers.
#[tokio::test]
async fn the_menu_does_not_say_the_unpublished_title_of_a_list() {
    let app = App::new().await;
    let ana = app.person("ana", "owner").await;
    let ben = app.person("ben", "editor").await;
    let kit = json!({ "name": "Posts", "kit": "posts", "pages": true });
    let made = ana.post("/sites/s/collections", kit).await.expect(201);
    let items = format!("/collections/{}/items", made.json()["id"].as_str().unwrap());
    let body = json!({ "data": { "title": "We open" } });
    let item = ana.post(&items, body).await.expect(201).json();
    let item = format!("/items/{}", item["id"].as_str().unwrap());
    let checks = || async { ana.get(&format!("{item}/checks")).await.expect(200).json() };
    let list = format!("/pages/{}", checks().await["list"]["id"].as_str().unwrap());
    ana.publish(&list).await.expect(200);
    let title = json!({ "title": "Secret plans" });
    ben.patch(&list, title).await.expect(200);

    let shown = checks().await;
    assert_eq!(shown["list"]["title"], "Posts", "{shown}");
    let body = json!({ "seen": shown["seen"] });
    ana.post(&format!("{item}/publish"), body).await.expect(200);
    let open = ana.get("/sites/s/reminders").await.expect(200).json();
    assert_eq!(open["lists"][0]["title"], "Posts", "{open}");
    let body = json!({ "seen": checks().await["seen"], "menu": true });
    ana.post(&format!("{item}/publish"), body).await.expect(200);
    let menu = ana.get("/sites/s/menu").await.expect(200).json();
    assert_eq!(menu["links"][0]["label"], "Posts", "{menu}");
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
