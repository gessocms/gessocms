//! Cloudflare Pages direct upload, the way Wrangler does it: ask which files
//! are missing, send only those, then create a deployment from a manifest.

use super::client::{
    accept, content_type, hash_files, lanes, problem, thousands, Client, DeployError, Progress,
    Queue, Request,
};
use super::http::{HostPolicy, CLOUDFLARE};
use crate::ai::egress::{Dial, HttpReply, Resolve};
use crate::publish::archive::{SiteFile, Snapshot};
use crate::webhooks::crypto::hex;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use tokio::sync::Mutex;

pub(super) const HOSTS: HostPolicy = HostPolicy::Pin(&[CLOUDFLARE]);
pub(super) const API: &str = "https://api.cloudflare.com/client/v4";
const DENIED: &str = "Check the token, the account and the name.";
/// Files per site, unless the project's upload token allows more.
const MAX_FILES: usize = 20_000;
pub(super) const MAX_FILE_BYTES: u64 = 25 * 1024 * 1024;
/// Most file bytes and files in one upload. Base64 adds a third.
const BATCH_BYTES: u64 = 8 * 1024 * 1024;
const BATCH_FILES: usize = 1000;
/// Rules Cloudflare reads from `_redirects`; it ignores the rest, and the HTML
/// page at each old address still works.
pub(super) const MAX_REDIRECTS: usize = 2000;

pub(super) struct Target<'a> {
    pub token: &'a str,
    pub account: &'a str,
    pub project: &'a str,
}

/// First 32 hex chars of BLAKE3(base64(bytes) + extension).
/// `extension` is without a leading dot (Wrangler `extname(path).substring(1)`).
pub(super) fn pages_hash(rel: &str, file: &mut dyn Read) -> io::Result<String> {
    /// Divisible by three, so the pieces join into one base64 text.
    const PIECE: usize = 48 * 1024;
    let ext = Path::new(rel)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");
    let mut hasher = blake3::Hasher::new();
    let mut piece = Vec::with_capacity(PIECE);
    let mut text = String::new();
    loop {
        piece.clear();
        text.clear();
        let n = Read::take(&mut *file, PIECE as u64).read_to_end(&mut piece)?;
        STANDARD.encode_string(&piece, &mut text);
        hasher.update(text.as_bytes());
        if n < PIECE {
            break;
        }
    }
    hasher.update(ext.as_bytes());
    Ok(hex(&hasher.finalize().as_bytes()[..16]))
}

/// The upload token, renewed when it expires during a long upload.
struct Uploads<'a, R, D> {
    client: &'a Client<R, D>,
    auth: &'a str,
    token_url: String,
    jwt: Mutex<String>,
}

impl<R: Resolve, D: Dial> Uploads<'_, R, D> {
    async fn renew(&self, used: &str) -> Result<(), DeployError> {
        let mut jwt = self.jwt.lock().await;
        // Another upload may have renewed it already.
        if *jwt == used {
            let request = Request {
                method: "GET",
                url: &self.token_url,
                headers: &[("Authorization", self.auth)],
                body: b"",
            };
            let reply = accepted(self.client.send(HOSTS, &request).await?)?;
            *jwt = result(&reply)
                .get("jwt")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_graphic()))
                .ok_or_else(|| problem("Cloudflare did not give an upload token."))?
                .to_owned();
        }
        Ok(())
    }

    async fn post(&self, path: &str, body: &[u8]) -> Result<Value, DeployError> {
        let url = format!("{API}/pages/assets/{path}");
        let mut renewed = false;
        loop {
            let jwt = self.jwt.lock().await.clone();
            let auth = format!("Bearer {jwt}");
            let request = Request {
                method: "POST",
                url: &url,
                headers: &[
                    ("Authorization", &auth),
                    ("Content-Type", "application/json"),
                ],
                body,
            };
            let reply = self.client.send(HOSTS, &request).await?;
            if matches!(reply.status, 401 | 403) && !renewed {
                self.renew(&jwt).await?;
                renewed = true;
                continue;
            }
            return Ok(result(&accepted(reply)?));
        }
    }
}

pub(super) async fn deploy<R: Resolve, D: Dial>(
    client: &Client<R, D>,
    target: &Target<'_>,
    site: &Snapshot,
    progress: &Progress,
) -> Result<(), DeployError> {
    let auth = format!("Bearer {}", target.token);
    let project = format!(
        "{API}/accounts/{}/pages/projects/{}",
        target.account, target.project
    );
    if let Some(file) = site.files.iter().find(|f| f.len > MAX_FILE_BYTES) {
        return Err(problem(format!(
            "Cloudflare Pages takes files of up to 25 MiB, and {} has {} MiB.",
            file.rel,
            file.len.div_ceil(1024 * 1024)
        )));
    }
    let hashes = hash_files(site, pages_hash).await?;
    let assets: Vec<(&SiteFile, &String)> = site
        .files
        .iter()
        .zip(&hashes)
        .filter(|(f, _)| !is_config(&f.rel))
        .collect();

    let uploads = Uploads {
        client,
        auth: &auth,
        token_url: format!("{project}/upload-token"),
        jwt: Mutex::default(),
    };
    uploads.renew("").await?;
    let limit = file_limit(&uploads.jwt.lock().await);
    if assets.len() > limit {
        return Err(problem(format!(
            "Your Cloudflare plan takes {} files per site, and this site has {}.",
            thousands(limit),
            thousands(assets.len())
        )));
    }

    let all: HashSet<&String> = assets.iter().map(|(_, hash)| *hash).collect();
    let all = serde_json::to_vec(&json!({ "hashes": all })).map_err(io::Error::from)?;
    let mut missing: HashSet<String> =
        serde_json::from_value(uploads.post("check-missing", &all).await?)
            .map_err(|_| problem("Cloudflare did not say which files it needs."))?;
    // Taking hashes out as they are found sends identical files only once.
    let new: Vec<(&SiteFile, &String)> = assets
        .iter()
        .copied()
        .filter(|(_, hash)| missing.remove(*hash))
        .collect();
    progress.expect(new.len());
    // Two at a time: every batch is held in memory while it is sent.
    let batches = batches(&new);
    let queue = Queue::new(&batches);
    lanes(2, || async {
        while let Some(batch) = queue.next() {
            let files: Vec<(PathBuf, String, String)> = batch
                .iter()
                .map(|(f, hash)| (f.path.clone(), f.rel.clone(), (*hash).clone()))
                .collect();
            let body = tokio::task::spawn_blocking(move || upload_body(&files))
                .await
                .map_err(io::Error::other)??;
            uploads.post("upload", &body).await?;
            progress.add(batch.len());
        }
        Ok(())
    })
    .await?;
    // Keeps files alive between deploys. This one is complete without it.
    if let Err(e) = uploads.post("upsert-hashes", &all).await {
        tracing::warn!(error = %e, "Cloudflare did not record the uploaded files");
    }

    let manifest: Map<String, Value> = assets
        .iter()
        .map(|(f, hash)| (format!("/{}", f.rel), json!(hash)))
        .collect();
    let mut parts = vec![("manifest", Value::Object(manifest).to_string())];
    for file in site.files.iter().filter(|f| is_config(&f.rel)) {
        let bytes = client.read(file).await?.bytes;
        let text = String::from_utf8_lossy(&bytes);
        parts.push(match file.rel.as_str() {
            "_redirects" => ("_redirects", redirects(&text)),
            _ => ("_headers", text.into_owned()),
        });
    }
    let (kind, body) = form(&parts)?;
    let request = Request {
        method: "POST",
        url: &format!("{project}/deployments"),
        headers: &[("Authorization", &auth), ("Content-Type", &kind)],
        body: &body,
    };
    accepted(client.send(HOSTS, &request).await?)?;
    Ok(())
}

/// Files Cloudflare reads as settings instead of serving them. It applies
/// them only when they come with the deployment, not as assets.
fn is_config(rel: &str) -> bool {
    matches!(rel, "_redirects" | "_headers")
}

/// Cloudflare always redirects, even over a file, and does not know the `!`
/// that other hosts need for that.
pub(super) fn redirects(rules: &str) -> String {
    let mut out = String::new();
    for line in rules.lines().take(MAX_REDIRECTS) {
        out.push_str(line.trim_end_matches('!'));
        out.push('\n');
    }
    out
}

/// The project's file limit, which its upload token carries.
fn file_limit(jwt: &str) -> usize {
    jwt.split('.')
        .nth(1)
        .and_then(|claims| URL_SAFE_NO_PAD.decode(claims.trim_end_matches('=')).ok())
        .and_then(|claims| serde_json::from_slice::<Value>(&claims).ok())
        .and_then(|claims| claims.get("max_file_count_allowed")?.as_u64())
        .and_then(|n| usize::try_from(n).ok())
        .filter(|n| *n > 0)
        .unwrap_or(MAX_FILES)
}

fn batches<'a>(files: &[(&'a SiteFile, &'a String)]) -> Vec<Vec<(&'a SiteFile, &'a String)>> {
    let mut out: Vec<Vec<_>> = Vec::new();
    let mut bytes = 0;
    for &(file, hash) in files {
        match out.last_mut() {
            Some(batch) if batch.len() < BATCH_FILES && bytes + file.len <= BATCH_BYTES => {
                batch.push((file, hash));
                bytes += file.len;
            }
            _ => {
                out.push(vec![(file, hash)]);
                bytes = file.len;
            }
        }
    }
    out
}

/// Written by hand: a JSON value of the whole batch would hold it twice.
fn upload_body(files: &[(PathBuf, String, String)]) -> io::Result<Vec<u8>> {
    let mut body = String::from("[");
    for (i, (path, rel, hash)) in files.iter().enumerate() {
        if i > 0 {
            body.push(',');
        }
        let kind = content_type(rel);
        body.push_str(&format!(
            r#"{{"key":"{hash}","metadata":{{"contentType":"{kind}"}},"base64":true,"value":""#
        ));
        STANDARD.encode_string(std::fs::read(path)?, &mut body);
        body.push_str("\"}");
    }
    body.push(']');
    Ok(body.into_bytes())
}

fn form(parts: &[(&str, String)]) -> Result<(String, Vec<u8>), DeployError> {
    let mut raw = [0u8; 16];
    getrandom::fill(&mut raw).map_err(|_| problem("The server has no random numbers."))?;
    let boundary = format!("gesso-{}", hex(&raw));
    let mut body = String::new();
    for (name, text) in parts {
        let file = match *name {
            "manifest" => String::new(),
            name => format!("; filename=\"{name}\"\r\nContent-Type: text/plain"),
        };
        body.push_str(&format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"{file}\r\n\r\n{text}\r\n"
        ));
    }
    body.push_str(&format!("--{boundary}--\r\n"));
    Ok((
        format!("multipart/form-data; boundary={boundary}"),
        body.into_bytes(),
    ))
}

/// Cloudflare can also refuse with status 200 and `"success": false`.
pub(super) fn accepted(mut reply: HttpReply) -> Result<HttpReply, DeployError> {
    let refused = serde_json::from_slice::<Value>(&reply.body)
        .is_ok_and(|v| v.get("success") == Some(&Value::Bool(false)));
    if refused && (200..300).contains(&reply.status) {
        reply.status = 400;
    }
    accept("Cloudflare", DENIED, reply)
}

pub(super) fn result(reply: &HttpReply) -> Value {
    serde_json::from_slice::<Value>(&reply.body)
        .ok()
        .and_then(|mut v| v.get_mut("result").map(Value::take))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_match_the_whole_file_formula() {
        let whole = |bytes: &[u8], ext: &str| {
            let mut h = blake3::Hasher::new();
            h.update(STANDARD.encode(bytes).as_bytes());
            h.update(ext.as_bytes());
            hex(&h.finalize().as_bytes()[..16])
        };
        for len in [0, 1, 13, 48 * 1024, 48 * 1024 + 1, 200_000] {
            let bytes: Vec<u8> = (0..len).map(|i: usize| (i % 251) as u8).collect();
            let hash = pages_hash("dir/a.html", &mut bytes.as_slice()).unwrap();
            assert_eq!(hash, whole(&bytes, "html"), "{len}");
            assert_eq!(hash.len(), 32);
        }
    }

    #[test]
    fn redirect_rules_lose_the_force_mark_and_stay_within_the_limit() {
        assert_eq!(
            redirects("/a /b/ 301!\n/ /c/ 302!\n"),
            "/a /b/ 301\n/ /c/ 302\n"
        );
        let many = "/a /b/ 301!\n".repeat(3000);
        assert_eq!(redirects(&many).lines().count(), MAX_REDIRECTS);
    }

    #[test]
    fn the_upload_token_carries_the_file_limit() {
        let claims = URL_SAFE_NO_PAD.encode(br#"{"max_file_count_allowed":100000}"#);
        assert_eq!(file_limit(&format!("h.{claims}.s")), 100_000);
        assert_eq!(file_limit("not a token"), MAX_FILES);
    }
}
