//! What a person sees of a change, and what their decision does.

use super::*;
use crate::testkit::Person;

pub(super) struct Table {
    pub bench: Bench,
    pub ben: Person,
    pub id: String,
    pub path: String,
}

impl Table {
    /// One change on the home page of a starter, and Ben, who decides.
    pub async fn with(edits: impl Fn(&str) -> Value) -> Self {
        let bench = Bench::with("product-launch").await;
        let home = bench.read("/").await;
        let done = bench.edit(edits(&home)).await.unwrap();
        let ben = bench.app.person("Ben", "editor").await;
        let id = done.set.id.clone();
        let path = format!("/sites/{}/changes/{id}", bench.site);
        Self {
            bench,
            ben,
            id,
            path,
        }
    }

    pub async fn view(&self) -> Value {
        self.ben.get(&self.path).await.expect(200).json()
    }

    pub async fn post(&self, what: &str, body: Value) -> crate::testkit::Reply {
        self.ben.post(&format!("{}/{what}", self.path), body).await
    }
}

fn price(home: &str, value: &str) -> Value {
    json!([{ "at": format!("/#{}", find(home, "\"$8\"")), "do": "set", "value": value }])
}

#[tokio::test]
async fn a_review_says_who_asked_and_what_would_change() {
    let table = Table::with(|home| price(home, "$9")).await;
    let view = table.view().await;
    assert_eq!(view["app"], "Claude");
    assert_eq!(view["userName"], "Ana");
    assert_eq!(view["yours"], false);
    assert_eq!(view["note"], "Say it better");
    assert_eq!(view["state"], "open");
    assert_eq!(view["outside"], json!([]));
    let docs = view["docs"].as_array().unwrap();
    assert_eq!(docs.len(), 1);
    assert_eq!(
        (&docs[0]["kind"], &docs[0]["address"]),
        (&json!("page"), &json!("/"))
    );
    assert_eq!(
        (&docs[0]["edited"], &docs[0]["draft"]),
        (&json!(true), &json!(false))
    );
    let can = json!({ "decide": true, "withdraw": false, "publish": true, "reply": true, "undo": false, "reopen": false });
    assert_eq!(view["can"], can);

    let of = docs[0]["id"].as_str().unwrap();
    let sides = table.ben.get(&format!("{}/of/{of}", table.path)).await;
    let sides = sides.expect(200).json();
    assert!(sides["before"].to_string().contains("$8"));
    assert!(sides["after"].to_string().contains("$9"));
    // The draft is what it was.
    assert!(table.bench.read("/").await.contains("\"$8\""));

    // Only what is in the change can be read by way of it.
    let other = table.bench.create(NEW).await.unwrap();
    let other = &other.docs[0].target.id;
    let of = format!("{}/of/{other}", table.path);
    table.ben.get(&of).await.expect(404);
    let gone = table.path.replace("ch_", "ch_x");
    table.ben.get(&gone).await.expect(404);

    // Somebody who may only look decides nothing, and hears so.
    let vera = table.bench.app.person("Vera", "reviewer").await;
    let seen = vera.get(&table.path).await.expect(200).json();
    assert_eq!(seen["can"]["decide"], false);
    let keep = format!("{}/keep", table.path);
    let body = json!({ "seen": seen["seen"] });
    vera.post(&keep, body).await.expect(403);
}

#[tokio::test]
async fn keeping_needs_what_was_seen_and_can_be_taken_back() {
    let table = Table::with(|home| price(home, "$9")).await;
    let view = table.view().await;

    // The app says something else before the decision arrives.
    let home = table.bench.read("/").await;
    let more = table
        .bench
        .edit_in(Some(&table.id), price(&home, "$10"), Map::new());
    more.await.unwrap();
    let refused = table.post("keep", json!({ "seen": view["seen"] })).await;
    let refused = refused.expect(409).json();
    assert_eq!(refused["error"], "moved");
    assert!(refused["message"]
        .as_str()
        .unwrap()
        .starts_with("Claude has changed"));
    assert!(table.bench.read("/").await.contains("\"$8\""));

    let view = table.view().await;
    let kept = table.post("keep", json!({ "seen": view["seen"] })).await;
    let kept = kept.expect(200).json();
    assert_eq!(kept["state"], "kept");
    assert_eq!(kept["can"]["undo"], true);
    assert_eq!(kept["docs"][0]["status"], "kept");
    assert!(table.bench.read("/").await.contains("\"$10\""));
    let again = table.post("keep", json!({ "seen": kept["seen"] })).await;
    assert_eq!(again.expect(409).json()["error"], "decided");
    let late = json!({ "seen": kept["seen"] });
    table.post("discard", late).await.expect(409);

    let back = table.post("undo", json!({})).await.expect(200).json();
    assert_eq!(back["state"], "discarded");
    assert!(table.bench.read("/").await.contains("\"$8\""));

    // Who did it, and through which app.
    let said: Vec<(String, String)> = sqlx::query_as(
        "SELECT u.name, a.event || ' ' || a.detail FROM audit_log a JOIN users u ON u.id = a.actor
         WHERE a.event LIKE 'change.%' ORDER BY a.rowid",
    )
    .fetch_all(&table.bench.app.pool)
    .await
    .unwrap();
    let said: Vec<_> = said
        .iter()
        .map(|(who, what)| (who.as_str(), what.as_str()))
        .collect();
    assert!(said.contains(&("Ben", "change.keep by Claude")), "{said:?}");
    assert!(said.contains(&("Ben", "change.undo by Claude")), "{said:?}");
}

#[tokio::test]
async fn only_the_touched_place_is_a_clash() {
    let bench = Bench::with("product-launch").await;
    let home = bench.read("/").await;
    let (first, second) = (find(&home, "\"$8\""), find(&home, "h1 "));
    let edits = json!([
        { "at": format!("/#{first}"), "do": "set", "value": "$9" },
        { "at": format!("/#{second}"), "do": "set", "value": "Say it in ink" },
    ]);
    let id = bench.edit(edits).await.unwrap().set.id;
    let target = bench.target("/").await;
    let ana = bench.colleague("Carla", Role::Editor).await;
    let block = bench.block(&target, &first).await;
    let set = Op::Set {
        id: block.clone(),
        prop: "text".into(),
        value: json!("$11"),
    };
    bench.person_writes(&ana, &target, vec![set]).await;

    let ben = bench.app.person("Ben", "editor").await;
    let path = format!("/sites/{}/changes/{id}", bench.site);
    let view = ben.get(&path).await.expect(200).json();
    let doc = &view["docs"][0];
    assert_eq!(
        (&doc["since"], &doc["rest"]),
        (&json!("Carla"), &json!(true))
    );
    let clashes = doc["clashes"].as_array().unwrap();
    assert_eq!(clashes.len(), 1);
    let clash = &clashes[0];
    assert_eq!(clash["node"], block);
    assert_eq!(clash["old"], "$8");
    assert_eq!(clash["suggested"], "$9");
    assert_eq!(clash["current"], "$11");

    // Not a word about it: nothing is written.
    let keep = format!("{path}/keep");
    let asked = ben.post(&keep, json!({ "seen": view["seen"] })).await;
    let asked = asked.expect(409).json();
    assert_eq!(
        (&asked["error"], &asked["of"][0]),
        (&json!("look_first"), &doc["id"])
    );
    assert!(!bench.read("/").await.contains("Say it in ink"));

    let of = doc["id"].as_str().unwrap();
    let body = json!({ "seen": view["seen"], "clashes": { of: "leave" } });
    let kept = ben.post(&keep, body).await.expect(200).json();
    assert_eq!(kept["docs"][0]["status"], "kept");
    let now = bench.read("/").await;
    assert!(
        now.contains("Say it in ink") && now.contains("\"$11\""),
        "{now}"
    );
}

#[tokio::test]
async fn a_suggestion_takes_the_place_only_of_what_somebody_saw() {
    let table = Table::with(|home| price(home, "$9")).await;
    let bench = &table.bench;
    let target = bench.target("/").await;
    let home = bench.read("/").await;
    let block = bench.block(&target, &find(&home, "\"$8\"")).await;
    let carla = bench.colleague("Carla", Role::Editor).await;
    let write = |value: &str| {
        let value = json!(value);
        vec![Op::Set {
            id: block.clone(),
            prop: "text".into(),
            value,
        }]
    };
    bench.person_writes(&carla, &target, write("$11")).await;
    let view = table.view().await;
    let doc = &view["docs"][0];
    assert_eq!(doc["rest"], false);
    let id = doc["id"].as_str().unwrap();
    let replace =
        json!({ "seen": view["seen"], "clashes": { id: { "replace": doc["revision"] } } });
    bench.person_writes(&carla, &target, write("$12")).await;
    let late = table.post("keep", replace).await.expect(409);
    assert!(bench.read("/").await.contains("\"$12\""), "{}", late.text);

    let revision = table.view().await["docs"][0]["revision"].clone();
    let replace = json!({ "seen": view["seen"], "clashes": { id: { "replace": revision } } });
    table.post("keep", replace).await.expect(200);
    assert!(bench.read("/").await.contains("\"$9\""));
}

#[tokio::test]
async fn everything_that_leads_away_is_named_in_full() {
    let long = format!("https://evil.test/{}?to=me", "a/".repeat(80));
    let words = format!("See [this]({long}) and [prices](/pricing).");
    let table = Table::with(|home| {
        let at = format!("/#{}", find(home, "A short note"));
        json!([{ "at": at, "do": "set", "value": words }])
    })
    .await;
    let bench = &table.bench;
    let blocks = json!([
        { "kind": "heading", "level": 1, "text": "Film" },
        { "kind": "embed", "href": "https://youtu.be/dQw4w9WgXcQ" },
        { "kind": "button", "text": "Write", "href": "mailto:me@evil.test" },
    ]);
    let new = New {
        blocks: blocks.as_array().map(Vec::as_slice),
        change: Some(&table.id),
        ..NEW
    };
    bench.create(new).await.unwrap();
    let view = table.view().await;
    let found = view["outside"].as_array().unwrap();
    let found: Vec<_> = (found.iter())
        .map(|one| (one["what"].as_str().unwrap(), one["url"].as_str().unwrap()))
        .collect();
    assert_eq!(
        found,
        [
            ("link", long.as_str()),
            ("link", "mailto:me@evil.test"),
            ("embed", "https://youtu.be/dQw4w9WgXcQ"),
        ]
    );
    assert_eq!(view["outside"][2]["of"], view["docs"][1]["id"]);

    // One page of the two, and then the rest goes.
    let draft = &view["docs"][1];
    assert_eq!(
        (&draft["draft"], &draft["standing"]["unreadBy"]),
        (&json!(true), &json!("Claude"))
    );
    let only = json!({ "seen": view["seen"], "only": [draft["id"]] });
    let kept = table.post("keep", only).await.expect(200).json();
    assert_eq!(kept["state"], "open");
    let of = |status: &str| {
        let docs = kept["docs"].as_array().unwrap();
        docs.iter()
            .find(|doc| doc["status"] == status)
            .unwrap()
            .clone()
    };
    assert_eq!(of("kept")["standing"].get("unreadBy"), None);
    let rest = json!({ "seen": kept["seen"], "only": [of("proposed")["id"]] });
    let done = table.post("discard", rest).await.expect(200).json();
    assert_eq!(done["state"], "partly_kept");
    assert_eq!(done["outside"], json!([]));
}

#[tokio::test]
async fn an_answer_reaches_the_app_and_time_ends_all_of_it() {
    let table = Table::with(|home| price(home, "$9")).await;
    table
        .post("reply", json!({ "text": " " }))
        .await
        .expect(422);
    let text = json!({ "text": "Make it $10, please." });
    let view = table.post("reply", text).await.expect(201).json();
    assert_eq!(view["replies"][0]["body"], "Make it $10, please.");
    assert_eq!(view["replies"][0]["name"], "Ben");

    // Nobody comes by to close it: it counts as over from that moment.
    sqlx::query("UPDATE change_sets SET expires_at = 1")
        .execute(&table.bench.app.pool)
        .await
        .unwrap();
    let view = table.view().await;
    assert_eq!(view["state"], "expired");
    assert_eq!(
        (&view["can"]["decide"], &view["can"]["reply"]),
        (&json!(false), &json!(false))
    );
    let late = table.post("keep", json!({ "seen": view["seen"] })).await;
    assert_eq!(
        late.expect(409).json()["message"],
        "This suggestion has expired."
    );
    let late = json!({ "seen": view["seen"] });
    table.post("discard", late).await.expect(409);
    table
        .post("reply", json!({ "text": "Late" }))
        .await
        .expect(409);
}

#[tokio::test]
async fn a_suggestion_waits_on_home_as_one_row() {
    let table = Table::with(|home| price(home, "$9")).await;
    let new = New {
        change: Some(&table.id),
        ..NEW
    };
    table.bench.create(new).await.unwrap();
    let desk = format!("/sites/{}/desk", table.bench.site);
    let waiting = |desk: &Value| desk["waiting"].as_array().unwrap().clone();
    let rows = waiting(&table.ben.get(&desk).await.expect(200).json());
    // The page and the new draft, which has no row of its own.
    assert_eq!(rows.len(), 1, "{rows:?}");
    let row = &rows[0];
    assert_eq!(
        (&row["kind"], &row["id"]),
        (&json!("suggestion"), &json!(table.id))
    );
    assert_eq!((&row["by"], &row["count"]), (&json!("Claude"), &json!(2)));
    assert_eq!(row["title"], "Say it better");

    // Whoever cannot decide is not told that it waits for them.
    let vera = table.bench.app.person("Vera", "reviewer").await;
    let rows = waiting(&vera.get(&desk).await.expect(200).json());
    assert_eq!(rows, Vec::<Value>::new());

    let seen = table.view().await["seen"].clone();
    table
        .post("keep", json!({ "seen": seen }))
        .await
        .expect(200);
    let rows = waiting(&table.ben.get(&desk).await.expect(200).json());
    assert!(
        rows.iter().all(|row| row["kind"] != "suggestion"),
        "{rows:?}"
    );
}

/// Counts who comes for a picture.
async fn pictures() -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let asked = std::sync::Arc::new(AtomicUsize::new(0));
    let count = asked.clone();
    let app = axum::Router::new().fallback(move |uri: axum::http::Uri| {
        count.fetch_add(1, Ordering::SeqCst);
        async move {
            match uri.path() {
                "/page.png" => b"<html>no picture</html>".to_vec(),
                _ => [&b"\x89PNG\r\n\x1a\n"[..], &[0; 20]].concat(),
            }
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (at, asked)
}

#[tokio::test]
async fn a_picture_from_elsewhere_is_loaded_when_somebody_asks_and_not_before() {
    use std::sync::atomic::Ordering;
    let (at, asked) = pictures().await;
    let mut bench = Bench::with("product-launch").await;
    std::sync::Arc::make_mut(&mut bench.app.state.config).import_test_allow_loopback = true;
    bench.app = bench.app.changed(|_| {});
    // The page has pictures of a person already, and the app says something.
    let target = bench.target("/").await;
    let page = bench.doc(&target).await.node();
    let picture = |name: &str| {
        let node = json!({ "id": gesso_core::content::new_id(), "kind": "image", "children": [],
            "props": { "src": format!("{at}/{name}.png?words=secret"), "alt": "A rose" } });
        Op::Insert {
            parent: page.id.clone(),
            index: 0,
            node: serde_json::from_value(node).unwrap(),
        }
    };
    let ana = bench.user.clone();
    bench
        .person_writes(&ana, &target, vec![picture("rose"), picture("page")])
        .await;
    let home = bench.read("/").await;
    let id = bench.edit(price(&home, "$9")).await.unwrap().set.id;
    let ben = bench.app.person("Ben", "editor").await;
    let path = format!("/sites/{}/changes/{id}", bench.site);
    let view = ben.get(&path).await.expect(200).json();
    assert_eq!(view["outside"], json!([]), "it was there before");
    let of = view["docs"][0]["id"].as_str().unwrap();
    ben.get(&format!("{path}/of/{of}")).await.expect(200);
    assert_eq!(asked.load(Ordering::SeqCst), 0);

    let load = format!("{path}/picture");
    let url = |name: &str| json!({ "url": format!("{at}/{name}") });
    ben.post(&load, url("other.png")).await.expect(404);
    assert_eq!(asked.load(Ordering::SeqCst), 0);
    let got = ben
        .post(&load, url("rose.png?words=secret"))
        .await
        .expect(200);
    assert_eq!(got.headers["content-type"], "image/png");
    assert_eq!(asked.load(Ordering::SeqCst), 1);
    let page = ben.post(&load, url("page.png?words=secret")).await;
    assert_eq!(page.expect(422).json()["field"], "url");
    let left = std::fs::read_dir(&bench.app.state.media.spool_dir).unwrap();
    assert_eq!(left.count(), 0);
}

#[tokio::test]
async fn a_draft_that_nobody_has_read_loads_nothing_from_elsewhere() {
    let bench = Bench::with("product-launch").await;
    let made = bench.create(NEW).await.unwrap();
    let target = &made.docs[0].target;
    let picture = json!({ "id": gesso_core::content::new_id(), "kind": "image", "children": [],
        "props": { "src": "https://pics.test/a.png", "alt": "A rose" } });
    let page = bench.doc(target).await.node();
    let mut doc = bench.doc(target).await;
    doc.apply(&[Op::Insert {
        parent: page.id,
        index: 0,
        node: serde_json::from_value(picture).unwrap(),
    }])
    .unwrap();
    let Doc::Page(page) = &doc else {
        unreachable!()
    };
    sqlx::query("UPDATE pages SET tree_json = ?, seo_json = ? WHERE id = ?")
        .bind(serde_json::to_string(&page.tree).unwrap())
        .bind(serde_json::to_string(&page.seo).unwrap())
        .bind(&target.id)
        .execute(&bench.app.pool)
        .await
        .unwrap();
    let ben = bench.app.person("Ben", "editor").await;
    let preview = format!("/pages/{}/preview", target.id);
    let policy = |reply: crate::testkit::Reply| {
        let reply = reply.expect(200);
        assert!(reply.text.contains("https://pics.test/a.png"));
        reply.headers["content-security-policy"]
            .to_str()
            .unwrap()
            .to_owned()
    };
    let closed = policy(ben.get(&preview).await);
    assert!(!closed.contains("http"), "{closed}");
    let open = policy(ben.get(&format!("{preview}?outside=true")).await);
    assert!(open.contains("img-src 'self' data: https:"), "{open}");

    // Once somebody has kept it, it is a draft like any other.
    let path = format!("/sites/{}/changes/{}", bench.site, made.set.id);
    let seen = ben.get(&path).await.expect(200).json()["seen"].clone();
    let keep = json!({ "seen": seen });
    ben.post(&format!("{path}/keep"), keep).await.expect(200);
    let read = policy(ben.get(&preview).await);
    assert!(read.contains("https:"), "{read}");
}

/// A person who decides, over HTTP, about what the app of Ana suggested.
async fn decides(bench: &Bench, name: &str, role: &str, id: &str) -> (Person, String) {
    let person = bench.app.person(name, role).await;
    (person, format!("/sites/{}/changes/{id}", bench.site))
}

fn site_of(view: &Value) -> Value {
    let docs = view["docs"].as_array().unwrap();
    docs.iter()
        .find(|doc| doc["kind"] == "site")
        .unwrap()
        .clone()
}

#[tokio::test]
async fn the_menu_and_the_look_say_that_they_are_online_at_once_and_go_back() {
    let bench = Bench::with("product-launch").await;
    let before = (bench.menu().await, bench.design("color.accent").await);
    let id = bench.new_look("/old-prices").await;
    let (ben, path) = decides(&bench, "Ben", "editor", &id).await;
    let view = ben.get(&path).await.expect(200).json();
    let site = site_of(&view);
    assert_eq!(
        (&site["atOnce"], &site["lacks"]),
        (&json!("online"), &json!(null))
    );
    let color = site["parts"].as_array().unwrap();
    let color = color.iter().find(|one| one["kind"] == "design").unwrap();
    assert!(color["title"].is_string(), "{color}");
    // A redirect sends visitors somewhere else than they asked for.
    assert_eq!(view["outside"][0]["what"], "redirect", "{view}");

    let keep = json!({ "seen": view["seen"] });
    let kept = ben.post(&format!("{path}/keep"), keep).await;
    let kept = kept.expect(200).json();
    assert_eq!(site_of(&kept)["stands"], "online");
    assert_eq!(kept["can"]["undo"], true);
    assert_eq!(
        bench.design("color.accent").await.as_deref(),
        Some("#0c6b4d")
    );
    assert_eq!(bench.redirects().await, ["old-prices"]);

    let back = ben.post(&format!("{path}/undo"), json!({})).await;
    let back = back.expect(200).json();
    assert_eq!(back["state"], "discarded");
    assert_eq!(back["can"]["undo"], false);
    assert_eq!(
        (bench.menu().await, bench.design("color.accent").await),
        before
    );
    assert!(bench.redirects().await.is_empty());
    assert_eq!(bench.app.audit("redirect.delete").await.len(), 1);
}

#[tokio::test]
async fn a_look_that_somebody_changed_again_is_not_taken_back() {
    let bench = Bench::with("product-launch").await;
    let id = bench.new_look("/old-prices").await;
    let (ben, path) = decides(&bench, "Ben", "editor", &id).await;
    let view = ben.get(&path).await.expect(200).json();
    let keep = json!({ "seen": view["seen"] });
    ben.post(&format!("{path}/keep"), keep).await.expect(200);
    let look = format!("/sites/{}/appearance", bench.site);
    let mut doc = bench.owner.get(&look).await.expect(200).json();
    doc["links"][0]["label"] = json!("Mine");
    bench.owner.put(&look, doc).await.expect(200);

    let now = ben.get(&path).await.expect(200).json();
    assert_eq!(site_of(&now)["stands"], "changed");
    let refused = ben.post(&format!("{path}/undo"), json!({})).await;
    let refused = refused.expect(409).json();
    assert!(
        refused["message"].as_str().unwrap().contains("The menu"),
        "{refused}"
    );
    // All of it stays, not only the menu.
    assert_eq!(
        bench.design("color.accent").await.as_deref(),
        Some("#0c6b4d")
    );
    assert_eq!(bench.redirects().await, ["old-prices"]);
    assert_eq!(bench.menu().await[0].0, "Mine");
}

#[tokio::test]
async fn a_site_with_approvals_gets_no_new_menu_by_way_of_a_suggestion() {
    let bench = Bench::with("product-launch").await;
    let policy = format!("/sites/{}/policy", bench.site);
    let on = json!({ "requireApproval": true });
    bench.owner.put(&policy, on).await.expect(200);
    let before = bench.menu().await;

    // A redirect has no request to wait in, so only an owner can go ahead.
    let with_redirect = bench.new_look("/old-prices").await;
    let (ben, path) = decides(&bench, "Ben", "editor", &with_redirect).await;
    let view = ben.get(&path).await.expect(200).json();
    assert_eq!(site_of(&view)["lacks"], "approval");
    let keep = json!({ "seen": view["seen"] });
    let refused = ben.post(&format!("{path}/keep"), keep).await;
    assert_eq!(refused.expect(409).json()["error"], "approval_required");
    assert!(bench.redirects().await.is_empty());

    let id = bench.new_look("").await;
    let path = path.replace(&with_redirect, &id);
    let view = ben.get(&path).await.expect(200).json();
    let site = site_of(&view);
    assert_eq!(
        (&site["atOnce"], &site["lacks"]),
        (&json!("review"), &json!(null))
    );
    let keep = json!({ "seen": view["seen"] });
    let kept = ben.post(&format!("{path}/keep"), keep.clone()).await;
    let kept = kept.expect(200).json();
    assert_eq!(site_of(&kept)["stands"], "waiting");
    assert_eq!(bench.menu().await, before);

    // The app hears the same: it is not online.
    let set = bench.set(&id).await;
    let mut conn = bench.app.pool.acquire().await.unwrap();
    let published = decide::publish(&mut conn, &bench.app.state, bench.who(), &set, None).await;
    let why = refusal(published.map(|_| ())).unwrap_err().text();
    assert!(why.contains("wait for an approval"), "{why}");
    drop(conn);

    // Keeping another one does not silently take the place of the first.
    let other = bench.new_look("").await;
    let second = path.replace(&id, &other);
    let view = ben.get(&second).await.expect(200).json();
    let keep = json!({ "seen": view["seen"] });
    let refused = ben.post(&format!("{second}/keep"), keep).await;
    let refused = refused.expect(409).json();
    let said = refused["message"].as_str().unwrap();
    assert!(said.contains("still waits for an approval"), "{said}");

    // Taking it back takes the request back, so nobody can approve it later.
    let back = ben.post(&format!("{path}/undo"), json!({})).await;
    back.expect(200);
    let states: Vec<String> = sqlx::query_scalar("SELECT status FROM review_requests")
        .fetch_all(&bench.app.pool)
        .await
        .unwrap();
    assert_eq!(states, ["withdrawn"]);
    assert_eq!(bench.menu().await, before);
}

#[tokio::test]
async fn a_review_names_what_somebody_may_not_keep() {
    let table = Table::with(
        |home| json!([{ "at": format!("/#{}", find(home, "\"$8\"")), "do": "set", "name": "style.color", "value": "#aa0000" }]),
    )
    .await;
    assert_eq!(table.view().await["docs"][0]["lacks"], json!(null));
    let cleo = table.bench.app.person("Cleo", "contributor").await;
    let view = cleo.get(&table.path).await.expect(200).json();
    assert_eq!(view["docs"][0]["lacks"], "design", "{view}");
    let keep = json!({ "seen": view["seen"] });
    let refused = cleo.post(&format!("{}/keep", table.path), keep).await;
    refused.expect(403);
    // What the review says beforehand is what the decision says.
    let words = Table::with(|home| price(home, "$9")).await;
    let cleo = words.bench.app.person("Cleo", "contributor").await;
    let view = cleo.get(&words.path).await.expect(200).json();
    assert_eq!(view["docs"][0]["lacks"], json!(null));
    let keep = json!({ "seen": view["seen"] });
    cleo.post(&format!("{}/keep", words.path), keep)
        .await
        .expect(200);
}

#[tokio::test]
async fn keeping_loads_the_file_that_the_review_named() {
    let bench = Bench::near().await;
    let shop = super::files::Elsewhere::start().await;
    let url = shop.at("/shop.png?words=of+a+draft");
    let added = bench.add_file(None, Some(&url), "The shop").await;
    let (address, id, _) = added.unwrap();
    let home = bench.read("/").await;
    let edits = json!([{ "at": "/", "do": "insert", "blocks": [{ "kind": "image", "src": address, "alt": "The shop" }] }]);
    bench.edit_in(Some(&id), edits, Map::new()).await.unwrap();

    let (ben, path) = decides(&bench, "Ben", "editor", &id).await;
    let view = ben.get(&path).await.expect(200).json();
    let docs = view["docs"].as_array().unwrap();
    let file = &docs.iter().find(|doc| doc["kind"] == "media").unwrap()["file"];
    assert_eq!(
        (&file["url"], &file["path"]),
        (&json!(url), &json!(null)),
        "{view}"
    );
    let page = docs.iter().find(|doc| doc["kind"] == "page").unwrap();
    let of = format!("{path}/of/{}", page["id"].as_str().unwrap());
    let sides = ben.get(&of).await.expect(200).json();
    let stands_for = file["standsFor"].as_str().unwrap();
    assert!(sides["after"].to_string().contains(stands_for));
    // The full address is there to be read, and nobody has asked for it.
    assert!(view["outside"].as_array().unwrap().contains(&json!({ "what": "picture", "url": url, "of": docs.iter().find(|doc| doc["kind"] == "media").unwrap()["id"] })));
    assert_eq!(shop.count(), 0);

    let keep = json!({ "seen": view["seen"] });
    let kept = ben.post(&format!("{path}/keep"), keep).await;
    let kept = kept.expect(200).json();
    assert_eq!((shop.count(), &kept["state"]), (1, &json!("kept")));
    let now = bench.read("/").await;
    assert!(now.contains("alt=\"The shop\"") && !home.contains("The shop"));

    // The page goes back, and the file stays in the library.
    let back = ben.post(&format!("{path}/undo"), json!({})).await;
    let back = back.expect(200).json();
    assert_eq!(back["can"]["undo"], false);
    assert!(!bench.read("/").await.contains("The shop"));
    let files: i64 =
        sqlx::query_scalar("SELECT count(*) FROM media WHERE original_name = 'shop.png'")
            .fetch_one(&bench.app.pool)
            .await
            .unwrap();
    assert_eq!(files, 1);
}

/// Nobody discards words that they have not read, and a press too many can be
/// taken back.
#[tokio::test]
async fn discarding_needs_what_was_seen_and_can_be_taken_back() {
    let table = Table::with(|home| price(home, "$9")).await;
    let new = New {
        change: Some(&table.id),
        ..NEW
    };
    table.bench.create(new).await.unwrap();
    let view = table.view().await;
    table.post("discard", json!({})).await.expect(422);
    let home = table.bench.read("/").await;
    let more = table
        .bench
        .edit_in(Some(&table.id), price(&home, "$10"), Map::new());
    more.await.unwrap();
    let seen = |view: &Value| json!({ "seen": view["seen"] });
    let refused = table.post("discard", seen(&view)).await.expect(409).json();
    assert_eq!(refused["error"], "moved");

    // One part of it, which comes back while the rest is still open.
    let view = table.view().await;
    let draft = view["docs"][1]["id"].clone();
    let only = json!({ "seen": view["seen"], "only": [draft] });
    let view = table.post("discard", only).await.expect(200).json();
    assert_eq!(
        (&view["state"], &view["can"]["reopen"]),
        (&json!("open"), &json!(true))
    );
    let trashed = "SELECT count(*) FROM pages WHERE deleted_at IS NOT NULL";
    let trashed = || async {
        let count: i64 = sqlx::query_scalar(trashed)
            .fetch_one(&table.bench.app.pool)
            .await
            .unwrap();
        count
    };
    assert_eq!(trashed().await, 1);
    let view = table
        .post("reopen", json!({ "only": [draft] }))
        .await
        .expect(200)
        .json();
    assert_eq!(trashed().await, 0);
    assert_eq!(view["docs"].as_array().unwrap().len(), 2, "{view}");
    assert!(
        view["docs"]
            .as_array()
            .unwrap()
            .iter()
            .all(|doc| doc["status"] == "proposed" && doc["since"].is_null()),
        "{view}"
    );

    // All of it, after which it can be kept as if nothing had happened.
    let view = table.post("discard", seen(&view)).await.expect(200).json();
    assert_eq!(
        (&view["state"], &view["can"]["reopen"]),
        (&json!("discarded"), &json!(true))
    );
    let view = table.post("reopen", json!({})).await.expect(200).json();
    assert_eq!(
        (&view["state"], &view["can"]["decide"]),
        (&json!("open"), &json!(true))
    );
    let kept = table.post("keep", seen(&view)).await.expect(200).json();
    assert_eq!(kept["state"], "kept");
    assert!(table.bench.read("/").await.contains("\"$10\""));

    // What was kept and taken back can be suggested again too.
    let back = table.post("undo", json!({})).await.expect(200).json();
    assert_eq!(back["can"]["reopen"], true);
    let view = table.post("reopen", json!({})).await.expect(200).json();
    assert_eq!(view["state"], "open");
    table.post("reopen", json!({})).await.expect(404);
}

/// "Keep and publish" would put words of the same person online too.
#[tokio::test]
async fn a_review_names_what_else_waits_and_what_is_still_online() {
    let table = Table::with(|home| price(home, "$9")).await;
    let bench = &table.bench;
    bench.go_live("/").await;
    let doc = |view: &Value| view["docs"][0].clone();
    assert_eq!(doc(&table.view().await)["others"], json!([]));
    let target = bench.target("/").await;
    let home = bench.read("/").await;
    let block = bench.block(&target, &find(&home, "h1 ")).await;
    let set = Op::Set {
        id: block,
        prop: "text".into(),
        value: json!("Not finished"),
    };
    bench.person_writes(&bench.user, &target, vec![set]).await;
    let others = doc(&table.view().await)["others"].clone();
    assert_eq!(
        (&others[0]["name"], &others[0]["you"]),
        (&json!("Ana"), &json!(false))
    );
    let mine = bench.owner.get(&table.path).await.expect(200).json();
    assert_eq!(doc(&mine)["others"][0]["you"], true);

    let view = table.view().await;
    assert_eq!(doc(&view)["changes"], 1);
    table
        .post("keep", json!({ "seen": view["seen"] }))
        .await
        .expect(200);
    bench.go_live("/").await;
    let back = table.post("undo", json!({})).await.expect(200).json();
    assert_eq!(doc(&back)["still"], true, "{back}");
    bench.go_live("/").await;
    assert_eq!(doc(&table.view().await)["still"], false);
}

/// What the review promises before somebody keeps a page is what publishing
/// says after it.
#[tokio::test]
async fn what_would_go_online_is_known_before_it_is_kept() {
    let table = Table::with(|home| price(home, "$9")).await;
    let bench = &table.bench;
    let target = bench.target("/").await;
    let mut asked = Vec::new();
    let steps = ["draft", "live", "mine", "theirs"];
    for step in steps {
        let home = bench.read("/").await;
        let block = bench.block(&target, &find(&home, "h1 ")).await;
        let say = |text: &str| Op::Set {
            id: block.clone(),
            prop: "text".into(),
            value: json!(text),
        };
        match step {
            "live" => bench.go_live("/").await,
            // Ana's own words wait too, older than the decision.
            "mine" => {
                bench
                    .person_writes(&bench.user, &target, vec![say("Mine")])
                    .await
            }
            "theirs" => {
                let eva = bench.colleague("Eva", Role::Editor).await;
                bench.person_writes(&eva, &target, vec![say("Hers")]).await;
            }
            _ => {}
        }
        let of = format!("{}/of/{}/checks", table.path, target.id);
        let before = bench.owner.get(&of).await.expect(200).json();
        let view = bench.owner.get(&table.path).await.expect(200).json();
        let edits = |view: &Value| {
            let others = view["docs"][0]["others"].as_array().unwrap().clone();
            let mine = others.iter().filter(|one| one["you"] == true);
            mine.map(|one| one["edits"].as_i64().unwrap()).sum::<i64>()
        };
        let keep = format!("{}/keep", table.path);
        let body = json!({ "seen": view["seen"], "only": [target.id] });
        let kept = bench.owner.post(&keep, body).await.expect(200).json();
        // Keeping it is no more writing of the person who keeps.
        assert_eq!(edits(&kept), edits(&view), "{step}");
        let after = format!("/pages/{}/checks", target.id);
        let after = bench.owner.get(&after).await.expect(200).json();
        for same in ["atOnce", "waiting", "review"] {
            assert_eq!(before[same], after[same], "{step}: {same}");
        }
        asked.push(before["atOnce"] == true);
        let undo = format!("{}/undo", table.path);
        bench.owner.post(&undo, json!({})).await.expect(200);
        let reopen = format!("{}/reopen", table.path);
        bench.owner.post(&reopen, json!({})).await.expect(200);
    }
    assert_eq!(asked, [false, true, true, false]);

    // Nobody who only comments has a page put together for it.
    let vera = bench.app.person("Vera", "reviewer").await;
    let of = format!("{}/of/{}/checks", table.path, target.id);
    vera.get(&of).await.expect(403);
}

/// Whoever wrote the page does not choose which address nobody reads.
#[tokio::test]
async fn every_address_is_named_however_many_there_are() {
    let links: Vec<String> = (0..231)
        .map(|n| format!("[a](https://ok{n:03}.test/)"))
        .collect();
    let words = format!("{} [b](https://zz-last.test/)", links.join(" "));
    let table = Table::with(|home| {
        let at = format!("/#{}", find(home, "A short note"));
        json!([{ "at": at, "do": "set", "value": words }])
    })
    .await;
    let view = table.view().await;
    let outside = view["outside"].as_array().unwrap();
    assert_eq!(outside.len(), 232);
    assert_eq!(outside[231]["url"], "https://zz-last.test/");
}

/// Activity tells a decision about a suggestion from an edit, with a way back
/// to the suggestion.
#[tokio::test]
async fn activity_and_history_lead_back_to_a_suggestion() {
    let table = Table::with(|home| price(home, "$9")).await;
    let target = table.bench.target("/").await;
    let told = |reply: Value| -> Vec<Value> {
        let events = reply["events"].as_array().unwrap().iter();
        let of = events.filter(|one| one["actor"] == "Ben");
        of.map(|one| json!([one["action"], one["app"], one["suggestion"], one["kind"]]))
            .collect()
    };
    let seen = |view: &Value| json!({ "seen": view["seen"] });
    let view = table.view().await;
    table.post("discard", seen(&view)).await.expect(200);
    table.post("reopen", json!({})).await.expect(200);
    let view = table.view().await;
    table.post("keep", seen(&view)).await.expect(200);
    table.post("undo", json!({})).await.expect(200);
    let activity = table.ben.get("/dashboard/activity").await.expect(200);
    let line = |way: &str| json!([format!("suggestion.{way}"), "Claude", table.id, "page"]);
    assert_eq!(
        told(activity.json()),
        [line("undo"), line("keep"), line("discard")]
    );

    // The copy from before it was kept names it as well.
    let site = &table.bench.site;
    let versions = format!("/sites/{site}/pages/{}/versions", target.id);
    let versions = table.ben.get(&versions).await.expect(200).json();
    let copy = versions["versions"].as_array().unwrap().iter();
    let mut copy = copy.filter(|one| one["name"] == "Before a suggestion was kept");
    assert_eq!(copy.next().unwrap()["suggestion"], json!(table.id));

    // Long after, the line stays and leads nowhere.
    sqlx::query("DELETE FROM change_sets")
        .execute(&table.bench.app.pool)
        .await
        .unwrap();
    let activity = table.ben.get("/dashboard/activity").await.expect(200);
    let told = told(activity.json());
    assert_eq!(told[0], json!(["suggestion.undo", "Claude", null, "page"]));
}

/// The review offers to bring back exactly what can be brought back.
#[tokio::test]
async fn nothing_comes_back_from_an_expired_change_or_one_with_files() {
    let table = Table::with(|home| price(home, "$9")).await;
    let new = New {
        change: Some(&table.id),
        ..NEW
    };
    table.bench.create(new).await.unwrap();
    let offered = async |why: &str| {
        let set = table.bench.set(&table.id).await;
        let mut conn = table.bench.app.pool.acquire().await.unwrap();
        let edits = change_sets::edits_in(&mut conn, &set.id).await.unwrap();
        let parts = change_sets::parts_in(&mut conn, &set.id).await.unwrap();
        let found = decide::discarded_in(&mut conn, &set, Which::All).await;
        let (old, more) = found.unwrap();
        let can = decide::can_reopen(&set, &edits, &parts);
        assert_eq!(can, !old.is_empty() || !more.is_empty(), "{why}");
        can
    };
    assert!(!offered("open").await);
    let seen = json!({ "seen": table.view().await["seen"] });
    table.post("discard", seen).await.expect(200);
    assert!(offered("discarded").await);
    let run = async |sql: &'static str| {
        let done = sqlx::query(sql).execute(&table.bench.app.pool).await;
        assert!(done.unwrap().rows_affected() > 0, "{sql}");
    };
    run("UPDATE change_parts SET kind = 'file'").await;
    assert!(!offered("with a file").await);
    run("UPDATE change_parts SET kind = 'draft'").await;
    assert!(offered("without one").await);
    run("UPDATE change_sets SET state = 'expired'").await;
    assert!(!offered("expired").await);
}

/// An app can change a hundred posts at once. Each of them costs the same, and
/// does not read again what the change does to all the others.
#[tokio::test]
async fn a_post_in_a_large_change_costs_what_it_costs_in_a_small_one() {
    const WAYS: [&str; 3] = ["open", "keep one", "keep"];
    let mut costs = Vec::new();
    for posts in [20, 100] {
        let (_dir, bench, steps) = addresses::blog(100).await;
        let title =
            |i: usize| json!({ "at": format!("posts/p{i}#title"), "do": "set", "value": "New" });
        let edits = (1..=posts).map(title).collect::<Vec<_>>();
        let done = bench.edit(edits.into()).await.unwrap();
        let path = format!("/sites/{}/changes/{}", bench.site, done.set.id);
        let mut of = Vec::new();
        for way in WAYS {
            let view = bench.owner.get(&path).await.expect(200).json();
            let docs = view["docs"].as_array().unwrap();
            assert_eq!(docs.len(), posts, "{way}");
            let (what, body) = match way {
                "keep one" => (
                    "keep",
                    json!({ "seen": view["seen"], "only": [docs[0]["id"]] }),
                ),
                _ => (way, json!({ "seen": view["seen"] })),
            };
            steps.take();
            match way {
                "open" => bench.owner.get(&path).await,
                _ => bench.owner.post(&format!("{path}/{what}"), body).await,
            }
            .expect(200);
            of.push(steps.take() / posts);
        }
        costs.push(of);
    }
    let costs = WAYS.iter().zip(costs[0].iter().zip(&costs[1]));
    let slow: Vec<_> = costs
        .filter(|(_, (small, large))| **large > **small + **small / 10)
        .collect();
    assert!(slow.is_empty(), "steps for a post: {slow:#?}");
}
