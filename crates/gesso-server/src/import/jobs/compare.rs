//! The old page and the new one beside each other: what the old one says and the
//! new one does not, and what a browser has to load for each. The old site is
//! asked when somebody wants to see it, never by itself.

use super::folder;
use crate::auth::{AuthUser, Part};
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, Turn};
use crate::import::migrate::{fetch_now, words, FetchError};
use crate::publish;
use axum::extract::{Path, State as Shared};
use axum::{Extension, Json};
use gesso_core::content::{new_id, Target};
use gesso_db::imports::{self, Outcome, State, Step};
use gesso_db::{media, DbError};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use std::time::Duration;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use url::Url;

const MAX_PAGE: u64 = 8 * 1024 * 1024;
const MAX_FILE: u64 = 8 * 1024 * 1024;
/// More files of one page are not weighed.
const MAX_FILES: usize = 60;
const AT_ONCE: usize = 6;
/// The files of a page have this long together.
const PATIENCE: Duration = Duration::from_secs(25);
const MAX_LINES: usize = 400;

/// Comparisons of the whole server at a time.
static TURNS: Semaphore = Semaphore::const_new(2);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Which {
    /// The page or item the import made.
    id: String,
}

impl WireBody for Which {
    const MAX_BYTES: usize = 1024;

    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

#[derive(Serialize)]
struct Line {
    text: String,
    is_missing: bool,
}

#[derive(Default, Serialize)]
struct Weight {
    bytes: u64,
    files: usize,
    /// Files that did not come, or that were too many to ask for.
    unknown: usize,
}

#[derive(Serialize)]
struct Old {
    url: String,
    /// Why there is nothing to see.
    #[serde(skip_serializing_if = "Option::is_none")]
    problem: Option<String>,
    lines: Vec<Line>,
    missing: usize,
    weight: Option<Weight>,
}

#[derive(Serialize)]
pub(super) struct Compared {
    old: Option<Old>,
    weight: Weight,
}

/// The old address of what an import made, from its report.
fn old_url(report: Option<&str>, id: &str) -> Option<Url> {
    let report: Value = serde_json::from_str(report?).ok()?;
    let page = report["pages"].as_array()?.iter().find(|p| p["id"] == id)?;
    let url = Url::parse(page["old"].as_str()?).ok()?;
    matches!(url.scheme(), "http" | "https").then_some(url)
}

pub(super) async fn compare(
    Shared(state): Shared<AppState>,
    Extension(user): Extension<AuthUser>,
    Part(reach): Part,
    _turn: Turn,
    Path(id): Path<String>,
    Wire(which): Wire<Which>,
) -> Res<Json<Compared>> {
    let job = super::routes::find(&state, &user, &id).await?;
    if job.state != State::Done {
        return Err(ApiError::conflict("This import is not done yet.").into());
    }
    let made = imports::entries(&state.pool, &id).await?;
    let made = made
        .iter()
        .find(|e| e.target_id.as_deref() == Some(&which.id) && e.outcome == Outcome::Done);
    let target = match made.map(|e| e.step) {
        Some(Step::Page) => Target::page(&which.id),
        Some(Step::Item) => Target::item(&which.id),
        _ => return Err(ApiError::not_found().into()),
    };
    let html = publish::draft_html(&state, &reach, &target).await?;
    let _turn = TURNS.try_acquire().map_err(|_| {
        ApiError::conflict("Other pages are being compared right now. Try again in a moment.")
    })?;
    let weight = own_weight(&state, &html).await?;
    let old = match old_url(job.report.as_deref(), &which.id) {
        Some(url) => Some(ask(&state, &id, url, html).await?),
        None => None,
    };
    Ok(Json(Compared { old, weight }))
}

/// A page of this site is one file with its pictures.
async fn own_weight(state: &AppState, html: &str) -> Result<Weight, DbError> {
    let files = words::files_of(html);
    let name = |src: &String| {
        let name = src.split("/media/").nth(1)?;
        Some(name.get(..name.find(['.', '-'])?)?.to_owned())
    };
    let ids: Vec<String> = files.iter().filter_map(name).collect();
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    let known = media::get_many(&state.pool, &ids).await?;
    let pictures: u64 = known.values().map(|m| m.bytes.max(0) as u64).sum();
    Ok(Weight {
        bytes: html.len() as u64 + pictures,
        files: 1 + files.len(),
        unknown: files.len().saturating_sub(known.len()),
    })
}

async fn ask(state: &AppState, job: &str, url: Url, new: String) -> Res<Old> {
    let dir = folder(state, job).join(format!("compare-{}", new_id()));
    let answer = asked(state, &dir, &url, new).await;
    // Nothing of it stays.
    if let Err(e) = tokio::fs::remove_dir_all(&dir).await {
        tracing::debug!(error = %e, "nothing to clear after a comparison");
    }
    answer
}

async fn asked(state: &AppState, dir: &std::path::Path, url: &Url, new: String) -> Res<Old> {
    let mut old = Old {
        url: url.to_string(),
        problem: None,
        lines: Vec::new(),
        missing: 0,
        weight: None,
    };
    let loopback = state.config.import_test_allow_loopback;
    let page = match fetch_now(url.as_str(), dir, MAX_PAGE, loopback).await {
        Ok(path) => read(path).await?,
        Err(e) => {
            old.problem = Some(format!("The old page did not come. {e}"));
            return Ok(old);
        }
    };
    let mut weight = Weight {
        bytes: page.len() as u64,
        files: 1,
        unknown: 0,
    };
    let html = String::from_utf8_lossy(&page).into_owned();
    let work = tokio::task::spawn_blocking(move || {
        let mut said = words::Said::default();
        said.html(&new);
        let own = words::own_lines(&html);
        let gone: std::collections::HashSet<String> = said.missing(&own).into_iter().collect();
        let line = |text: String| {
            let text: String = text.chars().take(400).collect();
            Line {
                is_missing: gone.contains(&text),
                text,
            }
        };
        let lines: Vec<Line> = own.into_iter().take(MAX_LINES).map(line).collect();
        (lines, gone.len(), words::files_of(&html))
    });
    let (lines, missing, files) = work.await.map_err(|e| {
        tracing::error!(error = %e, "a page could not be compared");
        Fail::from(ApiError::internal())
    })?;
    (old.lines, old.missing) = (lines, missing);
    let files: Vec<Url> = files.iter().filter_map(|f| url.join(f).ok()).collect();
    weight.files += files.len();
    weight.unknown = files.len();
    let mut files = files.into_iter().take(MAX_FILES);
    let mut asked = JoinSet::new();
    let until = tokio::time::Instant::now() + PATIENCE;
    loop {
        while asked.len() < AT_ONCE {
            let Some(file) = files.next() else { break };
            asked.spawn(size(file, dir.join(new_id()), loopback));
        }
        // Whatever is still on its way when time is up ends with the set.
        let Ok(Some(done)) = tokio::time::timeout_at(until, asked.join_next()).await else {
            break;
        };
        if let Ok(Ok(size)) = done {
            weight.bytes += size;
            weight.unknown -= 1;
        }
    }
    asked.shutdown().await;
    old.weight = Some(weight);
    Ok(old)
}

async fn size(url: Url, dir: PathBuf, loopback: bool) -> Result<u64, FetchError> {
    let path = fetch_now(url.as_str(), &dir, MAX_FILE, loopback).await?;
    let size = tokio::fs::metadata(&path).await.map_or(0, |m| m.len());
    let _ = tokio::fs::remove_file(&path).await;
    Ok(size)
}

async fn read(path: PathBuf) -> Res<Vec<u8>> {
    tokio::fs::read(path).await.map_err(|e| {
        tracing::error!(error = %e, "a page that came cannot be read");
        ApiError::internal().into()
    })
}
