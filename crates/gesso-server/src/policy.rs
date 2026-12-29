//! The "Require approval before publishing" setting, and the one way past it.
//!
//! With the setting on, a change that visitors would see needs somebody else's
//! approval first. An owner can go ahead alone, but only by giving a reason
//! with the request, and that is recorded.

use crate::auth::AuthUser;
use crate::http::wire::{Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use axum::extract::{FromRequestParts, Path, State};
use axum::http::request::Parts;
use axum::routing::get;
use axum::{Extension, Json, Router};
use gesso_core::roles::Permission;
use gesso_db::{approvals, audit, imports, DbError};
use serde::{Deserialize, Serialize};
use sqlx::SqliteConnection;
use std::net::IpAddr;

pub(crate) const BYPASS_HEADER: &str = "x-gesso-approval-bypass";

const UNDO_ASKS: &str = "This site asks for approval now, so taking the import back was stopped.";

/// An owner's reason for skipping an approval, percent-encoded in
/// `X-Gesso-Approval-Bypass`. It has no effect where no approval is needed.
#[derive(Debug, Default)]
pub(crate) struct Bypass {
    reason: Option<String>,
    ip: Option<IpAddr>,
}

impl FromRequestParts<AppState> for Bypass {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        let Ok(ClientIp(ip)) = ClientIp::from_request_parts(parts, state).await;
        let Some(raw) = parts.headers.get(BYPASS_HEADER) else {
            return Ok(Self::default());
        };
        let refused = ApiError::unprocessable("Give a reason of 3 to 200 characters.");
        let raw = raw.to_str().map_err(|_| refused)?;
        let encoded = format!("reason={raw}");
        let reason = url::form_urlencoded::parse(encoded.as_bytes())
            .next()
            .map(|(_, reason)| reason.trim().to_owned())
            .unwrap_or_default();
        if !(3..=200).contains(&reason.chars().count()) || reason.chars().any(char::is_control) {
            return Err(refused);
        }
        Ok(Self {
            reason: Some(reason),
            ip: Some(ip),
        })
    }
}

impl Bypass {
    /// Whether somebody gave a reason to go past an approval.
    pub(crate) fn is_given(&self) -> bool {
        self.reason.is_some()
    }

    /// Let a change through that has no approval, or explain what is missing.
    /// Call it in the transaction that makes the change, so that the record and
    /// the change stand or fall together.
    pub(crate) async fn admit(
        &self,
        conn: &mut SqliteConnection,
        user: &AuthUser,
        subject: &str,
        action: &str,
    ) -> Result<(), ApiError> {
        let reason = self.reason(user)?;
        audit::record(
            &mut *conn,
            "approval.bypass",
            Some(&user.0.user_id),
            Some(subject),
            self.ip.map(|ip| ip.to_string()).as_deref(),
            Some(&format!("{action}: {reason}")),
        )
        .await?;
        Ok(())
    }

    fn reason(&self, user: &AuthUser) -> Result<&str, ApiError> {
        let reason = self.reason.as_deref();
        let reason = reason.ok_or(ApiError::approval_required())?;
        user.require(Permission::BypassApproval)?;
        Ok(reason)
    }

    /// Check a change that goes live at once: people without the right to
    /// publish cannot make it, and the rest need approval if the site asks for
    /// it.
    pub(crate) async fn live(
        &self,
        conn: &mut SqliteConnection,
        user: &AuthUser,
        site: &str,
        subject: &str,
        action: &str,
    ) -> Result<(), ApiError> {
        let mut noted = false;
        self.live_piece(conn, user, site, subject, action, &mut noted)
            .await
    }

    /// [`Self::live`] for a change that whoever only writes begins like everybody
    /// else, because it goes live only at times. They hear that somebody has to
    /// approve it, which they can ask for, and not that they may not.
    pub(crate) async fn live_or_ask(
        &self,
        conn: &mut SqliteConnection,
        user: &AuthUser,
        site: &str,
        subject: &str,
        action: &str,
    ) -> Result<(), ApiError> {
        if user.can(Permission::Edit) && !user.can(Permission::Publish) {
            return Err(ApiError::approval_required());
        }
        self.live(conn, user, site, subject, action).await
    }

    /// [`Self::live`] for one of several pieces of a change. Each is checked,
    /// and the log has the reason once: `noted` says whether it does.
    pub(crate) async fn live_piece(
        &self,
        conn: &mut SqliteConnection,
        user: &AuthUser,
        site: &str,
        subject: &str,
        action: &str,
        noted: &mut bool,
    ) -> Result<(), ApiError> {
        user.require(Permission::Publish)?;
        if !approvals::required(conn, site).await? {
            return Ok(());
        }
        if *noted {
            return self.reason(user).map(drop);
        }
        *noted = true;
        self.admit(conn, user, subject, action).await
    }
}

pub(crate) fn routes() -> Router<AppState> {
    Router::new().route("/sites/{site}/policy", get(read).put(save))
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Policy {
    require_approval: bool,
}

impl WireBody for Policy {
    const MAX_BYTES: usize = 1024;

    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

async fn read(State(state): State<AppState>, Path(site): Path<String>) -> Res<Json<Policy>> {
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    gesso_db::sites::get_in(&mut conn, &site)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let require_approval = approvals::required(&mut conn, &site).await?;
    Ok(Json(Policy { require_approval }))
}

async fn save(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(site): Path<String>,
    Wire(policy): Wire<Policy>,
) -> Res<Json<Policy>> {
    user.require(Permission::ManageSettings)?;
    let mut tx = user.begin(&state.pool).await?;
    gesso_db::sites::get_in(&mut tx, &site)
        .await?
        .ok_or_else(ApiError::not_found)?;
    if approvals::required(&mut tx, &site).await? != policy.require_approval {
        approvals::set_required(&mut tx, &site, policy.require_approval, &user.0.user_id).await?;
        if policy.require_approval {
            // It was begun without one. Going on with it asks.
            imports::stop_undoing_in(&mut tx, &site, UNDO_ASKS).await?;
        }
        audit::record(
            &mut *tx,
            "site.policy",
            Some(&user.0.user_id),
            Some(&site),
            Some(&ip.to_string()),
            Some(if policy.require_approval {
                "approval required"
            } else {
                "approval not required"
            }),
        )
        .await?;
    }
    tx.commit().await.map_err(DbError::from)?;
    Ok(Json(policy))
}
