//! `add_media`: a file that comes with a change, and the one moment at which
//! somebody else is asked for it.

use super::*;
use crate::suggest::files::{self, New as NewFile};
use std::io::Cursor;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

fn picture(shade: u8) -> Vec<u8> {
    let mut png = Cursor::new(Vec::new());
    image::RgbImage::from_pixel(40, 30, image::Rgb([shade; 3]))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    png.into_inner()
}

/// Another website. It has `/shop.png`, and notes who asks for what.
pub(crate) struct Elsewhere {
    port: u16,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Elsewhere {
    pub async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let asked: Arc<Mutex<Vec<String>>> = Arc::default();
        let notes = Arc::clone(&asked);
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut buf = Vec::new();
                while !buf.ends_with(b"\r\n\r\n") {
                    let mut chunk = [0; 4096];
                    match stream.read(&mut chunk).await {
                        Ok(n) if n > 0 => buf.extend_from_slice(&chunk[..n]),
                        _ => break,
                    }
                }
                let line = String::from_utf8_lossy(&buf);
                let line = line.lines().next().unwrap_or_default().to_owned();
                let found = line.contains("/shop.png");
                notes.lock().unwrap().push(line);
                let (status, body) = match found {
                    true => ("200 OK", picture(77)),
                    false => ("404 Not Found", Vec::new()),
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes()).await;
                let _ = stream.write_all(&body).await;
            }
        });
        Self { port, asked }
    }

    pub fn at(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    pub fn count(&self) -> usize {
        self.asked.lock().unwrap().len()
    }
}

impl Bench {
    pub(super) async fn near() -> Self {
        let app = App::with(|config| config.import_test_allow_loopback = true).await;
        Self::on(app, "product-launch").await
    }

    /// The person with a session, as in the editor.
    async fn signed_in(&self) -> AuthUser {
        let token = crate::auth::hash_secret(&gesso_core::content::new_id());
        let (pool, now) = (&self.app.pool, gesso_db::now_ms());
        let id = &self.user.0.user_id;
        let made = gesso_db::sessions::create(pool, &token, id, now, now + 60_000).await;
        made.unwrap();
        let user = gesso_db::sessions::lookup(pool, &token, now).await;
        AuthUser(user.unwrap().unwrap())
    }

    /// The short address of a new file, its change, and where to send it.
    pub(super) async fn add_file(
        &self,
        change: Option<&str>,
        url: Option<&str>,
        alt: &str,
    ) -> Result<(String, String, Option<String>), Refusal> {
        let mut tx = gesso_db::begin_immediate(&self.app.pool).await.unwrap();
        let new = NewFile {
            name: "shop.png",
            alt,
            url,
            change,
        };
        let state = &self.app.state;
        let added = files::add(&mut tx, state, &self.site, self.who(), new).await;
        let (done, token) = refusal(added)?;
        tx.commit().await.unwrap();
        let line = &done.files[0];
        let address = line.split(' ').next().unwrap().to_owned();
        assert!(line.contains("(not loaded yet)"), "{line}");
        Ok((address, done.set.id, token))
    }

    /// Keep as the review does it: files first.
    async fn load_and_keep(&self, id: &str, which: Which<'_>) -> Result<Kept, String> {
        let set = self.set(id).await;
        let state = &self.app.state;
        let loaded = files::load(state, (&self.signed_in().await, None), &set, which).await;
        if let Err(fail) = loaded {
            return Err(body_of(fail.into_response()).await);
        }
        self.try_keep(id, which).await
    }

    async fn try_keep(&self, id: &str, which: Which<'_>) -> Result<Kept, String> {
        let set = self.set(id).await;
        let state = &self.app.state;
        let mut tx = gesso_db::begin_immediate(&self.app.pool).await.unwrap();
        let bypass = Bypass::default();
        let who = (&self.user, None);
        let kept = decide::keep(&mut tx, state, who, &bypass, &set, which, &BTreeMap::new()).await;
        match kept {
            Ok((kept, after)) => {
                tx.commit().await.unwrap();
                after.run(state).await;
                Ok(kept)
            }
            Err(fail) => Err(body_of(fail.into_response()).await),
        }
    }

    async fn stored(&self, at: &str) -> String {
        let target = self.target(at).await;
        serde_json::to_string(&self.doc(&target).await.node()).unwrap()
    }
}

async fn body_of(response: axum::response::Response) -> String {
    let status = response.status();
    let body = axum::body::to_bytes(response.into_body(), 100_000).await;
    format!("{status} {}", String::from_utf8_lossy(&body.unwrap()))
}

fn image(at: &str, file: &str) -> Value {
    let blocks = json!([{ "kind": "image", "src": file }]);
    json!([{ "at": at, "do": "insert", "place": "after", "blocks": blocks }])
}

#[tokio::test]
async fn an_address_is_asked_when_a_person_keeps_and_not_before() {
    let there = Elsewhere::start().await;
    let bench = Bench::near().await;
    let url = there.at("/shop.png?note=private");
    let (file, id, token) = bench.add_file(None, Some(&url), "The shop").await.unwrap();
    assert!(token.is_none());
    let home = bench.read("/").await;
    let at = format!("/#{}", find(&home, "h1 "));
    let none = Map::new();
    let done = bench.edit_in(Some(&id), image(&at, &file), none).await;
    let done = done.unwrap();
    let told = done.docs[0].lines.join("\n");
    assert!(
        told.contains(&format!("image {file} (not loaded yet) alt=\"The shop\"")),
        "{told}"
    );
    // Reading the change, and even keeping it without the step before.
    let mut conn = bench.app.pool.acquire().await.unwrap();
    let read = tell::read(
        &mut conn,
        &bench.app.state,
        &bench.site,
        bench.who(),
        Some(&id),
    )
    .await;
    let read = refusal(read).unwrap().text;
    drop(conn);
    assert!(
        read.contains(&format!("loaded from {url} when a person keeps")),
        "{read}"
    );
    let early = bench.try_keep(&id, Which::All).await.unwrap_err();
    assert!(
        early.starts_with("409") && early.contains("is not loaded yet"),
        "{early}"
    );
    assert_eq!(there.count(), 0);
    assert_eq!(bench.count("media").await, 0);

    bench.load_and_keep(&id, Which::All).await.unwrap();
    assert_eq!(there.count(), 1);
    let media: String = sqlx::query_scalar("SELECT id FROM media WHERE alt = 'The shop'")
        .fetch_one(&bench.app.pool)
        .await
        .unwrap();
    let stored = bench.stored("/").await;
    assert!(stored.contains(&format!("/media/{media}.png")), "{stored}");
    assert!(!stored.contains(".file"), "{stored}");
    assert_eq!(bench.set(&id).await.state, change_sets::State::Kept);
    // The address that the app knows leads to it still.
    files::clear(&bench.app.state).await.unwrap();
    assert_eq!(bench.count("media").await, 1);
}

#[tokio::test]
async fn a_deleted_file_that_an_app_brings_is_on_live_pages_again() {
    let there = Elsewhere::start().await;
    let bench = Bench::near().await;
    let (app, owner) = (&bench.app, &bench.owner);
    let sent = owner.send_file("/media", "a.png", &picture(77), &[]).await;
    let file = sent.expect(201).json();
    let page = gesso_core::content::new_id();
    let image =
        json!({ "id": "i", "kind": "image", "props": { "src": file["src"] }, "children": [] });
    let tree = json!({ "id": "r", "kind": "root", "children": [image] });
    let new = "INSERT INTO pages (id, site_id, slug, title, tree_json, seo_json, updated_at)
         VALUES (?, ?, 'photo', 'Photo', ?, '{}', 1)";
    sqlx::query(new)
        .bind(&page)
        .bind(&bench.site)
        .bind(tree.to_string())
        .execute(&app.pool)
        .await
        .unwrap();
    owner.publish(&format!("/pages/{page}")).await.expect(200);
    let gone = format!("/media/{}?force=1", file["id"].as_str().unwrap());
    owner.delete(&gone).await.expect(204);
    let html = || {
        let html = app.state.public_dir.join("photo/index.html");
        std::fs::read_to_string(html).unwrap()
    };
    assert!(!html().contains("<img"));

    let url = there.at("/shop.png");
    let (new, id, _) = bench.add_file(None, Some(&url), "The shop").await.unwrap();
    let home = bench.read("/").await;
    let at = format!("/#{}", find(&home, "h1 "));
    let edit = bench.edit_in(Some(&id), self::image(&at, &new), Map::new());
    edit.await.unwrap();
    bench.load_and_keep(&id, Which::All).await.unwrap();
    app.state.media.arrived.settled().await;
    assert!(html().contains("<img"));
}

#[tokio::test]
async fn a_file_that_cannot_be_loaded_stops_nothing_for_good() {
    let there = Elsewhere::start().await;
    let bench = Bench::near().await;
    let url = there.at("/gone.png");
    let (file, id, _) = bench.add_file(None, Some(&url), "Gone").await.unwrap();
    let blocks = json!([
        { "kind": "heading", "level": 1, "text": "Our shop" },
        { "kind": "image", "src": file },
        { "kind": "text", "text": format!("Look: ![Gone]({file}) here.") },
    ]);
    let made = bench
        .create(New {
            title: "Shop",
            change: Some(&id),
            blocks: blocks.as_array().map(Vec::as_slice),
            ..NEW
        })
        .await;
    made.unwrap();
    let failed = bench.load_and_keep(&id, Which::All).await.unwrap_err();
    assert!(
        failed.contains("shop.png") && failed.contains("Nothing is at its address any more."),
        "{failed}"
    );
    // The person discards the file, and keeps the page without it.
    let parts = {
        let mut conn = bench.app.pool.acquire().await.unwrap();
        change_sets::parts_in(&mut conn, &id).await.unwrap()
    };
    let subject = parts
        .iter()
        .find(|p| p.kind == "file")
        .unwrap()
        .subject
        .clone();
    let set = bench.set(&id).await;
    let mut tx = gesso_db::begin_immediate(&bench.app.pool).await.unwrap();
    let by = (Some(bench.user.0.user_id.as_str()), None);
    let only = [subject.clone()];
    let which = Which::Only(&only);
    decide::take_back(&mut tx, &bench.app.state, by, &set, which)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let stored = bench.stored("/shop").await;
    assert!(!stored.contains(&subject), "{stored}");
    bench.load_and_keep(&id, Which::All).await.unwrap();
    let page = bench.read("/shop").await;
    assert!(
        page.contains("image (no file yet)") && page.contains("Our shop"),
        "{page}"
    );
    // Whose draft it is was not lost by writing it again.
    assert!(!page.contains("not read yet"), "{page}");
    assert_eq!(bench.count("media").await, 0);
}

#[tokio::test]
async fn entries_take_a_new_file_in_their_fields() {
    let there = Elsewhere::start().await;
    let app = App::with(|config| config.import_test_allow_loopback = true).await;
    let bench = Bench::on(app, "blog").await;
    let url = there.at("/shop.png");
    let (file, id, _) = bench.add_file(None, Some(&url), "The shop").await.unwrap();
    let shape = bench.read("posts/the-list-on-the-fridge").await;
    let field = if shape.contains("[cover]") {
        "cover"
    } else {
        "image"
    };
    let set = json!([{ "at": format!("posts/the-list-on-the-fridge#{field}"), "do": "set", "value": file }]);
    let none = Map::new();
    bench.edit_in(Some(&id), set, none).await.unwrap();
    let only = [bench.target("posts/the-list-on-the-fridge").await.id];
    // The file comes with the entry that shows it.
    bench.load_and_keep(&id, Which::Only(&only)).await.unwrap();
    assert_eq!(bench.set(&id).await.state, change_sets::State::Kept);
    let media: String = sqlx::query_scalar("SELECT id FROM media WHERE alt = 'The shop'")
        .fetch_one(&bench.app.pool)
        .await
        .unwrap();
    let stored = bench.stored("posts/the-list-on-the-fridge").await;
    assert!(stored.contains(&media), "{stored}");
}

#[tokio::test]
async fn a_file_belongs_to_its_change_and_its_app() {
    let bench = Bench::near().await;
    let url = "https://pictures.example/a.png";
    let (file, id, _) = bench.add_file(None, Some(url), "").await.unwrap();
    let home = bench.read("/").await;
    let at = format!("/#{}", find(&home, "h1 "));
    let other = bench.edit(image(&at, &file)).await.unwrap_err().text();
    assert!(
        other.contains("another change") && other.contains(&id),
        "{other}"
    );
    // An empty text says that the picture is decoration.
    let none = Map::new();
    let done = bench
        .edit_in(Some(&id), image(&at, &file), none)
        .await
        .unwrap();
    let told = done.docs[0].lines.join("\n");
    assert!(told.contains("(decoration)"), "{told}");
    let alt = json!([{ "at": file, "do": "set", "value": "Later" }]);
    let not = bench
        .edit_in(Some(&id), alt, Map::new())
        .await
        .unwrap_err()
        .text();
    assert!(not.contains("is not loaded yet"), "{not}");
    let mut stranger = Bench {
        key: bench.connect(&bench.user.0.user_id).await,
        ..bench
    };
    let not = stranger.edit(image(&at, &file)).await.unwrap_err();
    assert_eq!(not.code.as_str(), "value_refused");
    assert!(!not.text().contains(&id), "{}", not.text());
    stranger.key.clear();
    for bad in [
        "shop.png",
        "file:///etc/passwd",
        "data:image/png;base64,AAAA",
        "https://me:secret@pictures.example/a.png",
        "javascript:alert(1)",
        &format!("https://pictures.example/{}", "a".repeat(2_000)),
    ] {
        let not = stranger.add_file(None, Some(bad), "").await.unwrap_err();
        assert_eq!(not.code.as_str(), "value_refused", "{bad}");
    }
}

/// Loading takes a while. Whoever was signed out meanwhile brings nothing.
#[tokio::test]
async fn a_person_who_is_gone_loads_nothing() {
    let there = Elsewhere::start().await;
    let bench = Bench::near().await;
    let url = there.at("/shop.png");
    let (_, id, _) = bench.add_file(None, Some(&url), "The shop").await.unwrap();
    let set = bench.set(&id).await;
    let person = bench.signed_in().await;
    sqlx::query("DELETE FROM sessions")
        .execute(&bench.app.pool)
        .await
        .unwrap();
    let state = &bench.app.state;
    let load = files::load(state, (&person, None), &set, Which::All).await;
    let why = body_of(load.unwrap_err().into_response()).await;
    assert!(why.starts_with("401"), "{why}");
    assert_eq!(bench.count("media").await, 0);
}

#[tokio::test]
async fn what_nobody_kept_leaves_the_library() {
    let there = Elsewhere::start().await;
    let bench = Bench::near().await;
    let url = there.at("/shop.png");
    let (_, id, _) = bench.add_file(None, Some(&url), "The shop").await.unwrap();
    let set = bench.set(&id).await;
    let state = &bench.app.state;
    let person = bench.signed_in().await;
    let load = files::load(state, (&person, None), &set, Which::All);
    assert!(load.await.is_ok());
    assert_eq!(bench.count("media").await, 1);
    files::clear(state).await.unwrap();
    assert_eq!(bench.count("media").await, 1, "somebody can keep it still");
    bench.take_back(&id).await;
    files::clear(state).await.unwrap();
    assert_eq!(bench.count("media").await, 0);
    let log = bench.app.audit("media.delete").await;
    assert_eq!(log.len(), 1);

    // One that the library had before stays, and one that a page shows.
    let own = bench.owner.upload(77).await;
    let (file, id, _) = bench.add_file(None, Some(&url), "The shop").await.unwrap();
    let set = bench.set(&id).await;
    assert!(files::load(state, (&person, None), &set, Which::All)
        .await
        .is_ok());
    bench.take_back(&id).await;
    files::clear(state).await.unwrap();
    assert_eq!(bench.count("media").await, 1);
    drop((own, file));
}

/// In the text of an entry as well as in a block of its own.
#[tokio::test]
async fn a_new_file_stands_in_a_formatted_text_until_it_is_here() {
    let there = Elsewhere::start().await;
    let app = App::with(|config| config.import_test_allow_loopback = true).await;
    let bench = Bench::on(app, "blog").await;
    let url = there.at("/shop.png");
    let (file, id, _) = bench.add_file(None, Some(&url), "").await.unwrap();
    let at = "posts/the-list-on-the-fridge#body";
    let text = format!("![A tulip]({file})\n\nBetween ![A leaf]({file}) words.\n\nThe end.");
    let set = json!([{ "at": at, "do": "set", "value": text }]);
    let done = bench.edit_in(Some(&id), set, Map::new()).await.unwrap();
    let answer = done.text("http://x");
    assert_eq!(answer.matches(&format!("]({file})")).count(), 2, "{answer}");
    bench.load_and_keep(&id, Which::All).await.unwrap();
    let media: String = sqlx::query_scalar("SELECT id FROM media ORDER BY created_at DESC")
        .fetch_one(&bench.app.pool)
        .await
        .unwrap();
    let stored = bench.stored("posts/the-list-on-the-fridge").await;
    let picture = format!("/media/{media}.png");
    assert_eq!(stored.matches(&picture).count(), 2, "{stored}");
    // The same in a draft that is new, and nothing of it once it is discarded.
    let (file, id, _) = bench.add_file(None, Some(&url), "").await.unwrap();
    let fields = json!({ "body": format!("![A tulip]({file})\n\nWords") });
    let new = New {
        kind: "posts",
        title: "Tulips",
        fields: fields.as_object(),
        change: Some(&id),
        ..NEW
    };
    bench.create(new).await.unwrap();
    let read = bench.read("posts/tulips#body").await;
    assert!(read.contains(&format!("![A tulip]({file})")), "{read}");
}
