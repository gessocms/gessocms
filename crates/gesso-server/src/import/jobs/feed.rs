//! Fetch a feed by its address, or by the address of the page that names it. A
//! WordPress site says more than its feed, so that is asked instead.

use super::{folder, Stop, SOURCE};
use crate::http::AppState;
use crate::import::html;
use crate::import::migrate::{fetch_document, FetchError};
use gesso_db::imports::Job;
use std::io::Read;
use std::path::PathBuf;
use url::Url;

const MAX_FEED: u64 = 50 * 1024 * 1024;
/// Where a web page names its feed.
const HEAD: u64 = 512 * 1024;

pub(super) async fn fetch(state: &AppState, job: &Job) -> Result<(), Stop> {
    let dir = folder(state, &job.id);
    let mut address = job.source.clone();
    for is_first in [true, false] {
        let path = get(state, &dir, &address).await?;
        let from = path.clone();
        let at = Url::parse(&address).ok();
        let found = tokio::task::spawn_blocking(move || look(&from, at.as_ref())).await;
        match found {
            Ok(Ok(Found::Feed)) => {
                let kept = tokio::fs::rename(&path, dir.join(SOURCE)).await;
                return kept.map_err(|e| {
                    tracing::error!(error = %e, "feed cannot be kept");
                    Stop::problem("The feed could not be saved on the server.")
                });
            }
            Ok(Ok(Found::WordPress(door, page))) if is_first => {
                return super::public::fetch(state, job, door, &page).await;
            }
            Ok(Ok(Found::Page(Some(link)))) if is_first => {
                let base = Url::parse(&address).ok();
                let next = base.and_then(|b| b.join(&link).ok());
                address = next.map(String::from).ok_or_else(nothing)?;
            }
            _ => return Err(nothing()),
        }
    }
    Err(nothing())
}

fn nothing() -> Stop {
    Stop::problem("There is no feed at this address, and the page there does not name one.")
}

async fn get(state: &AppState, dir: &std::path::Path, address: &str) -> Result<PathBuf, Stop> {
    fetch_document(
        address,
        dir,
        MAX_FEED,
        state.config.import_test_allow_loopback,
    )
    .await
    .map_err(|e| match e {
        FetchError::Status(404 | 410) => {
            Stop::problem("There is nothing at this address. Check it, and try again.")
        }
        e => Stop::problem(format!("The feed could not be fetched. {e}")),
    })
}

enum Found {
    Feed,
    /// A web page, with the feed it names.
    Page(Option<String>),
    /// A page of WordPress: where it answers, and the page.
    WordPress(Url, String),
}

fn look(path: &std::path::Path, at: Option<&Url>) -> std::io::Result<Found> {
    let mut head = Vec::new();
    std::fs::File::open(path)?
        .take(HEAD)
        .read_to_end(&mut head)?;
    let text = String::from_utf8_lossy(&head);
    let start = clip_start(&text);
    // Encodings with two bytes for each letter are only used by feeds.
    if head.contains(&0)
        || ["<rss", "<feed", "<rdf:RDF"]
            .iter()
            .any(|t| start.contains(t))
    {
        return Ok(Found::Feed);
    }
    let page = html::parse_document(&text);
    if let Some(door) = at.and_then(|at| super::public::door(&page, at)) {
        return Ok(Found::WordPress(door, text.into_owned()));
    }
    Ok(Found::Page(html::feed_link(&page)))
}

fn clip_start(text: &str) -> &str {
    super::clip(text.trim_start(), 4096)
}
