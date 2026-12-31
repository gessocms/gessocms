//! Reading what changed documents name, so that the library knows where its
//! files are used. See `gesso_db::usage`.

use crate::alarm::Alarm;
use crate::host::switch;
use crate::http::AppState;
use gesso_db::{usage, DbError};

/// So many are read on the way by whoever asks where a file is used. Nothing is
/// written for them.
const FEW: i64 = 100;

pub(crate) async fn run(state: AppState) {
    // Nobody waits for this, so no save wakes it.
    let alarm = Alarm::new(&state.pool, &[]);
    loop {
        state.switch.writable().await;
        match read(&state, FEW).await {
            Ok(()) => alarm.wait(None).await,
            Err(error) => {
                tracing::error!(%error, "could not read where files are used");
                alarm.rest().await;
            }
        }
    }
}

/// Read all documents that changed, in small parts. People who save have their
/// turn between two of them.
pub(crate) async fn read(state: &AppState, few: i64) -> Result<(), DbError> {
    while let Some(read) = usage::next_unread(&state.pool, few).await? {
        read.store(switch::turn(state).await?).await?;
    }
    Ok(())
}
