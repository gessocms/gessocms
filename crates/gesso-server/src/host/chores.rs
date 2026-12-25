//! What this server clears away by itself: rows of the activity log that are
//! older than the owners want, and accounts of support whose time is over.

use crate::alarm::Alarm;
use crate::http::AppState;
use gesso_db::DbError;

const HOUR_MS: i64 = 3_600_000;

pub(crate) async fn run(state: AppState) {
    let alarm = Alarm::new(&state.pool, &["meta", "support_visits"]);
    loop {
        state.switch.writable().await;
        match once(&state, gesso_db::now_ms()).await {
            Ok(due) => alarm.wait(due).await,
            Err(error) => {
                tracing::error!(%error, "clearing away what is over failed");
                alarm.rest().await;
            }
        }
    }
}

/// Do what is due. When there is more to do.
pub(crate) async fn once(state: &AppState, now: i64) -> Result<Option<i64>, DbError> {
    let visits = gesso_db::support::sweep(&state.pool, now).await?;
    let log = gesso_db::audit::purge(&state.pool, now).await?;
    // The log goes by the hour, not row by row.
    let log = log.map(|due| due.max(now + HOUR_MS));
    Ok([visits, log].into_iter().flatten().min())
}
