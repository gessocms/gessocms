//! The address that takes a file from an app: once, for an hour, and for as
//! long as the app may suggest.

use super::working::Desk;
use super::*;

pub(super) fn png(shade: u8) -> Vec<u8> {
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(40, 30, image::Rgb([shade; 3]))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    png.into_inner()
}

/// As a program sends it: no cookie, no key.
pub(super) fn put(path: &str, bytes: Vec<u8>) -> Request<Body> {
    Request::put(path)
        .header(header::HOST, "localhost:4848")
        .header(header::CONTENT_LENGTH, bytes.len())
        .body(Body::from(bytes))
        .unwrap()
}

/// The change, the short address of the file, and where it is sent.
pub(super) async fn expect_file(desk: &Desk, name: &str) -> (String, String, String) {
    let ask = json!({ "name": name, "alt": "The shop" });
    let result = desk.result("add_media", ask).await;
    let text = Desk::text(&result);
    let id = result["structuredContent"]["change"].as_str().unwrap();
    let file = text
        .split_whitespace()
        .find(|word| word.starts_with("media/"));
    let to = text
        .split_whitespace()
        .find(|word| word.contains("/mcp/files/"));
    let path = to.unwrap().split("localhost:4848").nth(1).unwrap();
    (id.to_owned(), file.unwrap().to_owned(), path.to_owned())
}

async fn count(app: &App) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM media")
        .fetch_one(&app.pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn an_app_sends_a_file_once() {
    let desk = Desk::new("product-launch").await;
    let (id, file, path) = expect_file(&desk, "shop.png").await;
    let home = desk.call("read_content", json!({ "at": "/" })).await;
    let at = crate::suggest::tests::find(&home, "h1 ");
    let blocks = json!([{ "kind": "image", "src": file }]);
    let edits =
        json!([{ "at": format!("/#{at}"), "do": "insert", "place": "after", "blocks": blocks }]);
    let ask = json!({ "edits": edits, "note": "Show the shop", "change": id });
    let done = desk.call("edit_content", ask).await;
    assert!(done.contains("(not loaded yet)"), "{done}");
    let waits = desk.call("read_change", json!({ "change": id })).await;
    assert!(waits.contains("has not sent this file yet"), "{waits}");

    let sent = desk.app.send(put(&path, png(9))).await.expect(201);
    assert_eq!(sent.headers[header::CACHE_CONTROL], "no-store");
    assert_eq!(sent.json()["change"], json!(id));
    assert_eq!(sent.json()["width"], 40);
    assert_eq!(count(&desk.app).await, 1);
    desk.app.send(put(&path, png(10))).await.expect(404);
    assert_eq!(count(&desk.app).await, 1);

    // The address that the app was told leads to the file from now on.
    let read = desk.call("read_content", json!({ "at": file })).await;
    assert!(
        read.contains("40x30") && !read.contains("not loaded"),
        "{read}"
    );
    let read = desk.call("read_change", json!({ "change": id })).await;
    assert!(read.contains("The file has arrived."), "{read}");
    let patch: String = sqlx::query_scalar("SELECT patch_json FROM changes WHERE set_id = ?")
        .bind(&id)
        .fetch_one(&desk.app.pool)
        .await
        .unwrap();
    assert!(
        patch.contains(".png") && !patch.contains(".file"),
        "{patch}"
    );
    let log = desk.app.audit("media.upload").await;
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].1.as_deref(), Some("Ana"));
    assert!(log[0]
        .2
        .as_deref()
        .unwrap()
        .starts_with("by Claude: image/png"));
}

#[tokio::test]
async fn the_address_ends_with_its_reason() {
    let desk = Desk::new("product-launch").await;
    let app = &desk.app;
    // Another kind of file than its name says, and something that is no file.
    let (_, _, path) = expect_file(&desk, "price-list.pdf").await;
    let other = app.send(put(&path, png(9))).await.expect(409);
    assert!(
        other.text.contains("is of another kind than its name says"),
        "{}",
        other.text
    );
    app.send(put(&path, b"<script>alert(1)</script>".to_vec()))
        .await
        .expect(415);
    assert_eq!(count(app).await, 0);

    // A page of another website cannot send one.
    let (id, _, path) = expect_file(&desk, "shop.png").await;
    let mut foreign = put(&path, png(9));
    let headers = foreign.headers_mut();
    headers.insert(header::ORIGIN, "https://elsewhere.example".parse().unwrap());
    app.send(foreign).await.expect(403);
    app.send(put("/mcp/files/nothing", png(9)))
        .await
        .expect(404);

    // The change was discarded.
    desk.call("undo_change", json!({ "change": id })).await;
    app.send(put(&path, png(9))).await.expect(404);

    // The hour is over.
    let (_, _, path) = expect_file(&desk, "shop.png").await;
    sqlx::query("UPDATE change_files SET token_until = 1")
        .execute(&app.pool)
        .await
        .unwrap();
    app.send(put(&path, png(9))).await.expect(404);

    // The person may not suggest any more, or has ended the connection.
    let (_, _, path) = expect_file(&desk, "shop.png").await;
    let role = |role: &'static str| {
        sqlx::query("UPDATE users SET role = ? WHERE id = ?")
            .bind(role)
            .bind(&desk.owner.id)
            .execute(&app.pool)
    };
    role("viewer").await.unwrap();
    app.send(put(&path, png(9))).await.expect(404);
    role("owner").await.unwrap();
    let list = desk.owner.get("/connect").await.expect(200).json();
    let connection = list["connections"][0]["id"].as_str().unwrap();
    let end = format!("/connect/{connection}");
    desk.owner.delete(&end).await.expect(204);
    app.send(put(&path, png(9))).await.expect(404);
    assert_eq!(count(app).await, 0);
}

/// Describing the pictures of a page takes two calls and not one for each.
#[tokio::test]
async fn one_call_shows_several_pictures() {
    let desk = Desk::new("product-launch").await;
    let mut all = Vec::new();
    for shade in 1..=12 {
        let id = desk.owner.upload(shade).await["id"].clone();
        all.push(format!("media/{}", id.as_str().unwrap()));
    }
    let ask = json!({ "at": all.join(", ") });
    let result = desk.result("read_content", ask).await;
    let content = result["content"].as_array().unwrap();
    let pictures = content.iter().filter(|one| one["type"] == "image");
    assert_eq!(pictures.count(), 12);
    let text = Desk::text(&result);
    for (at, file) in all.iter().enumerate() {
        // Which picture is which.
        let of = text.split("\n\n").nth(at).unwrap();
        let named = of.split("  ").next().unwrap();
        assert!(file.starts_with(named), "{text}");
        assert!(
            of.ends_with(&format!("(picture {} below)", at + 1)),
            "{text}"
        );
    }
    let many = [all.join(","), all[0].clone()].join(",");
    let refused = desk.refused("read_content", json!({ "at": many })).await;
    assert!(refused.contains("at most 12"), "{refused}");
}

/// What apps send counts against the limit of the server like every upload.
#[tokio::test]
async fn a_file_that_does_not_fit_on_the_server_stays_outside() {
    let app = App::with(|config| config.host.storage_limit_mib = Some(0)).await;
    let desk = Desk::on(app, "product-launch").await;
    let (_, _, path) = expect_file(&desk, "shop.png").await;
    let full = desk.app.send(put(&path, png(9))).await.expect(507);
    assert_eq!(full.json()["error"], "no_room");
    assert_eq!(count(&desk.app).await, 0);
}
