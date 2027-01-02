//! Pages of items: templates, lists over several pages, feeds, and that an
//! edit rebuilds only what shows it.

use super::incremental::Env;
use super::*;
use gesso_core::content::{Collection, Field, FieldType, Item, ItemStatus, Settings};
use gesso_db::{collections, items, pages};
use serde_json::{Map, Value};

/// Posts with an author and tags at `/blog/`, people at `/people/`, tags at
/// `/tags/`, and a front page with the newest posts.
pub(super) struct Blog {
    pub env: Env,
    pub posts: Collection,
    pub people: Collection,
    pub tags: Collection,
    /// The page that lists all posts, three at a time.
    pub index: String,
}

fn settings(of: Value) -> Settings {
    serde_json::from_value(of).unwrap()
}

pub(super) fn node(id: &str, kind: &str, binding: Value) -> Value {
    json!({ "id": id, "kind": kind, "binding": binding })
}

pub(super) fn list(id: &str, collection: &str, config: Value) -> Value {
    json!({ "id": id, "kind": "collection-list",
        "binding": { "collection": collection, "list": config },
        "children": [
            node(&format!("{id}-t"), "link", json!({ "collection": collection, "field": "$title",
                "props": { "href": "$url" } })),
            node(&format!("{id}-a"), "text", json!({ "collection": collection, "field": "author" }))
        ] })
}

pub(super) fn page_of(children: &[Value]) -> Value {
    json!({ "id": "root", "kind": "page", "children": children })
}

impl Blog {
    pub async fn new(posts: usize) -> Self {
        let env = Env::with(3).await;
        let site = env.f.site_id.clone();
        env.sql(
            "UPDATE sites SET settings_json = '{\"base_url\":\"https://acme.test\",\"search\":true}'
             WHERE id = ?",
            &site,
        )
        .await;
        let make = |slug: &str, route: &str, own: Value, fields: Vec<(&str, FieldType, Value)>| {
            let id = new_id();
            let fields: Vec<Field> = fields
                .into_iter()
                .map(|(key, field_type, options)| Field {
                    id: new_id(),
                    collection_id: id.clone(),
                    name: key.into(),
                    key: key.into(),
                    field_type,
                    options: serde_json::from_value(options).unwrap(),
                    ..Field::default()
                })
                .collect();
            let collection = Collection {
                id,
                site_id: site.clone(),
                name: slug.into(),
                slug: slug.into(),
                route: Some(route.into()),
                title_field: Some("title".into()),
                settings: settings(own),
                ..Collection::default()
            };
            (collection, fields)
        };
        let title = || ("title", FieldType::Text, json!({}));
        let all = [
            make("people", "people", json!({}), vec![title()]),
            make("topics", "tags", json!({}), vec![title()]),
            make(
                "articles",
                "blog",
                json!({ "feed": true, "feed_full": true }),
                vec![
                    title(),
                    ("intro", FieldType::LongText, json!({})),
                    ("body", FieldType::RichText, json!({})),
                    ("cover", FieldType::Image, json!({})),
                    (
                        "author",
                        FieldType::Reference,
                        json!({ "collection": "people" }),
                    ),
                    (
                        "tags",
                        FieldType::MultiRef,
                        json!({ "collection": "topics" }),
                    ),
                ],
            ),
        ];
        let mut tx = gesso_db::begin_immediate(&env.pool).await.unwrap();
        for (collection, fields) in &all {
            collections::create_with_fields_in(&mut tx, collection, fields)
                .await
                .unwrap();
        }
        tx.commit().await.unwrap();
        let [people, tags, articles] = all.map(|(collection, _)| collection);
        let index = fixture::page(
            &env.pool,
            &site,
            "blog",
            "Blog",
            page_of(&[list("all", "articles", json!({ "per_page": 3 }))]),
        )
        .await;
        let home = fixture::page(
            &env.pool,
            &site,
            "news",
            "News",
            page_of(&[list("new", "articles", json!({ "limit": 2 }))]),
        )
        .await;
        for id in [&index, &home] {
            published::publish_page(&env.pool, id).await.unwrap();
        }
        let blog = Self {
            env,
            posts: articles,
            people,
            tags,
            index,
        };
        for name in ["ann", "bob"] {
            blog.add(&blog.people, name, json!({ "title": name })).await;
            blog.add(
                &blog.tags,
                &format!("about-{name}"),
                json!({ "title": name }),
            )
            .await;
        }
        for n in 0..posts {
            // Ids of one millisecond have no order, and it is what they sort by.
            tokio::time::sleep(std::time::Duration::from_millis(2)).await;
            blog.post(n).await;
        }
        blog
    }

    pub async fn add(&self, to: &Collection, slug: &str, data: Value) -> String {
        let item = Item {
            id: new_id(),
            collection_id: to.id.clone(),
            slug: slug.into(),
            data: data.as_object().unwrap().clone(),
            status: ItemStatus::Published,
            ..Item::default()
        };
        items::create(&self.env.pool, item).await.unwrap().id
    }

    pub async fn post(&self, n: usize) -> String {
        let (author, tag) = if n.is_multiple_of(2) {
            ("ann", "about-ann")
        } else {
            ("bob", "about-bob")
        };
        let data = json!({
            "title": format!("Post {n}"),
            "intro": format!("Intro {n}"),
            "body": format!("<p>Body {n}</p>"),
            "cover": if n.is_multiple_of(3) { "a" } else { "b" }.repeat(64),
            "author": self.id(&self.people, author).await,
            "tags": [self.id(&self.tags, tag).await],
        });
        let id = self.add(&self.posts, &format!("post-{n}"), data).await;
        sqlx::query("UPDATE items SET first_published_at = ? WHERE id = ?")
            .bind(1_700_000_000_000_i64 + 86_400_000 * n as i64)
            .bind(&id)
            .execute(&self.env.pool)
            .await
            .unwrap();
        id
    }

    pub async fn id(&self, of: &Collection, slug: &str) -> String {
        sqlx::query_scalar("SELECT id FROM items WHERE collection_id = ? AND slug = ?")
            .bind(&of.id)
            .bind(slug)
            .fetch_one(&self.env.pool)
            .await
            .unwrap()
    }

    /// Change the draft of an item, and publish it when `live`.
    pub async fn edit(&self, id: &str, change: impl FnOnce(&mut Item), live: bool) {
        // What points at nothing any more is not taken.
        let stale = "UPDATE items SET data_json = json_remove(data_json, '$.related')
             WHERE id = ?1 AND EXISTS (SELECT 1 FROM json_each(data_json, '$.related') r
                 WHERE r.value NOT IN (SELECT id FROM items WHERE deleted_at IS NULL))";
        let stale = sqlx::query(stale).bind(id);
        stale.execute(&self.env.pool).await.unwrap();
        let mut item = items::get(&self.env.pool, id).await.unwrap().unwrap();
        change(&mut item);
        let mut tx = gesso_db::begin_immediate(&self.env.pool).await.unwrap();
        items::update_by(&mut tx, &item, &Default::default())
            .await
            .unwrap();
        tx.commit().await.unwrap();
        if live {
            published::publish_item(&self.env.pool, id).await.unwrap();
        }
    }

    /// Publish a template of `of`. The first one is used at once.
    /// Id of the template of `of`, and what is on it.
    pub async fn template_of(&self, of: &Collection) -> (String, Value) {
        let template = "SELECT id, published_tree_json FROM pages
             WHERE collection_id = ? AND page_kind = 'item_template'";
        let template = sqlx::query_as(template).bind(&of.id);
        let (id, tree): (String, String) = template.fetch_one(&self.env.pool).await.unwrap();
        (id, serde_json::from_str(&tree).unwrap())
    }

    /// One more thing at the end of the template of `of`.
    pub async fn add_to_template(&self, of: &Collection, more: &[Value]) {
        let (id, mut tree) = self.template_of(of).await;
        let children = tree["children"].as_array_mut().unwrap();
        children.extend(more.iter().cloned());
        self.design(&id, tree).await;
    }

    pub async fn template(&self, of: &Collection, tree: Value) -> String {
        let mut tx = gesso_db::begin_immediate(&self.env.pool).await.unwrap();
        let page = Page {
            id: new_id(),
            site_id: of.site_id.clone(),
            slug: String::new(),
            title: "Template".into(),
            tree: serde_json::from_value(tree).unwrap(),
            seo: Map::new(),
            updated_at: 0,
        };
        let page = pages::create_template_in(
            &mut tx,
            &of.id,
            page.with_new_ids(),
            gesso_db::Right::Design,
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        published::publish_page(&self.env.pool, &page.id)
            .await
            .unwrap();
        page.id
    }

    pub async fn design(&self, page: &str, tree: Value) {
        fixture::edit_draft(&self.env.pool, page, "Page", tree).await;
        published::publish_page(&self.env.pool, page).await.unwrap();
    }

    pub fn read(&self, file: &str) -> String {
        fs::read_to_string(self.env.live().join(file)).unwrap_or_else(|e| panic!("{file}: {e}"))
    }

    pub fn has(&self, file: &str) -> bool {
        self.env.live().join(file).is_file()
    }
}

pub(super) fn post_template() -> Value {
    page_of(&[
        node(
            "h",
            "heading",
            json!({ "collection": "articles", "field": "$title" }),
        ),
        node(
            "a",
            "link",
            json!({ "collection": "articles", "field": "author",
            "props": { "href": "author.$url" } }),
        ),
        node(
            "b",
            "text",
            json!({ "collection": "articles", "field": "body" }),
        ),
    ])
}

/// A page of a person or a tag with all posts that point at it.
fn with_posts(of: &str, field: &str) -> Value {
    page_of(&[
        node(
            "h",
            "heading",
            json!({ "collection": of, "field": "$title" }),
        ),
        list(
            "mine",
            "articles",
            json!({ "per_page": 2,
            "filter": [{ "field": field, "op": "contains", "value": "$current" }] }),
        ),
    ])
}

#[tokio::test]
async fn an_edit_renders_only_the_pages_that_show_it() {
    let mut blog = Blog::new(8).await;
    // Home, about, three plain ones, news, the blog in three parts, 8 posts,
    // 2 people and 2 tags.
    let first = blog.env.check("first").await;
    assert_eq!(first.pages, 6 + 3 + 8 + 4);
    assert!(!blog.env.check("nothing").await.changed);

    let old = blog.id(&blog.posts, "post-0").await;
    let body = |text: &'static str| {
        move |item: &mut Item| {
            item.data.insert("body".into(), json!(text));
        }
    };
    blog.edit(&old, body("<p>Draft</p>"), false).await;
    assert!(!blog.env.check("a draft").await.changed);
    blog.edit(&old, body("<p>New words</p>"), true).await;
    // Its own page, and the last part of the blog. Not the newest two.
    assert_eq!(blog.env.check("an old post").await.rendered, 2);
    assert!(blog.read("blog/post-0/index.html").contains("New words"));

    let newest = blog.id(&blog.posts, "post-7").await;
    blog.edit(&newest, body("<p>Newest</p>"), true).await;
    assert_eq!(blog.env.check("the newest post").await.rendered, 3);

    // Everything that shows the name: his four posts, their lists, his page.
    let bob = blog.id(&blog.people, "bob").await;
    let named = |item: &mut Item| {
        item.data.insert("title".into(), json!("Robert"));
    };
    blog.edit(&bob, named, true).await;
    assert_eq!(blog.env.check("an author").await.rendered, 1 + 4 + 3 + 1);
    assert!(blog.read("news/index.html").contains("Robert"));

    // Another post changes the first part of the blog and the one next to it.
    // The parts with the older ones are counted from the oldest and stay.
    blog.post(8).await;
    assert_eq!(blog.env.check("a new post").await.rendered, 1 + 2 + 1);
    assert!(!blog.has("blog/page/4/index.html"));
    blog.post(9).await;
    let grown = blog.env.check("a fourth part").await;
    assert_eq!(grown.rendered, 1 + 4 + 1);
    assert!(blog.has("blog/page/4/index.html"));

    let template = blog.template(&blog.posts, post_template()).await;
    assert_eq!(blog.env.check("a template").await.rendered, 10);
    let page = blog.read("blog/post-9/index.html");
    assert!(
        page.contains("<a href=\"/people/bob/\">Robert</a>"),
        "{page}"
    );
    fixture::edit_draft(&blog.env.pool, &template, "T", page_of(&[])).await;
    assert!(!blog.env.check("a draft of the template").await.changed);

    let mut conn = blog.env.pool.acquire().await.unwrap();
    for id in [&newest, &old] {
        published::unpublish_in(&mut conn, &Target::item(id))
            .await
            .unwrap();
    }
    drop(conn);
    blog.env.check("two posts offline").await;
    assert!(!blog.has("blog/post-7/index.html") && !blog.has("blog/page/4/index.html"));
}

#[tokio::test]
async fn author_and_tag_pages_list_their_posts_over_several_pages() {
    let mut blog = Blog::new(7).await;
    blog.template(&blog.people, with_posts("people", "author"))
        .await;
    blog.template(&blog.tags, with_posts("topics", "tags"))
        .await;
    blog.env.check("templates").await;
    let ann = blog.read("people/ann/index.html");
    assert!(ann.contains("Post 6") && ann.contains("Post 4") && !ann.contains("Post 5"));
    assert!(ann.contains("href=\"/people/ann/page/2/\" rel=\"next\""));
    let second = blog.read("people/ann/page/2/index.html");
    assert!(second.contains("Post 0") && !second.contains("Post 6"));
    assert!(second.contains("<link rel=\"prev\" href=\"https://acme.test/people/ann/\">"));
    assert!(!blog.has("people/bob/page/3/index.html"));
    assert!(blog.read("tags/about-bob/index.html").contains("Post 5"));

    // A post changes hands: both people and both tags stay right.
    let id = blog.id(&blog.posts, "post-6").await;
    let bob = blog.id(&blog.people, "bob").await;
    let given = |item: &mut Item| {
        item.data.insert("author".into(), json!(bob));
    };
    blog.edit(&id, given, true).await;
    // Post, blog, news, both people twice, the tag it has.
    assert_eq!(
        blog.env.check("another author").await.rendered,
        1 + 1 + 1 + 4 + 1
    );
    assert!(blog.read("people/bob/index.html").contains("Post 6"));
}

#[tokio::test]
async fn items_have_a_page_before_anybody_designs_one() {
    let mut blog = Blog::new(4).await;
    blog.env.check("first").await;
    let page = blog.read("blog/post-3/index.html");
    let main = page.split("<body>").nth(1).unwrap();
    for part in [
        "Post 3</h1>",
        "<time datetime=\"2023-11-17T22:13:20Z\">",
        "<a href=\"/people/bob/\">bob</a>",
        "<a href=\"/tags/about-bob/\">bob</a>",
        " src=\"/media/aaaa",
        "Intro 3",
        "<p>Body 3</p>",
    ] {
        assert!(main.contains(part), "{part} in {main}");
    }
    for tag in [
        "<title>Post 3</title>",
        "<meta name=\"description\" content=\"Intro 3\">",
        "<link rel=\"canonical\" href=\"https://acme.test/blog/post-3/\">",
        "<meta property=\"og:type\" content=\"article\">",
        "<meta property=\"article:section\" content=\"articles\">",
        "<link rel=\"alternate\" type=\"application/rss+xml\" title=\"Acme - articles\" href=\"https://acme.test/blog/feed.xml\">",
        "\"@type\":\"BreadcrumbList\"",
        "\"author\":[{\"@type\":\"Person\",\"name\":\"bob\",\"url\":\"https://acme.test/people/bob/\"}]",
    ] {
        assert!(page.contains(tag), "{tag} in {page}");
    }
    // The page above is part of the way.
    let trail = "{\"@type\":\"ListItem\",\"item\":\"https://acme.test/blog/\",\"name\":\"Blog\",\"position\":2}";
    assert!(page.contains(trail), "{page}");

    let person = blog.read("people/ann/index.html");
    assert!(person.contains("content=\"website\"") && !person.contains("article:"));

    let sitemap = blog.read("sitemap.xml");
    assert!(sitemap.contains("<loc>https://acme.test/blog/post-3/</loc>"));
    assert!(!sitemap.contains("/page/2/"));
    let search: Value = serde_json::from_str(&blog.read("search.json")).unwrap();
    let rows = search["pages"].as_array().unwrap();
    assert!(rows.iter().any(|row| row[0] == "/blog/post-3/"
        && row[2] == "articles"
        && row[4].as_str().unwrap().contains("Body 3")));

    // Taking the route away takes the pages away, not the posts.
    let mut posts = collections::get(&blog.env.pool, &blog.posts.id)
        .await
        .unwrap()
        .unwrap();
    posts.route = None;
    collections::update(&blog.env.pool, &posts).await.unwrap();
    blog.env.check("no route").await;
    assert!(!blog.has("blog/post-3/index.html") && !blog.has("blog/feed.xml"));
    let index = blog.read("blog/index.html");
    assert!(index.contains("Post 3") && !index.contains("/blog/post-3"));
}

#[tokio::test]
async fn feeds_follow_the_collection_and_private_items_stay_out() {
    let mut blog = Blog::new(3).await;
    blog.env.check("first").await;
    let rss = blog.read("blog/feed.xml");
    let at = |s: &str| rss.find(s).unwrap_or_else(|| panic!("{s} in {rss}"));
    assert!(at("<title>Post 2</title>") < at("<title>Post 1</title>"));
    assert!(rss.contains("<content:encoded>&lt;p&gt;Body 2&lt;/p&gt;</content:encoded>"));
    assert!(rss.contains("<pubDate>Thu, 16 Nov 2023 22:13:20 GMT</pubDate>"));
    let json: Value = serde_json::from_str(&blog.read("blog/feed.json")).unwrap();
    assert_eq!(json["home_page_url"], "https://acme.test/blog/");
    assert_eq!(json["items"][0]["content_html"], "<p>Body 2</p>");
    assert!(!blog.has("people/feed.xml"));

    // Two went live together: the one made last is the newest, and the first in
    // the list, in the feed and in the API.
    sqlx::query("UPDATE items SET first_published_at = 1700000000000 WHERE collection_id = ?")
        .bind(&blog.posts.id)
        .execute(&blog.env.pool)
        .await
        .unwrap();
    blog.env.check("all at the same moment").await;
    for file in ["blog/index.html", "blog/feed.xml"] {
        let text = blog.read(file);
        let at = |s: &str| text.find(s).unwrap_or_else(|| panic!("{s} in {text}"));
        let order = [at("Post 2<"), at("Post 1<"), at("Post 0<")];
        assert!(order.is_sorted(), "{file} {order:?}");
    }
    let sort = published::ItemSort {
        key: published::ItemKey::PublishedAt,
        desc: true,
    };
    let mut query = published::ItemQuery {
        folder: None,
        sort,
        limit: 2,
        ..Default::default()
    };
    let mut slugs = Vec::new();
    loop {
        let page = published::list_items(&blog.env.pool, &blog.posts.id, &query).await;
        let published::ItemPage {
            items: page, more, ..
        } = page.unwrap();
        slugs.extend(page.iter().map(|item| item.slug.clone()));
        query.after = page.last().map(|last| published::ItemCursor {
            value: sort.key.of(last),
            last: sort.key.unique(last).to_owned(),
        });
        if !more {
            break;
        }
    }
    assert_eq!(slugs, ["post-2", "post-1", "post-0"]);

    let id = blog.id(&blog.posts, "post-2").await;
    let quiet = |item: &mut Item| {
        item.seo.insert("noindex".into(), json!(true));
    };
    blog.edit(&id, quiet, true).await;
    blog.env.check("one is not for search engines").await;
    for file in [
        "blog/feed.xml",
        "blog/feed.json",
        "sitemap.xml",
        "search.json",
    ] {
        assert!(!blog.read(file).contains("post-2"), "{file}");
    }
    assert!(blog.read("blog/post-2/index.html").contains("noindex"));

    let mut posts = collections::get(&blog.env.pool, &blog.posts.id)
        .await
        .unwrap()
        .unwrap();
    posts.settings.public_api = false;
    collections::update(&blog.env.pool, &posts).await.unwrap();
    blog.env.check("the collection is private").await;
    assert!(!blog.has("blog/feed.xml"));
    assert!(!blog.read("search.json").contains("post-1"));
    assert!(!blog.read("blog/index.html").contains("feed.xml"));
}

#[tokio::test]
async fn a_renamed_item_leaves_its_address_behind() {
    let mut blog = Blog::new(2).await;
    blog.env.check("first").await;
    let id = blog.id(&blog.posts, "post-1").await;
    blog.edit(&id, |item| item.slug = "better".into(), true)
        .await;
    blog.env.check("renamed").await;
    assert!(blog.read("blog/better/index.html").contains("Post 1"));
    assert!(blog
        .read("blog/post-1/index.html")
        .contains("url=/blog/better/"));
    assert!(blog
        .read("_redirects")
        .contains("/blog/post-1 /blog/better/ 301"));
}

/// Every order with every filter, and another part of the list each time.
fn every_kind_of_list(person: &str) -> Value {
    let fields = ["$title", "$published_at", "$position", "author.$title"];
    let mut sorts = vec![json!([])];
    for field in fields {
        sorts.extend(["asc", "desc"].map(|dir| json!([{ "field": field, "dir": dir }])));
    }
    let filters = [
        json!([]),
        json!([{ "field": "author", "op": "eq", "value": person }]),
        json!([{ "field": "author.$title", "op": "ne", "value": "bob" }]),
        json!([{ "field": "$title", "op": "contains", "value": "1" }]),
        json!([{ "field": "cover", "op": "not_empty" }]),
    ];
    let mut lists = Vec::new();
    for sort in &sorts {
        for filter in &filters {
            let n = lists.len();
            let part =
                json!({ "limit": n % 4 + 1, "offset": n % 3, "sort": sort, "filter": filter });
            lists.push(list(&format!("l{n}"), "articles", part));
        }
    }
    page_of(&lists)
}

/// Any order of any edits gives what a build from nothing would.
#[tokio::test]
async fn random_edits_give_the_bytes_of_a_full_build() {
    edit_at_random(Blog::new(9).await, 20_261_222).await;
}

/// The same for a server that goes on from one publish to the next.
#[tokio::test]
async fn random_edits_of_a_running_site_give_the_bytes_of_a_full_build() {
    for seed in [20_261_229, 7] {
        let mut blog = Blog::new(9).await;
        blog.env.trusted = true;
        blog.env
            .sql(
                "UPDATE sites SET settings_json = '{\"base_url\":\"https://acme.test\"}' WHERE id = ?",
                &blog.env.f.site_id,
            )
            .await;
        let short = edit_at_random(blog, seed).await;
        assert!(short >= 15, "{short} of 60");
    }
}

/// How many of the publishes looked at a part of the site only.
async fn edit_at_random(mut blog: Blog, mut seed: u64) -> usize {
    let template = blog.template(&blog.posts, post_template()).await;
    blog.template(&blog.people, with_posts("people", "author"))
        .await;
    let news = sqlx::query_scalar("SELECT id FROM pages WHERE slug = 'news'");
    let news: String = news.fetch_one(&blog.env.pool).await.unwrap();
    let ann = blog.id(&blog.people, "ann").await;
    blog.design(&news, every_kind_of_list(&ann)).await;
    // An old address that something new has taken since.
    let site = &blog.env.f.site_id;
    let old = fixture::page(&blog.env.pool, site, "old", "Old", page_of(&[])).await;
    published::publish_page(&blog.env.pool, &old).await.unwrap();
    gesso_db::redirects::add(&blog.env.pool, site, "old", &Target::item(&ann))
        .await
        .unwrap();
    let paths = (0..9).map(|n| format!("/blog/post-{n}"));
    let paths = paths.chain(["/blog", "/about", "/old", "/people/bob"].map(str::to_owned));
    let links: Vec<Value> = paths.map(|to| json!({ "label": to, "href": to })).collect();
    sqlx::query("INSERT INTO site_appearance (site_id, revision, document) VALUES (?, 1, ?)")
        .bind(&blog.env.f.site_id)
        .bind(json!({ "revision": 1, "links": links }).to_string())
        .execute(&blog.env.pool)
        .await
        .unwrap();
    blog.env.check("first").await;
    // The same edits every time, or a failure could not be looked into.
    let mut dice = move |sides: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % sides
    };
    let mut made = 9;
    for step in 0..60 {
        let ids: Vec<(String, bool)> = sqlx::query_as(
            "SELECT id, published_at IS NOT NULL FROM items WHERE collection_id = ? ORDER BY id",
        )
        .bind(&blog.posts.id)
        .fetch_all(&blog.env.pool)
        .await
        .unwrap();
        // Ids differ from run to run, but not how many there are.
        let (id, live) = ids[dice(ids.len() as u64) as usize].clone();
        let person = blog
            .id(&blog.people, ["ann", "bob"][dice(2) as usize])
            .await;
        let what = match dice(14) {
            0 => {
                blog.post(made).await;
                made += 1;
                "a new post"
            }
            1 if live => {
                let mut conn = blog.env.pool.acquire().await.unwrap();
                published::unpublish_in(&mut conn, &Target::item(&id))
                    .await
                    .unwrap();
                "unpublish"
            }
            2 => {
                let slug = format!("moved-{step}");
                blog.edit(&id, |item| item.slug = slug, true).await;
                "another address"
            }
            3 => {
                let by = json!(person);
                let given = |item: &mut Item| {
                    item.data.insert("author".into(), by);
                };
                blog.edit(&id, given, true).await;
                "another author"
            }
            4 => {
                let name = json!(format!("Name {step}"));
                let named = |item: &mut Item| {
                    item.data.insert("title".into(), name);
                };
                blog.edit(&person, named, true).await;
                "an author's name"
            }
            5 => {
                let mut config = json!({ "per_page": dice(4) + 1, "offset": dice(3) });
                // Without an order of its own it has the newest first.
                if dice(2) == 0 {
                    let dir = if dice(2) == 0 { "asc" } else { "desc" };
                    config["sort"] = json!([{ "field": "$title", "dir": dir }]);
                }
                let tree = page_of(&[list("all", "articles", config)]);
                blog.design(&blog.index, tree).await;
                "the list"
            }
            6 => {
                let mut tree = post_template();
                tree["children"][0]["kind"] = json!(if dice(2) == 0 { "text" } else { "heading" });
                let mut config = json!({ "near": true, "limit": dice(3) + 1 });
                if dice(3) == 0 {
                    config["filter"] = json!([{ "field": "author", "op": "eq", "value": person }]);
                }
                if dice(3) == 0 {
                    config["sort"] = json!([{ "field": "$published_at", "dir": "asc" }]);
                }
                let more = list("more", "articles", config);
                tree["children"].as_array_mut().unwrap().push(more);
                blog.design(&template, tree).await;
                "the template"
            }
            7 => {
                let mut posts = collections::get(&blog.env.pool, &blog.posts.id)
                    .await
                    .unwrap()
                    .unwrap();
                posts.settings.feed = dice(2) == 0;
                posts.settings.sort = match dice(2) {
                    0 => Vec::new(),
                    _ => serde_json::from_value(json!([{ "field": "author", "dir": "asc" }]))
                        .unwrap(),
                };
                collections::update(&blog.env.pool, &posts).await.unwrap();
                "settings"
            }
            8 => {
                let slug = format!("journal-{step}");
                sqlx::query("UPDATE pages SET slug = ? WHERE id = ?")
                    .bind(slug)
                    .bind(&blog.index)
                    .execute(&blog.env.pool)
                    .await
                    .unwrap();
                published::publish_page(&blog.env.pool, &blog.index)
                    .await
                    .unwrap();
                "the page with the list moves"
            }
            9 => {
                let mut tx = gesso_db::begin_immediate(&blog.env.pool).await.unwrap();
                items::order_in(&mut tx, &blog.posts.id, std::slice::from_ref(&id), None)
                    .await
                    .unwrap();
                tx.commit().await.unwrap();
                "by hand"
            }
            10 => {
                blog.env
                    .sql(
                        "UPDATE media SET alt = alt || '.' WHERE id = ?",
                        &"a".repeat(64),
                    )
                    .await;
                "a picture"
            }
            11 if ids.len() > 4 => {
                items::delete(&blog.env.pool, &id).await.unwrap();
                "delete"
            }
            _ => {
                let body = json!(format!("<p>Step {step}</p>"));
                let live = dice(3) > 0;
                let write = |item: &mut Item| {
                    item.data.insert("body".into(), body);
                };
                blog.edit(&id, write, live).await;
                "the text"
            }
        };
        let step = format!("step {step}: {what}");
        blog.env.check(&step).await;
        // Nobody who looks at one of its pages has to read the whole site.
        let any: String = sqlx::query_scalar("SELECT max(id) FROM items WHERE collection_id = ?")
            .bind(&blog.posts.id)
            .fetch_one(&blog.env.pool)
            .await
            .unwrap();
        let next = if step.contains("delete") { &any } else { &id };
        let posts = collections::get(&blog.env.pool, &blog.posts.id).await;
        let posts = posts.unwrap().unwrap();
        assert!(super::alone::check(&blog.env, &posts, next, &step).await > 30);
    }
    blog.env.short
}

#[tokio::test]
async fn the_long_texts_of_many_items_do_not_stay_in_memory() {
    use crate::publish::site::{Ask, Site};
    use crate::publish::texts::ROOM;
    use gesso_render::{FieldValue, Html};

    let mut blog = Blog::new(12).await;
    blog.template(&blog.posts, post_template()).await;
    let picture = format!(
        "<p><img src=\"/media/{}.jpg\" alt=\"Oven\"></p>",
        "b".repeat(64)
    );
    let long = |n: usize| format!("<p>Text {n}, and more of it.</p>{picture}").repeat(100);
    for n in 0..12 {
        let id = blog.id(&blog.posts, &format!("post-{n}")).await;
        let write = |item: &mut Item| {
            item.data.insert("body".into(), json!(long(n)));
        };
        blog.edit(&id, write, true).await;
    }
    assert!(12 * long(0).len() > 2 * ROOM);

    let live = blog.env.live();
    let ask = Ask {
        base_url: None,
        default_url: None,
        pretty: false,
        media_dir: Some(&blog.env.media_dir),
        only: None,
        drafts: Vec::new(),
        stand_ins: false,
        all_drafts: false,
        out: Some(&live),
        near: None,
        part: None,
        instead: crate::publish::Instead::default(),
    };
    let found = crate::publish::resolve_site(&blog.env.pool, None)
        .await
        .unwrap();
    let site = Site::load(&blog.env.pool, found, &[], &[], ask)
        .await
        .unwrap();
    let items = site.render.collections.iter().flat_map(|c| &c.items);
    let texts = items.filter_map(|item| match item.data.get("body") {
        Some(FieldValue::RichText(text)) => Some(text),
        _ => None,
    });
    let (mut here, mut away) = (0, 0);
    for text in texts {
        assert_eq!(text.images.len(), 1);
        match &text.html {
            Html::Here(html) => here += html.len(),
            Html::Away { bytes, .. } => away += bytes,
        }
    }
    assert!(here <= ROOM && away > ROOM, "{here} in memory, {away} away");
    drop(site);

    // Every page has all of its own text, and nothing stays next to the site.
    blog.env.check("long texts").await;
    for n in 0..12 {
        let page = blog.read(&format!("blog/post-{n}/index.html"));
        let mine = format!("<p>Text {n}, and more of it.</p>");
        assert_eq!(page.matches(&mine).count(), 100, "post {n}");
        assert_eq!(page.matches("<p>Text ").count(), 100, "post {n}");
        assert!(page.contains("width=\""), "post {n}");
    }
    assert_eq!(
        blog.read("blog/feed.xml")
            .matches(", and more of it.")
            .count(),
        1200
    );
    let texts = leftovers(blog.env.tmp.path());
    assert!(
        texts.iter().all(|name| !name.contains("-text-")),
        "{texts:?}"
    );

    // One changed text is one page, and the part of the blog that lists it.
    let id = blog.id(&blog.posts, "post-3").await;
    let write = |item: &mut Item| {
        item.data.insert("body".into(), json!(long(30)));
    };
    blog.edit(&id, write, true).await;
    assert_eq!(blog.env.check("one long text").await.rendered, 2);
}

/// Texts that wait on the disk bring their films, captions and files along like
/// those in memory, also when only the captions change.
#[tokio::test]
async fn films_in_long_texts_of_items_keep_their_captions() {
    use super::linked_files::add;
    use gesso_db::media::{set_captions_in, Caption};

    let mut blog = Blog::new(12).await;
    blog.template(&blog.posts, post_template()).await;
    let (pool, media) = (blog.env.pool.clone(), blog.env.media_dir.clone());
    let film = add(&pool, &media, 1, "mp4", "Tour.mp4").await;
    let words = add(&pool, &media, 2, "vtt", "en.vtt").await;
    let list = add(&pool, &media, 3, "xlsx", "Prices.xlsx").await;
    let hash = |src: &str| src["/media/".len()..][..64].to_owned();
    let text = format!(
        "{}<figure><video src=\"{film}\"></video></figure>\
         <figure><a href=\"{list}\">Prices</a></figure>",
        "<p>More of it, and then a film.</p>".repeat(400)
    );
    for n in 0..12 {
        let id = blog.id(&blog.posts, &format!("post-{n}")).await;
        let write = |item: &mut Item| {
            item.data.insert("body".into(), json!(text));
        };
        blog.edit(&id, write, true).await;
    }
    assert!(12 * text.len() > 2 * crate::publish::texts::ROOM);
    let track = format!("<track kind=\"captions\" src=\"{words}\" srclang=\"en\"");
    for with in [false, true] {
        let caption = Caption {
            media_id: hash(&words),
            language: "en".into(),
            label: "English".into(),
            is_default: true,
        };
        let captions = if with { vec![caption] } else { Vec::new() };
        let mut tx = gesso_db::begin_immediate(&pool).await.unwrap();
        set_captions_in(&mut tx, &hash(&film), &captions)
            .await
            .unwrap();
        tx.commit().await.unwrap();
        blog.env.check(&format!("captions: {with}")).await;
        for n in 0..12 {
            let page = blog.read(&format!("blog/post-{n}/index.html"));
            assert_eq!(page.contains(&track), with, "post {n}");
            assert!(page.contains("download=\"Prices.xlsx\""), "post {n}");
        }
    }
    for (src, n) in [(&film, 1), (&words, 2), (&list, 3)] {
        assert_eq!(blog.read(&src[1..]), format!("file {n}"));
    }
}

/// An import gives a post without a summary the beginning of its text. Lists show
/// it, and the page of the post does not say it twice.
#[tokio::test]
async fn a_summary_that_only_repeats_the_text_is_left_to_the_lists() {
    let mut blog = Blog::new(2).await;
    let said = |id: &str, field: &str| {
        node(
            id,
            "text",
            json!({ "collection": "articles", "field": field }),
        )
    };
    let tree = page_of(&[said("i", "intro"), said("b", "body")]);
    blog.template(&blog.posts, tree).await;
    let mut entry = list("all", "articles", json!({}));
    entry["children"] = json!([said("n", "intro")]);
    blog.design(&blog.index, page_of(&[entry])).await;
    let write = |intro: &str| {
        let intro = json!(intro);
        move |item: &mut Item| {
            item.data.insert("intro".into(), intro);
            let body = "<h2>Late</h2><p>We walked the whole site, twice.</p><p>And more</p>";
            item.data.insert("body".into(), json!(body));
        }
    };
    let first = blog.id(&blog.posts, "post-0").await;
    // The text itself says the second one.
    for (intro, times) in [
        ("We walked the whole\u{2026}", 0),
        ("We walked the whole site, twice.", 1),
        ("We walked", 1),
        ("A day outside\u{2026}", 1),
    ] {
        blog.edit(&first, write(intro), true).await;
        blog.env.check(intro).await;
        let page = blog.read("blog/post-0/index.html");
        let own = page.split_once("<body").unwrap().1;
        assert_eq!(own.matches(&format!(">{intro}<")).count(), times, "{own}");
        assert!(own.contains("And more"));
        assert!(blog.read("blog/index.html").contains(intro), "{intro}");
    }
}

/// A post that comes from another system after the update has an older day than
/// the update, and its page is a new one all the same.
#[tokio::test]
async fn a_post_that_comes_with_an_old_day_tells_as_much_as_a_new_one() {
    let mut blog = Blog::new(1).await;
    let words = "A walk along the river in the first week of the year, and what we saw there.";
    let post = |title: &str| json!({ "title": title, "body": format!("<p>{words}</p>") });
    blog.add(&blog.posts, "stayed", post("Stayed")).await;
    let site = blog.env.f.site_id.clone();
    let now =
        "UPDATE sites SET tells_since = CAST(unixepoch() + 60 AS INTEGER) * 1000 WHERE id = ?";
    blog.env.sql(now, &site).await;
    blog.env.check("the update").await;
    let tells = |blog: &Blog, slug: &str| {
        let page = blog.read(&format!("blog/{slug}/index.html"));
        page.contains(&format!("property=\"og:description\" content=\"{words}"))
    };
    assert!(!tells(&blog, "stayed"));

    let came = blog.add(&blog.posts, "came", post("Came along")).await;
    let draft = "UPDATE items SET published_data_json = NULL, published_at = NULL,
         first_published_at = NULL, tells_more = 0 WHERE id = ?";
    blog.env.sql(draft, &came).await;
    let mut tx = gesso_db::begin_immediate(&blog.env.pool).await.unwrap();
    published::publish_item_since(&mut tx, &came, 1_300_000_000_000, 1_400_000_000_000)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    blog.env.check("a post with an old day").await;
    assert!(tells(&blog, "came"));
    assert!(blog.read("blog/came/index.html").contains("2011-03-13"));
    assert!(!tells(&blog, "stayed"));
}
