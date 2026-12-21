//! Prometheus text exposition at `GET /metrics`.
//!
//! Access: matching `GESSO_METRICS_TOKEN`, a loopback TCP peer, or an owner
//! session. Operational counters are not public.

use super::error::ApiError;
use super::AppState;
use axum::extract::{ConnectInfo, Request, State};
use axum::http::header::{self, HeaderMap};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use gesso_core::roles::Role;
use std::net::SocketAddr;

const CONTENT_TYPE: &str = "text/plain; version=0.0.4; charset=utf-8";

pub async fn metrics(State(state): State<AppState>, req: Request) -> Response {
    let headers = req.headers().clone();
    let peer = req.extensions().get::<ConnectInfo<SocketAddr>>().cloned();
    match authorize(&state, &headers, peer).await {
        Ok(()) => match render(&state).await {
            Ok(body) => (
                StatusCode::OK,
                [
                    (header::CONTENT_TYPE, CONTENT_TYPE),
                    (header::CACHE_CONTROL, "no-store"),
                ],
                body,
            )
                .into_response(),
            Err(_) => ApiError::internal().into_response(),
        },
        Err(err) => err.into_response(),
    }
}

async fn authorize(
    state: &AppState,
    headers: &HeaderMap,
    peer: Option<ConnectInfo<SocketAddr>>,
) -> Result<(), ApiError> {
    if let Some(expected) = state.metrics_token_hash.as_ref() {
        if let Some(presented) = presented_token(headers) {
            if crate::auth::ct_eq(&crate::auth::hash_secret(presented), expected) {
                return Ok(());
            }
            return Err(ApiError::unauthorized());
        }
    }
    let peer_ip = peer.as_ref().map(|c| c.0.ip().to_canonical());
    if peer_ip.is_some_and(|ip| ip.is_loopback()) {
        return Ok(());
    }
    match crate::auth::current_user(state, headers).await {
        Some(user) if user.role == Role::Owner => Ok(()),
        Some(_) => Err(ApiError::forbidden("not allowed")),
        None => Err(ApiError::unauthorized()),
    }
}

fn presented_token(headers: &HeaderMap) -> Option<&str> {
    if let Some(raw) = headers
        .get("x-gesso-metrics-token")
        .and_then(|v| v.to_str().ok())
    {
        let t = raw.trim();
        if !t.is_empty() {
            return Some(t);
        }
    }
    headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim)
        .filter(|t| !t.is_empty())
}

async fn render(state: &AppState) -> Result<String, gesso_db::DbError> {
    let users = gesso_db::users::count(&state.pool).await?;
    let now = gesso_db::now_ms();
    let sessions = gesso_db::sessions::count_unexpired(&state.pool, now).await?;
    let version = env!("CARGO_PKG_VERSION");
    Ok(format!(
        "# HELP gesso_up 1 while this process is serving.\n\
         # TYPE gesso_up gauge\n\
         gesso_up 1\n\
         # HELP gesso_build_info Build metadata.\n\
         # TYPE gesso_build_info gauge\n\
         gesso_build_info{{version=\"{version}\"}} 1\n\
         # HELP gesso_process_start_time_seconds Unix time when this process started.\n\
         # TYPE gesso_process_start_time_seconds gauge\n\
         gesso_process_start_time_seconds {}\n\
         # HELP gesso_users Number of user accounts.\n\
         # TYPE gesso_users gauge\n\
         gesso_users {users}\n\
         # HELP gesso_sessions Number of unexpired sessions.\n\
         # TYPE gesso_sessions gauge\n\
         gesso_sessions {sessions}\n",
        state.started_at
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::test_config;
    use crate::http::{app, test_pool};
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;

    async fn send(
        app: axum::Router,
        req: Request<Body>,
    ) -> (StatusCode, axum::http::HeaderMap, String) {
        let res = app.oneshot(req).await.unwrap();
        let status = res.status();
        let headers = res.headers().clone();
        let body = axum::body::to_bytes(res.into_body(), 1 << 16)
            .await
            .unwrap();
        (status, headers, String::from_utf8_lossy(&body).into_owned())
    }

    #[tokio::test]
    async fn metrics_are_not_public() {
        let app = crate::http::test_app().await;
        let (status, _, _) = send(app, Request::get("/metrics").body(Body::empty()).unwrap()).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn owner_can_read_metrics() {
        let pool = test_pool().await;
        let cookie = crate::auth::test_session(&pool, "Owner", "owner").await;
        let app = app(&test_config(), pool);
        let (status, headers, body) = send(
            app,
            Request::get("/metrics")
                .header(header::COOKIE, cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(headers
            .get(header::CONTENT_TYPE)
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("text/plain"));
        assert!(body.contains("gesso_up 1"));
        assert!(body.contains("gesso_users "));
        assert!(body.contains("gesso_sessions "));
    }

    #[tokio::test]
    async fn editor_cannot_read_metrics() {
        let pool = test_pool().await;
        let cookie = crate::auth::test_session(&pool, "Ed", "editor").await;
        let app = app(&test_config(), pool);
        let (status, _, _) = send(
            app,
            Request::get("/metrics")
                .header(header::COOKIE, cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn metrics_token_grants_access() {
        let mut cfg = test_config();
        cfg.metrics_token = Some(crate::config::Secret::new("metrics-token-16"));
        let app = app(&cfg, test_pool().await);
        let denied = send(
            app.clone(),
            Request::get("/metrics").body(Body::empty()).unwrap(),
        )
        .await;
        assert_eq!(denied.0, StatusCode::UNAUTHORIZED);
        let (status, _, body) = send(
            app,
            Request::get("/metrics")
                .header(header::AUTHORIZATION, "Bearer metrics-token-16")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(body.contains("gesso_up 1"));
    }
}
