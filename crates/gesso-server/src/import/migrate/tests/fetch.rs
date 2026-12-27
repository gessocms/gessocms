use super::super::fetch::fetch_with;
use super::*;
use crate::ai::egress::{BusyFirst, MapResolver};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// What the old site does with a request: bytes to send, and whether it then
/// keeps the connection open without another word.
struct Reply {
    bytes: Vec<u8>,
    hang: bool,
}

fn reply(status: &str, headers: &str, body: &[u8]) -> Reply {
    let mut bytes = format!(
        "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\n\r\n",
        body.len()
    )
    .into_bytes();
    bytes.extend_from_slice(body);
    Reply { bytes, hang: false }
}

/// A picture as far as its first bytes tell.
fn png(size: usize) -> Vec<u8> {
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    out.extend((out.len()..size).map(|i| (i % 251) as u8));
    out
}

type Script = dyn Fn(&str, usize) -> Reply + Send + Sync;

/// An old site on a loopback port.
struct Old {
    port: u16,
    /// Every request, as sent.
    requests: Arc<Mutex<Vec<String>>>,
    connections: Arc<Mutex<usize>>,
}

impl Old {
    /// `script` gets the whole request and how often its path was asked for.
    async fn start(script: impl Fn(&str, usize) -> Reply + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let old = Self {
            port,
            requests: Arc::default(),
            connections: Arc::default(),
        };
        let script: Arc<Script> = Arc::new(script);
        let (requests, connections) = (Arc::clone(&old.requests), Arc::clone(&old.connections));
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                *connections.lock().unwrap() += 1;
                let (script, requests) = (Arc::clone(&script), Arc::clone(&requests));
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    loop {
                        let mut chunk = [0; 4096];
                        let Ok(n) = stream.read(&mut chunk).await else {
                            return;
                        };
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                        if !buf.ends_with(b"\r\n\r\n") {
                            continue;
                        }
                        let request = String::from_utf8(std::mem::take(&mut buf)).unwrap();
                        let line = request.lines().next().unwrap().to_owned();
                        let count = {
                            let mut all = requests.lock().unwrap();
                            let count = all.iter().filter(|r| r.starts_with(&line)).count();
                            all.push(request.clone());
                            count
                        };
                        let reply = script(&request, count);
                        let _ = stream.write_all(&reply.bytes).await;
                        if reply.hang {
                            std::future::pending::<()>().await;
                        }
                        // A cut answer ends with its connection.
                        let text = String::from_utf8_lossy(&reply.bytes);
                        let head = text.split("\r\n\r\n").next().unwrap().len() + 4;
                        let length = text
                            .lines()
                            .find_map(|l| l.strip_prefix("Content-Length: "))
                            .and_then(|l| l.parse::<usize>().ok());
                        let sent = reply
                            .bytes
                            .len()
                            .saturating_sub(head.min(reply.bytes.len()));
                        if length.is_some_and(|l| l > sent) {
                            return;
                        }
                    }
                });
            }
        });
        old
    }

    fn url(&self, host: &str, path: &str) -> String {
        format!("http://{host}:{}{path}", self.port)
    }

    fn count(&self) -> usize {
        self.requests.lock().unwrap().len()
    }
}

fn options() -> FetchOptions {
    FetchOptions {
        hosts: ["old.example", "cdn.example", "inside.example"]
            .map(str::to_owned)
            .into(),
        allow_loopback: true,
        backoff: Duration::from_millis(5),
        idle: Duration::from_millis(400),
        ..FetchOptions::default()
    }
}

fn at_most(max: u64) -> MaxFile {
    MaxFile {
        image: max,
        document: max,
        av: max,
    }
}

fn resolver() -> MapResolver {
    let ip = |s: &str| vec![s.parse().unwrap()];
    MapResolver {
        map: [
            ("old.example".to_owned(), ip("127.0.0.1")),
            ("cdn.example".to_owned(), ip("127.0.0.1")),
            ("other.example".to_owned(), ip("127.0.0.1")),
            ("inside.example".to_owned(), ip("10.0.0.7")),
        ]
        .into(),
    }
}

async fn run(
    urls: &[String],
    dir: &std::path::Path,
    options: FetchOptions,
) -> Vec<Result<Stored, FetchError>> {
    let files = urls
        .iter()
        .map(|u| Download {
            key: u.clone(),
            url: u.clone(),
        })
        .collect();
    let results = fetch_with(files, dir, options, Arc::new(|_| {}), resolver())
        .await
        .unwrap();
    let keys: Vec<&str> = results.iter().map(|r| r.key.as_str()).collect();
    assert_eq!(keys, urls, "in the order asked for");
    results.into_iter().map(|r| r.result).collect()
}

#[tokio::test]
async fn files_arrive_once_and_over_few_connections() {
    let old = Old::start(|_, _| reply("200 OK", "", &png(3000))).await;
    let dir = tempfile::tempdir().unwrap();
    let urls: Vec<String> = (0..40)
        .map(|i| old.url("old.example", &format!("/{i}.png?v=1")))
        .collect();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let files = urls
        .iter()
        .map(|u| Download {
            key: format!("key of {u}"),
            url: u.clone(),
        })
        .collect();
    let log = Arc::clone(&seen);
    let on_progress = Arc::new(move |p: Progress| log.lock().unwrap().push(p.done));
    let results = fetch_with(files, dir.path(), options(), on_progress, resolver())
        .await
        .unwrap();
    for result in &results {
        let stored = result.result.as_ref().unwrap();
        assert_eq!((stored.size, stored.group.as_str()), (3000, "image"));
        assert_eq!(std::fs::read(&stored.path).unwrap(), png(3000));
    }
    let mut seen = seen.lock().unwrap().clone();
    seen.sort_unstable();
    assert_eq!(seen, (1..=40).collect::<Vec<_>>());
    assert_eq!(old.count(), 40);
    assert!(*old.connections.lock().unwrap() <= 4);
    let first = old.requests.lock().unwrap()[0].to_lowercase();
    assert!(first.contains(&format!("host: old.example:{}\r\n", old.port)));

    // Again: everything is there.
    assert!(run(&urls, dir.path(), options())
        .await
        .iter()
        .all(Result::is_ok));
    assert_eq!(old.count(), 40);
}

#[tokio::test]
async fn redirects_stay_on_approved_public_hosts() {
    let old = Old::start(|request, _| {
        let path = request.split(' ').nth(1).unwrap();
        let port = request
            .lines()
            .find_map(|l| l.to_lowercase().strip_prefix("host: ").map(str::to_owned))
            .and_then(|h| h.rsplit(':').next().map(str::to_owned))
            .unwrap();
        let to =
            |location: String| reply("302 Found", &format!("Location: {location}\r\n"), b"moved");
        match path {
            "/ok" => to("/a/b/../c.png".into()),
            "/a/c.png" => reply("200 OK", "", &png(600)),
            "/cdn" => to(format!("http://cdn.example:{port}/a/c.png")),
            "/other" => to(format!("http://other.example:{port}/a/c.png")),
            "/inside" => to("http://inside.example/a.png".into()),
            "/literal" => to("http://169.254.169.254/latest/".into()),
            "/file" => to("file:///etc/hosts".into()),
            "/loop" => to("/loop".into()),
            _ => reply("404 Not Found", "", b""),
        }
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let at = |path: &str| old.url("old.example", path);
    for (url, want) in [
        (at("/ok"), None),
        (at("/cdn"), None),
        (at("/other"), Some(FetchError::Host("other.example".into()))),
        (at("/inside"), Some(FetchError::Private)),
        (
            at("/literal"),
            Some(FetchError::Host("169.254.169.254".into())),
        ),
        (at("/file"), Some(FetchError::Redirect)),
        (at("/loop"), Some(FetchError::Redirect)),
        (at("/gone"), Some(FetchError::Status(404))),
        (
            "http://inside.example/x.png".into(),
            Some(FetchError::Private),
        ),
        (
            old.url("other.example", "/x"),
            Some(FetchError::Host("other.example".into())),
        ),
        (
            "http://user:pw@old.example/x".into(),
            Some(FetchError::Address),
        ),
        ("nonsense".into(), Some(FetchError::Address)),
    ] {
        let result = run(std::slice::from_ref(&url), dir.path(), options()).await;
        assert_eq!(result[0].as_ref().err(), want.as_ref(), "{url}");
    }
}

#[tokio::test]
async fn private_addresses_are_refused_even_when_approved() {
    let old = Old::start(|_, _| reply("200 OK", "", &png(600))).await;
    let dir = tempfile::tempdir().unwrap();
    let hosts = ["127.0.0.1", "localhost", "[::1]", "10.0.0.1", "0x7f.1"];
    let options = FetchOptions {
        hosts: hosts.map(str::to_owned).into(),
        allow_loopback: false,
        ..options()
    };
    let files = hosts
        .iter()
        .map(|h| Download {
            key: (*h).to_owned(),
            url: old.url(h, "/x.png"),
        })
        .collect();
    // The function the application uses, with the real resolver.
    let results = fetch(files, dir.path(), options, Arc::new(|_| {}))
        .await
        .unwrap();
    for r in results {
        assert_eq!(r.result, Err(FetchError::Private), "{}", r.key);
    }
    assert_eq!(old.count(), 0, "nothing was sent");
}

#[tokio::test]
async fn half_a_file_is_continued() {
    let whole = png(200_000);
    let body = whole.clone();
    let old = Old::start(move |request, count| {
        let range = request
            .lines()
            .find_map(|l| {
                l.to_lowercase()
                    .strip_prefix("range: bytes=")
                    .map(str::to_owned)
            })
            .and_then(|r| r.trim_end_matches('-').parse::<usize>().ok());
        let head = |status: &str, more: String, len: usize| {
            format!("HTTP/1.1 {status}\r\nETag: \"v1\"\r\n{more}Content-Length: {len}\r\n\r\n")
                .into_bytes()
        };
        let mut bytes;
        match range {
            Some(from) => {
                assert!(request.to_lowercase().contains("if-range: \"v1\""));
                let end = body.len() - 1;
                let more = format!("Content-Range: bytes {from}-{end}/{}\r\n", body.len());
                bytes = head("206 Partial Content", more, body.len() - from);
                bytes.extend_from_slice(&body[from..]);
            }
            None => {
                assert_eq!(count, 0);
                bytes = head("200 OK", String::new(), body.len());
                bytes.extend_from_slice(&body[..90_000]);
            }
        }
        Reply { bytes, hang: false }
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let url = [old.url("old.example", "/big.png")];
    // The first run breaks off and may not try again.
    let once = FetchOptions {
        retries: 0,
        ..options()
    };
    let first = run(&url, dir.path(), once).await;
    assert_eq!(first[0], Err(FetchError::Connection));
    let second = run(&url, dir.path(), options()).await;
    let stored = second[0].as_ref().unwrap();
    assert_eq!(std::fs::read(&stored.path).unwrap(), whole);
    assert_eq!(old.count(), 2);
    let names: Vec<_> = std::fs::read_dir(dir.path()).unwrap().collect();
    assert_eq!(names.len(), 2, "the file and its note, nothing half");
}

#[tokio::test]
async fn a_changed_file_starts_over() {
    let whole = png(50_000);
    let body = whole.clone();
    let old = Old::start(move |_, count| {
        let tag = format!("ETag: \"v{count}\"\r\n");
        let mut r = reply("200 OK", &tag, &body);
        if count == 0 {
            r.bytes.truncate(20_000);
        }
        r
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let result = run(&[old.url("old.example", "/x.png")], dir.path(), options()).await;
    let stored = result[0].as_ref().unwrap();
    assert_eq!(std::fs::read(&stored.path).unwrap(), whole);
}

#[tokio::test]
async fn only_failures_that_may_pass_are_tried_again() {
    let old = Old::start(|request, count| {
        let path = request.split(' ').nth(1).unwrap();
        match (path, count) {
            ("/busy.png", 0) => reply("503 Service Unavailable", "Retry-After: 0\r\n", b""),
            ("/busy.png", 1) => reply("429 Too Many Requests", "", b""),
            ("/busy.png", _) => reply("200 OK", "", &png(700)),
            ("/slow.png", _) => Reply {
                bytes: Vec::new(),
                hang: true,
            },
            ("/broken.png", _) => reply("500 Oops", "", b""),
            _ => reply("403 Forbidden", "", b""),
        }
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let options = FetchOptions {
        retries: 2,
        idle: Duration::from_millis(60),
        ..options()
    };
    let urls =
        ["/busy.png", "/slow.png", "/broken.png", "/no.png"].map(|p| old.url("old.example", p));
    let results = run(&urls, dir.path(), options).await;
    assert!(results[0].is_ok());
    assert_eq!(results[1], Err(FetchError::Timeout));
    assert_eq!(results[2], Err(FetchError::Status(500)));
    assert_eq!(results[3], Err(FetchError::Status(403)));
    let asked = |path: &str| {
        let line = format!("GET {path} ");
        old.requests
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.starts_with(&line))
            .count()
    };
    assert_eq!(
        (asked("/busy.png"), asked("/slow.png"), asked("/broken.png")),
        (3, 3, 3)
    );
    assert_eq!(asked("/no.png"), 1);
}

#[tokio::test]
async fn waiting_for_a_lookup_is_not_an_attempt() {
    let old = Old::start(|_, _| reply("200 OK", "", &png(700))).await;
    let dir = tempfile::tempdir().unwrap();
    let file = Download {
        key: "a".into(),
        url: old.url("old.example", "/a.png"),
    };
    let once = FetchOptions {
        retries: 0,
        ..options()
    };
    let names = BusyFirst(5.into(), resolver());
    let fetched = fetch_with(vec![file], dir.path(), once, Arc::new(|_| {}), names);
    assert!(fetched.await.unwrap()[0].result.is_ok());
}

/// A host that is down costs the wait of one file, and not of each.
#[tokio::test]
async fn a_host_that_never_answers_is_given_up() {
    let old = Old::start(|request, _| match request.contains("cdn.example") {
        true => reply("200 OK", "", &png(700)),
        false => Reply {
            bytes: Vec::new(),
            hang: true,
        },
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let options = FetchOptions {
        retries: 2,
        concurrency: 1,
        idle: Duration::from_millis(40),
        ..options()
    };
    let mut urls: Vec<String> = (0..6)
        .map(|i| old.url("old.example", &format!("/{i}.png")))
        .collect();
    urls.push(old.url("cdn.example", "/a.png"));
    let results = run(&urls, dir.path(), options).await;
    assert!(results[..6].iter().all(|r| *r == Err(FetchError::Timeout)));
    assert!(results[6].is_ok());
    // Three for the first, and one for each after it.
    assert_eq!(old.count(), 3 + 5 + 1);
}

#[tokio::test]
async fn size_and_type_are_checked_while_it_streams() {
    let old = Old::start(|request, _| {
        let path = request.split(' ').nth(1).unwrap();
        let chunked = |body: &[u8]| {
            let mut bytes = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
            for part in body.chunks(1000) {
                bytes.extend(format!("{:x}\r\n", part.len()).bytes());
                bytes.extend_from_slice(part);
                bytes.extend(b"\r\n");
            }
            bytes.extend(b"0\r\n\r\n");
            Reply { bytes, hang: false }
        };
        match path {
            // Announces its size, or keeps it to itself.
            "/large.png" => reply("200 OK", "", &png(20_000)),
            "/sneaky.png" => chunked(&png(20_000)),
            "/fits.png" => chunked(&png(9_000)),
            "/page.png" => reply(
                "200 OK",
                "Content-Type: image/png\r\n",
                &b"<html>".repeat(200),
            ),
            "/tiny.png" => reply("200 OK", "", b"<p>no</p>"),
            "/empty.png" => reply("200 OK", "", b""),
            _ => reply("200 OK", "Content-Encoding: gzip\r\n", &png(600)),
        }
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let options = FetchOptions {
        max_file: at_most(10_000),
        ..options()
    };
    for (path, want) in [
        ("/large.png", Some(FetchError::TooLarge)),
        ("/sneaky.png", Some(FetchError::TooLarge)),
        ("/fits.png", None),
        ("/page.png", Some(FetchError::Type)),
        ("/tiny.png", Some(FetchError::Type)),
        ("/empty.png", Some(FetchError::Type)),
        ("/gzip.svg", Some(FetchError::Type)),
    ] {
        let result = run(&[old.url("old.example", path)], dir.path(), options.clone()).await;
        assert_eq!(result[0].as_ref().err(), want.as_ref(), "{path}");
    }
    let left = std::fs::read_dir(dir.path()).unwrap().count();
    assert_eq!(left, 2, "refused files leave nothing behind");
}

/// The library takes more than pictures. What a file is decides how large it
/// may be, and an answer in plain words is not a file.
#[tokio::test]
async fn documents_and_recordings_come_too() {
    let old = Old::start(|request, _| {
        let path = request.split(' ').nth(1).unwrap();
        match path {
            "/menu.pdf" => reply("200 OK", "", &[&b"%PDF-1.7\n"[..], &[0; 3000]].concat()),
            "/talk.mp3" => reply("200 OK", "", &[&b"ID3\x04"[..], &[0; 9000]].concat()),
            "/prices.csv?v=2" => reply("200 OK", "", b"Tea,4\n"),
            "/photo.png" => reply("200 OK", "", &png(3000)),
            _ => reply("200 OK", "", b"Sorry, this file is gone."),
        }
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let options = FetchOptions {
        max_file: MaxFile {
            image: 2000,
            document: 4000,
            av: 10_000,
        },
        ..options()
    };
    let paths = [
        "/menu.pdf",
        "/talk.mp3",
        "/prices.csv?v=2",
        "/photo.png",
        "/gone.pdf",
    ];
    let urls = paths.map(|p| old.url("old.example", p));
    let got = run(&urls, dir.path(), options).await;
    let groups: Vec<_> = got.iter().map(|r| r.as_ref().map(|s| &*s.group)).collect();
    assert_eq!(
        groups,
        [
            Ok("document"),
            Ok("audio"),
            Ok("document"),
            Err(&FetchError::TooLarge),
            Err(&FetchError::Type),
        ]
    );
}

/// A feed is fetched from where it is now, also when that is another host,
/// but never from inside the network of the server.
#[tokio::test]
async fn a_document_is_followed_but_not_inside() {
    let old = Old::start(|request, _| match request.split(' ').nth(1).unwrap() {
        "/feed" => reply("301 Moved", "Location: /feed/\r\n", b""),
        "/away" => reply("302 Found", "Location: http://10.0.0.7/feed\r\n", b""),
        "/feed/" => reply("200 OK", "", b"<rss><channel></channel></rss>"),
        _ => reply("200 OK", "", &[b' '; 5000]),
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let get = |path: &str, loopback| {
        let url = old.url("127.0.0.1", path);
        let dir = dir.path().to_owned();
        async move { fetch_document(&url, &dir, 4000, loopback).await }
    };
    let path = get("/feed", true).await.unwrap();
    assert!(std::fs::read(path).unwrap().starts_with(b"<rss>"));
    assert_eq!(get("/feed/", false).await, Err(FetchError::Private));
    assert_eq!(get("/away", true).await, Err(FetchError::Private));
    assert_eq!(get("/large", true).await, Err(FetchError::TooLarge));
}

#[tokio::test]
async fn a_run_has_a_limit_and_the_next_one_goes_on() {
    let old = Old::start(|_, _| reply("200 OK", "", &png(10_000))).await;
    let dir = tempfile::tempdir().unwrap();
    let urls: Vec<String> = (0..6)
        .map(|i| old.url("old.example", &format!("/{i}.png")))
        .collect();
    let options = FetchOptions {
        concurrency: 1,
        max_total: 35_000,
        ..options()
    };
    let first = run(&urls, dir.path(), options.clone()).await;
    assert_eq!(first.iter().filter(|r| r.is_ok()).count(), 3);
    assert_eq!(first[3], Err(FetchError::Total));
    let second = run(&urls, dir.path(), options).await;
    assert!(second.iter().all(Result::is_ok));
}

#[test]
fn archives_and_inline_pictures_need_no_network() {
    use base64::Engine as _;
    let inline = base64::engine::general_purpose::STANDARD.encode(png(800));
    let post = format!("![a](a.png) ![b](b.png) ![c](data:image/png;base64,{inline}) ![d](d.png)");
    let archive = zip(&[
        ("posts/one.md", post.as_bytes()),
        ("posts/a.png", &png(900)),
        ("posts/b.png", b"<html>not a picture</html>"),
        ("posts/d.png", &png(50_000)),
    ]);
    let bundle = bundle("x.zip", &archive);
    let plan = plan(&bundle, &SiteSnapshot::default());
    assert!(downloads(&bundle, &plan).is_empty());
    let keys: Vec<&str> = plan.media.files.iter().map(|f| f.key.as_str()).collect();
    let dir = tempfile::tempdir().unwrap();
    let options = FetchOptions {
        max_file: at_most(10_000),
        ..options()
    };
    let limits = Limits::default();
    let go = |archive: Option<&[u8]>| -> Vec<(String, Result<String, FetchError>)> {
        let input = archive.map(Cursor::new);
        unpack(&bundle, &keys, input, dir.path(), &limits, &options)
            .unwrap()
            .into_iter()
            .map(|r| {
                let name = r.key.rsplit('/').next().unwrap().to_owned();
                (name, r.result.map(|s| s.group))
            })
            .collect()
    };
    let got = go(Some(&archive));
    let of = |got: &[(String, Result<String, FetchError>)], name: &str| {
        got.iter()
            .find(|(n, _)| n.starts_with(name))
            .unwrap()
            .1
            .clone()
    };
    assert_eq!(of(&got, "a.png"), Ok("image".into()));
    assert_eq!(of(&got, "b.png"), Err(FetchError::Type));
    assert_eq!(of(&got, "d.png"), Err(FetchError::TooLarge));
    assert_eq!(of(&got, "inline"), Ok("image".into()));
    let again = go(None);
    assert_eq!(of(&again, "a.png"), Ok("image".into()), "kept from before");
    assert_eq!(of(&again, "d.png"), Err(FetchError::Archive));
}

#[test]
fn a_plan_names_its_downloads() {
    let bundle = bundle("webflow.zip", &folder("webflow"));
    let plan = plan(&bundle, &SiteSnapshot::default());
    let list = downloads(&bundle, &plan);
    assert_eq!(list.len(), plan.media.download);
    let hosts: BTreeSet<&str> = plan.media.hosts.iter().map(|h| h.name.as_str()).collect();
    assert_eq!(hosts, ["cdn.prod.website-files.com"].into());
}

/// Whoever sits on the way could read and change what comes over an open
/// connection.
#[test]
fn a_redirect_never_leaves_a_safe_connection() {
    use super::super::fetch::redirected;
    use axum::http::{header, HeaderMap};
    let leads = |from: &str, to: &str| {
        let mut headers = HeaderMap::new();
        headers.insert(header::LOCATION, to.parse().unwrap());
        redirected(&from.parse().unwrap(), &headers).map(String::from)
    };
    let safe = "https://old.example/a.png";
    for to in ["http://old.example/a.png", "http://cdn.example/b.png"] {
        assert_eq!(leads(safe, to), Err(FetchError::Redirect), "{to}");
    }
    for (from, to, there) in [
        (safe, "/b.png", "https://old.example/b.png"),
        (safe, "//cdn.example/b.png", "https://cdn.example/b.png"),
        (
            "http://old.example/",
            "https://old.example/",
            "https://old.example/",
        ),
        ("http://old.example/", "/b.png", "http://old.example/b.png"),
    ] {
        assert_eq!(leads(from, to).as_deref(), Ok(there));
    }
}
