//! What goes live together, when, and what stays findable.

use super::{each, id, Desk};
use crate::testkit::SITE;
use serde_json::{json, Value};

/// "Posts" at `/blog/` that name "Tags", with a design and a page for the list.
async fn blog(desk: &Desk) -> (String, String) {
    let kit = json!({ "name": "Posts", "kit": "posts", "related": true, "pages": true });
    let posts = desk.owner.post("/sites/s/collections", kit).await;
    let posts = id(&posts.expect(201).json());
    let all = desk.owner.get("/sites/s/collections").await.expect(200);
    let all = all.json()["collections"].clone();
    let at = each(&all, "slug").iter().position(|s| *s == "tags");
    (posts, id(&all[at.unwrap()]))
}

async fn plan(desk: &Desk, item: &str, at: &str, with: &[&str]) -> crate::testkit::Reply {
    let seen = desk.owner.get(&format!("/items/{item}/approval")).await;
    let seen = seen.expect(200).json()["revision"].clone();
    let body = json!({ "revision": seen, "publish_at": at, "with": with });
    let path = format!("/items/{item}/schedule");
    desk.owner.post(&path, body).await
}

#[tokio::test]
async fn publishing_many_offers_the_drafts_they_need() {
    let desk = Desk::new().await;
    let (posts, tags) = blog(&desk).await;
    let mut ids = Vec::new();
    let mut named = Vec::new();
    for title in ["Bread", "Soup"] {
        let tag = id(&desk.draft(&tags, json!({ "name": title })).await);
        let data = json!({ "title": title, "excerpt": "Short", "tags": [tag] });
        ids.push(id(&desk.draft(&posts, data).await));
        named.push(tag);
    }
    let ask = format!("/collections/{posts}/items/drafts");
    let offered = async || {
        let got = desk.owner.post(&ask, json!({ "ids": ids })).await;
        got.expect(200).json()["drafts"].clone()
    };
    let drafts = offered().await;
    assert_eq!(each(&drafts, "title"), ["Bread", "Soup", "Posts"]);
    assert_eq!(drafts[0]["collection"], "Tags");
    assert_eq!(drafts[2]["path"], "/blog/");

    let gone = "01HZZZZZZZZZZZZZZZZZZZZZZZ";
    let with = [&named[0], &named[1], &id(&drafts[2]), gone];
    let bulk = json!({ "action": "publish", "ids": ids, "with": with });
    let path = format!("/collections/{posts}/items/bulk");
    let done = desk.owner.post(&path, bulk).await.expect(200).json();
    assert_eq!(done["done"], 2);
    let ok: Vec<&Value> = (done["with"].as_array().unwrap().iter())
        .map(|w| &w["ok"])
        .collect();
    assert_eq!(ok, [true, true, true, false], "each stands alone");
    assert_eq!(desk.item(&named[1]).await["state"], "published");
    assert_eq!(offered().await, json!([]));

    let edit = json!({ "action": "trash", "ids": ids, "with": with });
    desk.owner.post(&path, edit).await.expect(422);
    let edit = json!({ "action": "set", "ids": ids, "add": { "tags": [] }, "with": with });
    desk.owner.post(&path, edit).await.expect(422);
}

/// The drafts that go out first are live even when none of the chosen items
/// could be published, so visitors have to get them.
#[tokio::test]
async fn what_goes_out_with_many_is_on_the_site_even_when_they_are_not() {
    let desk = Desk::new().await;
    let (posts, _) = blog(&desk).await;
    let post = id(&desk.draft(&posts, json!({ "title": "Bread" })).await);
    let ask = format!("/collections/{posts}/items/drafts");
    let drafts = desk.owner.post(&ask, json!({ "ids": [post] })).await;
    let drafts = drafts.expect(200).json()["drafts"].clone();
    let page = drafts.as_array().unwrap().iter();
    let page = page.clone().find(|d| d["path"] == "/blog/").unwrap();
    let public = desk.app.state.public_dir.join("blog/index.html");
    assert!(!public.exists());

    desk.owner.delete(&format!("/items/{post}")).await;
    let bulk = json!({ "action": "publish", "ids": [post], "with": [id(page)] });
    let path = format!("/collections/{posts}/items/bulk");
    let done = desk.owner.post(&path, bulk).await.expect(200).json();
    assert_eq!((&done["done"], &done["failed"]), (&json!(0), &json!(1)));
    assert_eq!(done["with"][0]["ok"], true);
    assert!(public.exists());
}

#[tokio::test]
async fn scheduled_items_are_in_a_list_of_their_own() {
    let desk = Desk::new().await;
    let (posts, tags) = blog(&desk).await;
    let tag = id(&desk.draft(&tags, json!({ "name": "Bread" })).await);
    let data = json!({ "title": "Spring", "excerpt": "Short", "tags": [tag] });
    let post = id(&desk.draft(&posts, data).await);
    desk.draft(&posts, json!({ "title": "Summer" })).await;
    let at = "2099-03-20T12:00:00Z";
    plan(&desk, &post, at, &[&tag]).await.expect(200);

    let rows = async |of: &str, state: &str| {
        let path = format!("/collections/{of}/rows?state={state}");
        desk.owner.get(&path).await.expect(200).json()
    };
    let found = rows(&posts, "scheduled").await;
    assert_eq!(each(&found["rows"], "title"), ["Spring"]);
    assert_eq!(
        found["rows"][0]["scheduled_for"],
        "2099-03-20T12:00:00.000Z"
    );
    assert_eq!(found["counts"]["scheduled"], 1);
    assert_eq!(found["counts"]["draft"], 1);
    let drafts = rows(&posts, "draft").await;
    assert_eq!(each(&drafts["rows"], "title"), ["Summer"]);
    // What goes out with it waits for the same moment.
    let tags = rows(&tags, "scheduled").await;
    assert_eq!(tags["rows"][0]["scheduled_for"], "2099-03-20T12:00:00.000Z");

    let sum = desk
        .owner
        .get("/dashboard/summary")
        .await
        .expect(200)
        .json();
    let items = json!({
        "draft": 1, "live": 0, "published": 0, "changed": 0, "scheduled": 2, "trashed": 0, "approved": 0,
        "total": 3,
    });
    assert_eq!(sum["items"], items);

    // Both move together, and whoever looks at one hears of the other.
    let later = "2099-04-20T12:00:00.000Z";
    plan(&desk, &post, later, &[&tag]).await.expect(200);
    let of = async |id: &str| {
        let path = format!("/items/{id}/schedule");
        desk.owner.get(&path).await.expect(200).json()
    };
    assert_eq!(of(&tag).await["publish_at"], later);
    assert_eq!(
        of(&post).await["with"],
        json!([{ "id": tag, "title": "Bread" }])
    );
    let checks = desk.owner.get(&format!("/items/{post}/checks")).await;
    assert_eq!(checks.json()["drafts"][0]["scheduled_for"], later);
    // Calling one off says nothing about the other, unless both are meant.
    let path = format!("/items/{post}/schedule");
    desk.owner.delete(&path).await.expect(204);
    assert_eq!(of(&tag).await["status"], "pending");
    plan(&desk, &post, later, &[&tag]).await.expect(200);
    let both = format!("{path}?with=true");
    desk.owner.delete(&both).await.expect(204);
    assert_eq!(
        [of(&post).await, of(&tag).await],
        [Value::Null, Value::Null]
    );

    // A tag that goes live before stays as it is.
    plan(&desk, &tag, "2098-01-01T00:00:00Z", &[])
        .await
        .expect(200);
    plan(&desk, &post, at, &[&tag]).await.expect(200);
    let tag = desk.owner.get(&format!("/items/{tag}/schedule")).await;
    assert_eq!(tag.json()["publish_at"], "2098-01-01T00:00:00.000Z");
}

#[tokio::test]
async fn an_item_that_was_public_keeps_its_address_and_its_day() {
    let desk = Desk::new().await;
    let (posts, _) = blog(&desk).await;
    let data = json!({ "title": "Fish stock", "excerpt": "Short" });
    let post = desk.live(&posts, data).await;
    let first = post["first_published_at"].clone();
    assert!(first.is_number());
    let path = format!("/items/{}", id(&post));
    desk.owner
        .post(&format!("{path}/unpublish"), json!({}))
        .await
        .expect(200);
    let off = desk.item(&id(&post)).await;
    assert_eq!(off["live"], Value::Null);
    assert_eq!(off["first_published_at"], first, "the editor can show it");

    let edit = json!({ "base": off["revision"], "client": "t", "slug": "quick-stock", "set": {} });
    desk.owner.patch(&path, edit).await.expect(200);
    desk.owner
        .post(&format!("{path}/publish"), json!({}))
        .await
        .expect(200);
    let to =
        gesso_db::redirects::resolve(&desk.app.pool, crate::testkit::SITE, "blog/fish-stock").await;
    assert_eq!(to.unwrap().as_deref(), Some("blog/quick-stock"));
    assert_eq!(desk.item(&id(&post)).await["first_published_at"], first);
}

#[tokio::test]
async fn what_the_front_page_leads_to_is_offered_with_the_first_item() {
    let desk = Desk::new().await;
    let (posts, _) = blog(&desk).await;
    let page = async |slug: &str, children: Value| {
        let tree = json!({ "id": "root", "kind": "page", "children": children });
        let new = json!({ "title": format!("At {slug}"), "slug": slug, "site_id": SITE });
        let made = desk.owner.post("/pages", new).await.expect(201).json();
        sqlx::query("UPDATE pages SET tree_json = ? WHERE id = ?")
            .bind(tree.to_string())
            .bind(id(&made))
            .execute(&desk.app.state.pool)
            .await
            .unwrap();
        id(&made)
    };
    let text = "<p>Read <a href=\"/more/\">more</a>.</p>";
    let button =
        json!({ "id": "b", "kind": "button", "style": { "label": "Guide", "href": "/docs" } });
    let link = json!({ "id": "t", "kind": "rich-text", "text": text });
    let home = page("", json!([button])).await;
    let docs = page("docs", json!([link])).await;
    let more = page("more", json!([])).await;
    page("alone", json!([])).await;

    let post = id(&desk.draft(&posts, json!({ "title": "Bread" })).await);
    let checks = desk.owner.get(&format!("/items/{post}/checks")).await;
    let single = checks.expect(200).json()["drafts"].clone();
    let path = format!("/collections/{posts}/items/drafts");
    let many = desk.owner.post(&path, json!({ "ids": [post] })).await;
    let many = many.expect(200).json()["drafts"].clone();
    for drafts in [single, many] {
        let mut found: Vec<String> = Vec::new();
        for draft in drafts.as_array().unwrap() {
            assert_eq!(draft["suggested"], true, "{draft}");
            found.push(id(draft));
        }
        assert_eq!(
            found[1..],
            [home.clone(), docs.clone(), more.clone()],
            "{drafts}"
        );
    }
}

/// The address of a film cannot bring markup along: not on the page, in the
/// feed or in either API, and not when it was stored before that was checked.
#[tokio::test]
async fn an_address_with_markup_behind_it_reaches_nobody() {
    let desk = Desk::new().await;
    let part = json!({ "key": "text", "name": "Text", "type": "richtext" });
    let fields = json!([
        { "name": "Body", "type": "richtext" },
        { "name": "Steps", "type": "repeater", "options": { "fields": [part] } }
    ]);
    let posts = desk.collection("Posts", fields).await;
    let route = json!({ "route": "blog", "settings": { "public_api": true, "feed": true, "feed_full": true } });
    let path = format!("/collections/{posts}");
    desk.owner.patch(&path, route).await.expect(200);
    let file = format!("/media/{}", "ab".repeat(32));
    let hostile = ["video|webm", "audio|mp3"].map(|of| {
        let (tag, ext) = of.split_once('|').unwrap();
        let src = format!(
            "{file}.{ext}?&amp;quot;&amp;gt;&amp;lt;img src=x onerror=alert(1)&amp;gt;.{ext}"
        );
        format!("<p>Words</p><figure><{tag} src='{src}'></{tag}></figure>")
    });
    for (n, html) in hostile.iter().enumerate() {
        let slug = format!("post-{n}");
        let data = json!({ "title": slug, "body": html, "steps": [{ "text": html }] });
        let item = id(&desk.live(&posts, data).await);
        let saved = desk.item(&item).await.to_string();
        assert!(!saved.contains("onerror"), "{saved}");
        for stored in [false, true] {
            if stored {
                sqlx::query(
                    "UPDATE items SET published_data_json = json_set(published_data_json,
                         '$.body', ?1, '$.steps[0].text', ?1) WHERE id = ?2",
                )
                .bind(html)
                .bind(&item)
                .execute(&desk.app.pool)
                .await
                .unwrap();
                crate::publish::owe(&desk.app.state).pay().await;
            }
            let dir = desk.app.state.public_dir.join("blog");
            let read = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap();
            let one = format!("/collections/posts/items/{slug}");
            let ask = format!("{{ postsItem(slug: \"{slug}\") {{ data {{ body steps }} }} }}");
            let graph = desk.owner.post("/graphql", json!({ "query": ask })).await;
            for seen in [
                read(&format!("{slug}/index.html")),
                read("feed.xml"),
                desk.public(&one).await.expect(200).text,
                desk.public("/collections/posts/items")
                    .await
                    .expect(200)
                    .text,
                graph.expect(200).text,
            ] {
                assert!(seen.contains("Words"), "{seen}");
                assert!(!seen.contains("onerror"), "{slug} {stored}: {seen}");
            }
        }
    }
}

/// A post can be a film or a recording and nothing else.
#[tokio::test]
async fn a_text_that_is_only_a_film_is_content() {
    let desk = Desk::new().await;
    let fields = json!([{ "name": "Body", "type": "richtext", "required": true }]);
    let posts = desk.collection("Posts", fields).await;
    let path = format!("/collections/{posts}");
    let route = json!({ "route": "blog" });
    desk.owner.patch(&path, route).await.expect(200);
    for (id, tag, ext) in [("ab", "video", "mp4"), ("cd", "audio", "mp3")] {
        let file = id.repeat(32);
        sqlx::query(
            "INSERT INTO media (id, kind, mime, ext, bytes, width, height, original_name, created_at)
             VALUES (?1, ?2, ?2 || '/' || ?3, ?3, 1, 0, 0, 'one', 0)",
        )
        .bind(&file)
        .bind(tag)
        .bind(ext)
        .execute(&desk.app.pool)
        .await
        .unwrap();
        let src = format!("/media/{file}.{ext}");
        let body = format!("<figure><{tag} src=\"{src}\"></{tag}></figure>");
        // Publishing refuses an item with a required field that says nothing.
        let data = json!({ "title": tag, "body": body });
        assert_eq!(desk.live(&posts, data).await["state"], "published");
        let page = desk.app.state.public_dir.join("blog").join(tag);
        let page = std::fs::read_to_string(page.join("index.html")).unwrap();
        assert!(page.contains(&format!("<{tag} ")), "{page}");
    }
    let body = desk.field_id(&posts, "body").await;
    let plain = json!({ "type": "longtext" });
    let refused = desk.owner.patch(&format!("/fields/{body}"), plain).await;
    assert_eq!(refused.expect(409).json()["conversion"]["lost"], 2);
}

/// Nobody asks every second. The worker sleeps until the first schedule is due,
/// and one that is due sooner wakes it.
#[tokio::test]
async fn a_schedule_goes_live_when_it_is_due_and_not_before() {
    let desk = Desk::new().await;
    let (posts, _) = blog(&desk).await;
    let data = json!({ "title": "Spring", "excerpt": "Short" });
    let id = id(&desk.draft(&posts, data).await);
    let worker = tokio::spawn(crate::publish::schedule::run(desk.app.state.clone()));
    plan(&desk, &id, "2099-03-20T12:00:00Z", &[])
        .await
        .expect(200);
    let status = async || -> String {
        let sql = "SELECT status FROM schedules WHERE target_id = ?";
        let status = sqlx::query_scalar(sql).bind(&id);
        status.fetch_one(&desk.app.pool).await.unwrap()
    };
    let nap = |ms| tokio::time::sleep(std::time::Duration::from_millis(ms));
    nap(300).await;
    let due = gesso_db::now_ms() + 900;
    sqlx::query("UPDATE schedules SET due_at = ? WHERE target_id = ?")
        .bind(due)
        .bind(&id)
        .execute(&mut *gesso_db::turn(&desk.app.pool).await.unwrap())
        .await
        .unwrap();
    while status().await == "pending" {
        assert!(gesso_db::now_ms() < due + 10_000, "it never woke up");
        nap(20).await;
    }
    assert_eq!(status().await, "published");
    assert!(gesso_db::now_ms() >= due);
    worker.abort();
}

/// What is due goes live before anybody is told. When telling fails, the site
/// shows it all the same, and is not built again each time it is tried.
#[tokio::test]
async fn what_was_scheduled_is_on_the_site_when_nobody_can_be_told() {
    let desk = Desk::new().await;
    let (posts, _) = blog(&desk).await;
    let mut ids = Vec::new();
    for title in ["Spring", "Summer"] {
        let data = json!({ "title": title, "excerpt": "Short" });
        ids.push(id(&desk.draft(&posts, data).await));
        let at = "2099-03-20T12:00:00Z";
        plan(&desk, &ids[ids.len() - 1], at, &[]).await.expect(200);
    }
    let run = async |sql: String| {
        let sql = sqlx::query(sqlx::AssertSqlSafe(sql));
        sql.execute(&desk.app.pool).await.unwrap();
    };
    run(format!(
        "CREATE TRIGGER stop BEFORE UPDATE OF reported ON schedules WHEN NEW.target_id = '{}'
         BEGIN SELECT RAISE(ABORT, 'the disk is full'); END",
        ids[0]
    ))
    .await;
    let fire = || crate::publish::schedule::fire_due(&desk.app.state, i64::MAX);
    let public = desk.app.state.public_dir.join("blog");
    let rebuild = &desk.app.state.rebuild;
    let before = rebuild.asked();
    assert!(fire().await.is_err());
    assert!(public.join("spring/index.html").exists());
    assert!(public.join("summer/index.html").exists());
    assert!(fire().await.is_err());
    assert_eq!(rebuild.asked(), before + 1);
    let told = async || desk.app.events("item.publish").await.len();
    assert_eq!(told().await, 2);
    run("DROP TRIGGER stop".into()).await;
    fire().await.unwrap();
    assert_eq!(told().await, 2);
}

/// A page can name whoever wrote an item, so it follows when they change their
/// name or leave.
#[tokio::test]
async fn the_site_follows_the_name_of_a_writer() {
    let desk = Desk::new().await;
    let posts = desk.collection("Posts", json!([])).await;
    let writer = desk.app.person("wanda", "editor").await;
    let made = json!({ "data": { "title": "Bread" } });
    let made = writer
        .post(&format!("/collections/{posts}/items"), made)
        .await;
    let path = format!("/items/{}/publish", id(&made.expect(201).json()));
    writer.post(&path, json!({})).await.expect(200);
    let tree = json!({ "id": "root", "kind": "page", "children": [{
        "id": "list", "kind": "collection-list", "binding": { "collection": "posts", "list": {} },
        "children": [{ "id": "by", "kind": "text",
            "binding": { "collection": "posts", "field": "$author" } }],
    }] });
    let home = json!({ "title": "Home", "slug": "", "site_id": SITE });
    let home = id(&desk.owner.post("/pages", home).await.expect(201).json());
    sqlx::query("UPDATE pages SET tree_json = ? WHERE id = ?")
        .bind(tree.to_string())
        .bind(&home)
        .execute(&desk.app.pool)
        .await
        .unwrap();
    let path = format!("/pages/{home}/publish");
    desk.owner.post(&path, json!({})).await.expect(200);
    let shows = |name: &str| {
        let page = desk.app.state.public_dir.join("index.html");
        std::fs::read_to_string(page).unwrap().contains(name)
    };
    assert!(shows("wanda"));

    let builds = desk.app.state.rebuild.asked();
    let name = json!({ "name": "Wanda Woolf" });
    writer.post("/api/auth/account", name).await.expect(200);
    desk.app.rebuilt(builds).await;
    assert!(shows("Wanda Woolf"));

    let builds = desk.app.state.rebuild.asked();
    let account = format!("/api/auth/users/{}", writer.id);
    desk.owner.delete(&account).await.expect(200);
    desk.app.rebuilt(builds).await;
    assert!(!shows("Wanda"));
}

/// Old links work again after a page or an item was in the trash. While it is
/// there they lead nowhere, and others can have the addresses. Deleted for
/// good, it takes them along.
#[tokio::test]
async fn old_addresses_wait_while_something_is_in_the_trash() {
    let desk = Desk::new().await;
    let posts = desk.collection("Posts", json!([])).await;
    let path = format!("/collections/{posts}");
    let route = json!({ "route": "blog" });
    desk.owner.patch(&path, route).await.expect(200);
    let item = id(&desk.live(&posts, json!({ "title": "one" })).await);
    let new = json!({ "title": "One", "slug": "one", "site_id": SITE });
    let page = id(&desk.owner.post("/pages", new).await.expect(201).json());
    let public = desk.app.state.public_dir.clone();
    let rules = || std::fs::read_to_string(public.join("_redirects")).unwrap_or_default();

    let page = (format!("/pages/{page}"), "");
    for (path, under) in [page, (format!("/items/{item}"), "blog/")] {
        let publish = format!("{path}/publish");
        let move_to = async |slug: &str| {
            let to = match under {
                "" => json!({ "slug": slug }),
                _ => {
                    let revision =
                        desk.owner.get(&path).await.expect(200).json()["revision"].clone();
                    json!({ "base": revision, "slug": slug })
                }
            };
            desk.owner.patch(&path, to).await.expect(200);
            desk.owner.post(&publish, json!({})).await.expect(200);
        };
        if under.is_empty() {
            desk.owner.post(&publish, json!({})).await.expect(200);
        }
        for slug in ["two", "three", "four"] {
            move_to(slug).await;
        }
        let leads = |from: &str, to: &str| {
            let rule = format!("/{under}{from}/ /{under}{to}/ ");
            rules().contains(&rule)
        };
        let all = ["one", "two", "three"];
        assert!(all.iter().all(|old| leads(old, "four")), "{}", rules());

        desk.owner.delete(&path).await.expect(204);
        assert!(!rules().contains(&format!("/{under}one")), "{}", rules());
        assert!(!public.join(format!("{under}one/index.html")).exists());
        // Somebody takes one of them meanwhile.
        let slug = format!("{under}two");
        let new = json!({ "title": "Two", "slug": slug, "site_id": SITE });
        let other = id(&desk.owner.post("/pages", new).await.expect(201).json());
        let live = format!("/pages/{other}/publish");
        desk.owner.post(&live, json!({})).await.expect(200);

        let back = format!("{path}/restore");
        desk.owner.post(&back, json!({})).await.expect(200);
        assert!(!leads("one", "four"), "a draft is not on the site");
        desk.owner.post(&publish, json!({})).await.expect(200);
        assert!(
            leads("one", "four") && leads("three", "four"),
            "{}",
            rules()
        );
        let two = std::fs::read_to_string(public.join(format!("{under}two/index.html")));
        assert!(!leads("two", "four") && two.unwrap().contains("<title>Two"));

        desk.owner.delete(&path).await.expect(204);
        let gone = format!("{path}/permanent");
        desk.owner.delete(&gone).await.expect(204);
        // They lead to the page that took one of its addresses, and end with it.
        let left = async || -> Vec<String> {
            let left = sqlx::query_scalar("SELECT DISTINCT target_id FROM redirects");
            left.fetch_all(&desk.app.pool).await.unwrap()
        };
        assert_eq!(left().await, [other.as_str()]);
        assert!(leads("one", "two") && leads("four", "two"), "{}", rules());
        let other = format!("/pages/{other}");
        desk.owner.delete(&other).await.expect(204);
        let gone = format!("{other}/permanent");
        desk.owner.delete(&gone).await.expect(204);
        assert!(left().await.is_empty());
    }
}
