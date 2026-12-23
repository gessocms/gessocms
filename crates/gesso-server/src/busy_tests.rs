//! What people get while somebody else writes for too long.

use crate::testkit::App;
use axum::http::{header, Method};
use serde_json::json;
use std::io::Write as _;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn whoever_gets_no_turn_is_asked_to_try_again_and_loses_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let app = App::on_disk(dir.path(), |c| c.webhook_test_allow_loopback = true).await;
    let owner = app.person("olga", "owner").await;
    let page = format!("/pages/{}", app.page("about").await);
    let fields = json!([{ "label": "Notes", "kind": "textarea", "required": true }]);
    let form = json!({ "title": "Write to us", "fields": fields });
    let form = owner.post("/sites/s/forms", form).await.expect(201).json();
    let form = format!("/forms/{}", form["id"].as_str().unwrap());
    let hook = json!({ "url": "http://127.0.0.1:9/", "events": ["content.updated"] });
    let hook = owner.post("/webhooks", hook).await.expect(201).json();
    let hook = format!("/webhooks/{}/test", hook["id"].as_str().unwrap());
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    zip.start_file("index.html", zip::write::SimpleFileOptions::default())
        .unwrap();
    zip.write_all(b"<h1>Hello</h1>").unwrap();
    let zip = zip.finish().unwrap().into_inner();

    let long = gesso_db::begin_immediate(&app.pool).await.unwrap();
    let text = "field0=A+long+%3Cletter%3E";
    let (save, sent, tested, imported) = tokio::join!(
        owner.patch(&page, json!({ "title": "New" })),
        app.visit(Method::POST, &form, text, "http://localhost:4848"),
        owner.post(&hook, json!({})),
        owner.send_file("/import", "site.zip", &zip, &[]),
    );
    drop(long);
    for reply in [&save, &sent, &tested, &imported] {
        assert_eq!(reply.status, 503, "{}", reply.text);
        assert_eq!(reply.headers[header::RETRY_AFTER], "1");
    }
    for reply in [save, tested, imported] {
        assert_eq!(reply.json()["error"], "busy");
    }
    assert!(sent.text.contains("A long &lt;letter&gt;</textarea>"));
    assert!(sent.text.contains("The form was not sent") && sent.text.contains("type=\"submit\""));

    owner
        .patch(&page, json!({ "title": "New" }))
        .await
        .expect(200);
    let sent = app.visit(Method::POST, &form, text, "http://localhost:4848");
    sent.await.expect(200);
    let kept: i64 = sqlx::query_scalar("SELECT count(*) FROM form_submissions")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(kept, 1);
}
