use crate::testkit::{App, Person, SITE};
use serde_json::{json, Value};

const MADE_UP: &str = "hello@example.com";

async fn portfolio() -> (App, Person) {
    let app = App::new().await;
    crate::templates::apply(&app.pool, SITE, "portfolio")
        .await
        .unwrap();
    let owner = app.person("ann", "owner").await;
    (app, owner)
}

/// `slug: what is made up` of every page.
fn pages(start: &Value) -> Vec<String> {
    let pages = start["pages"].as_array().unwrap().iter();
    pages
        .map(|page| {
            let left = page["left"].as_array().unwrap().iter();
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
