//! HTTP layer for GessoCMS. `main.rs` only parses flags and calls [`serve`].

#![forbid(unsafe_code)]

use axum::{http::header, response::IntoResponse, routing::get, Router};

const PLACEHOLDER: &str = include_str!("placeholder.html");

/// The full application router. Each feature mounts its routes here.
pub fn app() -> Router {
    Router::new()
        .route("/", get(index))
        .route("/healthz", get(|| async { "ok" }))
}

async fn index() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        PLACEHOLDER,
    )
}

/// Bind and serve until Ctrl-C.
pub async fn serve(
    addr: std::net::SocketAddr,
    db_url: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let _pool = gesso_db::connect(db_url).await?;
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!("gesso {} listening on http://{}", gesso_core::VERSION, addr);
    axum::serve(listener, app())
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;

    #[tokio::test]
    async fn healthz_says_ok() {
        let res = app()
            .oneshot(Request::get("/healthz").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(res.status(), 200);
    }
}
