//! Deploys against stand-ins for Cloudflare, Netlify and an S3 bucket that
//! remember what they were sent.

use super::client::{Client, DeployError, Progress};
use super::{cloudflare, netlify, s3};
use crate::ai::egress::{BusyFirst, Dest, Dial, EgressError, HttpReply, MapResolver};
use crate::publish::archive::{self, Snapshot};
use crate::publish::known::Memory;
use base64::Engine;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Status, headers and body.
pub(super) type Answer = (u16, Vec<(String, String)>, Vec<u8>);

pub(super) struct Sent {
    pub method: String,
    pub path: String,
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
}

impl Sent {
    fn parse(raw: &[u8]) -> Self {
        let head = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let mut lines = std::str::from_utf8(&raw[..head]).unwrap().split("\r\n");
        let mut first = lines.next().unwrap().split(' ');
        Self {
            method: first.next().unwrap().into(),
            path: first.next().unwrap().into(),
            headers: lines
                .filter_map(|l| l.split_once(": "))
                .map(|(k, v)| (k.to_ascii_lowercase(), v.to_owned()))
                .collect(),
            body: raw[head + 4..].to_vec(),
        }
    }

    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap()
    }
}

/// A provider: answers one request, given everything it remembers.
pub(super) trait Provider {
    fn answer(&mut self, sent: &Sent) -> Answer;
}

pub(super) struct Fake<P>(pub Mutex<P>);

impl<P: Provider + Send> Dial for Fake<P> {
    async fn exchange(&self, _: &Dest, request: &[u8]) -> Result<HttpReply, EgressError> {
        let (status, headers, body) = self.0.lock().unwrap().answer(&Sent::parse(request));
        if status == 0 {
            return Err(EgressError::Io);
        }
        Ok(HttpReply {
            status,
            headers,
            body,
        })
    }
}

pub(super) fn client<P: Provider>(provider: P) -> Client<MapResolver, Fake<P>> {
    let hosts = [
        "api.cloudflare.com",
        "api.netlify.com",
        "s3.example",
        "acc.r2.cloudflarestorage.com",
    ];
    let map = hosts
        .map(|host| (host.to_owned(), vec!["1.1.1.1".parse().unwrap()]))
        .into();
    Client::with(
        MapResolver { map },
        Fake(Mutex::new(provider)),
        false,
        Duration::from_millis(1),
    )
}

#[tokio::test]
async fn waiting_for_a_lookup_is_not_an_attempt() {
    use super::client::Request;
    use super::http::HostPolicy;
    struct Fine;
    impl Provider for Fine {
        fn answer(&mut self, _: &Sent) -> Answer {
            ok(json!({}))
        }
    }
    let map = [("s3.example".to_owned(), vec!["1.1.1.1".parse().unwrap()])].into();
    let client = Client::with(
        BusyFirst(20.into(), MapResolver { map }),
        Fake(Mutex::new(Fine)),
        false,
        Duration::from_secs(60),
    );
    let request = Request {
        method: "GET",
        url: "https://s3.example/",
        headers: &[],
        body: b"",
    };
    let reply = client.send(HostPolicy::Open, &request).await.unwrap();
    assert_eq!(reply.status, 200);
}

pub(super) fn ok(body: Value) -> Answer {
    (200, vec![], body.to_string().into_bytes())
}

/// A published site, and what the last deploy knew of it.
pub(super) struct Site(pub tempfile::TempDir, Arc<Memory>);

impl Site {
    pub fn new(files: &[(&str, &str)]) -> Self {
        let site = Self(tempfile::tempdir().unwrap(), Arc::default());
        std::fs::create_dir(site.0.path().join("public")).unwrap();
        for (rel, body) in files {
            site.write(rel, body);
        }
        site
    }

    pub fn write(&self, rel: &str, body: &str) {
        let path = self.0.path().join("public").join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
    }

    pub fn remove(&self, rel: &str) {
        std::fs::remove_file(self.0.path().join("public").join(rel)).unwrap();
    }

    pub async fn snapshot(&self) -> Snapshot {
        let (dir, memory) = (self.0.path().join("public"), self.1.clone());
        archive::glance(&dir, "https://cms.example", false, memory)
            .await
            .unwrap()
    }

    pub async fn frozen(&self) -> Snapshot {
        archive::snapshot(&self.0.path().join("public"), "https://cms.example", false)
            .await
            .unwrap()
    }
}

pub(super) const PAGES: &[(&str, &str)] = &[
    (".gesso-publish.json", "{}"),
    ("index.html", "home"),
    ("about/index.html", "about"),
    ("team/index.html", "team"),
    ("media/a.png", "image"),
    ("media/b.png", "image"),
    ("_redirects", "/old /team/ 301!\n/old/ /team/ 301!\n"),
];

// --- Cloudflare ----------------------------------------------------------

#[derive(Default)]
pub(super) struct Cloudflare {
    stored: BTreeSet<String>,
    deployed: Vec<String>,
    tokens: usize,
    /// Upload requests to refuse, by status, before accepting any.
    fail: Vec<u16>,
    file_limit: Option<u64>,
}

impl Provider for Cloudflare {
    fn answer(&mut self, sent: &Sent) -> Answer {
        let result = |v: Value| ok(json!({"success": true, "result": v}));
        let token = |n: usize, limit: Option<u64>| {
            let claims = base64::engine::general_purpose::URL_SAFE_NO_PAD
                .encode(json!({"max_file_count_allowed": limit}).to_string());
            format!("jwt{n}.{claims}.x")
        };
        let project = "/client/v4/accounts/acc/pages/projects/proj";
        let auth = &sent.headers["authorization"];
        if sent.path.starts_with(project) {
            assert_eq!(auth, "Bearer cf-token");
            if sent.path.ends_with("/upload-token") {
                self.tokens += 1;
                return result(json!({"jwt": token(self.tokens, self.file_limit)}));
            }
            assert!(sent.path.ends_with("/deployments"));
            self.deployed
                .push(String::from_utf8(sent.body.clone()).unwrap());
            return result(json!({"id": "dep"}));
        }
        if *auth != format!("Bearer {}", token(self.tokens, self.file_limit)) {
            return (401, vec![], b"{}".to_vec());
        }
        match sent.path.as_str() {
            "/client/v4/pages/assets/check-missing" => {
                let asked: BTreeSet<String> =
                    serde_json::from_value(sent.json()["hashes"].clone()).unwrap();
                result(json!(asked.difference(&self.stored).collect::<Vec<_>>()))
            }
            "/client/v4/pages/assets/upload" => {
                if let Some(status) = self.fail.pop() {
                    if status == 401 {
                        // The token ran out: only a new one is accepted.
                        self.tokens += 1;
                    }
                    return (status, vec![], b"{}".to_vec());
                }
                for file in sent.json().as_array().unwrap() {
                    let body = base64::engine::general_purpose::STANDARD
                        .decode(file["value"].as_str().unwrap())
                        .unwrap();
                    assert!(!body.is_empty() && file["base64"] == true);
                    let new = self.stored.insert(file["key"].as_str().unwrap().into());
                    assert!(new, "a file was sent twice");
                }
                result(json!({}))
            }
            "/client/v4/pages/assets/upsert-hashes" => result(json!({})),
            path => panic!("unexpected {path}"),
        }
    }
}

#[tokio::test]
async fn hosts_get_their_own_policy_and_nothing_only_gesso_can_use() {
    let tag = r#"<script type="module" src="/media/gesso/metrics-ab.js"></script>"#;
    let site = Site::new(PAGES);
    let form = r#"<form method="post" action="/forms/01F">"#;
    site.write("index.html", &format!("<p>home</p>{form}{tag}"));
    site.write("index.html.br", "copy");
    site.write("index.html.gz", "copy");
    site.write("media/gesso/metrics-ab.js", "count()");
    site.write("_headers", "/*\n  X-Policy: served\n");
    let info = json!({ "csp": "default-src 'self'",
        "export": { "tag": tag, "headers": "/*\n  X-Policy: exported https://gesso.invalid\n", "forms": true } });
    site.write(".gesso-site.json", &info.to_string());

    let mut snapshot = site.frozen().await;
    let home = snapshot.files.iter().find(|f| f.rel == "index.html");
    let home = std::fs::read_to_string(&home.unwrap().path).unwrap();
    assert_eq!(
        home,
        r#"<p>home</p><form method="post" action="https://cms.example/forms/01F">"#
    );

    let client = client(Cloudflare::default());
    to_cloudflare(&client, &mut snapshot).await.unwrap();
    let form = &client.dial.0.lock().unwrap().deployed[0];
    // Cloudflare ignores rules that arrive as ordinary files.
    for name in ["_headers", "_redirects"] {
        assert!(!form.contains(&format!("\"/{name}\"")), "{form}");
        assert!(
            form.contains(&format!("name=\"{name}\"; filename=\"{name}\"")),
            "{form}"
        );
    }
    assert!(
        form.contains("X-Policy: exported https://cms.example"),
        "{form}"
    );
    assert!(
        !form.contains("metrics-ab") && !form.contains("index.html."),
        "{form}"
    );
    // The live site is what it was: the copy never writes through its links.
    let live = std::fs::read_to_string(site.0.path().join("public/index.html")).unwrap();
    assert!(live.ends_with(tag));
}

async fn to_cloudflare<P: Provider + Send>(
    client: &Client<MapResolver, Fake<P>>,
    site: &mut Snapshot,
) -> Result<usize, DeployError> {
    let target = cloudflare::Target {
        token: "cf-token",
        account: "acc",
        project: "proj",
    };
    let progress = Progress::default();
    cloudflare::deploy(client, &target, site, &progress).await?;
    let (done, total) = progress.get();
    assert_eq!(done, total);
    Ok(done)
}

#[tokio::test]
async fn cloudflare_gets_only_what_it_misses() {
    let site = Site::new(PAGES);
    let client = client(Cloudflare {
        fail: vec![401, 503, 0],
        ..Cloudflare::default()
    });
    let sent = to_cloudflare(&client, &mut site.snapshot().await)
        .await
        .unwrap();
    assert_eq!(sent, 4, "two images are the same file");

    assert_eq!(
        to_cloudflare(&client, &mut site.snapshot().await)
            .await
            .unwrap(),
        0
    );
    site.write("about/index.html", "about us");
    assert_eq!(
        to_cloudflare(&client, &mut site.snapshot().await)
            .await
            .unwrap(),
        1
    );

    let form = &client.dial.0.lock().unwrap().deployed[2];
    for path in [
        "/index.html",
        "/about/index.html",
        "/media/a.png",
        "/media/b.png",
    ] {
        assert!(form.contains(&format!("\"{path}\":\"")), "{path}: {form}");
    }
    assert!(!form.contains("\"/_redirects\""), "{form}");
    assert!(!form.contains("gesso-publish"), "{form}");
    assert!(form.contains("name=\"_redirects\"; filename=\"_redirects\""));
    assert!(form.contains("/old /team/ 301\n/old/ /team/ 301\n"));
}

#[tokio::test]
async fn cloudflare_limits_are_named() {
    let site = Site::new(PAGES);
    let few = client(Cloudflare {
        file_limit: Some(3),
        ..Cloudflare::default()
    });
    let err = to_cloudflare(&few, &mut site.snapshot().await)
        .await
        .unwrap_err()
        .to_string();
    assert_eq!(
        err,
        "Your Cloudflare plan takes 3 files per site, and this site has 5."
    );

    let big = site.0.path().join("public/media/big.png");
    std::fs::File::create(big)
        .unwrap()
        .set_len(30 * 1024 * 1024 + 1)
        .unwrap();
    let err = to_cloudflare(&few, &mut site.snapshot().await)
        .await
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("25 MiB") && err.contains("media/big.png has 31 MiB"),
        "{err}"
    );
}

// --- Netlify -------------------------------------------------------------

#[derive(Default)]
pub(super) struct Netlify {
    stored: BTreeSet<String>,
    files: BTreeMap<String, String>,
    polls: usize,
    fail: bool,
    refuse: bool,
}

impl Provider for Netlify {
    fn answer(&mut self, sent: &Sent) -> Answer {
        assert_eq!(sent.headers["authorization"], "Bearer nf-token");
        if self.refuse {
            return (401, vec![], br#"{"message":"Access Denied"}"#.to_vec());
        }
        let missing: BTreeSet<&String> = self
            .files
            .values()
            .filter(|h| !self.stored.contains(*h))
            .collect();
        match (sent.method.as_str(), sent.path.as_str()) {
            ("POST", "/api/v1/sites/my-site/deploys") => {
                assert_eq!(sent.json()["async"], true);
                self.files = serde_json::from_value(sent.json()["files"].clone()).unwrap();
                self.polls = 0;
                ok(json!({"id": "d1", "state": "preparing"}))
            }
            ("GET", "/api/v1/deploys/d1") => {
                self.polls += 1;
                match self.polls {
                    1 => (
                        429,
                        vec![("Retry-After".into(), "0".into())],
                        b"{}".to_vec(),
                    ),
                    2 => ok(json!({"id": "d1", "state": "preparing"})),
                    3 => ok(json!({"id": "d1", "state": "prepared", "required": missing})),
                    _ if self.fail => {
                        ok(json!({"id": "d1", "state": "error", "error_message": "Out of credits"}))
                    }
                    4 => ok(json!({"id": "d1", "state": "processing"})),
                    _ => ok(json!({"id": "d1", "state": "ready"})),
                }
            }
            ("PUT", path) => {
                use sha1::Digest;
                let rel = path.strip_prefix("/api/v1/deploys/d1/files").unwrap();
                let hash = crate::webhooks::crypto::hex(&sha1::Sha1::digest(&sent.body));
                assert_eq!(self.files[rel], hash);
                self.stored.insert(hash);
                ok(json!({}))
            }
            other => panic!("unexpected {other:?}"),
        }
    }
}

async fn to_netlify(
    client: &Client<MapResolver, Fake<Netlify>>,
    site: &Site,
) -> Result<usize, DeployError> {
    let target = netlify::Target {
        token: "nf-token",
        site_id: "my-site",
    };
    let progress = Progress::default();
    netlify::deploy(client, &target, &mut site.snapshot().await, &progress).await?;
    Ok(progress.get().0)
}

#[tokio::test]
async fn netlify_gets_only_what_it_requires() {
    let site = Site::new(PAGES);
    let client = client(Netlify::default());
    assert_eq!(to_netlify(&client, &site).await.unwrap(), 6);
    assert_eq!(to_netlify(&client, &site).await.unwrap(), 0);
    site.write("index.html", "new home");
    assert_eq!(to_netlify(&client, &site).await.unwrap(), 1);
    let files = client.dial.0.lock().unwrap().files.clone();
    assert!(files.contains_key("/_redirects"));
    assert!(!files.keys().any(|k| k.contains("gesso")));
}

#[tokio::test]
async fn netlify_failures_are_explained() {
    let site = Site::new(PAGES);
    let failing = client(Netlify {
        fail: true,
        ..Netlify::default()
    });
    let err = to_netlify(&failing, &site).await.unwrap_err();
    assert_eq!(
        err.to_string(),
        "Netlify could not finish the deploy: Out of credits"
    );
    let refusing = client(Netlify {
        refuse: true,
        ..Netlify::default()
    });
    let err = to_netlify(&refusing, &site).await.unwrap_err();
    assert_eq!(
        err.to_string(),
        "Netlify refused access. Check the token and the site id. It said: Access Denied"
    );
}

// --- S3 ------------------------------------------------------------------

#[derive(Default)]
pub(super) struct Bucket {
    pub objects: BTreeMap<String, String>,
    log: Vec<String>,
}

impl Provider for Bucket {
    fn answer(&mut self, sent: &Sent) -> Answer {
        assert!(sent.headers["authorization"].starts_with("AWS4-HMAC-SHA256 Credential=AKIA/"));
        if sent.method == "GET" {
            return (200, vec![], self.list(&sent.path));
        }
        let key = sent.path.strip_prefix("/bucket/").unwrap().to_owned();
        self.log.push(format!("{} {key}", sent.method));
        if sent.method == "DELETE" {
            self.objects.remove(&key);
            return (204, vec![], vec![]);
        }
        let caching = &sent.headers["cache-control"];
        assert_eq!(caching.contains("immutable"), key.contains("media/"));
        let etag = blake3::hash(&sent.body).to_hex().to_string();
        self.objects.insert(key, etag.clone());
        (200, vec![("ETag".into(), format!("\"{etag}\""))], vec![])
    }
}

impl Bucket {
    /// Two objects per answer, as a large bucket would need many.
    fn list(&self, path: &str) -> Vec<u8> {
        let query = |name: &str| {
            path.split(['?', '&'])
                .find_map(|p| p.strip_prefix(&format!("{name}=")))
                .map(|v| v.replace("%2F", "/"))
                .unwrap_or_default()
        };
        let (prefix, after) = (query("prefix"), query("continuation-token"));
        let found: Vec<_> = self
            .objects
            .iter()
            .filter(|(k, _)| k.starts_with(&prefix) && **k > after)
            .collect();
        let mut xml = String::from("<?xml version=\"1.0\"?><ListBucketResult>");
        for (key, etag) in found.iter().take(2) {
            xml += &format!(
                "<Contents><Key>{key}</Key><ETag>&quot;{etag}&quot;</ETag><Size>1</Size></Contents>"
            );
        }
        let more = found.len() > 2;
        xml += &format!("<IsTruncated>{more}</IsTruncated>");
        if more {
            xml += &format!(
                "<NextContinuationToken>{}</NextContinuationToken>",
                found[1].0
            );
        }
        (xml + "</ListBucketResult>").into_bytes()
    }
}

struct ToBucket {
    client: Client<MapResolver, Fake<Bucket>>,
    pool: sqlx::SqlitePool,
    prefix: &'static str,
}

impl ToBucket {
    async fn new(prefix: &'static str) -> Self {
        let mut bucket = Bucket::default();
        bucket
            .objects
            .insert("unrelated/file.bin".into(), "x".into());
        Self {
            client: client(bucket),
            pool: crate::http::test_pool().await,
            prefix,
        }
    }

    /// Deploy, and return what the bucket was asked to do.
    async fn deploy(&self, site: &Site) -> Vec<String> {
        let target = s3::Target {
            endpoint: "https://s3.example".into(),
            bucket: "bucket".into(),
            region: "auto".into(),
            prefix: self.prefix.into(),
            access_key: "AKIA".into(),
            secret_key: "secretsecret".into(),
        };
        let progress = Progress::default();
        let mut site = site.snapshot().await;
        s3::deploy(&self.client, &target, &self.pool, &mut site, &progress)
            .await
            .unwrap();
        std::mem::take(&mut self.client.dial.0.lock().unwrap().log)
    }
}

#[tokio::test]
async fn a_bucket_gets_new_files_and_loses_old_ones() {
    for prefix in ["", "site"] {
        let site = Site::new(PAGES);
        let to = ToBucket::new(prefix).await;
        let at = |rel: &str| match prefix {
            "" => rel.to_owned(),
            p => format!("{p}/{rel}"),
        };
        let first = to.deploy(&site).await;
        assert_eq!(first.len(), 6, "{first:?}");
        let images = first.iter().filter(|l| l.contains("media/")).count();
        assert!(first[..images].iter().all(|l| l.contains("media/")));

        assert!(to.deploy(&site).await.is_empty(), "nothing changed");

        site.write("index.html", "new home");
        site.remove("about/index.html");
        assert_eq!(
            to.deploy(&site).await,
            [
                format!("PUT {}", at("index.html")),
                format!("DELETE {}", at("about/index.html"))
            ]
        );

        // Someone else changed one object and removed another.
        {
            let mut bucket = to.client.dial.0.lock().unwrap();
            bucket.objects.insert(at("index.html"), "other".into());
            bucket.objects.remove(&at("media/a.png"));
        }
        assert_eq!(
            to.deploy(&site).await,
            [
                format!("PUT {}", at("media/a.png")),
                format!("PUT {}", at("index.html"))
            ]
        );
        let bucket = to.client.dial.0.lock().unwrap();
        assert!(bucket.objects.contains_key("unrelated/file.bin"));
        assert_eq!(bucket.objects.len(), 6);
    }
}

#[tokio::test]
async fn files_under_the_prefix_that_we_do_not_know_are_removed() {
    let site = Site::new(PAGES);
    let to = ToBucket::new("site").await;
    to.client
        .dial
        .0
        .lock()
        .unwrap()
        .objects
        .insert("site/ancient.html".into(), "x".into());
    let log = to.deploy(&site).await;
    assert_eq!(log.last().unwrap(), "DELETE site/ancient.html");
}

/// A bucket that puts a large file together, and whose answer gets lost.
#[derive(Default)]
struct Forgetful {
    /// Key and size.
    film: Option<(String, u64)>,
    waiting: u64,
    begun: bool,
    /// The connection breaks instead of a server error.
    breaks: bool,
    /// Nothing was put together: somebody ended the upload.
    gone: bool,
    finished: usize,
    begins: usize,
}

impl Provider for Forgetful {
    fn answer(&mut self, sent: &Sent) -> Answer {
        let xml = |status, body: String| (status, vec![], body.into_bytes());
        match (sent.method.as_str(), sent.path.contains("uploads")) {
            ("GET", _) => {
                let listed = self.film.as_ref().map(|(key, size)| {
                    format!("<Contents><Key>{key}</Key><ETag>\"whole-3\"</ETag><Size>{size}</Size></Contents>")
                });
                let listed = listed.unwrap_or_default();
                xml(
                    200,
                    format!("<ListBucketResult>{listed}</ListBucketResult>"),
                )
            }
            ("POST", true) => {
                (self.begun, self.waiting) = (true, 0);
                self.begins += 1;
                xml(200, "<R><UploadId>one</UploadId></R>".into())
            }
            ("PUT", _) => {
                if sent.path.contains("partNumber") {
                    self.waiting += sent.body.len() as u64;
                }
                (200, vec![("ETag".into(), "\"part\"".into())], vec![])
            }
            ("POST", false) => {
                self.finished += 1;
                if !self.begun {
                    let why = "The specified multipart upload does not exist";
                    let code = "<Code>NoSuchUpload</Code>";
                    return xml(
                        404,
                        format!("<Error>{code}<Message>{why}</Message></Error>"),
                    );
                }
                self.begun = false;
                if !self.gone {
                    self.film = Some(("media/film.mp4".into(), self.waiting));
                }
                let lost = if self.breaks { 0 } else { 500 };
                (lost, vec![], vec![])
            }
            _ => (204, vec![], vec![]),
        }
    }
}

#[tokio::test]
async fn a_large_file_is_there_although_the_answer_that_says_so_was_lost() {
    let site = Site::new(PAGES);
    site.write("media/film.mp4", "");
    let film = site.0.path().join("public/media/film.mp4");
    let film = std::fs::File::options().write(true).open(film).unwrap();
    film.set_len(20 << 20).unwrap();
    let target = s3::Target {
        endpoint: "https://s3.example".into(),
        bucket: "bucket".into(),
        region: "auto".into(),
        prefix: String::new(),
        access_key: "AKIA".into(),
        secret_key: "secretsecret".into(),
    };
    let deploy = async |bucket: Forgetful| {
        let (client, pool) = (client(bucket), crate::http::test_pool().await);
        let progress = Progress::default();
        let mut all = Vec::new();
        for _ in 0..2 {
            let mut site = site.snapshot().await;
            let done = s3::deploy(&client, &target, &pool, &mut site, &progress).await;
            all.push(done.map_err(|e| e.to_string()));
        }
        let bucket = client.dial.0.into_inner().unwrap();
        (all, bucket)
    };
    for breaks in [false, true] {
        let bucket = Forgetful {
            breaks,
            ..Forgetful::default()
        };
        let (done, bucket) = deploy(bucket).await;
        assert_eq!(done, [Ok(()), Ok(())]);
        assert_eq!((bucket.finished, bucket.begins), (2, 1), "sent once");
    }
    // Something else of the same name is not the film.
    for film in [None, Some(("media/film.mp4".to_owned(), 5))] {
        let bucket = Forgetful {
            film,
            gone: true,
            ..Forgetful::default()
        };
        let (done, _) = deploy(bucket).await;
        let why = done[0].as_ref().unwrap_err();
        assert!(why.contains("does not exist"), "{why}");
    }
}

// --- size ----------------------------------------------------------------

/// Eleven images of 20 MB each, stored as holes, so they take no disk space.
fn large_site() -> Site {
    let site = Site::new(PAGES);
    for n in 0..11 {
        let path = site.0.path().join(format!("public/media/{n}.jpg"));
        std::fs::File::create(&path)
            .unwrap()
            .set_len(20_000_000 + n)
            .unwrap();
    }
    site
}

/// A bucket on a local port that forgets what it receives, for real transfers.
async fn sink() -> (u16, std::sync::Arc<std::sync::atomic::AtomicU64>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let received = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let count = received.clone();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let count = count.clone();
            tokio::spawn(async move {
                let mut head = Vec::new();
                while !head.ends_with(b"\r\n\r\n") {
                    head.push(stream.read_u8().await.unwrap());
                }
                let sent = Sent::parse(&head);
                let mut left: u64 = sent.headers["content-length"].parse().unwrap();
                let mut piece = vec![0; 64 * 1024];
                while left > 0 {
                    let n = stream.read(&mut piece).await.unwrap() as u64;
                    assert!(n > 0, "the upload was cut off");
                    left -= n;
                    count.fetch_add(n, std::sync::atomic::Ordering::Relaxed);
                }
                let body = match sent.method.as_str() {
                    "GET" => {
                        "<ListBucketResult><IsTruncated>false</IsTruncated></ListBucketResult>"
                    }
                    _ => "",
                };
                let head = "HTTP/1.1 200 OK\r\nETag: \"e\"\r\nTransfer-Encoding: chunked\r\n\r\n";
                let body = match body.len() {
                    0 => "0\r\n\r\n".to_owned(),
                    n => format!("{n:x}\r\n{body}\r\n0\r\n\r\n"),
                };
                stream
                    .write_all(format!("{head}{body}").as_bytes())
                    .await
                    .unwrap();
            });
        }
    });
    (port, received)
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "220 MB over a local socket; run with --release --ignored --nocapture --test-threads=1"]
async fn a_large_site_is_deployed_in_bounded_memory() {
    let site = large_site();
    let (port, received) = sink().await;
    let target = s3::Target {
        endpoint: format!("http://127.0.0.1:{port}"),
        bucket: "bucket".into(),
        region: "auto".into(),
        prefix: "site".into(),
        access_key: "AKIA".into(),
        secret_key: "secretsecret".into(),
    };
    let pool = crate::http::test_pool().await;
    let started = std::time::Instant::now();
    let base = crate::media::memtest::start_peak();
    let mut site = site.snapshot().await;
    let progress = Progress::default();
    s3::deploy(&Client::new(true), &target, &pool, &mut site, &progress)
        .await
        .unwrap();
    let peak = crate::media::memtest::peak_since(base);
    let received = received.load(std::sync::atomic::Ordering::Relaxed);
    println!(
        "{} MB sent in {:?}, peak memory {} MB",
        received / 1_000_000,
        started.elapsed(),
        peak / 1_000_000
    );
    assert!(received > 220_000_000);
    // At most 24 MiB of files at once, each held twice: as it is and as part
    // of its request.
    assert!(peak < 80_000_000, "{peak}");
}

#[test]
fn a_large_site_is_listed_whatever_its_size() {
    let site = large_site();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let snapshot = runtime.block_on(site.frozen());
    let total: u64 = snapshot.files.iter().map(|f| f.len).sum();
    assert!(total > 220_000_000);
    let dir = |p: &Path| std::fs::read_dir(p).unwrap().count();
    assert_eq!(dir(site.0.path()), 2, "site and its frozen copy");
    drop(snapshot);
    assert_eq!(dir(site.0.path()), 1, "the copy is removed");
}
