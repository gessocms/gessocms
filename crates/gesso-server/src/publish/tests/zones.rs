//! Days and times are the ones on the clock where the site is.

use super::fixture;
use crate::testkit::{App, Person, SITE};
use serde_json::{json, Value};

/// Half past ten in the evening of the 23rd in Brazil, when it is already the
/// 24th in Greenwich.
const LATE: &str = "2025-12-24T01:26:00Z";

struct Paper {
    app: App,
    owner: Person,
}

impl Paper {
    /// A post with a day, a moment and the time it went online, on its own
    /// page and in a list that shows what came before Christmas Eve.
    async fn new() -> Self {
        let app = App::new().await;
        let owner = app.person("olga", "owner").await;
        let own = json!({ "publicUrl": "https://acme.test" });
        owner.patch("/sites/s", own).await.expect(200);
        let new = json!({ "name": "Posts", "slug": "posts", "kit": "posts", "route": "posts" });
        let posts = owner.post("/sites/s/collections", new).await.expect(201);
        let posts = posts.json()["id"].as_str().unwrap().to_owned();
        for (name, kind) in [("Day", "date"), ("Doors", "datetime")] {
            let field = json!({ "name": name, "key": name.to_lowercase(), "type": kind });
            let path = format!("/collections/{posts}/fields");
            owner.post(&path, field).await.expect(201);
        }
        let data = json!({ "title": "A", "day": "2025-12-24", "doors": LATE });
        let item = json!({ "data": data, "slug": "a", "seo": { "published_at": LATE } });
        let path = format!("/collections/{posts}/items");
        let item = owner.post(&path, item).await.expect(201).json();
        let path = format!("/items/{}/publish", item["id"].as_str().unwrap());
        owner.post(&path, json!({})).await.expect(200);
        let show = |id: &str, field: &str, format: Value| {
            let props = match format.is_null() {
                true => json!({}),
                false => json!({ "format": format }),
            };
            json!({ "id": id, "kind": "text", "props": props,
                "binding": { "collection": "posts", "field": field } })
        };
        let list = json!({ "id": "all", "kind": "collection-list",
            "binding": { "collection": "posts", "list": { "filter": [
                { "field": "$published_at", "op": "lt", "value": "2025-12-24" }] } },
            "children": [show("n", "title", Value::Null)] });
        let each = json!({ "id": "each", "kind": "collection-list",
            "binding": { "collection": "posts" },
            "children": [show("a", "$published_at", "date:long".into()),
                show("b", "doors", Value::Null), show("c", "day", "date:long".into())] });
        let tree = json!({ "id": "root", "kind": "page", "children": [list, each] });
        let home = fixture::page(&app.pool, SITE, "all", "All", tree).await;
        let path = format!("/pages/{home}/publish");
        owner.post(&path, Value::Null).await.expect(200);
        Self { app, owner }
    }

    fn read(&self, path: &str) -> String {
        let path = self.app.state.public_dir.join(path);
        std::fs::read_to_string(&path).unwrap_or_else(|_| panic!("no {}", path.display()))
    }

    async fn settle(&self, zone: &str) -> Value {
        let body = json!({ "timeZone": zone });
        self.owner.patch("/sites/s", body).await.expect(200).json()
    }
}

/// Text between tags, one entry per element.
fn words(html: &str) -> Vec<&str> {
    let body = html.split_once("<body").unwrap().1;
    let texts = body.split('<').filter_map(|part| part.split_once('>'));
    texts
        .map(|(_, text)| text.trim())
        .filter(|text| !text.is_empty())
        .collect()
}

#[tokio::test]
async fn visitors_read_the_day_it_is_where_the_site_is() {
    let paper = Paper::new().await;
    let page = paper.read("all/index.html");
    // Nobody has chosen a zone, so everything stays as it was.
    let site = paper.owner.get("/sites").await.expect(200).json();
    assert_eq!(site["sites"][0]["timeZone"], Value::Null, "{site}");
    let greenwich = ["December 24, 2025", "2025-12-24 01:26", "December 24, 2025"];
    assert_eq!(words(&page), greenwich);
    let feed = paper.read("posts/feed.xml");
    assert!(feed.contains("Wed, 24 Dec 2025 01:26:00 GMT"), "{feed}");

    let before = paper.app.state.rebuild.asked();
    let site = paper.settle("America/Sao_Paulo").await;
    assert_eq!(site["timeZone"], "America/Sao_Paulo");
    paper.app.rebuilt(before).await;
    // One rebuild, however many dates there are.
    assert_eq!(paper.app.state.rebuild.asked(), before + 1);
    let page = paper.read("all/index.html");
    // The day in the field is the one somebody wrote. It never moves.
    let home = [
        "A",
        "December 23, 2025",
        "2025-12-23 22:26",
        "December 24, 2025",
    ];
    assert_eq!(words(&page), home, "{page}");
    // What machines read names the exact moment, as before.
    assert_eq!(paper.read("posts/feed.xml"), feed);
    let post = paper.read("posts/a/index.html");
    assert!(post.contains(LATE), "{post}");
    paper.app.same_as_a_full_build().await;
    let events = paper.app.audit("site.settings").await;
    let said = format!("{events:?}");
    assert!(said.contains("time zone"), "{said}");
}

#[tokio::test]
async fn settling_on_greenwich_changes_no_page() {
    let paper = Paper::new().await;
    let before = paper.app.state.rebuild.asked();
    let page = paper.read("all/index.html");
    assert_eq!(paper.settle("UTC").await["timeZone"], "UTC");
    assert_eq!(paper.app.state.rebuild.asked(), before);
    assert_eq!(paper.read("all/index.html"), page);
    let no_place = json!({ "timeZone": "Mars/Base" });
    let refused = paper.owner.patch("/sites/s", no_place).await.expect(422);
    assert_eq!(refused.json()["field"], "timeZone");
}

#[tokio::test]
async fn a_new_site_is_where_its_browser_is() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    for (said, kept) in [
        ("Europe/Lisbon", json!("Europe/Lisbon")),
        ("Mars/Base", Value::Null),
    ] {
        sqlx::query("DELETE FROM sites")
            .execute(&app.pool)
            .await
            .unwrap();
        let body = json!({ "title": "Casa", "timeZone": said, "lang": "pt-BR" });
        owner.post("/pages", body).await.expect(201);
        let sites = owner.get("/sites").await.expect(200).json();
        assert_eq!(sites["sites"][0]["timeZone"], kept);
        assert_eq!(sites["sites"][0]["lang"], "pt-BR");
    }
}
