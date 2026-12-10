//! Shared HTTP layer: router, errors, tracing, security, rate limits.
//!
//! Feature modules merge routes into [`editor_api_router`]. Keep those
//! edits additive so parallel issues do not rewrite this file.

mod error;
mod rate_limit;
mod security;
mod trace;

pub use error::{ApiError, ErrorBody};
pub use rate_limit::RateLimiter;

use crate::config::Config;
use axum::http::header;
use axum::middleware;
use axum::response::IntoResponse;
use axum::routing::get;
use axum::Router;
use std::sync::Arc;

const PLACEHOLDER: &str = include_str!("../placeholder.html");

/// Process-wide state. Feature modules add fields here as they land.
#[derive(Clone)]
pub struct AppState {
    pub limiter: Arc<RateLimiter>,
}

impl AppState {
    pub fn new(config: &Config) -> Self {
        Self {
            limiter: Arc::new(RateLimiter::new(
                config.rate_limit_burst,
                config.rate_limit_refill_per_sec,
            )),
        }
    }
}

/// Assemble the application. Feature modules register on this router.
pub fn app(config: &Config) -> Router {
    let state = AppState::new(config);
    let limiter = state.limiter.clone();
    Router::<AppState>::new()
        .route("/", get(index))
        .route("/healthz", get(healthz))
        .merge(crate::editor_assets::router())
        .nest("/api/editor", editor_api_router())
        .layer(middleware::from_fn(security::csrf))
        .layer(middleware::from_fn_with_state(limiter, rate_limit::check))
        .layer(middleware::from_fn(security::headers))
        .layer(middleware::from_fn(trace::layer))
        .with_state(state)
}

/// Authenticated editor API. Other issues merge their routes into this.
pub fn editor_api_router() -> Router<AppState> {
    Router::new()
}

async fn index() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        PLACEHOLDER,
    )
}

async fn healthz() -> &'static str {
    "ok"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::test_config;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;

    fn test_app() -> Router {
        app(&test_config())
    }

    fn app_with_burst(burst: u32) -> Router {
        let mut cfg = test_config();
        cfg.rate_limit_burst = burst;
        cfg.rate_limit_refill_per_sec = 0;
        app(&cfg)
    }

    async fn send(app: Router, req: Request<Body>) -> axum::http::Response<Body> {
        app.oneshot(req).await.unwrap()
    }

    #[tokio::test]
    async fn healthz_says_ok() {
        let res = send(
            test_app(),
            Request::get("/healthz").body(Body::empty()).unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn responses_carry_security_headers() {
        let res = send(
            test_app(),
            Request::get("/healthz").body(Body::empty()).unwrap(),
        )
        .await;
        let h = res.headers();
        let csp = h
            .get(header::CONTENT_SECURITY_POLICY)
            .unwrap()
            .to_str()
            .unwrap();
        assert!(csp.contains("script-src 'self'"));
        assert!(!csp.contains("unsafe-inline"));
        assert!(csp.contains("frame-ancestors 'none'"));
        assert_eq!(h.get(header::X_CONTENT_TYPE_OPTIONS).unwrap(), "nosniff");
        assert_eq!(h.get(header::REFERRER_POLICY).unwrap(), "no-referrer");
        assert_eq!(h.get(header::X_FRAME_OPTIONS).unwrap(), "DENY");
    }

    #[tokio::test]
    async fn editor_sets_csrf_cookie() {
        let res = send(
            test_app(),
            Request::get("/editor/").body(Body::empty()).unwrap(),
        )
        .await;
        let cookie = res
            .headers()
            .get(header::SET_COOKIE)
            .unwrap()
            .to_str()
            .unwrap();
        assert!(cookie.starts_with("gesso_csrf="));
        assert!(cookie.contains("SameSite=Lax"));
    }

    fn csrf_from(res: &axum::http::Response<Body>) -> String {
        let cookie = res
            .headers()
            .get(header::SET_COOKIE)
            .unwrap()
            .to_str()
            .unwrap();
        cookie
            .split(';')
            .next()
            .unwrap()
            .strip_prefix("gesso_csrf=")
            .unwrap()
            .to_owned()
    }

    #[tokio::test]
    async fn cross_site_editor_post_without_csrf_is_403() {
        let res = send(
            test_app(),
            Request::builder()
                .method("POST")
                .uri("/api/editor/pages")
                .header(header::ORIGIN, "https://evil.example")
                .header(header::HOST, "127.0.0.1:4848")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn editor_post_without_token_is_403() {
        let res = send(
            test_app(),
            Request::builder()
                .method("POST")
                .uri("/api/editor/pages")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn editor_post_with_matching_csrf_passes_the_check() {
        let app = test_app();
        let get = send(
            app.clone(),
            Request::get("/editor/").body(Body::empty()).unwrap(),
        )
        .await;
        let token = csrf_from(&get);
        let res = send(
            app,
            Request::builder()
                .method("POST")
                .uri("/api/editor/pages")
                .header(header::COOKIE, format!("gesso_csrf={token}"))
                .header("x-csrf-token", token)
                .header(header::HOST, "127.0.0.1:4848")
                .header(header::ORIGIN, "http://127.0.0.1:4848")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        // CSRF passed; no editor route is registered yet.
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn editor_post_with_mismatched_csrf_is_403() {
        let app = test_app();
        let get = send(
            app.clone(),
            Request::get("/editor/").body(Body::empty()).unwrap(),
        )
        .await;
        let token = csrf_from(&get);
        let res = send(
            app,
            Request::builder()
                .method("POST")
                .uri("/api/editor/pages")
                .header(header::COOKIE, format!("gesso_csrf={token}"))
                .header("x-csrf-token", "0".repeat(64))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn rate_limit_returns_429_after_burst() {
        let app = app_with_burst(3);
        for _ in 0..3 {
            let res = send(app.clone(), Request::get("/").body(Body::empty()).unwrap()).await;
            assert_eq!(res.status(), StatusCode::OK);
        }
        let res = send(app, Request::get("/").body(Body::empty()).unwrap()).await;
        assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(res.headers().get(header::RETRY_AFTER).unwrap(), "1");
        let csp = res
            .headers()
            .get(header::CONTENT_SECURITY_POLICY)
            .unwrap()
            .to_str()
            .unwrap();
        assert!(csp.contains("script-src 'self'"));
    }

    #[tokio::test]
    async fn healthz_is_not_rate_limited() {
        let app = app_with_burst(1);
        let first = send(app.clone(), Request::get("/").body(Body::empty()).unwrap()).await;
        assert_eq!(first.status(), StatusCode::OK);
        let blocked = send(app.clone(), Request::get("/").body(Body::empty()).unwrap()).await;
        assert_eq!(blocked.status(), StatusCode::TOO_MANY_REQUESTS);
        let health = send(app, Request::get("/healthz").body(Body::empty()).unwrap()).await;
        assert_eq!(health.status(), StatusCode::OK);
    }
}
