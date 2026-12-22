use super::*;
use crate::testkit::SITE;

async fn posts(desk: &Desk) -> String {
    let posts = desk
        .collection(
            "Posts",
            json!([{ "name": "Body", "key": "body", "type": "longtext" }]),
        )
        .await;
    let route = json!({ "route": "blog", "singular_name": "post" });
    desk.owner
        .patch(&format!("/collections/{posts}"), route)
        .await
        .expect(200);
    posts
}

#[tokio::test]
async fn a_template_shows_the_item_that_was_chosen() {
    let desk = Desk::new().await;
    let posts = posts(&desk).await;
    let path = format!("/collections/{posts}/templates");
    let made = desk.owner.post(&path, json!({})).await.expect(201).json();
    assert_eq!(made["kind"], "item_template");
    assert_eq!(made["collectionId"], json!(posts));
    assert_eq!(made["slug"], Value::Null);
    let template = id(&made);
    let bound = format!("/pages/{template}/bound");
    let empty = desk.owner.get(&bound).await.expect(200).json();
    assert_eq!(empty, json!({ "item": null, "nodes": {}, "problems": {} }));

    desk.live(&posts, json!({ "title": "Live", "body": "Out" }))
        .await;
    let draft = desk
        .draft(&posts, json!({ "title": "Draft", "body": "In work" }))
        .await;
    let sample = desk.owner.get(&bound).await.expect(200).json();
    assert_eq!(sample["item"]["title"], "Live", "visitors see this one");
    let chosen = format!("{bound}?item={}", id(&draft));
    let chosen = desk.owner.get(&chosen).await.expect(200).json();
    assert_eq!(
        chosen["item"],
        json!({ "id": id(&draft), "title": "Draft", "slug": "draft", "path": "/blog/draft/", "live": false })
    );
    let texts: Vec<_> = chosen["nodes"]
        .as_object()
        .unwrap()
        .values()
        .map(|n| n["text"].clone())
        .collect();
    assert!(texts.contains(&json!("Draft")) && texts.contains(&json!("In work")));

    // What is on the canvas but not saved yet.
    let tree = json!({ "id": "r", "kind": "page", "children": [
        { "id": "a", "kind": "text", "binding": { "collection": "posts", "field": "body" } },
        { "id": "b", "kind": "text", "binding": { "collection": "posts", "field": "gone" } },
        { "id": "c", "kind": "link", "binding":
            { "collection": "posts", "field": "$title", "props": { "href": "$url" } } },
    ]});
    let ask = json!({ "tree": tree, "item": id(&draft) });
    let shown = desk.owner.post(&bound, ask).await.expect(200).json();
    assert_eq!(shown["nodes"]["a"]["text"], "In work");
    assert!(shown["problems"]["b"].is_string(), "{shown}");
    assert_eq!(shown["nodes"]["c"]["text"], "Draft");

    let other = desk.app.page("about").await;
    let wrong = format!("/pages/{other}/bound?item={}", id(&draft));
    desk.owner.get(&wrong).await.expect(400);
    desk.owner
        .get(&format!("{bound}?item={template}"))
        .await
        .expect(404);
}

#[tokio::test]
async fn a_bound_date_is_written_in_the_chosen_format() {
    let desk = Desk::new().await;
    let when = json!([{ "name": "Day", "key": "day", "type": "date" }]);
    let posts = desk.collection("Posts", when).await;
    let item = json!({ "title": "One", "day": "2026-12-31" });
    desk.live(&posts, item).await;
    let page = desk.app.page("home").await;
    let [list, text] = [(); 2].map(|()| gesso_core::content::new_id());
    let node = json!({
        "id": list, "kind": "collection-list", "props": {}, "binding": { "collection": "posts" },
        "children": [{
            "id": text, "kind": "text", "props": { "text": "", "format": "date:long" },
            "binding": { "collection": "posts", "field": "day" }, "children": [],
        }],
    });
    let patch = json!([{ "op": "insert", "parent": page, "index": 0, "node": node }]);
    let changes = format!("/sites/{SITE}/pages/{page}/changes");
    let body = json!({ "client": "tab", "batch": "one", "keep": true, "patch": patch });
    desk.owner.post(&changes, body).await.expect(201);
    let bound = format!("/pages/{page}/bound");
    let bound = desk.owner.get(&bound).await.expect(200).json();
    assert_eq!(
        bound["nodes"][&list]["rows"][0][&text]["text"],
        "December 31, 2026"
    );
}

#[tokio::test]
async fn a_template_is_never_a_page_of_the_site() {
    let desk = Desk::new().await;
    let posts = posts(&desk).await;
    let path = format!("/collections/{posts}/templates");
    let first = desk.owner.post(&path, json!({})).await.expect(201).json();
    let template = id(&first);
    let publish = format!("/pages/{template}/publish");
    desk.owner.post(&publish, json!({})).await.expect(200);

    let pages = desk.public("/pages").await.expect(200);
    assert!(!pages.text.contains("Post page"), "{}", pages.text);
    let query = json!({ "query": "{ pages { items { title slug } } }" });
    let graph = desk.owner.post("/api/v1/graphql", query).await;
    assert!(!graph.text.contains("Post page"), "{}", graph.text);
    let seo = desk.owner.get(&format!("/seo?site={SITE}")).await;
    assert!(!seo.text.contains("Post page"), "{}", seo.text);
    let list = desk.owner.get("/pages").await.expect(200);
    assert!(!list.text.contains("Post page"), "{}", list.text);
    let set = json!({ "slug": "somewhere" });
    let refused = desk.owner.patch(&format!("/pages/{template}"), set).await;
    assert_eq!(refused.status.as_u16(), 422, "{}", refused.text);
    let home = format!("/pages/{template}/home");
    let home = desk.owner.post(&home, json!({})).await;
    assert!(home.status.is_client_error(), "{}", home.text);

    // The first template is in use from the start, the next one is a choice.
    let second = json!({ "title": "Wide", "copy_of": template });
    let second = desk.owner.post(&path, second).await.expect(201).json();
    let listed = desk.owner.get(&path).await.expect(200).json();
    let of = |id: &str| {
        let all = listed["templates"].as_array().unwrap();
        all.iter().find(|t| t["id"] == id).unwrap()["assigned"].clone()
    };
    assert_eq!(
        (of(&template), of(&id(&second))),
        (json!(true), json!(false))
    );
    let trash = desk.owner.delete(&format!("/pages/{template}")).await;
    assert_eq!(trash.status.as_u16(), 422, "{}", trash.text);
    let assign = json!({ "template_page_id": id(&second) });
    desk.owner
        .patch(&format!("/collections/{posts}"), assign)
        .await
        .expect(200);
    desk.owner
        .delete(&format!("/pages/{template}"))
        .await
        .expect(204);
    let page = desk.app.page("about").await;
    let assign = json!({ "template_page_id": page });
    desk.owner
        .patch(&format!("/collections/{posts}"), assign)
        .await
        .expect(422);
}

#[tokio::test]
async fn pages_can_sit_below_others_and_leave_a_redirect_when_they_move() {
    let desk = Desk::new().await;
    let new = json!({ "title": "Intro", "slug": "docs/intro", "site_id": SITE });
    let page = desk.owner.post("/pages", new).await.expect(201).json();
    let path = format!("/pages/{}", id(&page));
    let publish = format!("{path}/publish");
    desk.owner.post(&publish, json!({})).await.expect(200);
    desk.public("/pages/docs%2Fintro").await.expect(200);
    let moved = json!({ "slug": "guides/start/intro" });
    desk.owner.patch(&path, moved).await.expect(200);
    desk.owner.post(&publish, json!({})).await.expect(200);
    let targets = desk
        .owner
        .get(&format!("{path}/link-targets"))
        .await
        .expect(200)
        .json();
    assert_eq!(targets["current"], "guides/start/intro");
    assert_eq!(targets["redirects"], json!(["docs/intro"]));
    let again = json!({ "title": "Other", "slug": "docs/intro", "site_id": SITE });
    let refused = desk.owner.post("/pages", again).await;
    assert_eq!(
        refused.status.as_u16(),
        201,
        "an old address can be used again: {}",
        refused.text
    );
}
