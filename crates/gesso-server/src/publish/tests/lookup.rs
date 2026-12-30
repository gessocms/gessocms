//! The files behind the search box: every word of a page is in them, a change
//! leaves what a full build would write, and a visitor loads little of them.

use super::items::{page_of, post_template, Blog};
use super::*;
use crate::http::encoding::{compress, Coding};
use gesso_core::content::Item;
use gesso_render::{lookup_list, room, room_of, rooms, Before, PageMeta, Room};
use serde_json::Value;

/// The addresses of the pages that a visitor finds by this word.
fn found(blog: &Blog, word: &str) -> Vec<String> {
    let list: Value = serde_json::from_str(&blog.read("search-index.json")).unwrap();
    let mut urls = Vec::new();
    for room in list["rooms"].as_array().unwrap() {
        let name = |of: &Value| of.as_str().unwrap().to_owned();
        for words in room["words"].as_array().unwrap() {
            let file = blog.read(&format!("media/gesso/words-{}.txt", name(&words[1])));
            let Some(line) = file
                .lines()
                .find(|line| line.split(' ').next() == Some(word))
            else {
                continue;
            };
            let mut at = 0;
            for step in line.split_once(' ').unwrap().1.split(',') {
                at += usize::from_str_radix(step.trim_end_matches('!'), 36).unwrap();
                let pages = name(&room["pages"][at / 32]);
                let pages = blog.read(&format!("media/gesso/pages-{pages}.json"));
                let pages: Value = serde_json::from_str(&pages).unwrap();
                urls.push(name(&pages[at % 32][0]));
            }
        }
    }
    urls.sort();
    urls
}

#[tokio::test]
async fn every_word_is_found_also_after_a_change() {
    let mut blog = Blog::new(9).await;
    let template = blog.template(&blog.posts, post_template()).await;
    let body = |end: &str| json!(format!("<p>{} {end}</p>", "Flour and water. ".repeat(400)));
    let first = blog.id(&blog.posts, "post-1").await;
    let write = |end| move |item: &mut Item| drop(item.data.insert("body".into(), body(end)));
    blog.edit(&first, write("Xylophone"), true).await;
    blog.env.check("no box").await;
    assert!(!blog.has("search-index.json"), "nobody can search");

    let list = super::items::list("all", "articles", json!({ "per_page": 3 }));
    let index = blog.index.clone();
    let search = json!({ "id": "s", "kind": "search" });
    blog.design(&index, page_of(&[search, list])).await;
    blog.env.check("a box").await;
    assert_eq!(found(&blog, "xylophone"), ["/blog/post-1/"]);
    assert_eq!(found(&blog, "flour"), ["/blog/post-1/"]);

    // The other pages are read back from the files of the last publish.
    let third = blog.id(&blog.posts, "post-3").await;
    blog.edit(&third, write("Zither"), true).await;
    let report = blog.env.check("another word").await;
    assert!(report.rendered < 5, "{}", report.rendered);
    assert_eq!(found(&blog, "zither"), ["/blog/post-3/"]);
    assert_eq!(found(&blog, "flour"), ["/blog/post-1/", "/blog/post-3/"]);
    blog.edit(&first, write("Harp"), true).await;
    blog.env.check("a word is gone").await;
    assert!(found(&blog, "xylophone").is_empty());
    assert_eq!(found(&blog, "harp"), ["/blog/post-1/"]);
    assert!(!blog.env.check("nothing changed").await.changed);

    // Somebody changed a file: the words are worked out from the pages again.
    let folder = blog.env.live().join("media/gesso");
    let files = fs::read_dir(&folder).unwrap().map(|file| file.unwrap());
    let words = files.map(|file| file.path());
    let words = words.filter(|path| {
        path.file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("words-")
    });
    let words: Vec<_> = words.collect();
    assert_eq!(words.len(), 1);
    fs::write(&words[0], "nothing 0\n").unwrap();
    blog.edit(&third, write("Zither and lute"), true).await;
    blog.env.check("a changed file").await;
    assert_eq!(found(&blog, "lute"), ["/blog/post-3/"]);
    assert_eq!(found(&blog, "harp"), ["/blog/post-1/"]);

    let quiet = |item: &mut Item| drop(item.seo.insert("noindex".into(), json!(true)));
    blog.edit(&first, quiet, true).await;
    blog.env.check("one is not for search engines").await;
    assert!(found(&blog, "harp").is_empty());
    published::unpublish_page(&blog.env.pool, &template)
        .await
        .ok();
    blog.env.check("without a template").await;
    blog.design(&index, page_of(&[])).await;
    blog.env.check("the box is gone").await;
    assert!(!blog.has("search-index.json") && !words[0].exists());
}

/// Numbers that look like chance and are the same in every run.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1_u64 << 53) as f64
    }

    /// Few words come often and most come seldom, as in any language.
    fn word(&mut self) -> String {
        let mut n = (60_000_f64.powf(self.next())) as u64 * 2_654_435_761 % 3_200_000;
        let mut word = String::new();
        for _ in 0..3 {
            word.push(char::from(b"bcdfghklmnprstvz"[(n % 16) as usize]));
            word.push(char::from(b"aeiou"[(n / 16 % 5) as usize]));
            n /= 80;
        }
        word
    }
}

struct Loads {
    /// The list, and all that a question of two words needs besides.
    list: usize,
    question: usize,
    /// All files as they are on the disk.
    all: usize,
    files: usize,
    millis: u128,
}

/// Pages of 600 words each.
fn loads(pages: usize) -> Loads {
    let mut dice = Dice(88_172_645_463_325_252);
    let metas = (0..pages).map(|n| {
        let mut words: Vec<String> = (0..600).map(|_| dice.word()).collect();
        let meta = PageMeta {
            slug: format!("blog/{}-{n}", words[0]),
            title: words[..6].join(" "),
            line: Some(words[6..30].join(" ")),
            ..PageMeta::default()
        };
        words.sort();
        words.dedup();
        (meta, words.join("\n"))
    });
    let metas: Vec<(PageMeta, String)> = metas.collect();
    let many = rooms(pages);
    let started = std::time::Instant::now();
    let made: Vec<(Room, Vec<(String, String)>)> = (0..many)
        .map(|nth| {
            let own = metas.iter().filter(|(m, _)| room_of(&m.slug, many) == nth);
            let own: Vec<_> = own.collect();
            let said = own.iter().enumerate();
            let said: Vec<_> = said.map(|(at, (_, w))| (at as u32, w.clone())).collect();
            let own: Vec<&PageMeta> = own.iter().map(|(meta, _)| meta).collect();
            let before = Before {
                files: &[],
                to: &[],
            };
            room(&own, &before, &said).unwrap()
        })
        .collect();
    let millis = started.elapsed().as_millis();
    let sent = |body: &str| compress(body.as_bytes(), Coding::Gzip, 6).unwrap().len();
    let list = lookup_list(&made.iter().map(|(room, _)| room).collect::<Vec<_>>());
    // What the script asks for, for a word that is on many pages and one on few.
    let mut question = 0;
    for word in ["bobaca", "tirume"] {
        for (room, files) in &made {
            let at = room.words.partition_point(|(first, _)| &**first <= word);
            question += sent(&files[at.saturating_sub(1)].1);
        }
    }
    let results = made
        .iter()
        .flat_map(|(room, files)| &files[room.words.len()..]);
    let mut results: Vec<usize> = results.map(|(_, body)| sent(body)).collect();
    results.sort_unstable_by(|a, b| b.cmp(a));
    question += results.iter().take(8).sum::<usize>();
    let all = made.iter().flat_map(|(_, files)| files);
    Loads {
        list: sent(&list),
        question,
        all: all.clone().map(|(_, body)| body.len()).sum(),
        files: all.count() + 1,
        millis,
    }
}

/// docs/BENCHMARKS.md has these numbers. Before, the box loaded one file with
/// the first 1,000 characters of each page.
#[test]
fn a_visitor_loads_little_however_large_the_site_is() {
    for (pages, list, question) in [
        (100, 1 << 10, 80 << 10),
        (1000, 4 << 10, 80 << 10),
        (5000, 16 << 10, 120 << 10),
    ] {
        let loads = loads(pages);
        println!(
            "{pages} pages: list {} B, question {} B, {} files with {} B, made in {} ms",
            loads.list, loads.question, loads.files, loads.all, loads.millis
        );
        assert!(
            loads.list <= list,
            "{pages} pages: list of {} B",
            loads.list
        );
        assert!(
            loads.question <= question,
            "{pages} pages: {} B",
            loads.question
        );
    }
}
