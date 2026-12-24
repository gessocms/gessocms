//! The documents in which apps describe themselves ("client ID metadata
//! documents"). The id of an app is the https address of its document, so
//! nobody has to register an app here first.
//!
//! A document is only fetched for somebody who is signed in and looks at the
//! consent page, through the guard that keeps requests off private networks.

use super::words::consent as say;
use crate::ai::egress::{EgressError, LiveDial, SystemResolver};
use crate::deploy::http::{send_with, HostPolicy};
use crate::http::{is_loopback_host, AppState};
use serde::Deserialize;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use tokio::sync::Semaphore;
use url::Url;

const MAX_DOCUMENT: usize = 5 * 1024;
const TIMEOUT: Duration = Duration::from_secs(5);
/// Between the consent page and the answer. Not longer: an app may change its
/// addresses.
const KEEP: Duration = Duration::from_secs(10 * 60);
const MAX_KEPT: usize = 16;
const MAX_ID: usize = 500;
const MAX_REDIRECTS: usize = 50;
pub(super) const MAX_NAME: usize = 60;

/// An app, as its document describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Client {
    pub id: String,
    pub name: String,
    /// Host of the document: the one thing about an app that is proven.
    pub host: String,
    redirects: Vec<String>,
}

pub(super) struct Clients {
    kept: Mutex<VecDeque<(Instant, Arc<Client>)>>,
    /// Two at a time are plenty for people who click.
    fetches: Semaphore,
}

impl Default for Clients {
    fn default() -> Self {
        Self {
            kept: Mutex::default(),
            fetches: Semaphore::new(2),
        }
    }
}

impl Clients {
    /// The app with this id, or a sentence for the person.
    pub(super) async fn get(&self, state: &AppState, id: &str) -> Result<Arc<Client>, String> {
        let loopback = state.config.connect_test_allow_loopback;
        let url = parse_id(id, loopback).ok_or(say::APP_ADDRESS)?;
        if let Some(client) = self.find(id) {
            return Ok(client);
        }
        let host = url.host_str().unwrap_or_default().to_owned();
        let _turn = self
            .fetches
            .acquire()
            .await
            .map_err(|_| say::unreachable(&host))?;
        if let Some(client) = self.find(id) {
            return Ok(client);
        }
        let asked = send_with(
            id,
            "GET",
            &[("Accept", "application/json")],
            b"",
            HostPolicy::Open,
            loopback,
            &SystemResolver,
            &LiveDial,
        );
        let reply = match tokio::time::timeout(TIMEOUT, asked).await {
            Ok(Ok(reply)) => reply,
            Ok(Err(crate::deploy::http::HttpError::Egress(EgressError::TooLarge))) => {
                return Err(say::no_document(&host))
            }
            _ => return Err(say::unreachable(&host)),
        };
        if reply.status != 200 {
            return Err(say::no_document(&host));
        }
        let client = Arc::new(read(id, &host, &reply.body)?);
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        if kept.len() >= MAX_KEPT {
            kept.pop_front();
        }
        kept.push_back((Instant::now(), Arc::clone(&client)));
        Ok(client)
    }

    fn find(&self, id: &str) -> Option<Arc<Client>> {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        kept.retain(|(at, _)| at.elapsed() < KEEP);
        let found = kept.iter().find(|(_, client)| client.id == id);
        found.map(|(_, client)| Arc::clone(client))
    }
}

/// An https address with a path. The text is compared as it is, so one that
/// the parser would write differently is refused.
fn parse_id(id: &str, loopback: bool) -> Option<Url> {
    if id.len() > MAX_ID {
        return None;
    }
    let url = Url::parse(id).ok()?;
    let secure = url.scheme() == "https"
        || (loopback && url.scheme() == "http" && url.host_str().is_some_and(is_loopback_host));
    let plain = url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none()
        && url.path() != "/"
        && url.as_str() == id;
    (secure && plain).then_some(url)
}

#[derive(Deserialize)]
struct Document {
    client_id: String,
    client_name: String,
    redirect_uris: Vec<String>,
    /// Some list every way they know here, and name one below.
    #[serde(default)]
    token_endpoint_auth_methods_supported: Option<Vec<String>>,
    #[serde(default)]
    token_endpoint_auth_method: Option<String>,
}

fn read(id: &str, host: &str, body: &[u8]) -> Result<Client, String> {
    let wrong = || say::no_document(host);
    if body.len() > MAX_DOCUMENT {
        return Err(wrong());
    }
    let document: Document = serde_json::from_slice(body).map_err(|_| wrong())?;
    let name = plain_name(&document.client_name);
    if document.client_id != id
        || name.is_empty()
        || document.redirect_uris.is_empty()
        || document.redirect_uris.len() > MAX_REDIRECTS
    {
        return Err(wrong());
    }
    let open = match &document.token_endpoint_auth_methods_supported {
        Some(methods) if methods.iter().any(|method| method == "none") => true,
        _ => document
            .token_endpoint_auth_method
            .as_deref()
            .is_none_or(|method| method == "none"),
    };
    if !open {
        return Err(say::needs_secret(&name));
    }
    Ok(Client {
        id: id.to_owned(),
        name,
        host: host.to_owned(),
        redirects: document.redirect_uris,
    })
}

/// A name from elsewhere on one line, without characters that reorder or hide
/// text.
pub(super) fn plain_name(raw: &str) -> String {
    let hidden = |c: char| {
        (c.is_control() && !c.is_whitespace())
            || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{061c}')
    };
    let clean: String = raw.chars().filter(|c| !hidden(*c)).collect();
    let words: Vec<&str> = clean.split_whitespace().collect();
    words.join(" ").chars().take(MAX_NAME).collect()
}

/// Where the browser goes back to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Redirect {
    pub url: Url,
    /// With its port, when it has one.
    pub host: String,
    /// The app runs on the computer of the person.
    pub local: bool,
}

impl Client {
    /// The address, if the document lists it. For apps on the person's own
    /// computer the port is free, because they take any that is open.
    pub(super) fn redirect(&self, wanted: &str) -> Result<Redirect, String> {
        let shown = || {
            let host = Url::parse(wanted).ok();
            let host = host.as_ref().and_then(Url::host_str).unwrap_or(wanted);
            say::wrong_return(&host.chars().take(100).collect::<String>())
        };
        let url = Url::parse(wanted).map_err(|_| shown())?;
        let host = url.host_str().ok_or_else(shown)?;
        let local = is_loopback_host(host);
        let fit = match url.scheme() {
            "https" => true,
            "http" => local,
            _ => false,
        };
        let plain =
            url.username().is_empty() && url.password().is_none() && url.fragment().is_none();
        let listed = self.redirects.iter().any(|known| {
            known == wanted
                || (local && url.scheme() == "http" && without_port(known) == without_port(wanted))
        });
        if !fit || !plain || !listed {
            return Err(shown());
        }
        let host = match url.port() {
            Some(port) if !local => format!("{host}:{port}"),
            _ => host.to_owned(),
        };
        Ok(Redirect { url, host, local })
    }
}

/// `http://localhost:1234/callback` as `http://localhost/callback`. `None`
/// when it is no plain address of this kind.
fn without_port(raw: &str) -> Option<String> {
    let mut url = Url::parse(raw).ok()?;
    if url.scheme() != "http" || !url.host_str().is_some_and(is_loopback_host) {
        return None;
    }
    url.set_port(None).ok()?;
    Some(url.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ID: &str = "https://app.test/oauth/client.json";

    fn document(change: impl FnOnce(&mut serde_json::Value)) -> Result<Client, String> {
        let mut document = json!({
            "client_id": ID, "client_name": "App", "redirect_uris": ["https://app.test/back"],
        });
        change(&mut document);
        read(ID, "app.test", document.to_string().as_bytes())
    }

    #[test]
    fn an_id_is_an_https_address_with_a_path() {
        assert!(parse_id(ID, false).is_some());
        assert!(parse_id("http://127.0.0.1:9/a.json", true).is_some());
        for id in [
            "app",
            "https://app.test",
            "https://app.test/",
            "http://app.test/client.json",
            "http://127.0.0.1:9/a.json",
            "https://a@app.test/client.json",
            "https://app.test/client.json#x",
            "https://app.test/a/../client.json",
            "HTTPS://app.test/client.json",
        ] {
            assert!(parse_id(id, false).is_none(), "{id}");
        }
        assert!(parse_id("http://app.test/a.json", true).is_none());
        assert!(parse_id(&format!("https://app.test/{}", "a".repeat(500)), false).is_none());
    }

    #[test]
    fn a_document_has_to_be_about_the_app_that_asked() {
        assert_eq!(document(|_| {}).unwrap().name, "App");
        for change in [
            |d: &mut serde_json::Value| d["client_id"] = json!("https://other.test/client.json"),
            |d: &mut serde_json::Value| d["client_name"] = json!(" \u{200b} "),
            |d: &mut serde_json::Value| d["redirect_uris"] = json!([]),
            |d: &mut serde_json::Value| d["redirect_uris"] = json!("https://app.test/back"),
            |d: &mut serde_json::Value| d["logo_uri"] = json!("x".repeat(MAX_DOCUMENT)),
        ] {
            assert_eq!(document(change).unwrap_err(), say::no_document("app.test"));
        }
    }

    #[test]
    fn apps_that_can_do_without_a_password_are_accepted() {
        let with = |single: Option<&str>, many: Option<&[&str]>| {
            document(|d| {
                if let Some(single) = single {
                    d["token_endpoint_auth_method"] = json!(single);
                }
                if let Some(many) = many {
                    d["token_endpoint_auth_methods_supported"] = json!(many);
                }
            })
        };
        assert!(with(None, None).is_ok());
        assert!(with(Some("none"), None).is_ok());
        // As one large app describes itself.
        assert!(with(Some("private_key_jwt"), Some(&["none", "private_key_jwt"])).is_ok());
        assert_eq!(
            with(Some("private_key_jwt"), None).unwrap_err(),
            say::needs_secret("App")
        );
        assert!(with(Some("private_key_jwt"), Some(&["private_key_jwt"])).is_err());
    }

    #[test]
    fn names_cannot_hide_what_they_are() {
        assert_eq!(plain_name("  Claude\n\tCode "), "Claude Code");
        assert_eq!(plain_name("safe\u{202e}exe\u{200b}"), "safeexe");
        assert_eq!(plain_name(&"a".repeat(200)).len(), MAX_NAME);
    }

    #[test]
    fn a_way_back_has_to_be_listed_and_only_local_ports_are_free() {
        let client = document(|d| {
            d["redirect_uris"] = json!([
                "https://app.test/back",
                "http://localhost/callback",
                "http://127.0.0.1/callback",
                "http://far.test/back",
                "app:back",
            ]);
        })
        .unwrap();
        for (wanted, host, local) in [
            ("https://app.test/back", "app.test", false),
            ("http://localhost:53412/callback", "localhost", true),
            ("http://127.0.0.1:1/callback", "127.0.0.1", true),
            ("http://localhost/callback", "localhost", true),
        ] {
            let found = client.redirect(wanted).unwrap();
            assert_eq!((found.host.as_str(), found.local), (host, local));
        }
        for wanted in [
            "https://app.test/back/",
            "https://app.test/back?x=1",
            "https://app.test:8443/back",
            "https://app.test/back#x",
            "https://app.test.evil.test/back",
            "http://localhost:1/other",
            "http://[::1]:1/callback",
            "http://a@localhost:1/callback",
            "https://localhost:1/callback",
            // Listed, but nothing a person could tell apart from another app.
            "http://far.test/back",
            "app:back",
            "",
        ] {
            assert!(client.redirect(wanted).is_err(), "{wanted}");
        }
    }
}
