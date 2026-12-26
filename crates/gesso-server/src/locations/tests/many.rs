//! What a change for many says before it is made, and what it leaves alone.

use super::{at, Chain};
use crate::testkit::{Reply, SITE};
use gesso_core::content::new_id;
use serde_json::{json, Value};

impl Chain {
    async fn look(&self, act: &Value, at_where: &Value) -> Value {
        let body = json!({ "title": "A change", "act": act, "where": at_where });
        let found = self.head.post(&at("/changes/check"), body).await;
        found.expect(200).json()
    }

    async fn try_change(&self, act: &Value) -> Reply {
        let body = json!({ "title": "A change", "act": act, "where": { "how": "all" } });
        self.head.post(&at("/changes"), body).await
    }

    async fn changes(&self) -> Vec<Value> {
        let list = self.head.get(&at("/changes")).await.expect(200).json();
        list["changes"].as_array().unwrap().clone()
    }

    async fn findings(&self, path: &str) -> Vec<Value> {
        let checks = self.head.get(&format!("{path}/checks")).await;
        let checks = checks.expect(200).json();
        checks["findings"].as_array().unwrap().clone()
    }

    pub(super) async fn finding(&self, path: &str, code: &str) -> Option<Value> {
        let all = self.findings(path).await;
        all.into_iter().find(|finding| finding["code"] == code)
    }
}

fn phone(value: &str, mode: &str) -> Value {
    json!({ "does": "field", "field": "phone", "value": value, "mode": mode })
}

fn everywhere() -> Value {
    json!({ "how": "all" })
}

#[tokio::test]
async fn the_number_is_that_of_the_locations_that_get_something_else() {
    let chain = Chain::new(12, 1).await;
    // Everybody has a phone number, so nobody gets one.
    let keep = chain
        .look(&phone("+1 555 7777", "keep"), &everywhere())
        .await;
    let count =
        |look: &Value| ["reach", "of", "own_count"].map(|key| look[key].as_u64().unwrap_or(99));
    assert_eq!(count(&keep), [12, 0, 12], "{keep}");
    assert_eq!(keep["show"], json!([]));
    let kept = chain.change(phone("+1 555 7777", "keep"), everywhere(), json!({}));
    let kept = kept.await;
    assert_eq!((&kept["live"], &kept["of"]), (&json!(0), &json!(0)));
    // One has this number already.
    let same = chain
        .look(&phone("+1 555 0004", "replace"), &everywhere())
        .await;
    assert_eq!(count(&same), [12, 11, 12]);
    // The fax number is new for all of them.
    let email =
        json!({ "does": "field", "field": "email", "value": "hello@shops.test", "mode": "keep" });
    assert_eq!(count(&chain.look(&email, &everywhere()).await), [12, 12, 0]);
    chain.change(email.clone(), everywhere(), json!({})).await;
    assert_eq!(count(&chain.look(&email, &everywhere()).await), [12, 0, 0]);
}

#[tokio::test]
async fn a_name_that_no_location_has_does_not_go_to_all_of_them() {
    let chain = Chain::new(3, 1).await;
    let section = |text: &str| {
        json!({ "does": "section", "section": { "at": chain.place, "kind": "text",
            "title": "Call us", "text": text } })
    };
    let wrong = section("Call {phon}, or {Phone}.");
    let look = chain.look(&wrong, &everywhere()).await;
    let near = json!([{ "name": "Phone", "near": "phone" }, { "name": "phon", "near": "phone" }]);
    assert_eq!(look["unknown"], near);
    let refused = chain.try_change(&wrong).await.expect(409).json();
    assert_eq!(refused["error"], "unknown_values");
    assert!(chain.changes().await.is_empty());
    // Who means it like that says so.
    let mut meant = json!({ "title": "A change", "act": wrong, "where": { "how": "all" } });
    meant["as_it_is"] = json!(true);
    chain.head.post(&at("/changes"), meant).await.expect(201);
    // What is missing somewhere is named with the places.
    let shop = chain.item("shop-1").await;
    chain
        .write(&chain.head, &shop, json!({ "phone": null }))
        .await
        .expect(200);
    let fine = section("Call {phone} or {name}.");
    let look = chain.look(&fine, &everywhere()).await;
    assert_eq!(look["unknown"], json!([]));
    assert_eq!(
        look["lacks"],
        json!([{ "name": "phone", "count": 1, "names": ["Shop 1"] }])
    );
}

#[tokio::test]
async fn a_price_for_all_locations_is_the_price_on_every_page() {
    let chain = Chain::new(3, 2).await;
    chain.front().await;
    let service = chain.item("service-1").await;
    let act = |price: &str, mode: &str| json!({ "does": "price", "entry": service, "price": price, "mode": mode });
    let own =
        json!({ "locations": [chain.item("shop-2").await], "entries": [service], "price": "$55" });
    chain.head.put(&at("/services"), own).await.expect(200);
    chain.settled().await;
    let shows = |path: &str, price: &str| chain.live(path).contains(price);
    assert!(shows("services/service-1", "$10") && !shows("services/service-1", "$7"));

    let look = chain.look(&act("$7", "keep"), &everywhere()).await;
    assert_eq!(
        look["page"],
        json!({ "path": "/services/service-1/", "price": "$10", "changes": true })
    );
    let change = chain
        .change(act("$7", "keep"), everywhere(), json!({}))
        .await;
    assert!(shows("services/service-1", "$7") && !shows("services/service-1", "$10"));
    assert!(shows("locations/shop-0", "$7") && !shows("locations/shop-0", "$10"));
    assert!(shows("locations/shop-2", "$55"));
    chain.app.same_as_a_full_build().await;
    let back = at(&format!("/changes/{}", change["id"].as_str().unwrap()));
    chain.head.delete(&back).await.expect(200);
    chain.settled().await;
    assert!(shows("services/service-1", "$10") && shows("locations/shop-0", "$10"));

    // For some of them, the page for everybody stays and is named before.
    let but_one = json!({ "how": "except", "places": [chain.item("shop-0").await] });
    let look = chain.look(&act("$7", "keep"), &but_one).await;
    assert_eq!(look["page"]["changes"], false);
    chain.change(act("$7", "keep"), but_one, json!({})).await;
    assert!(shows("services/service-1", "$10") && shows("locations/shop-1", "$7"));

    // Whoever changes the service itself is told where it does not count.
    let path = format!("/items/{service}");
    assert!(chain.finding(&path, "local_price").await.is_none());
    chain
        .write(&chain.head, &service, json!({ "price": "$12" }))
        .await
        .expect(200);
    let found = chain.finding(&path, "local_price").await.unwrap();
    assert_eq!(found["message"], "Locations that keep the price $7 of the change “A change”: 2 (Shop 1, Shop 2). Take that change back to use this price there.");
    assert_eq!(found["changes"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn a_change_whose_place_is_taken_away_is_named_and_does_not_say_that_it_is_online() {
    let chain = Chain::new(3, 1).await;
    let act = json!({ "does": "section", "section": { "at": chain.place, "kind": "notice",
        "title": "Closed on Friday" } });
    chain.change(act, everywhere(), json!({})).await;
    assert_eq!(chain.changes().await[0]["state"], "online");
    let mut tree = chain.drawn().await;
    tree.retain(|node| node["id"] != json!(chain.place));
    chain.draw(&json!(tree)).await;
    let layout = format!("/pages/{}", chain.layout);
    let found = chain.finding(&layout, "local_changes").await.unwrap();
    assert_eq!(found["message"], "Changes for many that stand in a place that this version no longer has: 1 (A change). They are kept, but visitors do not see them.");
    assert_eq!(found["changes"][0]["title"], "A change");
    chain.publish_layout().await;
    let change = &chain.changes().await[0];
    assert_eq!(
        (&change["state"], &change["live"]),
        (&json!("hidden"), &json!(0))
    );
}

#[tokio::test]
async fn a_new_layout_ends_its_trial_and_nobody_stays_behind() {
    let chain = Chain::new(4, 1).await;
    let extra = new_id();
    let text = async |words: &str| {
        let mut tree = chain.drawn().await;
        tree.retain(|node| node["id"] != extra);
        tree.push(json!({ "id": extra, "kind": "text", "props": { "text": words } }));
        chain.draw(&json!(tree)).await;
    };
    text("The first try.").await;
    let few = json!({ "few": [chain.item("shop-1").await] });
    chain.head.put(&at("/trial"), few).await.expect(200);
    chain.settled().await;
    assert!(chain.live("locations/shop-1").contains("The first try."));
    text("The final words.").await;
    let layout = format!("/pages/{}", chain.layout);
    let found = chain.finding(&layout, "local_trial").await.unwrap();
    assert_eq!(found["message"], "Locations that try an earlier draft of this layout: 1 (Shop 1). Their trial ends, and they get this version like all the others.");
    chain.publish_layout().await;
    for shop in ["locations/shop-0", "locations/shop-1"] {
        assert!(chain.live(shop).contains("The final words."), "{shop}");
        assert!(!chain.live(shop).contains("The first try."), "{shop}");
    }
    let found = chain.head.get(&at("")).await.expect(200).json();
    assert_eq!(found["trial"], Value::Null);
}

#[tokio::test]
async fn a_trial_does_not_put_words_of_others_online_unasked() {
    let chain = Chain::new(3, 1).await;
    let bob = chain.app.person("bob", "editor").await;
    let layout = format!("/pages/{}", chain.layout);
    let page = bob.get(&layout).await.expect(200).json();
    let write = json!({ "title": "The layout of Bob", "base": page["revision"] });
    bob.patch(&layout, write).await.expect(200);
    let shop = chain.item("shop-1").await;
    let few = json!({ "few": [shop] });
    let asked = chain.head.put(&at("/trial"), few).await.expect(409).json();
    assert_eq!(asked["error"], "look_first", "{asked}");
    assert_eq!(asked["by"], json!(["bob"]));
    let checks = format!("{layout}/checks");
    let seen = chain.head.get(&checks).await.expect(200).json()["seen"].clone();
    let few = json!({ "few": [shop], "seen": seen });
    chain.head.put(&at("/trial"), few).await.expect(200);
}

#[tokio::test]
async fn what_begins_and_ends_for_many_is_in_the_calendar() {
    let chain = Chain::new(2, 1).await;
    let day = 24 * 3_600_000;
    let now = gesso_db::now_ms();
    let zone = gesso_core::zone::Zone::default();
    let time = |ms: i64| zone.local_ms(now + ms)[..16].to_owned();
    let more = json!({ "from": time(2 * day), "until": time(3 * day) });
    let act = phone("+1 555 7777", "replace");
    let change = chain.change(act, everywhere(), more).await;
    let end = now + 7 * day;
    let path = format!("/dashboard/calendar?site={SITE}&start={now}&end={end}");
    let found = chain.head.get(&path).await.expect(200).json();
    let many = found["many"].as_array().unwrap();
    let is: Vec<_> = many.iter().map(|one| one["what"].as_str()).collect();
    assert_eq!(is, [Some("start"), Some("end")]);
    assert_eq!(many[0]["id"], change["id"]);
    let home = format!("/sites/{SITE}/home");
    let next = chain.head.get(&home).await.expect(200).json();
    assert_eq!(next["many"], json!([many[0]]));
    // Somebody of one shop does not plan for all of them.
    let ann = chain.manager("ann", "shop-1", &["edit"]).await;
    let found = ann.get(&path).await.expect(200).json();
    assert_eq!(found["many"], json!([]));
    let next = ann.get(&home).await.expect(200).json();
    assert_eq!(next["many"], json!([]));
}
