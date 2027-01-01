//! A change goes online in an order that visitors do not notice, one that is cut
//! off is finished, and only files that differ are written.

use super::items::{list, post_template, Blog};
use super::*;
use crate::publish::build::publish_in_steps;
use crate::publish::steps::{Done, Steps};
use gesso_core::content::Item;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;

type Files = BTreeMap<String, String>;

/// Every page and text file that visitors can ask for.
fn texts(root: &Path) -> Files {
    let files = all_files(root).into_iter();
    let files = files.filter(|rel| !rel.starts_with("media/") && !rel.starts_with('.'));
    let files = files.filter(|rel| !is_copy(rel));
    files
        .map(|rel| {
            let body = fs::read_to_string(root.join(&rel)).unwrap();
            (rel, body)
        })
        .collect()
}

/// The addresses of this site that a page leads to and that do not answer.
fn broken_links(files: &Files) -> BTreeSet<String> {
    let pages = files.iter().filter(|(rel, _)| rel.ends_with(".html"));
    let links = pages.flat_map(|(_, body)| body.split("href=\"/").skip(1));
    let links = links.filter_map(|link| link.split(['"', '#', '?']).next());
    let paths = links.map(|link| link.trim_end_matches('/'));
    let broken = paths.filter(|path| {
        let page = match *path {
            "" => "index.html".to_owned(),
            path => format!("{path}/index.html"),
        };
        !files.contains_key(&page) && !files.contains_key(*path) && !path.starts_with("media/")
    });
    broken.map(str::to_owned).collect()
}

async fn publish(blog: &Blog, steps: Steps) -> Done {
    let live = blog.env.live();
    let mut req = request(&live, &blog.env.tmp.path().join("data"));
    req.base_url = None;
    req.media_dir = Some(blog.env.media_dir.clone());
    req.incremental = true;
    publish_in_steps(&blog.env.pool, req, steps).await.unwrap()
}

/// Posts with the ones next to them below, and all of them in a list.
async fn large() -> Blog {
    let mut blog = Blog::new(30).await;
    blog.template(&blog.posts, template("text")).await;
    blog.env.check("first").await;
    blog
}

fn template(kind: &str) -> Value {
    let mut tree = post_template();
    tree["children"][0]["kind"] = json!(kind);
    let near = list("more", "articles", json!({ "near": true, "limit": 2 }));
    tree["children"].as_array_mut().unwrap().push(near);
    tree
}

/// One of everything: another design, a new post, one that is corrected, one
/// that moves the parts of the list, and one that is taken offline.
async fn change(blog: &Blog, template_id: &str) {
    blog.design(template_id, template("heading")).await;
    blog.post(30).await;
    let title = |item: &mut Item| {
        item.data.insert("title".into(), json!("Corrected"));
    };
    let corrected = blog.id(&blog.posts, "post-12").await;
    blog.edit(&corrected, title, true).await;
    let gone = blog.id(&blog.posts, "post-20").await;
    let mut conn = blog.env.pool.acquire().await.unwrap();
    published::unpublish_in(&mut conn, &Target::item(&gone))
        .await
        .unwrap();
}

async fn template_of(blog: &Blog) -> String {
    let id = "SELECT template_page_id FROM collections WHERE id = ?";
    let id = sqlx::query_scalar(id).bind(&blog.posts.id);
    id.fetch_one(&blog.env.pool).await.unwrap()
}

#[tokio::test]
async fn what_visitors_look_for_is_online_before_the_rest() {
    let mut blog = large().await;
    let template = template_of(&blog).await;
    change(&blog, &template).await;
    let (tell, told) = mpsc::channel();
    let root = blog.env.live();
    let steps = Steps {
        online: Some(Box::new(move |report| {
            tell.send((report, texts(&root))).unwrap();
        })),
        ..Steps::default()
    };
    let done = publish(&blog, steps).await;
    assert!(done.left.is_none());
    let (first, files) = told.recv().unwrap();
    assert!(first.changed && first.rendered < done.report.rendered);

    for rel in [
        "blog/post-30/index.html",
        "blog/index.html",
        "news/index.html",
        "blog/feed.xml",
    ] {
        assert!(files[rel].contains("Post 30"), "{rel}");
    }
    assert!(files["blog/post-12/index.html"].contains("Corrected"));
    assert!(!files.contains_key("blog/post-20/index.html"));
    assert!(!files["sitemap.xml"].contains("post-20/"));
    // The others still have the design of before.
    let old = &files["blog/post-3/index.html"];
    assert!(old.contains(">Post 3</p>"), "{old}");
    assert!(!texts(&blog.env.live())["blog/post-3/index.html"].contains(">Post 3</p>"));
    // The page in the fixture leads to one that never was. Until its turn comes,
    // a page of the list can still name the post.
    let never = broken_links(&texts(&blog.env.live()));
    let mut broken = broken_links(&files);
    broken.remove("blog/post-20");
    assert_eq!(broken, never);
    let same = blog.env.check("after all of it").await;
    assert_eq!((same.changed, same.rendered), (false, 0));
}

/// Links follow a post to its new address in the second step. Until then they
/// lead to the old one, which sends visitors on.
#[tokio::test]
async fn links_to_a_post_that_moved_follow_after_it() {
    let mut blog = large().await;
    for n in 0..30 {
        let body = |item: &mut Item| {
            let text = r#"<p><a href="/blog/post-3/?a=1">Read this</a></p>"#;
            item.data.insert("body".into(), json!(text));
        };
        let id = blog.id(&blog.posts, &format!("post-{n}")).await;
        blog.edit(&id, body, true).await;
    }
    let mut tree = template("text");
    tree["children"][2]["props"]["rich"] = json!(true);
    blog.design(&template_of(&blog).await, tree).await;
    blog.env.check("with links").await;

    let moved = blog.id(&blog.posts, "post-3").await;
    blog.edit(&moved, |item| item.slug = "moved".into(), true)
        .await;
    let (tell, told) = mpsc::channel();
    let root = blog.env.live();
    let steps = Steps {
        online: Some(Box::new(move |_| tell.send(texts(&root)).unwrap())),
        ..Steps::default()
    };
    publish(&blog, steps).await;
    let leads = |files: &Files, to: &str| {
        let link = format!(r#"href="/blog/{to}/?a=1""#);
        files.values().filter(|body| body.contains(&link)).count()
    };
    let first = told.recv().unwrap();
    assert!(first.contains_key("blog/moved/index.html"));
    assert!(leads(&first, "post-3") > 0, "no second step");
    let done = texts(&blog.env.live());
    assert_eq!((leads(&done, "post-3"), leads(&done, "moved")), (0, 30));
    let never = broken_links(&done);
    assert!(!never.contains("blog/moved"));
    let sent_on = |path: &String| path == "blog/post-3";
    assert!(broken_links(&first).difference(&never).all(sent_on));
    let same = blog.env.check("after all of it").await;
    assert_eq!((same.changed, same.rendered), (false, 0));
}

#[tokio::test]
async fn a_change_of_somebody_else_goes_before_the_rest_of_a_large_one() {
    let mut blog = large().await;
    let template = template_of(&blog).await;
    change(&blog, &template).await;
    let looks = AtomicUsize::new(0);
    let steps = Steps {
        newer: Some(Box::new(move || looks.fetch_add(1, Ordering::Relaxed) == 1)),
        ..Steps::default()
    };
    let stopped = publish(&blog, steps).await;
    let made = stopped.report.rendered;
    assert!(stopped.left.is_some());
    let live = blog.env.live();
    let frozen = || archive::snapshot(&live, "https://gesso.test", false);
    // Nobody downloads or deploys parts of two sites, but waits for the rest.
    let now = archive::take(&live, "https://gesso.test", false);
    assert!(matches!(now, Err(PublishError::Busy(_))));
    let short = std::time::Duration::from_millis(200);
    assert!(tokio::time::timeout(short, frozen()).await.is_err());

    let body = |item: &mut Item| {
        item.data.insert("body".into(), json!("<p>At once</p>"));
    };
    let other = blog.id(&blog.posts, "post-5").await;
    blog.edit(&other, body, true).await;
    let (tell, told) = mpsc::channel();
    let root = blog.env.live();
    let steps = Steps {
        trusted: true,
        resume: stopped.left,
        online: Some(Box::new(move |_| tell.send(texts(&root)).unwrap())),
        ..Steps::default()
    };
    let done = publish(&blog, steps).await;
    assert!(told.recv().unwrap()["blog/post-5/index.html"].contains("At once"));
    // Nothing is made twice but what changed again.
    assert!(
        done.report.rendered + made < 90,
        "{} and {made}",
        done.report.rendered
    );
    // It gives up by itself when there is still something to wait for.
    assert!(frozen().await.is_ok());
    assert!(!blog.env.check("after all of it").await.changed);
}

/// Each look at the whole site would be for a few pages only.
#[tokio::test]
async fn a_large_change_ends_although_somebody_always_waits() {
    let mut blog = large().await;
    let template = template_of(&blog).await;
    change(&blog, &template).await;
    let (mut left, mut made) = (None, Vec::new());
    loop {
        let steps = Steps {
            trusted: true,
            resume: left.take(),
            newer: Some(Box::new(|| true)),
            ..Steps::default()
        };
        let done = publish(&blog, steps).await;
        made.push(done.report.rendered);
        left = done.left;
        if left.is_none() {
            break;
        }
    }
    assert!(made.len() > 3 && made.len() < 7, "{made:?}");
    assert!(made[2] > made[1], "{made:?}");
    assert!(!blog.env.check("after all of it").await.changed);
}

#[tokio::test]
async fn a_publish_that_is_cut_off_is_finished_by_the_next_one() {
    for cut in 0..4 {
        let mut blog = large().await;
        let template = template_of(&blog).await;
        change(&blog, &template).await;
        let looks = AtomicUsize::new(0);
        let steps = Steps {
            newer: Some(Box::new(move || {
                looks.fetch_add(1, Ordering::Relaxed) == cut
            })),
            ..Steps::default()
        };
        // What it knew is lost, as when the program is killed.
        drop(publish(&blog, steps).await.left.unwrap());
        // One file made it, and its compressed copies did not.
        fs::write(blog.env.live().join("blog/post-1/index.html"), "<p>new</p>").unwrap();
        fs::create_dir(blog.env.live().join("half")).unwrap();
        blog.env.check(&format!("cut off after {cut}")).await;
        assert!(!blog.env.check("again").await.changed);
    }
}

/// A deploy sends the files that differ, so there should be few.
#[cfg(unix)]
#[tokio::test]
async fn only_files_that_differ_are_written() {
    use std::os::unix::fs::MetadataExt;
    let mut blog = large().await;
    let root = blog.env.live();
    let look = || -> BTreeMap<String, (u64, i64)> {
        let files = all_files(&root)
            .into_iter()
            .filter(|rel| !rel.starts_with('.'));
        let about = |rel: &String| {
            let there = fs::metadata(root.join(rel)).unwrap();
            (there.ino(), there.mtime_nsec())
        };
        files.map(|rel| (rel.clone(), about(&rel))).collect()
    };
    let changed = |before: &BTreeMap<String, (u64, i64)>| -> Vec<String> {
        let now = look().into_iter();
        let now = now.filter(|(rel, there)| before.get(rel) != Some(there) && !is_copy(rel));
        now.map(|(rel, _)| rel).collect()
    };
    let before = look();
    let post = blog.post(30).await;
    blog.env.check("a new post").await;
    let new = changed(&before);
    // Itself, the ones it has beside it now, both ends of the list, the pages of
    // its author and tag, and what lists all pages.
    assert!(
        new.contains(&"blog/post-30/index.html".to_owned()),
        "{new:?}"
    );
    assert!(
        new.contains(&"blog/page/11/index.html".to_owned()),
        "{new:?}"
    );
    let posts = new
        .iter()
        .filter(|rel| rel.starts_with("blog/post-"))
        .count();
    assert_eq!(posts, 1, "{new:?}");
    assert!(
        !new.contains(&"blog/page/5/index.html".to_owned()),
        "{new:?}"
    );

    let before = look();
    let title = |item: &mut Item| {
        item.data.insert("title".into(), json!("Better"));
    };
    blog.edit(&post, title, true).await;
    blog.env.check("a correction").await;
    let new = changed(&before);
    let pages = new.iter().filter(|rel| rel.starts_with("blog/p"));
    assert!(pages.eq(["blog/post-30/index.html"]), "{new:?}");
}

/// Nobody waits for it, so it is looked at after an answer.
#[tokio::test]
async fn files_that_somebody_changed_by_hand_are_noticed() {
    let blog = large().await;
    let live = blog.env.live();
    let cache = out_dir::cache_file(&live).unwrap();
    let intact = async || crate::publish::steps::intact(&live, &cache).await.unwrap();
    assert!(intact().await);
    fs::write(live.join("mine.html"), "x").unwrap();
    assert!(!intact().await);
    fs::remove_file(live.join("mine.html")).unwrap();
    assert!(intact().await);
    fs::write(live.join("blog/index.html"), "x").unwrap();
    assert!(!intact().await);
    // A publish that trusts the folder does not look.
    let trusted = Steps {
        trusted: true,
        ..Steps::default()
    };
    assert!(!publish(&blog, trusted).await.report.changed);
    assert!(publish(&blog, Steps::default()).await.report.changed);
    assert!(intact().await);
}
