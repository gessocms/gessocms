//! What holds for every change without a draft, whatever it is about. A new kind
//! needs an example here.

use super::at_once::of_kind;
use super::{agreed, stored, AtOnce, By, Kind};
use crate::content::live::Actor;
use crate::locations::tests::Chain;
use crate::testkit::{App, Person, SITE};
use gesso_core::content::new_id;
use gesso_db::effect;
use gesso_db::schedules::moment;
use serde_json::{json, Value};
use sqlx::{AssertSqlSafe, Connection, SqliteConnection};
use std::collections::BTreeSet;

/// In an order in which each can be asked for once those before are approved.
const KINDS: &[&str] = &[
    "site.details",
    "site.details.undo",
    "page.end",
    "item.end",
    "item.order",
    "menu.words",
    "form.words",
    "pages.publish",
    "import.undo",
    "media.describe",
    "collection.update",
    "field.update",
    "field.order",
    "location.change",
    "location.change.back",
    "location.offers",
    "location.where",
    "location.answer",
    "location.trial",
    "location.trial.end",
    "appearance.restore",
];

struct Example {
    target: String,
    change: Value,
    /// Another part of the same thing, when it has parts.
    part: Option<Value>,
    /// What somebody else does meanwhile that makes the change another one,
    /// though no line of it says so.
    meanwhile: String,
    /// What somebody else does beside it, which is not in the way.
    beside: String,
}

struct Site {
    chain: Chain,
    eddie: Person,
    bea: Person,
    form: String,
    picture: String,
    /// A list with three entries and a field with a text.
    list: String,
    import: String,
}

/// Everything that can be asked for, and nothing else.
fn all() -> BTreeSet<&'static str> {
    let source = include_str!("../reviews.rs");
    let from = source.find("enum Kind {").unwrap();
    let names = source[from..].split("\n}\n").next().unwrap();
    let names = names.split("rename = \"").skip(1);
    let names = names.map(|name| name.split('"').next().unwrap());
    let at_once = |name: &&str| {
        let kind = Kind::parse(name).unwrap();
        of_kind!(kind, Body => Some(<Body as AtOnce>::NEEDS), else None).is_some()
    };
    names.filter(at_once).collect()
}

impl Site {
    async fn new() -> Self {
        let app = App::new().await;
        crate::templates::apply(&app.pool, SITE, "local-business")
            .await
            .unwrap();
        let chain = Chain::on(app, 3, 3).await;
        let app = &chain.app;
        let eddie = app.person("eddie", "editor").await;
        let bea = app.person("bea", "owner").await;
        let head = &chain.head;
        // The footer has one of the made-up details.
        let start = head.get("/sites/s/start").await.expect(200).json();
        let phone = start["facts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|fact| fact["what"] == "phone");
        let phone = phone.unwrap()["text"].as_str().unwrap().to_owned();
        let mut look = head.get("/sites/s/appearance").await.expect(200).json();
        look["footer"] = json!({ "show": true, "text": format!("Call {phone}") });
        head.put("/sites/s/appearance", look).await.expect(200);
        let more = json!({ "languages": ["pt"] });
        head.patch("/sites/s", more).await.expect(200);
        let form = json!({ "title": "Survey", "fields": [{ "label": "Name", "kind": "text", "required": true }] });
        let form = head.post("/sites/s/forms", form).await.expect(201).json();
        let picture = head.upload(9).await;
        let made = json!({ "name": "Notes", "slug": "notes", "route": "notes" });
        let made = head.post("/sites/s/collections", made).await;
        let list = id(&made.expect(201).json());
        let field = json!({ "name": "Size", "key": "size", "type": "text" });
        let fields = format!("/collections/{list}/fields");
        head.post(&fields, field).await.expect(201);
        for (slug, size) in [("one", "big"), ("two", "12"), ("three", "13")] {
            let note = json!({ "slug": slug, "status": "published", "data": { "title": slug, "size": size } });
            head.post(&format!("/collections/{list}/items"), note)
                .await
                .expect(201);
        }
        let import = new_id();
        let on = json!({ "requireApproval": true });
        let site = Self {
            form: id(&form),
            picture: id(&picture),
            list,
            import,
            eddie,
            bea,
            chain,
        };
        site.run(&format!(
            "INSERT INTO import_jobs (id, site_id, user_id, state, source, created_at, updated_at, started_at, finished_at)
             VALUES ('{}', '{SITE}', '{}', 'done', 'old.xml', 1, 1, 1, 1);
             INSERT INTO import_entries (job_id, seq, step, source, state)
             SELECT id, 1, 'link', 'old', 'done' FROM import_jobs;
             UPDATE items SET position = 1 WHERE slug = 'one';
             UPDATE items SET position = 2 WHERE slug = 'two';
             UPDATE items SET position = 3 WHERE slug = 'three'",
            site.import, site.eddie.id
        ))
        .await;
        site.chain.head.put("/sites/s/policy", on).await.expect(200);
        site
    }

    async fn run(&self, sql: &str) {
        let sql = AssertSqlSafe(sql.to_owned());
        sqlx::raw_sql(sql)
            .execute(&self.chain.app.pool)
            .await
            .unwrap();
    }

    async fn text(&self, sql: &str) -> String {
        let sql = AssertSqlSafe(sql.to_owned());
        let found = sqlx::query_scalar(sql)
            .fetch_one(&self.chain.app.pool)
            .await;
        found.unwrap()
    }

    /// One more location like the first one.
    fn shop(&self) -> String {
        format!(
            "INSERT INTO items (id, collection_id, slug, data_json, position, created_at, updated_at)
             SELECT '{}', collection_id, 'shop-9', data_json, 99, 1, 1 FROM items WHERE slug = 'shop-0'",
            new_id()
        )
    }

    async fn example(&self, kind: &str) -> Example {
        let chain = &self.chain;
        let site = SITE.to_owned();
        let look = "UPDATE site_appearance SET document = json_set(document, ";
        let (target, change, part, meanwhile, beside) = match kind {
            "site.details" => {
                let start = chain.head.get("/sites/s/start").await.expect(200).json();
                let facts = start["facts"].as_array().unwrap();
                let was = |what: &str| {
                    let fact = facts.iter().find(|fact| fact["what"] == what);
                    fact.unwrap_or_else(|| panic!("{what}: {start}"))["text"].clone()
                };
                let fact = |what: &str, now: &str| {
                    json!({ "facts": [{ "what": what, "was": was(what), "now": now }] })
                };
                (
                    site,
                    fact("phone", "+351 21 000 00 00"),
                    Some(fact("address", "Rua do Sol 7, Porto")),
                    format!(
                        "UPDATE pages SET tree_json = replace(tree_json, '{}', 'gone')",
                        was("phone").as_str().unwrap()
                    ),
                    String::new(),
                )
            }
            "site.details.undo" => {
                let start = chain.head.get("/sites/s/start").await.expect(200).json();
                (
                    site,
                    json!({ "id": start["filled"]["id"] }),
                    None,
                    "UPDATE pages SET title = title || ' new', updated_at = updated_at + 1".to_owned(),
                    String::new(),
                )
            }
            "page.end" => {
                let page = chain.app.page("market").await;
                let path = format!("/pages/{page}");
                let bypass = [(crate::policy::BYPASS_HEADER, "Legal%20asked%20for%20it")];
                let post = axum::http::Method::POST;
                let live = format!("{path}/publish");
                let went = chain.head.call_with(post, &live, json!({}), &bypass).await;
                went.expect(200);
                let end = moment(gesso_db::now_ms() + 3_600_000);
                let gone = format!("UPDATE pages SET published_at = NULL WHERE id = '{page}'");
                (page, json!({ "endAt": end }), None, gone, String::new())
            }
            "item.end" => {
                let item = self.text("SELECT id FROM items WHERE slug = 'one'").await;
                let end = moment(gesso_db::now_ms() + 3_600_000);
                let gone = format!("UPDATE items SET published_at = NULL WHERE id = '{item}'");
                (item, json!({ "endAt": end }), None, gone, String::new())
            }
            "item.order" => {
                let three = self.text("SELECT id FROM items WHERE slug = 'three'").await;
                let two = self.text("SELECT id FROM items WHERE slug = 'two'").await;
                (
                    self.list.clone(),
                    json!({ "ids": [three], "after": null }),
                    Some(json!({ "ids": [two], "after": null })),
                    "UPDATE items SET deleted_at = 1 WHERE slug = 'two'".to_owned(),
                    "UPDATE items SET data_json = json_set(data_json, '$.title', 'Uno') WHERE slug = 'one'".to_owned(),
                )
            }
            "menu.words" => {
                let now = chain.head.get("/sites/s/appearance").await.expect(200).json();
                let words = |words: Value| {
                    let mut words = words;
                    words["revision"] = now["revision"].clone();
                    json!({ "lang": "pt", "words": words })
                };
                (
                    site,
                    words(json!({ "footer": "Volte logo" })),
                    None,
                    format!("{look}'$.languages', json('{{\"pt\":{{\"footer\":\"Oi\"}}}}'))"),
                    format!("{look}'$.head_html', '<!-- x -->')"),
                )
            }
            "form.words" => (
                self.form.clone(),
                json!({ "lang": "pt", "words": { "title": "Pesquisa", "fields": [{ "label": "Nome" }] } }),
                None,
                "UPDATE forms SET title = 'Another question'".to_owned(),
                "UPDATE forms SET active = 0".to_owned(),
            ),
            "pages.publish" => {
                let page = chain.app.page("fresh").await;
                let edited = format!("UPDATE pages SET title = 'Other words' WHERE id = '{page}'");
                let ids = json!({ "ids": [page] });
                (page, ids, None, edited, String::new())
            }
            "import.undo" => (
                self.import.clone(),
                json!({}),
                None,
                "UPDATE import_jobs SET state = 'undoing'".to_owned(),
                String::new(),
            ),
            "media.describe" => (
                self.picture.clone(),
                json!({ "alt": "A grey wall" }),
                Some(json!({ "name": "wall.png" })),
                "UPDATE media SET alt = 'A white wall'".to_owned(),
                "UPDATE media SET original_name = 'other.png'".to_owned(),
            ),
            "collection.update" => (
                self.list.clone(),
                json!({ "route": "news" }),
                Some(json!({ "description": "All the news" })),
                "UPDATE collections SET route = 'press' WHERE slug = 'notes'".to_owned(),
                "UPDATE collections SET name = 'Notices' WHERE slug = 'notes'".to_owned(),
            ),
            "field.update" => (
                self.text("SELECT id FROM fields WHERE key = 'size'").await,
                json!({ "type": "number", "accept_loss": true }),
                Some(json!({ "help": "In litres" })),
                "UPDATE items SET data_json = json_set(data_json, '$.size', 'very big') WHERE slug = 'two'"
                    .to_owned(),
                "UPDATE fields SET name = 'Volume' WHERE key = 'size'".to_owned(),
            ),
            "field.order" => {
                let fields = "SELECT json_group_array(id) FROM
                     (SELECT id FROM fields WHERE collection_id = (SELECT id FROM collections WHERE slug = 'notes')
                      ORDER BY position DESC)";
                let ids: Value = serde_json::from_str(&self.text(fields).await).unwrap();
                (
                    self.list.clone(),
                    json!({ "ids": ids }),
                    None,
                    format!("UPDATE fields SET position = position + 7 WHERE id = {}", said(&ids[1])),
                    "UPDATE fields SET help = 'Words' WHERE key = 'size'".to_owned(),
                )
            }
            "location.change" => {
                let service = chain.item("service-0").await;
                let only = format!(
                    "INSERT OR REPLACE INTO location_where (item_id, at)
                     VALUES ('{service}', '{{\"how\":\"only\",\"groups\":[],\"places\":[]}}')"
                );
                (
                    new_id(),
                    json!({ "title": "Price", "where": { "how": "all" },
                        "act": { "does": "price", "entry": service, "price": "$987", "mode": "replace" } }),
                    None,
                    only,
                    "UPDATE items SET published_at = published_at + 1 WHERE slug = 'one'".to_owned(),
                )
            }
            "location.change.back" => (
                self.text("SELECT id FROM location_changes WHERE back_at IS NULL").await,
                json!({}),
                None,
                self.shop(),
                String::new(),
            ),
            "location.offers" => {
                let (shop, service) = (chain.item("shop-0").await, chain.item("service-1").await);
                let cell = |what: &str, says: &str| {
                    json!({ "locations": [shop], "entries": [service], what: says })
                };
                let where_ = format!(
                    "INSERT OR REPLACE INTO location_where (item_id, at)
                     VALUES ('{service}', '{{\"how\":\"only\",\"groups\":[],\"places\":[]}}')"
                );
                let beside = format!(
                    "INSERT INTO location_offers (location_id, item_id, note, updated_at) VALUES ('{shop}', '{service}', 'Ask', 1)"
                );
                (shop.clone(), cell("price", "$99"), Some(cell("note", "On Fridays")), where_, beside)
            }
            "location.where" => {
                let shop = chain.item("shop-0").await;
                (
                    chain.item("service-2").await,
                    json!({ "where": { "how": "only", "places": [shop] }, "clear": false }),
                    None,
                    self.shop(),
                    String::new(),
                )
            }
            "location.answer" => {
                let (shop, service) = (chain.item("shop-1").await, chain.item("service-1").await);
                let question = new_id();
                self.run(&format!(
                    "INSERT INTO location_requests (id, site_id, location_id, item_id, offered, asked_at)
                     VALUES ('{question}', '{SITE}', '{shop}', '{service}', 0, 1)"
                ))
                .await;
                (
                    question.clone(),
                    json!({ "ids": [question], "yes": true }),
                    None,
                    format!("DELETE FROM items WHERE id = '{service}'"),
                    String::new(),
                )
            }
            "location.trial" => {
                let mut blocks = chain.drawn().await;
                blocks.push(json!({ "id": new_id(), "kind": "text", "props": { "text": "New layout." } }));
                chain.draw(&json!(blocks)).await;
                (
                    chain.layout.clone(),
                    json!({ "few": [chain.item("shop-0").await] }),
                    None,
                    format!(
                        "UPDATE pages SET tree_json = replace(tree_json, 'New layout.', 'Newer.') WHERE id = '{}'",
                        chain.layout
                    ),
                    String::new(),
                )
            }
            "location.trial.end" => (
                site,
                json!({}),
                None,
                "UPDATE location_trials SET few = '[]'".to_owned(),
                String::new(),
            ),
            "appearance.restore" => {
                let path = "/sites/s/appearance";
                let bypass = [(crate::policy::BYPASS_HEADER, "Legal%20asked%20for%20it")];
                for text in ["First", "Second"] {
                    let mut next = chain.head.get(path).await.expect(200).json();
                    next["footer"] = json!({ "show": true, "text": text });
                    let put = axum::http::Method::PUT;
                    chain.head.call_with(put, path, next, &bypass).await.expect(200);
                }
                let all = chain.head.get("/sites/s/appearance/versions").await;
                let version = all.expect(200).json()["versions"][1]["id"].clone();
                (
                    site,
                    json!({ "version": version }),
                    None,
                    format!("{look}'$.footer.text', 'Third')"),
                    format!("{look}'$.head_html', '<!-- y -->')"),
                )
            }
            other => panic!("{other} needs an example here"),
        };
        Example {
            target,
            change,
            part,
            meanwhile,
            beside,
        }
    }

    async fn ask(&self, kind: &str, target: &str, change: &Value) -> Value {
        let body = json!({ "kind": kind, "targetId": target, "change": change });
        let made = self.eddie.post("/sites/s/reviews", body).await;
        assert_eq!(made.status.as_u16(), 201, "{kind}: {}", made.text);
        made.json()
    }

    async fn waiting(&self) -> i64 {
        let waiting = "SELECT count(*) FROM review_requests WHERE status = 'pending'";
        sqlx::query_scalar(waiting)
            .fetch_one(&self.chain.app.pool)
            .await
            .unwrap()
    }

    /// Whether an approval would carry it out as things are.
    async fn holds(&self, conn: &mut SqliteConnection, id: &str) -> bool {
        let Ok(request) = stored(conn, id).await else {
            panic!("the request is there");
        };
        // Some of what is written here can never be there, and is not read.
        let Ok(outdated) = request.outdated(conn).await else {
            return false;
        };
        let user = request.requested_by.as_deref().unwrap();
        let actor = Actor { user, ip: None };
        let same = agreed(conn, &self.chain.app.state, actor, &request.proposal).await;
        !outdated && matches!(same, Ok(true))
    }

    /// Whether it would after somebody else did `sql`, and in how many rows that
    /// was. Nothing when the database refuses it.
    async fn holds_after(&self, id: &str, sql: &str) -> Option<(bool, u64)> {
        let mut conn = self.chain.app.pool.acquire().await.unwrap();
        let mut tx = conn.begin().await.unwrap();
        let sql = AssertSqlSafe(sql.to_owned());
        let done = sqlx::raw_sql(sql).execute(&mut *tx).await.ok()?;
        let holds = self.holds(&mut tx, id).await;
        tx.rollback().await.unwrap();
        Some((holds, done.rows_affected()))
    }

    /// A statement for each value that the request takes the place of, by which
    /// somebody else writes something there first.
    async fn others(&self, id: &str) -> Vec<String> {
        let mut conn = self.chain.app.pool.acquire().await.unwrap();
        let mut tx = conn.begin().await.unwrap();
        let Ok(request) = stored(&mut tx, id).await else {
            panic!("the request is there");
        };
        let (proposal, user) = (&request.proposal, self.eddie.id.as_str());
        let actor = Actor { user, ip: None };
        let seen = effect::begin_in(&mut tx).await.unwrap();
        of_kind!(proposal.kind, Body => {
            let Ok(body) = proposal.body::<Body>() else { panic!("it can be read") };
            let by = By { actor, writer: user, backer: user };
            let made = body.make(&mut tx, &self.chain.app.state, proposal.on(), by).await;
            assert!(made.is_ok());
        }, else panic!("only these"));
        let lines = seen.lines_in(&mut tx, user).await.unwrap();
        assert!(!lines.is_empty());
        let mut out = Vec::new();
        for line in lines {
            let about = &line[0];
            if about[1] != "UPDATE" || line[3] == "@now" {
                continue;
            }
            let (table, column) = (about[0].as_str().unwrap(), about[3].as_str().unwrap());
            let keys =
                "SELECT group_concat('\"' || name || '\"') FROM pragma_table_info(?) WHERE pk > 0";
            let keys: String = sqlx::query_scalar(keys)
                .bind(table)
                .fetch_one(&mut *tx)
                .await
                .unwrap();
            let at = line[1].as_str().unwrap();
            let path = at
                .split('/')
                .skip(1)
                .map(|step| match step.parse::<usize>() {
                    Ok(n) => format!("[{n}]"),
                    Err(_) => format!(".\"{step}\""),
                });
            let value = match at {
                "" => format!("CASE typeof(\"{column}\") WHEN 'integer' THEN \"{column}\" + 1 ELSE ifnull(\"{column}\", '') || 'x' END"),
                _ => format!("json_set(\"{column}\", '${}', 'meanwhile')", path.collect::<String>().replace('\'', "''")),
            };
            out.push(format!(
                "UPDATE \"{table}\" SET \"{column}\" = {value} WHERE json_array({keys}) = '{}'",
                about[2]
                    .to_string()
                    .replace("@who", user)
                    .replace('\'', "''")
            ));
        }
        tx.rollback().await.unwrap();
        out
    }
}

fn id(made: &Value) -> String {
    made["id"].as_str().unwrap().to_owned()
}

fn said(id: &Value) -> String {
    format!("'{}'", id.as_str().unwrap())
}

#[tokio::test]
async fn an_approval_of_any_kind_is_for_what_was_seen_and_nothing_else() {
    let known: BTreeSet<&str> = KINDS.iter().copied().collect();
    assert_eq!(known, all(), "each kind needs an example here");
    let site = Site::new().await;
    let mut wrong = Vec::new();
    let mut check = |is_right: bool, what: String| {
        if !is_right {
            wrong.push(what);
        }
    };
    for kind in KINDS {
        let one = site.example(kind).await;
        let request = site.ask(kind, &one.target, &one.change).await;
        let request_id = id(&request);

        // Nothing has changed, only the time and who does it.
        let nothing = site.holds_after(&request_id, "SELECT 1").await;
        check(nothing.unwrap().0, format!("{kind}: as it was"));
        // Whatever it takes the place of is something else by now.
        let mut tried = 0;
        for sql in site.others(&request_id).await {
            if let Some((holds, rows)) = site.holds_after(&request_id, &sql).await {
                check(
                    !holds || rows == 0,
                    format!("{kind}: carried out after {sql}"),
                );
                tried += rows;
            }
        }
        println!("{kind}: {tried} values");
        // So is something that it depends on.
        let (holds, rows) = site.holds_after(&request_id, &one.meanwhile).await.unwrap();
        check(rows > 0, format!("{kind}: {} does nothing", one.meanwhile));
        check(
            !holds,
            format!("{kind}: carried out after {}", one.meanwhile),
        );
        if !one.beside.is_empty() {
            let (holds, rows) = site.holds_after(&request_id, &one.beside).await.unwrap();
            check(
                rows > 0 && holds,
                format!("{kind}: not in the way: {}", one.beside),
            );
        }

        // Another part is a request beside it, and the same again takes its place.
        let mut waits = 1;
        let mut other = None;
        if let Some(part) = &one.part {
            other = Some(id(&site.ask(kind, &one.target, part).await));
            waits = 2;
        }
        check(
            site.waiting().await == waits,
            format!("{kind}: with another part"),
        );
        let request = site.ask(kind, &one.target, &one.change).await;
        check(
            site.waiting().await == waits,
            format!("{kind}: the same again"),
        );

        let path = format!("/reviews/{}", id(&request));
        let yes = json!({ "action": "approve", "digest": request["digest"] });
        let done = site.bea.post(&path, yes).await;
        check(done.status == 200, format!("{kind}: {}", done.text));
        // The other part can be approved after it, unless the two touch: an entry
        // that moves up moves the others.
        if let Some(other) = other {
            let (holds, _) = site.holds_after(&other, "SELECT 1").await.unwrap();
            check(
                holds == (*kind != "item.order"),
                format!("{kind}: the other part"),
            );
        }
        // What is left is still there for whoever asked for it.
        check(
            site.waiting().await == waits - 1,
            format!("{kind}: after the approval"),
        );
        site.run("UPDATE review_requests SET status = 'withdrawn' WHERE status = 'pending'")
            .await;
        site.chain.settled().await;
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
