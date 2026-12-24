//! Deleting a file or a collection that something still shows.

use crate::testkit::{App, Person};
use gesso_core::content::new_id;
use serde_json::{json, Value};
use std::path::Path;

async fn draft(app: &App, page: &str, tree: &Value) {
    sqlx::query("UPDATE pages SET tree_json = ? WHERE id = ?")
        .bind(tree.to_string())
        .bind(page)
        .execute(&app.pool)
        .await
        .unwrap();
}

/// A page tree with one image.
fn photo(src: &Value) -> Value {
    let image = json!({ "id": new_id(), "kind": "image", "text": src, "props": { "src": src }, "children": [] });
    json!({ "id": new_id(), "kind": "root", "children": [image] })
}

/// A shared component that holds one block.
fn part(kind: &str, more: Value) -> Value {
    let mut node =
        json!({ "id": new_id(), "kind": kind, "props": {}, "style": {}, "children": [] });
    for (key, value) in more.as_object().unwrap() {
        node[key] = value.clone();
    }
    json!({ "id": new_id(), "kind": "section", "props": {}, "style": {}, "children": [node] })
}

/// Save one shared component, and `extra` fields of the appearance.
async fn design(owner: &Person, placement: &str, node: Value, extra: Value) {
    let old = owner.get("/sites/s/appearance").await.expect(200).json();
    let mut body = json!({
        "revision": old["revision"], "links": [], "theme": null,
        "components": [{ "name": "Card", "placement": placement, "node": node }],
    });
    for (key, value) in extra.as_object().unwrap() {
        body[key] = value.clone();
    }
    owner.put("/sites/s/appearance", body).await.expect(200);
}

/// Take the shared parts out of the header and the footer, and delete them.
async fn no_parts(owner: &Person) {
    let mut body = owner.get("/sites/s/appearance").await.expect(200).json();
    body["around"] = json!({ "header": [], "footer": [] });
    owner.put("/sites/s/appearance", body).await.expect(200);
    let list = owner.get("/sites/s/parts").await.expect(200).json();
    for part in list["parts"].as_array().unwrap() {
        let path = format!("/pages/{}", part["id"].as_str().unwrap());
        owner.delete(&path).await.expect(204);
        owner.delete(&format!("{path}/permanent")).await.expect(204);
    }
}

/// Published files whose name holds `id`, below `dir`.
fn copies(dir: &Path, id: &str) -> usize {
    let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
    entries
        .map(|entry| match entry.file_type().unwrap().is_dir() {
            true => copies(&entry.path(), id),
            false => usize::from(entry.file_name().to_string_lossy().contains(id)),
        })
        .sum()
}

#[tokio::test]
async fn a_file_in_the_header_footer_or_icon_is_not_deleted_unasked() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let file = owner.upload(10).await;
    let (id, src) = (file["id"].as_str().unwrap(), &file["src"]);
    let picture = || part("image", json!({ "props": { "src": src } }));
    let card = "the shared part \"Card\"";
    for (placement, node, extra, name) in [
        ("header", picture(), json!({}), card),
        ("footer", picture(), json!({}), card),
        ("library", picture(), json!({}), card),
        (
            "library",
            part("heading", json!({ "content": "Hi" })),
            json!({ "favicon": src }),
            "the site icon",
        ),
    ] {
        design(&owner, placement, node, extra).await;
        let refused = owner.delete(&format!("/media/{id}")).await.expect(409);
        let refused = refused.json();
        assert_eq!(refused["error"], "in_use", "{name}");
        assert_eq!(refused["places"], json!([name]));
        let message = format!("This file is still used in {name}.");
        let told = refused["message"].as_str().unwrap();
        // Only a file in a part that stands nowhere is not on the live site.
        let live = placement != "library" || name != card;
        assert_eq!(
            told.strip_prefix(message.as_str()).unwrap(),
            if live {
                " Visitors will no longer see it there."
            } else {
                ""
            }
        );
        let usage = owner.get(&format!("/media/{id}/usage")).await.json();
        assert_eq!(usage["places"][0]["name"], name);
        let unused = owner.get("/media?unused=true").await.json();
        assert_eq!(unused["items"], json!([]), "{name}");
        no_parts(&owner).await;
    }
    let nothing = part("heading", json!({ "content": "Hi" }));
    design(&owner, "library", nothing, json!({})).await;
    owner.delete(&format!("/media/{id}")).await.expect(204);
}

#[tokio::test]
async fn deleting_a_file_that_visitors_see_updates_the_live_site() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let file = owner.upload(20).await;
    let id = file["id"].as_str().unwrap();
    let page = app.page("photo").await;
    let tree = photo(&file["src"]);
    draft(&app, &page, &tree).await;
    owner
        .post(&format!("/pages/{page}/publish"), json!({}))
        .await
        .expect(200);
    let public = app.state.public_dir.clone();
    assert!(copies(&public, id) > 0, "the site has a copy");
    let refused = owner.delete(&format!("/media/{id}")).await.expect(409);
    assert_eq!(refused.json()["pages"][0]["id"], page.as_str());
    owner
        .delete(&format!("/media/{id}?force=1"))
        .await
        .expect(204);
    assert_eq!(copies(&public, id), 0, "a copy is still public");
    let html = || std::fs::read_to_string(public.join("photo/index.html")).unwrap();
    assert!(!html().contains("<img"), "a broken image: {}", html());

    // Before and after publishing the page again, somebody is told.
    let target = owner.get(&format!("/pages/{page}/link-targets")).await;
    assert_eq!(target.json()["missingImages"], 1);
    let again = owner
        .post(&format!("/pages/{page}/publish"), json!({}))
        .await;
    assert_eq!(again.expect(200).json()["missingImages"], 1);
    assert!(!html().contains("<img"));

    // The same file comes back under the same name, and so does the image.
    let back = owner.upload(20).await;
    assert_eq!(back["id"], id);
    assert!(copies(&public, id) > 0, "the site has no copy");
    assert!(html().contains("<img") && html().contains("srcset"));
    let target = owner.get(&format!("/pages/{page}/link-targets")).await;
    assert_eq!(target.json()["missingImages"], 0);
}

#[tokio::test]
async fn a_collection_listed_only_in_the_header_or_footer_is_not_deleted() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let made = json!({ "name": "News", "slug": "news" });
    let made = owner.post("/sites/s/collections", made).await.expect(201);
    let collection = made.json()["id"].as_str().unwrap().to_owned();
    let path = format!("/collections/{collection}");
    let list = || {
        part(
            "collection-list",
            json!({ "binding": { "collection": "news" } }),
        )
    };
    let ask = json!({ "kind": "collection.delete", "targetId": collection });
    for placement in ["header", "footer"] {
        design(&owner, placement, list(), json!({})).await;
        for refused in [
            owner.delete(&path).await.expect(409),
            owner
                .post("/sites/s/reviews", ask.clone())
                .await
                .expect(409),
        ] {
            assert_eq!(refused.json()["error"], "in_use");
            let part = "the shared part \"Card\"";
            assert_eq!(refused.json()["places"], json!([part]));
        }
        no_parts(&owner).await;
    }
    let nothing = part("heading", json!({ "content": "Hi" }));
    design(&owner, "header", nothing, json!({})).await;
    owner.delete(&path).await.expect(204);
}

#[tokio::test]
async fn replacing_a_file_leaves_pages_in_the_trash_alone() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let (old, new) = (owner.upload(30).await, owner.upload(40).await);
    let mut pages = Vec::new();
    for slug in ["kept", "gone"] {
        let page = app.page(slug).await;
        let tree = photo(&old["src"]);
        draft(&app, &page, &tree).await;
        pages.push(page);
    }
    owner
        .delete(&format!("/pages/{}", pages[1]))
        .await
        .expect(204);
    let path = format!("/media/{}/replace", old["id"].as_str().unwrap());
    let body = json!({ "replacementId": new["id"] });
    let done = owner.post(&path, body).await.expect(200).json();
    assert_eq!(done["pageIds"], json!([pages[0]]));
}
