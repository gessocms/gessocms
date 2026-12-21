//! Cloudflare Pages, Netlify zip, S3/R2, and deploy-webhook adapters.

use super::crypto;
use super::http::{self, HostPolicy, HttpError};
use super::s3;
use crate::http::AppState;
use crate::site;
use crate::webhooks::crypto::hex;
use serde_json::{json, Value};
use std::path::Path;

const CLOUDFLARE: &[&str] = &["api.cloudflare.com"];
const NETLIFY: &[&str] = &["api.netlify.com"];

#[derive(Debug)]
pub enum DeployError {
    Config(&'static str),
    Secret,
    Zip,
    Http(HttpError),
    S3(s3::S3Error),
    Status(u16),
    Remote(&'static str),
}

impl std::fmt::Display for DeployError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Config(msg) => f.write_str(msg),
            Self::Secret => f.write_str("deploy credentials are missing or could not be opened"),
            Self::Zip => f.write_str("could not pack the published site"),
            Self::Http(e) => write!(f, "{e}"),
            Self::S3(e) => write!(f, "{e}"),
            Self::Status(code) => write!(f, "deploy host returned {code}"),
            Self::Remote(msg) => f.write_str(msg),
        }
    }
}

impl From<HttpError> for DeployError {
    fn from(e: HttpError) -> Self {
        match e {
            HttpError::Status(code) => Self::Status(code),
            other => Self::Http(other),
        }
    }
}

impl From<s3::S3Error> for DeployError {
    fn from(e: s3::S3Error) -> Self {
        Self::S3(e)
    }
}

pub async fn run(state: &AppState, kind: &str) -> Result<String, DeployError> {
    let row = gesso_db::deploy::get(&state.pool, kind)
        .await
        .map_err(|_| DeployError::Config("deploy target is not configured"))?
        .ok_or(DeployError::Config("deploy target is not configured"))?;
    let cfg: Value = serde_json::from_str(&row.config).unwrap_or(json!({}));
    let secret = open_secret(state, kind, &row)?;
    let allow = state.webhook_test_allow_loopback;
    let root = state.public_dir.clone();
    if !site::has_published_site(&root) {
        return Err(DeployError::Config("publish a page before deploying"));
    }
    match kind {
        "cloudflare" => cloudflare(&cfg, &secret, &root, allow).await,
        "netlify" => netlify(&cfg, &secret, &root, allow).await,
        "s3" => s3_put(&cfg, &secret, &root, allow).await,
        "webhook" => webhook(&cfg, secret.as_deref(), allow).await,
        _ => Err(DeployError::Config("unknown adapter")),
    }
}

fn open_secret(
    state: &AppState,
    kind: &str,
    row: &gesso_db::deploy::Target,
) -> Result<Option<String>, DeployError> {
    match (&row.nonce, &row.ciphertext) {
        (None, None) => Ok(None),
        (Some(nonce), Some(ct)) => {
            let server = state
                .secret
                .as_ref()
                .and_then(|s| s.expose())
                .filter(|s| s.len() >= 16)
                .ok_or(DeployError::Secret)?;
            let sealed =
                crypto::Sealed::from_stored(nonce, ct.clone()).map_err(|_| DeployError::Secret)?;
            Ok(Some(
                crypto::open(server, kind, &sealed).map_err(|_| DeployError::Secret)?,
            ))
        }
        _ => Err(DeployError::Secret),
    }
}

async fn cloudflare(
    cfg: &Value,
    secret: &Option<String>,
    root: &Path,
    allow: bool,
) -> Result<String, DeployError> {
    let token = secret.as_deref().ok_or(DeployError::Secret)?;
    let account = field(cfg, "accountId").ok_or(DeployError::Config("account id is required"))?;
    let project = field(cfg, "project")
        .or_else(|| field(cfg, "script"))
        .ok_or(DeployError::Config("project or script is required"))?;
    let zip = zip_bytes(root)?;
    let (content_type, body) = multipart_zip(&zip)?;
    let url = format!(
        "https://api.cloudflare.com/client/v4/accounts/{account}/pages/projects/{project}/deployments"
    );
    let auth = format!("Bearer {token}");
    let reply = http::send(
        &url,
        "POST",
        &[("Authorization", &auth), ("Content-Type", &content_type)],
        &body,
        HostPolicy::Pin(CLOUDFLARE),
        allow,
    )
    .await?;
    accept_json(reply.status, &reply.body, true)
}

async fn netlify(
    cfg: &Value,
    secret: &Option<String>,
    root: &Path,
    allow: bool,
) -> Result<String, DeployError> {
    let token = secret.as_deref().ok_or(DeployError::Secret)?;
    let site_id = field(cfg, "siteId").ok_or(DeployError::Config("site id is required"))?;
    let zip = zip_bytes(root)?;
    let url = format!("https://api.netlify.com/api/v1/sites/{site_id}/deploys");
    let auth = format!("Bearer {token}");
    let reply = http::send(
        &url,
        "POST",
        &[
            ("Authorization", &auth),
            ("Content-Type", "application/zip"),
        ],
        &zip,
        HostPolicy::Pin(NETLIFY),
        allow,
    )
    .await?;
    accept_json(reply.status, &reply.body, false)
}

async fn s3_put(
    cfg: &Value,
    secret: &Option<String>,
    root: &Path,
    allow: bool,
) -> Result<String, DeployError> {
    let blob = secret.as_deref().ok_or(DeployError::Secret)?;
    let keys: Value = serde_json::from_str(blob).map_err(|_| DeployError::Secret)?;
    let access = keys
        .get("accessKey")
        .and_then(Value::as_str)
        .ok_or(DeployError::Secret)?;
    let secret_key = keys
        .get("secretKey")
        .and_then(Value::as_str)
        .ok_or(DeployError::Secret)?;
    let endpoint = field(cfg, "endpoint").ok_or(DeployError::Config("endpoint is required"))?;
    s3::validate_endpoint(endpoint, allow)
        .map_err(|_| DeployError::Config("endpoint is not allowed"))?;
    let bucket = field(cfg, "bucket").ok_or(DeployError::Config("bucket is required"))?;
    let region = field(cfg, "region").unwrap_or("auto");
    let prefix = field(cfg, "prefix").unwrap_or("");
    let n = s3::put_tree(
        &s3::Target {
            endpoint: endpoint.to_owned(),
            bucket: bucket.to_owned(),
            region: region.to_owned(),
            prefix: prefix.to_owned(),
            access_key: access.to_owned(),
            secret_key: secret_key.to_owned(),
        },
        root,
        allow,
    )
    .await?;
    Ok(format!("uploaded {n} files"))
}

async fn webhook(cfg: &Value, token: Option<&str>, allow: bool) -> Result<String, DeployError> {
    let url = field(cfg, "url").ok_or(DeployError::Config("webhook URL is required"))?;
    let body = br#"{"event":"gesso.publish","source":"gesso"}"#;
    let auth = token
        .filter(|t| !t.is_empty())
        .map(|t| format!("Bearer {t}"));
    let mut headers: Vec<(&str, &str)> = vec![("Content-Type", "application/json")];
    if let Some(auth) = auth.as_deref() {
        headers.push(("Authorization", auth));
    }
    let reply = http::send(url, "POST", &headers, body, HostPolicy::Open, allow).await?;
    if (200..300).contains(&reply.status) {
        Ok("webhook accepted".into())
    } else {
        Err(DeployError::Status(reply.status))
    }
}

fn field<'a>(cfg: &'a Value, key: &str) -> Option<&'a str> {
    cfg.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn zip_bytes(root: &Path) -> Result<Vec<u8>, DeployError> {
    site::zip_dir(root).map_err(|_| DeployError::Zip)
}

fn multipart_zip(zip: &[u8]) -> Result<(String, Vec<u8>), DeployError> {
    let mut raw = [0u8; 12];
    getrandom::fill(&mut raw).map_err(|_| DeployError::Zip)?;
    let boundary = format!("Gesso{}", hex(&raw));
    if boundary.bytes().any(|b| b == b'\r' || b == b'\n') {
        return Err(DeployError::Zip);
    }
    let mut body = Vec::with_capacity(zip.len() + 256);
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"site.zip\"\r\nContent-Type: application/zip\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(zip);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    Ok((format!("multipart/form-data; boundary={boundary}"), body))
}

fn accept_json(status: u16, body: &[u8], cloudflare: bool) -> Result<String, DeployError> {
    if !(200..300).contains(&status) {
        return Err(DeployError::Status(status));
    }
    if cloudflare {
        let v: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
        if v.get("success") == Some(&Value::Bool(false)) {
            return Err(DeployError::Remote("cloudflare rejected the deployment"));
        }
    }
    Ok("deployed".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multipart_is_framed() {
        let (ct, body) = multipart_zip(b"PK\x03\x04").unwrap();
        assert!(ct.starts_with("multipart/form-data; boundary=Gesso"));
        assert!(body.windows(4).any(|w| w == b"PK\x03\x04"));
        assert!(body.ends_with(b"--\r\n"));
    }
}
