use crate::testkit::{App, Person, SITE};
use axum::http::Method;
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

/// `slug: made-up mail addresses` of every page.
fn pages(start: &Value) -> Vec<String> {
    let pages = start["pages"].as_array().unwrap().iter();
    pages
        .map(|page| {
            let left = page["left"].as_array().unwrap().iter();
            let left = left.filter(|left| left["what"] == "mail");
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
/// them everywhere, with a link to call. What the example says about its flowers
/// is still counted, and the map waits for a yes.
#[tokio::test]
async fn three_facts_go_everywhere_in_a_local_business() {
    let (app, owner) = of("local-business").await;
    let start = owner.get("/sites/s/start").await.expect(200).json();
    let what = |list: &Value| -> Vec<String> {
        let list = list.as_array().unwrap().iter();
        list.map(|one| one["what"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(what(&start["facts"]), ["phone", "hours", "address"]);
    // The front page has no button to the prices, which are for the owner to
    // write first.
    let id = |slug: &str| {
        let pages = start["pages"].as_array().unwrap();
        pages.iter().find(|page| page["slug"] == slug).unwrap()["id"].clone()
    };
    let leads = start["pages"][0]["leads"].as_array().unwrap();
    assert!(leads == &[id("contact")], "{start}");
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
    let count = |slug: &str, what: &str| left(slug).iter().filter(|one| *one == what).count();
    assert_eq!((count("", "text"), count("", "picture")), (11, 4));
    assert_eq!(left("contact"), [""; 0]);
    let of = ["price", "claim", "text", "picture"].map(|what| count("prices", what));
    assert_eq!(of, [3, 7, 7, 3]);

    let now = text(&app, sql).await;
    // All of the number: an id has four digits of it by chance now and then.
    for gone in [
        "0555 0100",
        "05550100",
        "Garden Street",
        "Tuesday to Saturday",
    ] {
        assert!(before.contains(gone), "{gone}");
        assert!(!now.contains(gone), "{gone}");
    }
    assert_eq!(now.matches("tel:+351210000000").count(), 2);
    // Nobody asked for a map from Google.
    assert!(!now.contains("google"), "{now}");

    let undo = json!({ "id": filled["filled"]["id"] });
    owner.post("/sites/s/start/undo", undo).await.expect(200);
    assert_eq!(text(&app, sql).await, before);

    assert_eq!(
        (&start["map"], &filled["map"]),
        (&json!(true), &json!(true))
    );
    let address =
        json!({ "what": "address", "was": "12 Garden Street", "now": "Rua do Sol 7, Porto" });
    let with_map = json!({ "facts": [address], "map": true });
    let filled = owner.post("/sites/s/start/facts", with_map).await;
    filled.expect(200);
    let now = text(&app, sql).await;
    let map = "https://maps.google.com/maps?q=Rua+do+Sol+7%2C+Porto&output=embed";
    assert_eq!(now.matches(map).count(), 1);
}

/// The ready-made section with the opening hours says the same time as many a
/// shop. Whoever gave it as their own is not asked for it again.
#[tokio::test]
async fn hours_that_an_example_has_too_are_ones_own_once_they_are_given() {
    let (_app, owner) = of("local-business").await;
    let page = |slug: &str| json!({ "title": "Find us", "slug": slug, "layout": "contact" });
    let hours = |checks: &Value| {
        let found = checks["findings"].as_array().unwrap().iter();
        let samples = found.filter_map(|f| f["samples"].as_array()).flatten();
        samples.filter(|sample| sample["what"] == "hours").count()
    };
    let checks = |made: Value| {
        let owner = &owner;
        async move {
            let path = format!("/pages/{}/checks", made["id"].as_str().unwrap());
            owner.get(&path).await.expect(200).json()
        }
    };
    let made = owner.post("/pages", page("before")).await.expect(201);
    assert_eq!(hours(&checks(made.json()).await), 2);

    let was = "Tuesday to Saturday, 9:00 to 18:00";
    let own = json!({ "what": "hours", "was": was, "now": "Monday to Friday, 9:00 to 18:00" });
    let filled = owner.post("/sites/s/start/facts", json!({ "facts": [own] }));
    filled.await.expect(200);
    let made = owner.post("/pages", page("after")).await.expect(201).json();
    assert!(made["root"].to_string().contains("9:00 to 18:00"));
    assert_eq!(hours(&checks(made).await), 0);
}

/// Many a shop is open as the example says. Typed in, those hours are its own,
/// for the list of what is left and for search engines, until it empties the field.
#[tokio::test]
async fn hours_like_those_of_the_example_are_ones_own_once_somebody_says_so() {
    let (app, owner) = of("local-business").await;
    let site = json!({ "publicUrl": "https://rosa.test", "name": "Rosa" });
    owner.patch("/sites/s", site).await.expect(200);
    let start = owner.get("/sites/s/start").await.expect(200).json();
    let facts = start["facts"].as_array().unwrap().clone();
    let was = |what: &str| facts.iter().find(|f| f["what"] == what).unwrap()["text"].clone();
    let left = |start: &Value, what: &str| {
        let mut facts = start["facts"].as_array().unwrap().iter();
        facts.any(|fact| fact["what"] == what)
    };
    let say = |what: &str, now: Value| {
        let facts = json!({ "facts": [{ "what": what, "was": was(what), "now": now }] });
        let owner = &owner;
        async move {
            owner
                .post("/sites/s/start/facts", facts)
                .await
                .expect(200)
                .json()
        }
    };
    let now = say("hours", was("hours")).await;
    assert!(!left(&now, "hours"), "{now}");
    // Nobody has the telephone number of the example.
    let now = say("phone", was("phone")).await;
    assert!(left(&now, "phone") && !left(&now, "hours"), "{now}");
    say("address", json!("Rua do Sol 7, Porto")).await;

    let online = async || {
        let ids = "SELECT id FROM pages WHERE page_kind IN ('page', 'part')";
        let ids: Vec<String> = sqlx::query_scalar(ids).fetch_all(&app.pool).await.unwrap();
        for id in ids {
            gesso_db::published::publish_page(&app.pool, &id)
                .await
                .unwrap();
        }
        assert_eq!(crate::publish::owe(&app.state).pay().await, "ok");
        std::fs::read_to_string(app.state.public_dir.join("index.html")).unwrap()
    };
    let home = online().await;
    assert!(home.contains("\"opens\":\"09:00\""), "{home}");
    assert!(!home.contains("\"telephone\""));
    let now = say("hours", json!("")).await;
    assert!(!now["own"].to_string().contains("hours"), "{now}");
    assert!(!online().await.contains("\"opens\""));
}

/// Most starters have a number and no mail address. A page asks for one only
/// while nobody can call, and one that is given goes where a page asks for it.
#[tokio::test]
async fn a_mail_address_has_a_field_and_no_page_asks_for_it_beside_a_number() {
    let (_app, owner, start) = made_from("local-business").await;
    let site = start.split('/').nth(2).unwrap();
    let path = format!("{start}/facts");
    let details = async || owner.get(&path).await.expect(200).json();
    let asked = json!([{ "what": "mail", "text": "Your mail address" }]);
    assert_eq!(details().await["asks"], asked);
    let made = async |title: &str| {
        let page = json!({ "site_id": site, "title": title, "layout": "about" });
        let page = owner.post("/pages", page).await.expect(201).json();
        format!("/pages/{}", page["id"].as_str().unwrap())
    };
    let says = async |page: &str| owner.get(page).await.expect(200).json()["root"].to_string();
    let say = async |facts: Value| owner.post(&path, facts).await.expect(200).json();
    let first = made("First").await;
    assert!(says(&first).await.contains("Your mail address"));

    say(put("phone", "0555 0100", "0912 345")).await;
    let second = made("Second").await;
    let words = says(&second).await;
    assert!(
        words.contains("tel:0912345") && !words.contains("mail"),
        "{words}"
    );

    let was = "Your mail address";
    let now = say(put("mail", was, "rosa@flowers.test")).await;
    assert_eq!(now["asks"], json!([]), "{now}");
    assert_eq!(details().await["asks"], json!([]));
    let link = "mailto:rosa@flowers.test";
    let words = says(&first).await;
    assert!(words.contains(link) && !words.contains(was), "{words}");
    assert_eq!(says(&second).await.matches("rosa@").count(), 0);
    let third = made("Third").await;
    assert!(says(&third).await.contains(link));

    for own in ["lily@flowers.test", "hello@flowers.test"] {
        say(put("mail", was, own)).await;
        for page in [&first, &third] {
            let words = says(page).await;
            assert!(words.contains(&format!("mailto:{own}")), "{words}");
            assert_eq!(words.matches("@flowers").count(), 2, "{words}");
        }
    }
    // Taken back, it is not made up again on a page that has had it from the start.
    let now = say(put("mail", was, "")).await;
    assert_eq!(now["asks"], asked);
    assert!(says(&first).await.contains(was));
    assert!(says(&third).await.contains("mailto:hello@flowers.test"));
}

/// Without a page that asks for it, a section that comes later has it.
#[tokio::test]
async fn a_mail_address_that_no_page_says_yet_is_known_until_another_one_is_written() {
    let (_app, owner, start) = made_from("local-business").await;
    let site = start.trim_end_matches("/start");
    let facts = put("mail", "Your mail address", "rosa@flowers.test");
    let path = format!("{start}/facts");
    owner.post(&path, facts).await.expect(200);
    let known = async || {
        let own = owner
            .get(&format!("{site}/sections"))
            .await
            .expect(200)
            .json();
        own["texts"]["call"]["mail"].clone()
    };
    assert_eq!(known().await, "rosa@flowers.test");
    let look_at = format!("{site}/appearance");
    let mut look = owner.get(&look_at).await.expect(200).json();
    look.as_object_mut().unwrap().remove("offline");
    let button = json!({ "label": "Write", "href": "mailto:new@flowers.test" });
    look["header"]["button"] = button;
    owner.put(&look_at, look).await.expect(200);
    assert_eq!(known().await, Value::Null);
}

/// What the check before publishing calls made up is what this list says.
#[tokio::test]
async fn every_starter_says_what_is_made_up_on_its_pages() {
    for starter in crate::templates::list(None).unwrap() {
        let (_app, owner) = of(&starter.id).await;
        let start = owner.get("/sites/s/start").await.expect(200).json();
        for page in start["pages"].as_array().unwrap() {
            let id = page["id"].as_str().unwrap();
            let checks = owner.get(&format!("/pages/{id}/checks")).await;
            let checks = checks.expect(200).json();
            let found = checks["findings"].as_array().unwrap().iter();
            let mut found: Vec<String> = found
                .filter(|found| found["code"] == "sample_fact")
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

/// The same line, which visitors have read. The correction of an address is of
/// whoever makes it. Without the address, the line of the colleague is back.
#[tokio::test]
async fn a_corrected_fact_leaves_the_line_to_whoever_wrote_it() {
    let (app, owner) = portfolio().await;
    let ben = app.person("ben", "editor").await;
    let start = owner.get("/sites/s/start").await.expect(200).json();
    let page = start["pages"][1]["id"].as_str().unwrap();
    let line = json!({ "id": new_id(), "kind": "text", "children": [],
        "props": { "text": format!("Ask {MADE_UP}") } });
    let patch = json!([{ "op": "insert", "parent": page, "index": 0, "node": line }]);
    let body = json!({ "keep": true, "patch": patch });
    let changes = format!("/sites/s/pages/{page}/changes");
    ben.post(&changes, body).await.expect(201);
    let path = "/sites/s/start/facts";
    owner.post(path, own("rosa@flowers.test")).await.expect(200);
    owner.publish(&format!("/pages/{page}")).await.expect(200);
    let wrote: [(&str, &[&str]); 2] = [("rose@flowers.test", &[]), ("", &["ben"])];
    for (mail, others) in wrote {
        owner.post(path, own(mail)).await.expect(200);
        let checks = format!("/pages/{page}/checks");
        let checks = owner.get(&checks).await.expect(200).json();
        let names = checks["waiting"].as_array().unwrap().iter();
        let names: Vec<_> = names.map(|who| who["name"].clone()).collect();
        assert_eq!(names, others, "{mail}: {checks}");
    }
}

/// Nobody puts a colleague's words online from Home without having seen them.
/// A plan of theirs does not end that way either.
#[tokio::test]
async fn a_new_site_does_not_go_online_with_what_nobody_was_shown() {
    let (app, owner) = portfolio().await;
    let ben = app.person("ben", "editor").await;
    let filled = owner.post("/sites/s/start/facts", own("rosa@flowers.test"));
    let start = filled.await.expect(200).json();
    let id = |at: usize| start["pages"][at]["id"].as_str().unwrap().to_owned();
    let (home, about) = (id(0), id(1));
    let line = json!({ "id": new_id(), "kind": "text", "children": [],
        "props": { "text": "Closed for good" } });
    let patch = json!([{ "op": "insert", "parent": about, "index": 0, "node": line }]);
    let changes = format!("/sites/s/pages/{about}/changes");
    let body = json!({ "keep": true, "patch": patch });
    ben.post(&changes, body).await.expect(201);
    let start = owner.get("/sites/s/start").await.expect(200).json();
    let held = |start: &Value| -> Vec<Value> {
        let pages = start["pages"].as_array().unwrap().iter();
        pages.map(|page| page["held"].clone()).collect()
    };
    assert_eq!(held(&start), [false, true, false]);

    let all = json!({ "with": [about] });
    let publish = format!("/pages/{home}/publish");
    let no = owner.post(&publish, all).await.expect(409).json();
    assert_eq!(no["error"], "look_first");
    assert_eq!(no["id"], *about);
    assert_eq!(no["by"], json!(["ben"]), "{no}");
    let alone = format!("/pages/{about}/publish");
    let no = owner.post(&alone, json!({})).await.expect(409).json();
    assert_eq!(no["error"], "look_first");
    let start = owner.get("/sites/s/start").await.expect(200).json();
    assert_eq!(start["online"], false, "one of them holds all back");

    owner
        .post(&publish, json!({ "with": [] }))
        .await
        .expect(200);
    let start = owner.get("/sites/s/start").await.expect(200).json();
    assert_eq!(start["online"], true);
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
        "contact: hello@example.com, hello@example.com",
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
    // They ask somebody else to put it online.
    writer.get("/sites/s/start").await.expect(200);
    writer
        .post(path, own("rosa@flowers.test"))
        .await
        .expect(200);
}

/// A new site, made the way the first screen does it.
async fn made_from(starter: &str) -> (App, Person, String) {
    let app = App::new().await;
    sqlx::query("DELETE FROM sites")
        .execute(&app.pool)
        .await
        .unwrap();
    let owner = app.person("ann", "owner").await;
    let body = json!({ "title": "Casa Lume", "starter": starter });
    let home = owner.post("/pages", body).await.expect(201).json();
    let site = home["siteId"].as_str().unwrap().to_owned();
    (app, owner, format!("/sites/{site}/start"))
}

fn put(what: &str, was: &str, now: &str) -> Value {
    json!({ "facts": [{ "what": what, "was": was, "now": now }] })
}

/// Slugs of the pages that nothing keeps from going online.
fn free(start: &Value) -> Vec<&str> {
    let pages = start["pages"].as_array().unwrap().iter();
    let free = pages.filter(|page| {
        let left = page["left"].as_array().unwrap();
        page["held"] == false && left.iter().all(|left| left["holds"] == false)
    });
    free.map(|page| page["slug"].as_str().unwrap()).collect()
}

/// Nobody goes online as somebody else's shop: with facts that are made up,
/// with the words of a trade that they did not choose, or with prices and
/// promises that nobody has looked at. The panel says the same of each page.
#[tokio::test]
async fn only_the_words_of_the_chosen_trade_go_online_by_themselves() {
    for starter in crate::templates::list(None).unwrap() {
        let id = &starter.id;
        let (app, owner, path) = made_from(id).await;
        let mut start = owner.get(&path).await.expect(200).json();
        // An empty page, and one that only says "What is new in Casa Lume".
        let none: &[&str] = match &**id {
            "blank" | "changelog" => &[""],
            // Only a heading above a list. Its dates are checked one by one.
            "club" => &["dates"],
            _ => &[],
        };
        assert_eq!(free(&start), none, "{id} with the facts of the example");

        for fact in start["facts"].as_array().unwrap().clone() {
            let (what, was) = (
                fact["what"].as_str().unwrap(),
                fact["text"].as_str().unwrap(),
            );
            let now = match what {
                "phone" => "+351 21 000 00 00",
                "hours" => "Every day, 8:00 to 20:00",
                "address" => "Rua do Sol 7, Porto",
                _ => "rosa@flowers.test",
            };
            let fill = format!("{path}/facts");
            let filled = owner.post(&fill, put(what, was, now)).await;
            start = filled.expect(200).json();
        }
        assert_eq!(start["facts"], json!([]), "{id}");
        let expected: &[&str] = match &**id {
            "local-business"
            | "local-business-hair"
            | "local-business-food"
            | "local-business-repairs" => &["", "contact"],
            // What it says there is a suggestion for the trade. Its prices are not.
            "restaurant" => &["", "book"],
            _ => none,
        };
        assert_eq!(free(&start), expected, "{id} with facts of its owner");

        // What the panel of a page takes along by itself is among these, or
        // has nothing of the example but the line below every page.
        for page in start["pages"].as_array().unwrap() {
            let checks = owner
                .get(&format!("/pages/{}/checks", page["id"].as_str().unwrap()))
                .await;
            let checks = checks.expect(200).json();
            for offer in checks["drafts"].as_array().unwrap() {
                let pages = start["pages"].as_array().unwrap().iter();
                let Some(same) = pages.clone().find(|page| page["id"] == offer["id"]) else {
                    continue;
                };
                let own = same["left"].as_array().unwrap().iter();
                let mut own = own.filter(|left| !left["pageId"].is_null());
                let held = own.any(|left| left["holds"] == true);
                assert_eq!(offer["ready"], !held, "{id}: {offer}");
            }
        }

        // The same pages on a site that nobody chose a trade for.
        sqlx::query("UPDATE sites SET settings_json = json_remove(settings_json, '$.starter')")
            .execute(&app.pool)
            .await
            .unwrap();
        let start = owner.get(&path).await.expect(200).json();
        assert_eq!(free(&start), none, "{id} without a trade");
    }
}

/// Each fact is stored as soon as it is typed. It can be corrected, and put
/// back, and one step takes back all of them.
#[tokio::test]
async fn facts_that_are_typed_one_after_the_other_are_one_change() {
    let (app, owner, path) = made_from("local-business-hair").await;
    let sql = "SELECT group_concat(tree_json || seo_json, ',') FROM
                 (SELECT tree_json, seo_json FROM pages ORDER BY id)";
    let before = text(&app, sql).await;
    let fill = format!("{path}/facts");
    let send = async |what: &str, was: &str, now: &str| {
        owner
            .post(&fill, put(what, was, now))
            .await
            .expect(200)
            .json()
    };
    send("phone", "0555 0100", "0201 118").await;
    send("address", "12 Garden Street", "3 Mil Lane").await;
    let filled = send("address", "12 Garden Street", "3 Mill Lane").await;
    let own = json!([
        { "what": "phone", "text": "0555 0100", "now": "0201 118" },
        { "what": "address", "text": "12 Garden Street", "now": "3 Mill Lane" },
    ]);
    assert_eq!(filled["own"], own);
    let now = text(&app, sql).await;
    assert!(now.contains("tel:0201118") && now.contains("3 Mill Lane"));
    assert!(!now.contains("3 Mil Lane") && !now.contains("12 Garden Street"));
    let rows = "SELECT CAST(count(*) AS TEXT) FROM fact_fills";
    assert_eq!(text(&app, rows).await, "1");

    // The short list has them too, for the settings of a site that is online.
    let short = owner.get(&fill).await.expect(200).json();
    assert_eq!(short["own"], own);
    let left = short["facts"].as_array().unwrap();
    assert!(left.iter().any(|fact| fact["what"] == "hours"), "{short}");
    let writer = app.person("will", "contributor").await;
    writer.get(&fill).await.expect(200);

    // The map can be asked for afterwards, and declined again.
    let map = "https://maps.google.com/maps?q=3+Mill+Lane&output=embed";
    for (on, count) in [(true, 1), (false, 0), (true, 1)] {
        let shown = owner.post(&fill, json!({ "map": on })).await;
        let shown = shown.expect(200).json();
        assert_eq!((&shown["map"], &shown["mapOn"]), (&json!(true), &json!(on)));
        assert_eq!(text(&app, sql).await.matches(map).count(), count);
    }

    // Emptied: the example is back in this one place.
    let filled = send("phone", "0555 0100", "").await;
    assert_eq!(filled["facts"][0]["text"], "0555 0100");
    assert!(text(&app, sql).await.contains("tel:05550100"));

    let undo = json!({ "id": filled["filled"]["id"] });
    let back = owner.post(&format!("{path}/undo"), undo).await;
    assert_eq!(back.expect(200).json()["own"], json!([]));
    assert_eq!(text(&app, sql).await, before);
}

/// A page that somebody has edited since gets the correction, and keeps the rest.
#[tokio::test]
async fn a_fact_is_corrected_on_an_edited_page_too() {
    let (app, owner, path) = made_from("local-business").await;
    let fill = format!("{path}/facts");
    let filled = owner.post(&fill, put("address", "12 Garden Street", "3 Mil Lane"));
    let filled = filled.await.expect(200).json();
    let pages = filled["pages"].as_array().unwrap().iter();
    let contact = pages
        .clone()
        .find(|page| page["slug"] == "contact")
        .unwrap();
    let contact = contact["id"].as_str().unwrap();
    let title = json!({ "title": "Find us" });
    let contact = format!("/pages/{contact}");
    owner.patch(&contact, title).await.expect(200);
    let filled = owner.post(&fill, put("address", "12 Garden Street", "3 Mill Lane"));
    let filled = filled.await.expect(200).json();
    let sql = "SELECT title || tree_json || seo_json FROM pages WHERE slug = 'contact'";
    let now = text(&app, sql).await;
    assert!(now.starts_with("Find us") && now.contains("3 Mill Lane"));
    assert!(!now.contains("3 Mil Lane"));
    let shown = owner.post(&fill, json!({ "map": true })).await;
    assert_eq!(shown.expect(200).json()["mapOn"], true);
    assert!(text(&app, sql).await.contains("maps.google.com"));

    let undo = json!({ "id": filled["filled"]["id"] });
    let back = owner.post(&format!("{path}/undo"), undo).await;
    assert_eq!(back.expect(200).json()["kept"], 1);
    assert!(text(&app, sql).await.starts_with("Find us"));
}

/// Nothing is taken off a page behind the back of its owner. Home says what
/// leads nowhere, and which words are still ours, until it is settled.
#[tokio::test]
async fn home_names_what_is_open_on_a_site_that_is_online() {
    let (app, owner, start) = made_from("local-business-hair").await;
    let reminders = start.replace("/start", "/reminders");
    let look = || async { owner.get(&reminders).await.expect(200).json() };
    let nothing = json!({ "links": [], "menu": [], "ours": [], "around": [], "lists": [], "empty": [], "noLanguage": true });
    assert_eq!(look().await, nothing, "nobody visits it yet");
    let site = start.replace("/start", "");
    let chosen = json!({ "lang": "es" });
    owner.patch(&site, chosen).await.expect(200);
    assert_eq!(look().await["noLanguage"], false);

    let pages = owner.get(&start).await.expect(200).json()["pages"].clone();
    let id = |slug: &str| {
        let mut pages = pages.as_array().unwrap().iter();
        let page = pages.find(|page| page["slug"] == slug).unwrap();
        page["id"].as_str().unwrap().to_owned()
    };
    let (home, contact, prices) = (id(""), id("contact"), id("prices"));
    let open = |id: &str| format!("/pages/{id}");
    owner.publish(&open(&home)).await.expect(200);
    let now = look().await;
    let link = &now["links"][0];
    assert_eq!(now["links"].as_array().unwrap().len(), 1, "{now}");
    assert_eq!(
        (&link["page"]["id"], &link["on"]["id"], &link["says"]),
        (&json!(contact), &json!(home), &json!("Write to us")),
        "{now}"
    );
    assert_eq!(link["prices"], false);
    // The menu leads to both. No button or text leads to the prices.
    let [one] = &now["menu"].as_array().unwrap()[..] else {
        panic!("{now}");
    };
    assert_eq!(
        (&one["page"]["id"], &one["prices"]),
        (&json!(prices), &json!(true))
    );
    let ours = &now["ours"][0];
    assert_eq!(ours["page"]["id"], json!(home), "{now}");
    assert!(ours["texts"].as_u64() > Some(3), "{now}");
    assert!(ours["pictures"].as_u64() > Some(0), "{now}");
    // A number that nobody answers is no matter of taste, and not among the words.
    let facts = |now: &Value| -> Vec<String> {
        let facts = now["ours"][0]["facts"].as_array().unwrap().iter();
        facts
            .map(|one| one["text"].as_str().unwrap().to_owned())
            .collect()
    };
    let made_up = [
        "0555 0100",
        "Tuesday to Saturday, 9:00 to 18:00",
        "12 Garden Street",
    ];
    for fact in made_up {
        assert!(facts(&now).iter().any(|one| one == fact), "{fact}: {now}");
    }
    let place = &ours["facts"][0];
    assert_eq!(place["pageId"], json!(home), "{now}");
    let words = ours["texts"].clone();
    for (what, was, own) in [
        ("phone", made_up[0], "+351 21 000 00 00"),
        ("hours", made_up[1], "Every day, 8:00 to 20:00"),
        ("address", made_up[2], "Rua do Sol 7, Porto"),
    ] {
        let fill = format!("{start}/facts");
        owner.post(&fill, put(what, was, own)).await.expect(200);
    }
    assert_eq!(facts(&look().await).len(), facts(&now).len(), "a draft");
    owner.publish(&open(&home)).await.expect(200);
    let now = look().await;
    assert_eq!(facts(&now), [""; 0], "{now}");
    assert_eq!(now["ours"][0]["texts"], words);

    // A link inside a text counts too, and says why its page waits.
    let site = reminders.split('/').nth(2).unwrap();
    let text = json!({ "id": gesso_core::content::new_id(), "kind": "text", "children": [],
        "props": { "rich": true, "text": "<p>See <a href=\"/prices#cuts\">our <b>prices</b></a>.</p>" } });
    let patch = json!([{ "op": "insert", "parent": home, "index": 0, "node": text }]);
    let body = json!({ "keep": true, "patch": patch });
    let changes = format!("/sites/{site}/pages/{home}/changes");
    owner.post(&changes, body).await.expect(201);
    assert_eq!(
        look().await["links"].as_array().unwrap().len(),
        1,
        "a draft"
    );
    owner.publish(&open(&home)).await.expect(200);
    let now = look().await;
    let links = now["links"].as_array().unwrap();
    let one = links
        .iter()
        .find(|link| link["page"]["id"] == json!(prices));
    let one = one.unwrap_or_else(|| panic!("{now}"));
    assert_eq!(
        (&one["says"], &one["prices"]),
        (&json!("our prices"), &json!(true))
    );

    owner.publish(&open(&contact)).await.expect(200);
    owner.publish(&open(&prices)).await.expect(200);
    let now = look().await;
    assert_eq!((&now["links"], &now["menu"]), (&json!([]), &json!([])));

    let writer = app.person("will", "contributor").await;
    writer.get(&reminders).await.expect(403);
}

/// A made-up mail address is one on every site that began with an example, also
/// where the words are for no trade.
#[tokio::test]
async fn home_names_a_made_up_address_without_a_trade_too() {
    let (_app, owner, start) = made_from("portfolio").await;
    let now = owner.get(&start).await.expect(200).json();
    for page in now["pages"].as_array().unwrap() {
        let page = format!("/pages/{}", page["id"].as_str().unwrap());
        owner.publish(&page).await.expect(200);
    }
    let reminders = start.replace("/start", "/reminders");
    let ours = owner.get(&reminders).await.expect(200).json()["ours"].clone();
    let [one] = &ours.as_array().unwrap()[..] else {
        panic!("{ours}");
    };
    assert_eq!(one["facts"][0]["text"], MADE_UP);
    assert_eq!((&one["texts"], &one["pictures"]), (&json!(0), &json!(0)));
}

/// What a button said when it was pressed is all that goes online: not a detail
/// that somebody has put back since.
#[tokio::test]
async fn nothing_of_the_example_goes_online_that_the_button_did_not_name() {
    let (app, owner, path) = made_from("local-business-hair").await;
    let fill = format!("{path}/facts");
    let mut start = Value::Null;
    for (what, was, now) in [
        ("phone", "0555 0100", "0201 118"),
        ("hours", "Tuesday to Saturday, 9:00 to 18:00", "Every day"),
        ("address", "12 Garden Street", "3 Mill Lane"),
    ] {
        let filled = owner.post(&fill, put(what, was, now)).await;
        start = filled.expect(200).json();
    }
    let page = |start: &Value, slug: &str| {
        let mut pages = start["pages"].as_array().unwrap().iter();
        pages.find(|page| page["slug"] == slug).unwrap().clone()
    };
    let id = |slug: &str| page(&start, slug)["id"].as_str().unwrap().to_owned();
    let (home, contact) = (id(""), id("contact"));
    let named = |start: &Value| {
        let both = [page(start, ""), page(start, "contact")];
        let left = both
            .iter()
            .flat_map(|page| page["left"].as_array().unwrap());
        let left = left.map(|one| json!({ "text": one["text"], "what": one["what"] }));
        json!({ "with": [contact], "example": left.collect::<Vec<_>>() })
    };
    let promised = named(&start);

    // Another tab takes the details back.
    let undo = json!({ "id": start["filled"]["id"] });
    let back = owner.post(&format!("{path}/undo"), undo).await;
    let back = back.expect(200).json();
    let publish = format!("/pages/{home}/publish");
    let no = owner.post(&publish, promised.clone()).await.expect(409);
    let no = no.json();
    assert_eq!((&no["error"], &no["id"]), (&json!("example"), &json!(home)));
    assert!(
        no["message"].as_str().unwrap().contains("0555 0100"),
        "{no}"
    );
    // Alone it is just as wrong on the page that goes along.
    let alone = json!({ "with": [home], "example": [] });
    let other = format!("/pages/{contact}/publish");
    owner.post(&other, alone).await.expect(409);
    assert_eq!(owner.get(&path).await.json()["online"], false);

    // Whoever is told may do so, and fewer than were named are no surprise.
    let mut all = named(&back);
    let more = json!({ "text": "Long gone", "what": "text" });
    all["example"].as_array_mut().unwrap().push(more);
    owner.post(&publish, all).await.expect(200);
    let sql = "SELECT CAST(count(*) AS TEXT) FROM pages WHERE published_at IS NOT NULL";
    assert_eq!(text(&app, sql).await, "2");
}

/// The people of the example are not people of the site, whatever else somebody
/// has written about them.
#[tokio::test]
async fn an_author_of_the_example_counts_until_the_name_is_changed() {
    let (app, owner, _) = made_from("blog").await;
    let sql = "SELECT id FROM items WHERE slug = 'ida-holm'";
    let author = format!("/items/{}", text(&app, sql).await);
    let left = async || {
        let checks = owner.get(&format!("{author}/checks")).await;
        let checks = checks.expect(200).json();
        let mut all = checks["findings"].as_array().unwrap().iter();
        let found = all.find(|found| found["code"] == "sample_fact")?;
        let samples = found["samples"].as_array().unwrap().iter();
        let samples = samples.map(|one| one["text"].as_str().unwrap().to_owned());
        Some(samples.collect::<Vec<_>>())
    };
    assert_eq!(left().await.unwrap()[0], "Ida Holm");
    let set = async |set: Value| {
        owner
            .patch(&author, json!({ "set": set }))
            .await
            .expect(200);
    };
    set(json!({ "role": "Bakes", "bio": "Up at four every day." })).await;
    assert_eq!(left().await.unwrap(), ["Ida Holm"]);
    set(json!({ "name": "Rosa Lima" })).await;
    assert_eq!(left().await, None);
}

/// The header and footer are what visitors read, without a draft in between.
#[tokio::test]
async fn facts_in_a_live_footer_need_what_the_appearance_needs() {
    let (app, owner) = portfolio().await;
    let writer = app.person("wim", "editor").await;
    sqlx::query("UPDATE users SET may_design = 0 WHERE name = 'wim'")
        .execute(&app.pool)
        .await
        .unwrap();
    let designer = app.person("dana", "editor").await;
    let look = "/sites/s/appearance";
    let mut doc = owner.get(look).await.expect(200).json();
    doc["footer"] = json!({ "show": true, "text": format!("Write to {MADE_UP}"), "menu": true });
    owner.put(look, doc).await.expect(200);
    let policy = json!({ "requireApproval": true });
    owner.put("/sites/s/policy", policy).await.expect(200);
    let (facts, undo) = ("/sites/s/start/facts", "/sites/s/start/undo");
    let footer = || async {
        let look = owner.get(look).await.expect(200).json();
        look["footer"]["text"].as_str().unwrap().to_owned()
    };
    let reason = [("x-gesso-approval-bypass", "Ann is alone today")];

    // Nobody can open the site yet, so there is nothing to approve.
    writer.post(facts, own("a@flowers.test")).await.expect(200);
    assert_eq!(footer().await, "Write to a@flowers.test");

    let start = owner.get("/sites/s/start").await.expect(200).json();
    let home = start["pages"][0]["id"].as_str().unwrap();
    let publish = format!("/pages/{home}/publish");
    let online = owner.call_with(Method::POST, &publish, json!({}), &reason);
    online.await.expect(200);
    let id = json!({ "id": start["filled"]["id"] });
    // Everybody can ask for it instead, also who only writes.
    for person in [&writer, &designer, &owner] {
        let no = person.post(facts, own("b@flowers.test")).await;
        assert_eq!(no.expect(409).json()["error"], "approval_required");
        person.post(undo, id.clone()).await.expect(409);
    }
    assert_eq!(footer().await, "Write to a@flowers.test");
    // The drafts stay as they are, too: all of it goes through or nothing.
    let drafts = "SELECT group_concat(tree_json) FROM pages";
    assert!(!text(&app, drafts).await.contains("b@flowers.test"));

    let body = own("b@flowers.test");
    let let_through = owner.call_with(Method::POST, facts, body, &reason);
    let_through.await.expect(200);
    assert_eq!(footer().await, "Write to b@flowers.test");
    let skipped = app.audit("approval.bypass").await;
    let skipped = skipped.last().unwrap().2.clone().unwrap();
    assert_eq!(skipped, "appearance.update: Ann is alone today");

    // Without the setting, a designer needs nobody. Whoever only writes still asks.
    let policy = json!({ "requireApproval": false });
    owner.put("/sites/s/policy", policy).await.expect(200);
    writer.post(undo, id.clone()).await.expect(409);
    designer.post(undo, id).await.expect(200);
    assert_eq!(footer().await, format!("Write to {MADE_UP}"));
}

/// Whoever types the address of the site meets the home page. Another page
/// online is a beginning.
#[tokio::test]
async fn a_site_is_online_with_its_home_page() {
    let (app, owner, start) = made_from("restaurant").await;
    let site = start.split('/').nth(2).unwrap().to_owned();
    let desk = format!("/sites/{site}/desk");
    let look = || async { owner.get(&start).await.expect(200).json() };
    let slugs = |start: &Value| -> Vec<String> {
        let pages = start["pages"].as_array().unwrap().iter();
        pages
            .map(|page| page["slug"].as_str().unwrap().to_owned())
            .collect()
    };
    let now = look().await;
    assert_eq!(
        (&now["online"], &now["begun"]),
        (&json!(false), &json!(false))
    );
    assert_eq!(slugs(&now), ["", "menu", "book"]);
    let id = |at: usize| now["pages"][at]["id"].as_str().unwrap().to_owned();
    let (home, menu) = (id(0), id(1));

    owner.publish(&format!("/pages/{menu}")).await.expect(200);
    let now = look().await;
    assert_eq!(
        (&now["online"], &now["begun"]),
        (&json!(false), &json!(true))
    );
    assert_eq!(slugs(&now), ["", "book"], "the menu is there already");
    let seen = owner.get(&desk).await.expect(200).json();
    assert_eq!(seen["homeWaits"], true, "{seen}");
    assert!(seen["url"].as_str().unwrap().ends_with("/menu/"), "{seen}");

    owner.publish(&format!("/pages/{home}")).await.expect(200);
    assert_eq!(look().await["online"], true);
    assert_eq!(
        owner.get(&desk).await.expect(200).json()["homeWaits"],
        false
    );
    drop(app);
}

/// A shop with a page for each branch, and a home page that nobody has published:
/// visitors do see something.
#[tokio::test]
async fn entries_with_pages_of_their_own_are_a_site_that_somebody_sees() {
    let app = App::new().await;
    let owner = app.person("ada", "owner").await;
    app.page("").await;
    let desk = format!("/sites/{SITE}/desk");
    let waits = || async { owner.get(&desk).await.expect(200).json()["homeWaits"].take() };
    assert_eq!(waits().await, false);
    let shops = json!({ "name": "Shops", "slug": "shops", "route": "shops" });
    let made = format!("/sites/{SITE}/collections");
    let shops = owner.post(&made, shops).await.expect(201).json();
    let of = format!("/collections/{}/items", shops["id"].as_str().unwrap());
    let shop = json!({ "slug": "harbour", "data": { "title": "Harbour" } });
    let shop = owner.post(&of, shop).await.expect(201).json();
    assert_eq!(waits().await, false);
    let item = format!("/items/{}", shop["id"].as_str().unwrap());
    owner.publish(&item).await.expect(200);
    assert_eq!(waits().await, true);
}

/// On somebody's own computer a site is online for nobody else, until it has an
/// address of its own or was sent to a host.
#[tokio::test]
async fn a_site_on_one_computer_does_not_say_that_visitors_see_it() {
    let app = App::new().await;
    let owner = app.person("ada", "owner").await;
    let home = app.page("").await;
    let set = |sql: &'static str| sqlx::query(sql).execute(&app.pool);
    set("UPDATE sites SET domain = ''").await.unwrap();
    let desk = || async { owner.get("/sites/s/desk").await.expect(200).json()["onlyHere"].take() };
    assert_eq!(desk().await, Value::Null, "nothing is online");
    let said = owner.publish(&format!("/pages/{home}")).await;
    assert_eq!(said.expect(200).json()["onlyHere"], true);
    assert_eq!(desk().await, true);

    set("UPDATE sites SET domain = 'oak.example'")
        .await
        .unwrap();
    assert_eq!(desk().await, Value::Null);
    set("UPDATE sites SET domain = ''").await.unwrap();
    assert_eq!(desk().await, true);
    set(
        "INSERT INTO deploy_targets (kind, config, auto_deploy, last_deployed_at, updated_at)
         VALUES ('webhook', '{}', 0, 1, 1)",
    )
    .await
    .unwrap();
    assert_eq!(desk().await, Value::Null);
    set("DELETE FROM deploy_targets").await.unwrap();
    for (origin, here) in [
        ("http://127.0.0.1:4747", true),
        ("https://cms.example", false),
        ("http://192.168.1.20:4747", false),
    ] {
        let mut state = app.state.clone();
        state.origin = origin.into();
        let said = crate::publish::only_here(&state, SITE).await.unwrap();
        assert_eq!(said, here, "{origin}");
    }
}

/// An address in the settings is a plan until the domain leads here. What shows
/// the site opens where it is until then.
#[tokio::test]
async fn the_site_opens_at_the_editor_until_somebody_comes_by_its_address() {
    let app = App::new().await;
    let owner = app.person("ada", "owner").await;
    let page = app.page("about").await;
    let path = format!("/pages/{page}");
    owner
        .patch(
            "/sites/s",
            json!({ "publicUrl": "https://www.oak.example" }),
        )
        .await
        .expect(200);
    let said = owner.publish(&path).await.expect(200).json();
    assert_eq!(said["url"], "https://www.oak.example/about/");
    assert_eq!(said["open"], "/about/");
    let opens = || async {
        let live = owner.get(&format!("{path}/live")).await.expect(200).json();
        let sites = owner.get("/sites").await.expect(200).json();
        [live["open"].clone(), sites["sites"][0]["openUrl"].clone()]
    };
    assert_eq!(opens().await, ["/about/", "/"]);

    // By another name, and to nothing that is there.
    app.come_by("oak.example", "/about/").await.expect(200);
    app.come_by("www.oak.example", "/nothing/")
        .await
        .expect(404);
    assert_eq!(opens().await, ["/about/", "/"]);
    app.come_by("www.oak.example", "/about/").await.expect(200);
    let public = ["https://www.oak.example/about/", "https://www.oak.example"];
    assert_eq!(opens().await, public);
}

/// A starter for one trade needs only the details of the place: what it says
/// on its home page is ours to suggest, and its prices stand on another page.
#[tokio::test]
async fn details_are_enough_for_the_home_page_of_a_trade() {
    for starter in ["restaurant", "local-business-hair", "local-business"] {
        let (_app, owner, start) = made_from(starter).await;
        let facts = owner.get(&start).await.expect(200).json()["facts"].clone();
        for fact in facts.as_array().unwrap() {
            let (what, was) = (
                fact["what"].as_str().unwrap(),
                fact["text"].as_str().unwrap(),
            );
            let own = match what {
                "phone" => "+351 21 000 00 00",
                "mail" => "ana@rosa.test",
                "hours" => "Every day, 8:00 to 20:00",
                _ => "Rua do Sol 7, Porto",
            };
            let fill = format!("{start}/facts");
            owner.post(&fill, put(what, was, own)).await.expect(200);
        }
        let pages = owner.get(&start).await.expect(200).json()["pages"].clone();
        let free = |page: &&Value| {
            let left = page["left"].as_array().unwrap();
            !left.iter().any(|left| left["holds"] == json!(true))
        };
        let free: Vec<&Value> = pages.as_array().unwrap().iter().filter(free).collect();
        assert_eq!(free[0]["slug"], "", "{starter}: {pages}");
        // Whatever goes online with it, no button on it leads to a page that waits.
        let ids: Vec<&Value> = free.iter().map(|page| &page["id"]).collect();
        let leads = free
            .iter()
            .flat_map(|page| page["leads"].as_array().unwrap());
        for led in leads {
            assert!(ids.contains(&led), "{starter}: {pages}");
        }
    }
}

/// What a page tells other websites about itself, and search engines about the
/// business. A page that went online before Gesso did so says it once somebody
/// publishes it again.
#[tokio::test]
async fn pages_tell_what_they_are_and_the_front_page_whose_they_are() {
    let (app, owner) = of("local-business").await;
    let site = json!({ "publicUrl": "https://rosa.test", "name": "Rosa" });
    owner.patch("/sites/s", site).await.expect(200);
    let facts = json!({ "facts": [
        { "what": "phone", "was": "+1 555 0100", "now": "+351 21 000 00 00" },
        { "what": "hours", "was": "Tuesday to Saturday, 9:00 to 18:00", "now": "Monday to Friday, 8:00 to 17:00" },
        { "what": "address", "was": "12 Garden Street", "now": "Rua do \"Sol\" 7, Porto" },
    ] });
    let start = owner.get("/sites/s/start").await.expect(200).json();
    let was = |what: &str| {
        let facts = start["facts"].as_array().unwrap().iter();
        let mut facts = facts.filter(|fact| fact["what"] == what);
        facts.next().unwrap()["text"].clone()
    };
    let mut facts = facts;
    for fact in facts["facts"].as_array_mut().unwrap() {
        fact["was"] = was(fact["what"].as_str().unwrap());
    }
    owner.post("/sites/s/start/facts", facts).await.expect(200);

    let all = "SELECT id FROM pages WHERE page_kind IN ('page', 'part') ORDER BY slug <> '', slug";
    let all: Vec<String> = sqlx::query_scalar(all).fetch_all(&app.pool).await.unwrap();
    let online = async |ids: &[String]| {
        for id in ids {
            gesso_db::published::publish_page(&app.pool, id)
                .await
                .unwrap();
        }
        assert_eq!(crate::publish::owe(&app.state).pay().await, "ok");
        app.same_as_a_full_build().await;
        std::fs::read_to_string(app.state.public_dir.join("index.html")).unwrap()
    };
    let old = "UPDATE sites SET tells_since = ?";
    let since = async |ms: i64| {
        sqlx::query(old).bind(ms).execute(&app.pool).await.unwrap();
    };
    since(gesso_db::now_ms() + 60_000).await;
    let home = online(&all).await;
    assert!(!home.contains("og:") && !home.contains("ld+json"), "{home}");
    since(gesso_db::now_ms()).await;
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    let home = online(&all[..1]).await;
    for tag in [
        "<meta property=\"og:url\" content=\"https://rosa.test/\">",
        "<meta property=\"og:title\" content=\"",
        "<meta property=\"og:description\" content=\"",
        "<meta property=\"og:site_name\" content=\"Rosa\">",
        "<meta name=\"twitter:card\" content=\"summary\">",
    ] {
        assert!(home.contains(tag), "{tag} in {home}");
    }
    let (_, data) = home
        .split_once("<script type=\"application/ld+json\">")
        .unwrap();
    let data: Value = serde_json::from_str(data.split_once("</script>").unwrap().0).unwrap();
    let about = &data["@graph"][0];
    assert_eq!(about["@type"], "LocalBusiness");
    assert_eq!(about["name"], "Rosa");
    assert_eq!(about["url"], "https://rosa.test/");
    assert_eq!(about["telephone"], "+351 21 000 00 00");
    assert_eq!(about["address"], "Rua do \"Sol\" 7, Porto");
    let hours = &about["openingHoursSpecification"][0];
    assert_eq!(
        (&hours["opens"], &hours["closes"]),
        (&json!("08:00"), &json!("17:00"))
    );
    assert_eq!(hours["dayOfWeek"].as_array().unwrap().len(), 5);
    let contact = std::fs::read_to_string(app.state.public_dir.join("contact/index.html"));
    assert!(
        !contact.unwrap().contains("og:"),
        "nobody published it again"
    );

    // A new number is not told before visitors can read it.
    let phone = json!({ "what": "phone", "was": was("phone"), "now": "+351 22 111 11 11" });
    let facts = json!({ "facts": [phone] });
    owner.post("/sites/s/start/facts", facts).await.expect(200);
    let home = online(&[]).await;
    assert!(home.contains("+351 21 000 00 00") && !home.contains("+351 22"));
    let home = online(&all).await;
    assert!(
        home.contains("\"telephone\":\"+351 22 111 11 11\""),
        "{home}"
    );
}
