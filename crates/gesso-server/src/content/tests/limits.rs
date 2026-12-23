//! One request reads a limited part of a site, however long its texts are.

use super::*;
use axum::http::Method;

/// Bytes of one text here.
const LONG: usize = 400_000;
/// What a list reads at most, and the text that takes it there.
const PAGE: usize = 4 * 1024 * 1024 + 2 * LONG;

fn enc(text: &str) -> String {
    text.bytes().map(|b| format!("%{b:02X}")).collect()
}

/// Twelve live posts, longer together than a list may read at once.
async fn long_posts(desk: &Desk) -> String {
    let body = json!([{ "name": "Body", "key": "body", "type": "longtext" }]);
    let posts = desk.collection("Posts", body).await;
    for n in 0..12 {
        let text = format!("{n:02} ").repeat(LONG / 3);
        let data = json!({ "title": format!("Post {n}"), "body": text });
        desk.live(&posts, data).await;
    }
    posts
}

#[tokio::test]
async fn a_list_takes_only_so_many_filters() {
    let desk = Desk::new().await;
    let posts = desk.collection("Posts", json!([])).await;
    let made = desk.draft(&posts, json!({ "title": "One" })).await;
    let filters = |n: usize| {
        let one = json!({ "field": "title", "op": "contains", "value": "o" });
        enc(&json!(vec![one; n]).to_string())
    };
    let item = id(&made);
    for (path, more) in [("rows", ""), ("items.csv", ""), ("place", item.as_str())] {
        let of = |n: usize| {
            let filters = filters(n);
            format!("/collections/{posts}/{path}?item={more}&filter={filters}")
                .replace("item=&", "")
        };
        desk.owner.get(&of(5)).await.expect(200);
        let refused = desk.owner.get(&of(6)).await.expect(422);
        assert!(refused.text.contains("5 filters"), "{}", refused.text);
    }
}

#[tokio::test]
async fn lists_of_long_items_end_early_and_miss_nothing() {
    let desk = Desk::new().await;
    let posts = long_posts(&desk).await;

    // The table reads no text at all.
    let rows = format!("/collections/{posts}/rows?limit=50");
    let rows = desk.owner.get(&rows).await.expect(200);
    assert_eq!(rows.json()["rows"].as_array().unwrap().len(), 12);
    assert!(rows.text.len() < 100_000, "{} bytes", rows.text.len());

    // Whole items come in several pages.
    let editor = format!("/collections/{posts}/items");
    let public = "/api/v1/collections/posts/items".to_owned();
    for path in [editor, public] {
        let (mut seen, mut pages) = (Vec::new(), 0);
        let mut next = String::new();
        loop {
            let reply = desk.owner.get(&format!("{path}?limit=50{next}")).await;
            let reply = reply.expect(200);
            assert!(reply.text.len() < PAGE, "{} bytes", reply.text.len());
            let got = reply.json();
            let list = got.get("items").or(got.get("data")).unwrap();
            seen.extend(list.as_array().unwrap().iter().map(id));
            pages += 1;
            let after = got["next_after"].as_str().map(|v| format!("&after={v}"));
            let cursor = got["page"]["nextCursor"].as_str();
            match after.or(cursor.map(|v| format!("&cursor={v}"))) {
                Some(more) => next = more,
                None => break,
            }
        }
        assert!(pages > 1, "{path}");
        seen.sort();
        seen.dedup();
        assert_eq!(seen.len(), 12, "{path}");
    }
}

#[tokio::test]
async fn the_canvas_gets_the_start_of_long_texts() {
    let desk = Desk::new().await;
    let posts = long_posts(&desk).await;
    let page = desk.app.page("home").await;
    let [root, list, text] = [(); 3].map(|()| gesso_core::content::new_id());
    let tree = json!({ "id": root, "kind": "page", "children": [
        { "id": list, "kind": "collection-list",
          "binding": { "collection": "posts" },
          "children": [{ "id": text, "kind": "text",
            "binding": { "collection": "posts", "field": "body" } }] }
    ]});
    sqlx::query("UPDATE pages SET tree_json = ? WHERE id = ?")
        .bind(tree.to_string())
        .bind(&page)
        .execute(&desk.app.pool)
        .await
        .unwrap();
    let shown = desk.owner.get(&format!("/pages/{page}/bound")).await;
    let shown = shown.expect(200);
    assert!(shown.text.len() < 200_000, "{} bytes", shown.text.len());
    let rows = shown.json()["nodes"][&list]["rows"].clone();
    assert_eq!(rows.as_array().unwrap().len(), 12);

    // The published page has the texts in full.
    desk.owner
        .post(
            &format!("/collections/{posts}/items"),
            json!({ "data": {} }),
        )
        .await
        .expect(201);
    let path = format!("/pages/{page}/publish");
    desk.owner.post(&path, Value::Null).await.expect(200);
    let html = desk.app.state.public_dir.join("home/index.html");
    let html = std::fs::read_to_string(html).unwrap();
    assert!(html.len() > 12 * LONG, "{} bytes", html.len());
}

#[tokio::test]
async fn one_graphql_request_reads_so_much_and_no_more() {
    let desk = Desk::new().await;
    long_posts(&desk).await;
    let ask = |lists: usize| {
        let one = |n| format!("a{n}: posts(first: 20) {{ items {{ data {{ title body }} }} }}");
        let all: Vec<String> = (0..lists).map(one).collect();
        let path = format!(
            "/graphql?query={}",
            enc(&format!("{{ {} }}", all.join(" ")))
        );
        let app = &desk.app;
        async move { app.visit(Method::GET, &path, "", "http://localhost").await }
    };
    let one = ask(1).await.expect(200);
    assert!(one.text.len() < PAGE, "{} bytes", one.text.len());
    assert!(one.json()["data"]["a0"]["items"].is_array());
    let three = ask(3).await;
    assert!(three.text.contains("too large"), "{}", three.text.len());
    assert!(three.text.len() < 2 * PAGE, "{} bytes", three.text.len());
}
