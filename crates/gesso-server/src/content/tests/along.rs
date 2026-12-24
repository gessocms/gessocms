//! What is said about the drafts that go out together with another one.

use super::{id, Desk};
use gesso_core::content::new_id;
use serde_json::{json, Value};

async fn page(desk: &Desk, slug: &str, title: &str, children: Vec<Value>) -> String {
    let body = json!({ "title": title, "slug": slug });
    let page = id(&desk.owner.post("/pages", body).await.expect(201).json());
    let open = desk.owner.get(&format!("/pages/{page}")).await.expect(200);
    let root = open.json()["root"].clone();
    let old = root["children"].as_array().unwrap().iter();
    let mut patch: Vec<Value> = old
        .map(|c| json!({ "op": "remove", "id": c["id"] }))
        .collect();
    let at = |(i, node)| json!({ "op": "insert", "parent": root["id"], "index": i, "node": node });
    patch.extend(children.into_iter().enumerate().map(at));
    let path = format!("/sites/s/pages/{page}/changes");
    let change = json!({ "keep": true, "patch": patch });
    desk.owner.post(&path, change).await.expect(201);
    sqlx::query(
        "UPDATE pages SET seo_json = json_set(seo_json, '$.description', 'A page.') WHERE id = ?",
    )
    .bind(&page)
    .execute(&desk.app.pool)
    .await
    .unwrap();
    page
}

fn node(kind: &str, props: Value) -> Value {
    json!({ "id": new_id(), "kind": kind, "props": props, "children": [] })
}

fn list(collection: &str) -> Value {
    json!({ "id": new_id(), "kind": "collection-list", "props": {}, "binding": { "collection": collection },
        "children": [{ "id": new_id(), "kind": "text", "props": {}, "children": [],
            "binding": { "collection": collection, "field": "$title" } }] })
}

fn offer<'a>(drafts: &'a Value, id: &str) -> &'a Value {
    let mut drafts = drafts.as_array().unwrap().iter();
    drafts.find(|d| d["id"] == id).unwrap()
}

/// Code, message, and the drafts that settle it.
fn said(offer: &Value) -> Vec<(&str, &str, Vec<&str>)> {
    let all = offer["findings"].as_array().unwrap().iter();
    all.map(|f| {
        let drafts = f["drafts"].as_array().into_iter().flatten();
        let text = |key: &str| f[key].as_str().unwrap();
        (
            text("code"),
            text("message"),
            drafts.map(|d| d.as_str().unwrap()).collect(),
        )
    })
    .collect()
}

#[tokio::test]
async fn every_draft_that_goes_along_is_looked_at_too() {
    let desk = Desk::new().await;
    let desk = &desk;
    let people = desk
        .collection(
            "People",
            json!([
                { "name": "Mail", "key": "mail", "type": "email" },
                { "name": "Boss", "key": "boss", "type": "ref", "options": { "collection": "people" } },
            ]),
        )
        .await;
    let posts = desk
        .collection(
            "Posts",
            json!([{ "name": "Author", "key": "author", "type": "ref",
                "options": { "collection": "people" } }]),
        )
        .await;
    let route = json!({ "route": "blog" });
    let path = format!("/collections/{posts}");
    desk.owner.patch(&path, route).await.expect(200);

    let about = page(
        desk,
        "about",
        "About",
        vec![
            node("heading", json!({ "level": 1, "text": "About us" })),
            node(
                "text",
                json!({ "text": "<p>Read <a href=\"more\">more</a></p>", "rich": true }),
            ),
        ],
    )
    .await;
    let home = page(
        desk,
        "",
        "Home",
        vec![
            node("heading", json!({ "level": 1, "text": "Hello" })),
            node("button", json!({ "label": "About", "href": "/about" })),
            node("button", json!({ "label": "Gone", "href": "/gone" })),
            node(
                "link",
                json!({ "text": "hello@example.com", "href": "mailto:hello@example.com" }),
            ),
            list("posts"),
            list("people"),
        ],
    )
    .await;
    let bo = id(&desk.draft(&people, json!({ "title": "Bo" })).await);
    let ann = json!({ "title": "Ann", "mail": "ann@example.org", "boss": bo });
    let ann = id(&desk.draft(&people, ann).await);
    let post = desk
        .draft(&posts, json!({ "title": "First", "author": ann }))
        .await;
    let post = id(&post);

    let checks = desk.owner.get(&format!("/items/{post}/checks")).await;
    let drafts = checks.expect(200).json()["drafts"].clone();
    // The post fills one of the lists. Ann could fill the other.
    let front = offer(&drafts, &home);
    assert_eq!(
        said(front),
        [
            ("sample_address", "Replace hello@example.com with your own.", vec![]),
            ("list_drafts", "Nothing of “People” is on the site yet. Visitors do not see its list until you publish some of it.", vec![&*ann]),
            ("link_draft", "It links to “About” (/about/), which visitors do not see yet.", vec![&*about]),
            ("link_missing", "Fix links to missing pages (/gone/).", vec![]),
        ]
    );
    assert_eq!(
        (&front["suggested"], &front["ready"]),
        (&json!(true), &json!(false))
    );
    let writer = offer(&drafts, &ann);
    assert_eq!(writer["ready"], false);
    assert_eq!(
        said(writer),
        [
            (
                "sample_address",
                "Replace ann@example.org with your own.",
                vec![]
            ),
            (
                "reference_draft",
                "“Bo” is a draft. Visitors do not see it under “Boss” until you publish it too.",
                vec![&*bo]
            ),
        ]
    );
    // An address without a slash starts at the page it stands on.
    let us = offer(&drafts, &about);
    assert_eq!(
        said(us),
        [(
            "link_missing",
            "Fix links to missing pages (/about/more/).",
            vec![]
        )]
    );
    assert_eq!(us["ready"], true);

    // Many together are told the same, and nothing twice.
    let ask = format!("/collections/{posts}/items/drafts");
    let many = desk.owner.post(&ask, json!({ "ids": [post] })).await;
    let many = many.expect(200).json()["drafts"].clone();
    for draft in [&home, &ann, &about] {
        assert_eq!(said(offer(&many, draft)), said(offer(&drafts, draft)));
    }
    let known = json!({ "ids": [post], "known": [home, ann] });
    let rest = desk.owner.post(&ask, known).await.expect(200).json();
    assert!(rest["drafts"]
        .as_array()
        .unwrap()
        .iter()
        .all(|d| d["id"] != *home && d["id"] != *ann));

    // What publishing would refuse is known before, and stays off the list.
    let empty = json!({ "set": { "title": "" }, "base": 1, "client": "tab" });
    desk.owner
        .patch(&format!("/items/{ann}"), empty)
        .await
        .expect(200);
    let checks = desk.owner.get(&format!("/items/{post}/checks")).await;
    let drafts = checks.expect(200).json()["drafts"].clone();
    let writer = offer(&drafts, &ann);
    assert_eq!(
        (&writer["findings"][0]["level"], &writer["ready"]),
        (&json!("stop"), &json!(false))
    );
}

/// Each draft is told what its own page shows, also when one without a page of
/// its own stands before it in the list.
#[tokio::test]
async fn a_shared_part_before_a_page_does_not_take_its_findings() {
    let desk = Desk::new().await;
    desk.collection("People", json!([])).await;
    let words = node("text", json!({ "text": "Open from 8" }));
    let part = json!({ "name": "Hours", "node": words });
    let part = id(&desk
        .owner
        .post("/sites/s/parts", part)
        .await
        .expect(201)
        .json());
    let team = page(&desk, "team", "Team", vec![list("people")]).await;
    let home = page(
        &desk,
        "",
        "Home",
        vec![
            node("part", json!({ "part": part })),
            node("button", json!({ "label": "Team", "href": "/team" })),
        ],
    )
    .await;
    let checks = desk.owner.get(&format!("/pages/{home}/checks")).await;
    let drafts = checks.expect(200).json()["drafts"].clone();
    let ids: Vec<_> = (drafts.as_array().unwrap().iter())
        .map(|draft| draft["id"].clone())
        .collect();
    assert_eq!(ids, [part, team.clone()]);
    let codes = |offer| said(offer).into_iter().map(|(code, ..)| code.to_owned());
    let codes: Vec<_> = codes(offer(&drafts, &team)).collect();
    assert!(codes.iter().any(|code| code == "list_drafts"), "{drafts}");
}

#[tokio::test]
async fn a_relative_link_is_followed_before_publishing() {
    let desk = Desk::new().await;
    let body = json!([{ "name": "Body", "key": "body", "type": "richtext" }]);
    let posts = desk.collection("Posts", body).await;
    let path = format!("/collections/{posts}");
    let route = json!({ "route": "blog" });
    desk.owner.patch(&path, route).await.expect(200);
    desk.live(&posts, json!({ "title": "Second" })).await;
    let body =
        "<p><a href=\"hello\">one</a> <a href=\"../second/\">two</a> <a href=\"#top\">up</a></p>";
    let post = desk
        .draft(&posts, json!({ "title": "First", "body": body }))
        .await;
    let checks = desk
        .owner
        .get(&format!("/items/{}/checks", id(&post)))
        .await;
    let checks = checks.expect(200).json();
    let mut found = checks["findings"].as_array().unwrap().iter();
    let found = found
        .find(|f| f["code"] == "link_missing")
        .expect("a dead link");
    assert_eq!(found["links"], json!(["/blog/first/hello/"]));
    assert_eq!(found["level"], "warn");
}

/// An old address counts as long as what it leads to is on the site.
#[tokio::test]
async fn a_link_to_an_old_address_is_dead_while_its_page_is_in_the_trash() {
    let desk = Desk::new().await;
    let body = json!([{ "name": "Body", "key": "body", "type": "richtext" }]);
    let posts = desk.collection("Posts", body).await;
    let route = json!({ "route": "blog" });
    let path = format!("/collections/{posts}");
    desk.owner.patch(&path, route).await.expect(200);
    let about = page(&desk, "about", "About", Vec::new()).await;
    let publish = format!("/pages/{about}/publish");
    desk.owner.post(&publish, json!({})).await.expect(200);
    let renamed = json!({ "slug": "about-us" });
    let at = format!("/pages/{about}");
    desk.owner.patch(&at, renamed).await.expect(200);
    desk.owner.post(&publish, json!({})).await.expect(200);
    let body = json!({ "title": "First", "body": "<p><a href=\"/about/\">us</a></p>" });
    let post = id(&desk.draft(&posts, body).await);
    let dead = || async {
        let checks = desk.owner.get(&format!("/items/{post}/checks")).await;
        let checks = checks.expect(200).json();
        let mut found = checks["findings"].as_array().unwrap().iter();
        let found = found.find(|f| f["code"] == "link_missing");
        found.map(|f| f["links"].clone())
    };
    assert_eq!(dead().await, None);
    desk.owner.delete(&at).await.expect(204);
    assert_eq!(dead().await, Some(json!(["/about/"])));
    let restore = format!("{at}/restore");
    desk.owner.post(&restore, json!({})).await.expect(200);
    desk.owner.post(&publish, json!({})).await.expect(200);
    assert_eq!(dead().await, None);
}
