//! Sending one page draft for review, and deciding it.

use crate::auth::AuthUser;
use crate::http::wire::{Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use crate::notify::{self, About, Kind, Notice, To};
use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Extension, Json, Router};
use gesso_core::{content::validate_id, roles::Permission};
use gesso_db::{approvals, pages, DbError};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::SqliteConnection;

/// Steps shown with a page.
const HISTORY: i64 = 20;

pub(super) fn routes() -> Router<AppState> {
    Router::new().route("/pages/{id}/approval", get(read).post(change))
}

#[derive(sqlx::FromRow)]
struct Approval {
    status: String,
    submitter_id: Option<String>,
    submitted_by: Option<String>,
    reviewed_by: Option<String>,
    note: String,
}

#[derive(Serialize)]
struct Step {
    action: String,
    by: Option<String>,
    note: String,
    at: i64,
    /// Whether this step was about the draft as it is now.
    current: bool,
}

#[derive(Serialize)]
struct ApprovalView {
    status: String,
    revision: String,
    note: String,
    submitted_by: Option<String>,
    reviewed_by: Option<String>,
    #[serde(skip)]
    submitter_id: Option<String>,
    #[serde(skip)]
    site: String,
    #[serde(skip)]
    title: String,
    /// The site asks for approval, whether or not this page was sent for it.
    required: bool,
    can_submit: bool,
    can_approve: bool,
    /// Why this person cannot approve it: `submitted` or `edited`.
    conflict: Option<&'static str>,
    can_request_changes: bool,
    can_withdraw: bool,
    /// This person may publish without the approval, with a reason.
    can_bypass: bool,
    history: Vec<Step>,
}

async fn view(conn: &mut SqliteConnection, id: &str, user: &AuthUser) -> Res<ApprovalView> {
    let page = pages::get_in(conn, id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let row: Option<Approval> = sqlx::query_as(
        "SELECT a.status, a.submitted_by AS submitter_id,
          coalesce(submitter.display_name, submitter.name) AS submitted_by,
          coalesce(reviewer.display_name, reviewer.name) AS reviewed_by, a.note
         FROM page_approvals a
         LEFT JOIN users submitter ON submitter.id = a.submitted_by
         LEFT JOIN users reviewer ON reviewer.id = a.reviewed_by
         WHERE a.page_id = ?",
    )
    .bind(id)
    .fetch_optional(&mut *conn)
    .await
    .map_err(DbError::from)?;
    let enrolled = row.is_some();
    let row = row.unwrap_or_else(|| Approval {
        status: "unenrolled".into(),
        submitter_id: None,
        submitted_by: None,
        reviewed_by: None,
        note: String::new(),
    });
    let me = user.0.user_id.as_str();
    let revision = approvals::revision(&page);
    let in_review = row.status == "in_review" && user.can(Permission::Approve);
    let conflict = if !in_review {
        None
    } else if row.submitter_id.as_deref().is_none_or(|id| id == me) {
        Some("submitted")
    } else if approvals::edited_by(conn, id, me).await? {
        Some("edited")
    } else {
        None
    };
    let reads_notes = user.can(Permission::Comment);
    let history = if reads_notes {
        approvals::history(conn, id, HISTORY).await?
    } else {
        Vec::new()
    };
    Ok(ApprovalView {
        required: approvals::required(conn, &page.site_id).await?,
        can_submit: user.can(Permission::Edit)
            && matches!(
                row.status.as_str(),
                "unenrolled" | "draft" | "changes_requested"
            ),
        can_approve: in_review && conflict.is_none(),
        conflict,
        // Sending it back is not a decision in one's own favour.
        can_request_changes: in_review && conflict != Some("submitted"),
        can_withdraw: enrolled && user.can(Permission::BypassApproval),
        can_bypass: user.can(Permission::BypassApproval),
        status: row.status,
        submitted_by: row.submitted_by,
        reviewed_by: row.reviewed_by,
        note: if reads_notes { row.note } else { String::new() },
        submitter_id: row.submitter_id,
        history: history
            .into_iter()
            .map(|step| Step {
                current: step.revision == revision,
                action: step.action,
                by: step.actor_name,
                note: step.note,
                at: step.at,
            })
            .collect(),
        revision,
        site: page.site_id,
        title: page.title,
    })
}

async fn read(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    Path(id): Path<String>,
) -> Res<Json<ApprovalView>> {
    let Extension(user) = user.ok_or_else(ApiError::unauthorized)?;
    validate_id(&id).map_err(|_| ApiError::not_found())?;
    let mut tx = state.pool.begin().await.map_err(DbError::from)?;
    let result = view(&mut tx, &id, &user).await?;
    tx.commit().await.map_err(DbError::from)?;
    Ok(Json(result))
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    Submit,
    Approve,
    RequestChanges,
    Withdraw,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    action: Action,
    revision: String,
    #[serde(default)]
    note: String,
}

impl WireBody for Change {
    const MAX_BYTES: usize = 24 * 1024;

    fn validate(&self) -> Res<()> {
        let note = self.note.trim();
        if note.chars().count() > 2000 {
            return Err(
                ApiError::unprocessable("Review notes can contain up to 2000 characters.").into(),
            );
        }
        if matches!(self.action, Action::RequestChanges) && note.is_empty() {
            return Err(
                ApiError::unprocessable("Enter a note explaining the requested changes.").into(),
            );
        }
        Ok(())
    }
}

/// Permission first, then the state of the review.
fn check_allowed(user: &AuthUser, action: &Action, current: &ApprovalView) -> Res<()> {
    let (permission, possible) = match action {
        Action::Submit => (Permission::Edit, current.can_submit),
        Action::Approve => (Permission::Approve, current.can_approve),
        Action::RequestChanges => (Permission::Approve, current.can_request_changes),
        Action::Withdraw if !user.can(Permission::BypassApproval) => {
            return Err(
                ApiError::forbidden("Only an owner can withdraw approval enrollment.").into(),
            )
        }
        Action::Withdraw => (Permission::BypassApproval, current.can_withdraw),
    };
    user.require(permission)?;
    if possible {
        return Ok(());
    }
    Err(match (action, current.conflict) {
        (Action::Approve, Some("edited")) => ApiError::forbidden(
            "You changed this draft since it was last approved. Someone else must review it.",
        ),
        (Action::Approve | Action::RequestChanges, Some(_)) => {
            ApiError::forbidden("A different editor must review this submission.")
        }
        _ => ApiError::conflict("This action is unavailable for the current approval status."),
    }
    .into())
}

async fn change(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
    Wire(input): Wire<Change>,
) -> Res<Json<ApprovalView>> {
    validate_id(&id).map_err(|_| ApiError::not_found())?;
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    let current = view(&mut tx, &id, &user).await?;
    check_allowed(&user, &input.action, &current)?;
    if input.revision != current.revision {
        return Err(
            ApiError::conflict("Draft changed. Reload before updating the approval.").into(),
        );
    }
    let actor = user.0.user_id.as_str();
    let note = input.note.trim();
    let (step, event, hook, kind) = match input.action {
        Action::Submit => (
            "submitted",
            "page.approval.submit",
            "review.submitted",
            Kind::ReviewSubmitted,
        ),
        Action::Approve => (
            "approved",
            "page.approval.approve",
            "review.approved",
            Kind::ReviewApproved,
        ),
        Action::RequestChanges => (
            "changes_requested",
            "page.approval.request_changes",
            "review.changes_requested",
            Kind::ChangesRequested,
        ),
        Action::Withdraw => (
            "withdrawn",
            "page.approval.withdraw",
            "review.withdrawn",
            Kind::ReviewWithdrawn,
        ),
    };
    match input.action {
        Action::Submit => {
            sqlx::query(
                "INSERT INTO page_approvals (page_id, status, revision, submitted_by, note)
                 VALUES (?, 'in_review', ?, ?, ?)
                 ON CONFLICT(page_id) DO UPDATE SET status = 'in_review', revision = excluded.revision,
                    submitted_by = excluded.submitted_by, reviewed_by = NULL, note = excluded.note",
            )
            .bind(&id)
            .bind(&input.revision)
            .bind(actor)
            .bind(note)
            .execute(&mut *tx)
            .await
            .map_err(DbError::from)?;
            sqlx::query(
                "UPDATE page_schedules SET status = 'stale', reason = 'the draft was sent for review'
                 WHERE page_id = ? AND status = 'pending'",
            )
            .bind(&id)
            .execute(&mut *tx)
            .await
            .map_err(DbError::from)?;
        }
        Action::Approve | Action::RequestChanges => {
            let updated = sqlx::query(
                "UPDATE page_approvals SET status = ?, reviewed_by = ?, note = ?
                 WHERE page_id = ? AND revision = ?",
            )
            .bind(step)
            .bind(actor)
            .bind(note)
            .bind(&id)
            .bind(&input.revision)
            .execute(&mut *tx)
            .await
            .map_err(DbError::from)?;
            if updated.rows_affected() == 0 {
                return Err(
                    ApiError::conflict("Draft changed. Submit it for review again.").into(),
                );
            }
            if matches!(input.action, Action::Approve) {
                approvals::settle(&mut tx, &id).await?;
            }
        }
        Action::Withdraw => {
            sqlx::query("DELETE FROM page_approvals WHERE page_id = ?")
                .bind(&id)
                .execute(&mut *tx)
                .await
                .map_err(DbError::from)?;
        }
    }
    approvals::log_step(&mut tx, &id, step, actor, note, &input.revision).await?;
    gesso_db::audit::record(
        &mut *tx,
        event,
        Some(actor),
        Some(&id),
        Some(&ip.to_string()),
        None,
    )
    .await?;
    let by = notify::name_of(&mut tx, actor).await?;
    crate::webhooks::queue_in(
        &mut tx,
        &crate::webhooks::Event::Named {
            name: hook,
            data: json!({
                "type": "page", "pageId": id, "siteId": current.site, "title": current.title,
                "by": by, "note": note,
            }),
        },
    )
    .await?;
    let notice = Notice {
        kind,
        site: &current.site,
        title: &current.title,
        about: About::Page {
            id: &id,
            thread: None,
        },
        actor: Some(actor),
        detail: "",
        quote: note,
    };
    if matches!(input.action, Action::Submit) {
        let to = To::Holding(Permission::Approve, &[]);
        notify::send(&mut tx, &state, &notice, to).await?;
    } else if let Some(submitter) = current.submitter_id.clone() {
        notify::send(&mut tx, &state, &notice, To::People(&[submitter])).await?;
    }
    let result = view(&mut tx, &id, &user).await?;
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    Ok(Json(result))
}
