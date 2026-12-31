//! Path-style S3 / R2 PUT with AWS Signature Version 4.

use super::client::{
    accept, content_type, lanes, problem, Client, DeployError, Progress, Queue, Request,
};
use super::http::{HostPolicy, HttpError};
use crate::ai::egress::{Dial, HttpReply, Resolve};
use crate::publish::archive::{SiteFile, Snapshot};
use crate::publish::known::Method;
use crate::webhooks::crypto::{hex, hmac_sha256};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::io;
use url::Url;

/// Files over this size are sent in parts.
const IN_PARTS: u64 = 16 * 1024 * 1024;
/// S3 takes no less than 5 MiB per part, and 10,000 parts.
const PART: u64 = 8 * 1024 * 1024;
const DENIED: &str = "Check the access key, the bucket and the region.";

pub(super) struct Target {
    pub endpoint: String,
    pub bucket: String,
    pub region: String,
    pub prefix: String,
    pub access_key: String,
    pub secret_key: String,
}

impl Target {
    /// Names the place files are sent to, for the record of earlier deploys.
    fn id(&self) -> String {
        format!(
            "{}/{}/{}",
            self.endpoint.trim_end_matches('/'),
            self.bucket,
            self.prefix.trim_matches('/')
        )
    }
}

fn bad_url() -> DeployError {
    problem("The S3 endpoint is not a valid address.")
}

fn bad_key() -> DeployError {
    problem("The S3 prefix or a file name is not allowed.")
}

pub(super) fn validate_endpoint(raw: &str, allow_loopback: bool) -> Result<Url, DeployError> {
    crate::webhooks::ssrf::parse_url(raw, allow_loopback).map_err(HttpError::from)?;
    Url::parse(raw).map_err(|_| bad_url())
}

fn object_key(prefix: &str, rel: &str) -> Result<String, DeployError> {
    let prefix = prefix.trim_matches('/');
    let rel = rel.replace('\\', "/");
    if rel.is_empty()
        || rel.starts_with('/')
        || rel.contains("..")
        || rel.bytes().any(|b| b < 0x20 || b == b'\\')
    {
        return Err(bad_key());
    }
    if prefix.is_empty() {
        Ok(rel)
    } else if prefix.contains("..") {
        Err(bad_key())
    } else {
        Ok(format!("{prefix}/{rel}"))
    }
}

pub(super) const CONTENT: Method = Method {
    name: "s3",
    of: |rel, file| {
        let mut hasher = Sha256::new();
        // A change of the headers has to reach files that did not change.
        hasher.update(format!("{}\n{}\n", content_type(rel), cache_control(rel)));
        io::copy(file, &mut DigestWriter(&mut hasher))?;
        Ok(hex(&hasher.finalize()))
    },
};

/// Bring the bucket in line with the site.
pub(super) async fn deploy<R: Resolve, D: Dial>(
    client: &Client<R, D>,
    target: &Target,
    pool: &sqlx::SqlitePool,
    site: &mut Snapshot,
    progress: &Progress,
) -> Result<(), DeployError> {
    let sent = upload(client, target, pool, site, progress).await?;
    sent.tidy(client, pool).await
}

/// What a bucket holds after [`upload`].
pub(super) struct InBucket<'a> {
    target: &'a Target,
    keys: HashSet<String>,
    /// Gone from the site.
    gone: Vec<String>,
}

/// Send files that are new, changed, or no longer what we put there. Images go
/// first, so a page never shows up before its images.
pub(super) async fn upload<'a, R: Resolve, D: Dial>(
    client: &Client<R, D>,
    target: &'a Target,
    pool: &sqlx::SqlitePool,
    site: &mut Snapshot,
    progress: &Progress,
) -> Result<InBucket<'a>, DeployError> {
    let id = target.id();
    site.hash(CONTENT).await?;
    let ours = gesso_db::deploy::files(pool, &id).await.map_err(records)?;
    let api = Api { client, target };
    let remote = api.list().await?;

    let mut keys = HashSet::new();
    let mut new = Vec::new();
    for file in &site.files {
        let key = object_key(&target.prefix, &file.rel)?;
        let current = ours.get(&key).is_some_and(|sent| {
            sent.hash == file.hash && remote.get(&key).is_some_and(|etag| *etag == sent.etag)
        });
        if !current {
            new.push((file, key.clone()));
        }
        keys.insert(key);
    }
    site.hold(new.iter().map(|(file, _)| *file)).await?;
    let (images, pages): (Vec<_>, Vec<_>) = new
        .into_iter()
        .partition(|(file, _)| file.rel.starts_with("media/"));
    progress.expect(images.len() + pages.len());
    for part in [&images, &pages] {
        let queue = Queue::new(part);
        lanes(6, || async {
            while let Some((file, key)) = queue.next() {
                let etag = api.put(file, key).await?;
                gesso_db::deploy::record_file(pool, &id, key, &file.hash, &etag)
                    .await
                    .map_err(records)?;
                progress.add(1);
            }
            Ok(())
        })
        .await?;
    }

    // A prefix belongs to this site alone. Without one the bucket may hold
    // other things, so only files we remember sending are removed.
    let own_folder = !target.prefix.trim_matches('/').is_empty();
    let gone = remote
        .into_keys()
        .filter(|key| !keys.contains(key) && (own_folder || ours.contains_key(key)))
        .collect();
    Ok(InBucket { target, keys, gone })
}

impl InBucket<'_> {
    /// Remove the files that are gone from the site.
    pub(super) async fn tidy<R: Resolve, D: Dial>(
        self,
        client: &Client<R, D>,
        pool: &sqlx::SqlitePool,
    ) -> Result<(), DeployError> {
        let target = self.target;
        let api = Api { client, target };
        let queue = Queue::new(&self.gone);
        lanes(6, || async {
            while let Some(key) = queue.next() {
                api.delete(key).await?;
            }
            Ok(())
        })
        .await?;
        gesso_db::deploy::keep_files(pool, &target.id(), &self.keys)
            .await
            .map_err(records)
    }
}

fn records(e: gesso_db::DbError) -> DeployError {
    DeployError::Site(format!("the record of earlier deploys failed: {e}"))
}

struct DigestWriter<'a>(&'a mut Sha256);

impl io::Write for DigestWriter<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.update(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct Api<'a, R, D> {
    client: &'a Client<R, D>,
    target: &'a Target,
}

impl<R: Resolve, D: Dial> Api<'_, R, D> {
    async fn call(
        &self,
        method: &str,
        url: &Url,
        extra: &[(&str, &str)],
        body: &[u8],
    ) -> Result<HttpReply, DeployError> {
        let reply = self.ask(method, url, extra, body).await?;
        accept("The bucket", DENIED, reply)
    }

    /// The answer as it is, whatever it says.
    async fn ask(
        &self,
        method: &str,
        url: &Url,
        extra: &[(&str, &str)],
        body: &[u8],
    ) -> Result<HttpReply, DeployError> {
        let now = chrono_like_now();
        let payload = sha256_hex(body);
        let auth = sign(self.target, method, url, &payload, &now)?;
        let mut headers = vec![
            ("Authorization", auth.as_str()),
            ("x-amz-content-sha256", payload.as_str()),
            ("x-amz-date", now.amz.as_str()),
        ];
        headers.extend_from_slice(extra);
        let request = Request {
            method,
            url: url.as_str(),
            headers: &headers,
            body,
        };
        self.client.send(HostPolicy::Open, &request).await
    }

    /// Send one file; returns the ETag the bucket gave it.
    async fn put(&self, file: &SiteFile, key: &str) -> Result<String, DeployError> {
        if file.len > IN_PARTS {
            return self.put_in_parts(file, key).await;
        }
        let body = self.client.read(file).await?;
        let url = object_url(&self.target.endpoint, &self.target.bucket, key, None)?;
        let headers = [
            ("Content-Type", content_type(&file.rel)),
            ("Cache-Control", cache_control(&file.rel)),
        ];
        let reply = self.call("PUT", &url, &headers, &body.bytes).await?;
        Ok(reply.header("etag").map(bare_etag).unwrap_or_default())
    }

    /// A film can be larger than the memory of a small server.
    async fn put_in_parts(&self, file: &SiteFile, key: &str) -> Result<String, DeployError> {
        let at = |query: &[(&str, &str)]| {
            let own = |(k, v): &(&str, &str)| ((*k).to_owned(), (*v).to_owned());
            let query: Vec<_> = query.iter().map(own).collect();
            object_url(
                &self.target.endpoint,
                &self.target.bucket,
                key,
                Some(&query),
            )
        };
        let headers = [
            ("Content-Type", content_type(&file.rel)),
            ("Cache-Control", cache_control(&file.rel)),
        ];
        let begin = at(&[("uploads", "")])?;
        let begun = self.call("POST", &begin, &headers, b"").await?;
        let id = std::str::from_utf8(&begun.body)
            .ok()
            .and_then(|xml| tag(xml, "UploadId"))
            .ok_or_else(|| problem("The bucket did not accept a large file."))?;
        let sent = async {
            let mut source = tokio::fs::File::open(&file.path).await?;
            let mut list = String::from("<CompleteMultipartUpload>");
            for part in 1..=file.len.div_ceil(PART) {
                let bytes = self.client.piece(&mut source, PART).await?;
                let part = part.to_string();
                let url = at(&[("partNumber", &part), ("uploadId", &id)])?;
                let reply = self.call("PUT", &url, &[], &bytes.bytes).await?;
                let etag = reply.header("etag").map(bare_etag).unwrap_or_default();
                list +=
                    &format!("<Part><PartNumber>{part}</PartNumber><ETag>\"{etag}\"</ETag></Part>");
            }
            list += "</CompleteMultipartUpload>";
            let all = file.clone();
            let same = move || all.is(&mut std::fs::File::open(&all.path)?);
            let same = tokio::task::spawn_blocking(same).await;
            if !same.map_err(io::Error::other)?? {
                return Err(DeployError::Moved);
            }
            let finish = at(&[("uploadId", &id)])?;
            let done = self.ask("POST", &finish, &[], list.as_bytes()).await?;
            // The answer to the first request was lost, and there is no upload
            // to end any more: the bucket has the file, unless somebody else
            // ended it. Its name comes from what is in it.
            if done.status == 404 {
                if let Some(etag) = self.find(key, file.len).await? {
                    return Ok(etag);
                }
            }
            let done = accept("The bucket", DENIED, done)?;
            let xml = std::str::from_utf8(&done.body).unwrap_or_default();
            // S3 can also refuse with status 200.
            tag(xml, "ETag")
                .map(|etag| bare_etag(&etag))
                .ok_or_else(|| problem("The bucket did not accept a large file."))
        };
        let sent = sent.await;
        if sent.is_err() {
            // Parts of a file nobody finishes still cost money.
            if let Err(error) = self
                .call("DELETE", &at(&[("uploadId", &id)])?, &[], b"")
                .await
            {
                tracing::warn!(%error, "an unfinished upload stays in the bucket");
            }
        }
        sent
    }

    /// The ETag of the object with this key, if it is this large.
    async fn find(&self, key: &str, len: u64) -> Result<Option<String>, DeployError> {
        let query = [
            ("list-type".to_owned(), "2".to_owned()),
            ("prefix".to_owned(), key.to_owned()),
        ];
        let url = object_url(&self.target.endpoint, &self.target.bucket, "", Some(&query))?;
        let reply = self.call("GET", &url, &[], b"").await?;
        let text = String::from_utf8_lossy(&reply.body);
        // In the order of their names, so the one that is the prefix is first.
        let first = text.split("<Contents>").nth(1).filter(|object| {
            tag(object, "Key").as_deref() == Some(key)
                && tag(object, "Size").is_some_and(|size| size == len.to_string())
        });
        Ok(first
            .and_then(|object| tag(object, "ETag"))
            .map(|etag| bare_etag(&etag)))
    }

    async fn delete(&self, key: &str) -> Result<(), DeployError> {
        let url = object_url(&self.target.endpoint, &self.target.bucket, key, None)?;
        self.call("DELETE", &url, &[], b"").await.map(|_| ())
    }

    /// Key and ETag of every object under the prefix.
    async fn list(&self) -> Result<HashMap<String, String>, DeployError> {
        let mut objects = HashMap::new();
        let mut token: Option<String> = None;
        loop {
            let mut query = vec![("list-type".into(), "2".into())];
            let prefix = self.target.prefix.trim_matches('/');
            if !prefix.is_empty() {
                query.push(("prefix".into(), format!("{prefix}/")));
            }
            if let Some(t) = token.take() {
                query.push(("continuation-token".into(), t));
            }
            let url = object_url(&self.target.endpoint, &self.target.bucket, "", Some(&query))?;
            let reply = self.call("GET", &url, &[], b"").await?;
            let (batch, next) = parse_list(&reply.body)?;
            objects.extend(batch);
            token = next;
            if token.is_none() {
                return Ok(objects);
            }
        }
    }
}

/// Pages can change at any time. Images are named after their content.
fn cache_control(rel: &str) -> &'static str {
    if rel.starts_with("media/") {
        "public, max-age=31536000, immutable"
    } else {
        "public, max-age=0, must-revalidate"
    }
}

fn bare_etag(raw: &str) -> String {
    raw.trim().trim_matches('"').to_owned()
}

type Listing = (Vec<(String, String)>, Option<String>);

fn parse_list(xml: &[u8]) -> Result<Listing, DeployError> {
    let text = std::str::from_utf8(xml)
        .ok()
        .filter(|t| t.contains("<ListBucketResult"))
        .ok_or_else(|| problem("The endpoint does not answer like an S3 bucket."))?;
    let objects = text
        .split("<Contents>")
        .skip(1)
        .filter_map(|object| {
            let etag = tag(object, "ETag").unwrap_or_default();
            Some((tag(object, "Key")?, bare_etag(&etag)))
        })
        .collect();
    let more = tag(text, "IsTruncated").as_deref() == Some("true");
    Ok((
        objects,
        more.then(|| tag(text, "NextContinuationToken")).flatten(),
    ))
}

/// Text of the first `<name>` element.
pub(super) fn tag(xml: &str, name: &str) -> Option<String> {
    let (_, rest) = xml.split_once(&format!("<{name}>"))?;
    let (text, _) = rest.split_once(&format!("</{name}>"))?;
    Some(xml_unescape(text))
}

fn xml_unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#34;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

fn object_url(
    endpoint: &str,
    bucket: &str,
    key: &str,
    query: Option<&[(String, String)]>,
) -> Result<Url, DeployError> {
    let mut url = Url::parse(endpoint).map_err(|_| bad_url())?;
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
) -> Result<String, DeployError> {
    let host = url.host_str().ok_or_else(bad_url)?;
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
    fn a_listing_gives_keys_etags_and_the_next_page() {
        let xml = br#"<ListBucketResult><Contents><Key>site/a&amp;lt;.html</Key><ETag>&quot;e1&quot;</ETag></Contents><Contents><Key>site/old.html</Key><ETag>"e2"</ETag></Contents><IsTruncated>true</IsTruncated><NextContinuationToken>abc&amp;1</NextContinuationToken></ListBucketResult>"#;
        let (objects, token) = parse_list(xml).unwrap();
        assert_eq!(
            objects,
            [
                ("site/a&lt;.html".to_owned(), "e1".to_owned()),
                ("site/old.html".to_owned(), "e2".to_owned())
            ]
        );
        assert_eq!(token.as_deref(), Some("abc&1"));
        assert!(parse_list(b"<html>welcome</html>").is_err());
    }
}
