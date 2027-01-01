//! What visitors see when shops close and when something begins on a day.

use super::{at, Chain};
use crate::testkit::{Person, SITE};
use gesso_core::content::new_id;
use serde_json::{json, Value};

const YEAR: i64 = 366 * 24 * 3_600_000;

/// A day a year from now, or a year ago.
fn day(ms: i64) -> String {
    let zone = gesso_core::zone::Zone::default();
    zone.local_ms(gesso_db::now_ms() + ms)[..10].to_owned()
}

impl Chain {
    /// A page with all services and all offers, for no location in particular.
    pub(super) async fn front(&self) {
        let list = |slug: &str| {
            json!({ "id": new_id(), "kind": "collection-list",
                "binding": { "collection": slug, "list": { "limit": 100 } }, "children": [
                    { "id": new_id(), "kind": "heading", "props": { "level": 3 },
                      "binding": { "collection": slug, "field": "$title" } }] })
        };
        let tree = json!({ "id": new_id(), "kind": "page", "children": [list("services"), list("offers")] });
        sqlx::query(
            "INSERT INTO pages (id, site_id, slug, title, tree_json, updated_at)
             VALUES (?, ?, 'all', 'Everything', ?, 1)",
        )
        .bind(new_id())
        .bind(SITE)
        .bind(tree.to_string())
        .execute(&self.app.pool)
        .await
        .unwrap();
        let page: String = sqlx::query_scalar("SELECT id FROM pages WHERE slug = 'all'")
            .fetch_one(&self.app.pool)
            .await
            .unwrap();
        self.head
            .publish(&format!("/pages/{page}"))
            .await
            .expect(200);
        self.settled().await;
    }

    /// Something online that belongs to one shop alone.
    async fn news(&self, shop: &str, title: &str) -> String {
        let entries = at(&format!("/one/{}/entries", self.item(shop).await));
        let new = json!({ "collection": self.offers, "title": title });
        let made = self.head.post(&entries, new).await.expect(201).json();
        let id = made["id"].as_str().unwrap().to_owned();
        self.head.publish(&format!("/items/{id}")).await.expect(200);
        self.settled().await;
        id
    }

    async fn layout_with_offers(&self) {
        let mut tree = self.drawn().await;
        tree.push(json!({ "id": new_id(), "kind": "collection-list",
            "binding": { "collection": "offers", "list": { "limit": 100 } }, "children": [
                { "id": new_id(), "kind": "heading", "props": { "level": 3 },
                  "binding": { "collection": "offers", "field": "$title" } }] }));
        self.draw(&json!(tree)).await;
        self.publish_layout().await;
    }

    fn everywhere(&self, text: &str) -> Vec<&'static str> {
        let all = [
            "all",
            "locations/shop-0",
            "locations/shop-1",
            "locations/shop-2",
        ];
        let has = |path: &&str| self.has(path) && self.live(path).contains(text);
        all.into_iter().filter(has).collect()
    }
}

#[tokio::test]
async fn what_belongs_to_a_shop_goes_with_it() {
    for bulk in [false, true] {
        let chain = Chain::new(3, 1).await;
        chain.front().await;
        chain.layout_with_offers().await;
        let news = chain.news("shop-2", "Two for one at shop two").await;
        assert_eq!(chain.everywhere("Two for one"), ["locations/shop-2"]);
        let shop = chain.item("shop-2").await;
        let path = format!("/items/{shop}");
        chain.head.delete(&path).await.expect(204);
        chain.settled().await;
        assert!(chain.everywhere("Two for one").is_empty());
        if bulk {
            let bulk = format!("/collections/{}/items/bulk", chain.locations);
            let all = json!({ "action": "delete", "ids": [shop] });
            let done = chain.head.post(&bulk, all).await.expect(200).json();
            assert_eq!(done["done"], 1, "{done}");
        } else {
            chain
                .head
                .delete(&format!("{path}/permanent"))
                .await
                .expect(204);
        }
        chain.settled().await;
        let rebuild = "/publish/rebuild";
        chain.head.post(rebuild, json!({})).await.expect(200);
        chain.settled().await;
        assert!(
            chain.everywhere("Two for one").is_empty(),
            "{:?}",
            chain.everywhere("Two for one")
        );
        // Nobody loses a text: it is in the trash, and comes back as nobody's.
        let item: (bool, bool) = sqlx::query_as(
            "SELECT deleted_at IS NOT NULL, published_at IS NULL FROM items WHERE id = ?",
        )
        .bind(&news)
        .fetch_one(&chain.app.pool)
        .await
        .unwrap();
        assert_eq!(item, (true, true));
        let restore = format!("/items/{news}/restore");
        chain.head.post(&restore, json!({})).await.expect(200);
        let news = format!("/items/{news}");
        chain.head.publish(&news).await.expect(200);
        chain.settled().await;
        assert!(chain.everywhere("Two for one").is_empty());
        chain.app.same_as_a_full_build().await;
    }
}

#[tokio::test]
async fn news_of_one_shop_stay_there_while_the_add_on_is_off() {
    let chain = Chain::new(3, 1).await;
    chain.front().await;
    chain.layout_with_offers().await;
    chain.news("shop-2", "Two for one at shop two").await;
    let off = format!("/sites/{SITE}/extensions/locations/disable");
    chain.head.post(&off, json!({})).await.expect(200);
    chain
        .head
        .post("/publish/rebuild", json!({}))
        .await
        .expect(200);
    chain.settled().await;
    assert_eq!(chain.everywhere("Service 0").len(), 4);
    assert_eq!(chain.everywhere("Two for one"), ["locations/shop-2"]);
}

#[tokio::test]
async fn a_day_in_the_future_changes_nothing_today() {
    let chain = Chain::new(3, 2).await;
    let shop = chain.item("shop-1").await;
    let (then, before) = (day(YEAR), day(-YEAR));
    let offers = |n: usize| {
        let page = chain.live("locations/shop-1");
        page.contains(&format!("Service {n}"))
    };
    let set = async |who: &Person, entry: &str, offered: Value, day: Option<&str>| {
        let cells = json!({ "locations": [shop], "entries": [entry], "offered": offered,
            "from_day": day });
        let set = who.put(&at("/services"), cells).await.expect(200);
        chain.settled().await;
        set.json()
    };
    // Service 0 is for everybody, and service 1 for the first shop alone.
    let one = chain.item("service-1").await;
    let only = json!({ "where": { "how": "only", "places": [chain.item("shop-0").await] } });
    chain
        .head
        .put(&at(&format!("/services/{one}")), only)
        .await
        .expect(200);
    chain.settled().await;
    let zero = chain.item("service-0").await;
    for (entry, n, rule) in [(&zero, 0, true), (&one, 1, false)] {
        for (said, new) in [
            (None, true),
            (None, false),
            (Some(true), true),
            (Some(true), false),
            (Some(false), true),
            (Some(false), false),
        ] {
            let now = said.unwrap_or(rule);
            set(&chain.head, entry, json!(said), None).await;
            assert_eq!(offers(n), now);
            set(&chain.head, entry, json!(new), Some(&then)).await;
            assert_eq!(offers(n), now, "service {n}, {said:?}, then {new}");
            // Somebody thinks again before that day.
            set(&chain.head, entry, json!(new), Some(&then)).await;
            assert_eq!(offers(n), now, "service {n}, {said:?}, then {new} twice");
            sqlx::query("UPDATE location_offers SET from_day = ? WHERE item_id = ?")
                .bind(&before)
                .bind(entry)
                .execute(&chain.app.pool)
                .await
                .unwrap();
            chain
                .head
                .post("/publish/rebuild", json!({}))
                .await
                .expect(200);
            chain.settled().await;
            assert_eq!(offers(n), new, "service {n}, {said:?}, on the day");
        }
    }
    // The same when a shop asks and head office says yes.
    set(&chain.head, &zero, json!(null), None).await;
    let place = json!([{ "kind": "item", "collection": chain.locations, "id": shop }]);
    let ann = chain.app.with_role("ann", json!(["edit"]), Some(place));
    let ann = ann.await;
    assert_eq!(
        set(&ann, &zero, json!(false), Some(&then)).await["asked"],
        true
    );
    let open = chain.head.get(&at("/requests")).await.expect(200).json();
    let ids = json!([open["requests"][0]["id"]]);
    let yes = json!({ "ids": ids, "yes": true });
    chain.head.post(&at("/requests"), yes).await.expect(200);
    chain.settled().await;
    assert!(offers(0));
}

#[tokio::test]
async fn one_changed_street_makes_only_the_pages_that_show_it() {
    let mut chain = Chain::new(50, 3).await;
    // Each service has a list of the shops that offer it.
    let made = format!("/collections/{}/templates", chain.services);
    let made = chain.head.post(&made, json!({})).await.expect(201).json();
    let layout = made["id"].as_str().unwrap().to_owned();
    let shops = std::mem::replace(&mut chain.layout, layout);
    let finder = json!({ "id": new_id(), "kind": "addon",
        "props": { "block": "gesso-locations/finder" }, "children": [] });
    let title = json!({ "id": new_id(), "kind": "heading", "props": { "level": 1 },
        "binding": { "collection": "services", "field": "$title" } });
    chain.draw(&json!([title, finder])).await;
    chain.publish_layout().await;
    chain.layout = shops;
    let all = chain.live("services/service-1");
    assert!(all.contains("Shop 7") && all.contains("Shop 49"));
    let there = chain.live("locations/shop-7/services/service-1");
    assert!(there.contains("Shop 7") && !there.contains("Shop 8"));

    let shop = chain.item("shop-7").await;
    let set = json!({ "street": "Harbour Lane 12" });
    chain.write(&chain.head, &shop, set).await.expect(200);
    let path = format!("/items/{shop}");
    let made = chain.made(chain.head.publish(&path)).await;
    // The shop, three services there, and the three services with their lists.
    assert!(made <= 8, "{made} pages for one street");
    for path in ["services/service-1", "locations/shop-7/services/service-1"] {
        assert!(chain.live(path).contains("Harbour Lane 12"), "{path}");
    }
    chain.app.same_as_a_full_build().await;

    // Of the lists only that of the service that it does not have any more.
    let cells = json!({ "locations": [shop], "offered": false,
        "entries": [chain.item("service-1").await] });
    let path = at("/services");
    let made = chain.made(chain.head.put(&path, cells)).await;
    assert!(made <= 6, "{made} pages for one service");
    assert!(!chain.live("services/service-1").contains("Shop 7"));
    assert!(chain.live("services/service-2").contains("Shop 7"));
    chain.app.same_as_a_full_build().await;
}

/// The list of a service names the shops as they are called in its language.
#[tokio::test]
async fn each_language_has_a_list_of_shops_of_its_own() {
    let mut chain = Chain::new(3, 1).await;
    let made = format!("/collections/{}/templates", chain.services);
    let made = chain.head.post(&made, json!({})).await.expect(201).json();
    chain.layout = made["id"].as_str().unwrap().to_owned();
    let finder = json!({ "id": new_id(), "kind": "addon",
        "props": { "block": "gesso-locations/finder" }, "children": [] });
    chain.draw(&json!([finder])).await;
    chain.publish_layout().await;
    let more = json!({ "languages": ["pt-BR"] });
    let site = format!("/sites/{SITE}");
    chain.head.patch(&site, more).await.expect(200);
    chain.settled().await;
    let shop = chain.item("shop-1").await;
    let mut own = String::new();
    for (id, name) in [
        (chain.item("service-0").await, "Um"),
        (shop.clone(), "Loja 1"),
    ] {
        let said = json!({ "texts": { "name": { "text": name } } });
        let path = format!("/items/{id}/languages/pt-BR");
        let said = chain.head.post(&path, said).await.expect(201).json();
        own = said["own"]["id"].as_str().unwrap().to_owned();
        let path = format!("/items/{own}");
        chain.head.publish(&path).await.expect(200);
    }
    chain.settled().await;
    let (here, there) = ("services/service-0", "pt-br/services/um");
    assert!(chain.live(there).contains("Loja 1"));
    for (id, name, page) in [(&own, "Loja nova", there), (&shop, "New shop", here)] {
        let set = json!({ "name": name });
        chain.write(&chain.head, id, set).await.expect(200);
        let path = format!("/items/{id}");
        chain.head.publish(&path).await.expect(200);
        chain.settled().await;
        for other in [here, there] {
            let has = chain.live(other).contains(name);
            assert_eq!(has, other == page, "{name} in {other}");
        }
    }
    chain.app.same_as_a_full_build().await;
}
