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
    put_tree_with(
        target,
        root,
        allow_loopback,
        &crate::ai::egress::SystemResolver,
        &http::DeployDial,
    )
    .await
}

pub(crate) async fn put_tree_with<R: crate::ai::egress::Resolve, D: crate::ai::egress::Dial>(
    target: &Target,
    root: &Path,
    allow_loopback: bool,
    resolver: &R,
    dial: &D,
) -> Result<usize, S3Error> {
    let files = crate::site::list_site_files(root).map_err(|_| S3Error::Key)?;
    let count = files.len();
    let mut keep = std::collections::HashSet::new();
    for file in files {
        let rel = file.rel.clone();
        keep.insert(object_key(&target.prefix, &rel)?);
        let body = tokio::task::spawn_blocking(move || file.read())
            .await
            .map_err(|_| S3Error::Key)?
            .map_err(|_| S3Error::Key)?;
        put_object(target, &rel, &body, allow_loopback, resolver, dial).await?;
    }
    // An empty prefix lists the whole bucket; deleting "stale" keys would
    // remove unrelated objects. Only prune when a prefix is configured.
    if target.prefix.trim_matches('/').is_empty() {
        return Ok(count);
    }
    let remote = list_keys(target, allow_loopback, resolver, dial).await?;
    for key in remote {
        if keep.contains(&key) {
            continue;
        }
        delete_object(target, &key, allow_loopback, resolver, dial).await?;
    }
    Ok(count)
}

async fn put_object<R: crate::ai::egress::Resolve, D: crate::ai::egress::Dial>(
    target: &Target,
    rel: &str,
    body: &[u8],
    allow_loopback: bool,
    resolver: &R,
    dial: &D,
) -> Result<(), S3Error> {
    let key = object_key(&target.prefix, rel)?;
    let url = object_url(&target.endpoint, &target.bucket, &key, None)?;
    let now = chrono_like_now();
    let payload = sha256_hex(body);
    let auth = sign(target, "PUT", &url, &payload, &now)?;
    let reply = http::send_with(
        url.as_str(),
        "PUT",
        &[
            ("Authorization", auth.as_str()),
            ("x-amz-content-sha256", payload.as_str()),
            ("x-amz-date", now.amz.as_str()),
            ("Content-Type", content_type(rel)),
        ],
        body,
        HostPolicy::Open,
        allow_loopback,
        resolver,
        dial,
    )
    .await?;
    if (200..300).contains(&reply.status) {
        Ok(())
    } else {
        Err(S3Error::Http(HttpError::Status(reply.status)))
    }
}

async fn delete_object<R: crate::ai::egress::Resolve, D: crate::ai::egress::Dial>(
    target: &Target,
    key: &str,
    allow_loopback: bool,
    resolver: &R,
    dial: &D,
) -> Result<(), S3Error> {
    let url = object_url(&target.endpoint, &target.bucket, key, None)?;
    let now = chrono_like_now();
    let payload = sha256_hex(b"");
    let auth = sign(target, "DELETE", &url, &payload, &now)?;
    let reply = http::send_with(
        url.as_str(),
        "DELETE",
        &[
            ("Authorization", auth.as_str()),
            ("x-amz-content-sha256", payload.as_str()),
            ("x-amz-date", now.amz.as_str()),
        ],
        b"",
        HostPolicy::Open,
        allow_loopback,
        resolver,
        dial,
    )
    .await?;
    if (200..300).contains(&reply.status) {
        Ok(())
    } else {
        Err(S3Error::Http(HttpError::Status(reply.status)))
    }
}

async fn list_keys<R: crate::ai::egress::Resolve, D: crate::ai::egress::Dial>(
    target: &Target,
    allow_loopback: bool,
    resolver: &R,
    dial: &D,
) -> Result<Vec<String>, S3Error> {
    let mut keys = Vec::new();
    let mut token: Option<String> = None;
    loop {
        let mut query = vec![("list-type".into(), "2".into())];
        let prefix = target.prefix.trim_matches('/');
        if !prefix.is_empty() {
            query.push(("prefix".into(), format!("{prefix}/")));
        }
        if let Some(t) = &token {
            query.push(("continuation-token".into(), t.clone()));
        }
        let url = object_url(&target.endpoint, &target.bucket, "", Some(&query))?;
        let now = chrono_like_now();
        let payload = sha256_hex(b"");
        let auth = sign(target, "GET", &url, &payload, &now)?;
        let reply = http::send_with(
            url.as_str(),
            "GET",
            &[
                ("Authorization", auth.as_str()),
                ("x-amz-content-sha256", payload.as_str()),
                ("x-amz-date", now.amz.as_str()),
            ],
            b"",
            HostPolicy::Open,
            allow_loopback,
            resolver,
            dial,
        )
        .await?;
        if !(200..300).contains(&reply.status) {
            return Err(S3Error::Http(HttpError::Status(reply.status)));
        }
        let (batch, next) = parse_list_xml(&reply.body)?;
        keys.extend(batch);
        match next {
            Some(t) => token = Some(t),
            None => break,
        }
    }
    Ok(keys)
}

fn parse_list_xml(xml: &[u8]) -> Result<(Vec<String>, Option<String>), S3Error> {
    let text = std::str::from_utf8(xml).map_err(|_| S3Error::Key)?;
    let mut keys = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find("<Key>") {
        rest = &rest[i + 5..];
        let Some(end) = rest.find("</Key>") else {
            break;
        };
        keys.push(xml_unescape(&rest[..end]));
        rest = &rest[end + 6..];
    }
    let truncated = text.contains("<IsTruncated>true</IsTruncated>");
    let token = if truncated {
        text.split("<NextContinuationToken>")
            .nth(1)
            .and_then(|s| s.split("</NextContinuationToken>").next())
            .map(xml_unescape)
    } else {
        None
    };
    Ok((keys, token))
}

fn xml_unescape(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

fn object_url(
    endpoint: &str,
    bucket: &str,
    key: &str,
    query: Option<&[(String, String)]>,
) -> Result<Url, S3Error> {
    let mut url = Url::parse(endpoint).map_err(|_| S3Error::Url)?;
    if !url.path().ends_with('/') {
        url.set_path(&format!("{}/", url.path().trim_end_matches('/')));
    }
    let mut path = format!("{}{}", url.path(), encode_path(bucket));
    if !key.is_empty() {
        path.push('/');
        path.push_str(
            &key.split('/')
                .map(encode_path)
                .collect::<Vec<_>>()
                .join("/"),
        );
    }
    url.set_path(&path);
    if let Some(pairs) = query {
        url.set_query(None);
        let mut pairs_sorted = pairs.to_vec();
        pairs_sorted.sort_by(|a, b| a.0.cmp(&b.0));
        let q = pairs_sorted
            .iter()
            .map(|(k, v)| format!("{}={}", encode_path(k), encode_path(v)))
            .collect::<Vec<_>>()
            .join("&");
        url.set_query(Some(&q));
    }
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

fn sign(
    target: &Target,
    method: &str,
    url: &Url,
    payload_hash: &str,
    now: &Stamp,
) -> Result<String, S3Error> {
    let host = url.host_str().ok_or(S3Error::Url)?;
    let port = url.port_or_known_default().unwrap_or(443);
    let host_header = if port == 443 || port == 80 {
        host.to_owned()
    } else {
        format!("{host}:{port}")
    };
    let canonical_headers = format!(
        "host:{host_header}\nx-amz-content-sha256:{payload_hash}\nx-amz-date:{}\n",
        now.amz
    );
    let signed = "host;x-amz-content-sha256;x-amz-date";
    let canonical = format!(
        "{method}\n{}\n{}\n{canonical_headers}\n{signed}\n{payload_hash}",
        canonical_uri(url),
        url.query().unwrap_or("")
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
        "js" => "text/javascript",
        "woff2" => "font/woff2",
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

    #[test]
    fn list_xml_reads_keys_and_token() {
        let xml = br#"<ListBucketResult><Contents><Key>site/index.html</Key></Contents><Contents><Key>site/old.html</Key></Contents><IsTruncated>true</IsTruncated><NextContinuationToken>abc&amp;1</NextContinuationToken></ListBucketResult>"#;
        let (keys, token) = parse_list_xml(xml).unwrap();
        assert_eq!(keys, ["site/index.html", "site/old.html"]);
        assert_eq!(token.as_deref(), Some("abc&1"));
    }

    #[tokio::test]
    async fn put_tree_deletes_stale_keys() {
        use crate::ai::egress::MapResolver;
        use crate::deploy::http::CaptureDial;
        use std::collections::HashMap;
        use std::net::IpAddr;

        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("index.html"), b"home").unwrap();
        let mut map = HashMap::new();
        map.insert(
            "s3.example".into(),
            vec!["1.1.1.1".parse::<IpAddr>().unwrap()],
        );
        let resolver = MapResolver { map };
        let ok = "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        let list_body = "<ListBucketResult><Contents><Key>site/index.html</Key></Contents><Contents><Key>site/gone.html</Key></Contents><IsTruncated>false</IsTruncated></ListBucketResult>";
        let list_http = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{list_body}",
            list_body.len()
        );
        let dial = CaptureDial::new(vec![
            ok.as_bytes().to_vec(),
            list_http.into_bytes(),
            ok.as_bytes().to_vec(),
        ]);
        let n = put_tree_with(
            &Target {
                endpoint: "https://s3.example".into(),
                bucket: "bucket".into(),
                region: "auto".into(),
                prefix: "site".into(),
                access_key: "AKIA".into(),
                secret_key: "secretsecret".into(),
            },
            dir.path(),
            false,
            &resolver,
            &dial,
        )
        .await
        .unwrap();
        assert_eq!(n, 1);
        let reqs = dial.requests();
        assert_eq!(reqs.len(), 3);
        let lines: Vec<_> = reqs
            .iter()
            .map(|r| std::str::from_utf8(r).unwrap().lines().next().unwrap())
            .collect();
        assert!(lines[0].starts_with("PUT /bucket/site/index.html "));
        assert!(
            lines[1].starts_with("GET /bucket?")
                && lines[1].contains("list-type=2")
                && lines[1].contains("prefix=site%2F"),
            "{}",
            lines[1]
        );
        assert!(lines[2].starts_with("DELETE /bucket/site/gone.html "));
    }

    #[tokio::test]
    async fn put_tree_empty_prefix_does_not_delete_unrelated_keys() {
        use crate::ai::egress::MapResolver;
        use crate::deploy::http::CaptureDial;
        use std::collections::HashMap;
        use std::net::IpAddr;

        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("index.html"), b"home").unwrap();
        let mut map = HashMap::new();
        map.insert(
            "s3.example".into(),
            vec!["1.1.1.1".parse::<IpAddr>().unwrap()],
        );
        let resolver = MapResolver { map };
        let ok = "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        let list_body = "<ListBucketResult><Contents><Key>index.html</Key></Contents><Contents><Key>unrelated/secret.bin</Key></Contents><IsTruncated>false</IsTruncated></ListBucketResult>";
        let list_http = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{list_body}",
            list_body.len()
        );
        let dial = CaptureDial::new(vec![
            ok.as_bytes().to_vec(),
            list_http.into_bytes(),
            ok.as_bytes().to_vec(),
        ]);
        let n = put_tree_with(
            &Target {
                endpoint: "https://s3.example".into(),
                bucket: "bucket".into(),
                region: "auto".into(),
                prefix: String::new(),
                access_key: "AKIA".into(),
                secret_key: "secretsecret".into(),
            },
            dir.path(),
            false,
            &resolver,
            &dial,
        )
        .await
        .unwrap();
        assert_eq!(n, 1);
        let reqs = dial.requests();
        let lines: Vec<_> = reqs
            .iter()
            .map(|r| std::str::from_utf8(r).unwrap().lines().next().unwrap())
            .collect();
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].starts_with("PUT /bucket/index.html "));
        assert!(
            lines.iter().all(|l| !l.starts_with("DELETE ")),
            "empty prefix must not prune unrelated keys: {lines:?}"
        );
    }
}
