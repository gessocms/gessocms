use super::*;
use axum::http::Method;
use gesso_core::content::{new_id, Item};
use std::collections::BTreeMap;
use std::sync::Arc;

fn words() -> Value {
    json!([
        { "name": "Body", "key": "body", "type": "longtext" },
        { "name": "Rank", "key": "rank", "type": "number" },
    ])
}

#[tokio::test]
async fn two_people_who_edit_one_item_both_keep_their_work() {
    let desk = Desk::new().await;
    let eddie = desk.app.person("eddie", "editor").await;
    let cora = desk.app.person("cora", "contributor").await;
    let posts = desk.collection("Posts", words()).await;
    let item = desk
        .draft(&posts, json!({ "title": "Old", "body": "Old" }))
        .await;
    let path = format!("/items/{}", id(&item));
    let base = item["revision"].clone();

    let long = json!({ "base": base, "client": "e1", "set": { "body": "By the editor" } });
    let saved = eddie.patch(&path, long).await.expect(200).json();
    assert_eq!(saved["data"]["body"], "By the editor");
    assert_eq!(saved["behind"], false);

    // Another field: nothing is lost, and she learns that there is more.
    let title = json!({ "base": base, "client": "c1", "set": { "title": "New" } });
    let saved = cora.patch(&path, title).await.expect(200).json();
    assert_eq!(
        saved["data"],
        json!({ "title": "New", "body": "By the editor" })
    );
    assert_eq!(saved["behind"], true);

    // The same field: she decides, with the current text at hand.
    let mine = json!({ "base": base, "client": "c1", "set": { "body": "By Cora" } });
    let clash = cora.patch(&path, mine.clone()).await.expect(409).json();
    assert_eq!(clash["message"], "eddie changed this item.");
    assert_eq!(clash["overlaps"][0]["field"], "body");
    assert_eq!(clash["item"]["data"]["body"], "By the editor");
    assert_eq!(desk.item(&id(&item)).await["data"]["body"], "By the editor");
    let mut anyway = mine;
    anyway["accept"] = clash["revision"].clone();
    let saved = cora.patch(&path, anyway).await.expect(200).json();
    assert_eq!(saved["data"]["body"], "By Cora");

    // What was replaced is in the history and comes back with undo.
    let undo = format!(
        "/sites/s/items/{}/changes/{}/undo",
        id(&item),
        saved["change_id"].as_str().unwrap()
    );
    let base = saved["revision"].clone();
    let back = json!({ "base": base, "client": "c1", "batch": "b1" });
    cora.post(&undo, back).await.expect(200);
    assert_eq!(desk.item(&id(&item)).await["data"]["body"], "By the editor");
}

#[tokio::test]
async fn two_people_write_in_one_text() {
    let desk = Desk::new().await;
    let eddie = desk.app.person("eddie", "editor").await;
    let cora = desk.app.person("cora", "contributor").await;
    let fields = json!([{ "name": "Body", "key": "body", "type": "richtext" }]);
    let posts = desk.collection("Posts", fields).await;
    let text = "<p>One</p><p>Two</p><p>Three</p>";
    let item = desk
        .draft(&posts, json!({ "title": "A", "body": text }))
        .await;
    let path = format!("/items/{}", id(&item));
    let base = item["revision"].clone();
    // What a word at `start` of the text took the place of.
    let was = |start: usize| {
        let (end, said) = (text.len() - start - 3, &text[start..start + 3]);
        json!({ "body": { "start": start, "end": end, "text": said } })
    };
    let now = text.replace("One", "By Eddie");
    let edit = json!({ "base": base, "client": "e1", "set": { "body": now }, "was": was(3) });
    eddie.patch(&path, edit).await.expect(200);

    // Another paragraph: both are there, and nobody is asked.
    let now = text.replace("Two", "By Cora");
    let edit = json!({ "base": base, "client": "c1", "set": { "body": now }, "was": was(13) });
    let saved = cora.patch(&path, edit).await.expect(200).json();
    assert_eq!(
        saved["data"]["body"],
        "<p>By Eddie</p><p>By Cora</p><p>Three</p>"
    );
    assert_eq!(saved["behind"], true);

    // The same one, from a third screen: only that paragraph is the question.
    let now = text.replace("One", "Me");
    let mut edit = json!({ "base": base, "client": "o1", "set": { "body": now }, "was": was(3) });
    let clash = desk
        .owner
        .patch(&path, edit.clone())
        .await
        .expect(409)
        .json();
    // Two people wrote in this text, and nobody is named for the other one.
    assert_eq!(clash["message"], "Someone else changed this item.");
    let places = json!([{ "ours": "<p>Me</p>", "theirs": "<p>By Eddie</p>" }]);
    assert_eq!(clash["meetings"][0]["places"], places);
    edit["yields"] = clash["revision"].clone();
    let saved = desk.owner.patch(&path, edit).await.expect(200).json();
    assert_eq!(
        saved["data"]["body"],
        "<p>By Eddie</p><p>By Cora</p><p>Three</p>"
    );
    // The version that was given up is in the history.
    let list = format!("/sites/s/items/{}/versions", id(&item));
    let list = desk.owner.get(&list).await.expect(200).json();
    let list = list["versions"]
        .as_array()
        .or(list.as_array())
        .unwrap()
        .clone();
    assert!(
        list.iter()
            .any(|v| v["name"] == "Not chosen when two people changed the same"),
        "{list:?}"
    );
    // Its author chose the other one, so nobody else decided.
    assert!(list.iter().all(|v| v["decided_by"].is_null()), "{list:?}");
}

#[tokio::test]
async fn the_history_names_who_kept_their_own_words() {
    let desk = Desk::new().await;
    let eddie = desk.app.person("eddie", "editor").await;
    let cora = desk.app.person("cora", "contributor").await;
    let posts = desk.collection("Posts", words()).await;
    let item = desk.draft(&posts, json!({ "title": "One" })).await;
    let path = format!("/items/{}", id(&item));
    let base = item["revision"].clone();
    let edit = |client: &str, title: &str| json!({ "base": base, "client": client, "set": { "title": title } });
    cora.patch(&path, edit("c1", "By Cora")).await.expect(200);
    // Kept under a name: the version that was not chosen is there all the same.
    let list = format!("/sites/s/items/{}/versions", id(&item));
    let keep = json!({ "name": "Mine" });
    cora.post(&list, keep).await.expect(201);
    let mut edit = edit("e1", "By Eddie");
    let clash = eddie.patch(&path, edit.clone()).await;
    let clash = clash.expect(409).json();
    edit["accept"] = clash["revision"].clone();
    eddie.patch(&path, edit).await.expect(200);
    // Later edits decide nothing.
    let after = json!({ "set": { "title": "Again" }, "client": "c2" });
    cora.patch(&path, after).await.expect(200);
    let listed = cora.get(&list).await.expect(200).json();
    let listed = listed["versions"].as_array().unwrap();
    let lost = &listed[0];
    assert_eq!(lost["name"], "Not chosen when two people changed the same");
    assert_eq!(lost["author"], "cora");
    assert_eq!(lost["decided_by"], "eddie");
    assert!(listed[1].get("decided_by").is_none());
}

#[tokio::test]
async fn whoever_decided_hears_that_the_other_words_are_back() {
    let desk = Desk::new().await;
    let eddie = desk.app.person("eddie", "editor").await;
    let cora = desk.app.person("cora", "contributor").await;
    let posts = desk.collection("Posts", words()).await;
    let item = desk.draft(&posts, json!({ "title": "One" })).await;
    let path = format!("/items/{}", id(&item));
    let base = item["revision"].clone();
    let edit = |client: &str, title: &str| json!({ "base": base, "client": client, "set": { "title": title } });
    cora.patch(&path, edit("c1", "By Cora")).await.expect(200);
    let mut edit = edit("e1", "By Eddie");
    let clash = eddie.patch(&path, edit.clone()).await;
    edit["accept"] = clash.expect(409).json()["revision"].clone();
    eddie.patch(&path, edit).await.expect(200);

    let list = format!("/sites/s/items/{}/versions", id(&item));
    let newest = async |who: &Person| {
        let listed = who.get(&list).await.expect(200).json();
        listed["versions"][0].clone()
    };
    let lost = newest(&cora).await["id"].clone();
    let back = format!("{list}/{}/restore", lost.as_str().unwrap());
    let only = json!({ "only": ["title"], "client": "c1" });
    cora.post(&back, only.clone()).await.expect(200);
    assert_eq!(desk.item(&id(&item)).await["data"]["title"], "By Cora");
    // The screen of Eddie looks for exactly this, and offers the way back.
    let his = newest(&eddie).await;
    assert_eq!(his["name"], "Not chosen when two people changed the same");
    assert_eq!(his["created_by"], json!(eddie.id));
    assert_eq!(his["decided_by"], "cora");

    // Somebody else who restores it has decided nothing about Eddie's words.
    let title = json!({ "set": { "title": "Again" }, "client": "e2" });
    eddie.patch(&path, title).await.expect(200);
    desk.owner.post(&back, only).await.expect(200);
    assert_eq!(newest(&eddie).await["name"], "Before a restore");
}

#[tokio::test]
async fn an_edit_is_saved_only_for_the_person_who_made_it() {
    let desk = Desk::new().await;
    let cora = desk.app.person("cora", "contributor").await;
    let posts = desk.collection("Posts", words()).await;
    let item = desk.draft(&posts, json!({ "title": "One" })).await;
    let path = format!("/items/{}", id(&item));
    let edit = json!({
        "base": item["revision"], "client": "t1", "user": cora.id, "set": { "rank": 3 },
    });
    let refused = desk.owner.patch(&path, edit.clone()).await.expect(409);
    assert_eq!(refused.json()["error"], "other_account");
    assert!(desk.item(&id(&item)).await["data"].get("rank").is_none());
    cora.patch(&path, edit).await.expect(200);
}

#[tokio::test]
async fn the_edits_of_one_sitting_are_one_entry_in_the_log() {
    let desk = Desk::new().await;
    let posts = desk.collection("Posts", words()).await;
    let item = desk.draft(&posts, json!({ "title": "One" })).await;
    let path = format!("/items/{}", id(&item));
    for rank in 1..4 {
        let edit = json!({ "client": "t1", "set": { "rank": rank } });
        desk.owner.patch(&path, edit).await.expect(200);
    }
    let log = desk.owner.get("/audit").await.expect(200).json();
    let row = &log["entries"][0];
    assert_eq!(
        (&row["event"], &row["edits"], &row["label"]),
        (&json!("change_keep"), &json!(3), &json!("One"))
    );
    assert_eq!(log["entries"][1]["event"], "item.create");
}

#[tokio::test]
async fn a_save_that_arrives_twice_counts_once() {
    let desk = Desk::new().await;
    let posts = desk.collection("Posts", words()).await;
    let item = desk.draft(&posts, json!({ "title": "One" })).await;
    let path = format!("/items/{}", id(&item));
    let body = json!({
        "base": item["revision"], "client": "t1", "batch": "b1",
        "set": { "rank": 3 }, "unset": ["body"], "slug": "uno",
        "seo": { "title": "For search" },
    });
    let first = desk
        .owner
        .patch(&path, body.clone())
        .await
        .expect(200)
        .json();
    assert_eq!(first["slug"], "uno");
    assert_eq!(first["seo"], json!({ "title": "For search" }));
    let again = desk.owner.patch(&path, body).await.expect(200).json();
    assert_eq!(again["repeated"], true);
    assert_eq!(again["revision"], first["revision"]);

    for (bad, field) in [
        (json!({ "set": { "nope": 1 } }), "nope"),
        (json!({ "set": { "rank": "three" } }), "rank"),
        (json!({ "set": { "$slug": "x" } }), "$slug"),
        (json!({ "seo": { "nope": "x" } }), "$seo.nope"),
        (json!({ "base": 1, "slug": "Not A Slug" }), "slug"),
    ] {
        let refused = desk.owner.patch(&path, bad.clone()).await.expect(422);
        assert_eq!(refused.json()["field"], field, "{bad}");
    }
    for bad in [
        json!({}),
        json!({ "set": { "rank": 1 }, "status": "published" }),
    ] {
        desk.owner.patch(&path, bad).await.expect(422);
    }
}

#[tokio::test]
async fn an_answer_does_not_repeat_the_texts_that_the_writer_has() {
    let desk = Desk::new().await;
    let cora = desk.app.person("cora", "contributor").await;
    let fields = json!([
        { "name": "Body", "key": "body", "type": "richtext" },
        { "name": "Notes", "key": "notes", "type": "longtext" },
    ]);
    let posts = desk.collection("Posts", fields).await;
    let long = |word: &str| format!("<p>{}</p>", vec![word; 200].join(" "));
    let (body, notes) = (long("One"), vec!["Note"; 100].join("\n"));
    let start = json!({ "title": "A", "body": body, "notes": notes });
    let item = desk.live(&posts, start.clone()).await;
    let path = format!("/items/{}", id(&item));
    let item = desk.item(&id(&item)).await;
    let with = |item: &Value| format!("{path}?have={}", item["texts"].as_str().unwrap());
    let edit =
        |base: &Value, set: Value| json!({ "base": base["revision"], "client": "t1", "set": set });

    // Who does not say what it has gets everything, as before.
    let next = json!({ "body": long("Two") });
    let saved = desk.owner.patch(&path, edit(&item, next)).await;
    let whole = saved.expect(200).json();
    assert_eq!(whole["data"]["body"], long("Two"));
    assert_eq!(whole["live"]["data"], start);
    assert_eq!(whole.get("same"), None);

    // What was sent, what nobody touched and what visitors see.
    let next = json!({ "title": "B", "body": long("Three") });
    let saved = desk.owner.patch(&with(&whole), edit(&whole, next)).await;
    let short = saved.expect(200).json();
    assert_eq!(short["same"], json!(["body", "notes", "$live"]));
    assert_eq!(short["data"], json!({ "title": "B" }));
    assert_eq!(short["live"]["data"], json!({}));
    assert_eq!(short["live"]["slug"], whole["live"]["slug"]);
    let stored = desk.item(&id(&item)).await;
    assert_eq!(stored["data"]["body"], long("Three"));
    // The next save can go on from it.
    assert_eq!(stored["texts"], short["texts"]);

    // The server cleans what it gets. Then the answer says what it made of it.
    let next = json!({ "body": long("Four<script>x</script>") });
    let saved = desk.owner.patch(&with(&short), edit(&short, next)).await;
    let clean = saved.expect(200).json();
    assert_eq!(clean["same"], json!(["notes", "$live"]));
    let stored = desk.item(&id(&item)).await;
    assert_eq!(clean["data"]["body"], stored["data"]["body"]);
    // Also when that is what was there already.
    let next = json!({ "body": long("Four<script>x</script>") });
    let saved = desk.owner.patch(&with(&clean), edit(&clean, next)).await;
    let again = saved.expect(200).json();
    assert_eq!(again["data"]["body"], stored["data"]["body"]);

    // Somebody else wrote: the writer has the item as it was, and gets their text.
    let theirs =
        json!({ "base": again["revision"], "client": "c1", "set": { "notes": long("Hers") } });
    cora.patch(&path, theirs).await.expect(200);
    let mine = json!({ "body": long("Five") });
    let saved = desk.owner.patch(&with(&again), edit(&again, mine)).await;
    let both = saved.expect(200).json();
    assert_eq!(both["behind"], true);
    assert_eq!(both["same"], json!(["body"]));
    assert_eq!(both["data"]["notes"], long("Hers"));
    assert_eq!(both["live"]["data"], start);

    // The answer got lost, and the same save comes again.
    let now = desk.item(&id(&item)).await;
    let mut save = edit(&now, json!({ "body": long("Six") }));
    save["batch"] = json!("b6");
    desk.owner
        .patch(&with(&now), save.clone())
        .await
        .expect(200);
    let twice = desk.owner.patch(&with(&now), save).await.expect(200).json();
    assert_eq!(twice["repeated"], true);
    assert_eq!(twice["same"], json!(["body"]));
    assert_eq!(twice["data"]["notes"], long("Hers"));

    // Both in one text: the answer has the words of both.
    let now = desk.item(&id(&item)).await;
    let text = format!("{}<p>End</p>", long("Six"));
    let theirs = json!({ "base": now["revision"], "client": "c1", "set": { "body": text } });
    cora.patch(&path, theirs).await.expect(200);
    let first = format!("<p>Start</p>{}", long("Six"));
    let mut mine = edit(&now, json!({ "body": first }));
    mine["was"] = json!({ "body": { "start": 0, "end": long("Six").len(), "text": "" } });
    let saved = desk.owner.patch(&with(&now), mine).await;
    let merged = saved.expect(200).json();
    let all = format!("<p>Start</p>{}<p>End</p>", long("Six"));
    assert_eq!(merged["data"]["body"], all);
}

#[tokio::test]
async fn an_open_form_never_puts_an_item_back_online() {
    let desk = Desk::new().await;
    let eddie = desk.app.person("eddie", "editor").await;
    let posts = desk.collection("Posts", words()).await;
    let item = desk.live(&posts, json!({ "title": "News" })).await;
    let path = format!("/items/{}", id(&item));
    let one = format!(
        "/collections/posts/items/{}",
        item["slug"].as_str().unwrap()
    );
    desk.public(&one).await.expect(200);

    desk.owner
        .post(&format!("{path}/unpublish"), json!({}))
        .await
        .expect(200);
    desk.public(&one).await.expect(404);
    let form = json!({ "base": item["revision"], "client": "e1", "set": { "title": "News!" } });
    let saved = eddie.patch(&path, form).await.expect(200).json();
    assert_eq!(
        (&saved["status"], &saved["state"]),
        (&json!("draft"), &json!("draft"))
    );
    desk.public(&one).await.expect(404);
}

#[tokio::test]
async fn edits_of_a_live_item_wait_for_a_publish() {
    let desk = Desk::new().await;
    let cora = desk.app.person("cora", "contributor").await;
    let posts = desk.collection("Posts", words()).await;
    let item = desk.live(&posts, json!({ "title": "News" })).await;
    let path = format!("/items/{}", id(&item));
    let body = json!({ "base": item["revision"], "set": { "title": "Newer" }, "slug": "newer" });
    let saved = cora.patch(&path, body).await.expect(200).json();
    assert_eq!(saved["state"], "changed");
    assert_eq!(saved["live"]["slug"], "news");
    let seen = desk.public("/collections/posts/items/news").await;
    assert_eq!(seen.expect(200).json()["data"]["data"]["title"], "News");
    let publish = format!("{path}/publish");
    cora.post(&publish, json!({})).await.expect(403);
    let refused = desk.owner.post(&publish, json!({})).await.expect(409);
    assert_eq!(refused.json()["by"], json!(["cora"]));
    desk.owner.publish(&path).await.expect(200);
    desk.public("/collections/posts/items/newer")
        .await
        .expect(200);
    desk.public("/collections/posts/items/news")
        .await
        .expect(404);
}

#[tokio::test]
async fn nobody_approves_item_content_they_wrote() {
    let desk = Desk::new().await;
    let eddie = desk.app.person("eddie", "editor").await;
    let rita = desk.app.person("rita", "reviewer").await;
    let cora = desk.app.person("cora", "contributor").await;
    let posts = desk.collection("Posts", words()).await;
    let item = desk.draft(&posts, json!({ "title": "News" })).await;
    let path = format!("/items/{}", id(&item));
    let on = json!({ "requireApproval": true });
    desk.owner.put("/sites/s/policy", on).await.expect(200);

    let edit = json!({ "base": item["revision"], "set": { "body": "Written by Eddie" } });
    eddie.patch(&path, edit).await.expect(200);
    let approval = format!("{path}/approval");
    let act = |action: &str, revision: &Value| json!({ "action": action, "revision": revision });
    let revision = cora.get(&approval).await.expect(200).json()["revision"].clone();
    cora.post(&approval, act("submit", &revision))
        .await
        .expect(200);

    let waiting = rita.get("/sites/s/inbox").await.expect(200).json();
    assert_eq!(
        waiting["reviews"][0]["itemId"],
        json!(id(&item)),
        "{waiting}"
    );

    // She submitted it, but he wrote it.
    let seen = eddie.get(&approval).await.expect(200).json();
    assert_eq!(seen["can_approve"], false);
    assert_eq!(seen["conflict"], "edited");
    eddie
        .post(&approval, act("approve", &revision))
        .await
        .expect(403);
    eddie
        .post(&format!("{path}/publish"), json!({}))
        .await
        .expect(409);
    let bulk = json!({ "action": "publish", "ids": [id(&item)] });
    let bulk = eddie
        .post(&format!("/collections/{posts}/items/bulk"), bulk)
        .await
        .expect(200)
        .json();
    assert_eq!((&bulk["done"], &bulk["failed"]), (&json!(0), &json!(1)));

    // A request to publish it whole is no way around.
    let ask = json!({ "kind": "item.update", "targetId": id(&item), "change": { "status": "published" } });
    let asked = cora.post("/sites/s/reviews", ask).await.expect(201).json();
    let decide = json!({ "action": "approve", "digest": asked["digest"] });
    eddie
        .post(&format!("/reviews/{}", id(&asked)), decide)
        .await
        .expect(403);

    rita.post(&approval, act("approve", &revision))
        .await
        .expect(200);
    eddie.publish(&path).await.expect(200);
    desk.public("/collections/posts/items/news")
        .await
        .expect(200);
}

#[tokio::test]
async fn publishing_names_every_field_that_needs_attention() {
    let desk = Desk::new().await;
    let posts = desk
        .collection(
            "Posts",
            json!([
                { "name": "Mail", "key": "mail", "type": "email", "required": true },
                { "name": "Rank", "key": "rank", "type": "number", "options": { "max": 5 } },
                { "name": "Code", "key": "code", "type": "text", "options": { "unique": true } },
            ]),
        )
        .await;
    desk.live(
        &posts,
        json!({ "title": "First", "mail": "a@b.test", "code": "X1" }),
    )
    .await;
    let item = desk
        .draft(&posts, json!({ "mail": "nobody", "rank": 9, "code": "X1" }))
        .await;
    assert_eq!(item["state"], "draft", "a draft may be incomplete");
    let refused = desk
        .owner
        .post(&format!("/items/{}/publish", id(&item)), json!({}))
        .await
        .expect(422)
        .json();
    let mut found: Vec<_> = refused["problems"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p["field"].as_str().unwrap(), p["code"].as_str().unwrap()))
        .collect();
    found.sort_unstable();
    assert_eq!(
        found,
        [
            ("code", "duplicate"),
            ("mail", "format"),
            ("rank", "too_large"),
            ("title", "required")
        ]
    );
    assert_eq!(
        item["problems"], refused["problems"],
        "the draft says so too"
    );
}

#[tokio::test]
async fn the_table_searches_sorts_filters_and_pages() {
    let desk = Desk::new().await;
    let people = desk.collection("People", json!([])).await;
    let ann = desk.live(&people, json!({ "title": "Ann" })).await;
    let posts = desk
        .collection(
            "Posts",
            json!([
                { "name": "Body", "key": "body", "type": "longtext" },
                { "name": "Rank", "key": "rank", "type": "number" },
                { "name": "By", "key": "by", "type": "ref", "options": { "collection": "people" } },
            ]),
        )
        .await;
    for n in 1..=7 {
        let data =
            json!({ "title": format!("Post {n}"), "rank": n % 3, "body": "Long", "by": id(&ann) });
        match n % 2 {
            0 => desk.live(&posts, data).await,
            _ => desk.draft(&posts, data).await,
        };
    }
    let rows = |query: &str| {
        let path = format!("/collections/{posts}/rows?{query}");
        let owner = &desk.owner;
        async move { owner.get(&path).await }
    };
    let mut seen = Vec::new();
    let mut after = String::new();
    loop {
        let page = rows(&format!("sort=-rank&limit=3{after}"))
            .await
            .expect(200)
            .json();
        assert_eq!(page["total"], 7);
        seen.extend(
            page["rows"]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| (r["data"]["rank"].as_i64().unwrap(), id(r))),
        );
        match page["next"].as_str() {
            Some(next) => after = format!("&after={next}"),
            None => break,
        }
    }
    let ranks: Vec<_> = seen.iter().map(|(rank, _)| *rank).collect();
    assert_eq!(ranks, [2, 2, 1, 1, 1, 0, 0]);
    seen.sort_by(|a, b| a.1.cmp(&b.1));
    seen.dedup_by(|a, b| a.1 == b.1);
    assert_eq!(seen.len(), 7, "no row twice, none left out");

    let found = rows("q=post%205").await.expect(200).json();
    assert_eq!(each(&found["rows"], "title"), ["Post 5"]);
    let row = &found["rows"][0];
    assert_eq!(
        row["data"].get("body"),
        None,
        "long texts are not for a table"
    );
    assert_eq!(found["refs"][0]["title"], "Ann");
    assert_eq!(
        found["counts"],
        json!({
            "draft": 4, "live": 3, "published": 3, "changed": 0, "trashed": 0, "scheduled": 0, "approved": 0,
            "total": 7,
        })
    );
    let found = rows("state=published&sort=$title").await.expect(200).json();
    assert_eq!(
        each(&found["rows"], "title"),
        ["Post 2", "Post 4", "Post 6"]
    );
    let filter = "%5B%7B%22field%22%3A%22rank%22%2C%22op%22%3A%22gt%22%2C%22value%22%3A1%7D%5D";
    let found = rows(&format!("filter={filter}&sort=$title&fields=body"))
        .await
        .expect(200)
        .json();
    assert_eq!(each(&found["rows"], "title"), ["Post 2", "Post 5"]);
    assert_eq!(found["rows"][0]["data"], json!({ "body": "Long" }));
    for bad in ["sort=nope", "state=nope", "filter=%5B1%5D", "after=nope"] {
        let status = rows(bad).await.status.as_u16();
        assert!(status == 400 || status == 422, "{bad}: {status}");
    }
}

#[tokio::test]
async fn items_are_put_in_order_by_hand() {
    let desk = Desk::new().await;
    let cora = desk.app.person("cora", "contributor").await;
    let posts = desk.collection("Posts", json!([])).await;
    let mut ids = Vec::new();
    for title in ["A", "B", "C", "D"] {
        ids.push(id(&desk.live(&posts, json!({ "title": title })).await));
    }
    let order = || async {
        let path = format!("/collections/{posts}/rows?sort=$position");
        let got = desk.owner.get(&path).await.expect(200).json();
        each(&got["rows"], "title").concat()
    };
    assert_eq!(order().await, "ABCD");
    let path = format!("/collections/{posts}/items/order");
    let move_last = json!({ "ids": [ids[3]], "after": ids[0] });
    // The order shows on the site at once, so whoever only writes asks for it.
    let no = cora.put(&path, move_last.clone()).await.expect(409).json();
    assert_eq!(no["error"], "approval_required");
    assert_eq!(order().await, "ABCD");
    desk.owner.put(&path, move_last).await.expect(204);
    assert_eq!(order().await, "ADBC");
    desk.owner
        .put(&path, json!({ "ids": [ids[2], ids[1]] }))
        .await
        .expect(204);
    assert_eq!(order().await, "CBAD");
}

#[tokio::test]
async fn a_bulk_action_says_what_happened_to_each_item() {
    let desk = Desk::new().await;
    let cora = desk.app.person("cora", "contributor").await;
    let posts = desk
        .collection(
            "Posts",
            json!([{ "name": "Topic", "key": "topic", "type": "select",
                "options": { "options": [{ "value": "News" }, { "value": "Tips" }] } }]),
        )
        .await;
    let good = id(&desk.draft(&posts, json!({ "title": "Good" })).await);
    let bad = id(&desk.draft(&posts, json!({})).await);
    let path = format!("/collections/{posts}/items/bulk");
    let ask = |action: &str| json!({ "action": action, "ids": [good, bad] });

    let set = json!({ "action": "set", "ids": [good, bad], "set": { "topic": "Tips" } });
    let done = cora.post(&path, set).await.expect(200).json();
    assert_eq!(done["done"], 2);
    assert_eq!(desk.item(&bad).await["data"]["topic"], "Tips");
    let set = json!({ "action": "set", "ids": [good], "set": { "topic": 5 } });
    let refused = cora.post(&path, set).await.expect(200).json();
    assert_eq!(refused["results"][0]["error"]["field"], "topic");

    cora.post(&path, ask("publish")).await.expect(403);
    // Cora wrote some of it, and nobody was shown that.
    let done = desk.owner.post(&path, ask("publish")).await.expect(200);
    let error = &done.json()["results"][0]["error"];
    assert_eq!(
        (&error["error"], &error["by"]),
        (&json!("look_first"), &json!(["cora"]))
    );
    let shown = format!("/collections/{posts}/items/drafts");
    let shown = desk
        .owner
        .post(&shown, json!({ "ids": [good, bad] }))
        .await
        .expect(200)
        .json();
    let chosen = shown["chosen"].as_array().unwrap();
    assert_eq!(chosen[0]["waiting"][0]["name"], "cora", "{shown}");
    let mut publish = ask("publish");
    for one in chosen {
        publish["seen"][one["id"].as_str().unwrap()] = one["seen"].clone();
    }
    let done = desk.owner.post(&path, publish).await.expect(200);
    let done = done.json();
    assert_eq!((&done["done"], &done["failed"]), (&json!(1), &json!(1)));
    assert_eq!(done["results"][0], json!({ "id": good, "ok": true }));
    assert_eq!(done["results"][1]["error"]["field"], "title");
    desk.public("/collections/posts/items/good")
        .await
        .expect(200);

    let done = desk.owner.post(&path, ask("trash")).await.expect(200);
    assert_eq!(done.json()["done"], 2);
    desk.public("/collections/posts/items/good")
        .await
        .expect(404);
    let bin = format!("/collections/{posts}/rows?state=trashed");
    assert_eq!(desk.owner.get(&bin).await.json()["total"], 2);
    let done = desk.owner.post(&path, ask("restore")).await.expect(200);
    assert_eq!(done.json()["done"], 2);
    assert_eq!(desk.item(&good).await["state"], "draft");
    desk.owner
        .post(&path, json!({ "action": "publish", "ids": [] }))
        .await
        .expect(422);
}

#[tokio::test]
async fn a_bulk_change_adds_to_lists_and_takes_out_of_them() {
    let desk = Desk::new().await;
    let tags = desk.collection("Tags", json!([])).await;
    let mut tag = BTreeMap::new();
    for name in ["Winter", "Quick", "Slow"] {
        let made = desk.draft(&tags, json!({ "title": name })).await;
        tag.insert(name, id(&made));
    }
    let of = |names: &[&str]| json!(names.iter().map(|n| &tag[n]).collect::<Vec<_>>());
    let posts = desk
        .collection(
            "Posts",
            json!([
                { "name": "Tags", "key": "tags", "type": "multiref", "options": { "collection": "tags" } },
                { "name": "Topic", "key": "topic", "type": "text" },
            ]),
        )
        .await;
    let one = id(&desk
        .draft(
            &posts,
            json!({ "title": "One", "tags": of(&["Winter", "Quick"]) }),
        )
        .await);
    let two = id(&desk
        .draft(&posts, json!({ "title": "Two", "tags": of(&["Slow"]) }))
        .await);
    let none = id(&desk.draft(&posts, json!({ "title": "Three" })).await);
    let path = format!("/collections/{posts}/items/bulk");
    let ask = |what: &str, key: &str, value: Value| json!({ "action": "set", "ids": [one, two, none], what: { key: value } });

    let done = desk.owner.post(&path, ask("add", "tags", of(&["Slow"])));
    assert_eq!(done.await.expect(200).json()["done"], 3);
    let now = async |item: &str| desk.item(item).await["data"]["tags"].clone();
    assert_eq!(now(&one).await, of(&["Winter", "Quick", "Slow"]));
    assert_eq!(now(&two).await, of(&["Slow"]), "never twice");
    assert_eq!(now(&none).await, of(&["Slow"]));

    let done = desk
        .owner
        .post(&path, ask("remove", "tags", of(&["Slow", "Quick"])));
    assert_eq!(done.await.expect(200).json()["done"], 3);
    assert_eq!(now(&one).await, of(&["Winter"]));
    assert_eq!(now(&two).await, Value::Null, "an empty list is no value");

    // What is no list has nothing to add to.
    let refused = desk
        .owner
        .post(&path, ask("add", "topic", json!(["Boats"])))
        .await
        .expect(200)
        .json();
    assert_eq!(refused["failed"], 3);
    assert_eq!(refused["results"][0]["error"]["field"], "topic");
    let both = json!({ "action": "set", "ids": [one], "add": { "tags": [] }, "unset": ["tags"] });
    desk.owner.post(&path, both).await.expect(422);
    let elsewhere = json!({ "action": "trash", "ids": [one], "add": { "tags": [] } });
    desk.owner.post(&path, elsewhere).await.expect(422);
}

#[tokio::test]
async fn a_bulk_change_can_be_taken_back_item_by_item() {
    let desk = Desk::new().await;
    let posts = desk
        .collection(
            "Posts",
            json!([{ "name": "Topic", "key": "topic", "type": "text" }]),
        )
        .await;
    let one = id(&desk
        .draft(&posts, json!({ "title": "One", "topic": "Boats" }))
        .await);
    let same = id(&desk
        .draft(&posts, json!({ "title": "Two", "topic": "Tides" }))
        .await);
    let bulk = json!({ "action": "set", "ids": [one, same], "set": { "topic": "Tides" } });
    let path = format!("/collections/{posts}/items/bulk");
    desk.owner.post(&path, bulk).await.expect(200);
    assert_eq!(desk.item(&one).await["data"]["topic"], "Tides");

    let versions = async |item: &str| {
        let path = format!("/sites/s/items/{item}/versions");
        desk.owner.get(&path).await.json()["versions"].clone()
    };
    let kept = versions(&one).await;
    assert_eq!(kept.as_array().unwrap().len(), 1, "{kept}");
    assert_eq!(kept[0]["name"], "Before a bulk change");
    assert_eq!(versions(&same).await, json!([]), "nothing changed in it");

    let version = kept[0]["id"].as_str().unwrap();
    let base = desk.item(&one).await["revision"].clone();
    let back = json!({ "base": base, "client": "a-tab-of-a-test" });
    let restore = format!("/sites/s/items/{one}/versions/{version}/restore");
    desk.owner.post(&restore, back).await.expect(200);
    assert_eq!(desk.item(&one).await["data"]["topic"], "Boats");
}

#[tokio::test]
async fn an_item_others_point_at_is_not_deleted_by_accident() {
    let desk = Desk::new().await;
    let people = desk.collection("People", json!([])).await;
    let ann = desk.live(&people, json!({ "title": "Ann" })).await;
    let bo = desk.draft(&people, json!({ "title": "Bo" })).await;
    let posts = desk
        .collection(
            "Posts",
            json!([
                { "name": "By", "key": "by", "type": "ref", "options": { "collection": "people" } },
                { "name": "With", "key": "with", "type": "multiref", "options": { "collection": "people" } },
            ]),
        )
        .await;
    let data = json!({ "title": "News", "by": id(&ann), "with": [id(&ann), id(&bo)] });
    let post = desk.draft(&posts, data).await;
    let mut names = each(&post["refs"], "title");
    names.sort_unstable();
    assert_eq!(names, ["Ann", "Bo"]);

    // A reference to nothing, or to something else, is refused.
    let path = format!("/items/{}", id(&post));
    let base = post["revision"].clone();
    for wrong in [id(&post), "01HZZZZZZZZZZZZZZZZZZZZZZZ".into()] {
        let set = json!({ "base": base, "set": { "by": wrong } });
        let refused = desk.owner.patch(&path, set).await.expect(422).json();
        assert_eq!(refused["field"], "by");
    }

    let gone = format!("/items/{}", id(&ann));
    let refused = desk.owner.delete(&gone).await.expect(409).json();
    assert_eq!(refused["error"], "referenced");
    assert_eq!(refused["referrers"][0]["title"], "News");
    let used = desk.owner.get(&format!("{gone}/references")).await.json();
    assert_eq!(used["referrers"], refused["referrers"]);
    desk.owner
        .delete(&format!("{gone}?detach=true"))
        .await
        .expect(204);
    let post = desk.item(&id(&post)).await;
    assert_eq!(post["data"].get("by"), None);
    assert_eq!(post["data"]["with"], json!([id(&bo)]));
}

#[tokio::test]
async fn items_to_point_at_are_found_by_name() {
    let desk = Desk::new().await;
    let viewer = desk.app.person("vic", "viewer").await;
    let people = desk.collection("People", json!([])).await;
    let mut ids = Vec::new();
    for name in ["Zoë Ann", "Bob", "Ann Lee"] {
        ids.push(id(&desk.draft(&people, json!({ "title": name })).await));
    }
    let get = |query: String| {
        let (viewer, path) = (&viewer, format!("/sites/s/items?{query}"));
        async move { viewer.get(&path).await }
    };
    let found = get("collection=people&q=ann".into())
        .await
        .expect(200)
        .json();
    assert_eq!(each(&found["items"], "title"), ["Ann Lee", "Zoë Ann"]);
    assert_eq!(found["items"][0]["state"], "draft");
    let first = get("collection=people&limit=2".into()).await.json();
    assert_eq!(each(&first["items"], "title"), ["Ann Lee", "Bob"]);
    let next = first["next"].as_str().unwrap();
    let rest = get(format!("collection=people&limit=2&after={next}"))
        .await
        .json();
    assert_eq!(each(&rest["items"], "title"), ["Zoë Ann"]);
    let named = get(format!("ids={},{}", ids[1], ids[0])).await.json();
    let mut names = each(&named["items"], "title");
    names.sort_unstable();
    assert_eq!(names, ["Bob", "Zoë Ann"]);
    get("collection=nope".into()).await.expect(422);
}

#[tokio::test]
async fn an_item_made_live_at_once_has_that_version_in_its_history() {
    let desk = Desk::new().await;
    let posts = desk.collection("Posts", words()).await;
    let made = json!({ "data": { "title": "One", "body": "First" }, "status": "published" });
    let made = desk
        .owner
        .post(&format!("/collections/{posts}/items"), made)
        .await;
    let history = format!("/sites/s/items/{}/versions", id(&made.expect(201).json()));
    let list = desk.owner.get(&history).await.expect(200).json();
    assert_eq!(list["versions"].as_array().unwrap().len(), 1, "{list}");
}

#[tokio::test]
async fn an_item_has_the_history_schedule_comments_and_presence_of_a_page() {
    let desk = Desk::new().await;
    let eddie = desk.app.person("eddie", "editor").await;
    let posts = desk.collection("Posts", words()).await;
    let item = desk
        .draft(&posts, json!({ "title": "One", "body": "First" }))
        .await;
    let me = id(&item);
    let path = format!("/items/{me}");
    let history = format!("/sites/s/items/{me}");

    let kept = json!({ "name": "Before the rewrite" });
    let kept = desk
        .owner
        .post(&format!("{history}/versions"), kept)
        .await
        .expect(201)
        .json();
    let set = json!({ "base": item["revision"], "client": "t", "set": { "body": "Second" } });
    let edited = eddie.patch(&path, set).await.expect(200).json();
    let list = desk
        .owner
        .get(&format!("{history}/versions"))
        .await
        .expect(200)
        .json();
    assert_eq!(list["versions"][0]["name"], "Before the rewrite", "{list}");
    let changes = desk
        .owner
        .get(&format!("{history}/changes"))
        .await
        .expect(200)
        .json();
    assert_eq!(changes["changes"][0]["item_id"], json!(me), "{changes}");
    let back = json!({ "base": edited["revision"], "client": "t" });
    let restored = format!("{history}/versions/{}/restore", id(&kept));
    let hook = json!({ "url": "https://hooks.test/", "events": ["item.updated"] });
    desk.owner.post("/webhooks", hook).await.expect(201);
    let sent = async || {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM webhook_deliveries")
            .fetch_one(&desk.app.pool)
            .await
            .unwrap()
    };
    desk.owner.post(&restored, back).await.expect(200);
    assert_eq!(desk.item(&me).await["data"]["body"], "First");
    assert_eq!(sent().await, 1);
    let again = json!({ "client": "t" });
    desk.owner.post(&restored, again).await.expect(200);
    assert_eq!(sent().await, 1, "nothing changed");
    // A page's routes do not reach an item, nor the other way round.
    desk.owner
        .get(&format!("/sites/s/pages/{me}/versions"))
        .await
        .expect(404);

    let thread = json!({ "body": "Is this right?", "nodeId": "body" });
    let thread = eddie.post(&format!("{path}/comments"), thread).await;
    assert_eq!(thread.status.as_u16(), 200, "{}", thread.text);
    let inbox = desk.owner.get("/sites/s/inbox").await.expect(200);
    assert!(inbox.text.contains(&me), "{}", inbox.text);

    let approval = desk.owner.get(&format!("{path}/approval")).await.json();
    let later = json!({ "publish_at": "2099-01-01T12:30:00Z", "revision": approval["revision"] });
    desk.owner
        .post(&format!("{path}/schedule"), later)
        .await
        .expect(200);
    let rows = format!("/collections/{posts}/rows");
    let rows = desk.owner.get(&rows).await.expect(200).json();
    assert_eq!(rows["rows"][0]["scheduled_for"], "2099-01-01T12:30:00.000Z");
    let calendar =
        "/dashboard/calendar?site=01HSTVD10AAAAAAAAAAAAAAAAA&start=4070908800000&end=4073587200000";
    let calendar = desk.owner.get(calendar).await.expect(200).json();
    assert_eq!(calendar["schedules"][0]["kind"], "item");
    assert_eq!(calendar["schedules"][0]["collectionId"], json!(posts));
    // An edit by somebody else stays out of it, as with a page.
    let cora = desk.app.person("cora", "contributor").await;
    let now = desk.item(&me).await;
    let set = json!({ "base": now["revision"], "client": "t", "set": { "body": "Third" } });
    cora.patch(&path, set).await.expect(200);
    let after = desk
        .owner
        .get(&format!("{path}/schedule"))
        .await
        .expect(200);
    assert_eq!(after.json()["current"], false, "{}", after.text);

    eddie
        .get(&format!("{path}/presence?client=e1"))
        .await
        .expect(200);
    let seen = desk
        .owner
        .get(&format!("{path}/presence?client=o1"))
        .await
        .expect(200)
        .json();
    assert_eq!(seen["people"][0]["name"], "eddie");
    assert_eq!(seen["editedBy"]["name"], "cora");

    let copy = desk
        .owner
        .post(&format!("{path}/duplicate"), json!({}))
        .await
        .expect(201)
        .json();
    assert_eq!(
        (&copy["slug"], &copy["state"]),
        (&json!("one-copy"), &json!("draft"))
    );
}

#[tokio::test]
async fn an_item_goes_through_the_trash_before_it_is_gone() {
    let desk = Desk::new().await;
    let eddie = desk.app.person("eddie", "editor").await;
    let posts = desk.collection("Posts", json!([])).await;
    let item = desk.live(&posts, json!({ "title": "News" })).await;
    let path = format!("/items/{}", id(&item));
    desk.owner
        .delete(&format!("{path}/permanent"))
        .await
        .expect(404);
    eddie.delete(&path).await.expect(204);
    desk.owner.get(&path).await.expect(404);
    desk.public("/collections/posts/items/news")
        .await
        .expect(404);
    let edit = json!({ "base": 1, "set": { "title": "x" } });
    eddie.patch(&path, edit).await.expect(404);
    eddie
        .post(&format!("{path}/restore"), json!({}))
        .await
        .expect(200);
    assert_eq!(desk.item(&id(&item)).await["state"], "draft");
    eddie.delete(&path).await.expect(204);
    eddie.delete(&format!("{path}/permanent")).await.expect(403);
    desk.owner
        .delete(&format!("{path}/permanent"))
        .await
        .expect(204);
    let events = desk.app.events("item.%").await;
    assert_eq!(
        events,
        [
            "item.create",
            "item.publish",
            "item.trash",
            "item.restore",
            "item.trash",
            "item.delete"
        ]
    );
}

#[tokio::test]
async fn viewers_and_reviewers_change_no_item() {
    let desk = Desk::new().await;
    let posts = desk.collection("Posts", json!([])).await;
    let item = id(&desk.draft(&posts, json!({ "title": "News" })).await);
    for role in ["viewer", "reviewer"] {
        let person = desk.app.person(role, role).await;
        for (method, path, body) in [
            (
                Method::POST,
                format!("/collections/{posts}/items"),
                json!({ "data": {} }),
            ),
            (
                Method::PATCH,
                format!("/items/{item}"),
                json!({ "set": { "title": "x" } }),
            ),
            (Method::DELETE, format!("/items/{item}"), Value::Null),
            (Method::POST, format!("/items/{item}/publish"), json!({})),
            (Method::POST, format!("/items/{item}/duplicate"), json!({})),
            (Method::POST, format!("/items/{item}/restore"), json!({})),
            (
                Method::PUT,
                format!("/collections/{posts}/items/order"),
                json!({ "ids": [item] }),
            ),
            (
                Method::POST,
                format!("/collections/{posts}/items/bulk"),
                json!({ "action": "set", "ids": [item], "set": { "title": "x" } }),
            ),
        ] {
            let status = person.call(method.clone(), &path, body).await.status;
            assert_eq!(status.as_u16(), 403, "{role} {method} {path}");
        }
        person.get(&format!("/items/{item}")).await.expect(200);
    }
    assert_eq!(desk.item(&item).await["data"]["title"], "News");
}

#[tokio::test]
async fn a_review_holds_until_its_version_is_live_and_no_longer() {
    let desk = Desk::new().await;
    let eddie = desk.app.person("eddie", "editor").await;
    let rita = desk.app.person("rita", "reviewer").await;
    let cora = desk.app.person("cora", "contributor").await;
    let posts = desk.collection("Posts", words()).await;
    let item = desk.live(&posts, json!({ "title": "Rye crackers" })).await;
    let path = format!("/items/{}", id(&item));
    let approval = format!("{path}/approval");
    let publish = format!("{path}/publish");
    let set = |text: &str| json!({ "set": { "body": text } });

    // A contributor asks for a look at one version.
    cora.patch(&path, set("With seeds")).await.expect(200);
    let revision = cora.get(&approval).await.expect(200).json()["revision"].clone();
    let act = |action: &str| json!({ "action": action, "revision": revision });
    cora.post(&approval, act("submit")).await.expect(200);
    eddie.post(&publish, Value::Null).await.expect(409);
    let whole = json!({ "data": { "title": "Rye crackers", "body": "Not reviewed" } });
    eddie.patch(&path, whole).await.expect(409);
    rita.post(&approval, act("approve")).await.expect(200);
    eddie.publish(&path).await.expect(200);

    // A typo after that needs nobody else.
    eddie.patch(&path, set("With seeds.")).await.expect(200);
    let now = eddie.get(&approval).await.expect(200).json();
    assert_eq!(now["status"], "unenrolled");
    assert_eq!(now["history"].as_array().unwrap().len(), 2, "{now}");
    eddie.post(&publish, Value::Null).await.expect(200);
    assert_eq!(
        desk.item(&id(&item)).await["live"]["data"]["body"],
        "With seeds."
    );
}

#[tokio::test]
async fn a_schedule_holds_what_its_planner_saw() {
    let desk = Desk::new().await;
    let eddie = desk.app.person("eddie", "editor").await;
    let cora = desk.app.person("cora", "contributor").await;
    let posts = desk.collection("Posts", words()).await;
    let item = desk.draft(&posts, json!({ "title": "Spring" })).await;
    let path = format!("/items/{}", id(&item));
    let plan = format!("{path}/schedule");
    let at = "2099-01-01T12:30:00.000Z";
    let schedule = || async {
        let now = eddie.get(&format!("{path}/approval")).await.json();
        let seen = eddie.seen(&path).await;
        let later = json!({ "publish_at": at, "revision": now["revision"], "seen": seen });
        eddie.post(&plan, later).await.expect(200);
    };
    let set = |text: &str| json!({ "set": { "body": text } });
    let current = || async {
        let now = desk.owner.get(&plan).await.expect(200).json();
        assert_eq!(now["status"], "pending");
        assert_eq!(now["publish_at"], at);
        now["current"].clone()
    };
    let due = gesso_db::now_ms() + 100 * 366 * 24 * 3600 * 1000;
    let online = || async {
        crate::publish::schedule::fire_due(&desk.app.state, due)
            .await
            .unwrap();
        desk.item(&id(&item)).await["live"]["data"]["body"].clone()
    };

    eddie.patch(&path, set("As it was")).await.expect(200);
    schedule().await;
    assert_eq!(current().await, true);
    let standing = || async { desk.item(&id(&item)).await["standing"].clone() };
    assert_eq!(standing().await.get("olderPlan"), None);
    // Whoever writes, it waits until somebody schedules again.
    eddie.patch(&path, set("Half a sen")).await.expect(200);
    assert_eq!(current().await, false);
    assert_eq!(standing().await["olderPlan"], true);
    eddie.patch(&path, set("As it was")).await.expect(200);
    assert_eq!(current().await, true, "it says the same again");
    cora.patch(&path, set("Not seen yet")).await.expect(200);
    eddie.patch(&path, set("Not seen yet.")).await.expect(200);
    assert_eq!(current().await, false);
    assert_eq!(online().await, "As it was");
    assert_eq!(desk.item(&id(&item)).await["data"]["body"], "Not seen yet.");

    // Planned again, with what Cora wrote.
    schedule().await;
    assert_eq!(current().await, true);
    assert_eq!(online().await, "Not seen yet.");
}

#[tokio::test]
async fn a_publication_date_can_be_chosen_and_corrected() {
    let desk = Desk::new().await;
    let posts = desk.collection("Posts", json!([])).await;
    let old = desk.live(&posts, json!({ "title": "Old" })).await;
    let new = desk.live(&posts, json!({ "title": "New" })).await;
    let path = format!("/items/{}", id(&old));
    let order = || async {
        let got = desk
            .public("/collections/posts/items?sort=-publishedAt")
            .await;
        each(&got.expect(200).json()["data"], "slug").join(" ")
    };
    let choose = |date: Value, base: &Value| json!({ "seo": { "published_at": date }, "base": base, "client": "tab" });

    // Only a draft until it is published, like everything else.
    let date = choose(json!("2019-05-04T09:30:00Z"), &old["revision"]);
    desk.owner.patch(&path, date).await.expect(200);
    let first = |item: &Value| item["live"]["first_published_at"].as_i64().unwrap();
    let draft = desk.item(&id(&old)).await;
    assert_eq!(
        (draft["state"].as_str(), first(&draft)),
        (Some("changed"), first(&old))
    );
    let publish = format!("{path}/publish");
    desk.owner.post(&publish, json!({})).await.expect(200);
    assert_eq!(first(&desk.item(&id(&old)).await), 1_556_962_200_000);
    assert_eq!(order().await, "new old");

    // Publishing again leaves the date, and a copy starts without it.
    desk.owner.post(&publish, json!({})).await.expect(200);
    assert_eq!(first(&desk.item(&id(&old)).await), 1_556_962_200_000);
    let copy = desk
        .owner
        .post(&format!("{path}/duplicate"), json!({}))
        .await;
    assert_eq!(copy.expect(201).json()["seo"], json!({}));

    // Who may not publish may not reorder the blog either, but can go on writing.
    let author = desk.app.person("ada", "contributor").await;
    let path = format!("/items/{}", id(&new));
    let date = choose(json!("2019-05-04T09:30:00Z"), &new["revision"]);
    author.patch(&path, date.clone()).await.expect(422);
    let mut made = json!({ "data": { "title": "Mine" }, "seo": date["seo"] });
    let create = format!("/collections/{posts}/items");
    author.post(&create, made.clone()).await.expect(422);
    made["seo"] = json!({ "title": "For search" });
    author.post(&create, made).await.expect(201);
}

/// A publication date that is still to come turns publishing into a plan, by
/// whichever way it is published.
#[tokio::test]
async fn an_item_goes_online_on_the_day_it_names() {
    let desk = Desk::new().await;
    let posts = desk.collection("Posts", json!([])).await;
    let day = "2999-05-07T07:00:00Z";
    let seo = json!({ "published_at": day });
    let made = json!({ "data": { "title": "Made" }, "seo": seo, "status": "published" });
    let create = format!("/collections/{posts}/items");
    let made = desk.owner.post(&create, made).await.expect(201).json();
    let plan = json!({ "public": false, "pending": "planned",
        "goesLiveAt": "2999-05-07T07:00:00.000Z", "review": null });
    assert_eq!(desk.item(&id(&made)).await["standing"], plan);

    let live = desk.live(&posts, json!({ "title": "Live" })).await;
    let path = format!("/items/{}", id(&live));
    let change = json!({ "seo": seo, "set": { "title": "New" } });
    desk.owner.patch(&path, change).await.expect(200);
    let done = desk.owner.post(&format!("{path}/publish"), json!({})).await;
    let done = done.expect(200).json();
    assert_eq!(done["standing"]["public"], true, "{done}");
    assert_eq!(done["standing"]["pending"], "planned", "{done}");
    assert_eq!(done["canPutBack"], false, "nothing went online");
    let shown = desk.public("/collections/posts/items").await.expect(200);
    assert_eq!(each(&shown.json()["data"], "slug"), ["live"]);
    assert_eq!(shown.json()["data"][0]["data"]["title"], "Live");

    // Another day is an edit like any other: the plan keeps what it has, until
    // somebody schedules again. That is never before the new day.
    let later = json!({ "seo": { "published_at": "2999-06-01T07:00:00Z" } });
    desk.owner.patch(&path, later).await.expect(200);
    let now = desk.item(&id(&live)).await["standing"].clone();
    assert_eq!(now["goesLiveAt"], "2999-05-07T07:00:00.000Z");
    assert_eq!(now["olderPlan"], true);
    let review = desk.owner.get(&format!("{path}/approval")).await;
    let revision = review.expect(200).json()["revision"].clone();
    let early = json!({ "revision": revision, "publish_at": "2999-05-08T07:00:00Z" });
    let planned = desk.owner.post(&format!("{path}/schedule"), early).await;
    let planned = planned.expect(200).json();
    assert_eq!(planned["publish_at"], "2999-06-01T07:00:00.000Z");
}

/// Hundreds of items change at once. Somebody who saves meanwhile does not
/// wait for all of them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_change_to_many_items_lets_others_write_in_between() {
    let dir = tempfile::tempdir().unwrap();
    let app = App::on_disk(dir.path(), |_| {}).await;
    let owner = app.person("ada", "owner").await;
    let page = format!("/pages/{}", app.page("mine").await);
    let made = json!({ "name": "Posts" });
    let made = owner.post("/sites/s/collections", made).await.expect(201);
    let path = format!("/collections/{}", id(&made.json()));
    let cover = json!({ "name": "Cover", "key": "cover", "type": "image" });
    let made_field = owner.post(&format!("{path}/fields"), cover).await;
    made_field.expect(201);
    let (old, new) = (id(&owner.upload(1).await), id(&owner.upload(2).await));
    let mut tx = gesso_db::begin_immediate(&app.pool).await.unwrap();
    let mut ids = Vec::new();
    for n in 0..800 {
        let data = json!({ "title": "One", "cover": old });
        let item = Item {
            id: new_id(),
            collection_id: id(&made.json()),
            slug: format!("p{n}"),
            data: data.as_object().unwrap().clone(),
            ..Item::default()
        };
        ids.push(item.id.clone());
        gesso_db::items::create_in(&mut tx, item).await.unwrap();
    }
    tx.commit().await.unwrap();

    let publish = json!({ "action": "publish", "ids": ids[..200] });
    let replace = json!({ "replacementId": new });
    for (path, body, (key, value), changed) in [
        (
            format!("{path}/items/bulk"),
            publish,
            ("done", 200),
            "published_at IS NOT NULL".to_owned(),
        ),
        (
            format!("/media/{old}/replace"),
            replace,
            ("itemsUpdated", 800),
            format!("instr(data_json, '{new}') > 0"),
        ),
    ] {
        let sql = format!("SELECT count(*) FROM items WHERE {changed}");
        let count = async || -> i64 {
            let count = sqlx::query_scalar(sqlx::AssertSqlSafe(sql.clone()));
            count.fetch_one(&app.pool).await.unwrap()
        };
        let others = async {
            let mut most = 0;
            for n in 0.. {
                let before = count().await;
                let title = json!({ "title": format!("Mine {n}") });
                owner.patch(&page, title).await.expect(200);
                let after = count().await;
                most = most.max(after - before);
                if after == value {
                    break;
                }
            }
            most
        };
        let (done, most) = tokio::join!(owner.post(&path, body), others);
        assert_eq!(done.expect(200).json()[key], value);
        assert!(
            most < value * 3 / 4,
            "{path}: {most} items went ahead of one person"
        );
    }
}

/// The values of a field go in pieces before the field does. Others write in
/// between, whoever asked for it can leave, and every piece asks for permission.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn deleting_a_field_with_many_values_lets_others_write_in_between() {
    const MANY: i64 = 2000;
    let dir = tempfile::tempdir().unwrap();
    let app = App::on_disk(dir.path(), |_| {}).await;
    let owner = Arc::new(app.person("ada", "owner").await);
    let eddie = app.person("eddie", "editor").await;
    let page = format!("/pages/{}", app.page("mine").await);
    let made = json!({ "name": "Posts" });
    let made = owner.post("/sites/s/collections", made).await.expect(201);
    let collection = id(&made.json());
    let path = format!("/collections/{collection}");
    let mut fields = Vec::new();
    for key in ["body", "note", "more", "last"] {
        let field = json!({ "name": key, "key": key, "type": "longtext" });
        let made = owner.post(&format!("{path}/fields"), field).await;
        fields.push(format!("/fields/{}", id(&made.expect(201).json())));
    }
    let mut tx = gesso_db::begin_immediate(&app.pool).await.unwrap();
    let long = "word ".repeat(200);
    let data = json!({ "title": "One", "body": long, "note": long, "more": "x", "last": long });
    for n in 0..MANY {
        let item = Item {
            id: new_id(),
            collection_id: collection.clone(),
            slug: format!("p{n}"),
            data: data.as_object().unwrap().clone(),
            ..Item::default()
        };
        gesso_db::items::create_in(&mut tx, item).await.unwrap();
    }
    // Some are live, some in the trash.
    for sql in [
        "UPDATE items SET published_slug = slug, published_data_json = data_json,
             published_seo_json = '{}', published_at = 1, first_published_at = 1
         WHERE rowid % 2 = 0",
        "UPDATE items SET deleted_at = 1 WHERE rowid % 5 = 1",
    ] {
        sqlx::query(sql).execute(&mut *tx).await.unwrap();
    }
    tx.commit().await.unwrap();
    let with = async |key: &str| -> i64 {
        sqlx::query_scalar(
            "SELECT count(*) FROM items WHERE data_json -> ?1 IS NOT NULL
                 OR published_data_json -> ?1 IS NOT NULL",
        )
        .bind(key)
        .fetch_one(&app.pool)
        .await
        .unwrap()
    };
    let begun = async |key: &str| {
        while with(key).await == MANY {
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
        }
    };

    // Whoever asked leaves, and somebody else saves again and again.
    let request = tokio::spawn({
        let (owner, field) = (Arc::clone(&owner), fields[0].clone());
        async move { owner.delete(&field).await.status }
    });
    begun("body").await;
    request.abort();
    let mut most = MANY - with("body").await;
    loop {
        let before = with("body").await;
        let title = json!({ "title": format!("Mine {before}") });
        eddie.patch(&page, title).await.expect(200);
        let after = with("body").await;
        most = most.max(before - after);
        if after == 0 {
            break;
        }
    }
    assert!(most < MANY * 3 / 4, "{most} items went ahead of one person");
    let gone = async |field: &str| {
        owner.get(&path).await.json()["fields"]
            .as_array()
            .unwrap()
            .iter()
            .all(|f| !field.ends_with(f["id"].as_str().unwrap()))
    };
    while !gone(&fields[0]).await {
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    // All pieces are one row of the log, with the day it began.
    let log = async || app.audit("field.delet%").await;
    let row = |event: &str, who: &str, detail: String| {
        (event.to_owned(), Some(who.to_owned()), Some(detail))
    };
    assert_eq!(log().await, [row("field.delete", "ada", "body".into())]);
    let pieces = "SELECT count(*) FROM audit_log WHERE event = 'field.delete' AND since <= at";
    let pieces = sqlx::query_scalar::<_, i64>(pieces);
    assert_eq!(pieces.fetch_one(&app.pool).await.unwrap(), 1);

    // From here on something happens after the first piece, however fast the
    // machine is: nobody can write until both stand in line, one behind the other.
    let hold = async || gesso_db::begin_immediate(&app.pool).await.unwrap();
    let in_line = || tokio::time::sleep(std::time::Duration::from_millis(250));

    // Somebody is signed out in the middle: the log says what is gone, and so
    // does the answer.
    let bob = Arc::new(app.person("bob", "owner").await);
    let line = hold().await;
    let request = tokio::spawn({
        let (bob, field) = (Arc::clone(&bob), fields[3].clone());
        async move { bob.delete(&field).await }
    });
    in_line().await;
    let out = tokio::spawn({
        let pool = app.pool.clone();
        async move {
            let mut tx = gesso_db::begin_immediate(&pool).await.unwrap();
            let sql = "DELETE FROM sessions
                       WHERE user_id = (SELECT id FROM users WHERE name = 'bob')";
            sqlx::query(sql).execute(&mut *tx).await.unwrap();
            tx.commit().await.unwrap();
        }
    });
    in_line().await;
    line.commit().await.unwrap();
    out.await.unwrap();
    let refused = request.await.unwrap().expect(409).json();
    let left = with("last").await;
    assert!(0 < left && left < MANY, "{left}");
    assert_eq!(refused["error"], "half_done");
    assert_eq!(refused["items"], MANY - left);
    let said = refused["message"].as_str().unwrap();
    let why = format!(
        "Sign in again to continue. The values of {} items ",
        MANY - left
    );
    assert!(said.starts_with(&why), "{said}");
    let detail = format!("last, {} items", MANY - left);
    assert_eq!(log().await[1..], [row("field.deleting", "bob", detail)]);
    assert!(!gone(&fields[3]).await);

    // Approval is asked for from now on: the rest stays as it is.
    let line = hold().await;
    let request = tokio::spawn({
        let (owner, field) = (Arc::clone(&owner), fields[1].clone());
        async move { owner.delete(&field).await }
    });
    in_line().await;
    let on = tokio::spawn({
        let owner = Arc::clone(&owner);
        let on = json!({ "requireApproval": true });
        async move { owner.put("/sites/s/policy", on).await }
    });
    in_line().await;
    line.commit().await.unwrap();
    on.await.unwrap().expect(200);
    let refused = request.await.unwrap().expect(409).json();
    assert_eq!(refused["error"], "half_done");
    let left = with("note").await;
    assert!(0 < left && left < MANY, "{left}");
    assert!(!gone(&fields[1]).await);
    let detail = format!("note, {} items", MANY - left);
    assert_eq!(log().await[2..], [row("field.deleting", "ada", detail)]);
    // Refused before the first piece.
    let refused = owner.delete(&fields[2]).await.expect(409).json();
    assert_eq!(refused["error"], "approval_required");
    assert_eq!(with("more").await, MANY);
    assert_eq!(log().await.len(), 3);

    // With a reason it goes to its end. The log has the reason once, from the
    // first piece on.
    let request = tokio::spawn({
        let (owner, field) = (Arc::clone(&owner), fields[2].clone());
        let reason = [("x-gesso-approval-bypass", "Moving")];
        async move {
            let gone = owner.call_with(Method::DELETE, &field, Value::Null, &reason);
            gone.await.status
        }
    });
    begun("more").await;
    let reason = async || app.audit("approval.bypass").await;
    let said = [row("approval.bypass", "ada", "field.delete: Moving".into())];
    assert_eq!(reason().await, said);
    assert_eq!(request.await.unwrap(), 204);
    assert_eq!(reason().await, said);
    assert_eq!(
        log().await[3..],
        [row("field.delete", "ada", "more".into())]
    );
    assert_eq!(with("more").await, 0);

    // The site is closed to changes on the way: the rest stays, and the answer
    // says why.
    let before = with("note").await;
    let line = hold().await;
    let request = tokio::spawn({
        let (owner, field) = (Arc::clone(&owner), fields[1].clone());
        let reason = [("x-gesso-approval-bypass", "Moving")];
        async move {
            let gone = owner.call_with(Method::DELETE, &field, Value::Null, &reason);
            gone.await
        }
    });
    in_line().await;
    let on = tokio::spawn({
        let owner = Arc::clone(&owner);
        let on = json!({ "readOnly": true, "offline": false });
        async move { owner.put("/switch", on).await }
    });
    in_line().await;
    line.commit().await.unwrap();
    on.await.unwrap().expect(200);
    let closed = with("note").await;
    let refused = request.await.unwrap().expect(409).json();
    assert_eq!(with("note").await, closed, "nothing after the switch");
    assert_eq!(refused["error"], "half_done");
    let said = refused["message"].as_str().unwrap();
    assert!(
        said.starts_with("Nothing can be changed right now"),
        "{said}"
    );
    assert!(0 < closed && closed < before, "{closed}");
}

/// On a slow disk the answer comes while there is still time for one, and says
/// what is done. Whoever asked goes on with the rest.
#[tokio::test]
async fn a_change_to_many_answers_before_its_time_is_over() {
    let app = App::new().await;
    let app = app.changed(|state| state.answer_after = std::time::Duration::ZERO);
    let owner = app.person("ada", "owner").await;
    let made = json!({ "name": "Notes" });
    let made = owner.post("/sites/s/collections", made).await.expect(201);
    let items = format!("/collections/{}/items", id(&made.json()));
    let mut ids = Vec::new();
    for title in ["One", "Two", "Three"] {
        let data = json!({ "data": { "title": title } });
        ids.push(id(&owner.post(&items, data).await.expect(201).json()));
    }
    let bulk = format!("{items}/bulk");
    let mut left = ids.clone();
    while !left.is_empty() {
        let ask = json!({ "action": "trash", "ids": left });
        let said = owner.post(&bulk, ask).await.expect(200).json();
        assert_eq!(said["results"], json!([{ "id": left[0], "ok": true }]));
        assert_eq!(said["done"], 1);
        left.remove(0);
        assert_eq!(said["more"], !left.is_empty());
        let gone = "SELECT count(*) FROM items WHERE deleted_at IS NOT NULL";
        let gone: i64 = sqlx::query_scalar(gone).fetch_one(&app.pool).await.unwrap();
        assert_eq!(gone, (ids.len() - left.len()) as i64);
    }

    let mut pages = Vec::new();
    for title in ["Prices", "Hours"] {
        let page = json!({ "title": title });
        let page = owner.post("/pages", page).await.expect(201);
        pages.push(id(&page.json()));
    }
    let ask = |ids: &[String]| json!({ "action": "trash", "ids": ids });
    let bulk = "/sites/s/pages/bulk";
    let said = owner.post(bulk, ask(&pages)).await.expect(200).json();
    let first = json!([{ "id": pages[0], "ok": true }]);
    assert_eq!((&said["results"], &said["more"]), (&first, &json!(true)));
    let said = owner.post(bulk, ask(&pages[1..])).await.expect(200).json();
    assert_eq!((&said["done"], &said["more"]), (&json!(1), &json!(false)));
}

/// Whoever leaves while many items change does not leave the site behind: it
/// shows what was done until then, after one rebuild.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_site_follows_a_change_to_many_items_that_is_cut_off() {
    const MANY: i64 = 200;
    let dir = tempfile::tempdir().unwrap();
    let app = App::on_disk(dir.path(), |_| {}).await;
    let owner = Arc::new(app.person("ada", "owner").await);
    let kit = json!({ "name": "Posts", "kit": "posts", "related": true, "pages": true });
    let made = owner.post("/sites/s/collections", kit).await.expect(201);
    let collection = id(&made.json());
    let mut tx = gesso_db::begin_immediate(&app.pool).await.unwrap();
    let mut ids = Vec::new();
    for n in 0..MANY {
        let body = format!("<p>{}</p>", "word ".repeat(2000));
        let data = json!({ "title": "One", "excerpt": "Short", "body": body });
        let item = Item {
            id: new_id(),
            collection_id: collection.clone(),
            slug: format!("p{n}"),
            data: data.as_object().unwrap().clone(),
            ..Item::default()
        };
        ids.push(item.id.clone());
        gesso_db::items::create_in(&mut tx, item).await.unwrap();
    }
    tx.commit().await.unwrap();

    let path = format!("/collections/{collection}/items/bulk");
    let live = async || -> i64 {
        let sql = "SELECT count(*) FROM items WHERE published_at IS NOT NULL";
        sqlx::query_scalar(sql).fetch_one(&app.pool).await.unwrap()
    };
    for action in ["publish", "unpublish", "publish", "trash"] {
        let body = json!({ "action": action, "ids": ids });
        let before = live().await;
        let builds = app.state.rebuild.asked();
        let request = tokio::spawn({
            let (owner, path) = (Arc::clone(&owner), path.clone());
            async move { owner.post(&path, body).await.status }
        });
        while live().await == before {
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
        }
        request.abort();
        assert!(request.await.unwrap_err().is_cancelled());
        app.rebuilt(builds).await;
        let now = live().await;
        assert!(
            now != before && ![0, MANY].contains(&now),
            "{action}: {now}"
        );
        app.same_as_a_full_build().await;
        assert_eq!(app.state.rebuild.asked(), builds + 1, "{action}");

        // Then all of it, as the editor does it. Many pieces are one rebuild
        // for each answer, and only a slow disk needs more than one.
        let mut left = ids.clone();
        let mut answers = 0;
        while !left.is_empty() {
            let rest = json!({ "action": action, "ids": left });
            let said = owner.post(&path, rest).await.expect(200).json();
            left.drain(..said["results"].as_array().unwrap().len());
            assert_eq!(said["more"], !left.is_empty(), "{action}");
            answers += 1;
        }
        let asked = app.state.rebuild.asked() - builds - 1;
        assert_eq!(asked, answers, "{action}");
        assert_eq!(live().await, if action == "publish" { MANY } else { 0 });
        app.same_as_a_full_build().await;
    }
}

#[tokio::test]
async fn an_item_says_what_was_approved_last() {
    let desk = Desk::new().await;
    let eddie = desk.app.person("eddie", "editor").await;
    let posts = desk.collection("Posts", words()).await;
    let item = desk.draft(&posts, json!({ "title": "News" })).await;
    let path = format!("/items/{}", id(&item));
    let on = json!({ "requireApproval": true });
    desk.owner.put("/sites/s/policy", on).await.expect(200);
    let approved = format!("{path}/approved");
    assert_eq!(eddie.get(&approved).await.expect(200).json(), Value::Null);

    let approval = format!("{path}/approval");
    let revision = eddie.get(&approval).await.expect(200).json()["revision"].clone();
    let act = |action: &str| json!({ "action": action, "revision": revision });
    desk.owner.post(&approval, act("submit")).await.expect(200);
    eddie.post(&approval, act("approve")).await.expect(200);
    let edit = json!({ "base": item["revision"], "set": { "title": "Newer" } });
    desk.owner.patch(&path, edit).await.expect(200);

    let then = eddie.get(&approved).await.expect(200).json();
    assert_eq!(then["data"]["title"], "News", "{then}");
    assert_eq!(then["by"], "eddie");
}
