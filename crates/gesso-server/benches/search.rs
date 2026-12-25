//! Searching the texts of a site with ten thousand posts.
//!
//!     cargo bench -p gesso-server --bench search -- --mode ci --json-out /tmp/search.json
//!
//! `--items 20000` measures another size.

mod stats;

use gesso_core::content::{new_id, Collection, Field, FieldType, Item, ItemStatus, Site};
use gesso_db::search::{search_in, Ask, Kind, MAX_READ};
use gesso_db::{collections, items, sites};
use serde_json::{json, Map};
use stats::{
    failed, json_out_path, markdown_table, measurement_json, sample_async, write_json, Measurement,
    Mode,
};

/// Ceiling for shared CI runners. The aim is 95 of 100 within 200 ms.
const P99_NS: u64 = 1_000_000_000;
const ITEMS: usize = 10_000;

/// What people type: a name that is there once, words that are everywhere, a
/// number, and what is not there at all.
const ASKED: [(&str, &str); 8] = [
    ("search_once", "bakery in number 7777"),
    ("search_word", "strawberry"),
    ("search_everywhere", "the"),
    ("search_two_words", "sunday bread"),
    ("search_accents", "creme brulee"),
    ("search_number", "(555) 0100"),
    ("search_japanese", "営業時間"),
    ("search_nothing", "zeppelin"),
];

/// A post of about 6,800 bytes, as the editor stores it.
fn body(n: usize) -> String {
    const WORDS: [&str; 40] = [
        "the", "bread", "of", "on", "a", "Sunday", "morning", "we", "bake", "with", "flour", "and",
        "water", "our", "guests", "is", "in", "oven", "to", "for", "every", "season", "new",
        "Crème", "fraîche", "from", "farm", "near", "river", "are", "open", "until", "evening",
        "it", "coffee", "table", "outside", "when", "sun", "shines",
    ];
    let mut roll = n as u64 + 1;
    let mut html = String::with_capacity(8 * 1024);
    let mut nr = 0;
    while html.len() < 6_700 {
        nr += 1;
        if nr % 4 == 0 {
            html.push_str("<h2>What we tried this time</h2>");
        }
        html.push_str("<p>");
        for word in 0..70 {
            roll = roll
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let at = (roll >> 33) as usize % WORDS.len();
            match (roll >> 50) % 40 {
                0 => html.push_str(&format!("<strong>{}</strong>", WORDS[at])),
                1 => html.push_str(&format!("<a href=\"/blog/post-{at}/\">{}</a>", WORDS[at])),
                _ => html.push_str(WORDS[at]),
            }
            html.push_str(if word % 13 == 12 { ". " } else { " " });
        }
        html.push_str("</p>");
    }
    match n % 500 {
        7 => html.push_str("<p>A strawberry cake</p>"),
        8 => html.push_str("<p>Crème brûlée</p>"),
        9 => html.push_str("<p>Call <a href=\"tel:+12125550100\">us</a></p>"),
        10 => html.push_str("<p>本日の営業時間は九時から</p>"),
        _ => {}
    }
    html
}

async fn site(pool: &sqlx::SqlitePool, count: usize) -> String {
    let site = Site {
        id: new_id(),
        name: "Bench".into(),
        domain: "bench.test".into(),
        settings: Map::new(),
        created_at: 0,
    };
    let site = sites::create(pool, site).await.expect("site");
    let id = new_id();
    let fields = [
        ("title", FieldType::Text),
        ("excerpt", FieldType::LongText),
        ("body", FieldType::RichText),
    ];
    let fields = fields.map(|(key, field_type)| Field {
        id: new_id(),
        collection_id: id.clone(),
        name: key.into(),
        key: key.into(),
        field_type,
        ..Field::default()
    });
    let posts = Collection {
        id: id.clone(),
        site_id: site.id.clone(),
        name: "Posts".into(),
        slug: "posts".into(),
        route: Some("blog".into()),
        title_field: Some("title".into()),
        ..Collection::default()
    };
    let mut tx = gesso_db::begin_immediate(pool).await.expect("write");
    collections::create_with_fields_in(&mut tx, &posts, &fields)
        .await
        .expect("collection");
    for n in 0..count {
        let data = json!({
            "title": format!("Bakery in number {n}"),
            "excerpt": format!("What happened on day {n}, in one or two sentences."),
            "body": body(n),
        });
        let item = Item {
            id: new_id(),
            collection_id: id.clone(),
            slug: format!("post-{n}"),
            data: data.as_object().expect("object").clone(),
            seo: Map::new(),
            status: ItemStatus::Draft,
            ..Item::default()
        };
        items::create_in(&mut tx, item).await.expect("item");
    }
    tx.commit().await.expect("commit");
    site.id
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mode = Mode::parse(&args);
    let count = args
        .windows(2)
        .find(|w| w[0] == "--items")
        .map_or(ITEMS, |w| w[1].parse().expect("--items takes a number"));
    let dir = tempfile::tempdir().expect("temp dir");
    let url = format!("sqlite://{}", dir.path().join("gesso.db").display());
    let pool = gesso_db::connect(&url).await.expect("database");
    let site = site(&pool, count).await;

    let mut rows = Vec::new();
    let mut all = Vec::new();
    for (name, text) in ASKED {
        let ask = Ask {
            site_id: &site,
            text,
            kinds: &Kind::ALL,
            status: None,
            limit: 20,
            after: None,
            menu: &[],
            read: MAX_READ,
            reach: &gesso_core::reach::Reach::Everywhere,
        };
        let mut conn = pool.acquire().await.expect("connection");
        let first = search_in(&mut conn, &ask).await.expect("answer");
        eprintln!(
            "{name}: {} shown, {} of {} read",
            first.hits.len(),
            first.searched.read,
            first.searched.all
        );
        drop(conn);
        let row = sample_async(name, mode, Some(P99_NS), || async {
            let mut conn = pool.acquire().await.expect("connection");
            search_in(&mut conn, &ask).await.expect("answer");
        });
        let row = row.await;
        all.extend_from_slice(&row.samples_ns);
        rows.push(row);
    }
    rows.push(Measurement {
        name: "search_all",
        samples_ns: all,
        budget_p99_ns: Some(P99_NS),
        notes: "",
    });
    print!(
        "{}",
        markdown_table(&format!("Search in {count} posts"), &rows)
    );
    if let Some(path) = json_out_path(&args) {
        let rows: Vec<_> = rows.iter().map(measurement_json).collect();
        let doc =
            json!({ "suite": "search", "mode": mode.name, "items": count, "measurements": rows });
        write_json(&path, &doc).expect("json");
    }
    let failed = failed(&rows);
    if !failed.is_empty() {
        eprintln!("over budget: {}", failed.join(", "));
        std::process::exit(1);
    }
}
