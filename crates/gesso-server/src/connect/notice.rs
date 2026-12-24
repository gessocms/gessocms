//! Telling a person that an app was connected or a key was made with their
//! account: by mail, and in the bell of the editor. Both exist because the
//! person may not have been the one who did it.

use super::clients::source;
use super::words;
use crate::http::AppState;
use gesso_db::connections::{self, Level, Made};
use gesso_db::DbError;

/// Queue the mail. The connection stands whether or not that works.
pub(super) async fn connected(state: &AppState, made: &Made) {
    if let Err(error) = queue(state, made).await {
        tracing::warn!(%error, "could not queue the mail about a new connection");
    }
}

async fn queue(state: &AppState, made: &Made) -> Result<(), DbError> {
    let to: Option<(String, String)> = sqlx::query_as(
        "SELECT c.site_id, u.email FROM ai_connections c JOIN users u ON u.id = c.user_id
         JOIN site_mail m ON m.site_id = c.site_id AND m.enabled = 1
         WHERE c.id = ? AND u.email IS NOT NULL",
    )
    .bind(&made.id)
    .fetch_optional(&state.pool)
    .await?;
    let Some((site, address)) = to else {
        return Ok(());
    };
    let level = Level::parse(&made.level).unwrap_or(Level::Look);
    let (subject, body) = match made.client_id.as_str() {
        "" => words::key_mail(&made.name, level, &state.origin),
        id => words::app_mail(&made.name, &source(id), &made.host, level, &state.origin),
    };
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    crate::mail::queue_in(&mut tx, &site, &address, &subject, &body).await?;
    tx.commit().await?;
    Ok(())
}

/// Mark the notice of a connection as read, or all of them.
pub(crate) async fn read(state: &AppState, user: &str, id: Option<&str>) -> Result<bool, DbError> {
    connections::seen(&state.pool, user, id, gesso_db::now_ms()).await
}

pub(crate) use connections::notices;
