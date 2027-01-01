//! What a start puts online before the first answer, and what only after it.

use super::items::Blog;
use super::short::{blog, put, unpublish};
use super::*;
use crate::http::AppState;
use crate::publish::{owe, prepare, start};
use std::sync::mpsc;

const BY_HAND: &str = "changed by hand";

/// The server is off, and the folder has what it published.
struct Off {
    blog: Blog,
    config: crate::config::Config,
}

impl Off {
    async fn new() -> Self {
        let mut blog = blog(14).await;
        blog.env.trusted = false;
        let mut config = test_config();
        config.data_dir = blog.env.tmp.path().join("data");
        config.public_dir = Some(blog.env.live());
        let off = Self { blog, config };
        let state = off.server();
        prepare(&state).await;
        start(&state).await;
        state.rebuild.idle().await;
        off
    }

    fn server(&self) -> AppState {
        AppState::new(&self.config, self.blog.env.pool.clone())
    }

    async fn post(&self, n: usize) -> String {
        self.blog.id(&self.blog.posts, &format!("post-{n}")).await
    }

    fn file(&self, n: usize) -> String {
        format!("blog/post-{n}/index.html")
    }

    fn change_by_hand(&self, n: usize) {
        fs::write(self.blog.env.live().join(self.file(n)), BY_HAND).unwrap();
    }

    fn is_changed_by_hand(&self, n: usize) -> bool {
        self.blog.read(&self.file(n)) == BY_HAND
    }

    async fn is_a_full_build(&self) {
        let fresh = self.blog.env.tmp.path().join("fresh");
        self.blog.env.publish(&fresh, false).await;
        let live = self.blog.env.live();
        assert_eq!(all_files(&live), all_files(&fresh));
        for file in all_files(&fresh) {
            let same = fs::read(live.join(&file)).unwrap() == fs::read(fresh.join(&file)).unwrap();
            assert!(same, "{file} differs from a full build");
        }
        fs::remove_dir_all(fresh).unwrap();
    }
}

/// Let no rebuild go on after its first step, until this is dropped.
fn hold(state: &AppState) -> mpsc::Sender<()> {
    let gate = state.rebuild.gate.clone();
    let (held, ready) = mpsc::channel();
    let (go_on, wait) = mpsc::channel::<()>();
    std::thread::spawn(move || {
        let _held = gate.lock();
        held.send(()).unwrap();
        let _ = wait.recv();
    });
    ready.recv().unwrap();
    go_on
}

/// The server went down after something was saved and before it was online.
#[tokio::test]
async fn visitors_wait_for_what_changed_and_not_for_the_look() {
    let off = Off::new().await;
    let (edited, gone) = (off.post(1).await, off.post(2).await);
    let title = put("title", json!("After a crash"));
    off.blog.edit(&edited, title, true).await;
    unpublish(&off.blog, &gone).await;
    off.change_by_hand(8);
    fs::remove_file(off.blog.env.live().join(off.file(9))).unwrap();

    let state = off.server();
    prepare(&state).await;
    state.rebuild.idle().await;
    assert!(off.blog.read(&off.file(1)).contains("After a crash"));
    assert!(!off.blog.has(&off.file(2)));
    for file in ["blog/feed.xml", "sitemap.xml", "blog/page/2/index.html"] {
        let text = off.blog.read(file);
        assert!(!text.contains("post-2/"), "{file} leads to what is gone");
    }
    // Nobody looked at the others yet.
    assert!(off.is_changed_by_hand(8) && !off.blog.has(&off.file(9)));
    assert_eq!(state.rebuild.asked(), 1);

    start(&state).await;
    state.rebuild.idle().await;
    off.is_a_full_build().await;
}

/// Everything is compared before the first answer when the changes do not say
/// all, and not once more after it.
#[tokio::test]
async fn visitors_wait_for_the_look_when_the_folder_can_be_another_site() {
    let off = Off::new().await;
    let live = off.blog.env.live();
    for why in ["restored", "cut off", "too much", "design"] {
        let id = off.post(1).await;
        off.blog.edit(&id, put("title", json!(why)), true).await;
        match why {
            "restored" => crate::publish::forget(&off.config).unwrap(),
            "cut off" => out_dir::begin(&live).unwrap(),
            "too much" => {
                let many = "WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n
                                                     WHERE i <= ?)
                     INSERT INTO live_log (kind, id) SELECT 'item', 'gone-' || i FROM n";
                let many = sqlx::query(many).bind(crate::publish::short::MOST_CHANGES as i64);
                let many = many.execute(&off.blog.env.pool).await;
                many.unwrap();
            }
            _ => {
                let site = off.blog.env.f.site_id.clone();
                let renamed = "UPDATE sites SET name = 'Another' WHERE id = ?";
                off.blog.env.sql(renamed, &site).await;
            }
        }
        off.change_by_hand(8);
        let state = off.server();
        prepare(&state).await;
        assert!(off.blog.read(&off.file(1)).contains(why));
        state.rebuild.idle().await;
        assert!(!off.is_changed_by_hand(8), "{why}");
        start(&state).await;
        state.rebuild.idle().await;
        assert_eq!(state.rebuild.asked(), 1, "{why}");
        off.is_a_full_build().await;
    }
}

/// The entries of a collection lose their pages with its address, and nothing
/// else says so.
#[tokio::test]
async fn visitors_wait_for_a_change_of_a_collection() {
    let off = Off::new().await;
    let no_pages = "UPDATE collections SET route = NULL WHERE id = ?";
    off.blog.env.sql(no_pages, &off.blog.posts.id).await;
    let state = off.server();
    prepare(&state).await;
    for n in 0..14 {
        assert!(!off.blog.has(&off.file(n)), "{n}");
    }
    start(&state).await;
    state.rebuild.idle().await;
    assert_eq!(state.rebuild.asked(), 1);
    off.is_a_full_build().await;
}

/// Everything that ended is gone with one rebuild.
#[tokio::test]
async fn what_was_due_is_online_before_the_look() {
    let off = Off::new().await;
    let pool = &off.blog.env.pool;
    let user = "INSERT INTO users (id, name, role, created_at)
         VALUES ('01MAFBXSMBHPK0093D2ET2C9RK', 'Ada', 'owner', 0)";
    sqlx::query(user).execute(pool).await.unwrap();
    for n in [0, 3, 13] {
        let ended = "INSERT INTO end_dates (target_kind, target_id, actor, end_at, due_at, bypass)
             VALUES ('item', ?, '01MAFBXSMBHPK0093D2ET2C9RK', '2024-01-01T00:00:00.000Z',
                     1704067200000, 1)";
        off.blog.env.sql(ended, &off.post(n).await).await;
    }
    off.change_by_hand(8);
    let state = off.server();
    prepare(&state).await;
    for n in [0, 3, 13] {
        assert!(!off.blog.has(&off.file(n)), "{n}");
    }
    state.rebuild.idle().await;
    assert!(off.is_changed_by_hand(8));
    assert_eq!(state.rebuild.asked(), 1);
    start(&state).await;
    state.rebuild.idle().await;
    off.is_a_full_build().await;
}

/// Another publish stops a large one after its first step. What that one found
/// when it looked at the folder is put right all the same.
#[tokio::test]
async fn what_a_look_found_is_not_lost_with_a_newer_publish() {
    for why in ["design", "by hand", "capitals"] {
        let off = Off::new().await;
        let live = off.blog.env.live();
        // A publish was cut off, and a page that it put online is offline since.
        out_dir::begin(&live).unwrap();
        fs::create_dir(live.join("left-over")).unwrap();
        fs::write(live.join("left-over/index.html"), "should be gone").unwrap();
        match why {
            // A build makes them exactly as the last one did.
            "by hand" => (0..14).for_each(|n| off.change_by_hand(n)),
            _ => {
                let site = off.blog.env.f.site_id.clone();
                let renamed = "UPDATE sites SET name = 'Another' WHERE id = ?";
                off.blog.env.sql(renamed, &site).await;
            }
        }
        if why == "capitals" {
            // Some disks take it for the file of the new post, which must not go
            // with it.
            fs::create_dir(live.join("blog/Newcomer")).unwrap();
            fs::write(live.join("blog/Newcomer/index.html"), "should be gone").unwrap();
            let data = json!({ "title": "Newcomer" });
            off.blog.add(&off.blog.posts, "newcomer", data).await;
        }
        let state = off.server();
        let gate = hold(&state);
        assert_eq!(owe(&state).pay().await, "ok");
        assert!(out_dir::is_unfinished(&live), "{why}: no second step");
        let id = off.post(1).await;
        let title = put("title", json!("Somebody else"));
        off.blog.edit(&id, title, true).await;
        let (asked, other) = (state.rebuild.asked(), state.clone());
        let newer = tokio::spawn(async move { owe(&other).pay().await });
        while state.rebuild.asked() == asked {
            tokio::task::yield_now().await;
        }
        drop(gate);
        assert_eq!(newer.await.unwrap(), "ok");
        state.rebuild.idle().await;
        assert!(!off.blog.has("left-over/index.html"), "{why}");
        off.is_a_full_build().await;
    }
}

/// With many pages to make, visitors are answered after the first step. Nobody
/// asks for a look while that one is under way.
#[tokio::test]
async fn a_start_does_not_get_in_the_way_of_its_own_look() {
    let off = Off::new().await;
    let live = off.blog.env.live();
    out_dir::begin(&live).unwrap();
    let site = off.blog.env.f.site_id.clone();
    let renamed = "UPDATE sites SET name = 'Another' WHERE id = ?";
    off.blog.env.sql(renamed, &site).await;
    let state = off.server();
    let gate = hold(&state);
    prepare(&state).await;
    assert!(state.rebuild.is_running());
    let other = state.clone();
    let started = tokio::spawn(async move { start(&other).await });
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
    assert_eq!(state.rebuild.asked(), 1);
    drop(gate);
    started.await.unwrap();
    state.rebuild.idle().await;
    assert_eq!(state.rebuild.asked(), 1);
    off.is_a_full_build().await;
}

/// A page went offline after the last rebuild, and nobody asked for another one.
#[tokio::test]
async fn visitors_wait_for_what_changed_after_a_rebuild() {
    let off = Off::new().await;
    let state = off.server();
    assert_eq!(owe(&state).pay().await, "ok");
    unpublish(&off.blog, &off.post(1).await).await;
    prepare(&state).await;
    assert!(!off.blog.has(&off.file(1)));
}

/// Another host is not sent what somebody put into the folder by hand.
#[tokio::test]
async fn hosts_hear_of_a_change_after_the_look() {
    let off = Off::new().await;
    let pool = &off.blog.env.pool;
    let host = "INSERT INTO deploy_targets (kind, config, auto_deploy, updated_at)
         VALUES ('webhook', '{}', 1, 0)";
    sqlx::query(host).execute(pool).await.unwrap();
    // It has no address, so it fails, but it was tried.
    let tried = async || {
        let status = "SELECT last_status = 'failed' FROM deploy_targets";
        let status = sqlx::query_scalar::<_, Option<bool>>(status);
        status.fetch_one(pool).await.unwrap() == Some(true)
    };
    let title = put("title", json!("After a crash"));
    off.blog.edit(&off.post(1).await, title, true).await;
    let state = off.server();
    prepare(&state).await;
    state.rebuild.idle().await;
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(!tried().await);
    start(&state).await;
    let heard = async {
        while !tried().await {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    };
    let limit = std::time::Duration::from_secs(20);
    tokio::time::timeout(limit, heard).await.unwrap();
}
