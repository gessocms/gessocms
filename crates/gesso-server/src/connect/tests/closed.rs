//! What apps can do while nobody can change anything on the site: read it, and
//! hear in words that the rest waits.

use super::files::{expect_file, png, put};
use super::working::Desk;
use super::*;
use crate::connect::tools::TOOLS as ALL;

async fn close(desk: &Desk, closed: bool) {
    let flags = json!({ "readOnly": closed, "offline": false });
    desk.owner.put("/switch", flags).await.expect(200);
}

async fn count(app: &App, what: &str) -> i64 {
    let count = sqlx::AssertSqlSafe(format!("SELECT count(*) FROM {what}"));
    let count = sqlx::query_scalar(count).fetch_one(&app.pool);
    count.await.unwrap()
}

#[tokio::test]
async fn an_app_reads_and_changes_nothing() {
    let desk = Desk::new("product-launch").await;
    let page = json!({ "kind": "page", "title": "Pricing" });
    let made = desk.result("create_content", page.clone()).await;
    let id = made["structuredContent"]["change"].as_str().unwrap();
    let rows = "(SELECT id, updated_at FROM change_sets UNION SELECT id, updated_at FROM pages)";
    let before = (
        count(&desk.app, rows).await,
        count(&desk.app, "audit_log").await,
    );
    close(&desk, true).await;

    let site = desk.call("get_site", json!({})).await;
    assert!(site.contains("Casa Lume"), "{site}");
    desk.call("read_content", json!({ "at": "/" })).await;
    desk.call("read_change", json!({ "change": id })).await;
    // Every tool that changes something, with arguments that would work.
    let edits = json!([{ "at": "/pricing", "do": "set", "name": "title", "value": "Prices" }]);
    let calls = json!({
        "create_content": page,
        "edit_content": { "edits": edits, "note": "A name" },
        "edit_site": { "note": "A name", "menu": [{ "label": "Home", "to": "/" }] },
        "add_media": { "name": "shop.png", "alt": "The shop" },
        "undo_change": { "change": id },
        "publish_change": { "change": id },
    });
    let mut refused = 0;
    for tool in ALL.iter().filter(|tool| tool.level > Level::Look) {
        let ask = calls[tool.name].clone();
        assert!(
            ask.is_object(),
            "{} is new: say how it is called",
            tool.name
        );
        let said = desk.refused(tool.name, ask).await;
        assert!(said.starts_with("read_only: "), "{}: {said}", tool.name);
        assert!(said.ends_with("Nothing was changed."), "{said}");
        refused += 1;
    }
    assert_eq!(refused, 6);
    // The switch itself is in the log, and nothing else.
    let after = (
        count(&desk.app, rows).await,
        count(&desk.app, "audit_log").await,
    );
    assert_eq!(after, (before.0, before.1 + 1));

    close(&desk, false).await;
    desk.call("undo_change", json!({ "change": id })).await;
}

#[tokio::test]
async fn a_file_waits_outside_also_when_it_was_on_its_way() {
    let desk = Desk::new("product-launch").await;
    let (_, _, path) = expect_file(&desk, "shop.png").await;
    close(&desk, true).await;
    let shut = desk.app.send(put(&path, png(9))).await.expect(503);
    assert_eq!(shut.json()["error"], "read_only");
    close(&desk, false).await;

    // The door is shut while the file arrives.
    let bytes = png(9);
    let (first, rest) = bytes.split_at(20);
    let (send, parts) = tokio::sync::mpsc::channel::<Result<Vec<u8>, std::io::Error>>(1);
    let mut slow = put(&path, bytes.clone());
    *slow.body_mut() = Body::from_stream(tokio_stream::wrappers::ReceiverStream::new(parts));
    let shuts = async {
        send.send(Ok(first.to_vec())).await.unwrap();
        // Taken from the line, so the request is past the door.
        send.reserve().await.unwrap();
        close(&desk, true).await;
        send.send(Ok(rest.to_vec())).await.unwrap();
        drop(send);
    };
    let (reply, ()) = tokio::join!(desk.app.send(slow), shuts);
    assert_eq!(reply.expect(503).json()["error"], "read_only");
    assert_eq!(count(&desk.app, "media").await, 0);
    assert_eq!(
        count(&desk.app, "change_files WHERE media_id IS NULL").await,
        1
    );
    let left = walk(&desk.app.state.media.dir);
    assert_eq!(left, 0, "nothing stays on the disk");

    // The address still works once the site is open.
    close(&desk, false).await;
    desk.app.send(put(&path, bytes)).await.expect(201);
}

fn walk(folder: &std::path::Path) -> usize {
    let Ok(all) = std::fs::read_dir(folder) else {
        return 0;
    };
    let all = all.flatten().map(|one| match one.path() {
        path if path.is_dir() => walk(&path),
        _ => 1,
    });
    all.sum()
}
