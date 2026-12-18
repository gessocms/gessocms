use super::require_writer;
use crate::auth::AuthUser;
use crate::http::wire::{Res, Wire, WireBody};
use crate::http::{ApiError, AppState};
use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Extension, Json, Router};
use gesso_core::{content::validate_id, roles::Role};
use gesso_db::{pages, DbError};
use serde::{Deserialize, Serialize};
use sqlx::SqliteConnection;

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
struct ApprovalView {
    status: String,
    revision: String,
    note: String,
    submitted_by: Option<String>,
    reviewed_by: Option<String>,
    #[serde(skip)]
    submitter_id: Option<String>,
    can_submit: bool,
    can_approve: bool,
    can_request_changes: bool,
    can_withdraw: bool,
}

async fn view(conn: &mut SqliteConnection, id: &str, user: &AuthUser) -> Res<ApprovalView> {
    let page = pages::get_in(conn, id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let row: Option<Approval> = sqlx::query_as(
        "SELECT a.status, a.submitted_by AS submitter_id, submitter.name AS submitted_by,
          reviewer.name AS reviewed_by, a.note
         FROM page_approvals a
         LEFT JOIN users submitter ON submitter.id = a.submitted_by
         LEFT JOIN users reviewer ON reviewer.id = a.reviewed_by
         WHERE a.page_id = ?",
    )
    .bind(id)
    .fetch_optional(conn)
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
    let writer = user.0.role.can_edit();
    let can_review = writer
        && row.status == "in_review"
        && row
            .submitter_id
            .as_deref()
            .is_some_and(|id| id != user.0.user_id);
    Ok(ApprovalView {
        can_submit: writer
            && matches!(
                row.status.as_str(),
                "unenrolled" | "draft" | "changes_requested"
            ),
        can_approve: can_review,
        can_request_changes: can_review,
        can_withdraw: enrolled && user.0.role == Role::Owner,
        status: row.status,
        revision: crate::seo::revision(&page),
        submitted_by: row.submitted_by,
        reviewed_by: row.reviewed_by,
        note: if writer { row.note } else { String::new() },
        submitter_id: row.submitter_id,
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

async fn change(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    Path(id): Path<String>,
    Wire(input): Wire<Change>,
) -> Res<Json<ApprovalView>> {
    let user = require_writer(user)?;
    validate_id(&id).map_err(|_| ApiError::not_found())?;
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    let current = view(&mut tx, &id, &user).await?;
    if input.revision != current.revision {
        return Err(
            ApiError::conflict("Draft changed. Reload before updating the approval.").into(),
        );
    }
    let actor = &user.0.user_id;
    let note = input.note.trim();
    let (event, notification_kind) = match input.action {
        Action::Submit if current.can_submit => {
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
            sqlx::query("UPDATE page_schedules SET status = 'stale' WHERE page_id = ? AND status = 'pending'")
                .bind(&id)
                .execute(&mut *tx)
                .await
                .map_err(DbError::from)?;
            ("page.approval.submit", "review_submitted")
        }
        Action::Approve | Action::RequestChanges if current.can_approve => {
            let (status, event, notification_kind) = match input.action {
                Action::Approve => ("approved", "page.approval.approve", "review_approved"),
                _ => (
                    "changes_requested",
                    "page.approval.request_changes",
                    "changes_requested",
                ),
            };
            let updated = sqlx::query(
                "UPDATE page_approvals SET status = ?, reviewed_by = ?, note = ?
                 WHERE page_id = ? AND revision = ?",
            )
            .bind(status)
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
            (event, notification_kind)
        }
        Action::Withdraw if current.can_withdraw => {
            sqlx::query("DELETE FROM page_approvals WHERE page_id = ?")
                .bind(&id)
                .execute(&mut *tx)
                .await
                .map_err(DbError::from)?;
            ("page.approval.withdraw", "review_withdrawn")
        }
        Action::Approve | Action::RequestChanges if current.status == "in_review" => {
            return Err(
                ApiError::forbidden("A different editor must review this submission.").into(),
            );
        }
        Action::Withdraw if user.0.role != Role::Owner => {
            return Err(
                ApiError::forbidden("Only an owner can withdraw approval enrollment.").into(),
            );
        }
        _ => {
            return Err(ApiError::conflict(
                "This action is unavailable for the current approval status.",
            )
            .into())
        }
    };
    gesso_db::audit::record(&mut *tx, event, Some(actor), Some(&id), None, None).await?;
    if matches!(input.action, Action::Submit) {
        crate::collaboration::notify(&mut tx, &id, actor, notification_kind, None, None).await?;
    } else if let Some(recipient) = current.submitter_id.as_deref() {
        crate::collaboration::notify(
            &mut tx,
            &id,
            actor,
            notification_kind,
            None,
            Some(recipient),
        )
        .await?;
    }
    let result = view(&mut tx, &id, &user).await?;
    tx.commit().await.map_err(DbError::from)?;
    Ok(Json(result))
}
