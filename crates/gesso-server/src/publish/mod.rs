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
pub(crate) mod managed;
pub(crate) mod media;
mod out_dir;
mod precompress;
mod redirects;
pub(crate) mod schedule;
#[cfg(test)]
mod tests;

use crate::auth::AuthUser;
use crate::config::Config;
use crate::content::presence::save_fail;
use crate::http::wire::{parse_fail, Res};
use crate::http::{ApiError, AppState, ClientIp};
use crate::policy::Bypass;
use axum::extract::{Path as UrlPath, State};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use gesso_core::content::{validate_id, validate_slug, Site};
use gesso_core::roles::Permission;
use gesso_db::published::{self, Approval};
use gesso_db::{revisions::Author, DbError};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub use address::parse_public_url;
pub(crate) use address::{configured, language, parse_language, public_url, LANG_KEY, URL_KEY};
pub use build::{publish_site, MAX_LIST_ITEMS};
pub(crate) use jobs::export_and_deploy;
pub use jobs::Rebuild;
pub(crate) use managed::start;
pub(crate) use media::count_deleted;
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
    protected.extend(config.database().file());
    let pool = crate::startup::open_existing(config).await?;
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
    parallel_by(32, items, work)
}

/// [`parallel`] for work where `min` items are worth starting a thread for.
fn parallel_by<T: Sync, R: Send>(min: usize, items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let threads = cores.min(8).min(items.len() / min);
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
}

/// Page reviews. Reviewers cannot edit, so these sit outside the editor guard
/// and check their own permissions.
pub(crate) fn review_routes() -> Router<AppState> {
    approval::routes()
}

/// The guard only asks for the right to edit. Everything here also changes, or
/// will change, what visitors see.
fn require_publisher(user: Option<Extension<AuthUser>>) -> Result<AuthUser, ApiError> {
    let Some(Extension(user)) = user else {
        return Err(ApiError::unauthorized());
    };
    user.require(Permission::Publish)?;
    Ok(user)
}

/// Optional body of a publish request.
#[derive(Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PublishBody {
    /// Draft revision on the user's screen. If the draft has moved on, nothing
    /// is published and the answer says who changed it.
    revision: Option<i64>,
}

async fn publish_page(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    UrlPath(id): UrlPath<String>,
    body: axum::body::Bytes,
) -> Res<Json<Value>> {
    let user = require_publisher(user)?;
    let body: PublishBody = if body.is_empty() {
        PublishBody::default()
    } else {
        serde_json::from_slice(&body).map_err(|_| parse_fail())?
    };
    validate_id(&id).map_err(|_| ApiError::not_found())?;
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    let draft = gesso_db::pages::get_in(&mut tx, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    // A reserved slug publishes here and then fails `gesso publish`, which
    // refuses to write `media/`, `con/`, or `index.html` over the home page.
    if !is_publishable_slug(&draft.slug) {
        return Err(ApiError::unprocessable("this slug cannot be published").into());
    }
    if let Some(seen) = body.revision {
        if let Err(err) = published::check_seen(&mut tx, &id, seen).await {
            drop(tx);
            return Err(save_fail(&state.pool, &id, &user.0.user_id, err).await);
        }
    }
    let approval = approval_for(&mut tx, &user, &bypass, &id, "page.publish").await?;
    let page = published::publish_page_in(&mut tx, &id, approval)
        .await
        .map_err(|e| match e {
            DbError::Conflict => {
                ApiError::conflict("a published page or redirect already uses this path")
            }
            e => e.into(),
        })?;
    let (actor, ip) = (user.0.user_id.as_str(), ip.to_string());
    gesso_db::audit::record(
        &mut *tx,
        "page.publish",
        Some(actor),
        Some(&id),
        Some(&ip),
        None,
    )
    .await?;
    let schedule = gesso_db::schedules::cancel_in(&mut tx, &id).await?;
    crate::notify::schedule_cancelled(
        &mut tx,
        &state,
        (&id, &page.site_id, &page.title),
        schedule,
        (actor, Some(&ip)),
        "The page was published early.",
    )
    .await?;
    crate::webhooks::queue_in(
        &mut tx,
        &crate::webhooks::Event::PagePublished {
            page_id: page.id.clone(),
            site_id: page.site_id.clone(),
            slug: page.slug.clone(),
            title: page.title.clone(),
        },
    )
    .await?;
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    let (exported, error) = jobs::update(&state).await;
    let missing = count_deleted(&state.pool, &state.media.dir, &page.tree, &page.seo).await?;
    let (path, url) = address_of(&state, &page.site_id, &page.slug).await?;
    Ok(Json(json!({
        "id": page.id,
        "slug": page.slug,
        "title": page.title,
        "publishedAt": page.published_at,
        "staticExport": exported,
        "error": error,
        "missingImages": missing,
        "path": path,
        "url": url,
    })))
}

/// Whether this draft can go out as it is, or an owner lets it through.
async fn approval_for(
    conn: &mut sqlx::SqliteConnection,
    user: &AuthUser,
    bypass: &Bypass,
    page: &str,
    action: &str,
) -> Result<Approval, ApiError> {
    match gesso_db::approvals::check(conn, page).await {
        Ok(()) => Ok(Approval::Required),
        Err(DbError::ApprovalRequired) => {
            bypass.admit(conn, user, page, action).await?;
            Ok(Approval::Bypassed)
        }
        Err(err) => Err(err.into()),
    }
}

/// Take a page off the site, tell whoever had scheduled it, and record it.
pub(crate) async fn take_down(
    conn: &mut sqlx::SqliteConnection,
    state: &AppState,
    actor: &str,
    ip: Option<&str>,
    id: &str,
) -> Result<(), DbError> {
    let page = gesso_db::pages::get_in(conn, id)
        .await?
        .ok_or(DbError::NotFound)?;
    let schedule = published::unpublish_page_in(conn, id).await?;
    gesso_db::audit::record(
        &mut *conn,
        "page.unpublish",
        Some(actor),
        Some(id),
        ip,
        None,
    )
    .await?;
    crate::notify::schedule_cancelled(
        conn,
        state,
        (id, &page.site_id, &page.title),
        schedule,
        (actor, ip),
        "The page was unpublished.",
    )
    .await?;
    crate::webhooks::queue_in(
        conn,
        &crate::webhooks::Event::PageUnpublished {
            page_id: id.to_owned(),
            site_id: page.site_id,
        },
    )
    .await
}

async fn unpublish_page(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    UrlPath(id): UrlPath<String>,
) -> Result<Json<Value>, ApiError> {
    let user = require_publisher(user)?;
    validate_id(&id).map_err(|_| ApiError::not_found())?;
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    if gesso_db::approvals::guards_live_page(&mut tx, &id).await? {
        bypass.admit(&mut tx, &user, &id, "page.unpublish").await?;
    }
    let ip = ip.to_string();
    take_down(&mut tx, &state, &user.0.user_id, Some(&ip), &id).await?;
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    let (exported, error) = jobs::update(&state).await;
    Ok(Json(json!({
        "id": id,
        "publishedAt": null,
        "staticExport": exported,
        "error": error,
    })))
}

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

/// Where visitors find a page now, whatever its draft says, and what they see
/// at the front of the site. For the front page also the pages that could take
/// its place.
async fn live_page(
    State(state): State<AppState>,
    UrlPath(id): UrlPath<String>,
) -> Result<Json<Value>, ApiError> {
    validate_id(&id).map_err(|_| ApiError::not_found())?;
    let page = gesso_db::pages::get(&state.pool, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let (front, live) = gesso_db::pages::front(&state.pool, &page.site_id).await?;
    let Some((site_id, slug)) = gesso_db::pages::live_slug(&state.pool, &id).await? else {
        return Ok(Json(json!({
            "path": null, "url": null, "home": false, "pages": [], "front": front, "live": live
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
        "front": front,
        "live": live,
    })))
}

/// Move a published page to the front of the site, and record it.
pub(crate) async fn set_home(
    conn: &mut sqlx::SqliteConnection,
    actor: &str,
    ip: Option<&str>,
    id: &str,
) -> Result<(), DbError> {
    gesso_db::pages::make_home_in(conn, id, &Author::user(actor)).await?;
    gesso_db::audit::record(conn, "page.home", Some(actor), Some(id), ip, None).await
}

/// Make a published page the front page of the live site.
async fn make_home(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    UrlPath(id): UrlPath<String>,
) -> Result<Json<Value>, ApiError> {
    let user = require_publisher(user)?;
    validate_id(&id).map_err(|_| ApiError::not_found())?;
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    if gesso_db::pages::get_in(&mut tx, &id).await?.is_none() {
        return Err(ApiError::not_found());
    }
    if gesso_db::approvals::guards_live_page(&mut tx, &id).await? {
        bypass.admit(&mut tx, &user, &id, "page.home").await?;
    }
    set_home(&mut tx, &user.0.user_id, Some(&ip.to_string()), &id)
        .await
        .map_err(|e| match e {
            DbError::NotFound => {
                ApiError::conflict("Publish this page before making it the home page.")
            }
            e => e.into(),
        })?;
    tx.commit().await.map_err(DbError::from)?;
    let (exported, error) = jobs::update(&state).await;
    Ok(Json(json!({
        "id": id,
        "slug": "",
        "staticExport": exported,
        "error": error,
    })))
}
