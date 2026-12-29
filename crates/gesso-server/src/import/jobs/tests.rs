//! Whole imports, from the upload to the page a visitor gets.

mod closed;
mod moved;
mod rights;

use super::*;
use crate::testkit::{App, Person};
use gesso_db::imports::{Outcome, Step};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// An old site on a loopback port that has a picture at every address.
struct Old {
    port: u16,
    is_down: Arc<AtomicBool>,
    asked: Arc<AtomicUsize>,
}

impl Old {
    async fn start() -> Self {
        Self::with("").await
    }

    /// `page` is what it says at addresses that are no pictures.
    async fn with(page: &str) -> Self {
        Self::answering(page, &[]).await
    }

    /// The same, with an answer of its own for some paths.
    async fn answering(page: &str, own: &[(&str, &str)]) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let old = Self {
            port: listener.local_addr().unwrap().port(),
            is_down: Arc::default(),
            asked: Arc::default(),
        };
        let (is_down, asked) = (Arc::clone(&old.is_down), Arc::clone(&old.asked));
        let here = |text: &str| text.replace("PORT", &old.port.to_string());
        let page = here(page);
        let own: HashMap<String, String> = own
            .iter()
            .map(|(path, text)| ((*path).to_owned(), here(text)))
            .collect();
        let own = Arc::new(own);
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                if is_down.load(Ordering::SeqCst) {
                    asked.fetch_add(1, Ordering::SeqCst);
                    continue;
                }
                let (asked, page, own) = (Arc::clone(&asked), page.clone(), Arc::clone(&own));
                tokio::spawn(async move {
                    let mut buf = vec![0; 8192];
                    let n = stream.read(&mut buf).await.unwrap_or(0);
                    asked.fetch_add(1, Ordering::SeqCst);
                    let head = String::from_utf8_lossy(&buf[..n]).into_owned();
                    let path = head.split(' ').nth(1).unwrap_or("").to_owned();
                    let is_picture = [".jpg", ".png"].iter().any(|ext| path.ends_with(ext));
                    let known = own.get(path.split('?').next().unwrap_or(""));
                    let (kind, body) = match (known, is_picture) {
                        (Some(own), _) if own.starts_with(['{', '[']) => {
                            ("application/json", own.clone().into_bytes())
                        }
                        (Some(own), _) => ("text/html", own.clone().into_bytes()),
                        (None, true) => ("image/png", picture(&path)),
                        (None, false) => ("text/html", page.into_bytes()),
                    };
                    let head = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(head.as_bytes()).await;
                    let _ = stream.write_all(&body).await;
                });
            }
        });
        old
    }

    fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// The WordPress export from the fixtures, as if this site had made it.
    fn export(&self) -> Vec<u8> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/import/wordpress.xml");
        let text = std::fs::read_to_string(path).unwrap();
        text.replace("https://www.harbour-oak.example", &self.url())
            .replace("https://harbour-oak.example", &self.url())
            .into_bytes()
    }
}

/// Another picture for each address.
fn picture(path: &str) -> Vec<u8> {
    let sum = path
        .bytes()
        .fold(7u32, |a, b| a.wrapping_mul(31) + u32::from(b));
    let [r, g, b, _] = sum.to_le_bytes();
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(24, 16, image::Rgb([r, g, b]))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    png.into_inner()
}

async fn app() -> App {
    App::with(|config| config.import_test_allow_loopback = true).await
}

async fn work(app: &App) {
    finish_all(&app.state).await;
}

/// Upload a file and wait until its plan can be looked at.
async fn upload(app: &App, person: &Person, name: &str, bytes: &[u8]) -> String {
    let sent = person.send_file("/sites/s/imports", name, bytes, &[]).await;
    let job = sent.expect(201).json();
    assert_eq!(job["state"], "reading");
    work(app).await;
    job["id"].as_str().unwrap().to_owned()
}

async fn show(person: &Person, id: &str) -> Value {
    person
        .get(&format!("/imports/{id}"))
        .await
        .expect(200)
        .json()
}

async fn go(app: &App, person: &Person, id: &str) -> Value {
    let started = person
        .post(&format!("/imports/{id}/run"), Value::Null)
        .await;
    assert_eq!(started.expect(200).json()["state"], "running");
    work(app).await;
    show(person, id).await
}

async fn choose(person: &Person, id: &str, change: impl FnOnce(&mut Value)) -> Value {
    let mut choices = plan_of(person, id).await["choices"].take();
    change(&mut choices);
    let sent = person.put(&format!("/imports/{id}/choices"), choices).await;
    sent.expect(200).json()
}

async fn plan_of(person: &Person, id: &str) -> Value {
    person
        .get(&format!("/imports/{id}/plan"))
        .await
        .expect(200)
        .json()
}

async fn count(app: &App, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(&app.pool).await.unwrap()
}

/// Everything the site has, to compare before and after.
async fn inventory(app: &App) -> Vec<(String, i64)> {
    let mut out = Vec::new();
    for (name, sql) in [
        ("collections", "SELECT count(*) FROM collections"),
        ("fields", "SELECT count(*) FROM fields"),
        ("items", "SELECT count(*) FROM items"),
        ("pages", "SELECT count(*) FROM pages"),
        ("redirects", "SELECT count(*) FROM redirects"),
        ("media", "SELECT count(*) FROM media"),
        (
            "live items",
            "SELECT count(*) FROM items WHERE published_at IS NOT NULL",
        ),
        (
            "live pages",
            "SELECT count(*) FROM pages WHERE published_at IS NOT NULL",
        ),
    ] {
        out.push((name.to_owned(), count(app, sql).await));
    }
    out
}

/// An export with this many public posts.
fn many(posts: usize) -> String {
    let posts: String = (0..posts)
        .map(|i| {
            format!(
                "<item><title>P{i}</title><content:encoded><![CDATA[<p>Text {i}</p>]]></content:encoded>\
                 <wp:post_id>{}</wp:post_id><wp:post_name>p{i}</wp:post_name>\
                 <wp:status>publish</wp:status><wp:post_type>post</wp:post_type></item>",
                i + 1
            )
        })
        .collect();
    format!(
        "<?xml version=\"1.0\"?><rss version=\"2.0\" \
         xmlns:content=\"http://purl.org/rss/1.0/modules/content/\" \
         xmlns:wp=\"http://wordpress.org/export/1.2/\"><channel><title>Old</title>\
         <wp:wxr_version>1.2</wp:wxr_version>{posts}</channel></rss>"
    )
}

fn progress(job: &Value, step: &str) -> Value {
    let all = job["progress"].as_array().unwrap();
    let own = all.iter().find(|p| p["step"] == step);
    own.cloned().unwrap_or(Value::Null)
}

/// The tree of the page of one item, as the publisher fills it.
async fn item_page(app: &App, collection: &str, slug: &str) -> String {
    use crate::render;
    use gesso_db::published;
    use gesso_render::{At, FileAsset, ImageAsset, Resolver};
    struct Named;
    impl render::MediaSource for Named {
        fn resolve(&self, src: &str) -> Option<ImageAsset> {
            Some(ImageAsset::new(src, ""))
        }
        fn file(&self, _: &str) -> Option<FileAsset> {
            None
        }
    }
    let shapes = published::site_schema(&app.pool, crate::testkit::SITE)
        .await
        .unwrap();
    let mut conn = app.pool.acquire().await.unwrap();
    let (mut collections, mut own, mut template) = (Vec::new(), None, None);
    for shape in &shapes {
        let of = &shape.collection;
        let items = published::all_items(&mut conn, &of.id).await.unwrap();
        if of.slug == collection {
            own = items.iter().find(|i| i.slug == slug).map(|i| i.id.clone());
            let id = of.template_page_id.as_deref().unwrap();
            template = published::page_in(&mut conn, id).await.unwrap();
        }
        collections.push(render::collection(shape, &items, &Named));
    }
    let resolver = Resolver::new(&collections, "en");
    let page = render::page(&template.unwrap(), &Named);
    let at = At {
        item: Some(resolver.item(&own.unwrap()).unwrap()),
        page: 1,
    };
    format!("{:?}", resolver.resolve(&page.tree, at).unwrap().tree)
}

/// A page of the published site.
fn served(app: &App, path: &str) -> String {
    let file = app.state.public_dir.join(path).join("index.html");
    std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()))
}

#[tokio::test]
async fn a_wordpress_site_moves_in() {
    let (app, old) = (app().await, Old::start().await);
    let owner = app.person("ada", "owner").await;
    let id = upload(&app, &owner, "oak.xml", &old.export()).await;

    let job = show(&owner, &id).await;
    assert_eq!(
        (&job["state"], &job["format"]),
        (&json!("review"), &json!("WordPress"))
    );
    assert_eq!(
        job["can"],
        json!({
            "run": true, "cancel": false, "resume": false, "skip_missing": false,
            "fetch_again": false, "publish": false, "undo": false, "delete": true,
        })
    );
    let plan = plan_of(&owner, &id).await;
    assert_eq!(plan["publish"], json!({ "allowed": true, "reason": null }));
    assert_eq!(plan["problems"], json!([]));
    let posts = &plan["collections"][0];
    assert_eq!(posts["target"], json!({ "new": "posts" }));
    let image = posts["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["source"] == "$image");
    assert!(image.is_none_or(|f| f["sample"] != ""), "{posts:#}");
    assert_eq!(plan["menus"][0]["items"][2]["label"], "Our workshop");
    assert_eq!(plan["menus"][0]["items"][2]["depth"], 1);
    // Looking changes nothing.
    assert_eq!(count(&app, "SELECT count(*) FROM items").await, 0);

    let job = go(&app, &owner, &id).await;
    assert_eq!(job["state"], "done", "{job:#}");
    let files = progress(&job, "file");
    assert_eq!(
        (&files["done"], &files["failed"]),
        (&json!(3), &json!(0)),
        "{files}"
    );
    assert_eq!(progress(&job, "item")["failed"], 0);
    assert_eq!(progress(&job, "page")["done"], 3);

    // Dates, writer, categories and picture of a post.
    let (data, created, creator, published): (String, i64, String, Option<i64>) = sqlx::query_as(
        "SELECT data_json, created_at, created_by, first_published_at FROM items
         WHERE slug = 'cutting-a-dovetail-joint'",
    )
    .fetch_one(&app.pool)
    .await
    .unwrap();
    let post: Value = serde_json::from_str(&data).unwrap();
    assert_eq!(creator, owner.id);
    assert_eq!(published, Some(1_709_371_800_000));
    assert!(created <= 1_709_371_800_000);
    let writer: String = sqlx::query_scalar("SELECT data_json FROM items WHERE id = ?")
        .bind(post["author"].as_str().unwrap())
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert!(writer.contains("Mara"), "{writer}");
    assert_eq!(post["categories"].as_array().unwrap().len(), 1);
    let body = post["body"].as_str().unwrap();
    assert!(
        !body.contains("127.0.0.1") && !body.contains("wp-content"),
        "{body}"
    );
    assert!(body.contains("<img src=\"/media/"), "{body}");
    assert!(
        body.contains("href=\"/posts/choosing-oak/#grain\""),
        "{body}"
    );
    let image = post["image"].as_str().unwrap();
    let alt: String = sqlx::query_scalar("SELECT alt FROM media WHERE id = ?")
        .bind(image)
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(alt, "A dovetail joint in oak");

    // What visitors get.
    let page = item_page(&app, "posts", "cutting-a-dovetail-joint").await;
    for part in [
        "sharp",
        image,
        "Mara",
        "/authors/mara/",
        "/categories/joinery/",
        "/tags/oak/",
    ] {
        assert!(page.contains(part), "{part}: {page}");
    }
    assert!(!page.contains("binding: Some"), "{page}");
    let page = item_page(&app, "categories", "joinery").await;
    assert!(page.contains("/posts/cutting-a-dovetail-joint/"), "{page}");
    assert!(!page.contains("/posts/choosing-oak/"), "{page}");
    let page = item_page(&app, "authors", "mara").await;
    assert!(page.contains("/posts/cutting-a-dovetail-joint/"), "{page}");
    let list = served(&app, "posts");
    assert!(list.contains("/posts/cutting-a-dovetail-joint/"), "{list}");
    assert!(!list.contains("Prices"), "{list}");
    assert!(served(&app, "about/workshop").contains("Our workshop"));
    let shown = served(&app, "posts/cutting-a-dovetail-joint");
    assert!(shown.contains("datetime=\"2024-03-02"), "{shown}");

    // Pages of the import are pages like others: their root is the page, and
    // no list of theirs ends in silence.
    let trees: Vec<(String, String)> =
        sqlx::query_as("SELECT id, tree_json FROM pages ORDER BY page_kind")
            .fetch_all(&app.pool)
            .await
            .unwrap();
    let mut paged = 0;
    for (id, tree) in &trees {
        let tree: Value = serde_json::from_str(tree).unwrap();
        // A page around one block is stored as that block.
        assert!(tree["kind"] != "page" || tree["id"] == json!(id), "{tree}");
        let text = tree.to_string();
        assert!(!text.contains("\"limit\":100"), "{text}");
        paged += usize::from(text.contains("\"per_page\":10"));
    }
    // The posts, and the ones of each category, tag and writer.
    assert!(paged >= 4, "{paged}");

    // Old addresses lead to the new ones.
    let to = |from: &'static str| {
        let pool = app.pool.clone();
        async move {
            sqlx::query_scalar::<_, String>("SELECT target_id FROM redirects WHERE source = ?")
                .bind(from)
                .fetch_optional(&pool)
                .await
                .unwrap()
        }
    };
    assert!(to("2024/03/dovetails").await.is_some());

    let report = owner
        .get(&format!("/imports/{id}/report"))
        .await
        .expect(200)
        .json();
    assert_eq!(report["comments"]["total"], 2);
    assert_eq!(report["unused_files"], 1);
    let notes = report["notes"].as_array().unwrap();
    let linked = notes.iter().flat_map(|n| n["items"].as_array().unwrap());
    assert!(
        linked
            .clone()
            .any(|i| i["kind"] == "item" && i["id"].is_string()),
        "{notes:#?}"
    );
    let found = owner
        .get(&format!("/imports/{id}/entries?step=item"))
        .await
        .expect(200)
        .json();
    assert!(found["entries"][0]["collection_id"].is_string());

    let names = app.events("import.%").await;
    assert_eq!(names, ["import.start", "import.finish"]);
    assert!(!folder(&app.state, &id).exists());
}

#[tokio::test]
async fn an_import_is_taken_back_as_a_whole() {
    let (app, old) = (app().await, Old::start().await);
    let owner = app.person("ada", "owner").await;
    // The site has something already, a file the import brings too among it.
    app.page("contact").await;
    let known = picture("/wp-content/uploads/2024/03/workshop.jpg");
    owner
        .send_file("/media", "own.png", &known, &[])
        .await
        .expect(201);
    let before = inventory(&app).await;
    let id = upload(&app, &owner, "oak.xml", &old.export()).await;
    let job = go(&app, &owner, &id).await;
    assert_eq!(progress(&job, "file")["reused"], 1);
    assert_ne!(inventory(&app).await, before);
    assert!(app.state.public_dir.join("posts/index.html").exists());
    app.same_as_a_full_build().await;

    owner
        .post(&format!("/imports/{id}/undo"), Value::Null)
        .await
        .expect(200);
    work(&app).await;
    let job = show(&owner, &id).await;
    assert_eq!(job["state"], "undone");
    assert_eq!(job["can"]["undo"], false);
    assert_eq!(inventory(&app).await, before);
    assert!(!app.state.public_dir.join("posts/index.html").exists());
    app.same_as_a_full_build().await;
    for step in ["item", "page", "collection", "redirect"] {
        assert_eq!(progress(&job, step)["done"], 0, "{step}");
    }
    assert_eq!(app.events("import.undo").await.len(), 1);
}

#[tokio::test]
async fn work_that_people_did_is_not_taken_back() {
    let (app, old) = (app().await, Old::start().await);
    let owner = app.person("ada", "owner").await;
    let id = upload(&app, &owner, "oak.xml", &old.export()).await;
    go(&app, &owner, &id).await;
    let undo = format!("/imports/{id}/undo");

    let of = |slug: &'static str| {
        let pool = app.pool.clone();
        async move {
            sqlx::query_as::<_, (String, String)>(
                "SELECT id, collection_id FROM items WHERE slug = ?",
            )
            .bind(slug)
            .fetch_one(&pool)
            .await
            .unwrap()
        }
    };
    let (post, posts) = of("choosing-oak").await;
    sqlx::query("UPDATE items SET data_json = json_set(data_json, '$.title', 'Mine') WHERE id = ?")
        .bind(&post)
        .execute(&app.pool)
        .await
        .unwrap();
    let mut conn = app.pool.acquire().await.unwrap();
    let new = gesso_core::content::Item {
        id: gesso_core::content::new_id(),
        collection_id: posts,
        slug: "my-own".into(),
        data: json!({ "title": "My own" }).as_object().unwrap().clone(),
        ..Default::default()
    };
    gesso_db::items::create_in(&mut conn, new).await.unwrap();
    drop(conn);

    let refused = owner.post(&undo, Value::Null).await.expect(409).json();
    assert_eq!(
        (&refused["error"], &refused["total"]),
        (&json!("undo_blocked"), &json!(2))
    );
    let found: Vec<(&str, &str)> = refused["blockers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| (b["reason"].as_str().unwrap(), b["title"].as_str().unwrap()))
        .collect();
    assert_eq!(found, [("edited", "Mine"), ("added", "My own")]);
    assert_eq!(show(&owner, &id).await["state"], "done");

    // What is in the trash does not count.
    sqlx::query("UPDATE items SET deleted_at = 1 WHERE slug = 'choosing-oak'")
        .execute(&app.pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM items WHERE slug = 'my-own'")
        .execute(&app.pool)
        .await
        .unwrap();
    owner.post(&undo, Value::Null).await.expect(200);
    work(&app).await;
    // Somebody wrote in it, so it is theirs to delete for good.
    let left: Vec<String> = sqlx::query_scalar("SELECT id FROM items")
        .fetch_all(&app.pool)
        .await
        .unwrap();
    assert_eq!(left, [post]);
}

#[tokio::test]
async fn an_import_that_is_cut_off_goes_on_where_it_was() {
    let whole = {
        let (app, old) = (app().await, Old::start().await);
        let owner = app.person("ada", "owner").await;
        let id = upload(&app, &owner, "oak.xml", &old.export()).await;
        go(&app, &owner, &id).await;
        inventory(&app).await
    };
    let (app, old) = (app().await, Old::start().await);
    let owner = app.person("ada", "owner").await;
    let id = upload(&app, &owner, "oak.xml", &old.export()).await;
    owner
        .post(&format!("/imports/{id}/run"), Value::Null)
        .await
        .expect(200);
    // Each round is stopped a little later, as a crash would do it, and the
    // next one starts with nothing but the database and the files.
    let mut rounds = 0;
    for wait in (0..400).map(|n| Duration::from_millis(3 * n)) {
        let state = app.restart();
        let job = imports::get(&app.pool, &id).await.unwrap().unwrap();
        if job.state != State::Running {
            break;
        }
        rounds += 1;
        if let Ok(result) = tokio::time::timeout(wait, run::run(&state, job)).await {
            result.unwrap();
        }
    }
    assert!(rounds > 3, "{rounds}");
    let job = show(&owner, &id).await;
    assert_eq!(job["state"], "done", "{job:#}");
    for step in Step::ALL {
        assert!([json!(0), Value::Null].contains(&progress(&job, step.as_str())["pending"]));
    }
    assert_eq!(inventory(&app).await, whole);
    assert_eq!(app.events("import.finish").await.len(), 1);
}

#[tokio::test]
async fn a_cancelled_import_can_go_on_or_be_taken_back() {
    let (app, old) = (app().await, Old::start().await);
    let owner = app.person("ada", "owner").await;
    let id = upload(&app, &owner, "oak.xml", &old.export()).await;
    owner
        .post(&format!("/imports/{id}/run"), Value::Null)
        .await
        .expect(200);
    let state = app.state.clone();
    let job = imports::get(&app.pool, &id).await.unwrap().unwrap();
    let work_on = tokio::spawn(async move { run::run(&state, job).await });
    let since = std::time::Instant::now();
    while count(&app, "SELECT count(*) FROM items").await == 0 {
        assert!(
            !work_on.is_finished() && since.elapsed() < Duration::from_secs(60),
            "no item came: {:#}",
            show(&owner, &id).await
        );
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    let job = owner
        .post(&format!("/imports/{id}/cancel"), Value::Null)
        .await;
    assert_eq!(job.expect(200).json()["state"], "cancelled");
    assert!(matches!(work_on.await.unwrap(), Err(Stop::Cancelled)));
    let job = show(&owner, &id).await;
    assert!(
        job["can"]["resume"] == true && job["can"]["undo"] == true,
        "{job:#}"
    );
    let items = count(&app, "SELECT count(*) FROM items").await;
    assert!(items > 0);

    owner
        .post(&format!("/imports/{id}/resume"), json!({}))
        .await
        .expect(200);
    work(&app).await;
    assert_eq!(show(&owner, &id).await["state"], "done");
    assert!(count(&app, "SELECT count(*) FROM items").await >= items);
    assert_eq!(
        app.events("import.%").await,
        [
            "import.start",
            "import.cancel",
            "import.resume",
            "import.finish"
        ]
    );
    owner
        .post(&format!("/imports/{id}/cancel"), Value::Null)
        .await
        .expect(409);
}

/// The request that added the job can be cut off before it tells anybody.
#[tokio::test]
async fn a_job_is_worked_on_as_soon_as_it_is_stored() {
    let app = app().await;
    let owner = app.person("ada", "owner").await;
    let workers = tokio::spawn(super::run(app.state.clone()));
    // They have looked and found nothing.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let id = gesso_core::content::new_id();
    let job = imports::NewJob {
        id: &id,
        site_id: crate::testkit::SITE,
        user_id: &owner.id,
        source: "gone.xml",
        is_feed: false,
        site_url: None,
    };
    let mut tx = gesso_db::begin_immediate(&app.pool).await.unwrap();
    imports::create_in(&mut tx, &job).await.unwrap();
    tx.commit().await.unwrap();
    let read = async {
        while imports::get(&app.pool, &id).await.unwrap().unwrap().state == State::Reading {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    let read = tokio::time::timeout(Duration::from_secs(20), read).await;
    workers.abort();
    assert!(read.is_ok(), "nobody read it");
}

#[tokio::test]
async fn an_old_site_that_is_down_is_a_question_and_not_a_loss() {
    let (app, old) = (app().await, Old::start().await);
    let owner = app.person("ada", "owner").await;
    let id = upload(&app, &owner, "oak.xml", &old.export()).await;
    old.is_down.store(true, Ordering::SeqCst);
    let job = go(&app, &owner, &id).await;
    assert_eq!(job["state"], "failed");
    let problem = job["problem"].as_str().unwrap();
    assert!(problem.contains("127.0.0.1 does not answer"), "{problem}");
    assert!(job["can"]["resume"] == true && job["can"]["skip_missing"] == true);
    assert_eq!(progress(&job, "file")["failed"], 0);
    assert_eq!(count(&app, "SELECT count(*) FROM items").await, 0);

    // Whoever goes on without the files does not wait for them once more.
    let asked = old.asked.load(Ordering::SeqCst);
    let on = json!({ "skip_missing": true });
    owner
        .post(&format!("/imports/{id}/resume"), on)
        .await
        .expect(200);
    work(&app).await;
    assert_eq!(old.asked.load(Ordering::SeqCst), asked);
    let job = show(&owner, &id).await;
    assert_eq!(job["state"], "done", "{job:#}");
    assert_eq!(progress(&job, "file")["failed"], 3);
    let path = format!("/imports/{id}/entries?step=item&detail=1");
    let with_detail = owner.get(&path).await.expect(200).json();
    let details = with_detail["entries"].as_array().unwrap().iter();
    let details: Vec<&str> = details.map(|e| e["detail"].as_str().unwrap()).collect();
    assert!(
        details.iter().any(|d| d.contains("Files missing here: ")),
        "{details:?}"
    );
    let left = "SELECT count(*) FROM items WHERE data_json LIKE '%wp-content%'";
    assert_eq!(count(&app, left).await, 0);
}

#[tokio::test]
async fn the_same_export_twice_does_not_mix_things_up() {
    let (app, old) = (app().await, Old::start().await);
    let owner = app.person("ada", "owner").await;
    let first = upload(&app, &owner, "oak.xml", &old.export()).await;
    go(&app, &owner, &first).await;
    let once = inventory(&app).await;
    let terms = "SELECT count(*) FROM items i JOIN collections c ON c.id = i.collection_id
                 WHERE c.slug IN ('categories', 'tags', 'authors')";
    let had = count(&app, terms).await;

    let second = upload(&app, &owner, "oak.xml", &old.export()).await;
    let plan = plan_of(&owner, &second).await;
    assert_eq!(
        plan["collections"][0]["target"],
        json!({ "existing": "posts" })
    );
    // What came in before is known, also under another address by now.
    assert_eq!(plan["conflicts"]["total"], 0);
    let known = plan["known"]["entries"].as_u64().unwrap();
    let items = plan["collections"].as_array().unwrap().iter();
    let items = items.filter(|c| !["terms", "authors"].contains(&c["kind"].as_str().unwrap()));
    let items: u64 = items.map(|c| c["counts"]["known"].as_u64().unwrap()).sum();
    let pages = plan["pages"]["counts"]["known"].as_u64().unwrap();
    assert_eq!(items + pages, known);
    assert_eq!(plan["files"]["total"], 0);
    let problem = plan["problems"][0].as_str().unwrap();
    assert!(problem.contains("on the site already, since"), "{problem}");
    owner
        .post(&format!("/imports/{second}/run"), Value::Null)
        .await
        .expect(422);
    assert_eq!(inventory(&app).await, once);

    let plan = choose(&owner, &second, |c| c["known"] = json!("copy")).await;
    assert!(plan["conflicts"]["total"].as_u64().unwrap() > 0);
    assert_eq!(plan["known"]["entries"], known);
    let job = go(&app, &owner, &second).await;
    assert_eq!(job["state"], "done", "{job:#}");
    assert_eq!(progress(&job, "collection")["done"], 0);
    assert_eq!(progress(&job, "file")["done"], 0);
    assert_eq!(count(&app, terms).await, had);
    assert_eq!(
        count(
            &app,
            "SELECT count(*) FROM items WHERE slug LIKE 'choosing-oak%'"
        )
        .await,
        2
    );
    // The first cannot go while the second one stands on it.
    let refused = owner
        .post(&format!("/imports/{first}/undo"), Value::Null)
        .await;
    assert_eq!(refused.expect(409).json()["blockers"][0]["reason"], "added");
    owner
        .post(&format!("/imports/{second}/undo"), Value::Null)
        .await
        .expect(200);
    work(&app).await;
    assert_eq!(inventory(&app).await, once);

    // Skipping instead leaves the posts of the site alone.
    let third = upload(&app, &owner, "oak.xml", &old.export()).await;
    let plan = choose(&owner, &third, |c| {
        c["on_conflict"] = json!("skip");
        c["known"] = json!("copy");
    })
    .await;
    let posts = &plan["collections"][0]["counts"];
    assert_eq!(posts["skipped"], posts["total"], "{posts}");
}

/// An import as the first thing on a site makes a whole site: the menu, a
/// header, a footer and colours. Taking it back leaves the site as it was.
#[tokio::test]
async fn a_new_site_gets_the_menu_of_the_old_one() {
    let (app, old) = (app().await, Old::start().await);
    let owner = app.person("ada", "owner").await;
    let look = || async {
        let look = owner.get("/sites/s/appearance").await.expect(200).json();
        let mut look = look.as_object().unwrap().clone();
        look.remove("revision");
        Value::Object(look)
    };
    // As a new site begins: one page with its name.
    let blank = crate::templates::instantiate("blank", crate::testkit::SITE, "Test", None).unwrap();
    let blank = blank.pages.into_iter().next().unwrap();
    let blank = gesso_db::pages::create(&app.pool, blank).await.unwrap().id;
    sqlx::query("UPDATE sites SET name = 'Test'")
        .execute(&app.pool)
        .await
        .unwrap();
    let before = (inventory(&app).await, look().await);

    let id = upload(&app, &owner, "oak.xml", &old.export()).await;
    let plan = plan_of(&owner, &id).await;
    assert_eq!(plan["choices"]["menu"], true);
    let menu = &plan["menu"];
    assert_eq!(
        (&menu["can"], &menu["is_first"], &menu["name"]),
        (&json!(true), &json!(true), &json!("Main"))
    );
    let job = go(&app, &owner, &id).await;
    assert_eq!(progress(&job, "look")["done"], 1, "{job:#}");
    let now = look().await;
    assert_eq!(now["links"], menu["links"]);
    assert_eq!(now["header"]["show"], true);
    assert_eq!(now["footer"]["menu"], true);
    assert_eq!(now["theme"]["accent"], "#7a2e5d");
    // The empty page the site began with is out of the way.
    let trashed = "SELECT count(*) FROM pages WHERE deleted_at IS NOT NULL AND slug <> ''";
    assert_eq!(count(&app, trashed).await, 1);

    // Every link of the menu opens a page, and is on every page.
    let links = now["links"].as_array().unwrap();
    assert!(links.len() >= 4, "{links:?}");
    let home = served(&app, "");
    assert!(
        home.contains("<header") && home.contains("<footer"),
        "{home}"
    );
    for link in links {
        let href = link["href"].as_str().unwrap();
        let written = format!("href=\"{}\"", href.replace('&', "&amp;"));
        assert!(home.contains(&written), "{href}: {home}");
        if href.starts_with('/') {
            served(&app, href.trim_matches('/'));
        }
    }
    let report = owner.get(&format!("/imports/{id}/report")).await;
    let report = report.expect(200).json();
    assert_eq!(report["menu"]["name"], "Main");
    assert_eq!(report["menus"], json!([]));

    let undo = format!("/imports/{id}/undo");
    owner.post(&undo, Value::Null).await.expect(200);
    work(&app).await;
    assert_eq!(show(&owner, &id).await["state"], "undone");
    assert_eq!((inventory(&app).await, look().await), before);
    let front: (String, Option<i64>) =
        sqlx::query_as("SELECT slug, deleted_at FROM pages WHERE id = ?")
            .bind(&blank)
            .fetch_one(&app.pool)
            .await
            .unwrap();
    assert_eq!(front, (String::new(), None));

    // A menu that somebody changed since stays, without what is gone.
    let id = upload(&app, &owner, "oak.xml", &old.export()).await;
    go(&app, &owner, &id).await;
    let mut doc = owner.get("/sites/s/appearance").await.expect(200).json();
    let own = json!({ "label": "Mine", "href": "https://mine.example/" });
    doc["links"].as_array_mut().unwrap().insert(0, own);
    owner.put("/sites/s/appearance", doc).await.expect(200);
    let undo = format!("/imports/{id}/undo");
    owner.post(&undo, Value::Null).await.expect(200);
    work(&app).await;
    let left = look().await["links"].take();
    let left: Vec<&str> = left
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["href"].as_str().unwrap())
        .filter(|href| href.starts_with('/') && *href != "/")
        .collect();
    assert_eq!(left, [""; 0]);
}

/// The menu is on the pages that are live already, also when everything else
/// comes in as drafts.
#[tokio::test]
async fn a_menu_that_comes_with_drafts_is_published() {
    let (app, old) = (app().await, Old::start().await);
    let owner = app.person("ada", "owner").await;
    let page = app.page("hello").await;
    let publish = format!("/pages/{page}/publish");
    owner.post(&publish, Value::Null).await.expect(200);
    let id = upload(&app, &owner, "oak.xml", &old.export()).await;
    choose(&owner, &id, |c| {
        c["publish"] = json!("drafts");
        c["menu"] = json!(true);
    })
    .await;
    go(&app, &owner, &id).await;
    assert!(served(&app, "hello").contains("<header"));
    app.same_as_a_full_build().await;

    // Also when nothing else that a second upload brings can be seen.
    let mut doc = owner.get("/sites/s/appearance").await.expect(200).json();
    doc["links"] = json!([]);
    owner.put("/sites/s/appearance", doc).await.expect(200);
    let id = upload(&app, &owner, "oak.xml", &old.export()).await;
    choose(&owner, &id, |c| {
        c["publish"] = json!("drafts");
        c["menu"] = json!(true);
        c["known"] = json!("copy");
    })
    .await;
    let job = go(&app, &owner, &id).await;
    assert_eq!(progress(&job, "look")["done"], 1, "{job:#}");
    app.same_as_a_full_build().await;
}

/// Somebody who has set up a menu keeps it.
#[tokio::test]
async fn a_site_with_a_menu_keeps_it() {
    let (app, old) = (app().await, Old::start().await);
    let owner = app.person("ada", "owner").await;
    let mut doc = owner.get("/sites/s/appearance").await.expect(200).json();
    doc["links"] = json!([{ "label": "Shop", "href": "https://shop.example/" }]);
    owner.put("/sites/s/appearance", doc).await.expect(200);
    let id = upload(&app, &owner, "oak.xml", &old.export()).await;
    let plan = plan_of(&owner, &id).await;
    assert_eq!(
        (&plan["choices"]["menu"], &plan["menu"]["is_first"]),
        (&json!(false), &json!(false))
    );
    go(&app, &owner, &id).await;
    let doc = owner.get("/sites/s/appearance").await.expect(200).json();
    assert_eq!(doc["links"][0]["label"], "Shop");
    let report = owner.get(&format!("/imports/{id}/report")).await;
    let report = report.expect(200).json();
    assert_eq!(report["menu"], Value::Null);
    assert_eq!(report["menus"][0]["name"], "Main");
}

/// What people know at the old site keeps its address here, and a draft nobody
/// has seen moves.
#[tokio::test]
async fn drafts_make_room_for_what_was_public() {
    let (app, old) = (app().await, Old::start().await);
    let owner = app.person("ada", "owner").await;
    let draft = app.page("about").await;
    let binned = app.page("about/workshop").await;
    owner.delete(&format!("/pages/{binned}")).await.expect(204);
    let slug = |id: String| {
        let pool = app.pool.clone();
        async move {
            sqlx::query_scalar::<_, String>("SELECT slug FROM pages WHERE id = ?")
                .bind(id)
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };
    let id = upload(&app, &owner, "oak.xml", &old.export()).await;
    let plan = plan_of(&owner, &id).await;
    assert_eq!(plan["aside"]["list"], json!(["about", "about/workshop"]));
    assert_eq!(plan["conflicts"]["total"], 0);
    let job = go(&app, &owner, &id).await;
    assert_eq!(progress(&job, "aside")["done"], 2, "{job:#}");
    assert_eq!(slug(draft.clone()).await, "about-2");
    assert_eq!(slug(binned.clone()).await, "about/workshop-2");
    assert!(served(&app, "about").contains("About us"));

    let undo = format!("/imports/{id}/undo");
    owner.post(&undo, Value::Null).await.expect(200);
    work(&app).await;
    assert_eq!(slug(draft.clone()).await, "about");
    assert_eq!(slug(binned).await, "about/workshop");

    // Once it is online it stays, and the plan says what that means.
    owner
        .post(&format!("/pages/{draft}/publish"), json!({}))
        .await
        .expect(200);
    let id = upload(&app, &owner, "oak.xml", &old.export()).await;
    let plan = plan_of(&owner, &id).await;
    assert_eq!(plan["aside"]["list"], json!(["about/workshop"]));
    assert_eq!(plan["conflicts"]["list"][0]["wanted"], "/about/");
    assert_eq!(plan["conflicts"]["list"][0]["taken_by"], "page");
    let lost = plan["lost"]["list"].as_array().unwrap();
    let about = |l: &&Value| l["reason"] == "in_use" && l["to"] == "/about-2/";
    assert!(lost.iter().any(|l| about(&l)), "{lost:?}");
}

/// Whoever may not delete asks for it, and it is taken back once somebody
/// approves.
#[tokio::test]
async fn taking_an_import_back_waits_for_an_approval() {
    let (app, old) = (app().await, Old::start().await);
    let owner = app.person("ada", "owner").await;
    let editor = app.person("eddie", "editor").await;
    let id = upload(&app, &editor, "oak.xml", &old.export()).await;
    go(&app, &editor, &id).await;
    let on = json!({ "requireApproval": true });
    owner.put("/sites/s/policy", on).await.expect(200);
    let undo = format!("/imports/{id}/undo");
    let direct = editor.post(&undo, Value::Null).await.expect(409).json();
    assert_eq!(direct["error"], "approval_required");
    let ask = json!({ "kind": "import.undo", "targetId": id, "change": {} });
    let request = editor.post("/sites/s/reviews", ask).await;
    let request = request.expect(201).json();
    assert!(request["changes"][0]["before"].is_number(), "{request:#}");
    work(&app).await;
    assert_eq!(show(&owner, &id).await["state"], "done");
    let path = format!("/reviews/{}", request["id"].as_str().unwrap());
    let yes = json!({ "action": "approve", "digest": request["digest"] });
    editor.post(&path, yes.clone()).await.expect(403);
    owner.post(&path, yes).await.expect(200);
    work(&app).await;
    assert_eq!(show(&owner, &id).await["state"], "undone");
}

/// What the old site was going to publish later goes online that day here.
#[tokio::test]
async fn what_was_scheduled_keeps_its_day() {
    let (app, old) = (app().await, Old::start().await);
    let owner = app.person("ada", "owner").await;
    let id = upload(&app, &owner, "oak.xml", &old.export()).await;
    let plan = plan_of(&owner, &id).await;
    assert_eq!(plan["scheduled"], 1);
    let detail = |id: String| {
        let owner = &owner;
        async move {
            let path = format!("/imports/{id}/entries?step=item&detail=1");
            let found = owner.get(&path).await.expect(200).json();
            let found = found["entries"].as_array().unwrap().iter();
            let mut own = found.filter(|e| e["source"] == "summer-hours");
            own.next().map(|e| e["detail"].as_str().unwrap().to_owned())
        }
    };
    go(&app, &owner, &id).await;
    let (at, due, created): (String, i64, i64) = sqlx::query_as(
        "SELECT s.publish_at, s.due_at, i.created_at FROM schedules s
         JOIN items i ON i.id = s.target_id WHERE i.slug = 'summer-hours' AND s.status = 'pending'",
    )
    .fetch_one(&app.pool)
    .await
    .unwrap();
    assert_eq!(
        (at.as_str(), due),
        ("2030-06-01T08:00:00.000Z", 1_906_531_200_000)
    );
    // It is not from the future before that.
    assert!(created <= gesso_db::now_ms());
    let said = detail(id.clone()).await.unwrap();
    assert!(
        said.contains("goes online on 1 June 2030, 08:00 UTC"),
        "{said}"
    );
    gesso_db::schedules::run_due(&app.pool, due, || ())
        .await
        .unwrap();
    let live = "SELECT count(*) FROM items WHERE slug = 'summer-hours' AND published_at > 0";
    assert_eq!(count(&app, live).await, 1);

    // Unless somebody wants to do that by hand.
    let undo = format!("/imports/{id}/undo");
    owner.post(&undo, Value::Null).await.expect(200);
    work(&app).await;
    assert_eq!(count(&app, "SELECT count(*) FROM schedules").await, 0);
    assert_eq!(count(&app, live).await, 0);
    app.same_as_a_full_build().await;
    let id = upload(&app, &owner, "oak.xml", &old.export()).await;
    choose(&owner, &id, |c| c["schedule"] = json!(false)).await;
    go(&app, &owner, &id).await;
    assert_eq!(count(&app, "SELECT count(*) FROM schedules").await, 0);
    let said = detail(id).await.unwrap();
    assert!(said.contains("was to go online on 1 June 2030"), "{said}");
}

/// Pictures that did not come at first are put in later, and what somebody has
/// changed since stays.
/// One post that waits for its day is no reason to take the days of all others
/// for those of events.
#[tokio::test]
async fn a_blog_with_a_post_for_later_keeps_the_days_of_all() {
    use std::io::Write;
    let app = app().await;
    let owner = app.person("ada", "owner").await;
    let mut zip = ::zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, text) in [
        ("hugo.toml", "title = \"Oak\"\n"),
        (
            "content/posts/first.md",
            "---\ntitle: First\ndate: 2020-02-03\n---\nOne.\n",
        ),
        (
            "content/posts/second.md",
            "---\ntitle: Second\ndate: 2021-02-03\n---\nTwo.\n",
        ),
        (
            "content/posts/later.md",
            "---\ntitle: Later\ndate: 2090-02-03\n---\nThree.\n",
        ),
    ] {
        let how = ::zip::write::SimpleFileOptions::default();
        zip.start_file(name, how).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    let id = upload(&app, &owner, "oak.zip", &zip.finish().unwrap().into_inner()).await;
    assert_eq!(plan_of(&owner, &id).await["scheduled"], 1);
    go(&app, &owner, &id).await;
    let days: Vec<(String, Option<String>)> = sqlx::query_as(
        "SELECT slug, date(first_published_at / 1000, 'unixepoch') FROM items
         WHERE published_at IS NOT NULL ORDER BY slug",
    )
    .fetch_all(&app.pool)
    .await
    .unwrap();
    let day = |slug: &str, day: &str| (slug.to_owned(), Some(day.to_owned()));
    assert_eq!(
        days,
        [day("first", "2020-02-03"), day("second", "2021-02-03")]
    );
    let waits = "SELECT count(*) FROM schedules s JOIN items i ON i.id = s.target_id
         WHERE i.slug = 'later' AND s.status = 'pending' AND s.publish_at LIKE '2090-02-03%'";
    assert_eq!(count(&app, waits).await, 1);
}

#[tokio::test]
async fn files_that_failed_can_be_fetched_again() {
    let (app, old) = (app().await, Old::start().await);
    let owner = app.person("ada", "owner").await;
    let whole = {
        let id = upload(&app, &owner, "oak.xml", &old.export()).await;
        go(&app, &owner, &id).await;
        let whole = contents(&app).await;
        let undo = format!("/imports/{id}/undo");
        owner.post(&undo, Value::Null).await.expect(200);
        work(&app).await;
        whole
    };
    let empty = inventory(&app).await;
    let id = upload(&app, &owner, "oak.xml", &old.export()).await;
    old.is_down.store(true, Ordering::SeqCst);
    go(&app, &owner, &id).await;
    let on = json!({ "skip_missing": true });
    let resume = format!("/imports/{id}/resume");
    owner.post(&resume, on).await.expect(200);
    work(&app).await;
    let job = show(&owner, &id).await;
    assert_eq!(job["can"]["fetch_again"], true, "{job:#}");
    assert_eq!(progress(&job, "file")["away"], 3);
    assert!(folder(&app.state, &id).join(SOURCE).exists());
    assert_ne!(contents(&app).await, whole);

    // It is still down: nothing is lost, and nothing is asked.
    let again = format!("/imports/{id}/files");
    let running = owner.post(&again, Value::Null).await.expect(200).json();
    assert_eq!(running["state"], "running");
    owner.post(&again, Value::Null).await.expect(409);
    work(&app).await;
    let job = show(&owner, &id).await;
    assert_eq!(
        (&job["state"], progress(&job, "file")["failed"].as_i64()),
        (&json!("done"), Some(3))
    );

    old.is_down.store(false, Ordering::SeqCst);
    owner.post(&again, Value::Null).await.expect(200);
    work(&app).await;
    let job = show(&owner, &id).await;
    assert_eq!(progress(&job, "file")["failed"], 0, "{job:#}");
    assert_eq!(job["can"]["fetch_again"], false);
    assert!(!folder(&app.state, &id).exists());
    assert_eq!(contents(&app).await, whole);
    let missing = "SELECT count(*) FROM import_entries WHERE detail LIKE '%missing%'";
    assert_eq!(count(&app, missing).await, 0);
    app.same_as_a_full_build().await;
    owner.post(&again, Value::Null).await.expect(409);
    let undo = format!("/imports/{id}/undo");
    owner.post(&undo, Value::Null).await.expect(200);
    work(&app).await;
    assert_eq!(inventory(&app).await, empty);
}

#[tokio::test]
async fn files_that_come_later_leave_the_work_of_people_alone() {
    let (app, old) = (app().await, Old::start().await);
    let owner = app.person("ada", "owner").await;
    let rita = app.person("rita", "reviewer").await;
    let id = upload(&app, &owner, "oak.xml", &old.export()).await;
    old.is_down.store(true, Ordering::SeqCst);
    go(&app, &owner, &id).await;
    let on = json!({ "skip_missing": true });
    let resume = format!("/imports/{id}/resume");
    owner.post(&resume, on).await.expect(200);
    work(&app).await;
    sqlx::query(
        "UPDATE items SET data_json = json_set(data_json, '$.body', '<p>Mine</p>')
         WHERE slug = 'cutting-a-dovetail-joint'",
    )
    .execute(&app.pool)
    .await
    .unwrap();
    // Another one is approved, and its picture would be a change after that.
    let oak: String = sqlx::query_scalar("SELECT id FROM items WHERE slug = 'choosing-oak'")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    let more = json!({ "set": { "body": "<p>Short</p>" } });
    owner
        .patch(&format!("/items/{oak}"), more)
        .await
        .expect(200);
    let approval = format!("/items/{oak}/approval");
    let seen = owner.get(&approval).await.expect(200).json()["revision"].clone();
    for (who, action) in [(&owner, "submit"), (&rita, "approve")] {
        let act = json!({ "action": action, "revision": seen });
        who.post(&approval, act).await.expect(200);
    }
    old.is_down.store(false, Ordering::SeqCst);
    let again = format!("/imports/{id}/files");
    owner.post(&again, Value::Null).await.expect(200);
    work(&app).await;
    let (data, live): (String, String) = sqlx::query_as(
        "SELECT data_json, published_data_json FROM items WHERE slug = 'cutting-a-dovetail-joint'",
    )
    .fetch_one(&app.pool)
    .await
    .unwrap();
    let data: Value = serde_json::from_str(&data).unwrap();
    // The picture of the article is put where nothing was, the text stays.
    assert_eq!(data["body"], "<p>Mine</p>");
    assert!(data["image"].is_string(), "{data}");
    // Their change is not published by the way.
    assert!(!live.contains("Mine"));
    let found = owner
        .get(&format!("/imports/{id}/entries?step=item&detail=1"))
        .await
        .expect(200)
        .json();
    let told = found["entries"].to_string();
    assert!(told.contains("somebody has changed this since"), "{told}");
    assert!(told.contains("with somebody for review"), "{told}");
    let now = owner.get(&approval).await.expect(200).json();
    assert_eq!(now["status"], "approved");
}

/// Texts and pictures of everything there is, without ids.
async fn contents(app: &App) -> Vec<String> {
    let mut out: Vec<String> = sqlx::query_scalar(
        "SELECT slug || json_remove(data_json, '$.author', '$.categories', '$.tags',
                                    '$.event_types', '$.parent', '$.host')
                || ' ' || CASE WHEN published_at < 1750000000000 THEN published_at
                                ELSE published_at IS NOT NULL END FROM items",
    )
    .fetch_all(&app.pool)
    .await
    .unwrap();
    let pages: Vec<(String, String, bool)> = sqlx::query_as(
        "SELECT slug, tree_json, published_tree_json IS tree_json FROM pages
         WHERE page_kind = 'page'",
    )
    .fetch_all(&app.pool)
    .await
    .unwrap();
    for (slug, tree, is_live) in pages {
        let mut texts = Vec::new();
        let mut waiting = vec![serde_json::from_str::<Value>(&tree).unwrap()];
        while let Some(mut node) = waiting.pop() {
            texts.extend(node["text"].as_str().map(str::to_owned));
            if let Value::Array(children) = node["children"].take() {
                waiting.extend(children);
            }
        }
        out.push(format!("{slug} {is_live} {texts:?}"));
    }
    out.sort();
    out
}

/// Somebody who looked at the drafts first puts them online in one step.
#[tokio::test]
async fn drafts_go_online_later_with_their_dates() {
    let (app, old) = (app().await, Old::start().await);
    let owner = app.person("ada", "owner").await;
    let live = async || {
        // Topics have no date at the old site, and layouts no address.
        let sql = "SELECT slug || CASE WHEN published_at < 1750000000000
                                      THEN ' ' || published_at || ' ' || first_published_at
                                      ELSE '' END FROM items
                   WHERE published_at IS NOT NULL
                   UNION ALL SELECT iif(page_kind = 'page', slug, '') || ' ' || page_kind
                   FROM pages WHERE published_at IS NOT NULL ORDER BY 1";
        let all: Vec<String> = sqlx::query_scalar(sql).fetch_all(&app.pool).await.unwrap();
        all
    };
    let first = app.page("").await;
    let id = upload(&app, &owner, "oak.xml", &old.export()).await;
    go(&app, &owner, &id).await;
    let whole = live().await;
    let undo = format!("/imports/{id}/undo");
    owner.post(&undo, Value::Null).await.expect(200);
    work(&app).await;

    let id = upload(&app, &owner, "oak.xml", &old.export()).await;
    choose(&owner, &id, |c| c["publish"] = json!("drafts")).await;
    let job = go(&app, &owner, &id).await;
    assert_eq!(live().await, [""; 0]);
    let planned = "SELECT count(*) FROM schedules s JOIN items i ON i.id = s.target_id
                   WHERE i.slug = 'summer-hours' AND s.status = 'pending' AND s.due_at = 1906531200000";
    assert_eq!(count(&app, planned).await, 0);
    let drafts = job["next"]["drafts"].as_i64().unwrap();
    assert!(drafts > 5 && job["can"]["publish"] == true, "{job:#}");
    // One that somebody threw away in the meantime is not among them.
    owner
        .put("/sites/s/policy", json!({ "requireApproval": true }))
        .await
        .expect(200);
    let put_online = format!("/imports/{id}/publish");
    owner.post(&put_online, Value::Null).await.expect(409);
    assert_eq!(show(&owner, &id).await["can"]["publish"], false);
    owner
        .put("/sites/s/policy", json!({ "requireApproval": false }))
        .await
        .expect(200);
    owner.post(&put_online, Value::Null).await.expect(200);
    work(&app).await;
    let job = show(&owner, &id).await;
    assert_eq!(job["state"], "done");
    assert_eq!(live().await, whole);
    assert_eq!(count(&app, planned).await, 1);
    assert_eq!(job["next"]["planned"], 1);
    assert_eq!(
        (&job["next"]["drafts"], &job["can"]["publish"]),
        (&json!(0), &json!(false))
    );
    let slug: String = sqlx::query_scalar("SELECT slug FROM pages WHERE id = ?")
        .bind(&first)
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(slug, "home-2");
    let report = owner.get(&format!("/imports/{id}/report")).await;
    assert_eq!(report.expect(200).json()["drafts_because"], Value::Null);
    app.same_as_a_full_build().await;
}

/// Between the import and the button that puts the rest online, a colleague may
/// have begun to write in one of the drafts. That one waits.
#[tokio::test]
async fn what_somebody_wrote_since_does_not_go_online_with_the_rest() {
    let (app, old) = (app().await, Old::start().await);
    let owner = app.person("ada", "owner").await;
    let ben = app.person("ben", "editor").await;
    let id = upload(&app, &owner, "oak.xml", &old.export()).await;
    choose(&owner, &id, |c| c["publish"] = json!("drafts")).await;
    let before = go(&app, &owner, &id).await["next"]["drafts"]
        .as_i64()
        .unwrap();
    // The one that waits for its day stays out: it does not go online now.
    let (theirs, mine): (String, String) = sqlx::query_as(
        "SELECT min(i.id), max(i.id) FROM items i JOIN import_entries e ON e.target_id = i.id
         WHERE e.memo = 'public' AND i.published_at IS NULL
           AND i.slug <> 'summer-hours'",
    )
    .fetch_one(&app.pool)
    .await
    .unwrap();
    assert_ne!(theirs, mine);
    for (who, item) in [(&ben, &theirs), (&owner, &mine)] {
        let half = json!({ "set": { "title": "Half a sen" } });
        let path = format!("/items/{item}");
        who.patch(&path, half).await.expect(200);
    }
    let put_online = format!("/imports/{id}/publish");
    owner.post(&put_online, Value::Null).await.expect(200);
    work(&app).await;
    let job = show(&owner, &id).await;
    assert!(before > 1);
    assert_eq!(job["next"]["drafts"], 1, "{job:#}");
    let online: Vec<bool> = sqlx::query_scalar(
        "SELECT published_at IS NOT NULL FROM items WHERE id IN (?, ?) ORDER BY id",
    )
    .bind(&theirs)
    .bind(&mine)
    .fetch_all(&app.pool)
    .await
    .unwrap();
    assert_eq!(online, [false, true]);
    let why = "SELECT detail FROM import_entries WHERE target_id = ? AND step = 'item'";
    let why: String = sqlx::query_scalar(why)
        .bind(&theirs)
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert!(why.contains("changes by ben"), "{why}");
}

/// The button of the report is not the only way to publish what came in.
#[tokio::test]
async fn an_entry_keeps_its_old_date_however_it_is_published() {
    let (app, old) = (app().await, Old::start().await);
    let owner = app.person("ada", "owner").await;
    let id = upload(&app, &owner, "oak.xml", &old.export()).await;
    choose(&owner, &id, |c| c["publish"] = json!("drafts")).await;
    go(&app, &owner, &id).await;
    let posts: Vec<(String, String, String, Option<String>)> = sqlx::query_as(
        "SELECT i.id, i.slug, i.collection_id, json_extract(i.seo_json, '$.published_at')
         FROM items i JOIN collections c ON c.id = i.collection_id WHERE c.slug = 'posts'",
    )
    .fetch_all(&app.pool)
    .await
    .unwrap();
    let of = |slug: &str| posts.iter().find(|p| p.1 == slug).unwrap();
    let old_day = "2024-03-01T09:30:00Z";
    assert_eq!(of("choosing-oak").3.as_deref(), Some(old_day));
    // A draft never had a day of its own, and what is planned has none yet.
    let draft = "SELECT count(*) FROM items i JOIN import_entries e ON e.target_id = i.id
                 WHERE e.step = 'item' AND e.memo IS NULL AND i.seo_json LIKE '%published_at%'
                   AND i.slug NOT IN ('for-members', 'prices')";
    assert_eq!(count(&app, draft).await, 0);
    assert_eq!(of("summer-hours").3, None);

    let first = async |id: &str| -> Option<i64> {
        sqlx::query_scalar("SELECT first_published_at FROM items WHERE id = ?")
            .bind(id)
            .fetch_one(&app.pool)
            .await
            .unwrap()
    };
    let want = |slug: &str| gesso_core::content::value::ms_from_utc(of(slug).3.as_deref()?);
    let (one, publish) = (of("choosing-oak"), json!({}));
    let path = format!("/items/{}/publish", one.0);
    owner.post(&path, publish.clone()).await.expect(200);
    assert_eq!(first(&one.0).await, want("choosing-oak"));
    // Also once it was taken off the site.
    let off = format!("/items/{}/unpublish", one.0);
    owner.post(&off, json!({})).await.expect(200);
    owner.post(&path, publish).await.expect(200);
    assert_eq!(first(&one.0).await, want("choosing-oak"));

    let dated: Vec<_> = posts.iter().filter(|p| p.3.is_some()).collect();
    let ids: Vec<&String> = dated.iter().map(|p| &p.0).collect();
    let all = json!({ "action": "publish", "ids": ids });
    let bulk = format!("/collections/{}/items/bulk", one.2);
    owner.post(&bulk, all).await.expect(200);
    assert!(dated.len() > 3);
    for post in dated {
        assert_eq!(first(&post.0).await, want(&post.1), "{}", post.1);
    }
}

/// A spreadsheet says little about itself. What a person adds is carried out.
#[tokio::test]
async fn a_spreadsheet_comes_in_as_a_person_explains_it() {
    let app = app().await;
    let owner = app.person("ada", "owner").await;
    let csv = "title,date,price\nOak stool,2023-05-04,\"49,50\"\nAsh bench,2023-08-19,\"1.120,00\"\nPine shelf,soon,ask us\n";
    let id = upload(&app, &owner, "simple.csv", csv.as_bytes()).await;
    let plan = plan_of(&owner, &id).await;
    let simple = &plan["collections"][0];
    assert_eq!(
        (&simple["is_silent"], &simple["singular"]),
        (&json!(true), &json!("Entry"))
    );
    let date = &simple["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["source"] == "date");
    assert_eq!(date.unwrap()["target"], "published");
    let plan = choose(&owner, &id, |c| {
        c["public"] = json!(["simple"]);
        c["kinds"] = json!({ "simple": { "price": "number" } });
        c["names"] = json!({ "simple": { "name": "Products", "singular": "Product" } });
        c["collections"] = json!({ "simple": { "new": { "route": "shop" } } });
    })
    .await;
    let price = plan["collections"][0]["fields"].as_array().unwrap();
    let price = price.iter().find(|f| f["source"] == "price").unwrap();
    assert_eq!(
        (&price["sample"], &price["misfits"]),
        (&json!("49.5"), &json!(1))
    );

    let job = go(&app, &owner, &id).await;
    assert_eq!(job["state"], "done", "{job:#}");
    assert_eq!(progress(&job, "item")["published"], 3);
    let made: (String, String) = sqlx::query_as("SELECT name, singular_name FROM collections")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(made, ("Products".into(), "Product".into()));
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT slug, published_data_json, date(first_published_at / 1000, 'unixepoch')
         FROM items ORDER BY slug",
    )
    .fetch_all(&app.pool)
    .await
    .unwrap();
    assert!(
        rows[0].1.contains(r#""price":1120"#) && rows[0].2 == "2023-08-19",
        "{rows:?}"
    );
    assert!(
        rows[1].1.contains(r#""price":49.5"#) && rows[1].2 == "2023-05-04",
        "{rows:?}"
    );
    assert!(!rows[2].1.contains("price"), "{rows:?}");
    let entries = owner.get(&format!("/imports/{id}/entries?detail=1")).await;
    let entries = entries.expect(200).json()["entries"].to_string();
    let why = "\\\"Price\\\" was left empty, because \\\"ask us\\\" does not fit there.";
    assert!(entries.contains(why), "{entries}");
    assert!(served(&app, "shop/oak-stool").contains("49.5"));
}

/// An export that names only a day means the day at the place of the site.
#[tokio::test]
async fn a_day_without_a_time_begins_where_the_site_is() {
    let app = app().await;
    let owner = app.person("ada", "owner").await;
    let zone = json!({ "timeZone": "America/Sao_Paulo" });
    owner.patch("/sites/s", zone).await.expect(200);
    let csv =
        "title,date,doors\nA,2023-05-04,2023-05-04\nB,2023-08-19T10:00:00Z,2023-08-19T10:00:00Z\n";
    let id = upload(&app, &owner, "simple.csv", csv.as_bytes()).await;
    choose(&owner, &id, |c| {
        c["public"] = json!(["simple"]);
        c["kinds"] = json!({ "simple": { "doors": "datetime" } });
    })
    .await;
    go(&app, &owner, &id).await;
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT datetime(first_published_at / 1000, 'unixepoch'),
                json_extract(published_data_json, '$.doors') FROM items ORDER BY slug",
    )
    .fetch_all(&app.pool)
    .await
    .unwrap();
    let row = |day: &str, doors: &str| (day.to_owned(), doors.to_owned());
    assert_eq!(rows[0], row("2023-05-04 03:00:00", "2023-05-04T03:00:00Z"));
    assert_eq!(rows[1], row("2023-08-19 10:00:00", "2023-08-19T10:00:00Z"));
}

/// A site that gets a time zone after an import keeps the days of its posts. Of
/// older imports the owner says what their dates are.
#[tokio::test]
async fn a_day_stays_that_day_when_the_site_gets_a_time_zone() {
    let app = app().await;
    let owner = app.person("ada", "owner").await;
    let import = async |name: &str| {
        let csv = "title,date,doors\nA,2023-05-04,2023-05-04\nB,2023-08-19T00:00:00Z,2023-08-19T00:00:00Z\n";
        let id = upload(&app, &owner, &format!("{name}.csv"), csv.as_bytes()).await;
        choose(&owner, &id, |c| {
            c["public"] = json!([name]);
            c["kinds"] = json!({ name: { "doors": "datetime" } });
        })
        .await;
        go(&app, &owner, &id).await;
        id
    };
    let dates = async || -> Vec<(String, String, String, String)> {
        sqlx::query_as(
            "SELECT c.slug || '/' || i.slug, datetime(i.first_published_at / 1000, 'unixepoch'),
                    json_extract(i.published_data_json, '$.doors'),
                    json_extract(i.seo_json, '$.published_at')
             FROM items i JOIN collections c ON c.id = i.collection_id ORDER BY 1",
        )
        .fetch_all(&app.pool)
        .await
        .unwrap()
    };
    let row = |of: &str, day: &str, at: &str| {
        let utc = format!("{day}T{at}Z");
        (of.to_owned(), format!("{day} {at}"), utc.clone(), utc)
    };
    import("new").await;
    let zone = |name: &str| json!({ "timeZone": name });
    owner
        .patch("/sites/s", zone("America/Sao_Paulo"))
        .await
        .expect(200);
    let (new_a, new_b) = (
        row("new/a", "2023-05-04", "03:00:00"),
        row("new/b", "2023-08-19", "00:00:00"),
    );
    assert_eq!(dates().await, [new_a.clone(), new_b.clone()]);
    app.same_as_a_full_build().await;
    // Back again, and what somebody changed since then stays.
    owner.patch("/sites/s", zone("UTC")).await.expect(200);
    let utc = row("new/a", "2023-05-04", "00:00:00");
    assert_eq!(dates().await, [utc, new_b.clone()]);

    // As an import from before this left it.
    let old = import("old").await;
    for sql in [
        "DELETE FROM whole_days WHERE item_id IN (SELECT target_id FROM import_entries WHERE job_id = ?)",
        "UPDATE import_jobs SET knows_days = 0 WHERE id = ?",
    ] {
        sqlx::query(sql).bind(&old).execute(&app.pool).await.unwrap();
    }
    let before = dates().await;
    // The same day there, so there is nothing to ask.
    owner
        .patch("/sites/s", zone("Asia/Tokyo"))
        .await
        .expect(200);
    owner.patch("/sites/s", zone("UTC")).await.expect(200);
    assert_eq!(dates().await, before);
    let asked = owner.patch("/sites/s", zone("America/Sao_Paulo")).await;
    let asked = asked.expect(409).json();
    assert_eq!(asked["error"], "dates_unclear");
    assert_eq!((&asked["count"], &asked["title"]), (&json!(2), &json!("B")));
    assert_eq!(asked["at"], "2023-08-19T00:00:00Z");
    assert_eq!(dates().await, before, "nothing moves in silence");
    let answer = json!({ "timeZone": "America/Sao_Paulo", "midnightDates": "days" });
    owner.patch("/sites/s", answer).await.expect(200);
    let old = [
        row("old/a", "2023-05-04", "03:00:00"),
        row("old/b", "2023-08-19", "03:00:00"),
    ];
    let all = dates().await;
    assert_eq!((&all[..2], &all[2..]), (&[new_a, new_b][..], &old[..]));
    app.same_as_a_full_build().await;
    owner
        .patch("/sites/s", zone("America/Denver"))
        .await
        .expect(200);
}

/// Entries go online in a collection whose own list is still a draft.
#[tokio::test]
async fn pages_that_visitors_cannot_find_are_named() {
    let (app, old) = (app().await, Old::start().await);
    let owner = app.person("ada", "owner").await;
    sqlx::query("UPDATE sites SET domain = 'oak.example'")
        .execute(&app.pool)
        .await
        .unwrap();
    let posts = json!({ "kit": "posts", "name": "Posts", "route": "blog", "pages": true });
    owner.post("/sites/s/collections", posts).await.expect(201);
    let front = app.page("").await;
    let id = upload(&app, &owner, "oak.xml", &old.export()).await;
    let plan = plan_of(&owner, &id).await;
    assert_eq!(
        plan["collections"][0]["target"],
        json!({ "existing": "posts" })
    );
    choose(&owner, &id, |c| {
        c["publish"] = json!("drafts");
        c["pages"] = json!(false);
    })
    .await;
    // As long as nothing is online, nothing is missing.
    let job = go(&app, &owner, &id).await;
    assert_eq!(job["next"]["hidden"], json!([]));
    let put_online = format!("/imports/{id}/publish");
    owner.post(&put_online, Value::Null).await.expect(200);
    work(&app).await;
    let job = show(&owner, &id).await;
    let hidden = job["next"]["hidden"].as_array().unwrap();
    let paths: Vec<&Value> = hidden.iter().map(|p| &p["path"]).collect();
    assert_eq!(paths, ["", "blog"], "{job:#}");
    assert_eq!(hidden[0]["id"], front);
    assert!(!app.state.public_dir.join("blog/index.html").exists());
    for page in hidden {
        let path = format!("/pages/{}/publish", page["id"].as_str().unwrap());
        owner.post(&path, json!({})).await.expect(200);
    }
    let job = show(&owner, &id).await;
    assert_eq!(job["next"]["hidden"], json!([]));
    assert!(served(&app, "blog").contains("Choosing oak"));
    // The feed of the old site has a place to lead to.
    let rules = std::fs::read_to_string(app.state.public_dir.join("_redirects")).unwrap();
    assert!(rules.contains("/feed /blog/feed.xml 301"), "{rules}");
    app.same_as_a_full_build().await;
}

/// People who read the old site in a feed reader go on reading.
#[tokio::test]
async fn the_old_feed_leads_to_the_new_one() {
    let (app, old) = (app().await, Old::start().await);
    let owner = app.person("ada", "owner").await;
    sqlx::query("UPDATE sites SET domain = 'oak.example'")
        .execute(&app.pool)
        .await
        .unwrap();
    let id = upload(&app, &owner, "oak.xml", &old.export()).await;
    go(&app, &owner, &id).await;
    let rules = std::fs::read_to_string(app.state.public_dir.join("_redirects")).unwrap();
    assert!(rules.contains("/feed /posts/feed.xml 301"), "{rules}");
    assert!(app.state.public_dir.join("posts/feed.xml").exists());
    app.same_as_a_full_build().await;

    let posts: String = sqlx::query_scalar("SELECT id FROM collections WHERE route = 'posts'")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    for (route, before) in [
        ("news", &["posts"][..]),
        ("press", &["posts", "news"]),
        ("posts", &["news", "press"]),
    ] {
        let path = format!("/collections/{posts}");
        let moved = owner.patch(&path, json!({ "route": route })).await;
        moved.expect(200);
        let rules = std::fs::read_to_string(app.state.public_dir.join("_redirects")).unwrap();
        for old in ["/feed", "/feed/atom"] {
            let rule = format!("{old} /{route}/feed.xml 301");
            assert!(rules.contains(&rule), "{rule}: {rules}");
        }
        for old in before {
            for file in ["feed.xml", "feed.json"] {
                let rule = format!("/{old}/{file} /{route}/{file} 301");
                assert!(rules.contains(&rule), "{rule}: {rules}");
            }
        }
        assert!(!rules.contains(&format!("/{route}/feed.xml /")), "{rules}");
        app.same_as_a_full_build().await;
    }
    let undo = format!("/imports/{id}/undo");
    owner.post(&undo, Value::Null).await.expect(200);
    work(&app).await;
    assert_eq!(count(&app, "SELECT count(*) FROM redirects").await, 0);
}

/// The numbers somebody decides by are those the report has afterwards.
#[tokio::test]
async fn the_plan_counts_what_the_report_counts() {
    for domain in ["", "oak.example"] {
        let (app, old) = (app().await, Old::start().await);
        let owner = app.person("ada", "owner").await;
        sqlx::query("UPDATE sites SET domain = ?")
            .bind(domain)
            .execute(&app.pool)
            .await
            .unwrap();
        let id = upload(&app, &owner, "oak.xml", &old.export()).await;
        let plan = plan_of(&owner, &id).await;
        let groups = plan["collections"].as_array().unwrap();
        let public = groups.iter().map(|c| &c["counts"]["public"]);
        let public = public.map(|n| n.as_i64().unwrap()).sum::<i64>()
            + plan["pages"]["counts"]["public"].as_i64().unwrap();
        let kinds: Vec<&str> = groups.iter().filter_map(|c| c["kind"].as_str()).collect();
        assert!(kinds.contains(&"terms") && kinds.contains(&"authors"));

        let job = go(&app, &owner, &id).await;
        let online = ["item", "page"].map(|step| progress(&job, step)["published"].as_i64());
        assert_eq!(online.into_iter().flatten().sum::<i64>(), public);
        let old = &plan["redirects"]["total"];
        assert_eq!(&progress(&job, "redirect")["done"], old);
        let feeds = plan["feeds_wait"].as_i64().unwrap();
        assert_eq!(job["next"]["feeds_wait"], feeds);
        let named = plan["redirects"]["list"].as_array().unwrap().iter();
        let named = named.filter(|r| r["to"].as_str().unwrap().ends_with("/feed.xml"));
        let named = i64::try_from(named.count()).unwrap();
        assert!(named > 0, "{plan:#}");
        assert_eq!(feeds, if domain.is_empty() { named } else { 0 });
    }
}

/// A later export of the same site brings in only what is new.
#[tokio::test]
async fn a_later_export_brings_only_what_is_new() {
    let (app, old) = (app().await, Old::start().await);
    let owner = app.person("ada", "owner").await;
    let export = String::from_utf8(old.export()).unwrap();
    let at = export.find("<item>").unwrap();
    let new = "<item><title>Made since</title><wp:post_id>9001</wp:post_id>
         <wp:post_name>made-since</wp:post_name><wp:status>publish</wp:status>
         <wp:post_type>post</wp:post_type>
         <content:encoded><![CDATA[<p>See <a href=\"SITE/2024/03/choosing-oak/\">oak</a>.</p>]]></content:encoded>
         <category domain=\"category\" nicename=\"joinery\"><![CDATA[Joinery]]></category></item>";
    let later = format!(
        "{}{}{}",
        &export[..at],
        new.replace("SITE", &old.url()),
        &export[at..]
    );
    let first = upload(&app, &owner, "oak.xml", export.as_bytes()).await;
    go(&app, &owner, &first).await;

    // Since then the owner has worked with it, and taken the import off the
    // list.
    sqlx::query("UPDATE items SET slug = 'all-about-oak', published_slug = 'all-about-oak' WHERE slug = 'choosing-oak'")
        .execute(&app.pool)
        .await
        .unwrap();
    sqlx::query("UPDATE collections SET slug = 'articles', name = 'Articles' WHERE slug = 'posts'")
        .execute(&app.pool)
        .await
        .unwrap();
    owner.delete(&format!("/imports/{first}")).await.expect(204);
    let list = owner.get("/sites/s/imports").await.expect(200).json();
    assert_eq!(list["imports"], json!([]));
    let before = inventory(&app).await;

    let second = upload(&app, &owner, "later.xml", later.as_bytes()).await;
    let plan = plan_of(&owner, &second).await;
    assert_eq!(plan["counts"]["items"], 1, "{:#}", plan["collections"][0]);
    assert_eq!(plan["counts"]["pages"], 0);
    assert_eq!(
        plan["collections"][0]["target"],
        json!({ "existing": "articles" })
    );
    let job = go(&app, &owner, &second).await;
    assert_eq!(job["state"], "done", "{job:#}");
    let after = inventory(&app).await;
    for ((name, had), (_, has)) in before.iter().zip(&after) {
        let more = i64::from(name.ends_with("items"));
        assert_eq!(*has, had + more, "{name}");
    }
    let data: String = sqlx::query_scalar("SELECT data_json FROM items WHERE slug = 'made-since'")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    // Links and categories lead to what is there already.
    assert!(data.contains("/posts/all-about-oak/"), "{data}");
    let data: Value = serde_json::from_str(&data).unwrap();
    let group: String = sqlx::query_scalar("SELECT id FROM items WHERE slug = 'joinery'")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(data["categories"], json!([group]));
}

#[tokio::test]
async fn choices_decide_what_comes_in() {
    let (app, old) = (app().await, Old::start().await);
    let owner = app.person("ada", "owner").await;
    let writer = app.person("mara", "editor").await;
    let id = upload(&app, &owner, "oak.xml", &old.export()).await;
    let plan = choose(&owner, &id, |c| {
        c["collections"] = json!({
            "posts": { "new": { "route": "journal" } }, "events": "skip", "tags": "skip",
            "event-types": "skip",
        });
        c["fields"] = json!({ "posts": { "reading_time": "skip" } });
        c["publish"] = json!("drafts");
        c["pages"] = json!(false);
        c["people"] = json!({ "mara": writer.id });
    })
    .await;
    assert_eq!(plan["collections"][0]["route"], "journal");
    assert_eq!(plan["choices"]["people"]["mara"], writer.id);
    let job = go(&app, &owner, &id).await;
    assert_eq!(job["state"], "done", "{job:#}");
    assert_eq!(count(&app, "SELECT count(*) FROM collections").await, 3);
    let fields: Vec<String> = sqlx::query_scalar(
        "SELECT f.key FROM fields f JOIN collections c ON c.id = f.collection_id
         WHERE c.slug = 'posts'",
    )
    .fetch_all(&app.pool)
    .await
    .unwrap();
    assert!(!fields.contains(&"reading_time".to_owned()) && !fields.contains(&"tags".to_owned()));
    let live = "SELECT count(*) FROM items WHERE published_at IS NOT NULL";
    assert_eq!(count(&app, live).await, 0);
    let creator: String =
        sqlx::query_scalar("SELECT created_by FROM items WHERE slug = 'cutting-a-dovetail-joint'")
            .fetch_one(&app.pool)
            .await
            .unwrap();
    assert_eq!(creator, writer.id);
    // The list, a start page and templates; none of the old pages.
    let pages: Vec<String> =
        sqlx::query_scalar("SELECT slug FROM pages WHERE page_kind = 'page' ORDER BY slug")
            .fetch_all(&app.pool)
            .await
            .unwrap();
    assert_eq!(pages, ["", "journal"]);
    let report = owner
        .get(&format!("/imports/{id}/report"))
        .await
        .expect(200)
        .json();
    assert_eq!(report["drafts_because"], "choice");

    let nobody = json!({ "people": { "mara": "nobody" } });
    let id = upload(&app, &owner, "oak.xml", &old.export()).await;
    owner
        .put(&format!("/imports/{id}/choices"), nobody)
        .await
        .expect(422);
    owner
        .put(&format!("/imports/{id}/choices"), json!({ "unknown": 1 }))
        .await
        .expect(422);
}

#[tokio::test]
async fn nothing_goes_live_without_the_approval_a_site_asks_for() {
    let (app, old) = (app().await, Old::start().await);
    let owner = app.person("ada", "owner").await;
    let policy = json!({ "requireApproval": true });
    owner.put("/sites/s/policy", policy).await.expect(200);
    let id = upload(&app, &owner, "oak.xml", &old.export()).await;
    let plan = plan_of(&owner, &id).await;
    assert_eq!(
        plan["publish"],
        json!({ "allowed": false, "reason": "approval" })
    );
    let job = go(&app, &owner, &id).await;
    assert_eq!(job["state"], "done");
    let live = "SELECT (SELECT count(*) FROM items WHERE published_at IS NOT NULL)
                + (SELECT count(*) FROM pages WHERE published_at IS NOT NULL)";
    assert_eq!(count(&app, live).await, 0);
    let report = owner
        .get(&format!("/imports/{id}/report"))
        .await
        .expect(200)
        .json();
    assert_eq!(report["drafts_because"], "approval");
}

#[tokio::test]
async fn the_rule_may_come_while_an_import_runs() {
    let (app, old) = (app().await, Old::start().await);
    let owner = app.person("ada", "owner").await;
    let id = upload(&app, &owner, "oak.xml", &old.export()).await;
    owner
        .post(&format!("/imports/{id}/run"), Value::Null)
        .await
        .expect(200);
    let policy = json!({ "requireApproval": true });
    owner.put("/sites/s/policy", policy).await.expect(200);
    work(&app).await;
    let job = show(&owner, &id).await;
    assert_eq!(job["state"], "done");
    assert_eq!(progress(&job, "item")["published"], 0);
    let live = "SELECT count(*) FROM items WHERE published_at IS NOT NULL";
    assert_eq!(count(&app, live).await, 0);
}

#[tokio::test]
async fn only_people_who_may_change_collections_import() {
    let (app, old) = (app().await, Old::start().await);
    let owner = app.person("ada", "owner").await;
    let guest = app.person("cleo", "contributor").await;
    let id = upload(&app, &owner, "oak.xml", &old.export()).await;
    let sent = guest
        .send_file("/sites/s/imports", "a.xml", b"<rss/>", &[])
        .await;
    sent.expect(403);
    guest.get("/sites/s/imports").await.expect(403);
    guest.get(&format!("/imports/{id}")).await.expect(403);
    guest.get(&format!("/imports/{id}/plan")).await.expect(403);
    guest
        .post(&format!("/imports/{id}/run"), Value::Null)
        .await
        .expect(403);
    guest.delete(&format!("/imports/{id}")).await.expect(403);
    guest
        .post("/sites/s/imports/feed", json!({ "url": old.url() }))
        .await
        .expect(403);

    // Somebody who lost the right in the middle does not go on either.
    owner
        .post(&format!("/imports/{id}/run"), Value::Null)
        .await
        .expect(200);
    sqlx::query("UPDATE users SET role = 'contributor' WHERE name = 'ada'")
        .execute(&app.pool)
        .await
        .unwrap();
    work(&app).await;
    let job = imports::get(&app.pool, &id).await.unwrap().unwrap();
    assert_eq!(job.state, State::Failed);
    assert!(job.problem.unwrap().contains("may no longer"));
    assert_eq!(count(&app, "SELECT count(*) FROM items").await, 0);
}

#[tokio::test]
async fn a_feed_is_found_from_the_address_of_its_site() {
    let page = "<!doctype html><head><title>Oak</title>
        <link rel=\"alternate\" type=\"application/rss+xml\" href=\"/feed.png?rss\"></head>";
    // Its feed has the address of another server: this one has only one page.
    let feed = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/import/feed.rss"),
    )
    .unwrap();
    let feeds = Old::with(&feed).await;
    let old = Old::with(&page.replace("/feed.png?rss", &format!("{}/feed", feeds.url()))).await;
    let app = app().await;
    let owner = app.person("ada", "owner").await;
    let start = |url: String| owner.post("/sites/s/imports/feed", json!({ "url": url }));
    let job = start(old.url()).await.expect(201).json();
    work(&app).await;
    let id = job["id"].as_str().unwrap();
    let job = show(&owner, id).await;
    assert_eq!(
        (&job["state"], &job["format"]),
        (&json!("review"), &json!("RSS")),
        "{job:#}"
    );
    assert!(
        plan_of(&owner, id).await["counts"]["items"]
            .as_u64()
            .unwrap()
            > 0
    );

    // A page without a feed says so, and can be tried again.
    let bare = Old::with("<title>Nothing here</title>").await;
    let job = start(bare.url()).await.expect(201).json();
    work(&app).await;
    let id = job["id"].as_str().unwrap();
    let job = show(&owner, id).await;
    assert_eq!(job["state"], "failed");
    assert!(
        job["problem"].as_str().unwrap().contains("no feed"),
        "{job:#}"
    );
    assert_eq!(job["can"]["resume"], true);
    owner
        .post(&format!("/imports/{id}/resume"), json!({}))
        .await
        .expect(200);
    work(&app).await;
    assert_eq!(show(&owner, id).await["state"], "failed");
    owner.delete(&format!("/imports/{id}")).await.expect(204);

    start("ftp://example.com".into()).await.expect(422);
    start("https://me:secret@example.com".into())
        .await
        .expect(422);
    start(String::new()).await.expect(422);
}

/// Without the switch for tests, imports do not reach into the network of the
/// server.
#[tokio::test]
async fn addresses_inside_the_network_are_refused() {
    let (app, old) = (App::new().await, Old::start().await);
    let owner = app.person("ada", "owner").await;
    let job = owner
        .post("/sites/s/imports/feed", json!({ "url": old.url() }))
        .await
        .expect(201)
        .json();
    work(&app).await;
    let job = show(&owner, job["id"].as_str().unwrap()).await;
    assert_eq!(job["state"], "failed");
    let id = upload(&app, &owner, "oak.xml", &old.export()).await;
    go(&app, &owner, &id).await;
    assert_eq!(old.asked.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn pages_of_a_zip_keep_their_blocks_and_get_a_start_page() {
    use std::io::Write;
    let app = app().await;
    let owner = app.person("ada", "owner").await;
    let mut zip = ::zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let files: [(&str, Vec<u8>); 4] = [
        (
            "my-site/index.html",
            b"<title>Home</title><h1>Welcome</h1><p>Read <a href=\"about.html\">about us</a>.</p>\
              <img src=\"img/a.png\" alt=\"A wall\"><img src=\"img/b.png\" alt=\"A gate\">"
                .to_vec(),
        ),
        (
            "my-site/about.html",
            b"<title>About</title><h1>About</h1>".to_vec(),
        ),
        ("my-site/img/a.png", picture("a")),
        ("my-site/img/b.png", b"no picture".to_vec()),
    ];
    for (name, bytes) in files {
        zip.start_file(name, ::zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(&bytes).unwrap();
    }
    let bytes = zip.finish().unwrap().into_inner();
    let id = upload(&app, &owner, "site.zip", &bytes).await;
    let job = go(&app, &owner, &id).await;
    assert_eq!(
        (&job["state"], &job["format"]),
        (&json!("done"), &json!("Web pages")),
        "{job:#}"
    );
    let home = std::fs::read_to_string(app.state.public_dir.join("index.html")).unwrap();
    assert!(
        home.contains("Welcome") && home.contains("href=\"/about/\""),
        "{home}"
    );
    assert!(
        home.contains("/media/") && home.contains("A wall"),
        "{home}"
    );
    assert!(served(&app, "about").contains("About"));
    // Nobody can be asked again for what was damaged in the archive.
    let files = progress(&job, "file");
    assert_eq!((&files["failed"], &files["away"]), (&json!(1), &json!(0)));
    assert_eq!(job["can"]["fetch_again"], false);
    let again = format!("/imports/{id}/files");
    owner.post(&again, Value::Null).await.expect(409);
    assert!(!folder(&app.state, &id).exists());
}

#[tokio::test]
async fn files_that_are_no_exports_are_explained() {
    let app = app().await;
    let owner = app.person("ada", "owner").await;
    let id = upload(&app, &owner, "photo.png", &picture("x")).await;
    let job = show(&owner, &id).await;
    assert_eq!(job["state"], "failed");
    assert!(job["problem"].as_str().unwrap().len() > 20, "{job:#}");
    assert_eq!(job["can"]["resume"], false);
    assert!(!folder(&app.state, &id).exists());
    owner.get(&format!("/imports/{id}/plan")).await.expect(409);
    owner
        .post(&format!("/imports/{id}/run"), Value::Null)
        .await
        .expect(409);
    owner
        .post(&format!("/imports/{id}/undo"), Value::Null)
        .await
        .expect(409);

    let send = |bytes: &'static [u8], fields: &'static [(&str, &str)]| {
        owner.send_file("/sites/s/imports", "a.xml", bytes, fields)
    };
    send(b"", &[]).await.expect(422);
    let refused = send(b"<rss/>", &[("site_url", "not an address")])
        .await
        .expect(422);
    assert_eq!(refused.json()["field"], "site_url");
    let left = std::fs::read_dir(app.state.config.data_dir.join(FOLDER)).unwrap();
    assert_eq!(left.count(), 0);

    owner.get("/imports/nothing").await.expect(404);
    owner.get("/sites/unknown/imports").await.expect(404);
    let list = owner.get("/sites/s/imports").await.expect(200).json();
    assert_eq!(list["imports"].as_array().unwrap().len(), 1);
    owner.delete(&format!("/imports/{id}")).await.expect(204);
}

/// Nothing waits in an upload that could not be read.
#[tokio::test]
async fn files_that_could_not_be_read_do_not_use_up_the_room() {
    let app = app().await;
    let owner = app.person("ada", "owner").await;
    for i in 0..11 {
        let id = upload(&app, &owner, "photo.png", &picture(&i.to_string())).await;
        assert_eq!(show(&owner, &id).await["state"], "failed");
    }
    for i in 0..10 {
        let csv = format!("title\nRow {i}\n");
        upload(&app, &owner, "rows.csv", csv.as_bytes()).await;
    }
    let more = owner.send_file("/sites/s/imports", "rows.csv", b"title\nOne\n", &[]);
    more.await.expect(409);
}

/// A file that takes the server down again and again is given up.
#[tokio::test]
async fn an_import_that_never_gets_anywhere_is_given_up() {
    let (app, old) = (app().await, Old::start().await);
    let owner = app.person("ada", "owner").await;
    let sent = owner
        .send_file("/sites/s/imports", "oak.xml", &old.export(), &[])
        .await;
    let job = sent.expect(201).json();
    let id = job["id"].as_str().unwrap();
    for _ in 0..MAX_TRIES {
        imports::add_try(&app.pool, id).await.unwrap();
    }
    work(&app).await;
    let job = show(&owner, id).await;
    assert_eq!(job["state"], "failed");
    assert!(job["problem"].as_str().unwrap().contains("stopped 2 times"));
}

/// It does not matter how much of it was done in between.
#[tokio::test]
async fn an_import_that_takes_the_server_down_twice_is_given_up() {
    let (app, old) = (app().await, Old::start().await);
    let owner = app.person("ada", "owner").await;
    let id = upload(&app, &owner, "oak.xml", &old.export()).await;
    let started = owner.post(&format!("/imports/{id}/run"), Value::Null).await;
    started.expect(200);
    let tries = || async { imports::get(&app.pool, &id).await.unwrap().unwrap().tries };
    for n in 1..=MAX_TRIES {
        imports::add_try(&app.pool, &id).await.unwrap();
        let mut tx = gesso_db::begin_immediate(&app.pool).await.unwrap();
        assert!(imports::hold_in(&mut tx, &id, State::Running)
            .await
            .unwrap());
        tx.commit().await.unwrap();
        assert_eq!(tries().await, n);
    }
    work(&app).await;
    assert_eq!(show(&owner, &id).await["state"], "failed");
}

/// Stopping the server for an update is not a sign of a bad file.
#[tokio::test]
async fn a_server_that_stops_as_it_should_does_not_use_up_the_tries() {
    let (app, old) = (app().await, Old::start().await);
    let owner = app.person("ada", "owner").await;
    let sent = owner
        .send_file("/sites/s/imports", "oak.xml", &old.export(), &[])
        .await;
    let job = sent.expect(201).json();
    let id = job["id"].as_str().unwrap();
    for _ in 0..5 {
        imports::add_try(&app.pool, id).await.unwrap();
        app.state.imports.started().insert(id.to_owned());
        pause(&app.state).await;
    }
    // Pausing twice does not give away a try of an earlier crash.
    imports::add_try(&app.pool, id).await.unwrap();
    pause(&app.state).await;
    assert_eq!(imports::get(&app.pool, id).await.unwrap().unwrap().tries, 1);
    work(&app).await;
    assert_eq!(show(&owner, id).await["state"], "review");
}

#[tokio::test]
async fn folders_nobody_needs_are_cleared_at_the_start() {
    let (app, old) = (app().await, Old::start().await);
    let owner = app.person("ada", "owner").await;
    let kept = upload(&app, &owner, "oak.xml", &old.export()).await;
    let stale = upload(&app, &owner, "oak.xml", &old.export()).await;
    sqlx::query("UPDATE import_jobs SET updated_at = 1 WHERE id = ?")
        .bind(&stale)
        .execute(&app.pool)
        .await
        .unwrap();
    // Two that were done without their files. One of them long ago.
    let done = [(kept.clone(), gesso_db::now_ms()), {
        let old_one = upload(&app, &owner, "oak.xml", &old.export()).await;
        (old_one, 1)
    }];
    for (id, at) in &done {
        sqlx::query("UPDATE import_jobs SET state = 'done', finished_at = ? WHERE id = ?")
            .bind(at)
            .bind(id)
            .execute(&app.pool)
            .await
            .unwrap();
    }
    let orphan = folder(&app.state, "orphan");
    std::fs::create_dir_all(&orphan).unwrap();
    let before = std::time::SystemTime::now() - 2 * super::ARRIVING;
    let made = std::fs::File::open(&orphan).unwrap();
    made.set_modified(before).unwrap();
    // The server is up already while it tidies, and takes files.
    let arriving = folder(&app.state, "arriving");
    std::fs::create_dir_all(&arriving).unwrap();
    tidy(&app.restart()).await.unwrap();
    assert!(arriving.exists());
    assert!(!folder(&app.state, &done[1].0).exists());
    assert!(imports::get(&app.pool, &done[1].0).await.unwrap().is_some());
    assert!(folder(&app.state, &kept).join(SOURCE).exists());
    assert!(!orphan.exists() && !folder(&app.state, &stale).exists());
    assert!(imports::get(&app.pool, &stale).await.unwrap().is_none());
}

#[tokio::test]
async fn the_old_start_page_takes_the_front_and_gives_it_back() {
    let (app, old) = (app().await, Old::start().await);
    let owner = app.person("ada", "owner").await;
    let first = app.page("").await;
    let slug_of = |id: String| {
        let pool = app.pool.clone();
        async move {
            sqlx::query_as::<_, (String, Option<String>)>(
                "SELECT slug, published_slug FROM pages WHERE id = ?",
            )
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap()
        }
    };
    // Nobody has seen the page of the new site, so the old one is suggested.
    let id = upload(&app, &owner, "oak.xml", &old.export()).await;
    let plan = plan_of(&owner, &id).await;
    assert_eq!(plan["choices"]["start_page"], true);
    assert_eq!(
        (&plan["front"], &plan["site_front"]),
        (&json!(true), &json!(""))
    );
    let of_start = |plan: &Value| {
        let mut pages = plan["pages"]["list"].as_array().unwrap().iter();
        let page = pages.find(|p| p["title"] == "Home").unwrap();
        (page["address"].clone(), plan["conflicts"]["total"].clone())
    };
    assert_eq!(of_start(&plan), (json!("/"), json!(0)));
    let job = go(&app, &owner, &id).await;
    assert_eq!(progress(&job, "front")["done"], 1, "{job:#}");
    let remarks = owner
        .get(&format!("/imports/{id}/entries?detail=1&step=page"))
        .await
        .expect(200)
        .json();
    assert_eq!(remarks["total"], 0, "{remarks:#}");
    let report = owner
        .get(&format!("/imports/{id}/report"))
        .await
        .expect(200)
        .json();
    assert_eq!(report["menu"]["links"][0]["href"], "/", "{report:#}");
    assert_eq!(slug_of(first.clone()).await, ("home-2".to_owned(), None));
    let home = std::fs::read_to_string(app.state.public_dir.join("index.html")).unwrap();
    assert!(home.contains("Home"), "{home}");
    owner
        .post(&format!("/imports/{id}/undo"), Value::Null)
        .await
        .expect(200);
    work(&app).await;
    assert_eq!(show(&owner, &id).await["state"], "undone");
    assert_eq!(slug_of(first.clone()).await, (String::new(), None));

    // A page that is online stays, unless somebody says otherwise.
    owner
        .post(&format!("/pages/{first}/publish"), json!({}))
        .await
        .expect(200);
    let id = upload(&app, &owner, "oak.xml", &old.export()).await;
    let plan = plan_of(&owner, &id).await;
    assert_eq!(
        (&plan["front"], &plan["choices"]["start_page"]),
        (&json!(false), &json!(false))
    );
    choose(&owner, &id, |c| c["start_page"] = json!(true)).await;
    go(&app, &owner, &id).await;
    let moved = Some("home-2".to_owned());
    assert_eq!(slug_of(first.clone()).await, ("home-2".to_owned(), moved));
    owner
        .post(&format!("/imports/{id}/undo"), Value::Null)
        .await
        .expect(200);
    work(&app).await;
    assert_eq!(slug_of(first).await, (String::new(), Some(String::new())));

    // Drafts do not take the place of anything.
    let id = upload(&app, &owner, "oak.xml", &old.export()).await;
    choose(&owner, &id, |c| {
        c["start_page"] = json!(true);
        c["publish"] = json!("drafts");
    })
    .await;
    let plan = plan_of(&owner, &id).await;
    assert_eq!(of_start(&plan), (json!("/home/"), json!(1)));
    let job = go(&app, &owner, &id).await;
    assert_eq!(progress(&job, "front")["skipped"], 1);
}

/// WordPress counts posts and categories separately.
#[tokio::test]
async fn things_with_the_same_number_are_told_apart() {
    let app = app().await;
    let owner = app.person("ada", "owner").await;
    let post = |id: u8, name: &str, kind: &str| {
        format!(
            "<item><title>{name}</title><wp:post_id>{id}</wp:post_id><wp:post_name>{name}</wp:post_name>
             <wp:status>publish</wp:status><wp:post_type>{kind}</wp:post_type>
             <category domain=\"category\" nicename=\"joinery\">Joinery</category></item>"
        )
    };
    let export = format!(
        "<rss xmlns:wp=\"http://wordpress.org/export/1.2/\"><channel><title>Oak</title>
         <wp:wxr_version>1.2</wp:wxr_version>
         <wp:author><wp:author_id>1</wp:author_id><wp:author_login>mara</wp:author_login></wp:author>
         <wp:category><wp:term_id>1</wp:term_id><wp:category_nicename>joinery</wp:category_nicename>
         <wp:cat_name>Joinery</wp:cat_name></wp:category>{}{}{}</channel></rss>",
        post(1, "oak", "post"),
        post(2, "larch", "post"),
        post(1, "workshop", "page"),
    );
    let id = upload(&app, &owner, "oak.xml", export.as_bytes()).await;
    let job = go(&app, &owner, &id).await;
    assert_eq!(job["state"], "done", "{job:#}");
    let slugs: Vec<(String, String)> = sqlx::query_as(
        "SELECT c.slug, i.slug FROM items i JOIN collections c ON c.id = i.collection_id
         WHERE c.slug <> 'authors' ORDER BY 1, 2",
    )
    .fetch_all(&app.pool)
    .await
    .unwrap();
    let slugs: Vec<_> = slugs
        .iter()
        .map(|(c, i)| (c.as_str(), i.as_str()))
        .collect();
    assert_eq!(
        slugs,
        [
            ("categories", "joinery"),
            ("posts", "larch"),
            ("posts", "oak")
        ]
    );
}

/// Every id an entry names is really there, and the other way round.
#[tokio::test]
async fn entries_name_everything_that_was_made() {
    let (app, old) = (app().await, Old::start().await);
    let owner = app.person("ada", "owner").await;
    let id = upload(&app, &owner, "oak.xml", &old.export()).await;
    go(&app, &owner, &id).await;
    let entries = imports::entries(&app.pool, &id).await.unwrap();
    let made = |steps: &[Step]| {
        let done = entries.iter().filter(|e| e.outcome == Outcome::Done);
        done.filter(|e| steps.contains(&e.step)).count() as i64
    };
    let pages = [Step::Page, Step::Template, Step::List, Step::Home];
    let site = "SELECT count(*) FROM pages";
    assert_eq!(made(&pages), count(&app, site).await);
    assert_eq!(
        made(&[Step::Item]),
        count(&app, "SELECT count(*) FROM items").await
    );
    assert_eq!(
        made(&[Step::Collection]),
        count(&app, "SELECT count(*) FROM collections").await
    );
    assert_eq!(
        made(&[Step::Field]),
        count(&app, "SELECT count(*) FROM fields").await
    );
    assert_eq!(
        made(&[Step::File]),
        count(&app, "SELECT count(*) FROM media").await
    );
    let by_import = "SELECT count(*) FROM redirects";
    assert_eq!(made(&[Step::Redirect]), count(&app, by_import).await);
}

/// Going on with an import that runs is refused and leaves it alone.
#[tokio::test]
async fn a_refused_resume_does_not_take_the_import_over() {
    let (app, old) = (app().await, Old::start().await);
    let owner = app.person("ada", "owner").await;
    let editor = app.person("eve", "editor").await;
    let id = upload(&app, &owner, "oak.xml", &old.export()).await;
    let started = owner.post(&format!("/imports/{id}/run"), Value::Null).await;
    started.expect(200);
    let path = format!("/imports/{id}/resume");
    let resume = || editor.post(&path, json!({"skip_missing": true}));
    let before = imports::get(&app.pool, &id).await.unwrap().unwrap();
    resume().await.expect(409);
    let after = imports::get(&app.pool, &id).await.unwrap().unwrap();
    assert_eq!(
        (&after.user_id, after.skip_missing),
        (&before.user_id, false)
    );

    owner
        .post(&format!("/imports/{id}/cancel"), Value::Null)
        .await
        .expect(200);
    resume().await.expect(200);
    let after = imports::get(&app.pool, &id).await.unwrap().unwrap();
    assert_ne!(after.user_id, before.user_id);
    assert!(after.skip_missing);
}

/// One at a time on a site, also when both start in the same moment.
#[tokio::test]
async fn a_second_import_waits_until_the_first_is_done() {
    let (app, old) = (app().await, Old::start().await);
    let owner = app.person("ada", "owner").await;
    let first = upload(&app, &owner, "oak.xml", &old.export()).await;
    let second = upload(&app, &owner, "oak.xml", &old.export()).await;
    let start = |id: String| {
        let owner = &owner;
        async move {
            owner
                .post(&format!("/imports/{id}/run"), Value::Null)
                .await
                .status
        }
    };
    let (a, b) = tokio::join!(start(first), start(second));
    let mut both = [a.as_u16(), b.as_u16()];
    both.sort_unstable();
    assert_eq!(both, [200, 409]);
}

/// Other people save, sign in and send forms while a large import runs. All
/// of it works, and nobody waits for more than a few batches of the import.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn others_get_their_turn_while_an_import_runs() {
    const POSTS: usize = 700;
    let dir = tempfile::tempdir().unwrap();
    let app = App::on_disk(dir.path(), |config| {
        config.import_test_allow_loopback = true
    })
    .await;
    let owner = app.person("ada", "owner").await;
    let page = app.page("mine").await;
    let form = json!({ "title": "Contact", "fields": [{ "label": "Text", "kind": "text", "required": false }] });
    let form = owner.post("/sites/s/forms", form).await.expect(201).json();
    let form = format!("/forms/{}", form["id"].as_str().unwrap());
    let export = many(POSTS);
    let id = upload(&app, &owner, "old.xml", export.as_bytes()).await;
    let run = format!("/imports/{id}/run");
    owner.post(&run, Value::Null).await.expect(200);

    let done = AtomicBool::new(false);
    let settled = || {
        count(
            &app,
            "SELECT count(*) FROM import_entries WHERE state = 'done'",
        )
    };
    let others = async {
        let (mut rounds, mut most) = (0, 0);
        // Nobody may ask much more often than this.
        while !done.load(Ordering::SeqCst) && rounds < 100 {
            let title = json!({ "title": format!("Mine {rounds}") });
            let path = format!("/pages/{page}");
            let guest = format!("guest{rounds}");
            let (saved, sent, session) = tokio::join!(
                async {
                    let before = settled().await;
                    let saved = owner.patch(&path, title).await;
                    (saved, settled().await - before)
                },
                app.submit(&form, "field0=hello&_gotcha="),
                crate::auth::test_session(&app.pool, &guest, "viewer"),
            );
            saved.0.expect(200);
            // One address may send only so many forms.
            let is_sent = sent.is_success() || sent.is_redirection();
            assert!(is_sent || (rounds > 2 && sent == 429), "{sent}");
            assert!(!session.is_empty());
            most = most.max(saved.1);
            rounds += 1;
        }
        (rounds, most)
    };
    let import = async {
        work(&app).await;
        done.store(true, Ordering::SeqCst);
    };
    let ((rounds, most), ()) = tokio::join!(others, import);
    assert_eq!(show(&owner, &id).await["state"], "done");
    assert!(rounds > 5, "only {rounds} rounds");
    assert!(most <= 75, "{most} entries went ahead of one person");
}

/// The file of an import may be gone, for example after a backup was put back.
#[tokio::test]
async fn an_import_without_its_file_does_not_offer_to_start() {
    let (app, old) = (app().await, Old::start().await);
    let owner = app.person("ada", "owner").await;
    let id = upload(&app, &owner, "oak.xml", &old.export()).await;
    assert_eq!(show(&owner, &id).await["can"]["run"], true);
    std::fs::remove_file(super::folder(&app.state, &id).join(SOURCE)).unwrap();
    let job = show(&owner, &id).await;
    assert_eq!(
        (&job["state"], &job["can"]["run"]),
        (&json!("review"), &json!(false))
    );
    let run = format!("/imports/{id}/run");
    let refused = owner.post(&run, Value::Null).await;
    assert!(refused.status.is_client_error(), "{}", refused.text);
}

const LIVE: &str = "SELECT count(*) FROM items WHERE published_at IS NOT NULL";

/// Let the import work until `ready`, then do something, and wait for its end.
async fn interrupt(app: &App, ready: impl Fn(i64) -> bool, then: impl AsyncFnOnce()) {
    let state = app.state.clone();
    let at_work = tokio::spawn(async move {
        let states = [State::Running, State::Undoing];
        while super::step(&state, &states).await.unwrap() {}
    });
    while !ready(count(app, LIVE).await) {
        assert!(!at_work.is_finished(), "too late");
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    then().await;
    at_work.await.unwrap();
}

/// Whatever an import or its undo has done when it ends too soon, visitors see
/// that, and one rebuild is enough for it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_site_follows_an_import_that_ends_too_soon() {
    const POSTS: i64 = 600;
    let dir = tempfile::tempdir().unwrap();
    let app = App::on_disk(dir.path(), |_| {}).await;
    let owner = app.person("ada", "owner").await;
    let id = upload(&app, &owner, "old.xml", many(POSTS as usize).as_bytes()).await;
    let go_on = async |what: &str| {
        let path = format!("/imports/{id}/{what}");
        owner.post(&path, json!({})).await
    };
    let cancel = async || {
        let job = go_on("cancel").await.expect(200).json();
        assert_eq!(job["state"], "cancelled");
    };
    let in_step = async |from: u64, live: std::ops::Range<i64>| {
        app.rebuilt(from).await;
        assert_eq!(app.state.rebuild.asked(), from + 1);
        app.same_as_a_full_build().await;
        assert!(live.contains(&count(&app, LIVE).await));
    };

    // Cancelled while it publishes.
    let builds = app.state.rebuild.asked();
    go_on("run").await.expect(200);
    interrupt(&app, |live| live > 50, cancel).await;
    in_step(builds, 51..POSTS).await;

    // Failed while it publishes.
    let builds = app.state.rebuild.asked();
    let stop = "CREATE TRIGGER stop BEFORE UPDATE OF published_at ON items
         WHEN (SELECT count(*) FROM items WHERE published_at IS NOT NULL) >= 400
         BEGIN SELECT RAISE(ABORT, 'the disk is full'); END";
    sqlx::query(stop).execute(&app.pool).await.unwrap();
    go_on("resume").await.expect(200);
    work(&app).await;
    assert_eq!(show(&owner, &id).await["state"], "failed");
    in_step(builds, 300..401).await;
    let on = sqlx::query("DROP TRIGGER stop");
    on.execute(&app.pool).await.unwrap();

    // Carried out.
    let builds = app.state.rebuild.asked();
    go_on("resume").await.expect(200);
    work(&app).await;
    assert_eq!(show(&owner, &id).await["state"], "done");
    in_step(builds, POSTS..POSTS + 1).await;

    // Cancelled while it is taken back.
    let builds = app.state.rebuild.asked();
    go_on("undo").await.expect(200);
    interrupt(&app, |live| live < POSTS - 50, cancel).await;
    in_step(builds, 1..POSTS - 50).await;

    let builds = app.state.rebuild.asked();
    go_on("resume").await.expect(200);
    work(&app).await;
    assert_eq!(show(&owner, &id).await["state"], "undone");
    in_step(builds, 0..1).await;
}

/// Drafts of an import that somebody published by hand are not taken back
/// before somebody has taken them off the site.
#[tokio::test]
async fn what_was_published_by_hand_is_taken_off_the_site_first() {
    let app = app().await;
    let owner = app.person("ada", "owner").await;
    let mut id = String::new();
    // The second import brings posts only: what they are in is there already.
    for posts in [1, 3] {
        id = upload(&app, &owner, "old.xml", many(posts).as_bytes()).await;
        choose(&owner, &id, |c| c["publish"] = json!("drafts")).await;
        go(&app, &owner, &id).await;
    }
    let post: String = sqlx::query_scalar("SELECT id FROM items WHERE slug = 'p2'")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    let publish = format!("/items/{post}/publish");
    owner.post(&publish, Value::Null).await.expect(200);
    assert_eq!(count(&app, LIVE).await, 1);
    let undo = format!("/imports/{id}/undo");
    owner.post(&undo, Value::Null).await.expect(409);
    // Off the site again, it is as the import made it.
    let down = format!("/items/{post}/unpublish");
    owner.post(&down, Value::Null).await.expect(200);
    owner.post(&undo, Value::Null).await.expect(200);
    work(&app).await;
    assert_eq!(show(&owner, &id).await["state"], "undone");
    assert_eq!(count(&app, LIVE).await, 0);
    app.same_as_a_full_build().await;
}
