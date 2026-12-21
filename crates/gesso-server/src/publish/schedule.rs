use super::{audit, is_publishable_slug, require_writer};
use crate::auth::AuthUser;
use crate::http::wire::{Res, Wire, WireBody};
use crate::http::{ApiError, AppState};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Extension, Json, Router};
use gesso_core::content::validate_id;
use gesso_db::{pages, schedules, DbError};
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::Duration;

pub(super) fn routes() -> Router<AppState> {
    Router::new().route("/pages/{id}/schedule", get(read).post(set).delete(cancel))
}

async fn read(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    Path(id): Path<String>,
) -> Res<Json<Value>> {
    let _user = user.ok_or_else(ApiError::unauthorized)?;
    validate_id(&id).map_err(|_| ApiError::not_found())?;
    let schedule = schedules::status(&state.pool, &id).await?;
    Ok(Json(match schedule {
        Some((publish_at, status)) => json!({ "publish_at": publish_at, "status": status }),
        None => Value::Null,
    }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetSchedule {
    revision: String,
    publish_at: String,
}

impl WireBody for SetSchedule {
    const MAX_BYTES: usize = 1024;

    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

async fn set(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    Path(id): Path<String>,
    Wire(input): Wire<SetSchedule>,
) -> Res<Json<Value>> {
    let user = require_writer(user)?;
    validate_id(&id).map_err(|_| ApiError::not_found())?;
    let publish_at = match input.publish_at.len() {
        20 if input.publish_at.ends_with('Z') => {
            format!("{}.000Z", input.publish_at.trim_end_matches('Z'))
        }
        24 => input.publish_at,
        _ => return Err(ApiError::unprocessable("enter a valid UTC publish time").into()),
    };
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    // The canonical round-trip rejects malformed dates and explicit offsets.
    let due_at: Option<i64> = sqlx::query_scalar(
        "SELECT CASE WHEN strftime('%Y-%m-%dT%H:%M:%fZ', ?1, '+0 seconds') = ?1
         THEN unixepoch(?1) * 1000 + CAST(substr(?1, 21, 3) AS INTEGER) END",
    )
    .bind(&publish_at)
    .fetch_one(&mut *tx)
    .await
    .map_err(DbError::from)?;
    let due_at = due_at
        .filter(|due_at| *due_at > gesso_db::now_ms())
        .ok_or_else(|| ApiError::unprocessable("enter a valid future UTC publish time"))?;
    let page = pages::get_in(&mut tx, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    if crate::seo::revision(&page) != input.revision {
        return Err(ApiError::conflict("Draft changed. Reload before scheduling.").into());
    }
    if !is_publishable_slug(&page.slug) {
        return Err(ApiError::unprocessable("this slug cannot be published").into());
    }
    schedules::set_in(&mut tx, &id, &user.0.user_id, &publish_at, due_at).await?;
    tx.commit().await.map_err(DbError::from)?;
    audit(&state, "page.schedule", &user, &id).await;
    Ok(Json(
        json!({ "publish_at": publish_at, "status": "pending" }),
    ))
}

async fn cancel(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    Path(id): Path<String>,
) -> Res<StatusCode> {
    let user = require_writer(user)?;
    validate_id(&id).map_err(|_| ApiError::not_found())?;
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    pages::get_in(&mut tx, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    schedules::cancel_in(&mut tx, &id).await?;
    tx.commit().await.map_err(DbError::from)?;
    audit(&state, "page.schedule.cancel", &user, &id).await;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn run(state: AppState) {
    let mut ticks = tokio::time::interval(Duration::from_secs(1));
    ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        ticks.tick().await;
        if let Err(error) = fire_due(&state, gesso_db::now_ms()).await {
            tracing::error!(%error, "scheduled publishing failed");
        }
    }
}

/// Publish due schedules and emit `page.published` for each success.
pub(crate) async fn fire_due(state: &AppState, now: i64) -> Result<(), DbError> {
    let pages = schedules::run_due(&state.pool, now).await?;
    let any = !pages.is_empty();
    for page in pages {
        crate::webhooks::emit(
            state,
            crate::webhooks::Event::PagePublished {
                page_id: page.id,
                site_id: page.site_id,
                slug: page.slug,
                title: page.title,
            },
        );
    }
    if any {
        let exported = super::export_managed(state).await;
        if exported == "ok" {
            crate::deploy::auto_deploy(state);
        }
    }
    Ok(())
}
