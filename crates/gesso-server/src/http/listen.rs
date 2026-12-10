//! Accept loop with header/body timeouts and SIGTERM/SIGINT shutdown.

use axum::body::Body;
use axum::extract::connect_info::ConnectInfo;
use axum::http::Request;
use axum::Router;
use hyper::body::Incoming;
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use hyper_util::server::conn::auto::Builder;
use hyper_util::server::graceful::GracefulShutdown;
use std::convert::Infallible;
use std::net::SocketAddr;
use std::time::Duration;
use tokio::net::TcpListener;
use tower::ServiceExt;

const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(10);
const SHUTDOWN_DRAIN: Duration = Duration::from_secs(10);

pub async fn bind(addr: SocketAddr, router: Router) -> Result<(), Box<dyn std::error::Error>> {
    let listener = TcpListener::bind(addr).await?;
    tracing::info!("gesso {} listening on http://{}", gesso_core::VERSION, addr);
    serve(listener, router).await
}

async fn serve(listener: TcpListener, router: Router) -> Result<(), Box<dyn std::error::Error>> {
    let mut builder = Builder::new(TokioExecutor::new());
    builder
        .http1()
        .timer(TokioTimer::new())
        .header_read_timeout(HEADER_READ_TIMEOUT);

    let graceful = GracefulShutdown::new();
    let mut shutdown = std::pin::pin!(shutdown_signal());

    loop {
        let (stream, addr) = tokio::select! {
            result = listener.accept() => result?,
            _ = shutdown.as_mut() => break,
        };
        let app = router.clone();
        let io = TokioIo::new(stream);
        let hyper_service = hyper::service::service_fn(move |request: Request<Incoming>| {
            handle(app.clone(), addr, request)
        });
        let conn = builder.serve_connection_with_upgrades(io, hyper_service);
        let fut = graceful.watch(conn.into_owned());
        tokio::spawn(async move {
            let _ = fut.await;
        });
    }

    tracing::info!("shutting down");
    tokio::select! {
        _ = graceful.shutdown() => {}
        _ = tokio::time::sleep(SHUTDOWN_DRAIN) => {
            tracing::warn!("shutdown drain timed out");
        }
    }
    Ok(())
}

async fn handle(
    app: Router,
    addr: SocketAddr,
    request: Request<Incoming>,
) -> Result<axum::http::Response<Body>, Infallible> {
    let mut request = request.map(Body::new);
    request.extensions_mut().insert(ConnectInfo(addr));
    Ok(app.oneshot(request).await.expect("infallible"))
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut signal) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            signal.recv().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {}
        _ = terminate => {}
    }
}
