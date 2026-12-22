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

mod approval;
pub(crate) mod media;
mod out_dir;
pub(crate) mod schedule;
#[cfg(test)]
mod tests;

use crate::auth::AuthUser;
use crate::config::Config;
use crate::content::presence::save_fail;
use crate::http::wire::{parse_fail, Res};
use crate::http::{ApiError, AppState, ClientIp};
use crate::policy::Bypass;
use crate::render;
use axum::extract::{Path as UrlPath, State};
use axum::routing::post;
use axum::{Extension, Json, Router};
use gesso_core::content::{validate_id, validate_slug, Site};
use gesso_core::roles::Permission;
use gesso_db::published::{self, Approval};
use gesso_db::DbError;
use gesso_render::{render_redirect_html, render_redirect_rules, RenderOptions, RenderSite};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

/// Most items one collection list renders.
pub const MAX_LIST_ITEMS: i64 = gesso_core::content::MAX_LIST_ITEMS as i64;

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
    /// `https://example.com`. Default: the site's `base_url` setting, else
    /// `https://{domain}`.
    #[arg(long, env = "GESSO_SITE_URL")]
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
    /// Written files, relative to `out`, sorted.
    pub files: Vec<String>,
}

/// Inputs to [`publish_site`].
pub struct PublishRequest<'a> {
    pub out: &'a Path,
    pub site: Option<&'a str>,
    pub base_url: Option<&'a str>,
    pub pretty: bool,
    /// Paths `out` must not overlap (data folder, database file).
    pub protected: Vec<PathBuf>,
    /// Media library folder; `None` renders images without `srcset`.
    pub media_dir: Option<PathBuf>,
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
            pretty: args.pretty,
            protected,
            media_dir: Some(config.media_dir()),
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

/// Render and write a site. See the module docs for the guarantees.
pub async fn publish_site(
    pool: &sqlx::SqlitePool,
    req: PublishRequest<'_>,
) -> Result<PublishReport, PublishError> {
    // Check the destination before reading anything.
    let root = out_dir::plan(req.out, &req.protected)?;
    // Held until the new site is swapped in (moved into the blocking task).
    let lock = out_dir::lock(&root)?;
    let site = resolve_site(pool, req.site).await?;
    let pages = published::list_pages(pool, &site.id).await?;
    for p in &pages {
        if !is_publishable_slug(&p.slug) {
            return Err(PublishError::Slug(p.slug.clone()));
        }
    }

    let redirects = redirects_for(&pages)?;
    let mut srcs = Vec::new();
    let mut wanted = Vec::new();
    let appearance = crate::appearance::load(pool, &site.id).await?;
    let globals = appearance.globals();
    for tree in globals.0.iter().chain(&globals.1) {
        render::image_srcs(tree, &mut srcs);
        render::listed_collections(tree, &mut wanted);
    }
    for p in &pages {
        let tree = render::tree_with_props(p);
        render::image_srcs(&tree, &mut srcs);
        render::listed_collections(&tree, &mut wanted);
    }
    // Published items of listed collections, and the media ids in their
    // image fields.
    let mut listed = Vec::new();
    let mut media_ids = Vec::new();
    if !wanted.is_empty() {
        for c in published::site_schema(pool, &site.id).await? {
            if wanted.contains(&c.slug) {
                let items = published::all_items(pool, &c.id, MAX_LIST_ITEMS).await?;
                render::image_field_values(&c.fields, &items, &mut media_ids);
                listed.push((c, items));
            }
        }
    }
    let media = match &req.media_dir {
        Some(dir) => media::MediaFiles::load(pool, dir, &srcs, &media_ids).await?,
        None => media::MediaFiles::default(),
    };
    let collections = listed
        .iter()
        .map(|(c, items)| render::collection(&c.slug, &c.fields, items, &media))
        .collect();

    let render_site = RenderSite {
        name: site.name.clone(),
        base_url: base_url(&site, req.base_url),
        lang: site
            .settings
            .get("lang")
            .and_then(Value::as_str)
            .filter(|l| l.len() <= 35 && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
            .unwrap_or("en")
            .to_owned(),
        pages: pages
            .iter()
            .map(|p| {
                let mut page = render::page(p, &media);
                appearance.decorate(&mut page, &globals, &media);
                page
            })
            .collect(),
        collections,
        favicon: appearance.favicon(),
        webfont_href: appearance.webfont_href(),
        webfont_family: appearance.webfont_family(),
        head_html: appearance.head_html(),
    };
    let opts = if req.pretty {
        RenderOptions::pretty()
    } else {
        RenderOptions::default()
    };
    let extensions = crate::extensions::runtime_for_site(pool, &site.id).await?;
    let page_count = pages.len();
    let site_id = site.id.clone();
    let media_dir = req.media_dir.clone();
    let hops = gesso_db::redirects::list_for_site(pool, &site.id).await?;
    let live: std::collections::HashSet<String> = pages.iter().map(|p| p.slug.clone()).collect();
    let redirects_file = redirects_body(&hops, &live);
    tokio::task::spawn_blocking(move || {
        let _lock = lock;
        let staging = out_dir::stage(&root)?;
        let built = (|| {
            let mut files =
                gesso_render::write_site_with(&render_site, &staging, &opts, &extensions)?.files;
            if let Some(dir) = &media_dir {
                files.extend(media.copy_into(dir, &staging)?);
            }
            let mut rules = String::new();
            if !redirects.is_empty() {
                rules.push_str(&render_redirect_rules(
                    redirects
                        .iter()
                        .map(|(source, target)| (source.as_str(), target.as_str())),
                ));
                for (source, target) in &redirects {
                    // Both values use the strict, one-segment publish slug grammar.
                    std::fs::create_dir(staging.join(source))?;
                    let file = format!("{source}/index.html");
                    std::fs::write(staging.join(&file), render_redirect_html(target))?;
                    files.push(file);
                }
            }
            if !redirects_file.is_empty() {
                rules.push_str(&redirects_file);
            }
            if !rules.is_empty() {
                std::fs::write(staging.join("_redirects"), rules)?;
                files.push("_redirects".into());
            }
            files.sort();
            out_dir::write_manifest(&staging, &files)?;
            out_dir::commit(&root, &staging)?;
            Ok(files)
        })();
        match built {
            Ok(files) => Ok(PublishReport {
                site_id,
                out: root,
                pages: page_count,
                files,
            }),
            Err(e) => {
                out_dir::discard(&staging);
                Err(e)
            }
        }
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

pub(crate) fn base_url(site: &Site, flag: Option<&str>) -> String {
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

fn path_of(slug: &str) -> String {
    if slug.is_empty() {
        "/".into()
    } else {
        format!("/{slug}")
    }
}

/// Netlify / Cloudflare Pages `_redirects` lines for hops whose target is live.
fn redirects_body(
    hops: &[gesso_db::redirects::Redirect],
    live: &std::collections::HashSet<String>,
) -> String {
    let mut lines: Vec<String> = hops
        .iter()
        .filter(|h| live.contains(&h.to_slug) && !live.contains(&h.from_slug))
        .map(|h| format!("{} {} 301", path_of(&h.from_slug), path_of(&h.to_slug)))
        .collect();
    lines.sort();
    if lines.is_empty() {
        String::new()
    } else {
        lines.join("\n") + "\n"
    }
}

/// Editor routes: `POST /pages/{id}/publish` and `/unpublish`, merged under
/// the editor session guard and CSRF check.
pub fn editor_routes() -> Router<AppState> {
    Router::new()
        .route("/pages/{id}/publish", post(publish_page))
        .route("/pages/{id}/unpublish", post(unpublish_page))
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
    let exported = export_and_deploy(&state).await;
    Ok(Json(json!({
        "id": page.id,
        "slug": page.slug,
        "title": page.title,
        "publishedAt": page.published_at,
        "staticExport": exported,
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
    let exported = export_and_deploy(&state).await;
    Ok(Json(json!({
        "id": id,
        "publishedAt": null,
        "staticExport": exported,
    })))
}

/// Coalesces concurrent managed rebuilds. One extra pass runs after the lock
/// frees so a publish that landed mid-rebuild is never dropped.
#[derive(Default)]
pub struct Rebuild {
    pending: AtomicBool,
    running: AtomicBool,
    /// Written before `running` is cleared so waiters see the leader's result.
    last: Mutex<Option<&'static str>>,
}

impl Rebuild {
    fn request(&self) {
        self.pending.store(true, Ordering::SeqCst);
    }

    fn try_begin(&self) -> bool {
        self.running
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
    }

    fn take_pending(&self) -> bool {
        self.pending.swap(false, Ordering::SeqCst)
    }

    fn pending(&self) -> bool {
        self.pending.load(Ordering::SeqCst)
    }

    fn running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    fn set_last(&self, result: &'static str) {
        *self.last.lock().unwrap_or_else(|e| e.into_inner()) = Some(result);
    }

    fn last(&self) -> Option<&'static str> {
        *self.last.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn end(&self) {
        self.running.store(false, Ordering::SeqCst);
    }
}

struct Running<'a>(&'a Rebuild);

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.end();
    }
}

/// Rebuild the public directory and, on success, fire auto-deploy adapters.
pub(crate) async fn export_and_deploy(state: &AppState) -> &'static str {
    let exported = export_managed(state).await;
    if exported == "ok" {
        crate::deploy::auto_deploy(state);
    }
    exported
}

/// Rebuild the managed public directory from published snapshots.
pub(crate) async fn export_managed(state: &AppState) -> &'static str {
    state.rebuild.request();
    loop {
        if !state.rebuild.try_begin() {
            tokio::time::sleep(Duration::from_millis(20)).await;
            if !state.rebuild.running() && !state.rebuild.pending() {
                return state.rebuild.last().unwrap_or("ok");
            }
            continue;
        }
        let last = {
            let _guard = Running(&state.rebuild);
            let mut last = "ok";
            while state.rebuild.take_pending() {
                last = export_once(state).await;
                if last == "failed" {
                    break;
                }
                if last == "busy" {
                    state.rebuild.request();
                    tokio::time::sleep(Duration::from_millis(25)).await;
                }
            }
            state.rebuild.set_last(last);
            last
        };
        if state.rebuild.pending() && last != "failed" {
            continue;
        }
        return last;
    }
}

async fn export_once(state: &AppState) -> &'static str {
    let mut protected = vec![state.media_dir.clone()];
    if let Some(parent) = state.public_dir.parent() {
        protected.push(parent.join("uploads"));
        protected.push(parent.join("gesso.db"));
    }
    match publish_site(
        &state.pool,
        PublishRequest {
            out: &state.public_dir,
            site: None,
            base_url: None,
            pretty: false,
            protected,
            media_dir: Some(state.media_dir.clone()),
        },
    )
    .await
    {
        Ok(_) => "ok",
        Err(PublishError::NoSite) => "no_site",
        Err(PublishError::Busy(_)) => {
            tracing::warn!("static export waiting: publish already running");
            "busy"
        }
        Err(e) => {
            tracing::error!(error = %e, "managed static export failed");
            "failed"
        }
    }
}

fn redirects_for(
    pages: &[published::PublishedPage],
) -> Result<std::collections::BTreeMap<String, String>, PublishError> {
    let mut aliases = std::collections::BTreeMap::new();
    let paths: std::collections::BTreeSet<_> = pages.iter().map(|p| p.slug.as_str()).collect();
    for page in pages {
        let Some(raw) = page.seo.get("gesso_redirects") else {
            continue;
        };
        let sources = raw
            .as_array()
            .filter(|list| list.len() <= 25)
            .ok_or_else(|| PublishError::Redirect(page.slug.clone()))?;
        let target = if page.slug.is_empty() {
            "/".into()
        } else {
            format!("/{}/", page.slug)
        };
        for value in sources {
            let source = value.as_str().unwrap_or_default();
            if source.is_empty()
                || !is_publishable_slug(source)
                || paths.contains(source)
                || aliases.insert(source.to_owned(), target.clone()).is_some()
            {
                return Err(PublishError::Redirect(source.to_owned()));
            }
        }
    }
    Ok(aliases)
}
