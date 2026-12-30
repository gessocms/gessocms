//! Drafts as they would be on the site, and what is said about them first.

use super::*;
use crate::testkit::SITE;
use gesso_core::content::new_id;

async fn give(desk: &Desk, collection: &str, settings: Value) {
    let path = format!("/collections/{collection}");
    desk.owner.patch(&path, settings).await.expect(200);
}

async fn save_tree(desk: &Desk, page: &str, children: &Value) {
    let tree = json!({ "id": new_id(), "kind": "page", "children": children });
    sqlx::query("UPDATE pages SET tree_json = ? WHERE id = ?")
        .bind(tree.to_string())
        .bind(page)
        .execute(&desk.app.pool)
        .await
        .unwrap();
}

/// Code → finding.
fn findings(checks: &Value) -> std::collections::BTreeMap<String, Value> {
    let all = checks["findings"].as_array().unwrap().iter();
    all.map(|f| (f["code"].as_str().unwrap().to_owned(), f.clone()))
        .collect()
}

/// Posts at `/blog/` with an author, and people without pages.
async fn blog(desk: &Desk) -> (String, String) {
    let people = desk.collection("People", json!([])).await;
    let posts = desk
        .collection(
            "Posts",
            json!([
                { "name": "Intro", "key": "intro", "type": "longtext" },
                { "name": "Body", "key": "body", "type": "richtext" },
                { "name": "Cover", "key": "cover", "type": "image" },
                { "name": "Author", "key": "author", "type": "ref",
                  "options": { "collection": "people" } },
            ]),
        )
        .await;
    give(desk, &posts, json!({ "route": "blog" })).await;
    (people, posts)
}

#[tokio::test]
async fn a_draft_item_is_shown_and_checked_before_it_goes_live() {
    let desk = Desk::new().await;
    let (people, posts) = blog(&desk).await;
    let ann = desk.draft(&people, json!({ "title": "Ann" })).await;
    desk.app.page("about").await;
    let cover = desk.owner.upload(9).await;
    let body = "<p>See <a href=\"/nowhere/\">this</a>, <a href=\"/about/#team\">us</a>, \
         <a href=\"/feed.xml\">news</a> and <a href=\"/blog/first/\">itself</a>.</p>";
    let data = json!({ "title": "First", "body": body, "author": id(&ann),
        "cover": cover["id"] });
    let post = desk.draft(&posts, data).await;
    let path = format!("/items/{}", id(&post));

    let shown = desk.owner.get(&format!("{path}/preview")).await.expect(200);
    assert!(shown.text.contains("<h1") && shown.text.contains("First"));
    assert!(shown.text.contains("nowhere") && shown.text.contains(cover["id"].as_str().unwrap()));
    assert!(!shown.text.contains("Ann"), "she is not published");
    let policy = shown.headers["content-security-policy"].to_str().unwrap();
    assert!(policy.starts_with("default-src 'none'"), "{policy}");
    assert!(policy.contains("sandbox allow-same-origin") && !policy.contains("script"));
    assert!(policy.contains("frame-ancestors 'self'"));
    assert_eq!(shown.headers["x-frame-options"], "SAMEORIGIN");
    assert_eq!(shown.headers["cache-control"], "no-store");

    let checks = desk
        .owner
        .get(&format!("{path}/checks"))
        .await
        .expect(200)
        .json();
    assert_eq!(checks["path"], "/blog/first/");
    assert_eq!(checks["live"], Value::Null);
    let found = findings(&checks);
    assert_eq!(found["link_missing"]["links"], json!(["/nowhere/"]));
    assert_eq!(found["link_draft"]["links"], json!(["/about/"]));
    assert_eq!(found["reference_draft"]["fields"], json!(["author"]));
    // Each says which of the drafts on offer settles it.
    let offers = checks["drafts"].as_array().unwrap();
    let about = offers.iter().find(|d| d["path"] == "/about/").unwrap();
    assert_eq!(found["link_draft"]["drafts"], json!([about["id"]]));
    assert_eq!(found["reference_draft"]["drafts"], json!([id(&ann)]));
    assert_eq!(found["alt"]["fields"], json!(["cover"]));
    let codes: Vec<&str> = found.keys().map(String::as_str).collect();
    let all = [
        "alt",
        "description",
        "link_draft",
        "link_missing",
        "reference_draft",
        "template_missing",
    ];
    assert_eq!(codes, all);

    // Publishing Ann and the page, and a summary, leave one broken link.
    let ann = format!("/items/{}/publish", id(&ann));
    desk.owner.post(&ann, json!({})).await.expect(200);
    let set = json!({ "set": { "intro": "How it began.",
        "body": body.replace("/about/", "/blog/") } });
    let file = format!("/media/{}", cover["id"].as_str().unwrap());
    let alt = json!({ "alt": "A dark square" });
    desk.owner.patch(&file, alt).await.expect(200);
    let base = json!({ "base": desk.item(&id(&post)).await["revision"], "client": "tab" });
    let mut patch = set;
    patch["base"] = base["base"].clone();
    patch["client"] = base["client"].clone();
    desk.owner.patch(&path, patch).await.expect(200);
    let shown = desk.owner.get(&format!("{path}/preview")).await.expect(200);
    assert!(shown.text.contains("Ann"), "{}", shown.text);
    let checks = desk
        .owner
        .get(&format!("{path}/checks"))
        .await
        .expect(200)
        .json();
    let found = findings(&checks);
    let codes: Vec<&str> = found.keys().map(String::as_str).collect();
    assert_eq!(codes, ["link_missing", "template_missing"]);
    assert_eq!(
        found["link_missing"]["links"],
        json!(["/blog/", "/nowhere/"])
    );

    // Nobody else has seen any of it.
    assert_eq!(
        desk.public("/collections/posts/items").await.json()["data"],
        json!([])
    );
    let live = desk.owner.post(&format!("{path}/publish"), json!({})).await;
    assert_eq!(live.expect(200).json()["path"], "/blog/first/");
    let checks = desk
        .owner
        .get(&format!("{path}/checks"))
        .await
        .expect(200)
        .json();
    assert_eq!(checks["live"], "/blog/first/");
}

#[tokio::test]
async fn what_publishing_would_refuse_comes_first() {
    let desk = Desk::new().await;
    let (_, posts) = blog(&desk).await;
    let intro = desk.field_id(&posts, "intro").await;
    let strict = json!({ "required": true });
    let post = desk.draft(&posts, json!({ "title": "First" })).await;
    desk.owner
        .patch(&format!("/fields/{intro}"), strict)
        .await
        .expect(200);
    let path = format!("/items/{}", id(&post));
    let checks = desk
        .owner
        .get(&format!("{path}/checks"))
        .await
        .expect(200)
        .json();
    let first = &checks["findings"][0];
    assert_eq!(
        (&first["level"], &first["code"]),
        (&json!("stop"), &json!("required"))
    );
    assert_eq!(first["fields"], json!(["intro"]));
    let refused = desk
        .owner
        .post(&format!("{path}/publish"), json!({}))
        .await
        .expect(422);
    assert_eq!(refused.json()["problems"][0]["message"], first["message"]);
}

#[tokio::test]
async fn a_deleted_file_is_reported_and_leaves_no_broken_image() {
    let desk = Desk::new().await;
    let (_, posts) = blog(&desk).await;
    // Nothing is public before the site has a home page.
    let home = desk.app.page("").await;
    desk.owner
        .post(&format!("/pages/{home}/publish"), json!({}))
        .await
        .expect(200);
    let file = desk.owner.upload(9).await;
    let (media, src) = (file["id"].as_str().unwrap(), file["src"].as_str().unwrap());
    let body =
        format!("<p>Look</p><figure><img src=\"{src}\"><figcaption>Oak</figcaption></figure>");
    let data = json!({ "title": "First", "intro": "In", "body": body });
    let post = desk.draft(&posts, data).await;
    let path = format!("/items/{}", id(&post));
    let checks = desk.owner.get(&format!("{path}/checks")).await.json();
    assert_eq!(findings(&checks)["alt"]["fields"], json!(["body"]));
    let done = desk.owner.post(&format!("{path}/publish"), json!({})).await;
    assert_eq!(done.expect(200).json()["missingImages"], 0);
    let page = desk.app.state.public_dir.join("blog/first/index.html");
    let html = || std::fs::read_to_string(&page).unwrap();
    assert!(html().contains("<img") && html().contains("Oak"));

    let forced = format!("/media/{media}?force=1");
    desk.owner.delete(&forced).await.expect(204);
    assert!(
        !html().contains("<img") && !html().contains("Oak"),
        "{}",
        html()
    );
    let checks = desk.owner.get(&format!("{path}/checks")).await.json();
    assert!(findings(&checks).contains_key("deleted_file"), "{checks}");
    let again = desk.owner.post(&format!("{path}/publish"), json!({})).await;
    assert_eq!(again.expect(200).json()["missingImages"], 1);
    // The page of the post is still there, without the picture.
    assert!(html().contains("Look") && !html().contains("<img"));

    desk.owner.upload(9).await;
    desk.app.state.media.arrived.settled().await;
    assert!(
        html().contains("<img") && html().contains("Oak"),
        "{}",
        html()
    );
}

#[tokio::test]
async fn a_template_is_shown_with_a_real_item() {
    let desk = Desk::new().await;
    let (people, posts) = blog(&desk).await;
    let made = |of: &str| format!("/collections/{of}/templates");
    let template = desk
        .owner
        .post(&made(&posts), json!({}))
        .await
        .expect(201)
        .json();
    let path = format!("/pages/{}", id(&template));
    desk.owner.get(&format!("{path}/preview")).await.expect(409);
    let checks = desk
        .owner
        .get(&format!("{path}/checks"))
        .await
        .expect(200)
        .json();
    assert!(findings(&checks).contains_key("no_items"), "{checks}");

    desk.live(&posts, json!({ "title": "Out", "intro": "One" }))
        .await;
    let draft = desk
        .draft(&posts, json!({ "title": "In work", "intro": "Two" }))
        .await;
    save_tree(
        &desk,
        &id(&template),
        &json!([
            { "id": "a", "kind": "heading", "props": { "level": 2 },
              "binding": { "collection": "posts", "field": "$title" } },
            { "id": "b", "kind": "text", "binding": { "collection": "posts", "field": "gone" } },
        ]),
    )
    .await;
    let shown = desk.owner.get(&format!("{path}/preview")).await.expect(200);
    assert!(shown.text.contains(">Out</h"), "{}", shown.text);
    let chosen = format!("{path}/preview?item={}", id(&draft));
    let shown = desk.owner.get(&chosen).await.expect(200);
    assert!(shown.text.contains(">In work</h"), "{}", shown.text);
    let checks = desk
        .owner
        .get(&format!("{path}/checks"))
        .await
        .expect(200)
        .json();
    assert_eq!(checks["path"], Value::Null, "a template has no address");
    assert_eq!(findings(&checks)["binding"]["nodes"], json!(["b"]));

    // The item knows that its template is still a draft.
    let item = format!("/items/{}", id(&draft));
    let checks = desk
        .owner
        .get(&format!("{item}/checks"))
        .await
        .expect(200)
        .json();
    assert!(findings(&checks).contains_key("template_draft"), "{checks}");
    let shown = desk.owner.get(&format!("{item}/preview")).await.expect(200);
    assert!(shown.text.contains("<h1"), "the built-in layout");
    desk.owner
        .post(&format!("{path}/publish"), json!({}))
        .await
        .expect(200);
    let shown = desk.owner.get(&format!("{item}/preview")).await.expect(200);
    assert!(shown.text.contains(">In work</h"), "{}", shown.text);

    // People have no pages.
    let ann = desk.draft(&people, json!({ "title": "Ann" })).await;
    let ann = format!("/items/{}", id(&ann));
    desk.owner.get(&format!("{ann}/preview")).await.expect(409);
    let checks = desk
        .owner
        .get(&format!("{ann}/checks"))
        .await
        .expect(200)
        .json();
    assert_eq!(checks["path"], Value::Null);
    assert!(findings(&checks).contains_key("no_page"), "{checks}");
}

#[tokio::test]
async fn a_long_list_is_shown_page_by_page_and_never_cut_in_silence() {
    let desk = Desk::new().await;
    let (_, posts) = blog(&desk).await;
    sqlx::query(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 1005)
         INSERT INTO items (id, collection_id, slug, data_json, created_at, updated_at,
             published_slug, published_data_json, published_seo_json, published_at,
             first_published_at)
         SELECT printf('01HZZZZZZZZZZZZZZZZZZZ%04d', i), ?, 'p-' || i,
             json_object('title', 'Post ' || i), i * 1000, i * 1000, 'p-' || i,
             json_object('title', 'Post ' || i), '{}', i * 1000, i * 1000 FROM n",
    )
    .bind(&posts)
    .execute(&desk.app.pool)
    .await
    .unwrap();
    let page = desk.app.page("news").await;
    let list = |config: Value| {
        json!([{ "id": "l", "kind": "collection-list",
            "binding": { "collection": "posts", "list": config },
            "children": [{ "id": "t", "kind": "text",
                "binding": { "collection": "posts", "field": "$title" } }] }])
    };
    save_tree(&desk, &page, &list(json!({}))).await;
    let checks = format!("/pages/{page}/checks");
    let found = findings(&desk.owner.get(&checks).await.expect(200).json());
    let cut = &found["list_cut"];
    assert_eq!(cut["nodes"], json!(["l"]));
    assert!(
        cut["message"].as_str().unwrap().contains("of 1005 items"),
        "{cut}"
    );

    save_tree(&desk, &page, &list(json!({ "per_page": 100 }))).await;
    let found = findings(&desk.owner.get(&checks).await.expect(200).json());
    assert!(!found.contains_key("list_cut"), "{found:?}");
    let preview = format!("/pages/{page}/preview");
    let first = desk.owner.get(&preview).await.expect(200);
    assert!(first.text.contains(">Post 1005<") && !first.text.contains(">Post 905<"));
    let second = desk
        .owner
        .get(&format!("{preview}?page=2"))
        .await
        .expect(200);
    // Behind the first page they are counted from the oldest.
    assert!(second.text.contains(">Post 1<"), "{}", second.text);
    let last = desk.owner.get(&format!("{preview}?page=11")).await;
    assert!(last.expect(200).text.contains(">Post 905<"));
    desk.owner
        .get(&format!("{preview}?page=12"))
        .await
        .expect(404);
    assert_eq!(
        gesso_db::pages::get(&desk.app.pool, &page)
            .await
            .unwrap()
            .unwrap()
            .site_id,
        SITE
    );
}

/// The samples of a starter are all from the same moment.
#[tokio::test]
async fn drafts_of_a_list_are_offered_from_the_newest_on_and_by_their_address() {
    let desk = Desk::new().await;
    let (_, posts) = blog(&desk).await;
    for (title, at) in [
        ("Habits", 5000),
        ("New", 6000),
        ("Choosing", 5000),
        ("Old", 4000),
        ("How to", 5000),
        ("Aim", 5000),
    ] {
        let post = desk.draft(&posts, json!({ "title": title })).await;
        sqlx::query("UPDATE items SET updated_at = ? WHERE id = ?")
            .bind(at)
            .bind(id(&post))
            .execute(&desk.app.pool)
            .await
            .unwrap();
    }
    let page = desk.app.page("news").await;
    let list = json!([{ "id": "l", "kind": "collection-list",
        "binding": { "collection": "posts", "list": {} },
        "children": [{ "id": "t", "kind": "text",
            "binding": { "collection": "posts", "field": "$title" } }] }]);
    save_tree(&desk, &page, &list).await;
    let checks = desk.owner.get(&format!("/pages/{page}/checks")).await;
    let checks = checks.expect(200).json();
    let offered = checks["drafts"].as_array().unwrap().iter();
    let titles: Vec<&str> = offered
        .filter_map(|offer| offer["title"].as_str())
        .collect();
    assert_eq!(
        titles,
        ["New", "Aim", "Choosing", "Habits", "How to", "Old"]
    );
}

#[tokio::test]
async fn only_people_of_the_site_see_drafts() {
    let desk = Desk::new().await;
    let (_, posts) = blog(&desk).await;
    let post = desk.draft(&posts, json!({ "title": "First" })).await;
    let viewer = desk.app.person("vera", "viewer").await;
    for what in ["preview", "checks"] {
        let path = format!("/items/{}/{what}", id(&post));
        viewer.get(&path).await.expect(200);
        let uri = format!("/api/editor{path}");
        let nobody = desk.app.submit(&uri, "").await;
        assert!(nobody.is_client_error(), "{what}: {nobody}");
    }
    desk.owner
        .get(&format!("/items/{}/preview", new_id()))
        .await
        .expect(404);
}

/// A link of the menu or the template is the same for every item, so an item
/// that has none of its own is not told to fix one.
#[tokio::test]
async fn a_dead_link_is_named_where_it_is() {
    let desk = Desk::new().await;
    let (_, posts) = blog(&desk).await;
    desk.app.page("plan").await;
    let menu = json!({ "revision": 0, "components": [], "theme": null, "header": {},
        "links": [{ "label": "Lost", "href": "/nowhere/" },
            { "label": "Other", "href": "/gone/" }] });
    let path = format!("/sites/{SITE}/appearance");
    desk.owner.put(&path, menu).await.expect(200);
    let made = format!("/collections/{posts}/templates");
    let template = desk.owner.post(&made, json!({})).await.expect(201).json();
    let tree = json!([
        { "id": "t", "kind": "heading", "binding": { "collection": "posts", "field": "$title" } },
        { "id": "b", "kind": "text",
          "binding": { "collection": "posts", "field": "body" } },
        { "id": "l", "kind": "link", "text": "Plan" },
        { "id": "m", "kind": "link", "text": "Old" },
    ]);
    save_tree(&desk, &id(&template), &tree).await;
    let kept = json!({ "import": { "nodes": {
        "b": { "rich": true }, "l": { "href": "/plan/" }, "m": { "href": "/old/" } } } });
    sqlx::query("UPDATE pages SET seo_json = ? WHERE id = ?")
        .bind(kept.to_string())
        .bind(id(&template))
        .execute(&desk.app.pool)
        .await
        .unwrap();
    let publish = format!("/pages/{}/publish", id(&template));
    desk.owner.post(&publish, json!({})).await.expect(200);

    let body = "<p><a href=\"/gone/\">Gone</a></p>";
    let post = json!({ "title": "First", "intro": "Hi", "body": body });
    let post = desk.live(&posts, post).await;
    let checks = format!("/items/{}/checks", id(&post));
    let found = findings(&desk.owner.get(&checks).await.expect(200).json());
    let codes: Vec<&str> = found.keys().map(String::as_str).collect();
    let all = [
        "link_missing",
        "site_links",
        "social_image",
        "template_links",
    ];
    assert_eq!(codes, all);
    assert_eq!(found["link_missing"]["links"], json!(["/gone/"]));
    assert_eq!(found["link_missing"]["level"], "warn");
    assert_eq!(found["site_links"]["links"], json!(["/gone/", "/nowhere/"]));
    assert_eq!(found["site_links"]["level"], "note");
    assert_eq!(found["template_links"]["links"], json!(["/old/", "/plan/"]));
    let said = "The layout links to missing pages (/old/) and unpublished pages (/plan/).";
    assert_eq!(found["template_links"]["message"], said);

    // In the template itself they are its own.
    let checks = format!("/pages/{}/checks", id(&template));
    let found = findings(&desk.owner.get(&checks).await.expect(200).json());
    assert_eq!(found["link_missing"]["links"], json!(["/gone/", "/old/"]));
    assert_eq!(found["link_draft"]["links"], json!(["/plan/"]));
    assert!(!found.contains_key("template_links"));
}

#[tokio::test]
async fn drafts_that_an_item_names_go_out_with_it() {
    let desk = Desk::new().await;
    let (people, posts) = blog(&desk).await;
    let design = desk
        .owner
        .post(&format!("/collections/{posts}/templates"), json!({}))
        .await
        .expect(201)
        .json();
    let ann = id(&desk.draft(&people, json!({ "title": "Ann" })).await);
    let data = json!({ "title": "First", "author": ann });
    let post = id(&desk.draft(&posts, data).await);
    let checks = || async {
        let got = desk.owner.get(&format!("/items/{post}/checks")).await;
        got.expect(200).json()
    };
    let before = checks().await;
    let (ann_offer, design_offer) = (&before["drafts"][0], &before["drafts"][1]);
    assert_eq!(
        (id(ann_offer), id(design_offer)),
        (ann.clone(), id(&design))
    );
    assert_eq!(ann_offer["collection"], "People");
    assert_eq!(design_offer["kind"], "template");
    assert!(ann_offer["suggested"] == true && design_offer["suggested"] == true);
    assert_eq!(
        findings(&before)["reference_draft"]["message"],
        "“Ann” is a draft. Visitors do not see it under “Author” until you publish it too."
    );

    // All or nothing: what cannot go out keeps the rest back and is named.
    let publish = format!("/items/{post}/publish");
    let with = json!({ "with": [ann, id(&design)] });
    let empty = json!({ "set": { "title": "" }, "base": 1, "client": "tab" });
    desk.owner
        .patch(&format!("/items/{ann}"), empty)
        .await
        .expect(200);
    let refused = desk.owner.post(&publish, with.clone()).await.expect(422);
    let refused = refused.json();
    assert_eq!(
        (&refused["error"], &refused["id"]),
        (&json!("with"), &json!(ann))
    );
    assert_eq!(desk.item(&post).await["state"], "draft");
    let named = json!({ "set": { "title": "Ann" }, "base": 2, "client": "tab" });
    desk.owner
        .patch(&format!("/items/{ann}"), named)
        .await
        .expect(200);

    desk.owner.post(&publish, with.clone()).await.expect(200);
    assert_eq!(desk.item(&ann).await["state"], "published");
    let after = checks().await;
    assert_eq!(after["drafts"], json!([]));
    assert!(!findings(&after).contains_key("template_draft"), "{after}");

    // An id alone also takes later edits of what is live along, as long as
    // there is nothing to tell about them.
    let edit = json!({ "set": { "title": "Ann B" }, "base": 3, "client": "tab" });
    desk.owner
        .patch(&format!("/items/{ann}"), edit)
        .await
        .expect(200);
    desk.owner.post(&publish, with).await.expect(200);
    assert_eq!(desk.item(&ann).await["state"], "published");

    // Unknown ids and people without the right are refused.
    let with = json!({ "with": ["01HZZZZZZZZZZZZZZZZZZZZZZZ"] });
    desk.owner.post(&publish, with).await.expect(422);
    let editor = desk.app.person("ed", "contributor").await;
    let with = json!({ "with": [ann] });
    editor.post(&publish, with).await.expect(403);
}
