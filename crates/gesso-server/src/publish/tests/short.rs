//! Publishes of a few changes one after the other, as in a running server: each
//! looks at a part of the site only, and leaves what a build from nothing makes.

use super::any_order::{field, small_copy, Lab};
use super::items::{list, node, page_of, Blog};
use super::*;
use crate::http::encoding::{unpacks_to, Coding};
use crate::publish::build::publish_in_steps;
use crate::publish::steps::Steps;
use gesso_core::content::{FieldType, Item};
use serde_json::Value;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::{ConnectOptions, Connection};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{mpsc, Arc};

pub(super) fn put(key: &str, value: Value) -> impl FnOnce(&mut Item) {
    let key = key.to_owned();
    move |item| drop(item.data.insert(key, value))
}

fn heading(collection: &str) -> Value {
    let id = format!("{collection}-h");
    node(
        &id,
        "heading",
        json!({ "collection": collection, "field": "$title" }),
    )
}

#[test]
fn no_more_pages_are_waited_for_than_a_part_of_a_large_site() {
    use crate::publish::short::most_of;
    let sites = [0, 160, 1000, 2560, 4000, 20_000, 50_000];
    assert_eq!(sites.map(most_of), [160, 160, 160, 160, 250, 1250, 1600]);
}

/// A blog with lists of every kind that the short way knows: over pages, the
/// newest and the oldest, by title, those next to a post, and those of a person.
pub(super) async fn blog(posts: usize) -> Blog {
    let mut blog = Blog::new(posts).await;
    let site = blog.env.f.site_id.clone();
    blog.env
        .sql(
            "UPDATE sites SET settings_json = '{\"base_url\":\"https://acme.test\"}' WHERE id = ?",
            &site,
        )
        .await;
    let author = json!({ "collection": "articles", "field": "author",
        "props": { "href": "author.$url" } });
    let post = page_of(&[
        heading("articles"),
        node("a", "link", author),
        node(
            "c",
            "image",
            json!({ "collection": "articles", "field": "cover" }),
        ),
        node(
            "b",
            "rich-text",
            json!({ "collection": "articles", "field": "body" }),
        ),
        list("near", "articles", json!({ "near": true, "limit": 2 })),
    ]);
    blog.template(&blog.posts, post).await;
    let of_them = |field: &str| {
        json!({ "per_page": 2,
            "filter": [{ "field": field, "op": "contains", "value": "$current" }] })
    };
    let person = page_of(&[
        heading("people"),
        list("mine", "articles", of_them("author")),
    ]);
    blog.template(&blog.people, person).await;
    let sort = |field: &str, dir: &str| json!([{ "field": field, "dir": dir }]);
    let archive = page_of(&[
        list(
            "old",
            "articles",
            json!({ "limit": 3, "sort": sort("$published_at", "asc") }),
        ),
        list(
            "title",
            "articles",
            json!({ "per_page": 4, "sort": sort("$title", "asc") }),
        ),
        list(
            "by",
            "articles",
            json!({ "limit": 4, "sort": sort("author", "desc") }),
        ),
    ]);
    let archive = fixture::page(&blog.env.pool, &site, "archive", "Archive", archive).await;
    published::publish_page(&blog.env.pool, &archive)
        .await
        .unwrap();
    blog.env.check("first").await;
    blog.env.trusted = true;
    blog
}

async fn date(blog: &Blog, id: &str, day: i64) {
    sqlx::query("UPDATE items SET first_published_at = ? WHERE id = ?")
        .bind(1_700_000_000_000 + 86_400_000 * day + 7)
        .bind(id)
        .execute(&blog.env.pool)
        .await
        .unwrap();
}

pub(super) async fn unpublish(blog: &Blog, id: &str) {
    let mut conn = blog.env.pool.acquire().await.unwrap();
    published::unpublish_in(&mut conn, &Target::item(id))
        .await
        .unwrap();
}

/// What a publish of a small change is, and that it was one.
async fn small(blog: &mut Blog, what: &str) -> PublishReport {
    let before = blog.env.short;
    let report = blog.env.check(what).await;
    assert_eq!(blog.env.short, before + 1, "{what}: looked at everything");
    report
}

#[tokio::test]
async fn small_publishes_one_after_the_other_are_a_full_build() {
    let mut blog = blog(14).await;
    assert!(!small(&mut blog, "nothing").await.changed);

    blog.post(14).await;
    let new = small(&mut blog, "a new post").await;
    assert!(new.changed && new.rendered < 14, "{}", new.rendered);
    assert!(blog.read("blog/feed.xml").contains("Post 14"));
    assert!(blog.read("sitemap.xml").contains("/blog/post-14/"));

    let id = blog.id(&blog.posts, "post-14").await;
    blog.edit(&id, put("title", json!("Zebra")), true).await;
    small(&mut blog, "another title").await;
    assert!(blog.read("news/index.html").contains("Zebra"));
    blog.edit(&id, put("body", json!("<p>Only on its page</p>")), true)
        .await;
    // Its own page, and nothing else shows the text.
    assert!(small(&mut blog, "another text").await.rendered < 9);
    assert!(!blog.env.publish(&blog.env.live(), true).await.changed);

    let old = blog.id(&blog.posts, "post-2").await;
    blog.edit(&old, put("title", json!("An old one")), true)
        .await;
    small(&mut blog, "an old post").await;
    let ann = json!(blog.id(&blog.people, "ann").await);
    let bob = json!(blog.id(&blog.people, "bob").await);
    blog.edit(&old, put("author", bob), true).await;
    small(&mut blog, "of somebody else").await;
    blog.edit(&old, put("author", Value::Null), true).await;
    small(&mut blog, "of nobody").await;
    blog.edit(&old, put("author", ann), true).await;
    small(&mut blog, "and back").await;
    date(&blog, &old, 9).await;
    small(&mut blog, "it moves up in the lists").await;
    date(&blog, &old, 90).await;
    small(&mut blog, "to the top").await;
    date(&blog, &old, 1).await;
    small(&mut blog, "and down").await;

    // Several at once, one of them in the middle.
    for (n, day) in [(20, 20), (21, 5), (22, 22)] {
        let id = blog.post(n).await;
        date(&blog, &id, day).await;
    }
    blog.edit(&id, put("cover", json!("a".repeat(64))), true)
        .await;
    small(&mut blog, "three posts and a picture").await;
    for slug in ["post-22", "post-7", "post-0"] {
        let id = blog.id(&blog.posts, slug).await;
        unpublish(&blog, &id).await;
        small(&mut blog, slug).await;
        assert!(!blog.has(&format!("blog/{slug}/index.html")), "{slug}");
    }
    let back = blog.id(&blog.posts, "post-7").await;
    published::publish_item(&blog.env.pool, &back)
        .await
        .unwrap();
    small(&mut blog, "one is back").await;

    let cat = json!({ "title": "Cat" });
    let cat = blog.add(&blog.people, "cat", cat).await;
    small(&mut blog, "somebody new").await;
    blog.edit(&back, put("author", json!(cat)), true).await;
    small(&mut blog, "with a first post").await;
    assert!(blog.read("people/cat/index.html").contains("Post 7"));
    blog.edit(&cat, put("title", json!("Catherine")), true)
        .await;
    small(&mut blog, "who has another name").await;
    assert!(blog.read("blog/post-7/index.html").contains("Catherine"));

    // A page of its own among them.
    let about = blog.env.f.about_id.clone();
    let words = json!({ "id": "w", "kind": "text", "props": { "text": "New words" } });
    blog.design(&about, page_of(&[words])).await;
    let title = "UPDATE pages SET title = published_title WHERE id = ?";
    blog.env.sql(title, &about).await;
    blog.env.check("a page").await;
    blog.env.is_whole("at the end").await;
}

/// Lists over many pages about somebody: whoever changes a post is not asked
/// for all of them.
#[tokio::test]
async fn a_long_list_about_somebody_is_a_full_build() {
    let mut blog = blog(40).await;
    let mut people = Vec::new();
    for slug in ["ann", "bob"] {
        people.push(json!(blog.id(&blog.people, slug).await));
    }
    let mut dice = 20_261_230_u64;
    let mut dice = move |sides: usize| {
        dice ^= dice << 13;
        dice ^= dice >> 7;
        dice ^= dice << 17;
        dice as usize % sides
    };
    for step in 0..50 {
        let id = blog.id(&blog.posts, &format!("post-{}", dice(40))).await;
        let what = match dice(5) {
            0 => {
                blog.post(40 + step).await;
                "a new post"
            }
            1 => {
                let title = json!(format!("Title {step}"));
                blog.edit(&id, put("title", title), true).await;
                "a title"
            }
            2 => {
                date(&blog, &id, dice(60) as i64).await;
                "a date"
            }
            both => {
                blog.edit(&id, put("author", people[dice(2)].clone()), true)
                    .await;
                if both == 3 {
                    date(&blog, &id, dice(60) as i64).await;
                }
                "an author"
            }
        };
        let report = small(&mut blog, &format!("{step}: {what}")).await;
        assert!(report.rendered <= 50, "{step}: {what} {}", report.rendered);
    }
}

/// A catalog has its items by name or price, on more pages than a list by date may
/// have for this. Only those are made again that have something else now.
#[tokio::test]
async fn a_change_in_a_long_list_by_name_is_a_small_publish() {
    let mut blog = blog(80).await;
    for n in 0..80 {
        let id = blog.id(&blog.posts, &format!("post-{n}")).await;
        blog.edit(&id, put("title", json!(format!("Name {n:02}"))), true)
            .await;
    }
    let sort = json!([{ "field": "$title", "dir": "asc" }]);
    let some = json!([{ "field": "$title", "op": "ne", "value": "Name 50" }]);
    for filter in [json!([]), some] {
        let all = json!({ "per_page": 1, "sort": sort, "filter": filter });
        let design = page_of(&[list("all", "articles", all)]);
        blog.design(&blog.index, design).await;
        blog.env.check("a page for each").await;
        small(&mut blog, "nothing").await;
        let id = blog.id(&blog.posts, "post-40").await;
        blog.edit(&id, put("body", json!("<p>Other words</p>")), true)
            .await;
        let report = small(&mut blog, "a text").await;
        assert!(report.rendered <= 8, "a text: {}", report.rendered);
        // It takes the places of the three behind it, and they move up.
        blog.edit(&id, put("title", json!("Name 43x")), true).await;
        let report = small(&mut blog, "another name").await;
        assert!(
            (4..=12).contains(&report.rendered),
            "another name: {}",
            report.rendered
        );
        blog.edit(&id, put("title", json!("Name 40")), true).await;
        small(&mut blog, "the name from before").await;
    }
}

/// Whoever drags one to another place waits only for the pages between the two.
#[tokio::test]
async fn a_move_in_a_long_list_by_hand_is_a_small_publish() {
    let mut blog = blog(80).await;
    let posts = blog.posts.clone();
    let mut ids = Vec::new();
    for n in 0..80 {
        ids.push(blog.id(&posts, &format!("post-{n}")).await);
    }
    blog.place(&posts, &ids, None).await;
    let sort = json!([{ "field": "$position", "dir": "asc" }]);
    let all = json!({ "per_page": 1, "sort": sort });
    let few = json!({ "limit": 3, "sort": sort });
    let design = page_of(&[list("all", "articles", all), list("few", "articles", few)]);
    blog.design(&blog.index, design).await;
    blog.env.check("a page for each").await;
    small(&mut blog, "nothing").await;
    for (what, moved, after, pages) in [
        ("three places down", 40..41, Some(43), 4..=8),
        ("back", 40..41, Some(39), 4..=8),
        ("two at once", 20..22, Some(24), 5..=10),
        // The first three are on each page.
        ("to the front", 60..61, None, 80..=90),
    ] {
        blog.place(&posts, &ids[moved], after.map(|at: usize| &ids[at]))
            .await;
        let made = small(&mut blog, what).await.rendered;
        assert!(pages.contains(&made), "{what}: {made}");
    }
    // It stands where it stood, before the same ones.
    blog.place(&posts, &ids[60..61], None).await;
    assert!(!small(&mut blog, "the same place").await.changed);
}

/// Somebody works on the pages of a site with many posts.
#[tokio::test]
async fn a_page_comes_changes_moves_and_goes_in_a_small_publish() {
    let mut blog = blog(20).await;
    let (pool, site) = (blog.env.pool.clone(), blog.env.f.site_id.clone());
    let with = |picture: &str| {
        let src = format!("/media/{}.jpg", picture.repeat(64));
        let latest = list("latest", "articles", json!({ "limit": 2 }));
        let picture = json!({ "id": "p", "kind": "image", "props": { "src": src } });
        page_of(&[picture, latest])
    };
    let mut pages = Vec::new();
    for (slug, title) in [("crew", "Crew"), ("crew/team", "Team"), ("info", "Info")] {
        let id = fixture::page(&pool, &site, slug, title, with("a")).await;
        published::publish_page(&pool, &id).await.unwrap();
        let report = small(&mut blog, &format!("{title} is new")).await;
        assert_eq!(report.rendered, 1, "{title}");
        pages.push(id);
    }
    let own = "c".repeat(64);
    media(&pool, &blog.env.media_dir, &own, "Garden").await;
    let picture = format!("media/{own}.jpg");
    fixture::edit_draft(&pool, &pages[2], "Info", with("c")).await;
    published::publish_page(&pool, &pages[2]).await.unwrap();
    small(&mut blog, "another picture").await;
    assert!(blog.has(&picture));

    fixture::edit_draft(&pool, &pages[0], "Who we are", with("a")).await;
    published::publish_page(&pool, &pages[0]).await.unwrap();
    let report = small(&mut blog, "another title").await;
    assert_eq!(report.rendered, 2, "the page and the one below it");
    assert!(blog.read("crew/team/index.html").contains("Who we are"));

    let moves = "UPDATE pages SET slug = 'who' WHERE id = ?";
    blog.env.sql(moves, &pages[0]).await;
    published::publish_page(&pool, &pages[0]).await.unwrap();
    small(&mut blog, "another address").await;
    assert!(blog.has("who/index.html"));
    assert!(!blog.read("crew/team/index.html").contains("Who we are"));

    let mut conn = pool.acquire().await.unwrap();
    let page = Target::page(&pages[2]);
    published::unpublish_in(&mut conn, &page).await.unwrap();
    drop(conn);
    small(&mut blog, "offline").await;
    assert!(!blog.has("info/index.html") && !blog.has(&picture));
    published::publish_page(&pool, &pages[2]).await.unwrap();
    small(&mut blog, "online again").await;
    assert!(blog.has("info/index.html") && blog.has(&picture));
    gesso_db::pages::trash(&pool, &pages[1]).await.unwrap();
    small(&mut blog, "in the trash").await;
    assert!(!blog.has("crew/team/index.html"));
}

/// Its list has further pages, and somebody knows it by an old address.
#[tokio::test]
async fn a_page_goes_with_its_further_pages_and_its_old_address() {
    let mut lab = Lab::new(9).await;
    let (pool, site) = (lab.blog.env.pool.clone(), lab.blog.env.f.site_id.clone());
    async fn small(lab: &mut Lab, what: &str) {
        let before = lab.blog.env.short;
        lab.check(what).await;
        assert_eq!(lab.blog.env.short, before + 1, "{what}: looked at all");
    }
    let long = page_of(&[list("long", "articles", json!({ "per_page": 4 }))]);
    let id = fixture::page(&pool, &site, "latest", "Latest", long).await;
    published::publish_page(&pool, &id).await.unwrap();
    small(&mut lab, "a page with a long list").await;
    assert!(lab.blog.has("latest/page/3/index.html"));
    let moves = "UPDATE pages SET slug = 'newest' WHERE id = ?";
    lab.blog.env.sql(moves, &id).await;
    published::publish_page(&pool, &id).await.unwrap();
    small(&mut lab, "another address").await;
    assert!(lab.blog.has("newest/page/3/index.html"));
    assert!(!lab.blog.has("latest/page/3/index.html"));
    assert!(lab.blog.read("latest/index.html").contains("/newest/"));
    for _ in 0..2 {
        let mut conn = pool.acquire().await.unwrap();
        published::unpublish_in(&mut conn, &Target::page(&id))
            .await
            .unwrap();
        drop(conn);
        small(&mut lab, "offline").await;
        assert!(!lab.blog.has("newest/page/3/index.html"));
        assert!(!lab.blog.has("latest/index.html"));
        published::publish_page(&pool, &id).await.unwrap();
        small(&mut lab, "and back").await;
        assert!(lab.blog.has("latest/index.html"));
    }
}

/// Every page can have a menu that leads there, and the name of the front page.
#[tokio::test]
async fn a_page_that_others_name_is_looked_at_as_a_whole() {
    let mut blog = blog(6).await;
    let pool = blog.env.pool.clone();
    let home = "SELECT id FROM pages WHERE published_slug = ''";
    let home: String = sqlx::query_scalar(home).fetch_one(&pool).await.unwrap();
    for (id, what) in [
        (blog.index.clone(), "the page above all posts"),
        (home, "the front page"),
    ] {
        fixture::edit_draft(&pool, &id, "Another title", page_of(&[])).await;
        published::publish_page(&pool, &id).await.unwrap();
        let before = blog.env.short;
        blog.env.check(what).await;
        assert_eq!(blog.env.short, before, "{what}");
    }
}

/// The site remembers what its pages use together.
#[tokio::test]
async fn the_first_and_the_last_page_with_something_are_looked_at_as_a_whole() {
    let mut lab = Lab::new(3).await;
    lab.add_notes().await;
    lab.check("a collection more").await;
    let (pool, site) = (lab.blog.env.pool.clone(), lab.blog.env.f.site_id.clone());
    let notes = page_of(&[list("all", "notes", json!({ "limit": 2 }))]);
    let mut ids = Vec::new();
    for (slug, is_small) in [("one", false), ("two", true)] {
        let id = fixture::page(&pool, &site, slug, slug, notes.clone()).await;
        published::publish_page(&pool, &id).await.unwrap();
        let before = lab.blog.env.short;
        lab.check(slug).await;
        assert_eq!(lab.blog.env.short > before, is_small, "{slug}");
        ids.push(id);
    }
    for (id, is_small) in ids.iter().zip([true, false]) {
        let mut conn = pool.acquire().await.unwrap();
        let page = Target::page(id);
        published::unpublish_in(&mut conn, &page).await.unwrap();
        drop(conn);
        let before = lab.blog.env.short;
        lab.check("offline").await;
        assert_eq!(lab.blog.env.short > before, is_small, "{id} goes offline");
    }
}

/// Most pages only name an author and lead to them. What else is said of them is
/// nothing to those.
#[tokio::test]
async fn whoever_is_only_named_changes_without_the_pages_that_name_them() {
    let mut blog = blog(40).await;
    let ann = blog.id(&blog.people, "ann").await;
    let all: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM items WHERE published_data_json ->> '$.author' = ?",
    )
    .bind(&ann)
    .fetch_one(&blog.env.pool)
    .await
    .unwrap();
    published::publish_item(&blog.env.pool, &ann).await.unwrap();
    let report = small(&mut blog, "the same again").await;
    assert!(report.rendered * 2 <= all as usize, "{}", report.rendered);
    blog.edit(&ann, put("title", json!("Anna")), true).await;
    let report = blog.env.check("another name").await;
    assert!(report.rendered >= all as usize, "{}", report.rendered);
}

/// The newest few with something in common, and a list of all of them. Whoever looks
/// for the few does not know the others.
#[tokio::test]
async fn a_short_list_says_nothing_about_a_long_one() {
    let mut blog = blog(30).await;
    let some = json!([{ "field": "$title", "op": "ne", "value": "Post 7" }]);
    let long = json!({ "per_page": 4, "filter": some });
    let mut lists = vec![list("all", "articles", long)];
    for limit in 1..=4 {
        let few = json!({ "limit": limit, "filter": some });
        lists.push(list(&format!("few-{limit}"), "articles", few));
    }
    blog.design(&blog.index, page_of(&lists)).await;
    blog.env.check("the lists").await;
    small(&mut blog, "nothing").await;
    for n in [29, 12] {
        let id = blog.id(&blog.posts, &format!("post-{n}")).await;
        unpublish(&blog, &id).await;
        small(&mut blog, &format!("{n} goes offline")).await;
        published::publish_item(&blog.env.pool, &id).await.unwrap();
        small(&mut blog, &format!("{n} is back")).await;
    }
}

/// Next to every post are the newest others. Only the newest themselves have
/// different ones, so a change of an old post is on few pages.
#[tokio::test]
async fn a_list_that_leaves_out_its_own_post_is_not_asked_for_each_of_them() {
    let mut blog = blog(80).await;
    let (template, _) = blog.template_of(&blog.posts).await;
    let other = json!({ "field": "$slug", "op": "ne", "value": "$current" });
    let some = json!({ "field": "$title", "op": "ne", "value": "Post 79" });
    let by_name = json!([{ "field": "$title", "dir": "asc" }]);
    for (what, config) in [
        ("the newest", json!({ "limit": 3, "filter": [other] })),
        (
            "not the first",
            json!({ "limit": 2, "offset": 2, "filter": [other] }),
        ),
        (
            "some of them",
            json!({ "limit": 3, "filter": [other, some] }),
        ),
        (
            "by name",
            json!({ "limit": 3, "filter": [other], "sort": by_name }),
        ),
    ] {
        let tree = page_of(&[heading("articles"), list("others", "articles", config)]);
        blog.design(&template, tree).await;
        blog.env.check(what).await;
        let old = blog.id(&blog.posts, "post-40").await;
        let title = put("title", json!(format!("Post 40 and {what}")));
        blog.edit(&old, title, true).await;
        let report = small(&mut blog, "another title").await;
        assert!(report.rendered < 12, "{what}: {}", report.rendered);
        unpublish(&blog, &old).await;
        small(&mut blog, "an old one goes offline").await;
        published::publish_item(&blog.env.pool, &old).await.unwrap();
        small(&mut blog, "and is back").await;
        // It is on all pages but its own, by its date or by its name.
        let slug = match what {
            "by name" => "post-41",
            _ => "post-77",
        };
        let one = blog.id(&blog.posts, slug).await;
        let name = format!("A new name for {what}");
        blog.edit(&one, put("title", json!(name)), true).await;
        let report = blog.env.check(&name).await;
        assert!(report.rendered > 75, "{what}: {}", report.rendered);
        let link = format!(">{name}</a>");
        assert!(
            blog.read("blog/post-20/index.html").contains(&link),
            "{what}"
        );
        let own = blog.read(&format!("blog/{slug}/index.html"));
        assert!(own.contains(&name) && !own.contains(&link), "{what}");
    }
}

/// One post speaks for all that have the same next to them. It must not be one that
/// is different from now on, or gone.
#[tokio::test]
async fn whoever_speaks_for_the_other_posts_is_like_them() {
    let mut blog = blog(80).await;
    let (template, _) = blog.template_of(&blog.posts).await;
    let others = |more: Value| {
        let mut config = json!({ "limit": 2,
            "filter": [{ "field": "$slug", "op": "ne", "value": "$current" }] });
        config
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        page_of(&[heading("articles"), list("others", "articles", config)])
    };
    let has = |blog: &Blog, n: usize, name: &str| {
        let page = blog.read(&format!("blog/post-{n}/index.html"));
        page.contains(&format!(">{name}</a>"))
    };
    // The one that is asked first.
    let first = "SELECT id, slug FROM items WHERE collection_id = ? ORDER BY id LIMIT 1";
    let first = sqlx::query_as(first).bind(&blog.posts.id);
    let (first, its): (String, String) = first.fetch_one(&blog.env.pool).await.unwrap();
    let last = blog.id(&blog.posts, "post-79").await;

    // The third one comes up next to the first two only.
    blog.design(&template, others(json!({}))).await;
    blog.env.check("the newest").await;
    let third = blog.id(&blog.posts, "post-77").await;
    unpublish(&blog, &third).await;
    small(&mut blog, "the third one goes offline").await;
    assert!(has(&blog, 79, "Post 76") && has(&blog, 78, "Post 76"));
    assert!(!has(&blog, 20, "Post 76"));
    blog.edit(&first, put("title", json!("The first")), true)
        .await;
    blog.env.check("the first has another title").await;
    unpublish(&blog, &last).await;
    blog.env.check("the newest goes offline").await;
    assert!(has(&blog, 20, "Post 76"));
    unpublish(&blog, &first).await;
    published::publish_item(&blog.env.pool, &last)
        .await
        .unwrap();
    blog.env.check("it is back, and the first is gone").await;
    assert!(has(&blog, 20, "Post 79"));
    published::publish_item(&blog.env.pool, &first)
        .await
        .unwrap();
    blog.env.check("the first is back").await;

    // A post is the second one now, and only somebody else has changed.
    let by_author = json!({ "sort": [{ "field": "author.$title", "dir": "asc" }] });
    let zoe = blog
        .add(&blog.people, "zoe", json!({ "title": "zoe" }))
        .await;
    blog.edit(&first, put("author", json!(zoe)), true).await;
    let amy = blog
        .add(&blog.people, "amy", json!({ "title": "amy" }))
        .await;
    blog.edit(&last, put("author", json!(amy)), true).await;
    blog.design(&template, others(by_author)).await;
    blog.env.check("by author").await;
    assert!(!has(&blog, 20, "The first"));
    blog.edit(&zoe, put("title", json!("ana")), true).await;
    blog.env.check("another name of an author").await;
    assert!(has(&blog, 20, "The first"));

    // This looks at more than who it is.
    let articles = json!({ "collection": "articles" });
    let names = field(&blog.posts.id, "related", FieldType::MultiRef, articles);
    gesso_db::collections::create_field(&blog.env.pool, names)
        .await
        .unwrap();
    let related = json!({ "limit": 2,
        "filter": [{ "field": "related", "op": "ne", "value": "$current" }] });
    let lists = page_of(&[heading("articles"), list("free", "articles", related)]);
    blog.design(&template, lists).await;
    blog.edit(&last, put("related", json!([first])), true).await;
    unpublish(&blog, &last).await;
    blog.env.check("without those that name it").await;
    published::publish_item(&blog.env.pool, &last)
        .await
        .unwrap();
    blog.env.check("next to all but the one it names").await;
    let own = blog.read(&format!("blog/{its}/index.html"));
    assert!(has(&blog, 20, "Post 79") && !own.contains("Post 79"));
}

/// An old post has most of the list before it, and each of those moves up when it
/// goes. That is known by the dates alone.
#[tokio::test]
async fn an_old_post_comes_and_goes_in_a_small_publish() {
    let mut blog = blog(80).await;
    let ann = blog.id(&blog.people, "ann").await;
    for n in 0..80 {
        let id = blog.id(&blog.posts, &format!("post-{n}")).await;
        blog.edit(&id, put("author", json!(ann)), true).await;
    }
    let template = "SELECT id FROM pages WHERE collection_id = ? AND page_kind = 'item_template'";
    let template = sqlx::query_scalar(template).bind(&blog.people.id);
    let template: String = template.fetch_one(&blog.env.pool).await.unwrap();
    let one = |filter: Value| json!({ "per_page": 1, "filter": filter });
    let mine = json!([{ "field": "author", "op": "contains", "value": "$current" }]);
    let all = page_of(&[list("all", "articles", one(json!([])))]);
    let person = page_of(&[heading("people"), list("mine", "articles", one(mine))]);
    let plain = page_of(&[json!({ "id": "t", "kind": "text", "text": "Words" })]);
    for (all, person) in [(&all, &plain), (&plain, &person)] {
        blog.design(&blog.index, all.clone()).await;
        blog.design(&template, person.clone()).await;
        blog.env.check("the lists").await;
        small(&mut blog, "nothing").await;
        for (n, moved) in [(5, 74), (77, 2)] {
            let id = blog.id(&blog.posts, &format!("post-{n}")).await;
            unpublish(&blog, &id).await;
            let report = small(&mut blog, &format!("{n} goes offline")).await;
            let made = report.rendered;
            // The archive has others of the author on each of its 20 pages.
            assert!((moved..=moved + 25).contains(&made), "{n} offline: {made}");
            published::publish_item(&blog.env.pool, &id).await.unwrap();
            small(&mut blog, &format!("{n} is back")).await;
        }
    }
}

/// Somebody picks many posts in a list. Several pages of the list of all go away,
/// and every other post has others before and after it.
#[tokio::test]
async fn many_posts_go_and_come_at_once() {
    let mut blog = blog(72).await;
    // No other list is on the same pages, which would be looked at for that one.
    let all = list("all", "articles", json!({ "per_page": 4 }));
    blog.design(&blog.index, page_of(&[all])).await;
    blog.env.check("one list").await;
    small(&mut blog, "nothing").await;
    let pool = blog.env.pool.clone();
    // When the oldest go, the pages that go as well had none of them.
    for (what, some) in [
        ("every other", (0..72).step_by(2)),
        ("the oldest", (0..36).step_by(1)),
        ("nearly all", (0..68).step_by(1)),
    ] {
        let mut ids = Vec::new();
        for n in some {
            ids.push(blog.id(&blog.posts, &format!("post-{n}")).await);
        }
        for id in &ids {
            let mut conn = pool.acquire().await.unwrap();
            let gone = published::unpublish_in(&mut conn, &Target::item(id)).await;
            gone.unwrap();
        }
        small(&mut blog, &format!("{what} go offline")).await;
        for id in &ids {
            published::publish_item(&pool, id).await.unwrap();
        }
        small(&mut blog, &format!("{what} are back")).await;
    }
}

/// A post is in the list of each of its tags, and none of them is forgotten.
#[tokio::test]
async fn a_post_with_many_tags_leaves_and_joins_the_list_of_each() {
    for speaks in [false, true] {
        let mut lab = Lab::with(30, false, speaks).await;
        let tags = lab.tags.clone();
        let mut ids = Vec::new();
        for n in 0..110 {
            let data = json!({ "title": format!("Tag {n}") });
            let id = lab.blog.add(&tags, &format!("tag-{n}"), data).await;
            if speaks && n < 30 {
                lab.blog.translate(&id, true).await.unwrap();
            }
            ids.push(json!(id));
        }
        let mut both = vec![lab.blog.id(&lab.blog.posts, "post-3").await];
        let mut lists = [0, 64, 94, 100, 109]
            .map(|n| format!("tags/tag-{n}"))
            .to_vec();
        if speaks {
            lab.blog.translate(&both[0], true).await;
            both.push(lab.blog.id(&lab.blog.posts, "pt-br/post-3").await);
            lists.extend([0, 17, 29].map(|n| format!("pt-br/tags/tag-{n}")));
        }
        // The last ones by their address have several pages. What moves up on those
        // has nothing to do with the post but its place.
        for n in 0..30 {
            let other = lab.blog.id(&lab.blog.posts, &format!("post-{n}")).await;
            lab.set(&other, "tags", json!(&ids[95..100])).await;
        }
        for post in &both {
            lab.set(post, "tags", json!(ids)).await;
        }
        lab.check("it has all of them").await;
        for (what, online) in [("offline", false), ("online", true)] {
            let before = lab.blog.env.short;
            for post in &both {
                if online {
                    let pool = &lab.blog.env.pool;
                    published::publish_item(pool, post).await.unwrap();
                } else {
                    unpublish(&lab.blog, post).await;
                }
            }
            lab.check(what).await;
            let short = lab.blog.env.short > before;
            assert!(short, "{what}, {speaks}: looked at everything");
            for list in &lists {
                let text = lab.blog.read(&format!("{list}/index.html"));
                assert_eq!(text.contains("/blog/post-3/"), online, "{what}: {list}");
            }
        }
    }
}

/// What a small publish cannot know leads to a look at everything.
#[tokio::test]
async fn what_is_not_certain_is_looked_at_as_a_whole() {
    let mut blog = blog(6).await;
    async fn whole(blog: &mut Blog, what: &str) {
        let before = blog.env.short;
        blog.env.check(what).await;
        assert_eq!(blog.env.short, before, "{what}");
        blog.post(100 + blog.env.short).await;
        small(blog, "and the next one").await;
    }
    let id = blog.id(&blog.posts, "post-3").await;
    let (site, to) = (blog.env.f.site_id.clone(), Target::item(&id));
    let lead = gesso_db::redirects::add(&blog.env.pool, &site, "Old/Three", &to);
    lead.await.unwrap();
    whole(&mut blog, "an old address in other letters").await;
    let size = "DELETE FROM media_variants WHERE media_id = ?";
    blog.env.sql(size, &"a".repeat(64)).await;
    whole(&mut blog, "a size of a picture").await;
    let site = blog.env.f.site_id.clone();
    let name = "UPDATE sites SET name = 'Other' WHERE id = ?";
    blog.env.sql(name, &site).await;
    whole(&mut blog, "the name of the site").await;
    let sort = "UPDATE collections SET settings_json =
         '{\"feed\":true,\"sort\":[{\"field\":\"$title\",\"dir\":\"asc\"}]}' WHERE id = ?";
    let posts = blog.posts.id.clone();
    blog.env.sql(sort, &posts).await;
    whole(&mut blog, "the order of a collection").await;
    // Another file in the place of what was remembered.
    let cache = out_dir::cache_file(&blog.env.live()).unwrap();
    fs::write(&cache, "not a database").unwrap();
    whole(&mut blog, "a damaged store").await;
}

/// On a large site whoever publishes does not wait for the sitemap.
#[tokio::test]
async fn the_sitemap_of_a_large_site_follows_after_the_answer() {
    let mut blog = blog(20).await;
    small(&mut blog, "nothing").await;
    blog.post(20).await;
    let live = blog.env.live();
    let (tell, told) = mpsc::channel();
    let root = live.clone();
    let steps = Steps {
        trusted: true,
        online: Some(Box::new(move |report| {
            let read = |rel: &str| fs::read_to_string(root.join(rel)).unwrap();
            let there = [
                "blog/post-20/index.html",
                "blog/index.html",
                "blog/feed.xml",
            ]
            .map(|rel| read(rel).contains("Post 20"));
            let begun = out_dir::is_unfinished(&root);
            tell.send((report, there, begun, read("sitemap.xml")))
                .unwrap();
        })),
        ..Steps::default()
    };
    let mut req = request(&live, &blog.env.tmp.path().join("data"));
    req.base_url = None;
    req.media_dir = Some(blog.env.media_dir.clone());
    req.incremental = true;
    let done = publish_in_steps(&blog.env.pool, req, steps).await.unwrap();
    assert!(done.left.is_none() && done.report.files.is_empty());
    let (first, there, begun, map) = told.recv().unwrap();
    assert!(first.changed && first.site_id == blog.env.f.site_id);
    assert_eq!((there, begun), ([true; 3], true));
    assert!(!map.contains("post-20"));
    assert!(blog.read("sitemap.xml").contains("post-20"));
    assert!(!out_dir::is_unfinished(&live));
    blog.env.is_whole("after it").await;
}

/// So do the other files that list all pages, unless a page goes: then nobody reads
/// its words in them after the answer.
#[tokio::test]
async fn files_that_list_all_pages_follow_unless_a_page_goes() {
    const LISTS: [&str; 4] = ["search.json", "feed.xml", "llms.txt", "analytics.json"];
    let mut blog = blog(20).await;
    blog.list_all_pages().await;
    blog.env.check("with lists of all pages").await;
    small(&mut blog, "nothing").await;
    let site = blog.env.f.site_id.clone();
    let page = page_of(&[heading("articles")]);
    let page = fixture::page(&blog.env.pool, &site, "fresh", "Fresh bread", page).await;
    let id = blog.id(&blog.posts, "post-7").await;
    let has = |root: &Path, words: &str| {
        LISTS.map(|rel| fs::read_to_string(root.join(rel)).unwrap().contains(words))
    };
    for (step, words, before) in [
        ("a page comes", "Fresh bread", [false; 4]),
        // Posts are in feeds of their own.
        ("a post goes", "Post 7", [false; 4]),
    ] {
        match step {
            "a page comes" => {
                let page = published::publish_page(&blog.env.pool, &page).await;
                page.unwrap();
            }
            _ => {
                assert_eq!(has(&blog.env.live(), words), [true, false, true, true]);
                unpublish(&blog, &id).await;
            }
        }
        let (tell, told) = mpsc::channel();
        let live = blog.env.live();
        let root = live.clone();
        let steps = Steps {
            trusted: true,
            online: Some(Box::new(move |_| tell.send(has(&root, words)).unwrap())),
            ..Steps::default()
        };
        let mut req = request(&live, &blog.env.tmp.path().join("data"));
        req.base_url = None;
        req.media_dir = Some(blog.env.media_dir.clone());
        req.incremental = true;
        let done = publish_in_steps(&blog.env.pool, req, steps).await.unwrap();
        assert!(done.report.files.is_empty(), "{step}: looked at everything");
        assert_eq!(told.recv().unwrap(), before, "{step}");
        let after = has(&live, words);
        assert_eq!(after, [step == "a page comes"; 4], "{step}");
        blog.env.is_whole(step).await;
    }
}

/// The pages are made again with what such a file says of them.
#[tokio::test]
async fn a_file_that_lists_all_pages_comes_and_goes_with_its_switch() {
    let mut blog = blog(6).await;
    let site = blog.env.f.site_id.clone();
    let id = blog.id(&blog.posts, "post-2").await;
    let search = |on: bool| {
        match on {
        true => "UPDATE sites SET settings_json = json_set(settings_json, '$.search', json('true')) WHERE id = ?",
        false => "UPDATE sites SET settings_json = json_remove(settings_json, '$.search') WHERE id = ?",
    }
    };
    let pool = blog.env.pool.clone();
    for (on, title) in [(true, "On"), (false, "Off"), (true, "On again")] {
        blog.env.sql(search(on), &site).await;
        blog.edit(&id, put("title", json!(title)), true).await;
        blog.env.check("search.json alone").await;
        assert_eq!(blog.has("search.json"), on);
        blog.edit(&id, put("title", json!("And then")), true).await;
        small(&mut blog, "a title after that").await;
        if on {
            let words = blog.read("search.json");
            assert!(words.contains("And then") && words.contains("Body 3"));
        }
    }
    let limit = |n: u32| json!({ "limit": n }).as_object().unwrap().clone();
    let feed = "rss-feed";
    let mut conn = pool.acquire().await.unwrap();
    let on = gesso_db::extensions::install(&mut conn, &site, feed, &limit(1)).await;
    on.unwrap();
    drop(conn);
    blog.env.check("a feed of one page").await;
    let pages = |blog: &Blog| blog.read("feed.xml").matches("<item>").count();
    assert_eq!(pages(&blog), 1);
    let mut conn = pool.acquire().await.unwrap();
    let more = gesso_db::extensions::set_config(&mut conn, &site, feed, &limit(3)).await;
    more.unwrap();
    drop(conn);
    blog.edit(&id, put("title", json!("Once more")), true).await;
    blog.env.check("a feed of more").await;
    assert!(pages(&blog) > 1);
    let mut conn = pool.acquire().await.unwrap();
    let off = gesso_db::extensions::set_enabled(&mut conn, &site, feed, false).await;
    off.unwrap();
    drop(conn);
    blog.env.check("no feed").await;
    assert!(!blog.has("feed.xml"));
}

/// What it is and what it was told are on every page. Nothing else is different
/// in these steps, and the next publish has to find out by itself.
#[tokio::test]
async fn a_program_that_changes_pages_comes_and_goes_on_all_of_them() {
    let mut blog = blog(8).await;
    let site = blog.env.f.site_id.clone();
    let id = blog.id(&blog.posts, "post-2").await;
    let on = |blog: &Blog, words: &str| {
        let pages = [
            "index.html",
            "blog/post-2/index.html",
            "blog/post-7/index.html",
        ];
        pages.map(|page| blog.read(page).contains(words))
    };
    for words in ["<p>Hi there</p>", "<p>Good day</p>"] {
        blog.put_in_front(words).await;
        let before = blog.env.short;
        assert!(blog.env.check(words).await.changed);
        assert_eq!(blog.env.short, before, "{words}: looked at a part only");
        assert_eq!(on(&blog, words), [true; 3]);
        blog.edit(&id, put("title", json!(format!("After {words}"))), true)
            .await;
        let report = small(&mut blog, "a title after that").await;
        assert!(
            report.changed && report.rendered < 14,
            "{}",
            report.rendered
        );
        assert_eq!(on(&blog, words), [true; 3]);
    }
    assert_eq!(on(&blog, "<p>Hi there</p>"), [false; 3]);
    let off = "UPDATE addon_programs SET is_on = 0 WHERE site_id = ?";
    blog.env.sql(off, &site).await;
    assert!(blog.env.check("without it").await.changed);
    assert_eq!(on(&blog, "<p>Good day</p>"), [false; 3]);
    blog.edit(&id, put("title", json!("Without")), true).await;
    small(&mut blog, "a title without it").await;
}

/// Without a public address there is no sitemap to go by.
#[tokio::test]
async fn a_site_without_an_address_lists_its_pages_in_the_same_order() {
    let mut blog = blog(6).await;
    let site = blog.env.f.site_id.clone();
    let none = "UPDATE sites SET settings_json = '{}' WHERE id = ?";
    blog.env.sql(none, &site).await;
    blog.list_all_pages().await;
    blog.env.check("with lists of all pages").await;
    small(&mut blog, "nothing").await;
    let id = blog.id(&blog.posts, "post-2").await;
    let hide = |item: &mut Item| drop(item.seo.insert("noindex".into(), json!(true)));
    blog.edit(&id, hide, true).await;
    small(&mut blog, "one is not for search engines").await;
    assert!(!blog.read("llms.txt").contains("Post 2"));
    let id = blog.id(&blog.people, "ann").await;
    blog.edit(&id, put("title", json!("Zoe")), true).await;
    small(&mut blog, "another name").await;
    assert!(blog.read("llms.txt").contains("Zoe"));
}

/// Who publishes waits for what visitors see. Compressed copies follow, and until
/// then there is none of the page from before.
#[tokio::test]
async fn a_changed_post_is_online_with_the_sitemap_and_before_its_copies() {
    let mut blog = blog(4).await;
    small(&mut blog, "nothing").await;
    let id = blog.id(&blog.posts, "post-2").await;
    let text = json!(format!("<p>{}</p>", "A new text. ".repeat(200)));
    blog.edit(&id, put("body", text), true).await;
    blog.post(4).await;
    let live = blog.env.live();
    let copies = |root: &Path| {
        let of = |rel: &str| {
            let plain = fs::read(root.join(rel)).unwrap();
            Coding::ALL.map(|coding| {
                let packed = fs::read(root.join(format!("{rel}.{}", coding.suffix())));
                packed.ok().map(|it| unpacks_to(&it, coding, &plain))
            })
        };
        [of("blog/post-2/index.html"), of("sitemap.xml")]
    };
    let (tell, told) = mpsc::channel();
    let root = live.clone();
    let steps = Steps {
        trusted: true,
        online: Some(Box::new(move |_| {
            let read = |rel: &str| fs::read_to_string(root.join(rel)).unwrap();
            let there = read("blog/post-2/index.html").contains("A new text.")
                && read("sitemap.xml").contains("post-4");
            tell.send((there, copies(&root))).unwrap();
        })),
        ..Steps::default()
    };
    let mut req = request(&live, &blog.env.tmp.path().join("data"));
    req.base_url = None;
    req.media_dir = Some(blog.env.media_dir.clone());
    req.incremental = true;
    publish_in_steps(&blog.env.pool, req, steps).await.unwrap();
    assert_eq!(told.recv().unwrap(), (true, [[None; 2]; 2]));
    assert_eq!(copies(&live)[0], [Some(true); 2]);
    blog.env.is_whole("after it").await;
}

/// Publish a change of one text, and say whether that was a small publish.
async fn is_small(lab: &mut Lab, id: &str, text: &str) -> bool {
    lab.set(id, "body", json!(format!("<p>{text}</p>"))).await;
    let before = lab.blog.env.short;
    lab.check(text).await;
    lab.blog.env.short > before
}

#[tokio::test]
async fn a_feed_does_not_take_an_old_post_for_one_that_is_not_to_be_found() {
    let mut lab = Lab::new(56).await;
    let new = lab.blog.id(&lab.blog.posts, "post-54").await;
    let hide = |item: &mut Item| drop(item.seo.insert("noindex".into(), json!(true)));
    lab.blog.edit(&new, hide, true).await;
    lab.check("one of the newest asks not to be found").await;
    let old = lab.blog.id(&lab.blog.posts, "post-0").await;
    assert!(is_small(&mut lab, &old, "a word in the oldest").await);
    let feed = lab.blog.read("blog/feed.json");
    assert!(feed.contains("/blog/post-5/") && !feed.contains("/blog/post-0/"));
}

/// Two have the same picture, one of them on no page. First that one gives it
/// back, in a build of everything that finds no page to make.
#[tokio::test]
async fn a_picture_that_nobody_has_any_more_goes_offline() {
    let mut lab = Lab::new(6).await;
    let picture = "c".repeat(64);
    let hidden = json!({ "title": "Hidden", "cover": picture });
    let hidden = lab.blog.add(&lab.hidden, "hidden", hidden).await;
    let post = lab.blog.id(&lab.blog.posts, "post-3").await;
    lab.set(&post, "cover", json!(picture)).await;
    lab.check("both have it").await;
    lab.blog.env.trusted = false;
    lab.set(&hidden, "cover", Value::Null).await;
    assert!(!lab.check("one gives it back").await.changed);
    lab.blog.env.trusted = true;
    lab.set(&post, "cover", Value::Null).await;
    lab.check("the other one as well").await;
    assert!(!lab.blog.has(&format!("media/{picture}.jpg")));
}

#[tokio::test]
async fn publishes_are_small_with_another_language_and_after_it() {
    let mut lab = Lab::new(6).await;
    let post = lab.blog.id(&lab.blog.posts, "post-3").await;
    let site = lab.blog.env.f.site_id.clone();
    for settings in [
        r#"{"base_url":"https://acme.test","languages":["pt-BR"]}"#,
        r#"{"base_url":"https://acme.test"}"#,
    ] {
        let set = sqlx::query("UPDATE sites SET settings_json = ? WHERE id = ?");
        let set = set.bind(settings).bind(&site);
        set.execute(&lab.blog.env.pool).await.unwrap();
        lab.check(settings).await;
        assert!(is_small(&mut lab, &post, settings).await, "{settings}");
    }
}

/// What it says the same as leads to it, and it is in the lists of its language.
#[tokio::test]
async fn a_translation_that_comes_changes_and_goes_is_a_small_publish() {
    async fn small(lab: &mut Lab, what: &str) {
        let before = lab.blog.env.short;
        lab.check(what).await;
        assert_eq!(lab.blog.env.short, before + 1, "{what}: looked at all");
    }
    let mut lab = Lab::with(8, true, true).await;
    let pool = lab.blog.env.pool.clone();
    let (one, other) = (
        lab.blog.id(&lab.blog.posts, "post-4").await,
        lab.blog.id(&lab.blog.posts, "pt-br/post-3").await,
    );
    let link = "<p><a href=\"/blog/post-4#more\">There</a></p>";
    lab.set(&other, "body", json!(link)).await;
    small(&mut lab, "a link to a post in one language").await;
    let page = "pt-br/blog/post-3/index.html";
    assert!(lab.blog.read(page).contains("href=\"/blog/post-4#more\""));

    let new = lab.blog.translate(&one, false).await.unwrap();
    small(&mut lab, "a translation that nobody can open").await;
    assert!(!lab.blog.read("blog/post-4/index.html").contains("hreflang"));
    published::publish_item(&pool, &new).await.unwrap();
    small(&mut lab, "it goes online").await;
    assert!(lab.blog.read("blog/post-4/index.html").contains("hreflang"));
    let there = "href=\"/pt-br/blog/post-4/#more\"";
    assert!(lab.blog.read(page).contains(there));
    assert!(is_small(&mut lab, &new, "a word in the translation").await);
    assert!(is_small(&mut lab, &one, "a word in the original").await);

    // The post names the one in the main language.
    let ann = lab.blog.id(&lab.blog.people, "pt-br/ann").await;
    lab.set(&ann, "title", json!("Ana")).await;
    small(&mut lab, "another name in one language").await;
    assert!(lab
        .blog
        .read("pt-br/blog/post-0/index.html")
        .contains("<p>Ana"));

    unpublish(&lab.blog, &one).await;
    small(&mut lab, "the original goes offline").await;
    assert!(lab.blog.read(page).contains(there));
    let slug = |item: &mut Item| item.slug = "pt-br/another".into();
    lab.blog.edit(&new, slug, true).await;
    small(&mut lab, "another address of the translation").await;
    assert!(lab.blog.read(page).contains("/pt-br/blog/another/#more"));
    unpublish(&lab.blog, &new).await;
    small(&mut lab, "and it goes too").await;
    assert!(!lab.blog.has("pt-br/blog/another/index.html"));
}

/// Nothing in either of them changes, but pages that name the one say the other now.
#[tokio::test]
async fn two_that_are_the_same_from_now_on_change_what_pages_name() {
    let mut lab = Lab::with(14, true, true).await;
    let (people, posts) = (lab.blog.people.clone(), lab.blog.posts.clone());
    let bob = lab.blog.id(&people, "bob").await;
    let name = json!({ "title": "Roberto" });
    let roberto = lab.blog.add(&people, "pt-br/roberto", name).await;
    for (post, author) in [("pt-br/post-0", &roberto), ("pt-br/post-12", &bob)] {
        let post = lab.blog.id(&posts, post).await;
        lab.set(&post, "author", json!(author)).await;
    }
    lab.check("each is named by another post").await;
    let page = "pt-br/blog/post-12/index.html";
    assert!(!lab.blog.read(page).contains("<p>Roberto"));
    let (of, new) = (Target::item(&bob), Target::item(&roberto));
    lab.blog.same(&of, &new).await;
    let before = lab.blog.env.short;
    lab.check("they are the same").await;
    assert_eq!(lab.blog.env.short, before + 1, "looked at all");
    assert!(lab.blog.read(page).contains("<p>Roberto"));
}

/// The page of an author has more lists of posts than are asked again.
#[tokio::test]
async fn a_word_in_a_post_of_somebody_with_many_is_a_small_publish_in_each_language() {
    let mut lab = Lab::with(420, false, true).await;
    let ann = lab.blog.id(&lab.blog.people, "ann").await;
    let bob = lab.blog.id(&lab.blog.people, "bob").await;
    let old = lab.blog.id(&lab.blog.posts, "post-8").await;
    let other = lab.blog.id(&lab.blog.posts, "post-9").await;
    let there = "people/ann/page/17/index.html";
    assert!(lab.blog.has(there), "too few posts for this test");
    for (id, what) in [(&old, "a word"), (&other, "a word of the other")] {
        assert!(is_small(&mut lab, id, what).await, "{what}");
    }
    // Each has the other's place, so that no list has more or fewer than before.
    lab.set(&old, "author", json!(bob)).await;
    lab.set(&other, "author", json!(ann)).await;
    lab.check("two with another author").await;
    assert!(is_small(&mut lab, &old, "a word after that").await);
    date(&lab.blog, &old, 900).await;
    lab.set(&old, "body", json!("<p>Newer</p>")).await;
    lab.check("another date").await;
    assert!(is_small(&mut lab, &old, "a word at the new place").await);
    // Far from each other: only the pages between them have others, not the first.
    for (ours, theirs) in [("post-10", "post-71"), ("pt-br/post-12", "pt-br/post-93")] {
        let ours = lab.blog.id(&lab.blog.posts, ours).await;
        let theirs = lab.blog.id(&lab.blog.posts, theirs).await;
        lab.set(&ours, "author", json!(bob)).await;
        lab.set(&theirs, "author", json!(ann)).await;
        let before = lab.blog.env.short;
        lab.check("two that are far from each other").await;
        assert_eq!(lab.blog.env.short, before + 1, "looked at all");
    }
}

/// The lists of an author go by date in each language, so only the pages are asked
/// where the post is or was, and those that count from there.
#[tokio::test]
async fn a_post_of_somebody_with_many_comes_and_goes_in_each_language() {
    async fn small(lab: &mut Lab, what: &str) {
        let before = lab.blog.env.short;
        lab.check(what).await;
        assert_eq!(lab.blog.env.short, before + 1, "{what}: looked at all");
    }
    let mut lab = Lab::with(90, false, true).await;
    let pool = lab.blog.env.pool.clone();
    let ann = lab.blog.id(&lab.blog.people, "ann").await;
    let ana = lab.blog.id(&lab.blog.people, "pt-br/ann").await;
    let bob = lab.blog.id(&lab.blog.people, "bob").await;
    for there in ["people/ann/page/4", "pt-br/people/ann/page/2"] {
        let there = format!("{there}/index.html");
        assert!(lab.blog.has(&there), "too few posts for this test: {there}");
    }
    let new = lab.blog.post(90).await;
    lab.set(&new, "author", json!(ann)).await;
    small(&mut lab, "a new post").await;
    let said = lab.blog.translate(&new, true).await.unwrap();
    small(&mut lab, "it is translated").await;
    // The other id of the same author.
    lab.set(&said, "author", json!(ana)).await;
    small(&mut lab, "by the author in that language").await;
    assert!(lab
        .blog
        .read("pt-br/people/ann/index.html")
        .contains("post-90"));
    lab.set(&new, "author", json!(ana)).await;
    small(&mut lab, "the original too").await;
    assert!(lab.blog.read("people/ann/index.html").contains("post-90"));

    for (slug, what) in [
        ("post-0", "the oldest"),
        ("post-44", "one in the middle"),
        ("pt-br/post-42", "one in the middle in the other language"),
        ("pt-br/post-90", "the newest there"),
    ] {
        let id = lab.blog.id(&lab.blog.posts, slug).await;
        unpublish(&lab.blog, &id).await;
        small(&mut lab, &format!("{what} goes offline")).await;
        published::publish_item(&pool, &id).await.unwrap();
        small(&mut lab, &format!("{what} is back")).await;
        lab.set(&id, "author", json!(bob)).await;
        small(&mut lab, &format!("{what} is of somebody else")).await;
        date(&lab.blog, &id, 900).await;
        lab.set(&id, "body", json!("<p>Newer</p>")).await;
        small(&mut lab, &format!("{what} has another date")).await;
        lab.trash(&id).await;
        small(&mut lab, &format!("{what} is deleted")).await;
    }
}

#[tokio::test]
async fn a_post_that_names_one_that_is_offline_is_a_small_publish() {
    let mut lab = Lab::new(6).await;
    let post = lab.blog.id(&lab.blog.posts, "post-3").await;
    let author = lab.blog.id(&lab.blog.people, "ann").await;
    lab.set(&post, "author", json!(author)).await;
    lab.check("it names somebody").await;
    unpublish(&lab.blog, &author).await;
    lab.check("who goes offline").await;
    for text in ["one", "two"] {
        assert!(is_small(&mut lab, &post, text).await, "{text}");
    }
}

/// What the library says of a file is looked up by the pages and items that show
/// it, so the next post of somebody else needs no look at the whole site.
#[tokio::test]
async fn a_file_with_another_alt_text_or_name_is_a_small_publish() {
    async fn small(lab: &mut Lab, what: &str) -> usize {
        let before = lab.blog.env.short;
        let report = lab.check(what).await;
        assert_eq!(lab.blog.env.short, before + 1, "{what}: looked at all");
        report.rendered
    }
    async fn whole(lab: &mut Lab, what: &str) {
        let before = lab.blog.env.short;
        lab.check(what).await;
        assert_eq!(lab.blog.env.short, before, "{what}");
    }
    let mut lab = Lab::new(6).await;
    let [doc, film, words] = lab.files.clone();
    let [a, c, d] = ["a", "c", "d"].map(|one| one.repeat(64));

    lab.describe(&d, "On no page").await;
    assert_eq!(small(&mut lab, "a file that nobody shows").await, 0);
    lab.describe(&a, "A garden").await;
    assert!(small(&mut lab, "a picture on pages and in posts").await >= 4);
    for page in ["page-0", "page-2", "blog/post-3"] {
        let html = lab.blog.read(&format!("{page}/index.html"));
        assert!(html.contains("alt=\"A garden\""), "{page}");
    }
    let post = lab.blog.id(&lab.blog.posts, "post-4").await;
    let text = format!("<p>x</p><img src=\"/media/{c}.jpg\">");
    lab.set(&post, "body", json!(text)).await;
    lab.describe(&c, "In a text").await;
    small(&mut lab, "a picture that comes to a post").await;
    lab.describe(&c, "In a text, corrected").await;
    small(&mut lab, "and is described again").await;
    lab.call(&a, "garden.jpg").await;
    small(&mut lab, "the name of a picture").await;
    lab.call(&film, "tour.mp4").await;
    small(&mut lab, "the name of a film").await;
    lab.delete_or_add(&d).await;
    small(&mut lab, "a file that nobody showed is deleted").await;

    // Visitors get it under that name, which is in a file for the whole site.
    lab.call(&doc, "Menu for summer.pdf").await;
    small(&mut lab, "the name of a document").await;
    assert!(lab.blog.read("_headers").contains("Menu for summer.pdf"));
    // The site has one file more then, or one less.
    lab.captions(Some("English")).await;
    whole(&mut lab, "captions").await;
    assert!(lab.blog.has(&format!("media/{words}.vtt")));
    lab.captions(None).await;
    whole(&mut lab, "no captions").await;
    assert!(!lab.blog.has(&format!("media/{words}.vtt")));
    lab.delete_or_add(&a).await;
    whole(&mut lab, "a picture that pages show is deleted").await;
    assert!(!lab.blog.has(&format!("media/{a}.jpg")));
    lab.delete_or_add(&a).await;
    whole(&mut lab, "and is back").await;
    let other = lab.blog.id(&lab.blog.posts, "post-1").await;
    assert!(is_small(&mut lab, &other, "after all of it").await);
}

/// Rich text shows all sizes of a picture, also when it names a small one, and no
/// matter whether only that page is made or all of them.
#[tokio::test]
async fn a_small_copy_in_a_text_keeps_the_other_sizes() {
    let mut lab = Lab::new(6).await;
    let small = "e".repeat(64);
    let sizes = format!("srcset=\"/media/{small}-480.jpg 480w");
    // Something that a small publish does not read has the same picture.
    let entry = json!({ "title": "Entry", "cover": small });
    lab.blog.add(&lab.hidden, "entry", entry).await;
    lab.check("an entry with the picture").await;
    assert!(lab.blog.read("archive/index.html").contains(&sizes));
    let before = lab.blog.env.short;
    for file in ["b".repeat(64), small] {
        lab.describe(&file, "Another one").await;
        lab.check(&file).await;
        let html = lab.blog.read("archive/index.html");
        assert!(html.contains(&sizes), "{file}: {html}");
    }
    assert_eq!(lab.blog.env.short, before + 2);

    let about = lab.blog.env.f.about_id.clone();
    for words in ["One", "Two"] {
        let before = lab.blog.env.short;
        lab.blog.design(&about, page_of(&[small_copy(words)])).await;
        if words == "One" {
            let all = gesso_db::live_log::look_at_all(&lab.blog.env.pool);
            all.await.unwrap();
        }
        lab.check(words).await;
        assert_eq!(lab.blog.env.short > before, words == "Two", "{words}");
        let html = lab.blog.read("about/index.html");
        assert!(html.contains(&sizes), "{words}: {html}");
    }
}

/// An old address leads to a post that goes offline, moves, or comes back, and
/// others link to it.
#[tokio::test]
async fn a_post_with_an_old_address_comes_and_goes_in_a_small_publish() {
    async fn small(lab: &mut Lab, what: &str) -> usize {
        let before = lab.blog.env.short;
        let report = lab.check(what).await;
        assert_eq!(lab.blog.env.short, before + 1, "{what}: looked at all");
        report.rendered
    }
    async fn whole(lab: &mut Lab, what: &str) {
        let before = lab.blog.env.short;
        lab.check(what).await;
        assert_eq!(lab.blog.env.short, before, "{what}");
    }
    let mut lab = Lab::new(8).await;
    let id = lab.blog.id(&lab.blog.posts, "post-3").await;
    let other = lab.blog.id(&lab.blog.posts, "post-6").await;
    let pool = lab.blog.env.pool.clone();
    let rename = async |lab: &Lab, slug: &str| {
        let slug = |item: &mut Item| item.slug = slug.into();
        lab.blog.edit(&id, slug, true).await;
    };
    let link = |to: &str| json!(format!("<p><a href=\"{to}\">There</a></p>"));

    lab.lead("2024/three.html", &id).await;
    lab.lead("?p=3", &id).await;
    small(&mut lab, "addresses from the site before").await;
    assert!(lab.blog.read("2024/three.html").contains("/blog/post-3/"));
    lab.set(&other, "body", link("/blog/post-3/")).await;
    small(&mut lab, "a link to it").await;

    rename(&lab, "moved").await;
    small(&mut lab, "another address").await;
    assert!(lab
        .blog
        .read("blog/post-3/index.html")
        .contains("/blog/moved/"));
    assert!(lab.blog.read("2024/three.html").contains("/blog/moved/"));
    let html = lab.blog.read("blog/post-6/index.html");
    assert!(html.contains("href=\"/blog/moved/\""), "{html}");

    unpublish(&lab.blog, &id).await;
    small(&mut lab, "it goes offline").await;
    for gone in [
        "blog/moved/index.html",
        "blog/post-3/index.html",
        "2024/three.html",
    ] {
        assert!(!lab.blog.has(gone), "{gone}");
    }
    assert!(!lab.blog.has("_redirects"));
    let html = lab.blog.read("blog/post-6/index.html");
    assert!(!html.contains("/blog/moved/"), "{html}");
    published::publish_item(&pool, &id).await.unwrap();
    small(&mut lab, "and is back").await;
    assert!(lab
        .blog
        .read("_redirects")
        .contains("/2024/three.html /blog/moved/"));

    rename(&lab, "post-3").await;
    small(&mut lab, "at the first address").await;
    assert!(lab
        .blog
        .read("blog/moved/index.html")
        .contains("/blog/post-3/"));
    lab.trash(&id).await;
    small(&mut lab, "in the trash").await;
    // Somebody else gets its address, and later it goes for good.
    let slug = |item: &mut Item| item.slug = "post-3".into();
    lab.blog.edit(&other, slug, true).await;
    small(&mut lab, "somebody else has the address").await;
    lab.purge(&id).await;
    small(&mut lab, "gone for good").await;

    // Two of them have the same file. The first one has it, until it goes.
    lab.lead("2025/old", &other).await;
    small(&mut lab, "an old address").await;
    lab.lead(
        "2025/old/index.html",
        &lab.blog.id(&lab.blog.posts, "post-1").await,
    )
    .await;
    small(&mut lab, "another one for the same file").await;
    for source in ["2025/old", "2025/old/index.html"] {
        assert!(lab.blog.has("2025/old/index.html"));
        let gone = sqlx::query("DELETE FROM redirects WHERE source = ?").bind(source);
        gone.execute(&pool).await.unwrap();
        small(&mut lab, "one of the two goes").await;
    }

    // The page there hides it, until it goes.
    let fifth = lab.blog.id(&lab.blog.posts, "post-5").await;
    lab.lead("blog/post-5/index.html", &other).await;
    small(&mut lab, "an old address where a post is").await;
    assert!(lab.blog.read("blog/post-5/index.html").contains("<h"));
    unpublish(&lab.blog, &fifth).await;
    small(&mut lab, "and the post goes").await;
    let html = lab.blog.read("blog/post-5/index.html");
    assert!(html.contains("url=/blog/post-3/"), "{html}");
    published::publish_item(&pool, &fifth).await.unwrap();
    small(&mut lab, "and is back there").await;

    // A folder in the way of this one is there already, so it gets no file.
    lab.lead("Blog/Three", &other).await;
    small(&mut lab, "an old address like a page").await;
    // A disk can take this for something else that comes or goes.
    lab.lead("Old/Three", &other).await;
    whole(&mut lab, "an old address in other letters").await;
    lab.lead("blog/post-6/sub", &other).await;
    small(&mut lab, "and one below another").await;
    lab.blog.env.is_whole("at the end").await;
}

/// Only the text of these pages has a link to an old address, and no list has them.
/// When there are more than a small publish looks at, all of them are looked at.
#[tokio::test]
async fn pages_with_a_link_to_an_old_address_follow_it_few_or_many() {
    let mut blog = Blog::new(0).await;
    let site = blog.env.f.site_id.clone();
    let plain = "UPDATE sites SET settings_json = '{\"base_url\":\"https://acme.test\"}'
         WHERE id = ?";
    blog.env.sql(plain, &site).await;
    let people = blog.people.clone();
    let about = field(&people.id, "about", FieldType::RichText, json!({}));
    let about = gesso_db::collections::create_field(&blog.env.pool, about);
    about.await.unwrap();
    let about = json!({ "collection": "people", "field": "about" });
    let person = page_of(&[node("a", "rich-text", about)]);
    blog.template(&people, person).await;
    let about = json!("<p><a href=\"/before\">There</a></p>");
    let ann = blog.id(&people, "ann").await;
    blog.edit(&ann, put("about", about.clone()), true).await;
    let to = Target::item(&ann);
    let lead = gesso_db::redirects::add(&blog.env.pool, &site, "before", &to);
    lead.await.unwrap();
    // The last one of each by its address.
    for (names, last, is_small) in [(0..9, 8, true), (9..162, 99, false)] {
        let last = format!("people/name-{last}/index.html");
        for n in names {
            let name = format!("name-{n}");
            let data = json!({ "title": name, "about": about });
            blog.add(&people, &name, data).await;
        }
        blog.env.check("more of them").await;
        blog.env.trusted = true;
        assert!(blog.read(&last).contains("/people/ann/"));
        unpublish(&blog, &ann).await;
        let before = blog.env.short;
        blog.env.check("it leads nowhere").await;
        assert_eq!(blog.env.short > before, is_small);
        assert!(!blog.read(&last).contains("/people/ann/"));
        let back = published::publish_item(&blog.env.pool, &ann).await;
        back.unwrap();
        blog.env.check("and is back").await;
    }
}

/// The site before had pages at `/news/page/2/` too, and a list gets as long as that.
#[tokio::test]
async fn a_list_grows_to_where_an_old_address_is() {
    let mut blog = blog(4).await;
    let first = blog.id(&blog.posts, "post-0").await;
    let index = sqlx::query_scalar("SELECT published_slug FROM pages WHERE id = ?");
    let index: String = index
        .bind(&blog.index)
        .fetch_one(&blog.env.pool)
        .await
        .unwrap();
    blog.design(
        &blog.index,
        page_of(&[list("all", "articles", json!({ "per_page": 4 }))]),
    )
    .await;
    let old = format!("{index}/page/2");
    let (site, to) = (blog.env.f.site_id.clone(), Target::item(&first));
    let lead = gesso_db::redirects::add(&blog.env.pool, &site, &old, &to);
    lead.await.unwrap();
    blog.env.check("an old address").await;
    let file = format!("{old}/index.html");
    assert!(blog.read(&file).contains("/blog/post-0/"));
    let id = blog.post(4).await;
    blog.env.check("a page more").await;
    assert!(blog.read(&file).contains("Post "));
    unpublish(&blog, &id).await;
    blog.env.check("a page less").await;
    assert!(!blog.read(&file).contains("Post "));
    blog.env.is_whole("at the end").await;
}

/// The only picture of a post goes with it, unless something else has it.
#[tokio::test]
async fn a_picture_goes_offline_with_its_post() {
    let mut lab = Lab::new(6).await;
    let post = lab.blog.id(&lab.blog.posts, "post-3").await;
    let pool = lab.blog.env.pool.clone();
    let c = "c".repeat(64);
    let about = lab.blog.env.f.about_id.clone();
    let on_page = page_of(&[
        json!({ "id": "i", "kind": "image", "props": { "src": format!("/media/{c}.jpg") } }),
    ]);
    lab.set(&post, "cover", json!(c)).await;
    lab.check("a picture of its own").await;
    for (what, stays, small) in [
        ("only there", false, true),
        ("on a page too", true, true),
        ("it is a film now", false, true),
    ] {
        match what {
            "on a page too" => lab.blog.design(&about, on_page.clone()).await,
            "it is a film now" => {
                let words = json!({ "id": "w", "kind": "text", "text": "Words" });
                lab.blog.design(&about, page_of(&[words])).await;
                lab.check("the page without it").await;
                let film = "UPDATE media SET kind = 'video' WHERE id = ?";
                lab.blog.env.sql(film, &c).await;
            }
            _ => {}
        }
        lab.check(what).await;
        let before = lab.blog.env.short;
        unpublish(&lab.blog, &post).await;
        lab.check(&format!("{what}, offline")).await;
        assert_eq!(lab.blog.env.short > before, small, "{what}");
        assert_eq!(lab.blog.has(&format!("media/{c}.jpg")), stays, "{what}");
        // Nobody can publish a film as the picture of a post.
        if what != "it is a film now" {
            published::publish_item(&pool, &post).await.unwrap();
            lab.check(&format!("{what}, back")).await;
            assert!(lab.blog.has(&format!("media/{c}.jpg")), "{what}");
        }
    }
}

/// The first ones by name have a rule in `_headers`, in tests three, and five are
/// known. Every fifth publish in a test is followed by a look at the whole site, and
/// after that five are known again.
#[tokio::test]
async fn documents_come_and_go_in_small_publishes() {
    let mut lab = Lab::new(8).await;
    let env = &lab.blog.env;
    // The archive has the first one.
    let mut papers = Vec::new();
    for n in 4..10 {
        let name = format!("Paper {n}.pdf");
        papers.push(linked_files::add(&env.pool, &env.media_dir, n, "pdf", &name).await);
    }
    let film = linked_files::add(&env.pool, &env.media_dir, 20, "mp4", "tour.mp4").await;
    let none = String::new();
    let link = |src: &str| json!(format!("<p><a href=\"{src}\">This</a></p>"));
    let [p4, p5, p6, p7, p8, p9] = papers.try_into().unwrap();
    for (what, post, src, small, rules) in [
        ("a film", 5, &film, true, &[][..]),
        ("the second", 1, &p5, true, &[5]),
        ("the third", 2, &p6, true, &[5, 6]),
        ("one too many", 3, &p7, true, &[5, 6]),
        ("one before the others", 4, &p4, true, &[4, 5]),
        ("one more than are known", 6, &p8, true, &[4, 5]),
        ("and another one", 7, &p9, true, &[4, 5]),
        ("the last one that is known goes", 3, &none, true, &[4, 5]),
        ("one with a rule goes", 4, &none, true, &[5, 6]),
        ("nobody knows the next one", 1, &none, false, &[6, 8]),
        ("there are three", 6, &none, true, &[6, 9]),
        ("there are two", 2, &none, true, &[9]),
        ("there is one", 7, &none, true, &[]),
        ("no film", 5, &none, true, &[]),
    ] {
        let post = lab.blog.id(&lab.blog.posts, &format!("post-{post}")).await;
        lab.set(&post, "body", link(src)).await;
        let before = lab.blog.env.short;
        lab.check(what).await;
        assert_eq!(lab.blog.env.short > before, small, "{what}");
        let headers = lab.blog.read("_headers");
        let has: Vec<i32> = (4..10)
            .filter(|n| headers.contains(&format!("\"Paper {n}.pdf\"")))
            .collect();
        assert_eq!(has, rules, "{what}");
        if !src.is_empty() {
            assert!(lab.blog.has(&src[1..]), "{what}");
        }
    }
    for src in [p4, p5, p6, p7, p8, p9, film] {
        assert!(!lab.blog.has(&src[1..]), "{src} is left");
    }
}

/// They go with their film, unless something else has them.
#[tokio::test]
async fn captions_go_with_their_film_and_stay_with_another_one() {
    let mut lab = Lab::new(6).await;
    let env = &lab.blog.env;
    let film = linked_files::add(&env.pool, &env.media_dir, 20, "mp4", "tour.mp4").await;
    let other = linked_files::add(&env.pool, &env.media_dir, 21, "vtt", "tour.vtt").await;
    let caption = gesso_db::media::Caption {
        media_id: other[7..][..64].to_owned(),
        language: "en".into(),
        label: "English".into(),
        is_default: false,
    };
    let mut conn = env.pool.acquire().await.unwrap();
    gesso_db::media::set_captions_in(&mut conn, &film[7..][..64], &[caption])
        .await
        .unwrap();
    drop(conn);
    // The film in the archive has them, and a post links to them.
    lab.captions(Some("English")).await;
    let words = format!("/media/{}.vtt", lab.files[2]);
    let post = lab.blog.id(&lab.blog.posts, "post-2").await;
    for (what, src, there) in [
        ("words", &words, [true, false, false]),
        ("a film", &film, [true, true, true]),
        ("nothing", &String::new(), [true, false, false]),
    ] {
        let text = json!(format!("<p><a href=\"{src}\">This</a></p>"));
        lab.set(&post, "body", text).await;
        lab.check(what).await;
        let has = [&words, &film, &other].map(|src| lab.blog.has(&src[1..]));
        assert_eq!(has, there, "{what}");
    }
}

/// What they say of documents is something else, and the rest of it still counts.
#[tokio::test]
async fn documents_of_the_versions_before_are_looked_up_again() {
    let mut lab = Lab::new(6).await;
    let post = lab.blog.id(&lab.blog.posts, "post-3").await;
    let cache = out_dir::cache_file(&lab.blog.env.live()).unwrap();
    let options = SqliteConnectOptions::new().filename(&cache);
    let mut conn = options.connect().await.unwrap();
    let old = "UPDATE meta SET v = json_set(json_remove(v, '$.documents'), '$.downloads', 'x')
         WHERE k = 'whole'";
    let old = sqlx::query(old).execute(&mut conn).await.unwrap();
    assert_eq!(old.rows_affected(), 1);
    conn.close().await.unwrap();
    lab.set(&post, "title", json!("After an update")).await;
    let before = lab.blog.env.short;
    let report = lab.check("the store of a version before").await;
    assert_eq!(lab.blog.env.short, before, "looked at a part only");
    assert!(report.rendered < report.pages, "{}", report.rendered);
    assert!(is_small(&mut lab, &post, "after that").await);
}

/// The stores of the versions before do not say which file or which link is on
/// which page. The first build after an update looks at everything, as it does for
/// another program, and the next one is small again.
#[tokio::test]
async fn a_store_of_the_versions_before_is_taken_along() {
    let mut lab = Lab::new(6).await;
    let post = lab.blog.id(&lab.blog.posts, "post-3").await;
    let cache = out_dir::cache_file(&lab.blog.env.live()).unwrap();
    let whole = [
        "DROP TABLE links; DROP TABLE uses; PRAGMA user_version = 3;",
        "DROP TABLE links; PRAGMA user_version = 4;",
    ];
    // Only what a site with several languages needs came after this one.
    let small = "PRAGMA user_version = 5;";
    for (nr, old) in whole.into_iter().chain([small]).enumerate() {
        let options = SqliteConnectOptions::new().filename(&cache);
        let mut conn = options.connect().await.unwrap();
        let ties = "DROP TABLE ties; ALTER TABLE families DROP COLUMN folder;";
        let old = format!("{ties} {old}");
        let sql = sqlx::raw_sql(sqlx::AssertSqlSafe(old.clone()));
        sql.execute(&mut conn).await.unwrap();
        conn.close().await.unwrap();
        let alt = format!("After update {nr}");
        lab.describe(&"b".repeat(64), &alt).await;
        let before = lab.blog.env.short;
        lab.check(&old).await;
        let is_whole = usize::from(!old.ends_with(small));
        assert_eq!(lab.blog.env.short, before + 1 - is_whole);
        let html = lab.blog.read("page-1/index.html");
        assert!(html.contains(&format!("alt=\"{alt}\"")), "{html}");
        assert!(is_small(&mut lab, &post, &alt).await);
        lab.lead(&format!("before-{nr}"), &post).await;
        unpublish(&lab.blog, &post).await;
        let before = lab.blog.env.short;
        lab.check("offline").await;
        assert_eq!(lab.blog.env.short, before + 1);
        published::publish_item(&lab.blog.env.pool, &post)
            .await
            .unwrap();
        lab.check("back").await;
    }
}

/// Publish as the server does when it knows the folder.
async fn publish(blog: &Blog) -> PublishReport {
    let live = blog.env.live();
    let steps = Steps {
        trusted: true,
        ..Steps::default()
    };
    let mut req = request(&live, &blog.env.tmp.path().join("data"));
    req.base_url = None;
    req.media_dir = Some(blog.env.media_dir.clone());
    req.incremental = true;
    let done = Box::pin(publish_in_steps(&blog.env.pool, req, steps)).await;
    done.unwrap().report
}

/// What somebody else does while a publish reads.
#[derive(Default)]
struct Meanwhile {
    /// How often a connection is asked for until then, 0 for never.
    left: AtomicUsize,
    /// How often one was asked for.
    asked: AtomicUsize,
    /// Then, and every time after it.
    always: AtomicBool,
}

impl Meanwhile {
    /// Whether it is now.
    fn now(&self) -> bool {
        self.asked.fetch_add(1, SeqCst);
        let left = self.left.load(SeqCst);
        self.left.store(left.saturating_sub(1), SeqCst);
        left == 1 || (left == 0 && self.always.load(SeqCst))
    }
}

/// The blog on a database whose connection does `sql` with `id`, when its time has
/// come, before somebody gets it: between two things that a publish reads.
async fn beside(blog: &mut Blog, sql: &'static str, id: &str) -> Arc<Meanwhile> {
    let file = blog.env.tmp.path().join("beside.db");
    let mut conn = blog.env.pool.acquire().await.unwrap();
    fs::write(&file, conn.serialize(None).await.unwrap()).unwrap();
    drop(conn);
    let meanwhile = Arc::new(Meanwhile::default());
    let (when, id) = (meanwhile.clone(), id.to_owned());
    let pool = SqlitePoolOptions::new().max_connections(1);
    let pool = pool.before_acquire(move |conn, _| {
        let id = when.now().then(|| id.clone());
        Box::pin(async move {
            if let Some(id) = id {
                sqlx::query(sql).bind(id).execute(conn).await?;
            }
            Ok(true)
        })
    });
    let options = SqliteConnectOptions::new().filename(file);
    blog.env.pool = pool.connect_with(options).await.unwrap();
    meanwhile
}

/// Somebody takes a post offline between any two things that a publish of another
/// one reads. One page of a long list may not have what its neighbour lacks: the
/// next publish would not look at both.
#[tokio::test]
async fn a_post_that_goes_while_another_is_published_is_in_no_list() {
    let mut blog = blog(18).await;
    let own = blog.id(&blog.posts, "post-2").await;
    let other = blog.id(&blog.posts, "post-16").await;
    let offline = "UPDATE items SET published_slug = NULL, published_data_json = NULL,
         published_seo_json = NULL, published_at = NULL WHERE id = ?";
    let meanwhile = beside(&mut blog, offline, &other).await;
    let mut quiet = 0;
    let mut left_out = Vec::new();
    for at in 1.. {
        match at % 2 {
            1 => unpublish(&blog, &own).await,
            _ => drop(published::publish_item(&blog.env.pool, &own).await.unwrap()),
        }
        meanwhile.asked.store(0, SeqCst);
        meanwhile.left.store(at, SeqCst);
        let live = blog.env.live();
        let first = blog.env.publish(&live, true).await;
        assert!(first.changed && first.files.is_empty(), "{at}");
        if meanwhile.left.swap(0, SeqCst) > 0 {
            quiet = meanwhile.asked.load(SeqCst);
            break;
        }
        if blog.has("blog/post-16/index.html") {
            left_out.push(at);
        }
        blog.env.publish(&live, true).await;
        blog.env.is_whole(&format!("at {at}")).await;
        published::publish_item(&blog.env.pool, &other)
            .await
            .unwrap();
        assert!(blog.env.publish(&live, true).await.files.is_empty());
    }
    assert!(quiet > 10, "{quiet}");
    // And nothing is read after the last look at what changed.
    assert!(left_out.is_empty(), "not in the same publish: {left_out:?}");
}

/// Somebody changes something before everything that a publish reads. It comes to
/// an end all the same, and the next one has the rest.
#[tokio::test]
async fn a_publish_ends_also_when_others_never_do() {
    let mut blog = blog(8).await;
    let post = blog.id(&blog.posts, "post-3").await;
    // The date stays: each other one is a place in the lists to look at.
    let words = "UPDATE items SET published_data_json =
         json_set(published_data_json, '$.title', hex(randomblob(4))) WHERE id = ?";
    let meanwhile = beside(&mut blog, words, &post).await;
    let live = blog.env.live();
    meanwhile.always.store(true, SeqCst);
    let whole = blog.env.publish(&live, true).await;
    assert!(!whole.files.is_empty(), "it was a small one");
    meanwhile.always.store(false, SeqCst);
    small(&mut blog, "the next one").await;
    blog.env.is_whole("after it").await;
}

/// The store can be opened, and a part of it is not readable.
#[tokio::test]
async fn a_store_that_is_broken_inside_is_not_in_the_way() {
    const PAGE: usize = 4096;
    let mut lab = Lab::new(14).await;
    let post = lab.blog.id(&lab.blog.posts, "post-3").await;
    let cache = out_dir::cache_file(&lab.blog.env.live()).unwrap();
    for part in 1..8 {
        let mut bytes = fs::read(&cache).unwrap();
        let pages = bytes.len() / PAGE;
        bytes[pages * part / 8 * PAGE..pages * (part + 1) / 8 * PAGE].fill(0x5A);
        fs::write(&cache, &bytes).unwrap();
        lab.set(&post, "title", json!(format!("Title {part}")))
            .await;
        publish(&lab.blog).await;
        let page = lab.blog.read("blog/post-3/index.html");
        assert!(page.contains(&format!("Title {part}")), "{part}");
        // Another store is there, or this one is as good as another one.
        lab.blog.env.check(&format!("part {part}")).await;
        fs::remove_file(&cache).unwrap();
        publish(&lab.blog).await;
        assert!(is_small(&mut lab, &post, &format!("after {part}")).await);
    }
}

/// The power went off after the last publish. All files are there, but the one
/// that says which build it is, is from before.
#[tokio::test]
async fn the_folder_says_which_build_it_is_after_a_power_cut() {
    let mut lab = Lab::new(6).await;
    let live = lab.blog.env.live();
    let manifest = live.join(out_dir::MANIFEST);
    let old = fs::read(&manifest).unwrap();
    let post = lab.blog.id(&lab.blog.posts, "post-3").await;
    assert!(is_small(&mut lab, &post, "again").await);
    let new = fs::read(&manifest).unwrap();
    assert!(old != new);
    fs::write(&manifest, &old).unwrap();
    out_dir::begin(&live).unwrap();
    publish(&lab.blog).await;
    assert!(fs::read(&manifest).unwrap() == new);
    assert!(!out_dir::is_unfinished(&live));
    assert!(is_small(&mut lab, &post, "and again").await);
}
