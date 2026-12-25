//! What a person sees of a change, and what their decision does.

use super::*;
use crate::testkit::Person;

struct Table {
    bench: Bench,
    ben: Person,
    id: String,
    path: String,
}

impl Table {
    /// One change on the home page of a starter, and Ben, who decides.
    async fn with(edits: impl Fn(&str) -> Value) -> Self {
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

    async fn view(&self) -> Value {
        self.ben.get(&self.path).await.expect(200).json()
    }

    async fn post(&self, what: &str, body: Value) -> crate::testkit::Reply {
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
    let can = json!({ "decide": true, "publish": true, "reply": true, "undo": false });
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
    table.post("discard", json!({})).await.expect(409);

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
    let rest = json!({ "only": [of("proposed")["id"]] });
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
    table.post("discard", json!({})).await.expect(409);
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
