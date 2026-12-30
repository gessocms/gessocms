//! Incremental publishing: always the same bytes as a full build, and only
//! the pages that changed.

use super::*;
use crate::publish::build::publish_in_steps;
use crate::publish::steps::Steps;
use gesso_core::content::ItemStatus;
use serde_json::Value;

pub(super) struct Env {
    pub pool: SqlitePool,
    pub f: fixture::Fixture,
    pub tmp: tempfile::TempDir,
    pub media_dir: PathBuf,
    full_builds: usize,
    /// Publish as a running server does, which knows what is in the folder.
    pub trusted: bool,
    /// How many publishes looked at a part of the site only.
    pub short: usize,
}

const PAGES: usize = 80;

fn empty_folder(dir: &Path) -> Option<PathBuf> {
    let entries: Vec<_> = fs::read_dir(dir).unwrap().map(Result::unwrap).collect();
    if entries.is_empty() {
        return Some(dir.to_owned());
    }
    let folders = entries.iter().map(|entry| entry.path());
    let mut folders = folders.filter(|path| path.is_dir());
    folders.find_map(|path| empty_folder(&path))
}

impl Env {
    async fn new() -> Self {
        Self::with(PAGES).await
    }

    pub(super) async fn with(pages: usize) -> Self {
        let pool = pool().await;
        let f = fixture::seed(&pool).await;
        let tmp = tempfile::tempdir().unwrap();
        let media_dir = tmp.path().join("data/media");
        media(&pool, &media_dir, &"a".repeat(64), "First").await;
        media(&pool, &media_dir, &"b".repeat(64), "Second").await;
        // Enough pages to be rendered on several threads.
        for n in 0..pages {
            let id = fixture::page(&pool, &f.site_id, &format!("page-{n}"), "Page", tree(n)).await;
            published::publish_page(&pool, &id).await.unwrap();
        }
        Self {
            pool,
            f,
            tmp,
            media_dir,
            full_builds: 0,
            trusted: false,
            short: 0,
        }
    }

    pub(super) fn live(&self) -> PathBuf {
        self.tmp.path().join("live")
    }

    pub(super) async fn publish(&self, out: &Path, incremental: bool) -> PublishReport {
        let data = self.tmp.path().join("data");
        let mut req = request(out, &data);
        req.base_url = None;
        req.media_dir = Some(self.media_dir.clone());
        req.incremental = incremental;
        if self.trusted && incremental {
            let steps = Steps {
                trusted: true,
                ..Steps::default()
            };
            // On the heap: a test with many of them has little stack.
            let done = Box::pin(publish_in_steps(&self.pool, req, steps)).await;
            return done.unwrap().report;
        }
        Box::pin(publish_site(&self.pool, req)).await.unwrap()
    }

    /// Publish incrementally, then build the same site from nothing and
    /// compare every byte. Returns how many pages were rendered.
    pub(super) async fn check(&mut self, what: &str) -> PublishReport {
        crate::testkit::nothing_astray(&self.pool).await;
        let report = self.publish(&self.live(), true).await;
        self.full_builds += 1;
        let fresh = self.tmp.path().join(format!("full-{}", self.full_builds));
        let full = self.publish(&fresh, false).await;
        assert_eq!(all_files(&self.live()), all_files(&fresh), "{what}");
        assert_eq!(empty_folder(&self.live()), None, "{what}");
        for file in all_files(&fresh) {
            assert!(
                fs::read(self.live().join(&file)).unwrap() == fs::read(fresh.join(&file)).unwrap(),
                "{what}: {file} differs from a full build"
            );
        }
        assert_eq!(report.pages, full.pages, "{what}");
        if self.trusted && report.files.is_empty() {
            self.short += 1;
            if self.short.is_multiple_of(5) {
                self.is_whole(what).await;
            }
        } else {
            assert_eq!(report.files, full.files, "{what}");
        }
        assert_eq!(full.rendered, full.pages);
        report
    }

    /// A look at everything finds nothing to do, so what a small publish
    /// remembered is right as well.
    pub(super) async fn is_whole(&mut self, what: &str) {
        let trusted = std::mem::take(&mut self.trusted);
        let again = self.publish(&self.live(), true).await;
        assert_eq!((again.rendered, again.changed), (0, false), "{what}");
        assert!(!again.files.is_empty());
        self.trusted = trusted;
    }

    pub(super) async fn sql(&self, sql: &'static str, id: &str) {
        let done = sqlx::query(sql).bind(id).execute(&self.pool).await.unwrap();
        assert!(done.rows_affected() > 0, "{sql}");
    }
}

fn tree(n: usize) -> Value {
    let image = if n.is_multiple_of(2) { "a" } else { "b" }.repeat(64);
    json!({ "id": "root", "kind": "page", "children": [
        { "id": "t", "kind": "text", "props": { "text": format!("Text {n}. ").repeat(90) } },
        { "id": "i", "kind": "image", "props": { "src": format!("/media/{image}.jpg") } }
    ]})
}

#[tokio::test]
async fn every_kind_of_change_gives_the_bytes_of_a_full_build() {
    let mut env = Env::new().await;
    let all = PAGES + 2;
    let first = env.check("first publish").await;
    assert_eq!((first.rendered, first.changed), (all, true));

    let same = env.check("nothing changed").await;
    assert_eq!((same.rendered, same.changed), (0, false));

    // The draft of "about" becomes its published version.
    published::publish_page(&env.pool, &env.f.about_id)
        .await
        .unwrap();
    assert_eq!(env.check("one page edited").await.rendered, 1);
    published::publish_page(&env.pool, &env.f.about_id)
        .await
        .unwrap();
    assert!(!env.check("published again without edits").await.changed);

    // Only the home page lists posts.
    let posts = gesso_db::collections::list(&env.pool, &env.f.site_id)
        .await
        .unwrap()
        .remove(0);
    fixture::item(&env.pool, &posts.id, "new", "New", 9, ItemStatus::Published).await;
    assert_eq!(env.check("item published").await.rendered, 1);
    let home = fs::read_to_string(env.live().join("index.html")).unwrap();
    assert!(home.contains("New"));

    fixture::item(&env.pool, &posts.id, "wip", "Wip", 9, ItemStatus::Draft).await;
    assert!(!env.check("draft item").await.changed);

    env.sql(
        "UPDATE media SET alt = 'Another description' WHERE id = ?",
        &"a".repeat(64),
    )
    .await;
    assert_eq!(env.check("image description").await.rendered, PAGES / 2);

    // A new file in the library, as when a WebP version is added later.
    let shard = env.media_dir.join("bb");
    fs::write(shard.join(format!("{}.webp", "b".repeat(64))), b"webp").unwrap();
    assert_eq!(env.check("image version added").await.rendered, PAGES / 2);

    env.sql(
        "UPDATE pages SET slug = 'team' WHERE id = ?",
        &env.f.about_id.clone(),
    )
    .await;
    published::publish_page(&env.pool, &env.f.about_id)
        .await
        .unwrap();
    assert_eq!(env.check("page renamed").await.rendered, 1);
    assert!(env.live().join("about/index.html").is_file(), "old address");
    // Hosts that send copies unasked would keep showing the old page.
    assert!(!env.live().join("about/index.html.br").exists());

    env.sql(
        "UPDATE sites SET settings_json = '{\"lang\":\"pt-BR\",\"base_url\":\"https://x.test\"}' WHERE id = ?",
        &env.f.site_id.clone(),
    )
    .await;
    assert_eq!(env.check("site settings").await.rendered, all);

    let config = json!({"wordsPerMinute": 200});
    gesso_db::extensions::install(
        &mut env.pool.acquire().await.unwrap(),
        &env.f.site_id,
        "reading-time",
        config.as_object().unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(env.check("extension installed").await.rendered, all);

    published::unpublish_page(&env.pool, &env.f.about_id)
        .await
        .unwrap();
    let report = env.check("page unpublished").await;
    assert_eq!((report.rendered, report.pages), (0, all - 1));
    assert!(!env.live().join("team").exists());
}

/// A list shows the item a reference points at, so an edit over there counts.
#[tokio::test]
async fn a_page_follows_what_its_items_refer_to() {
    use gesso_core::content::{Collection, Field, FieldType, Item};
    let mut env = Env::new().await;
    let site = env.f.site_id.clone();
    let mut tx = gesso_db::begin_immediate(&env.pool).await.unwrap();
    let field = |collection: &str, key: &str, ty, options: Value| Field {
        id: new_id(),
        collection_id: collection.into(),
        name: key.into(),
        key: key.into(),
        field_type: ty,
        options: serde_json::from_value(options).unwrap(),
        ..Field::default()
    };
    let mut ids = Vec::new();
    for slug in ["people", "films"] {
        let id = new_id();
        let mut fields = vec![field(&id, "title", FieldType::Text, json!({}))];
        if slug == "films" {
            let to = json!({ "collection": "people" });
            fields.push(field(&id, "by", FieldType::Reference, to));
        }
        let collection = Collection {
            id: id.clone(),
            site_id: site.clone(),
            name: slug.into(),
            slug: slug.into(),
            title_field: Some("title".into()),
            ..Collection::default()
        };
        gesso_db::collections::create_with_fields_in(&mut tx, &collection, &fields)
            .await
            .unwrap();
        ids.push(id);
    }
    let item = |collection: &str, slug: &str, data: Value| Item {
        id: new_id(),
        collection_id: collection.into(),
        slug: slug.into(),
        data: data.as_object().unwrap().clone(),
        status: ItemStatus::Published,
        ..Item::default()
    };
    let ann = item(&ids[0], "ann", json!({ "title": "Ann" }));
    let ann = gesso_db::items::create_in(&mut tx, ann).await.unwrap();
    for (slug, by) in [("one", Some(&ann.id)), ("two", None)] {
        let data = json!({ "title": slug, "by": by });
        gesso_db::items::create_in(&mut tx, item(&ids[1], slug, data))
            .await
            .unwrap();
    }
    tx.commit().await.unwrap();
    let list = json!({ "id": "root", "kind": "page", "children": [
        { "id": "l", "kind": "collection-list",
          "binding": { "collection": "films", "list": { "sort": [{ "field": "$title" }] } },
          "children": [
            { "id": "t", "kind": "heading", "binding": { "collection": "films", "field": "$title" } },
            { "id": "b", "kind": "text", "binding": { "collection": "films", "field": "by.title" } }
        ]}
    ]});
    let page = fixture::page(&env.pool, &site, "work/films", "Films", list).await;
    published::publish_page(&env.pool, &page).await.unwrap();
    env.check("a page below another").await;
    let html = |env: &Env| fs::read_to_string(env.live().join("work/films/index.html")).unwrap();
    assert!(html(&env).contains("Ann"));

    let mut next = ann.clone();
    next.data.insert("title".into(), json!("Anna"));
    let mut tx = gesso_db::begin_immediate(&env.pool).await.unwrap();
    gesso_db::items::update_by(&mut tx, &next, &Default::default())
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert!(!env.check("a draft of the person").await.changed);
    published::publish_item(&env.pool, &ann.id).await.unwrap();
    assert_eq!(env.check("the person is renamed").await.rendered, 1);
    assert!(html(&env).contains("Anna"));

    let mut conn = env.pool.acquire().await.unwrap();
    published::unpublish_in(&mut conn, &gesso_core::content::Target::item(&ann.id))
        .await
        .unwrap();
    drop(conn);
    assert_eq!(env.check("the person is offline").await.rendered, 1);
    assert!(!html(&env).contains("Anna"), "a draft shows nowhere");
}

/// What the server and other hosts are told about the site.
fn host_rules(env: &Env) -> String {
    [".gesso-site.json", "_headers"]
        .map(|file| fs::read_to_string(env.live().join(file)).unwrap())
        .concat()
}

#[tokio::test]
async fn head_and_policy_follow_the_whole_site_not_only_new_pages() {
    let mut env = Env::new().await;
    let all = PAGES + 2;
    env.check("first publish").await;
    assert!(host_rules(&env).contains("frame-src 'none'"));

    let video = json!({ "id": "root", "kind": "page", "children": [
        { "id": "e", "kind": "embed", "props": { "href": "https://vimeo.com/123456789" } },
        { "id": "i", "kind": "image", "props": { "src": "https://images.example.net/a.jpg" } }
    ]});
    let about = env.f.about_id.clone();
    fixture::edit_draft(&env.pool, &about, "Video", video).await;
    published::publish_page(&env.pool, &about).await.unwrap();
    assert_eq!(env.check("video added").await.rendered, 1);
    let policy = "img-src 'self' data: https:; font-src 'self'; connect-src 'self'; frame-src https://player.vimeo.com;";
    assert_eq!(host_rules(&env).matches(policy).count(), 2);

    // The page with the video is taken over from the live site this time.
    let id = fixture::page(&env.pool, &env.f.site_id, "other", "Other", tree(1)).await;
    published::publish_page(&env.pool, &id).await.unwrap();
    assert_eq!(env.check("another page").await.rendered, 1);
    assert_eq!(host_rules(&env).matches(policy).count(), 2);
    let all = all + 1;

    let font = "f".repeat(64);
    let dir = env.media_dir.join("fonts");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(format!("{font}.woff2")), "wOF2").unwrap();
    let css = |rules: usize| {
        let rule = format!(
            "@font-face{{font-family:\"Acme\";font-weight:400;src:url(/media/fonts/{font}.woff2) format(\"woff2\")}}"
        );
        rule.repeat(rules)
    };
    for (rules, linked) in [(1, false), (60, true)] {
        let sheet = rules.to_string().repeat(64)[..64].to_owned();
        fs::write(dir.join(format!("{sheet}.css")), css(rules)).unwrap();
        let doc = json!({ "revision": 1, "components": [], "links": [], "theme": null,
            "webfont_url": "https://fonts.googleapis.com/css2?family=Acme",
            "webfont": { "css": sheet, "files": 1, "bytes": 4 } });
        sqlx::query(
            "INSERT INTO site_appearance (site_id, revision, document) VALUES (?1, 1, ?2)
             ON CONFLICT DO UPDATE SET document = ?2",
        )
        .bind(&env.f.site_id)
        .bind(doc.to_string())
        .execute(&env.pool)
        .await
        .unwrap();
        assert_eq!(env.check("font stored").await.rendered, all);
        assert!(!host_rules(&env).contains("googleapis"));
        assert!(env
            .live()
            .join(format!("media/fonts/{font}.woff2"))
            .is_file());
        let sheet = env.live().join(format!("media/fonts/{sheet}.css"));
        assert_eq!(sheet.is_file(), linked);
        assert_eq!(sheet.with_extension("css.br").is_file(), linked);
    }

    env.sql(
        "INSERT INTO metric_sites (site_id) VALUES (?)",
        &env.f.site_id.clone(),
    )
    .await;
    assert_eq!(env.check("page views on").await.rendered, all);
    assert!(host_rules(&env).contains("script-src 'self'"));
    env.sql(
        "UPDATE site_appearance SET document = json_set(document, '$.analytics',
            json('[{\"provider\":\"plausible\",\"id\":\"acme.test\"}]')) WHERE site_id = ?",
        &env.f.site_id.clone(),
    )
    .await;
    assert_eq!(env.check("analytics added").await.rendered, all);
    assert!(host_rules(&env).contains("https://plausible.io"));

    published::unpublish_page(&env.pool, &about).await.unwrap();
    assert_eq!(env.check("video gone").await.rendered, 0);
    assert!(host_rules(&env).contains("frame-src 'none'"));
}

/// A film in an article plays: the frame, its styles and the policy that lets
/// it load arrive together, and leave together.
#[tokio::test]
async fn the_policy_follows_embeds_in_rich_text() {
    let film = |url: &str| format!("<p>Watch</p><figure data-embed=\"{url}\"></figure>");
    let frames = |env: &Env| {
        let rules = host_rules(env);
        let all = rules.split("frame-src ").skip(1);
        let mut all: Vec<String> = all.map(|s| s.split(';').next().unwrap().into()).collect();
        // The server and other hosts are told the same.
        assert!(all.len() > 1 && all.iter().all(|s| *s == all[0]), "{all:?}");
        all.remove(0)
    };
    let mut env = Env::new().await;
    let posts = gesso_db::collections::list(&env.pool, &env.f.site_id)
        .await
        .unwrap()
        .remove(0);
    let list = json!({ "id": "root", "kind": "page", "children": [
        { "id": "l", "kind": "collection-list",
          "binding": { "collection": posts.slug, "field": "title" }, "children": [
            { "id": "b", "kind": "text", "binding": { "collection": posts.slug, "field": "body" } }
        ]}
    ]});
    let blog = fixture::page(&env.pool, &env.f.site_id, "blog", "Blog", list).await;
    published::publish_page(&env.pool, &blog).await.unwrap();
    env.check("first publish").await;
    assert_eq!(frames(&env), "'none'");

    fixture::item(&env.pool, &posts.id, "film", "Film", 9, ItemStatus::Draft).await;
    let youtube = film("https://youtu.be/dQw4w9WgXcQ");
    let film_id: String = sqlx::query_scalar(
        "UPDATE items SET data_json = json_set(data_json, '$.body', ?) WHERE slug = 'film'
         RETURNING id",
    )
    .bind(&youtube)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert!(!env.check("a draft with a film").await.changed);
    published::publish_item(&env.pool, &film_id).await.unwrap();
    env.check("the film is published").await;
    assert_eq!(frames(&env), "https://www.youtube-nocookie.com");
    let html = fs::read_to_string(env.live().join("blog/index.html")).unwrap();
    assert!(html.contains("<iframe src=\"https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ\""));
    assert!(html.contains(":where(.gesso-embed)"));

    // Rich text of the page itself. The list is taken over as it is.
    let block = json!({ "id": "root", "kind": "page", "children": [
        { "id": "r", "kind": "rich-text", "props": { "text": film("https://vimeo.com/123456789") } }
    ]});
    let about = env.f.about_id.clone();
    fixture::edit_draft(&env.pool, &about, "Video", block).await;
    published::publish_page(&env.pool, &about).await.unwrap();
    assert_eq!(env.check("a film on a page").await.rendered, 1);
    let both = "https://player.vimeo.com https://www.youtube-nocookie.com";
    assert_eq!(frames(&env), both);

    env.sql("DELETE FROM items WHERE slug = ?", "film").await;
    env.check("the article is gone").await;
    assert_eq!(frames(&env), "https://player.vimeo.com");
}

#[cfg(unix)]
#[tokio::test]
async fn compressed_copies_are_made_once_and_again_when_damaged() {
    use std::os::unix::fs::MetadataExt;
    let mut env = Env::new().await;
    env.check("first publish").await;
    let copies: Vec<String> = all_files(&env.live())
        .into_iter()
        .filter(|name| is_copy(name))
        .collect();
    assert!(copies.len() >= 2 * PAGES, "{}", copies.len());
    assert!(copies.iter().all(|name| !name.starts_with('.')));
    let inode = |name: &str| {
        fs::metadata(env.tmp.path().join("live").join(name))
            .unwrap()
            .ino()
    };
    let before: Vec<u64> = copies.iter().map(|name| inode(name)).collect();

    let about = env.f.about_id.clone();
    for n in 0..3 {
        fixture::edit_draft(&env.pool, &about, "About", tree(1000 + n)).await;
        published::publish_page(&env.pool, &about).await.unwrap();
        env.publish(&env.live(), true).await;
    }
    for (name, before) in copies.iter().zip(before) {
        // The home page and sitemap name the page or its date.
        if name.starts_with("page-") {
            assert_eq!(inode(name), before, "{name} was compressed again");
        }
    }

    env.check("after edits").await;
    fs::write(env.live().join("page-3/index.html.gz"), "damaged").unwrap();
    fs::remove_file(env.live().join("page-4/index.html.br")).unwrap();
    assert_eq!(env.check("copies damaged").await.rendered, 0);
}

/// A site that moved here can have thousands of old addresses, each a file.
#[cfg(unix)]
#[tokio::test]
async fn files_of_old_addresses_stay_in_place_until_they_change() {
    use std::os::unix::fs::MetadataExt;
    let mut env = Env::with(6).await;
    let id = |n: usize| format!("page-{n}");
    let rename = async |env: &Env, from: &str, to: &str| {
        let page: String = sqlx::query_scalar("SELECT id FROM pages WHERE slug = ?")
            .bind(from)
            .fetch_one(&env.pool)
            .await
            .unwrap();
        sqlx::query("UPDATE pages SET slug = ? WHERE id = ?")
            .bind(to)
            .bind(&page)
            .execute(&env.pool)
            .await
            .unwrap();
        published::publish_page(&env.pool, &page).await.unwrap();
        page
    };
    env.check("first").await;
    for n in 1..4 {
        rename(&env, &id(n), &format!("moved/{n}")).await;
    }
    env.check("three have moved").await;
    let files = ["page-1/index.html", "page-3/index.html", "robots.txt"];
    let inodes = |env: &Env| {
        let of = |file: &str| fs::metadata(env.live().join(file)).unwrap().ino();
        files.map(of)
    };
    let before = inodes(&env);
    for round in 0..3 {
        rename(&env, &id(5), &id(5)).await;
        env.sql(
            "UPDATE pages SET published_title = published_title || '!' WHERE slug = ?",
            &id(5),
        )
        .await;
        assert_eq!(env.check("another page is edited").await.rendered, 1);
        assert_eq!(inodes(&env), before, "round {round}");
    }

    // A page takes an old address, and another one is gone for good.
    rename(&env, "moved/1", "page-1").await;
    env.check("one is back").await;
    let gone = rename(&env, "moved/2", "moved/2").await;
    published::unpublish_page(&env.pool, &gone).await.unwrap();
    env.check("one is taken off").await;
    assert!(!env.live().join("page-2").exists());
    rename(&env, "page-1", "moved/1").await;
    env.check("and it moves again").await;
}

#[tokio::test]
async fn a_changed_live_folder_or_lost_cache_is_repaired() {
    let mut env = Env::new().await;
    env.check("first publish").await;

    let page = env.live().join("page-3/index.html");
    fs::write(&page, "edited by hand").unwrap();
    assert_eq!(env.check("page edited on disk").await.rendered, 1);
    fs::remove_file(&page).unwrap();
    assert_eq!(env.check("page removed on disk").await.rendered, 1);
    fs::remove_file(env.live().join("404.html")).unwrap();
    assert_eq!(env.check("404 removed on disk").await.rendered, 0);
    let image = env.live().join(format!("media/{}.jpg", "a".repeat(64)));
    fs::write(&image, "damaged image").unwrap();
    assert_eq!(env.check("image damaged on disk").await.rendered, 0);

    let cache = out_dir::cache_file(&env.live()).unwrap();
    assert!(cache.is_file());
    let old = fs::read(&cache).unwrap();
    fs::remove_file(&cache).unwrap();
    assert_eq!(env.check("cache lost").await.rendered, PAGES + 2);
    fs::write(&cache, "{").unwrap();
    assert_eq!(env.check("cache damaged").await.rendered, PAGES + 2);

    // A backup of an older data folder: the cache describes another build.
    published::publish_page(&env.pool, &env.f.about_id)
        .await
        .unwrap();
    env.check("newer build").await;
    fs::write(&cache, old).unwrap();
    assert_eq!(
        env.check("cache of an older build").await.rendered,
        PAGES + 2
    );
}

#[cfg(unix)]
#[tokio::test]
async fn foreign_files_in_the_live_folder_do_not_survive_or_redirect_writes() {
    let mut env = Env::new().await;
    env.check("first publish").await;
    let outside = env.tmp.path().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("index.html"), "keep").unwrap();
    for title in ["One", "Two", "Three"] {
        // Links and files put into the live folder come back as the spare one.
        fs::write(env.live().join("notes.txt"), title).unwrap();
        fs::create_dir(env.live().join("empty")).unwrap();
        fs::remove_dir_all(env.live().join("page-5")).unwrap();
        std::os::unix::fs::symlink(&outside, env.live().join("page-5")).unwrap();
        fixture::edit_draft(&env.pool, &env.f.about_id, title, tree(1)).await;
        published::publish_page(&env.pool, &env.f.about_id)
            .await
            .unwrap();
        env.check(title).await;
        assert_eq!(files(&outside), ["index.html"]);
        assert_eq!(fs::read(outside.join("index.html")).unwrap(), b"keep");
        assert!(!env.live().join("empty").exists());
    }
}

#[cfg(unix)]
#[tokio::test]
async fn published_images_never_share_storage_with_the_library() {
    use std::os::unix::fs::MetadataExt;
    let mut env = Env::new().await;
    env.check("first publish").await;
    published::publish_page(&env.pool, &env.f.about_id)
        .await
        .unwrap();
    env.check("second publish").await;
    let name = format!("{}.jpg", "a".repeat(64));
    let library = fs::metadata(env.media_dir.join("aa").join(&name)).unwrap();
    let live = fs::metadata(env.live().join("media").join(&name)).unwrap();
    assert_ne!(library.ino(), live.ino());
    assert_eq!(library.nlink(), 1);
}

#[tokio::test]
async fn webp_is_offered_only_when_the_full_size_has_it() {
    let env = Env::new().await;
    let shard = env.media_dir.join("aa");
    let image = "a".repeat(64);
    let page = || fs::read_to_string(env.live().join("page-0/index.html")).unwrap();

    fs::write(shard.join(format!("{image}-480.webp")), b"webp").unwrap();
    env.publish(&env.live(), true).await;
    assert!(page().contains("srcset"));
    assert!(
        !page().contains("webp"),
        "a 480 px copy would be shown enlarged"
    );

    fs::write(shard.join(format!("{image}.webp")), b"webp").unwrap();
    env.publish(&env.live(), true).await;
    let set = format!("/media/{image}-480.webp 480w,/media/{image}.webp 1200w");
    assert!(page().contains(&set), "{}", page());
}

#[tokio::test]
async fn header_footer_and_the_missing_page_follow_the_theme_menu_and_language() {
    let mut env = Env::new().await;
    let doc = json!({ "revision": 1, "look": 1, "components": [],
        "theme": { "font": "georgia", "ink": "#20304a", "paper": "#fdfaf3", "accent": "#9a3412" },
        "header": { "line": true, "button": { "label": "Visit", "href": "/visit" } },
        "footer": { "text": "Lisbon", "menu": true },
        "links": [
            { "label": "About", "href": "/about" },
            { "label": "Guide", "href": "/guide#start" },
            { "label": "Map", "href": "/about#map", "depth": 1 },
        ] });
    sqlx::query("INSERT INTO site_appearance (site_id, revision, document) VALUES (?, 1, ?)")
        .bind(&env.f.site_id)
        .bind(doc.to_string())
        .execute(&env.pool)
        .await
        .unwrap();
    for slug in ["guide", "visit"] {
        fixture::page(&env.pool, &env.f.site_id, slug, slug, tree(1)).await;
    }
    env.check("menu added").await;
    let read = |env: &Env, file: &str| fs::read_to_string(env.live().join(file)).unwrap();

    let about = read(&env, "about/index.html");
    assert!(about.contains("<a class=\"site-name\" href=\"/\">Acme</a>"));
    assert!(about.contains("<a href=\"/about\" aria-current=\"page\">About</a>"));
    assert!(about.contains("--site-accent:#9a3412"));
    // Links to drafts wait for the page, and what is under them does not.
    assert!(!about.contains("/guide") && !about.contains("/visit"));
    assert!(about.contains("<li><a href=\"/about#map\">Map</a></li>"));

    let missing = read(&env, "404.html");
    assert!(missing.contains("<title>Page not found</title>"));
    assert!(missing.contains("Georgia") && missing.contains("html{background:#fdfaf3}"));
    assert!(missing.contains("site-header") && missing.contains("site-footer"));

    env.sql(
        "UPDATE sites SET settings_json = '{\"lang\":\"pt-BR\"}' WHERE id = ?",
        &env.f.site_id.clone(),
    )
    .await;
    let guide: String = sqlx::query_scalar("SELECT id FROM pages WHERE slug = 'guide'")
        .fetch_one(&env.pool)
        .await
        .unwrap();
    published::publish_page(&env.pool, &guide).await.unwrap();
    env.check("guide published, in Portuguese").await;
    let missing = read(&env, "404.html");
    assert!(missing.contains("<html lang=\"pt-BR\">") && missing.contains("Página não encontrada"));
    let about = read(&env, "about/index.html");
    assert!(about.contains("<a href=\"/guide#start\">Guide</a><ul>"));
}

#[tokio::test]
async fn a_site_that_outgrows_its_limit_is_not_published() {
    let env = Env::new().await;
    env.publish(&env.live(), true).await;
    let size = |dir: &Path| -> u64 {
        let files = all_files(dir).into_iter();
        files
            .map(|f| fs::metadata(dir.join(f)).unwrap().len())
            .sum()
    };
    let (before, now) = (all_files(&env.live()), size(&env.live()));
    let limited = |max_bytes: u64, incremental: bool| {
        let (env, live) = (&env, env.live());
        async move {
            let data = env.tmp.path().join("data");
            let mut req = request(&live, &data);
            req.base_url = None;
            req.media_dir = Some(env.media_dir.clone());
            req.incremental = incremental;
            req.max_bytes = Some(max_bytes);
            publish_site(&env.pool, req).await
        }
    };
    limited(now, false).await.unwrap();
    assert!(limited(now - 1, false).await.is_err(), "every byte counts");
    let id = fixture::page(&env.pool, &env.f.site_id, "more", "More", tree(1)).await;
    published::publish_page(&env.pool, &id).await.unwrap();
    // Pages that are linked from the live site count as well.
    for incremental in [true, false] {
        let refused = limited(now, incremental).await.unwrap_err();
        assert!(matches!(refused, PublishError::TooLarge(_)), "{refused}");
        assert_eq!(all_files(&env.live()), before, "the live site stays");
    }
    limited(now + 100_000, true).await.unwrap();
    assert!(env.live().join("more/index.html").is_file());
}
