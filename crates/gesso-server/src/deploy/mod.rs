//! Owner-configured static deploy adapters.

mod adapters;
mod client;
mod cloudflare;
pub(crate) mod crypto;
pub(crate) mod http;
#[cfg(test)]
mod memory_tests;
mod netlify;
#[cfg(test)]
mod provider_tests;
mod s3;
#[cfg(test)]
mod tests;
mod workers;
#[cfg(test)]
mod workers_tests;

use self::client::Progress;
use crate::alarm::Alarm;
use crate::auth::AuthUser;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState};
use crate::publish::known::Memory;
use crate::secretbox::Purpose;
use crate::webhooks::address::{self, Address};
use crate::webhooks::ssrf;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use gesso_core::roles::Permission;
use gesso_db::deploy::{self, Upsert};
use gesso_db::sessions::Asked;
use gesso_db::DbError;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::hash_map::Entry;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

const BODY: usize = 8 * 1024;

/// Whether visitors of this host get from an old address to the new one.
pub(crate) fn follows(kind: &str, old: &crate::publish::Old) -> bool {
    let most = match kind {
        "s3" => 0,
        "cloudflare" | "workers" => cloudflare::MAX_REDIRECTS,
        _ => usize::MAX,
    };
    old.file || old.line.is_some_and(|line| line <= most)
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/deploy", get(list))
        .route("/deploy/{kind}", get(get_one).put(put).delete(delete))
        .route("/deploy/{kind}/now", post(deploy_now))
}

/// Deploys in progress, by kind. A deploy asked for while one of the same kind
/// is running starts when that one ends, however often it was asked for, so
/// two uploads never overlap and the newest site always gets out.
#[derive(Default)]
pub struct Deploys {
    running: Mutex<HashMap<String, Running>>,
    /// What the last deploy of each kind knew of the files.
    known: Mutex<HashMap<String, Arc<Memory>>>,
}

#[derive(Default)]
struct Running {
    again: bool,
    progress: Arc<Progress>,
}

impl Deploys {
    fn running(&self) -> MutexGuard<'_, HashMap<String, Running>> {
        self.running.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn known(&self) -> MutexGuard<'_, HashMap<String, Arc<Memory>>> {
        self.known.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn memory(&self, kind: &str) -> Arc<Memory> {
        self.known().entry(kind.to_owned()).or_default().clone()
    }

    /// The next deploy of this kind reads every file. One that is running keeps
    /// what it knows to itself.
    fn forget(&self, kind: &str) {
        self.known().remove(kind);
    }

    /// `None` when one is already running; it will then run once more.
    fn begin(&self, kind: &str) -> Option<Arc<Progress>> {
        match self.running().entry(kind.to_owned()) {
            Entry::Occupied(mut running) => {
                running.get_mut().again = true;
                None
            }
            Entry::Vacant(free) => Some(free.insert(Running::default()).progress.clone()),
        }
    }

    /// Whether to run once more; otherwise the kind is free again.
    fn again(&self, kind: &str) -> bool {
        let mut running = self.running();
        match running.get_mut(kind) {
            Some(r) if r.again => {
                r.again = false;
                true
            }
            _ => {
                running.remove(kind);
                false
            }
        }
    }

    /// Files sent and files to send, once a running deploy knows them.
    fn progress(&self, kind: &str) -> Option<Sent> {
        let (done, total) = self.running().get(kind)?.progress.get();
        (total > 0).then_some(Sent { done, total })
    }
}

#[derive(Serialize)]
struct Sent {
    done: usize,
    total: usize,
}

/// Start every deploy marked automatic after the public folder was rebuilt.
/// When nothing `changed`, only targets whose last deploy failed are retried.
pub fn auto_deploy(state: &AppState, changed: bool) {
    let state = state.clone();
    tokio::spawn(async move {
        let targets = match deploy::list(&state.pool).await {
            Ok(targets) => targets,
            Err(error) => {
                tracing::error!(%error, "listing deploy targets failed");
                return;
            }
        };
        let now = gesso_db::now_ms();
        let waits = |t: &deploy::Target| t.due_at.is_some_and(|due| due > now);
        for t in (targets.into_iter()).filter(|t| t.auto_deploy && !waits(t)) {
            if changed || t.last_status.as_deref() == Some("failed") {
                launch(&state, &t.kind);
            }
        }
    });
}

/// Start each deploy that waits for a publish to stand when its time comes.
pub(crate) async fn run(state: AppState) {
    let alarm = Alarm::new(&state.pool, &["deploy_targets"]);
    loop {
        match fire_due(&state, gesso_db::now_ms()).await {
            Ok(next) => alarm.wait(next).await,
            Err(error) => {
                tracing::error!(%error, "a waiting deploy could not be started");
                alarm.rest().await;
            }
        }
    }
}

/// Start the deploys whose wait is over at `now`. Returns when the next one is
/// due.
pub(crate) async fn fire_due(state: &AppState, now: i64) -> Result<Option<i64>, DbError> {
    let next = deploy::next_due(&state.pool).await?;
    if next.is_none_or(|due| due > now) {
        return Ok(next);
    }
    for kind in deploy::take_due(&state.pool, now).await? {
        launch(state, &kind);
    }
    deploy::next_due(&state.pool).await
}

/// Run a deploy in the background, or once more after the running one.
fn launch(state: &AppState, kind: &str) {
    let Some(progress) = state.deploys.begin(kind) else {
        return;
    };
    let (state, kind) = (state.clone(), kind.to_owned());
    tokio::spawn(async move {
        loop {
            progress.expect(0);
            run_and_record(&state, &kind, &progress).await;
            if !state.deploys.again(&kind) {
                return;
            }
        }
    });
}

/// Deploys that were running when the server stopped did not finish.
pub async fn recover(state: &AppState) {
    if let Err(error) = deploy::fail_interrupted(&state.pool).await {
        tracing::error!(%error, "could not reset interrupted deploys");
    }
}

/// One line about all deploy targets for the publishing status.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    /// `running`, `failed`, `outdated` (the host lacks the latest changes) or
    /// `success`; the first that applies to any target.
    state: &'static str,
    kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    progress: Option<Sent>,
    /// An automatic deploy starts then.
    #[serde(skip_serializing_if = "Option::is_none")]
    due_at: Option<i64>,
}

/// `None` before the first deploy. Error texts are for the owner, who can act
/// on them.
pub async fn summary(state: &AppState, owner: bool) -> Result<Option<Summary>, ApiError> {
    let targets = deploy::list(&state.pool).await?;
    let state_of = |t: &deploy::Target| match t.last_status.as_deref() {
        Some("success") if t.outdated => Some("outdated"),
        Some("success") => Some("success"),
        Some("failed") => Some("failed"),
        Some("running") => Some("running"),
        _ => None,
    };
    let order = ["running", "failed", "outdated", "success"];
    Ok(order.into_iter().find_map(|s| {
        let t = targets.iter().find(|t| state_of(t) == Some(s))?;
        Some(Summary {
            state: s,
            kind: t.kind.clone(),
            error: t.last_error.clone().filter(|_| owner),
            at: t.last_deployed_at,
            progress: state.deploys.progress(&t.kind),
            due_at: targets.iter().filter_map(|t| t.due_at).max(),
        })
    }))
}

fn require_owner(user: &AuthUser) -> Res<()> {
    Ok(user.require(Permission::ManageSettings)?)
}

async fn record(
    state: &AppState,
    event: &str,
    actor: Option<&str>,
    kind: &str,
    detail: Option<&str>,
) -> Result<(), gesso_db::DbError> {
    gesso_db::audit::record(
        &mut *gesso_db::turn(&state.pool).await?,
        event,
        actor,
        Some(kind),
        None,
        detail,
    )
    .await
}

fn secret_of(state: &AppState) -> Res<&str> {
    state
        .secret
        .as_ref()
        .and_then(|s| s.expose())
        .filter(|s| s.len() >= 16)
        .ok_or_else(|| ApiError::unavailable("server secret is not configured").into())
}

fn kind_of(kind: &str) -> Res<&str> {
    if deploy::kind_ok(kind) {
        Ok(kind)
    } else {
        Err(ApiError::not_found().into())
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TargetOut {
    kind: String,
    config: Value,
    configured: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    hint: Option<String>,
    auto_deploy: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_deployed_at: Option<i64>,
    outdated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    progress: Option<Sent>,
}

fn out(state: &AppState, row: deploy::Target) -> TargetOut {
    let progress = state.deploys.progress(&row.kind);
    let mut config: Value = serde_json::from_str(&row.config).unwrap_or(json!({}));
    if let Some(config) = config.as_object_mut() {
        config.remove("address");
    }
    let configured = row.ciphertext.is_some() || row.kind == "webhook";
    TargetOut {
        kind: row.kind,
        config,
        configured,
        hint: row.hint,
        auto_deploy: row.auto_deploy,
        last_status: row.last_status,
        last_error: row.last_error,
        last_deployed_at: row.last_deployed_at,
        outdated: row.outdated,
        progress,
    }
}

async fn list(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> Res<Json<Value>> {
    require_owner(&user)?;
    let rows = deploy::list(&state.pool).await?;
    Ok(Json(json!({
        "targets": rows.into_iter().map(|row| out(&state, row)).collect::<Vec<_>>(),
        "kinds": deploy::KINDS,
    })))
}

async fn get_one(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(kind): Path<String>,
) -> Res<Json<TargetOut>> {
    require_owner(&user)?;
    let kind = kind_of(&kind)?;
    let row = deploy::get(&state.pool, kind)
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(out(&state, row)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Save {
    #[serde(default)]
    account_id: String,
    #[serde(default)]
    project: String,
    #[serde(default)]
    script: String,
    #[serde(default)]
    site_id: String,
    #[serde(default)]
    endpoint: String,
    #[serde(default)]
    bucket: String,
    #[serde(default)]
    region: String,
    #[serde(default)]
    prefix: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    token: String,
    #[serde(default)]
    access_key: String,
    #[serde(default)]
    secret_key: String,
    #[serde(default)]
    auto_deploy: bool,
}

impl WireBody for Save {
    const MAX_BYTES: usize = BODY;
    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

fn token_ok(s: &str) -> bool {
    !s.is_empty() && crypto::secret_ok(s)
}

fn ident(s: &str, max: usize) -> bool {
    let b = s.as_bytes();
    (1..=max).contains(&b.len())
        && b.iter()
            .all(|c| c.is_ascii_alphanumeric() || *c == b'-' || *c == b'_')
}

fn config_json(kind: &str, body: &Save, allow_loopback: bool) -> Res<String> {
    let v = match kind {
        "cloudflare" => {
            if !ident(&body.account_id, 64) {
                return Err(Fail::field("accountId", "invalid account id"));
            }
            let project = if !body.project.is_empty() {
                body.project.as_str()
            } else {
                body.script.as_str()
            };
            if !ident(project, 64) {
                return Err(Fail::field("project", "invalid project or script"));
            }
            json!({ "accountId": body.account_id, "project": project })
        }
        "workers" => {
            if !ident(&body.account_id, 64) {
                return Err(Fail::field("accountId", "invalid account id"));
            }
            if !ident(&body.script, 63) {
                return Err(Fail::field("script", "invalid name"));
            }
            if !body.bucket.is_empty() && !ident(&body.bucket, 63) {
                return Err(Fail::field("bucket", "invalid bucket"));
            }
            json!({
                "accountId": body.account_id,
                "script": body.script,
                "bucket": body.bucket,
            })
        }
        "netlify" => {
            if !ident(&body.site_id, 64) {
                return Err(Fail::field("siteId", "invalid site id"));
            }
            json!({ "siteId": body.site_id })
        }
        "s3" => {
            s3::validate_endpoint(&body.endpoint, allow_loopback)
                .map_err(|_| Fail::field("endpoint", "endpoint is not allowed"))?;
            if !ident(&body.bucket, 64) {
                return Err(Fail::field("bucket", "invalid bucket"));
            }
            let region = if body.region.is_empty() {
                "auto"
            } else if ident(&body.region, 32) {
                body.region.as_str()
            } else {
                return Err(Fail::field("region", "invalid region"));
            };
            if !body.prefix.is_empty()
                && (body.prefix.len() > 128
                    || body.prefix.contains("..")
                    || body.prefix.contains('\\'))
            {
                return Err(Fail::field("prefix", "invalid prefix"));
            }
            json!({
                "endpoint": body.endpoint,
                "bucket": body.bucket,
                "region": region,
                "prefix": body.prefix,
            })
        }
        _ => return Err(ApiError::not_found().into()),
    };
    Ok(v.to_string())
}

/// The address of a build hook is its credential, so it is stored encrypted.
/// Sending back what was shown leaves it alone.
fn hook_config(state: &AppState, body: &Save, existing: Option<&deploy::Target>) -> Res<String> {
    let shown = |row: &&deploy::Target| {
        serde_json::from_str::<Value>(&row.config)
            .is_ok_and(|config| config["address"].is_string() && config["url"] == body.url)
    };
    if let Some(row) = existing.filter(shown) {
        return Ok(row.config.clone());
    }
    if address::is_shortened(&body.url) {
        return Err(Fail::field("url", "Enter the whole address"));
    }
    let url = ssrf::parse_url(&body.url, state.webhook_test_allow_loopback)
        .map_err(|_| Fail::field("url", "URL is not allowed"))?;
    let address = Address::seal(secret_of(state)?, Purpose::Deploy, "webhook", &url)
        .map_err(|_| ApiError::internal())?;
    Ok(json!({ "url": address.shown, "address": address.sealed }).to_string())
}

fn pack_secret(kind: &str, body: &Save) -> Res<Option<String>> {
    match kind {
        "cloudflare" | "netlify" => {
            if body.token.is_empty() {
                Ok(None)
            } else if token_ok(&body.token) {
                Ok(Some(body.token.clone()))
            } else {
                Err(Fail::field("token", "invalid token"))
            }
        }
        "s3" => {
            if body.access_key.is_empty() && body.secret_key.is_empty() {
                Ok(None)
            } else if token_ok(&body.access_key) && token_ok(&body.secret_key) {
                Ok(Some(
                    json!({
                        "accessKey": body.access_key,
                        "secretKey": body.secret_key
                    })
                    .to_string(),
                ))
            } else {
                Err(Fail::field("secretKey", "invalid credentials"))
            }
        }
        "webhook" => {
            if body.token.is_empty() {
                Ok(None)
            } else if token_ok(&body.token) {
                Ok(Some(body.token.clone()))
            } else {
                Err(Fail::field("token", "invalid token"))
            }
        }
        _ => Err(ApiError::not_found().into()),
    }
}

/// What the hint is taken from: of several credentials the token.
fn shown_of<'a>(kind: &str, plain: &'a str) -> std::borrow::Cow<'a, str> {
    let all: Option<Value> = (kind == "workers")
        .then(|| serde_json::from_str(plain).ok())
        .flatten();
    match all.as_ref().and_then(|all| all["token"].as_str()) {
        Some(token) => token.to_owned().into(),
        None => plain.into(),
    }
}

/// The token and the keys of the bucket are saved together, and each can be
/// replaced alone.
fn workers_secret(
    state: &AppState,
    body: &Save,
    existing: Option<&deploy::Target>,
) -> Res<Option<String>> {
    let sent = [
        ("token", &body.token),
        ("accessKey", &body.access_key),
        ("secretKey", &body.secret_key),
    ];
    let saved = existing.and_then(|row| adapters::open_secret(state, "workers", row).ok()?);
    let saved: Option<Value> = saved.and_then(|saved| serde_json::from_str(&saved).ok());
    let mut all = saved.unwrap_or(json!({}));
    for (name, value) in sent {
        if !value.is_empty() {
            if !token_ok(value) {
                return Err(Fail::field(name, "invalid credentials"));
            }
            all[name] = json!(value);
        }
    }
    if all["token"].is_null() {
        return Err(Fail::field("token", "credentials are required"));
    }
    if !body.bucket.is_empty() && (all["accessKey"].is_null() || all["secretKey"].is_null()) {
        let missing = "The bucket needs an access key and a secret key.";
        return Err(Fail::field("accessKey", missing));
    }
    let new = sent.iter().any(|(_, value)| !value.is_empty());
    Ok(new.then(|| all.to_string()))
}

/// The server that a saved credential is sent to, where somebody enters it.
/// Shown without its secret part, an address still says that.
fn server_in(kind: &str, config: &str) -> Option<url::Origin> {
    let config: Value = serde_json::from_str(config).ok()?;
    let address = match kind {
        "webhook" => &config["url"],
        "s3" => &config["endpoint"],
        _ => return None,
    };
    Some(url::Url::parse(address.as_str()?).ok()?.origin())
}

async fn put(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(kind): Path<String>,
    Wire(body): Wire<Save>,
) -> Res<Json<TargetOut>> {
    require_owner(&user)?;
    let kind = kind_of(&kind)?.to_owned();
    let mut existing = deploy::get(&state.pool, &kind).await?;
    let config = match kind.as_str() {
        "webhook" => hook_config(&state, &body, existing.as_ref())?,
        _ => config_json(&kind, &body, state.webhook_test_allow_loopback)?,
    };
    let fresh = match kind.as_str() {
        "workers" => workers_secret(&state, &body, existing.as_ref())?,
        _ => pack_secret(&kind, &body)?,
    };
    // A saved credential belongs to the server it was entered for. Without this,
    // another address would get it with the next deploy.
    if let Some(row) = &mut existing {
        let has_server = matches!(kind.as_str(), "webhook" | "s3");
        if has_server && server_in(&kind, &row.config) != server_in(&kind, &config) {
            (row.nonce, row.ciphertext, row.hint) = (None, None, None);
            if kind == "s3" && fresh.is_none() {
                let missing = "The bucket needs an access key and a secret key.";
                return Err(Fail::field("accessKey", missing));
            }
        }
    }
    if fresh.is_none()
        && kind != "webhook"
        && existing.as_ref().is_none_or(|r| r.ciphertext.is_none())
    {
        return Err(Fail::field("token", "credentials are required"));
    }
    let (nonce, ciphertext, hint) = if let Some(plain) = fresh {
        let server = secret_of(&state)?;
        if !crypto::secret_ok(&plain) {
            return Err(Fail::field("token", "invalid token"));
        }
        let mut sealed = crypto::seal(server, &kind, &plain).map_err(|_| ApiError::internal())?;
        (
            Some(sealed.nonce.to_vec()),
            Some(std::mem::take(&mut sealed.ciphertext)),
            Some(crypto::hint(shown_of(&kind, &plain).as_ref())),
        )
    } else {
        match existing {
            Some(row) => (row.nonce, row.ciphertext, row.hint),
            None => (None, None, None),
        }
    };
    deploy::upsert(
        &state.pool,
        Asked::By(&user.0),
        Upsert {
            kind: &kind,
            config: &config,
            nonce: nonce.as_deref(),
            ciphertext: ciphertext.as_deref(),
            hint: hint.as_deref(),
            auto_deploy: body.auto_deploy,
            actor: Some(&user.0.user_id),
            ip: None,
        },
    )
    .await?;
    state.deploys.forget(&kind);
    let row = deploy::get(&state.pool, &kind)
        .await?
        .ok_or_else(ApiError::internal)?;
    Ok(Json(out(&state, row)))
}

async fn delete(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(kind): Path<String>,
) -> Res<StatusCode> {
    require_owner(&user)?;
    let kind = kind_of(&kind)?;
    let (asked, actor) = (Asked::By(&user.0), Some(user.0.user_id.as_str()));
    if !deploy::delete(&state.pool, asked, kind, actor).await? {
        return Err(ApiError::not_found().into());
    }
    state.deploys.forget(kind);
    Ok(StatusCode::NO_CONTENT)
}

async fn deploy_now(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(kind): Path<String>,
) -> Res<StatusCode> {
    require_owner(&user)?;
    let kind = kind_of(&kind)?.to_owned();
    let (asked, actor) = (Asked::By(&user.0), Some(user.0.user_id.as_str()));
    if !deploy::start(&state.pool, asked, &kind, actor).await? {
        return Err(ApiError::not_found().into());
    }
    // Whoever asks for one may not trust what is there.
    state.deploys.forget(&kind);
    launch(&state, &kind);
    Ok(StatusCode::ACCEPTED)
}

async fn run_and_record(state: &AppState, kind: &str, progress: &Progress) {
    if let Err(error) = deploy::record_result(&state.pool, kind, "running", None).await {
        tracing::error!(%error, kind, "deploy status write failed");
    }
    let result = adapters::run(state, kind, progress).await;
    let (status, error) = match result {
        Ok(()) => ("success", None),
        Err(e) => {
            tracing::error!(kind, error = %e, "deploy failed");
            let msg = e.to_string();
            let mut end = msg.len().min(400);
            while end > 0 && !msg.is_char_boundary(end) {
                end -= 1;
            }
            ("failed", Some(msg[..end].to_owned()))
        }
    };
    let event = if error.is_none() {
        "deploy.success"
    } else {
        "deploy.failed"
    };
    let written = async {
        deploy::record_result(&state.pool, kind, status, error.as_deref()).await?;
        record(state, event, None, kind, error.as_deref()).await
    };
    if let Err(error) = written.await {
        tracing::error!(%error, kind, "deploy result write failed");
    }
}
