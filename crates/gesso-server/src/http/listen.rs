//! Accept loop with header/body timeouts and SIGTERM/SIGINT shutdown.

use super::places::{until_taken, Places, Seat};
use super::AppState;
use crate::host::leave::Leaving;
use crate::site::quick;
use axum::body::{Body, Bytes, HttpBody};
use axum::extract::connect_info::ConnectInfo;
use axum::http::{Request, Response};
use axum::Router;
use hyper::body::Incoming;
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use hyper_util::server::conn::auto::Builder;
use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream};
use tower::ServiceExt;

const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(10);
/// No more of an answer is read while this much of it waits for a visitor with a slow line.
/// The head of a request cannot be longer either.
const QUEUE: usize = super::content::PIECE;
const SHUTDOWN_DRAIN: Duration = Duration::from_secs(10);
const MAX_CONNECTIONS: usize = 1024;
/// A connection that is asked to go before its first request gets this long to send one.
const GO: Duration = Duration::from_millis(250);

/// What answers the requests: the routes, and before them [`quick`] for the
/// pages of a site.
pub(crate) struct Front {
    routes: Router,
    pages: Option<AppState>,
}

impl Front {
    pub fn with_pages(routes: Router, state: &AppState) -> Self {
        let pages = Some(state.clone());
        Self { routes, pages }
    }

    pub async fn answer<B>(&self, addr: SocketAddr, request: Request<B>) -> Response<Body>
    where
        B: HttpBody<Data = Bytes> + Send + 'static,
        B::Error: Into<axum::BoxError>,
    {
        let pages = self.pages.as_ref();
        if let Some(page) = pages.and_then(|state| quick::answer(state, addr.ip(), &request)) {
            return page;
        }
        let mut request = request.map(Body::new);
        request.extensions_mut().insert(ConnectInfo(addr));
        let routes = self.routes.clone();
        routes.oneshot(request).await.expect("infallible")
    }
}

impl From<Router> for Front {
    fn from(routes: Router) -> Self {
        let pages = None;
        Self { routes, pages }
    }
}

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
    front: impl Into<Front>,
    leaving: &Arc<Leaving>,
    up: tokio::sync::oneshot::Sender<()>,
) -> Result<(), Box<dyn std::error::Error>> {
    serve_at_most(MAX_CONNECTIONS, listener, front.into(), leaving, up).await
}

async fn serve_at_most(
    connections: usize,
    listener: &TcpListener,
    front: Front,
    leaving: &Arc<Leaving>,
    up: tokio::sync::oneshot::Sender<()>,
) -> Result<(), Box<dyn std::error::Error>> {
    let addr = listener.local_addr()?;
    tracing::info!("gesso {} listening on http://{addr}", gesso_core::VERSION);
    let builder = builder();
    let front = Arc::new(front);
    let places = Places::new(connections);
    let mut shutdown = std::pin::pin!(async {
        tokio::select! {
            () = shutdown_signal() => {}
            () = leaving.wait() => {}
        }
    });
    // Nobody waits for it in a server without background work.
    let _ = up.send(());

    loop {
        let (stream, addr) = tokio::select! {
            result = accept(listener) => match result {
                Ok(conn) => conn,
                Err(err) => {
                    tracing::warn!("accept failed: {err}");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                }
            },
            _ = shutdown.as_mut() => break,
        };
        // Whoever has come waits here while everybody else is busy.
        let seat = tokio::select! {
            seat = places.next() => Arc::new(seat),
            _ = shutdown.as_mut() => break,
        };
        tokio::spawn(answer(
            builder.clone(),
            stream,
            addr,
            front.clone(),
            seat,
            leaving.clone(),
        ));
    }

    // Nobody new gets in, and connections wait in the queue of the port.
    tracing::info!("shutting down");
    leaving.go();
    tokio::select! {
        () = places.empty() => {}
        _ = tokio::time::sleep(SHUTDOWN_DRAIN) => {
            tracing::warn!("shutdown drain timed out");
        }
    }
    Ok(())
}

fn builder() -> Builder<TokioExecutor> {
    let mut builder = Builder::new(TokioExecutor::new());
    builder
        .http1()
        .timer(TokioTimer::new())
        .header_read_timeout(HEADER_READ_TIMEOUT)
        .max_buf_size(QUEUE);
    builder
}

/// Answer what comes over one connection, until it ends or its place is needed.
async fn answer(
    builder: Builder<TokioExecutor>,
    stream: TcpStream,
    addr: SocketAddr,
    front: Arc<Front>,
    seat: Arc<Seat>,
    leaving: Arc<Leaving>,
) {
    let place = seat.clone();
    let service = hyper::service::service_fn(move |request: Request<Incoming>| {
        handle(front.clone(), addr, request, place.clone())
    });
    let connection = builder.serve_connection_with_upgrades(TokioIo::new(stream), service);
    let mut connection = std::pin::pin!(connection);
    tokio::select! {
        _ = connection.as_mut() => return,
        () = seat.asked_to_go() => {}
        () = leaving.going() => {}
    }
    // It finishes the answers under way, and says that they are the last.
    connection.as_mut().graceful_shutdown();
    // One that never asked for anything does not end by itself.
    if tokio::time::timeout(GO, connection.as_mut()).await.is_err() && seat.asked() {
        let _ = connection.await;
    }
}

/// Take the next connection. What is written to it leaves at once. Otherwise the system holds a
/// second small piece, such as the end of a page after its head, until the visitor has confirmed
/// the first one, and on Linux that takes 40 ms.
async fn accept(listener: &TcpListener) -> std::io::Result<(TcpStream, SocketAddr)> {
    let (stream, addr) = listener.accept().await?;
    // Fails only when the visitor has gone again, and then the connection says so.
    let _ = stream.set_nodelay(true);
    Ok((stream, addr))
}

async fn handle(
    front: Arc<Front>,
    addr: SocketAddr,
    request: Request<Incoming>,
    seat: Arc<Seat>,
) -> Result<Response<Body>, Infallible> {
    let work = seat.work();
    let answer = front.answer(addr, request).await;
    Ok(answer.map(|body| until_taken(body, work)))
}

/// Ends when somebody wants this program to stop: Ctrl+C, or SIGTERM.
pub(crate) async fn shutdown_signal() {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn what_is_written_to_a_visitor_leaves_at_once() {
        let listener = listen(([127, 0, 0, 1], 0).into()).await.unwrap();
        let address = listener.local_addr().unwrap();
        let (accepted, _visitor) = tokio::join!(accept(&listener), TcpStream::connect(address));
        assert!(accepted.unwrap().0.nodelay().unwrap());
    }

    /// Hundreds of them can load a film at the same time.
    #[tokio::test]
    async fn little_of_a_large_answer_waits_for_a_slow_visitor() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio_stream::StreamExt;
        const PIECE: usize = 16 * 1024;
        const PIECES: usize = 200;
        let read = Arc::new(AtomicUsize::new(0));
        let count = read.clone();
        let service = hyper::service::service_fn(move |_: Request<Incoming>| {
            let count = count.clone();
            let pieces = tokio_stream::iter(0..PIECES).map(move |_| {
                count.fetch_add(PIECE, Ordering::Relaxed);
                Ok::<_, Infallible>(Bytes::from(vec![b'a'; PIECE]))
            });
            async { Ok::<_, Infallible>(Response::new(Body::from_stream(pieces))) }
        });
        let (mut visitor, here) = tokio::io::duplex(1024);
        tokio::spawn(async move {
            let builder = builder();
            let connection = builder.serve_connection_with_upgrades(TokioIo::new(here), service);
            let _ = connection.await;
        });
        let request = b"GET / HTTP/1.1\r\nhost: localhost\r\nconnection: close\r\n\r\n";
        visitor.write_all(request).await.unwrap();
        // It looks at the beginning, and takes nothing for a while.
        visitor.read_exact(&mut [0; 15]).await.unwrap();
        tokio::time::sleep(Duration::from_millis(50)).await;
        let waits = read.load(Ordering::Relaxed);
        assert!(waits <= QUEUE + 2 * PIECE, "{waits} bytes wait");
        let mut rest = Vec::new();
        visitor.read_to_end(&mut rest).await.unwrap();
        let got = rest.iter().filter(|byte| **byte == b'a').count();
        assert!(got >= PIECES * PIECE);
    }

    /// A server with this many places, whose `/slow` sends one word and then waits.
    async fn with_places(connections: usize) -> (SocketAddr, Arc<Leaving>) {
        let listener = listen(([127, 0, 0, 1], 0).into()).await.unwrap();
        let address = listener.local_addr().unwrap();
        let slow = || async {
            use tokio_stream::StreamExt;
            let word = tokio_stream::once(Ok::<_, Infallible>("begun"));
            Body::from_stream(word.chain(tokio_stream::pending()))
        };
        let router = Router::new()
            .route("/", axum::routing::get(|| async { "here" }))
            .route("/slow", axum::routing::get(slow));
        let leaving = Arc::new(Leaving::default());
        let (up, ready) = tokio::sync::oneshot::channel();
        let end = leaving.clone();
        tokio::spawn(async move {
            serve_at_most(connections, &listener, router.into(), &end, up)
                .await
                .unwrap();
        });
        ready.await.unwrap();
        (address, leaving)
    }

    /// Asks for `path` and gives what comes back until `word`, or nothing when the connection ended.
    async fn ask(visitor: &mut TcpStream, path: &str, word: &str) -> Option<String> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let request = format!("GET {path} HTTP/1.1\r\nhost: localhost\r\n\r\n");
        visitor.write_all(request.as_bytes()).await.ok()?;
        let mut got = Vec::new();
        let mut piece = [0; 1024];
        while !String::from_utf8_lossy(&got).contains(word) {
            match visitor.read(&mut piece).await {
                Ok(0) | Err(_) => return None,
                Ok(n) => got.extend_from_slice(&piece[..n]),
            }
        }
        Some(String::from_utf8(got).unwrap())
    }

    #[tokio::test]
    async fn the_one_that_was_idle_longest_makes_room() {
        let (address, _leaving) = with_places(4).await;
        let mut busy = TcpStream::connect(address).await.unwrap();
        assert!(ask(&mut busy, "/slow", "begun").await.is_some());
        // This one never asks for anything.
        let mut silent = TcpStream::connect(address).await.unwrap();
        tokio::time::sleep(Duration::from_millis(20)).await;
        let mut first = TcpStream::connect(address).await.unwrap();
        assert!(ask(&mut first, "/", "here").await.is_some());
        let mut second = TcpStream::connect(address).await.unwrap();
        assert!(ask(&mut second, "/", "here").await.is_some());

        // All places are taken. Without this, the next visitors would wait for ten seconds.
        let started = std::time::Instant::now();
        let mut late = Vec::new();
        for _ in 0..2 {
            let mut one = TcpStream::connect(address).await.unwrap();
            assert!(ask(&mut one, "/", "here").await.is_some());
            late.push(one);
        }
        assert!(started.elapsed() < Duration::from_secs(5));

        // The two that waited longest have gone. The others and the answer under way go on.
        assert_eq!(ask(&mut silent, "/", "here").await, None);
        assert_eq!(ask(&mut first, "/", "here").await, None);
        assert!(ask(&mut second, "/", "here").await.is_some());
        for one in &mut late {
            assert!(ask(one, "/", "here").await.is_some());
        }
        let mut more = [0; 8];
        assert_eq!(
            busy.try_read(&mut more).unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }

    #[tokio::test]
    async fn while_there_is_room_nobody_has_to_go() {
        let (address, _leaving) = with_places(64).await;
        let mut visitors = Vec::new();
        for _ in 0..40 {
            let mut one = TcpStream::connect(address).await.unwrap();
            assert!(ask(&mut one, "/", "here").await.is_some());
            visitors.push(one);
        }
        tokio::time::sleep(Duration::from_millis(1200)).await;
        visitors.push(TcpStream::connect(address).await.unwrap());
        for one in &mut visitors {
            assert!(ask(one, "/", "here").await.is_some());
        }
    }

    #[tokio::test]
    async fn stopping_does_not_wait_for_those_who_ask_for_nothing() {
        let (address, leaving) = with_places(8).await;
        let mut silent = TcpStream::connect(address).await.unwrap();
        let mut idle = TcpStream::connect(address).await.unwrap();
        assert!(ask(&mut idle, "/", "here").await.is_some());
        let started = std::time::Instant::now();
        assert!(leaving.leave(crate::host::leave::Next::Again));
        for one in [&mut silent, &mut idle] {
            use tokio::io::AsyncReadExt;
            assert_eq!(one.read(&mut [0; 8]).await.unwrap_or(0), 0);
        }
        assert!(started.elapsed() < Duration::from_secs(3));
    }
}
