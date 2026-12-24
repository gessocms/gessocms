//! The documents in which apps describe themselves ("client ID metadata
//! documents"). The id of an app is the https address of its document, so
//! nobody has to register an app here first.
//!
//! A document is only fetched for somebody who is signed in and looks at the
//! consent page, through the guard that keeps requests off private networks.

use super::words::consent as say;
use crate::ai::egress::{EgressError, Feature, LiveDial, ResolverFor};
use crate::ai::names::BUSY;
use crate::deploy::http::{send_with, HostPolicy, HttpError};
use crate::http::{is_loopback_host, AppState};
use serde::Deserialize;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use tokio::sync::{oneshot, Semaphore};
use url::Url;

const MAX_DOCUMENT: usize = 5 * 1024;
const TIMEOUT: Duration = Duration::from_secs(5);
/// Between the consent page and the answer. Not longer: an app may change its
/// addresses.
const KEEP: Duration = Duration::from_secs(10 * 60);
const MAX_KEPT: usize = 16;
/// An address that did not work is not asked again for this long.
const KEEP_FAILED: Duration = Duration::from_secs(10);
/// Requests under way for everybody together, and how long the next one waits
/// for a place. They cost a socket each, and each person has one at most.
const PLACES: usize = 8;
const WAIT: Duration = Duration::from_secs(2);
/// Requests one person can start in this time. Each goes to a host of their
/// choice, also when the next one replaces it a moment later.
const STARTS: usize = 10;
const STARTS_IN: Duration = Duration::from_secs(10);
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
    /// Ids that did not work, with what the person is told.
    failed: Mutex<VecDeque<(Instant, String, String)>>,
    places: Semaphore,
    /// Who is waiting for a document. A new request replaces the one before:
    /// dropping its sender ends it.
    waiting: Mutex<HashMap<String, oneshot::Sender<()>>>,
    /// When people started requests, for as long as that counts.
    started: Mutex<HashMap<String, Vec<Instant>>>,
}

impl Default for Clients {
    fn default() -> Self {
        Self {
            kept: Mutex::default(),
            failed: Mutex::default(),
            places: Semaphore::new(PLACES),
            waiting: Mutex::default(),
            started: Mutex::default(),
        }
    }
}

fn open<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Ends the wait of a person, also when they closed the page.
struct Waiting<'a> {
    clients: &'a Clients,
    person: &'a str,
    replaced: oneshot::Receiver<()>,
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.replaced.close();
        let mut waiting = open(&self.clients.waiting);
        // Unless somebody took the place, who then has a receiver that is open.
        if waiting.get(self.person).is_some_and(|own| own.is_closed()) {
            waiting.remove(self.person);
        }
    }
}

impl Clients {
    /// The app with this id, or a sentence for the person.
    pub(super) async fn get(
        &self,
        state: &AppState,
        person: &str,
        id: &str,
    ) -> Result<Arc<Client>, String> {
        let loopback = state.config.connect_test_allow_loopback;
        let url = parse_id(id, loopback).ok_or(say::APP_ADDRESS)?;
        if let Some(known) = self.find(id) {
            return known;
        }
        if !self.may_start(person) {
            return Err(say::MANY.to_owned());
        }
        let (own, replaced) = oneshot::channel();
        open(&self.waiting).insert(person.to_owned(), own);
        let mut waiting = Waiting {
            clients: self,
            person,
            replaced,
        };
        let host = url.host_str().unwrap_or_default();
        tokio::select! {
            _ = &mut waiting.replaced => Err(say::REPLACED.to_owned()),
            found = self.fetch(person, id, host, loopback) => found,
        }
    }

    fn may_start(&self, person: &str) -> bool {
        let mut started = open(&self.started);
        started.retain(|_, times| {
            times.retain(|at| at.elapsed() < STARTS_IN);
            !times.is_empty()
        });
        let times = started.entry(person.to_owned()).or_default();
        let may = times.len() < STARTS;
        if may {
            times.push(Instant::now());
        }
        may
    }

    async fn fetch(
        &self,
        person: &str,
        id: &str,
        host: &str,
        loopback: bool,
    ) -> Result<Arc<Client>, String> {
        let _place = match tokio::time::timeout(WAIT, self.places.acquire()).await {
            Ok(Ok(place)) => place,
            _ => return Err(say::MANY.to_owned()),
        };
        if let Some(known) = self.find(id) {
            return known;
        }
        let resolver = ResolverFor::person(Feature::Apps, person);
        let asked = send_with(
            id,
            "GET",
            &[("Accept", "application/json")],
            b"",
            HostPolicy::Open,
            loopback,
            &resolver,
            &LiveDial,
        );
        let found = match tokio::time::timeout(TIMEOUT, asked).await {
            Ok(Ok(reply)) if reply.status == 200 => read(id, host, &reply.body),
            Ok(Ok(_) | Err(HttpError::Egress(EgressError::TooLarge))) => {
                Err(say::no_document(host))
            }
            // Nobody asked the host, so there is nothing to remember.
            Ok(Err(HttpError::Busy)) => return Err(BUSY.to_owned()),
            _ => Err(say::unreachable(host)),
        };
        let now = Instant::now();
        match found {
            Ok(client) => {
                let client = Arc::new(client);
                push(&mut open(&self.kept), (now, Arc::clone(&client)));
                Ok(client)
            }
            Err(why) => {
                push(&mut open(&self.failed), (now, id.to_owned(), why.clone()));
                Err(why)
            }
        }
    }

    /// What is known about an id from a short time ago.
    fn find(&self, id: &str) -> Option<Result<Arc<Client>, String>> {
        let mut kept = open(&self.kept);
        kept.retain(|(at, _)| at.elapsed() < KEEP);
        if let Some((_, client)) = kept.iter().find(|(_, client)| client.id == id) {
            return Some(Ok(Arc::clone(client)));
        }
        drop(kept);
        let mut failed = open(&self.failed);
        failed.retain(|(at, ..)| at.elapsed() < KEEP_FAILED);
        let found = failed.iter().find(|(_, known, _)| known == id);
        found.map(|(.., why)| Err(why.clone()))
    }
}

fn push<T>(kept: &mut VecDeque<T>, one: T) {
    if kept.len() >= MAX_KEPT {
        kept.pop_front();
    }
    kept.push_back(one);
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

/// Host of the document behind an id. Empty for a key.
pub(super) fn source(id: &str) -> String {
    let url = Url::parse(id).ok();
    let host = url.as_ref().and_then(Url::host_str);
    host.unwrap_or_default().to_owned()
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

/// A name from elsewhere on one line, without characters that reorder text or
/// that nobody sees. Empty when no letter or digit is left to read.
pub(super) fn plain_name(raw: &str) -> String {
    let clean: String = raw
        .chars()
        .filter(|c| c.is_whitespace() || !(c.is_control() || unseen(*c)))
        .collect();
    let words: Vec<&str> = clean.split_whitespace().collect();
    let name: String = words.join(" ").chars().take(MAX_NAME).collect();
    match name.chars().any(char::is_alphanumeric) {
        true => name,
        false => String::new(),
    }
}

/// What Unicode calls "default ignorable", and the blank Braille pattern.
/// Several of these count as letters.
fn unseen(c: char) -> bool {
    matches!(c,
        '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
        | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}' | '\u{2800}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}'
        | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}' | '\u{1bca0}'..='\u{1bca3}'
        | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e0fff}')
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
        for name in ["Claude", "日本語", "Приложение", "4", "Café №1"] {
            assert_eq!(plain_name(name), name);
        }
        // Blank to a person, or nothing one could read out.
        for hidden in [
            '\u{3164}',
            '\u{115f}',
            '\u{1160}',
            '\u{ffa0}',
            '\u{ad}',
            '\u{34f}',
            '\u{180e}',
            '\u{17b4}',
            '\u{2800}',
            '\u{fe0f}',
            '\u{fff9}',
            '\u{1d173}',
            '\u{e0041}',
            '\u{e01ef}',
        ] {
            assert_eq!(plain_name(&format!("{hidden}{hidden}")), "", "{hidden:?}");
            assert_eq!(
                plain_name(&format!("Cla{hidden}ude")),
                "Claude",
                "{hidden:?}"
            );
        }
        for nothing in ["...", "- -", "\u{1f600}", "\u{301}\u{301}"] {
            assert_eq!(plain_name(nothing), "", "{nothing:?}");
        }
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
