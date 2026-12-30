use crate::cli::api::{Api, With};
use crate::cli::promote::{self, Ends, How, PromoteArgs, PromoteCommand};
use crate::cli::Site;
use crate::config::Secret;
use crate::testkit::{App, Person};
use serde_json::{json, Value};

const SCOPES: [&str; 8] = [
    "content:read",
    "content:write",
    "content:publish",
    "media:read",
    "media:write",
    "site:read",
    "site:write",
    "site:design",
];

/// One installation, with somebody who works there and a key of theirs.
struct End {
    app: App,
    person: Person,
    url: String,
    key: String,
    api: Api,
}

async fn end(scopes: &[&str]) -> End {
    let app = App::new().await;
    let person = app.person("olga", "owner").await;
    end_as(app, person, scopes).await
}

async fn end_as(app: App, person: Person, scopes: &[&str]) -> End {
    let body = json!({ "name": "Release", "scopes": scopes });
    let made = person.post("/api-keys", body).await.expect(201).json();
    let key = made["key"].as_str().unwrap().to_owned();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let router = crate::http::app_for_test(app.state.clone());
    tokio::spawn(async move { axum::serve(listener, router).await });
    let site = Site {
        url: url.clone(),
        key: Some(Secret::new(&key)),
    };
    End {
        api: Api::new(&site).unwrap(),
        app,
        person,
        url,
        key,
    }
}

impl End {
    async fn write(&self, slug: &str, text: &str, picture: Option<&str>) {
        let known = self.api.get(&["pages", slug]).await.is_ok();
        if !known {
            let new = json!({ "title": slug, "slug": slug });
            self.api.send("POST", &["pages"], &new).await.unwrap();
        }
        let mut blocks = vec![json!({ "kind": "text", "props": { "text": text } })];
        if let Some(id) = picture {
            let src = format!("/media/{id}.png");
            blocks.push(json!({ "kind": "image", "props": { "src": src, "alt": "" } }));
        }
        let content = json!({ "kind": "page", "props": {}, "children": blocks });
        let body = json!({ "content": content });
        self.api
            .send("PATCH", &["pages", slug], &body)
            .await
            .unwrap();
    }

    async fn publish(&self, slug: &str) {
        let path = ["pages", slug, "publish"];
        self.api.ask("POST", &path, With::default()).await.unwrap();
    }

    async fn draft(&self, slug: &str) -> Option<String> {
        let page = self.api.get(&["pages", slug]).await.ok()?.data();
        Some(page["content"].to_string())
    }

    async fn live(&self, slug: &str) -> String {
        let rows: Vec<String> = sqlx::query_scalar(
            "SELECT published_tree_json || published_seo_json FROM pages
             WHERE published_slug = ? AND deleted_at IS NULL",
        )
        .bind(slug)
        .fetch_all(&self.app.state.pool)
        .await
        .unwrap();
        rows.concat()
    }
}

async fn go(from: &End, to: &End, how: How) -> Result<String, String> {
    let done = promote::run(args(from, to, how, None), &|_| false).await;
    let done = done.map_err(|err| err.to_string());
    let said = done.as_ref().unwrap_or_else(|err| err);
    for key in [&from.key, &to.key] {
        assert!(!said.contains(key.as_str()), "{said}");
    }
    done
}

fn args(from: &End, to: &End, how: How, command: Option<PromoteCommand>) -> PromoteArgs {
    PromoteArgs {
        ends: Ends {
            from: Some(from.url.clone()),
            from_key: Some(Secret::new(&from.key)),
            to: Some(to.url.clone()),
            to_key: Some(Secret::new(&to.key)),
        },
        how,
        command,
    }
}

async fn undo(from: &End, to: &End, said: &str) -> Result<String, String> {
    let id = said.split("undo ").nth(1).unwrap().trim().to_owned();
    let command = Some(PromoteCommand::Undo { id });
    let done = promote::run(args(from, to, How::default(), command), &|_| false).await;
    done.map_err(|err| err.to_string())
}

fn yes() -> How {
    How {
        yes: true,
        ..How::default()
    }
}

fn online() -> How {
    How {
        publish: true,
        ..yes()
    }
}

#[tokio::test]
async fn a_page_the_menu_and_the_design_go_to_another_installation_and_back() {
    let (test, live) = (end(&SCOPES).await, end(&SCOPES).await);
    let picture = test.person.upload(7).await;
    let picture = picture["id"].as_str().unwrap();
    test.write("about", "We bake bread.", Some(picture)).await;
    test.publish("about").await;
    let menu = json!({ "links": [{ "label": "About", "href": "/about" }] });
    test.api.send("PUT", &["menu"], &menu).await.unwrap();

    let check = How {
        check: true,
        ..How::default()
    };
    let none = go(&test, &live, check.clone()).await.unwrap_err();
    assert_eq!(none, "There are differences.");
    // Nobody said yes.
    let none = go(&test, &live, How::default()).await.unwrap_err();
    assert!(none.contains("Nothing was changed"), "{none}");
    assert_eq!(live.draft("about").await, None);
    let releases: i64 = sqlx::query_scalar("SELECT count(*) FROM releases")
        .fetch_one(&live.app.state.pool)
        .await
        .unwrap();
    assert_eq!(releases, 0);

    let done = go(&test, &live, online()).await.unwrap();
    assert!(done.starts_with("Online."), "{done}");
    assert!(live.live("about").await.contains("We bake bread."));
    let shown = live.api.get(&["menu"]).await.unwrap().data();
    assert_eq!(shown["links"][0]["label"], "About");
    // The picture is there too, and the page shows the one that is.
    let there = live.api.get(&["media"]).await.unwrap().data();
    let there = there[0]["id"].as_str().unwrap().to_owned();
    assert!(live.live("about").await.contains(&there));
    let same = go(&test, &live, check).await.unwrap();
    assert!(same.contains(" is as "), "{same}");
    let seen = live.app.audit("promotion.%").await;
    assert_eq!(seen.len(), 1, "{seen:?}");

    // Without --publish, visitors go on seeing what they saw.
    test.write("about", "We bake cake.", Some(picture)).await;
    test.publish("about").await;
    let done = go(&test, &live, yes()).await.unwrap();
    assert!(done.contains("Waits in the calendar"), "{done}");
    assert!(live.draft("about").await.unwrap().contains("cake"));
    assert!(live.live("about").await.contains("bread"));
    undo(&test, &live, &done).await.unwrap();
    assert!(live.draft("about").await.unwrap().contains("bread"));
    let again = undo(&test, &live, &done).await.unwrap_err();
    assert!(again.contains("taken back already"), "{again}");

    // Taken back after it was online: visitors and the draft.
    let done = go(&test, &live, online()).await.unwrap();
    assert!(live.live("about").await.contains("cake"));
    undo(&test, &live, &done).await.unwrap();
    assert!(live.live("about").await.contains("bread"));
    assert!(live.draft("about").await.unwrap().contains("bread"));

    // Somebody wrote there since, so nothing is taken back.
    let done = go(&test, &live, yes()).await.unwrap();
    live.write("about", "Closed in May.", Some(&there)).await;
    let kept = undo(&test, &live, &done).await.unwrap_err();
    assert!(kept.contains("changed since"), "{kept}");
    assert!(live.draft("about").await.unwrap().contains("Closed"));
}

#[tokio::test]
async fn new_pages_go_to_the_trash_when_they_are_taken_back() {
    let (test, live) = (end(&SCOPES).await, end(&SCOPES).await);
    test.write("about", "One", None).await;
    test.write("team", "Two", None).await;
    test.publish("about").await;
    let drafts = |what: &str| How {
        what: vec![what.to_owned()],
        drafts: true,
        ..yes()
    };
    let not = go(
        &test,
        &live,
        How {
            drafts: false,
            ..drafts("pages/team")
        },
    )
    .await;
    assert!(not.unwrap_err().contains("--drafts"));
    let not = go(&test, &live, drafts("pages/nothing")).await.unwrap_err();
    assert!(not.contains("There is no pages/nothing"), "{not}");
    let done = go(&test, &live, drafts("pages/team")).await.unwrap();
    assert!(live.draft("team").await.is_some());
    assert!(live.draft("about").await.is_none());
    undo(&test, &live, &done).await.unwrap();
    assert!(live.draft("team").await.is_none());
}

#[tokio::test]
async fn whoever_brings_a_new_page_does_not_approve_it() {
    let (test, live) = (end(&SCOPES).await, end(&SCOPES).await);
    test.write("team", "Two", None).await;
    let how = How {
        what: vec!["pages/team".to_owned()],
        drafts: true,
        ..yes()
    };
    go(&test, &live, how).await.unwrap();
    let page: String = sqlx::query_scalar("SELECT id FROM pages WHERE slug = 'team'")
        .fetch_one(&live.app.pool)
        .await
        .unwrap();
    crate::governance_tests::only_others_approve(&live.app, &page, &live.person).await;
}

#[tokio::test]
async fn a_key_brings_only_what_it_and_its_person_may() {
    let test = end(&SCOPES).await;
    test.write("about", "One", None).await;
    test.publish("about").await;
    // This one writes drafts, and cannot put them online or bring a menu.
    let live = end(&["content:read", "content:write", "media:read"]).await;
    let page = |publish| How {
        what: vec!["pages/about".to_owned()],
        publish,
        ..yes()
    };
    let half = go(&test, &live, page(true)).await.unwrap_err();
    assert!(half.starts_with("Not online yet"), "{half}");
    assert!(live.live("about").await.is_empty());
    let menu = json!({ "links": [{ "label": "About", "href": "/about" }] });
    test.api.send("PUT", &["menu"], &menu).await.unwrap();
    let only = How {
        what: vec!["menu".to_owned()],
        ..yes()
    };
    let no = go(&test, &live, only).await.unwrap_err();
    assert!(!no.contains("Waits"), "{no}");

    // Somebody who writes and may not change the layout.
    let app = App::new().await;
    let person = app.person("cora", "contributor").await;
    let live = end_as(app, person, &["content:read", "content:write"]).await;
    let no = go(&test, &live, page(false)).await;
    assert!(no.is_err(), "{no:?}");
    assert!(live.draft("about").await.is_none());
}

#[tokio::test]
async fn what_changed_since_the_comparison_is_not_overwritten() {
    let (test, live) = (end(&SCOPES).await, end(&SCOPES).await);
    test.write("about", "One", None).await;
    test.publish("about").await;
    go(&test, &live, online()).await.unwrap();
    let id = live.api.get(&["pages", "about"]).await.unwrap().data()["id"].clone();
    let path = ["promotion", "page", id.as_str().unwrap()];
    let mut one = test.api.get(&path).await.unwrap().data();
    one["over"] = json!({ "id": id, "revision": 0 });
    one["thing"]["title"] = json!("Another");
    let body = json!({ "source": "test", "things": [one] });
    let no = live.api.send("POST", &["promotions"], &body).await;
    let no = no.err().unwrap().to_string();
    assert!(no.contains("in the meantime"), "{no}");
    let now: Value = live.api.get(&["pages", "about"]).await.unwrap().data();
    assert_eq!(now["title"], "about");
}

#[tokio::test]
async fn blocks_that_no_edit_could_store_are_refused() {
    let (test, live) = (end(&SCOPES).await, end(&SCOPES).await);
    test.write("about", "One", None).await;
    let id = test.api.get(&["pages", "about"]).await.unwrap().data()["id"].clone();
    let path = ["promotion", "page", id.as_str().unwrap()];
    let one = test.api.get(&path).await.unwrap().data();
    for (at, value) in [
        ("/thing/what/tree/children/0/kind", json!("script")),
        ("/thing/what/slug", json!("media/x")),
        ("/thing/id", json!("../x")),
        ("/thing/gesso", json!(99)),
    ] {
        let mut bad = one.clone();
        *bad.pointer_mut(at).unwrap() = value;
        let body = json!({ "source": "test", "things": [bad] });
        let no = live.api.send("POST", &["promotions"], &body).await;
        assert!(no.is_err(), "{at}");
    }
    assert!(live.draft("about").await.is_none());
}

/// Visitors never keep what the answer calls taken back.
#[tokio::test]
async fn taking_back_reaches_visitors_without_the_release_too() {
    let (test, live) = (end(&SCOPES).await, end(&SCOPES).await);
    test.write("about", "We bake bread.", None).await;
    test.publish("about").await;
    let menu = |label: &str| json!({ "links": [{ "label": label, "href": "/about" }] });
    let before = menu("Before");
    live.api.send("PUT", &["menu"], &before).await.unwrap();
    test.api
        .send("PUT", &["menu"], &menu("After"))
        .await
        .unwrap();
    go(&test, &live, online()).await.unwrap();
    live.api.send("PUT", &["menu"], &before).await.unwrap();
    test.write("about", "We bake cake.", None).await;
    test.write("team", "All of us.", None).await;
    test.publish("about").await;
    test.publish("team").await;
    let now = || async {
        let menu = live.api.get(&["menu"]).await.unwrap().data();
        let label = menu["links"][0]["label"].as_str().unwrap().to_owned();
        (live.live("about").await, live.live("team").await, label)
    };

    // The release was deleted after it went online.
    let done = go(&test, &live, online()).await.unwrap();
    let (about, team, label) = now().await;
    assert!(about.contains("cake") && team.contains("All of us") && label == "After");
    let release: String = sqlx::query_scalar(
        "SELECT release_id FROM promotions ORDER BY created_at DESC, id DESC LIMIT 1",
    )
    .fetch_one(&live.app.pool)
    .await
    .unwrap();
    let path = format!("/releases/{release}");
    live.person.delete(&path).await.expect(204);
    undo(&test, &live, &done).await.unwrap();
    let (about, team, label) = now().await;
    assert!(about.contains("bread") && team.is_empty(), "{about} {team}");
    assert_eq!(label, "Before");
    assert!(live.draft("about").await.unwrap().contains("bread"));
    assert!(live.draft("team").await.is_none());

    // Somebody published the page, one by one, and never the release. The new
    // one is in the trash there, so it comes under another address.
    test.write("crew", "The four of us.", None).await;
    test.publish("crew").await;
    let only = |publish| How {
        what: vec!["pages/about".to_owned(), "pages/crew".to_owned()],
        publish,
        ..yes()
    };
    let done = go(&test, &live, only(false)).await.unwrap();
    for slug in ["about", "crew"] {
        let id = live.api.get(&["pages", slug]).await.unwrap().data()["id"].clone();
        let page = format!("/pages/{}", id.as_str().unwrap());
        live.person.publish(&page).await.expect(200);
    }
    assert!(live.live("about").await.contains("cake"));
    undo(&test, &live, &done).await.unwrap();
    assert!(live.live("about").await.contains("bread"));
    assert!(live.live("crew").await.is_empty());
    assert!(live.draft("about").await.unwrap().contains("bread"));

    // What somebody wrote and published since stays, and so does all the rest.
    test.write("crew", "The five of us.", None).await;
    let done = go(
        &test,
        &live,
        How {
            what: vec!["pages/about".to_owned()],
            ..online()
        },
    )
    .await
    .unwrap();
    live.write("about", "Closed in May.", None).await;
    live.publish("about").await;
    live.write("about", "We bake cake.", None).await;
    let no = undo(&test, &live, &done).await.unwrap_err();
    assert!(no.contains("Something newer was published since"), "{no}");
    assert!(live.live("about").await.contains("Closed"));
}
