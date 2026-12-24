use crate::testkit::{App, Person, SITE};
use gesso_core::content::new_id;
use serde_json::{json, Value};

mod together;

struct Desk {
    app: App,
    owner: Person,
}

impl Desk {
    async fn new() -> Self {
        let app = App::new().await;
        let owner = app.person("Ola", "owner").await;
        Self { app, owner }
    }

    /// A part with a heading and a button. Returns its id and theirs.
    async fn call(&self) -> [String; 3] {
        let node = json!({ "id": "s", "kind": "section", "style": { "padding": "40px" }, "children": [
            { "id": "t", "kind": "heading", "props": { "text": "Call us" }, "children": [] },
            { "id": "b", "kind": "button", "props": { "label": "Call", "href": "/call" }, "children": [] },
        ]});
        let body = json!({ "name": "Call", "node": node });
        let made = self.owner.post(&parts(), body).await.expect(201).json();
        assert_eq!(made["kind"], "part");
        assert_eq!(made["slug"], Value::Null);
        let section = &made["root"]["children"][0];
        let id = |v: &Value| v["id"].as_str().unwrap().to_owned();
        [
            id(&made),
            id(&section["children"][0]),
            id(&section["children"][1]),
        ]
    }

    /// A home page with a title, without which nothing can be saved.
    async fn home(&self) -> String {
        let id = self.app.page("").await;
        sqlx::query("UPDATE pages SET title = 'Home' WHERE id = ?")
            .bind(&id)
            .execute(&self.app.pool)
            .await
            .unwrap();
        id
    }

    async fn edit(&self, page: &str, op: Value) -> crate::testkit::Reply {
        let path = format!("/sites/{SITE}/pages/{page}/changes");
        let body = json!({ "keep": true, "patch": [op] });
        self.owner.post(&path, body).await
    }

    async fn place(&self, page: &str, part: &str, own: Value) -> crate::testkit::Reply {
        self.edit(page, insert(page, part, own)).await
    }

    async fn publish(&self, page: &str, with: &[&str]) {
        let before = self.app.state.rebuild.asked();
        let path = format!("/pages/{page}/publish");
        let body = json!({ "with": with });
        self.owner.post(&path, body).await.expect(200);
        self.app.rebuilt(before).await;
        self.app.same_as_a_full_build().await;
    }

    fn live(&self, path: &str) -> String {
        let file = self.app.state.public_dir.join(path).join("index.html");
        std::fs::read_to_string(file).unwrap()
    }
}

fn parts() -> String {
    format!("/sites/{SITE}/parts")
}

fn insert(page: &str, part: &str, own: Value) -> Value {
    let props = json!({ "part": part, "own": own });
    let node = json!({ "id": new_id(), "kind": "part", "props": props, "children": [] });
    json!({ "op": "insert", "parent": page, "index": 0, "node": node })
}

#[tokio::test]
async fn one_edit_changes_every_page_and_keeps_what_a_page_says_itself() {
    let desk = Desk::new().await;
    let [part, title, _] = desk.call().await;
    let (home, about) = (desk.home().await, desk.app.page("about").await);
    desk.place(&home, &part, json!({})).await.expect(201);
    let own = json!({ title.as_str(): { "text": "Book a table" } });
    desk.place(&about, &part, own).await.expect(201);

    // Visitors would find a gap, so the part is offered with the page.
    let checks = format!("/pages/{home}/checks");
    let checks = desk.owner.get(&checks).await.expect(200).json();
    let of = |code: &str| {
        let all = checks["findings"].as_array().unwrap();
        all.iter().find(|f| f["code"] == code).cloned()
    };
    assert_eq!(of("part_draft").unwrap()["drafts"], json!([part]));
    let offer = &checks["drafts"][0];
    assert_eq!(
        [&offer["kind"], &offer["id"], &offer["suggested"]],
        [&json!("part"), &json!(part), &json!(true)]
    );
    let preview = format!("/pages/{home}/preview");
    let preview = desk.owner.get(&preview).await.expect(200).text;
    assert!(preview.contains("Call us"), "{preview}");

    desk.publish(&home, &[&part]).await;
    desk.publish(&about, &[]).await;
    assert!(desk.live("").contains("Call us"));
    let page = desk.live("about");
    assert!(page.contains("Book a table") && !page.contains("Call us"));
    assert!(page.contains("href=\"/call\""), "{page}");

    // One edit of the part, and both pages have it, but not before it is live.
    let op = json!({ "op": "set_content", "id": title, "content": "Ring us" });
    desk.edit(&part, op).await.expect(201);
    let list = desk.owner.get(&parts()).await.expect(200).json();
    assert_eq!(list["parts"][0]["hasUnpublishedEdits"], json!(true));
    assert!(desk.live("").contains("Call us"));
    desk.publish(&part, &[]).await;
    assert!(desk.live("").contains("Ring us"));
    assert!(desk.live("about").contains("Book a table"));

    let uses = format!("{}/{part}/uses", parts());
    let uses = desk.owner.get(&uses).await.expect(200).json();
    let titles: Vec<&str> = (uses["places"].as_array().unwrap().iter())
        .map(|place| place["title"].as_str().unwrap())
        .collect();
    assert_eq!(titles.len(), 2, "{uses}");
    assert_eq!(list["parts"][0]["used"], Value::Null);
    let counted = format!("{}?used=true", parts());
    let counted = desk.owner.get(&counted).await.expect(200).json();
    assert_eq!(
        counted["parts"][0]["used"],
        json!({ "pages": 2, "templates": 0, "header": false, "footer": false })
    );
    let blocks = format!("{}?blocks={part}", parts());
    let list = desk.owner.get(&blocks).await.expect(200).json();
    let heading = &list["parts"][0]["blocks"][0]["children"][0];
    assert_eq!(
        [&heading["id"], &heading["props"]["text"]],
        [&json!(title), &json!("Ring us")]
    );
}

#[tokio::test]
async fn a_part_in_use_stays_and_has_no_address() {
    let desk = Desk::new().await;
    let [part, ..] = desk.call().await;
    let home = desk.home().await;
    desk.place(&home, &part, json!({})).await.expect(201);
    desk.publish(&home, &[&part]).await;

    let used = desk.owner.delete(&format!("/pages/{part}")).await;
    assert_eq!(used.expect(409).json()["error"], "in_use");
    let down = format!("/pages/{part}/unpublish");
    desk.owner.post(&down, json!({})).await.expect(409);
    let slug = json!({ "slug": "call" });
    let renamed = desk.owner.patch(&format!("/pages/{part}"), slug).await;
    assert!(renamed.status.is_client_error(), "{}", renamed.text);
    let sitemap = std::fs::read_to_string(desk.app.state.public_dir.join("404.html")).unwrap();
    assert!(!sitemap.contains("part:"));

    let tree = desk.owner.get(&format!("/pages/{home}")).await.expect(200);
    let node = tree.json()["root"]["children"][0]["id"].clone();
    let gone = desk
        .edit(&home, json!({ "op": "remove", "id": node }))
        .await;
    gone.expect(201);
    // Visitors still get it with the live page.
    desk.owner
        .delete(&format!("/pages/{part}"))
        .await
        .expect(409);
    desk.publish(&home, &[]).await;
    desk.owner
        .delete(&format!("/pages/{part}"))
        .await
        .expect(204);
    let list = desk.owner.get(&parts()).await.expect(200).json();
    assert_eq!(list["parts"], json!([]));
}

#[tokio::test]
async fn a_part_holds_no_part_and_comes_from_the_same_site() {
    let desk = Desk::new().await;
    let [part, title, _] = desk.call().await;
    let [other, ..] = desk.call().await;
    let home = desk.home().await;
    let refused = desk.place(&other, &part, json!({})).await.expect(422);
    assert!(refused.text.contains("inside another"), "{}", refused.text);
    let node = json!({ "id": "s", "kind": "section", "children": [
        { "id": "p", "kind": "part", "props": { "part": part }, "children": [] }
    ]});
    let body = json!({ "name": "Two", "node": node });
    desk.owner.post(&parts(), body).await.expect(422);
    desk.place(&home, &new_id(), json!({})).await.expect(422);
    // Not a part, but a page.
    desk.place(&home, &home, json!({})).await.expect(422);
    for own in [
        json!({ title.as_str(): { "style": { "color": "#ff0000" } } }),
        json!({ title.as_str(): { "href": "javascript:alert(1)" } }),
    ] {
        desk.place(&home, &part, own).await.expect(422);
    }
    // Styles belong to the blocks of the part.
    let mut op = insert(&home, &part, json!({}));
    op["node"]["style"] = json!({ "color": "#ff0000" });
    desk.edit(&home, op).await.expect(422);
}

/// A later version gives parts variants and settings of their own. What it
/// stores is drawn and kept by this one, without a change of the format.
#[tokio::test]
async fn what_a_later_version_stores_in_a_part_is_kept() {
    let desk = Desk::new().await;
    let [part, title, _] = desk.call().await;
    let home = desk.home().await;
    desk.place(&home, &part, json!({})).await.expect(201);
    sqlx::query(
        "UPDATE pages SET seo_json = json_set(seo_json, '$.import.nodes.' || (
             SELECT key FROM json_each(seo_json, '$.import.nodes') LIMIT 1
         ) || '.variant', 'dark', '$.variants', json('{\"dark\":{}}')) WHERE id = ?",
    )
    .bind(&home)
    .execute(&desk.app.pool)
    .await
    .unwrap();
    desk.publish(&home, &[&part]).await;
    assert!(desk.live("").contains("Call us"));
    let seo = || async {
        let seo: String = sqlx::query_scalar("SELECT seo_json FROM pages WHERE id = ?")
            .bind(&home)
            .fetch_one(&desk.app.pool)
            .await
            .unwrap();
        serde_json::from_str::<Value>(&seo).unwrap()
    };
    let before = seo().await;
    let use_id = before["import"]["nodes"].as_object().unwrap();
    let use_id = use_id.keys().next().unwrap().clone();
    let own = json!({ title.as_str(): { "text": "Hi" } });
    let op = json!({ "op": "set", "id": use_id, "prop": "own", "value": own });
    desk.edit(&home, op).await.expect(201);
    let after = seo().await;
    assert_eq!(after["import"]["nodes"][&use_id]["variant"], "dark");
    assert_eq!(after["variants"], before["variants"]);
    let op = json!({ "op": "set", "id": use_id, "prop": "variant", "value": "light" });
    desk.edit(&home, op).await.expect(422);
}

/// Sites kept shared components in their settings before. Visitors see no
/// difference once they are parts.
#[tokio::test]
async fn old_components_become_parts_without_a_change_for_visitors() {
    let desk = Desk::new().await;
    let home = desk.home().await;
    let node = |text: &str| {
        json!({ "id": new_id(), "kind": "section", "style": { "padding": "8px", "gap": "4px" },
        "props": {}, "children": [
            { "id": new_id(), "kind": "text", "props": { "text": text }, "style": {}, "children": [] }
        ]})
    };
    let component =
        |name: &str, place: &str| json!({ "name": name, "placement": place, "node": node(name) });
    let doc = json!({ "revision": 3, "links": [], "components": [
        component("Top", "header"), component("Loose", "library"), component("End", "footer"),
        component("Second", "header"),
    ]});
    sqlx::query("INSERT INTO site_appearance (site_id, revision, document) VALUES (?, 3, ?)")
        .bind(SITE)
        .bind(doc.to_string())
        .execute(&desk.app.pool)
        .await
        .unwrap();
    desk.publish(&home, &[]).await;
    let before = desk.live("");
    assert!(before.contains("Top") && before.contains("End") && !before.contains("Loose"));

    crate::appearance::make_parts(&desk.app.pool).await.unwrap();
    crate::appearance::make_parts(&desk.app.pool).await.unwrap();
    let path = format!("/sites/{SITE}/appearance");
    let look = desk.owner.get(&path).await.expect(200).json();
    assert_eq!(look["components"], json!([]));
    assert_eq!(look["around"]["header"].as_array().unwrap().len(), 2);
    let list = desk.owner.get(&parts()).await.expect(200).json();
    let list = list["parts"].as_array().unwrap();
    assert_eq!(list.len(), 4);
    desk.publish(&home, &[]).await;
    assert_eq!(desk.live(""), before);

    // One in the header is in use, and an edit of it reaches every page.
    let top = list.iter().find(|part| part["name"] == "Top").unwrap();
    let top = top["id"].as_str().unwrap();
    desk.owner
        .delete(&format!("/pages/{top}"))
        .await
        .expect(409);
    let page = desk.owner.get(&format!("/pages/{top}")).await.expect(200);
    let text = page.json()["root"]["children"][0]["children"][0]["id"].clone();
    let op = json!({ "op": "set_content", "id": text, "content": "Summit" });
    desk.edit(top, op).await.expect(201);
    desk.publish(top, &[]).await;
    assert!(desk.live("").contains("Summit"));
    // A part that does not exist cannot be placed.
    let wrong = json!({ "revision": look["revision"], "links": [],
        "around": { "header": [new_id()] } });
    desk.owner.put(&path, wrong).await.expect(422);
}

/// An edit names a ready-made section, and what is stored is an ordinary one.
#[tokio::test]
async fn a_ready_made_section_is_built_by_the_server() {
    let desk = Desk::new().await;
    let home = desk.home().await;
    let list = desk.owner.get("/sections").await.expect(200).json();
    assert_eq!(list["opening"]["name"], "Opening");
    let ids: Vec<String> = (0..4).map(|_| new_id()).collect();
    let op = json!({ "op": "insert_section", "parent": home, "index": 0, "section": "opening",
        "ids": ids, "texts": { "title": "Bread, every morning", "link": "/order" } });
    let saved = desk.edit(&home, op).await.expect(201).json();
    // Whoever reads the history later needs no catalogue.
    assert_eq!(saved["patch"][0]["op"], "insert");
    assert_eq!(saved["patch"][0]["node"]["id"], json!(ids[0]));
    assert_eq!(saved["inverse"][0], json!({ "op": "remove", "id": ids[0] }));
    desk.publish(&home, &[]).await;
    let page = desk.live("");
    assert!(page.contains("Bread, every morning") && page.contains("href=\"/order\""));
    // The look comes from the theme by name, and the page has the names it uses.
    assert!(
        page.contains("class=\"t-title\"") && page.contains("--site-space-section:"),
        "{page}"
    );
    let wrong = json!({ "op": "insert_section", "parent": home, "index": 0, "section": "nothing" });
    let wrong = desk.edit(&home, wrong).await;
    assert!(wrong.status.is_client_error());
}
