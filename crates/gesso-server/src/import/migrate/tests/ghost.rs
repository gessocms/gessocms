use super::*;

fn oak() -> ImportBundle {
    let options = ParseOptions {
        site_url: Some("oak.example".into()),
        ..ParseOptions::default()
    };
    let bytes = fixture("ghost.json");
    let bundle = parse("ghost.json", Cursor::new(&bytes), &options).unwrap();
    check(&bundle).unwrap();
    bundle
}

#[test]
fn articles_keep_their_text_and_details() {
    let b = oak();
    assert_eq!(b.format, Format::Ghost);
    assert_eq!(b.site.title, "Oak Bakery");
    assert_eq!(b.site.url.as_deref(), Some("https://oak.example"));
    let post = item(&b, "posts", "bread-that-keeps");
    assert_eq!(
        post.body.as_deref().unwrap(),
        "<p>A slow dough is <strong>less work</strong>, not more. See <a href=\"/starter-basics/\">the starter</a> first.</p>\
         <h2>The night before</h2>\
         <figure><img src=\"https://oak.example/content/images/2025/02/dough.jpg\" alt=\"Dough in a bowl\" width=\"1600\" height=\"1067\"><figcaption>After twelve hours</figcaption></figure>\
         <blockquote><p>💡 Cold water <em>slows</em> it down.</p></blockquote>\
         <p><a href=\"https://grain.example/flour\">Flour, explained</a></p><p>Worth a read</p>\
         <h4>Can I use rye?</h4><p>Up to a third.</p>\
         <figure data-embed=\"https://www.youtube.com/embed/dQw4w9WgXcQ?feature=oembed\"></figure>\
         <p><a href=\"/about/\">About us</a></p>"
    );
    assert_eq!(post.excerpt.as_deref(), Some("A slow dough and a hot pot."));
    assert_eq!(post.seo.title.as_deref(), Some("Bread that keeps"));
    assert_eq!(
        post.image,
        Some(MediaRef {
            key: "https://oak.example/content/images/2025/02/loaf.jpg".into(),
            alt: "A dark loaf".into()
        })
    );
    assert_eq!(post.author.as_deref(), Some("ines"));
    assert_eq!(
        post.values["co_authors"],
        FieldValue::Refs(vec!["tom".into()])
    );
    assert_eq!(
        post.values["tags"],
        FieldValue::Refs(vec!["baking".into(), "slow-food".into()]),
        "in the order of the site"
    );
    assert_eq!(post.values["featured"], FieldValue::Bool(true));
    assert_eq!(post.old_address.as_deref(), Some("/bread-that-keeps/"));
    assert_eq!(collection(&b, "posts").route, None, "posts sat at the root");
}

#[test]
fn both_document_formats_are_read_when_there_is_no_html() {
    let b = oak();
    assert_eq!(
        item(&b, "posts", "starter-basics").body.as_deref().unwrap(),
        "<p>Flour, water and <strong>patience</strong>.</p><h2>Day one</h2><ul><li>50 g rye</li><li>50 g water</li></ul>\
         <figure><img src=\"https://oak.example/content/images/2025/02/jar.jpg\" alt=\"A glass jar\"><figcaption>Day three</figcaption></figure>\
         <pre><code class=\"language-js\">mix(flour, water) // &lt;1 min</code></pre><hr>\
         <p>Feed it <strong>daily</strong>.</p><h2>Never mind</h2>\
         <p><a href=\"/bread-that-keeps/#the-night-before\">Bake</a></p>"
    );
    assert_eq!(
        item(&b, "posts", "older-note").body.as_deref().unwrap(),
        "<p>Plain <em>slanted</em><br><a href=\"https://grain.example/\">linked</a></p>\
         <h3>Then</h3><ul><li>one</li><li>two</li></ul>\
         <figure><img src=\"https://oak.example/content/images/2019/06/old.png\" alt=\"\"><figcaption>Old</figcaption></figure><hr>\
         <figure><img src=\"https://oak.example/content/images/2019/06/a.jpg\" alt=\"A\"></figure>\
         <figure><img src=\"https://oak.example/content/images/2019/06/b.jpg\" alt=\"B\"></figure>\
         <ul><li>last</li></ul>"
    );
}

#[test]
fn nothing_hidden_becomes_public() {
    let b = oak();
    for slug in ["half-an-idea", "next-month", "for-subscribers"] {
        let post = item(&b, "posts", slug);
        assert_eq!(post.status, Status::Draft, "{slug}");
        assert_eq!(post.old_address, None, "{slug}");
    }
    assert!(item(&b, "posts", "next-month").dates.scheduled.is_some());
    let json = serde_json::to_string(&b).unwrap();
    for secret in ["not-a-real-key", "not-a-real-hash", "track()"] {
        assert!(!json.contains(secret), "{secret}");
    }
    assert_eq!(
        note_lines(&b),
        [
            "Block/bookmark ×1",
            "Block/button ×1",
            "Block/callout ×1",
            "Block/header ×1",
            "Block/toggle ×1",
            "Element/code injection ×1",
            "Element/form ×1",
            "ContentType/internal tag ×1",
            "Visibility/members only ×1",
            "Visibility/scheduled ×1",
            "Comments/comments ×2",
        ]
    );
}

#[test]
fn pages_menus_and_people() {
    let b = oak();
    assert_eq!(b.pages.len(), 1);
    assert_eq!(
        (b.pages[0].path.as_str(), b.pages[0].body.as_str()),
        ("about", "<p>We bake.</p>")
    );
    let menu: Vec<(&str, &Target)> = b.menus[0]
        .items
        .iter()
        .map(|i| (i.label.as_str(), &i.target))
        .collect();
    assert_eq!(
        menu,
        [
            ("Home", &Target::Url("/".into())),
            ("About", &Target::Page("about".into())),
            ("Shop", &Target::Url("https://shop.example/".into())),
        ]
    );
    let names: Vec<&str> = b.authors.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["Ines Ferreira", "Tom Åberg"]);
    assert_eq!(b.comments.total, 2);
    let tag = item(&b, "tags", "baking");
    assert_eq!(
        tag.values["description"],
        FieldValue::Text("Everything from the oven.".into())
    );
    assert_eq!(tag.old_address.as_deref(), Some("/tag/baking/"));
}

#[test]
fn pictures_in_the_same_archive_are_used() {
    let zip = super::zip(&[
        ("oak/ghost.json", &fixture("ghost.json")[..]),
        (
            "oak/content/images/2025/02/loaf.jpg",
            b"\xff\xd8\xff\xe0 not checked here",
        ),
    ]);
    let b = bundle("export.zip", &zip);
    let post = item(&b, "posts", "bread-that-keeps");
    assert_eq!(
        post.image.as_ref().unwrap().key,
        "archive:oak/content/images/2025/02/loaf.jpg"
    );
    // Without the site's address the other pictures have nowhere to come from.
    assert!(
        note_lines(&b).iter().any(|n| n.starts_with("Media/")),
        "{:?}",
        note_lines(&b)
    );
}

#[test]
fn cards_that_are_not_the_same_here_are_named_also_with_html() {
    let one = |post: serde_json::Value| {
        let post = serde_json::json!({
            "id": "1", "title": "Mail", "slug": "mail", "status": "published", "type": "post",
            "visibility": "public", "html": post["html"], "lexical": post["lexical"],
        });
        let file = serde_json::json!({ "db": [{ "about": { "exported_on": 1 }, "meta": { "version": "6.85.0" }, "data": {
            "posts": [post], "settings": [{ "key": "title", "value": "Oak" }],
        } }] });
        let b = bundle("ghost.json", file.to_string().as_bytes());
        let notes = b.notes.iter().filter(|n| n.kind == NoteKind::Block);
        let notes: Vec<(String, usize)> = notes.map(|n| (n.name.clone(), n.items.len())).collect();
        notes
    };
    let html = r#"<p>First words.</p>
        <div class="kg-card kg-signup-card kg-width-wide"><h2>Join</h2><form><button>Subscribe</button></form></div>
        <div class="kg-card kg-toggle-card"><div class="kg-toggle-heading"><h4>More</h4><button class="kg-toggle-card-icon"><svg></svg></button></div><div class="kg-toggle-content"><p>Text</p></div></div>
        <div class="kg-card kg-button-card"><a href="/go/" class="kg-btn">Go</a></div>
        <figure class="kg-card kg-image-card"><img class="kg-image" src="https://oak.example/a.jpg"></figure>"#;
    let named = |names: &[&str]| -> Vec<(String, usize)> {
        names.iter().map(|name| ((*name).to_owned(), 1)).collect()
    };
    assert_eq!(
        one(serde_json::json!({ "html": html })),
        named(&["button", "signup", "toggle"])
    );
    let lexical = r#"{"root":{"children":[
        {"type":"signup","header":"Join"},{"type":"callout","calloutText":"Mind"},{"type":"email-cta","html":"<p>Hi</p>"},
        {"type":"image","src":"https://oak.example/a.jpg"}]}}"#;
    assert_eq!(
        one(serde_json::json!({ "lexical": lexical })),
        named(&["callout", "email-cta", "signup"])
    );
}
