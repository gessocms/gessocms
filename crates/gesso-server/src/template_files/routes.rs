//! `/sites/{site}/template-file`: take a file away, look at one, and use it.
//!
//! A file that somebody chose waits in the folder of uploads, one for each
//! person, until it is used or another one takes its place. What uploads leave
//! there is swept away after a day.

use super::export::{export, Wanted};
use super::open::{open, waiting_picture};
use super::place::{arrange, draw, place, Arranged, Placed};
use super::{Label, Note, Notes, TemplateFile, MAX_FILE};
use crate::auth::AuthUser;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp, Turn};
use crate::media::store::is_hash;
use crate::policy::Bypass;
use axum::extract::multipart::{Multipart, MultipartRejection};
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use gesso_core::content::validate_id;
use gesso_core::roles::Permission;
use gesso_db::{audit, DbError};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::io;
use std::path::PathBuf;
use std::time::Duration;
use tokio::sync::OwnedSemaphorePermit;

const BODY_OVERHEAD: usize = 64 * 1024;

pub(crate) fn router() -> Router<AppState> {
    let room = DefaultBodyLimit::max(MAX_FILE + BODY_OVERHEAD);
    Router::new()
        .route(
            "/sites/{site_id}/template-file",
            get(download).post(look_at).layer(room),
        )
        .route("/sites/{site_id}/template-file/contents", get(contents))
        .route("/sites/{site_id}/template-file/{file}", post(use_it))
        .route(
            "/sites/{site_id}/template-file/{file}/pages/{at}",
            get(preview),
        )
        .route(
            "/sites/{site_id}/template-file/{file}/pictures/{at}/{hash}",
            get(picture),
        )
}

/// What to put into a file. In the address, because a browser saves what a
/// link leads to.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ask {
    /// Ids, separated by commas. All pages without it.
    #[serde(default)]
    pages: String,
    #[serde(default)]
    look: bool,
    #[serde(default)]
    entries: bool,
    #[serde(default)]
    name: String,
    #[serde(default)]
    about: String,
    #[serde(default)]
    author: String,
    #[serde(default)]
    licence: String,
}

impl Ask {
    fn wanted(self, site: String) -> Res<Wanted> {
        let mut label = Label {
            name: self.name,
            about: self.about,
            author: self.author,
            licence: self.licence,
        };
        if label.name.trim().is_empty() {
            label.name = site;
        }
        label
            .tidy()
            .map_err(|field| Fail::field(field, "This is too long."))?;
        let ids = self.pages.split(',').filter(|id| !id.is_empty());
        let pages: Vec<String> = ids.map(str::to_owned).collect();
        if pages.len() > super::MAX_PAGES || pages.iter().any(|id| validate_id(id).is_err()) {
            return Err(Fail::field("pages", "These pages are not there."));
        }
        Ok(Wanted {
            label,
            pages,
            look: self.look,
            entries: self.entries,
        })
    }
}

/// What a file holds, in numbers and names.
#[derive(Serialize)]
struct Summary {
    template: Label,
    pages: Vec<Named>,
    parts: Vec<Named>,
    collections: Vec<Named>,
    forms: Vec<String>,
    pictures: usize,
    entries: usize,
    /// It brings a theme that the site could take over.
    look: bool,
    /// Bytes of the file.
    size: usize,
    notes: Vec<Note>,
}

#[derive(Serialize)]
struct Named {
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    slug: Option<String>,
}

impl Named {
    fn new(name: &str, slug: Option<&str>) -> Self {
        Self {
            name: name.to_owned(),
            slug: slug.map(str::to_owned),
        }
    }
}

impl Summary {
    fn of_file(file: &TemplateFile, size: usize, notes: Notes) -> Self {
        let pages = file.pages.iter();
        let collections = file.collections.iter();
        Self {
            template: file.template.clone(),
            pages: pages
                .map(|page| Named::new(&page.title, Some(&page.slug)))
                .collect(),
            parts: (file.parts.iter())
                .map(|part| Named::new(&part.title, None))
                .collect(),
            entries: collections.clone().map(|c| c.items.len()).sum(),
            collections: collections.map(|c| Named::new(&c.name, None)).collect(),
            forms: file.forms.iter().map(|form| form.title.clone()).collect(),
            pictures: file.pictures.len(),
            look: file.look.is_some(),
            size,
            notes: notes.list(),
        }
    }

    fn of_arranged(template: Label, arranged: Arranged, size: usize, notes: Notes) -> Self {
        let built = arranged.built;
        let named = |pages: &[gesso_core::content::Page]| {
            let pages = pages.iter();
            pages
                .map(|page| Named::new(&page.title, page.has_address().then_some(&page.slug)))
                .collect()
        };
        Self {
            template,
            pages: named(&built.pages),
            parts: named(&built.parts),
            collections: (built.collections.iter())
                .map(|(collection, _)| Named::new(&collection.name, None))
                .collect(),
            forms: built.forms.iter().map(|form| form.title.clone()).collect(),
            pictures: built.pictures.len(),
            entries: built.items.len(),
            look: built.look.is_some(),
            size,
            notes: notes.list(),
        }
    }
}

async fn site_name(state: &AppState, site: &str) -> Res<String> {
    validate_id(site).map_err(|_| ApiError::not_found())?;
    let site = gesso_db::sites::get(&state.pool, site).await?;
    Ok(site.ok_or_else(ApiError::not_found)?.name)
}

/// Building or reading a file takes memory, so one at a time, like an import.
async fn slot(state: &AppState) -> Result<OwnedSemaphorePermit, ApiError> {
    let slot = state.import_slots.clone().acquire_owned();
    tokio::time::timeout(Duration::from_secs(5), slot)
        .await
        .map_err(|_| ApiError::busy())?
        .map_err(|_| ApiError::internal())
}

/// What a file of these pages would hold, and what it would leave out.
async fn contents(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(site): Path<String>,
    Query(ask): Query<Ask>,
) -> Res<Json<Summary>> {
    user.require(Permission::Design)?;
    let wanted = ask.wanted(site_name(&state, &site).await?)?;
    let _slot = slot(&state).await?;
    let made = export(&state, &site, wanted).await?;
    let size = made.zip.len();
    Ok(Json(Summary::of_file(&made.file, size, made.notes)))
}

async fn download(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(site): Path<String>,
    Query(ask): Query<Ask>,
) -> Res<Response> {
    user.require(Permission::Design)?;
    let wanted = ask.wanted(site_name(&state, &site).await?)?;
    let name = gesso_core::content::address::slug_or(&wanted.label.name, "template");
    let _slot = slot(&state).await?;
    let made = export(&state, &site, wanted).await?;
    let ip = ip.to_string();
    let mut tx = user.begin(&state.pool).await?;
    audit::record(
        &mut *tx,
        "template.export",
        Some(&user.0.user_id),
        Some(&site),
        Some(&ip),
        Some(&made.file.template.name),
    )
    .await?;
    tx.commit().await.map_err(DbError::from)?;
    let named = format!("attachment; filename=\"{name}.gesso.zip\"");
    let named = HeaderValue::from_str(&named).map_err(|_| ApiError::internal())?;
    let headers = [
        (
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/zip"),
        ),
        (header::CONTENT_DISPOSITION, named),
        (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
    ];
    Ok((headers, made.zip).into_response())
}

/// Where the file of this person waits.
fn waiting(state: &AppState, user: &AuthUser) -> PathBuf {
    let whose = crate::media::content_hash(user.0.user_id.as_bytes());
    let prefix = crate::media::upload::SPOOL_PREFIX;
    let name = format!("{prefix}template-{}.zip", &whose[..32]);
    state.media.spool_dir.join(name)
}

/// The file somebody chose before, when it is still that one.
async fn waited(state: &AppState, user: &AuthUser, file: &str) -> Res<Vec<u8>> {
    let gone = || ApiError::conflict("Choose the file again. It was here too long.");
    if !is_hash(file) {
        return Err(ApiError::not_found().into());
    }
    let bytes = match tokio::fs::read(waiting(state, user)).await {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(gone().into()),
        Err(e) => return Err(broken(&e).into()),
    };
    if crate::media::content_hash(&bytes) != file {
        return Err(gone().into());
    }
    Ok(bytes)
}

fn broken(e: &io::Error) -> ApiError {
    tracing::error!(error = %e, "a template file could not be kept");
    ApiError::internal()
}

fn may_use(user: &AuthUser) -> Result<(), ApiError> {
    user.require(Permission::Design)?;
    user.require(Permission::Edit)
}

/// The file as it is, and what it would be on this site.
async fn opened(
    state: &AppState,
    site: &str,
    bytes: &[u8],
    look: bool,
) -> Res<(Label, Arranged, Notes)> {
    let mut notes = Notes::default();
    let opened = open(bytes, &state.media.limits, &mut notes)?;
    let label = opened.file.template.clone();
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let arranged = arrange(&mut conn, site, opened, look, &mut notes).await?;
    Ok((label, arranged, notes))
}

#[derive(Serialize)]
struct Looked {
    /// Names the file in the requests that follow.
    file: String,
    #[serde(flatten)]
    holds: Summary,
    /// Hosts, mail addresses and phone numbers that its links lead to.
    leads_to: Vec<String>,
    /// Services that show something of theirs on its pages.
    shows: Vec<String>,
}

/// Check a file and say what it holds. Nothing of it is on the site yet.
async fn look_at(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(site): Path<String>,
    multipart: Result<Multipart, MultipartRejection>,
) -> Res<Json<Looked>> {
    may_use(&user)?;
    site_name(&state, &site).await?;
    let mut parts = multipart.map_err(|_| ApiError::bad_request("expected a multipart upload"))?;
    let _slot = slot(&state).await?;
    let mut file = None;
    let mut fields = 0;
    while let Some(field) = parts.next_field().await.map_err(|e| unread(&e))? {
        fields += 1;
        if fields > 4 {
            return Err(ApiError::bad_request("too many form fields").into());
        }
        if field.name() == Some("file") {
            let bytes = field.bytes().await.map_err(|e| unread(&e))?;
            if bytes.len() > MAX_FILE {
                return Err(ApiError::payload_too_large().into());
            }
            file = Some(bytes);
        }
    }
    let file = file.ok_or_else(|| ApiError::bad_request("a `file` part is required"))?;
    let (label, arranged, notes) = opened(&state, &site, &file, false).await?;
    let to = waiting(&state, &user);
    let folder = &state.media.spool_dir;
    tokio::fs::create_dir_all(folder)
        .await
        .map_err(|e| broken(&e))?;
    tokio::fs::write(&to, &file).await.map_err(|e| broken(&e))?;
    let most = |names: &BTreeSet<String>| names.iter().take(1000).cloned().collect();
    let (leads_to, shows) = (most(&arranged.built.leads_to), most(&arranged.built.shows));
    Ok(Json(Looked {
        file: crate::media::content_hash(&file),
        holds: Summary::of_arranged(label, arranged, file.len(), notes),
        leads_to,
        shows,
    }))
}

fn unread(e: &axum::extract::multipart::MultipartError) -> ApiError {
    match e.status() {
        StatusCode::PAYLOAD_TOO_LARGE => ApiError::payload_too_large(),
        _ => ApiError::bad_request("malformed multipart body"),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct With {
    /// With the look of the template instead of that of the site.
    #[serde(default)]
    look: bool,
}

/// One of its pages as visitors would get it.
async fn preview(
    State(state): State<AppState>,
    _turn: Turn,
    Extension(user): Extension<AuthUser>,
    Path((site, file, at)): Path<(String, String, usize)>,
    Query(with): Query<With>,
) -> Res<Response> {
    may_use(&user)?;
    site_name(&state, &site).await?;
    let _slot = slot(&state).await?;
    let bytes = waited(&state, &user, &file).await?;
    let (_, arranged, _) = opened(&state, &site, &bytes, with.look).await?;
    let folder = format!("/api/editor/sites/{site}/template-file/{file}/pictures/");
    let html = draw(&arranged, at, &folder)?;
    let policy = preview_policy(&state.config.origin, &folder);
    let policy = HeaderValue::from_str(&policy).map_err(|_| ApiError::internal())?;
    let fixed = HeaderValue::from_static;
    let headers = [
        (header::CONTENT_SECURITY_POLICY, policy),
        (header::X_FRAME_OPTIONS, fixed("SAMEORIGIN")),
        (header::CACHE_CONTROL, fixed("no-store")),
    ];
    Ok((headers, Html(html)).into_response())
}

/// Like that of a starter: nothing runs, and nothing loads but the pictures of
/// this file. They ask who is there, so the page has the origin of the editor,
/// as the preview of a draft has.
fn preview_policy(origin: &str, folder: &str) -> String {
    format!(
        "default-src 'none'; img-src data: {origin}{folder}; style-src 'unsafe-inline'; \
         frame-ancestors 'self'; sandbox allow-same-origin"
    )
}

/// A picture of the file that waits. Its hash is in the address, so whatever
/// comes from there is that picture, also when another file has taken the place.
async fn picture(
    State(state): State<AppState>,
    _turn: Turn,
    Extension(user): Extension<AuthUser>,
    Path((_, _, at, hash)): Path<(String, String, usize, String)>,
) -> Res<Response> {
    may_use(&user)?;
    let (from, limits) = (waiting(&state, &user), state.media.limits);
    let found = tokio::task::spawn_blocking(move || {
        waiting_picture(std::fs::File::open(from).ok()?, at, &hash, &limits)
    });
    let found = found.await.map_err(|_| ApiError::internal())?;
    let (mime, policy, bytes) = found.ok_or_else(ApiError::not_found)?;
    let headers = [
        (header::CONTENT_TYPE, mime),
        // As in the library: a drawing that is opened by itself runs nothing.
        (
            header::CONTENT_SECURITY_POLICY,
            policy.unwrap_or("default-src 'none'; sandbox"),
        ),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::CACHE_CONTROL, "private, max-age=600"),
    ];
    Ok((headers, bytes).into_response())
}

impl WireBody for With {
    const MAX_BYTES: usize = 1024;
    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

/// Put it on the site.
async fn use_it(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path((site, file)): Path<(String, String)>,
    Wire(with): Wire<With>,
) -> Res<(StatusCode, Json<Placed>)> {
    may_use(&user)?;
    site_name(&state, &site).await?;
    let slot = slot(&state).await?;
    let bytes = waited(&state, &user, &file).await?;
    // It goes on when the browser does not wait, and never stops half way.
    let task = tokio::spawn(async move {
        let _slot = slot;
        let opened = open(&bytes, &state.media.limits, &mut Notes::default())?;
        let ip = ip.to_string();
        let done = place(&state, (&user, &ip), &bypass, &site, opened, with.look).await?;
        let _ = tokio::fs::remove_file(waiting(&state, &user)).await;
        Ok::<_, Fail>(done)
    });
    let done = task.await.map_err(|_| ApiError::internal())??;
    Ok((StatusCode::CREATED, Json(done)))
}
