//! What head office is told before a change goes out, and before it comes back.

use super::{part, text, Net, SITE};
use crate::testkit::Person;
use gesso_core::content::new_id;
use serde_json::{json, Value};

async fn write_as(person: &Person, net: &Net, page: &str, words: &str) {
    let root = net.head.root(page).await;
    let patch = json!([{ "op": "insert", "parent": root, "index": 0, "node": text(words) }]);
    let path = format!("/sites/s/pages/{page}/changes");
    let body = json!({ "patch": patch, "keep": true });
    person.post(&path, body).await.expect(201);
}

#[tokio::test(flavor = "multi_thread")]
async fn words_of_others_do_not_go_to_all_locations_unasked() {
    let net = Net::new().await;
    let bob = net.head.app.person("bob", "editor").await;
    let shared = net.head.new_part("Opening").await;
    let page = net
        .head
        .new_page("visit", vec![text("Visit us"), part(&shared)])
        .await;
    net.share(&page, "page", "fixed", json!({})).await;
    let web = net.join("Austin", json!({})).await;
    write_as(&bob, &net, &shared, "Not ready yet").await;

    // It comes along, because the page shows it.
    let body = json!({ "things": [page] });
    let look = net.head.post("/changes/check", body.clone()).await;
    let things = look["things"].as_array().unwrap();
    let one = things.iter().find(|one| one["id"] == shared).unwrap();
    assert_eq!((&one["along"], &one["by"]), (&json!(true), &json!(["bob"])));
    let send = "/sites/s/brand/changes";
    let refused = net.head.owner.post(send, body).await.expect(409).json();
    assert_eq!(refused["error"], "look_first");
    assert_eq!(refused["drafts"][0]["id"], json!(shared));
    assert!(refused["message"].as_str().unwrap().contains("bob"));

    let seen: serde_json::Map<String, Value> = things
        .iter()
        .map(|one| (one["id"].as_str().unwrap().to_owned(), one["seen"].clone()))
        .collect();
    let body = json!({ "things": [page], "seen": seen });
    write_as(&bob, &net, &shared, "And another one").await;
    let moved = net.head.owner.post(send, body).await.expect(409).json();
    assert_eq!(moved["error"], "moved", "{moved}");
    let look = net
        .head
        .post("/changes/check", json!({ "things": [page] }))
        .await;
    let things = look["things"].as_array().unwrap().iter();
    let seen: serde_json::Map<String, Value> = things
        .map(|one| (one["id"].as_str().unwrap().to_owned(), one["seen"].clone()))
        .collect();
    let body = json!({ "things": [page], "seen": seen });
    net.head.owner.post(send, body).await.expect(200);
    net.settled().await;
    assert!(web.page("visit").unwrap().contains("And another one"));

    // What went out is no news the next time, also when nobody published it here.
    let root = net.head.root(&page).await;
    let mine = json!([{ "op": "insert", "parent": root, "index": 0, "node": text("Mine") }]);
    net.head.edit(&page, mine).await;
    net.head
        .owner
        .post(send, json!({ "things": [page] }))
        .await
        .expect(200);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_draft_that_needs_a_review_waits_for_it() {
    let net = Net::new().await;
    let page = net.head.new_page("visit", vec![text("Visit us")]).await;
    net.share(&page, "page", "fixed", json!({})).await;
    net.join("Austin", json!({})).await;
    let mut conn = net.head.app.pool.acquire().await.unwrap();
    let by = &net.head.owner.id;
    let set = gesso_db::approvals::set_required(&mut conn, SITE, true, by);
    set.await.unwrap();
    drop(conn);
    let body = json!({ "things": [page] });
    let look = net.head.post("/changes/check", body.clone()).await;
    assert_eq!(look["things"][0]["review"], true);
    let refused = net.head.owner.post("/sites/s/brand/changes", body).await;
    assert!(refused.status.is_client_error(), "{}", refused.text);
    assert_eq!(net.head.get("/changes").await["changes"], json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn made_up_facts_links_and_clocks_are_named_before() {
    let net = Net::new().await;
    let link = json!({ "id": new_id(), "kind": "link",
        "props": { "text": "Call {phone}", "href": "tel:+15550100" }, "children": [] });
    let good = json!({ "id": new_id(), "kind": "link",
        "props": { "text": "Call {phone}", "href": "tel:{phone}" }, "children": [] });
    let mail = text("Write to hello@example.com");
    let page = net.head.new_page("visit", vec![link, good, mail]).await;
    net.share(&page, "page", "fixed", json!({})).await;
    let zoned = json!({ "locations": [
        { "name": "Reno", "zone": "America/Los_Angeles" }, { "name": "Austin", "zone": "America/Chicago" },
        { "name": "Waco", "zone": "America/Chicago" }, { "name": "Nowhere" }] });
    net.head.put("/locations", zoned).await;
    let bad = json!({ "locations": [{ "name": "Mars", "zone": "Mars/Base" }] });
    let bad = net.head.owner.put("/sites/s/brand/locations", bad).await;
    assert_eq!(bad.expect(422).json()["field"], "zone");

    let body = json!({ "things": [page], "starts": "2031-01-10T09:00" });
    let look = net.head.post("/changes/check", body).await;
    assert_eq!(
        look["samples"],
        json!([{ "id": page, "title": "visit", "text": "hello@example.com" }])
    );
    assert_eq!(
        look["links"],
        json!([{ "id": page, "title": "visit", "text": "Call {phone}", "href": "tel:+15550100" }])
    );
    let clocks = look["clocks"].as_array().unwrap();
    let of = |zone: &str| clocks.iter().find(|one| one["zone"] == zone).unwrap();
    assert_eq!(of("America/Chicago")["count"], 2);
    let nine = of("UTC")["at"].as_i64().unwrap();
    assert_eq!(of("UTC")["names"], json!(["Nowhere"]));
    let hours = |zone: &str| (of(zone)["at"].as_i64().unwrap() - nine) / 3_600_000;
    assert_eq!(
        (hours("America/Chicago"), hours("America/Los_Angeles")),
        (6, 8)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_website_that_joins_is_called_and_placed_as_head_office_says() {
    let net = Net::new().await;
    let page = net.head.new_page("visit", vec![text("Visit us")]).await;
    // With a header, where the name stands.
    let path = "/sites/s/appearance";
    let mut look = net.head.owner.get(path).await.expect(200).json();
    look["links"] = json!([{ "label": "Visit", "href": "/visit" }]);
    net.head.owner.put(path, look).await.expect(200);
    sqlx::query(
        "UPDATE sites SET settings_json = json_set(settings_json, '$.time_zone', 'America/Denver')",
    )
    .execute(&net.head.app.pool)
    .await
    .unwrap();
    let web = net
        .join("Austin", json!({ "zone": "America/Chicago" }))
        .await;
    let reno = net.join("Reno", json!({})).await;
    let clock = async |web: &super::Web| {
        let mut conn = web.app.pool.acquire().await.unwrap();
        let zone = gesso_db::sites::zone_in(&mut conn, SITE).await.unwrap();
        zone.name().to_owned()
    };
    assert_eq!(clock(&web).await, "America/Chicago");
    assert_eq!(clock(&reno).await, "America/Denver");
    net.settled().await;
    let all = net.head.get("/locations").await;
    assert_eq!(all["locations"][0]["zone"], "America/Chicago");
    let path = format!("/sites/s/brand/preview/{}/page/{page}", web.id);
    let html = net.head.owner.get(&path).await.expect(200).text;
    let sites = gesso_db::sites::list(&net.head.app.pool).await.unwrap();
    let name = &sites[0].name;
    assert!(
        html.contains(">Austin<") && !html.contains(&format!(">{name}<")),
        "{html}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn taking_back_says_what_disappears_and_can_be_undone() {
    let net = Net::new().await;
    let page = net.head.new_page("visit", vec![text("One")]).await;
    let other = net.head.new_page("other", vec![text("Other")]).await;
    for page in [&page, &other] {
        net.share(page, "page", "fixed", json!({})).await;
    }
    let web = net.join("Austin", json!({})).await;
    let first = net.send(&[&page]).await;
    let block = json!([{ "op": "insert", "parent": net.head.root(&page).await, "index": 0,
        "node": text("Two") }]);
    net.head.edit(&page, block).await;
    let second = net.send(&[&page, &other]).await;
    net.settled().await;

    let back = |id: &str| format!("/changes/{id}/back");
    assert_eq!(net.head.get(&back(&first)).await["goes"], json!([]));
    let goes = net.head.get(&back(&second)).await["goes"].clone();
    assert_eq!(
        goes,
        json!([{ "id": other, "kind": "page", "title": "other", "count": 1 }])
    );
    let path = format!("/sites/s/brand{}", back(&second));
    let asked = net
        .head
        .owner
        .post(&path, json!({}))
        .await
        .expect(409)
        .json();
    assert_eq!(asked["error"], "look_first");
    assert!(web.page("other").is_some());
    net.take_back(&second).await;
    net.settled().await;
    let gone = |html: Option<String>| html.is_none_or(|html| html.contains("refresh"));
    assert!(gone(web.page("other")));
    assert!(!web.page("visit").unwrap().contains("Two"));

    net.head
        .post(&format!("/changes/{second}/again"), json!({}))
        .await;
    net.settled().await;
    assert!(web.page("other").unwrap().contains("Other"));
    assert!(web.page("visit").unwrap().contains("Two"));
    let changes = net.head.get("/changes").await;
    assert_eq!(
        (
            &changes["changes"][0]["takenBackAt"],
            &changes["changes"][0]["live"]
        ),
        (&Value::Null, &json!(1))
    );
    let twice = format!("/sites/s/brand/changes/{second}/again");
    net.head.owner.post(&twice, json!({})).await.expect(404);
}

#[tokio::test(flavor = "multi_thread")]
async fn what_is_planned_for_the_network_is_in_the_calendar() {
    let net = Net::new().await;
    let page = net.head.new_page("visit", vec![text("One")]).await;
    net.share(&page, "page", "fixed", json!({})).await;
    net.join("Austin", json!({})).await;
    let (now, day) = (gesso_db::now_ms(), 86_400_000);
    let zone = gesso_core::zone::Zone::default();
    let starts = zone.local_ms(now + 2 * day)[..16].to_owned();
    let body = json!({ "things": [page], "title": "In two days", "starts": starts });
    net.head.post("/changes", body).await;
    let end = now + 7 * day;
    let path = format!("/dashboard/calendar?site={SITE}&start={now}&end={end}");
    let found = net.head.owner.get(&path).await.expect(200).json();
    assert_eq!(found["many"][0]["title"], "In two days");
    assert_eq!(found["many"][0]["network"], true);
}
