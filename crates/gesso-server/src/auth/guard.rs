//! Session authentication and role guards (middleware).
//!
//! Unauthenticated requests get 401; signed-in users without the needed role
//! get 403. The role is read from `users` on every request (joined into the
//! one session query), so demotions take effect immediately.

use super::doors;
use super::session;
use super::still_in::StillIn;
use super::visitor::Asks;
use crate::http::{ApiError, AppState};
use axum::extract::{Request, State};
use axum::http::{HeaderMap, Method};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use gesso_core::roles::{Permission, Role};
use gesso_db::sessions::{Asked, SessionUser};
use gesso_db::{DbError, Right};
use sqlx::SqlitePool;
use std::sync::atomic::Ordering;

/// The signed-in user, stored as a request extension by the guards.
#[derive(Debug, Clone)]
pub struct AuthUser(pub SessionUser);

impl AuthUser {
    pub fn can(&self, permission: Permission) -> bool {
        self.0.can(permission)
    }

    /// How this person may write pages.
    pub fn design(&self) -> Right<'static> {
        Right::of(self.0.access())
    }

    /// 403 unless this person holds `permission`.
    pub fn require(&self, permission: Permission) -> Result<(), ApiError> {
        if self.can(permission) {
            Ok(())
        } else {
            Err(ApiError::not_allowed())
        }
    }

    /// The transaction for what this person asked for. Refuses when they were
    /// signed out or got another role since the request came in. An AI app has
    /// no session, so nothing begins this way for one.
    pub async fn begin(&self, pool: &SqlitePool) -> Result<gesso_db::Tx, DbError> {
        Asked::By(&self.0).begin(pool).await
    }

    /// Let others write between two parts of long work, and ask again before
    /// the next part.
    pub async fn pass(&self, tx: gesso_db::Tx, pool: &SqlitePool) -> Result<gesso_db::Tx, DbError> {
        if !tx.is_long() {
            return Ok(tx);
        }
        let mut tx = tx.pass(pool).await?;
        Asked::By(&self.0).still_in(&mut tx).await?;
        Ok(tx)
    }
}

/// What a route requires.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Need {
    /// Any signed-in user.
    Any,
    /// Someone who may change drafts. Routes that do more than that (publish,
    /// delete, change the design) check their own permission as well.
    Write,
    /// Owners only.
    Owner,
}

/// Safe methods only read; everything else writes.
pub fn need_for_method(method: &Method) -> Need {
    if method.is_safe() {
        Need::Any
    } else {
        Need::Write
    }
}

/// Pure role check.
pub fn permits(role: Role, need: Need) -> bool {
    match need {
        Need::Any => true,
        Need::Write => role.can(Permission::Edit),
        Need::Owner => role.can(Permission::ManageTeam),
    }
}

/// The signed-in user. A session that still lacks a required second step
/// counts as signed out.
pub async fn current_user(state: &AppState, headers: &HeaderMap) -> Option<SessionUser> {
    session_user(state, headers)
        .await
        .filter(|u| !u.needs_two_factor)
}

/// Like [`current_user`], but includes sessions that may only set up two-step
/// sign-in. Check `needs_two_factor` before allowing anything else.
pub(super) async fn session_user(state: &AppState, headers: &HeaderMap) -> Option<SessionUser> {
    let token = session::token_from_headers(headers)?;
    let hash = session::hash_token(token);
    let now = gesso_db::now_ms();
    let (user, due) = gesso_db::sessions::find(&state.pool, &hash, now)
        .await
        .ok()
        .flatten()?;
    if due && headers.contains_key(IN_USE) {
        touch(state, hash, now);
    }
    Some(user)
}

/// Sent by the editor when somebody typed, clicked or scrolled in it a moment
/// ago. Nothing else counts as use: not what an open tab asks for by itself,
/// and not a picture, a frame or a link, which another website can have too.
const IN_USE: &str = "x-gesso-in-use";

/// Write down that a session was used. Nobody waits for it. One at a time: a
/// session that is left out is due again with its next request.
fn touch(state: &AppState, hash: [u8; 32], now: i64) {
    let busy = state.auth.touching.clone();
    if busy.swap(true, Ordering::AcqRel) {
        return;
    }
    let pool = state.pool.clone();
    tokio::spawn(async move {
        if let Err(error) = gesso_db::sessions::touch(&pool, &hash, now).await {
            tracing::warn!(%error, "could not note the last use of a session");
        }
        busy.store(false, Ordering::Release);
    });
}

/// The account a page of the editor was loaded for, sent with every write.
const MADE_BY: &str = "x-gesso-user";

/// Tabs share one sign-in. What one person typed is never saved in the name of
/// whoever signed in afterwards in another tab.
fn from_another_account(req: &Request, user: &SessionUser) -> bool {
    let made_by = req.headers().get(MADE_BY);
    !req.method().is_safe() && made_by.is_some_and(|id| id.as_bytes() != user.user_id.as_bytes())
}

/// Whether this person may go on, by the role alone. What an address asks for
/// is in [`doors`]; this holds for those that every site has where nobody wrote
/// a line for it.
fn by_role(user: &SessionUser, need: Need, req: &Request) -> bool {
    user.role == Role::Custom || doors::has_line(req) || permits(user.role, need)
}

async fn run(state: AppState, need: Option<Need>, mut req: Request, next: Next) -> Response {
    let Some(user) = session_user(&state, req.headers()).await else {
        return ApiError::unauthorized().into_response();
    };
    if user.needs_two_factor {
        return ApiError::two_factor_required().into_response();
    }
    if from_another_account(&req, &user) {
        return ApiError::other_account().into_response();
    }
    let need = need.unwrap_or_else(|| need_for_method(req.method()));
    if !by_role(&user, need, &req) {
        return ApiError::not_allowed().into_response();
    }
    let knock = doors::Knock::of(&mut req).await;
    if let Err(refused) = doors::check(&state, &user, knock).await {
        return refused.into_response();
    }
    #[cfg(test)]
    if req.extensions().get::<doors::JustKnocks>().is_some() {
        return axum::http::StatusCode::NO_CONTENT.into_response();
    }
    let asks = Asks::of(&state, &user, &req);
    if asks.is_shut() {
        return ApiError::not_allowed().into_response();
    }
    let answer = StillIn::watch(&state, user, req).answer(next).await;
    asks.write_down(&state, answer).await
}

/// Editor API: reads for any role, writes for roles that edit.
pub async fn editor_api(State(state): State<AppState>, req: Request, next: Next) -> Response {
    run(state, None, req, next).await
}

pub async fn any_user(State(state): State<AppState>, req: Request, next: Next) -> Response {
    run(state, Some(Need::Any), req, next).await
}

/// Any session, also one that must set up two-step sign-in first. Only for
/// the routes that do that, and for signing out, which always works.
pub(super) async fn enrolling(State(state): State<AppState>, req: Request, next: Next) -> Response {
    let Some(user) = session_user(&state, req.headers()).await else {
        return ApiError::unauthorized().into_response();
    };
    if from_another_account(&req, &user) && !req.uri().path().ends_with("/logout") {
        return ApiError::other_account().into_response();
    }
    #[cfg(test)]
    if req.extensions().get::<doors::JustKnocks>().is_some() {
        return axum::http::StatusCode::NO_CONTENT.into_response();
    }
    let asks = Asks::of(&state, &user, &req);
    if asks.is_shut() {
        return ApiError::not_allowed().into_response();
    }
    let answer = StillIn::watch(&state, user, req).answer(next).await;
    asks.write_down(&state, answer).await
}

pub async fn owner(State(state): State<AppState>, req: Request, next: Next) -> Response {
    run(state, Some(Need::Owner), req, next).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn viewers_cannot_write_but_can_read() {
        assert!(permits(Role::Viewer, Need::Any));
        assert!(!permits(Role::Viewer, Need::Write));
        assert!(!permits(Role::Viewer, Need::Owner));
    }

    #[test]
    fn editors_write_but_do_not_own() {
        assert!(permits(Role::Editor, Need::Write));
        assert!(!permits(Role::Editor, Need::Owner));
    }

    #[test]
    fn contributors_write_drafts_and_reviewers_do_not() {
        assert!(permits(Role::Contributor, Need::Write));
        assert!(!permits(Role::Contributor, Need::Owner));
        assert!(!permits(Role::Reviewer, Need::Write));
        assert!(!permits(Role::Reviewer, Need::Owner));
    }

    #[test]
    fn owners_may_do_everything() {
        for need in [Need::Any, Need::Write, Need::Owner] {
            assert!(permits(Role::Owner, need));
        }
    }

    #[test]
    fn methods_map_to_needs() {
        for m in [Method::GET, Method::HEAD, Method::OPTIONS] {
            assert_eq!(need_for_method(&m), Need::Any);
        }
        for m in [Method::POST, Method::PUT, Method::PATCH, Method::DELETE] {
            assert_eq!(need_for_method(&m), Need::Write);
        }
    }
}
