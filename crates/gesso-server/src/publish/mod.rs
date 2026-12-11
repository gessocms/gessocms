//! `gesso publish --out dist`: render every published page of a site to static
//! HTML (inline, per-page minimal CSS), plus `sitemap.xml` and `robots.txt`.
//!
//! - Only published content is read (`gesso_db::published`): pages with a
//!   published snapshot and items with `status = 'published'`.
//! - Collection-list nodes are expanded at publish time: one query per listed
//!   collection, never one per item.
//! - Rendering is `gesso_render` (escaping, rich-text sanitizing, URL and CSS
//!   allow-lists, no JavaScript). This module only maps data and guards paths.
//! - Output safety lives in [`out_dir`].
//!
//! Also provides the editor routes that publish / unpublish a page.

mod out_dir;
#[cfg(test)]
mod tests;

use crate::auth::AuthUser;
use crate::config::Config;
use crate::http::{ApiError, AppState};
use crate::render::{self, NoVariants, VariantSource};
use axum::extract::{Path as UrlPath, State};
use axum::routing::post;
use axum::{Extension, Json, Router};
use gesso_core::content::{validate_id, validate_slug, Site};
use gesso_db::published;
use gesso_render::{RenderOptions, RenderSite};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// Most items one collection list renders.
pub const MAX_LIST_ITEMS: i64 = 1000;

/// Flags for `gesso publish`.
#[derive(Debug, Clone, clap::Args)]
pub struct PublishArgs {
    /// Output folder. Created if missing. Must not be `/`, the data folder,
    /// inside it, or a parent of it.
    #[arg(long, value_name = "DIR")]
    pub out: PathBuf,

    /// Site id or domain. Optional when the database holds one site.
    #[arg(long)]
    pub site: Option<String>,

    /// Public origin for canonical URLs, sitemap.xml and robots.txt (for
    /// example `https://example.com`). Default: the site's `base_url` setting,
    /// else `https://{domain}`.
    #[arg(long, env = "GESSO_SITE_URL")]
    pub base_url: Option<String>,

    /// Indent the HTML (bigger files; for reading and diffs).
    #[arg(long)]
    pub pretty: bool,
}

/// Publish failure. Messages never include page content.
#[derive(Debug, thiserror::Error)]
pub enum PublishError {
    #[error("{0}")]
    OutDir(String),
    #[error("no site in the database")]
    NoSite,
    #[error("site {0:?} not found")]
    SiteNotFound(String),
    #[error("the database holds several sites; pass --site <id or domain>")]
    AmbiguousSite,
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
    /// Written files, relative to `out`, sorted.
    pub files: Vec<String>,
    /// Files from the previous publish that are gone now (unpublished pages).
    pub removed: Vec<String>,
}

/// Inputs to [`publish_site`].
pub struct PublishRequest<'a> {
    pub out: &'a Path,
    pub site: Option<&'a str>,
    pub base_url: Option<&'a str>,
    pub pretty: bool,
    /// Paths `out` must not overlap (data folder, database file).
    pub protected: Vec<PathBuf>,
    pub media: &'a dyn VariantSource,
}

/// `gesso publish`: open the database, publish, print a summary.
pub async fn run_cli(config: &Config, args: PublishArgs) -> Result<(), Box<dyn std::error::Error>> {
    let mut protected = vec![config.data_dir.clone()];
    if let Some(file) = sqlite_file(&config.database_url()) {
        if !file.exists() {
            return Err(format!("no database at {}", file.display()).into());
        }
        protected.push(file);
    }
    let pool = gesso_db::connect(&config.database_url()).await?;
    // TODO(#6): pass the media-table VariantSource here once #35 merges.
    let media = NoVariants;
    let report = publish_site(
        &pool,
        PublishRequest {
            out: &args.out,
            site: args.site.as_deref(),
            base_url: args.base_url.as_deref(),
            pretty: args.pretty,
            protected,
            media: &media,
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
    for f in &report.removed {
        println!("removed {f}");
    }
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

/// Render and write a site. See the module docs for the guarantees.
pub async fn publish_site(
    pool: &sqlx::SqlitePool,
    req: PublishRequest<'_>,
) -> Result<PublishReport, PublishError> {
    let site = resolve_site(pool, req.site).await?;
    let pages = published::list_pages(pool, &site.id).await?;
    for p in &pages {
        if !is_publishable_slug(&p.slug) {
            return Err(PublishError::Slug(p.slug.clone()));
        }
    }

    let mut wanted = Vec::new();
    for p in &pages {
        render::listed_collections(&p.tree, &mut wanted);
    }
    let mut collections = Vec::new();
    if !wanted.is_empty() {
        for c in published::site_schema(pool, &site.id).await? {
            if !wanted.contains(&c.slug) {
                continue;
            }
            let items = published::all_items(pool, &c.id, MAX_LIST_ITEMS).await?;
            collections.push(render::collection(&c.slug, &c.fields, &items, req.media));
        }
    }

    let render_site = RenderSite {
        name: site.name.clone(),
        base_url: base_url(&site, req.base_url),
        lang: site
            .settings
            .get("lang")
            .and_then(Value::as_str)
            .unwrap_or("en")
            .to_owned(),
        pages: pages.iter().map(|p| render::page(p, req.media)).collect(),
        collections,
    };
    let opts = if req.pretty {
        RenderOptions::pretty()
    } else {
        RenderOptions::default()
    };
    let out = req.out.to_path_buf();
    let protected = req.protected;
    let page_count = pages.len();
    let site_id = site.id.clone();
    tokio::task::spawn_blocking(move || {
        let root = out_dir::prepare(&out, &protected)?;
        let written = gesso_render::write_site(&render_site, &root, &opts)?;
        let removed = out_dir::sweep(&root, &written.files)?;
        out_dir::write_manifest(&root, &written.files)?;
        Ok(PublishReport {
            site_id,
            out: root,
            pages: page_count,
            files: written.files,
            removed,
        })
    })
    .await
    .map_err(|e| PublishError::OutDir(format!("publish task failed: {e}")))?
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

fn base_url(site: &Site, flag: Option<&str>) -> String {
    flag.map(str::to_owned)
        .or_else(|| {
            site.settings
                .get("base_url")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .unwrap_or_else(|| format!("https://{}", site.domain))
        .trim_end_matches('/')
        .to_owned()
}

/// Names Windows (and some sync tools) refuse as a folder, whatever the case.
const RESERVED: &[&str] = &[
    "aux", "con", "nul", "prn", "com0", "com1", "com2", "com3", "com4", "com5", "com6", "com7",
    "com8", "com9", "lpt0", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// A slug that maps to exactly one folder directly under the output: the core
/// allow-list (`[a-z0-9-]`, no leading/trailing `-`, ≤ 64 bytes; empty = home)
/// minus reserved device names. Rejects `..`, `/`, `\`, `%2e`, NUL and the like
/// by construction.
pub fn is_publishable_slug(slug: &str) -> bool {
    validate_slug(slug, true).is_ok() && !RESERVED.contains(&slug)
}

/// Editor routes: `POST /api/editor/pages/{id}/publish` and `/unpublish`.
/// Merged under the editor guard (session + write role) and CSRF.
pub fn editor_routes() -> Router<AppState> {
    Router::new()
        .route("/pages/{id}/publish", post(publish_page))
        .route("/pages/{id}/unpublish", post(unpublish_page))
}

async fn publish_page(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    UrlPath(id): UrlPath<String>,
) -> Result<Json<Value>, ApiError> {
    validate_id(&id).map_err(|_| ApiError::not_found())?;
    let page = published::publish_page(&state.pool, &id)
        .await
        .map_err(|e| match e {
            gesso_db::DbError::Conflict => {
                ApiError::conflict("another published page uses this slug")
            }
            e => e.into(),
        })?;
    audit(&state, "page.publish", &user, &id).await;
    Ok(Json(json!({
        "id": page.id,
        "slug": page.slug,
        "title": page.title,
        "publishedAt": page.published_at,
    })))
}

async fn unpublish_page(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    UrlPath(id): UrlPath<String>,
) -> Result<Json<Value>, ApiError> {
    validate_id(&id).map_err(|_| ApiError::not_found())?;
    published::unpublish_page(&state.pool, &id).await?;
    audit(&state, "page.unpublish", &user, &id).await;
    Ok(Json(json!({ "id": id, "publishedAt": null })))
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
