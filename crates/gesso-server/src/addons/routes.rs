//! `/sites/{site}/addons`: look at a file, install it, and what belongs to that.

use super::hooks::{self, Failed};
use super::program::may_run;
use super::source::{self, Newest};
use crate::auth::AuthUser;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp, Turn};
use crate::policy::Bypass;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Extension, Json, Router};
use gesso_core::addons::{BLOCK, FIELDS, KIND};
use gesso_core::content::validate_id;
use gesso_core::roles::Permission;
use gesso_db::addons::{self, Installed};
use gesso_db::published::PublishedPage;
use gesso_db::{audit, DbError, Tx};
use gesso_render::addon::{version_of, Addon, Block, BlockSpec, Blocks, Program, Use};
use gesso_render::{render_page_with, ExtensionRuntime, RenderOptions, RenderSite};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::{BTreeSet, HashSet};
use std::net::IpAddr;

/// Largest file with entries that an add-on reads.
const MAX_ENTRIES_FILE: usize = 5 * 1024 * 1024;

pub(super) const MAX_FILE: usize = gesso_render::addon::MAX_FILE;

pub(crate) fn router() -> Router<AppState> {
    let room = DefaultBodyLimit::max(MAX_FILE);
    Router::new()
        .route("/sites/{site_id}/addons", get(list).post(install))
        .route("/sites/{site_id}/addon-blocks", get(blocks))
        .route("/sites/{site_id}/addon-file", post(look).layer(room))
        .route("/sites/{site_id}/addon-file/load", post(load))
        .route(
            "/sites/{site_id}/addon-file/{file}/{block}",
            get(preview_waiting),
        )
        .route(
            "/sites/{site_id}/addons/{id}",
            axum::routing::delete(remove),
        )
        .route("/sites/{site_id}/addons/{id}/file", get(download))
        .route("/sites/{site_id}/addons/{id}/newest", post(newest))
        .route("/sites/{site_id}/addons/{id}/version", put(go_back))
        .route("/sites/{site_id}/addons/{id}/program", put(program))
        .route("/sites/{site_id}/addons/{id}/preview/{block}", get(preview))
        .route("/sites/{site_id}/addon-files", get(files))
        .route(
            "/collections/{id}/addon-files/{addon}/{format}",
            get(write_file)
                .post(read_file)
                .layer(DefaultBodyLimit::max(MAX_ENTRIES_FILE)),
        )
}

async fn site_in(conn: &mut sqlx::SqliteConnection, site: &str) -> Res<gesso_core::content::Site> {
    validate_id(site).map_err(|_| ApiError::not_found())?;
    let site = gesso_db::sites::get_in(conn, site).await?;
    Ok(site.ok_or_else(ApiError::not_found)?)
}

// ---------------------------------------------------------------- what is there

/// An add-on as the screen shows it: what it says about itself, and what it
/// brings.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct About<'a> {
    id: &'a str,
    name: &'a str,
    version: &'a str,
    author: &'a str,
    license: &'a str,
    about: &'a str,
    website: Option<&'a str>,
    can_update: bool,
    blocks: Vec<Brings<'a>>,
    program: Option<Asks<'a>>,
}

#[derive(Serialize)]
struct Brings<'a> {
    id: &'a str,
    name: &'a str,
    about: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    picture: Option<&'a str>,
}

/// What a program asks to do, before anybody has allowed it.
#[derive(Serialize)]
struct Asks<'a> {
    uses: &'a [Use],
    settings: &'a [gesso_render::addon::Setting],
    formats: &'a [gesso_render::addon::FileFormat],
    every: Option<gesso_render::addon::Every>,
}

impl<'a> About<'a> {
    fn of(addon: &'a Addon) -> Self {
        let brings = |block: &'a BlockSpec| Brings {
            id: &block.id,
            name: &block.name,
            about: &block.about,
            picture: block.picture.as_deref(),
        };
        let asks = |program: &'a Program| Asks {
            uses: &program.uses,
            settings: &program.settings,
            formats: &program.formats,
            every: program.every,
        };
        Self {
            id: &addon.id,
            name: &addon.name,
            version: &addon.version,
            author: &addon.author,
            license: &addon.license,
            about: &addon.about,
            website: addon.website.as_deref(),
            can_update: addon.updates.is_some(),
            blocks: addon.blocks.iter().map(brings).collect(),
            program: addon.program.as_ref().map(asks),
        }
    }
}

async fn out(tx: &mut sqlx::SqliteConnection, site: &str, one: &Installed) -> Res<Value> {
    let id = &one.addon.id;
    let mut all = serde_json::to_value(About::of(&one.addon)).map_err(DbError::from)?;
    let versions = addons::versions_in(tx, site, id).await?;
    let earlier: Vec<Value> = versions
        .iter()
        .filter(|version| !version.in_use)
        .map(|v| json!({ "sha256": v.sha256, "version": v.version, "installedAt": v.installed_at }))
        .collect();
    all["sha256"] = json!(one.sha256);
    all["source"] = json!(one.source);
    all["installedAt"] = json!(one.installed_at);
    all["earlier"] = json!(earlier);
    if one.addon.program.is_some() {
        let state = addons::state_in(tx, site, id).await?;
        all["state"] = json!({
            "isOn": state.is_on, "allowed": state.allowed, "settings": state.settings,
            "nextRun": state.next_run, "lastRun": state.last_run,
            "problem": state.problem, "problemAt": state.problem_at,
        });
    }
    Ok(all)
}

async fn list(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(site): Path<String>,
) -> Res<Json<Value>> {
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    site_in(&mut conn, &site).await?;
    let mut all = Vec::new();
    for one in addons::list_in(&mut conn, &site).await? {
        all.push(out(&mut conn, &site, &one).await?);
    }
    Ok(Json(json!({
        "addons": all,
        "canChange": user.require(Permission::ManageSettings).is_ok(),
        "canLoad": state.config.addon_hosts.is_open(),
        "canRun": may_run(),
    })))
}

/// The blocks that can go into a page, for everybody who writes.
async fn blocks(State(state): State<AppState>, Path(site): Path<String>) -> Res<Json<Value>> {
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    site_in(&mut conn, &site).await?;
    let mut all = Vec::new();
    for one in addons::list_in(&mut conn, &site).await? {
        for block in &one.blocks {
            let spec = &block.spec;
            all.push(json!({
                "block": block.name, "name": spec.name, "about": spec.about,
                "search": spec.search, "addon": one.addon.name, "picture": spec.picture,
                "fields": spec.fields, "options": spec.options,
                "start": started(block),
            }));
        }
    }
    if gesso_db::locations::on_in(&mut conn, &site).await? {
        for block in gesso_render::local::own_blocks() {
            let spec = &block.spec;
            // The location that the page is about fills the fields.
            all.push(json!({
                "block": block.name, "name": spec.name, "about": spec.about,
                "search": spec.search, "addon": "Gesso", "picture": spec.picture,
                "fields": [], "options": spec.options, "start": {},
            }));
        }
    }
    let mut out = json!({ "blocks": all });
    // What an owner let in from other services is chosen in the same list.
    let outside = crate::appearance::placeable_in(&mut conn, &site).await?;
    if !outside.is_empty() {
        out["outside"] = outside.into();
    }
    Ok(Json(out))
}

/// What the fields of a new block say.
fn started(block: &Block) -> Map<String, Value> {
    let fields = block.spec.fields.iter();
    let fields = fields.filter_map(|field| Some((field.id.clone(), field.started()?)));
    fields.collect()
}

// ---------------------------------------------------------------- a file to look at

/// Check a file and say what it brings. Nothing of it is on the site yet.
async fn look(
    State(state): State<AppState>,
    _turn: Turn,
    Extension(user): Extension<AuthUser>,
    Path(site): Path<String>,
    file: Bytes,
) -> Res<Json<Value>> {
    user.require(Permission::ManageSettings)?;
    looked(&state, &user, &site, &file).await
}

async fn looked(state: &AppState, user: &AuthUser, site: &str, file: &[u8]) -> Res<Json<Value>> {
    let addon = Addon::read(file).map_err(|why| Fail::field("file", why.plain()))?;
    // A program that cannot run would only be found out later.
    let (addon, read) = tokio::task::spawn_blocking(move || {
        let read = super::program_of(&addon);
        (addon, read)
    })
    .await
    .map_err(|_| ApiError::internal())?;
    read.map_err(|why| Fail::field("file", why))?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    site_in(&mut conn, site).await?;
    let have = addons::get_in(&mut conn, site, &addon.id).await?;
    let taken = crate::extensions::is_built_in(&addon.id);
    if taken {
        let message = format!("Gesso itself has an add-on called {}.", addon.id);
        return Err(Fail::field("file", message));
    }
    source::wait(state, user, file).await?;
    let mut all = serde_json::to_value(About::of(&addon)).map_err(DbError::from)?;
    all["file"] = json!(addons::hash(file));
    all["size"] = json!(file.len());
    all["replaces"] = json!(have.map(|one| {
        let is_newer = version_of(&addon.version) > version_of(&one.addon.version);
        json!({ "version": one.addon.version, "sha256": one.sha256, "author": one.addon.author,
                "isNewer": is_newer })
    }));
    Ok(Json(all))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Load {
    address: String,
    /// What the author says the file has. Another file is not shown at all.
    sha256: String,
}

impl WireBody for Load {
    const MAX_BYTES: usize = 8 * 1024;
    fn validate(&self) -> Res<()> {
        match source::sha256(&self.sha256) {
            Some(_) => Ok(()),
            None => Err(Fail::field(
                "sha256",
                "Copy the SHA-256 that the author gives for the file: 64 letters and digits.",
            )),
        }
    }
}

/// Load a file from the web, because somebody clicked.
async fn load(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(site): Path<String>,
    Wire(body): Wire<Load>,
) -> Res<Json<Value>> {
    user.require(Permission::ManageSettings)?;
    note(&state, &user, ip, &site, "addon.load", &body.address).await?;
    let file = source::load(&state, "address", &body.address, MAX_FILE as u64).await?;
    if source::sha256(&body.sha256).as_deref() != Some(&*addons::hash(&file)) {
        return Err(Fail::field(
            "sha256",
            "The file at this address is another one: its SHA-256 differs. Nothing was installed.",
        ));
    }
    looked(&state, &user, &site, &file).await
}

/// Before something is loaded: which host was asked, and for whom.
async fn note(
    state: &AppState,
    user: &AuthUser,
    ip: IpAddr,
    site: &str,
    event: &str,
    address: &str,
) -> Res<()> {
    let host = url::Url::parse(address.trim()).ok();
    let host = host.as_ref().and_then(url::Url::host_str);
    let mut tx = user.begin(&state.pool).await?;
    site_in(&mut tx, site).await?;
    let (who, ip) = (Some(&*user.0.user_id), ip.to_string());
    audit::record(&mut *tx, event, who, Some(site), Some(&ip), host).await?;
    Ok(tx.commit().await.map_err(DbError::from)?)
}

/// Ask the author of an add-on for its newest version, because somebody clicked.
async fn newest(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path((site, id)): Path<(String, String)>,
) -> Res<Json<Value>> {
    user.require(Permission::ManageSettings)?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let one = addons::get_in(&mut conn, &site, &id).await?;
    drop(conn);
    let one = one.ok_or_else(ApiError::not_found)?;
    let from = one
        .addon
        .updates
        .as_deref()
        .ok_or_else(ApiError::not_found)?;
    note(&state, &user, ip, &site, "addon.newest", from).await?;
    let file = source::load(&state, "updates", from, 16 * 1024).await?;
    let unread = || Fail::field("updates", "The author's answer could not be read.");
    let found: Newest = serde_json::from_slice(&file).map_err(|_| unread())?;
    let sha256 = source::sha256(&found.sha256).ok_or_else(unread)?;
    let version = version_of(&found.version).ok_or_else(unread)?;
    Ok(Json(json!({
        "version": found.version, "address": found.address, "sha256": sha256,
        "isNewer": Some(version) > version_of(&one.addon.version),
    })))
}

// ---------------------------------------------------------------- changing the site

/// One change, in one transaction.
struct Edit {
    state: AppState,
    user: AuthUser,
    ip: IpAddr,
    bypass: Bypass,
    site: String,
    tx: Tx,
}

impl Edit {
    async fn begin(
        state: AppState,
        user: AuthUser,
        ip: IpAddr,
        bypass: Bypass,
        site: String,
    ) -> Res<Self> {
        user.require(Permission::ManageSettings)?;
        let mut tx = user.begin(&state.pool).await?;
        site_in(&mut tx, &site).await?;
        Ok(Self {
            state,
            user,
            ip,
            bypass,
            site,
            tx,
        })
    }

    async fn installed(&mut self, id: &str) -> Res<Installed> {
        let one = addons::get_in(&mut self.tx, &self.site, id).await?;
        Ok(one.ok_or_else(ApiError::not_found)?)
    }

    /// Whether visitors see one of its blocks.
    async fn is_live(&mut self, id: &str) -> Res<bool> {
        let used = addons::usage_in(&mut self.tx, &self.site, id).await?;
        Ok(!used.live_sites().is_empty())
    }

    /// `live` says whether pages of visitors change.
    async fn finish(mut self, event: &str, live: bool, addon: &Addon, detail: &str) -> Res<Value> {
        let id = addon.id.as_str();
        if live {
            self.bypass
                .live(&mut self.tx, &self.user, &self.site, id, event)
                .await?;
        }
        let detail = match detail {
            "" => format!("{} {}", addon.name, addon.version),
            detail => format!("{} {}: {detail}", addon.name, addon.version),
        };
        let (who, ip) = (Some(&*self.user.0.user_id), self.ip.to_string());
        audit::record(
            &mut *self.tx,
            event,
            who,
            Some(id),
            Some(&ip),
            Some(&detail),
        )
        .await?;
        let one = addons::get_in(&mut self.tx, &self.site, id).await?;
        let shown = match &one {
            Some(one) => out(&mut self.tx, &self.site, one).await?,
            None => Value::Null,
        };
        let owed = crate::publish::owe_if(&self.state, live);
        self.tx.commit().await.map_err(DbError::from)?;
        owed.pay().await;
        Ok(shown)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Install {
    /// The SHA-256 of the file that was looked at.
    file: String,
    #[serde(default)]
    source: Option<String>,
}

impl WireBody for Install {
    const MAX_BYTES: usize = 8 * 1024;
    fn validate(&self) -> Res<()> {
        let is_long = |source: &String| source.len() > 2000;
        match self.source.as_ref().is_some_and(is_long) {
            true => Err(Fail::field("source", "This is too long.")),
            false => Ok(()),
        }
    }
}

/// Use the file that was looked at. Its program does not run before somebody
/// has allowed that.
async fn install(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path(site): Path<String>,
    Wire(body): Wire<Install>,
) -> Res<(StatusCode, Json<Value>)> {
    user.require(Permission::ManageSettings)?;
    let file = source::waited(&state, &user, &body.file).await?;
    let addon = Addon::read(&file).map_err(|why| Fail::field("file", why.plain()))?;
    if crate::extensions::is_built_in(&addon.id) {
        return Err(ApiError::not_found().into());
    }
    let mut edit = Edit::begin(state, user, ip, bypass, site).await?;
    let before = addons::get_in(&mut edit.tx, &edit.site, &addon.id).await?;
    let who = edit.user.0.user_id.clone();
    let source = body.source.as_deref();
    let one = addons::install_in(&mut edit.tx, &edit.site, &file, source, Some(&who)).await?;
    let live = changes_pages(&mut edit, before.as_ref(), &one).await?;
    let (event, detail) = match &before {
        Some(old) => ("addon.update", format!("before {}", old.addon.version)),
        None => ("addon.install", String::new()),
    };
    let shown = edit.finish(event, live, &one.addon, &detail).await?;
    Ok((StatusCode::CREATED, Json(shown)))
}

/// Whether visitors get other pages with `now` than with `before`.
async fn changes_pages(edit: &mut Edit, before: Option<&Installed>, now: &Installed) -> Res<bool> {
    let Some(before) = before.filter(|before| before.sha256 != now.sha256) else {
        return Ok(false);
    };
    let keys = |one: &Installed| -> BTreeSet<String> {
        one.blocks
            .iter()
            .map(|block| format!("{} {}", block.name, block.key))
            .collect()
    };
    let id = &now.addon.id;
    if keys(before) != keys(now) && edit.is_live(id).await? {
        return Ok(true);
    }
    let state = addons::state_in(&mut edit.tx, &edit.site, id).await?;
    Ok(state.is_on && state.allowed.contains(&Use::PagesChange))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Version {
    sha256: String,
}

impl WireBody for Version {
    const MAX_BYTES: usize = 1024;
    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

/// Use an earlier version again.
async fn go_back(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path((site, id)): Path<(String, String)>,
    Wire(body): Wire<Version>,
) -> Res<Json<Value>> {
    let mut edit = Edit::begin(state, user, ip, bypass, site).await?;
    let before = edit.installed(&id).await?;
    let file = addons::file_in(&mut edit.tx, &edit.site, &id, Some(&body.sha256)).await?;
    let file = file.ok_or_else(ApiError::not_found)?;
    let who = edit.user.0.user_id.clone();
    let source = before.source.as_deref();
    let one = addons::install_in(&mut edit.tx, &edit.site, &file, source, Some(&who)).await?;
    let live = changes_pages(&mut edit, Some(&before), &one).await?;
    let detail = format!("before {}", before.addon.version);
    let shown = edit
        .finish("addon.version", live, &one.addon, &detail)
        .await?;
    Ok(Json(shown))
}

async fn remove(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path((site, id)): Path<(String, String)>,
) -> Res<StatusCode> {
    let mut edit = Edit::begin(state, user, ip, bypass, site).await?;
    let one = edit.installed(&id).await?;
    let used = addons::usage_in(&mut edit.tx, &edit.site, &id).await?;
    if !used.is_empty() {
        let message = format!(
            "“{}” is still used in {}. Take its blocks out there first.",
            one.addon.name,
            used.summary()
        );
        return Err(Fail::in_use(message, &used));
    }
    let state = addons::state_in(&mut edit.tx, &edit.site, &id).await?;
    let live = state.is_on && state.allowed.contains(&Use::PagesChange);
    addons::remove_in(&mut edit.tx, &edit.site, &id).await?;
    edit.finish("addon.remove", live, &one.addon, "").await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Decision {
    is_on: bool,
    allowed: BTreeSet<Use>,
    settings: Map<String, Value>,
}

impl WireBody for Decision {
    const MAX_BYTES: usize = 32 * 1024;
    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

/// Allow a program something, turn it on or off, and choose its settings.
async fn program(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path((site, id)): Path<(String, String)>,
    Wire(body): Wire<Decision>,
) -> Res<Json<Value>> {
    if body.is_on && !may_run() {
        return Err(
            ApiError::conflict("Programs of add-ons are turned off on this server.").into(),
        );
    }
    let mut edit = Edit::begin(state, user, ip, bypass, site).await?;
    let one = edit.installed(&id).await?;
    let before = addons::state_in(&mut edit.tx, &edit.site, &id).await?;
    let Decision {
        is_on,
        allowed,
        settings,
    } = body;
    let who = edit.user.0.user_id.clone();
    let site = &edit.site;
    let now = addons::set_in(
        &mut edit.tx,
        site,
        &one.addon,
        is_on,
        &allowed,
        &settings,
        Some(&who),
    )
    .await?;
    let changes = |state: &addons::State| state.is_on && state.allowed.contains(&Use::PagesChange);
    let same = before.settings == now.settings && changes(&before) == changes(&now);
    let live = (changes(&before) || changes(&now)) && !same;
    let names: Vec<&str> = allowed.iter().map(|what| what.as_str()).collect();
    let detail = match is_on {
        true => format!("on, may {}", names.join(", ")),
        false => "off".to_owned(),
    };
    let shown = edit
        .finish("addon.program", live, &one.addon, &detail)
        .await?;
    Ok(Json(shown))
}

/// The file, as it came.
async fn download(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path((site, id)): Path<(String, String)>,
) -> Res<Response> {
    user.require(Permission::Design)?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let one = addons::get_in(&mut conn, &site, &id).await?;
    let one = one.ok_or_else(ApiError::not_found)?;
    let file = addons::file_in(&mut conn, &site, &id, None).await?;
    let file = file.ok_or_else(ApiError::not_found)?;
    let name = format!("{}-{}.gesso-addon.json", one.addon.id, one.addon.version);
    let named = HeaderValue::from_str(&format!("attachment; filename=\"{name}\""));
    let headers = [
        (
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        ),
        (
            header::CONTENT_DISPOSITION,
            named.map_err(|_| ApiError::internal())?,
        ),
        (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
    ];
    Ok((headers, file).into_response())
}

// ---------------------------------------------------------------- how a block looks

async fn preview_waiting(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path((site, file, block)): Path<(String, String, String)>,
) -> Res<Response> {
    user.require(Permission::ManageSettings)?;
    let file = source::waited(&state, &user, &file).await?;
    let addon = Addon::read(&file).map_err(|why| Fail::field("file", why.plain()))?;
    shown(&state, &site, &Blocks::of(&addon), &block).await
}

async fn preview(
    State(state): State<AppState>,
    Path((site, id, block)): Path<(String, String, String)>,
) -> Res<Response> {
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let one = addons::get_in(&mut conn, &site, &id).await?;
    drop(conn);
    let one = one.ok_or_else(ApiError::not_found)?;
    shown(&state, &site, &one.blocks, &block).await
}

/// A page with nothing but one block, as it starts, drawn like every page of
/// the site.
async fn shown(
    state: &AppState,
    site: &str,
    blocks: &[std::sync::Arc<Block>],
    id: &str,
) -> Res<Response> {
    let block = blocks.iter().find(|block| block.spec.id == id);
    let block = block.ok_or_else(ApiError::not_found)?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let name = site_in(&mut conn, site).await?.name;
    let look = crate::appearance::load_in(&mut conn, site).await?;
    drop(conn);
    let node = json!({ BLOCK: block.name, FIELDS: started(block) });
    let page = PublishedPage {
        id: "page".into(),
        site_id: site.to_owned(),
        slug: String::new(),
        title: block.spec.name.clone(),
        tree: json!({ "id": "root", "kind": "root", "children": [
            { "id": "section", "kind": "section", "props": { "padding": 24 }, "children": [
                { "id": "block", "kind": KIND, "children": [] },
            ] },
        ] }),
        seo: Map::from_iter([("import".into(), json!({ "nodes": { "block": node } }))]),
        published_at: 0,
    };
    let media = &crate::render::NoMedia;
    let mut page = crate::render::page(&page, media);
    let bare = look.shell(&HashSet::new());
    look.decorate(&mut page, &(Vec::new(), Vec::new()), &bare, media);
    let mut site = RenderSite::single(page);
    site.name = name;
    let mut ext = ExtensionRuntime::empty();
    ext.blocks.add(blocks);
    let options = RenderOptions::default();
    let page = render_page_with(&site, &site.pages[0], &options, &ext);
    let page = page.map_err(|_| ApiError::internal())?;
    let fixed = HeaderValue::from_static;
    let headers = [
        (
            header::CONTENT_SECURITY_POLICY,
            fixed(
                "default-src 'none'; img-src data:; style-src 'unsafe-inline'; \
                 frame-ancestors 'self'; sandbox",
            ),
        ),
        (header::X_FRAME_OPTIONS, fixed("SAMEORIGIN")),
        (header::CACHE_CONTROL, fixed("no-store")),
    ];
    Ok((headers, Html(page.html)).into_response())
}

// ---------------------------------------------------------------- files of entries

impl From<Failed> for Fail {
    fn from(failed: Failed) -> Self {
        match failed {
            Failed::Db(error) => error.into(),
            Failed::Api(error) => error.into(),
            Failed::Says(why) => Self::field("file", why),
        }
    }
}

/// The kinds of files that programs read and write here.
async fn files(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(site): Path<String>,
) -> Res<Json<Value>> {
    user.require(Permission::Edit)?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    site_in(&mut conn, &site).await?;
    Ok(Json(
        json!({ "formats": hooks::offers(&mut conn, &site).await? }),
    ))
}

async fn collection(state: &AppState, id: &str) -> Res<gesso_core::content::Collection> {
    validate_id(id).map_err(|_| ApiError::not_found())?;
    let found = gesso_db::collections::get(&state.pool, id).await?;
    Ok(found.ok_or_else(ApiError::not_found)?)
}

/// All entries of a collection in a file of this kind.
async fn write_file(
    State(state): State<AppState>,
    _turn: Turn,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path((id, addon, format)): Path<(String, String, String)>,
) -> Res<Response> {
    user.require(Permission::Edit)?;
    let collection = collection(&state, &id).await?;
    let (format, file) = hooks::export(&state, &collection, (&addon, &format)).await?;
    let (who, ip) = (Some(&*user.0.user_id), ip.to_string());
    let mut tx = user.begin(&state.pool).await?;
    let detail = format!("{} by {addon}", format.name);
    audit::record(
        &mut *tx,
        "item.export",
        who,
        Some(&id),
        Some(&ip),
        Some(&detail),
    )
    .await?;
    tx.commit().await.map_err(DbError::from)?;
    let name = format!("{}.{}", collection.slug, format.ending);
    let named = HeaderValue::from_str(&format!("attachment; filename=\"{name}\""));
    let fixed = HeaderValue::from_static;
    let headers = [
        // A program wrote it, so it is only ever saved.
        (header::CONTENT_TYPE, fixed("application/octet-stream")),
        (header::X_CONTENT_TYPE_OPTIONS, fixed("nosniff")),
        (
            header::CONTENT_DISPOSITION,
            named.map_err(|_| ApiError::internal())?,
        ),
        (header::CACHE_CONTROL, fixed("no-store")),
    ];
    Ok((headers, file).into_response())
}

/// Suggest the entries of a file for a collection.
async fn read_file(
    State(state): State<AppState>,
    _turn: Turn,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path((id, addon, format)): Path<(String, String, String)>,
    file: Bytes,
) -> Res<(StatusCode, Json<Value>)> {
    user.require(Permission::Edit)?;
    let collection = collection(&state, &id).await?;
    let ip = ip.to_string();
    let which = (addon.as_str(), format.as_str());
    let made = hooks::import(&state, (&user, &ip), &collection, which, file.to_vec()).await?;
    let (change, entries) = made;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "change": change, "entries": entries })),
    ))
}
