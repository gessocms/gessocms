//! The API of imports. Everything needs the right to change content and
//! collections; what visitors see also follows the rules of publishing.

use super::site::{self, Current};
use super::{
    bundle, folder, has_source, plan, plan_view, remove_folder, run, settled, to_json, undo,
    Rights, Stop, NO_SOURCE, SOURCE,
};
use crate::auth::AuthUser;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp, Turn};
use crate::import::migrate::{Choices, ImportBundle, ImportPlan, Limits, Publish, LOCATIONS};
use crate::media::clean_name;
use crate::policy::Bypass;
use crate::reviews::{AtOnce, By, Face, On};
use axum::extract::multipart::{Field, Multipart, MultipartError, MultipartRejection};
use axum::extract::{DefaultBodyLimit, Path, Query, State as Shared};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Extension, Json, Router};
use gesso_core::content::new_id;
use gesso_core::roles::{Access, Permission};
use gesso_db::imports::{self, Entry, Filter, Job, Live, NewJob, Outcome, State, Step};
use gesso_db::sessions::Asked;
use gesso_db::{approvals, audit, pages, users, DbError};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use sqlx::SqliteConnection;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::AsyncWriteExt;

const BODY_OVERHEAD: usize = 64 * 1024;
/// Uploads of a site that wait for somebody.
const MAX_OPEN: i64 = 10;
const LISTED: i64 = 50;
const PAGE: i64 = 100;
const MAX_ADDRESS: usize = 2048;
/// An upload that stops coming for this long is given up.
const IDLE: Duration = Duration::from_secs(30);

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/sites/{site}/imports", get(list))
        .route("/sites/{site}/imports/feed", post(start_feed))
        .route("/imports/{id}", get(show).delete(remove))
        .route("/imports/{id}/plan", get(show_plan))
        .route("/imports/{id}/choices", put(choose))
        .route("/imports/{id}/run", post(start))
        .route("/imports/{id}/cancel", post(cancel))
        .route("/imports/{id}/resume", post(resume))
        .route("/imports/{id}/files", post(fetch_again))
        .route("/imports/{id}/publish", post(publish_rest))
        .route("/imports/{id}/undo", post(take_back))
        .route("/imports/{id}/entries", get(entries))
        .route("/imports/{id}/report", get(report))
        .route("/imports/{id}/compare", post(super::compare::compare))
}

/// Mounted beside the media upload, outside the short request timeout.
pub(crate) fn upload_router() -> Router<AppState> {
    let cap = max_input().saturating_add(BODY_OVERHEAD);
    Router::new().route(
        "/sites/{site}/imports",
        post(upload).layer(DefaultBodyLimit::max(cap)),
    )
}

fn max_input() -> usize {
    usize::try_from(Limits::default().max_input).unwrap_or(usize::MAX)
}

fn may_import(user: &AuthUser) -> Result<(), ApiError> {
    user.require(Permission::ManageSchema)?;
    user.require(Permission::Edit)
}

impl From<Stop> for Fail {
    fn from(stop: Stop) -> Self {
        match stop {
            Stop::Cancelled => ApiError::conflict("This import has changed. Load it again.").into(),
            Stop::Problem(message) => Fail::Body(
                StatusCode::UNPROCESSABLE_ENTITY,
                Box::new(json!({ "error": "import", "message": message })),
            ),
        }
    }
}

pub(super) async fn find(state: &AppState, user: &AuthUser, id: &str) -> Res<Job> {
    may_import(user)?;
    Ok(imports::get(&state.pool, id)
        .await?
        .ok_or_else(ApiError::not_found)?)
}

/// The job as it is in the transaction that changes it.
async fn found_in(conn: &mut SqliteConnection, id: &str) -> Res<Job> {
    Ok(imports::get_in(conn, id)
        .await?
        .ok_or_else(ApiError::not_found)?)
}

async fn known_site(state: &AppState, id: &str) -> Res<()> {
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    gesso_db::sites::get_in(&mut conn, id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(())
}

/// The address of the old site, or of a feed, as somebody types it.
pub(super) fn address(raw: &str, field: &'static str) -> Res<Option<String>> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Ok(None);
    }
    let full = match raw.contains("://") {
        true => raw.to_owned(),
        false => format!("https://{raw}"),
    };
    let url = url::Url::parse(&full).ok().filter(|url| {
        matches!(url.scheme(), "http" | "https")
            && url.host_str().is_some_and(|h| !h.is_empty())
            && url.username().is_empty()
            && url.password().is_none()
            && full.len() <= MAX_ADDRESS
    });
    match url {
        Some(url) => Ok(Some(url.into())),
        None => Err(Fail::field(
            field,
            "This is not a web address. It looks like https://example.com.",
        )),
    }
}

async fn room(state: &AppState, site: &str) -> Res<()> {
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    match imports::count_open_in(&mut conn, site).await? >= MAX_OPEN {
        true => Err(ApiError::conflict(
            "Ten imports are waiting already. Finish or delete one first.",
        )
        .into()),
        false => Ok(()),
    }
}

async fn create(state: &AppState, user: &AuthUser, job: &NewJob<'_>) -> Res<Json<Value>> {
    let mut tx = user.begin(&state.pool).await?;
    imports::create_in(&mut tx, job).await?;
    tx.commit().await.map_err(DbError::from)?;
    let job = imports::get(&state.pool, job.id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(view(state, &job).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Feed {
    url: String,
    #[serde(default)]
    site_url: String,
}

impl WireBody for Feed {
    const MAX_BYTES: usize = 8 * 1024;

    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

async fn start_feed(
    Shared(state): Shared<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(site): Path<String>,
    Wire(body): Wire<Feed>,
) -> Res<(StatusCode, Json<Value>)> {
    may_import(&user)?;
    known_site(&state, &site).await?;
    let Some(source) = address(&body.url, "url")? else {
        return Err(Fail::field(
            "url",
            "Give the address of the feed or the site.",
        ));
    };
    let site_url = address(&body.site_url, "site_url")?;
    room(&state, &site).await?;
    let job = NewJob {
        id: &new_id(),
        site_id: &site,
        user_id: &user.0.user_id,
        source: &source,
        is_feed: true,
        site_url: site_url.as_deref(),
    };
    Ok((StatusCode::CREATED, create(&state, &user, &job).await?))
}

fn multipart_err(e: &MultipartError) -> Fail {
    match e.status() {
        StatusCode::PAYLOAD_TOO_LARGE => too_large(),
        _ => ApiError::bad_request("malformed multipart body").into(),
    }
}

/// What somebody can do whose file is above the limit.
fn larger() -> String {
    let max = max_input() / (1024 * 1024);
    format!("This file is larger than {max} MB. Export the pictures separately, or in parts.")
}

/// Whether a file of this length can be imported.
pub(super) fn fits(len: u64) -> Result<(), String> {
    match len {
        0 => Err("The file is empty.".into()),
        len if len > Limits::default().max_input => Err(larger()),
        _ => Ok(()),
    }
}

fn too_large() -> Fail {
    Fail::Body(
        StatusCode::PAYLOAD_TOO_LARGE,
        Box::new(json!({
            "error": "payload_too_large", "field": "file",
            "message": larger(),
        })),
    )
}

async fn next_chunk(field: &mut Field<'_>) -> Res<Option<axum::body::Bytes>> {
    match tokio::time::timeout(IDLE, field.chunk()).await {
        Ok(chunk) => chunk.map_err(|e| multipart_err(&e)),
        Err(_) => Err(ApiError::bad_request("the upload stopped before its end").into()),
    }
}

/// Folder of a new job. Removed again when the upload fails or its request
/// goes away.
struct Draft {
    dir: Option<std::path::PathBuf>,
}

impl Drop for Draft {
    fn drop(&mut self) {
        if let Some(dir) = self.dir.take() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

async fn upload(
    Shared(state): Shared<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(site): Path<String>,
    body: Result<Multipart, MultipartRejection>,
) -> Res<(StatusCode, Json<Value>)> {
    may_import(&user)?;
    known_site(&state, &site).await?;
    room(&state, &site).await?;
    let mut body = body.map_err(|_| ApiError::unsupported_media_type())?;
    let id = new_id();
    let dir = folder(&state, &id);
    let failed = |e: std::io::Error| {
        tracing::error!(error = %e, "import upload cannot be stored");
        ApiError::internal()
    };
    tokio::fs::create_dir_all(&dir).await.map_err(failed)?;
    let mut draft = Draft {
        dir: Some(dir.clone()),
    };
    let (mut name, mut site_url) = (None, None);
    let mut fields = 0;
    while let Some(mut field) = body.next_field().await.map_err(|e| multipart_err(&e))? {
        fields += 1;
        if fields > 8 {
            return Err(ApiError::bad_request("too many form fields").into());
        }
        match field.name() {
            Some("file") if name.is_some() => {
                return Err(ApiError::bad_request("send exactly one file").into());
            }
            Some("file") => {
                name = Some(clean_name(field.file_name().unwrap_or("")));
                let file = tokio::fs::File::create(dir.join(SOURCE)).await;
                let mut file = file.map_err(failed)?;
                let mut len = 0;
                while let Some(chunk) = next_chunk(&mut field).await? {
                    len += chunk.len();
                    if len > max_input() {
                        return Err(too_large());
                    }
                    file.write_all(&chunk).await.map_err(failed)?;
                }
                if len == 0 {
                    return Err(Fail::field("file", "The file is empty."));
                }
                file.sync_all().await.map_err(failed)?;
            }
            Some("site_url") => {
                let mut raw = Vec::new();
                while let Some(chunk) = next_chunk(&mut field).await? {
                    raw.extend_from_slice(&chunk);
                    if raw.len() > MAX_ADDRESS {
                        return Err(Fail::field("site_url", "This address is too long."));
                    }
                }
                site_url = address(&String::from_utf8_lossy(&raw), "site_url")?;
            }
            _ => while next_chunk(&mut field).await?.is_some() {},
        }
    }
    let Some(name) = name else {
        return Err(Fail::field("file", "Choose a file."));
    };
    let job = NewJob {
        id: &id,
        site_id: &site,
        user_id: &user.0.user_id,
        source: match name.as_str() {
            "" => "export",
            name => name,
        },
        is_feed: false,
        site_url: site_url.as_deref(),
    };
    let created = create(&state, &user, &job).await?;
    draft.dir = None;
    Ok((StatusCode::CREATED, created))
}

async fn list(
    Shared(state): Shared<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(site): Path<String>,
) -> Res<Json<Value>> {
    may_import(&user)?;
    known_site(&state, &site).await?;
    let jobs = imports::list(&state.pool, &site, LISTED).await?;
    let mut names: HashMap<String, String> = HashMap::new();
    for member in imports::members(&state.pool).await? {
        names.insert(member.id, member.name);
    }
    let jobs: Vec<Value> = jobs
        .iter()
        .map(|job| {
            let by = job.user_id.as_ref().and_then(|id| names.get(id));
            Value::Object(summary(job, by.map(String::as_str)))
        })
        .collect();
    Ok(Json(json!({ "imports": jobs })))
}

fn summary(job: &Job, by: Option<&str>) -> Map<String, Value> {
    let value = json!({
        "id": job.id,
        "site_id": job.site_id,
        "state": job.state,
        "source": job.source,
        "is_feed": job.is_feed,
        "site_url": job.site_url,
        "format": job.format,
        "problem": job.problem,
        "is_undo": job.is_undo,
        "by": by,
        "created_at": job.created_at,
        "started_at": job.started_at,
        "finished_at": job.finished_at,
    });
    match value {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

/// A job with its progress and what can be done with it.
pub(super) async fn view(state: &AppState, job: &Job) -> Res<Value> {
    let by = match &job.user_id {
        Some(id) => users::get(&state.pool, id).await?.map(|u| u.name),
        None => None,
    };
    let counts = imports::counts(&state.pool, &job.id).await?;
    // What another site has not given out may come later. What the export has
    // no use of now, it never has.
    let failed_away: i64 = (counts.iter())
        .filter(|c| c.step == "file" && c.state == "failed" && c.away)
        .map(|c| c.entries)
        .sum();
    let mut progress = Vec::new();
    let mut files_left = false;
    for step in Step::ALL {
        let mut own = Map::new();
        let mut total = 0;
        for outcome in Outcome::ALL {
            let of = counts
                .iter()
                .filter(|c| c.step == step.as_str() && c.state == outcome.as_str());
            let n: i64 = of.map(|c| c.entries).sum();
            total += n;
            own.insert(outcome.as_str().to_owned(), json!(n));
            files_left |= step == Step::File && outcome == Outcome::Pending && n > 0;
        }
        if total == 0 {
            continue;
        }
        let live = |of: i64| -> i64 {
            let is_it = |c: &&imports::Count| c.step == step.as_str() && c.live == of;
            counts.iter().filter(is_it).map(|c| c.entries).sum()
        };
        own.insert("step".into(), json!(step));
        own.insert("total".into(), json!(total));
        own.insert("to_publish".into(), json!(live(1)));
        own.insert("published".into(), json!(live(2)));
        if step == Step::File {
            own.insert("away".into(), json!(failed_away));
        }
        progress.push(Value::Object(own));
    }
    let stopped = matches!(job.state, State::Cancelled | State::Failed);
    let has_source = has_source(state, &job.id).await;
    let mut out = summary(job, by.as_deref());
    let (mut can_fetch, mut can_publish) = (false, false);
    if job.state == State::Done {
        let next = next_steps(state, job).await?;
        can_fetch = has_source && failed_away > 0;
        can_publish = has_source && next.drafts > 0 && !next.needs_approval;
        out.insert("next".into(), json!(next));
    }
    out.insert("progress".into(), json!(progress));
    out.insert("skip_missing".into(), json!(job.skip_missing));
    out.insert(
        "can".into(),
        json!({
            "run": job.state == State::Review && has_source,
            "cancel": matches!(job.state, State::Running | State::Undoing),
            "resume": stopped && (job.is_undo || job.is_feed || has_source),
            "skip_missing": stopped && !job.is_undo && !job.skip_missing && files_left && has_source,
            "fetch_again": can_fetch,
            "publish": can_publish,
            "undo": (stopped || job.state == State::Done) && job.started_at.is_some() && !job.is_undo,
            "delete": !matches!(job.state, State::Running | State::Undoing),
        }),
    );
    Ok(Value::Object(out))
}

/// What the owner of a site may still want to do after an import.
#[derive(serde::Serialize)]
struct Next {
    /// Without an address there are no feeds, no sitemap and no previews when
    /// somebody shares a page.
    needs_address: bool,
    /// Old addresses of feeds that lead nowhere until then.
    feeds_wait: i64,
    /// Were public at the old site, and are drafts here.
    drafts: i64,
    needs_approval: bool,
    /// Go online on the day the old site had for them.
    planned: i64,
    /// The site has a menu, from the import or from somebody.
    has_menu: bool,
    /// Locations it brought, which head office has a screen for.
    locations: i64,
    /// What people did for this import so far: choices, and changes in the
    /// editor. Breaks do not count.
    minutes: i64,
    /// Drafts of the site that keep visitors from what is online now.
    hidden: Vec<Hidden>,
}

#[derive(serde::Serialize)]
struct Hidden {
    id: String,
    title: String,
    path: String,
}

async fn next_steps(state: &AppState, job: &Job) -> Res<Next> {
    let drafts = imports::unpublished(&state.pool, &job.id).await?;
    let planned = imports::planned(&state.pool, &job.id).await?;
    let worked = imports::worked(&state.pool, &job.id).await?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let site = gesso_db::sites::get_in(&mut conn, &job.site_id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let default = state.config.site_url.as_deref();
    let look = crate::appearance::load_in(&mut conn, &job.site_id).await?;
    let needs_address = crate::publish::public_url(&site, None, default).is_empty();
    Ok(Next {
        needs_address,
        feeds_wait: match needs_address {
            true => imports::feeds_in(&mut conn, &job.id).await?,
            false => 0,
        },
        drafts,
        planned,
        needs_approval: approvals::required(&mut conn, &job.site_id).await?,
        minutes: (worked + 59_999) / 60_000,
        has_menu: !look.links().is_empty(),
        locations: match gesso_db::locations::on_in(&mut conn, &job.site_id).await? {
            true => imports::made_in(&mut conn, &job.id, LOCATIONS).await?,
            false => 0,
        },
        hidden: imports::hidden_pages_in(&mut conn, &job.id)
            .await?
            .into_iter()
            .map(|(id, title, path)| Hidden { id, title, path })
            .collect(),
    })
}

async fn show(
    Shared(state): Shared<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<String>,
) -> Res<Json<Value>> {
    let job = find(&state, &user, &id).await?;
    Ok(Json(view(&state, &job).await?))
}

/// A plan and everything it was made from.
pub(super) struct Made {
    pub(super) bundle: Arc<ImportBundle>,
    pub(super) current: Current,
    pub(super) choices: Choices,
    pub(super) plan: ImportPlan,
    pub(super) rights: Rights,
}

/// Plan a job for the person who asks, on the site as it is now.
pub(super) async fn make_plan(state: &AppState, job: &Job, may: Access) -> Res<Made> {
    if job.state != State::Review {
        return Err(ApiError::conflict("This import has no plan to look at.").into());
    }
    if !has_source(state, &job.id).await {
        return Err(Stop::problem(NO_SOURCE).into());
    }
    let choices: Choices = serde_json::from_str(&job.choices).map_err(DbError::from)?;
    let bundle = settled(bundle(state, job).await?, &choices).await?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let current = site::load(&mut conn, &job.site_id, &bundle).await?;
    let approval = approvals::required(&mut conn, &job.site_id).await?;
    drop(conn);
    let plan = plan(&bundle, current.snapshot.clone(), choices.clone()).await?;
    Ok(Made {
        bundle,
        current,
        choices,
        plan,
        rights: Rights::of(may, approval),
    })
}

async fn plan_json(state: &AppState, job: &Job, user: &AuthUser) -> Res<Json<Value>> {
    Ok(Json(plan_value(state, job, user.0.access()).await?))
}

pub(super) async fn plan_value(state: &AppState, job: &Job, may: Access) -> Res<Value> {
    let made = make_plan(state, job, may).await?;
    let members = imports::members(&state.pool).await?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let front = match pages::front_in(&mut conn, &job.site_id).await? {
        Some((id, _)) => pages::get_in(&mut conn, &id).await?.map(|p| p.title),
        None => None,
    };
    let address = crate::publish::address_of_site(state, &mut conn, &job.site_id).await?;
    drop(conn);
    let view = tokio::task::spawn_blocking(move || {
        plan_view::view(&made, &members, front.as_deref(), address.is_some())
    });
    Ok(view.await.map_err(|_| ApiError::internal())?)
}

async fn show_plan(
    Shared(state): Shared<AppState>,
    Extension(user): Extension<AuthUser>,
    _turn: Turn,
    Path(id): Path<String>,
) -> Res<Json<Value>> {
    let job = find(&state, &user, &id).await?;
    plan_json(&state, &job, &user).await
}

impl WireBody for Choices {
    const MAX_BYTES: usize = 512 * 1024;

    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

async fn choose(
    Shared(state): Shared<AppState>,
    Extension(user): Extension<AuthUser>,
    _turn: Turn,
    Path(id): Path<String>,
    Wire(choices): Wire<Choices>,
) -> Res<Json<Value>> {
    find(&state, &user, &id).await?;
    let members = imports::members(&state.pool).await?;
    if let Some(unknown) = choices
        .people
        .values()
        .find(|id| !members.iter().any(|m| m.id == **id))
    {
        tracing::debug!(person = %unknown, "import choice names nobody");
        return Err(Fail::field("people", "This person has no account here."));
    }
    let mut tx = user.begin(&state.pool).await?;
    let job = imports::get_in(&mut tx, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    if job.state != State::Review {
        return Err(ApiError::conflict("This import has started already.").into());
    }
    imports::work_in(&mut tx, &id).await?;
    imports::set_choices(&mut tx, &id, &to_json(&choices)?).await?;
    tx.commit().await.map_err(DbError::from)?;
    let job = find(&state, &user, &id).await?;
    plan_json(&state, &job, &user).await
}

/// Call it in the transaction that starts the work.
async fn alone(conn: &mut SqliteConnection, job: &Job) -> Res<()> {
    match imports::other_at_work_in(conn, &job.site_id, &job.id).await? {
        true => Err(ApiError::conflict(
            "Another import is at work on this site. Wait until it is done.",
        )
        .into()),
        false => Ok(()),
    }
}

async fn start(
    Shared(state): Shared<AppState>,
    Extension(user): Extension<AuthUser>,
    _turn: Turn,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
) -> Res<Json<Value>> {
    let job = find(&state, &user, &id).await?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    alone(&mut conn, &job).await?;
    drop(conn);
    let made = make_plan(&state, &job, user.0.access()).await?;
    if let Some(problem) = run::problems(&made.plan, &made.current.snapshot).first() {
        return Err(Stop::problem(problem.as_str()).into());
    }
    let ip = ip.to_string();
    let parts = (&*made.bundle, &made.plan, &made.current, &made.choices);
    let who = (Asked::By(&user.0), user.0.user_id.as_str(), Some(&*ip));
    if !run::begin(&state, &job, who, parts, &made.rights).await? {
        return Err(ApiError::conflict(
            "This import has started already, or another one is at work on this site.",
        )
        .into());
    }
    let job = find(&state, &user, &id).await?;
    Ok(Json(view(&state, &job).await?))
}

/// Move a job on and say who did it.
async fn change(
    state: &AppState,
    job: &Job,
    (user, ip): (&AuthUser, &str),
    (from, to): (&[State], State),
    event: Option<&str>,
) -> Res<Json<Value>> {
    let mut tx = user.begin(&state.pool).await?;
    move_on(&mut tx, job, from, to).await?;
    if let Some(event) = event {
        let who = Some(user.0.user_id.as_str());
        audit::record(
            &mut *tx,
            event,
            who,
            Some(&job.id),
            Some(ip),
            Some(&job.source),
        )
        .await?;
    }
    tx.commit().await.map_err(DbError::from)?;
    answer(state, &job.id).await
}

async fn move_on(conn: &mut SqliteConnection, job: &Job, from: &[State], to: State) -> Res<()> {
    match imports::go(conn, &job.id, from, to, None).await? {
        true => Ok(()),
        false => Err(ApiError::conflict("This import has changed. Load it again.").into()),
    }
}

/// Answer with the job as it is now.
async fn answer(state: &AppState, id: &str) -> Res<Json<Value>> {
    let job = imports::get(&state.pool, id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(view(state, &job).await?))
}

async fn cancel(
    Shared(state): Shared<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
) -> Res<Json<Value>> {
    let job = find(&state, &user, &id).await?;
    let from = [State::Running, State::Undoing];
    let who = (&user, ip.to_string());
    let to = (from.as_slice(), State::Cancelled);
    change(&state, &job, (who.0, &who.1), to, Some("import.cancel")).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Resume {
    /// Leave out the files of sites that do not answer.
    #[serde(default)]
    skip_missing: bool,
}

impl WireBody for Resume {
    const MAX_BYTES: usize = 1024;

    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

async fn resume(
    Shared(state): Shared<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path(id): Path<String>,
    Wire(body): Wire<Resume>,
) -> Res<Json<Value>> {
    may_import(&user)?;
    let mut tx = user.begin(&state.pool).await?;
    let job = found_in(&mut tx, &id).await?;
    let (to, event) = match (job.is_undo, job.started_at) {
        (true, _) => (State::Undoing, "import.undo"),
        (_, Some(_)) => (State::Running, "import.resume"),
        _ => (State::Reading, "import.resume"),
    };
    if to != State::Reading {
        alone(&mut tx, &job).await?;
    }
    if to == State::Undoing {
        may_take_back(&mut tx, &user, &bypass, &job).await?;
    }
    move_on(&mut tx, &job, &[State::Cancelled, State::Failed], to).await?;
    if body.skip_missing {
        imports::set_skip_missing(&mut tx, &id, true).await?;
    }
    // The rest is made with the rights of whoever goes on with it.
    let who = user.0.user_id.as_str();
    imports::set_user(&mut tx, &id, who).await?;
    if to != State::Reading {
        let ip = ip.to_string();
        let by = (Some(who), Some(ip.as_str()));
        audit::record(&mut *tx, event, by.0, Some(&id), by.1, Some(&job.source)).await?;
    }
    tx.commit().await.map_err(DbError::from)?;
    answer(&state, &id).await
}

/// Ask the old site once more for the files that failed, and put them in.
async fn fetch_again(
    Shared(state): Shared<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
) -> Res<Json<Value>> {
    let job = find(&state, &user, &id).await?;
    again(&state, &job, (&user, ip.to_string()), Again::Files).await
}

/// Put online what was public at the old site and came in as drafts.
async fn publish_rest(
    Shared(state): Shared<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
) -> Res<Json<Value>> {
    let job = find(&state, &user, &id).await?;
    user.require(Permission::Publish)?;
    again(&state, &job, (&user, ip.to_string()), Again::Publish).await
}

#[derive(Clone, Copy, PartialEq)]
enum Again {
    Files,
    Publish,
}

/// Go on with an import that was done.
async fn again(
    state: &AppState,
    job: &Job,
    (user, ip): (&AuthUser, String),
    what: Again,
) -> Res<Json<Value>> {
    if !has_source(state, &job.id).await {
        return Err(ApiError::conflict(
            "The export is not on the server any more. Upload it again to import what is missing.",
        )
        .into());
    }
    let mut tx = user.begin(&state.pool).await?;
    alone(&mut tx, job).await?;
    let n = match what {
        Again::Files => imports::fetch_again_in(&mut tx, &job.id).await?,
        Again::Publish => {
            if approvals::required(&mut tx, &job.site_id).await? {
                return Err(ApiError::conflict(
                    "This site asks for approval before something goes online. Send the drafts for review.",
                )
                .into());
            }
            let mut choices: Choices = serde_json::from_str(&job.choices).map_err(DbError::from)?;
            choices.publish = Publish::AsBefore;
            imports::set_choices(&mut tx, &job.id, &to_json(&choices)?).await?;
            imports::publish_again_in(&mut tx, &job.id).await?
        }
    };
    if n == 0 {
        return Err(ApiError::conflict("There is nothing left to do here.").into());
    }
    imports::set_user(&mut tx, &job.id, &user.0.user_id).await?;
    move_on(&mut tx, job, &[State::Done], State::Running).await?;
    let event = match what {
        Again::Files => "import.files",
        Again::Publish => "import.publish",
    };
    let who = Some(user.0.user_id.as_str());
    audit::record(
        &mut *tx,
        event,
        who,
        Some(&job.id),
        Some(&ip),
        Some(&job.source),
    )
    .await?;
    tx.commit().await.map_err(DbError::from)?;
    answer(state, &job.id).await
}

/// What taking an import back needs, whoever begins with it or goes on: the
/// right to delete, nothing that people have worked with, and approval when
/// visitors see something of it now, whoever put that online.
async fn may_take_back(
    conn: &mut SqliteConnection,
    user: &AuthUser,
    bypass: &Bypass,
    job: &Job,
) -> Res<()> {
    user.require(Permission::Delete)?;
    unblocked(conn, job).await?;
    if imports::is_public_in(conn, &job.id).await? {
        let (site, id) = (&job.site_id, &job.id);
        bypass.live(conn, user, site, id, "import.undo").await?;
    }
    Ok(())
}

/// Refuse to take an import back that people have worked with.
async fn unblocked(conn: &mut SqliteConnection, job: &Job) -> Res<()> {
    let entries = imports::entries_in(conn, &job.id).await?;
    let found = undo::blockers(conn, job, &entries).await?;
    if !found.is_empty() {
        const SHOWN: usize = 50;
        return Err(Fail::Body(
            StatusCode::CONFLICT,
            Box::new(json!({
                "error": "undo_blocked",
                "message": "People have worked with this import since. Taking it back would lose that.",
                "total": found.len(),
                "blockers": &found[..found.len().min(SHOWN)],
            })),
        ));
    }
    Ok(())
}

async fn take_back(
    Shared(state): Shared<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path(id): Path<String>,
) -> Res<Json<Value>> {
    may_import(&user)?;
    let mut tx = user.begin(&state.pool).await?;
    let job = found_in(&mut tx, &id).await?;
    user.require(Permission::Delete)?;
    if job.started_at.is_none() || job.is_undo {
        return Err(ApiError::conflict("There is nothing to take back.").into());
    }
    alone(&mut tx, &job).await?;
    may_take_back(&mut tx, &user, &bypass, &job).await?;
    let from = [State::Done, State::Cancelled, State::Failed];
    if !imports::go(&mut tx, &id, &from, State::Undoing, None).await? {
        return Err(ApiError::conflict("This import has changed. Load it again.").into());
    }
    // It is their work from here on, and made with their rights.
    imports::set_user(&mut tx, &id, &user.0.user_id).await?;
    let ip = ip.to_string();
    let who = Some(user.0.user_id.as_str());
    audit::record(
        &mut *tx,
        "import.undo",
        who,
        Some(&id),
        Some(&ip),
        Some(&job.source),
    )
    .await?;
    tx.commit().await.map_err(DbError::from)?;
    answer(&state, &id).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wanted {
    #[serde(default)]
    step: String,
    #[serde(default)]
    outcome: String,
    /// `1` for entries that say something went differently.
    #[serde(default)]
    detail: u8,
    #[serde(default)]
    after: i64,
}

async fn entries(
    Shared(state): Shared<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<String>,
    Query(wanted): Query<Wanted>,
) -> Res<Json<Value>> {
    find(&state, &user, &id).await?;
    let unknown = || ApiError::bad_request("unknown step or outcome");
    let mut filter = Filter {
        with_detail: wanted.detail == 1,
        after: wanted.after.max(0),
        ..Filter::default()
    };
    if !wanted.step.is_empty() {
        filter.step = Some(Step::parse(&wanted.step).ok_or_else(unknown)?);
    }
    if !wanted.outcome.is_empty() {
        filter.outcome = Some(Outcome::parse(&wanted.outcome).ok_or_else(unknown)?);
    }
    let (found, total) = imports::find(&state.pool, &id, &filter, PAGE).await?;
    // Items are found through their collection.
    let of = Filter {
        step: Some(Step::Collection),
        ..Filter::default()
    };
    let (collections, _) = imports::find(&state.pool, &id, &of, 1000).await?;
    let own = |e: &Entry| {
        let found = collections.iter().find(|c| c.collection == e.collection);
        found.and_then(|c| c.target_id.clone())
    };
    let next = found.last().filter(|_| found.len() as i64 == PAGE);
    let next = next.map(|e| e.seq);
    let list: Vec<Value> = found
        .iter()
        .map(|e| {
            json!({
                "seq": e.seq, "step": e.step, "title": e.title, "source": e.source,
                "outcome": e.outcome, "live": e.live == Live::Yes, "detail": e.detail,
                "id": e.target_id.as_ref().filter(|_| e.outcome != Outcome::Undone),
                "collection_id": own(e),
            })
        })
        .collect();
    Ok(Json(
        json!({ "entries": list, "total": total, "next": next }),
    ))
}

async fn report(
    Shared(state): Shared<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<String>,
) -> Res<Json<Value>> {
    let job = find(&state, &user, &id).await?;
    let raw = job.report.as_deref().ok_or_else(ApiError::not_found)?;
    Ok(Json(serde_json::from_str(raw).map_err(DbError::from)?))
}

/// Forget a job. What it made stays, and cannot be taken back any more.
async fn remove(
    Shared(state): Shared<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
) -> Res<StatusCode> {
    find(&state, &user, &id).await?;
    let mut tx = user.begin(&state.pool).await?;
    let job = imports::get_in(&mut tx, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    if matches!(job.state, State::Running | State::Undoing) {
        return Err(ApiError::conflict("Cancel this import first.").into());
    }
    if job.started_at.is_some() {
        let (who, ip) = (Some(user.0.user_id.as_str()), ip.to_string());
        audit::record(
            &mut *tx,
            "import.delete",
            who,
            Some(&id),
            Some(&ip),
            Some(&job.source),
        )
        .await?;
    }
    match job.started_at.is_some() && job.state != State::Undone {
        true => imports::hide_in(&mut tx, &id).await?,
        false => imports::delete_in(&mut tx, &id).await?,
    }
    tx.commit().await.map_err(DbError::from)?;
    state.imports.forget(&id);
    remove_folder(&state, &id).await;
    Ok(StatusCode::NO_CONTENT)
}

/// An import that somebody wants to take back, or whose undo should go on, for
/// a request.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TakeBack {}

impl WireBody for TakeBack {
    const MAX_BYTES: usize = 16;

    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

/// What it made and is still there, by step.
async fn made_in(conn: &mut SqliteConnection, job: &Job) -> Result<Map<String, Value>, DbError> {
    let mut out: Map<String, Value> = Map::new();
    if matches!(job.state, State::Undoing | State::Undone) {
        return Ok(out);
    }
    for entry in imports::entries_in(conn, &job.id).await? {
        if entry.outcome == Outcome::Done {
            let count = out.entry(entry.step.as_str()).or_insert(json!(0));
            *count = json!(count.as_u64().unwrap_or(0) + 1);
        }
    }
    Ok(out)
}

impl AtOnce for TakeBack {
    const NEEDS: Permission = Permission::Delete;

    async fn check(&self, conn: &mut SqliteConnection, on: On<'_>, user: &AuthUser) -> Res<()> {
        may_import(user)?;
        let job = found_in(conn, on.target).await?;
        unblocked(conn, &job).await
    }

    async fn face(&self, conn: &mut SqliteConnection, on: On<'_>) -> Res<Option<Face>> {
        let job = imports::get_in(conn, on.target).await?;
        let Some(job) = job.filter(|job| job.site_id == on.site) else {
            return Ok(None);
        };
        let shown = json!({ "imported": made_in(conn, &job).await? });
        let title = format!("Take the import from {} back", job.source);
        Ok(Some(Face::new(title, shown)))
    }

    /// Nothing to add. It fails once people have worked with the import, and
    /// then the request is out of date.
    async fn look(&self, conn: &mut SqliteConnection, on: On<'_>, _: &str) -> Res<Value> {
        let job = found_in(conn, on.target).await?;
        unblocked(conn, &job).await?;
        Ok(Value::Null)
    }

    /// It goes on after this, with the rights of whoever of the two may do it.
    async fn make(
        self,
        conn: &mut SqliteConnection,
        _: &AppState,
        on: On<'_>,
        by: By<'_>,
    ) -> Res<()> {
        let job = found_in(conn, on.target).await?;
        if job.started_at.is_none() {
            return Err(ApiError::conflict("There is nothing to take back.").into());
        }
        alone(conn, &job).await?;
        unblocked(conn, &job).await?;
        let from: &[State] = match job.is_undo {
            true => &[State::Cancelled, State::Failed],
            false => &[State::Done, State::Cancelled, State::Failed],
        };
        move_on(conn, &job, from, State::Undoing).await?;
        imports::set_user(conn, &job.id, by.backer).await?;
        let (who, about) = (Some(by.actor.user), Some(job.source.as_str()));
        let event = "import.undo";
        audit::record(conn, event, who, Some(&job.id), by.actor.ip, about).await?;
        Ok(())
    }
}
