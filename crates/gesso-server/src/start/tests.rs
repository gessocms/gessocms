use crate::testkit::{App, Person, SITE};
use gesso_core::content::new_id;
use serde_json::{json, Value};

const MADE_UP: &str = "hello@example.com";

async fn portfolio() -> (App, Person) {
    of("portfolio").await
}

async fn of(starter: &str) -> (App, Person) {
    let app = App::new().await;
    crate::templates::apply(&app.pool, SITE, starter)
        .await
        .unwrap();
    let owner = app.person("ann", "owner").await;
    (app, owner)
}

/// `slug: what is made up` of every page. Promises are left out.
fn pages(start: &Value) -> Vec<String> {
    let pages = start["pages"].as_array().unwrap().iter();
    pages
        .map(|page| {
            let left = page["left"].as_array().unwrap().iter();
            let left = left.filter(|left| left["what"] != "claim");
            let left: Vec<_> = left.map(|left| left["text"].as_str().unwrap()).collect();
            format!("{}: {}", page["slug"].as_str().unwrap(), left.join(", "))
        })
        .collect()
}

fn own(mail: &str) -> Value {
    json!({ "facts": [{ "what": "mail", "was": MADE_UP, "now": mail }] })
}

async fn text(app: &App, sql: &str) -> String {
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_owned()))
        .fetch_one(&app.pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn own_facts_go_everywhere_and_come_back_as_one_change() {
    let (app, owner) = portfolio().await;
    let start = owner.get("/sites/s/start").await.expect(200).json();
    assert_eq!(start["online"], false);
    assert_eq!(start["facts"], json!([{ "text": MADE_UP, "what": "mail" }]));
    assert_eq!(
        pages(&start),
        [": ", "about: ", "contact: hello@example.com"]
    );
    let contact = &start["pages"][2];
    assert_eq!(contact["left"][0]["pageId"], contact["id"]);
    assert!(contact["left"][0]["nodeId"].is_string(), "{contact}");

    let path = "/sites/s/start/facts";
    let filled = owner.post(path, own(" rosa@flowers.test ")).await;
    let filled = filled.expect(200).json();
    assert_eq!(pages(&filled), [": ", "about: ", "contact: "]);
    assert_eq!(filled["facts"], json!([]));
    assert_eq!(filled["filled"]["places"], 1);
    let sql = "SELECT tree_json || seo_json FROM pages WHERE slug = 'contact'";
    let now = text(&app, sql).await;
    assert!(now.contains("mailto:rosa@flowers.test") && !now.contains(MADE_UP));
    assert_eq!(app.audit("site.facts%").await.len(), 1);

    let undo = json!({ "id": filled["filled"]["id"] });
    let back = owner.post("/sites/s/start/undo", undo.clone()).await;
    let back = back.expect(200).json();
    assert_eq!(back["kept"], 0);
    assert_eq!(back["filled"], Value::Null);
    assert_eq!(pages(&back), pages(&start));
    assert!(text(&app, sql).await.contains("mailto:hello@example.com"));
    // Once is enough.
    owner.post("/sites/s/start/undo", undo).await.expect(404);
}

/// Whoever types the telephone number, the hours and the address of a shop has
/// a front page and a page to contact it, with a link to call and a map.
#[tokio::test]
async fn three_facts_make_a_local_business_ready() {
    let (app, owner) = of("local-business").await;
    let start = owner.get("/sites/s/start").await.expect(200).json();
    let what = |list: &Value| -> Vec<String> {
        let list = list.as_array().unwrap().iter();
        list.map(|one| one["what"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(what(&start["facts"]), ["phone", "hours", "address"]);
    // Prices are for the owner to write. The front page has a button there.
    let id = |slug: &str| {
        let pages = start["pages"].as_array().unwrap();
        pages.iter().find(|page| page["slug"] == slug).unwrap()["id"].clone()
    };
    let leads = start["pages"][0]["leads"].as_array().unwrap();
    assert!(
        leads.contains(&id("prices")) && !leads.contains(&id("")),
        "{start}"
    );
    let sql = "SELECT group_concat(tree_json || seo_json, ',') FROM
                 (SELECT tree_json, seo_json FROM pages ORDER BY id)";
    let before = text(&app, sql).await;

    let own = [
        "+351 21 000 00 00",
        "Every day, 8:00 to 20:00",
        "Rua do Sol 7, Porto",
    ];
    let facts = start["facts"].as_array().unwrap().iter().zip(own);
    let facts =
        facts.map(|(was, now)| json!({ "what": was["what"], "was": was["text"], "now": now }));
    let facts = json!({ "facts": facts.collect::<Vec<_>>() });
    let filled = owner.post("/sites/s/start/facts", facts).await;
    let filled = filled.expect(200).json();
    assert_eq!(filled["facts"], json!([]));
    let left = |slug: &str| {
        let pages = filled["pages"].as_array().unwrap();
        what(&pages.iter().find(|page| page["slug"] == slug).unwrap()["left"])
    };
    assert_eq!(left(""), [""; 0]);
    assert_eq!(left("contact"), [""; 0]);
    assert_eq!(left("prices"), ["price", "price", "price", "claim"]);

    let now = text(&app, sql).await;
    for gone in ["0555", "Garden Street", "Tuesday to Saturday"] {
        assert!(!now.contains(gone), "{gone}");
    }
    assert_eq!(now.matches("tel:+351210000000").count(), 2);
    let map = "https://maps.google.com/maps?q=Rua+do+Sol+7%2C+Porto&output=embed";
    assert_eq!(now.matches(map).count(), 1);

    let undo = json!({ "id": filled["filled"]["id"] });
    owner.post("/sites/s/start/undo", undo).await.expect(200);
    assert_eq!(text(&app, sql).await, before);
}

/// What the check before publishing calls made up is what this list says.
#[tokio::test]
async fn every_starter_says_what_is_made_up_on_its_pages() {
    for starter in crate::templates::list().unwrap() {
        let (_app, owner) = of(&starter.id).await;
        let start = owner.get("/sites/s/start").await.expect(200).json();
        for page in start["pages"].as_array().unwrap() {
            let id = page["id"].as_str().unwrap();
            let checks = owner.get(&format!("/pages/{id}/checks")).await;
            let checks = checks.expect(200).json();
            let found = checks["findings"].as_array().unwrap().iter();
            let mut found: Vec<String> = found
                .filter_map(|found| found["samples"].as_array())
                .flatten()
                .map(|sample| sample["text"].as_str().unwrap().to_owned())
                .collect();
            let left = page["left"].as_array().unwrap().iter();
            let mut left: Vec<String> = left
                .filter(|left| left["what"] != "mail")
                .map(|left| left["text"].as_str().unwrap().to_owned())
                .collect();
            found.sort();
            left.sort();
            assert_eq!(left, found, "{} {}", starter.id, page["slug"]);
        }
    }
}

#[tokio::test]
async fn a_page_that_was_edited_since_keeps_its_edits() {
    let (app, owner) = portfolio().await;
    let filled = owner
        .post("/sites/s/start/facts", own("rosa@flowers.test"))
        .await;
    let filled = filled.expect(200).json();
    let page = filled["pages"][2]["id"].as_str().unwrap();
    owner
        .patch(&format!("/pages/{page}"), json!({ "title": "Write to me" }))
        .await
        .expect(200);
    let undo = json!({ "id": filled["filled"]["id"] });
    let back = owner
        .post("/sites/s/start/undo", undo)
        .await
        .expect(200)
        .json();
    assert_eq!(back["kept"], 1);
    let title = text(&app, "SELECT title FROM pages WHERE slug = 'contact'").await;
    assert_eq!(title, "Write to me");
}

/// A colleague wrote a line with the example in it. With one's own address it
/// went online; taken back, the line is the colleague's again.
#[tokio::test]
async fn a_line_that_comes_back_is_still_by_whoever_wrote_it() {
    let (app, owner) = portfolio().await;
    let ben = app.person("ben", "editor").await;
    let start = owner.get("/sites/s/start").await.expect(200).json();
    let page = start["pages"][1]["id"].as_str().unwrap();
    let line = json!({ "id": new_id(), "kind": "text", "children": [],
        "props": { "text": format!("Ask {MADE_UP}") } });
    let patch = json!([{ "op": "insert", "parent": page, "index": 0, "node": line }]);
    let changes = format!("/sites/s/pages/{page}/changes");
    let body = json!({ "keep": true, "patch": patch });
    ben.post(&changes, body).await.expect(201);
    let filled = owner.post("/sites/s/start/facts", own("rosa@flowers.test"));
    let filled = filled.await.expect(200).json();
    let path = format!("/pages/{page}");
    owner.publish(&path).await.expect(200);
    let undo = json!({ "id": filled["filled"]["id"] });
    owner.post("/sites/s/start/undo", undo).await.expect(200);
    let checks = owner
        .get(&format!("{path}/checks"))
        .await
        .expect(200)
        .json();
    let names = checks["waiting"].as_array().unwrap().iter();
    let names: Vec<_> = names.map(|who| who["name"].clone()).collect();
    assert_eq!(names, ["ben"], "{checks}");
}

#[tokio::test]
async fn what_stands_on_every_page_counts_for_every_page() {
    let (app, owner) = portfolio().await;
    let mut look = owner.get("/sites/s/appearance").await.expect(200).json();
    look["footer"] = json!({ "show": true, "text": "Write to hello@example.com.", "menu": true });
    owner.put("/sites/s/appearance", look).await.expect(200);
    let start = owner.get("/sites/s/start").await.expect(200).json();
    let everywhere = [
        ": hello@example.com",
        "about: hello@example.com",
        "contact: hello@example.com",
    ];
    assert_eq!(pages(&start), everywhere);

    let filled = owner
        .post("/sites/s/start/facts", own("rosa@flowers.test"))
        .await;
    let filled = filled.expect(200).json();
    assert_eq!(pages(&filled), [": ", "about: ", "contact: "]);
    assert_eq!(filled["filled"]["places"], 2);
    let look = owner.get("/sites/s/appearance").await.json();
    assert_eq!(look["footer"]["text"], "Write to rosa@flowers.test.");
    let undo = json!({ "id": filled["filled"]["id"] });
    let back = owner
        .post("/sites/s/start/undo", undo)
        .await
        .expect(200)
        .json();
    assert_eq!(pages(&back), everywhere);
    drop(app);
}

/// The words around the pages are on the site at once, for whoever puts them
/// there or takes them back.
#[tokio::test]
async fn words_on_every_page_need_the_approval_that_the_site_asks_for() {
    let (_app, owner) = portfolio().await;
    let mut look = owner.get("/sites/s/appearance").await.expect(200).json();
    look["footer"] = json!({ "show": true, "text": "Write to hello@example.com.", "menu": true });
    owner.put("/sites/s/appearance", look).await.expect(200);
    let ask = async |on: bool| {
        let policy = json!({ "requireApproval": on });
        owner.put("/sites/s/policy", policy).await.expect(200);
    };
    // Nobody sees it before the first page is online.
    ask(true).await;
    let path = "/sites/s/start/facts";
    let start = owner.post(path, own("rosa@flowers.test")).await;
    let start = start.expect(200).json();
    ask(false).await;
    let page = format!("/pages/{}", start["pages"][0]["id"].as_str().unwrap());
    owner.publish(&page).await.expect(200);
    ask(true).await;
    let undo = json!({ "id": start["filled"]["id"] });
    let refused = owner.post("/sites/s/start/undo", undo.clone()).await;
    assert_eq!(refused.expect(409).json()["error"], "approval_required");
    ask(false).await;
    owner.post("/sites/s/start/undo", undo).await.expect(200);
    ask(true).await;
    let refused = owner.post(path, own("rosa@flowers.test")).await;
    assert_eq!(refused.expect(409).json()["error"], "approval_required");
}

#[tokio::test]
async fn only_a_sample_is_replaced_and_only_by_a_fact() {
    let (app, owner) = portfolio().await;
    let path = "/sites/s/start/facts";
    for mail in ["", "nobody", "a@b <script>", &"a".repeat(201)] {
        let refused = owner.post(path, own(mail)).await.expect(422).json();
        assert_eq!(refused["field"], "facts.0", "{mail}");
    }
    let other = json!({ "facts": [{ "what": "mail", "was": "a", "now": "rosa@flowers.test" }] });
    owner.post(path, other).await.expect(422);
    let writer = app.person("will", "contributor").await;
    writer.get("/sites/s/start").await.expect(403);
    writer
        .post(path, own("rosa@flowers.test"))
        .await
        .expect(403);
}
