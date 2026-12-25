//! Editor REST for the first-party extensions catalog.

use crate::auth::AuthUser;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use crate::policy::Bypass;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Extension, Json, Router};
use gesso_core::content::validate_id;
use gesso_core::roles;
use gesso_db::extensions::SiteExtension;
use gesso_db::{audit, extensions, sites, DbError};
use gesso_render::{catalog, manifest, merge_config, Category, Manifest, Permission};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::net::IpAddr;

const CONFIG_BODY: usize = 8 * 1024;
const ID_MAX: usize = 64;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/sites/{site_id}/extensions", get(list))
        .route("/sites/{site_id}/extensions/{id}/install", post(install))
        .route(
            "/sites/{site_id}/extensions/{id}/uninstall",
            post(uninstall),
        )
        .route("/sites/{site_id}/extensions/{id}/enable", post(enable))
        .route("/sites/{site_id}/extensions/{id}/disable", post(disable))
        .route("/sites/{site_id}/extensions/{id}/config", put(put_config))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CatalogBody {
    extensions: Vec<ExtensionOut>,
    integrations: Vec<IntegrationOut>,
    can_configure: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ExtensionOut {
    id: String,
    name: String,
    version: String,
    category: Category,
    summary: String,
    author: String,
    verified: bool,
    permissions: Vec<Permission>,
    config_schema: Value,
    default_config: Value,
    installed: bool,
    enabled: bool,
    config: Value,
}

#[derive(Serialize)]
struct IntegrationOut {
    id: &'static str,
    name: &'static str,
    summary: &'static str,
    path: &'static str,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfigBody {
    config: Value,
}

impl WireBody for ConfigBody {
    const MAX_BYTES: usize = CONFIG_BODY;
    fn validate(&self) -> Res<()> {
        if !self.config.is_object() {
            return Err(Fail::field("config", "must be an object"));
        }
        Ok(())
    }
}

fn check_site_id(id: &str) -> Res<()> {
    validate_id(id).map_err(|_| Fail::from(ApiError::bad_request("invalid id")))
}

async fn require_site(pool: &sqlx::SqlitePool, site_id: &str) -> Res<()> {
    check_site_id(site_id)?;
    match sites::get(pool, site_id).await? {
        Some(_) => Ok(()),
        None => Err(ApiError::not_found().into()),
    }
}

fn check_ext_id(id: &str) -> Res<&'static Manifest> {
    if id.is_empty()
        || id.len() > ID_MAX
        || !id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    {
        return Err(ApiError::not_found().into());
    }
    manifest(id).ok_or_else(|| ApiError::not_found().into())
}

fn integrations() -> Vec<IntegrationOut> {
    vec![
        IntegrationOut {
            id: "rest",
            name: "REST API",
            summary: "Read-only published pages and collections at /api/v1.",
            path: "/api/v1",
        },
        IntegrationOut {
            id: "graphql",
            name: "GraphQL",
            summary: "Query published content. Mutations and subscriptions are off.",
            path: "/graphql",
        },
    ]
}

fn to_out(m: &Manifest, row: Option<&SiteExtension>) -> ExtensionOut {
    let (installed, enabled, config) = match row {
        Some(r) => (true, r.enabled, Value::Object(r.config.clone())),
        None => (false, false, m.default_config.clone()),
    };
    ExtensionOut {
        id: m.id.clone(),
        name: m.name.clone(),
        version: m.version.clone(),
        category: m.category,
        summary: m.summary.clone(),
        author: m.author.clone(),
        verified: m.verified,
        permissions: m.permissions.clone(),
        config_schema: m.config_schema.clone(),
        default_config: m.default_config.clone(),
        installed,
        enabled,
        config,
    }
}

async fn list(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    Path(site_id): Path<String>,
) -> Res<Json<CatalogBody>> {
    require_site(&state.pool, &site_id).await?;
    let installed = extensions::list(&state.pool, &site_id).await?;
    let mut by_id = std::collections::HashMap::new();
    for row in &installed {
        by_id.insert(row.extension_id.as_str(), row);
    }
    let extensions = catalog()
        .iter()
        .map(|m| to_out(m, by_id.get(m.id.as_str()).copied()))
        .collect();
    Ok(Json(CatalogBody {
        extensions,
        integrations: integrations(),
        can_configure: user.access().can(roles::Permission::ManageSettings),
    }))
}

/// One change to a plugin, in one transaction. A plugin that is on is part of
/// every page, so changing it needs approval where the site asks for it.
struct Edit {
    state: AppState,
    user: AuthUser,
    ip: IpAddr,
    bypass: Bypass,
    site: String,
    plugin: &'static Manifest,
    tx: gesso_db::Tx,
}

impl Edit {
    async fn begin(
        state: AppState,
        user: AuthUser,
        ip: IpAddr,
        bypass: Bypass,
        (site, id): (String, String),
    ) -> Res<Self> {
        user.require(roles::Permission::ManageSettings)?;
        check_site_id(&site)?;
        let mut tx = user.begin(&state.pool).await?;
        sites::get_in(&mut tx, &site)
            .await?
            .ok_or_else(ApiError::not_found)?;
        Ok(Self {
            plugin: check_ext_id(&id)?,
            state,
            user,
            ip,
            bypass,
            site,
            tx,
        })
    }

    async fn installed(&mut self) -> Res<SiteExtension> {
        let row = extensions::get(&mut self.tx, &self.site, &self.plugin.id).await?;
        Ok(row.ok_or_else(ApiError::not_found)?)
    }

    /// Record `event` with what changed, and commit. `live` says whether visitors
    /// see it.
    async fn finish(mut self, event: &str, live: bool, changes: &str) -> Res<()> {
        let id = self.plugin.id.as_str();
        if live {
            self.bypass
                .live(&mut self.tx, &self.user, &self.site, id, event)
                .await?;
        }
        let detail = match changes {
            "" => self.plugin.name.clone(),
            changes => format!("{}: {changes}", self.plugin.name),
        };
        audit::record(
            &mut *self.tx,
            event,
            Some(&self.user.0.user_id),
            Some(id),
            Some(&self.ip.to_string()),
            Some(&detail),
        )
        .await?;
        let owed = crate::publish::owe_if(&self.state, live);
        self.tx.commit().await.map_err(DbError::from)?;
        owed.pay().await;
        Ok(())
    }
}

async fn install(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path(path): Path<(String, String)>,
) -> Res<(StatusCode, Json<ExtensionOut>)> {
    let mut edit = Edit::begin(state, user, ip, bypass, path).await?;
    let plugin = edit.plugin;
    let config = plugin
        .default_config
        .as_object()
        .cloned()
        .unwrap_or_default();
    let row = extensions::install(&mut edit.tx, &edit.site, &plugin.id, &config)
        .await
        .map_err(|err| match err {
            DbError::Conflict => ApiError::conflict("already installed"),
            err => err.into(),
        })?;
    edit.finish("extension.install", true, "").await?;
    Ok((StatusCode::CREATED, Json(to_out(plugin, Some(&row)))))
}

async fn uninstall(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path(path): Path<(String, String)>,
) -> Res<StatusCode> {
    let mut edit = Edit::begin(state, user, ip, bypass, path).await?;
    let live = edit.installed().await?.enabled;
    extensions::uninstall(&mut edit.tx, &edit.site, &edit.plugin.id).await?;
    edit.finish("extension.uninstall", live, "").await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn enable(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path(path): Path<(String, String)>,
) -> Res<Json<ExtensionOut>> {
    set_enabled(Edit::begin(state, user, ip, bypass, path).await?, true).await
}

async fn disable(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path(path): Path<(String, String)>,
) -> Res<Json<ExtensionOut>> {
    set_enabled(Edit::begin(state, user, ip, bypass, path).await?, false).await
}

async fn set_enabled(mut edit: Edit, enabled: bool) -> Res<Json<ExtensionOut>> {
    let plugin = edit.plugin;
    let mut row = edit.installed().await?;
    if row.enabled != enabled {
        row = extensions::set_enabled(&mut edit.tx, &edit.site, &plugin.id, enabled).await?;
        let event = if enabled {
            "extension.enable"
        } else {
            "extension.disable"
        };
        edit.finish(event, true, "").await?;
    }
    Ok(Json(to_out(plugin, Some(&row))))
}

/// The settings that differ, for the audit log.
fn config_changes(before: &Map<String, Value>, after: &Map<String, Value>) -> String {
    let text = |config: &Map<String, Value>, key: &str| match config.get(key) {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(value) => value.to_string(),
    };
    let keys: BTreeSet<&str> = before
        .keys()
        .chain(after.keys())
        .map(String::as_str)
        .collect();
    let changes = keys
        .into_iter()
        .map(|key| audit::changes(&[(key, &text(before, key), &text(after, key))]));
    let changes: Vec<String> = changes.filter(|change| !change.is_empty()).collect();
    changes.join("; ")
}

async fn put_config(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path(path): Path<(String, String)>,
    Wire(body): Wire<ConfigBody>,
) -> Res<Json<ExtensionOut>> {
    let mut edit = Edit::begin(state, user, ip, bypass, path).await?;
    let plugin = edit.plugin;
    let merged = merge_config(&plugin.config_schema, &plugin.default_config, &body.config)
        .map_err(|e| Fail::field(e.field, e.message))?;
    let config = match merged {
        Value::Object(map) => map,
        _ => Map::new(),
    };
    let mut row = edit.installed().await?;
    if row.config != config {
        let changes = config_changes(&row.config, &config);
        row = extensions::set_config(&mut edit.tx, &edit.site, &plugin.id, &config).await?;
        edit.finish("extension.config", row.enabled, &changes)
            .await?;
    }
    Ok(Json(to_out(plugin, Some(&row))))
}

/// Enabled extensions for publish. Invalid stored config falls back to defaults.
pub async fn runtime_for_site(
    pool: &sqlx::SqlitePool,
    site_id: &str,
) -> Result<gesso_render::ExtensionRuntime, gesso_db::DbError> {
    let rows = extensions::list(pool, site_id).await?;
    let owned: Vec<(String, Value)> = rows
        .into_iter()
        .filter(|r| r.enabled)
        .map(|r| (r.extension_id, Value::Object(r.config)))
        .collect();
    let pairs: Vec<(&str, &Value)> = owned.iter().map(|(id, cfg)| (id.as_str(), cfg)).collect();
    let mut runtime = gesso_render::ExtensionRuntime::load(pairs);
    let mut conn = pool.acquire().await.map_err(DbError::from)?;
    runtime.blocks = gesso_db::addons::blocks_in(&mut conn, site_id).await?;
    Ok(runtime)
}
