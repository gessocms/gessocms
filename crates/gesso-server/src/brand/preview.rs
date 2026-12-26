//! A page as it will be at one location, before it is sent.

use super::need_on;
use super::office::NEED;
use crate::auth::AuthUser;
use crate::http::wire::Res;
use crate::http::{ApiError, AppState, Turn};
use axum::extract::{Path, State};
use axum::response::IntoResponse;
use axum::routing::get;
use axum::{Extension, Router};
use gesso_core::content::{Target, TargetKind};
use gesso_core::values::{self, Reads, Values};
use gesso_db::brand::office;
use gesso_db::{targets, DbError};

pub(super) fn router() -> Router<AppState> {
    Router::new().route(
        "/sites/{site_id}/brand/preview/{location}/{kind}/{id}",
        get(preview),
    )
}

async fn preview(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    _turn: Turn,
    Path((site, location, kind, id)): Path<(String, String, String, String)>,
) -> Res<impl IntoResponse> {
    user.require(NEED)?;
    let kind = match kind.as_str() {
        "page" => TargetKind::Page,
        "entry" => TargetKind::Item,
        _ => return Err(ApiError::not_found().into()),
    };
    let target = Target { kind, id };
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    need_on(&mut conn, &site).await?;
    let info = targets::info_in(&mut conn, &target).await?;
    if info.is_none_or(|info| info.site_id != site) {
        return Err(ApiError::not_found().into());
    }
    let office = office::get_in(&mut conn, &site).await?;
    let office = office.ok_or_else(ApiError::not_found)?;
    let location = office::location_in(&mut conn, &site, &location).await?;
    drop(conn);
    let name = location.name.clone();
    let mut values: Values = location.values(&office);
    // What is missing stands out here, where only head office reads it.
    for (key, value) in &mut values {
        if value.is_empty() {
            *value = format!("[{key}?]");
        }
    }
    let say = move |html: String| values::fill(&html, Reads::Html, &values).unwrap_or(html);
    crate::publish::preview_as(&state, &target, name, say).await
}
