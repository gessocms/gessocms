//! The review of a release: one decision for everything in it. Each draft goes
//! through the same steps as if somebody had sent it alone, so its approval
//! holds for what was read and ends with the next edit.

use super::super::approval::{step_in, Action, Ask, One, READY};
use super::super::{named, Shown};
use super::go::{same, Seen};
use super::{open_one, reader, release_of, view, View};
use crate::auth::AuthUser;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use crate::notify::{self, About, Kind, Notice, To};
use crate::subject::Facts;
use axum::extract::{Path, State};
use axum::{Extension, Json};
use gesso_core::roles::Permission;
use gesso_db::approvals::{self, Reviewer};
use gesso_db::releases::{self, Entry, Release};
use gesso_db::{standing, DbError};
use serde::Deserialize;
use serde_json::json;
use sqlx::SqliteConnection;
use std::collections::BTreeSet;

#[derive(Deserialize)]
pub(super) struct Change {
    action: Action,
    #[serde(default)]
    note: String,
    /// What was on the screen.
    seen: Vec<Seen>,
    #[serde(flatten)]
    ask: Ask,
}

impl WireBody for Change {
    const MAX_BYTES: usize = 64 * 1024;

    fn validate(&self) -> Res<()> {
        let note = self.note.trim();
        if note.chars().count() > super::MAX_NOTE {
            return Err(Fail::field("note", "Use at most 2000 characters."));
        }
        if self.action == Action::RequestChanges && note.is_empty() {
            return Err(Fail::field("note", "Say what should change."));
        }
        self.ask.validate()
    }
}

/// Everybody who wrote something of this release, and so cannot approve it.
async fn writers(conn: &mut SqliteConnection, held: &[Entry]) -> Result<BTreeSet<String>, DbError> {
    let mut out = BTreeSet::new();
    for entry in held {
        match entry.draft() {
            None => out.extend(entry.added_by.clone()),
            Some(target) => out.extend(approvals::editors_in(conn, &target).await?),
        }
    }
    Ok(out)
}

/// Whether somebody changed one of the drafts after the release was sent for a
/// review or approved. Then it has to be sent again.
pub(super) async fn moved_in(
    conn: &mut SqliteConnection,
    release: &Release,
    held: &[Entry],
) -> Result<bool, DbError> {
    if !matches!(release.review.as_str(), "in_review" | "approved") {
        return Ok(false);
    }
    for target in held.iter().filter_map(Entry::draft) {
        let review = standing::of(conn, &target)
            .await?
            .and_then(|now| now.review);
        if !matches!(review.as_deref(), Some("in_review" | "approved"))
            && !standing::settled_in(conn, &target).await?
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Why this person cannot approve it.
pub(super) async fn conflict_in(
    conn: &mut SqliteConnection,
    me: &str,
    release: &Release,
    held: &[Entry],
) -> Result<Option<&'static str>, DbError> {
    if release.submitted_by.as_deref().is_none_or(|by| by == me) {
        return Ok(Some("submitted"));
    }
    Ok(writers(conn, held).await?.contains(me).then_some("edited"))
}

/// The others who may approve it.
pub(super) async fn could(
    conn: &mut SqliteConnection,
    me: &str,
    held: &[Entry],
) -> Result<Vec<Reviewer>, DbError> {
    let writers = writers(conn, held).await?;
    let mut all = approvals::reviewers_in(conn).await?;
    all.retain(|person| person.id != me && !writers.contains(&person.id));
    Ok(all)
}

pub(super) async fn change(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
    Wire(input): Wire<Change>,
) -> Res<Json<View>> {
    let user = reader(user)?;
    user.require(match input.action {
        Action::Submit => Permission::Edit,
        Action::Approve | Action::RequestChanges => Permission::Approve,
        Action::Withdraw => {
            return Err(ApiError::bad_request("Take something out of the release instead.").into())
        }
    })?;
    let ip = ip.to_string();
    let mut tx = user.begin(&state.pool).await?;
    let release = match input.action {
        Action::Submit => open_one(&mut tx, &id).await?,
        _ => release_of(&mut tx, &id).await?,
    };
    let held = releases::entries_in(&mut tx, &id).await?;
    same(&held, &input.seen)?;
    if held.is_empty() {
        return Err(ApiError::unprocessable("Put something into the release first.").into());
    }
    let step = Step {
        state: &state,
        user: &user,
        ip: &ip,
        release: &release,
        held: &held,
        input: &input,
    };
    step.go(&mut tx).await?;
    let release = release_of(&mut tx, &id).await?;
    let view = view(&mut tx, &user, release).await?;
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    Ok(Json(view))
}

struct Step<'a> {
    state: &'a AppState,
    user: &'a AuthUser,
    ip: &'a str,
    release: &'a Release,
    held: &'a [Entry],
    input: &'a Change,
}

impl Step<'_> {
    async fn go(&self, conn: &mut SqliteConnection) -> Res<()> {
        let (me, release) = (self.user.0.user_id.as_str(), self.release);
        let note = self.input.note.trim();
        let (status, kind, event) = match self.input.action {
            Action::Submit => {
                let sent = matches!(release.review.as_str(), "in_review" | "approved");
                if sent && !moved_in(conn, release, self.held).await? {
                    return Err(ApiError::conflict("This was sent for a review already.").into());
                }
                ("in_review", Kind::ReleaseSubmitted, "release.submit")
            }
            _ => {
                if release.review != "in_review" {
                    return Err(
                        ApiError::conflict("Nobody waits for a review of this release.").into(),
                    );
                }
                self.may_decide(conn).await?;
                match self.input.action {
                    Action::Approve => ("approved", Kind::ReleaseApproved, "release.approve"),
                    _ => (
                        "changes_requested",
                        Kind::ReleaseChangesRequested,
                        "release.request_changes",
                    ),
                }
            }
        };
        for entry in self.held {
            self.draft(conn, entry).await?;
        }
        let ask = &self.input.ask;
        if self.input.action == Action::Submit {
            let could = could(conn, me, self.held).await?;
            ask.keep_in(conn, &release.id, &could).await?;
            releases::needed_by_in(conn, &release.id, ask.due_on.as_deref()).await?;
        }
        releases::review_in(conn, &release.id, status, me, note).await?;
        super::note(conn, event, (me, self.ip), release, "").await?;
        let detail = match self.input.action {
            Action::Submit => ask.detail(),
            _ => String::new(),
        };
        let notice = Notice {
            kind,
            site: &release.site_id,
            title: &release.name,
            about: About::Release(&release.id),
            actor: Some(me),
            detail: &detail,
            quote: note,
        };
        match (self.input.action, &release.submitted_by) {
            (Action::Submit, _) => notify::send(conn, self.state, &notice, ask.to()).await?,
            (_, Some(by)) => {
                notify::send(
                    conn,
                    self.state,
                    &notice,
                    To::People(std::slice::from_ref(by)),
                )
                .await?;
                if self.input.action == Action::Approve && release.state == "open" {
                    let ready = Notice {
                        detail: READY,
                        ..notice
                    };
                    let others = To::Holding(Permission::Publish, std::slice::from_ref(by));
                    notify::send(conn, self.state, &ready, others).await?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    async fn may_decide(&self, conn: &mut SqliteConnection) -> Res<()> {
        let me = self.user.0.user_id.as_str();
        let conflict = conflict_in(conn, me, self.release, self.held).await?;
        match (self.input.action, conflict) {
            (Action::Approve, Some("edited")) => Err(ApiError::forbidden(
                "You worked on something in this release. Someone else must review it.",
            )
            .into()),
            (_, Some("submitted")) => {
                Err(ApiError::forbidden("A different editor must review this submission.").into())
            }
            _ => Ok(()),
        }
    }

    /// The same step for one of the drafts.
    async fn draft(&self, conn: &mut SqliteConnection, entry: &Entry) -> Res<()> {
        let Some(target) = entry.draft() else {
            return Ok(());
        };
        let about = match Facts::draft(conn, &target).await {
            Err(DbError::NotFound) => return Err(super::go::missing(entry)),
            found => found?.1,
        };
        if standing::settled_in(conn, &target).await? {
            return Ok(());
        }
        let seen = self.input.seen.iter().find(|one| one.id == entry.id);
        let shown = Shown {
            user: self.user,
            about: &about,
            seen: seen.map(|one| one.seen.as_str()),
        };
        shown.not_moved(conn).await?;
        let review = standing::of(conn, &target)
            .await?
            .and_then(|now| now.review);
        let there = match (self.input.action, review.as_deref()) {
            // Somebody sent or approved it by itself, and it has not changed.
            (Action::Submit, Some("in_review" | "approved"))
            | (Action::Approve, Some("approved")) => true,
            (Action::RequestChanges, now) => now != Some("in_review"),
            (Action::Approve, now) if now != Some("in_review") => {
                let message = format!(
                    "“{}” changed after the release was sent for a review. It has to be sent again.",
                    about.title
                );
                let body = json!({ "error": "conflict", "message": message, "id": target.id });
                return Err(Fail::Body(axum::http::StatusCode::CONFLICT, Box::new(body)));
            }
            _ => false,
        };
        if there {
            return Ok(());
        }
        let step = One {
            action: self.input.action,
            revision: None,
            note: self.input.note.trim(),
            ask: None,
        };
        step_in(conn, self.state, (self.user, self.ip), &target, &step)
            .await
            .map_err(|fail| match fail.body() {
                (status, body) if status.is_client_error() => {
                    named(Fail::Body(status, Box::new(body)), &target.id, &about.title)
                }
                (status, body) => Fail::Body(status, Box::new(body)),
            })
    }
}
