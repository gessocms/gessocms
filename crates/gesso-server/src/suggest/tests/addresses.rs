//! What an address leads to, and that finding it does not read the whole site.

use super::super::refusal::Code;
use super::*;
use crate::testkit::Steps;
use sqlx::AssertSqlSafe;

/// A blog with `n` more posts. Every second one is online.
pub(super) async fn blog(n: usize) -> (tempfile::TempDir, Bench, Steps) {
    let dir = tempfile::tempdir().unwrap();
    let (app, steps) = App::counted(dir.path()).await;
    let bench = Bench::on(app, "blog").await;
    let sql = format!(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {n})
         INSERT INTO items (id, collection_id, slug, data_json, position, created_at, updated_at,
             published_slug, published_data_json, published_seo_json, published_at,
             first_published_at)
         SELECT printf('0TEM%022d', i), (SELECT id FROM collections WHERE slug = 'posts'),
             'p' || i, '{{\"title\":\"T\"}}', i, 1, i, iif(i % 2, 'p' || i, NULL),
             iif(i % 2, '{{\"title\":\"T\"}}', NULL), iif(i % 2, '{{}}', NULL),
             iif(i % 2, i, NULL), iif(i % 2, i, NULL) FROM n"
    );
    let filled = sqlx::query(AssertSqlSafe(sql));
    filled.execute(&bench.app.pool).await.unwrap();
    (dir, bench, steps)
}

#[tokio::test]
async fn a_post_costs_an_app_the_same_on_a_large_site() {
    let (small, large) = (blog(150).await, blog(3000).await);
    let mut slow = Vec::new();
    for what in ["read", "edit", "edit of ten", "create"] {
        let mut cost = Vec::new();
        for (_, bench, steps) in [&small, &large] {
            let title = |i: usize| json!({ "at": format!("posts/p{i}#title"), "do": "set", "value": "New" });
            let author = json!({ "at": "posts/p20#author", "do": "set", "value": "ida-holm" });
            steps.take();
            match what {
                "read" => {
                    let read = bench.read("posts/p31").await;
                    assert!(read.starts_with("posts/p31  entry of "), "{read}");
                }
                "edit" => {
                    bench.edit(json!([title(21), author])).await.unwrap();
                }
                "edit of ten" => {
                    let ten = (40..50).map(title).collect::<Vec<_>>();
                    bench.edit(ten.into()).await.unwrap();
                }
                _ => {
                    let ask = New {
                        kind: "posts",
                        title: "Fresh",
                        ..NEW
                    };
                    bench.create(ask).await.unwrap();
                }
            }
            cost.push(steps.take());
        }
        if cost[1] > cost[0] + cost[0] / 5 + 20 {
            slow.push(format!("{what}: {} steps became {}", cost[0], cost[1]));
        }
    }
    assert!(slow.is_empty(), "{slow:#?}");
}

/// Who is at this address, by the title of the draft.
async fn at(bench: &Bench, address: &str) -> Option<String> {
    let mut conn = bench.app.pool.acquire().await.unwrap();
    let mut names = Names::load(&mut conn, &bench.site).await.unwrap();
    let found = address::find(&mut conn, &mut names, address).await;
    let target = match refusal(found) {
        Ok(address::Thing::Doc(target)) => target,
        Ok(address::Thing::File(id)) => panic!("{id} is a file"),
        Err(refused) => {
            assert_eq!(refused.code, Code::RefNotFound, "{address}");
            return None;
        }
    };
    let Some(Doc::Item { item, .. }) = Doc::get_in(&mut conn, &target).await.unwrap() else {
        panic!("{address} is an entry")
    };
    Some(item.data["title"].as_str().unwrap().to_owned())
}

#[tokio::test]
async fn an_entry_is_found_by_its_draft_and_by_what_is_online() {
    let bench = Bench::with("blog").await;
    let mut collections = Vec::new();
    for slug in ["posts", "notes"] {
        if slug == "notes" {
            let new = json!({ "name": "Notes", "slug": slug });
            let path = format!("/sites/{}/collections", bench.site);
            bench.owner.post(&path, new).await.expect(201);
        }
        let id = sqlx::query_scalar("SELECT id FROM collections WHERE slug = ?").bind(slug);
        let id: String = id.fetch_one(&bench.app.pool).await.unwrap();
        collections.push(id);
    }
    // (collection, title, slug of the draft, slug online, in the trash)
    let entries = [
        (0, "plain", "plain", Some("plain"), false),
        (0, "renamed", "renamed-now", Some("renamed"), false),
        (0, "draft", "draft", None, false),
        // This draft wants the address that another one is still online at.
        (0, "wants", "wanted", None, false),
        (0, "has", "has-now", Some("wanted"), false),
        (0, "german", "de/hallo", Some("de/hallo"), false),
        (0, "trashed", "trashed", None, true),
        (1, "note", "plain", Some("plain"), false),
        (1, "other note", "renamed", None, false),
    ];
    let mut ids = BTreeSet::from(["nobody".to_owned()]);
    for (i, (of, title, slug, live, trashed)) in entries.into_iter().enumerate() {
        let id = format!("0TEM{i:022}");
        let data = json!({ "title": title }).to_string();
        let now = live.map(|_| 5);
        sqlx::query(
            "INSERT INTO items (id, collection_id, slug, data_json, position, created_at,
                 updated_at, published_slug, published_data_json, published_seo_json,
                 published_at, first_published_at, deleted_at)
             VALUES (?1, ?2, ?3, ?4, 1, 1, 9, ?5, iif(?6, ?4, NULL), iif(?6, '{}', NULL), ?6, ?6,
                 iif(?7, 9, NULL))",
        )
        .bind(&id)
        .bind(&collections[of])
        .bind(slug)
        .bind(data)
        .bind(live)
        .bind(now)
        .bind(trashed)
        .execute(&bench.app.pool)
        .await
        .unwrap();
        ids.insert(id);
    }
    for (address, who) in [
        ("posts/plain", Some("plain")),
        ("notes/plain", Some("note")),
        ("posts/renamed", Some("renamed")),
        ("posts/renamed-now", Some("renamed")),
        ("notes/renamed", Some("other note")),
        ("posts/draft", Some("draft")),
        ("posts/wanted", Some("wants")),
        ("posts/has-now", Some("has")),
        ("posts/de/hallo", Some("german")),
        ("posts/hallo", None),
        ("posts/trashed", None),
        ("posts/nobody", None),
        ("nothing/plain", None),
    ] {
        assert_eq!(at(&bench, address).await.as_deref(), who, "{address}");
    }

    // Names go by ids, so an entry in the trash has one, and nobody else does.
    let mut conn = bench.app.pool.acquire().await.unwrap();
    let mut names = Names::load(&mut conn, &bench.site).await.unwrap();
    names.learn_ids(&mut conn, &ids).await.unwrap();
    for (i, (of, _, slug, ..)) in entries.into_iter().enumerate() {
        let name = format!("{}/{slug}", ["posts", "notes"][of]);
        assert_eq!(names.item(&format!("0TEM{i:022}")), Some(name.as_str()));
    }
    assert_eq!(names.item("nobody"), None);
    // Another site does not learn them.
    let mut names = Names::load(&mut conn, "elsewhere").await.unwrap();
    names.learn_ids(&mut conn, &ids).await.unwrap();
    assert!(ids.iter().all(|id| names.item(id).is_none()));
}

#[tokio::test]
async fn what_goes_offline_leaves_no_address_online() {
    let bench = Bench::with("blog").await;
    let count =
        "SELECT count(*) FROM items WHERE published_at IS NULL AND published_slug IS NOT NULL";
    let (mut posts, mut ids) = (Vec::new(), Vec::new());
    for title in ["Offline", "Trash", "Restored"] {
        let kind = "posts";
        let done = bench.create(New { kind, title, ..NEW }).await.unwrap();
        bench.keep(&done.set.id, &BTreeMap::new()).await;
        let post = done.docs[0].address.clone();
        bench.go_live(&post).await;
        ids.push(bench.target(&post).await.id);
        posts.push(post);
    }
    for (i, id) in ids.iter().enumerate() {
        // The draft gets another address, and then the entry goes offline.
        let slug = json!([{ "at": format!("{}#slug", posts[i]), "do": "set", "value": format!("now-{i}") }]);
        let done = bench.edit(slug).await.unwrap();
        bench.keep(&done.set.id, &BTreeMap::new()).await;
        assert!(at(&bench, &posts[i]).await.is_some());
        let path = format!("/items/{id}");
        match i {
            0 => {
                bench
                    .owner
                    .post(&format!("{path}/unpublish"), json!({}))
                    .await
            }
            _ => bench.owner.delete(&path).await,
        };
        if i == 2 {
            let back = format!("{path}/restore");
            bench.owner.post(&back, json!({})).await.expect(200);
        }
        assert_eq!(at(&bench, &posts[i]).await, None);
        let draft = at(&bench, &format!("posts/now-{i}")).await;
        assert_eq!(draft.is_some(), i != 1);
    }
    let left: i64 = sqlx::query_scalar(count)
        .fetch_one(&bench.app.pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}
