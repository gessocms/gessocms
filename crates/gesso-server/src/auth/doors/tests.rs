//! Every address against every kind of role, inside and outside the part of
//! the site that somebody works on.

use super::{door, Where, DOORS};
use crate::testkit::{App, Person, Reply, SITE};
use axum::http::{Method, StatusCode};
use gesso_core::content::new_id;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

/// Addresses below `/api/auth` and `/api/editor` for people who are not signed
/// in, or not yet. Everything else has a line in [`super`].
const NO_SESSION: &[&str] = &[
    "/api/auth/invite/accept",
    "/api/auth/invite/begin",
    "/api/auth/invite/finish",
    "/api/auth/invite/look",
    "/api/auth/login/begin",
    "/api/auth/login/finish",
    "/api/auth/move",
    "/api/auth/move/finish",
    "/api/auth/oidc/.well-known/openid-configuration",
    "/api/auth/oidc/authorize",
    "/api/auth/oidc/keys",
    "/api/auth/oidc/token",
    "/api/auth/password/forgot",
    "/api/auth/password/login",
    "/api/auth/password/recover",
    "/api/auth/setup",
    "/api/auth/setup/begin",
    "/api/auth/setup/finish",
    "/api/auth/sso/begin",
    "/api/auth/sso/callback",
    "/api/auth/status",
    "/api/auth/support/enter",
    "/api/auth/support/look",
];

/// What nobody outside may ever read.
const SECRET: &str = "harbour";

/// One half of the site: `branch`, or everything else.
#[derive(Debug, Clone)]
struct Half {
    page: String,
    collection: String,
    item: String,
    change: String,
    request: String,
    thread: String,
    version: String,
    media: String,
    spare: String,
    link: String,
}

fn id(reply: Reply) -> String {
    let made = reply.json();
    let id = made["id"].as_str();
    let id = id
        .or(made["page"]["id"].as_str())
        .or(made["link"]["id"].as_str());
    id.unwrap_or_else(|| panic!("{made}")).to_owned()
}

impl Half {
    /// `word` is in every text that visitors do not see.
    async fn new(app: &App, owner: &Person, at: &str, word: &str, shade: u8) -> Self {
        let post = async |path: String, body: Value| {
            let reply = owner.post(&path, body).await;
            assert!(reply.status.is_success(), "{path}: {}", reply.text);
            id(reply)
        };
        let page = post(
            "/pages".into(),
            json!({ "title": format!("{word} page"), "slug": at }),
        )
        .await;
        let bin = json!({ "title": format!("{word} bin"), "slug": format!("{at}/bin") });
        let trashed = post("/pages".into(), bin).await;
        let trash = owner.delete(&format!("/pages/{trashed}")).await;
        assert!(trash.status.is_success(), "{}", trash.text);
        let kit = json!({ "name": format!("{at} news"), "slug": format!("{at}-news") });
        let collection = post("/sites/s/collections".into(), kit).await;
        let entry = json!({ "slug": format!("{word}-entry"), "data": { "title": format!("{word} entry") } });
        let item = post(format!("/collections/{collection}/items"), entry).await;
        let section = json!({ "op": "insert_section", "parent": root(owner, &page).await, "index": 0,
                              "section": "opening", "ids": [new_id()] });
        let idea = json!({ "keep": false, "patch": [section] });
        let change = post(format!("/sites/s/pages/{page}/changes"), idea).await;
        // The suggestions of an app, with that one in them.
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "INSERT INTO change_sets (id, site_id, app, note, created_at, updated_at, expires_at)
                 VALUES ('ch_{at}', '{SITE}', 'App', '{word} plan', 1, 1, 9000000000000);
             UPDATE changes SET set_id = 'ch_{at}' WHERE id = '{change}';"
        )))
        .execute(&app.pool)
        .await
        .unwrap();
        let change = format!("ch_{at}");
        let version = json!({ "name": format!("{word} version") });
        let version = post(format!("/sites/s/pages/{page}/versions"), version).await;
        let say = json!({ "body": format!("{word} thought") });
        let thread = post(format!("/pages/{page}/comments"), say).await;
        let gone =
            json!({ "slug": format!("{word}-gone"), "data": { "title": format!("{word} gone") } });
        let gone = post(format!("/collections/{collection}/items"), gone).await;
        let gone = owner.delete(&format!("/items/{gone}")).await;
        assert!(gone.status.is_success(), "{}", gone.text);
        // One that visitors see, with a change that they do not.
        let online = json!({ "slug": format!("{at}-one"), "status": "published",
                             "data": { "title": format!("{at} one") } });
        let online = post(format!("/collections/{collection}/items"), online).await;
        let ask = json!({ "kind": "item.update", "targetId": online, "message": format!("{word} request"),
                          "change": { "data": { "title": format!("{word} next") } } });
        let request = post("/sites/s/reviews".into(), ask).await;
        let media = owner.upload(shade).await["id"].as_str().unwrap().to_owned();
        let spare = owner.upload(shade + 1).await["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let link = json!({ "days": 7, "comments": false, "note": format!("{word} link"), "password": null });
        let link = post(format!("/pages/{page}/preview-links"), link).await;
        let now = owner.get(&format!("/pages/{page}/approval")).await.json();
        let later = json!({ "revision": now["revision"], "publish_at": "2099-01-01T00:00:00Z" });
        let later = owner.post(&format!("/pages/{page}/schedule"), later).await;
        assert!(later.status.is_success(), "{}", later.text);
        Self {
            page,
            collection,
            item,
            change,
            request,
            thread,
            version,
            media,
            spare,
            link,
        }
    }

    /// The address with what belongs to this half in it.
    fn fill(&self, route: &str) -> String {
        let mut last = "";
        let parts = route.split('/').map(|part| {
            let before = std::mem::replace(&mut last, part);
            let Some(name) = part.strip_prefix('{') else {
                return part.to_owned();
            };
            match (before, name.trim_end_matches('}').trim_start_matches('*')) {
                ("sites", _) => SITE.to_owned(),
                ("pages", _) => self.page.clone(),
                ("items" | "one", _) => self.item.clone(),
                ("collections", _) => self.collection.clone(),
                ("changes", _) => self.change.clone(),
                ("of", _) => self.page.clone(),
                ("reviews", _) => self.request.clone(),
                ("comments", _) => self.thread.clone(),
                ("versions", _) => self.version.clone(),
                ("media", _) => self.media.clone(),
                ("preview-links", _) => self.link.clone(),
                ("templates", _) => "portfolio".to_owned(),
                ("languages" | "menu" | "words", _) => "pt".to_owned(),
                _ => "x".to_owned(),
            }
        });
        parts.collect::<Vec<_>>().join("/")
    }

    fn places(&self, at: &str) -> Value {
        // The other language of the site has a folder of its own.
        json!([{ "kind": "folder", "at": at }, { "kind": "folder", "at": format!("pt/{at}") },
               { "kind": "collection", "id": self.collection }])
    }
}

/// The first element of a page.
async fn root(owner: &Person, page: &str) -> String {
    let page = owner
        .get(&format!("/pages/{page}"))
        .await
        .expect(200)
        .json();
    page["root"]["id"].as_str().unwrap().to_owned()
}

struct World {
    app: App,
    owner: Person,
    mine: Half,
    other: Half,
}

/// Everything that a role can hold for a part of a site.
const FOR_A_PART: &[&str] = &[
    "edit",
    "comment",
    "publish",
    "approve",
    "design",
    "delete",
    "purge",
    "bypassApproval",
];

impl World {
    async fn new() -> Self {
        let app = App::with(|config| {
            config.rate_limit_burst = 1_000_000;
            config.site_limits.site_rate_limit_burst = 1_000_000;
        })
        .await;
        let owner = app.person("olga", "owner").await;
        let pt = json!({ "languages": ["pt"] });
        owner.patch("/sites/s", pt).await.expect(200);
        let mine = Half::new(&app, &owner, "branch", "meadow", 10).await;
        let other = Half::new(&app, &owner, "head", SECRET, 200).await;
        Self {
            app,
            owner,
            mine,
            other,
        }
    }

    /// The entries of their half are the locations of the site.
    async fn with_locations(&self) {
        for sql in [
            "INSERT INTO site_extensions (site_id, extension_id, updated_at) SELECT site_id, 'locations', 0
             FROM collections WHERE id = ?",
            "INSERT INTO location_sites (site_id, collection_id, created_at) SELECT site_id, id, 0
             FROM collections WHERE id = ?",
        ] {
            let query = sqlx::query(sql).bind(&self.mine.collection);
            query.execute(&self.app.pool).await.unwrap();
        }
    }

    /// Somebody who holds this for the branch.
    async fn at_branch(&self, name: &str, holds: &[&str]) -> Person {
        let places = self.mine.places("branch");
        self.app.with_role(name, json!(holds), Some(places)).await
    }
}

/// Every method with its address that belongs to the editor.
async fn routes(owner: &Person) -> Vec<(Method, String)> {
    let mut all = Vec::new();
    for (path, methods) in owner.addresses().await {
        if !path.starts_with("/api/auth/") && !path.starts_with("/api/editor/") {
            continue;
        }
        let methods = methods.split(',').map(str::trim);
        for method in methods.filter(|m| !matches!(*m, "HEAD" | "OPTIONS")) {
            all.push((method.parse().unwrap(), path.clone()));
        }
    }
    all.sort_by_key(|(method, path): &(Method, String)| (path.clone(), method.to_string()));
    assert!(all.len() > 280, "{}", all.len());
    all
}

/// What the door said: in, not with this role, or not in this part.
fn said(reply: &Reply, about: &str) -> char {
    match (reply.status, reply.json()["error"].as_str()) {
        (StatusCode::NO_CONTENT, _) => '+',
        (StatusCode::FORBIDDEN, Some("outside")) => 'o',
        (StatusCode::FORBIDDEN, Some("forbidden")) => '-',
        _ => panic!(
            "{about} is not behind a guard: {} {}",
            reply.status, reply.text
        ),
    }
}

const TABLE: &str = "src/auth/doors/table.txt";

/// The table is what the router says when it is asked. A new address without a
/// line fails here, and so does one whose rule changes without the table, or
/// that is not behind a guard. After a change that is meant:
/// `GESSO_WRITE_TABLE=1 cargo test -p gesso-server every_address`.
#[tokio::test]
async fn every_address_against_every_role_and_limit() {
    let world = World::new().await;
    let mut people = Vec::new();
    for role in ["viewer", "reviewer", "contributor", "editor", "owner"] {
        people.push((role, world.app.person(&format!("a {role}"), role).await));
    }
    let all: Vec<&str> = json_names();
    let app = &world.app;
    people.push(("all", app.with_role("all", json!(all), None).await));
    people.push(("part", app.with_role("part", json!(FOR_A_PART), None).await));
    people.push(("none", app.with_role("none", json!([]), None).await));
    people.push(("branch", world.at_branch("branch", FOR_A_PART).await));
    people.push(("reads", world.at_branch("reads", &[]).await));

    let mut table = String::from(
        "# Who gets in where, as the router says it. Made by auth/doors/tests.rs.\n\
         # + in, - not with this role, o outside the part of the site that they work on.\n\
         # Two signs: with something of their part, and with something outside.\n\
         # `asks` is let in, and what is behind it leaves out or refuses the rest.\n\
         # all: own role with every permission. part: with all that can be limited.\n\
         # none: with none. branch and reads: part and none for one folder and collection.\n\n",
    );
    let names: Vec<_> = people
        .iter()
        .map(|(name, _)| format!("{name:<11}"))
        .collect();
    writeln!(table, "{}", names.concat()).unwrap();
    let mut undecided = Vec::new();
    let mut there = BTreeSet::new();
    for (method, route) in routes(&world.owner).await {
        there.insert(format!("{method} {route}"));
        if NO_SESSION.contains(&route.as_str()) {
            assert!(door(&method, &route).is_none(), "{route}");
            continue;
        }
        let Some((_, place)) = door(&method, &route) else {
            undecided.push(format!("{method} {route}"));
            continue;
        };
        for (_, person) in &people {
            let about = format!("{method} {route}");
            let ins = person.knock(method.clone(), &world.mine.fill(&route)).await;
            let out = person
                .knock(method.clone(), &world.other.fill(&route))
                .await;
            let signs = [said(&ins, &about), said(&out, &about)];
            write!(table, "{:<11}", signs.iter().collect::<String>()).unwrap();
        }
        let asks = if place == Where::Asks { "  asks" } else { "" };
        writeln!(table, "{method:<6} {route}{asks}").unwrap();
    }
    assert!(
        undecided.is_empty(),
        "who may use these, and where? Decide in auth/doors.rs: {undecided:#?}"
    );
    let gone: Vec<_> = DOORS
        .iter()
        .flat_map(|(path, lines)| lines.iter().map(move |line| format!("{} {path}", line.0)))
        .filter(|one| !there.contains(one))
        .collect();
    assert!(gone.is_empty(), "not there any more: {gone:#?}");

    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(TABLE);
    if std::env::var_os("GESSO_WRITE_TABLE").is_some() {
        std::fs::write(&file, &table).unwrap();
    }
    let kept = std::fs::read_to_string(&file).unwrap_or_default();
    let changed: Vec<_> = table.lines().filter(|line| !kept.contains(line)).collect();
    assert!(kept == table, "{TABLE} says something else: {changed:#?}");
}

/// The names of all permissions, as the interface has them.
fn json_names() -> Vec<&'static str> {
    let names = gesso_core::roles::Permission::ALL.map(|one| json!(one));
    let names = names.iter().map(|one| one.as_str().unwrap().to_owned());
    names.map(|name| &*name.leak()).collect()
}

/// Nothing that visitors do not see leaves its part of the site, whichever
/// address somebody asks.
#[tokio::test]
async fn no_answer_shows_what_is_outside() {
    // With nothing there, or only in ways that this test does not go.
    const NOT_HERE: &[&str] = &[
        // Without an add-on.
        "/api/editor/collections/{id}/addon-files/{addon}/{format}",
        "/api/editor/sites/{site_id}/addons/{id}/preview/{block}",
        "/api/editor/pages/{id}/schedule",
        "/api/editor/items/{id}/schedule",
        "/api/editor/pages/{id}/live",
        "/api/editor/items/{id}/live",
        "/api/editor/pages/{id}/comparison",
        "/api/editor/sites/{id}/sections/{name}/preview",
        "/api/editor/sites/{site_id}/parts/{id}/uses",
        "/api/editor/items/{id}/preview",
        "/api/editor/sites/{site_id}/items/{target}/versions/{version_id}",
        "/api/editor/sites/{site}/changes/{change}/of/{subject}",
        "/api/editor/sites/{site}/changes/{change}/of/{subject}/checks",
        "/api/auth/keys/change",
        // This one is about an entry, which shows on no page yet.
        "/api/editor/reviews/{id}/look/{target}",
        // Never ends. Its own tests ask it.
        "/api/editor/stream",
        // Nobody has added another installation.
        "/api/editor/installations/{id}/state",
    ];
    let world = World::new().await;
    world.with_locations().await;
    let bea = world.at_branch("bea", FOR_A_PART).await;
    let mut asked = BTreeMap::new();
    for (method, route) in routes(&world.owner).await {
        if method != Method::GET || NO_SESSION.contains(&route.as_str()) {
            continue;
        }
        let queries: &[&str] = match route.as_str() {
            "/api/editor/sites/{site_id}/find" => &["?q=harbour", "?q=meadow", "?q=page"],
            "/api/editor/sites/{site_id}/items" => &[
                "?collection=head-news",
                "?collection=head-news&q=harbour",
                "?ids=THEIRS,MINE",
            ],
            "/api/editor/collections/{id}/rows" => &["", "?q=harbour", "?state=trashed"],
            "/api/editor/collections/{id}/place" => &["?item=THEIRS", "?item=MINE"],
            "/api/editor/dashboard/calendar" => {
                &["?site=01HSTVD10AAAAAAAAAAAAAAAAA&start=4070000000000&end=4072000000000"]
            }
            "/api/editor/dashboard/activity" => &["", "?page=THEIRS"],
            "/api/editor/sites/{site_id}/parts" => &["", "?used=true"],
            "/api/editor/sites/{site}/addresses" => &["?at=branch,head"],
            "/api/editor/open" => &["?path=/branch", "?path=/head"],
            "/api/editor/pages/{id}/presence" | "/api/editor/items/{id}/presence" => {
                &["?client=tab-of-bea"]
            }
            "/api/editor/pages/{target}/suggestions" | "/api/editor/items/{target}/suggestions" => {
                &["?part=title"]
            }
            "/api/editor/sites/{site}/reviews/reviewers" => &["?kind=item.end&drafts=THEIRS"],
            _ => &[""],
        };
        for query in queries {
            let query = &query
                .replace("THEIRS", &world.other.item)
                .replace("MINE", &world.mine.item);
            for (half, within) in [(&world.mine, true), (&world.other, false)] {
                let path = format!("{}{query}", half.fill(&route));
                let reply = bea.get(&path).await;
                // What somebody looked for comes back with the answer.
                let text = reply.text.replace("\"q\":\"harbour\"", "");
                let leads = reply.headers.get("location");
                let text = text + leads.map_or("", |to| to.to_str().unwrap());
                let place = text.find(SECRET);
                assert!(
                    place.is_none(),
                    "{route} {within}: {}",
                    &text[place.unwrap().saturating_sub(300)..]
                );
                for id in [&world.other.page, &world.other.item, &world.other.request] {
                    let named = text.contains(id.as_str()) && !path.contains(id.as_str());
                    assert!(!named, "{route} {within} names {id}: {text}");
                }
                if within {
                    asked.insert(format!("{route}{query}"), reply.status.as_u16());
                }
            }
        }
    }
    // Another way to write the same id is the same id.
    for (kind, id) in [("pages", &world.other.page), ("items", &world.other.item)] {
        let (first, rest) = id.split_at(1);
        let path = format!("/{kind}/%{:02x}{rest}", first.as_bytes()[0]);
        bea.get(&path).await.expect(403);
        world.owner.get(&path).await.expect(200);
    }
    // An address that refuses proves nothing, so the ones that do are known.
    let silent: Vec<_> = asked
        .iter()
        .filter(|(route, status)| {
            let place = door(&Method::GET, route.split('?').next().unwrap());
            let shut = matches!(place, Some((who, place)) if place == Where::Whole
                || !super::lets_in(who, &somebody(FOR_A_PART)));
            !matches!(**status, 200 | 303) && !shut && !NOT_HERE.contains(&route.as_str())
        })
        .collect();
    assert!(silent.is_empty(), "{silent:#?}");
}

/// Somebody with a role that holds this for no place at all.
fn somebody(holds: &[&str]) -> gesso_db::sessions::SessionUser {
    let own = gesso_db::own_roles::OwnRole {
        id: "r".into(),
        name: "r".into(),
        holds: serde_json::from_value(json!(holds)).unwrap(),
        reach: gesso_core::reach::Reach::Only(Vec::new().into()),
    };
    let user = crate::suggest::tests::as_user("u", "u", gesso_core::roles::Role::Custom, false);
    gesso_db::sessions::SessionUser {
        own: Some(own),
        ..user.0
    }
}

/// The rest of the site, with everything that somebody could change in it.
async fn outside(world: &World) -> String {
    let theirs = &world.other;
    let sql = "SELECT json_array(
        (SELECT json_group_array(json_array(p.id, p.slug, p.title, p.tree_json, p.updated_at,
             p.published_at, p.deleted_at)) FROM pages p WHERE p.slug LIKE 'head%'),
        (SELECT json_group_array(json_array(i.id, i.slug, i.data_json, i.status, i.updated_at,
             i.deleted_at)) FROM items i WHERE i.collection_id = ?1),
        (SELECT json_group_array(json_array(m.id, m.alt, m.original_name)) FROM media m
             WHERE m.id = ?2),
        (SELECT count(*) FROM preview_links WHERE id = ?3),
        (SELECT count(*) FROM schedules), (SELECT count(*) FROM collections),
        (SELECT json_group_array(json_array(id, status)) FROM review_requests),
        (SELECT settings_json FROM sites))";
    sqlx::query_scalar(sql)
        .bind(&theirs.collection)
        .bind(&theirs.media)
        .bind(&theirs.link)
        .fetch_one(&world.app.pool)
        .await
        .unwrap()
}

/// What to send to the writes that decide themselves, with the half of the
/// site that it is about. `None`: the address takes nothing.
fn bodies(method: &Method, route: &str, half: &Half, at: &str) -> Vec<Value> {
    let (page, item) = (&half.page, &half.item);
    let review = |kind: &str, id: &str, change: Value| json!({ "kind": kind, "targetId": id, "change": change, "message": "Please" });
    match route {
        "/api/editor/collections/{id}/items/bulk" => vec![
            json!({ "action": "set", "ids": [item], "set": { "title": "Changed" } }),
            json!({ "action": "trash", "ids": [item] }),
            json!({ "action": "restore", "ids": [item] }),
            json!({ "action": "publish", "ids": [item] }),
            json!({ "action": "unpublish", "ids": [item] }),
        ],
        "/api/editor/collections/{id}/items/drafts" => vec![json!({ "ids": [item] })],
        "/api/editor/sites/{site_id}/pages/bulk" => ["trash", "publish", "unpublish"]
            .map(|action| json!({ "action": action, "ids": [page] }))
            .to_vec(),
        "/api/editor/sites/{site_id}/pages/drafts" => vec![json!({ "ids": [page] })],
        "/api/editor/collections/{id}/own" => vec![json!({ "item": item })],
        "/api/editor/media/{id}" => vec![json!({ "alt": "Changed" })],
        "/api/editor/pages" => vec![json!({ "title": "New", "slug": format!("{at}/new") })],
        "/api/editor/sites/{site_id}/ai/ask" => vec![
            json!({ "do": "summary", "page": page }),
            json!({ "do": "summary", "item": item }),
            json!({ "do": "edit", "page": page, "prompt": "Shorter" }),
            json!({ "do": "entry", "collection": half.collection, "prompt": "News" }),
        ],
        "/api/editor/sites/{site}/reviews" => vec![
            review("page.unpublish", page, Value::Null),
            review("page.trash", page, Value::Null),
            review("item.delete", item, Value::Null),
            review(
                "item.update",
                item,
                json!({ "data": { "title": "Changed" } }),
            ),
            review(
                "item.create",
                &half.collection,
                json!({ "data": { "title": "New" } }),
            ),
        ],
        "/api/editor/pages/{id}/languages/{lang}" | "/api/editor/items/{id}/languages/{lang}" => {
            vec![match *method {
                Method::POST => json!({ "texts": {} }),
                _ => json!({ "revision": 1, "layout": true }),
            }]
        }
        "/api/editor/sites/{site}/calendar" => vec![
            json!({ "what": "start", "id": page, "from": 4_070_908_800_000_i64, "to": "2098-01-01T00:00:00Z" }),
            json!({ "what": "end", "id": page, "from": 4_070_908_800_000_i64, "to": "2098-01-01T00:00:00Z" }),
        ],
        "/api/editor/sites/{site_id}/locations/one/{id}/entries" => {
            vec![json!({ "collection": half.collection, "title": "New" })]
        }
        "/api/editor/sites/{site_id}/locations/services" => {
            vec![json!({ "locations": [item], "entries": [item], "offered": true })]
        }
        "/api/editor/media/{id}/replace" => vec![json!({ "replacementId": half.spare })],
        "/api/editor/preview-links/{link}" => vec![Value::Null],
        _ => panic!("what does {route} take? Say it in auth/doors/tests.rs"),
    }
}

/// Writes that the door lets through decide themselves, each of them.
#[tokio::test]
async fn no_write_reaches_what_is_outside() {
    let world = World::new().await;
    world.with_locations().await;
    let bea = world.at_branch("bea", FOR_A_PART).await;
    let before = outside(&world).await;
    let mut count = 0;
    for (method, route) in routes(&world.owner).await {
        let line = door(&method, &route);

        if method.is_safe() || !matches!(line, Some((_, Where::Asks))) {
            continue;
        }
        for body in bodies(&method, &route, &world.other, "head") {
            let path = world.other.fill(&route);
            let reply = bea.call(method.clone(), &path, body.clone()).await;
            let about = format!("{method} {route} {body}: {} {}", reply.status, reply.text);
            assert!(!reply.text.contains(SECRET), "{about}");
            // Several at once are answered one by one.
            let refused = reply.status == StatusCode::FORBIDDEN
                || (["/items/", "/pages/bulk", "/pages/drafts"]
                    .iter()
                    .any(|at| route.contains(at))
                    && reply.status == StatusCode::OK);
            assert!(refused, "{about}");
            assert_eq!(outside(&world).await, before, "{about}");
            count += 1;
        }
        // The same is no question of where it is about something of theirs.
        for body in bodies(&method, &route, &world.mine, "branch") {
            let path = world.mine.fill(&route);
            let reply = bea.call(method.clone(), &path, body.clone()).await;
            let own_file = route.contains("/media/");
            let about = format!("{method} {route} {body}: {} {}", reply.status, reply.text);
            assert_eq!(reply.status == StatusCode::FORBIDDEN, own_file, "{about}");
        }
    }
    assert!(count > 15, "{count}");
}

/// What a write to something of theirs says about the rest of the site.
#[tokio::test]
async fn what_is_theirs_does_not_lead_outside() {
    let world = World::new().await;
    let bea = world.at_branch("bea", FOR_A_PART).await;
    let before = outside(&world).await;
    let page = format!("/pages/{}", world.mine.page);
    // Not to another address, and not with the drafts of others.
    let moved = json!({ "slug": "head/stolen" });
    bea.patch(&page, moved).await.expect(403);
    bea.patch(&page, json!({ "slug": "somewhere" }))
        .await
        .expect(403);
    let seen = bea.seen(&page).await;
    for with in [
        json!([{ "kind": "item", "id": world.other.item }]),
        json!([{ "kind": "page", "id": world.other.page }]),
        json!([{ "kind": "menu", "id": "menu" }]),
    ] {
        let body = json!({ "seen": seen, "with": with });
        let reply = bea.post(&format!("{page}/publish"), body).await;
        assert!(!reply.status.is_success(), "{with}: {}", reply.text);
        assert!(!reply.text.contains(SECRET), "{}", reply.text);
        // Nor later, nor beside entries of theirs.
        let revision = bea.get(&format!("{page}/approval")).await.json();
        let body = json!({ "revision": revision["revision"], "seen": seen, "with": with,
                           "publish_at": "2098-01-01T00:00:00Z" });
        let reply = bea.post(&format!("{page}/schedule"), body).await;
        assert!(!reply.status.is_success(), "{with}: {}", reply.text);
        assert!(!reply.text.contains(SECRET), "{}", reply.text);
        let body = json!({ "action": "publish", "ids": [world.mine.item], "with": with });
        let path = format!("/collections/{}/items/bulk", world.mine.collection);
        let reply = bea.post(&path, body).await;
        assert!(!reply.text.contains(SECRET), "{}", reply.text);
        assert_eq!(outside(&world).await, before, "{with}: {}", reply.text);
        for ids in [&world.mine.page, &world.other.page] {
            let body = json!({ "action": "publish", "ids": [ids], "with": with });
            let path = "/sites/s/pages/bulk".to_owned();
            let reply = bea.post(&path, body).await;
            assert!(!reply.text.contains(SECRET), "{}", reply.text);
            assert_eq!(outside(&world).await, before, "{with}: {}", reply.text);
        }
    }
    // What was planned for the same moment by somebody else stays planned.
    let off = bea.delete(&format!("{page}/schedule?with=true")).await;
    off.expect(204);
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM schedules WHERE status = 'pending'")
        .fetch_one(&world.app.pool)
        .await
        .unwrap();
    assert_eq!(left, 1);
    let before = outside(&world).await;
    // A page of theirs that is made without an address is below their folder.
    let made = json!({ "title": "Opening times" });
    let made = bea.post("/pages", made).await.expect(201).json();
    assert_eq!(made["slug"], "branch/opening-times", "{made}");
    // A file that nothing outside uses is theirs when they uploaded it.
    let file = bea.upload(77).await;
    let file = format!("/media/{}", file["id"].as_str().unwrap());
    bea.patch(&file, json!({ "alt": "A door" }))
        .await
        .expect(200);
    assert_eq!(outside(&world).await, before);
}

/// The limits of a person end at once when an owner changes them, and somebody
/// who manages the team gives nothing that they do not have.
#[tokio::test]
async fn nobody_gives_more_than_they_have() {
    let world = World::new().await;
    let holds = json!(["edit", "comment", "publish", "manageTeam"]);
    let tom = world.app.with_role("tom", holds, None).await;
    let vera = world.app.person("vera", "viewer").await;
    let of_vera = format!("/api/auth/users/{}", vera.id);
    for role in ["owner", "editor"] {
        let more = json!({ "role": role });
        tom.patch(&of_vera, more.clone()).await.expect(403);
        tom.post("/api/auth/invites", more).await.expect(403);
    }
    tom.post("/api/auth/invites", json!({ "role": "contributor" }))
        .await
        .expect(200);
    // Nobody touches somebody who may do more than they.
    let of_owner = format!("/api/auth/users/{}", world.owner.id);
    tom.patch(&of_owner, json!({ "role": "viewer" }))
        .await
        .expect(403);
    tom.delete(&of_owner).await.expect(403);
    tom.post(&format!("{of_owner}/reset"), json!({}))
        .await
        .expect(403);
    tom.post(&format!("{of_owner}/logout"), json!({}))
        .await
        .expect(403);
    let role = json!({ "name": "Mine", "holds": ["purge"], "reach": "everywhere" });
    tom.post("/api/auth/roles", role).await.expect(403);
    // An owner always remains.
    let me = world
        .owner
        .patch(&of_owner, json!({ "role": "viewer" }))
        .await;
    assert!(!me.status.is_success(), "{}", me.text);

    // A role that is given to somebody changes for them with the next request.
    let bea = world.at_branch("bea", FOR_A_PART).await;
    let theirs = format!("/pages/{}", world.other.page);
    bea.get(&theirs).await.expect(403);
    let of_bea = format!("/api/auth/users/{}", bea.id);
    let me = bea.get("/api/auth/me").await.json();
    let more = json!([{ "kind": "page", "id": world.other.page }]);
    let more = json!({ "role": "custom", "roleId": me["roleId"], "places": more });
    world.owner.patch(&of_bea, more).await.expect(200);
    bea.get(&theirs).await.expect(200);
    bea.get(&format!("/pages/{}", world.mine.page))
        .await
        .expect(403);
}
