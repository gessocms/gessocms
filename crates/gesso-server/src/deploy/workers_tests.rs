//! Deploys against a stand-in for Cloudflare Workers and R2 that keeps the
//! rules of both: what a session is for, what a token is good for, and how a
//! large file is put together.

use super::client::DeployError;
use super::provider_tests::{client, Answer, Fake, Provider, Sent, Site, PAGES};
use super::{s3, workers};
use crate::ai::egress::MapResolver;
use crate::deploy::client::{Client, Progress};
use base64::Engine;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

const ACCOUNT: &str = "/client/v4/accounts/acc/workers";

#[derive(Default)]
pub(super) struct Platform {
    stored: BTreeSet<String>,
    manifest: Value,
    session: usize,
    wanted: BTreeSet<String>,
    /// What went online: the metadata, and the modules by name.
    online: Vec<(Value, BTreeMap<String, String>)>,
    /// The upload token runs out after so many requests.
    expires_after: Option<usize>,
    refuse_session: bool,
    objects: BTreeMap<String, usize>,
    types: BTreeMap<String, String>,
    parts: BTreeMap<String, Vec<usize>>,
    refuse_part: Option<usize>,
    log: Vec<String>,
}

/// Name, content type and body of every part.
fn parts(sent: &Sent) -> Vec<(String, String, String)> {
    let kind = &sent.headers["content-type"];
    let boundary = kind
        .strip_prefix("multipart/form-data; boundary=")
        .expect(kind);
    let body = std::str::from_utf8(&sent.body).unwrap();
    let whole = body.strip_suffix(&format!("--{boundary}--\r\n")).unwrap();
    whole
        .split(&format!("--{boundary}\r\n"))
        .skip(1)
        .map(|part| {
            let (head, body) = part.split_once("\r\n\r\n").unwrap();
            let name = head.split("name=\"").nth(1).unwrap();
            let kind = head.split("Content-Type: ").nth(1).unwrap();
            (
                name.split('"').next().unwrap().to_owned(),
                kind.to_owned(),
                body.strip_suffix("\r\n").unwrap().to_owned(),
            )
        })
        .collect()
}

impl Platform {
    fn cloudflare(&mut self, sent: &Sent) -> Answer {
        let result = |status, v: Value| {
            let body = json!({ "success": true, "result": v });
            (status, vec![], body.to_string().into_bytes())
        };
        let auth = sent.headers["authorization"].as_str();
        match (
            sent.method.as_str(),
            sent.path.strip_prefix(ACCOUNT).unwrap(),
        ) {
            ("POST", "/scripts/studio/assets-upload-session") => {
                assert_eq!(auth, "Bearer cf-token");
                if self.refuse_session {
                    let error = json!({ "success": false, "errors": [{ "message": "too many" }] });
                    return (400, vec![], error.to_string().into_bytes());
                }
                self.session += 1;
                self.manifest = sent.json()["manifest"].clone();
                let all = self.manifest.as_object().unwrap().values();
                self.wanted = all
                    .map(|file| file["hash"].as_str().unwrap().to_owned())
                    .filter(|hash| !self.stored.contains(hash))
                    .collect();
                // Two in a bucket, as a large site would have many.
                let wanted: Vec<&String> = self.wanted.iter().collect();
                let buckets: Vec<_> = wanted.chunks(2).collect();
                let jwt = match buckets.is_empty() {
                    true => format!("done{}", self.session),
                    false => format!("upload{}", self.session),
                };
                result(200, json!({ "jwt": jwt, "buckets": buckets }))
            }
            ("POST", "/assets/upload?base64=true") => {
                if self.expires_after == Some(0) {
                    self.expires_after = None;
                    return (401, vec![], b"{}".to_vec());
                }
                self.expires_after = self.expires_after.map(|n| n - 1);
                assert_eq!(auth, format!("Bearer upload{}", self.session));
                for (hash, kind, body) in parts(sent) {
                    assert!(self.wanted.remove(&hash), "nobody asked for {hash}");
                    let body = base64::engine::general_purpose::STANDARD
                        .decode(body)
                        .unwrap();
                    let files = self.manifest.as_object().unwrap();
                    let (path, file) = files.iter().find(|(_, f)| f["hash"] == hash).unwrap();
                    assert_eq!(file["size"], body.len());
                    if path.ends_with(".html") {
                        assert_eq!(kind, "text/html; charset=utf-8");
                    }
                    self.stored.insert(hash);
                }
                match self.wanted.is_empty() {
                    true => result(201, json!({ "jwt": format!("done{}", self.session) })),
                    false => result(202, json!({})),
                }
            }
            ("PUT", "/scripts/studio") => {
                assert_eq!(auth, "Bearer cf-token");
                let mut parts = parts(sent);
                let (name, kind, metadata) = parts.remove(0);
                assert_eq!(
                    (name.as_str(), kind.as_str()),
                    ("metadata", "application/json")
                );
                let metadata: Value = serde_json::from_str(&metadata).unwrap();
                assert_eq!(metadata["assets"]["jwt"], format!("done{}", self.session));
                let modules = parts.into_iter().map(|(name, kind, body)| {
                    assert_eq!(kind, "application/javascript+module");
                    (name, body)
                });
                self.online.push((metadata, modules.collect()));
                self.log.push("online".into());
                result(200, json!({}))
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    fn r2(&mut self, sent: &Sent) -> Answer {
        assert!(sent.headers["authorization"].contains("Credential=KEY/"));
        let (key, query) = sent.path.split_once('?').unwrap_or((&sent.path, ""));
        let key = key.strip_prefix("/films/").unwrap_or("").to_owned();
        let xml = |body: String| (200, vec![], body.into_bytes());
        let query: BTreeMap<&str, &str> =
            query.split('&').filter_map(|p| p.split_once('=')).collect();
        match sent.method.as_str() {
            "GET" => {
                assert_eq!(query["prefix"], "studio%2F");
                let one = |(key, size): (&String, &usize)| {
                    format!("<Contents><Key>{key}</Key><ETag>\"e{size}\"</ETag></Contents>")
                };
                let all: String = self.objects.iter().map(one).collect();
                xml(format!("<ListBucketResult>{all}</ListBucketResult>"))
            }
            "POST" if query.contains_key("uploads") => {
                let kind = sent.headers["content-type"].clone();
                self.types.insert(key.clone(), kind);
                self.parts.insert(key, vec![]);
                xml("<R><UploadId>id-1</UploadId></R>".into())
            }
            "PUT" if query.contains_key("partNumber") => {
                assert_eq!(query["uploadId"], "id-1");
                let number: usize = query["partNumber"].parse().unwrap();
                if self.refuse_part == Some(number) {
                    return (403, vec![], b"{}".to_vec());
                }
                let parts = self.parts.get_mut(&key).unwrap();
                parts.push(sent.body.len());
                assert_eq!(parts.len(), number);
                let etag = format!("\"p{number}\"");
                (200, vec![("ETag".into(), etag)], vec![])
            }
            "POST" => {
                let parts = self.parts.remove(&key).unwrap();
                let list = std::str::from_utf8(&sent.body).unwrap();
                assert_eq!(list.matches("<Part>").count(), parts.len());
                let (last, others) = parts.split_last().unwrap();
                assert!(others.iter().all(|n| *n == 8 * 1024 * 1024) && *last > 0);
                let size = parts.iter().sum();
                self.log.push(format!("put {key}"));
                self.objects.insert(key, size);
                xml(format!("<R><ETag>\"e{size}\"</ETag></R>"))
            }
            "PUT" => {
                let size = sent.body.len();
                let kind = sent.headers["content-type"].clone();
                self.types.insert(key.clone(), kind);
                self.log.push(format!("put {key}"));
                self.objects.insert(key, size);
                (200, vec![("ETag".into(), format!("\"e{size}\""))], vec![])
            }
            "DELETE" if query.contains_key("uploadId") => {
                self.parts.remove(&key);
                self.log.push(format!("give up {key}"));
                (204, vec![], vec![])
            }
            "DELETE" => {
                self.objects.remove(&key);
                self.log.push(format!("delete {key}"));
                (204, vec![], vec![])
            }
            other => panic!("unexpected {other}"),
        }
    }
}

impl Provider for Platform {
    fn answer(&mut self, sent: &Sent) -> Answer {
        match sent.headers["host"].as_str() {
            "api.cloudflare.com" => self.cloudflare(sent),
            "acc.r2.cloudflarestorage.com" => self.r2(sent),
            other => panic!("{other} was asked"),
        }
    }
}

struct To {
    client: Client<MapResolver, Fake<Platform>>,
    pool: sqlx::SqlitePool,
    bucket: bool,
}

impl To {
    async fn new(platform: Platform, bucket: bool) -> Self {
        Self {
            client: client(platform),
            pool: crate::http::test_pool().await,
            bucket,
        }
    }

    async fn deploy(&self, site: &Site) -> Result<usize, DeployError> {
        let target = workers::Target {
            token: "cf-token",
            account: "acc",
            script: "studio",
            bucket: self.bucket.then(|| s3::Target {
                endpoint: "https://acc.r2.cloudflarestorage.com".into(),
                bucket: "films".into(),
                region: "auto".into(),
                prefix: "studio".into(),
                access_key: "KEY".into(),
                secret_key: "secretsecret".into(),
            }),
        };
        let progress = Progress::default();
        let site = site.snapshot().await;
        workers::deploy(&self.client, &target, &self.pool, site, &progress).await?;
        Ok(progress.get().0)
    }

    fn platform(&self) -> std::sync::MutexGuard<'_, Platform> {
        self.client.dial.0.lock().unwrap()
    }
}

fn of_size(site: &Site, rel: &str, len: u64) {
    site.write(rel, "");
    let path = site.0.path().join("public").join(rel);
    let file = std::fs::File::options().write(true).open(path).unwrap();
    file.set_len(len).unwrap();
}

const MIB: u64 = 1024 * 1024;

#[tokio::test]
async fn a_site_without_large_files_goes_online_without_a_worker() {
    let site = Site::new(PAGES);
    site.write("_headers", "/*\n  X-Policy: served\n");
    let to = To::new(Platform::default(), false).await;
    assert_eq!(to.deploy(&site).await.unwrap(), 4, "same files once");
    assert_eq!(to.deploy(&site).await.unwrap(), 0, "nothing is new");
    site.write("index.html", "new home");
    assert_eq!(to.deploy(&site).await.unwrap(), 1);

    let platform = to.platform();
    assert_eq!(platform.online.len(), 3);
    let (metadata, modules) = &platform.online[2];
    assert!(modules.is_empty() && metadata["main_module"].is_null());
    let config = &metadata["assets"]["config"];
    assert_eq!(config["not_found_handling"], "404-page");
    assert_eq!(config["_headers"], "/*\n  X-Policy: served\n");
    assert_eq!(config["_redirects"], "/old /team/ 301\n/old/ /team/ 301\n");
    let files = platform.manifest.as_object().unwrap();
    assert!(files.contains_key("/about/index.html"));
    assert!(!files.keys().any(|path| path.starts_with("/_")));
}

#[tokio::test]
async fn films_and_large_files_go_to_the_bucket_and_a_worker_serves_them() {
    let site = Site::new(PAGES);
    of_size(&site, "media/tour.mp4", 20 * MIB + 5);
    of_size(&site, "media/plan.pdf", 26 * MIB);
    site.write("media/talk.mp3", "sound");
    site.write(
        "_headers",
        "/*\n  X-Policy: served\n/media/plan.pdf\n  Content-Disposition: attachment; filename=\"Plan.pdf\"\n",
    );
    let to = To::new(Platform::default(), true).await;
    to.deploy(&site).await.unwrap();
    {
        let mut platform = to.platform();
        let sizes: Vec<_> = platform
            .objects
            .iter()
            .map(|(k, n)| (k.as_str(), *n))
            .collect();
        let mib = MIB as usize;
        assert_eq!(
            sizes,
            [
                ("studio/media/plan.pdf", 26 * mib),
                ("studio/media/talk.mp3", 5),
                ("studio/media/tour.mp4", 20 * mib + 5)
            ]
        );
        assert_eq!(platform.types["studio/media/tour.mp4"], "video/mp4");
        assert_eq!(platform.log.last().unwrap(), "online", "after its films");
        let files = platform.manifest.as_object().unwrap();
        assert!(files.contains_key("/media/a.png") && !files.contains_key("/media/tour.mp4"));
        let (metadata, modules) = &platform.online[0];
        assert_eq!(metadata["main_module"], "worker.js");
        assert_eq!(metadata["bindings"][1]["bucket_name"], "films");
        assert_eq!(
            metadata["assets"]["config"]["run_worker_first"],
            json!(["/media/*.mp3", "/media/*.mp4", "/media/*.pdf"])
        );
        assert!(modules["worker.js"].contains("./files.js"));
        assert_eq!(
            modules["files.js"],
            "export const prefix = \"studio/\";\n\
             export const disposition = {\"media/plan.pdf\":\"attachment; filename=\\\"Plan.pdf\\\"\"};\n"
        );
        platform.log.clear();
    }
    site.remove("media/tour.mp4");
    to.deploy(&site).await.unwrap();
    let after = std::mem::take(&mut to.platform().log);
    assert_eq!(after, ["online", "delete studio/media/tour.mp4"]);
}

#[tokio::test]
async fn an_upload_that_outlives_its_token_goes_on() {
    let to = To::new(
        Platform {
            expires_after: Some(1),
            ..Platform::default()
        },
        false,
    )
    .await;
    to.deploy(&Site::new(PAGES)).await.unwrap();
    let platform = to.platform();
    assert_eq!((platform.session, platform.online.len()), (2, 1));
}

#[tokio::test]
async fn every_limit_is_named_before_something_is_sent() {
    let site = Site::new(PAGES);
    of_size(&site, "media/tour.mp4", 30 * MIB);
    let to = To::new(Platform::default(), false).await;
    let said = to.deploy(&site).await.unwrap_err().to_string();
    assert_eq!(
        said,
        "Cloudflare Workers takes files of up to 25 MiB, and media/tour.mp4 has 30 MiB. \
         Add an R2 bucket here for large files, or replace the file with a smaller one."
    );
    site.remove("media/tour.mp4");
    let long = format!("/*\n  Content-Security-Policy: {}\n", "x".repeat(2000));
    site.write("_headers", &long);
    let said = to.deploy(&site).await.unwrap_err().to_string();
    assert!(said.contains("2,000 characters"), "{said}");
    assert_eq!(to.platform().session, 0);

    let site = Site::new(PAGES);
    let to = To::new(
        Platform {
            refuse_session: true,
            ..Platform::default()
        },
        false,
    )
    .await;
    let said = to.deploy(&site).await.unwrap_err().to_string();
    assert!(
        said.contains("too many") && !said.contains("free plan"),
        "{said}"
    );
    for n in 0..20_001 {
        std::fs::write(site.0.path().join(format!("public/{n}.txt")), "").unwrap();
    }
    let said = to.deploy(&site).await.unwrap_err().to_string();
    assert!(
        said.contains("free plan") && said.contains("20,000 files"),
        "{said}"
    );
}

#[tokio::test]
async fn a_large_file_that_fails_leaves_nothing_behind_and_the_site_as_it_was() {
    let site = Site::new(PAGES);
    of_size(&site, "media/tour.mp4", 20 * MIB);
    let to = To::new(
        Platform {
            refuse_part: Some(2),
            ..Platform::default()
        },
        true,
    )
    .await;
    let said = to.deploy(&site).await.unwrap_err().to_string();
    assert!(said.contains("Check the access key"), "{said}");
    let platform = to.platform();
    assert!(platform.parts.is_empty() && platform.online.is_empty());
    assert_eq!(platform.log, ["give up studio/media/tour.mp4"]);
}
