//! Sites that a page builder made, sites with a place for each location, and
//! what can be told about them afterwards.

use super::*;
use std::io::{Cursor, Write};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/import");

/// An export of the fixtures, as if `old` had made it.
fn export(old: &Old, name: &str) -> Vec<u8> {
    let text = std::fs::read_to_string(format!("{FIXTURES}/{name}.xml")).unwrap();
    let at = text.find("<wp:base_site_url>").unwrap() + "<wp:base_site_url>".len();
    let own = &text[at..at + text[at..].find('<').unwrap()];
    text.replace(own, &old.url()).into_bytes()
}

/// A main site and twelve locations, each with a site of its own.
fn network(old: &Old) -> Vec<u8> {
    let mut out = ::zip::ZipWriter::new(Cursor::new(Vec::new()));
    let mut files: Vec<_> = std::fs::read_dir(format!("{FIXTURES}/network"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    files.sort();
    for path in files {
        let text = std::fs::read_to_string(&path).unwrap();
        let text = text.replace("https://brightside.example", &old.url());
        let name = path.file_name().unwrap().to_str().unwrap();
        out.start_file(name, ::zip::write::SimpleFileOptions::default())
            .unwrap();
        out.write_all(text.as_bytes()).unwrap();
    }
    out.finish().unwrap().into_inner()
}

async fn text(app: &App, sql: &'static str) -> String {
    sqlx::query_scalar(sql).fetch_one(&app.pool).await.unwrap()
}

async fn look(app: &App) -> String {
    // What is kept about a site without a look of its own does not count.
    let sql = "SELECT coalesce((SELECT json_remove(document, '$.revision') FROM site_appearance LIMIT 1), '{\"components\":[],\"links\":[],\"theme\":null,\"look\":3}')";
    text(app, sql).await
}

async fn report(owner: &Person, id: &str) -> Value {
    let path = format!("/imports/{id}/report");
    owner.get(&path).await.expect(200).json()
}

async fn undo(app: &App, owner: &Person, id: &str) {
    let path = format!("/imports/{id}/undo");
    owner.post(&path, Value::Null).await.expect(200);
    work(app).await;
    assert_eq!(show(owner, id).await["state"], "undone");
}

#[tokio::test]
async fn a_page_builder_site_keeps_its_look_and_its_forms() {
    let (app, old) = (app().await, Old::start().await);
    let owner = app.person("ada", "owner").await;
    let (before, looked) = (inventory(&app).await, look(&app).await);
    let id = upload(&app, &owner, "rye.xml", &export(&old, "builders/gutenberg")).await;
    let plan = plan_of(&owner, &id).await;
    assert_eq!(plan["look"]["can"], true);
    assert!(plan["look"]["colours"]
        .as_array()
        .unwrap()
        .contains(&json!("#e8d9c3")));
    assert_eq!(plan["forms"]["total"], 1);
    assert_eq!(
        plan["forms"]["list"][0],
        json!({ "title": "Order bread", "fields": 4, "uses": 1 })
    );
    // Nobody has chosen a look for this site, so it gets the one it had.
    assert_eq!(plan["choices"]["look"], true);

    let job = go(&app, &owner, &id).await;
    assert_eq!(job["state"], "done", "{job:#}");
    assert_eq!(progress(&job, "form")["done"], 1);
    let form = text(&app, "SELECT id FROM forms").await;
    let page = served(&app, "order");
    assert!(
        page.contains(&format!("/forms/{form}")) || page.contains(&form),
        "{page}"
    );
    assert!(
        page.contains("Which bread?") && page.contains("Sourdough"),
        "{page}"
    );
    let home = served(&app, "");
    assert!(home.contains("Bread from a wood oven"), "{home}");
    assert!(home.contains("--site-c-rye"), "{home}");
    assert!(look(&app).await.contains("#e8d9c3"));
    let told = report(&owner, &id).await;
    assert_eq!(told["look"], true);
    assert_eq!(told["pages"][0]["path"], "/", "{:#}", told["pages"]);

    undo(&app, &owner, &id).await;
    assert_eq!(count(&app, "SELECT count(*) FROM forms").await, 0);
    assert_eq!((inventory(&app).await, look(&app).await), (before, looked));
}

#[tokio::test]
async fn a_look_that_is_not_wanted_leaves_plain_colors() {
    let (app, old) = (app().await, Old::start().await);
    let owner = app.person("ada", "owner").await;
    let id = upload(&app, &owner, "rye.xml", &export(&old, "builders/gutenberg")).await;
    choose(&owner, &id, |c| {
        c["look"] = json!(false);
        c["forms"] = json!(false);
    })
    .await;
    let job = go(&app, &owner, &id).await;
    assert_eq!(job["state"], "done", "{job:#}");
    let home = served(&app, "");
    assert!(
        home.contains("#e8d9c3") && !home.contains("--site-c-rye"),
        "{home}"
    );
    assert!(!look(&app).await.contains("#e8d9c3"));
    assert_eq!(count(&app, "SELECT count(*) FROM forms").await, 0);
    let order = "SELECT detail FROM import_entries WHERE step = 'page' AND source = 'order'";
    assert!(text(&app, order).await.contains("A form is missing"));
}

#[tokio::test]
async fn a_form_that_got_messages_stays_when_an_import_goes() {
    let (app, old) = (app().await, Old::start().await);
    let owner = app.person("ada", "owner").await;
    let id = upload(&app, &owner, "rye.xml", &export(&old, "builders/gutenberg")).await;
    go(&app, &owner, &id).await;
    sqlx::query(
        "INSERT INTO form_submissions (form_id, answers, created_at) SELECT id, '[]', 1 FROM forms",
    )
    .execute(&app.pool)
    .await
    .unwrap();
    undo(&app, &owner, &id).await;
    assert_eq!(
        count(&app, "SELECT count(*) FROM form_submissions").await,
        1
    );
    let why = "SELECT detail FROM import_entries WHERE step = 'form'";
    assert!(text(&app, why).await.contains("messages"));
}

/// A form takes messages the moment it is there.
#[tokio::test]
async fn forms_need_the_right_to_publish() {
    let (app, old) = (app().await, Old::start().await);
    let holds = json!(["edit", "delete", "design", "manageSchema"]);
    let person = app.with_role("bea", holds, None).await;
    let id = upload(
        &app,
        &person,
        "rye.xml",
        &export(&old, "builders/gutenberg"),
    )
    .await;
    let plan = plan_of(&person, &id).await;
    assert!(plan["forms"]["reason"].is_string(), "{:#}", plan["forms"]);
    assert_eq!(plan["look"]["can"], false);
    let job = go(&app, &person, &id).await;
    assert_eq!(job["state"], "done", "{job:#}");
    assert_eq!(count(&app, "SELECT count(*) FROM forms").await, 0);
}

#[tokio::test]
async fn a_network_becomes_locations_and_each_difference_is_a_choice() {
    let (app, old) = (app().await, Old::start().await);
    let owner = app.person("ada", "owner").await;
    let before = inventory(&app).await;
    let id = upload(&app, &owner, "network.zip", &network(&old)).await;
    let plan = plan_of(&owner, &id).await;
    let list = plan["decisions"]["list"].as_array().unwrap();
    let of = |kind: &str| list.iter().filter(|d| d["kind"] == kind).count();
    assert_eq!((of("service"), of("price")), (2, 1), "{list:#?}");
    assert_eq!(plan["locations"], json!({ "count": 12, "on": false }));
    let price = list.iter().find(|d| d["kind"] == "price").unwrap();
    assert_eq!(price["place_name"], "Brightside Dental Seattle");
    let braces = list
        .iter()
        .find(|d| d["place_name"] == "Brightside Dental Denver")
        .unwrap();
    // Denver offers it now, and Seattle keeps its price.
    let plan = choose(&owner, &id, |c| {
        c["decisions"][braces["id"].as_str().unwrap()] = json!("common");
    })
    .await;
    let list = plan["decisions"]["list"].as_array().unwrap();
    let now = list.iter().find(|d| d["id"] == braces["id"]).unwrap();
    assert_eq!(now["answer"], "common");

    let job = go(&app, &owner, &id).await;
    assert_eq!(job["state"], "done", "{job:#}");
    let places = "SELECT count(*) FROM items i JOIN collections c ON c.id = i.collection_id
                  WHERE c.slug = 'locations'";
    assert_eq!(count(&app, places).await, 12);
    let seattle = served(&app, "locations/seattle");
    assert!(seattle.contains("$140"), "{seattle}");
    assert!(
        !seattle.contains("$120"),
        "two prices for one service: {seattle}"
    );
    assert!(seattle.contains("7 am"), "the hours: {seattle}");
    // The band has the main colour, so its words and its button do not.
    assert!(
        seattle.contains("{color:var(--site-on-accent)}"),
        "{seattle}"
    );
    // Nothing is only here, so there is no empty stripe either.
    let bare = regex::Regex::new(r#"class="[^"]*"></div></section>"#).unwrap();
    assert!(!bare.is_match(&seattle), "{seattle}");
    let (denver, tucson) = (
        served(&app, "locations/denver"),
        served(&app, "locations/tucson"),
    );
    assert!(denver.contains("Braces"), "{denver}");
    assert!(!tucson.contains("Braces"), "{tucson}");
    // The page of each is one design, and nobody sees the words of another.
    assert!(!denver.contains("Tucson"), "{denver}");
    // One text for all of them, with the number of each.
    assert!(
        denver.contains(r#"<a href="tel:+13035550113">(303) 555-0113</a>"#),
        "{denver}"
    );
    // What only one of them has goes on as a section of its own.
    let austin = served(&app, "locations/austin");
    assert!(austin.contains("Live music on Fridays"), "{austin}");
    assert!(!denver.contains("Live music"), "{denver}");
    // Each has a page about a service, with its own price.
    let there = served(&app, "locations/seattle/services/cleaning");
    assert!(there.contains("$140") && !there.contains("$120"), "{there}");

    // Head office has them on its screen, with the add-on that they need.
    let table = owner.get("/sites/s/locations").await.expect(200).json();
    assert_eq!(table["rows"].as_array().unwrap().len(), 12, "{table:#}");
    let whose = "SELECT group_concat(json_extract(at, '$.how')) FROM location_where";
    assert_eq!(text(&app, whose).await, "except", "a later one offers all");
    let rules = app.state.public_dir.join("_redirects");
    let rules = std::fs::read_to_string(rules).unwrap();
    assert!(rules.contains("/denver /locations/denver/ 301"), "{rules}");

    // A holiday for all of them is on their pages.
    let day = json!([{ "from": "2099-12-25", "note": "Christmas" }]);
    let act = json!({ "does": "field", "field": "special_hours", "value": day, "mode": "replace" });
    let holiday = json!({ "title": "Christmas", "act": act, "where": { "how": "all" } });
    let looked = owner
        .post("/sites/s/locations/changes/check", holiday.clone())
        .await;
    assert_eq!(looked.expect(200).json()["nowhere"], false);
    let made = owner.post("/sites/s/locations/changes", holiday).await;
    let made = made.expect(201).json();
    while app.state.rebuild.is_running() {
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    assert!(served(&app, "locations/seattle").contains("Christmas"));

    // What head office said since is not lost without a word.
    let path = format!("/imports/{id}/undo");
    let braces = "SELECT id FROM items WHERE slug = 'braces'";
    let braces = text(&app, braces).await;
    let denver = text(&app, "SELECT id FROM items WHERE slug = 'denver'").await;
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    let price = json!({ "entries": [braces], "locations": [denver], "price": "$99" });
    owner
        .put("/sites/s/locations/services", price)
        .await
        .expect(200);
    let refused = owner.post(&path, Value::Null).await.expect(409).json();
    let why = |refused: &Value| -> Vec<(String, String)> {
        let all = refused["blockers"].as_array().unwrap().iter();
        let of = |one: &Value, key: &str| one[key].as_str().unwrap().to_owned();
        all.map(|one| (of(one, "reason"), of(one, "title")))
            .collect()
    };
    let named = why(&refused);
    assert!(
        named.contains(&("said".into(), "Christmas".into())),
        "{named:?}"
    );
    assert!(
        named.contains(&("offered".into(), "Braces".into())),
        "{named:?}"
    );
    let back = format!(
        "/sites/s/locations/changes/{}",
        made["change"]["id"].as_str().unwrap()
    );
    owner.delete(&back).await.expect(200);
    sqlx::query("UPDATE location_offers SET updated_at = 1")
        .execute(&app.pool)
        .await
        .unwrap();

    undo(&app, &owner, &id).await;
    assert_eq!(inventory(&app).await, before);
    let left =
        "SELECT (SELECT count(*) FROM site_extensions) + (SELECT count(*) FROM location_sites)
                + (SELECT count(*) FROM location_lists) + (SELECT count(*) FROM location_where)";
    assert_eq!(count(&app, left).await, 0);
}

/// A site that has locations keeps its design for them, and what it had on.
#[tokio::test]
async fn a_network_joins_the_locations_of_a_site() {
    let (app, old) = (app().await, Old::start().await);
    let owner = app.person("ada", "owner").await;
    let on = "/sites/s/extensions/locations/install";
    owner.post(on, json!({ "config": {} })).await.expect(201);
    let setup = "/sites/s/locations/setup";
    owner.post(setup, json!({})).await.expect(200);
    let before = inventory(&app).await;
    let id = upload(&app, &owner, "network.zip", &network(&old)).await;
    let plan = plan_of(&owner, &id).await;
    assert_eq!(plan["locations"], json!({ "count": 12, "on": true }));
    assert_eq!(plan["problems"], json!([]), "{:#}", plan["collections"]);
    let elsewhere = choose(&owner, &id, |c| {
        c["collections"]["locations"] = json!({ "new": { "route": "shops" } });
    })
    .await;
    let problems = elsewhere["problems"].to_string();
    assert!(problems.contains("has its locations in"), "{elsewhere:#}");
    choose(&owner, &id, |c| c["collections"] = json!({})).await;

    let job = go(&app, &owner, &id).await;
    assert_eq!(job["state"], "done", "{job:#}");
    let table = owner.get("/sites/s/locations").await.expect(200).json();
    assert_eq!(table["rows"].as_array().unwrap().len(), 12, "{table:#}");
    assert_eq!(count(&app, "SELECT count(*) FROM location_offers").await, 1);

    undo(&app, &owner, &id).await;
    assert_eq!(inventory(&app).await, before);
    let left =
        "SELECT (SELECT count(*) FROM site_extensions) + (SELECT count(*) FROM location_sites)";
    assert_eq!(count(&app, left).await, 2, "it was there before");
}

const FRONT: &str = r#"<html lang="en"><head><link rel="https://api.w.org/" href="http://127.0.0.1:PORT/wp-json/"><style>:root{--wp--preset--color--primary:#0a5c36}</style></head><body><main><h1>Harbour</h1><p>Boats for hire since 1990.</p><img src="/a.png"></main></body></html>"#;

#[tokio::test]
async fn a_wordpress_site_is_read_at_its_address() {
    let page = r#"[{"id":7,"slug":"boats","link":"http://127.0.0.1:PORT/boats/","status":"publish","type":"page","title":{"rendered":"Boats"},"content":{"rendered":"<h2 class=\"wp-block-heading\">Rowing boats</h2><p>From $10.</p>"},"excerpt":{"rendered":""},"date_gmt":"2024-05-01T10:00:00","modified_gmt":"2024-05-01T10:00:00","parent":0,"menu_order":0,"featured_media":0,"author":1}]"#;
    let old = Old::answering(
        FRONT,
        &[
            ("/wp-json/", r#"{"name":"Harbour","description":"Boats","url":"http://127.0.0.1:PORT","home":"http://127.0.0.1:PORT"}"#),
            ("/wp-json/wp/v2/types", r#"{"page":{"slug":"page","rest_base":"pages","taxonomies":[]},"nav_menu_item":{"slug":"nav_menu_item","rest_base":"menu-items","taxonomies":[]}}"#),
            ("/wp-json/wp/v2/taxonomies", "{}"),
            ("/wp-json/wp/v2/pages", page),
            ("/wp-json/wp/v2/users", r#"[{"id":1,"name":"Mara","slug":"mara","description":""}]"#),
        ],
    )
    .await;
    let app = app().await;
    let owner = app.person("ada", "owner").await;
    let sent = owner
        .post("/sites/s/imports/feed", json!({ "url": old.url() }))
        .await;
    let id = sent.expect(201).json()["id"].as_str().unwrap().to_owned();
    work(&app).await;
    let job = show(&owner, &id).await;
    assert_eq!(job["state"], "review", "{job:#}");
    let plan = plan_of(&owner, &id).await;
    assert_eq!(plan["site"]["title"], "Harbour");
    assert_eq!(plan["counts"]["pages"], 1, "{plan:#}");
    let job = go(&app, &owner, &id).await;
    assert_eq!(job["state"], "done", "{job:#}");
    let boats = served(&app, "boats");
    assert!(
        boats.contains("Rowing boats") && boats.contains("From $10."),
        "{boats}"
    );
}

#[tokio::test]
async fn an_old_page_is_held_beside_the_new_one() {
    let front = r#"<html><head><link rel="stylesheet" href="/s.css"></head><body><header>Rust &amp; Rye</header><main><h1>Bread from a wood oven</h1><p>Now with a second oven in Mill Lane.</p><img src="/oven.png"></main></body></html>"#;
    let old = Old::answering(front, &[("/s.css", "body { color: red }")]).await;
    let app = app().await;
    let owner = app.person("ada", "owner").await;
    let id = upload(&app, &owner, "rye.xml", &export(&old, "builders/gutenberg")).await;
    let compare = format!("/imports/{id}/compare");
    owner.post(&compare, json!({ "id": "x" })).await.expect(409);
    go(&app, &owner, &id).await;
    let told = report(&owner, &id).await;
    let pages = told["pages"].as_array().unwrap();
    let home = pages.iter().find(|p| p["path"] == "/").unwrap();
    assert_eq!(home["old"], format!("{}/", old.url()));

    let found = owner.post(&compare, json!({ "id": home["id"] })).await;
    let found = found.expect(200).json();
    let lines = found["old"]["lines"].as_array().unwrap();
    assert_eq!(
        lines,
        &[
            json!({ "text": "Bread from a wood oven", "is_missing": false }),
            json!({ "text": "Now with a second oven in Mill Lane.", "is_missing": true }),
        ]
    );
    assert_eq!(found["old"]["missing"], 1);
    let weight = &found["old"]["weight"];
    assert_eq!(
        (&weight["files"], &weight["unknown"]),
        (&json!(3), &json!(0))
    );
    assert!(weight["bytes"].as_u64().unwrap() > front.len() as u64);
    assert!(found["weight"]["bytes"].as_u64().unwrap() > 1000);
    // Nothing of the old page stays on the server.
    let left = folder(&app.state, &id);
    let left = std::fs::read_dir(left).map_or(0, |d| {
        let name = |e: std::io::Result<std::fs::DirEntry>| e.unwrap().file_name();
        d.filter(|e| e.is_ok())
            .map(name)
            .filter(|n| n.to_string_lossy().starts_with("compare"))
            .count()
    });
    assert_eq!(left, 0);

    // Only for what the import made, and by those who may import.
    owner.post(&compare, json!({ "id": "x" })).await.expect(404);
    let viewer = app.person("bea", "viewer").await;
    viewer
        .post(&compare, json!({ "id": home["id"] }))
        .await
        .expect(403);
    old.is_down.store(true, Ordering::SeqCst);
    let gone = owner.post(&compare, json!({ "id": home["id"] })).await;
    let gone = gone.expect(200).json();
    assert!(gone["old"]["problem"].is_string(), "{gone}");
}

/// Choosing and changing is work. A night in between is not.
#[tokio::test]
async fn the_minutes_of_people_are_counted_without_their_breaks() {
    let (app, old) = (app().await, Old::start().await);
    let owner = app.person("ada", "owner").await;
    let id = upload(&app, &owner, "rye.xml", &export(&old, "builders/gutenberg")).await;
    let ago = |minutes: i64| gesso_db::now_ms() - minutes * 60_000;
    let since = "UPDATE import_jobs SET updated_at = ?, worked_at = NULL";
    sqlx::query(since)
        .bind(ago(3))
        .execute(&app.pool)
        .await
        .unwrap();
    choose(&owner, &id, |_| {}).await;
    let since = "UPDATE import_jobs SET worked_at = ?";
    sqlx::query(since)
        .bind(ago(600))
        .execute(&app.pool)
        .await
        .unwrap();
    choose(&owner, &id, |_| {}).await;
    let job = go(&app, &owner, &id).await;
    // Three minutes, and five of the long night.
    assert_eq!(job["next"]["minutes"], 9, "rounded up: {job:#}");

    let page = text(
        &app,
        "SELECT target_id FROM import_entries WHERE source = 'order' AND step = 'page'",
    )
    .await;
    for (at, client) in [
        (50, Some("tab")),
        (48, Some("tab")),
        (10, Some("tab")),
        (5, None),
    ] {
        sqlx::query(
            "INSERT INTO edits (target_kind, target_id, revision, at, actor, client)
             VALUES ('page', ?, 1000 - ?, ?, ?, ?)",
        )
        .bind(&page)
        .bind(at)
        .bind(ago(at))
        .bind(&owner.id)
        .bind(client)
        .execute(&app.pool)
        .await
        .unwrap();
    }
    // One for the first change, two until the second, one for the late one.
    // What a program changed does not count.
    assert_eq!(show(&owner, &id).await["next"]["minutes"], 13);
}
