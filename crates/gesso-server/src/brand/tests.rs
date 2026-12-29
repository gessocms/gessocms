//! A head office and its locations, each a server of its own on this machine.

use super::sign;
use crate::testkit::{App, Person, SITE};
use axum::http::Method;
use gesso_core::content::new_id;
use serde_json::{json, Value};
use std::path::Path;
use std::time::Duration;

mod keeps;
mod sends;

/// One website, with its worker, reachable over the network.
struct Web {
    app: App,
    owner: Person,
    id: String,
    work: Vec<tokio::task::JoinHandle<()>>,
}

impl Drop for Web {
    fn drop(&mut self) {
        self.work.iter().for_each(|one| one.abort());
    }
}

impl Web {
    async fn new(dir: &Path, name: &str) -> Self {
        let dir = dir.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let app = App::on_disk(&dir, |config| {
            config.origin = origin;
            config.brand_local = true;
            config.rate_limit_burst = 100_000;
        })
        .await;
        let owner = app.person("olga", "owner").await;
        for step in ["install", "enable"] {
            let path = format!("/sites/s/extensions/brand/{step}");
            let done = owner.post(&path, json!({})).await;
            assert!(done.status.is_success(), "{step}: {}", done.text);
        }
        let work = vec![
            app.serve(listener),
            tokio::spawn(super::run(app.state.clone())),
        ];
        Self {
            app,
            owner,
            id: String::new(),
            work,
        }
    }

    async fn get(&self, what: &str) -> Value {
        let path = format!("/sites/s/brand{what}");
        self.owner.get(&path).await.expect(200).json()
    }

    async fn post(&self, what: &str, body: Value) -> Value {
        let path = format!("/sites/s/brand{what}");
        self.owner.post(&path, body).await.expect(200).json()
    }

    async fn put(&self, what: &str, body: Value) -> Value {
        let path = format!("/sites/s/brand{what}");
        self.owner.put(&path, body).await.expect(200).json()
    }

    /// What visitors get at an address.
    fn page(&self, slug: &str) -> Option<String> {
        let path = self.app.state.public_dir.join(slug).join("index.html");
        std::fs::read_to_string(path).ok()
    }

    async fn edit(&self, page: &str, patch: Value) {
        let body = json!({ "patch": patch, "keep": true });
        let path = format!("/sites/s/pages/{page}/changes");
        self.owner.post(&path, body).await.expect(201);
    }

    async fn new_page(&self, slug: &str, blocks: Vec<Value>) -> String {
        let title = if slug.is_empty() { "Home" } else { slug };
        let body = json!({ "title": title, "slug": slug });
        let made = self.owner.post("/pages", body).await.expect(201).json();
        let id = made["id"].as_str().unwrap().to_owned();
        self.fill(&id, blocks).await;
        id
    }

    async fn root(&self, page: &str) -> String {
        let there = gesso_db::pages::get(&self.app.pool, page).await;
        assert!(there.unwrap().is_some());
        page.to_owned()
    }

    async fn fill(&self, page: &str, blocks: Vec<Value>) {
        let root = self.root(page).await;
        let patch: Vec<Value> = blocks
            .into_iter()
            .enumerate()
            .map(|(at, node)| json!({ "op": "insert", "parent": root, "index": at, "node": node }))
            .collect();
        self.edit(page, json!(patch)).await;
    }

    async fn new_part(&self, name: &str) -> String {
        let made = self.owner.post("/sites/s/parts", json!({ "name": name }));
        let made = made.await.expect(201).json();
        made["id"].as_str().unwrap().to_owned()
    }
}

fn text(words: &str) -> Value {
    json!({ "id": new_id(), "kind": "text", "props": { "text": words }, "children": [] })
}

fn part(id: &str) -> Value {
    json!({ "id": new_id(), "kind": "part", "props": { "part": id }, "children": [] })
}

struct Net {
    dir: tempfile::TempDir,
    head: Web,
}

impl Net {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let head = Web::new(dir.path(), "head").await;
        let body = json!({ "name": "Glow", "ownUpdates": true, "keys": ["city", "phone"] });
        head.put("/office", body).await;
        Self { dir, head }
    }

    async fn invite(&self, name: &str, more: Value) -> (String, String) {
        let mut one = json!({ "name": name, "values": { "city": name, "phone": "555 0100" } });
        for (key, value) in more.as_object().unwrap() {
            one[key] = value.clone();
        }
        let made = self
            .head
            .put("/locations", json!({ "locations": [one] }))
            .await;
        let text = |key: &str| made["invitations"][0][key].as_str().unwrap().to_owned();
        (text("id"), text("invitation"))
    }

    async fn join(&self, name: &str, more: Value) -> Web {
        let (id, invitation) = self.invite(name, more).await;
        let mut web = Web::new(self.dir.path(), name).await;
        web.id = id;
        web.post("/home", json!({ "invitation": invitation })).await;
        web
    }

    async fn share(&self, id: &str, kind: &str, sharing: &str, rules: Value) {
        let body = json!({ "kind": kind, "sharing": sharing, "rules": rules });
        self.head.put(&format!("/shared/{id}"), body).await;
    }

    async fn send(&self, things: &[&str]) -> String {
        let done = self.head.post("/changes", json!({ "things": things }));
        done.await["id"].as_str().unwrap().to_owned()
    }

    /// After looking at what goes with it.
    async fn take_back(&self, change: &str) -> Value {
        let path = format!("/changes/{change}/back");
        let goes = self.head.get(&path).await["goes"].clone();
        let count = goes.as_array().unwrap().len();
        self.head.post(&path, json!({ "goes": count })).await;
        goes
    }

    /// Until all of them have everything that was sent.
    async fn settled(&self) {
        let until = tokio::time::Instant::now() + Duration::from_secs(60);
        loop {
            let all = self.head.get("/locations").await;
            let all = all["locations"].as_array().unwrap().clone();
            let busy = all.iter().filter(|one| one["state"] == "joined");
            let busy: Vec<_> = busy.filter(|one| one["standing"] != "live").collect();
            if busy.is_empty() {
                return;
            }
            assert!(tokio::time::Instant::now() < until, "{busy:#?}");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// A content type with entries of these names, all of them everywhere.
    async fn services(&self, names: &[&str]) -> (String, Vec<String>) {
        let body = json!({ "name": "Services", "slug": "services", "route": "services" });
        let made = self.head.owner.post("/sites/s/collections", body).await;
        let of = made.expect(201).json()["id"].as_str().unwrap().to_owned();
        let mut all = Vec::new();
        for name in names {
            all.push(self.service(&of, name).await);
        }
        self.share(&of, "type", "fixed", json!({})).await;
        (of, all)
    }

    async fn service(&self, of: &str, name: &str) -> String {
        let body = json!({ "slug": name, "data": { "title": name } });
        let path = format!("/collections/{of}/items");
        let made = self.head.owner.post(&path, body);
        made.await.expect(201).json()["id"]
            .as_str()
            .unwrap()
            .to_owned()
    }
}

fn list_of(collection: &str) -> Value {
    json!({ "id": new_id(), "kind": "collection-list", "props": {},
            "binding": { "collection": collection, "list": { "limit": 50 } },
            "children": [{ "id": new_id(), "kind": "heading", "props": { "text": "Title", "level": 3 },
                           "binding": { "collection": collection, "field": "title" }, "children": [] }] })
}

#[tokio::test(flavor = "multi_thread")]
async fn one_change_with_local_values_and_the_way_back() {
    let net = Net::new().await;
    let page = net
        .head
        .new_page("visit", vec![text("Visit us in {city}, call {phone}.")])
        .await;
    net.share(&page, "page", "fixed", json!({})).await;
    let austin = net.join("Austin", json!({})).await;
    let reno = net
        .join("Reno", json!({ "values": { "city": "Reno" } }))
        .await;

    // What is missing is named before anything goes out.
    let seen = net
        .head
        .post("/changes/check", json!({ "things": [page] }))
        .await;
    assert_eq!(seen["count"], 2);
    let of = |name: &str| {
        let all = seen["locations"].as_array().unwrap();
        all.iter().find(|one| one["name"] == name).unwrap().clone()
    };
    assert_eq!(of("Reno")["missing"], json!(["phone"]));
    assert_eq!(of("Austin")["missing"], json!([]));

    let first = net.send(&[&page]).await;
    tokio::time::timeout(Duration::from_secs(20), async {
        while austin.page("visit").is_none() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();
    let html = austin.page("visit").unwrap();
    assert!(
        html.contains("Visit us in Austin, call 555 0100."),
        "{html}"
    );
    // Without its telephone number there is no such page, instead of half a one.
    assert!(reno.page("visit").is_none());
    let filled = json!({ "locations": [{ "id": reno.id, "name": "Reno", "values": { "phone": "555 0199" } }] });
    net.head.put("/locations", filled).await;
    net.settled().await;
    assert!(reno
        .page("visit")
        .unwrap()
        .contains("Visit us in Reno, call 555 0199."));

    // Head office itself cannot put the raw text online.
    let refused = net.head.owner.publish(&format!("/pages/{page}")).await;
    assert!(
        refused.text.contains("value of a location"),
        "{}",
        refused.text
    );

    let tree = gesso_db::pages::get(&net.head.app.pool, &page).await;
    let block = tree.unwrap().unwrap().tree.children[0].id.clone();
    let words = json!([{ "op": "set", "id": block, "prop": "text", "value": "Closed in {city}." }]);
    net.head.edit(&page, words).await;
    let second = net.send(&[&page]).await;
    net.settled().await;
    assert!(austin.page("visit").unwrap().contains("Closed in Austin."));
    let changes = net.head.get("/changes").await;
    assert_eq!(changes["changes"][0]["live"], 2);

    net.head
        .post(&format!("/changes/{second}/back"), json!({}))
        .await;
    net.settled().await;
    for web in [&austin, &reno] {
        assert!(web.page("visit").unwrap().contains("Visit us in"));
    }
    net.take_back(&first).await;
    net.settled().await;
    assert!(austin.page("visit").is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_service_everywhere_except_and_a_location_that_comes_later() {
    let net = Net::new().await;
    let (of, entries) = net.services(&["laser", "facial", "massage"]).await;
    let page = net.head.new_page("offers", vec![list_of("services")]).await;
    net.share(&page, "page", "fixed", json!({})).await;
    net.head
        .put(
            "/services",
            json!({ "entries": [entries[0]], "audience": { "only": false } }),
        )
        .await;
    let austin = net.join("Austin", json!({ "groups": ["Texas"] })).await;
    let reno = net.join("Reno", json!({})).await;
    net.send(&[&of, &page]).await;
    net.settled().await;
    for web in [&austin, &reno] {
        let html = web.page("offers").unwrap();
        assert!(html.contains("laser") && html.contains("massage"), "{html}");
        assert!(web.page("services/laser").is_some());
    }

    let off = json!({ "entries": [entries[0]], "locations": [reno.id], "on": false });
    net.head.put("/services", off).await;
    net.settled().await;
    let html = reno.page("offers").unwrap();
    assert!(
        !html.contains("laser") && html.contains("massage"),
        "{html}"
    );
    let gone = reno.page("services/laser");
    assert!(gone.is_none_or(|html| html.contains("refresh")));
    let leads: Vec<(String,)> = sqlx::query_as("SELECT source FROM redirects")
        .fetch_all(&reno.app.pool)
        .await
        .unwrap();
    assert!(
        leads.iter().any(|(path,)| path.contains("services/laser")),
        "{leads:?}"
    );
    assert!(austin.page("offers").unwrap().contains("laser"));

    // Whoever comes later has it, because the rule names the exceptions.
    let waco = net.join("Waco", json!({})).await;
    net.settled().await;
    assert!(waco.page("offers").unwrap().contains("laser"));

    // Asking for it changes nothing until head office agrees.
    let ask = json!({ "kind": "on", "thing": entries[0], "reason": "We have the machine." });
    reno.post("/home/requests", ask).await;
    assert!(!reno.page("offers").unwrap().contains("laser"));
    let inbox = net.head.get("/requests").await;
    let one = &inbox["requests"][0];
    assert_eq!(
        (&one["location"], &one["state"]),
        (&json!("Reno"), &json!("open"))
    );
    let yes = json!({ "ids": [one["id"]], "yes": true, "answer": "Good luck" });
    net.head.post("/requests", yes).await;
    net.settled().await;
    assert!(reno.page("offers").unwrap().contains("laser"));
    assert!(reno.page("services/laser").unwrap().contains("laser"));

    // One that is trusted does not wait.
    let trust = json!({ "locations": [{ "id": waco.id, "name": "Waco", "trusted": true }] });
    net.head.put("/locations", trust).await;
    let off = json!({ "kind": "off", "thing": entries[2], "reason": "" });
    let done = waco.post("/home/requests", off).await;
    assert_eq!(done["done"], true);
    net.settled().await;
    assert!(!waco.page("offers").unwrap().contains("massage"));
    assert!(austin.page("offers").unwrap().contains("massage"));
    assert_eq!(
        net.head.get("/services").await["types"][0]["entries"][2]["on"],
        "110"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn what_a_location_adds_survives_changes_of_head_office() {
    let net = Net::new().await;
    let mut places = Vec::new();
    for name in ["Team", "Events", "Prices"] {
        let id = net.head.new_part(name).await;
        let rules = json!({ "blocks": ["text", "heading"] });
        net.share(&id, "part", "own", rules).await;
        places.push(id);
    }
    let blocks = vec![
        text("One"),
        part(&places[0]),
        part(&places[1]),
        part(&places[2]),
    ];
    let kept: Vec<Value> = blocks.iter().map(|block| block["id"].clone()).collect();
    let page = net.head.new_page("about", blocks).await;
    net.share(&page, "page", "fixed", json!({})).await;
    let web = net.join("Austin", json!({})).await;
    net.send(&[&page]).await;
    net.settled().await;

    for (at, place) in places.iter().enumerate() {
        web.fill(place, vec![text(&format!("Austin's own {at}"))])
            .await;
        web.owner
            .publish(&format!("/pages/{place}"))
            .await
            .expect(200);
    }
    let video = json!({ "id": new_id(), "kind": "video", "props": {}, "children": [] });
    let root = web.root(&places[0]).await;
    let patch = json!([{ "op": "insert", "parent": root, "index": 0, "node": video }]);
    let path = format!("/sites/s/pages/{}/changes", places[0]);
    let refused = web
        .owner
        .post(&path, json!({ "patch": patch, "keep": true }))
        .await;
    assert_eq!(refused.status, 409, "{}", refused.text);

    let own = |html: &str| {
        (0..3)
            .map(|at| html.find(&format!("Austin's own {at}")))
            .collect::<Vec<_>>()
    };
    let root = net.head.root(&page).await;
    for round in 1..=5 {
        let patch = match round {
            3 => json!([{ "op": "move", "id": kept[3], "parent": root, "index": 0 }]),
            _ => {
                json!([{ "op": "set", "id": kept[0], "prop": "text", "value": format!("Round {round}") }])
            }
        };
        net.head.edit(&page, patch).await;
        net.send(&[&page]).await;
        net.settled().await;
        let html = web.page("about").unwrap();
        let found = own(&html);
        assert!(found.iter().all(Option::is_some), "round {round}: {html}");
        assert_eq!(found[2] < found[0], round >= 3, "round {round}");
    }

    // Head office sees who has something there before a place goes.
    let patch = json!([{ "op": "remove", "id": kept[2] }]);
    net.head.edit(&page, patch).await;
    let seen = net
        .head
        .post("/changes/check", json!({ "things": [page] }))
        .await;
    assert_eq!(
        seen["locations"][0]["places"],
        json!(["Events"]),
        "{seen:#}"
    );
    net.send(&[&page]).await;
    net.settled().await;
    let html = web.page("about").unwrap();
    let found = own(&html);
    assert!(found[1].is_none() && found[0].is_some() && found[2].is_some());
    let page = gesso_db::pages::get(&web.app.pool, &places[1])
        .await
        .unwrap()
        .unwrap();
    let kept = serde_json::to_string(&page.tree).unwrap();
    assert!(kept.contains("Austin's own 1"), "nothing is lost");

    let added = net.head.get("/additions").await;
    assert_eq!(added["additions"].as_array().unwrap().len(), 3);
    let use_it = json!({ "location": web.id, "thing": places[0] });
    let made = net.head.post("/additions", use_it).await;
    let copy = gesso_db::pages::get(&net.head.app.pool, made["id"].as_str().unwrap()).await;
    let copy = serde_json::to_string(&copy.unwrap().unwrap().tree).unwrap();
    assert!(copy.contains("Austin's own 0"));
}

#[tokio::test(flavor = "multi_thread")]
async fn what_is_put_into_a_place_waits_for_head_office_if_it_has_to() {
    let net = Net::new().await;
    let place = net.head.new_part("News").await;
    net.share(&place, "part", "own", json!({ "approve": true }))
        .await;
    let page = net
        .head
        .new_page("", vec![text("Hello"), part(&place)])
        .await;
    net.share(&page, "page", "fixed", json!({})).await;
    let web = net.join("Austin", json!({})).await;
    net.send(&[&page]).await;
    net.settled().await;
    web.fill(&place, vec![text("We moved")]).await;
    let refused = web.owner.publish(&format!("/pages/{place}")).await;
    assert!(
        refused.text.contains("Head office reads this"),
        "{}",
        refused.text
    );
    // Neither does it get past head office in a release of the location.
    let release = json!({ "name": "Spring" });
    let release = web.owner.post("/sites/s/releases", release).await;
    let release = release.expect(201).json()["id"].clone();
    let release = format!("/releases/{}", release.as_str().unwrap());
    let into = json!({ "drafts": [place] });
    let into = web.owner.post(&format!("{release}/entries"), into).await;
    assert!(into.status.is_success(), "{}", into.text);
    let check = web.owner.post(&format!("{release}/check"), json!({})).await;
    let problems = check.expect(200).json()["problems"].to_string();
    assert!(problems.contains("Head office reads this"), "{problems}");
    web.owner.delete(&release).await;
    let ask = json!({ "kind": "content", "thing": place, "reason": "" });
    web.post("/home/requests", ask).await;
    let inbox = net.head.get("/requests").await;
    assert!(inbox["requests"][0]["says"]
        .as_str()
        .unwrap()
        .contains("We moved"));
    let yes = json!({ "ids": [inbox["requests"][0]["id"]], "yes": true });
    net.head.post("/requests", yes).await;
    tokio::time::timeout(Duration::from_secs(20), async {
        while !web.page("").is_some_and(|html| html.contains("We moved")) {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn fixed_free_and_an_own_version() {
    let net = Net::new().await;
    let fixed = net.head.new_page("rules", vec![text("The rules")]).await;
    let free = net.head.new_page("hello", vec![text("Hello")]).await;
    net.share(&fixed, "page", "fixed", json!({})).await;
    net.share(&free, "page", "free", json!({})).await;
    let web = net.join("Austin", json!({})).await;
    net.send(&[&fixed, &free]).await;
    net.settled().await;

    let root = web.root(&fixed).await;
    let patch = json!([{ "op": "insert", "parent": root, "index": 0, "node": text("Mine") }]);
    for (page, status) in [(&fixed, 409), (&free, 201)] {
        let mut patch = patch.clone();
        patch[0]["parent"] = json!(web.root(page).await);
        let body = json!({ "patch": patch, "keep": true });
        let path = format!("/sites/s/pages/{page}/changes");
        web.owner.post(&path, body).await.expect(status);
    }
    web.owner
        .delete(&format!("/pages/{free}"))
        .await
        .expect(409);
    web.owner
        .publish(&format!("/pages/{free}"))
        .await
        .expect(200);

    let change = |words: &str| {
        let words = words.to_owned();
        let (net, free) = (&net, &free);
        async move {
            let tree = gesso_db::pages::get(&net.head.app.pool, free)
                .await
                .unwrap()
                .unwrap();
            let id = &tree.tree.children[0].id;
            let set = json!([{ "op": "set", "id": id, "prop": "text", "value": words }]);
            net.head.edit(free, set).await;
        }
    };
    change("Hello again").await;
    let until = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        let seen = net
            .head
            .post("/changes/check", json!({ "things": [free] }))
            .await;
        if seen["locations"][0]["own"] == json!([free]) {
            break;
        }
        assert!(tokio::time::Instant::now() < until, "{seen:#}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    net.send(&[&free]).await;
    net.settled().await;
    let html = web.page("hello").unwrap();
    assert!(
        html.contains("Mine") && !html.contains("Hello again"),
        "{html}"
    );
    let body = json!({ "things": [free], "replaces": [free] });
    net.head.post("/changes", body).await;
    net.settled().await;
    let html = web.page("hello").unwrap();
    assert!(
        !html.contains("Mine") && html.contains("Hello again"),
        "{html}"
    );

    // Leaving: everything stays, and is its own.
    web.owner.delete("/sites/s/brand/home").await.expect(200);
    assert!(web.page("rules").is_some());
    let patch = json!([{ "op": "insert", "parent": root, "index": 0, "node": text("Mine") }]);
    web.edit(&fixed, patch).await;
    web.owner
        .publish(&format!("/pages/{fixed}"))
        .await
        .expect(200);
    assert!(web.page("rules").unwrap().contains("Mine"));
    let all = net.head.get("/locations").await;
    assert_eq!(all["locations"][0]["state"], "left");
}

#[tokio::test(flavor = "multi_thread")]
async fn one_location_cannot_speak_for_another_and_an_invitation_counts_once() {
    let net = Net::new().await;
    let (_, invitation) = net.invite("Austin", json!({})).await;
    let web = Web::new(net.dir.path(), "austin").await;
    web.post("/home", json!({ "invitation": invitation })).await;
    let other = Web::new(net.dir.path(), "other").await;
    let again = other
        .owner
        .post("/sites/s/brand/home", json!({ "invitation": invitation }))
        .await
        .expect(422);
    assert_eq!(again.json()["field"], "invitation");

    for path in [
        "ask", "objects", "file", "tell", "request", "values", "leave",
    ] {
        for token in ["", "Bearer ", "Bearer nonsense"] {
            let reply = knock(&net.head, path, token).await;
            assert!([403, 422, 400].contains(&reply), "{path}: {reply}");
        }
    }
    assert_eq!(
        net.head.get("/locations").await["locations"][0]["state"],
        "joined"
    );

    // News from somebody without the key, and old ones, make nobody ask.
    let brand: String = sqlx::query_scalar("SELECT brand_id FROM brand_homes")
        .fetch_one(&web.app.pool)
        .await
        .unwrap();
    let location: String = sqlx::query_scalar("SELECT location_id FROM brand_homes")
        .fetch_one(&web.app.pool)
        .await
        .unwrap();
    let (_, secret) = sign::new_keys().unwrap();
    let at = gesso_db::now_ms();
    let signature = sign::sign(
        &secret,
        sign::Says::News,
        &format!("{brand}\n{location}\n{at}"),
    );
    let body = json!({ "brand": brand, "location": location, "at": at, "signature": signature });
    let reply = web.owner.call(Method::POST, "/api/brand/news", body).await;
    assert_eq!(reply.status, 404, "{}", reply.text);
}

#[tokio::test]
async fn an_invitation_counts_for_seven_days() {
    const DAY: i64 = 86_400_000;
    let net = Net::new().await;
    let before = gesso_db::now_ms();
    let (id, invitation) = net.invite("Austin", json!({})).await;
    let until: i64 = sqlx::query_scalar("SELECT code_until FROM brand_locations WHERE id = ?")
        .bind(&id)
        .fetch_one(&net.head.app.pool)
        .await
        .unwrap();
    assert!((before + 7 * DAY..=gesso_db::now_ms() + 7 * DAY).contains(&until));

    // The same invitation, seven days later.
    sqlx::query("UPDATE brand_locations SET code_until = code_until - ? WHERE id = ?")
        .bind(7 * DAY)
        .bind(&id)
        .execute(&net.head.app.pool)
        .await
        .unwrap();
    let web = Web::new(net.dir.path(), "austin").await;
    let late = web
        .owner
        .post(
            "/sites/s/brand/home",
            json!({ "invitation": invitation.clone() }),
        )
        .await
        .expect(422);
    assert_eq!(late.json()["field"], "invitation");
    assert_eq!(
        net.head.get("/locations").await["locations"][0]["state"],
        "invited"
    );

    // Only the time was wrong with it.
    sqlx::query("UPDATE brand_locations SET code_until = ? WHERE id = ?")
        .bind(until)
        .bind(&id)
        .execute(&net.head.app.pool)
        .await
        .unwrap();
    web.post("/home", json!({ "invitation": invitation })).await;
}

/// Posts to the public addresses of head office, with a header of one's own.
async fn knock(web: &Web, path: &str, token: &str) -> u16 {
    let body = match path {
        "ask" => {
            json!({ "ask": "x", "address": "http://127.0.0.1:1", "version": "1", "zone": "UTC",
                                 "seen": 0, "hasNews": 0, "report": {} })
        }
        "objects" => json!({ "hashes": [] }),
        "file" => json!({ "id": "x", "of": "y" }),
        "tell" => json!({ "hasNews": 0, "report": {} }),
        "request" => json!({ "kind": "on", "thing": new_id() }),
        "values" => json!({ "values": {} }),
        _ => json!({}),
    };
    let request = axum::http::Request::post(format!("/api/brand/{path}"))
        .header("authorization", token)
        .header("content-type", "application/json")
        .body(axum::body::Body::from(body.to_string()))
        .unwrap();
    web.app.send(request).await.status.as_u16()
}

/// A location that cannot take over what head office sends says so there.
#[tokio::test(flavor = "multi_thread")]
async fn head_office_hears_why_a_location_stays_behind() {
    let net = Net::new().await;
    let page = net.head.new_page("visit", vec![text("Hello")]).await;
    net.share(&page, "page", "fixed", json!({})).await;
    let web = net.join("Austin", json!({})).await;
    net.send(&[&page]).await;
    net.settled().await;
    // Nothing more can be written down there, as with a full disk.
    let run = |sql: &'static str| sqlx::query(sql).execute(&web.app.pool);
    run(
        "CREATE TRIGGER full BEFORE INSERT ON brand_objects BEGIN SELECT RAISE(ABORT, 'full'); END",
    )
    .await
    .unwrap();
    net.head.edit(&page, json!([{ "op": "insert", "parent": net.head.root(&page).await, "index": 0, "node": text("New") }])).await;
    net.send(&[&page]).await;
    let until = tokio::time::Instant::now() + Duration::from_secs(30);
    let said = loop {
        let one = net.head.get("/locations").await["locations"][0].clone();
        if one["standing"] == "trouble" || tokio::time::Instant::now() > until {
            break one;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    let why = said["trouble"].as_str().unwrap_or_default();
    assert!(!why.is_empty(), "{said:#}");
    let changes = net.head.get("/changes").await;
    let [new, old] = [0, 1].map(|at| changes["changes"][at].clone());
    assert_eq!(new["open"][0]["why"], "trouble", "{new:#}");
    assert_eq!(old["live"], 1, "what arrived before is still there");

    run("DROP TRIGGER full").await.unwrap();
    web.post("/home/check", json!({ "take": false })).await;
    net.settled().await;
    assert!(web.page("visit").unwrap().contains("New"));
}

/// A list that is not from this head office, not for this location, or old.
#[tokio::test(flavor = "multi_thread")]
async fn a_replaced_head_office_and_old_lists_change_nothing() {
    use super::take::read_for_test as read;
    let net = Net::new().await;
    let page = net.head.new_page("rules", vec![text("The rules")]).await;
    net.share(&page, "page", "fixed", json!({})).await;
    let web = net.join("Austin", json!({})).await;
    net.send(&[&page]).await;
    net.settled().await;
    let mut conn = web.app.pool.acquire().await.unwrap();
    let home = gesso_db::brand::home::get_in(&mut conn, SITE)
        .await
        .unwrap()
        .unwrap();
    drop(conn);
    let sealed: String = sqlx::query_scalar("SELECT sealed_key FROM brand_offices")
        .fetch_one(&net.head.app.pool)
        .await
        .unwrap();
    let key = super::unseal(net.head.app.state.secret.as_ref(), &home.brand_id, &sealed).unwrap();
    let good: Value = serde_json::from_str(home.list_json.as_ref().unwrap()).unwrap();
    let with = |key: &str, change: &dyn Fn(&mut Value)| {
        let mut list = good.clone();
        list["seq"] = json!(home.seq + 1);
        list["ask"] = json!("question");
        change(&mut list);
        let text = list.to_string();
        let signature = sign::sign(key, sign::Says::List, &text);
        let answer = json!({ "list": text, "signature": signature }).to_string();
        read(&home, "question", answer.as_bytes())
            .map(drop)
            .map_err(|why| why.text())
    };
    assert_eq!(with(&key, &|_| {}), Ok(()));
    let (_, other) = sign::new_keys().unwrap();
    type Change<'a> = &'a dyn Fn(&mut Value);
    let refused: [(&str, &str, Change); 6] = [
        ("another key", &other, &|_| {}),
        ("an old list", &key, &|list| list["seq"] = json!(home.seq)),
        ("another question", &key, &|list| {
            list["ask"] = json!("other")
        }),
        ("another location", &key, &|list| {
            list["location"] = json!(new_id())
        }),
        ("another brand", &key, &|list| {
            list["brand"] = json!(new_id())
        }),
        ("a newer format", &key, &|list| list["gesso"] = json!(99)),
    ];
    for (what, key, change) in refused {
        assert!(with(key, change).is_err(), "{what}");
    }

    // Something that no editor would store: a script, by whatever name.
    let body: String =
        sqlx::query_scalar("SELECT body FROM brand_objects WHERE body LIKE '%The rules%'")
            .fetch_one(&web.app.pool)
            .await
            .unwrap();
    let mut conn = web.app.pool.acquire().await.unwrap();
    for (from, to) in [
        ("\"kind\":\"text\"", "\"kind\":\"script\""),
        ("The rules", "<script>alert(1)</script>"),
        (
            "\"props\":{\"text\"",
            "\"props\":{\"onclick\":\"alert(1)\",\"text\"",
        ),
    ] {
        let bad = body.replace(from, to);
        assert_ne!(bad, body);
        let written = serde_json::from_str(&bad).unwrap();
        gesso_db::brand::home::applying_in(&mut conn, SITE, true)
            .await
            .unwrap();
        let stored = super::thing::store_in(&mut conn, SITE, written, true).await;
        gesso_db::brand::home::applying_in(&mut conn, SITE, false)
            .await
            .unwrap();
        if stored.is_ok() {
            // Text stays text.
            let page = gesso_db::pages::get_in(&mut conn, &page)
                .await
                .unwrap()
                .unwrap();
            let site = crate::publish::PublishRequest {
                out: &web.dir_out(),
                site: None,
                base_url: None,
                default_url: None,
                pretty: false,
                protected: vec![],
                media_dir: None,
                incremental: false,
                max_bytes: None,
            };
            drop(page);
            gesso_db::brand::home::applying_in(&mut conn, SITE, true)
                .await
                .unwrap();
            super::thing::put_online(
                &mut conn,
                &gesso_core::content::Target::page(home_page(&bad)),
            )
            .await
            .unwrap();
            gesso_db::brand::home::applying_in(&mut conn, SITE, false)
                .await
                .unwrap();
            crate::publish::publish_site(&web.app.pool, site)
                .await
                .unwrap();
            let html = std::fs::read_to_string(web.dir_out().join("rules/index.html")).unwrap();
            assert!(
                !html.contains("alert(1)</script>") && !html.contains("onclick"),
                "{html}"
            );
        }
    }
}

fn home_page(written: &str) -> String {
    let written: Value = serde_json::from_str(written).unwrap();
    written["id"].as_str().unwrap().to_owned()
}

impl Web {
    fn dir_out(&self) -> std::path::PathBuf {
        self.app.state.config.data_dir.join("checked")
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_goes_to_a_few_first_and_a_time_is_kept() {
    let net = Net::new().await;
    let page = net.head.new_page("sale", vec![text("Old")]).await;
    net.share(&page, "page", "fixed", json!({})).await;
    let austin = net.join("Austin", json!({ "groups": ["Texas"] })).await;
    let reno = net.join("Reno", json!({})).await;
    net.send(&[&page]).await;
    net.settled().await;
    let tree = gesso_db::pages::get(&net.head.app.pool, &page).await;
    let block = tree.unwrap().unwrap().tree.children[0].id.clone();
    let say = |words: &'static str| {
        let set = json!([{ "op": "set", "id": block, "prop": "text", "value": words }]);
        net.head.edit(&page, set)
    };
    say("New").await;
    let groups = net.head.get("/locations").await["groups"].clone();
    let texas = json!({ "only": true, "groups": [groups[0]["id"]] });
    let few = json!({ "things": [page], "reach": texas });
    let seen = net.head.post("/changes/check", few.clone()).await;
    assert_eq!(seen["count"], 1);
    let sent = net.head.post("/changes", few).await;
    net.settled().await;
    assert!(austin.page("sale").unwrap().contains("New"));
    assert!(reno.page("sale").unwrap().contains("Old"));
    let path = format!("/changes/{}/reach", sent["id"].as_str().unwrap());
    let all = json!({ "reach": { "only": false } });
    net.head.put(&path, all).await;
    net.settled().await;
    assert!(reno.page("sale").unwrap().contains("New"));

    // One that has not begun yet, and one that is over, change nothing.
    for (words, starts, ends) in [
        ("Later", json!("2099-01-01T08:00"), json!(null)),
        ("Over", json!("2020-01-01T08:00"), json!("2020-01-02T08:00")),
    ] {
        say(words).await;
        let timed = json!({ "things": [page], "starts": starts, "ends": ends });
        net.head.post("/changes", timed).await;
        net.settled().await;
        for web in [&austin, &reno] {
            assert!(web.page("sale").unwrap().contains("New"), "{words}");
        }
    }
    say("Now").await;
    let timed =
        json!({ "things": [page], "starts": "2020-01-01T08:00", "ends": "2099-01-02T08:00" });
    net.head.post("/changes", timed).await;
    net.settled().await;
    assert!(reno.page("sale").unwrap().contains("Now"));
    let changes = net.head.get("/changes").await;
    let waits = &changes["changes"][2]["open"];
    assert_eq!(waits[0]["why"], "starts", "{changes:#}");
}

/// Groups, services, places and the way back, all at once.
#[tokio::test(flavor = "multi_thread")]
async fn everything_together_leaves_no_dead_link_and_loses_nothing() {
    let net = Net::new().await;
    let (of, entries) = net.services(&["laser", "facial", "massage"]).await;
    let place = net.head.new_part("From here").await;
    net.share(&place, "part", "own", json!({})).await;
    let link = json!({ "id": new_id(), "kind": "text", "children": [],
        "props": { "text": "Ask for [our laser](/services/laser/) in {city}." } });
    let page = net
        .head
        .new_page("offers", vec![list_of("services"), link, part(&place)])
        .await;
    net.share(&page, "page", "fixed", json!({})).await;
    let austin = net.join("Austin", json!({ "groups": ["Texas"] })).await;
    let reno = net.join("Reno", json!({})).await;
    net.send(&[&of, &page]).await;
    net.settled().await;
    for (web, name) in [(&austin, "Austin"), (&reno, "Reno")] {
        web.fill(&place, vec![text(&format!("Only at {name}"))])
            .await;
        let path = format!("/pages/{place}");
        web.owner.publish(&path).await.expect(200);
    }
    let groups = net.head.get("/locations").await["groups"].clone();
    let except = json!({ "only": false, "groups": [groups[0]["id"]] });
    let off = json!({ "entries": [entries[0]], "audience": except });
    net.head.put("/services", off).await;
    net.settled().await;
    let html = austin.page("offers").unwrap();
    assert!(
        !html.contains(">laser<") && html.contains("Only at Austin"),
        "{html}"
    );
    // The address of the service leads to what is there, so its link is no dead end.
    let there = austin.page("services/laser");
    let leads = there.is_some_and(|html| html.contains("refresh"));
    assert!(leads || !html.contains("/services/laser"), "{html}");
    assert!(reno.page("offers").unwrap().contains("/services/laser"));

    let changes = net.head.get("/changes").await;
    let last = changes["changes"][0]["id"].as_str().unwrap().to_owned();
    net.head
        .post(&format!("/changes/{last}/back"), json!({}))
        .await;
    net.settled().await;
    let html = austin.page("offers").unwrap();
    assert!(
        html.contains(">laser<") && html.contains("Only at Austin"),
        "{html}"
    );
    assert!(austin.page("services/laser").unwrap().contains("laser"));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_empty_folder_becomes_a_location() {
    let net = Net::new().await;
    let page = net.head.new_page("visit", vec![text("In {city}")]).await;
    net.share(&page, "page", "fixed", json!({})).await;
    net.send(&[&page]).await;
    let (_, invitation) = net.invite("Austin", json!({})).await;
    let dir = net.dir.path().join("austin");
    std::fs::create_dir_all(&dir).unwrap();
    let url = format!("sqlite://{}?mode=rwc", dir.join("gesso.db").display());
    let mut config = crate::config::test_config();
    config.database_url = Some(url.clone());
    config.data_dir = dir;
    let args = || super::join::JoinArgs {
        invitation: invitation.clone(),
        name: None,
        brand_local: true,
    };
    // Somebody who forgot that head office is in a private network reads a
    // command that this program takes.
    let mut far = args();
    far.brand_local = false;
    let said = super::join::run_cli(&mut config, far).await.unwrap_err();
    let said = said.to_string();
    let (_, words) = said.split_once("Here: ").expect(&said);
    let command = words.split_once(',').expect(&said).0;
    use clap::Parser as _;
    crate::config::Config::try_parse_from(command.split(' ')).expect(command);
    super::join::run_cli(&mut config, args()).await.unwrap();
    let pool = gesso_db::connect(&url).await.unwrap();
    let sites = gesso_db::sites::list(&pool).await.unwrap();
    assert_eq!((sites.len(), &*sites[0].name), (1, "Austin"));
    let mut conn = pool.acquire().await.unwrap();
    let home = gesso_db::brand::home::get_in(&mut conn, &sites[0].id).await;
    assert_eq!(home.unwrap().unwrap().name, "Glow");
    drop(conn);
    pool.close().await;
    // A second time says what is wrong, and changes nothing.
    let again = super::join::run_cli(&mut config, args()).await;
    let said = again.unwrap_err().to_string();
    assert!(said.contains("belongs to a head office already"), "{said}");
}

#[tokio::test(flavor = "multi_thread")]
async fn who_may_do_what_on_both_sides() {
    let net = Net::new().await;
    let page = net.head.new_page("visit", vec![text("Hello")]).await;
    let web = net.join("Austin", json!({})).await;
    let (id, of) = (&web.id, &page);
    let office = [
        ("PUT", "/office".to_owned(), json!({ "name": "Mine" })),
        ("PUT", "/locations".into(), json!({ "locations": [] })),
        ("DELETE", format!("/locations/{id}"), json!({})),
        ("POST", format!("/locations/{id}/invite"), json!({})),
        (
            "PUT",
            format!("/shared/{of}"),
            json!({ "kind": "page", "sharing": "free", "rules": {} }),
        ),
        ("POST", "/changes".into(), json!({ "things": [of] })),
        ("PUT", "/services".into(), json!({ "entries": [] })),
        (
            "POST",
            "/requests".into(),
            json!({ "ids": [], "agree": true }),
        ),
    ];
    let home = [
        ("POST", "/home/check".to_owned(), json!({ "take": true })),
        ("POST", "/home/back".into(), json!({})),
        (
            "PUT",
            "/home/values".into(),
            json!({ "values": { "city": "Reno" } }),
        ),
        (
            "POST",
            format!("/home/things/{of}"),
            json!({ "to": "theirs" }),
        ),
        ("DELETE", "/home".into(), json!({})),
    ];
    let ways = [
        (&net.head, &office[..], ["viewer", "editor"]),
        // Whoever puts pages online may take those of head office over.
        (&web, &home[..], ["viewer", "contributor"]),
    ];
    for (site, ways, roles) in ways {
        for role in roles {
            let person = site.app.person(role, role).await;
            for (method, path, body) in ways {
                let path = format!("/sites/s/brand{path}");
                let method = Method::from_bytes(method.as_bytes()).unwrap();
                let reply = person.call(method, &path, body.clone()).await;
                assert_eq!(reply.status, 403, "{role} {path}: {}", reply.text);
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_with_a_day_waits_for_it_after_the_answer() {
    let net = Net::new().await;
    let (of, entries) = net.services(&["laser", "facial"]).await;
    let web = net.join("Austin", json!({})).await;
    net.send(&[&of]).await;
    net.settled().await;
    let there = |web: &Web| {
        let page = web.page("services/laser");
        page.is_some_and(|html| !html.contains("refresh"))
    };
    let ask = json!({ "kind": "off", "thing": entries[0], "reason": "", "day": "2099-01-01" });
    web.post("/home/requests", ask).await;
    let inbox = net.head.get("/requests").await;
    let yes = json!({ "ids": [inbox["requests"][0]["id"]], "yes": true });
    net.head.post("/requests", yes).await;
    net.settled().await;
    assert!(there(&web), "its day has not come");
    sqlx::query("UPDATE brand_requests SET due_at = 1")
        .execute(&net.head.app.pool)
        .await
        .unwrap();
    // Whatever wakes the server up. By itself it wakes up on that day.
    net.send(&[&of]).await;
    let until = tokio::time::Instant::now() + Duration::from_secs(30);
    while there(&web) {
        assert!(tokio::time::Instant::now() < until);
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_travels_with_its_translation_and_goes_back_with_it() {
    let net = Net::new().await;
    let speak = json!({ "languages": ["es"] });
    net.head.owner.patch("/sites/s", speak).await.expect(200);
    let words = text("Visit us in {city}");
    let block = words["id"].as_str().unwrap().to_owned();
    let page = net.head.new_page("visit", vec![words]).await;
    let say = |words: &'static str| {
        let mut texts = json!({ "$title": { "text": "Visita" } });
        texts[format!("{block}.text")] = json!({ "text": words });
        let path = format!("/pages/{page}/languages/es");
        let owner = &net.head.owner;
        async move { owner.post(&path, json!({ "texts": texts })).await }
    };
    let made = say("Ven a {city}").await.expect(201).json();
    let own = made["own"]["id"].as_str().unwrap().to_owned();
    net.share(&page, "page", "fixed", json!({})).await;
    let web = net.join("Austin", json!({})).await;
    net.send(&[&page]).await;
    net.settled().await;
    let spanish = |web: &Web| web.page("es/visita").unwrap_or_default();
    assert!(web.page("visit").unwrap().contains("Visit us in Austin"));
    assert!(spanish(&web).contains("Ven a Austin"), "{}", spanish(&web));

    let patch = json!([{ "op": "set", "id": block, "prop": "text", "value": "Ven hoy a {city}" }]);
    net.head.edit(&own, patch).await;
    let news = net.head.get("/shared").await;
    assert!(news.to_string().contains("changed"), "{news:#}");
    let sent = net.send(&[&own]).await;
    net.settled().await;
    assert!(spanish(&web).contains("Ven hoy a Austin"));
    let path = format!("/changes/{sent}/back");
    net.head.post(&path, json!({})).await;
    net.settled().await;
    assert!(spanish(&web).contains("Ven a Austin"));
    assert!(web.page("visit").unwrap().contains("Visit us in Austin"));

    // It is where its original is, and goes with it.
    let stop = json!({ "kind": "page", "sharing": null });
    net.head.put(&format!("/shared/{page}"), stop).await;
    net.settled().await;
    let there = |slug: &str| web.page(slug).is_some_and(|html| !html.contains("refresh"));
    assert!(!there("visit") && !there("es/visita"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_service_is_switched_off_in_every_language() {
    let net = Net::new().await;
    let speak = json!({ "languages": ["es"] });
    net.head.owner.patch("/sites/s", speak).await.expect(200);
    let (of, entries) = net.services(&["laser"]).await;
    let texts = json!({ "title": { "text": "Depilacion" } });
    let path = format!("/items/{}/languages/es", entries[0]);
    let made = net.head.owner.post(&path, json!({ "texts": texts })).await;
    let made = made.expect(201).json();
    let own = made["own"]["path"]
        .as_str()
        .unwrap()
        .trim_matches('/')
        .to_owned();
    let web = net.join("Austin", json!({})).await;
    net.send(&[&of]).await;
    net.settled().await;
    let there = |slug: &str| web.page(slug).is_some_and(|html| !html.contains("refresh"));
    assert!(there("services/laser") && there(&own), "{own}");
    let site = net.head.get("/locations").await["locations"][0]["id"].clone();
    for on in [false, true] {
        let body = json!({ "entries": [entries[0]], "locations": [site], "on": on });
        net.head.put("/services", body).await;
        net.settled().await;
        assert_eq!((there("services/laser"), there(&own)), (on, on));
    }
}

/// Both add-ons at once: head office has its locations on its own website, and
/// sends that content type with its layout to the websites of the network.
#[tokio::test(flavor = "multi_thread")]
async fn locations_on_one_website_travel_through_the_network() {
    let net = Net::new().await;
    let head = &net.head.owner;
    let on = "/sites/s/extensions/locations/install";
    head.post(on, json!({})).await.expect(201);
    head.post("/sites/s/locations/setup", json!({}))
        .await
        .expect(200);
    let seen = head.get("/sites/s/locations").await.expect(200).json();
    let of = seen["collection"]["id"].as_str().unwrap().to_owned();
    let lists = seen["lists"].as_array().unwrap();
    let services = lists.iter().find(|list| list["slug"] == "services");
    let services = services.unwrap()["collection"].as_str().unwrap().to_owned();
    let entry = |of: String, slug: &str, data: Value| {
        let body = json!({ "slug": slug, "data": data });
        async move {
            let made = head.post(&format!("/collections/{of}/items"), body).await;
            let id = made.expect(201).json()["id"].as_str().unwrap().to_owned();
            head.publish(&format!("/items/{id}")).await.expect(200);
            id
        }
    };
    let shop = json!({ "name": "Corner shop", "town": "Waco", "phone": "555 0177" });
    let shop = entry(of.clone(), "corner", shop).await;
    let laser = json!({ "name": "Laser", "price": "$90" });
    let laser = entry(services.clone(), "laser", laser).await;
    let path = format!("/collections/{of}/templates");
    let made = head.post(&path, json!({})).await.expect(201).json();
    let layout = made["id"].as_str().unwrap().to_owned();
    // {phone} is a value of a website as well. Here it is that of the shop.
    let says = text("We are in {town}, call {phone}.");
    net.head.fill(&layout, vec![says]).await;
    head.publish(&format!("/pages/{layout}")).await.expect(200);
    let here = net.head.page("locations/corner").unwrap();
    assert!(here.contains("We are in Waco, call 555 0177."), "{here}");
    let free = json!({ "fields": ["phone", "parts"] });
    net.share(&of, "type", "fixed", free).await;
    net.share(&services, "type", "fixed", json!({})).await;
    net.share(&layout, "layout", "fixed", json!({})).await;

    let own = json!({ "values": { "city": "Austin" } });
    let web = net.join("Austin", own).await;
    let body = json!({ "things": [of, services, layout] });
    let seen = net.head.post("/changes/check", body).await;
    assert_eq!(seen["unknown"], json!([]), "{seen:#}");
    assert_eq!(seen["locations"][0]["missing"], json!([]), "{seen:#}");
    net.send(&[&of, &services, &layout]).await;
    net.settled().await;
    let html = web.page("locations/corner").unwrap();
    assert!(html.contains("We are in Waco, call 555 0177."), "{html}");
    let there = web.owner.get("/sites/s/locations").await.expect(200).json();
    assert_eq!(there["on"], json!(true));
    assert_eq!(there["collection"]["id"], json!(of));
    assert!(there["lists"].to_string().contains(&services));

    // Nobody is offered to write an entry that would be refused.
    let types = web.owner.get("/sites/s/collections").await.expect(200);
    let types = types.json()["collections"].clone();
    let one = (types.as_array().unwrap().iter()).find(|one| one["id"] == services.as_str());
    assert_eq!(one.unwrap()["adds"], json!(false));
    let one = web.owner.get(&format!("/collections/{services}")).await;
    assert_eq!(one.expect(200).json()["adds"], json!(false));

    // What head office keeps as it is stays so in the add-on too.
    let at = |rest: &str| format!("/sites/s/locations{rest}");
    let cells = |more: Value| {
        let mut body = json!({ "locations": [shop], "entries": [laser] });
        body.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        body
    };
    let owner = &web.owner;
    for more in [
        json!({ "offered": false }),
        json!({ "price": "$1" }),
        json!({ "offered": true, "from_day": "2099-01-01" }),
    ] {
        let reply = owner.put(&at("/services"), cells(more)).await;
        assert_eq!(reply.status, 409, "{}", reply.text);
        assert!(reply.text.contains("head_office"), "{}", reply.text);
    }
    let nobody = json!({ "where": { "how": "only" } });
    let path = at(&format!("/services/{laser}"));
    owner.put(&path, nobody).await.expect(409);
    let change = |act: Value| json!({ "title": "Mine", "act": act, "where": { "how": "all" } });
    let refused = [
        json!({ "does": "field", "field": "town", "value": "Reno", "mode": "replace" }),
        json!({ "does": "price", "entry": laser, "price": "$1", "mode": "replace" }),
    ];
    for act in refused {
        let reply = owner.post(&at("/changes"), change(act)).await;
        assert_eq!(reply.status, 409, "{}", reply.text);
    }
    let phone =
        json!({ "does": "field", "field": "phone", "value": "555 0100", "mode": "replace" });
    let made = owner.post(&at("/changes"), change(phone)).await;
    made.expect(201);
    net.settled().await;
    let until = tokio::time::Instant::now() + Duration::from_secs(20);
    while !web
        .page("locations/corner")
        .unwrap()
        .contains("call 555 0100.")
    {
        assert!(tokio::time::Instant::now() < until);
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    // Whoever writes for one shop writes what is free there, and neither for
    // head office nor for the website.
    let place = json!([{ "kind": "item", "collection": of, "id": shop }]);
    let holds = json!(["edit", "publish"]);
    let ann = web.app.with_role("ann", holds, Some(place)).await;
    let path = format!("/items/{shop}");
    let set = |set: Value| {
        let (path, ann) = (&path, &ann);
        async move {
            let now = ann.get(path).await.expect(200).json();
            let body = json!({ "set": set, "base": now["revision"] });
            ann.patch(path, body).await
        }
    };
    set(json!({ "town": "Reno" })).await.expect(409);
    let says = json!({ "added": [{ "id": new_id(), "at": new_id(), "text": "Our own news" }] });
    set(json!({ "parts": says })).await.expect(200);
    let cells = cells(json!({ "price": "$1" }));
    ann.put(&at("/services"), cells).await.expect(409);
    let all = json!({ "does": "field", "field": "phone", "value": "1" });
    let reply = ann.post(&at("/changes"), change(all)).await;
    assert_eq!(reply.status, 403, "{}", reply.text);
    for (path, body) in [
        ("/home/check", json!({ "take": true })),
        ("/home/back", json!({})),
        (
            "/home/requests",
            json!({ "kind": "off", "thing": laser, "reason": "" }),
        ),
    ] {
        let reply = ann.post(&format!("/sites/s/brand{path}"), body).await;
        assert_eq!(reply.status, 403, "{path}: {}", reply.text);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_name_in_braces_means_one_thing_on_a_website() {
    let net = Net::new().await;
    let _austin = net.join("Austin", json!({})).await;
    let head = &net.head.owner;
    let on = "/sites/s/extensions/locations/install";
    head.post(on, json!({})).await.expect(201);
    let setup = "/sites/s/locations/setup";
    head.post(setup, json!({})).await.expect(200);
    let seen = head.get("/sites/s/locations").await.expect(200).json();
    let of = seen["collection"]["id"].as_str().unwrap().to_owned();
    let path = format!("/collections/{of}/templates");
    let made = head.post(&path, json!({})).await.expect(201).json();
    let layout = made["id"].as_str().unwrap().to_owned();
    net.head.fill(&layout, vec![text("Call {phone}.")]).await;

    // Austin has a telephone number already, so the name is taken.
    let reply = head.publish(&format!("/pages/{layout}")).await;
    assert_eq!(reply.status, 409, "{}", reply.text);
    assert!(reply.text.contains("the same name"), "{}", reply.text);
    let office = |keys: Value| json!({ "name": "Glow", "ownUpdates": true, "keys": keys });
    net.head.put("/office", office(json!(["city"]))).await;
    head.publish(&format!("/pages/{layout}")).await.expect(200);
    let again = office(json!(["city", "phone"]));
    let reply = head.put("/sites/s/brand/office", again).await;
    assert_eq!(reply.status, 422, "{}", reply.text);
}
