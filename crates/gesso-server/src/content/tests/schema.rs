use super::*;

#[tokio::test]
async fn a_renamed_field_takes_its_values_and_bindings_along() {
    let desk = Desk::new().await;
    let posts = desk
        .collection(
            "Posts",
            json!([{ "name": "Teaser", "key": "teaser", "type": "text", "help": "One line." }]),
        )
        .await;
    let item = desk
        .live(&posts, json!({ "title": "One", "teaser": "Read me" }))
        .await;
    let page = desk.app.page("home").await;
    let [root, list, text] = [(); 3].map(|()| gesso_core::content::new_id());
    let tree = json!({ "id": root, "kind": "page", "children": [
        { "id": list, "kind": "collection-list",
          "binding": { "collection": "posts", "list": { "sort": [{ "field": "teaser" }] } },
          "children": [{ "id": text, "kind": "text",
            "binding": { "collection": "posts", "field": "teaser" } }] }
    ]});
    sqlx::query("UPDATE pages SET tree_json = ? WHERE id = ?")
        .bind(tree.to_string())
        .bind(&page)
        .execute(&desk.app.pool)
        .await
        .unwrap();
    let shown = || async {
        let path = format!("/pages/{page}/bound");
        let got = desk.owner.get(&path).await.expect(200).json();
        assert_eq!(got["problems"], json!({}), "{got}");
        got["nodes"][&list]["rows"][0][&text]["text"].clone()
    };
    assert_eq!(shown().await, "Read me");

    let field = desk.field_id(&posts, "teaser").await;
    let path = format!("/fields/{field}");
    let renamed = desk
        .owner
        .patch(&path, json!({ "name": "Summary", "key": "summary" }))
        .await
        .expect(200)
        .json();
    assert_eq!(renamed["help"], "One line.");
    let item = desk.item(&id(&item)).await;
    assert_eq!(item["data"]["summary"], "Read me");
    assert_eq!(item["live"]["data"]["summary"], "Read me");
    assert_eq!(item["state"], "published", "a new name is no edit");
    assert_eq!(shown().await, "Read me");
    for taken in ["title", "Bad Key", ""] {
        let status = desk
            .owner
            .patch(&path, json!({ "key": taken }))
            .await
            .status;
        assert!([409, 422].contains(&status.as_u16()), "{taken}: {status}");
    }
}

#[tokio::test]
async fn changing_a_type_tells_what_would_be_lost() {
    let desk = Desk::new().await;
    let posts = desk
        .collection(
            "Posts",
            json!([{ "name": "Year", "key": "year", "type": "text" }]),
        )
        .await;
    for (title, year) in [("A", "2024"), ("B", "soon")] {
        desk.draft(&posts, json!({ "title": title, "year": year }))
            .await;
    }
    let path = format!("/fields/{}", desk.field_id(&posts, "year").await);
    let ask = json!({ "type": "number" });
    let refused = desk.owner.patch(&path, ask).await.expect(409).json();
    assert_eq!(refused["error"], "would_lose");
    assert_eq!(refused["conversion"]["lost"], 1);
    let ask = json!({ "type": "number", "accept_loss": true });
    let changed = desk.owner.patch(&path, ask).await.expect(200).json();
    assert_eq!(changed["type"], "number");
    let rows = format!("/collections/{posts}/rows?sort=$title");
    let rows = desk.owner.get(&rows).await.expect(200).json();
    assert_eq!(rows["rows"][0]["data"]["year"], 2024);
    assert_eq!(rows["rows"][1]["data"].get("year"), None);
    // Nothing turns a number into a picture.
    let ask = json!({ "type": "image", "accept_loss": true });
    let refused = desk.owner.patch(&path, ask).await.expect(409).json();
    assert_eq!(refused["field"], "type");
    let ask = json!({ "type": "markdown" });
    let refused = desk.owner.patch(&path, ask).await.expect(422).json();
    let message = refused["message"].as_str().unwrap();
    assert!(message.contains("text, longtext, richtext"), "{message}");
}

#[tokio::test]
async fn every_field_type_can_be_made_and_bad_options_are_named() {
    let desk = Desk::new().await;
    let posts = desk.collection("Posts", json!([])).await;
    let path = format!("/collections/{posts}/fields");
    let sub = json!([{ "key": "who", "name": "Who", "type": "text" }]);
    for (ty, options) in [
        (
            "text",
            json!({ "pattern": "[A-Z]+", "unique": true, "placeholder": "ABC" }),
        ),
        ("longtext", json!({ "max": 200 })),
        ("richtext", json!({})),
        ("number", json!({ "min": 0, "max": 5 })),
        ("date", json!({})),
        ("datetime", json!({})),
        ("bool", json!({ "default": true })),
        (
            "select",
            json!({ "options": [{ "value": "a", "label": "A" }], "multiple": true }),
        ),
        ("image", json!({})),
        ("gallery", json!({})),
        ("file", json!({})),
        ("url", json!({})),
        ("email", json!({})),
        ("color", json!({ "default": "#ff8800" })),
        ("ref", json!({ "collection": "posts" })),
        ("multiref", json!({ "collection": "posts" })),
        ("repeater", json!({ "fields": sub })),
        ("json", json!({})),
    ] {
        let body = json!({ "name": format!("A {ty}"), "type": ty, "options": options });
        let made = desk.owner.post(&path, body).await;
        assert_eq!(made.status.as_u16(), 201, "{ty}: {}", made.text);
        assert_eq!(made.json()["key"], format!("a_{ty}"));
    }
    for (body, field) in [
        (
            json!({ "name": "X", "type": "ref", "options": { "collection": "nope" } }),
            "options.collection",
        ),
        (json!({ "name": "X", "type": "select" }), "options.options"),
        (json!({ "name": "X", "type": "repeater" }), "options.fields"),
        (
            json!({ "name": "X", "type": "text", "options": { "pattern": "(" } }),
            "options.pattern",
        ),
        (
            json!({ "name": "X", "type": "number", "options": { "min": 5, "max": 1 } }),
            "options.max",
        ),
        (
            json!({ "name": "X", "type": "color", "options": { "default": "red" } }),
            "options.default",
        ),
        (json!({ "name": " ", "type": "text" }), "name"),
        (json!({ "name": "X", "type": "wat" }), "type"),
    ] {
        let refused = desk.owner.post(&path, body.clone()).await.expect(422);
        assert_eq!(refused.json()["field"], field, "{body}");
    }
    let new = desk.draft(&posts, json!({ "title": "T" })).await;
    assert_eq!(new["data"]["a_bool"], true, "defaults are filled in");
    assert_eq!(new["data"]["a_color"], "#ff8800");
}

#[tokio::test]
async fn a_route_that_is_taken_is_refused_with_the_reason() {
    let desk = Desk::new().await;
    desk.app.page("blog/hello").await;
    let posts = desk.collection("Posts", json!([])).await;
    desk.draft(&posts, json!({ "title": "Hello" })).await;
    let path = format!("/collections/{posts}");
    let refused = desk
        .owner
        .patch(&path, json!({ "route": "blog" }))
        .await
        .expect(409)
        .json();
    assert_eq!(refused["field"], "route");
    assert_eq!(
        refused["message"],
        "/blog/hello/ is already the address of the page \"blog/hello\"."
    );
    assert_eq!(refused["inTheWay"]["kind"], "page");
    for bad in ["Blog", "/blog", "blog/", "media", "a/b/c/d/e/f"] {
        let refused = desk.owner.patch(&path, json!({ "route": bad })).await;
        assert!([409, 422].contains(&refused.status.as_u16()), "{bad}");
        assert_eq!(refused.json()["field"], "route", "{bad}: {}", refused.text);
    }
    let set = desk
        .owner
        .patch(&path, json!({ "route": "news", "singular_name": "Post" }))
        .await
        .expect(200)
        .json();
    assert_eq!(set["route"], "news");
    // From here on the addresses of the items count for pages too.
    let page = json!({ "title": "Hello", "slug": "news/hello", "site_id": crate::testkit::SITE });
    let refused = desk.owner.post("/pages", page).await.expect(409).json();
    assert_eq!(
        refused["message"],
        "/news/hello/ is already the address of the item \"Hello\"."
    );
    let off = desk.owner.patch(&path, json!({ "route": null })).await;
    assert_eq!(off.expect(200).json()["route"], Value::Null);
}

#[tokio::test]
async fn a_private_collection_stays_out_of_the_public_api() {
    let desk = Desk::new().await;
    let posts = desk.collection("Posts", json!([])).await;
    desk.live(&posts, json!({ "title": "Internal" })).await;
    desk.public("/collections/posts/items").await.expect(200);
    let settings = json!({ "settings": { "public_api": false } });
    let saved = desk
        .owner
        .patch(&format!("/collections/{posts}"), settings)
        .await
        .expect(200)
        .json();
    assert_eq!(saved["settings"]["public_api"], false);
    for path in [
        "/collections/posts/items",
        "/collections/posts/items/internal",
    ] {
        desk.public(path).await.expect(404);
    }
    let all = desk.public("/collections").await.expect(200);
    assert!(!all.text.contains("posts"), "{}", all.text);
    let query = json!({ "query": "{ __schema { queryType { fields { name } } } }" });
    let graph = desk.owner.post("/api/v1/graphql", query).await;
    assert!(!graph.text.contains("\"posts\""), "{}", graph.text);
}

#[tokio::test]
async fn a_setting_changes_alone() {
    let desk = Desk::new().await;
    let posts = desk.collection("Posts", json!([])).await;
    let path = format!("/collections/{posts}");
    let send = async |settings: Value| {
        let reply = desk.owner.patch(&path, json!({ "settings": settings }));
        reply.await.expect(200).json()["settings"].clone()
    };
    // Each of these comes from a screen that knows nothing of the others.
    send(json!({ "public_api": false })).await;
    send(json!({ "sort": [{ "field": "title" }] })).await;
    send(json!({ "seo": { "title": "title" } })).await;
    let all = send(json!({ "feed": true, "seo": { "description": "title" } })).await;
    assert_eq!(all["public_api"], false);
    assert_eq!(all["feed"], true);
    assert_eq!(all["sort"][0]["field"], "title");
    assert_eq!(
        all["seo"],
        json!({ "title": "title", "description": "title" })
    );
    // Nothing is said with null, and an empty list.
    let less = send(json!({ "sort": [], "seo": { "title": null } })).await;
    assert_eq!(less["seo"], json!({ "description": "title" }));
    assert_eq!(less.get("sort"), None);
    let typo = json!({ "settings": { "feeds": true } });
    desk.owner.patch(&path, typo).await.expect(422);
}

#[tokio::test]
async fn collections_and_fields_are_ordered_and_copied() {
    let desk = Desk::new().await;
    let eddie = desk.app.person("eddie", "editor").await;
    let cora = desk.app.person("cora", "contributor").await;
    let posts = desk
        .collection(
            "Posts",
            json!([
                { "name": "A", "type": "text" },
                { "name": "B", "type": "number", "options": { "max": 3 } },
            ]),
        )
        .await;
    let people = desk.collection("People", json!([])).await;
    desk.draft(&posts, json!({ "title": "One" })).await;
    let order = json!({ "ids": [people, posts] });
    cora.put("/sites/s/collections/order", order.clone())
        .await
        .expect(403);
    eddie
        .put("/sites/s/collections/order", order)
        .await
        .expect(204);
    let list = eddie.get("/sites/s/collections").await.expect(200).json();
    assert_eq!(each(&list["collections"], "name"), ["People", "Posts"]);
    assert_eq!(list["collections"][1]["items"], 1);

    let fields = desk.fields(&posts).await;
    let ids: Vec<_> = [2, 0, 1].map(|n| id(&fields[n])).into();
    let path = format!("/collections/{posts}/fields/order");
    let sorted = eddie.put(&path, json!({ "ids": ids })).await.expect(200);
    assert_eq!(each(&sorted.json()["fields"], "key"), ["b", "title", "a"]);
    eddie
        .put(&path, json!({ "ids": [ids[0]] }))
        .await
        .expect(422);

    let copy = eddie
        .post(&format!("/collections/{posts}/duplicate"), json!({}))
        .await
        .expect(201)
        .json();
    assert_eq!(
        (&copy["name"], &copy["slug"], &copy["items"]),
        (&json!("Posts copy"), &json!("posts-2"), &json!(0))
    );
    assert_eq!(each(&copy["fields"], "key"), ["b", "title", "a"]);
    assert_eq!(copy["fields"][0]["options"], json!({ "max": 3 }));
}

#[tokio::test]
async fn a_collection_goes_with_its_templates_but_not_while_others_need_it() {
    let desk = Desk::new().await;
    let authors = desk.collection("Authors", json!([])).await;
    let people = json!([{ "name": "Author", "key": "author", "type": "ref", "options": { "collection": "authors" } }]);
    let posts = desk.collection("Posts", people).await;
    let template = desk
        .owner
        .post(&format!("/collections/{authors}/templates"), json!({}))
        .await
        .expect(201)
        .json();
    let path = format!("/collections/{authors}");
    let refused = desk.owner.delete(&path).await.expect(409).json();
    assert_eq!(refused["error"], "in_use");
    assert_eq!(refused["pages"], json!([]));
    assert_eq!(refused["fields"][0]["collection_id"], posts);
    assert_eq!(
        refused["message"],
        "This content type is still used in the field \"Author\" of \"Posts\". Remove it there first."
    );
    let field = desk.field_id(&posts, "author").await;
    desk.owner
        .delete(&format!("/fields/{field}"))
        .await
        .expect(204);
    desk.owner.delete(&path).await.expect(204);
    let gone = format!("/pages/{}", id(&template));
    desk.owner.get(&gone).await.expect(404);
}

#[tokio::test]
async fn what_visitors_see_of_a_collection_needs_approval() {
    let desk = Desk::new().await;
    let eddie = desk.app.person("eddie", "editor").await;
    let body = json!([{ "name": "Body", "key": "body", "type": "text" }]);
    let empty = desk.collection("Events", body.clone()).await;
    let posts = desk.collection("Posts", body).await;
    desk.live(&posts, json!({ "title": "One", "body": "Text" }))
        .await;
    let on = json!({ "requireApproval": true });
    desk.owner.put("/sites/s/policy", on).await.expect(200);

    let field = desk.field_id(&posts, "body").await;
    let (posts, field) = (format!("/collections/{posts}"), format!("/fields/{field}"));
    let feed = json!({ "settings": { "feed": true } });
    let renamed = json!({ "name": "News" });
    for change in [&renamed, &json!({ "route": "news" })] {
        eddie.patch(&posts, change.clone()).await.expect(409);
    }
    assert_eq!(
        eddie.get(&posts).await.json()["name"],
        "Posts",
        "a refused change leaves nothing behind"
    );
    let quiet = json!({ "singular_name": "Article", "description": "Short texts" });
    eddie.patch(&posts, quiet).await.expect(200);
    let quiet = json!({ "name": "Text", "help": "The whole article", "required": true });
    eddie.patch(&field, quiet).await.expect(200);
    eddie.delete(&field).await.expect(409);

    // With the built-in layout, visitors read the names of the fields.
    let reason = [("x-gesso-approval-bypass", "Moving")];
    let route = json!({ "route": "news" });
    desk.owner
        .call_with(axum::http::Method::PATCH, &posts, route, &reason)
        .await
        .expect(200);
    let label = json!({ "name": "Article" });
    eddie.patch(&field, label).await.expect(409);
    eddie.patch(&posts, feed.clone()).await.expect(409);

    // Nothing of this one is live, so it can be set up in peace.
    let empty = format!("/collections/{empty}");
    for change in [renamed, json!({ "route": "events" }), feed] {
        eddie.patch(&empty, change).await.expect(200);
    }
    eddie.delete(&empty).await.expect(204);
}

#[tokio::test]
async fn a_feed_and_its_name_wait_for_the_first_item_that_is_approved() {
    let desk = Desk::new().await;
    sqlx::query("UPDATE sites SET domain = 'acme.example'")
        .execute(&desk.app.pool)
        .await
        .unwrap();
    let eddie = desk.app.person("eddie", "editor").await;
    let body = json!([{ "name": "Body", "key": "body", "type": "text" }]);
    let posts = desk.collection("Posts", body.clone()).await;
    let route = json!({ "route": "posts" });
    let path = format!("/collections/{posts}");
    desk.owner.patch(&path, route).await.expect(200);
    let first = json!({ "title": "First", "body": "Text" });
    let first = desk.live(&posts, first).await;
    let first = format!("posts/{}/index.html", first["slug"].as_str().unwrap());
    let on = json!({ "requireApproval": true });
    desk.owner.put("/sites/s/policy", on).await.expect(200);
    let events = desk.collection("Events", body).await;
    let path = format!("/collections/{events}");
    let feed = json!({ "name": "Not for you", "route": "events", "settings": { "feed": true } });
    eddie.patch(&path, feed.clone()).await.expect(200);
    let made = json!({ "name": "Nor this", "route": "more", "slug": "more" });
    let made = eddie.post("/sites/s/collections", made).await;
    let nor = format!("/collections/{}", id(&made.expect(201).json()));

    let dir = &desk.app.state.public_dir;
    let rebuild = async || crate::publish::owe(&desk.app.state).pay().await;
    rebuild().await;
    let read = |file: &str| std::fs::read_to_string(dir.join(file)).unwrap_or_default();
    assert!(!read(&first).contains("Not for you") && !read(&first).is_empty());
    assert!(!dir.join("events/feed.xml").exists());

    let item = json!({ "slug": "one", "data": { "title": "One", "body": "Text" } });
    let item = desk.owner.post(&format!("{path}/items"), item).await;
    let publish = format!("/items/{}/publish", id(&item.expect(201).json()));
    let reason = [("x-gesso-approval-bypass", "First%20one")];
    let post = axum::http::Method::POST;
    let done = desk.owner.call_with(post, &publish, json!({}), &reason);
    done.await.expect(200);
    assert!(read(&first).contains("Not for you"));
    assert!(read("events/feed.xml").contains("/events/one/"));

    // Without the rule a feed is there before its first item.
    let more = json!({ "settings": { "feed": true } });
    let off = json!({ "requireApproval": false });
    desk.owner.put("/sites/s/policy", off).await.expect(200);
    eddie.patch(&nor, more).await.expect(200);
    rebuild().await;
    assert!(dir.join("more/feed.xml").exists());
}
