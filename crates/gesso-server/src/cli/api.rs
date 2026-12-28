//! Requests to the management API.

use super::{Done, Site};
use crate::ai::egress::{Feature, HttpReply, ResolverFor};
use crate::config::Secret;
use crate::deploy::http::{send_with, DeployDial, HostPolicy, HttpError};
use crate::http::is_loopback_host;
use crate::manage::BASE;
use gesso_core::content::new_id;
use serde_json::Value;
use std::time::Duration;
use url::Url;

/// How often a site that is busy is asked again.
const TRIES: usize = 4;
const MAX_WAIT: Duration = Duration::from_secs(30);

pub(crate) struct Api {
    base: Url,
    key: String,
}

/// What the API refused, in its own words.
#[derive(Debug)]
pub(crate) struct Refused {
    pub status: u16,
    pub body: Value,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.body["detail"].as_str() {
            Some(detail) => f.write_str(detail)?,
            None => write!(f, "The site answered with status {}.", self.status)?,
        }
        let lists = ["problems", "findings"].iter();
        let lists = lists.filter_map(|key| self.body[*key].as_array());
        let several: Vec<&Value> = lists.flatten().collect();
        if let (Some(field), 0..=1) = (self.body["field"].as_str(), several.len()) {
            // One problem is what the sentence says already.
            return write!(f, " ({field})");
        }
        for one in several {
            let place = one["field"].as_str().or(one["title"].as_str());
            let message = one["message"].as_str().unwrap_or_default();
            write!(f, "\n  {}: {message}", place.unwrap_or("-"))?;
        }
        Ok(())
    }
}

impl std::error::Error for Refused {}

/// An answer with the revision it is about.
pub(crate) struct Got {
    pub body: Value,
    pub tag: Option<String>,
}

impl Got {
    pub fn data(mut self) -> Value {
        self.body["data"].take()
    }
}

/// What goes with a request.
#[derive(Default)]
pub(crate) struct With<'a> {
    pub query: &'a [(&'a str, String)],
    pub json: Option<&'a Value>,
    /// Another body, with its type.
    pub raw: Option<(&'a str, &'a [u8])>,
    /// The revision this is based on.
    pub seen: Option<&'a str>,
}

impl Api {
    pub fn new(site: &Site) -> Done<Self> {
        let key = site.key.as_ref().and_then(Secret::expose).map(str::trim);
        let key = key.ok_or(
            "There is no key. Make one in the editor under Settings, Connections, API keys, and put it into GESSO_KEY.",
        )?;
        if !key.bytes().all(|b| b.is_ascii_graphic()) {
            return Err("GESSO_KEY holds something that is no key.".into());
        }
        Ok(Self {
            base: base(&site.url)?,
            key: key.to_owned(),
        })
    }

    fn url(&self, path: &[&str], query: &[(&str, String)]) -> String {
        let mut url = self.base.clone();
        if let Ok(mut parts) = url.path_segments_mut() {
            parts.pop_if_empty().extend(path);
        }
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        url.into()
    }

    /// Ask, and once more when the site is busy. A write has a name, so that a
    /// second try does nothing twice.
    pub async fn ask(&self, method: &str, path: &[&str], with: With<'_>) -> Done<Got> {
        let url = self.url(path, with.query);
        let token = format!("Bearer {}", self.key);
        let name = new_id();
        let json = with.json.map(Value::to_string);
        let mut headers = vec![
            ("Authorization", token.as_str()),
            ("Accept", "application/json"),
        ];
        let body = match (&with.raw, &json) {
            (Some((kind, body)), _) => {
                headers.push(("Content-Type", kind));
                *body
            }
            (None, Some(json)) => {
                headers.push(("Content-Type", "application/json"));
                json.as_bytes()
            }
            (None, None) => &[],
        };
        if method != "GET" && with.raw.is_none() {
            headers.push(("Idempotency-Key", &name));
        }
        if let Some(seen) = with.seen {
            headers.push(("If-Match", seen));
        }
        let resolver = ResolverFor::feature(Feature::Bridge);
        let mut tries = 0;
        loop {
            tries += 1;
            let sent = send_with(
                &url,
                method,
                &headers,
                body,
                HostPolicy::Open,
                true,
                &resolver,
                &DeployDial,
            );
            let reply = sent.await.map_err(|err| {
                let site = self.base.origin().ascii_serialization();
                match err {
                    HttpError::Timeout => format!("{site} did not answer in time."),
                    err => format!("Could not reach {site}: {err}"),
                }
            })?;
            let busy = matches!(reply.status, 429 | 503);
            if busy && tries < TRIES {
                let wait = reply.header("retry-after").and_then(|s| s.parse().ok());
                let wait = Duration::from_secs(wait.unwrap_or(1));
                tokio::time::sleep(wait.min(MAX_WAIT)).await;
                continue;
            }
            return read(reply);
        }
    }

    /// Host and port, as people say which site it is.
    pub fn host(&self) -> String {
        let host = self.base.host_str().unwrap_or_default();
        match self.base.port() {
            Some(port) => format!("{host}:{port}"),
            None => host.to_owned(),
        }
    }

    /// A public file of the site, in pieces: an answer has a limit. The key does
    /// not go along.
    pub async fn file(&self, path: &str) -> Done<Vec<u8>> {
        const PIECE: usize = 4 * 1024 * 1024;
        let url = self
            .base
            .join(path)
            .map_err(|_| "This file has no address.")?;
        if url.origin() != self.base.origin() {
            return Err("This file is at another address.".into());
        }
        let resolver = ResolverFor::feature(Feature::Bridge);
        let mut out = Vec::new();
        loop {
            let part = format!("bytes={}-{}", out.len(), out.len() + PIECE - 1);
            let headers = [("Range", part.as_str())];
            let sent = send_with(
                url.as_str(),
                "GET",
                &headers,
                &[],
                HostPolicy::Open,
                true,
                &resolver,
                &DeployDial,
            );
            let reply = sent
                .await
                .map_err(|err| format!("Could not read {}: {err}", url.path()))?;
            match reply.status {
                // All of it, whatever was asked for.
                200 if out.is_empty() => return Ok(reply.body),
                206 if !reply.body.is_empty() => {
                    let last = reply.body.len() < PIECE;
                    out.extend(reply.body);
                    if last {
                        return Ok(out);
                    }
                }
                // It ended with the piece before.
                416 if !out.is_empty() => return Ok(out),
                status => {
                    return Err(format!("{} answered with status {status}.", url.path()).into())
                }
            }
        }
    }

    pub async fn get(&self, path: &[&str]) -> Done<Got> {
        self.ask("GET", path, With::default()).await
    }

    pub async fn send(&self, method: &str, path: &[&str], body: &Value) -> Done<Got> {
        let with = With {
            json: Some(body),
            ..With::default()
        };
        self.ask(method, path, with).await
    }
}

fn read(reply: HttpReply) -> Done<Got> {
    let body = match reply.body.is_empty() {
        true => Value::Null,
        false => serde_json::from_slice(&reply.body).unwrap_or(Value::Null),
    };
    match reply.status {
        200..=299 if body.is_object() || reply.status == 204 => Ok(Got {
            body,
            tag: reply.header("etag").map(str::to_owned),
        }),
        300..=399 => Err("The site is at another address. Use that one as GESSO_URL.".into()),
        200..=299 => Err("There is no Gesso at this address.".into()),
        status => Err(Refused { status, body }.into()),
    }
}

/// Whether the API said that there is no such thing.
pub(crate) fn is_missing(err: &(dyn std::error::Error + 'static)) -> bool {
    err.downcast_ref::<Refused>()
        .is_some_and(|refused| refused.status == 404)
}

/// The address of the API of a site. A key is not sent where others can read
/// it on the way.
fn base(raw: &str) -> Done<Url> {
    let no = "GESSO_URL has to be the address of a site, like https://www.example.com.";
    let mut url = Url::parse(raw.trim()).map_err(|_| no)?;
    let here = url.host_str().is_some_and(is_loopback_host);
    if url.scheme() != "https" && !(here && url.scheme() == "http") {
        return Err("The address has to begin with https://, so that nobody reads the key on the way. Only a site on this computer can do without.".into());
    }
    if !url.has_host() || !url.username().is_empty() || url.password().is_some() {
        return Err(no.into());
    }
    if url.host_str() == Some("localhost") {
        url.set_host(Some("127.0.0.1")).map_err(|_| no)?;
    }
    // People copy the address of the editor.
    url.set_path(BASE);
    url.set_query(None);
    url.set_fragment(None);
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_only_goes_where_nobody_reads_it_on_the_way() {
        let of = |raw| base(raw).map(String::from).ok();
        let api = |host: &str| Some(format!("{host}{BASE}"));
        assert_eq!(
            of("http://localhost:4848/editor/?tab=x"),
            api("http://127.0.0.1:4848")
        );
        assert_eq!(of("https://a.test"), api("https://a.test"));
        for raw in [
            "http://a.test",
            "ftp://localhost",
            "a.test",
            "https://me:x@a.test",
        ] {
            assert_eq!(of(raw), None, "{raw}");
        }
    }

    #[test]
    fn a_name_with_a_slash_is_one_part() {
        let api = Api {
            base: base("https://a.test").unwrap(),
            key: String::new(),
        };
        assert_eq!(
            api.url(&["pages", "docs/a b"], &[("q", "x y".to_owned())]),
            format!("https://a.test{BASE}/pages/docs%2Fa%20b?q=x+y")
        );
    }

    #[test]
    fn one_problem_is_said_once_and_several_are_listed() {
        let said = |body: Value| Refused { status: 422, body }.to_string();
        let one = serde_json::json!({ "field": "day", "message": "No date." });
        let two = serde_json::json!({ "field": "place", "message": "Too long." });
        let body = |all: Vec<&Value>| serde_json::json!({ "detail": "No date.", "field": "day", "problems": all });
        assert_eq!(said(body(vec![&one])), "No date. (day)");
        assert_eq!(
            said(body(vec![&one, &two])),
            "No date.\n  day: No date.\n  place: Too long."
        );
        assert_eq!(said(Value::Null), "The site answered with status 422.");
    }
}
