use super::*;

#[test]
fn hugo_site() {
    let b = bundle("north-main.zip", &nested("north-main/", "hugo"));
    assert_eq!(b.format, Format::Markdown);
    assert_eq!(b.site.title, "North Path");
    assert_eq!(b.site.description, "Walks, written down");
    assert_eq!(b.site.url.as_deref(), Some("https://north.example"));
    assert_eq!(b.site.language.as_deref(), Some("en-gb"));
    let paths: Vec<&str> = b.pages.iter().map(|p| p.path.as_str()).collect();
    assert_eq!(paths, ["", "about", "posts"], "no theme samples, no README");
    assert_eq!(
        b.pages[1].body,
        "<p>We walk. <a href=\"/2023/04/first-walk/\">First walk</a>.</p>"
    );

    let posts = collection(&b, "posts");
    assert_eq!(
        field_kinds(posts),
        [
            "title: Text",
            "body: RichText",
            "excerpt: LongText",
            "image: Image",
            "author: Ref authors",
            "tags: MultiRef tags",
            "categories: MultiRef categories",
            "date: DateTime",
            "distance_km: Number",
        ]
    );
    let walk = item(&b, "posts", "first-walk");
    assert_eq!(walk.id, "content/posts/first-walk/index.md");
    assert_eq!(walk.title, "The first walk");
    assert_eq!(walk.old_address.as_deref(), Some("/2023/04/first-walk/"));
    assert_eq!(walk.dates.published, dates::millis("2023-04-05T04:07:08Z"));
    let archive = |p: &str| format!("archive:north-main/{p}");
    assert_eq!(
        walk.image.as_ref().unwrap().key,
        archive("content/posts/first-walk/cover.jpg")
    );
    assert_eq!(
        walk.body.as_deref().unwrap(),
        format!(
            "<p>We left early.</p><figure><img src=\"{}\" alt=\"The gate\"></figure>\
             <figure><img src=\"{}\" alt=\"A map\"><figcaption>The way</figcaption></figure>\
             <p>Then <a href=\"/2023/06/second-walk/#rain\">home</a> again.</p>",
            archive("content/posts/first-walk/gate.jpg"),
            archive("static/img/map.png")
        )
    );
    let second = item(&b, "posts", "second-walk");
    assert_eq!(
        second.body.as_deref(),
        Some("<h2>Rain</h2><p>More of it.<sup>1</sup></p><p><sup>1</sup> Really.</p>")
    );
    assert_eq!(item(&b, "posts", "unfinished").status, Status::Draft);
    let from: Vec<&str> = b.redirects.iter().map(|r| r.from.as_str()).collect();
    assert_eq!(from, ["/old/first-walk/", "/team/old.html", "/who/"]);
    assert_eq!(
        item(&b, "tags", "rain").old_address.as_deref(),
        Some("/tags/rain/")
    );
    let menu: Vec<&str> = b.menus[0].items.iter().map(|i| i.label.as_str()).collect();
    assert_eq!(menu, ["About", "Writing"], "by weight");
    assert_eq!(b.menus[0].items[1].target, Target::Page("posts".into()));
    assert_eq!(note_lines(&b), ["Shortcode/contact-form ×1"]);
}

#[test]
fn jekyll_site() {
    let b = bundle("notes.zip", &folder("jekyll"));
    assert_eq!(b.site.url.as_deref(), Some("https://notes.example"));
    let hello = item(&b, "posts", "hello-world");
    assert_eq!(
        hello.title, "Hello: world",
        "read although the YAML is wrong"
    );
    assert_eq!(
        hello.old_address.as_deref(),
        Some("/meta/site/hello-world/")
    );
    assert_eq!(dates::iso_day(hello.dates.published.unwrap()), "2022-02-03");
    assert_eq!(
        hello.body.as_deref().unwrap(),
        "<p>First <em>post</em>.</p><figure><img src=\"archive:assets/me.png\" alt=\"me\"></figure>\
         <pre><code class=\"language-ruby\">puts \"hi\"</code></pre>\
         <p>See <a href=\"/food/soup/\">the soup</a> and <a href=\"/again/\">next</a>.</p>"
    );
    for draft in ["again", "idea"] {
        let post = item(&b, "posts", draft);
        assert_eq!(post.status, Status::Draft, "{draft}");
        assert_eq!(post.old_address, None);
    }
    let recipes = collection(&b, "recipes");
    assert_eq!(recipes.route.as_deref(), Some("food"));
    assert_eq!(
        field_kinds(recipes),
        [
            "title: Text",
            "body: RichText",
            "minutes: Number",
            "vegan: Bool"
        ]
    );
    assert_eq!(b.pages.len(), 1);
    assert_eq!(b.pages[0].old_address.as_deref(), Some("/about/"));
    assert_eq!(b.redirects.len(), 1);
    assert_eq!(note_lines(&b), ["File/front matter ×1"]);
}

#[test]
fn astro_site() {
    let b = bundle("astro.zip", &folder("astro"));
    let first = item(&b, "blog", "first-post");
    assert_eq!(first.excerpt.as_deref(), Some("It begins"));
    assert_eq!(
        first.image.as_ref().unwrap().key,
        "archive:src/assets/hero.jpg"
    );
    assert_eq!(
        first.body.as_deref(),
        Some("<p>Text with in it.</p><figure><img src=\"archive:src/assets/inside.png\" alt=\"alt\"></figure>")
    );
    assert_eq!(first.old_address.as_deref(), Some("/blog/first-post/"));
    assert_eq!(collection(&b, "blog").route.as_deref(), Some("blog"));
    assert_eq!(b.pages[0].path, "colophon");
    assert_eq!(note_lines(&b), ["Element/chart ×1"]);
}

#[test]
fn one_file_or_a_loose_folder() {
    let b = bundle("My note.md", b"# A note\n\nWith *text*.\n");
    assert_eq!(b.pages.len(), 1);
    assert_eq!(b.pages[0].path, "my-note");
    assert_eq!(b.pages[0].title, "A note");
    assert_eq!(b.pages[0].body, "<p>With <em>text</em>.</p>");

    // Notes that link to each other by name, with no settings at all.
    let b = bundle(
        "vault.zip",
        &zip(&[
            (
                "vault/Garden/Roses.md",
                b"See [[Tulips]] and ![[red rose.png]]",
            ),
            ("vault/Garden/Tulips.md", b"Back to [[Roses|the roses]]"),
            ("vault/red rose.png", b"x"),
        ]),
    );
    let roses = b.pages.iter().find(|p| p.path == "garden/roses").unwrap();
    assert_eq!(
        roses.body,
        "<p>See <a href=\"/Garden/Tulips/\">Tulips</a> and</p><figure><img src=\"archive:vault/red rose.png\" alt=\"\"></figure>"
    );
}

#[test]
fn the_title_of_a_picture_is_its_caption_and_a_list_that_goes_on_is_named() {
    let text = b"# Oak\n\n![A plank](https://example.com/oak.jpg \"Cut in *March* & dried\")\n\n\
        ![Pine](https://example.com/pine.jpg \"Pine\")\n\n1. Saw\n\nThen wait.\n\n3. Oil\n4. Rub\n";
    let b = bundle("oak.md", text);
    let body = &b.pages[0].body;
    let caption = "alt=\"A plank\"><figcaption>Cut in *March* &amp; dried</figcaption></figure>";
    assert!(body.contains(caption), "{body}");
    assert_eq!(body.matches("<figcaption>").count(), 1, "{body}");
    assert!(body.contains("<ol><li>Oil</li><li>Rub</li></ol>"), "{body}");
    let notes: Vec<&str> = b.notes.iter().map(|note| note.name.as_str()).collect();
    assert_eq!(notes, ["start=\"3\""], "{:?}", b.notes);

    // The title of a picture in HTML is mostly the name of its file.
    let html = b"<html><body><main><p>Words</p><img src=\"https://example.com/oak.jpg\" alt=\"\" title=\"IMG_1\"></main></body></html>";
    let b = bundle("site.zip", &zip(&[("index.html", html)]));
    assert!(!format!("{:?}", b.pages).contains("IMG_1"));
}
