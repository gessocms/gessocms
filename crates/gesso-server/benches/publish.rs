//! Publishing a site with thousands of items after one edit.
//!
//!     cargo bench -p gesso-server --bench publish -- --mode ci --json-out /tmp/publish.json
//!
//! `--items 20000` measures another size.

mod stats;

use gesso_core::content::{
    new_id, Collection, Field, FieldType, Item, ItemStatus, Node, Page, Site,
};
use gesso_db::{collections, items, pages, published, sites};
use gesso_server::publish::{publish_site, PublishReport, PublishRequest};
use serde_json::{json, Map, Value};
use stats::{failed, json_out_path, markdown_table, measurement_json, write_json, Mode};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

/// Ceilings for shared CI runners, several times what a laptop needs.
const P99_ONE_EDIT_NS: u64 = 2_500_000_000;
const P99_NO_CHANGE_NS: u64 = 1_500_000_000;
const FULL_BUILD_NS: u64 = 30_000_000_000;
const P99_SMALL_SITE_NS: u64 = 250_000_000;
const ITEMS: usize = 5_000;
const PEOPLE: usize = 50;

struct Blog {
    pool: sqlx::SqlitePool,
    dir: tempfile::TempDir,
    posts: Vec<String>,
    people: Vec<String>,
}

impl Blog {
    async fn new(count: usize) -> Self {
        let dir = tempfile::tempdir().expect("temp dir");
        let url = format!("sqlite://{}", dir.path().join("gesso.db").display());
        let pool = gesso_db::connect(&url).await.expect("database");
        let mut settings = Map::new();
        settings.insert("base_url".into(), json!("https://bench.test"));
        settings.insert("search".into(), json!(true));
        let site = Site {
            id: new_id(),
            name: "Bench".into(),
            domain: "bench.test".into(),
            settings,
            created_at: 0,
        };
        let site = sites::create(&pool, site).await.expect("site");
        let mut tx = gesso_db::begin_immediate(&pool).await.expect("write");
        let mut make = Vec::new();
        for (slug, route, fields) in [
            (
                "people",
                "people",
                vec![("title", FieldType::Text, json!({}))],
            ),
            (
                "posts",
                "blog",
                vec![
                    ("title", FieldType::Text, json!({})),
                    ("excerpt", FieldType::LongText, json!({})),
                    ("body", FieldType::RichText, json!({})),
                    (
                        "author",
                        FieldType::Reference,
                        json!({ "collection": "people" }),
                    ),
                ],
            ),
        ] {
            let id = new_id();
            let fields: Vec<Field> = fields
                .into_iter()
                .map(|(key, field_type, options)| Field {
                    id: new_id(),
                    collection_id: id.clone(),
                    name: key.into(),
                    key: key.into(),
                    field_type,
                    options: serde_json::from_value(options).expect("options"),
                    ..Field::default()
                })
                .collect();
            let settings = json!({ "feed": slug == "posts" });
            let collection = Collection {
                id: id.clone(),
                site_id: site.id.clone(),
                name: slug.into(),
                slug: slug.into(),
                route: Some(route.into()),
                title_field: Some("title".into()),
                settings: serde_json::from_value(settings).expect("settings"),
                ..Collection::default()
            };
            collections::create_with_fields_in(&mut tx, &collection, &fields)
                .await
                .expect("collection");
            make.push(id);
        }
        let mut people = Vec::new();
        for n in 0..PEOPLE {
            let data = json!({ "title": format!("Person {n}") });
            people.push(add(&mut tx, &make[0], &format!("person-{n}"), data).await);
        }
        let mut posts = Vec::new();
        for n in 0..count {
            let data = json!({
                "title": format!("Post number {n}"),
                "excerpt": format!("What happened on day {n}, in one or two sentences."),
                "body": body(n),
                "author": people[n % PEOPLE],
            });
            posts.push(add(&mut tx, &make[1], &format!("post-{n}"), data).await);
        }
        let list = |collection: &str, config: Value, by: bool| {
            let bound = |kind: &str, field: &str, props: Value| {
                node(
                    kind,
                    json!({ "collection": collection, "field": field, "props": props }),
                )
            };
            let mut children = vec![bound("link", "$title", json!({ "href": "$url" }))];
            if by {
                children.push(bound("text", "author.$title", json!({})));
            }
            let binding = json!({ "collection": collection, "list": config });
            Node {
                children,
                ..node("collection-list", binding)
            }
        };
        let mine = json!({ "per_page": 20,
            "filter": [{ "field": "author", "op": "eq", "value": "$current" }] });
        let title = |of: &str| node("heading", json!({ "collection": of, "field": "$title" }));
        let templates = [
            (&make[0], vec![title("people"), list("posts", mine, false)]),
            (
                &make[1],
                vec![
                    title("posts"),
                    node("text", json!({ "collection": "posts", "field": "body" })),
                ],
            ),
        ];
        let mut live = Vec::new();
        for (collection, children) in templates {
            let page = page(&site.id, "", "Template", children);
            let page =
                pages::create_template_in(&mut tx, collection, page, gesso_db::Right::Design).await;
            live.push(page.expect("template").id);
        }
        for (slug, title, children) in [
            ("", "Home", vec![list("posts", json!({ "limit": 5 }), true)]),
            (
                "blog",
                "Blog",
                vec![list("posts", json!({ "per_page": 20 }), true)],
            ),
        ] {
            let page = page(&site.id, slug, title, children);
            live.push(
                pages::create_in(&mut tx, page, gesso_db::Right::Design)
                    .await
                    .expect("page")
                    .id,
            );
        }
        tx.commit().await.expect("commit");
        for id in live {
            published::publish_page(&pool, &id).await.expect("publish");
        }
        Self {
            pool,
            dir,
            posts,
            people,
        }
    }

    async fn publish(&self) -> PublishReport {
        self.build(true).await
    }

    async fn build(&self, incremental: bool) -> PublishReport {
        let request = PublishRequest {
            out: &self.dir.path().join("public"),
            site: None,
            base_url: None,
            default_url: None,
            pretty: false,
            protected: Vec::new(),
            media_dir: Some(self.dir.path().join("media")),
            incremental,
            max_bytes: None,
        };
        publish_site(&self.pool, request).await.expect("publish")
    }

    async fn edit(&self, id: &str, change: impl FnOnce(&mut Map<String, Value>)) {
        let mut item = items::get(&self.pool, id)
            .await
            .expect("read")
            .expect("item");
        change(&mut item.data);
        items::update(&self.pool, item).await.expect("edit");
        published::publish_item(&self.pool, id).await.expect("live");
    }
}

/// A hundred pages of plain blocks and no collection.
async fn small_site() -> Blog {
    let dir = tempfile::tempdir().expect("temp dir");
    let url = format!("sqlite://{}", dir.path().join("gesso.db").display());
    let pool = gesso_db::connect(&url).await.expect("database");
    let mut settings = Map::new();
    settings.insert("base_url".into(), json!("https://bench.test"));
    let site = Site {
        id: new_id(),
        name: "Bench".into(),
        domain: "bench.test".into(),
        settings,
        created_at: 0,
    };
    let site = sites::create(&pool, site).await.expect("site");
    for n in 0..100 {
        let block = |kind: &str, text: String| Node {
            text: Some(text),
            binding: None,
            ..node(kind, json!({ "collection": "none" }))
        };
        let blocks = (0..8).flat_map(|b| {
            let words = body(n + b).chars().skip(20).take(300).collect();
            [block("heading", format!("Block {b}")), block("text", words)]
        });
        let slug = if n == 0 {
            String::new()
        } else {
            format!("p{n}")
        };
        let page = page(&site.id, &slug, &format!("Page {n}"), blocks.collect());
        let page = pages::create(&pool, page).await.expect("page");
        published::publish_page(&pool, &page.id)
            .await
            .expect("publish");
    }
    Blog {
        pool,
        dir,
        posts: Vec::new(),
        people: Vec::new(),
    }
}

fn node(kind: &str, binding: Value) -> Node {
    Node {
        id: new_id(),
        kind: kind.into(),
        style: Map::new(),
        text: None,
        binding: Some(serde_json::from_value(binding).expect("binding")),
        children: Vec::new(),
    }
}

fn page(site: &str, slug: &str, title: &str, children: Vec<Node>) -> Page {
    Page {
        id: new_id(),
        site_id: site.into(),
        slug: slug.into(),
        title: title.into(),
        tree: Node {
            id: new_id(),
            kind: "section".into(),
            style: Map::new(),
            text: None,
            binding: None,
            children,
        },
        seo: Map::new(),
        updated_at: 0,
    }
}

/// About 600 words.
fn body(n: usize) -> String {
    let words = [
        "bread", "river", "window", "morning", "letter", "garden", "paper",
    ];
    let mut out = String::new();
    for p in 0..8 {
        out.push_str(if p % 3 == 0 {
            "<h2>Part</h2><p>"
        } else {
            "<p>"
        });
        for w in 0..75 {
            out.push_str(words[(n * 7 + p * 5 + w * w) % words.len()]);
            out.push(' ');
        }
        out.push_str("<strong>end</strong></p>");
    }
    out
}

async fn add(
    conn: &mut sqlx::SqliteConnection,
    collection: &str,
    slug: &str,
    data: Value,
) -> String {
    let item = Item {
        id: new_id(),
        collection_id: collection.into(),
        slug: slug.into(),
        data: data.as_object().cloned().unwrap_or_default(),
        status: ItemStatus::Published,
        ..Item::default()
    };
    items::create_in(conn, item).await.expect("item").id
}

fn check(report: &PublishReport, rendered: std::ops::RangeInclusive<usize>) {
    assert!(rendered.contains(&report.rendered), "{}", report.rendered);
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = Mode::parse(&args);
    let few = Mode {
        warmup: 2,
        samples: mode.samples / 4,
        ..mode
    };
    let small = small_site().await;
    let whole = stats::sample_async(
        "publish_100_pages",
        few,
        Some(P99_SMALL_SITE_NS),
        || async {
            check(&small.build(false).await, 100..=100);
        },
    )
    .await;
    let count = args.windows(2).find(|w| w[0] == "--items");
    let count = count.map_or(ITEMS, |w| w[1].parse().expect("a number"));
    let blog = Blog::new(count).await;

    let started = Instant::now();
    let first = blog.publish().await;
    let full = stats::Measurement {
        name: "publish_5000_items_full",
        samples_ns: vec![started.elapsed().as_nanos() as u64],
        budget_p99_ns: Some(FULL_BUILD_NS),
        notes: "",
    };
    // Posts, their list, people with their lists, and the front page.
    let lists = count.div_ceil(20) + PEOPLE * (count / PEOPLE).div_ceil(20);
    check(&first, count + lists + 1..=count + lists + 1);

    let n = AtomicUsize::new(1);
    let next = || n.fetch_add(1, Ordering::Relaxed);
    let words = |n: usize| json!(format!("<p>Edit {n}</p>"));
    let one = stats::sample_async(
        "publish_5000_items_one_edit",
        few,
        Some(P99_ONE_EDIT_NS),
        || async {
            let n = next();
            blog.edit(&blog.posts[count / 2 + n], |data| {
                data.insert("body".into(), words(n));
            })
            .await;
            // The post, the part of the list it is on, and that of its author.
            check(&blog.publish().await, 3..=3);
        },
    )
    .await;
    let named = stats::sample_async(
        "publish_5000_items_author",
        few,
        Some(P99_ONE_EDIT_NS),
        || async {
            let n = next();
            blog.edit(&blog.people[n % PEOPLE], |data| {
                data.insert("title".into(), json!(format!("Renamed {n}")));
            })
            .await;
            // Every list that names the author.
            check(&blog.publish().await, 5..=lists + 1);
        },
    )
    .await;
    let same = stats::sample_async(
        "publish_5000_items_no_change",
        few,
        Some(P99_NO_CHANGE_NS),
        || async {
            assert!(!blog.publish().await.changed);
        },
    )
    .await;

    let rows = [whole, full, one, named, same];
    print!("{}", markdown_table("Publishing", &rows));
    if let Some(path) = json_out_path(&args) {
        let rows: Vec<Value> = rows.iter().map(measurement_json).collect();
        let body = json!({ "mode": mode.name, "measurements": rows });
        write_json(&path, &body).expect("write results");
    }
    let slow = failed(&rows);
    if !slow.is_empty() {
        eprintln!("over budget: {}", slow.join(", "));
        std::process::exit(1);
    }
}
