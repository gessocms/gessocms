//! What takes effect at once and somebody else approves: that it is seen as it
//! will be, that nothing else goes online with it, and what becomes of one that
//! comes back.

use crate::testkit::{App, Person, Reply, SITE};
use gesso_db::schedules::moment;
use serde_json::{json, Value};

const HOUR: i64 = 3_600_000;

struct Team {
    app: App,
    olga: Person,
    eddie: Person,
    cleo: Person,
    rita: Person,
}

impl Team {
    async fn new() -> Self {
        Self::on(App::new().await).await
    }

    async fn on(app: App) -> Self {
        Self {
            olga: app.person("olga", "owner").await,
            eddie: app.person("eddie", "editor").await,
            cleo: app.person("cleo", "contributor").await,
            rita: app.person("rita", "reviewer").await,
            app,
        }
    }

    async fn page(&self, slug: &str) -> String {
        let page = self.app.page(slug).await;
        self.olga
            .publish(&format!("/pages/{page}"))
            .await
            .expect(200);
        page
    }

    async fn ask_for_approval(&self) {
        let on = json!({ "requireApproval": true });
        self.olga.put("/sites/s/policy", on).await.expect(200);
    }

    async fn one(&self, sql: &'static str) -> i64 {
        let found = sqlx::query_scalar(sql).fetch_one(&self.app.pool).await;
        found.unwrap()
    }

    /// How much news about a request that came back is still unread.
    async fn news(&self) -> i64 {
        let news = "SELECT count(*) FROM editorial_notifications WHERE read_at IS NULL
             AND kind IN ('request_declined', 'request_stale')";
        self.one(news).await
    }
}

async fn ask(by: &Person, kind: &str, target: &str, change: Value) -> Reply {
    let body = json!({ "kind": kind, "targetId": target, "change": change });
    by.post("/sites/s/reviews", body).await
}

async fn asked(by: &Person, kind: &str, target: &str, change: Value) -> Value {
    let made = ask(by, kind, target, change).await;
    assert_eq!(made.status.as_u16(), 201, "{kind}: {}", made.text);
    made.json()
}

async fn decide(by: &Person, request: &Value, action: &str) -> Reply {
    let path = format!("/reviews/{}", request["id"].as_str().unwrap());
    let body = json!({ "action": action, "digest": request["digest"], "note": "Because." });
    by.post(&path, body).await
}

async fn waits(person: &Person, kind: &str) -> Vec<Value> {
    let home = person.get("/sites/s/desk").await.expect(200).json();
    let all = home["waiting"].as_array().unwrap().clone();
    all.into_iter().filter(|one| one["kind"] == kind).collect()
}

fn rows(request: &Value) -> Vec<(String, Value, Value)> {
    let all = request["changes"].as_array().unwrap().iter();
    all.map(|row| {
        let path = row["path"].as_str().unwrap().to_owned();
        (path, row["before"].clone(), row["after"].clone())
    })
    .collect()
}

#[tokio::test]
async fn a_page_goes_offline_on_the_day_that_somebody_else_approved() {
    let team = Team::new().await;
    let page = team.page("market").await;
    team.ask_for_approval().await;
    let now = gesso_db::now_ms();
    let end = json!({ "endAt": moment(now + HOUR) });
    // Whoever only writes may ask for it as well.
    let request = asked(&team.cleo, "page.end", &page, end.clone()).await;
    assert_eq!(rows(&request)[0].1, Value::Null, "{request:#}");
    // Neither of the two may publish.
    assert_eq!(decide(&team.rita, &request, "approve").await.status, 403);
    decide(&team.cleo, &request, "withdraw").await.expect(200);

    let request = asked(&team.eddie, "page.end", &page, end).await;
    decide(&team.eddie, &request, "approve").await.expect(403);
    decide(&team.rita, &request, "approve").await.expect(200);
    let of = format!("/pages/{page}/end");
    let day = team.eddie.get(&of).await.expect(200).json();
    assert_eq!(day["endAt"], json!(moment(now + HOUR)));
    crate::publish::fire_due(&team.app.state, now + 2 * HOUR)
        .await
        .unwrap();
    let online = "SELECT count(*) FROM pages WHERE published_at IS NOT NULL";
    assert_eq!(team.one(online).await, 0);
}

#[tokio::test]
async fn an_approved_day_is_no_leave_for_another_day() {
    let team = Team::new().await;
    let page = team.page("market").await;
    team.ask_for_approval().await;
    let now = gesso_db::now_ms();
    let end = |hours: i64| json!({ "endAt": moment(now + hours * HOUR) });
    let request = asked(&team.eddie, "page.end", &page, end(5)).await;
    // Meanwhile somebody goes ahead with another day.
    let bypass = [(crate::policy::BYPASS_HEADER, "Legal%20asked%20for%20it")];
    let of = format!("/pages/{page}/end");
    let post = axum::http::Method::POST;
    team.olga
        .call_with(post, &of, end(7), &bypass)
        .await
        .expect(200);
    let path = format!("/reviews/{}", request["id"].as_str().unwrap());
    let seen = team.rita.get(&path).await.expect(200).json();
    assert_eq!(seen["outdated"], true);
    // It needs no words to send it back: only its age is wrong with it.
    let away = json!({ "action": "decline", "digest": request["digest"] });
    let sent = team.rita.post(&path, away).await.expect(200).json();
    assert_eq!(sent["status"], "stale", "{sent:#}");
    let back = waits(&team.eddie, "request_back").await;
    assert_eq!(back.len(), 1, "it comes back to whoever asked");
    assert_eq!(team.news().await, 1);
    // Once more, about what is there now. Then the old one is settled.
    let again = json!({ "endAt": moment(now + 5 * HOUR), "known": moment(now + 7 * HOUR) });
    let body = json!({ "kind": "page.end", "targetId": page, "change": again,
        "corrects": request["id"] });
    let made = team.eddie.post("/sites/s/reviews", body).await.expect(201);
    assert!(waits(&team.eddie, "request_back").await.is_empty());
    assert_eq!(team.news().await, 0);
    decide(&team.rita, &made.json(), "approve")
        .await
        .expect(200);
    let day = team.eddie.get(&of).await.expect(200).json();
    assert_eq!(day["endAt"], json!(moment(now + 5 * HOUR)));
}

#[tokio::test]
async fn only_whoever_was_asked_finds_it_on_home_with_the_day() {
    let team = Team::new().await;
    let olaf = team.app.person("olaf", "owner").await;
    let page = team.page("market").await;
    team.ask_for_approval().await;
    let end = json!({ "endAt": moment(gesso_db::now_ms() + HOUR) });
    let could = "/sites/s/reviews/reviewers?kind=page.end";
    let could = team.cleo.get(could).await.expect(200).json();
    let names: Vec<&str> = could["reviewers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|one| one["name"].as_str().unwrap())
        .collect();
    // Rita may not publish, and neither may whoever asks.
    assert_eq!(names, ["eddie", "olaf", "olga"]);
    let mut body = json!({ "kind": "page.end", "targetId": page, "change": end,
        "reviewers": [team.rita.id], "due_on": "2031-05-04" });
    team.cleo
        .post("/sites/s/reviews", body.clone())
        .await
        .expect(422);
    body["reviewers"] = json!([olaf.id]);
    let request = team.cleo.post("/sites/s/reviews", body).await.expect(201);
    let request = request.json();
    assert_eq!(request["dueOn"], "2031-05-04");
    assert_eq!(request["asked"][0]["name"], "olaf");
    let row = waits(&olaf, "request").await;
    assert_eq!(row[0]["dueOn"], "2031-05-04", "{row:?}");
    assert!(waits(&team.olga, "request").await.is_empty());
    // Anybody who may can still decide.
    decide(&team.olga, &request, "decline").await.expect(200);
    let back = waits(&team.cleo, "request_back").await;
    assert_eq!(
        (&back[0]["note"], &back[0]["by"]),
        (&json!("Because."), &json!("olga"))
    );
    let path = format!("/reviews/{}", request["id"].as_str().unwrap());
    let leave = json!({ "action": "leave", "digest": request["digest"] });
    team.eddie.post(&path, leave.clone()).await.expect(403);
    assert_eq!(team.news().await, 1);
    team.cleo.post(&path, leave).await.expect(200);
    assert!(waits(&team.cleo, "request_back").await.is_empty());
    assert_eq!(team.news().await, 0);
}

#[tokio::test]
async fn entries_get_another_order_unless_somebody_moves_them_first() {
    let team = Team::new().await;
    let made = json!({ "name": "Posts", "slug": "posts", "route": "posts" });
    let made = team.olga.post("/sites/s/collections", made).await;
    let list = made.expect(201).json()["id"].as_str().unwrap().to_owned();
    let mut ids = Vec::new();
    for slug in ["one", "two", "three"] {
        let item = json!({ "slug": slug, "status": "published", "data": { "title": slug } });
        let items = format!("/collections/{list}/items");
        let made = team.olga.post(&items, item);
        ids.push(made.await.expect(201).json()["id"].clone());
    }
    let order = json!({ "settings": { "sort": [{ "field": "position", "descending": false }] } });
    let _ = team
        .olga
        .patch(&format!("/collections/{list}"), order)
        .await;
    team.ask_for_approval().await;
    let first = json!({ "ids": [ids[2]], "after": null });
    // Whoever only writes hears that it can be asked for.
    let direct = format!("/collections/{list}/items/order");
    for person in [&team.cleo, &team.eddie] {
        let no = person.put(&direct, first.clone()).await.expect(409).json();
        assert_eq!(no["error"], "approval_required");
    }
    let request = asked(&team.eddie, "item.order", &list, first.clone()).await;
    let row = &rows(&request)[0];
    assert_eq!(
        (row.0.as_str(), &row.1, &row.2),
        ("order.three", &json!(3), &json!(1))
    );
    decide(&team.rita, &request, "approve").await.expect(200);
    let order = "SELECT position FROM items WHERE slug = 'three'";
    let top = "SELECT min(position) FROM items";
    assert_eq!(team.one(order).await, team.one(top).await);
    // The same change is not asked for a second time: it changes nothing.
    ask(&team.eddie, "item.order", &list, first)
        .await
        .expect(422);
}

#[tokio::test]
async fn the_first_pages_go_online_together_as_they_were_seen() {
    let team = Team::new().await;
    let (home, about) = (team.app.page("").await, team.app.page("about").await);
    team.ask_for_approval().await;
    let both = json!({ "ids": [home, about] });
    let request = asked(&team.cleo, "pages.publish", &home, both.clone()).await;
    assert_eq!(
        request["look"]["frames"].as_array().unwrap().len(),
        2,
        "{request:#}"
    );
    let rename = json!({ "title": "Other words" });
    let page = format!("/pages/{about}");
    team.cleo.patch(&page, rename).await.expect(200);
    decide(&team.eddie, &request, "approve").await.expect(409);
    let request = asked(&team.cleo, "pages.publish", &home, both).await;
    decide(&team.eddie, &request, "approve").await.expect(200);
    let online = "SELECT count(*) FROM pages WHERE published_at IS NOT NULL";
    assert_eq!(team.one(online).await, 2);
}

#[tokio::test]
async fn nobody_approves_pages_they_wrote_in() {
    let team = Team::new().await;
    let home = team.app.page("").await;
    let page = format!("/pages/{home}");
    let words = json!({ "title": "Words of Eddie" });
    team.eddie.patch(&page, words).await.expect(200);
    team.ask_for_approval().await;
    let request = asked(&team.cleo, "pages.publish", &home, json!({ "ids": [home] })).await;
    // The reviewer reads who wrote it, though somebody else asks.
    assert_eq!(request["waiting"][0]["name"], "eddie", "{request:#}");
    decide(&team.eddie, &request, "approve").await.expect(403);
    assert_eq!(why(&team.eddie, &request).await, ("edited".into(), false));
    decide(&team.olga, &request, "approve").await.expect(200);

    // Once everybody who may approve has written in it, it says so.
    for by in [&team.olga, &team.eddie] {
        let words = json!({ "title": format!("Words of {}", by.id) });
        by.patch(&page, words).await.expect(200);
    }
    let request = asked(&team.cleo, "pages.publish", &home, json!({ "ids": [home] })).await;
    assert_eq!(why(&team.olga, &request).await, ("edited".into(), true));
}

/// Why somebody cannot approve it, and whether nobody else can.
async fn why(by: &Person, request: &Value) -> (String, bool) {
    let path = format!("/reviews/{}", request["id"].as_str().unwrap());
    let view = by.get(&path).await.expect(200).json();
    (
        view["conflict"].as_str().unwrap_or_default().to_owned(),
        view["nobodyElse"].as_bool().unwrap(),
    )
}

#[tokio::test]
async fn own_details_wait_when_the_footer_has_them() {
    let app = App::new().await;
    crate::templates::apply(&app.pool, SITE, "portfolio")
        .await
        .unwrap();
    let team = Team::on(app).await;
    let start = team.olga.get("/sites/s/start").await.expect(200).json();
    let fact = start["facts"][0].clone();
    let mut look = team
        .olga
        .get("/sites/s/appearance")
        .await
        .expect(200)
        .json();
    look["footer"] =
        json!({ "show": true, "text": format!("Write to {}", fact["text"].as_str().unwrap()) });
    team.olga.put("/sites/s/appearance", look).await.expect(200);
    let home = start["pages"][0]["id"].as_str().unwrap();
    team.olga
        .publish(&format!("/pages/{home}"))
        .await
        .expect(200);
    team.ask_for_approval().await;
    let own = json!({ "facts": [{ "what": fact["what"], "was": fact["text"], "now": "rosa@flowers.test" }] });
    let direct = team.eddie.post("/sites/s/start/facts", own.clone()).await;
    assert_eq!(direct.expect(409).json()["error"], "approval_required");
    let request = asked(&team.cleo, "site.details", SITE, own).await;
    assert!(
        rows(&request)
            .iter()
            .any(|(_, _, now)| now == "Write to rosa@flowers.test"),
        "{request:#}"
    );
    let src = request["look"]["frames"][0]["src"].as_str().unwrap();
    let shown = team
        .olga
        .get(src.trim_start_matches("/api/editor"))
        .await
        .expect(200);
    assert!(shown.text.contains("rosa@flowers.test"), "{}", shown.text);
    let kept = "SELECT count(*) FROM site_appearance WHERE document LIKE '%rosa@%'";
    assert_eq!(team.one(kept).await, 0, "looking at it changes nothing");
    decide(&team.olga, &request, "approve").await.expect(200);
    assert_eq!(team.one(kept).await, 1);
    // The drafts have the words of whoever sent them.
    let wrote = format!(
        "SELECT count(*) FROM draft_editors WHERE user_id = '{}'",
        team.cleo.id
    );
    let wrote: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(wrote))
        .fetch_one(&team.app.pool)
        .await
        .unwrap();
    assert!(wrote > 0);

    // Taking them back is asked for in the same way.
    let start = team.cleo.get("/sites/s/start").await.expect(200).json();
    let filled = json!({ "id": start["filled"]["id"] });
    let request = asked(&team.cleo, "site.details.undo", SITE, filled).await;
    assert_eq!(team.one(kept).await, 1);
    decide(&team.olga, &request, "approve").await.expect(200);
    assert_eq!(team.one(kept).await, 0);
}

#[tokio::test]
async fn an_earlier_look_and_a_changed_content_type_are_asked_for() {
    let team = Team::new().await;
    team.page("").await;
    let mut look = team
        .olga
        .get("/sites/s/appearance")
        .await
        .expect(200)
        .json();
    for text in ["First", "Second"] {
        look["footer"] = json!({ "show": true, "text": text });
        let saved = team.olga.put("/sites/s/appearance", look).await;
        look = saved.expect(200).json();
    }
    let made = json!({ "name": "Posts", "slug": "posts", "route": "posts" });
    let made = team.olga.post("/sites/s/collections", made).await;
    let list = made.expect(201).json()["id"].as_str().unwrap().to_owned();
    let item = json!({ "slug": "one", "status": "published", "data": { "title": "One" } });
    let items = format!("/collections/{list}/items");
    let made = team.olga.post(&items, item);
    made.await.expect(201);
    for key in ["lead", "place"] {
        let field = json!({ "name": key, "key": key, "type": "text" });
        let path = format!("/collections/{list}/fields");
        team.olga.post(&path, field).await.expect(201);
    }
    let all = team.olga.get(&format!("/collections/{list}")).await;
    let mut order: Vec<Value> = (all.expect(200).json()["fields"].as_array().unwrap().iter())
        .map(|field| field["id"].clone())
        .collect();
    order.reverse();
    team.ask_for_approval().await;
    let versions = team.olga.get("/sites/s/appearance/versions").await;
    let versions = versions.expect(200).json();
    let before = versions["versions"][1]["id"].clone();
    for (kind, target, change) in [
        ("appearance.restore", SITE, json!({ "version": before })),
        (
            "collection.update",
            list.as_str(),
            json!({ "route": "news" }),
        ),
        ("field.order", list.as_str(), json!({ "ids": order })),
    ] {
        let request = asked(&team.eddie, kind, target, change).await;
        decide(&team.olga, &request, "approve").await.expect(200);
    }
    let now = team
        .olga
        .get("/sites/s/appearance")
        .await
        .expect(200)
        .json();
    assert_eq!(now["footer"]["text"], "First");
    let turned = "SELECT (SELECT position FROM fields WHERE key = 'place')
        < (SELECT position FROM fields WHERE key = 'lead')";
    assert_eq!(team.one(turned).await, 1);
    let route = "SELECT count(*) FROM collections WHERE route = 'news'";
    assert_eq!(team.one(route).await, 1);
}

#[tokio::test]
async fn words_in_other_languages_a_post_and_a_picture_are_asked_for() {
    let team = Team::new().await;
    team.page("").await;
    let more = json!({ "languages": ["pt"] });
    team.olga.patch("/sites/s", more).await.expect(200);
    let form = json!({ "title": "Survey", "fields": [{ "label": "Name", "kind": "text", "required": true }] });
    let form = team.olga.post("/sites/s/forms", form).await;
    let form = form.expect(201).json()["id"].as_str().unwrap().to_owned();
    let picture = team.olga.upload(9).await["id"].as_str().unwrap().to_owned();
    let made = json!({ "name": "Posts", "slug": "posts", "route": "posts" });
    let made = team.olga.post("/sites/s/collections", made).await;
    let list = made.expect(201).json()["id"].as_str().unwrap().to_owned();
    let post = json!({ "slug": "one", "status": "published", "data": { "title": "One" } });
    let items = format!("/collections/{list}/items");
    let post = team.olga.post(&items, post).await.expect(201).json();
    let post = post["id"].as_str().unwrap().to_owned();
    team.ask_for_approval().await;
    let look = team.olga.get("/sites/s/appearance").await;
    let revision = look.expect(200).json()["revision"].clone();
    let end = moment(gesso_db::now_ms() + HOUR);
    for (kind, target, change, holds) in [
        (
            "menu.words",
            SITE,
            json!({ "lang": "pt", "words": { "revision": revision, "footer": "Volte logo" } }),
            "SELECT count(*) FROM site_appearance WHERE document LIKE '%Volte logo%'",
        ),
        (
            "form.words",
            form.as_str(),
            json!({ "lang": "pt", "words": { "title": "Pesquisa", "fields": [{ "label": "Nome" }] } }),
            "SELECT count(*) FROM forms WHERE words LIKE '%Pesquisa%'",
        ),
        (
            "media.describe",
            picture.as_str(),
            json!({ "alt": "A grey wall" }),
            "SELECT count(*) FROM media WHERE alt = 'A grey wall'",
        ),
        (
            "item.end",
            post.as_str(),
            json!({ "endAt": end }),
            "SELECT count(*) FROM audit_log WHERE event = 'item.end.plan'",
        ),
    ] {
        let request = asked(&team.cleo, kind, target, change).await;
        assert!(!rows(&request).is_empty(), "{kind}: {request:#}");
        // No page is in that language yet, and one in another would mislead.
        assert!(
            request["look"]["frames"][0].is_null(),
            "{kind}: {request:#}"
        );
        assert_eq!(team.one(holds).await, 0, "{kind} waits");
        let picture = request["look"]["picture"].as_str();
        assert_eq!(picture.is_some(), kind == "media.describe", "{request:#}");
        decide(&team.cleo, &request, "approve").await.expect(403);
        decide(&team.olga, &request, "approve").await.expect(200);
        assert_eq!(team.one(holds).await, 1, "{kind} is carried out");
    }
}

async fn seen(by: &Person, request: &Value) -> Value {
    let path = format!("/reviews/{}", request["id"].as_str().unwrap());
    by.get(&path).await.expect(200).json()
}

const PAST: [(&str, &str); 1] = [(crate::policy::BYPASS_HEADER, "Legal%20asked%20for%20it")];

/// A list with entries that say this about their size, in a text.
async fn sizes(team: &Team, sizes: &[&str]) -> (String, String, Vec<String>) {
    let id = |made: Reply| made.expect(201).json()["id"].as_str().unwrap().to_owned();
    let list = json!({ "name": "Posts", "slug": "posts", "route": "posts" });
    let list = id(team.olga.post("/sites/s/collections", list).await);
    let field = json!({ "name": "Size", "key": "size", "type": "text" });
    let fields = format!("/collections/{list}/fields");
    let field = id(team.olga.post(&fields, field).await);
    let mut items = Vec::new();
    for (n, size) in sizes.iter().enumerate() {
        let item = json!({ "slug": format!("p{n}"), "status": "published",
            "data": { "title": format!("Post {n}"), "size": size } });
        let path = format!("/collections/{list}/items");
        items.push(id(team.olga.post(&path, item).await));
    }
    (list, field, items)
}

#[tokio::test]
async fn no_more_values_are_lost_than_the_reviewer_read() {
    let team = Team::new().await;
    let (_, field, items) = sizes(&team, &["big", "12", "13"]).await;
    team.ask_for_approval().await;
    let number = json!({ "type": "number" });
    ask(&team.olga, "field.update", &field, number)
        .await
        .expect(409);
    let number = json!({ "type": "number", "accept_loss": true });
    let request = asked(&team.eddie, "field.update", &field, number.clone()).await;
    let read = seen(&team.olga, &request).await;
    assert_eq!(read["look"]["loss"]["lost"], 1, "{read:#}");
    assert_eq!(read["look"]["loss"]["examples"][0]["value"], "big");
    let bigger = json!({ "data": { "title": "Post 1", "size": "very big" } });
    let patch = axum::http::Method::PATCH;
    let item = format!("/items/{}", items[1]);
    let done = team.olga.call_with(patch, &item, bigger, &PAST).await;
    done.expect(200);
    assert_eq!(seen(&team.olga, &request).await["outdated"], true);
    decide(&team.olga, &request, "approve").await.expect(409);
    let left = "SELECT count(*) FROM items WHERE data_json ->> '$.size' IS NOT NULL";
    assert_eq!(team.one(left).await, 3);
    // Sent again, it is for what is there now.
    let request = asked(&team.eddie, "field.update", &field, number).await;
    let read = seen(&team.olga, &request).await;
    assert_eq!(read["look"]["loss"]["lost"], 2, "{read:#}");
    decide(&team.olga, &request, "approve").await.expect(200);
    assert_eq!(team.one(left).await, 1);
}

/// The Start screen sends each detail on its own, and a name and a description
/// can be sent one after the other.
#[tokio::test]
async fn another_part_of_the_same_thing_does_not_take_the_place_of_the_first() {
    let team = Team::new().await;
    let (list, _, _) = sizes(&team, &["big"]).await;
    let picture = team.olga.upload(9).await["id"].as_str().unwrap().to_owned();
    team.ask_for_approval().await;
    let status = |request: &Value| {
        let sql = "SELECT status FROM review_requests WHERE id = ?";
        let status = sqlx::query_scalar::<_, String>(sql);
        status.bind(request["id"].as_str().unwrap().to_owned())
    };
    for (kind, target, one, other) in [
        (
            "collection.update",
            list.as_str(),
            json!({ "name": "News" }),
            json!({ "description": "All the news" }),
        ),
        (
            "media.describe",
            picture.as_str(),
            json!({ "alt": "A wall" }),
            json!({ "name": "wall.png" }),
        ),
    ] {
        let first = asked(&team.cleo, kind, target, one.clone()).await;
        let second = asked(&team.cleo, kind, target, other.clone()).await;
        assert_eq!(waits(&team.olga, "request").await.len(), 2, "{kind}");
        // Both of them at once say all that the two said.
        let mut both = one;
        for (part, value) in other.as_object().unwrap() {
            both[part] = value.clone();
        }
        // Each is approved for itself.
        for request in [&first, &second] {
            decide(&team.olga, request, "approve").await.expect(200);
        }
        for (part, value) in both.as_object_mut().unwrap() {
            *value = json!(format!("{part}, once more"));
        }
        let third = asked(&team.cleo, kind, target, json!({ "name": both["name"] })).await;
        let all = asked(&team.cleo, kind, target, both).await;
        let told = status(&third).fetch_one(&team.app.pool).await.unwrap();
        assert_eq!(told, "withdrawn", "{kind}");
        decide(&team.olga, &all, "approve").await.expect(200);
    }
}

#[tokio::test]
async fn a_request_of_an_older_kind_leaves_home_as_well() {
    let team = Team::new().await;
    let page = team.page("market").await;
    team.ask_for_approval().await;
    let look = team.eddie.get("/sites/s/appearance").await;
    let mut look = look.expect(200).json();
    look["footer"] = json!({ "show": true, "text": "Hello" });
    let mut back = Vec::new();
    for (kind, target, change) in [
        ("page.unpublish", page.as_str(), Value::Null),
        ("page.trash", page.as_str(), Value::Null),
        ("appearance.update", "", look),
    ] {
        let request = asked(&team.eddie, kind, target, change).await;
        decide(&team.olga, &request, "decline").await.expect(200);
        back.push(request);
    }
    assert_eq!(waits(&team.eddie, "request_back").await.len(), 3);
    decide(&team.eddie, &back[1], "leave").await.expect(200);
    // The same once more stands for the one that came back.
    let again = asked(&team.eddie, "page.unpublish", &page, Value::Null).await;
    let left = waits(&team.eddie, "request_back").await;
    assert_eq!(left.len(), 1, "{left:?}");
    assert_eq!(left[0]["reviewId"], back[2]["id"], "{left:?}");
    decide(&team.olga, &again, "approve").await.expect(200);
}

/// Whoever may go ahead without an approval may also take the request of
/// somebody else away. That is not done behind their back.
#[tokio::test]
async fn whoever_asked_hears_that_somebody_else_took_the_request_away() {
    let team = Team::new().await;
    let page = team.page("market").await;
    team.ask_for_approval().await;
    let request = asked(&team.eddie, "page.unpublish", &page, Value::Null).await;
    decide(&team.olga, &request, "withdraw").await.expect(200);
    let news = waits(&team.eddie, "request_declined").await;
    assert_eq!(news.len(), 1);
    assert_eq!(news[0]["by"], "olga");
    assert_eq!(seen(&team.eddie, &request).await["note"], "Because.");
}

#[tokio::test]
async fn a_day_that_is_over_cannot_be_approved() {
    let team = Team::new().await;
    let page = team.page("market").await;
    team.ask_for_approval().await;
    // Long enough to ask before it is over, also on a busy computer.
    let end = json!({ "endAt": moment(gesso_db::now_ms() + 2000) });
    let request = asked(&team.eddie, "page.end", &page, end.clone()).await;
    tokio::time::sleep(std::time::Duration::from_millis(2100)).await;
    assert_eq!(seen(&team.olga, &request).await["outdated"], true);
    // Whoever sends such a day is told what to do.
    let late = ask(&team.eddie, "page.end", &page, end)
        .await
        .expect(422)
        .json();
    assert_eq!(late["field"], "endAt", "{late}");
}

#[tokio::test]
async fn one_of_two_reviewers_decides_and_one_of_two_people_must_be_allowed() {
    let team = Team::new().await;
    let page = team.page("market").await;
    team.ask_for_approval().await;
    let end = |hours: i64| json!({ "endAt": moment(gesso_db::now_ms() + hours * HOUR) });
    let request = asked(&team.eddie, "page.end", &page, end(1)).await;
    let (one, other) = tokio::join!(
        decide(&team.rita, &request, "approve"),
        decide(&team.olga, &request, "approve")
    );
    let mut both = [one.status.as_u16(), other.status.as_u16()];
    both.sort_unstable();
    assert_eq!(both, [200, 409]);
    // Whoever asked loses the right to publish meanwhile.
    let request = asked(&team.eddie, "page.end", &page, end(2)).await;
    sqlx::query("UPDATE users SET role = 'contributor' WHERE id = ?")
        .bind(&team.eddie.id)
        .execute(&team.app.pool)
        .await
        .unwrap();
    decide(&team.rita, &request, "approve").await.expect(403);
    decide(&team.olga, &request, "approve").await.expect(200);
}

/// Looking at what a change would do leaves nothing behind.
#[tokio::test]
async fn asking_for_the_first_pages_puts_nothing_online_and_tells_no_webhook() {
    let team = Team::new().await;
    let page = team.app.page("two").await;
    team.ask_for_approval().await;
    let hooks = "SELECT count(*) FROM webhook_deliveries";
    let before = team.one(hooks).await;
    let ids = json!({ "ids": [page], "menu": true });
    asked(&team.eddie, "pages.publish", &page, ids).await;
    assert_eq!(team.one(hooks).await, before);
    let online = "SELECT count(*) FROM pages WHERE published_at IS NOT NULL";
    assert_eq!(team.one(online).await, 0);
    let log = "SELECT count(*) FROM audit_log WHERE event LIKE 'page.publish%'";
    assert_eq!(team.one(log).await, 0);
    let left = "SELECT count(*) FROM temp.sqlite_schema";
    assert_eq!(team.one(left).await, 0);
}

/// A list of posts with a published one, and the path of its items.
async fn posts(team: &Team, fields: &[Value]) -> (String, String) {
    let made = json!({ "name": "Posts", "slug": "posts", "route": "posts" });
    let made = team.olga.post("/sites/s/collections", made).await;
    let list = id(&made.expect(201));
    for field in fields {
        let path = format!("/collections/{list}/fields");
        team.olga.post(&path, field.clone()).await.expect(201);
    }
    let items = format!("/collections/{list}/items");
    (list, items)
}

fn id(made: &Reply) -> String {
    made.json()["id"].as_str().unwrap().to_owned()
}

/// A draft with these values.
async fn draft(team: &Team, items: &str, slug: &str, mut data: Value) -> String {
    data["title"] = json!(slug);
    let item = json!({ "slug": slug, "status": "draft", "data": data });
    id(&team.olga.post(items, item).await.expect(201))
}

async fn write(team: &Team, item: &str, set: Value) {
    let path = format!("/items/{item}");
    let now = team.olga.get(&path).await.expect(200).json();
    let edit = json!({ "base": now["revision"], "set": set });
    team.olga.patch(&path, edit).await.expect(200);
}

#[tokio::test]
async fn a_field_goes_only_with_the_values_it_had_when_somebody_asked() {
    let team = Team::new().await;
    let field = |key: &str| json!({ "name": key, "key": key, "type": "text" });
    let (list, items) = posts(&team, &[field("lead"), field("place")]).await;
    let one = draft(&team, &items, "one", json!({ "lead": "Old" })).await;
    let two = draft(&team, &items, "two", json!({})).await;
    team.ask_for_approval().await;
    let all = team.olga.get(&format!("/collections/{list}")).await;
    let all = all.expect(200).json();
    let mut fields = all["fields"].as_array().unwrap().iter();
    let lead = fields.find(|field| field["key"] == "lead").unwrap()["id"].clone();
    let lead = lead.as_str().unwrap();
    let with = "SELECT count(*) FROM items WHERE json_extract(data_json, '$.lead') IS NOT NULL";
    // A value more, and another one: neither was there when somebody asked.
    for (item, now) in [(&two, 2), (&one, 2)] {
        let request = asked(&team.eddie, "field.delete", lead, Value::Null).await;
        write(&team, item, json!({ "lead": "Written meanwhile" })).await;
        decide(&team.olga, &request, "approve").await.expect(409);
        assert_eq!(team.one(with).await, now, "nothing is deleted");
        let path = format!("/reviews/{}", request["id"].as_str().unwrap());
        let seen = team.olga.get(&path).await.expect(200).json();
        assert_eq!(seen["status"], "stale");
    }
    // What somebody writes in other fields is not in the way.
    let request = asked(&team.eddie, "field.delete", lead, Value::Null).await;
    write(&team, &one, json!({ "place": "Lisbon" })).await;
    decide(&team.olga, &request, "approve").await.expect(200);
    assert_eq!(team.one(with).await, 0);
    let place = "SELECT count(*) FROM items WHERE json_extract(data_json, '$.place') = 'Lisbon'";
    assert_eq!(team.one(place).await, 1);
}

#[tokio::test]
async fn an_item_is_taken_only_out_of_those_that_pointed_at_it() {
    let team = Team::new().await;
    let related = json!({ "name": "Related", "key": "related", "type": "ref",
        "options": { "collection": "posts" } });
    let (_, items) = posts(&team, &[related]).await;
    let gone = draft(&team, &items, "gone", json!({})).await;
    let first = draft(&team, &items, "first", json!({ "related": gone })).await;
    let later = draft(&team, &items, "later", json!({})).await;
    team.ask_for_approval().await;
    let detach = json!({ "detach": true });
    let points = "SELECT count(*) FROM items WHERE json_extract(data_json, '$.related') <> ''";
    let request = asked(&team.eddie, "item.delete", &gone, detach.clone()).await;
    write(&team, &later, json!({ "related": gone })).await;
    decide(&team.olga, &request, "approve").await.expect(409);
    assert_eq!(team.one(points).await, 2, "nothing is emptied");
    let trash = "SELECT count(*) FROM items WHERE deleted_at IS NOT NULL";
    assert_eq!(team.one(trash).await, 0);
    // Another title of one that points at it is not in the way.
    let request = asked(&team.eddie, "item.delete", &gone, detach).await;
    write(&team, &first, json!({ "title": "Another title" })).await;
    decide(&team.olga, &request, "approve").await.expect(200);
    assert_eq!((team.one(points).await, team.one(trash).await), (0, 1));
}
