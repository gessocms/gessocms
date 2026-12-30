//! A chain of shops, from the table of head office to the published pages.

use crate::testkit::{App, Person, Reply, SITE};
use gesso_core::content::new_id;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

mod asked;
mod many;
mod people;
mod shops;

pub(crate) struct Chain {
    pub(crate) app: App,
    pub(crate) head: Person,
    pub(crate) locations: String,
    pub(crate) services: String,
    offers: String,
    pub(crate) layout: String,
    /// Blocks of the layout: where shops add something, a text that is free
    /// and one that is fixed.
    place: String,
    free: String,
    fixed: String,
}

fn at(rest: &str) -> String {
    format!("/sites/{SITE}/locations{rest}")
}

/// The states of made-up shops take turns.
const STATES: [&str; 3] = ["Texas", "Maine", "Ohio"];

fn table(count: usize) -> String {
    let mut csv = String::from("address,name,town,region,phone,postcode,lat,lng,groups,mon,tue\n");
    for n in 0..count {
        let state = STATES[n % 3];
        let group = if n % 2 == 0 { "Drive-through" } else { "" };
        csv.push_str(&format!(
            "shop-{n},Shop {n},Town {n},{state},+1 555 {n:04},{:05},{},{},{group},09:00-18:00,\"09:00-12:00, 13:00-18:00\"\n",
            10_000 + n, 30.0 + n as f64 / 1000.0, -90.0 - n as f64 / 1000.0,
        ));
    }
    csv
}

impl Chain {
    /// Shops with a layout and `services`, all of them online.
    async fn new(count: usize, services: usize) -> Self {
        Self::on(App::new().await, count, services).await
    }

    pub(crate) async fn on(app: App, count: usize, services: usize) -> Self {
        let head = app.person("olive", "owner").await;
        let on = format!("/sites/{SITE}/extensions/locations/install");
        head.post(&on, json!({})).await.expect(201);
        head.post(&at("/setup"), json!({})).await.expect(200);
        head.post(&at("/setup"), json!({})).await.expect(409);
        let found = head.get(&at("")).await.expect(200).json();
        let list = |slug: &str| -> String {
            let lists = found["lists"].as_array().unwrap();
            let list = lists.iter().find(|l| l["slug"] == slug).unwrap();
            list["collection"].as_str().unwrap().to_owned()
        };
        let mut chain = Self {
            locations: found["collection"]["id"].as_str().unwrap().to_owned(),
            services: list("services"),
            offers: list("offers"),
            layout: String::new(),
            place: new_id(),
            free: new_id(),
            fixed: new_id(),
            app,
            head,
        };
        chain.fill(count, services).await;
        chain.lay_out().await;
        chain
            .head
            .post("/publish/rebuild", json!({}))
            .await
            .expect(200);
        chain.settled().await;
        chain
    }

    pub(crate) async fn settled(&self) {
        while self.app.state.rebuild.is_running() {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    }

    async fn fill(&self, count: usize, services: usize) {
        let look = self.import(&table(count), false).await;
        assert_eq!(
            (look["new"].clone(), look["problem_count"].clone()),
            (json!(count), json!(0))
        );
        assert!(look["written"].as_array().unwrap().is_empty());
        self.import(&table(count), true).await;
        let again = self.import(&table(count), true).await;
        assert_eq!(
            (again["new"].clone(), again["changed"].clone()),
            (json!(0), json!(0))
        );
        for n in 0..services {
            sqlx::query(
                "INSERT INTO items (id, collection_id, slug, data_json, position, created_at, updated_at)
                 VALUES (?, ?, ?, ?, ?, 1, 1)",
            )
            .bind(new_id())
            .bind(&self.services)
            .bind(format!("service-{n}"))
            .bind(json!({ "name": format!("Service {n}"), "price": format!("${n}0") }).to_string())
            .bind(n as i64)
            .execute(&self.app.pool)
            .await
            .unwrap();
        }
        self.put_online().await;
    }

    /// As if somebody had published every entry.
    async fn put_online(&self) {
        sqlx::query(
            "UPDATE items SET published_slug = slug, published_data_json = data_json,
                 published_seo_json = seo_json, published_at = coalesce(published_at, 1000),
                 first_published_at = coalesce(first_published_at, 1000)",
        )
        .execute(&self.app.pool)
        .await
        .unwrap();
    }

    async fn lay_out(&mut self) {
        let made = format!("/collections/{}/templates", self.locations);
        let made = self.head.post(&made, json!({})).await.expect(201).json();
        self.layout = made["id"].as_str().unwrap().to_owned();
        let list = json!({ "id": new_id(), "kind": "collection-list",
            "binding": { "collection": "services", "list": { "limit": 100 } }, "children": [
                { "id": new_id(), "kind": "heading", "props": { "level": 3 },
                  "binding": { "collection": "services", "field": "$title" } },
                { "id": new_id(), "kind": "text",
                  "binding": { "collection": "services", "field": "price" } }] });
        let block = |name: &str| json!({ "id": new_id(), "kind": "addon", "props": { "block": name }, "children": [] });
        let children = json!([
            { "id": new_id(), "kind": "heading", "props": { "level": 1 },
              "binding": { "collection": "locations", "field": "$title" } },
            { "id": self.fixed, "kind": "text",
              "props": { "text": "Visit us in {town}, call {phone}." } },
            { "id": self.free, "kind": "text", "props": { "text": "We are glad to see you.", "local": "free" } },
            block("gesso-locations/hours"), block("gesso-locations/contact"), list,
            { "id": self.place, "kind": "section", "props": { "local": "place", "called": "News of the shop" }, "children": [] },
            { "id": new_id(), "kind": "text", "props": { "text": "Open on Sunday in Texas.",
              "where": { "how": "only", "groups": ["region:texas"] } } },
        ]);
        self.draw(&children).await;
        self.publish_layout().await;
    }

    pub(crate) async fn draw(&self, children: &Value) {
        // As they are stored: what a block says beside its text stands apart.
        fn apart(node: &mut Value, nodes: &mut serde_json::Map<String, Value>) {
            let id = node["id"].as_str().unwrap().to_owned();
            if let Some(mut props) = node.as_object_mut().unwrap().remove("props") {
                if let Some(text) = props.as_object_mut().unwrap().remove("text") {
                    node["text"] = text;
                }
                nodes.insert(id, props);
            }
            let children = node.get_mut("children").and_then(Value::as_array_mut);
            for child in children.into_iter().flatten() {
                apart(child, nodes);
            }
        }
        let mut tree = json!({ "id": new_id(), "kind": "page", "children": children });
        let mut nodes = serde_json::Map::new();
        apart(&mut tree, &mut nodes);
        sqlx::query(
            "UPDATE pages SET tree_json = ?, seo_json = ?, updated_at = updated_at + 1 WHERE id = ?",
        )
            .bind(tree.to_string())
            .bind(json!({ "import": { "nodes": nodes } }).to_string())
            .bind(&self.layout)
            .execute(&self.app.pool)
            .await
            .unwrap();
    }

    pub(crate) async fn drawn(&self) -> Vec<Value> {
        let (tree, seo): (String, String) =
            sqlx::query_as("SELECT tree_json, seo_json FROM pages WHERE id = ?")
                .bind(&self.layout)
                .fetch_one(&self.app.pool)
                .await
                .unwrap();
        let (tree, seo) = (serde_json::from_str(&tree), serde_json::from_str(&seo));
        let tree = gesso_core::changes::merge_extras_into_tree(&tree.unwrap(), &seo.unwrap());
        let mut all = tree["children"].as_array().unwrap().clone();
        for node in &mut all {
            if let Some(text) = node.as_object_mut().unwrap().remove("text") {
                node["props"]["text"] = text;
            }
        }
        all
    }

    async fn publish_layout(&self) {
        let page = format!("/pages/{}", self.layout);
        self.head.publish(&page).await.expect(200);
        self.settled().await;
    }

    async fn import(&self, csv: &str, apply: bool) -> Value {
        let body = json!({ "csv": csv, "apply": apply });
        self.head.post(&at("/table"), body).await.expect(200).json()
    }

    pub(crate) async fn item(&self, slug: &str) -> String {
        sqlx::query_scalar("SELECT id FROM items WHERE slug = ?")
            .bind(slug)
            .fetch_one(&self.app.pool)
            .await
            .unwrap()
    }

    /// A page, not only the way to where it went.
    fn has(&self, path: &str) -> bool {
        let file = self.app.state.public_dir.join(path).join("index.html");
        std::fs::read_to_string(file).is_ok_and(|html| !html.contains("http-equiv=\"refresh\""))
    }

    fn live(&self, path: &str) -> String {
        let file = self.app.state.public_dir.join(path).join("index.html");
        std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()))
    }

    /// How many pages were made to bring this online.
    async fn made(&self, call: impl std::future::Future<Output = Reply>) -> usize {
        call.await.expect(200);
        self.settled().await;
        self.rendered().await
    }

    async fn rendered(&self) -> usize {
        let status = self.head.get("/publish/status").await.expect(200).json();
        status["rendered"].as_u64().unwrap() as usize
    }

    async fn write(&self, by: &Person, id: &str, set: Value) -> Reply {
        let item = self
            .head
            .get(&format!("/items/{id}"))
            .await
            .expect(200)
            .json();
        let body = json!({ "set": set, "base": item["revision"] });
        by.patch(&format!("/items/{id}"), body).await
    }

    async fn change(&self, act: Value, at_where: Value, more: Value) -> Value {
        let mut body = json!({ "title": "A change", "act": act, "where": at_where });
        for (key, value) in more.as_object().into_iter().flatten() {
            body[key] = value.clone();
        }
        let made = self
            .head
            .post(&at("/changes"), body)
            .await
            .expect(201)
            .json();
        self.settled().await;
        made["change"].clone()
    }

    /// Links in published pages that lead nowhere.
    fn dead_links(&self) -> BTreeSet<String> {
        let mut dead = BTreeSet::new();
        let mut open = vec![self.app.state.public_dir.clone()];
        while let Some(dir) = open.pop() {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    open.push(path);
                } else if path.extension().is_some_and(|e| e == "html") {
                    let html = std::fs::read_to_string(&path).unwrap();
                    for link in html.split("href=\"/").skip(1) {
                        let link = link.split(['"', '#', '?']).next().unwrap();
                        let file = self.app.state.public_dir.join(link);
                        if !file.is_file() && !file.join("index.html").is_file() {
                            dead.insert(format!("{link} on {}", path.display()));
                        }
                    }
                }
            }
        }
        dead
    }
}

#[tokio::test]
async fn a_shop_has_a_page_with_its_own_values_and_the_services_it_offers() {
    let chain = Chain::new(3, 3).await;
    let page = chain.live("locations/shop-0");
    for text in [
        "Visit us in Town 0, call +1 555 0000.",
        "We are glad to see you.",
        "Service 0",
        "$20",
        "Open on Sunday in Texas.",
        "LocalBusiness",
        "href=\"tel:+15550000\"",
    ] {
        assert!(page.contains(text), "{text} is missing in {page}");
    }
    assert!(
        !page.contains("{town}") && !page.contains("<script src"),
        "{page}"
    );
    assert!(!chain.live("locations/shop-1").contains("Open on Sunday"));
    // Each service has a page below each shop that offers it.
    assert!(chain
        .live("locations/shop-1/services/service-2")
        .contains("Service 2"));
    chain.app.same_as_a_full_build().await;
    assert_eq!(chain.dead_links(), BTreeSet::new());

    let found = chain.head.get(&at("")).await.expect(200).json();
    assert_eq!(found["rows"].as_array().unwrap().len(), 3);
    let groups = found["groups"].as_array().unwrap();
    let texas = groups.iter().find(|g| g["id"] == "region:texas").unwrap();
    assert_eq!(
        (texas["name"].as_str(), texas["count"].as_u64()),
        (Some("Texas"), Some(1))
    );
}

#[tokio::test]
async fn one_changed_opening_time_makes_only_the_pages_of_that_shop() {
    let chain = Chain::new(300, 4).await;
    let shop = chain.item("shop-7").await;
    let hours = json!([{ "day": "mon", "opens": "10:00", "closes": "19:00" }]);
    chain
        .write(&chain.head, &shop, json!({ "hours": hours }))
        .await
        .expect(200);
    let start = Instant::now();
    let made = chain
        .made(chain.head.publish(&format!("/items/{shop}")))
        .await;
    println!("300 shops: {made} pages in {:?}", start.elapsed());
    assert!((1..=5).contains(&made), "{made} pages");
    assert!(chain.live("locations/shop-7").contains("19:00"));
    chain.app.same_as_a_full_build().await;
}

/// The size a large chain has. Slow, so only on request.
#[tokio::test]
#[ignore = "takes minutes; run it with --release"]
async fn five_thousand_shops() {
    for count in [3, 300, 5_000] {
        let start = Instant::now();
        let chain = Chain::new(count, 10).await;
        println!("{count} shops: made and online after {:?}", start.elapsed());
        let shop = chain.item("shop-1").await;
        let hours = json!([{ "day": "mon", "opens": "10:00", "closes": "19:00" }]);
        chain
            .write(&chain.head, &shop, json!({ "hours": hours }))
            .await
            .expect(200);
        let start = Instant::now();
        let made = chain
            .made(chain.head.publish(&format!("/items/{shop}")))
            .await;
        println!(
            "{count} shops: one opening time, {made} pages in {:?}",
            start.elapsed()
        );
        assert!(made <= 12, "{made} pages");
        let start = Instant::now();
        let act =
            json!({ "does": "field", "field": "phone", "value": "+1 555 9999", "mode": "replace" });
        chain.change(act, json!({ "how": "all" }), json!({})).await;
        let made = chain.rendered().await;
        println!(
            "{count} shops: one phone number for all, {made} pages in {:?}",
            start.elapsed()
        );
    }
}

#[tokio::test]
async fn one_change_reaches_a_group_and_is_taken_back_with_one_call() {
    let chain = Chain::new(120, 2).await;
    let own = chain.item("shop-3").await;
    let texas = json!({ "how": "only", "groups": ["region:texas"] });
    let act =
        json!({ "does": "field", "field": "phone", "value": "+1 555 7777", "mode": "replace" });
    let body = json!({ "title": "New phone", "act": act, "where": texas });
    let look = chain
        .head
        .post(&at("/changes/check"), body)
        .await
        .expect(200)
        .json();
    assert_eq!(
        (look["of"].as_u64(), look["own_count"].as_u64()),
        (Some(40), Some(40))
    );
    // Three real pages show it before anybody makes it.
    let before = chain.live("locations/shop-1");
    assert_eq!(look["show"].as_array().unwrap().len(), 3);
    for shop in look["show"].as_array().unwrap() {
        let page = at(&format!("/changes/look/{}", shop["id"].as_str().unwrap()));
        let page = chain.head.get(&page).await.expect(200).text.clone();
        assert!(page.contains("+1 555 7777") && page.contains(shop["name"].as_str().unwrap()));
        // It leads to what is new, and shows it.
        let new = page.split_once(" data-gesso-changed").unwrap().1;
        let words = &new[..new.len().min(300)];
        assert!(words.contains("+1 555 7777"), "{words}");
    }
    assert!(!chain.live("locations/shop-0").contains("+1 555 7777"));
    let change = chain.change(act, texas, json!({})).await;
    let page = at(&format!("/changes/look/{own}"));
    chain.head.get(&page).await.expect(404);
    assert_eq!(
        (change["live"].as_u64(), change["of"].as_u64()),
        (Some(40), Some(40))
    );
    assert!(chain.live("locations/shop-0").contains("+1 555 7777"));
    assert_eq!(chain.live("locations/shop-1"), before);
    // The pages of forty shops, and nothing of the others.
    let made = chain.rendered().await;
    assert!((40..=130).contains(&made), "{made}");
    // What a shop has itself did not change.
    let item = chain
        .head
        .get(&format!("/items/{own}"))
        .await
        .expect(200)
        .json();
    assert_eq!(item["data"]["phone"], "+1 555 0003");
    chain.app.same_as_a_full_build().await;

    let id = change["id"].as_str().unwrap();
    chain
        .head
        .delete(&at(&format!("/changes/{id}")))
        .await
        .expect(200);
    chain.settled().await;
    assert!(chain.live("locations/shop-0").contains("+1 555 0000"));
    chain.app.same_as_a_full_build().await;
    let list = chain.head.get(&at("/changes")).await.expect(200).json();
    assert_eq!(list["changes"][0]["state"], "back");
}

#[tokio::test]
async fn a_change_is_tried_by_three_shops_and_then_reaches_everybody() {
    let chain = Chain::new(12, 1).await;
    let few = [chain.item("shop-0").await, chain.item("shop-1").await];
    let act = json!({ "does": "section", "section": { "at": chain.place, "kind": "notice",
        "title": "Closed on Friday", "text": "We are back on Saturday." } });
    let change = chain
        .change(act.clone(), json!({ "how": "all" }), json!({ "few": few }))
        .await;
    assert_eq!(change["state"], "few");
    assert!(chain.live("locations/shop-1").contains("Closed on Friday"));
    assert!(!chain.live("locations/shop-2").contains("Closed on Friday"));
    let path = at(&format!("/changes/{}", change["id"].as_str().unwrap()));
    let body = json!({ "title": "A change", "act": act, "where": { "how": "all" } });
    chain.head.put(&path, body).await.expect(200);
    chain.settled().await;
    assert!(chain.live("locations/shop-2").contains("Closed on Friday"));
    chain.app.same_as_a_full_build().await;
}

#[tokio::test]
async fn a_change_begins_and_ends_on_the_clock_of_each_shop() {
    let chain = Chain::new(2, 1).await;
    for (slug, zone) in [("shop-0", "Pacific/Kiritimati"), ("shop-1", "Pacific/Niue")] {
        let id = chain.item(slug).await;
        chain
            .write(&chain.head, &id, json!({ "zone": zone }))
            .await
            .expect(200);
    }
    chain.put_online().await;
    // The first shop is 25 hours ahead of the second one.
    let zone = gesso_core::zone::Zone::named("Pacific/Kiritimati").unwrap();
    // A change is looked at once more a second after it began, so its minute has
    // to be older than that.
    while gesso_db::now_ms() % 60_000 < 1_500 {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let now = zone.local_ms(gesso_db::now_ms());
    let act =
        json!({ "does": "field", "field": "phone", "value": "+1 555 7777", "mode": "replace" });
    let more = json!({ "from": &now[..16] });
    let change = chain.change(act, json!({ "how": "all" }), more).await;
    assert_eq!(
        (change["live"].as_u64(), change["of"].as_u64()),
        (Some(1), Some(2))
    );
    assert!(chain.live("locations/shop-0").contains("+1 555 7777"));
    assert!(chain.live("locations/shop-1").contains("+1 555 0001"));
    // The next rebuild is due when the other one has its turn.
    let due = chain.app.state.rebuild.next_due().unwrap() - gesso_db::now_ms();
    assert!(
        (24 * 3_600_000..=25 * 3_600_000 + 61_000).contains(&due),
        "{due}"
    );
}

#[tokio::test]
async fn a_service_everywhere_except_at_three_and_then_nobody_forgets() {
    let chain = Chain::new(120, 3).await;
    let service = chain.item("service-1").await;
    let three = [
        chain.item("shop-5").await,
        chain.item("shop-6").await,
        chain.item("shop-7").await,
    ];
    let where_of = at(&format!("/services/{service}"));
    let all_but = json!({ "where": { "how": "except", "places": three } });
    chain.head.put(&where_of, all_but).await.expect(200);
    chain.settled().await;
    let has = |n: usize| {
        let page = chain
            .live(&format!("locations/shop-{n}"))
            .contains("Service 1");
        assert_eq!(
            page,
            chain.has(&format!("locations/shop-{n}/services/service-1")),
            "{n}"
        );
        page
    };
    let with = |count: usize| (0..count).filter(|n| has(*n)).count();
    assert_eq!(with(120), 117);
    assert!(!has(5) && !has(6) && !has(7));
    assert!(
        chain.rendered().await < 120 * 5 / 2,
        "{}",
        chain.rendered().await
    );
    // Its old address leads to what the shop does offer.
    let rules = std::fs::read_to_string(chain.app.state.public_dir.join("_redirects")).unwrap();
    assert!(
        rules.contains("/locations/shop-5/services/service-1"),
        "{rules}"
    );
    assert_eq!(chain.dead_links(), BTreeSet::new());
    let sitemap = std::fs::read_to_string(chain.app.state.public_dir.join("sitemap.xml")).unwrap();
    assert!(!sitemap.contains("shop-5/services/service-1"));
    chain.app.same_as_a_full_build().await;

    // A shop that opens later has it without anybody thinking of it.
    chain
        .import(
            "address,name,town,region\nshop-120,Shop 120,Town 120,Texas\n",
            true,
        )
        .await;
    let new = chain.item("shop-120").await;
    chain
        .head
        .publish(&format!("/items/{new}"))
        .await
        .expect(200);
    chain.settled().await;
    assert!(has(120));
    assert_eq!(with(121), 118);

    // The table of thousands of shops is larger than what one form sends.
    let mut large = String::from("address,intro\n");
    for n in 0..800 {
        large += &format!("more-{n},{}\n", "Bikes for everybody. ".repeat(90));
    }
    assert!(large.len() > 1024 * 1024);
    assert_eq!(chain.import(&large, false).await["new"], 800);

    // One shop asks to stop.
    let place = json!([{ "kind": "item", "collection": chain.locations, "id": chain.item("shop-9").await }]);
    let holds = json!(["edit", "publish"]);
    let ann = chain.app.with_role("ann", holds, Some(place)).await;
    let shop = chain.item("shop-9").await;
    let cells = json!({ "locations": [shop], "entries": [service], "offered": false,
        "reason": "Our machine is broken." });
    let asked = ann
        .put(&at("/services"), cells.clone())
        .await
        .expect(200)
        .json();
    assert_eq!(asked["asked"], true);
    chain.settled().await;
    assert!(has(9));
    let other = json!({ "locations": [chain.item("shop-8").await], "entries": [service], "offered": false });
    ann.put(&at("/services"), other).await.expect(403);
    let open = chain.head.get(&at("/requests")).await.expect(200).json();
    assert_eq!(open["requests"][0]["reason"], "Our machine is broken.");
    assert_eq!(
        chain.head.get(&at("")).await.expect(200).json()["requests"],
        1
    );
    let desk = |who: Value| who["waiting"].as_array().unwrap().len();
    let path = format!("/sites/{SITE}/desk");
    let home = chain.head.get(&path).await.expect(200).json();
    assert_eq!(home["waiting"][0]["title"], "Shop 9 · Service 1");
    assert_eq!(home["waiting"][0]["note"], "Our machine is broken.");
    assert_eq!(desk(ann.get(&path).await.expect(200).json()), 0);
    ann.post(
        &at("/requests"),
        json!({ "ids": [open["requests"][0]["id"]], "yes": true }),
    )
    .await
    .expect(403);
    let answer = json!({ "ids": [open["requests"][0]["id"]], "yes": true });
    chain.head.post(&at("/requests"), answer).await.expect(200);
    chain.settled().await;
    assert!(!has(9));
    assert!(chain.rendered().await <= 8, "{}", chain.rendered().await);
    assert_eq!(with(121), 117);
    // A new price counts, and shows before, only shops that offer it.
    let some = json!([chain.item("shop-5").await, chain.item("shop-8").await]);
    let price = json!({ "title": "Price", "where": { "how": "only", "places": some },
        "act": { "does": "price", "entry": service, "price": "$7", "mode": "keep" } });
    let found = chain.head.post(&at("/changes/check"), price).await;
    let found = found.expect(200).json();
    assert_eq!(found["of"], 1);
    assert_eq!(found["show"][0]["name"], "Shop 8");
    assert_eq!(found["show"].as_array().unwrap().len(), 1);
    assert_eq!(chain.dead_links(), BTreeSet::new());
    chain.app.same_as_a_full_build().await;

    // It costs something else at one shop, and only there.
    let price =
        json!({ "locations": [shop], "entries": [chain.item("service-2").await], "price": "$99" });
    ann.put(&at("/services"), price).await.expect(200);
    chain.settled().await;
    assert!(chain.live("locations/shop-9").contains("$99"));
    assert!(chain.live("locations/shop-8").contains("$20"));
    chain.app.same_as_a_full_build().await;
}

#[tokio::test]
async fn groups_services_and_taking_back_hold_in_every_language() {
    let chain = Chain::new(9, 3).await;
    let speak = json!({ "languages": ["pt-BR"] });
    chain
        .head
        .patch(&format!("/sites/{SITE}"), speak)
        .await
        .expect(200);
    let service = chain.item("service-1").await;
    let say = async |id: &str, texts: Value| {
        let path = format!("/items/{id}/languages/pt-BR");
        let made = chain.head.post(&path, json!({ "texts": texts })).await;
        let made = made.expect(201).json();
        let own = format!("/items/{}", made["own"]["id"].as_str().unwrap());
        chain.head.publish(&own).await.expect(200);
    };
    say(&service, json!({ "name": { "text": "Serviço 1" } })).await;
    for n in [3, 4, 6] {
        let region = if n == 4 { "Maine" } else { "Texas (EUA)" };
        let texts =
            json!({ "name": { "text": format!("Loja {n}") }, "region": { "text": region } });
        say(&chain.item(&format!("shop-{n}")).await, texts).await;
    }
    chain.settled().await;
    let there = |n: usize| chain.live(&format!("pt-br/locations/loja-{n}"));
    assert!([3, 4, 6].iter().all(|n| there(*n).contains("Serviço 1")));
    assert!(chain.has("pt-br/locations/loja-3/services/servico-1"));

    // Texas is Texas in every language.
    let texas = json!({ "how": "only", "groups": ["region:texas"] });
    let act =
        json!({ "does": "field", "field": "phone", "value": "+1 555 7777", "mode": "replace" });
    let change = chain.change(act, texas.clone(), json!({})).await;
    assert!(there(3).contains("+1 555 7777") && there(6).contains("+1 555 7777"));
    assert!(!there(4).contains("+1 555 7777"));
    // A name that somebody translated is not overwritten by one that nobody did.
    let act = json!({ "does": "field", "field": "town", "value": "Austin", "mode": "replace" });
    chain.change(act, texas, json!({})).await;
    assert!(there(3).contains("Austin") && there(3).contains("Loja 3"));

    let where_of = at(&format!("/services/{service}"));
    let all_but = json!({ "where": { "how": "except", "groups": ["region:texas"] } });
    chain.head.put(&where_of, all_but).await.expect(200);
    chain.settled().await;
    assert!(!there(3).contains("Serviço 1") && there(4).contains("Serviço 1"));
    assert!(!chain.has("pt-br/locations/loja-3/services/servico-1"));
    assert!(chain.has("pt-br/locations/loja-4/services/servico-1"));
    let id = change["id"].as_str().unwrap();
    chain
        .head
        .delete(&at(&format!("/changes/{id}")))
        .await
        .expect(200);
    chain.settled().await;
    assert!(there(3).contains("+1 555 0003"));
    assert_eq!(chain.dead_links(), BTreeSet::new());
    chain.app.same_as_a_full_build().await;
}

#[tokio::test]
async fn the_forms_of_a_shop_have_only_what_it_offers_among_their_choices() {
    let chain = Chain::new(4, 3).await;
    let choice = json!({ "label": "What is it about?", "kind": "select", "required": true,
        "options": ["Service 0", "Service 1", "Something else"] });
    let form = json!({ "title": "Ask us", "fields": [choice] });
    let made = chain
        .head
        .post(&format!("/sites/{SITE}/forms"), form)
        .await
        .expect(201);
    let form = made.json()["id"].clone();
    chain
        .draw(
            &json!([{ "id": new_id(), "kind": "form", "props": { "form": form }, "children": [] }]),
        )
        .await;
    chain.publish_layout().await;
    chain.settled().await;
    let asks = |n: usize, what: &str| {
        let page = chain.live(&format!("locations/shop-{n}"));
        page.contains(&format!("<option value=\"{what}\""))
    };
    assert!(asks(1, "Service 1") && asks(2, "Service 1"));
    let where_of = at(&format!("/services/{}", chain.item("service-1").await));
    let but_one = json!({ "where": { "how": "except", "places": [chain.item("shop-1").await] } });
    chain.head.put(&where_of, but_one).await.expect(200);
    chain.settled().await;
    assert!(!asks(1, "Service 1") && asks(1, "Service 0") && asks(1, "Something else"));
    assert!(asks(2, "Service 1"));
    chain.app.same_as_a_full_build().await;
}

#[tokio::test]
async fn what_a_shop_added_stays_while_head_office_changes_the_page_five_times() {
    let chain = Chain::new(120, 2).await;
    let shop = chain.item("shop-4").await;
    let place = json!([{ "kind": "item", "collection": chain.locations, "id": shop }]);
    let holds = json!(["edit", "publish"]);
    let ann = chain.app.with_role("ann", holds, Some(place)).await;
    let one = ann
        .get(&at(&format!("/one/{shop}")))
        .await
        .expect(200)
        .json();
    assert_eq!(one["places"][0]["id"], json!(chain.place));
    assert_eq!(one["free"][0]["id"], json!(chain.free));
    let section = |title: &str| json!({ "id": new_id(), "at": chain.place, "kind": "text", "title": title, "text": "From us." });
    let parts = json!({
        "own": { chain.free.as_str(): { "text": "Hello from shop four." } },
        "added": [section("Flea market"), section("New faces"), section("Parking")],
        "pages": [{ "slug": "team", "title": "Our team", "sections": [section("Ann")] }],
    });
    chain
        .write(&ann, &shop, json!({ "parts": parts }))
        .await
        .expect(200);
    let made = chain.made(ann.publish(&format!("/items/{shop}"))).await;
    assert!(made <= 6, "{made} pages");
    let theirs = [
        "Hello from shop four.",
        "Flea market",
        "New faces",
        "Parking",
    ];
    let kept = |step: &str| {
        let page = chain.live("locations/shop-4");
        for text in theirs {
            assert!(page.contains(text), "{text} is gone after {step}");
        }
        assert!(chain.live("locations/shop-4/team").contains("Ann"));
        assert!(!chain.live("locations/shop-5").contains("Flea market"));
    };
    kept("publishing");
    // Its groups decide what it offers, so they are not theirs to change.
    let group = json!({ "groups": [{ "name": "Night shops" }] });
    chain.write(&ann, &shop, group.clone()).await.expect(422);
    let state = json!({ "region": "Alaska" });
    chain.write(&ann, &shop, state).await.expect(422);
    chain.write(&chain.head, &shop, group).await.expect(200);
    // What is not theirs stays shut.
    let other = chain.item("shop-5").await;
    ann.get(&at(&format!("/one/{other}"))).await.expect(403);
    assert_eq!(
        ann.get(&at("")).await.expect(200).json()["rows"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    let mut tree = chain.drawn().await;
    for step in 0..5 {
        match step {
            0 => tree[1]["props"]["text"] = json!("Come to {town}."),
            1 => tree.push(
                json!({ "id": new_id(), "kind": "text", "props": { "text": "New for all." } }),
            ),
            2 => tree.rotate_left(3),
            3 => drop(
                tree.remove(
                    tree.iter()
                        .position(|n| n["kind"] == "collection-list")
                        .unwrap(),
                ),
            ),
            _ => {
                let at = tree
                    .iter()
                    .position(|n| n["id"] == json!(chain.place))
                    .unwrap();
                let place = tree.remove(at);
                let wrap = json!({ "id": new_id(), "kind": "container", "props": {}, "children": [place] });
                tree.insert(0, wrap);
            }
        }
        chain.draw(&json!(tree)).await;
        chain.publish_layout().await;
        kept(&format!("step {step}"));
    }
    assert!(chain.live("locations/shop-5").contains("New for all."));
    assert_eq!(chain.dead_links(), BTreeSet::new());
    chain.app.same_as_a_full_build().await;

    // Head office says the same everywhere, and takes that back.
    let found = chain.head.get(&at("")).await.expect(200).json();
    assert_eq!(found["own_in"][&chain.free], 1);
    let act = json!({ "does": "same", "blocks": [chain.free] });
    let change = chain.change(act, json!({ "how": "all" }), json!({})).await;
    assert!(chain
        .live("locations/shop-4")
        .contains("We are glad to see you."));
    // The page of that shop and those of its three services.
    assert!(chain.rendered().await <= 4, "{}", chain.rendered().await);
    let back = at(&format!("/changes/{}", change["id"].as_str().unwrap()));
    chain.head.delete(&back).await.expect(200);
    chain.settled().await;
    kept("taking back");
}

#[tokio::test]
async fn a_place_that_head_office_takes_away_is_named_before() {
    let chain = Chain::new(5, 1).await;
    let shop = chain.item("shop-4").await;
    let section =
        json!({ "id": new_id(), "at": chain.place, "kind": "text", "title": "Flea market" });
    let parts = json!({ "own": { chain.free.as_str(): { "text": "Hello." } }, "added": [section] });
    chain
        .write(&chain.head, &shop, json!({ "parts": parts }))
        .await
        .expect(200);
    chain
        .head
        .publish(&format!("/items/{shop}"))
        .await
        .expect(200);
    let mut tree = chain.drawn().await;
    tree.retain(|node| node["id"] != json!(chain.place) && node["id"] != json!(chain.free));
    tree[1]["props"]["text"] = json!("Write to {email}.");
    chain.draw(&json!(tree)).await;
    let checks = format!("/pages/{}/checks", chain.layout);
    let checks = chain.head.get(&checks).await.expect(200).json();
    let all = checks["findings"].as_array().unwrap().iter();
    let all: BTreeMap<&str, &str> = all
        .map(|f| (f["code"].as_str().unwrap(), f["message"].as_str().unwrap()))
        .collect();
    assert!(all.contains_key("local_value"), "{checks}");
    assert_eq!(all["local_added"], "Locations with something in a place that this version no longer has: 1 (Shop 4). It is kept, but visitors do not see it.");
    assert_eq!(all["local_own"], "Locations with their own words in a part that this version no longer has: 1 (Shop 4). They are kept, but visitors do not see them.");
    assert_eq!(all["local_value"], "Locations without a value for {email}: 5 (Shop 0, Shop 1, Shop 2, …). The line is left out there.");
}

#[tokio::test]
async fn news_of_one_shop_shows_there_and_nowhere_else() {
    let chain = Chain::new(4, 1).await;
    let shop = chain.item("shop-2").await;
    let place = json!([{ "kind": "item", "collection": chain.locations, "id": shop }]);
    let holds = json!(["edit", "publish"]);
    let ann = chain.app.with_role("ann", holds, Some(place)).await;
    let entries = at(&format!("/one/{shop}/entries"));
    let new =
        json!({ "collection": chain.offers, "title": "Two for one", "summary": "On Monday." });
    let made = ann.post(&entries, new).await.expect(201).json();
    let path = format!("/items/{}", made["id"].as_str().unwrap());
    ann.get(&path).await.expect(200);
    ann.publish(&path).await.expect(200);
    chain.settled().await;
    let one = ann
        .get(&at(&format!("/one/{shop}")))
        .await
        .expect(200)
        .json();
    assert_eq!(
        (
            one["own"][0]["title"].as_str(),
            one["own"][0]["state"].as_str()
        ),
        (Some("Two for one"), Some("live"))
    );
    chain.app.same_as_a_full_build().await;
    // Services are head office's unless it says otherwise.
    let service = json!({ "collection": chain.services, "title": "Repairs" });
    ann.post(&entries, service.clone()).await.expect(404);
    let mut rules = chain.head.get(&at("")).await.expect(200).json()["rules"].clone();
    rules["own_services"] = json!(true);
    chain
        .head
        .put(&at("/rules"), json!({ "rules": rules }))
        .await
        .expect(200);
    let made = ann.post(&entries, service).await.expect(201).json();
    ann.publish(&format!("/items/{}", made["id"].as_str().unwrap()))
        .await
        .expect(200);
    chain.settled().await;
    assert!(chain.live("locations/shop-2").contains("Repairs"));
    assert!(!chain.live("locations/shop-1").contains("Repairs"));
    assert_eq!(chain.dead_links(), BTreeSet::new());
}

#[tokio::test]
async fn turned_off_it_shows_nothing_and_the_pages_stay_as_they_are_without_it() {
    let app = App::new().await;
    let head = app.person("olive", "owner").await;
    let found = head.get(&at("")).await.expect(200).json();
    assert_eq!(found, json!({ "on": false, "collection": null }));
    for path in ["/changes", "/services", "/requests", "/table.csv"] {
        head.get(&at(path)).await.expect(404);
    }
    head.post(&at("/setup"), json!({})).await.expect(404);
    let kits = head.get("/dashboard/summary").await.expect(200);
    assert!(!kits.text.contains("location"), "{}", kits.text);
}

#[tokio::test]
async fn the_starter_of_a_chain_is_online_with_what_each_shop_offers() {
    let app = App::new().await;
    sqlx::query("DELETE FROM sites")
        .execute(&app.pool)
        .await
        .unwrap();
    let head = app.person("olive", "owner").await;
    let body = json!({ "title": "Freewheel", "starter": "chain" });
    head.post("/pages", body).await.expect(201);
    let site: String = sqlx::query_scalar("SELECT id FROM sites")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    // Home says that visitors find nothing in the lists, until something of it
    // is online, and whoever publishes hears what is made up.
    let reminders = format!("/sites/{site}/reminders");
    let empty = || async { head.get(&reminders).await.expect(200).json()["empty"].clone() };
    let names = |all: &Value| -> Vec<(Value, Value)> {
        let all = all.as_array().unwrap().iter();
        all.map(|one| (one["name"].clone(), one["count"].clone()))
            .collect()
    };
    assert!(names(&empty().await).is_empty(), "no page is online");
    for slug in ["", "locations"] {
        let home: String = sqlx::query_scalar("SELECT id FROM pages WHERE slug = ?")
            .bind(slug)
            .fetch_one(&app.pool)
            .await
            .unwrap();
        head.publish(&format!("/pages/{home}")).await.expect(200);
    }
    let found = empty().await;
    assert!(
        names(&found).contains(&(json!("Shops"), json!(12))),
        "{found:#}"
    );
    let shops: Vec<(String, String)> = sqlx::query_as("SELECT collection_id, id FROM items")
        .fetch_all(&app.pool)
        .await
        .unwrap();
    let (first, one) = &shops[0];
    let ask = format!("/collections/{first}/items/drafts");
    let said = head.post(&ask, json!({ "ids": [one] })).await.expect(200);
    assert_eq!(said.json()["chosen"][0]["sample"], true);
    for (collection, id) in shops {
        let bulk = format!("/collections/{collection}/items/bulk");
        let body = json!({ "action": "publish", "ids": [id] });
        head.post(&bulk, body).await.expect(200);
    }
    assert_eq!(empty().await, json!([]));
    let layouts: Vec<String> =
        sqlx::query_scalar("SELECT id FROM pages WHERE slug LIKE 'template:%'")
            .fetch_all(&app.pool)
            .await
            .unwrap();
    for id in layouts {
        head.publish(&format!("/pages/{id}")).await.expect(200);
    }
    head.post("/publish/rebuild", json!({})).await.expect(200);
    while app.state.rebuild.is_running() {
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    let live = |path: &str| {
        let file = app.state.public_dir.join(path).join("index.html");
        std::fs::read_to_string(file).unwrap_or_default()
    };
    let shop = live("locations/harbour-street");
    assert!(shop.contains("New in Saltby"), "{shop}");
    assert!(shop.contains("href=\"tel:05550100\""));
    assert!(shop.contains("Sunday ride along the coast"));
    assert!(!shop.contains("Bikes for a day") && !shop.contains("Swap day"));
    // About a service: every shop that has it. There, only the shop itself.
    let all = live("services/cargo-bikes");
    assert!(all.contains("Harbour Street") && all.contains("Bridge End"));
    assert!(!all.contains("Pier Lane"));
    let there = live("locations/harbour-street/services/cargo-bikes");
    assert!(there.contains("Harbour Street") && !there.contains("Bridge End"));
}
