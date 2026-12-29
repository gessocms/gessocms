//! `POST /sites/{site}/calendar`: another moment for something that is planned
//! already. What was planned stays as it was: only the day changes, so nobody
//! puts later edits of a draft online by moving it.

use super::releases::plan_moved;
use super::schedule::{moment_of, not_in_release};
use super::{ends, require_publisher};
use crate::auth::AuthUser;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use crate::notify;
use crate::subject::Facts;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::post;
use axum::{Extension, Json, Router};
use gesso_core::content::Target;
use gesso_core::roles::Permission;
use gesso_db::schedules::{self, Together};
use gesso_db::targets::Doc;
use gesso_db::{audit, own_roles, releases, DbError};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::SqliteConnection;

pub(super) fn routes() -> Router<AppState> {
    Router::new().route("/sites/{site}/calendar", post(change))
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum What {
    /// A draft goes online.
    Start,
    /// A page or an item goes offline.
    End,
    Release,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Move {
    what: What,
    id: String,
    /// The moment it was shown at, in milliseconds.
    from: i64,
    to: String,
}

impl WireBody for Move {
    const MAX_BYTES: usize = 1024;

    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

fn moved() -> Fail {
    let message = "Somebody has changed this plan. Look at it again.";
    Fail::Body(
        StatusCode::CONFLICT,
        Box::new(json!({ "error": "moved", "message": message })),
    )
}

/// The new moment, as plans keep it.
struct To<'a> {
    at: &'a str,
    due: i64,
}

struct Mover<'a> {
    state: &'a AppState,
    user: &'a AuthUser,
    ip: &'a str,
}

async fn change(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    ClientIp(ip): ClientIp,
    Path(site): Path<String>,
    Wire(input): Wire<Move>,
) -> Res<Json<Value>> {
    let user = require_publisher(user)?;
    let mut tx = user.begin(&state.pool).await?;
    let (at, due) = moment_of(&mut tx, &input.to)
        .await?
        .ok_or_else(|| Fail::field("to", "Choose a moment that is still to come."))?;
    let to = To { at: &at, due };
    let mover = Mover {
        state: &state,
        user: &user,
        ip: &ip.to_string(),
    };
    let with = match input.what {
        What::Release => mover.release(&mut tx, &site, &input, &to).await?,
        What::Start | What::End => {
            let target = gesso_db::targets::find_in(&mut tx, &input.id).await?;
            let target = target.ok_or_else(ApiError::not_found)?;
            if Facts::of(&mut tx, &target).await?.site != site {
                return Err(ApiError::not_found().into());
            }
            mover.in_reach(&mut tx, Some(&target)).await?;
            match input.what {
                What::End => mover.end(&mut tx, &target, input.from, &to).await?,
                _ => mover.start(&mut tx, &target, input.from, &to).await?,
            }
        }
    };
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    // What was planned in one step stays together.
    Ok(Json(json!({ "at": due, "with": with })))
}

impl Mover<'_> {
    fn me(&self) -> &str {
        &self.user.0.user_id
    }

    /// Whoever moves a plan that went past the approval of the site has to be
    /// allowed that too.
    fn may(&self, bypass: bool) -> Res<()> {
        if bypass {
            self.user.require(Permission::BypassApproval)?;
        }
        Ok(())
    }

    /// A release is about all of the site.
    async fn in_reach(&self, conn: &mut SqliteConnection, target: Option<&Target>) -> Res<()> {
        let reach = self.user.0.reach();
        let has = match target {
            Some(target) => own_roles::has_in(conn, &reach, target).await?,
            None => !reach.is_limited(),
        };
        has.then_some(()).ok_or_else(|| ApiError::outside().into())
    }

    async fn start(
        &self,
        conn: &mut SqliteConnection,
        target: &Target,
        from: i64,
        to: &To<'_>,
    ) -> Res<Vec<Together>> {
        not_in_release(conn, target).await?;
        if schedules::due_in(conn, target).await? != Some(from) {
            return Err(moved());
        }
        let reach = self.user.0.reach();
        let mut with = schedules::together_in(conn, target, &reach).await?;
        let mut all = vec![target.clone()];
        for other in std::mem::take(&mut with) {
            if let Some(also) = gesso_db::targets::find_in(conn, &other.id).await? {
                // A release moves as a whole, and by itself.
                if schedules::release_in(conn, &also).await?.is_none() {
                    all.push(also);
                    with.push(other);
                }
            }
        }
        for one in &all {
            self.start_one(conn, one, to).await?;
        }
        Ok(with)
    }

    async fn start_one(
        &self,
        conn: &mut SqliteConnection,
        target: &Target,
        to: &To<'_>,
    ) -> Res<()> {
        let (doc, about) = Facts::draft(conn, target).await?;
        let title = &about.title;
        if let Doc::Item { item, .. } = &doc {
            if item.planned_date().is_some_and(|named| named > to.due) {
                let why = format!("“{title}” names a later day itself. Change that first.");
                return Err(Fail::field("to", why));
            }
        }
        let end = gesso_db::ends::waiting_in(conn, target).await?;
        if end.is_some_and(|end| end.due_at <= to.due) {
            let why = format!("“{title}” goes offline before that. Change that day first.");
            return Err(Fail::field("to", why));
        }
        let old = schedules::move_in(conn, target, to.at, to.due).await?;
        let old = old.ok_or_else(moved)?;
        self.may(old.bypass)?;
        let me = Some(self.me());
        let event = target.event("schedule");
        audit::record(
            &mut *conn,
            &event,
            me,
            Some(&target.id),
            Some(self.ip),
            Some(to.at),
        )
        .await?;
        if old.by.actor.as_deref() != me {
            let zone = gesso_db::sites::zone_in(conn, &about.site).await?;
            let why = format!("It is now set for {}.", notify::readable(to.at, &zone));
            let by = (self.me(), Some(self.ip));
            notify::schedule_cancelled(conn, self.state, &about, Some(old.by), by, &why).await?;
        }
        let event = crate::webhooks::Event::Named {
            name: "schedule.created",
            data: about.data_with(json!({ "publishAt": to.at })),
        };
        crate::webhooks::queue_in(conn, &event).await?;
        Ok(())
    }

    async fn end(
        &self,
        conn: &mut SqliteConnection,
        target: &Target,
        from: i64,
        to: &To<'_>,
    ) -> Res<Vec<Together>> {
        let end = gesso_db::ends::waiting_in(conn, target).await?;
        let end = end.filter(|end| end.due_at == from).ok_or_else(moved)?;
        self.may(end.bypass)?;
        let site = Facts::of(conn, target).await?.site;
        if end.agreed && gesso_db::approvals::binds(conn, target, &site).await? {
            return Err(ApiError::conflict(
                "Somebody approved this very day. Ask for another one at the page itself.",
            )
            .into());
        }
        let starts = schedules::due_in(conn, target).await?;
        let now = gesso_db::standing::of(conn, target).await?;
        if !now.is_some_and(|now| now.public) && starts.is_some_and(|starts| starts >= to.due) {
            let why = "It goes online after that. Choose a later time.";
            return Err(Fail::field("to", why));
        }
        ends::shift(
            conn,
            self.state,
            target,
            end,
            (to.at, to.due),
            (self.me(), self.ip),
        )
        .await?;
        Ok(Vec::new())
    }

    async fn release(
        &self,
        conn: &mut SqliteConnection,
        site: &str,
        input: &Move,
        to: &To<'_>,
    ) -> Res<Vec<Together>> {
        self.in_reach(conn, None).await?;
        let release = releases::get_in(conn, &input.id).await?;
        let release = release.filter(|release| release.site_id == site);
        let release = release.ok_or_else(ApiError::not_found)?;
        if release.state != "planned" || release.due_at != Some(input.from) {
            return Err(moved());
        }
        self.may(release.bypass)?;
        releases::move_in(conn, &release.id, to.at, to.due).await?;
        plan_moved(conn, self.state, &release, to.at, (self.me(), self.ip)).await?;
        Ok(Vec::new())
    }
}

#[cfg(test)]
mod tests;
