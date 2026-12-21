//! Path-style S3 / R2 PUT with AWS Signature Version 4.

use super::http::{self, HostPolicy, HttpError};
use crate::webhooks::crypto::{hex, hmac_sha256};
use sha2::{Digest, Sha256};
use std::path::Path;
use url::Url;

pub struct Target {
    pub endpoint: String,
    pub bucket: String,
    pub region: String,
    pub prefix: String,
    pub access_key: String,
    pub secret_key: String,
}

#[derive(Debug)]
pub enum S3Error {
    Http(HttpError),
    Url,
    Key,
}

impl std::fmt::Display for S3Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Http(e) => write!(f, "{e}"),
            Self::Url => f.write_str("S3 endpoint is not a valid URL"),
            Self::Key => f.write_str("S3 object key is not allowed"),
        }
    }
}

impl From<HttpError> for S3Error {
    fn from(e: HttpError) -> Self {
        Self::Http(e)
    }
}

pub fn validate_endpoint(raw: &str, allow_loopback: bool) -> Result<Url, S3Error> {
    crate::webhooks::ssrf::parse_url(raw, allow_loopback).map_err(HttpError::from)?;
    Url::parse(raw).map_err(|_| S3Error::Url)
}

pub fn object_key(prefix: &str, rel: &str) -> Result<String, S3Error> {
    let prefix = prefix.trim_matches('/');
    let rel = rel.replace('\\', "/");
    if rel.is_empty()
        || rel.starts_with('/')
        || rel.contains("..")
        || rel.bytes().any(|b| b < 0x20 || b == b'\\')
    {
        return Err(S3Error::Key);
    }
    if prefix.is_empty() {
        Ok(rel)
    } else if prefix.contains("..") {
        Err(S3Error::Key)
    } else {
        Ok(format!("{prefix}/{rel}"))
    }
}

pub async fn put_tree(
    target: &Target,
    root: &Path,
    allow_loopback: bool,
) -> Result<usize, S3Error> {
    let files = list_files(root).map_err(|_| S3Error::Key)?;
    for (rel, bytes) in &files {
        put_object(target, rel, bytes, allow_loopback).await?;
    }
    Ok(files.len())
}

fn list_files(root: &Path) -> Result<Vec<(String, Vec<u8>)>, std::io::Error> {
    let root = root.canonicalize()?;
    let mut out = Vec::new();
    fn walk(
        root: &Path,
        dir: &Path,
        out: &mut Vec<(String, Vec<u8>)>,
    ) -> Result<(), std::io::Error> {
        let mut entries: Vec<_> = std::fs::read_dir(dir)?.filter_map(|e| e.ok()).collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let path = entry.path();
            let name = entry.file_name();
            if name.to_string_lossy().starts_with('.') {
                continue;
            }
            let meta = match std::fs::symlink_metadata(&path) {
                Ok(m) => m,
                Err(_) => continue,
            };
            if meta.is_dir() {
                walk(root, &path, out)?;
            } else if meta.is_file() {
                let rel = path
                    .strip_prefix(root)
                    .map_err(|_| std::io::Error::other("path escape"))?
                    .to_string_lossy()
                    .replace('\\', "/");
                out.push((rel, std::fs::read(&path)?));
            }
        }
        Ok(())
    }
    walk(&root, &root, &mut out)?;
    Ok(out)
}

async fn put_object(
    target: &Target,
    rel: &str,
    body: &[u8],
    allow_loopback: bool,
) -> Result<(), S3Error> {
    let key = object_key(&target.prefix, rel)?;
    let url = put_url(&target.endpoint, &target.bucket, &key)?;
    let now = chrono_like_now();
    let auth = sign_put(target, &url, body, &now)?;
    let reply = http::send(
        url.as_str(),
        "PUT",
        &[
            ("Authorization", auth.as_str()),
            ("x-amz-content-sha256", &sha256_hex(body)),
            ("x-amz-date", &now.amz),
            ("Content-Type", content_type(rel)),
        ],
        body,
        HostPolicy::Open,
        allow_loopback,
    )
    .await?;
    if (200..300).contains(&reply.status) {
        Ok(())
    } else {
        Err(S3Error::Http(HttpError::Status(reply.status)))
    }
}

fn put_url(endpoint: &str, bucket: &str, key: &str) -> Result<Url, S3Error> {
    let mut url = Url::parse(endpoint).map_err(|_| S3Error::Url)?;
    if !url.path().ends_with('/') {
        url.set_path(&format!("{}/", url.path().trim_end_matches('/')));
    }
    let path = format!(
        "{}{}/{}",
        url.path(),
        encode_path(bucket),
        key.split('/')
            .map(encode_path)
            .collect::<Vec<_>>()
            .join("/")
    );
    url.set_path(&path);
    Ok(url)
}

struct Stamp {
    amz: String,
    date: String,
}

fn chrono_like_now() -> Stamp {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let (y, mo, d, h, mi, s) = civil_utc(secs);
    Stamp {
        amz: format!("{y:04}{mo:02}{d:02}T{h:02}{mi:02}{s:02}Z"),
        date: format!("{y:04}{mo:02}{d:02}"),
    }
}

fn civil_utc(unix: u64) -> (i32, u32, u32, u32, u32, u32) {
    let z = unix as i64;
    let s = z.rem_euclid(86400) as u32;
    let h = s / 3600;
    let mi = (s % 3600) / 60;
    let sec = s % 60;
    let days = z.div_euclid(86400);
    let (y, mo, d) = civil_from_days(days);
    (y, mo, d, h, mi, sec)
}

fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u32;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y as i32, m, d)
}

fn sign_put(target: &Target, url: &Url, body: &[u8], now: &Stamp) -> Result<String, S3Error> {
    let host = url.host_str().ok_or(S3Error::Url)?;
    let port = url.port_or_known_default().unwrap_or(443);
    let host_header = if port == 443 || port == 80 {
        host.to_owned()
    } else {
        format!("{host}:{port}")
    };
    let payload_hash = sha256_hex(body);
    let canonical_headers = format!(
        "host:{host_header}\nx-amz-content-sha256:{payload_hash}\nx-amz-date:{}\n",
        now.amz
    );
    let signed = "host;x-amz-content-sha256;x-amz-date";
    let canonical = format!(
        "PUT\n{}\n\n{canonical_headers}\n{signed}\n{payload_hash}",
        canonical_uri(url)
    );
    let scope = format!("{}/{}/s3/aws4_request", now.date, target.region);
    let string_to_sign = format!(
        "AWS4-HMAC-SHA256\n{}\n{scope}\n{}",
        now.amz,
        sha256_hex(canonical.as_bytes())
    );
    let signing = signing_key(&target.secret_key, &now.date, &target.region);
    let signature = hex(&hmac_sha256(&signing, string_to_sign.as_bytes()));
    Ok(format!(
        "AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={signed}, Signature={signature}",
        target.access_key
    ))
}

fn signing_key(secret: &str, date: &str, region: &str) -> [u8; 32] {
    let k_date = hmac_sha256(format!("AWS4{secret}").as_bytes(), date.as_bytes());
    let k_region = hmac_sha256(&k_date, region.as_bytes());
    let k_service = hmac_sha256(&k_region, b"s3");
    hmac_sha256(&k_service, b"aws4_request")
}

fn canonical_uri(url: &Url) -> String {
    let path = url.path();
    if path.is_empty() {
        "/".into()
    } else {
        path.to_owned()
    }
}

fn encode_path(seg: &str) -> String {
    let mut out = String::new();
    for b in seg.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

fn content_type(rel: &str) -> &'static str {
    match rel.rsplit('.').next().unwrap_or("") {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css",
        "xml" => "application/xml",
        "txt" => "text/plain; charset=utf-8",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn object_keys_reject_traversal() {
        assert_eq!(object_key("", "index.html").unwrap(), "index.html");
        assert_eq!(
            object_key("site", "about/index.html").unwrap(),
            "site/about/index.html"
        );
        assert!(object_key("..", "index.html").is_err());
        assert!(object_key("", "../x").is_err());
        assert!(object_key("", "/etc/passwd").is_err());
    }

    #[test]
    fn empty_payload_hash_matches_aws() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }
}
