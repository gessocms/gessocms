//! What a deploy remembers of the last one, and what somebody can do to the
//! site in the middle of one.

use super::client::{Client, DeployError, Progress};
use super::provider_tests::{
    client, Answer, Bucket, Cloudflare, Fake, Netlify, Provider, Sent, Site, PAGES,
};
use super::workers_tests::Platform;
use super::{adapters, cloudflare, crypto, netlify, s3, workers};
use crate::ai::egress::MapResolver;
use crate::config::test_config;
use crate::http::AppState;
use crate::publish::archive::{self, Snapshot};
use crate::publish::known::{Memory, Method};
use crate::publish::PublishError;
use serde_json::json;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

static READ: Mutex<Vec<String>> = Mutex::new(Vec::new());

const COUNTED: Method = Method {
    name: "counted",
    of: |rel, file| {
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        READ.lock().unwrap().push(rel.into());
        Ok(blake3::hash(&bytes).to_hex().to_string())
    },
};

fn path(site: &Site, rel: &str) -> PathBuf {
    site.0.path().join("public").join(rel)
}

/// Write to a file so that it has the size and the time of before. Returns what
/// it was.
fn write_secretly(path: &Path, body: &str) -> String {
    // The clock of a disk goes in steps of some milliseconds.
    std::thread::sleep(std::time::Duration::from_millis(30));
    let (was, seen) = (
        fs::read_to_string(path).unwrap(),
        fs::metadata(path).unwrap(),
    );
    assert_eq!(was.len(), body.len());
    fs::write(path, body).unwrap();
    let file = fs::File::options().write(true).open(path).unwrap();
    file.set_modified(seen.modified().unwrap()).unwrap();
    was
}

/// Whether the disk knows when a file last changed in any way. Windows does not
/// say it, and exFAT gives the time of writing, which anybody can set.
fn tells_changes(dir: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let probe = dir.join("probe");
        let file = fs::File::create(&probe).unwrap();
        file.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000))
            .unwrap();
        let changed = fs::metadata(&probe).unwrap().ctime();
        fs::remove_file(probe).unwrap();
        changed != 1_000_000_000
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
        false
    }
}

/// Put another file in its place, as a publish does.
fn replace(path: &Path, body: &str) {
    let new = path.with_file_name("new");
    fs::write(&new, body).unwrap();
    fs::rename(new, path).unwrap();
}

/// The one test that uses [`COUNTED`].
#[tokio::test]
async fn only_what_may_have_changed_is_read_again() {
    let site = Site::new(PAGES);
    let all = PAGES.len() - 1;
    let memory = Arc::new(Memory::default());
    let look = async |origin: &str, memory: &Arc<Memory>| {
        let public = path(&site, "");
        let looked = archive::glance(&public, origin, false, memory.clone());
        let mut looked = looked.await.unwrap();
        looked.hash(COUNTED).await.unwrap();
        // What it says is right, whether it was read or not.
        for file in &looked.files {
            let body = fs::read(path(&site, &file.rel)).unwrap();
            assert_eq!(file.hash, blake3::hash(&body).to_hex().to_string());
            assert_eq!(file.len, body.len() as u64);
        }
        std::mem::take(&mut *READ.lock().unwrap())
    };
    let here = "https://cms.example";
    assert_eq!(look(here, &memory).await.len(), all);
    if !tells_changes(site.0.path()) {
        // Such a system does not say enough about a file.
        assert_eq!(look(here, &memory).await.len(), all);
        return;
    }
    assert_eq!(look(here, &memory).await, [""; 0]);

    site.write("team/index.html", "another team");
    assert_eq!(look(here, &memory).await, ["team/index.html"]);
    write_secretly(&path(&site, "index.html"), "HOME");
    assert_eq!(look(here, &memory).await, ["index.html"]);

    // Another file came to its place, as from a backup.
    let old = path(&site, "about/index.html");
    let time = fs::metadata(&old).unwrap().modified().unwrap();
    fs::rename(&old, path(&site, "kept.html")).unwrap();
    site.write("about/index.html", "ABOUT");
    let new = fs::File::options().write(true).open(&old).unwrap();
    new.set_modified(time).unwrap();
    assert_eq!(look(here, &memory).await, ["about/index.html", "kept.html"]);
    // It is remembered by its path too, since a host can go by the ending.
    fs::rename(path(&site, "kept.html"), path(&site, "kept.txt")).unwrap();
    assert_eq!(look(here, &memory).await, ["kept.txt"]);
    site.remove("kept.txt");
    assert_eq!(look(here, &memory).await, [""; 0]);

    // The link that freezes a file, and its removal, change the file too. So it is
    // read once more, and not for ever.
    let public = path(&site, "");
    let mut sent = archive::glance(&public, here, false, memory.clone())
        .await
        .unwrap();
    sent.hash(COUNTED).await.unwrap();
    let page = sent.files.iter().filter(|f| f.rel == "team/index.html");
    sent.hold(page).await.unwrap();
    drop(sent);
    assert_eq!(look(here, &memory).await, ["team/index.html"]);
    assert_eq!(look(here, &memory).await, [""; 0]);

    // Pages can name the server, and the note says what else a host gets.
    let there = "https://new.example";
    assert_eq!(look(there, &memory).await.len(), all);
    let note = json!({ "csp": "", "export": { "tag": "<b>", "headers": "" } });
    site.write(".gesso-site.json", &note.to_string());
    assert_eq!(look(there, &memory).await.len(), all);
    assert_eq!(look(there, &memory).await, [""; 0]);
    // After a restart.
    let nothing = Arc::new(Memory::default());
    assert_eq!(look(there, &nothing).await.len(), all);
}

static WRITTEN: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Somebody writes to the file while it is read. For one test.
const DISTURBED: Method = Method {
    name: "disturbed",
    of: |_, file| {
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        if let Some(path) = WRITTEN.lock().unwrap().take() {
            fs::write(path, "longer than before").unwrap();
        }
        Ok(blake3::hash(&bytes).to_hex().to_string())
    },
};

#[tokio::test]
async fn a_file_that_changes_while_it_is_read_is_read_again() {
    let site = Site::new(&[(".gesso-publish.json", "{}"), ("index.html", "home")]);
    let page = path(&site, "index.html");
    *WRITTEN.lock().unwrap() = Some(page.clone());
    let done = site.snapshot().await.hash(DISTURBED).await;
    assert!(matches!(done, Err(PublishError::Busy(_))), "{done:?}");
    let mut site = site.snapshot().await;
    site.hash(DISTURBED).await.unwrap();
    let hash = blake3::hash(&fs::read(page).unwrap());
    assert_eq!(site.files[0].hash, hash.to_hex().to_string());
}

#[tokio::test]
#[ignore = "counts the memory of the whole process; run with --ignored --nocapture --test-threads=1"]
async fn a_large_site_is_frozen_in_bounded_memory() {
    let site = Site::new(PAGES);
    for n in 0..20_000 {
        site.write(&format!("blog/a-post-with-a-name-{n}/index.html"), "post");
    }
    let mut looked = site.snapshot().await;
    looked.hash(s3::CONTENT).await.unwrap();
    let base = crate::media::memtest::start_peak();
    looked.hold(looked.files.iter()).await.unwrap();
    let peak = crate::media::memtest::peak_since(base);
    let left = files_in(site.0.path()) - PAGES.len() - 20_000;
    println!("{left} files frozen, peak memory {} KB", peak / 1000);
    assert_eq!(left, looked.files.len());
    // A copy of the whole list has more than 6 MB.
    assert!(peak < 3_000_000, "{peak}");
}

type Act = Box<dyn FnMut() + Send>;

/// Do this the first time only.
fn once(act: impl FnOnce() + Send + 'static) -> Act {
    let mut act = Some(act);
    Box::new(move || {
        if let Some(act) = act.take() {
            act();
        }
    })
}

/// A bucket that keeps what it got. Something happens each time it is asked for
/// its list, or before it answers to a file.
#[derive(Default)]
struct Busy {
    bucket: Bucket,
    got: Vec<(String, String)>,
    at_list: Option<Act>,
    at_file: Option<Act>,
    /// Files it takes, and what it answers to all others.
    most: Option<(usize, u16)>,
}

impl Provider for Busy {
    fn answer(&mut self, sent: &Sent) -> Answer {
        let act = match sent.method.as_str() {
            "GET" => &mut self.at_list,
            _ => &mut self.at_file,
        };
        if sent.method == "PUT" {
            if let Some((_, status)) = self.most.filter(|most| self.got.len() >= most.0) {
                return (status, vec![], vec![]);
            }
            let key = sent.path.strip_prefix("/bucket/").unwrap();
            let body = String::from_utf8(sent.body.clone()).unwrap();
            self.got.push((key.into(), body));
        }
        let answer = self.bucket.answer(sent);
        if let Some(act) = act {
            act();
        }
        answer
    }
}

type ToBusy = Client<MapResolver, Fake<Busy>>;

fn target() -> s3::Target {
    s3::Target {
        endpoint: "https://s3.example".into(),
        bucket: "bucket".into(),
        region: "auto".into(),
        prefix: "site".into(),
        access_key: "AKIA".into(),
        secret_key: "secretsecret".into(),
    }
}

/// Deploy, and return what the bucket got.
async fn send(
    client: &ToBusy,
    pool: &sqlx::SqlitePool,
    mut site: Snapshot,
) -> (Result<(), DeployError>, Vec<(String, String)>) {
    let progress = Progress::default();
    let done = s3::deploy(client, &target(), pool, &mut site, &progress).await;
    let got = std::mem::take(&mut client.dial.0.lock().unwrap().got);
    (done, got)
}

#[tokio::test]
async fn the_host_is_asked_what_it_has_whatever_is_remembered() {
    let site = Site::new(PAGES);
    let all = PAGES.len() - 1;
    let pool = crate::http::test_pool().await;
    let one = client(Busy::default());
    let (done, got) = send(&one, &pool, site.snapshot().await).await;
    done.unwrap();
    assert_eq!(got.len(), all);
    // Another bucket, of a server that remembers nothing for it.
    let other = client(Busy::default());
    let fresh = crate::http::test_pool().await;
    let (done, got) = send(&other, &fresh, site.snapshot().await).await;
    done.unwrap();
    assert_eq!(got.len(), all);

    // Somebody removed a file there.
    let key = "site/about/index.html";
    one.dial.0.lock().unwrap().bucket.objects.remove(key);
    let (done, got) = send(&one, &pool, site.snapshot().await).await;
    done.unwrap();
    assert_eq!(got, [(key.to_owned(), "about".to_owned())]);

    // One that is refused, or cut off, in the middle does not count what was not
    // sent.
    for status in [403, 0] {
        for (rel, _) in &PAGES[1..] {
            site.write(rel, &format!("changed {status}"));
        }
        one.dial.0.lock().unwrap().most = Some((2, status));
        let (done, first) = send(&one, &pool, site.snapshot().await).await;
        assert!(done.is_err());
        one.dial.0.lock().unwrap().most = None;
        let (done, rest) = send(&one, &pool, site.snapshot().await).await;
        done.unwrap();
        assert_eq!((first.len(), rest.len()), (2, all - 2), "{status}");
    }
    let (done, none) = send(&one, &pool, site.snapshot().await).await;
    done.unwrap();
    assert!(none.is_empty());
}

/// Between the hash that a host is told and the file that it gets, anybody can
/// publish or write to the folder. The host never gets one under the hash of the
/// other.
#[tokio::test]
async fn a_host_gets_what_it_was_told_of() {
    let pool = crate::http::test_pool().await;
    for (when, secretly, links) in [
        ("list", false, true),
        ("list", true, true),
        ("list", false, false),
        ("list", true, false),
        ("file", false, true),
        ("file", true, true),
        ("file", false, false),
        ("file", true, false),
    ] {
        let site = Site::new(PAGES);
        let page = path(&site, "about/index.html");
        let act = once(move || match secretly {
            // To the file itself, and so to every link to it.
            true => drop(write_secretly(&page, "OTHER")),
            false => replace(&page, "OTHER"),
        });
        let (at_list, at_file) = match when {
            "list" => (Some(act), None),
            _ => (None, Some(act)),
        };
        let client = client(Busy {
            at_list,
            at_file,
            ..Busy::default()
        });
        let looked = match links {
            true => site.snapshot().await,
            false => site.snapshot().await.linked_by(no_links),
        };
        let (done, got) = send(&client, &pool, looked).await;
        let page = ("site/about/index.html".to_owned(), "about".to_owned());
        if when == "file" && !(secretly && links) {
            // The one that is being sent is frozen, a copy even from this.
            done.unwrap();
            assert!(got.contains(&page), "{got:?}");
        } else {
            let moved = matches!(done, Err(DeployError::Moved));
            assert!(moved, "{when} {secretly} {links}: {done:?}");
            assert!(!got.iter().any(|(key, _)| *key == page.0), "{got:?}");
        }
        let id = "https://s3.example/bucket/site";
        let sent = gesso_db::deploy::files(&pool, id).await.unwrap();
        let told = |key: &str| got.iter().any(|(got, _)| got == key);
        assert!(sent.keys().all(|key| told(key)), "{sent:?}");
        gesso_db::deploy::keep_files(&pool, id, &Default::default())
            .await
            .unwrap();
    }
}

/// Something happens after the first answer to a request for `at`.
struct Meanwhile<P> {
    host: P,
    at: &'static str,
    act: Act,
    log: Vec<String>,
}

impl<P: Provider> Provider for Meanwhile<P> {
    fn answer(&mut self, sent: &Sent) -> Answer {
        self.log.push(format!("{} {}", sent.method, sent.path));
        let answer = self.host.answer(sent);
        if sent.path.ends_with(self.at) {
            (self.act)();
        }
        answer
    }
}

/// As on a file system without hard links.
fn no_links(_: &Path, _: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// The moment between the last look at a file and its frozen copy is short, and
/// not too short for a publish.
#[tokio::test]
async fn another_file_that_comes_while_one_is_frozen_is_noticed() {
    for link in [
        |from: &Path, to: &Path| {
            replace(from, "OTHER");
            fs::hard_link(from, to)
        },
        |from: &Path, to: &Path| {
            replace(from, "OTHER");
            no_links(from, to)
        },
    ] {
        let site = Site::new(PAGES);
        let looked = site.snapshot().await.linked_by(link);
        let page = looked.files.iter().filter(|f| f.rel == "index.html");
        let held = looked.hold(page).await;
        assert!(matches!(held, Err(PublishError::Busy(_))), "{held:?}");
    }
}

/// These put a version online as a whole. One that is not what they were told of
/// never gets that far.
#[tokio::test]
async fn no_host_puts_a_mixture_online() {
    let pool = crate::http::test_pool().await;
    let progress = Progress::default();
    let mut seen = Vec::new();
    for host in ["cloudflare", "netlify", "workers"] {
        for frozen in [false, true] {
            for secretly in [false, true] {
                let site = Site::new(PAGES);
                let page = path(&site, "about/index.html");
                let act = once(move || match secretly {
                    true => drop(write_secretly(&page, "OTHER")),
                    false => replace(&page, "OTHER"),
                });
                let mut looked = match frozen {
                    true => site.frozen().await,
                    false => site.snapshot().await,
                };
                let log = Vec::new();
                let (done, log, last) = match host {
                    "cloudflare" => {
                        let (at, host) = ("/check-missing", Cloudflare::default());
                        let client = client(Meanwhile { host, at, act, log });
                        let target = cloudflare::Target {
                            token: "cf-token",
                            account: "acc",
                            project: "proj",
                        };
                        let done =
                            cloudflare::deploy(&client, &target, &mut looked, &progress).await;
                        let log = client.dial.0.into_inner().unwrap().log;
                        (done, log, "/deployments")
                    }
                    "netlify" => {
                        let (at, host) = ("/deploys", Netlify::default());
                        let client = client(Meanwhile { host, at, act, log });
                        let target = netlify::Target {
                            token: "nf-token",
                            site_id: "my-site",
                        };
                        let done = netlify::deploy(&client, &target, &mut looked, &progress).await;
                        let log = client.dial.0.into_inner().unwrap().log;
                        // It goes online by itself once it has every file.
                        (done, log, "/files/about/index.html")
                    }
                    _ => {
                        let (at, host) = ("/assets-upload-session", Platform::default());
                        let client = client(Meanwhile { host, at, act, log });
                        let target = workers::Target {
                            token: "cf-token",
                            account: "acc",
                            script: "studio",
                            bucket: None,
                        };
                        let done =
                            workers::deploy(&client, &target, &pool, looked, &progress).await;
                        let log = client.dial.0.into_inner().unwrap().log;
                        (done, log, "/scripts/studio")
                    }
                };
                let online = log.iter().any(|request| request.ends_with(last));
                let moved = matches!(done, Err(DeployError::Moved));
                assert_eq!(done.is_ok(), online, "{host}: {done:?} {log:?}");
                seen.push((host, frozen, secretly, moved));
            }
        }
    }
    for (host, frozen, secretly, moved) in seen {
        // A publish does not reach what is frozen.
        let expected = secretly || !frozen;
        assert_eq!(moved, expected, "{host} {frozen} {secretly}");
    }
}

/// A server with a bucket as its target, and the site it publishes.
async fn server(site: &Site) -> AppState {
    let mut config = test_config();
    config.public_dir = Some(path(site, ""));
    let state = AppState::new(&config, crate::http::test_pool().await);
    let secret = state.secret.as_ref().and_then(|s| s.expose()).unwrap();
    let keys = json!({ "accessKey": "AKIA", "secretKey": "secretsecret" });
    let sealed = crypto::seal(secret, "s3", &keys.to_string()).unwrap();
    let to = json!({ "endpoint": "https://s3.example", "bucket": "bucket", "prefix": "site" });
    sqlx::query(
        "INSERT INTO deploy_targets (kind, config, nonce, ciphertext, auto_deploy, updated_at)
         VALUES ('s3', ?, ?, ?, 0, 0)",
    )
    .bind(to.to_string())
    .bind(sealed.nonce.to_vec())
    .bind(&sealed.ciphertext)
    .execute(&state.pool)
    .await
    .unwrap();
    state
}

fn files_in(dir: &Path) -> usize {
    let entries = fs::read_dir(dir).unwrap().map(|entry| entry.unwrap());
    let count = |entry: fs::DirEntry| match entry.file_type().unwrap().is_dir() {
        true => files_in(&entry.path()),
        false => 1,
    };
    entries.map(count).sum()
}

/// Once is common: a publish that ends while the host says what it has, with a page
/// that had to be sent. Then only what will be sent is frozen all the same.
#[tokio::test]
async fn a_publish_in_the_middle_does_not_cost_a_copy_of_the_site() {
    let site = Site::new(PAGES);
    let state = server(&site).await;
    let client = client(Busy::default());
    let progress = Progress::default();
    let deploy = async || adapters::run_with(&state, "s3", &client, &progress).await;
    deploy().await.unwrap();

    site.write("index.html", "home 2");
    let parent = site.0.path().to_path_buf();
    let (home, page) = (path(&site, "index.html"), path(&site, "about/index.html"));
    let frozen = Arc::new(Mutex::new(0));
    {
        let mut busy = client.dial.0.lock().unwrap();
        busy.got.clear();
        busy.at_list = Some(once(move || {
            replace(&home, "home 3");
            replace(&page, "about 2");
        }));
        let frozen = frozen.clone();
        // There is the site, and what is frozen of it.
        busy.at_file = Some(once(move || {
            *frozen.lock().unwrap() = files_in(&parent) - PAGES.len();
        }));
    }
    deploy().await.unwrap();
    let mut got = std::mem::take(&mut client.dial.0.lock().unwrap().got);
    got.sort();
    let sent = |rel: &str, body: &str| (format!("site/{rel}"), body.to_owned());
    let both = [
        sent("about/index.html", "about 2"),
        sent("index.html", "home 3"),
    ];
    assert_eq!(got, both);
    assert_eq!(*frozen.lock().unwrap(), 2);
}

/// Somebody publishes all pages again and again, at every step of a slow deploy.
/// It ends, and the host has the site as it was at one moment.
#[tokio::test]
async fn a_deploy_ends_although_everything_changes_all_the_time() {
    let site = Site::new(PAGES);
    let state = server(&site).await;
    let round = Arc::new(Mutex::new(0));
    let publish = || -> Act {
        let round = round.clone();
        let pages = ["index.html", "about/index.html", "team/index.html"];
        let pages = pages.map(|rel| path(&site, rel));
        Box::new(move || {
            let mut round = round.lock().unwrap();
            *round += 1;
            for page in &pages {
                replace(page, &format!("round {round}"));
            }
        })
    };
    let client = client(Busy {
        at_list: Some(publish()),
        at_file: Some(publish()),
        ..Busy::default()
    });
    let progress = Progress::default();
    adapters::run_with(&state, "s3", &client, &progress)
        .await
        .unwrap();
    let got = client.dial.0.into_inner().unwrap().got;
    assert_eq!(got.len(), PAGES.len() - 1);
    let mut pages: Vec<&str> = got
        .iter()
        .filter(|(key, _)| key.ends_with(".html"))
        .map(|(_, body)| body.as_str())
        .collect();
    pages.dedup();
    // Two looks saw the site before the first and the second list.
    assert_eq!(pages, ["round 2"]);
    let left = fs::read_dir(site.0.path()).unwrap().count();
    assert_eq!(left, 1, "every copy is gone");
}
