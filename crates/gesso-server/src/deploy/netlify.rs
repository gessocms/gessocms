//! Netlify file-digest deploy: send the SHA-1 of every file, upload the ones
//! Netlify asks for, and wait until the new version is live.

use super::client::{
    accept, lanes, problem, thousands, Client, DeployError, Progress, Queue, Request,
};
use super::http::{HostPolicy, NETLIFY};
use crate::ai::egress::{Dial, Resolve};
use crate::publish::archive::{SiteFile, Snapshot};
use crate::publish::known::Method;
use crate::webhooks::crypto::hex;
use serde_json::{json, Map, Value};
use sha1::{Digest, Sha1};
use std::collections::{HashMap, HashSet};
use std::io::{self, Read};
use std::time::{Duration, Instant};

const HOSTS: HostPolicy = HostPolicy::Pin(&[NETLIFY]);
const API: &str = "https://api.netlify.com/api/v1";
const DENIED: &str = "Check the token and the site id.";
/// Files Netlify takes in one folder.
const MAX_FOLDER: usize = 54_000;
/// How long Netlify may take to prepare a deploy, and to put it live.
const PATIENCE: Duration = Duration::from_secs(15 * 60);

pub(super) struct Target<'a> {
    pub token: &'a str,
    pub site_id: &'a str,
}

const DIGEST: Method = Method {
    name: "sha1",
    of: sha1,
};

fn sha1(_: &str, file: &mut dyn Read) -> io::Result<String> {
    let mut hasher = Sha1::new();
    let mut piece = [0u8; 16 * 1024];
    loop {
        match file.read(&mut piece)? {
            0 => return Ok(hex(&hasher.finalize())),
            n => hasher.update(&piece[..n]),
        }
    }
}

pub(super) async fn deploy<R: Resolve, D: Dial>(
    client: &Client<R, D>,
    target: &Target<'_>,
    site: &mut Snapshot,
    progress: &Progress,
) -> Result<(), DeployError> {
    let mut folders: HashMap<&str, usize> = HashMap::new();
    for file in &site.files {
        *folders
            .entry(file.rel.rsplit_once('/').map_or("", |(folder, _)| folder))
            .or_default() += 1;
    }
    if let Some((folder, n)) = folders.into_iter().find(|(_, n)| *n > MAX_FOLDER) {
        return Err(problem(format!(
            "Netlify takes {} files per folder, and /{folder} has {}.",
            thousands(MAX_FOLDER),
            thousands(n)
        )));
    }
    site.hash(DIGEST).await?;
    let digest: Map<String, Value> = site
        .files
        .iter()
        .map(|f| (format!("/{}", f.rel), json!(f.hash)))
        .collect();

    let api = Api {
        client,
        auth: format!("Bearer {}", target.token),
    };
    // Without `async`, Netlify gives up on sites with many files.
    let body = json!({ "files": digest, "async": true }).to_string();
    let url = format!("{API}/sites/{}/deploys", target.site_id);
    let mut deploy = api
        .call("POST", &url, "application/json", body.as_bytes())
        .await?;
    let id = deploy
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| {
            !id.is_empty()
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        })
        .ok_or_else(|| problem("Netlify did not accept the deploy."))?
        .to_owned();
    let url = format!("{API}/deploys/{id}");
    deploy = api
        .wait(
            &url,
            deploy,
            &["prepared", "uploading", "uploaded", "ready"],
        )
        .await?;

    let required: HashSet<&str> = deploy
        .get("required")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let new: Vec<&SiteFile> = site
        .files
        .iter()
        .filter(|f| required.contains(f.hash.as_str()))
        .collect();
    site.hold(new.iter().copied()).await?;
    progress.expect(new.len());
    let queue = Queue::new(&new);
    lanes(6, || async {
        while let Some(file) = queue.next() {
            let url = format!("{url}/files/{}", file.rel);
            api.call(
                "PUT",
                &url,
                "application/octet-stream",
                &client.read(file).await?.bytes,
            )
            .await?;
            progress.add(1);
        }
        Ok(())
    })
    .await?;
    let sent = api.get(&url).await?;
    api.wait(&url, sent, &["ready"]).await?;
    Ok(())
}

struct Api<'a, R, D> {
    client: &'a Client<R, D>,
    auth: String,
}

impl<R: Resolve, D: Dial> Api<'_, R, D> {
    async fn call(
        &self,
        method: &str,
        url: &str,
        kind: &str,
        body: &[u8],
    ) -> Result<Value, DeployError> {
        let request = Request {
            method,
            url,
            headers: &[("Authorization", &self.auth), ("Content-Type", kind)],
            body,
        };
        let reply = accept("Netlify", DENIED, self.client.send(HOSTS, &request).await?)?;
        Ok(serde_json::from_slice(&reply.body).unwrap_or_default())
    }

    async fn get(&self, url: &str) -> Result<Value, DeployError> {
        self.call("GET", url, "application/json", b"").await
    }

    /// Ask again until the deploy is in one of `states`.
    async fn wait(
        &self,
        url: &str,
        mut deploy: Value,
        states: &[&str],
    ) -> Result<Value, DeployError> {
        let deadline = Instant::now() + PATIENCE;
        loop {
            let state = deploy.get("state").and_then(Value::as_str).unwrap_or("");
            if states.contains(&state) {
                return Ok(deploy);
            }
            if state == "error" || state == "rejected" {
                let why: String = deploy
                    .get("error_message")
                    .and_then(Value::as_str)
                    .unwrap_or("no reason given")
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(160)
                    .collect();
                return Err(problem(format!(
                    "Netlify could not finish the deploy: {why}"
                )));
            }
            if Instant::now() > deadline {
                return Err(problem(
                    "Netlify is still working on this deploy. Check it in the Netlify dashboard.",
                ));
            }
            tokio::time::sleep(self.client.pause).await;
            deploy = self.get(url).await?;
        }
    }
}
