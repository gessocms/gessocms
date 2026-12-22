//! Session authentication and role guards (middleware).
//!
//! Unauthenticated requests get 401; signed-in users without the needed role
//! get 403. The role is read from `users` on every request (joined into the
//! one session query), so demotions take effect immediately.

use super::session;
use crate::http::{ApiError, AppState};
use axum::extract::{Request, State};
use axum::http::{HeaderMap, Method};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use gesso_core::roles::Role;
use gesso_db::sessions::SessionUser;

/// The signed-in user, stored as a request extension by the guards.
#[derive(Debug, Clone)]
pub struct AuthUser(pub SessionUser);

/// What a route requires.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Need {
    /// Any signed-in user.
    Any,
    /// Someone who may change content or design.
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
        Need::Write => role.can_edit(),
        Need::Owner => role == Role::Owner,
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
    gesso_db::sessions::lookup(&state.pool, &hash, gesso_db::now_ms())
        .await
        .ok()
        .flatten()
}

async fn run(state: AppState, need: Option<Need>, mut req: Request, next: Next) -> Response {
    let Some(user) = session_user(&state, req.headers()).await else {
        return ApiError::unauthorized().into_response();
    };
    if user.needs_two_factor {
        return ApiError::two_factor_required().into_response();
    }
    let need = need.unwrap_or_else(|| need_for_method(req.method()));
    if !permits(user.role, need) {
        return ApiError::forbidden("not allowed").into_response();
    }
    req.extensions_mut().insert(AuthUser(user));
    next.run(req).await
}

/// Editor API: reads for any role, writes for owner and editor.
pub async fn editor_api(State(state): State<AppState>, req: Request, next: Next) -> Response {
    run(state, None, req, next).await
}

pub async fn any_user(State(state): State<AppState>, req: Request, next: Next) -> Response {
    run(state, Some(Need::Any), req, next).await
}

/// Any session, also one that must set up two-step sign-in first. Only for
/// the routes that do that.
pub(super) async fn enrolling(
    State(state): State<AppState>,
    mut req: Request,
    next: Next,
) -> Response {
    let Some(user) = session_user(&state, req.headers()).await else {
        return ApiError::unauthorized().into_response();
    };
    req.extensions_mut().insert(AuthUser(user));
    next.run(req).await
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
