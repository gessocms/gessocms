//! Cloudflare Pages, Netlify zip, S3/R2, and deploy-webhook adapters.

use super::crypto;
use super::http::{self, HostPolicy, HttpError};
use super::s3;
use crate::ai::egress::{Dial, Resolve, SystemResolver};
use crate::http::AppState;
use crate::site;
use crate::webhooks::crypto::hex;
use base64::Engine;
use serde_json::{json, Value};
use std::collections::HashSet;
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
        "cloudflare" => {
            cloudflare_with(
                &cfg,
                &secret,
                &root,
                allow,
                &SystemResolver,
                &http::DeployDial,
            )
            .await
        }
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

struct Asset {
    file: site::SiteFile,
    hash: String,
}

/// What a Pages deployment is made from.
struct Pages {
    assets: Vec<Asset>,
    manifest: Value,
    /// `_headers` and `_redirects`. Pages applies them only when they come
    /// with the deployment; as assets they would be plain files.
    rules: Vec<(String, Vec<u8>)>,
}

/// First 32 hex chars of BLAKE3(base64(bytes) + extension).
/// `extension` is without a leading dot (Wrangler `extname(path).substring(1)`).
pub(crate) fn pages_hash(bytes: &[u8], rel: &str) -> String {
    let ext = Path::new(rel)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");
    let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
    let mut hasher = blake3::Hasher::new();
    hasher.update(b64.as_bytes());
    hasher.update(ext.as_bytes());
    hex(&hasher.finalize().as_bytes()[..16])
}

fn pages(root: &Path) -> Result<Pages, DeployError> {
    let files = site::list_site_files(root).map_err(|_| DeployError::Zip)?;
    let mut assets = Vec::new();
    let mut manifest = serde_json::Map::new();
    let mut rules = Vec::new();
    for file in files {
        let bytes = file.read().map_err(|_| DeployError::Zip)?;
        if matches!(file.rel.as_str(), "_headers" | "_redirects") {
            rules.push((file.rel, bytes));
            continue;
        }
        let hash = pages_hash(&bytes, &file.rel);
        let url = format!("/{}", file.rel.trim_start_matches('/'));
        manifest.insert(url, Value::String(hash.clone()));
        assets.push(Asset { file, hash });
    }
    Ok(Pages {
        assets,
        manifest: Value::Object(manifest),
        rules,
    })
}

fn cf_token(s: &str) -> Result<&str, DeployError> {
    if s.is_empty()
        || s.len() > 128
        || !s
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(DeployError::Config("account or project is invalid"));
    }
    Ok(s)
}

async fn cloudflare_with<R: Resolve, D: Dial>(
    cfg: &Value,
    secret: &Option<String>,
    root: &Path,
    allow: bool,
    resolver: &R,
    dial: &D,
) -> Result<String, DeployError> {
    let token = secret.as_deref().ok_or(DeployError::Secret)?;
    if token.bytes().any(|b| b == b'\r' || b == b'\n') {
        return Err(DeployError::Secret);
    }
    let account =
        cf_token(field(cfg, "accountId").ok_or(DeployError::Config("account id is required"))?)?;
    let project = cf_token(
        field(cfg, "project")
            .or_else(|| field(cfg, "script"))
            .ok_or(DeployError::Config("project or script is required"))?,
    )?;
    let root = root.to_path_buf();
    let Pages {
        assets,
        manifest,
        rules,
    } = tokio::task::spawn_blocking(move || pages(&root))
        .await
        .map_err(|_| DeployError::Zip)??;
    let api = "https://api.cloudflare.com/client/v4";
    let auth = format!("Bearer {token}");
    let token_url = format!("{api}/accounts/{account}/pages/projects/{project}/upload-token");
    let reply = http::send_with(
        &token_url,
        "GET",
        &[("Authorization", auth.as_str())],
        b"",
        HostPolicy::Pin(CLOUDFLARE),
        allow,
        resolver,
        dial,
    )
    .await?;
    accept_json(reply.status, &reply.body, true)?;
    let jwt = jwt_of(&reply.body)?;
    let jwt_auth = format!("Bearer {jwt}");
    let hashes: Vec<String> = assets.iter().map(|a| a.hash.clone()).collect();
    let check_body =
        serde_json::to_vec(&json!({ "hashes": hashes })).map_err(|_| DeployError::Zip)?;
    let reply = http::send_with(
        &format!("{api}/pages/assets/check-missing"),
        "POST",
        &[
            ("Authorization", jwt_auth.as_str()),
            ("Content-Type", "application/json"),
        ],
        &check_body,
        HostPolicy::Pin(CLOUDFLARE),
        allow,
        resolver,
        dial,
    )
    .await?;
    accept_json(reply.status, &reply.body, true)?;
    let missing = missing_hashes(&reply.body);
    if !missing.is_empty() {
        let upload = tokio::task::spawn_blocking(move || upload_body(&assets, &missing))
            .await
            .map_err(|_| DeployError::Zip)??;
        let reply = http::send_with(
            &format!("{api}/pages/assets/upload"),
            "POST",
            &[
                ("Authorization", jwt_auth.as_str()),
                ("Content-Type", "application/json"),
            ],
            &upload,
            HostPolicy::Pin(CLOUDFLARE),
            allow,
            resolver,
            dial,
        )
        .await?;
        accept_json(reply.status, &reply.body, true)?;
    }
    let (content_type, body) = deployment_form(&manifest, &rules)?;
    let deploy_url = format!("{api}/accounts/{account}/pages/projects/{project}/deployments");
    let reply = http::send_with(
        &deploy_url,
        "POST",
        &[
            ("Authorization", auth.as_str()),
            ("Content-Type", content_type.as_str()),
        ],
        &body,
        HostPolicy::Pin(CLOUDFLARE),
        allow,
        resolver,
        dial,
    )
    .await?;
    accept_json(reply.status, &reply.body, true)
}

fn jwt_of(body: &[u8]) -> Result<String, DeployError> {
    let v: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let jwt = v
        .pointer("/result/jwt")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or(DeployError::Remote("upload token missing"))?;
    if jwt.bytes().any(|b| b == b'\r' || b == b'\n' || b == b' ') {
        return Err(DeployError::Remote("upload token missing"));
    }
    Ok(jwt.to_owned())
}

fn missing_hashes(body: &[u8]) -> HashSet<String> {
    let v: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    v.get("result")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

fn upload_body(assets: &[Asset], missing: &HashSet<String>) -> Result<Vec<u8>, DeployError> {
    let mut files = Vec::new();
    for asset in assets {
        if !missing.contains(&asset.hash) {
            continue;
        }
        let bytes = asset.file.read().map_err(|_| DeployError::Zip)?;
        files.push(json!({
            "key": asset.hash,
            "value": base64::engine::general_purpose::STANDARD.encode(&bytes),
            "metadata": { "contentType": content_type(&asset.file.rel) },
            "base64": true,
        }));
    }
    serde_json::to_vec(&files).map_err(|_| DeployError::Zip)
}

fn deployment_form(
    manifest: &Value,
    rules: &[(String, Vec<u8>)],
) -> Result<(String, Vec<u8>), DeployError> {
    let mut raw = [0u8; 12];
    getrandom::fill(&mut raw).map_err(|_| DeployError::Zip)?;
    let boundary = format!("Gesso{}", hex(&raw));
    let text = serde_json::to_string(manifest).map_err(|_| DeployError::Zip)?;
    let mut body = Vec::new();
    body.extend_from_slice(
        format!("--{boundary}\r\nContent-Disposition: form-data; name=\"manifest\"\r\n\r\n")
            .as_bytes(),
    );
    body.extend_from_slice(text.as_bytes());
    for (name, bytes) in rules {
        body.extend_from_slice(
            format!(
                "\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"; filename=\"{name}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
            )
            .as_bytes(),
        );
        body.extend_from_slice(bytes);
    }
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    Ok((format!("multipart/form-data; boundary={boundary}"), body))
}

fn content_type(rel: &str) -> &'static str {
    match rel.rsplit('.').next().unwrap_or("") {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css",
        "js" | "mjs" => "text/javascript",
        "xml" => "application/xml",
        "txt" => "text/plain; charset=utf-8",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}

async fn netlify(
    cfg: &Value,
    secret: &Option<String>,
    root: &Path,
    allow: bool,
) -> Result<String, DeployError> {
    let token = secret.as_deref().ok_or(DeployError::Secret)?;
    if token.bytes().any(|b| b == b'\r' || b == b'\n') {
        return Err(DeployError::Secret);
    }
    let site_id = field(cfg, "siteId").ok_or(DeployError::Config("site id is required"))?;
    let root = root.to_path_buf();
    let zip = tokio::task::spawn_blocking(move || zip_bytes(&root))
        .await
        .map_err(|_| DeployError::Zip)??;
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
    use crate::ai::egress::MapResolver;
    use crate::deploy::http::CaptureDial;
    use std::collections::HashMap;
    use std::net::IpAddr;

    fn http_ok(body: &str) -> Vec<u8> {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .into_bytes()
    }

    fn request_line(raw: &[u8]) -> String {
        let text = std::str::from_utf8(raw).unwrap();
        text.lines().next().unwrap_or("").to_owned()
    }

    #[test]
    fn pages_hash_is_32_hex_and_depends_on_extension() {
        let hash = pages_hash(b"Hello, World!", "hello.txt");
        assert_eq!(hash.len(), 32);
        assert!(hash
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
        assert_eq!(hash, pages_hash(b"Hello, World!", "dir/hello.txt"));
        assert_ne!(hash, pages_hash(b"Hello, World!", "hello.html"));
        assert_eq!(
            hash,
            pages_hash(b"Hello, World!", "hello.txt"),
            "hash must be stable"
        );
    }

    #[tokio::test]
    async fn cloudflare_direct_upload_sequence() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("index.html"), b"<html>ok</html>").unwrap();
        std::fs::write(dir.path().join("index.html.br"), b"copy").unwrap();
        std::fs::write(
            dir.path().join("_headers"),
            b"/*\n  X-Frame-Options: DENY\n",
        )
        .unwrap();
        let bytes = std::fs::read(dir.path().join("index.html")).unwrap();
        let hash = pages_hash(&bytes, "index.html");
        let mut map = HashMap::new();
        map.insert(
            "api.cloudflare.com".into(),
            vec!["1.1.1.1".parse::<IpAddr>().unwrap()],
        );
        let resolver = MapResolver { map };
        let dial = CaptureDial::new(vec![
            http_ok(r#"{"success":true,"result":{"jwt":"jwt-token"}}"#),
            http_ok(&format!(r#"{{"success":true,"result":["{hash}"]}}"#)),
            http_ok(
                r#"{"success":true,"result":{"successful_key_count":1,"unsuccessful_keys":[]}}"#,
            ),
            http_ok(r#"{"success":true,"result":{"id":"dep"}}"#),
        ]);
        cloudflare_with(
            &json!({"accountId":"acc","project":"proj"}),
            &Some("cf-api-token".into()),
            dir.path(),
            false,
            &resolver,
            &dial,
        )
        .await
        .unwrap();
        let reqs = dial.requests();
        assert_eq!(reqs.len(), 4);
        assert!(request_line(&reqs[0])
            .starts_with("GET /client/v4/accounts/acc/pages/projects/proj/upload-token HTTP/1.1"));
        assert!(request_line(&reqs[1]).starts_with("POST /client/v4/pages/assets/check-missing "));
        assert!(request_line(&reqs[2]).starts_with("POST /client/v4/pages/assets/upload "));
        assert!(request_line(&reqs[3])
            .starts_with("POST /client/v4/accounts/acc/pages/projects/proj/deployments "));
        let upload = std::str::from_utf8(&reqs[2]).unwrap();
        assert!(upload.contains(&hash));
        assert!(upload.contains("base64"));
        let deploy = std::str::from_utf8(&reqs[3]).unwrap();
        assert!(deploy.contains("name=\"manifest\""));
        assert!(deploy.contains(&format!("{{\"/index.html\":\"{hash}\"}}")));
        assert!(deploy.contains("name=\"_headers\"; filename=\"_headers\""));
        assert!(deploy.contains("X-Frame-Options: DENY"));
    }
}
