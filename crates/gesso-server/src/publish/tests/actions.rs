//! What people do in the editor, in any order: after each step visitors have
//! exactly the site that a publish from nothing would make. A change that
//! forgets to publish shows here, and so does one that publishes too little.

use super::*;
use crate::testkit::{App, Person, Reply, SITE};
use serde_json::Value;

/// An id that nothing has.
const NOBODY: &str = "01HSTVD10BBBBBBBBBBBBBBBBB";

/// The same numbers every time, or a failure could not be looked into.
pub(super) struct Dice(pub u64);

impl Dice {
    pub fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % sides as u64) as usize
    }

    pub fn coin(&mut self) -> bool {
        self.roll(2) == 0
    }

    fn pick<'a>(&mut self, from: &'a [String]) -> &'a str {
        match from.len() {
            0 => NOBODY,
            n => &from[self.roll(n)],
        }
    }
}

struct Studio {
    app: App,
    owner: Person,
    dice: Dice,
    made: usize,
    builds: usize,
    tmp: tempfile::TempDir,
}

impl Studio {
    async fn new(seed: u64) -> Self {
        let app = App::with(|config| config.rate_limit_burst = 1_000_000).await;
        let owner = app.person("olga", "owner").await;
        let studio = Self {
            app,
            owner,
            dice: Dice(seed),
            made: 0,
            builds: 0,
            tmp: tempfile::tempdir().unwrap(),
        };
        let own = json!({ "publicUrl": "https://acme.test", "search": true });
        studio.owner.patch("/sites/s", own).await.expect(200);
        for (name, kit) in [("Posts", "posts"), ("Notes", "journal")] {
            let new = json!({ "name": name, "slug": name.to_lowercase(), "kit": kit });
            studio.create(new).await.expect(201);
        }
        // Its list keeps the first collection from being deleted.
        let list = json!({ "id": "all", "kind": "collection-list",
            "binding": { "collection": "posts", "list": { "per_page": 3 } },
            "children": [{ "id": "one", "kind": "link",
                "binding": { "collection": "posts", "field": "$title", "props": { "href": "$url" } } }] });
        let tree = json!({ "id": "root", "kind": "page", "children": [list] });
        let home = fixture::page(&studio.app.pool, SITE, "all", "All", tree).await;
        let path = format!("/pages/{home}/publish");
        studio.owner.post(&path, Value::Null).await.expect(200);
        studio
    }

    async fn create(&self, new: Value) -> Reply {
        self.owner.post("/sites/s/collections", new).await
    }

    /// Ids in the order they were made, so that a step means the same thing in
    /// every run.
    async fn ids(&self, sql: &'static str) -> Vec<String> {
        let rows = sqlx::query_scalar(sql).bind(SITE);
        rows.fetch_all(&self.app.pool).await.unwrap()
    }

    /// One action, and what the server said to it.
    async fn act(&mut self) -> (String, bool) {
        self.made += 1;
        let n = self.made;
        let groups = self
            .ids("SELECT id FROM collections WHERE site_id = ? ORDER BY rowid")
            .await;
        let fields = self
            .ids(
                "SELECT f.id FROM fields f JOIN collections c ON c.id = f.collection_id
                 WHERE c.site_id = ? ORDER BY f.rowid",
            )
            .await;
        let items = self
            .ids(
                "SELECT i.id FROM items i JOIN collections c ON c.id = i.collection_id
                 WHERE c.site_id = ? ORDER BY i.rowid",
            )
            .await;
        let templates = self
            .ids(
                "SELECT id FROM pages WHERE site_id = ? AND page_kind = 'item_template'
                 ORDER BY rowid",
            )
            .await;
        let dice = &mut self.dice;
        let what = dice.roll(26);
        let group = dice.pick(&groups).to_owned();
        let field = dice.pick(&fields).to_owned();
        let item = dice.pick(&items).to_owned();
        let template = dice.pick(&templates).to_owned();
        let owner = &self.owner;
        let group = format!("/collections/{group}");
        let field = format!("/fields/{field}");
        let item = format!("/items/{item}");
        let template = format!("/pages/{template}");
        let (what, reply) = match what {
            0 => {
                let route = dice.coin().then(|| format!("made-{n}"));
                let new = json!({ "name": format!("Made {n}"), "slug": format!("made-{n}"),
                    "kit": if dice.coin() { "posts" } else { "directory" }, "route": route });
                ("a new collection", self.create(new).await)
            }
            1 => ("delete a collection", owner.delete(&group).await),
            2 => {
                let name = json!({ "name": format!("Renamed {n}") });
                ("rename a collection", owner.patch(&group, name).await)
            }
            3 => {
                let route = (dice.roll(4) > 0).then(|| format!("moved-{n}"));
                let route = json!({ "route": route });
                ("another address", owner.patch(&group, route).await)
            }
            4 => {
                let settings = json!({ "settings": { "feed": dice.coin(),
                    "feed_full": dice.coin(), "public_api": dice.roll(4) > 0 } });
                ("settings of the feed", owner.patch(&group, settings).await)
            }
            5 => {
                let dir = if dice.coin() { "asc" } else { "desc" };
                let settings = json!({ "settings": { "feed": true,
                    "sort": [{ "field": "$title", "dir": dir }] } });
                ("the usual order", owner.patch(&group, settings).await)
            }
            6 => {
                let about = json!({ "description": format!("About {n}"),
                    "singular_name": format!("One {n}") });
                ("describe a collection", owner.patch(&group, about).await)
            }
            7 => {
                let name = json!({ "name": format!("Label {n}"), "help": "Fill in" });
                ("rename a field", owner.patch(&field, name).await)
            }
            8 => {
                let kind = json!({ "type": if dice.coin() { "text" } else { "longtext" },
                    "accept_loss": true });
                ("another kind of field", owner.patch(&field, kind).await)
            }
            9 => {
                let got = owner.get(&group).await.json();
                let mut ids: Vec<Value> = got["fields"].as_array().map_or(vec![], |fields| {
                    fields.iter().map(|f| f["id"].clone()).collect()
                });
                ids.reverse();
                let order = format!("{group}/fields/order");
                let ids = json!({ "ids": ids });
                ("order the fields", owner.put(&order, ids).await)
            }
            10 => ("delete a field", owner.delete(&field).await),
            11 => {
                let new = json!({ "name": format!("Extra {n}"), "type": "text" });
                let path = format!("{group}/fields");
                ("a new field", owner.post(&path, new).await)
            }
            12 | 13 => {
                let got = owner.get(&group).await.json();
                let mut data = serde_json::Map::new();
                for field in got["fields"].as_array().into_iter().flatten() {
                    let text = matches!(field["type"].as_str(), Some("text" | "longtext"));
                    if text {
                        let key = field["key"].as_str().unwrap().to_owned();
                        data.insert(key, json!(format!("Text {n}")));
                    }
                }
                let path = format!("{group}/items");
                let made = owner.post(&path, json!({ "data": data })).await;
                let id = made.json()["id"].as_str().unwrap_or(NOBODY).to_owned();
                let path = format!("/items/{id}/publish");
                ("a new item", owner.post(&path, Value::Null).await)
            }
            14 => {
                let publish = format!("{item}/publish");
                ("publish", owner.post(&publish, Value::Null).await)
            }
            15 => {
                let path = format!("{item}/unpublish");
                ("unpublish", owner.post(&path, Value::Null).await)
            }
            16 => {
                let slug = json!({ "slug": format!("item-{n}") });
                owner.patch(&item, slug).await;
                let publish = format!("{item}/publish");
                ("rename an item", owner.post(&publish, Value::Null).await)
            }
            17 => ("into the trash", owner.delete(&item).await),
            18 => {
                let path = format!("{item}/restore");
                ("out of the trash", owner.post(&path, Value::Null).await)
            }
            19 => {
                let path = format!("{item}/permanent");
                ("delete for good", owner.delete(&path).await)
            }
            20 => {
                let path = format!("{group}/templates");
                ("a new template", owner.post(&path, json!({})).await)
            }
            21 => {
                let path = format!("{template}/publish");
                ("publish a template", owner.post(&path, Value::Null).await)
            }
            22 => {
                let path = format!("{template}/unpublish");
                ("unpublish a template", owner.post(&path, Value::Null).await)
            }
            23 => {
                let id = item.trim_start_matches("/items/");
                let of = format!("{item}/duplicate");
                owner.post(&of, json!({})).await;
                let held = owner.get(&item).await.json();
                let group = held["collection_id"].as_str().unwrap_or(NOBODY);
                let path = format!("/collections/{group}/items/order");
                (
                    "order by hand",
                    owner.put(&path, json!({ "ids": [id] })).await,
                )
            }
            24 => {
                let held = owner.get(&item).await.json();
                let group = held["collection_id"].as_str().unwrap_or(NOBODY);
                let all = owner
                    .get(&format!("/collections/{group}/items"))
                    .await
                    .json();
                let ids: Vec<Value> = all["items"].as_array().map_or(vec![], |items| {
                    items.iter().map(|item| item["id"].clone()).collect()
                });
                let path = format!("/collections/{group}/items/bulk");
                let action = json!({ "action": "unpublish", "ids": ids });
                ("unpublish all", owner.post(&path, action).await)
            }
            _ => {
                let own = json!({ "name": format!("Studio {n}"), "search": dice.coin() });
                ("the site itself", owner.patch("/sites/s", own).await)
            }
        };
        let refused = matches!(reply.status.as_u16(), 404 | 409 | 422);
        assert!(
            refused || reply.status.is_success(),
            "{what}: {}",
            reply.text
        );
        let done = reply.status.is_success();
        (format!("step {n}: {what}, {}", reply.status), done)
    }

    /// Compare what visitors get with a build from nothing.
    async fn check(&mut self, what: &str) {
        let state = &self.app.state;
        let status = self.owner.get("/publish/status").await.expect(200).json();
        assert_eq!(status["state"], "ok", "{what}: {status}");
        self.builds += 1;
        let fresh = self.tmp.path().join(format!("full-{}", self.builds));
        let mut req = request(&fresh, &state.config.data_dir);
        req.base_url = None;
        req.media_dir = Some(state.media_dir.clone());
        publish_site(&self.app.pool, req).await.unwrap();
        assert_eq!(all_files(&state.public_dir), all_files(&fresh), "{what}");
        for file in all_files(&fresh) {
            let (got, want) = (state.public_dir.join(&file), fresh.join(&file));
            assert!(
                fs::read(got).unwrap() == fs::read(want).unwrap(),
                "{what}: {file} is not what a build from nothing gives"
            );
        }
        fs::remove_dir_all(&fresh).unwrap();
    }
}

async fn play(seed: u64, steps: usize) {
    let mut studio = Studio::new(seed).await;
    studio.check("first").await;
    let mut done = 0;
    for _ in 0..steps {
        let (what, worked) = studio.act().await;
        done += usize::from(worked);
        studio.check(&format!("seed {seed}, {what}")).await;
    }
    assert!(
        done * 2 > steps,
        "only {done} of {steps} steps did anything"
    );
}

#[tokio::test]
async fn whatever_people_do_visitors_have_the_site_of_a_full_build() {
    for seed in [3, 4, 6] {
        play(seed, 80).await;
    }
}
