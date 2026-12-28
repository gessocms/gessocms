//! Work that needs the server out of the way: it stops answering, closes the
//! database, does it, and starts again in the same process. Whoever keeps the
//! process running notices nothing, and connections wait in the queue of the
//! port.

use super::moving::Arrived;
use super::switch::Stopped;
use crate::backup::restore::{self, Installed};
use crate::backup::{erase, BackupError};
use crate::config::{Config, Secret};
use crate::http::AppState;
use std::sync::{Mutex, MutexGuard, PoisonError};
use tokio::sync::{watch, Notify};

pub(crate) enum Next {
    /// Put the site that arrived, or an earlier state of this one, in place.
    /// Until then nothing here is changed any more.
    Install(Box<Arrived>, Option<Stopped>),
    /// Delete everything. The token opens the first screen after that.
    Erase { token: Secret },
    /// Only start: what was in the way has gone.
    Again,
}

/// What a start gets from the one before it, in this process.
#[derive(Debug, Clone, Default)]
pub struct Handed {
    /// Opens the first screen, beside the token the terminal has.
    pub(crate) setup_token: Option<Secret>,
    /// Why the server is as it was before.
    pub(crate) problem: Option<&'static str>,
}

#[derive(Default)]
pub(crate) struct Leaving {
    next: Mutex<Option<Next>>,
    bell: Notify,
    going: watch::Sender<bool>,
}

impl Leaving {
    fn next(&self) -> MutexGuard<'_, Option<Next>> {
        self.next.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Stop the server once the answers under way are given, and do `next`.
    /// `false` when it is already about to do something.
    pub fn leave(&self, next: Next) -> bool {
        let mut slot = self.next();
        if slot.is_some() {
            return false;
        }
        *slot = Some(next);
        self.bell.notify_one();
        true
    }

    /// Until somebody calls [`Self::leave`].
    pub async fn wait(&self) {
        while self.next().is_none() {
            self.bell.notified().await;
        }
    }

    /// Nobody new gets in from now on.
    pub fn go(&self) {
        self.going.send_replace(true);
    }

    /// Until the server stops, whatever for. An answer that somebody else is
    /// still writing ends with it, or everybody would wait for that one.
    pub async fn going(&self) {
        // The sender is `self`, so there is an answer.
        let _ = self.going.subscribe().wait_for(|going| *going).await;
    }

    pub fn take(&self) -> Option<Next> {
        self.next().take()
    }
}

const AS_IT_WAS: &str = "The backup could not be put in place, and this server is as it was. The log of the server says why.";

/// Call with the data lock held, after the server has stopped. A site that was
/// put in place can be taken back when the server does not start with it.
pub(crate) async fn carry_out(config: &Config, next: Next) -> (Handed, Option<Installed>) {
    let mut handed = Handed::default();
    let mut installed = None;
    closed(config).await;
    match next {
        Next::Again => {}
        Next::Install(arrived, _stopped) => match restore::install(config, arrived.staged).await {
            Ok(done) => {
                tracing::info!("the backup is in place; starting with it");
                installed = Some(done);
            }
            Err(error) => {
                tracing::error!(%error, "could not put the backup in place");
                handed.problem = Some(AS_IT_WAS);
            }
        },
        Next::Erase { token } => {
            handed.setup_token = Some(token);
            match erase::everything(config) {
                Ok(()) => tracing::warn!("an owner deleted everything on this server"),
                // The start after this one goes on with it.
                Err(error) => tracing::error!(%error, "could not delete everything"),
            }
        }
    }
    (handed, installed)
}

/// The server did not start with what was put in place, because of `error`.
pub(crate) async fn take_back(
    config: &Config,
    installed: Installed,
    error: &str,
) -> Result<Handed, BackupError> {
    tracing::error!(error, "the server does not start with the backup");
    closed(config).await;
    installed.take_back()?;
    Ok(Handed {
        setup_token: None,
        problem: Some(AS_IT_WAS),
    })
}

/// Close the database, also for work that is still under way and has a copy of
/// `state`.
pub(crate) async fn close(state: &AppState) {
    state.pool.close().await;
    // It has a connection of its own.
    state.public.close().await;
}

/// Work that was under way notices that the database is closed. Returns how
/// often it had to be waited for: not at all, unless something keeps a
/// connection that [`close`] does not know.
pub(crate) async fn closed(config: &Config) -> u32 {
    let Some(file) = config.database().file() else {
        return 0;
    };
    for waited in 0..100 {
        if !file.is_file() || !gesso_db::open::in_use(&file).await {
            return waited;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    tracing::warn!("something still has the database open; going on without waiting for it");
    100
}
