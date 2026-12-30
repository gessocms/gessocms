//! What a start puts online before the first answer, and what only after it.

use super::items::Blog;
use super::short::{blog, put, unpublish};
use super::*;
use crate::http::AppState;
use crate::publish::{prepare, start};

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
                                                     WHERE i < 65)
                     INSERT INTO live_log (kind, id) SELECT 'item', 'gone-' || i FROM n";
                let many = sqlx::query(many).execute(&off.blog.env.pool).await;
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
