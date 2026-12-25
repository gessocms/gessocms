//! Deciding about one change of a page, or one page of a suggestion.

use super::blocks::with_change;
use super::reviews::Table;
use super::*;
use gesso_core::changes::{node_text, Node};

/// The documents of a review with this status.
fn with_status<'v>(view: &'v Value, status: &str) -> Vec<&'v Value> {
    let docs = view["docs"].as_array().unwrap().iter();
    docs.filter(|doc| doc["status"] == status).collect()
}

#[tokio::test]
async fn one_change_of_a_page_is_left_out_and_the_rest_is_kept() {
    let table = Table::with(|home| {
        let at = |text: &str| format!("/#{}", find(home, text));
        json!([
            { "at": at("\"$8\""), "do": "set", "value": "$9" },
            { "at": at("One shared page"), "do": "set", "value": "One page for everybody" },
            { "at": "/", "do": "set", "name": "description", "value": "All about it" },
        ])
    })
    .await;
    let bench = &table.bench;
    let home = bench.target("/").await.id;
    let price = bench
        .block(
            &bench.target("/").await,
            &find(&bench.read("/").await, "\"$8\""),
        )
        .await;
    let view = table.view().await;
    let doc = &view["docs"][0];
    assert_eq!(doc["changes"], 3);
    assert_eq!(doc["places"].as_object().unwrap().len(), 3, "{doc}");
    let name = &doc["places"][&price];

    let out = |seen: &Value, places: Value| json!({ "seen": seen["seen"], "only": [home], "places": places });
    // Names that are not there, and a page too many.
    table
        .post("discard", out(&view, json!(["nothing"])))
        .await
        .expect(409);
    let two = json!({ "seen": view["seen"], "only": [home, "x"], "places": [name] });
    table.post("discard", two).await.expect(422);

    let left = table
        .post("discard", out(&view, json!([name])))
        .await
        .expect(200)
        .json();
    assert_eq!(left["state"], "open");
    let (open, gone) = (with_status(&left, "proposed"), with_status(&left, "undone"));
    assert_eq!(
        (open[0]["changes"].clone(), gone[0]["changes"].clone()),
        (json!(2), json!(1))
    );
    let left = table
        .post("discard", out(&left, json!(["field:description"])))
        .await;
    let left = left.expect(200).json();

    // The app can say more about the same page, and the left out stays out.
    let more = json!([{ "at": format!("/#{}", find(&bench.read("/").await, "One shared page")), "do": "set", "value": "One page for all" }]);
    bench
        .edit_in(Some(&table.id), more, Map::new())
        .await
        .unwrap();
    table
        .post("keep", json!({ "seen": left["seen"] }))
        .await
        .expect(409);
    let kept = table
        .post("keep", json!({ "seen": table.view().await["seen"] }))
        .await;
    let kept = kept.expect(200).json();
    assert_eq!(kept["state"], "partly_kept");
    let now = bench.read("/").await;
    assert!(
        now.contains("One page for all") && now.contains("\"$8\""),
        "{now}"
    );

    // What was decided stays readable, each half with its own change.
    for (status, has, not) in [
        ("kept", "One page for all", "$9"),
        ("undone", "$9", "One page for all"),
    ] {
        assert_eq!(with_status(&kept, status)[0]["edited"], true);
        let sides = format!("{}/of/{home}?status={status}", table.path);
        let sides = table.ben.get(&sides).await.expect(200).json();
        let (before, after) = (sides["before"].to_string(), sides["after"].to_string());
        assert!(after.contains(has) && !before.contains(has), "{status}");
        assert_eq!(after.contains(not), before.contains(not), "{status}");
    }

    // It comes back, and is kept after all.
    assert_eq!(kept["can"]["reopen"], true);
    let again = table
        .post("reopen", json!({ "only": [home] }))
        .await
        .expect(200)
        .json();
    assert_eq!(again["state"], "open");
    let done = table.post("keep", json!({ "seen": again["seen"] })).await;
    let done = done.expect(200).json();
    assert_eq!(done["state"], "kept", "{done}");
    let now = bench.read("/").await;
    assert!(
        now.contains("\"$9\"") && now.contains("One page for all"),
        "{now}"
    );
    // And all of it can be taken back in one go.
    table
        .post("undo", json!({ "only": [home] }))
        .await
        .expect(200);
    let now = bench.read("/").await;
    assert!(
        now.contains("\"$8\"") && now.contains("One shared page"),
        "{now}"
    );
}

#[tokio::test]
async fn new_blocks_are_decided_one_by_one_and_an_app_goes_on_with_what_is_open() {
    let table = Table::with(|_| {
        let text = |text: &str| json!({ "at": "/", "do": "insert", "blocks": [{ "kind": "text", "text": text }] });
        json!([text("First"), text("Second"), text("Third")])
    })
    .await;
    let bench = &table.bench;
    let home = bench.target("/").await;
    let view = table.view().await;
    let page = with_change(bench, "/", &table.id).await;
    fn all(node: &Node) -> Vec<&Node> {
        let inside = node.children.iter().flat_map(all);
        [node].into_iter().chain(inside).collect()
    }
    let second = all(&page)
        .into_iter()
        .find(|node| node_text(node).as_deref() == Some("Second"));
    let name = &view["docs"][0]["places"][&second.unwrap().id];
    let out = json!({ "seen": view["seen"], "only": [home.id], "places": [name] });
    table.post("discard", out).await.expect(200);
    let page = with_change(bench, "/", &table.id).await;
    let said = |page: &Node| -> Vec<String> {
        let last = all(page).into_iter().filter_map(node_text);
        last.filter(|text| ["First", "Second", "Third", "Fourth"].contains(&text.as_str()))
            .collect()
    };
    assert_eq!(said(&page), ["First", "Third"]);

    // Two halves are open now, and the app adds to them.
    table.post("reopen", json!({})).await.expect(200);
    let more =
        json!([{ "at": "/", "do": "insert", "blocks": [{ "kind": "text", "text": "Fourth" }] }]);
    let more = bench.edit_in(Some(&table.id), more, Map::new()).await;
    more.unwrap_or_else(|no| panic!("{}", no.text()));
    let view = table.view().await;
    assert_eq!(view["docs"].as_array().unwrap().len(), 1, "{view}");
    assert_eq!(view["docs"][0]["changes"], 4);
    table
        .post("keep", json!({ "seen": view["seen"] }))
        .await
        .expect(200);
    let page = bench.doc(&home).await.node();
    assert_eq!(said(&page), ["First", "Second", "Third", "Fourth"]);
}

#[tokio::test]
async fn one_page_of_two_is_taken_back_and_kept_again() {
    let bench = Bench::with("journal").await;
    let (home, about) = (bench.read("/").await, bench.read("/about").await);
    let title = |page: &str| {
        let line = page.lines().find(|line| line.contains("] h1 ")).unwrap();
        find(line, "h1 ")
    };
    let was = home
        .split("] h1 \"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap()
        .to_owned();
    let (first, second) = (title(&home), title(&about));
    let edits = json!([
        { "at": format!("/#{first}"), "do": "set", "value": "Come in" },
        { "at": format!("/about#{second}"), "do": "set", "value": "Who we are" },
    ]);
    let done = bench
        .edit(edits)
        .await
        .unwrap_or_else(|no| panic!("{}", no.text()));
    let ben = bench.app.person("Ben", "editor").await;
    let path = format!("/sites/{}/changes/{}", bench.site, done.set.id);
    let table = Table {
        bench,
        ben,
        id: done.set.id.clone(),
        path,
    };
    let bench = &table.bench;
    let (home, about) = (bench.target("/").await.id, bench.target("/about").await.id);
    let seen = table.view().await;
    table
        .post("undo", json!({ "only": [home] }))
        .await
        .expect(404);
    // While one page is open, the other can be taken back.
    let one = json!({ "seen": seen["seen"], "only": [home] });
    let one = table.post("keep", one).await.expect(200).json();
    assert_eq!(with_status(&one, "kept")[0]["undo"], true);
    assert_eq!(with_status(&one, "proposed")[0]["undo"], false);
    table
        .post("undo", json!({ "only": [home] }))
        .await
        .expect(200);
    assert!(bench.read("/").await.contains(&was));

    // Undo of that: suggest it again, and keep it.
    let again = table
        .post("reopen", json!({ "only": [home] }))
        .await
        .expect(200)
        .json();
    let all = json!({ "seen": again["seen"] });
    let all = table.post("keep", all).await.expect(200).json();
    assert_eq!(all["state"], "kept");
    assert!(bench.read("/").await.contains("Come in"));
    let one = table
        .post("undo", json!({ "only": [about] }))
        .await
        .expect(200)
        .json();
    assert_eq!(one["state"], "partly_kept");
    assert!(bench.read("/").await.contains("Come in"));
    assert!(!bench.read("/about").await.contains("Who we are"));

    // Somebody writes there: it does not come back on top of that.
    let me = bench.user.clone();
    let target = bench.target("/about").await;
    let id = bench.block(&target, &second).await;
    let set = Op::Remove { id };
    bench.person_writes(&me, &target, vec![set]).await;
    let no = table
        .post("reopen", json!({ "only": [about] }))
        .await
        .expect(409)
        .json();
    assert!(
        no["message"]
            .as_str()
            .unwrap()
            .contains("changed at the same place"),
        "{no}"
    );
    // And in the trash nothing is taken back.
    bench.owner.delete(&format!("/pages/{home}")).await;
    let no = table
        .post("undo", json!({ "only": [home] }))
        .await
        .expect(409)
        .json();
    assert!(
        no["message"].as_str().unwrap().contains("in the trash"),
        "{no}"
    );
}
