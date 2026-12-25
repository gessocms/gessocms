//! Nobody can change anything: neither does an import that runs already.

use super::*;

async fn close(owner: &Person, yes: bool) {
    let flags = json!({ "readOnly": yes, "offline": false });
    owner.put("/switch", flags).await.expect(200);
}

/// The loops of the server, until the test is over.
fn server(app: &App) -> tokio::task::AbortHandle {
    tokio::spawn(super::super::run(app.state.clone())).abort_handle()
}

/// Wait until there are more or fewer than `at` of these.
async fn until(app: &App, sql: &'static str, reached: impl Fn(i64) -> bool) {
    for _ in 0..3000 {
        if reached(count(app, sql).await) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("nothing happened: {sql}");
}

/// What `sql` counts once the server is closed, and that it stays there.
async fn stands_still(app: &App, sql: &'static str) -> i64 {
    let then = count(app, sql).await;
    tokio::time::sleep(Duration::from_millis(1200)).await;
    assert_eq!(count(app, sql).await, then, "{sql}");
    then
}

const POSTS: &str = "SELECT count(*) FROM items";

#[tokio::test]
async fn an_import_and_its_undo_wait_while_nobody_can_change_anything() {
    let dir = tempfile::tempdir().unwrap();
    let app = App::on_disk(dir.path(), |_| {}).await;
    let owner = app.person("ada", "owner").await;
    let id = upload(&app, &owner, "long.xml", many(1500).as_bytes()).await;
    let run = format!("/imports/{id}/run");
    owner.post(&run, Value::Null).await.expect(200);
    let loops = server(&app);
    until(&app, POSTS, |n| n > 50).await;
    close(&owner, true).await;
    let half = stands_still(&app, POSTS).await;
    assert!(half < 1500, "{half}");
    assert_eq!(show(&owner, &id).await["state"], "running");
    close(&owner, false).await;
    until(
        &app,
        "SELECT count(*) FROM import_jobs WHERE state = 'done'",
        |n| n == 1,
    )
    .await;
    assert_eq!(count(&app, POSTS).await, 1500);

    let undo = format!("/imports/{id}/undo");
    owner.post(&undo, Value::Null).await.expect(200);
    until(&app, POSTS, |n| n < 1450).await;
    close(&owner, true).await;
    let half = stands_still(&app, POSTS).await;
    assert!(half > 0, "{half}");
    close(&owner, false).await;
    until(
        &app,
        "SELECT count(*) FROM import_jobs WHERE state = 'undone'",
        |n| n == 1,
    )
    .await;
    assert_eq!(count(&app, POSTS).await, 0);
    loops.abort();
}

/// Posts with a picture each, which the old site still has.
fn pictures(old: &Old, posts: usize) -> String {
    let mut text = many(posts);
    for i in 0..posts {
        let plain = format!("<p>Text {i}</p>");
        let picture = format!(
            "<p><img src=\"{}/wp-content/uploads/{i}.png\"></p>",
            old.url()
        );
        text = text.replace(&plain, &(plain.clone() + &picture));
    }
    let link = format!("<title>Old</title><link>{}</link>", old.url());
    text.replace("<title>Old</title>", &link)
}

#[tokio::test]
async fn the_files_of_an_import_wait_too() {
    const FILES: &str = "SELECT count(*) FROM media";
    let dir = tempfile::tempdir().unwrap();
    let app = App::on_disk(dir.path(), |c| c.import_test_allow_loopback = true).await;
    let old = Old::start().await;
    let owner = app.person("ada", "owner").await;
    let id = upload(&app, &owner, "old.xml", pictures(&old, 300).as_bytes()).await;
    let run = format!("/imports/{id}/run");
    owner.post(&run, Value::Null).await.expect(200);
    let loops = server(&app);
    until(&app, FILES, |n| n > 0).await;
    close(&owner, true).await;
    let some = stands_still(&app, FILES).await;
    assert!(some < 300, "{some}");
    // Those that were on their way have come by now.
    let asked = old.asked.load(Ordering::SeqCst);
    let folder = app.state.media.dir.clone();
    let kept = crate::media::space::size_of(&folder);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(old.asked.load(Ordering::SeqCst), asked);
    assert_eq!(crate::media::space::size_of(&folder), kept);
    close(&owner, false).await;
    until(&app, FILES, |n| n == 300).await;
    loops.abort();
}
