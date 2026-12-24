//! Asks again who somebody is while their request arrives.
//!
//! The door is passed before the body comes, and a body can take as long as its
//! sender likes: an upload has an hour. Whoever is signed out, removed or given
//! another role meanwhile must not go on with what they were allowed before. So
//! nothing of the body reaches the handler as complete until the session was
//! looked up once more.
//!
//! What a handler does after that is not covered. Its transaction asks for
//! itself, see [`AuthUser::begin`].

use super::guard::AuthUser;
use crate::http::{ApiError, AppState};
use axum::body::{Body, Bytes, HttpBody};
use axum::extract::Request;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use gesso_db::sessions::{Asked, SessionUser};
use hyper::body::Frame;
use sqlx::SqlitePool;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};
use std::task::{ready, Context, Poll};
use std::time::Duration;
use tokio::task::JoinHandle;
use tokio::time::Instant;

/// While a body arrives, how old the last answer may be. A reader of a form
/// can stop at its last part and never see the end of the body.
const FRESH: Duration = Duration::from_secs(1);

type Refused = Arc<OnceLock<ApiError>>;

/// A request whose body asks before it hands on its end.
pub(super) struct StillIn {
    request: Request,
    refused: Refused,
}

impl StillIn {
    pub(super) fn watch(state: &AppState, user: SessionUser, mut request: Request) -> Self {
        let refused = Refused::default();
        request.extensions_mut().insert(AuthUser(user.clone()));
        if !request.method().is_safe() && !request.body().is_end_stream() {
            let (pool, refused) = (state.pool.clone(), refused.clone());
            request = request.map(|body| {
                Body::new(Watched {
                    body,
                    pool,
                    user: Arc::new(user),
                    refused,
                    asked: Instant::now(),
                    asking: None,
                    held: None,
                    over: false,
                })
            });
        }
        Self { request, refused }
    }

    /// What the handler says, unless the body was refused: it only knows that
    /// the body broke off.
    pub(super) async fn answer(self, next: Next) -> Response {
        let response = next.run(self.request).await;
        match self.refused.get() {
            Some(why) => why.into_response(),
            None => response,
        }
    }
}

struct Watched {
    body: Body,
    pool: SqlitePool,
    user: Arc<SessionUser>,
    refused: Refused,
    asked: Instant,
    /// A task of its own: a reader can stop here for good, and must not leave a
    /// question behind that holds a connection.
    asking: Option<JoinHandle<Result<(), ApiError>>>,
    /// What came last, until the answer is there.
    held: Option<Frame<Bytes>>,
    over: bool,
}

async fn ask(pool: SqlitePool, user: Arc<SessionUser>) -> Result<(), ApiError> {
    Ok(Asked::By(&user).check(&pool).await?)
}

impl HttpBody for Watched {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, axum::Error>>> {
        if self.asking.is_none() {
            if self.over {
                return Poll::Ready(None);
            }
            match ready!(Pin::new(&mut self.body).poll_frame(cx)) {
                Some(Err(error)) => return Poll::Ready(Some(Err(error))),
                Some(Ok(frame)) if self.asked.elapsed() < FRESH => {
                    return Poll::Ready(Some(Ok(frame)))
                }
                Some(Ok(frame)) => self.held = Some(frame),
                None => self.over = true,
            }
            self.asking = Some(tokio::spawn(ask(self.pool.clone(), self.user.clone())));
        }
        if let Some(asking) = &mut self.asking {
            let answer = ready!(Pin::new(asking).poll(cx));
            let answer = answer.unwrap_or_else(|_| Err(ApiError::internal()));
            self.asking = None;
            self.asked = Instant::now();
            if let Err(why) = answer {
                (self.held, self.over) = (None, true);
                let _ = self.refused.set(why);
                return Poll::Ready(Some(Err(axum::Error::new("no longer signed in"))));
            }
        }
        Poll::Ready(self.held.take().map(Ok))
    }
}
