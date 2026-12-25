//! Pages saved to start others from. `POST /pages` takes the id of one.

use super::editor_routes::{check_id, require_site};
use super::schema::check_name;
use crate::auth::AuthUser;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get};
use axum::{Extension, Json, Router};
use gesso_core::names;
use gesso_core::roles::Permission;
use gesso_db::page_templates::{self, PageTemplate};
use gesso_db::{audit, pages, DbError};
use serde::Deserialize;
use serde_json::{json, Value};

pub(super) fn router() -> Router<AppState> {
    Router::new()
        .route("/sites/{site_id}/page-templates", get(list).post(save))
        .route("/sites/{site_id}/page-templates/{id}", delete(remove))
}

async fn list(State(state): State<AppState>, Path(site): Path<String>) -> Res<Json<Value>> {
    require_site(&state.pool, &site).await?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let all = page_templates::list_in(&mut conn, &site).await?;
    Ok(Json(json!({ "templates": all })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Save {
    page: String,
    name: String,
}

impl WireBody for Save {
    const MAX_BYTES: usize = 1024;
    fn validate(&self) -> Res<()> {
        check_id(&self.page)?;
        check_name(&self.name)
    }
}

/// Save the draft of a page as it is now.
async fn save(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(site): Path<String>,
    Wire(body): Wire<Save>,
) -> Res<(StatusCode, Json<PageTemplate>)> {
    user.require(Permission::Design)?;
    check_id(&site)?;
    let mut tx = user.begin(&state.pool).await?;
    let page = pages::get_in_site(&mut tx, &site, &body.page).await?;
    let page = page
        .filter(|page| page.has_address())
        .ok_or_else(ApiError::not_found)?;
    let who = &user.0.user_id;
    let name = names::clean(&body.name).ok_or_else(|| Fail::field("name", "required"))?;
    let made = page_templates::save_in(&mut tx, &page, &name, who).await?;
    note(&mut tx, "template.save", who, &ip.to_string(), &made.id).await?;
    tx.commit().await.map_err(DbError::from)?;
    Ok((StatusCode::CREATED, Json(made)))
}

async fn remove(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path((site, id)): Path<(String, String)>,
) -> Res<StatusCode> {
    user.require(Permission::Design)?;
    check_id(&site)?;
    let mut tx = user.begin(&state.pool).await?;
    page_templates::delete_in(&mut tx, &site, &id).await?;
    let who = &user.0.user_id;
    note(&mut tx, "template.delete", who, &ip.to_string(), &id).await?;
    tx.commit().await.map_err(DbError::from)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn note(
    conn: &mut sqlx::SqliteConnection,
    event: &str,
    who: &str,
    ip: &str,
    of: &str,
) -> Result<(), DbError> {
    audit::record(conn, event, Some(who), Some(of), Some(ip), None).await
}
