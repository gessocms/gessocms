use super::preview::HEADER;
use crate::testkit::{App, Person, Reply};
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode};
use serde_json::{json, Value};
use std::net::SocketAddr;

struct Site {
    app: App,
    person: Person,
    /// A post that visitors see in another version than its draft.
    post: String,
    page: String,
}

async fn site() -> Site {
    let app = App::new().await;
    let person = app.person("olga", "owner").await;
    let made = json!({ "name": "Posts" });
    let of = person.post("/sites/s/collections", made).await;
    let of = of.expect(201).json()["id"].as_str().unwrap().to_owned();
    let path = format!("/collections/{of}");
    person
        .patch(&path, json!({ "route": "blog" }))
        .await
        .expect(200);
    let item = json!({ "slug": "bread", "data": { "title": "Live bread" } });
    let path = format!("/collections/{of}/items");
    let post = person.post(&path, item).await.expect(201).json();
    let post = post["id"].as_str().unwrap().to_owned();
    let path = format!("/items/{post}/publish");
    person.post(&path, json!({})).await.expect(200);
    let page = person
        .post("/pages", json!({ "title": "About", "slug": "about" }))
        .await;
    let page = page.expect(201).json()["id"].as_str().unwrap().to_owned();
    let change = json!({ "set": { "title": "Draft bread" } });
    person
        .patch(&format!("/items/{post}"), change)
        .await
        .expect(200);
    Site {
        app,
        person,
        post,
        page,
    }
}

impl Site {
    async fn address(&self, address: Value) -> Reply {
        let body = json!({ "address": address });
        let path = "/sites/s/preview-address";
        self.person.put(path, body).await
    }

    async fn link(&self, of: &str, more: Value) -> Value {
        let mut wish = json!({ "days": 1 });
        for (key, value) in more.as_object().unwrap() {
            wish[key] = value.clone();
        }
        let made = self.person.post(&format!("{of}/preview-links"), wish).await;
        made.expect(201).json()
    }

    async fn ask(&self, token: &str, query: &str) -> Reply {
        let head = [(HEADER, token)];
        get(&self.app, &format!("/api/v1/preview{query}"), &head).await
    }
}

async fn get(app: &App, uri: &str, head: &[(&str, &str)]) -> Reply {
    let mut request = Request::builder().uri(uri);
    for (name, value) in head {
        request = request.header(*name, *value);
    }
    let from = ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 9)));
    let request = request.extension(from).body(Body::empty()).unwrap();
    app.send(request).await
}

fn token(link: &Value) -> (String, Option<String>) {
    let front = url::Url::parse(link["front"].as_str().unwrap()).unwrap();
    let of = |name: &str| {
        let mut all = front.query_pairs();
        let found = all.find(|(key, _)| key == name);
        found.map(|(_, value)| value.into_owned())
    };
    assert_eq!(of("own").as_deref(), Some("1"), "{front}");
    (of("token").unwrap(), of("path"))
}

#[tokio::test]
async fn a_front_end_gets_the_draft_behind_a_link_until_it_is_withdrawn() {
    let site = site().await;
    let item = format!("/items/{}", site.post);
    // Nothing is different while there is no such address.
    let link = site.link(&item, json!({})).await;
    assert!(link.get("front").is_none(), "{link}");
    site.address(json!("https://www.example.com/preview?own=1"))
        .await
        .expect(200);

    let link = site.link(&item, json!({})).await;
    let (secret, path) = token(&link);
    assert_eq!(path.as_deref(), Some("blog/bread"));
    let reply = site.ask(&secret, "?path=blog/bread").await.expect(200);
    assert_eq!(reply.headers["cache-control"], "private, no-store");
    let data = &reply.json()["data"];
    assert_eq!(data["item"]["data"]["title"], "Draft bread");
    assert_eq!(data["collection"], "posts");
    assert_eq!(data["path"], "/blog/bread/");
    // The same address without the link is what visitors see, and so is this
    // one for somebody who has another.
    let live = "/api/v1/collections/posts/items/bread";
    let live = get(&site.app, live, &[(HEADER, &secret)]).await;
    let live = live.expect(200);
    assert_eq!(live.json()["data"]["data"]["title"], "Live bread");
    site.ask("another", "?path=blog/bread").await.expect(403);
    site.ask(&secret, "?path=about").await.expect(404);
    site.ask(&secret, "?rows=1").await.expect(400);

    // It shows what the draft says now.
    let change = json!({ "set": { "title": "Later" } });
    site.person.patch(&item, change).await.expect(200);
    let later = site.ask(&secret, "").await.expect(200).json();
    assert_eq!(later["data"]["item"]["data"]["title"], "Later");

    let id = link["id"].as_str().unwrap();
    let gone = site.person.delete(&format!("/preview-links/{id}")).await;
    gone.expect(204);
    site.ask(&secret, "").await.expect(403);
}

#[tokio::test]
async fn a_link_to_the_whole_site_shows_the_draft_at_a_path() {
    let site = site().await;
    site.address(json!("http://localhost:4321/preview?own=1"))
        .await
        .expect(200);
    let more = json!({ "from": site.page });
    let link = site.link("/sites/s", more).await;
    let (secret, path) = token(&link);
    assert_eq!(path.as_deref(), Some("about"));
    let page = site.ask(&secret, "?path=about").await.expect(200).json();
    assert_eq!(page["data"]["page"]["title"], "About");
    let item = site.ask(&secret, "?path=/blog/bread/").await.expect(200);
    assert_eq!(item.json()["data"]["type"], "item");
    site.ask(&secret, "?path=nothing").await.expect(404);

    // One with a password shows nothing to a program, and has no address there.
    let more = json!({ "password": "long enough" });
    let link = site.link(&format!("/pages/{}", site.page), more).await;
    assert!(link.get("front").is_none(), "{link}");
    let url = link["url"].as_str().unwrap();
    let secret = url.trim_end_matches('/').rsplit('/').next().unwrap();
    let locked = site.ask(secret, "").await.expect(403);
    assert!(locked.text.contains("password"), "{}", locked.text);
}

#[tokio::test]
async fn whoever_loses_the_right_to_share_takes_the_preview_along() {
    let site = site().await;
    site.address(json!("https://www.example.com/?own=1"))
        .await
        .expect(200);
    let writer = site.app.person("cora", "contributor").await;
    let path = format!("/items/{}/preview-links", site.post);
    let link = writer.post(&path, json!({ "days": 1 })).await;
    let (secret, _) = token(&link.expect(201).json());
    site.ask(&secret, "").await.expect(200);
    sqlx::query("UPDATE users SET role = 'viewer' WHERE name = 'cora'")
        .execute(&site.app.pool)
        .await
        .unwrap();
    site.ask(&secret, "").await.expect(403);
}

#[tokio::test]
async fn items_without_a_page_are_shown_by_a_front_end_only() {
    let site = site().await;
    let of = json!({ "name": "Quotes" });
    let of = site.person.post("/sites/s/collections", of).await;
    let of = of.expect(201).json()["id"].as_str().unwrap().to_owned();
    let path = format!("/collections/{of}/items");
    let item = json!({ "slug": "one", "data": {} });
    let item = site.person.post(&path, item).await.expect(201).json();
    let links = format!("/items/{}/preview-links", item["id"].as_str().unwrap());
    let wish = json!({ "days": 1 });
    site.person.post(&links, wish.clone()).await.expect(409);
    site.address(json!("https://www.example.com/?own=1"))
        .await
        .expect(200);
    let link = site.person.post(&links, wish).await.expect(201).json();
    assert!(link.get("url").is_none(), "{link}");
    let (secret, path) = token(&link);
    assert_eq!(path, None);
    let data = site.ask(&secret, "").await.expect(200).json();
    assert_eq!(data["data"]["collection"], "quotes");
    assert_eq!(data["data"]["path"], Value::Null);
}

#[tokio::test]
async fn the_address_is_checked_and_recorded() {
    let site = site().await;
    for bad in [
        "www.example.com",
        "http://www.example.com/preview",
        "javascript:alert(1)",
        "https://user:secret@www.example.com/",
        "https://www.example.com/#a",
        "https://www.example.com/?token=1",
    ] {
        let reply = site.address(json!(bad)).await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
    }
    let good = "https://www.example.com/preview";
    site.address(json!(good)).await.expect(200);
    let editor = site.app.person("ed", "editor").await;
    let path = "/sites/s/preview-address";
    let refused = editor.put(path, json!({ "address": null })).await;
    refused.expect(403);
    assert_eq!(editor.get(path).await.expect(200).json()["address"], good);
    site.address(Value::Null).await.expect(200);
    assert_eq!(site.app.audit("preview_address.set").await.len(), 2);
}
