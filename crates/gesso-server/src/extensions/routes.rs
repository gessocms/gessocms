//! Editor REST for the first-party extensions catalog.

use crate::auth::AuthUser;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Extension, Json, Router};
use gesso_core::content::validate_id;
use gesso_core::roles;
use gesso_db::{extensions, sites};
use gesso_render::{catalog, manifest, merge_config, Category, Manifest, Permission};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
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

fn require_owner(user: &AuthUser) -> Res<()> {
    Ok(user.require(roles::Permission::ManageSettings)?)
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

fn to_out(m: &Manifest, row: Option<&extensions::SiteExtension>) -> ExtensionOut {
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
        can_configure: user.role.can(roles::Permission::ManageSettings),
    }))
}

fn db(err: gesso_db::DbError) -> Fail {
    match err {
        gesso_db::DbError::Conflict => ApiError::conflict("already installed").into(),
        other => other.into(),
    }
}

async fn install(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path((site_id, id)): Path<(String, String)>,
) -> Res<(StatusCode, Json<ExtensionOut>)> {
    require_owner(&user)?;
    require_site(&state.pool, &site_id).await?;
    let m = check_ext_id(&id)?;
    let config = match m.default_config.as_object() {
        Some(map) => map.clone(),
        None => Map::new(),
    };
    let row = extensions::install(&state.pool, &site_id, &m.id, &config)
        .await
        .map_err(db)?;
    audit(&state, "extension.install", &user, ip, &m.id).await;
    crate::publish::export_and_deploy(&state).await;
    Ok((StatusCode::CREATED, Json(to_out(m, Some(&row)))))
}

async fn uninstall(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path((site_id, id)): Path<(String, String)>,
) -> Res<StatusCode> {
    require_owner(&user)?;
    require_site(&state.pool, &site_id).await?;
    let m = check_ext_id(&id)?;
    extensions::uninstall(&state.pool, &site_id, &m.id).await?;
    audit(&state, "extension.uninstall", &user, ip, &m.id).await;
    crate::publish::export_and_deploy(&state).await;
    Ok(StatusCode::NO_CONTENT)
}

async fn enable(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path((site_id, id)): Path<(String, String)>,
) -> Res<Json<ExtensionOut>> {
    set_enabled(state, (user, ip), site_id, id, true).await
}

async fn disable(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path((site_id, id)): Path<(String, String)>,
) -> Res<Json<ExtensionOut>> {
    set_enabled(state, (user, ip), site_id, id, false).await
}

async fn set_enabled(
    state: AppState,
    (user, ip): (AuthUser, IpAddr),
    site_id: String,
    id: String,
    enabled: bool,
) -> Res<Json<ExtensionOut>> {
    require_owner(&user)?;
    require_site(&state.pool, &site_id).await?;
    let m = check_ext_id(&id)?;
    let row = extensions::set_enabled(&state.pool, &site_id, &m.id, enabled).await?;
    let event = if enabled {
        "extension.enable"
    } else {
        "extension.disable"
    };
    audit(&state, event, &user, ip, &m.id).await;
    crate::publish::export_and_deploy(&state).await;
    Ok(Json(to_out(m, Some(&row))))
}

async fn put_config(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path((site_id, id)): Path<(String, String)>,
    Wire(body): Wire<ConfigBody>,
) -> Res<Json<ExtensionOut>> {
    require_owner(&user)?;
    require_site(&state.pool, &site_id).await?;
    let m = check_ext_id(&id)?;
    let merged = merge_config(&m.config_schema, &m.default_config, &body.config)
        .map_err(|e| Fail::field(e.field, e.message))?;
    let config = match merged {
        Value::Object(map) => map,
        _ => Map::new(),
    };
    let row = extensions::set_config(&state.pool, &site_id, &m.id, &config).await?;
    audit(&state, "extension.config", &user, ip, &m.id).await;
    crate::publish::export_and_deploy(&state).await;
    Ok(Json(to_out(m, Some(&row))))
}

async fn audit(state: &AppState, event: &str, user: &AuthUser, ip: IpAddr, ext_id: &str) {
    if let Err(e) = gesso_db::audit::record(
        &state.pool,
        event,
        Some(&user.0.user_id),
        Some(ext_id),
        Some(&ip.to_string()),
        None,
    )
    .await
    {
        tracing::error!(error = %e, "audit");
    }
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
    Ok(gesso_render::ExtensionRuntime::load(pairs))
}
