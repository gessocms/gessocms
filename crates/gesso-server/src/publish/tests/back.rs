//! The way back after a publish, over HTTP.

use crate::testkit::{App, Person, SITE};
use gesso_core::content::new_id;
use serde_json::{json, Value};

struct Desk {
    app: App,
    owner: Person,
    page: String,
    text: String,
}

impl Desk {
    /// A page that says “Coffee €12”, public, with a host and a webhook that
    /// hear of everything.
    async fn new() -> Self {
        let app = App::new().await;
        let owner = app.person("olga", "owner").await;
        let page = app.page("prices").await;
        let text = new_id();
        let desk = Self {
            app,
            owner,
            page,
            text,
        };
        let node = json!({ "id": desk.text, "kind": "text", "props": { "text": "Coffee €12" },
            "children": [] });
        let add = json!([{ "op": "insert", "parent": desk.page, "index": 0, "node": node }]);
        desk.change(&desk.owner, add).await;
        desk.publish().await;
        sqlx::query(
            "INSERT INTO webhooks (id, url, events, nonce, ciphertext, enabled, created_at, updated_at)
             VALUES (?, 'https://hook.test', '[\"page.published\"]', zeroblob(12), zeroblob(32),
                     1, 0, 0)",
        )
        .bind(new_id())
        .execute(&desk.app.pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO deploy_targets (kind, config, auto_deploy, updated_at)
             VALUES ('webhook', '{}', 1, 0)",
        )
        .execute(&desk.app.pool)
        .await
        .unwrap();
        desk
    }

    async fn change(&self, who: &Person, patch: Value) -> Value {
        let path = format!("/sites/s/pages/{}/changes", self.page);
        let body = json!({ "keep": true, "patch": patch });
        who.post(&path, body).await.expect(201).json()
    }

    async fn say(&self, words: &str) -> Value {
        let set = json!([{ "op": "set", "id": self.text, "prop": "text", "value": words }]);
        self.change(&self.owner, set).await
    }

    async fn publish(&self) -> Value {
        let path = format!("/pages/{}/publish", self.page);
        self.owner.post(&path, json!({})).await.expect(200).json()
    }

    fn site_says(&self, words: &str) -> bool {
        let page = self.app.state.public_dir.join("prices/index.html");
        std::fs::read_to_string(page).unwrap().contains(words)
    }

    async fn waiting(&self) -> Vec<i64> {
        sqlx::query_scalar("SELECT next_attempt_at FROM webhook_deliveries ORDER BY rowid")
            .fetch_all(&self.app.pool)
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn publishing_the_same_again_offers_no_way_back() {
    let desk = Desk::new().await;
    let same = desk.publish().await;
    assert_eq!(same["canPutBack"], false, "visitors see what they saw");
}

#[tokio::test]
async fn a_price_goes_online_and_back_before_anybody_outside_hears() {
    let desk = Desk::new().await;
    let saved = desk.say("Coffee €14").await;
    let state = json!({ "public": true, "pending": "changes", "goesLiveAt": null, "review": null });
    assert_eq!(saved["standing"], state);
    let before = gesso_db::now_ms();
    let done = desk.publish().await;
    assert!(desk.site_says("€14"));
    assert_eq!(done["standing"]["pending"], "none");
    assert_eq!(done["canPutBack"], true);
    let due = done["hostGetsItAt"].as_i64().unwrap();
    assert!((before + 29_000..before + 40_000).contains(&due));
    assert_eq!(desk.waiting().await, [due]);
    // The host waits too, and the status says until when.
    crate::deploy::fire_due(&desk.app.state, due - 1)
        .await
        .unwrap();
    let status = desk.owner.get("/publish/status").await.expect(200).json();
    assert_ne!(status["deploy"]["state"], "running", "{status}");

    let path = format!("/pages/{}/put-back", desk.page);
    let body = json!({ "version": done["version"] });
    let back = desk.owner.post(&path, body.clone()).await.expect(200);
    let back = back.json();
    assert!(desk.site_says("€12"));
    assert_eq!(back["noticesLeft"], false);
    assert_eq!(back["standing"], state, "the draft still says €14");
    assert!(desk.waiting().await.is_empty(), "nobody has to be told");
    let entry = desk.app.audit("page.put_back").await;
    assert_eq!(entry[0].1.as_deref(), Some("olga"));

    // Pressed twice, it does not turn round.
    let again = desk.owner.post(&path, body).await.expect(409).json();
    assert_eq!(again["error"], "published_since");
    assert!(desk.site_says("€12"));
    desk.app.same_as_a_full_build().await;
}

#[tokio::test]
async fn what_others_heard_is_corrected() {
    let desk = Desk::new().await;
    desk.say("Coffee €14").await;
    desk.publish().await;
    sqlx::query("UPDATE webhook_deliveries SET attempts = 1, status = 'success'")
        .execute(&desk.app.pool)
        .await
        .unwrap();
    let path = format!("/pages/{}/put-back", desk.page);
    let back = desk.owner.post(&path, json!({})).await.expect(200).json();
    assert_eq!(back["noticesLeft"], true);
    let events: Vec<String> =
        sqlx::query_scalar("SELECT event FROM webhook_deliveries ORDER BY rowid")
            .fetch_all(&desk.app.pool)
            .await
            .unwrap();
    assert_eq!(events, ["page.published", "page.published"]);
}

#[tokio::test]
async fn a_host_gets_the_site_once_the_wait_is_over_also_after_a_restart() {
    let desk = Desk::new().await;
    desk.say("Coffee €14").await;
    let due = desk.publish().await["hostGetsItAt"].as_i64().unwrap();
    let state = desk.app.restart();
    crate::deploy::recover(&state).await;
    crate::deploy::fire_due(&state, due).await.unwrap();
    let waits: Option<i64> = sqlx::query_scalar("SELECT due_at FROM deploy_targets")
        .fetch_one(&desk.app.pool)
        .await
        .unwrap();
    assert_eq!(waits, None);
    was_tried(&desk).await;
}

/// It has no address, so it fails, but it was tried.
async fn was_tried(desk: &Desk) {
    let tried = async {
        loop {
            let status: Option<String> =
                sqlx::query_scalar("SELECT last_status FROM deploy_targets")
                    .fetch_one(&desk.app.pool)
                    .await
                    .unwrap();
            if status.as_deref() == Some("failed") {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    };
    let limit = std::time::Duration::from_secs(10);
    tokio::time::timeout(limit, tried).await.unwrap();
}

#[tokio::test]
async fn the_wait_of_a_host_ends_by_itself() {
    let desk = Desk::new().await;
    desk.say("Coffee €14").await;
    // It sleeps before there is anything to wait for.
    let worker = tokio::spawn(crate::deploy::run(desk.app.state.clone()));
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    desk.publish().await;
    let mut turn = gesso_db::turn(&desk.app.pool).await.unwrap();
    sqlx::query("UPDATE deploy_targets SET due_at = ?")
        .bind(gesso_db::now_ms() + 300)
        .execute(&mut *turn)
        .await
        .unwrap();
    drop(turn);
    was_tried(&desk).await;
    worker.abort();
}

#[tokio::test]
async fn who_may_go_back_and_when() {
    let desk = Desk::new().await;
    let carl = desk.app.person("carl", "contributor").await;
    let path = format!("/pages/{}/put-back", desk.page);
    carl.post(&path, json!({})).await.expect(403);
    let none = desk.owner.post(&path, json!({})).await.expect(409).json();
    assert_eq!(none["error"], "no_earlier");

    // Whoever edits may take the draft back to what is live.
    desk.say("Coffee €14").await;
    let live = format!("/pages/{}/back-to-live", desk.page);
    let body = json!({ "base": 1, "client": "other-tab" });
    let clash = carl.post(&live, body).await.expect(409).json();
    assert!(clash["by"]["name"].is_string(), "{clash}");
    let done = carl.post(&live, json!({})).await.expect(200).json();
    assert_eq!(done["draft"]["standing"]["pending"], "none");
    assert_eq!(
        done["draft"]["root"]["children"][0]["props"]["text"],
        "Coffee €12"
    );
    let undo = done["changeId"].as_str().unwrap();
    let undo = format!("/sites/s/pages/{}/changes/{undo}/undo", desk.page);
    let undone = carl.post(&undo, json!({})).await.expect(200).json();
    assert_eq!(undone["standing"]["pending"], "changes");
    let draft = desk.app.page("draft").await;
    let live = format!("/pages/{draft}/back-to-live");
    let none = carl.post(&live, json!({})).await.expect(409).json();
    assert_eq!(none["error"], "not_public");
}

#[tokio::test]
async fn an_address_that_is_taken_is_named() {
    let desk = Desk::new().await;
    desk.say("Coffee €14").await;
    sqlx::query("UPDATE pages SET slug = 'menu' WHERE id = ?")
        .bind(&desk.page)
        .execute(&desk.app.pool)
        .await
        .unwrap();
    desk.publish().await;
    let other = desk.app.page("prices").await;
    sqlx::query("DELETE FROM redirects")
        .execute(&desk.app.pool)
        .await
        .unwrap();
    let path = format!("/pages/{other}/publish");
    desk.owner.post(&path, json!({})).await.expect(200);
    let path = format!("/pages/{}/put-back", desk.page);
    let taken = desk.owner.post(&path, json!({})).await.expect(409).json();
    assert_eq!(taken["error"], "address_taken");
    assert_eq!(taken["inTheWay"]["id"], other);
}

#[tokio::test]
async fn the_look_has_a_way_back_and_the_menu_stays() {
    let desk = Desk::new().await;
    let path = format!("/sites/{SITE}/menu");
    let menu = desk.owner.get(&path).await.expect(200).json();
    assert_eq!(menu, json!({ "revision": 0, "links": [] }));
    let links = json!([{ "label": "Prices", "href": "/prices/", "depth": 0 }]);
    let body = json!({ "revision": 0, "links": links });
    let saved = desk.owner.put(&path, body.clone()).await.expect(200).json();
    assert_eq!(saved["revision"], 1);
    desk.owner.put(&path, body).await.expect(409);
    let wrong = json!({ "revision": 1, "links": [{ "label": "", "href": "/" }] });
    let wrong = desk.owner.put(&path, wrong).await.expect(422).json();
    assert_eq!(wrong["field"], "links.0");
    let carl = desk.app.person("carl", "contributor").await;
    let body = json!({ "revision": 1, "links": [] });
    carl.put(&path, body.clone()).await.expect(403);
    assert!(desk.site_says("Prices"));
    desk.owner.put(&path, body).await.expect(200);

    // Menus are no looks: they do not push the looks out of the list.
    let versions = format!("/sites/{SITE}/appearance/versions");
    let list = || async {
        let list = desk.owner.get(&versions).await.expect(200).json();
        list["versions"].as_array().unwrap().clone()
    };
    assert_eq!(list().await, [] as [Value; 0]);
    let look = format!("/sites/{SITE}/appearance");
    for text in ["First line", "Second line"] {
        let mut now = desk.owner.get(&look).await.expect(200).json();
        now["footer"] = json!({ "show": true, "text": text, "menu": false });
        desk.owner.put(&look, now).await.expect(200);
    }
    for _ in 0..25 {
        let now = desk.owner.get(&path).await.expect(200).json();
        let next = if now["links"] == links {
            json!([])
        } else {
            links.clone()
        };
        let body = json!({ "revision": now["revision"], "links": next });
        desk.owner.put(&path, body).await.expect(200);
    }
    let list = list().await;
    assert_eq!(list.len(), 3, "{list:?}");
    assert_eq!(list[1]["author"], "olga");
    let first = format!("{versions}/{}", list[1]["id"].as_str().unwrap());
    let shown = desk.owner.get(&first).await.expect(200).json();
    assert_eq!(shown["footer"]["text"], "First line");
    let restore = format!("{first}/restore");
    let now = desk.owner.get(&path).await.expect(200).json();
    assert_eq!(now["links"], links);
    let seen = now["revision"].as_i64().unwrap();
    let body = json!({ "revision": seen - 1 });
    desk.owner.post(&restore, body).await.expect(409);
    let body = json!({ "revision": seen });
    carl.post(&restore, body.clone()).await.expect(403);
    let back = desk.owner.post(&restore, body).await.expect(200).json();
    assert_eq!(back["footer"]["text"], "First line");
    assert_eq!(back["links"], links, "the menu is what it was");
    assert_eq!(back["revision"], seen + 1);
}

/// A notice that waits for a way back does not leave after the one that says
/// that the page is gone. What went out at once stays in its place.
#[tokio::test]
async fn nobody_hears_that_something_is_public_after_it_is_gone() {
    let desk = Desk::new().await;
    let all = ["page", "item"]
        .map(|kind| ["published", "unpublished", "trashed"].map(|what| format!("{kind}.{what}")));
    sqlx::query("UPDATE webhooks SET events = ?")
        .bind(json!(all.concat()).to_string())
        .execute(&desk.app.pool)
        .await
        .unwrap();
    let posts = json!({ "name": "Posts", "slug": "posts" });
    let posts = desk.owner.post("/sites/s/collections", posts).await;
    let posts = posts.expect(201).json()["id"].as_str().unwrap().to_owned();
    let into = format!("/collections/{posts}/items");
    let item = json!({ "data": { "title": "First" } });
    let item = desk.owner.post(&into, item).await.expect(201).json();
    let item = format!("/items/{}", item["id"].as_str().unwrap());
    let page = format!("/pages/{}", desk.page);
    desk.owner.publish(&item).await.expect(200);
    for off in ["unpublish", "trash"] {
        for (path, kind) in [(&page, "page"), (&item, "item")] {
            if off == "trash" {
                desk.owner.publish(path).await.expect(200);
            }
            if kind == "page" {
                desk.say(&format!("Coffee, {off}")).await;
            } else {
                let words = json!({ "set": { "title": format!("Coffee, {off}") } });
                desk.owner.patch(path, words).await.expect(200);
            }
            sqlx::query("DELETE FROM webhook_deliveries")
                .execute(&desk.app.pool)
                .await
                .unwrap();
            let done = desk.owner.publish(path).await.expect(200).json();
            assert_eq!(done["canPutBack"], true, "{off} {kind}");
            if off == "trash" {
                desk.owner.delete(path).await.expect(204);
            } else {
                let off = format!("{path}/unpublish");
                desk.owner.post(&off, json!({})).await.expect(200);
            }
            let events: Vec<String> =
                sqlx::query_scalar("SELECT event FROM webhook_deliveries ORDER BY rowid")
                    .fetch_all(&desk.app.pool)
                    .await
                    .unwrap();
            assert_eq!(events, [format!("{kind}.{off}ed")]);
        }
    }
}

/// An entry of the menu that leads to a draft waits for it, whatever address
/// that has when it goes online.
#[tokio::test]
async fn the_menu_follows_a_draft_to_its_new_address() {
    let desk = Desk::new().await;
    let draft = desk.app.page("zz").await;
    let path = format!("/sites/{SITE}/menu");
    let link = |label: &str, href: &str| json!({ "label": label, "href": href, "depth": 0 });
    let links = json!([link("Prices", "/prices/"), link("Zed", "/zz")]);
    let body = json!({ "revision": 0, "links": links });
    desk.owner.put(&path, body.clone()).await.expect(200);
    assert!(!desk.site_says("Zed"));
    let page = format!("/pages/{draft}");
    let rename = |slug: &'static str| {
        let (owner, page) = (&desk.owner, &page);
        async move { owner.patch(page, json!({ "slug": slug })).await.expect(200) }
    };
    rename("yy").await;
    let menu = desk.owner.get(&path).await.expect(200).json();
    assert_eq!(menu["links"][1]["href"], "/yy/");
    desk.owner.put(&path, body).await.expect(409);
    desk.app.same_as_a_full_build().await;
    desk.say("Coffee €13").await;
    desk.publish().await;
    assert!(!desk.site_says("Zed"), "its page is a draft");
    desk.owner.publish(&page).await.expect(200);
    assert!(desk.site_says("href=\"/yy/\">Zed"));

    // An entry that leads nowhere waits as soon as there is a draft for it.
    let now = desk.owner.get(&path).await.expect(200).json();
    let links = json!([now["links"][0], now["links"][1], link("Soon", "/soon/")]);
    let body = json!({ "revision": now["revision"], "links": links });
    desk.owner.put(&path, body).await.expect(200);
    assert!(desk.site_says("Soon"));
    let soon = json!({ "title": "Soon", "slug": "soon" });
    desk.owner.post("/pages", soon).await.expect(201);
    assert!(!desk.site_says("Soon"));
    desk.app.same_as_a_full_build().await;

    // Visitors still find it at the address it has now, so that stays.
    rename("xx").await;
    let menu = desk.owner.get(&path).await.expect(200).json();
    assert_eq!(menu["links"][1]["href"], "/yy/");
    desk.app.same_as_a_full_build().await;
    desk.owner.publish(&page).await.expect(200);
    desk.owner.delete(&page).await.expect(204);
    assert!(!desk.site_says("Zed"), "its old address leads nowhere");
    desk.owner
        .delete(&format!("{page}/permanent"))
        .await
        .expect(204);
    let menu = desk.owner.get(&path).await.expect(200).json();
    assert_eq!(menu["links"].as_array().unwrap().len(), 2, "{menu}");
    assert!(!desk.site_says("Zed"));
    desk.app.same_as_a_full_build().await;
}
