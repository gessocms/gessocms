//! Signed-in dashboard. Team operations are separate, behind the owner guard.
use crate::http::{wire::Res, ApiError, AppState};
use axum::{
    extract::{Query, State},
    routing::get,
    Json, Router,
};
use gesso_db::dashboard;
use serde::Deserialize;
use serde_json::{json, Value};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/dashboard/summary", get(summary))
        .route("/dashboard/pages", get(pages))
        .route("/dashboard/activity", get(activity))
}

async fn summary(State(state): State<AppState>) -> Res<Json<Value>> {
    let (draft, published, changed) = dashboard::summary(&state.pool).await?;
    Ok(Json(json!({
        "draft":draft, "published":published, "changed":changed, "total":draft+published+changed
    })))
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Filter {
    q: String,
    status: String,
    offset: u32,
}

async fn pages(State(state): State<AppState>, Query(f): Query<Filter>) -> Res<Json<Value>> {
    if f.q.len() > 512 || !matches!(f.status.as_str(), "" | "draft" | "published" | "changed") {
        return Err(ApiError::bad_request("invalid page filter").into());
    }
    let rows = dashboard::pages(&state.pool, f.q.trim(), &f.status, i64::from(f.offset)).await?;
    let more = rows.len() > 12;
    let pages = rows
        .into_iter()
        .take(12)
        .map(|p| {
            json!({
                "id":p.id,"name":p.name,"slug":p.slug,"updatedAt":p.updated,"status":p.state
            })
        })
        .collect::<Vec<_>>();
    Ok(Json(json!({"pages":pages,"more":more})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct History {
    page: Option<String>,
    before: Option<i64>,
}

async fn activity(State(state): State<AppState>, Query(f): Query<History>) -> Res<Json<Value>> {
    if let Some(id) = &f.page {
        gesso_core::content::validate_id(id).map_err(|_| ApiError::bad_request("invalid page"))?;
    }
    let rows =
        dashboard::activity(&state.pool, f.page.as_deref(), f.before.unwrap_or(i64::MAX)).await?;
    let more = rows.len() > 30;
    let events = rows
        .into_iter()
        .take(30)
        .map(|e| {
            json!({
                "id":e.id,"at":e.at,"action":e.action,"page":e.page,"title":e.title,"actor":e.actor
            })
        })
        .collect::<Vec<_>>();
    Ok(Json(json!({"events":events,"more":more})))
}
