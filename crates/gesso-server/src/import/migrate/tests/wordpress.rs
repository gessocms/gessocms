use super::*;
use serde_json::json;

fn site() -> ImportBundle {
    bundle("export.xml", &fixture("wordpress.xml"))
}

const UPLOADS: &str = "https://harbour-oak.example/wp-content/uploads/2024/03";

#[test]
fn a_site_is_read_with_its_structure() {
    let b = site();
    assert_eq!(b.format, Format::WordPress);
    assert_eq!(b.site.title, "Harbour & Oak");
    assert_eq!(b.site.url.as_deref(), Some("https://harbour-oak.example"));
    let collections: Vec<(&str, &str, usize, Option<&str>)> = b
        .collections
        .iter()
        .map(|c| {
            (
                c.key.as_str(),
                c.singular.as_str(),
                c.items.len(),
                c.route.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        collections,
        [
            ("posts", "Post", 7, None),
            ("events", "Event", 2, Some("event")),
            ("categories", "Category", 2, None),
            ("event-types", "Event type", 1, None),
            ("tags", "Tag", 2, None),
            ("authors", "Author", 2, None),
        ]
    );
    let pages: Vec<(&str, &str)> = b
        .pages
        .iter()
        .map(|p| (p.path.as_str(), p.title.as_str()))
        .collect();
    assert_eq!(
        pages,
        [
            ("", "Home"),
            ("about", "About us"),
            ("about/workshop", "Our workshop")
        ]
    );
    assert_eq!(
        serde_json::to_value(&b.menus).unwrap(),
        json!([{ "name": "Main", "items": [
            { "label": "Home", "target": { "page": "" }, "children": [] },
            { "label": "About", "target": { "page": "about" }, "children": [
                { "label": "Our workshop", "target": { "page": "about/workshop" }, "children": [] }
            ]},
            { "label": "Joinery", "target": { "item": { "collection": "categories", "slug": "joinery" } }, "children": [] },
            { "label": "Shop", "target": { "url": "https://shop.example/?a=1&b=2" }, "children": [] }
        ]}])
    );
    assert_eq!((b.comments.total, b.comments.approved), (2, 1));
}

#[test]
fn block_and_classic_articles_keep_their_content() {
    let b = site();
    let post = item(&b, "posts", "cutting-a-dovetail-joint");
    assert_eq!(
        post.body.as_deref().unwrap(),
        format!(
            "<p>Start with a <strong>sharp</strong> chisel and read <a href=\"/2024/03/choosing-oak/#grain\">how to choose oak</a> first.</p>\
             <h2>Tools</h2><ul><li>Chisel</li><li>Saw<ul><li>Fine teeth</li></ul></li></ul>\
             <figure><img src=\"{UPLOADS}/dovetail.jpg\" alt=\"A dovetail joint in oak\"><figcaption>The finished joint</figcaption></figure>\
             <figure data-embed=\"https://www.youtube.com/watch?v=dQw4w9WgXcQ\"></figure>\
             <p>Write to <a href=\"mailto:hello@harbour-oak.example\">us</a>.</p>"
        )
    );
    assert_eq!(
        post.excerpt.as_deref(),
        Some("A joint that needs no glue & no screws.")
    );
    assert_eq!(
        post.seo.title.as_deref(),
        Some("Dovetail joints step by step - Harbour & Oak")
    );
    assert_eq!(
        post.seo.description.as_deref(),
        Some("Learn to cut a dovetail.")
    );
    assert_eq!(post.author.as_deref(), Some("mara"));
    assert_eq!(
        post.image.as_ref().unwrap().key,
        format!("{UPLOADS}/dovetail.jpg")
    );
    assert_eq!(post.dates.published, dates::millis("2024-03-02T09:30:00Z"));
    assert_eq!(
        post.values["categories"],
        FieldValue::Refs(vec!["joinery".into()])
    );
    assert_eq!(
        post.values["tags"],
        FieldValue::Refs(vec!["oak".into(), "dub".into()])
    );
    assert_eq!(post.values["reading_time"], FieldValue::Number(6.into()));
    assert_eq!(post.values["featured"], FieldValue::Bool(true));

    let post = item(&b, "posts", "choosing-oak");
    assert_eq!(
        post.body.as_deref().unwrap(),
        format!(
            "<p>Oak is <em>heavy</em>, and it lasts.<br>It also smells good.</p>\
             <figure><img src=\"{UPLOADS}/oak-scaled.jpg\" alt=\"Oak boards\" width=\"300\" height=\"200\"><figcaption>Boards in the yard</figcaption></figure>\
             <ul data-gallery=\"2\"><li><figure><img src=\"{UPLOADS}/oak-scaled.jpg\" alt=\"Oak boards\"><figcaption>Oak, freshly cut</figcaption></figure></li>\
             <li><figure><img src=\"{UPLOADS}/workshop.jpg\" alt=\"\"></figure></li></ul>\
             <h3>Grain</h3><p>Look at the end of the board.</p>\
             <figure data-embed=\"https://vimeo.com/76979871\"></figure>\
             <p>Buy <strong>once</strong>.</p>"
        )
    );
}

#[test]
fn custom_fields_get_their_type() {
    let b = site();
    assert_eq!(
        field_kinds(collection(&b, "events")),
        [
            "title: Text",
            "body: RichText",
            "author: Ref authors",
            "event_types: MultiRef event-types",
            "host: Ref events",
            "poster: Image",
            "programme: Repeater",
            "seats: Number",
            "starts: Date",
            "ticket: Url",
        ]
    );
    let event = item(&b, "events", "open-day-in-may");
    assert_eq!(
        event.values["starts"],
        FieldValue::Date("2024-05-11".into())
    );
    assert_eq!(
        event.values["ticket"],
        FieldValue::Text("https://tickets.example/open-day".into())
    );
    assert_eq!(
        event.values["programme"],
        FieldValue::Rows(
            [("10:00", "Tour"), ("12:00", "Lunch")]
                .map(|(time, what)| BTreeMap::from([
                    ("time".to_owned(), FieldValue::Text(time.into())),
                    ("what".to_owned(), FieldValue::Text(what.into())),
                ]))
                .into()
        )
    );
}

#[test]
fn nothing_hidden_becomes_public_and_no_email_leaks() {
    let b = site();
    for (slug, status) in [
        ("choosing-oak", Status::Published),
        ("a-half-written-idea", Status::Draft),
        ("prices", Status::Draft),
        ("summer-hours", Status::Draft),
        ("for-members", Status::Draft),
    ] {
        assert_eq!(item(&b, "posts", slug).status, status, "{slug}");
    }
    let scheduled = item(&b, "posts", "summer-hours").dates;
    assert_eq!(scheduled.scheduled, dates::millis("2030-06-01T08:00:00Z"));
    assert_eq!(scheduled.published, None);
    let tom = &b.authors[1];
    assert_eq!(
        (tom.slug.as_str(), tom.name.as_str()),
        ("tom-reed", "Tom Reed")
    );
    assert_eq!(tom.email.as_deref(), Some("tom@harbour-oak.example"));
    let public = serde_json::to_string(&b.collections).unwrap();
    assert!(!public.contains("tom@") && !public.contains("tom-harbour"));
}

#[test]
fn old_addresses_are_known() {
    let b = site();
    for (collection, slug, address) in [
        (
            "posts",
            "cutting-a-dovetail-joint",
            Some("/2024/03/cutting-a-dovetail-joint/"),
        ),
        (
            "posts",
            "privet",
            Some("/2024/03/%d0%bf%d1%80%d0%b8%d0%b2%d0%b5%d1%82/"),
        ),
        ("posts", "a-half-written-idea", None),
        ("categories", "joinery", Some("/category/workshop/joinery/")),
        ("tags", "oak", Some("/tag/oak/")),
        ("authors", "mara", Some("/author/mara/")),
        ("authors", "tom-reed", None),
    ] {
        assert_eq!(
            item(&b, collection, slug).old_address.as_deref(),
            address,
            "{slug}"
        );
    }
    assert_eq!(
        b.redirects,
        [Redirect {
            from: "/2024/03/dovetails/".into(),
            to: Target::Item {
                collection: "posts".into(),
                slug: "cutting-a-dovetail-joint".into()
            }
        }]
    );
}

#[test]
fn what_stays_behind_is_reported() {
    let b = site();
    assert_eq!(
        note_lines(&b),
        [
            "Shortcode/contact-form-7 ×1",
            "Shortcode/pullquote ×1",
            "Block/latest-posts ×1",
            "ContentType/Contact Form 7 ×1",
            "ContentType/acf-field-group ×1",
            "ContentType/custom_css ×1",
            "ContentType/trash ×1",
            "Field/hero_colour ×1",
            "Visibility/password ×1",
            "Visibility/private ×1",
            "Visibility/scheduled ×1",
            "Comments/comments ×2",
            "Reference/host ×1",
            "Reference/menu ×1",
        ]
    );
    assert_eq!(b.notes[0].items[0].title, "Choosing oak");
    let media: Vec<(&str, usize)> = b
        .media
        .iter()
        .map(|m| (m.file_name.as_str(), m.uses))
        .collect();
    assert_eq!(
        media,
        [
            ("dovetail.jpg", 2),
            ("oak-scaled.jpg", 3),
            ("unused.jpg", 0),
            ("workshop.jpg", 3)
        ]
    );
}

#[test]
fn damaged_and_hostile_files_are_refused() {
    let whole = fixture("wordpress.xml");
    let cut = &whole[..whole.len() / 2];
    assert!(matches!(read("x.xml", cut), Err(ParseError::Syntax { .. })));
    let doctype = String::from_utf8(whole.clone()).unwrap().replacen(
        "<rss",
        "<!DOCTYPE rss [<!ENTITY a \"aaaaaaaaaa\">]><rss",
        1,
    );
    assert_eq!(read("x.xml", doctype.as_bytes()), Err(ParseError::Doctype));
    let tight = |change: fn(&mut Limits)| {
        let mut options = ParseOptions::default();
        change(&mut options.limits);
        parse("x.xml", Cursor::new(&whole), &options)
    };
    assert_eq!(
        tight(|l| l.max_input = 10_000),
        Err(ParseError::TooLarge("file"))
    );
    assert_eq!(
        tight(|l| l.max_items = 5),
        Err(ParseError::TooLarge("number of items"))
    );
    assert_eq!(
        tight(|l| l.max_kept = 500),
        Err(ParseError::TooLarge("text"))
    );
    let few = tight(|l| l.max_media = 1).unwrap();
    assert_eq!(few.media.len(), 1);
    check(&few).unwrap();
}
