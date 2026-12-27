//! A site made by an earlier release opens with everything it had.

use gesso_core::content::{Item, Target};
use gesso_db::sessions::Asked;
use gesso_db::Right;
use gesso_db::{
    approvals, bindings, changes, collections, items, pages, published, redirects, schedules,
    versions,
};
use serde_json::json;
use sqlx::{Connection, SqliteConnection, SqlitePool};
use std::path::PathBuf;

const OLD: &str = include_str!("fixtures/release-ed2ef9e.sql");

const SITE: &str = "01MAFBXSM8Z8RPHQB0YX3WWY50";
const HOME: &str = "01MAFBXSMBHPK0093D2ET2C9RJ";
const TEAM: &str = "01MAFBXSMDEQEKH18JWAQQ30XC";
const NEWS: &str = "01MAFBXSMF3RRWM1PMFEQS51WQ";
const PLAN: &str = "01MAFBXSMGKMJMTN0EVKK9NF96";
const POSTS: &str = "01MAFBXSN0B6MSGHWHMB98G349";
const LIVE: &str = "01MAFBXSNTPBXWFFHSD34WWRXS";
const DRAFT: &str = "01MAFBXSPYXCCT71XS3QWD7SXP";
const ANN: &str = "01MAFBXSN4A5B6NNSB2J259YN2";

struct Db {
    dir: PathBuf,
    url: String,
}

impl Drop for Db {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

async fn old() -> Db {
    let name = format!("gesso-upgrade-{}", gesso_core::content::new_id());
    let dir = std::env::temp_dir().join(name);
    std::fs::create_dir(&dir).unwrap();
    let url = format!("sqlite://{}/gesso.db?mode=rwc", dir.display());
    let mut conn = SqliteConnection::connect(&url).await.unwrap();
    sqlx::raw_sql(OLD).execute(&mut conn).await.unwrap();
    conn.close().await.unwrap();
    Db { dir, url }
}

/// Everything a page of the old site was made of.
const PAGES: &str = "SELECT json_group_array(json_array(id, site_id, slug, title, tree_json,
    seo_json, updated_at, published_slug, published_title, published_tree_json,
    published_seo_json, published_at, deleted_at)) FROM (SELECT * FROM pages ORDER BY id)";

const ITEMS: &str = "SELECT json_group_array(json_array(id, collection_id, slug, data_json,
    status, updated_at)) FROM (SELECT * FROM items ORDER BY id)";

async fn text(pool: &SqlitePool, sql: &'static str) -> String {
    sqlx::query_scalar(sql).fetch_one(pool).await.unwrap()
}

#[tokio::test]
async fn the_release_opens_with_everything_it_had() {
    let db = old().await;
    let before = {
        let mut conn = SqliteConnection::connect(&db.url).await.unwrap();
        let mut out: Vec<String> = Vec::new();
        for sql in [PAGES, ITEMS] {
            out.push(sqlx::query_scalar(sql).fetch_one(&mut conn).await.unwrap());
        }
        out
    };

    let pool = gesso_db::connect(&db.url).await.unwrap();
    assert_eq!(text(&pool, PAGES).await, before[0]);
    assert_eq!(text(&pool, ITEMS).await, before[1]);
    let broken = sqlx::query("PRAGMA foreign_key_check").fetch_all(&pool);
    assert!(broken.await.unwrap().is_empty());

    // Visitors get the same items, in the same order.
    let mut conn = pool.acquire().await.unwrap();
    let live = published::all_items(&mut conn, POSTS).await.unwrap();
    drop(conn);
    let slugs: Vec<_> = live.iter().map(|i| i.slug.as_str()).collect();
    assert_eq!(slugs, ["a-second", "live-one"]);
    assert_eq!(live[1].data["views"], 12);
    let schema = published::site_schema(&pool, SITE).await.unwrap();
    let posts = &schema[1];
    assert_eq!(posts.collection.settings.sort[0].field, "$slug");
    assert_eq!(posts.collection.title_field.as_deref(), Some("title"));
    assert!(posts.collection.settings.public_api && posts.collection.route.is_none());
    let by = posts.field("written_by").unwrap();
    assert_eq!(by.refers_to(), Some("authors"));

    // Items now say where they stand.
    let item = items::get(&pool, LIVE).await.unwrap().unwrap();
    let snapshot = item.live.as_ref().unwrap();
    assert_eq!(snapshot.data, item.data);
    assert!(!item.has_unpublished_edits());
    assert_eq!(snapshot.published_at, item.updated_at);
    assert!(item.created_at > 0 && item.created_at <= item.updated_at);
    let draft = items::get(&pool, DRAFT).await.unwrap().unwrap();
    assert!(draft.live.is_none());

    // Redirect, schedule, approval, comment, version and history are where
    // they were.
    let to = redirects::resolve(&pool, SITE, "about").await.unwrap();
    assert_eq!(to.as_deref(), Some("team"));
    let plan = schedules::status(&pool, &Target::page(PLAN)).await.unwrap();
    assert_eq!(plan.unwrap().1, "pending");
    let home = Target::page(HOME);
    let named = versions::list(&pool, SITE, &home, 10).await.unwrap();
    assert_eq!(named.len(), 1);
    let kept = changes::list(&pool, SITE, &home, None, 10).await.unwrap();
    assert_eq!(kept.len(), 1);
    let threads: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT t.target_kind, t.target_id, m.body FROM comment_threads t
         JOIN comment_messages m ON m.thread_id = t.id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        threads,
        [("page".into(), HOME.into(), "Is this right?".into())]
    );
    let told: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM editorial_notifications WHERE target_kind = 'page'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(told, 3);
}

/// A schedule that had ended before the upgrade does not start again with the
/// next edit.
#[tokio::test]
async fn schedules_that_were_over_stay_over() {
    let db = old().await;
    let mut conn = SqliteConnection::connect(&db.url).await.unwrap();
    sqlx::query("UPDATE page_schedules SET status = 'stale', due_at = 1")
        .execute(&mut conn)
        .await
        .unwrap();
    conn.close().await.unwrap();
    let pool = gesso_db::connect(&db.url).await.unwrap();
    let actor: String = sqlx::query_scalar("SELECT actor FROM schedules")
        .fetch_one(&pool)
        .await
        .unwrap();
    let mut page = pages::get(&pool, PLAN).await.unwrap().unwrap();
    page.title = "Edited after the upgrade".into();
    let by = gesso_db::revisions::Author {
        user: Some(&actor),
        ..Default::default()
    };
    let mut conn = pool.acquire().await.unwrap();
    pages::update_by(&mut conn, &page, &by, Right::Design)
        .await
        .unwrap();
    drop(conn);
    let plan = schedules::status(&pool, &Target::page(PLAN)).await.unwrap();
    assert_eq!(plan.unwrap().1, "stale");
}

/// A backup of an old version has no place for a reason until it is upgraded.
#[tokio::test]
async fn a_schedule_that_a_restore_ended_is_reported_after_the_upgrade() {
    let db = old().await;
    let mut conn = SqliteConnection::connect(&db.url).await.unwrap();
    sqlx::query("UPDATE page_schedules SET status = 'pending', due_at = 1")
        .execute(&mut conn)
        .await
        .unwrap();
    conn.close().await.unwrap();
    gesso_db::open::end_access(&db.dir.join("gesso.db"))
        .await
        .unwrap();
    let pool = gesso_db::connect(&db.url).await.unwrap();
    let ended = schedules::unreported(&pool).await.unwrap();
    assert_eq!(ended.len(), 1);
    assert_eq!(ended[0].status, "stale");
    let why = ended[0].reason.as_deref().unwrap();
    assert!(why.contains("backup was restored"), "{why}");
}

/// What waited to be sent when a backup was made was sent since, or called off.
#[tokio::test]
async fn a_restore_sends_nothing_that_was_waiting() {
    let db = old().await;
    let file = db.dir.join("gesso.db");
    let hook = "INSERT INTO webhooks (id, url, events, nonce, ciphertext, enabled, created_at,
             updated_at)
         VALUES ('hook', 'http://localhost/', '[\"page.published\"]', zeroblob(12), zeroblob(48),
             1, 1, 1)";
    let mut conn = SqliteConnection::connect(&db.url).await.unwrap();
    for sql in [
        hook,
        "INSERT INTO webhook_deliveries (id, webhook_id, event, status, attempts, created_at)
         VALUES ('early', 'hook', 'page.published', 'pending', 0, 1)",
    ] {
        sqlx::query(sql).execute(&mut conn).await.unwrap();
    }
    conn.close().await.unwrap();
    gesso_db::open::end_access(&file).await.unwrap();

    let pool = gesso_db::connect(&db.url).await.unwrap();
    for sql in [
        "INSERT INTO webhook_deliveries
             (id, webhook_id, event, payload, status, attempts, created_at, next_attempt_at)
         VALUES ('late', 'hook', 'page.published', '{}', 'pending', 1, 1, 1)",
        "INSERT INTO mail_outbox
             (site_id, member_id, recipient, subject, body, next_attempt_at, created_at)
         SELECT s.id, u.id, 'a@studio.test', 'Old', '', 1, 1 FROM sites s, users u LIMIT 1",
    ] {
        let done = sqlx::query(sql).execute(&pool).await.unwrap();
        assert_eq!(done.rows_affected(), 1);
    }
    pool.close().await;
    gesso_db::open::end_access(&file).await.unwrap();

    let pool = gesso_db::connect(&db.url).await.unwrap();
    let ended: Vec<(String, String, String)> =
        sqlx::query_as("SELECT id, status, error FROM webhook_deliveries ORDER BY id")
            .fetch_all(&pool)
            .await
            .unwrap();
    let row = |id: &str| (id.into(), "failed".into(), "a backup was restored".into());
    assert_eq!(ended, [row("early"), row("late")]);
    assert_eq!(
        text(&pool, "SELECT CAST(count(*) AS TEXT) FROM mail_outbox").await,
        "0"
    );
}

/// Marks of how far somebody has read are the numbers of messages.
#[tokio::test]
async fn a_message_never_gets_the_number_of_a_deleted_one() {
    let db = old().await;
    let pool = gesso_db::connect(&db.url).await.unwrap();
    let mut numbers = Vec::new();
    for id in ["one", "two"] {
        let number: i64 = sqlx::query_scalar(
            "INSERT INTO comment_messages (id, thread_id, body)
             SELECT ?, id, 'Hello' FROM comment_threads LIMIT 1 RETURNING sequence",
        )
        .bind(id)
        .fetch_one(&pool)
        .await
        .unwrap();
        sqlx::query("DELETE FROM comment_messages WHERE id = ?")
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
        numbers.push(number);
    }
    assert!(numbers[1] > numbers[0], "{numbers:?}");
}

#[tokio::test]
async fn work_goes_on_after_the_upgrade() {
    let db = old().await;
    let pool = gesso_db::connect(&db.url).await.unwrap();

    // The approval given before the upgrade still counts for that draft.
    let mut conn = pool.acquire().await.unwrap();
    approvals::check(&mut conn, &Target::page(NEWS))
        .await
        .unwrap();
    drop(conn);
    published::publish_page(&pool, NEWS).await.unwrap();
    let news = published::page_by_slug(&pool, SITE, "news").await.unwrap();
    assert_eq!(news.unwrap().title, "News, edited");

    // A change made before it can be undone, and the version restored.
    let home = Target::page(HOME);
    let change = changes::list(&pool, SITE, &home, None, 1).await.unwrap();
    let key = changes::Key {
        site_id: SITE,
        target: &home,
        id: &change[0].id,
    };
    changes::undo(&pool, Asked::Here, key, Default::default(), None, None)
        .await
        .unwrap();
    let version = versions::list(&pool, SITE, &home, 1).await.unwrap();
    let base = gesso_db::revisions::Base::default();
    versions::restore(
        &pool,
        Asked::Here,
        SITE,
        &home,
        &version[0].id,
        base,
        None,
        None,
    )
    .await
    .unwrap();

    // The binding of the old list still means the same.
    let page = pages::get(&pool, HOME).await.unwrap().unwrap();
    let mut conn = pool.acquire().await.unwrap();
    let schema = bindings::schema_in(&mut conn, SITE).await.unwrap();
    drop(conn);
    let bound = page.tree.children.iter().find(|n| n.binding.is_some());
    if let Some(node) = bound {
        let binding = node.binding.as_ref().unwrap();
        schema.check(&node.kind, binding, None).unwrap();
    }

    // Another rename keeps both old addresses.
    let by = gesso_db::revisions::Author::default();
    pages::rename(&pool, TEAM, None, Some("company/people"), &by)
        .await
        .unwrap();
    published::publish_page(&pool, TEAM).await.unwrap();
    for old in ["about", "team"] {
        let to = redirects::resolve(&pool, SITE, old).await.unwrap();
        assert_eq!(to.as_deref(), Some("company/people"), "{old}");
    }

    // An edit to a live item waits for a publish, and Ann cannot vanish
    // while a post names her.
    let mut item = items::get(&pool, LIVE).await.unwrap().unwrap();
    item.data.insert("title".into(), json!("Live one, edited"));
    let mut tx = gesso_db::begin_immediate(&pool).await.unwrap();
    items::update_by(&mut tx, &item, &by).await.unwrap();
    let users = items::referrers_in(&mut tx, ANN).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(users.len(), 1);
    assert_eq!((&*users[0].field, users[0].live), ("written_by", true));
    let live = published::item_by_slug(&pool, POSTS, "live-one").await;
    assert_eq!(live.unwrap().unwrap().data["title"], "Live one");
    let item: Item = published::publish_item(&pool, LIVE).await.unwrap();
    assert_eq!(item.live.unwrap().data["title"], "Live one, edited");
    let _ = collections::get(&pool, POSTS).await.unwrap().unwrap();
}

/// Samples used to be marked as published. Where nobody has published anything
/// they become drafts; a public site keeps everything.
#[tokio::test]
async fn samples_wait_as_drafts_unless_the_site_is_public() {
    const SAMPLES: &str = include_str!("../migrations/0044_samples.sql");
    for public in [false, true] {
        let db = old().await;
        let pool = gesso_db::connect(&db.url).await.unwrap();
        let mut conn = pool.acquire().await.unwrap();
        sqlx::raw_sql(
            "DROP INDEX items_standing_idx;
             ALTER TABLE items DROP COLUMN sample;
             DELETE FROM items WHERE id NOT IN (SELECT id FROM items ORDER BY id LIMIT 1);
             UPDATE items SET created_at = 1700000000001, created_by = NULL, seo_json = '{}',
                 published_slug = slug, published_data_json = data_json, published_seo_json = '{}',
                 published_at = 1690000000000, first_published_at = 1690000000000;",
        )
        .execute(&mut *conn)
        .await
        .unwrap();
        if !public {
            let nothing = "UPDATE pages SET published_at = NULL; DELETE FROM audit_log;";
            sqlx::raw_sql(nothing).execute(&mut *conn).await.unwrap();
        }
        sqlx::raw_sql(SAMPLES).execute(&mut *conn).await.unwrap();
        let (id, sample): (String, bool) = sqlx::query_as("SELECT id, sample FROM items")
            .fetch_one(&mut *conn)
            .await
            .unwrap();
        let item = items::get_in(&mut conn, &id).await.unwrap().unwrap();
        assert_eq!((sample, item.live.is_some()), (!public, public));
        assert_eq!(item.chosen_date(), (!public).then_some(1_690_000_000_000));
    }
}

/// An import made before feeds followed their collection.
#[tokio::test]
async fn an_old_feed_follows_its_collection_after_the_upgrade() {
    let db = old().await;
    let pool = gesso_db::connect(&db.url).await.unwrap();
    let mut posts = collections::get(&pool, POSTS).await.unwrap().unwrap();
    posts.route = Some("posts".into());
    posts = collections::update(&pool, &posts).await.unwrap();
    // Back to the state before that step, with a redirect of its time.
    let file = include_str!("../migrations/0042_positions_and_old_addresses.sql");
    let (_, step) = file.split_once("ALTER TABLE redirects").unwrap();
    let before = "DROP TRIGGER pages_deleted_redirects; DROP TRIGGER items_deleted_redirects;
        ALTER TABLE redirects DROP COLUMN collection_id";
    sqlx::raw_sql(before).execute(&pool).await.unwrap();
    for (source, path) in [("feed", "posts/feed.xml"), ("map", "x.xml")] {
        sqlx::query("INSERT INTO redirects (id, site_id, source, to_path, created_at) VALUES (?1, ?2, ?1, ?3, 1)")
            .bind(source)
            .bind(SITE)
            .bind(path)
            .execute(&pool)
            .await
            .unwrap();
    }
    let step = sqlx::AssertSqlSafe(format!("ALTER TABLE redirects{step}"));
    sqlx::raw_sql(step).execute(&pool).await.unwrap();
    posts.route = Some("news".into());
    collections::update(&pool, &posts).await.unwrap();
    let to = async |source| redirects::resolve(&pool, SITE, source).await.unwrap();
    assert_eq!(to("feed").await.as_deref(), Some("news/feed.xml"));
    assert_eq!(to("map").await.as_deref(), Some("x.xml"));
}

/// The first program held the height of a row away from its pictures and let them
/// get smaller. They still do, and nothing else about the page changes.
#[tokio::test]
async fn pictures_in_a_row_keep_their_shape() {
    let picture = |id: &str, style: serde_json::Value| match style.as_object().unwrap().is_empty() {
        true => json!({"id": id, "kind": "image"}),
        false => json!({"id": id, "kind": "image", "style": style}),
    };
    let row = |id: &str, style, pictures| json!({"id": id, "kind": "container", "style": style, "children": pictures});
    let page = |upgraded: bool| {
        let own = |own: serde_json::Value, more: serde_json::Value| {
            let mut own = own;
            if upgraded {
                own.as_object_mut()
                    .unwrap()
                    .extend(more.as_object().unwrap().clone());
            }
            own
        };
        let small = || json!({"min-width": "0"});
        let both = || json!({"align-self": "flex-start", "min-width": "0"});
        let top = || json!({"align-self": "flex-start"});
        json!({"id": "r", "kind": "page", "children": [
            row("a", json!({"display": "flex", "gap": "24px"}), vec![
                picture("a1", own(json!({"width": "50%"}), both())),
                picture("a2", own(json!({}), both())),
                picture("a3", own(json!({"object-fit": "cover"}), small())),
                picture("a4", own(json!({"height": "80px"}), small())),
                picture("a5", own(json!({"min-width": "90px"}), top())),
            ]),
            row("b", json!({"display": "flex", "flex-direction": "column"}), vec![picture("b1", json!({}))]),
            row("c", json!({"display": "flex", "align-items": "center"}), vec![picture("c1", own(json!({}), small()))]),
            row("d", json!({"display": "flex", "mobile:align-items": "center"}), vec![picture("d1", own(json!({}), small()))]),
            row("e", json!({"display": "grid"}), vec![picture("e1", json!({}))]),
        ]})
    };
    let (before, after) = (page(false), page(true));

    let db = old().await;
    let mut conn = SqliteConnection::connect(&db.url).await.unwrap();
    // A plan is for what somebody saw, so the draft of that page stays.
    sqlx::query("UPDATE pages SET tree_json = ?1, published_tree_json = iif(published_at IS NULL, NULL, ?1) WHERE id IN (?2, ?3, ?4)")
        .bind(before.to_string())
        .bind(HOME)
        .bind(TEAM)
        .bind(PLAN)
        .execute(&mut conn)
        .await
        .unwrap();
    // The edit above ended it.
    sqlx::query("UPDATE page_schedules SET status = 'pending'")
        .execute(&mut conn)
        .await
        .unwrap();
    conn.close().await.unwrap();

    let pool = gesso_db::connect(&db.url).await.unwrap();
    for id in [HOME, TEAM] {
        let page = pages::get(&pool, id).await.unwrap().unwrap();
        assert_eq!(serde_json::to_value(&page.tree).unwrap(), after, "{id}");
        let (live, revision): (Option<String>, i64) =
            sqlx::query_as("SELECT published_tree_json, revision FROM pages WHERE id = ?1")
                .bind(id)
                .fetch_one(&pool)
                .await
                .unwrap();
        if let Some(live) = live {
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&live).unwrap(),
                after
            );
        }
        assert_eq!(revision, 1);
    }
    let planned = pages::get(&pool, PLAN).await.unwrap().unwrap();
    assert_eq!(serde_json::to_value(&planned.tree).unwrap(), before);
}

/// Pages of a program that already drew them in the new way look as they did,
/// however short ago the site was made.
#[tokio::test]
async fn pictures_of_later_programs_stay_as_they_are() {
    let db = old().await;
    let pool = gesso_db::connect(&db.url).await.unwrap();
    let tree = json!({"id": "r", "kind": "section", "style": {"display": "flex"},
        "children": [{"id": "i", "kind": "image"}]});
    sqlx::query("UPDATE pages SET tree_json = ?1, published_tree_json = ?1 WHERE id = ?2")
        .bind(tree.to_string())
        .bind(HOME)
        .execute(&pool)
        .await
        .unwrap();
    // As if this step came to a database that just got all the others.
    sqlx::query("DELETE FROM _sqlx_migrations WHERE version = 95")
        .execute(&pool)
        .await
        .unwrap();
    pool.close().await;
    let pool = gesso_db::connect(&db.url).await.unwrap();
    let steps: i64 = sqlx::query_scalar("SELECT count(*) FROM _sqlx_migrations WHERE version = 95")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(steps, 1);
    let live: String = sqlx::query_scalar("SELECT published_tree_json FROM pages WHERE id = ?1")
        .bind(HOME)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(live, tree.to_string());
}

/// "More to read" of the starter shows the posts next to each one. Lists that
/// somebody made or changed keep their meaning.
#[tokio::test]
async fn more_to_read_of_the_starter_shows_the_posts_next_to_each() {
    let list = |collection: &str, list: serde_json::Value| json!({"id": "l", "kind": "collection-list", "binding": {"collection": collection, "list": list}});
    let but_this = || json!([{"field": "$slug", "op": "ne", "value": "$current"}]);
    let old_one = || json!({"limit": 2, "filter": but_this(), "empty": "Soon."});
    let tree = |lists: &[serde_json::Value]| json!({"id": "r", "kind": "page", "children": lists});
    let other = [
        list("stories", json!({"limit": 3, "filter": but_this()})),
        list(
            "stories",
            json!({"sort": [{"field": "title", "dir": "asc"}], "limit": 2, "filter": but_this()}),
        ),
        list("people", old_one()),
    ];
    let before = tree(
        &[
            &[list("stories", old_one()), list("stories", old_one())],
            &other[..],
        ]
        .concat(),
    );
    let new = || {
        list(
            "stories",
            json!({"limit": 2, "empty": "Soon.", "near": true}),
        )
    };
    let after = tree(&[&[new(), new()], &other[..]].concat());

    let db = old().await;
    let pool = gesso_db::connect(&db.url).await.unwrap();
    let site: String = sqlx::query_scalar("SELECT site_id FROM pages WHERE id = ?1")
        .bind(HOME)
        .fetch_one(&pool)
        .await
        .unwrap();
    for (id, slug, settings) in [
        ("c1", "stories", json!({})),
        (
            "c2",
            "works",
            json!({"sort": [{"field": "$position", "dir": "asc"}]}),
        ),
    ] {
        sqlx::query("INSERT INTO collections (id, site_id, name, singular_name, slug, settings_json) VALUES (?1, ?2, ?3, ?3, ?3, ?4)")
            .bind(id)
            .bind(&site)
            .bind(slug)
            .bind(settings.to_string())
            .execute(&pool)
            .await
            .unwrap();
    }
    let by_hand = before.to_string().replace("\"stories\"", "\"works\"");
    for (id, collection, tree) in [
        ("t1", "c1", before.to_string()),
        ("t2", "c2", by_hand.clone()),
    ] {
        sqlx::query("INSERT INTO pages (id, site_id, slug, title, tree_json, updated_at, collection_id, page_kind, published_slug, published_title, published_tree_json, published_seo_json, published_at) VALUES (?1, ?2, ?1, 'Post', ?3, 1, ?4, 'item_template', ?1, 'Post', ?3, '{}', 1)")
            .bind(id)
            .bind(&site)
            .bind(tree)
            .bind(collection)
            .execute(&pool)
            .await
            .unwrap();
    }
    sqlx::query("DELETE FROM _sqlx_migrations WHERE version = 107")
        .execute(&pool)
        .await
        .unwrap();
    pool.close().await;

    let pool = gesso_db::connect(&db.url).await.unwrap();
    for (id, expect) in [("t1", after.to_string()), ("t2", by_hand)] {
        let (draft, live, revision): (String, String, i64) = sqlx::query_as(
            "SELECT tree_json, published_tree_json, revision FROM pages WHERE id = ?1",
        )
        .bind(id)
        .fetch_one(&pool)
        .await
        .unwrap();
        let read = |tree: &str| serde_json::from_str::<serde_json::Value>(tree).unwrap();
        assert_eq!(
            (read(&draft), read(&live)),
            (read(&expect), read(&expect)),
            "{id}"
        );
        assert_eq!(revision, 1);
    }
}
