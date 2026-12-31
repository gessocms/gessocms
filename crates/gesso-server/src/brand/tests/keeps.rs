//! What a location has written stays with it, whatever head office shares, and
//! what head office shares again arrives again.

use super::{list_of, part, text, Net, Web, SITE};
use serde_json::{json, Value};

impl Web {
    async fn blocks(&self, page: &str) -> Vec<Value> {
        let page = gesso_db::pages::get(&self.app.pool, page).await;
        let tree = page.unwrap().unwrap().tree;
        let children = tree.children.iter();
        children
            .map(|node| serde_json::to_value(node).unwrap())
            .collect()
    }

    /// Write something else into the first block of a page.
    async fn say(&self, page: &str, words: &str) {
        let id = self.blocks(page).await[0]["id"].clone();
        assert!(id.is_string(), "{:#?}", self.blocks(page).await);
        let set = json!([{ "op": "set", "id": id, "prop": "text", "value": words }]);
        self.edit(page, set).await;
    }

    async fn online(&self, page: &str) {
        let done = self.owner.publish(&format!("/pages/{page}")).await;
        done.expect(200);
    }

    async fn field(&self, of: &str, key: &str, name: &str) {
        let body = json!({ "key": key, "name": name, "type": "text" });
        let path = format!("/collections/{of}/fields");
        self.owner.post(&path, body).await.expect(201);
    }

    async fn set(&self, entry: &str, data: Value) {
        let path = format!("/items/{entry}");
        let item = self.owner.get(&path).await.expect(200).json();
        let body = json!({ "set": data, "base": item["revision"] });
        self.owner.patch(&path, body).await.expect(200);
        self.owner.publish(&path).await.expect(200);
    }

    async fn thing(&self, id: &str) -> Value {
        let home = self.get("").await["home"].clone();
        let things = home["things"].as_array().unwrap().clone();
        let found = things.into_iter().find(|one| one["id"] == id);
        found.unwrap_or(Value::Null)
    }
}

impl Net {
    /// Until head office knows that a location has something of its own there.
    async fn heard_of(&self, thing: &str, names: Value) {
        let until = tokio::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            let all = self.head.get("/shared").await["shared"].clone();
            let one = all
                .as_array()
                .unwrap()
                .iter()
                .find(|one| one["id"] == thing);
            if one.unwrap()["own"] == names {
                return;
            }
            assert!(tokio::time::Instant::now() < until, "{one:#?}");
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn what_was_taken_back_can_be_sent_and_changed_again() {
    let net = Net::new().await;
    let (of, entries) = net.services(&["laser"]).await;
    let shared = net.head.new_part("Opening").await;
    net.head.fill(&shared, vec![text("Every day")]).await;
    net.share(&shared, "part", "fixed", json!({})).await;
    let made = format!("/collections/{of}/templates");
    let made = net
        .head
        .owner
        .post(&made, json!({}))
        .await
        .expect(201)
        .json();
    let layout = made["id"].as_str().unwrap().to_owned();
    net.share(&layout, "layout", "fixed", json!({})).await;
    let web = net.join("Austin", json!({})).await;
    let first = net.send(&[&of, &shared, &layout]).await;
    net.settled().await;
    // The location uses them on its own.
    let own = web
        .new_page("ours", vec![part(&shared), list_of("services")])
        .await;
    web.online(&own).await;
    assert!(web.page("ours").unwrap().contains("Every day"));

    net.take_back(&first).await;
    net.settled().await;
    assert!(web.page("ours").unwrap().contains("Every day"));
    assert!(!web.page("ours").unwrap().contains("laser"));

    net.head.say(&shared, "Every day but Sunday").await;
    net.head.field(&of, "price", "Price").await;
    net.send(&[&of, &shared, &layout]).await;
    net.settled().await;
    let html = web.page("ours").unwrap();
    assert!(
        html.contains("Every day but Sunday") && html.contains("laser"),
        "{html}"
    );
    net.head.field(&of, "minutes", "Minutes").await;
    net.head.set(&entries[0], json!({ "price": "$90" })).await;
    net.send(&[&of]).await;
    net.settled().await;
    let locations = net.head.get("/locations").await;
    assert_eq!(locations["locations"][0]["trouble"], Value::Null);
    let fields: i64 = sqlx::query_scalar("SELECT count(*) FROM fields WHERE collection_id = ?")
        .bind(&of)
        .fetch_one(&web.app.pool)
        .await
        .unwrap();
    assert_eq!(fields, 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_changed_leftover_is_not_overwritten_unasked() {
    let net = Net::new().await;
    let (of, _) = net.services(&["laser"]).await;
    let shared = net.head.new_part("Opening").await;
    net.head.fill(&shared, vec![text("Every day")]).await;
    net.share(&shared, "part", "fixed", json!({})).await;
    let web = net.join("Austin", json!({})).await;
    let first = net.send(&[&of, &shared]).await;
    net.settled().await;
    let own = web
        .new_page("ours", vec![part(&shared), list_of("services")])
        .await;
    web.online(&own).await;
    net.take_back(&first).await;
    net.settled().await;
    // It is the location's own now, so it writes in it.
    web.say(&shared, "Never on Monday").await;
    web.online(&shared).await;
    web.field(&of, "ours", "Ours").await;

    net.send(&[&of, &shared]).await;
    let until = tokio::time::Instant::now() + std::time::Duration::from_secs(20);
    while web.thing(&of).await["trouble"].is_null() {
        assert!(tokio::time::Instant::now() < until);
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(web.page("ours").unwrap().contains("Never on Monday"));
    let why = web.thing(&of).await["trouble"].clone();
    assert!(
        why.as_str().unwrap().contains("This website changed it"),
        "{why}"
    );
    // The location decides.
    for thing in [&of, &shared] {
        let path = format!("/home/things/{thing}");
        web.post(&path, json!({ "to": "theirs" })).await;
    }
    net.settled().await;
    assert!(web.page("ours").unwrap().contains("Every day"));
    assert_eq!(web.thing(&of).await["trouble"], Value::Null);
}

#[tokio::test(flavor = "multi_thread")]
async fn whoever_joins_again_finds_everything_in_its_place() {
    let net = Net::new().await;
    let same = net.head.new_page("same", vec![text("The same")]).await;
    let other = net.head.new_page("other", vec![text("Head office")]).await;
    for page in [&same, &other] {
        net.share(page, "page", "fixed", json!({})).await;
    }
    let web = net.join("Austin", json!({})).await;
    net.send(&[&same, &other]).await;
    net.settled().await;
    web.owner.delete("/sites/s/brand/home").await.expect(200);
    web.say(&other, "Austin alone").await;
    web.online(&other).await;

    let (_, invitation) = net.invite("Austin again", json!({})).await;
    web.post("/home", json!({ "invitation": invitation })).await;
    let until = tokio::time::Instant::now() + std::time::Duration::from_secs(20);
    while web.thing(&other).await.is_null() {
        assert!(tokio::time::Instant::now() < until);
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(web.thing(&same).await["trouble"], Value::Null);
    let why = web.thing(&other).await["trouble"].clone();
    assert!(why.as_str().unwrap().contains("from before"), "{why}");
    assert!(web.page("other").unwrap().contains("Austin alone"));
    let path = format!("/home/things/{other}");
    web.post(&path, json!({ "to": "theirs" })).await;
    assert!(web.page("other").unwrap().contains("Head office"));
}

#[tokio::test(flavor = "multi_thread")]
async fn less_freedom_takes_nothing_away_until_somebody_says_so() {
    let net = Net::new().await;
    let (of, entries) = net.services(&["laser"]).await;
    for (key, name) in [("price", "Price"), ("note", "Note")] {
        net.head.field(&of, key, name).await;
    }
    net.head
        .set(&entries[0], json!({ "price": "$90", "note": "Theirs" }))
        .await;
    net.share(&of, "type", "fixed", json!({ "fields": ["price", "note"] }))
        .await;
    let page = net.head.new_page("hello", vec![text("Hello")]).await;
    net.share(&page, "page", "free", json!({})).await;
    let place = net.head.new_part("Team").await;
    net.share(&place, "part", "own", json!({})).await;
    let around = net.head.new_page("about", vec![part(&place)]).await;
    net.share(&around, "page", "fixed", json!({})).await;
    let web = net.join("Austin", json!({})).await;
    net.send(&[&of, &page, &place, &around]).await;
    net.settled().await;
    web.set(&entries[0], json!({ "price": "$70", "note": "Ours" }))
        .await;
    web.say(&page, "Hello from Austin").await;
    web.online(&page).await;
    web.fill(&place, vec![text("Ann and Bob")]).await;
    web.online(&place).await;
    web.post("/home/check", json!({ "take": false })).await;
    for thing in [&page, &place, &of] {
        net.heard_of(thing, json!(["Austin"])).await;
    }

    let less = [
        (&page, "page", json!({})),
        (&place, "part", json!({})),
        (&of, "type", json!({ "fields": ["note"] })),
    ];
    let share = async |own: Option<&str>| {
        for (id, kind, rules) in &less {
            let body = json!({ "kind": kind, "sharing": "fixed", "rules": rules, "own": own });
            let path = format!("/sites/s/brand/shared/{id}");
            let done = net.head.owner.put(&path, body).await;
            let status = if own.is_some() { 200 } else { 409 };
            let said = done.expect(status).json();
            if own.is_none() {
                assert_eq!(said["error"], "own_words");
                assert_eq!(said["names"], json!(["Austin"]));
            }
        }
    };
    let price = async || {
        let item = web.owner.get(&format!("/items/{}", entries[0])).await;
        let data = item.expect(200).json()["data"].clone();
        (data["price"].clone(), data["note"].clone())
    };
    share(None).await;
    share(Some("keep")).await;
    net.settled().await;
    let ours = |web: &Web| {
        let hello = web.page("hello").unwrap().contains("Hello from Austin");
        (hello, web.page("about").unwrap().contains("Ann and Bob"))
    };
    assert_eq!(ours(&web), (true, true));
    assert_eq!(price().await, (json!("$70"), json!("Ours")));
    // Also not by the next change.
    net.head.say(&page, "Hello again").await;
    net.head.set(&entries[0], json!({ "price": "$95" })).await;
    net.send(&[&page, &of]).await;
    net.settled().await;
    assert_eq!(ours(&web), (true, true));
    assert_eq!(price().await, (json!("$70"), json!("Ours")));

    // One that says so does. What is still free stays.
    for (id, kind, _) in &less {
        let open = match *kind {
            "type" => json!({ "fields": ["price", "note"] }),
            _ => json!({}),
        };
        let sharing = match *kind {
            "page" => "free",
            "part" => "own",
            _ => "fixed",
        };
        net.share(id, kind, sharing, open).await;
    }
    net.settled().await;
    share(Some("replace")).await;
    net.settled().await;
    assert_eq!(ours(&web), (false, false));
    assert!(web.page("hello").unwrap().contains("Hello again"));
    assert_eq!(price().await, (json!("$95"), json!("Ours")));
    let path = format!("/sites/s/pages/{page}/changes");
    let root = web.root(&page).await;
    let patch = json!([{ "op": "insert", "parent": root, "index": 0, "node": text("Mine") }]);
    let refused = web
        .owner
        .post(&path, json!({ "patch": patch, "keep": true }));
    refused.await.expect(409);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_menu_of_its_own_stays_when_the_menu_is_fixed() {
    let net = Net::new().await;
    let site = SITE;
    let menu = async |web: &Web, label: &str| {
        let look = web
            .owner
            .get("/sites/s/appearance")
            .await
            .expect(200)
            .json();
        let mut document = look.clone();
        document["links"] = json!([{ "label": label, "href": "/hello" }]);
        web.owner
            .put("/sites/s/appearance", document)
            .await
            .expect(200);
    };
    let label = async |web: &Web| {
        let look = web
            .owner
            .get("/sites/s/appearance")
            .await
            .expect(200)
            .json();
        look["links"][0]["label"].clone()
    };
    menu(&net.head, "Head").await;
    net.share(site, "look", "fixed", json!({ "fields": ["links"] }))
        .await;
    let web = net.join("Austin", json!({})).await;
    let reno = net.join("Reno", json!({})).await;
    net.send(&[site]).await;
    net.settled().await;
    menu(&web, "Austin").await;
    web.post("/home/check", json!({ "take": false })).await;
    net.heard_of(site, json!(["Austin"])).await;
    let body = json!({ "kind": "look", "sharing": "fixed", "rules": {} });
    let path = &format!("/sites/s/brand/shared/{SITE}");
    net.head.owner.put(path, body).await.expect(409);
    let body = json!({ "kind": "look", "sharing": "fixed", "rules": {}, "own": "keep" });
    net.head.owner.put(path, body).await.expect(200);
    net.settled().await;
    assert_eq!(
        (label(&web).await, label(&reno).await),
        (json!("Austin"), json!("Head"))
    );
    let body = json!({ "things": [site], "replaces": [site] });
    net.head.post("/changes", body).await;
    net.settled().await;
    assert_eq!(label(&web).await, json!("Head"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_of_its_own_stays_when_head_office_stops_sharing_it() {
    let net = Net::new().await;
    let page = net.head.new_page("offers", vec![text("Offers")]).await;
    let plain = net.head.new_page("plain", vec![text("Plain")]).await;
    for page in [&page, &plain] {
        net.share(page, "page", "free", json!({})).await;
    }
    let web = net.join("Austin", json!({})).await;
    let reno = net.join("Reno", json!({})).await;
    net.send(&[&page, &plain]).await;
    net.settled().await;
    web.say(&page, "Offers of Austin").await;
    web.online(&page).await;
    net.heard_of(&page, json!(["Austin"])).await;

    let stop = json!({ "kind": "page", "sharing": null });
    for page in [&page, &plain] {
        net.head.put(&format!("/shared/{page}"), stop.clone()).await;
    }
    net.settled().await;
    assert!(web.page("offers").unwrap().contains("Offers of Austin"));
    let gone = |html: Option<String>| html.is_none_or(|html| html.contains("refresh"));
    assert!(gone(reno.page("offers")) && gone(web.page("plain")));
    // It is theirs: they can change it, delete it, and take the other one back.
    web.say(&page, "Only in Austin").await;
    web.online(&page).await;
    let restore = format!("/pages/{plain}/restore");
    let done = web.owner.post(&restore, json!({})).await;
    assert!(done.status.is_success(), "{}", done.text);
    web.owner.delete(&format!("/pages/{page}")).await;
    assert!(gone(web.page("offers")));
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_plans_an_end_for_what_head_office_keeps() {
    let net = Net::new().await;
    let page = net.head.new_page("rules", vec![text("The rules")]).await;
    net.share(&page, "page", "free", json!({})).await;
    let web = net.join("Austin", json!({})).await;
    net.send(&[&page]).await;
    net.settled().await;
    let path = format!("/pages/{page}/end");
    let day = json!({ "endAt": gesso_db::schedules::moment(gesso_db::now_ms() + 86_400_000) });
    web.owner.post(&path, day.clone()).await.expect(200);
    // Fixed after somebody chose the day: it fails once, and says why.
    let body = json!({ "kind": "page", "sharing": "fixed", "rules": {}, "own": "keep" });
    net.head.put(&format!("/shared/{page}"), body).await;
    net.settled().await;
    sqlx::query("UPDATE end_dates SET due_at = 1")
        .execute(&web.app.pool)
        .await
        .unwrap();
    let now = gesso_db::now_ms();
    crate::publish::schedule::fire_due(&web.app.state, now)
        .await
        .unwrap();
    let end = web.owner.get(&path).await.expect(200).json();
    assert_eq!(end["status"], "failed", "{end}");
    let why = end["reason"].as_str().unwrap();
    assert!(why.contains("Head office keeps this the same"), "{why}");
    assert!(web.page("rules").is_some());
    let refused = web.owner.post(&path, day).await.expect(409);
    assert!(refused.text.contains("Head office keeps this"));
    let item = web
        .owner
        .get(&format!("/pages/{page}/approval"))
        .await
        .expect(200)
        .json();
    let plan = json!({ "revision": item["revision"],
        "publish_at": gesso_db::schedules::moment(now + 86_400_000) });
    let refused = web
        .owner
        .post(&format!("/pages/{page}/schedule"), plan)
        .await;
    refused.expect(409);
}

impl Web {
    /// Slugs of a content type in the order by hand.
    async fn by_hand(&self, of: &str) -> Vec<String> {
        let path = format!("/collections/{of}/rows?sort=$position");
        let got = self.owner.get(&path).await.expect(200).json();
        let rows = got["rows"].as_array().unwrap().iter();
        rows.map(|row| row["slug"].as_str().unwrap().to_owned())
            .collect()
    }

    async fn offer(&self, of: &str, name: &str) {
        let body = json!({ "slug": name, "status": "published", "data": { "title": name } });
        let path = format!("/collections/{of}/items");
        self.owner.post(&path, body).await.expect(201);
    }
}

/// Where those of head office stand among the ones of a location follows from
/// numbers that nobody promises. That they stay in their own order does not.
#[tokio::test(flavor = "multi_thread")]
async fn the_order_of_head_office_holds_among_entries_of_a_location() {
    let net = Net::new().await;
    let names = ["alpha", "bravo", "charlie", "delta", "echo", "foxtrot"];
    let (of, mut entries) = net.services(&names).await;
    let mut names = names.to_vec();
    net.share(&of, "type", "fixed", json!({ "adds": true }))
        .await;
    let mut list = list_of("services");
    list["binding"]["list"]["sort"] = json!([{ "field": "$position", "dir": "asc" }]);
    let page = net.head.new_page("offers", vec![list]).await;
    net.share(&page, "page", "fixed", json!({})).await;
    let web = net.join("Austin", json!({})).await;
    net.send(&[&of, &page]).await;
    net.settled().await;
    // Some of the location get the same numbers as the next of head office.
    for own in ["own-one", "own-two", "own-three"] {
        web.offer(&of, own).await;
    }
    for name in ["golf", "hotel"] {
        entries.push(net.service(&of, name).await);
        names.push(name);
    }
    net.send(&[&entries[6], &entries[7]]).await;
    net.settled().await;
    web.offer(&of, "own-four").await;

    let id = |name: &str| entries[names.iter().position(|one| *one == name).unwrap()].clone();
    for (moved, after) in [
        // First, last, and in the middle.
        (vec!["delta"], None),
        (vec!["alpha"], Some("hotel")),
        (vec!["golf"], Some("bravo")),
        (vec!["alpha"], None),
        (vec!["foxtrot", "charlie"], Some("delta")),
        (vec!["hotel"], Some("golf")),
        (vec!["bravo"], Some("echo")),
    ] {
        let ids: Vec<String> = moved.iter().map(|name| id(name)).collect();
        let body = json!({ "ids": ids, "after": after.map(id) });
        let path = format!("/collections/{of}/items/order");
        net.head.owner.put(&path, body).await.expect(204);
        let shared = net.head.get("/shared").await["shared"].clone();
        let changed = shared.as_array().unwrap().iter();
        let changed: Vec<&str> = changed
            .filter(|one| one["state"] == "changed")
            .map(|one| one["id"].as_str().unwrap())
            .collect();
        net.send(&changed).await;
        net.settled().await;

        let there = web.by_hand(&of).await;
        let (own, theirs): (Vec<String>, Vec<String>) =
            there.into_iter().partition(|name| name.starts_with("own"));
        let head = net.head.by_hand(&of).await;
        assert_eq!(theirs, head, "{moved:?} behind {after:?}");
        assert_eq!(own, ["own-one", "own-two", "own-three", "own-four"]);
        // The same for visitors.
        let html = web.page("offers").unwrap();
        let mut at: Vec<(usize, &String)> = head
            .iter()
            .map(|name| (html.find(&format!(">{name}<")).unwrap(), name))
            .collect();
        at.sort_unstable();
        let shown: Vec<&String> = at.into_iter().map(|(_, name)| name).collect();
        assert_eq!(shown, head.iter().collect::<Vec<_>>(), "{moved:?}");
    }
}

/// Whoever moves something, and by whatever way, the entries of head office
/// keep their order. Those of the location go where it wants them.
#[tokio::test(flavor = "multi_thread")]
async fn a_location_moves_its_own_entries_only() {
    let net = Net::new().await;
    let (of, entries) = net.services(&["alpha", "bravo", "charlie"]).await;
    net.share(&of, "type", "fixed", json!({ "adds": true }))
        .await;
    let web = net.join("Austin", json!({})).await;
    net.send(&[&of]).await;
    net.settled().await;
    for own in ["own-one", "own-two"] {
        web.offer(&of, own).await;
    }
    let slugs = ["alpha", "bravo", "charlie", "own-one", "own-two"];
    assert_eq!(web.by_hand(&of).await, slugs);
    let id = async |slug: &str| -> String {
        let one = sqlx::query_scalar("SELECT id FROM items WHERE slug = ?").bind(slug);
        one.fetch_one(&web.app.pool).await.unwrap()
    };
    let order = async |moved: &[&str], after: Option<&str>| {
        let mut ids = Vec::new();
        for one in moved {
            ids.push(id(one).await);
        }
        let after = match after {
            Some(after) => Some(id(after).await),
            None => None,
        };
        json!({ "ids": ids, "after": after })
    };
    let path = format!("/collections/{of}/items/order");
    for (moved, after) in [
        (vec!["charlie"], None),
        (vec!["alpha"], Some("bravo")),
        (vec!["alpha"], Some("own-two")),
        (vec!["own-one", "bravo", "alpha"], None),
        (vec!["charlie", "own-one", "bravo"], Some("alpha")),
    ] {
        let body = order(&moved, after).await;
        let refused = web.owner.put(&path, body).await.expect(409);
        assert!(refused.text.contains("Head office keeps this"), "{moved:?}");
        assert_eq!(web.by_hand(&of).await, slugs, "{moved:?} behind {after:?}");
    }
    // Nor can it be asked for, so that somebody else approves it.
    let approval = async |on: bool| {
        let body = json!({ "requireApproval": on });
        web.owner.put("/sites/s/policy", body).await.expect(200);
    };
    approval(true).await;
    let eddie = web.app.person("eddie", "editor").await;
    let change = order(&["charlie"], None).await;
    let body = json!({ "kind": "item.order", "targetId": of, "change": change });
    let asked = eddie.post("/sites/s/reviews", body).await.expect(409);
    assert!(
        asked.text.contains("Head office keeps this"),
        "{}",
        asked.text
    );
    approval(false).await;
    assert_eq!(web.by_hand(&of).await, slugs);

    for (moved, after, now) in [
        (
            vec!["own-two"],
            Some("alpha"),
            ["alpha", "own-two", "bravo", "charlie", "own-one"],
        ),
        (
            vec!["own-one", "own-two"],
            None,
            ["own-one", "own-two", "alpha", "bravo", "charlie"],
        ),
        // The same as moving the other one.
        (
            vec!["alpha"],
            Some("own-one"),
            ["own-one", "alpha", "own-two", "bravo", "charlie"],
        ),
    ] {
        let body = order(&moved, after).await;
        web.owner.put(&path, body).await.expect(204);
        assert_eq!(web.by_hand(&of).await, now, "{moved:?} behind {after:?}");
    }

    // The rest of such an entry stays by every way too.
    let entry = format!("/items/{}", entries[0]);
    let seen = web.owner.get(&entry).await.expect(200).json();
    for body in [
        json!({ "set": { "title": "Mine" }, "base": seen["revision"] }),
        json!({ "slug": "mine", "base": seen["revision"] }),
    ] {
        web.owner.patch(&entry, body).await.expect(409);
    }
    web.owner.delete(&entry).await.expect(409);
    web.owner
        .post(&format!("{entry}/unpublish"), json!({}))
        .await
        .expect(409);
    for body in [
        json!({ "action": "set", "ids": [entries[0]], "set": { "title": "Mine" } }),
        json!({ "action": "trash", "ids": [entries[0]] }),
        json!({ "action": "unpublish", "ids": [entries[0]] }),
    ] {
        let path = format!("/collections/{of}/items/bulk");
        let done = web.owner.post(&path, body).await.expect(200).json();
        assert_eq!(done["results"][0]["ok"], false, "{done}");
    }
    let now = web.owner.get(&entry).await.expect(200).json();
    for key in ["slug", "data", "revision", "live"] {
        assert_eq!(now[key], seen[key], "{key}");
    }

    // A website that left does with them what it wants.
    let left = web.owner.delete("/sites/s/brand/home").await;
    assert!(left.status.is_success(), "{}", left.text);
    let body = order(&["charlie"], None).await;
    web.owner.put(&path, body).await.expect(204);
    assert_eq!(web.by_hand(&of).await[0], "charlie");
}

/// What visitors see of an entry goes back only where a location writes itself.
#[tokio::test(flavor = "multi_thread")]
async fn an_older_version_of_head_office_does_not_come_back() {
    let net = Net::new().await;
    let (of, entries) = net.services(&["alpha"]).await;
    net.head.field(&of, "price", "Price").await;
    net.head
        .set(
            &entries[0],
            json!({ "title": "First words", "price": "$1" }),
        )
        .await;
    let free = json!({ "fields": ["price"] });
    net.share(&of, "type", "fixed", free).await;
    let web = net.join("Austin", json!({})).await;
    net.send(&[&of]).await;
    net.settled().await;
    net.head
        .set(&entries[0], json!({ "title": "Second words" }))
        .await;
    net.send(&[&of]).await;
    net.settled().await;
    let live = async || {
        let sql = "SELECT published_data_json FROM items WHERE id = ?";
        let one = sqlx::query_scalar(sql).bind(&entries[0]);
        let text: String = one.fetch_one(&web.app.pool).await.unwrap();
        let data: Value = serde_json::from_str(&text).unwrap();
        (data["title"].clone(), data["price"].clone())
    };
    assert_eq!(live().await, (json!("Second words"), json!("$1")));
    let back = format!("/items/{}/put-back", entries[0]);
    let refused = web.owner.post(&back, json!({})).await.expect(409);
    assert!(
        refused.text.contains("Head office keeps this"),
        "{}",
        refused.text
    );
    assert_eq!(live().await, (json!("Second words"), json!("$1")));
    // Its own price does.
    web.set(&entries[0], json!({ "price": "$2" })).await;
    assert_eq!(live().await, (json!("Second words"), json!("$2")));
    web.owner.post(&back, json!({})).await.expect(200);
    assert_eq!(live().await, (json!("Second words"), json!("$1")));
}

/// To make room for one of its own, a location may give one of head office
/// another number. What comes later still stands where head office has it.
#[tokio::test(flavor = "multi_thread")]
async fn what_head_office_sends_later_stands_in_its_order() {
    let net = Net::new().await;
    let (of, _) = net.services(&["alpha", "bravo", "charlie"]).await;
    net.share(&of, "type", "fixed", json!({ "adds": true }))
        .await;
    let web = net.join("Austin", json!({})).await;
    net.send(&[&of]).await;
    net.settled().await;
    for own in ["own-one", "own-two"] {
        web.offer(&of, own).await;
    }
    let id = async |slug: &str| -> String {
        let one = sqlx::query_scalar("SELECT id FROM items WHERE slug = ?").bind(slug);
        one.fetch_one(&web.app.pool).await.unwrap()
    };
    let path = format!("/collections/{of}/items/order");
    for (own, after) in [("own-one", "alpha"), ("own-two", "bravo")] {
        let body = json!({ "ids": [id(own).await], "after": id(after).await });
        web.owner.put(&path, body).await.expect(204);
    }
    let there = async || {
        let all = web.by_hand(&of).await.into_iter();
        let (own, theirs): (Vec<_>, Vec<_>) = all.partition(|name| name.starts_with("own"));
        assert_eq!(own, ["own-one", "own-two"]);
        theirs
    };
    let news = async |name: &str| {
        let new = net.service(&of, name).await;
        net.send(&[&new]).await;
        net.settled().await;
        assert_eq!(there().await, net.head.by_hand(&of).await, "{name}");
    };
    news("delta").await;
    news("echo").await;
    // One that somebody here had moved when that was still possible.
    sqlx::query("UPDATE items SET position = 1 << 40 WHERE slug = 'alpha'")
        .execute(&web.app.pool)
        .await
        .unwrap();
    assert_ne!(there().await, net.head.by_hand(&of).await);
    news("foxtrot").await;
}
