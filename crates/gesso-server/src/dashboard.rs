//! Signed-in dashboard. Team operations are separate, behind the owner guard.
use crate::auth::Part;
use crate::http::{wire::Res, ApiError, AppState, Turn};
use axum::{
    extract::{Query, State},
    routing::get,
    Json, Router,
};
use gesso_core::content::{Target, TargetKind};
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

async fn summary(State(state): State<AppState>, Part(reach): Part) -> Res<Json<Value>> {
    let (pages, items) = dashboard::summary(&state.pool, &reach).await?;
    let mut out = json!(pages);
    out["items"] = json!(items);
    Ok(Json(out))
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Filter {
    q: String,
    status: String,
    offset: u32,
}

async fn pages(
    State(state): State<AppState>,
    Part(reach): Part,
    _turn: Turn,
    Query(f): Query<Filter>,
) -> Res<Json<Value>> {
    let states = [
        "",
        "live",
        "draft",
        "published",
        "changed",
        "scheduled",
        "approved",
    ];
    if f.q.len() > 512 || !states.contains(&f.status.as_str()) {
        return Err(ApiError::bad_request("invalid page filter").into());
    }
    let rows = dashboard::pages(
        &state.pool,
        f.q.trim(),
        &f.status,
        i64::from(f.offset),
        &reach,
    )
    .await?;
    let more = rows.len() > 12;
    let mut pages = Vec::new();
    for p in rows.into_iter().take(12) {
        let live = crate::publish::live_link(&state, &Target::page(&p.id)).await?;
        pages.push(json!({
            "id":p.id,"name":p.name,"slug":p.slug,"updatedAt":p.updated,"standing":p.standing,"live":live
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

async fn activity(
    State(state): State<AppState>,
    Part(reach): Part,
    _turn: Turn,
    Query(f): Query<History>,
) -> Res<Json<Value>> {
    if let Some(id) = &f.page {
        gesso_core::content::validate_id(id).map_err(|_| ApiError::bad_request("invalid page"))?;
    }
    let found = dashboard::activity(
        &state.pool,
        f.page.as_deref(),
        f.before.unwrap_or(i64::MAX),
        &reach,
    )
    .await?;
    let events = found
        .entries
        .into_iter()
        .map(|entry| {
            let e = entry.event;
            json!({
                "id":e.id,"at":e.at,"action":e.action,"kind":e.kind,"page":e.page,
                "collectionId":e.collection,"title":e.title,"actor":e.actor,
                "count":entry.count,"open":e.open,"app":e.app,"suggestion":e.suggestion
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

/// A page or an item in the calendar, with where it stands.
async fn entry(conn: &mut sqlx::SqliteConnection, about: &dashboard::Entered) -> Res<Value> {
    let kind = match about.kind.as_str() {
        "item" => TargetKind::Item,
        _ => TargetKind::Page,
    };
    let id = about.id.clone();
    let standing = gesso_db::standing::of(conn, &Target { kind, id }).await?;
    Ok(json!({
        "kind": about.kind, "id": about.id, "collectionId": about.collection_id,
        "title": about.title, "standing": standing
    }))
}

async fn calendar(
    State(state): State<AppState>,
    Part(reach): Part,
    _turn: Turn,
    Query(window): Query<CalendarWindow>,
) -> Res<Json<Value>> {
    if !window.valid() {
        return Err(ApiError::bad_request("invalid calendar window").into());
    }

    let at = (window.site.as_str(), window.start, window.end);
    let due = dashboard::due(&state.pool, at.0, at.1, at.2, &reach).await?;
    let ending = dashboard::ending(&state.pool, at.0, at.1, at.2, &reach).await?;
    let mut online = dashboard::online(&state.pool, at.0, at.1, at.2, &reach).await?;
    let more = online.len() > dashboard::ONLINE;
    online.truncate(dashboard::ONLINE);
    let online: Vec<Value> = online
        .iter()
        .map(|one| json!({ "kind": one.about.kind, "id": one.about.id, "title": one.about.title, "at": one.at }))
        .collect();
    let (releases, wanted) = match reach.is_limited() {
        true => Default::default(),
        false => (
            dashboard::releases_due(&state.pool, at.0, at.1, at.2).await?,
            dashboard::releases_wanted(&state.pool, at.0).await?,
        ),
    };
    let waiting = dashboard::in_review(&state.pool, at.0, &reach).await?;
    let approved = dashboard::ready(&state.pool, at.0, &reach).await?;
    let mut conn = state
        .pool
        .acquire()
        .await
        .map_err(gesso_db::DbError::from)?;
    let mut days = [Vec::new(), Vec::new()];
    for (out, all) in days.iter_mut().zip([&due, &ending]) {
        for due in all {
            let mut one = entry(&mut conn, &due.about).await?;
            one["at"] = due.due_at.into();
            one["status"] = json!(due.status);
            out.push(one);
        }
    }
    // What head office changes for many belongs to all of the site.
    let many = match reach.is_limited() {
        true => Vec::new(),
        false => {
            let mut all = crate::locations::planned_in(&mut conn, at.0, (at.1, at.2)).await?;
            let network = crate::brand::planned_in(&mut conn, at.0, (at.1, at.2)).await?;
            all.extend(network);
            all.sort_by_key(|one| one["at"].as_i64());
            all
        }
    };
    let [starts, ends] = days;
    let mut approvals = Vec::with_capacity(waiting.len());
    for one in &waiting {
        let mut out = entry(&mut conn, &one.about).await?;
        if let Some(day) = &one.due_on {
            out["dueOn"] = json!(day);
        }
        approvals.push(out);
    }
    let mut ready = Vec::with_capacity(approved.len());
    for about in &approved {
        ready.push(entry(&mut conn, about).await?);
    }
    Ok(Json(json!({
        "schedules": starts, "ends": ends, "releases": releases, "approvals": approvals,
        "ready": ready, "many": many, "online": online, "moreOnline": more, "wanted": wanted,
    })))
}

#[derive(Deserialize)]
struct Period {
    days: u32,
}

async fn analytics(
    State(state): State<AppState>,
    _turn: Turn,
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
        FROM audit_log a JOIN pages p ON a.subject=p.id AND p.page_kind <> 'part'
        WHERE p.site_id=? AND a.at>=? AND a.at<? AND a.event IN ('page.create','change_keep','page.publish')
        GROUP BY 1 ORDER BY 1 DESC")
        .bind(&site).bind(first*day).bind((today+1)*day).fetch_all(&state.pool).await.map_err(gesso_db::DbError::from)?;
    Ok(Json(json!({"rows":rows})))
}
