//! Head office approves what somebody else wants to change for many locations.

use super::*;
use crate::locations::tests::at;

const PHONE: &str = "phone";

struct Office {
    chain: Chain,
    eddie: Person,
    bea: Person,
}

impl Office {
    async fn new() -> Self {
        let chain = Chain::new(3, 2).await;
        let eddie = chain.app.person("eddie", "editor").await;
        let bea = chain.app.person("bea", "owner").await;
        let on = json!({ "requireApproval": true });
        chain.head.put("/sites/s/policy", on).await.expect(200);
        Self { chain, eddie, bea }
    }

    async fn ask(&self, by: &Person, kind: &str, target: Option<&str>, change: Value) -> Reply {
        let mut body = json!({ "kind": kind, "change": change });
        if let Some(target) = target {
            body["targetId"] = json!(target);
        }
        by.post("/sites/s/reviews", body).await
    }

    async fn asked(&self, kind: &str, target: Option<&str>, change: Value) -> Value {
        let made = self.ask(&self.eddie, kind, target, change).await;
        assert_eq!(made.status.as_u16(), 201, "{kind}: {}", made.text);
        made.json()
    }

    async fn approve(&self, request: &Value) -> Reply {
        let path = format!("/reviews/{}", request["id"].as_str().unwrap());
        let body = json!({ "action": "approve", "digest": request["digest"] });
        let done = self.bea.post(&path, body).await;
        self.chain.settled().await;
        done
    }

    async fn frame(&self, request: &Value, at: usize) -> String {
        let src = request["look"]["frames"][at]["src"].as_str().unwrap();
        let src = src.trim_start_matches("/api/editor");
        self.bea.get(src).await.expect(200).text
    }
}

fn phone(value: &str) -> Value {
    json!({ "title": "One number", "where": { "how": "all" },
        "act": { "does": "field", "field": PHONE, "value": value, "mode": "replace" } })
}

#[tokio::test]
async fn a_change_for_many_is_approved_as_its_sender_saw_it() {
    let office = Office::new().await;
    let chain = &office.chain;
    let mut body = phone("+1 800 1");
    let shop = chain.item("shop-1").await;
    body["few"] = json!([shop]);
    let direct = office.eddie.post(&at("/changes"), body.clone()).await;
    assert_eq!(direct.expect(409).json()["error"], "approval_required");
    let sent = office.eddie.post(&at("/changes/check"), body.clone()).await;
    let sent = sent.expect(200).json();
    assert_eq!(sent["review"], true);
    let request = office.asked("location.change", None, body).await;
    let look = &request["look"];
    for part in ["of", "names", "own", "own_count", "show", "keeps"] {
        assert_eq!(look[part], sent[part], "{part}");
    }
    assert_eq!(look["own_count"], 3);
    assert_eq!(look["change"]["few"], json!(["Shop 1"]));
    assert!(office.frame(&request, 0).await.contains("+1 800 1"));
    assert!(!chain.live("locations/shop-1").contains("+1 800 1"));
    office.approve(&request).await.expect(200);
    assert!(chain.live("locations/shop-1").contains("+1 800 1"));
    assert!(!chain.live("locations/shop-0").contains("+1 800 1"));
    // It is the change of whoever thought of it.
    let all = chain.head.get(&at("/changes")).await.expect(200).json();
    assert_eq!(all["changes"][0]["by"], "eddie", "{all:#}");
}

#[tokio::test]
async fn an_approval_does_not_cover_what_a_location_wrote_since() {
    let office = Office::new().await;
    let request = office
        .asked("location.change", None, phone("+1 800 2"))
        .await;
    let shop = office.chain.item("shop-0").await;
    let set = json!({ "phone": "+1 555 9999" });
    office
        .chain
        .write(&office.eddie, &shop, set)
        .await
        .expect(200);
    office.approve(&request).await.expect(409);
    let all = office.chain.head.get(&at("/changes")).await.expect(200);
    assert_eq!(all.json()["changes"], json!([]));
    // Corrected and sent once more, it stands for the earlier one.
    let mut body = json!({ "kind": "location.change", "change": phone("+1 800 3") });
    body["corrects"] = request["id"].clone();
    let made = office.eddie.post("/sites/s/reviews", body).await;
    office.approve(&made.expect(201).json()).await.expect(200);
    assert!(office.chain.live("locations/shop-0").contains("+1 800 3"));
}

#[tokio::test]
async fn a_newer_change_in_the_same_place_makes_a_request_out_of_date() {
    let office = Office::new().await;
    let request = office
        .asked("location.change", None, phone("+1 800 4"))
        .await;
    let other = office
        .asked("location.change", None, phone("+1 800 5"))
        .await;
    office.approve(&other).await.expect(200);
    office.approve(&request).await.expect(409);
    assert!(office.chain.live("locations/shop-0").contains("+1 800 5"));
}

#[tokio::test]
async fn each_kind_of_change_for_locations_can_be_approved() {
    let office = Office::new().await;
    let chain = &office.chain;
    let request = office
        .asked("location.change", None, phone("+1 800 6"))
        .await;
    office.approve(&request).await.expect(200);
    let all = chain.head.get(&at("/changes")).await.expect(200).json();
    let change = all["changes"][0]["id"].as_str().unwrap().to_owned();
    let (shop, service) = (chain.item("shop-0").await, chain.item("service-0").await);
    // A new draft of the layout, by somebody who does not decide.
    let mut blocks = chain.drawn().await;
    blocks.push(json!({ "id": new_id(), "kind": "text", "props": { "text": "New layout." } }));
    chain.draw(&json!(blocks)).await;
    let offers = json!({ "locations": [shop], "entries": [service], "price": "$99",
        "more": [{ "locations": [chain.item("shop-1").await], "entries": [service], "price": "$77" }] });
    let only = json!({ "where": { "how": "only", "places": [shop] }, "clear": false });
    for (kind, target, change, path, text, is_there) in [
        ("location.offers", None, offers, "shop-0", "$99", true),
        (
            "location.where",
            Some(&service),
            only,
            "shop-1",
            "Service 0",
            false,
        ),
        (
            "location.trial",
            Some(&chain.layout),
            json!({ "few": [shop] }),
            "shop-0",
            "New layout.",
            true,
        ),
        (
            "location.trial.end",
            None,
            Value::Null,
            "shop-0",
            "New layout.",
            false,
        ),
        (
            "location.change.back",
            Some(&change),
            Value::Null,
            "shop-0",
            "+1 800 6",
            false,
        ),
    ] {
        let page = format!("locations/{path}");
        let target = target.map(String::as_str);
        assert_eq!(
            chain.live(&page).contains(text),
            !is_there,
            "{kind}: before"
        );
        let request = office.asked(kind, target, change).await;
        assert_ne!(request["changes"], json!([]), "{kind}");
        let shown = office.frame(&request, 0).await;
        assert_eq!(shown.contains(text), is_there, "{kind}: {shown}");
        assert_eq!(
            chain.live(&page).contains(text),
            !is_there,
            "{kind}: too early"
        );
        let done = office.approve(&request).await;
        assert_eq!(done.status.as_u16(), 200, "{kind}: {}", done.text);
        assert_eq!(chain.live(&page).contains(text), is_there, "{kind}: after");
    }
}

/// A location asks for something, and whoever says yes for head office needs an
/// approval as for any other offer.
#[tokio::test]
async fn a_yes_to_a_location_is_approved_too() {
    let office = Office::new().await;
    let chain = &office.chain;
    let (shop, service) = (chain.item("shop-0").await, chain.item("service-0").await);
    let place = json!([{ "kind": "item", "collection": chain.locations, "id": shop }]);
    let holds = json!(["edit", "publish"]);
    let ann = chain.app.with_role("ann", holds, Some(place)).await;
    let cells = json!({ "locations": [shop], "entries": [service], "offered": false });
    let asks = ann.put(&at("/services"), cells).await.expect(200).json();
    assert_eq!(asks["asked"], true, "{asks:#}");
    let open = chain.head.get(&at("/requests")).await.expect(200).json();
    let yes = json!({ "ids": [open["requests"][0]["id"]], "yes": true });
    let direct = office.eddie.post(&at("/requests"), yes.clone()).await;
    assert_eq!(direct.expect(409).json()["error"], "approval_required");
    let request = office.asked("location.answer", None, yes).await;
    let page = "locations/shop-0";
    assert!(!office.frame(&request, 0).await.contains("Service 0"));
    assert!(chain.live(page).contains("Service 0"), "too early");
    office.approve(&request).await.expect(200);
    assert!(!chain.live(page).contains("Service 0"));
}

const PAST: [(&str, &str); 1] = [(crate::policy::BYPASS_HEADER, "Legal%20asked%20for%20it")];

impl Office {
    async fn seen(&self, by: &Person, request: &Value) -> Value {
        let path = format!("/reviews/{}", request["id"].as_str().unwrap());
        by.get(&path).await.expect(200).json()
    }
}

/// The reviewer read that one location gets the price.
#[tokio::test]
async fn an_approved_price_does_not_reach_locations_that_offer_it_since() {
    let office = Office::new().await;
    let chain = &office.chain;
    let (shop, service) = (chain.item("shop-0").await, chain.item("service-0").await);
    let path = at(&format!("/services/{service}"));
    let put = axum::http::Method::PUT;
    let only = json!({ "where": { "how": "only", "places": [shop] }, "clear": false });
    let done = chain.head.call_with(put.clone(), &path, only, &PAST).await;
    done.expect(200);
    let price = json!({ "title": "Price", "where": { "how": "all" },
        "act": { "does": "price", "entry": service, "price": "$987", "mode": "replace" } });
    let request = office.asked("location.change", None, price).await;
    assert_eq!(request["look"]["reach"], 1, "{request:#}");
    let all = json!({ "where": { "how": "all" }, "clear": false });
    let done = chain.head.call_with(put, &path, all, &PAST).await;
    done.expect(200);
    chain.settled().await;
    assert_eq!(office.seen(&office.bea, &request).await["outdated"], true);
    office.approve(&request).await.expect(409);
    assert!(!chain.live("locations/shop-1").contains("$987"));
}

/// It is out of date like any other, and whoever sent it hears so.
#[tokio::test]
async fn a_request_about_something_that_is_gone_can_be_opened_and_sent_back() {
    let office = Office::new().await;
    let chain = &office.chain;
    let field = json!({ "name": "Notice", "key": "notice", "type": "text" });
    let fields = format!("/collections/{}/fields", chain.locations);
    let field = chain.head.post(&fields, field).await.expect(201).json();
    let words = json!({ "title": "Notice", "where": { "how": "all" },
        "act": { "does": "field", "field": "notice", "value": "Closed", "mode": "replace" } });
    let notice = office.asked("location.change", None, words).await;
    let (shop, service) = (chain.item("shop-0").await, chain.item("service-0").await);
    let place = json!([{ "kind": "item", "collection": chain.locations, "id": shop }]);
    let holds = json!(["edit", "publish"]);
    let ann = chain.app.with_role("ann", holds, Some(place)).await;
    let cells = json!({ "locations": [shop], "entries": [service], "offered": false });
    ann.put(&at("/services"), cells).await.expect(200);
    let open = chain.head.get(&at("/requests")).await.expect(200).json();
    let yes = json!({ "ids": [open["requests"][0]["id"]], "yes": true });
    let answer = office.asked("location.answer", None, yes).await;

    let field = format!("/fields/{}", field["id"].as_str().unwrap());
    let delete = axum::http::Method::DELETE;
    let gone = chain.head.call_with(delete, &field, json!({}), &PAST).await;
    assert!(gone.status.is_success(), "{}", gone.text);
    sqlx::query("DELETE FROM items WHERE id = ?")
        .bind(&service)
        .execute(&chain.app.pool)
        .await
        .unwrap();
    for request in [&notice, &answer] {
        for by in [&office.bea, &office.eddie] {
            assert_eq!(office.seen(by, request).await["outdated"], true);
        }
        let path = format!("/reviews/{}", request["id"].as_str().unwrap());
        let back = json!({ "action": "decline", "digest": request["digest"] });
        let done = office.bea.post(&path, back).await.expect(200).json();
        assert_eq!(done["status"], "stale");
        assert_eq!(office.seen(&office.eddie, request).await["cameBack"], true);
    }
}

#[tokio::test]
async fn a_location_or_another_layout_that_comes_in_between_is_no_part_of_the_approval() {
    let office = Office::new().await;
    let chain = &office.chain;
    let many = office
        .asked("location.change", None, phone("+1 800 1"))
        .await;
    let shop = chain.item("shop-0").await;
    let layout = |text: &'static str| async move {
        let mut blocks = chain.drawn().await;
        blocks.push(json!({ "id": new_id(), "kind": "text", "props": { "text": text } }));
        chain.draw(&json!(blocks)).await;
    };
    layout("New.").await;
    let few = json!({ "few": [shop] });
    let trial = office
        .asked("location.trial", Some(&chain.layout), few)
        .await;
    layout("Newer.").await;
    sqlx::query(
        "INSERT INTO items (id, collection_id, slug, data_json, position, created_at, updated_at)
         SELECT ?, collection_id, 'shop-9', data_json, 99, 1, 1 FROM items WHERE slug = 'shop-0'",
    )
    .bind(new_id())
    .execute(&chain.app.pool)
    .await
    .unwrap();
    for request in [&many, &trial] {
        assert_eq!(office.seen(&office.bea, request).await["outdated"], true);
        office.approve(request).await.expect(409);
    }
}
