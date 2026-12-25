//! Where the file of an add-on comes from, and where it waits until somebody
//! has read what it brings.

use super::routes::MAX_FILE;
use crate::auth::AuthUser;
use crate::http::wire::{Fail, Res};
use crate::http::{ApiError, AppState};
use crate::import::migrate::{fetch_now_from, FetchError};
use crate::media::store::is_hash;
use gesso_core::content::new_id;
use gesso_db::addons::hash;
use serde::Deserialize;
use std::collections::BTreeSet;
use std::io;
use std::path::PathBuf;
use std::str::FromStr;
use url::Url;

/// The hosts that add-ons may be loaded from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Hosts {
    /// Any public one that somebody names.
    #[default]
    Any,
    Only(BTreeSet<String>),
}

impl FromStr for Hosts {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let names = text
            .split(',')
            .map(str::trim)
            .filter(|name| !name.is_empty());
        let names: BTreeSet<String> = names.map(str::to_ascii_lowercase).collect();
        if names.is_empty() {
            return Ok(Self::Any);
        }
        if names.iter().eq(["none"]) {
            return Ok(Self::Only(BTreeSet::new()));
        }
        let is_host = |name: &&String| {
            let url = Url::parse(&format!("https://{name}/")).ok();
            url.and_then(|url| url.host_str().map(str::to_owned))
                .as_ref()
                == Some(name)
        };
        match names.iter().find(|name| !is_host(name)) {
            Some(name) => Err(format!("{name} is not the name of a host")),
            None => Ok(Self::Only(names)),
        }
    }
}

impl Hosts {
    /// Whether any address can be used at all.
    pub(super) fn is_open(&self) -> bool {
        !matches!(self, Self::Only(names) if names.is_empty())
    }
}

/// Load a file that somebody asked for. `at` names the field with the address.
pub(super) async fn load(state: &AppState, at: &str, address: &str, max: u64) -> Res<Vec<u8>> {
    let refused = |message: String| Fail::field(at.to_owned(), message);
    let hosts = match &state.config.addon_hosts {
        Hosts::Any => BTreeSet::new(),
        Hosts::Only(names) if names.is_empty() => {
            return Err(refused(
                "This server does not load add-ons from the web. Choose a file instead.".into(),
            ))
        }
        Hosts::Only(names) => names.clone(),
    };
    let loopback = state.config.import_test_allow_loopback;
    let url = Url::parse(address.trim()).ok();
    let url = url.filter(|url| url.scheme() == "https" || loopback);
    let Some(url) = url else {
        return Err(refused("Use an address that starts with https://.".into()));
    };
    let folder = Folder(state.media.spool_dir.join(format!("look-{}", new_id())));
    let got = fetch_now_from(hosts, url.as_str(), &folder.0, max, loopback).await;
    let path = got.map_err(|why| refused(sentence(&why)))?;
    let bytes = tokio::fs::read(path).await;
    Ok(bytes.map_err(|error| broken(&error))?)
}

/// Gone when the answer is sent, whatever happened.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn sentence(why: &FetchError) -> String {
    match why {
        FetchError::Host(host) => {
            format!("This server does not load add-ons from {host}.")
        }
        FetchError::Status(code) => {
            format!("There is no file at this address. It answered {code}.")
        }
        FetchError::Shut => "The demo contacts nobody.".into(),
        // It tells about an old site there, or about the library.
        FetchError::Total | FetchError::Type | FetchError::Archive | FetchError::Disk(_) => {
            "The file could not be loaded.".into()
        }
        other => other.to_string(),
    }
}

/// Where a newer version is, as its author announces it.
#[derive(Deserialize)]
pub(super) struct Newest {
    pub version: String,
    pub address: String,
    pub sha256: String,
}

/// 64 hexadecimal digits, however somebody copied them.
pub(super) fn sha256(text: &str) -> Option<String> {
    let text = text.trim().to_ascii_lowercase();
    is_hash(&text).then_some(text)
}

/// Where the file of this person waits. What stays there is swept away after a
/// day, with what uploads leave.
fn waiting(state: &AppState, user: &AuthUser) -> PathBuf {
    let whose = hash(user.0.user_id.as_bytes());
    let prefix = crate::media::upload::SPOOL_PREFIX;
    state
        .media
        .spool_dir
        .join(format!("{prefix}addon-{}.json", &whose[..32]))
}

pub(super) async fn wait(state: &AppState, user: &AuthUser, file: &[u8]) -> Result<(), ApiError> {
    let folder = &state.media.spool_dir;
    let made = tokio::fs::create_dir_all(folder).await;
    made.map_err(|error| broken(&error))?;
    let written = tokio::fs::write(waiting(state, user), file).await;
    written.map_err(|error| broken(&error))
}

/// The file somebody looked at, when it is still that one.
pub(super) async fn waited(state: &AppState, user: &AuthUser, file: &str) -> Res<Vec<u8>> {
    let gone = || ApiError::conflict("Choose the file again. It was here too long.");
    if !is_hash(file) {
        return Err(ApiError::not_found().into());
    }
    let bytes = match tokio::fs::read(waiting(state, user)).await {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(gone().into()),
        Err(e) => return Err(broken(&e).into()),
    };
    match bytes.len() <= MAX_FILE && hash(&bytes) == file {
        true => Ok(bytes),
        false => Err(gone().into()),
    }
}

fn broken(error: &io::Error) -> ApiError {
    tracing::error!(%error, "the file of an add-on could not be kept");
    ApiError::internal()
}
