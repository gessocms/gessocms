//! What taking an import back asks for: the state now, and not what was written
//! down when the import ran.

use super::*;
use axum::http::Method;

const BYPASS: (&str, &str) = (
    crate::policy::BYPASS_HEADER,
    "It%20was%20the%20wrong%20file",
);

/// An import of three posts, as drafts or as they were.
async fn three(app: &App, owner: &Person, publish: &str) -> String {
    let id = upload(app, owner, "old.xml", many(3).as_bytes()).await;
    choose(owner, &id, |c| c["publish"] = json!(publish)).await;
    assert_eq!(go(app, owner, &id).await["state"], "done");
    id
}

async fn item(app: &App, slug: &str) -> String {
    let sql = "SELECT id FROM items WHERE slug = ?";
    let id = sqlx::query_scalar(sql).bind(slug);
    id.fetch_one(&app.pool).await.unwrap()
}

async fn ask_for_approval(owner: &Person) {
    let policy = json!({ "requireApproval": true });
    owner.put("/sites/s/policy", policy).await.expect(200);
}

/// Ask as an owner who goes ahead without the approval.
async fn forced(person: &Person, path: &str) -> crate::testkit::Reply {
    let body = json!({});
    person.call_with(Method::POST, path, body, &[BYPASS]).await
}

/// The reasons and titles a refusal names.
fn why(refused: &Value) -> Vec<(&str, &str)> {
    assert_eq!(refused["error"], "undo_blocked", "{refused}");
    let named = refused["blockers"].as_array().unwrap().iter();
    named
        .map(|b| (b["reason"].as_str().unwrap(), b["title"].as_str().unwrap()))
        .collect()
}

/// Publishing does not change a draft. It is work all the same, and so are
/// a plan and what people say about it.
#[tokio::test]
async fn what_people_published_or_discussed_is_named_first() {
    let app = app().await;
    let owner = app.person("ada", "owner").await;
    let editor = app.person("eve", "editor").await;
    let id = three(&app, &owner, "drafts").await;
    let undo = format!("/imports/{id}/undo");
    let (shown, planned, talked) = (
        item(&app, "p0").await,
        item(&app, "p1").await,
        item(&app, "p2").await,
    );
    let shown_too = editor.publish(&format!("/items/{shown}")).await;
    shown_too.expect(200);
    let plan = format!("/items/{planned}");
    let now = editor.get(&format!("{plan}/approval")).await.json();
    let later = json!({
        "revision": now["revision"], "seen": editor.seen(&plan).await,
        "publish_at": "2099-05-07T07:00:00.000Z",
    });
    editor
        .post(&format!("{plan}/schedule"), later)
        .await
        .expect(200);
    editor
        .post(
            &format!("/items/{talked}/comments"),
            json!({ "body": "Is this still true?" }),
        )
        .await
        .expect(200);
    let refused = owner.post(&undo, Value::Null).await.expect(409).json();
    assert_eq!(
        why(&refused),
        [
            ("published", "P0"),
            ("published", "P1"),
            ("discussed", "P2")
        ]
    );
    assert_eq!(show(&owner, &id).await["state"], "done");

    // In the trash they are out of the way. What people wrote stays there:
    // only an owner deletes that for good.
    for id in [&shown, &planned, &talked] {
        let plan = match id == &planned {
            true => "?plan=2099-05-07T07:00:00.000Z",
            false => "",
        };
        let gone = owner.delete(&format!("/items/{id}{plan}")).await;
        assert!(gone.status.is_success(), "{}", gone.text);
    }
    owner.post(&undo, Value::Null).await.expect(200);
    work(&app).await;
    assert_eq!(show(&owner, &id).await["state"], "undone");
    let left: Vec<String> = sqlx::query_scalar("SELECT id FROM items")
        .fetch_all(&app.pool)
        .await
        .unwrap();
    assert_eq!(left, [talked]);
    app.same_as_a_full_build().await;
}

/// The import recorded drafts, or was public before the site asked for
/// approval. What counts is what visitors see when it is taken back.
#[tokio::test]
async fn what_is_public_now_needs_approval_to_go() {
    let app = app().await;
    let owner = app.person("ada", "owner").await;
    let editor = app.person("eve", "editor").await;
    let id = three(&app, &owner, "as_before").await;
    // As if the import had not put it online itself.
    sqlx::query("UPDATE import_entries SET live = 0")
        .execute(&app.pool)
        .await
        .unwrap();
    ask_for_approval(&owner).await;
    let undo = format!("/imports/{id}/undo");
    for person in [&owner, &editor] {
        let refused = person.post(&undo, Value::Null).await.expect(409).json();
        assert_eq!(refused["error"], "approval_required");
    }
    forced(&editor, &undo).await.expect(403);
    forced(&owner, &undo).await.expect(200);
    owner
        .post(&format!("/imports/{id}/cancel"), Value::Null)
        .await
        .expect(200);

    // Going on with it is the same thing, and asks for the same.
    let resume = format!("/imports/{id}/resume");
    for person in [&owner, &editor] {
        let refused = person.post(&resume, json!({})).await.expect(409).json();
        assert_eq!(refused["error"], "approval_required");
    }
    assert_eq!(show(&owner, &id).await["state"], "cancelled");
    assert_eq!(app.audit("approval.bypass").await.len(), 1);
    forced(&owner, &resume).await.expect(200);
    work(&app).await;
    assert_eq!(show(&owner, &id).await["state"], "undone");
    assert_eq!(count(&app, "SELECT count(*) FROM items").await, 0);
    assert_eq!(app.audit("approval.bypass").await.len(), 2);
    assert_eq!(app.events("import.undo").await.len(), 2);
}

/// A site that begins to ask for approval does not lose what is public because
/// somebody was faster by a minute.
#[tokio::test]
async fn an_undo_stops_when_the_site_begins_to_ask_for_approval() {
    let app = app().await;
    let owner = app.person("ada", "owner").await;
    let id = three(&app, &owner, "as_before").await;
    let live = count(&app, LIVE).await;
    let undo = format!("/imports/{id}/undo");
    owner.post(&undo, Value::Null).await.expect(200);
    ask_for_approval(&owner).await;
    work(&app).await;
    let job = show(&owner, &id).await;
    assert_eq!(job["state"], "failed");
    assert!(job["problem"]
        .as_str()
        .unwrap()
        .contains("asks for approval"));
    assert_eq!(count(&app, LIVE).await, live);
    let resume = format!("/imports/{id}/resume");
    let refused = owner.post(&resume, json!({})).await.expect(409).json();
    assert_eq!(refused["error"], "approval_required");
}

/// Work on an import that was half taken back is as safe as before it began.
#[tokio::test]
async fn going_on_with_an_undo_looks_for_work_of_people_again() {
    let app = app().await;
    let owner = app.person("ada", "owner").await;
    let editor = app.person("eve", "editor").await;
    let id = three(&app, &owner, "drafts").await;
    let path = |what: &str| format!("/imports/{id}/{what}");
    owner.post(&path("undo"), Value::Null).await.expect(200);
    owner.post(&path("cancel"), Value::Null).await.expect(200);
    let post = format!("/items/{}", item(&app, "p1").await);
    let title = json!({ "set": { "title": "Mine" } });
    editor.patch(&post, title).await.expect(200);
    let refused = owner.post(&path("resume"), json!({})).await;
    assert_eq!(why(&refused.expect(409).json()), [("edited", "Mine")]);
    owner.delete(&post).await.expect(204);
    owner.post(&path("resume"), json!({})).await.expect(200);
    work(&app).await;
    let left = "SELECT count(*) FROM items WHERE deleted_at IS NOT NULL";
    assert_eq!(count(&app, left).await, 1);
    assert_eq!(count(&app, "SELECT count(*) FROM items").await, 1);
}

/// Whoever takes it back does so in their own name, and only as long as they
/// may.
#[tokio::test]
async fn an_undo_is_made_with_the_rights_of_whoever_asked() {
    let app = app().await;
    let owner = app.person("ada", "owner").await;
    let editor = app.person("eve", "editor").await;
    let id = three(&app, &owner, "drafts").await;
    let path = |what: &str| format!("/imports/{id}/{what}");
    editor.post(&path("undo"), Value::Null).await.expect(200);
    assert_eq!(show(&owner, &id).await["by"], "eve");
    let sql = "UPDATE users SET role = 'viewer' WHERE id = ?";
    let demoted = sqlx::query(sql).bind(&editor.id);
    demoted.execute(&app.pool).await.unwrap();
    work(&app).await;
    assert_eq!(show(&owner, &id).await["state"], "failed");
    assert_eq!(count(&app, "SELECT count(*) FROM items").await, 3);
    owner.post(&path("resume"), json!({})).await.expect(200);
    work(&app).await;
    assert_eq!(show(&owner, &id).await["state"], "undone");
    assert_eq!(count(&app, "SELECT count(*) FROM items").await, 0);
}
