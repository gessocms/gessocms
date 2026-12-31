//! `gesso publish --out dist`: render every published page of a site to static
//! HTML with inline, per-page CSS, plus `404.html`, `sitemap.xml`, `robots.txt` and the
//! media files the pages use.
//!
//! - Reads only published content (`gesso_db::published`).
//! - Collection lists are expanded at publish time: one query per listed
//!   collection, never one per item.
//! - Rendering is `gesso_render`: escaping, rich-text sanitizing, URL and CSS
//!   allowlists, no JavaScript. This module maps data and guards paths.
//! - New files are made in a staging folder first (see [`out_dir`] and [`steps`]).
//!
//! Also the editor routes that publish and unpublish a page or an item.

pub(crate) mod approval;
pub(crate) mod archive;
mod back;
mod build;
mod calendar;
pub(crate) mod draft;
mod ends;
mod jobs;
pub(crate) mod known;
mod locals;
mod lookup;
pub(crate) mod managed;
pub(crate) mod media;
mod nearby;
mod origin;
pub(crate) mod out_dir;
mod precompress;
mod redirects;
pub(crate) mod releases;
pub(crate) mod schedule;
pub(crate) mod sections;
pub(crate) mod seen;
mod short;
mod site;
mod steps;
pub(crate) mod stock;
mod store;
#[cfg(test)]
mod tests;
mod texts;
pub(crate) mod together;
pub(crate) mod voices;

use crate::auth::AuthUser;
use crate::config::Config;
use crate::content::live::{self, Actor};
use crate::content::presence::save_fail;
use crate::http::wire::{parse_fail, Fail, Res};
use crate::http::{ApiError, AppState, ClientIp};
use crate::policy::Bypass;
use crate::subject::{Facts, Subject};
use crate::webhooks::{Event, Hold, ItemAction, HOLD_MS};
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use gesso_core::content::{address, is_address, validate_path, Item, Site, Target, TargetKind};
use gesso_core::roles::Permission;
use gesso_core::sections::Sample;
use gesso_db::published::{self, Approval};
use gesso_db::versions::{self, Went};
use gesso_db::{items, own_roles, revisions::Author, DbError};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

pub use build::publish_site;
pub(crate) use draft::{
    but_me_in, checks_if, draft_html, held, offers, offers_of_pages, page_path, preview_as,
    samples as whole, shown, with_change, Others,
};
pub(crate) use ends::SetEnd;
pub(crate) use jobs::last_build;
pub use jobs::Rebuild;
pub(crate) use jobs::{owe, owe_if, Owed};
pub(crate) use managed::{forget, prepare, start};
pub(crate) use media::count_deleted;
pub(crate) use nearby::lead_where;
pub use origin::parse_public_url;
pub(crate) use origin::{
    configured, language, parse_language, public_url, searchable, LANG_KEY, SEARCH_KEY, URL_KEY,
};
pub(crate) use redirects::{all_follow, may_lead_away, redirect, redirects_of, Old, MAX_ALIASES};
#[cfg(test)]
pub(crate) use schedule::fire_due;
pub(crate) use schedule::plan_in;
pub(crate) use seen::{Along, Cleared, Shown};
pub(crate) use site::Instead;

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
    #[error("the site is larger than the {0} bytes it may have")]
    TooLarge(u64),
    #[error("database: {0}")]
    Db(#[from] gesso_db::DbError),
    /// Only within a publish, which does without it then.
    #[error("the publish cache is broken: {0}")]
    Store(String),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
}

/// What a publish did.
#[derive(Debug, Clone, Default)]
pub struct PublishReport {
    pub site_id: String,
    pub out: PathBuf,
    pub pages: usize,
    /// Pages that had to be rendered; the others were reused as they are.
    pub rendered: usize,
    /// `false` when the output was already exactly this site.
    pub changed: bool,
    /// Files of the site, relative to `out`, sorted. Empty after a small publish,
    /// which looks at a few of them only.
    pub files: Vec<String>,
    /// How the programs did that change pages.
    pub(crate) news: Vec<crate::addons::hooks::News>,
    /// Addresses below a location that lead to it now, with its id.
    pub(crate) gone: Vec<(String, String)>,
    /// When something at a location begins or ends next.
    pub(crate) due: Option<i64>,
}

impl PublishReport {
    /// With what `done` says of the pages and files.
    fn with(self, done: Self) -> Self {
        Self {
            pages: done.pages,
            rendered: done.rendered,
            changed: done.changed,
            files: done.files,
            ..self
        }
    }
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
    /// The most all files together may take. A larger site is not published.
    pub max_bytes: Option<u64>,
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
            max_bytes: None,
        },
    )
    .await?;
    let switch = crate::host::switch::Switch::new(config);
    switch.load(&pool).await?;
    crate::addons::hooks::tell(&pool, &switch, &report.site_id, &report.news).await;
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

pub(crate) async fn resolve_site(
    pool: &sqlx::SqlitePool,
    wanted: Option<&str>,
) -> Result<Site, PublishError> {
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

/// A path a page can have on the live site: `about` or `docs/setup`, empty for
/// the home page. `..`, `\`, `%2e`, NUL and absolute paths fail by
/// construction, and so do the folders the site keeps for itself.
pub fn is_publishable_slug(slug: &str) -> bool {
    validate_path(slug, true).is_ok() && address::reserved_name(slug).is_none()
}

/// Refuse a path no page can have, with the reason.
pub(crate) fn check_page_path(path: &str) -> Res<()> {
    if validate_path(path, true).is_err() {
        return Err(Fail::field("slug", "invalid slug"));
    }
    match address::reserved_name(path) {
        Some(name) => Err(Fail::field(
            "slug",
            format!("\"{name}\" is reserved. Choose another address."),
        )),
        None => Ok(()),
    }
}

/// Most threads of [`parallel`]. More wait for each other, in the system or for
/// memory, and use the processor for that: with eight a publish took as long as
/// with three. The allocator of musl, which the programs for Linux come with, has
/// one lock for all, and there one thread is quicker than two.
const WITH_FILES: usize = if cfg!(target_env = "musl") { 1 } else { 3 };
/// Most threads of [`parallel_each`].
const COMPUTING: usize = 3;

/// Run `work` for every item, on several threads where that helps, keeping the
/// order. It is for work with files and pages.
pub(crate) fn parallel<'a, T: Sync, R: Send>(
    items: &'a [T],
    work: impl Fn(&'a T) -> R + Sync,
) -> Vec<R> {
    spread(items.len() / 32, WITH_FILES, items, work)
}

/// [`parallel`] for work that only computes, where one item is worth a thread.
fn parallel_each<'a, T: Sync, R: Send>(items: &'a [T], work: impl Fn(&'a T) -> R + Sync) -> Vec<R> {
    spread(items.len(), COMPUTING, items, work)
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, PublishError> + Send + 'static,
) -> Result<T, PublishError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| std::io::Error::other(format!("publish task failed: {e}")))?
}

fn spread<'a, T: Sync, R: Send>(
    worth: usize,
    most: usize,
    items: &'a [T],
    work: impl Fn(&'a T) -> R + Sync,
) -> Vec<R> {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let threads = cores.min(most).min(worth);
    if threads < 2 {
        return items.iter().map(work).collect();
    }
    // Handed out in small parts, so that a few slow items do not leave the
    // other threads with nothing to do.
    let part = items.len().div_ceil(threads * 8).max(1);
    let next = AtomicUsize::new(0);
    let run = || {
        let mut done = Vec::new();
        while let Some(rest) = items.get(next.fetch_add(part, Ordering::Relaxed)..) {
            let Some(chunk) = rest.chunks(part).next() else {
                break;
            };
            let at = items.len() - rest.len();
            done.push((at, chunk.iter().map(&work).collect::<Vec<R>>()));
        }
        done
    };
    let mut parts: Vec<(usize, Vec<R>)> = std::thread::scope(|scope| {
        let running: Vec<_> = (0..threads).map(|_| scope.spawn(run)).collect();
        running
            .into_iter()
            .flat_map(|t| t.join().unwrap_or_else(|p| std::panic::resume_unwind(p)))
            .collect()
    });
    parts.sort_unstable_by_key(|(at, _)| *at);
    parts.into_iter().flat_map(|(_, done)| done).collect()
}

/// Editor routes: `POST /pages/{id}/publish` and `/unpublish`, the same for
/// items, merged under the editor session guard and CSRF check.
pub fn editor_routes() -> Router<AppState> {
    let either = Router::new()
        .route("/{id}/publish", post(publish))
        .route("/{id}/unpublish", post(unpublish))
        .route("/{id}/put-back", post(back::put_back))
        .route("/{id}/live", get(live_address))
        .route("/{id}/preview", get(draft::preview))
        .route("/{id}/checks", get(draft::checks));
    Router::new()
        .nest("/pages", either.clone())
        .nest("/items", either)
        .route("/pages/{id}/home", post(make_home))
        .merge(sections::routes())
        .merge(archive::routes())
        .merge(jobs::routes())
        .merge(schedule::routes())
        .merge(ends::routes())
        .merge(calendar::routes())
}

/// Reviews of drafts. Reviewers cannot edit, so these sit outside the editor
/// guard and check their own permissions.
pub(crate) fn review_routes() -> Router<AppState> {
    approval::routes().merge(releases::routes())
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
    /// What the checks of this draft said, as they name it.
    seen: Option<String>,
    /// Drafts of the same site to publish in the same step.
    #[serde(default)]
    with: Vec<Along>,
    /// Put the page, or the page that lists an item, at the end of the menu,
    /// unless it is there.
    #[serde(default)]
    menu: bool,
    /// Lead to the other languages from the header.
    #[serde(default)]
    languages: bool,
    /// Everything of the example that the screen named on these pages. More
    /// than that does not go online.
    example: Option<Vec<Sample>>,
}

/// Most drafts that go out together with another.
pub(crate) const MAX_WITH: usize = 100;

pub(crate) fn too_many() -> Fail {
    Fail::field("with", "Publish at most 100 drafts together.")
}

/// Publish a draft of this site that the user chose together with another.
pub(crate) async fn publish_with(
    conn: &mut sqlx::SqliteConnection,
    state: &AppState,
    user: &AuthUser,
    bypass: &Bypass,
    actor: Actor<'_>,
    site: &str,
    along: &Along,
) -> Res<()> {
    let id = along.id();
    let unknown = || Fail::field("with", "Something to publish with it is gone.");
    let target = gesso_db::targets::find_in(conn, id)
        .await?
        .ok_or_else(unknown)?;
    let (_, about) = match Facts::draft(conn, &target).await {
        Err(DbError::NotFound) => return Err(unknown()),
        found => found?,
    };
    if about.site != site {
        return Err(unknown());
    }
    if !own_roles::has_in(conn, &user.0.reach(), &target).await? {
        return Err(ApiError::outside().into());
    }
    // Somebody was faster.
    if gesso_db::standing::settled_in(conn, &target).await? {
        return Ok(());
    }
    let shown = Shown {
        user,
        about: &about,
        seen: along.seen(),
    };
    let named = |fail| named(fail, id, &about.title);
    let admitted = shown.admit(conn, bypass, "publish").await.map_err(named)?;
    go_live(conn, state, actor, &target, admitted)
        .await
        .map_err(|err| named(err.into()))
}

/// A refusal of a draft that should go out with another, with its name.
fn named(fail: Fail, id: &str, title: &str) -> Fail {
    let (status, mut body) = fail.body();
    match body["error"].as_str() {
        // The answer names it already.
        Some("moved" | "look_first") => Fail::Body(status, Box::new(body)),
        Some("approval_required") => {
            body["id"] = json!(id);
            body["title"] = json!(title);
            body["message"] = json!(format!("“{title}” needs approval before it goes live."));
            Fail::Body(status, Box::new(body))
        }
        _ => {
            let why = body["message"].as_str().unwrap_or_default();
            Fail::Body(
                StatusCode::UNPROCESSABLE_ENTITY,
                Box::new(json!({
                    "error": "with",
                    "message": format!("“{title}” cannot be published yet. {why}"),
                    "id": id,
                })),
            )
        }
    }
}

async fn publish(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Subject(target): Subject,
    body: axum::body::Bytes,
) -> Res<Json<Value>> {
    let user = require_publisher(user)?;
    let body: PublishBody = if body.is_empty() {
        PublishBody::default()
    } else {
        serde_json::from_slice(&body).map_err(|_| parse_fail())?
    };
    if body.with.len() > MAX_WITH {
        return Err(too_many());
    }
    // The menu and the header belong to the whole site.
    if (body.menu || body.languages) && user.0.reach().is_limited() {
        return Err(ApiError::outside().into());
    }
    let mut tx = user.begin(&state.pool).await?;
    let (draft, about) = Facts::draft(&mut tx, &target).await?;
    if let Some(seen) = body.revision {
        if let Err(err) = published::check_seen(&mut tx, &target, seen).await {
            drop(tx);
            return Err(save_fail(&state.pool, &target, &user.0.user_id, err).await);
        }
    }
    if let Some(named) = &body.example {
        let along = body.with.iter().map(Along::id);
        let ids = std::iter::once(&*target.id).chain(along);
        crate::start::only_what_was_named(&mut tx, &about.site, ids, named).await?;
    }
    let shown = Shown {
        user: &user,
        about: &about,
        seen: body.seen.as_deref(),
    };
    let admitted = shown.admit(&mut tx, &bypass, "publish").await?;
    let ip = ip.to_string();
    let actor = Actor {
        user: &user.0.user_id,
        ip: Some(&ip),
    };
    for other in body.with.iter().filter(|other| other.id() != target.id) {
        publish_with(&mut tx, &state, &user, &bypass, actor, &about.site, other).await?;
    }
    if body.menu {
        menu_too(&mut tx, &user, &bypass, actor, &about).await?;
    }
    if body.languages {
        languages_too(&mut tx, &user, &bypass, actor, &about.site).await?;
    }
    // What was public until now can go back online with one step.
    let before = Went::default();
    let before = versions::keep_live_in(&mut tx, &about.site, &target, before).await?;
    let was_public = before.is_some();
    let until = gesso_db::now_ms() + HOLD_MS;
    let hold = (was_public && body.with.is_empty()).then_some(until);
    let version = go_live_held(&mut tx, &state, actor, &target, admitted, hold).await?;
    // Whoever publishes it here has it on the screen.
    gesso_db::pending::read_in(&mut tx, &target).await?;
    let host = match hold {
        Some(until) if version.is_some() => gesso_db::deploy::hold_in(&mut tx, until).await?,
        _ => false,
    };
    let at = published_at(&mut tx, &target).await.ok();
    let can_put_back = match &version {
        Some(version) if before.as_ref() != Some(version) => {
            versions::can_put_back_in(&mut tx, version).await?
        }
        _ => false,
    };
    let standing = gesso_db::standing::of(&mut tx, &target).await?;
    let around = body.menu || body.languages;
    let live = version.is_some() || around || !body.with.is_empty();
    let owed = owe_if(&state, live);
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    let (exported, error) = owed.pay_and_tell().await;
    let missing = media::missing_images(&state, &draft).await?;
    let (path, url) = address_of(&state, &about).await?;
    let open = to_open(&state, path.clone(), url.clone()).await?;
    let only_here = only_here(&state, &about.site).await?;
    let slug = Some(&about.slug).filter(|slug| is_address(slug));
    Ok(Json(json!({
        "id": target.id,
        "slug": slug,
        "title": about.title,
        "publishedAt": at,
        "version": version,
        "standing": standing,
        "canPutBack": can_put_back,
        // When the host gets it, if somebody chose one.
        "hostGetsItAt": host.then_some(until),
        "staticExport": exported,
        "error": error,
        "missingImages": missing,
        "path": path,
        "url": url,
        "open": open,
        // Visitors cannot open that yet.
        "onlyHere": only_here,
    })))
}

async fn published_at(conn: &mut sqlx::SqliteConnection, target: &Target) -> Result<i64, DbError> {
    let sql = match target.kind {
        TargetKind::Page => "SELECT published_at FROM pages WHERE id = ?",
        TargetKind::Item => "SELECT published_at FROM items WHERE id = ?",
    };
    let at: Option<Option<i64>> = sqlx::query_scalar(sql)
        .bind(&target.id)
        .fetch_optional(conn)
        .await?;
    at.flatten().ok_or(DbError::NotFound)
}

/// What webhooks hear when this draft went live.
async fn live_event(
    conn: &mut sqlx::SqliteConnection,
    about: &Facts,
    before: Option<&Item>,
) -> Result<Event, DbError> {
    let target = &about.target;
    if target.kind == TargetKind::Item {
        let item = items::get_in(conn, &target.id)
            .await?
            .ok_or(DbError::NotFound)?;
        let changed = before.map_or_else(Vec::new, |old| live::changed_live(old, &item));
        return Ok(live::event(
            ItemAction::Published,
            &item,
            &about.title,
            &about.site,
            changed,
        ));
    }
    if about.collection.is_some() {
        return Ok(Event::ContentUpdated {
            kind: "template".into(),
            id: target.id.clone(),
            collection_id: about.collection.clone(),
            site_id: Some(about.site.clone()),
        });
    }
    if about.is_part() {
        return Ok(part_changed(about));
    }
    Ok(Event::PagePublished {
        page_id: target.id.clone(),
        site_id: about.site.clone(),
        slug: about.slug.clone(),
        title: about.title.clone(),
    })
}

/// A shared part has no address that a listener could look at.
fn part_changed(about: &Facts) -> Event {
    Event::ContentUpdated {
        kind: "part".into(),
        id: about.target.id.clone(),
        collection_id: None,
        site_id: Some(about.site.clone()),
    }
}

/// Lead to a page, or to the list of these items, from the menu in the same
/// step.
async fn menu_too(
    conn: &mut sqlx::SqliteConnection,
    user: &AuthUser,
    bypass: &Bypass,
    actor: Actor<'_>,
    about: &Facts,
) -> Res<()> {
    if gesso_db::approvals::required(conn, &about.site).await? {
        bypass
            .admit(conn, user, &about.site, "appearance.update")
            .await?;
    }
    menu_too_in(conn, actor, about).await
}

async fn menu_too_in(
    conn: &mut sqlx::SqliteConnection,
    actor: Actor<'_>,
    about: &Facts,
) -> Res<()> {
    if draft::is_translated(conn, about).await? {
        let message = "Only a page in the main language can be put into the menu. The menus of the other languages follow it.";
        return Err(Fail::field("menu", message));
    }
    let list = match about.target.kind {
        TargetKind::Item => draft::list_page(conn, &about.target.id, false).await?,
        TargetKind::Page => None,
    };
    let page = match (&list, about.target.kind) {
        (Some(list), _) => (list.title.as_str(), list.slug.as_str(), list.online),
        (None, TargetKind::Page) if is_address(&about.slug) => {
            let online = published_at(conn, &about.target).await.is_ok();
            (about.title.as_str(), about.slug.as_str(), online)
        }
        _ => return Err(Fail::field("menu", "Only a page can be put into the menu.")),
    };
    let (title, slug, online) = page;
    crate::appearance::add_to_menu_in(conn, actor, &about.site, (title, slug), !online).await
}

/// Lead to the other languages from the header in the same step. Like the menu,
/// it is for whoever may publish.
pub(crate) async fn languages_too(
    conn: &mut sqlx::SqliteConnection,
    user: &AuthUser,
    bypass: &Bypass,
    actor: Actor<'_>,
    site: &str,
) -> Res<()> {
    if gesso_db::approvals::required(conn, site).await? {
        bypass.admit(conn, user, site, "appearance.update").await?;
    }
    languages_too_in(conn, actor, site).await
}

async fn languages_too_in(
    conn: &mut sqlx::SqliteConnection,
    actor: Actor<'_>,
    site: &str,
) -> Res<()> {
    crate::appearance::languages::link_in(conn, actor, site).await
}

/// Publish a draft, end its schedule, record it and tell the webhooks. An item
/// whose publication date is still to come is planned for that moment.
pub(crate) async fn go_live(
    conn: &mut sqlx::SqliteConnection,
    state: &AppState,
    actor: Actor<'_>,
    target: &Target,
    admitted: (Approval, Cleared),
) -> Result<(), DbError> {
    let version = go_live_held(conn, state, actor, target, admitted, None);
    version.await.map(drop)
}

/// [`go_live`], with notices that wait until `hold`. Returns the version that
/// is live, or nothing when it is planned.
async fn go_live_held(
    conn: &mut sqlx::SqliteConnection,
    state: &AppState,
    actor: Actor<'_>,
    target: &Target,
    (approval, cleared): (Approval, Cleared),
    hold: Option<i64>,
) -> Result<Option<String>, DbError> {
    let before = match target.kind {
        TargetKind::Page => None,
        TargetKind::Item => items::get_in(conn, &target.id).await?,
    };
    if let Some(due) = before.as_ref().and_then(Item::planned_date) {
        plan_in(conn, state, actor, target, (approval, cleared), due).await?;
        return Ok(None);
    }
    let version = published::publish_in(conn, target, approval, Some(actor.user)).await?;
    let about = Facts::of(conn, target).await?;
    gesso_db::audit::record(
        &mut *conn,
        &target.event("publish"),
        Some(actor.user),
        Some(&target.id),
        actor.ip,
        None,
    )
    .await?;
    gesso_db::schedules::keep_with_in(conn, target, &version).await?;
    let schedule = gesso_db::schedules::cancel_in(conn, target).await?;
    let why = format!("The {} was published early.", about.noun());
    crate::notify::schedule_cancelled(conn, state, &about, schedule, (actor.user, actor.ip), &why)
        .await?;
    let event = live_event(conn, &about, before.as_ref()).await?;
    let hold = hold.map(|until| Hold {
        version: &version,
        until,
    });
    crate::webhooks::queue_held_in(conn, &event, hold).await?;
    Ok(Some(version))
}

/// Take a page or an item off the site, tell whoever had scheduled it, and
/// record it.
pub(crate) async fn take_down(
    conn: &mut sqlx::SqliteConnection,
    state: &AppState,
    actor: Actor<'_>,
    target: &Target,
) -> Result<(), DbError> {
    take_down_but(conn, state, actor, target, false).await
}

/// `again`: a day on which it goes online once more stays planned.
async fn take_down_but(
    conn: &mut sqlx::SqliteConnection,
    state: &AppState,
    actor: Actor<'_>,
    target: &Target,
    again: bool,
) -> Result<(), DbError> {
    let (_, about) = Facts::draft(conn, target).await?;
    let plan = match again {
        true => gesso_db::schedules::plan_in(conn, target).await?,
        false => None,
    };
    let mut schedule = published::unpublish_in(conn, target).await?;
    if let Some(plan) = &plan {
        gesso_db::schedules::keep_in(conn, target, plan).await?;
        schedule = None;
    }
    gesso_db::audit::record(
        &mut *conn,
        &target.event("unpublish"),
        Some(actor.user),
        Some(&target.id),
        actor.ip,
        None,
    )
    .await?;
    let why = format!("The {} was unpublished.", about.noun());
    crate::notify::schedule_cancelled(conn, state, &about, schedule, (actor.user, actor.ip), &why)
        .await?;
    let event = match target.kind {
        TargetKind::Page if about.is_part() => part_changed(&about),
        TargetKind::Page => Event::PageUnpublished {
            page_id: target.id.clone(),
            site_id: about.site,
        },
        TargetKind::Item => {
            let item = items::get_in(conn, &target.id)
                .await?
                .ok_or(DbError::NotFound)?;
            let (title, site) = (&about.title, &about.site);
            live::event(ItemAction::Unpublished, &item, title, site, Vec::new())
        }
    };
    crate::webhooks::queue_in(conn, &event).await
}

#[derive(serde::Deserialize)]
struct TakeDown {
    /// The date it is planned for, as the person saw it. That ends.
    plan: Option<String>,
    /// The revision of the draft that whoever asks has seen.
    base: Option<i64>,
}

async fn unpublish(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Subject(target): Subject,
    Query(query): Query<TakeDown>,
) -> Res<Json<Value>> {
    let user = require_publisher(user)?;
    let mut tx = user.begin(&state.pool).await?;
    crate::content::pages::unmoved(&mut tx, &target, query.base).await?;
    crate::content::parts::check_unused(&mut tx, &target).await?;
    let (_, about) = Facts::draft(&mut tx, &target).await?;
    seen::plan_known(&mut tx, &about, query.plan.as_deref()).await?;
    if gesso_db::approvals::guards_live(&mut tx, &target).await? {
        let action = target.event("unpublish");
        bypass.admit(&mut tx, &user, &target.id, &action).await?;
    }
    let ip = ip.to_string();
    let actor = Actor {
        user: &user.0.user_id,
        ip: Some(&ip),
    };
    take_down(&mut tx, &state, actor, &target).await?;
    let owed = owe(&state);
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    let (exported, error) = owed.pay_and_tell().await;
    Ok(Json(json!({
        "id": target.id,
        "publishedAt": null,
        "staticExport": exported,
        "error": error,
    })))
}

/// Path of what is live, and its full address when the site has one. Both are
/// `None` when visitors have no page for it.
async fn address_of(
    state: &AppState,
    about: &Facts,
) -> Result<(Option<String>, Option<String>), ApiError> {
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let Some(path) = items::live_path_in(&mut conn, &about.target).await? else {
        return Ok((None, None));
    };
    let path = address::url_path(&path);
    let address = address_of_site(state, &mut conn, &about.site).await?;
    let url = address.map(|address| format!("{address}{path}"));
    Ok((Some(path), url))
}

/// The public address of a site, without a slash at its end.
pub(crate) async fn address_of_site(
    state: &AppState,
    conn: &mut sqlx::SqliteConnection,
    site: &str,
) -> Result<Option<String>, ApiError> {
    let site = gesso_db::sites::get_in(conn, site)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let address = public_url(&site, None, state.config.site_url.as_deref());
    Ok((!address.is_empty()).then_some(address))
}

/// Whether the public address of a site already leads somebody to it, as far as
/// Gesso knows: the editor is used at it, a visitor came by its name, or a host
/// has the site. Until then only the address of the editor shows the site.
pub(crate) async fn answers(state: &AppState, address: &str) -> Result<bool, ApiError> {
    let address = url::Url::parse(address).ok();
    let Some(name) = address.as_ref().and_then(url::Url::host_str) else {
        return Ok(false);
    };
    let own = crate::http::origin_host(&state.origin);
    if own.is_some_and(|own| own.eq_ignore_ascii_case(name)) || state.site_cache.names.has(name) {
        return Ok(true);
    }
    let hosts = gesso_db::deploy::list(&state.pool).await?;
    Ok(hosts.iter().any(|host| host.last_deployed_at.is_some()))
}

/// What a button that shows something live opens: its public address once that
/// answers, and the path at the editor until then.
async fn to_open(
    state: &AppState,
    path: Option<String>,
    url: Option<String>,
) -> Result<Option<String>, ApiError> {
    match url {
        Some(url) if answers(state, &url).await? => Ok(Some(url)),
        _ => Ok(path),
    }
}

/// Whether nobody but this computer can open the site as far as Gesso knows: it answers at
/// `localhost`, has no public address, and was never sent to a host.
pub(crate) async fn only_here(state: &AppState, site: &str) -> Result<bool, ApiError> {
    let host = crate::http::origin_host(&state.origin);
    if !host.is_some_and(crate::http::is_loopback_host) {
        return Ok(false);
    }
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    if address_of_site(state, &mut conn, site).await?.is_some() {
        return Ok(false);
    }
    drop(conn);
    let hosts = gesso_db::deploy::list(&state.pool).await?;
    Ok(hosts.iter().all(|host| host.last_deployed_at.is_none()))
}

/// What shows a page or an item as visitors see it now; `None` when it has no
/// page on the site.
pub(crate) async fn live_link(
    state: &AppState,
    target: &Target,
) -> Result<Option<String>, ApiError> {
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let about = Facts::of(&mut conn, target).await?;
    drop(conn);
    let (path, url) = address_of(state, &about).await?;
    to_open(state, path, url).await
}

/// Where visitors find a page or an item now, whatever its draft says, and what
/// they see at the front of the site. For the front page also the pages that
/// could take its place.
async fn live_address(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    Subject(target): Subject,
) -> Result<Json<Value>, ApiError> {
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let about = gesso_db::targets::info_in(&mut conn, &target)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let me = user.map_or(String::new(), |Extension(user)| user.0.user_id);
    let plan = seen::planned(&mut conn, &me, &target).await?;
    drop(conn);
    let about = Facts::from_info(target, about);
    let (front, live) = gesso_db::pages::front(&state.pool, &about.site).await?;
    let (path, url) = address_of(&state, &about).await?;
    let open = to_open(&state, path.clone(), url.clone()).await?;
    let home = path.as_deref() == Some("/");
    let others = if home {
        gesso_db::pages::other_live(&state.pool, &about.site, &about.target.id).await?
    } else {
        Vec::new()
    };
    let pages: Vec<Value> = others
        .iter()
        .map(|(id, title, slug)| json!({ "id": id, "title": title, "slug": slug }))
        .collect();
    Ok(Json(json!({
        "path": path,
        "url": url,
        "open": open,
        "home": home,
        "pages": pages,
        "front": front,
        "live": live,
        "plan": plan,
    })))
}

/// Move a published page to the front of the site, and record it.
pub(crate) async fn set_home(
    conn: &mut sqlx::SqliteConnection,
    actor: Actor<'_>,
    id: &str,
) -> Result<(), DbError> {
    gesso_db::pages::make_home_in(conn, id, &Author::user(actor.user)).await?;
    gesso_db::audit::record(
        conn,
        "page.home",
        Some(actor.user),
        Some(id),
        actor.ip,
        None,
    )
    .await
}

/// Make a published page the front page of the live site.
async fn make_home(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Subject(target): Subject,
) -> Res<Json<Value>> {
    let user = require_publisher(user)?;
    let id = &target.id;
    let mut tx = user.begin(&state.pool).await?;
    if gesso_db::pages::get_in(&mut tx, id).await?.is_none() {
        return Err(ApiError::not_found().into());
    }
    if gesso_db::approvals::guards_live(&mut tx, &target).await? {
        bypass.admit(&mut tx, &user, id, "page.home").await?;
    }
    let ip = ip.to_string();
    let actor = Actor {
        user: &user.0.user_id,
        ip: Some(&ip),
    };
    set_home(&mut tx, actor, id).await.map_err(|e| match e {
        DbError::NotFound => {
            ApiError::conflict("Publish this page before making it the home page.").into()
        }
        e => crate::http::wire::Fail::from(e),
    })?;
    let owed = owe(&state);
    tx.commit().await.map_err(DbError::from)?;
    let (exported, error) = owed.pay_and_tell().await;
    Ok(Json(json!({
        "id": id,
        "slug": "",
        "staticExport": exported,
        "error": error,
    })))
}
