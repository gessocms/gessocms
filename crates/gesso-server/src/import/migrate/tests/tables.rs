use super::*;
use serde_json::json;

fn text(s: &str) -> FieldValue {
    FieldValue::Text(s.into())
}

fn refs(list: &[&str]) -> FieldValue {
    FieldValue::Refs(list.iter().map(|s| (*s).to_owned()).collect())
}

#[test]
fn webflow_collections_refer_to_each_other() {
    let b = bundle("webflow.zip", &folder("webflow"));
    assert_eq!(b.format, Format::Webflow);
    let keys: Vec<(&str, usize)> = b
        .collections
        .iter()
        .map(|c| (c.key.as_str(), c.items.len()))
        .collect();
    assert_eq!(keys, [("blog-posts", 4), ("authors", 2), ("topics", 2)]);
    let posts = collection(&b, "blog-posts");
    assert_eq!(posts.kind, CollectionKind::Posts);
    assert_eq!(
        (posts.name.as_str(), posts.singular.as_str()),
        ("Blog Posts", "Blog Post")
    );
    assert_eq!(posts.route.as_deref(), Some("blog-posts"));
    assert_eq!(
        field_kinds(posts),
        [
            "title: Text",
            "body: RichText",
            "excerpt: LongText",
            "image: Image",
            "published_on: DateTime",
            "thumbnail_image: Image",
            "featured: Bool",
            "color: Color",
            "author: Ref authors",
            "topics: MultiRef topics",
            "gallery: Gallery",
            "reading_minutes: Number",
            "launch_day: Date",
            "link: Url",
        ]
    );
    let post = item(&b, "blog-posts", "why-oak");
    assert_eq!(
        post.body.as_deref(),
        Some(
            "<p>Oak is <strong>strong</strong>.</p><figure><img src=\"https://cdn.prod.website-files.com/65f0c1a2b3/oak.jpg\" alt=\"\"><figcaption>A plank</figcaption></figure><p>See <a href=\"/blog-posts/care\">care</a>.</p>"
        )
    );
    assert_eq!(post.values["author"], refs(&["mara-lind"]));
    assert_eq!(post.values["topics"], refs(&["wood", "care"]));
    assert_eq!(
        post.values["launch_day"],
        FieldValue::Date("2024-03-06".into())
    );
    assert_eq!(post.status, Status::Published);
    assert_eq!(post.old_address.as_deref(), Some("/blog-posts/why-oak/"));
    assert_eq!(dates::iso_day(post.dates.published.unwrap()), "2024-03-06");
    for hidden in ["old-plan", "not-yet"] {
        assert_eq!(
            item(&b, "blog-posts", hidden).status,
            Status::Draft,
            "{hidden}"
        );
    }
    let mara = item(&b, "authors", "mara-lind");
    assert_eq!(mara.values["bio"], text("Joiner, \"mostly\"\nretired."));
    assert_eq!(note_lines(&b), ["Visibility/archived ×1"]);
}

#[test]
fn a_spreadsheet_gets_typed_fields() {
    let b = bundle("exports/products.csv", &fixture("products.csv"));
    let products = collection(&b, "products");
    assert_eq!(products.kind, CollectionKind::Other);
    assert_eq!(
        field_kinds(products),
        [
            "title: Text",
            "excerpt: LongText",
            "image: Image",
            "tags: MultiRef tags",
            "sku: Text",
            "price: Number",
            "in_stock: Bool",
            "size: Text",
            "released: Date",
            "checked: Text",
            "contact: Email",
        ]
    );
    let slugs: Vec<&str> = products.items.iter().map(|i| i.slug.as_str()).collect();
    assert_eq!(slugs, ["oak-bowl", "ash-spoon", "oak-bowl-2", "board"]);
    let bowl = &products.items[0];
    assert_eq!(bowl.id, "line 2");
    assert_eq!(
        bowl.values["sku"],
        text("00123"),
        "an identifier, not a number"
    );
    assert_eq!(
        bowl.values["released"],
        FieldValue::Date("2024-02-13".into())
    );
    assert_eq!(bowl.values["checked"], text("03/04/2024"));
    assert_eq!(
        bowl.excerpt.as_deref(),
        Some("Turned by hand; no two alike.")
    );
    assert_eq!(bowl.values["tags"], refs(&["bowls", "oak"]));
    assert_eq!(
        bowl.image.as_ref().unwrap().key,
        "https://oak.example/img/bowl.jpg"
    );
    assert!(products.items.iter().all(|i| i.status == Status::Draft));
    assert!(products.is_silent, "nothing says that they were public");
    assert_eq!(
        note_lines(&b),
        ["Field/Checked ×3", "Media/not a picture ×1"]
    );
}

#[test]
fn json_lists_become_collections() {
    let b = bundle("content.json", &fixture("content.json"));
    let articles = collection(&b, "articles");
    assert_eq!(
        field_kinds(articles),
        [
            "title: Text",
            "body: RichText",
            // Made from the first words of the text.
            "excerpt: LongText",
            "image: Image",
            "author: Ref authors",
            "tags: MultiRef tags",
            "extra: Json",
            "levels: Select",
            "publishedat: DateTime",
            "rating: Number",
            "related: MultiRef articles",
        ]
    );
    let tides = item(&b, "articles", "tides");
    assert_eq!(tides.title, "Tides & time");
    assert_eq!(
        tides.body.as_deref(),
        Some("<p>The <strong>sea</strong> waits.</p><ul><li>high</li><li>low</li></ul>"),
        "Markdown is read, and the title is not repeated"
    );
    assert_eq!(tides.image.as_ref().unwrap().alt, "A shore");
    assert_eq!(
        tides.values["extra"],
        FieldValue::Json(json!({"a": [1, 2]}))
    );
    assert_eq!(
        tides.values["levels"],
        FieldValue::Choices(vec!["easy".into(), "short".into()])
    );
    let low = item(&b, "articles", "low-water");
    assert_eq!(
        low.body.as_deref(),
        Some("<p>Plain text.</p><p>Two parts.</p>")
    );
    assert_eq!(low.values["related"], refs(&["tides"]));
    assert_eq!(
        (tides.status, low.status),
        (Status::Published, Status::Draft)
    );
    assert_eq!(b.authors.len(), 1);
    let pier = item(&b, "places", "pier");
    assert_eq!(pier.values["article"], refs(&["tides"]));
    assert_eq!(
        pier.values["lat"],
        FieldValue::Number(serde_json::Number::from_f64(59.32).unwrap())
    );
}

#[test]
fn every_way_to_write_rows_in_json() {
    let titles = |text: &str| -> Vec<String> {
        let b = bundle("things.json", text.as_bytes());
        b.collections[0]
            .items
            .iter()
            .map(|i| i.title.clone())
            .collect()
    };
    for text in [
        r#"[{"title":"a"},{"title":"b"}]"#,
        r#"{"things":[{"title":"a"},{"title":"b"}]}"#,
        r#"{"meta":{"page":1},"data":[{"title":"a"},{"title":"b"}]}"#,
        "{\"title\":\"a\"}\n{\"title\":\"b\"}\n",
        r#"[{"id":1,"attributes":{"title":"a"}},{"id":2,"attributes":{"title":"b"}}]"#,
        r#"{"records":[{"id":"rec1","fields":{"Title":"a"}},{"id":"rec2","fields":{"Title":"b"}}]}"#,
    ] {
        assert_eq!(titles(text), ["a", "b"], "{text}");
    }
    assert_eq!(read("x.json", b"[1,2,3]").unwrap_err(), ParseError::Empty);
    assert_eq!(read("x.json", b"[]").unwrap_err(), ParseError::Empty);
    assert!(matches!(
        read("x.json", b"[{\"a\":1},"),
        Err(ParseError::Syntax { .. })
    ));
}

#[test]
fn feeds() {
    let b = bundle("feed.xml", &fixture("feed.rss"));
    assert_eq!(b.format, Format::Rss);
    assert_eq!(b.site.title, "Harbour & Oak");
    assert_eq!(b.site.url.as_deref(), Some("https://oak.example"));
    let post = item(&b, "posts", "oak-and-ash");
    assert_eq!(post.title, "Oak & ash");
    assert_eq!(
        post.body.as_deref(),
        Some("<p>Long <strong>text</strong>. <a href=\"/2024/02/oil.html\">Oil</a></p><figure><img src=\"https://oak.example/img/oak.jpg\" alt=\"Oak\"></figure>")
    );
    assert_eq!(post.excerpt.as_deref(), Some("Short."));
    assert_eq!(
        post.old_address.as_deref(),
        Some("/2024/03/oak-and-ash.html")
    );
    assert_eq!(
        post.image.as_ref().unwrap().key,
        "https://oak.example/img/cover.jpg"
    );
    assert_eq!(post.values["categories"], refs(&["wood", "care"]));
    assert_eq!(post.status, Status::Published);
    let oil = item(&b, "posts", "oil");
    assert_eq!(oil.body.as_deref(), Some("<p>Only a summary.</p>"));
    assert_eq!(oil.author.as_deref(), Some("tom-aberg"));
    assert_eq!(
        note_lines(&b),
        ["Element/script ×1", "File/feed ×2", "File/summaries ×1"]
    );

    let b = bundle("atom.xml", &fixture("feed.atom"));
    assert_eq!(b.format, Format::Atom);
    assert_eq!(b.site.description, "Written slowly");
    let one = item(&b, "posts", "one");
    assert_eq!(one.title, "One thing");
    assert_eq!(
        one.body.as_deref(),
        Some("<p>Some <em>text</em> &amp; more.</p>")
    );
    assert_eq!(one.old_address.as_deref(), Some("/one/"));
    assert_eq!(b.authors[0].name, "Mara Lind");
}

#[test]
fn unknown_files_are_refused_in_words() {
    let other = zip(&[("a.bin", b"x"), ("b.txt", b"hello")]);
    for (name, bytes) in [
        ("x.zip", &other[..]),
        ("x.bin", b"\0\x01\x02"),
        ("x.xml", b"<svg xmlns='x'/>"),
        ("x.txt", b"hello"),
        ("x", b""),
    ] {
        assert_eq!(
            read(name, bytes).unwrap_err(),
            ParseError::Unknown,
            "{name}"
        );
    }
    let options = ParseOptions {
        site_url: Some("not a site".into()),
        ..ParseOptions::default()
    };
    let result = parse("a.md", Cursor::new(b"x"), &options);
    assert_eq!(result.unwrap_err(), ParseError::Address);
}
