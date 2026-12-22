use super::{approval_for, is_publishable_slug, require_publisher};
use crate::auth::AuthUser;
use crate::http::wire::{Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use crate::notify::{self, About, Kind, Notice, To};
use crate::policy::Bypass;
use crate::webhooks::Event;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Extension, Json, Router};
use gesso_core::content::validate_id;
use gesso_db::published::Approval;
use gesso_db::schedules::Outcome;
use gesso_db::{approvals, audit, pages, schedules, DbError};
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
    let reason = schedules::reason(&state.pool, &id).await?;
    Ok(Json(match schedule {
        Some((publish_at, status)) => {
            json!({ "publish_at": publish_at, "status": status, "reason": reason })
        }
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
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path(id): Path<String>,
    Wire(input): Wire<SetSchedule>,
) -> Res<Json<Value>> {
    let user = require_publisher(user)?;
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
    if approvals::revision(&page) != input.revision {
        return Err(ApiError::conflict("Draft changed. Reload before scheduling.").into());
    }
    if !is_publishable_slug(&page.slug) {
        return Err(ApiError::unprocessable("this slug cannot be published").into());
    }
    let (actor, ip) = (user.0.user_id.as_str(), ip.to_string());
    let approval = approval_for(&mut tx, &user, &bypass, &id, "page.schedule").await?;
    let replaced = schedules::cancel_in(&mut tx, &id).await?;
    match approval {
        Approval::Required => schedules::set_in(&mut tx, &id, actor, &publish_at, due_at).await?,
        Approval::Bypassed => {
            schedules::set_bypassed_in(&mut tx, &id, actor, &publish_at, due_at).await?;
        }
    }
    // Moving your own schedule is not a cancellation.
    if replaced
        .as_ref()
        .is_some_and(|old| old.actor.as_deref() != Some(actor))
    {
        let why = format!("It is now set for {}.", notify::readable(&publish_at));
        let page = (id.as_str(), page.site_id.as_str(), page.title.as_str());
        notify::schedule_cancelled(&mut tx, &state, page, replaced, (actor, Some(&ip)), &why)
            .await?;
    }
    audit::record(
        &mut *tx,
        "page.schedule",
        Some(actor),
        Some(&id),
        Some(&ip),
        Some(&publish_at),
    )
    .await?;
    crate::webhooks::queue_in(
        &mut tx,
        &Event::Named {
            name: "schedule.created",
            data: json!({
                "pageId": id, "siteId": page.site_id, "title": page.title,
                "publishAt": publish_at,
            }),
        },
    )
    .await?;
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    Ok(Json(
        json!({ "publish_at": publish_at, "status": "pending" }),
    ))
}

async fn cancel(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
) -> Res<StatusCode> {
    let user = require_publisher(user)?;
    validate_id(&id).map_err(|_| ApiError::not_found())?;
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    let page = pages::get_in(&mut tx, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let schedule = schedules::cancel_in(&mut tx, &id).await?;
    notify::schedule_cancelled(
        &mut tx,
        &state,
        (&id, &page.site_id, &page.title),
        schedule,
        (&user.0.user_id, Some(&ip.to_string())),
        "",
    )
    .await?;
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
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

/// Publish what is due, then pass on every outcome that nobody heard about:
/// those of this run, of an edit that made a schedule stale, and of a run that
/// was cut short.
pub(crate) async fn fire_due(state: &AppState, now: i64) -> Result<(), DbError> {
    let ran = schedules::run_due(&state.pool, now).await;
    let mut published = false;
    for outcome in schedules::unreported(&state.pool).await? {
        published |= outcome.status == "published";
        report(state, &outcome).await?;
    }
    if published {
        super::export_and_deploy(state).await;
    }
    ran
}

async fn report(state: &AppState, outcome: &Outcome) -> Result<(), DbError> {
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    if !schedules::mark_reported(&mut tx, outcome).await? {
        return Ok(());
    }
    let (page, site, title) = (&outcome.page_id, &outcome.site_id, &outcome.title);
    let when = notify::readable(&outcome.publish_at);
    let mut cause = None;
    let (kind, event, detail) = if outcome.status == "published" {
        let event = Event::PagePublished {
            page_id: page.clone(),
            site_id: site.clone(),
            slug: outcome.published_slug.clone().unwrap_or_default(),
            title: title.clone(),
        };
        let detail = format!("It was set for {when}.");
        (Kind::SchedulePublished, event, detail)
    } else {
        let stale = outcome.status == "stale";
        let (kind, name, record) = if stale {
            cause = approvals::last_editor(&mut tx, page).await?;
            (Kind::ScheduleStale, "schedule.stale", "page.schedule.stale")
        } else {
            let names = ("schedule.failed", "page.schedule.failed");
            (Kind::ScheduleFailed, names.0, names.1)
        };
        let reason = outcome.reason.as_deref().unwrap_or(if stale {
            "the draft changed after it was scheduled"
        } else {
            "the draft cannot be published"
        });
        audit::record(
            &mut *tx,
            record,
            cause.as_deref(),
            Some(page),
            None,
            Some(reason),
        )
        .await?;
        let data = json!({
            "pageId": page, "siteId": site, "title": title,
            "publishAt": outcome.publish_at, "reason": reason,
        });
        let detail = format!("It was set for {when}, but {reason}.");
        (kind, Event::Named { name, data }, detail)
    };
    crate::webhooks::queue_in(&mut tx, &event).await?;
    if let Some(owner) = &outcome.actor {
        // An edit of their own still ended the schedule, so tell them too.
        let actor = cause.as_deref().filter(|cause| cause != owner);
        let notice = Notice {
            kind,
            site,
            title,
            about: About::Page {
                id: page,
                thread: None,
            },
            actor,
            detail: &detail,
            quote: "",
        };
        notify::send(
            &mut tx,
            state,
            &notice,
            To::People(std::slice::from_ref(owner)),
        )
        .await?;
    }
    tx.commit().await?;
    crate::webhooks::wake(state);
    Ok(())
}
