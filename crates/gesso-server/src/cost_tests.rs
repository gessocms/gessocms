//! What a request costs follows from what it shows, not from the size of the
//! site. Counted in steps of SQLite, so it is the same on every machine.

use crate::testkit::{App, Person, Steps, SITE};
use serde_json::json;
use sqlx::AssertSqlSafe;

/// Of everything that grows with a site there are `n`, and most of it is
/// settled. Two things of each kind wait for the owner.
async fn site(n: usize) -> (tempfile::TempDir, App, Steps, Person) {
    let dir = tempfile::tempdir().unwrap();
    let (app, steps) = App::counted(dir.path()).await;
    let owner = app.person("ann", "owner").await;
    let writer = app.person("will", "editor").await;
    let posts = json!({ "name": "Posts", "slug": "posts" });
    let made = owner.post("/sites/s/collections", posts).await.expect(201);
    let posts = made.json()["id"].as_str().unwrap().to_owned();
    let page = app.page("prices").await;
    let (me, other) = (&owner.id, &writer.id);
    let count =
        format!("WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {n})");
    let few = "i <= 2";
    for sql in [
        format!(
            "{count} INSERT INTO items (id, collection_id, slug, data_json, position, created_at, updated_at)
             SELECT printf('item%022d', i), '{posts}', 'p' || i, '{{\"title\":\"T\"}}', i, 1, i
             FROM n"
        ),
        format!(
            "{count} INSERT INTO pages (id, site_id, slug, title, tree_json, updated_at)
             SELECT printf('page%022d', i), '{SITE}', 'page' || i, 'P', p.tree_json, i
             FROM n, pages p WHERE p.id = '{page}'"
        ),
        format!(
            "{count} INSERT INTO comment_threads (id, target_kind, target_id, resolved_at)
             SELECT 'thread' || i, 'item', printf('item%022d', i), iif({few}, NULL, '2026') FROM n"
        ),
        format!(
            "{count} INSERT INTO comment_messages (id, thread_id, author_id, guest_name, body)
             SELECT 'message' || i, 'thread' || i, iif({few}, NULL, '{other}'),
                 iif({few}, 'Gus', NULL), 'Hi' FROM n"
        ),
        format!(
            "{count} INSERT INTO guest_news (user_id, target_id, seen)
             SELECT '{me}', printf('item%022d', i), 0 FROM n WHERE {few}"
        ),
        format!(
            "{count} INSERT INTO approvals (target_kind, target_id, status, revision, submitted_by, note)
             SELECT 'page', printf('page%022d', i), iif({few}, 'in_review', 'approved'), '1', '{other}', ''
             FROM n"
        ),
        format!(
            "{count} INSERT INTO schedules (target_kind, target_id, actor, publish_at, due_at, status, revision)
             SELECT 'page', printf('page%022d', i), '{me}', '2099-01-01T00:00:00.000Z',
                 iif({few}, 4070908800000, 0) + i, iif({few}, 'pending', 'published'), 1 FROM n"
        ),
        format!(
            "{count} INSERT INTO editorial_notifications (id, recipient_id, kind, target_kind,
                 target_id, thread_id, created_at, read_at)
             SELECT 'told' || i, '{me}', 'comment', 'item', printf('item%022d', i), 'thread' || i,
                 strftime('%Y-%m-%dT%H:%M:%fZ', i, 'unixepoch'), iif({few}, NULL, '2026') FROM n"
        ),
    ] {
        sqlx::query(AssertSqlSafe(sql)).execute(&app.pool).await.unwrap();
    }
    (dir, app, steps, owner)
}

#[tokio::test]
async fn what_waits_costs_by_what_there_is_to_show() {
    // The list of news has a hundred entries at most, so both sites fill it.
    let (small, large) = (site(150).await, site(3000).await);
    let mut slow = Vec::new();
    let calendar = format!("/dashboard/calendar?site={SITE}&start=4070908700000&end=4070908900000");
    for path in [
        "/sites/s/desk",
        "/sites/s/home",
        "/sites/s/inbox",
        "/notifications",
        &calendar,
    ] {
        let mut cost = Vec::new();
        for (_, _, steps, owner) in [&small, &large] {
            steps.take();
            let reply = owner.get(path).await.expect(200);
            assert!(
                reply.text.len() > 200,
                "{path} has nothing to show: {}",
                reply.text
            );
            cost.push(steps.take());
        }
        if cost[1] > cost[0] + cost[0] / 5 + 20 {
            slow.push(format!("{path}: {} steps became {}", cost[0], cost[1]));
        }
    }
    assert!(slow.is_empty(), "{slow:#?}");
}
