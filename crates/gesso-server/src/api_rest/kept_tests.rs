//! What is kept is never anything but what would be worked out now.

use super::fixture::{self, SECRET};
use super::kept::{Answer, Kept, Question};
use super::tests::get;
use crate::config::{test_config, Config};
use crate::http::encoding::{self, Coding};
use crate::http::{app_for_test, AppState};
use axum::body::{Body, Bytes};
use axum::http::header::{self, HeaderMap, HeaderValue};
use axum::http::{Method, Request, StatusCode};
use axum::Router;
use gesso_core::content::Target;
use sqlx::{ConnectOptions, SqlitePool};
use std::sync::atomic::{AtomicI64, Ordering::SeqCst};
use std::sync::Arc;
use std::time::Duration;
use tower::ServiceExt;

const LONG: Duration = Duration::from_secs(600);
const POSTS: &str = "/api/v1/collections/posts/items";
const ARTICLES: &str = "/api/v1/collections/articles/items";

struct Site {
    _dir: tempfile::TempDir,
    pool: SqlitePool,
    seed: fixture::Fixture,
}

impl Site {
    /// In a file, with as many connections as a server has.
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let url = format!(
            "sqlite://{}?mode=rwc",
            dir.path().join("gesso.db").display()
        );
        let pool = gesso_db::connect(&url).await.unwrap();
        let seed = fixture::seed(&pool).await;
        fixture::seed_blog(&pool, &seed.site_id).await;
        Self {
            _dir: dir,
            pool,
            seed,
        }
    }

    fn app(&self, change: impl FnOnce(&mut Config)) -> (Router, AppState) {
        let mut config = test_config();
        config.public_api.public_rate_limit_burst = 1_000_000;
        change(&mut config);
        let state = AppState::new(&config, self.pool.clone());
        (app_for_test(state.clone()), state)
    }

    async fn sql(&self, sql: &'static str) {
        sqlx::query(sql).execute(&self.pool).await.unwrap();
    }
}

struct Got {
    status: StatusCode,
    headers: HeaderMap,
    text: Vec<u8>,
}

async fn ask(app: &Router, uri: &str, more: &[(header::HeaderName, &str)]) -> Got {
    let mut req = Request::get(uri).header(header::HOST, "acme.test");
    for (name, value) in more {
        req = req.header(name, *value);
    }
    let res = app.clone().oneshot(req.body(Body::empty()).unwrap()).await;
    let (parts, body) = res.unwrap().into_parts();
    let body = axum::body::to_bytes(body, 1 << 22).await.unwrap();
    let coding = parts.headers.get(header::CONTENT_ENCODING);
    let text = match coding.map(|c| c.to_str().unwrap()) {
        None => body.to_vec(),
        Some(name) => {
            use std::io::Read;
            let mut text = Vec::new();
            match name {
                "br" => brotli::Decompressor::new(&body[..], 4096).read_to_end(&mut text),
                _ => flate2::read::GzDecoder::new(&body[..]).read_to_end(&mut text),
            }
            .unwrap();
            text
        }
    };
    Got {
        status: parts.status,
        headers: parts.headers,
        text,
    }
}

/// Small numbers that look like chance and are the same in every run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, most: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % most
    }
}

/// Two servers over one database: one that keeps answers and one that does not.
/// Whatever is stored, by whomever, they say the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn it_says_what_a_server_says_that_keeps_nothing() {
    let site = Site::new().await;
    let (keeps, _) = site.app(|_| {});
    let (works, _) = site.app(|c| c.public_api.public_cache_mib = 0);
    let questions = [
        format!("{POSTS}?sort=-title&limit=2"),
        format!("{POSTS}?sort=-publishedAt"),
        format!("{POSTS}?filter[title][contains]=a"),
        format!("{POSTS}/beta"),
        format!("{POSTS}/alpha-2"),
        format!("{ARTICLES}?expand=author.photo,tags,cover"),
        format!("{ARTICLES}/bread?expand=author"),
        "/api/v1/collections".into(),
        "/api/v1/collections/staff/items".into(),
        "/api/v1/pages".into(),
        "/api/v1/pages/index".into(),
        "/api/v1/pages/about".into(),
        "/api/v1/pages/team".into(),
        "/graphql?query=%7Bposts(sort:PUBLISHED_DESC)%7BtotalCount%20items%7Bslug%20data%7Btitle%20body%7D%7D%7D%7D".into(),
    ];
    let ids: Vec<(String, String)> = sqlx::query_as(
        "SELECT i.id, i.slug FROM items i JOIN collections c ON c.id = i.collection_id
         WHERE c.slug = 'posts' AND i.slug <> 'zz-draft'",
    )
    .fetch_all(&site.pool)
    .await
    .unwrap();
    // As from another program.
    let mut other = site.pool.connect_options().connect().await.unwrap();
    let mut dice = Dice(7);
    let mut tags: Vec<Option<String>> = vec![None; questions.len()];
    let (mut changed, mut stayed) = (0, 0);
    for step in 0..120 {
        let (id, slug) = &ids[dice.roll(ids.len() as u64) as usize];
        let item = Target::item(id);
        let mut conn = site.pool.acquire().await.unwrap();
        match dice.roll(12) {
            0..=2 => {
                let text = format!("Title {step} {}", "word ".repeat(300));
                sqlx::query("UPDATE items SET data_json = json_set(data_json, '$.title', ?, '$.body', ?), updated_at = ? WHERE id = ?")
                    .bind(format!("a{step}"))
                    .bind(format!("<p>{text}</p>"))
                    .bind(step)
                    .bind(id)
                    .execute(&mut *conn)
                    .await
                    .unwrap();
                drop(conn);
                gesso_db::published::publish_item(&site.pool, id)
                    .await
                    .unwrap();
            }
            3 => {
                drop(conn);
                let mut tx = gesso_db::begin_immediate(&site.pool).await.unwrap();
                gesso_db::published::unpublish_in(&mut tx, &item)
                    .await
                    .unwrap();
                tx.commit().await.unwrap();
            }
            4 => {
                sqlx::query("UPDATE items SET slug = ? WHERE id = ?")
                    .bind(format!("{}-2", slug.trim_end_matches("-2")))
                    .bind(id)
                    .execute(&mut *conn)
                    .await
                    .unwrap();
            }
            5 => {
                sqlx::query("UPDATE items SET published_data_json = json_set(published_data_json, '$.title', ?) WHERE id = ? AND published_at IS NOT NULL")
                    .bind(format!("other {step}"))
                    .bind(id)
                    .execute(&mut other)
                    .await
                    .unwrap();
            }
            6 => {
                site.sql("UPDATE collections SET settings_json = json_set(settings_json, '$.public_api', json(iif(settings_json ->> '$.public_api' = 0, 'true', 'false'))) WHERE slug = 'people'").await;
            }
            7 => {
                sqlx::query("UPDATE media SET alt = ?")
                    .bind(format!("Loaf {step}"))
                    .execute(&mut *conn)
                    .await
                    .unwrap();
            }
            8 => {
                site.sql("UPDATE fields SET name = name || '.' WHERE key = 'rank'")
                    .await
            }
            9 => {
                site.sql("UPDATE pages SET slug = iif(slug = 'about', 'team', 'about') WHERE slug IN ('about', 'team')").await;
                drop(conn);
                gesso_db::published::publish_page(&site.pool, &site.seed.about_id)
                    .await
                    .unwrap();
            }
            10 => site.sql("UPDATE sites SET name = name || '!'").await,
            // Nothing that anybody reads here.
            _ => {
                sqlx::query(
                    "INSERT INTO sites (id, name, domain, created_at) VALUES (?, 'x', ?, 9)",
                )
                .bind(format!("s{step}"))
                .bind(format!("s{step}.test"))
                .execute(&mut other)
                .await
                .unwrap();
            }
        }
        for (n, uri) in questions.iter().enumerate() {
            for coding in ["identity", "gzip", "br"] {
                let accept = (header::ACCEPT_ENCODING, coding);
                let right = ask(&works, uri, std::slice::from_ref(&accept)).await;
                for _ in 0..2 {
                    let kept = ask(&keeps, uri, std::slice::from_ref(&accept)).await;
                    assert_eq!(kept.status, right.status, "{step} {uri}");
                    assert_eq!(kept.headers, right.headers, "{step} {uri}");
                    assert!(kept.text == right.text, "{step} {uri}");
                }
                assert!(
                    !String::from_utf8_lossy(&right.text).contains(SECRET) || uri.contains("pages")
                );
                if coding == "br" {
                    continue;
                }
                // A client with the answer from before.
                let tag = right.headers.get(header::ETAG);
                let tag = tag.map(|t| t.to_str().unwrap().trim_start_matches("W/").to_owned());
                if let Some(before) = &tags[n] {
                    let again = ask(&keeps, uri, &[accept, (header::IF_NONE_MATCH, before)]).await;
                    let same = tag.as_ref() == Some(before);
                    assert_eq!(
                        again.status == StatusCode::NOT_MODIFIED,
                        same,
                        "{step} {uri}"
                    );
                    *(if same { &mut stayed } else { &mut changed }) += 1;
                }
                if coding == "gzip" {
                    tags[n] = tag;
                }
            }
        }
    }
    assert!(changed > 50 && stayed > 50, "{changed} {stayed}");
}

/// The same question while others keep changing the answer: nobody gets one that
/// was wrong already when they asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nobody_gets_an_answer_from_before_they_asked() {
    let site = Site::new().await;
    let (app, _) = site.app(|_| {});
    let stored = Arc::new(AtomicI64::new(0));
    let uri = format!("{POSTS}/beta");
    let (writes, pool) = (stored.clone(), site.pool.clone());
    let writer = tokio::spawn(async move {
        for n in 1000..1300 {
            sqlx::query("UPDATE items SET published_data_json = json_set(published_data_json, '$.rank', ?) WHERE slug = 'beta'")
                .bind(n)
                .execute(&pool)
                .await
                .unwrap();
            writes.store(n, SeqCst);
        }
    });
    let readers = (0..6).map(|_| {
        let (app, stored, uri) = (app.clone(), stored.clone(), uri.clone());
        tokio::spawn(async move {
            let mut last = 0;
            while last < 1299 {
                let least = stored.load(SeqCst).max(last);
                let got = get(&app, &uri).await;
                if got.status == StatusCode::OK {
                    last = got.body["data"]["data"]["rank"].as_i64().unwrap();
                    assert!(last >= least, "{last} after {least}");
                }
            }
        })
    });
    let readers: Vec<_> = readers.collect();
    writer.await.unwrap();
    for reader in readers {
        reader.await.unwrap();
    }
}

#[tokio::test]
async fn an_answer_that_is_still_right_needs_no_place() {
    let site = Site::new().await;
    let (app, mut state) = site.app(|c| c.public_api.public_concurrency = Some(1));
    let list = format!("{POSTS}?sort=-title");
    let first = get(&app, &list).await;
    assert_eq!(first.status, StatusCode::OK);
    let nobody = std::net::Ipv4Addr::new(203, 0, 113, 9).into();
    let held = state.public.places.turn(nobody, Duration::ZERO).await;
    let again = get(&app, &list).await;
    assert_eq!((again.status, &again.text), (StatusCode::OK, &first.text));
    // Once something changed there is work to do, and that has to wait.
    site.sql("UPDATE sites SET name = 'Other'").await;
    state.public.place_wait = Duration::from_millis(20);
    let app = app_for_test(state);
    let busy = get(&app, &list).await;
    assert_eq!(busy.status, StatusCode::SERVICE_UNAVAILABLE);
    drop(held);
    assert_eq!(get(&app, &list).await.text, first.text);
}

#[tokio::test]
async fn head_and_conditional_questions_have_the_headers_of_the_answer() {
    let site = Site::new().await;
    let (app, _) = site.app(|_| {});
    let long = "word ".repeat(400);
    sqlx::query(
        "UPDATE items SET published_data_json = json_set(published_data_json, '$.body', ?)",
    )
    .bind(format!("<p>{long}</p>"))
    .execute(&site.pool)
    .await
    .unwrap();
    let uri = format!("{POSTS}/alpha");
    for coding in ["identity", "gzip"] {
        let accept = (header::ACCEPT_ENCODING, coding);
        for _ in 0..2 {
            let got = ask(&app, &uri, std::slice::from_ref(&accept)).await;
            let head = Request::head(&uri).header(header::ACCEPT_ENCODING, coding);
            let head = app.clone().oneshot(head.body(Body::empty()).unwrap());
            let head = head.await.unwrap();
            assert_eq!(head.status(), StatusCode::OK);
            assert_eq!(head.headers(), &got.headers);
            assert_eq!(got.headers[header::VARY], "Accept-Encoding");
            let body = axum::body::to_bytes(head.into_body(), 9).await.unwrap();
            assert!(body.is_empty());
            let tag = got.headers[header::ETAG].to_str().unwrap();
            assert_eq!(tag.starts_with("W/"), coding == "gzip");
            let same = ask(&app, &uri, &[accept.clone(), (header::IF_NONE_MATCH, tag)]).await;
            assert_eq!(same.status, StatusCode::NOT_MODIFIED);
            assert_eq!(same.headers[header::ETAG], got.headers[header::ETAG]);
            assert_eq!(same.headers[header::VARY], "Accept-Encoding");
        }
    }
}

fn answer(tag: &'static str, bytes: usize) -> Answer {
    Answer {
        tag: HeaderValue::from_static(tag),
        coding: None,
        body: Bytes::from(vec![b'x'; bytes]),
    }
}

#[tokio::test]
async fn there_is_a_limit_and_what_is_asked_for_stays() {
    let site = Site::new().await;
    let most = 100_000;
    let kept = Kept::new(most, LONG);
    let now = kept.now(&site.pool).await.unwrap();
    let ask = |n: usize| Question::new("a", &format!("/{n}"), Some(Coding::Br));
    for n in 0..1000 {
        kept.keep(ask(n), now, answer("\"a\"", 900));
        // Again under the same name, and one that is asked for all the time.
        kept.keep(ask(n), now, answer("\"b\"", 1000));
        assert!(kept.fresh(&ask(0), now).is_some(), "{n}");
        assert!(kept.bytes() <= most, "{}", kept.bytes());
    }
    assert!(kept.fresh(&ask(999), now).is_some());
    assert!(kept.fresh(&ask(500), now).is_none());
    kept.keep(ask(2000), now, answer("\"a\"", most / 4));
    assert!(kept.fresh(&ask(2000), now).is_none(), "too large");
    assert!(kept.fresh(&ask(999), now).is_some());
}

/// The limit is for memory. A text that grew while it was written has up to as
/// much room again, and that must not be kept with it.
#[tokio::test]
async fn an_answer_takes_no_more_memory_than_is_counted() {
    let site = Site::new().await;
    // Long enough to be compressed.
    site.sql("UPDATE items SET published_data_json = json_set(published_data_json, '$.title', hex(randomblob(900)))")
        .await;
    let (app, state) = site.app(|_| {});
    let graphql = "/graphql?query=%7Bposts%7Bitems%7Bslug%20data%7Btitle%20rank%7D%7D%7D%7D";
    let mut kept = Vec::new();
    for uri in [POSTS, ARTICLES, "/api/v1/pages", graphql] {
        for coding in [None, Some(Coding::Br), Some(Coding::Gzip)] {
            let accept = coding.map_or("identity", Coding::token);
            let got = ask(&app, uri, &[(header::ACCEPT_ENCODING, accept)]).await;
            assert_eq!(got.status, StatusCode::OK, "{uri}");
            let now = state.public.kept.now(&site.pool).await.unwrap();
            let host = "acme.test";
            let answer = state
                .public
                .kept
                .fresh(&Question::new(host, uri, coding), now);
            kept.push((uri, accept, answer.unwrap()));
        }
    }
    let packed = kept.iter().filter(|(_, _, answer)| answer.coding.is_some());
    assert!(packed.count() > 3);
    // What the system gives out for a list of 10 long posts.
    let kept_one = Kept::new(1 << 20, LONG);
    let now = kept_one.now(&site.pool).await.unwrap();
    kept_one.keep(Question::new("", "/", None), now, answer("\"a\"", 35_161));
    let counted = kept_one.bytes();
    assert!((49_152..50_000).contains(&counted), "{counted}");
    // Whoever has the only copy sees all of it.
    drop((app, state));
    for (uri, accept, answer) in kept {
        let counted = answer.body.len();
        let all = answer.body.try_into_mut().unwrap();
        assert_eq!(all.capacity(), counted, "{uri} as {accept}");
    }
}

#[tokio::test]
async fn everything_goes_when_nobody_asks_any_more() {
    let site = Site::new().await;
    let rest = Duration::from_millis(300);
    let kept = Kept::new(100_000, rest);
    let first = kept.now(&site.pool).await.unwrap();
    let ask = Question::new("a", "/", None);
    kept.keep(ask.clone(), first, answer("\"a\"", 10));
    // Longer than that, but never without a question for so long.
    for _ in 0..8 {
        tokio::time::sleep(rest / 6).await;
        assert_eq!(kept.now(&site.pool).await, Some(first));
        assert!(kept.fresh(&ask, first).is_some());
    }
    while kept.bytes() > 0 {
        tokio::time::sleep(rest / 10).await;
    }
    // Nobody listened meanwhile, so nothing from before counts.
    let mut now = first;
    while now == first {
        now = kept.now(&site.pool).await.unwrap();
        tokio::time::sleep(rest / 100).await;
    }
    assert!(kept.fresh(&ask, now).is_none());
}

#[test]
fn what_is_too_small_or_too_large_is_not_compressed() {
    assert!(!encoding::worth_it(1000) && !encoding::worth_it(5 << 20));
    assert!(encoding::worth_it(2000));
    let no_body = answer("\"a\"", 5).reply(&Method::HEAD, &HeaderMap::new());
    assert_eq!(no_body.headers()[header::CONTENT_LENGTH], "5");
}

/// Many ask the same long question at once: it is worked out once, also for
/// those who were in line for a place already.
#[tokio::test]
async fn those_in_line_for_a_long_question_get_the_answer_of_the_first() {
    let site = Site::new().await;
    let (app, state) = site.app(|_| {});
    let nobody = std::net::Ipv4Addr::new(203, 0, 113, 9).into();
    let held = state.public.places.turn(nobody, Duration::ZERO).await;
    let held = held.unwrap();
    held.long().await.unwrap();
    let uri = format!("{POSTS}?sort=-title");
    let mut waiting: Vec<_> = (0..6).map(|_| Box::pin(get(&app, &uri))).collect();
    for one in &mut waiting {
        let soon = tokio::time::timeout(Duration::from_millis(20), one);
        assert!(soon.await.is_err(), "there is no place for it");
    }
    // Only what is kept can say this.
    let now = state.public.kept.now(&site.pool).await.unwrap();
    state
        .public
        .kept
        .keep(Question::new("", &uri, None), now, answer("\"first\"", 3));
    drop(held);
    for one in waiting {
        let got = one.await;
        assert_eq!((got.status, got.text.as_str()), (StatusCode::OK, "xxx"));
    }
}

/// Somebody who waits for a place is answered by what is right when they get
/// it: by then a collection may not be public any more.
#[tokio::test]
async fn what_changed_while_somebody_waited_counts() {
    let site = Site::new().await;
    let (app, state) = site.app(|c| c.public_api.public_concurrency = Some(1));
    // The collections are remembered as they are now.
    assert_eq!(get(&app, POSTS).await.status, StatusCode::OK);
    let nobody = std::net::Ipv4Addr::new(203, 0, 113, 9).into();
    let held = state.public.places.turn(nobody, Duration::ZERO).await;
    let uri = format!("{POSTS}/alpha");
    let mut waits = Box::pin(get(&app, &uri));
    let soon = tokio::time::timeout(Duration::from_millis(20), &mut waits);
    assert!(soon.await.is_err(), "there is no place for it");
    site.sql("UPDATE collections SET settings_json = json_set(settings_json, '$.public_api', json('false'))")
        .await;
    drop(held);
    assert_eq!(waits.await.status, StatusCode::NOT_FOUND);
}

/// Something is stored while many are in line with the same long question. The
/// first of them works it out as it is then, and the others get that.
#[tokio::test]
async fn a_change_does_not_make_everybody_in_line_work() {
    let site = Site::new().await;
    let (app, state) = site.app(|_| {});
    let nobody = std::net::Ipv4Addr::new(203, 0, 113, 9).into();
    let graphql = "/graphql?query=%7Bposts(orderBy:title_DESC)%7BtotalCount%20items%7Bslug%20data%7Btitle%7D%7D%7D%7D";
    for (n, uri) in [format!("{POSTS}?sort=-title"), graphql.into()]
        .iter()
        .enumerate()
    {
        let held = state.public.places.turn(nobody, Duration::ZERO).await;
        let held = held.unwrap();
        held.long().await.unwrap();
        let mut waiting: Vec<_> = (0..4).map(|_| Box::pin(get(&app, uri))).collect();
        for one in &mut waiting {
            let soon = tokio::time::timeout(Duration::from_millis(20), one);
            assert!(soon.await.is_err(), "there is no place for it");
        }
        let title = format!("New title {n}");
        sqlx::query("UPDATE items SET published_data_json = json_set(published_data_json, '$.title', ?) WHERE slug = 'beta'")
            .bind(&title)
            .execute(&site.pool)
            .await
            .unwrap();
        drop(held);
        let first = waiting.remove(0).await;
        assert_eq!(first.status, StatusCode::OK, "{}", first.text);
        assert!(first.text.contains(&title), "{}", first.text);
        // It is there for the others, and right.
        let now = state.public.kept.now(&site.pool).await.unwrap();
        let kept = state.public.kept.fresh(&Question::new("", uri, None), now);
        assert_eq!(kept.unwrap().body, first.text.as_bytes());
        for one in waiting {
            assert_eq!(one.await.text, first.text);
        }
    }
}
