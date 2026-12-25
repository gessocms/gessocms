//! Sending the draft of a page or an item for review, and deciding it.

use crate::auth::AuthUser;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use crate::notify::{self, About, Kind, Notice, To};
use crate::subject::{Facts, Subject};
use crate::suggest::outside::{self, Outside};
use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Extension, Json, Router};
use gesso_core::content::Target;
use gesso_core::roles::Permission;
use gesso_db::targets::Doc;
use gesso_db::{approvals, own_roles, DbError};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::SqliteConnection;
use std::collections::BTreeSet;

/// Steps shown with a draft.
const HISTORY: i64 = 20;
/// Names shown of those who can approve it.
const NAMES: i64 = 5;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/pages/{id}/approval", get(read).post(change))
        .route("/items/{id}/approval", get(read).post(change))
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
    about: Facts,
    /// The site asks for approval, whether or not this draft was sent for it.
    required: bool,
    can_submit: bool,
    can_approve: bool,
    /// Why this person cannot approve it: `submitted` or `edited`.
    conflict: Option<&'static str>,
    can_request_changes: bool,
    can_withdraw: bool,
    /// This person may publish without the approval, with a reason.
    can_bypass: bool,
    /// Who else can approve it, once it changed after somebody had looked at it.
    reviewers: Vec<String>,
    history: Vec<Step>,
    /// Where the draft leads that the live version does not. Only for whoever
    /// decides about it.
    #[serde(skip_serializing_if = "Option::is_none")]
    outside: Option<Vec<Outside>>,
}

async fn view(conn: &mut SqliteConnection, target: &Target, user: &AuthUser) -> Res<ApprovalView> {
    let (doc, about) = Facts::draft(conn, target).await?;
    let row: Option<Approval> = sqlx::query_as(
        "SELECT a.status, a.submitted_by AS submitter_id,
          coalesce(submitter.display_name, submitter.name) AS submitted_by,
          coalesce(reviewer.display_name, reviewer.name) AS reviewed_by, a.note
         FROM approvals a
         LEFT JOIN users submitter ON submitter.id = a.submitted_by
         LEFT JOIN users reviewer ON reviewer.id = a.reviewed_by
         WHERE a.target_id = ?",
    )
    .bind(&target.id)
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
    let revision = approvals::doc_revision(&doc);
    let in_review = row.status == "in_review" && user.can(Permission::Approve);
    let conflict = if !in_review {
        None
    } else if row.submitter_id.as_deref().is_none_or(|id| id == me) {
        Some("submitted")
    } else if approvals::edited_by(conn, target, me).await? {
        Some("edited")
    } else {
        None
    };
    let reads_notes = user.can(Permission::Comment);
    let history = if reads_notes {
        approvals::history(conn, target, HISTORY).await?
    } else {
        Vec::new()
    };
    let reviewers = if row.status == "draft" {
        reviewers(conn, target, me).await?
    } else {
        Vec::new()
    };
    Ok(ApprovalView {
        reviewers,
        required: approvals::required(conn, &about.site).await?,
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
        about,
        outside: None,
    })
}

/// New links, embeds and pictures of other sites in a draft.
async fn outside_in(
    state: &AppState,
    conn: &mut SqliteConnection,
    target: &Target,
) -> Res<Vec<Outside>> {
    let doc = Doc::get_in(conn, target).await?.ok_or(DbError::NotFound)?;
    let own = super::address_of_site(state, conn, doc.site_id()).await?;
    let of = |doc: &Doc| outside::of_node(&doc.node(), own.as_deref());
    let live = doc.live_in(conn).await?;
    let before = live.as_ref().map_or_else(BTreeSet::new, of);
    Ok(outside::new(&before, of(&doc)))
}

/// Names of the others who may approve the draft: whoever changed it may not.
async fn reviewers(
    conn: &mut SqliteConnection,
    target: &Target,
    me: &str,
) -> Result<Vec<String>, DbError> {
    let about = own_roles::About::Target(target);
    let approve = own_roles::holding_in(conn, Some(Permission::Approve), about).await?;
    Ok(sqlx::query_scalar(
        "SELECT coalesce(display_name, name) AS who FROM users
         WHERE id IN (SELECT value FROM json_each(?1)) AND id <> ?2
           AND id NOT IN (SELECT user_id FROM draft_editors WHERE target_id = ?3)
         ORDER BY who, id LIMIT ?4",
    )
    .bind(json!(approve).to_string())
    .bind(me)
    .bind(&target.id)
    .bind(NAMES)
    .fetch_all(conn)
    .await?)
}

async fn read(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    Subject(target): Subject,
) -> Res<Json<ApprovalView>> {
    let Extension(user) = user.ok_or_else(ApiError::unauthorized)?;
    let mut tx = state.pool.begin().await.map_err(DbError::from)?;
    let mut result = view(&mut tx, &target, &user).await?;
    if result.can_approve || result.can_request_changes {
        result.outside = Some(outside_in(&state, &mut tx, &target).await?);
    }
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
/// What has happened to a draft whose review somebody still had on screen.
fn moved_on(status: &str, writer: Option<&str>) -> String {
    match status {
        "draft" => {
            let who = writer.unwrap_or("Somebody");
            format!("{who} changed this after it was sent for a review. It has to be sent again.")
        }
        "in_review" => "This was sent for a review already.".into(),
        "changes_requested" => {
            "Somebody has already asked for changes. It has to be sent again after that.".into()
        }
        "approved" => "This is approved already.".into(),
        _ => "Nobody has sent this for a review.".into(),
    }
}

/// `writer` is who wrote in the draft last.
fn check_allowed(
    user: &AuthUser,
    action: &Action,
    current: &ApprovalView,
    writer: Option<&str>,
) -> Res<()> {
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
        _ => {
            let message = moved_on(&current.status, writer);
            let body = json!({ "error": "conflict", "message": message });
            return Err(Fail::Body(StatusCode::CONFLICT, Box::new(body)));
        }
    }
    .into())
}

async fn change(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Subject(target): Subject,
    Wire(input): Wire<Change>,
) -> Res<Json<ApprovalView>> {
    let mut tx = user.begin(&state.pool).await?;
    let current = view(&mut tx, &target, &user).await?;
    let writer = gesso_db::revisions::head_in(&mut tx, &target).await?.name;
    check_allowed(&user, &input.action, &current, writer.as_deref())?;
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
            "approval.submit",
            "review.submitted",
            Kind::ReviewSubmitted,
        ),
        Action::Approve => (
            "approved",
            "approval.approve",
            "review.approved",
            Kind::ReviewApproved,
        ),
        Action::RequestChanges => (
            "changes_requested",
            "approval.request_changes",
            "review.changes_requested",
            Kind::ChangesRequested,
        ),
        Action::Withdraw => (
            "withdrawn",
            "approval.withdraw",
            "review.withdrawn",
            Kind::ReviewWithdrawn,
        ),
    };
    match input.action {
        Action::Submit => {
            sqlx::query(
                "INSERT INTO approvals (target_kind, target_id, status, revision, submitted_by, note)
                 VALUES (?, ?, 'in_review', ?, ?, ?)
                 ON CONFLICT(target_id) DO UPDATE SET status = 'in_review', revision = excluded.revision,
                    submitted_by = excluded.submitted_by, reviewed_by = NULL, note = excluded.note",
            )
            .bind(target.kind.as_str())
            .bind(&target.id)
            .bind(&input.revision)
            .bind(actor)
            .bind(note)
            .execute(&mut *tx)
            .await
            .map_err(DbError::from)?;
        }
        Action::Approve | Action::RequestChanges => {
            let updated = sqlx::query(
                "UPDATE approvals SET status = ?, reviewed_by = ?, note = ?
                 WHERE target_id = ? AND revision = ?",
            )
            .bind(step)
            .bind(actor)
            .bind(note)
            .bind(&target.id)
            .bind(&input.revision)
            .execute(&mut *tx)
            .await
            .map_err(DbError::from)?;
            if updated.rows_affected() == 0 {
                return Err(
                    ApiError::conflict("Draft changed. Submit it for review again.").into(),
                );
            }
            let agreed = matches!(input.action, Action::Approve);
            gesso_db::schedules::agree_in(&mut tx, &target, agreed).await?;
            if agreed {
                approvals::settle(&mut tx, &target).await?;
            }
        }
        Action::Withdraw => {
            sqlx::query("DELETE FROM approvals WHERE target_id = ?")
                .bind(&target.id)
                .execute(&mut *tx)
                .await
                .map_err(DbError::from)?;
        }
    }
    approvals::log_step(&mut tx, &target, step, actor, note, &input.revision).await?;
    gesso_db::audit::record(
        &mut *tx,
        &target.event(event),
        Some(actor),
        Some(&target.id),
        Some(&ip.to_string()),
        None,
    )
    .await?;
    let by = notify::name_of(&mut tx, actor).await?;
    crate::webhooks::queue_in(
        &mut tx,
        &crate::webhooks::Event::Named {
            name: hook,
            data: current.about.data_with(json!({ "by": by, "note": note })),
        },
    )
    .await?;
    let notice = Notice {
        kind,
        site: &current.about.site,
        title: &current.about.title,
        about: About::Draft {
            target: &target,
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
    let result = view(&mut tx, &target, &user).await?;
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    Ok(Json(result))
}
