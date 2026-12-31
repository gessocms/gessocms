//! Cloudflare Workers static assets: tell Cloudflare every file of the site,
//! send the ones it asks for, then put a version online that has them.
//!
//! An asset has 25 MiB at most. With a bucket, larger files and all films and
//! sounds go to R2 instead, and a small Worker serves them at the same address.
//! Without such files there is no Worker, and no request is counted as one.

use super::client::{
    content_type, problem, thousands, whole, Client, DeployError, Progress, Request,
};
use super::cloudflare::{accepted, redirects, result, API, HOSTS, MAX_FILE_BYTES, PAGES};
use super::s3;
use crate::ai::egress::{Dial, HttpReply, Resolve};
use crate::publish::archive::{SiteFile, Snapshot};
use crate::webhooks::crypto::hex;
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Per version on the paid plan. The free one takes fewer, see [`FREE_FILES`].
const MAX_FILES: usize = 100_000;
const FREE_FILES: usize = 20_000;
/// Characters in one line of `_headers`.
const MAX_HEADER_LINE: usize = 2000;
/// Behaviour of the platform on this day.
const COMPATIBLE: &str = "2026-01-01";
const WORKER: &str = include_str!("worker.js");
const MEDIA: &[&str] = &["video/", "audio/"];

pub(super) struct Target<'a> {
    pub token: &'a str,
    pub account: &'a str,
    pub script: &'a str,
    /// Where large files go.
    pub bucket: Option<s3::Target>,
}

pub(super) async fn deploy<R: Resolve, D: Dial>(
    client: &Client<R, D>,
    target: &Target<'_>,
    pool: &sqlx::SqlitePool,
    site: Snapshot,
    progress: &Progress,
) -> Result<(), DeployError> {
    let (mut assets, mut large) = site.split(|file| {
        target.bucket.is_some()
            && file.rel.starts_with("media/")
            && (file.len > MAX_FILE_BYTES
                || MEDIA.iter().any(|m| content_type(&file.rel).starts_with(m)))
    });
    assets.hash(PAGES).await?;
    if let Some(file) = assets.files.iter().find(|f| f.len > MAX_FILE_BYTES) {
        let more = match target.bucket {
            None => {
                " Add an R2 bucket here for large files, or replace the file with a smaller one."
            }
            Some(_) => "",
        };
        return Err(problem(format!(
            "Cloudflare Workers takes files of up to 25 MiB, and {} has {} MiB.{more}",
            file.rel,
            file.len.div_ceil(1024 * 1024)
        )));
    }
    let files: Vec<&SiteFile> = assets.files.iter().filter(|f| !is_config(f)).collect();
    if files.len() > MAX_FILES {
        return Err(problem(format!(
            "Cloudflare Workers takes {} files per site, and this site has {}.",
            thousands(MAX_FILES),
            thousands(files.len())
        )));
    }
    assets
        .hold(assets.files.iter().filter(|f| is_config(f)))
        .await?;
    let config = Config::read(&assets).await?;

    // The new pages may show a film from the first second on. What they do not
    // show any more goes after them.
    let bucket = match &target.bucket {
        Some(bucket) => Some(s3::upload(client, bucket, pool, &mut large, progress).await?),
        None => None,
    };
    let jwt = upload(client, target, &assets, progress).await?;
    let (kind, body) = version(&jwt, &config, target, &large)?;
    let auth = format!("Bearer {}", target.token);
    let request = Request {
        method: "PUT",
        url: &format!("{}/{}", scripts(target), target.script),
        headers: &[("Authorization", &auth), ("Content-Type", &kind)],
        body: &body,
    };
    accepted(client.send(HOSTS, &request).await?)?;
    if let Some(sent) = bucket {
        sent.tidy(client, pool).await?;
    }
    Ok(())
}

fn scripts(target: &Target<'_>) -> String {
    format!("{API}/accounts/{}/workers/scripts", target.account)
}

/// Files Cloudflare reads as settings; they come with the version.
fn is_config(file: &SiteFile) -> bool {
    matches!(file.rel.as_str(), "_redirects" | "_headers")
}

struct Config {
    headers: String,
    redirects: String,
}

impl Config {
    async fn read(site: &Snapshot) -> Result<Self, DeployError> {
        let mut texts: HashMap<&str, String> = HashMap::new();
        for file in site.files.iter().filter(|f| is_config(f)) {
            texts.insert(&file.rel, tokio::fs::read_to_string(&file.path).await?);
        }
        let headers = texts.remove("_headers").unwrap_or_default();
        if headers.lines().any(|line| line.len() > MAX_HEADER_LINE) {
            return Err(problem(
                "Your pages load things from more other services than fit in one rule on \
                 Cloudflare Workers, which takes 2,000 characters. Remove a service or an embed.",
            ));
        }
        Ok(Self {
            headers,
            redirects: redirects(&texts.remove("_redirects").unwrap_or_default()),
        })
    }

    /// `Content-Disposition` of the files at `large`, whose answers do not go
    /// through these rules.
    fn dispositions(&self, large: &Snapshot) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        let mut at = "";
        for line in self.headers.lines() {
            if !line.starts_with(' ') {
                at = line.trim_start_matches('/');
            } else if let Some(called) = line.trim().strip_prefix("Content-Disposition: ") {
                if large.files.iter().any(|f| f.rel == at) {
                    out.insert(at.to_owned(), called.to_owned());
                }
            }
        }
        out
    }
}

/// Send what Cloudflare lacks. The answer stands for all files of the site.
async fn upload<R: Resolve, D: Dial>(
    client: &Client<R, D>,
    target: &Target<'_>,
    site: &Snapshot,
    progress: &Progress,
) -> Result<String, DeployError> {
    let mut manifest = Map::new();
    let mut by_hash: HashMap<&str, &SiteFile> = HashMap::new();
    for file in &site.files {
        if !is_config(file) {
            let entry = json!({ "hash": file.hash, "size": file.len });
            manifest.insert(format!("/{}", file.rel), entry);
            by_hash.insert(&file.hash, file);
        }
    }
    let count = manifest.len();
    let manifest = json!({ "manifest": manifest }).to_string();
    // A token is good for an hour. A second session asks only for the rest.
    let mut again = true;
    loop {
        let session = begin(client, target, manifest.as_bytes(), count).await?;
        let Some(mut done) = token(&session) else {
            return Err(problem("Cloudflare did not give an upload token."));
        };
        let buckets: Vec<Vec<String>> =
            serde_json::from_value(session.get("buckets").cloned().unwrap_or(json!([])))
                .map_err(|_| problem("Cloudflare did not say which files it needs."))?;
        if buckets.is_empty() {
            return Ok(done);
        }
        let asked = buckets.iter().flatten();
        let asked = asked.filter_map(|hash| by_hash.get(hash.as_str()).copied());
        site.hold(asked).await?;
        progress.expect(buckets.iter().map(Vec::len).sum());
        let auth = format!("Bearer {done}");
        let mut expired = false;
        // One after the other: every bucket is held in memory while it is sent.
        for bucket in &buckets {
            let files: Vec<(&str, &SiteFile)> = bucket
                .iter()
                .filter_map(|hash| Some((hash.as_str(), *by_hash.get(hash.as_str())?)))
                .collect();
            let reply = send_files(client, target, &auth, &files).await?;
            if matches!(reply.status, 401 | 403) && again {
                expired = true;
                break;
            }
            if let Some(jwt) = token(&result(&accepted(reply)?)) {
                done = jwt;
            }
            progress.add(bucket.len());
        }
        if !expired {
            return Ok(done);
        }
        again = false;
    }
}

async fn begin<R: Resolve, D: Dial>(
    client: &Client<R, D>,
    target: &Target<'_>,
    manifest: &[u8],
    count: usize,
) -> Result<Value, DeployError> {
    let request = Request {
        method: "POST",
        url: &format!(
            "{}/{}/assets-upload-session",
            scripts(target),
            target.script
        ),
        headers: &[
            ("Authorization", &format!("Bearer {}", target.token)),
            ("Content-Type", "application/json"),
        ],
        body: manifest,
    };
    let reply = client.send(HOSTS, &request).await?;
    let refused = matches!(reply.status, 400 | 413);
    match accepted(reply) {
        Ok(reply) => Ok(result(&reply)),
        Err(e) if refused && count > FREE_FILES => Err(problem(format!(
            "{e} The free plan of Cloudflare Workers takes {} files per site, and this site has {}.",
            thousands(FREE_FILES),
            thousands(count)
        ))),
        Err(e) => Err(e),
    }
}

fn token(result: &Value) -> Option<String> {
    let jwt = result.get("jwt")?.as_str()?;
    (!jwt.is_empty() && jwt.bytes().all(|b| b.is_ascii_graphic())).then(|| jwt.to_owned())
}

async fn send_files<R: Resolve, D: Dial>(
    client: &Client<R, D>,
    target: &Target<'_>,
    auth: &str,
    files: &[(&str, &SiteFile)],
) -> Result<HttpReply, DeployError> {
    let boundary = boundary()?;
    let mut body = String::new();
    for (hash, file) in files {
        body.push_str(&format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{hash}\"; filename=\"{hash}\"\r\n\
             Content-Type: {}\r\n\r\n",
            content_type(&file.rel)
        ));
        STANDARD.encode_string(whole(file).await?, &mut body);
        body.push_str("\r\n");
    }
    body.push_str(&format!("--{boundary}--\r\n"));
    let url = format!(
        "{API}/accounts/{}/workers/assets/upload?base64=true",
        target.account
    );
    let request = Request {
        method: "POST",
        url: &url,
        headers: &[
            ("Authorization", auth),
            (
                "Content-Type",
                &format!("multipart/form-data; boundary={boundary}"),
            ),
        ],
        body: body.as_bytes(),
    };
    client.send(HOSTS, &request).await
}

fn boundary() -> Result<String, DeployError> {
    let mut raw = [0u8; 16];
    getrandom::fill(&mut raw).map_err(|_| problem("The server has no random numbers."))?;
    Ok(format!("gesso-{}", hex(&raw)))
}

/// The version that goes online: the files, the rules, and the Worker when
/// there is something in the bucket.
fn version(
    jwt: &str,
    config: &Config,
    target: &Target<'_>,
    large: &Snapshot,
) -> Result<(String, Vec<u8>), DeployError> {
    let mut assets = json!({
        "html_handling": "auto-trailing-slash",
        "not_found_handling": "404-page",
        "_headers": config.headers,
        "_redirects": config.redirects,
    });
    let mut metadata = json!({ "compatibility_date": COMPATIBLE });
    let mut modules = Vec::new();
    let bucket = target.bucket.as_ref().filter(|_| !large.files.is_empty());
    if let Some(bucket) = bucket {
        // Asked first for these, so that opening a film by itself finds it too.
        let kinds: BTreeSet<String> = large
            .files
            .iter()
            .filter_map(|f| Some(format!("/media/*.{}", f.rel.rsplit_once('.')?.1)))
            .collect();
        assets["run_worker_first"] = json!(kinds);
        metadata["main_module"] = json!("worker.js");
        metadata["bindings"] = json!([
            { "type": "assets", "name": "ASSETS" },
            { "type": "r2_bucket", "name": "FILES", "bucket_name": bucket.bucket },
        ]);
        let files = format!(
            "export const prefix = {};\nexport const disposition = {};\n",
            json!(format!("{}/", bucket.prefix.trim_matches('/'))),
            json!(config.dispositions(large)),
        );
        modules = vec![("worker.js", WORKER.to_owned()), ("files.js", files)];
    }
    metadata["assets"] = json!({ "jwt": jwt, "config": assets });
    let boundary = boundary()?;
    let mut body = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"metadata\"\r\n\
         Content-Type: application/json\r\n\r\n{metadata}\r\n"
    );
    for (name, text) in modules {
        body.push_str(&format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"; filename=\"{name}\"\r\n\
             Content-Type: application/javascript+module\r\n\r\n{text}\r\n"
        ));
    }
    body.push_str(&format!("--{boundary}--\r\n"));
    let kind = format!("multipart/form-data; boundary={boundary}");
    Ok((kind, body.into_bytes()))
}
