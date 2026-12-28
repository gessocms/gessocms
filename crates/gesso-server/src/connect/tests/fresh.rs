//! The content API keeps its answers until something is stored. Whatever an
//! app or a person does with a suggestion, it says what is true after that.

use super::working::Desk;
use super::*;
use crate::http::{app_for_test, AppState};
use tower::ServiceExt;

/// Two servers over one database: one that keeps its answers, and one that
/// works out each of them.
struct Both {
    keeps: axum::Router,
    works: axum::Router,
    asked: Vec<&'static str>,
}

async fn ask(app: &axum::Router, uri: &str) -> String {
    let request = Request::get(uri).header(header::HOST, "localhost:4848");
    let request = request.body(Body::empty()).unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let body = axum::body::to_bytes(response.into_body(), 8 << 20).await;
    format!("{status} {}", String::from_utf8_lossy(&body.unwrap()))
}

impl Both {
    fn new(app: &App, asked: Vec<&'static str>) -> Self {
        let server = |mib| {
            let mut config = (*app.state.config).clone();
            config.public_api.public_cache_mib = mib;
            config.public_api.public_rate_limit_burst = 1_000_000;
            app_for_test(AppState::new(&config, app.pool.clone()))
        };
        let (keeps, works) = (server(8), server(0));
        Self {
            keeps,
            works,
            asked,
        }
    }

    /// What everybody who asks gets now, which is what is true.
    async fn say(&self, after: &str) -> String {
        let mut all = String::new();
        for uri in &self.asked {
            let (kept, worked) = (ask(&self.keeps, uri).await, ask(&self.works, uri).await);
            assert_eq!(kept, worked, "{uri} after {after}");
            // The second time it comes from what is kept.
            assert_eq!(ask(&self.keeps, uri).await, worked, "{uri} after {after}");
            assert!(kept.starts_with("200"), "{uri}: {kept}");
            all.push_str(&kept);
        }
        all
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn answers_that_are_kept_follow_every_step_of_a_suggestion() {
    let dir = tempfile::tempdir().unwrap();
    let app = App::on_disk(dir.path(), |_| {}).await;
    let desk = Desk::on(app, "blog").await;
    let post = "the-list-on-the-fridge";
    for page in desk.owner.get("/pages").await.json()["pages"]
        .as_array()
        .unwrap()
    {
        let of = format!("/pages/{}", page["id"].as_str().unwrap());
        desk.owner.publish(&of).await.expect(200);
    }
    let items = "SELECT id FROM items WHERE published_at IS NULL";
    let items = sqlx::query_scalar::<_, String>(items);
    for item in items.fetch_all(&desk.app.pool).await.unwrap() {
        let of = format!("/items/{item}");
        desk.owner.publish(&of).await.expect(200);
    }
    let both = Both::new(
        &desk.app,
        vec![
            "/api/v1/collections/posts/items?limit=50",
            "/api/v1/collections/posts/items/the-list-on-the-fridge",
            "/api/v1/pages",
            "/graphql?query=%7Bposts%7BtotalCount%20items%7Bslug%20data%7Btitle%7D%7D%7D%7D",
        ],
    );
    let first = both.say("the start").await;
    assert!(first.contains(post), "{first}");

    // Suggested, and kept: visitors have the same as before.
    let title = |value: &str| {
        let at = format!("posts/{post}#title");
        json!({ "edits": [{ "at": at, "do": "set", "value": value }], "note": "A name" })
    };
    let suggest = async |value: &str| {
        let made = desk.result("edit_content", title(value)).await;
        let id = made["structuredContent"]["change"].as_str();
        id.unwrap_or_else(|| panic!("{made}")).to_owned()
    };
    let decide = async |id: &str, what: &str| {
        let of = format!("/api/editor/sites/{}/changes/{id}", desk.site);
        let seen = desk.owner.get(&of).await.expect(200).json()["seen"].clone();
        let body = match what {
            "keep" => json!({ "seen": seen, "clashes": {} }),
            "discard" => json!({ "seen": seen }),
            _ => json!({}),
        };
        desk.owner
            .post(&format!("{of}/{what}"), body)
            .await
            .expect(200);
    };
    let id = suggest("A list for everybody").await;
    assert_eq!(both.say("the suggestion").await, first);
    decide(&id, "keep").await;
    assert_eq!(both.say("it was kept").await, first);
    desk.call("publish_change", json!({ "change": id })).await;
    let second = both.say("it was published").await;
    assert!(second.contains("A list for everybody"), "{second}");

    // Taken back and brought back, which only the draft shows.
    for what in ["undo", "reopen", "discard", "reopen", "keep"] {
        decide(&id, what).await;
        both.say(what).await;
    }

    // A new page, from the app and from a template of a person.
    let ask = json!({
        "kind": "page",
        "title": "Opening hours",
        "blocks": [{ "kind": "heading", "level": 1, "text": "Opening hours" }],
    });
    let made = desk.result("create_content", ask).await;
    let id = made["structuredContent"]["change"].as_str().unwrap();
    assert!(!both.say("a new draft").await.contains("Opening hours"));
    decide(id, "keep").await;
    let page = "SELECT id FROM pages WHERE title = 'Opening hours'";
    let page = sqlx::query_scalar::<_, String>(page);
    let page = page.fetch_one(&desk.app.pool).await.unwrap();
    desk.owner
        .publish(&format!("/pages/{page}"))
        .await
        .expect(200);
    assert!(both.say("the new page").await.contains("Opening hours"));
    let templates = format!("/api/editor/sites/{}/page-templates", desk.site);
    let save = json!({ "name": "Hours", "page": page });
    let saved = desk.owner.post(&templates, save).await;
    assert!(saved.status.is_success(), "{}", saved.text);
    both.say("a template").await;
    let body = json!({ "title": "Holidays", "slug": "holidays", "template": saved.json()["id"] });
    let made = desk
        .owner
        .post("/api/editor/pages", body)
        .await
        .expect(201)
        .json();
    assert!(!both.say("a page from it").await.contains("Holidays"));
    let made = format!("/pages/{}", made["id"].as_str().unwrap());
    desk.owner.publish(&made).await.expect(200);
    assert!(both.say("its publishing").await.contains("Holidays"));

    // Back to an earlier version, and online with it.
    let entry: String = sqlx::query_scalar("SELECT id FROM items WHERE slug = ?")
        .bind(post)
        .fetch_one(&desk.app.pool)
        .await
        .unwrap();
    let versions = format!("/api/editor/sites/{}/items/{entry}/versions", desk.site);
    let list = desk.owner.get(&versions).await.expect(200).json();
    let oldest = list["versions"].as_array().unwrap().last().unwrap();
    let back = format!("{versions}/{}/restore", oldest["id"].as_str().unwrap());
    let back = desk.owner.post(&back, json!({})).await;
    assert!(back.status.is_success(), "{}", back.text);
    both.say("an earlier version").await;
    desk.owner
        .publish(&format!("/items/{entry}"))
        .await
        .expect(200);
    let last = both.say("it went online").await;
    assert_ne!(last, second);
}
