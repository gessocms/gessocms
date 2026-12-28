//! The guides for people who come from another system: the program that a page
//! shows is run over the file that it shows, and the result is imported.

use super::*;
use std::process::Command;

/// Run the commands of a page of the docs in a folder of their own, and read `file`.
fn after(page: &str, file: &str) -> Vec<u8> {
    after_with(page, file, str::to_owned)
}

/// [`after`], over a changed copy of the file that the page shows.
fn after_with(page: &str, file: &str, change: impl Fn(&str) -> String) -> Vec<u8> {
    let docs = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs-site/content/run");
    let text = std::fs::read_to_string(format!("{docs}/{page}.md")).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let (mut before, mut lines) = ("", text.lines());
    while let Some(line) = lines.next() {
        if let Some(kind) = line.strip_prefix("```") {
            let block: Vec<&str> = lines.by_ref().take_while(|l| *l != "```").collect();
            let block = block.join("\n");
            let mark = before.strip_prefix("<!-- ").unwrap_or_default();
            if let Some(name) = mark.strip_prefix("file: ") {
                let name = name.trim_end_matches(" -->");
                std::fs::write(dir.path().join(name), change(&block)).unwrap();
            } else if kind == "sh" && !mark.starts_with("not run") {
                let mut bash = Command::new("bash");
                let done = bash.args(["-ec", &block]).current_dir(dir.path()).output();
                let done = done.unwrap();
                let said = String::from_utf8_lossy(&done.stderr);
                assert!(done.status.success(), "{page}: {said}");
            }
        }
        before = line;
    }
    std::fs::read(dir.path().join(file)).unwrap()
}

#[test]
fn a_post_of_each_system_comes_in_with_its_formats_and_picture() {
    let pages = [
        "contentful",
        "sanity",
        "strapi",
        "payload",
        "directus",
        "drupal",
    ];
    for page in pages {
        let b = bundle("posts.json", &after(page, "posts.json"));
        let posts = collection(&b, "posts");
        assert_eq!(posts.kind, CollectionKind::Posts, "{page}");
        // Drupal has no slug beside the whole address.
        let slug = match page {
            "drupal" => "why-we-like-oak",
            _ => "why-oak",
        };
        let post = item(&b, "posts", slug);
        assert_eq!(post.title, "Why we like oak", "{page}");
        assert_eq!(post.status, Status::Published, "{page}");
        let day = post.dates.published.map(dates::iso_day);
        assert_eq!(day.as_deref(), Some("2024-03-06"), "{page}");
        let body = post.body.as_deref().unwrap();
        for part in [
            "<h2>It lasts</h2>",
            "Oak is <strong>strong</strong>. See ",
            "<a href=\"https://example.com/care\">how to care for it</a>",
            "Oil it once a year",
        ] {
            assert!(body.contains(part), "{page}: {part} is not in {body}");
        }
        assert!(body.contains("<ul><li>"), "{page}: {body}");
        let picture = b
            .media
            .iter()
            .find(|file| format!("{:?}", file.source).contains("oak") || page == "directus");
        let picture = picture.unwrap_or_else(|| panic!("{page}: no picture"));
        assert!(
            format!("{:?}", picture.source).contains("https://"),
            "{page}"
        );
        let grouped = b
            .collections
            .iter()
            .any(|c| c.key == "categories" || c.key == "tags");
        assert_eq!(
            grouped,
            !matches!(page, "contentful" | "directus"),
            "{page}"
        );
        let written = b.authors.iter().any(|author| author.name == "Mara Lind");
        assert_eq!(
            written,
            matches!(page, "sanity" | "directus" | "drupal"),
            "{page}"
        );
        if page == "drupal" {
            assert_eq!(post.old_address.as_deref(), Some("/journal/why-oak"));
        }
    }
}

/// A post nobody finished, or with a relation the address did not ask for, comes
/// in with what it has, and the posts beside it too.
#[test]
fn a_post_without_one_of_its_fields_is_not_lost() {
    type Step = Result<String, usize>;
    fn all(value: &Value, at: &mut Vec<Step>, found: &mut Vec<Vec<Step>>) {
        let below: Vec<(Step, &Value)> = match value {
            Value::Object(map) => map.iter().map(|(k, v)| (Ok(k.clone()), v)).collect(),
            Value::Array(list) => list.iter().enumerate().map(|(i, v)| (Err(i), v)).collect(),
            _ => return,
        };
        for (step, value) in below {
            at.push(step);
            if matches!(at.last(), Some(Ok(_))) {
                found.push(at.clone());
            }
            all(value, at, found);
            at.pop();
        }
    }
    // Where the posts are, and what may be only an id, or a list.
    let pages: [(&str, &str, &[&str]); 6] = [
        ("contentful", "items", &["heroImage", "body"]),
        ("sanity", "result", &["body", "categories", "author"]),
        ("strapi", "data", &["cover", "category", "body"]),
        ("payload", "docs", &["heroImage", "categories", "content"]),
        ("directus", "data", &["author", "image"]),
        ("drupal", "data", &[]),
    ];
    for (page, posts, loose) in pages {
        let count = std::cell::Cell::new(0);
        let made = after_with(page, "posts.json", |text| {
            let mut file: Value = serde_json::from_str(text).unwrap();
            let whole = file[posts][0].clone();
            let mut found = Vec::new();
            all(&whole, &mut Vec::new(), &mut found);
            let mut list = vec![whole.clone()];
            for path in found {
                let Some((Ok(last), before)) = path.split_last() else {
                    continue;
                };
                // Every record in the answers of Drupal has an id.
                if last == "id" {
                    continue;
                }
                let mut values = vec![None, Some(Value::Null)];
                if loose.contains(&last.as_str()) {
                    values.extend(["a1".into(), 7.into(), Value::Array(Vec::new())].map(Some));
                }
                for value in values {
                    let mut post = whole.clone();
                    let place = before.iter().fold(&mut post, |at, step| match step {
                        Ok(key) => &mut at[key.as_str()],
                        Err(index) => &mut at[*index],
                    });
                    let place = place.as_object_mut().unwrap();
                    match value {
                        Some(value) => place.insert(last.clone(), value),
                        None => place.remove(last),
                    };
                    list.push(post);
                }
            }
            count.set(list.len());
            file[posts] = Value::Array(list);
            file.to_string()
        });
        let made: Vec<Value> = serde_json::from_slice(&made).unwrap();
        assert!(count.get() > 10, "{page}");
        assert_eq!(made.len(), count.get(), "{page}");
        assert!(made.iter().all(|post| post["image"] != "https:"), "{page}");
    }
}

#[test]
fn a_table_and_the_feed_of_wix() {
    let b = bundle("new-products.csv", &after("wix", "new-products.csv"));
    let products = collection(&b, "new-products");
    assert_eq!(
        field_kinds(products),
        ["title: Text", "image: Image", "price: Number"]
    );
    let feed = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:content="http://purl.org/rss/1.0/modules/content/" version="2.0">
<channel><title><![CDATA[Oak & Co]]></title><link>https://www.oak.example/blog</link>
<item><title><![CDATA[Why we like oak]]></title><description><![CDATA[It lasts.]]></description>
<link>https://www.oak.example/post/why-oak</link><guid isPermaLink="false">65f0</guid>
<category><![CDATA[Wood]]></category><pubDate>Wed, 06 Mar 2024 09:00:00 GMT</pubDate>
<enclosure url="https://static.wixstatic.com/media/a1b2c3~mv2.jpg" length="0" type="image/jpeg"/>
<dc:creator>Mara Lind</dc:creator>
<content:encoded><![CDATA[<p>Oak is <strong>strong</strong>.</p>]]></content:encoded></item>
</channel></rss>"#;
    let b = bundle("blog-feed.xml", feed.as_bytes());
    let post = item(&b, "posts", "why-oak");
    assert_eq!(post.old_address.as_deref(), Some("/post/why-oak"));
    assert!(post
        .body
        .as_deref()
        .unwrap()
        .contains("<strong>strong</strong>"));
}

/// Squarespace writes an export of WordPress with its own name as the maker.
#[test]
fn the_export_of_squarespace() {
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:excerpt="http://wordpress.org/export/1.2/excerpt/" xmlns:content="http://purl.org/rss/1.0/modules/content/" xmlns:wfw="http://wellformedweb.org/CommentAPI/" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:wp="http://wordpress.org/export/1.2/">
<channel><title>Oak</title><link>https://www.oak.example</link><description/><language>en-US</language>
<wp:wxr_version>1.2</wp:wxr_version><wp:base_site_url>https://www.oak.example</wp:base_site_url>
<wp:author><wp:author_id>1</wp:author_id><wp:author_login>mara@oak.example</wp:author_login><wp:author_display_name><![CDATA[Mara Lind]]></wp:author_display_name></wp:author>
<item><title>About</title><link>/about</link><content:encoded><![CDATA[<div class="sqs-layout sqs-grid-12 columns-12"><div class="row sqs-row"><div class="col sqs-col-12 span-12"><div class="sqs-block html-block sqs-block-html"><div class="sqs-block-content"><h1>Who we are</h1><p>Two people and a saw.</p></div></div></div></div></div>]]></content:encoded>
<wp:post_name>about</wp:post_name><wp:post_type>page</wp:post_type><wp:post_id>1</wp:post_id><wp:status>publish</wp:status></item>
<item><title>Why we like oak</title><link>/journal/why-oak</link><pubDate>Wed, 06 Mar 2024 09:00:00 +0000</pubDate>
<content:encoded><![CDATA[<div class="sqs-layout"><div class="sqs-block image-block"><img src="https://images.squarespace-cdn.com/content/v1/65f0/oak.jpg" alt="A plank"/></div><div class="sqs-block html-block"><p>Oak is <strong>strong</strong>.</p></div></div>]]></content:encoded>
<wp:post_name>journal/why-oak</wp:post_name><wp:post_type>post</wp:post_type><wp:post_id>2</wp:post_id><wp:status>publish</wp:status>
<wp:post_date>2024-03-06 09:00:00</wp:post_date><category domain="category" nicename="wood"><![CDATA[Wood]]></category><dc:creator>mara@oak.example</dc:creator></item>
</channel></rss>"#;
    let b = bundle("Squarespace-Wordpress-Export.xml", xml.as_bytes());
    assert_eq!(b.format, Format::WordPress);
    let page = b.pages.iter().find(|page| page.title == "About").unwrap();
    assert!(format!("{page:?}").contains("Two people and a saw."));
    let posts = collection(&b, "posts");
    let post = &posts.items[0];
    assert_eq!(post.old_address.as_deref(), Some("/journal/why-oak"));
    assert!(post
        .body
        .as_deref()
        .unwrap()
        .contains("Oak is <strong>strong</strong>."));
    assert!(b
        .media
        .iter()
        .any(|file| format!("{:?}", file.source).contains("oak.jpg")));
}
