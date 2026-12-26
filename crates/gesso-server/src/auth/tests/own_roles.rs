//! Roles of the site's own beside languages, releases, keys and open screens.

use crate::manage::tests::Program;
use crate::testkit::{App, Person};
use axum::http::StatusCode;
use serde_json::{json, Value};

const TRANSLATES: [&str; 3] = ["edit", "comment", "publish"];

async fn page(owner: &Person, title: &str, slug: &str) -> String {
    let page = json!({ "title": title, "slug": slug });
    let page = owner.post("/pages", page).await.expect(201).json();
    page["id"].as_str().unwrap().to_owned()
}

fn folder(at: &str) -> Value {
    json!({ "kind": "folder", "at": at })
}

async fn words(who: &Person, page: &str, lang: &str) -> Value {
    let path = format!("/pages/{page}/languages/{lang}");
    who.get(&path).await.expect(200).json()
}

/// Whoever has the folder of a language translates into it: they read what
/// they translate, and write nothing but the translation.
#[tokio::test]
async fn somebody_translates_into_one_language() {
    let app = App::new().await;
    let olga = app.person("olga", "owner").await;
    let more = json!({ "languages": ["pt", "de"] });
    olga.patch("/sites/s", more).await.expect(200);
    let about = page(&olga, "About us", "about").await;
    let team = page(&olga, "Team", "about/team").await;
    let tina = app
        .with_role("tina", json!(TRANSLATES), Some(json!([folder("pt")])))
        .await;
    let rows = tina.get("/sites/s/languages/pt").await.expect(200).json();
    assert_eq!(rows["rows"].as_array().unwrap().len(), 2, "{rows}");
    let rows = tina.get("/sites/s/languages/de").await.expect(200).json();
    assert_eq!(rows["rows"], json!([]));
    for of in ["parts", "templates"] {
        let rows = tina.get(&format!("/sites/s/languages/pt?of={of}")).await;
        assert_eq!(rows.expect(200).json()["rows"], json!([]), "{of}");
    }

    let there = words(&tina, &about, "pt").await;
    assert_eq!(there["original"]["title"], "About us");
    assert_eq!(there["original"]["outside"], true);
    let path = format!("/pages/{about}/languages/pt");
    let said = json!({ "texts": { "$title": { "text": "Sobre" } } });
    // Neither into another language nor at an address outside.
    let german = format!("/pages/{about}/languages/de");
    tina.get(&german).await.expect(403);
    tina.post(&german, said.clone()).await.expect(403);
    let made = tina.post(&path, said).await.expect(201).json();
    assert_eq!(made["own"]["path"], "/pt/sobre/", "{made}");
    let own = made["own"]["id"].as_str().unwrap();

    let next = json!({ "revision": made["own"]["revision"],
        "texts": { "$title": { "text": "Quem somos" } } });
    tina.put(&path, next).await.expect(200);
    tina.publish(&format!("/pages/{own}")).await.expect(200);
    // The original stays as it is, and closed.
    let original = format!("/pages/{about}");
    tina.get(&original).await.expect(403);
    tina.patch(&original, json!({ "title": "Mine" }))
        .await
        .expect(403);
    let all = tina.get(&format!("/pages/{own}/languages")).await;
    let all = all.expect(200).json();
    let langs = all["languages"].as_array().unwrap().iter();
    let langs: Vec<_> = langs.map(|one| one["lang"].as_str().unwrap()).collect();
    assert_eq!(langs, ["pt"], "{all}");
    // Below the translation of the page above it, as for everybody.
    let start = json!({ "texts": {} });
    let below = format!("/pages/{team}/languages/pt");
    let below = tina.post(&below, start).await.expect(201).json();
    assert_eq!(below["own"]["path"], "/pt/sobre/team/", "{below}");
}

/// A folder of the main language is not that folder in the others.
#[tokio::test]
async fn a_part_of_the_site_has_an_address_in_each_language() {
    let app = App::new().await;
    let olga = app.person("olga", "owner").await;
    let more = json!({ "languages": ["pt"] });
    olga.patch("/sites/s", more).await.expect(200);
    let north = page(&olga, "North", "north").await;
    let path = format!("/pages/{north}/languages/pt");
    let start = || json!({ "texts": {}, "slug": "norte" });
    let bo = Some(json!([folder("north")]));
    let bo = app.with_role("bo", json!(TRANSLATES), bo).await;
    bo.get(&path).await.expect(403);
    bo.post(&path, start()).await.expect(403);
    let cleo = Some(json!([folder("north"), folder("pt/north")]));
    let cleo = app.with_role("cleo", json!(TRANSLATES), cleo).await;
    let there = words(&cleo, &north, "pt").await;
    assert_eq!(there["original"]["outside"], false);
    // The address that she chooses has to be in it too.
    cleo.post(&path, start()).await.expect(403);
    assert!(there["own"].is_null());
    let plain = json!({ "texts": {} });
    let made = cleo.post(&path, plain).await.expect(201).json();
    assert_eq!(made["own"]["path"], "/pt/north/");
    let away = json!({ "revision": made["own"]["revision"], "slug": "norte" });
    cleo.put(&path, away).await.expect(403);
    let still = words(&cleo, &north, "pt").await;
    assert_eq!(still["own"]["path"], "/pt/north/");
}

/// A key passes on what its person may do, also when that is a role of the
/// site's own, and gives nothing to people who work on a part of the site.
#[tokio::test]
async fn a_key_is_worth_what_its_person_may_do() {
    let app = App::new().await;
    let olga = app.person("olga", "owner").await;
    let writer = app.with_role("wim", json!(["edit"]), None).await;
    let more = json!({ "name": "More", "scopes": ["content:publish"] });
    writer.post("/api-keys", more).await.expect(422);
    let program = Program::of(&app, &writer, &["content:read", "content:write"]).await;
    let made = json!({ "title": "From a program", "slug": "north/new" });
    let made = program.post("/pages", made).await.expect(201).json();
    let page = made["data"]["id"].as_str().unwrap();
    let publish = format!("/pages/{page}/publish");
    program.post(&publish, json!({})).await.expect(403);
    program.get("/collections").await.expect(403);

    // With the next request, whatever the key was made with.
    let me = writer.get("/api/auth/me").await.json();
    let to = json!({ "name": "Here", "holds": ["edit"], "reach": "person" });
    let to = olga.post("/api/auth/roles", to).await.expect(200).json();
    let to = json!({ "role": "custom", "roleId": to["id"], "places": [folder("north")] });
    let of = format!("/api/auth/users/{}", me["id"].as_str().unwrap());
    olga.patch(&of, to).await.expect(200);
    for path in ["", "/pages", &format!("/pages/{page}")] {
        let no = program.get(path).await.expect(403).json();
        assert_eq!(no["code"], "outside", "{no}");
    }
    // In the editor they go on in their part, without a new key.
    writer.get(&format!("/pages/{page}")).await.expect(200);
    let new = json!({ "name": "New", "scopes": ["content:read"] });
    writer.post("/api-keys", new).await.expect(403);
    let mine = writer.get("/api-keys").await.expect(200).json();
    assert_eq!(mine["keys"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn an_open_screen_hears_only_of_its_part() {
    let app = App::new().await;
    let olga = app.person("olga", "owner").await;
    let north = page(&olga, "North", "north").await;
    let south = page(&olga, "South", "south").await;
    let places = Some(json!([folder("north")]));
    let bo = app.with_role("bo", json!(TRANSLATES), places).await;
    let listen = |page: &str| format!("/stream?client=bo&page={page}");
    assert_eq!(bo.listen(&listen(&south)).await.0, StatusCode::FORBIDDEN);
    let (status, mut hears) = bo.listen(&listen(&north)).await;
    assert_eq!(status, StatusCode::OK);
    // It moves out of the part of the site, and what is said there is not told.
    let away = json!({ "slug": "south/north" });
    olga.patch(&format!("/pages/{north}"), away)
        .await
        .expect(200);
    let end = async {
        use tokio_stream::StreamExt;
        while hears.next().await.is_some() {}
    };
    let end = tokio::time::timeout(std::time::Duration::from_secs(5), end);
    end.await.expect("it still listens");
}

/// Releases go online together, wherever on the site their drafts are.
#[tokio::test]
async fn releases_are_for_people_of_the_whole_site() {
    let app = App::new().await;
    let olga = app.person("olga", "owner").await;
    let north = page(&olga, "North", "north").await;
    let holds = json!(["edit", "comment", "publish", "approve"]);
    let gus = app.person("gus", "editor").await;
    let whole = app.with_role("whole", holds.clone(), None).await;
    let part = Some(json!([folder("north")]));
    let part = app.with_role("part", holds, part).await;
    let new = json!({ "name": "Spring" });
    let path = "/sites/s/releases";
    part.post(path, new.clone()).await.expect(403);
    let made = whole.post(path, new).await.expect(201).json();
    let id = made["id"].as_str().unwrap();
    let entries = format!("/releases/{id}/entries");
    let drafts = json!({ "drafts": [north] });
    part.post(&entries, drafts.clone()).await.expect(403);
    whole.post(&entries, drafts).await.expect(200);
    let made = whole.get(&format!("/releases/{id}")).await;
    let made = made.expect(200).json();
    whole.get(&format!("/releases/{id}")).await.expect(200);
    part.get(&format!("/releases/{id}")).await.expect(403);
    part.get(path).await.expect(403);
    let named = |who: &Person| made["canAsk"].to_string().contains(&who.id);
    assert!(named(&gus) && !named(&part), "{made}");

    let seen = made["entries"].as_array().unwrap().iter();
    let seen = seen.map(|one| json!({ "id": one["id"], "seen": one["seen"] }));
    let seen: Vec<_> = seen.collect();
    let day = json!({ "seen": seen, "publishAt": "2098-01-01T09:00:00Z" });
    let plan = format!("/releases/{id}/schedule");
    whole.post(&plan, day).await.expect(200);
    let days =
        "/dashboard/calendar?site=01HSTVD10AAAAAAAAAAAAAAAAA&start=4039370000000&end=4041000000000";
    let shown = whole.get(days).await.expect(200).json();
    assert_eq!(
        shown["releases"].as_array().map(Vec::len),
        Some(1),
        "{shown}"
    );
    let shown = part.get(days).await.expect(200).json();
    assert_eq!(shown["releases"], json!([]), "{shown}");
    let from = 4_039_405_200_000_i64;
    let to = json!({ "what": "release", "id": id, "from": from, "to": "2098-02-01T09:00:00Z" });
    part.post("/sites/s/calendar", to.clone()).await.expect(403);
    whole.post("/sites/s/calendar", to).await.expect(200);

    // Whoever works on a part from now on cannot carry it out.
    let me = part.get("/api/auth/me").await.json();
    let less = json!({ "role": "custom", "roleId": me["roleId"], "places": [folder("north")] });
    let of = format!("/api/auth/users/{}", whole.id);
    olga.patch(&of, less).await.expect(200);
    crate::publish::schedule::fire_due(&app.state, gesso_db::now_ms())
        .await
        .unwrap();
    let now = olga
        .get(&format!("/releases/{id}"))
        .await
        .expect(200)
        .json();
    assert_eq!(now["state"], "open", "{now}");
}

/// Nobody waits for somebody who cannot approve it any more.
#[tokio::test]
async fn a_review_goes_back_to_everybody_when_its_reviewer_moves_on() {
    let app = App::new().await;
    let olga = app.person("olga", "owner").await;
    let policy = json!({ "requireApproval": true });
    olga.put("/sites/s/policy", policy).await.expect(200);
    let north = page(&olga, "North", "north").await;
    let bea = app.person("bea", "editor").await;
    let holds = json!(["edit", "comment", "publish", "approve"]);
    let part = Some(json!([folder("north")]));
    let cem = app.with_role("cem", holds, part).await;
    let approval = format!("/pages/{north}/approval");
    let now = bea.get(&approval).await.expect(200).json();
    let ask = json!({ "action": "submit", "revision": now["revision"], "reviewers": [cem.id] });
    bea.post(&approval, ask).await.expect(200);
    let waits = async |who: &Person| {
        let desk = who.get("/sites/s/desk").await.expect(200).json();
        desk["waiting"].as_array().unwrap().len()
    };
    assert_eq!((waits(&cem).await, waits(&olga).await), (1, 0));
    let me = cem.get("/api/auth/me").await.json();
    let away = json!({ "role": "custom", "roleId": me["roleId"], "places": [folder("south")] });
    let of = format!("/api/auth/users/{}", cem.id);
    olga.patch(&of, away).await.expect(200);
    assert_eq!((waits(&cem).await, waits(&olga).await), (0, 1));
}

/// A post names an author who is in another part of the site. Whoever writes
/// posts reads that it is there, keeps it, and learns nothing about a draft.
#[tokio::test]
async fn a_reference_out_of_a_part_is_not_a_missing_one() {
    let app = App::new().await;
    let olga = app.person("olga", "owner").await;
    let make = |path: String, body: Value| {
        let olga = &olga;
        async move {
            let made = olga.post(&path, body).await.expect(201).json();
            made["id"].as_str().unwrap().to_owned()
        }
    };
    let collections = || "/sites/s/collections".to_owned();
    let authors = json!({ "name": "Authors", "slug": "authors" });
    let authors = make(collections(), authors).await;
    let posts = make(collections(), json!({ "name": "Posts", "slug": "posts" })).await;
    let by = json!({ "name": "Authors", "key": "by", "type": "multiref",
        "options": { "collection": "authors" } });
    make(format!("/collections/{posts}/fields"), by).await;
    let items = |of: &str| format!("/collections/{of}/items");
    let ada = make(items(&authors), json!({ "data": { "title": "Ada" } })).await;
    let bea = make(items(&authors), json!({ "data": { "title": "Bea" } })).await;
    let published = olga.publish(&format!("/items/{bea}")).await;
    published.expect(200);
    let by = json!([ada, bea]);
    let post = json!({ "data": { "title": "Hello", "by": by } });
    let post = make(items(&posts), post).await;

    let part = json!([{ "kind": "collection", "id": posts }]);
    let paul = app.with_role("paul", json!(TRANSLATES), Some(part)).await;
    let path = format!("/items/{post}");
    let seen = paul.get(&path).await.expect(200).json();
    let find = |id: &str| {
        let refs = seen["refs"].as_array().unwrap().iter();
        let found = refs.clone().find(|one| one["id"] == id);
        found.map(|one| (one["title"].clone(), one["state"].clone()))
    };
    assert_eq!(find(&ada), Some((json!(""), json!("outside"))), "{seen}");
    assert_eq!(find(&bea), Some((json!("Bea"), json!("published"))));
    // It stays when something else is saved.
    let next = json!({ "set": { "title": "Hello again" } });
    paul.patch(&path, next).await.expect(200);
    let after = olga.get(&path).await.expect(200).json();
    assert_eq!(after["data"]["by"], by, "{after}");
}
