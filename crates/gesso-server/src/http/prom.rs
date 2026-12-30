//! Prometheus text exposition at `GET /metrics`.
//!
//! Access: matching `GESSO_METRICS_TOKEN`, a loopback TCP peer with no
//! forwarded-client headers that asks for this server by one of its names, or
//! an owner session. Operational counters are not public.

use super::error::ApiError;
use super::security::host_allowed;
use super::AppState;
use crate::host::health;
use axum::extract::{ConnectInfo, Request, State};
use axum::http::header::{self, HeaderMap};
use axum::http::{StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::Json;
use gesso_core::roles::Permission;
use serde_json::json;
use std::net::SocketAddr;

const CONTENT_TYPE: &str = "text/plain; version=0.0.4; charset=utf-8";

pub async fn metrics(State(state): State<AppState>, req: Request) -> Response {
    let headers = req.headers().clone();
    let peer = req.extensions().get::<ConnectInfo<SocketAddr>>().cloned();
    match authorize(&state, (req.uri(), &headers), peer).await {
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

/// `GET /healthz/details`: one look at everything, for a monitor. The answer
/// says what needs somebody. The status is about the server: 503 only when it
/// cannot read its database, because a full mailbox somewhere is no reason to
/// restart it or to send nobody here.
pub async fn details(State(state): State<AppState>, req: Request) -> Response {
    let headers = req.headers().clone();
    let peer = req.extensions().get::<ConnectInfo<SocketAddr>>().cloned();
    if let Err(err) = authorize(&state, (req.uri(), &headers), peer).await {
        return err.into_response();
    }
    let (status, body) = match health::look(&state).await {
        Ok(health) => (StatusCode::OK, json!(health)),
        Err(error) => (StatusCode::SERVICE_UNAVAILABLE, health::unknown(&error)),
    };
    (status, [(header::CACHE_CONTROL, "no-store")], Json(body)).into_response()
}

async fn authorize(
    state: &AppState,
    (uri, headers): (&Uri, &HeaderMap),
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
    // A page in a browser on this computer reaches this address too, under the
    // name of its own site. With a token any name will do, which is why the gate
    // does not ask.
    let own_name = host_allowed(uri, headers, &state.origin);
    if peer_ip.is_some_and(|ip| ip.is_loopback()) && !forwarded_client_ip(headers) && own_name {
        return Ok(());
    }
    match crate::auth::current_user(state, headers).await {
        Some(user) if user.access().can(Permission::ManageSettings) => Ok(()),
        Some(_) => Err(ApiError::not_allowed()),
        None => Err(ApiError::unauthorized()),
    }
}

/// Reverse proxies on the same host (see `deploy/Caddyfile` and
/// `deploy/nginx.conf`) make every internet request look like loopback.
/// Those proxies add at least one of these headers; a local scrape does not.
fn forwarded_client_ip(headers: &HeaderMap) -> bool {
    headers.contains_key("x-forwarded-for")
        || headers.contains_key("forwarded")
        || headers.contains_key("x-real-ip")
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
    let rest = health::gauges(&health::look(state).await?);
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
         gesso_sessions {sessions}\n{rest}",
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

    fn loopback(mut req: Request<Body>) -> Request<Body> {
        req.extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 1))));
        req
    }

    #[tokio::test]
    async fn loopback_without_forwarded_headers_can_read_metrics() {
        let app = crate::http::test_app().await;
        let (status, _, body) = send(
            app,
            loopback(Request::get("/metrics").body(Body::empty()).unwrap()),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(body.contains("gesso_up 1"));
    }

    #[tokio::test]
    async fn loopback_counts_only_under_a_name_of_the_server() {
        let mut cfg = test_config();
        cfg.metrics_token = Some(crate::config::Secret::new("metrics-token-16"));
        let app = app(&cfg, test_pool().await);
        for path in ["/metrics", "/healthz/details"] {
            for (host, token, wanted) in [
                ("localhost:4848", None, StatusCode::OK),
                ("127.0.0.1:4848", None, StatusCode::OK),
                ("rebound.test:4848", None, StatusCode::UNAUTHORIZED),
                // Scrapers call it by the name of its container, for example.
                ("gesso:4848", Some("metrics-token-16"), StatusCode::OK),
            ] {
                let mut request = Request::get(path).header(header::HOST, host);
                if let Some(token) = token {
                    request = request.header("x-gesso-metrics-token", token);
                }
                let request = loopback(request.body(Body::empty()).unwrap());
                let (status, _, body) = send(app.clone(), request).await;
                assert_eq!(status, wanted, "{path} {host}: {body}");
            }
        }
    }

    #[tokio::test]
    async fn loopback_with_forwarded_for_is_rejected_without_a_token() {
        let mut cfg = test_config();
        cfg.metrics_token = Some(crate::config::Secret::new("metrics-token-16"));
        let app = app(&cfg, test_pool().await);
        let denied = send(
            app.clone(),
            loopback(
                Request::get("/metrics")
                    .header("x-forwarded-for", "203.0.113.9")
                    .body(Body::empty())
                    .unwrap(),
            ),
        )
        .await;
        assert_eq!(denied.0, StatusCode::UNAUTHORIZED);
        let forwarded = send(
            app.clone(),
            loopback(
                Request::get("/metrics")
                    .header("forwarded", "for=203.0.113.9")
                    .body(Body::empty())
                    .unwrap(),
            ),
        )
        .await;
        assert_eq!(forwarded.0, StatusCode::UNAUTHORIZED);
        let real_ip = send(
            app.clone(),
            loopback(
                Request::get("/metrics")
                    .header("x-real-ip", "203.0.113.9")
                    .body(Body::empty())
                    .unwrap(),
            ),
        )
        .await;
        assert_eq!(real_ip.0, StatusCode::UNAUTHORIZED);
        let (status, _, body) = send(
            app,
            loopback(
                Request::get("/metrics")
                    .header("x-forwarded-for", "203.0.113.9")
                    .header(header::AUTHORIZATION, "Bearer metrics-token-16")
                    .body(Body::empty())
                    .unwrap(),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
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
