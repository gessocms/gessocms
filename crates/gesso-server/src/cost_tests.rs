//! What a request costs follows from what it shows, not from the size of the
//! site. Counted in steps of SQLite, so it is the same on every machine.

use crate::testkit::{App, Person, Steps, SITE};
use axum::body::Body;
use axum::http::{header, Request};
use serde_json::json;
use sqlx::AssertSqlSafe;

/// Of everything that grows with a site there are `n`, and most of it is
/// settled. Two things of each kind wait for the owner.
async fn site(n: usize) -> (tempfile::TempDir, App, Steps, Person) {
    let dir = tempfile::tempdir().unwrap();
    let (app, steps) = App::counted(dir.path()).await;
    let owner = app.person("ann", "owner").await;
    let writer = app.person("will", "editor").await;
    let posts = json!({ "name": "Posts", "slug": "posts" });
    let made = owner.post("/sites/s/collections", posts).await.expect(201);
    let posts = made.json()["id"].as_str().unwrap().to_owned();
    let page = app.page("prices").await;
    let (me, other) = (&owner.id, &writer.id);
    let count =
        format!("WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {n})");
    let few = "i <= 2";
    for sql in [
        format!(
            "{count} INSERT INTO items (id, collection_id, slug, data_json, position, created_at, updated_at)
             SELECT printf('item%022d', i), '{posts}', 'p' || i, '{{\"title\":\"T\"}}', i, 1, i
             FROM n"
        ),
        format!(
            "{count} INSERT INTO pages (id, site_id, slug, title, tree_json, updated_at)
             SELECT printf('page%022d', i), '{SITE}', iif(i = 3, '', 'page' || i), 'P', p.tree_json, i
             FROM n, pages p WHERE p.id = '{page}'"
        ),
        format!(
            "{count} INSERT INTO comment_threads (id, target_kind, target_id, resolved_at)
             SELECT 'thread' || i, 'item', printf('item%022d', i), iif({few}, NULL, '2026') FROM n"
        ),
        format!(
            "{count} INSERT INTO comment_messages (id, thread_id, author_id, guest_name, body)
             SELECT 'message' || i, 'thread' || i, iif({few}, NULL, '{other}'),
                 iif({few}, 'Gus', NULL), 'Hi' FROM n"
        ),
        format!(
            "{count} INSERT INTO guest_news (user_id, target_id, seen)
             SELECT '{me}', printf('item%022d', i), 0 FROM n WHERE {few}"
        ),
        format!(
            "{count} INSERT INTO approvals (target_kind, target_id, status, revision, submitted_by, note)
             SELECT 'page', printf('page%022d', i), iif({few}, 'in_review', 'approved'), '1', '{other}', ''
             FROM n"
        ),
        "UPDATE pages SET published_at = updated_at + 1, published_slug = slug, published_title = title,
             published_tree_json = tree_json, published_seo_json = seo_json
         WHERE id IN (SELECT target_id FROM approvals WHERE status = 'approved')"
            .into(),
        "UPDATE items SET published_at = updated_at + 1, first_published_at = updated_at + 1,
             published_slug = slug, published_data_json = data_json, published_seo_json = seo_json
         WHERE updated_at > 2"
            .into(),
        // Who made something is noted for good, also when it is online.
        format!(
            "INSERT INTO text_authors (target_id, node, field, text, who_json, revision)
             SELECT id, '', '$made', 0,
                 json_array(json_object('user_id', '{me}', 'edits', 1, 'at', updated_at)), 0
             FROM (SELECT id, updated_at FROM items UNION ALL SELECT id, updated_at FROM pages)"
        ),
        format!(
            "{count} INSERT INTO schedules (target_kind, target_id, actor, publish_at, due_at, status, revision)
             SELECT 'page', printf('page%022d', i), '{me}', '2099-01-01T00:00:00.000Z',
                 iif({few}, 4070908800000, 0) + i, iif({few}, 'pending', 'published'), 1 FROM n"
        ),
        format!(
            "{count} INSERT INTO editorial_notifications (id, recipient_id, kind, target_kind,
                 target_id, thread_id, created_at, read_at)
             SELECT 'told' || i, '{me}', 'comment', 'item', printf('item%022d', i), 'thread' || i,
                 strftime('%Y-%m-%dT%H:%M:%fZ', i, 'unixepoch'), iif({few}, NULL, '2026') FROM n"
        ),
    ] {
        sqlx::query(AssertSqlSafe(sql)).execute(&app.pool).await.unwrap();
    }
    (dir, app, steps, owner)
}

#[tokio::test]
async fn what_waits_costs_by_what_there_is_to_show() {
    // The list of news has a hundred entries at most, so both sites fill it.
    let (small, large) = (site(150).await, site(3000).await);
    let mut slow = Vec::new();
    let calendar = format!("/dashboard/calendar?site={SITE}&start=4070908700000&end=4070908900000");
    for path in [
        "/sites/s/desk",
        "/sites/s/home",
        "/sites/s/inbox",
        "/notifications",
        &calendar,
    ] {
        let mut cost = Vec::new();
        for (_, _, steps, owner) in [&small, &large] {
            steps.take();
            let reply = owner.get(path).await.expect(200);
            assert!(
                reply.text.len() > 200,
                "{path} has nothing to show: {}",
                reply.text
            );
            cost.push(steps.take());
        }
        if cost[1] > cost[0] + cost[0] / 5 + 20 {
            slow.push(format!("{path}: {} steps became {}", cost[0], cost[1]));
        }
    }
    assert!(slow.is_empty(), "{slow:#?}");
}

/// An editor without a live connection asks every few seconds, all day long.
#[tokio::test]
async fn an_open_page_asks_who_is_here_with_one_question_beside_the_session() {
    let dir = tempfile::tempdir().unwrap();
    let (app, steps) = App::counted(dir.path()).await;
    let owner = app.person("ann", "owner").await;
    let page = app.page("prices").await;
    let path = format!("/pages/{page}/presence?client=e1");
    owner.get(&path).await.expect(200);
    steps.visits();
    let reply = owner.get(&path).await.expect(200);
    assert_eq!(steps.visits(), 2);
    assert_eq!(reply.json()["user"], owner.id.as_str());
    assert_eq!(reply.json()["people"], json!([]));

    // Others read the name that somebody chose, as soon as it is chosen.
    sqlx::query("UPDATE users SET display_name = 'Ann B.' WHERE id = ?")
        .bind(&owner.id)
        .execute(&app.pool)
        .await
        .unwrap();
    owner.get(&path).await.expect(200);
    let writer = app.person("will", "editor").await;
    let path = format!("/pages/{page}/presence?client=e2");
    let here = json!([{ "name": "Ann B.", "you": false }]);
    assert_eq!(writer.get(&path).await.expect(200).json()["people"], here);
}

/// A site with `n` posts that all are live, and as many pages.
async fn blog(n: usize) -> (tempfile::TempDir, App, Steps, Person, [String; 2]) {
    let dir = tempfile::tempdir().unwrap();
    let (app, steps) = App::counted(dir.path()).await;
    let owner = app.person("ann", "owner").await;
    let id = |reply: crate::testkit::Reply| reply.json()["id"].as_str().unwrap().to_owned();
    let new = json!({ "name": "Posts", "slug": "posts" });
    let posts = id(owner.post("/sites/s/collections", new).await.expect(201));
    let field = json!({ "name": "Body", "key": "body", "type": "richtext" });
    let path = format!("/collections/{posts}/fields");
    owner.post(&path, field).await.expect(201);
    let route = json!({ "route": "blog" });
    let path = format!("/collections/{posts}");
    owner.patch(&path, route).await.expect(200);
    let page = app.page("news").await;
    let title = |id: &str| {
        json!([{ "id": id, "kind": "link", "binding": { "collection": "posts", "field": "$title",
            "props": { "href": "$url" } } }])
    };
    let list = |id: &str, config: serde_json::Value| {
        json!({ "id": id, "kind": "collection-list", "children": title(&format!("{id}t")),
            "binding": { "collection": "posts", "list": config } })
    };
    let some = json!({ "limit": 3,
        "filter": [{ "field": "$title", "op": "contains", "value": "7" }] });
    let tree = json!({ "id": "root", "kind": "page", "children": [
        list("new", json!({ "limit": 3 })), list("some", some),
        { "id": "l", "kind": "link", "props": { "href": "/page7", "text": "Seven" } },
    ] });
    let count =
        format!("WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {n})");
    for sql in [
        format!("UPDATE pages SET tree_json = '{tree}' WHERE id = '{page}'"),
        format!(
            "{count} INSERT INTO items (id, collection_id, slug, data_json, position, created_at,
                 updated_at, published_at, first_published_at, published_slug, published_data_json,
                 published_seo_json)
             SELECT id, '{posts}', slug, data, i, i, i, i, i, slug, data, '{{}}' FROM (
                 SELECT i, printf('0TEM%022d', i) AS id, 'p' || i AS slug,
                     json_object('title', 'Post ' || i, 'body', '<p>Words</p>') AS data FROM n)"
        ),
        format!(
            "{count} INSERT INTO pages (id, site_id, slug, title, tree_json, updated_at, published_at,
                 published_slug, published_title, published_seo_json, published_tree_json)
             SELECT printf('0PAGE%021d', i), '{SITE}', 'page' || i, 'P', p.tree_json, i, i,
                 'page' || i, 'P', '{{}}', p.tree_json
             FROM n, pages p WHERE p.id = '{page}'"
        ),
        "INSERT INTO deploy_targets (kind, config, auto_deploy, updated_at)
         VALUES ('webhook', '{}', 0, 1)"
            .into(),
        format!(
            "INSERT INTO redirects (id, site_id, source, target_kind, target_id, created_at)
             VALUES ('r', '{SITE}', 'before', 'page', '{page}', 1)"
        ),
        "UPDATE pages SET published_seo_json = '{\"gesso_redirects\":[\"earlier\"]}'
         WHERE slug = 'page9'"
            .into(),
    ] {
        sqlx::query(AssertSqlSafe(sql)).execute(&app.pool).await.unwrap();
    }
    (dir, app, steps, owner, [page, format!("0TEM{:022}", n / 2)])
}

#[tokio::test]
async fn one_page_costs_by_what_is_on_it() {
    let (small, large) = (blog(150).await, blog(3000).await);
    let mut slow = Vec::new();
    let guest = |of: &'static str, kind: &'static str| (of, kind, true);
    let team = |of: &'static str, kind: &'static str| (of, kind, false);
    for (what, kind, is_guest) in [
        guest("preview-links", "pages"),
        guest("preview-links", "items"),
        guest("site", "sites"),
        team("preview", "pages"),
        team("preview", "items"),
        team("checks", "pages"),
        team("checks", "items"),
        team("bound", "pages"),
    ] {
        let mut cost = Vec::new();
        for (_, app, steps, owner, [page, item]) in [&small, &large] {
            let target = if kind == "items" { item } else { page };
            let reply = if is_guest {
                let of = match kind {
                    "sites" => "/sites/s/preview-links".to_owned(),
                    _ => format!("/{kind}/{target}/preview-links"),
                };
                let link = owner.post(&of, json!({ "days": 7 })).await.expect(201);
                let link = link.json()["url"].as_str().unwrap().to_owned();
                let path = link.strip_prefix("http://localhost:4848").unwrap();
                let path = path.trim_end_matches('/');
                let page = match kind {
                    "items" => {
                        let slug = item.trim_start_matches("0TEM").trim_start_matches('0');
                        format!("{path}/_page/blog/p{slug}/")
                    }
                    _ => format!("{path}/_page/news/"),
                };
                let request = Request::get(page).header(header::HOST, "localhost:4848");
                let request = request.body(Body::empty()).unwrap();
                steps.take();
                app.send(request).await.expect(200)
            } else {
                let path = format!("/{kind}/{target}/{what}");
                steps.take();
                owner.get(&path).await.expect(200)
            };
            cost.push(steps.take());
            let there = what == "checks" || reply.text.contains("Post ");
            assert!(there, "{what} of {kind} shows nothing: {}", reply.text);
        }
        if cost[1] > cost[0] + cost[0] / 5 + 20 {
            slow.push(format!(
                "{what} of {kind}: {} steps became {}",
                cost[0], cost[1]
            ));
        }
    }
    assert!(slow.is_empty(), "{slow:#?}");
}

/// The menu editor asks where its links lead, and the site can be large.
#[tokio::test]
async fn a_few_addresses_cost_the_same_on_a_large_site() {
    let mut cost = Vec::new();
    for n in [150, 3000] {
        let (_dir, _, steps, owner, _) = blog(n).await;
        steps.take();
        let path = format!("/sites/{SITE}/addresses?at=blog/p7,page7,earlier,none");
        let found = owner.get(&path).await.expect(200).json();
        cost.push(steps.take());
        let live = ["blog/p7", "earlier", "page7"];
        assert_eq!(found, json!({ "live": live, "drafts": [] }));
    }
    assert!(cost[1] < cost[0] + cost[0] / 5 + 20, "{cost:?} steps");
}

/// The editor asks again with every change that somebody makes to a page.
#[tokio::test]
async fn a_canvas_costs_by_what_its_lists_show() {
    let (small, large) = (blog(150).await, blog(3000).await);
    let mut slow = Vec::new();
    let first = json!([{ "field": "$published_at", "dir": "asc" }]);
    let some = json!([{ "field": "$title", "op": "contains", "value": "7" }]);
    for (list, values) in [
        (json!({ "limit": 3 }), json!(null)),
        (json!({ "limit": 3 }), json!("short")),
        (json!({ "limit": 3 }), json!("long")),
        (json!({ "limit": 3, "offset": 4 }), json!(null)),
        (json!({ "limit": 3, "sort": first }), json!(null)),
        (json!({ "limit": 3, "filter": some }), json!(null)),
        (json!({ "limit": 3, "near": true }), json!(null)),
    ] {
        let mut cost = Vec::new();
        for (_, app, steps, owner, [_, item]) in [&small, &large] {
            let posts: String =
                sqlx::query_scalar("SELECT id FROM collections WHERE slug = 'posts'")
                    .fetch_one(&app.pool)
                    .await
                    .unwrap();
            let path = format!("/collections/{posts}/templates");
            let layout = owner.post(&path, json!({})).await.expect(201).json();
            let tree = json!({ "id": "r", "kind": "page", "children": [
                { "id": "l", "kind": "collection-list",
                  "binding": { "collection": "posts", "list": list },
                  "children": [{ "id": "t", "kind": "text",
                      "binding": { "collection": "posts", "field": "$title" } }] },
            ]});
            let item = values.is_null().then_some(item);
            let ask = json!({ "tree": tree, "item": item, "values": values });
            let path = format!("/pages/{}/bound", layout["id"].as_str().unwrap());
            steps.take();
            let shown = owner.post(&path, ask).await.expect(200).json();
            cost.push(steps.take());
            let rows = shown["nodes"]["l"]["rows"].as_array().unwrap();
            assert_eq!(rows.len(), 3, "{list}: {shown}");
        }
        if cost[1] > cost[0] + cost[0] / 5 + 20 {
            slow.push(format!("{list}: {} steps became {}", cost[0], cost[1]));
        }
    }
    assert!(slow.is_empty(), "{slow:#?}");
}

/// Lists that find nothing have to look at every item, but each of them does
/// not have to do so again.
#[tokio::test]
async fn many_lists_on_a_canvas_go_through_a_collection_together() {
    let (_dir, _, steps, owner, [page, _]) = blog(600).await;
    let mut cost = Vec::new();
    for n in [2, 8] {
        let lists: Vec<_> = (0..n)
            .map(|n| {
                let filter = json!([{ "field": "$title", "op": "contains", "value": format!("none {n}") }]);
                json!({ "id": format!("l{n}"), "kind": "collection-list", "children": [],
                    "binding": { "collection": "posts", "list": { "limit": 3, "filter": filter } } })
            })
            .collect();
        let tree = json!({ "id": "r", "kind": "page", "children": lists });
        steps.take();
        let path = format!("/pages/{page}/bound");
        let shown = owner.post(&path, json!({ "tree": tree })).await.expect(200);
        cost.push(steps.take());
        assert_eq!(shown.json()["nodes"]["l1"]["total"], 0);
    }
    assert!(cost[1] < cost[0] + 100, "{cost:?} steps");
}

#[tokio::test]
async fn lists_on_a_canvas_do_not_go_through_all_items_twice() {
    let (_dir, app, steps, owner, [_, item]) = blog(600).await;
    let posts: String = sqlx::query_scalar("SELECT id FROM collections WHERE slug = 'posts'")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    // All of them point at the item that the layout is shown for.
    let to = json!({ "collection": "posts" });
    let about = json!({ "name": "About", "key": "about", "type": "ref", "options": to });
    let path = format!("/collections/{posts}/fields");
    owner.post(&path, about).await.expect(201);
    sqlx::query(
        "UPDATE items SET data_json = json_set(data_json, '$.about', ?1),
             published_data_json = json_set(published_data_json, '$.about', ?1)",
    )
    .bind(&item)
    .execute(&app.pool)
    .await
    .unwrap();
    let path = format!("/collections/{posts}/templates");
    let layout = owner.post(&path, json!({})).await.expect(201).json();
    let path = format!("/pages/{}/bound", layout["id"].as_str().unwrap());
    let cost = async |lists: &[serde_json::Value]| {
        let lists = lists.iter().enumerate().map(|(n, list)| {
            json!({ "id": format!("l{n}"), "kind": "collection-list", "children": [],
                "binding": { "collection": "posts", "list": list } })
        });
        let tree = json!({ "id": "r", "kind": "page", "children": lists.collect::<Vec<_>>() });
        steps.take();
        let ask = json!({ "tree": tree, "item": item });
        owner.post(&path, ask).await.expect(200);
        steps.take()
    };
    let title = json!([{ "field": "$title", "dir": "asc" }]);
    // Two that need all items read them once.
    let all = json!({ "limit": 3, "sort": title });
    let once = cost(&[all.clone(), all.clone()]).await;
    let none =
        |n: usize| json!({ "field": "$title", "op": "contains", "value": format!("none {n}") });
    let other = json!({ "field": "$slug", "op": "ne", "value": "$current" });
    let points = json!({ "field": "about", "op": "eq", "value": "$current" });
    let filtered = |n| json!({ "limit": 3, "filter": [none(n)] });
    let mut slow = Vec::new();
    for (what, lists) in [
        (
            "ten without the item around them",
            (0..10)
                .map(|n| json!({ "limit": 3, "filter": [none(n), other] }))
                .collect(),
        ),
        (
            "one by title, two with a filter",
            vec![all, filtered(1), filtered(2)],
        ),
        (
            "next to the item by title, with a filter",
            vec![json!({ "near": true, "limit": 3, "sort": title, "filter": [none(1)] })],
        ),
        (
            "ten of what points at the item, by title",
            (0..10)
                .map(|n| json!({ "limit": 3, "offset": n, "sort": title, "filter": [points] }))
                .collect(),
        ),
        (
            "ten of what points at the item, with a filter",
            (0..10)
                .map(|n| json!({ "limit": 3, "filter": [points, none(n)] }))
                .collect(),
        ),
        (
            "three with a filter",
            vec![filtered(1), filtered(2), filtered(3)],
        ),
    ] {
        let cost = cost(&lists).await;
        // The difference is a few steps for each item, to count them.
        if cost > 2 * once {
            slow.push(format!("{what}: {cost} steps, and {once} for all items"));
        }
    }
    assert!(slow.is_empty(), "{slow:#?}");
}

/// Visitors send one for each page they open, and whoever saves waits behind it.
#[tokio::test]
async fn storing_a_page_view_does_not_look_at_every_post() {
    let (small, large) = (blog(150).await, blog(3000).await);
    let mut slow = Vec::new();
    for (i, (metric, slug)) in [
        ("view", Some("a post")),
        ("view", Some("pt/blog/p70")),
        ("view", Some("nothing/there")),
        ("view", Some("page7")),
        ("LCP", None),
    ]
    .into_iter()
    .enumerate()
    {
        let mut cost = Vec::new();
        for (_, app, steps, _, [_, item]) in [&small, &large] {
            sqlx::query("INSERT OR IGNORE INTO metric_sites VALUES (?)")
                .bind(SITE)
                .execute(&app.pool)
                .await
                .unwrap();
            let view = format!("12345678-1234-1234-1234-{i:012}");
            // One from the middle of all posts.
            let post = item.trim_start_matches("0TEM").trim_start_matches('0');
            let post = format!("blog/p{post}");
            let slug = slug.map(|slug| if slug == "a post" { &post } else { slug });
            let view = json!({ "view": view, "metric": metric, "value": 1, "slug": slug });
            let sent = Request::post(format!("/metrics/{SITE}"))
                .header(header::HOST, "localhost:4848")
                .header(header::ORIGIN, "http://localhost:4848")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(view.to_string()))
                .unwrap();
            steps.take();
            app.send(sent).await.expect(204);
            cost.push(steps.take());
        }
        if cost[1] > cost[0] + cost[0] / 5 + 20 {
            let of = slug.unwrap_or(metric);
            slow.push(format!("{of}: {} steps became {}", cost[0], cost[1]));
        }
    }
    assert!(slow.is_empty(), "{slow:#?}");
}
