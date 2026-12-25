//! Shared parts with states, reviews, plans and the ways back: a part is a page
//! to all of them, and the pages that show it are not touched.

use super::{parts, Desk};
use crate::testkit::SITE;
use gesso_core::content::new_id;
use serde_json::{json, Value};

const DESIGN: &str = "/sites/01HSTVD10AAAAAAAAAAAAAAAAA/design";

async fn standing(desk: &Desk, id: &str) -> Value {
    let checks = format!("/pages/{id}/checks");
    desk.owner.get(&checks).await.expect(200).json()["standing"].clone()
}

async fn say(desk: &Desk, part: &str, title: &str, words: &str) {
    let op = json!({ "op": "set_content", "id": title, "content": words });
    desk.edit(part, op).await.expect(201);
}

/// A part on the front page and on “about”, both public.
async fn shown() -> (Desk, [String; 3], String, String) {
    let desk = Desk::new().await;
    let ids = desk.call().await;
    let (home, about) = (desk.home().await, desk.app.page("about").await);
    for page in [&home, &about] {
        desk.place(page, &ids[0], json!({})).await.expect(201);
    }
    desk.publish(&home, &[&ids[0]]).await;
    desk.publish(&about, &[]).await;
    (desk, ids, home, about)
}

#[tokio::test]
async fn a_part_goes_back_online_as_it_was_on_every_page() {
    let (desk, [part, title, _], home, _) = shown().await;
    say(&desk, &part, &title, "Ring us").await;
    let state = standing(&desk, &part).await;
    assert_eq!(
        [&state["public"], &state["pending"]],
        [&json!(true), &json!("changes")]
    );
    let live = json!({ "public": true, "pending": "none", "goesLiveAt": null, "review": null });
    assert_eq!(
        standing(&desk, &home).await,
        live,
        "the page itself did not change"
    );
    let list = desk.owner.get(&parts()).await.expect(200).json();
    assert_eq!(list["parts"][0]["standing"], state);

    let checks = desk
        .owner
        .get(&format!("/pages/{part}/checks"))
        .await
        .expect(200)
        .json();
    assert_eq!(
        checks["shownOn"],
        json!({ "pages": 2, "everywhere": false })
    );
    assert_eq!(
        [&checks["path"], &checks["menu"]],
        [&Value::Null, &Value::Null]
    );

    let path = format!("/pages/{part}/publish");
    let done = desk.owner.post(&path, json!({})).await.expect(200).json();
    assert_eq!(
        [&done["canPutBack"], &done["path"]],
        [&json!(true), &Value::Null]
    );
    desk.app.rebuilt(0).await;
    assert!(desk.live("").contains("Ring us") && desk.live("about").contains("Ring us"));
    assert_eq!(standing(&desk, &home).await, live);

    let back = json!({ "version": done["version"] });
    let path = format!("/pages/{part}/put-back");
    let back = desk.owner.post(&path, back).await.expect(200).json();
    assert_eq!(back["standing"]["pending"], "changes", "{back}");
    desk.app.rebuilt(0).await;
    assert!(desk.live("").contains("Call us") && desk.live("about").contains("Call us"));
    desk.app.same_as_a_full_build().await;

    // The draft still says the new words, until somebody drops them.
    let path = format!("/pages/{part}/back-to-live");
    desk.owner.post(&path, json!({})).await.expect(200);
    assert_eq!(standing(&desk, &part).await, live);
    let list = format!("{}?blocks={part}", parts());
    let list = desk.owner.get(&list).await.expect(200);
    assert!(list.text.contains("Call us") && !list.text.contains("Ring us"));
}

#[tokio::test]
async fn an_old_version_does_not_go_online_with_a_gap() {
    let (desk, [part, title, _], home, about) = shown().await;
    // Neither page shows the part any more, in what is live and in the draft.
    let mut last = Value::Null;
    for page in [&home, &about] {
        let open = desk
            .owner
            .get(&format!("/pages/{page}"))
            .await
            .expect(200)
            .json();
        let id = open["root"]["children"][0]["id"].clone();
        desk.edit(page, json!({ "op": "remove", "id": id }))
            .await
            .expect(201);
        let path = format!("/pages/{page}/publish");
        last = desk.owner.post(&path, json!({})).await.expect(200).json();
    }
    let back = format!("/pages/{about}/put-back");
    let body = json!({ "version": last["version"] });
    desk.owner
        .delete(&format!("/pages/{part}"))
        .await
        .expect(204);
    let refused = desk
        .owner
        .post(&back, body.clone())
        .await
        .expect(422)
        .json();
    let message = refused["message"].as_str().unwrap();
    assert!(message.contains("“Call” is in the trash"), "{refused}");
    // The same for a version that goes into the draft.
    let versions = format!("/sites/{SITE}/pages/{about}/versions");
    let list = desk.owner.get(&versions).await.expect(200).json();
    let mut old = list["versions"].as_array().unwrap().iter();
    let old = old.rfind(|one| one["kind"] == "published").unwrap()["id"].clone();
    let restore = format!("{versions}/{}/restore", old.as_str().unwrap());
    let refused = desk
        .owner
        .post(&restore, json!({}))
        .await
        .expect(422)
        .json();
    assert!(
        refused["message"]
            .as_str()
            .unwrap()
            .contains("in the trash"),
        "{refused}"
    );

    desk.owner
        .post(&format!("/pages/{part}/restore"), json!({}))
        .await
        .expect(200);
    let refused = desk
        .owner
        .post(&back, body.clone())
        .await
        .expect(422)
        .json();
    let message = refused["message"].as_str().unwrap();
    assert!(message.contains("“Call”, which is not online"), "{refused}");
    assert!(!desk.live("about").contains("Call us"));

    say(&desk, &part, &title, "Call us again").await;
    desk.publish(&part, &[]).await;
    desk.owner.post(&back, body).await.expect(200);
    desk.app.rebuilt(0).await;
    assert!(desk.live("about").contains("Call us again"));
    desk.app.same_as_a_full_build().await;
}

#[tokio::test]
async fn an_earlier_look_keeps_what_the_pages_need() {
    let (desk, [part, title, _], home, _) = shown().await;
    let look = format!("/sites/{SITE}/appearance");
    let place = |parts: Value| json!({ "header": parts, "footer": [] });
    let mut doc = desk.owner.get(&look).await.expect(200).json();
    let other = desk.call().await[0].clone();
    desk.publish(&other, &[]).await;
    doc["around"] = place(json!([part, other]));
    let doc = desk.owner.put(&look, doc).await.expect(200).json();
    let first = desk
        .owner
        .get(&format!("{look}/versions"))
        .await
        .expect(200)
        .json();
    let first = first["versions"][0]["id"].as_str().unwrap().to_owned();

    // Two names come later. A page gets one of them.
    let own = json!({ "space": [{ "id": "wide", "name": "Wide", "value": "96px" },
                                { "id": "far", "name": "Far", "value": "128px" }] });
    let body = json!({ "revision": doc["revision"], "own": own });
    desk.owner.put(DESIGN, body).await.expect(200);
    let op = json!({ "op": "set_style", "id": title, "prop": "margin", "value": "var(--site-space-wide)" });
    desk.edit(&part, op).await.expect(201);
    let mut doc = desk.owner.get(&look).await.expect(200).json();
    doc["around"] = place(json!([part]));
    let doc = desk.owner.put(&look, doc).await.expect(200).json();
    desk.owner
        .delete(&format!("/pages/{other}"))
        .await
        .expect(204);

    let restore = format!("{look}/versions/{first}/restore");
    let body = json!({ "revision": doc["revision"] });
    let back = desk.owner.post(&restore, body).await.expect(200).json();
    assert_eq!(
        back["around"],
        place(json!([part])),
        "a part that is gone stays away"
    );
    assert_eq!(
        back["design"],
        json!({ "space": [own["space"][0]] }),
        "{back}"
    );
    // And the later one can come back too, with both names.
    let all = desk
        .owner
        .get(&format!("{look}/versions"))
        .await
        .expect(200)
        .json();
    let second = all["versions"][1]["id"].as_str().unwrap();
    let body = json!({ "revision": back["revision"] });
    let restore = format!("{look}/versions/{second}/restore");
    let back = desk.owner.post(&restore, body).await.expect(200).json();
    assert_eq!(back["design"], own);
    desk.publish(&part, &[]).await;
    assert!(desk.live("").contains("--site-space-wide:96px"));
    assert_eq!(standing(&desk, &home).await["pending"], "none");
}

#[tokio::test]
async fn a_part_is_reviewed_planned_and_named_like_what_it_is() {
    let (desk, [part, title, _], home, _) = shown().await;
    let carl = desk.app.person("carl", "contributor").await;
    let made = json!({ "name": "Mine" });
    carl.post(&parts(), made.clone()).await.expect(403);
    let edda = desk.app.person("edda", "editor").await;
    edda.post(&parts(), made.clone()).await.expect(201);
    sqlx::query("UPDATE users SET may_design = 0 WHERE name = 'edda'")
        .execute(&desk.app.pool)
        .await
        .unwrap();
    edda.post(&parts(), made).await.expect(403);

    let words = json!({ "op": "set_content", "id": title, "content": "Ring us" });
    let path = format!("/sites/{SITE}/pages/{part}/changes");
    let body = json!({ "keep": true, "patch": [words] });
    carl.post(&path, body).await.expect(201);
    let approval = format!("/pages/{part}/approval");
    let now = carl.get(&approval).await.expect(200).json();
    let ask = json!({ "action": "submit", "revision": now["revision"], "note": "New number" });
    carl.post(&approval, ask).await.expect(200);
    // The part waits, and the pages that show it do not.
    assert_eq!(standing(&desk, &part).await["review"], "in_review");
    assert_eq!(standing(&desk, &home).await["review"], Value::Null);
    // From the first of January 2099 on.
    let start = 4_070_908_800_000;
    let end = start + 9 * 86_400_000;
    let calendar = format!("/dashboard/calendar?site={SITE}&start={start}&end={end}");
    let waiting = desk.owner.get(&calendar).await.expect(200).json();
    assert_eq!(waiting["approvals"][0]["kind"], "part", "{waiting}");
    let approve = json!({ "action": "approve", "revision": ask_revision(&desk, &approval).await });
    desk.owner.post(&approval, approve).await.expect(200);

    let at = "2099-01-02T12:30:00Z";
    let seen = desk.owner.seen(&format!("/pages/{part}")).await;
    let plan = json!({
        "publish_at": at, "revision": ask_revision(&desk, &approval).await, "seen": seen,
    });
    desk.owner
        .post(&format!("/pages/{part}/schedule"), plan)
        .await
        .expect(200);
    let planned = desk.owner.get(&calendar).await.expect(200).json();
    assert_eq!(planned["schedules"][0]["kind"], "part", "{planned}");
    assert_eq!(standing(&desk, &part).await["pending"], "planned");
    crate::publish::schedule::fire_due(&desk.app.state, end)
        .await
        .unwrap();
    desk.app.rebuilt(0).await;
    assert!(desk.live("").contains("Ring us") && desk.live("about").contains("Ring us"));

    let feed = desk
        .owner
        .get("/dashboard/activity")
        .await
        .expect(200)
        .json();
    let of_part = |e: &&Value| e["page"] == json!(part);
    let kinds = (feed["events"].as_array().unwrap().iter()).filter(of_part);
    assert!(
        kinds.clone().count() > 3 && kinds.clone().all(|e| e["kind"] == "part"),
        "{feed}"
    );
}

async fn ask_revision(desk: &Desk, approval: &str) -> Value {
    desk.owner.get(approval).await.expect(200).json()["revision"].clone()
}

/// A plan that a circle stops says which parts are in each other's way, as
/// somebody who publishes by hand is told.
#[tokio::test]
async fn a_plan_that_a_circle_stops_says_why() {
    let desk = Desk::new().await;
    let mut ids = Vec::new();
    for name in ["Offer", "Banner"] {
        let made = desk.owner.post(&parts(), json!({ "name": name })).await;
        ids.push(made.expect(201).json()["id"].as_str().unwrap().to_owned());
        let path = format!("/pages/{}/publish", ids.last().unwrap());
        desk.owner.post(&path, json!({})).await.expect(200);
    }
    let [offer, banner] = [&ids[0], &ids[1]];
    desk.place(offer, banner, json!({})).await.expect(201);
    let approval = desk.owner.get(&format!("/pages/{offer}/approval")).await;
    let end = gesso_db::now_ms() + 3_600_000;
    let plan = json!({
        "publish_at": gesso_db::schedules::moment(end),
        "revision": approval.expect(200).json()["revision"],
    });
    let path = format!("/pages/{offer}/schedule");
    desk.owner.post(&path, plan).await.expect(200);
    // The draft goes another way, and then the circle can be made.
    let page = desk.owner.get(&format!("/pages/{offer}")).await.json();
    let at = page["root"]["children"][0]["id"].clone();
    let gone = desk.edit(offer, json!({ "op": "remove", "id": at }));
    gone.await.expect(201);
    desk.place(banner, offer, json!({})).await.expect(201);
    let publish = format!("/pages/{banner}/publish");
    desk.owner.post(&publish, json!({})).await.expect(200);

    crate::publish::schedule::fire_due(&desk.app.state, end)
        .await
        .unwrap();
    let plan = desk.owner.get(&path).await.expect(200).json();
    assert_eq!(plan["status"], "failed");
    let why = "“Banner” shows “Offer” already, so it cannot stand in it.";
    assert_eq!(plan["reason"], why);
    let told: String = sqlx::query_scalar(
        "SELECT detail FROM editorial_notifications ORDER BY rowid DESC LIMIT 1",
    )
    .fetch_one(&desk.app.pool)
    .await
    .unwrap();
    assert!(
        told.ends_with(&format!("this was in the way: {why}")),
        "{told}"
    );
}

/// Visitors would miss the end of such a page. Nobody finds that out by looking.
#[tokio::test]
async fn a_page_that_grows_too_large_is_not_published() {
    let desk = Desk::new().await;
    let lines = |n: usize| -> Vec<Value> {
        let one = |i| json!({ "id": format!("w{i}"), "kind": "text", "props": { "text": "x" }, "children": [] });
        (0..n).map(one).collect()
    };
    let node = |n| json!({ "id": "s", "kind": "section", "children": lines(n) });
    let body = json!({ "name": "Row", "node": node(9) });
    let made = desk.owner.post(&parts(), body).await.expect(201).json();
    let row = made["id"].as_str().unwrap().to_owned();
    let path = format!("/pages/{row}/publish");
    desk.owner.post(&path, json!({})).await.expect(200);
    let page = desk.app.page("many").await;
    let copies = |n: usize| -> Value {
        let one =
            |_| json!({ "id": new_id(), "kind": "part", "props": { "part": row }, "children": [] });
        json!({ "op": "insert", "parent": page, "index": 0, "node": {
            "id": new_id(), "kind": "container", "children": (0..n).map(one).collect::<Vec<_>>() } })
    };
    // 409 rows of 10 blocks, the box around them and the page: not one too many.
    desk.edit(&page, copies(409)).await.expect(201);
    desk.publish(&page, &[]).await;
    assert_eq!(desk.live("many").matches(">x<").count(), 409 * 9);

    desk.edit(&page, copies(1)).await.expect(201);
    let path = format!("/pages/{page}/publish");
    let why = desk.owner.post(&path, json!({})).await.expect(422);
    let sentence = "“many” is larger than a page can be, with everything that its shared parts put on it. Most of it comes from “Row” (410×).";
    assert!(why.text.contains(sentence), "{}", why.text);
    let checks = desk.owner.get(&format!("/pages/{page}/checks")).await;
    let checks = checks.expect(200).json();
    assert_eq!(checks["findings"][0]["level"], "stop", "{checks}");
    assert!(checks["findings"][0]["message"]
        .as_str()
        .unwrap()
        .starts_with(sentence));

    // The same when the part grows below a page that is online.
    let more = json!({ "op": "insert", "parent": made["root"]["children"][0]["id"], "index": 0,
        "node": { "id": new_id(), "kind": "text", "props": { "text": "y" }, "children": [] } });
    desk.edit(&row, more).await.expect(201);
    let path = format!("/pages/{row}/publish");
    let why = desk.owner.post(&path, json!({})).await.expect(422);
    assert!(why.text.contains("“many” is larger"), "{}", why.text);
    assert_eq!(desk.live("many").matches(">x<").count(), 409 * 9);
}
