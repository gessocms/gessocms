//! The tools at work, as an app calls them. What the service behind them does
//! is tested in `suggest::tests`.

use super::*;
use crate::suggest::refusal::Problem;

/// A site with the pages of a starter, and an app of its owner.
pub(super) struct Desk {
    pub app: App,
    pub site: String,
    pub owner: crate::testkit::Person,
    pub key: String,
}

impl Desk {
    pub async fn new(starter: &str) -> Self {
        Self::on(App::new().await, starter).await
    }

    pub async fn on(app: App, starter: &str) -> Self {
        sqlx::query("DELETE FROM sites")
            .execute(&app.pool)
            .await
            .unwrap();
        let owner = app.person("Ana", "owner").await;
        let body = json!({ "title": "Casa Lume", "slug": "", "starter": starter });
        owner.post("/api/editor/pages", body).await.expect(201);
        let site = sqlx::query_scalar("SELECT id FROM sites");
        let site: String = site.fetch_one(&app.pool).await.unwrap();
        let key = key_on(&app, &site, &owner.id, Level::Publish).await;
        Self {
            app,
            site,
            owner,
            key,
        }
    }

    /// The whole result of a call.
    pub async fn result(&self, tool: &str, arguments: Value) -> Value {
        let reply = use_tool(&self.app, &self.key, tool, arguments).await;
        reply.expect(200).json()["result"].clone()
    }

    #[track_caller]
    pub fn text(result: &Value) -> String {
        assert_eq!(result["isError"], false, "{result}");
        result["content"][0]["text"].as_str().unwrap().to_owned()
    }

    pub async fn call(&self, tool: &str, arguments: Value) -> String {
        Self::text(&self.result(tool, arguments).await)
    }

    pub async fn refused(&self, tool: &str, arguments: Value) -> String {
        let result = self.result(tool, arguments).await;
        assert_eq!(result["isError"], true, "{result}");
        result["content"][0]["text"].as_str().unwrap().to_owned()
    }
}

#[tokio::test]
async fn an_app_reads_suggests_and_publishes_what_was_kept() {
    let desk = Desk::new("product-launch").await;
    let home = desk.call("read_content", json!({ "at": "/" })).await;
    assert!(home.starts_with("/  page "), "{home}");
    let at = crate::suggest::tests::find(&home, "h1 ");
    let edits = json!([{ "at": format!("/#{at}"), "do": "set", "value": "A better title" }]);
    let ask = json!({ "edits": edits, "note": "A better title" });
    let result = desk.result("edit_content", ask).await;
    let facts = &result["structuredContent"];
    let id = facts["change"].as_str().unwrap().to_owned();
    assert_eq!(facts["state"], "open");
    assert_eq!(facts["edits"], 1);
    assert!(facts["review"]
        .as_str()
        .unwrap()
        .ends_with(&format!("/editor/?change={id}")));
    let text = Desk::text(&result);
    assert!(
        text.contains("A better title") && text.contains(&id),
        "{text}"
    );
    // The page is as it was, and the app cannot publish what nobody has kept.
    assert_eq!(desk.call("read_content", json!({ "at": "/" })).await, home);
    let early = desk
        .refused("publish_change", json!({ "change": id }))
        .await;
    assert!(early.starts_with("needs_person: "), "{early}");
    let read = desk.call("read_change", json!({ "change": id })).await;
    assert!(read.contains("waits for a person"), "{read}");
    let events = desk.app.audit("change.suggest").await;
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].1.as_deref(), Some("Ana"));
    assert_eq!(events[0].2, Some(format!("by Claude: {id}: /")));

    let back = desk.call("undo_change", json!({ "change": id })).await;
    assert!(
        back.starts_with(&format!("The change {id} is taken back.")),
        "{back}"
    );
    let twice = desk.refused("undo_change", json!({ "change": id })).await;
    assert!(twice.contains("is discarded"), "{twice}");
}

#[tokio::test]
async fn a_new_page_is_made_and_taken_back() {
    let desk = Desk::new("product-launch").await;
    let ask = json!({
        "kind": "page",
        "title": "Pricing",
        "blocks": [{ "kind": "heading", "level": 1, "text": "Pricing" }],
    });
    let result = desk.result("create_content", ask).await;
    let id = result["structuredContent"]["change"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(Desk::text(&result).contains("(a new draft of this change"));
    let read = desk.call("read_content", json!({ "at": "/pricing" })).await;
    assert!(read.contains("made by Claude, not read yet"), "{read}");
    let back = desk.call("undo_change", json!({ "change": id })).await;
    assert!(
        back.contains("One new draft of it is in the trash."),
        "{back}"
    );
    let gone = desk
        .refused("read_content", json!({ "at": "/pricing" }))
        .await;
    assert!(gone.starts_with("ref_not_found: "), "{gone}");
}

#[tokio::test]
async fn every_part_of_the_site_can_be_read() {
    let desk = Desk::new("blog").await;
    for (part, has) in [
        ("overview", "\ncollections ("),
        ("collections", "title: text, the title, required"),
        ("blocks", "\nheading: "),
        ("design", "color.accent \"Accent\" = \"#"),
    ] {
        let text = desk.call("get_site", json!({ "part": part })).await;
        assert!(text.contains(has), "{part}: {text}");
        assert!(text.len() < 40_000, "{part}: {}", text.len());
    }
}

#[tokio::test]
async fn whoever_lost_a_right_meanwhile_writes_nothing() {
    let desk = Desk::new("product-launch").await;
    let caller = |role, design| super::super::tools::Caller {
        connection: String::new(),
        app: "Claude".into(),
        site: desk.site.clone(),
        level: Level::Suggest,
        user: crate::suggest::tests::as_user(&desk.owner.id, "Ana", role, design),
        ip: None,
        limits: connections::Limits::default(),
        last_used_at: None,
    };
    let id: String = sqlx::query_scalar("SELECT id FROM ai_connections")
        .fetch_one(&desk.app.pool)
        .await
        .unwrap();
    use gesso_core::roles::Role;
    let design: bool = sqlx::query_scalar("SELECT may_design FROM users WHERE id = ?")
        .bind(&desk.owner.id)
        .fetch_one(&desk.app.pool)
        .await
        .unwrap();
    for (connection, role, may, open) in [
        (id.as_str(), Role::Owner, design, true),
        (id.as_str(), Role::Editor, design, false),
        (id.as_str(), Role::Owner, !design, false),
        ("ended", Role::Owner, design, false),
    ] {
        let mut caller = caller(role, may);
        connection.clone_into(&mut caller.connection);
        let turn = caller.begin(&desk.app.state).await;
        assert_eq!(turn.is_ok(), open, "{connection} {role:?} {may}");
    }
}

/// A draft in which a person wrote is theirs by now.
#[tokio::test]
async fn a_draft_that_somebody_wrote_in_is_named_when_a_change_is_taken_back() {
    let desk = Desk::new("product-launch").await;
    let ask = json!({
        "kind": "page",
        "title": "Jobs",
        "blocks": [{ "kind": "heading", "level": 1, "text": "Jobs" }],
    });
    let result = desk.result("create_content", ask).await;
    let id = result["structuredContent"]["change"].as_str().unwrap();
    let ben = desk.app.person("Ben", "editor").await;
    let page: String = sqlx::query_scalar("SELECT id FROM pages WHERE slug = 'jobs'")
        .fetch_one(&desk.app.pool)
        .await
        .unwrap();
    let target = gesso_core::content::Target::page(&page);
    let mut conn = desk.app.pool.acquire().await.unwrap();
    let doc = gesso_db::targets::Doc::get_in(&mut conn, &target).await;
    drop(conn);
    let set = gesso_core::changes::Op::Set {
        id: doc.unwrap().unwrap().node().children[0].id.clone(),
        prop: "anchor".into(),
        value: json!("work"),
    };
    let new = gesso_db::changes::NewChange {
        site_id: &desk.site,
        target: &target,
        source: gesso_core::changes::ChangeSource::User,
        patch: vec![set],
        built: &[],
        created_by: Some(&ben.id),
        ip: None,
        keep: true,
        right: gesso_db::Right::Design,
    };
    let here = gesso_db::sessions::Asked::Here;
    let base = gesso_db::revisions::Base::default();
    let saved = gesso_db::changes::save(&desk.app.pool, here, new, base).await;
    saved.unwrap();
    let back = desk.call("undo_change", json!({ "change": id })).await;
    assert!(
        back.contains("The draft /jobs stays, because Ben has written in it."),
        "{back}"
    );
}

/// What is too long is refused before the call takes its turn at the database.
#[tokio::test]
async fn a_text_that_is_too_long_holds_nobody_up() {
    let desk = Desk::new("blog").await;
    let post = "posts/the-list-on-the-fridge";
    let set = |at: &str, value: String| json!([{ "at": at, "do": "set", "value": value }]);
    // Not one of the connections, so its turn never comes.
    let caller = super::super::tools::Caller {
        connection: "ended".into(),
        app: "Claude".into(),
        site: desk.site.clone(),
        level: Level::Suggest,
        user: crate::suggest::tests::as_user(
            &desk.owner.id,
            "Ana",
            gesso_core::roles::Role::Owner,
            true,
        ),
        ip: None,
        limits: connections::Limits::default(),
        last_used_at: None,
    };
    let block = json!([{ "kind": "text", "text": "word ".repeat(9_000) }]);
    let long = "word ".repeat(120_000);
    let new = |kind: &str| json!({ "kind": kind, "title": "Long" });
    let mut page = new("page");
    page["blocks"] = block.clone();
    let mut entry = new("posts");
    entry["fields"] = json!({ "body": long });
    let body = format!("{post}#body");
    let insert = json!([{ "at": "/", "do": "insert", "blocks": block }]);
    for (tool, ask, says) in [
        ("create_content", page, "32,000"),
        ("create_content", entry, "512 KB"),
        (
            "edit_content",
            json!({ "edits": insert, "note": "n" }),
            "32,000",
        ),
        (
            "edit_content",
            json!({ "edits": set(&body, long.clone()), "note": "n" }),
            "512 KB",
        ),
    ] {
        let tool = TOOLS.iter().find(|one| one.name == tool).unwrap();
        let ask = ask.as_object().unwrap().clone();
        let done = super::super::tools::run(tool, &desk.app.state, &caller, ask).await;
        let Err(Problem::Refused(refusal)) = done else {
            panic!("{} began", tool.name);
        };
        let refusal = refusal.text();
        assert!(refusal.contains(says), "{}: {refusal}", tool.name);
    }
    // An entry holds more than a block does.
    let fits = json!({ "edits": set(&body, "word ".repeat(9_000)), "note": "Long" });
    desk.call("edit_content", fits).await;
}
