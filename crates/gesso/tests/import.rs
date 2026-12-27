//! `gesso import` as somebody runs it: the plan, the question, the work.

use gesso_db::imports::State;
use sqlx::SqlitePool;
use std::fs;
use std::path::Path;
use std::process::{Command, Output, Stdio};

const SITE: &str = "01MAFBXSM8Z8RPHQB0YX3WWY50";

/// Two posts and a page of a site that nobody can reach.
const EXPORT: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:content="http://purl.org/rss/1.0/modules/content/" xmlns:wp="http://wordpress.org/export/1.2/">
<channel><title>Old bakery</title><link>http://old.test</link>
<wp:wxr_version>1.2</wp:wxr_version><wp:base_site_url>http://old.test</wp:base_site_url><wp:base_blog_url>http://old.test</wp:base_blog_url>
ITEMS
</channel></rss>"#;

fn item(id: u32, kind: &str, state: &str, title: &str) -> String {
    let slug = title.to_lowercase().replace(' ', "-");
    format!(
        "<item><title>{title}</title><link>http://old.test/{slug}/</link>
        <content:encoded><![CDATA[<p>About {title}.</p>]]></content:encoded>
        <wp:post_id>{id}</wp:post_id><wp:post_date>2024-03-0{id} 10:00:00</wp:post_date>
        <wp:post_date_gmt>2024-03-0{id} 10:00:00</wp:post_date_gmt>
        <wp:post_name>{slug}</wp:post_name><wp:status>{state}</wp:status>
        <wp:post_type>{kind}</wp:post_type></item>"
    )
}

fn export(dir: &Path) -> String {
    let items = item(1, "post", "publish", "Rye bread")
        + &item(2, "post", "draft", "Not yet")
        + &item(3, "page", "publish", "Our oven");
    let file = dir.join("old bakery.xml");
    fs::write(&file, EXPORT.replace("ITEMS", &items)).unwrap();
    file.to_str().unwrap().to_owned()
}

async fn site(data: &Path) -> SqlitePool {
    fs::create_dir_all(data).unwrap();
    let pool = gesso_db::connect(&format!("sqlite://{}/gesso.db", data.display()))
        .await
        .unwrap();
    sqlx::query("INSERT INTO sites (id, name, domain, settings_json, created_at) VALUES (?, 'Shop', 'shop.test', '{}', 0)")
        .bind(SITE)
        .execute(&pool)
        .await
        .unwrap();
    pool
}

async fn person(pool: &SqlitePool, name: &str) {
    sqlx::query("INSERT INTO users (id, name, role, created_at) VALUES (?, ?, 'owner', 0)")
        .bind(name)
        .bind(name)
        .execute(pool)
        .await
        .unwrap();
}

fn import(data: &Path, args: &[&str]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_gesso"));
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("GESSO_") {
            cmd.env_remove(name);
        }
    }
    cmd.args(["import", "--data-dir", data.to_str().unwrap()])
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

fn said(out: &Output) -> (String, String) {
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    (text(&out.stdout), text(&out.stderr))
}

async fn count(pool: &SqlitePool, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(pool).await.unwrap()
}

#[tokio::test]
async fn it_shows_the_plan_and_waits_for_a_yes() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let pool = site(&data).await;
    let file = export(tmp.path());

    let (_, err) = said(&import(&data, &[&file]));
    assert!(err.contains("nobody owns this Gesso yet"), "{err}");
    person(&pool, "Ada").await;

    let out = import(&data, &[&file]);
    let (plan, err) = said(&out);
    assert!(!out.status.success());
    let rows = |text: &str| -> Vec<String> {
        let words = |line: &str| line.split_whitespace().collect::<Vec<_>>().join(" ");
        text.lines().map(words).collect()
    };
    let shown = rows(&plan);
    for row in [
        "What comes in from Old bakery:",
        "Posts 2 1 online",
        "Pages 1 1 online",
        "Online afterwards: 2. Everything else is a draft.",
    ] {
        assert!(shown.iter().any(|line| line == row), "{row} in {plan}");
    }
    assert!(err.contains("Add --yes"), "{err}");
    assert_eq!(count(&pool, "SELECT count(*) FROM import_jobs").await, 0);
    assert_eq!(count(&pool, "SELECT count(*) FROM pages").await, 0);
    let left = fs::read_dir(data.join("imports")).map(Iterator::count);
    assert_eq!(left.unwrap_or(0), 0, "the copy of the file is gone");

    let out = import(&data, &["--yes", &file]);
    let (done, err) = said(&out);
    assert!(out.status.success(), "{done}{err}");
    let state: String = sqlx::query_scalar("SELECT state FROM import_jobs WHERE user_id = 'Ada'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(state, State::Done.as_str());
    let online = "SELECT count(*) FROM pages WHERE slug = 'our-oven' AND published_at IS NOT NULL";
    assert_eq!(count(&pool, online).await, 1, "{done}");
    let by = "SELECT count(*) FROM audit_log WHERE event = 'import.start' AND actor = 'Ada'";
    assert_eq!(count(&pool, by).await, 1);
}

#[tokio::test]
async fn it_brings_drafts_and_asks_who_when_there_are_two() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let pool = site(&data).await;
    person(&pool, "Ada").await;
    person(&pool, "Bob").await;
    let file = export(tmp.path());
    let (_, err) = said(&import(&data, &["--yes", &file]));
    assert!(err.contains("Choose one with --user: Ada, Bob"), "{err}");

    let out = import(&data, &["--yes", "--drafts", "--user", "bob", &file]);
    let (done, err) = said(&out);
    assert!(out.status.success(), "{done}{err}");
    assert!(done.contains("Everything comes in as drafts."), "{done}");
    let online = "SELECT count(*) FROM pages WHERE published_at IS NOT NULL";
    assert_eq!(count(&pool, online).await, 0);
    assert!(count(&pool, "SELECT count(*) FROM pages").await > 0);
}

#[tokio::test]
async fn it_refuses_what_it_cannot_read_and_leaves_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let pool = site(&data).await;
    person(&pool, "Ada").await;
    let folder = tmp.path().to_str().unwrap();
    let (_, err) = said(&import(&data, &[folder]));
    assert!(err.contains("Pack a folder into a zip"), "{err}");

    let file = tmp.path().join("notes.bin");
    fs::write(&file, [0, 159, 146, 150]).unwrap();
    let out = import(&data, &["--yes", file.to_str().unwrap()]);
    assert!(!out.status.success(), "{:?}", said(&out));
    assert_eq!(count(&pool, "SELECT count(*) FROM import_jobs").await, 0);
}
