//! Looking sends nothing out (attack A9): whatever addresses stand in a draft,
//! no call of an app makes this server ask one of them.

use super::working::Desk;
use super::*;
use crate::suggest::tests::files::Elsewhere;

#[tokio::test]
async fn reading_a_draft_asks_nobody() {
    let there = Elsewhere::start().await;
    let app = App::with(|config| config.import_test_allow_loopback = true).await;
    let desk = Desk::on(app, "product-launch").await;
    let ask = json!({
        "name": "shop.png",
        "alt": "The shop",
        "url": there.at("/shop.png?secret=1"),
    });
    let result = desk.result("add_media", ask).await;
    let text = Desk::text(&result);
    let id = result["structuredContent"]["change"].as_str().unwrap();
    let file = text.split_whitespace().find(|w| w.starts_with("media/"));
    let file = file.unwrap();
    let secret = there.at("/?secret=2");
    let page = json!({
        "kind": "page",
        "title": "Leaky",
        "change": id,
        "blocks": [
            { "kind": "image", "src": file },
            { "kind": "text", "text": format!("[Look]({secret}) at this, {secret}") },
            { "kind": "embed", "href": "https://www.youtube.com/watch?v=dQw4w9WgXcQ" },
        ],
    });
    let page = desk.call("create_content", page).await;
    let address = page
        .lines()
        .find_map(|line| line.strip_prefix('/')?.split(' ').next())
        .unwrap();
    let address = format!("/{address}");
    let home = desk.call("read_content", json!({ "at": "/" })).await;
    let button = home
        .lines()
        .find(|line| line.contains("] button "))
        .unwrap();
    let button = crate::suggest::tests::find(button, "button");
    let edits =
        json!([{ "at": format!("/#{button}"), "do": "set", "name": "href", "value": secret }]);
    let ask = json!({ "edits": edits, "note": "Lead away", "change": id });
    desk.call("edit_content", ask).await;

    for view in ["outline", "design"] {
        for at in [address.as_str(), "/", file] {
            let read = desk.result("read_content", json!({ "at": at, "view": view }));
            assert!(read.await["content"].is_array());
        }
    }
    for part in ["overview", "design", "blocks", "changes"] {
        desk.result("get_site", json!({ "part": part })).await;
    }
    let found = desk
        .call("find_content", json!({ "text": "secret=2" }))
        .await;
    assert!(found.contains(&address), "{found}");
    desk.call("find_content", json!({ "links_to": secret }))
        .await;
    desk.call("read_change", json!({})).await;
    let read = desk.call("read_change", json!({ "change": id })).await;
    assert!(
        read.contains("secret=1") && read.contains("secret=2"),
        "{read}"
    );
    // And the draft as the editor shows it.
    let slug = address.trim_start_matches('/');
    let page: String = sqlx::query_scalar("SELECT id FROM pages WHERE slug = ?")
        .bind(slug)
        .fetch_one(&desk.app.pool)
        .await
        .unwrap();
    let editor = desk.owner.get(&format!("/api/editor/pages/{page}")).await;
    assert!(editor.expect(200).text.contains("secret=2"));
    desk.call("undo_change", json!({ "change": id })).await;
    assert_eq!(there.count(), 0);
}
