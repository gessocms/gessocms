//! Who may change the design of a page, across every way to write one.

use crate::testkit::{App, Person, Reply, SITE};
use axum::http::Method;
use gesso_core::changes::{self, editor_page_tree, to_stored, Node, Op};
use gesso_core::content::{new_id, Page, Target};
use gesso_core::roles::{Access, Permission, Role};
use gesso_db::revisions::Author;
use gesso_db::{pages, Right};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Every call that writes the blocks of a page, by file. Somebody who adds one
/// decides who may use it, adds it here and to [`WAYS`].
const CALLS: &[&str] = &[
    "gesso-db/src/bindings.rs update_by",
    "gesso-db/src/imports.rs rename_in",
    "gesso-db/src/page_templates.rs create_in",
    "gesso-db/src/parts.rs create_in",
    "gesso-db/src/targets.rs update_by",
    "gesso-server/src/appearance/around.rs parts::create_in",
    "gesso-server/src/appearance/overrides.rs update_by",
    // Signed by head office. Who may take it over is in brand/tests.rs.
    "gesso-server/src/brand/thing.rs create_in",
    "gesso-server/src/brand/thing.rs parts::store_in",
    "gesso-server/src/brand/thing.rs update_by",
    "gesso-server/src/content/first_pages.rs create_in",
    "gesso-server/src/content/first_pages.rs create_template_in",
    "gesso-server/src/content/languages.rs create_in",
    "gesso-server/src/content/languages.rs parts::store_in",
    "gesso-server/src/content/languages.rs rename_in",
    "gesso-server/src/content/languages.rs update_by",
    "gesso-server/src/content/pages.rs rename_in",
    "gesso-server/src/content/parts.rs parts::create_in",
    "gesso-server/src/content/schema.rs create_template_in",
    "gesso-server/src/import/apply.rs create_in",
    "gesso-server/src/import/create_page.rs page_templates::page_in",
    "gesso-server/src/import/create_page.rs templates::create_page_in",
    "gesso-server/src/import/jobs/run.rs create_template_in",
    "gesso-server/src/import/jobs/run.rs templates::create_page_in",
    "gesso-server/src/import/jobs/run/fill.rs complete_in",
    "gesso-server/src/media/replace.rs update_by",
    "gesso-server/src/promote/routes.rs create_in",
    "gesso-server/src/promote/routes.rs parts::store_in",
    "gesso-server/src/seo.rs update_by",
    "gesso-server/src/suggest/change.rs create_in",
    "gesso-server/src/template_files/place.rs create_template_in",
    "gesso-server/src/template_files/place.rs parts::store_in",
    "gesso-server/src/template_files/place.rs templates::create_page_in",
    "gesso-server/src/templates.rs create_in",
    "gesso-server/src/templates.rs create_template_in",
];

/// The source without its tests, which stand at the end of a file.
fn source_files() -> Vec<(String, String)> {
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap();
    let mut folders = vec![crates.join("gesso-db/src"), crates.join("gesso-server/src")];
    let mut files = Vec::new();
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let name = path.strip_prefix(crates).unwrap().display().to_string();
            if name.contains("tests")
                || name.ends_with("testkit.rs")
                || name.ends_with("fixture.rs")
            {
                continue;
            }
            if path.is_dir() {
                folders.push(path);
            } else if name.ends_with(".rs") {
                let text = std::fs::read_to_string(&path).unwrap();
                let code = text.split("#[cfg(test)]\nmod tests {").next().unwrap();
                files.push((name.replace('\\', "/"), code.to_owned()));
            }
        }
    }
    files
}

#[test]
fn every_way_to_write_a_page_has_been_decided() {
    let mut calls = BTreeSet::new();
    let writers = [
        "create_in",
        "create_template_in",
        "update_by",
        "rename_in",
        "complete_in",
    ];
    for (name, code) in source_files() {
        for writer in writers {
            let call = format!("pages::{writer}(");
            // `first_pages` is another module.
            let calls_it = code
                .match_indices(&call)
                .any(|(at, _)| !code[..at].ends_with('_'));
            if calls_it {
                calls.insert(format!("{name} {writer}"));
            }
        }
        for call in [
            "parts::create_in",
            "parts::store_in",
            "templates::create_page_in",
            "page_templates::page_in",
        ] {
            if code.contains(&format!("{call}(")) {
                calls.insert(format!("{name} {call}"));
            }
        }
        // These ask nobody.
        for unchecked in ["create(", "update(", "rename("] {
            let call = format!("pages::{unchecked}");
            assert!(
                !code.contains(&call),
                "{name} calls {call}..), which is for tests"
            );
        }
        if name.starts_with("gesso-server") {
            for column in ["SET tree_json", "INTO pages"] {
                // The memory of the publish has a table of that name in a file
                // of its own.
                let other = ["metrics.rs", "publish/store.rs"];
                assert!(
                    !code.contains(column) || other.iter().any(|file| name.ends_with(file)),
                    "{name}: {column}"
                );
            }
        }
    }
    let calls: Vec<&str> = calls.iter().map(String::as_str).collect();
    assert_eq!(calls, CALLS);
}

struct Who {
    name: &'static str,
    role: Role,
    design: bool,
}

const PEOPLE: [Who; 6] = {
    const fn who(name: &'static str, role: Role, design: bool) -> Who {
        Who { name, role, design }
    }
    [
        who("Olga", Role::Owner, true),
        who("Dana", Role::Editor, true),
        who("Wim", Role::Editor, false),
        who("Cora", Role::Contributor, false),
        who("Rita", Role::Reviewer, false),
        who("Vera", Role::Viewer, false),
    ]
};

impl Who {
    fn can(&self, permission: Permission) -> bool {
        Access::of(self.role, self.design).can(permission)
    }

    async fn sign_in(&self, app: &App) -> Person {
        let person = app.person(self.name, self.role.as_str()).await;
        sqlx::query("UPDATE users SET may_design = ? WHERE id = ?")
            .bind(self.design)
            .bind(&person.id)
            .execute(&app.pool)
            .await
            .unwrap();
        person
    }
}

fn block(kind: &str, props: Value, style: Value, children: Vec<Value>) -> Value {
    json!({"id": new_id(), "kind": kind, "props": props, "style": style, "children": children})
}

fn sample() -> Node {
    let card = |name: &str| {
        let title = json!({"text": name, "level": 3});
        block(
            "container",
            json!({}),
            json!({"padding": "16px"}),
            vec![
                block("heading", title, json!({"color": "#112233"}), vec![]),
                block("text", json!({"text": "Twice a week"}), json!({}), vec![]),
                block(
                    "link",
                    json!({"text": "More", "href": "/more"}),
                    json!({"color": "#445566"}),
                    vec![],
                ),
            ],
        )
    };
    let hero = block(
        "section",
        json!({"anchor": "top"}),
        json!({"padding": "64px"}),
        vec![
            block(
                "heading",
                json!({"text": "Welcome", "level": 1}),
                json!({"font-size": "56px"}),
                vec![],
            ),
            block(
                "text",
                json!({"text": "Fresh <b>bread</b>", "rich": true}),
                json!({}),
                vec![],
            ),
            block(
                "button",
                json!({"text": "Call", "href": "tel:5550100"}),
                json!({"padding": "8px"}),
                vec![],
            ),
        ],
    );
    let cards = block(
        "section",
        json!({}),
        json!({}),
        vec![
            block(
                "container",
                json!({}),
                json!({"display": "flex"}),
                vec![card("Yoga"), card("Boxing")],
            ),
            block(
                "image",
                json!({"src": "/media/a.png", "alt": "Us"}),
                json!({}),
                vec![],
            ),
        ],
    );
    let page = json!({"id": new_id(), "kind": "page", "children": [hero, cards]});
    serde_json::from_value(page).unwrap()
}

/// A stored page nobody has edited. Its root has the id of the page.
async fn page(app: &App, slug: &str) -> (String, Node) {
    let (tree, seo) = to_stored(&sample());
    let page = Page {
        id: new_id(),
        site_id: SITE.into(),
        slug: slug.into(),
        title: "Hours".into(),
        tree,
        seo,
        updated_at: 0,
    };
    let id = pages::create(&app.pool, page).await.unwrap().id;
    let tree = draft(app, &id).await;
    (id, tree)
}

async fn draft(app: &App, id: &str) -> Node {
    let page = pages::get(&app.pool, id).await.unwrap().unwrap();
    editor_page_tree(&page.id, &page.tree, &page.seo)
}

async fn save(person: &Person, page: &str, patch: Value) -> Reply {
    let body = json!({"patch": patch, "keep": true});
    person
        .post(&format!("/sites/s/pages/{page}/changes"), body)
        .await
}

fn red(id: &str) -> Value {
    json!([{"op": "set_style", "id": id, "prop": "color", "value": "#ff0000"}])
}

/// What a way asks for, and whether the design is asked for on top, or a
/// permission that nobody has without it.
type Need = (Permission, bool);

const EDIT: Need = (Permission::Edit, false);
const DESIGN: Need = (Permission::Edit, true);

/// One row of the table for each way. `true` in [`Need`] is for those that can
/// change the look or structure of a page.
const WAYS: &[(&str, Need)] = &[
    ("save words", EDIT),
    ("save a copy", EDIT),
    ("save a ready-made section", EDIT),
    ("save a style", DESIGN),
    ("save a block with a style", DESIGN),
    ("save a ready-made section and a style", DESIGN),
    ("keep words", EDIT),
    ("keep a style", DESIGN),
    ("keep a ready-made section", EDIT),
    ("take back a style", EDIT),
    ("restore a version", EDIT),
    ("put back a block of a version", EDIT),
    ("put back the style of a block", EDIT),
    ("back to live", EDIT),
    ("put back", (Permission::Publish, false)),
    // The words in drafts. Those in the header and footer of a public site need an approval.
    ("own facts for made-up ones", EDIT),
    ("take own facts back", EDIT),
    ("title and address", EDIT),
    ("home page", (Permission::Publish, false)),
    ("search engines and sharing", EDIT),
    ("swap a file", EDIT),
    ("out of the trash", (Permission::Delete, false)),
    ("new page", EDIT),
    ("new page from a layout", EDIT),
    ("new page from a saved template", EDIT),
    ("template from a page", DESIGN),
    ("translate a page", EDIT),
    ("words of a translation", EDIT),
    ("arrange a translation like the original", EDIT),
    ("translate a shared part", EDIT),
    ("item fields", EDIT),
    ("items in bulk", EDIT),
    ("copy of an item", EDIT),
    ("order of items", EDIT),
    ("take an import back", (Permission::Delete, true)),
    ("import pages", DESIGN),
    ("import a site", DESIGN),
    ("use a template file", DESIGN),
    ("follow the theme", DESIGN),
    ("shared part", DESIGN),
    ("layout of posts", DESIGN),
    ("collection with pages", DESIGN),
    ("header and footer", DESIGN),
];

/// A server that answers as often as these tests ask.
async fn app() -> App {
    App::with(|config| config.rate_limit_burst = 100_000).await
}

struct Desk {
    app: App,
    owner: Person,
    posts: String,
    files: (String, String),
}

impl Desk {
    async fn new() -> Self {
        let app = app().await;
        let owner = app.person("Otto", "owner").await;
        let kit = json!({"name": "Posts", "slug": "posts", "route": "posts"});
        let made = owner.post("/sites/s/collections", kit).await.expect(201);
        let posts = made.json()["id"].as_str().unwrap().to_owned();
        let theme = json!({"font": "georgia", "ink": "#222222", "paper": "#ffffff", "spacing": 0});
        let look = json!({"revision": 0, "components": [], "links": [], "theme": theme});
        owner.put("/sites/s/appearance", look).await.expect(200);
        let mut hashes = Vec::new();
        for shade in [10, 200] {
            hashes.push(owner.upload(shade).await["id"].as_str().unwrap().to_owned());
        }
        let files = (hashes.remove(0), hashes.remove(0));
        Self {
            app,
            owner,
            posts,
            files,
        }
    }

    async fn item(&self) -> String {
        let item = json!({"slug": new_id().to_lowercase(), "data": {"title": "One"}});
        let made = self
            .owner
            .post(&format!("/collections/{}/items", self.posts), item)
            .await;
        made.expect(201).json()["id"].as_str().unwrap().to_owned()
    }

    /// A suggestion that waits for somebody.
    async fn suggest(&self, page: &str, patch: Value) -> String {
        let path = format!("/sites/s/pages/{page}/changes");
        let made = self.owner.post(&path, json!({"patch": patch})).await;
        made.expect(201).json()["id"].as_str().unwrap().to_owned()
    }

    /// `person` goes this way, on a page of its own. Returns the answer, the
    /// page and what its blocks were just before.
    async fn go(&self, person: &Person, way: &str) -> (Reply, String, Node) {
        let slug = new_id().to_lowercase();
        let (id, tree) = page(&self.app, &slug).await;
        let changes = format!("/sites/s/pages/{id}/changes");
        let (hero, cards) = (&tree.children[0], &tree.children[1].children[0]);
        let title = &hero.children[0].id;
        let words = json!([{"op": "set", "id": title, "prop": "text", "value": "Hello"}]);
        let section = json!({"op": "insert_section", "parent": id, "index": 1, "section": "opening",
                             "ids": [new_id()]});
        let section_id = section["ids"][0].as_str().unwrap().to_owned();
        let empty = json!({});
        let mut before = tree.clone();
        let reply = match way {
            "save words" => save(person, &id, words).await,
            "save a copy" => {
                let copy = with_new_ids(&cards.children[0]);
                let op = json!([{"op": "insert", "parent": cards.id, "index": 2, "node": copy}]);
                save(person, &id, op).await
            }
            "save a ready-made section" => save(person, &id, json!([section])).await,
            "save a style" => save(person, &id, red(title)).await,
            "save a block with a style" => {
                let node = block(
                    "text",
                    json!({"text": "x"}),
                    json!({"color": "#ff0000"}),
                    vec![],
                );
                let op = json!([{"op": "insert", "parent": hero.id, "index": 0, "node": node}]);
                save(person, &id, op).await
            }
            "save a ready-made section and a style" => {
                let mut patch = vec![section];
                patch.extend(red(&section_id).as_array().unwrap().clone());
                save(person, &id, json!(patch)).await
            }
            "keep words" | "keep a style" | "keep a ready-made section" => {
                let patch = match way {
                    "keep words" => words,
                    "keep a style" => red(title),
                    _ => json!([section]),
                };
                let change = self.suggest(&id, patch).await;
                person
                    .post(&format!("{changes}/{change}/keep"), empty)
                    .await
            }
            "take back a style" => {
                let saved = save(&self.owner, &id, red(title)).await.expect(201).json();
                let change = saved["id"].as_str().unwrap();
                before = draft(&self.app, &id).await;
                person
                    .post(&format!("{changes}/{change}/undo"), empty)
                    .await
            }
            "restore a version" => {
                let versions = format!("/sites/s/pages/{id}/versions");
                let body = json!({"name": "Before"});
                let made = self.owner.post(&versions, body).await.expect(201).json();
                save(&self.owner, &id, red(title)).await.expect(201);
                before = draft(&self.app, &id).await;
                let version = made["id"].as_str().unwrap();
                person
                    .post(&format!("{versions}/{version}/restore"), empty)
                    .await
            }
            "put back a block of a version" | "put back the style of a block" => {
                let versions = format!("/sites/s/pages/{id}/versions");
                let body = json!({"name": "Before"});
                let made = self.owner.post(&versions, body).await.expect(201).json();
                let since = match way {
                    "put back the style of a block" => red(title),
                    _ => json!([{"op": "remove", "id": cards.id}, words[0]]),
                };
                save(&self.owner, &id, since).await.expect(201);
                before = draft(&self.app, &id).await;
                let body = json!({"only": [cards.id, title]});
                let version = made["id"].as_str().unwrap();
                person
                    .post(&format!("{versions}/{version}/restore"), body)
                    .await
            }
            "back to live" | "put back" => {
                let publish = format!("/pages/{id}/publish");
                self.owner.post(&publish, empty.clone()).await.expect(200);
                save(&self.owner, &id, red(title)).await.expect(201);
                if way == "put back" {
                    self.owner.post(&publish, empty.clone()).await.expect(200);
                }
                before = draft(&self.app, &id).await;
                let step = way.replace(' ', "-");
                person.post(&format!("/pages/{id}/{step}"), empty).await
            }
            "own facts for made-up ones" | "take own facts back" => {
                let call =
                    json!([{"op": "set", "id": title, "prop": "text", "value": "Call 0555 0100"}]);
                save(&self.owner, &id, call).await.expect(201);
                let own =
                    json!({"facts": [{"what": "phone", "was": "0555 0100", "now": "0912 345"}]});
                let start = "/sites/s/start";
                let undo = if way == "take own facts back" {
                    let filled = self
                        .owner
                        .post(&format!("{start}/facts"), own.clone())
                        .await;
                    Some(filled.expect(200).json()["filled"]["id"].clone())
                } else {
                    None
                };
                before = draft(&self.app, &id).await;
                match undo {
                    Some(id) => {
                        person
                            .post(&format!("{start}/undo"), json!({"id": id}))
                            .await
                    }
                    None => person.post(&format!("{start}/facts"), own).await,
                }
            }
            "title and address" => {
                let body = json!({"title": "New", "slug": new_id().to_lowercase()});
                person.patch(&format!("/pages/{id}"), body).await
            }
            "home page" => {
                let publish = format!("/pages/{id}/publish");
                self.owner.post(&publish, empty.clone()).await.expect(200);
                person.post(&format!("/pages/{id}/home"), empty).await
            }
            "search engines and sharing" => {
                let path = format!("/pages/{id}/seo");
                let now = self.owner.get(&path).await.expect(200).json();
                let mut body = json!({"revision": now["revision"], "metadata": now["metadata"]});
                body["metadata"]["description"] = json!("Bread");
                person.put(&path, body).await
            }
            "swap a file" => {
                let src = |file: &str| json!(format!("/media/{file}.png"));
                let image = &tree.children[1].children[1].id;
                let op =
                    json!([{"op": "set", "id": image, "prop": "src", "value": src(&self.files.0)}]);
                save(&self.owner, &id, op).await.expect(201);
                before = draft(&self.app, &id).await;
                let body = json!({"replacementId": self.files.1});
                person
                    .post(&format!("/media/{}/replace", self.files.0), body)
                    .await
            }
            "out of the trash" => {
                self.owner.delete(&format!("/pages/{id}")).await.expect(204);
                person.post(&format!("/pages/{id}/restore"), empty).await
            }
            "new page" => {
                let body = json!({"title": "New", "slug": new_id().to_lowercase()});
                person.post("/pages", body).await
            }
            "new page from a layout" => {
                let body =
                    json!({"title": "New", "slug": new_id().to_lowercase(), "layout": "article"});
                person.post("/pages", body).await
            }
            "new page from a saved template" => {
                let save = json!({"page": id, "name": slug});
                let to = "/sites/s/page-templates";
                let made = self.owner.post(to, save).await.expect(201).json();
                let body = json!({"title": "New", "template": made["id"]});
                person.post("/pages", body).await
            }
            "template from a page" => {
                let save = json!({"page": id, "name": slug});
                person.post("/sites/s/page-templates", save).await
            }
            "translate a page"
            | "words of a translation"
            | "arrange a translation like the original"
            | "translate a shared part" => {
                let several = json!({"languages": ["pt"]});
                self.owner.patch("/sites/s", several).await.expect(200);
                let mut of = id.clone();
                if way == "translate a shared part" {
                    let part = json!({"name": slug, "node": with_new_ids(hero)});
                    let made = self.owner.post("/sites/s/parts", part).await;
                    of = made.expect(201).json()["id"].as_str().unwrap().to_owned();
                }
                let path = format!("/pages/{of}/languages/pt");
                if way.starts_with("translate") {
                    person.post(&path, json!({"texts": {}})).await
                } else {
                    let made = self.owner.post(&path, json!({"texts": {}})).await;
                    let own = made.expect(201).json()["own"].clone();
                    let key = format!("{title}.text");
                    let body = json!({"revision": own["revision"], "texts": {key: {"text": "Olá"}},
                                      "layout": way.starts_with("arrange")});
                    let reply = person.put(&path, body).await;
                    let copy = draft(&self.app, own["id"].as_str().unwrap()).await;
                    let new = copy.children[0].children[0].props["text"] == "Olá";
                    assert_eq!(new, reply.status.is_success(), "{}: {}", way, reply.text);
                    reply
                }
            }
            "item fields" => {
                let item = self.item().await;
                // This replaces what somebody else wrote, so they look first.
                let checks = person.get(&format!("/items/{item}/checks")).await;
                let body = json!({"data": {"title": "Two"}, "seen": checks.json()["seen"]});
                person.patch(&format!("/items/{item}"), body).await
            }
            "items in bulk" => {
                let body = json!({"ids": [self.item().await], "action": "set",
                                  "set": {"title": "Three"}});
                person
                    .post(&format!("/collections/{}/items/bulk", self.posts), body)
                    .await
            }
            "copy of an item" => {
                let item = self.item().await;
                person
                    .post(&format!("/items/{item}/duplicate"), empty)
                    .await
            }
            "order of items" => {
                let item = self.item().await;
                let path = format!("/collections/{}/items/order", self.posts);
                person.put(&path, json!({"ids": [item]})).await
            }
            "take an import back" => {
                let path = "/sites/s/imports";
                let file = format!("title\nPost {id}\n");
                let made = (self
                    .owner
                    .send_file(path, "posts.csv", file.as_bytes(), &[])
                    .await)
                    .expect(201);
                let job = made.json()["id"].as_str().unwrap().to_owned();
                crate::import::jobs::finish_all(&self.app.state).await;
                let run = format!("/imports/{job}/run");
                self.owner.post(&run, Value::Null).await.expect(200);
                crate::import::jobs::finish_all(&self.app.state).await;
                person.post(&format!("/imports/{job}/undo"), empty).await
            }
            "import pages" => {
                let file = format!("title\nPost {id}\n");
                person
                    .send_file("/sites/s/imports", "posts.csv", file.as_bytes(), &[])
                    .await
            }
            "import a site" => {
                person
                    .send_file(
                        "/import",
                        "site.zip",
                        &site_zip(&new_id().to_lowercase()),
                        &[],
                    )
                    .await
            }
            "use a template file" => {
                let file = crate::template_files::sample_file(&slug);
                let to = "/sites/s/template-file";
                let sent = person.send_file(to, "x.gesso.zip", &file, &[]).await;
                match sent.status.is_success() {
                    true => {
                        let file = sent.json()["file"].as_str().unwrap().to_owned();
                        person.post(&format!("{to}/{file}"), empty).await
                    }
                    false => sent,
                }
            }
            "follow the theme" => {
                let body = json!({"pages": [id]});
                person.post("/sites/s/appearance/overrides", body).await
            }
            "shared part" => {
                let node = with_new_ids(hero);
                person
                    .post("/sites/s/parts", json!({"name": "Hero", "node": node}))
                    .await
            }
            "layout of posts" => {
                let path = format!("/collections/{}/templates", self.posts);
                person.post(&path, json!({"copy_of": id})).await
            }
            "collection with pages" => {
                let body = json!({"name": slug, "slug": slug, "kit": "posts", "pages": true});
                person.post("/sites/s/collections", body).await
            }
            "header and footer" => {
                let mut look = self
                    .owner
                    .get("/sites/s/appearance")
                    .await
                    .expect(200)
                    .json();
                look["around"] = json!({"header": [], "footer": []});
                person.put("/sites/s/appearance", look).await
            }
            other => panic!("no such way: {other}"),
        };
        (reply, id, before)
    }
}

fn site_zip(name: &str) -> Vec<u8> {
    use std::io::Write;
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    zip.start_file(format!("{name}.html"), options).unwrap();
    zip.write_all(b"<html><body style=\"color:red\"><h1>Hi</h1></body></html>")
        .unwrap();
    zip.finish().unwrap().into_inner()
}

fn with_new_ids(node: &Node) -> Node {
    let mut node = node.clone();
    fn renew(node: &mut Node) {
        node.id = new_id();
        node.children.iter_mut().for_each(renew);
    }
    renew(&mut node);
    node
}

#[tokio::test]
async fn every_way_by_every_role() {
    let desk = Desk::new().await;
    let mut wrong = Vec::new();
    for who in PEOPLE {
        let person = who.sign_in(&desk.app).await;
        for (way, (permission, design)) in WAYS {
            let (reply, page, before) = desk.go(&person, way).await;
            let about = format!("{} ({:?}), {way}: {}", who.name, who.role, reply.text);
            let may = who.can(*permission) && (!design || who.can(Permission::Design));
            if may != reply.status.is_success() || !may && reply.status != 403 {
                wrong.push(format!("{} {about}", reply.status));
                continue;
            }
            if may {
                continue;
            }
            if way.starts_with("save") || way.starts_with("keep") {
                let named = reply.json()["error"] == "needs_design";
                assert_eq!(named, who.can(Permission::Edit), "{about}");
                if named {
                    let block = &reply.json()["block"];
                    let id = block["id"].as_str().unwrap();
                    assert!(!id.is_empty() && block["name"].is_string(), "{about}");
                }
            }
            if *way != "out of the trash" {
                assert_eq!(draft(&desk.app, &page).await, before, "{about}");
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// xorshift, so that a failure comes again.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % sides
    }

    fn pick<'a, T>(&mut self, of: &'a [T]) -> &'a T {
        &of[self.roll(of.len())]
    }
}

fn blocks<'a>(node: &'a Node, parent: Option<&'a str>, out: &mut Vec<(&'a Node, Option<&'a str>)>) {
    out.push((node, parent));
    for child in &node.children {
        blocks(child, Some(&node.id), out);
    }
}

/// One edit that a client could send for this page, and what it is.
fn edit(tree: &Node, dice: &mut Dice) -> (&'static str, Op) {
    let mut all = Vec::new();
    blocks(tree, None, &mut all);
    let (node, parent) = all[1 + dice.roll(all.len() - 1)];
    let parent = parent.unwrap().to_owned();
    let into = |dice: &mut Dice| {
        let boxes: Vec<&(&Node, _)> = all
            .iter()
            .filter(|(n, _)| ["page", "section", "container"].contains(&n.kind.as_str()))
            .collect();
        dice.pick(&boxes).0.id.clone()
    };
    let color = json!(dice.pick(&["#ff0000", "#112233", "#445566"]));
    let id = node.id.clone();
    let of = |value: Value| serde_json::from_value::<Op>(value).unwrap();
    let index = dice.roll(3);
    match dice.roll(13) {
        0 | 1 => (
            "words",
            of(json!({"op": "set", "id": id, "prop": "text", "value": "Other"})),
        ),
        2 => (
            "link",
            of(json!({"op": "set", "id": id, "prop": "href", "value": "/x"})),
        ),
        3 => (
            "style",
            of(json!({"op": "set_style", "id": id, "prop": "color", "value": color})),
        ),
        4 => (
            "no style",
            of(json!({"op": "unset_style", "id": id, "prop": "padding"})),
        ),
        5 => (
            "level",
            of(json!({"op": "set", "id": id, "prop": "level", "value": 2})),
        ),
        6 => {
            let copy = with_new_ids(node);
            (
                "copy",
                of(json!({"op": "insert", "parent": parent, "index": index, "node": copy})),
            )
        }
        7 => {
            let (copy, at) = (with_new_ids(node), into(dice));
            (
                "copy elsewhere",
                of(json!({"op": "insert", "parent": at, "index": 0, "node": copy})),
            )
        }
        8 => {
            let mut copy = with_new_ids(node);
            copy.style.insert("color".into(), color);
            (
                "other copy",
                of(json!({"op": "insert", "parent": parent, "index": 0, "node": copy})),
            )
        }
        9 => {
            let kind = dice.pick(&["text", "heading", "image", "container"]);
            let node = block(kind, json!({}), json!({}), vec![]);
            let at = into(dice);
            (
                "new block",
                of(json!({"op": "insert", "parent": at, "index": 0, "node": node})),
            )
        }
        10 => (
            "order",
            of(json!({"op": "move", "id": id, "parent": parent, "index": index})),
        ),
        11 => {
            let at = into(dice);
            (
                "elsewhere",
                of(json!({"op": "move", "id": id, "parent": at, "index": 0})),
            )
        }
        _ => ("away", of(json!({"op": "remove", "id": id}))),
    }
}

/// Everything about a block that is not what it says, spelled out here apart
/// from the rules that the server uses.
fn look(node: &Node) -> String {
    let content = ["text", "label", "href", "src", "alt", "rich"];
    let props: BTreeMap<&String, &Value> = node
        .props
        .iter()
        .filter(|(key, _)| !content.contains(&key.as_str()) && *key != "anchor")
        .collect();
    let style: BTreeMap<_, _> = node.style.iter().collect();
    json!([node.kind, props, style, node.binding]).to_string()
}

fn is_plain(node: &Node) -> bool {
    let words = ["text", "heading", "image", "button"].contains(&node.kind.as_str());
    let level = node.props.get("level").is_none_or(|level| level == 2);
    let own = ["look", "anchor"]
        .iter()
        .any(|key| node.props.contains_key(*key));
    words && level && !own && node.style.is_empty() && node.children.is_empty()
}

/// What is wrong when somebody without the permission got from one to the other.
fn broken(before: &Node, after: &Node) -> Option<String> {
    let (mut old, mut new) = (Vec::new(), Vec::new());
    blocks(before, None, &mut old);
    blocks(after, None, &mut new);
    let was: HashMap<&str, (&Node, Option<&str>)> =
        old.iter().map(|(n, p)| (n.id.as_str(), (*n, *p))).collect();
    let is: HashMap<&str, (&Node, Option<&str>)> =
        new.iter().map(|(n, p)| (n.id.as_str(), (*n, *p))).collect();
    for (node, parent) in &new {
        if let Some((old, at)) = was.get(node.id.as_str()) {
            if look(old) != look(node) {
                return Some(format!("{} looks different", node.id));
            }
            if at != parent && !is_plain(node) {
                return Some(format!("{} stands elsewhere", node.id));
            }
            if old.props.get("anchor") != node.props.get("anchor") {
                return Some(format!("{} has another anchor", node.id));
            }
            continue;
        }
        if is_plain(node) || (node.kind == "heading" && look(node) == look(&bare("heading"))) {
            continue;
        }
        // A copy, or a part of one: this look was there, and the whole that it
        // came with stands beside its like.
        if !old.iter().any(|(n, _)| look(n) == look(node)) {
            return Some(format!("{} has a new look", node.id));
        }
        let top = parent.is_some_and(|parent| was.contains_key(parent));
        let like = |n: &&Node| look(n) == look(node);
        let beside = |of: &HashMap<&str, (&Node, Option<&str>)>| {
            let there = parent.and_then(|parent| of.get(parent));
            there.is_some_and(|(n, _)| {
                n.children
                    .iter()
                    .filter(|n| n.id != node.id)
                    .any(|n| like(&n))
            })
        };
        if top && !beside(&was) {
            return Some(format!("{} is no copy of a neighbour", node.id));
        }
    }
    for (node, parent) in &old {
        let gone = !is.contains_key(node.id.as_str());
        let whole = parent.is_some_and(|parent| is.contains_key(parent));
        if !gone || !whole || node.kind == "section" || node.style.is_empty() {
            continue;
        }
        let left = is[parent.unwrap()].0;
        if !left.children.iter().any(|n| look(n) == look(node)) {
            return Some(format!("{} is gone, and nothing is like it", node.id));
        }
    }
    None
}

fn bare(kind: &str) -> Node {
    serde_json::from_value(block(kind, json!({"level": 2}), json!({}), vec![])).unwrap()
}

/// 1,000 random edits by somebody who may write but not design. What the
/// server lets through keeps every look, and what only changes words, or takes
/// a copy, is let through.
#[tokio::test]
async fn a_thousand_random_patches() {
    let app = app().await;
    let cora = PEOPLE[3].sign_in(&app).await;
    let dana = PEOPLE[1].sign_in(&app).await;
    let mut dice = Dice(0x5EED_CAFE_F00D_D1CE);
    let mut told: BTreeMap<(&str, bool), usize> = BTreeMap::new();
    let (id, start) = page(&app, "random").await;
    let stored = pages::get(&app.pool, &id).await.unwrap().unwrap();
    let (mut done, mut let_in) = (0, 0);
    while done < 1000 {
        let mut tree = start.clone();
        let (mut patch, mut kinds) = (Vec::new(), Vec::new());
        for _ in 0..1 + dice.roll(3) {
            let (kind, op) = edit(&tree, &mut dice);
            if let Ok(next) = changes::apply(&tree, std::slice::from_ref(&op)) {
                tree = next;
                patch.push(op);
                kinds.push(kind);
            }
        }
        if patch.is_empty() || tree == start {
            continue;
        }
        done += 1;
        let body = json!(patch);
        let reply = save(&cora, &id, body.clone()).await;
        let about = format!("{done}: {body} {}", reply.text);
        let now = draft(&app, &id).await;
        let is_in = reply.status.is_success();
        if is_in {
            let_in += 1;
            assert_eq!(broken(&start, &now), None, "{about}");
        } else {
            assert_eq!(reply.status, 403, "{about}");
            assert_eq!(reply.json()["error"], "needs_design", "{about}");
            assert_eq!(now, start, "{about}");
            let content = |kind: &&str| ["words", "link", "copy", "order"].contains(kind);
            assert!(!kinds.iter().all(content), "{about}");
            // Somebody who may design can do all of it.
            if done % 10 == 0 {
                assert!(save(&dana, &id, body).await.status.is_success(), "{about}");
            }
        }
        if let [kind] = kinds[..] {
            *told.entry((kind, is_in)).or_default() += 1;
        }
        // The next one starts from the same page, without a history.
        let mut conn = app.pool.acquire().await.unwrap();
        pages::update_by(&mut conn, &stored, &Author::default(), Right::Design)
            .await
            .unwrap();
        sqlx::query("DELETE FROM changes")
            .execute(&mut *conn)
            .await
            .unwrap();
    }
    assert!(
        (200..800).contains(&let_in),
        "{let_in} of {done} were let in"
    );
    for kind in ["words", "link", "copy", "order"] {
        assert!(
            told.contains_key(&(kind, true)) && !told.contains_key(&(kind, false)),
            "{told:?}"
        );
    }
    for kind in ["style", "no style", "level", "other copy"] {
        assert!(told.contains_key(&(kind, false)), "{told:?}");
    }
    assert!(!told.contains_key(&("style", true)), "{told:?}");
    for kind in ["new block", "away", "copy elsewhere", "elsewhere"] {
        let both = [true, false].map(|is_in| told.contains_key(&(kind, is_in)));
        assert_eq!(both, [true; 2], "{kind}: {told:?}");
    }
}

/// A page that is written while nobody has the permission stays writable for
/// everybody who had it: what the history needs is still there.
#[tokio::test]
async fn a_writer_can_take_a_section_away_and_bring_it_back() {
    let app = app().await;
    let wim = PEOPLE[2].sign_in(&app).await;
    let (id, tree) = page(&app, "back").await;
    let hero = &tree.children[0];
    save(&wim, &id, json!([{"op": "remove", "id": hero.id}]))
        .await
        .expect(201);
    let back = json!([{"op": "insert", "parent": id, "index": 0, "node": hero}]);
    save(&wim, &id, back.clone()).await.expect(201);
    assert_eq!(draft(&app, &id).await, tree);
    // Not on another page, which never held it.
    let (other, theirs) = page(&app, "other").await;
    let dana = PEOPLE[1].sign_in(&app).await;
    save(&dana, &other, red(&theirs.children[0].id))
        .await
        .expect(201);
    let mut there = back;
    there[0]["parent"] = json!(other);
    save(&wim, &other, there).await.expect(403);
    let changes = gesso_db::changes::list(&app.pool, SITE, &Target::page(&other), None, 10).await;
    assert_eq!(changes.unwrap().len(), 1, "only the one that was let in");
    let method = Method::POST;
    let path = format!("/sites/s/pages/{id}/changes");
    // A suggestion may hold anything, because somebody has to keep it.
    wim.call(method, &path, json!({"patch": red(&hero.id)}))
        .await
        .expect(201);
}
