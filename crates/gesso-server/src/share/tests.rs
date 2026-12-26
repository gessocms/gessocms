//! What a link shows to a guest, and everything that it must not.

use crate::testkit::{App, Person, Reply};
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{header, Method, Request};
use gesso_core::content::new_id;
use serde_json::{json, Value};
use std::net::SocketAddr;

mod news;
mod strangers;

struct Desk {
    app: App,
    owner: Person,
    posts: String,
}

fn id(body: &Value) -> String {
    body["id"].as_str().unwrap().to_owned()
}

impl Desk {
    /// A site with posts at `/blog/`.
    async fn new() -> Self {
        Self::over(App::new().await).await
    }

    async fn over(app: App) -> Self {
        let owner = app.person("olga", "owner").await;
        let posts = owner.post("/sites/s/collections", json!({ "name": "Posts" }));
        let posts = id(&posts.await.expect(201).json());
        for field in [
            json!({ "name": "Body", "key": "body", "type": "richtext" }),
            json!({ "name": "Cover", "key": "cover", "type": "image" }),
        ] {
            let path = format!("/collections/{posts}/fields");
            owner.post(&path, field).await.expect(201);
        }
        let path = format!("/collections/{posts}");
        let route = json!({ "route": "blog" });
        owner.patch(&path, route).await.expect(200);
        Self { app, owner, posts }
    }

    async fn draft(&self, data: Value) -> String {
        let path = format!("/collections/{}/items", self.posts);
        let made = self.owner.post(&path, json!({ "data": data })).await;
        id(&made.expect(201).json())
    }

    async fn publish(&self, kind: &str, id: &str) {
        let path = format!("/{kind}/{id}/publish");
        self.owner.post(&path, json!({})).await.expect(200);
    }

    async fn page(&self, slug: &str, children: Value) -> String {
        let page = self.app.page(slug).await;
        let tree = json!({ "id": new_id(), "kind": "page", "children": children });
        sqlx::query("UPDATE pages SET tree_json = ? WHERE id = ?")
            .bind(tree.to_string())
            .bind(&page)
            .execute(&self.app.pool)
            .await
            .unwrap();
        page
    }

    /// Path of a new link without the slash at the end, and its id.
    async fn link(&self, by: &Person, of: &str, wish: Value) -> (String, String) {
        let made = by.post(&format!("{of}/preview-links"), wish).await;
        let made = made.expect(201).json();
        let url = made["url"].as_str().unwrap();
        let path = url.strip_prefix("http://localhost:4848").unwrap();
        (path.trim_end_matches('/').to_owned(), id(&made))
    }

    async fn guest(&self, path: &str) -> Reply {
        self.guest_with(path, "").await
    }

    async fn guest_with(&self, path: &str, cookie: &str) -> Reply {
        let request = Request::get(path)
            .header(header::HOST, "localhost:4848")
            .header(header::COOKIE, cookie);
        self.app.send(request.body(Body::empty()).unwrap()).await
    }

    async fn say(&self, link: &str, said: Value) -> Reply {
        self.say_from(0, link, said).await
    }

    /// From another address each, so that only the limits of the link count.
    async fn say_from(&self, guest: u8, link: &str, said: Value) -> Reply {
        let peer = SocketAddr::from(([192, 0, 2, guest], 1));
        let request = Request::post(format!("{link}/_comments"))
            .header(header::HOST, "localhost:4848")
            .header(header::ORIGIN, "http://localhost:4848")
            .header(header::CONTENT_TYPE, "application/json")
            .extension(ConnectInfo(peer));
        let request = request.body(Body::from(said.to_string())).unwrap();
        self.app.send(request).await
    }
}

fn list(config: Value) -> Value {
    json!({ "id": "l", "kind": "collection-list",
        "binding": { "collection": "posts", "list": config },
        "children": [{ "id": "t", "kind": "text",
            "binding": { "collection": "posts", "field": "$title" } }] })
}

fn text(words: &str) -> Value {
    json!({ "id": new_id(), "kind": "text", "text": words })
}

fn week() -> Value {
    json!({ "days": 7 })
}

#[tokio::test]
async fn a_link_to_a_page_shows_its_draft_and_no_other() {
    let desk = Desk::new().await;
    let out = desk.draft(json!({ "title": "Out already" })).await;
    desk.publish("items", &out).await;
    desk.draft(json!({ "title": "Still secret" })).await;
    let page = desk.page("news", json!([text("First words"), list(json!({}))]));
    let page = page.await;
    desk.page("plans", json!([text("Nobody knows")])).await;
    let (link, _) = desk
        .link(&desk.owner, &format!("/pages/{page}"), week())
        .await;

    let around = desk.guest(&format!("{link}/")).await.expect(200);
    assert!(around.text.contains(&format!("src=\"{link}/_page/news/\"")));
    let policy = around.headers["content-security-policy"].to_str().unwrap();
    assert!(policy.contains("frame-ancestors 'none'") && !policy.contains("unsafe"));
    let shown = desk.guest(&format!("{link}/_page/news/")).await.expect(200);
    assert!(shown.text.contains("First words") && shown.text.contains("Out already"));
    assert!(!shown.text.contains("Still secret") && !shown.text.contains("plans"));
    for reply in [&around, &shown] {
        assert_eq!(
            reply.headers["x-robots-tag"],
            "noindex, nofollow, noarchive"
        );
        assert_eq!(reply.headers["cache-control"], "no-store");
        assert_eq!(reply.headers["referrer-policy"], "same-origin");
    }
    let policy = shown.headers["content-security-policy"].to_str().unwrap();
    assert!(
        policy.contains("sandbox") && !policy.contains("script"),
        "{policy}"
    );

    // The draft as it is today.
    let tree = json!({ "id": new_id(), "kind": "page", "children": [text("Second thoughts")] });
    sqlx::query("UPDATE pages SET tree_json = ? WHERE id = ?")
        .bind(tree.to_string())
        .bind(&page)
        .execute(&desk.app.pool)
        .await
        .unwrap();
    let shown = desk.guest(&format!("{link}/_page/news/")).await.expect(200);
    assert!(shown.text.contains("Second thoughts"));

    // A page that exists and one that does not get the same answer.
    let plans = desk
        .guest(&format!("{link}/_page/plans/"))
        .await
        .expect(404);
    let nowhere = desk.guest(&format!("{link}/_page/nowhere/")).await;
    assert_eq!(plans.text, nowhere.expect(404).text);
    desk.guest(&format!("{link}/_page/blog/still-secret/"))
        .await
        .expect(404);
    desk.guest(&format!("{link}/_page/")).await.expect(404);
}

#[tokio::test]
async fn a_link_to_an_item_shows_it_with_pictures_among_what_is_live() {
    let desk = Desk::new().await;
    let cover = desk.owner.upload(9).await;
    let src = cover["src"].as_str().unwrap();
    let body = format!(
        "<p><a href=\"/blog/\">All</a> <a href=\"https://other.test/\">Else</a></p>\
         <figure><img src=\"{src}\" alt=\"Oak\"></figure>"
    );
    let post = desk
        .draft(json!({ "title": "First", "body": body, "cover": cover["id"] }))
        .await;
    let (link, _) = desk
        .link(&desk.owner, &format!("/items/{post}"), week())
        .await;
    let shown = desk.guest(&format!("{link}/_page/blog/first/")).await;
    let shown = shown.expect(200).text;
    assert!(
        shown.contains("First") && shown.contains("alt=\"Oak\""),
        "{shown}"
    );
    assert!(
        shown.contains(&format!("href=\"{link}/_page/blog/\"")),
        "{shown}"
    );
    assert!(shown.contains("target=\"_blank\""));
    desk.guest(src).await.expect(200);

    // Without a page of its own there is nothing to link to.
    let path = format!("/collections/{}", desk.posts);
    desk.owner
        .patch(&path, json!({ "route": null }))
        .await
        .expect(200);
    let of = format!("/items/{post}/preview-links");
    desk.owner.post(&of, week()).await.expect(409);
    desk.guest(&format!("{link}/")).await.expect(404);
}

#[tokio::test]
async fn a_link_to_the_site_shows_every_draft_but_not_the_trash() {
    let desk = Desk::new().await;
    for n in 1..=5 {
        desk.draft(json!({ "title": format!("Post {n}") })).await;
    }
    let gone = desk.draft(json!({ "title": "Thrown away" })).await;
    let trashed = desk.owner.delete(&format!("/items/{gone}")).await;
    assert!(trashed.status.is_success(), "{}", trashed.text);
    let children = json!([
        text("About us"),
        list(json!({ "per_page": 2, "sort": [{ "field": "$title" }] }))
    ]);
    let about = desk.page("about", children).await;
    let (link, _) = desk.link(&desk.owner, "/sites/s", week()).await;

    // There is no front page yet, so it starts at the first one.
    let around = desk.guest(&format!("{link}/")).await.expect(200);
    assert!(around.text.contains("/_page/about/"));
    let shown = desk
        .guest(&format!("{link}/_page/about/"))
        .await
        .expect(200);
    assert!(shown.text.contains("About us") && shown.text.contains("Post 1"));
    assert!(!shown.text.contains("Thrown away"));
    let second = format!("{link}/_page/about/page/2/");
    let shown = desk.guest(&second).await.expect(200);
    assert!(shown.text.contains("Post 3") && !shown.text.contains("Post 1"));
    assert!(
        shown
            .text
            .contains(&format!("href=\"{link}/_page/about/page/3/\"")),
        "{}",
        shown.text
    );
    desk.guest(&format!("{link}/_page/about/page/9/"))
        .await
        .expect(404);
    let shown = desk.guest(&format!("{link}/_page/blog/post-2/")).await;
    assert!(shown.expect(200).text.contains("Post 2"));
    desk.guest(&format!("{link}/_page/blog/thrown-away/"))
        .await
        .expect(404);
    let nothing_live: i64 =
        sqlx::query_scalar("SELECT count(*) FROM pages WHERE published_at IS NOT NULL AND id = ?")
            .bind(&about)
            .fetch_one(&desk.app.pool)
            .await
            .unwrap();
    assert_eq!(nothing_live, 0);
}

#[tokio::test]
async fn a_link_ends_with_its_time_its_maker_or_by_hand() {
    let desk = Desk::new().await;
    let page = desk.page("news", json!([text("Words")])).await;
    let of = format!("/pages/{page}");
    let ed = desk.app.person("ed", "editor").await;
    let eve = desk.app.person("eve", "editor").await;
    let (link, first) = desk.link(&ed, &of, week()).await;
    let shown = format!("{link}/_page/news/");
    desk.guest(&shown).await.expect(200);

    // Only a hash is stored, and the list never has the address.
    let secret = link.rsplit('/').next().unwrap();
    let listed = desk
        .owner
        .get(&format!("{of}/preview-links"))
        .await
        .expect(200);
    assert!(!listed.text.contains(secret) && listed.text.contains(&first));
    let stored: Vec<u8> = sqlx::query_scalar("SELECT token_hash FROM preview_links")
        .fetch_one(&desk.app.pool)
        .await
        .unwrap();
    assert_eq!(stored, crate::auth::hash_secret(secret));

    let set_role = |role: &'static str| {
        let (pool, id) = (desk.app.pool.clone(), ed.id.clone());
        async move {
            sqlx::query("UPDATE users SET role = ? WHERE id = ?")
                .bind(role)
                .bind(id)
                .execute(&pool)
                .await
                .unwrap();
        }
    };
    set_role("reviewer").await;
    desk.guest(&shown).await.expect(404);
    set_role("editor").await;
    desk.guest(&shown).await.expect(200);

    sqlx::query("UPDATE preview_links SET expires_at = created_at")
        .execute(&desk.app.pool)
        .await
        .unwrap();
    let ended = desk.guest(&format!("{link}/")).await.expect(404);
    let unknown = desk.guest("/_preview/none/").await.expect(404);
    assert_eq!(ended.text, unknown.text);

    // Everybody withdraws their own, and who publishes all of them.
    let (link, second) = desk.link(&ed, &of, week()).await;
    let withdraw = format!("/preview-links/{second}");
    let role = eve.delete(&withdraw).await;
    assert_eq!(role.status.as_u16() == 204, can_publish("editor"));
    if !can_publish("editor") {
        ed.delete(&withdraw).await.expect(204);
    }
    desk.guest(&format!("{link}/")).await.expect(404);
    ed.delete(&withdraw).await.expect(404);

    // And with the draft.
    let (link, _) = desk.link(&desk.owner, &of, week()).await;
    sqlx::query("DELETE FROM pages WHERE id = ?")
        .bind(&page)
        .execute(&desk.app.pool)
        .await
        .unwrap();
    desk.guest(&format!("{link}/")).await.expect(404);
    assert_eq!(desk.app.events("preview_link.%").await.len(), 4);
}

fn can_publish(role: &str) -> bool {
    use gesso_core::roles::{Permission, Role};
    Role::parse(role).unwrap().can(Permission::Publish)
}

#[tokio::test]
async fn who_may_share_what() {
    let desk = Desk::new().await;
    let page = desk.page("news", json!([])).await;
    let of = format!("/pages/{page}/preview-links");
    for role in ["reviewer", "viewer"] {
        let person = desk.app.person(role, role).await;
        person.get(&of).await.expect(403);
        person.post(&of, week()).await.expect(403);
        let site = "/sites/s/preview-links";
        person.post(site, week()).await.expect(403);
    }
    let bad = [
        json!({ "days": 0 }),
        json!({ "days": 91 }),
        json!({ "days": 7, "password": "short" }),
        json!({ "days": 7, "token": "mine" }),
    ];
    for wish in bad {
        desk.owner.post(&of, wish).await.expect(422);
    }
}

#[tokio::test]
async fn a_password_is_asked_for_before_anything_is_said() {
    let desk = Desk::new().await;
    let page = desk.page("news", json!([text("Words")])).await;
    let wish = json!({ "days": 7, "password": "open sesame", "comments": true });
    let (link, _) = desk
        .link(&desk.owner, &format!("/pages/{page}"), wish)
        .await;
    let framed = format!("{link}/_page/news/");
    let asked = desk.guest(&format!("{link}/")).await.expect(401);
    assert!(!asked.text.contains("Studio") && asked.text.contains("type=\"password\""));
    desk.guest(&framed).await.expect(401);
    desk.guest(&format!("{link}/_comments?path=news"))
        .await
        .expect(401);

    let open = format!("{link}/_open");
    let own = "http://localhost:4848";
    let wrong = desk
        .app
        .visit(Method::POST, &open, "password=wrong+one", own)
        .await;
    assert!(wrong.expect(401).headers.get(header::SET_COOKIE).is_none());
    let right = "password=open+sesame";
    let elsewhere = "https://evil.test";
    desk.app
        .visit(Method::POST, &open, right, elsewhere)
        .await
        .expect(403);
    let opened = desk
        .app
        .visit(Method::POST, &open, right, own)
        .await
        .expect(303);
    let cookie = opened.headers[header::SET_COOKIE].to_str().unwrap();
    assert!(cookie.contains("HttpOnly") && cookie.contains(&format!("Path={link};")));
    let cookie = cookie.split(';').next().unwrap();
    desk.guest_with(&framed, cookie).await.expect(200);

    // Neither another link nor a guess gets in with it.
    let wish = json!({ "days": 7, "password": "open sesame" });
    let (other, _) = desk
        .link(&desk.owner, &format!("/pages/{page}"), wish)
        .await;
    let other = format!("{other}/_page/news/");
    desk.guest_with(&other, cookie).await.expect(401);
    // The first lock is a second long, and a busy machine can take that long
    // for one guess. The next ones are longer.
    let mut wrong = 0;
    while (desk
        .app
        .visit(Method::POST, &open, "password=no", own)
        .await)
        .status
        == 401
    {
        wrong += 1;
        assert!(wrong < 12, "nothing stops the guesses");
    }
    assert!(wrong > 5, "{wrong}");
    let locked = desk.app.visit(Method::POST, &open, right, own).await;
    assert!(locked.expect(429).headers.contains_key("retry-after"));
}

#[tokio::test]
async fn guests_talk_with_the_team_and_read_nothing_else() {
    let desk = Desk::new().await;
    let page = desk.page("news", json!([text("Words")])).await;
    let of = format!("/pages/{page}");
    let private = json!({ "body": "Not for guests" });
    let comments = format!("{of}/comments");
    desk.owner.post(&comments, private).await.expect(200);
    let (quiet, _) = desk.link(&desk.owner, &of, week()).await;
    let said = json!({ "path": "news", "name": "Gus", "body": "Lovely" });
    desk.say(&quiet, said.clone()).await.expect(403);

    let wish = json!({ "days": 7, "comments": true });
    let (link, _) = desk.link(&desk.owner, &of, wish.clone()).await;
    let talk = format!("{link}/_comments?path=news");
    assert_eq!(
        desk.guest(&talk).await.expect(200).json(),
        json!({ "threads": [] })
    );
    let answer = desk.say(&link, said.clone()).await.expect(200).json();
    let thread = answer["threads"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(answer["threads"][0]["messages"][0]["guest"], true);

    let team = desk.owner.get(&comments).await.expect(200).json();
    let threads = team["threads"].as_array().unwrap();
    assert_eq!(threads.len(), 2);
    let theirs = threads.iter().find(|t| t["id"] == *thread).unwrap();
    assert_eq!(theirs["shared"], true);
    assert_eq!(theirs["messages"][0]["authorName"], "Gus");
    assert_eq!(theirs["messages"][0]["guest"], true);
    let news = desk.owner.get("/notifications").await.expect(200).json();
    let first = &news["notifications"][0];
    assert_eq!(
        (&first["actorName"], &first["guest"], &first["detail"]),
        (&json!("Gus"), &json!(true), &json!(""))
    );
    let inbox = desk
        .owner
        .get("/sites/s/inbox")
        .await
        .expect(200)
        .json()
        .to_string();
    assert!(inbox.contains("Gus"));

    let reply = format!("{comments}/{thread}/replies");
    let thanks = json!({ "body": "Thank you" });
    desk.owner.post(&reply, thanks).await.expect(200);
    let read = desk.guest(&talk).await.expect(200);
    assert!(read.text.contains("Thank you") && !read.text.contains("Not for guests"));
    let mut more = said.clone();
    more["thread"] = json!(thread);
    desk.say(&link, more.clone()).await.expect(200);

    // Neither another link, nor a thread of the team, nor one that is done.
    let (other, _) = desk.link(&desk.owner, &of, wish).await;
    desk.say(&other, more.clone()).await.expect(409);
    let own = threads.iter().find(|t| t["id"] != *thread).unwrap();
    let mut into = said.clone();
    into["thread"] = own["id"].clone();
    desk.say(&link, into).await.expect(409);
    let done = json!({ "action": "resolve" });
    let of_thread = format!("{comments}/{thread}");
    desk.owner.post(&of_thread, done).await.expect(200);
    desk.say(&link, more).await.expect(409);
    let mut elsewhere = said.clone();
    elsewhere["path"] = json!("plans");
    // An address chooses nothing here: it stays with the draft of the link.
    desk.say(&link, elsewhere).await.expect(200);
    let strayed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM comment_threads WHERE target_id <> ? OR target_kind <> 'page'",
    )
    .bind(&page)
    .fetch_one(&desk.app.pool)
    .await
    .unwrap();
    assert_eq!(strayed, 0);
    let mut nameless = said;
    nameless["name"] = json!("  ");
    assert_eq!(
        desk.say(&link, nameless).await.expect(422).json()["field"],
        "name"
    );
}

/// Names of the site around a page are for everyone who may open it.
#[tokio::test]
async fn nothing_from_a_guest_is_markup() {
    let desk = Desk::new().await;
    let page = desk.page("news", json!([])).await;
    sqlx::query("UPDATE sites SET name = '<b>\"Studio\"'")
        .execute(&desk.app.pool)
        .await
        .unwrap();
    let (link, _) = desk
        .link(&desk.owner, &format!("/pages/{page}"), week())
        .await;
    let around = desk.guest(&format!("{link}/")).await.expect(200);
    assert!(around.text.contains("&lt;b&gt;") && !around.text.contains("<b>"));
    let odd = desk.guest("/_preview/%22%3E%3Cb%3E/").await.expect(404);
    assert!(!odd.text.contains("<b>"));
}

#[tokio::test]
async fn a_guest_points_at_a_place_and_the_team_finds_the_block() {
    let desk = Desk::new().await;
    let words = |id: &str, words: &str| json!({ "id": id, "kind": "text", "text": words });
    let tree = json!([
        words("one", "Open every day"),
        words("two", "Bread  and\nrolls")
    ]);
    let page = desk.page("news", tree).await;
    let wish = json!({ "days": 7, "comments": true });
    let (link, _) = desk
        .link(&desk.owner, &format!("/pages/{page}"), wish)
        .await;
    let say = |quote: &str| json!({ "path": "news", "name": "Gus", "body": "Hm", "quote": quote });
    let all = desk.say(&link, say("Bread and rolls")).await.expect(200);
    assert_eq!(all.json()["threads"][0]["quote"], "Bread and rolls");
    desk.say(&link, say("Nowhere at all")).await.expect(200);
    desk.say(&link, say(&"x".repeat(301))).await.expect(422);
    let threads = desk.owner.get(&format!("/pages/{page}/comments")).await;
    let threads = threads.expect(200).json();
    // Both can be of the same millisecond, so neither is the first for sure.
    let of = |quote: &str| {
        let mut all = threads["threads"].as_array().unwrap().iter();
        all.find(|one| one["quote"] == quote).unwrap()["nodeId"].clone()
    };
    assert_eq!(of("Bread and rolls"), "two");
    assert_eq!(of("Nowhere at all"), json!(null));
}

/// Somebody outside looks at a page, its translation and a post with one link:
/// it opens where it was made, and names the drafts to go to.
#[tokio::test]
async fn one_link_leads_to_every_draft_of_a_campaign() {
    let desk = Desk::new().await;
    let live = desk.page("live", json!([text("Live")])).await;
    desk.publish("pages", &live).await;
    let offer = desk.page("offer", json!([text("Offer")])).await;
    desk.draft(json!({ "title": "Come & see" })).await;
    let wish = json!({ "days": 7, "password": "open sesame", "from": offer });
    let (link, _) = desk.link(&desk.owner, "/sites/s", wish).await;
    assert!(link.ends_with("/offer"), "{link}");
    let root = link.trim_end_matches("/offer").to_owned();

    // The password does not lose the way.
    let asked = desk.guest(&format!("{link}/")).await.expect(401).text;
    assert!(asked.contains(r#"name="to" value="offer/""#), "{asked}");
    assert!(!asked.contains("Come"), "{asked}");
    let own = "http://localhost:4848";
    let open = format!("{root}/_open");
    let enter = |to: &str| {
        let body = format!("password=open+sesame&to={to}");
        let (desk, open) = (&desk, &open);
        async move { desk.app.visit(Method::POST, open, &body, own).await }
    };
    let opened = enter("offer%2F").await.expect(303);
    assert_eq!(opened.headers[header::LOCATION], format!("{link}/"));
    let away = enter("..%2F..%2Fx").await.expect(303);
    assert_eq!(away.headers[header::LOCATION], format!("{root}/x/"));
    let cookie = opened.headers[header::SET_COOKIE].to_str().unwrap();
    let cookie = cookie.split(';').next().unwrap();

    let around = desk.guest_with(&format!("{link}/"), cookie).await;
    let around = around.expect(200).text;
    assert!(around.contains("/_page/offer/"), "{around}");
    for (path, title) in [("offer", "offer"), ("blog/come-see", "Come &amp; see")] {
        let way = format!(r#"<a href="{root}/{path}/">{title}<small>"#);
        assert!(around.contains(&way), "{way} in {around}");
    }
    assert!(!around.contains(&format!("{root}/live/")), "{around}");

    // A link to one draft names no other.
    let one = format!("/pages/{offer}");
    let (link, _) = desk.link(&desk.owner, &one, week()).await;
    let around = desk.guest(&format!("{link}/")).await.expect(200).text;
    assert!(!around.contains("Come") && !around.contains("<details"));
}
