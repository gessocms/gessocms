//! Owner-configured static deploy adapters.

mod adapters;
mod client;
mod cloudflare;
pub(crate) mod crypto;
pub(crate) mod http;
mod netlify;
#[cfg(test)]
mod provider_tests;
mod s3;
#[cfg(test)]
mod tests;

use self::client::Progress;
use crate::auth::AuthUser;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState};
use crate::secretbox::Purpose;
use crate::webhooks::address::{self, Address};
use crate::webhooks::ssrf;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use gesso_core::roles::Permission;
use gesso_db::deploy::{self, Upsert};
use gesso_db::DbError;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::hash_map::Entry;
use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

const BODY: usize = 8 * 1024;

/// Whether visitors of this host get from an old address to the new one.
pub(crate) fn follows(kind: &str, old: &crate::publish::Old) -> bool {
    let most = match kind {
        "s3" => 0,
        "cloudflare" => cloudflare::MAX_REDIRECTS,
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
    /// When the next waiting one is due, 0 without any. Says without a look
    /// into the database that there is nothing to do.
    due: AtomicI64,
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

    /// Automatic deploys wait until `at`.
    pub(crate) fn wait_until(&self, at: i64) {
        self.due.store(at, Ordering::Relaxed);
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

/// Start the deploys that waited for a publish to stand, once their time has
/// come.
pub(crate) async fn fire_due(state: &AppState, now: i64) -> Result<(), DbError> {
    let due = state.deploys.due.load(Ordering::Relaxed);
    if due == 0 || due > now {
        return Ok(());
    }
    for kind in deploy::take_due(&state.pool, now).await? {
        launch(state, &kind);
    }
    // One that was asked for in the meantime may wait longer.
    let next = deploy::next_due(&state.pool).await?.unwrap_or(0);
    let _ = (state.deploys.due).compare_exchange(due, next, Ordering::Relaxed, Ordering::Relaxed);
    Ok(())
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
    match deploy::next_due(&state.pool).await {
        Ok(due) => state.deploys.wait_until(due.unwrap_or(0)),
        Err(error) => tracing::error!(%error, "could not read waiting deploys"),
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

async fn put(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(kind): Path<String>,
    Wire(body): Wire<Save>,
) -> Res<Json<TargetOut>> {
    require_owner(&user)?;
    let kind = kind_of(&kind)?.to_owned();
    let existing = deploy::get(&state.pool, &kind).await?;
    let config = match kind.as_str() {
        "webhook" => hook_config(&state, &body, existing.as_ref())?,
        _ => config_json(&kind, &body, state.webhook_test_allow_loopback)?,
    };
    let fresh = pack_secret(&kind, &body)?;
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
            Some(crypto::hint(&plain)),
        )
    } else {
        match existing {
            Some(row) => (row.nonce, row.ciphertext, row.hint),
            None => (None, None, None),
        }
    };
    deploy::upsert(
        &state.pool,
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
    if !deploy::delete(&state.pool, kind).await? {
        return Err(ApiError::not_found().into());
    }
    let actor = Some(user.0.user_id.as_str());
    record(&state, "deploy.delete", actor, kind, None).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn deploy_now(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(kind): Path<String>,
) -> Res<StatusCode> {
    require_owner(&user)?;
    let kind = kind_of(&kind)?.to_owned();
    if deploy::get(&state.pool, &kind).await?.is_none() {
        return Err(ApiError::not_found().into());
    }
    deploy::record_result(&state.pool, &kind, "running", None).await?;
    let actor = Some(user.0.user_id.as_str());
    record(&state, "deploy.run", actor, &kind, None).await?;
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
