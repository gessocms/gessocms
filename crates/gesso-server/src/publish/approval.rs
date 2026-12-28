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
use gesso_db::approvals::{Decided, Reviewer};
use gesso_db::standing::Pending;
use gesso_db::targets::Doc;
use gesso_db::{approvals, own_roles, DbError};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::SqliteConnection;
use std::collections::BTreeSet;

/// Steps shown with a draft.
const HISTORY: i64 = 20;
/// Names shown of those who can approve it.
const NAMES: usize = 5;
/// Most people that somebody can choose from.
const MOST: i64 = 200;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/pages/{id}/approval", get(read).post(change))
        .route("/items/{id}/approval", get(read).post(change))
        .route("/items/{id}/approved", get(approved))
        .route("/items/{id}/looked", get(looked))
}

#[derive(sqlx::FromRow)]
struct Approval {
    status: String,
    submitter_id: Option<String>,
    submitted_by: Option<String>,
    reviewed_by: Option<String>,
    note: String,
    due_on: Option<String>,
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
pub(super) struct ApprovalView {
    pub(super) status: String,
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
    pub(super) can_submit: bool,
    pub(super) can_approve: bool,
    /// Why this person cannot approve it: `submitted` or `edited`.
    pub(super) conflict: Option<&'static str>,
    pub(super) can_request_changes: bool,
    can_withdraw: bool,
    /// This person may publish without the approval, with a reason.
    can_bypass: bool,
    /// Who else can approve it, once it changed after somebody had looked at it.
    reviewers: Vec<String>,
    /// Whom somebody asked. Nobody means everybody who may approve.
    asked: Vec<Reviewer>,
    /// The day the review is needed by, on the calendar of the site.
    due_on: Option<String>,
    /// Whom this person can ask.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    can_ask: Vec<Reviewer>,
    history: Vec<Step>,
    /// Where the draft leads that the live version does not. Only for whoever
    /// decides about it.
    #[serde(skip_serializing_if = "Option::is_none")]
    outside: Option<Vec<Outside>>,
}

pub(super) async fn view(
    conn: &mut SqliteConnection,
    target: &Target,
    user: &AuthUser,
) -> Res<ApprovalView> {
    let (doc, about) = Facts::draft(conn, target).await?;
    let row: Option<Approval> = sqlx::query_as(
        "SELECT a.status, a.submitted_by AS submitter_id,
          coalesce(submitter.display_name, submitter.name) AS submitted_by,
          coalesce(reviewer.display_name, reviewer.name) AS reviewed_by, a.note, a.due_on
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
        due_on: None,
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
    let can_submit = user.can(Permission::Edit)
        && matches!(
            row.status.as_str(),
            "unenrolled" | "draft" | "changes_requested"
        );
    let could = if row.status == "draft" || can_submit {
        reviewers(conn, target, me).await?
    } else {
        Vec::new()
    };
    Ok(ApprovalView {
        reviewers: match row.status.as_str() {
            "draft" => could.iter().take(NAMES).map(|p| p.name.clone()).collect(),
            _ => Vec::new(),
        },
        asked: approvals::asked_in(conn, &target.id).await?,
        due_on: row.due_on,
        can_ask: if can_submit { could } else { Vec::new() },
        required: approvals::required(conn, &about.site).await?,
        can_submit,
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

/// The others who may approve the draft: whoever changed it may not.
async fn reviewers(
    conn: &mut SqliteConnection,
    target: &Target,
    me: &str,
) -> Result<Vec<Reviewer>, DbError> {
    let about = own_roles::About::Target(target);
    let approve = own_roles::holding_in(conn, Some(Permission::Approve), about).await?;
    Ok(sqlx::query_as(
        "SELECT id, coalesce(display_name, name) AS name FROM users
         WHERE id IN (SELECT value FROM json_each(?1)) AND id <> ?2
           AND id NOT IN (SELECT user_id FROM draft_editors WHERE target_id = ?3)
         ORDER BY 2, id LIMIT ?4",
    )
    .bind(json!(approve).to_string())
    .bind(me)
    .bind(&target.id)
    .bind(MOST)
    .fetch_all(conn)
    .await?)
}

/// What an item said when it was approved last, or `null`. For a page this is
/// part of its comparison.
async fn approved(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    Subject(target): Subject,
) -> Res<Json<Value>> {
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let then = approvals::approved_in(&mut conn, &target).await?;
    Ok(Json(item_then(then, &user.user_id)))
}

/// The same for what a reviewer saw who asked for changes.
async fn looked(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    Subject(target): Subject,
) -> Res<Json<Value>> {
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let then = approvals::looked_in(&mut conn, &target).await?;
    Ok(Json(item_then(then, &user.user_id)))
}

fn item_then(then: Option<Decided>, me: &str) -> Value {
    let Some(then) = then else { return Value::Null };
    let Doc::Item { item, .. } = &then.doc else {
        return Value::Null;
    };
    let side = json!({ "slug": item.slug, "data": item.data, "seo": item.seo });
    signed(side, &then, me)
}

/// Who decided about a version, when, and what they asked for.
pub(crate) fn signed(mut side: Value, then: &Decided, me: &str) -> Value {
    let by = then.by.as_ref();
    side["by"] = json!(by.map(|(_, name)| name));
    side["you"] = json!(by.is_some_and(|(id, _)| id == me));
    side["note"] = json!(then.note);
    side["at"] = json!(then.at);
    side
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Action {
    Submit,
    Approve,
    RequestChanges,
    Withdraw,
}

#[derive(Deserialize)]
struct Change {
    action: Action,
    revision: String,
    #[serde(default)]
    note: String,
    #[serde(flatten)]
    ask: Ask,
}

/// Whom somebody asks for a review, and by when.
#[derive(Debug, Default, Clone, Deserialize)]
pub(crate) struct Ask {
    /// Ids of people. Nobody means everybody who may approve.
    #[serde(default)]
    pub reviewers: Vec<String>,
    /// A day as `2031-05-01`.
    #[serde(default)]
    pub due_on: Option<String>,
}

impl Ask {
    pub(crate) fn validate(&self) -> Res<()> {
        if self.reviewers.len() > 50 {
            return Err(Fail::field("reviewers", "Choose at most 50 people."));
        }
        if self.due_on.as_deref().is_some_and(|day| !is_day(day)) {
            return Err(Fail::field("due_on", "Choose a day."));
        }
        Ok(())
    }

    /// Remember who was asked. Refuses people who could not approve it: `could`
    /// has those who can.
    pub(crate) async fn keep_in(
        &self,
        conn: &mut SqliteConnection,
        about: &str,
        could: &[Reviewer],
    ) -> Res<()> {
        let can = |id: &String| could.iter().any(|person| person.id == *id);
        if !self.reviewers.iter().all(can) {
            return Err(Fail::field(
                "reviewers",
                "Somebody you chose cannot approve this. Whoever worked on it cannot.",
            ));
        }
        Ok(approvals::ask_in(conn, about, &self.reviewers).await?)
    }

    /// Who is told of it.
    pub(crate) fn to(&self) -> To<'_> {
        match self.reviewers.is_empty() {
            true => To::Holding(Permission::Approve, &[]),
            false => To::People(&self.reviewers),
        }
    }

    /// What a message says about the day.
    pub(crate) fn detail(&self) -> String {
        let day = self.due_on.as_deref();
        day.map_or_else(String::new, |day| {
            format!("It is needed by {}.", notify::readable_day(day))
        })
    }
}

fn is_day(text: &str) -> bool {
    gesso_core::content::value::is_date(text)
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
        self.ask.validate()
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
    let step = One {
        action: input.action,
        revision: Some(&input.revision),
        note: input.note.trim(),
        ask: Some(&input.ask),
    };
    step_in(&mut tx, &state, (&user, &ip.to_string()), &target, &step).await?;
    let result = view(&mut tx, &target, &user).await?;
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    Ok(Json(result))
}

/// What whoever may publish reads below the news that something is approved.
const READY: &str = "It is not online yet. It is ready to publish.";

/// Something was approved. Whoever sent it hears that, and so does everybody
/// who may publish it, with the words that it waits for them.
pub(super) async fn tell_ready(
    conn: &mut SqliteConnection,
    state: &AppState,
    notice: Notice<'_>,
    submitter: &[String],
) -> Result<(), DbError> {
    let plain = To::Lacking(Permission::Publish, submitter);
    notify::send(conn, state, &notice, plain).await?;
    let ready = Notice {
        detail: READY,
        ..notice
    };
    notify::send(conn, state, &ready, To::Holding(Permission::Publish, &[])).await
}

/// One step of the review of one draft.
pub(super) struct One<'a> {
    pub action: Action,
    /// The draft that is on the screen. Without it, the caller has made sure of
    /// that.
    pub revision: Option<&'a str>,
    pub note: &'a str,
    /// `None` for a draft in a release: that tells the people itself.
    pub ask: Option<&'a Ask>,
}

pub(super) async fn step_in(
    conn: &mut SqliteConnection,
    state: &AppState,
    (user, ip): (&AuthUser, &str),
    target: &Target,
    input: &One<'_>,
) -> Res<()> {
    let current = view(conn, target, user).await?;
    let writer = gesso_db::revisions::head_in(conn, target).await?.name;
    check_allowed(user, &input.action, &current, writer.as_deref())?;
    let revision = current.revision.as_str();
    if input.revision.is_some_and(|seen| seen != revision) {
        return Err(
            ApiError::conflict("Draft changed. Reload before updating the approval.").into(),
        );
    }
    let actor = user.0.user_id.as_str();
    let note = input.note;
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
                "INSERT INTO approvals (target_kind, target_id, status, revision, submitted_by, note, due_on)
                 VALUES (?, ?, 'in_review', ?, ?, ?, ?)
                 ON CONFLICT(target_id) DO UPDATE SET status = 'in_review', revision = excluded.revision,
                    submitted_by = excluded.submitted_by, reviewed_by = NULL, note = excluded.note,
                    due_on = excluded.due_on",
            )
            .bind(target.kind.as_str())
            .bind(&target.id)
            .bind(revision)
            .bind(actor)
            .bind(note)
            .bind(input.ask.and_then(|ask| ask.due_on.as_deref()))
            .execute(&mut *conn)
            .await
            .map_err(DbError::from)?;
            let nobody = Ask::default();
            let ask = input.ask.unwrap_or(&nobody);
            ask.keep_in(conn, &target.id, &current.can_ask).await?;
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
            .bind(revision)
            .execute(&mut *conn)
            .await
            .map_err(DbError::from)?;
            if updated.rows_affected() == 0 {
                return Err(
                    ApiError::conflict("Draft changed. Submit it for review again.").into(),
                );
            }
            let agreed = matches!(input.action, Action::Approve);
            gesso_db::schedules::agree_in(conn, target, agreed).await?;
            if agreed {
                approvals::settle(conn, target).await?;
                approvals::remember_in(conn, target, actor).await?;
            } else {
                approvals::look_in(conn, target, actor, note).await?;
            }
        }
        Action::Withdraw => {
            sqlx::query("DELETE FROM approvals WHERE target_id = ?")
                .bind(&target.id)
                .execute(&mut *conn)
                .await
                .map_err(DbError::from)?;
        }
    }
    approvals::log_step(conn, target, step, actor, note, revision).await?;
    gesso_db::audit::record(
        &mut *conn,
        &target.event(event),
        Some(actor),
        Some(&target.id),
        Some(ip),
        None,
    )
    .await?;
    let by = notify::name_of(conn, actor).await?;
    crate::webhooks::queue_in(
        conn,
        &crate::webhooks::Event::Named {
            name: hook,
            data: current.about.data_with(json!({ "by": by, "note": note })),
        },
    )
    .await?;
    let Some(ask) = input.ask else { return Ok(()) };
    let detail = match input.action {
        Action::Submit => ask.detail(),
        _ => String::new(),
    };
    let notice = Notice {
        kind,
        site: &current.about.site,
        title: &current.about.title,
        about: About::Draft {
            target,
            thread: None,
        },
        actor: Some(actor),
        detail: &detail,
        quote: note,
    };
    if matches!(input.action, Action::Submit) {
        notify::send(conn, state, &notice, ask.to()).await?;
    } else {
        let submitter: Vec<String> = current.submitter_id.into_iter().collect();
        // Approved is not online yet, unless somebody has planned it.
        let standing = gesso_db::standing::of(conn, target).await?;
        let planned = standing.is_some_and(|now| now.pending == Pending::Planned);
        if matches!(input.action, Action::Approve) && !planned {
            tell_ready(conn, state, notice, &submitter).await?;
        } else {
            notify::send(conn, state, &notice, To::People(&submitter)).await?;
        }
    }
    Ok(())
}
