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
        .route("/sites/{site_id}/analytics", get(analytics))
        .route("/dashboard/summary", get(summary))
        .route("/dashboard/pages", get(pages))
        .route("/dashboard/activity", get(activity))
        .route("/dashboard/calendar", get(calendar))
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
    let mut pages = Vec::new();
    for p in rows.into_iter().take(12) {
        let live = crate::publish::live_link(&state, &p.id).await?;
        pages.push(json!({
            "id":p.id,"name":p.name,"slug":p.slug,"updatedAt":p.updated,"status":p.state,"live":live
        }));
    }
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
    let found =
        dashboard::activity(&state.pool, f.page.as_deref(), f.before.unwrap_or(i64::MAX)).await?;
    let events = found
        .entries
        .into_iter()
        .map(|entry| {
            let e = entry.event;
            json!({
                "id":e.id,"at":e.at,"action":e.action,"page":e.page,"title":e.title,"actor":e.actor,
                "count":entry.count,"open":e.open
            })
        })
        .collect::<Vec<_>>();
    Ok(Json(
        json!({"events":events,"more":found.next.is_some(),"next":found.next}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CalendarWindow {
    site: String,
    start: i64,
    end: i64,
}

impl CalendarWindow {
    fn valid(&self) -> bool {
        gesso_core::content::validate_id(&self.site).is_ok()
            && (1..=32 * 86_400_000).contains(&self.end.saturating_sub(self.start))
    }
}

async fn calendar(
    State(state): State<AppState>,
    Query(window): Query<CalendarWindow>,
) -> Res<Json<Value>> {
    if !window.valid() {
        return Err(ApiError::bad_request("invalid calendar window").into());
    }

    let schedules: Vec<(String, String, i64, String)> = sqlx::query_as(
        "SELECT p.id, p.title, s.due_at, s.status
         FROM page_schedules s JOIN pages p ON p.id = s.page_id
         WHERE p.site_id = ? AND p.deleted_at IS NULL AND s.due_at >= ? AND s.due_at < ?
         ORDER BY s.due_at, p.id",
    )
    .bind(&window.site)
    .bind(window.start)
    .bind(window.end)
    .fetch_all(&state.pool)
    .await
    .map_err(gesso_db::DbError::from)?;

    let approvals: Vec<(String, String)> = sqlx::query_as(
        "SELECT p.id, p.title FROM page_approvals a JOIN pages p ON p.id = a.page_id
         WHERE p.site_id = ? AND p.deleted_at IS NULL AND a.status = 'in_review'
         ORDER BY p.title COLLATE NOCASE, p.id",
    )
    .bind(&window.site)
    .fetch_all(&state.pool)
    .await
    .map_err(gesso_db::DbError::from)?;

    let schedules: Vec<_> = schedules
        .into_iter()
        .map(
            |(id, title, at, status)| json!({"id": id, "title": title, "at": at, "status": status}),
        )
        .collect();
    let approvals: Vec<_> = approvals
        .into_iter()
        .map(|(id, title)| json!({"id": id, "title": title}))
        .collect();
    Ok(Json(
        json!({"schedules": schedules, "approvals": approvals}),
    ))
}

#[derive(Deserialize)]
struct Period {
    days: u32,
}

async fn analytics(
    State(state): State<AppState>,
    axum::extract::Path(site): axum::extract::Path<String>,
    Query(period): Query<Period>,
) -> Res<Json<Value>> {
    if !matches!(period.days, 7 | 30 | 90) {
        return Err(ApiError::bad_request("Invalid reporting period").into());
    }
    let day = 86_400_000;
    let today = gesso_db::now_ms() / day;
    let first = today + 1 - i64::from(period.days);
    let rows:Vec<(i64,i64,i64,i64)>=sqlx::query_as(
        "SELECT a.at / 86400000, count(*) FILTER (WHERE a.event='page.create'),
        coalesce(sum(a.edits) FILTER (WHERE a.event='change_keep'), 0), count(*) FILTER (WHERE a.event='page.publish')
        FROM audit_log a JOIN pages p ON a.subject=p.id
        WHERE p.site_id=? AND a.at>=? AND a.at<? AND a.event IN ('page.create','change_keep','page.publish')
        GROUP BY 1 ORDER BY 1 DESC")
        .bind(&site).bind(first*day).bind((today+1)*day).fetch_all(&state.pool).await.map_err(gesso_db::DbError::from)?;
    Ok(Json(json!({"rows":rows})))
}
