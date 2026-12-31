//! What runs for every item of an import, every save or every request costs
//! the same on a large site as on a small one. A lost index shows up here.

use crate::items::tests::{field, posts, Posts};
use crate::pages::sample_tree;
use crate::revisions::Author;
use crate::Right;
use crate::{
    addresses, collections, imports, items, links, listing, pages, published, redirects, schedules,
    sessions, usage, visits, webhooks, DbError,
};
use futures_util::future::BoxFuture;
use gesso_core::content::{new_id, FieldType, Item, ItemStatus, Page, Target};
use gesso_core::reach::Reach;
use serde_json::{json, Map};
use sqlx::{AssertSqlSafe, SqliteConnection};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

const EVERY: i32 = 5;

struct Site {
    posts: Posts,
    /// One of the items and one of the pages.
    item: Item,
    page: Page,
    look: usage::LastLook,
}

const FILE: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

/// A site with `n` of everything that grows.
async fn site(n: usize) -> Site {
    let mut posts = posts(vec![field("title", FieldType::Text, json!({}))]).await;
    posts.collection.route = Some("blog".into());
    collections::update(&posts.pool, &posts.collection)
        .await
        .unwrap();
    let (id, site) = (&posts.collection.id, &posts.collection.site_id);
    let tree = json!(sample_tree()).to_string();
    let count =
        format!("WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {n})");
    for sql in [
        "INSERT INTO users (id, name, role, created_at) VALUES ('u', 'Olga', 'owner', 0)".into(),
        format!(
            "{count} INSERT INTO items (id, collection_id, slug, data_json, position, created_at,
                 updated_at, published_slug, published_data_json, published_seo_json, published_at,
                 first_published_at)
             SELECT 'item' || i, '{id}', 'p' || i, '{{\"title\":\"T\"}}', i, 1, i,
                 iif(i % 2, 'p' || i, NULL), iif(i % 2, '{{\"title\":\"T\"}}', NULL),
                 iif(i % 2, '{{}}', NULL), iif(i % 2, i, NULL), iif(i % 2, i, NULL) FROM n"
        ),
        format!(
            "{count} INSERT INTO pages (id, site_id, slug, title, tree_json, updated_at)
             SELECT 'page' || i, '{site}', 'page' || i, 'P', '{tree}', i FROM n"
        ),
        format!(
            "{count} INSERT INTO redirects (id, site_id, source, target_kind, target_id, created_at)
             SELECT 'to' || i, '{site}', 'old' || i, 'item', 'item' || i, 1 FROM n"
        ),
        format!(
            "{count} INSERT INTO versions (id, site_id, target_kind, target_id, snapshot_json, created_at)
             SELECT 'v' || i, '{site}', 'item', 'item' || i, '{{}}', 1 FROM n"
        ),
        format!(
            "INSERT INTO import_jobs (id, site_id, source, state, created_at, updated_at)
             VALUES ('job', '{site}', 'a.xml', 'done', 1, 1)"
        ),
        format!(
            "{count} INSERT INTO import_entries (job_id, seq, step, source, target_id, state)
             SELECT 'job', i, 'item', 'p' || i, 'item' || i, 'done' FROM n"
        ),
        format!(
            "{count} INSERT INTO schedules (target_kind, target_id, actor, publish_at, due_at, revision)
             SELECT 'page', 'page' || i, 'u', '2099-01-01T00:00:00.000Z', 4070908800000 + i, 1
             FROM n"
        ),
        "INSERT INTO webhooks (id, url, nonce, ciphertext, enabled, created_at, updated_at)
         VALUES ('hook', 'https://a.test', zeroblob(12), zeroblob(40), 1, 0, 0)"
            .into(),
        format!(
            "{count} INSERT INTO webhook_deliveries (id, webhook_id, event, payload, status, attempts,
                 created_at, next_attempt_at)
             SELECT 'd' || i, 'hook', 'item.published', '{{}}', 'pending', 0, i, 1000 + i FROM n"
        ),
        format!(
            "{count} INSERT INTO sessions (token_hash, user_id, created_at, expires_at)
             SELECT CAST(printf('%032d', i) AS BLOB), 'u', 1, 9 FROM n"
        ),
        format!(
            "{count} INSERT INTO preview_links (id, token_hash, site_id, target_kind, target_id,
                 comments, created_by, created_at, expires_at)
             SELECT 'link' || i, CAST(printf('%032d', i) AS BLOB), '{site}', 'item', 'item' || i,
                 1, 'u', 1, 9 FROM n"
        ),
        format!(
            "{count} INSERT INTO comment_threads (id, target_kind, target_id, link_id)
             SELECT 'thread' || i, 'item', 'item' || i, 'link' || i FROM n"
        ),
        format!(
            "{count} INSERT INTO comment_messages (id, thread_id, guest_name, body)
             SELECT 'message' || i, 'thread' || i, 'Gus', 'Hi' FROM n"
        ),
        format!(
            "{count} INSERT INTO guest_news (user_id, target_id, seen)
             SELECT 'u', 'item' || i, 0 FROM n"
        ),
        format!(
            "{count} INSERT INTO editorial_notifications (id, recipient_id, kind, target_kind,
                 target_id, thread_id)
             SELECT 'told' || i, 'u', 'comment', 'item', 'item' || i, 'thread' || i FROM n"
        ),
        format!(
            "{count} INSERT INTO mail_outbox (site_id, member_id, notice_id, recipient, subject,
                 body, next_attempt_at, created_at)
             SELECT '{site}', 'u', 'told' || i, 'a@b.test', 'S', '', 1000 + i, 1 FROM n"
        ),
        format!("INSERT INTO metric_sites VALUES ('{site}')"),
        format!(
            "INSERT INTO page_measurements (site_id, view_id, day, viewed, item_id)
             VALUES ('{site}', 'view1', 9, 1, 'item1'), ('{site}', 'view2', 9, 1, 'item3')"
        ),
    ] {
        sqlx::query(AssertSqlSafe(sql))
            .execute(&posts.pool)
            .await
            .unwrap();
    }
    let item = posts.add("mine", ItemStatus::Published, json!({ "title": "Mine" }));
    let item = item.await;
    let page = Page {
        id: new_id(),
        site_id: site.clone(),
        slug: "own".into(),
        title: "Own".into(),
        tree: sample_tree(),
        seo: Map::new(),
        updated_at: 0,
    };
    let page = pages::create(&posts.pool, page).await.unwrap();
    let look = usage::last_look(&posts.pool, &[FILE]).await.unwrap();
    while let Some(read) = usage::next_unread(&posts.pool, 0).await.unwrap() {
        let tx = crate::begin_immediate(&posts.pool).await.unwrap();
        read.store(tx).await.unwrap();
    }
    Site {
        posts,
        item,
        page,
        look,
    }
}

type Job = for<'a> fn(&'a mut SqliteConnection, &'a Site) -> BoxFuture<'a, Result<(), DbError>>;

/// Steps the database takes for `job`, in units of [`EVERY`].
async fn steps(site: &Site, job: Job) -> usize {
    let mut conn = site.posts.pool.acquire().await.unwrap();
    let steps = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&steps);
    let mut handle = conn.lock_handle().await.unwrap();
    handle.set_progress_handler(EVERY, move || {
        seen.fetch_add(1, Ordering::Relaxed);
        true
    });
    drop(handle);
    job(&mut conn, site).await.unwrap();
    conn.lock_handle().await.unwrap().remove_progress_handler();
    steps.load(Ordering::Relaxed)
}

#[tokio::test]
async fn what_runs_for_each_item_does_not_look_at_all_of_them() {
    let jobs: [(&str, Job); 29] = [
        ("show where a file is used", |conn, _| {
            Box::pin(async move { usage::shown(conn, FILE).await.map(drop) })
        }),
        ("look at a file again when it is deleted", |conn, site| {
            Box::pin(async move { site.look.find(conn, FILE).await.map(drop) })
        }),
        ("create an item", |conn, site| {
            Box::pin(async move {
                let item = Item {
                    id: new_id(),
                    collection_id: site.posts.collection.id.clone(),
                    slug: "new".into(),
                    data: site.item.data.clone(),
                    ..Item::default()
                };
                items::create_in(conn, item).await.map(drop)
            })
        }),
        ("save an item", |conn, site| {
            Box::pin(async move {
                let mut item = site.item.clone();
                item.slug = "renamed".into();
                items::update_by(conn, &item, &Author::default())
                    .await
                    .map(drop)
            })
        }),
        ("publish an item", |conn, site| {
            Box::pin(async move {
                let approval = published::Approval::Required;
                published::publish_item_in(conn, &site.item.id, approval)
                    .await
                    .map(drop)
            })
        }),
        ("rename a page", |conn, site| {
            Box::pin(async move {
                let (slug, by) = (Some("moved"), Author::default());
                pages::rename_in(conn, &site.page.id, None, slug, &by, Right::Design)
                    .await
                    .map(drop)
            })
        }),
        ("publish a page", |conn, site| {
            Box::pin(async move {
                let approval = published::Approval::Required;
                published::publish_page_in(conn, &site.page.id, approval)
                    .await
                    .map(drop)
            })
        }),
        ("find a free address", |conn, site| {
            Box::pin(async move {
                let site = &site.page.site_id;
                let free = addresses::free_path_in(conn, site, "blog/p3").await?;
                assert_eq!(free, "blog/p3-2");
                Ok(())
            })
        }),
        ("claim an address", |conn, site| {
            Box::pin(async move { redirects::claim_in(conn, &site.page.site_id, "blog/x").await })
        }),
        ("add a redirect", |conn, site| {
            Box::pin(async move {
                let to = Target::item(&site.item.id);
                redirects::add_in(conn, &site.page.site_id, "gone", &to).await
            })
        }),
        ("settle an entry", |conn, _| {
            Box::pin(async move {
                let entry = imports::Entry {
                    seq: 3,
                    step: imports::Step::Item,
                    collection: String::new(),
                    source: "p3".into(),
                    title: String::new(),
                    target_id: Some("item3".into()),
                    outcome: imports::Outcome::Done,
                    live: imports::Live::No,
                    revision: Some(1),
                    detail: None,
                    memo: None,
                };
                imports::settle_in(conn, "job", &entry).await
            })
        }),
        ("look at what an import made", |conn, site| {
            Box::pin(async move { imports::present_in(conn, &site.item.id).await.map(drop) })
        }),
        ("find what points at an item", |conn, site| {
            Box::pin(async move {
                let by = Author::default();
                items::detach_in(conn, &site.item.id, &by).await.map(drop)
            })
        }),
        ("take an item off the site", |conn, site| {
            Box::pin(async move {
                let item = Target::item(&site.item.id);
                published::unpublish_in(conn, &item).await.map(drop)
            })
        }),
        ("schedule two drafts together", |conn, site| {
            Box::pin(async move {
                let at = "2098-01-01T00:00:00.000Z";
                for target in [Target::item(&site.item.id), Target::page(&site.page.id)] {
                    schedules::set_bypassed_in(conn, &target, "u", at, 4_039_372_800_000).await?;
                }
                let with =
                    schedules::together_in(conn, &Target::page(&site.page.id), &Reach::Everywhere)
                        .await?;
                assert_eq!(with.len(), 1);
                Ok(())
            })
        }),
        ("call a schedule off", |conn, site| {
            Box::pin(async move {
                let item = Target::item(&site.item.id);
                schedules::cancel_in(conn, &item).await.map(drop)
            })
        }),
        ("trash an item", |conn, site| {
            Box::pin(async move { items::trash_in(conn, &site.item.id).await.map(drop) })
        }),
        ("bring it back", |conn, site| {
            Box::pin(async move { items::restore_in(conn, &site.item.id).await.map(drop) })
        }),
        ("delete an item", |conn, site| {
            Box::pin(async move { items::delete_in(conn, &site.item.id).await })
        }),
        ("name items", |conn, site| {
            Box::pin(async move {
                let ids = ["item1".to_owned()];
                let named =
                    listing::choices_in(conn, &site.page.site_id, &ids, &Default::default())
                        .await?;
                assert_eq!(named.len(), 1);
                Ok(())
            })
        }),
        ("name the pages of a few views", |conn, site| {
            Box::pin(async move {
                let visits = visits::since(conn, &site.page.site_id, 9, None).await?;
                assert_eq!(visits.pages.len(), 2);
                Ok(())
            })
        }),
        ("read live items that another one names", |conn, site| {
            Box::pin(async move {
                let (id, mut left) = (&site.posts.collection.id, 1 << 20);
                let read = published::items_by_id(conn, id, &["item1"], &mut left).await?;
                assert_eq!(read.map(|read| read.len()), Some(1));
                Ok(())
            })
        }),
        ("when the next schedule is due", |conn, _| {
            Box::pin(async move {
                assert!(schedules::next_due(conn).await?.is_some());
                Ok(())
            })
        }),
        ("find a session", |conn, _| {
            Box::pin(async move {
                let hash = format!("{:032}", 7);
                let found = sessions::find(conn, hash.as_bytes(), 5).await?;
                assert!(found.is_some());
                Ok(())
            })
        }),
        ("open a preview link", |conn, _| {
            Box::pin(async move {
                let hash = format!("{:032}", 7);
                assert!(links::open_in(conn, hash.as_bytes()).await?.is_some());
                Ok(())
            })
        }),
        ("delete an item with all that hangs on it", |conn, _| {
            Box::pin(async move {
                let gone = sqlx::query("DELETE FROM items WHERE id = 'item8'");
                assert_eq!(gone.execute(conn).await?.rows_affected(), 1);
                Ok(())
            })
        }),
        ("when the next delivery is due", |conn, _| {
            Box::pin(async move {
                assert!(webhooks::next_due(conn, &[]).await?.is_some());
                Ok(())
            })
        }),
        ("find the next delivery", |conn, _| {
            Box::pin(async move {
                let due = webhooks::oldest_due(conn, &[], 9000).await?;
                assert_eq!(due.as_deref(), Some("d1"));
                Ok(())
            })
        }),
        ("find none beside a webhook that sends", |conn, _| {
            Box::pin(async move {
                let busy = ["hook".to_owned()];
                assert_eq!(webhooks::oldest_due(&mut *conn, &busy, 9000).await?, None);
                assert_eq!(webhooks::next_due(conn, &busy).await?, None);
                Ok(())
            })
        }),
    ];
    let (small, large) = (site(30).await, site(1500).await);
    let mut slow = Vec::new();
    for (name, job) in jobs {
        let (a, b) = (steps(&small, job).await, steps(&large, job).await);
        if b > a + a / 5 + 20 {
            slow.push(format!("{name}: {a} steps became {b}"));
        }
    }
    assert!(slow.is_empty(), "{slow:#?}");
}

/// A program reads the redirects of a site in parts. What stands before and
/// after a part is only counted, and those of other sites are not read.
#[tokio::test]
async fn a_part_of_the_redirects_does_not_look_up_where_all_of_them_lead() {
    let part: Job = |conn, site| {
        Box::pin(async move {
            let id = &site.page.site_id;
            let (part, _) = redirects::part_of_site_in(conn, id, "to3", 21).await?;
            assert_eq!(part.len(), 21);
            assert!(part.iter().all(|one| one.target.is_some()));
            Ok(())
        })
    };
    let (small, large) = (site(150).await, site(3000).await);
    let cost = [steps(&small, part).await, steps(&large, part).await];
    // About 13 steps of SQLite each. Looking up where one leads takes 60.
    let each = (cost[1] - cost[0]) * EVERY as usize / (3000 - 150);
    assert!(each < 25, "{each} steps for each: {cost:?}");

    for sql in [
        "INSERT INTO sites (id, domain, name, created_at) VALUES ('other', 'other.test', 'O', 0)",
        "INSERT INTO redirects (id, site_id, source, target_kind, target_id, created_at)
         SELECT 'zz' || id, 'other', source, target_kind, target_id, 1 FROM redirects LIMIT 21",
    ] {
        sqlx::query(sql).execute(&large.posts.pool).await.unwrap();
    }
    let beside: Job = |conn, _| {
        Box::pin(async move {
            let (part, total) = redirects::part_of_site_in(conn, "other", "", 21).await?;
            assert_eq!((part.len(), total), (21, 21));
            Ok(())
        })
    };
    let beside = steps(&large, beside).await;
    assert!(
        beside < cost[0],
        "{beside} for a small site beside a large one"
    );
}

/// The report of an import names the pages that are still hidden. It reads what
/// the import made once, and no other draft of the site.
#[tokio::test]
async fn the_report_of_an_import_does_not_read_every_draft_for_every_page() {
    async fn steps_for(n: usize) -> usize {
        let site = site(n).await;
        let (pool, id) = (&site.posts.pool, &site.posts.collection.id);
        for sql in [
            "UPDATE import_entries SET live = 2".to_owned(),
            format!(
                "INSERT INTO import_entries (job_id, seq, step, source, target_id, state)
                 VALUES ('job', 0, 'collection', 'posts', '{id}', 'done')"
            ),
            "DELETE FROM schedules".to_owned(),
            "UPDATE pages SET slug = 'blog' WHERE slug = 'own'".to_owned(),
        ] {
            sqlx::query(AssertSqlSafe(sql)).execute(pool).await.unwrap();
        }
        steps(&site, |conn, _| {
            Box::pin(async move {
                let hidden = imports::hidden_pages_in(conn, "job").await?;
                let paths: Vec<_> = hidden.iter().map(|(_, _, path)| path.as_str()).collect();
                assert_eq!(paths, ["blog"]);
                Ok(())
            })
        })
        .await
    }
    let (once, twice) = (steps_for(400).await, steps_for(800).await);
    assert!(twice < once * 5 / 2, "{once} steps became {twice}");
}

/// Planning an import reads the whole site once. Twice as many drafts take
/// twice as long, and not four times.
#[tokio::test]
async fn planning_an_import_does_not_compare_everything_with_everything() {
    async fn steps_for(n: usize) -> usize {
        let site = site(n).await;
        steps(&site, |conn, site| {
            Box::pin(async move {
                sqlx::query(imports::YIELDING)
                    .bind(&site.page.site_id)
                    .fetch_all(conn)
                    .await?;
                Ok(())
            })
        })
        .await
    }
    let (once, twice) = (steps_for(400).await, steps_for(800).await);
    assert!(twice < once * 5 / 2, "{once} steps became {twice}");
}
