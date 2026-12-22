//! `gesso publish --out dist`: render every published page of a site to static
//! HTML with inline, per-page CSS, plus `404.html`, `sitemap.xml`, `robots.txt` and the
//! media files the pages use.
//!
//! - Reads only published content (`gesso_db::published`).
//! - Collection lists are expanded at publish time: one query per listed
//!   collection, never one per item.
//! - Rendering is `gesso_render`: escaping, rich-text sanitizing, URL and CSS
//!   allowlists, no JavaScript. This module maps data and guards paths.
//! - The site is built in a staging folder and swapped in (see [`out_dir`]).
//!
//! Also the editor routes that publish and unpublish a page.

mod address;
mod approval;
pub(crate) mod archive;
mod build;
mod jobs;
mod media;
mod out_dir;
mod redirects;
pub(crate) mod schedule;
#[cfg(test)]
mod tests;

use crate::auth::AuthUser;
use crate::config::Config;
use crate::http::{ApiError, AppState};
use axum::extract::{Path as UrlPath, State};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use gesso_core::content::{validate_id, validate_slug, Site};
use gesso_db::published;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub use address::parse_public_url;
pub(crate) use address::{configured, language, parse_language, public_url, LANG_KEY, URL_KEY};
pub use build::{publish_site, MAX_LIST_ITEMS};
pub use jobs::Rebuild;
pub(crate) use jobs::{export_and_deploy, start};
pub(crate) use redirects::redirect;

/// Flags for `gesso publish`.
#[derive(Debug, Clone, clap::Args)]
pub struct PublishArgs {
    /// Output folder. Created if missing; if it exists it must be empty or
    /// come from an earlier publish. Must not overlap the data folder.
    #[arg(long, value_name = "DIR")]
    pub out: PathBuf,

    /// Site id or domain. Optional when the database holds one site.
    #[arg(long)]
    pub site: Option<String>,

    /// Public origin for canonical URLs, sitemap.xml and robots.txt, like
    /// `https://example.com`. Default: the Public URL in the site's settings,
    /// else `GESSO_SITE_URL`, else the site's domain. While none of them is
    /// set, canonical links and the sitemap are left out.
    #[arg(long)]
    pub base_url: Option<String>,

    /// Indent the HTML (bigger files; easier to read and diff).
    #[arg(long)]
    pub pretty: bool,
}

/// Publish failure. Messages never include page content.
#[derive(Debug, thiserror::Error)]
pub enum PublishError {
    #[error("{0}")]
    OutDir(String),
    #[error("another publish is running for {0}; try again when it finishes")]
    Busy(String),
    #[error("no site in the database")]
    NoSite,
    #[error("site {0:?} not found")]
    SiteNotFound(String),
    #[error("the database holds several sites; pass --site <id or domain>")]
    AmbiguousSite,
    #[error("invalid or conflicting redirect source {0:?}")]
    Redirect(String),
    #[error("page slug {0:?} is not safe to publish")]
    Slug(String),
    #[error(transparent)]
    Render(#[from] gesso_render::RenderError),
    #[error("database: {0}")]
    Db(#[from] gesso_db::DbError),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
}

/// What a publish did.
#[derive(Debug, Clone)]
pub struct PublishReport {
    pub site_id: String,
    pub out: PathBuf,
    pub pages: usize,
    /// Pages that had to be rendered; the others were reused as they are.
    pub rendered: usize,
    /// `false` when the output was already exactly this site.
    pub changed: bool,
    /// Files of the site, relative to `out`, sorted.
    pub files: Vec<String>,
}

/// Inputs to [`publish_site`].
pub struct PublishRequest<'a> {
    pub out: &'a Path,
    pub site: Option<&'a str>,
    pub base_url: Option<&'a str>,
    /// Public address when neither `base_url` nor the site's settings have one.
    pub default_url: Option<&'a str>,
    pub pretty: bool,
    /// Paths `out` must not overlap (data folder, database file).
    pub protected: Vec<PathBuf>,
    /// Media library folder; `None` renders images without `srcset`.
    pub media_dir: Option<PathBuf>,
    /// Reuse unchanged pages of the last publish. Keeps a small cache file
    /// next to `out`.
    pub incremental: bool,
}

/// `gesso publish`: open the database, publish, print a summary.
pub async fn run_cli(config: &Config, args: PublishArgs) -> Result<(), Box<dyn std::error::Error>> {
    let mut protected = vec![config.data_dir.clone()];
    if let Some(file) = sqlite_file(&config.database_url()) {
        if !file.is_file() {
            return Err(format!("no database at {}", file.display()).into());
        }
        protected.push(file);
    }
    let pool = gesso_db::connect(&config.database_url()).await?;
    let report = publish_site(
        &pool,
        PublishRequest {
            out: &args.out,
            site: args.site.as_deref(),
            base_url: args.base_url.as_deref(),
            default_url: config.site_url.as_deref(),
            pretty: args.pretty,
            protected,
            media_dir: Some(config.media_dir()),
            incremental: false,
        },
    )
    .await?;
    if report.pages == 0 {
        eprintln!("warning: the site has no published pages");
    }
    println!(
        "published {} page(s), {} file(s) to {}",
        report.pages,
        report.files.len(),
        report.out.display()
    );
    Ok(())
}

fn sqlite_file(url: &str) -> Option<PathBuf> {
    let rest = url.strip_prefix("sqlite://")?;
    let path = rest.split('?').next()?;
    if path.is_empty() || path.contains(":memory:") {
        return None;
    }
    Some(PathBuf::from(path))
}

async fn resolve_site(pool: &sqlx::SqlitePool, wanted: Option<&str>) -> Result<Site, PublishError> {
    let sites = gesso_db::sites::list(pool).await?;
    match wanted {
        Some(w) => sites
            .into_iter()
            .find(|s| s.id == w || s.domain.eq_ignore_ascii_case(w))
            .ok_or_else(|| PublishError::SiteNotFound(w.to_owned())),
        None => {
            let mut it = sites.into_iter();
            match (it.next(), it.next()) {
                (Some(site), None) => Ok(site),
                (None, _) => Err(PublishError::NoSite),
                _ => Err(PublishError::AmbiguousSite),
            }
        }
    }
}

/// Device names some filesystems and sync tools refuse as folder names.
const RESERVED: &[&str] = &[
    "aux", "con", "nul", "prn", "com0", "com1", "com2", "com3", "com4", "com5", "com6", "com7",
    "com8", "com9", "lpt0", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
    // Our own top-level output names.
    "media", // `GET /api/v1/pages/index` is the home page (published slug `""`).
    "index",
];

/// One folder directly under the output: the core slug rule (`[a-z0-9-]`, no
/// leading/trailing `-`, at most 64 bytes, empty = home) minus reserved names.
/// `..`, `/`, `\`, `%2e`, NUL and absolute paths fail by construction.
/// The editor slug check keeps the same reserved list.
pub fn is_publishable_slug(slug: &str) -> bool {
    validate_slug(slug, true).is_ok() && !RESERVED.contains(&slug)
}

/// Path of a page on the live site.
fn path_of(slug: &str) -> String {
    if slug.is_empty() {
        "/".into()
    } else {
        format!("/{slug}/")
    }
}

/// Run `work` for every item on several threads, keeping the order.
pub(crate) fn parallel<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    /// Fewer items than this per thread are not worth starting one for.
    const MIN_PER_THREAD: usize = 32;
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let threads = cores.min(8).min(items.len() / MIN_PER_THREAD);
    if threads < 2 {
        return items.iter().map(work).collect();
    }
    let work = &work;
    std::thread::scope(|scope| {
        let running: Vec<_> = items
            .chunks(items.len().div_ceil(threads))
            .map(|chunk| scope.spawn(move || chunk.iter().map(work).collect::<Vec<R>>()))
            .collect();
        running
            .into_iter()
            .flat_map(|t| t.join().unwrap_or_else(|p| std::panic::resume_unwind(p)))
            .collect()
    })
}

/// Editor routes: `POST /pages/{id}/publish` and `/unpublish`, merged under
/// the editor session guard and CSRF check.
pub fn editor_routes() -> Router<AppState> {
    Router::new()
        .route("/pages/{id}/publish", post(publish_page))
        .route("/pages/{id}/unpublish", post(unpublish_page))
        .route("/pages/{id}/home", post(make_home))
        .route("/pages/{id}/live", get(live_page))
        .merge(archive::routes())
        .merge(jobs::routes())
        .merge(schedule::routes())
        .merge(approval::routes())
}

/// The guard already requires a write role for POST; check again here so the
/// route fails closed if it is ever mounted elsewhere.
fn require_writer(user: Option<Extension<AuthUser>>) -> Result<AuthUser, ApiError> {
    let Some(Extension(user)) = user else {
        return Err(ApiError::unauthorized());
    };
    if !user.0.role.can_edit() {
        return Err(ApiError::forbidden("not allowed"));
    }
    Ok(user)
}

async fn publish_page(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    UrlPath(id): UrlPath<String>,
) -> Result<Json<Value>, ApiError> {
    let user = require_writer(user)?;
    validate_id(&id).map_err(|_| ApiError::not_found())?;
    let draft = gesso_db::pages::get(&state.pool, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    // A reserved slug publishes here and then fails `gesso publish`, which
    // refuses to write `media/`, `con/`, or `index.html` over the home page.
    if !is_publishable_slug(&draft.slug) {
        return Err(ApiError::unprocessable("this slug cannot be published"));
    }
    let page = published::publish_page(&state.pool, &id)
        .await
        .map_err(|e| match e {
            gesso_db::DbError::ApprovalRequired => {
                ApiError::conflict("This draft must be approved before publishing.")
            }
            gesso_db::DbError::Conflict => {
                ApiError::conflict("a published page or redirect already uses this path")
            }
            e => e.into(),
        })?;
    audit(&state, "page.publish", &user, &id).await;
    crate::webhooks::emit(
        &state,
        crate::webhooks::Event::PagePublished {
            page_id: page.id.clone(),
            site_id: page.site_id.clone(),
            slug: page.slug.clone(),
            title: page.title.clone(),
        },
    );
    let (exported, error) = jobs::update(&state).await;
    let (path, url) = address_of(&state, &page.site_id, &page.slug).await?;
    Ok(Json(json!({
        "id": page.id,
        "slug": page.slug,
        "title": page.title,
        "publishedAt": page.published_at,
        "staticExport": exported,
        "error": error,
        "path": path,
        "url": url,
    })))
}

async fn unpublish_page(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    UrlPath(id): UrlPath<String>,
) -> Result<Json<Value>, ApiError> {
    let user = require_writer(user)?;
    validate_id(&id).map_err(|_| ApiError::not_found())?;
    let draft = gesso_db::pages::get(&state.pool, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    published::unpublish_page(&state.pool, &id).await?;
    audit(&state, "page.unpublish", &user, &id).await;
    crate::webhooks::emit(
        &state,
        crate::webhooks::Event::PageUnpublished {
            page_id: id.clone(),
            site_id: draft.site_id,
        },
    );
    let (exported, error) = jobs::update(&state).await;
    Ok(Json(json!({
        "id": id,
        "publishedAt": null,
        "staticExport": exported,
        "error": error,
    })))
}

/// Make a published page the front page of the live site.
/// Path of a live page, and its full address when the site has one.
async fn address_of(
    state: &AppState,
    site_id: &str,
    slug: &str,
) -> Result<(String, Option<String>), ApiError> {
    let site = gesso_db::sites::get(&state.pool, site_id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let path = path_of(slug);
    let address = public_url(&site, None, state.config.site_url.as_deref());
    let url = (!address.is_empty()).then(|| format!("{address}{path}"));
    Ok((path, url))
}

/// The link to a page as visitors see it now; `None` when it is not published.
pub(crate) async fn live_link(state: &AppState, id: &str) -> Result<Option<String>, ApiError> {
    let Some((site_id, slug)) = gesso_db::pages::live_slug(&state.pool, id).await? else {
        return Ok(None);
    };
    let (path, url) = address_of(state, &site_id, &slug).await?;
    Ok(Some(url.unwrap_or(path)))
}

/// Where visitors find a page now, whatever its draft says. For the front
/// page also the pages that could take its place.
async fn live_page(
    State(state): State<AppState>,
    UrlPath(id): UrlPath<String>,
) -> Result<Json<Value>, ApiError> {
    validate_id(&id).map_err(|_| ApiError::not_found())?;
    let Some((site_id, slug)) = gesso_db::pages::live_slug(&state.pool, &id).await? else {
        return Ok(Json(json!({
            "path": null, "url": null, "home": false, "pages": []
        })));
    };
    let others = if slug.is_empty() {
        gesso_db::pages::other_live(&state.pool, &site_id, &id).await?
    } else {
        Vec::new()
    };
    let pages: Vec<Value> = others
        .iter()
        .map(|(id, title)| json!({ "id": id, "title": title }))
        .collect();
    let (path, url) = address_of(&state, &site_id, &slug).await?;
    Ok(Json(json!({
        "path": path,
        "url": url,
        "home": slug.is_empty(),
        "pages": pages,
    })))
}

async fn make_home(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    UrlPath(id): UrlPath<String>,
) -> Result<Json<Value>, ApiError> {
    let user = require_writer(user)?;
    validate_id(&id).map_err(|_| ApiError::not_found())?;
    if gesso_db::pages::get(&state.pool, &id).await?.is_none() {
        return Err(ApiError::not_found());
    }
    gesso_db::pages::make_home(&state.pool, &id)
        .await
        .map_err(|e| match e {
            gesso_db::DbError::NotFound => {
                ApiError::conflict("Publish this page before making it the home page.")
            }
            e => e.into(),
        })?;
    audit(&state, "page.home", &user, &id).await;
    let (exported, error) = jobs::update(&state).await;
    Ok(Json(json!({
        "id": id,
        "slug": "",
        "staticExport": exported,
        "error": error,
    })))
}

async fn audit(state: &AppState, event: &str, user: &AuthUser, page_id: &str) {
    if let Err(e) = gesso_db::audit::record(
        &state.pool,
        event,
        Some(&user.0.user_id),
        Some(page_id),
        None,
        None,
    )
    .await
    {
        tracing::error!(error = %e, "audit write failed");
    }
}
