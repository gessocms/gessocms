//! What the people of one shop are told, and what they are asked before.

use super::{at, Chain};
use crate::testkit::{App, Person, SITE};
use gesso_core::content::new_id;
use serde_json::{json, Value};
use std::time::Duration;

impl Chain {
    /// Somebody who works for one shop.
    pub(super) async fn manager(&self, name: &str, shop: &str, holds: &[&str]) -> Person {
        let id = self.item(shop).await;
        let place = json!([{ "kind": "item", "collection": self.locations, "id": id }]);
        self.app.with_role(name, json!(holds), Some(place)).await
    }
}

#[tokio::test]
async fn nobody_is_told_that_something_was_asked_when_nothing_was() {
    let chain = Chain::new(2, 1).await;
    let ann = chain.manager("ann", "shop-1", &["edit"]).await;
    let cells = json!({ "locations": [chain.item("shop-1").await],
        "entries": [chain.item("service-0").await], "offered": null });
    let set = ann.put(&at("/services"), cells).await.expect(422).json();
    assert_eq!(set["field"], "offered", "{set}");
    let open = chain.head.get(&at("/requests")).await.expect(200).json();
    assert_eq!(open["requests"], json!([]));
}

#[tokio::test]
async fn a_field_that_is_not_theirs_is_named_as_it_is() {
    let chain = Chain::new(2, 1).await;
    let ann = chain.manager("ann", "shop-1", &["edit"]).await;
    let shop = chain.item("shop-1").await;
    let refused = async |set: Value| {
        let said = chain.write(&ann, &shop, set).await;
        said.expect(422).json()
    };
    let region = refused(json!({ "region": "Alaska" })).await;
    assert_eq!(region["field"], "region", "{region}");
    let groups = refused(json!({ "groups": [{ "name": "Night shops" }] })).await;
    assert_eq!(groups["field"], "groups", "{groups}");
    // Nothing is changed by an empty list where there was none.
    let set = json!({ "groups": [], "phone": "+1 555 9999" });
    chain.write(&ann, &shop, set).await.expect(200);
}

#[tokio::test]
async fn whoever_works_in_one_shop_hears_what_the_shops_are_and_what_a_picture_lacks() {
    let chain = Chain::new(2, 1).await;
    let ann = chain.manager("ann", "shop-1", &["edit", "publish"]).await;
    // The editor shows the groups as they are only where it knows this.
    for path in ["", "/collections"] {
        let path = match path {
            "" => format!("/collections/{}", chain.locations),
            _ => format!("/sites/{SITE}/collections"),
        };
        let found = ann.get(&path).await.expect(200).json();
        let one = match found["collections"].as_array() {
            Some(all) => all.iter().find(|one| one["id"] == chain.locations.as_str()),
            None => Some(&found),
        };
        assert_eq!(one.unwrap()["chain"], "locations", "{path}");
    }
    let shop = chain.item("shop-1").await;
    let checks = || async {
        let found = ann.get(&format!("/items/{shop}/checks")).await.expect(200);
        let found = found.json()["findings"].clone();
        let mut all = found.as_array().unwrap().clone();
        all.retain(|one| one["code"] == "alt");
        all
    };
    let mut section =
        json!({ "id": new_id(), "at": chain.place, "kind": "picture", "src": "/media/a.jpg" });
    let parts = |section: &Value| json!({ "parts": { "added": [section] } });
    chain.write(&ann, &shop, parts(&section)).await.expect(200);
    let found = checks().await;
    assert_eq!(found[0]["fields"], json!(["parts"]), "{found:?}");
    section["alt"] = json!("The shop from the street");
    chain.write(&ann, &shop, parts(&section)).await.expect(200);
    assert!(checks().await.is_empty());
}

#[tokio::test]
async fn a_table_leaves_alone_what_somebody_saves_while_it_is_read() {
    let dir = tempfile::tempdir().unwrap();
    let app = App::on_disk(dir.path(), |_| {}).await;
    let chain = Chain::on(app, 3, 1).await;
    let shop = chain.item("shop-1").await;
    // Whoever writes first lets the table wait after it has read everything.
    let mut busy = gesso_db::begin_immediate(&chain.app.pool).await.unwrap();
    let file = json!({ "csv": "address,town\nshop-1,New Town\n", "apply": true });
    let path = at("/table");
    let import = chain.head.post(&path, file);
    let save = async {
        tokio::time::sleep(Duration::from_millis(400)).await;
        sqlx::query(
            "UPDATE items SET data_json = json_set(data_json, '$.phone', '+1 555 4711') WHERE id = ?",
        )
        .bind(&shop)
        .execute(&mut *busy)
        .await
        .unwrap();
        busy.commit().await.unwrap();
    };
    let (import, ()) = tokio::join!(import, save);
    let done = import.expect(200).json();
    assert_eq!(done["written"], json!([shop]));
    let item = chain.head.get(&format!("/items/{shop}")).await;
    let data = item.expect(200).json()["data"].clone();
    assert_eq!(
        (&data["town"], &data["phone"]),
        (&json!("New Town"), &json!("+1 555 4711"))
    );
}

#[tokio::test]
async fn a_table_names_addresses_that_are_taken_before_it_writes_anything() {
    let chain = Chain::new(2, 1).await;
    let page = json!({ "title": "The old shop", "slug": "locations/old-shop" });
    chain.head.post("/pages", page).await.expect(201);
    let csv = "address,name,town\nnew-shop,New,Here\nold-shop,Old,There\n";
    let look = chain.import(csv, false).await;
    assert_eq!(
        look["problems"],
        json!([{ "row": 3, "field": "address", "message": "“The old shop” has this address already." }])
    );
    let applied = chain.import(csv, true).await;
    assert_eq!(applied["written"], json!([]));
    assert_eq!(
        look["read"][2],
        json!({ "column": "town", "key": "town", "name": "Town", "example": "Here" })
    );
}

#[tokio::test]
async fn a_page_of_a_shop_does_not_vanish_behind_one_of_head_office() {
    let chain = Chain::new(2, 1).await;
    let shop = chain.item("shop-1").await;
    let ann = chain.manager("ann", "shop-1", &["edit", "publish"]).await;
    let page = |slug: &str| {
        json!({ "parts": { "pages": [{ "slug": slug, "title": "Our team", "sections": [
            { "id": new_id(), "kind": "text", "title": "Ann" }] }] } })
    };
    let made = json!({ "title": "Team of shop one", "slug": "locations/shop-1/team" });
    let made = chain.head.post("/pages", made).await.expect(201).json();
    let refused = chain.write(&ann, &shop, page("team")).await;
    let refused = refused.expect(422).json();
    assert_eq!(refused["field"], "parts");
    assert_eq!(refused["message"], "Another page has the address /locations/shop-1/team/: “Team of shop one”. Choose another one.");
    chain.write(&ann, &shop, page("people")).await.expect(200);
    ann.publish(&format!("/items/{shop}")).await.expect(200);
    chain.settled().await;

    // A link to it and to a service there leads somewhere.
    let link = |to: &str| json!({ "id": new_id(), "kind": "link", "text": "There", "props": { "href": to } });
    let mut tree = chain.drawn().await;
    for to in [
        "/locations/shop-1/people",
        "/locations/shop-1/services/service-0",
        "/locations/shop-1/nobody",
    ] {
        tree.push(link(to));
    }
    chain.draw(&json!(tree)).await;
    let missing = chain
        .finding(&format!("/pages/{}", chain.layout), "link_missing")
        .await;
    let missing = missing.expect("one of them is wrong");
    assert_eq!(missing["links"], json!(["/locations/shop-1/nobody/"]));

    // Head office comes later, and is told as well as the shop.
    let id = made["id"].as_str().unwrap();
    let head = format!("/pages/{id}");
    sqlx::query("UPDATE pages SET slug = 'locations/shop-1/people' WHERE id = ?")
        .bind(id)
        .execute(&chain.app.pool)
        .await
        .unwrap();
    let said = chain.finding(&head, "local_address").await.unwrap();
    assert_eq!(
        said["message"],
        "“Shop 1” has a page of its own at this address. Visitors get this page instead of it."
    );
    let said = chain
        .finding(&format!("/items/{shop}"), "local_address")
        .await
        .unwrap();
    assert_eq!(said["message"], "The page “Our team” of this location is not shown: “Team of shop one” has the address /locations/shop-1/people/. Give it another one.");
}
