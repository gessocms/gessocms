//! What runs for every item of an import, every save or every request costs
//! the same on a large site as on a small one. A lost index shows up here.

use crate::items::tests::{field, posts, Posts};
use crate::pages::sample_tree;
use crate::revisions::Author;
use crate::{addresses, collections, imports, items, pages, published, redirects, DbError};
use futures_util::future::BoxFuture;
use gesso_core::content::{new_id, FieldType, Item, ItemStatus, Page, Target};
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
}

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
    Site { posts, item, page }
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
    let jobs: [(&str, Job); 14] = [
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
                pages::rename_in(conn, &site.page.id, None, slug, &by)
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
        ("trash an item", |conn, site| {
            Box::pin(async move { items::trash_in(conn, &site.item.id).await.map(drop) })
        }),
        ("bring it back", |conn, site| {
            Box::pin(async move { items::restore_in(conn, &site.item.id).await.map(drop) })
        }),
        ("delete an item", |conn, site| {
            Box::pin(async move { items::delete_in(conn, &site.item.id).await })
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
