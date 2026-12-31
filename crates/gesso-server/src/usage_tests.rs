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

/// The answers are those of now, whether or not Gesso has read the texts since
/// they changed.
#[tokio::test]
async fn where_a_file_is_used_is_known_before_and_after_the_texts_were_read() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let file = owner.upload(10).await;
    let id = file["id"].as_str().unwrap();
    let page = app.page("photo").await;
    let empty = json!({ "id": new_id(), "kind": "root", "children": [] });
    let is_shown = async |shown: bool, when: &str| {
        let usage = owner.get(&format!("/media/{id}/usage")).await.json();
        assert_eq!(
            usage["pages"].as_array().unwrap().len(),
            usize::from(shown),
            "{when}"
        );
        let unused = owner.get("/media?unused=true").await.json();
        assert_eq!(
            unused["items"].as_array().unwrap().len(),
            usize::from(!shown),
            "{when}"
        );
    };
    let read = async || {
        crate::media::uses::read(&app.state, 0).await.unwrap();
        let left = sqlx::query_scalar("SELECT count(*) FROM file_unread");
        let left: i64 = left.fetch_one(&app.pool).await.unwrap();
        assert_eq!(left, 0);
    };
    is_shown(false, "new").await;
    draft(&app, &page, &photo(&file["src"])).await;
    is_shown(true, "put on a page").await;
    read().await;
    is_shown(true, "and read").await;
    owner.delete(&format!("/media/{id}")).await.expect(409);
    draft(&app, &page, &empty).await;
    is_shown(false, "taken off the page").await;
    read().await;
    is_shown(false, "and read").await;
    owner.delete(&format!("/media/{id}")).await.expect(204);
    owner.delete(&format!("/media/{id}")).await.expect(404);
}

/// The row of a file goes before the file, and somebody can publish in between.
#[tokio::test]
async fn a_publish_while_a_file_is_deleted_leaves_no_broken_picture() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let file = owner.upload(20).await;
    let id = file["id"].as_str().unwrap();
    let page = app.page("photo").await;
    draft(&app, &page, &photo(&file["src"])).await;
    let publish = async || {
        let path = format!("/pages/{page}/publish");
        owner.post(&path, json!({})).await.expect(200);
        let html = app.state.public_dir.join("photo/index.html");
        std::fs::read_to_string(html).unwrap()
    };
    assert!(publish().await.contains("<img"));
    let row = gesso_db::media::get(&app.pool, id).await.unwrap().unwrap();
    crate::media::going(&app.state, id).await;
    let mut conn = app.pool.acquire().await.unwrap();
    gesso_db::media::delete_in(&mut conn, id).await.unwrap();
    drop(conn);
    let html = publish().await;
    assert!(!html.contains("<img"), "a broken picture: {html}");
    crate::media::remove_files(&app.state, &row).await;
    assert!(!publish().await.contains("<img"));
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
    app.state.media.arrived.settled().await;
    assert!(copies(&public, id) > 0, "the site has no copy");
    assert!(html().contains("<img") && html().contains("srcset"));
    let target = owner.get(&format!("/pages/{page}/link-targets")).await;
    assert_eq!(target.json()["missingImages"], 0);
}

/// Put `n` copies of a page online, without publishing them.
async fn live_pages(app: &App, page: &str, n: usize) {
    sqlx::query(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?)
         INSERT INTO pages (id, site_id, slug, title, tree_json, updated_at, published_at,
             published_slug, published_title, published_tree_json, published_seo_json)
         SELECT printf('page%022d', i), site_id, 'p' || i, 'P', tree_json, 1, 2,
             'p' || i, 'P', tree_json, seo_json FROM n, pages WHERE id = ?",
    )
    .bind(n as i64)
    .bind(page)
    .execute(&app.pool)
    .await
    .unwrap();
}

/// A live page whose picture somebody deleted all the same.
struct Gap {
    app: App,
    owner: crate::testkit::Person,
    id: String,
}

impl Gap {
    async fn new() -> Self {
        let app = App::new().await;
        let owner = app.person("olga", "owner").await;
        let file = owner.upload(20).await;
        let id = file["id"].as_str().unwrap().to_owned();
        let page = app.page("photo").await;
        draft(&app, &page, &photo(&file["src"])).await;
        owner.publish(&format!("/pages/{page}")).await.expect(200);
        app.state.media.arrived.settled().await;
        let gap = Self { app, owner, id };
        assert!(gap.is_shown());
        gap.delete().await;
        assert!(!gap.is_shown());
        gap
    }

    async fn delete(&self) {
        let path = format!("/media/{}?force=1", self.id);
        self.owner.delete(&path).await.expect(204);
    }

    /// Upload it again, which does not wait for the page.
    async fn bring_back(&self) {
        assert_eq!(self.owner.upload(20).await["id"], self.id.as_str());
    }

    fn is_shown(&self) -> bool {
        let public = &self.app.state.public_dir;
        let html = std::fs::read_to_string(public.join("photo/index.html")).unwrap();
        assert_eq!(html.contains("<img"), copies(public, &self.id) > 0);
        html.contains("<img")
    }
}

#[tokio::test]
async fn an_upload_does_not_wait_for_pages_that_miss_the_file() {
    let gap = Gap::new().await;
    let arrived = &gap.app.state.media.arrived;
    let before = gap.app.state.rebuild.asked();
    let turn = arrived.turn.lock().await;
    // One that nobody waits for comes first and last, and one look finds the other.
    gap.owner.upload(21).await;
    gap.bring_back().await;
    gap.owner.upload(22).await;
    assert!(!gap.is_shown());
    drop(turn);
    arrived.settled().await;
    assert!(gap.is_shown());
    assert_eq!(gap.app.state.rebuild.asked(), before + 1);

    // Nothing is published for a file that no page has.
    gap.owner.upload(23).await;
    arrived.settled().await;
    assert_eq!(gap.app.state.rebuild.asked(), before + 1);
    gap.app.same_as_a_full_build().await;
}

/// Nothing is noted for the look, so the next start has to find the file.
#[tokio::test]
async fn a_file_that_came_back_right_before_a_stop_is_on_its_page_after_the_start() {
    let gap = Gap::new().await;
    let _never = gap.app.state.media.arrived.turn.lock().await;
    gap.bring_back().await;
    assert!(!gap.is_shown());
    crate::publish::start(&gap.app.restart()).await;
    assert!(gap.is_shown());
    gap.app.same_as_a_full_build().await;
}

#[tokio::test]
async fn a_file_that_is_deleted_again_before_the_look_is_on_no_page() {
    let gap = Gap::new().await;
    let arrived = &gap.app.state.media.arrived;
    let turn = arrived.turn.lock().await;
    gap.bring_back().await;
    gap.delete().await;
    drop(turn);
    arrived.settled().await;
    assert!(!gap.is_shown());
    gap.app.same_as_a_full_build().await;

    // And the other way round: it goes and comes while the look waits.
    let turn = arrived.turn.lock().await;
    gap.bring_back().await;
    gap.delete().await;
    gap.bring_back().await;
    drop(turn);
    arrived.settled().await;
    assert!(gap.is_shown());
    gap.app.same_as_a_full_build().await;
}

/// The publish that runs has read the library, and does not know the file.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_that_comes_back_during_a_publish_is_in_the_next_one() {
    let gap = Gap::new().await;
    let rebuild = &gap.app.state.rebuild;
    let page = gap.app.page("other").await;
    live_pages(&gap.app, &page, 50).await;
    let page = format!("/pages/{page}");
    gap.owner.publish(&page).await.expect(200);
    rebuild.idle().await;
    // Every page has the name of the site, which is more than one step takes.
    sqlx::query("UPDATE sites SET name = 'Another'")
        .execute(&gap.app.pool)
        .await
        .unwrap();
    let gate = rebuild.gate.clone();
    let (held, ready) = std::sync::mpsc::channel();
    let (go_on, wait) = std::sync::mpsc::channel::<()>();
    let holds = std::thread::spawn(move || {
        let _held = gate.lock();
        held.send(()).unwrap();
        let _ = wait.recv();
    });
    ready.recv().unwrap();
    let before = rebuild.asked();
    gap.owner.publish(&page).await.expect(200);
    assert!(rebuild.is_running());
    gap.bring_back().await;
    let next = async {
        while rebuild.asked() < before + 2 {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    };
    let soon = std::time::Duration::from_secs(20);
    tokio::time::timeout(soon, next).await.unwrap();
    assert!(!gap.is_shown());
    go_on.send(()).unwrap();
    holds.join().unwrap();
    gap.app.state.media.arrived.settled().await;
    // It is answered after its first step, and this page can come after that.
    rebuild.idle().await;
    assert!(gap.is_shown());
    gap.app.same_as_a_full_build().await;
}

/// A site that is closed to changes still gets what was uploaded before.
#[tokio::test]
async fn a_file_that_came_back_right_before_the_site_was_closed_is_on_its_page() {
    let gap = Gap::new().await;
    let state = &gap.app.state;
    let turn = state.media.arrived.turn.lock().await;
    gap.bring_back().await;
    let last = gesso_db::begin_immediate(&gap.app.pool).await.unwrap();
    let stopped = crate::host::switch::Stopped::after(state, last).await;
    assert!(state.switch.now().read_only());
    drop(turn);
    state.media.arrived.settled().await;
    assert!(gap.is_shown());
    drop(stopped.unwrap());
    gap.app.same_as_a_full_build().await;
}

/// Counted in steps of SQLite: what an upload costs does not follow from how much
/// is online, and a folder of files is one look.
#[tokio::test]
async fn an_upload_reads_no_page_and_many_are_one_look() {
    let mut answers = Vec::new();
    for pages in [10, 1000] {
        let dir = tempfile::tempdir().unwrap();
        let (app, steps) = App::counted(dir.path()).await;
        let owner = app.person("olga", "owner").await;
        let page = app.page("a").await;
        live_pages(&app, &page, pages).await;
        let arrived = &app.state.media.arrived;
        owner.upload(0).await;
        arrived.settled().await;

        let mut shade = 1;
        let mut looks = Vec::new();
        for files in [2, 20] {
            let turn = arrived.turn.lock().await;
            steps.take();
            for _ in 0..files {
                owner.upload(shade).await;
                shade += 1;
            }
            let answered = steps.take();
            if files == 20 {
                answers.push(answered);
            }
            drop(turn);
            arrived.settled().await;
            looks.push(steps.take());
        }
        let (two, all) = (looks[0], looks[1]);
        assert!(all < two * 2, "{all} steps for 20 files, {two} for two");
    }
    let (few, many) = (answers[0], answers[1]);
    assert!(many < few + few / 5, "{few} steps, {many} on a larger site");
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
