//! Pages saved to start others from.

use super::*;
use crate::testkit::SITE;
use gesso_core::content::new_id;

const ALL: &str = "/sites/s/page-templates";

/// A page with a styled list of `posts` and one of the shared part `part`.
async fn offer(desk: &Desk, part: &str) -> String {
    let page = desk.app.page("offer").await;
    let (list, title, shown) = (new_id(), new_id(), new_id());
    let patch = json!([
        { "op": "insert", "parent": page, "index": 0, "node": {
            "id": list, "kind": "collection-list", "props": {}, "style": { "color": "#336699" },
            "binding": { "collection": "posts" }, "children": [
                { "id": title, "kind": "text", "props": { "text": "" }, "style": {},
                  "binding": { "collection": "posts", "field": "lead" }, "children": [] } ] } },
        { "op": "insert", "parent": page, "index": 1, "node": {
            "id": shown, "kind": "part", "props": { "part": part }, "style": {}, "children": [] } },
    ]);
    let changes = format!("/sites/{SITE}/pages/{page}/changes");
    let body = json!({ "keep": true, "patch": patch });
    let to = format!("/api/editor{changes}");
    desk.owner.post(&to, body).await.expect(201);
    page
}

#[tokio::test]
async fn a_page_can_start_like_a_saved_one() {
    let desk = Desk::new().await;
    let fields = json!([{ "name": "Lead", "key": "lead", "type": "text" }]);
    let posts = desk.collection("Posts", fields).await;
    let part = json!({ "name": "Banner", "node": {
        "id": new_id(), "kind": "section", "props": {}, "style": {}, "children": [] } });
    let part = desk.owner.post("/sites/s/parts", part).await.expect(201);
    let part = part.json()["id"].as_str().unwrap().to_owned();
    let page = offer(&desk, &part).await;
    let seo = format!("/pages/{page}/seo");
    let now = desk.owner.get(&seo).await.expect(200).json();
    let mut metadata = now["metadata"].clone();
    metadata["description"] = "Only of the offer".into();
    let body = json!({ "revision": now["revision"], "metadata": metadata });
    desk.owner.put(&seo, body).await.expect(200);

    let save = |name: &str| json!({ "page": page, "name": name });
    let saved = desk.owner.post(ALL, save(" Offer ")).await.expect(201);
    let again = desk.owner.post(ALL, save("offer")).await.expect(422);
    assert_eq!(again.json()["field"], "name");
    let list = desk.owner.get(ALL).await.expect(200).json();
    assert_eq!(list["templates"][0]["name"], "Offer");

    // The page goes, the template stays, and what it shows is still in use.
    desk.owner
        .delete(&format!("/pages/{page}"))
        .await
        .expect(204);
    let purge = format!("/pages/{page}/permanent");
    desk.owner.delete(&purge).await.expect(204);
    let kept = desk
        .owner
        .delete(&format!("/pages/{part}"))
        .await
        .expect(409);
    assert!(kept.text.contains("saved template"), "{}", kept.text);
    // A field that gets another name is followed.
    let found = desk
        .owner
        .get(&format!("/collections/{posts}"))
        .await
        .json();
    let fields = found["fields"].as_array().unwrap().iter();
    let lead = fields.clone().find(|f| f["key"] == "lead").unwrap();
    let field = format!("/fields/{}", lead["id"].as_str().unwrap());
    desk.owner
        .patch(&field, json!({ "key": "intro" }))
        .await
        .expect(200);

    let writer = desk.app.person("edda", "editor").await;
    let words = "UPDATE users SET may_design = 0 WHERE name = 'edda'";
    sqlx::query(words).execute(&desk.app.pool).await.unwrap();
    let template = saved.json()["id"].clone();
    let body = json!({ "title": "Winter offer", "template": template });
    let first = writer.post("/pages", body.clone()).await.expect(201).json();
    assert_eq!(first["slug"], "winter-offer");
    let blocks = &first["root"]["children"];
    assert_eq!(blocks[0]["style"]["color"], "#336699");
    assert_eq!(blocks[0]["children"][0]["binding"]["field"], "intro");
    assert_eq!(blocks[1]["props"]["part"], json!(part));
    let seo = format!("/pages/{}/seo", first["id"].as_str().unwrap());
    let seo = desk.owner.get(&seo).await.expect(200);
    assert!(!seo.text.contains("Only of the offer"));
    // Another one has the next address and blocks of its own.
    let second = writer.post("/pages", body).await.expect(201).json();
    assert_eq!(second["slug"], "winter-offer-2");
    assert_ne!(second["root"]["children"][0]["id"], blocks[0]["id"]);
    for (wrong, status) in [
        (json!({ "title": "X", "template": new_id() }), 422),
        (json!({ "title": "X", "template": "x" }), 422),
        (
            json!({ "title": "X", "template": template, "layout": "blank" }),
            422,
        ),
    ] {
        writer.post("/pages", wrong).await.expect(status);
    }

    let one = format!("{ALL}/{}", template.as_str().unwrap());
    writer.delete(&one).await.expect(403);
    desk.owner.delete(&one).await.expect(204);
    desk.owner.delete(&one).await.expect(404);
    let events = desk.app.events("template.%").await;
    assert_eq!(events, ["template.save", "template.delete"]);
}

/// Only pages: a shared part is not the start of one, and a page of another
/// site is not there.
#[tokio::test]
async fn only_a_page_of_the_site_can_be_saved() {
    let desk = Desk::new().await;
    for id in [new_id(), SITE.to_owned()] {
        let save = json!({ "page": id, "name": "Offer" });
        desk.owner.post(ALL, save).await.expect(404);
    }
    let page = desk.app.page("offer").await;
    for name in ["", " ", "\u{202E}"] {
        let save = json!({ "page": page, "name": name });
        desk.owner.post(ALL, save).await.expect(422);
    }
    let save = json!({ "page": page, "name": "Offer\u{202E}\n 2" });
    let made = desk.owner.post(ALL, save).await.expect(201).json();
    assert_eq!(made["name"], "Offer 2");
}
