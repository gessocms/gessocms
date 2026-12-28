//! What this server clears away by itself: rows of the activity log that are
//! older than the owners want, and accounts of support whose time is over. And
//! the look for a newer Gesso, where somebody switched that on.

use crate::alarm::Alarm;
use crate::http::AppState;
use gesso_db::DbError;

const HOUR_MS: i64 = 3_600_000;

pub(crate) async fn run(state: AppState) {
    let alarm = Alarm::new(&state.pool, &["meta", "support_visits"]);
    loop {
        match once(&state, gesso_db::now_ms()).await {
            Ok(due) if state.switch.now().read_only() => tokio::select! {
                () = alarm.wait(due) => {}
                () = state.switch.writable() => {}
            },
            Ok(due) => alarm.wait(due).await,
            Err(error) => {
                tracing::error!(%error, "clearing away what is over failed");
                alarm.rest().await;
            }
        }
    }
}

/// Do what is due. When there is more to do. A visit ends on time also while
/// nobody can change anything; the log waits.
pub(crate) async fn once(state: &AppState, now: i64) -> Result<Option<i64>, DbError> {
    let visits = gesso_db::support::sweep(&state.pool, now).await?;
    if state.switch.now().read_only() {
        return Ok(visits);
    }
    let log = gesso_db::audit::purge(&state.pool, now).await?;
    // The log goes by the hour, not row by row.
    let log = log.map(|due| due.max(now + HOUR_MS));
    let updates = super::updates::once(state, now).await?;
    Ok([visits, log, updates].into_iter().flatten().min())
}
