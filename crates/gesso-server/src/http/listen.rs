//! Accept loop with header/body timeouts and SIGTERM/SIGINT shutdown.

use crate::host::leave::Leaving;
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
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::Semaphore;
use tower::ServiceExt;

const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(10);
const SHUTDOWN_DRAIN: Duration = Duration::from_secs(10);
const MAX_CONNECTIONS: usize = 1024;

/// Take the port. Connections queue until [`serve`] accepts them.
pub async fn listen(addr: SocketAddr) -> Result<TcpListener, crate::startup::Problem> {
    TcpListener::bind(addr)
        .await
        .map_err(|e| crate::startup::listen_problem(addr, &e))
}

/// Answer requests until the process is told to stop, or `leaving` says so. `up` is told once the
/// first connections are accepted.
pub async fn serve(
    listener: &TcpListener,
    router: Router,
    leaving: &Leaving,
    up: tokio::sync::oneshot::Sender<()>,
) -> Result<(), Box<dyn std::error::Error>> {
    let addr = listener.local_addr()?;
    tracing::info!("gesso {} listening on http://{addr}", gesso_core::VERSION);
    let mut builder = Builder::new(TokioExecutor::new());
    builder
        .http1()
        .timer(TokioTimer::new())
        .header_read_timeout(HEADER_READ_TIMEOUT);

    let graceful = GracefulShutdown::new();
    let limit = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    let mut shutdown = std::pin::pin!(async {
        tokio::select! {
            () = shutdown_signal() => {}
            () = leaving.wait() => {}
        }
    });
    // Nobody waits for it in a server without background work.
    let _ = up.send(());

    loop {
        let permit = tokio::select! {
            permit = limit.clone().acquire_owned() => permit.expect("semaphore open"),
            _ = shutdown.as_mut() => break,
        };
        let (stream, addr) = tokio::select! {
            result = listener.accept() => match result {
                Ok(conn) => conn,
                Err(err) => {
                    tracing::warn!("accept failed: {err}");
                    drop(permit);
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                }
            },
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
            let _permit = permit;
            let _ = fut.await;
        });
    }

    // Nobody new gets in, and connections wait in the queue of the port.
    tracing::info!("shutting down");
    leaving.go();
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
        if tokio::signal::ctrl_c().await.is_err() {
            std::future::pending::<()>().await;
        }
    };

    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {}
        _ = terminate => {}
    }
}
