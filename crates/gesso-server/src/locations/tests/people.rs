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
        json!([{ "row": 3, "field": "web_address", "message": "“The old shop” has this address already." }])
    );
    let applied = chain.import(csv, true).await;
    assert_eq!(applied["written"], json!([]));
    assert_eq!(
        look["read"][2],
        json!({ "column": "town", "key": "town", "name": "Town", "example": "Here" })
    );
}

#[tokio::test]
async fn a_spreadsheet_of_ones_own_is_understood_and_columns_can_be_chosen() {
    let chain = Chain::new(1, 1).await;
    let keys = |look: &Value| -> Vec<String> {
        let read = look["read"].as_array().unwrap().iter();
        read.map(|one| one["key"].as_str().unwrap_or("-").to_owned())
            .collect()
    };
    let own = "Store name;Street;ZIP;City;Phone;Monday\nElm Street;Elm Street 1;04101;Portland;555 1;9-17\n";
    let look = chain.import(own, false).await;
    assert_eq!(
        keys(&look),
        ["name", "street", "postcode", "town", "phone", "mon"]
    );
    assert_eq!(
        (&look["new"], &look["problem_count"]),
        (&json!(1), &json!(0))
    );

    // A street below "Address" is a street, and the web address comes from the name.
    let mut many = String::from("Name,Address,City\n");
    for n in 0..30 {
        many.push_str(&format!("Branch {n},Main Street {n},Salem\n"));
    }
    let look = chain.import(&many, false).await;
    assert_eq!(keys(&look), ["name", "street", "town"]);
    assert_eq!(
        (&look["new"], &look["problem_count"]),
        (&json!(30), &json!(0))
    );
    // As in files that Gesso wrote before.
    let look = chain.import("address,town\nshop-0,Salem\n", false).await;
    assert_eq!(keys(&look), ["web_address", "town"]);
    assert_eq!(look["changed"], 1);

    // Without a name nothing is compared, and the answer has what it takes to say which it is.
    let csv = "Outlet,Boss,Place\nHarbour,Ann,Salem\nHill,Bob,Bath\n";
    let look = chain.import(csv, false).await;
    assert_eq!((&look["nameless"], &look["new"]), (&json!(true), &json!(0)));
    assert_eq!(look["unknown"], json!(["Outlet", "Boss", "Place"]));
    assert_eq!(look["choices"][1], json!({ "key": "name", "name": "Name" }));
    let send = |columns: Value, apply: bool| {
        let body = json!({ "csv": csv, "apply": apply, "columns": columns });
        let head = &chain.head;
        async move { head.post(&at("/table"), body).await }
    };
    let refused = send(json!({}), true).await.expect(422).json();
    assert_eq!(refused["field"], "csv");
    let refused = send(json!({ "Boss": "nothing" }), false).await;
    assert_eq!(refused.expect(422).json()["field"], "columns");
    let chosen = json!({ "Outlet": "name", "Place": "town", "Boss": "" });
    let look = send(chosen.clone(), false).await.expect(200).json();
    assert_eq!(keys(&look), ["name", "-", "town"]);
    assert_eq!(look["new"], 2);
    let done = send(chosen, true).await.expect(200).json();
    assert_eq!(done["written"].as_array().unwrap().len(), 2);
    let item = chain.item("harbour").await;
    let item = chain.head.get(&format!("/items/{item}")).await.expect(200);
    assert_eq!(item.json()["data"]["town"], "Salem");
}

#[tokio::test]
async fn lines_of_a_table_with_the_same_problem_are_named_together() {
    let chain = Chain::new(1, 1).await;
    let mut csv = String::from("web_address,name,mon\n\n,,9-17\nMain Street,Main,\n,Hill,late\n");
    for _ in 0..30 {
        csv.push_str(",Dock,\n");
    }
    let look = chain.import(&csv, false).await;
    assert_eq!(look["problem_count"], 32);
    let problems = look["problems"].as_array().unwrap();
    let short: Vec<_> = (problems.iter())
        .map(|one| {
            (
                one["row"].as_u64().unwrap(),
                one["field"].as_str().unwrap(),
                one["count"].as_u64(),
            )
        })
        .collect();
    assert_eq!(
        short,
        [
            (3, "name", None),
            (4, "web_address", None),
            (5, "mon", None),
            (7, "web_address", Some(29)),
        ],
        "{problems:?}"
    );
    assert_eq!(problems[0]["message"], "This line has no name.");
    assert_eq!(problems[3]["rows"].as_array().unwrap().len(), 20);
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
