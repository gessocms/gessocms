//! Large files, written by a script.

use super::*;
use crate::media::memtest::thread_peak_of;
use std::io::{BufReader, BufWriter, Write};

/// A WordPress export of `posts` articles, each with `comments` comments and
/// a dozen settings of plugins, as real ones have.
fn write_wxr(out: &mut dyn Write, posts: usize, paragraphs: usize, comments: usize) {
    let text = "Oak is strong, and it is patient with people who are not. ".repeat(6);
    write!(
        out,
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<rss version=\"2.0\" xmlns:content=\"http://purl.org/rss/1.0/modules/content/\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:excerpt=\"http://wordpress.org/export/1.2/excerpt/\" xmlns:wp=\"http://wordpress.org/export/1.2/\"><channel><title>Large</title><link>https://large.example</link><wp:wxr_version>1.2</wp:wxr_version><wp:base_site_url>https://large.example</wp:base_site_url><wp:base_blog_url>https://large.example</wp:base_blog_url>"
    )
    .unwrap();
    for i in 0..20 {
        write!(out, "<wp:category><wp:term_id>{i}</wp:term_id><wp:category_nicename>topic-{i}</wp:category_nicename><wp:cat_name><![CDATA[Topic {i}]]></wp:cat_name></wp:category>").unwrap();
    }
    for i in 1..=posts {
        let (month, day) = (1 + i % 12, 1 + i % 28);
        write!(
            out,
            "<item><title><![CDATA[Article {}]]></title><link>https://large.example/2024/{month:02}/article-{i}/</link><dc:creator><![CDATA[writer{}]]></dc:creator><content:encoded><![CDATA[<!-- wp:image --><figure class=\"wp-block-image\"><img src=\"https://large.example/wp-content/uploads/2024/{month:02}/{i}-300x200.jpg\" alt=\"\"/></figure><!-- /wp:image -->",
            i % 50,
            i % 7,
        )
        .unwrap();
        for p in 0..paragraphs {
            write!(out, "<!-- wp:paragraph --><p>{p} {text}<a href=\"https://large.example/2024/{:02}/article-{}/\">Next</a></p><!-- /wp:paragraph -->\n\n", 1 + (i + 1) % 12, i + 1).unwrap();
        }
        write!(out, "]]></content:encoded><wp:post_id>{i}</wp:post_id><wp:post_date_gmt>2024-{month:02}-{day:02} 10:00:00</wp:post_date_gmt><wp:post_name>article-{i}</wp:post_name><wp:status>publish</wp:status><wp:post_type>post</wp:post_type><category domain=\"category\" nicename=\"topic-{}\"><![CDATA[Topic {}]]></category>", i % 20, i % 20).unwrap();
        for m in 0..12 {
            write!(out, "<wp:postmeta><wp:meta_key>_plugin_setting_{m}</wp:meta_key><wp:meta_value><![CDATA[a:1:{{s:5:\"value\";s:3:\"{:03}\";}}]]></wp:meta_value></wp:postmeta>", i % 1000).unwrap();
        }
        for c in 0..comments {
            write!(out, "<wp:comment><wp:comment_id>{i}{c}</wp:comment_id><wp:comment_approved>1</wp:comment_approved><wp:comment_content><![CDATA[{text}{text}{text}]]></wp:comment_content></wp:comment>").unwrap();
        }
        write!(out, "</item>").unwrap();
    }
    write!(out, "</channel></rss>").unwrap();
}

#[test]
fn several_hundred_articles() {
    let mut xml = Vec::new();
    write_wxr(&mut xml, 600, 3, 2);
    let b = bundle("large.xml", &xml);
    let posts = collection(&b, "posts");
    assert_eq!(posts.items.len(), 600);
    assert_eq!(b.media.len(), 600);
    assert_eq!(b.comments.total, 1200);
    let slugs: std::collections::BTreeSet<&str> =
        posts.items.iter().map(|i| i.slug.as_str()).collect();
    assert_eq!(slugs.len(), 600);
    let site = SiteSnapshot::default();
    let p = plan(&b, &site);
    super::plan::check_plan(&p, &site);
    assert_eq!(p.counts.published, 600 + 20 + 7);
    assert_eq!(p.media.hosts[0].files, 600);
    // Every article links to the next one three times; the last has no next.
    assert_eq!((p.links.updated, p.links.broken), (599 * 3, 3));
    assert_eq!(p.redirects.len(), 600 + 20 + 7);
}

/// Hundreds of files and rows of the other formats.
#[test]
fn several_hundred_of_everything() {
    let files: Vec<(String, Vec<u8>)> = (0..700)
        .map(|i| {
            let day = 1 + i % 28;
            let text = format!("---\ntitle: Note {i}\ndate: 2024-02-{day:02}\ntags: [t{}, all]\n---\n\nSee [next]({}.md).\n", i % 9, i + 1);
            (format!("content/posts/{i}.md"), text.into_bytes())
        })
        .collect();
    let files: Vec<(&str, &[u8])> = files.iter().map(|(n, b)| (n.as_str(), &b[..])).collect();
    let b = bundle("notes.zip", &zip(&files));
    assert_eq!(collection(&b, "posts").items.len(), 700);
    assert_eq!(collection(&b, "tags").items.len(), 10);
    let p = plan(&b, &SiteSnapshot::default());
    assert_eq!(p.links.updated, 699);

    let mut csv = String::from("Title,Slug,Price,Day,Kind\n");
    for i in 0..900 {
        csv.push_str(&format!(
            "\"Row, {i}\",row-{i},{i}.5,2024-01-{:02},{}\n",
            1 + i % 28,
            ["a", "b", "c"][i % 3]
        ));
    }
    let b = bundle("rows.csv", csv.as_bytes());
    assert_eq!(
        field_kinds(&b.collections[0]),
        ["title: Text", "price: Number", "day: Date", "kind: Select"]
    );
    assert_eq!(b.collections[0].items.len(), 900);
}

fn big_file(name: &str, write: impl Fn(&mut dyn Write)) -> (std::path::PathBuf, u64) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/import-scale");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{}-{name}", std::process::id()));
    let mut out = BufWriter::new(std::fs::File::create(&path).unwrap());
    write(&mut out);
    out.flush().unwrap();
    let size = std::fs::metadata(&path).unwrap().len();
    (path, size)
}

fn peak(name: &str, path: &std::path::Path) -> (ImportBundle, usize) {
    let (result, peak) = thread_peak_of(|| {
        let input = BufReader::new(std::fs::File::open(path).unwrap());
        parse(name, input, &ParseOptions::default())
    });
    (result.unwrap(), peak)
}

/// 50 MB of which nearly all is comments: they are counted as they pass and
/// never held.
#[test]
fn fifty_megabytes_stream_through() {
    let (path, size) = big_file("comments.xml", |out| write_wxr(out, 300, 2, 145));
    let started = std::time::Instant::now();
    let (b, peak) = peak("large.xml", &path);
    println!("{size} bytes, peak {peak}, {:?}", started.elapsed());
    std::fs::remove_file(&path).unwrap();
    assert!(size > 50_000_000, "{size}");
    assert_eq!(b.comments.total, 300 * 145);
    assert_eq!(collection(&b, "posts").items.len(), 300);
    assert!(peak < 8_000_000, "{peak} bytes for {size}");
}

/// 50 MB of articles have to be held, but not several times over.
#[test]
fn fifty_megabytes_of_articles() {
    let (path, size) = big_file("articles.xml", |out| write_wxr(out, 5000, 19, 0));
    let started = std::time::Instant::now();
    let (b, peak) = peak("large.xml", &path);
    println!("{size} bytes, peak {peak}, {:?}", started.elapsed());
    std::fs::remove_file(&path).unwrap();
    assert!(size > 50_000_000, "{size}");
    assert_eq!(collection(&b, "posts").items.len(), 5000);
    assert!((peak as u64) < size * 2, "{peak} bytes for {size}");
}
