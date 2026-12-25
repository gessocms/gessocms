//! Single blocks and fields out of a version, and what the list says of one
//! that an hour of editing left.

use crate::testkit::{App, Person};
use gesso_core::content::Target;
use gesso_db::pending;
use serde_json::{json, Value};

const ONE: &str = "01HSTVD10AAAAAAAAAAAAAAAT1";
const TWO: &str = "01HSTVD10AAAAAAAAAAAAAAAT2";
const NEW: &str = "01HSTVD10AAAAAAAAAAAAAAAT3";

struct Desk {
    app: App,
    ana: Person,
    bo: Person,
    page: String,
    base: String,
}

async fn desk() -> Desk {
    let app = App::new().await;
    let (ana, bo) = (
        app.person("Ana", "editor").await,
        app.person("Bo", "editor").await,
    );
    let page = app.page("prices").await;
    let base = format!("/sites/s/pages/{page}");
    Desk {
        app,
        ana,
        bo,
        page,
        base,
    }
}

impl Desk {
    async fn save(&self, who: &Person, patch: Value) {
        let body = json!({"patch": patch, "keep": true});
        who.post(&format!("{}/changes", self.base), body)
            .await
            .expect(201);
    }

    async fn keep(&self, name: &str) -> String {
        let path = format!("{}/versions", self.base);
        let made = self.ana.post(&path, json!({"name": name})).await;
        made.expect(201).json()["id"].as_str().unwrap().to_owned()
    }

    /// The words of the blocks at the top.
    async fn says(&self) -> Vec<String> {
        let page = self.ana.get(&format!("/pages/{}", self.page)).await.json();
        let blocks = page["root"]["children"].as_array().unwrap().clone();
        let of = |b: &Value| b["props"]["text"].as_str().unwrap_or("-").to_owned();
        blocks.iter().map(of).collect()
    }

    async fn authors(&self) -> Vec<String> {
        let mut conn = self.app.pool.acquire().await.unwrap();
        let of = Target::page(&self.page);
        let authors = pending::authors_in(&mut conn, &of).await.unwrap();
        authors.into_iter().map(|who| who.user_id).collect()
    }
}

fn block(id: &str, text: &str, at: usize, page: &str) -> Value {
    let node = json!({"id": id, "kind": "text", "props": {"text": text}, "children": []});
    json!({"op": "insert", "parent": page, "index": at, "node": node})
}

fn set(id: &str, text: &str) -> Value {
    json!({"op": "set", "id": id, "prop": "text", "value": text})
}

#[tokio::test]
async fn one_block_goes_back_and_the_rest_stays() {
    let desk = desk().await;
    let id = &desk.page;
    let start = desk.says().await.len();
    desk.save(
        &desk.bo,
        json!([
            block(ONE, "Bread €3", start, id),
            block(TWO, "Cake €5", start + 1, id)
        ]),
    )
    .await;
    let version = desk.keep("Old prices").await;
    let title = json!({"title": "Our prices"});
    let patched = desk.ana.patch(&format!("/pages/{id}"), title).await;
    patched.expect(200);
    desk.save(
        &desk.ana,
        json!([set(ONE, "Bread €4"), {"op": "remove", "id": TWO}, block(NEW, "Tea €2", start + 1, id)]),
    )
    .await;

    let restore = format!("{}/versions/{version}/restore", desk.base);
    let body = json!({"only": [TWO]});
    let done = desk.ana.post(&restore, body).await.expect(200).json();
    assert_eq!(
        desk.says().await[start..],
        ["Bread €4", "Cake €5", "Tea €2"]
    );
    // The title is no block.
    assert_eq!(done["name"], "Our prices");
    // It is Bo's text again.
    assert!(desk.authors().await.contains(&desk.bo.id));

    // The draft before it was kept, and one step takes it back.
    let listed = desk
        .ana
        .get(&format!("{}/versions", desk.base))
        .await
        .json();
    assert_eq!(listed["versions"][0]["kind"], "safety");
    let change = done["changeId"].as_str().unwrap();
    let undo = format!("{}/changes/{change}/undo", desk.base);
    desk.ana.post(&undo, json!({})).await.expect(200);
    assert_eq!(desk.says().await[start..], ["Bread €4", "Tea €2"]);
    let audit = desk.app.audit("version_restore").await;
    assert_eq!(audit[0].2.as_deref(), Some("1 block"));

    // A block that neither has changes nothing.
    let none = desk.ana.post(&restore, json!({"only": ["nobody"]})).await;
    assert_eq!(none.expect(200).json()["changeId"], Value::Null);
    desk.ana
        .post(&restore, json!({"only": []}))
        .await
        .expect(422);
    let typo = json!({"onyl": [TWO]});
    desk.ana.post(&restore, typo).await.expect(422);
    // Somebody wrote meanwhile.
    let old = json!({"only": [TWO], "base": 1});
    desk.save(&desk.bo, json!([set(ONE, "Bread €9")])).await;
    desk.ana.post(&restore, old).await.expect(409);
}

#[tokio::test]
async fn one_field_of_an_item_goes_back() {
    let desk = desk().await;
    let owner = desk.app.person("Otto", "owner").await;
    let kit = json!({"name": "Posts", "slug": "posts", "route": "posts"});
    let made = owner.post("/sites/s/collections", kit).await.expect(201);
    let posts = made.json()["id"].as_str().unwrap().to_owned();
    let field = json!({"name": "Price", "key": "price", "type": "text"});
    let fields = format!("/collections/{posts}/fields");
    owner.post(&fields, field).await.expect(201);
    let item = json!({"slug": "bread", "data": {"title": "Bread", "price": "€3"}});
    let made = owner
        .post(&format!("/collections/{posts}/items"), item)
        .await;
    let id = made.expect(201).json()["id"].as_str().unwrap().to_owned();
    let versions = format!("/sites/s/items/{id}/versions");
    let version = owner.post(&versions, json!({"name": "Old"})).await;
    let version = version.expect(201).json()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let now = json!({"set": {"title": "Rye bread", "price": "€4"}});
    owner.patch(&format!("/items/{id}"), now).await.expect(200);
    let some = json!({"only": ["price"]});
    let done = owner
        .post(&format!("{versions}/{version}/restore"), some)
        .await;
    let done = done.expect(200).json();
    assert_eq!(done["data"]["title"], "Rye bread");
    assert_eq!(done["data"]["price"], "€3");
}

#[tokio::test]
async fn a_long_history_comes_in_parts() {
    let desk = desk().await;
    for name in ["a", "b", "c", "d", "e"] {
        desk.keep(name).await;
    }
    // Two of them can be of the same millisecond, which has no order.
    sqlx::query("UPDATE versions SET created_at = created_at + rowid * 10")
        .execute(&desk.app.pool)
        .await
        .unwrap();
    let (mut names, mut after) = (Vec::new(), String::new());
    loop {
        let path = format!("{}/versions?limit=2{after}", desk.base);
        let part = desk.ana.get(&path).await.expect(200).json();
        let of = |v: &Value| v["name"].as_str().unwrap().to_owned();
        names.extend(part["versions"].as_array().unwrap().iter().map(of));
        let Some(next) = part["nextAfter"].as_str() else {
            break;
        };
        after = format!("&after={next}");
    }
    assert_eq!(names, ["e", "d", "c", "b", "a"]);
}

/// A shared part keeps its looks on its root and what they change on its
/// blocks. Both are in its versions, and come back with the block they are on.
#[tokio::test]
async fn a_part_gets_its_looks_back() {
    let desk = desk().await;
    let box_of = json!({"id": NEW, "kind": "section", "props": {}, "style": {}, "children": [
        {"id": ONE, "kind": "text", "props": {"text": "Call us"}, "style": {}, "children": []},
        {"id": TWO, "kind": "text", "props": {"text": "Any day"}, "style": {}, "children": []},
    ]});
    let made = json!({"name": "Call", "node": box_of});
    let made = desk.ana.post("/sites/s/parts", made).await.expect(201);
    let made = made.json();
    let (part, root) = (made["id"].as_str().unwrap(), &made["root"]);
    let inside = &root["children"][0]["children"];
    let (one, two) = (&inside[0]["id"], &inside[1]["id"]);
    let base = format!("/sites/s/pages/{part}");
    let save = |patch: Value| {
        let body = json!({"patch": patch, "keep": true});
        let to = format!("{base}/changes");
        let ana = &desk.ana;
        async move { ana.post(&to, body).await.expect(201) }
    };
    let set = |id: &Value, prop: &str, value: Value| json!({"op": "set", "id": id, "prop": prop, "value": value});
    let looks = json!([{"id": "night", "name": "Night"}]);
    let shared = json!({"name": "Line", "looks": {"night": {"look": "lead", "hidden": true}}});
    save(json!([
        set(&root["id"], "variants", looks.clone()),
        set(one, "shared", shared.clone()),
        set(two, "text", json!("Any time")),
    ]))
    .await;
    let kept = json!({"name": "With a look"});
    let kept = desk.ana.post(&format!("{base}/versions"), kept).await;
    let kept = kept.expect(201).json()["id"].as_str().unwrap().to_owned();
    save(json!([
        set(&root["id"], "variants", json!([])),
        set(one, "shared", json!({})),
        set(two, "text", json!("On Mondays")),
    ]))
    .await;

    let restore = format!("{base}/versions/{kept}/restore");
    let only = json!({"only": [root["id"], one]});
    desk.ana.post(&restore, only).await.expect(200);
    let now = desk.ana.get(&format!("/pages/{part}")).await.json();
    let inside = &now["root"]["children"][0]["children"];
    assert_eq!(now["root"]["props"]["variants"], looks);
    assert_eq!(inside[0]["props"]["shared"], shared);
    assert_eq!(inside[1]["props"]["text"], "On Mondays");
}
