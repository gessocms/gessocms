//! Incremental publishing: always the same bytes as a full build, and only
//! the pages that changed.

use super::*;
use gesso_core::content::ItemStatus;
use serde_json::Value;

struct Env {
    pool: SqlitePool,
    f: fixture::Fixture,
    tmp: tempfile::TempDir,
    media_dir: PathBuf,
    full_builds: usize,
}

const PAGES: usize = 80;

impl Env {
    async fn new() -> Self {
        let pool = pool().await;
        let f = fixture::seed(&pool).await;
        let tmp = tempfile::tempdir().unwrap();
        let media_dir = tmp.path().join("data/media");
        media(&pool, &media_dir, &"a".repeat(64), "First").await;
        media(&pool, &media_dir, &"b".repeat(64), "Second").await;
        // Enough pages to be rendered on several threads.
        for n in 0..PAGES {
            let id = fixture::page(&pool, &f.site_id, &format!("page-{n}"), "Page", tree(n)).await;
            published::publish_page(&pool, &id).await.unwrap();
        }
        Self {
            pool,
            f,
            tmp,
            media_dir,
            full_builds: 0,
        }
    }

    fn live(&self) -> PathBuf {
        self.tmp.path().join("live")
    }

    async fn publish(&self, out: &Path, incremental: bool) -> PublishReport {
        let data = self.tmp.path().join("data");
        let mut req = request(out, &data);
        req.base_url = None;
        req.media_dir = Some(self.media_dir.clone());
        req.incremental = incremental;
        publish_site(&self.pool, req).await.unwrap()
    }

    /// Publish incrementally, then build the same site from nothing and
    /// compare every byte. Returns how many pages were rendered.
    async fn check(&mut self, what: &str) -> PublishReport {
        let report = self.publish(&self.live(), true).await;
        self.full_builds += 1;
        let fresh = self.tmp.path().join(format!("full-{}", self.full_builds));
        let full = self.publish(&fresh, false).await;
        assert_eq!(files(&self.live()), files(&fresh), "{what}");
        for file in files(&fresh) {
            assert!(
                fs::read(self.live().join(&file)).unwrap() == fs::read(fresh.join(&file)).unwrap(),
                "{what}: {file} differs from a full build"
            );
        }
        assert_eq!(report.files, full.files, "{what}");
        assert_eq!(full.rendered, full.pages);
        report
    }

    async fn sql(&self, sql: &'static str, id: &str) {
        let done = sqlx::query(sql).bind(id).execute(&self.pool).await.unwrap();
        assert!(done.rows_affected() > 0, "{sql}");
    }
}

fn tree(n: usize) -> Value {
    let image = if n.is_multiple_of(2) { "a" } else { "b" }.repeat(64);
    json!({ "id": "root", "kind": "page", "children": [
        { "id": "t", "kind": "text", "props": { "text": format!("Text {n}") } },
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

    env.sql(
        "UPDATE sites SET settings_json = '{\"lang\":\"pt-BR\",\"base_url\":\"https://x.test\"}' WHERE id = ?",
        &env.f.site_id.clone(),
    )
    .await;
    assert_eq!(env.check("site settings").await.rendered, all);

    let config = json!({"wordsPerMinute": 200});
    gesso_db::extensions::install(
        &env.pool,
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
