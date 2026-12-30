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
    assert_eq!(
        empty,
        json!({ "item": null, "nodes": {}, "problems": {}, "names": { "posts": "post" } })
    );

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
    // Whoever looks at a draft sees its lists, also without editing it.
    for role in ["viewer", "reviewer", "contributor"] {
        let person = desk.app.person(role, role).await;
        let ask = json!({ "tree": tree, "item": id(&draft) });
        assert_eq!(person.post(&bound, ask).await.expect(200).json(), shown);
    }

    let other = desk.app.page("about").await;
    let wrong = format!("/pages/{other}/bound?item={}", id(&draft));
    desk.owner.get(&wrong).await.expect(400);
    desk.owner
        .get(&format!("{bound}?item={template}"))
        .await
        .expect(404);
}

/// The first layout has a line for every field. Without a value, its name would
/// stand there alone.
#[tokio::test]
async fn the_first_layout_leaves_out_the_names_of_empty_fields() {
    let desk = Desk::new().await;
    let row = json!([{ "name": "Day", "key": "day", "type": "text" }]);
    let fields = json!([
        { "name": "Price", "key": "price", "type": "number" },
        { "name": "Sessions", "key": "sessions", "type": "repeater", "options": { "fields": row } },
    ]);
    let courses = desk.collection("Courses", fields).await;
    let route = json!({ "route": "courses", "singular_name": "course" });
    let path = format!("/collections/{courses}");
    desk.owner.patch(&path, route).await.expect(200);
    let made = format!("{path}/templates");
    let made = desk.owner.post(&made, json!({})).await.expect(201).json();
    let shown = async |data: Value| {
        let item = desk.draft(&courses, data).await;
        let path = format!("/pages/{}/preview?item={}", id(&made), id(&item));
        let html = desk.owner.get(&path).await.expect(200).text;
        ["Price", "Sessions"].map(|name| html.contains(&format!(">{name}</")))
    };
    let days = json!([{ "day": "Monday" }]);
    let full = json!({ "title": "Throwing", "price": 0, "sessions": days });
    assert_eq!(shown(full).await, [true, true]);
    assert_eq!(shown(json!({ "title": "Glazing" })).await, [false, false]);
}

#[tokio::test]
async fn a_template_can_be_tried_with_long_short_and_missing_values() {
    let desk = Desk::new().await;
    let posts = posts(&desk).await;
    let field = json!({ "name": "Note", "key": "note", "type": "text", "required": true });
    let fields = format!("/collections/{posts}/fields");
    desk.owner.post(&fields, field).await.expect(201);
    let path = format!("/collections/{posts}/templates");
    let made = desk.owner.post(&path, json!({})).await.expect(201).json();
    let data = json!({ "title": "Good tea", "body": "Made slowly", "note": "New" });
    desk.live(&posts, data).await;
    let tree = json!({ "id": "r", "kind": "page", "children": [
        { "id": "title", "kind": "heading", "binding": { "collection": "posts", "field": "$title" } },
        { "id": "body", "kind": "text", "binding": { "collection": "posts", "field": "body" } },
        { "id": "note", "kind": "text", "binding": { "collection": "posts", "field": "note" } },
    ]});
    let bound = format!("/pages/{}/bound", id(&made));
    let shown = async |values: Value| {
        let ask = json!({ "tree": tree, "values": values });
        let shown = desk.owner.post(&bound, ask).await.expect(200).json();
        // The item itself goes by its real name.
        assert_eq!(shown["item"]["title"], "Good tea");
        ["title", "body", "note"].map(|id| shown["nodes"][id].clone())
    };
    let [title, body, _] = shown(json!("long")).await;
    assert!(title["text"].as_str().unwrap().len() > 100, "{title}");
    assert!(body["text"]
        .as_str()
        .unwrap()
        .starts_with("Made slowly Made"));
    let [title, body, _] = shown(json!("short")).await;
    assert_eq!(
        (&title["text"], &body["text"]),
        (&json!("Good"), &json!("Made"))
    );
    let [title, body, note] = shown(json!("empty")).await;
    assert_eq!(
        (&title["text"], &note["text"]),
        (&json!("Good tea"), &json!("New"))
    );
    assert_eq!(body["hidden"], true, "{body}");
    let [title, ..] = shown(Value::Null).await;
    assert_eq!(title["text"], "Good tea");
    let wrong = json!({ "tree": tree, "values": "wide" });
    let wrong = desk.owner.post(&bound, wrong).await;
    assert!(wrong.status.is_client_error(), "{}", wrong.text);
}

#[tokio::test]
async fn bindings_that_show_nothing_say_why() {
    let desk = Desk::new().await;
    let body = json!([{ "name": "Body", "key": "body", "type": "longtext" }]);
    let posts = desk.collection("Posts", body).await;
    let tag = json!([{ "name": "Color", "key": "tint", "type": "text" }]);
    let tags = desk.collection("Tags", tag).await;
    let field = json!({ "name": "Tags", "key": "tags", "type": "multiref", "options": { "collection": "tags" } });
    let fields = format!("/collections/{posts}/fields");
    desk.owner.post(&fields, field).await.expect(201);
    desk.live(&tags, json!({ "title": "Tea" })).await;
    let page = desk.app.page("home").await;
    let text = |id: &str, collection: &str, field: &str| json!({ "id": id, "kind": "text", "binding": { "collection": collection, "field": field } });
    let tree = json!({ "id": "r", "kind": "page", "children": [
        text("lost", "posts", "body"),
        { "id": "list", "kind": "collection-list", "binding": { "collection": "posts" }, "children": [
            text("fine", "posts", "body"),
            text("other", "tags", "tint"),
            text("shared", "tags", "$title"),
            { "id": "link", "kind": "link", "binding":
                { "collection": "posts", "field": "$title", "props": { "href": "$url" } } },
            { "id": "inner", "kind": "collection-list", "binding": { "collection": "tags" } },
            { "id": "own", "kind": "collection-list", "binding": { "collection": "posts", "field": "tags" },
              "children": [text("tag", "tags", "tint"), text("hop", "posts", "tags.tint")] },
        ] },
    ]});
    let ask = json!({ "tree": tree });
    let bound = format!("/pages/{page}/bound");
    let shown = desk.owner.post(&bound, ask).await.expect(200).json();
    let problems = shown["problems"].as_object().unwrap();
    let mut found: Vec<&str> = problems.keys().map(String::as_str).collect();
    found.sort_unstable();
    assert_eq!(found, ["inner", "link", "lost", "other"], "{problems:?}");
    let says = |id: &str, words: &str| problems[id].as_str().unwrap().contains(words);
    assert!(says("lost", "in no list of it"));
    assert!(says("other", "the item around it is from \"Posts\""));
    assert!(says("inner", "inside another list"));
    assert!(says("link", "have no pages"));

    let address = json!({ "route": "blog" });
    desk.owner
        .patch(&format!("/collections/{posts}"), address)
        .await
        .expect(200);
    let path = format!("/collections/{posts}/templates");
    let made = desk.owner.post(&path, json!({})).await.expect(201).json();
    let publish = format!("/pages/{}/publish", id(&made));
    desk.owner.post(&publish, json!({})).await.expect(200);
    let ask = json!({ "tree": tree });
    let shown = desk.owner.post(&bound, ask).await.expect(200).json();
    assert_eq!(shown["problems"]["link"], Value::Null);
}

#[tokio::test]
async fn a_list_over_several_pages_shows_the_links_that_visitors_get() {
    let desk = Desk::new().await;
    let posts = posts(&desk).await;
    for title in ["One", "Two", "Three"] {
        desk.live(&posts, json!({ "title": title })).await;
    }
    let page = desk.app.page("news").await;
    let bound = format!("/pages/{page}/bound");
    let pager = async |per_page: u32| {
        let tree = json!({ "id": "r", "kind": "page", "children": [
            { "id": "other", "kind": "collection-list", "binding": { "collection": "posts" } },
            { "id": "list", "kind": "collection-list", "binding":
                { "collection": "posts", "list": { "per_page": per_page } } },
        ]});
        let shown = desk.owner.post(&bound, json!({ "tree": tree })).await;
        shown.expect(200).json()["pager"].clone()
    };
    let links = pager(2).await;
    assert_eq!(links["node"], "list");
    let html = links["html"].as_str().unwrap();
    assert!(html.starts_with("<nav class=\"gesso-pages\""), "{html}");
    assert!(html.contains("href=\"/news/page/2/\""), "{html}");
    assert_eq!(pager(3).await, Value::Null);
}

#[tokio::test]
async fn the_library_lists_the_templates_of_a_site() {
    let desk = Desk::new().await;
    let posts = posts(&desk).await;
    let path = format!("/collections/{posts}/templates");
    let made = desk.owner.post(&path, json!({})).await.expect(201).json();
    let all = desk.owner.get(&format!("/sites/{SITE}/templates")).await;
    let all = all.expect(200).json();
    let one = &all["templates"][0];
    assert_eq!(all["templates"].as_array().unwrap().len(), 1);
    assert_eq!((&one["id"], &one["assigned"]), (&made["id"], &json!(true)));
    assert_eq!(
        one["collection"],
        json!({ "name": "Posts", "route": "blog" })
    );
    let standing =
        json!({ "public": false, "pending": "none", "goesLiveAt": null, "review": null });
    assert_eq!(one["standing"], standing);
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

#[tokio::test]
async fn a_kit_brings_the_pages_that_show_its_items() {
    let desk = Desk::new().await;
    let kit = json!({ "name": "Posts", "kit": "posts", "related": true, "pages": true });
    let made = desk.owner.post("/sites/s/collections", kit).await;
    let posts = made.expect(201).json();
    let template = posts["template_page_id"].as_str().unwrap().to_owned();
    let all = desk.owner.get("/sites/s/collections").await.expect(200);
    let all = all.json();
    let tags = each(&all["collections"], "slug");
    let tags = &all["collections"][tags.iter().position(|s| *s == "tags").unwrap()];

    let tag = id(&desk.draft(&id(tags), json!({ "name": "Baking" })).await);
    let other = id(&desk.draft(&id(tags), json!({ "name": "Garden" })).await);
    let post =
        |title: &str, tag: &str| json!({ "title": title, "excerpt": "Short", "tags": [tag] });
    let first = id(&desk.draft(&id(&posts), post("Bread", &tag)).await);
    let checks = |id: String| {
        let owner = &desk.owner;
        async move {
            let got = owner.get(&format!("/items/{id}/checks")).await;
            got.expect(200).json()["drafts"].clone()
        }
    };
    // The designs are live: nobody sees them before there is an item.
    let drafts = checks(first.clone()).await;
    assert_eq!(each(&drafts, "kind"), ["item", "page"]);
    assert_eq!(each(&drafts, "title"), ["Baking", "Posts"]);
    assert_eq!(drafts[1]["path"], "/blog/");
    let list = id(&drafts[1]);

    let with = json!({ "with": [tag, list] });
    let publish = format!("/items/{first}/publish");
    desk.owner.post(&publish, with).await.expect(200);
    let shown = |path: String| {
        let owner = &desk.owner;
        async move { owner.get(&path).await.expect(200).text }
    };
    let html = shown(format!("/pages/{list}/preview")).await;
    assert!(html.contains("href=\"/blog/bread/\"") && html.contains("Short"));
    let html = shown(format!("/items/{first}/preview")).await;
    assert!(html.contains("Bread") && html.contains("href=\"/tags/baking/\""));
    let html = shown(format!("/items/{tag}/preview")).await;
    assert!(
        html.contains("href=\"/blog/bread/\""),
        "a tag lists its posts"
    );
    let html = shown(format!("/items/{other}/preview")).await;
    assert!(!html.contains("/blog/bread/"), "and only its own");

    // Offered until it is online.
    let second = desk.draft(&id(&posts), post("Soup", &tag)).await;
    assert_eq!(checks(id(&second)).await, json!([]));
    for id in [&template, &list] {
        let page = desk.owner.get(&format!("/pages/{id}")).await.expect(200);
        assert!(page.json()["publishedAt"].is_number());
    }

    // An address that is taken stays as it is, and the rest is made anyway.
    desk.app.page("work").await;
    let kit = json!({ "name": "Projects", "kit": "projects", "pages": true, "route": "work" });
    let work = desk.owner.post("/sites/s/collections", kit).await;
    assert!(work.expect(201).json()["template_page_id"].is_string());
}

/// The header of a starter begins at the gutter, and so do these pages. A
/// design made for items that are there already looks like they did without it.
#[tokio::test]
async fn pages_of_a_new_collection_begin_where_the_header_does() {
    let desk = Desk::new().await;
    let kit = json!({ "name": "News", "kit": "posts", "pages": true, "route": "news" });
    let made = desk.owner.post("/sites/s/collections", kit).await;
    let news = made.expect(201).json();
    let design = news["template_page_id"].as_str().unwrap().to_owned();
    let page = |id: String| {
        let owner = &desk.owner;
        async move {
            let page = owner.get(&format!("/pages/{id}")).await;
            page.expect(200).json()["root"]["children"][0].to_string()
        }
    };
    let all = desk.owner.get("/pages").await.expect(200).json();
    let all = all["pages"].as_array().unwrap().iter();
    let list = id(all.clone().find(|page| page["slug"] == "news").unwrap());
    for id in [design, list] {
        let first = page(id).await;
        assert!(first.contains("var(--site-gutter)"), "{first}");
        assert!(!first.contains("0 auto"), "{first}");
        assert!(first.contains("\"look\":\"title\""), "{first}");
    }

    let posts = posts(&desk).await;
    let path = format!("/collections/{posts}/templates");
    let made = desk.owner.post(&path, json!({})).await.expect(201).json();
    let first = page(id(&made)).await;
    assert!(
        first.contains("64px 24px") && first.contains("0 auto"),
        "{first}"
    );
    assert!(!first.contains("--site-gutter"), "{first}");
}

/// What the menu editor says below a link.
#[tokio::test]
async fn an_address_is_live_or_a_draft_or_nothing() {
    let desk = Desk::new().await;
    let page = async |slug: &str| {
        let new = json!({ "title": slug, "slug": slug, "site_id": SITE });
        id(&desk.owner.post("/pages", new).await.expect(201).json())
    };
    let publish = async |kind: &str, id: &str| {
        let path = format!("/{kind}/{id}/publish");
        desk.owner.post(&path, json!({})).await.expect(200);
    };
    page("soon").await;
    page("north/soon").await;
    let [moved, waits, gone] = [page("before").await, page("old").await, page("gone").await];
    for id in [&moved, &waits, &gone] {
        publish("pages", id).await;
    }
    for (id, slug) in [(&moved, "after"), (&waits, "new")] {
        let to = json!({ "slug": slug });
        let path = format!("/pages/{id}");
        desk.owner.patch(&path, to).await.expect(200);
    }
    publish("pages", &moved).await;
    let path = format!("/pages/{gone}");
    desk.owner.delete(&path).await.expect(204);

    let posts = posts(&desk).await;
    let first = id(&desk.live(&posts, json!({ "title": "First" })).await);
    desk.draft(&posts, json!({ "title": "Second" })).await;
    let path = format!("/items/{first}");
    let to = json!({ "slug": "one" });
    desk.owner.patch(&path, to).await.expect(200);
    publish("items", &first).await;

    let all =
        "after,before,old,new,soon,north/soon,gone,blog/one,blog/first,blog/second,blog/none,none";
    let path = format!("/sites/{SITE}/addresses?at={all}");
    let found = desk.owner.get(&path).await.expect(200).json();
    let live = ["after", "before", "blog/first", "blog/one", "old"];
    let drafts = ["blog/second", "new", "north/soon", "soon"];
    assert_eq!(found, json!({ "live": live, "drafts": drafts }));

    // The list of all addresses says the same about each.
    let path = format!("/pages/{}/link-targets", page("other").await);
    let every = desk.owner.get(&path).await.expect(200).json();
    let has = |key: &str, path: &str| each_text(&every[key]).contains(&path);
    for path in all.split(',') {
        let is_live = has("published", path) || has("redirects", path);
        assert_eq!(is_live, live.contains(&path), "{path}: {every}");
        assert_eq!(
            has("drafts", path),
            drafts.contains(&path),
            "{path}: {every}"
        );
    }

    // Who works on a part of the site does not hear of the drafts of others.
    let places = json!([{ "kind": "folder", "at": "north" }]);
    let bo = desk
        .app
        .with_role("bo", json!(["edit"]), Some(places))
        .await;
    let path = format!("/sites/{SITE}/addresses?at={all}");
    let found = bo.get(&path).await.expect(200).json();
    assert_eq!(found, json!({ "live": live, "drafts": ["north/soon"] }));

    let many: Vec<String> = (0..65).map(|n| format!("p{n}")).collect();
    let path = format!("/sites/{SITE}/addresses?at={}", many.join(","));
    desk.owner.get(&path).await.expect(400);
}

fn each_text(list: &Value) -> Vec<&str> {
    let texts = list.as_array().unwrap().iter();
    texts.map(|text| text.as_str().unwrap()).collect()
}

/// A build has every item and the canvas reads a few, so both are asked.
#[tokio::test]
async fn a_canvas_lists_the_items_that_visitors_see() {
    let desk = Desk::new().await;
    let people = desk.collection("People", json!([])).await;
    let mut names = Vec::new();
    for name in ["Ann", "Bob"] {
        names.push(id(&desk.live(&people, json!({ "title": name })).await));
    }
    let to = |collection: &str| json!({ "collection": collection });
    let fields = json!([
        { "name": "Rank", "key": "rank", "type": "number" },
        { "name": "Note", "key": "note", "type": "longtext" },
        { "name": "By", "key": "by", "type": "ref", "options": to("people") },
        { "name": "With", "key": "with", "type": "multiref", "options": to("people") },
    ]);
    let posts = desk.collection("Posts", fields).await;
    let route = json!({ "route": "blog", "singular_name": "post" });
    let path = format!("/collections/{posts}");
    desk.owner.patch(&path, route).await.expect(200);
    let mut made = Vec::new();
    for n in 0..14 {
        let data = json!({ "title": format!("Post {n}"), "rank": n * 5 % 7, "by": names[n % 2],
            "note": if n % 3 == 0 { "word ".repeat(900) } else { String::new() },
            "with": if n % 4 == 0 { json!(names) } else { json!([names[1]]) } });
        made.push(id(&desk.live(&posts, data).await));
    }
    // Some are from the same moment.
    for (n, item) in made.iter().enumerate() {
        sqlx::query("UPDATE items SET first_published_at = ? WHERE id = ?")
            .bind(1_000 + i64::try_from(n / 2 * 5 % 6).unwrap())
            .bind(item)
            .execute(&desk.app.pool)
            .await
            .unwrap();
    }
    // Visitors see neither what is not published nor what is in the trash.
    let changed = json!({ "set": { "title": "Not yet", "rank": 99 } });
    let path = format!("/items/{}", made[3]);
    desk.owner.patch(&path, changed).await.expect(200);
    desk.draft(&posts, json!({ "title": "Draft", "rank": 100 }))
        .await;
    let path = format!("/items/{}", made[5]);
    assert!(desk.owner.delete(&path).await.status.is_success());
    let path = format!("/items/{}/unpublish", made[6]);
    assert!(desk.owner.post(&path, json!({})).await.status.is_success());

    let only =
        |field: &str, op: &str, value: Value| json!([{ "field": field, "op": op, "value": value }]);
    let by = |field: &str, dir: &str| json!([{ "field": field, "dir": dir }]);
    let own = json!("$current");
    let lists = [
        json!({}),
        json!({ "limit": 3 }),
        json!({ "limit": 3, "offset": 2 }),
        json!({ "limit": 9, "offset": 8 }),
        json!({ "offset": 50 }),
        json!({ "limit": 4, "sort": by("$published_at", "asc") }),
        json!({ "limit": 4, "sort": by("$title", "desc") }),
        json!({ "sort": [{ "field": "rank", "dir": "desc" }, { "field": "$slug", "dir": "asc" }] }),
        json!({ "limit": 5, "offset": 1, "sort": by("by", "asc") }),
        json!({ "limit": 3, "filter": only("rank", "gte", json!(3)) }),
        json!({ "filter": only("note", "not_empty", Value::Null) }),
        json!({ "limit": 6, "sort": by("rank", "asc"), "filter": only("$title", "contains", json!("1")) }),
        json!({ "filter": only("by.$title", "eq", json!("Bob")) }),
        json!({ "filter": only("by", "eq", json!(names[0])) }),
        json!({ "limit": 4, "filter": only("$slug", "ne", own.clone()) }),
        json!({ "near": true, "limit": 3 }),
        json!({ "near": true, "limit": 3, "sort": by("$published_at", "asc") }),
        json!({ "near": true, "limit": 4, "sort": by("rank", "asc") }),
        json!({ "near": true, "limit": 4, "filter": only("with", "contains", json!(names[0])) }),
    ];
    let new = gesso_core::content::new_id;
    let text = |field: &str| {
        json!({ "id": new(), "kind": "text", "children": [],
            "binding": { "collection": "posts", "field": field } })
    };
    let mark = |n: usize| json!({ "id": new(), "kind": "text", "props": { "text": format!("#{n}#") }, "children": [] });
    let ids: Vec<String> = lists.iter().map(|_| new()).collect();
    let mut children = Vec::new();
    for (n, (id, list)) in ids.iter().zip(&lists).enumerate() {
        children.push(mark(n));
        children.push(json!({ "id": id, "kind": "collection-list", "props": {},
            "binding": { "collection": "posts", "list": list },
            "children": [text("$title"), text("by.$title"), text("note")] }));
    }
    children.push(mark(lists.len()));
    let tree = json!({ "id": new(), "kind": "root", "children": children });
    let path = format!("/collections/{posts}/templates");
    let layout = id(&desk.owner.post(&path, json!({})).await.expect(201).json());
    sqlx::query("UPDATE pages SET tree_json = ? WHERE id = ?")
        .bind(tree.to_string())
        .bind(&layout)
        .execute(&desk.app.pool)
        .await
        .unwrap();
    let path = format!("/pages/{layout}/publish");
    desk.owner.post(&path, json!({})).await.expect(200);
    desk.app.same_as_a_full_build().await;

    for (n, item) in [0, 3, 7, 13].map(|n| (n, &made[n])) {
        let file = format!("blog/post-{n}/index.html");
        let html = std::fs::read_to_string(desk.app.state.public_dir.join(file)).unwrap();
        let path = format!("/pages/{layout}/bound?item={item}");
        let shown = desk.owner.get(&path).await.expect(200).json();
        for (at, list) in lists.iter().enumerate() {
            let from = html.split(&format!("#{at}#")).nth(1).unwrap();
            let part = from.split(&format!("#{}#", at + 1)).next().unwrap();
            let words = part.split(['<', '>']);
            let live: Vec<&str> = words
                .filter(|text| text.starts_with("Post ") || ["Ann", "Bob"].contains(text))
                .collect();
            // Alone it is looked up, and among many the collection is read once.
            let node = &children[2 * at + 1];
            let tree = json!({ "id": "r", "kind": "root", "children": [node] });
            let ask = json!({ "tree": tree, "item": item });
            let path = format!("/pages/{layout}/bound");
            let alone = desk.owner.post(&path, ask).await.expect(200).json();
            assert_eq!(alone["nodes"][&ids[at]], shown["nodes"][&ids[at]], "{list}");
            let mut canvas = Vec::new();
            for row in alone["nodes"][&ids[at]]["rows"].as_array().unwrap() {
                for child in [0, 1] {
                    let id = node["children"][child]["id"].as_str().unwrap();
                    canvas.push(row[id]["text"].as_str().unwrap());
                }
            }
            assert_eq!(canvas, live, "of post {n}: {list}");
            assert!(at == 4 || !live.is_empty(), "nothing in {list}");
        }
    }
}

#[tokio::test]
async fn a_canvas_lists_what_is_next_to_an_item_in_its_language() {
    let desk = Desk::new().await;
    let posts = posts(&desk).await;
    let path = format!("/collections/{posts}/templates");
    let layout = id(&desk.owner.post(&path, json!({})).await.expect(201).json());
    let mut made = Vec::new();
    for (day, title) in [(1, "One"), (2, "Two"), (3, "Three"), (2, "Dois")] {
        made.push(id(&desk.live(&posts, json!({ "title": title })).await));
        sqlx::query("UPDATE items SET first_published_at = ? WHERE id = ?")
            .bind(day)
            .bind(made.last())
            .execute(&desk.app.pool)
            .await
            .unwrap();
    }
    for sql in [
        "UPDATE sites SET settings_json = json_set(settings_json, '$.lang', 'en', '$.languages', json('[\"pt\"]'))",
        "UPDATE items SET slug = 'pt/dois', published_slug = 'pt/dois' WHERE slug = 'dois'",
    ] {
        sqlx::query(sql).execute(&desk.app.pool).await.unwrap();
    }
    let tree = json!({ "id": "r", "kind": "page", "children": [
        { "id": "list", "kind": "collection-list", "children": [],
          "binding": { "collection": "posts", "list": { "near": true, "limit": 9 } } },
    ]});
    let near = async |item: &str| {
        let ask = json!({ "tree": tree, "item": item });
        let path = format!("/pages/{layout}/bound");
        let shown = desk.owner.post(&path, ask).await.expect(200).json();
        shown["nodes"]["list"]["items"].clone()
    };
    assert_eq!(near(&made[1]).await, json!([made[0], made[2]]));
    // One that is not in the list has no place in it.
    assert_eq!(near(&made[3]).await, json!([made[2], made[1], made[0]]));
}

/// What the lists of a canvas show, each alone and all of them together.
async fn on_a_canvas(desk: &Desk, layout: &str, item: &str, lists: &[Value]) -> Vec<Value> {
    let node = |(n, list): (usize, &Value)| {
        json!({ "id": format!("l{n}"), "kind": "collection-list", "children": [],
            "binding": { "collection": "posts", "list": list } })
    };
    let nodes: Vec<Value> = lists.iter().enumerate().map(node).collect();
    let ask = async |nodes: &[Value]| {
        let tree = json!({ "id": "r", "kind": "page", "children": nodes });
        let ask = json!({ "tree": tree, "item": item });
        let path = format!("/pages/{layout}/bound");
        desk.owner.post(&path, ask).await.expect(200).json()["nodes"].clone()
    };
    let together = ask(&nodes).await;
    let mut out = Vec::new();
    for (n, list) in lists.iter().enumerate() {
        let id = format!("l{n}");
        let alone = ask(&nodes[n..=n]).await;
        assert_eq!(alone[&id], together[&id], "{list}");
        out.push(alone[&id]["items"].clone());
    }
    out
}

/// Drafts stand in for a collection without anything online, also where a list
/// of others is filtered or put in order by them.
#[tokio::test]
async fn a_canvas_finds_items_by_the_drafts_they_refer_to() {
    let desk = Desk::new().await;
    let people = desk.collection("People", json!([])).await;
    let mut names = Vec::new();
    for name in ["Bob", "Ann"] {
        names.push(id(&desk.draft(&people, json!({ "title": name })).await));
    }
    let by = json!([{ "name": "By", "key": "by", "type": "ref", "options": { "collection": "people" } }]);
    let posts = desk.collection("Posts", by).await;
    let path = format!("/collections/{posts}/templates");
    let layout = id(&desk.owner.post(&path, json!({})).await.expect(201).json());
    let mut made = Vec::new();
    for n in 0..5 {
        let data = json!({ "title": format!("Post {n}"), "by": names[n % 2] });
        made.push(id(&desk.live(&posts, data).await));
        sqlx::query("UPDATE items SET first_published_at = ? WHERE id = ?")
            .bind(i64::try_from(n).unwrap())
            .bind(made.last())
            .execute(&desk.app.pool)
            .await
            .unwrap();
    }
    let ann = |field: &str, value: &str| json!([{ "field": field, "op": "eq", "value": value }]);
    let order = json!([{ "field": "by.$title", "dir": "asc" }]);
    let shown = on_a_canvas(
        &desk,
        &layout,
        &made[2],
        &[
            json!({ "limit": 3, "filter": ann("by.$title", "Ann") }),
            json!({ "filter": ann("by", "ann") }),
            json!({ "limit": 3, "sort": order }),
            json!({ "near": true, "limit": 3, "filter": ann("by.$title", "Ann") }),
        ],
    )
    .await;
    let items = |all: &[usize]| json!(all.iter().map(|n| &made[*n]).collect::<Vec<_>>());
    assert_eq!(shown[0], items(&[3, 1]));
    assert_eq!(shown[1], items(&[3, 1]));
    assert_eq!(shown[2], items(&[3, 1, 4]));
    assert_eq!(shown[3], items(&[1, 3]));
}

/// As on the published page, where a picture that was deleted is not there.
#[tokio::test]
async fn a_canvas_takes_a_deleted_picture_as_missing() {
    let desk = Desk::new().await;
    let cover = json!([{ "name": "Cover", "key": "cover", "type": "image" }]);
    let posts = desk.collection("Posts", cover).await;
    let path = format!("/collections/{posts}/templates");
    let layout = id(&desk.owner.post(&path, json!({})).await.expect(201).json());
    let files = ["ab", "cd"].map(|id| id.repeat(32));
    for file in &files {
        sqlx::query(
            "INSERT INTO media (id, kind, mime, ext, bytes, width, height, original_name, created_at)
             VALUES (?, 'image', 'image/png', 'png', 1, 1, 1, 'one', 0)",
        )
        .bind(file)
        .execute(&desk.app.pool)
        .await
        .unwrap();
        let folder = desk.app.state.media_dir.join(&file[..2]);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(format!("{file}.png")), "x").unwrap();
    }
    let mut made = Vec::new();
    for (n, cover) in [Some(&files[0]), Some(&files[1]), None].iter().enumerate() {
        let mut data = json!({ "title": format!("Post {n}") });
        if let Some(cover) = cover {
            data["cover"] = json!(cover);
        }
        made.push(id(&desk.live(&posts, data).await));
    }
    sqlx::query("DELETE FROM media WHERE id = ?")
        .bind(&files[1])
        .execute(&desk.app.pool)
        .await
        .unwrap();
    let cover = |op: &str| json!([{ "field": "cover", "op": op }]);
    let order = json!([{ "field": "$title", "dir": "asc" }]);
    let shown = on_a_canvas(
        &desk,
        &layout,
        &made[0],
        &[
            json!({ "sort": order, "filter": cover("not_empty") }),
            json!({ "sort": order, "filter": cover("empty") }),
        ],
    )
    .await;
    assert_eq!(shown, [json!([made[0]]), json!([made[1], made[2]])]);
}
