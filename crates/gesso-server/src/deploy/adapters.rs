//! Runs one deploy: opens the stored credentials, freezes the site and hands
//! both to the adapter.

use super::client::{accept, problem, Client, DeployError, Progress, Request};
use super::crypto;
use super::http::HostPolicy;
use super::{cloudflare, netlify, s3, workers};
use crate::http::AppState;
use crate::publish::{archive, PublishError};
use crate::secretbox::Purpose;
use crate::webhooks::address;
use serde_json::{json, Value};

fn secret_problem() -> DeployError {
    problem("The saved credentials could not be opened. Enter them again and save.")
}

pub(super) async fn run(
    state: &AppState,
    kind: &str,
    progress: &Progress,
) -> Result<(), DeployError> {
    let row = gesso_db::deploy::get(&state.pool, kind)
        .await
        .map_err(|e| DeployError::Site(e.to_string()))?
        .ok_or_else(|| problem("This deploy target is not set up."))?;
    let cfg: Value = serde_json::from_str(&row.config).unwrap_or(json!({}));
    let secret = open_secret(state, kind, &row)?;
    let client = Client::new(state.webhook_test_allow_loopback);
    if !crate::site::has_published_site(&state.public_dir) {
        return Err(problem("Publish a page before deploying."));
    }
    if kind == "webhook" {
        return webhook(state, &client, &cfg, secret.as_deref()).await;
    }
    let secret = secret
        .filter(|s| !s.bytes().any(|b| b == b'\r' || b == b'\n'))
        .ok_or_else(secret_problem)?;
    // Older targets keep sending pages without the script for page views.
    let counted = kind == "workers";
    let site = archive::snapshot(&state.public_dir, &state.config.origin, counted)
        .await
        .map_err(|e| match e {
            PublishError::Busy(_) => problem("The site is being published. Try again in a moment."),
            e => DeployError::Site(e.to_string()),
        })?;
    match kind {
        "cloudflare" => {
            let target = cloudflare::Target {
                token: &secret,
                account: name(&cfg, "accountId", "The Cloudflare account id is missing.")?,
                project: name(&cfg, "project", "The Cloudflare project is missing.")
                    .or_else(|missing| name(&cfg, "script", "").map_err(|_| missing))?,
            };
            cloudflare::deploy(&client, &target, &site, progress).await
        }
        "netlify" => {
            let target = netlify::Target {
                token: &secret,
                site_id: name(&cfg, "siteId", "The Netlify site id is missing.")?,
            };
            netlify::deploy(&client, &target, &site, progress).await
        }
        "workers" => {
            let keys: Value = serde_json::from_str(&secret).map_err(|_| secret_problem())?;
            let key = |name| field(&keys, name).ok_or_else(secret_problem);
            let account = name(&cfg, "accountId", "The Cloudflare account id is missing.")?;
            let script = name(&cfg, "script", "The name of the Worker is missing.")?;
            let bucket = match field(&cfg, "bucket") {
                None => None,
                Some(_) => Some(s3::Target {
                    endpoint: format!("https://{account}.r2.cloudflarestorage.com"),
                    bucket: name(&cfg, "bucket", "The R2 bucket is missing.")?.to_owned(),
                    region: "auto".to_owned(),
                    // Other sites may have their files in the same bucket.
                    prefix: script.to_owned(),
                    access_key: key("accessKey")?.to_owned(),
                    secret_key: key("secretKey")?.to_owned(),
                }),
            };
            let target = workers::Target {
                token: key("token")?,
                account,
                script,
                bucket,
            };
            workers::deploy(&client, &target, &state.pool, site, progress).await
        }
        "s3" => {
            let keys: Value = serde_json::from_str(&secret).map_err(|_| secret_problem())?;
            let key = |name| field(&keys, name).ok_or_else(secret_problem);
            let target = s3::Target {
                endpoint: field(&cfg, "endpoint")
                    .ok_or_else(|| problem("The S3 endpoint is missing."))?
                    .to_owned(),
                bucket: name(&cfg, "bucket", "The S3 bucket is missing.")?.to_owned(),
                region: field(&cfg, "region").unwrap_or("auto").to_owned(),
                prefix: field(&cfg, "prefix").unwrap_or("").to_owned(),
                access_key: key("accessKey")?.to_owned(),
                secret_key: key("secretKey")?.to_owned(),
            };
            s3::validate_endpoint(&target.endpoint, client.allow_loopback)?;
            s3::deploy(&client, &target, &state.pool, &site, progress).await
        }
        _ => Err(problem("This deploy target is not known.")),
    }
}

fn server_key(state: &AppState) -> Result<&str, DeployError> {
    let secret = state.secret.as_ref().and_then(|s| s.expose());
    secret.filter(|s| s.len() >= 16).ok_or_else(secret_problem)
}

pub(super) fn open_secret(
    state: &AppState,
    kind: &str,
    row: &gesso_db::deploy::Target,
) -> Result<Option<String>, DeployError> {
    match (&row.nonce, &row.ciphertext) {
        (None, None) => Ok(None),
        (Some(nonce), Some(ct)) => {
            let server = server_key(state)?;
            let sealed =
                crypto::Sealed::from_stored(nonce, ct.clone()).map_err(|_| secret_problem())?;
            Ok(Some(
                crypto::open(server, kind, &sealed).map_err(|_| secret_problem())?,
            ))
        }
        _ => Err(secret_problem()),
    }
}

async fn webhook(
    state: &AppState,
    client: &Client,
    cfg: &Value,
    token: Option<&str>,
) -> Result<(), DeployError> {
    let sealed = field(cfg, "address").ok_or_else(|| problem("The webhook URL is missing."))?;
    let url = address::open(server_key(state)?, Purpose::Deploy, "webhook", sealed)
        .map_err(|_| problem("The saved address could not be opened. Enter it again and save."))?;
    let auth = token
        .filter(|t| !t.is_empty())
        .map(|t| format!("Bearer {t}"));
    let mut headers: Vec<(&str, &str)> = vec![("Content-Type", "application/json")];
    if let Some(auth) = auth.as_deref() {
        headers.push(("Authorization", auth));
    }
    let request = Request {
        method: "POST",
        url: &url,
        headers: &headers,
        body: br#"{"event":"gesso.publish","source":"gesso"}"#,
    };
    // Sent once: the receiver may start a build for every request.
    let reply = client.send_once(HostPolicy::Open, &request).await?;
    accept("The webhook", "Check the URL and the token.", reply)?;
    Ok(())
}

fn field<'a>(cfg: &'a Value, key: &str) -> Option<&'a str> {
    cfg.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// A field that becomes part of a request path.
fn name<'a>(cfg: &'a Value, key: &str, missing: &str) -> Result<&'a str, DeployError> {
    field(cfg, key)
        .filter(|s| super::ident(s, 128))
        .ok_or_else(|| problem(missing))
}
