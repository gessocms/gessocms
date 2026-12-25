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
    "/api/auth/invites/look",
    "/api/auth/invites/redeem",
    "/api/auth/keys/begin",
    "/api/auth/keys/signin",
    "/api/auth/login",
    "/api/auth/password/recover",
    "/api/auth/password/signin",
    "/api/auth/reset",
    "/api/auth/reset/look",
    "/api/auth/setup",
    "/api/auth/sso/begin",
    "/api/auth/sso/callback",
    "/api/auth/status",
];

/// What nobody outside may ever read.
const SECRET: &str = "harbour";

/// One half of the site: `branch`, or everything else.
#[derive(Debug, Clone)]
struct Half {
    page: String,
    /// On its way out, with a link for the page itself.
    trashed: String,
    collection: String,
    item: String,
    change: String,
    request: String,
    thread: String,
    version: String,
    media: String,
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
    async fn new(owner: &Person, at: &str, word: &str, shade: u8) -> Self {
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
        let idea = json!({ "keep": false, "patch": [section], "note": format!("{word} idea") });
        let change = post(format!("/sites/s/pages/{page}/changes"), idea).await;
        let version = json!({ "name": format!("{word} version") });
        let version = post(format!("/sites/s/pages/{page}/versions"), version).await;
        let say = json!({ "body": format!("{word} thought") });
        let thread = post(format!("/pages/{page}/comments"), say).await;
        let ask = json!({ "kind": "item.update", "targetId": item, "message": format!("{word} request"),
                          "change": { "data": { "title": format!("{word} next") } } });
        let request = post("/sites/s/reviews".into(), ask).await;
        let media = owner.upload(shade).await["id"].as_str().unwrap().to_owned();
        let link = json!({ "days": 7, "comments": false, "note": format!("{word} link"), "password": null });
        let link = post(format!("/pages/{page}/preview-links"), link).await;
        Self {
            page,
            trashed,
            collection,
            item,
            change,
            request,
            thread,
            version,
            media,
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
                ("items", _) => self.item.clone(),
                ("collections", _) => self.collection.clone(),
                ("changes", _) => self.change.clone(),
                ("of", _) => self.page.clone(),
                ("reviews", _) => self.request.clone(),
                ("comments", _) => self.thread.clone(),
                ("versions", _) => self.version.clone(),
                ("media", _) => self.media.clone(),
                ("preview-links", _) => self.link.clone(),
                ("templates", _) => "portfolio".to_owned(),
                _ => "x".to_owned(),
            }
        });
        parts.collect::<Vec<_>>().join("/")
    }

    fn places(&self, at: &str) -> Value {
        json!([{ "kind": "folder", "at": at }, { "kind": "collection", "id": self.collection }])
    }
}

/// The first element of a page.
async fn root(owner: &Person, page: &str) -> String {
    let page = owner
        .get(&format!("/pages/{page}"))
        .await
        .expect(200)
        .json();
    page["tree"]["id"].as_str().unwrap().to_owned()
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
        let mine = Half::new(&owner, "branch", "meadow", 10).await;
        let other = Half::new(&owner, "head", SECRET, 200).await;
        Self {
            app,
            owner,
            mine,
            other,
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
    ];
    let world = World::new().await;
    let bea = world.at_branch("bea", FOR_A_PART).await;
    let mut asked = BTreeMap::new();
    for (method, route) in routes(&world.owner).await {
        if method != Method::GET || NO_SESSION.contains(&route.as_str()) {
            continue;
        }
        let queries: &[&str] = match route.as_str() {
            "/api/editor/sites/{site_id}/find" => &["?q=harbour", "?q=meadow", "?q=page"],
            "/api/editor/sites/{site_id}/items" => &["", "?trash=true"],
            _ => &[""],
        };
        for query in queries {
            for (half, within) in [(&world.mine, true), (&world.other, false)] {
                let path = format!("{}{query}", half.fill(&route));
                let reply = bea.get(&path).await;
                // What somebody looked for comes back with the answer.
                let text = reply.text.replace("\"q\":\"harbour\"", "");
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
    // An address that refuses proves nothing, so the ones that do are known.
    let silent: Vec<_> = asked
        .iter()
        .filter(|(route, status)| {
            let place = door(&Method::GET, route.split('?').next().unwrap());
            let shut = matches!(place, Some((who, place)) if place == Where::Whole
                || !super::lets_in(who, &somebody(FOR_A_PART)));
            **status != 200 && !shut && !NOT_HERE.contains(&route.as_str())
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
