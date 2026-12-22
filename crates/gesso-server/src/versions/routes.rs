//! List/record/transition changes and list/save/restore named page versions.

use crate::auth::AuthUser;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use gesso_core::changes::{ChangeSource, ChangeStatus, Patch, MAX_OPS};
use gesso_core::content::{validate_id, MAX_NAME_LEN};
use gesso_core::roles::Permission;
use gesso_db::changes::{self, Change, ChangeSummary, NewChange};
use gesso_db::pages;
use gesso_db::versions::{self, NewNamed};
use serde::{Deserialize, Serialize};
use std::str::FromStr;

const BODY_LIMIT: usize = 64 * 1024;

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/sites/{site_id}/pages/{page_id}/changes",
            get(list_changes).post(record_change),
        )
        .route(
            "/sites/{site_id}/pages/{page_id}/changes/{change_id}/keep",
            post(keep_change),
        )
        .route(
            "/sites/{site_id}/pages/{page_id}/changes/{change_id}/undo",
            post(undo_change),
        )
        .route(
            "/sites/{site_id}/pages/{page_id}/versions",
            get(list_versions).post(save_version),
        )
        .route(
            "/sites/{site_id}/pages/{page_id}/versions/{version_id}",
            get(preview_version).delete(delete_version),
        )
        .route(
            "/sites/{site_id}/pages/{page_id}/versions/{version_id}/restore",
            post(restore_version),
        )
}

fn check_id(id: &str) -> Res<()> {
    validate_id(id).map_err(|_| Fail::from(ApiError::bad_request("invalid id")))
}

async fn require_page(
    pool: &sqlx::SqlitePool,
    site_id: &str,
    page_id: &str,
) -> Res<gesso_core::content::Page> {
    check_id(site_id)?;
    check_id(page_id)?;
    let page = pages::get(pool, page_id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    if page.site_id != site_id {
        return Err(ApiError::not_found().into());
    }
    Ok(page)
}

#[derive(Deserialize)]
struct ListQuery {
    after: Option<String>,
    limit: Option<i64>,
}

fn page_limit(raw: Option<i64>) -> i64 {
    match raw {
        Some(n) if n > 0 => n.min(200),
        _ => 50,
    }
}

#[derive(Serialize)]
struct ChangeOut {
    id: String,
    page_id: String,
    site_id: String,
    source: &'static str,
    status: &'static str,
    patch: Patch,
    inverse: Patch,
    created_by: Option<String>,
    created_at: i64,
    updated_at: i64,
}

#[derive(Serialize)]
struct ChangeSummaryOut {
    id: String,
    page_id: String,
    site_id: String,
    source: &'static str,
    status: &'static str,
    created_by: Option<String>,
    created_at: i64,
    updated_at: i64,
}

#[derive(Serialize)]
struct ChangesBody {
    changes: Vec<ChangeSummaryOut>,
    next_after: Option<String>,
}

#[derive(Serialize)]
struct VersionOut {
    id: String,
    page_id: String,
    site_id: String,
    name: String,
    created_by: Option<String>,
    created_at: i64,
}

#[derive(Serialize)]
struct VersionsBody {
    versions: Vec<VersionOut>,
}

fn change_out(c: Change) -> ChangeOut {
    ChangeOut {
        id: c.id,
        page_id: c.page_id,
        site_id: c.site_id,
        source: c.source.as_str(),
        status: c.status.as_str(),
        patch: c.patch,
        inverse: c.inverse,
        created_by: c.created_by,
        created_at: c.created_at,
        updated_at: c.updated_at,
    }
}

fn summary_out(c: ChangeSummary) -> ChangeSummaryOut {
    ChangeSummaryOut {
        id: c.id,
        page_id: c.page_id,
        site_id: c.site_id,
        source: c.source.as_str(),
        status: c.status.as_str(),
        created_by: c.created_by,
        created_at: c.created_at,
        updated_at: c.updated_at,
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RecordChange {
    source: Option<String>,
    patch: Patch,
    #[serde(default)]
    keep: bool,
}

impl WireBody for RecordChange {
    const MAX_BYTES: usize = BODY_LIMIT;
    fn validate(&self) -> Res<()> {
        if let Some(source) = &self.source {
            ChangeSource::from_str(source).map_err(|_| Fail::field("source", "invalid source"))?;
        }
        if self.patch.is_empty() || self.patch.len() > MAX_OPS {
            return Err(ApiError::unprocessable("invalid patch").into());
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}

impl WireBody for Empty {
    const MAX_BYTES: usize = 64;
    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SaveVersion {
    name: String,
}

impl WireBody for SaveVersion {
    const MAX_BYTES: usize = 4 * 1024;
    fn validate(&self) -> Res<()> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err(Fail::field("name", "required"));
        }
        if name.len() > MAX_NAME_LEN {
            return Err(Fail::field("name", "too long"));
        }
        Ok(())
    }
}

async fn list_changes(
    State(state): State<AppState>,
    Path((site_id, page_id)): Path<(String, String)>,
    Query(q): Query<ListQuery>,
) -> Res<Json<ChangesBody>> {
    require_page(&state.pool, &site_id, &page_id).await?;
    if let Some(after) = &q.after {
        check_id(after)?;
    }
    let limit = page_limit(q.limit);
    let listed = changes::list(&state.pool, &site_id, &page_id, q.after.as_deref(), limit).await?;
    let next_after = if listed.len() as i64 >= limit {
        listed.last().map(|c| c.id.clone())
    } else {
        None
    };
    Ok(Json(ChangesBody {
        changes: listed.into_iter().map(summary_out).collect(),
        next_after,
    }))
}

async fn record_change(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path((site_id, page_id)): Path<(String, String)>,
    Wire(body): Wire<RecordChange>,
) -> Res<(StatusCode, Json<ChangeOut>)> {
    require_page(&state.pool, &site_id, &page_id).await?;
    let source = match body.source.as_deref() {
        Some(s) => {
            ChangeSource::from_str(s).map_err(|_| Fail::field("source", "invalid source"))?
        }
        None => ChangeSource::User,
    };
    let ip = ip.to_string();
    let change = changes::record(
        &state.pool,
        NewChange {
            site_id: &site_id,
            page_id: &page_id,
            source,
            patch: body.patch,
            created_by: Some(&user.user_id),
            ip: Some(&ip),
            keep: body.keep,
        },
    )
    .await?;
    Ok((StatusCode::CREATED, Json(change_out(change))))
}

async fn keep_change(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path((site_id, page_id, change_id)): Path<(String, String, String)>,
    Wire(_): Wire<Empty>,
) -> Res<Json<ChangeOut>> {
    check_id(&change_id)?;
    require_page(&state.pool, &site_id, &page_id).await?;
    let ip = ip.to_string();
    let change = changes::transition(
        &state.pool,
        &site_id,
        &page_id,
        &change_id,
        ChangeStatus::Kept,
        Some(&user.user_id),
        Some(&ip),
    )
    .await?;
    crate::webhooks::emit(
        &state,
        crate::webhooks::Event::ContentUpdated {
            kind: "page".into(),
            id: page_id,
            collection_id: None,
            site_id: Some(site_id),
        },
    );
    Ok(Json(change_out(change)))
}

async fn undo_change(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path((site_id, page_id, change_id)): Path<(String, String, String)>,
    Wire(_): Wire<Empty>,
) -> Res<Json<ChangeOut>> {
    check_id(&change_id)?;
    require_page(&state.pool, &site_id, &page_id).await?;
    let ip = ip.to_string();
    let change = changes::transition(
        &state.pool,
        &site_id,
        &page_id,
        &change_id,
        ChangeStatus::Undone,
        Some(&user.user_id),
        Some(&ip),
    )
    .await?;
    crate::webhooks::emit(
        &state,
        crate::webhooks::Event::ContentUpdated {
            kind: "page".into(),
            id: page_id,
            collection_id: None,
            site_id: Some(site_id),
        },
    );
    Ok(Json(change_out(change)))
}

async fn list_versions(
    State(state): State<AppState>,
    Path((site_id, page_id)): Path<(String, String)>,
    Query(q): Query<ListQuery>,
) -> Res<Json<VersionsBody>> {
    require_page(&state.pool, &site_id, &page_id).await?;
    let listed = versions::list_page(&state.pool, &site_id, &page_id, page_limit(q.limit)).await?;
    Ok(Json(VersionsBody {
        versions: listed
            .into_iter()
            .map(|v| VersionOut {
                id: v.id,
                page_id: v.target_id,
                site_id: v.site_id,
                name: v.name,
                created_by: v.author_id,
                created_at: v.created_at,
            })
            .collect(),
    }))
}

async fn save_version(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path((site_id, page_id)): Path<(String, String)>,
    Wire(body): Wire<SaveVersion>,
) -> Res<(StatusCode, Json<VersionOut>)> {
    require_page(&state.pool, &site_id, &page_id).await?;
    let ip = ip.to_string();
    let saved = versions::save_named(
        &state.pool,
        NewNamed {
            site_id: &site_id,
            page_id: &page_id,
            name: &body.name,
            author_id: Some(&user.user_id),
            ip: Some(&ip),
        },
    )
    .await?;
    Ok((
        StatusCode::CREATED,
        Json(VersionOut {
            id: saved.id,
            page_id: saved.target_id,
            site_id: saved.site_id,
            name: saved.name,
            created_by: saved.author_id,
            created_at: saved.created_at,
        }),
    ))
}

async fn preview_version(
    State(state): State<AppState>,
    Path((site_id, page_id, version_id)): Path<(String, String, String)>,
) -> Res<Json<crate::import::EditorPage>> {
    check_id(&version_id)?;
    let page = require_page(&state.pool, &site_id, &page_id).await?;
    let preview = versions::preview_page(&state.pool, page, &version_id).await?;
    Ok(Json(crate::import::to_editor(&preview)))
}

async fn restore_version(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path((site_id, page_id, version_id)): Path<(String, String, String)>,
    Wire(_): Wire<Empty>,
) -> Res<Json<crate::import::EditorPage>> {
    check_id(&version_id)?;
    require_page(&state.pool, &site_id, &page_id).await?;
    let ip = ip.to_string();
    let page = versions::restore_page(
        &state.pool,
        &site_id,
        &page_id,
        &version_id,
        Some(&user.user_id),
        Some(&ip),
    )
    .await?;
    crate::webhooks::emit(
        &state,
        crate::webhooks::Event::ContentUpdated {
            kind: "page".into(),
            id: page_id,
            collection_id: None,
            site_id: Some(site_id),
        },
    );
    Ok(Json(crate::import::to_editor(&page)))
}

async fn delete_version(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path((site_id, page_id, version_id)): Path<(String, String, String)>,
) -> Res<StatusCode> {
    if !user.role.can(Permission::Delete) {
        return Err(ApiError::forbidden("not allowed").into());
    }
    check_id(&version_id)?;
    require_page(&state.pool, &site_id, &page_id).await?;
    let ip = ip.to_string();
    versions::delete_for_page(
        &state.pool,
        &site_id,
        &page_id,
        &version_id,
        Some(&user.user_id),
        Some(&ip),
    )
    .await?;
    Ok(StatusCode::OK)
}
